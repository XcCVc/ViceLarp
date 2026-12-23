//! What each setting costs on this PC, learned from its own runs (kept;
//! the Runs page's card that showed it is gone). Each
//! run kept is set beside every earlier kept run that differs from it in
//! one setting only, and the change in frame rate between the two is put
//! down against that setting's change. The ledger is kept in
//! `launcher.ini` (`cost=` lines under `[runs]`), so it goes on learning
//! after the runs themselves have dropped off the Runs page.
//!
//! A pair counts only when both runs are fair: played at least
//! [`MIN_SECONDS`], not compiling most of the time, not a timing run, not
//! held at the frame-rate cap, with the same cap. Where in the city each
//! run was played differs, so one pair is a hint; each entry gives the
//! geometric mean over its pairs and how many there were.

use crate::runs::{self, Run};

/// A run shorter than this says too little about a setting.
pub const MIN_SECONDS: u64 = 120;
/// Entries kept; past this the one with the fewest pairs, then the oldest, goes.
pub const KEPT: usize = 40;
/// An average this close to its cap was held by the cap, not the setting.
const AT_CAP: f64 = 0.95;

/// Switches that follow another one and never change on their own.
const FOLLOWS: &[&str] = &[crate::fgtruth::RUNS_KEY];
/// Switches whose figure is the frames that reach the screen.
const ON_SCREEN: &[&str] = &["frame_generation", "frame_generator"];

/// One setting's change, and what it did on this PC.
#[derive(Clone, Debug, PartialEq)]
pub struct Learned {
    /// The switch's key (`runs::SWITCHES`).
    pub key: String,
    /// Its two values, the lower in text order first.
    pub from: String,
    pub to: String,
    pub pairs: u32,
    /// Sums over the pairs of ln(`to`'s figure / `from`'s): the average
    /// frame rate (on screen, for frame generation) and the 1% low.
    fps: f64,
    low: f64,
    /// When it last learned, in seconds since 1970.
    pub last: u64,
}

impl Learned {
    #[cfg(test)]
    fn mean(sum: f64, pairs: u32) -> f64 {
        (sum / f64::from(pairs.max(1))).exp() - 1.0
    }

    /// From `from` to `to`: the frame rate's change, as a share (read by
    /// the tests; nothing on screen shows it now).
    #[cfg(test)]
    pub fn fps_change(&self) -> f64 {
        Self::mean(self.fps, self.pairs)
    }

    /// As `launcher.ini` keeps it: `key|from|to|pairs|fps|low|last`.
    pub fn to_line(&self) -> String {
        format!(
            "{}|{}|{}|{}|{:.6}|{:.6}|{}",
            self.key, self.from, self.to, self.pairs, self.fps, self.low, self.last
        )
    }

    /// One from its line; none for one this launcher cannot use.
    pub fn parse_line(line: &str) -> Option<Learned> {
        let parts: Vec<&str> = line.split('|').map(str::trim).collect();
        let [key, from, to, pairs, fps, low, last] = parts[..] else {
            return None;
        };
        let sum = |v: &str| v.parse::<f64>().ok().filter(|v| v.is_finite() && v.abs() < 1e6);
        let known = runs::SWITCHES.iter().any(|s| s.key == key) && !FOLLOWS.contains(&key);
        let pairs = pairs.parse::<u32>().ok().filter(|&n| n > 0)?;
        (known && !from.is_empty() && !to.is_empty() && from < to).then_some(())?;
        Some(Learned {
            key: key.to_owned(),
            from: from.to_owned(),
            to: to.to_owned(),
            pairs,
            fps: sum(fps)?,
            low: sum(low)?,
            last: last.parse().unwrap_or(0),
        })
    }
}

/// The run's frame-rate cap: none uncapped (or not known).
fn cap(run: &Run) -> Option<f64> {
    match run.switch("frame_rate")? {
        "uncap" | "0" => None,
        // The title's own 60 a second.
        "default" => Some(60.0),
        v => v.parse::<f64>().ok().filter(|c| *c > 0.0),
    }
}

/// Whether `run` says something about its settings.
pub fn fair(run: &Run) -> bool {
    let r = &run.report;
    run.seconds >= MIN_SECONDS
        && !run.compile_run()
        && !run.timing_run()
        && !run.switches.is_empty()
        && r.average_fps > 0.0
        && r.low1_fps > 0.0
        && !cap(run).is_some_and(|c| r.average_fps >= c * AT_CAP)
}

/// The one setting `new` differs from `old` in, with its old and new
/// values; none when they differ in more, in none, in the cap, or one
/// of them did not keep a switch.
fn one_change(new: &Run, old: &Run) -> Option<(&'static str, String, String)> {
    let mut found = None;
    for s in runs::SWITCHES.iter().filter(|s| !FOLLOWS.contains(&s.key)) {
        let (now, before) = (new.switch(s.key)?, old.switch(s.key)?);
        if now == before {
            continue;
        }
        if found.is_some() || s.key == "frame_rate" {
            return None;
        }
        found = Some((s.key, before.to_owned(), now.to_owned()));
    }
    found
}

fn figure(run: &Run, key: &str) -> f64 {
    let r = &run.report;
    if ON_SCREEN.contains(&key) { r.on_screen_fps.unwrap_or(r.average_fps) } else { r.average_fps }
}

/// `new`, about to be kept, set beside each of `earlier`: what it teaches
/// goes into `ledger`, stamped `now`.
pub fn learn(ledger: &mut Vec<Learned>, earlier: &[Run], new: &Run, now: u64) {
    if !fair(new) {
        return;
    }
    for old in earlier.iter().filter(|r| fair(r)) {
        let Some((key, before, after)) = one_change(new, old) else {
            continue;
        };
        let fps = (figure(new, key) / figure(old, key)).ln();
        let low = (new.report.low1_fps / old.report.low1_fps).ln();
        if !(fps.is_finite() && low.is_finite()) {
            continue;
        }
        // One entry for a change either way round.
        let (from, to, sign) = if before < after { (before, after, 1.0) } else { (after, before, -1.0) };
        match ledger.iter_mut().find(|e| e.key == key && e.from == from && e.to == to) {
            Some(e) => {
                e.pairs = e.pairs.saturating_add(1);
                e.fps += sign * fps;
                e.low += sign * low;
                e.last = now;
            }
            None => ledger.push(Learned {
                key: key.to_owned(),
                from,
                to,
                pairs: 1,
                fps: sign * fps,
                low: sign * low,
                last: now,
            }),
        }
    }
    while ledger.len() > KEPT {
        let Some(i) = (0..ledger.len()).min_by_key(|&i| (ledger[i].pairs, ledger[i].last)) else {
            break;
        };
        ledger.remove(i);
    }
}

/// What the kept runs teach, oldest first: the ledger a launcher that kept
/// none yet starts from.
pub fn from_runs(kept: &[Run]) -> Vec<Learned> {
    let mut ledger = Vec::new();
    for i in 1..kept.len() {
        learn(&mut ledger, &kept[..i], &kept[i], kept[i].ended);
    }
    ledger
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::run::FrameReport;

    fn run(fps: f64, low: f64, secs: u64, switches: &[(&str, &str)]) -> Run {
        // Every switch, as a kept run has them.
        let mut all: Vec<(String, String)> = runs::SWITCHES.iter().map(|s| (s.key.to_owned(), "default".to_owned())).collect();
        let base = [("frame_rate", "uncap"), ("upscaler_scale", "quality"), ("ray_tracing", "on"), ("frame_generation", "off"), ("card_times", "off")];
        for (k, v) in base.iter().chain(switches) {
            match all.iter_mut().find(|(key, _)| key == k) {
                Some(e) => e.1 = (*v).to_owned(),
                None => all.push(((*k).to_owned(), (*v).to_owned())),
            }
        }
        Run {
            number: 1,
            ended: 1_800_000_000,
            seconds: secs,
            build: None,
            report: FrameReport {
                average_fps: fps,
                p99_ms: 20.0,
                low1_fps: low,
                on_screen_fps: None,
                compiled: Some(10),
                card_busy: None,
                card_at_limit: None,
                card_memory: None,
            },
            switches: all,
        }
    }

    #[test]
    fn one_setting_changed_is_learned_either_way_round_and_shown_the_faster_way() {
        let a = run(100.0, 60.0, 600, &[]);
        let b = run(125.0, 72.0, 600, &[("upscaler_scale", "performance")]);
        let mut ledger = Vec::new();
        learn(&mut ledger, std::slice::from_ref(&a), &b, 5);
        assert_eq!(ledger.len(), 1);
        let e = &ledger[0];
        assert_eq!((e.key.as_str(), e.from.as_str(), e.to.as_str(), e.pairs), ("upscaler_scale", "performance", "quality", 1));
        assert!((e.fps_change() + 0.2).abs() < 1e-9, "performance to quality: 20 % fewer frames");
        // Back again: the same entry, a second pair.
        let c = run(98.0, 59.0, 600, &[]);
        learn(&mut ledger, std::slice::from_ref(&b), &c, 9);
        assert_eq!((ledger.len(), ledger[0].pairs, ledger[0].last), (1, 2, 9));
        // Quality to performance: about a fifth more frames (two pairs).
        let change = ledger[0].fps_change();
        assert!((-0.25..-0.15).contains(&change), "{change}");
        // Kept and read back as it was.
        let back = Learned::parse_line(&ledger[0].to_line()).unwrap();
        assert_eq!(back.pairs, 2);
        assert!((back.fps_change() - ledger[0].fps_change()).abs() < 1e-5);
    }

    #[test]
    fn unfair_runs_and_more_than_one_change_teach_nothing() {
        let a = run(100.0, 60.0, 600, &[]);
        let mut ledger = Vec::new();
        // Two settings changed.
        learn(&mut ledger, std::slice::from_ref(&a), &run(130.0, 70.0, 600, &[("upscaler_scale", "performance"), ("ray_tracing", "off")]), 1);
        // A short run, a compiling run, a timing run.
        learn(&mut ledger, std::slice::from_ref(&a), &run(130.0, 70.0, 60, &[("ray_tracing", "off")]), 1);
        let mut compiling = run(130.0, 70.0, 600, &[("ray_tracing", "off")]);
        compiling.report.compiled = Some(5_000);
        learn(&mut ledger, std::slice::from_ref(&a), &compiling, 1);
        learn(&mut ledger, std::slice::from_ref(&a), &run(130.0, 70.0, 600, &[("ray_tracing", "off"), ("card_times", "on")]), 1);
        // Held at its cap: 59 of 60.
        let capped = run(59.0, 50.0, 600, &[("frame_rate", "60"), ("ray_tracing", "off")]);
        learn(&mut ledger, std::slice::from_ref(&run(40.0, 30.0, 600, &[("frame_rate", "60")])), &capped, 1);
        // The cap itself changed; no switches kept.
        learn(&mut ledger, std::slice::from_ref(&a), &run(130.0, 70.0, 600, &[("frame_rate", "144")]), 1);
        let mut bare = run(130.0, 70.0, 600, &[]);
        bare.switches.clear();
        learn(&mut ledger, std::slice::from_ref(&a), &bare, 1);
        assert!(ledger.is_empty(), "{ledger:?}");
        // The same pair fair: learned.
        learn(&mut ledger, std::slice::from_ref(&a), &run(130.0, 70.0, 600, &[("ray_tracing", "off")]), 1);
        assert_eq!(ledger.len(), 1);
    }

    #[test]
    fn frame_generation_counts_frames_on_screen() {
        let off = run(90.0, 60.0, 600, &[]);
        let mut on = run(80.0, 55.0, 600, &[("frame_generation", "2x")]);
        on.report.on_screen_fps = Some(160.0);
        let mut ledger = Vec::new();
        learn(&mut ledger, std::slice::from_ref(&off), &on, 1);
        let e = &ledger[0];
        assert_eq!((e.from.as_str(), e.to.as_str()), ("2x", "off"));
        assert!((e.fps_change() - (90.0 / 160.0 - 1.0)).abs() < 1e-9, "{e:?}");
    }

    #[test]
    fn the_ledger_is_seeded_from_the_kept_runs_and_stays_small() {
        let runs = vec![
            run(100.0, 60.0, 600, &[]),
            run(120.0, 70.0, 600, &[("ray_tracing", "off")]),
            run(101.0, 61.0, 600, &[]),
        ];
        let ledger = from_runs(&runs);
        assert_eq!(ledger.len(), 1);
        assert_eq!(ledger[0].pairs, 2, "1-2 and 2-3; 1-3 changed nothing");
        let mut big: Vec<Learned> = (0..KEPT as u64 + 5)
            .map(|i| Learned { key: "ray_tracing".into(), from: format!("a{i:02}"), to: "z".into(), pairs: 1 + (i % 3) as u32, fps: 0.1, low: 0.0, last: i })
            .collect();
        let a = run(100.0, 60.0, 600, &[]);
        learn(&mut big, std::slice::from_ref(&a), &run(110.0, 60.0, 600, &[("ray_tracing", "off")]), 999);
        assert_eq!(big.len(), KEPT);
        assert!(big.iter().any(|e| e.from == "off" && e.last == 999), "the newest stays");
    }

    #[test]
    fn the_ledger_is_kept_in_launcher_ini() {
        let mut settings = crate::config::Settings::default();
        let a = run(100.0, 60.0, 600, &[]);
        learn(&mut settings.costs, std::slice::from_ref(&a), &run(120.0, 66.0, 600, &[("ray_tracing", "off")]), 7);
        let text = settings.to_ini();
        assert!(text.contains("\n[runs]\ncost=ray_tracing|off|on|1|"), "{text}");
        let back = crate::config::Settings::parse(&text);
        assert_eq!(back.costs.len(), 1);
        assert!((back.costs[0].fps_change() - settings.costs[0].fps_change()).abs() < 1e-5);
        assert!(back.unknown.is_empty(), "{:?}", back.unknown);
    }

    #[test]
    fn a_line_that_does_not_read_is_left_out() {
        for line in ["", "x|a|b|1|0|0|0", "ray_tracing|on|off|1|0|0|0", "ray_tracing|off|on|0|0|0|0", "ray_tracing|off|on|1|nan|0|0", "ray_tracing|off|on|1|0|0"] {
            assert!(Learned::parse_line(line).is_none(), "{line}");
        }
        assert!(Learned::parse_line("ray_tracing|off|on|2|-0.4|-0.2|7").is_some());
    }
}
