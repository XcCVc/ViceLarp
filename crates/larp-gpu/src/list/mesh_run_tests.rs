//! Mesh draws recorded through the title's list functions on a card without mesh shaders: whether
//! a run of them (`crate::draw::meshemu`), whose dispatches go into a part of the list ahead of
//! its draws, gives the picture that draws recorded one by one do, and mesh shaders where the
//! device has them.

use std::sync::Arc;

use larp_shader::emit::mesh_programs::{
    LANES, PRIMITIVES, Pixel, READ_SLOT, emulating, pixel, plain_vertex, reading_mesh, writer,
};
use windows::Win32::Foundation::RECT;
use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT_R32_UINT, DXGI_FORMAT_R32G32B32A32_FLOAT, DXGI_SAMPLE_DESC};
use windows::core::{IUnknown, Interface};

use super::*;
use crate::draw::meshemu::test_support::*;
use crate::draw::meshemu::{RUNS, Runs};
use crate::host::Host;
use crate::pipeline::host::meshemu::test_support::title_pipeline;
use crate::resource::{self, HostTexture};

/// A title texture lists draw into, and the title's view of it.
struct Target {
    owner: IUnknown,
    texture: Arc<HostTexture>,
    view: Box<[u64; 16]>,
}

impl Target {
    fn new() -> Target {
        let heap = D3D12_HEAP_PROPERTIES {
            Type: D3D12_HEAP_TYPE_DEFAULT,
            CreationNodeMask: 1,
            VisibleNodeMask: 1,
            ..Default::default()
        };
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
        let mut raw = std::ptr::null();
        let made = resource::create_committed(
            std::ptr::null(),
            std::ptr::from_ref(&heap).cast(),
            0,
            std::ptr::from_ref(&desc).cast(),
            D3D12_RESOURCE_STATE_RENDER_TARGET.0 as u32,
            std::ptr::null(),
            &resource::PAGEABLE_IIDS[0],
            &mut raw,
        );
        assert_eq!(made, S_OK);
        // SAFETY: the title's interface just made, whose reference this takes.
        let owner = unsafe { IUnknown::from_raw(raw.cast_mut().cast()) };
        let mut view = Box::new([0u64; 16]);
        crate::descriptor::create_rtv(std::ptr::null(), raw, std::ptr::null(), view.as_mut_ptr() as u64);
        Target { owner, texture: resource::host_copy(raw).expect("a host texture"), view }
    }

    fn handle(&self) -> u64 {
        self.view.as_ptr() as u64
    }

    /// Cleared, and set with a viewport over all of it.
    fn set(&self, this: This) {
        clear_rtv(this, self.handle(), &[0.0; 4], 0, std::ptr::null());
        state::targets(this, 1, &self.handle(), 0, std::ptr::null());
        let size = SIZE as f32;
        state::viewports(this, 1, &D3D12_VIEWPORT { Width: size, Height: size, MaxDepth: 1.0, ..Default::default() });
        state::scissors(this, 1, &RECT { left: 0, top: 0, right: SIZE as i32, bottom: SIZE as i32 });
        state::topology(this, 4);
    }

    fn picture(&self, host: &Host) -> Picture {
        let list = host.new_list().expect("a host list");
        list.uses(self.owner.as_raw().cast(), &self.texture, D3D12_RESOURCE_STATE_COPY_SOURCE.0 as u32);
        let picture = copied(host, &list, &self.texture.texture);
        list.close();
        host.execute(&[&list]);
        picture()
    }
}

/// The title's view heap, which a root unordered access view needs one of to be bound.
fn view_heap() -> IUnknown {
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

/// Runs `lists` in one submission; how many host lists they were.
fn submitted(host: &Host, lists: &[Recorded]) -> usize {
    let lists: Vec<This> = lists.iter().map(|l| l.0.as_raw().cast_const().cast()).collect();
    let (taken, order) = detach(&lists);
    let run: Vec<&crate::host::HostList> = order.iter().map(|&i| &taken[i].host).collect();
    host.execute(&run);
    // SAFETY: a plain query.
    unsafe { host.device.GetDeviceRemovedReason() }.expect("the device");
    let count = order.len();
    recycle(taken, &order);
    count
}

fn constants(this: This, words: [u32; 4]) {
    state::graphics_constants(this, 0, 4, words.as_ptr(), 0);
}

/// A pipeline of the mesh program that takes its tint from the buffer at [`READ_SLOT`].
fn reading() -> This {
    let ms = reading_mesh(PLAIN, larp_shader::emit::mesh_emulated());
    title_pipeline(vec![("mesh", ms), ("pixel", pixel(Pixel::Colour))], DXGI_FORMAT_R32G32B32A32_FLOAT)
        .expect("a pipeline")
}

fn writing() -> This {
    title_pipeline(vec![("compute", writer())], DXGI_FORMAT_R32G32B32A32_FLOAT).expect("a compute pipeline")
}

fn plain() -> This {
    let stages = vec![("vertex", plain_vertex()), ("pixel", pixel(Pixel::Colour))];
    title_pipeline(stages, DXGI_FORMAT_R32G32B32A32_FLOAT).expect("a pipeline")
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

/// The compute program writes `value` to the first word at `address`, between the title's
/// barriers.
fn write_by_compute(this: This, pipeline: This, address: u64, value: f32) {
    set_pipeline(this, pipeline);
    state::compute_constants(this, 0, 4, [value.to_bits(), 0, 0, 0].as_ptr(), 0);
    state::compute_uav(this, u32::from(READ_SLOT), address);
    buffer_barrier(this, MESH_READS, COMPUTE_WRITES);
    state::dispatch(this, 1, 1, 1);
    buffer_barrier(this, COMPUTE_WRITES, MESH_READS);
}

type Record = fn(This, &Target, &mut Memory);

/// A scene, and what its emulation records: dispatches, waits, draws and host lists more than one.
struct Scene {
    name: &'static str,
    record: Record,
    whole: Option<[u64; 4]>,
    /// The picture is another if nothing ends the runs.
    ends: bool,
}

const fn scene(name: &'static str, record: Record, whole: Option<[u64; 4]>, ends: bool) -> Scene {
    Scene { name, record, whole, ends }
}

const SCENES: [Scene; 11] = [
    scene(
        "one draw",
        |this, target, _| {
            target.set(this);
            set_pipeline(this, pipeline(PLAIN, Pixel::Colour));
            constants(this, full(1.0));
            state::dispatch_mesh(this, 3, 1, 1);
        },
        Some([1, 2, 1, 0]),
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
        Some([200, 3, 200, 1]),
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
        Some([9, 3, 9, 1]),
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
        Some([6, 3, 6, 1]),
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
        Some([6, 3, 6, 1]),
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
        Some([4, 3, 4, 1]),
        false,
    ),
];

/// The picture of `record`, and the emulation's counts for it with the list's host lists.
fn drawn(host: &Host, record: Record) -> (Picture, [u64; 5], usize) {
    let (target, mut memory, heap) = (Target::new(), Memory::new(), view_heap());
    let before = counts();
    let list = recorded(|this| {
        state::heaps(this, 1, &heap.as_raw().cast_const().cast());
        record(this, &target, &mut memory);
    });
    let after = counts();
    let parts = submitted(host, &[list]);
    (target.picture(host), std::array::from_fn(|i| after[i] - before[i]), parts)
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
    for Scene { name: scene, record, whole, ends } in SCENES {
        let (single, [dispatches, waits, draws, bytes, lists], parts) = with_runs(Runs::Single, || drawn(host, record));
        let covered = single.iter().filter(|t| **t != [0; 4]).count();
        eprintln!("{scene}: {covered} texels, picture {}", name(&single));
        eprintln!(
            "  one by one: {dispatches} dispatches, {waits} waits, {draws} draws, {bytes} bytes, {parts} host lists"
        );
        assert_eq!(lists, 0, "{scene}");
        let (runs, [dispatches, waits, draws, bytes, lists], parts) = with_runs(Runs::Whole, || drawn(host, record));
        eprintln!(
            "  in runs: {dispatches} dispatches, {waits} waits, {draws} draws, {bytes} bytes, {parts} host lists"
        );
        if covered == 0 {
            wrong.push(format!("{scene}: draws nothing"));
        }
        if differ(&single, &runs) > 0 {
            wrong.push(format!("{scene}: {} texels differ in runs", differ(&single, &runs)));
        }
        if whole.is_some_and(|whole| whole != [dispatches, waits, draws, lists]) {
            wrong.push(format!("{scene}: records {:?}, not {whole:?}", [dispatches, waits, draws, lists]));
        }
        if ends {
            let (endless, ..) = with_runs(Runs::Endless, || drawn(host, record));
            eprintln!("  in runs nothing ends: {} texels differ", differ(&single, &endless));
            if differ(&single, &endless) == 0 {
                wrong.push(format!("{scene}: does not show a run that is not ended"));
            }
        }
        if host.mesh_shaders() {
            let (native, counts, parts) = emulating(false, || drawn(host, record));
            eprintln!("  with mesh shaders: {} texels differ, {parts} host lists", differ(&single, &native));
            assert_eq!(counts, [0; 5], "{scene}: nothing of the emulation runs where there are mesh shaders");
            if differ(&single, &native) > 0 {
                wrong.push(format!("{scene}: {} texels differ from mesh shaders'", differ(&single, &native)));
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// Two lists recorded side by side on two threads, whose runs both begin at the arena's start,
/// submitted together.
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
            state::dispatch_mesh(this, 1 + i % 4, 1, 1);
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
    let (record, turns) = (&record, &turns);
    let both = std::thread::scope(|s| {
        [100.0, 200.0]
            .map(|tint| {
                s.spawn(move || {
                    with_runs(Runs::Whole, || {
                        let target = Target::new();
                        let list = recorded(|this| {
                            record(this, &target, tint, &|| {
                                turns.wait();
                            })
                        });
                        (Sent(target), Sent(list))
                    })
                })
            })
            .map(|thread| thread.join().expect("the recording"))
    });
    let (targets, lists): (Vec<_>, Vec<_>) = both.into_iter().map(|(t, l)| (t.0, l.0)).unzip();
    assert_eq!(submitted(host, &lists), 4);
    for (target, alone) in targets.iter().zip(&alone) {
        assert!(alone.iter().any(|t| *t != [0; 4]));
        assert_eq!(differ(alone, &target.picture(host)), 0);
    }
}

/// What the recording thread is done with.
struct Sent<T>(T);
// SAFETY: title objects, which the title too records on one thread and submits on another.
unsafe impl<T> Send for Sent<T> {}
