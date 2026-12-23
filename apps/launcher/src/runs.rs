//! The last [`KEPT`] runs, kept to compare: each run's frame-time figures and
//! the switches it started with, one run beside another with what changed
//! between them, and the plain-text report the Runs page copies for support.
//!
//! The switches are read as `larp.exe` takes them at its start: a variable
//! of its environment (the launcher's pages and the Tools page's extra lines)
//! goes first; else what the F10 menu keeps, in the title's folder of the
//! data folder (`<data>\<TITLEID>\`): its settings file (`settings.ini`,
//! `larp_hle::settings`) and its own file of start options
//! (`menu_style.ini`, read by `larp run`'s `menu_choices`); else the
//! layer's default.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use crate::cardtimes::CardTimes;
use crate::config::{self, Layout, Settings};
use crate::run::{COMPILE_RUN, FrameReport};

/// Runs kept; the oldest goes first.
pub const KEPT: usize = 8;

/// A run as kept.
#[derive(Debug, Clone, PartialEq)]
pub struct Run {
    /// The launcher's count of runs when it ended (0: not known).
    pub number: u32,
    /// When it ended, in seconds since 1970 (0: not known).
    pub ended: u64,
    /// How long it was played, in seconds (0: not known).
    pub seconds: u64,
    /// The build it was played on, by its commit's first letters
    /// (`crate::update::short`); none for a local build's run and for one
    /// kept before runs carried it.
    pub build: Option<String>,
    pub report: FrameReport,
    /// The switches it started with, by [`SWITCHES`] key; none for a run
    /// kept before the launcher kept them.
    pub switches: Vec<(String, String)>,
}

impl Run {
    pub fn switch(&self, key: &str) -> Option<&str> {
        self.switches
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.as_str())
    }

    /// Its lows are mostly compiles ([`FrameReport::short`] says so too).
    pub fn compile_run(&self) -> bool {
        self.report.compiled.is_some_and(|n| n >= COMPILE_RUN)
    }

    /// A "Where frame time goes" run: its timestamps cost frames, so its fps
    /// says little beside another run's.
    pub fn timing_run(&self) -> bool {
        self.switch("card_times") == Some("on")
    }

    /// The run as `launcher.ini` keeps it: `key=value` pairs apart by `|`.
    pub fn to_line(&self) -> String {
        let r = &self.report;
        let mut parts = vec![
            format!("n={}", self.number),
            format!("ended={}", self.ended),
            format!("secs={}", self.seconds),
            format!("fps={}", r.average_fps),
            format!("p99={}", r.p99_ms),
            format!("low={}", r.low1_fps),
        ];
        if let Some(build) = &self.build {
            parts.push(format!("build={}", clean(build)));
        }
        for (key, value) in [
            ("screen", r.on_screen_fps),
            ("busy", r.card_busy),
            ("limit", r.card_at_limit),
        ] {
            if let Some(v) = value {
                parts.push(format!("{key}={v}"));
            }
        }
        if let Some(n) = r.compiled {
            parts.push(format!("compiled={n}"));
        }
        if let Some((used, budget)) = r.card_memory {
            parts.push(format!("vram={used}/{budget}"));
        }
        for (key, value) in &self.switches {
            parts.push(format!("{key}={}", clean(value)));
        }
        parts.join("|")
    }

    /// A run from its line; one without its three main figures is none,
    /// and what the launcher does not know in it is left out.
    pub fn parse_line(line: &str) -> Option<Run> {
        let figure = |v: &str| {
            v.trim()
                .parse::<f64>()
                .ok()
                .filter(|v| v.is_finite() && *v >= 0.0)
        };
        let mut run = Run {
            number: 0,
            ended: 0,
            seconds: 0,
            build: None,
            report: FrameReport {
                average_fps: 0.0,
                p99_ms: 0.0,
                low1_fps: 0.0,
                on_screen_fps: None,
                compiled: None,
                card_busy: None,
                card_at_limit: None,
                card_memory: None,
            },
            switches: Vec::new(),
        };
        let (mut average, mut p99, mut low) = (None, None, None);
        for part in line.split('|') {
            let Some((key, value)) = part.split_once('=') else {
                continue;
            };
            let (key, value) = (key.trim(), value.trim());
            match key {
                "n" => run.number = value.parse().unwrap_or(0),
                "ended" => run.ended = value.parse().unwrap_or(0),
                "secs" => run.seconds = value.parse().unwrap_or(0),
                "fps" => average = figure(value),
                "p99" => p99 = figure(value),
                "low" => low = figure(value),
                "build" => run.build = Some(clean(value)).filter(|b| !b.is_empty()),
                "screen" => run.report.on_screen_fps = figure(value),
                "busy" => run.report.card_busy = figure(value),
                "limit" => run.report.card_at_limit = figure(value),
                "compiled" => run.report.compiled = value.parse().ok(),
                "vram" => {
                    run.report.card_memory = value
                        .split_once('/')
                        .and_then(|(u, b)| Some((u.parse().ok()?, b.parse().ok()?)))
                        .filter(|&(_, b): &(u64, u64)| b > 0);
                }
                _ if SWITCHES.iter().any(|s| s.key == key) && !value.is_empty() => {
                    if !run.switches.iter().any(|(k, _)| k == key) {
                        run.switches.push((key.to_owned(), clean(value)));
                    }
                }
                _ => {}
            }
        }
        run.report.average_fps = average?;
        run.report.p99_ms = p99?;
        run.report.low1_fps = low?;
        Some(run)
    }
}

/// A value as a run's line can keep it: none of the line's own marks, no
/// control characters, and short.
fn clean(value: &str) -> String {
    value
        .chars()
        .filter(|c| !c.is_control() && !matches!(c, '|' | '=' | ';' | '#'))
        .take(32)
        .collect::<String>()
        .trim()
        .to_owned()
}

/// `run` kept as the newest; past [`KEPT`] the oldest go.
pub fn keep(runs: &mut Vec<Run>, run: Run) {
    runs.push(run);
    let extra = runs.len().saturating_sub(KEPT);
    runs.drain(..extra);
}

/// The latest run, and the older run it is compared with and its place:
/// the one `picked` while that is still an older run (a newer run moves
/// the places), else the one before the latest.
pub fn pair(runs: &[Run], picked: Option<usize>) -> (Option<&Run>, Option<(usize, &Run)>) {
    let Some((latest, older)) = runs.split_last() else {
        return (None, None);
    };
    let at = picked
        .filter(|&i| i < older.len())
        .or_else(|| older.len().checked_sub(1));
    (Some(latest), at.map(|i| (i, &older[i])))
}

/// Where a switch is kept when no variable chooses it.
#[derive(Clone, Copy)]
enum Kept {
    /// Nowhere: the variable, or the layer's default.
    Nowhere,
    /// The F10 menu's settings file, by its key.
    Settings(&'static str),
    /// The F10 menu's own file of start options, by its key.
    Menu(&'static str),
}

/// A switch kept with each run.
pub struct Switch {
    pub key: &'static str,
    /// As the launcher's pages or the F10 menu name it.
    pub label: &'static str,
    /// The variable `larp.exe` reads it from, which goes first.
    var: Option<&'static str>,
    kept: Kept,
    /// The value from what the variable or the file says, as its reader
    /// takes it; none for the default.
    read: fn(&str) -> Option<String>,
    default: &'static str,
}

/// A word of the settings file or a variable, as it is (`default`: none).
fn word(v: &str) -> Option<String> {
    let v = clean(&v.trim().to_ascii_lowercase());
    (!v.is_empty() && v != "default").then_some(v)
}

/// `larp_core::switch`: an off word or nothing is off, anything else on.
fn switch_word(v: &str) -> Option<String> {
    let off = matches!(
        v.trim().to_ascii_lowercase().as_str(),
        "" | "0" | "off" | "false" | "no"
    );
    Some(if off { "off" } else { "on" }.into())
}

/// The layer's on/off start options: only an on word turns one on
/// (`larp_gpu::fsrfg::Switch`; `auto` is off on every card for now).
fn on_word(v: &str) -> Option<String> {
    let on = matches!(
        v.trim().to_ascii_lowercase().as_str(),
        "1" | "on" | "true" | "yes"
    );
    Some(if on { "on" } else { "off" }.into())
}

/// An FSR version pin (`LARP_FSR_VERSION`, `LARP_FSR_FG_VERSION`): the version
/// asked for, an `FSR` or `v` before it passed over as `larp_gpu::ffx::wanted`
/// does; none, `default`, `newest`, `latest` or `auto` is the runtime's newest.
fn version_word(v: &str) -> Option<String> {
    let w = word(v)?;
    let w = w.strip_prefix("fsr").map_or(w.as_str(), str::trim_start);
    let w = w.strip_prefix('v').unwrap_or(w);
    (!w.is_empty() && !matches!(w, "default" | "newest" | "latest" | "auto")).then(|| w.to_owned())
}

/// `LARP_EVEN_PACING`: on only as `1` (`larp_gpu::frame`).
fn one_word(v: &str) -> Option<String> {
    Some(if v.trim() == "1" { "on" } else { "off" }.into())
}

/// `LARP_PIPELINE_WAIT_MS`: milliseconds, 0 or none for off.
fn wait_ms(v: &str) -> Option<String> {
    Some(
        v.trim()
            .parse::<u64>()
            .ok()
            .filter(|&ms| ms > 0)
            .map_or("0".into(), |ms| ms.to_string()),
    )
}

/// `LARP_SWAP_BUFFERS`: 2 to 4, anything else is auto.
fn buffers(v: &str) -> Option<String> {
    let n = v.trim().parse::<u32>().ok().filter(|n| (2..=4).contains(n));
    Some(n.map_or("auto".into(), |n| n.to_string()))
}

/// The switches kept with each run, in the order they are shown.
pub const SWITCHES: &[Switch] = &[
    Switch {
        key: "frame_rate",
        label: "Frame-rate cap",
        var: Some("LARP_FRAME_RATE"),
        kept: Kept::Settings("frame_rate"),
        read: word,
        default: "default",
    },
    Switch {
        key: "resolution",
        label: "Resolution",
        var: Some("LARP_RESOLUTION"),
        kept: Kept::Settings("resolution"),
        read: word,
        default: "default",
    },
    Switch {
        key: "console",
        label: "Console profile",
        var: None,
        kept: Kept::Menu("console"),
        read: word,
        default: "auto",
    },
    Switch {
        key: "upscaler",
        label: "Upscaler",
        var: Some("LARP_UPSCALER"),
        kept: Kept::Settings("upscaler"),
        read: word,
        default: "default",
    },
    Switch {
        key: "upscaler_scale",
        label: "Render size",
        var: Some("LARP_UPSCALER_SCALE"),
        kept: Kept::Settings("upscaler_mode"),
        read: word,
        default: "default",
    },
    Switch {
        key: "frame_generation",
        label: "Frame generation",
        var: Some("LARP_FRAME_GENERATION"),
        kept: Kept::Settings("frame_generation"),
        read: word,
        default: "default",
    },
    Switch {
        key: "frame_generator",
        label: "Frame generator",
        var: Some("LARP_FRAME_GENERATOR"),
        kept: Kept::Settings("frame_generator"),
        read: word,
        default: "default",
    },
    // What of the multiplier asked for the generator that answers makes
    // on the run's card ([`with_fg_runs`]): no variable and no file.
    Switch {
        key: crate::fgtruth::RUNS_KEY,
        label: "Frame generation that runs",
        var: None,
        kept: Kept::Nowhere,
        read: word,
        default: crate::fgtruth::NOT_KNOWN,
    },
    Switch {
        key: "ray_tracing",
        label: "Ray tracing",
        var: None,
        kept: Kept::Settings("ray_tracing"),
        read: word,
        default: "default",
    },
    Switch {
        key: "motion_blur",
        label: "Motion blur",
        var: None,
        kept: Kept::Settings("motion_blur"),
        read: word,
        default: "default",
    },
    Switch {
        key: "even_pacing",
        label: "Even frame pacing",
        var: Some("LARP_EVEN_PACING"),
        kept: Kept::Nowhere,
        read: one_word,
        default: "off",
    },
    Switch {
        key: "hold_frame_rate",
        label: "Hold my frame rate",
        var: None,
        kept: Kept::Settings("hold_frame_rate"),
        read: crate::holdswitch::run_word,
        default: "off",
    },
    Switch {
        key: "submit_ahead",
        label: "Submit ahead",
        var: Some("LARP_SUBMIT_AHEAD"),
        kept: Kept::Menu("submit_ahead"),
        read: on_word,
        default: "off",
    },
    Switch {
        key: "fsr_version",
        label: "FSR upscaler version",
        var: Some("LARP_FSR_VERSION"),
        kept: Kept::Menu("fsr_version"),
        read: version_word,
        default: "newest",
    },
    Switch {
        key: "fsr_fg_version",
        label: "FSR frame generation version",
        var: Some("LARP_FSR_FG_VERSION"),
        kept: Kept::Menu("fsr_fg_version"),
        read: version_word,
        default: "newest",
    },
    Switch {
        key: "fsr_fg_swap_chain",
        label: "AMD frame generation swap chain",
        var: Some("LARP_FSR_FG_PROXY"),
        kept: Kept::Menu("fsr_fg_swap_chain"),
        read: on_word,
        default: "off",
    },
    Switch {
        key: "fg_async",
        label: "Frame generation on async compute",
        var: Some("LARP_FG_ASYNC"),
        kept: Kept::Menu("fg_async"),
        read: on_word,
        default: "off",
    },
    Switch {
        key: "pipeline_wait",
        label: "Pipeline wait",
        var: Some("LARP_PIPELINE_WAIT_MS"),
        kept: Kept::Menu("pipeline_wait"),
        read: wait_ms,
        default: "0",
    },
    Switch {
        key: "swap_buffers",
        label: "Swap chain buffers",
        var: Some("LARP_SWAP_BUFFERS"),
        kept: Kept::Menu("swap_buffers"),
        read: buffers,
        default: "auto",
    },
    Switch {
        key: "card_times",
        label: "Where frame time goes (timing run)",
        var: Some("LARP_CARD_TIMES"),
        kept: Kept::Nowhere,
        read: switch_word,
        default: "off",
    },
];

pub fn switch_label(key: &str) -> &str {
    SWITCHES
        .iter()
        .find(|s| s.key == key)
        .map_or(key, |s| s.label)
}

/// A switch's value in words.
pub fn words(key: &str, value: &str) -> String {
    let plain = match value {
        "default" => return "game default".into(),
        "on" | "off" | "auto" => return value.into(),
        _ => value,
    };
    match key {
        "frame_rate" if plain == "uncap" => "uncapped".into(),
        "frame_rate" => format!("{plain} fps"),
        "resolution" => config::label(config::RESOLUTIONS, plain),
        "console" => config::label(config::CONSOLES, plain)
            .split(" (")
            .next()
            .unwrap_or(plain)
            .to_owned(),
        "upscaler" | "frame_generator" if plain == "dittosr" || plain == "ditto" => {
            "DittoSR".into()
        }
        "upscaler" => config::label(config::UPSCALERS, plain),
        "frame_generator" => config::label(config::FRAME_GENERATORS, plain),
        "upscaler_scale" => config::label(config::UPSCALER_SCALES, plain),
        k if k == crate::fgtruth::RUNS_KEY => crate::fgtruth::run_words(plain),
        "pipeline_wait" if plain == "0" => "off".into(),
        "pipeline_wait" => format!("{plain} ms"),
        _ => plain.to_owned(),
    }
}

/// The switches as a start with `settings` takes them: `var` gives a
/// variable of `larp.exe`'s environment, `f10` the F10 menu's settings
/// file and `menu` its own file.
pub fn switches_from(
    settings: &Settings,
    var: impl Fn(&str) -> Option<String>,
    f10: &BTreeMap<String, String>,
    menu: &BTreeMap<String, String>,
) -> Vec<(String, String)> {
    SWITCHES
        .iter()
        .map(|s| {
            // The launcher's console is given on the command line, which goes
            // before the menu's choice.
            let first = match s.key {
                "console" => Some(settings.console.clone()),
                _ => s.var.and_then(&var),
            }
            .filter(|v| !v.trim().is_empty());
            let value = match (first, s.kept) {
                (Some(v), _) => (s.read)(&v),
                (None, Kept::Settings(k)) => f10.get(k).and_then(|v| (s.read)(v)),
                (None, Kept::Menu(k)) => menu.get(k).and_then(|v| (s.read)(v)),
                (None, Kept::Nowhere) => None,
            };
            (
                s.key.to_owned(),
                value.unwrap_or_else(|| s.default.to_owned()),
            )
        })
        .collect()
}

/// `switches` with what frame generation runs on a card of `vendor`
/// (`crate::fgtruth::runs` of the two switches asked) in place of the
/// not-known every reading starts with.
pub fn with_fg_runs(switches: &mut [(String, String)], vendor: Option<u32>) {
    let get = |key: &str| switches.iter().find(|(k, _)| k == key).map_or(String::new(), |(_, v)| v.clone());
    let runs = crate::fgtruth::runs(&get("frame_generation"), &get("frame_generator"), vendor);
    if let Some(entry) = switches.iter_mut().find(|(k, _)| k == crate::fgtruth::RUNS_KEY) {
        entry.1 = crate::fgtruth::run_word(runs);
    }
}

/// The switches the next start with `settings` takes, read now.
/// `outside` gives a variable of the launcher's own environment, which
/// `larp.exe` inherits under the launcher's.
pub fn switches_at_start(
    settings: &Settings,
    layout: &Layout,
    outside: impl Fn(&str) -> Option<String>,
) -> Vec<(String, String)> {
    let env = settings.environment(layout);
    let folder = title_folder_at_start(settings, layout);
    // As the start leaves them, with the launcher's picks written in.
    let file = |name: &str, kept: crate::f10rows::Kept| {
        let text = folder.as_ref().map(|f| read_text(&f.join(name))).unwrap_or_default();
        ini_values(&crate::f10rows::merged(&text, settings, kept).unwrap_or(text))
    };
    let f10 = file("settings.ini", crate::f10rows::Kept::Settings);
    let menu = file("menu_style.ini", crate::f10rows::Kept::Menu);
    // A variable the launcher sets, even blank, is what larp.exe gets: blank
    // is unset to its readers.
    // Then a variable from outside; then a graphics row picked in the
    // launcher, which the start writes into the F10 menu's file
    // (`crate::f10rows`), over what that file holds now.
    let var = |name: &str| match env.iter().rev().find(|(k, _)| k.eq_ignore_ascii_case(name)) {
        Some((_, v)) => Some(v.clone()),
        None => outside(name).filter(|v| !v.trim().is_empty()).or_else(|| crate::f10rows::pick_for_var(settings, name)),
    };
    switches_from(settings, var, &f10, &menu)
}

/// What the F10 menu's settings file keeps for `key` for the next start
/// with `settings` (none: not set, or no file yet).
pub(crate) fn f10_value(settings: &Settings, layout: &Layout, key: &str) -> Option<String> {
    let folder = title_folder_at_start(settings, layout)?;
    ini_values(&read_text(&folder.join("settings.ini"))).remove(key)
}

/// The title's folder in the data folder the next start with `settings`
/// uses (where the F10 menu keeps its files), if there is one yet.
pub(crate) fn title_folder_at_start(settings: &Settings, layout: &Layout) -> Option<PathBuf> {
    let data = crate::saves::data_dir(&settings.environment(layout), layout);
    title_folder(&data, manifest(settings).as_deref())
}

/// The game's `MicrosoftGame.config`, beside its executable.
pub(crate) fn manifest(settings: &Settings) -> Option<String> {
    let bytes = std::fs::read(settings.game_exe()?.with_file_name("MicrosoftGame.config")).ok()?;
    Some(String::from_utf8_lossy(&bytes).into_owned())
}

/// The title's id in its `MicrosoftGame.config`.
pub(crate) fn title_id(manifest: &str) -> Option<u32> {
    let start = manifest.find("<TitleId>")? + "<TitleId>".len();
    let end = start + manifest[start..].find('<')?;
    u32::from_str_radix(manifest[start..end].trim(), 16)
        .ok()
        .filter(|&id| id != 0)
}

/// The title's folder in `data`: by the id in the game's manifest, else the
/// one whose menu files were written last.
pub(crate) fn title_folder(data: &Path, manifest: Option<&str>) -> Option<PathBuf> {
    if let Some(id) = manifest.and_then(title_id) {
        let dir = data.join(format!("{id:08X}"));
        if dir.is_dir() {
            return Some(dir);
        }
    }
    std::fs::read_dir(data)
        .ok()?
        .flatten()
        .filter(|e| crate::saves::is_title_dir(&e.file_name().to_string_lossy()))
        .filter_map(|e| {
            let dir = e.path();
            let written = ["settings.ini", "menu_style.ini"]
                .iter()
                .filter_map(|f| dir.join(f).metadata().ok()?.modified().ok())
                .max()?;
            Some((written, dir))
        })
        .max_by_key(|(written, _)| *written)
        .map(|(_, dir)| dir)
}

/// A menu file's text, as the layer reads it: UTF-16 by its byte order
/// mark, else UTF-8 with any byte that is not replaced; nothing when it
/// cannot be read.
pub(crate) fn read_text(path: &Path) -> String {
    std::fs::read(path).map(|bytes| decode_text(&bytes)).unwrap_or_default()
}

/// A menu file's bytes as text, as [`read_text`] reads them.
pub(crate) fn decode_text(bytes: &[u8]) -> String {
    let utf16 = |be: bool| {
        let units: Vec<u16> = bytes[2..]
            .chunks_exact(2)
            .map(|p| {
                if be {
                    u16::from_be_bytes([p[0], p[1]])
                } else {
                    u16::from_le_bytes([p[0], p[1]])
                }
            })
            .collect();
        String::from_utf16_lossy(&units)
    };
    let text = match bytes.get(..2) {
        Some([0xFF, 0xFE]) => utf16(false),
        Some([0xFE, 0xFF]) => utf16(true),
        _ => String::from_utf8_lossy(bytes).into_owned(),
    };
    text.trim_start_matches('\u{FEFF}').to_owned()
}

/// An ini's `key = value` lines, without sections, comments or a value's
/// inline comment; the last line of a key counts.
pub(crate) fn ini_values(text: &str) -> BTreeMap<String, String> {
    text.lines()
        .filter_map(|l| {
            let l = l.trim();
            if l.starts_with([';', '#', '[']) {
                return None;
            }
            let (k, v) = l.split_once('=')?;
            let v = v.split([';', '#']).next().unwrap_or("").trim();
            (!k.trim().is_empty() && !v.is_empty()).then(|| (k.trim().to_owned(), v.to_owned()))
        })
        .collect()
}

/// How a figure's change reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    Better,
    Worse,
    /// Within [`SAME_WITHIN`]: a run-to-run wobble.
    Same,
    /// A figure that is neither better nor worse higher, or with nothing
    /// to compare.
    Neutral,
}

/// Changes smaller than this share are called the same: two runs of one
/// stretch of road differ by about that much with nothing changed.
pub const SAME_WITHIN: f64 = 0.01;

#[derive(Clone, Copy, PartialEq)]
enum Unit {
    Fps,
    Ms,
    Percent,
    Count,
    Time,
}

#[derive(Clone, Copy, PartialEq)]
enum Better {
    Higher,
    Lower,
    Neither,
}

/// One figure of two runs side by side.
#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    pub label: &'static str,
    pub new: String,
    pub old: String,
    /// The change from the old to the new (empty: none to show).
    pub delta: String,
    pub verdict: Verdict,
}

/// A switch that differs between two runs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Change {
    pub label: &'static str,
    pub from: String,
    pub to: String,
}

impl Change {
    pub fn line(&self) -> String {
        format!("{}: {} -> {}", self.label, self.from, self.to)
    }
}

/// Two runs compared.
#[derive(Debug, Clone, PartialEq)]
pub struct Comparison {
    pub rows: Vec<Row>,
    pub changed: Vec<Change>,
    /// The older run kept no switches (from before they were kept).
    pub switches_unknown: bool,
    /// Why the two say little about each other, in one line.
    pub not_comparable: Option<String>,
}

fn value_text(unit: Unit, v: f64) -> String {
    match unit {
        Unit::Fps => format!("{v:.1} fps"),
        Unit::Ms => format!("{v:.2} ms"),
        Unit::Percent => format!("{v:.0}%"),
        Unit::Count => crate::fmt::count(v as u64),
        Unit::Time => crate::fmt::play_time(v as u64),
    }
}

fn row(label: &'static str, unit: Unit, better: Better, new: Option<f64>, old: Option<f64>) -> Row {
    let text = |v: Option<f64>| v.map_or_else(|| "-".to_owned(), |v| value_text(unit, v));
    let (delta, verdict) = match (new, old) {
        (Some(n), Some(o)) if unit != Unit::Time => {
            let d = n - o;
            let share = if o > 0.0 { d / o } else { 0.0 };
            let delta = match unit {
                Unit::Fps => format!("{d:+.1} fps ({:+.1}%)", share * 100.0),
                Unit::Ms => format!("{d:+.2} ms ({:+.1}%)", share * 100.0),
                Unit::Percent => format!("{d:+.0} points"),
                _ => {
                    let n = d.round() as i64;
                    let sign = if n < 0 { '-' } else { '+' };
                    format!("{sign}{}", crate::fmt::count(n.unsigned_abs()))
                }
            };
            let verdict = match better {
                Better::Neither => Verdict::Neutral,
                _ if o <= 0.0 || share.abs() < SAME_WITHIN => Verdict::Same,
                Better::Higher if d > 0.0 => Verdict::Better,
                Better::Lower if d < 0.0 => Verdict::Better,
                _ => Verdict::Worse,
            };
            (delta, verdict)
        }
        _ => (String::new(), Verdict::Neutral),
    };
    Row {
        label,
        new: text(new),
        old: text(old),
        delta,
        verdict,
    }
}

/// The figures of `new` beside `old`, the switches that changed, and
/// whether the two can be compared at all.
pub fn compare(new: &Run, old: &Run) -> Comparison {
    let (n, o) = (&new.report, &old.report);
    let mut rows = vec![row(
        "Average",
        Unit::Fps,
        Better::Higher,
        Some(n.average_fps),
        Some(o.average_fps),
    )];
    if n.on_screen_fps.is_some() || o.on_screen_fps.is_some() {
        rows.push(row(
            "On screen (frame generation)",
            Unit::Fps,
            Better::Higher,
            n.on_screen_fps,
            o.on_screen_fps,
        ));
    }
    rows.push(row(
        "99th percentile",
        Unit::Ms,
        Better::Lower,
        Some(n.p99_ms),
        Some(o.p99_ms),
    ));
    rows.push(row(
        "1% low",
        Unit::Fps,
        Better::Higher,
        Some(n.low1_fps),
        Some(o.low1_fps),
    ));
    if n.card_busy.is_some() || o.card_busy.is_some() {
        rows.push(row(
            "Card busy",
            Unit::Percent,
            Better::Neither,
            n.card_busy,
            o.card_busy,
        ));
    }
    if n.card_at_limit.is_some() || o.card_at_limit.is_some() {
        rows.push(row(
            "Card at its limit",
            Unit::Percent,
            Better::Neither,
            n.card_at_limit,
            o.card_at_limit,
        ));
    }
    if n.compiled.is_some() || o.compiled.is_some() {
        let count = |c: Option<u64>| c.map(|c| c as f64);
        rows.push(row(
            "Shaders compiled",
            Unit::Count,
            Better::Neither,
            count(n.compiled),
            count(o.compiled),
        ));
    }
    let played = |r: &Run| (r.seconds > 0).then_some(r.seconds as f64);
    rows.push(row(
        "Played",
        Unit::Time,
        Better::Neither,
        played(new),
        played(old),
    ));

    let changed = SWITCHES
        .iter()
        .filter_map(|s| {
            let (to, from) = (new.switch(s.key)?, old.switch(s.key)?);
            (to != from).then(|| Change {
                label: s.label,
                from: words(s.key, from),
                to: words(s.key, to),
            })
        })
        .collect();

    let mut why = Vec::new();
    for (run, which) in [(new, "the newer run"), (old, "the older run")] {
        if run.compile_run() {
            why.push(format!(
                "{which} compiled {} shaders (its lows are compiles)",
                crate::fmt::count(run.report.compiled.unwrap_or(0))
            ));
        }
        if run.timing_run() {
            why.push(format!("{which} was a timing run (the timing costs fps)"));
        }
    }
    if let (Some(a), Some(b)) = (new.switch("frame_rate"), old.switch("frame_rate"))
        && a != b
    {
        why.push(format!(
            "the frame-rate caps differ ({} and {})",
            words("frame_rate", a),
            words("frame_rate", b)
        ));
    }
    Comparison {
        rows,
        changed,
        switches_unknown: !new.switches.is_empty() && old.switches.is_empty(),
        not_comparable: (!why.is_empty())
            .then(|| format!("Not a fair comparison: {}.", why.join("; "))),
    }
}

/// When a run ended, as the report gives it: `2026-12-10 21:14 UTC`.
pub fn when(ended: u64) -> String {
    if ended == 0 {
        return "time not known".into();
    }
    let s = config::stamp(ended);
    format!(
        "{}-{}-{} {}:{} UTC",
        &s[0..4],
        &s[4..6],
        &s[6..8],
        &s[9..11],
        &s[11..13]
    )
}

/// A run's figures in one line, for the report.
fn figures(run: &Run) -> String {
    let r = &run.report;
    let mut text = format!(
        "{:.1} fps average, 99th percentile {:.2} ms, 1% low {:.1} fps",
        r.average_fps, r.p99_ms, r.low1_fps
    );
    if let Some(v) = r.on_screen_fps {
        let _ = write!(text, ", about {v:.0} fps on screen");
    }
    if let Some(v) = r.card_busy {
        let _ = write!(text, ", card busy {v:.0}%");
    }
    if let Some(v) = r.card_at_limit {
        let _ = write!(text, " (at its limit in {v:.0}% of seconds)");
    }
    if let Some(n) = r.compiled {
        let _ = write!(text, ", {n} shaders compiled");
    }
    text
}

fn run_title(run: &Run) -> String {
    let mut text = match run.number {
        0 => "Run".to_owned(),
        n => format!("Run {n}"),
    };
    let _ = write!(text, ", ended {}", when(run.ended));
    if run.seconds > 0 {
        let _ = write!(text, ", {} played", crate::fmt::play_time(run.seconds));
    }
    if run.compile_run() {
        text.push_str(" [compile run]");
    }
    if run.timing_run() {
        text.push_str(" [timing run]");
    }
    text
}

/// How many of the heaviest kinds of work the page and the report show.
pub const HEAVIEST_SHOWN: usize = 10;

/// The report "Copy report" gives: `new` and the run it is compared with
/// (their figures, what changed, whether they compare), the newer run's
/// switches, and the heaviest kinds of the card's time when a timing run
/// logged them.
pub fn report(
    version: &str,
    card: Option<&str>,
    new: Option<&Run>,
    old: Option<&Run>,
    times: Option<(&CardTimes, &str)>,
) -> String {
    let mut out = format!("ViceLarp launcher {version}: run report\n");
    if let Some(card) = card {
        let _ = writeln!(out, "Card: {card}");
    }
    let Some(new) = new else {
        out.push_str("No run kept yet.\n");
        return with_times(out, times);
    };
    let _ = writeln!(out, "{}\n  {}", run_title(new), figures(new));
    if let Some(old) = old {
        let _ = writeln!(out, "Compared with {}\n  {}", run_title(old), figures(old));
        let c = compare(new, old);
        let deltas: Vec<String> = c
            .rows
            .iter()
            .filter(|r| !r.delta.is_empty())
            .map(|r| format!("{} {}", r.label.to_lowercase(), r.delta))
            .collect();
        let _ = writeln!(out, "Change: {}", deltas.join(", "));
        if c.switches_unknown {
            out.push_str("Switches that differ: not known (the older run's were not kept)\n");
        } else if c.changed.is_empty() {
            out.push_str("Switches that differ: none\n");
        } else {
            let lines: Vec<String> = c.changed.iter().map(Change::line).collect();
            let _ = writeln!(out, "Switches that differ: {}", lines.join("; "));
        }
        if let Some(why) = &c.not_comparable {
            let _ = writeln!(out, "{why}");
        }
    }
    if !new.switches.is_empty() {
        let all: Vec<String> = new
            .switches
            .iter()
            .map(|(k, v)| format!("{} {}", switch_label(k), words(k, v)))
            .collect();
        let _ = writeln!(out, "Switches of the newer run: {}", all.join("; "));
    }
    with_times(out, times)
}

/// Every run kept, newest first, each with its figures and the switches
/// it started with: what Send problems puts in its zip (`runs.txt`), so
/// that a zip from a run that went wrong in no way still says how it
/// played. `None` with no run kept.
pub fn all_kept(version: &str, card: Option<&str>, runs: &[Run]) -> Option<String> {
    if runs.is_empty() {
        return None;
    }
    let mut out = format!("ViceLarp launcher {version}: the {} runs kept, newest first\n", runs.len());
    if let Some(card) = card {
        let _ = writeln!(out, "Card: {card}");
    }
    for run in runs.iter().rev() {
        let _ = writeln!(out, "\n{}\n  {}", run_title(run), figures(run));
        if !run.switches.is_empty() {
            let all: Vec<String> = run
                .switches
                .iter()
                .map(|(k, v)| format!("{} {}", switch_label(k), words(k, v)))
                .collect();
            let _ = writeln!(out, "  Switches: {}", all.join("; "));
        }
    }
    Some(out)
}

fn with_times(mut out: String, times: Option<(&CardTimes, &str)>) -> String {
    let Some((t, source)) = times else {
        return out;
    };
    let _ = write!(out, "Where frame time goes ({source}");
    if let Some(frames) = t.frames {
        let _ = write!(out, ", per frame over {frames:.0} frames");
    }
    out.push(')');
    let queues: Vec<String> = [("graphics queue", t.graphics), ("compute queue", t.compute)]
        .iter()
        .filter_map(|(name, q)| q.map(|(ms, kinds)| format!("{name} {ms:.2} ms in {kinds} kinds")))
        .collect();
    if !queues.is_empty() {
        let _ = write!(out, ": {}", queues.join(", "));
    }
    out.push('\n');
    for e in t.heaviest.iter().take(HEAVIEST_SHOWN) {
        let _ = writeln!(out, "  {:>7.3} ms  {}", e.ms, e.name);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_runs_line_keeps_the_build_it_was_played_on() {
        let old = "n=3|ended=9|secs=600|fps=90|p99=14|low=70|frame_rate=144";
        let mut run = Run::parse_line(old).unwrap();
        assert_eq!(run.build, None, "kept before runs carried one");
        assert_eq!(run.to_line(), old);
        run.build = Some("b6afdefd".into());
        assert!(run.to_line().contains("|build=b6afdefd|"), "{}", run.to_line());
        assert_eq!(Run::parse_line(&run.to_line()), Some(run));
        assert_eq!(Run::parse_line("fps=90|p99=14|low=70|build=").unwrap().build, None);
    }

    #[test]
    fn a_run_keeps_what_its_frame_generation_made_on_the_card() {
        let f10: BTreeMap<String, String> =
            [("frame_generation", "6x")].iter().map(|(k, v)| ((*k).to_owned(), (*v).to_owned())).collect();
        let mut s = switches_from(&Settings::default(), |_| None, &f10, &BTreeMap::new());
        let get = |s: &[(String, String)], k: &str| s.iter().find(|(key, _)| key == k).map(|(_, v)| v.clone());
        assert_eq!(get(&s, crate::fgtruth::RUNS_KEY).as_deref(), Some(crate::fgtruth::NOT_KNOWN));
        // Asked 6x in F10 with both generator rows automatic, on an AMD card.
        with_fg_runs(&mut s, Some(crate::gpu::AMD));
        assert_eq!(get(&s, "frame_generation").as_deref(), Some("6x"));
        assert_eq!(get(&s, crate::fgtruth::RUNS_KEY).as_deref(), Some("2x fsr"));
        assert_eq!(words(crate::fgtruth::RUNS_KEY, "2x fsr"), "2x (FSR)");
        // The value survives a run's line.
        let run = Run {
            number: 1,
            ended: 0,
            seconds: 0,
            build: None,
            report: crate::run::parse_short("60.0 fps average · 99th percentile 20.00 ms · 1% low 50.0 fps").unwrap(),
            switches: s,
        };
        let back = Run::parse_line(&run.to_line()).unwrap();
        assert_eq!(back.switch(crate::fgtruth::RUNS_KEY), Some("2x fsr"));
    }

    fn report_with(average: f64, p99: f64, low: f64) -> FrameReport {
        FrameReport {
            average_fps: average,
            p99_ms: p99,
            low1_fps: low,
            on_screen_fps: None,
            compiled: None,
            card_busy: None,
            card_at_limit: None,
            card_memory: None,
        }
    }

    fn run(number: u32, average: f64, switches: &[(&str, &str)]) -> Run {
        Run {
            number,
            ended: 1_796_774_000 + u64::from(number) * 3600,
            seconds: 1500,
            build: None,
            report: report_with(average, 11.4, 84.1),
            switches: switches
                .iter()
                .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
                .collect(),
        }
    }

    #[test]
    fn every_kept_run_goes_in_newest_first_with_its_switches() {
        assert_eq!(all_kept("1.0", None, &[]), None);
        let runs = [run(7, 58.0, &[]), run(8, 71.5, &[("LARP_FRAME_RATE", "80")])];
        let text = all_kept("1.0", Some("Radeon RX 9070 XT"), &runs).unwrap();
        assert!(text.starts_with("ViceLarp launcher 1.0: the 2 runs kept, newest first\nCard: Radeon RX 9070 XT\n"), "{text}");
        let (newer, older) = (text.find("Run 8,").unwrap(), text.find("Run 7,").unwrap());
        assert!(newer < older, "{text}");
        assert!(text.contains("71.5 fps average") && text.contains("58.0 fps average"), "{text}");
        assert_eq!(text.matches("  Switches: ").count(), 1, "{text}");
    }

    #[test]
    fn a_run_survives_its_line() {
        let r = Run {
            number: 41,
            ended: 1_796_774_399,
            seconds: 2520,
            build: None,
            report: FrameReport {
                average_fps: 125.7,
                p99_ms: 11.4,
                low1_fps: 84.1,
                on_screen_fps: Some(251.0),
                compiled: Some(3412),
                card_busy: Some(97.0),
                card_at_limit: Some(88.0),
                card_memory: Some((15_120, 15_600)),
            },
            switches: vec![
                ("frame_rate".into(), "120".into()),
                ("upscaler_scale".into(), "ultra performance".into()),
                ("submit_ahead".into(), "on".into()),
            ],
        };
        assert_eq!(Run::parse_line(&r.to_line()), Some(r.clone()));
        // Only the three main figures are needed; unknown keys, junk and
        // a switch the launcher does not know are left out.
        let short =
            Run::parse_line("fps=60|p99=20.5|low=41|future=1|nonsense|n=x|vsync=on|busy=NaN")
                .unwrap();
        assert_eq!((short.number, short.report.card_busy), (0, None));
        let vram = |v: &str| Run::parse_line(&format!("fps=60|p99=20.5|low=41|vram={v}")).unwrap().report.card_memory;
        assert_eq!(vram("15120/15600"), Some((15_120, 15_600)));
        assert_eq!((vram("15120/0"), vram("x/16000"), vram("15120")), (None, None, None));
        assert!(short.switches.is_empty());
        for bad in [
            "",
            "fps=60|p99=20",
            "fps=abc|p99=1|low=1",
            "fps=-5|p99=1|low=1",
            "fps=inf|p99=1|low=1",
        ] {
            assert_eq!(Run::parse_line(bad), None, "{bad}");
        }
        // A value cannot break the line it is kept in.
        let odd = Run {
            switches: vec![("resolution".into(), "a|b=c;d\n".into())],
            ..r
        };
        let back = Run::parse_line(&odd.to_line()).unwrap();
        assert_eq!(back.switch("resolution"), Some("abcd"));
    }

    #[test]
    fn eight_runs_are_kept_the_newest_last() {
        let mut runs = Vec::new();
        for n in 1..=11 {
            keep(&mut runs, run(n, 60.0 + f64::from(n), &[]));
        }
        assert_eq!(runs.len(), KEPT);
        assert_eq!(runs.first().map(|r| r.number), Some(4));
        assert_eq!(runs.last().map(|r| r.number), Some(11));
    }

    #[test]
    fn the_latest_is_compared_with_the_one_before_unless_another_is_picked() {
        let numbers = |(new, old): (Option<&Run>, Option<(usize, &Run)>)| {
            (new.map(|r| r.number), old.map(|(i, r)| (i, r.number)))
        };
        assert_eq!(numbers(pair(&[], None)), (None, None));
        let one = [run(1, 60.0, &[])];
        assert_eq!(numbers(pair(&one, Some(0))), (Some(1), None));
        let three = [run(1, 60.0, &[]), run(2, 61.0, &[]), run(3, 62.0, &[])];
        assert_eq!(numbers(pair(&three, None)), (Some(3), Some((1, 2))));
        assert_eq!(numbers(pair(&three, Some(0))), (Some(3), Some((0, 1))));
        // The latest itself, or a place past the runs (they were trimmed):
        // back to the one before.
        assert_eq!(numbers(pair(&three, Some(2))), (Some(3), Some((1, 2))));
        assert_eq!(numbers(pair(&three, Some(7))), (Some(3), Some((1, 2))));
    }

    #[test]
    fn figures_compare_with_good_and_bad_sides() {
        let old = Run {
            report: FrameReport {
                on_screen_fps: Some(240.0),
                card_busy: Some(90.0),
                ..report_with(120.0, 12.0, 80.0)
            },
            ..run(1, 0.0, &[])
        };
        let new = Run {
            report: FrameReport {
                on_screen_fps: Some(238.0),
                card_busy: Some(97.0),
                ..report_with(126.0, 13.0, 80.4)
            },
            ..run(2, 0.0, &[])
        };
        let c = compare(&new, &old);
        let by = |label: &str| c.rows.iter().find(|r| r.label == label).unwrap().clone();
        let avg = by("Average");
        assert_eq!(
            (avg.new.as_str(), avg.old.as_str()),
            ("126.0 fps", "120.0 fps")
        );
        assert_eq!(avg.delta, "+6.0 fps (+5.0%)");
        assert_eq!(avg.verdict, Verdict::Better);
        // A longer 99th percentile is worse.
        let p99 = by("99th percentile");
        assert_eq!(
            (p99.delta.as_str(), p99.verdict),
            ("+1.00 ms (+8.3%)", Verdict::Worse)
        );
        // Within a percent: the same.
        assert_eq!(by("1% low").verdict, Verdict::Same);
        assert_eq!(by("On screen (frame generation)").verdict, Verdict::Same);
        // How busy the card was is neither good nor bad.
        let busy = by("Card busy");
        assert_eq!(
            (busy.delta.as_str(), busy.verdict),
            ("+7 points", Verdict::Neutral)
        );
        assert!(
            c.rows
                .iter()
                .all(|r| r.label != "Card at its limit" && r.label != "Shaders compiled")
        );

        let compiles = |n| Run {
            report: FrameReport {
                compiled: Some(n),
                ..report_with(120.0, 12.0, 80.0)
            },
            ..run(1, 0.0, &[])
        };
        let c = compare(&compiles(40), &compiles(48_211));
        let shaders = c
            .rows
            .iter()
            .find(|r| r.label == "Shaders compiled")
            .unwrap();
        assert_eq!(
            (shaders.new.as_str(), shaders.old.as_str()),
            ("40", "48,211")
        );
        assert_eq!(
            (shaders.delta.as_str(), shaders.verdict),
            ("-48,171", Verdict::Neutral)
        );
        assert_eq!(by("Played").delta, "");
        // The other way round, the shorter 99th percentile is better.
        assert_eq!(compare(&old, &new).rows[2].verdict, Verdict::Better);
    }

    #[test]
    fn the_switches_that_differ_are_named() {
        let old = run(
            1,
            100.0,
            &[
                ("submit_ahead", "off"),
                ("swap_buffers", "auto"),
                ("pipeline_wait", "0"),
                ("upscaler", "fsr"),
            ],
        );
        let new = run(
            2,
            104.0,
            &[
                ("submit_ahead", "on"),
                ("swap_buffers", "3"),
                ("pipeline_wait", "8"),
                ("upscaler", "fsr"),
            ],
        );
        let c = compare(&new, &old);
        let lines: Vec<String> = c.changed.iter().map(Change::line).collect();
        assert_eq!(
            lines,
            [
                "Submit ahead: off -> on",
                "Pipeline wait: off -> 8 ms",
                "Swap chain buffers: auto -> 3"
            ]
        );
        assert!(!c.switches_unknown);
        assert_eq!(c.not_comparable, None);
        // An older run with no switches kept: none named, and it says so.
        let migrated = Run {
            switches: Vec::new(),
            ..old
        };
        let c = compare(&new, &migrated);
        assert!(c.changed.is_empty() && c.switches_unknown);
    }

    #[test]
    fn runs_that_do_not_compare_say_why() {
        let plain = run(1, 100.0, &[("frame_rate", "120"), ("card_times", "off")]);
        let timing = run(2, 90.0, &[("frame_rate", "120"), ("card_times", "on")]);
        let why = compare(&timing, &plain).not_comparable.unwrap();
        assert_eq!(
            why,
            "Not a fair comparison: the newer run was a timing run (the timing costs fps)."
        );
        let mut compiling = run(3, 70.0, &[("frame_rate", "60"), ("card_times", "off")]);
        compiling.report.compiled = Some(COMPILE_RUN);
        let why = compare(&plain, &compiling).not_comparable.unwrap();
        assert_eq!(
            why,
            "Not a fair comparison: the older run compiled 500 shaders (its lows are compiles); the frame-rate caps differ (120 fps and 60 fps)."
        );
        assert!(compiling.compile_run() && !plain.compile_run());
        // A few shaders compiled (new places in a cached run) are not a compile run.
        compiling.report.compiled = Some(COMPILE_RUN - 1);
        compiling.switches[0].1 = "120".into();
        assert_eq!(compare(&plain, &compiling).not_comparable, None);
    }

    #[test]
    fn switches_follow_the_variable_then_the_menus_files_then_the_default() {
        let settings = Settings {
            console: String::new(),
            ..Settings::default()
        };
        let f10: BTreeMap<String, String> = [
            ("frame_rate", "120"),
            ("upscaler", "fsr"),
            ("upscaler_mode", "ultra performance"),
            ("frame_generation", "default"),
            ("ray_tracing", "off"),
        ]
        .iter()
        .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
        .collect();
        let menu: BTreeMap<String, String> = [
            ("submit_ahead", "1"),
            ("fg_async", "1"),
            ("pipeline_wait", "8"),
            ("swap_buffers", "7"),
            ("console", "series-x"),
            ("fsr_version", "3.1"),
            ("fsr_fg_version", "3.1"),
        ]
        .iter()
        .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
        .collect();
        // The environment goes first: LARP_FG_ASYNC=0 turns the menu's on
        // off, and a blank variable is unset.
        let env = |name: &str| match name {
            "LARP_FG_ASYNC" => Some("0".to_owned()),
            "LARP_FRAME_RATE" => Some("  ".to_owned()),
            "LARP_CARD_TIMES" => Some("1".to_owned()),
            "LARP_UPSCALER" => Some("DLSS".to_owned()),
            // The launcher's "Newest" over the menu's 3.1: the default.
            "LARP_FSR_FG_VERSION" => Some("Newest".to_owned()),
            _ => None,
        };
        let s = switches_from(&settings, env, &f10, &menu);
        let get = |k: &str| s.iter().find(|(key, _)| key == k).map(|(_, v)| v.as_str());
        assert_eq!(s.len(), SWITCHES.len());
        assert_eq!(get("fsr_version"), Some("3.1"));
        assert_eq!(get("fsr_fg_version"), Some("newest"));
        for (asked, kept) in [("FSR 3.1", Some("3.1")), ("v4.0.2", Some("4.0.2")), ("fsr3.1.5", Some("3.1.5"))] {
            assert_eq!(version_word(asked).as_deref(), kept, "{asked}");
        }
        for newest in ["latest", "AUTO", "Newest", "default", " ", "FSR", "v"] {
            assert_eq!(version_word(newest), None, "{newest}");
        }
        assert_eq!(get("frame_rate"), Some("120"));
        assert_eq!(get("upscaler"), Some("dlss"));
        assert_eq!(get("upscaler_scale"), Some("ultra performance"));
        assert_eq!(get("frame_generation"), Some("default"));
        assert_eq!(get("ray_tracing"), Some("off"));
        assert_eq!(get("console"), Some("series-x"));
        assert_eq!(get("submit_ahead"), Some("on"));
        assert_eq!(get("fg_async"), Some("off"));
        assert_eq!(get("fsr_fg_swap_chain"), Some("off"));
        assert_eq!(get("pipeline_wait"), Some("8"));
        assert_eq!(get("swap_buffers"), Some("auto"));
        assert_eq!(get("card_times"), Some("on"));
        assert_eq!(get("even_pacing"), Some("off"));
        // The launcher's console goes before the menu's.
        let chosen = Settings {
            console: "series-s".into(),
            ..Settings::default()
        };
        let s = switches_from(&chosen, |_| None, &f10, &menu);
        assert_eq!(
            s.iter()
                .find(|(k, _)| k == "console")
                .map(|(_, v)| v.as_str()),
            Some("series-s")
        );
        // Words as the pages say them.
        assert_eq!(words("frame_rate", "uncap"), "uncapped");
        assert_eq!(words("frame_rate", "default"), "game default");
        assert_eq!(words("upscaler", "fsr"), "AMD FSR");
        assert_eq!(
            words("upscaler_scale", "ultra performance"),
            "Ultra performance"
        );
        assert_eq!(words("console", "series-x"), "Series X");
        assert_eq!(words("frame_generator", "ditto"), "DittoSR");
        assert_eq!(words("pipeline_wait", "16"), "16 ms");
    }

    #[test]
    fn the_menus_files_are_found_in_the_titles_folder() {
        let dir = std::env::temp_dir().join(format!("larpcity-runs-files-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let layout = Layout {
            root: dir.clone(),
            larp_exe: dir.join("bin").join("larp.exe"),
        };
        let game = dir.join("game");
        let title = dir.join("data").join("4F1A2B3C");
        std::fs::create_dir_all(&game).unwrap();
        std::fs::create_dir_all(&title).unwrap();
        // Another title, written later, is not the game's.
        std::fs::create_dir_all(dir.join("data").join("00000001")).unwrap();
        std::fs::write(
            game.join("MicrosoftGame.config"),
            "<?xml version=\"1.0\"?><Game configVersion=\"1\"><TitleId>4f1a2b3c</TitleId></Game>",
        )
        .unwrap();
        let utf16 = |text: &str| {
            let mut bytes = vec![0xFF, 0xFE];
            bytes.extend(text.encode_utf16().flat_map(u16::to_le_bytes));
            bytes
        };
        std::fs::write(
            title.join("menu_style.ini"),
            utf16("style = new\r\nsubmit_ahead = 1\r\n"),
        )
        .unwrap();
        std::fs::write(
            title.join("settings.ini"),
            b"; r\xE9glages\n[picture]\nframe_rate = 120 ; the cap\nupscaler = default\n"
                .as_slice(),
        )
        .unwrap();
        let other = dir.join("data").join("00000001").join("menu_style.ini");
        std::fs::write(&other, "submit_ahead = 0\n").unwrap();
        let later = std::time::SystemTime::now() + std::time::Duration::from_secs(60);
        std::fs::File::options()
            .write(true)
            .open(&other)
            .unwrap()
            .set_modified(later)
            .unwrap();
        let settings = Settings {
            game_dir: game.to_string_lossy().into_owned(),
            extra_env: "LARP_SWAP_BUFFERS=3".into(),
            ..Settings::default()
        };
        let s = switches_at_start(&settings, &layout, |_| None);
        // No manifest: the folder written last.
        std::fs::remove_file(game.join("MicrosoftGame.config")).unwrap();
        let newest = switches_at_start(&settings, &layout, |_| None);
        let _ = std::fs::remove_dir_all(&dir);
        let get = |s: &[(String, String)], k: &str| {
            s.iter().find(|(key, _)| key == k).map(|(_, v)| v.clone())
        };
        assert_eq!(get(&s, "submit_ahead").as_deref(), Some("on"));
        assert_eq!(get(&s, "frame_rate").as_deref(), Some("120"));
        assert_eq!(get(&s, "upscaler").as_deref(), Some("default"));
        assert_eq!(get(&s, "swap_buffers").as_deref(), Some("3"));
        assert_eq!(get(&newest, "submit_ahead").as_deref(), Some("off"));
        assert_eq!(title_id("<TitleId> 0 </TitleId>"), None);
        assert_eq!(title_id("<TitleId>zz"), None);
    }

    #[test]
    fn the_report_holds_both_runs_what_changed_and_the_cards_time() {
        let old = run(40, 100.0, &[("submit_ahead", "off"), ("frame_rate", "120")]);
        let new = run(41, 104.0, &[("submit_ahead", "on"), ("frame_rate", "120")]);
        let line = "the card's time by what ran (LARP_CARD_TIMES), per frame over 900 frames: graphics queue 12.41 ms in 38 kinds, compute queue 3.10 ms in 12 kinds, 0.0 marks not taken (list full); the heaviest as ms a frame (stretches a frame, the longest stretch in ms): between lists 4.210 (31.2, 18.400)";
        let times = crate::cardtimes::parse(line).unwrap();
        let text = report(
            "2.0.0-amd",
            Some("AMD Radeon RX 9070"),
            Some(&new),
            Some(&old),
            Some((&times, "logs\\play.log")),
        );
        assert!(
            text.starts_with(
                "ViceLarp launcher 2.0.0-amd: run report\nCard: AMD Radeon RX 9070\n"
            ),
            "{text}"
        );
        assert!(text.contains("Run 41, ended 2026-12-"), "{text}");
        assert!(
            text.contains("  104.0 fps average, 99th percentile 11.40 ms, 1% low 84.1 fps\n"),
            "{text}"
        );
        assert!(text.contains("Compared with Run 40"), "{text}");
        assert!(text.contains("Change: average +4.0 fps (+4.0%), 99th percentile +0.00 ms (+0.0%), 1% low +0.0 fps (+0.0%)\n"), "{text}");
        assert!(
            text.contains("Switches that differ: Submit ahead: off -> on\n"),
            "{text}"
        );
        assert!(
            text.contains("Switches of the newer run: Submit ahead on; Frame-rate cap 120 fps\n"),
            "{text}"
        );
        assert!(text.contains("Where frame time goes (logs\\play.log, per frame over 900 frames): graphics queue 12.41 ms in 38 kinds, compute queue 3.10 ms in 12 kinds\n"), "{text}");
        assert!(text.ends_with("    4.210 ms  between lists\n"), "{text}");
        assert!(!text.contains("Not a fair"));
        // Nothing kept: it says so, and still carries the card's time.
        let empty = report("v", None, None, None, Some((&times, "logs\\play.log")));
        assert!(empty.contains("No run kept yet.") && empty.contains("between lists"));
        assert_eq!(when(0), "time not known");
        assert_eq!(when(1_796_774_399), "2026-12-08 23:59 UTC");
    }
}
