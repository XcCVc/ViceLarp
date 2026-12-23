//! What the layer's own code costs the title's threads in a heavy frame: thousands of draws with
//! changing materials recorded through the title's list functions on several threads at once,
//! while another thread streams, letting title buffers go, registering new ones and placing
//! textures that the materials name from then on. A measurement, run by hand:
//!
//! `cargo test --release -p larp-gpu heavy_frame -- --ignored --nocapture`
//!
//! The driver's recording and its writing of views are left out ([`quiet`]): a software driver
//! takes most of the time otherwise, in calls a card's driver returns from at once.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::{Barrier, Mutex};
use std::time::Instant;

use larp_shader::emit::mesh_programs::{Pixel, pixel, plain_vertex};
use larp_shader::emit::{SLOT_TABLES, UserData};
use larp_shader::{ResourceType, RootType, UsedResource};
use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_FORMAT_R8G8B8A8_UNORM, DXGI_FORMAT_R32_UINT, DXGI_FORMAT_R32G32B32A32_FLOAT, DXGI_SAMPLE_DESC,
};
use windows::core::{IUnknown, Interface};

use super::mesh_run_tests::{Target, committed, constants};
use super::*;
use crate::host::Host;
use crate::host::wait_test_support::QueueGate;
use crate::pipeline::host::meshemu::test_support::drawing_pipeline;

#[path = "sampler_tmp.rs"]
mod sampler;

/// The program's allocator, for figures that are the program's.
#[global_allocator]
static HEAP: mimalloc::MiMalloc = mimalloc::MiMalloc;

const RECORDERS: usize = 3;
const LISTS: usize = 8;
const DRAWS: usize = 300;
/// Draws with one pipeline, and with one material.
const SAME_PIPELINE: usize = 8;
const SAME_MATERIAL: usize = 2;
const PIPELINES: usize = 32;
/// The title's meshes, and those behind them that no draw of the frame names: what streaming brings
/// and takes.
const MESHES: usize = 1024;
const MESHES_AWAY: usize = 512;
const MESH: usize = 32 << 10;
/// A mesh's two vertex streams and its indices as (offset, bytes): each a title buffer of its own.
const PARTS: [(usize, usize); 3] = [(0, 16 << 10), (16 << 10, 8 << 10), (24 << 10, 8 << 10)];
/// Meshes and textures the streaming thread puts in another's place in a frame.
const STREAMED: usize = 16;
const NEW_TEXTURES: usize = 16;
/// Frames from one burst to the next.
const BURST_EVERY: usize = 20;
const TEXTURES: usize = 1024;
/// The title's memory of a texture: 256x256 of a block-compressed format, one level.
const TEXTURE: usize = 64 << 10;
const MATERIALS: usize = 1024;
/// A material's table: four textures and a constant buffer.
const TABLE: usize = 5;
/// Frames before a table's slots are written again.
const RING: usize = 3;
const FRAMES: usize = if cfg!(debug_assertions) { 6 } else { 600 };

/// [`FRAMES`], or `HEAVY_FRAMES`.
fn frames_measured() -> usize {
    std::env::var("HEAVY_FRAMES").ok().and_then(|n| n.parse().ok()).unwrap_or(FRAMES)
}

const WARM: usize = if cfg!(debug_assertions) { 3 } else { 40 };

/// What a declared shader write covers, and how far apart two of them lie.
const WRITE: usize = 2 << 10;
const WRITE_EVERY: usize = 16 << 10;

/// Root parameters of the title's.
const CONSTANTS_ROOT: u32 = 1;
const TABLE_ROOT: u32 = 2;

/// A title object's address, which any thread may record with.
#[derive(Clone, Copy)]
struct Title(This);
// SAFETY: the title's lists, heaps and pipelines are used from any thread, one at a time.
unsafe impl Send for Title {}
// SAFETY: as above.
unsafe impl Sync for Title {}

/// The layout of the title's transient tables here ([`crate::tablefill::entries`]).
#[repr(C, align(8))]
struct Layout([u32; 6 + TABLE]);

fn layout() -> &'static Layout {
    let mut words = [0u32; 6 + TABLE];
    words[2] = TABLE as u32 | (TABLE as u32 - 1) << 24;
    words[3] = 1 << 24;
    for (k, word) in words[6..].iter_mut().enumerate() {
        *word = (k as u32) << 16;
    }
    Box::leak(Box::new(Layout(words)))
}

fn view_heap(count: u32, visible: bool) -> (IUnknown, u64) {
    let flags = if visible { D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE.0 as u32 } else { 0 };
    let desc = [D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV.0 as u32, count, flags, 0, 0, 0, 0, 0];
    let id = ID3D12DescriptorHeap::IID;
    let iid = object::guid(id.data1, id.data2, id.data3, id.data4);
    let mut raw = std::ptr::null();
    assert_eq!(crate::descriptor::create_heap(std::ptr::null(), desc.as_ptr().cast(), &iid, &mut raw), S_OK);
    // SAFETY: the title's interface just made, whose reference this takes.
    (unsafe { IUnknown::from_raw(raw.cast_mut().cast()) }, crate::descriptor::start(raw))
}

fn pipelines() -> Vec<Title> {
    let entry = |k: u32, kind| UsedResource {
        kind,
        root: RootType::Table,
        table_offset_dwords: 8 * k,
        lower_bound: k,
        stride: 0,
        dwords: 8,
        user_data: 0,
        slot: TABLE_ROOT as u8,
    };
    (0..PIPELINES)
        .map(|_| {
            let mut vs = plain_vertex();
            vs.user_data =
                (0..4).map(|i| UserData { index: i, slot: 0, root: RootType::Constants, dword: i }).collect();
            vs.root_cbvs = vec![CONSTANTS_ROOT as u8];
            let mut ps = pixel(Pixel::Colour);
            ps.user_data = vec![UserData { index: 0, slot: TABLE_ROOT as u8, root: RootType::Table, dword: 0 }];
            ps.root_cbvs = vec![CONSTANTS_ROOT as u8];
            ps.root_srvs = vec![SLOT_TABLES];
            let mut used: Vec<_> = (0..TABLE as u32 - 1).map(|k| entry(k, ResourceType::Srv)).collect();
            used.push(entry(TABLE as u32 - 1, ResourceType::Cbv));
            let stages = vec![("vertex", vs, Vec::new()), ("pixel", ps, used)];
            Title(drawing_pipeline(stages, 2, DXGI_FORMAT_R32G32B32A32_FLOAT).expect("a pipeline"))
        })
        .collect()
}

/// Title memory that shows pages of a section, as the runtime maps the title's physical pages.
fn title_view(bytes: usize) -> usize {
    use windows_sys::Win32::Foundation::INVALID_HANDLE_VALUE;
    use windows_sys::Win32::System::Memory::{CreateFileMappingW, FILE_MAP_ALL_ACCESS, MapViewOfFile, PAGE_READWRITE};
    // SAFETY: memory of our own that lives as long as the process.
    let at = unsafe {
        let section =
            CreateFileMappingW(INVALID_HANDLE_VALUE, std::ptr::null(), PAGE_READWRITE, 0, bytes as u32, std::ptr::null());
        assert!(!section.is_null());
        MapViewOfFile(section, FILE_MAP_ALL_ACCESS, 0, 0, bytes).Value as usize
    };
    assert_ne!(at, 0);
    crate::title_memory_remapped(at, bytes);
    crate::title_memory_view(at, bytes, 1, 0);
    at
}

fn texture() -> IUnknown {
    let desc = D3D12_RESOURCE_DESC {
        Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
        Width: 64,
        Height: 64,
        DepthOrArraySize: 1,
        MipLevels: 1,
        Format: DXGI_FORMAT_R8G8B8A8_UNORM,
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        ..Default::default()
    };
    committed(&desc, D3D12_RESOURCE_STATE_ALL_SHADER_RESOURCE)
}

/// Writes the title's view of a texture it placed at `address`, at the slot `handle`; `turn`: which
/// of the textures that lie there one after the other.
fn place(address: usize, turn: usize, handle: u64) {
    // (The block format, or its sRGB twin: another texture to the layer than the one before it.)
    let format = 98 + turn as u32 % 2;
    let resource = [3, 0, 0, 0, 256, 0, 256, 1 << 16 | 1, format, 1, 0, 0, 0, 0];
    let mut view = [format, 4, 0x1688, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
    (view[10], view[11]) = (address as u32, (address as u64 >> 32) as u32);
    crate::descriptor::create_placed_srv(std::ptr::null(), &resource, &view, handle);
}

/// What the streaming thread does in a frame.
#[derive(Clone, Copy, PartialEq)]
enum Streams {
    Nothing,
    /// Buffers and textures placed in the title's memory.
    Placed,
    /// The same, and all the textures and the buffers away from the camera in one frame of twenty.
    Bursts,
    /// Buffers and texture objects, each with memory of its own.
    Objects,
}

/// What the frame's shaders write into title buffers.
struct Writes {
    at: usize,
    /// How many places they write, each [`WRITE`] bytes.
    ranges: usize,
    /// How many times a list says that its shaders write one of them.
    a_list: usize,
    /// How many times in a row it says so of the same one: the list brings it up to date once.
    again: usize,
    aliased: Option<Aliased>,
}

/// Places the shaders of one frame write through small title buffers, and those of the next read
/// through one buffer over all of them, `HEAVY_ALIASED` a frame: while the first frame is in the air
/// the card copies them from one host copy to the other. Two sets of places, in turn, so that the
/// copies read from are not brought up to date for anything else in that frame.
struct Aliased {
    at: usize,
    /// Bytes of one set.
    set: usize,
    a_list: usize,
    all: std::sync::Arc<crate::shadow::Shadow>,
}

impl Aliased {
    fn wanted() -> Option<Aliased> {
        use windows_sys::Win32::System::Memory::{MEM_COMMIT, MEM_RESERVE, PAGE_READWRITE, VirtualAlloc};
        const MEM_WRITE_WATCH: u32 = 0x0020_0000;
        let a_list = std::env::var("HEAVY_ALIASED").ok()?.parse::<usize>().expect("a number").div_ceil(RECORDERS * LISTS);
        let small = 256 << 10;
        let set = (a_list * RECORDERS * LISTS * WRITE_EVERY).next_multiple_of(small);
        // SAFETY: memory of the measurement's own, for the rest of its process.
        let at = unsafe {
            VirtualAlloc(std::ptr::null(), 2 * set, MEM_RESERVE | MEM_COMMIT | MEM_WRITE_WATCH, PAGE_READWRITE) as usize
        };
        assert_ne!(at, 0);
        crate::shadow::register(1, at as u64, 2 * set as u64);
        for buffer in (at..at + 2 * set).step_by(small) {
            crate::shadow::register(buffer, buffer as u64, small as u64);
        }
        let all = crate::shadow::find(at as u64, 2 * set as u64).expect("a copy");
        Some(Aliased { at, set, a_list, all })
    }

    fn declare(&self, host: &crate::host::HostList, list: usize, frame: usize) {
        let ask = crate::askwhy::Ask::sized(crate::askwhy::Who::TableUav, WRITE as u64);
        for i in 0..self.a_list {
            let place = |set: usize| (self.at + set % 2 * self.set + (list * self.a_list + i) * WRITE_EVERY) as u64;
            let written = crate::shadow::find(place(frame), WRITE as u64).expect("a copy");
            written.refresh(host, place(frame), WRITE as u64, ask);
            written.gpu_writes(host, place(frame), WRITE as u64);
            self.all.refresh(host, place(frame + 1), WRITE as u64, ask);
        }
    }
}

impl Writes {
    /// As `HEAVY_WRITES` asks, `<declarations a frame>:<places>[:<times in a row>]`: half the places
    /// in small title buffers, half in large ones, whose copies lie in the card's memory.
    fn wanted() -> Option<Writes> {
        let wanted = std::env::var("HEAVY_WRITES").ok()?;
        let mut numbers = wanted.split(':').map(|n| n.parse::<usize>().expect("a number"));
        let (declared, ranges) = (numbers.next()?, numbers.next()?);
        let again = numbers.next().unwrap_or(1);
        let (small, large) = (256 << 10, 4 << 20);
        let half = (ranges / 2 * WRITE_EVERY).next_multiple_of(large);
        let at = title_view(2 * half);
        for (from, bytes) in [(at, small), (at + half, large)] {
            for buffer in (from..from + half).step_by(bytes) {
                crate::shadow::register(buffer, buffer as u64, bytes as u64);
            }
        }
        Some(Writes { at, ranges, a_list: declared.div_ceil(RECORDERS * LISTS), again, aliased: Aliased::wanted() })
    }

    fn range(&self, n: usize) -> usize {
        let (n, half) = (n % self.ranges, self.ranges / 2);
        let large = (half * WRITE_EVERY).next_multiple_of(4 << 20);
        self.at + if n < half { n * WRITE_EVERY } else { large + (n - half) * WRITE_EVERY }
    }

    /// List `list` of the frame's says before its draw `draw` what its shaders write, as a bind of
    /// buffers they write does ([`crate::draw`]).
    fn declare(&self, host: &crate::host::HostList, list: usize, draw: usize) {
        let ask = crate::askwhy::Ask::sized(crate::askwhy::Who::TableUav, WRITE as u64);
        for i in self.a_list * draw / DRAWS..self.a_list * (draw + 1) / DRAWS {
            let at = self.range(list * self.a_list.div_ceil(self.again) + i / self.again) as u64;
            let shadow = crate::shadow::find(at, WRITE as u64).expect("a copy");
            shadow.refresh(host, at, WRITE as u64, ask);
            shadow.gpu_writes(host, at, WRITE as u64);
        }
    }

    /// How many of the places a flight that has not landed writes.
    fn in_the_air(&self) -> usize {
        (0..self.ranges).filter(|&n| crate::host::flights_write(self.range(n), self.range(n) + WRITE)).count()
    }
}

struct Scene {
    pipelines: Vec<Title>,
    writes: Option<Writes>,
    /// How many different meshes a list draws, `HEAVY_MESHES`, or a new one each draw.
    a_list: usize,
    heap: Title,
    tables: u64,
    /// The title's own views, which the fills copy: the textures', then one of constants a buffer.
    views: u64,
    geometry: usize,
    /// The placed textures' memory.
    texels: usize,
    /// What the title writes a draw's constants into, frame by frame in turn: in its graphics heap,
    /// whose bytes it announces ([`crate::heapfeed`]).
    constants: usize,
    layout: u64,
    target_view: u64,
}

/// The functions of a driver's list that only record: from `DrawInstanced` to `ExecuteIndirect`.
const RECORDING: std::ops::RangeInclusive<usize> = 12..=59;
/// The functions of a driver's device that write descriptors.
const VIEWING: std::ops::RangeInclusive<usize> = 17..=24;

/// Has `functions`, by place in its table, of the driver's object `raw` do nothing from here on.
/// All of them return nothing.
fn quiet(raw: *mut std::ffi::c_void, functions: std::ops::RangeInclusive<usize>) {
    /// An interface's functions and to spare.
    const FUNCTIONS: usize = 96;
    extern "system" fn nothing() {}
    static QUIET: Mutex<Vec<(usize, &'static [usize; FUNCTIONS])>> = Mutex::new(Vec::new());
    // SAFETY: a live COM object, whose first word names its table of functions; the table is read
    // with what lies behind it in the driver's image, and the copy lives as long as the process.
    // The functions replaced return nothing, and on x64 the caller cleans up its arguments.
    unsafe {
        let table = raw.cast::<usize>();
        let mut known = QUIET.lock().unwrap();
        if known.iter().any(|k| k.1.as_ptr() as usize == *table) {
            return;
        }
        let copy = match known.iter().find(|k| k.0 == *table) {
            Some(k) => k.1,
            None => {
                let mut copy = Box::new((*table as *const [usize; FUNCTIONS]).read());
                copy[functions].fill(nothing as extern "system" fn() as usize);
                let copy: &'static _ = Box::leak(copy);
                known.push((*table, copy));
                copy
            }
        };
        *table = copy.as_ptr() as usize;
    }
}

struct Recorder {
    number: usize,
    /// What is done with the driver's list before it is recorded on.
    watch: fn(*mut std::ffi::c_void),
    lists: Vec<[Title; 2]>,
}

impl Recorder {
    fn new(number: usize) -> Recorder {
        let lists = (0..LISTS)
            .map(|_| {
                let (mut allocator, mut list) = (std::ptr::null(), std::ptr::null());
                let none = std::ptr::null();
                assert_eq!(create_allocator(none, 0, &ALLOCATOR_IIDS[0], &mut allocator), S_OK);
                assert_eq!(create_list(none, 0, 0, allocator, none, &LIST_IIDS[0], &mut list), S_OK);
                assert_eq!(close(list), S_OK);
                [Title(allocator), Title(list)]
            })
            .collect();
        Recorder { number, watch: |list| quiet(list, RECORDING), lists }
    }

    fn record(&self, scene: &Scene, frame: usize, at: usize) {
        let [Title(allocator), Title(this)] = self.lists[at];
        assert_eq!(reset(this, allocator, std::ptr::null()), S_OK);
        if let Some(host) = recording(this) {
            (self.watch)(host.list.as_raw());
            (self.watch)(host.list7.as_raw());
        }
        state::heaps(this, 1, &scene.heap.0);
        state::targets(this, 1, &scene.target_view, 0, std::ptr::null());
        let size = 64.0;
        state::viewports(this, 1, &D3D12_VIEWPORT { Width: size, Height: size, MaxDepth: 1.0, ..Default::default() });
        state::scissors(this, 1, &windows::Win32::Foundation::RECT { left: 0, top: 0, right: 64, bottom: 64 });
        state::topology(this, 4);
        let list = (frame % RING * RECORDERS + self.number) * LISTS + at;
        let block = (scene.constants + list * DRAWS * 256) as u64;
        let tables = scene.tables + (list * DRAWS.div_ceil(SAME_MATERIAL) * TABLE * 32) as u64;
        for draw in 0..DRAWS {
            // Which of everything: fixed for a draw from frame to frame, as in a scene that moves on.
            let pick = (self.number * LISTS + at) * DRAWS + draw;
            if draw % SAME_PIPELINE == 0 {
                set_pipeline(this, scene.pipelines[pick / SAME_PIPELINE * 7 % PIPELINES].0);
            }
            constants(this, [draw as u32, frame as u32, 0, 0]);
            let mine = block + (draw * 256) as u64;
            // SAFETY: this list's own part of the title's constants, which nothing else writes.
            unsafe { (mine as *mut [u32; 64]).write([frame as u32 + draw as u32; 64]) };
            state::graphics_view(this, CONSTANTS_ROOT, mine);
            if draw % SAME_MATERIAL == 0 {
                let table = tables + (draw / SAME_MATERIAL * TABLE * 32) as u64;
                for k in 0..TABLE {
                    let view = if k + 1 < TABLE { (pick * 5 + k * 131) % TEXTURES } else { TEXTURES + pick % MATERIALS };
                    let (from, to) = (scene.views + 32 * view as u64, table + 32 * k as u64);
                    // SAFETY: slots of the title's two heaps, which its own fill copies as this does.
                    unsafe { std::ptr::copy_nonoverlapping(from as *const [u32; 8], to as *mut [u32; 8], 1) };
                }
                crate::tablefill::filled(table, scene.layout);
                state::graphics_table(this, TABLE_ROOT, table);
            }
            let mesh = scene.mesh(self.number * LISTS + at, draw) as u64;
            let [first, second, indices] = PARTS.map(|(offset, len)| (mesh + offset as u64, len as u32));
            let view = |(at, len)| D3D12_VERTEX_BUFFER_VIEW { BufferLocation: at, SizeInBytes: len, StrideInBytes: 16 };
            let streams = [view(first), view(second)];
            state::vertex_buffers(this, 0, 2, streams.as_ptr().cast());
            let indices =
                D3D12_INDEX_BUFFER_VIEW { BufferLocation: indices.0, SizeInBytes: indices.1, Format: DXGI_FORMAT_R32_UINT };
            state::index_buffer(this, std::ptr::from_ref(&indices).cast());
            if let (Some(writes), Some(host)) = (&scene.writes, recording(this)) {
                writes.declare(host, self.number * LISTS + at, draw);
                if let (0, Some(aliased)) = (draw, &writes.aliased) {
                    aliased.declare(host, self.number * LISTS + at, frame);
                }
            }
            state::draw_indexed(this, 3, 1, 0, 0, 0);
        }
        crate::heapfeed::written(block as usize, DRAWS * 256, crate::heapfeed::Event::TransientKick);
        assert_eq!(close(this), S_OK);
    }
}

/// The title's textures, by the place of their view, and those replaced lately with the frame
/// they were replaced in: the title lets a texture go once no frame names it; and how many were
/// placed after another where each placed one lies.
struct Textures(Vec<Option<IUnknown>>, std::collections::VecDeque<(usize, Option<IUnknown>)>, Vec<usize>);
// SAFETY: the title's objects, which one thread at a time holds here.
unsafe impl Send for Textures {}

/// Microseconds something took, each time: by the clock, and of the thread's own on a processor.
#[derive(Default)]
struct Times(Mutex<Vec<(f64, f64)>>);

impl Times {
    fn time<T>(&self, f: impl FnOnce() -> T) -> T {
        let (at, before) = (Instant::now(), sampler::cycles());
        let t = f();
        let took = at.elapsed().as_nanos() as f64 / 1000.0;
        let own = (sampler::cycles() - before) as f64 / sampler::cycles_a_microsecond();
        self.0.lock().unwrap().push((took, own));
        t
    }

    /// Median, 99th of a hundred, longest by the clock; the same of the thread's own time; and the
    /// three longest by the clock, each with its own time and its place in the row.
    fn say(&self) -> String {
        let mut t: Vec<_> =
            std::mem::take(&mut *self.0.lock().unwrap()).into_iter().enumerate().map(|(i, t)| (t.0, t.1, i)).collect();
        if t.is_empty() {
            return "none".into();
        }
        let mut own: Vec<f64> = t.iter().map(|t| t.1).collect();
        own.sort_by(f64::total_cmp);
        t.sort_by(|a, b| a.0.total_cmp(&b.0));
        let at = |p: f64| ((t.len() - 1) as f64 * p) as usize;
        let longest: Vec<String> = t.iter().rev().take(3).map(|t| format!("{:.0}/{:.0}@{}", t.0, t.1, t.2)).collect();
        format!(
            "{:9.1} {:9.1} {:9.1} | own {:9.1} {:9.1} {:9.1} | longest/own {}",
            t[at(0.5)].0,
            t[at(0.99)].0,
            t[at(1.0)].0,
            own[at(0.5)],
            own[at(0.99)],
            own[at(1.0)],
            longest.join(" ")
        )
    }
}

/// Another texture and other buffers in place of some there are, as the title's streaming does.
fn stream(scene: &Scene, frame: usize, streams: Streams, textures: &mut Textures, times: &[Times; 2]) {
    // A burst (the title aims or drives into a block: some thousand textures placed and buffers
    // registered in one frame, `crate::descriptor::stage`'s log) every so many frames.
    let (buffers, new) = match streams {
        Streams::Bursts if frame % BURST_EVERY == 0 => (MESHES_AWAY, TEXTURES),
        _ => (STREAMED, NEW_TEXTURES),
    };
    for i in 0..buffers {
        let mesh = scene.geometry + (MESHES + (frame * STREAMED + i) * 13 % MESHES_AWAY) * MESH;
        for (offset, len) in PARTS {
            let at = mesh + offset;
            times[0].time(|| {
                crate::shadow::unregister(at, at as u64);
                crate::shadow::register(at, at as u64, len as u64);
            });
        }
    }
    for i in 0..new {
        let n = frame * NEW_TEXTURES + i;
        let at = n * 37 % TEXTURES;
        let handle = scene.views + 32 * at as u64;
        times[1].time(|| {
            if streams != Streams::Objects {
                // (Each time another texture than the one there: a burst has them all.)
                let turn = textures.2[at];
                textures.2[at] = turn + 1;
                place(scene.texels + at * TEXTURE, 1 + turn, handle);
                return;
            }
            let new = texture();
            crate::descriptor::create_srv(std::ptr::null(), new.as_raw().cast_const().cast(), std::ptr::null(), handle);
            textures.1.push_back((frame, textures.0[at].replace(new)));
        });
    }
    while textures.1.front().is_some_and(|t| t.0 + RING < frame) {
        textures.1.pop_front();
    }
}

fn heavy(host: &'static Host, scene: &Scene, textures: &mut Textures, streams: Streams) {
    let (begin, end) = (Barrier::new(RECORDERS + 2), Barrier::new(RECORDERS + 2));
    let over = AtomicBool::new(false);
    let frame = AtomicU64::new(0);
    let recorders: Vec<Recorder> = (0..RECORDERS).map(Recorder::new).collect();
    let [lists, frames, sent, whole, drawn, registered, made]: [Times; 7] = Default::default();
    // When each recorder was done, in nanoseconds from `start`.
    let start = Instant::now();
    let done: [AtomicU64; RECORDERS] = Default::default();
    // `HEAVY_PACE`: microseconds from one frame's start to the next's, as a display's or a limiter's.
    let pace = std::env::var("HEAVY_PACE").ok().and_then(|p| p.parse().ok()).map(std::time::Duration::from_micros);
    let streaming = [registered, made];
    let measured = frames_measured();
    // With shader writes the card takes its time with a frame (`HEAVY_CARD`, milliseconds from its
    // submission on), so that flights are in the air when the next ones are sent.
    let card = std::env::var("HEAVY_CARD").ok().and_then(|c| c.parse().ok()).unwrap_or(20);
    let mut gates = std::collections::VecDeque::new();
    let (flights, in_the_air): (Times, Times) = Default::default();
    let kind = match streams {
        Streams::Nothing => "standing ",
        Streams::Placed => "streaming",
        Streams::Objects => "objects  ",
        Streams::Bursts => "bursts   ",
    };
    sampler::cycles_a_microsecond();
    let sampling = sampler::wanted().then(sampler::start);
    std::thread::scope(|s| {
        sampler::this_thread("submitter");
        for r in &recorders {
            let (begin, end, over, frame, lists, frames) = (&begin, &end, &over, &frame, &lists, &frames);
            let done = &done[r.number];
            s.spawn(move || {
                sampler::this_thread("recorder");
                loop {
                    begin.wait();
                    if over.load(Relaxed) {
                        return;
                    }
                    let n = frame.load(Relaxed) as usize;
                    let record = || {
                        for at in 0..LISTS {
                            if n < WARM {
                                r.record(scene, n, at);
                            } else {
                                sampler::span("list", 2500, || lists.time(|| r.record(scene, n, at)));
                            }
                        }
                    };
                    if n < WARM { record() } else { frames.time(record) }
                    done.store(start.elapsed().as_nanos() as u64, Relaxed);
                    end.wait();
                }
            });
        }
        let (begin2, end2, over2, frame2, streaming2) = (&begin, &end, &over, &frame, &streaming);
        s.spawn(move || {
            sampler::this_thread("streaming");
            let textures = textures;
            loop {
                begin2.wait();
                if over2.load(Relaxed) {
                    return;
                }
                if streams != Streams::Nothing {
                    stream(scene, frame2.load(Relaxed) as usize, streams, textures, streaming2);
                }
                end2.wait();
            }
        });
        let mut next = Instant::now();
        for n in 0..measured + WARM {
            if n == WARM {
                // (With LARP_CARD_TIMES: what the frames before put into its lines.)
                crate::submitzones::report(1.0);
                crate::submitzones::texture_report(1.0);
                crate::host::wait_test_support::planned_refreshes();
            }
            frame.store(n as u64, Relaxed);
            sampler::ON.store(n >= WARM, Relaxed);
            if let Some(pace) = pace {
                std::thread::sleep(next.saturating_duration_since(Instant::now()));
                next = Instant::now().max(next) + pace;
            }
            begin.wait();
            let from = start.elapsed().as_nanos() as u64;
            end.wait();
            let all: Vec<This> = recorders.iter().flat_map(|r| r.lists.iter().map(|l| l[1].0)).collect();
            // As the title's queue sends them (`crate::queue`).
            let submit = || crate::host::sendprep::execute(host, &all, crate::queues::GRAPHICS);
            let waited = Instant::now();
            if let Some(writes) = &scene.writes {
                while gates.front().is_some_and(|g: &QueueGate| !g.is_closed()) {
                    gates.pop_front();
                }
                if n >= WARM {
                    for (times, count) in [(&flights, gates.len()), (&in_the_air, writes.in_the_air())] {
                        times.0.lock().unwrap().push((count as f64, count as f64));
                    }
                }
                gates.push_back(QueueGate::new(host, crate::queues::GRAPHICS, std::time::Duration::from_millis(card)));
            }
            // (The counting is not the frame's.)
            let (began, from) = (from, from + waited.elapsed().as_nanos() as u64);
            let sending = start.elapsed().as_nanos() as u64;
            if n < WARM { submit() } else { sampler::span("submission", 6000, || sent.time(submit)) }
            if n >= WARM {
                // From the frame's start until all its lists are sent, with the streaming thread's part
                // and without.
                let to = start.elapsed().as_nanos() as u64;
                let recorded = done.iter().map(|d| d.load(Relaxed)).max().unwrap_or(began);
                for (times, nanos) in [(&whole, to - from), (&drawn, recorded - began + (to - sending))] {
                    times.0.lock().unwrap().push((nanos as f64 / 1000.0, nanos as f64 / 1000.0));
                }
            }
            crate::frame::next();
        }
        over.store(true, Relaxed);
        begin.wait();
        sampler::ON.store(false, Relaxed);
        if let Some(sampling) = sampling {
            sampler::stop(sampling, kind.trim());
        }
    });
    // SAFETY: a plain query.
    unsafe { host.device.GetDeviceRemovedReason() }.expect("the device");
    crate::submitzones::report(measured as f64);
    crate::submitzones::texture_report(measured as f64);
    let planned = crate::host::wait_test_support::planned_refreshes().map(|n| n as f64 / measured as f64);
    eprintln!("HEAVY {kind} refreshes a frame from what another copy's shaders write: by the card, settled for, taken off its plan: {planned:.2?}");
    let settles = crate::shadow::MERGE_SETTLES.each_ref().map(|n| n.swap(0, Relaxed));
    eprintln!("HEAVY {kind} settles for the title's bytes under shader writes: not watched, not said, no snapshot, too many: {settles:?}");
    eprintln!("HEAVY {kind} | microseconds:            median       p99      most");
    eprintln!("HEAVY {kind} | the whole frame      {}", whole.say());
    eprintln!("HEAVY {kind} | recorded and sent    {}", drawn.say());
    eprintln!("HEAVY {kind} | a recorder's frame   {}", frames.say());
    eprintln!("HEAVY {kind} | a list of {DRAWS} draws  {}", lists.say());
    eprintln!("HEAVY {kind} | the submission       {}", sent.say());
    if scene.writes.is_some() {
        eprintln!("HEAVY {kind} | frames in the air    {}", flights.say());
        eprintln!("HEAVY {kind} | ranges in the air    {}", in_the_air.say());
    }
    eprintln!("HEAVY {kind} | a buffer replaced    {}", streaming[0].say());
    eprintln!("HEAVY {kind} | a texture made       {}", streaming[1].say());
}

/// Says the layer's warnings: a draw it drops is one the measurement lacks.
struct Warnings;
impl tracing::Subscriber for Warnings {
    fn enabled(&self, m: &tracing::Metadata<'_>) -> bool {
        let ours = m.target() == "larp_gpu::submitzones" && *m.level() <= tracing::Level::INFO;
        ours || *m.level() <= tracing::Level::WARN
    }
    fn new_span(&self, _: &tracing::span::Attributes<'_>) -> tracing::span::Id {
        tracing::span::Id::from_u64(1)
    }
    fn record(&self, _: &tracing::span::Id, _: &tracing::span::Record<'_>) {}
    fn record_follows_from(&self, _: &tracing::span::Id, _: &tracing::span::Id) {}
    fn event(&self, event: &tracing::Event<'_>) {
        struct Said(String);
        impl tracing::field::Visit for Said {
            fn record_debug(&mut self, field: &tracing::field::Field, value: &dyn std::fmt::Debug) {
                self.0 += &format!(" {field}={value:?}");
            }
        }
        let mut said = Said(String::new());
        event.record(&mut said);
        eprintln!("WARN{}", said.0);
    }
    fn enter(&self, _: &tracing::span::Id) {}
    fn exit(&self, _: &tracing::span::Id) {}
}

impl Scene {
    /// The mesh that draw `draw` of the frame's list `list` names.
    fn mesh(&self, list: usize, draw: usize) -> usize {
        self.geometry + (list * DRAWS + draw % self.a_list) * 11 % MESHES * MESH
    }
}

/// The title's objects and memory of the frame, all of it registered and viewed.
fn scene() -> Scene {
    // (It keeps the clock the layer's notes read, as in the program.)
    crate::stall::start();
    let tables = RING * RECORDERS * LISTS * DRAWS.div_ceil(SAME_MATERIAL);
    let (heap, start) = view_heap((tables * TABLE) as u32, true);
    let (of_views, views) = view_heap((TEXTURES + MATERIALS) as u32, false);
    let geometry = title_view((MESHES + MESHES_AWAY) * MESH);
    for i in 0..MESHES + MESHES_AWAY {
        for (offset, len) in PARTS {
            let at = geometry + i * MESH + offset;
            crate::shadow::register(at, at as u64, len as u64);
        }
    }
    // The graphics heap, as its reservation's arguments say, with the title's one buffer over it.
    let bytes = RING * RECORDERS * LISTS * DRAWS * 256;
    let constants = title_view(bytes + MATERIALS * 256);
    crate::regions::reserved(constants, bytes + MATERIALS * 256, 0x2000_3000, 0x27, 0x404, false);
    crate::heapfeed::hooked();
    crate::shadow::register(constants, constants as u64, (bytes + MATERIALS * 256) as u64);
    for i in 0..MATERIALS {
        let at = constants + bytes + i * 256;
        let desc = [at as u32, (at as u64 >> 32) as u32, 256, 0];
        crate::descriptor::create_cbv(std::ptr::null(), &desc, views + 32 * (TEXTURES + i) as u64);
    }
    let texels = title_view(TEXTURES * TEXTURE);
    for i in 0..TEXTURES {
        place(texels + i * TEXTURE, 0, views + 32 * i as u64);
    }
    let target = Target::new();
    let scene = Scene {
        pipelines: pipelines(),
        writes: Writes::wanted(),
        a_list: std::env::var("HEAVY_MESHES").ok().and_then(|n| n.parse().ok()).unwrap_or(DRAWS),
        heap: Title(heap.as_raw().cast_const().cast()),
        tables: start,
        views,
        geometry,
        texels,
        constants,
        layout: std::ptr::from_ref(layout()) as u64,
        target_view: target.handle(),
    };
    // (They live as long as the process, as the title's do.)
    std::mem::forget((heap, of_views, target));
    scene
}

#[test]
#[ignore = "a measurement; requires D3D12"]
fn time_heavy_frame() {
    let _ = tracing::subscriber::set_global_default(Warnings);
    let Some(host) = crate::host::host() else {
        eprintln!("skipped: no D3D12 device");
        return;
    };
    let scene = scene();
    let mut textures = Textures((0..TEXTURES).map(|_| None).collect(), Default::default(), vec![0; TEXTURES]);
    eprintln!("HEAVY {} draws a frame on {RECORDERS} threads", RECORDERS * LISTS * DRAWS);
    quiet(host.device.as_raw(), VIEWING);
    // `HEAVY_SCENES`: those named, else all.
    let wanted = std::env::var("HEAVY_SCENES").unwrap_or_else(|_| "standing,streaming,bursts,objects".into());
    for (name, streams) in [
        ("standing", Streams::Nothing),
        ("streaming", Streams::Placed),
        ("bursts", Streams::Bursts),
        ("objects", Streams::Objects),
    ] {
        if wanted.split(',').any(|w| w == name) {
            heavy(host, &scene, &mut textures, streams);
        }
    }
    assert!(crate::heapfeed::made(), "the graphics heap is fed");
}

/// What a frame's lists had the driver record: a count of each function, and in order every address
/// a vertex or an index buffer was bound at.
static CALLS: [AtomicU64; 64] = [const { AtomicU64::new(0) }; 64];
thread_local! {
    static BOUND: std::cell::RefCell<Vec<u64>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// Has the driver's list `raw` note what it is told to record, and record nothing.
fn noting(raw: *mut std::ffi::c_void) {
    extern "system" fn count<const N: usize>() {
        CALLS[N].fetch_add(1, Relaxed);
    }
    extern "system" fn indices(_: This, view: *const D3D12_INDEX_BUFFER_VIEW) {
        CALLS[43].fetch_add(1, Relaxed);
        // SAFETY: the caller's view.
        BOUND.with_borrow_mut(|b| b.push(unsafe { (*view).BufferLocation }));
    }
    extern "system" fn vertices(_: This, _: u32, count: u32, views: *const D3D12_VERTEX_BUFFER_VIEW) {
        CALLS[44].fetch_add(1, Relaxed);
        // SAFETY: the caller's views, as many as it says.
        let views = unsafe { std::slice::from_raw_parts(views, count as usize) };
        BOUND.with_borrow_mut(|b| b.extend(views.iter().map(|v| v.BufferLocation)));
    }
    macro_rules! counted {
        ($($n:literal)*) => { [$(($n, count::<$n> as extern "system" fn() as usize)),*] };
    }
    let table = counted!(12 13 14 15 16 17 18 19 20 21 22 23 24 25 26 27 28 29 30 31 32 33 34 35 36 37 38 39 40 41 42
        45 46 47 48 49 50 51 52 53 54 55 56 57 58 59);
    static NOTING: Mutex<Vec<(usize, &'static [usize; 96])>> = Mutex::new(Vec::new());
    // SAFETY: as in [`quiet`]; the functions replaced return nothing, and those two that read their
    // arguments have the interface's.
    unsafe {
        let own = raw.cast::<usize>();
        let mut known = NOTING.lock().unwrap();
        if known.iter().any(|k| k.1.as_ptr() as usize == *own) {
            return;
        }
        let copy = match known.iter().find(|k| k.0 == *own) {
            Some(k) => k.1,
            None => {
                let mut copy = Box::new((*own as *const [usize; 96]).read());
                for (n, f) in table {
                    copy[n] = f;
                }
                copy[43] = indices as extern "system" fn(This, *const D3D12_INDEX_BUFFER_VIEW) as usize;
                copy[44] = vertices as extern "system" fn(This, u32, u32, *const D3D12_VERTEX_BUFFER_VIEW) as usize;
                let copy: &'static _ = Box::leak(copy);
                known.push((*own, copy));
                copy
            }
        };
        *own = copy.as_ptr() as usize;
    }
}

/// Every vertex and index buffer the driver's lists are given holds, once the lists are submitted,
/// the bytes the title has at the address it named: over frames in which the title writes its
/// meshes, and lets the buffers they lie in go for others of other sizes, nested ones too. Says
/// how often each of the driver's functions was called, to compare two builds by.
#[test]
#[ignore = "requires D3D12"]
fn a_heavy_frame_binds_what_the_title_wrote() {
    let _ = tracing::subscriber::set_global_default(Warnings);
    let Some(host) = crate::host::host() else {
        eprintln!("skipped: no D3D12 device");
        return;
    };
    let scene = scene();
    quiet(host.device.as_raw(), VIEWING);
    let recorders: Vec<Recorder> =
        (0..RECORDERS).map(|n| Recorder { watch: noting, ..Recorder::new(n) }).collect();
    let mut random = 0x1234_5678_9ABC_DEFu64;
    let mut next = |n: usize| {
        random ^= random << 13;
        random ^= random >> 7;
        random ^= random << 17;
        random as usize % n
    };
    let whole = |mesh: usize| (mesh + 1, mesh as u64, MESH as u64);
    let mut under = std::collections::HashSet::new();
    let mut looked_at = 0;
    for frame in 0..12 {
        for _ in 0..200 {
            let mesh = scene.geometry + next(MESHES) * MESH;
            let (offset, len) = PARTS[next(3)];
            let at = mesh + offset;
            match next(4) {
                // The buffer goes and comes back, longer or as it was.
                0 => {
                    crate::shadow::unregister(at, at as u64);
                    crate::shadow::register(at, at as u64, (len + next(2) * 256) as u64);
                }
                // One buffer over the whole mesh, under the three, or away again.
                1 => {
                    let (resource, start, len) = whole(mesh);
                    if under.insert(mesh) {
                        crate::shadow::register(resource, start, len);
                    } else {
                        under.remove(&mesh);
                        crate::shadow::unregister(resource, start);
                    }
                }
                // With one buffer over the mesh: one of the three goes, and that one answers for it.
                2 if under.contains(&mesh) => crate::shadow::unregister(at, at as u64),
                2 => crate::shadow::register(at, at as u64, len as u64),
                _ => {
                    let write = at + next(len / 256) * 256;
                    // SAFETY: the title's memory, which nothing reads now.
                    unsafe { (write as *mut [u64; 32]).write([next(usize::MAX) as u64; 32]) };
                }
            }
            // (Never in no buffer at all: a window outside buffers would answer.)
            if !under.contains(&mesh) {
                for (offset, len) in PARTS {
                    let at = mesh + offset;
                    if !crate::shadow::meets_registered(at, 1) {
                        crate::shadow::register(at, at as u64, len as u64);
                    }
                }
            }
        }
        let bound: Vec<Vec<u64>> = std::thread::scope(|s| {
            let threads: Vec<_> = recorders
                .iter()
                .map(|r| {
                    let scene = &scene;
                    s.spawn(move || {
                        BOUND.take();
                        for at in 0..LISTS {
                            r.record(scene, frame, at);
                        }
                        BOUND.take()
                    })
                })
                .collect();
            threads.into_iter().map(|t| t.join().unwrap()).collect()
        });
        let all: Vec<This> = recorders.iter().flat_map(|r| r.lists.iter().map(|l| l[1].0)).collect();
        crate::host::sendprep::execute(host, &all, crate::queues::GRAPHICS);
        // What the title named, in the order it named it.
        for (number, bound) in bound.iter().enumerate() {
            assert_eq!(bound.len(), LISTS * DRAWS * PARTS.len());
            let named = (0..LISTS * DRAWS).flat_map(|draw| {
                let mesh = scene.mesh(number * LISTS + draw / DRAWS, draw % DRAWS);
                PARTS.map(|(offset, len)| (mesh + offset, len))
            });
            for (&gpu, (at, len)) in bound.iter().zip(named) {
                let copy = crate::shadow::find(at as u64, len as u64).expect("a copy");
                assert_eq!(gpu, copy.gpu(at as u64), "frame {frame}: {at:#x} is bound at its copy");
                if looked_at % 7 == 0 {
                    // SAFETY: a live buffer the processor maps, read where the copy has the ask's bytes;
                    // the title's memory, which nothing writes now.
                    unsafe {
                        let mut data = std::ptr::null_mut();
                        copy.buffer.Map(0, None, Some(&mut data)).expect("a copy the processor reads");
                        let here = copy.gpu(at as u64) - copy.buffer.GetGPUVirtualAddress();
                        let copied = std::slice::from_raw_parts(data.cast::<u8>().add(here as usize), len);
                        let wrote = std::slice::from_raw_parts(at as *const u8, len);
                        assert!(copied == wrote, "frame {frame}: {at:#x}+{len:#x} is not as the title wrote it");
                        copy.buffer.Unmap(0, None);
                    }
                }
                looked_at += 1;
            }
        }
        crate::frame::next();
    }
    assert!(looked_at > 80_000);
    let calls: Vec<String> = CALLS
        .iter()
        .enumerate()
        .map(|(n, c)| (n, c.load(Relaxed)))
        .filter(|c| c.1 > 0)
        .map(|(n, c)| format!("{n}: {c}"))
        .collect();
    eprintln!("COMMANDS {}", calls.join(", "));
}
