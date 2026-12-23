//! Autopilot for mods: when the newest run crashed, or ran clearly slower
//! than the runs before it with the same settings, and a mod came on
//! between them, it points at that mod. Turning it off is the player's
//! click (`ui/modwatch.rs`); nothing here changes a file.
//!
//! What it reads: for each normal run, the mods that were on when it
//! started and whether it crashed ([`ModRun`], kept in `launcher.ini` under
//! `[runs]` as `mod_run=` lines, the last [`KEPT`]), beside the runs the
//! Runs page keeps with their figures and switches (`crate::runs`), linked
//! by the run's number.
//!
//! - A crash: the mods on in it that were not on in the last run before it
//!   that did not crash.
//! - Slower: the newest run's average or 1% low against the median of the
//!   earlier runs with the same switches from before the mods came on
//!   ([`dropped`]). Runs too short to say much ([`crate::autopilot::MIN_SECONDS`]),
//!   runs that mostly compiled shaders and timing runs are left out.
//! - Only mods still on are named, the newest first; a library mod's files
//!   go together under its name.

use crate::modman::{self, ModEntry};
use crate::runs::Run;

/// Runs kept; the oldest goes first. More than the Runs page keeps
/// (`runs::KEPT`), so each of its runs keeps its mods.
pub const KEPT: usize = 12;

/// The average is lower by this share of the earlier runs' median or more
/// (and [`MIN_FPS`]): one run's average varies by a few percent with where
/// in the city it was played, a tenth is past that.
pub const AVERAGE_DROP: f64 = 0.10;

/// The 1% low is lower by this share of the earlier median or more (and
/// [`MIN_FPS`]): the low varies more from run to run than the average.
pub const LOW_DROP: f64 = 0.15;

/// A drop smaller than this many frames a second is not called one, however
/// large a share (a run at 40 fps dropping 3 says little).
pub const MIN_FPS: f64 = 5.0;

/// Earlier runs the median is taken over, at most (the newest of them).
pub const BASELINE: usize = 5;

/// A normal run as Autopilot for mods keeps it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModRun {
    /// The launcher's count of runs when it ended (the Runs page's
    /// `Run::number`).
    pub number: u32,
    /// When it ended, seconds since 1970.
    pub ended: u64,
    /// Seconds played.
    pub seconds: u64,
    pub crashed: bool,
    /// The mods on when it started (file names as they load, e.g.
    /// `trainer.asi`); none when mods were not loaded.
    pub mods: Vec<String>,
    /// The player kept on the mods Autopilot named after it ("Keep them
    /// on"): it names nothing for this run again.
    pub kept: bool,
}

/// A mod name as a line can keep it: `/` parts the list and is never in a
/// file name; no control characters.
fn clean(name: &str) -> String {
    name.chars().filter(|c| !c.is_control() && !matches!(c, '/' | '|')).take(120).collect::<String>().trim().to_owned()
}

impl ModRun {
    pub fn to_line(&self) -> String {
        let mods: Vec<String> = self.mods.iter().map(|m| clean(m)).filter(|m| !m.is_empty()).collect();
        format!(
            "n={}|ended={}|secs={}|end={}|mods={}{}",
            self.number,
            self.ended,
            self.seconds,
            if self.crashed { "crash" } else { "ok" },
            mods.join("/"),
            if self.kept { "|kept=1" } else { "" }
        )
    }

    /// A run from its line; none without its number or its end.
    pub fn parse_line(line: &str) -> Option<ModRun> {
        let (mut number, mut ended, mut seconds, mut crashed, mut mods, mut kept) = (None, 0, 0, None, None, false);
        for part in line.split('|') {
            let Some((k, v)) = part.split_once('=') else { continue };
            match k.trim() {
                "n" => number = v.trim().parse::<u32>().ok().filter(|&n| n > 0),
                "ended" => ended = v.trim().parse().unwrap_or(0),
                "secs" => seconds = v.trim().parse().unwrap_or(0),
                "end" => {
                    crashed = match v.trim() {
                        "crash" => Some(true),
                        "ok" => Some(false),
                        _ => None,
                    }
                }
                "mods" => mods = Some(v.split('/').map(clean).filter(|m| !m.is_empty()).collect()),
                "kept" => kept = v.trim() == "1",
                _ => {}
            }
        }
        Some(ModRun { number: number?, ended, seconds, crashed: crashed?, mods: mods?, kept })
    }
}

/// `run` kept as the newest; past [`KEPT`] the oldest go.
pub fn keep(history: &mut Vec<ModRun>, run: ModRun) {
    history.retain(|r| r.number != run.number);
    history.push(run);
    let extra = history.len().saturating_sub(KEPT);
    history.drain(..extra);
}

/// What the newest run did.
#[derive(Debug, Clone, PartialEq)]
pub enum Happened {
    /// It crashed, this many seconds in.
    Crashed { seconds: u64 },
    /// Its average and 1% low, against the median of `runs` earlier runs.
    Slower { average: f64, low: f64, was_average: f64, was_low: f64, runs: usize },
}

/// A mod that came on, by its name, with its files that are on now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Suspect {
    pub name: String,
    pub files: Vec<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Finding {
    /// The newest run's number and end (a finding is answered by them).
    pub run: u32,
    pub ended: u64,
    pub happened: Happened,
    /// The newest first.
    pub suspects: Vec<Suspect>,
}

/// A mod made of several files (one installed from the library): its name,
/// its files' names and when it went in.
pub struct Group<'a> {
    pub name: &'a str,
    pub files: Vec<&'a str>,
    pub installed: u64,
}

fn has(list: &[String], name: &str) -> bool {
    list.iter().any(|m| m.eq_ignore_ascii_case(name))
}

/// The median of `values` (none for none).
pub fn median(values: &[f64]) -> Option<f64> {
    let mut v: Vec<f64> = values.iter().copied().filter(|x| x.is_finite()).collect();
    if v.is_empty() {
        return None;
    }
    v.sort_by(f64::total_cmp);
    let mid = v.len() / 2;
    Some(if v.len() % 2 == 1 { v[mid] } else { (v[mid - 1] + v[mid]) / 2.0 })
}

/// Whether a run with `average` and `low` ran clearly slower than runs
/// whose medians were `was_average` and `was_low`.
pub fn dropped(average: f64, low: f64, was_average: f64, was_low: f64) -> bool {
    fell(average, was_average, AVERAGE_DROP) || fell(low, was_low, LOW_DROP)
}

/// `now` is lower than `was` by `share` of it and by [`MIN_FPS`] or more.
fn fell(now: f64, was: f64, share: f64) -> bool {
    let by = was - now;
    now.is_finite() && was.is_finite() && was > 0.0 && by >= MIN_FPS && by >= share * was
}

/// A run whose figures say something about the mods: long enough, not
/// mostly compiles, not a timing run, its switches known.
fn telling(run: &Run) -> bool {
    run.seconds >= crate::autopilot::MIN_SECONDS
        && !run.compile_run()
        && !run.timing_run()
        && !run.switches.is_empty()
        && run.report.average_fps.is_finite()
        && run.report.average_fps > 0.0
}

/// The same switches, in any order.
fn same_switches(a: &Run, b: &Run) -> bool {
    let sorted = |r: &Run| {
        let mut s = r.switches.clone();
        s.sort();
        s
    };
    sorted(a) == sorted(b)
}

/// What Autopilot for mods finds in the newest run: `history` (oldest
/// first), the Runs page's `runs`, the mods on now (`on_now`), and the
/// mods made of several files (`groups`).
pub fn find(history: &[ModRun], runs: &[Run], on_now: &[String], groups: &[Group]) -> Option<Finding> {
    let (newest, earlier) = history.split_last()?;
    if newest.kept {
        return None;
    }
    // The runs since the mods came on (where each first shows), and what
    // happened.
    let (since, came_on, happened) = if newest.crashed {
        let at = earlier.iter().rposition(|r| !r.crashed)?;
        let before = &earlier[at];
        let came_on: Vec<String> = newest.mods.iter().filter(|m| !has(&before.mods, m)).cloned().collect();
        (&history[at + 1..], came_on, Happened::Crashed { seconds: newest.seconds })
    } else {
        let at = runs.iter().rposition(|r| r.number == newest.number)?;
        let run = &runs[at];
        if !telling(run) {
            return None;
        }
        let mods_of = |r: &Run| earlier.iter().rev().find(|h| h.number == r.number && !h.crashed).map(|h| &h.mods);
        let comparable: Vec<(&Run, &Vec<String>)> = runs[..at]
            .iter()
            .filter(|r| r.number != 0 && telling(r) && same_switches(r, run))
            .filter_map(|r| mods_of(r).map(|m| (r, m)))
            .collect();
        let (_, last_mods) = comparable.last()?;
        let came_on: Vec<String> = newest.mods.iter().filter(|m| !has(last_mods, m)).cloned().collect();
        let before: Vec<&(&Run, &Vec<String>)> =
            comparable.iter().filter(|(_, m)| !came_on.iter().any(|c| has(m, c))).collect();
        let before = &before[before.len().saturating_sub(BASELINE)..];
        let averages: Vec<f64> = before.iter().map(|(r, _)| r.report.average_fps).collect();
        let lows: Vec<f64> = before.iter().map(|(r, _)| r.report.low1_fps).collect();
        let (was_average, was_low) = (median(&averages)?, median(&lows)?);
        let (average, low) = (run.report.average_fps, run.report.low1_fps);
        if came_on.is_empty() || !dropped(average, low, was_average, was_low) {
            return None;
        }
        let last_before = before.last().map(|(r, _)| r.number)?;
        let from = history.iter().rposition(|h| h.number == last_before).map_or(0, |i| i + 1);
        (&history[from..], came_on, Happened::Slower { average, low, was_average, was_low, runs: before.len() })
    };
    let still_on: Vec<String> = came_on.into_iter().filter(|m| has(on_now, m)).collect();
    if still_on.is_empty() {
        return None;
    }
    // When each came on: the first of the runs since that had it.
    let first_seen = |name: &str| since.iter().position(|h| has(&h.mods, name)).unwrap_or(0);
    let mut suspects: Vec<(usize, u64, Suspect)> = Vec::new();
    let mut taken: Vec<String> = Vec::new();
    for m in &still_on {
        if has(&taken, m) {
            continue;
        }
        let group = groups.iter().find(|g| g.files.iter().any(|f| f.eq_ignore_ascii_case(m)));
        let (name, files, installed) = match group {
            Some(g) => {
                let files: Vec<String> = g.files.iter().filter(|f| has(on_now, f)).map(|f| (*f).to_owned()).collect();
                (g.name.to_owned(), files, g.installed)
            }
            None => (m.clone(), vec![m.clone()], 0),
        };
        taken.extend(files.iter().cloned());
        let seen = files.iter().map(|f| first_seen(f)).min().unwrap_or(0);
        suspects.push((seen, installed, Suspect { name, files }));
    }
    suspects.sort_by(|a, b| b.0.cmp(&a.0).then(b.1.cmp(&a.1)).then(a.2.name.cmp(&b.2.name)));
    Some(Finding {
        run: newest.number,
        ended: newest.ended,
        happened,
        suspects: suspects.into_iter().map(|(_, _, s)| s).collect(),
    })
}

/// The mods named as people read them: `A`, `A and B`, `A, B and C`.
pub fn names(suspects: &[Suspect]) -> String {
    let n: Vec<&str> = suspects.iter().map(|s| s.name.as_str()).collect();
    match n.as_slice() {
        [] => String::new(),
        [one] => (*one).to_owned(),
        [rest @ .., last] => format!("{} and {last}", rest.join(", ")),
    }
}

/// How far into the run: `in its first minute`, `12 min in`.
fn into(seconds: u64) -> String {
    if seconds < 60 { "in its first minute".to_owned() } else { format!("{} in", crate::fmt::play_time(seconds)) }
}

/// What happened in a few words, for a row: the figure that fell, and the
/// newest mod.
pub fn short(f: &Finding) -> String {
    let first = f.suspects.first().map_or("", |s| s.name.as_str());
    let others = match f.suspects.len() {
        0 | 1 => String::new(),
        n => format!(" and {} more", n - 1),
    };
    match f.happened {
        Happened::Crashed { seconds } => {
            format!("Crashed {}, after {first}{others} came on", into(seconds))
        }
        Happened::Slower { average, was_average, .. } if fell(average, was_average, AVERAGE_DROP) => {
            format!("{average:.0} fps on average, down from {was_average:.0}, since {first}{others} came on")
        }
        Happened::Slower { low, was_low, .. } => {
            format!("1% low of {low:.0} fps, down from {was_low:.0}, since {first}{others} came on")
        }
    }
}

/// What happened, in a sentence with the run's own figures.
pub fn what(f: &Finding) -> String {
    let mods = names(&f.suspects);
    let came = if f.suspects.len() == 1 { "came on" } else { "came on (the newest first)" };
    match f.happened {
        Happened::Crashed { seconds } => format!(
            "The last run crashed {}. Since the last run that did not crash, {mods} {came}.",
            into(seconds)
        ),
        Happened::Slower { average, low, was_average, was_low, runs } => format!(
            "The last run averaged {average:.1} fps with a 1% low of {low:.1}, against {was_average:.1} and {was_low:.1} \
             before ({} with the same settings). Since then, {mods} {came}.",
            if runs == 1 { "one run".to_owned() } else { format!("the median of {runs} runs") }
        ),
    }
}

// ------------------------------------------------------------- disk ---

/// Turns off the mods of `mods` named `files` (renamed to `.off`, as the
/// Mods page does): all of them or, when one cannot be, none (those done
/// are put back). Gives the files as they are now, for [`turn_back_on`].
pub fn turn_off(mods: &[ModEntry], files: &[String]) -> Result<Vec<ModEntry>, String> {
    let mut turned: Vec<ModEntry> = Vec::new();
    for file in files {
        let Some(entry) = modman::find(mods, file).filter(|e| e.enabled) else { continue };
        match modman::set_enabled(entry, false) {
            Ok(path) => turned.push(ModEntry { display: entry.display.clone(), path, enabled: false }),
            Err(e) => {
                let back = turn_back_on(&turned);
                let note = if back.is_err() { " Some files stayed off: turn them on in the list." } else { " Nothing was changed." };
                return Err(format!("{} could not be turned off ({e}).{note}", entry.display));
            }
        }
    }
    Ok(turned)
}

/// Undo of [`turn_off`]: the files back on (one turned on since in the
/// list is passed over).
pub fn turn_back_on(turned: &[ModEntry]) -> Result<(), String> {
    let mut failed = Vec::new();
    for entry in turned {
        let on = entry.path.with_file_name(&entry.display);
        if !entry.path.exists() && on.is_file() {
            continue;
        }
        if let Err(e) = modman::set_enabled(entry, true) {
            failed.push(format!("{} ({e})", entry.display));
        }
    }
    if failed.is_empty() { Ok(()) } else { Err(format!("Could not be turned back on: {}.", failed.join(", "))) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::run::FrameReport;

    fn h(number: u32, crashed: bool, mods: &[&str]) -> ModRun {
        ModRun {
            number,
            ended: 1_800_000_000 + u64::from(number) * 3_600,
            seconds: 1_200,
            crashed,
            mods: mods.iter().map(|m| (*m).to_owned()).collect(),
            kept: false,
        }
    }

    fn run(number: u32, average: f64, low: f64) -> Run {
        Run {
            number,
            ended: 1_800_000_000 + u64::from(number) * 3_600,
            seconds: 1_200,
            build: None,
            report: FrameReport {
                average_fps: average,
                p99_ms: 12.0,
                low1_fps: low,
                on_screen_fps: None,
                compiled: None,
                card_busy: None,
                card_at_limit: None,
                card_memory: None,
            },
            switches: vec![("frame_rate".into(), "144".into()), ("upscaler".into(), "fsr".into())],
        }
    }

    fn on(names: &[&str]) -> Vec<String> {
        names.iter().map(|n| (*n).to_owned()).collect()
    }

    #[test]
    fn a_run_keeps_its_line() {
        let r = ModRun { number: 7, ended: 1_799_000_000, seconds: 95, crashed: true, mods: on(&["a.asi", "Big Mod.dll"]), kept: false };
        assert_eq!(r.to_line(), "n=7|ended=1799000000|secs=95|end=crash|mods=a.asi/Big Mod.dll");
        assert_eq!(ModRun::parse_line(&r.to_line()), Some(r.clone()));
        let kept = ModRun { kept: true, ..r };
        assert_eq!(kept.to_line(), "n=7|ended=1799000000|secs=95|end=crash|mods=a.asi/Big Mod.dll|kept=1");
        assert_eq!(ModRun::parse_line(&kept.to_line()), Some(kept));
        let none = ModRun { number: 8, ended: 1, seconds: 0, crashed: false, mods: Vec::new(), kept: false };
        assert_eq!(ModRun::parse_line(&none.to_line()), Some(none));
        // What it cannot read is no run.
        assert_eq!(ModRun::parse_line("n=0|end=ok|mods="), None);
        assert_eq!(ModRun::parse_line("n=3|end=maybe|mods="), None);
        assert_eq!(ModRun::parse_line("n=3|end=ok"), None);
        assert_eq!(ModRun::parse_line("garbage"), None);
    }

    #[test]
    fn the_history_keeps_the_newest() {
        let mut hist = Vec::new();
        for n in 1..=20 {
            keep(&mut hist, h(n, false, &[]));
        }
        assert_eq!(hist.len(), KEPT);
        assert_eq!(hist.first().unwrap().number, 9);
        // The same run again replaces it.
        keep(&mut hist, h(20, true, &[]));
        assert_eq!(hist.len(), KEPT);
        assert!(hist.last().unwrap().crashed);
    }

    #[test]
    fn the_drop_thresholds() {
        // A tenth off the average, and at least 5 fps.
        assert!(dropped(90.0, 70.0, 100.0, 70.0));
        assert!(!dropped(90.1, 70.0, 100.0, 70.0));
        // Fifteen per cent off the 1% low.
        assert!(dropped(100.0, 59.5, 100.0, 70.0));
        assert!(!dropped(100.0, 60.0, 100.0, 70.0));
        // A large share but under 5 fps is no drop.
        assert!(!dropped(26.0, 20.0, 30.0, 20.0));
        assert!(!dropped(f64::NAN, 20.0, 30.0, 20.0));
        // Faster is never a drop.
        assert!(!dropped(140.0, 90.0, 100.0, 70.0));
        assert_eq!(median(&[3.0, 1.0, 2.0]), Some(2.0));
        assert_eq!(median(&[4.0, 1.0, 2.0, 3.0]), Some(2.5));
        assert_eq!(median(&[]), None);
    }

    #[test]
    fn a_crash_points_at_the_mods_that_came_on_since_the_last_good_run() {
        let hist = vec![h(1, false, &["base.asi"]), h(2, false, &["base.asi", "older.asi"]), h(3, true, &["base.asi", "older.asi", "new.dll"])];
        let f = find(&hist, &[], &on(&["base.asi", "older.asi", "new.dll"]), &[]).expect("found");
        assert_eq!(f.run, 3);
        assert_eq!(f.happened, Happened::Crashed { seconds: 1_200 });
        assert_eq!(f.suspects, vec![Suspect { name: "new.dll".into(), files: vec!["new.dll".into()] }]);
        assert_eq!(what(&f), "The last run crashed 20 min in. Since the last run that did not crash, new.dll came on.");
    }

    #[test]
    fn several_mods_are_listed_the_newest_first() {
        // a came on for run 2 (which crashed), b for run 3 (crashed too).
        let hist = vec![h(1, false, &[]), h(2, true, &["a.asi"]), h(3, true, &["a.asi", "b.asi"])];
        let f = find(&hist, &[], &on(&["a.asi", "b.asi"]), &[]).unwrap();
        let names: Vec<&str> = f.suspects.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(names, ["b.asi", "a.asi"]);
        assert_eq!(super::names(&f.suspects), "b.asi and a.asi");
    }

    #[test]
    fn nothing_without_a_good_run_before_or_a_mod_still_on() {
        // No run before that ended well: nothing to compare with.
        assert_eq!(find(&[h(1, true, &["a.asi"])], &[], &on(&["a.asi"]), &[]), None);
        // The mod is already off (the trial turned it off, or the player).
        let hist = vec![h(1, false, &[]), h(2, true, &["a.asi"])];
        assert_eq!(find(&hist, &[], &on(&[]), &[]), None);
        // A crash with no mod changed since: not about mods.
        let hist = vec![h(1, false, &["a.asi"]), h(2, true, &["a.asi"])];
        assert_eq!(find(&hist, &[], &on(&["a.asi"]), &[]), None);
        // The newest run ended well: nothing.
        let hist = vec![h(1, false, &[]), h(2, true, &["a.asi"]), h(3, false, &["a.asi"])];
        assert_eq!(find(&hist, &[], &on(&["a.asi"]), &[]), None);
        assert_eq!(find(&[], &[], &[], &[]), None);
    }

    #[test]
    fn a_library_mods_files_go_together_under_its_name() {
        let hist = vec![h(1, false, &[]), h(2, true, &["Hook.dll", "Menu.asi"])];
        let groups = [Group { name: "Fancy Menu", files: vec!["menu.asi", "hook.dll", "gone.asi"], installed: 5 }];
        let f = find(&hist, &[], &on(&["Hook.dll", "Menu.asi"]), &groups).unwrap();
        assert_eq!(f.suspects, vec![Suspect { name: "Fancy Menu".into(), files: vec!["menu.asi".into(), "hook.dll".into()] }]);
    }

    #[test]
    fn slower_is_against_the_median_of_comparable_runs_before_the_mod() {
        let hist = vec![h(1, false, &[]), h(2, false, &[]), h(3, false, &[]), h(4, false, &["fx.asi"])];
        let runs = vec![run(1, 120.0, 80.0), run(2, 130.0, 85.0), run(3, 125.0, 90.0), run(4, 100.0, 70.0)];
        let f = find(&hist, &runs, &on(&["fx.asi"]), &[]).expect("slower");
        assert_eq!(
            f.happened,
            Happened::Slower { average: 100.0, low: 70.0, was_average: 125.0, was_low: 85.0, runs: 3 }
        );
        assert_eq!(
            what(&f),
            "The last run averaged 100.0 fps with a 1% low of 70.0, against 125.0 and 85.0 before (the median of 3 runs \
             with the same settings). Since then, fx.asi came on."
        );
        // Within the noise: nothing.
        let runs = vec![run(1, 120.0, 80.0), run(2, 130.0, 85.0), run(3, 125.0, 90.0), run(4, 118.0, 80.0)];
        assert_eq!(find(&hist, &runs, &on(&["fx.asi"]), &[]), None);
    }

    #[test]
    fn only_comparable_runs_count() {
        let hist = vec![h(1, false, &[]), h(2, false, &[]), h(3, false, &["fx.asi"])];
        let mut other = run(1, 200.0, 150.0);
        other.switches = vec![("frame_rate".into(), "uncap".into())];
        let mut short = run(2, 200.0, 150.0);
        short.seconds = 60;
        // Different settings and a short run: no earlier run to compare with.
        let runs = vec![other, short, run(3, 100.0, 70.0)];
        assert_eq!(find(&hist, &runs, &on(&["fx.asi"]), &[]), None);
        // A run that mostly compiled shaders says nothing either.
        let mut compiling = run(3, 60.0, 20.0);
        compiling.report.compiled = Some(crate::run::COMPILE_RUN);
        let runs = vec![run(1, 120.0, 80.0), run(2, 120.0, 80.0), compiling];
        assert_eq!(find(&hist, &runs, &on(&["fx.asi"]), &[]), None);
        // Switches kept in another order are the same settings.
        let mut swapped = run(3, 90.0, 60.0);
        swapped.switches.reverse();
        let runs = vec![run(1, 120.0, 80.0), run(2, 120.0, 80.0), swapped];
        assert!(find(&hist, &runs, &on(&["fx.asi"]), &[]).is_some());
    }

    fn scan(dir: &std::path::Path) -> Vec<ModEntry> {
        modman::collect(&modman::listings(&[dir.to_path_buf()]))
    }

    #[test]
    fn turning_off_renames_to_off_and_undo_puts_them_back() {
        let dir = std::env::temp_dir().join(format!("larpcity-modwatch-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        for f in ["menu.asi", "Hook.dll", "other.asi"] {
            std::fs::write(dir.join(f), f).unwrap();
        }
        let turned = turn_off(&scan(&dir), &on(&["menu.asi", "hook.dll"])).unwrap();
        assert_eq!(turned.len(), 2);
        assert!(dir.join("menu.asi.off").is_file() && dir.join("Hook.dll.off").is_file());
        assert!(dir.join("other.asi").is_file(), "only the named ones");
        assert!(scan(&dir).iter().filter(|m| m.enabled).all(|m| m.display == "other.asi"));
        // A file already off is passed over.
        assert_eq!(turn_off(&scan(&dir), &on(&["menu.asi"])).unwrap(), Vec::new());
        // One turned back on in the list meanwhile is passed over.
        modman::set_enabled(&turned[1], true).unwrap();
        turn_back_on(&turned).unwrap();
        assert_eq!(std::fs::read(dir.join("menu.asi")).unwrap(), b"menu.asi");
        assert!(dir.join("Hook.dll").is_file() && !dir.join("Hook.dll.off").exists());
        // One gone since: said, by its name.
        let again = turn_off(&scan(&dir), &on(&["menu.asi"])).unwrap();
        std::fs::remove_file(dir.join("menu.asi.off")).unwrap();
        let e = turn_back_on(&again).unwrap_err();
        assert!(e.contains("menu.asi"), "{e}");
        std::fs::write(dir.join("menu.asi"), "menu.asi").unwrap();
        // One that cannot be turned off: none are (the first is put back).
        std::fs::write(dir.join("other.asi.off"), "a different file").unwrap();
        let e = turn_off(&scan(&dir), &on(&["menu.asi", "other.asi"])).unwrap_err();
        assert!(e.contains("other.asi") && e.contains("Nothing was changed"), "{e}");
        assert!(dir.join("menu.asi").is_file() && !dir.join("menu.asi.off").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn slower_with_no_mod_change_is_not_about_mods() {
        let hist = vec![h(1, false, &["fx.asi"]), h(2, false, &["fx.asi"]), h(3, false, &["fx.asi"])];
        let runs = vec![run(1, 120.0, 80.0), run(2, 120.0, 80.0), run(3, 60.0, 30.0)];
        assert_eq!(find(&hist, &runs, &on(&["fx.asi"]), &[]), None);
    }

    #[test]
    fn a_run_the_player_kept_the_mods_on_for_names_nothing_again() {
        let mut hist = vec![h(1, false, &[]), h(2, true, &["a.asi"])];
        assert!(find(&hist, &[], &on(&["a.asi"]), &[]).is_some());
        hist[1].kept = true;
        assert_eq!(find(&hist, &[], &on(&["a.asi"]), &[]), None);
        // The next run is asked about afresh.
        hist.push(h(3, true, &["a.asi", "b.asi"]));
        let f = find(&hist, &[], &on(&["a.asi", "b.asi"]), &[]).unwrap();
        assert_eq!(f.run, 3);
    }

    #[test]
    fn the_rows_words_name_the_figure_that_fell() {
        let hist = vec![h(1, false, &[]), h(2, false, &[]), h(3, false, &["fx.asi"])];
        // The average fell.
        let runs = vec![run(1, 120.0, 80.0), run(2, 120.0, 80.0), run(3, 100.0, 78.0)];
        let f = find(&hist, &runs, &on(&["fx.asi"]), &[]).unwrap();
        assert_eq!(short(&f), "100 fps on average, down from 120, since fx.asi came on");
        // Only the 1% low fell (an average 4% lower is noise).
        let runs = vec![run(1, 120.0, 80.0), run(2, 120.0, 80.0), run(3, 115.0, 60.0)];
        let f = find(&hist, &runs, &on(&["fx.asi"]), &[]).unwrap();
        assert_eq!(short(&f), "1% low of 60 fps, down from 80, since fx.asi came on");
        // A crash in its first minute, two mods.
        let mut hist = vec![h(1, false, &[]), h(2, true, &["a.asi", "b.asi"])];
        hist[1].seconds = 40;
        let f = find(&hist, &[], &on(&["a.asi", "b.asi"]), &[]).unwrap();
        assert_eq!(short(&f), "Crashed in its first minute, after a.asi and 1 more came on");
        assert!(what(&f).starts_with("The last run crashed in its first minute."), "{}", what(&f));
    }
}
