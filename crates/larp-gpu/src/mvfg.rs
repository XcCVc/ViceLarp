//! The layer's own frame generation from the title's motion vectors and depth: the third of [`crate::dlssfg`]'s
//! generators, beside NVIDIA's and AMD's. It needs neither vendor's runtime, so it runs on any card, and it generates
//! one to five frames to each of the title's (2x to 6x).
//!
//! Ported from the frame generator written for the PS5 version of the same title (`mvfg.hlsl` says where from). Its
//! rules were tuned there against real frames: B's texels are carried to the time being generated (the nearest wins a
//! place), the gaps that leaves get their motion from a pyramid fill checked against A's own motion, and each pixel of
//! the generated frame is taken from A and B where both see it, from the one that does where only one does, and from
//! the same place in both where the title's motion does not describe what is shown (shading that stays in place on
//! screen, text outside the interface plane).
//!
//! It is given what FSR's generation is given ([`Frame`]) and keeps the rest itself: the frame before's picture,
//! copied at the end of each generation, and its depth and motion vectors as the passes read them. The first frame after
//! it is made, or after a reset, has no frame before: nothing is generated to it, and [`Context::generate`] says so.
//!
//! The passes are recorded on [`crate::dlssfg`]'s list, with a root signature, pipelines and a shader-visible heap of
//! their own; the shaders are compiled by `D3DCompile` (`crate::host::compile`, cs_5_1), once: ahead, on a thread of
//! their own ([`make_ahead`]), or by the first use where that comes sooner. A failure there makes no context, and
//! [`crate::dlssfg`] says why.
//!
//! [`interface`] is a pass of the same shader for any generator given the title's picture without its interface
//! ([`crate::hudless`]): it puts the interface back, unmoved, over the frames generated from such pictures.

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use std::sync::{Mutex, OnceLock};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::System::Threading::{
    GetCurrentThread, GetThreadPriority, SetThreadPriority, THREAD_PRIORITY, THREAD_PRIORITY_BELOW_NORMAL,
};

use crate::host::transition;

const SOURCE: &str = include_str!("mvfg.hlsl");

/// The most frames generated to one of the title's.
pub(crate) const MOST: u32 = 5;

/// Pyramid levels below the render size (6 textures in all): the coarsest cell is 32 render pixels wide. (Of a
/// 853x480 render, 3 give the same pictures as 6.)
const LEVELS: usize = 5;

/// Descriptors in one generated frame's table: t0-t3 (the two pictures, the depth and the motion vectors), then u0
/// (dilated motion), u1 (keys), u2-u7 (the levels), u8 (the output), u9 and u10 (what is kept of the two frames), u11
/// (what stands still on the screen).
const TABLE: u32 = OUTPUT + 4;
const SRVS: u32 = 4;
/// Where the output is in a table.
const OUTPUT: u32 = SRVS + 2 + LEVELS as u32 + 1;

/// Tables in our heap, used as a ring: each lasts until its list has run.
const TABLES: u32 = 96;

/// The constants' 32-bit values (`Constants` in the shader).
const CONSTANTS: u32 = 56;

/// The passes, by the shader's PASS number.
const CLEAR: usize = 0;
const PREP: usize = 1;
const KEYS: usize = 2;
const SCATTER: usize = 3;
const DOWN: usize = 4;
const UP: usize = 5;
const RESOLVE: usize = 6;
const INTERFACE: usize = 7;
const STILL: usize = 8;
const PASSES: usize = 9;

// The shader's flags.
const F_DEPTH_INVERTED: u32 = 1;
const F_HDR: u32 = 2;
const F_ANEW: u32 = 4;
const F_PQ: u32 = 512;
const F_CUT: u32 = 1024;

fn pq_with(format: DXGI_FORMAT, hdr_active: bool) -> bool {
    read_format(format) == DXGI_FORMAT_R10G10B10A2_UNORM && hdr_active
}

fn pq(format: DXGI_FORMAT) -> bool {
    pq_with(format, crate::hdr::hdr_active())
}

#[cfg(test)]
pub(crate) mod pictures;
#[cfg(test)]
mod scenes;

#[cfg(test)]
mod made_once_tests {
    use std::sync::mpsc::channel;

    use super::*;

    fn fresh() -> &'static MadeOnce<u32> {
        Box::leak(Box::new(MadeOnce::new()))
    }

    fn soon(what: &str, mut is: impl FnMut() -> bool) {
        let started = Instant::now();
        while !is() {
            assert!(started.elapsed() < Duration::from_secs(20), "{what}");
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    #[test]
    fn made_ahead_the_first_use_finds_it_there() {
        let once = fresh();
        assert!(!once.being_made(), "nobody has begun");
        let (go, goes) = channel();
        once.ahead(move || {
            goes.recv().unwrap();
            7
        });
        assert!(once.being_made());
        go.send(()).unwrap();
        soon("the thread makes it", || once.made.get().is_some());
        assert!(!once.being_made());
        once.ahead(|| panic!("asked again, made again"));
        let (made, waited) = once.get(|| panic!("made twice"));
        assert_eq!(*made, 7);
        assert!(waited.is_some(), "the first use says how long it waited");
        assert_eq!(once.get(|| panic!("made twice")), (&7, None), "the next ones have nothing to say");
    }

    #[test]
    fn a_first_use_that_comes_sooner_waits_for_the_thread_at_its_own_priority() {
        // SAFETY: a plain call on our own thread's pseudo handle.
        let priority = || unsafe { GetThreadPriority(GetCurrentThread()) };
        let ours = priority();
        let once = fresh();
        let (begun, begins) = channel();
        once.ahead(move || {
            // Below the title's threads while nobody waits; the waiting one's when it does.
            soon("lowered", || priority() == THREAD_PRIORITY_BELOW_NORMAL.0);
            begun.send(()).unwrap();
            soon("raised again", || priority() == ours);
            std::thread::sleep(Duration::from_millis(50));
            7
        });
        begins.recv().unwrap();
        let (made, waited) = once.get(|| panic!("made twice"));
        assert_eq!(*made, 7);
        assert!(waited.unwrap() >= Duration::from_millis(50), "{waited:?}");
    }

    #[test]
    fn what_no_thread_makes_is_not_waited_for() {
        // The thread could not be started; or it ended without the thing.
        let once = fresh();
        once.thread.set(None).unwrap();
        assert!(!once.being_made());
        assert_eq!(*once.get(|| 7).0, 7, "the first use makes it, as without a thread");
        let once = fresh();
        once.ahead(|| panic!("(the test's own panic)"));
        soon("the thread ends", || !once.being_made());
        assert_eq!(*once.get(|| 7).0, 7);
    }

    #[test]
    fn a_first_use_before_anything_makes_it_and_starts_no_thread() {
        let once = fresh();
        assert_eq!(*once.get(|| 7).0, 7);
        once.ahead(|| panic!("made twice"));
        assert!(once.thread.get().is_none());
    }
}

#[cfg(test)]
mod hdr_tests {
    use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_R8G8B8A8_UNORM;

    use super::*;

    #[test]
    fn the_move_before_a_cut_is_not_taken_for_none() {
        let turn = [[0.98, 0.0, 0.1, 0.0], [0.0, 1.0, 0.0, 0.0], [-0.1, 0.0, 0.98, 0.0]];
        let now = Between { to_before: turn, from_before: turn };
        assert_eq!(move_before(None, now), turn, "right behind a cut a turn goes on");
        let known = Between::STILL.to_before;
        assert_eq!(move_before(Some(known), now), known, "one known to have stood still did");
    }

    #[test]
    fn a_frame_with_and_one_without_the_interface_are_never_blended() {
        // Same kind as the frame before: generated between the two.
        assert!(!starts_anew(true, false, true, true));
        assert!(!starts_anew(true, false, false, false));
        // The kind changed (the interface composite came or went): anew.
        assert!(starts_anew(true, false, false, true));
        assert!(starts_anew(true, false, true, false));
        // No frame before, or the title asked.
        assert!(starts_anew(false, false, true, true));
        assert!(starts_anew(true, true, true, true));
    }

    #[test]
    fn only_a_rule_that_is_off_is_asked_for() {
        let asks = |off| !pass_source(RESOLVE, SOURCE, off).contains("#define ALL_RULES\n");
        assert!(!asks(0), "nobody turned one off");
        assert!(!asks(256), "vectors the other way are no rule");
        for bit in [8, 16, 32, 64, 128, 0x8000_0000] {
            assert!(asks(bit) && asks(bit | 256), "{bit:#x}");
        }
    }

    #[test]
    fn pq_tracks_active_r10g10b10a2_and_passes_compile_with_fxc() {
        assert!(pq_with(DXGI_FORMAT_R10G10B10A2_UNORM, true));
        assert!(!pq_with(DXGI_FORMAT_R10G10B10A2_UNORM, false));
        assert!(!pq_with(DXGI_FORMAT_R16G16B16A16_FLOAT, true));
        assert!(!pq_with(DXGI_FORMAT_R8G8B8A8_UNORM, true));

        for (pass, off) in (0..PASSES).flat_map(|pass| [(pass, 0), (pass, RULES)]) {
            let source = pass_source(pass, SOURCE, off);
            match crate::host::compile(&source, windows::core::s!("main"), windows::core::s!("cs_5_1")) {
                Ok(_) => {}
                // Wine's D3DCompile is vkd3d-shader's own HLSL compiler, which
                // answers E_NOTIMPL (0x80004001) for what it does not support yet; the
                // Windows job checks this with Microsoft's compiler. Any other
                // error (a syntax or type error) fails here as well.
                Err(e) if crate::host::on_wine() && e.code() == windows::core::HRESULT(0x8000_4001_u32 as i32) => {
                    eprintln!("mvfg PASS={pass}: not checked under Wine ({e})");
                }
                Err(e) => panic!("mvfg PASS={pass} failed to compile: {e}"),
            }
        }
    }
}

/// The flag bits that turn a rule off.
const RULES: u32 = 8 | 16 | 32 | 64 | 128 | 0x8000_0000;

/// The source of one pass, `off` what [`switches`] says. With every rule on, the shader is made without the questions
/// whether one is off, and without what only the answer yes needs.
fn pass_source(pass: usize, shader: &str, off: u32) -> String {
    let all = if off & RULES == 0 { "#define ALL_RULES\n" } else { "" };
    format!("#define PASS {pass}\n{all}{shader}")
}

/// The rules turned off for comparing, as the shader's flag bits: `LARP_MVFG_OFF`, names separated by commas
/// (nogap, noedge, noshade, nocore, noboth, nofringe), and `mvflip` for vectors that point the other way.
fn switches() -> u32 {
    static FLAGS: OnceLock<u32> = OnceLock::new();
    *FLAGS.get_or_init(|| {
        let Ok(list) = std::env::var("LARP_MVFG_OFF") else { return 0 };
        let mut flags = 0;
        for name in list.split(',').map(str::trim) {
            flags |= match name {
                "nogap" => 8,
                "noedge" => 16,
                "noshade" => 32,
                "nocore" => 64,
                "noboth" => 128,
                "mvflip" => 256,
                "nofringe" => 0x8000_0000,
                _ => 0,
            };
        }
        if flags != 0 {
            tracing::info!(flags = format_args!("{flags:#x}"), "MVFG frame generation: rules off by LARP_MVFG_OFF={list}");
        }
        flags
    })
}

/// `Constants` in the shader.
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Constants {
    rsz: [u32; 2],
    rsz_a: [u32; 2],
    osz: [u32; 2],
    vscale: [f32; 2],
    t: f32,
    level: u32,
    flags: u32,
    near: f32,
    far: f32,
    /// Keeps `jitter` and the maps where the shader has them.
    pad: u32,
    jitter: [f32; 2],
    jitter_a: [f32; 2],
    pad_a: [u32; 2],
    to_a: [[f32; 4]; 3],
    to_b: [[f32; 4]; 3],
    before_a: [[f32; 4]; 3],
}
const _: () = assert!(size_of::<Constants>() == CONSTANTS as usize * 4);

/// The camera's move between two frames, for what stands still in the world. A point is given by its place in the
/// picture (`x` and `y` from -1 to 1, `y` up) and its distance `z` along the view; each row of a map times
/// `(x * z, y * z, z, 1)` is one of its `x * z`, `y * z` and `z` in the other frame.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) struct Between {
    /// From this frame to the one before, and back.
    pub to_before: [[f32; 4]; 3],
    pub from_before: [[f32; 4]; 3],
}

impl Between {
    /// The camera stood still.
    const STILL: Between = {
        let same = [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0]];
        Between { to_before: same, from_before: same }
    };
}

/// The camera's move to the frame before, from the one before that: `known`, or where that is not known (a cut or the
/// first frame came before) the move since, `now`: a turn under way goes on much as it went. Taken for a camera that
/// stood still, the whole move of the picture was each thing's own, and was added to the camera's again. (Where a turn
/// only began since, the shader finds that out: `F_CUT`.)
fn move_before(known: Option<[[f32; 4]; 3]>, now: Between) -> [[f32; 4]; 3] {
    known.unwrap_or(now.to_before)
}

/// What one generation is given.
pub(crate) struct Frame<'a> {
    /// Our copies of the frame's depth and motion vectors, in the state of a shader's read outside the pixel stage.
    pub depth: &'a ID3D12Resource,
    pub vectors: &'a ID3D12Resource,
    /// The title's picture, in the same state; and the generated ones' textures, in the state of unordered access.
    /// Each is left as it was.
    pub picture: &'a ID3D12Resource,
    pub outputs: &'a [ID3D12Resource],
    pub size: [u32; 2],
    pub format: DXGI_FORMAT,
    /// The part of the depth and motion vectors in use, and the vectors' scale to its pixels.
    pub render: [u32; 2],
    pub vectors_scale: [f32; 2],
    /// The offset of the depth's and motion vectors' samples, in their pixels, as the title gives it to its upscaler:
    /// what is at `x` in the picture is at `x` plus it there.
    pub jitter: [f32; 2],
    /// What the camera did since the frame before; none where that is not known.
    pub camera: Option<Between>,
    /// The two plane distances, in the title's order.
    pub planes: [f32; 2],
    pub depth_inverted: bool,
    pub reset: bool,
    /// `picture` is the title's without its interface ([`crate::hudless`]); the interface is put back over the
    /// generated pictures by [`interface`].
    pub bare: bool,
}

/// Whether a generation starts anew (nothing is generated, `F_ANEW`): no frame before it, the title asked, or the
/// frame before was given with its interface and this one without it, or the other way round (the two are never
/// blended).
fn starts_anew(valid: bool, reset: bool, was_bare: bool, bare: bool) -> bool {
    !valid || reset || was_bare != bare
}

/// The root signature, the pipelines and the heap, made once for the run.
struct Shared {
    root: ID3D12RootSignature,
    pipelines: Vec<ID3D12PipelineState>,
    views: ID3D12DescriptorHeap,
    cpu: usize,
    gpu: u64,
    step: u32,
    next: AtomicU32,
}

// SAFETY: D3D12 objects are free-threaded.
unsafe impl Send for Shared {}
// SAFETY: as above.
unsafe impl Sync for Shared {}

/// The passes on the host's device, or why there are none.
static SHARED: MadeOnce<Result<Shared, String>> = MadeOnce::new();

fn shared(device: &ID3D12Device) -> Result<&'static Shared, String> {
    let (made, waited) = SHARED.get(|| Shared::new(device, SOURCE));
    if let Some(waited) = waited {
        let ms = format_args!("{:.1}", waited.as_secs_f64() * 1e3);
        tracing::info!(ms, "MVFG frame generation: the first use waited for its passes");
    }
    made.as_ref().map_err(Clone::clone)
}

/// Makes the passes on `device`, the host's, on a thread of their own, so that the first use finds them made: it is on
/// the thread that presents, and compiling them takes most of a second. They are made once, however often this is asked
/// for. A failure is kept for the first use, which says it.
pub(crate) fn make_ahead(device: &ID3D12Device) {
    let device = device.clone();
    SHARED.ahead(move || Shared::new(&device, SOURCE));
}

/// Whether the passes are being made on their thread now: nothing can be generated with them yet, and whoever asks for
/// them waits. No once they are there or could not be made, and where no thread is at it: their first use makes them.
pub(crate) fn being_made() -> bool {
    SHARED.being_made()
}

/// What is made once for the run: by its first use, or before that by a thread of its own ([`MadeOnce::ahead`]). No
/// lock is held while it is made but the one of the thing itself, on which only its uses wait.
struct MadeOnce<T: 'static> {
    made: OnceLock<T>,
    /// The thread, once one was asked for; none where it could not be started (the first use makes it then).
    thread: OnceLock<Option<JoinHandle<()>>>,
    used: AtomicBool,
}

impl<T: Send + Sync> MadeOnce<T> {
    const fn new() -> MadeOnce<T> {
        MadeOnce { made: OnceLock::new(), thread: OnceLock::new(), used: AtomicBool::new(false) }
    }

    /// Has `make` run on a thread of its own, below the title's threads, unless it is made or one was asked for
    /// already. Nobody joins the thread: the end of the process takes it with it.
    fn ahead(&'static self, make: impl FnOnce() -> T + Send + 'static) {
        if self.made.get().is_some() {
            return;
        }
        self.thread.get_or_init(|| {
            let started = std::thread::Builder::new().name("larp-mvfg-passes".into()).spawn(move || {
                self.made.get_or_init(make);
            });
            match started {
                Ok(thread) => {
                    // (From here and not on the thread: [`MadeOnce::get`] may raise it as soon as it is kept.)
                    set_priority(&thread, THREAD_PRIORITY_BELOW_NORMAL);
                    Some(thread)
                }
                Err(e) => {
                    tracing::warn!("MVFG frame generation: no thread to make its passes ahead ({e}): the first use does");
                    None
                }
            }
        });
    }

    /// Whether the thread is at it. (One load once it is made. A thread that ended without it, by a panic, is not.)
    fn being_made(&self) -> bool {
        self.made.get().is_none() && matches!(self.thread.get(), Some(Some(thread)) if !thread.is_finished())
    }

    /// What is made, by `make` here where nobody has begun it; and to the first who asks, how long that took them. A
    /// thread still at it goes on at the caller's priority, so that nothing keeps it from its core that would not keep
    /// the caller from its own.
    fn get(&self, make: impl FnOnce() -> T) -> (&T, Option<Duration>) {
        if self.used.load(Relaxed)
            && let Some(made) = self.made.get()
        {
            return (made, None);
        }
        let started = Instant::now();
        if self.made.get().is_none()
            && let Some(Some(thread)) = self.thread.get()
        {
            // SAFETY: a plain call on our own thread's pseudo handle.
            let ours = unsafe { GetThreadPriority(GetCurrentThread()) };
            // (THREAD_PRIORITY_ERROR_RETURN is i32::MAX: left alone.)
            if ours != i32::MAX {
                set_priority(thread, THREAD_PRIORITY(ours));
            }
        }
        let made = self.made.get_or_init(make);
        let first = !self.used.swap(true, Relaxed);
        (made, first.then(|| started.elapsed()))
    }
}

fn set_priority(thread: &JoinHandle<()>, priority: THREAD_PRIORITY) {
    use std::os::windows::io::AsRawHandle;
    // SAFETY: the handle is the live JoinHandle's. (A thread that has ended takes it too.)
    let _ = unsafe { SetThreadPriority(windows::Win32::Foundation::HANDLE(thread.as_raw_handle()), priority) };
}

impl Shared {
    /// The passes of `shader` ([`SOURCE`]) on `device`.
    fn new(device: &ID3D12Device, shader: &str) -> Result<Shared, String> {
        let range = |kind, count, at| D3D12_DESCRIPTOR_RANGE {
            RangeType: kind,
            NumDescriptors: count,
            BaseShaderRegister: 0,
            RegisterSpace: 0,
            OffsetInDescriptorsFromTableStart: at,
        };
        let ranges = [
            range(D3D12_DESCRIPTOR_RANGE_TYPE_SRV, SRVS, 0),
            range(D3D12_DESCRIPTOR_RANGE_TYPE_UAV, TABLE - SRVS, SRVS),
        ];
        let params = [
            crate::host::root_param_constants(0, CONSTANTS),
            D3D12_ROOT_PARAMETER {
                ParameterType: D3D12_ROOT_PARAMETER_TYPE_DESCRIPTOR_TABLE,
                Anonymous: D3D12_ROOT_PARAMETER_0 {
                    DescriptorTable: D3D12_ROOT_DESCRIPTOR_TABLE {
                        NumDescriptorRanges: ranges.len() as u32,
                        pDescriptorRanges: ranges.as_ptr(),
                    },
                },
                ShaderVisibility: D3D12_SHADER_VISIBILITY_ALL,
            },
        ];
        let sampler = D3D12_STATIC_SAMPLER_DESC {
            Filter: D3D12_FILTER_MIN_MAG_MIP_LINEAR,
            AddressU: D3D12_TEXTURE_ADDRESS_MODE_CLAMP,
            AddressV: D3D12_TEXTURE_ADDRESS_MODE_CLAMP,
            AddressW: D3D12_TEXTURE_ADDRESS_MODE_CLAMP,
            ComparisonFunc: D3D12_COMPARISON_FUNC_NEVER,
            MaxLOD: f32::MAX,
            ShaderRegister: 0,
            RegisterSpace: 0,
            ShaderVisibility: D3D12_SHADER_VISIBILITY_ALL,
            ..Default::default()
        };
        let desc = D3D12_ROOT_SIGNATURE_DESC {
            NumParameters: params.len() as u32,
            pParameters: params.as_ptr(),
            NumStaticSamplers: 1,
            pStaticSamplers: &sampler,
            Flags: D3D12_ROOT_SIGNATURE_FLAG_NONE,
        };
        let kind = D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV;
        // SAFETY: the description points at the live parameters, ranges and sampler; the blob's bytes are used
        // before it is dropped; plain heap creation and queries.
        let (root, views) = unsafe {
            let mut blob: Option<windows::Win32::Graphics::Direct3D::ID3DBlob> = None;
            D3D12SerializeRootSignature(&desc, D3D_ROOT_SIGNATURE_VERSION_1, &mut blob, None)
                .map_err(|e| format!("its root signature ({e})"))?;
            let blob = blob.ok_or("its root signature (no blob)")?;
            let bytes = std::slice::from_raw_parts(blob.GetBufferPointer().cast::<u8>(), blob.GetBufferSize());
            let root: ID3D12RootSignature =
                device.CreateRootSignature(0, bytes).map_err(|e| format!("its root signature ({e})"))?;
            let views: ID3D12DescriptorHeap = device
                .CreateDescriptorHeap(&D3D12_DESCRIPTOR_HEAP_DESC {
                    Type: kind,
                    NumDescriptors: TABLE * TABLES,
                    Flags: D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE,
                    NodeMask: 0,
                })
                .map_err(|e| format!("its heap ({e})"))?;
            (root, views)
        };
        let started = std::time::Instant::now();
        let mut pipelines = Vec::with_capacity(PASSES);
        for pass in 0..PASSES {
            let source = pass_source(pass, shader, switches());
            let code = crate::host::compile(&source, windows::core::s!("main"), windows::core::s!("cs_5_1"))
                .map_err(|e| format!("its pass {pass} did not compile ({e})"))?;
            // SAFETY: the description points at the live code and root signature through the call.
            let pso = unsafe {
                device.CreateComputePipelineState(&D3D12_COMPUTE_PIPELINE_STATE_DESC {
                    pRootSignature: std::mem::transmute_copy(&root),
                    CS: D3D12_SHADER_BYTECODE { pShaderBytecode: code.as_ptr().cast(), BytecodeLength: code.len() },
                    ..Default::default()
                })
            }
            .map_err(|e| format!("its pass {pass}'s pipeline ({e})"))?;
            pipelines.push(pso);
        }
        tracing::info!(ms = started.elapsed().as_millis() as u64, "MVFG frame generation: {PASSES} passes compiled");
        // SAFETY: plain queries of a live heap and device.
        unsafe {
            Ok(Shared {
                cpu: views.GetCPUDescriptorHandleForHeapStart().ptr,
                gpu: views.GetGPUDescriptorHandleForHeapStart().ptr,
                step: device.GetDescriptorHandleIncrementSize(kind),
                views,
                root,
                pipelines,
                next: AtomicU32::new(0),
            })
        }
    }
}

/// The frame before: our copy of its picture, which of [`Context::own`] has its motion and depth, and the part of that
/// in use; `valid` once a generation has kept them.
struct History {
    picture: ID3D12Resource,
    own: usize,
    render: [u32; 2],
    jitter: [f32; 2],
    /// [`Between::to_before`] of that frame; none where the camera's move to it was not known (the first, a cut).
    to_before: Option<[[f32; 4]; 3]>,
    valid: bool,
    /// The picture kept was the title's without its interface ([`Frame::bare`]).
    bare: bool,
}

/// A frame generation context: for pictures of one size and format, and inputs of one render size at most.
pub(crate) struct Context {
    device: ID3D12Device,
    shared: &'static Shared,
    size: [u32; 2],
    format: DXGI_FORMAT,
    render: [u32; 2],
    dilated: ID3D12Resource,
    /// The motion and depth of a frame as the passes read them: this frame's and the one's before, in turn.
    own: [ID3D12Resource; 2],
    /// Where the picture stands still on the screen against its motion.
    still: ID3D12Resource,
    keys: ID3D12Resource,
    levels: Vec<ID3D12Resource>,
    level_size: Vec<[u32; 2]>,
    history: Mutex<History>,
    /// The card memory it took, in bytes.
    pub(crate) memory: u64,
}

// SAFETY: D3D12 objects are free-threaded; the history is behind its lock.
unsafe impl Send for Context {}
// SAFETY: as above.
unsafe impl Sync for Context {}

fn heap_default() -> D3D12_HEAP_PROPERTIES {
    D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_DEFAULT, ..Default::default() }
}

fn make_resource(
    device: &ID3D12Device,
    desc: &D3D12_RESOURCE_DESC,
    state: D3D12_RESOURCE_STATES,
    what: &str,
) -> Result<ID3D12Resource, String> {
    let heap = heap_default();
    let mut made: Option<ID3D12Resource> = None;
    // SAFETY: plain creation of a resource.
    unsafe { device.CreateCommittedResource(&heap, D3D12_HEAP_FLAG_NONE, desc, state, None, &mut made) }
        .map_err(|e| format!("{what} could not be made ({e})"))?;
    let made = made.ok_or_else(|| format!("{what} could not be made"))?;
    // (The tests' device is not the host's, and is in no account.)
    if crate::host::host_if_initialized().is_some_and(|host| host.device == *device) {
        crate::hostmem::committed(crate::hostmem::Pool::FrameGen, &heap, &made);
        crate::residency::set_resource(device, &made, crate::residency::Priority::Critical);
    }
    Ok(made)
}

fn texture_desc(size: [u32; 2], format: DXGI_FORMAT, flags: D3D12_RESOURCE_FLAGS) -> D3D12_RESOURCE_DESC {
    D3D12_RESOURCE_DESC {
        Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
        Width: u64::from(size[0].max(1)),
        Height: size[1].max(1),
        DepthOrArraySize: 1,
        MipLevels: 1,
        Format: format,
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        Flags: flags,
        ..Default::default()
    }
}

/// The state our history copies rest in: a shader's read outside the pixel stage, as the inputs.
const HISTORY_REST: D3D12_RESOURCE_STATES = D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE;

/// A format a shader can read a texture of `format` through: depth formats and typeless ones by their data.
fn read_format(format: DXGI_FORMAT) -> DXGI_FORMAT {
    match format {
        DXGI_FORMAT_D32_FLOAT | DXGI_FORMAT_R32_TYPELESS => DXGI_FORMAT_R32_FLOAT,
        DXGI_FORMAT_D32_FLOAT_S8X24_UINT | DXGI_FORMAT_R32G8X24_TYPELESS => DXGI_FORMAT_R32_FLOAT_X8X24_TYPELESS,
        DXGI_FORMAT_D24_UNORM_S8_UINT | DXGI_FORMAT_R24G8_TYPELESS => DXGI_FORMAT_R24_UNORM_X8_TYPELESS,
        DXGI_FORMAT_D16_UNORM | DXGI_FORMAT_R16_TYPELESS => DXGI_FORMAT_R16_UNORM,
        DXGI_FORMAT_R16G16_TYPELESS => DXGI_FORMAT_R16G16_FLOAT,
        DXGI_FORMAT_R32G32_TYPELESS => DXGI_FORMAT_R32G32_FLOAT,
        DXGI_FORMAT_R16G16B16A16_TYPELESS => DXGI_FORMAT_R16G16B16A16_FLOAT,
        DXGI_FORMAT_R8G8B8A8_TYPELESS => DXGI_FORMAT_R8G8B8A8_UNORM,
        DXGI_FORMAT_B8G8R8A8_TYPELESS => DXGI_FORMAT_B8G8R8A8_UNORM,
        DXGI_FORMAT_R10G10B10A2_TYPELESS => DXGI_FORMAT_R10G10B10A2_UNORM,
        other => other,
    }
}

/// A format the generated pictures can be written through (no sRGB storage).
fn write_format(format: DXGI_FORMAT) -> DXGI_FORMAT {
    match read_format(format) {
        DXGI_FORMAT_R8G8B8A8_UNORM_SRGB => DXGI_FORMAT_R8G8B8A8_UNORM,
        DXGI_FORMAT_B8G8R8A8_UNORM_SRGB => DXGI_FORMAT_B8G8R8A8_UNORM,
        other => other,
    }
}

impl Context {
    /// A context for pictures of `size` and `format`, from inputs of `render` at most.
    pub(crate) fn make(size: [u32; 2], format: DXGI_FORMAT, render: [u32; 2]) -> Result<Context, String> {
        let host = crate::host::host().ok_or("no host device")?;
        Context::make_on(&host.device, shared(&host.device)?, size, format, render)
    }

    /// [`Context::make`] on `device`, with the passes made on it.
    fn make_on(
        device: &ID3D12Device,
        shared: &'static Shared,
        size: [u32; 2],
        format: DXGI_FORMAT,
        render: [u32; 2],
    ) -> Result<Context, String> {
        let make_resource = |desc: &_, state, what: &str| make_resource(device, desc, state, what);
        let uav = D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS;
        let state = D3D12_RESOURCE_STATE_UNORDERED_ACCESS;
        let dilated = make_resource(&texture_desc(render, DXGI_FORMAT_R16G16B16A16_FLOAT, uav), state, "the dilated motion")?;
        let own_desc = texture_desc(render, DXGI_FORMAT_R16G16B16A16_FLOAT, uav);
        let own = [make_resource(&own_desc, state, "the kept motion")?, make_resource(&own_desc, state, "the kept motion")?];
        let elements = u64::from(render[0].max(1)) * u64::from(render[1].max(1));
        let keys_desc = D3D12_RESOURCE_DESC {
            Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
            Width: elements * 4,
            Height: 1,
            DepthOrArraySize: 1,
            MipLevels: 1,
            Format: DXGI_FORMAT_UNKNOWN,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
            Flags: uav,
            ..Default::default()
        };
        let keys = make_resource(&keys_desc, state, "the scatter keys")?;
        let mut levels = Vec::with_capacity(LEVELS + 1);
        let mut level_size = Vec::with_capacity(LEVELS + 1);
        let mut s = render;
        for l in 0..=LEVELS {
            if l > 0 {
                s = [s[0].div_ceil(2).max(1), s[1].div_ceil(2).max(1)];
            }
            levels.push(make_resource(&texture_desc(s, DXGI_FORMAT_R16G16B16A16_FLOAT, uav), state, "a motion level")?);
            level_size.push(s);
        }
        let picture = make_resource(&texture_desc(size, format, D3D12_RESOURCE_FLAG_NONE), HISTORY_REST, "the picture before")?;
        let still = make_resource(&texture_desc(size, DXGI_FORMAT_R8_UINT, uav), state, "the still places")?;
        // (The levels together are a third more than the finest.)
        let memory = elements * (8 * 3 + 8 * 4 / 3 + 4) + (4 + 1) * u64::from(size[0]) * u64::from(size[1]);
        Ok(Context {
            device: device.clone(),
            shared,
            size,
            format,
            render,
            dilated,
            own,
            still,
            keys,
            levels,
            level_size,
            history: Mutex::new(History {
                picture,
                own: 0,
                render: [0, 0],
                jitter: [0.0, 0.0],
                to_before: None,
                valid: false,
                bare: false,
            }),
            memory,
        })
    }

    /// Records the generation of `f.outputs.len()` frames between the frame before and `f`'s picture on `list`,
    /// at even steps. False where it starts anew ([`starts_anew`]): there is nothing to generate between, the outputs
    /// are left as they were, and only what the next generation needs of this frame is kept. Err: what failed.
    pub(crate) fn generate(&self, list: &ID3D12GraphicsCommandList, f: &Frame) -> Result<bool, String> {
        let (device, shared) = (&self.device, self.shared);
        if f.size != self.size || f.format != self.format || f.render[0] > self.render[0] || f.render[1] > self.render[1] {
            return Err(format!(
                "the frame ({}x{} format {}, render {}x{}) does not fit the context",
                f.size[0], f.size[1], f.format.0, f.render[0], f.render[1]
            ));
        }
        let count = f.outputs.len().min(MOST as usize);
        if count == 0 {
            return Ok(false);
        }
        let mut history = self.history.lock().unwrap_or_else(|e| e.into_inner());
        let anew = starts_anew(history.valid, f.reset, history.bare, f.bare);
        let mut flags = switches();
        if f.depth_inverted {
            flags |= F_DEPTH_INVERTED;
        }
        if read_format(f.format) == DXGI_FORMAT_R16G16B16A16_FLOAT {
            flags |= F_HDR;
        } else if pq(f.format) {
            flags |= F_PQ;
        }
        if anew {
            flags |= F_ANEW;
        } else if history.to_before.is_none() && f.camera.is_some() {
            flags |= F_CUT;
        }
        let a_render = if history.valid { history.render } else { f.render };
        let a_jitter = if history.valid { history.jitter } else { f.jitter };
        let between = f.camera.unwrap_or(Between::STILL);
        let base = Constants {
            rsz: [f.render[0].max(1), f.render[1].max(1)],
            rsz_a: [a_render[0].max(1), a_render[1].max(1)],
            osz: f.size,
            vscale: f.vectors_scale,
            t: 0.5,
            level: 0,
            flags,
            near: f.planes[0],
            far: f.planes[1],
            pad: 0,
            jitter: f.jitter,
            jitter_a: a_jitter,
            pad_a: [0, 0],
            to_a: between.to_before,
            to_b: between.from_before,
            before_a: move_before(history.to_before.filter(|_| history.valid), between),
        };

        // The tables: one per generated frame, alike but for the output.
        let first = shared.next.fetch_add(count as u32, Relaxed);
        let srv = |resource: &ID3D12Resource, format: DXGI_FORMAT, at: D3D12_CPU_DESCRIPTOR_HANDLE| {
            let desc = D3D12_SHADER_RESOURCE_VIEW_DESC {
                Format: read_format(format),
                ViewDimension: D3D12_SRV_DIMENSION_TEXTURE2D,
                Shader4ComponentMapping: D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING,
                Anonymous: D3D12_SHADER_RESOURCE_VIEW_DESC_0 {
                    Texture2D: D3D12_TEX2D_SRV { MostDetailedMip: 0, MipLevels: 1, ..Default::default() },
                },
            };
            // SAFETY: a live resource and a slot of our heap.
            unsafe { device.CreateShaderResourceView(resource, Some(&desc), at) };
        };
        let uav_tex = |resource: &ID3D12Resource, format: DXGI_FORMAT, at: D3D12_CPU_DESCRIPTOR_HANDLE| {
            let desc = D3D12_UNORDERED_ACCESS_VIEW_DESC {
                Format: format,
                ViewDimension: D3D12_UAV_DIMENSION_TEXTURE2D,
                Anonymous: D3D12_UNORDERED_ACCESS_VIEW_DESC_0 { Texture2D: D3D12_TEX2D_UAV { MipSlice: 0, PlaneSlice: 0 } },
            };
            // SAFETY: a live resource and a slot of our heap.
            unsafe { device.CreateUnorderedAccessView(resource, None::<&ID3D12Resource>, Some(&desc), at) };
        };
        let format_of = |r: &ID3D12Resource| {
            // SAFETY: a live resource.
            unsafe { r.GetDesc() }.Format
        };
        let mut tables = Vec::with_capacity(count);
        for k in 0..count {
            let slot = (first + k as u32) % TABLES * TABLE;
            let cpu = |at: u32| D3D12_CPU_DESCRIPTOR_HANDLE { ptr: shared.cpu + ((slot + at) * shared.step) as usize };
            srv(&history.picture, f.format, cpu(0));
            srv(f.picture, f.format, cpu(1));
            srv(f.depth, format_of(f.depth), cpu(2));
            srv(f.vectors, format_of(f.vectors), cpu(3));
            uav_tex(&self.dilated, DXGI_FORMAT_R16G16B16A16_FLOAT, cpu(SRVS));
            let keys = D3D12_UNORDERED_ACCESS_VIEW_DESC {
                Format: DXGI_FORMAT_R32_UINT,
                ViewDimension: D3D12_UAV_DIMENSION_BUFFER,
                Anonymous: D3D12_UNORDERED_ACCESS_VIEW_DESC_0 {
                    Buffer: D3D12_BUFFER_UAV {
                        FirstElement: 0,
                        NumElements: self.render[0].max(1) * self.render[1].max(1),
                        ..Default::default()
                    },
                },
            };
            // SAFETY: a live buffer and a slot of our heap.
            unsafe { device.CreateUnorderedAccessView(&self.keys, None::<&ID3D12Resource>, Some(&keys), cpu(SRVS + 1)) };
            for (l, level) in self.levels.iter().enumerate() {
                uav_tex(level, DXGI_FORMAT_R16G16B16A16_FLOAT, cpu(SRVS + 2 + l as u32));
            }
            uav_tex(&f.outputs[k], write_format(f.format), cpu(OUTPUT));
            uav_tex(&self.own[1 - history.own], DXGI_FORMAT_R16G16B16A16_FLOAT, cpu(OUTPUT + 1));
            uav_tex(&self.own[history.own], DXGI_FORMAT_R16G16B16A16_FLOAT, cpu(OUTPUT + 2));
            uav_tex(&self.still, DXGI_FORMAT_R8_UINT, cpu(OUTPUT + 3));
            tables.push(D3D12_GPU_DESCRIPTOR_HANDLE { ptr: shared.gpu + u64::from(slot * shared.step) });
        }

        let groups = |s: [u32; 2]| (s[0].div_ceil(8), s[1].div_ceil(8));
        let all_uav = D3D12_RESOURCE_BARRIER {
            Type: D3D12_RESOURCE_BARRIER_TYPE_UAV,
            Flags: D3D12_RESOURCE_BARRIER_FLAG_NONE,
            Anonymous: D3D12_RESOURCE_BARRIER_0 {
                UAV: std::mem::ManuallyDrop::new(D3D12_RESOURCE_UAV_BARRIER { pResource: std::mem::ManuallyDrop::new(None) }),
            },
        };
        // SAFETY: an open list; our heap, root signature and pipelines, live for the run; tables written above;
        // resources that live at least as long as the list (the context's, kept by the caller until its lists have
        // run; the caller's inputs and pictures, likewise).
        unsafe {
            let dispatch = |pass: usize, table: D3D12_GPU_DESCRIPTOR_HANDLE, c: &Constants, size: [u32; 2]| {
                list.SetPipelineState(&shared.pipelines[pass]);
                list.SetComputeRoot32BitConstants(0, CONSTANTS, (c as *const Constants).cast(), 0);
                list.SetComputeRootDescriptorTable(1, table);
                let (x, y) = groups(size);
                list.Dispatch(x, y, 1);
                list.ResourceBarrier(std::slice::from_ref(&all_uav));
                #[cfg(test)]
                stamps::after(list, pass);
            };
            list.SetDescriptorHeaps(&[Some(shared.views.clone())]);
            list.SetComputeRootSignature(&shared.root);
            #[cfg(test)]
            stamps::after(list, usize::MAX);
            if flags & F_CUT != 0 {
                // One group each: the first keys cleared, then the places counted there whose motion says that the
                // camera went on as it did.
                dispatch(CLEAR, tables[0], &base, [8, 8]);
                dispatch(PREP, tables[0], &Constants { level: 1, ..base }, [8, 8]);
            }
            // (Also what the next generation needs of this frame; and, of the frame before, what this one does, which
            // may be of another size.)
            dispatch(PREP, tables[0], &base, [0, 1].map(|i| base.rsz[i].max(base.rsz_a[i])));
            if !anew {
                // (A group more each way: they lie round the picture's middle.)
                dispatch(STILL, tables[0], &base, f.size.map(|s| s + 8));
            }
            for (k, &table) in tables.iter().enumerate().take(if anew { 0 } else { count }) {
                let mut c = base;
                c.t = (k + 1) as f32 / (count + 1) as f32;
                dispatch(CLEAR, table, &c, self.level_size[0]);
                dispatch(KEYS, table, &c, f.render);
                dispatch(SCATTER, table, &c, f.render);
                for l in 0..LEVELS {
                    c.level = l as u32;
                    dispatch(DOWN, table, &c, self.level_size[l + 1]);
                }
                for l in (0..LEVELS).rev() {
                    c.level = l as u32;
                    dispatch(UP, table, &c, self.level_size[l]);
                }
                c.level = 0;
                dispatch(RESOLVE, table, &c, f.size);
            }
            // This frame becomes the frame before.
            let copy = |from: &ID3D12Resource, to: &ID3D12Resource| {
                list.ResourceBarrier(&[
                    transition(from, D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE, D3D12_RESOURCE_STATE_COPY_SOURCE),
                    transition(to, HISTORY_REST, D3D12_RESOURCE_STATE_COPY_DEST),
                ]);
                list.CopyResource(to, from);
                list.ResourceBarrier(&[
                    transition(from, D3D12_RESOURCE_STATE_COPY_SOURCE, D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE),
                    transition(to, D3D12_RESOURCE_STATE_COPY_DEST, HISTORY_REST),
                ]);
            };
            copy(f.picture, &history.picture);
        }
        history.render = f.render;
        history.own = 1 - history.own;
        history.jitter = f.jitter;
        history.to_before = f.camera.map(|camera| camera.to_before);
        history.valid = true;
        history.bare = f.bare;
        Ok(!anew)
    }
}

/// Whether [`interface`] can run now: its shader is compiled, here if nobody has begun to. Not while [`being_made`]:
/// that is not waited for, and is not never.
pub(crate) fn interface_ready() -> bool {
    !being_made() && crate::host::host().is_some_and(|host| shared(&host.device).is_ok())
}

/// Records on `list` the title's interface put back over `outputs`, frames generated from its pictures without it:
/// where `picture` (the title's) and `hudless` (the same before the interface was drawn, [`crate::hudless`]) differ,
/// `picture`'s, unmoved, so the interface does not move with the scene. `picture` and `hudless` of `size` and
/// `format`, in the state of a shader's read outside the pixel stage; the outputs in that of unordered access; each
/// left as it was. Err: what failed.
pub(crate) fn interface(
    list: &ID3D12GraphicsCommandList,
    picture: &ID3D12Resource,
    hudless: &ID3D12Resource,
    outputs: &[ID3D12Resource],
    size: [u32; 2],
    format: DXGI_FORMAT,
) -> Result<(), String> {
    let host = crate::host::host().ok_or("no host device")?;
    interface_on(&host.device, shared(&host.device)?, list, picture, hudless, outputs, size, format)
}

/// [`interface`] on `device`, with the passes made on it.
#[allow(clippy::too_many_arguments)]
fn interface_on(
    device: &ID3D12Device,
    shared: &Shared,
    list: &ID3D12GraphicsCommandList,
    picture: &ID3D12Resource,
    hudless: &ID3D12Resource,
    outputs: &[ID3D12Resource],
    size: [u32; 2],
    format: DXGI_FORMAT,
) -> Result<(), String> {
    // SAFETY: live resources.
    let (a, b) = unsafe { (picture.GetDesc(), hudless.GetDesc()) };
    if (a.Width, a.Height) != (b.Width, b.Height) || read_format(a.Format) != read_format(b.Format) {
        return Err(format!(
            "the picture ({}x{} format {}) and the one without the interface ({}x{} format {}) differ",
            a.Width, a.Height, a.Format.0, b.Width, b.Height, b.Format.0
        ));
    }
    if outputs.is_empty() {
        return Ok(());
    }
    let mut flags = 0;
    if read_format(format) == DXGI_FORMAT_R16G16B16A16_FLOAT {
        flags |= F_HDR;
    } else if pq(format) {
        flags |= F_PQ;
    }
    let constants = Constants { osz: size, flags, ..Default::default() };
    // One table a frame: t0 the picture, t1 the one without the interface, u8 the frame; the pass reads no other.
    let first = shared.next.fetch_add(outputs.len() as u32, Relaxed);
    let srv = D3D12_SHADER_RESOURCE_VIEW_DESC {
        Format: read_format(format),
        ViewDimension: D3D12_SRV_DIMENSION_TEXTURE2D,
        Shader4ComponentMapping: D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING,
        Anonymous: D3D12_SHADER_RESOURCE_VIEW_DESC_0 {
            Texture2D: D3D12_TEX2D_SRV { MostDetailedMip: 0, MipLevels: 1, ..Default::default() },
        },
    };
    let uav = D3D12_UNORDERED_ACCESS_VIEW_DESC {
        Format: write_format(format),
        ViewDimension: D3D12_UAV_DIMENSION_TEXTURE2D,
        Anonymous: D3D12_UNORDERED_ACCESS_VIEW_DESC_0 { Texture2D: D3D12_TEX2D_UAV { MipSlice: 0, PlaneSlice: 0 } },
    };
    let mut tables = Vec::with_capacity(outputs.len());
    for (k, output) in outputs.iter().enumerate() {
        let slot = (first + k as u32) % TABLES * TABLE;
        let cpu = |at: u32| D3D12_CPU_DESCRIPTOR_HANDLE { ptr: shared.cpu + ((slot + at) * shared.step) as usize };
        // SAFETY: live resources and slots of our heap.
        unsafe {
            device.CreateShaderResourceView(picture, Some(&srv), cpu(0));
            device.CreateShaderResourceView(hudless, Some(&srv), cpu(1));
            device.CreateUnorderedAccessView(output, None::<&ID3D12Resource>, Some(&uav), cpu(OUTPUT));
        }
        tables.push(D3D12_GPU_DESCRIPTOR_HANDLE { ptr: shared.gpu + u64::from(slot * shared.step) });
    }
    let all_uav = D3D12_RESOURCE_BARRIER {
        Type: D3D12_RESOURCE_BARRIER_TYPE_UAV,
        Flags: D3D12_RESOURCE_BARRIER_FLAG_NONE,
        Anonymous: D3D12_RESOURCE_BARRIER_0 {
            UAV: std::mem::ManuallyDrop::new(D3D12_RESOURCE_UAV_BARRIER { pResource: std::mem::ManuallyDrop::new(None) }),
        },
    };
    // SAFETY: an open list; our heap, root signature and pipeline, live for the run; tables written above; the
    // caller's resources live until the list has run.
    unsafe {
        // (the generator's writes to the frames finished before they are read here)
        list.ResourceBarrier(std::slice::from_ref(&all_uav));
        list.SetDescriptorHeaps(&[Some(shared.views.clone())]);
        list.SetComputeRootSignature(&shared.root);
        list.SetPipelineState(&shared.pipelines[INTERFACE]);
        list.SetComputeRoot32BitConstants(0, CONSTANTS, (&constants as *const Constants).cast(), 0);
        for table in tables {
            list.SetComputeRootDescriptorTable(1, table);
            list.Dispatch(size[0].div_ceil(8), size[1].div_ceil(8), 1);
        }
        list.ResourceBarrier(std::slice::from_ref(&all_uav));
    }
    Ok(())
}

/// Temporary: a time stamp after each pass, where a heap is set.
#[cfg(test)]
pub(crate) mod stamps {
    use super::*;
    thread_local! {
        pub(crate) static HEAP: std::cell::RefCell<Option<(ID3D12QueryHeap, Vec<usize>)>> = const { std::cell::RefCell::new(None) };
    }
    pub(crate) fn after(list: &ID3D12GraphicsCommandList, pass: usize) {
        HEAP.with(|h| {
            if let Some((heap, passes)) = h.borrow_mut().as_mut() {
                // SAFETY: an open list; the heap lives until its run was waited for.
                unsafe { list.EndQuery(&*heap, D3D12_QUERY_TYPE_TIMESTAMP, passes.len() as u32) };
                passes.push(pass);
            }
        });
    }
}
