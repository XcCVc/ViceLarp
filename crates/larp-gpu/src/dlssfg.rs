//! Frame generation between the title's presented frames, by one of two
//! generators: NVIDIA's DLSS frame generation, or AMD's FSR frame
//! generation ([`crate::fsrfg`]). How many frames are generated to each of
//! the title's (none, or one to five: 2x to 6x) and by which
//! generator are asked for at any time ([`ask`], [`ask_generator`], from the
//! layer's settings: at the start and from its menu), within what the
//! generator offers ([`offered`]: DLSS up to five, FSR one); off until
//! asked. Unless one is named, DLSS generates where NGX offers frame
//! generation, else FSR where AMD's runtime does. Either generator works
//! with either of the layer's upscalers: both answer the title's upscaler
//! dispatch, which gives frame generation its inputs.
//!
//! DittoSR's generator ([`Generator::Ditto`]) is the FSR path
//! ([`crate::fsrfg`]) on DittoSR's runtime ([`crate::ffx::Library::Ditto`]),
//! one frame to each of the title's. It is named, never the default.
//!
//! DLSS's feature is NGX's frame generation, made and evaluated through the
//! same core the upscaler uses ([`crate::dlss`]); nothing of NVIDIA's is
//! linked. FSR's context is made and driven through AMD's runtime
//! ([`crate::ffx`]). Both write into the same pictures of ours, and need
//! the same three things of each of the title's frames:
//!
//! - its depth and motion vectors, which the title names in its upscaler
//!   dispatch and may write again before its present: [`dispatched`] copies
//!   them, in the title's list where the dispatch stands, into textures of
//!   ours;
//! - its camera, read from the title's viewport record at the same point
//!   (through what `apps/larp` set with [`set_camera_source`]);
//! - its final picture, which is what the title presents: [`present`].
//!
//! The title records a frame's dispatch, submits its lists and presents on
//! different threads, and it records the next frame while this one is still
//! to be presented; so what [`dispatched`] gathers waits by title list until
//! that list is submitted ([`submitted`], on the thread that also presents).
//!
//! At a present the frames between the last picture and this one are
//! generated on a list of ours; the first is shown as soon as the card has
//! made it, the others and the title's own picture, kept in a texture of
//! ours, at even steps of the title's frame time, all by a thread of ours
//! ([`pacer`]), the only one that presents pictures of ours. The title's
//! present call never waits for any of it (only, when it presents a frame
//! itself, for a Present of ours under way: [`SHOWING`]).
//!
//! Where the title presents more planes than its picture (`crate::planes`:
//! its interface, of another size), frames are generated from the picture
//! alone, at its own size. The other planes are copied into textures of
//! ours at the present, since the title draws into its own again before
//! the last of the frame's pictures is shown, and every picture shown is
//! drawn over the window with those copies blended over it: the generated
//! ones carry the interface of the frame they lead up to, and no interface
//! goes through the generation.
//!
//! A count asked for is taken at the title's next present ([`switch`]),
//! the one point where nothing of ours is between two of its frames but
//! what still waits to be shown of the last, which every present catches
//! up with:
//!
//! - on: the presenting side ([`Presenting`]) is made there and the pacer
//!   started; inputs gathered before are let go, so the first frame
//!   generated to is one whose dispatch was copied after; the feature is
//!   made at the first frame with inputs (MVFG's not before its passes are
//!   compiled, on a thread of their own: the title's frames are shown as
//!   they are until then, [`waits_for_passes`]);
//! - off: what waits of the last frame is caught up with, our lists are
//!   waited for, and the presenting side, the feature, our pictures and
//!   input copies are released; the title's presents go the plain way, as
//!   in a run that never had frame generation;
//! - from one count to another: the feature stays, since the count is
//!   given to it with each evaluation (`DLSSG.MultiFrameCount`), not at its
//!   making; our pictures are made again for the new count and its next
//!   evaluation starts anew;
//! - from one generator to the other: the other's feature is made at the
//!   next frame with inputs, and the one before goes once the lists that
//!   named it have run; the generation starts anew.
//!
//! A generator given up after failures ([`give_up`]) goes off at the next
//! present and stays off: a count asked of it later is not taken, and
//! [`offered`] says why; unless one is named, the other generates if it
//! can. A feature a generator refuses to make is not asked of it again
//! for the same picture, render size and flags; it steps aside meanwhile,
//! and the other does not take over.

use std::collections::VecDeque;
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering::{Acquire, Relaxed, Release}};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};

use windows::Win32::Graphics::Direct3D12::{
    D3D12_COMMAND_LIST_TYPE_COMPUTE, D3D12_COMMAND_LIST_TYPE_DIRECT, D3D12_COMMAND_QUEUE_DESC, D3D12_FENCE_FLAG_NONE,
    D3D12_HEAP_FLAG_NONE, D3D12_HEAP_PROPERTIES, D3D12_HEAP_TYPE_DEFAULT, D3D12_RESOURCE_DESC,
    D3D12_RESOURCE_DIMENSION_TEXTURE2D,
    D3D12_RESOURCE_FLAG_ALLOW_DEPTH_STENCIL, D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS, D3D12_RESOURCE_FLAG_NONE,
    D3D12_RESOURCE_STATE_COPY_DEST, D3D12_RESOURCE_STATE_COPY_SOURCE, D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE,
    D3D12_RESOURCE_STATE_PIXEL_SHADER_RESOURCE, D3D12_RESOURCE_STATE_PRESENT, D3D12_RESOURCE_STATE_RENDER_TARGET,
    D3D12_RESOURCE_STATE_UNORDERED_ACCESS, D3D12_RESOURCE_STATES, ID3D12CommandAllocator, ID3D12CommandQueue,
    ID3D12Fence, ID3D12GraphicsCommandList, ID3D12Resource,
};
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_FORMAT, DXGI_FORMAT_R10G10B10A2_UNORM, DXGI_FORMAT_R16G16B16A16_FLOAT, DXGI_SAMPLE_DESC,
};
use windows::Win32::Graphics::Dxgi::IDXGISwapChain3;
use windows::core::Interface;

use crate::dlss::{Map, Params, init_result_text, result_text, succeeded};
use crate::host::{Host, HostList, transition};
use crate::object::This;

/// `NVSDK_NGX_Feature_FrameGeneration`.
const NGX_FEATURE_FRAME_GENERATION: i32 = 11;

/// `NVSDK_NGX_Result_FAIL_InvalidParameter`.
const NGX_INVALID_PARAMETER: u32 = 0xBAD0_0005;

fn color_buffers_hdr(format: i32, hdr_active: bool) -> bool {
    format == DXGI_FORMAT_R16G16B16A16_FLOAT.0
        || (format == DXGI_FORMAT_R10G10B10A2_UNORM.0 && hdr_active)
}

#[cfg(test)]
mod hdr_tests {
    use super::*;

    #[test]
    fn color_buffers_hdr_tracks_scrgb_and_active_hdr10_pq() {
        assert!(color_buffers_hdr(DXGI_FORMAT_R16G16B16A16_FLOAT.0, false));
        assert!(color_buffers_hdr(DXGI_FORMAT_R16G16B16A16_FLOAT.0, true));
        assert!(color_buffers_hdr(DXGI_FORMAT_R10G10B10A2_UNORM.0, true));
        assert!(!color_buffers_hdr(DXGI_FORMAT_R10G10B10A2_UNORM.0, false));
        assert!(!color_buffers_hdr(windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_R8G8B8A8_UNORM.0, true));
    }
}

/// The most frames generated to one of the title's (a 6x rate).
const MOST_GENERATED: u32 = 5;

/// The state our input copies are in between the lists that use them.
const INPUT_REST: D3D12_RESOURCE_STATES = D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE;

/// The state our pictures (the kept frame and the generated ones) are in
/// between the lists that use them: the two they are shown from, a copy
/// where a picture has the window's size and nothing lies over it, a draw
/// where not.
const PICTURE_REST: D3D12_RESOURCE_STATES =
    D3D12_RESOURCE_STATES(D3D12_RESOURCE_STATE_COPY_SOURCE.0 | D3D12_RESOURCE_STATE_PIXEL_SHADER_RESOURCE.0);

/// The state our copies of the planes over the picture are in between the
/// lists that use them: the one they are drawn from.
const OVER_REST: D3D12_RESOURCE_STATES = D3D12_RESOURCE_STATE_PIXEL_SHADER_RESOURCE;

/// Evaluations that fail in a row before a generator is given up for the
/// run.
const FAILURES_TO_GIVE_UP: u32 = 8;

/// The frames FSR generates to one of the title's: the one between two of
/// them (`frame-interpolation.md`).
const FSR_MOST: u32 = 1;

/// What generates the frames.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Generator {
    /// NVIDIA's, through NGX.
    Dlss,
    /// AMD's, through its FidelityFX runtime ([`crate::fsrfg`]).
    Fsr,
    /// The layer's own, from the title's motion vectors ([`crate::mvfg`]).
    Mvfg,
    /// DittoSR's, through its runtime, on the same path as AMD's.
    Ditto,
}

impl Generator {
    const ALL: [Generator; 4] = [Generator::Dlss, Generator::Fsr, Generator::Mvfg, Generator::Ditto];

    fn index(self) -> usize {
        self as usize
    }

    pub fn name(self) -> &'static str {
        match self {
            Generator::Dlss => "DLSS",
            Generator::Fsr => "FSR",
            Generator::Mvfg => "MVFG",
            Generator::Ditto => "DittoSR",
        }
    }

    /// What the card's time in its generation goes under
    /// (`crate::cardzones`).
    fn card_name(self) -> &'static str {
        match self {
            Generator::Dlss => "layer: DLSS frame generation",
            Generator::Fsr => "layer: FSR frame generation",
            Generator::Mvfg => "layer: MVFG frame generation",
            Generator::Ditto => "layer: DittoSR frame generation",
        }
    }

    /// The FidelityFX runtime of a generator on the FSR path.
    fn library(self) -> crate::ffx::Library {
        match self {
            Generator::Ditto => crate::ffx::Library::Ditto,
            _ => crate::ffx::Library::Amd,
        }
    }
}

/// The count last given to [`ask`].
static ASKED: AtomicU32 = AtomicU32::new(0);

/// The generator last given to [`ask_generator`]: 1 DLSS, 2 FSR, 3 MVFG,
/// 4 DittoSR, 0 the default.
static ASKED_GENERATOR: AtomicU32 = AtomicU32::new(0);

/// [`prepare`]'s findings by generator: the raw hardware/driver most frames
/// each generates to one of the title's, or why it is not there.
/// (`crate::mfg::effective_max_generated` is applied dynamically so late
/// `nvngx_dlssg.dll` loads on Ada/Blackwell are never frozen at 2x.)
static OFFERED: [OnceLock<Result<u32, String>>; 4] = [const { OnceLock::new() }; 4];

/// The versions of FSR frame generation AMD's runtime offers on the card,
/// newest first; and the one it runs for the last context made.
static FSR_VERSIONS: OnceLock<Vec<String>> = OnceLock::new();
static FSR_RUNS: Mutex<Option<String>> = Mutex::new(None);

/// Why a generator was given up for the run, once it was.
static GAVE_UP: [OnceLock<String>; 4] = [const { OnceLock::new() }; 4];

/// Frame generation does without [`prepare`] only where the layer does not
/// answer the title's upscaler.
const NO_UPSCALER: &str =
    "the layer does not answer the title's upscaler, and the frame's depth and motion vectors come from its dispatch";

const NO_CAMERA_HOOK: &str = "no hook for this build (the title's viewport records): no camera";

/// Why `generator` has no answer of [`prepare`]'s: the layer does not answer
/// the title's upscaler. Where that is because the generator's own runtime
/// is not there (no `fsr\` or `dlss\` folder, as with an UPDATE package
/// extracted alone), that is what is said: it is what the user can mend.
fn not_prepared(generator: Generator) -> String {
    let upscaler = match generator {
        Generator::Dlss => Some(crate::dlss::DLSS),
        Generator::Fsr => Some(crate::dlss::FSR),
        Generator::Ditto => Some(crate::dlss::DITTO),
        Generator::Mvfg => None,
    };
    no_upscaler(upscaler.and_then(crate::dlss::why_missing))
}

/// [`not_prepared`]'s words, by why the generator's runtime is not there.
fn no_upscaler(runtime: Option<&str>) -> String {
    match runtime {
        Some(why) => format!("its runtime is not there ({why}), so the layer does not answer the title's upscaler"),
        None => NO_UPSCALER.to_owned(),
    }
}

/// `generator` can generate in this run.
fn can(generator: Generator) -> bool {
    GAVE_UP[generator.index()].get().is_none() && matches!(OFFERED[generator.index()].get(), Some(Ok(_)))
}

/// The most frames `generator` can generate to one of the title's, or why
/// it cannot in this run.
fn offered_by(generator: Generator) -> Result<u32, String> {
    if let Some(why) = GAVE_UP[generator.index()].get() {
        return Err(format!("given up for the rest of the run: {why}"));
    }
    let raw = OFFERED[generator.index()].get().cloned().unwrap_or_else(|| Err(not_prepared(generator)))?;
    Ok(match generator {
        Generator::Dlss => crate::mfg::effective_max_generated(raw).clamp(1, MOST_GENERATED),
        _ => raw,
    })
}

/// The generator [`ask_generator`] named; unless it named one, DLSS where it
/// can generate, else FSR where it can.
fn chosen() -> Generator {
    match ASKED_GENERATOR.load(Relaxed) {
        1 => Generator::Dlss,
        2 => Generator::Fsr,
        3 => Generator::Mvfg,
        4 => Generator::Ditto,
        _ if !can(Generator::Dlss) && can(Generator::Fsr) => Generator::Fsr,
        _ => Generator::Dlss,
    }
}

/// The generator that generates when frames are asked for, and the most
/// frames it can generate to one of the title's (DLSS 1 to 3, FSR 1); or
/// why there is no frame generation in this run (no upscaler of the
/// layer's, no camera hook, an old driver, no AMD runtime, given up after
/// failures, ...).
pub fn offered() -> Result<(Generator, u32), String> {
    let generator = chosen();
    offered_by(generator).map(|most| (generator, most)).map_err(|why| {
        if ASKED_GENERATOR.load(Relaxed) == 0 {
            let fsr = offered_by(Generator::Fsr).err().unwrap_or_default();
            format!("DLSS: {why}; FSR: {fsr}")
        } else {
            format!("{}: {why}", generator.name())
        }
    })
}

/// Asks for `count` frames generated to each of the title's (0: off), from
/// any thread at any time; taken at the title's next present. What will be
/// generated: `count` within what [`offered`] says, 0 where it offers none.
pub fn ask(count: u32) -> u32 {
    ASKED.store(count.min(MOST_GENERATED), Relaxed);
    let (generator, runs) = wanted();
    // Said once a change: a count above what the generator makes runs as
    // its most (FSR's 4x is 2x), which the menu's row and status line say.
    static SAID: AtomicU32 = AtomicU32::new(0);
    let asked = asked();
    if runs > 0 && asked > runs {
        let key = (generator.index() as u32 + 1) << 16 | asked << 8 | runs;
        if SAID.swap(key, Relaxed) != key {
            tracing::info!(
                generator = generator.name(),
                asked = format_args!("{}x", asked + 1),
                runs = format_args!("{}x", runs + 1),
                "frame generation: asked for more pictures than the generator makes; it makes its most"
            );
        }
    } else {
        SAID.store(0, Relaxed);
    }
    runs
}

/// Asks for a generator (1 DLSS, 2 FSR, 3 MVFG, 4 DittoSR; `None`: the
/// default, DLSS where it can generate, else FSR), from any thread at any
/// time; taken at the title's next present.
pub fn ask_generator(which: Option<u32>) {
    ASKED_GENERATOR.store(
        match which {
            Some(n @ (1..=4)) => n,
            _ => 0,
        },
        Relaxed,
    );
}

/// For the settings menu: how frame generation stands against what was
/// asked for, and which generator generates; empty while none is asked for.
pub fn status() -> String {
    let asked = asked();
    if asked == 0 {
        return String::new();
    }
    if let Some(said) = crate::slfg::status() {
        return said;
    }
    let (generator, most) = match offered() {
        Ok(found) => found,
        Err(why) => return larp_core::i18n::format("status.not_there", &[&why]),
    };
    // The layer's upscaler, whose dispatch gives the inputs: as the title
    // was last told, without fixing what it is told first.
    if !crate::dlss::on() {
        return larp_core::i18n::text("status.fg_needs_upscaler").to_owned();
    }
    let count = asked.min(most);
    let live = (running(), generated_each()) == (Some(generator), count)
        && !(generator == Generator::Mvfg && crate::mvfg::being_made());
    let mut said = if !live {
        larp_core::i18n::format("status.fg_next_present", &[&generator.name()])
    } else {
        match generator {
            Generator::Dlss => larp_core::i18n::format("status.fg_dlss_active", &[&count, &(count + 1)]),
            Generator::Fsr => larp_core::i18n::format("status.fg_fsr_active", &[&count, &(count + 1), &fsr_version()]),
            Generator::Mvfg => larp_core::i18n::format("status.fg_mvfg_active", &[&count, &(count + 1)]),
            Generator::Ditto => larp_core::i18n::format("status.fg_ditto_active", &[&count, &(count + 1)]),
        }
    };
    if asked > most {
        said.push(' ');
        said.push_str(&larp_core::i18n::format("status.fg_most", &[&(most + 1)]));
        if points_to_mvfg(generator, most, offered_by(Generator::Mvfg).ok()) {
            said.push(' ');
            said.push_str(larp_core::i18n::text("status.fg_more_mvfg"));
        }
    }
    if live && stands_aside(LATELY.load(Relaxed)) {
        // The title's own menus and loading screens, or a camera or an upscaler that gives nothing: no multiple is on
        // screen now, whatever is asked.
        said.push(' ');
        said.push_str(larp_core::i18n::text(if FAILING.load(Relaxed) { "status.fg_failing" } else { "status.fg_aside" }));
    } else if live {
        let hz = crate::dxgi::host_refresh();
        if let Some(made) = past_screen(crate::frame::target_fps(), count, hz) {
            said.push(' ');
            said.push_str(&larp_core::i18n::format("status.fg_past_screen", &[&made, &hz]));
        }
    }
    if generator == Generator::Dlss
        && let Some(note) = crate::mfg::status_note()
    {
        said.push(' ');
        said.push_str(&note);
    }
    said
}

/// The frames a second on screen where they pass a display of `hz`: the
/// cap times the title's frame and the `each` made to it, when that is
/// more than 2% past `hz` (as the launcher judges it). None uncapped
/// (`cap` 0), as the rate is not known then.
fn past_screen(cap: u32, each: u32, hz: u32) -> Option<u32> {
    let made = cap.checked_mul(each.checked_add(1)?)?;
    (cap > 0 && u64::from(made) * 100 > u64::from(hz) * 102).then_some(made)
}

/// Whether a count asked above what `generator` makes (`most`) is better
/// asked of MVFG: FSR and DittoSR make one picture to each of the title's
/// (3x to 6x run as 2x), MVFG up to five where it is offered (`mvfg_most`).
fn points_to_mvfg(generator: Generator, most: u32, mvfg_most: Option<u32>) -> bool {
    matches!(generator, Generator::Fsr | Generator::Ditto) && mvfg_most.is_some_and(|m| m > most)
}

#[cfg(test)]
mod mvfg_hint_tests {
    use super::*;

    #[test]
    fn frame_generation_past_the_screen_counts_from_the_cap() {
        // 144 capped, one made to each: 288 on a 165 Hz screen.
        assert_eq!(past_screen(144, 1, 165), Some(288));
        // 80 x 2 = 160 fits 165; 84 x 2 = 168 is within 2%; 85 x 2 = 170 is not.
        assert_eq!(past_screen(80, 1, 165), None);
        assert_eq!(past_screen(84, 1, 165), None);
        assert_eq!(past_screen(85, 1, 165), Some(170));
        // Uncapped: not known.
        assert_eq!(past_screen(0, 5, 60), None);
        // 60 x 6 on a 240 Hz screen.
        assert_eq!(past_screen(60, 5, 240), Some(360));
        assert_eq!(past_screen(u32::MAX, 1, 60), None);
    }

    #[test]
    fn fsr_and_dittosr_asked_above_two_point_to_mvfg_only_where_it_makes_more() {
        assert!(points_to_mvfg(Generator::Fsr, FSR_MOST, Some(5)));
        assert!(points_to_mvfg(Generator::Ditto, FSR_MOST, Some(5)));
        // MVFG not offered in this run (or no more than FSR): nothing to point to.
        assert!(!points_to_mvfg(Generator::Fsr, FSR_MOST, None));
        assert!(!points_to_mvfg(Generator::Fsr, FSR_MOST, Some(1)));
        // DLSS's own most depends on the card; it is not pointed elsewhere.
        assert!(!points_to_mvfg(Generator::Dlss, 1, Some(5)));
        assert!(!points_to_mvfg(Generator::Mvfg, 5, Some(5)));
    }
}

/// The version of FSR frame generation that runs: the one AMD's runtime
/// named for the last context made, else the newest it offers, which it
/// makes unless told otherwise.
fn fsr_version() -> String {
    held(&FSR_RUNS).clone().unwrap_or_else(|| {
        FSR_VERSIONS.get().and_then(|v| v.first()).map_or_else(|| "?".to_owned(), |v| format!("{v} (offered)"))
    })
}

/// What was asked for.
fn asked() -> u32 {
    ASKED.load(Relaxed)
}

/// Whether FSR, through AMD's runtime, is the generator chosen and can
/// generate in this run (whether or not frames are asked for yet): AMD's
/// swap chain can then take the layer's place (`crate::fsrfg::wants_proxy`).
pub(crate) fn fsr_chosen() -> bool {
    chosen() == Generator::Fsr && can(Generator::Fsr)
}

/// The generator asked for, and the count asked for within what it offers.
fn wanted() -> (Generator, u32) {
    let generator = chosen();
    match offered_by(generator) {
        Ok(most) if can(generator) => (generator, asked().min(most)),
        _ => (generator, 0),
    }
}

/// The frames generated to each of the title's as of its last present (0:
/// off), and the generator (its index and one; 0: off); changed only by
/// [`switch`], under the lock of [`PRESENTING`], which holds a presenting
/// side exactly while they are not 0.
static GENERATED_EACH: AtomicU32 = AtomicU32::new(0);
static RUNNING: AtomicU32 = AtomicU32::new(0);

/// Which of the title's last 32 frames pictures were generated to: a bit each, the last frame's the lowest.
static LATELY: AtomicU32 = AtomicU32::new(u32::MAX);

/// Whether the last frame not generated to was one the generator failed on or was refused for, not one it had nothing
/// to generate from: what the menu says of it.
static FAILING: AtomicBool = AtomicBool::new(false);

/// Whether a frame counted by `counter` failed ([`FAILED`]).
fn counts_a_failure(counter: &AtomicU64) -> bool {
    FAILED.iter().any(|failed| std::ptr::eq(failed, counter))
}

/// The title's frame presented now was generated to, or not.
fn generated_to(made: bool) {
    // (Only the thread that presents writes it.)
    LATELY.store(LATELY.load(Relaxed) << 1 | u32::from(made), Relaxed);
}

/// Whether a frame is the first one `generator`'s context gets (`made`: it has one already), where the caller has to
/// say so: AMD's generators then write the frame's own picture out again, and it was shown and counted as generated.
/// MVFG says so itself ([`crate::mvfg::Context::generate`]).
fn first_of_context(generator: Generator, made: bool) -> bool {
    !made && matches!(generator, Generator::Fsr | Generator::Ditto)
}

/// Whether frame generation, though it is on, has generated to few of the title's last frames (`lately`, as
/// [`LATELY`]): under a quarter of them. One reset or failure among them is not it.
fn stands_aside(lately: u32) -> bool {
    lately.count_ones() < 8
}

/// The frames generated to each of the title's now (0: off).
pub fn generated_each() -> u32 {
    GENERATED_EACH.load(Relaxed)
}

/// The generator that generates now.
pub fn running() -> Option<Generator> {
    Generator::ALL.into_iter().find(|g| g.index() as u32 + 1 == RUNNING.load(Relaxed))
}

fn held<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

/// The title's camera for the frame it is drawing: its camera matrix (rows
/// right, up, back and position in the world; a point of the camera's
/// space times the matrix is the point in the world) and its projection's
/// near and far distance, vertical field of view in degrees and aspect.
#[derive(Clone, Copy, Debug)]
pub struct Camera {
    pub matrix: [[f32; 4]; 4],
    pub near: f32,
    pub far: f32,
    pub fov_degrees: f32,
    pub aspect: f32,
}

static CAMERA_SOURCE: OnceLock<fn() -> Option<Camera>> = OnceLock::new();

/// Sets what reads the title's camera on the thread that records its
/// upscaler dispatch. Without one no frame is generated.
pub fn set_camera_source(source: fn() -> Option<Camera>) {
    let _ = CAMERA_SOURCE.set(source);
}

/// Asks each generator whether it is there, and keeps the answers for
/// [`offered`]: NGX, once [`crate::dlss::prepare`] made it ready, and AMD's
/// runtime, once [`crate::ffx::prepare`] loaded it. The lines to print:
/// each generator's answer, and what frame generation starts with.
pub fn prepare() -> Vec<String> {
    let mut lines = Vec::new();
    for generator in Generator::ALL {
        let _ = OFFERED[generator.index()].get_or_init(|| match generator {
            Generator::Dlss => available_dlss(),
            Generator::Fsr => available_fsr(),
            Generator::Mvfg => available_mvfg(),
            Generator::Ditto => available_ditto(),
        });
        let found = offered_by(generator);
        let name = generator.name();
        lines.push(match found {
            Ok(most) => format!(
                "frame generation by {name} available: at most {most} generated to each frame of the title ({}x){}",
                most + 1,
                match generator {
                    Generator::Dlss | Generator::Mvfg | Generator::Ditto => String::new(),
                    Generator::Fsr => format!("; versions {}", FSR_VERSIONS.get().map_or(String::new(), |v| v.join(", "))),
                }
            ),
            Err(why) => format!("frame generation by {name} not there: {why}"),
        });
    }
    let ((generator, start), asked) = (wanted(), asked());
    let name = generator.name();
    lines.push(format!(
        "frame generation {}; changed in the layer's menu, made at the first present it is on for",
        match start {
            0 => "off at the start".to_owned(),
            n if n < asked => format!("by {name} at the start, {n} generated to each frame ({}x; asked {}x)", n + 1, asked + 1),
            n => format!("by {name} at the start, {n} generated to each frame ({}x)", n + 1),
        },
    ));
    // (The device is there where any generator is: an upscaler was readied on it. Else [`switch`] sees to it.)
    if start > 0
        && let Some(host) = crate::host::host_if_initialized()
    {
        make_passes_ahead(generator, host);
    }
    lines
}

/// MVFG's passes are made ahead of their first use, on a thread of their own, where `generator`, which is to generate,
/// has a use for them; for nobody else are they compiled.
fn make_passes_ahead(generator: Generator, host: &Host) {
    if uses_passes(generator) {
        crate::mvfg::make_ahead(&host.device);
    }
}

/// Whether `generator` generates with MVFG's passes, or has the interface put back by one of them.
fn uses_passes(generator: Generator) -> bool {
    matches!(generator, Generator::Ditto | Generator::Mvfg)
}

/// Whether nothing is generated to a frame because MVFG's passes are still `being_made`: the title's own is shown as it
/// is meanwhile, nobody waits, and the first frame generated to starts anew. DittoSR needs them only for a frame whose
/// picture without the interface is known (`hudless`); the others never ask.
fn waits_for_passes(generator: Generator, hudless: bool, being_made: impl FnOnce() -> bool) -> bool {
    uses_passes(generator) && (generator == Generator::Mvfg || hudless) && being_made()
}

/// The most frames NGX's feature generates to one of the title's, or why
/// it is not there.
fn available_dlss() -> Result<u32, String> {
    let ngx = crate::dlss::ngx().ok_or("NGX is not ready (DLSS's line says why)")?;
    if CAMERA_SOURCE.get().is_none() {
        return Err(NO_CAMERA_HOOK.to_owned());
    }
    let _held = crate::dlss::lock();
    let mut caps = std::ptr::null_mut();
    // SAFETY: the core's export; it writes the map's pointer.
    let result = unsafe { (ngx.capability)(&mut caps) };
    if !succeeded(result) || caps.is_null() {
        return Err(format!(
            "NGX gave no capability parameters ({})",
            result_text(result)
        ));
    }
    let map = Map { params: caps, layout: ngx.layout };
    let available = map.get_i32(c"FrameGeneration.Available");
    let old_driver = map.get_i32(c"FrameGeneration.NeedsUpdatedDriver");
    let init_result = map.get_i32(c"FrameGeneration.FeatureInitResult");
    let driver = (map.get_u32(c"FrameGeneration.MinDriverVersionMajor"), map.get_u32(c"FrameGeneration.MinDriverVersionMinor"));
    let most = map.get_u32(c"DLSSG.MultiFrameCountMax");
    // SAFETY: a map from the capability call, which the caller destroys.
    unsafe { (ngx.destroy)(caps) };
    if old_driver.is_some_and(|v| v != 0) {
        return Err(format!("frame generation needs a newer driver (at least {:?}.{:?})", driver.0, driver.1));
    }
    if available != Some(1) {
        return Err(format!(
            "frame generation is not available (FrameGeneration.Available {available:?}, FeatureInitResult \
             {}; the model nvngx_dlssg.dll is looked for in {})",
            init_result_text(init_result),
            models_place(crate::dlss::model_folder().is_some())
        ));
    }
    if let Some(note) = count_note(most, crate::dlss::model_folder().is_some(), dlssg_version) {
        tracing::info!("{note}");
    }
    crate::mfg::try_unlock_loaded_providers();
    Ok(most.unwrap_or(1).clamp(1, MOST_GENERATED))
}

/// Where NGX looks for the model `nvngx_dlssg.dll`, as a message says it:
/// `folder_named` is whether `LARP_DLSS_PATH` names a model folder
/// (`crate::dlss::model_folder`); without one NGX has the program's own.
fn models_place(folder_named: bool) -> &'static str {
    let named = folder_named;
    if named {
        "the model folder LARP_DLSS_PATH"
    } else {
        "larp.exe's folder, as LARP_DLSS_PATH names no model folder"
    }
}

/// What is said where NGX reports no maximum of generated frames and 1 is
/// taken: `most` is its `DLSSG.MultiFrameCountMax`, none where it has none.
/// Nothing where it reports one. `folder_named` is as for [`models_place`];
/// `dlssg_version` gives what is said of the model's version
/// ([`dlssg_version`]), and is asked only for a note.
fn count_note(
    most: Option<u32>,
    folder_named: bool,
    dlssg_version: impl FnOnce() -> String,
) -> Option<String> {
    most.is_none().then(|| {
        format!(
            "frame generation by DLSS: NGX reports no maximum number of generated frames \
             (DLSSG.MultiFrameCountMax), so at most 1 is generated to each frame of the title (2x)\n  3x and 4x may \
             need a newer nvngx_dlssg.dll in {}; {}",
            models_place(folder_named),
            dlssg_version()
        )
    })
}

/// The file version of a program file (a DLL), as its version resource
/// holds it: major, minor, build and revision. Read from the resource's
/// `VS_FIXEDFILEINFO`, found by its signature with the structure version
/// 1.0 behind it (`verrsrc.h`); the signature alone is also in the code of
/// a file that reads version resources itself.
fn file_version(file: &[u8]) -> Option<[u16; 4]> {
    // The signature, then the structure's version where the whole is sought.
    let start = [0xFEEF_04BD_u32.to_le_bytes(), 0x0001_0000_u32.to_le_bytes()].concat();
    let at = file.windows(start.len()).position(|w| w == start)?;
    let u32_at = |at: usize| Some(u32::from_le_bytes(file.get(at..at + 4)?.try_into().ok()?));
    let (most, least) = (u32_at(at + 8)?, u32_at(at + 12)?);
    Some([
        (most >> 16) as u16,
        most as u16,
        (least >> 16) as u16,
        least as u16,
    ])
}

/// Formats a 4-part DLL file version (`VS_FIXEDFILEINFO`) as
/// `major.minor.build.revision`.
fn format_version(version: [u16; 4]) -> String {
    format!("{}.{}.{}.{}", version[0], version[1], version[2], version[3])
}

/// A DLL loaded in this process: its full path and its `VS_FIXEDFILEINFO` file
/// version.
#[cfg_attr(test, derive(Clone))]
struct LoadedDll {
    path: String,
    version: [u16; 4],
}

/// Queries the loaded module `name` for its on-disk path and `VS_FIXEDFILEINFO`
/// version, pinning the module handle with `GetModuleHandleExW` while reading
/// its path. Returns `None` if the module is not loaded, its path is truncated,
/// or its version resource cannot be read.
fn loaded_dll_path_and_version(name: &str) -> Option<(std::ffi::OsString, [u16; 4])> {
    use std::os::windows::ffi::OsStringExt;
    use windows_sys::Win32::Foundation::FreeLibrary;
    use windows_sys::Win32::System::LibraryLoader::{GetModuleFileNameW, GetModuleHandleExW};
    let wide: Vec<u16> = name.encode_utf16().chain(Some(0)).collect();
    let mut module = std::ptr::null_mut();
    // SAFETY: null-terminated module name and valid out-pointer; increments refcount on success.
    if unsafe { GetModuleHandleExW(0, wide.as_ptr(), &mut module) } == 0 || module.is_null() {
        return None;
    }
    let mut path = [0u16; 1024];
    // SAFETY: pinned module handle and buffer of the length given.
    let length =
        unsafe { GetModuleFileNameW(module, path.as_mut_ptr(), path.len() as u32) } as usize;
    // SAFETY: releases the reference acquired by GetModuleHandleExW above.
    unsafe { FreeLibrary(module) };
    // The whole buffer: a path cut short.
    let path = path
        .get(..length)
        .filter(|p| !p.is_empty() && p.len() < 1024)?;
    let os_path = std::ffi::OsString::from_wide(path);
    let version = file_version(&std::fs::read(&os_path).ok()?)?;
    Some((os_path, version))
}

/// Queries the loaded module `name` for its display path and version (used only
/// on `0xbad00005` failure diagnostics).
fn loaded_dll_info(name: &str) -> Option<LoadedDll> {
    let (os_path, version) = loaded_dll_path_and_version(name)?;
    Some(LoadedDll {
        path: os_path.to_string_lossy().into_owned(),
        version,
    })
}

/// Whether the loaded `nvngx_dlss.dll` and `nvngx_dlssg.dll` 4-part file
/// versions differ.
fn version_mismatch(sr_ver: [u16; 4], fg_ver: [u16; 4]) -> bool {
    sr_ver != fg_ver
}

/// Warning text when loaded `nvngx_dlss.dll` and `nvngx_dlssg.dll` versions
/// disagree after `0xbad00005` (`InvalidParameter`); `None` when all four
/// version components match.
fn version_mismatch_warning(
    sr: &LoadedDll,
    fg: &LoadedDll,
    model_folder: Option<&str>,
    on_wine: bool,
) -> Option<String> {
    if !version_mismatch(sr.version, fg.version) {
        return None;
    }
    let place = match model_folder {
        Some(folder) => format!("the DLSS model folder ({folder}) or larp.exe's folder"),
        None => "larp.exe's folder (or a folder named by LARP_DLSS_PATH)".to_owned(),
    };
    let wine_note = if on_wine {
        "; under Wine/Proton, the host NVIDIA driver's Wine copy of nvngx_dlssg.dll can shadow or mismatch a bundled nvngx_dlss.dll"
    } else {
        ""
    };
    Some(format!(
        "DLSS frame generation: nvngx_dlss.dll ({sr_ver} at {sr_path}) and nvngx_dlssg.dll \
         ({fg_ver} at {fg_path}) have mismatched versions; mismatched DLSS / DLSS-G DLLs can \
         fail evaluation with 0xbad00005 (InvalidParameter); place a matching pair in {place} \
         (NGX searches larp.exe's folder before the model folder; if 0xbad00005 recurs after \
         restarting, re-check the loaded paths reported here{wine_note})",
        sr_ver = format_version(sr.version),
        sr_path = sr.path,
        fg_ver = format_version(fg.version),
        fg_path = fg.path,
    ))
}

/// State for the one-shot `0xbad00005` DLL version mismatch check.
///
/// Retains already-read metadata for either DLL across retries so a loaded DLL
/// is not re-read from disk on repeated `0xbad00005` failures while the
/// companion DLL is absent, and stops all probing once both DLLs have been
/// compared.
struct VersionMismatchCheck {
    done: bool,
    sr: Option<LoadedDll>,
    fg: Option<LoadedDll>,
}

impl VersionMismatchCheck {
    const fn new() -> Self {
        Self {
            done: false,
            sr: None,
            fg: None,
        }
    }

    fn evaluate<F, M>(
        &mut self,
        mut lookup: F,
        model_folder: M,
        on_wine: bool,
    ) -> Option<([u16; 4], [u16; 4], String)>
    where
        F: FnMut(&str) -> Option<LoadedDll>,
        M: FnOnce() -> Option<String>,
    {
        if self.done {
            return None;
        }
        if self.sr.is_none() {
            self.sr = lookup("nvngx_dlss.dll");
        }
        if self.fg.is_none() {
            self.fg = lookup("nvngx_dlssg.dll");
        }
        let (Some(sr), Some(fg)) = (&self.sr, &self.fg) else {
            return None;
        };
        self.done = true;
        let sr_ver = sr.version;
        let fg_ver = fg.version;
        let folder = model_folder();
        let message = version_mismatch_warning(sr, fg, folder.as_deref(), on_wine);
        self.sr = None;
        self.fg = None;
        message.map(|msg| (sr_ver, fg_ver, msg))
    }
}

/// Checks once (only after an `InvalidParameter` / `0xbad00005` evaluation
/// failure) whether loaded `nvngx_dlss.dll` and `nvngx_dlssg.dll` have
/// mismatched versions, emitting at most one warning per run. Caches
/// already-read per-module metadata across retries if only one DLL is loaded,
/// and does zero work on healthy runs.
fn warn_if_dlss_version_mismatch() {
    static CHECKED: AtomicBool = AtomicBool::new(false);
    static STATE: Mutex<VersionMismatchCheck> = Mutex::new(VersionMismatchCheck::new());
    if CHECKED.load(Acquire) {
        return;
    }
    let mut state = STATE.lock().unwrap_or_else(|e| e.into_inner());
    let warning = state.evaluate(loaded_dll_info, crate::dlss::model_folder, crate::host::on_wine());
    if state.done {
        CHECKED.store(true, Release);
    }
    drop(state);
    if let Some((sr_ver, fg_ver, message)) = warning {
        tracing::warn!(
            sr_version = %format_version(sr_ver),
            fg_version = %format_version(fg_ver),
            "{message}"
        );
    }
}

/// What a message says of the version of DLSS frame generation's model,
/// `nvngx_dlssg.dll`: `loaded` is the version of the file the process has
/// loaded by that name, `in_folder` that of the file in the model folder.
/// NGX may load a model from elsewhere (one it downloaded, under a name of
/// its own), so only a loaded file's version is said to be the one in use.
fn dlssg_version_said(loaded: Option<[u16; 4]>, in_folder: Option<[u16; 4]>) -> String {
    match (loaded, in_folder) {
        (Some(version), _) => {
            format!("the nvngx_dlssg.dll loaded is version {}", format_version(version))
        }
        (None, Some(version)) => format!(
            "the nvngx_dlssg.dll in the model folder is version {}; NGX may have loaded another",
            format_version(version)
        ),
        (None, None) => {
            "no nvngx_dlssg.dll is loaded by that name or in the model folder: its version is not known".to_owned()
        }
    }
}

/// [`dlssg_version_said`] of this process and its model folder; the
/// folder's file is read only where none is loaded.
fn dlssg_version() -> String {
    const FILE: &str = "nvngx_dlssg.dll";
    let in_folder = || {
        let folder = crate::dlss::model_folder()?;
        file_version(&std::fs::read(std::path::Path::new(&folder).join(FILE)).ok()?)
    };
    let loaded = loaded_dll_path_and_version(FILE).map(|(_, version)| version);
    let in_folder = if loaded.is_none() { in_folder() } else { None };
    dlssg_version_said(loaded, in_folder)
}

#[cfg(test)]
mod dlssg_version_tests {
    use super::{
        LoadedDll, NO_UPSCALER, VersionMismatchCheck, count_note, dlssg_version,
        dlssg_version_said, file_version, format_version, models_place, no_upscaler,
        version_mismatch, version_mismatch_warning,
    };

    /// A `VS_FIXEDFILEINFO` up to its file version.
    fn fixed(structure: u32, version: [u16; 4]) -> Vec<u8> {
        let [major, minor, build, revision] = version.map(u32::from);
        [
            0xFEEF_04BD,
            structure,
            (major << 16) | minor,
            (build << 16) | revision,
        ]
        .into_iter()
        .flat_map(u32::to_le_bytes)
        .collect()
    }

    /// #4191: with no `fsr\` folder the menu said only that the layer does
    /// not answer the title's upscaler, not that the runtime is missing.
    #[test]
    fn a_generator_not_prepared_says_why_its_runtime_is_not_there() {
        let said = no_upscaler(Some("no fsr/amd_fidelityfx_loader_dx12.dll"));
        assert!(said.starts_with("its runtime is not there (no fsr/amd_fidelityfx_loader_dx12.dll)"), "{said}");
        assert_eq!(no_upscaler(None), NO_UPSCALER);
    }

    #[test]
    fn a_file_version_is_read_from_the_version_resource() {
        let mut file = vec![0x4D, 0x5A, 0x90, 0x00, 0x03];
        file.extend(fixed(0x0001_0000, [310, 2, 1, 0]));
        file.extend([0u8; 16]);
        assert_eq!(file_version(&file), Some([310, 2, 1, 0]));
    }

    /// The driver's `nvngx_dlssg.dll` 310.2.1 has the signature three times
    /// in its code before its resource, each with other bytes behind it.
    #[test]
    fn the_signature_in_code_before_the_resource_is_passed_over() {
        let mut file = fixed(0x00D8_850F, [442, 0, 18432, 0]);
        file.extend([0xCC; 3]);
        file.extend(fixed(0x0001_0000, [310, 9, 16, 0]));
        assert_eq!(file_version(&file), Some([310, 9, 16, 0]));
    }

    #[test]
    fn a_file_without_a_version_resource_has_no_version() {
        assert_eq!(file_version(b"MZ, and nothing of a version"), None);
        assert_eq!(file_version(&fixed(0x00D8_850F, [442, 0, 18432, 0])), None);
        // The resource cut short of its version.
        assert_eq!(
            file_version(&fixed(0x0001_0000, [310, 2, 1, 0])[..12]),
            None
        );
        assert_eq!(file_version(&[]), None);
    }

    #[test]
    fn the_loaded_file_is_the_one_whose_version_is_said_to_be_in_use() {
        let said = dlssg_version_said(Some([310, 2, 1, 0]), Some([310, 9, 16, 0]));
        assert_eq!(said, "the nvngx_dlssg.dll loaded is version 310.2.1.0");
    }

    #[test]
    fn the_folders_file_is_not_said_to_be_the_one_in_use() {
        let said = dlssg_version_said(None, Some([310, 9, 16, 0]));
        assert_eq!(
            said,
            "the nvngx_dlssg.dll in the model folder is version 310.9.16.0; NGX may have loaded another"
        );
    }

    #[test]
    fn no_file_found_is_said_so() {
        let said = dlssg_version_said(None, None);
        assert_eq!(
            said,
            "no nvngx_dlssg.dll is loaded by that name or in the model folder: its version is not known"
        );
    }

    /// Whatever this process and its environment have, one of the three is said.
    #[test]
    fn something_is_said_of_this_process() {
        let said = dlssg_version();
        assert!(said.contains("nvngx_dlssg.dll"), "{said}");
    }

    #[test]
    fn a_missing_most_count_is_noted_with_the_models_version() {
        let note = count_note(None, true, || {
            "the nvngx_dlssg.dll loaded is version 310.2.1.0".to_owned()
        })
        .expect("a note");
        assert!(
            note.contains("at most 1 is generated to each frame of the title (2x)"),
            "{note}"
        );
        assert!(note.starts_with("frame generation by DLSS: "), "{note}");
        assert!(note.contains("DLSSG.MultiFrameCountMax"), "{note}");
        assert!(
            note.contains("3x and 4x may need a newer nvngx_dlssg.dll"),
            "{note}"
        );
        assert!(
            note.ends_with(
                "in the model folder LARP_DLSS_PATH; the nvngx_dlssg.dll loaded is version 310.2.1.0"
            ),
            "{note}"
        );
    }

    #[test]
    fn without_a_model_folder_the_note_names_the_programs_own() {
        let note =
            count_note(None, false, || "its version is not known".to_owned()).expect("a note");
        assert!(
            note.ends_with(
                "nvngx_dlssg.dll in larp.exe's folder, as LARP_DLSS_PATH names no model folder; its version is not known"
            ),
            "{note}"
        );
        assert!(!note.contains("the model folder LARP_DLSS_PATH"), "{note}");
    }

    #[test]
    fn the_models_place_is_the_folder_named_or_the_programs_own() {
        assert_eq!(models_place(true), "the model folder LARP_DLSS_PATH");
        assert_eq!(
            models_place(false),
            "larp.exe's folder, as LARP_DLSS_PATH names no model folder"
        );
    }

    #[test]
    fn a_most_count_ngx_reports_is_not_noted_and_no_file_is_read() {
        for most in [1, 3] {
            assert_eq!(
                count_note(Some(most), true, || panic!("the version was asked for")),
                None
            );
            assert_eq!(
                count_note(Some(most), false, || panic!("the version was asked for")),
                None
            );
        }
    }

    #[test]
    fn format_version_joins_all_four_parts() {
        assert_eq!(format_version([310, 9, 16, 0]), "310.9.16.0");
        assert_eq!(format_version([310, 2, 1, 0]), "310.2.1.0");
        assert_eq!(format_version([3, 7, 20, 4]), "3.7.20.4");
    }

    #[test]
    fn matching_dlss_versions_are_not_mismatched() {
        assert!(!version_mismatch([310, 9, 16, 0], [310, 9, 16, 0]));
        assert!(!version_mismatch([3, 7, 20, 4], [3, 7, 20, 4]));
    }

    #[test]
    fn differing_dlss_and_dlssg_versions_are_mismatched() {
        assert!(version_mismatch([310, 9, 16, 0], [310, 2, 1, 0]));
        assert!(version_mismatch([310, 9, 16, 0], [310, 9, 15, 0]));
        assert!(version_mismatch([310, 9, 16, 0], [310, 9, 16, 1]));
        assert!(version_mismatch([3, 7, 20, 0], [310, 2, 1, 0]));
    }

    #[test]
    fn version_mismatch_warning_names_both_paths_versions_and_remediation() {
        let sr = LoadedDll {
            path: r"Z:\larp\dlss\nvngx_dlss.dll".to_owned(),
            version: [310, 9, 16, 0],
        };
        let fg_old = LoadedDll {
            path: r"C:\windows\system32\nvngx_dlssg.dll".to_owned(),
            version: [310, 2, 1, 0],
        };
        let fg_same = LoadedDll {
            path: r"Z:\larp\dlss\nvngx_dlssg.dll".to_owned(),
            version: [310, 9, 16, 0],
        };

        assert_eq!(
            version_mismatch_warning(&sr, &fg_same, Some(r"Z:\larp\dlss"), true),
            None
        );

        let warned_wine = version_mismatch_warning(&sr, &fg_old, Some(r"Z:\larp\dlss"), true)
            .expect("mismatch warning on Wine");
        assert!(warned_wine.contains("310.9.16.0"), "{warned_wine}");
        assert!(warned_wine.contains("310.2.1.0"), "{warned_wine}");
        assert!(warned_wine.contains(&sr.path), "{warned_wine}");
        assert!(warned_wine.contains(&fg_old.path), "{warned_wine}");
        assert!(warned_wine.contains("0xbad00005"), "{warned_wine}");
        assert!(warned_wine.contains(r"Z:\larp\dlss"), "{warned_wine}");
        assert!(warned_wine.contains("Wine/Proton"), "{warned_wine}");

        let warned_win = version_mismatch_warning(&sr, &fg_old, None, false)
            .expect("mismatch warning on native Windows");
        assert!(warned_win.contains("larp.exe's folder"), "{warned_win}");
        assert!(warned_win.contains("LARP_DLSS_PATH"), "{warned_win}");
        assert!(!warned_win.contains("Wine/Proton"), "{warned_win}");
    }

    #[test]
    fn mismatch_check_caches_present_dll_across_retries_until_companion_loads() {
        use std::cell::Cell;

        let sr = LoadedDll {
            path: r"Z:\larp\dlss\nvngx_dlss.dll".to_owned(),
            version: [310, 9, 16, 0],
        };
        let fg = LoadedDll {
            path: r"C:\windows\system32\nvngx_dlssg.dll".to_owned(),
            version: [310, 2, 1, 0],
        };

        let mut check = VersionMismatchCheck::new();
        let sr_lookups = Cell::new(0usize);
        let fg_lookups = Cell::new(0usize);
        let fg_loaded = Cell::new(false);

        let lookup = |name: &str| match name {
            "nvngx_dlss.dll" => {
                sr_lookups.set(sr_lookups.get() + 1);
                Some(sr.clone())
            }
            "nvngx_dlssg.dll" => {
                fg_lookups.set(fg_lookups.get() + 1);
                fg_loaded.get().then(|| fg.clone())
            }
            other => panic!("unexpected module query: {other}"),
        };

        // First two retries: only nvngx_dlss.dll is loaded. It must be read once and cached.
        assert!(check.evaluate(lookup, || panic!("folder queried early"), true).is_none());
        assert!(check.evaluate(lookup, || panic!("folder queried early"), true).is_none());
        assert!(!check.done);
        assert_eq!(sr_lookups.get(), 1);
        assert_eq!(fg_lookups.get(), 2);

        // Third retry: companion DLL loads; cached SR metadata is reused and warning fires once.
        fg_loaded.set(true);
        let (sr_ver, fg_ver, msg) = check
            .evaluate(lookup, || Some(r"Z:\larp\dlss".to_owned()), true)
            .expect("mismatch warning once both DLLs are loaded");
        assert_eq!(sr_ver, [310, 9, 16, 0]);
        assert_eq!(fg_ver, [310, 2, 1, 0]);
        assert!(msg.contains("310.9.16.0") && msg.contains("310.2.1.0"), "{msg}");
        assert!(check.done);
        assert_eq!(sr_lookups.get(), 1);
        assert_eq!(fg_lookups.get(), 3);

        // Subsequent retries after completion must perform zero lookups.
        assert!(check.evaluate(lookup, || panic!("folder queried after done"), true).is_none());
        assert_eq!(sr_lookups.get(), 1);
        assert_eq!(fg_lookups.get(), 3);
    }

    #[test]
    fn mismatch_check_does_not_reread_fg_dll_when_sr_is_never_loaded() {
        let fg = LoadedDll {
            path: r"C:\windows\system32\nvngx_dlssg.dll".to_owned(),
            version: [310, 2, 1, 0],
        };

        let mut check = VersionMismatchCheck::new();
        let mut sr_lookups = 0usize;
        let mut fg_lookups = 0usize;

        for _ in 0..8 {
            let res = check.evaluate(
                |name| match name {
                    "nvngx_dlss.dll" => {
                        sr_lookups += 1;
                        None
                    }
                    "nvngx_dlssg.dll" => {
                        fg_lookups += 1;
                        Some(fg.clone())
                    }
                    other => panic!("unexpected module query: {other}"),
                },
                || panic!("folder queried while SR absent"),
                false,
            );
            assert!(res.is_none());
        }

        // Only nvngx_dlss.dll (not loaded) is probed on retries; loaded nvngx_dlssg.dll is read once.
        assert_eq!(sr_lookups, 8);
        assert_eq!(fg_lookups, 1);
        assert!(!check.done);
    }
}

/// The most frames FSR generates to one of the title's, or why it is not
/// there: AMD's runtime, and a version of its frame generation for the card.
/// The layer's own generator needs only the frame's inputs, which come with the title's upscaler dispatch.
fn available_mvfg() -> Result<u32, String> {
    if CAMERA_SOURCE.get().is_none() {
        return Err(NO_CAMERA_HOOK.to_owned());
    }
    Ok(crate::mvfg::MOST)
}

fn available_fsr() -> Result<u32, String> {
    let amd = crate::ffx::Library::Amd;
    crate::ffx::prepare(amd).map_err(|why| format!("AMD's FidelityFX runtime is not there: {why}"))?;
    if CAMERA_SOURCE.get().is_none() {
        return Err(NO_CAMERA_HOOK.to_owned());
    }
    let versions: Vec<String> =
        crate::ffx::versions(amd, crate::ffx::CREATE_FRAMEGENERATION).into_iter().map(|(_, name)| name).collect();
    if versions.is_empty() {
        return Err("AMD's FidelityFX runtime offers no frame generation on this card".to_owned());
    }
    let _ = FSR_VERSIONS.set(versions);
    Ok(FSR_MOST)
}

/// The most frames DittoSR generates to one of the title's, or why it is
/// not there: its runtime. It lists no frame generation versions; whether
/// it makes a context (its ini's `frame_gen=1`) is found when one is made.
fn available_ditto() -> Result<u32, String> {
    crate::ffx::prepare(crate::ffx::Library::Ditto).map_err(|why| format!("DittoSR is not there: {why}"))?;
    if CAMERA_SOURCE.get().is_none() {
        return Err(NO_CAMERA_HOOK.to_owned());
    }
    Ok(FSR_MOST)
}

/// What the layer's answer to the title's upscaler dispatch (DLSS's or
/// FSR's) knows of the frame.
pub(crate) struct Dispatched {
    /// The title's depth and motion vector textures.
    pub depth: This,
    pub vectors: This,
    pub render: [u32; 2],
    pub upscale: [u32; 2],
    pub vectors_scale: [f32; 2],
    /// As passed to the upscaler, in render pixels.
    pub jitter: [f32; 2],
    pub reset: bool,
    /// The two plane distances of the description (the title swaps them
    /// when its depth is inverted) and its vertical field of view, radians.
    pub planes: [f32; 2],
    pub fov: f32,
    pub depth_inverted: bool,
    pub vectors_jittered: bool,
    pub vectors_at_output: bool,
}

/// Our copies of a frame's depth and motion vectors. Whoever names them in
/// a list holds a share until the list has run.
struct InputCopies {
    depth: ID3D12Resource,
    vectors: ID3D12Resource,
    /// Width, height and format of the title's two textures.
    made_for: [(u64, u32, i32); 2],
}

/// A frame's inputs, from its dispatch to its present.
struct Inputs {
    copies: Arc<InputCopies>,
    render: [u32; 2],
    /// The part of the motion vector texture the frame uses.
    vectors_size: [u32; 2],
    vectors_scale: [f32; 2],
    jitter: [f32; 2],
    reset: bool,
    planes: [f32; 2],
    fov: f32,
    depth_inverted: bool,
    vectors_jittered: bool,
    vectors_at_output: bool,
    camera: Option<Camera>,
}

/// Two sets with [`fg_async`], taken in turn by the dispatches: the
/// generation of a frame reads its set on the compute queue while the next
/// frame's dispatch, on the title's lists, copies into the other. The set
/// is written again by the dispatch after that, whose list the title
/// submits after the next present, which waits for the generation
/// ([`Presenting::catch_up`]). One otherwise.
static COPIES: Mutex<[Option<Arc<InputCopies>>; 2]> = Mutex::new([None, None]);

/// With [`fg_async`]: the set of [`COPIES`] (its address; 0: none) the
/// generation of the frame presented last reads on the compute queue, from
/// that present until the next one, which waits for it: no dispatch
/// recorded meanwhile copies into it (a second dispatch of the title's
/// between two presents would take it in its turn).
static COPIES_READ: AtomicUsize = AtomicUsize::new(0);

/// Inputs by the title list their dispatch was recorded into, until that
/// list is submitted; and whether there are any.
static PENDING: Mutex<Vec<(usize, Inputs)>> = Mutex::new(Vec::new());
static PENDING_ANY: AtomicBool = AtomicBool::new(false);

/// The inputs of the dispatch last submitted, until a present takes them.
static SUBMITTED: Mutex<Option<Inputs>> = Mutex::new(None);

// Since the last report.
/// By generator ([`Generator::index`]).
static GENERATED: [AtomicU64; 4] = [const { AtomicU64::new(0) }; 4];
/// Frames AMD's swap chain generated and showed itself since the start (our
/// presents count only the title's there): a benchmark's shown frames.
static PROXY_GENERATED: AtomicU64 = AtomicU64::new(0);

/// [`PROXY_GENERATED`].
pub(crate) fn proxy_generated() -> u64 {
    PROXY_GENERATED.load(Relaxed)
}
static PRESENTED: AtomicU64 = AtomicU64::new(0);
static TITLE_FRAMES: AtomicU64 = AtomicU64::new(0);
/// By generator.
static FAILED: [AtomicU64; 4] = [const { AtomicU64::new(0) }; 4];
static NO_INPUTS: AtomicU64 = AtomicU64::new(0);
static NO_CAMERA: AtomicU64 = AtomicU64::new(0);
static STEPPED_ASIDE: AtomicU64 = AtomicU64::new(0);
/// Frames shown as they are while MVFG's passes were being made ([`waits_for_passes`]).
static PASSES_AWAITED: AtomicU64 = AtomicU64::new(0);
static RESETS: AtomicU64 = AtomicU64::new(0);
/// Of those, camera jumps the title did not mark ([`camera_cut`]).
static CUTS: AtomicU64 = AtomicU64::new(0);
static LATE: AtomicU64 = AtomicU64::new(0);
static DROPPED: AtomicU64 = AtomicU64::new(0);
static COPIED: AtomicU64 = AtomicU64::new(0);
static UNSUBMITTED: AtomicU64 = AtomicU64::new(0);
/// Since the start; by generator.
static FEATURES: [AtomicU64; 4] = [const { AtomicU64::new(0) }; 4];
static COPIES_MADE: AtomicU64 = AtomicU64::new(0);

fn describe(texture: &ID3D12Resource) -> (D3D12_RESOURCE_DESC, (u64, u32, i32)) {
    // SAFETY: a live resource.
    let desc = unsafe { texture.GetDesc() };
    (desc, (desc.Width, desc.Height, desc.Format.0))
}

/// A texture of ours like `desc`, in `state`.
pub(crate) fn texture(desc: &D3D12_RESOURCE_DESC, state: D3D12_RESOURCE_STATES) -> Option<ID3D12Resource> {
    let host = crate::host::host()?;
    let heap = D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_DEFAULT, ..Default::default() };
    let mut made: Option<ID3D12Resource> = None;
    // SAFETY: plain creation of a texture.
    match unsafe { host.device.CreateCommittedResource(&heap, D3D12_HEAP_FLAG_NONE, desc, state, None, &mut made) } {
        Ok(()) => made.inspect(|t| {
            crate::hostmem::committed(crate::hostmem::Pool::FrameGen, &heap, t);
            crate::residency::set_resource(&host.device, t, crate::residency::Priority::Critical);
        }),
        Err(e) => {
            static SAID: AtomicBool = AtomicBool::new(false);
            if !SAID.swap(true, Relaxed) {
                tracing::warn!(
                    error = %e,
                    width = desc.Width,
                    height = desc.Height,
                    format = desc.Format.0,
                    "frame generation: a texture of ours could not be made (said once)"
                );
            }
            None
        }
    }
}

/// Our copies for a depth and a motion vector texture of the title: the
/// ones there are if they fit, else new ones.
fn input_copies(depth: &ID3D12Resource, vectors: &ID3D12Resource) -> Option<Arc<InputCopies>> {
    let (depth_desc, depth_key) = describe(depth);
    let (vectors_desc, vectors_key) = describe(vectors);
    let mut sets = held(&COPIES);
    let mut index = if fg_async() { (COPIED.load(Relaxed) & 1) as usize } else { 0 };
    let read = COPIES_READ.load(Relaxed);
    if read != 0 && sets[index].as_ref().is_some_and(|c| Arc::as_ptr(c) as usize == read) {
        index ^= 1;
        static SAID: AtomicBool = AtomicBool::new(false);
        if !SAID.swap(true, Relaxed) {
            tracing::info!(
                "frame generation: the title dispatched its upscaler again before its next present; the copies of \
                 the frame's depth and motion vectors go to the set the generation under way does not read (said once)"
            );
        }
    }
    let slot = &mut sets[index];
    if let Some(copies) = slot.as_ref().filter(|c| c.made_for == [depth_key, vectors_key]) {
        return Some(copies.clone());
    }
    // As the title's, less what only its own use needs: a copy is written
    // by copies and read by the feature.
    let like = |mut desc: D3D12_RESOURCE_DESC| {
        desc.Alignment = 0;
        desc.Flags &= D3D12_RESOURCE_FLAG_ALLOW_DEPTH_STENCIL;
        desc
    };
    let made = Arc::new(InputCopies {
        depth: texture(&like(depth_desc), INPUT_REST)?,
        vectors: texture(&like(vectors_desc), INPUT_REST)?,
        made_for: [depth_key, vectors_key],
    });
    COPIES_MADE.fetch_add(1, Relaxed);
    tracing::debug!(
        depth = format_args!("{}x{} format {}", depth_key.0, depth_key.1, depth_key.2),
        motion_vectors = format_args!("{}x{} format {}", vectors_key.0, vectors_key.1, vectors_key.2),
        "frame generation: copies of the frame's depth and motion vectors made"
    );
    *slot = Some(made.clone());
    Some(made)
}

/// What the card's time in [`dispatched`]'s copies goes under
/// (`crate::cardzones`).
pub(crate) const CARD_INPUTS: &str = "layer: frame generation's copies of depth and motion vectors";

/// The title's upscaler dispatch was answered on `list`, the host side of
/// `title_list`: the frame's depth and motion vectors are copied where the
/// dispatch stands, and its camera is read.
pub(crate) fn dispatched(list: &HostList, title_list: This, d: &Dispatched) {
    // Streamline's frame generation (`crate::slfg`) tags the same copies.
    if generated_each() == 0 && !(crate::slfg::live() && asked() != 0) {
        return;
    }
    let _zone = larp_tracy::zone!("frame generation: copy the frame's inputs");
    let (Some(depth), Some(vectors)) = (crate::resource::host_resource(d.depth), crate::resource::host_resource(d.vectors)) else {
        return;
    };
    let Some(copies) = input_copies(depth, vectors) else { return };
    const COPY_SOURCE: u32 = 0x800;
    crate::list::uses(list, d.depth, COPY_SOURCE);
    crate::list::uses(list, d.vectors, COPY_SOURCE);
    crate::cardzones::own(list, CARD_INPUTS);
    // SAFETY: an open host list; the title's two textures in the layouts
    // it hands them to its upscaler in, which shaders read and so a copy
    // may (`crate::barriers`); our two, which every list leaves in their
    // state of rest.
    unsafe {
        list.list.ResourceBarrier(&[
            transition(&copies.depth, INPUT_REST, D3D12_RESOURCE_STATE_COPY_DEST),
            transition(&copies.vectors, INPUT_REST, D3D12_RESOURCE_STATE_COPY_DEST),
        ]);
        list.list.CopyResource(&copies.depth, depth);
        list.list.CopyResource(&copies.vectors, vectors);
        list.list.ResourceBarrier(&[
            transition(&copies.depth, D3D12_RESOURCE_STATE_COPY_DEST, INPUT_REST),
            transition(&copies.vectors, D3D12_RESOURCE_STATE_COPY_DEST, INPUT_REST),
        ]);
    }
    list.hold(Box::new(copies.clone()));
    COPIED.fetch_add(1, Relaxed);
    let inputs = Inputs {
        copies,
        render: d.render,
        vectors_size: if d.vectors_at_output { d.upscale } else { d.render },
        vectors_scale: d.vectors_scale,
        jitter: d.jitter,
        reset: d.reset,
        planes: d.planes,
        fov: d.fov,
        depth_inverted: d.depth_inverted,
        vectors_jittered: d.vectors_jittered,
        vectors_at_output: d.vectors_at_output,
        camera: CAMERA_SOURCE.get().and_then(|read| read()),
    };
    let key = title_list as usize;
    let mut pending = held(&PENDING);
    // A list may record another upscaler dispatch before it is submitted.
    pending.retain(|(k, _)| *k != key);
    if pending.len() >= 8 {
        pending.remove(0);
        UNSUBMITTED.fetch_add(1, Relaxed);
    }
    pending.push((key, inputs));
    PENDING_ANY.store(true, Relaxed);
}

fn take_pending<T>(pending: &mut Vec<(usize, T)>, list: usize) -> Option<T> {
    let index = pending.iter().position(|(key, _)| *key == list)?;
    Some(pending.remove(index).1)
}

/// The title discards this recording on list reset or destruction. Inputs
/// already moved to SUBMITTED still belong to the upcoming present.
pub(crate) fn discard_recording(list: This) {
    if !PENDING_ANY.load(Relaxed) {
        return;
    }
    let mut pending = held(&PENDING);
    let _ = take_pending(&mut pending, list as usize);
    PENDING_ANY.store(!pending.is_empty(), Relaxed);
}

/// The title submits `lists`, in this order, on the thread that presents:
/// on the card's queue now, or held by their queue until its waits are met
/// or that queue presents.
pub(crate) fn submitted(lists: &[This]) {
    if !PENDING_ANY.load(Relaxed) {
        return;
    }
    let mut pending = held(&PENDING);
    for &list in lists {
        if let Some(mut inputs) = take_pending(&mut pending, list as usize) {
            let mut submitted = held(&SUBMITTED);
            // A dispatch no present took: its reset still counts.
            inputs.reset |= submitted.as_ref().is_some_and(|earlier| earlier.reset);
            *submitted = Some(inputs);
        }
    }
    PENDING_ANY.store(!pending.is_empty(), Relaxed);
}

#[cfg(test)]
#[test]
fn a_discarded_recording_has_no_inputs_when_its_list_is_reused() {
    let mut pending = vec![(1, "discarded recording"), (2, "another list")];
    assert_eq!(take_pending(&mut pending, 1), Some("discarded recording"));
    assert_eq!(take_pending(&mut pending, 1), None);
    assert_eq!(take_pending(&mut pending, 2), Some("another list"));
}

type M4 = [[f64; 4]; 4];

fn mul(a: &M4, b: &M4) -> M4 {
    let mut out = [[0.0; 4]; 4];
    for (i, row) in out.iter_mut().enumerate() {
        for (j, v) in row.iter_mut().enumerate() {
            *v = (0..4).map(|k| a[i][k] * b[k][j]).sum();
        }
    }
    out
}

fn single(m: &M4) -> [[f32; 4]; 4] {
    m.map(|row| row.map(|v| v as f32))
}

/// A camera as the feature wants it. Vectors are rows and a matrix stands
/// to their right, as in the title: translation in the fourth row.
#[derive(Clone, Copy)]
struct View {
    /// Camera space to the world, and back.
    to_world: M4,
    from_world: M4,
    /// Camera space to clip space without jitter, and back.
    to_clip: M4,
    from_clip: M4,
    near: f32,
    far: f32,
    /// Radians.
    fov: f32,
    aspect: f32,
}

impl View {
    /// From the title's camera, if it is one: finite, its axes of length
    /// one and at right angles, and its projection the one the dispatch
    /// names.
    fn of(camera: &Camera, inputs: &Inputs) -> Option<View> {
        View::of_dispatch(camera, inputs.planes, inputs.fov, inputs.depth_inverted)
    }

    /// [`View::of`], from what it reads of the dispatch: its two planes, its
    /// field of view in radians and whether its depth is inverted.
    fn of_dispatch(camera: &Camera, planes: [f32; 2], dispatch_fov: f32, depth_inverted: bool) -> Option<View> {
        let m = camera.matrix;
        let axis = |i: usize| [f64::from(m[i][0]), f64::from(m[i][1]), f64::from(m[i][2])];
        let (right, up, back, at) = (axis(0), axis(1), axis(2), axis(3));
        let dot = |a: [f64; 3], b: [f64; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
        let all = [right, up, back, at];
        if !all.iter().flatten().all(|v| v.is_finite()) {
            return None;
        }
        let unit = |a: [f64; 3]| (dot(a, a) - 1.0).abs() < 0.02;
        let square = |a: [f64; 3], b: [f64; 3]| dot(a, b).abs() < 0.02;
        if !(unit(right) && unit(up) && unit(back) && square(right, up) && square(up, back) && square(back, right)) {
            return None;
        }
        // Whichever way round the record has them (the title swaps the
        // dispatch's two when its depth is inverted).
        let (near, far) = (f64::from(camera.near.min(camera.far)), f64::from(camera.near.max(camera.far)));
        let fov = f64::from(camera.fov_degrees).to_radians();
        let aspect = f64::from(camera.aspect);
        if !(near > 0.0 && far > near && far.is_finite() && fov > 0.01 && fov < 3.1 && aspect > 0.1 && aspect < 10.0) {
            return None;
        }
        // The dispatch's planes and field of view come from this record.
        let (least, most) = (f64::from(planes[0].min(planes[1])), f64::from(planes[0].max(planes[1])));
        let close = |a: f64, b: f64| (a - b).abs() <= 1e-3 * a.abs().max(b.abs());
        if !(close(near, least) && close(far, most) && close(fov, f64::from(dispatch_fov))) {
            return None;
        }
        let to_world = [
            [right[0], right[1], right[2], 0.0],
            [up[0], up[1], up[2], 0.0],
            [back[0], back[1], back[2], 0.0],
            [at[0], at[1], at[2], 1.0],
        ];
        // The inverse of a rotation and a translation.
        let from_world = [
            [right[0], up[0], back[0], 0.0],
            [right[1], up[1], back[1], 0.0],
            [right[2], up[2], back[2], 0.0],
            [-dot(at, right), -dot(at, up), -dot(at, back), 1.0],
        ];
        // The camera looks down its negative third axis; depth runs from 0
        // at the near plane to 1 at the far one, or the other way round.
        let (sx, sy) = (1.0 / ((fov / 2.0).tan() * aspect), 1.0 / (fov / 2.0).tan());
        let (a, b) = if depth_inverted {
            (near / (far - near), near * far / (far - near))
        } else {
            (far / (near - far), near * far / (near - far))
        };
        let to_clip = [[sx, 0.0, 0.0, 0.0], [0.0, sy, 0.0, 0.0], [0.0, 0.0, a, -1.0], [0.0, 0.0, b, 0.0]];
        let from_clip = [[1.0 / sx, 0.0, 0.0, 0.0], [0.0, 1.0 / sy, 0.0, 0.0], [0.0, 0.0, 0.0, 1.0 / b], [0.0, 0.0, -1.0, a / b]];
        Some(View { to_world, from_world, to_clip, from_clip, near: near as f32, far: far as f32, fov: fov as f32, aspect: aspect as f32 })
    }

    /// This camera's clip space to `other`'s.
    fn clip_to_clip_of(&self, other: &View) -> M4 {
        mul(&mul(&mul(&self.from_clip, &self.to_world), &other.from_world), &other.to_clip)
    }

    /// The camera's move from `before` to this one, as MVFG takes it.
    fn since(&self, before: &View) -> crate::mvfg::Between {
        // A point at `z` along the view is `(x z, y z, z a + b, z)` in clip space, `a` and `b` the projection's.
        let map = |from: &View, to: &View| {
            let m = from.clip_to_clip_of(to);
            let (a, b) = (-from.to_clip[2][2], from.to_clip[3][2]);
            [0, 1, 3].map(|j| [m[0][j], m[1][j], m[3][j] + a * m[2][j], b * m[2][j]].map(|v| v as f32))
        };
        crate::mvfg::Between { to_before: map(self, before), from_before: map(before, self) }
    }

    /// The camera in the world: its right, up and forward axes and its
    /// position.
    fn axes(&self) -> [[f32; 3]; 4] {
        let row = |i: usize, sign: f64| [0, 1, 2].map(|j| (self.to_world[i][j] * sign) as f32);
        [row(0, 1.0), row(1, 1.0), row(2, -1.0), row(3, 1.0)]
    }
}

/// Whether the title's camera at this upscaler dispatch, which asks for a history reset or not
/// (`reset`), is another than the frame before had: for what the layer expects from the frames
/// before (`crate::mesh_counts`). Once a dispatch, on the thread that records it. Where the camera
/// is not known the title's own word stands alone.
pub(crate) fn camera_jumped(reset: bool) -> bool {
    static LAST: Mutex<Option<Seen>> = Mutex::new(None);
    let camera = CAMERA_SOURCE.get().and_then(|read| read());
    let now = camera.map(|c| (c.matrix.map(|[x, y, z, _]| [x, y, z]), c.fov_degrees.to_radians()));
    let mut last = held(&LAST);
    let jumped = reset || jumped(*last, now);
    *last = now.map(|(axes, fov)| {
        let moved = last.filter(|_| !jumped).map(|(before, ..)| [0, 1, 2].map(|j| axes[3][j] - before[3][j]));
        (axes, fov, moved.unwrap_or([0.0; 3]))
    });
    jumped
}

/// The axes and field of view of a camera ([`camera_cut`]), and the move to it.
type Seen = ([[f32; 3]; 4], f32, [f32; 3]);

/// Whether the camera `now` is a cut from the `last`; not where one of them is not known.
fn jumped(last: Option<Seen>, now: Option<([[f32; 3]; 4], f32)>) -> bool {
    last.zip(now).is_some_and(|((before, before_fov, moving), (axes, fov))| {
        camera_cut(axes, fov, before, before_fov, moving)
    })
}

/// Whether a camera of `axes` (right, up, forward, position) and field of
/// view `fov` (radians) is a cut from the last frame's, `earlier` and
/// `earlier_fov`, which had moved by `moving` since the frame before it: an
/// axis turned by more than about a third of the field of view (0.15 to
/// 0.45 rad), the position more than 5 units from where that move would
/// have taken it, or the view zoomed by more than 15%. A fast car or plane
/// keeps its move from frame to frame, so it is no cut; a jump is.
/// Nothing of the frame before is generated from across a cut.
/// Adapted from vodka-rdna 82f9bf41 (VGLALALA), itself from
/// larp-nomesh-patch (`View::discontinuity_from`), GPL-3.0 as this
/// repository; the move it expects is ours.
fn camera_cut(axes: [[f32; 3]; 4], fov: f32, earlier: [[f32; 3]; 4], earlier_fov: f32, moving: [f32; 3]) -> bool {
    let all = axes.iter().chain(&earlier).flatten().chain(&moving).chain([&fov, &earlier_fov]);
    if !all.into_iter().all(|v| v.is_finite()) || fov <= 0.0 || earlier_fov <= 0.0 {
        return false;
    }
    let angle = (fov.min(earlier_fov) * 0.35).clamp(0.15, 0.45);
    let min_dot = angle.cos();
    let turned = (0..3).any(|i| (0..3).map(|j| axes[i][j] * earlier[i][j]).sum::<f32>() < min_dot);
    let moved = (0..3).map(|j| (axes[3][j] - earlier[3][j] - moving[j]).powi(2)).sum::<f32>() > 25.0;
    let zoomed = (fov / earlier_fov - 1.0).abs() > 0.15;
    turned || moved || zoomed
}

/// A list of ours and its allocator, our fence's value behind its last
/// run, and that run's marks for the card's time.
struct OwnList {
    allocator: ID3D12CommandAllocator,
    list: ID3D12GraphicsCommandList,
    sent: u64,
    zones: crate::cardzones::OwnerLanded,
    /// The picture its last run put into the window ([`Presenting::show`]);
    /// none for its other work.
    shown: Option<Shown>,
}

/// What the card's time goes under (`crate::cardzones`) in the list that
/// generates, before the generation; and in a list that shows a picture.
const CARD_KEPT: &str = "layer: frame generation's copies of the title's picture";
const CARD_SHOWN: &str = "layer: frame generation's pictures into the window";

/// Of lists whose last runs our fence was signalled `sent` behind (0: never
/// run), the places of those that have run by the fence's value `finished`,
/// in the order they ran.
fn ran_in_order(sent: impl Iterator<Item = u64>, finished: u64) -> Vec<usize> {
    let mut ran: Vec<(u64, usize)> = sent
        .enumerate()
        .filter(|&(_, sent)| sent != 0 && sent <= finished)
        .map(|(place, sent)| (sent, place))
        .collect();
    ran.sort_unstable();
    ran.into_iter().map(|(_, place)| place).collect()
}

/// Whether `auto` puts FSR's generation on a compute queue of its own where
/// it would fit (AMD cards under Windows). Off until it has been seen
/// working on players' cards: until then it runs there only where asked for.
const ASYNC_BY_DEFAULT: bool = false;

/// Whether FSR's frame generation runs on a compute queue of its own
/// (`LARP_FG_ASYNC`, the start option of that name): asked for (`1`); with
/// `auto` (unset), only where [`ASYNC_BY_DEFAULT`] says so, and then on AMD
/// cards under Windows (not Wine); never with `0`. Where the
/// layer generates (not under AMD's swap chain), AMD's preparation and
/// generation go into a compute list on a queue of frame generation's own,
/// beside the graphics queue's lists of the title's next frame, instead of
/// ahead of them ([`Presenting::run_compute`]); under AMD's swap chain, the
/// swap chain's own asynchronous workloads
/// (`crate::fsrfg::ASYNC_WORKLOADS`). Measured where it was made (sanzaru-js's
/// BedLarp, an RX 9070 XT, 4K, FG 2x): 5 to 8 percent more frames, the
/// graphics queue's time a frame driving 25.8 ms to 23.8.
fn wants_async(switch: crate::fsrfg::Switch, amd_card: bool, on_wine: bool) -> bool {
    switch.or(ASYNC_BY_DEFAULT && amd_card && !on_wine)
}

/// [`wants_async`] for this run, once the host is there (said once when on).
pub(crate) fn fg_async() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    if let Some(on) = ON.get() {
        return *on;
    }
    let Some(host) = crate::host::host() else { return false };
    *ON.get_or_init(|| {
        let switch = crate::fsrfg::Switch::parse(std::env::var("LARP_FG_ASYNC").ok().as_deref());
        let on = wants_async(switch, host.is_amd(), crate::host::on_wine());
        if on {
            tracing::info!(
                lists = ASYNC_LISTS,
                delay_us = ASYNC_DELAY.as_micros() as u64,
                "frame generation: FSR's generation runs on a compute queue of its own, beside the title's next frame \
                 (LARP_FG_ASYNC); its pictures are sent once it has run, or behind this many lists of the title's \
                 next frame, or this long after the title's present at most (sooner at a higher frame rate)"
            );
        }
        on
    })
}

/// With [`fg_async`]: when the title's own picture is shown, its generated
/// one sent at `sent` for its present at `present`, `step` between the two:
/// a step after the generated one, but ahead of the title's next present
/// (two steps after its last), by 3 ms or a step if shorter.
fn async_kept_at(sent: Instant, present: Instant, step: Duration) -> Instant {
    (sent + step).min(present + step * 2 - Duration::from_millis(3).min(step))
}

#[cfg(test)]
#[test]
fn the_title_picture_follows_an_async_generation_by_a_step_but_ahead_of_its_next_present() {
    let t = Instant::now();
    let ms = |n: u64| Duration::from_millis(n);
    // 60 frames a second, FG 2x: a step of 8 ms. Sent 3 ms after the present: 8 ms later.
    assert_eq!(async_kept_at(t + ms(3), t, ms(8)), t + ms(11));
    // Sent at the latest (5 ms at this step): a step later, 3 ms before the next present.
    assert_eq!(async_latest(ms(8)), ms(5));
    assert_eq!(async_kept_at(t + async_latest(ms(8)), t, ms(8)), t + ms(13));
    // Sent later than that (lists): no later than 3 ms before the next present at 16 ms.
    assert_eq!(async_kept_at(t + ms(14), t, ms(8)), t + ms(13));
    // A step shorter than 3 ms: a step before the next present.
    assert_eq!(async_kept_at(t + ms(2), t, ms(2)), t + ms(2));
}

#[cfg(test)]
#[test]
fn own_compute_queue_only_where_asked_for() {
    use crate::fsrfg::Switch::{Auto, Off, On};
    // auto: off, even on AMD cards under Windows, until it is made the default
    // there; never by default on NVIDIA's or under Wine.
    assert_eq!(wants_async(Auto, true, false), ASYNC_BY_DEFAULT);
    assert!(!wants_async(Auto, false, false));
    assert!(!wants_async(Auto, true, true));
    // Asked for: on any card; turned off: on none.
    assert!(wants_async(On, false, false) && wants_async(On, true, true));
    assert!(!wants_async(Off, true, false));
}

/// Whether `generator` is given the title's picture without its interface
/// ([`crate::hudless`]), the interface then put back over its pictures,
/// unmoved ([`crate::mvfg::interface`]): DittoSR, whose generation ignores
/// the picture without the interface its configuration names and moves all
/// it is given, and MVFG, whose rules only guess at the interface and moved
/// a minimap or wanted stars over a moving scene with it (in every
/// generated picture: five of six at 6x). Only once that pass can run
/// (`interface_ready`) and the picture without the interface is the shown
/// one's size and format (`same`). FSR and DLSS take it as an input of
/// their own, and never ask: the pass's first asking builds MVFG's shaders.
fn generates_from_bare(generator: Generator, interface_ready: impl FnOnce() -> bool, same: impl FnOnce() -> bool) -> bool {
    uses_passes(generator) && interface_ready() && same()
}

/// `a` and `b` are pictures of the same size and format.
fn same_picture(a: &ID3D12Resource, b: &ID3D12Resource) -> bool {
    // SAFETY: live resources.
    let (a, b) = unsafe { (a.GetDesc(), b.GetDesc()) };
    (a.Width, a.Height, a.Format) == (b.Width, b.Height, b.Format)
}

#[cfg(test)]
mod passes_tests;

#[cfg(test)]
#[test]
fn mvfgs_passes_are_compiled_for_no_one_who_has_no_use_for_them() {
    assert!(uses_passes(Generator::Mvfg) && uses_passes(Generator::Ditto));
    assert!(!uses_passes(Generator::Fsr) && !uses_passes(Generator::Dlss));
}

#[cfg(test)]
#[test]
fn a_frame_is_shown_as_it_is_only_while_passes_it_needs_are_made() {
    use Generator::{Ditto, Dlss, Fsr, Mvfg};
    let asks = |generator, hudless| waits_for_passes(generator, hudless, || true);
    assert!(asks(Mvfg, false) && asks(Mvfg, true) && asks(Ditto, true));
    // DittoSR generates to a frame whose interface is a plane of its own without them.
    assert!(!asks(Ditto, false));
    for generator in [Mvfg, Ditto] {
        assert!(!waits_for_passes(generator, true, || false), "made, or never to be: {generator:?} goes on");
    }
    for generator in [Fsr, Dlss] {
        assert!(!waits_for_passes(generator, true, || panic!("{generator:?} asked")));
    }
    assert!(!counts_a_failure(&PASSES_AWAITED), "not a failure to the menu");
}

#[cfg(test)]
#[test]
fn mvfg_and_dittosr_generate_from_the_picture_without_the_interface() {
    for g in [Generator::Mvfg, Generator::Ditto] {
        assert!(generates_from_bare(g, || true, || true), "{g:?}");
        assert!(!generates_from_bare(g, || false, || true), "{g:?}: no interface pass");
        assert!(!generates_from_bare(g, || true, || false), "{g:?}: another size or format");
    }
    // FSR and DLSS never ask for the interface pass: its first asking
    // builds MVFG's eight shaders, on the present thread.
    for g in [Generator::Fsr, Generator::Dlss] {
        let asked = std::cell::Cell::new(false);
        let ready = || {
            asked.set(true);
            true
        };
        assert!(!generates_from_bare(g, ready, || true), "{g:?} takes it as an input of its own");
        assert!(!asked.get(), "{g:?} asked for the interface pass");
    }
}

/// How long after the title's present the pictures of a generation on the
/// compute queue go to the graphics queue at the latest, at most
/// ([`async_latest`]).
const ASYNC_DELAY: Duration = Duration::from_micros(14_000);

/// How long after the title's present, `step` before its own picture is
/// shown, the pictures of a generation on the compute queue go to the
/// graphics queue at the latest: [`ASYNC_DELAY`] (set at about 30 frames a
/// second), and no later than 3 ms (or a step if shorter) before a step, so
/// the title's own picture still follows the generated one by a whole step
/// ahead of its next present ([`async_kept_at`]). A fixed 14 ms came after
/// the next present from 72 frames a second up, and both pictures were let go.
fn async_latest(step: Duration) -> Duration {
    ASYNC_DELAY.min(step.saturating_sub(Duration::from_millis(3).min(step)))
}

#[cfg(test)]
#[test]
fn an_async_generation_leaves_the_title_picture_a_step_before_its_next_present() {
    // Sent at the latest, at every cap from 30 to 120: the title's own
    // picture a whole step after the generated one, and before the next
    // present (at 80 and above, 14 ms came after it, and both were let go).
    for fps in [30u64, 45, 60, 80, 120] {
        let t = Instant::now();
        let interval = Duration::from_nanos(1_000_000_000 / fps);
        let step = interval / 2;
        let sent = t + async_latest(step);
        assert_eq!(async_kept_at(sent, t, step), sent + step, "{fps} fps");
        assert!(sent + step < t + interval, "{fps} fps");
    }
}

/// The lists of its next frame the title sends to the graphics queue before
/// the pictures of a generation on the compute queue go there: what the
/// card runs beside the generation. The title's first lists of a frame are
/// light (measured in BedLarp: some 45 lists in the first 8 ms after its
/// present take the card 1.5 ms; sent behind 40 lists or 10 ms after the
/// present, the graphics queue still waited 2.7 ms a frame for the
/// generation while the title drove, 1.8 with 80 and 14).
const ASYNC_LISTS: u32 = 80;

/// The lists the title has sent to the graphics queue since its last
/// present with a generation on the compute queue; how many send that
/// generation's pictures (0: none waits for them); and whether they were
/// reached.
static ASYNC_SENT: AtomicU32 = AtomicU32::new(0);
static ASYNC_WANT: AtomicU32 = AtomicU32::new(0);
static ASYNC_REACHED: AtomicBool = AtomicBool::new(false);

/// The title's `lists` lists go to the graphics queue (`crate::host`).
#[inline]
pub(crate) fn title_lists(lists: usize) {
    let want = ASYNC_WANT.load(Relaxed);
    if want == 0 {
        return;
    }
    if ASYNC_SENT.fetch_add(lists as u32, Relaxed) + lists as u32 >= want {
        ASYNC_WANT.store(0, Relaxed);
        ASYNC_REACHED.store(true, Relaxed);
    }
}

// With [`fg_async`], since the last line about it: generations; those
// whose pictures were sent by the title's next present (and let go),
// because the generation had run, behind the title's lists, and at the
// latest time; and microseconds from the title's present until they were
// sent (and the most).
static ASYNC_COUNTS: [AtomicU64; 7] = [const { AtomicU64::new(0) }; 7];
const ASYNC_BY_PRESENT: usize = 1;
const ASYNC_BY_RUN: usize = 2;
const ASYNC_BY_LISTS: usize = 3;
const ASYNC_BY_TIME: usize = 4;

/// With [`fg_async`], every 5 s: how the generations on the compute queue went.
fn async_report() {
    static LOGGED: Mutex<Option<Instant>> = Mutex::new(None);
    let now = Instant::now();
    let mut logged = held(&LOGGED);
    let since = *logged.get_or_insert(now);
    if now.duration_since(since) < Duration::from_secs(5) {
        return;
    }
    *logged = Some(now);
    drop(logged);
    let [n, by_present, by_run, by_lists, by_time, shown, most] = std::array::from_fn(|i| ASYNC_COUNTS[i].swap(0, Relaxed));
    if n == 0 {
        return;
    }
    tracing::info!(
        "frame generation on its own compute queue: {n} generations; their pictures sent {by_run} once the \
         generation had run, {by_lists} behind the title's first lists, {by_time} at the latest time, {by_present} by \
         the title's next present (let go); {:.2} ms after the title's present (most {:.1})",
        shown as f64 / n as f64 / 1e3,
        most as f64 / 1e3,
    );
}

/// A compute queue of frame generation's own and the fence signalled
/// behind its lists ([`fg_async`]). (The host's compute queue carries the
/// title's compute lists, which wait for its graphics lists: a list of
/// ours there ran most of a frame late, measured in BedLarp.)
fn compute_queue(host: &Host) -> Option<(ID3D12CommandQueue, ID3D12Fence)> {
    // SAFETY: plain object creation.
    unsafe {
        let queue: ID3D12CommandQueue = host
            .device
            .CreateCommandQueue(&D3D12_COMMAND_QUEUE_DESC { Type: D3D12_COMMAND_LIST_TYPE_COMPUTE, ..Default::default() })
            .inspect_err(|e| tracing::warn!(error = %e, "frame generation: no compute queue of its own; it stays on the graphics queue"))
            .ok()?;
        let fence = host.device.CreateFence::<ID3D12Fence>(0, D3D12_FENCE_FLAG_NONE).ok()?;
        Some((queue, fence))
    }
}

/// A compute list of ours, its allocator, and our compute fence's value
/// behind its last run.
struct ComputeList {
    allocator: ID3D12CommandAllocator,
    list: ID3D12GraphicsCommandList,
    sent: u64,
}

/// What a generation on the compute queue left for the next list of ours
/// on the graphics queue to do first (a compute list takes no barrier to
/// or from a state of the pixel stage): our pictures and the colour
/// without the interface back to their states of rest.
struct After {
    pictures: Arc<Pictures>,
    hudless: Option<ID3D12Resource>,
}

/// A frame's generation on the compute queue ([`fg_async`]), from the
/// title's present until its pictures are sent to the graphics queue.
struct Batch {
    /// Our compute fence's value behind it.
    value: u64,
    /// The title's present, and when its pictures are sent at the latest.
    at: Instant,
    due: Instant,
    /// From the generated picture to the title's own.
    step: Duration,
    each: u32,
    after: After,
    /// What the list names, until it has run.
    keep: Box<dyn std::any::Any + Send>,
}

/// The pictures of ours a frame goes through: the title's own, kept until
/// it is shown, and the generated ones; and our copies of the planes the
/// title lays over its picture, each with the format it is read in.
struct Pictures {
    kept: ID3D12Resource,
    generated: Vec<ID3D12Resource>,
    /// Under AMD's swap chain: our copies of the colour without the
    /// interface, which it reads when it generates, after the title's
    /// Present (on a compute queue of its own, maybe still while the next
    /// frame is copied): two in turn ([`Presenting::proxy_turn`]).
    proxy_hudless: Vec<ID3D12Resource>,
    over: Vec<(ID3D12Resource, DXGI_FORMAT)>,
    made_for: (u32, u32, i32),
    /// Width, height and format of each of the title's planes over it.
    over_for: Vec<(u64, u32, i32)>,
}

/// What a generator's feature is made for: one is made again when any of
/// it changes.
#[derive(Clone, Copy, PartialEq, Debug)]
struct Made {
    generator: Generator,
    /// The pictures' width, height and format.
    picture: (u32, u32, i32),
    render: [u32; 2],
    /// FSR's creation flags ([`crate::fsrfg::flags`]); 0 for DLSS.
    flags: u32,
}

/// A generator's feature: NGX's, or AMD's context.
struct Feature {
    of: Of,
    made_for: Made,
}

enum Of {
    Ngx(NgxFeature),
    Fsr(crate::fsrfg::Context),
    Mvfg(crate::mvfg::Context),
}

/// NGX's feature and the map it is evaluated with.
struct NgxFeature {
    handle: usize,
    params: usize,
}

impl Drop for NgxFeature {
    fn drop(&mut self) {
        let Some(ngx) = crate::dlss::ngx() else { return };
        let _held = crate::dlss::lock();
        // SAFETY: a handle and a map from the core; every list of ours that
        // evaluated the feature has run ([`Presenting::retire`], or waited
        // for when frame generation goes off: [`switch`]).
        unsafe {
            let result = (ngx.release)(self.handle as *mut c_void);
            if !succeeded(result) {
                tracing::warn!(result = %result_text(result), "DLSS frame generation: the feature could not be released");
            }
            (ngx.destroy)(self.params as *mut Params);
        }
    }
}

/// One of our pictures to show.
#[derive(Clone, Copy, PartialEq)]
enum Shown {
    Generated(usize),
    Kept,
}

/// A late pacer cannot display pictures at deadlines already passed.
/// Keep the newest one due, but never skip the title's own picture.
fn take_due(waiting: &mut VecDeque<(Instant, Shown)>, now: Instant) -> Option<(Shown, u64)> {
    let mut skipped = 0;
    while let Some(&(at, shown)) = waiting.front() {
        if at > now { break; }
        waiting.pop_front();
        if shown == Shown::Kept || waiting.front().is_none_or(|&(next, _)| next > now) {
            return Some((shown, skipped));
        }
        skipped += 1;
    }
    None
}

/// Moves every picture that waits by `shift` (the time from the title's
/// present to when the first generated picture was made or waited for), so
/// each follows the one before by a whole step, at every frame generation.
///
/// The pacer moves them by at most half a step ([`made_shift`]), so the
/// title's own picture (`Kept`, queued a step before the next present) stays
/// at least half a step ahead of the next frame's first picture at 4x to 6x as
/// at 2x and 3x. (A fit of the pictures after the first between it and
/// `Kept`'s own time, kept from when the shift could take nearly a whole
/// step, made each frame short-short-short-long from 4x up: 6.9, 6.9, 6.9 and
/// 12.5 ms at 30 fps and 4x.)
fn anchor_deadlines(waiting: &mut VecDeque<(Instant, Shown)>, shift: Duration) {
    for (at, _) in waiting {
        *at += shift;
    }
}

/// Gives the pictures that wait the times of `plan`, `each` of them generated.
fn retime(waiting: &mut VecDeque<(Instant, Shown)>, plan: crate::fgpace::Plan, each: u32) {
    for (at, shown) in waiting {
        let place = match *shown {
            Shown::Generated(k) => k as u32,
            Shown::Kept => each,
        };
        *at = plan.first + plan.step * place;
    }
}

/// The pictures that wait after the first generated one, if it waits too:
/// the generated pictures still to come and the title's own (`Kept`), as
/// many as frame generation makes of a frame (1 at 2×, 2 at 3×).
fn queued_after_first(waiting: &VecDeque<(Instant, Shown)>) -> u32 {
    let first_queued = usize::from(matches!(waiting.front(), Some((_, Shown::Generated(0)))));
    (waiting.len() - first_queued) as u32
}

#[cfg(test)]
#[test]
fn every_frame_generation_moves_its_pictures_by_the_same_shift() {
    let start = Instant::now();
    let at = |ms| start + Duration::from_millis(ms);
    let times = |q: &VecDeque<(Instant, Shown)>| q.iter().map(|(at, _)| *at).collect::<Vec<_>>();
    // 4x at a 32 ms interval (steps of 8), moved by half a step: whole steps,
    // the title's own half a step before the next present.
    let mut four_x = VecDeque::from([
        (at(8), Shown::Generated(1)),
        (at(16), Shown::Generated(2)),
        (at(24), Shown::Kept),
    ]);
    anchor_deadlines(&mut four_x, Duration::from_millis(4));
    assert_eq!(times(&four_x), [at(12), at(20), at(28)]);
    // 5x (50 ms, steps of 10) and 6x (48 ms, steps of 8).
    let mut five_x = VecDeque::from([
        (at(10), Shown::Generated(1)),
        (at(20), Shown::Generated(2)),
        (at(30), Shown::Generated(3)),
        (at(40), Shown::Kept),
    ]);
    anchor_deadlines(&mut five_x, Duration::from_millis(5));
    assert_eq!(times(&five_x), [at(15), at(25), at(35), at(45)]);
    let mut six_x = VecDeque::from([
        (at(8), Shown::Generated(1)),
        (at(16), Shown::Generated(2)),
        (at(24), Shown::Generated(3)),
        (at(32), Shown::Generated(4)),
        (at(40), Shown::Kept),
    ]);
    anchor_deadlines(&mut six_x, Duration::from_millis(4));
    assert_eq!(times(&six_x), [at(12), at(20), at(28), at(36), at(44)]);
    // 2x and 3x, as before.
    let mut two_x = VecDeque::from([(at(16), Shown::Kept)]);
    anchor_deadlines(&mut two_x, Duration::from_millis(6));
    assert_eq!(times(&two_x), [at(22)]);
    let mut three_x = VecDeque::from([(at(10), Shown::Generated(1)), (at(20), Shown::Kept)]);
    anchor_deadlines(&mut three_x, Duration::from_millis(6));
    assert_eq!(times(&three_x), [at(16), at(26)]);
}

#[cfg(test)]
#[test]
fn our_queued_first_picture_keeps_the_rule_of_its_frame_generation() {
    // Our `present()` queues the first generated picture as well (due at
    // once); the pacer counts the pictures after it for its step, and moves
    // them all by the same shift.
    let start = Instant::now();
    let at = |us: u64| start + Duration::from_micros(us);
    let times = |q: &VecDeque<(Instant, Shown)>| q.iter().map(|(at, _)| *at).collect::<Vec<_>>();

    // 3x at 60 fps (steps of 5.556 ms), the first picture made after 2 ms:
    // 2, 7.556 and 13.111 ms, whole steps apart.
    let mut three_x = VecDeque::from([
        (at(0), Shown::Generated(0)),
        (at(5_556), Shown::Generated(1)),
        (at(11_111), Shown::Kept),
    ]);
    assert_eq!(queued_after_first(&three_x), 2);
    anchor_deadlines(&mut three_x, Duration::from_millis(2));
    assert_eq!(times(&three_x), [at(2_000), at(7_556), at(13_111)]);

    // 2x: one picture after the first, so the steps are halves of the frame.
    let mut two_x = VecDeque::from([(at(0), Shown::Generated(0)), (at(8_000), Shown::Kept)]);
    assert_eq!(queued_after_first(&two_x), 1);
    anchor_deadlines(&mut two_x, Duration::from_millis(3));
    assert_eq!(times(&two_x), [at(3_000), at(11_000)]);

    // 4x (32 ms, steps of 8), the first picture made after 4 ms: all move
    // by it, whole steps apart, as at 2x and 3x.
    let mut four_x = VecDeque::from([
        (at(0), Shown::Generated(0)),
        (at(8_000), Shown::Generated(1)),
        (at(16_000), Shown::Generated(2)),
        (at(24_000), Shown::Kept),
    ]);
    assert_eq!(queued_after_first(&four_x), 3);
    anchor_deadlines(&mut four_x, Duration::from_millis(4));
    assert_eq!(times(&four_x), [at(4_000), at(12_000), at(20_000), at(28_000)]);
    assert!(take_due(&mut four_x, at(4_000)) == Some((Shown::Generated(0), 0)));

    // A queue without it (a picture already shown) is counted whole.
    let rest = VecDeque::from([(at(8_000), Shown::Generated(1)), (at(16_000), Shown::Kept)]);
    assert_eq!(queued_after_first(&rest), 2);
}

#[cfg(test)]
#[test]
fn four_x_wake_past_half_a_step_keeps_the_title_deadline() {
    // The pacer's own path at 4x: a 32 ms title interval, a fence wake at
    // 25 ms: moved by half a step (4 ms), under `anchor_wait_cap` (7 ms).
    let start = Instant::now();
    let at = |ms| start + Duration::from_millis(ms);
    let most = anchor_wait_cap(Duration::from_millis(32), 3);
    assert_eq!(most, Duration::from_millis(7));
    let took = Duration::from_millis(25);
    let shift = made_shift(took, Duration::from_millis(8)).min(most);
    assert_eq!(shift, Duration::from_millis(4));
    let mut pending = VecDeque::from([
        (at(8), Shown::Generated(1)),
        (at(16), Shown::Generated(2)),
        (at(24), Shown::Kept),
    ]);
    anchor_deadlines(&mut pending, shift);
    // Late: the newest generated picture due is shown, the title's own waits
    // for its time, half a step before the next present.
    assert!(take_due(&mut pending, start + took) == Some((Shown::Generated(2), 1)));
    assert_eq!(pending.back().map(|&(at, _)| at), Some(at(28)));
    assert!(at(28) < at(32));
}

#[cfg(test)]
#[test]
fn a_plan_gives_every_waiting_picture_its_own_time() {
    // 4x: three generated, then the title's own, at even steps from the plan's first; and where the first was made
    // late, from then, the rest closer together so that the next frame's are not run into.
    let present = Instant::now();
    let frame = Duration::from_micros(16_667);
    let mut cadence = crate::fgpace::Cadence::default();
    for k in 0..60 {
        cadence.arrived(present + frame * k, frame);
        cadence.made(Duration::from_millis(1), true);
    }
    let plan = cadence.plan(3).expect("an even beat has a plan");
    let queue = || -> VecDeque<_> {
        let pictures = [Shown::Generated(0), Shown::Generated(1), Shown::Generated(2), Shown::Kept];
        pictures.map(|shown| (present, shown)).into()
    };
    let mut waiting = queue();
    retime(&mut waiting, plan, 3);
    let times: Vec<Instant> = waiting.iter().map(|w| w.0).collect();
    assert_eq!(times, [0, 1, 2, 3].map(|k| plan.first + plan.step * k));
    let late = plan.first + Duration::from_millis(2);
    let mut waiting = queue();
    retime(&mut waiting, plan.from(late), 3);
    assert_eq!(waiting[0].0, late);
    let own = waiting[3].0;
    assert!(own < present + frame * 60, "the title's own is shown before its next present");
    // Of a frame whose first picture is shown already, the others keep their places.
    let mut rest: VecDeque<_> = queue().into_iter().skip(1).collect();
    retime(&mut rest, plan, 3);
    assert_eq!(rest[0].0, plan.first + plan.step);
}

#[cfg(test)]
#[test]
fn a_new_context_of_amds_starts_anew_and_a_failure_is_no_menu() {
    for generator in [Generator::Fsr, Generator::Ditto] {
        assert!(first_of_context(generator, false), "a size changed: a context is made with this frame");
        assert!(!first_of_context(generator, true));
    }
    assert!(!first_of_context(Generator::Mvfg, false) && !first_of_context(Generator::Dlss, false));
    assert!(Generator::ALL.iter().all(|g| counts_a_failure(&FAILED[g.index()])));
    assert!(!counts_a_failure(&NO_INPUTS) && !counts_a_failure(&NO_CAMERA) && !counts_a_failure(&STEPPED_ASIDE));
}

#[cfg(test)]
#[test]
fn the_menu_says_when_almost_no_frame_is_generated_to() {
    assert!(!stands_aside(u32::MAX), "all of the last frames");
    // One in a while started anew, or failed.
    assert!(!stands_aside(!0x0101_0101));
    // A menu of the title's: none; and just after it, not before a quarter of a second at 32 frames a second.
    assert!(stands_aside(0));
    assert!(stands_aside(0x7F));
    assert!(!stands_aside(0xFF));
}

#[cfg(test)]
#[test]
fn late_pacer_skips_only_superseded_generated_pictures() {
    let t = Instant::now();
    let at = |ms| t + Duration::from_millis(ms);
    let batch = || VecDeque::from([(at(8), Shown::Generated(1)), (at(16), Shown::Generated(2)), (at(24), Shown::Kept)]);
    let mut q = batch();
    assert!(take_due(&mut q, at(7)).is_none());
    for (ms, want) in [(8, Shown::Generated(1)), (16, Shown::Generated(2)), (24, Shown::Kept)] {
        assert!(take_due(&mut q, at(ms)) == Some((want, 0)));
    }
    let mut q = batch();
    assert!(take_due(&mut q, at(17)) == Some((Shown::Generated(2), 1)));
    assert!(take_due(&mut q, at(24)) == Some((Shown::Kept, 0)));
    let mut q = batch();
    assert!(take_due(&mut q, at(40)) == Some((Shown::Kept, 2)));
    assert!(q.is_empty());
}

/// What the pacer waits for before a frame's pictures are timed ([`Presenting::anchor`]).
struct Anchor {
    /// Our fence's value behind the first generated picture.
    value: u64,
    /// The title's present.
    present: Instant,
    plan: Option<crate::fgpace::Plan>,
}

/// Everything the presenting side has, under one lock: the thread that
/// presents the title's frames and [`pacer`] take turns.
struct Presenting {
    swap_chain: IDXGISwapChain3,
    /// The size and format of the swap chain's buffers.
    window: ([u32; 2], DXGI_FORMAT),
    fence: ID3D12Fence,
    /// The value last signalled behind a list of ours.
    sent: u64,
    lists: Vec<OwnList>,
    pictures: Option<Arc<Pictures>>,
    feature: Option<Arc<Feature>>,
    /// What a feature that could not be made was asked for: not asked again.
    refused: Option<Made>,
    /// Things lists of ours name, each until our fence passes its value.
    retiring: Vec<(u64, Box<dyn std::any::Any + Send>)>,
    /// The pictures still to show of the title's last frame, with their times.
    waiting: VecDeque<(Instant, Shown)>,
    /// The title's last present, and the time between its presents.
    last: Option<Instant>,
    /// When a generated picture was last successfully shown.
    #[cfg(feature = "diagnostics")]
    last_generated_shown: Option<Instant>,
    /// Whether the current gap in shown generated pictures has been logged.
    #[cfg(feature = "diagnostics")]
    generated_gap_reported: bool,
    /// Whether the current long-present interval has been logged.
    #[cfg(feature = "diagnostics")]
    long_interval_reported: bool,
    interval: Duration,
    /// The title's last three frame steps, clamped ([`next_interval`]); none
    /// before the first is measured.
    recent: Option<[Duration; 3]>,
    /// The beat the title's presents keep, which the pictures are timed by while they keep one.
    cadence: crate::fgpace::Cadence,
    /// The last frame's camera, if the frame before this one was generated to.
    earlier: Option<View>,
    /// How far that camera had moved since the frame before it (none after
    /// a cut or a frame not generated to): where the next is expected
    /// ([`camera_cut`]).
    moving: [f32; 3],
    /// The next evaluation starts anew: the frame before it was not given
    /// to the feature.
    anew: bool,
    /// The time between the title's last two presents.
    step: Duration,
    failures: u32,
    /// The first generated picture of the title's last frame, until the card
    /// has made it: our fence's value behind it, and the title's present.
    /// The pictures that wait are shown at their steps from when it is made
    /// ([`pacer`]), not from the present: it is shown the moment it is made,
    /// a generation's time after the present, and the title's own picture,
    /// ready long before its time, would otherwise follow it by that much
    /// less than a step (short and long steps in turn). And the frame's schedule, where the presents keep a beat
    /// ([`crate::fgpace`]).
    anchor: Option<Anchor>,
    /// Every picture [`Self::show`] presents, from the title's present (the first generated
    /// one, and the title's own when generation fails) and from [`pacer`] (the rest).
    meter: ShownMeter,
    /// Under AMD's swap chain: where it last saw the scene in its back
    /// buffer (`crate::fsrfg::frame_geometry`), and which of
    /// [`Pictures::proxy_hudless`] is next.
    proxy_rect: Option<[i32; 4]>,
    proxy_turn: usize,
    /// With [`fg_async`]: a compute queue of our own and the fence
    /// signalled behind our lists on it, its last value, those lists, the
    /// generation whose pictures are not sent yet and what the last one
    /// left to do ([`After`]).
    compute_queue: Option<(ID3D12CommandQueue, ID3D12Fence)>,
    compute_sent: u64,
    compute_lists: Vec<ComputeList>,
    batch: Option<Batch>,
    after: Option<After>,
    /// The picture the next [`Self::run`] puts into the window, set by [`Self::show`].
    showing: Option<Shown>,
}

// SAFETY: host objects that are free-threaded (a swap chain, a fence, lists
// used by whoever holds the lock) and plain values.
unsafe impl Send for Presenting {}
// SAFETY: two integers that name NGX objects, used under `crate::dlss::lock`.
unsafe impl Send for NgxFeature {}
// SAFETY: as above.
unsafe impl Sync for NgxFeature {}

static PRESENTING: Mutex<Option<Presenting>> = Mutex::new(None);

/// Held by whoever puts a picture into the swap chain's current buffer and
/// presents it, from the recording to the end of its Present: the pacer,
/// which alone presents our pictures, and (for a moment) the title's present
/// before the caller presents a frame itself, so that no picture of ours is
/// between that frame's recording and its Present. Taken before
/// [`PRESENTING`], whose lock is never held across a Present: a Present can
/// block while the swap chain's queue is full, and the title's present takes
/// that lock, so the frame it ends would wait with it. (From missionaryj's
/// pull request 384 on iceboerg00/larp-amd.)
static SHOWING: Mutex<()> = Mutex::new(());

/// Whether the pacer was started (and may still be showing a picture).
static PACING: AtomicBool = AtomicBool::new(false);

/// Told when [`Presenting::waiting`] gains a picture.
static WAITING: Condvar = Condvar::new();

impl Presenting {
    fn new(host: &Host, swap_chain: &IDXGISwapChain3, window: ([u32; 2], DXGI_FORMAT)) -> Option<Presenting> {
        // SAFETY: plain object creation.
        let fence = unsafe { host.device.CreateFence::<ID3D12Fence>(0, D3D12_FENCE_FLAG_NONE) }.ok()?;
        Some(Presenting {
            swap_chain: swap_chain.clone(),
            window,
            fence,
            sent: 0,
            lists: Vec::new(),
            pictures: None,
            feature: None,
            refused: None,
            retiring: Vec::new(),
            waiting: VecDeque::new(),
            last: None,
            #[cfg(feature = "diagnostics")]
            last_generated_shown: None,
            #[cfg(feature = "diagnostics")]
            generated_gap_reported: false,
            #[cfg(feature = "diagnostics")]
            long_interval_reported: false,
            interval: Duration::from_micros(33_333),
            recent: None,
            cadence: Default::default(),
            earlier: None,
            moving: [0.0; 3],
            anew: true,
            step: Duration::from_micros(33_333),
            failures: 0,
            anchor: None,
            meter: ShownMeter::new(),
            proxy_rect: None,
            proxy_turn: 0,
            compute_queue: if fg_async() { compute_queue(host) } else { None },
            compute_sent: 0,
            compute_lists: Vec::new(),
            batch: None,
            after: None,
            showing: None,
        })
    }

    /// With the card's time summed (`crate::cardzones::may_hold`): every
    /// list of ours that has run lands its marks, in the order the lists ran.
    /// (A list landed already lands nothing.)
    fn land(&mut self) {
        if !crate::cardzones::may_hold() {
            return;
        }
        // SAFETY: our fence.
        let finished = unsafe { self.fence.GetCompletedValue() };
        for place in ran_in_order(self.lists.iter().map(|l| l.sent), finished) {
            let own = &mut self.lists[place];
            let end = own.zones.landed();
            if let (Some(end), Some(shown)) = (end, own.shown.take()) {
                self.meter.on_card(shown, end);
            }
        }
    }

    /// Records with `record` into a list of ours whose last run has
    /// finished (a new one if none has), runs it on the graphics queue and
    /// signals our fence behind it. False if there was no list or it did
    /// not run. The card's time in the list goes under `name` up to where
    /// `record` marks another (`crate::cardzones::OwnerLanded::mark`).
    fn run(
        &mut self,
        host: &Host,
        name: &'static str,
        record: impl FnOnce(&ID3D12GraphicsCommandList, &crate::cardzones::OwnerLanded),
    ) -> bool {
        // SAFETY: our fence.
        let finished = unsafe { self.fence.GetCompletedValue() };
        self.retiring.retain(|(value, _)| *value > finished);
        // (Behind the fence's reading: the list taken below has landed.)
        self.land();
        let index = match self.lists.iter().position(|l| l.sent <= finished) {
            Some(i) => i,
            None => {
                // SAFETY: plain object creation.
                let made = unsafe {
                    (|| -> windows::core::Result<OwnList> {
                        let allocator: ID3D12CommandAllocator = host.device.CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_DIRECT)?;
                        let list: ID3D12GraphicsCommandList =
                            host.device.CreateCommandList(0, D3D12_COMMAND_LIST_TYPE_DIRECT, &allocator, None)?;
                        list.Close()?;
                        Ok(OwnList {
                            allocator,
                            list,
                            sent: 0,
                            zones: Default::default(),
                            shown: None,
                        })
                    })()
                };
                match made {
                    Ok(list) => {
                        self.lists.push(list);
                        self.lists.len() - 1
                    }
                    Err(e) => {
                        tracing::warn!(error = %e, "frame generation: no host list");
                        return false;
                    }
                }
            }
        };
        // What a generation on the compute queue left to do, first.
        let after = self.after.take();
        let own = &mut self.lists[index];
        own.shown = self.showing.take();
        // SAFETY: the list's last run has finished; `record` records into
        // an open list; the list is closed before it runs.
        let ran = unsafe {
            (|| -> windows::core::Result<()> {
                own.allocator.Reset()?;
                own.list.Reset(&own.allocator, None)?;
                own.zones.begin(&own.list, name);
                if let Some(after) = &after {
                    let mut back: Vec<_> = after
                        .pictures
                        .generated
                        .iter()
                        .map(|g| transition(g, D3D12_RESOURCE_STATE_UNORDERED_ACCESS, PICTURE_REST))
                        .collect();
                    back.push(transition(&after.pictures.kept, D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE, PICTURE_REST));
                    if let Some(hudless) = &after.hudless {
                        back.push(transition(
                            hudless,
                            D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE,
                            D3D12_RESOURCE_STATE_COPY_DEST,
                        ));
                    }
                    own.list.ResourceBarrier(&back);
                }
                record(&own.list, &own.zones);
                own.zones.close(host, &own.list);
                own.list.Close()?;
                host.run_own(&own.list, &self.fence, self.sent + 1)
            })()
        };
        match ran {
            Ok(()) => {
                self.sent += 1;
                own.sent = self.sent;
                if let Some(after) = after {
                    self.retire(Box::new((after.pictures, after.hudless)));
                }
                true
            }
            Err(e) => {
                own.zones.not_sent();
                tracing::warn!(error = %e, "frame generation: a list of ours did not run");
                // Still to do.
                self.after = after;
                false
            }
        }
    }

    /// With [`fg_async`]: records with `record` into a compute list of ours
    /// whose last run has finished and sends it to our compute queue, behind
    /// a wait of that queue for our graphics fence at `inputs` (the list
    /// that copied the frame and left our textures as the generation reads
    /// and writes them). Ok: our compute fence's value behind it. Err: no
    /// list, or `record` failed (its reason); nothing was sent.
    fn run_compute(
        &mut self,
        host: &Host,
        inputs: u64,
        record: impl FnOnce(&ID3D12GraphicsCommandList) -> Result<(), String>,
    ) -> Result<u64, String> {
        let (queue, fence) = self.compute_queue.as_ref().ok_or("no compute queue")?;
        // SAFETY: our fence.
        let finished = unsafe { fence.GetCompletedValue() };
        let index = match self.compute_lists.iter().position(|l| l.sent <= finished) {
            Some(i) => i,
            None => {
                // SAFETY: plain object creation.
                let made = unsafe {
                    (|| -> windows::core::Result<ComputeList> {
                        let allocator: ID3D12CommandAllocator =
                            host.device.CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_COMPUTE)?;
                        let list: ID3D12GraphicsCommandList =
                            host.device.CreateCommandList(0, D3D12_COMMAND_LIST_TYPE_COMPUTE, &allocator, None)?;
                        list.Close()?;
                        Ok(ComputeList { allocator, list, sent: 0 })
                    })()
                };
                self.compute_lists.push(made.map_err(|e| format!("no compute list ({e})"))?);
                self.compute_lists.len() - 1
            }
        };
        let own = &mut self.compute_lists[index];
        let value = self.compute_sent + 1;
        // SAFETY: the list's last run has finished; `record` records into
        // an open list; the list is closed before it runs, on our queue,
        // behind the graphics queue's list that leaves its textures as it
        // reads and writes them.
        unsafe {
            own.allocator
                .Reset()
                .and_then(|()| own.list.Reset(&own.allocator, None))
                .map_err(|e| format!("a compute list's reset ({e})"))?;
            record(&own.list)?;
            (|| -> windows::core::Result<()> {
                own.list.Close()?;
                let list = own.list.cast()?;
                queue.Wait(&self.fence, inputs)?;
                queue.ExecuteCommandLists(&[Some(list)]);
                queue.Signal(fence, value)
            })()
            .map_err(|e| format!("a compute list of ours did not run ({e})"))?;
        }
        self.compute_sent = value;
        own.sent = value;
        Ok(value)
    }

    /// With [`fg_async`]: whether the pictures of the generation under way
    /// are sent now, and why (an `ASYNC_BY_`).
    fn async_due(&self, now: Instant) -> Option<usize> {
        let b = self.batch.as_ref()?;
        let (_, fence) = self.compute_queue.as_ref()?;
        // SAFETY: our fence.
        if unsafe { fence.GetCompletedValue() } >= b.value {
            Some(ASYNC_BY_RUN)
        } else if ASYNC_REACHED.load(Relaxed) {
            Some(ASYNC_BY_LISTS)
        } else if now >= b.due {
            Some(ASYNC_BY_TIME)
        } else {
            None
        }
    }

    /// With [`fg_async`]: the pictures of the generation under way go to the
    /// graphics queue, behind a wait of that queue for the generation: what
    /// is sent to it from here on stands behind it too, so the next list
    /// that writes what the generation reads (our copy of the title's next
    /// picture, a later frame's inputs) runs after it. `show`: the generated
    /// picture is shown now and the title's own a step after it ([`pacer`]);
    /// else both are let go (the title's next present is here, or frame
    /// generation stops) and what the generation left to do runs at once.
    fn send_async(&mut self, host: &Host, show: bool, why: usize) {
        let Some(b) = self.batch.take() else { return };
        ASYNC_WANT.store(0, Relaxed);
        let Some((_, fence)) = self.compute_queue.as_ref() else { return };
        ASYNC_COUNTS[0].fetch_add(1, Relaxed);
        ASYNC_COUNTS[why].fetch_add(1, Relaxed);
        host.wait_own(fence, b.value);
        self.after = Some(b.after);
        let now = Instant::now();
        if show {
            self.waiting.push_back((now, Shown::Generated(0)));
            self.waiting.push_back((async_kept_at(now, b.at, b.step), Shown::Kept));
            // (As where the pacer waits for it to be made.)
            if pace_from_made() {
                self.meter.waited(why == ASYNC_BY_RUN, now.saturating_duration_since(b.at));
            }
        } else {
            DROPPED.fetch_add(u64::from(b.each), Relaxed);
            LATE.fetch_add(1, Relaxed);
            self.meter.skipped += 1;
            // The wait and what the generation left to do, in a list by
            // themselves.
            self.run(host, CARD_SHOWN, |_, _| {});
        }
        // Until the next list of ours, behind the wait, has run.
        self.retiring.push((self.sent + 1, b.keep));
        let shown = b.at.elapsed().as_micros() as u64;
        ASYNC_COUNTS[5].fetch_add(shown, Relaxed);
        ASYNC_COUNTS[6].fetch_max(shown, Relaxed);
        async_report();
    }

    /// Keeps `thing` until the list of ours run last has finished.
    fn retire(&mut self, thing: Box<dyn std::any::Any + Send>) {
        self.retiring.push((self.sent, thing));
    }

    /// Puts one of our pictures into the swap chain's buffer on a list of
    /// ours, with the planes over it; the swap chain to present it on, if the
    /// list ran ([`present_on`]). Under [`SHOWING`], held until that Present
    /// has returned. Under AMD's swap chain (`proxy_ui`), the picture alone:
    /// the planes and the layer's panels go over every picture it shows
    /// (`crate::fsrfg::set_interface`), its generated ones too.
    fn show(&mut self, host: &Host, shown: Shown, proxy_ui: Option<crate::fsrfg::PresentUi>) -> Option<IDXGISwapChain3> {
        let amd_ui = proxy_ui.is_some();
        let pictures = self.pictures.clone()?;
        let source = match shown {
            Shown::Kept => &pictures.kept,
            Shown::Generated(i) => &pictures.generated[i],
        };
        // SAFETY: our swap chain.
        let back = unsafe {
            let index = self.swap_chain.GetCurrentBackBufferIndex();
            self.swap_chain.GetBuffer::<ID3D12Resource>(index)
        };
        let Ok(back) = back else { return None };
        let (size, format) = self.window;
        // Copied where it has the window's size, drawn stretched where not.
        let whole = [pictures.made_for.0, pictures.made_for.1] == size
            && !crate::planes::exposure_active()
            && crate::planes::aspect_viewport(size).is_none();
        // The layer's panel over the picture, if one shows: its buffer.
        let mut panel = None;
        self.showing = Some(shown);
        let ran = self.run(host, CARD_SHOWN, |list, _| {
            let mut state = D3D12_RESOURCE_STATE_PRESENT;
            let to = |state: &mut D3D12_RESOURCE_STATES, next: D3D12_RESOURCE_STATES| {
                if *state != next {
                    // SAFETY: an open list of ours and the swap chain's
                    // current buffer, in the state the list left it in.
                    unsafe { list.ResourceBarrier(&[transition(&back, *state, next)]) };
                    *state = next;
                }
            };
            // SAFETY: an open list of ours, the swap chain's current buffer
            // and textures of ours in their states of rest.
            unsafe {
                if whole {
                    to(&mut state, D3D12_RESOURCE_STATE_COPY_DEST);
                    list.CopyResource(&back, source);
                }
                if !whole || (!amd_ui && !pictures.over.is_empty()) {
                    to(&mut state, D3D12_RESOURCE_STATE_RENDER_TARGET);
                    if !whole {
                        crate::planes::record(host, list, &back, size, format, source, DXGI_FORMAT(pictures.made_for.2), false);
                    }
                    if !amd_ui {
                        for (plane, viewed) in &pictures.over {
                            crate::planes::record(host, list, &back, size, format, plane, *viewed, true);
                        }
                    }
                }
                if !amd_ui && crate::overlay::shown() {
                    to(&mut state, D3D12_RESOURCE_STATE_COPY_DEST);
                    panel = crate::overlay::record(host, list, &back, format, size[0], size[1]);
                }
                to(&mut state, D3D12_RESOURCE_STATE_PRESENT);
            }
        });
        if let Some(panel) = panel {
            // Until that list has run (or at once, if it did not).
            self.retire(Box::new(panel));
        }
        if ran && amd_ui {
            crate::fsrfg::set_interface(proxy_ui);
        }
        ran.then(|| self.swap_chain.clone())
    }

    /// Takes FSR's context off AMD's swap chain, if it is on it
    /// (`crate::fsrfg::Context::pause_proxy`).
    fn pause_fsr_proxy(&self) {
        if let Some(feature) = &self.feature
            && let Of::Fsr(context) = &feature.of
        {
            context.pause_proxy();
        }
    }

    /// The title's next frame is here: what still waits is let go. The
    /// title's own picture among it is late (counted): shown now, it would
    /// be on screen only until the next frame's first picture right behind
    /// it, and the title's present no longer presents (only the pacer does);
    /// queued for the pacer, it would be shown after this frame's list has
    /// copied the new frame into the picture it is shown from.
    ///
    /// A generation on the compute queue whose pictures were not sent yet
    /// ([`fg_async`]) is let go the same way, and the copies it read can be
    /// written again: the graphics queue waits for it from here on.
    fn catch_up(&mut self, host: &Host) {
        self.send_async(host, false, ASYNC_BY_PRESENT);
        if self.after.is_some() {
            // Our textures back to rest before the title's next lists can
            // copy into the colour without the interface it read.
            self.run(host, CARD_SHOWN, |_, _| {});
        }
        COPIES_READ.store(0, Relaxed);
        crate::hudless::held_by_generation(None);
        self.anchor = None;
        for (_, shown) in std::mem::take(&mut self.waiting) {
            match shown {
                Shown::Generated(_) => {
                    DROPPED.fetch_add(1, Relaxed);
                }
                Shown::Kept => {
                    LATE.fetch_add(1, Relaxed);
                    self.meter.skipped += 1;
                }
            }
        }
    }

    /// Lets go of everything that waits to be shown.
    fn drop_waiting(&mut self) {
        DROPPED.fetch_add(self.waiting.len() as u64, Relaxed);
        self.waiting.clear();
        self.anchor = None;
    }

    /// Waits until every list of ours has run (bounded: a removed device
    /// never signals); a generation on the compute queue whose pictures
    /// were not sent yet is let go first ([`Self::send_async`]).
    fn wait(&mut self) {
        if let Some(host) = crate::host::host() {
            self.send_async(host, false, ASYNC_BY_PRESENT);
            if self.after.is_some() {
                self.run(host, CARD_SHOWN, |_, _| {});
            }
        }
        COPIES_READ.store(0, Relaxed);
        crate::hudless::held_by_generation(None);
        let until = Instant::now() + Duration::from_secs(2);
        // SAFETY: our fence.
        while unsafe { self.fence.GetCompletedValue() } < self.sent && Instant::now() < until {
            std::thread::sleep(Duration::from_micros(200));
        }
    }

    /// Our pictures for a frame of this size and format, with `count`
    /// generated ones, our copies for the planes `over` it, and, under AMD's
    /// swap chain, for the colour without the interface (`proxy_hudless`,
    /// its texture).
    fn pictures_for(
        &mut self,
        size: [u32; 2],
        format: DXGI_FORMAT,
        count: usize,
        over: &[Over],
        proxy_hudless: Option<&ID3D12Resource>,
    ) -> Option<Arc<Pictures>> {
        let key = (size[0], size[1], format.0);
        let (over_descs, over_for): (Vec<_>, Vec<_>) = over.iter().map(|plane| describe(&plane.0.texture)).unzip();
        // SAFETY: a live texture's description.
        let hudless_desc = proxy_hudless.map(|source| unsafe { source.GetDesc() });
        if let Some(p) = self.pictures.as_ref().filter(|p| {
            p.made_for == key
                && p.generated.len() == count
                && p.over_for == over_for
                && hudless_desc.is_none_or(|want| {
                    p.proxy_hudless.first().is_some_and(|have| {
                        // SAFETY: as above.
                        let have = unsafe { have.GetDesc() };
                        (have.Width, have.Height, have.Format) == (want.Width, want.Height, want.Format)
                    })
                })
        }) {
            return Some(p.clone());
        }
        let desc = D3D12_RESOURCE_DESC {
            Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
            Width: u64::from(size[0]),
            Height: size[1],
            DepthOrArraySize: 1,
            MipLevels: 1,
            Format: format,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Flags: D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS,
            ..Default::default()
        };
        let kept = texture(&desc, PICTURE_REST)?;
        let generated = (0..count).map(|_| texture(&desc, PICTURE_REST)).collect::<Option<Vec<_>>>()?;
        let proxy_hudless = match hudless_desc {
            Some(mut desc) => {
                desc.Alignment = 0;
                (0..2)
                    .map(|_| texture(&desc, D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE))
                    .collect::<Option<Vec<_>>>()?
            }
            None => Vec::new(),
        };
        // As the title's, less what only its own use needs: a copy is
        // written by copies and read by the draw.
        let over = over_descs
            .into_iter()
            .zip(over)
            .map(|(mut desc, plane)| {
                desc.Alignment = 0;
                desc.Flags = D3D12_RESOURCE_FLAG_NONE;
                Some((texture(&desc, OVER_REST)?, plane.1))
            })
            .collect::<Option<Vec<_>>>()?;
        let made = Arc::new(Pictures { kept, generated, proxy_hudless, over, made_for: key, over_for });
        if let Some(old) = self.pictures.replace(made.clone()) {
            self.retire(Box::new(old));
        }
        Some(made)
    }
}

/// Makes the feature `made` names (NGX's on `list`).
fn make_feature(list: &ID3D12GraphicsCommandList, made: Made) -> Option<Feature> {
    let _zone = larp_tracy::zone!("frame generation: make the feature");
    let (picture, render) = (made.picture, made.render);
    // (What the feature takes of the card is in no pool of the account:
    // the system's figures around its making say it.)
    let memory = |when| {
        if let Some(host) = crate::host::host() {
            host.log_video_memory(when);
        }
    };
    memory("right before the frame generation feature is made");
    let of = match made.generator {
        Generator::Dlss => make_ngx(list, picture, render).map(Of::Ngx),
        generator @ (Generator::Fsr | Generator::Ditto) => match crate::fsrfg::Context::make(
            generator.library(),
            [picture.0, picture.1],
            DXGI_FORMAT(picture.2),
            render,
            made.flags,
        ) {
            Ok(context) => Some(Of::Fsr(context)),
            Err(why) => {
                tracing::error!(
                    picture = format_args!("{}x{} format {}", picture.0, picture.1, picture.2),
                    render = format_args!("{}x{}", render[0], render[1]),
                    flags = format_args!("{:#x}", made.flags),
                    "{} frame generation: {why}; the title's frames are presented as they are",
                    generator.name()
                );
                None
            }
        },
        Generator::Mvfg => match crate::mvfg::Context::make([picture.0, picture.1], DXGI_FORMAT(picture.2), render) {
            Ok(context) => Some(Of::Mvfg(context)),
            Err(why) => {
                tracing::error!(
                    picture = format_args!("{}x{} format {}", picture.0, picture.1, picture.2),
                    render = format_args!("{}x{}", render[0], render[1]),
                    "MVFG frame generation: {why}; the title's frames are presented as they are"
                );
                None
            }
        },
    };
    memory("right after the frame generation feature is made");
    let of = of?;
    FEATURES[made.generator.index()].fetch_add(1, Relaxed);
    match &of {
        Of::Ngx(_) => tracing::info!(
            picture = format_args!("{}x{} format {}", picture.0, picture.1, picture.2),
            render = format_args!("{}x{}", render[0], render[1]),
            generated_each = generated_each(),
            "DLSS frame generation: feature made"
        ),
        Of::Fsr(context) => {
            if made.generator == Generator::Fsr {
                *held(&FSR_RUNS) = Some(context.provider.clone());
            }
            tracing::info!(
                picture = format_args!("{}x{} format {}", picture.0, picture.1, picture.2),
                render = format_args!("{}x{}", render[0], render[1]),
                flags = format_args!("{:#x}", made.flags),
                version = %context.provider,
                card_memory_mb = context.memory / (1 << 20),
                "{} frame generation: context made",
                made.generator.name()
            );
        }
        Of::Mvfg(context) => tracing::info!(
            picture = format_args!("{}x{} format {}", picture.0, picture.1, picture.2),
            render = format_args!("{}x{}", render[0], render[1]),
            card_memory_mb = context.memory / (1 << 20),
            generated_each = generated_each(),
            "MVFG frame generation: context made"
        ),
    }
    Some(Feature { of, made_for: made })
}

/// Makes NGX's feature on `list` for pictures of `picture` and inputs of
/// `render`.
fn make_ngx(list: &ID3D12GraphicsCommandList, picture: (u32, u32, i32), render: [u32; 2]) -> Option<NgxFeature> {
    let ngx = crate::dlss::ngx()?;
    let _held = crate::dlss::lock();
    let mut params = std::ptr::null_mut();
    // SAFETY: the export; it writes the map's pointer.
    let result = unsafe { (ngx.allocate)(&mut params) };
    if !succeeded(result) || params.is_null() {
        tracing::error!(result = %result_text(result), "DLSS frame generation: no parameter map");
        return None;
    }
    let map = Map { params, layout: ngx.layout };
    map.set_u32(c"CreationNodeMask", 1);
    map.set_u32(c"VisibilityNodeMask", 1);
    map.set_u32(c"Width", picture.0);
    map.set_u32(c"Height", picture.1);
    map.set_u32(c"DLSSG.BackbufferFormat", picture.2 as u32);
    map.set_u32(c"DLSSG.InternalWidth", render[0]);
    map.set_u32(c"DLSSG.InternalHeight", render[1]);
    map.set_u32(c"DLSSG.DynamicResolution", 0);
    crate::mfg::try_unlock_loaded_providers();
    let mut handle = std::ptr::null_mut();
    // SAFETY: an open list of ours, a map of the core's and its out pointer.
    let result = unsafe { (ngx.create)(list.as_raw(), NGX_FEATURE_FRAME_GENERATION, params, &mut handle) };
    crate::mfg::try_unlock_loaded_providers();
    if !succeeded(result) || handle.is_null() {
        // SAFETY: a map from `allocate`.
        unsafe { (ngx.destroy)(params) };
        tracing::error!(
            result = %result_text(result),
            picture = format_args!("{}x{} format {}", picture.0, picture.1, picture.2),
            render = format_args!("{}x{}", render[0], render[1]),
            "DLSS frame generation: the feature could not be made; the title's frames are presented as they are"
        );
        if refused_at_any_size(result) {
            give_up(
                Generator::Dlss,
                format_args!("NGX would not make the feature ({})", result_text(result)),
                || {
                    to_try(
                        Generator::Dlss,
                        crate::dlss::model_folder().is_some(),
                        dlssg_version,
                    )
                },
            );
        }
        return None;
    }
    Some(NgxFeature { handle: handle as usize, params: params as usize })
}

/// Whether NGX's `result` for making the frame generation feature says this
/// system cannot run it at any size or format (`FeatureNotSupported`,
/// `FeatureNotFound`): then it is given up for the run, where other refusals
/// are kept for the pictures they were for, as other ones may be made.
fn refused_at_any_size(result: u32) -> bool {
    matches!(result, 0xBAD0_0001 | 0xBAD0_0004)
}

/// What one of NGX's evaluations is told, besides its index.
struct Evaluation<'a> {
    feature: &'a NgxFeature,
    pictures: &'a Pictures,
    inputs: &'a Inputs,
    view: &'a View,
    clip_to_earlier: [[f32; 4]; 4],
    earlier_to_clip: [[f32; 4]; 4],
    reset: bool,
    count: u32,
    /// The colour without the interface (`crate::hudless`), read as
    /// `DLSSG.HUDLess`; none: the input stays empty.
    hudless: Option<&'a ID3D12Resource>,
}

/// Evaluates NGX's generated frame `index` (from 1) on `list`; the result
/// code.
fn evaluate(list: &ID3D12GraphicsCommandList, e: &Evaluation, index: u32) -> u32 {
    let Some(ngx) = crate::dlss::ngx() else { return 0xBAD0_0000 };
    let map = Map { params: e.feature.params as *mut Params, layout: ngx.layout };
    let (inputs, view) = (e.inputs, e.view);
    let to_clip = single(&view.to_clip);
    let from_clip = single(&view.from_clip);
    let identity = single(&[[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0], [0.0, 0.0, 0.0, 1.0]]);
    let [right, up, forward, at] = view.axes();
    let (width, height) = (inputs.render[0].max(1) as f32, inputs.render[1].max(1) as f32);
    let scale = |v: f32| if v == 0.0 { 1.0 } else { v };
    let _held = crate::dlss::lock();
    map.set_resource(c"DLSSG.Backbuffer", e.pictures.kept.as_raw());
    map.set_resource(c"DLSSG.MVecs", inputs.copies.vectors.as_raw());
    map.set_resource(c"DLSSG.Depth", inputs.copies.depth.as_raw());
    map.set_resource(
        c"DLSSG.HUDLess",
        e.hudless.map_or(std::ptr::null_mut(), |t| t.as_raw() as *mut c_void),
    );
    map.set_resource(c"DLSSG.UI", std::ptr::null_mut());
    map.set_resource(c"DLSSG.UIAlpha", std::ptr::null_mut());
    map.set_resource(c"DLSSG.BidirectionalDistortionField", std::ptr::null_mut());
    map.set_resource(c"DLSSG.OutputInterpolated", e.pictures.generated[index as usize - 1].as_raw());
    map.set_resource(c"DLSSG.OutputReal", std::ptr::null_mut());
    map.set_resource(c"DLSSG.OutputDisableInterpolation", std::ptr::null_mut());
    map.set_u32(c"DLSSG.MultiFrameCount", e.count);
    map.set_u32(c"DLSSG.MultiFrameIndex", index);
    map.set_pointer(c"DLSSG.CameraViewToClip", to_clip.as_ptr().cast());
    map.set_pointer(c"DLSSG.ClipToCameraView", from_clip.as_ptr().cast());
    map.set_pointer(c"DLSSG.ClipToLensClip", identity.as_ptr().cast());
    map.set_pointer(c"DLSSG.ClipToPrevClip", e.clip_to_earlier.as_ptr().cast());
    map.set_pointer(c"DLSSG.PrevClipToClip", e.earlier_to_clip.as_ptr().cast());
    // The upscaler's jitter is in render pixels; in clip space as the title
    // gives it to its shaders: twice it, with y down, over the size.
    map.set_f32(c"DLSSG.JitterOffsetX", 2.0 * inputs.jitter[0] / width);
    map.set_f32(c"DLSSG.JitterOffsetY", -2.0 * inputs.jitter[1] / height);
    map.set_f32(c"DLSSG.MvecScaleX", scale(inputs.vectors_scale[0]));
    map.set_f32(c"DLSSG.MvecScaleY", scale(inputs.vectors_scale[1]));
    map.set_f32(c"DLSSG.CameraPinholeOffsetX", 0.0);
    map.set_f32(c"DLSSG.CameraPinholeOffsetY", 0.0);
    for (names, v) in [
        ([c"DLSSG.CameraPosX", c"DLSSG.CameraPosY", c"DLSSG.CameraPosZ"], at),
        ([c"DLSSG.CameraUpX", c"DLSSG.CameraUpY", c"DLSSG.CameraUpZ"], up),
        ([c"DLSSG.CameraRightX", c"DLSSG.CameraRightY", c"DLSSG.CameraRightZ"], right),
        ([c"DLSSG.CameraFwdX", c"DLSSG.CameraFwdY", c"DLSSG.CameraFwdZ"], forward),
    ] {
        for (name, value) in names.into_iter().zip(v) {
            map.set_f32(name, value);
        }
    }
    map.set_f32(c"DLSSG.CameraNear", view.near);
    map.set_f32(c"DLSSG.CameraFar", view.far);
    map.set_f32(c"DLSSG.CameraFOV", view.fov);
    map.set_f32(c"DLSSG.CameraAspectRatio", view.aspect);
    map.set_u32(
        c"DLSSG.ColorBuffersHDR",
        u32::from(color_buffers_hdr(e.pictures.made_for.2, crate::hdr::hdr_active())),
    );
    map.set_u32(c"DLSSG.DepthInverted", u32::from(inputs.depth_inverted));
    map.set_u32(c"DLSSG.CameraMotionIncluded", 1);
    map.set_u32(c"DLSSG.Reset", u32::from(e.reset && index == 1));
    map.set_u32(c"DLSSG.NotRenderingGameFrames", 0);
    map.set_u32(c"DLSSG.OrthoProjection", 0);
    map.set_u32(c"DLSSG.MvecDilated", 0);
    map.set_u32(c"DLSSG.MvecJittered", u32::from(inputs.vectors_jittered));
    map.set_u32(c"DLSSG.MenuDetectionEnabled", 0);
    // The title's textures may be larger than the part a frame uses.
    for (base, size, used) in [
        ([c"DLSSG.MVecsSubrectBaseX", c"DLSSG.MVecsSubrectBaseY"], [c"DLSSG.MVecsSubrectWidth", c"DLSSG.MVecsSubrectHeight"], inputs.vectors_size),
        ([c"DLSSG.DepthSubrectBaseX", c"DLSSG.DepthSubrectBaseY"], [c"DLSSG.DepthSubrectWidth", c"DLSSG.DepthSubrectHeight"], inputs.render),
    ] {
        map.set_u32(base[0], 0);
        map.set_u32(base[1], 0);
        map.set_u32(size[0], used[0]);
        map.set_u32(size[1], used[1]);
    }
    // SAFETY: an open list of ours, a live feature and its map; the
    // matrices the map points to live until the call returns.
    unsafe { (ngx.evaluate)(list.as_raw(), e.feature.handle as *const c_void, map.params, std::ptr::null()) }
}

/// Why a generation failed where NGX's evaluation returned the failure
/// `result`.
fn evaluation_failure(result: u32) -> String {
    format!("an evaluation returned {}", result_text(result))
}

#[cfg(test)]
#[test]
fn a_failed_evaluation_names_its_result() {
    assert!(
        evaluation_failure(0xBAD0_0005)
            .starts_with("an evaluation returned 0xbad00005 (InvalidParameter: ")
    );
}

/// A plane the title lays over its picture (a title texture's host copy)
/// and the format it is read in.
pub(crate) type Over<'a> = (&'a crate::resource::HostTexture, DXGI_FORMAT);

/// `generator` goes off at the title's next present ([`switch`]) and stays
/// off: what failed would fail again.
///
/// `to_try` gives what the player can do about it, if anything; it is asked
/// only where this is the call that gives the generator up.
fn give_up(
    generator: Generator,
    why: std::fmt::Arguments,
    to_try: impl FnOnce() -> Option<String>,
) {
    let why = why.to_string();
    if GAVE_UP[generator.index()].set(why.clone()).is_ok() {
        let named = ASKED_GENERATOR.load(Relaxed) != 0;
        tracing::error!(
            "{}",
            give_up_line(generator, &why, named, to_try().as_deref())
        );
    }
}

/// The line that says `generator` is given up for the run: why, what
/// follows (`named`: a generator was asked for by name, so no other takes
/// over) and, on a line of its own, what to try.
fn give_up_line(generator: Generator, why: &str, named: bool, to_try: Option<&str>) -> String {
    let after = if named {
        "the title's frames are presented as they are"
    } else {
        "the other generator takes over where it can"
    };
    let to_try = to_try.map_or(String::new(), |what| format!("\n  to try: {what}"));
    format!(
        "{} frame generation is off for the rest of the run: {why}; {after}{to_try}",
        generator.name()
    )
}

/// Whether a generator is given up for the run, now that `failures` of its
/// generations failed in a row.
fn gives_up(failures: u32) -> bool {
    failures >= FAILURES_TO_GIVE_UP
}

/// Why a generator is given up after failures in a row, the last of them
/// for `why`.
fn failures_in_a_row(why: &str) -> String {
    format!("{FAILURES_TO_GIVE_UP} generations failed in a row, the last: {why}")
}

/// What a player can try once `generator` is given up after failed
/// generations: for DLSS, whose failures are NGX's refusals, another model
/// or another generator. `folder_named` is as for [`models_place`];
/// `dlssg_version` gives what is said of the model's version
/// ([`dlssg_version`]), and is asked only for DLSS.
fn to_try(
    generator: Generator,
    folder_named: bool,
    dlssg_version: impl FnOnce() -> String,
) -> Option<String> {
    (generator == Generator::Dlss).then(|| {
        format!(
            "another version of nvngx_dlssg.dll in {} ({}), or another generator: \
             LARP_FRAME_GENERATOR=fsr, mvfg or ditto, or the layer's menu (with none named, FSR takes over where it \
             can)",
            models_place(folder_named),
            dlssg_version()
        )
    })
}

#[cfg(test)]
mod give_up_tests {
    use super::{
        FAILURES_TO_GIVE_UP, Generator, failures_in_a_row, give_up_line, gives_up,
        refused_at_any_size, result_text, to_try,
    };

    #[test]
    fn dlss_is_given_up_only_where_ngx_refuses_the_feature_at_any_size() {
        for (result, name) in [
            (0xBAD0_0001, "FeatureNotSupported"),
            (0xBAD0_0004, "FeatureNotFound"),
        ] {
            assert!(refused_at_any_size(result), "{name}");
            assert!(
                result_text(result).contains(&format!("({name}: ")),
                "{name}"
            );
        }
        // A success, and refusals of a picture's size, format or memory.
        for result in [0x1, 0xBAD0_0000, 0xBAD0_0005, 0xBAD0_000D, 0xBAD0_000E] {
            assert!(!refused_at_any_size(result), "{}", result_text(result));
        }
    }

    #[test]
    fn a_generator_is_given_up_at_the_eighth_failure_in_a_row() {
        assert_eq!(FAILURES_TO_GIVE_UP, 8);
        assert!((0..8).all(|failures| !gives_up(failures)));
        assert!(gives_up(8) && gives_up(9));
    }

    #[test]
    fn the_reason_names_the_count_and_the_last_failure() {
        let why =
            failures_in_a_row("an evaluation returned 0xbad00005 (InvalidParameter: a parameter)");
        assert_eq!(
            why,
            "8 generations failed in a row, the last: an evaluation returned 0xbad00005 (InvalidParameter: a parameter)"
        );
    }

    #[test]
    fn what_to_try_is_said_for_dlss_with_the_models_version_and_the_other_generators() {
        let said = to_try(Generator::Dlss, true, || {
            "the nvngx_dlssg.dll loaded is version 310.2.1.0".to_owned()
        })
        .expect("advice");
        assert!(
            said.starts_with(
                "another version of nvngx_dlssg.dll in the model folder LARP_DLSS_PATH (the nvngx_dlssg.dll loaded \
                 is version 310.2.1.0), or another generator"
            ),
            "{said}"
        );
        assert!(
            said.contains("with none named, FSR takes over where it can"),
            "{said}"
        );
        assert!(
            said.contains("LARP_FRAME_GENERATOR=fsr, mvfg or ditto"),
            "{said}"
        );
    }

    #[test]
    fn without_a_model_folder_what_to_try_names_the_programs_own() {
        let said = to_try(Generator::Dlss, false, || {
            "its version is not known".to_owned()
        })
        .expect("advice");
        assert!(
            said.starts_with(
                "another version of nvngx_dlssg.dll in larp.exe's folder, as LARP_DLSS_PATH names no model folder (its \
                 version is not known), or another generator"
            ),
            "{said}"
        );
    }

    #[test]
    fn nothing_to_try_is_said_for_the_other_generators_and_no_file_is_read() {
        for generator in [Generator::Fsr, Generator::Mvfg, Generator::Ditto] {
            assert_eq!(
                to_try(generator, true, || panic!("the version was asked for")),
                None,
                "{generator:?}"
            );
        }
    }

    #[test]
    fn the_line_says_the_generator_why_and_what_follows() {
        assert_eq!(
            give_up_line(Generator::Fsr, "no fence", false, None),
            "FSR frame generation is off for the rest of the run: no fence; the other generator takes over where it can"
        );
        assert_eq!(
            give_up_line(Generator::Dlss, "no fence", true, None),
            "DLSS frame generation is off for the rest of the run: no fence; the title's frames are presented as they are"
        );
    }

    #[test]
    fn what_to_try_is_on_a_second_indented_line() {
        let line = give_up_line(
            Generator::Dlss,
            "8 failed, the last: 0xbad00005",
            true,
            Some("another model"),
        );
        let lines: Vec<&str> = line.lines().collect();
        assert_eq!(lines.len(), 2, "{line}");
        assert!(
            lines[0].contains("0xbad00005") && lines[0].ends_with("presented as they are"),
            "{line}"
        );
        assert_eq!(lines[1], "  to try: another model");
    }
}

/// Inputs gathered so far are let go: no present takes them.
fn forget_inputs() {
    {
        let mut pending = held(&PENDING);
        pending.clear();
        PENDING_ANY.store(false, Relaxed);
    }
    *held(&SUBMITTED) = None;
    *held(&COPIES) = [None, None];
}

/// Takes up `wanted`, the generator and count asked for, at this present
/// of the title's where they are not the ones in use (the module's comment
/// says what each change does); the count in use after.
fn switch(
    presenting: &mut Option<Presenting>,
    host: &Host,
    swap_chain: &IDXGISwapChain3,
    window: ([u32; 2], DXGI_FORMAT),
    (generator, wanted): (Generator, u32),
) -> u32 {
    let current = generated_each();
    if wanted == current && (wanted == 0 || running() == Some(generator)) {
        return current;
    }
    if wanted == 0 {
        if let Some(mut p) = presenting.take() {
            // The caller presents this frame; nothing of ours runs when all
            // of it is released (and [`present`] waits for a Present of ours
            // still under way).
            p.drop_waiting();
            p.pause_fsr_proxy();
            p.wait();
            p.land();
        }
        forget_inputs();
        GENERATED_EACH.store(0, Relaxed);
        RUNNING.store(0, Relaxed);
        tracing::info!("frame generation: off; the title's frames are presented as they are");
        return 0;
    }
    match presenting {
        Some(p) => {
            // Another generator or count: FSR's context comes off AMD's swap
            // chain before anything else is shown on it.
            p.pause_fsr_proxy();
            p.anew = true;
            p.earlier = None;
            p.failures = 0;
        }
        None => {
            // Of frames before it was on, and maybe of one long before.
            forget_inputs();
            let Some(made) = Presenting::new(host, swap_chain, window) else {
                give_up(generator, format_args!("no fence"), || None);
                return 0;
            };
            *presenting = Some(made);
            // Without it no picture of ours would ever be shown.
            static PACER: OnceLock<bool> = OnceLock::new();
            let started = *PACER.get_or_init(|| {
                let started = std::thread::Builder::new().name("larp-frame-pacer".into()).spawn(pacer);
                started.map(|_| PACING.store(true, Relaxed)).is_ok()
            });
            if !started {
                *presenting = None;
                give_up(generator, format_args!("no thread to show its pictures"), || None);
                return 0;
            }
        }
    }
    make_passes_ahead(generator, host);
    GENERATED_EACH.store(wanted, Relaxed);
    LATELY.store(u32::MAX, Relaxed);
    RUNNING.store(generator.index() as u32 + 1, Relaxed);
    tracing::info!(
        generated_each = wanted,
        "{} frame generation: on, {wanted} generated to each frame of the title ({}x)",
        generator.name(),
        wanted + 1
    );
    wanted
}

/// The title presents `shown` (a title texture's host copy of `size`)
/// with the planes `over` it, in a window of `window`; `format` is the
/// swap chain's, which fits `shown`. True: its picture is shown by us,
/// after the frames generated before it. False: the caller presents it as
/// it always did (`plain`: it has to, the frame is read back at once), and
/// nothing of ours waits to be shown.
///
/// Pictures of ours are only queued here, for the pacer to show: the title's
/// present never waits for a Present of ours, except where it returns false
/// and a Present of ours is still under way.
#[allow(clippy::too_many_arguments)]
pub(crate) fn present(
    host: &Host,
    swap_chain: &IDXGISwapChain3,
    shown: &crate::resource::HostTexture,
    over: &[Over],
    size: [u32; 2],
    window: [u32; 2],
    format: DXGI_FORMAT,
    plain: bool,
) -> bool {
    if queue_shown(host, swap_chain, shown, over, size, window, format, plain) {
        return true;
    }
    // The caller presents this frame: nothing of ours waits to be shown, so
    // once a Present of ours under way has returned, none comes before the
    // caller's.
    if PACING.load(Relaxed) {
        let locking = Instant::now();
        drop(held(&SHOWING));
        crate::submitzones::present_part(crate::submitzones::PRESENT_LOCK, locking);
    }
    false
}

#[allow(clippy::too_many_arguments)]
fn queue_shown(
    host: &Host,
    swap_chain: &IDXGISwapChain3,
    shown: &crate::resource::HostTexture,
    over: &[Over],
    size: [u32; 2],
    window: [u32; 2],
    format: DXGI_FORMAT,
    plain: bool,
) -> bool {
    // The frame's colour without the interface: this present's texture joins the
    // ring of textures the title presents, and the first copy submitted for it
    // since its last present, if any, is it (`crate::hudless`). Consumed
    // here whether or not this frame is generated: a copy of an earlier
    // frame's composite is never taken for a later one's.
    let hudless = crate::hudless::presented(&shown.texture);
    let target = wanted();
    if target.1 == 0 && generated_each() == 0 {
        // Off, and nothing of ours is left.
        return false;
    }
    // Under AMD's swap chain the title's present presents FSR's frames
    // itself (below): this frame's configuration, preparation and Present
    // are one, with [`SHOWING`] held throughout (taken before
    // [`PRESENTING`], as everywhere), so that the swap chain's generation
    // during that Present sees this frame's inputs.
    let proxy = crate::fsrfg::proxy_on(swap_chain);
    let locking = Instant::now();
    let _showing = proxy.then(|| held(&SHOWING));
    let mut presenting = held(&PRESENTING);
    crate::submitzones::present_part(crate::submitzones::PRESENT_LOCK, locking);
    let _zone = larp_tracy::zone!("frame generation: present");
    let each = switch(&mut presenting, host, swap_chain, (window, format), target);
    if each == 0 {
        return false;
    }
    let generator = target.0;
    let amd_path = proxy && generator == Generator::Fsr;
    let Some(p) = presenting.as_mut() else { return false };
    if p.swap_chain != *swap_chain {
        p.swap_chain = swap_chain.clone();
    }
    // (A frame that steps aside below records no list of ours.)
    p.land();
    // What still waits of the last frame is let go ([`Presenting::catch_up`]).
    p.catch_up(host);
    p.window = (window, format);
    TITLE_FRAMES.fetch_add(1, Relaxed);
    let now = Instant::now();
    if let Some(last) = p.last.replace(now) {
        p.step = now.duration_since(last);
        #[cfg(feature = "diagnostics")]
        if p.step <= Duration::from_millis(100) {
            p.long_interval_reported = false;
        }
        p.interval = next_interval(p.interval, &mut p.recent, p.step);
    }
    p.cadence.arrived(now, p.interval);
    let inputs = held(&SUBMITTED).take();
    // Why this frame is presented as it is, if it is.
    let aside = |p: &mut Presenting, counter: &AtomicU64| {
        counter.fetch_add(1, Relaxed);
        FAILING.store(counts_a_failure(counter), Relaxed);
        generated_to(false);
        p.anew = true;
        p.earlier = None;
        if amd_path {
            // The caller presents it on AMD's swap chain, which then has
            // nothing to generate from.
            p.pause_fsr_proxy();
        }
        false
    };
    if plain {
        return aside(p, &STEPPED_ASIDE);
    }
    let Some(inputs) = inputs else { return aside(p, &NO_INPUTS) };
    let Some(view) = inputs.camera.as_ref().and_then(|camera| View::of(camera, &inputs)) else {
        static SAID: AtomicBool = AtomicBool::new(false);
        if !SAID.swap(true, Relaxed) {
            tracing::warn!(
                camera = ?inputs.camera,
                planes = ?inputs.planes,
                fov = inputs.fov,
                "frame generation: the title's viewport record is not the camera of its upscaler dispatch (no \
                 record, axes not of length one and at right angles, or other planes or field of view); such frames \
                 are presented as they are (said once; counted)"
            );
        }
        return aside(p, &NO_CAMERA);
    };
    {
        static SAID: AtomicBool = AtomicBool::new(false);
        if !SAID.swap(true, Relaxed) {
            tracing::debug!(
                camera = ?inputs.camera,
                render = format_args!("{}x{}", inputs.render[0], inputs.render[1]),
                motion_vectors = format_args!("{}x{} scale {} {}", inputs.vectors_size[0], inputs.vectors_size[1], inputs.vectors_scale[0], inputs.vectors_scale[1]),
                jitter = format_args!("{} {}", inputs.jitter[0], inputs.jitter[1]),
                depth_inverted = inputs.depth_inverted,
                picture = format_args!("{}x{} format {}", size[0], size[1], format.0),
                window = format_args!("{}x{}", window[0], window[1]),
                planes_over = over.len(),
                "frame generation: the first frame with inputs"
            );
        }
    }
    let failed = &FAILED[generator.index()];
    // AMD's swap chain generates from its back buffer, the window's size,
    // with the picture drawn into the part of it its aspect takes.
    let proxy_viewport = if amd_path { crate::planes::aspect_viewport(window) } else { None };
    let (input, rect) = crate::fsrfg::frame_geometry(size, amd_path.then_some(window), proxy_viewport);
    let picture = (input[0], input[1], format.0);
    let wanted = Made {
        generator,
        picture,
        render: inputs.render,
        flags: match generator {
            Generator::Dlss | Generator::Mvfg => 0,
            Generator::Fsr | Generator::Ditto => {
                crate::fsrfg::flags(inputs.depth_inverted, inputs.vectors_jittered, inputs.vectors_at_output, format)
                    // Under AMD's swap chain, its generation on a compute
                    // queue of its own ([`fg_async`]).
                    | if amd_path && fg_async() { crate::fsrfg::ASYNC_WORKLOADS } else { 0 }
            }
        },
    };
    if p.refused == Some(wanted) {
        return aside(p, failed);
    }
    // The colour without the interface is only wanted where the interface is no
    // plane of the present ([`crate::hudless`]); with AMD's swap chain, only
    // where the picture is its back buffer as it is.
    let hudless = if over.is_empty() { hudless } else { None };
    let hudless = hudless.filter(|_| {
        !amd_path || (size == input && proxy_viewport.is_none() && !crate::planes::exposure_active())
    });
    if waits_for_passes(generator, hudless.is_some(), crate::mvfg::being_made) {
        return aside(p, &PASSES_AWAITED);
    }
    let proxy_panels = if amd_path && crate::overlay::shown() {
        crate::overlay::prepare(host, format, window[0], window[1])
    } else {
        None
    };
    // The planes copied below may still be put over the last frame's
    // pictures by AMD's swap chain.
    if amd_path && let Err(result) = crate::fsrfg::finish_interface(proxy_panels.as_ref()) {
        give_up_proxy(p, format_args!("the last frame's interface could not be waited for (FidelityFX {result})"));
        return aside(p, failed);
    }
    let count = if amd_path { 0 } else { each as usize };
    let Some(pictures) = p.pictures_for(size, format, count, over, hudless.as_ref().filter(|_| amd_path)) else {
        give_up(
            generator,
            format_args!("no textures for the generated frames"),
            || None,
        );
        return aside(p, failed);
    };
    let mut feature = p.feature.clone().filter(|f| f.made_for == wanted);
    if amd_path && feature.is_none() {
        // The context before goes off AMD's swap chain before another goes on.
        p.pause_fsr_proxy();
    }
    let proxy_rect_changed = amd_path && p.proxy_rect != Some(rect);
    // A cut the title does not mark as one (a camera jump) resets too.
    let cut = p
        .earlier
        .as_ref()
        .is_some_and(|earlier| camera_cut(view.axes(), view.fov, earlier.axes(), earlier.fov, p.moving));
    if cut {
        CUTS.fetch_add(1, Relaxed);
        static SAID: AtomicBool = AtomicBool::new(false);
        if !SAID.swap(true, Relaxed) {
            tracing::info!(
                "frame generation: a camera jump the title did not mark; the generation starts anew (said once; counted in the report)"
            );
        }
    }
    let reset = p.anew
        || inputs.reset
        || p.earlier.is_none()
        || proxy_rect_changed
        || first_of_context(generator, feature.is_some())
        || cut;
    let earlier = p.earlier.unwrap_or(view);
    let mut made = None;
    // Why the generation failed, if it did.
    let mut failure: Option<String> = None;
    let mut eval_invalid_param = false;
    let swap_chain = p.swap_chain.as_raw();
    let frame_ms = p.step.as_secs_f32() * 1000.0;
    let proxy_hudless = pictures.proxy_hudless.get(p.proxy_turn % 2).filter(|_| hudless.is_some());
    p.proxy_turn += 1;
    // What FSR's generation is given.
    let [right, up, forward, position] = view.axes();
    let fsr_frame = || crate::fsrfg::Frame {
        swap_chain,
        depth: &inputs.copies.depth,
        vectors: &inputs.copies.vectors,
        picture: &pictures.kept,
        output: pictures.generated.first(),
        rect,
        format,
        proxy: amd_path,
        allow_async: amd_path && fg_async(),
        render: inputs.render,
        jitter: inputs.jitter,
        vectors_scale: inputs.vectors_scale,
        planes: inputs.planes,
        fov: inputs.fov,
        frame_ms,
        reset,
        position,
        up,
        right,
        forward,
        hudless: proxy_hudless.or(hudless.as_ref()),
    };
    // FSR's generation on a compute queue of frame generation's own
    // ([`fg_async`]; one generated frame, where the layer generates): the
    // list below copies its inputs and leaves our textures in its states,
    // and a compute list behind it generates ([`Presenting::run_compute`]).
    let asynced = !amd_path && !reset && generator == Generator::Fsr && each == 1 && p.compute_queue.is_some() && fg_async();
    // Whether pictures between the frame before and this one are generated: not where the generation starts anew. AMD's
    // generator then copies the frame's own picture (`ffx_frameinterpolation.h`), and the layer's writes none: shown,
    // they would be that picture again and again, counted as generated. The frame's own is shown alone.
    let mut between = !(reset && matches!(generator, Generator::Fsr | Generator::Mvfg | Generator::Ditto));
    let ran = p.run(host, CARD_KEPT, |list, zones| {
        if feature.is_none() {
            made = Some(make_feature(list, wanted).map(Arc::new));
            feature = made.clone().flatten();
        }
        // SAFETY: an open list of ours; the title's textures, read where
        // the layouts they have hold a copy's read or bracketed to where
        // one does (`crate::barriers::bracket`); our pictures and copies in
        // their states of rest, which they are left in.
        unsafe {
            let (mut read, mut unread) = crate::barriers::bracket(shown, crate::barriers::ACCESS_COPY_SOURCE);
            for plane in over {
                let (there, from) = crate::barriers::bracket(plane.0, crate::barriers::ACCESS_COPY_SOURCE);
                read.extend(there);
                unread.extend(from);
            }
            crate::barriers::record_textures(list, &read);
            list.ResourceBarrier(&[transition(&pictures.kept, PICTURE_REST, D3D12_RESOURCE_STATE_COPY_DEST)]);
            list.CopyResource(&pictures.kept, &shown.texture);
            for ((ours, _), plane) in pictures.over.iter().zip(over) {
                list.ResourceBarrier(&[transition(ours, OVER_REST, D3D12_RESOURCE_STATE_COPY_DEST)]);
                list.CopyResource(ours, &plane.0.texture);
                list.ResourceBarrier(&[transition(ours, D3D12_RESOURCE_STATE_COPY_DEST, OVER_REST)]);
            }
            crate::barriers::record_textures(list, &unread);
            list.ResourceBarrier(&[transition(
                &pictures.kept,
                D3D12_RESOURCE_STATE_COPY_DEST,
                D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE,
            )]);
            if let Some(feature) = &feature {
                let to_write: Vec<_> = pictures
                    .generated
                    .iter()
                    .map(|g| transition(g, PICTURE_REST, D3D12_RESOURCE_STATE_UNORDERED_ACCESS))
                    .collect();
                if !to_write.is_empty() {
                    list.ResourceBarrier(&to_write);
                }
                // The colour without the interface, read by the evaluation
                // (ours, a copy's destination at rest); under AMD's swap
                // chain, which reads it after the title's Present, our copy
                // of it (at rest where it is read).
                if let (Some(source), Some(copy)) = (&hudless, proxy_hudless) {
                    list.ResourceBarrier(&[
                        transition(source, D3D12_RESOURCE_STATE_COPY_DEST, D3D12_RESOURCE_STATE_COPY_SOURCE),
                        transition(copy, D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE, D3D12_RESOURCE_STATE_COPY_DEST),
                    ]);
                    list.CopyResource(copy, source);
                    list.ResourceBarrier(&[
                        transition(source, D3D12_RESOURCE_STATE_COPY_SOURCE, D3D12_RESOURCE_STATE_COPY_DEST),
                        transition(copy, D3D12_RESOURCE_STATE_COPY_DEST, D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE),
                    ]);
                } else if let Some(hudless) = &hudless {
                    list.ResourceBarrier(&[transition(
                        hudless,
                        D3D12_RESOURCE_STATE_COPY_DEST,
                        D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE,
                    )]);
                }
                zones.mark(list, feature.made_for.generator.card_name());
                match &feature.of {
                    Of::Fsr(_) if asynced => {}
                    Of::Ngx(ngx) => {
                        let evaluation = Evaluation {
                            feature: ngx,
                            pictures: &pictures,
                            inputs: &inputs,
                            view: &view,
                            clip_to_earlier: single(&view.clip_to_clip_of(&earlier)),
                            earlier_to_clip: single(&earlier.clip_to_clip_of(&view)),
                            reset,
                            count: each,
                            hudless: hudless.as_ref(),
                        };
                        for index in 1..=each {
                            let result = evaluate(list, &evaluation, index);
                            if !succeeded(result) {
                                eval_invalid_param = result == NGX_INVALID_PARAMETER;
                                failure = Some(evaluation_failure(result));
                                break;
                            }
                        }
                    }
                    Of::Fsr(context) => {
                        let of = if context.library() == crate::ffx::Library::Ditto { Generator::Ditto } else { Generator::Fsr };
                        let bare = hudless.as_ref().filter(|h| {
                            generates_from_bare(of, crate::mvfg::interface_ready, || same_picture(h, &pictures.kept))
                        });
                        let frame = crate::fsrfg::Frame { picture: bare.unwrap_or(&pictures.kept), ..fsr_frame() };
                        failure = context.generate(list, &frame).err();
                        if let (None, Some(bare)) = (&failure, bare) {
                            let generated = &pictures.generated[..1];
                            if let Err(why) = crate::mvfg::interface(list, &pictures.kept, bare, generated, size, format) {
                                static SAID: AtomicBool = AtomicBool::new(false);
                                if !SAID.swap(true, Relaxed) {
                                    tracing::warn!("DittoSR frame generation: the interface not put back ({why})");
                                }
                            }
                        }
                    }
                    Of::Mvfg(context) => {
                        let bare = hudless.as_ref().filter(|h| {
                            generates_from_bare(Generator::Mvfg, crate::mvfg::interface_ready, || same_picture(h, &pictures.kept))
                        });
                        let frame = crate::mvfg::Frame {
                            depth: &inputs.copies.depth,
                            vectors: &inputs.copies.vectors,
                            picture: bare.unwrap_or(&pictures.kept),
                            outputs: &pictures.generated,
                            size,
                            format,
                            render: inputs.vectors_size,
                            vectors_scale: inputs.vectors_scale,
                            jitter: inputs.jitter,
                            camera: (!reset).then(|| view.since(&earlier)),
                            planes: inputs.planes,
                            depth_inverted: inputs.depth_inverted,
                            reset,
                            bare: bare.is_some(),
                        };
                        match context.generate(list, &frame) {
                            Ok(made) => between = made,
                            Err(why) => failure = Some(why),
                        }
                        if let (None, Some(bare)) = (&failure, bare.filter(|_| between)) {
                            let generated = &pictures.generated[..pictures.generated.len().min(crate::mvfg::MOST as usize)];
                            if let Err(why) = crate::mvfg::interface(list, &pictures.kept, bare, generated, size, format) {
                                static SAID: AtomicBool = AtomicBool::new(false);
                                if !SAID.swap(true, Relaxed) {
                                    tracing::warn!("MVFG frame generation: the interface not put back ({why})");
                                }
                            }
                        }
                    }
                }
                // (On the compute queue, these follow the generation, in the
                // next list of ours: [`After`].)
                if !asynced {
                    let to_show: Vec<_> = pictures
                        .generated
                        .iter()
                        .map(|g| transition(g, D3D12_RESOURCE_STATE_UNORDERED_ACCESS, PICTURE_REST))
                        .collect();
                    if !to_show.is_empty() {
                        list.ResourceBarrier(&to_show);
                    }
                    if proxy_hudless.is_none()
                        && let Some(hudless) = &hudless
                    {
                        list.ResourceBarrier(&[transition(
                            hudless,
                            D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE,
                            D3D12_RESOURCE_STATE_COPY_DEST,
                        )]);
                    }
                }
            }
            if !(asynced && feature.is_some()) {
                list.ResourceBarrier(&[transition(&pictures.kept, D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE, PICTURE_REST)]);
            }
        }
    });
    // The generation itself, recorded into a compute list and sent to our
    // compute queue behind a wait for the list above.
    let mut batch = None;
    if asynced
        && ran
        && let Some(feature) = &feature
        && let Of::Fsr(context) = &feature.of
    {
        let after = After { pictures: pictures.clone(), hudless: hudless.clone() };
        let inputs_value = p.sent;
        match p.run_compute(host, inputs_value, |list| context.generate(list, &fsr_frame())) {
            Ok(value) => {
                let step = p.interval / (each + 1) * each;
                batch = Some(Batch {
                    value,
                    at: now,
                    due: now + async_latest(step),
                    step,
                    each,
                    after,
                    keep: Box::new((pictures.clone(), inputs.copies.clone(), feature.clone(), hudless.clone())),
                });
            }
            Err(why) => {
                // The list above left our textures in the generation's
                // states; this frame is presented as it is, and the next
                // ones are generated on the graphics queue.
                tracing::warn!("frame generation: FSR's generation could not go to its own compute queue ({why}); it stays on the graphics queue");
                p.after = Some(after);
                if let Some(queue) = p.compute_queue.take() {
                    let lists = std::mem::take(&mut p.compute_lists);
                    // Kept until our next list has run (a list that went
                    // to the queue before a failed signal is done by then
                    // or the device is lost).
                    p.retiring.push((p.sent + 1, Box::new((queue, lists))));
                }
                failure = Some(why);
            }
        }
    }
    // What the list names, until it has run.
    p.retire(Box::new((pictures.clone(), inputs.copies.clone(), feature.clone(), hudless.clone())));
    match made {
        Some(Some(new)) => {
            if let Some(old) = p.feature.replace(new) {
                p.retire(Box::new(old));
            }
        }
        // A context for AMD's swap chain that could not be made: the layer
        // generates from the next frame on, as without it.
        Some(None) if amd_path => give_up_proxy(p, format_args!("no frame generation context for it")),
        Some(None) => p.refused = Some(wanted),
        None => {}
    }
    if !ran {
        // Nothing of ours ran: the caller's copy shows the frame.
        give_up(
            generator,
            format_args!("a list of ours did not run"),
            || None,
        );
        return aside(p, failed);
    }
    if amd_path && (feature.is_none() || failure.is_some()) {
        // The caller presents the frame as it is (`aside` takes the context
        // off the swap chain); after failures in a row, the layer generates.
        if let Some(why) = failure {
            p.failures += 1;
            if gives_up(p.failures) {
                p.failures = 0;
                give_up_proxy(p, format_args!("{}", failures_in_a_row(&why)));
            }
        }
        return aside(p, failed);
    }
    if feature.is_none() || failure.is_some() {
        failed.fetch_add(1, Relaxed);
        if let Some(why) = failure {
            if eval_invalid_param {
                warn_if_dlss_version_mismatch();
            }
            static SAID: [AtomicBool; 4] = [const { AtomicBool::new(false) }; 4];
            if !SAID[generator.index()].swap(true, Relaxed) {
                tracing::error!(
                    "{} frame generation: {why}; the frame is presented as it is (said once; counted)",
                    generator.name()
                );
            }
            p.failures += 1;
            if gives_up(p.failures) {
                give_up(
                    generator,
                    format_args!("{}", failures_in_a_row(&why)),
                    || {
                        to_try(
                            generator,
                            crate::dlss::model_folder().is_some(),
                            dlssg_version,
                        )
                    },
                );
            }
        }
        FAILING.store(true, Relaxed);
        generated_to(false);
        // The title's picture is in ours: shown from there, once, by the
        // pacer, at once.
        p.anew = true;
        p.earlier = None;
        p.waiting.push_back((Instant::now(), Shown::Kept));
        drop(presenting);
        WAITING.notify_one();
        return true;
    }
    p.failures = 0;
    p.anew = false;
    p.moving = match p.earlier {
        Some(earlier) if !cut => {
            let (now, before) = (view.axes()[3], earlier.axes()[3]);
            [0, 1, 2].map(|j| now[j] - before[j])
        }
        _ => [0.0; 3],
    };
    p.earlier = Some(view);
    RESETS.fetch_add(u64::from(reset), Relaxed);
    generated_to(between);
    if between {
        GENERATED[generator.index()].fetch_add(u64::from(each), Relaxed);
        crate::host::frames_generated();
    }
    if amd_path {
        PROXY_GENERATED.fetch_add(if between { u64::from(each) } else { 0 }, Relaxed);
        // The title's picture into the swap chain's buffer and presented,
        // here, under [`SHOWING`]: during that Present AMD's swap chain
        // generates the frame before it, and shows both at its own times
        // with the interface over each.
        let ui = crate::fsrfg::PresentUi {
            planes: pictures.over.clone(),
            panels: proxy_panels,
            size: window,
            format,
            viewport: proxy_viewport,
        };
        let Some(chain) = p.show(host, Shown::Kept, Some(ui)) else {
            return aside(p, failed);
        };
        if proxy_rect_changed {
            tracing::info!(picture = ?size, back_buffer = ?input, ?rect, "FSR frame generation: AMD's swap chain's input");
        }
        p.proxy_rect = Some(rect);
        drop(presenting);
        present_on(host, &chain);
        return true;
    }
    if let Some(batch) = batch {
        // The pictures later, behind a wait for the generation: the
        // pacer's ([`Presenting::send_async`]).
        ASYNC_SENT.store(0, Relaxed);
        ASYNC_REACHED.store(false, Relaxed);
        ASYNC_WANT.store(ASYNC_LISTS, Relaxed);
        // What it reads is not copied into again until the title's next
        // present: neither the colour without the interface nor this
        // frame's copies of depth and motion vectors ([`input_copies`]).
        crate::hudless::held_by_generation(hudless.as_ref());
        COPIES_READ.store(Arc::as_ptr(&inputs.copies) as usize, Relaxed);
        p.batch = Some(batch);
        drop(presenting);
        WAITING.notify_one();
        return true;
    }
    if !between {
        // At the time the first generated picture would have, so it follows the last frame's as evenly.
        let at = if pace_from_made() { p.cadence.plan(each).map_or(now, |plan| plan.first) } else { now };
        p.waiting.push_back((at, Shown::Kept));
        drop(presenting);
        WAITING.notify_one();
        return true;
    }
    // The first generated frame, the others and the title's own, at the times of the frame's schedule while the title's
    // presents keep a beat; else the first now (the pacer shows it, once the card has made it where the steps start from
    // that) and the rest at even steps of its frame time.
    let plan = if pace_from_made() { p.cadence.plan(each) } else { None };
    let (first, step) = plan.map_or((now, p.interval / (each + 1)), |plan| (plan.first, plan.step));
    for k in 0..each {
        p.waiting.push_back((first + step * k, Shown::Generated(k as usize)));
    }
    p.waiting.push_back((first + step * each, Shown::Kept));
    // The steps start when the card has made that picture (`pacer`).
    p.anchor = pace_from_made().then_some(Anchor { value: p.sent, present: now, plan });
    drop(presenting);
    WAITING.notify_one();
    true
}

/// The swap chain's buffers are about to be made again: nothing of ours
/// waits to be shown, and no list of ours that names a buffer still runs.
pub(crate) fn before_resize() {
    let _showing = held(&SHOWING);
    let mut presenting = held(&PRESENTING);
    let Some(p) = presenting.as_mut() else { return };
    p.drop_waiting();
    // AMD's swap chain has shown all it was given before its buffers go.
    p.pause_fsr_proxy();
    p.anew = true;
    p.earlier = None;
    p.wait();
}

/// The swap chain is about to go with its window and it is AMD's
/// (`crate::fsrfg::release_proxy` follows): the presenting side goes with
/// it, FSR's context first (AMD's shutdown order: the frame generation
/// context before the swap chain's), and frame generation is taken up
/// again on the next swap chain, at the title's next present.
pub(crate) fn swap_chain_gone() {
    let _showing = held(&SHOWING);
    let mut presenting = held(&PRESENTING);
    if let Some(mut p) = presenting.take() {
        p.drop_waiting();
        p.pause_fsr_proxy();
        p.wait();
        p.land();
    }
    GENERATED_EACH.store(0, Relaxed);
    RUNNING.store(0, Relaxed);
}

/// AMD's swap chain is given up for FSR's frame generation (said once):
/// FSR's context comes off it, and from the next frame on the layer
/// generates, shows and paces the frames, presenting them through it as it
/// would through its own swap chain.
fn give_up_proxy(p: &mut Presenting, why: std::fmt::Arguments) {
    p.pause_fsr_proxy();
    p.proxy_rect = None;
    crate::fsrfg::give_up_proxy(why);
}

/// Whether the steps between shown pictures start when the card has made
/// the first generated one (`LARP_FG_PACE_MADE`, on unless an off word turns
/// it off) or at the title's present, as before.
fn pace_from_made() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| pace_from_made_value(std::env::var_os("LARP_FG_PACE_MADE").as_deref()))
}

/// [`pace_from_made`] of a value already read.
fn pace_from_made_value(value: Option<&std::ffi::OsStr>) -> bool {
    larp_core::switch::asked_in("LARP_FG_PACE_MADE", value).unwrap_or(true)
}

#[cfg(test)]
#[test]
fn pacing_from_the_made_picture_is_on_until_an_off_word_turns_it_off() {
    let on = |value: Option<&str>| pace_from_made_value(value.map(std::ffi::OsStr::new));
    assert!(on(None), "unset");
    assert!(on(Some("")), "empty keeps the default");
    assert!(on(Some("sometimes")), "no switch word keeps the default");
    assert!(on(Some("1")));
    for off in ["0", "0 ", "off", "False", "no", "\"0\""] {
        assert!(!on(Some(off)), "{off:?} turns it off");
    }
}

/// How far [`pacer`] moves the pictures that wait once the first generated
/// one is made `took` after the title's present, or once it has waited
/// `took` for it, at `step` between shown pictures: by `took`, at most half
/// a step.
///
/// Made within half a step, the card's queue is shallow: the pictures move
/// by the time it took, so each follows the one before by a whole step.
/// Past half a step the queue is deep (GPU-bound): the card makes that
/// picture behind a frame or more of work. Moved by that much (up to
/// `anchor_wait_cap`, a step less a margin), the title's own picture
/// (`Kept`) came as little as a millisecond before the next frame's first
/// one whenever that one was made sooner, the two in one refresh. Moved by
/// half a step at most, the pictures keep their whole steps while the queue
/// stays deep, and `Kept` stays at least half a step ahead of the next
/// frame's first picture whatever either frame's wait.
pub(crate) fn made_shift(took: Duration, step: Duration) -> Duration {
    took.min(step / 2)
}

/// The frame interval the pictures of the next frame are spaced by, after a
/// title step of `step` ([`clamp_step`]): half the last interval and half the
/// middle of the last three steps (`recent`). One long frame (a hitch) never
/// reaches it: fed the step itself, a 100 ms one at an 80 cap made the next
/// three frames' steps 28, 17 and 12 ms, past the next present, and the
/// title's own pictures were let go, half-rate frames after every hitch. A
/// real slowdown (two long steps) is taken a frame later; a shorter step is
/// taken at once (a too-long interval lets the title's picture pass the next
/// present, a short one only shows it early); steps that alternate give the
/// same as before. The first step measured sets it, with no 33 ms guess to
/// work off.
pub(crate) fn next_interval(interval: Duration, recent: &mut Option<[Duration; 3]>, step: Duration) -> Duration {
    let step = clamp_step(step);
    let Some(steps) = recent.as_mut() else {
        *recent = Some([step; 3]);
        return step;
    };
    steps.rotate_left(1);
    steps[2] = step;
    let mut sorted = *steps;
    sorted.sort_unstable();
    (interval + sorted[1].min(step)) / 2
}

/// Clamps a measured title frame step before smoothing into `Presenting::interval`.
fn clamp_step(step: Duration) -> Duration {
    step.clamp(Duration::from_millis(4), Duration::from_millis(160))
}

/// Maximum fence-wait / schedule-shift budget for `pacer()`'s anchor.
///
/// `present()` queues `Shown::Kept` at `interval * each / (each + 1)` after the
/// title's present, and `pacer()` adds the anchor shift to every waiting entry.
/// Capping the shift at `interval / (each + 1)` minus a small margin keeps
/// `Kept` strictly ahead of the next title present at 2x, 3x, and 4x.
fn anchor_wait_cap(interval: Duration, each: u32) -> Duration {
    let slot = interval / (each.max(1) + 1);
    let margin = Duration::from_millis(1).min(slot / 4);
    slot.saturating_sub(margin)
}

/// What frame generation showed ([`Presenting::show`]), for a line every 5 s (release builds
/// too): how even the pictures reach the screen with frame generation on, which the title's
/// present times (the host's line) do not say. Kept in [`Presenting`], under the lock both
/// showing paths already hold: no lock of its own.
struct ShownMeter {
    since: Instant,
    last: Option<Instant>,
    /// Microseconds from the picture shown before, ending on a generated picture / on the
    /// title's own. Kept apart: short steps into one kind and long into the other are the
    /// uneven pacing players see (#1479, #607), which one list of all steps hides.
    into_generated: Vec<u32>,
    into_kept: Vec<u32>,
    skipped: u64,
    /// Microseconds from the title's present until the card had made the first generated
    /// picture ([`pacer`]'s anchor), and how many waits for it ended at half a step instead
    /// ([`made_shift`]).
    made_after: Vec<u32>,
    capped: u32,
    /// With the card's time summed (`LARP_CARD_TIMES`): where each picture
    /// put into the window ended on the card's clock, and whether it was a
    /// generated one ([`Presenting::land`]). The steps between them are how
    /// evenly the pictures reached the window on the card, which the times
    /// on our side above guess at only (a wait at the cap counts its
    /// picture as shown at the cap).
    on_card: Vec<(u64, bool)>,
}

impl ShownMeter {
    const EVERY: Duration = Duration::from_secs(5);

    fn new() -> Self {
        ShownMeter {
            since: Instant::now(),
            last: None,
            into_generated: Vec::new(),
            into_kept: Vec::new(),
            skipped: 0,
            made_after: Vec::new(),
            capped: 0,
            on_card: Vec::new(),
        }
    }

    /// The list that put `shown` into the window ended at `end` on the
    /// card's clock (the graphics queue's).
    fn on_card(&mut self, shown: Shown, end: u64) {
        self.on_card.push((end, matches!(shown, Shown::Generated(_))));
    }

    /// The steps between the pictures put into the window, on the card's
    /// clock at `hz`: their median, 95th percentile, median into a generated
    /// one and into the title's, and how many were under a quarter of the
    /// average step (two pictures reaching the window almost together; the
    /// median would hide them when every other step is one). None with fewer
    /// than two.
    fn on_card_summary(&mut self, hz: u64) -> Option<String> {
        if self.on_card.len() < 2 || hz == 0 {
            return None;
        }
        let us = |ticks: u64| (u128::from(ticks) * 1_000_000 / u128::from(hz)).min(u128::from(u32::MAX)) as u32;
        let (mut all, mut into_gen, mut into_kept) = (Vec::new(), Vec::new(), Vec::new());
        for pair in self.on_card.windows(2) {
            let ((before, _), (end, generated)) = (pair[0], pair[1]);
            let step = us(end.saturating_sub(before));
            all.push(step);
            if generated { into_gen.push(step) } else { into_kept.push(step) }
        }
        let average = all.iter().map(|&u| f64::from(u)).sum::<f64>() / all.len() as f64;
        let short = all.iter().filter(|&&u| f64::from(u) < average / 4.0).count();
        let median = percentile(&mut all, 0.5);
        Some(format!(
            "; on the card's clock, {} pictures into the window: between them median {median:.1} ms, 95th percentile {:.1}, \
             median into a generated one {:.1} ms, into the title's {:.1} ms, {short} of {} steps under a quarter of the average",
            self.on_card.len(),
            percentile(&mut all, 0.95),
            percentile(&mut into_gen, 0.5),
            percentile(&mut into_kept, 0.5),
            all.len()
        ))
    }

    /// [`pacer`]'s wait for the first generated picture, from the title's present, ended after
    /// `took`: made, or at half a step ([`made_shift`]) or its time ([`crate::fgpace::Plan`]).
    /// The picture is counted when it is shown, as any other: after this, so when it was made
    /// or later.
    fn waited(&mut self, made: bool, took: Duration) {
        if made {
            self.made_after.push(took.as_micros().min(u128::from(u32::MAX)) as u32);
        } else {
            self.capped += 1;
        }
    }

    /// One picture shown at `now`, after `skipped` that were late and left out.
    fn shown(&mut self, shown: Shown, skipped: u64, now: Instant) {
        self.skipped += skipped;
        if let Some(before) = self.last.replace(now) {
            // A made time can fall before a late picture counted at its call: no panic, 0.
            let us = now.saturating_duration_since(before).as_micros().min(u128::from(u32::MAX)) as u32;
            match shown {
                Shown::Generated(_) => self.into_generated.push(us),
                Shown::Kept => self.into_kept.push(us),
            }
        }
        if now.duration_since(self.since) >= Self::EVERY {
            if let Some(line) = self.summary(now.duration_since(self.since)) {
                tracing::info!("{line}");
            }
            self.since = now;
            self.into_generated.clear();
            self.into_kept.clear();
            self.skipped = 0;
            self.made_after.clear();
            self.capped = 0;
            // The last one is the first step's start in the next line.
            let last = self.on_card.last().copied();
            self.on_card.clear();
            self.on_card.extend(last);
        }
    }

    /// The line for what was counted over `over`; none when nothing generated was shown.
    fn summary(&mut self, over: Duration) -> Option<String> {
        if self.into_generated.is_empty() {
            return None;
        }
        let (g, k) = (self.into_generated.len(), self.into_kept.len());
        let shown = (g + k) as f64 / over.as_secs_f64().max(1e-3);
        let gen_median = percentile(&mut self.into_generated, 0.5);
        let kept_median = percentile(&mut self.into_kept, 0.5);
        let mut all: Vec<u32> = self.into_generated.iter().chain(&self.into_kept).copied().collect();
        let (median, p95, p99, longest) =
            (percentile(&mut all, 0.5), percentile(&mut all, 0.95), percentile(&mut all, 0.99), percentile(&mut all, 1.0));
        let waits = self.made_after.len() as u32 + self.capped;
        let made = if waits == 0 {
            String::new()
        } else if self.made_after.is_empty() {
            // No wait completed within the cap, so there is no completion to
            // median: reporting the empty percentile's 0 would read as the
            // fastest window instead of the most capped one.
            format!(
                "; no first generated picture was made within the cap: {} of {waits} waits for it ended at the cap, \
                 so there is no completion median",
                self.capped
            )
        } else {
            format!(
                "; the first generated picture made {:.1} ms after the title's present (median of {} completed waits), {} of {waits} waits for it \
                 ended at half a step, not made by then",
                percentile(&mut self.made_after, 0.5),
                self.made_after.len(),
                self.capped
            )
        };
        let hz = crate::host::host_if_initialized()
            .and_then(|h| h.queue_clock(crate::queues::GRAPHICS))
            .map_or(0, |(_, hz)| hz);
        let card = self.on_card_summary(hz).unwrap_or_default();
        Some(format!(
            "frame generation shown: {shown:.1} pictures/s ({g} generated, {k} the title's, {} late and left out); \
             between shown pictures median {median:.1} ms, 95th percentile {p95:.1}, 99th {p99:.1}, longest {longest:.1}; \
             median into a generated one {gen_median:.1} ms, into the title's {kept_median:.1} ms{made}{card}",
            self.skipped
        ))
    }
}

/// The `share` (0..=1) percentile of `v` in ms, in O(n) (`select_nth_unstable`, no sort);
/// reorders `v`. 0 for none.
fn percentile(v: &mut [u32], share: f64) -> f64 {
    if v.is_empty() {
        return 0.0;
    }
    let at = ((v.len() - 1) as f64 * share.clamp(0.0, 1.0)).round() as usize;
    f64::from(*v.select_nth_unstable(at).1) / 1e3
}

#[cfg(test)]
#[test]
fn shown_meter_tells_uneven_pacing_from_even() {
    let t = Instant::now();
    let ms = |n: u64| Duration::from_millis(n);
    // Even 2x at 40 fps shown: 12.5 ms each way.
    let mut even = ShownMeter::new();
    even.since = t;
    let mut at = t;
    for i in 0..40 {
        at += Duration::from_micros(12_500);
        even.shown(if i % 2 == 0 { Shown::Generated(0) } else { Shown::Kept }, 0, at);
    }
    let line = even.summary(ms(500)).unwrap();
    assert!(line.contains("median into a generated one 12.5 ms, into the title's 12.5 ms"), "{line}");
    // The #1479 pattern: the generated picture 2 ms after the title's, then 23 ms to the next.
    let mut uneven = ShownMeter::new();
    uneven.since = t;
    let mut at = t;
    for _ in 0..20 {
        at += ms(23);
        uneven.shown(Shown::Kept, 0, at);
        at += ms(2);
        uneven.shown(Shown::Generated(0), 0, at);
    }
    let line = uneven.summary(ms(500)).unwrap();
    assert!(line.contains("median into a generated one 2.0 ms, into the title's 23.0 ms"), "{line}");
    // FSR 2x, title frames 30 ms apart, the generated picture made 14 ms after the present and
    // shown then: the steps are 15 and 15 ms.
    let mut made = ShownMeter::new();
    made.since = t;
    let mut present = t;
    for _ in 0..20 {
        made.waited(true, ms(14));
        made.shown(Shown::Generated(0), 0, present + ms(14));
        made.shown(Shown::Kept, 0, present + ms(29));
        present += ms(30);
    }
    let line = made.summary(ms(600)).unwrap();
    assert!(line.contains("median into a generated one 15.0 ms, into the title's 15.0 ms"), "{line}");
    assert!(line.contains("made 14.0 ms after the title's present (median of 20 completed waits), 0 of 20 waits"), "{line}");
    // Every wait ended at the cap: no completed wait behind a median, so the
    // line says there is none instead of reporting 0.0 ms for it.
    let mut all_capped = ShownMeter::new();
    all_capped.since = t;
    let mut at = t;
    all_capped.shown(Shown::Kept, 0, at);
    for _ in 0..2 {
        all_capped.waited(false, ms(24));
        all_capped.shown(Shown::Generated(0), 0, at + ms(24));
        at += ms(50);
        all_capped.shown(Shown::Kept, 0, at);
    }
    let line = all_capped.summary(ms(100)).unwrap();
    assert!(line.contains("no completion median"), "{line}");
    assert!(line.contains("2 of 2 waits for it ended at the cap"), "{line}");
    assert!(!line.contains("made 0.0 ms"), "{line}");
    // One completion behind the median, one wait at the cap: the line names both counts.
    let mut mixed = ShownMeter::new();
    mixed.since = t;
    mixed.shown(Shown::Kept, 0, t);
    mixed.waited(true, ms(14));
    mixed.shown(Shown::Generated(0), 0, t + ms(14));
    mixed.waited(false, ms(24));
    mixed.shown(Shown::Generated(0), 0, t + ms(74));
    // A picture waited for but let go before it was shown is in no count of shown ones.
    assert_eq!(mixed.into_generated.len(), 2);
    mixed.shown(Shown::Kept, 0, t + ms(100));
    let line = mixed.summary(ms(100)).unwrap();
    assert!(line.contains("made 14.0 ms after the title's present (median of 1 completed waits), 1 of 2 waits"), "{line}");
    // Nothing generated: no line.
    let mut off = ShownMeter::new();
    off.shown(Shown::Kept, 0, t + ms(16));
    off.shown(Shown::Kept, 0, t + ms(33));
    assert!(off.summary(ms(33)).is_none());
    // Percentiles without sorting.
    let mut v = vec![5000, 1000, 3000, 2000, 4000];
    assert_eq!(percentile(&mut v, 0.0), 1.0);
    assert_eq!(percentile(&mut v, 0.5), 3.0);
    assert_eq!(percentile(&mut v, 1.0), 5.0);
}

/// Presents a picture of ours on `swap_chain`, under [`SHOWING`] and not
/// under [`PRESENTING`].
fn present_on(host: &Host, swap_chain: &IDXGISwapChain3) {
    let _zone = larp_tracy::zone!("frame generation: swap chain Present");
    // Serialize Present against concurrent GRAPHICS queue submissions
    // (`Host::graphics_queue_lock`) to avoid driver-internal queue races
    // (`nvwgf2umx.dll` crash #4785 / #2568).
    let called = Instant::now();
    crate::submitzones::present_called(called);
    let took = crate::host::presented(host.present_swap_chain(swap_chain));
    let part = if ON_PACER.with(std::cell::Cell::get) {
        crate::submitzones::PRESENT_PACER
    } else {
        crate::submitzones::PRESENT_SWAP
    };
    crate::submitzones::present_part(part, called);
    // Only a present the swap chain took is counted (#5120).
    if took {
        PRESENTED.fetch_add(1, Relaxed);
    }
}

/// Before a picture's time, the pacer waits on [`WAITING`] up to this much
/// short of it, and the rest without the lock ([`sleep_until`]): Windows
/// rounds a condition variable's time-out up to whole milliseconds, and a
/// step between pictures shown 120 a second is 8.3 ms.
const COARSE: Duration = Duration::from_millis(2);

/// The last stretch [`sleep_until`] spins instead of sleeping: about what a
/// high-resolution timer's sleep can overshoot by.
const SPIN: Duration = Duration::from_micros(500);

/// How often the pacer looks whether the card has made the first generated
/// picture ([`Presenting::anchor`]).
const ANCHOR_POLL: Duration = Duration::from_micros(250);

/// Sleeps until `at`: a high-resolution sleep (Rust's on Windows waits on a
/// high-resolution waitable timer) to [`SPIN`] short of it, then yields until
/// it has passed.
fn sleep_until(at: Instant) {
    let left = at.saturating_duration_since(Instant::now());
    if left > SPIN {
        std::thread::sleep(left - SPIN);
    }
    while Instant::now() < at {
        std::hint::spin_loop();
        std::thread::yield_now();
    }
}

/// What the pacer does before the picture due at `at`, `now`: wait on
/// [`WAITING`] for this long (it may be told sooner), or sleep the last
/// stretch without the lock ([`sleep_until`]).
#[derive(Debug, PartialEq)]
enum Before {
    Wait(Duration),
    SleepUntil,
}

fn before(at: Instant, now: Instant) -> Before {
    let left = at.saturating_duration_since(now);
    if left > COARSE { Before::Wait(left - COARSE) } else { Before::SleepUntil }
}

#[cfg(test)]
#[test]
fn the_pacer_waits_coarsely_then_sleeps_the_last_stretch_without_the_lock() {
    let t = Instant::now();
    let ms = |n: u64| Duration::from_millis(n);
    assert_eq!(before(t + ms(8), t), Before::Wait(ms(6)));
    assert_eq!(before(t + ms(2), t), Before::SleepUntil);
    assert_eq!(before(t + Duration::from_micros(300), t), Before::SleepUntil);
    // A time already passed sleeps nothing.
    let started = Instant::now();
    sleep_until(t);
    assert!(started.elapsed() < ms(50));
    // And a near one is not left early.
    let at = Instant::now() + ms(3);
    sleep_until(at);
    assert!(Instant::now() >= at);
}

thread_local! {
    /// Whether this thread is the pacer's (its Present calls are counted
    /// apart: `crate::submitzones::PRESENT_PACER`).
    static ON_PACER: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// The thread that shows the pictures that wait, each at its time; the only
/// one that presents pictures of ours.
fn pacer() {
    ON_PACER.with(|p| p.set(true));
    crate::host::frame_thread();
    // It sleeps nearly all the time; when a picture is due it must run at
    // once (AMD's frame-generation presenter runs at the highest priority).
    #[cfg(windows)]
    // SAFETY: the calling thread's own pseudo-handle.
    unsafe {
        use windows::Win32::System::Threading::{GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_HIGHEST};
        let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_HIGHEST);
    }
    let Some(host) = crate::host::host() else { return };
    let mut presenting = held(&PRESENTING);
    loop {
        if let Some(p) = presenting.as_mut() {
            p.land();
        }
        // The first generated picture not yet made: once the card has made
        // it, the pictures that wait (that one first) move by the time that
        // took, so that each follows the one before by a whole step. Looked
        // at every quarter millisecond; waited for and moved by at most half
        // a step ([`made_shift`]), so the title's own picture (`Kept`, queued
        // at `interval * each / (each + 1)`) stays at least half a step ahead
        // of the next frame's first picture at every frame generation, and
        // never past `anchor_wait_cap` ([`anchor_deadlines`]).
        // Where the title's presents keep a beat the pictures have their
        // times already ([`crate::fgpace::Plan`]): they move only when the
        // first is made later than its own.
        if let Some(p) = presenting.as_mut()
            && let Some(Anchor { value, present: since, plan }) = p.anchor
        {
            // SAFETY: our fence.
            let made = unsafe { p.fence.GetCompletedValue() } >= value;
            let now = Instant::now();
            let took = now.saturating_duration_since(since);
            // As many as `present()` queued the steps by (`each`): the
            // first generated picture, queued too, is not one of them.
            let each = queued_after_first(&p.waiting).max(generated_each()).max(1);
            let most = anchor_wait_cap(p.interval, each);
            let step = p.interval / (each + 1);
            if made || plan.map_or(took >= most || took >= step / 2, |plan| now >= plan.until) {
                p.anchor = None;
                p.meter.waited(made, took);
                p.cadence.made(took, made);
                match plan {
                    Some(plan) => retime(&mut p.waiting, plan.from(now), each),
                    None => anchor_deadlines(&mut p.waiting, made_shift(took, step).min(most)),
                }
            } else {
                // Without the lock: the title's present may come meanwhile.
                drop(presenting);
                std::thread::sleep(ANCHOR_POLL);
                presenting = held(&PRESENTING);
                continue;
            }
        }
        // A generation on our compute queue ([`fg_async`]): its pictures
        // once it has run, or once the title has sent enough lists of its
        // next frame, or at the latest time ([`Presenting::async_due`]);
        // looked at every quarter millisecond, without the lock between.
        if let Some(p) = presenting.as_mut()
            && p.batch.is_some()
        {
            if let Some(why) = p.async_due(Instant::now()) {
                p.send_async(host, true, why);
            } else {
                drop(presenting);
                std::thread::sleep(ANCHOR_POLL);
                presenting = held(&PRESENTING);
            }
            continue;
        }
        let due = presenting.as_ref().and_then(|p| p.waiting.front().map(|(at, _)| *at));
        presenting = match due {
            None => WAITING.wait(presenting).unwrap_or_else(|e| e.into_inner()),
            Some(at) if at > Instant::now() => match before(at, Instant::now()) {
                Before::Wait(wait) => WAITING.wait_timeout(presenting, wait).unwrap_or_else(|e| e.into_inner()).0,
                Before::SleepUntil => {
                    drop(presenting);
                    sleep_until(at);
                    held(&PRESENTING)
                }
            },
            Some(_) => {
                // [`SHOWING`] first; what waits may have been let go meanwhile.
                drop(presenting);
                let showing = held(&SHOWING);
                let mut presenting = held(&PRESENTING);
                let mut to_present = None;
                if let Some(p) = presenting.as_mut()
                    && let Some((shown, skipped)) = take_due(&mut p.waiting, Instant::now())
                {
                    if skipped != 0 {
                        DROPPED.fetch_add(skipped, Relaxed);
                    }
                    let _zone = larp_tracy::zone!("frame generation: show a waiting picture");
                    p.meter.skipped += skipped;
                    to_present = p.show(host, shown, None).map(|chain| (chain, shown));
                }
                if let Some((chain, shown)) = to_present {
                    drop(presenting);
                    present_on(host, &chain);
                    presenting = held(&PRESENTING);
                    if let Some(p) = presenting.as_mut() {
                        p.meter.shown(shown, 0, Instant::now());
                    }
                }
                drop(showing);
                presenting
            }
        };
    }
}

/// The report's line (diagnostics builds): what was counted since the last;
/// none for a stretch it was off all through.
#[cfg(feature = "diagnostics")]
pub(crate) fn report(frames: f64) {
    static LAST: Mutex<Option<Instant>> = Mutex::new(None);
    let seconds = held(&LAST).replace(Instant::now()).map_or(0.0, |last| last.elapsed().as_secs_f64());
    if generated_each() == 0 && TITLE_FRAMES.load(Relaxed) == 0 {
        return;
    }
    let take = |v: &AtomicU64| v.swap(0, Relaxed) as f64;
    let per_second = |v: f64| if seconds > 0.0 { v / seconds } else { 0.0 };
    let [dlss, fsr, mvfg, ditto] = Generator::ALL.map(|g| g.index());
    for (name, index) in [("MVFG", mvfg), ("DittoSR", ditto)] {
        tracing::debug!(
            "  frame generation by {name}: per second {:.1} frames generated; per frame of the title {:.2} failed; \
             since the start {} contexts made",
            per_second(take(&GENERATED[index])),
            take(&FAILED[index]) / frames,
            FEATURES[index].load(Relaxed),
        );
    }
    let (presented, title) = (take(&PRESENTED), take(&TITLE_FRAMES));
    tracing::debug!(
        "  frame generation {}: per second {:.1} frames generated by DLSS and {:.1} by FSR, {:.1} presented by \
         it, {:.1} of the title's frames; per frame of the title {:.2} input copies, {:.2} presented as they are \
         for no submitted dispatch, {:.2} for no camera, {:.2} read back at once, {:.2} while MVFG's passes were \
         made, {:.2} failed with DLSS and \
         {:.2} with FSR (generation, feature or list), {:.2} resets ({:.2} camera jumps), {:.2} of its own pictures let go late (the \
         next frame was there), {:.2} generated pictures let go; {} inputs of lists never submitted; since the \
         start {} DLSS features and {} FSR contexts made, {} input copy pairs",
        match (running(), generated_each()) {
            (Some(generator), n) if n != 0 => format!("{} {}x", generator.name(), n + 1),
            _ => "off".to_owned(),
        },
        per_second(take(&GENERATED[dlss])),
        per_second(take(&GENERATED[fsr])),
        per_second(presented),
        per_second(title),
        take(&COPIED) / frames,
        take(&NO_INPUTS) / frames,
        take(&NO_CAMERA) / frames,
        take(&STEPPED_ASIDE) / frames,
        take(&PASSES_AWAITED) / frames,
        take(&FAILED[dlss]) / frames,
        take(&FAILED[fsr]) / frames,
        take(&RESETS) / frames,
        take(&CUTS) / frames,
        take(&LATE) / frames,
        take(&DROPPED) / frames,
        UNSUBMITTED.swap(0, Relaxed),
        FEATURES[dlss].load(Relaxed),
        FEATURES[fsr].load(Relaxed),
        COPIES_MADE.load(Relaxed),
    );
}


/// The frames asked to be generated to each of the title's (0 off, up to
/// five), for Streamline's frame generation (`crate::slfg`), which says
/// itself what the card gives.
pub(crate) fn asked_count() -> u32 {
    asked()
}

/// A frame's inputs for Streamline's frame generation: the copies of its
/// depth and motion vectors and what its constants are made of.
pub(crate) struct ForStreamline {
    pub depth: ID3D12Resource,
    pub vectors: ID3D12Resource,
    pub render: [u32; 2],
    pub vectors_size: [u32; 2],
    projection: StreamlineProjection,
    /// The title's camera of the frame and of the frame before it, when the
    /// viewport record is the camera of the dispatch (#3838).
    camera: Option<StreamlineCamera>,
    jitter: [f32; 2],
    vectors_scale: [f32; 2],
    reset: bool,
    depth_inverted: bool,
    vectors_jittered: bool,
    /// Held until a later present (the copies the tags name).
    pub keep: Box<dyn std::any::Any + Send>,
}

/// The title's camera of a frame given to Streamline, and of the frame given
/// before it (`None`: none was, or that one had no camera).
#[derive(Clone, Copy)]
struct StreamlineCamera {
    view: View,
    earlier: Option<View>,
}

/// The camera of the last frame given to Streamline: `None` when the present
/// before had no usable frame, `Some(None)` when its frame had no camera.
static SL_EARLIER: Mutex<Option<Option<View>>> = Mutex::new(None);

/// `LARP_SLFG_NO_CAMERA=1`: Streamline's frame generation is given identity
/// clip-to-clip transforms and a camera at the origin, as from #590 to
/// v1.3.0-rc.1, whatever the title's camera is.
fn streamline_without_camera() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = larp_core::switch::on("LARP_SLFG_NO_CAMERA");
        if on {
            tracing::info!("Streamline: the title's camera is not given to frame generation (LARP_SLFG_NO_CAMERA)");
        }
        on
    })
}

/// The camera to give Streamline for a frame whose view is `now`, after a
/// frame whose camera was `previous` (see [`SL_EARLIER`]); and whether the
/// history must start anew: the first frame, or a change between the title's
/// camera and none.
fn streamline_camera(previous: Option<Option<View>>, now: Option<View>) -> (Option<StreamlineCamera>, bool) {
    let anew = previous.map(|earlier| earlier.is_some()) != Some(now.is_some());
    (now.map(|view| StreamlineCamera { view, earlier: previous.flatten() }), anew)
}

/// The camera part of Streamline's constants: the projection and its
/// inverse, the two clip-to-clip transforms, the camera in the world, and
/// near, far, field of view and aspect.
struct StreamlineCameraConstants {
    to_clip: [[f32; 4]; 4],
    from_clip: [[f32; 4]; 4],
    clip_to_prev_clip: [[f32; 4]; 4],
    prev_clip_to_clip: [[f32; 4]; 4],
    /// Right, up, forward and position.
    axes: [[f32; 3]; 4],
    near: f32,
    far: f32,
    fov: f32,
    aspect: f32,
}

const IDENTITY: [[f32; 4]; 4] = [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0], [0.0, 0.0, 0.0, 1.0]];

impl StreamlineCameraConstants {
    /// With the title's camera: its projection and place in the world, and
    /// the transforms between its clip space and the earlier frame's, as
    /// larp's own DLSS frame generation gives NGX (`evaluate`). The title's
    /// vectors include the camera's motion; DLSS-G still reprojects depth
    /// with these, and with identities here every moving camera made what
    /// stands still on screen (a driven car) flicker (#3838). Without a
    /// camera, or without an earlier one: the dispatch's projection and
    /// identities.
    fn of(camera: Option<&StreamlineCamera>, projection: &StreamlineProjection) -> Self {
        let fallback = Self {
            to_clip: projection.to_clip,
            from_clip: projection.from_clip,
            clip_to_prev_clip: IDENTITY,
            prev_clip_to_clip: IDENTITY,
            axes: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0], [0.0, 0.0, 0.0]],
            near: projection.near,
            far: projection.far,
            fov: projection.fov,
            aspect: projection.aspect,
        };
        let Some(camera) = camera else { return fallback };
        let view = &camera.view;
        let earlier = camera.earlier.as_ref().unwrap_or(view);
        let with_camera = Self {
            to_clip: single(&view.to_clip),
            from_clip: single(&view.from_clip),
            clip_to_prev_clip: single(&view.clip_to_clip_of(earlier)),
            prev_clip_to_clip: single(&earlier.clip_to_clip_of(view)),
            axes: view.axes(),
            near: view.near,
            far: view.far,
            fov: view.fov,
            aspect: view.aspect,
        };
        let finite = [with_camera.to_clip, with_camera.from_clip, with_camera.clip_to_prev_clip, with_camera.prev_clip_to_clip]
            .iter()
            .flatten()
            .flatten()
            .chain(with_camera.axes.iter().flatten())
            .all(|v| v.is_finite());
        if finite { with_camera } else { fallback }
    }
}

struct StreamlineProjection {
    to_clip: [[f32; 4]; 4],
    from_clip: [[f32; 4]; 4],
    near: f32,
    far: f32,
    fov: f32,
    aspect: f32,
}

impl StreamlineProjection {
    fn new(planes: [f32; 2], fov: f32, render: [u32; 2], depth_inverted: bool) -> Option<Self> {
        const FAR_LIMIT: f32 = 1e30;
        // The title can list the two planes in reverse order. Keep the
        // far-plane constant finite when the projection extends to infinity.
        let near = planes[0].min(planes[1]);
        let far = planes[0].max(planes[1]);
        if planes.iter().any(|plane| plane.is_nan())
            || !(0.0 < near && near < far.min(FAR_LIMIT) && 0.01 < fov && fov < 3.1)
            || render.contains(&0)
        {
            return None;
        }
        // Left-handed perspective in Streamline's row-vector layout.
        // Keep intermediate calculations in f64 for close or large planes.
        let aspect = f64::from(render[0]) / f64::from(render[1]);
        let y = 1.0 / (f64::from(fov) * 0.5).tan();
        let x = y / aspect;
        let (n, f) = (f64::from(near), f64::from(far));
        let (a, b) = match (far >= FAR_LIMIT, depth_inverted) {
            (false, false) => (f / (f - n), -n * f / (f - n)),
            (false, true) => (-n / (f - n), n * f / (f - n)),
            (true, false) => (1.0, -n),
            (true, true) => (0.0, n),
        };
        let to_clip = single(&[[x, 0.0, 0.0, 0.0], [0.0, y, 0.0, 0.0], [0.0, 0.0, a, 1.0], [0.0, 0.0, b, 0.0]]);
        let from_clip = single(&[[1.0 / x, 0.0, 0.0, 0.0], [0.0, 1.0 / y, 0.0, 0.0], [0.0, 0.0, 0.0, 1.0 / b], [0.0, 0.0, 1.0, -a / b]]);
        if !to_clip.iter().chain(&from_clip).flatten().all(|v| v.is_finite()) {
            return None;
        }
        Some(Self { to_clip, from_clip, near, far: far.min(FAR_LIMIT), fov, aspect: aspect as f32 })
    }
}

#[cfg(test)]
#[test]
fn streamline_projection_maps_depth_and_inverts_clip_space() {
    let near = 0.2;
    for far in [900.0, f32::INFINITY, f32::MAX] {
        for inverted in [false, true] {
            let planes = if inverted { [far, near] } else { [near, far] };
            let projection = StreamlineProjection::new(planes, 1.0, [2560, 1080], inverted).unwrap();
            let m = projection.to_clip;
            let depth = |z: f32| m[2][2] + m[3][2] / z;
            let near_depth = if inverted { 1.0 } else { 0.0 };
            assert!((depth(near) - near_depth).abs() < 1e-6);
            assert!((depth(far) - (1.0 - near_depth)).abs() < 1e-6);
            assert!((m[1][1] / m[0][0] - 2560.0 / 1080.0).abs() < 1e-6);
            assert!(projection.far.is_finite());

            let to_double = |m: [[f32; 4]; 4]| m.map(|row| row.map(f64::from));
            let round_trip = mul(&to_double(m), &to_double(projection.from_clip));
            for (i, row) in round_trip.iter().enumerate() {
                for (j, value) in row.iter().enumerate() {
                    assert!((value - f64::from(i == j)).abs() < 1e-6);
                }
            }
        }
    }
}

#[cfg(test)]
#[test]
fn streamline_projection_rejects_invalid_inputs() {
    for planes in [[f32::NAN, 20.0], [1.0, f32::NAN], [1.0, 1.0], [0.0, 20.0], [f32::INFINITY; 2]] {
        assert!(StreamlineProjection::new(planes, 1.0, [1280, 720], true).is_none());
    }
    assert!(StreamlineProjection::new([1.0, 20.0], f32::INFINITY, [1280, 720], true).is_none());
    assert!(StreamlineProjection::new([1.0, 20.0], 1.0, [0, 720], true).is_none());
}

/// Why a submitted frame is not given to Streamline ([`for_streamline`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum StreamlineRejected {
    /// The render or motion-vector size is 0 or beyond our copy of the texture.
    Size = 0,
    /// A jitter or motion-vector scale that is not finite.
    NotFinite = 1,
    /// Planes or a field of view no projection is made of.
    Projection = 2,
}

impl StreamlineRejected {
    fn name(self) -> &'static str {
        match self {
            Self::Size => "the render or motion-vector size is 0 or beyond the depth or motion-vector copy",
            Self::NotFinite => "a jitter or motion-vector scale is not finite",
            Self::Projection => "no projection from the dispatch's planes and field of view",
        }
    }
}

/// The checks of [`for_streamline`], in their original order.
fn streamline_rejection(
    render: [u32; 2],
    vectors_size: [u32; 2],
    made_for: [(u64, u32, i32); 2],
    mut scales: impl Iterator<Item = f32>,
    planes: [f32; 2],
    fov: f32,
    depth_inverted: bool,
) -> Result<StreamlineProjection, StreamlineRejected> {
    for (size, (width, height, _)) in [render, vectors_size].into_iter().zip(made_for) {
        if size.contains(&0) || u64::from(size[0]) > width || size[1] > height {
            return Err(StreamlineRejected::Size);
        }
    }
    if !scales.all(f32::is_finite) {
        return Err(StreamlineRejected::NotFinite);
    }
    StreamlineProjection::new(planes, fov, render, depth_inverted)
        .ok_or(StreamlineRejected::Projection)
}

#[cfg(test)]
#[test]
fn streamline_rejections_are_named_in_check_order() {
    let copies = [(1920, 1080, 0), (1920, 1080, 0)];
    let ok = |s: [f32; 4]| s.into_iter();
    let rejection = |render, vectors, scales: [f32; 4], planes| {
        streamline_rejection(render, vectors, copies, ok(scales), planes, 1.0, true).err()
    };
    let fine = [0.25, -0.25, 1.0, 1.0];
    assert_eq!(rejection([1920, 1080], [1920, 1080], fine, [0.1, 1000.0]), None);
    assert_eq!(
        rejection([0, 1080], [1920, 1080], fine, [0.1, 1000.0]),
        Some(StreamlineRejected::Size)
    );
    assert_eq!(
        rejection([1920, 1080], [1920, 1200], fine, [0.1, 1000.0]),
        Some(StreamlineRejected::Size)
    );
    assert_eq!(
        rejection([2560, 1440], [1920, 1080], fine, [0.1, 1000.0]),
        Some(StreamlineRejected::Size)
    );
    assert_eq!(
        rejection([1920, 1080], [1920, 1080], [f32::NAN, 0.0, 1.0, 1.0], [0.1, 1000.0]),
        Some(StreamlineRejected::NotFinite)
    );
    assert_eq!(
        rejection([1920, 1080], [1920, 1080], fine, [0.0, 1000.0]),
        Some(StreamlineRejected::Projection)
    );
    // A size problem is named before a non-finite scale, as in the original checks.
    assert_eq!(
        rejection([0, 0], [1920, 1080], [f32::NAN; 4], [0.1, 1000.0]),
        Some(StreamlineRejected::Size)
    );
}

/// The inputs of the frame last submitted, taken (each frame's once), for
/// Streamline's frame generation. Consume the frame even with generation off.
pub(crate) fn for_streamline(enabled: bool) -> Option<ForStreamline> {
    let frame = streamline_frame(enabled);
    if frame.is_none() {
        // No frame given: the next one has no earlier camera.
        *held(&SL_EARLIER) = None;
    }
    frame
}

fn streamline_frame(enabled: bool) -> Option<ForStreamline> {
    let inputs = held(&SUBMITTED).take()?;
    if !enabled {
        return None;
    }
    let projection = match streamline_rejection(
        inputs.render,
        inputs.vectors_size,
        inputs.copies.made_for,
        inputs.jitter.iter().chain(&inputs.vectors_scale).copied(),
        inputs.planes,
        inputs.fov,
        inputs.depth_inverted,
    ) {
        Ok(projection) => projection,
        Err(why) => {
            // A frame not given to Streamline leaves frame generation off, and nothing
            // else in play.log says why (#3280).
            // Each reason is counted; log the first and every 1000th occurrence.
            static REJECTED: [AtomicU64; 3] = [const { AtomicU64::new(0) }; 3];
            let count = REJECTED[why as usize].fetch_add(1, Relaxed) + 1;
            if count % 1000 == 1 {
                tracing::warn!(
                    count,
                    render = ?inputs.render,
                    motion_vectors = ?inputs.vectors_size,
                    copies = ?inputs.copies.made_for.map(|(w, h, _)| [w, u64::from(h)]),
                    jitter = ?inputs.jitter,
                    vectors_scale = ?inputs.vectors_scale,
                    planes = ?inputs.planes,
                    fov = inputs.fov,
                    "Streamline: a frame not given to frame generation: {}",
                    why.name()
                );
            }
            if why == StreamlineRejected::Projection {
                NO_CAMERA.fetch_add(1, Relaxed);
            }
            return None;
        }
    };
    let view = if streamline_without_camera() { None } else { inputs.camera.as_ref().and_then(|camera| View::of(camera, &inputs)) };
    let (camera, anew) = streamline_camera(held(&SL_EARLIER).replace(view), view);
    TITLE_FRAMES.fetch_add(1, Relaxed);
    Some(ForStreamline {
        depth: inputs.copies.depth.clone(),
        vectors: inputs.copies.vectors.clone(),
        render: inputs.render,
        vectors_size: inputs.vectors_size,
        projection,
        camera,
        jitter: inputs.jitter,
        vectors_scale: inputs.vectors_scale,
        reset: inputs.reset || anew,
        depth_inverted: inputs.depth_inverted,
        vectors_jittered: inputs.vectors_jittered,
        keep: Box::new(inputs.copies.clone()),
    })
}

impl ForStreamline {
    /// Whether the frame's constants are of the title's camera (else of the
    /// dispatch's projection alone, with identity clip-to-clip transforms).
    pub(crate) fn has_camera(&self) -> bool {
        self.camera.is_some()
    }

    /// Streamline's common constants of the frame. The title's vectors
    /// include the camera's motion (`camera_motion_included`); the camera
    /// itself is the title's when there is one ([`StreamlineCameraConstants::of`]).
    pub(crate) fn constants(&self, reset_history: bool) -> crate::slfg::abi::Constants {
        use crate::slfg::abi;
        let scale = |v: f32| if v == 0.0 { 1.0 } else { v };
        let camera = StreamlineCameraConstants::of(self.camera.as_ref(), &self.projection);
        let [right, up, forward, at] = camera.axes;
        abi::Constants {
            base: abi::BaseStructure::new(abi::CONSTANTS, 2),
            camera_view_to_clip: camera.to_clip,
            clip_to_camera_view: camera.from_clip,
            clip_to_lens_clip: IDENTITY,
            clip_to_prev_clip: camera.clip_to_prev_clip,
            prev_clip_to_clip: camera.prev_clip_to_clip,
            jitter_offset: self.jitter,
            mvec_scale: [0, 1].map(|i| scale(self.vectors_scale[i]) / self.vectors_size[i] as f32),
            camera_pinhole_offset: [0.0, 0.0],
            camera_pos: at,
            camera_up: up,
            camera_right: right,
            camera_fwd: forward,
            camera_near: camera.near,
            camera_far: camera.far,
            camera_fov: camera.fov,
            camera_aspect_ratio: camera.aspect,
            motion_vectors_invalid_value: 0.0,
            depth_inverted: abi::boolean(self.depth_inverted),
            camera_motion_included: abi::TRUE,
            motion_vectors_3d: abi::FALSE,
            reset: abi::boolean(self.reset || reset_history),
            orthographic_projection: abi::FALSE,
            motion_vectors_dilated: abi::FALSE,
            motion_vectors_jittered: abi::boolean(self.vectors_jittered),
            min_relative_linear_depth_object_separation: 40.0,
        }
    }
}

#[cfg(test)]
mod camera_cut_tests {
    use super::camera_cut;

    /// A camera at `at`, turned by `yaw` radians about its up axis.
    fn camera(at: [f32; 3], yaw: f32) -> [[f32; 3]; 4] {
        let (s, c) = yaw.sin_cos();
        [[c, 0.0, -s], [0.0, 1.0, 0.0], [s, 0.0, c], at]
    }

    const STILL: [f32; 3] = [0.0; 3];

    #[test]
    fn a_camera_jump_is_a_cut_and_a_step_is_not() {
        let fov = 60f32.to_radians();
        let old = camera([0.0; 3], 0.0);
        assert!(!camera_cut(camera([0.1, 0.0, 0.0], 0.05), fov, old, fov, STILL));
        assert!(camera_cut(camera([0.0; 3], 0.6), fov, old, fov, STILL));
        assert!(camera_cut(camera([6.0, 0.0, 0.0], 0.0), fov, old, fov, STILL));
        assert!(camera_cut(old, fov * 1.2, old, fov, STILL));
        assert!(!camera_cut(old, fov * 1.05, old, fov, STILL));
    }

    #[test]
    fn a_fast_vehicle_keeps_its_move_and_is_no_cut() {
        let fov = 60f32.to_radians();
        // 8 units a frame (a plane at 30 frames a second), still flying.
        let old = camera([100.0, 0.0, 0.0], 0.0);
        let on = camera([108.0, 0.0, 0.0], 0.0);
        assert!(!camera_cut(on, fov, old, fov, [8.0, 0.0, 0.0]));
        // Braking hard from there is no cut either.
        assert!(!camera_cut(camera([105.0, 0.0, 0.0], 0.0), fov, old, fov, [8.0, 0.0, 0.0]));
        // A respawn somewhere else is.
        assert!(camera_cut(camera([-400.0, 0.0, 30.0], 0.0), fov, old, fov, [8.0, 0.0, 0.0]));
    }

    #[test]
    fn a_narrow_scope_still_allows_a_small_turn() {
        // 10 degrees of view: the least turn that cuts is 0.15 rad.
        let fov = 10f32.to_radians();
        let old = camera([0.0; 3], 0.0);
        assert!(!camera_cut(camera([0.0; 3], 0.1), fov, old, fov, STILL));
        assert!(camera_cut(camera([0.0; 3], 0.2), fov, old, fov, STILL));
    }

    #[test]
    fn a_broken_camera_is_never_called_a_cut() {
        let fov = 60f32.to_radians();
        let old = camera([0.0; 3], 0.0);
        assert!(!camera_cut(camera([f32::NAN, 0.0, 0.0], 0.0), fov, old, fov, STILL));
        assert!(!camera_cut(old, fov, old, 0.0, STILL));
        assert!(!camera_cut(old, fov, old, fov, [f32::INFINITY, 0.0, 0.0]));
    }

    #[test]
    fn a_camera_that_is_not_known_jumps_nowhere() {
        let fov = 60f32.to_radians();
        let (here, there) = (camera([0.0; 3], 0.0), camera([400.0, 0.0, 0.0], 0.0));
        assert!(super::jumped(Some((here, fov, STILL)), Some((there, fov))));
        assert!(!super::jumped(Some((here, fov, STILL)), Some((here, fov))));
        assert!(!super::jumped(None, Some((there, fov))));
        assert!(!super::jumped(Some((here, fov, STILL)), None));
    }
}

#[cfg(test)]
mod streamline_camera_tests {
    use super::{Camera, IDENTITY, StreamlineCameraConstants, StreamlineProjection, View, streamline_camera};

    const NEAR: f32 = 0.2;
    const FAR: f32 = 900.0;
    const FOV_DEGREES: f32 = 60.0;

    /// A camera at `at`, turned by `yaw` radians about its up axis; the
    /// dispatch's depth inverted (its two planes swapped), as the title's.
    fn view(at: [f32; 3], yaw: f32) -> View {
        let (s, c) = yaw.sin_cos();
        let camera = Camera {
            matrix: [[c, 0.0, -s, 0.0], [0.0, 1.0, 0.0, 0.0], [s, 0.0, c, 0.0], [at[0], at[1], at[2], 1.0]],
            near: NEAR,
            far: FAR,
            fov_degrees: FOV_DEGREES,
            aspect: 16.0 / 9.0,
        };
        View::of_dispatch(&camera, [FAR, NEAR], FOV_DEGREES.to_radians(), true).expect("a camera")
    }

    fn projection() -> StreamlineProjection {
        StreamlineProjection::new([FAR, NEAR], FOV_DEGREES.to_radians(), [1280, 720], true).unwrap()
    }

    /// A point of the world in a view's clip space, divided.
    fn seen(view: &View, point: [f64; 3]) -> [f64; 3] {
        let p = [point[0], point[1], point[2], 1.0];
        let through = |m: &[[f64; 4]; 4], v: [f64; 4]| [0, 1, 2, 3].map(|j| (0..4).map(|k| v[k] * m[k][j]).sum::<f64>());
        let clip = through(&view.to_clip, through(&view.from_world, p));
        [clip[0] / clip[3], clip[1] / clip[3], clip[2] / clip[3]]
    }

    fn through(m: &[[f32; 4]; 4], v: [f64; 3]) -> [f64; 3] {
        let p = [v[0], v[1], v[2], 1.0];
        let out = [0, 1, 2, 3].map(|j| (0..4).map(|k| p[k] * f64::from(m[k][j])).sum::<f64>());
        [out[0] / out[3], out[1] / out[3], out[2] / out[3]]
    }

    #[test]
    fn a_moving_camera_gives_streamline_the_transform_between_its_two_frames() {
        // #3838: a point at rest in the world, seen by a camera that moved
        // and turned between two frames.
        let (earlier, now) = (view([10.0, 2.0, 5.0], 0.10), view([10.6, 2.0, 4.1], 0.14));
        let (camera, anew) = streamline_camera(Some(Some(earlier)), Some(now));
        assert!(!anew);
        let constants = StreamlineCameraConstants::of(camera.as_ref(), &projection());
        assert_ne!(constants.clip_to_prev_clip, IDENTITY);
        let point = [12.0, 3.0, -20.0];
        let (was, is) = (seen(&earlier, point), seen(&now, point));
        assert!(is[0].abs() < 1.0 && is[1].abs() < 1.0 && (0.0..1.0).contains(&is[2]), "the point is in view: {is:?}");
        assert!((was[0] - is[0]).abs() > 0.01, "the point moved on screen");
        for (got, want) in through(&constants.clip_to_prev_clip, is).into_iter().zip(was) {
            assert!((got - want).abs() < 1e-3, "clip to earlier clip: {got} for {want}");
        }
        for (got, want) in through(&constants.prev_clip_to_clip, was).into_iter().zip(is) {
            assert!((got - want).abs() < 1e-3, "earlier clip to clip: {got} for {want}");
        }
        // The camera in the world, looking down its negative third axis.
        let [right, up, forward, at] = constants.axes;
        assert_eq!(at, [10.6, 2.0, 4.1]);
        assert_eq!(up, [0.0, 1.0, 0.0]);
        assert!((right[0] - 0.14f32.cos()).abs() < 1e-6 && (forward[2] + 0.14f32.cos()).abs() < 1e-6);
        assert_eq!(constants.to_clip[2][3], -1.0);
        assert_eq!((constants.near, constants.far), (NEAR, FAR));
    }

    #[test]
    fn mvfg_is_given_where_a_point_was_and_how_far_away_it_was() {
        // Far out in the world, as the title's cameras are.
        let (earlier, now) = (view([2010.0, 32.0, -1505.0], 0.10), view([2010.6, 32.1, -1505.9], 0.14));
        let between = now.since(&earlier);
        // A point at rest in a camera's picture: its place, and its distance along the view.
        let placed = |view: &View, point: [f64; 3]| {
            let p = seen(view, point);
            let away = (0..3).map(|j| (view.to_world[3][j] - point[j]) * view.to_world[2][j]).sum::<f64>();
            [p[0], p[1], away]
        };
        for point in [[2012.0, 33.0, -1530.0], [2009.0, 30.4, -1509.0], [1990.0, 60.0, -1800.0]] {
            let (was, is) = (placed(&earlier, point), placed(&now, point));
            assert!(is[2] > 0.0, "the point is before the camera: {is:?}");
            for (map, from, to) in [(between.to_before, is, was), (between.from_before, was, is)] {
                let p = [from[0] * from[2], from[1] * from[2], from[2], 1.0];
                let got = map.map(|row| (0..4).map(|k| f64::from(row[k]) * p[k]).sum::<f64>());
                for (got, want) in [got[0] / got[2], got[1] / got[2], got[2]].into_iter().zip(to) {
                    assert!((got - want).abs() < 1e-3 * want.abs().max(1.0), "{point:?}: {got} for {want}");
                }
            }
        }
    }

    #[test]
    fn a_camera_at_rest_gives_streamline_identities() {
        let now = view([1.0, 2.0, 3.0], 0.5);
        let (camera, anew) = streamline_camera(Some(Some(now)), Some(now));
        assert!(!anew);
        let constants = StreamlineCameraConstants::of(camera.as_ref(), &projection());
        for (row, identity) in constants.clip_to_prev_clip.iter().zip(IDENTITY) {
            for (got, want) in row.iter().zip(identity) {
                assert!((got - want).abs() < 1e-4, "{:?}", constants.clip_to_prev_clip);
            }
        }
    }

    #[test]
    fn streamline_history_starts_anew_when_the_camera_comes_or_goes() {
        let now = view([0.0, 0.0, 0.0], 0.0);
        // The first frame after none: no earlier camera, identities, anew.
        let (camera, anew) = streamline_camera(None, Some(now));
        assert!(anew && camera.is_some_and(|c| c.earlier.is_none()));
        let constants = StreamlineCameraConstants::of(camera.as_ref(), &projection());
        assert_eq!(constants.clip_to_prev_clip, IDENTITY);
        assert_eq!(constants.prev_clip_to_clip, IDENTITY);
        // The camera comes, and goes.
        let (camera, anew) = streamline_camera(Some(None), Some(now));
        assert!(anew && camera.is_some_and(|c| c.earlier.is_none()));
        let (camera, anew) = streamline_camera(Some(Some(now)), None);
        assert!(anew && camera.is_none());
        // No camera on either frame: as before, nothing anew.
        let (camera, anew) = streamline_camera(Some(None), None);
        assert!(!anew && camera.is_none());
    }

    #[test]
    fn streamline_without_a_camera_gets_the_dispatch_projection_and_identities() {
        let projection = projection();
        let constants = StreamlineCameraConstants::of(None, &projection);
        assert_eq!(constants.clip_to_prev_clip, IDENTITY);
        assert_eq!(constants.prev_clip_to_clip, IDENTITY);
        assert_eq!(constants.to_clip, projection.to_clip);
        assert_eq!(constants.from_clip, projection.from_clip);
        assert_eq!(constants.axes, [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0], [0.0, 0.0, 0.0]]);
    }
}

#[cfg(test)]
mod pacing_tests {
    use super::{Duration, anchor_wait_cap, clamp_step, made_shift};

    /// When the title's own picture is shown at 2x, `interval` after its
    /// present, the first generated one made 3 ms after it.
    fn kept_at(interval: Duration) -> Duration {
        interval / 2 + made_shift(Duration::from_millis(3), interval / 2)
    }

    #[test]
    fn one_long_frame_does_not_drop_the_title_pictures_after_it() {
        use super::next_interval;
        let ms = |v: f64| Duration::from_secs_f64(v / 1000.0);
        // 2x at an 80 cap (12.5 ms), one 100 ms hitch: every frame after it
        // shows its own picture before the next present.
        let (mut iv, mut recent) = (ms(12.5), Some([ms(12.5); 3]));
        for step in [100.0, 12.5, 12.5, 12.5] {
            iv = next_interval(iv, &mut recent, ms(step));
            assert!(kept_at(iv) < ms(12.5), "after {step} ms: interval {iv:?}");
        }
        // Steps that alternate (10, 15 ms) keep the average of the two last,
        // as before: the title's picture never passes the next present.
        let (mut iv, mut recent) = (ms(12.5), Some([ms(12.5); 3]));
        for i in 0..20 {
            let step = if i % 2 == 0 { 10.0 } else { 15.0 };
            iv = next_interval(iv, &mut recent, ms(step));
            if step == 15.0 {
                assert!(kept_at(iv) <= ms(10.0), "step {i}: interval {iv:?}");
            }
        }
        // A real slowdown (12.5 to 25 ms) is taken within five frames.
        let (mut iv, mut recent) = (ms(12.5), Some([ms(12.5); 3]));
        for _ in 0..5 {
            iv = next_interval(iv, &mut recent, ms(25.0));
        }
        assert!(iv >= ms(23.0), "{iv:?}");
        // A lasting rise (30 to 60 fps) is followed at once: a too-long
        // interval lets the title's picture pass the next present, a short
        // one only shows it early.
        let (mut iv, mut recent) = (ms(33.333), Some([ms(33.333); 3]));
        for n in 0..4 {
            iv = next_interval(iv, &mut recent, ms(16.667));
            assert!(kept_at(iv) < ms(16.667), "frame {n} at 60: interval {iv:?}");
        }
        // The first step measured sets it (no 33 ms seed to work off).
        let mut fresh = None;
        assert_eq!(next_interval(ms(33.333), &mut fresh, ms(12.5)), ms(12.5));
        assert_eq!(fresh, Some([ms(12.5); 3]));
    }

    #[test]
    fn four_to_six_x_show_every_picture_a_whole_step_apart() {
        use super::{Instant, Shown, VecDeque, anchor_deadlines};
        // The queue `present()` makes, moved as the pacer moves it, then the
        // next frame's first picture moved by the same wait: every shown
        // picture a whole step after the one before, at 4x, 5x and 6x as at
        // 2x and 3x, and the title's own before the next frame's present.
        let interval = Duration::from_micros(33_333);
        for each in 1..=5u32 {
            let since = Instant::now();
            let step = interval / (each + 1);
            let shift = made_shift(Duration::from_millis(20), step).min(anchor_wait_cap(interval, each));
            let mut q = VecDeque::from([(since, Shown::Generated(0))]);
            for k in 1..each {
                q.push_back((since + step * k, Shown::Generated(k as usize)));
            }
            q.push_back((since + step * each, Shown::Kept));
            anchor_deadlines(&mut q, shift);
            let mut shown: Vec<Instant> = q.iter().map(|(at, _)| *at).collect();
            shown[0] = shown[0].max(since + shift);
            assert!(*shown.last().unwrap() < since + interval, "{each}x: the title's own past the next present");
            shown.push(since + interval + shift);
            let gaps: Vec<Duration> = shown.windows(2).map(|w| w[1] - w[0]).collect();
            let (lo, hi) = (gaps.iter().min().unwrap(), gaps.iter().max().unwrap());
            assert!(*hi - *lo < Duration::from_micros(200), "{}x gaps {gaps:?}", each + 1);
        }
    }

    #[test]
    fn made_shift_keeps_the_title_picture_half_a_step_from_the_next_frame() {
        let ms = Duration::from_millis;
        // Shallow queue: moved by the time the first generated picture took.
        assert_eq!(made_shift(ms(3), ms(16)), ms(3));
        assert_eq!(made_shift(ms(7), ms(16)), ms(7));
        // Deep queue (made late, or still not made): half a step.
        assert_eq!(made_shift(ms(8), ms(16)), ms(8));
        assert_eq!(made_shift(ms(15), ms(16)), ms(8));
        assert_eq!(made_shift(ms(40), ms(16)), ms(8));
        // Whatever this frame's wait and the next one's took, at 2x-4x and
        // 15-60 fps: no move passes the cap, the title's own picture
        // (`Kept`, queued at `step * each` and moved with the rest) stays at
        // least half a step ahead of the next frame's first picture (queued
        // at `interval` and moved by the next wait), so the two never share
        // a refresh, and with equal waits the two are a whole step apart.
        for interval in [16_667u64, 33_333, 66_667].map(Duration::from_micros) {
            for each in 1..=3u32 {
                let step = interval / (each + 1);
                let most = anchor_wait_cap(interval, each);
                let tooks: Vec<Duration> =
                    (0..=interval.as_micros() as u64).step_by(250).map(Duration::from_micros).collect();
                for &took in &tooks {
                    let shift = made_shift(took, step).min(most);
                    assert!(shift <= most && shift <= step / 2);
                    let kept = step * each + shift;
                    assert!(kept + step / 2 <= interval, "each={each} interval={interval:?} took={took:?}: kept={kept:?}");
                    for &next in &tooks {
                        let first = interval + made_shift(next, step).min(most);
                        assert!(
                            kept + step / 2 <= first,
                            "each={each} interval={interval:?} took={took:?} next={next:?}: kept={kept:?} first={first:?}"
                        );
                        if next == took {
                            assert_eq!(first - kept, interval - step * each);
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn clamp_step_bounds_low_fps_and_spikes() {
        assert_eq!(clamp_step(Duration::from_millis(1)), Duration::from_millis(4));
        assert_eq!(clamp_step(Duration::from_micros(33_333)), Duration::from_micros(33_333));
        assert_eq!(clamp_step(Duration::from_micros(66_667)), Duration::from_micros(66_667));
        assert_eq!(clamp_step(Duration::from_millis(120)), Duration::from_millis(120));
        assert_eq!(clamp_step(Duration::from_millis(250)), Duration::from_millis(160));
    }

    #[test]
    fn anchor_wait_cap_keeps_kept_before_next_present() {
        // 15 FPS (~66.7 ms), 30 FPS (~33.3 ms), 60 FPS (~16.7 ms), and clamped 160 ms.
        for interval in [
            Duration::from_micros(16_667),
            Duration::from_micros(33_333),
            Duration::from_micros(66_667),
            Duration::from_millis(160),
        ] {
            for each in 1..=3 {
                let step = interval / (each + 1);
                let cap = anchor_wait_cap(interval, each);
                let kept_at = step * each + cap;
                assert!(
                    kept_at < interval,
                    "each={each} interval={interval:?}: kept_at={kept_at:?} must stay < interval"
                );
                assert!(cap > Duration::ZERO, "each={each} interval={interval:?}: cap must be positive");
            }
        }
        // Verify concrete 2x caps at 15 FPS and 30 FPS (slot - 1 ms margin).
        assert_eq!(anchor_wait_cap(Duration::from_millis(66), 1), Duration::from_millis(32));
        assert_eq!(anchor_wait_cap(Duration::from_millis(34), 1), Duration::from_millis(16));
        // At 4x (each=3), cap stays below 1/4 interval so 4x never overflows the next present.
        assert_eq!(anchor_wait_cap(Duration::from_millis(64), 3), Duration::from_millis(15));
    }
}

#[cfg(test)]
mod card_time_tests {
    use super::{CARD_KEPT, CARD_SHOWN, Generator, ran_in_order};

    /// The card's time is summed by a mark's name: two kinds of work under
    /// one name are one row, and a name changed changes the rows a report
    /// is read by.
    #[test]
    fn each_generator_and_each_list_of_ours_has_a_card_name_of_its_own() {
        let mut names: Vec<&str> = Generator::ALL.iter().map(|g| g.card_name()).collect();
        names.extend([CARD_KEPT, CARD_SHOWN]);
        let wanted = [
            "layer: DLSS frame generation",
            "layer: FSR frame generation",
            "layer: MVFG frame generation",
            "layer: DittoSR frame generation",
            "layer: frame generation's copies of the title's picture",
            "layer: frame generation's pictures into the window",
        ];
        assert_eq!(names, wanted);
    }

    /// The profiler's row takes zones in the order the card ran them.
    #[test]
    fn lists_that_have_run_land_in_the_order_they_ran() {
        // By place: run fifth, never run, run third, still to run, run fourth.
        let sent = [5, 0, 3, 7, 4];
        assert_eq!(ran_in_order(sent.into_iter(), 6), [2, 4, 0]);
        assert_eq!(ran_in_order(sent.into_iter(), 7), [2, 4, 0, 3]);
        assert_eq!(ran_in_order(sent.into_iter(), 2), [0usize; 0]);
    }
}
