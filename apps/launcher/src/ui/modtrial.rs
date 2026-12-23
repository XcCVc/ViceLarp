//! Mods from the library that ViceLarp has not checked, in the window
//! (`crate::modget`, `crate::trial`): asking GitHub for a mod's releases
//! when Info or Download is pressed, the download into the quarantine, the
//! one confirmation sheet, the install with its checkpoint, and on the Play
//! page the notice after a crash turned a mod on trial off.
//!
//! Nothing here happens by itself but three things: a normal run's end is
//! read once ([`App::trial_after_run`]), the start reads the notes
//! ([`App::trial_at_start`]), and the start asks GitHub about the mods
//! installed from the library, every [`WATCH_EVERY_SECS`] at most, for
//! newer releases ([`App::trial_watch`]; not when GitHub checks are off).
//! Otherwise GitHub is asked only on a click, and never while the game runs.

use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use eframe::egui::{self, Color32, Id, Label, RichText, vec2};

use super::theme::*;
use super::updates::Pending;
use super::widgets::{Icon, NoticeTone, bad_line, button, copy_button, icon_line, notice, notice_with, warn_line};
use super::{App, RunKind, anim};
use crate::fmt;
use crate::hunt;
use crate::modget::{self, Answer, Prepared, Release};
use crate::modlib::{self as lib, Entry};
use crate::modwarn::{self, Severity, Warning};
use crate::run::Phase;
use crate::trial::{self, Presence, RunEnd, Stage};

/// What GitHub said of a mod's releases, this session.
#[derive(Clone)]
pub(super) enum Rel {
    Known(Vec<Release>),
    Limited,
    Gone,
    Failed(String),
}

/// A question to GitHub waiting its turn: one is asked at a time.
struct Ask {
    id: u64,
    repo: String,
    /// Download its file once the answer is in.
    then_download: bool,
}

/// What Download is doing.
#[derive(Default)]
enum Flow {
    #[default]
    Idle,
    Downloading {
        id: u64,
        progress: Arc<Mutex<(u64, Option<u64>)>>,
        cancel: Arc<AtomicBool>,
        done: Pending<Result<Prepared, String>>,
    },
    /// The confirmation sheet.
    Review {
        id: u64,
        name: String,
        warnings: Vec<Warning>,
        prepared: Box<Prepared>,
    },
    Installing {
        id: u64,
        repo: String,
        tag: String,
        done: Pending<Result<trial::Installed, String>>,
    },
}

#[derive(Default)]
pub(super) struct TrialView {
    state: trial::State,
    /// The notes cannot be used this session.
    blocked: Option<String>,
    /// What the start did, for the Play page.
    notes: Vec<String>,
    releases: HashMap<u64, Rel>,
    asking: Option<(Ask, Pending<Answer>, Arc<AtomicBool>)>,
    queue: VecDeque<Ask>,
    flow: Flow,
    /// Why the last Download of a mod stopped.
    failed: Option<(u64, String)>,
    /// The Info panel open, and the one closing.
    pub(super) open: Option<u64>,
    pub(super) closing: Option<u64>,
    /// The notice asks "Put your saves back?".
    confirm_saves: bool,
    /// The mod a crash named (its id and repo): offered to be turned off.
    suspect: Option<(u64, String)>,
    /// A preview's stand-in (`LARPCITY_PREVIEW_MODTRIAL`): nothing on the
    /// disk is read or touched, and its mods count as on.
    preview: bool,
    /// Bumped when what the rows show of installed mods changed.
    pub(super) version: u64,
    /// The start's look for newer releases is under way: once its answers
    /// are in, what it found is said once.
    watching: bool,
}

/// Seconds between the start's looks for newer releases of installed
/// mods: a few questions to GitHub twice a day at most, well inside its
/// limit without an account (60 an hour).
pub(super) const WATCH_EVERY_SECS: u64 = 12 * 3600;

/// Whether the start's look is due: never made, the clock set back, or
/// [`WATCH_EVERY_SECS`] past.
pub(super) fn watch_due(last: u64, now: u64) -> bool {
    last == 0 || now < last || now - last >= WATCH_EVERY_SECS
}

/// An installed library mod with a newer release on GitHub.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Newer {
    pub(super) id: u64,
    pub(super) repo: String,
    /// Its shown name.
    pub(super) name: String,
    /// The tag installed, and the newer one.
    pub(super) have: String,
    pub(super) out: String,
    /// Its mod files, as places under the mods folder.
    pub(super) files: Vec<String>,
}

impl Newer {
    /// The words on its row under Your mods (Glass).
    pub(super) fn row_words(&self) -> String {
        format!(
            "{} is out (you have {}). Update puts it on trial again, with a new checkpoint.",
            self.out, self.have
        )
    }
}

/// What the start's look says once its answers are in: nothing when no
/// installed mod has a newer release.
pub(super) fn watch_words(newer: &[Newer]) -> Option<String> {
    match newer {
        [] => None,
        [one] => Some(format!("{} {} is out (you have {}): Mods, Update", one.name, one.out, one.have)),
        [first, rest @ ..] => Some(format!(
            "Newer releases are out for {} and {} more: Mods, Update",
            first.name,
            rest.len()
        )),
    }
}

/// Whether `path`, a mod file as the Mods list has it (turned off or not),
/// is `rel`, one of a record's files under `mods_dir` (`/` between parts).
/// Read from the names only: nothing on the disk is looked at.
pub(super) fn is_file_of(mods_dir: &Path, path: &Path, rel: &str) -> bool {
    let Ok(under) = path.strip_prefix(mods_dir) else {
        return false;
    };
    let mut name = under.components().map(|c| c.as_os_str().to_string_lossy()).collect::<Vec<_>>().join("/");
    if name.get(name.len().saturating_sub(4)..).is_some_and(|t| t.eq_ignore_ascii_case(".off")) {
        name.truncate(name.len() - 4);
    }
    name.eq_ignore_ascii_case(rel)
}

/// What [`TrialView::wanting`] counts.
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub(super) struct Wanting {
    pub(super) updates: usize,
    pub(super) crashed: usize,
}

impl Wanting {
    pub(super) fn total(self) -> usize {
        self.updates + self.crashed
    }

    /// The badge's tooltip: "2 updates · 1 turned off after a crash".
    pub(super) fn words(self) -> String {
        let mut parts = Vec::new();
        match self.updates {
            0 => {}
            1 => parts.push("1 update".to_owned()),
            n => parts.push(format!("{n} updates")),
        }
        if self.crashed > 0 {
            parts.push(format!("{} turned off after a crash", self.crashed));
        }
        parts.join(" · ")
    }
}

/// A mod's row, as far as installs go.
#[derive(Clone, Default)]
pub(super) struct Smart {
    /// In the mods folder: on or off, its tag, and its trial ("1 of 2").
    pub(super) installed: Option<(bool, String, Option<String>)>,
    /// Its files are gone from the mods folder.
    pub(super) gone: bool,
    /// A newer release's tag.
    pub(super) update: Option<String>,
    /// What is under way for it.
    pub(super) busy: Option<String>,
    /// Why Download cannot be pressed.
    pub(super) blocked: Option<String>,
    pub(super) warnings: Vec<Warning>,
    pub(super) failed: Option<String>,
}

pub(super) fn severity_colour(s: Severity) -> Color32 {
    match s {
        Severity::Note => WEAK,
        Severity::Caution => WARN,
        Severity::Stop => BAD,
    }
}

impl TrialView {
    fn record(&self, e: &Entry) -> Option<usize> {
        self.state.find(e.repo.id, &e.repo.full_name)
    }

    /// The installed mods that want something: a newer release known, or
    /// a crash turned it off and the player has not answered. For the
    /// sidebar's badge on Mods (Glass).
    pub(super) fn wanting(&self) -> Wanting {
        let mut w = Wanting::default();
        for r in &self.state.mods {
            if r.crashed_off {
                w.crashed += 1;
            }
            if self.newer_tag(r).is_some() {
                w.updates += 1;
            }
        }
        w
    }

    /// The newer release's tag GitHub offers for an installed mod, once
    /// asked this session.
    fn newer_tag<'a>(&'a self, r: &trial::Record) -> Option<&'a str> {
        let name = r.repo.rsplit('/').next().unwrap_or(&r.repo);
        match self.releases.get(&r.id) {
            Some(Rel::Known(rels)) => modget::pick_release(rels, name).map(|(rel, _)| rel.tag.as_str()).filter(|t| *t != r.tag),
            _ => None,
        }
    }

    /// The installed mods with a newer release known: what the Your mods
    /// rows and the start's look say.
    pub(super) fn newer(&self) -> Vec<Newer> {
        self.state
            .mods
            .iter()
            .filter_map(|r| {
                Some(Newer {
                    id: r.id,
                    repo: r.repo.clone(),
                    name: r.name.clone(),
                    have: r.tag.clone(),
                    out: self.newer_tag(r)?.to_owned(),
                    files: r.mod_files().cloned().collect(),
                })
            })
            .collect()
    }

    /// What is known of a mod's release now, for its sign
    /// ([`crate::sandboxed::holds`]): the file GitHub's newest release
    /// offers, once asked, and a download's SHA-256 (under review, or
    /// installed).
    pub(super) fn live<'a>(&'a self, e: &Entry) -> crate::sandboxed::Live<'a> {
        let release = match self.releases.get(&e.repo.id) {
            Some(Rel::Known(r)) => Some(modget::pick_release(r, e.repo.name()).and_then(|(rel, c)| {
                let a = &rel.assets[c.pick?];
                Some((rel.tag.as_str(), a.name.as_str(), a.digest.as_deref()))
            })),
            _ => None,
        };
        let downloaded = match &self.flow {
            Flow::Review { id, prepared, .. } if *id == e.repo.id => Some(prepared.sha256.as_str()),
            _ => self.record(e).map(|i| self.state.mods[i].sha256.as_str()),
        };
        crate::sandboxed::Live { release, downloaded }
    }

    pub(super) fn known(&self, e: &Entry) -> lib::Known {
        lib::Known {
            installed: self.record(e).is_some(),
            download: matches!(self.releases.get(&e.repo.id), Some(Rel::Known(r)) if modget::pick_release(r, e.repo.name()).is_some()),
        }
    }

    fn busy_with(&self, id: u64) -> Option<String> {
        if self.asking.as_ref().is_some_and(|(a, _, _)| a.id == id) || self.queue.iter().any(|a| a.id == id) {
            return Some("Asking GitHub…".into());
        }
        match &self.flow {
            Flow::Downloading { id: d, progress, .. } if *d == id => {
                let (got, of) = progress.lock().map(|p| *p).unwrap_or_default();
                Some(match of {
                    Some(of) => format!("Downloading… {} of {}", fmt::bytes(got), fmt::bytes(of)),
                    None if got > 0 => format!("Downloading… {}", fmt::bytes(got)),
                    None => "Downloading…".into(),
                })
            }
            Flow::Review { id: d, .. } if *d == id => Some("Waiting for your answer".into()),
            Flow::Installing { id: d, .. } if *d == id => Some("Installing…".into()),
            _ => None,
        }
    }

    fn flow_idle(&self) -> bool {
        matches!(self.flow, Flow::Idle)
    }

    /// For the Mods tab's dot (`tabdots`): a mod on trial, and one a crash
    /// turned off that waits for an answer.
    pub(super) fn attention(&self) -> (bool, bool) {
        let mods = &self.state.mods;
        (mods.iter().any(|r| r.stage == trial::Stage::Trial), mods.iter().any(|r| r.crashed_off))
    }
}

/// What the buttons of the Play page's notice do.
enum Act {
    SavesAsk,
    SavesBack,
    SavesCancel,
    OnAgain(usize),
    Remove(usize),
    KeepOff(usize),
}

impl App {
    fn trial_file(&self) -> PathBuf {
        trial::notes(&self.paths.root)
    }

    fn trial_mods_dir(&self) -> PathBuf {
        self.paths.root.join("mods")
    }

    fn trial_presence(&self, r: &trial::Record) -> Presence {
        if self.trial.preview {
            return if r.crashed_off { Presence::Off } else { Presence::On };
        }
        trial::presence(&self.trial_mods_dir(), r)
    }

    /// Each mod installed from the library: its name, its mod files as
    /// they load (e.g. `x.asi`) and when it went in, for Autopilot for mods
    /// (`ui/modwatch.rs`).
    pub(super) fn trial_groups(&self) -> Vec<(String, Vec<String>, u64)> {
        self.trial
            .state
            .mods
            .iter()
            .map(|r| (r.name.clone(), r.mod_files().map(|f| crate::modget::leaf(f).to_owned()).collect(), r.installed))
            .collect()
    }

    /// Each mod installed from the library: on, off, or gone (as not installed).
    pub(super) fn trial_installed(&self) -> Vec<crate::modlib::Installed> {
        use crate::modlib::Installed;
        self.trial
            .state
            .mods
            .iter()
            .map(|r| match self.trial_presence(r) {
                Presence::On => Installed::On,
                Presence::Off => Installed::Off,
                Presence::Gone => Installed::No,
            })
            .collect()
    }

    fn trial_save(&mut self, ctx: &egui::Context) -> bool {
        self.trial.version += 1;
        if self.trial.preview {
            return true;
        }
        match trial::save(&self.trial_file(), &self.trial.state) {
            Ok(()) => true,
            Err(e) => {
                self.toast(ctx, Icon::Info, BAD, format!("The trial notes could not be written: {e}"));
                false
            }
        }
    }

    /// At the launcher's start, after the hunt's: the notes, an install cut
    /// short undone, a turn-off cut short finished.
    pub(super) fn trial_at_start(&mut self) {
        #[cfg(feature = "preview")]
        if let Ok(kind) = std::env::var("LARPCITY_PREVIEW_MODTRIAL") {
            preview(self, &kind);
            return;
        }
        let start = trial::at_start(&self.trial_file(), &self.trial_mods_dir(), &self.paths.root, &crate::run::now_stamp(), self.hunt_going());
        self.trial.state = start.state;
        self.trial.blocked = start.blocked;
        self.trial.notes = start.notes;
        self.trial_queue();
    }

    /// A mod's files are going in now.
    pub(super) fn installing_mod(&self) -> bool {
        matches!(self.trial.flow, Flow::Installing { .. }) || self.modfile.installing()
    }

    /// A mod is being downloaded, looked at or asked about, or put in.
    pub(super) fn trial_open(&self) -> bool {
        !matches!(self.trial.flow, Flow::Idle) || self.modfile.open_now()
    }

    /// A mod is being installed: Play waits, so the game never starts on
    /// half of its files, nor a run's end writes over its record.
    pub(super) fn install_holds_play(&mut self, ctx: &egui::Context) -> bool {
        if !self.installing_mod() {
            return false;
        }
        self.toast(ctx, Icon::Clock, ACCENT, "One moment: a mod is being installed");
        true
    }

    /// The offer to turn a mod off after a crash is over once the game is
    /// started again.
    pub(super) fn trial_offer_over(&mut self) {
        self.trial.suspect = None;
    }

    /// The notes read again after an install (from the library or a file
    /// added by hand): nothing undone or finished, the Play page's notes
    /// kept, unlike [`Self::trial_at_start`].
    pub(super) fn trial_reload(&mut self) {
        if let trial::Loaded::State(s) = trial::load(&self.trial_file()) {
            self.trial.state = s;
        }
        self.trial.version += 1;
    }

    /// The mod update watcher, at a start: GitHub is asked about the mods
    /// installed from the library, every [`WATCH_EVERY_SECS`] at most, so
    /// a newer release shows on the Mods badge and the mod's row (and its
    /// sign in the library falls back to Not tested until it is checked
    /// again, [`crate::sandboxed::holds`]). Nothing when GitHub checks are
    /// off (Tools, Updates), in a preview, or while the game runs.
    pub(super) fn trial_watch(&mut self) {
        if self.trial.preview || self.settings.github_updates == "off" || self.game.phase().busy() {
            return;
        }
        if !self.trial.state.mods.iter().any(|r| r.id != 0) {
            return;
        }
        let now = fmt::now();
        if !watch_due(self.settings.mods_checked, now) {
            return;
        }
        self.settings.mods_checked = now;
        self.trial_refresh();
        self.trial.watching = true;
    }

    /// The mod changes asked for in the game (F9, Mods), made now that it
    /// is not running: at the launcher's start and when a run ends. They
    /// wait while a mod hunt has the mods folder or the trial notes cannot
    /// be used.
    pub(super) fn trial_queue(&mut self) {
        if self.trial.preview || self.trial.blocked.is_some() || self.hunt_going() || self.game.phase().busy() {
            return;
        }
        let did = crate::modqueue::apply(&self.paths.root, &mut self.trial.state);
        if did.trial_changed
            && let Err(e) = trial::save(&self.trial_file(), &self.trial.state)
        {
            self.trial.notes.push(format!("The trial notes ({}) could not be written ({e}).", trial::FILE));
        }
        if did.mods_changed || did.trial_changed {
            self.trial.version += 1;
            self.refresh_mods();
        }
        self.trial.notes.extend(did.notes);
    }

    /// A normal run ended: a crash with a mod on trial on offers to turn
    /// the newest such mod off (nothing is renamed until "Turn off"); a
    /// clean run counts for each. True when a mod was named. Nothing for
    /// safe mode, a round of the hunt, a hunt going (the mods folder is its
    /// own) or a start with mods off.
    pub(super) fn trial_after_run(&mut self, ctx: &egui::Context, phase: &Phase, played: u64) -> bool {
        let Phase::Ended { code, .. } = phase else {
            return false;
        };
        if self.trial.preview || self.trial.state.mods.is_empty() || self.run_kind != RunKind::Normal || self.hunt_going() || !self.mods_load() {
            return false;
        }
        let stopped = self.game.stopped();
        let lines: Vec<String> = self.game.lines.lock().map(|l| l.iter().cloned().collect()).unwrap_or_default();
        let end = match hunt::outcome(*code, stopped, &lines) {
            hunt::Outcome::Crashed => RunEnd::Crashed,
            hunt::Outcome::Clean if *code == Some(0) && !stopped => RunEnd::Clean(played),
            _ => RunEnd::Other,
        };
        let on: Vec<bool> = self.trial.state.mods.iter().map(|r| self.trial_presence(r) == Presence::On).collect();
        let after = self.trial.state.after_run(&on, end);
        if !after.changed {
            return false;
        }
        // The notes first: a launcher that dies before the rename finishes it at its next start.
        self.trial_save(ctx);
        for name in &after.ended {
            self.toast(ctx, Icon::Check, GOOD, format!("{name} ran fine twice: its trial is over"));
        }
        let Some(i) = after.suspect else {
            return false;
        };
        let r = &self.trial.state.mods[i];
        self.trial.suspect = Some((r.id, r.repo.clone()));
        true
    }

    /// Once a frame: answers from GitHub, a download, an install.
    pub(super) fn poll_trial(&mut self, ctx: &egui::Context) {
        if let Some((ask, pending, _)) = &self.trial.asking
            && let Some(answer) = pending.take()
        {
            let (id, repo, then) = (ask.id, ask.repo.clone(), ask.then_download);
            self.trial.asking = None;
            self.trial.version += 1;
            let rel = match answer {
                Answer::Releases(r) => Rel::Known(r),
                Answer::Limited(_) => Rel::Limited,
                Answer::Gone => Rel::Gone,
                Answer::Failed(e) => Rel::Failed(e),
            };
            self.trial.releases.insert(id, rel);
            if then {
                self.trial_start_download(ctx, id, &repo);
            }
        }
        if self.trial.asking.is_none()
            && !self.game.phase().busy()
            && let Some(ask) = self.trial.queue.pop_front()
        {
            let cancel = Arc::new(AtomicBool::new(false));
            let (repo, flag) = (ask.repo.clone(), Arc::clone(&cancel));
            if let Some(p) = Pending::spawn("mod-releases", self.wake.clone(), move || ask_github(&repo, &flag)) {
                self.trial.asking = Some((ask, p, cancel));
            }
        }
        match &self.trial.flow {
            Flow::Downloading { id, done, .. } => {
                if let Some(result) = done.take() {
                    let id = *id;
                    self.trial.flow = Flow::Idle;
                    match result {
                        Ok(prepared) => self.trial_review(id, prepared),
                        Err(why) => self.trial.failed = Some((id, why)),
                    }
                }
            }
            Flow::Installing { id, repo, tag, done } => {
                if let Some(result) = done.take() {
                    let (id, repo, tag) = (*id, repo.clone(), tag.clone());
                    self.trial.flow = Flow::Idle;
                    match result {
                        Ok(done) => {
                            modget::clear_quarantine(&self.paths.root, &repo, &tag);
                            let mut words = format!("{} installed on trial. {}", done.name, done.checkpoint);
                            if !done.kept_aside.is_empty() {
                                words.push_str(&format!(" Kept beside it: {}.", done.kept_aside.join(", ")));
                            }
                            self.toast(ctx, Icon::Check, GOOD, words);
                        }
                        Err(why) => self.trial.failed = Some((id, why)),
                    }
                    self.trial_reload();
                    self.refresh_mods();
                }
            }
            Flow::Idle | Flow::Review { .. } => {}
        }
        // The start's look, once its last answer is in.
        if self.trial.watching && self.trial.asking.is_none() && self.trial.queue.is_empty() {
            self.trial.watching = false;
            if let Some(words) = watch_words(&self.trial.newer()) {
                self.toast(ctx, Icon::Spark, ACCENT, words);
            }
        }
    }

    /// Whether a mod action must wait: the game runs, a tool, an update, the hunt.
    fn trial_held(&mut self, ctx: &egui::Context) -> bool {
        if self.game.phase().busy() {
            self.toast(ctx, Icon::Clock, WARN, "Close the game first: nothing is downloaded or changed while it runs");
            return true;
        }
        self.mods_held(ctx)
    }

    /// Info was opened, or Refresh pressed: GitHub is asked for this mod's
    /// releases, once a session unless `again`.
    pub(super) fn trial_ask(&mut self, id: u64, repo: &str, again: bool, then_download: bool) {
        if self.trial.preview || self.game.phase().busy() {
            return;
        }
        if !again && self.trial.releases.contains_key(&id) && !then_download {
            return;
        }
        if self.trial.busy_with(id).is_some() {
            return;
        }
        self.trial.queue.push_back(Ask { id, repo: repo.to_owned(), then_download });
    }

    /// Refresh: the installed mods are asked about, for "Update".
    pub(super) fn trial_refresh(&mut self) {
        let asks: Vec<(u64, String)> = self.trial.state.mods.iter().filter(|r| r.id != 0).map(|r| (r.id, r.repo.clone())).collect();
        for (id, repo) in asks {
            self.trial_ask(id, &repo, true, false);
        }
    }

    /// Download (or Update): asks GitHub when it has not been, then takes
    /// the chosen file into the quarantine and looks at it.
    pub(super) fn trial_download(&mut self, ctx: &egui::Context, id: u64, repo: &str) {
        if self.trial_held(ctx) {
            return;
        }
        if let Some(why) = self.trial.blocked.clone() {
            self.toast(ctx, Icon::Info, BAD, why);
            return;
        }
        if !self.trial.flow_idle() {
            self.toast(ctx, Icon::Clock, WARN, "One mod at a time: finish the one under way first");
            return;
        }
        self.trial.failed = None;
        match self.trial.releases.get(&id) {
            Some(Rel::Known(_)) => self.trial_start_download(ctx, id, repo),
            _ => self.trial_ask(id, repo, true, true),
        }
    }

    fn trial_start_download(&mut self, _ctx: &egui::Context, id: u64, repo: &str) {
        let Some(Rel::Known(releases)) = self.trial.releases.get(&id) else {
            return;
        };
        let name = repo.split_once('/').map_or(repo, |(_, n)| n);
        let Some((release, choice)) = modget::pick_release(releases, name) else {
            self.trial.failed = Some((id, "No ready download: this mod has to be built from its source. Its GitHub page says how.".into()));
            return;
        };
        let Some(asset) = choice.pick.and_then(|i| release.assets.get(i)).cloned() else {
            return;
        };
        if !self.trial.flow_idle() || self.game.phase().busy() {
            return;
        }
        let progress = Arc::new(Mutex::new((0u64, None)));
        let cancel = Arc::new(AtomicBool::new(false));
        let (root, repo, tag) = (self.paths.root.clone(), repo.to_owned(), release.tag.clone());
        let (p2, c2, wake) = (Arc::clone(&progress), Arc::clone(&cancel), self.wake.clone());
        let done = Pending::spawn("mod-download", self.wake.clone(), move || {
            modget::download(&root, &repo, id, &tag, &asset, &c2, |got, of| {
                if let Ok(mut p) = p2.lock() {
                    *p = (got, of);
                }
                wake();
            })
        });
        if let Some(done) = done {
            self.trial.flow = Flow::Downloading { id, progress, cancel, done };
        }
    }

    fn trial_review(&mut self, id: u64, prepared: Prepared) {
        let Some(e) = self.modlib.entries.iter().find(|e| e.repo.id == id) else {
            return;
        };
        let warnings = self.trial_warnings(e);
        self.trial.flow = Flow::Review { id, name: e.repo.name().to_owned(), warnings, prepared: Box::new(prepared) };
    }

    /// Stops a download under way.
    pub(super) fn trial_cancel(&mut self) {
        if let Flow::Downloading { cancel, .. } = &self.trial.flow {
            cancel.store(true, Ordering::Relaxed);
        }
    }

    /// The row's switch.
    pub(super) fn trial_switch(&mut self, ctx: &egui::Context, id: u64, on: bool) {
        if self.trial_held(ctx) {
            return;
        }
        // (A file added by hand has no id of its own: those are switched by
        // place, under Your mods or by `trial_switch_at`.)
        if let Some(i) = self.trial.state.mods.iter().position(|r| r.id == id && id != 0) {
            self.trial_switch_at(ctx, i, on);
        }
    }

    /// The switch of the mod on record at `i`.
    fn trial_switch_at(&mut self, ctx: &egui::Context, i: usize, on: bool) {
        if self.trial_held(ctx) || i >= self.trial.state.mods.len() {
            return;
        }
        if on && self.trial.state.mods[i].crashed_off {
            self.trial.state.turned_on_again(i);
            self.trial_save(ctx);
        }
        let r = self.trial.state.mods[i].clone();
        match trial::set_on(&self.trial_mods_dir(), &r, on) {
            Ok(()) => self.toast(ctx, Icon::Check, GOOD, format!("{} {}", r.name, if on { "on" } else { "off" })),
            Err(e) => self.toast(ctx, Icon::Info, BAD, e),
        }
        self.trial.version += 1;
        self.refresh_mods();
    }

    /// Remove: the files to the removed folder, the record gone.
    pub(super) fn trial_remove(&mut self, ctx: &egui::Context, i: usize) {
        if self.trial_held(ctx) {
            return;
        }
        let Some(name) = self.trial.state.mods.get(i).map(|r| r.name.clone()) else {
            return;
        };
        let (file, mods, root) = (self.trial_file(), self.trial_mods_dir(), self.paths.root.clone());
        match trial::remove(&file, &mods, &root, &mut self.trial.state, i, &crate::run::now_stamp()) {
            Ok(Some(to)) => {
                let shown = to.strip_prefix(&root).unwrap_or(&to).display().to_string();
                self.toast(ctx, Icon::Check, GOOD, format!("{name} removed: its files are kept in {shown}"));
            }
            Ok(None) => self.toast(ctx, Icon::Check, GOOD, format!("{name} is off the list (its files were gone already)")),
            Err(e) => self.toast(ctx, Icon::Info, BAD, e),
        }
        self.trial.version += 1;
        self.refresh_mods();
    }

    pub(super) fn trial_remove_id(&mut self, ctx: &egui::Context, id: u64) {
        if let Some(i) = self.trial.state.mods.iter().position(|r| r.id == id) {
            self.trial_remove(ctx, i);
        }
    }

    fn trial_warnings(&self, e: &Entry) -> Vec<Warning> {
        let no_download = matches!(self.trial.releases.get(&e.repo.id), Some(Rel::Known(r)) if modget::pick_release(r, e.repo.name()).is_none());
        modwarn::warnings(&modwarn::About {
            tested: e.tested(),
            license: &e.repo.license,
            pushed: e.repo.pushed,
            now: fmt::now(),
            needs: e.needs,
            need_met: lib::need_met(e.needs, &self.mods),
            category: Some(e.category),
            archived: e.repo.archived,
            words: &e.search,
            no_download,
        })
    }

    /// What a library row shows of installs.
    pub(super) fn trial_smart(&self, e: &Entry) -> Smart {
        let id = e.repo.id;
        let mut s = Smart { warnings: self.trial_warnings(e), busy: self.trial.busy_with(id), ..Smart::default() };
        s.failed = self.trial.failed.as_ref().filter(|(f, _)| *f == id).map(|(_, why)| why.clone());
        if e.tested() {
            return s;
        }
        let newest = match self.trial.releases.get(&id) {
            Some(Rel::Known(r)) => modget::pick_release(r, e.repo.name()).map(|(r, _)| r.tag.clone()),
            _ => None,
        };
        if let Some(r) = self.trial.record(e).map(|i| &self.trial.state.mods[i]) {
            match self.trial_presence(r) {
                Presence::Gone => s.gone = true,
                p => {
                    let on_trial = (r.stage == Stage::Trial).then(|| format!("On trial: {} of {} clean runs", r.clean, trial::CLEAN_RUNS));
                    s.installed = Some((p == Presence::On, r.tag.clone(), on_trial));
                }
            }
            s.update = newest.filter(|t| *t != r.tag);
        }
        s.blocked = if self.game.phase().busy() {
            Some("Close the game first".into())
        } else if lib::place(e.needs).is_none() {
            Some(format!("Where {} mods go is not known to ViceLarp: see its GitHub page", e.needs.label()))
        } else if s.warnings.contains(&Warning::NoDownload) {
            Some("No ready download: this mod has to be built from its source".into())
        } else {
            self.trial.blocked.clone()
        };
        s
    }

    /// The Info panel's lines for a library entry: (what, the words, colour).
    pub(super) fn trial_info(&self, e: &Entry) -> Vec<(String, String, Color32)> {
        let now = fmt::now();
        let mut out: Vec<(String, String, Color32)> = Vec::new();
        let mut put = |k: &str, v: String, c: Color32| out.push((k.to_owned(), v, c));
        put("About", if e.repo.description.is_empty() { "No description.".into() } else { e.repo.description.clone() }, SOFT);
        let licence = match e.repo.license.as_str() {
            "" => "None: its author has not said what you may do with it".to_owned(),
            "NOASSERTION" => "One of its own (GitHub could not name it)".to_owned(),
            l => l.to_owned(),
        };
        put("Stars", fmt::count(u64::from(e.repo.stars)), SOFT);
        put("Licence", licence, SOFT);
        put("Category", e.category.label().to_owned(), SOFT);
        let need = match (e.needs, lib::need_met(e.needs, &self.mods)) {
            (n, Some(true)) => (format!("{}. Installed.", n.about().trim_end_matches('.')), GOOD),
            (n, Some(false)) => (format!("{}. Not installed.", n.about().trim_end_matches('.')), BAD),
            (n, None) => (n.about().to_owned(), SOFT),
        };
        put("Needs", need.0, need.1);
        let mut dates = if e.repo.pushed > 0 { format!("Updated {} ({})", fmt::ago(e.repo.pushed, now), fmt::date(e.repo.pushed)) } else { "Last update unknown".into() };
        if e.repo.created > 0 {
            dates.push_str(&format!("; first seen {}", fmt::date(e.repo.created)));
        }
        put("Dates", dates, if modwarn::stale(e.repo.pushed, now) { WARN } else { SOFT });
        if let Some(v) = e.vetted {
            put("Checked", lib::tested_tip(v), SOFT);
        }
        match lib::place(e.needs) {
            Some(p) => put("Goes in", format!("{p} in your Larp folder; a file of the same name there is kept beside it as <name>{}", trial::SUFFIX), SOFT),
            None => put("Goes in", format!("Not known to ViceLarp for {} mods: it is not installed from here.", e.needs.label()), WARN),
        }
        if !e.tested() {
            match self.trial.releases.get(&e.repo.id) {
                None if self.trial.busy_with(e.repo.id).is_some() => put("Release", "Asking GitHub…".into(), WEAK),
                None => put("Release", "Not asked yet.".into(), WEAK),
                Some(Rel::Limited) => put("Release", "GitHub asks to wait before more questions (its limit without an account). Try again later.".into(), WARN),
                Some(Rel::Gone) => put("Release", "GitHub no longer has this repository, or it is private now.".into(), WARN),
                Some(Rel::Failed(e)) => put("Release", format!("Couldn't ask GitHub: {e}."), BAD),
                Some(Rel::Known(r)) => match modget::pick_release(r, e.repo.name()) {
                    None => put("Release", "No ready download: this mod has to be built from its source.".into(), WARN),
                    Some((rel, choice)) => {
                        let when = if rel.published > 0 { format!(", {}", fmt::date(rel.published)) } else { String::new() };
                        put("Release", format!("{}{when}{}", rel.tag, if rel.prerelease { " (a pre-release)" } else { "" }), SOFT);
                        let asset = |i: usize| rel.assets.get(i).map_or_else(String::new, |a| format!("{} ({})", a.name, fmt::bytes(a.size)));
                        if let Some(i) = choice.pick {
                            put("Download", asset(i), SOFT);
                        }
                        if !choice.others.is_empty() {
                            put("Other files", choice.others.iter().map(|&i| asset(i)).collect::<Vec<_>>().join(", "), WEAK);
                        }
                    }
                },
            }
        }
        if let Some(r) = self.trial.record(e).map(|i| &self.trial.state.mods[i]) {
            let stage = match r.stage {
                Stage::Trial => format!("on trial ({} of {} clean runs)", r.clean, trial::CLEAN_RUNS),
                _ => "installed".to_owned(),
            };
            put("Installed", format!("{} {stage}, {}; SHA-256 {}", r.tag, fmt::ago(r.installed, now), modget::short_sha(&r.sha256)), SOFT);
            let can = crate::modfacts::Facts::caps_of_line(&r.can);
            if !can.is_empty() {
                put("It", can.iter().map(|c| c.words()).collect::<Vec<_>>().join("; "), SOFT);
            }
        }
        for w in self.trial_warnings(e) {
            out.push(("Warning".to_owned(), format!("{}. {}", w.short(), w.long()), severity_colour(w.severity())));
        }
        out
    }

    /// The Play page: what the start did, the mod a crash named (offered to
    /// be turned off), and the mod turned off after a crash.
    pub(super) fn trial_notice(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        if let Some(note) = self.trial.notes.first().cloned()
            && notice(ui, "mod-trial-note", NoticeTone::Neutral, "Mods on trial", &note, &["OK"]).is_some()
        {
            self.trial.notes.remove(0);
        }
        self.trial_suspect_offer(ui);
        let Some(i) = self.trial.state.waiting() else {
            return;
        };
        let r = self.trial.state.mods[i].clone();
        let off = self.trial_presence(&r) != Presence::On;
        let busy = self.game.phase().busy() || self.tool.is_busy();
        let asking = self.trial.confirm_saves;
        let mut act = None;
        let title = if off { format!("{} was turned off", r.name) } else { format!("{} could not be turned off", r.name) };
        notice_with(ui, "mod-trial", NoticeTone::Warn, "Mod on trial", &title, |ui| {
            let plain = |ui: &mut egui::Ui, text: &str, colour: Color32| {
                ui.add(Label::new(RichText::new(text).size(13.0).color(colour)).wrap());
            };
            plain(
                ui,
                &format!(
                    "The game crashed with {} on. It is the newest mod on trial ({}, installed {}), and you turned it off: \
                     its files are still in mods\\, renamed to .off. Nothing else was changed. ViceLarp has not read this mod; \
                     the crash may still have another cause.",
                    r.name,
                    r.tag,
                    fmt::ago(r.installed, fmt::now())
                ),
                SOFT,
            );
            if !r.were_on.is_empty() {
                plain(ui, &format!("On before it went in: {}.", r.were_on.join(", ")), WEAK);
            }
            if asking {
                plain(
                    ui,
                    &format!("Your saves now are backed up first, then the saves from before {} went in become your saves.", r.name),
                    TEXT,
                );
            }
            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                if asking {
                    if button(ui, None, "Put them back", true, !busy).clicked() {
                        act = Some(Act::SavesBack);
                    }
                    if button(ui, None, "Cancel", false, true).clicked() {
                        act = Some(Act::SavesCancel);
                    }
                    return;
                }
                if button(ui, None, "Keep it off", true, true).on_hover_text("It stays in mods\\ as .off; switch it on again on the Mods page").clicked() {
                    act = Some(Act::KeepOff(i));
                }
                let has = !r.checkpoint.is_empty();
                if button(ui, None, "Put my saves back from before it", false, has && !busy)
                    .on_hover_text("The checkpoint made before it was installed")
                    .on_disabled_hover_text(if has { "Close the game first" } else { "There were no saves to keep when it went in" })
                    .clicked()
                {
                    act = Some(Act::SavesAsk);
                }
                if button(ui, None, "Turn it on again", false, !busy).on_hover_text("Its trial starts over").clicked() {
                    act = Some(Act::OnAgain(i));
                }
                if button(ui, None, "Remove it", false, !busy).on_hover_text("Its files move to mods-removed\\: nothing is deleted").clicked() {
                    act = Some(Act::Remove(i));
                }
            });
        });
        match act {
            None => {}
            Some(Act::SavesAsk) => self.trial.confirm_saves = true,
            Some(Act::SavesCancel) => self.trial.confirm_saves = false,
            Some(Act::KeepOff(i)) => {
                self.trial.state.answered(i);
                self.trial_save(&ctx);
            }
            Some(Act::OnAgain(i)) => {
                if self.trial.preview {
                    self.trial.state.turned_on_again(i);
                } else if !self.trial_held(&ctx) {
                    self.trial_switch_at(&ctx, i, true);
                }
            }
            Some(Act::Remove(i)) => {
                if self.trial.preview {
                    self.trial.state.mods.remove(i);
                } else {
                    self.trial_remove(&ctx, i);
                }
            }
            Some(Act::SavesBack) => {
                self.trial.confirm_saves = false;
                if self.trial.preview {
                    return;
                }
                let data = self.saves_data_dir();
                let checkpoint = r.checkpoint.clone();
                self.tool.spawn("Restore saves", self.wake.clone(), move || {
                    let entries = crate::timeline::entries(&data);
                    let mut said = Vec::new();
                    for (title, backup) in &checkpoint {
                        match entries.iter().find(|e| &e.title == title && &e.name == backup) {
                            None => said.push(format!("The checkpoint {backup} is no longer among your backups: nothing was changed.")),
                            Some(entry) => match crate::timeline::restore(entry, &data, &crate::run::now_stamp(), crate::saves::KEEP) {
                                Ok(done) => said.push(done.describe(entry)),
                                Err(e) => said.push(format!("The restore stopped: {e}")),
                            },
                        }
                    }
                    said.join("\n")
                });
                self.toast(&ctx, Icon::Clock, ACCENT, "Putting your saves back: the result is under Tools");
            }
        }
    }

    /// After a crash: the newest mod on trial that was on, offered to be
    /// turned off for the next start. "Turn off" writes the notes first,
    /// then renames its files (as `.off`, nothing deleted); "Keep it"
    /// leaves it on.
    fn trial_suspect_offer(&mut self, ui: &mut egui::Ui) {
        let Some((id, repo)) = &self.trial.suspect else {
            return;
        };
        let Some(i) = self.trial.state.find(*id, repo) else {
            self.trial.suspect = None;
            return;
        };
        let r = self.trial.state.mods[i].clone();
        let busy = self.game.phase().busy() || self.tool.is_busy();
        let body = format!(
            "{} was the newest mod on trial when the game crashed. Turn it off for the next start?",
            r.name
        );
        let buttons = ["Turn off", "Keep it"];
        let title = "A mod on trial was on for the crash";
        let clicked = notice(ui, "mod-trial-suspect", NoticeTone::Warn, title, &body, &buttons);
        let ctx = ui.ctx().clone();
        match clicked {
            Some(0) if busy => self.toast(&ctx, Icon::Warn, WARN, "Close the game first."),
            Some(0) => {
                self.trial.suspect = None;
                self.trial.state.turn_off_suspect(i);
                if self.trial.preview {
                    return;
                }
                // The notes first: a launcher that dies before the rename
                // finishes it at its next start (as does a hunt's end: the
                // mods folder is the hunt's while it goes).
                self.trial_save(&ctx);
                if self.hunt_going() {
                    return;
                }
                if let Err(e) = trial::set_on(&self.trial_mods_dir(), &r, false) {
                    self.trial.notes.push(e);
                }
                self.trial.confirm_saves = false;
                self.refresh_mods();
            }
            Some(_) => self.trial.suspect = None,
            None => {}
        }
    }

    /// The confirmation sheet, over everything else.
    pub(super) fn trial_sheet(&mut self, ctx: &egui::Context) {
        let Flow::Review { id, name, warnings, prepared } = &self.trial.flow else {
            return;
        };
        let (id, p) = (*id, prepared.as_ref());
        let strong = p.strong();
        let screen = ctx.content_rect();
        let w = 640.0f32.min(screen.width() - 48.0).max(360.0);
        let max_h = (screen.height() - 120.0).max(320.0);
        let playing = self.game.phase().busy();
        let mut install = false;
        let mut cancel = false;
        let sure_id = Id::unique(("mod-sheet-sure", id));
        let mut sure = ctx.data(|d| d.get_temp::<bool>(sure_id)).unwrap_or(false);
        // Glass: a sheet rising from the bottom over the page stepping back.
        let glass = super::glass::on();
        let shown = if glass { super::glass::sheet::shown(ctx, Id::unique(("mod-sheet", id)), None) } else { 1.0 };
        let modal = if glass {
            use super::glass::{sheet, tokens};
            egui::Modal::new(Id::unique("mod-sheet"))
                .area(egui::Modal::default_area(Id::unique("mod-sheet")).anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, sheet::offset(shown))))
                .frame(
                    egui::Frame::new()
                        .fill(Color32::from_rgb(0x1C, 0x18, 0x31))
                        .stroke(egui::Stroke::new(1.0, tokens::white(12)))
                        .corner_radius(tokens::R_SHEET)
                        .shadow(egui::Shadow { offset: [0, 18], blur: 60, spread: 0, color: tokens::shadow(0.6) })
                        .inner_margin(26.0),
                )
                .backdrop_color(sheet::backdrop(shown))
        } else {
            egui::Modal::new(Id::unique("mod-sheet"))
                .frame(egui::Frame::new().fill(PANEL).stroke(egui::Stroke::new(1.0, EDGE)).corner_radius(8.0).inner_margin(22.0))
                .backdrop_color(Color32::from_black_alpha(170))
        };
        let modal = modal
            .show(ctx, |ui| {
                ui.set_width(w - 44.0);
                ui.spacing_mut().item_spacing.y = 5.0;
                let line = |ui: &mut egui::Ui, text: &str, size: f32, colour: Color32| {
                    ui.add(Label::new(RichText::new(text).size(size).color(colour)).wrap());
                };
                ui.label(super::widgets::caps_job("Install on trial", display_strong(11.0), WEAK));
                ui.label(RichText::new(format!("{name} {}", p.tag)).font(display_light(28.0)).color(TEXT));
                line(ui, &format!("From github.com/{}, as its author published it. ViceLarp has not read its code and did not build it.", p.repo), 13.0, SOFT);
                ui.add_space(6.0);
                egui::ScrollArea::vertical().max_height(max_h - 210.0).show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 4.0;
                    head(ui, "Files");
                    for f in &p.files {
                        line(ui, &format!("mods\\{}   {}", f.rel.replace('/', "\\"), fmt::bytes(f.size)), 12.5, SOFT);
                    }
                    if !p.left_out.is_empty() {
                        line(ui, &format!("Left out of the zip: {}.", p.left_out.iter().take(6).map(|(n, _)| lib::plain(n)).collect::<Vec<_>>().join(", ")), 12.0, WEAK);
                    }
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(format!("{} ({})   SHA-256 {}", p.asset, fmt::bytes(p.asset_size), modget::short_sha(&p.sha256))).font(mono(11.5)).color(WEAK));
                        if copy_button(ui, "Copy", false, true).on_hover_text(p.sha256.as_str()).clicked() {
                            ui.ctx().copy_text(p.sha256.clone());
                        }
                    });
                    match p.digest_matches {
                        Some(true) => line(ui, "It is the file GitHub lists for this release (the same SHA-256). That says where it came from, not what it does.", 12.0, WEAK),
                        Some(false) => bad_line(ui, "It is not the file GitHub lists for this release: its SHA-256 differs."),
                        None => {}
                    }
                    head(ui, "A look inside (nothing was run)");
                    for f in p.files.iter().filter(|f| f.facts.is_some()) {
                        let Some(facts) = &f.facts else { continue };
                        let mut words = vec![facts.kind_words()];
                        if facts.signature_block {
                            words.push("has a signature block (not checked)".into());
                        }
                        line(ui, &format!("{}: {}.", modget::leaf(&f.rel), words.join(", ")), 12.5, SOFT);
                        for c in &facts.can {
                            icon_line(ui, Icon::Info, &format!("It {}.", c.words()), if c.strong() { BAD } else { WARN });
                        }
                        for why in &facts.packed {
                            icon_line(ui, Icon::Warn, &format!("It looks packed: {why}."), BAD);
                        }
                        if facts.can.is_empty() && facts.packed.is_empty() {
                            line(ui, "Nothing unusual found in what it imports. That is not a promise: a file can do more than its imports show.", 12.0, WEAK);
                        }
                    }
                    head(ui, "Warnings");
                    for w in warnings {
                        icon_line(ui, Icon::Warn, &format!("{}. {}", w.short(), w.long()), severity_colour(w.severity()));
                    }
                    head(ui, "The checkpoint");
                    line(
                        ui,
                        "Before any file goes in: a backup of your saves (\"Before installing …\" on the save timeline) and a note of the mods that are on. \
                         If the game then crashes with it on, the launcher offers to turn it off and to give your saves back. After two runs that end well, its trial is over.",
                        12.5,
                        SOFT,
                    );
                });
                ui.add_space(8.0);
                if !strong.is_empty() {
                    for why in &strong {
                        bad_line(ui, why);
                    }
                    ui.horizontal(|ui| {
                        super::widgets::toggle(ui, &mut sure);
                        ui.label(RichText::new("I have read this and want it installed anyway").size(13.0).color(TEXT));
                    });
                }
                if playing {
                    warn_line(ui, "Close the game first: nothing is installed while it runs.");
                }
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    let words = if strong.is_empty() { "Install with a checkpoint" } else { "Install anyway" };
                    if button(ui, None, words, true, !playing && (strong.is_empty() || sure)).clicked() {
                        install = true;
                    }
                    if button(ui, None, "Cancel", false, true).on_hover_text("The download is removed from the quarantine").clicked() {
                        cancel = true;
                    }
                });
            });
        ctx.data_mut(|d| d.insert_temp(sure_id, sure));
        if glass {
            super::glass::sheet::step_back(ctx, shown);
        }
        if modal.should_close() {
            cancel = true;
        }
        if !(install || cancel) {
            return;
        }
        ctx.data_mut(|d| d.remove::<bool>(sure_id));
        let Flow::Review { id, name, prepared, .. } = std::mem::take(&mut self.trial.flow) else {
            return;
        };
        if cancel || self.trial.preview {
            if !self.trial.preview {
                modget::clear_quarantine(&self.paths.root, &prepared.repo, &prepared.tag);
            }
            return;
        }
        if self.trial_held(ctx) {
            self.trial.flow = Flow::Review { id, name, warnings: Vec::new(), prepared };
            return;
        }
        self.refresh_mods();
        let on_now: Vec<String> = self.mods.iter().filter(|m| m.enabled).map(|m| m.display.clone()).collect();
        let (file, mods_dir, root, data) = (self.trial_file(), self.trial_mods_dir(), self.paths.root.clone(), self.saves_data_dir());
        let (repo, tag) = (prepared.repo.clone(), prepared.tag.clone());
        let done = Pending::spawn("mod-install", self.wake.clone(), move || {
            let now = fmt::now();
            let stamp = crate::config::stamp(now);
            trial::install(&trial::Request { file: &file, mods_dir: &mods_dir, root: &root, data: &data, name: &name, now, stamp: &stamp, on_now }, &prepared)
        });
        if let Some(done) = done {
            self.trial.flow = Flow::Installing { id, repo, tag, done };
        }
    }
}

fn head(ui: &mut egui::Ui, text: &str) {
    ui.add_space(8.0);
    ui.label(super::widgets::caps_job(text, display_strong(10.5), TEXT));
}

/// Asks GitHub for a repository's releases (the preview never does).
fn ask_github(repo: &str, cancel: &AtomicBool) -> Answer {
    #[cfg(feature = "preview")]
    {
        let _ = (repo, cancel);
        Answer::Failed("the preview does not ask GitHub".into())
    }
    #[cfg(not(feature = "preview"))]
    modget::ask(repo, cancel)
}

/// `LARPCITY_PREVIEW_MODTRIAL` (preview builds only): `info` opens the Info
/// panel of the library's first untested mod with a release found; `sheet`
/// and `sheet-strong` the confirmation sheet; `crash` the Play page's
/// notice after a crash; `update` a mod installed with a newer release out.
/// Nothing on the disk is read or touched.
#[cfg(feature = "preview")]
fn preview(app: &mut App, kind: &str) {
    use crate::modfacts::{Capability, Facts, Kind};
    use crate::modget::{Asset, PreparedFile};
    app.trial.preview = true;
    let Some(e) = app.modlib.entries.iter().find(|e| !e.tested() && lib::place(e.needs).is_some()).cloned() else {
        return;
    };
    let (id, repo, name) = (e.repo.id, e.repo.full_name.clone(), e.repo.name().to_owned());
    let asset = |n: &str, size: u64| Asset { name: n.into(), size, url: String::new(), digest: None };
    let release = |tag: &str| Release {
        tag: tag.into(),
        published: fmt::now() - 9 * 86_400,
        prerelease: false,
        assets: vec![asset(&format!("{name}-{tag}.zip"), 1_482_000), asset(&format!("{name}.asi"), 911_360), asset("source-notes.txt", 2_100)],
    };
    let record = |tag: &str, stage: Stage, crashed_off: bool| trial::Record {
        repo: repo.clone(),
        id,
        name: name.clone(),
        tag: tag.into(),
        asset: format!("{name}-{tag}.zip"),
        sha256: "3F9A61C07B2E4D15A8C0E6F1B2D3947C5A6B7C8D9E0F1A2B3C4D5E6F708192A4".into(),
        installed: fmt::now() - 2 * 3_600,
        stage,
        clean: u32::from(stage == Stage::Trial && !crashed_off),
        crashed_off,
        files: vec![format!("{name}.asi")],
        replaced: Vec::new(),
        checkpoint: vec![("5E1A2B3C".into(), "20261214-101500".into())],
        were_on: vec!["Kerosene.asi".into(), "ViceHook.dll".into()],
        can: "internet".into(),
    };
    match kind {
        "info" => {
            app.trial.releases.insert(id, Rel::Known(vec![release("v1.4.0")]));
            app.trial.open = Some(id);
        }
        "update" => {
            app.trial.releases.insert(id, Rel::Known(vec![release("v1.5.0")]));
            app.trial.state.mods.push(record("v1.4.0", Stage::Kept, false));
            app.trial.open = Some(id);
        }
        "crash" => app.trial.state.mods.push(record("v1.4.0", Stage::Trial, true)),
        "sheet" | "sheet-strong" => {
            let strong = kind == "sheet-strong";
            let mut facts = Facts {
                kind: Kind::Dll64,
                size: 911_360,
                can: vec![Capability::Internet, Capability::WindowsSettings],
                packed: Vec::new(),
                signature_block: false,
                dlls: vec!["kernel32".into(), "user32".into(), "winhttp".into()],
                functions: 212,
            };
            if strong {
                facts.can.insert(1, Capability::Passwords);
                facts.packed.push("its code in .text reads as noise".into());
            }
            let prepared = Prepared {
                repo: repo.clone(),
                repo_id: id,
                tag: "v1.4.0".into(),
                asset: format!("{name}-v1.4.0.zip"),
                asset_size: 1_482_000,
                sha256: "3F9A61C07B2E4D15A8C0E6F1B2D3947C5A6B7C8D9E0F1A2B3C4D5E6F708192A4".into(),
                digest_matches: Some(true),
                files: vec![
                    PreparedFile { rel: format!("{name}.asi"), size: 911_360, from: PathBuf::new(), facts: Some(facts) },
                    PreparedFile { rel: format!("{name}/settings.ini"), size: 1_204, from: PathBuf::new(), facts: None },
                ],
                left_out: vec![("README.md".into(), String::new())],
                programs: if strong { vec!["tools/Updater.exe".into()] } else { Vec::new() },
            };
            let warnings = app.trial_warnings(&e);
            app.trial.flow = Flow::Review { id, name, warnings, prepared: Box::new(prepared) };
        }
        _ => {}
    }
}

/// How far a row's Info panel is open, 0 to 1.
pub(super) fn panel_open(ctx: &egui::Context, key: u64, open: bool) -> f32 {
    anim::toward(ctx, Id::unique(("mod-info", key)), open, crate::motion::MOVE)
}

/// The panel's height as last drawn.
pub(super) fn panel_height(ctx: &egui::Context, key: u64) -> f32 {
    ctx.data(|d| d.get_temp::<f32>(Id::unique(("mod-info-h", key)))).unwrap_or(230.0)
}

/// Draws an Info panel under a row: `lines` as a two-column list, then
/// what `buttons` adds, unfolded to `t` of its height.
pub(super) fn info_panel(ui: &mut egui::Ui, key: u64, t: f32, lines: &[(String, String, Color32)], buttons: impl FnOnce(&mut egui::Ui)) {
    let full = panel_height(ui.ctx(), key);
    let width = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(vec2(width, (full * t).max(0.0)), egui::Sense::hover());
    if !ui.is_rect_visible(rect) {
        return;
    }
    let inner = egui::Rect::from_min_size(rect.min + vec2(124.0, 4.0), vec2((width - 148.0).max(200.0), full));
    let mut child = ui.new_child(egui::UiBuilder::new().id_salt(("mod-info-ui", key)).max_rect(inner).layout(egui::Layout::top_down(egui::Align::Min)));
    child.set_clip_rect(rect.intersect(ui.clip_rect()));
    child.multiply_opacity(t);
    child.spacing_mut().item_spacing.y = 5.0;
    for (what, words, colour) in lines {
        child.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            let (label, _) = ui.allocate_exact_size(vec2(96.0, 16.0), egui::Sense::hover());
            ui.painter().galley(label.min + vec2(0.0, 2.0), ui.painter().layout_job(super::widgets::caps_job(what, display_strong(9.5), WEAK)), WEAK);
            ui.add(Label::new(RichText::new(words).size(12.5).color(*colour)).wrap());
        });
    }
    child.add_space(4.0);
    child.horizontal_wrapped(buttons);
    child.add_space(14.0);
    let used = child.min_rect().height() + 4.0;
    if (used - full).abs() > 0.5 {
        ui.ctx().data_mut(|d| d.insert_temp(Id::unique(("mod-info-h", key)), used));
        ui.ctx().request_repaint();
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;
    use crate::modget::Asset;

    fn record(id: u64, name: &str, tag: &str, files: &[&str]) -> trial::Record {
        trial::Record {
            repo: format!("someone/{name}"),
            id,
            name: name.to_owned(),
            tag: tag.to_owned(),
            asset: format!("{name}.asi"),
            sha256: String::new(),
            installed: 0,
            stage: Stage::Kept,
            clean: 0,
            crashed_off: false,
            files: files.iter().map(|f| (*f).to_owned()).collect(),
            replaced: Vec::new(),
            checkpoint: Vec::new(),
            were_on: Vec::new(),
            can: String::new(),
        }
    }

    fn release(tag: &str, file: &str) -> Release {
        Release {
            tag: tag.to_owned(),
            published: 0,
            prerelease: false,
            assets: vec![Asset { name: file.to_owned(), size: 4_096, url: String::new(), digest: None }],
        }
    }

    #[test]
    fn the_watch_is_due_twice_a_day_at_most() {
        assert!(watch_due(0, 1_000));
        assert!(!watch_due(1_000, 1_000 + WATCH_EVERY_SECS - 1));
        assert!(watch_due(1_000, 1_000 + WATCH_EVERY_SECS));
        // A clock set back counts as due.
        assert!(watch_due(5_000, 4_000));
    }

    #[test]
    fn only_a_newer_tag_than_the_installed_one_is_named() {
        let mut v = TrialView::default();
        v.state.mods.push(record(1, "Trainer", "v1.2", &["Trainer.asi", "Trainer/data.ini"]));
        v.state.mods.push(record(2, "Speedo", "v2.0", &["Speedo.asi"]));
        v.state.mods.push(record(3, "NotAsked", "v1.0", &["NotAsked.asi"]));
        v.releases.insert(1, Rel::Known(vec![release("v1.3", "Trainer.asi"), release("v1.2", "Trainer.asi")]));
        v.releases.insert(2, Rel::Known(vec![release("v2.0", "Speedo.asi")]));
        v.releases.insert(3, Rel::Limited);
        let newer = v.newer();
        assert_eq!(newer.len(), 1);
        let n = &newer[0];
        assert_eq!((n.id, n.repo.as_str(), n.have.as_str(), n.out.as_str()), (1, "someone/Trainer", "v1.2", "v1.3"));
        // Only the files the game loads, for matching rows.
        assert_eq!(n.files, vec!["Trainer.asi".to_owned()]);
        assert_eq!(v.wanting().updates, 1);
        assert!(n.row_words().starts_with("v1.3 is out (you have v1.2)."), "{}", n.row_words());
        assert!(n.row_words().contains("on trial again"));
    }

    #[test]
    fn the_start_says_one_mod_by_name_and_more_as_a_count() {
        let n = |name: &str| Newer { id: 1, repo: format!("o/{name}"), name: name.into(), have: "v1".into(), out: "v2".into(), files: Vec::new() };
        assert_eq!(watch_words(&[]), None);
        assert_eq!(watch_words(&[n("Trainer")]).as_deref(), Some("Trainer v2 is out (you have v1): Mods, Update"));
        assert_eq!(
            watch_words(&[n("Trainer"), n("Speedo"), n("Radio")]).as_deref(),
            Some("Newer releases are out for Trainer and 2 more: Mods, Update")
        );
    }

    #[test]
    fn a_row_is_a_record_file_on_or_off_and_nothing_else() {
        let dir = Path::new("/larp/mods");
        assert!(is_file_of(dir, Path::new("/larp/mods/Trainer.asi"), "Trainer.asi"));
        assert!(is_file_of(dir, Path::new("/larp/mods/trainer.ASI.off"), "Trainer.asi"));
        assert!(is_file_of(dir, Path::new("/larp/mods/sub/Hook.dll"), "sub/Hook.dll"));
        assert!(!is_file_of(dir, Path::new("/larp/mods/sub/Hook.dll"), "Hook.dll"));
        assert!(!is_file_of(dir, Path::new("/larp/bin/mods/Trainer.asi"), "Trainer.asi"));
        assert!(!is_file_of(dir, Path::new("/larp/mods/Trainer.asi.old"), "Trainer.asi"));
        // A short or non-ASCII name does not trip the ".off" check.
        assert!(is_file_of(dir, Path::new("/larp/mods/é"), "é"));
        assert!(!is_file_of(dir, Path::new("/larp/mods/off"), ""));
    }
}
