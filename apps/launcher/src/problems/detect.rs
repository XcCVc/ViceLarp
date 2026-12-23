//! What went wrong in a run, from how it ended and the files it left, and
//! the reading of those files: only once the game's process has ended (or
//! at the launcher's start, when no game runs), never while it plays.
//!
//! * A failed start: larp.exe never started, or ended with an error before
//!   its first frame (no run report, no `freezes.txt` and no `live.txt` of
//!   the run: [`Signs::frames`]), or Autopilot read a start that did not get
//!   going (a missing DLL, larp stopping at its start).
//! * A crash: any other end with an error that the Stop button did not
//!   make, the graphics device lost (`freezes.txt`), or, for a run the
//!   launcher did not see end, the play log's crash lines or a
//!   `freezes.txt` left as the run was ended from outside.
//! * A freeze: `freezes.txt` written for this run counts freezes, says the
//!   game stood still when it ended, or has a long stretch at under half the
//!   run's usual frame rate ([`crate::freezes::bad_slow`]).
//! * An Autopilot warning: Autopilot had something to say about the run.

use std::io::{self, Read, Seek, SeekFrom};
use std::path::Path;

use larp_core::hitches::{self, Report, State};

use super::Kind;
use super::entry::{Autopilot, LOG_LINES, code_words};

/// How far a file's stamp may be before the run's start (a clock, a
/// rounding) and still be the run's.
const SLACK: u64 = 5;
/// The end of the play log read for its last lines, in bytes.
const TAIL_BYTES: u64 = 256 * 1024;
/// A `freezes.txt` larger than this is not read.
const FREEZES_LARGEST: u64 = 4 * 1024 * 1024;

/// The words of play.log lines that tell of a crash.
const CRASH_WORDS: &[&str] = &[
    "larp: unhandled exception",
    "larp: panic on thread",
    "host GPU failure",
    "device removed",
];

/// How a run ended, as the launcher saw it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum End {
    /// larp.exe ran and ended: its exit code, seconds played, and whether
    /// the Stop button ended it.
    Ran {
        code: Option<i32>,
        seconds: u64,
        stopped: bool,
    },
    /// larp.exe did not start: the launcher's words why.
    Failed(String),
    /// It ended while the launcher was closed (found at its next start).
    Unwatched,
}

/// What tells what went wrong.
#[derive(Debug, Clone, Copy)]
pub struct Signs<'a> {
    pub end: &'a End,
    /// The run's own `freezes.txt` ([`run_freezes`]).
    pub freezes: Option<&'a Report>,
    /// What Autopilot said of the run (none: nothing).
    pub autopilot: Option<&'a Autopilot>,
    /// The play log's last line that tells of a crash ([`crash_line`]).
    pub crash_line: Option<&'a str>,
    /// The run showed frames: larp's run report, or a `freezes.txt` or
    /// `live.txt` it wrote (both only once frames came).
    pub frames: bool,
}

/// The problems a run had, the main one first (none: it went well), and
/// what happened in sentences.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Verdict {
    pub kinds: Vec<Kind>,
    pub what: Vec<String>,
}

/// What went wrong, as [`Signs`] tell it.
pub fn judge(s: &Signs) -> Verdict {
    let (bad_exit, early) = match s.end {
        End::Ran {
            code: Some(c),
            stopped: false,
            ..
        } if *c != 0 => (Some(*c), !s.frames),
        _ => (None, false),
    };
    let unwatched = matches!(s.end, End::Unwatched);
    let ap = s.autopilot;
    let lost = s.freezes.is_some_and(|r| r.state == State::Lost);
    // A file left as the run was ended from outside: the launcher's Stop
    // (seen, then, as stopped), a crash, Windows ending it.
    let cut_off = s.freezes.is_some_and(|r| r.state == State::Running);

    let failed_start = matches!(s.end, End::Failed(_))
        || (bad_exit.is_some() && (early || ap.is_some_and(|a| a.start)));
    let crash = !failed_start
        && (bad_exit.is_some()
            || lost
            || ap.is_some_and(|a| a.crash && !a.start)
            || (unwatched && (s.crash_line.is_some() || cut_off)));
    let freeze = s
        .freezes
        .is_some_and(|r| r.freezes > 0 || matches!(r.state, State::Frozen(_)) || crate::freezes::bad_slow(&r.slows).is_some());

    let mut v = Verdict::default();
    if failed_start {
        v.kinds.push(Kind::FailedStart);
    }
    if crash {
        v.kinds.push(Kind::Crash);
    }
    if freeze {
        v.kinds.push(Kind::Freeze);
    }
    if ap.is_some() {
        v.kinds.push(Kind::Autopilot);
    }
    if v.kinds.is_empty() {
        return v;
    }

    match s.end {
        End::Failed(why) => v.what.push(format!("The game did not start: {why}")),
        End::Unwatched => v.what.push(
            "The launcher was closed when this run ended; it was looked at when the launcher started next."
                .to_owned(),
        ),
        End::Ran { .. } => {}
    }
    if let (Some(a), true) = (ap, failed_start || crash) {
        v.what.push(format!("{}: {}", a.cause, a.what));
    }
    if let (Some(c), End::Ran { seconds, .. }) = (bad_exit, s.end) {
        if failed_start {
            v.what.push(format!(
                "larp.exe ended {seconds} s after its start, before its first frame, with exit code {}.",
                code_words(c)
            ));
        } else {
            v.what
                .push(format!("larp.exe ended with exit code {}.", code_words(c)));
        }
    }
    if lost {
        v.what
            .push("freezes.txt says the graphics device was lost.".to_owned());
    }
    if let Some(line) = s.crash_line.filter(|_| crash || failed_start) {
        v.what.push(format!("The log's last word of it: {line}"));
    }
    if unwatched && crash && cut_off && s.crash_line.is_none() {
        v.what.push(
            "freezes.txt was left as the game was still running: it was ended without closing."
                .to_owned(),
        );
    }
    if freeze && let Some(r) = s.freezes {
        if let Some(sum) = crate::freezes::summary(r) {
            v.what.push(sum.headline);
            if let Some(slow) = crate::freezes::bad_slow(&r.slows) {
                v.what.push(crate::freezes::slow_line(slow));
            }
            if let Some(note) = sum.note {
                v.what.push(note);
            }
        } else if let State::Frozen(ms) = r.state {
            v.what
                .push(format!("The game stood still for {ms} ms when it ended."));
        }
    }
    if let (Some(a), false) = (ap, failed_start || crash) {
        v.what.push(format!("Autopilot: {}: {}", a.cause, a.what));
    }
    v
}

/// Whether larp's live figures file (`logs\live.txt`, written from 5 s
/// after the first frame, deleted when the game closes well) was written
/// at or after `since`: a run that ended badly left it.
pub fn live_left(logs: &Path, since: u64) -> bool {
    std::fs::metadata(logs.join(crate::live::FILE))
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .is_some_and(|t| t.as_secs() + SLACK >= since)
}

/// The play log's last line that tells of a crash, cut to a line's length.
pub fn crash_line(lines: &[String]) -> Option<String> {
    lines
        .iter()
        .rev()
        .filter(|l| !l.contains("first-chance exception"))
        .find(|l| CRASH_WORDS.iter().any(|w| l.contains(w)))
        .map(|l| super::entry::kept_line(l))
}

/// The run's own `freezes.txt` in `logs`: of `freezes.txt` and
/// `freezes.prev.txt`, the first written at or after `started` (0: any),
/// read and as written.
pub fn run_freezes(logs: &Path, started: u64) -> Option<(Report, String)> {
    for name in [hitches::FILE, hitches::FILE_BEFORE] {
        let path = logs.join(name);
        let Ok(meta) = std::fs::metadata(&path) else {
            continue;
        };
        if !meta.is_file() || meta.len() > FREEZES_LARGEST {
            continue;
        }
        let Ok(text) = std::fs::read_to_string(&path) else {
            continue;
        };
        let Some(report) = hitches::parse(&text) else {
            continue;
        };
        if started == 0 || (report.written > 0 && report.written + SLACK >= started) {
            return Some((report, text));
        }
    }
    None
}

/// A play log's first line, and its last [`LOG_LINES`] lines (oldest
/// first), read from its start and its last [`TAIL_BYTES`] only.
pub fn head_and_tail(path: &Path) -> io::Result<(String, Vec<String>)> {
    let mut file = std::fs::File::open(path)?;
    let len = file.metadata()?.len();
    let mut head = vec![0u8; 512.min(len as usize)];
    file.read_exact(&mut head)?;
    let head = String::from_utf8_lossy(&head);
    let first = head.lines().next().unwrap_or("").to_owned();
    let from = len.saturating_sub(TAIL_BYTES);
    file.seek(SeekFrom::Start(from))?;
    let mut tail = Vec::new();
    file.take(TAIL_BYTES).read_to_end(&mut tail)?;
    let tail = String::from_utf8_lossy(&tail);
    let mut lines: Vec<&str> = tail.lines().collect();
    // Read from the middle of a line: that line is not whole.
    if from > 0 && !lines.is_empty() {
        lines.remove(0);
    }
    let skip = lines.len().saturating_sub(LOG_LINES);
    Ok((
        first,
        lines[skip..]
            .iter()
            .map(|l| l.trim_end_matches('\r').to_owned())
            .collect(),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn freezes(state: State, count: u64, written: u64) -> Report {
        let mut r = hitches::parse(crate::freezes::PREVIEW_FILE).expect("the preview file reads");
        r.state = state;
        r.freezes = count;
        r.written = written;
        r.slows.clear();
        r
    }

    fn crash_reading() -> Autopilot {
        Autopilot {
            cause: "The graphics card stopped responding".into(),
            what: "The driver took the card from the game: the card hung (0x887A0006).".into(),
            suggested: "Use the Series S profile.".into(),
            crash: true,
            start: false,
        }
    }

    fn ran(code: i32, seconds: u64, stopped: bool) -> End {
        End::Ran {
            code: Some(code),
            seconds,
            stopped,
        }
    }

    fn judge_of(
        end: &End,
        f: Option<&Report>,
        a: Option<&Autopilot>,
        line: Option<&str>,
    ) -> Verdict {
        // As a run shows them: frames from its 20th second.
        let frames = matches!(end, End::Ran { seconds, .. } if *seconds >= 20);
        judge(&Signs {
            end,
            freezes: f,
            autopilot: a,
            crash_line: line,
            frames,
        })
    }

    #[test]
    fn a_clean_run_has_no_problem() {
        let clean = freezes(State::Ended, 0, 1);
        assert_eq!(
            judge_of(&ran(0, 1800, false), Some(&clean), None, None),
            Verdict::default()
        );
        // Stopped from the launcher with an error code: the Stop made it.
        assert_eq!(
            judge_of(&ran(1, 1800, true), None, None, None),
            Verdict::default()
        );
        // A run the launcher did not see end, ended well.
        assert_eq!(
            judge_of(&End::Unwatched, Some(&clean), None, None),
            Verdict::default()
        );
        assert_eq!(
            judge_of(&End::Unwatched, None, None, None),
            Verdict::default()
        );
    }

    #[test]
    fn an_error_soon_after_the_start_is_a_failed_start() {
        let v = judge_of(&ran(0xC000_0135_u32 as i32, 2, false), None, None, None);
        assert_eq!(v.kinds, [Kind::FailedStart]);
        assert_eq!(
            v.what,
            ["larp.exe ended 2 s after its start, before its first frame, with exit code -1073741515 (0xC0000135)."]
        );
        let v = judge_of(
            &End::Failed("bin\\larp.exe is missing.".into()),
            None,
            None,
            None,
        );
        assert_eq!(v.kinds, [Kind::FailedStart]);
        assert_eq!(
            v.what,
            ["The game did not start: bin\\larp.exe is missing."]
        );
        // Autopilot read a start that did not get going, later than the window.
        let start = Autopilot {
            start: true,
            crash: true,
            cause: "The game stopped at its start".into(),
            what: "The card lacks a feature larp needs (exit 78).".into(),
            ..Autopilot::default()
        };
        let v = judge_of(&ran(78, 45, false), None, Some(&start), None);
        assert_eq!(v.kinds, [Kind::FailedStart, Kind::Autopilot]);
        assert_eq!(
            v.what[0],
            "The game stopped at its start: The card lacks a feature larp needs (exit 78)."
        );
    }

    #[test]
    fn a_start_has_failed_until_its_first_frame_however_long_it_took() {
        let signs = |end: &End, frames: bool| {
            judge(&Signs {
                end,
                freezes: None,
                autopilot: None,
                crash_line: None,
                frames,
            })
        };
        let long = ran(0xC000_0005_u32 as i32, 300, false);
        assert_eq!(signs(&long, false).kinds, [Kind::FailedStart]);
        let short = ran(0xC000_0005_u32 as i32, 3, false);
        assert_eq!(signs(&short, true).kinds, [Kind::Crash]);
        // Stopped from the launcher before a frame: no problem.
        assert_eq!(signs(&ran(1, 3, true), false), Verdict::default());
    }

    #[test]
    fn an_error_later_is_a_crash_with_its_cause_first() {
        let a = crash_reading();
        let line = "ERROR larp: device removed (0x887A0006)";
        let v = judge_of(
            &ran(0x887A_0006_u32 as i32, 1800, false),
            None,
            Some(&a),
            Some(line),
        );
        assert_eq!(v.kinds, [Kind::Crash, Kind::Autopilot]);
        assert_eq!(
            v.what,
            [
                "The graphics card stopped responding: The driver took the card from the game: the card hung (0x887A0006).",
                "larp.exe ended with exit code -2005270522 (0x887A0006).",
                "The log's last word of it: ERROR larp: device removed (0x887A0006)",
            ]
        );
        // The device lost, whatever the exit code said.
        let lost = freezes(State::Lost, 0, 1);
        let v = judge_of(&ran(0, 1800, false), Some(&lost), None, None);
        assert_eq!(v.kinds, [Kind::Crash]);
        assert!(
            v.what
                .contains(&"freezes.txt says the graphics device was lost.".to_owned())
        );
    }

    #[test]
    fn freezes_of_the_run_make_a_freeze_even_when_stopped() {
        let four = freezes(State::Ended, 4, 1);
        let v = judge_of(&ran(0, 2712, false), Some(&four), None, None);
        assert_eq!(v.kinds, [Kind::Freeze]);
        assert!(v.what[0].starts_with("4 freezes"), "{:?}", v.what);
        // Stopped while it stood still: a freeze, not a crash.
        let stuck = freezes(State::Frozen(12_000), 0, 1);
        let v = judge_of(&ran(1, 600, true), Some(&stuck), None, None);
        assert_eq!(v.kinds, [Kind::Freeze]);
        assert!(
            v.what.iter().any(|w| w.contains("frozen for 12.0 s")),
            "{:?}",
            v.what
        );
    }

    /// A chase at 15 fps has no frame that stands out from the ones before
    /// it: the stretch is the problem, and says what it waited for.
    #[test]
    fn a_long_stretch_at_a_fraction_of_the_usual_rate_is_a_freeze() {
        let whole = hitches::parse(crate::freezes::PREVIEW_FILE).unwrap();
        let mut f = freezes(State::Ended, 0, 1_000);
        assert_eq!(judge_of(&ran(0, 4_000, false), Some(&f), None, None).kinds, vec![]);
        f.slows = whole.slows.clone();
        let v = judge_of(&ran(0, 4_000, false), Some(&f), None, None);
        assert_eq!(v.kinds, vec![Kind::Freeze]);
        assert!(
            v.what.iter().any(|w| w == "15 fps for 1 min 24 s at 42:00, usually 84. The graphics card was the wait."),
            "{:?}",
            v.what
        );
    }

    #[test]
    fn autopilot_alone_is_its_own_problem() {
        let pacing = Autopilot {
            cause: "Frames came unevenly".into(),
            what: "The 1% low was 31 fps against an average of 118 fps.".into(),
            suggested: "Turn on frame pacing.".into(),
            ..Autopilot::default()
        };
        let v = judge_of(&ran(0, 1800, false), None, Some(&pacing), None);
        assert_eq!(v.kinds, [Kind::Autopilot]);
        assert_eq!(
            v.what,
            [
                "Autopilot: Frames came unevenly: The 1% low was 31 fps against an average of 118 fps."
            ]
        );
    }

    #[test]
    fn a_run_not_seen_ending_is_a_crash_by_its_log_or_its_freezes_file() {
        let v = judge_of(
            &End::Unwatched,
            None,
            None,
            Some("larp: unhandled exception 0xC0000005 at larp.exe+0x1234"),
        );
        assert_eq!(v.kinds, [Kind::Crash]);
        assert!(v.what[0].starts_with("The launcher was closed when this run ended"));
        let cut = freezes(State::Running, 0, 1);
        let v = judge_of(&End::Unwatched, Some(&cut), None, None);
        assert_eq!(v.kinds, [Kind::Crash]);
        assert!(
            v.what.iter().any(|w| w.contains("ended without closing")),
            "{:?}",
            v.what
        );
        // Seen ending, the same file is the launcher's own Stop: no crash.
        assert_eq!(
            judge_of(&ran(1, 600, true), Some(&cut), None, None),
            Verdict::default()
        );
    }

    #[test]
    fn the_crash_line_is_the_last_and_never_a_first_chance_one() {
        let lines: Vec<String> = [
            "INFO larp: started",
            "larp: unhandled exception 0xC0000005 at amdxx64.dll+0x10",
            "WARN larp: first-chance exception 0xC0000005, device removed",
            "INFO larp: saving",
        ]
        .map(String::from)
        .to_vec();
        assert_eq!(
            crash_line(&lines).as_deref(),
            Some("larp: unhandled exception 0xC0000005 at amdxx64.dll+0x10")
        );
        assert_eq!(crash_line(&lines[..1]), None);
    }

    #[test]
    fn only_a_freezes_file_written_in_the_run_is_its_own() {
        let logs = super::super::store::tests::scratch("freezes");
        assert!(run_freezes(&logs, 1_797_000_000).is_none(), "no file");
        let old = freezes(State::Ended, 3, 1_797_000_000);
        std::fs::write(logs.join(hitches::FILE_BEFORE), hitches::text(&old)).unwrap();
        let new = freezes(State::Ended, 2, 1_797_003_600);
        std::fs::write(logs.join(hitches::FILE), hitches::text(&new)).unwrap();
        // Started before both: the newest.
        assert_eq!(run_freezes(&logs, 1_796_999_000).unwrap().0.freezes, 2);
        // Started after both were written (a start that wrote none): none.
        assert!(run_freezes(&logs, 1_797_010_000).is_none());
        // A file that is not ours is passed over.
        std::fs::write(logs.join(hitches::FILE), "not ours\n").unwrap();
        assert_eq!(run_freezes(&logs, 1_796_999_000).unwrap().0.freezes, 3);
        let _ = std::fs::remove_dir_all(&logs);
    }

    #[test]
    fn the_log_is_read_at_its_start_and_its_end_only() {
        let logs = super::super::store::tests::scratch("tail");
        let path = logs.join("play.log");
        let mut text =
            String::from("[launcher] ViceLarp launcher 1.4.2, started 20261215-100100 UTC\r\n");
        for i in 0..20_000 {
            text.push_str(&format!("INFO larp: line {i:05} of the run\r\n"));
        }
        std::fs::write(&path, &text).unwrap();
        let (first, tail) = head_and_tail(&path).unwrap();
        assert_eq!(
            first,
            "[launcher] ViceLarp launcher 1.4.2, started 20261215-100100 UTC"
        );
        assert_eq!(tail.len(), LOG_LINES);
        assert_eq!(tail.last().unwrap(), "INFO larp: line 19999 of the run");
        assert_eq!(
            tail[0],
            format!("INFO larp: line {:05} of the run", 20_000 - LOG_LINES)
        );
        // A short log: all of it.
        std::fs::write(&path, "one\ntwo\n").unwrap();
        assert_eq!(
            head_and_tail(&path).unwrap(),
            ("one".into(), vec!["one".into(), "two".into()])
        );
        let _ = std::fs::remove_dir_all(&logs);
    }
}
