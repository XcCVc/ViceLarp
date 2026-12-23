//! Updating by itself (`github_updates` = [`AUTO`], how a launcher comes):
//! GitHub is asked at every start and once an hour while the window is
//! open, a newer build is downloaded, and once nothing else goes on it is
//! put in and the launcher starts again, with no click.
//!
//! What it never does:
//! - It installs only the build GitHub's `latest/` (or `beta/`) names, from
//!   the zip it downloaded itself, checked again against that build's
//!   SHA-256. A zip lying in Downloads or on the Desktop is offered in the
//!   card, as before.
//! - Nothing is asked for, downloaded or put in while the game or a shader
//!   prep runs, nor put in while any other job goes, a question is up or a
//!   field is typed in ([`App::auto_waits`]).
//! - A window that is not in front is left alone: the new one would come up
//!   over whatever the player does there.
//! - A build is tried once (`Settings::update_auto_tried`, written before
//!   the try). One that did not go in is offered in the card from then on,
//!   so a build that cannot be put in never tries again and again.
//! - A build the player went back from is not put in again
//!   (`Settings::update_skipped`); the next one is.

use std::path::Path;
use std::time::Duration;

use eframe::egui;

use super::super::App;
use super::super::widgets::Icon;
use super::super::theme::ACCENT;
use crate::fmt;
use crate::update::github::{self, AUTO, Release};
use crate::update::{self, Candidate, Relation, Stamp};

/// How long the window is left alone (no key, no pointer moved, no job)
/// before an update goes in.
const IDLE_SECS: f64 = 5.0;

/// What becomes of the newest build found, while updating by itself is on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Auto {
    /// It is not one that goes in by itself: the card offers it.
    Offer,
    /// GitHub is being asked, or its zip is coming down.
    Wait,
    /// It goes in as soon as nothing else goes on.
    Install,
}

/// [`Auto`] for the zip `c`. `release`: GitHub's newest, once read;
/// `asking`: it is being asked, or a zip is coming down; `tried`: the
/// commit an update by itself was last tried with; `root`: the Larp folder.
pub(super) fn step(
    c: &Candidate,
    release: Option<&Release>,
    asking: bool,
    (tried, skipped): (&str, &str),
    running: Option<&Stamp>,
    root: &Path,
) -> Auto {
    let is = |commit: &str| c.commit.eq_ignore_ascii_case(commit.trim());
    if c.relation(running) != Relation::Newer || is(tried) || is(skipped) {
        return Auto::Offer;
    }
    match release {
        _ if asking => Auto::Wait,
        Some(r) if is(&r.build.commit) && c.path == r.path(root) => Auto::Install,
        _ => Auto::Offer,
    }
}

/// Whether GitHub is asked now: at the start (`looked` 0), then once an
/// hour, whether or not the last answer came.
fn look_due(looked: u64, now: u64) -> bool {
    github::due(looked, now)
}

impl App {
    /// Updating by itself is on, and this build can be compared.
    pub(super) fn auto_updates(&self) -> bool {
        self.settings.github_updates == AUTO && update::running().is_some()
    }

    fn auto_asking(&self) -> bool {
        let u = &self.updates;
        u.checking.is_some() || u.github_new || u.fetching.is_some() || u.looking.is_some()
    }

    fn auto_step(&self, c: &Candidate) -> Auto {
        step(
            c,
            self.updates.github.as_ref().and_then(|r| r.as_ref().ok()),
            self.auto_asking(),
            (&self.settings.update_auto_tried, &self.settings.update_skipped),
            update::running().as_ref(),
            &self.paths.root,
        )
    }

    /// Whether the card leaves `c` to the update by itself.
    pub(in crate::ui) fn auto_takes(&self, c: &Candidate) -> bool {
        if !self.auto_updates() || self.auto_unsaved() {
            return false;
        }
        // The same build in Downloads too: the one going in is it.
        self.auto_step(c) != Auto::Offer || self.auto_candidate().is_some_and(|(mine, _)| mine.time >= c.time)
    }

    /// `launcher.ini` cannot be read or written: what was tried could not
    /// be kept, so nothing is tried.
    fn auto_unsaved(&self) -> bool {
        self.ini_unreadable || self.save_error.is_some()
    }

    /// Whether the build GitHub names is here as its own download.
    pub(super) fn have_download(&self, r: &Release) -> bool {
        let at = r.path(&self.paths.root);
        self.updates
            .look
            .as_ref()
            .is_some_and(|l| l.found.iter().any(|c| c.path == at && c.commit.eq_ignore_ascii_case(&r.build.commit)))
    }

    /// Something goes on that a restart would cut off or take away.
    fn auto_waits(&self, ctx: &egui::Context) -> bool {
        let in_front = ctx.input(|i| {
            let v = i.viewport();
            super::super::qol::in_front(v.minimized.unwrap_or(false), v.focused.unwrap_or(true))
        });
        !in_front
            || self.update_blocked().is_some()
            || self.running_job().is_some()
            || self.updates.installed_now.is_some()
            || self.moving.is_some()
            || self.modlib.busy()
            || self.savefind.busy()
            || self.trial_open()
            || self.problems.working()
            || self.test_starting()
            || self.best_trying()
            || self.hunt_going()
            || self.whatsnew.open_now()
            || self.welcome.covering()
            || ctx.text_edit_focused()
            || egui::Popup::is_any_open(ctx)
            || ctx.memory(|m| m.top_modal_layer()).is_some()
    }

    /// Every frame: asks GitHub when it is time, and puts a build that is
    /// here in once nothing goes on.
    pub(super) fn poll_auto_update(&mut self, ctx: &egui::Context) {
        if !self.auto_updates() || self.updates.handed_over || self.updates.job.is_some() {
            return;
        }
        let now = ctx.input(|i| i.time);
        if ctx.input(|i| !i.events.is_empty() || i.pointer.any_down()) {
            self.updates.touched = now;
        }
        // Nothing of it while the game runs; its end wakes the window.
        if self.autopilot_busy() {
            self.updates.touched = now;
            return;
        }
        let (looked, clock) = (self.updates.auto_looked, fmt::now());
        if look_due(looked, clock) {
            self.updates.auto_looked = clock;
            self.check_github(false);
        } else {
            ctx.request_repaint_after(Duration::from_secs(github::CHECK_EVERY_SECS.saturating_sub(clock - looked).max(1)));
        }
        if self.auto_unsaved() {
            return;
        }
        let Some((candidate, sha)) = self.auto_candidate() else {
            return;
        };
        if self.auto_waits(ctx) {
            // A job's end, a click or the window coming to the front draws
            // it again; only the quiet seconds are counted below.
            self.updates.touched = now;
            return;
        }
        let left = IDLE_SECS - (now - self.updates.touched);
        if left > 0.0 {
            ctx.request_repaint_after(Duration::from_secs_f64(left));
            return;
        }
        // On the disk before the try: it is never made twice.
        self.settings.update_auto_tried = candidate.commit.clone();
        self.save_now();
        if self.auto_unsaved() {
            return;
        }
        let short = candidate.short().to_owned();
        match self.start_update_of(ctx, candidate, Some(sha)) {
            Ok(()) => self.toast(ctx, Icon::Disk, ACCENT, format!("Updating to ViceLarp {short}. It opens again by itself.")),
            Err(why) => self.updates.failed = Some(why),
        }
    }

    /// The build to put in now, and the SHA-256 its zip must have.
    fn auto_candidate(&self) -> Option<(Candidate, String)> {
        let release = self.updates.github.as_ref()?.as_ref().ok()?;
        let at = release.path(&self.paths.root);
        let found = self.updates.look.as_ref()?.found.iter().find(|c| c.path == at)?;
        (self.auto_step(found) == Auto::Install).then(|| (found.clone(), release.sha256.clone()))
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;
    use crate::update::Build;
    use crate::update::github::Asset;

    const NEW: &str = "bbbbbbbb00000000000000000000000000000000";
    const NEXT: &str = "cccccccc00000000000000000000000000000000";

    fn running() -> Stamp {
        Stamp { commit: "aaaaaaaa00000000000000000000000000000000".into(), time: 100 }
    }

    fn release(commit: &str, time: u64) -> Release {
        let name = format!("ViceLarp-{}.zip", &commit[..8]);
        Release {
            tag: String::new(),
            page: String::new(),
            build: Build { version: "2".into(), commit: commit.into(), time },
            zip: Asset { name: name.clone(), size: 1, url: format!("https://raw.githubusercontent.com/{}/main/latest/{name}", github::REPO) },
            sha256: "0".repeat(64),
            beta: false,
        }
    }

    fn zip(path: PathBuf, commit: &str, time: u64) -> Candidate {
        Candidate { path, version: "2".into(), commit: commit.into(), time, whats_new: None }
    }

    fn root() -> PathBuf {
        PathBuf::from("Larp")
    }

    #[test]
    fn the_build_github_names_goes_in_from_its_own_download_only() {
        let (me, r) = (running(), release(NEW, 200));
        let here = zip(r.path(&root()), NEW, 200);
        let go = |c: &Candidate, r: Option<&Release>, asking| step(c, r, asking, ("", ""), Some(&me), &root());
        assert_eq!(go(&here, Some(&r), false), Auto::Install);
        // The same build, or one that only says so, lying anywhere else.
        for other in ["Downloads/ViceLarp-bbbbbbbb.zip", "Larp/ViceLarp-bbbbbbbb.zip"] {
            assert_eq!(go(&zip(other.into(), NEW, 200), Some(&r), false), Auto::Offer, "{other}");
        }
        // A newer zip than GitHub's: offered, never put in by itself.
        assert_eq!(go(&zip(root().join("updates/ViceLarp-cccccccc.zip"), NEXT, 300), Some(&r), false), Auto::Offer);
        // GitHub not read (no network): offered. Being read: waited for.
        assert_eq!(go(&here, None, false), Auto::Offer);
        assert_eq!(go(&here, None, true), Auto::Wait);
        assert_eq!(go(&here, Some(&r), true), Auto::Wait);
    }

    #[test]
    fn a_build_is_tried_once_and_one_gone_back_from_stays_out() {
        let (me, r) = (running(), release(NEW, 200));
        let here = zip(r.path(&root()), NEW, 200);
        let go = |tried: &str, skipped: &str| step(&here, Some(&r), false, (tried, skipped), Some(&me), &root());
        assert_eq!(go("", ""), Auto::Install);
        assert_eq!(go(NEW, ""), Auto::Offer, "tried before");
        assert_eq!(go(&NEW.to_uppercase(), ""), Auto::Offer);
        assert_eq!(go("", NEW), Auto::Offer, "gone back from, or skipped");
        // The next build is not held by either.
        let next = release(NEXT, 300);
        let c = zip(next.path(&root()), NEXT, 300);
        assert_eq!(step(&c, Some(&next), false, (NEW, NEW), Some(&me), &root()), Auto::Install);
    }

    #[test]
    fn never_the_same_build_an_older_one_or_over_a_local_build() {
        let me = running();
        for (commit, time, who) in [(me.commit.as_str(), 100, Some(&me)), (NEW, 50, Some(&me)), (NEW, 200, None)] {
            let r = release(commit, time);
            let c = zip(r.path(&root()), commit, time);
            assert_eq!(step(&c, Some(&r), false, ("", ""), who, &root()), Auto::Offer, "{commit} {time}");
        }
    }

    #[test]
    fn github_is_asked_at_the_start_and_once_an_hour() {
        assert!(look_due(0, 5_000), "the start");
        assert!(!look_due(5_000, 5_000 + github::CHECK_EVERY_SECS - 1));
        assert!(look_due(5_000, 5_000 + github::CHECK_EVERY_SECS));
    }
}
