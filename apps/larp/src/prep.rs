//! `larp prep <game exe>`: fills the caches a start reads, ahead of it, so
//! that the first start after an update or a driver change does not make
//! them in play (`larp_gpu::pipeline::prep` says what is filled and what is
//! left).
//!
//! It sets up as `larp run` does (the settings menu's choices, the title's
//! settings file, the same cache folders and shader replacements), so what
//! it makes is what a start looks for. It prints `prep:` lines
//! (`larp_core::prep`) for the launcher on stdout, and its log on stderr.
//! Stopping it at any moment is safe: every file it writes is written under
//! a temporary name and renamed when whole, and the stamp that says a cache
//! is prepared is written last.

use std::io::BufRead;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result};
use larp_core::prep::{self as protocol, Stage, Stamp};
use larp_gpu::pipeline::prep;

/// `larp prep`'s exit code when it was cancelled.
pub const CANCELLED: i32 = protocol::CANCELLED_EXIT;

/// How long a finished prep waits for the blobs' writer, and a cancelled one.
const FLUSH_LIMIT: Duration = Duration::from_secs(600);
const CANCEL_FLUSH_LIMIT: Duration = Duration::from_secs(10);

#[derive(Debug, Clone, Copy, Default)]
pub struct Options {
    /// Print the identity line and stop.
    pub identity: bool,
    /// Run below normal priority.
    pub low_priority: bool,
    /// Only the translations, no pipelines (and no stamp).
    pub translations_only: bool,
    /// Read `cancel` (or the end of input) on stdin.
    pub control_stdin: bool,
}

pub fn run(exe: &Path, options: Options) -> Result<()> {
    if options.low_priority {
        lower_priority();
    }
    let cancel = Arc::new(AtomicBool::new(false));
    if options.control_stdin {
        listen(Arc::clone(&cancel));
    }
    // As `larp run`: the settings menu's choices first, as variables (some
    // change a translation or a pipeline), then the same caches.
    let _ = crate::run::menu_choices(exe, None, None);
    let cfg = larp_core::Config::load()?;
    let manifest =
        std::fs::read_to_string(crate::run::title_dir(exe).join("MicrosoftGame.config")).unwrap_or_default();
    let title = larp_hle::runtime::Title::from_manifest(&manifest);
    let settings = cfg.data_dir.join(format!("{:08X}", title.id)).join("settings.ini");
    let keep = larp_hle::settings::layer_value(&settings, "keep_graphics_pipelines");
    let keep_env = std::env::var_os("LARP_KEEP_GRAPHICS_PIPELINES");
    larp_hle::modules::d3d12x::configure_graphics_pipeline_residency(crate::run::keep_graphics_pipelines(
        keep_env.as_deref(),
        keep.as_deref(),
    ));
    larp_shader::emit::set_full_reflections(crate::run::full_reflections(&settings));
    let shaders = cfg.cache_subdir("shaders")?;
    larp_hle::modules::d3d12x::use_shader_cache(shaders, crate::run::pipelines_dir(&cfg, &settings)?);
    crate::open_shader_replacements()?;

    let identity = match prep::identity() {
        Ok(identity) => identity,
        Err(e) => {
            say(&format!("error {e}"));
            anyhow::bail!("{e}");
        }
    };
    out(&identity.line());
    if options.identity {
        return Ok(());
    }
    let began = Instant::now();
    // A file that fails to be written from here on (a full disk) is not on
    // disk for the start: no stamp then.
    let failures_before = prep::write_failures();
    let threads = prep::threads();
    say(&format!("note threads={threads}"));
    let mut summary: Vec<(String, u64)> = Vec::new();
    let mut left: Vec<String> = Vec::new();
    let mut complete = !options.translations_only;

    let plan = prep::plan().context("reading the list of earlier runs")?;
    // Before the first run there is no list: the translations are made, the
    // pipelines are not, and the cache is not ready (no stamp).
    let listed = plan.is_some();
    complete &= listed;
    let translated = match &plan {
        Some(plan) => {
            say(&format!(
                "note listed pipelines={} variants={} translations={} without_shader={}",
                plan.pipelines(),
                plan.variants(),
                plan.translations(),
                plan.without_shader()
            ));
            prep::translate(plan, threads, &cancel, &mut |done, total| progress(Stage::Translate, done, total))
        }
        None => {
            left.push(
                "pipelines: no earlier run has listed any yet; the first start makes them, lists them, and a prep \
                 after that makes them all"
                    .to_owned(),
            );
            scan_game(exe, threads, &cancel)
        }
    };
    summary.push(("translations".into(), translated.ready));
    summary.push(("translated".into(), translated.made));
    summary.push(("failed".into(), translated.failed));
    summary.push(("not_written".into(), translated.not_written));
    if translated.failed > 0 {
        say(&format!(
            "note {} shaders do not translate; a start drops their draws as it would without a prep",
            translated.failed
        ));
    }
    if translated.cancelled || cancel.load(Ordering::Relaxed) {
        return cancelled();
    }
    if translated.not_written > 0 {
        complete = false;
        left.push(unwritten_line(translated.not_written, translated.write_error.as_deref()));
    }

    let mut pipelines_made = 0;
    match plan {
        Some(plan) if !options.translations_only => {
            if plan.without_shader() > 0 {
                left.push(format!(
                    "{} listed pipelines whose shader the list does not store: made when the game creates them",
                    plan.without_shader()
                ));
            }
            if identity.card == "none" {
                left.push(
                    "pipelines: this PC's blobs are not kept on disk (the card or its driver could not be identified), \
                     so a start makes them in memory again"
                        .to_owned(),
                );
            } else {
                let made = prep::pipelines(plan, &cancel, &mut |stage, done, total| progress(stage, done, total));
                let not_written = prep::flush(
                    if made.cancelled { CANCEL_FLUSH_LIMIT } else { FLUSH_LIMIT },
                    &mut |stage, done, total| progress(stage, done, total),
                );
                if made.cancelled || cancel.load(Ordering::Relaxed) {
                    return cancelled();
                }
                pipelines_made = made.finished;
                summary.extend([
                    ("pipelines".into(), made.finished),
                    ("compiled".into(), made.compiled),
                    ("loaded".into(), made.loaded),
                    ("passed_over".into(), made.passed_over),
                    ("filled".into(), made.filled),
                    ("amd_left".into(), made.amd_left),
                    ("blobs_not_written".into(), not_written),
                ]);
                if made.amd_left > 0 {
                    left.push(format!(
                        "{} graphics pipelines no earlier run drew: AMD's driver keeps their code in its own cache of \
                         3 GiB, which they would crowd out; each is made at its first draw, as before",
                        made.amd_left
                    ));
                }
                if made.bad > 0 {
                    left.push(format!(
                        "{} pipelines the driver's compiler crashed on in earlier runs (warm-bad.txt)",
                        made.bad
                    ));
                }
                if not_written > 0 {
                    complete = false;
                    left.push(format!("{not_written} blobs were still waiting for the disk when prep stopped waiting"));
                }
            }
        }
        _ => {}
    }
    // The writer empties its queue whether a write went or failed: what
    // failed is counted apart.
    let write_failed = prep::write_failures().saturating_sub(failures_before);
    summary.push(("write_failed".into(), write_failed));
    if write_failed > 0 {
        complete = false;
        left.push(format!(
            "{write_failed} pipeline files could not be written to the cache (the log says why); a start makes \
             those pipelines again"
        ));
    }
    if !listed && !options.translations_only {
        say("note translations done; the pipelines come after the first start, which lists them");
    }
    for line in &left {
        say(&format!("left {line}"));
    }
    if complete {
        let stamp = Stamp {
            identity,
            finished: SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs()),
            translations: translated.ready,
            pipelines: pipelines_made,
        };
        protocol::write_stamp(&cfg.cache_dir, &stamp)
            .with_context(|| format!("writing {}", cfg.cache_dir.join(protocol::STAMP_FILE).display()))?;
    }
    summary.push(("seconds".into(), began.elapsed().as_secs()));
    summary.push(("listed".into(), u64::from(listed)));
    summary.push(("stamped".into(), u64::from(complete)));
    let pairs: Vec<String> = summary.iter().map(|(k, v)| format!("{k}={v}")).collect();
    say(&format!("done {}", pairs.join(" ")));
    Ok(())
}

/// Says the prep line `text` (after [`protocol::PREFIX`]).
fn say(text: &str) {
    out(&format!("{}{text}", protocol::PREFIX));
}

/// One line on stdout. A launcher gone (its pipe closed) is no reason to
/// stop in the middle of a write, as `println!` would: the end of stdin
/// cancels the prep instead.
fn out(line: &str) {
    use std::io::Write;
    let mut stdout = std::io::stdout().lock();
    let _ = writeln!(stdout, "{line}").and_then(|()| stdout.flush());
}

/// A progress line, when the count moved since the last one of the stage.
fn progress(stage: Stage, done: u64, total: u64) {
    use std::sync::Mutex;
    static LAST: Mutex<Option<(Stage, u64, u64)>> = Mutex::new(None);
    let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
    if *last != Some((stage, done, total)) {
        *last = Some((stage, done, total));
        out(&protocol::stage_line(stage, done, total));
    }
}

/// Cancelled: what was made is on disk already (each file whole), the stamp
/// is left as it was.
fn cancelled() -> Result<()> {
    say("cancelled");
    std::process::exit(CANCELLED);
}

/// A thread that sets `cancel` on a `cancel` line on stdin, or at its end:
/// the launcher closing (or going away) stops the prep.
fn listen(cancel: Arc<AtomicBool>) {
    let _ = std::thread::Builder::new().name("larp-prep-stdin".into()).spawn(move || {
        let stdin = std::io::stdin();
        for line in stdin.lock().lines() {
            match line {
                Ok(line) if line.trim().eq_ignore_ascii_case("cancel") => break,
                Ok(_) => continue,
                Err(_) => break,
            }
        }
        cancel.store(true, Ordering::Relaxed);
    });
}

/// Below normal priority, so that a prep beside other work leaves it the CPU.
fn lower_priority() {
    #[cfg(windows)]
    {
        use windows_sys::Win32::System::Threading::{BELOW_NORMAL_PRIORITY_CLASS, GetCurrentProcess, SetPriorityClass};
        // SAFETY: plain calls on this process's own pseudo handle.
        let ok = unsafe { SetPriorityClass(GetCurrentProcess(), BELOW_NORMAL_PRIORITY_CLASS) };
        if ok == 0 {
            tracing::warn!("prep: the priority could not be lowered");
        }
    }
}

/// With no list of earlier runs: every shader in the game's folder as
/// `larp translate` finds them (containers stored as they are, and SGD5
/// records), translated into the cache; the count is in MB read.
fn scan_game(exe: &Path, threads: usize, cancel: &AtomicBool) -> prep::Translated {
    use std::collections::HashSet;
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicU64, AtomicUsize};
    let root = crate::run::title_dir(exe);
    let files: Vec<(std::path::PathBuf, u64)> = walkdir::WalkDir::new(root)
        .into_iter()
        .filter_map(Result::ok)
        .filter(|e| e.file_type().is_file())
        .filter_map(|e| {
            let len = e.metadata().ok()?.len();
            (len <= crate::shader::MAX_FILE).then(|| (e.into_path(), len))
        })
        .collect();
    let mb = |bytes: u64| bytes >> 20;
    let total = mb(files.iter().map(|(_, len)| len).sum());
    let seen = Mutex::new(HashSet::new());
    let [ready, failed] = [AtomicU64::new(0), AtomicU64::new(0)];
    let kept_before = prep::translations_kept();
    prep::keep_every_translation();
    let write_failures_before = prep::translation_write_failures();
    let mut read = 0u64;
    progress(Stage::Scan, 0, total);
    for (path, len) in &files {
        if cancel.load(Ordering::Relaxed) {
            break;
        }
        let Ok(data) = std::fs::read(path) else {
            read += len;
            continue;
        };
        let jobs = crate::shader::sources(&data);
        let next = AtomicUsize::new(0);
        std::thread::scope(|s| {
            for _ in 0..threads.min(jobs.len()) {
                s.spawn(|| {
                    while let Some(job) = jobs.get(next.fetch_add(1, Ordering::Relaxed)) {
                        if cancel.load(Ordering::Relaxed) {
                            break;
                        }
                        let Some(bytes) = job.bytes() else { continue };
                        let new = seen.lock().unwrap_or_else(|e| e.into_inner()).insert(*blake3::hash(&bytes).as_bytes());
                        if !new {
                            continue;
                        }
                        let counter = match prep::translate_container(&bytes) {
                            prep::Translation::Ready => &ready,
                            prep::Translation::Failed => &failed,
                        };
                        counter.fetch_add(1, Ordering::Relaxed);
                    }
                });
            }
        });
        read += len;
        progress(Stage::Scan, mb(read), total);
    }
    let cancelled = cancel.load(Ordering::Relaxed);
    // Those the cache did not count were made with no cache to keep them.
    let ready = ready.into_inner();
    let unkept = ready.saturating_sub(prep::translations_kept().saturating_sub(kept_before));
    let (unwritten, write_error) = prep::translations_written(write_failures_before);
    let not_written = (unkept + unwritten).min(ready);
    prep::Translated {
        ready: ready - not_written,
        // Made or found: the counts of the cache tell them apart in the log.
        made: 0,
        failed: failed.into_inner(),
        not_written,
        write_error,
        cancelled,
    }
}

/// The line a prep leaves for translations the disk did not keep: with the
/// disk's own reason when one failed, never a guess at one.
fn unwritten_line(count: u64, error: Option<&str>) -> String {
    match error {
        Some(error) => format!(
            "{count} translations could not be written to the cache ({error}); a start makes them again"
        ),
        None => format!(
            "{count} translations were not on disk yet when prep stopped waiting for them; a start makes them again"
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::unwritten_line;

    /// The line says the disk's own reason, and guesses none: a full disk
    /// was named for shaders that did not translate, on a disk 60 GB free.
    #[test]
    fn an_unwritten_translation_is_told_with_the_disks_reason() {
        let line = unwritten_line(3, Some("Access is denied. (os error 5)"));
        assert!(line.starts_with("3 translations could not be written"), "{line}");
        assert!(line.contains("Access is denied. (os error 5)"), "{line}");
        let line = unwritten_line(2, None);
        assert!(!line.contains("disk full") && !line.contains("is its disk"), "{line}");
    }
}
