//! Why a frame was long: one record for every hitch, with what was seen.
//!
//! The run's frame times ([`crate::frametimes`]) say how many frames were
//! long, and the frame line says what a frame cost on average; neither says
//! what one long frame waited for. This does: for every frame that is long
//! by [`is_hitch`] it keeps a [`Record`] of what the layer's counters moved
//! by over that frame (waits for a pipeline, waits for the card, the
//! present, file reads, heaps made, ...), what the card's memory stood at,
//! and what the layer's threads were seen waiting for while the frame
//! stood ([`Seen`]). [`classify`] names a likely cause from that, or says
//! "unknown" with what was seen: a frame is never put down to the card
//! because it was long.
//!
//! **What a frame costs.** The counters ([`Counter`]) are relaxed atomic
//! adds on paths that already measure or wait ([`add`], [`add_since`]); a
//! few the layer keeps already are read instead ([`sample_with`]). At each
//! of the title's presents ([`Recorder::frame`]) every counter is read once
//! and kept as the next frame's base: loads and stores of atomics, no lock,
//! no allocation, no call into the system. A record is built only for a
//! frame of [`FLOOR_US`] or more.
//!
//! **A frame that does not end.** The thread that watches for stalls
//! (`larp_gpu::stall`, awake every 100 ms already) calls [`watch`]: once no
//! frame was presented for [`WATCH_FROM_US`] it notes, at each of its looks,
//! which waits the layer's threads are in. The record of the frame, when it
//! ends, has those looks; a frame that never ends is in the file as the
//! freeze under way ([`State::Frozen`]).
//!
//! **Where it goes.** `logs\freezes.txt` beside `bin\`
//! ([`crate::frametimes::logs_dir`]; the run before stays as
//! `freezes.prev.txt`), written when the title ends ([`finish`]), by the
//! live figures' thread within [`crate::live::EVERY`] of a new record
//! ([`flush_if_dirty`]: a run ended from outside still leaves its file),
//! and when the host's card is lost ([`lost`]). One `key=value` a line; a
//! record is one `freeze=` line of `key=value` pairs apart by `|`, with a
//! `#` line in words above it. [`parse`] reads it back for the launcher.
//! The file holds no path and no name of the PC or its user.
//!
//! The records kept are the worst [`WORST`] and the last [`LAST`] of the
//! run ([`Ring`]); the counts by cause are of all of them. Every hitch also
//! leaves a [`Mark`] (when, how long, its cause), the last [`MARKS`] of them
//! kept, so the launcher can draw where in the run each one fell: 16 bytes a
//! hitch, nothing on a frame that is not one.
//!
//! **A scene that is slow and stays so** is no hitch: [`slow`] keeps those
//! stretches, with the same counters and causes, in the same file.

mod slow;

pub use slow::{KEPT as SLOWS_KEPT, SLOW_US, Slow, Usual, slow_words};

use std::collections::VecDeque;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::Relaxed};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// A frame shorter than this is never a hitch (µs).
pub const FLOOR_US: u32 = 50_000;
/// A hitch is also this many times the median of the frames before it: a
/// cutscene at 30 fps, or a scene the card holds at 20, is not a run of
/// hitches.
pub const TIMES_MEDIAN: u32 = 3;
/// The frames before a frame whose median it is held against.
pub const RECENT: usize = 32;
/// Fewer frames before give no median: the floor alone decides.
pub const RECENT_LEAST: usize = 8;
/// From this long a hitch is called a freeze; a shorter one a stutter (µs).
pub const FREEZE_US: u32 = 500_000;
/// The worst and the last records kept.
pub const WORST: usize = 16;
pub const LAST: usize = 24;
/// The last marks kept ([`Mark`]): 16 bytes each, 8 KB at most.
pub const MARKS: usize = 512;
/// With no frame presented for this long, [`watch`] notes the waits (µs).
pub const WATCH_FROM_US: u64 = 250_000;
/// With no frame presented for this long, the freeze under way is written
/// to the file and said in the log (µs).
pub const OPEN_FROM_US: u64 = 2_000_000;
/// The file's name in the logs folder, and the run before's.
pub const FILE: &str = "freezes.txt";
pub const FILE_BEFORE: &str = "freezes.prev.txt";
/// The start of the log's line at the end of a run.
pub const LINE_START: &str = "freezes over the whole run";
/// Draws in a frame (or the one before it) from which it is the world, as
/// `larp_gpu::sessionwatch` tells a scene from a load or a full-screen menu.
pub const WORLD_DRAWS: u64 = 1000;

/// A count the layer keeps since the start; a record has what each moved
/// by over its frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(usize)]
pub enum Counter {
    /// Title threads' waits for a pipeline being made, and their time (µs,
    /// summed over the threads that waited).
    PipelineWaits,
    PipelineWaitUs,
    /// Pipelines the driver compiled (no cached blob), and created from
    /// their cached blobs, by any thread.
    PipelinesCompiled,
    PipelinesLoaded,
    /// The driver's time creating the pipelines a title thread waited for (µs).
    PipelineDriverUs,
    /// Time translating shaders, by any thread (µs).
    ShaderTranslateUs,
    /// Time preparing submissions on the CPU (µs).
    SubmitUs,
    /// Time the layer waited for the card (µs).
    GpuWaitUs,
    /// Time the card had nothing of the layer's queued (µs; counted where
    /// such a stretch ends).
    CardIdleUs,
    /// Time in the title's present call (µs).
    PresentUs,
    /// Bytes of title memory copied for the card.
    UploadBytes,
    /// Time copying back what shaders wrote (µs).
    CopyBackUs,
    /// Host objects made (buffers, heaps, lists, textures placed), and
    /// their bytes.
    HostObjects,
    HostObjectBytes,
    /// Heaps made on the card, and the time in the calls that made them (µs).
    HeapsMade,
    HeapMakeUs,
    /// The swap chain made, or its buffers made again.
    SwapChains,
    /// The title's file reads, their bytes and their time (µs, summed over
    /// the threads that read).
    FileReads,
    FileReadBytes,
    FileReadUs,
    /// Storage requests finished (streamed data), and their bytes.
    StorageRequests,
    StorageBytes,
    /// Save files written, and the time it took (µs).
    SaveWrites,
    SaveWriteUs,
    /// Title buffers' host copies made at their first use, and the time
    /// making them (µs).
    HostCopies,
    HostCopyUs,
    /// Streamed textures' host textures made, and the time making them (µs).
    TexturesMade,
    TextureMakeUs,
    /// Ray-tracing structures the title built, rehydrated or copied, and the
    /// time in its calls (µs, summed over its threads).
    Structures,
    StructureUs,
    /// Calls that map card memory into a buffer in use or out of it, and
    /// their time (µs).
    TileMaps,
    TileMapUs,
    /// Draws run on the host.
    Draws,
}

/// How many [`Counter`]s there are.
pub const COUNTERS: usize = Counter::Draws as usize + 1;

impl Counter {
    pub const ALL: [Counter; COUNTERS] = [
        Counter::PipelineWaits,
        Counter::PipelineWaitUs,
        Counter::PipelinesCompiled,
        Counter::PipelinesLoaded,
        Counter::PipelineDriverUs,
        Counter::ShaderTranslateUs,
        Counter::SubmitUs,
        Counter::GpuWaitUs,
        Counter::CardIdleUs,
        Counter::PresentUs,
        Counter::UploadBytes,
        Counter::CopyBackUs,
        Counter::HostObjects,
        Counter::HostObjectBytes,
        Counter::HeapsMade,
        Counter::HeapMakeUs,
        Counter::SwapChains,
        Counter::FileReads,
        Counter::FileReadBytes,
        Counter::FileReadUs,
        Counter::StorageRequests,
        Counter::StorageBytes,
        Counter::SaveWrites,
        Counter::SaveWriteUs,
        Counter::HostCopies,
        Counter::HostCopyUs,
        Counter::TexturesMade,
        Counter::TextureMakeUs,
        Counter::Structures,
        Counter::StructureUs,
        Counter::TileMaps,
        Counter::TileMapUs,
        Counter::Draws,
    ];

    /// Its key in the file.
    pub fn key(self) -> &'static str {
        match self {
            Counter::PipelineWaits => "pipeline_waits",
            Counter::PipelineWaitUs => "pipeline_wait_us",
            Counter::PipelinesCompiled => "pipelines_compiled",
            Counter::PipelinesLoaded => "pipelines_loaded",
            Counter::PipelineDriverUs => "pipeline_driver_us",
            Counter::ShaderTranslateUs => "shader_translate_us",
            Counter::SubmitUs => "submit_us",
            Counter::GpuWaitUs => "gpu_wait_us",
            Counter::CardIdleUs => "card_idle_us",
            Counter::PresentUs => "present_us",
            Counter::UploadBytes => "upload_bytes",
            Counter::CopyBackUs => "copy_back_us",
            Counter::HostObjects => "host_objects",
            Counter::HostObjectBytes => "host_object_bytes",
            Counter::HeapsMade => "heaps_made",
            Counter::HeapMakeUs => "heap_make_us",
            Counter::SwapChains => "swap_chains",
            Counter::FileReads => "file_reads",
            Counter::FileReadBytes => "file_read_bytes",
            Counter::FileReadUs => "file_read_us",
            Counter::StorageRequests => "storage_requests",
            Counter::StorageBytes => "storage_bytes",
            Counter::SaveWrites => "save_writes",
            Counter::SaveWriteUs => "save_write_us",
            Counter::HostCopies => "host_copies",
            Counter::HostCopyUs => "host_copy_us",
            Counter::TexturesMade => "textures_made",
            Counter::TextureMakeUs => "texture_make_us",
            Counter::Structures => "structures",
            Counter::StructureUs => "structure_us",
            Counter::TileMaps => "tile_maps",
            Counter::TileMapUs => "tile_map_us",
            Counter::Draws => "draws",
        }
    }
}

/// A counter on a cache line of its own: threads that count different
/// things do not take each other's line.
#[repr(align(64))]
struct Line(AtomicU64);

static TABLE: [Line; COUNTERS] = [const { Line(AtomicU64::new(0)) }; COUNTERS];

/// Counts `n` more of `counter`: one relaxed add.
#[inline]
pub fn add(counter: Counter, n: u64) {
    TABLE[counter as usize].0.fetch_add(n, Relaxed);
}

/// One more of `count`, and the time since `since` to `us`.
#[inline]
pub fn add_since(count: Counter, us: Counter, since: Instant) {
    add(count, 1);
    add(us, since.elapsed().as_micros() as u64);
}

/// What the layer reads of its own counts at each present.
static SAMPLER: OnceLock<fn(&mut [u64; COUNTERS])> = OnceLock::new();
/// What the layer reads when a record is built.
static GAUGES: OnceLock<fn() -> Gauges> = OnceLock::new();

/// The layer fills the counters it keeps itself with `sample`: called at
/// every present of the title's, so it only loads atomics.
pub fn sample_with(sample: fn(&mut [u64; COUNTERS])) {
    let _ = SAMPLER.set(sample);
}

/// The layer gives its state with `gauges`: called when a record is built
/// and when the file is written, never on a frame that is not long.
pub fn gauges_with(gauges: fn() -> Gauges) {
    let _ = GAUGES.set(gauges);
}

/// Every counter as it stands now.
fn snapshot() -> [u64; COUNTERS] {
    let mut now: [u64; COUNTERS] = std::array::from_fn(|i| TABLE[i].0.load(Relaxed));
    if let Some(sample) = SAMPLER.get() {
        sample(&mut now);
    }
    now
}

/// Whether a frame of `us` is a hitch after frames whose median was
/// `median_us` (`None`: too few frames to say): [`FLOOR_US`] or more, and
/// [`TIMES_MEDIAN`] times the median or more.
pub fn is_hitch(us: u32, median_us: Option<u32>) -> bool {
    us >= FLOOR_US && median_us.is_none_or(|m| u64::from(us) >= u64::from(m) * u64::from(TIMES_MEDIAN))
}

/// The median of `recent` (the upper of the two middle ones), if there are
/// [`RECENT_LEAST`].
pub fn median(recent: &mut [u32]) -> Option<u32> {
    if recent.len() < RECENT_LEAST {
        return None;
    }
    recent.sort_unstable();
    Some(recent[recent.len() / 2])
}

/// A wait of one of the layer's threads, as [`watch`] finds it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(usize)]
pub enum Wait {
    /// A title thread making a pipeline a draw waits for.
    PipelineMake,
    /// A title thread waiting for a pipeline another thread makes.
    PipelineWait,
    /// Waiting for the card (a fence).
    Card,
    /// Waiting for submissions sent ahead to land.
    Line,
    /// Waiting for a lock of the layer's watch over title memory.
    MemoryLock,
    /// Waiting to read title memory, or to change its mapping.
    Mapping,
}

/// How many [`Wait`]s there are.
pub const WAITS: usize = Wait::Mapping as usize + 1;

impl Wait {
    pub const ALL: [Wait; WAITS] =
        [Wait::PipelineMake, Wait::PipelineWait, Wait::Card, Wait::Line, Wait::MemoryLock, Wait::Mapping];

    /// Its key in the file.
    pub fn key(self) -> &'static str {
        match self {
            Wait::PipelineMake => "seen_pipeline_make",
            Wait::PipelineWait => "seen_pipeline_wait",
            Wait::Card => "seen_card_wait",
            Wait::Line => "seen_line_wait",
            Wait::MemoryLock => "seen_memory_lock",
            Wait::Mapping => "seen_mapping_wait",
        }
    }

    fn words(self) -> &'static str {
        match self {
            Wait::PipelineMake => "making a pipeline",
            Wait::PipelineWait => "waiting for a pipeline",
            Wait::Card => "waiting for the card",
            Wait::Line => "waiting for submissions to land",
            Wait::MemoryLock => "waiting for the memory watch's lock",
            Wait::Mapping => "waiting at title memory's mapping",
        }
    }
}

/// What [`watch`] saw while a frame stood: its looks (one every 100 ms from
/// [`WATCH_FROM_US`]), and in how many of them a thread was in each wait.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Seen {
    pub looks: u32,
    pub waits: [u32; WAITS],
}

/// The layer's state when a record was built; `None` where it is not known.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Gauges {
    /// The card's own memory in use and its budget, by the system's count
    /// as the layer last asked (MB).
    pub vram_used_mb: Option<u64>,
    pub vram_budget_mb: Option<u64>,
    /// The title's streamed pool in use and its budget (MB).
    pub pool_used_mb: Option<u64>,
    pub pool_budget_mb: Option<u64>,
    /// The streaming pressure's level (0: none).
    pub pressure: Option<u64>,
    /// Pipelines queued and not made yet.
    pub pipelines_queued: Option<u64>,
    /// The memory Windows could still commit (MB).
    pub commit_free_mb: Option<u64>,
    /// The host's device is removed.
    pub device_lost: bool,
    /// The card's clock runs ([`Counter::CardIdleUs`] means something).
    pub card_clock: bool,
}

/// One hitch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Record {
    /// When the frame ended, in ms since the title's first present.
    pub at_ms: u64,
    /// The frame's time, the one before it and the median before it (µs;
    /// 0: none).
    pub us: u32,
    pub before_us: u32,
    pub median_us: u32,
    /// Draws in the frame before.
    pub draws_before: u64,
    /// What each counter moved by over the frame.
    pub delta: [u64; COUNTERS],
    pub gauges: Gauges,
    pub seen: Seen,
}

impl Record {
    fn of(&self, counter: Counter) -> u64 {
        self.delta[counter as usize]
    }

    /// Whether the frame was of the world: [`WORLD_DRAWS`] in it or in the
    /// frame before. Otherwise a load, a full-screen menu or a cut to black.
    pub fn in_world(&self) -> bool {
        self.of(Counter::Draws).max(self.draws_before) >= WORLD_DRAWS
    }

    /// A freeze, not a stutter.
    pub fn is_freeze(&self) -> bool {
        self.us >= FREEZE_US
    }
}

/// What a hitch is put down to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Cause {
    /// The host's device was removed.
    DeviceLost,
    /// A title thread waited while the driver compiled a pipeline that had
    /// no cached blob.
    ShaderCompile,
    /// A title thread waited for a pipeline that was made from its blob (or
    /// for its shaders' translation).
    PipelineCreation,
    /// The card's memory in use was over its budget while the card was waited
    /// for.
    MemoryBudget,
    /// The layer waited for the card, or the present did.
    GpuWait,
    /// The title's file reads.
    DiskRead,
    /// A save written.
    SaveWrite,
    /// Heaps made on the card, or title buffers' host copies made.
    HeapAllocation,
    /// Streamed textures made on the host, or the layer's CPU time preparing
    /// submissions with streamed data copied for the card.
    Streaming,
    /// The layer's CPU time preparing submissions, without.
    LayerCpu,
    /// The layer's threads waiting at its own locks.
    LayerLock,
    /// Nothing the layer measures took the time, and the card stood idle:
    /// the title's own threads, or the system.
    UnknownCpu,
    /// Nothing the layer measures took the time.
    Unknown,
}

impl Cause {
    pub const ALL: [Cause; 13] = [
        Cause::DeviceLost,
        Cause::ShaderCompile,
        Cause::PipelineCreation,
        Cause::MemoryBudget,
        Cause::GpuWait,
        Cause::DiskRead,
        Cause::SaveWrite,
        Cause::HeapAllocation,
        Cause::Streaming,
        Cause::LayerCpu,
        Cause::LayerLock,
        Cause::UnknownCpu,
        Cause::Unknown,
    ];

    /// Its key in the file.
    pub fn key(self) -> &'static str {
        match self {
            Cause::DeviceLost => "device_lost",
            Cause::ShaderCompile => "shader_compile",
            Cause::PipelineCreation => "pipeline_creation",
            Cause::MemoryBudget => "memory_budget",
            Cause::GpuWait => "gpu_wait",
            Cause::DiskRead => "disk_read",
            Cause::SaveWrite => "save_write",
            Cause::HeapAllocation => "heap_allocation",
            Cause::Streaming => "texture_streaming",
            Cause::LayerCpu => "layer_cpu",
            Cause::LayerLock => "layer_lock",
            Cause::UnknownCpu => "unknown_cpu",
            Cause::Unknown => "unknown",
        }
    }

    pub fn from_key(key: &str) -> Option<Cause> {
        Cause::ALL.into_iter().find(|c| c.key() == key)
    }

    /// The cause in words, as the log and the file's `#` lines say it.
    pub fn words(self) -> &'static str {
        match self {
            Cause::DeviceLost => "graphics device lost",
            Cause::ShaderCompile => "shader compile",
            Cause::PipelineCreation => "pipeline creation",
            Cause::MemoryBudget => "memory budget",
            Cause::GpuWait => "GPU wait/present",
            Cause::DiskRead => "disk read",
            Cause::SaveWrite => "save write",
            Cause::HeapAllocation => "GPU memory allocation",
            Cause::Streaming => "texture streaming",
            Cause::LayerCpu => "layer CPU work",
            Cause::LayerLock => "layer lock wait",
            Cause::UnknownCpu => "unknown: CPU side",
            Cause::Unknown => "unknown",
        }
    }
}

/// What [`classify`] says of a record.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Verdict {
    pub cause: Cause,
    /// The share of the frame's time the evidence for the cause covers, in
    /// percent (0 for the unknown ones).
    pub share: u32,
}

/// From this share of a frame's time a measured wait is the frame's cause.
const CAUSE_SHARE: u32 = 40;
/// From this share of the looks a wait seen is the frame's cause, with at
/// least [`SEEN_LEAST`] looks.
const SEEN_SHARE: u32 = 50;
const SEEN_LEAST: u32 = 3;
/// The card idle for this share of a frame: the frame did not wait for it.
const IDLE_SHARE: u32 = 60;
/// Bytes copied or streamed in a frame from which its CPU time preparing
/// submissions is put down to streaming.
const STREAMING_BYTES: u64 = 16 << 20;

/// `part` of `whole` in percent, at most 100.
fn share(part: u64, whole: u64) -> u32 {
    part.saturating_mul(100).checked_div(whole).map_or(0, |p| p.min(100) as u32)
}

/// The likely cause of `r`, from what was measured over its frame; one of
/// the unknown ones where no measured wait covers [`CAUSE_SHARE`] of it.
///
/// In order: a lost device; else the measured wait with the largest share
/// of the frame's time, if that is [`CAUSE_SHARE`] or more (a wait for a
/// pipeline is a shader compile where the driver compiled one meanwhile; a
/// wait for the card is the memory budget where the card's memory was over
/// it); else a wait the layer's threads were seen in for [`SEEN_SHARE`] of
/// the looks; else unknown, "CPU side" where the card's clock says it stood
/// idle for [`IDLE_SHARE`] of the frame.
pub fn classify(r: &Record) -> Verdict {
    if r.gauges.device_lost {
        return Verdict { cause: Cause::DeviceLost, share: 100 };
    }
    let frame = u64::from(r.us);
    let of = |c: Counter| share(r.of(c), frame);
    let over_budget = matches!((r.gauges.vram_used_mb, r.gauges.vram_budget_mb), (Some(used), Some(budget)) if budget > 0 && used > budget);
    let pipeline = if r.of(Counter::PipelinesCompiled) > 0 { Cause::ShaderCompile } else { Cause::PipelineCreation };
    let card = if over_budget { Cause::MemoryBudget } else { Cause::GpuWait };
    // Preparing submissions is streaming where streamed data went through
    // it, or where making streamed textures was half of it.
    let streamed = r.of(Counter::UploadBytes).max(r.of(Counter::StorageBytes)) >= STREAMING_BYTES
        || (r.of(Counter::TexturesMade) > 0 && r.of(Counter::TextureMakeUs) >= r.of(Counter::SubmitUs) / 2);
    // The waits measured, each with its share of the frame. Making textures
    // and host copies can lie inside the submissions' preparing: each is
    // held against the frame on its own, never added to it.
    let measured = [
        (pipeline, of(Counter::PipelineWaitUs)),
        (card, share(r.of(Counter::GpuWaitUs) + r.of(Counter::PresentUs), frame)),
        (Cause::DiskRead, of(Counter::FileReadUs)),
        (Cause::SaveWrite, of(Counter::SaveWriteUs)),
        (Cause::HeapAllocation, share(r.of(Counter::HeapMakeUs) + r.of(Counter::HostCopyUs), frame)),
        (Cause::Streaming, of(Counter::TextureMakeUs)),
        (if streamed { Cause::Streaming } else { Cause::LayerCpu }, of(Counter::SubmitUs)),
    ];
    // The largest; the first of equals, in the order above.
    let mut best = measured[0];
    for m in measured {
        if m.1 > best.1 {
            best = m;
        }
    }
    if best.1 >= CAUSE_SHARE {
        return Verdict { cause: best.0, share: best.1 };
    }
    let idle = r.gauges.card_clock && of(Counter::CardIdleUs) >= IDLE_SHARE;
    if r.seen.looks >= SEEN_LEAST {
        let seen = |w: Wait| share(u64::from(r.seen.waits[w as usize]), u64::from(r.seen.looks));
        // A thread seen waiting for the card says nothing of a frame the
        // card's clock found it idle for: that wait was not the frame's.
        let card_seen = if idle { 0 } else { seen(Wait::Card).max(seen(Wait::Line)) };
        let by_wait = [
            (pipeline, seen(Wait::PipelineMake).max(seen(Wait::PipelineWait))),
            (card, card_seen),
            (Cause::LayerLock, seen(Wait::MemoryLock).max(seen(Wait::Mapping))),
        ];
        let mut best = by_wait[0];
        for w in by_wait {
            if w.1 > best.1 {
                best = w;
            }
        }
        if best.1 >= SEEN_SHARE {
            return Verdict { cause: best.0, share: best.1 };
        }
    }
    Verdict { cause: if idle { Cause::UnknownCpu } else { Cause::Unknown }, share: 0 }
}

/// `us` as milliseconds with one decimal.
fn ms(us: u64) -> String {
    format!("{}.{}", us / 1000, us % 1000 / 100)
}

/// `at_ms` as `h:mm:ss` into the run.
fn clock(at_ms: u64) -> String {
    let s = at_ms / 1000;
    format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
}

/// What was seen over `r`'s frame, in words: only what moved.
pub fn evidence(r: &Record) -> String {
    let of = |c: Counter| r.of(c);
    let mb = |bytes: u64| format!("{}.{}", bytes >> 20, ((bytes & 0xf_ffff) * 10) >> 20);
    let mut parts: Vec<String> = Vec::new();
    if of(Counter::PipelineWaits) + of(Counter::PipelinesCompiled) + of(Counter::PipelinesLoaded) > 0 {
        parts.push(format!(
            "pipelines: title threads waited {} ms in {} waits, {} compiled by the driver and {} made from the cache meanwhile ({} ms in the driver for those waited for){}",
            ms(of(Counter::PipelineWaitUs)),
            of(Counter::PipelineWaits),
            of(Counter::PipelinesCompiled),
            of(Counter::PipelinesLoaded),
            ms(of(Counter::PipelineDriverUs)),
            r.gauges.pipelines_queued.map(|n| format!(", {n} still queued")).unwrap_or_default(),
        ));
    }
    if of(Counter::ShaderTranslateUs) >= 1000 {
        parts.push(format!("shaders translated for {} ms", ms(of(Counter::ShaderTranslateUs))));
    }
    {
        let mut card = format!(
            "card: waited for {} ms, the present took {} ms, submissions prepared for {} ms",
            ms(of(Counter::GpuWaitUs)),
            ms(of(Counter::PresentUs)),
            ms(of(Counter::SubmitUs)),
        );
        if r.gauges.card_clock {
            let _ = write!(card, ", the card idle {} ms", ms(of(Counter::CardIdleUs).min(u64::from(r.us))));
        }
        if of(Counter::CopyBackUs) >= 1000 {
            let _ = write!(card, ", {} ms copying back", ms(of(Counter::CopyBackUs)));
        }
        parts.push(card);
    }
    if of(Counter::FileReads) > 0 {
        parts.push(format!(
            "files: {} reads, {} MB, {} ms (summed over threads)",
            of(Counter::FileReads),
            mb(of(Counter::FileReadBytes)),
            ms(of(Counter::FileReadUs)),
        ));
    }
    if of(Counter::StorageRequests) > 0 || of(Counter::UploadBytes) >= 1 << 20 || of(Counter::TexturesMade) > 0 {
        let mut streaming = format!(
            "streaming: {} storage requests, {} MB; {} MB copied for the card",
            of(Counter::StorageRequests),
            mb(of(Counter::StorageBytes)),
            mb(of(Counter::UploadBytes)),
        );
        if of(Counter::TexturesMade) > 0 {
            let _ = write!(streaming, "; {} textures made in {} ms", of(Counter::TexturesMade), ms(of(Counter::TextureMakeUs)));
        }
        parts.push(streaming);
    }
    if of(Counter::Structures) + of(Counter::TileMaps) > 0 {
        parts.push(format!(
            "ray tracing: {} structures built or copied in {} ms; {} mappings of card memory in {} ms",
            of(Counter::Structures),
            ms(of(Counter::StructureUs)),
            of(Counter::TileMaps),
            ms(of(Counter::TileMapUs)),
        ));
    }
    if of(Counter::SaveWrites) > 0 {
        parts.push(format!("saves: {} written in {} ms", of(Counter::SaveWrites), ms(of(Counter::SaveWriteUs))));
    }
    if of(Counter::HeapsMade) > 0 || of(Counter::HostObjects) > 0 || of(Counter::HostCopies) > 0 {
        let mut made = format!(
            "memory made: {} heaps in {} ms, {} host objects ({} MB)",
            of(Counter::HeapsMade),
            ms(of(Counter::HeapMakeUs)),
            of(Counter::HostObjects),
            mb(of(Counter::HostObjectBytes)),
        );
        if of(Counter::HostCopies) > 0 {
            let _ = write!(made, ", {} buffer copies in {} ms", of(Counter::HostCopies), ms(of(Counter::HostCopyUs)));
        }
        parts.push(made);
    }
    if of(Counter::SwapChains) > 0 {
        parts.push("the swap chain was made again".to_owned());
    }
    if let (Some(used), Some(budget)) = (r.gauges.vram_used_mb, r.gauges.vram_budget_mb) {
        let mut memory = format!("card memory {used} of {budget} MB");
        if let (Some(used), Some(budget)) = (r.gauges.pool_used_mb, r.gauges.pool_budget_mb) {
            let _ = write!(memory, ", streamed pool {used} of {budget} MB");
        }
        if let Some(level) = r.gauges.pressure.filter(|&l| l > 0) {
            let _ = write!(memory, ", streaming pressure {level}");
        }
        if let Some(free) = r.gauges.commit_free_mb {
            let _ = write!(memory, ", {free} MB of commit left");
        }
        parts.push(memory);
    }
    if r.seen.looks > 0 {
        let waits: Vec<String> = Wait::ALL
            .into_iter()
            .filter(|&w| r.seen.waits[w as usize] > 0)
            .map(|w| format!("{} in {}", w.words(), r.seen.waits[w as usize]))
            .collect();
        parts.push(format!(
            "seen while it stood ({} looks): {}",
            r.seen.looks,
            if waits.is_empty() { "no thread of the layer's waiting".to_owned() } else { waits.join(", ") }
        ));
    }
    parts.join("; ")
}

/// `r` in one line of words: when, how long, the cause and the evidence.
pub fn words(r: &Record) -> String {
    let v = classify(r);
    let share = if v.share > 0 { format!(" ({}% of the frame)", v.share) } else { String::new() };
    format!(
        "at {} a frame of {} ms (the one before {} ms, median {} ms), {}: {}{share}; {}",
        clock(r.at_ms),
        ms(u64::from(r.us)),
        ms(u64::from(r.before_us)),
        ms(u64::from(r.median_us)),
        if r.in_world() { "in the world" } else { "at a load or a menu (few draws)" },
        v.cause.words(),
        evidence(r),
    )
}

/// Where in the run a hitch fell, how long it was and its cause: what the
/// run's timeline is drawn from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Mark {
    /// When the frame ended, in ms since the title's first present.
    pub at_ms: u64,
    /// The frame's time (µs).
    pub us: u32,
    /// [`classify`]'s cause of its record.
    pub cause: Cause,
    /// Of the world ([`Record::in_world`]), not a load or a menu.
    pub world: bool,
}

impl Mark {
    /// The mark of `r`.
    pub fn of(r: &Record) -> Mark {
        Mark { at_ms: r.at_ms, us: r.us, cause: classify(r).cause, world: r.in_world() }
    }

    /// A freeze, not a stutter.
    pub fn is_freeze(&self) -> bool {
        self.us >= FREEZE_US
    }

    /// As the file's `marks=` line has it: `at_ms:us:cause:w` (`l` for a
    /// load or a menu).
    fn word(&self) -> String {
        format!("{}:{}:{}:{}", self.at_ms, self.us, self.cause.key(), if self.world { 'w' } else { 'l' })
    }

    /// One of [`Mark::word`]; none without its time or a cause known.
    fn from_word(word: &str) -> Option<Mark> {
        let mut parts = word.split(':');
        let at_ms = parts.next()?.parse().ok()?;
        let us = parts.next()?.parse().ok().filter(|&us: &u32| us > 0)?;
        let cause = Cause::from_key(parts.next()?)?;
        let world = parts.next() != Some("l");
        Some(Mark { at_ms, us, cause, world })
    }
}

/// The records kept and the counts of all of them.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Ring {
    /// The longest [`WORST`], longest first.
    worst: Vec<Record>,
    /// The last [`LAST`], oldest first.
    last: VecDeque<Record>,
    /// Of every record pushed: freezes, stutters, the longest (µs), and
    /// per [`Cause::ALL`] how many and their time together (µs).
    pub freezes: u64,
    pub stutters: u64,
    pub longest_us: u32,
    pub by_cause: [(u64, u64); Cause::ALL.len()],
    /// Of them, those not in the world.
    pub at_loads: u64,
    /// The last [`MARKS`], oldest first.
    marks: VecDeque<Mark>,
}

impl Ring {
    pub const fn new() -> Ring {
        Ring {
            worst: Vec::new(),
            last: VecDeque::new(),
            freezes: 0,
            stutters: 0,
            longest_us: 0,
            by_cause: [(0, 0); Cause::ALL.len()],
            at_loads: 0,
            marks: VecDeque::new(),
        }
    }

    /// Counts `r` and keeps it while it is among the worst or the last.
    pub fn push(&mut self, r: Record) {
        if r.is_freeze() {
            self.freezes += 1;
        } else {
            self.stutters += 1;
        }
        self.longest_us = self.longest_us.max(r.us);
        if !r.in_world() {
            self.at_loads += 1;
        }
        let mark = Mark::of(&r);
        if let Some(i) = Cause::ALL.iter().position(|&c| c == mark.cause) {
            self.by_cause[i].0 += 1;
            self.by_cause[i].1 += u64::from(r.us);
        }
        // Room for all of them at the first: no growing later.
        if self.marks.capacity() == 0 {
            self.marks.reserve_exact(MARKS);
        }
        if self.marks.len() == MARKS {
            self.marks.pop_front();
        }
        self.marks.push_back(mark);
        // Among the worst: before the first shorter one (an equal one stays
        // behind the earlier).
        let at = self.worst.iter().position(|w| w.us < r.us).unwrap_or(self.worst.len());
        if at < WORST {
            self.worst.insert(at, r.clone());
            self.worst.truncate(WORST);
        }
        if self.last.len() == LAST {
            self.last.pop_front();
        }
        self.last.push_back(r);
    }

    /// Every record pushed.
    pub fn count(&self) -> u64 {
        self.freezes + self.stutters
    }

    /// The worst kept, longest first.
    pub fn worst(&self) -> &[Record] {
        &self.worst
    }

    /// The marks kept, oldest first.
    pub fn marks(&self) -> impl Iterator<Item = &Mark> {
        self.marks.iter()
    }

    /// The records kept, each once, in the run's order.
    pub fn kept(&self) -> Vec<Record> {
        let mut all: Vec<Record> = self.last.iter().cloned().collect();
        for w in &self.worst {
            if !all.iter().any(|r| r.at_ms == w.at_ms && r.us == w.us) {
                all.push(w.clone());
            }
        }
        all.sort_by_key(|r| r.at_ms);
        all
    }
}

/// How the run stood when the file was written.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    /// The title runs: a file left so says the run was ended from outside
    /// (the launcher's Stop, a crash, the title's own watchdog).
    Running,
    /// No frame for this many ms when it was written.
    Frozen(u64),
    /// The host's device was lost.
    Lost,
    /// The title ended.
    Ended,
}

/// The file, as written and as read back.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Report {
    pub state: State,
    /// When it was written, in seconds since 1970 (0: not known).
    pub written: u64,
    pub build: Option<String>,
    pub gpu: Option<String>,
    /// How long the title had presented for, in seconds.
    pub played_s: u64,
    pub freezes: u64,
    pub stutters: u64,
    pub at_loads: u64,
    pub longest_us: u32,
    /// Per cause with a record: how many, and their time together (µs).
    pub by_cause: Vec<(Cause, u64, u64)>,
    /// What the layer's threads were seen waiting for in the freeze under
    /// way ([`State::Frozen`]).
    pub frozen_seen: Seen,
    /// The records kept, in the run's order.
    pub records: Vec<Record>,
    /// The marks kept ([`MARKS`] at most, the last), in the run's order;
    /// none in a file written before they were.
    pub marks: Vec<Mark>,
    /// Stretches held under 25 fps in the world: how many, their time
    /// together (ms), and those kept, in the run's order.
    pub slow_count: u64,
    pub slow_ms: u64,
    pub slows: Vec<Slow>,
}

impl Report {
    /// The report of `ring` with nothing else known.
    pub fn of(ring: &Ring, state: State) -> Report {
        Report {
            state,
            written: 0,
            build: None,
            gpu: None,
            played_s: 0,
            freezes: ring.freezes,
            stutters: ring.stutters,
            at_loads: ring.at_loads,
            longest_us: ring.longest_us,
            by_cause: Cause::ALL
                .into_iter()
                .zip(ring.by_cause)
                .filter(|(_, (n, _))| *n > 0)
                .map(|(c, (n, us))| (c, n, us))
                .collect(),
            frozen_seen: Seen::default(),
            records: ring.kept(),
            marks: ring.marks().copied().collect(),
            slow_count: 0,
            slow_ms: 0,
            slows: Vec::new(),
        }
    }

    /// The causes with a record, the most time first.
    pub fn causes(&self) -> Vec<(Cause, u64, u64)> {
        let mut causes = self.by_cause.clone();
        causes.sort_by(|a, b| b.2.cmp(&a.2).then(a.0.cmp(&b.0)));
        causes
    }

    /// The log's line at the end of a run.
    pub fn line(&self) -> String {
        let mut line = format!(
            "{LINE_START} (frames of {} ms or more that were {TIMES_MEDIAN} times the median before them): {} of half a \
             second or more, {} shorter, {} of them at a load or a menu; longest {} ms",
            FLOOR_US / 1000,
            self.freezes,
            self.stutters,
            self.at_loads,
            ms(u64::from(self.longest_us)),
        );
        let causes: Vec<String> =
            self.causes().iter().map(|(c, n, us)| format!("{} {n} ({} ms)", c.words(), ms(*us))).collect();
        if !causes.is_empty() {
            let _ = write!(line, "; by likely cause: {}", causes.join(", "));
        }
        if self.freezes + self.stutters > 0 {
            let _ = write!(line, "; each is in logs\\{FILE}");
        }
        if self.slow_count > 0 {
            let _ = write!(
                line,
                "; held under {} fps in the world {} times, {} s in all",
                1_000_000 / SLOW_US,
                self.slow_count,
                self.slow_ms / 1000
            );
        }
        line
    }
}

/// One value on one line, with nothing a record's line is cut at.
fn clean(value: &str) -> String {
    value.chars().map(|c| if c.is_control() || c == '|' { ' ' } else { c }).collect::<String>().trim().to_string()
}

fn state_key(state: State) -> String {
    match state {
        State::Running => "running".to_owned(),
        State::Frozen(_) => "frozen".to_owned(),
        State::Lost => "device_lost".to_owned(),
        State::Ended => "ended".to_owned(),
    }
}

/// A record's `freeze=` line: `key=value` pairs apart by `|`, only what is
/// not zero or unknown.
fn record_line(r: &Record) -> String {
    let v = classify(r);
    let mut parts = vec![
        format!("at_ms={}", r.at_ms),
        format!("us={}", r.us),
        format!("before_us={}", r.before_us),
        format!("median_us={}", r.median_us),
        format!("scene={}", if r.in_world() { "world" } else { "load" }),
        format!("cause={}", v.cause.key()),
        format!("share={}", v.share),
    ];
    if r.draws_before > 0 {
        parts.push(format!("draws_before={}", r.draws_before));
    }
    for c in Counter::ALL {
        if r.of(c) > 0 {
            parts.push(format!("{}={}", c.key(), r.of(c)));
        }
    }
    let g = &r.gauges;
    for (key, value) in [
        ("vram_used_mb", g.vram_used_mb),
        ("vram_budget_mb", g.vram_budget_mb),
        ("pool_used_mb", g.pool_used_mb),
        ("pool_budget_mb", g.pool_budget_mb),
        ("pressure", g.pressure),
        ("pipelines_queued", g.pipelines_queued),
        ("commit_free_mb", g.commit_free_mb),
    ] {
        if let Some(v) = value {
            parts.push(format!("{key}={v}"));
        }
    }
    if g.device_lost {
        parts.push("device_lost=1".to_owned());
    }
    if g.card_clock {
        parts.push("card_clock=1".to_owned());
    }
    if r.seen.looks > 0 {
        parts.push(format!("seen={}", r.seen.looks));
        for w in Wait::ALL {
            if r.seen.waits[w as usize] > 0 {
                parts.push(format!("{}={}", w.key(), r.seen.waits[w as usize]));
            }
        }
    }
    parts.join("|")
}

/// The file's text.
pub fn text(report: &Report) -> String {
    let mut out = String::from("# LarpCity V2 freezes: every long frame of the last run, with what was seen over it\nversion=1\n");
    let mut key = |k: &str, v: String| {
        let _ = writeln!(out, "{k}={v}");
    };
    key("state", state_key(report.state));
    if let State::Frozen(ms) = report.state {
        key("frozen_ms", ms.to_string());
        if report.frozen_seen.looks > 0 {
            key("frozen_seen", report.frozen_seen.looks.to_string());
            for w in Wait::ALL {
                if report.frozen_seen.waits[w as usize] > 0 {
                    key(&format!("frozen_{}", w.key()), report.frozen_seen.waits[w as usize].to_string());
                }
            }
        }
    }
    if report.written > 0 {
        key("written", crate::bench::rfc3339(UNIX_EPOCH + Duration::from_secs(report.written)));
        key("written_unix", report.written.to_string());
    }
    for (k, v) in [("build", &report.build), ("gpu", &report.gpu)] {
        if let Some(v) = v.as_deref().map(clean).filter(|v| !v.is_empty()) {
            key(k, v);
        }
    }
    key("played_s", report.played_s.to_string());
    key("floor_ms", (FLOOR_US / 1000).to_string());
    key("times_median", TIMES_MEDIAN.to_string());
    key("freeze_from_ms", (FREEZE_US / 1000).to_string());
    key("freezes", report.freezes.to_string());
    key("stutters", report.stutters.to_string());
    key("at_loads", report.at_loads.to_string());
    key("longest_us", report.longest_us.to_string());
    for (cause, n, us) in &report.by_cause {
        key(&format!("cause.{}", cause.key()), format!("{n}|{us}"));
    }
    if report.slow_count > 0 {
        key("slow_stretches", report.slow_count.to_string());
        key("slow_ms", report.slow_ms.to_string());
    }
    if !report.marks.is_empty() {
        let _ = writeln!(
            out,
            "# every hitch (the last {MARKS}), in the run's order: at_ms:us:cause:w (in the world) or l (a load or a menu)"
        );
        let words: Vec<String> = report.marks.iter().map(Mark::word).collect();
        let _ = writeln!(out, "marks={}", words.join(" "));
    }
    if !report.records.is_empty() {
        let _ = writeln!(
            out,
            "# the {WORST} longest and the last {LAST}, in the run's order; times are into the run, since the first frame"
        );
    }
    for r in &report.records {
        let _ = writeln!(out, "# {}", words(r));
        let _ = writeln!(out, "freeze={}", record_line(r));
    }
    if !report.slows.is_empty() {
        let _ = writeln!(
            out,
            "# stretches held under {} fps in the world (the {SLOWS_KEPT} that lost the most time), in the run's order",
            1_000_000 / SLOW_US
        );
    }
    for s in &report.slows {
        let _ = writeln!(out, "# {}", slow_words(s));
        let _ = writeln!(out, "slow={}", slow::slow_line(s));
    }
    out
}

/// A record from its `freeze=` line's value; none without its time.
fn parse_record(line: &str) -> Option<Record> {
    let mut r = Record {
        at_ms: 0,
        us: 0,
        before_us: 0,
        median_us: 0,
        draws_before: 0,
        delta: [0; COUNTERS],
        gauges: Gauges::default(),
        seen: Seen::default(),
    };
    for part in line.split('|') {
        let Some((key, value)) = part.split_once('=') else { continue };
        let (key, value) = (key.trim(), value.trim());
        let Ok(n) = value.parse::<u64>() else { continue };
        let short = u32::try_from(n).unwrap_or(u32::MAX);
        match key {
            "at_ms" => r.at_ms = n,
            "us" => r.us = short,
            "before_us" => r.before_us = short,
            "median_us" => r.median_us = short,
            "draws_before" => r.draws_before = n,
            "vram_used_mb" => r.gauges.vram_used_mb = Some(n),
            "vram_budget_mb" => r.gauges.vram_budget_mb = Some(n),
            "pool_used_mb" => r.gauges.pool_used_mb = Some(n),
            "pool_budget_mb" => r.gauges.pool_budget_mb = Some(n),
            "pressure" => r.gauges.pressure = Some(n),
            "pipelines_queued" => r.gauges.pipelines_queued = Some(n),
            "commit_free_mb" => r.gauges.commit_free_mb = Some(n),
            "device_lost" => r.gauges.device_lost = n != 0,
            "card_clock" => r.gauges.card_clock = n != 0,
            "seen" => r.seen.looks = short,
            _ => {
                if let Some(c) = Counter::ALL.into_iter().find(|c| c.key() == key) {
                    r.delta[c as usize] = n;
                } else if let Some(w) = Wait::ALL.into_iter().find(|w| w.key() == key) {
                    r.seen.waits[w as usize] = short;
                }
            }
        }
    }
    (r.us > 0).then_some(r)
}

/// The file read back; `None` where it is not one (no `version` it knows).
/// Read leniently: `#` lines and keys it does not know are skipped, and a
/// value that does not read as its kind is left out alone. A record's cause
/// is not read: it follows from the record ([`classify`]).
pub fn parse(text: &str) -> Option<Report> {
    let mut report = Report::of(&Ring::new(), State::Running);
    let mut version = None;
    let mut frozen_ms = 0;
    for line in text.lines() {
        let line = line.trim_start_matches('\u{feff}').trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let Some((key, value)) = line.split_once('=') else { continue };
        let (key, value) = (key.trim(), value.trim());
        let number = || value.parse::<u64>().ok();
        match key {
            "version" => version = number(),
            "state" => {
                report.state = match value {
                    "frozen" => State::Frozen(frozen_ms),
                    "device_lost" => State::Lost,
                    "ended" => State::Ended,
                    _ => State::Running,
                }
            }
            "frozen_ms" => {
                frozen_ms = number().unwrap_or(0);
                if let State::Frozen(ms) = &mut report.state {
                    *ms = frozen_ms;
                }
            }
            "frozen_seen" => report.frozen_seen.looks = number().and_then(|n| u32::try_from(n).ok()).unwrap_or(0),
            "written_unix" => report.written = number().unwrap_or(0),
            "build" => report.build = Some(clean(value)).filter(|v| !v.is_empty()),
            "gpu" => report.gpu = Some(clean(value)).filter(|v| !v.is_empty()),
            "played_s" => report.played_s = number().unwrap_or(0),
            "freezes" => report.freezes = number().unwrap_or(0),
            "stutters" => report.stutters = number().unwrap_or(0),
            "at_loads" => report.at_loads = number().unwrap_or(0),
            "longest_us" => report.longest_us = number().and_then(|n| u32::try_from(n).ok()).unwrap_or(0),
            "freeze" => {
                if let Some(r) = parse_record(value) {
                    report.records.push(r);
                }
            }
            "slow_stretches" => report.slow_count = number().unwrap_or(0),
            "slow_ms" => report.slow_ms = number().unwrap_or(0),
            "slow" => report.slows.extend(slow::parse_slow(value)),
            "marks" => report.marks.extend(value.split_whitespace().filter_map(Mark::from_word).take(MARKS)),
            _ => {
                if let Some(cause) = key.strip_prefix("cause.").and_then(Cause::from_key) {
                    if let Some((n, us)) = value.split_once('|')
                        && let (Ok(n), Ok(us)) = (n.trim().parse::<u64>(), us.trim().parse::<u64>())
                        && !report.by_cause.iter().any(|(c, ..)| *c == cause)
                    {
                        report.by_cause.push((cause, n, us));
                    }
                } else if let Some(w) =
                    key.strip_prefix("frozen_").and_then(|k| Wait::ALL.into_iter().find(|w| w.key() == k))
                {
                    report.frozen_seen.waits[w as usize] = number().and_then(|n| u32::try_from(n).ok()).unwrap_or(0);
                }
            }
        }
    }
    (version == Some(1)).then_some(report)
}

/// The freeze under way, as [`watch`] keeps it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
struct Standing {
    /// The present it began at ([`Recorder::presented`]'s value).
    since: u64,
    /// How long no frame was presented, at the last look (µs).
    us: u64,
    seen: Seen,
    /// Said in the log.
    said: bool,
}

/// The hitch recorder of a run.
pub struct Recorder {
    /// Every counter as the last present found it.
    base: [AtomicU64; COUNTERS],
    /// The last [`RECENT`] frames' times (µs), and how many were counted.
    recent: [AtomicU32; RECENT],
    counted: AtomicU64,
    /// Draws in the last frame.
    draws: AtomicU64,
    /// When the last frame was presented: µs since the first, plus one (0:
    /// none yet).
    presented: AtomicU64,
    ring: Mutex<Ring>,
    standing: Mutex<Standing>,
    /// A record or a freeze under way the file does not have yet.
    dirty: AtomicBool,
    /// When the next look at the frame rate is due (µs since the title's
    /// first present), and the slow stretches. Only the thread that
    /// presents stores the time.
    look_at: AtomicU64,
    slows: Mutex<slow::Slows>,
}

impl Default for Recorder {
    fn default() -> Self {
        Self::new()
    }
}

impl Recorder {
    pub const fn new() -> Recorder {
        Recorder {
            base: [const { AtomicU64::new(0) }; COUNTERS],
            recent: [const { AtomicU32::new(0) }; RECENT],
            counted: AtomicU64::new(0),
            draws: AtomicU64::new(0),
            presented: AtomicU64::new(0),
            ring: Mutex::new(Ring::new()),
            standing: Mutex::new(Standing { since: 0, us: 0, seen: Seen { looks: 0, waits: [0; WAITS] }, said: false }),
            dirty: AtomicBool::new(false),
            look_at: AtomicU64::new(0),
            slows: Mutex::new(slow::Slows::new()),
        }
    }

    /// The title presented `since` after its first present, `us` after its
    /// present before, with the counters at `now`. Returns the record made
    /// of the frame, if it was a hitch.
    ///
    /// A frame under [`FLOOR_US`] costs the stores of `now` as the next
    /// frame's base and four more; nothing else.
    pub fn frame(&self, since: Duration, us: u32, now: &[u64; COUNTERS], gauges: impl FnOnce() -> Gauges) -> Option<Record> {
        let counted = self.counted.load(Relaxed);
        let draws = Counter::Draws as usize;
        let drawn = now[draws].saturating_sub(self.base[draws].load(Relaxed));
        // The first frame counted has no base to be held against.
        let record = (us >= FLOOR_US && counted > 0).then(|| self.long(since, us, now, counted, gauges)).flatten();
        for (base, now) in self.base.iter().zip(now) {
            base.store(*now, Relaxed);
        }
        self.recent[(counted % RECENT as u64) as usize].store(us, Relaxed);
        self.counted.store(counted + 1, Relaxed);
        self.draws.store(drawn, Relaxed);
        self.presented.store(u64::try_from(since.as_micros()).unwrap_or(u64::MAX - 1) + 1, Relaxed);
        record
    }

    /// A frame of [`FLOOR_US`] or more: its record, if it is a hitch.
    fn long(&self, since: Duration, us: u32, now: &[u64; COUNTERS], counted: u64, gauges: impl FnOnce() -> Gauges) -> Option<Record> {
        // On the stack: a scene held at 15 fps comes here every frame.
        let n = counted.min(RECENT as u64) as usize;
        let mut recent: [u32; RECENT] = std::array::from_fn(|i| self.recent[i].load(Relaxed));
        let before = self.recent[((counted - 1) % RECENT as u64) as usize].load(Relaxed);
        let median = median(&mut recent[..n]);
        if !is_hitch(us, median) {
            return None;
        }
        // What the watching thread saw of this frame, if it looked.
        let seen = {
            let mut standing = self.standing.lock().unwrap_or_else(|e| e.into_inner());
            let seen = if standing.since == self.presented.load(Relaxed) { standing.seen } else { Seen::default() };
            *standing = Standing::default();
            seen
        };
        let record = Record {
            at_ms: u64::try_from(since.as_millis()).unwrap_or(u64::MAX),
            us,
            before_us: before,
            median_us: median.unwrap_or(0),
            draws_before: self.draws.load(Relaxed),
            delta: std::array::from_fn(|i| now[i].saturating_sub(self.base[i].load(Relaxed))),
            gauges: gauges(),
            seen,
        };
        self.ring.lock().unwrap_or_else(|e| e.into_inner()).push(record.clone());
        self.dirty.store(true, Relaxed);
        Some(record)
    }

    /// Behind [`Recorder::frame`], with the same `since` and `now`: once a
    /// second ([`slow::LOOK_US`]) a look at how fast the frames came.
    /// Returns the slow stretch it ended, if one did.
    ///
    /// On every other frame it is one load and a compare.
    pub fn slow_look(&self, since: Duration, now: &[u64; COUNTERS], gauges: impl FnOnce() -> Gauges) -> Option<Slow> {
        let at = u64::try_from(since.as_micros()).unwrap_or(u64::MAX);
        if at < self.look_at.load(Relaxed) {
            return None;
        }
        self.look_at.store(at.saturating_add(slow::LOOK_US), Relaxed);
        let counted = self.counted.load(Relaxed);
        let n = counted.min(RECENT as u64) as usize;
        let mut recent: [u32; RECENT] = std::array::from_fn(|i| self.recent[i].load(Relaxed));
        let median = median(&mut recent[..n]);
        let look = self.slows.lock().unwrap_or_else(|e| e.into_inner()).measure(at, counted, now, median)?;
        // The layer is asked with no lock held.
        let gauges = look.slow.then(gauges);
        let (ended, new) = self.slows.lock().unwrap_or_else(|e| e.into_inner()).take(&look, gauges);
        if new {
            self.dirty.store(true, Relaxed);
        }
        ended
    }

    /// The slow stretch under way, once it is long enough to be one.
    pub fn slow_now(&self) -> Option<Slow> {
        self.slows.lock().unwrap_or_else(|e| e.into_inner()).under_way()
    }

    /// The last second, if it was one of the world at no low rate.
    pub fn usual_now(&self) -> Option<Usual> {
        self.slows.lock().unwrap_or_else(|e| e.into_inner()).usual_now()
    }

    /// A look by the watching thread, `since` after the title's first
    /// present: once no frame was presented for [`WATCH_FROM_US`], notes the
    /// waits `waits` finds the layer's threads in. Returns the freeze under
    /// way the first time it is [`OPEN_FROM_US`] long: how long (µs), and
    /// what was seen.
    ///
    /// While frames are presented it is one load and a compare.
    pub fn watch(&self, since: Duration, waits: impl FnOnce(&mut [bool; WAITS])) -> Option<(u64, Seen)> {
        let presented = self.presented.load(Relaxed);
        if presented == 0 {
            return None;
        }
        let us = u64::try_from(since.as_micros()).unwrap_or(u64::MAX).saturating_sub(presented - 1);
        if us < WATCH_FROM_US {
            return None;
        }
        let mut standing = self.standing.lock().unwrap_or_else(|e| e.into_inner());
        if standing.since != presented {
            *standing = Standing { since: presented, ..Standing::default() };
        }
        let mut found = [false; WAITS];
        waits(&mut found);
        standing.us = us;
        standing.seen.looks = standing.seen.looks.saturating_add(1);
        for (n, found) in standing.seen.waits.iter_mut().zip(found) {
            *n = n.saturating_add(u32::from(found));
        }
        if us < OPEN_FROM_US {
            return None;
        }
        // The file follows the freeze for as long as it lasts.
        self.dirty.store(true, Relaxed);
        (!std::mem::replace(&mut standing.said, true)).then_some((us, standing.seen))
    }

    /// The records kept now: the worst and the last ([`Ring::kept`]).
    pub fn kept(&self) -> Vec<Record> {
        self.ring.lock().unwrap_or_else(|e| e.into_inner()).kept()
    }

    /// Whether a frame was counted.
    pub fn any(&self) -> bool {
        self.presented.load(Relaxed) != 0
    }

    /// Takes the mark that the file lacks something.
    fn take_dirty(&self) -> bool {
        self.dirty.swap(false, Relaxed)
    }

    /// The report now, `since` after the title's first present. `waits`:
    /// whether another thread may be waited for (not from a thread that
    /// ends the run after a fault, which may hold what is asked for: then
    /// what cannot be had at once is left out).
    pub fn report(&self, since: Duration, ended: Option<State>, waits: bool) -> Report {
        let ring = if waits {
            Some(self.ring.lock().unwrap_or_else(|e| e.into_inner()))
        } else {
            self.ring.try_lock().ok()
        };
        let standing = if waits {
            Some(*self.standing.lock().unwrap_or_else(|e| e.into_inner()))
        } else {
            self.standing.try_lock().ok().map(|s| *s)
        };
        // A freeze under way: the last look found no frame since.
        let frozen = standing.filter(|s| s.since == self.presented.load(Relaxed) && s.us >= OPEN_FROM_US);
        let state = ended.unwrap_or(match frozen {
            Some(s) => State::Frozen(s.us / 1000),
            None => State::Running,
        });
        let mut report = match ring.as_deref() {
            Some(ring) => Report::of(ring, state),
            None => Report::of(&Ring::new(), state),
        };
        if let (State::Frozen(_), Some(s)) = (state, frozen) {
            report.frozen_seen = s.seen;
        }
        report.played_s = since.as_secs();
        let slows = if waits {
            Some(self.slows.lock().unwrap_or_else(|e| e.into_inner()).report())
        } else {
            self.slows.try_lock().ok().map(|s| s.report())
        };
        if let Some((slows, count, ms)) = slows {
            (report.slows, report.slow_count, report.slow_ms) = (slows, count, ms);
        }
        report
    }
}

/// This run's recorder.
pub static RUN: Recorder = Recorder::new();

/// The title presented at `since` after its first counted present, `us`
/// after its present before ([`crate::frametimes::present_interval`]).
pub(crate) fn frame(since: Duration, us: u32) {
    let now = snapshot();
    let gauges = || GAUGES.get().map(|g| g()).unwrap_or_default();
    if let Some(record) = RUN.frame(since, us, &now, gauges)
        && record.is_freeze()
    {
        // Said as they happen, so the log around the line says what else
        // went on: the first of a run and then at each power of two.
        static SAID: AtomicU64 = AtomicU64::new(0);
        let nth = SAID.fetch_add(1, Relaxed) + 1;
        if nth <= 32 || nth.is_power_of_two() {
            tracing::info!("freeze {nth}: {}", words(&record));
        }
    }
    if let Some(slow) = RUN.slow_look(since, &now, gauges) {
        static SAID: AtomicU64 = AtomicU64::new(0);
        let nth = SAID.fetch_add(1, Relaxed) + 1;
        if nth <= 32 || nth.is_power_of_two() {
            tracing::info!("slow stretch {nth}: {}", slow_words(&slow));
        }
    }
}

/// This run's slow stretch under way ([`Recorder::slow_now`]), for a look
/// once a second.
pub fn slow_now() -> Option<Slow> {
    RUN.slow_now()
}

/// This run's last second, if it went as usual ([`Recorder::usual_now`]).
pub fn usual_now() -> Option<Usual> {
    RUN.usual_now()
}

/// A look by the thread that watches for stalls (`larp_gpu::stall`, every
/// 100 ms): see [`Recorder::watch`]. `waits` marks the [`Wait`]s it finds
/// the layer's threads in, by their index.
pub fn watch(waits: impl FnOnce(&mut [bool; WAITS])) {
    let Some(since) = crate::frametimes::since_first(Instant::now()) else {
        return;
    };
    if ENDING.load(Relaxed) {
        return;
    }
    if let Some((us, seen)) = RUN.watch(since, waits) {
        static SAID: AtomicU64 = AtomicU64::new(0);
        let nth = SAID.fetch_add(1, Relaxed) + 1;
        if nth <= 16 || nth.is_power_of_two() {
            let waits: Vec<String> = Wait::ALL
                .into_iter()
                .filter(|&w| seen.waits[w as usize] > 0)
                .map(|w| format!("{} in {}", w.words(), seen.waits[w as usize]))
                .collect();
            tracing::warn!(
                "freeze under way: no frame presented for {} ms; in {} looks at the layer's threads: {}",
                us / 1000,
                seen.looks,
                if waits.is_empty() { "none waiting (the time is the title's own, or the system's)".to_owned() } else { waits.join(", ") }
            );
        }
    }
}

/// The title is being ended (its window closed): frames stop for a reason,
/// and no freeze is looked for any more.
pub fn ending() {
    ENDING.store(true, Relaxed);
}

static ENDING: AtomicBool = AtomicBool::new(false);
/// The file was written with the run's end: nothing writes it after.
static DONE: AtomicBool = AtomicBool::new(false);
/// Held while the file is written.
static WRITING: Mutex<()> = Mutex::new(());

/// Writes the file into `dir`, the run before's kept as [`FILE_BEFORE`]
/// when `first` (this run's first write).
fn write_into(dir: &Path, body: &str, first: bool) -> std::io::Result<PathBuf> {
    std::fs::create_dir_all(dir)?;
    let path = dir.join(FILE);
    if first {
        let _ = std::fs::rename(&path, dir.join(FILE_BEFORE));
    }
    let part = dir.join(format!("{FILE}.part"));
    if let Err(e) = std::fs::write(&part, body).and_then(|()| std::fs::rename(&part, &path)) {
        let _ = std::fs::remove_file(&part);
        return Err(e);
    }
    Ok(path)
}

/// Writes the file with the run as it stands (`ended`: how it ended, if it
/// has). Nothing where no frame was counted: a tool that never presents
/// writes no file and keeps the last run's.
fn write(ended: Option<State>, waits: bool) -> Option<Report> {
    if !RUN.any() {
        return None;
    }
    let since = crate::frametimes::since_first(Instant::now())?;
    let mut report = RUN.report(since, ended, waits);
    report.written = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
    report.build = crate::runinfo::get("larp");
    report.gpu = crate::runinfo::get("gpu");
    let dir = crate::frametimes::logs_dir()?;
    let _guard = if waits { Some(WRITING.lock().unwrap_or_else(|e| e.into_inner())) } else { Some(WRITING.try_lock().ok()?) };
    static FIRST: AtomicBool = AtomicBool::new(true);
    if let Err(e) = write_into(&dir, &text(&report), FIRST.swap(false, Relaxed)) {
        tracing::debug!("freezes: logs\\{FILE} not written: {e}");
    }
    Some(report)
}

/// Writes the file if a record was made, or a freeze is under way, since
/// it was last written. Called by the live figures' thread every
/// [`crate::live::EVERY`]: one load when there is nothing new.
pub(crate) fn flush_if_dirty() {
    if cfg!(test) || DONE.load(Relaxed) || !RUN.take_dirty() {
        return;
    }
    write(None, true);
}

/// The title ends: the file, and the run's line in the log with its three
/// worst. Once.
pub(crate) fn finish() {
    if cfg!(test) || DONE.swap(true, Relaxed) {
        return;
    }
    ENDING.store(true, Relaxed);
    let Some(report) = write(Some(State::Ended), true) else {
        return;
    };
    tracing::info!("{}", report.line());
    let ring = RUN.ring.lock().unwrap_or_else(|e| e.into_inner());
    for (i, r) in ring.worst().iter().take(3).enumerate() {
        tracing::info!("  freezes, the {} longest: {}", ["first", "second", "third"][i], words(r));
    }
}

/// The host's device is lost and the run ends now: the file as it stands,
/// with that said. Waits for no other thread.
pub fn lost() {
    if cfg!(test) || DONE.swap(true, Relaxed) {
        return;
    }
    write(Some(State::Lost), false);
}

#[cfg(test)]
mod tests;
