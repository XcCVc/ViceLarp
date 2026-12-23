//! Starting `larp.exe`: the game run (its output kept in the window and in
//! `logs\play.log`, the last run's in `play.prev.log`, logs zipped when it
//! ends badly, the newest three such zips kept) and the one-shot
//! tools (`setup --dry-run`, `config`, `zip-logs`, `nv-profile`).

use std::collections::VecDeque;
use std::ffi::OsString;
use std::fs::File;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use crate::config::{Layout, Settings, stamp};

/// Lines of the game's output the window keeps.
const KEPT_LINES: usize = 4000;

/// Wakes the window when something it shows changed.
pub type Wake = Arc<dyn Fn() + Send + Sync>;

/// Where a game run is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Phase {
    Idle,
    /// Picking the console by the card (`larp setup --if-unset`).
    Preparing,
    Running {
        pid: u32,
        since: Instant,
    },
    /// Ended: its exit code, and the zip of the logs when it ended badly.
    Ended {
        code: Option<i32>,
        zip: Option<PathBuf>,
        after: Duration,
    },
    Failed(String),
}

impl Phase {
    pub fn busy(&self) -> bool {
        matches!(self, Phase::Preparing | Phase::Running { .. })
    }
}

/// The start of larp's whole-run frame-time line
/// (`larp_core::frametimes::LINE_START`).
pub(crate) const FRAME_REPORT: &str = "frame times over the whole run";

/// A run's frame-time figures, from larp's whole-run line.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FrameReport {
    pub average_fps: f64,
    pub p99_ms: f64,
    pub low1_fps: f64,
    /// With frame generation: about how many frames a second reached the
    /// screen.
    pub on_screen_fps: Option<f64>,
    /// Pipelines compiled during the run: its hitches, which the next run,
    /// finding them cached, does not have.
    pub compiled: Option<u64>,
    /// How busy the graphics card was on average, and in what share of the
    /// run's seconds it was at its limit, both in percent.
    pub card_busy: Option<f64>,
    pub card_at_limit: Option<f64>,
    /// The most of the card's own memory the run had in use, and the
    /// budget Windows gave the game then, in MB (the VRAM guard).
    pub card_memory: Option<(u64, u64)>,
}

/// From this many pipelines compiled in a run, its lows are said to be mostly
/// compiling (a new build's translator, a new driver, or a first start).
pub const COMPILE_RUN: u64 = 500;

/// From this share of seconds at its limit the card is said to have held the
/// frame rate; below [`CARD_ROOM`] busy on average it is said to have had room.
pub const CARD_HELD: f64 = 50.0;
pub const CARD_ROOM: f64 = 75.0;

impl FrameReport {
    /// The figures in one line, as the Play page and the toast show them.
    pub fn short(&self) -> String {
        let mut text = format!(
            "{:.1} fps average · 99th percentile {:.2} ms · 1% low {:.1} fps",
            self.average_fps, self.p99_ms, self.low1_fps
        );
        if let Some(shown) = self.on_screen_fps {
            text.push_str(&format!(" · about {shown:.0} fps on screen"));
        }
        let compiling = self.compiled.is_some_and(|n| n >= COMPILE_RUN);
        if let Some(n) = self.compiled.filter(|_| compiling) {
            text.push_str(&format!(" · {n} shaders compiled this run: its hitches, not the next run's"));
        }
        // What held the frame rate: the card, or not the card (the frame-rate
        // cap, or the game's and the layer's CPU work). A compiling run's card
        // waits on the compiles, so it says only the figure.
        if let Some(busy) = self.card_busy {
            let held = self.card_at_limit.is_some_and(|l| l >= CARD_HELD);
            if held && !compiling {
                text.push_str(&format!(
                    " · graphics card at its limit (busy {busy:.0}%): a faster upscaler mode or ray tracing off raises the fps"
                ));
            } else if busy < CARD_ROOM && !compiling {
                text.push_str(&format!(
                    " · the card had room (busy {busy:.0}%): the frame-rate cap or the CPU side set the pace, not the picture settings"
                ));
            } else {
                text.push_str(&format!(" · card busy {busy:.0}%"));
            }
        }
        text
    }
}

/// The figures back from a line [`FrameReport::short`] wrote: what an older
/// `launcher.ini` kept of its last run (`last_report`), before the runs were
/// kept whole. The share of seconds at the card's limit is not in it.
pub fn parse_short(text: &str) -> Option<FrameReport> {
    let number = |text: &str| -> Option<f64> {
        let text = text.trim();
        let end = text
            .find(|c: char| !(c.is_ascii_digit() || c == '.'))
            .unwrap_or(text.len());
        text[..end].parse().ok().filter(|v: &f64| v.is_finite())
    };
    let (mut average, mut p99, mut low) = (None, None, None);
    let mut report = FrameReport {
        average_fps: 0.0,
        p99_ms: 0.0,
        low1_fps: 0.0,
        on_screen_fps: None,
        compiled: None,
        card_busy: None,
        card_at_limit: None,
        card_memory: None,
    };
    for part in text.split(" · ") {
        if let Some(v) = part.strip_suffix(" fps average") {
            average = number(v);
        } else if let Some(v) = part.strip_prefix("99th percentile ") {
            p99 = number(v);
        } else if let Some(v) = part.strip_prefix("1% low ") {
            low = number(v);
        } else if let Some(v) = part.strip_prefix("about ").filter(|p| p.ends_with(" fps on screen")) {
            report.on_screen_fps = number(v);
        } else if let Some((n, _)) = part.split_once(" shaders compiled this run") {
            report.compiled = number(n).map(|n| n as u64);
        } else if let Some(at) = part.find("busy ") {
            report.card_busy = number(&part[at + "busy ".len()..]);
        }
    }
    report.average_fps = average?;
    report.p99_ms = p99?;
    report.low1_fps = low?;
    Some(report)
}

/// The figures of larp's whole-run frame-time line, if `line` is one (with
/// or without the log's own prefix).
pub fn frame_report(line: &str) -> Option<FrameReport> {
    let line = &line[line.find(FRAME_REPORT)?..];
    let number = |key: &str| -> Option<f64> {
        let rest = &line[line.find(key)? + key.len()..];
        let end = rest
            .find(|c: char| !(c.is_ascii_digit() || c == '.'))
            .unwrap_or(rest.len());
        rest[..end].parse().ok()
    };
    Some(FrameReport {
        average_fps: number("; average ")?,
        p99_ms: number(", 99th ")?,
        low1_fps: number("; 1% low ")?,
        // Counted by larp where it can (its presents and AMD's generated
        // frames); else its estimate, the average times the multiplier.
        on_screen_fps: number("; measured on screen ").or_else(|| number(" for each: about ")),
        compiled: number("; pipelines compiled during the run ").map(|n| n as u64),
        card_busy: number("; card busy "),
        card_at_limit: number(" at its limit in "),
        card_memory: card_memory_of(line),
    })
}

/// The run's most card memory and the budget then, in MB, from larp's
/// "; card memory peak 15120 of 15600 MB".
fn card_memory_of(line: &str) -> Option<(u64, u64)> {
    const KEY: &str = "; card memory peak ";
    let rest = &line[line.find(KEY)? + KEY.len()..];
    let (used, rest) = rest.split_once(" of ")?;
    let (budget, _) = rest.split_once(" MB")?;
    let (used, budget): (u64, u64) = (used.trim().parse().ok()?, budget.trim().parse().ok()?);
    (budget > 0).then_some((used, budget))
}

/// A game run's state, shared with the threads that follow it.
pub struct Game {
    pub phase: Mutex<Phase>,
    pub lines: Mutex<VecDeque<String>>,
    pub log: Mutex<Option<PathBuf>>,
    /// The run's latest frame-time figures larp logged.
    report: Mutex<Option<FrameReport>>,
    child: Mutex<Option<Child>>,
    stop: Mutex<bool>,
    /// Lines came since the window was last woken for them: the run's loop
    /// wakes it a few times a second at most, not once a line.
    fresh: std::sync::atomic::AtomicBool,
    /// The window is in front to show those lines. Minimized, or behind
    /// the game, it is not: the lines wait and the window sleeps (a change
    /// of phase wakes it all the same).
    watching: std::sync::atomic::AtomicBool,
    /// The run is in larp.exe's own Safe Mode ([`crate::saferun`]).
    recovering: std::sync::atomic::AtomicBool,
}

impl Default for Game {
    fn default() -> Self {
        Self {
            phase: Mutex::new(Phase::Idle),
            lines: Mutex::new(VecDeque::new()),
            log: Mutex::new(None),
            report: Mutex::new(None),
            child: Mutex::new(None),
            stop: Mutex::new(false),
            fresh: std::sync::atomic::AtomicBool::new(false),
            watching: std::sync::atomic::AtomicBool::new(true),
            recovering: std::sync::atomic::AtomicBool::new(false),
        }
    }
}

/// The longest `larp setup` and `larp zip-logs` may take: they read a file
/// or two and ask the card, and one stuck in a driver is ended.
const TOOL_LIMIT: Duration = Duration::from_secs(60);

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl Game {
    pub fn phase(&self) -> Phase {
        lock(&self.phase).clone()
    }

    /// Whether the latest start went into larp.exe's own Safe Mode.
    pub fn recovering(&self) -> bool {
        self.recovering.load(std::sync::atomic::Ordering::Relaxed)
    }

    fn set(&self, phase: Phase, wake: &Wake) {
        *lock(&self.phase) = phase;
        wake();
    }

    /// The run's latest frame-time figures, once larp logged some.
    pub fn report(&self) -> Option<FrameReport> {
        *lock(&self.report)
    }

    pub fn push(&self, line: String) {
        if let Some(report) = frame_report(&line) {
            *lock(&self.report) = Some(report);
        }
        let mut lines = lock(&self.lines);
        if lines.len() >= KEPT_LINES {
            lines.pop_front();
        }
        lines.push_back(line);
    }

    /// Whether the window is in front to show the run's lines (each frame).
    pub fn set_watching(&self, on: bool) {
        self.watching.store(on, std::sync::atomic::Ordering::Relaxed);
    }

    /// Whether the run's loop wakes the window for lines now: some came,
    /// and the window is in front to show them. Lines that came while it
    /// was not wait for it, so it catches up once it is.
    fn wake_for_lines(&self) -> bool {
        self.watching.load(std::sync::atomic::Ordering::Relaxed) && self.fresh.swap(false, std::sync::atomic::Ordering::Relaxed)
    }

    /// Whether the Stop button ended the last run.
    pub fn stopped(&self) -> bool {
        *lock(&self.stop)
    }

    /// Ends the running game, or its start (the window's Stop and Cancel).
    pub fn stop(&self) {
        *lock(&self.stop) = true;
        if let Some(child) = lock(&self.child).as_mut() {
            let _ = child.kill();
        }
    }
}

/// A command with no console window of its own.
pub(crate) fn quiet(program: &Path) -> Command {
    let mut cmd = Command::new(program);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd
}

/// Windows PowerShell (5.1), quiet, for the launcher's downloads. The module
/// path PowerShell 7 leaves to what is started from it is taken off: with
/// it, 5.1 takes 7's modules and has no `Get-FileHash`. It finds its own.
pub(crate) fn windows_powershell() -> Command {
    let mut cmd = quiet(Path::new("powershell.exe"));
    cmd.env_remove("PSModulePath");
    cmd
}

pub fn now_stamp() -> String {
    stamp(
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_secs()),
    )
}

/// How a start is made.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// With the player's settings.
    Normal,
    /// Safe mode, for this one start: every mod off and plain graphics
    /// (`Settings::safe_environment`), and nothing written that outlasts the
    /// run: not `launcher.ini` (the window keeps nothing of it), not the F10
    /// menu's file (no text style, no console picked by the card), not
    /// Quick Resume's switch. The save backups are made as always.
    Safe,
    /// With the player's settings, and Quick Resume's offer on for this
    /// start only (the Glass hero's Resume): GG Extras asks, once in free
    /// roam, whether to go back to the spot it kept. The switch on the
    /// Play page is left as it is.
    Resume,
    /// A round of the mod hunt: as Normal, and never in larp.exe's own Safe
    /// Mode, which loads no mods.
    Hunt,
}

/// Whether a start in `mode` writes Quick Resume's switch on, the Play
/// page's switch being `offered`: as the switch is, or on for a Resume.
/// Safe mode writes nothing (`run` skips it).
pub fn offers_resume(mode: Mode, offered: bool) -> bool {
    offered || mode == Mode::Resume
}

/// Starts the game on a thread of its own, in `mode`, and returns at once.
pub fn start_as(game: Arc<Game>, layout: Layout, settings: Settings, mode: Mode, wake: Wake) {
    if game.phase().busy() {
        return;
    }
    lock(&game.lines).clear();
    *lock(&game.report) = None;
    *lock(&game.stop) = false;
    game.recovering.store(false, std::sync::atomic::Ordering::Relaxed);
    game.set(Phase::Preparing, &wake);
    std::thread::spawn(move || {
        let result = run(&game, &layout, &settings, mode, &wake);
        if let Err(e) = result {
            game.push(format!("[launcher] {e}"));
            game.set(Phase::Failed(e), &wake);
        }
    });
}

fn run(game: &Arc<Game>, layout: &Layout, settings: &Settings, mode: Mode, wake: &Wake) -> Result<(), String> {
    let safe = mode == Mode::Safe;
    let mut env = if safe { settings.safe_environment(layout) } else { settings.environment(layout) };
    let refuse = mode == Mode::Hunt || settings.safe_mode_refused;
    let cache = crate::migrate::cache_dir(&env, layout);
    let refusal = crate::saferun::refuse(&env, &cache, &settings.mod_runs, refuse);
    let cleared = refusal == crate::saferun::Refusal::Cleared;
    env.extend(refusal.variable());
    let plain;
    let settings = if safe {
        plain = settings.safe_mode();
        &plain
    } else {
        settings
    };
    let exe = settings
        .game_exe()
        .ok_or("Pick the game folder first (Play page).")?;
    if !exe.is_file() {
        return Err(format!(
            "{} is not there. Pick the folder that holds it.",
            exe.display()
        ));
    }
    if !layout.larp_exe.is_file() {
        return Err(format!(
            "{} is missing. Put ViceLarp.exe in the Larp folder, next to bin\\.",
            layout.larp_exe.display()
        ));
    }
    for dir in ["cache", "data", "logs", "mods"] {
        let _ = std::fs::create_dir_all(layout.root.join(dir));
    }
    game.push(format!(
        "[launcher] ViceLarp launcher {}",
        crate::VERSION
    ));
    if cleared {
        game.push(
            "[launcher] the last run's Safe Mode marker is cleared: this start uses your settings and keeps its shader list"
                .into(),
        );
    }
    if safe {
        game.push(
            "[launcher] safe mode, this start only: every mod off, frame generation and the upscaler off, \
             60 fps, no HDR, your other graphics choices and extra variables left out; nothing is saved"
                .into(),
        );
    }
    game.push(format!("[launcher] game: {}", exe.display()));
    for (k, v) in &env {
        game.push(format!("[launcher] {k}={v}"));
    }
    if settings.backup_saves {
        let data = crate::saves::data_dir(&env, layout);
        match crate::saves::backup_as(&data, &now_stamp(), crate::saves::KEEP, crate::saves::Kind::BeforeStart) {
            Ok(done) => game.push(format!("[launcher] {}", done.describe())),
            // A backup that fails never stops the start; it says why.
            Err(e) => game.push(format!("[launcher] save backup skipped: {e}")),
        }
    }
    if *lock(&game.stop) {
        game.set(Phase::Idle, wake);
        return Ok(());
    }
    // Before the setup below, which may make the menu's file. Safe mode
    // writes neither: the menu's file stays as it is.
    if !safe && let Some(done) = crate::textstyle::at_start(settings, layout) {
        game.push(format!("[launcher] {done}"));
    }

    if settings.console.is_empty() && !safe {
        // As Play.cmd: the card picks the console once; a choice made since
        // in F10 (or by an earlier setup) stays.
        let args: Vec<OsString> = vec![
            "setup".into(),
            exe.as_os_str().to_owned(),
            "--if-unset".into(),
        ];
        let mut cmd = quiet(&layout.larp_exe);
        cmd.args(&args)
            .args(settings.lang_args())
            .envs(env.iter().map(|(k, v)| (k, v)))
            .current_dir(&layout.root);
        // In the game's slot meanwhile: Cancel ends it.
        let setup = crate::prep::capture_within(cmd, TOOL_LIMIT, &game.child);
        let out = strip_ansi(&setup.out);
        for line in out.lines() {
            game.push(format!("[setup] {line}"));
        }
        if *lock(&game.stop) {
            game.set(Phase::Idle, wake);
            return Ok(());
        }
        if setup.timed_out {
            return Err(format!(
                "Picking the console took over {} s and was stopped: the graphics driver may be stuck. Choose Series X or Series S on the Graphics page, or restart the PC.",
                TOOL_LIMIT.as_secs()
            ));
        }
        let code = setup.code;
        if code != Some(0) {
            // larp says why it stopped (a folder that is not the install, an
            // unreadable config); only with no reason is the card the guess.
            return Err(setup_error(&out).unwrap_or_else(|| {
                "The console could not be picked by the card. Choose Series X or Series S on the Graphics page.".into()
            }));
        }
    }
    if *lock(&game.stop) {
        game.set(Phase::Idle, wake);
        return Ok(());
    }

    // `play.log`, as the docs name the run's output; the run before it
    // stays as `play.prev.log`. `zip-logs` takes every log in the folder, so
    // two files rather than one a run keep a report small.
    let log_path = layout.logs().join("play.log");
    let _ = std::fs::rename(&log_path, layout.logs().join("play.prev.log"));
    let log = File::create(&log_path)
        .ok()
        .map(|f| Arc::new(Mutex::new(f)));
    if let Some(log) = &log {
        let _ = writeln!(
            lock(log),
            "[launcher] ViceLarp launcher {}, started {} UTC",
            crate::VERSION,
            now_stamp()
        );
    }
    *lock(&game.log) = Some(log_path.clone());
    game.push(format!("[launcher] log: {}", log_path.display()));

    // GG Extras reads it; in safe mode no mod loads, and nothing is written.
    if !safe {
        let _ = crate::quickresume::write_flag(offers_resume(mode, crate::quickresume::offered()));
    }
    // A plan left switched by a launcher that ended mid-run goes back first.
    for line in [
        crate::pccheck::after_play(&layout.root),
        crate::pccheck::before_play(&settings.power_plan, &layout.root),
    ]
    .into_iter()
    .flatten()
    {
        game.push(format!("[launcher] {line}"));
    }
    let spawned = quiet(&layout.larp_exe)
        .args(settings.run_args(&exe))
        .envs(env.iter().map(|(k, v)| (k, v)))
        .current_dir(&layout.root)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn();
    let mut child = match spawned {
        Ok(child) => child,
        Err(e) => {
            if let Some(line) = crate::pccheck::after_play(&layout.root) {
                game.push(format!("[launcher] {line}"));
            }
            return Err(format!("larp.exe did not start: {e}"));
        }
    };
    let since = Instant::now();
    let pid = child.id();
    let readers: Vec<_> = [
        child
            .stdout
            .take()
            .map(|o| Box::new(o) as Box<dyn Read + Send>),
        child
            .stderr
            .take()
            .map(|e| Box::new(e) as Box<dyn Read + Send>),
    ]
    .into_iter()
    .flatten()
    .map(|stream| follow(stream, Arc::clone(game), log.clone()))
    .collect();
    *lock(&game.child) = Some(child);
    game.set(Phase::Running { pid, since }, wake);
    let mut phone = crate::phonemap::Session::begin(wake.clone());

    // The save timeline: a backup each time the game has written a new save
    // (`crate::timeline`), looked for every five seconds.
    let mut watch = settings
        .backup_saves
        .then(|| crate::timeline::Watch::new(&crate::saves::data_dir(&env, layout)));
    let mut ticks = 0u32;
    let code = loop {
        std::thread::sleep(Duration::from_millis(250));
        {
            let mut guard = lock(&game.child);
            let Some(child) = guard.as_mut() else {
                break None;
            };
            match child.try_wait() {
                Ok(Some(status)) => break status.code(),
                Ok(None) => {}
                Err(_) => break None,
            }
        }
        ticks += 1;
        if game.wake_for_lines() {
            wake();
        }
        phone.tick();
        if ticks.is_multiple_of(20)
            && let Some(w) = watch.as_mut()
        {
            for line in w.look(&now_stamp(), crate::saves::KEEP) {
                game.push(line);
            }
        }
    };
    *lock(&game.child) = None;
    drop(phone);
    if let Some(line) = crate::pccheck::after_play(&layout.root) {
        game.push(format!("[launcher] {line}"));
    }
    // A save written just before the game closed: two looks, as it has stopped changing.
    if let Some(w) = watch.as_mut() {
        for _ in 0..2 {
            for line in w.look(&now_stamp(), crate::saves::KEEP) {
                game.push(line);
            }
        }
    }
    for r in readers {
        let _ = r.join();
    }
    let after = since.elapsed();
    let stopped = *lock(&game.stop);
    game.push(format!(
        "[launcher] larp.exe ended with code {code:?} after {}",
        minutes(after)
    ));

    let zip = if code != Some(0) && !stopped {
        game.push("[launcher] bundling the logs for a report (larp.exe zip-logs)".into());
        let mut cmd = quiet(&layout.larp_exe);
        cmd.arg("zip-logs")
            .envs(env.iter().map(|(k, v)| (k, v)))
            .current_dir(&layout.root);
        let zipped = crate::prep::capture_within(cmd, TOOL_LIMIT, &game.child);
        let out = strip_ansi(&zipped.out);
        for line in out.lines() {
            game.push(format!("[zip-logs] {line}"));
        }
        let zip = zip_path(&out);
        if let Some(made) = &zip {
            for gone in prune_report_zips(&layout.logs(), made) {
                game.push(format!("[launcher] removed an older report zip: {}", gone.display()));
            }
        }
        zip
    } else {
        None
    };
    game.set(Phase::Ended { code, zip, after }, wake);
    Ok(())
}

fn follow(
    stream: Box<dyn Read + Send>,
    game: Arc<Game>,
    log: Option<Arc<Mutex<File>>>,
) -> std::thread::JoinHandle<()> {
    std::thread::spawn(move || {
        let mut reader = BufReader::new(stream);
        let mut buf = Vec::new();
        loop {
            buf.clear();
            match reader.read_until(b'\n', &mut buf) {
                Ok(0) | Err(_) => break,
                Ok(_) => {}
            }
            if let Some(log) = &log {
                let _ = lock(log).write_all(&buf);
            }
            let line = String::from_utf8_lossy(&buf)
                .trim_end_matches(['\r', '\n'])
                .to_owned();
            let line = strip_ansi(&line);
            if crate::saferun::says_so(&line) {
                game.recovering.store(true, std::sync::atomic::Ordering::Relaxed);
            }
            game.push(line);
            // The run's loop wakes the window for these (`Game::fresh`).
            game.fresh.store(true, std::sync::atomic::Ordering::Relaxed);
        }
    })
}

/// A line without terminal colour codes (`ESC [ ... m`).
/// The reason in an anyhow report `larp setup` printed: the `Error:` line,
/// and the first cause under `Caused by:` (numbered when there are more).
pub(crate) fn setup_error(out: &str) -> Option<String> {
    let out = strip_ansi(out);
    let mut lines = out.lines().map(str::trim);
    let head = lines.find_map(|l| l.strip_prefix("Error:"))?.trim().to_owned();
    if head.is_empty() {
        return None;
    }
    let cause = lines
        .skip_while(|l| *l != "Caused by:")
        .skip(1)
        .find(|l| !l.is_empty())
        .map(|l| match l.split_once(": ") {
            Some((n, rest)) if !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()) => rest,
            _ => l,
        });
    Some(match cause {
        Some(cause) => format!("{head}: {cause}"),
        None => head,
    })
}

pub fn strip_ansi(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\u{1b}' && chars.peek() == Some(&'[') {
            chars.next();
            for c in chars.by_ref() {
                if c.is_ascii_alphabetic() {
                    break;
                }
            }
        } else {
            out.push(c);
        }
    }
    out
}

/// How many report zips a crash leaves in `logs\` (the newest).
const REPORT_ZIPS_KEPT: usize = 3;

/// Whether `name` is a report zip `larp zip-logs` writes,
/// `larp-logs-<stamp>.zip` or `larp-logs-<stamp>-<n>.zip`, and its order.
fn report_zip(name: &str) -> Option<(u64, u64)> {
    let rest = name.strip_prefix("larp-logs-")?.strip_suffix(".zip")?;
    let (stamp, n) = rest.split_once('-').unwrap_or((rest, "0"));
    let number = |s: &str| {
        (!s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()))
            .then(|| s.parse::<u64>().ok())
            .flatten()
    };
    Some((number(stamp)?, number(n)?))
}

/// After a crash's report zip `made`: the report zips in `dir` past the
/// newest [`REPORT_ZIPS_KEPT`] are removed, `made` always kept. Only files
/// named as `larp zip-logs` names them; nothing else in `dir` is touched.
/// Gives what was removed.
fn prune_report_zips(dir: &Path, made: &Path) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let made = made.file_name();
    let mut zips: Vec<((u64, u64), PathBuf)> = entries
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_file()))
        .filter_map(|e| {
            let name = e.file_name();
            let order = report_zip(name.to_str()?)?;
            // The zip just made sorts first, whatever its name says.
            let order = if Some(name.as_os_str()) == made { (u64::MAX, u64::MAX) } else { order };
            Some((order, e.path()))
        })
        .collect();
    zips.sort_by_key(|z| std::cmp::Reverse(z.0));
    zips.into_iter()
        .skip(REPORT_ZIPS_KEPT)
        .filter_map(|(_, path)| std::fs::remove_file(&path).is_ok().then_some(path))
        .collect()
}

/// The `.zip` path `larp zip-logs` printed.
pub fn zip_path(out: &str) -> Option<PathBuf> {
    out.lines().rev().find_map(|line| {
        let end = line.to_ascii_lowercase().rfind(".zip")? + 4;
        let start = line[..end]
            .char_indices()
            .rev()
            .find(|&(i, c)| c == ' ' && looks_like_path_start(&line[i + 1..end]))
            .map_or(0, |(i, _)| i + 1);
        let path = line[start..end].trim().trim_matches(['"', '\'', '`']);
        (!path.is_empty()).then(|| PathBuf::from(path))
    })
}

fn looks_like_path_start(s: &str) -> bool {
    let b = s.as_bytes();
    (b.len() > 2 && b[0].is_ascii_alphabetic() && b[1] == b':')
        || s.starts_with("\\\\")
        || s.starts_with('/')
}

fn minutes(d: Duration) -> String {
    let s = d.as_secs();
    format!("{}:{:02}", s / 60, s % 60)
}

/// Runs `larp.exe` with `args` to its end and returns its exit code and
/// output (both streams).
pub fn capture(
    larp: &Path,
    args: &[OsString],
    env: &[(String, String)],
    dir: &Path,
) -> (Option<i32>, String) {
    match quiet(larp)
        .args(args)
        .envs(env.iter().map(|(k, v)| (k, v)))
        .current_dir(dir)
        .stdin(Stdio::null())
        .output()
    {
        Ok(out) => {
            let mut text = String::from_utf8_lossy(&out.stdout).into_owned();
            let err = String::from_utf8_lossy(&out.stderr);
            if !err.trim().is_empty() {
                if !text.is_empty() && !text.ends_with('\n') {
                    text.push('\n');
                }
                text.push_str(&err);
            }
            (out.status.code(), strip_ansi(&text))
        }
        Err(e) => (None, format!("could not start {}: {e}", larp.display())),
    }
}

/// A tool's output, filled in by its thread.
pub struct Tool {
    pub busy: Mutex<bool>,
    pub title: Mutex<String>,
    /// Shared, not copied: the window reads it every frame.
    pub output: Mutex<Arc<str>>,
    /// An update is being installed: nothing starts (it replaces larp.exe
    /// and the files the tools write).
    held: std::sync::atomic::AtomicBool,
}

impl Default for Tool {
    fn default() -> Self {
        Self {
            busy: Mutex::new(false),
            title: Mutex::new(String::new()),
            output: Mutex::new(Arc::from("")),
            held: std::sync::atomic::AtomicBool::new(false),
        }
    }
}

impl Tool {
    pub fn is_busy(&self) -> bool {
        *lock(&self.busy)
    }

    pub fn snapshot(&self) -> (String, Arc<str>) {
        (lock(&self.title).clone(), Arc::clone(&lock(&self.output)))
    }

    /// The running (or last) tool's name.
    pub fn title(&self) -> String {
        lock(&self.title).clone()
    }

    /// While `on`, [`Self::spawn`] starts nothing and says why.
    pub fn hold(&self, on: bool) {
        self.held.store(on, std::sync::atomic::Ordering::Relaxed);
    }

    /// Runs `job` on a thread; its text replaces the tool output.
    pub fn spawn(
        self: &Arc<Self>,
        title: &str,
        wake: Wake,
        job: impl FnOnce() -> String + Send + 'static,
    ) {
        if self.is_busy() {
            return;
        }
        *lock(&self.title) = title.to_owned();
        if self.held.load(std::sync::atomic::Ordering::Relaxed) {
            *lock(&self.output) =
                Arc::from("Not started: an update is being installed. Try again once it is done.");
            wake();
            return;
        }
        *lock(&self.busy) = true;
        *lock(&self.output) = Arc::from("Working...");
        wake();
        let me = Arc::clone(self);
        let wake_too = wake.clone();
        let spawned = std::thread::Builder::new().name("launcher-tool".into()).spawn(move || {
            let text = job();
            *lock(&me.output) = Arc::from(text);
            *lock(&me.busy) = false;
            wake();
        });
        if let Err(e) = spawned {
            *lock(&self.output) = Arc::from(format!("Not started: Windows would not start a thread for it ({e})."));
            *lock(&self.busy) = false;
            wake_too();
        }
    }
}

/// Runs `program` with `parameters` as Administrator (the UAC prompt) and
/// waits for it; its exit code, or why it did not run.
#[cfg(windows)]
pub fn elevated(program: &str, parameters: &str, dir: &Path) -> Result<u32, String> {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Threading::{GetExitCodeProcess, INFINITE, WaitForSingleObject};
    use windows::Win32::UI::Shell::{SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW, ShellExecuteExW};
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    use windows::core::PCWSTR;

    let wide = |s: &str| {
        s.encode_utf16()
            .chain(std::iter::once(0))
            .collect::<Vec<u16>>()
    };
    let (verb, file, params) = (wide("runas"), wide(program), wide(parameters));
    let directory = wide(&dir.to_string_lossy());
    let mut info = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOCLOSEPROCESS,
        lpVerb: PCWSTR(verb.as_ptr()),
        lpFile: PCWSTR(file.as_ptr()),
        lpParameters: PCWSTR(params.as_ptr()),
        lpDirectory: PCWSTR(directory.as_ptr()),
        nShow: SW_SHOWNORMAL.0,
        ..Default::default()
    };
    // SAFETY: every string outlives the call; the process handle it returns
    // is waited on and closed here.
    unsafe {
        ShellExecuteExW(&mut info).map_err(|e| format!("not started (UAC declined?): {e}"))?;
        if info.hProcess.is_invalid() {
            return Ok(0);
        }
        WaitForSingleObject(info.hProcess, INFINITE);
        let mut code = 0u32;
        let _ = GetExitCodeProcess(info.hProcess, &mut code);
        let _ = CloseHandle(info.hProcess);
        Ok(code)
    }
}

/// Opens a folder or file with its usual program.
pub fn open(path: &Path) {
    #[cfg(windows)]
    {
        let _ = Command::new("explorer.exe").arg(path).spawn();
    }
    #[cfg(not(windows))]
    {
        let _ = path;
    }
}

/// Opens a text file in Notepad.
pub fn edit(path: &Path) {
    #[cfg(windows)]
    {
        let _ = Command::new("notepad.exe").arg(path).spawn();
    }
    #[cfg(not(windows))]
    {
        let _ = path;
    }
}

/// Deletes what is inside `dir` (not `dir` itself); how many entries went
/// and the first error.
pub fn empty_dir(dir: &Path) -> (usize, Option<String>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return (0, None);
    };
    let mut gone = 0;
    let mut first_err = None;
    for entry in entries.flatten() {
        let path = entry.path();
        let r = if entry.file_type().is_ok_and(|t| t.is_dir()) {
            std::fs::remove_dir_all(&path)
        } else {
            std::fs::remove_file(&path)
        };
        match r {
            Ok(()) => gone += 1,
            Err(e) if first_err.is_none() => first_err = Some(format!("{}: {e}", path.display())),
            Err(_) => {}
        }
    }
    (gone, first_err)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Started from PowerShell 7, the launcher has its module path: Windows'
    /// own PowerShell must not get it (no `Get-FileHash` otherwise).
    #[test]
    fn windows_powershell_does_not_get_powershell_7s_modules() {
        let cmd = windows_powershell();
        let gone = |k: &str| cmd.get_envs().any(|(n, v)| n.eq_ignore_ascii_case(k) && v.is_none());
        assert!(gone("PSModulePath"));
        assert_eq!(cmd.get_program(), "powershell.exe");
        // Every script goes through it.
        for (name, src) in [
            ("ready.rs", include_str!("ready.rs")),
            ("modlib.rs", include_str!("modlib.rs")),
            ("modget.rs", include_str!("modget.rs")),
        ] {
            assert!(src.contains("run::windows_powershell()") && !src.contains("(\"powershell.exe\")"), "{name}");
        }
    }

    #[test]
    fn resume_offers_the_kept_spot_for_its_start_only() {
        // Resume writes the offer on whatever the Play page's switch says;
        // a normal start writes the switch as it is.
        assert!(offers_resume(Mode::Resume, false));
        assert!(offers_resume(Mode::Resume, true));
        assert!(!offers_resume(Mode::Normal, false));
        assert!(offers_resume(Mode::Normal, true));
    }

    #[test]
    fn the_window_sleeps_through_lines_it_is_not_in_front_for() {
        let game = Game::default();
        let line = |g: &Game| g.fresh.store(true, std::sync::atomic::Ordering::Relaxed);
        // In front: a wake for new lines, once.
        line(&game);
        assert!(game.wake_for_lines());
        assert!(!game.wake_for_lines());
        // Minimized or behind the game: none, however many lines come.
        game.set_watching(false);
        line(&game);
        line(&game);
        assert!(!game.wake_for_lines());
        assert!(!game.wake_for_lines());
        // Back in front: one wake for what came meanwhile.
        game.set_watching(true);
        assert!(game.wake_for_lines());
        assert!(!game.wake_for_lines());
    }

    /// The line `larp_core::frametimes`'s own test holds: change both
    /// together.
    const SAMPLE: &str = "frame times over the whole run (the title's frames, from 10 s after the first): 12345 \
                          frames in 98.2 s; average 125.7 fps (7.96 ms); median 7.90 ms, 95th percentile 9.10, 99th \
                          11.40, 99.9th 18.25, longest 240.00; 1% low 84.1 fps, 0.1% low 51.3 fps; frames of 50 ms \
                          or more 3, of 100 ms or more 1";

    #[test]
    fn larps_frame_report_line_is_read() {
        let r = frame_report(SAMPLE).unwrap();
        assert_eq!(
            r,
            FrameReport {
                average_fps: 125.7,
                p99_ms: 11.4,
                low1_fps: 84.1,
                on_screen_fps: None,
                compiled: None,
                card_busy: None,
                card_at_limit: None,
                card_memory: None,
            }
        );
        // As play.log has it, after the log's own prefix.
        let logged = format!("2026-12-10T12:00:00.123456Z  INFO larp_core::frametimes: {SAMPLE}");
        assert_eq!(frame_report(&logged), Some(r));
        let generated = format!("{SAMPLE}; frame generation shows 2 for each: about 251 fps on screen");
        assert_eq!(frame_report(&generated).and_then(|r| r.on_screen_fps), Some(251.0));
        assert_eq!(
            r.short(),
            "125.7 fps average · 99th percentile 11.40 ms · 1% low 84.1 fps"
        );
        assert!(frame_report(&generated).unwrap().short().ends_with(" · about 251 fps on screen"));
        // A run that compiled many pipelines says its lows are those; a few
        // (new places in a cached run) are not worth a word.
        // The rate larp counted goes before its estimate; a line without it reads as before.
        let counted = format!("{generated}; measured on screen 118.4 fps; pipelines compiled during the run 12");
        assert_eq!(frame_report(&counted).unwrap().on_screen_fps, Some(118.4));
        assert_eq!(frame_report(&generated).unwrap().on_screen_fps, Some(251.0));
        let compiling = format!("{SAMPLE}; frame generation shows 2 for each: about 251 fps on screen; pipelines compiled during the run 3412");
        let c = frame_report(&compiling).unwrap();
        assert_eq!((c.on_screen_fps, c.compiled), (Some(251.0), Some(3412)));
        assert!(c.short().ends_with(" · 3412 shaders compiled this run: its hitches, not the next run's"), "{}", c.short());
        let few = frame_report(&format!("{SAMPLE}; pipelines compiled during the run 12")).unwrap();
        assert_eq!(few.short(), r.short());
        // How busy the card was says what held the frame rate.
        let card = |busy: u32, limit: u32, compiled: u32| {
            frame_report(&format!(
                "{SAMPLE}; pipelines compiled during the run {compiled}; card busy {busy}% on average, at its limit in {limit}% of seconds"
            ))
            .unwrap()
        };
        let gpu = card(97, 88, 0);
        assert_eq!((gpu.card_busy, gpu.card_at_limit), (Some(97.0), Some(88.0)));
        assert!(gpu.short().ends_with(" · graphics card at its limit (busy 97%): a faster upscaler mode or ray tracing off raises the fps"), "{}", gpu.short());
        assert!(card(58, 3, 0).short().ends_with(" · the card had room (busy 58%): the frame-rate cap or the CPU side set the pace, not the picture settings"));
        assert!(card(82, 30, 0).short().ends_with(" · card busy 82%"));
        // A compiling run's card waits on the compiles: only the figure.
        assert!(card(40, 0, 3000).short().ends_with("its hitches, not the next run's · card busy 40%"));
        // The run's most card memory, against the budget then (the VRAM guard).
        let memory = frame_report(&format!("{SAMPLE}; card busy 82% on average, at its limit in 30% of seconds; card memory peak 15120 of 15600 MB; frame-rate hold on: 1 step down, 0 up")).unwrap();
        assert_eq!((memory.card_busy, memory.card_memory), (Some(82.0), Some((15_120, 15_600))));
        assert_eq!(card_memory_of("; card memory peak 15120 of 0 MB"), None);
        assert_eq!(card_memory_of("; card memory peak lots of 16000 MB"), None);
        // Other lines, and a cut one, are not reports.
        assert_eq!(frame_report("125.7 fps, 8.0 ms/frame (2.0 ms preparing)"), None);
        assert_eq!(frame_report("frame times over the whole run: garbled"), None);
    }

    #[test]
    fn a_short_line_gives_its_figures_back() {
        let full = frame_report(&format!(
            "{SAMPLE}; frame generation shows 2 for each: about 251 fps on screen; pipelines compiled during the run 3412; card busy 97% on average, at its limit in 88% of seconds"
        ))
        .unwrap();
        let back = parse_short(&full.short()).unwrap();
        assert_eq!(
            back,
            FrameReport {
                card_at_limit: None,
                card_memory: None,
                ..full
            }
        );
        for busy in [(58, 3), (82, 30)] {
            let r = frame_report(&format!("{SAMPLE}; card busy {}% on average, at its limit in {}% of seconds", busy.0, busy.1))
                .unwrap();
            assert_eq!(parse_short(&r.short()).and_then(|r| r.card_busy), Some(f64::from(busy.0)));
        }
        let plain = frame_report(SAMPLE).unwrap();
        assert_eq!(parse_short(&plain.short()), Some(plain));
        // Not one of its lines, or one cut short: nothing.
        assert_eq!(parse_short(""), None);
        assert_eq!(parse_short("125.7 fps average · 99th percentile 11.40 ms"), None);
        assert_eq!(parse_short("garbled · text"), None);
    }

    #[test]
    fn the_run_keeps_its_latest_report() {
        let g = Game::default();
        assert_eq!(g.report(), None);
        g.push(SAMPLE.into());
        g.push("[launcher] larp.exe ended with code Some(0) after 1:38".into());
        assert_eq!(g.report().map(|r| r.average_fps), Some(125.7));
        g.push(SAMPLE.replace("average 125.7", "average 99.5"));
        assert_eq!(g.report().map(|r| r.average_fps), Some(99.5));
    }

    #[test]
    fn colour_codes_are_stripped() {
        assert_eq!(
            strip_ansi("\u{1b}[32m INFO\u{1b}[0m larp: ok"),
            " INFO larp: ok"
        );
        assert_eq!(strip_ansi("plain"), "plain");
    }

    #[test]
    fn a_failed_setup_names_larps_reason() {
        // As larp.exe printed it for a folder that is not the install.
        let out = "D3D12 runtime: asking Windows for SDK version 4 (no D3D12\\D3D12Core.dll beside larp.exe)\n\
                   Error: reading Z:\\G\\MicrosoftGame.config (is this the game's executable or folder?)\n\
                   \n\
                   Caused by:\n    File not found. (os error 2)\n";
        assert_eq!(
            setup_error(out).as_deref(),
            Some("reading Z:\\G\\MicrosoftGame.config (is this the game's executable or folder?): File not found. (os error 2)")
        );
        let numbered = "Error: no card\n\nCaused by:\n    0: DXGI found 0 adapters\n    1: E_FAIL\n";
        assert_eq!(setup_error(numbered).as_deref(), Some("no card: DXGI found 0 adapters"));
        assert_eq!(setup_error("Error: \u{1b}[31mbad\u{1b}[0m\n").as_deref(), Some("bad"));
        assert_eq!(setup_error("console set to series-x\n"), None);
        assert_eq!(setup_error("Error:\n"), None);
    }

    #[test]
    fn the_zip_path_is_found_in_zip_logs_output() {
        let out = "Collected 12 files\nWrote C:\\Games\\Larp\\logs\\larp-logs-20261209-101500.zip (1.2 MB)\nReview it first.";
        assert_eq!(
            zip_path(out),
            Some(PathBuf::from(
                "C:\\Games\\Larp\\logs\\larp-logs-20261209-101500.zip"
            ))
        );
        let spaced = "Saved: D:\\My Games\\Larp\\logs\\larp-logs-1.zip";
        assert_eq!(
            zip_path(spaced),
            Some(PathBuf::from("D:\\My Games\\Larp\\logs\\larp-logs-1.zip"))
        );
        assert_eq!(zip_path("nothing here"), None);
    }

    #[test]
    fn only_larps_report_zips_are_known_by_name() {
        assert_eq!(report_zip("larp-logs-1734790000.zip"), Some((1_734_790_000, 0)));
        assert_eq!(report_zip("larp-logs-1734790000-2.zip"), Some((1_734_790_000, 2)));
        for other in [
            "play.log",
            "larp-logs-.zip",
            "larp-logs-12.zip.txt",
            "larp-logs-12-.zip",
            "larp-logs-12-3-4.zip",
            "larp-logs-mine.zip",
            "my-larp-logs-12.zip",
            "LARP-LOGS-12.ZIP",
            "larp-logs-١٢.zip",
            "larp-logs-99999999999999999999999.zip",
        ] {
            assert_eq!(report_zip(other), None, "{other}");
        }
    }

    #[test]
    fn a_crash_keeps_the_newest_three_report_zips_and_nothing_else_goes() {
        let dir = std::env::temp_dir().join(format!("vicelarp-zips-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("larp-logs-1.zip")).unwrap();
        let zips = [
            "larp-logs-100.zip",
            "larp-logs-300.zip",
            "larp-logs-300-1.zip",
            "larp-logs-200.zip",
            "larp-logs-400.zip",
        ];
        let others = [
            "play.log",
            "play.prev.log",
            "larp-logs-mine.zip",
            "notes-larp-logs-50.zip",
            "larp-logs-5.zip.txt",
        ];
        for name in zips.iter().chain(&others) {
            std::fs::write(dir.join(name), b"x").unwrap();
        }
        let gone = prune_report_zips(&dir, &dir.join("larp-logs-400.zip"));
        let mut gone: Vec<String> =
            gone.iter().map(|p| p.file_name().unwrap().to_string_lossy().into_owned()).collect();
        gone.sort();
        assert_eq!(gone, ["larp-logs-100.zip", "larp-logs-200.zip"]);
        let newest = ["larp-logs-300.zip", "larp-logs-300-1.zip", "larp-logs-400.zip"];
        for kept in newest.iter().chain(&others) {
            assert!(dir.join(kept).is_file(), "{kept} kept");
        }
        assert!(dir.join("larp-logs-1.zip").is_dir(), "a folder is never removed");
        // The zip just made stays, whatever its name says (a clock set back).
        std::fs::write(dir.join("larp-logs-7.zip"), b"x").unwrap();
        let gone = prune_report_zips(&dir, &dir.join("larp-logs-7.zip"));
        assert_eq!(gone, [dir.join("larp-logs-300.zip")]);
        assert!(dir.join("larp-logs-7.zip").is_file());
        // A folder that is not there: nothing, no panic.
        let none = dir.join("none");
        assert!(prune_report_zips(&none, &none.join("larp-logs-1.zip")).is_empty());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn report_zips_are_pruned_only_after_a_crash_made_one_in_logs() {
        let src = include_str!("run.rs");
        let run = src.split("\nfn run(").nth(1).unwrap().split("\nfn follow(").next().unwrap();
        let zipped = run.find("zip_path(&out)").expect("the zip read");
        let pruned = run.find("prune_report_zips(&layout.logs(), made)").expect("pruned in logs");
        assert!(zipped < pruned);
        assert_eq!(run.matches("prune_report_zips(").count(), 1);
    }

    #[test]
    fn the_output_buffer_keeps_the_newest_lines() {
        let g = Game::default();
        for i in 0..KEPT_LINES + 10 {
            g.push(i.to_string());
        }
        let lines = g.lines.lock().unwrap();
        assert_eq!(lines.len(), KEPT_LINES);
        assert_eq!(lines.front().map(String::as_str), Some("10"));
    }

    #[test]
    fn emptying_a_folder_keeps_the_folder() {
        let dir =
            std::env::temp_dir().join(format!("larpcity-launcher-test-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("pipelines").join("blobs")).unwrap();
        std::fs::write(dir.join("a.bin"), b"x").unwrap();
        std::fs::write(dir.join("pipelines").join("blobs").join("b.blob"), b"y").unwrap();
        assert_eq!(empty_dir(&dir), (2, None));
        assert!(dir.is_dir());
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 0);
        std::fs::remove_dir(&dir).unwrap();
    }
}
