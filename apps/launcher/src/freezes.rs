//! The last run's freezes in plain words, from `logs\freezes.txt` (the
//! runtime writes it: `larp_core::hitches`): how many, the longest, and the
//! likely causes with what to do about each; and its stutter map ([`Map`]):
//! where in the run each hitch fell, with its measured cause. The stretches
//! the run was held at a low frame rate ([`larp_core::hitches::Slow`]) are
//! said with them: no hitch stands out in those.
//!
//! Read when the Runs page is drawn and no more than once in [`EVERY`]; it
//! asks for no repaint of its own.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use larp_core::hitches::{Cause, Mark, Report, Slow, State, classify};

use crate::advice::{Advice, Apply, Tone};
use crate::cardtimes::{self, CardTimes, Of, Sample};

/// The file is read again no sooner than this after the last read.
const EVERY: Duration = Duration::from_secs(3);
/// The causes said, most time first.
const CAUSES: usize = 3;
/// The slow stretches said, the most time lost first.
const SLOWS: usize = 3;
/// A slow stretch this long (ms), at under half the run's usual rate, is a
/// problem of its own ([`bad_slow`]).
const BAD_SLOW_MS: u64 = 10_000;

/// What the section says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Summary {
    /// "12 freezes, longest 3.4 s."
    pub headline: String,
    /// One line a cause: what it was, how many, and what to do.
    pub causes: Vec<String>,
    /// The worst slow stretches, one line each ([`slow_line`]).
    pub slows: Vec<String>,
    /// How the run ended, where that is worth a line.
    pub note: Option<String>,
}

/// A time as "3.4 s", or "96 ms" under a second.
fn long(us: u64) -> String {
    if us >= 1_000_000 { format!("{}.{} s", us / 1_000_000, us % 1_000_000 / 100_000) } else { format!("{} ms", us / 1000) }
}

fn count(n: u64, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

/// A cause in the player's words, and what to do about it.
fn advice(cause: Cause) -> (&'static str, &'static str) {
    match cause {
        Cause::ShaderCompile => ("shader compiling", "Prepare the shaders in the Shaders card on the Play page; the list fills as you play."),
        Cause::PipelineCreation => ("shaders loading from the cache", "They come from the cache on first use; the same place is quicker the next time."),
        Cause::MemoryBudget => ("graphics memory full", "Lower texture detail or the resolution, and close other programs that use the card."),
        Cause::GpuWait => ("waiting for the graphics card", "The card was busy or the driver held the frame. Send the logs if it happens often."),
        Cause::DiskRead => ("reading game files", "A slow or busy disk. The game is best kept on an SSD, with nothing else reading it."),
        Cause::SaveWrite => ("saving", "A save was written. Check that an antivirus or cloud sync does not hold the saves folder."),
        Cause::HeapAllocation => ("making graphics memory", "The card's memory was being set up; it is less after the first minutes in an area."),
        Cause::Streaming => ("streaming textures", "New parts of the world were coming in. Lower texture detail if it happens while driving."),
        Cause::LayerCpu | Cause::LayerLock => ("work inside ViceLarp", "This one is ours to fix. Please send the logs."),
        Cause::DeviceLost => ("the graphics driver stopped", "The driver reset or crashed. Update it, and send the logs."),
        Cause::UnknownCpu => ("the game or Windows, not the graphics card", "The card stood idle meanwhile. Close background programs; send the logs if it stays."),
        Cause::Unknown => ("not known", "Nothing we measure explains these. Please send the logs."),
    }
}

/// What a slow stretch waited for, in the player's words.
fn slow_why(cause: Cause) -> &'static str {
    match cause {
        Cause::GpuWait => "The graphics card was the wait.",
        Cause::MemoryBudget => "Graphics memory was full.",
        Cause::ShaderCompile => "New shaders were compiling.",
        Cause::PipelineCreation => "Shaders were loading from the cache.",
        Cause::Streaming => "The world was streaming in.",
        Cause::DiskRead => "The game was reading its files.",
        Cause::SaveWrite => "A save was being written.",
        Cause::HeapAllocation => "Graphics memory was being set up.",
        Cause::LayerCpu | Cause::LayerLock => "Work inside ViceLarp took the time.",
        Cause::UnknownCpu => "The graphics card stood idle: the game's own work, or Windows.",
        Cause::DeviceLost => "The graphics driver stopped.",
        Cause::Unknown => "Nothing ViceLarp measures explains it.",
    }
}

/// A time in ms as "1 min 20 s", or "12 s" under a minute.
fn lasted(ms: u64) -> String {
    let s = (ms + 500) / 1000;
    if s >= 60 { format!("{} min {} s", s / 60, s % 60) } else { format!("{s} s") }
}

/// A slow stretch's head: "15 fps for 1 min 20 s at 12:31, usually 80".
pub fn slow_head(s: &Slow) -> String {
    let usual = s.usual_fps().map(|f| format!(", usually {f:.0}")).unwrap_or_default();
    format!("{:.0} fps for {} at {}{usual}", s.fps(), lasted(s.length_ms()), clock(s.from_ms))
}

/// A slow stretch in one line, with what it waited for.
pub fn slow_line(s: &Slow) -> String {
    format!("{}. {}", slow_head(s), slow_why(classify(&s.mean).cause))
}

/// The run's slow stretches, the most time lost first, [`SLOWS`] at most.
fn worst_slows(report: &Report) -> Vec<&Slow> {
    let mut slows: Vec<&Slow> = report.slows.iter().collect();
    slows.sort_by_key(|s| std::cmp::Reverse(s.lost_us()));
    slows.truncate(SLOWS);
    slows
}

/// The worst of a run's slow stretches, where it is bad enough to be a
/// problem: [`BAD_SLOW_MS`] or more at under half the rate the run had
/// before it. A PC that is slow all through has no such stretch.
pub fn bad_slow(slows: &[Slow]) -> Option<&Slow> {
    slows
        .iter()
        .filter(|s| s.length_ms() >= BAD_SLOW_MS && s.usual_fps().is_some_and(|usual| s.fps() * 2.0 < usual))
        .max_by_key(|s| s.lost_us())
}

/// What to try next (`items`) with the run's worst slow stretch first, if
/// it has a bad one ([`bad_slow`]): no "Nothing to change" beside it. Where
/// the wait has no cause to act on, the next run can be timed; a run that
/// was (`timed`) has the figures for a report, and so has a stretch the run
/// timed by itself (`times`), whose heaviest work is said.
pub fn told(mut items: Vec<Advice>, slows: &[Slow], timed: bool, times: &[Sample]) -> Vec<Advice> {
    let Some(slow) = bad_slow(slows) else {
        return items;
    };
    let cause = classify(&slow.mean).cause;
    let work = times.iter().find(|t| t.of == Of::Slow && t.from_s == slow.from_ms / 1000).and_then(|t| heaviest(slow, &t.times));
    let (next, apply) = match (to_time(cause), work, timed) {
        (true, Some(work), _) => (format!("{work} Send it with Tools, Help, Make a report."), None),
        (true, None, false) => (
            "Play that part again, timed, then Tools, Help, Make a report.".to_owned(),
            Some(Apply::CardTimes(true)),
        ),
        (true, None, true) => ("This run was timed: send it with Tools, Help, Make a report.".to_owned(), None),
        (false, ..) => (to_do(cause).to_owned(), None),
    };
    // The one button for it, not two.
    items.retain(|i| i.tone != Tone::Calm && (apply.is_none() || i.apply != apply));
    let title = format!("The frame rate sank to {:.0} fps and stayed there", slow.fps());
    let why = format!("{} {next}", slow_why(cause));
    items.insert(0, Advice { tone: Tone::Try, title, why, apply });
    items
}

/// What took the card longest in `slow`, by the `times` it was given there.
fn heaviest(slow: &Slow, times: &CardTimes) -> Option<String> {
    let kinds: Vec<String> =
        cardtimes::heaviest_kinds(times, 3).iter().map(|(kind, ms)| format!("{kind} {ms:.0} ms")).collect();
    let frame = f64::from(slow.mean.us) / 1e3;
    (!kinds.is_empty()).then(|| format!("Of the {frame:.0} ms a frame took: {}.", kinds.join(", ")))
}

/// Whether knowing `cause` leaves the question open what the time went to,
/// so that a timed run says more.
fn to_time(cause: Cause) -> bool {
    matches!(cause, Cause::GpuWait | Cause::LayerCpu | Cause::LayerLock | Cause::UnknownCpu | Cause::Unknown)
}

/// The fewest hitches in the world a main cause is said of.
const NAMED_LEAST: usize = 10;

/// What to try next (`items`) with the run's long frames named where the
/// recorder already knows them: a cause with something to do ([`to_time`]
/// is not) that took half or more of the time the hitches of the world
/// (`marks`) took stands in for the line that would time a run to find it.
pub fn named(mut items: Vec<Advice>, marks: &[Mark]) -> Vec<Advice> {
    let Some(line) = items.iter_mut().find(|i| i.tone == Tone::Try && i.apply == Some(Apply::CardTimes(true))) else {
        return items;
    };
    let world = || marks.iter().filter(|m| m.world);
    let time = |cause: Option<Cause>| world().filter(|m| cause.is_none_or(|c| c == m.cause)).map(|m| u64::from(m.us)).sum::<u64>();
    let (of, all) = (world().count(), time(None));
    let main = Cause::ALL.into_iter().filter(|&c| !to_time(c)).find(|&c| time(Some(c)) * 2 >= all);
    if let Some(cause) = main.filter(|_| of >= NAMED_LEAST) {
        let n = world().filter(|m| m.cause == cause).count();
        *line = Advice {
            tone: Tone::Try,
            title: format!("Most of the stutter was {}", advice(cause).0),
            why: format!("{n} of {of} stutters, {} of {}. {}", long(time(Some(cause))), long(all), to_do(cause)),
            apply: None,
        };
    }
    items
}

/// The summary of `report`; `None` where the run had no long frame and no
/// slow stretch, and ended as it should.
pub fn summary(report: &Report) -> Option<Summary> {
    let note = match report.state {
        State::Frozen(ms) => Some(format!("The game was frozen for {} when it was closed.", long(ms.saturating_mul(1000)))),
        State::Lost => Some("The run ended when the graphics driver stopped.".to_owned()),
        State::Running | State::Ended => None,
    };
    if report.freezes + report.stutters == 0 && report.slows.is_empty() && note.is_none() {
        return None;
    }
    let mut headline = match (report.freezes, report.stutters) {
        (0, 0) => "No freezes".to_owned(),
        (0, s) => format!("No freezes, {}", count(s, "short stutter", "short stutters")),
        (f, 0) => count(f, "freeze", "freezes"),
        (f, s) => format!("{}, {}", count(f, "freeze", "freezes"), count(s, "short stutter", "short stutters")),
    };
    if report.longest_us > 0 {
        headline.push_str(&format!(", longest {}", long(u64::from(report.longest_us))));
    }
    headline.push('.');
    if report.at_loads > 0 {
        headline.push_str(&format!(" {} of them at a loading screen or a menu.", report.at_loads));
    }
    let causes = report
        .causes()
        .into_iter()
        .take(CAUSES)
        .map(|(cause, n, _)| {
            let (what, to_do) = advice(cause);
            format!("{what} ({n}). {to_do}")
        })
        .collect();
    let slows = worst_slows(report).into_iter().map(slow_line).collect();
    Some(Summary { headline, causes, slows, note })
}

/// How much of the run's hitches the map has.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Coverage {
    /// Every one.
    Every,
    /// The last `shown` of `of` (the runtime keeps the last
    /// `larp_core::hitches::MARKS`).
    Last { shown: u64, of: u64 },
    /// A file from before the marks: only its kept records (the longest
    /// and the last), `shown` of `of`.
    Records { shown: u64, of: u64 },
}

/// The run's stutter map: its length and each hitch where it fell.
#[derive(Debug, Clone, PartialEq)]
pub struct Map {
    /// The run's length on the map (ms): its time played, or its last
    /// hitch if that is later.
    pub span_ms: u64,
    /// How long the game presented frames (s; 0: not known).
    pub played_s: u64,
    /// When the file was written (s since 1970; 0: not known).
    pub written: u64,
    /// The hitches, in the run's order.
    pub marks: Vec<Mark>,
    pub coverage: Coverage,
    /// Every hitch of the run by its cause's name on the map, most first:
    /// the name, the cause (the one with more, of two under one name) and
    /// how many.
    pub legend: Vec<(&'static str, Cause, u64)>,
    /// The longest on the map, the earlier of equals.
    pub worst: Option<Mark>,
    /// The stretches held at a low frame rate, in the run's order.
    pub slows: Vec<Slow>,
}

impl Map {
    /// Nothing to show on it: no hitch, and no slow stretch.
    pub fn is_clear(&self) -> bool {
        self.marks.is_empty() && self.slows.is_empty()
    }
}

/// What a cause is called on the map: short, for a chip.
pub fn label(cause: Cause) -> &'static str {
    match cause {
        Cause::ShaderCompile => "New shader",
        Cause::PipelineCreation => "Shader from cache",
        Cause::Streaming => "Streaming",
        Cause::DiskRead => "Disk reads",
        Cause::SaveWrite => "Saving",
        Cause::HeapAllocation | Cause::MemoryBudget => "Graphics memory",
        Cause::GpuWait => "Graphics card",
        Cause::DeviceLost => "Driver stopped",
        Cause::LayerCpu | Cause::LayerLock => "ViceLarp",
        Cause::UnknownCpu => "Game or Windows",
        Cause::Unknown => "Unknown",
    }
}

/// What was measured over a frame of `cause`, in one sentence.
pub fn measured(cause: Cause) -> &'static str {
    match cause {
        Cause::ShaderCompile => "The driver compiled a shader the cache did not have yet.",
        Cause::PipelineCreation => "A shader was loaded from the cache on its first use.",
        Cause::Streaming => "New parts of the world were streaming in: textures were being made.",
        Cause::DiskRead => "The game was reading its files.",
        Cause::SaveWrite => "A save was being written.",
        Cause::HeapAllocation => "Graphics memory was being set up.",
        Cause::MemoryBudget => "Graphics memory was full while the frame waited for the card.",
        Cause::GpuWait => "The frame waited for the graphics card.",
        Cause::DeviceLost => "The graphics driver stopped.",
        Cause::LayerCpu | Cause::LayerLock => "Work inside ViceLarp took the time.",
        Cause::UnknownCpu => "The card stood idle: the game's own work, or Windows.",
        Cause::Unknown => "Nothing ViceLarp measures explains it.",
    }
}

/// What to do about `cause`, in a sentence.
pub fn to_do(cause: Cause) -> &'static str {
    advice(cause).1
}

/// A setting the launcher has for a cause.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fix {
    /// Shader prep: the Shaders card on the Play page.
    ShaderPrep,
}

/// The setting that answers `cause`, where the launcher has one.
pub fn fix(cause: Cause) -> Option<Fix> {
    match cause {
        Cause::ShaderCompile => Some(Fix::ShaderPrep),
        _ => None,
    }
}

/// `at_ms` into the run as `m:ss`, or `h:mm:ss` from an hour.
pub fn clock(at_ms: u64) -> String {
    let s = at_ms / 1000;
    if s >= 3600 { format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60) } else { format!("{}:{:02}", s / 60, s % 60) }
}

/// A hitch's head line: "3.4 s freeze at 12:31".
pub fn head(m: &Mark) -> String {
    let kind = if m.is_freeze() { "freeze" } else { "stutter" };
    format!("{} {kind} at {}", long(u64::from(m.us)), clock(m.at_ms))
}

/// The map of `report`; `None` where it has nothing to place: no hitch
/// kept although some were counted (nothing to show where they fell).
pub fn map(report: &Report) -> Option<Map> {
    let count = report.freezes + report.stutters;
    let (mut marks, coverage) = if !report.marks.is_empty() {
        let shown = report.marks.len() as u64;
        let coverage = if shown >= count { Coverage::Every } else { Coverage::Last { shown, of: count } };
        (report.marks.clone(), coverage)
    } else if !report.records.is_empty() {
        let shown = report.records.len() as u64;
        let coverage = if shown >= count { Coverage::Every } else { Coverage::Records { shown, of: count } };
        (report.records.iter().map(Mark::of).collect::<Vec<_>>(), coverage)
    } else if count == 0 {
        (Vec::new(), Coverage::Every)
    } else {
        return None;
    };
    marks.sort_by_key(|m| m.at_ms);
    let last = marks.last().map(|m| m.at_ms).into_iter().chain(report.slows.iter().map(|s| s.mean.at_ms)).max().unwrap_or(0);
    let span_ms = report.played_s.saturating_mul(1000).max(last).max(1);
    // The legend counts every hitch of the run (the runtime's counts by
    // cause), not only those on the map.
    let mut legend: Vec<(&'static str, Cause, u64)> = Vec::new();
    let mut counts: Vec<(Cause, u64)> = report.by_cause.iter().map(|&(c, n, _)| (c, n)).collect();
    if counts.is_empty() {
        for m in &marks {
            match counts.iter_mut().find(|(c, _)| *c == m.cause) {
                Some((_, n)) => *n += 1,
                None => counts.push((m.cause, 1)),
            }
        }
    }
    counts.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    for (cause, n) in counts.into_iter().filter(|(_, n)| *n > 0) {
        match legend.iter_mut().find(|(name, ..)| *name == label(cause)) {
            Some((_, _, total)) => *total += n,
            None => legend.push((label(cause), cause, n)),
        }
    }
    legend.sort_by_key(|l| std::cmp::Reverse(l.2));
    let mut worst: Option<Mark> = None;
    for m in &marks {
        if worst.is_none_or(|w| m.us > w.us) {
            worst = Some(*m);
        }
    }
    Some(Map { span_ms, played_s: report.played_s, written: report.written, marks, coverage, legend, worst, slows: report.slows.clone() })
}

/// The mark of `map` nearest `x` on a strip `width` wide, within `reach`
/// (all three in points); the longer of two as near.
pub fn nearest(map: &Map, width: f32, x: f32, reach: f32) -> Option<usize> {
    let mut best: Option<(usize, f32)> = None;
    for (i, m) in map.marks.iter().enumerate() {
        let d = (place(map, m.at_ms, width) - x).abs();
        if d > reach {
            continue;
        }
        let better = match best {
            None => true,
            Some((j, bd)) => d + 0.5 < bd || ((d - bd).abs() <= 0.5 && m.us > map.marks[j].us),
        };
        if better {
            best = Some((i, d));
        }
    }
    best.map(|(i, _)| i)
}

/// Where `at_ms` falls on a strip `width` wide.
pub fn place(map: &Map, at_ms: u64, width: f32) -> f32 {
    (at_ms.min(map.span_ms) as f64 / map.span_ms as f64) as f32 * width
}

/// How tall a mark of `us` stands, 0 to 1: a 50 ms stutter low, a
/// second or more full, on a log scale (the long ones still stand apart).
pub fn height(us: u32) -> f32 {
    let floor = f64::from(larp_core::hitches::FLOOR_US);
    let v = (f64::from(us.max(1)) / floor).max(1.0).ln() / (1_000_000.0 / floor).ln();
    (0.22 + 0.78 * v.clamp(0.0, 1.0)) as f32
}

/// The share of the run's time in each of `buckets` columns that was spent
/// in its hitches, 0 to 1 against the worst column: the map's heat.
pub fn heat(map: &Map, buckets: usize) -> Vec<f32> {
    let mut out = vec![0.0f64; buckets.max(1)];
    let n = out.len();
    for m in &map.marks {
        let i = ((m.at_ms.min(map.span_ms) as f64 / map.span_ms as f64) * n as f64) as usize;
        out[i.min(n - 1)] += f64::from(m.us);
    }
    let most = out.iter().copied().fold(0.0, f64::max);
    out.iter().map(|v| if most > 0.0 { (v / most) as f32 } else { 0.0 }).collect()
}

/// What the file in `logs` says: its summary (the Classic section) and
/// its map.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Read {
    pub summary: Option<Summary>,
    pub map: Option<Map>,
}

/// The file in `logs`, read; nothing with no file or one that is not ours.
pub fn read_all(logs: &Path) -> Read {
    let Some(report) = std::fs::read_to_string(logs.join(larp_core::hitches::FILE))
        .ok()
        .and_then(|text| larp_core::hitches::parse(&text))
    else {
        return Read::default();
    };
    Read { summary: summary(&report), map: map(&report) }
}

/// [`read_all`], kept for [`EVERY`].
pub fn cached_all(logs: &Path) -> Arc<Read> {
    static KEPT: Mutex<Option<(Instant, PathBuf, Arc<Read>)>> = Mutex::new(None);
    let mut kept = KEPT.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((at, of, read)) = kept.as_ref()
        && at.elapsed() < EVERY
        && of == logs
    {
        return read.clone();
    }
    let read = Arc::new(read_all(logs));
    *kept = Some((Instant::now(), logs.to_path_buf(), read.clone()));
    read
}

/// The summary of the file in `logs` ([`read_all`]), kept for [`EVERY`];
/// `None` with no file, one that is not ours, or nothing to say.
pub fn cached(logs: &Path) -> Option<Summary> {
    cached_all(logs).summary.clone()
}

/// The preview's stand-in run (preview builds and tests only, never in a
/// player's build): a 45-minute run as the runtime writes it, with a
/// cluster of new shaders at the start, streaming further on, saves and
/// loads, put in `logs` when no file is there.
#[cfg(any(test, feature = "preview"))]
pub const PREVIEW_FILE: &str = include_str!("freezes/preview-freezes.txt");

/// Writes [`PREVIEW_FILE`] into `logs` if it has no file (preview only).
#[cfg(feature = "preview")]
pub fn preview_into(logs: &Path) {
    let path = logs.join(larp_core::hitches::FILE);
    if !path.exists() {
        let _ = std::fs::create_dir_all(logs);
        let _ = std::fs::write(path, PREVIEW_FILE);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cardtimes::Entry;
    use larp_core::hitches::{COUNTERS, Counter, Gauges, Record, Ring, Seen, text};

    fn record(at_ms: u64, us: u32, counts: &[(Counter, u64)]) -> Record {
        let mut delta = [0; COUNTERS];
        for &(c, n) in counts {
            delta[c as usize] = n;
        }
        Record { at_ms, us, before_us: 8_300, median_us: 8_300, draws_before: 4_000, delta, gauges: Gauges::default(), seen: Seen::default() }
    }

    fn report(records: &[Record], state: State) -> Report {
        let mut ring = Ring::new();
        for r in records {
            ring.push(r.clone());
        }
        Report::of(&ring, state)
    }

    /// A stretch of `s` seconds from `from_s` at `us` a frame, the run's
    /// usual frame `usual` (0: none), each frame moving `counts`.
    fn slow(from_s: u64, s: u64, us: u32, usual: u32, counts: &[(Counter, u64)]) -> Slow {
        let mut mean = record((from_s + s) * 1000, us, counts);
        (mean.before_us, mean.median_us, mean.draws_before) = (0, usual, 0);
        mean.delta[Counter::Draws as usize] = 5_400;
        Slow { from_ms: from_s * 1000, frames: s * 1_000_000 / u64::from(us), mean }
    }

    #[test]
    fn a_slow_stretch_is_said_with_its_rate_its_time_and_its_wait() {
        let mut r = report(&[], State::Ended);
        r.slows = vec![
            slow(100, 12, 45_000, 12_500, &[(Counter::SubmitUs, 30_000)]),
            slow(751, 80, 66_600, 12_500, &[(Counter::GpuWaitUs, 50_000)]),
        ];
        r.slow_count = 2;
        let s = summary(&r).expect("a slow run has something to say though no frame stood out");
        assert_eq!(s.headline, "No freezes.");
        assert_eq!(
            s.slows,
            vec![
                "15 fps for 1 min 20 s at 12:31, usually 80. The graphics card was the wait.",
                "22 fps for 12 s at 1:40, usually 80. Work inside ViceLarp took the time.",
            ],
            "the one that lost the most first"
        );
        // The map has both, though it has no hitch, and runs to their end.
        let m = map(&r).expect("a map");
        assert!(!m.is_clear() && m.marks.is_empty());
        assert_eq!((m.slows.len(), m.span_ms), (2, 831_000));
        assert!(map(&report(&[], State::Ended)).expect("a map").is_clear());
        // With no other second to hold it against, the rate stands alone.
        assert_eq!(slow_head(&slow(5, 20, 50_000, 0, &[])), "20 fps for 20 s at 0:05");
        for cause in Cause::ALL {
            assert!(slow_why(cause).ends_with('.'));
        }
    }

    #[test]
    fn only_a_long_fall_to_under_half_the_usual_rate_is_a_problem() {
        let of = |slows: Vec<Slow>| {
            let mut r = report(&[], State::Ended);
            r.slows = slows;
            bad_slow(&r.slows).map(|s| s.from_ms / 1000)
        };
        assert_eq!(of(vec![]), None);
        assert_eq!(of(vec![slow(60, 30, 66_600, 12_500, &[])]), Some(60));
        // Nine seconds; a PC at 30 that falls to 20; one slow from its start.
        assert_eq!(of(vec![slow(60, 9, 66_600, 12_500, &[])]), None);
        assert_eq!(of(vec![slow(60, 300, 50_000, 33_000, &[])]), None);
        assert_eq!(of(vec![slow(60, 300, 50_000, 0, &[])]), None);
        // Of two, the one that lost the most.
        assert_eq!(of(vec![slow(60, 12, 66_600, 12_500, &[]), slow(300, 50, 66_600, 12_500, &[])]), Some(300));
    }

    #[test]
    fn a_bad_stretch_comes_first_with_one_button_and_nothing_calm_beside_it() {
        let item = |tone, apply| Advice { tone, title: "A line".into(), why: String::new(), apply };
        let given = || vec![item(Tone::Caution, None), item(Tone::Try, Some(Apply::CardTimes(true))), item(Tone::Calm, None)];
        let chase = [slow(751, 80, 66_600, 12_500, &[(Counter::GpuWaitUs, 50_000)])];
        let out = told(given(), &chase, false, &[]);
        assert_eq!(out.iter().map(|i| i.tone).collect::<Vec<_>>(), [Tone::Try, Tone::Caution]);
        assert_eq!(out[0].apply, Some(Apply::CardTimes(true)));
        assert_eq!(out[0].title, "The frame rate sank to 15 fps and stayed there");
        assert_eq!(out[0].why, "The graphics card was the wait. Play that part again, timed, then Tools, Help, Make a report.");
        // Timed already: the report is what is left to do.
        let out = told(given(), &chase, true, &[]);
        assert!(out[0].apply.is_none() && out[0].why.contains("Make a report"));
        // The stretch timed itself: what was heaviest, and nothing to play again.
        let entry = |name: &str, ms| Entry { name: name.into(), ms, stretches: None, longest_ms: None };
        let heavy = vec![entry("draws: vertex 1 + pixel 2", 30.2), entry("compute 3", 11.0), entry("layer: FSR upscaling", 8.4)];
        let times = |from_s| Sample { of: Of::Slow, from_s, fps: 15.0, times: CardTimes { graphics: Some((52.0, 3)), heaviest: heavy.clone(), ..CardTimes::default() } };
        let out = told(given(), &chase, false, &[times(20), times(751)]);
        assert_eq!(
            out[0].why,
            "The graphics card was the wait. Of the 67 ms a frame took: the game's own work 41 ms, upscaling 8 ms. Send it with Tools, Help, Make a report."
        );
        assert_eq!(out[0].apply, None);
        assert_eq!(told(given(), &chase, false, &[times(20)]), told(given(), &chase, false, &[]), "another stretch's");
        // A cause with something to do says that, and times nothing.
        let compiling = [slow(60, 30, 66_600, 12_500, &[(Counter::PipelineWaitUs, 50_000), (Counter::PipelinesCompiled, 1)])];
        let out = told(given(), &compiling, false, &[]);
        assert!(out[0].apply.is_none() && out[0].why.contains(to_do(Cause::ShaderCompile)));
        assert_eq!(out.len(), 3, "the other lines but the calm one stay");
        // No bad stretch: the lines as they were.
        assert_eq!(told(given(), &[slow(60, 5, 66_600, 12_500, &[])], false, &[]), given());
    }

    #[test]
    fn stutters_with_a_known_cause_are_named_and_not_timed_again() {
        let timing = || Advice { tone: Tone::Try, title: "Time it".into(), why: String::new(), apply: Some(Apply::CardTimes(true)) };
        let calm = || Advice { tone: Tone::Note, title: "A line".into(), why: String::new(), apply: None };
        let given = || vec![timing(), calm()];
        let marks = |cause, n: u64, us, world| (0..n).map(move |i| Mark { at_ms: i * 1000, us, cause, world }).collect::<Vec<_>>();
        // 30 stutters of new shaders, 5 the card's: the shaders are said, with what to do and no timing.
        let run = [marks(Cause::ShaderCompile, 30, 80_000, true), marks(Cause::GpuWait, 5, 60_000, true)].concat();
        let out = named(given(), &run);
        assert_eq!(out.len(), 2);
        assert_eq!(out[0].title, "Most of the stutter was shader compiling");
        assert_eq!(out[0].why, format!("30 of 35 stutters, 2.4 s of 2.7 s. {}", to_do(Cause::ShaderCompile)));
        assert_eq!((out[0].tone, out[0].apply, out[1].clone()), (Tone::Try, None, calm()));
        // The card's or our own: timing a run is what tells more.
        for cause in [Cause::GpuWait, Cause::LayerCpu, Cause::LayerLock, Cause::UnknownCpu, Cause::Unknown] {
            assert_eq!(named(given(), &marks(cause, 30, 80_000, true)), given());
        }
        // By the time lost, not by how many: 10 long ones over 20 short.
        let run = [marks(Cause::Streaming, 10, 300_000, true), marks(Cause::GpuWait, 20, 60_000, true)].concat();
        assert_eq!(named(given(), &run)[0].title, "Most of the stutter was streaming textures");
        // No cause has half; too few to say; at the loads only.
        let run = [marks(Cause::Streaming, 10, 80_000, true), marks(Cause::GpuWait, 12, 80_000, true)].concat();
        assert_eq!(named(given(), &run), given());
        assert_eq!(named(given(), &marks(Cause::Streaming, 9, 80_000, true)), given());
        assert_eq!(named(given(), &marks(Cause::DiskRead, 30, 80_000, false)), given());
        // Where no run was to be timed, nothing is put in.
        assert_eq!(named(vec![calm()], &marks(Cause::Streaming, 30, 80_000, true)), vec![calm()]);
    }

    /// What the runtime writes is what the launcher reads: through the
    /// file's text and back.
    #[test]
    fn the_runtimes_file_reads_as_the_players_summary() {
        let compile = [(Counter::PipelineWaitUs, 3_300_000), (Counter::PipelinesCompiled, 2)];
        let written = report(
            &[
                record(10_000, 3_412_500, &compile),
                record(20_000, 900_000, &compile),
                record(30_000, 96_000, &[(Counter::FileReadUs, 80_000)]),
            ],
            State::Ended,
        );
        let read = larp_core::hitches::parse(&text(&written)).expect("ours");
        let s = summary(&read).expect("something to say");
        assert_eq!(s.headline, "2 freezes, 1 short stutter, longest 3.4 s.");
        assert_eq!(s.causes.len(), 2);
        assert!(s.causes[0].starts_with("shader compiling (2). Prepare the shaders in the Shaders card on the Play page"));
        assert!(s.causes[1].starts_with("reading game files (1)."));
        assert_eq!(s.note, None);
    }

    #[test]
    fn a_clean_run_says_nothing_and_a_frozen_or_lost_one_says_so() {
        assert_eq!(summary(&report(&[], State::Ended)), None);
        assert_eq!(summary(&report(&[], State::Running)), None);
        let frozen = summary(&report(&[], State::Frozen(12_300))).expect("said");
        assert_eq!(frozen.headline, "No freezes.");
        assert_eq!(frozen.note.as_deref(), Some("The game was frozen for 12.3 s when it was closed."));
        let lost = summary(&report(&[], State::Lost)).expect("said");
        assert!(lost.note.is_some_and(|n| n.contains("graphics driver")));
    }

    #[test]
    fn an_unknown_cause_is_said_as_unknown_and_never_as_the_card() {
        let s = summary(&report(&[record(5_000, 1_200_000, &[])], State::Ended)).expect("said");
        assert_eq!(s.headline, "1 freeze, longest 1.2 s.");
        assert!(s.causes[0].starts_with("not known (1)."));
        // Every cause has words and something to do.
        for cause in Cause::ALL {
            let (what, to_do) = advice(cause);
            assert!(!what.is_empty() && to_do.ends_with('.'));
        }
        assert_eq!(long(96_000), "96 ms");
    }

    /// The preview's run, built the way the runtime builds it: records
    /// pushed into its ring, each with counters that make its cause.
    fn preview_report() -> Report {
        use Counter::*;
        // (seconds into the run, ms, what was measured)
        let shader = |us: u64| vec![(PipelineWaitUs, us * 8 / 10), (PipelineWaits, 1), (PipelinesCompiled, 1), (Draws, 5_200)];
        let cached = |us: u64| vec![(PipelineWaitUs, us * 7 / 10), (PipelineWaits, 1), (PipelinesLoaded, 2), (Draws, 5_000)];
        let stream = |us: u64| vec![(TexturesMade, 9), (TextureMakeUs, us * 6 / 10), (SubmitUs, us * 7 / 10), (Draws, 4_800)];
        let disk = |us: u64| vec![(FileReads, 140), (FileReadBytes, 36 << 20), (FileReadUs, us * 7 / 10), (Draws, 30)];
        let save = |us: u64| vec![(SaveWrites, 1), (SaveWriteUs, us * 8 / 10), (Draws, 5_100)];
        let card = |us: u64| vec![(GpuWaitUs, us * 6 / 10), (PresentUs, 900), (Draws, 5_300)];
        let idle = |us: u64| vec![(CardIdleUs, us * 9 / 10), (Draws, 5_000)];
        type Make = fn(u64) -> Vec<(Counter, u64)>;
        let script: &[(u64, u64, Make)] = &[
            (4, 180, disk),
            (7, 240, disk),
            (26, 640, shader),
            (31, 120, shader),
            (33, 95, shader),
            (41, 820, shader),
            (52, 70, shader),
            (61, 150, shader),
            (76, 64, cached),
            (92, 210, shader),
            (131, 58, cached),
            (171, 110, shader),
            (482, 85, stream),
            (493, 140, stream),
            (496, 62, stream),
            (511, 190, stream),
            (542, 75, stream),
            (601, 66, stream),
            (622, 120, stream),
            (656, 58, stream),
            (842, 160, save),
            (1_151, 1_380, shader),
            (1_153, 90, cached),
            (1_161, 72, cached),
            (1_190, 260, shader),
            (1_802, 110, stream),
            (1_806, 70, stream),
            (1_831, 150, stream),
            (1_902, 1_210, idle),
            (2_281, 90, card),
            (2_302, 68, card),
            (2_463, 60, |_| vec![(Draws, 5_000)]),
        ];
        let mut ring = Ring::new();
        for &(at_s, ms, make) in script {
            let us = ms * 1000;
            let mut r = record(at_s * 1000 + ms % 997, us as u32, &make(us));
            if r.delta[Draws as usize] < 1000 {
                r.draws_before = 30;
            }
            if make(us).iter().any(|(c, _)| *c == CardIdleUs) {
                r.gauges.card_clock = true;
            }
            ring.push(r);
        }
        let mut report = Report::of(&ring, State::Ended);
        report.written = 1_797_279_302;
        report.build = Some("build v1.3.1-amd (AMD build), commit 0123456789ab".to_owned());
        report.gpu = Some("AMD Radeon RX 9070 XT (1002:7550)".to_owned());
        report.played_s = 2_712;
        report.slows = vec![slow(2_520, 84, 66_100, 11_900, &[(GpuWaitUs, 51_000), (SubmitUs, 7_400), (PresentUs, 300)])];
        report.slow_count = 1;
        report.slow_ms = 84_000;
        report
    }

    /// The preview's file is exactly what the runtime writes for its run:
    /// the format the launcher reads is the runtime's own.
    #[test]
    fn the_preview_file_is_what_the_runtime_writes() {
        let written = text(&preview_report());
        if written != PREVIEW_FILE {
            println!("----8<----\n{written}----8<----");
        }
        assert_eq!(written, PREVIEW_FILE);
    }

    #[test]
    fn the_preview_run_maps_every_hitch_where_it_fell_with_its_cause() {
        let report = larp_core::hitches::parse(PREVIEW_FILE).expect("ours");
        let map = map(&report).expect("a map");
        assert_eq!(map.coverage, Coverage::Every);
        assert_eq!(map.marks.len(), 32);
        assert_eq!(map.span_ms, 2_712_000);
        assert!(map.marks.windows(2).all(|w| w[0].at_ms <= w[1].at_ms));
        assert_eq!(
            map.legend,
            vec![
                ("Streaming", Cause::Streaming, 11),
                ("New shader", Cause::ShaderCompile, 10),
                ("Shader from cache", Cause::PipelineCreation, 4),
                ("Graphics card", Cause::GpuWait, 2),
                ("Disk reads", Cause::DiskRead, 2),
                ("Saving", Cause::SaveWrite, 1),
                ("Game or Windows", Cause::UnknownCpu, 1),
                ("Unknown", Cause::Unknown, 1),
            ]
        );
        let worst = map.worst.expect("a worst");
        assert_eq!((worst.cause, worst.us, worst.world), (Cause::ShaderCompile, 1_380_000, true));
        assert_eq!(head(&worst), "1.3 s freeze at 19:11");
        assert_eq!(fix(worst.cause), Some(Fix::ShaderPrep));
        // The loads are marked as loads.
        assert!(map.marks.iter().filter(|m| m.cause == Cause::DiskRead).all(|m| !m.world));
        assert_eq!(map.played_s, 2_712);
        assert_eq!(map.written, 1_797_279_302);
    }

    #[test]
    fn a_file_from_before_the_marks_maps_its_records_and_says_so() {
        // As an earlier build wrote it: records, no `marks=` line.
        let old = "# LarpCity V2 freezes: every long frame of the last run, with what was seen over it\n\
            version=1\nstate=ended\nwritten_unix=1797279302\nplayed_s=1262\nfreezes=2\nstutters=3\nat_loads=1\n\
            longest_us=3412500\ncause.shader_compile=2|4000000\ncause.disk_read=1|96000\ncause.unknown=2|200000\n\
            freeze=at_ms=751200|us=3412500|before_us=8300|median_us=8300|scene=world|cause=shader_compile|share=96|\
            draws_before=4000|pipeline_waits=2|pipeline_wait_us=3280100|pipelines_compiled=2|draws=5211\n\
            freeze=at_ms=1260050|us=96000|before_us=16600|median_us=16600|scene=load|cause=disk_read|share=74|\
            draws_before=41|file_reads=212|file_read_us=71500|draws=37\n";
        let map = map(&larp_core::hitches::parse(old).expect("ours")).expect("a map");
        assert_eq!(map.coverage, Coverage::Records { shown: 2, of: 5 });
        assert_eq!(map.marks.len(), 2);
        assert_eq!((map.marks[0].cause, map.marks[1].cause), (Cause::ShaderCompile, Cause::DiskRead));
        assert!(!map.marks[1].world);
        // The legend is of the whole run.
        assert_eq!(map.legend[0], ("New shader", Cause::ShaderCompile, 2));
        assert_eq!(map.legend.iter().map(|l| l.2).sum::<u64>(), 5);
        assert_eq!(map.span_ms, 1_262_000);
    }

    #[test]
    fn a_clean_run_is_an_empty_map_and_a_run_with_none_kept_is_no_map() {
        let clean = map(&report(&[], State::Ended)).expect("a map");
        assert!(clean.marks.is_empty() && clean.legend.is_empty() && clean.worst.is_none());
        assert_eq!(clean.coverage, Coverage::Every);
        let mut counted = report(&[], State::Ended);
        counted.stutters = 3;
        assert_eq!(map(&counted), None);
        // Only the last marks kept: said so.
        let mut ring = Ring::new();
        for i in 0..3 {
            ring.push(record(1_000 * i, 60_000, &[]));
        }
        let mut partial = Report::of(&ring, State::Ended);
        partial.stutters = 700;
        assert_eq!(map(&partial).unwrap().coverage, Coverage::Last { shown: 3, of: 700 });
        // A run whose last hitch is past its time played (an older file):
        // the map runs to the hitch.
        assert_eq!(map(&partial).unwrap().span_ms, 2_000);
    }

    #[test]
    fn marks_are_placed_found_and_sized_on_the_strip() {
        let map = map(&larp_core::hitches::parse(PREVIEW_FILE).unwrap()).unwrap();
        assert_eq!(place(&map, 0, 600.0), 0.0);
        assert_eq!(place(&map, map.span_ms, 600.0), 600.0);
        assert_eq!(place(&map, u64::MAX, 600.0), 600.0);
        // Near the 19:11 cluster, the freeze wins over the stutters beside it.
        let x = place(&map, 1_151_380, 600.0);
        let i = nearest(&map, 600.0, x + 1.0, 6.0).expect("one near");
        assert_eq!(map.marks[i].us, 1_380_000);
        assert_eq!(nearest(&map, 600.0, 590.0, 3.0), None);
        // A 50 ms stutter stands low, a second full, never past it.
        assert!((height(50_000) - 0.22).abs() < 1e-4);
        assert!((height(1_000_000) - 1.0).abs() < 1e-4);
        assert_eq!(height(9_000_000), 1.0);
        assert!(height(200_000) > height(100_000));
        let heat = heat(&map, 40);
        assert_eq!(heat.len(), 40);
        assert!(heat.iter().all(|h| (0.0..=1.0).contains(h)));
        assert_eq!(heat.iter().copied().fold(0.0, f32::max), 1.0);
        assert_eq!(heat[39], 0.0, "no hitch in the last minute");
        assert_eq!(clock(61_500), "1:01");
        assert_eq!(clock(3_725_000), "1:02:05");
    }

    #[test]
    fn every_cause_has_its_name_what_was_measured_and_what_to_do() {
        for cause in Cause::ALL {
            assert!(!label(cause).is_empty());
            assert!(measured(cause).ends_with('.') && to_do(cause).ends_with('.'));
        }
        // Only a new shader has a setting of the launcher's.
        assert_eq!(Cause::ALL.into_iter().filter(|&c| fix(c).is_some()).collect::<Vec<_>>(), vec![Cause::ShaderCompile]);
        assert_eq!(label(Cause::ShaderCompile), "New shader");
        assert_eq!(label(Cause::Streaming), "Streaming");
    }

    #[test]
    fn a_missing_or_foreign_file_is_no_section() {
        let dir = std::env::temp_dir().join(format!("larp-freezes-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(read_all(&dir), Read::default(), "no folder");
        std::fs::create_dir_all(&dir).unwrap();
        assert_eq!(read_all(&dir), Read::default(), "no file");
        std::fs::write(dir.join(larp_core::hitches::FILE), "not ours\n\u{0}\u{1}").unwrap();
        assert_eq!(read_all(&dir), Read::default(), "not ours");
        let one = report(&[record(5_000, 700_000, &[])], State::Ended);
        std::fs::write(dir.join(larp_core::hitches::FILE), text(&one)).unwrap();
        let read = read_all(&dir);
        assert!(read.summary.is_some());
        assert_eq!(read.map.map(|m| m.marks.len()), Some(1));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
