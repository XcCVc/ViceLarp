//! The Updates card on the Tools page: which build this is, the newest
//! ViceLarp zip on this PC (Downloads, the Desktop, the Larp folder and its
//! `updates\`), the newest build on GitHub, and an install in two clicks,
//! the work on a thread (`crate::update`), then the new launcher started and
//! this one closed.
//!
//! At every start, what an update left is cleaned up on a thread (and one a
//! power cut stopped is undone first), and the zips are looked for once.
//! GitHub is checked at a start (`update::github`); a newer build there is
//! downloaded into `updates\`, checked, and put in by itself (`auto`), or
//! only downloaded or said where the player chose that: then it is offered
//! like any zip found.
//! Another card can start an install of its own with [`App::start_update`]
//! (it is its own confirmation) and read [`App::newer_update`].
//! At the card's foot, Repair install (`repair`) checks this build's files
//! and puts back the missing or damaged ones from its own zip.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use eframe::egui::{self, RichText, ViewportCommand};

use super::App;
use super::pages::progress;
use super::theme::*;
use super::glass::rows::Tone;
use super::widgets::{
    self, Icon, bad_line, button, card_with, chip, combo, divider, setting, warn_line,
};
use crate::fmt;
use crate::run::Wake;
use crate::update::github::{self, Release};
use crate::update::{self, Candidate, Relation, Stamp};

mod auto;
mod repair;

const COMBO_W: f32 = 270.0;
/// Glass's two stacked update fields: wide enough for the longest choice
/// ("Check, and ask before downloading") with its chevron, so both fields
/// keep the same edges whichever is picked.
const GLASS_COMBO_W: f32 = 310.0;
/// How long the first click of Install waits for the second.
const ARM_SECS: f64 = 6.0;
/// After `--updated`: how often, and how many times, the old launcher's
/// file is tried again while that launcher is still closing.
const SWEEP_AGAIN: Duration = Duration::from_millis(250);
const SWEEP_TRIES: u32 = 40;

/// Work on a thread of its own; its result is picked up by the window.
pub(super) struct Pending<T>(Arc<Mutex<Option<T>>>);

impl<T: Send + 'static> Pending<T> {
    pub(super) fn spawn(name: &str, wake: Wake, work: impl FnOnce() -> T + Send + 'static) -> Option<Self> {
        let slot = Arc::new(Mutex::new(None));
        let out = Arc::clone(&slot);
        std::thread::Builder::new()
            .name(name.into())
            .spawn(move || {
                let result = work();
                if let Ok(mut s) = out.lock() {
                    *s = Some(result);
                }
                wake();
            })
            .ok()?;
        Some(Self(slot))
    }

    pub(super) fn take(&self) -> Option<T> {
        self.0.lock().ok().and_then(|mut s| s.take())
    }
}

/// What a look for zips found, and the Downloads and Desktop folders it
/// looked in.
struct Look {
    downloads: Option<PathBuf>,
    desktop: Option<PathBuf>,
    found: Vec<Candidate>,
}

/// A build's zip coming down from GitHub.
struct Fetching {
    release: Release,
    done: Pending<Result<PathBuf, String>>,
}

/// What the start's clean-up did.
struct Cleaned {
    /// An update a power cut stopped, undone: whether every file is back.
    undone: Option<Result<(), String>>,
    /// The build installed now, from `build.txt`.
    installed: Option<update::Build>,
}

/// An install going.
struct Job {
    candidate: Candidate,
    progress: Arc<update::Progress>,
    done: Pending<Result<update::Installed, update::Error>>,
}

/// The card's state in the window.
#[derive(Default)]
pub struct UpdatesView {
    look: Option<Look>,
    looking: Option<Pending<Look>>,
    /// The zip picked with "Choose a zip…", once its build.txt is read, or
    /// why it cannot be installed.
    chosen: Option<Result<Candidate, String>>,
    choosing: Option<Pending<Result<Candidate, String>>>,
    /// The first click of Install: for which zip, and when.
    armed: Option<(PathBuf, f64)>,
    job: Option<Job>,
    /// The last install's refusal or failure.
    failed: Option<String>,
    /// Installed, but the new launcher did not start: its short commit.
    installed_now: Option<String>,
    cleaning: Option<Pending<Cleaned>>,
    /// The clean-up is undoing an update a power cut stopped.
    recovering: Arc<AtomicBool>,
    /// Started with `--updated`, not said yet.
    updated: bool,
    /// The new launcher was started: this one writes no more settings.
    handed_over: bool,
    /// A zip came (from GitHub) while a look was going: look once more.
    look_again: bool,
    /// GitHub's newest build, or why it could not be read.
    github: Option<Result<Release, String>>,
    checking: Option<Pending<Result<Release, String>>>,
    /// The check was a click (its answer is said), not the start's.
    check_asked: bool,
    /// The click was Check GitHub: a newer build is fetched, for Install.
    check_gets: bool,
    /// A check's answer not acted on yet: it waits for the look, to know
    /// whether its zip is here already.
    github_new: bool,
    fetching: Option<Fetching>,
    /// Updating by itself (`auto`): when GitHub was last asked this start
    /// (0: not yet), and when the window was last touched or busy.
    auto_looked: u64,
    touched: f64,
    /// The last download's failure.
    fetch_failed: Option<String>,
    /// An update a power cut stopped could not be all put back: no other
    /// is installed until a start puts it back.
    unfinished: bool,
    /// Repair install's check and repair.
    repair: repair::RepairView,
}

impl UpdatesView {
    /// The new launcher has started: launcher.ini is its now.
    pub fn handed_over(&self) -> bool {
        self.handed_over
    }
}

/// The running build in a line: its version, commit and day.
pub(super) fn this_build(running: Option<&Stamp>) -> String {
    match running {
        Some(s) => format!(
            "{}  ·  {}  ·  {}",
            crate::VERSION,
            update::short(&s.commit),
            fmt::date(s.time)
        ),
        None => format!("{}  ·  local build", crate::VERSION),
    }
}

/// A zip in a line: its file, commit, day, and how it compares.
fn zip_line(c: &Candidate, relation: Relation) -> String {
    let words = match relation {
        Relation::Newer => "newer",
        Relation::Older => "older than this build",
        Relation::Same => "this build",
        Relation::Unknown => "not compared: this is a local build",
    };
    format!(
        "{}  ·  {}  ·  {}  ·  {words}",
        c.file_name(),
        c.short(),
        fmt::date(c.time)
    )
}

/// What a newer build on GitHub, not here yet, leads to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum OnNewer {
    /// Downloaded into `updates\` (and put in by itself with "Update by
    /// itself", `auto`; on a click otherwise).
    Download,
    /// Said, with where to get it.
    Say,
    Quiet,
}

/// [`OnNewer`] for the "New builds on GitHub" choice `mode`; `(asked,
/// gets)`: a click looked (its answer is said), and that click was Check
/// GitHub (it gets the build, as it always did, for Install); `skipped`:
/// the player skipped this build. A check not asked for downloads it, or
/// only says so where the player chose "check".
pub(super) fn on_newer(mode: &str, (asked, gets): (bool, bool), skipped: bool) -> OnNewer {
    if (gets && mode != "off") || (matches!(mode, github::AUTO | "download") && (!skipped || asked)) {
        OnNewer::Download
    } else if !skipped || asked {
        OnNewer::Say
    } else {
        OnNewer::Quiet
    }
}

/// Under "New builds on GitHub" while downloading by themselves is chosen.
const DOWNLOADS_ALONE: &str =
    "New builds download by themselves at start. Install still needs your click.";

impl App {
    /// At the start: the clean-up on a thread, the look for zips, and after
    /// an update ("--updated") its note.
    pub(super) fn updates_at_start(&mut self, ctx: &egui::Context) {
        let updated = std::env::args_os()
            .skip(1)
            .any(|a| a == update::UPDATED_ARG);
        let root = self.paths.root.clone();
        let recovering = Arc::clone(&self.updates.recovering);
        recovering.store(true, Ordering::Relaxed);
        self.updates.cleaning = Pending::spawn("update-cleanup", self.wake.clone(), move || {
            let undone = update::recover(&root);
            recovering.store(false, Ordering::Relaxed);
            // Just updated: the old launcher's file goes once it has closed.
            let mut tries = 0;
            while !update::sweep(&root).is_empty() && updated && tries < SWEEP_TRIES {
                std::thread::sleep(SWEEP_AGAIN);
                tries += 1;
            }
            Cleaned {
                undone,
                installed: update::installed(&root),
            }
        });
        if self.updates.cleaning.is_none() {
            self.updates.recovering.store(false, Ordering::Relaxed);
        }
        match update::running() {
            Some(s) if updated => {
                self.toast(
                    ctx,
                    Icon::Check,
                    GOOD,
                    format!("Updated to {}", update::short(&s.commit)),
                );
            }
            _ => self.updates.updated = updated,
        }
        self.look_for_updates();
        // Updating by itself, GitHub is asked at every start (`auto`).
        if self.settings.github_updates != "off"
            && !self.auto_updates()
            && github::due(self.settings.github_checked, fmt::now())
        {
            self.check_github(false);
        }
    }

    /// The updater's job going now, in words for the close question (None:
    /// none, or one past the point where the window waits by itself).
    pub(super) fn update_job_words(&self) -> Option<&'static str> {
        if self.updates.job.is_some() {
            Some("An update is being installed")
        } else if self.updates.fetching.is_some() {
            Some("A new build is downloading")
        } else if self.repairing() {
            Some("ViceLarp's files are being checked")
        } else {
            None
        }
    }

    /// Check GitHub from the command palette, as the Tools page's button.
    pub(super) fn palette_check_github(&mut self) {
        self.check_github_click();
    }

    /// "Check GitHub": the newest build is read, and a newer one fetched
    /// for Install, as this button always did; the mods from the library
    /// are looked at too (`trial_watch`, never at the start by itself).
    fn check_github_click(&mut self) {
        self.updates.fetch_failed = None;
        if self.updates.checking.is_some() {
            return;
        }
        self.trial_watch();
        self.check_github(true);
        self.updates.check_gets = true;
    }

    /// Reads GitHub's newest build on a thread; `asked`: a click, whose
    /// answer is said.
    fn check_github(&mut self, asked: bool) {
        if self.updates.checking.is_some() {
            return;
        }
        self.updates.check_asked = asked;
        self.updates.check_gets = false;
        let channel = self.settings.update_channel.clone();
        self.updates.checking = Pending::spawn("update-github", self.wake.clone(), move || github::check(&channel));
    }

    /// Downloads `release`'s zip into `updates\` on a thread.
    fn fetch_release(&mut self, release: Release) {
        if self.updates.fetching.is_some() {
            return;
        }
        let root = self.paths.root.clone();
        let r = release.clone();
        let done = Pending::spawn("update-download", self.wake.clone(), move || github::download(&r, &root));
        self.updates.fetch_failed = None;
        self.updates.fetching = done.map(|done| Fetching { release, done });
    }

    /// Whether a zip of `commit` is on this PC already (the last look's).
    fn have_zip(&self, commit: &str) -> bool {
        self.updates
            .look
            .as_ref()
            .is_some_and(|l| l.found.iter().any(|c| c.commit.eq_ignore_ascii_case(commit)))
    }

    /// Whether a zip of a build made after `time` is on this PC already.
    fn have_later_zip(&self, time: u64) -> bool {
        self.updates.look.as_ref().is_some_and(|l| l.found.iter().any(|c| c.time > time))
    }

    /// GitHub's answer, once the look is done: a newer build not here yet
    /// is downloaded (when the player chose so) or said; a click's check
    /// says it is up to date.
    fn act_on_github(&mut self, ctx: &egui::Context) {
        let u = &self.updates;
        if !u.github_new || u.look.is_none() || u.looking.is_some() {
            return;
        }
        // By itself, nothing comes down while the game runs: after it.
        if !u.check_asked && self.auto_updates() && self.autopilot_busy() {
            return;
        }
        self.updates.github_new = false;
        let asked = std::mem::take(&mut self.updates.check_asked);
        let gets = std::mem::take(&mut self.updates.check_gets);
        let release = match &self.updates.github {
            Some(Ok(r)) => r.clone(),
            Some(Err(e)) => {
                if asked {
                    self.toast(ctx, Icon::Cross, BAD, github_trouble(e).to_owned());
                }
                return;
            }
            None => return,
        };
        let running = update::running();
        let relation = update::relation(running.as_ref(), &release.build.commit, release.build.time);
        let short = update::short(&release.build.commit).to_owned();
        let skipped = release.build.commit.eq_ignore_ascii_case(self.settings.update_skipped.trim());
        match relation {
            // By itself it goes in from GitHub's own download only, so a zip
            // of it elsewhere on this PC is not enough.
            Relation::Newer
                if self.have_download(&release)
                    || (self.have_zip(&release.build.commit) && !(self.auto_updates() && !skipped)) =>
            {
                if asked {
                    self.toast(ctx, Icon::Check, GOOD, format!("{short} is on GitHub, and its zip is here already"));
                }
            }
            // A zip newer than GitHub's is here: GitHub's is not fetched.
            Relation::Newer if self.have_later_zip(release.build.time) => {
                if asked {
                    self.toast(ctx, Icon::Check, GOOD, format!("{short} is on GitHub, and a newer zip is here already"));
                }
            }
            Relation::Newer => match on_newer(&self.settings.github_updates, (asked, gets), skipped)
            {
                OnNewer::Download => {
                    self.toast(ctx, Icon::Disk, ACCENT, format!("Downloading ViceLarp {short} from GitHub"));
                    self.fetch_release(release);
                }
                OnNewer::Say => {
                    self.toast(ctx, Icon::Disk, WARN, format!("ViceLarp {short} is on GitHub: Tools, Updates to get it"));
                }
                OnNewer::Quiet => {}
            },
            Relation::Same | Relation::Older if asked => {
                self.toast(ctx, Icon::Check, GOOD, "Up to date: this is the newest ViceLarp on GitHub");
            }
            Relation::Unknown if asked => {
                self.toast(ctx, Icon::Disk, WARN, format!("{short} is the newest on GitHub (this local build is not compared)"));
            }
            _ => {}
        }
    }

    /// Looks for ViceLarp zips in Downloads and the launcher's folder.
    fn look_for_updates(&mut self) {
        if self.updates.looking.is_some() {
            return;
        }
        let root = self.paths.root.clone();
        self.updates.looking = Pending::spawn("update-look", self.wake.clone(), move || {
            let (downloads, desktop) = (update::downloads(), update::desktop());
            let mut found = update::candidates(&update::places(downloads.clone(), desktop.clone(), &root));
            // GitHub's zips the running build is past: all but the newest two go.
            let old = github::old_downloads(&found, &root, update::running().as_ref());
            for path in &old {
                let _ = std::fs::remove_file(path);
            }
            found.retain(|c| !old.contains(&c.path));
            Look { downloads, desktop, found }
        });
    }

    /// Every frame: the threads' results, an install's end, the first
    /// click's time running out.
    pub(super) fn poll_updates(&mut self, ctx: &egui::Context) {
        let u = &mut self.updates;
        let mut looked = false;
        if let Some(look) = u.looking.as_ref().and_then(Pending::take) {
            u.look = Some(look);
            u.looking = None;
            looked = true;
        }
        // The first look's newer zip comes up in the What's new card. A look
        // that began before a download ended does not have its zip: the
        // card waits for the look after it.
        if looked {
            if std::mem::take(&mut self.updates.look_again) {
                self.look_for_updates();
            } else {
                self.offer_update(ctx);
            }
        }
        let u = &mut self.updates;
        if let Some(answer) = u.checking.as_ref().and_then(Pending::take) {
            u.checking = None;
            if answer.is_ok() {
                self.settings.github_checked = fmt::now();
            }
            self.updates.github = Some(answer);
            self.updates.github_new = true;
        }
        let answered = self.updates.github_new;
        self.act_on_github(ctx);
        // A zip that waited for GitHub's answer and does not go in by itself.
        if answered && !self.updates.github_new && self.auto_updates() {
            self.offer_update(ctx);
        }
        self.poll_auto_update(ctx);
        if let Some(f) = &self.updates.fetching {
            match f.done.take() {
                Some(Ok(_)) => {
                    let short = update::short(&f.release.build.commit).to_owned();
                    self.updates.fetching = None;
                    // The quiet seconds before it goes in start here at the
                    // soonest, so the note is seen.
                    self.updates.touched = ctx.input(|i| i.time);
                    let then = if self.auto_updates() { "it goes in by itself in a moment" } else { "ready to install" };
                    self.toast(ctx, Icon::Check, GOOD, format!("ViceLarp {short} downloaded and checked: {then}"));
                    // Offered in the What's new card once the look finds it,
                    // unless the game or a prep is running.
                    if !self.autopilot_busy() {
                        self.whatsnew.offer_again();
                    }
                    if self.updates.looking.is_some() {
                        self.updates.look_again = true;
                    } else {
                        self.look_for_updates();
                    }
                }
                Some(Err(e)) => {
                    self.updates.fetching = None;
                    self.problems_failed_update("Not downloaded", &e);
                    self.toast(ctx, Icon::Cross, BAD, format!("Not downloaded: {e}"));
                    self.updates.fetch_failed = Some(e);
                    if self.auto_updates() {
                        self.offer_update(ctx);
                    }
                }
                None => ctx.request_repaint_after(Duration::from_millis(250)),
            }
        }
        let u = &mut self.updates;
        if let Some(chosen) = u.choosing.as_ref().and_then(Pending::take) {
            u.chosen = Some(chosen);
            u.choosing = None;
        }
        if let Some(cleaned) = u.cleaning.as_ref().and_then(Pending::take) {
            u.cleaning = None;
            self.after_cleanup(ctx, cleaned);
        }
        if let Some(job) = &self.updates.job {
            match job.done.take() {
                Some(Ok(installed)) => {
                    self.updates.job = None;
                    self.hand_over(ctx, &installed);
                }
                Some(Err(e)) => {
                    self.updates.job = None;
                    let text = e.to_string();
                    self.problems_failed_update("Not updated", &text);
                    self.toast(ctx, Icon::Cross, BAD, format!("Not updated: {text}"));
                    self.updates.failed = Some(text);
                }
                None => ctx.request_repaint_after(Duration::from_millis(150)),
            }
        }
        self.poll_repair(ctx);
        if let Some((_, at)) = self.updates.armed {
            let left = ARM_SECS - (ctx.input(|i| i.time) - at);
            if left <= 0.0 {
                self.updates.armed = None;
            } else {
                ctx.request_repaint_after(Duration::from_secs_f64(left));
            }
        }
    }

    fn after_cleanup(&mut self, ctx: &egui::Context, cleaned: Cleaned) {
        match cleaned.undone {
            Some(Ok(())) => self.toast(
                ctx,
                Icon::Warn,
                WARN,
                "An update did not finish: the files from before it were put back",
            ),
            Some(Err(e)) => {
                self.problems_failed_update("An update did not finish, and some files could not be put back", &e.to_string());
                self.updates.unfinished = true;
                self.toast(
                    ctx,
                    Icon::Cross,
                    BAD,
                    format!("An update did not finish, and some files could not be put back: {e}. Close ViceLarp and start it again to try once more."),
                );
            }
            None => {}
        }
        if std::mem::take(&mut self.updates.updated) {
            let text = match cleaned.installed {
                Some(b) => format!("Updated to {}", update::short(&b.commit)),
                None => "Updated".to_owned(),
            };
            self.toast(ctx, Icon::Check, GOOD, text);
        }
    }

    /// The update is in place: launcher.ini is written now, with the
    /// window's place, then the new launcher starts and this one closes,
    /// writing nothing more.
    fn hand_over(&mut self, ctx: &egui::Context, installed: &update::Installed) {
        let short = update::short(&installed.build.commit).to_owned();
        self.keep_window();
        // Gone back to an older build: the one left is not offered, nor put
        // in by itself, again; the next one is.
        if let Some(now) = update::running()
            && update::relation(Some(&now), &installed.build.commit, installed.build.time) == Relation::Older
        {
            self.settings.update_skipped = now.commit;
        }
        // Written now, not on a thread: the new launcher reads it at once.
        self.save_now();
        self.updates.handed_over = true;
        match update::restart(&self.paths.root) {
            Ok(()) => ctx.send_viewport_cmd(ViewportCommand::Close),
            Err(e) => {
                self.updates.handed_over = false;
                let text = format!(
                    "Updated to {short}, but the new ViceLarp.exe did not start ({e}). Close this window and start ViceLarp.exe again."
                );
                self.toast(ctx, Icon::Warn, WARN, text.clone());
                self.problems_failed_update("The new ViceLarp.exe did not start", &text);
                self.updates.failed = Some(text);
                self.updates.installed_now = Some(short);
            }
        }
    }

    /// Why an update cannot be installed now: the game and a shader prep
    /// use the files it replaces (as for Autopilot), a tool runs larp.exe,
    /// or the start's clean-up is still going.
    fn update_blocked(&self) -> Option<&'static str> {
        if self.autopilot_busy() {
            return Some(if self.game.phase().busy() {
                "Close the game first: it uses the files an update replaces."
            } else {
                "Wait for the shader prep to finish: it uses the files an update replaces."
            });
        }
        if self.tool.is_busy() {
            return Some("Wait for the tool that is running to finish.");
        }
        if self.updates.cleaning.is_some() {
            return Some("One moment: ViceLarp is still tidying up after the last update.");
        }
        if self.updates.unfinished {
            return Some("An earlier update did not finish: close ViceLarp and start it again to put its files back first.");
        }
        if self.repairing() {
            return Some("Wait for the files being put back.");
        }
        if self.installing_mod() {
            return Some("Wait for the mod being installed.");
        }
        None
    }

    /// An install or a repair going, or an update a power cut stopped being
    /// undone: the game and a prep wait.
    pub(super) fn updating(&self) -> bool {
        self.updates.job.is_some()
            || self.repairing()
            || self.updates.recovering.load(Ordering::Relaxed)
    }

    /// While [`Self::updating`]: says so, and true.
    pub(super) fn update_holds_play(&mut self, ctx: &egui::Context) -> bool {
        if !self.updating() {
            return false;
        }
        let text = if self.repairing() {
            "One moment: ViceLarp is putting files back"
        } else {
            "One moment: ViceLarp is installing an update"
        };
        self.toast(ctx, Icon::Clock, WARN, text);
        true
    }

    /// While [`Self::updating`]: no mod is switched, no profile applied
    /// (an update may replace the very files); says so, and true.
    pub(super) fn update_holds_mods(&mut self, ctx: &egui::Context) -> bool {
        self.update_holds_play(ctx)
    }

    /// While files are being swapped: the window stays until it is done.
    pub(super) fn update_holds_close(&self) -> bool {
        self.updates
            .job
            .as_ref()
            .is_some_and(|j| j.progress.now().0 == update::Stage::Replacing)
            || self.repair_holds_close()
    }

    /// Starts installing `candidate` now, with no confirmation of its own:
    /// the caller is it. Err: why not now (the game or a shader prep runs,
    /// an install is going).
    pub(crate) fn start_update(
        &mut self,
        ctx: &egui::Context,
        candidate: Candidate,
    ) -> Result<(), String> {
        self.start_update_of(ctx, candidate, None)
    }

    /// [`Self::start_update`]; `sha`: the SHA-256 the zip must have, checked
    /// before it is opened (an update by itself).
    fn start_update_of(
        &mut self,
        ctx: &egui::Context,
        candidate: Candidate,
        sha: Option<String>,
    ) -> Result<(), String> {
        if let Some(why) = self.update_blocked() {
            return Err(why.to_owned());
        }
        if self.updates.job.is_some() {
            return Err("An update is being installed already.".to_owned());
        }
        let progress = Arc::new(update::Progress::default());
        let (root, zip, p) = (
            self.paths.root.clone(),
            candidate.path.clone(),
            Arc::clone(&progress),
        );
        let done = Pending::spawn("update-install", self.wake.clone(), move || {
            if let Some(sha) = sha {
                update::is_release(&zip, &sha)?;
            }
            update::install(&zip, &root, &p)
        })
        .ok_or_else(|| "The update could not be started.".to_owned())?;
        self.updates.failed = None;
        self.updates.armed = None;
        self.updates.job = Some(Job {
            candidate,
            progress,
            done,
        });
        ctx.request_repaint();
        Ok(())
    }

    /// The newest zip found that is newer than this build, skipped or
    /// not (none for a local build, or before the first look has ended).
    fn newest_found(&self) -> Option<&Candidate> {
        let look = self.updates.look.as_ref()?;
        update::newest_newer(&look.found, update::running().as_ref())
    }

    /// Whether the runs kept say this build is slower here than the one
    /// before it (`crate::buildwatch`): "Go back" then shows by itself.
    pub(in crate::ui) fn build_slower(&self) -> bool {
        crate::buildwatch::beside(&self.settings.runs, &self.settings.mod_runs)
            .is_some_and(|b| b.judged == crate::buildwatch::Judged::Slower)
    }

    /// The build before this one, when its zip was found (none for a local
    /// build, before the first look has ended, or while a zip is chosen).
    fn previous_build(&self, running: Option<&Stamp>) -> Option<Candidate> {
        if self.updates.chosen.is_some() {
            return None;
        }
        let look = self.updates.look.as_ref()?;
        update::newest_older(&look.found, running).cloned()
    }

    /// [`Self::newer_update`] is there (for the Tools tab's dot), without
    /// copying it.
    pub(super) fn update_waiting(&self) -> bool {
        self.newest_found()
            .is_some_and(|c| !c.commit.eq_ignore_ascii_case(self.settings.update_skipped.trim()))
    }

    /// The newest zip found that is newer than this build and not the one
    /// the player skipped (`Settings::update_skipped`): what a card offers.
    pub(crate) fn newer_update(&self) -> Option<Candidate> {
        self.newest_found()
            .filter(|c| {
                !c.commit
                    .eq_ignore_ascii_case(self.settings.update_skipped.trim())
            })
            .cloned()
    }

    /// Where a found zip waits, as the update card says it.
    pub(crate) fn waiting_place(&self, c: &Candidate) -> &'static str {
        let look = self.updates.look.as_ref();
        match update::place_of(
            &c.path,
            look.and_then(|l| l.downloads.as_deref()),
            look.and_then(|l| l.desktop.as_deref()),
            &self.paths.root,
        ) {
            "From GitHub" => "downloaded from GitHub",
            "In Downloads" => "waiting in your Downloads",
            "On the Desktop" => "waiting on your Desktop",
            "In the Larp folder" => "waiting in the Larp folder",
            _ => "ready to install",
        }
    }

    /// What Install installs: the zip chosen, else the newest newer one.
    fn update_target(&self, running: Option<&Stamp>) -> Option<(Candidate, Relation)> {
        if let Some(Ok(c)) = &self.updates.chosen {
            return Some((c.clone(), c.relation(running)));
        }
        self.newest_found().map(|c| (c.clone(), Relation::Newer))
    }

    /// A file dropped on the window: read as "Choose a zip…" reads one (a
    /// file that is not a ViceLarp zip gets the updater's own answer on
    /// the Updates card). False while the updater is busy.
    pub(super) fn drop_zip(&mut self, path: std::path::PathBuf) -> bool {
        if self.updates.job.is_some() || self.updates.installed_now.is_some() || self.updates.choosing.is_some() {
            return false;
        }
        self.updates.chosen = None;
        self.updates.failed = None;
        self.updates.armed = None;
        self.updates.choosing = Pending::spawn("update-read", self.wake.clone(), move || {
            update::candidate(&path).map_err(|e| e.to_string())
        });
        true
    }

    /// "Choose a zip…": the picker, then the zip's build.txt read on a thread.
    fn choose_zip(&mut self) {
        let start = self.updates.look.as_ref().and_then(|l| l.downloads.clone());
        let Some(path) = pick_zip(start.as_deref()) else {
            return;
        };
        self.updates.chosen = None;
        self.updates.failed = None;
        self.updates.armed = None;
        self.updates.choosing = Pending::spawn("update-read", self.wake.clone(), move || {
            update::candidate(&path).map_err(|e| e.to_string())
        });
    }

    /// The Updates card.
    pub(super) fn updates_card(&mut self, ui: &mut egui::Ui) {
        if super::glass::on() {
            return self.glass_updates_card(ui);
        }
        let running = update::running();
        let now = ui.input(|i| i.time);
        let ctx = ui.ctx().clone();
        let job = self
            .updates
            .job
            .as_ref()
            .map(|j| (j.candidate.short().to_owned(), j.progress.now()));
        let target = self.update_target(running.as_ref());
        // A newer zip not skipped, or a newer one chosen.
        let ready = self.newer_update().is_some()
            || matches!(&self.updates.chosen, Some(Ok(c)) if c.relation(running.as_ref()) == Relation::Newer);
        let blocked = self.update_blocked();
        let installed_now = self.updates.installed_now.clone();
        let repairing = self.repairing();
        // Check GitHub, then Install, is always here; the other ways in come
        // with "Show advanced options", or by themselves when set.
        let all = self.settings.prefs.all_options;
        let zips = super::less::shown(&ctx, &["Go back"], self.build_slower(), all);
        let repair = super::less::shown(&ctx, &["Repair install"], self.repair_started(), all);
        card_with(
            ui,
            Icon::Disk,
            "Updates",
            |ui| {
                if job.is_some() {
                    chip(ui, "Installing", WARN);
                } else if repairing {
                    chip(ui, "Repairing", WARN);
                } else if installed_now.is_some() {
                    chip(ui, "Restart", WARN);
                } else if ready {
                    chip(ui, "Update ready", WARN);
                } else if running.is_none() {
                    chip(ui, "Local build", WEAK);
                }
            },
            |ui| {
                ui.add(
                    egui::Label::new(
                        RichText::new(
                            "Installs a newer ViceLarp from GitHub or a zip. Every file is checked first and swapped \
                             in with the game closed; if one can't be, all are put back. Your cache, saves and \
                             settings are never touched.",
                        )
                        .size(13.0)
                        .color(SOFT),
                    )
                    .wrap(),
                );
                ui.add_space(2.0);
                setting(ui, "This build", &this_build(running.as_ref()), |_| {});
                let (title, line) = self.found_row(running.as_ref());
                setting(ui, title, &line, |_| {});
                // One accent in the section: Install when an update is ready,
                // else GitHub's Download, else the repair's.
                let github_accent = self.github_row(ui, running.as_ref(), job.is_none() && installed_now.is_none(), !ready);

                if let Some((short, (stage, done, total))) = &job {
                    ui.add_space(4.0);
                    ui.label(
                        RichText::new(format!("{}: {short}", stage.label()))
                            .font(semibold(14.0))
                            .color(TEXT),
                    );
                    if *total > 0 {
                        progress(ui, ui.available_width(), (done * 100 / total) as u32);
                        ui.label(
                            RichText::new(format!(
                                "{} of {} files",
                                fmt::count(*done as u64),
                                fmt::count(*total as u64)
                            ))
                            .size(12.5)
                            .color(WEAK),
                        );
                    } else {
                        widgets::scan_line(ui, ui.available_width());
                    }
                }
                if let Some(Err(why)) = &self.updates.chosen {
                    bad_line(ui, why);
                }
                if let Some(why) = &self.updates.failed {
                    bad_line(ui, why);
                }
                if let Some(why) = &self.updates.fetch_failed {
                    bad_line(ui, &format!("Not downloaded from GitHub: {why}"));
                }
                if let Some(short) = &installed_now {
                    warn_line(
                        ui,
                        &format!("{short} is installed: start ViceLarp.exe again to use it."),
                    );
                } else if let (Some(why), Some(_), None) = (blocked, &target, &job) {
                    warn_line(ui, why);
                }

                ui.add_space(4.0);
                let idle = job.is_none() && installed_now.is_none();
                ui.horizontal_wrapped(|ui| {
                    match &target {
                        Some((c, relation)) => {
                            let armed = self
                                .updates
                                .armed
                                .as_ref()
                                .is_some_and(|(path, at)| *path == c.path && now - at < ARM_SECS);
                            let label = if armed {
                                format!("Install {} now? This closes ViceLarp and restarts it", c.short())
                            } else {
                                "Install update…".to_owned()
                            };
                            let primary = armed || *relation == Relation::Newer;
                            let why_not = install_why_not(job.is_some(), installed_now.is_some(), blocked);
                            let clicked = button(ui, None, &label, primary, why_not.is_none())
                                .on_hover_text(match (why_not, armed) {
                                    (Some(why), _) => why,
                                    (None, true) => "Click again to install it now",
                                    (None, false) => "Checks every file, swaps them in, and restarts ViceLarp",
                                })
                                .clicked();
                            if clicked && armed {
                                if let Err(why) = self.start_update(&ctx, c.clone()) {
                                    self.updates.failed = Some(why);
                                }
                            } else if clicked {
                                self.updates.armed = Some((c.path.clone(), now));
                                ctx.request_repaint_after(Duration::from_secs_f64(ARM_SECS));
                            }
                        }
                        None => {
                            button(ui, None, "Install update…", false, false).on_hover_text(if running.is_none() {
                                "This build has no commit stamp to compare with: Choose a zip… to install one"
                            } else {
                                "No newer zip found: download one, then Look again"
                            });
                        }
                    }
                    if zips
                        && button(ui, None, "Choose a zip…", false, idle && self.updates.choosing.is_none())
                            .on_hover_text("Pick a ViceLarp zip anywhere on this PC")
                            .clicked()
                    {
                        self.choose_zip();
                    }
                    if button(ui, None, "Look again", false, idle && self.updates.looking.is_none())
                        .on_hover_text("Looks in Downloads, on the Desktop and in the Larp folder again")
                        .clicked()
                    {
                        self.updates.chosen = None;
                        self.updates.failed = None;
                        self.updates.armed = None;
                        self.look_for_updates();
                    }
                    let checking = self.updates.checking.is_some() || self.updates.fetching.is_some();
                    if button(ui, None, "Check GitHub", false, idle && !checking)
                        .on_hover_text(format!("Reads the newest build on github.com/{}", github::REPO))
                        .clicked()
                    {
                        self.check_github_click();
                    }
                });
                self.build_channel_row(ui, COMBO_W);
                setting(
                    ui,
                    "New builds on GitHub",
                    "Never while you play. Saves and settings stay.",
                    |ui| {
                        combo(ui, "github_updates", &mut self.settings.github_updates, github::MODES, COMBO_W);
                    },
                );
                if self.settings.github_updates == "download" {
                    warn_line(ui, DOWNLOADS_ALONE);
                }
                if repair {
                    divider(ui);
                    self.repair_rows(ui, !ready && !github_accent);
                }
            },
        );
    }

    /// The Build channel row; a change looks again on that channel.
    fn build_channel_row(&mut self, ui: &mut egui::Ui, width: f32) {
        let more = channel_more(&self.settings.update_channel);
        let mut changed = false;
        setting(ui, "Build channel", channel_words(&self.settings.update_channel), |ui| {
            changed = combo(ui, "update_channel", &mut self.settings.update_channel, github::CHANNELS, width)
                .on_hover_text(more)
                .changed();
        });
        if changed {
            // The last answer was for the other channel: look again.
            self.updates.github = None;
            self.settings.github_checked = 0;
            if self.settings.github_updates != "off" {
                self.check_github(true);
            }
        }
    }

    /// The card's second row: the zip chosen, or the newest found.
    fn found_row(&self, running: Option<&Stamp>) -> (&'static str, String) {
        let u = &self.updates;
        if u.choosing.is_some() {
            return ("Chosen zip", "Reading it…".to_owned());
        }
        if let Some(Ok(c)) = &u.chosen {
            return ("Chosen zip", zip_line(c, c.relation(running)));
        }
        let Some(look) = &u.look else {
            return ("Newest zip", "Looking for ViceLarp zips on this PC…".to_owned());
        };
        let newest = match running {
            Some(_) => update::newest_newer(&look.found, running),
            None => look.found.first(),
        };
        match newest {
            Some(c) => {
                let title = update::place_of(
                    &c.path,
                    look.downloads.as_deref(),
                    look.desktop.as_deref(),
                    &self.paths.root,
                );
                (title, zip_line(c, c.relation(running)))
            }
            None if running.is_some() => ("Newest zip", "No newer zip in Downloads, the Desktop or the Larp folder".to_owned()),
            None => ("Newest zip", "No zip in Downloads, the Desktop or the Larp folder".to_owned()),
        }
    }

    /// The card's GitHub row: the newest build and how it compares, a
    /// check or download going, or why GitHub could not be read; with a
    /// Download button for a newer build not here yet.
    /// `accent`: its Download may have the section's accent; whether it took it.
    fn github_row(&mut self, ui: &mut egui::Ui, running: Option<&Stamp>, idle: bool, accent: bool) -> bool {
        let u = &self.updates;
        if let Some(f) = &u.fetching {
            let (got, size) = (github::downloaded(&f.release, &self.paths.root), f.release.zip.size);
            let short = update::short(&f.release.build.commit);
            setting(
                ui,
                "On GitHub",
                &format!("Downloading {short}: {} of {}", fmt::bytes(got.min(size)), fmt::bytes(size)),
                |_| {},
            );
            let pct = (got.min(size) * 100).checked_div(size).unwrap_or(0) as u32;
            progress(ui, ui.available_width(), pct);
            return false;
        }
        let (line, offer) = self.github_line(running);
        let mut get = None;
        setting(ui, "On GitHub", &line, |ui| {
            if let Some(r) = &offer {
                let label = format!("Download {}", update::short(&r.build.commit));
                let tip = if idle {
                    format!("{} from {}, checked by size and SHA-256", r.megabytes(), r.page)
                } else {
                    "Not while an update is installed or waits for a restart".to_owned()
                };
                if button(ui, None, &label, accent, idle).on_hover_text(tip).clicked()
                {
                    get = Some(r.clone());
                }
            }
            // What GitHub's check said, word for word, on the chip's hover.
            if let Some(Err(raw)) = &self.updates.github {
                let (word, color) = if raw.contains(crate::update::github::GOING_ONLINE) {
                    ("Going online", WARN)
                } else {
                    ("Not reachable", BAD)
                };
                chip(ui, word, color).on_hover_text(raw);
            }
        });
        if let Some(r) = get {
            self.fetch_release(r);
        }
        accent && offer.is_some()
    }

    /// What the GitHub row says while nothing downloads: its line, and the
    /// build there to offer for download, if any.
    fn github_line(&self, running: Option<&Stamp>) -> (String, Option<Release>) {
        let u = &self.updates;
        let line = if u.checking.is_some() {
            "Checking…".to_owned()
        } else {
            match &u.github {
                None if self.settings.github_updates == "off" => "Not checked: turned off below".to_owned(),
                None if self.settings.github_checked > 0 => format!(
                    "Last checked {}; Check GitHub looks again now",
                    fmt::ago(self.settings.github_checked, fmt::now())
                ),
                None => "Not checked yet".to_owned(),
                Some(Err(e)) => github_trouble(e).to_owned(),
                Some(Ok(r)) => {
                    let relation = update::relation(running, &r.build.commit, r.build.time);
                    let short = format!("{}{}", update::short(&r.build.commit), if r.beta { " beta" } else { "" });
                    let day = fmt::date(r.build.time);
                    match relation {
                        Relation::Newer if self.have_zip(&r.build.commit) => {
                            format!("{short}  ·  {day}  ·  newer, downloaded: ready to install")
                        }
                        Relation::Newer if self.have_later_zip(r.build.time) => {
                            format!("{short}  ·  {day}  ·  newer, but a zip here is newer still")
                        }
                        Relation::Newer => format!("{short}  ·  {day}  ·  {}  ·  newer", r.megabytes()),
                        Relation::Same => format!("{short}  ·  {day}  ·  this build: up to date"),
                        Relation::Older => format!("{short}  ·  {day}  ·  older than this build: up to date"),
                        Relation::Unknown => format!("{short}  ·  {day}  ·  not compared: this is a local build"),
                    }
                }
            }
        };
        let offer = match &u.github {
            Some(Ok(r))
                if !self.have_zip(&r.build.commit)
                    && matches!(
                        update::relation(running, &r.build.commit, r.build.time),
                        Relation::Newer | Relation::Unknown
                    ) =>
            {
                Some(r.clone())
            }
            _ => None,
        };
        (line, offer)
    }
}

/// What a Glass row of the Updates card asked for, done once it is drawn.
enum UpdateAct {
    Install(Candidate),
    Arm(PathBuf),
    Choose,
    Look,
    Check,
    Download(Release),
}

/// The chip on the GitHub row in Glass: how the newest build there stands
/// to this one. `github`: nothing read yet, or what was read (its relation
/// to this build and whether its zip is here already).
fn github_chip(checking: bool, github: Option<Result<(Relation, bool), ()>>) -> Option<(&'static str, Tone)> {
    if checking {
        return Some(("Checking", Tone::Plain));
    }
    Some(match github? {
        Err(()) => ("Not reachable", Tone::Bad),
        Ok((Relation::Newer, true)) => ("Downloaded", Tone::Good),
        Ok((Relation::Newer, false)) => ("Newer build", Tone::Warn),
        Ok((Relation::Same | Relation::Older, _)) => ("Up to date", Tone::Good),
        Ok((Relation::Unknown, _)) => ("Not compared", Tone::Plain),
    })
}

impl App {
    /// The Updates card in Glass: a row for each fact (this build, the
    /// newest zip, GitHub), each with what acts on it at its right, one
    /// Sodium button in the section; the switch for new builds and Repair
    /// install under them; what updating does as the list's footnote.
    fn glass_updates_card(&mut self, ui: &mut egui::Ui) {
        use super::glass::{rows, tokens as g, widgets as gw};
        let running = update::running();
        let now = ui.input(|i| i.time);
        let ctx = ui.ctx().clone();
        let job = self.updates.job.as_ref().map(|j| (j.candidate.short().to_owned(), j.progress.now()));
        let target = self.update_target(running.as_ref());
        let ready = self.newer_update().is_some()
            || matches!(&self.updates.chosen, Some(Ok(c)) if c.relation(running.as_ref()) == Relation::Newer);
        let blocked = self.update_blocked();
        let installed_now = self.updates.installed_now.clone();
        let repairing = self.repairing();
        let idle = job.is_none() && installed_now.is_none();
        // As in Classic: Check GitHub, then Install, always; the rest with
        // "Show advanced options", or by itself when set.
        let all = self.settings.prefs.all_options;
        let zips = super::less::shown(&ctx, &["Go back"], self.build_slower(), all);
        let repair = super::less::shown(&ctx, &["Repair install"], self.repair_started(), all);
        let mut act: Option<UpdateAct> = None;
        super::glass::play::land(ui, "Updates");
        super::anim::entering(ui, |ui, _| {
            gw::section_head(ui, "Updates", gw::subtitle("Updates"), |ui| {
                if job.is_some() {
                    chip(ui, "Installing", WARN);
                } else if repairing {
                    chip(ui, "Repairing", WARN);
                } else if installed_now.is_some() {
                    chip(ui, "Restart", WARN);
                } else if ready {
                    chip(ui, "Update ready", WARN);
                } else if running.is_none() {
                    chip(ui, "Local build", WEAK);
                }
            });
            gw::group(ui, |ui| {
                // This build: its version at the right.
                rows::list_row(ui, "upd-build", Icon::Chip, g::TIDE, "This build", "", false, |ui| {
                    ui.label(RichText::new(this_build(running.as_ref())).font(g::body(g::BODY)).color(g::TEXT_2));
                });
                divider(ui);

                // The zip: Install (the section's Sodium when it is newer),
                // and the two ways to find another.
                let (title, line) = self.found_row(running.as_ref());
                let choosing = self.updates.choosing.is_some();
                let looking = self.updates.looking.is_some();
                let armed_path = self.updates.armed.clone();
                // An option row like the group's others, so the rows are even.
                setting(ui, title, &line, |ui| {
                    if let Some((c, relation)) = &target {
                        let armed = armed_path.as_ref().is_some_and(|(path, at)| *path == c.path && now - at < ARM_SECS);
                        let label = if armed {
                            format!("Install {} now? This closes ViceLarp and restarts it", c.short())
                        } else {
                            "Install update…".to_owned()
                        };
                        let primary = armed || *relation == Relation::Newer;
                        let why_not = install_why_not(job.is_some(), installed_now.is_some(), blocked);
                        let clicked = button(ui, None, &label, primary, why_not.is_none())
                            .on_hover_text(match (why_not, armed) {
                                (Some(why), _) => why,
                                (None, true) => "Click again to install it now",
                                (None, false) => "Checks every file, swaps them in, and restarts ViceLarp",
                            })
                            .clicked();
                        if clicked && armed {
                            act = Some(UpdateAct::Install(c.clone()));
                        } else if clicked {
                            act = Some(UpdateAct::Arm(c.path.clone()));
                        }
                    }
                    if zips
                        && button(ui, None, "Choose a zip…", false, idle && !choosing)
                            .on_hover_text("Pick a ViceLarp zip anywhere on this PC")
                            .clicked()
                    {
                        act = Some(UpdateAct::Choose);
                    }
                    if button(ui, None, "Look again", false, idle && !looking)
                        .on_hover_text("Looks in Downloads, on the Desktop and in the Larp folder again")
                        .clicked()
                    {
                        act = Some(UpdateAct::Look);
                    }
                });
                divider(ui);

                // Going back: the build before this one, when its zip is on
                // this PC (updates\ keeps one), installed the same way.
                if zips && let Some(back) = self.previous_build(running.as_ref()) {
                    let line = format!("{}  ·  {}  ·  {}", back.short(), fmt::date(back.time), self.waiting_place(&back));
                    let armed = armed_path.as_ref().is_some_and(|(path, at)| *path == back.path && now - at < ARM_SECS);
                    setting(ui, "Go back", &line, |ui| {
                        let label = if armed {
                            format!("Go back to {} now? This closes ViceLarp and restarts it", back.short())
                        } else {
                            format!("Go back to {}…", back.short())
                        };
                        let why_not = install_why_not(job.is_some(), installed_now.is_some(), blocked);
                        let clicked = button(ui, None, &label, armed, why_not.is_none())
                            .on_hover_text(match (why_not, armed) {
                                (Some(why), _) => why,
                                (None, true) => "Click again to go back now",
                                (None, false) => "Puts back the files of the build before this one, checked like an \
                                                  update. Your cache, saves and settings stay as they are.",
                            })
                            .clicked();
                        if clicked && armed {
                            act = Some(UpdateAct::Install(back.clone()));
                        } else if clicked {
                            act = Some(UpdateAct::Arm(back.path.clone()));
                        }
                    });
                    divider(ui);
                }

                // GitHub: its newest build, Check GitHub, and Download when
                // there is a newer one not here yet.
                let github_accent = match &self.updates.fetching {
                    Some(f) => {
                        let (got, size) = (github::downloaded(&f.release, &self.paths.root), f.release.zip.size);
                        let short = update::short(&f.release.build.commit);
                        let words = format!("Downloading {short}: {} of {}", fmt::bytes(got.min(size)), fmt::bytes(size));
                        setting(ui, "On GitHub", &words, |ui| {
                            rows::icon_chip(ui, None, "Downloading", rows::Tone::Tide);
                        });
                        let pct = (got.min(size) * 100).checked_div(size).unwrap_or(0) as u32;
                        progress(ui, ui.available_width(), pct);
                        false
                    }
                    None => {
                        let (line, offer) = self.github_line(running.as_ref());
                        let checking = self.updates.checking.is_some();
                        let read = self.updates.github.as_ref().map(|r| match r {
                            Ok(r) => Ok((update::relation(running.as_ref(), &r.build.commit, r.build.time), self.have_zip(&r.build.commit))),
                            Err(_) => Err(()),
                        });
                        let accent = !ready && offer.is_some();
                        // What GitHub's check said, word for word, on the chip's hover.
                        let raw = self.updates.github.as_ref().and_then(|r| r.as_ref().err()).cloned();
                        setting(ui, "On GitHub", &line, |ui| {
                            if let Some(r) = &offer {
                                let label = format!("Download {}", update::short(&r.build.commit));
                                let tip = if idle {
                                    format!("{} from {}, checked by size and SHA-256", r.megabytes(), r.page)
                                } else {
                                    "Not while an update is installed or waits for a restart".to_owned()
                                };
                                if button(ui, None, &label, !ready, idle).on_hover_text(tip).clicked() {
                                    act = Some(UpdateAct::Download(r.clone()));
                                }
                            }
                            if button(ui, None, "Check GitHub", false, idle && !checking && self.updates.fetching.is_none())
                                .on_hover_text(format!("Reads the newest build on github.com/{}", github::REPO))
                                .clicked()
                            {
                                act = Some(UpdateAct::Check);
                            }
                            if let Some((words, tone)) = github_chip(checking, read) {
                                let chip = rows::icon_chip(ui, None, words, tone);
                                if let Some(raw) = &raw {
                                    chip.on_hover_text(raw);
                                }
                            }
                        });
                        accent
                    }
                };

                // An install going, and what went wrong.
                if let Some((short, (stage, done, total))) = &job {
                    ui.add_space(4.0);
                    ui.label(RichText::new(format!("{}: {short}", stage.label())).font(g::strong(g::BODY)).color(g::TEXT));
                    if *total > 0 {
                        progress(ui, ui.available_width(), (done * 100 / total) as u32);
                        ui.label(
                            RichText::new(format!("{} of {} files", fmt::count(*done as u64), fmt::count(*total as u64)))
                                .font(g::body(g::FOOTNOTE))
                                .color(g::TEXT_2),
                        );
                    } else {
                        widgets::scan_line(ui, ui.available_width());
                    }
                }
                if let Some(Err(why)) = &self.updates.chosen {
                    bad_line(ui, why);
                }
                if let Some(why) = &self.updates.failed {
                    bad_line(ui, why);
                }
                if let Some(why) = &self.updates.fetch_failed {
                    bad_line(ui, &format!("Not downloaded from GitHub: {why}"));
                }
                if let Some(short) = &installed_now {
                    warn_line(ui, &format!("{short} is installed: start ViceLarp.exe again to use it."));
                } else if let (Some(why), Some(_), None) = (blocked, &target, &job) {
                    warn_line(ui, why);
                }
                divider(ui);
                self.build_channel_row(ui, GLASS_COMBO_W);
                divider(ui);
                setting(
                    ui,
                    "New builds on GitHub",
                    "Never while you play. Saves and settings stay.",
                    |ui| {
                        combo(ui, "github_updates", &mut self.settings.github_updates, github::MODES, GLASS_COMBO_W);
                    },
                );
                if self.settings.github_updates == "download" {
                    warn_line(ui, DOWNLOADS_ALONE);
                }
                if repair {
                    divider(ui);
                    self.repair_rows(ui, !ready && !github_accent);
                }
            });
            // What updating does, under the list.
            ui.add_space(2.0);
            ui.horizontal(|ui| {
                ui.add_space(gw::GROUP_FOOT_INSET);
                ui.add(
                    egui::Label::new(
                        RichText::new(
                            "Installs a newer ViceLarp from GitHub or a zip. Every file is checked first and swapped \
                             in with the game closed; if one can't be, all are put back. Your cache, saves and \
                             settings are never touched.",
                        )
                        .font(g::body(g::FOOTNOTE))
                        .color(g::TEXT_3),
                    )
                    .wrap(),
                );
            });
        });
        ui.add_space(gw::SECTION_GAP);
        match act {
            Some(UpdateAct::Install(c)) => {
                if let Err(why) = self.start_update(&ctx, c) {
                    self.updates.failed = Some(why);
                }
            }
            Some(UpdateAct::Arm(path)) => {
                self.updates.armed = Some((path, now));
                ctx.request_repaint_after(Duration::from_secs_f64(ARM_SECS));
            }
            Some(UpdateAct::Choose) => self.choose_zip(),
            Some(UpdateAct::Look) => {
                self.updates.chosen = None;
                self.updates.failed = None;
                self.updates.armed = None;
                self.look_for_updates();
            }
            Some(UpdateAct::Check) => self.check_github_click(),
            Some(UpdateAct::Download(r)) => self.fetch_release(r),
            None => {}
        }
    }
}

/// What the Build channel row says for `channel`, in its line.
fn channel_words(channel: &str) -> &'static str {
    if channel == "beta" {
        "Beta: newer builds first, once they pass every check."
    } else {
        "Stable: the builds everyone gets. Beta gets them sooner."
    }
}

/// The rest of it, on the choice's hover.
fn channel_more(channel: &str) -> &'static str {
    if channel == "beta" {
        "Beta: newer builds first, as soon as they pass every check, before they go to Stable. \
         When Stable is newer, you get Stable."
    } else {
        "Stable: the builds everyone gets. Beta gets newer builds first; going back to Stable keeps \
         this build until Stable passes it."
    }
}

/// Why GitHub was not read (`update::github::check`'s answer), in plain
/// words with what to do. The raw answer goes on the row's hover.
fn github_trouble(raw: &str) -> &'static str {
    let low = raw.to_ascii_lowercase();
    let offline = [
        "did not answer:",
        "http ",
        "host",
        "resolve",
        "connect",
        "timed out",
        "timeout",
        "stopped after",
        "ssl",
        "tls",
    ];
    if low.contains(crate::update::github::GOING_ONLINE) {
        "A new build is going online. Try again in 5 minutes."
    } else if offline.iter().any(|w| low.contains(w)) {
        "Could not reach GitHub. Check your internet, then try again."
    } else if low.starts_with("powershell") {
        "Windows could not run the check. Get the zip from GitHub."
    } else if low.starts_with("github has no") {
        "GitHub has no ViceLarp build yet."
    } else {
        "GitHub's newest build could not be read. Try again later."
    }
}

/// Why Install update… can't be pressed for the zip found, if it can't:
/// an install going, one waiting for a restart, or what holds updates.
fn install_why_not(installing: bool, installed: bool, blocked: Option<&'static str>) -> Option<&'static str> {
    if installing {
        Some("An update is being installed")
    } else if installed {
        Some("An update is installed: start ViceLarp.exe again first")
    } else {
        blocked
    }
}

/// The file picker, for a zip, opening in Downloads.
#[cfg(windows)]
fn pick_zip(start: Option<&Path>) -> Option<PathBuf> {
    let mut dialog = rfd::FileDialog::new()
        .set_title("Choose a ViceLarp zip")
        .add_filter("ViceLarp zip", &["zip"]);
    if let Some(dir) = start {
        dialog = dialog.set_directory(dir);
    }
    dialog.pick_file()
}

#[cfg(not(windows))]
fn pick_zip(_start: Option<&Path>) -> Option<PathBuf> {
    None
}

#[cfg(test)]
mod why_tests {
    use super::install_why_not;

    #[test]
    fn a_newer_build_is_downloaded_only_on_a_click_or_where_the_player_chose_it() {
        use super::{OnNewer, on_newer};
        let (start, check, channel) = ((false, false), (true, true), (true, false));
        // Updating by itself (the default): it comes down, but for one the
        // player skipped or went back from.
        assert_eq!(on_newer("auto", start, false), OnNewer::Download);
        assert_eq!(on_newer("auto", start, true), OnNewer::Quiet);
        assert_eq!(on_newer("auto", check, true), OnNewer::Download, "skipped, but asked");
        // Check and ask: the check at the start only says so.
        assert_eq!(on_newer("check", start, false), OnNewer::Say);
        assert_eq!(on_newer("check", start, true), OnNewer::Quiet, "a skipped build");
        // A Check GitHub click gets it, as before, for Install.
        assert_eq!(on_newer("check", check, false), OnNewer::Download);
        assert_eq!(on_newer("check", check, true), OnNewer::Download, "skipped, but asked");
        // A channel change looks again: it says, it does not fetch.
        assert_eq!(on_newer("check", channel, false), OnNewer::Say);
        assert_eq!(on_newer("check", channel, true), OnNewer::Say);
        // Downloading by itself only where chosen, as before.
        assert_eq!(on_newer("download", start, false), OnNewer::Download);
        assert_eq!(on_newer("download", start, true), OnNewer::Quiet);
        assert_eq!(on_newer("download", channel, true), OnNewer::Download);
        // Off: a click says what is there; nothing is fetched.
        assert_eq!(on_newer("off", check, false), OnNewer::Say);
        assert_eq!(on_newer("off", channel, true), OnNewer::Say);
    }

    #[test]
    fn the_github_chip_says_how_the_build_there_stands() {
        use super::{Relation, Tone, github_chip};
        assert_eq!(github_chip(true, None), Some(("Checking", Tone::Plain)));
        assert_eq!(github_chip(false, None), None);
        assert_eq!(github_chip(false, Some(Err(()))), Some(("Not reachable", Tone::Bad)));
        assert_eq!(github_chip(false, Some(Ok((Relation::Newer, false)))), Some(("Newer build", Tone::Warn)));
        assert_eq!(github_chip(false, Some(Ok((Relation::Newer, true)))), Some(("Downloaded", Tone::Good)));
        assert_eq!(github_chip(false, Some(Ok((Relation::Same, false)))), Some(("Up to date", Tone::Good)));
        assert_eq!(github_chip(false, Some(Ok((Relation::Older, false)))), Some(("Up to date", Tone::Good)));
        assert_eq!(github_chip(false, Some(Ok((Relation::Unknown, false)))), Some(("Not compared", Tone::Plain)));
    }

    #[test]
    fn the_build_channel_row_says_what_each_channel_gets() {
        use super::{channel_more, channel_words};
        assert!(channel_words("stable").starts_with("Stable:"));
        assert!(channel_words("beta").starts_with("Beta:"));
        for channel in ["stable", "beta"] {
            // The row's line fits; the rest is on the choice's hover.
            assert!(channel_words(channel).chars().count() <= 60, "{}", channel_words(channel));
        }
        assert!(channel_more("stable").contains("keeps this build until Stable passes it"));
        assert!(channel_more("beta").contains("When Stable is newer, you get Stable"));
        assert_eq!(channel_words("other"), channel_words("stable"));
        assert_eq!(channel_more("other"), channel_more("stable"));
    }

    /// Why GitHub was not read, in plain words with what to do; the raw
    /// answer stays on the chip's hover.
    #[test]
    fn github_trouble_is_said_in_plain_words() {
        use super::github_trouble;
        let no_powershell = "PowerShell said: could not start powershell.exe: No such file or directory (os error 2)";
        let cases = [
            no_powershell,
            "PowerShell did not answer",
            "GitHub did not answer: No such host is known. (raw.githubusercontent.com:443)",
            "GitHub did not answer: HTTP 403",
            "GitHub did not answer: The operation has timed out.",
            "PowerShell said: Stopped after 20 minutes without an end: try again later.",
            "GitHub has no ViceLarp build yet",
            "the build vicelarp-0a1b2c3d is not usable: no commit",
            "GitHub's answer was cut short",
            "the build vicelarp-0a1b2c3d is still going online: build.txt is another build's",
        ];
        for raw in cases {
            let plain = github_trouble(raw);
            assert!(plain.chars().count() <= 60, "{plain}");
            assert!(!plain.contains("PowerShell") && !plain.contains("os error") && !plain.contains("HTTP"), "{plain}");
        }
        assert!(github_trouble(no_powershell).starts_with("Windows could not run the check"));
        assert_eq!(github_trouble("PowerShell did not answer"), github_trouble(no_powershell));
        let offline = github_trouble("GitHub did not answer: No such host is known.");
        assert!(offline.contains("Check your internet"), "{offline}");
        for raw in &cases[3..6] {
            assert_eq!(github_trouble(raw), offline, "{raw}");
        }
        assert_eq!(github_trouble("GitHub has no ViceLarp build yet"), "GitHub has no ViceLarp build yet.");
        assert_eq!(github_trouble(cases[9]), "A new build is going online. Try again in 5 minutes.");
        assert_eq!(github_trouble("GitHub's answer was cut short"), github_trouble(cases[7]));
    }

    #[test]
    fn a_disabled_install_says_why() {
        assert_eq!(install_why_not(false, false, None), None);
        assert_eq!(install_why_not(true, false, Some("x")), Some("An update is being installed"));
        assert_eq!(install_why_not(false, true, None), Some("An update is installed: start ViceLarp.exe again first"));
        assert_eq!(install_why_not(false, false, Some("Close the game first")), Some("Close the game first"));
    }
}
