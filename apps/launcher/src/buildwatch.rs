//! Whether an update made the game slower or faster on this PC, from the
//! player's own kept runs: the newest build's beside the runs from before
//! it. It only says so, on the Runs page and under Play's last run; it
//! changes nothing and downloads nothing.
//!
//! Each kept run carries the build it was played on
//! (`crate::runs::Run::build`); one without it is from before runs carried
//! one, so from an earlier build. Counted are only runs that can be set
//! beside each other: long enough ([`MIN_SECONDS`]), no compile or timing
//! run, the same switches as the newest build's newest run and, where both
//! are known, the same mods. Each side needs [`EACH`] of them.
//!
//! Slower (or faster) takes both: the medians apart by more than runs of
//! one build differ (`crate::modwatch`'s shares), and every run of one side
//! past every run of the other. A single odd run says nothing.

use crate::advice::{Advice, Tone};
use crate::autopilot::MIN_SECONDS;
use crate::modwatch::{AVERAGE_DROP, LOW_DROP, MIN_FPS, ModRun};
use crate::runs::Run;

/// Runs each side needs before anything is said.
pub const EACH: usize = 2;

/// How the newest build runs beside the one before.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Judged {
    Slower,
    Faster,
    /// Neither figure is past what runs of one build differ by.
    Even,
    /// One figure up, the other down.
    Traded,
}

/// The two sides, by their medians.
#[derive(Clone, Debug, PartialEq)]
pub struct Beside {
    pub build: String,
    /// The build before, where its runs carry one.
    pub before: Option<String>,
    /// Runs counted, the newest build's first.
    pub counted: (usize, usize),
    pub average: (f64, f64),
    pub low: (f64, f64),
    pub judged: Judged,
}

fn median(mut values: Vec<f64>) -> f64 {
    values.sort_by(f64::total_cmp);
    let n = values.len();
    match n {
        0 => 0.0,
        _ if n % 2 == 1 => values[n / 2],
        _ => (values[n / 2 - 1] + values[n / 2]) / 2.0,
    }
}

/// Which way `new` went from `old`: past `share` of the old median and
/// [`MIN_FPS`], with no run of one side among the other's.
fn way(new: &[f64], old: &[f64], share: f64) -> std::cmp::Ordering {
    use std::cmp::Ordering::{Equal, Greater, Less};
    let (n, o) = (median(new.to_vec()), median(old.to_vec()));
    let most = |v: &[f64]| v.iter().copied().fold(f64::MIN, f64::max);
    let least = |v: &[f64]| v.iter().copied().fold(f64::MAX, f64::min);
    if (n - o).abs() < MIN_FPS.max(share * o) {
        Equal
    } else if most(new) < least(old) {
        Less
    } else if least(new) > most(old) {
        Greater
    } else {
        Equal
    }
}

/// The newest build's runs beside the runs from before it; none until both
/// sides have [`EACH`] that can be compared.
pub fn beside(kept: &[Run], mods: &[ModRun]) -> Option<Beside> {
    let build = kept.last()?.build.as_deref()?;
    let whole = |r: &Run| r.seconds >= MIN_SECONDS && !r.compile_run() && !r.timing_run() && !r.switches.is_empty();
    let reference = kept.iter().rev().take_while(|r| r.build.as_deref() == Some(build)).find(|r| whole(r))?;
    let mods_of = |r: &Run| mods.iter().find(|m| r.number > 0 && m.number == r.number).map(|m| &m.mods);
    let fair = |r: &&Run| {
        whole(r)
            // A switch one of the two does not know came with an update.
            && reference.switches.iter().all(|(key, value)| r.switch(key).is_none_or(|v| v == value))
            && match (mods_of(reference), mods_of(r)) {
                (Some(a), Some(b)) => a.len() == b.len() && a.iter().all(|m| b.contains(m)),
                _ => true,
            }
    };
    // The newest build's runs are the last ones; the build before is the
    // one of the run just before them, and only its runs count.
    let first = kept.iter().rposition(|r| r.build.as_deref() != Some(build)).map(|i| i + 1)?;
    let before = kept[first - 1].build.clone();
    let new: Vec<&Run> = kept[first..].iter().filter(fair).collect();
    let old: Vec<&Run> = kept[..first].iter().rev().take_while(|r| r.build == before).filter(fair).collect();
    if new.len() < EACH || old.len() < EACH {
        return None;
    }
    let of = |runs: &[&Run], figure: fn(&Run) -> f64| runs.iter().map(|r| figure(r)).collect::<Vec<f64>>();
    let (new_avg, old_avg) = (of(&new, |r| r.report.average_fps), of(&old, |r| r.report.average_fps));
    let (new_low, old_low) = (of(&new, |r| r.report.low1_fps), of(&old, |r| r.report.low1_fps));
    let ways = [way(&new_avg, &old_avg, AVERAGE_DROP), way(&new_low, &old_low, LOW_DROP)];
    let (up, down) = (ways.iter().any(|w| w.is_gt()), ways.iter().any(|w| w.is_lt()));
    Some(Beside {
        build: build.to_owned(),
        before,
        counted: (new.len(), old.len()),
        average: (median(new_avg), median(old_avg)),
        low: (median(new_low), median(old_low)),
        judged: match (up, down) {
            (true, true) => Judged::Traded,
            (true, false) => Judged::Faster,
            (false, true) => Judged::Slower,
            (false, false) => Judged::Even,
        },
    })
}

impl Beside {
    /// The line for "What to try next": the figures both ways, short enough
    /// for its row.
    pub fn advice(&self) -> Advice {
        let (tone, title, rest) = match self.judged {
            Judged::Slower => (
                Tone::Worse,
                format!("Build {} runs slower here than {}", self.build, self.earlier()),
                " Still so in the same place? Tools, Updates, Go back.",
            ),
            Judged::Faster => (Tone::Better, format!("Build {} runs faster here than {}", self.build, self.earlier()), ""),
            Judged::Even => (
                Tone::Calm,
                format!("Build {} runs like {}", self.build, self.earlier()),
                " Runs of one build differ by as much.",
            ),
            Judged::Traded => (
                Tone::Note,
                format!("Build {} traded one figure for the other", self.build),
                " A few more runs tell.",
            ),
        };
        let why = format!(
            "Average {:.0} fps, was {:.0}. 1% low {:.0}, was {:.0}. {} runs against {}, same settings.{rest}",
            self.average.0, self.average.1, self.low.0, self.low.1, self.counted.0, self.counted.1
        );
        Advice { tone, title, why, apply: None }
    }

    fn earlier(&self) -> String {
        self.before.as_ref().map_or_else(|| "the one before".to_owned(), |b| format!("build {b}"))
    }
}

/// `items` with the word on the build: first when it is slower (and then no
/// "Nothing to change" beside it), else last.
pub fn told(mut items: Vec<Advice>, kept: &[Run], mods: &[ModRun]) -> Vec<Advice> {
    if let Some(b) = beside(kept, mods) {
        if b.judged == Judged::Slower {
            items.retain(|i| i.tone != Tone::Calm);
            items.insert(0, b.advice());
        } else {
            items.push(b.advice());
        }
    }
    items
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::run::FrameReport;

    fn run(number: u32, build: Option<&str>, average: f64, low: f64) -> Run {
        Run {
            number,
            ended: 1_800_000_000 + u64::from(number) * 3_600,
            seconds: 1_200,
            build: build.map(str::to_owned),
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

    const OLD: Option<&str> = Some("aaaaaaaa");
    const NEW: Option<&str> = Some("bbbbbbbb");

    fn judged(kept: &[Run]) -> Option<Judged> {
        beside(kept, &[]).map(|b| b.judged)
    }

    #[test]
    fn a_clearly_slower_build_is_said_first_with_its_own_figures() {
        let kept = [run(1, OLD, 120.0, 90.0), run(2, OLD, 118.0, 86.0), run(3, NEW, 100.0, 60.0), run(4, NEW, 102.0, 64.0)];
        let b = beside(&kept, &[]).unwrap();
        assert_eq!((b.judged, b.counted, b.average, b.low), (Judged::Slower, (2, 2), (101.0, 119.0), (62.0, 88.0)));
        assert_eq!(b.before.as_deref(), OLD);
        let line = |tone: Tone| Advice { tone, title: "A line".into(), why: String::new(), apply: None };
        let items = told(vec![line(Tone::Try), line(Tone::Calm)], &kept, &[]);
        let tones: Vec<Tone> = items.iter().map(|i| i.tone).collect();
        assert_eq!(tones, [Tone::Worse, Tone::Try], "nothing calm beside it");
        for word in ["bbbbbbbb", "101", "119", "62", "88", "aaaaaaaa", "Go back"] {
            assert!(format!("{} {}", items[0].title, items[0].why).contains(word), "{word}");
        }
        // It offers no setting: the word is all it does.
        assert_eq!(items[0].apply, None);
        // Said last when nothing is wrong.
        let kept = [run(1, OLD, 100.0, 60.0), run(2, OLD, 101.0, 61.0), run(3, NEW, 101.0, 60.0), run(4, NEW, 99.0, 62.0)];
        let items = told(vec![line(Tone::Calm)], &kept, &[]);
        assert_eq!((items[1].tone, judged(&kept)), (Tone::Calm, Some(Judged::Even)));
    }

    #[test]
    fn one_odd_run_or_a_small_change_says_nothing_bad() {
        // One bad run among good ones: the sides overlap.
        let kept = [run(1, OLD, 120.0, 90.0), run(2, OLD, 80.0, 50.0), run(3, NEW, 82.0, 52.0), run(4, NEW, 84.0, 55.0)];
        assert_eq!(judged(&kept), Some(Judged::Even));
        // Apart, but by what runs differ by.
        let kept = [run(1, OLD, 100.0, 70.0), run(2, OLD, 101.0, 71.0), run(3, NEW, 95.0, 64.0), run(4, NEW, 96.0, 65.0)];
        assert_eq!(judged(&kept), Some(Judged::Even));
        // A large share of a few frames.
        let kept = [run(1, OLD, 30.0, 20.0), run(2, OLD, 31.0, 21.0), run(3, NEW, 26.5, 17.0), run(4, NEW, 26.0, 17.0)];
        assert_eq!(judged(&kept), Some(Judged::Even));
        // Up in one, down in the other.
        let kept = [run(1, OLD, 100.0, 80.0), run(2, OLD, 101.0, 81.0), run(3, NEW, 120.0, 60.0), run(4, NEW, 121.0, 61.0)];
        assert_eq!(judged(&kept), Some(Judged::Traded));
        let kept = [run(1, OLD, 100.0, 60.0), run(2, OLD, 101.0, 61.0), run(3, NEW, 120.0, 75.0), run(4, NEW, 121.0, 76.0)];
        assert_eq!(judged(&kept), Some(Judged::Faster));
    }

    #[test]
    fn it_waits_for_two_fair_runs_of_each() {
        let olds = [run(1, OLD, 120.0, 90.0), run(2, OLD, 118.0, 86.0)];
        let with = |more: &[Run]| [&olds[..], more].concat();
        assert_eq!(judged(&[]), None);
        assert_eq!(judged(&olds), None, "one build only");
        assert_eq!(judged(&with(&[run(3, NEW, 100.0, 60.0)])), None);
        // Too short, compiling, timed or with other settings: not counted.
        let slow = |f: &dyn Fn(&mut Run)| {
            let mut r = run(4, NEW, 101.0, 61.0);
            f(&mut r);
            with(&[run(3, NEW, 100.0, 60.0), r])
        };
        assert_eq!(judged(&slow(&|_| {})), Some(Judged::Slower));
        assert_eq!(judged(&slow(&|r| r.seconds = MIN_SECONDS - 1)), None);
        assert_eq!(judged(&slow(&|r| r.report.compiled = Some(crate::run::COMPILE_RUN))), None);
        assert_eq!(judged(&slow(&|r| r.switches.push(("card_times".into(), "on".into())))), None);
        assert_eq!(judged(&slow(&|r| r.switches[1].1 = "off".into())), None);
        assert_eq!(judged(&slow(&|r| r.switches.clear())), None);
        // A local build has no name: nothing to say of it.
        assert_eq!(judged(&with(&[run(3, None, 50.0, 20.0), run(4, None, 50.0, 20.0)])), None);
    }

    #[test]
    fn runs_from_before_builds_were_kept_are_the_build_before() {
        let kept = [run(1, None, 120.0, 90.0), run(2, None, 118.0, 86.0), run(3, NEW, 100.0, 60.0), run(4, NEW, 102.0, 64.0)];
        let b = beside(&kept, &[]).unwrap();
        assert_eq!((b.judged, b.before.clone()), (Judged::Slower, None));
        assert!(b.advice().title.contains("the one before"), "{}", b.advice().title);
        // Two builds back is not the build before.
        let kept = [run(1, None, 120.0, 90.0), run(2, None, 118.0, 86.0), run(3, OLD, 90.0, 60.0), run(4, NEW, 100.0, 60.0), run(5, NEW, 102.0, 64.0)];
        assert_eq!(judged(&kept), None);
    }

    #[test]
    fn a_mod_that_came_on_with_the_update_is_not_the_builds_doing() {
        let kept = [run(1, OLD, 120.0, 90.0), run(2, OLD, 118.0, 86.0), run(3, NEW, 100.0, 60.0), run(4, NEW, 102.0, 64.0)];
        let mods = |number: u32, on: &[&str]| ModRun {
            number,
            ended: 0,
            seconds: 1_200,
            crashed: false,
            mods: on.iter().map(|m| (*m).to_owned()).collect(),
            kept: false,
        };
        let same: Vec<ModRun> = (1..=4).map(|n| mods(n, &["Kerosene.asi"])).collect();
        assert_eq!(beside(&kept, &same).map(|b| b.judged), Some(Judged::Slower));
        let more = [mods(1, &[]), mods(2, &[]), mods(3, &["Kerosene.asi"]), mods(4, &["Kerosene.asi"])];
        assert_eq!(beside(&kept, &more), None);
    }
}
