//! Mesh draws recorded through the title's list functions on a card without mesh shaders: whether
//! a run of them (`crate::draw::meshemu`), whose dispatches go into a part of the list ahead of
//! its draws, gives the picture that draws recorded one by one do, and mesh shaders where the
//! device has them; and whether a wait stands wherever a card that runs work side by side needs
//! one, which no picture of a software device shows (`crate::draw::meshemu::order`).

use std::sync::Arc;

use larp_shader::emit::mesh_programs::{
    LANES, PRIMITIVES, Pixel, READ_SLOT, emulating, pixel, plain_vertex, reading_mesh, writer,
};
use windows::Win32::Foundation::RECT;
use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT_R32_UINT, DXGI_FORMAT_R32G32B32A32_FLOAT, DXGI_SAMPLE_DESC};
use windows::core::{IUnknown, Interface};

use super::*;
use crate::barriers::legacy;
use crate::draw::meshemu::test_support::*;
use crate::draw::meshemu::{At, RUNS, Runs, order};
use crate::host::Host;
use crate::mesh_counts::{self, What, counted};
use crate::pipeline::host::meshemu::test_support::title_pipeline;
use crate::resource::{self, HostTexture};

/// A title texture lists draw into, and the title's view of it; and the title's buffer of
/// indirect arguments, with a signature for records of a mesh dispatch every [`STRIDE`] bytes.
struct Target {
    owner: IUnknown,
    texture: Arc<HostTexture>,
    view: Box<[u64; 16]>,
    arguments: IUnknown,
    signature: IUnknown,
}

const STRIDE: u64 = 16;
/// Where the buffer holds counts of records.
const COUNTERS: u64 = 48 << 10;

/// The title's committed resource of `desc`.
fn committed(desc: &D3D12_RESOURCE_DESC, state: D3D12_RESOURCE_STATES) -> IUnknown {
    let heap = D3D12_HEAP_PROPERTIES {
        Type: D3D12_HEAP_TYPE_DEFAULT,
        CreationNodeMask: 1,
        VisibleNodeMask: 1,
        ..Default::default()
    };
    let mut raw = std::ptr::null();
    let made = resource::create_committed(
        std::ptr::null(),
        std::ptr::from_ref(&heap).cast(),
        0,
        std::ptr::from_ref(desc).cast(),
        state.0 as u32,
        std::ptr::null(),
        &resource::PAGEABLE_IIDS[0],
        &mut raw,
    );
    assert_eq!(made, S_OK);
    // SAFETY: the title's interface just made, whose reference this takes.
    unsafe { IUnknown::from_raw(raw.cast_mut().cast()) }
}

impl Target {
    fn new() -> Target {
        let desc = D3D12_RESOURCE_DESC {
            Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
            Width: u64::from(SIZE),
            Height: SIZE,
            DepthOrArraySize: 1,
            MipLevels: 1,
            Format: DXGI_FORMAT_R32G32B32A32_FLOAT,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Flags: D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET,
            ..Default::default()
        };
        let owner = committed(&desc, D3D12_RESOURCE_STATE_RENDER_TARGET);
        let raw: This = owner.as_raw().cast_const().cast();
        let mut view = Box::new([0u64; 16]);
        crate::descriptor::create_rtv(std::ptr::null(), raw, std::ptr::null(), view.as_mut_ptr() as u64);
        let desc = D3D12_RESOURCE_DESC {
            Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
            Width: 64 << 10,
            Height: 1,
            DepthOrArraySize: 1,
            MipLevels: 1,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
            Flags: D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS,
            ..Default::default()
        };
        let arguments = committed(&desc, D3D12_RESOURCE_STATE_COMMON);
        let argument =
            D3D12_INDIRECT_ARGUMENT_DESC { Type: D3D12_INDIRECT_ARGUMENT_TYPE_DISPATCH_MESH, ..Default::default() };
        let desc = D3D12_COMMAND_SIGNATURE_DESC {
            ByteStride: STRIDE as u32,
            NumArgumentDescs: 1,
            pArgumentDescs: &argument,
            NodeMask: 0,
        };
        let mut signature = std::ptr::null();
        let made = crate::signature::create(
            std::ptr::null(),
            std::ptr::from_ref(&desc).cast(),
            std::ptr::null(),
            &resource::PAGEABLE_IIDS[0],
            &mut signature,
        );
        assert_eq!(made, S_OK);
        // SAFETY: as above.
        let signature = unsafe { IUnknown::from_raw(signature.cast_mut().cast()) };
        Target { owner, texture: resource::host_copy(raw).expect("a host texture"), view, arguments, signature }
    }

    /// The title's address of record `i` of its arguments.
    fn record_at(&self, i: u32) -> u64 {
        let (at, _) = resource::buffer_bytes(self.arguments.as_raw().cast_const().cast()).expect("a buffer");
        at as u64 + u64::from(i) * STRIDE
    }

    /// The title writes records `i` on, each of so many groups, and [`Target::draws`] them.
    fn indirect(&self, this: This, i: u32, groups: &[u32]) {
        self.write(i, groups);
        self.draws(this, i, groups.len() as u32, None);
    }

    fn write(&self, i: u32, groups: &[u32]) {
        for (k, &groups) in groups.iter().enumerate() {
            // SAFETY: the title's memory of the buffer, which holds this many records.
            unsafe { (self.record_at(i + k as u32) as *mut [u32; 4]).write([groups, 1, 1, 0]) };
        }
    }

    /// An indirect draw of `records` records from `i` on, or of as many as `count` says.
    fn draws(&self, this: This, i: u32, records: u32, count: Option<u32>) {
        let buffer = self.arguments.as_raw().cast_const().cast();
        let counter = match count {
            Some(n) => {
                // SAFETY: as above.
                unsafe { ((self.record_at(0) + COUNTERS + 4 * u64::from(i)) as *mut u32).write(n) };
                buffer
            }
            None => std::ptr::null(),
        };
        let signature = self.signature.as_raw().cast_const().cast();
        let offsets = (u64::from(i) * STRIDE, COUNTERS + 4 * u64::from(i));
        execute_indirect(this, signature, records, buffer, offsets.0, counter, offsets.1);
    }

    /// The buffer of arguments is memory the GPU owns: what a shader or a copy on the card writes.
    fn is_the_gpus(&self) {
        let (at, bytes) = resource::buffer_bytes(self.arguments.as_raw().cast_const().cast()).expect("a buffer");
        assert!(
            crate::regions::owned(at as usize, bytes as usize) || crate::regions::take(at as usize, bytes as usize)
        );
    }

    /// Two indirect draws, of records 0 and 1, whose mesh program reads its tint at [`TINT`].
    fn two_reading(&self, this: This) {
        set_pipeline(this, reading());
        constants(this, full(0.0));
        state::graphics_view(this, u32::from(READ_SLOT), self.record_at(TINT));
        for i in 0..2 {
            self.draws(this, i, 1, None);
        }
    }

    fn handle(&self) -> u64 {
        self.view.as_ptr() as u64
    }

    /// Cleared, and set with a viewport over all of it.
    fn set(&self, this: This) {
        clear_rtv(this, self.handle(), &[0.0; 4], 0, std::ptr::null());
        state::targets(this, 1, &self.handle(), 0, std::ptr::null());
        self.view(this);
    }

    /// The viewport and the topology it is drawn into with.
    fn view(&self, this: This) {
        let size = SIZE as f32;
        state::viewports(this, 1, &D3D12_VIEWPORT { Width: size, Height: size, MaxDepth: 1.0, ..Default::default() });
        state::scissors(this, 1, &RECT { left: 0, top: 0, right: SIZE as i32, bottom: SIZE as i32 });
        state::topology(this, 4);
    }

    fn picture(&self, host: &Host) -> Picture {
        const DRAWN: u32 = D3D12_RESOURCE_STATE_RENDER_TARGET.0 as u32;
        const COPIED: u32 = D3D12_RESOURCE_STATE_COPY_SOURCE.0 as u32;
        let list = host.new_list().expect("a host list");
        let raw: This = self.owner.as_raw().cast_const().cast();
        crate::barriers::title_transition(&list, raw as usize, u32::MAX, DRAWN, COPIED);
        list.uses(raw, &self.texture, COPIED);
        let picture = copied(host, &list, &self.texture.texture);
        crate::barriers::title_transition(&list, raw as usize, u32::MAX, COPIED, DRAWN);
        list.close();
        host.execute(&[&list]);
        picture()
    }
}

impl Drop for Target {
    fn drop(&mut self) {
        if let Some((at, _)) = resource::buffer_bytes(self.arguments.as_raw().cast_const().cast()) {
            crate::regions::untake(at as usize);
        }
    }
}

/// The title's view heap, which a root unordered access view needs one of to be bound. One for the
/// thread: what the layer makes for a heap that lists bind goes as frames are presented, and
/// nothing presents here.
fn view_heap() -> IUnknown {
    thread_local! {
        static HEAP: IUnknown = new_view_heap();
    }
    HEAP.with(IUnknown::clone)
}

fn new_view_heap() -> IUnknown {
    // (behind the description the heap's memory, which newer titles give: none)
    let desc = [
        D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV.0 as u32,
        64,
        D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE.0 as u32,
        0,
        0,
        0,
        0,
        0,
    ];
    let id = ID3D12DescriptorHeap::IID;
    let iid = object::guid(id.data1, id.data2, id.data3, id.data4);
    let mut raw = std::ptr::null();
    assert_eq!(crate::descriptor::create_heap(std::ptr::null(), desc.as_ptr().cast(), &iid, &mut raw), S_OK);
    // SAFETY: the title's interface just made, whose reference this takes.
    unsafe { IUnknown::from_raw(raw.cast_mut().cast()) }
}

/// A title list `record` recorded, closed.
struct Recorded(IUnknown);

fn recorded(record: impl FnOnce(This)) -> Recorded {
    let (mut allocator, mut list) = (std::ptr::null(), std::ptr::null());
    assert_eq!(create_allocator(std::ptr::null(), 0, &ALLOCATOR_IIDS[0], &mut allocator), S_OK);
    assert_eq!(create_list(std::ptr::null(), 0, 0, allocator, std::ptr::null(), &LIST_IIDS[0], &mut list), S_OK);
    // SAFETY: the title's interfaces just made, whose references these take.
    let (_allocator, owner) =
        unsafe { (IUnknown::from_raw(allocator.cast_mut().cast()), IUnknown::from_raw(list.cast_mut().cast())) };
    record(list);
    assert_eq!(close(list), S_OK);
    Recorded(owner)
}

/// Runs `lists` in one submission; the numbers of the host lists they were, in the order they ran.
fn submitted(host: &Host, lists: &[Recorded]) -> Vec<u64> {
    let lists: Vec<This> = lists.iter().map(|l| l.0.as_raw().cast_const().cast()).collect();
    let (taken, order) = detach(&lists);
    let run: Vec<&crate::host::HostList> = order.iter().map(|&i| &taken[i].host).collect();
    host.execute(&run);
    // SAFETY: a plain query.
    unsafe { host.device.GetDeviceRemovedReason() }.expect("the device");
    let ran = run.iter().map(|list| list.id()).collect();
    recycle(taken, &order);
    ran
}

fn constants(this: This, words: [u32; 4]) {
    state::graphics_constants(this, 0, 4, words.as_ptr(), 0);
}

/// A pipeline of the mesh program that takes its tint from the buffer at [`READ_SLOT`].
fn reading() -> This {
    once_a_thread("reading", || {
        let ms = reading_mesh(PLAIN, larp_shader::emit::mesh_emulated());
        title_pipeline(vec![("mesh", ms), ("pixel", pixel(Pixel::Colour))], DXGI_FORMAT_R32G32B32A32_FLOAT)
    })
}

fn writing() -> This {
    once_a_thread("writing", || title_pipeline(vec![("compute", writer())], DXGI_FORMAT_R32G32B32A32_FLOAT))
}

fn plain() -> This {
    once_a_thread("plain", || {
        let stages = vec![("vertex", plain_vertex()), ("pixel", pixel(Pixel::Colour))];
        title_pipeline(stages, DXGI_FORMAT_R32G32B32A32_FLOAT)
    })
}

/// The title's barrier for all buffers between two uses.
fn buffer_barrier(
    this: This,
    from: (D3D12_BARRIER_SYNC, D3D12_BARRIER_ACCESS),
    to: (D3D12_BARRIER_SYNC, D3D12_BARRIER_ACCESS),
) {
    let barrier = D3D12_BUFFER_BARRIER {
        SyncBefore: from.0,
        SyncAfter: to.0,
        AccessBefore: from.1,
        AccessAfter: to.1,
        Size: u64::MAX,
        ..Default::default()
    };
    let group = D3D12_BARRIER_GROUP {
        Type: D3D12_BARRIER_TYPE_BUFFER,
        NumBarriers: 1,
        Anonymous: D3D12_BARRIER_GROUP_0 { pBufferBarriers: &barrier },
    };
    barrier_groups(this, 1, std::ptr::from_ref(&group).cast());
}

const COMPUTE_WRITES: (D3D12_BARRIER_SYNC, D3D12_BARRIER_ACCESS) =
    (D3D12_BARRIER_SYNC_COMPUTE_SHADING, D3D12_BARRIER_ACCESS_UNORDERED_ACCESS);
/// The stages the title's mesh programs run in, which the compute stage is none of.
const MESH_READS: (D3D12_BARRIER_SYNC, D3D12_BARRIER_ACCESS) =
    (D3D12_BARRIER_SYNC_VERTEX_SHADING, D3D12_BARRIER_ACCESS_CONSTANT_BUFFER);

const ARGUMENT_READS: (D3D12_BARRIER_SYNC, D3D12_BARRIER_ACCESS) =
    (D3D12_BARRIER_SYNC_EXECUTE_INDIRECT, D3D12_BARRIER_ACCESS_INDIRECT_ARGUMENT);

/// The compute program writes `value` to the first word at `address`, between the title's
/// barriers.
fn write_by_compute(this: This, pipeline: This, address: u64, value: f32) {
    write_between(this, pipeline, address, value.to_bits(), MESH_READS);
}

fn write_between(
    this: This,
    pipeline: This,
    address: u64,
    value: u32,
    reads: (D3D12_BARRIER_SYNC, D3D12_BARRIER_ACCESS),
) {
    set_pipeline(this, pipeline);
    state::compute_constants(this, 0, 4, [value, 0, 0, 0].as_ptr(), 0);
    state::compute_uav(this, u32::from(READ_SLOT), address);
    buffer_barrier(this, reads, COMPUTE_WRITES);
    state::dispatch(this, 1, 1, 1);
    buffer_barrier(this, COMPUTE_WRITES, reads);
}

type Record = fn(This, &Target, &mut Memory);

/// A scene, and what its emulation records: dispatches, waits, draws and host lists more than one.
struct Scene {
    name: &'static str,
    record: Record,
    /// What the title records into another list of the same submission.
    then: Option<Record>,
    whole: Option<Whole>,
    /// The picture is another if nothing ends the runs.
    ends: bool,
}

/// Dispatches, waits, draws and host lists more than one of a scene in runs; and its waits and
/// lists without enhanced barriers, where the first draw of a run is behind a cut as well.
type Whole = ([u64; 4], [u64; 2]);

const fn scene(name: &'static str, record: Record, whole: Option<Whole>, ends: bool) -> Scene {
    Scene { name, record, then: None, whole, ends }
}

const SCENES: [Scene; 20] = [
    scene(
        "one draw",
        |this, target, _| {
            target.set(this);
            set_pipeline(this, pipeline(PLAIN, Pixel::Colour));
            constants(this, full(1.0));
            state::dispatch_mesh(this, 3, 1, 1);
        },
        Some(([1, 2, 1, 0], [2, 1])),
        false,
    ),
    scene(
        "200 draws",
        |this, target, _| {
            target.set(this);
            set_pipeline(this, pipeline(PLAIN, Pixel::Colour));
            for i in 0..200u32 {
                constants(this, [LANES, PRIMITIVES >> (i % 4), (i % 3) << 31, (i as f32).to_bits()]);
                state::dispatch_mesh(this, 1 + i % 4, 1, 1);
            }
        },
        Some(([200, 3, 200, 1], [2, 1])),
        false,
    ),
    scene(
        "draws of several programs",
        |this, target, _| {
            target.set(this);
            let made = [pipeline(DYNAMIC, Pixel::Colour), pipeline(FACETS, Pixel::Facet)];
            for i in 0..9u32 {
                set_pipeline(this, made[(i / 2 % 2) as usize]);
                constants(this, [LANES - 4 * i, PRIMITIVES - 2 * i, (i % 3) << 31, (i as f32).to_bits()]);
                state::dispatch_mesh(this, 4 - i % 3, 1, 1);
            }
        },
        Some(([9, 3, 9, 1], [2, 1])),
        false,
    ),
    scene(
        "plain draws between mesh draws",
        |this, target, memory| {
            target.set(this);
            let (mesh, plain) = (pipeline(PLAIN, Pixel::Colour), plain());
            let at = memory.write(2048, &[3, 4, 5]);
            let view = D3D12_INDEX_BUFFER_VIEW { BufferLocation: at, SizeInBytes: 12, Format: DXGI_FORMAT_R32_UINT };
            state::index_buffer(this, std::ptr::from_ref(&view).cast());
            for i in 0..6u32 {
                set_pipeline(this, mesh);
                constants(this, [LANES, PRIMITIVES >> (i % 2), 1 << 31, (i as f32).to_bits()]);
                state::dispatch_mesh(this, 4 - i % 3, 1, 1);
                set_pipeline(this, plain);
                if i == 1 {
                    state::draw(this, 3, 1, 0, 0);
                } else if i == 3 {
                    state::draw_indexed(this, 3, 1, 0, 0, 0);
                }
            }
        },
        Some(([6, 3, 6, 1], [2, 1])),
        false,
    ),
    scene(
        "more output than the arena holds",
        |this, target, _| {
            target.set(this);
            set_pipeline(this, pipeline(PLAIN, Pixel::Colour));
            for i in 0..7u32 {
                constants(this, [LANES, PRIMITIVES, (i & 1) << 31, (i as f32).to_bits()]);
                state::dispatch_mesh(this, if i == 4 { 2_500 } else { 500 }, 1, 1);
            }
        },
        None,
        false,
    ),
    scene(
        "a compute pass writes what later draws read",
        |this, target, memory| {
            target.set(this);
            let (mesh, compute) = (reading(), writing());
            let at = memory.write(4096, &[1f32.to_bits()]);
            for i in 0..3u32 {
                set_pipeline(this, mesh);
                constants(this, full(0.0));
                state::graphics_view(this, u32::from(READ_SLOT), at);
                state::dispatch_mesh(this, 4 - i, 1, 1);
                state::dispatch_mesh(this, 3 - i, 1, 1);
                write_by_compute(this, compute, at, 5.0 + i as f32);
            }
            set_pipeline(this, mesh);
            state::dispatch_mesh(this, 1, 1, 1);
        },
        None,
        true,
    ),
    // (the layer makes this copy ahead of the submission's lists, whatever is recorded before it)
    scene(
        "a copy between draws",
        |this, target, memory| {
            target.set(this);
            let at = memory.write(4096, &[1f32.to_bits()]);
            let (from, compute) = (memory.write(8192, &[2f32.to_bits()]), writing());
            // (on the card alone: the copy's source is written there first)
            write_by_compute(this, compute, from, 9.0);
            write_by_compute(this, compute, at, 3.0);
            set_pipeline(this, reading());
            constants(this, full(0.0));
            state::graphics_view(this, u32::from(READ_SLOT), at);
            state::dispatch_mesh(this, 4, 1, 1);
            state::dispatch_mesh(this, 3, 1, 1);
            let copy = (D3D12_BARRIER_SYNC_COPY, D3D12_BARRIER_ACCESS_COPY_DEST);
            buffer_barrier(this, MESH_READS, copy);
            copy_memory(this, at, from, 4, 0);
            buffer_barrier(this, copy, MESH_READS);
            state::dispatch_mesh(this, 2, 1, 1);
        },
        None,
        false,
    ),
    scene(
        "constants in the list's upload memory",
        |this, target, _| {
            target.set(this);
            set_pipeline(this, reading());
            constants(this, full(0.0));
            for i in 0..6u32 {
                let block = allocate_upload(this, 256, 256);
                assert!(!block.is_null());
                // SAFETY: 256 bytes the list just gave out.
                unsafe { block.cast::<f32>().write(1.0 + i as f32) };
                state::graphics_view(this, u32::from(READ_SLOT), block as u64);
                state::dispatch_mesh(this, 4 - i % 4, 1, 1);
            }
        },
        Some(([6, 3, 6, 1], [2, 1])),
        false,
    ),
    scene(
        "the title's compute state over mesh draws",
        |this, target, memory| {
            target.set(this);
            let (mesh, compute) = (reading(), writing());
            let at = memory.write(4096, &[1f32.to_bits()]);
            state::compute_constants(this, 0, 4, [7f32.to_bits(), 0, 0, 0].as_ptr(), 0);
            state::compute_uav(this, u32::from(READ_SLOT), at);
            set_pipeline(this, mesh);
            constants(this, full(0.0));
            state::graphics_view(this, u32::from(READ_SLOT), at);
            for i in 0..3 {
                state::dispatch_mesh(this, 4 - i, 1, 1);
            }
            buffer_barrier(this, MESH_READS, COMPUTE_WRITES);
            set_pipeline(this, compute);
            state::dispatch(this, 1, 1, 1);
            buffer_barrier(this, COMPUTE_WRITES, MESH_READS);
            set_pipeline(this, mesh);
            for i in 0..3 {
                state::dispatch_mesh(this, 3 - i, 1, 1);
            }
        },
        None,
        true,
    ),
    scene(
        "a target set and a clear within the draws",
        |this, target, _| {
            target.set(this);
            set_pipeline(this, pipeline(PLAIN, Pixel::Colour));
            for i in 0..8u32 {
                constants(this, [LANES, PRIMITIVES >> (i % 4), 0, (i as f32).to_bits()]);
                if i == 2 {
                    target.set(this);
                } else if i == 5 {
                    state::targets(this, 1, &target.handle(), 0, std::ptr::null());
                }
                state::dispatch_mesh(this, 1 + i % 4, 1, 1);
            }
        },
        None,
        false,
    ),
    scene(
        "no groups within the draws",
        |this, target, _| {
            target.set(this);
            set_pipeline(this, pipeline(PLAIN, Pixel::Colour));
            for i in 0..6u32 {
                constants(this, [LANES, PRIMITIVES, 0, (i as f32).to_bits()]);
                state::dispatch_mesh(this, i % 3, 1, 1);
            }
        },
        Some(([4, 3, 4, 1], [2, 1])),
        false,
    ),
    scene(
        "one indirect draw",
        |this, target, _| {
            target.set(this);
            set_pipeline(this, pipeline(PLAIN, Pixel::Colour));
            constants(this, full(1.0));
            target.indirect(this, 0, &[3]);
        },
        Some(([2, 3, 1, 0], [3, 2])),
        false,
    ),
    scene(
        "200 indirect draws",
        |this, target, _| {
            target.set(this);
            set_pipeline(this, pipeline(PLAIN, Pixel::Colour));
            for i in 0..200u32 {
                constants(this, [LANES, PRIMITIVES >> (i % 4), (i % 3) << 31, (i as f32).to_bits()]);
                target.indirect(this, i, &[i % 5]);
            }
        },
        // (Four times what they ask for is more than one arena of the tests.)
        Some(([400, 10, 200, 4], [8, 4])),
        false,
    ),
    scene(
        "indirect and direct draws in turns",
        |this, target, _| {
            target.set(this);
            let made = [pipeline(DYNAMIC, Pixel::Colour), pipeline(FACETS, Pixel::Facet)];
            for i in 0..12u32 {
                set_pipeline(this, made[(i / 2 % 2) as usize]);
                constants(this, [LANES - 4 * i, PRIMITIVES - 2 * i, (i % 3) << 31, (i as f32).to_bits()]);
                match i % 3 {
                    0 => target.indirect(this, 8 * i, &[4 - i % 4]),
                    1 => state::dispatch_mesh(this, 4 - i % 3, 1, 1),
                    _ => {
                        // (the last is past the count)
                        target.write(8 * i, &[0, 2, 1, 4]);
                        target.draws(this, 8 * i, 4, Some(3));
                    }
                }
            }
        },
        Some(([32, 5, 12, 2], [4, 2])),
        false,
    ),
    scene(
        "indirect draws behind direct ones",
        |this, target, _| {
            target.set(this);
            set_pipeline(this, pipeline(PLAIN, Pixel::Colour));
            for i in 0..9u32 {
                constants(this, [LANES, PRIMITIVES >> (i % 4), (i % 2) << 31, (i as f32).to_bits()]);
                if i < 4 {
                    state::dispatch_mesh(this, 4 - i % 4, 1, 1);
                } else {
                    target.indirect(this, i, &[4 - i % 4]);
                }
            }
        },
        Some(([14, 5, 9, 2], [4, 2])),
        false,
    ),
    scene(
        "plain draws between indirect ones",
        |this, target, _| {
            target.set(this);
            let (mesh, plain) = (pipeline(DYNAMIC, Pixel::Colour), plain());
            for i in 0..6u32 {
                set_pipeline(this, mesh);
                constants(this, [LANES, PRIMITIVES >> (i % 2), 1 << 31, (i as f32).to_bits()]);
                target.indirect(this, i, &[4 - i % 3]);
                set_pipeline(this, plain);
                if i == 1 || i == 3 {
                    state::draw(this, 3, 1, 0, 0);
                }
            }
        },
        Some(([12, 5, 6, 2], [4, 2])),
        false,
    ),
    scene(
        "more indirect output than the arena holds",
        |this, target, _| {
            target.set(this);
            let (many, large) = (pipeline(PLAIN, Pixel::Colour), pipeline(DYNAMIC, Pixel::Colour));
            for i in 0..41u32 {
                set_pipeline(this, if i == 30 { large } else { many });
                constants(this, [LANES, PRIMITIVES, (i & 1) << 31, (i as f32).to_bits()]);
                target.indirect(this, i, &[if i == 30 { 1_200 } else { 60 + i % 3 }]);
            }
        },
        None,
        false,
    ),
    scene(
        "a compute pass writes the arguments of later draws",
        |this, target, _| {
            target.set(this);
            let (mesh, compute) = (pipeline(PLAIN, Pixel::Colour), writing());
            target.write(0, &[1, 1]);
            for i in 0..3u32 {
                write_between(this, compute, target.record_at(0), 1 + i, ARGUMENT_READS);
                write_between(this, compute, target.record_at(1), 4 - i, ARGUMENT_READS);
                set_pipeline(this, mesh);
                for k in 0..2 {
                    constants(this, [LANES, PRIMITIVES >> k, k << 31, ((2 * i + k) as f32).to_bits()]);
                    target.draws(this, k, 1, None);
                }
            }
        },
        None,
        true,
    ),
    scene(
        "a compute pass writes what later indirect draws read",
        |this, target, memory| {
            target.set(this);
            let (mesh, compute) = (reading(), writing());
            let at = memory.write(4096, &[1f32.to_bits()]);
            for i in 0..3u32 {
                write_by_compute(this, compute, at, 5.0 + i as f32);
                set_pipeline(this, mesh);
                constants(this, full(0.0));
                state::graphics_view(this, u32::from(READ_SLOT), at);
                target.indirect(this, 2 * i, &[4 - i]);
                target.indirect(this, 2 * i + 1, &[3 - i]);
            }
        },
        None,
        true,
    ),
    // One buffer of the GPU's in one submission: written by shaders, read as arguments and by the
    // mesh program, and then copied into on the card and read as both again.
    Scene {
        then: Some(|this, target, memory| {
            state::targets(this, 1, &target.handle(), 0, std::ptr::null());
            target.view(this);
            let copy = (D3D12_BARRIER_SYNC_COPY, D3D12_BARRIER_ACCESS_COPY_DEST);
            for reads in [MESH_READS, ARGUMENT_READS] {
                buffer_barrier(this, reads, copy);
            }
            copy_memory(this, target.record_at(0), memory.at(4096), 4, 0);
            copy_memory(this, target.record_at(TINT), memory.at(4100), 4, 0);
            for reads in [MESH_READS, ARGUMENT_READS] {
                buffer_barrier(this, copy, reads);
            }
            target.two_reading(this);
        }),
        ..scene(
            "arguments and what is read, written and copied",
            |this, target, memory| {
                target.set(this);
                target.is_the_gpus();
                let (from, compute) = (memory.write(4096, &[0, 0]), writing());
                // What the second list copies: two groups, and another tint.
                write_between(this, compute, from, 2, MESH_READS);
                write_between(this, compute, from + 4, 9f32.to_bits(), MESH_READS);
                for (i, groups) in [(0, 4), (1, 1)] {
                    for (word, value) in [(0, groups), (1, 1), (2, 1)] {
                        write_between(this, compute, target.record_at(i) + 4 * word, value, ARGUMENT_READS);
                    }
                }
                write_by_compute(this, compute, target.record_at(TINT), 3.0);
                target.two_reading(this);
            },
            None,
            false,
        )
    },
];

/// The place among the records of what [`reading`] reads there.
const TINT: u32 = 256;

/// What a frame of a scene was.
struct Drawn {
    picture: Picture,
    /// Dispatches, waits, draws, bytes and host lists more of the emulation.
    counts: [u64; 5],
    /// Host lists.
    parts: usize,
    /// Groups that found no place.
    lost: u64,
    /// The waits that are missing (`order::missing`).
    missing: Vec<String>,
}

/// The title's memory from frame to frame.
struct Title {
    target: Target,
    memory: Memory,
    heap: IUnknown,
    /// The time of its last frame.
    now: std::time::Instant,
}

impl Title {
    fn new() -> Title {
        // (What another title's draws asked for says nothing of this one's.)
        mesh_counts::test_support::begin();
        Title { target: Target::new(), memory: Memory::new(), heap: view_heap(), now: std::time::Instant::now() }
    }

    /// A frame that is `record`, waited for, `step` after the last. The places the card gave its
    /// indirect draws are looked at.
    fn frame(
        &mut self,
        host: &Host,
        step: std::time::Duration,
        record: impl FnOnce(This, &Target, &mut Memory),
    ) -> Drawn {
        self.frame_of(host, step, record, None)
    }

    /// [`Title::frame`] of two lists, if there is a second.
    fn frame_of(
        &mut self,
        host: &Host,
        step: std::time::Duration,
        record: impl FnOnce(This, &Target, &mut Memory),
        then: Option<Record>,
    ) -> Drawn {
        let (before, lost) = (counts(), counted(What::Lost));
        order::taken();
        let heap = self.heap.as_raw().cast_const().cast();
        let mut lists = vec![recorded(|this| {
            state::heaps(this, 1, &heap);
            record(this, &self.target, &mut self.memory);
        })];
        lists.extend(then.map(|then| {
            recorded(|this| {
                state::heaps(this, 1, &heap);
                then(this, &self.target, &mut self.memory);
            })
        }));
        let ran = submitted(host, &lists);
        self.now += step;
        let mut places = mesh_counts::test_support::frame_at(self.now);
        places.sort_unstable();
        for pair in places.windows(2) {
            let [(run, at, units), (next, begins, _)] = pair else { continue };
            assert!(run != next || at + units <= *begins, "places of one run meet: {pair:?}");
        }
        for (run, at, units) in &places {
            let alone = places.iter().filter(|p| p.0 == *run).count() == 1;
            assert!(alone || (SHARED.contains(at) && *units <= SHARED.end), "{places:?}");
        }
        let after = counts();
        Drawn {
            picture: self.target.picture(host),
            counts: std::array::from_fn(|i| after[i] - before[i]),
            parts: ran.len(),
            lost: counted(What::Lost) - lost,
            missing: order::missing(&order::taken(), &ran),
        }
    }
}

const STEP: std::time::Duration = std::time::Duration::from_millis(16);

/// The last of `frames` frames of `record`, before which nothing is known of its indirect draws.
fn drawn(host: &Host, record: Record, frames: u32) -> Drawn {
    drawn_of(host, (record, None), frames)
}

/// [`drawn`] of two lists, if there is a second.
fn drawn_of(host: &Host, (record, then): (Record, Option<Record>), frames: u32) -> Drawn {
    let mut title = Title::new();
    for _ in 1..frames {
        title.frame_of(host, STEP, record, then);
    }
    title.frame_of(host, STEP, record, then)
}

fn with_runs<T>(runs: Runs, f: impl FnOnce() -> T) -> T {
    let was = RUNS.replace(runs);
    let t = emulating(true, f);
    RUNS.set(was);
    t
}

fn differ(a: &Picture, b: &Picture) -> usize {
    a.iter().zip(b).filter(|(a, b)| a != b).count()
}

/// Runs of mesh draws give the picture draws recorded one by one give, and mesh shaders where the
/// device has them; and where the title writes what a later draw reads, another one if the run is
/// not ended there.
#[test]
#[ignore = "requires D3D12; compares with mesh shaders where the device has them"]
fn runs_of_mesh_draws_give_the_same_picture_as_draws_one_by_one() {
    let Some(host) = crate::host::host() else {
        eprintln!("skipped: no D3D12 device");
        return;
    };
    let mut wrong = Vec::new();
    for Scene { name: scene, record, then, whole, ends } in SCENES {
        let record = (record, then);
        let mut lacking = Vec::new();
        let mut say = |how: &str, d: &Drawn| {
            let [dispatches, waits, draws, bytes, _] = d.counts;
            eprintln!(
                "  {how}: {dispatches} dispatches, {waits} waits, {draws} draws, {bytes} bytes, {} host lists",
                d.parts
            );
            if d.lost > 0 {
                lacking.push(format!("{scene}, {how}: {} groups lost", d.lost));
            }
            if let Some(first) = d.missing.first() {
                lacking.push(format!("{scene}, {how}: {} waits missing, the first: {first}", d.missing.len()));
            }
        };
        let single = with_runs(Runs::Single, || drawn_of(host, record, 1));
        let covered = single.picture.iter().filter(|t| **t != [0; 4]).count();
        eprintln!("{scene}: {covered} texels, picture {}", name(&single.picture));
        say("one by one", &single);
        // In the first frame nothing is known of the indirect draws; the second is like all after.
        let indirect = scene.contains("indirect") || scene.contains("arguments");
        let first = indirect.then(|| with_runs(Runs::Whole, || drawn_of(host, record, 1)));
        if let Some(first) = &first {
            say("in runs, first frame", first);
        }
        let runs = with_runs(Runs::Whole, || drawn_of(host, record, if indirect { 2 } else { 1 }));
        say("in runs", &runs);
        assert_eq!(single.counts[4], 0, "{scene}");
        if covered == 0 {
            wrong.push(format!("{scene}: draws nothing"));
        }
        for (how, other) in [("the first frame", first.as_ref()), ("runs", Some(&runs))] {
            let differ = other.map_or(0, |other| differ(&single.picture, &other.picture));
            if differ > 0 {
                wrong.push(format!("{scene}: {differ} texels differ in {how}"));
            }
        }
        if indirect {
            let two = with_runs(Runs::InTwo, || drawn_of(host, record, 2));
            say("in runs of two parts", &two);
            let differ = differ(&single.picture, &two.picture);
            if differ > 0 {
                wrong.push(format!("{scene}: {differ} texels differ in runs of two parts"));
            }
        }
        wrong.append(&mut lacking);
        let [dispatches, waits, draws, _, lists] = runs.counts;
        let whole = whole.map(|(whole, old)| match legacy::on() {
            true => [whole[0], old[0], whole[2], old[1]],
            false => whole,
        });
        if whole.is_some_and(|whole| whole != [dispatches, waits, draws, lists]) {
            wrong.push(format!("{scene}: records {:?}, not {whole:?}", [dispatches, waits, draws, lists]));
        }
        if waits > single.counts[1] {
            wrong.push(format!("{scene}: {waits} waits in runs, {} one by one", single.counts[1]));
        }
        if ends {
            let endless = with_runs(Runs::Endless, || drawn_of(host, record, if indirect { 2 } else { 1 }));
            let differ = differ(&single.picture, &endless.picture);
            eprintln!("  in runs nothing ends: {differ} texels differ");
            if differ == 0 {
                wrong.push(format!("{scene}: does not show a run that is not ended"));
            }
        }
        if host.mesh_shaders() {
            let native = emulating(false, || drawn_of(host, record, 1));
            let differ = differ(&single.picture, &native.picture);
            eprintln!("  with mesh shaders: {differ} texels differ, {} host lists", native.parts);
            assert_eq!(native.counts, [0; 5], "{scene}: nothing of the emulation runs where there are mesh shaders");
            if differ > 0 {
                wrong.push(format!("{scene}: {differ} texels differ from mesh shaders'"));
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// Every scene in runs, for a debug layer that listens (`crate::barriers`' tests): each picture is
/// that of the draws one by one, and its name is said.
pub(crate) fn draw_scenes() {
    let host = crate::host::host().expect("a D3D12 host");
    for Scene { name: scene, record, then, .. } in SCENES {
        let single = with_runs(Runs::Single, || drawn_of(host, (record, then), 1));
        // (In the first frame nothing is known of the indirect draws.)
        let runs = with_runs(Runs::Whole, || drawn_of(host, (record, then), 2));
        eprintln!("picture of {scene}: {}", name(&runs.picture));
        assert!(runs.picture.iter().any(|t| *t != [0; 4]), "{scene}: draws nothing");
        assert_eq!(differ(&single.picture, &runs.picture), 0, "{scene}");
        assert_eq!((single.missing, runs.missing), (Vec::new(), Vec::new()), "{scene}");
    }
}

/// Each wait of a run is needed: `order::missing` finds the place of any that is left out, and
/// none where none is.
#[test]
#[ignore = "requires D3D12"]
fn a_wait_left_out_of_a_run_is_missed() {
    let Some(host) = crate::host::host() else {
        eprintln!("skipped: no D3D12 device");
        return;
    };
    // Two runs, each of direct and indirect draws, the first draw of one of either kind.
    let record: Record = |this, target, _| {
        target.set(this);
        set_pipeline(this, pipeline(PLAIN, Pixel::Colour));
        for i in 0..14u32 {
            constants(this, [LANES, PRIMITIVES >> (i % 4), (i % 2) << 31, (i as f32).to_bits()]);
            if i % 7 < 3 {
                state::dispatch_mesh(this, 4 - i % 4, 1, 1);
            } else {
                target.indirect(this, i, &[4 - i % 4]);
            }
            if i == 6 {
                buffer_barrier(this, MESH_READS, MESH_READS);
            }
        }
    };
    let indirect_first: Record = |this, target, _| {
        target.set(this);
        set_pipeline(this, pipeline(PLAIN, Pixel::Colour));
        constants(this, full(1.0));
        for i in 0..4 {
            target.indirect(this, i, &[3]);
        }
    };
    let direct_only: Record = |this, target, _| {
        target.set(this);
        set_pipeline(this, pipeline(PLAIN, Pixel::Colour));
        constants(this, full(1.0));
        for _ in 0..4 {
            state::dispatch_mesh(this, 3, 1, 1);
        }
    };
    let mut cases = [
        ("both kinds", record, &[At::Start, At::Written, At::FirstMade, At::AllMade, At::AllWritten][..]),
        ("indirect first", indirect_first, &[At::Made, At::Written, At::AllMade, At::AllWritten][..]),
        ("direct only", direct_only, &[At::Written, At::AllWritten][..]),
    ];
    if legacy::on() {
        // (No draw of these is recorded in its place.)
        cases[0].2 = &[At::Start, At::FirstMade, At::AllMade, At::AllWritten];
        cases[1].2 = &[At::FirstMade, At::AllMade, At::AllWritten];
        cases[2].2 = &[At::AllWritten];
    }
    for (name, record, needed) in cases {
        with_runs(Runs::Whole, || {
            let whole = drawn(host, record, 2);
            assert!(whole.missing.is_empty(), "{name}: {:#?}", whole.missing);
            for &at in needed {
                order::SKIPPED.set(Some(at));
                let without = drawn(host, record, 2);
                order::SKIPPED.set(None);
                eprintln!("{name}, without {at:?}: {} missed", without.missing.len());
                assert!(!without.missing.is_empty(), "{name}: {at:?} is not missed");
                assert!(without.counts[1] < whole.counts[1], "{name}: {at:?} is left out");
            }
        });
    }
    // Draws recorded in their place, each a run of its own.
    with_runs(Runs::Single, || {
        for at in [At::Made, At::Written] {
            order::SKIPPED.set(Some(at));
            let without = drawn(host, indirect_first, 1);
            order::SKIPPED.set(None);
            eprintln!("one by one, without {at:?}: {} missed", without.missing.len());
            assert!(!without.missing.is_empty(), "one by one: {at:?} is not missed");
        }
    });
}

/// Indirect draws of so many groups each, in a run where they fit one.
fn asking(this: This, target: &Target, groups: &[u32]) {
    target.set(this);
    set_pipeline(this, pipeline(PLAIN, Pixel::Colour));
    for (i, &groups) in groups.iter().enumerate() {
        constants(this, [LANES, PRIMITIVES >> (i % 4), (i as u32 % 2) << 31, (i as f32).to_bits()]);
        target.indirect(this, i as u32, &[groups]);
    }
}

fn asked_one_by_one(host: &Host, groups: &[u32]) -> Picture {
    with_runs(Runs::Single, || Title::new().frame(host, STEP, |this, target, _| asking(this, target, groups)).picture)
}

/// A draw that asked for nothing for seconds and then for its most loses nothing: of a program
/// whose other draws asked for as much, and of one that never asked for a group.
#[test]
#[ignore = "requires D3D12"]
fn a_draw_that_comes_back_from_nothing_is_whole() {
    let Some(host) = crate::host::host() else {
        eprintln!("skipped: no D3D12 device");
        return;
    };
    with_runs(Runs::Whole, || {
        let (_, all) = shared_groups(pipeline(PLAIN, Pixel::Colour), 8);
        let most = all / 9;
        // The one draw that is seen now and then, and seven beside it that ask for `beside`.
        for beside in [most, 0] {
            let mut title = Title::new();
            let mut groups = [beside; 8];
            for frame in 0..60 {
                groups[7] = if frame == 0 && beside != 0 { most } else { 0 };
                let d = title.frame(host, STEP * 16, |this, target, _| asking(this, target, &groups));
                assert_eq!((d.lost, d.missing.len()), (0, 0), "frame {frame}");
            }
            groups[7] = most;
            let d = title.frame(host, STEP, |this, target, _| asking(this, target, &groups));
            eprintln!(
                "{most} groups after nothing, beside {beside} each: {} lost, {} waits, {} host lists",
                d.lost, d.counts[1], d.parts
            );
            assert_eq!((d.lost, d.missing.len()), (0, 0));
            assert_eq!(differ(&d.picture, &asked_one_by_one(host, &groups)), 0);
        }
    });
}

/// Draws that ask for exactly what a run's indirect draws share lose nothing, though much less was
/// expected; one group more is lost and counted; and not again once that was read back.
#[test]
#[ignore = "requires D3D12"]
fn what_is_lost_is_counted_and_not_lost_again() {
    let Some(host) = crate::host::host() else {
        eprintln!("skipped: no D3D12 device");
        return;
    };
    with_runs(Runs::Whole, || {
        const DRAWS: u32 = 5;
        let (each, all) = shared_groups(pipeline(PLAIN, Pixel::Colour), DRAWS);
        let mut most = [each; DRAWS as usize];
        most[4] = all - (DRAWS - 1) * each;
        for over in [0, 1, 40] {
            let mut groups = most;
            groups[4] += over;
            let mut title = Title::new();
            for _ in 0..3 {
                let d = title.frame(host, STEP, |this, target, _| asking(this, target, &[1; DRAWS as usize]));
                assert_eq!(d.lost, 0);
            }
            let losing = counted(What::Losing);
            let d = title.frame(host, STEP, |this, target, _| asking(this, target, &groups));
            eprintln!(
                "{} groups where {all} fit: {} lost of {} draws, {} waits, {} bytes",
                groups.iter().sum::<u32>(),
                d.lost,
                counted(What::Losing) - losing,
                d.counts[1],
                d.counts[3]
            );
            assert_eq!(d.counts[1], if legacy::on() { 4 } else { 5 }, "one run");
            assert_eq!((d.lost, counted(What::Losing) - losing), (u64::from(over), u64::from(over != 0)));
            let whole = asked_one_by_one(host, &groups);
            // (A group lost behind others of its draw may lie under them: the count alone tells.)
            if over == 0 {
                assert_eq!(differ(&d.picture, &whole), 0);
            }
            for frame in 0..3 {
                let d = title.frame(host, STEP, |this, target, _| asking(this, target, &groups));
                eprintln!("  then {} lost, {} waits, {} host lists", d.lost, d.counts[1], d.parts);
                assert_eq!((d.lost, d.missing.len()), (0, 0), "frame {frame} after");
                assert_eq!(differ(&d.picture, &whole), 0, "frame {frame} after");
            }
        }
    });
}

/// Indirect draws whose arguments the title has elsewhere each frame, so that none is known again,
/// share runs by what their program asked for before; so they do right behind a jump, when nothing
/// is known of any draw. Each picture is that of the draws one by one, nothing is lost, and no wait
/// is missing.
#[test]
#[ignore = "requires D3D12"]
fn draws_whose_arguments_move_share_a_run() {
    let Some(host) = crate::host::host() else {
        eprintln!("skipped: no D3D12 device");
        return;
    };
    const DRAWS: u32 = 24;
    // `between`: something of the title's behind every so many draws, which ends a run.
    let frame = |title: &mut Title, frame: u32, between: u32| {
        title.frame(host, STEP, |this, target, _| {
            target.set(this);
            set_pipeline(this, pipeline(PLAIN, Pixel::Colour));
            for i in 0..DRAWS {
                constants(this, [LANES, PRIMITIVES >> (i % 4), (i % 2) << 31, (i as f32).to_bits()]);
                target.indirect(this, frame * DRAWS + i, &[1 + i % 4]);
                if (i + 1) % between == 0 {
                    buffer_barrier(this, MESH_READS, MESH_READS);
                }
            }
        })
    };
    // Of a run: with a first draw that is recorded in its place, and with none.
    let (first, all) = if legacy::on() { (3, 4) } else { (3, 2) };
    for (between, most) in [(DRAWS, first + all), (12, 2 * (first + all)), (1, 3 * u64::from(DRAWS))] {
        let single = with_runs(Runs::Single, || frame(&mut Title::new(), 0, between));
        with_runs(Runs::Whole, || {
            let mut title = Title::new();
            for n in 0..8 {
                // (Behind the jump the notes of the frames before say nothing.)
                if n == 5 {
                    mesh_counts::forget();
                }
                let d = frame(&mut title, n, between);
                let [dispatches, waits, draws, _, lists] = d.counts;
                eprintln!(
                    "a break behind {between}, frame {n}: {dispatches} dispatches, {waits} waits ({} one by one), {draws} \
                     draws, {lists} host lists more, {} lost",
                    single.counts[1], d.lost
                );
                assert_eq!((d.lost, d.missing.len()), (0, 0), "frame {n}: {:?}", d.missing.first());
                assert_eq!(differ(&d.picture, &single.picture), 0, "frame {n}");
                assert!(waits <= single.counts[1], "frame {n}: {waits} waits");
                // (In the first frame nothing is known of the program either.)
                assert!(n == 0 || waits <= most, "frame {n}: {waits} waits, not {most} at most");
            }
        });
    }
}

/// Two lists recorded side by side on two threads, whose runs both begin at the arena's start and
/// have the card give places by the same word, submitted together.
#[test]
#[ignore = "requires D3D12"]
fn lists_recorded_side_by_side_share_the_arena() {
    let Some(host) = crate::host::host() else {
        eprintln!("skipped: no D3D12 device");
        return;
    };
    // SAFETY: the pipelines live for good, and lists only read them.
    #[derive(Clone, Copy)]
    struct Shared(This);
    unsafe impl Send for Shared {}
    unsafe impl Sync for Shared {}
    impl Shared {
        fn get(&self) -> This {
            self.0
        }
    }
    let made = emulating(true, || Shared(pipeline(PLAIN, Pixel::Colour)));
    let record = |this: This, target: &Target, tint: f32, turn: &dyn Fn()| {
        target.set(this);
        set_pipeline(this, made.get());
        for i in 0..40u32 {
            constants(this, [LANES, PRIMITIVES >> (i % 4), (i % 3) << 31, (tint + i as f32).to_bits()]);
            if i % 2 == 0 {
                state::dispatch_mesh(this, 1 + i % 4, 1, 1);
            } else {
                target.indirect(this, i, &[1 + i % 4]);
            }
            turn();
        }
    };
    let alone = [100.0, 200.0].map(|tint| {
        let target = Target::new();
        let list = with_runs(Runs::Single, || recorded(|this| record(this, &target, tint, &|| ())));
        submitted(host, &[list]);
        target.picture(host)
    });
    // Each thread records a draw when the other has recorded its own.
    let turns = std::sync::Barrier::new(2);
    mesh_counts::test_support::begin();
    let targets = [Sent(Target::new()), Sent(Target::new())];
    let (record, turns, now) = (&record, &turns, std::time::Instant::now());
    // (In the first frame nothing is known of the indirect draws.)
    for frame in 1..3 {
        let both = std::thread::scope(|s| {
            [(&targets[0], 100.0), (&targets[1], 200.0)]
                .map(|(target, tint)| {
                    s.spawn(move || {
                        with_runs(Runs::Whole, || {
                            let list = recorded(|this| {
                                record(this, target.get(), tint, &|| {
                                    turns.wait();
                                })
                            });
                            (Sent(list), order::taken())
                        })
                    })
                })
                .map(|thread| thread.join().expect("the recording"))
        });
        let (lists, noted): (Vec<_>, Vec<_>) = both.into_iter().map(|(list, noted)| (list.0, noted)).unzip();
        let ran = submitted(host, &lists);
        assert_eq!(order::missing(&noted.concat(), &ran), Vec::<String>::new());
        mesh_counts::test_support::frame_at(now + STEP * frame);
        if frame == 2 {
            assert_eq!(ran.len(), 6, "a run each");
        }
        for (target, alone) in targets.iter().zip(&alone) {
            assert!(alone.iter().any(|t| *t != [0; 4]));
            assert_eq!(differ(alone, &target.get().picture(host)), 0);
        }
    }
}

/// What one thread uses at a time.
struct Sent<T>(T);
// SAFETY: title objects, which the title too records on one thread and submits on another.
unsafe impl<T> Send for Sent<T> {}
// SAFETY: as above; no two threads use one at a time.
unsafe impl<T> Sync for Sent<T> {}
impl<T> Sent<T> {
    fn get(&self) -> &T {
        &self.0
    }
}
