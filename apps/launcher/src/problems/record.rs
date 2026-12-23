//! Putting a problem's entry together and keeping it, on a thread of its
//! own and only with no game running: after a run ended, at the launcher's
//! start for a run it did not see end, and when an update failed.
//!
//! A run is looked at once: its key (`run-<its start>` from the play log's
//! first line) is kept in `problems-seen.txt` whether it had a problem or
//! not. A failed start or update has the key of its words and its day, so
//! one pressed again and again is one entry a day.

use std::io::BufReader;
use std::path::{Path, PathBuf};

use super::detect::{self, End, Signs};
use super::entry::{self, Autopilot, Facts, FreezesPart, RunFacts};
use super::{Kind, file_name, short_id, store};
use crate::run::FrameReport;
use crate::testpc::collect::{self, LogFacts};
use crate::testpc::report::Pc;
use crate::testpc::strip::Private;

/// How far the play log's start may be before the launch and still be its
/// run's, in seconds.
const SLACK: u64 = 5;
/// The play log of the run under way, in `logs`.
pub const PLAY_LOG: &str = "play.log";

/// What every entry takes from the launcher.
#[derive(Debug, Default)]
pub struct Base {
    pub logs: PathBuf,
    /// What the launcher knows of the PC (`collect::this_pc`).
    pub pc: Pc,
    /// What is taken out of the entry.
    pub private: Private,
    /// The kept token's text, taken out of the entry too (none kept: empty).
    pub secrets: Vec<String>,
}

/// What the window knew of a run when it ended.
#[derive(Debug)]
pub struct Run {
    /// When the start was made, in seconds since 1970.
    pub launched_at: u64,
    pub end: End,
    /// Not a normal start: what kind (`safe mode`).
    pub start_kind: Option<String>,
    pub report: Option<FrameReport>,
    pub last_kept: Option<(String, FrameReport)>,
    pub mods: Result<Vec<String>, String>,
    pub switches: Result<Vec<(String, String)>, String>,
    pub shaders: Option<String>,
    pub cache: Option<(u64, u64)>,
    /// What Autopilot said; why nothing, when it said nothing.
    pub autopilot: Result<Autopilot, String>,
}

/// What became of a look at a problem.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Recorded {
    /// An entry was written to ProblemsLog.txt and queued: its kind and
    /// file name.
    Written { kind: Kind, name: String },
    /// Nothing went wrong.
    NoProblem,
    /// Looked at before.
    Seen,
    /// It could not be written: why.
    Failed(String),
}

/// A run's key: `run-<its start>` as the play log has it, else
/// `start-<the launch>`.
pub fn run_key(log_started: Option<u64>, launched_at: u64) -> String {
    match log_started {
        Some(at) => format!("run-{}", crate::config::stamp(at)),
        None => format!("start-{}", crate::config::stamp(launched_at)),
    }
}

/// A failure's key: its kind, its day and its words.
pub fn failure_key(kind: Kind, words: &str, now: u64) -> String {
    let day = crate::config::stamp(now);
    format!("{}-{}-{}", kind.word(), &day[..8], short_id(words))
}

/// The play log's first line and last lines, when it is the run's that
/// started at `since` (0: any): none when it is another's or not there.
fn play_log(logs: &Path, since: u64) -> Option<(PathBuf, u64, Vec<String>)> {
    let path = logs.join(PLAY_LOG);
    let (first, tail) = detect::head_and_tail(&path).ok()?;
    let started = collect::log_started(&first)?;
    (started + SLACK >= since).then_some((path, started, tail))
}

/// What the play log says of the PC and the run, read in one pass.
fn log_facts(path: &Path) -> LogFacts {
    std::fs::File::open(path)
        .ok()
        .and_then(|f| collect::read_log(BufReader::new(f)).ok())
        .unwrap_or_default()
}

/// Writes `facts` as an entry: to ProblemsLog.txt and the queue, then
/// `key` as seen.
fn keep(base: &Base, facts: &Facts, key: &str) -> Recorded {
    let secrets: Vec<&str> = base.secrets.iter().map(String::as_str).collect();
    let text = entry::text(facts, &base.private, &secrets);
    let written = store::append(&base.logs, &text)
        .and_then(|()| store::enqueue(&base.logs, &facts.file, &text))
        .and_then(|()| store::mark_seen(&base.logs, key));
    match written {
        Ok(()) => Recorded::Written {
            kind: facts.kinds[0],
            name: facts.file.clone(),
        },
        Err(e) => Recorded::Failed(crate::testpc::strip::strip_secrets(
            &format!("The problem could not be written in logs\\ ({e})."),
            &base.private,
            &secrets,
        )),
    }
}

/// A run's freezes.txt part for its entry.
fn freezes_part(
    found: Option<&(larp_core::hitches::Report, String)>,
) -> Result<FreezesPart, String> {
    found
        .map(|(report, text)| FreezesPart {
            summary: crate::freezes::summary(report),
            text: text.clone(),
        })
        .ok_or_else(|| "No freezes.txt was written for this run.".to_owned())
}

/// After a run the window started has ended (the game's process is gone).
pub fn after_run(base: &Base, run: Run, now: u64) -> Recorded {
    let failed = matches!(run.end, End::Failed(_));
    let log = if failed {
        None
    } else {
        play_log(&base.logs, run.launched_at)
    };
    let key = match &run.end {
        End::Failed(why) => failure_key(Kind::FailedStart, why, now),
        _ => run_key(log.as_ref().map(|l| l.1), run.launched_at),
    };
    if store::seen(&base.logs, &key) {
        return Recorded::Seen;
    }
    let started = log.as_ref().map_or(run.launched_at, |l| l.1);
    let freezes = if failed {
        None
    } else {
        detect::run_freezes(&base.logs, started)
    };
    let tail: &[String] = log.as_ref().map_or(&[], |l| &l.2);
    let crash_line = detect::crash_line(tail);
    let frames = run.report.is_some()
        || freezes.is_some()
        || tail.iter().any(|l| l.contains(crate::run::FRAME_REPORT))
        || (!failed && detect::live_left(&base.logs, started));
    let verdict = detect::judge(&Signs {
        end: &run.end,
        freezes: freezes.as_ref().map(|f| &f.0),
        autopilot: run.autopilot.as_ref().ok(),
        crash_line: crash_line.as_deref(),
        frames,
    });
    if verdict.kinds.is_empty() {
        return match store::mark_seen(&base.logs, &key) {
            Ok(()) => Recorded::NoProblem,
            Err(e) => Recorded::Failed(format!("The run could not be marked as looked at ({e}).")),
        };
    }
    let id = short_id(&key);
    let facts_log = log.as_ref().map(|l| log_facts(&l.0)).unwrap_or_default();
    let ended = match &run.end {
        End::Ran {
            code,
            seconds,
            stopped,
        } => entry::ended_words(*code, *seconds, *stopped),
        End::Failed(_) => "it did not start".to_owned(),
        End::Unwatched => "not seen: the launcher was closed".to_owned(),
    };
    let report = run.report.or(facts_log.frames);
    let facts = Facts {
        file: file_name(now, verdict.kinds[0], &id),
        id,
        kinds: verdict.kinds,
        at: now,
        launcher: base.pc.launcher.clone(),
        what: verdict.what,
        run: Some(RunFacts {
            started: run.launched_at,
            ended,
            start_kind: run.start_kind,
        }),
        log: facts_log,
        pc: base.pc.clone(),
        report,
        last_kept: run.last_kept,
        mods: run.mods,
        switches: run.switches,
        shaders: run.shaders,
        cache: run.cache,
        autopilot: run.autopilot,
        freezes: if failed {
            Err("No freezes.txt: the game did not start.".to_owned())
        } else {
            freezes_part(freezes.as_ref())
        },
        log_tail: match &log {
            Some((path, _, tail)) => Ok((collect::log_name(path), tail.clone())),
            None if failed => Err("No play log: the game did not start.".to_owned()),
            None => Err("No play log of this run was found.".to_owned()),
        },
    };
    keep(base, &facts, &key)
}

/// A run another part of the window looks at (a round of the mod hunt):
/// only marked as seen, so a later start does not take it for a run it did
/// not see end.
pub fn pass_over(logs: &Path, launched_at: u64) {
    if let Some((_, started, _)) = play_log(logs, launched_at) {
        let _ = store::mark_seen(logs, &run_key(Some(started), launched_at));
    }
}

/// At the launcher's start, with no game running: the run in `play.log`
/// when the launcher did not see it end (it was closed, or it crashed).
/// `session_start`: when this launcher started; a run started since is the
/// window's own. The first time (no `problems-seen.txt` yet), the run there
/// is only marked: runs from before problem reports are not looked at.
pub fn catch_up(base: &Base, session_start: u64, now: u64) -> Recorded {
    let logs = &base.logs;
    let Some((path, started, tail)) = play_log(logs, 0) else {
        return Recorded::NoProblem;
    };
    if started + SLACK >= session_start {
        return Recorded::NoProblem;
    }
    let key = run_key(Some(started), 0);
    if store::seen(logs, &key) {
        return Recorded::Seen;
    }
    let mark = |r: Recorded| match store::mark_seen(logs, &key) {
        Ok(()) => r,
        Err(e) => Recorded::Failed(format!("The run could not be marked as looked at ({e}).")),
    };
    if !logs.join(store::SEEN_FILE).exists() {
        return mark(Recorded::NoProblem);
    }
    let freezes = detect::run_freezes(logs, started);
    let crash_line = detect::crash_line(&tail);
    let mut verdict = detect::judge(&Signs {
        end: &End::Unwatched,
        freezes: freezes.as_ref().map(|f| &f.0),
        autopilot: None,
        crash_line: crash_line.as_deref(),
        frames: true,
    });
    if verdict.kinds.is_empty() {
        return mark(Recorded::NoProblem);
    }
    // The cause, when the log's lines tell one.
    if verdict.kinds.contains(&Kind::Crash) {
        let reading = crate::autopilot::read(&crate::autopilot::Ended {
            code: None,
            stopped: false,
            lines: &tail,
            seconds: freezes.as_ref().map_or(0, |f| f.0.played_s),
            latest: None,
            previous: None,
            versions: None,
            clean: "",
            fixes: &[],
        });
        if let Some(r) = reading.filter(|r| r.cause != crate::autopilot::Cause::Crash) {
            verdict
                .what
                .insert(1, format!("{}: {}", r.cause.title(), r.what));
        }
    }
    // When it ended: the play log's last write.
    let at = std::fs::metadata(&path)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(now, |d| d.as_secs().min(now));
    let id = short_id(&key);
    let log = log_facts(&path);
    let not_seen = "the launcher was closed when this run ended".to_owned();
    let facts = Facts {
        file: file_name(at, verdict.kinds[0], &id),
        id,
        kinds: verdict.kinds,
        at,
        launcher: base.pc.launcher.clone(),
        what: verdict.what,
        run: Some(RunFacts {
            started,
            ended: format!("not seen: {not_seen}"),
            start_kind: None,
        }),
        report: log.frames,
        log,
        pc: base.pc.clone(),
        last_kept: None,
        mods: Err(not_seen.clone()),
        switches: Err(not_seen.clone()),
        shaders: None,
        cache: None,
        autopilot: Err(format!("Autopilot did not read this run: {not_seen}.")),
        freezes: freezes_part(freezes.as_ref()),
        log_tail: Ok((collect::log_name(&path), tail)),
    };
    keep(base, &facts, &key)
}

/// When an update failed: `what` it was doing, and `why` it failed.
pub fn failed_update(base: &Base, what: &str, why: &str, now: u64) -> Recorded {
    let key = failure_key(Kind::FailedUpdate, &format!("{what} {why}"), now);
    if store::seen(&base.logs, &key) {
        return Recorded::Seen;
    }
    let id = short_id(&key);
    let not_a_run = "this problem is an update's, not a run's";
    let facts = Facts {
        file: file_name(now, Kind::FailedUpdate, &id),
        id,
        kinds: vec![Kind::FailedUpdate],
        at: now,
        launcher: base.pc.launcher.clone(),
        what: vec![format!("{what}: {why}")],
        run: None,
        log: LogFacts::default(),
        pc: base.pc.clone(),
        report: None,
        last_kept: None,
        mods: Err(not_a_run.to_owned()),
        switches: Err(not_a_run.to_owned()),
        shaders: None,
        cache: None,
        autopilot: Err(format!("Not asked: {not_a_run}.")),
        freezes: Err(format!("Not read: {not_a_run}.")),
        log_tail: Err(format!("Not read: {not_a_run}.")),
    };
    keep(base, &facts, &key)
}

#[cfg(test)]
mod tests {
    use super::super::entry::tests::private;
    use super::super::store::tests::scratch;
    use super::*;
    use larp_core::hitches::{self, State};

    const LAUNCH: u64 = 1_797_328_860; // 2026-12-15 10:01:00 UTC
    const NOW: u64 = LAUNCH + 1800;

    fn base(logs: &Path) -> Base {
        Base {
            logs: logs.to_path_buf(),
            pc: Pc {
                launcher: "1.4.2, commit 0123456789ab".into(),
                windows: Some("Windows 11 24H2, build 26100.2605".into()),
                ..Pc::default()
            },
            private: private(),
            secrets: vec![format!(
                "{}{}",
                "github_pat_", "11SECRET0123456789_abcdefghijklmnopqrstuvWXYZ"
            )],
        }
    }

    fn run(end: End) -> Run {
        Run {
            launched_at: LAUNCH,
            end,
            start_kind: None,
            report: None,
            last_kept: None,
            mods: Ok(vec![r"C:\Users\Sam\Games\Larp\mods\Kerosene.asi".into()]),
            switches: Ok(vec![("frame_rate".into(), "144".into())]),
            shaders: Some("Already prepared for this build and driver.".into()),
            cache: Some((10, 2048)),
            autopilot: Err("Autopilot had nothing to say about this run.".into()),
        }
    }

    /// A play log as the launcher and larp write one, started at `at`.
    fn play(logs: &Path, at: u64, lines: &[&str]) {
        let mut text = format!(
            "[launcher] ViceLarp launcher 1.4.2, started {} UTC\r\n",
            crate::config::stamp(at)
        );
        text.push_str("larp           build v1.3.1-amd (AMD build), commit 0123456789ab\r\n");
        text.push_str(
            "gpu            AMD Radeon RX 9070 XT (vendor 0x1002, device 0x7550), driver 32.0.21001.9005, 16304 MB of its own memory\r\n",
        );
        for l in lines {
            text.push_str(l);
            text.push_str("\r\n");
        }
        std::fs::write(logs.join(PLAY_LOG), text).unwrap();
    }

    fn freezes(logs: &Path, state: State, count: u64, written: u64) {
        let mut r = hitches::parse(crate::freezes::PREVIEW_FILE).unwrap();
        (r.state, r.freezes, r.written) = (state, count, written);
        r.slows.clear();
        std::fs::write(logs.join(hitches::FILE), hitches::text(&r)).unwrap();
    }

    fn crashed() -> End {
        End::Ran {
            code: Some(0xC000_0005_u32 as i32),
            seconds: 1800,
            stopped: false,
        }
    }

    #[test]
    fn a_crash_is_written_once_queued_and_stripped() {
        let logs = scratch("rec-crash");
        play(
            &logs,
            LAUNCH + 2,
            &[
                r"INFO larp: loading C:\Users\Sam\Games\Larp\data\city.pak",
                "larp: unhandled exception 0xC0000005 at larp.exe+0x1234",
            ],
        );
        let b = base(&logs);
        // It had shown frames: larp's report of them.
        let mut ran = run(crashed());
        ran.report = Some(FrameReport {
            average_fps: 118.2,
            p99_ms: 14.8,
            low1_fps: 76.3,
            on_screen_fps: None,
            compiled: None,
            card_busy: None,
            card_at_limit: None,
            card_memory: None,
        });
        let got = after_run(&b, ran, NOW);
        let Recorded::Written { kind, name } = &got else {
            panic!("{got:?}")
        };
        assert_eq!(*kind, Kind::Crash);
        assert!(name.starts_with("20261215-103100-crash-"), "{name}");
        let log = std::fs::read_to_string(logs.join(store::LOG_FILE)).unwrap();
        for want in [
            "==== ViceLarp problem ",
            "what:               the game crashed",
            "larp.exe ended with exit code -1073741819 (0xC0000005).",
            "The log's last word of it: larp: unhandled exception 0xC0000005 at larp.exe+0x1234",
            "game ended:         after 30:00, with an error (exit code -1073741819 (0xC0000005))",
            "graphics card:      AMD Radeon RX 9070 XT",
            "  Kerosene.asi",
            "No freezes.txt was written for this run.",
            "End of logs\\play.log (last 5 lines)",
            "graphics card:      AMD Radeon RX 9070 XT\r\n",
            "  Frame-rate cap: 144 fps",
            r"INFO larp: loading <user folder>\Games\Larp\data\city.pak",
        ] {
            assert!(log.contains(want), "{want:?} in\n{log}");
        }
        assert!(!log.contains("Sam") && !log.contains("11SECRET"), "{log}");
        let queued = store::queued(&logs);
        assert_eq!(queued.len(), 1);
        assert_eq!(&queued[0].name, name);
        // The queued entry is the log's, line for line.
        let entry = std::fs::read_to_string(&queued[0].path).unwrap();
        assert_eq!(
            entry.trim_end(),
            log.split_once("\r\n\r\n").unwrap().1.trim_end()
        );
        // The same run again (a second look, a launcher started again): nothing new.
        assert_eq!(after_run(&b, run(crashed()), NOW + 60), Recorded::Seen);
        assert_eq!(catch_up(&b, NOW + 120, NOW + 120), Recorded::Seen);
        assert_eq!(store::count(&logs), 1);
        let _ = std::fs::remove_dir_all(&logs);
    }

    #[test]
    fn an_error_before_the_first_frame_is_a_failed_start_and_live_txt_tells_frames() {
        let logs = scratch("rec-first-frame");
        play(&logs, LAUNCH + 2, &["larp: unhandled exception 0xC0000005 at larp.exe+0x1234"]);
        let b = base(&logs);
        let got = after_run(&b, run(crashed()), NOW);
        assert!(matches!(&got, Recorded::Written { kind: Kind::FailedStart, .. }), "{got:?}");
        let log = std::fs::read_to_string(logs.join(store::LOG_FILE)).unwrap();
        assert!(log.contains("before its first frame"), "{log}");
        // The next run left live.txt behind: it had frames, so a crash.
        play(&logs, LAUNCH + 3600, &["larp: unhandled exception 0xC0000005 at larp.exe+0x1234"]);
        std::fs::write(logs.join(crate::live::FILE), "pid=1\n").unwrap();
        let later = Run { launched_at: LAUNCH + 3600, ..run(crashed()) };
        let got = after_run(&b, later, NOW + 3600);
        assert!(matches!(&got, Recorded::Written { kind: Kind::Crash, .. }), "{got:?}");
        let _ = std::fs::remove_dir_all(&logs);
    }

    #[test]
    fn a_hunt_round_passed_over_is_not_caught_up_later() {
        let logs = scratch("rec-pass");
        std::fs::write(logs.join(store::SEEN_FILE), "").unwrap();
        play(&logs, LAUNCH + 2, &["larp: unhandled exception 0xC0000005"]);
        pass_over(&logs, LAUNCH);
        assert_eq!(catch_up(&base(&logs), NOW, NOW), Recorded::Seen);
        assert!(!logs.join(store::LOG_FILE).exists());
        let _ = std::fs::remove_dir_all(&logs);
    }

    #[test]
    fn a_clean_run_writes_nothing_but_is_seen() {
        let logs = scratch("rec-clean");
        play(&logs, LAUNCH + 2, &["INFO larp: bye"]);
        freezes(&logs, State::Ended, 0, NOW);
        let b = base(&logs);
        let clean = End::Ran {
            code: Some(0),
            seconds: 1800,
            stopped: false,
        };
        assert_eq!(after_run(&b, run(clean.clone()), NOW), Recorded::NoProblem);
        assert!(!logs.join(store::LOG_FILE).exists());
        assert!(store::queued(&logs).is_empty());
        assert_eq!(after_run(&b, run(clean), NOW), Recorded::Seen);
        let _ = std::fs::remove_dir_all(&logs);
    }

    #[test]
    fn freezes_of_the_run_are_quoted() {
        let logs = scratch("rec-freeze");
        play(&logs, LAUNCH + 2, &["INFO larp: bye"]);
        freezes(&logs, State::Ended, 4, NOW);
        let b = base(&logs);
        let clean = End::Ran {
            code: Some(0),
            seconds: 1800,
            stopped: false,
        };
        let got = after_run(&b, run(clean), NOW);
        assert!(
            matches!(
                &got,
                Recorded::Written {
                    kind: Kind::Freeze,
                    ..
                }
            ),
            "{got:?}"
        );
        let log = std::fs::read_to_string(logs.join(store::LOG_FILE)).unwrap();
        assert!(
            log.contains("[Freezes (logs\\freezes.txt)]") && log.contains("freezes=4"),
            "{log}"
        );
        let _ = std::fs::remove_dir_all(&logs);
    }

    #[test]
    fn a_failed_start_is_one_entry_a_day_however_often_pressed() {
        let logs = scratch("rec-start");
        // The play log there is an older run's.
        play(&logs, LAUNCH - 86_400, &["INFO larp: bye"]);
        let b = base(&logs);
        let failed = || {
            run(End::Failed(
                r"C:\Users\Sam\Games\Larp\bin\larp.exe is missing.".into(),
            ))
        };
        let got = after_run(&b, failed(), NOW);
        assert!(
            matches!(
                &got,
                Recorded::Written {
                    kind: Kind::FailedStart,
                    ..
                }
            ),
            "{got:?}"
        );
        assert_eq!(after_run(&b, failed(), NOW + 600), Recorded::Seen);
        let log = std::fs::read_to_string(logs.join(store::LOG_FILE)).unwrap();
        assert!(
            log.contains(
                r"The game did not start: <user folder>\Games\Larp\bin\larp.exe is missing."
            ),
            "{log}"
        );
        assert!(
            log.contains("No play log: the game did not start."),
            "{log}"
        );
        assert!(
            !log.contains("INFO larp: bye"),
            "another run's log is not quoted"
        );
        // The next day it is written again.
        assert!(matches!(
            after_run(&b, failed(), NOW + 86_400),
            Recorded::Written { .. }
        ));
        let _ = std::fs::remove_dir_all(&logs);
    }

    #[test]
    fn a_run_not_seen_ending_is_caught_up_at_the_next_start_once() {
        let logs = scratch("rec-catch");
        let b = base(&logs);
        play(
            &logs,
            LAUNCH,
            &["ERROR larp: host GPU failure: device removed (0x887A0006)"],
        );
        // The first start with problem reports only marks what is there.
        assert_eq!(catch_up(&b, NOW, NOW), Recorded::NoProblem);
        assert!(!logs.join(store::LOG_FILE).exists());
        // A later run that crashed while the launcher was closed.
        play(
            &logs,
            LAUNCH + 7200,
            &["ERROR larp: host GPU failure: device removed (0x887A0006)"],
        );
        freezes(&logs, State::Lost, 0, LAUNCH + 9000);
        let got = catch_up(&b, NOW + 9000, NOW + 9000);
        assert!(
            matches!(
                &got,
                Recorded::Written {
                    kind: Kind::Crash,
                    ..
                }
            ),
            "{got:?}"
        );
        let log = std::fs::read_to_string(logs.join(store::LOG_FILE)).unwrap();
        for want in [
            "The launcher was closed when this run ended",
            "The graphics card stopped responding",
            "not known: the launcher was closed when this run ended",
        ] {
            assert!(log.contains(want), "{want:?} in\n{log}");
        }
        assert_eq!(catch_up(&b, NOW + 9100, NOW + 9100), Recorded::Seen);
        // A run started since the launcher did is the window's own.
        play(&logs, NOW + 9200, &["larp: unhandled exception 0xC0000005"]);
        assert_eq!(catch_up(&b, NOW + 9100, NOW + 9300), Recorded::NoProblem);
        assert_eq!(store::count(&logs), 1);
        let _ = std::fs::remove_dir_all(&logs);
    }

    #[test]
    fn a_failed_update_is_written_with_its_words() {
        let logs = scratch("rec-update");
        let b = base(&logs);
        let got = failed_update(
            &b,
            "Not updated",
            r"C:\Users\Sam\Games\Larp\bin is in use.",
            NOW,
        );
        assert!(
            matches!(
                &got,
                Recorded::Written {
                    kind: Kind::FailedUpdate,
                    ..
                }
            ),
            "{got:?}"
        );
        assert_eq!(
            failed_update(
                &b,
                "Not updated",
                r"C:\Users\Sam\Games\Larp\bin is in use.",
                NOW
            ),
            Recorded::Seen
        );
        let log = std::fs::read_to_string(logs.join(store::LOG_FILE)).unwrap();
        assert!(
            log.contains(r"Not updated: <user folder>\Games\Larp\bin is in use."),
            "{log}"
        );
        assert!(
            log.contains("game:               no run: this problem is not a game's"),
            "{log}"
        );
        let _ = std::fs::remove_dir_all(&logs);
    }
}
