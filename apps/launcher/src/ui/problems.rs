//! The window's side of problem reports (`crate::problems`): what a start
//! knew when it began, the entry written once it has ended, the queue sent
//! to the problems repo once the game has closed (never while it runs), and
//! the Tools page's "Problem reports" card: the token (pasted once, kept
//! sealed on this PC), Check, the last send, the queue, "Open
//! ProblemsLog.txt" and "Send problems" (a zip in Downloads).
//!
//! All the work is on one thread at a time (`Pending`), one job after the
//! other; the window only takes its result.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use eframe::egui::{self, vec2};

use super::App;
use super::theme::*;
use super::updates::Pending;
use super::less;
use super::widgets::{Icon, bad_line, button, card_with, chip, divider, icon_line, ok_line, setting};
use crate::fmt;
use crate::problems::detect::End;
use crate::problems::record::{self, Base, Recorded};
use crate::problems::upload::{self, Round, Sender, Stop, Transport};
use crate::problems::{pack, store, token};
use crate::run::Phase;
use crate::testpc::strip::Private;

/// What a start knew when it began, for its entry.
struct Started {
    at: u64,
    mods: Vec<String>,
    switches: Vec<(String, String)>,
    shaders: Option<String>,
    kind: Option<String>,
}

/// Work for the problems thread, in order.
enum Work {
    /// A start the window made has ended.
    Run(Box<record::Run>),
    /// A hunt round's run: looked at by its own card, only marked here.
    PassOver(u64),
    /// At the launcher's start: a run it did not see end.
    CatchUp(u64),
    /// An update failed: what it was doing, and why.
    Update(String, String),
    /// The queue sent (after a run's end, at the start, "Send now").
    Send,
}

/// What a job did.
#[derive(Default)]
struct Done {
    recorded: Option<Recorded>,
    round: Option<Round>,
    tail: Option<String>,
    token_error: Option<String>,
    queued: usize,
    logged: usize,
    clips: usize,
    tests: usize,
}

#[derive(Default)]
pub(super) struct ProblemsView {
    started: Option<Started>,
    job: Option<Pending<Done>>,
    waiting: Vec<Work>,
    sender: Arc<Mutex<Sender>>,
    /// The kept token's last four characters (none: none kept).
    tail: Option<String>,
    token_error: Option<String>,
    paste: String,
    check: Option<Pending<Result<String, String>>>,
    checked: Option<Result<String, String>>,
    /// The last send, in words: whether it went, and what it said.
    last: Option<Result<String, String>>,
    queued: usize,
    logged: usize,
    /// Freeze clips kept in game (Scroll Lock) that Send problems takes.
    clips: usize,
    /// Test my PC reports Send problems takes (the newest).
    tests: usize,
    zip: Option<Result<PathBuf, String>>,
    zipping: Option<Pending<Result<PathBuf, String>>>,
    #[cfg(feature = "preview")]
    previewed: bool,
}

impl ProblemsView {
    /// Something is being sent, packed or checked.
    pub(super) fn working(&self) -> bool {
        self.job.is_some() || self.zipping.is_some() || self.check.is_some()
    }

    /// A token is kept for sending problems to GitHub.
    pub(super) fn token_saved(&self) -> bool {
        self.tail.is_some()
    }

    /// No report is being zipped now.
    pub(super) fn can_zip(&self) -> bool {
        self.zipping.is_none()
    }
}

/// The send's result in words, for the card; none when nothing was tried.
pub fn round_words(round: &Round, at: &str) -> Option<Result<String, String>> {
    let sent = round.sent.len();
    let went = match sent {
        0 => String::new(),
        1 => format!("1 problem sent at {at}. "),
        n => format!("{n} problems sent at {at}. "),
    };
    match &round.stop {
        Stop::NoToken => None,
        Stop::Refused(words) => Some(Err(format!("{went}{words}"))),
        Stop::Later(_) | Stop::SessionCap if round.error.is_some() => Some(Err(format!(
            "{went}{} The rest is tried again after the game closes next.",
            round.error.as_deref().unwrap_or_default()
        ))),
        _ if sent > 0 => Some(Ok(went.trim_end().to_owned())),
        Stop::GameRunning => Some(Ok("Waiting for the game to close.".to_owned())),
        _ => round.error.clone().map(Err),
    }
}

/// The token kept on this PC, if any; why it could not be read.
fn kept_token() -> (Option<token::Token>, Option<String>) {
    let Some(path) = token::file() else {
        return (None, None);
    };
    match token::load(&path, &token::Dpapi) {
        Ok(t) => (t, None),
        Err(e) => (None, Some(e)),
    }
}

/// The network, as this build has it: WinHTTP on Windows; elsewhere (the
/// preview) nothing is sent.
fn transport() -> Box<dyn Transport> {
    #[cfg(windows)]
    {
        Box::new(crate::problems::winhttp::WinHttp)
    }
    #[cfg(not(windows))]
    {
        struct Off;
        impl Transport for Off {
            fn send(&mut self, _: &upload::Request, _: &token::Token) -> Result<upload::Response, String> {
                Err("problem reports are sent from Windows only".into())
            }
        }
        Box::new(Off)
    }
}

impl App {
    /// What the problems thread needs of the window: the logs and Larp
    /// folders, the game folder, the card and the display's rate.
    fn problems_base_parts(&self) -> (PathBuf, PathBuf, String, Option<crate::gpu::Card>, Option<u32>) {
        (
            self.paths.logs(),
            self.paths.root.clone(),
            self.settings.game_dir.clone(),
            self.card.clone(),
            self.refresh_hz,
        )
    }

    /// At the launcher's start: a run it did not see end, then the queue.
    pub(super) fn problems_at_start(&mut self) {
        self.problems.waiting.push(Work::CatchUp(fmt::now()));
        self.problems.waiting.push(Work::Send);
        self.problems_next();
    }

    /// A start is made (after its switches were read): what it begins with.
    pub(super) fn problems_at_launch(&mut self, kind: Option<&str>) {
        let mods = if kind.is_none() && self.mods_load() {
            self.mods.iter().filter(|m| m.enabled).map(|m| m.display.clone()).collect()
        } else {
            Vec::new()
        };
        self.problems.started = Some(Started {
            at: fmt::now(),
            mods,
            switches: self.run_switches.clone().unwrap_or_default(),
            shaders: Some(self.prepcard.shaders_words(false, &self.settings)),
            kind: kind.map(str::to_owned),
        });
    }

    /// A start's end, once (`follow_phase`): its entry when it had a
    /// problem, then the queue sent. `read`: Autopilot read this run (its
    /// notice is this run's).
    pub(super) fn problems_after_start(&mut self, phase: &Phase, hunt: bool, read: bool) {
        let Some(s) = self.problems.started.take() else {
            return;
        };
        let end = match phase {
            Phase::Ended { code, after, .. } => End::Ran {
                code: *code,
                seconds: after.as_secs(),
                stopped: self.game.stopped(),
            },
            Phase::Failed(why) => End::Failed(why.clone()),
            // Called off before the game started.
            _ => return,
        };
        if hunt {
            self.problems.waiting.push(Work::PassOver(s.at));
            self.problems_next();
            return;
        }
        let report = self.game.report();
        let last_kept = self
            .settings
            .runs
            .last()
            .filter(|_| report.is_none())
            .map(|r| (format!("Run {}, ended {}", r.number, crate::runs::when(r.ended)), r.report));
        let autopilot = match (read, self.autopilot_said()) {
            (true, Some(said)) => Ok(said),
            (true, None) => Err("Autopilot had nothing to say about this run.".to_owned()),
            (false, _) => Err("Autopilot reads normal runs that got going only.".to_owned()),
        };
        let run = record::Run {
            launched_at: s.at,
            end,
            start_kind: s.kind,
            report,
            last_kept,
            mods: Ok(s.mods),
            switches: Ok(s.switches),
            shaders: s.shaders,
            cache: self.cache_stats().map(|c| (c.files, c.bytes)),
            autopilot,
        };
        self.problems.waiting.push(Work::Run(Box::new(run)));
        self.problems.waiting.push(Work::Send);
        self.problems_next();
    }

    /// An update failed (`updates`): its entry. Sent once no game runs.
    pub(super) fn problems_failed_update(&mut self, what: &str, why: &str) {
        self.problems.waiting.push(Work::Update(what.to_owned(), why.to_owned()));
        self.problems.waiting.push(Work::Send);
        self.problems_next();
    }

    /// Starts the next job when none runs.
    fn problems_next(&mut self) {
        if self.problems.job.is_some() || self.problems.waiting.is_empty() {
            return;
        }
        let work = self.problems.waiting.remove(0);
        let (logs, root, game_dir, card, hz) = self.problems_base_parts();
        let game = Arc::clone(&self.game);
        let sender = Arc::clone(&self.problems.sender);
        self.problems.job = Pending::spawn("problems", self.wake.clone(), move || {
            #[cfg(windows)]
            crate::problems::winhttp::lower_priority();
            let (token, token_error) = kept_token();
            let running = || {
                game.phase().busy() || crate::live::read(&logs, 0, std::time::SystemTime::now()).is_some()
            };
            let base = || Base {
                logs: logs.clone(),
                pc: crate::testpc::collect::this_pc(card.clone(), hz),
                private: Private::of_this_pc(&game_dir, &root),
                secrets: token.iter().map(|t| t.secret().to_owned()).collect(),
            };
            let now = fmt::now();
            let mut done = Done {
                tail: token.as_ref().map(token::Token::tail),
                token_error,
                ..Done::default()
            };
            match work {
                Work::Run(run) => done.recorded = Some(record::after_run(&base(), *run, now)),
                Work::PassOver(at) => record::pass_over(&logs, at),
                // A game still running from before is left alone: its end is
                // looked at once it has closed (at the next start).
                Work::CatchUp(session) if !running() => {
                    done.recorded = Some(record::catch_up(&base(), session, now));
                }
                Work::CatchUp(_) => {}
                Work::Update(what, why) => done.recorded = Some(record::failed_update(&base(), &what, &why, now)),
                Work::Send => {
                    let mut net = transport();
                    let mut s = sender.lock().unwrap_or_else(|e| e.into_inner());
                    done.round = Some(s.round(&logs, upload::REPO, token.as_ref(), &running, net.as_mut(), now));
                }
            }
            done.queued = store::queued(&logs).len();
            done.logged = store::count(&logs);
            done.clips = larp_core::freezeclip::clips_in(&logs).len().min(larp_core::freezeclip::KEEP);
            done.tests = pack::test_reports(&logs).len();
            done
        });
    }

    /// Every frame: a job's result taken, the next started.
    pub(super) fn poll_problems(&mut self) {
        #[cfg(feature = "preview")]
        self.problems_preview();
        if let Some(z) = self.problems.zipping.as_ref().and_then(Pending::take) {
            self.problems.zipping = None;
            self.problems.zip = Some(z);
        }
        if let Some(c) = self.problems.check.as_ref().and_then(Pending::take) {
            self.problems.check = None;
            self.problems.checked = Some(c);
        }
        let Some(done) = self.problems.job.as_ref().and_then(Pending::take) else {
            return;
        };
        self.problems.job = None;
        let p = &mut self.problems;
        (p.tail, p.token_error, p.queued, p.logged) = (done.tail, done.token_error, done.queued, done.logged);
        (p.clips, p.tests) = (done.clips, done.tests);
        if let Some(Recorded::Failed(why)) = &done.recorded {
            p.last = Some(Err(why.clone()));
        }
        if let Some(words) = done.round.as_ref().and_then(|r| round_words(r, &crate::runs::when(fmt::now()))) {
            p.last = Some(words);
        }
        self.problems_next();
    }

    /// Keeps the pasted token, sealed, and forgets the pasted text.
    fn problems_save_token(&mut self) {
        let pasted = std::mem::take(&mut self.problems.paste);
        let saved = token::Token::parse(&pasted).and_then(|t| {
            let path = token::file().ok_or("A token is kept on Windows only.")?;
            token::save(&path, &self.paths.root, &t, &token::Dpapi)?;
            Ok(t.tail())
        });
        let mut bytes = pasted.into_bytes();
        bytes.iter_mut().for_each(|b| *b = 0);
        match saved {
            Ok(tail) => {
                self.problems.tail = Some(tail);
                self.problems.token_error = None;
                self.problems.checked = None;
                self.problems.waiting.push(Work::Send);
                self.problems_next();
            }
            Err(e) => self.problems.token_error = Some(e),
        }
    }

    fn problems_clear_token(&mut self) {
        let cleared = token::file().map_or(Ok(()), |p| token::remove(&p));
        match cleared {
            Ok(()) => {
                self.problems.tail = None;
                self.problems.checked = None;
                self.problems.token_error = None;
            }
            Err(e) => self.problems.token_error = Some(e),
        }
    }

    /// Check: a GET of the repo with the kept token.
    fn problems_check(&mut self) {
        if self.problems.check.is_some() {
            return;
        }
        self.problems.checked = None;
        self.problems.check = Pending::spawn("problems-check", self.wake.clone(), || {
            let (Some(t), _) = kept_token() else {
                return Err("No token is saved.".to_owned());
            };
            let answer = transport().send(&upload::check(upload::REPO), &t);
            upload::check_words(upload::REPO, answer, &t)
        });
    }

    /// Tools > Help's "Make a report": the zip in Downloads (on a thread:
    /// the log is stripped once more), and the folder opened.
    pub(super) fn problems_zip(&mut self) {
        if self.problems.zipping.is_some() {
            return;
        }
        let logs = self.paths.logs();
        let (game_dir, root) = (self.settings.game_dir.clone(), self.paths.root.clone());
        let card = self.card.as_ref().map(|c| c.summary());
        let runs = crate::runs::all_kept(crate::VERSION, card.as_deref(), &self.settings.runs);
        self.problems.zip = None;
        self.problems.zipping = Pending::spawn("problems-zip", self.wake.clone(), move || {
            let to = crate::update::downloads().filter(|d| d.is_dir()).unwrap_or_else(|| logs.clone());
            let private = Private::of_this_pc(&game_dir, &root);
            let (token, _) = kept_token();
            let secrets: Vec<&str> = token.iter().map(token::Token::secret).collect();
            let saved = pack::save(&logs, &to, &private, &secrets, fmt::now(), runs.as_deref());
            if let Ok(path) = &saved {
                crate::run::open(path.parent().unwrap_or(&to));
            }
            saved
        });
    }

    /// The Tools page's card.
    pub(super) fn problems_card(&mut self, ui: &mut egui::Ui) {
        let p = &self.problems;
        let log = self.paths.logs().join(store::LOG_FILE);
        let has_log = p.logged > 0 || log.is_file();
        let tail = p.tail.clone();
        let sending = p.job.is_some();
        let checking = p.check.is_some();
        let can_zip = p.can_zip();
        let report_words = self.report_words();
        let mut act = None;
        card_with(
            ui,
            Icon::Log,
            "Problem reports",
            |ui| {
                if tail.is_some() {
                    chip(ui, "Sending on", GOOD);
                }
            },
            |ui| {
                let logged = match self.problems.logged {
                    0 => "No problem logged yet.".to_owned(),
                    1 => "1 problem logged.".to_owned(),
                    n => format!("{n} problems logged."),
                };
                setting(
                    ui,
                    "Problems log",
                    &format!(
                        "{logged} To send them, Make a report saves a zip. Each crash, freeze, failed start, failed \
                         update and Autopilot warning is written to logs\\ProblemsLog.txt, your user name, folders, \
                         e-mail and tokens taken out first."
                    ),
                    |ui| {
                        if button(ui, Some(Icon::Folder), "Make a report", true, can_zip)
                            .on_hover_text(report_words.as_str())
                            .clicked()
                        {
                            act = Some(Act::Zip);
                        }
                        if button(ui, Some(Icon::Log), "Open ProblemsLog.txt", false, has_log).clicked() {
                            act = Some(Act::OpenLog);
                        }
                    },
                );
                self.problems_zip_line(ui);
                // The token's row once one is kept (and for the rest of the
                // session after Clear, so it can be saved again), with
                // "Show advanced options", or as the palette leads to it.
                if !less::shown(ui.ctx(), &["Send to GitHub"], tail.is_some(), self.settings.prefs.all_options) {
                    return;
                }
                divider(ui);
                let about = match &tail {
                    Some(t) => format!(
                        "Token …{t} is saved on this PC only, sealed for your Windows user. Problems go to {} \
                         after the game has closed, never while it runs.",
                        upload::REPO
                    ),
                    None => format!(
                        "For ViceLarp's owner only. Leave it empty and use Make a report above. The owner's token is a \
                         fine-grained one for {} only, with Contents: Read and write; it stays on this PC, never in a \
                         zip, a backup or a release.",
                        upload::REPO
                    ),
                };
                setting(ui, "Send to GitHub", &about, |ui| {
                    if tail.is_some() {
                        if button(ui, None, "Clear", false, true).on_hover_text("Deletes the saved token").clicked() {
                            act = Some(Act::Clear);
                        }
                        if button(ui, None, if checking { "Checking…" } else { "Check" }, false, !checking)
                            .on_hover_text("Asks GitHub whether the token reaches the repo")
                            .clicked()
                        {
                            act = Some(Act::Check);
                        }
                    } else {
                        let ready = !self.problems.paste.trim().is_empty();
                        if button(ui, None, "Save", true, ready).clicked() {
                            act = Some(Act::Save);
                        }
                        let edit = ui.add(
                            egui::TextEdit::singleline(&mut self.problems.paste)
                                .password(true)
                                .desired_width(ui.available_width().min(220.0))
                                .font(mono(13.0))
                                .margin(vec2(10.0, 7.0))
                                .hint_text("github_pat_…"),
                        );
                        if edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) && ready {
                            act = Some(Act::Save);
                        }
                    }
                });
                ui.add_space(2.0);
                let p = &self.problems;
                let waiting = match p.queued {
                    0 => "Nothing waits to be sent.".to_owned(),
                    1 => "1 problem waits to be sent.".to_owned(),
                    n => format!("{n} problems wait to be sent."),
                };
                // One status line, the most pressing first: the row stays
                // the same height whatever it says.
                if let Some(e) = &p.token_error {
                    bad_line(ui, e);
                } else if let Some(Err(e)) = &p.checked {
                    bad_line(ui, e);
                } else if let Some(Ok(w)) = &p.checked {
                    ok_line(ui, w);
                } else if let Some(Err(e)) = &p.last {
                    bad_line(ui, e);
                } else if sending {
                    icon_line(ui, Icon::Clock, &format!("Working… {waiting}"), SOFT);
                } else if let Some(Ok(w)) = &p.last {
                    ok_line(ui, &format!("{w} {waiting}"));
                } else if tail.is_none() && p.queued > 0 {
                    icon_line(ui, Icon::Info, "You need no token: Make a report above saves a zip to send.", SOFT);
                } else {
                    icon_line(ui, Icon::Info, &waiting, WEAK);
                }
            },
        );
        match act {
            Some(Act::OpenLog) => crate::run::edit(&log),
            Some(Act::Zip) => self.problems_zip(),
            Some(Act::Save) => self.problems_save_token(),
            Some(Act::Clear) => self.problems_clear_token(),
            Some(Act::Check) => self.problems_check(),
            None => {}
        }
    }

    /// What Make a report says on Tools > Help (what goes in the zip).
    pub(super) fn report_words(&self) -> String {
        send_words(self.problems.clips, self.settings.runs.len(), self.problems.tests)
    }

    /// Under either Make a report: the zip being made, or where it was saved.
    pub(super) fn problems_zip_line(&self, ui: &mut egui::Ui) {
        if self.problems.zipping.is_some() {
            icon_line(ui, Icon::Clock, "Making the zip…", SOFT);
            return;
        }
        match &self.problems.zip {
            Some(Ok(path)) => ok_line(
                ui,
                &format!(
                    "Saved {} in {}.",
                    path.file_name().map_or_else(String::new, |n| n.to_string_lossy().into_owned()),
                    path.parent().map_or_else(String::new, |d| crate::testpc::strip::strip(
                        &d.display().to_string(),
                        &Private::of_this_pc("", &self.paths.root)
                    ))
                ),
            ),
            Some(Err(e)) => bad_line(ui, e),
            None => {}
        }
    }

    /// The preview's card states, for screenshots
    /// (`LARPCITY_PREVIEW_PROBLEMS`: `token`, `error` or `zip`).
    #[cfg(feature = "preview")]
    fn problems_preview(&mut self) {
        if self.problems.previewed {
            return;
        }
        let Ok(state) = std::env::var("LARPCITY_PREVIEW_PROBLEMS") else {
            return;
        };
        if self.problems.job.is_some() {
            return;
        }
        self.problems.previewed = true;
        let p = &mut self.problems;
        match state.as_str() {
            "token" => {
                (p.tail, p.queued, p.logged) = (Some("WXYZ".into()), 0, 3);
                p.last = Some(Ok("2 problems sent at 14:05.".into()));
            }
            "error" => {
                (p.tail, p.queued, p.logged) = (Some("WXYZ".into()), 2, 3);
                let r = upload::Response {
                    status: 404,
                    body: r#"{"message":"Not Found"}"#.into(),
                };
                let t = token::Token::parse(&format!("{}{}", "github_pat_", "PREVIEW0123456789_abcdefghijWXYZ"))
                    .expect("a token's form");
                p.checked = Some(upload::check_words(upload::REPO, Ok(r), &t));
            }
            "zip" => {
                (p.queued, p.logged) = (2, 2);
                let to = crate::update::downloads().unwrap_or_default();
                p.zip = Some(Ok(to.join(pack::zip_name(fmt::now()))));
            }
            _ => {}
        }
    }
}

/// What a click on the card asks for, done once it is drawn.
enum Act {
    OpenLog,
    Zip,
    Save,
    Clear,
    Check,
}

/// What the Send problems row says, with the freeze clips kept in game
/// (Scroll Lock), the runs kept and the Test my PC reports it takes, when
/// there are some.
fn send_words(clips: usize, runs: usize, tests: usize) -> String {
    let mut text = "Saves your last two runs' game logs and the problems logged, your details taken out, in a zip \
                    in Downloads and opens the folder: drop it into the chat."
        .to_owned();
    match clips {
        0 => {}
        1 => text.push_str(" With the freeze clip Scroll Lock kept in game."),
        n => text.push_str(&format!(" With the {n} freeze clips Scroll Lock kept in game.")),
    }
    let mut played = Vec::new();
    match runs {
        0 => {}
        1 => played.push("the frame rate of the run kept".to_owned()),
        r => played.push(format!("the frame rates of the {r} runs kept")),
    }
    match tests {
        0 => {}
        1 => played.push("your newest Test my PC report".to_owned()),
        t => played.push(format!("your {t} newest Test my PC reports")),
    }
    if !played.is_empty() {
        text.push_str(&format!(" How it played goes in too: {}.", played.join(" and ")));
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Who isn't the owner is not asked for a token, and has the zip's button in the same card.
    #[test]
    fn the_card_asks_only_the_owner_for_a_token() {
        let src = include_str!("problems.rs");
        let card = src.split_once("fn problems_card(").and_then(|(_, r)| r.split_once("fn report_words(")).unwrap().0;
        let zip = card.find("\"Make a report\"").expect("the zip's button");
        let token = card.find("For ViceLarp's owner only. Leave it empty").expect("whose the token is");
        assert!(zip < token && card.contains("Act::Zip) => self.problems_zip()"));
        assert!(!card.contains("Paste a"));
    }

    fn round(sent: usize, stop: Stop, error: Option<&str>) -> Round {
        Round {
            sent: (0..sent).map(|i| format!("{i}")).collect(),
            stop,
            error: error.map(str::to_owned),
        }
    }

    #[test]
    fn send_problems_says_the_freeze_clips_it_takes() {
        let none = send_words(0, 0, 0);
        assert!(none.ends_with("drop it into the chat."), "unchanged without a clip: {none}");
        assert!(!none.contains("clip"));
        assert!(send_words(1, 0, 0).ends_with("With the freeze clip Scroll Lock kept in game."));
        assert!(send_words(3, 0, 0).ends_with("With the 3 freeze clips Scroll Lock kept in game."));
    }

    #[test]
    fn send_problems_says_it_takes_how_the_game_played() {
        assert!(send_words(0, 1, 0).ends_with("How it played goes in too: the frame rate of the run kept."));
        assert!(send_words(0, 0, 2).ends_with("How it played goes in too: your 2 newest Test my PC reports."));
        let both = send_words(1, 8, 1);
        assert!(
            both.ends_with(
                "With the freeze clip Scroll Lock kept in game. How it played goes in too: the frame rates of \
                 the 8 runs kept and your newest Test my PC report."
            ),
            "{both}"
        );
    }

    #[test]
    fn a_send_says_what_went_and_what_waits() {
        assert_eq!(round_words(&round(0, Stop::NoToken, None), "14:05"), None);
        assert_eq!(round_words(&round(0, Stop::Done, None), "14:05"), None);
        assert_eq!(
            round_words(&round(2, Stop::Done, None), "14:05"),
            Some(Ok("2 problems sent at 14:05.".into()))
        );
        assert_eq!(
            round_words(&round(0, Stop::GameRunning, None), "14:05"),
            Some(Ok("Waiting for the game to close.".into()))
        );
        assert_eq!(
            round_words(&round(1, Stop::Later(Some(9)), Some("Can't reach GitHub: offline")), "14:05"),
            Some(Err(
                "1 problem sent at 14:05. Can't reach GitHub: offline The rest is tried again after the game closes next."
                    .into()
            ))
        );
        assert_eq!(
            round_words(&round(0, Stop::Refused("Can't reach the repo.".into()), None), "14:05"),
            Some(Err("Can't reach the repo.".into()))
        );
    }

    #[test]
    fn the_token_is_kept_out_of_the_larp_folder_and_its_exports() {
        // The exports (the release zip, an update's backup, settings
        // backups, Copy my setup, Send problems) are all made of the Larp
        // folder's files: the token is never among them.
        let home = crate::problems::store::tests::scratch("ui-token-home");
        let root = home.join("Larp");
        std::fs::create_dir_all(root.join("logs")).unwrap();
        let t = crate::problems::token::tests::fake();
        let path = home.join("AppData").join("Local").join(token::DIR).join(token::FILE);
        token::save(&path, &root, &t, &crate::problems::token::tests::Flip).unwrap();
        assert!(!token::is_inside(&path, &root));
        let mut found = Vec::new();
        let mut dirs = vec![root.clone()];
        while let Some(d) = dirs.pop() {
            for e in std::fs::read_dir(&d).unwrap().flatten() {
                if e.path().is_dir() {
                    dirs.push(e.path());
                } else {
                    found.push(e.path());
                }
            }
        }
        assert!(found.iter().all(|f| !f.ends_with(token::FILE)), "{found:?}");
        // Send problems' zip strips a token wherever it shows.
        std::fs::write(root.join("logs").join(store::LOG_FILE), format!("pasted {}\r\n", t.secret())).unwrap();
        let zip = pack::save(&root.join("logs"), &home, &Private::default(), &[t.secret()], 1_797_330_700, None).unwrap();
        let bytes = std::fs::read(&zip).unwrap();
        let (mut z, entries) = crate::update::zip::Zip::open(&zip).unwrap();
        let text: String = entries.iter().map(|e| String::from_utf8(z.read(e, 1 << 20).unwrap()).unwrap()).collect();
        assert!(!text.contains(t.secret()) && text.contains("<token>"), "{text}");
        assert!(!String::from_utf8_lossy(&bytes).contains(t.secret()));
        let _ = std::fs::remove_dir_all(&home);
    }
}
