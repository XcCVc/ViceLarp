//! A problem's entry as a person reads it: a head line with the entry's
//! id, then sections of `name: value` rows and quoted file parts, every
//! field there even when it is not known (then it says so and why).
//!
//! The text is put together whole, then stripped of personal details
//! whole ([`strip_secrets`]), then held to [`ENTRY_MAX`]: nothing of the
//! player's reaches a file or the network unstripped, the entry's own
//! words included.

use std::fmt::Write as _;

use super::Kind;
use crate::fmt;
use crate::freezes::Summary;
use crate::run::FrameReport;
use crate::runs;
use crate::testpc::collect::LogFacts;
use crate::testpc::report::{Pc, gpu};
use crate::testpc::strip::{Private, strip_secrets};

/// An entry is held to this many bytes, its parts below to theirs.
pub const ENTRY_MAX: usize = 200 * 1024;
/// The end of play.log kept: this many lines at most, each cut to
/// [`LINE_MAX`] characters, all of them together to [`LOG_PART_MAX`] bytes.
pub const LOG_LINES: usize = 200;
pub const LINE_MAX: usize = 500;
pub const LOG_PART_MAX: usize = 96 * 1024;
/// The run's part of freezes.txt kept, at most.
pub const FREEZES_MAX: usize = 48 * 1024;
/// Mods and settings listed, at most.
pub const LISTED_MAX: usize = 100;

/// The line an entry starts with, before its id.
pub const HEAD: &str = "==== ViceLarp problem ";
/// The line an entry ends with, before its id.
pub const FOOT: &str = "==== end of problem ";

/// Where a value starts on its line.
const VALUE_AT: usize = 20;

/// What Autopilot read of the run and what it suggested.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Autopilot {
    /// The cause, as the notice's title says it.
    pub cause: String,
    /// What told, in a sentence.
    pub what: String,
    /// The change it offered or made, or what helps when it has none.
    pub suggested: String,
    /// The cause is a crash's (not a clean run's figures).
    pub crash: bool,
    /// The cause is a start that did not get going (a missing file, larp
    /// stopping at its start).
    pub start: bool,
}

/// The run an entry is about.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct RunFacts {
    /// When the start was made, in seconds since 1970 (0: not known).
    pub started: u64,
    /// How it ended, in words (`after 12 min, with an error (code ...)`).
    pub ended: String,
    /// What kind of start it was, when not a normal one (`safe mode`).
    pub start_kind: Option<String>,
}

/// The run's part of `freezes.txt`.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct FreezesPart {
    pub summary: Option<Summary>,
    /// The file as written, cut to [`FREEZES_MAX`].
    pub text: String,
}

/// Everything an entry says. What is not known is an `Err` with the words
/// that say why, or `None` where "not known" says it all.
#[derive(Debug, Clone, PartialEq)]
pub struct Facts {
    /// The entry's id ([`super::short_id`]) and file name.
    pub id: String,
    pub file: String,
    /// What went wrong, the main one first (never empty).
    pub kinds: Vec<Kind>,
    /// When the problem was seen, in seconds since 1970.
    pub at: u64,
    /// The launcher's version and commit.
    pub launcher: String,
    /// What happened, in sentences: the cause first.
    pub what: Vec<String>,
    pub run: Option<RunFacts>,
    /// What the play log says of the PC and the run.
    pub log: LogFacts,
    /// What the launcher knows of the PC itself.
    pub pc: Pc,
    /// This run's figures, and else the last run kept before it (with its
    /// title).
    pub report: Option<FrameReport>,
    pub last_kept: Option<(String, FrameReport)>,
    pub mods: Result<Vec<String>, String>,
    pub switches: Result<Vec<(String, String)>, String>,
    /// The shader cache: its state in words, and its files and bytes.
    pub shaders: Option<String>,
    pub cache: Option<(u64, u64)>,
    pub autopilot: Result<Autopilot, String>,
    pub freezes: Result<FreezesPart, String>,
    /// The end of the play log: its name and lines (oldest first).
    pub log_tail: Result<(String, Vec<String>), String>,
}

/// The entry as it is built.
struct Out {
    text: String,
}

impl Out {
    fn section(&mut self, title: &str) {
        let _ = write!(self.text, "\n[{title}]\n");
    }

    fn row(&mut self, name: &str, value: &str) {
        let name = format!("{name}:");
        let width = VALUE_AT.max(name.chars().count() + 1);
        let _ = writeln!(self.text, "{name:<width$}{}", one_line(value));
    }

    fn line(&mut self, words: &str) {
        self.text.push_str(&one_line(words));
        self.text.push('\n');
    }
}

/// A value on one line: no line breaks or other control characters.
fn one_line(value: &str) -> String {
    value
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect::<String>()
        .trim_end()
        .to_owned()
}

/// `text` cut to at most `max` bytes at a character's edge.
pub fn cut(text: &str, max: usize) -> &str {
    if text.len() <= max {
        return text;
    }
    let mut end = max;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    &text[..end]
}

/// A log line as an entry keeps it: no control characters but tabs, at
/// most [`LINE_MAX`] characters.
pub fn kept_line(line: &str) -> String {
    let clean: String = crate::run::strip_ansi(line)
        .chars()
        .filter(|c| *c == '\t' || !c.is_control())
        .collect();
    if clean.chars().count() > LINE_MAX {
        let mut short: String = clean.chars().take(LINE_MAX).collect();
        short.push_str(" [cut]");
        short
    } else {
        clean
    }
}

/// An exit code as Windows people read it: the number and its hex.
pub fn code_words(code: i32) -> String {
    if (0..256).contains(&code) {
        code.to_string()
    } else {
        format!("{code} (0x{:08X})", code as u32)
    }
}

/// How a run ended, in words: after how long, and how.
pub fn ended_words(code: Option<i32>, seconds: u64, stopped: bool) -> String {
    let after = format!("{}:{:02}", seconds / 60, seconds % 60);
    let how = match (stopped, code) {
        (true, _) => "stopped from the launcher".to_owned(),
        (false, Some(0)) => "closed normally".to_owned(),
        (false, Some(c)) => format!("with an error (exit code {})", code_words(c)),
        (false, None) => "without an exit code".to_owned(),
    };
    format!("after {after}, {how}")
}

/// The figures of a run report, in a line.
fn figures(r: &FrameReport) -> String {
    let mut text = format!(
        "average {:.1} fps, 1% low {:.1} fps, 99th percentile {:.2} ms",
        r.average_fps, r.low1_fps, r.p99_ms
    );
    if let Some(v) = r.on_screen_fps {
        let _ = write!(text, ", about {v:.0} fps on screen");
    }
    if let Some(v) = r.card_busy {
        let _ = write!(text, ", card busy {v:.0}%");
    }
    if let Some(n) = r.compiled {
        let _ = write!(text, ", {} shaders compiled during the run", fmt::count(n));
    }
    text
}

/// The entry's text before it is stripped.
fn raw(f: &Facts) -> String {
    let mut out = Out {
        text: String::new(),
    };
    let main = f.kinds.first().copied().unwrap_or(Kind::Crash);
    let _ = writeln!(out.text, "{HEAD}{}: {} ====", f.id, main.word());
    let mut what = main.title().to_owned();
    let also: Vec<&str> = f.kinds.iter().skip(1).map(|k| k.title()).collect();
    if !also.is_empty() {
        let _ = write!(what, " (also: {})", also.join("; "));
    }
    out.row("what", &what);
    out.row("when", &runs::when(f.at));
    out.row(
        "ViceLarp",
        if f.launcher.is_empty() {
            "not known"
        } else {
            &f.launcher
        },
    );
    out.row(
        "larp",
        f.log
            .larp
            .as_deref()
            .unwrap_or("not in the log (no play log of this run, or it stopped first)"),
    );
    out.row("file", &f.file);

    out.section("What happened");
    if f.what.is_empty() {
        out.line("Nothing more is known than the line above.");
    }
    for line in &f.what {
        out.line(line);
    }
    match &f.run {
        Some(run) => {
            if let Some(kind) = &run.start_kind {
                out.row("start", kind);
            }
            out.row("game started", &runs::when(run.started));
            out.row("game ended", &run.ended);
        }
        None => out.row("game", "no run: this problem is not a game's"),
    }

    out.section("This PC");
    let g = f.log.gpu.as_deref().map(gpu);
    let card = f.pc.card.as_ref();
    let name = g
        .as_ref()
        .map(|g| g.name.clone())
        .filter(|n| !n.is_empty())
        .or_else(|| card.map(|c| c.name.clone()));
    out.row(
        "graphics card",
        name.as_deref()
            .unwrap_or("not known (no card found, and no play log says one)"),
    );
    let driver = g
        .as_ref()
        .and_then(|g| g.driver.clone())
        .or_else(|| card.and_then(crate::gpu::Card::driver_text));
    out.row(
        "driver",
        driver
            .as_deref()
            .unwrap_or("not known (Windows did not say, and no play log says it)"),
    );
    if let Some(mb) = g
        .as_ref()
        .and_then(|g| g.vram_mb)
        .or_else(|| card.map(|c| c.vram_mb))
    {
        out.row("video memory", &format!("{} MB", fmt::count(mb)));
    }
    match (&f.pc.windows, &f.log.os) {
        (Some(w), Some(os)) => {
            out.row("windows", w);
            out.row("as the game saw it", os);
        }
        (Some(w), None) | (None, Some(w)) => out.row("windows", w),
        (None, None) => out.row("windows", "not known (the registry did not say)"),
    }
    out.row(
        "processor",
        f.log
            .cpu
            .as_deref()
            .or(f.pc.cpu.as_deref())
            .unwrap_or("not known"),
    );
    match (&f.log.memory, f.pc.ram_gib) {
        (Some(m), _) => out.row("memory", m),
        (None, Some(gib)) => out.row("memory", &format!("{gib} GB of RAM")),
        (None, None) => out.row("memory", "not known"),
    }
    if let Some(hz) = f.pc.refresh_hz {
        out.row("display", &format!("{hz} Hz"));
    }
    for (name, value) in &f.pc.more {
        out.row(name, value);
    }

    out.section("Last run report");
    match (&f.report, &f.last_kept) {
        (Some(r), _) => out.row("this run", &figures(r)),
        (None, Some((title, r))) => {
            out.row(
                "this run",
                "no report: larp writes it as the game closes normally, and this run did not",
            );
            out.row("last run kept", &format!("{title}: {}", figures(r)));
        }
        (None, None) => out.row(
            "this run",
            "no report: larp writes it as the game closes normally, and no earlier run is kept",
        ),
    }

    out.section("Mods on");
    match &f.mods {
        Ok(names) if names.is_empty() => out.line("none"),
        Ok(names) => {
            for name in names.iter().take(LISTED_MAX) {
                // A mod's file name, never where it is.
                out.line(&format!(
                    "  {}",
                    name.rsplit(['\\', '/']).next().unwrap_or(name)
                ));
            }
            if names.len() > LISTED_MAX {
                out.line(&format!("  and {} more", names.len() - LISTED_MAX));
            }
        }
        Err(why) => out.line(&format!("not known: {why}")),
    }

    out.section("Settings the run started with");
    match &f.switches {
        Ok(switches) if switches.is_empty() => out.line("none kept"),
        Ok(switches) => {
            for (key, value) in switches.iter().take(LISTED_MAX) {
                out.line(&format!(
                    "  {}: {}",
                    runs::switch_label(key),
                    runs::words(key, value)
                ));
            }
        }
        Err(why) => out.line(&format!("not known: {why}")),
    }

    out.section("Shaders");
    out.row(
        "state",
        f.shaders
            .as_deref()
            .unwrap_or("not known (the launcher had not checked them)"),
    );
    match f.cache {
        Some((0, _)) => out.row("cache folder", "empty: nothing cached"),
        Some((files, bytes)) => out.row(
            "cache folder",
            &format!("{} in {} files", fmt::bytes(bytes), fmt::count(files)),
        ),
        None => out.row("cache folder", "not counted yet"),
    }

    out.section("Autopilot");
    match &f.autopilot {
        Ok(a) => {
            out.row("read", &format!("{}: {}", a.cause, a.what));
            out.row(
                "suggested",
                if a.suggested.is_empty() {
                    "nothing"
                } else {
                    &a.suggested
                },
            );
        }
        Err(why) => out.row("read", why),
    }

    match &f.freezes {
        Ok(part) => {
            out.section("Freezes (logs\\freezes.txt)");
            match &part.summary {
                Some(s) => {
                    out.row("summary", &s.headline);
                    for slow in &s.slows {
                        out.line(&format!("  {slow}"));
                    }
                    for cause in &s.causes {
                        out.line(&format!("  {cause}"));
                    }
                    if let Some(note) = &s.note {
                        out.line(note);
                    }
                }
                None => out.row("summary", "no long frame in this run"),
            }
            out.line("--- freezes.txt, as written ---");
            for line in cut(&part.text, FREEZES_MAX).lines() {
                out.line(&kept_line(line));
            }
            if part.text.len() > FREEZES_MAX {
                out.line(&format!(
                    "[cut: the file goes on past {} KB]",
                    FREEZES_MAX / 1024
                ));
            }
            out.line("--- end of freezes.txt ---");
        }
        Err(why) => {
            out.section("Freezes");
            out.line(why);
        }
    }

    match &f.log_tail {
        Ok((name, lines)) => {
            let shown = &lines[lines.len().saturating_sub(LOG_LINES)..];
            out.section(&format!("End of {name} (last {} lines)", shown.len()));
            let mut kept: Vec<String> = Vec::with_capacity(shown.len());
            let mut size = 0;
            // The newest lines are the ones kept when they do not all fit.
            for line in shown.iter().rev() {
                let line = kept_line(line);
                size += line.len() + 1;
                if size > LOG_PART_MAX {
                    break;
                }
                kept.push(line);
            }
            if kept.len() < shown.len() {
                out.line(&format!(
                    "[cut: only the last {} lines fit in {} KB]",
                    kept.len(),
                    LOG_PART_MAX / 1024
                ));
            }
            for line in kept.iter().rev() {
                out.text.push_str(line);
                out.text.push('\n');
            }
            out.line("--- end of the log ---");
        }
        Err(why) => {
            out.section("End of the play log");
            out.line(why);
        }
    }
    out.text
}

/// The entry's text: put together, stripped of personal details and of
/// each of `secrets`, held to [`ENTRY_MAX`], with its foot line.
pub fn text(f: &Facts, private: &Private, secrets: &[&str]) -> String {
    let foot = format!("{FOOT}{} ====\n", f.id);
    let stripped = strip_secrets(&raw(f), private, secrets);
    let room = ENTRY_MAX - foot.len() - 64;
    let mut out = if stripped.len() > room {
        let mut kept = cut(&stripped, room).to_owned();
        if let Some(nl) = kept.rfind('\n') {
            kept.truncate(nl + 1);
        }
        let _ = writeln!(kept, "[cut: the entry was over {} KB]", ENTRY_MAX / 1024);
        kept
    } else {
        stripped
    };
    out.push_str(&foot);
    out
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::testpc::strip::{COMPUTER, GAME_FOLDER, USER, USER_FOLDER};

    pub(crate) fn private() -> Private {
        Private {
            folders: vec![
                (r"C:\Users\Sam".into(), USER_FOLDER),
                (r"D:\Games\The Game".into(), GAME_FOLDER),
            ],
            user: Some("Sam".into()),
            computer: Some("DESKTOP-TEST".into()),
        }
    }

    fn report() -> FrameReport {
        FrameReport {
            average_fps: 118.2,
            p99_ms: 14.8,
            low1_fps: 76.3,
            on_screen_fps: None,
            compiled: Some(12),
            card_busy: Some(91.0),
            card_at_limit: Some(60.0),
            card_memory: None,
        }
    }

    pub(crate) fn facts() -> Facts {
        Facts {
            id: "0a1b2c3d".into(),
            file: "20261215-103100-crash-0a1b2c3d.txt".into(),
            kinds: vec![Kind::Crash, Kind::Autopilot],
            at: 1_797_330_660,
            launcher: "1.4.2, commit 0123456789ab".into(),
            what: vec!["The graphics card stopped responding (exit code 0x887A0006).".into()],
            run: Some(RunFacts {
                started: 1_797_328_860,
                ended: ended_words(Some(0x887A_0006_u32 as i32), 1800, false),
                start_kind: None,
            }),
            log: LogFacts {
                larp: Some("build v1.3.1-amd (AMD build), commit 0123456789ab".into()),
                os: Some("Windows 10.0 build 26100".into()),
                gpu: Some("AMD Radeon RX 9070 XT (vendor 0x1002, device 0x7550), driver 32.0.21001.9005, 16304 MB of its own memory".into()),
                ..LogFacts::default()
            },
            pc: Pc {
                windows: Some("Windows 11 24H2, build 26100.2605".into()),
                cpu: Some("AMD Ryzen 7 9700X".into()),
                ram_gib: Some(32),
                ..Pc::default()
            },
            report: Some(report()),
            last_kept: None,
            mods: Ok(vec!["Kerosene.asi".into(), r"C:\Users\Sam\mods\menu.dll".into()]),
            switches: Ok(vec![("frame_rate".into(), "144".into()), ("upscaler".into(), "fsr".into())]),
            shaders: Some("Already prepared for this build and driver.".into()),
            cache: Some((75_312, 1_288_490_188)),
            autopilot: Ok(Autopilot {
                cause: "The graphics card stopped responding".into(),
                what: "The driver took the card from the game (0x887A0006).".into(),
                suggested: "Use the Series S profile.".into(),
                crash: true,
                start: false,
            }),
            freezes: Ok(FreezesPart { summary: None, text: "version=1\nstate=lost\n".into() }),
            log_tail: Ok(("logs\\play.log".into(), vec!["INFO larp: started".into(), "ERROR larp: device removed".into()])),
        }
    }

    #[test]
    fn an_entry_has_every_field_the_owner_asked_for() {
        let text = text(&facts(), &private(), &[]);
        for want in [
            "==== ViceLarp problem 0a1b2c3d: crash ====",
            "what:               the game crashed (also: Autopilot warned about the run)",
            "when:               2026-12-15 10:31 UTC",
            "ViceLarp:           1.4.2, commit 0123456789ab",
            "larp:               build v1.3.1-amd (AMD build), commit 0123456789ab",
            "graphics card:      AMD Radeon RX 9070 XT",
            "driver:             32.0.21001.9005",
            "windows:            Windows 11 24H2, build 26100.2605",
            "The graphics card stopped responding (exit code 0x887A0006).",
            "game ended:         after 30:00, with an error (exit code -2005270522 (0x887A0006))",
            "this run:           average 118.2 fps, 1% low 76.3 fps, 99th percentile 14.80 ms",
            "  Kerosene.asi",
            "  menu.dll",
            "  Frame-rate cap: 144 fps",
            "state:              Already prepared for this build and driver.",
            "cache folder:       1.2 GB in 75,312 files",
            "suggested:          Use the Series S profile.",
            "state=lost",
            "ERROR larp: device removed",
            "==== end of problem 0a1b2c3d ====",
        ] {
            assert!(
                text.lines().any(|l| l == want) || text.contains(want),
                "{want:?} in\n{text}"
            );
        }
        assert!(
            !text.contains("Sam") && !text.contains(r"C:\Users"),
            "{text}"
        );
    }

    #[test]
    fn what_is_not_known_is_said_in_words() {
        let f = Facts {
            log: LogFacts::default(),
            pc: Pc::default(),
            report: None,
            mods: Err("the launcher was closed while this run played".into()),
            switches: Err("the launcher was closed while this run played".into()),
            shaders: None,
            cache: None,
            autopilot: Err("Autopilot did not read this run (the launcher was closed)".into()),
            freezes: Err("No freezes.txt was written for this run.".into()),
            log_tail: Err("No play log of this run was found.".into()),
            launcher: String::new(),
            ..facts()
        };
        let text = text(&f, &private(), &[]);
        for want in [
            "ViceLarp:           not known",
            "larp:               not in the log",
            "graphics card:      not known",
            "driver:             not known",
            "windows:            not known",
            "processor:          not known",
            "memory:             not known",
            "this run:           no report",
            "not known: the launcher was closed while this run played",
            "state:              not known",
            "cache folder:       not counted yet",
            "read:               Autopilot did not read this run",
            "No freezes.txt was written for this run.",
            "No play log of this run was found.",
        ] {
            assert!(text.contains(want), "{want:?} in\n{text}");
        }
        // The last run kept stands in for this run's figures.
        let f = Facts {
            report: None,
            last_kept: Some(("Run 22, ended 2026-12-15 09:00 UTC".into(), report())),
            ..facts()
        };
        let text = super::text(&f, &private(), &[]);
        assert!(text.contains("last run kept:      Run 22, ended 2026-12-15 09:00 UTC: average 118.2 fps, 1% low 76.3 fps"), "{text}");
    }

    #[test]
    fn the_whole_entry_is_stripped_the_tokens_too() {
        let token = format!("ghp_{}", "Zx9".repeat(12));
        let mut f = facts();
        f.what.push(
            r"Sam's PC DESKTOP-TEST at D:\Games\The Game\game.exe, sam@example.com, 192.168.1.5"
                .into(),
        );
        f.log_tail = Ok((
            "logs\\play.log".into(),
            vec![
                format!("[launcher] GH_TOKEN={token}"),
                "pasted Plain-Secret-Value".into(),
            ],
        ));
        let text = text(&f, &private(), &["Plain-Secret-Value"]);
        for gone in [
            "Sam",
            "DESKTOP-TEST",
            r"D:\Games",
            "example.com",
            "192.168",
            token.as_str(),
            "Plain-Secret-Value",
        ] {
            assert!(!text.contains(gone), "{gone:?} left in\n{text}");
        }
        for word in [
            USER,
            COMPUTER,
            GAME_FOLDER,
            "<e-mail>",
            "<network address>",
            "<token>",
        ] {
            assert!(text.contains(word), "{word}");
        }
    }

    #[test]
    fn a_fixture_of_every_detail_on_every_kind_of_path_is_stripped() {
        let classic = format!("{}{}", "ghp_", "A1b2C3d4E5f6G7h8I9j0K1l2M3n4O5p6Q7r8");
        let fine = format!("{}{}", "github_pat_", "11ABCDEFG0123456789_abcdefghijklmnopqrstuvwxyzWXYZ");
        let p = Private {
            folders: vec![
                (r"C:\Users\Sam".into(), USER_FOLDER),
                (r"D:\Games\The Game".into(), GAME_FOLDER),
                (r"\\server\share\Larp".into(), crate::testpc::strip::LARP_FOLDER),
            ],
            user: Some("Sam".into()),
            computer: Some("DESKTOP-TEST".into()),
        };
        let mut f = facts();
        f.log_tail = Ok((
            "logs\\play.log".into(),
            vec![
                r"loaded C:\Users\Sam\AppData\Local\x.dll and D:\Games\The Game\game.exe".into(),
                r"larp: \\server\share\Larp\bin\larp.exe, copy at \\nas\share\Users\Sam\backup".into(),
                format!("mail sam.smith@example.com from 192.168.1.20, GH_TOKEN={classic} and {fine}"),
                "Sam on DESKTOP-TEST".into(),
            ],
        ));
        let text = text(&f, &p, &[]);
        for gone in ["Sam", "DESKTOP-TEST", r"C:\Users", r"D:\Games", r"\\server\share\Larp", "example.com", "192.168", &classic, &fine] {
            assert!(!text.contains(gone), "{gone:?} left in\n{text}");
        }
        for kept in [
            r"loaded <user folder>\AppData\Local\x.dll and <game folder>\game.exe",
            r"larp: \\<larp folder>\bin\larp.exe, copy at \\nas\share\Users\<user>\backup",
            "mail <e-mail> from <network address>, GH_TOKEN=<token> and <token>",
            "<user> on <computer>",
        ] {
            assert!(text.contains(kept), "{kept:?} in\n{text}");
        }
    }

    #[test]
    fn the_logs_end_is_its_last_lines_each_cut() {
        let lines: Vec<String> = (0..1000)
            .map(|i| format!("line {i} {}", "x".repeat(if i == 999 { 2000 } else { 10 })))
            .collect();
        let f = Facts {
            log_tail: Ok(("logs\\play.log".into(), lines)),
            ..facts()
        };
        let text = text(&f, &private(), &[]);
        assert!(text.contains("[End of logs\\play.log (last 200 lines)]"));
        assert!(
            text.contains("line 800 ") && !text.contains("line 799 "),
            "the last 200 only"
        );
        let last = text
            .lines()
            .find(|l| l.starts_with("line 999 "))
            .expect("the newest line");
        assert!(
            last.ends_with(" [cut]") && last.chars().count() == LINE_MAX + " [cut]".len(),
            "{}",
            last.len()
        );
    }

    #[test]
    fn an_entry_never_grows_past_its_cap() {
        // Every part as large as it can be made.
        let long = "y".repeat(LINE_MAX);
        let f = Facts {
            what: (0..2000).map(|i| format!("cause {i} {long}")).collect(),
            freezes: Ok(FreezesPart {
                summary: None,
                text: "z\n".repeat(200_000),
            }),
            log_tail: Ok(("logs\\play.log".into(), vec![long.clone(); 5000])),
            mods: Ok((0..5000).map(|i| format!("mod{i}.asi")).collect()),
            ..facts()
        };
        let text = text(&f, &private(), &[]);
        assert!(text.len() <= ENTRY_MAX, "{} bytes", text.len());
        assert!(text.contains("[cut: the entry was over 200 KB]"));
        assert!(
            text.ends_with("==== end of problem 0a1b2c3d ====\n"),
            "the foot survives the cut"
        );
        // A modest entry is whole.
        let small = super::text(&facts(), &private(), &[]);
        assert!(!small.contains("[cut"));
    }

    #[test]
    fn freezes_txt_is_held_to_its_part() {
        let f = Facts {
            freezes: Ok(FreezesPart {
                summary: None,
                text: "freeze=at_ms=1\n".repeat(10_000),
            }),
            ..facts()
        };
        let text = text(&f, &private(), &[]);
        let part = text
            .split("--- freezes.txt, as written ---")
            .nth(1)
            .and_then(|t| t.split("--- end of freezes.txt ---").next())
            .unwrap();
        assert!(part.len() <= FREEZES_MAX + 200, "{}", part.len());
        assert!(part.contains("[cut: the file goes on past 48 KB]"));
    }

    #[test]
    fn exit_codes_read_as_windows_writes_them() {
        assert_eq!(code_words(1), "1");
        assert_eq!(
            code_words(0xC000_0005_u32 as i32),
            "-1073741819 (0xC0000005)"
        );
        assert_eq!(
            ended_words(Some(0), 65, false),
            "after 1:05, closed normally"
        );
        assert_eq!(
            ended_words(Some(1), 65, true),
            "after 1:05, stopped from the launcher"
        );
        assert_eq!(
            ended_words(None, 0, false),
            "after 0:00, without an exit code"
        );
    }
}
