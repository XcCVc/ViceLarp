//! `larp prep`: what a start of the title makes before and while it plays,
//! made ahead of it with no title running, after an update or a driver
//! change.
//!
//! Two things are filled. The translation cache (`crate::shader_cache`):
//! every shader the list of earlier runs stores (`super::super::created`),
//! and the quad mask variant of the pixel shaders whose variant a draw
//! asked for. And the pipelines that list names, made by this module's
//! parent's own workers exactly as a start makes them ([`super::queue`],
//! [`super::Pending::make`]): the same blobs on disk, the same warm manifest
//! (`super::super::manifest`), the same choice of what is made on AMD
//! ([`super::skips_blob_only_on_amd`]), and the AMD background fill
//! ([`super::start_fill`]) for the driver's own cache. So a start after a prep
//! finds them all, and makes nothing a start before it would not have made.
//!
//! What it leaves: on a native Windows AMD host, the graphics pipelines no
//! earlier run drew and that lie farther than the fill reaches from a drawn
//! one (most of the list): their blob is no more than a key into the
//! driver's own cache, which holds 3 GiB, and making them all evicted the
//! ones that are drawn (`skips_blob_only_on_amd`). They are made at their
//! first draw, as without a prep. And a pipeline whose shader the list does
//! not store.

use std::collections::HashSet;
use std::io;
use std::panic::AssertUnwindSafe;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use larp_core::prep::{Identity, Stage};

use super::super::Shader;
use super::{
    AMD_SKIPPED_UNASKED, BUSY, FILL_LIMIT, FILL_MADE, FILLING, FINISHED, LISTED_ORDER, NOT_QUEUED, Pending, QUEUE,
    SKIPPED_BAD, WAITING, amd_host, fills_on, queue, shared, start_fill, worker_count, worker_stack, workers,
};

/// What the cache is for on this PC: the translator and its settings, this
/// `larp.exe` and its shader replacements, the blobs' folder (card, driver,
/// capture mode) and the pipelines' folder. Makes the host device.
pub fn identity() -> Result<Identity, String> {
    if crate::host::host().is_none() {
        return Err("no D3D12 device on this PC".to_owned());
    }
    let mut build = blake3::Hasher::new();
    build.update(b"larp prep build 1");
    let exe = std::env::current_exe().and_then(std::fs::File::open).map_err(|e| format!("larp.exe cannot be read: {e}"))?;
    build.update_reader(exe).map_err(|e| format!("larp.exe cannot be read: {e}"))?;
    build.update(&crate::shader_replace::whole_identity());
    let card = super::super::blobs::entries_dir()
        .and_then(|dir| dir.file_name())
        .map_or_else(|| "none".to_owned(), |name| name.to_string_lossy().into_owned());
    let place = super::super::blobs::dir().map_or_else(
        || "0".repeat(16),
        |dir| blake3::hash(dir.as_os_str().as_encoded_bytes()).to_hex()[..16].to_owned(),
    );
    Ok(Identity {
        translator: translator().to_hex().to_string(),
        build: build.finalize().to_hex().to_string(),
        card: card.split_whitespace().collect::<Vec<_>>().join("_"),
        place,
        gpu: larp_core::runinfo::get("gpu").unwrap_or_default(),
    })
}

/// What the translation cache's entries are made with: the same inputs as
/// the cache's own identity (`build` in `crate::shader_cache`, a file left as
/// it is), by the same accessors, under a name of its own. Any change to that
/// file changes `LARP_SHADER_CACHE_SOURCE`, which is hashed here too, so an
/// input added there changes this.
fn translator() -> blake3::Hash {
    let mut hash = blake3::Hasher::new();
    hash.update(b"larp prep translator 1");
    hash.update(larp_shader::sources_digest());
    hash.update(env!("LARP_SHADER_CACHE_SOURCE").as_bytes());
    hash.update(&larp_shader::emit::loop_limit().to_le_bytes());
    crate::descriptor::host::probe_view_limit();
    hash.update(&larp_shader::emit::view_heap_limit().to_le_bytes());
    hash.update(&larp_shader::emit::view_title_limit().to_le_bytes());
    hash.update(&[
        u8::from(larp_shader::emit::host_uses_wave32()),
        u8::from(larp_shader::emit::bvh_fences_enabled()),
        u8::from(larp_shader::emit::heap_first_lane_enabled()),
        u8::from(larp_shader::emit::coherent_views_enabled()),
        u8::from(larp_shader::emit::loop_exit()),
        u8::from(larp_shader::emit::join_edges()),
        u8::from(larp_shader::emit::host_nvidia()),
        u8::from(larp_shader::emit::host_is_amd()),
        u8::from(cfg!(feature = "diagnostics")),
    ]);
    hash.update(&larp_shader::emit::host_float_bits().to_le_bytes());
    for name in larp_shader::SWITCHES {
        hash.update(name.as_bytes());
        hash.update(b"=");
        if let Some(value) = std::env::var_os(name) {
            hash.update(value.as_encoded_bytes());
        }
        hash.update(&[0]);
    }
    hash.update(larp_shader::emit::no_live_quads_key().unwrap_or_default().as_bytes());
    hash.update(&[0]);
    hash.update(&larp_shader::emit::shader_opt().to_le_bytes());
    hash.update(larp_shader::emit::codegen_key().unwrap_or_default().as_bytes());
    hash.finalize()
}

/// The pipelines earlier runs created, read from the list in the pipelines'
/// folder, and their shaders.
pub struct Plan {
    pipelines: Vec<Arc<Pending>>,
    /// The quad mask variants an earlier run's draw asked for.
    variants: Vec<Arc<Pending>>,
    /// Every stored shader the listed pipelines use, once, and whether its
    /// quad mask variant is wanted too.
    shaders: Vec<(Arc<Shader>, bool)>,
    without_shader: u64,
}

impl Plan {
    /// Listed pipelines whose shaders the list stores.
    pub fn pipelines(&self) -> usize {
        self.pipelines.len()
    }

    /// Quad mask variants an earlier run's draw asked for.
    pub fn variants(&self) -> usize {
        self.variants.len()
    }

    /// Translations [`translate`] makes or finds: shaders and quad mask variants.
    pub fn translations(&self) -> usize {
        self.shaders.iter().map(|(_, quad)| 1 + usize::from(*quad)).sum()
    }

    /// Listed pipelines with a shader the list does not store: not made.
    pub fn without_shader(&self) -> u64 {
        self.without_shader
    }
}

/// The list of earlier runs; `None` when there is none (or no pipelines'
/// folder). Call after [`identity`].
pub fn plan() -> io::Result<Option<Plan>> {
    let Some(dir) = super::super::blobs::dir() else { return Ok(None) };
    let with_variant = super::super::created::quads();
    let mut pipelines = Vec::new();
    let mut variants = Vec::new();
    let read = super::super::created::read_listed(dir, |pending| {
        let p = shared(pending);
        if let Some(g) = p.graphics.as_deref()
            && (with_variant.contains(p.key()) || (super::quad_prewarm() && g.takes_quad_mask()))
        {
            variants.push(shared(Pending::quad_of(&p)));
        }
        pipelines.push(p.clone());
        p
    })?;
    if pipelines.is_empty() {
        return Ok(None);
    }
    let mut seen = HashSet::new();
    let mut shaders: Vec<(Arc<Shader>, bool)> = Vec::new();
    for p in &pipelines {
        for s in &p.shaders {
            if seen.insert(Arc::as_ptr(s) as usize) {
                shaders.push((s.clone(), false));
            }
        }
    }
    let quad_pixel: HashSet<usize> = variants
        .iter()
        .flat_map(|v| v.shaders.iter().filter(|s| s.stage == "pixel").map(|s| Arc::as_ptr(s) as usize))
        .collect();
    for (s, quad) in &mut shaders {
        *quad = quad_pixel.contains(&(Arc::as_ptr(s) as usize));
    }
    Ok(Some(Plan { pipelines, variants, shaders, without_shader: read.without_shader }))
}

/// How many threads translate and make pipelines: the workers' steady
/// count (`LARP_PRELOAD_THREADS`, the launcher's compile threads; capped on
/// AMD as for a start).
pub fn threads() -> usize {
    worker_count().0.max(1)
}

/// What [`translate`] did.
#[derive(Debug, Default, Clone, Copy)]
pub struct Translated {
    /// Translations in the cache now, of those asked for.
    pub ready: u64,
    /// Of those, made now (not found in the cache).
    pub made: u64,
    /// Programs that do not translate (some of the title's never do).
    pub failed: u64,
    /// Translated, but not kept: the cache could not write them (a full
    /// disk, a folder that cannot be written), or kept none at all.
    pub not_written: u64,
    pub cancelled: bool,
}

/// What became of one shader asked of the translation cache.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Translation {
    /// In the cache.
    Ready,
    /// The translator does not take it.
    Failed,
    /// Translated, but its entry was not written.
    NotWritten,
}

/// What a translation cache's error is: the translator's own (the cache
/// names its converter before it, `larp_pipeline::Cache::get_or_convert`),
/// else one of the cache's files (an entry that could not be written).
fn error_kind(error: &str) -> Translation {
    if error.starts_with("converter ") { Translation::Failed } else { Translation::NotWritten }
}

/// The pipelines' files this process failed to write so far: blobs, the
/// list of earlier runs and the warm manifest (the translations' are in
/// [`Translated::not_written`]). A prep compares it before and after its
/// work: when it grew, what was made is not all on disk, and the cache is
/// not stamped.
pub fn write_failures() -> u64 {
    super::super::blobs::write_failures()
}

/// Translates every shader of `plan` into the cache on `threads` threads,
/// telling `report` how many of how many are done every quarter second; stops
/// between shaders once `cancel` is set. What is translated is not kept in
/// memory: the cache holds it, and a start reads it from there.
pub fn translate(plan: &Plan, threads: usize, cancel: &AtomicBool, report: &mut dyn FnMut(u64, u64)) -> Translated {
    let jobs: Vec<(&[u8], bool)> = plan
        .shaders
        .iter()
        .flat_map(|(s, quad)| [(&s.container[..], false)].into_iter().chain(quad.then_some((&s.container[..], true))))
        .collect();
    run_translations(&jobs, threads, cancel, report)
}

/// Translates `container` into the cache (a shader found in the game's
/// files, with no list to go by).
pub fn translate_container(container: &[u8]) -> Translation {
    one(container, false)
}

/// Translations the cache found, or made and read back, since the start.
/// One made with no cache open is not counted here: it was not kept.
pub fn translations_kept() -> u64 {
    let (hits, misses) = crate::shader_cache::counts();
    hits + misses
}

fn one(container: &[u8], quad: bool) -> Translation {
    std::panic::catch_unwind(AssertUnwindSafe(|| {
        let made = if quad {
            crate::shader_cache::host_shader_quad_masked(container, None)
        } else {
            crate::shader_cache::host_shader(container, None)
        };
        match made {
            Ok(_) => Translation::Ready,
            Err(e) => error_kind(&e),
        }
    }))
    .unwrap_or(Translation::Failed)
}

fn run_translations(jobs: &[(&[u8], bool)], threads: usize, cancel: &AtomicBool, report: &mut dyn FnMut(u64, u64)) -> Translated {
    // The cache's identity hashes what the host is: made before the first.
    crate::descriptor::host::probe_view_limit();
    let total = jobs.len() as u64;
    let next = std::sync::atomic::AtomicUsize::new(0);
    let [done, failed, not_written] = [AtomicU64::new(0), AtomicU64::new(0), AtomicU64::new(0)];
    let count = |made: Translation| match made {
        Translation::Ready => {}
        Translation::Failed => {
            failed.fetch_add(1, Ordering::Relaxed);
        }
        Translation::NotWritten => {
            not_written.fetch_add(1, Ordering::Relaxed);
        }
    };
    let (_, misses_before) = crate::shader_cache::counts();
    let kept_before = translations_kept();
    let stack = worker_stack().unwrap_or(16 << 20);
    std::thread::scope(|scope| {
        let mut running = 0;
        for i in 0..threads.clamp(1, 64).min(jobs.len().max(1)) {
            let work = || {
                while !cancel.load(Ordering::Relaxed) {
                    let Some(&(container, quad)) = jobs.get(next.fetch_add(1, Ordering::Relaxed)) else { break };
                    count(one(container, quad));
                    done.fetch_add(1, Ordering::Relaxed);
                }
            };
            let spawned =
                std::thread::Builder::new().name(format!("larp-prep-translate-{i}")).stack_size(stack).spawn_scoped(scope, work);
            running += usize::from(spawned.is_ok());
        }
        if running == 0 {
            tracing::warn!("prep: no thread to translate on, translating here");
            for &(container, quad) in jobs {
                if cancel.load(Ordering::Relaxed) {
                    break;
                }
                count(one(container, quad));
                done.fetch_add(1, Ordering::Relaxed);
                report(done.load(Ordering::Relaxed), total);
            }
            return;
        }
        let mut last = u64::MAX;
        loop {
            let now = done.load(Ordering::Relaxed);
            if now != last {
                report(now, total);
                last = now;
            }
            // Cancelled: the threads end after the one each is translating,
            // and the scope waits for them.
            if now >= total || cancel.load(Ordering::Relaxed) {
                break;
            }
            std::thread::sleep(Duration::from_millis(250));
        }
    });
    let done = done.into_inner();
    let failed = failed.into_inner();
    report(done, total);
    let (_, misses) = crate::shader_cache::counts();
    // Those the cache did not count were made with no cache to keep them.
    let translated = done - failed - not_written.load(Ordering::Relaxed);
    let unkept = translated.saturating_sub(translations_kept().saturating_sub(kept_before));
    Translated {
        ready: translated - unkept,
        made: misses.saturating_sub(misses_before),
        failed,
        not_written: not_written.into_inner() + unkept,
        cancelled: done < total,
    }
}

/// What [`pipelines`] did.
#[derive(Debug, Default, Clone, Copy)]
pub struct Made {
    /// Pipelines (and quad mask variants) handed to the workers.
    pub queued: u64,
    /// Of those, made, created from their blob, or passed over for their blob.
    pub finished: u64,
    /// Compiled by the driver (no blob on disk, or one it refused).
    pub compiled: u64,
    /// Created from their blob.
    pub loaded: u64,
    /// Passed over, their blob on disk.
    pub passed_over: u64,
    /// AMD: graphics pipelines no earlier run drew, left to their first draw.
    pub amd_left: u64,
    /// AMD: those the fill made for the driver's cache.
    pub filled: u64,
    /// Listed as crashing the driver's compiler (`warm-bad.txt`).
    pub bad: u64,
    pub cancelled: bool,
}

/// Makes every pipeline of `plan` with the workers, as a start does (see the
/// module's comment), then on AMD the fill; `report` hears the stage and how
/// many of how many are done. Stops taking new ones once `cancel` is set and
/// waits for those being made. Call [`flush`] after it.
pub fn pipelines(plan: Plan, cancel: &AtomicBool, report: &mut dyn FnMut(Stage, u64, u64)) -> Made {
    use super::super::blobs::{LOADED, MADE, PASSED_OVER};
    // Before any is queued, as at a start (`listed`): those it names are
    // then passed over undescribed when their blob is on disk.
    super::super::manifest::load();
    let at = |c: &AtomicU64| c.load(Ordering::Relaxed);
    let before = [at(&FINISHED), at(&MADE), at(&LOADED), at(&PASSED_OVER), at(&AMD_SKIPPED_UNASKED), at(&FILL_MADE), at(&SKIPPED_BAD)];
    let fills = fills_on(amd_host(), crate::host::on_wine());
    let mut order = Vec::new();
    let waiting_before = at(&WAITING);
    for p in &plan.pipelines {
        if fills {
            let _ = p.listed_at.compare_exchange(u32::MAX, order.len() as u32, Ordering::Relaxed, Ordering::Relaxed);
            order.push(p.clone());
        }
        queue(p, false);
    }
    for v in &plan.variants {
        queue(v, false);
    }
    *LISTED_ORDER.lock().unwrap_or_else(|e| e.into_inner()) = order;
    let queued = at(&WAITING).saturating_sub(waiting_before) + at(&FINISHED).saturating_sub(before[0]);
    let mut cancelled = wait_while(cancel, || {
        let finished = at(&FINISHED).saturating_sub(before[0]);
        report(Stage::Pipelines, finished, queued);
        at(&WAITING) > 0
    });
    if fills && !cancelled && workers() {
        // Nothing else asks for the workers: the fill may have them all.
        FILL_LIMIT.store(usize::MAX, Ordering::Relaxed);
        start_fill();
        let fill_total = QUEUE.lock().unwrap_or_else(|e| e.into_inner()).fill.len() as u64;
        cancelled = wait_while(cancel, || {
            let made = at(&FILL_MADE).saturating_sub(before[5]);
            report(Stage::Fill, made, fill_total);
            !QUEUE.lock().unwrap_or_else(|e| e.into_inner()).fill.is_empty() || FILLING.load(Ordering::Relaxed) > 0
        });
    }
    if cancelled {
        drain();
    }
    let delta = |c: &AtomicU64, i: usize| at(c).saturating_sub(before[i]);
    Made {
        queued,
        finished: delta(&FINISHED, 0),
        compiled: delta(&MADE, 1),
        loaded: delta(&LOADED, 2),
        passed_over: delta(&PASSED_OVER, 3),
        amd_left: delta(&AMD_SKIPPED_UNASKED, 4).saturating_sub(delta(&FILL_MADE, 5)),
        filled: delta(&FILL_MADE, 5),
        bad: delta(&SKIPPED_BAD, 6),
        cancelled,
    }
}

/// Polls `going` every quarter second while it holds; whether `cancel` ended it.
fn wait_while(cancel: &AtomicBool, mut going: impl FnMut() -> bool) -> bool {
    loop {
        if !going() {
            return false;
        }
        if cancel.load(Ordering::Relaxed) {
            return true;
        }
        std::thread::sleep(Duration::from_millis(250));
    }
}

/// Cancelled: empties the queue's lanes so that the workers take no more,
/// and waits a while for those they are making.
fn drain() {
    {
        let mut queue = QUEUE.lock().unwrap_or_else(|e| e.into_inner());
        let queue = &mut *queue;
        for lane in [
            &mut queue.requested,
            &mut queue.compute_first,
            &mut queue.first,
            &mut queue.compute_queued,
            &mut queue.queued,
            &mut queue.fill,
        ] {
            for p in lane.drain(..) {
                p.fill.store(false, Ordering::Relaxed);
                p.queue_state.store(NOT_QUEUED, Ordering::Relaxed);
            }
        }
    }
    let began = Instant::now();
    while BUSY.load(Ordering::Relaxed) > 0 && began.elapsed() < DRAIN_LIMIT {
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// The longest a cancelled prep waits for the pipelines being made.
const DRAIN_LIMIT: Duration = Duration::from_secs(30);

/// Writes what the workers made to disk: the warm manifest, then waits for
/// the blobs' writer to empty its queue, at most `limit` (`report` hears how
/// many are written of those queued). The blobs still queued then; one whose
/// write failed has left the queue too, and is counted by [`write_failures`].
pub fn flush(limit: Duration, report: &mut dyn FnMut(Stage, u64, u64)) -> u64 {
    let blobs = super::super::blobs::queued_writes;
    let total = blobs();
    let began = Instant::now();
    while blobs() > 0 && began.elapsed() < limit {
        report(Stage::Write, total.saturating_sub(blobs()), total.max(blobs()));
        std::thread::sleep(Duration::from_millis(250));
    }
    // After the blobs: an entry names a blob that is on disk by then.
    super::super::blobs::save_created();
    if let Some(Err(e)) = super::super::manifest::flush() {
        tracing::warn!(error = %e, "prep: the warm manifest was not written");
    }
    let left = blobs();
    report(Stage::Write, total.saturating_sub(left), total.max(left));
    left
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_cache_that_cannot_write_is_told_from_a_shader_that_does_not_translate() {
        assert_eq!(error_kind("converter shader.dxil v2: unsupported instruction"), Translation::Failed);
        assert_eq!(error_kind("There is not enough space on the disk. (os error 112)"), Translation::NotWritten);
    }
}
