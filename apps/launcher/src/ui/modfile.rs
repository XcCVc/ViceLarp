//! "Add a mod file you downloaded…" on the Mods page ([`crate::modfile`]):
//! the file picker, the look at a copy in the quarantine, the confirmation
//! sheet (a second click when it warns strongly), then the install on trial
//! with its checkpoint ([`crate::modfile::install`]), as a library mod's.
//!
//! Nothing here happens by itself, nothing in the file is run, and GitHub
//! is never asked about it: its key is a `local_file/` one, which no library
//! row and no update look can hold. Its sign is always Not tested.

use std::path::{Path, PathBuf};

use eframe::egui::{self, Color32, Id, Label, RichText};

use super::App;
use super::theme::*;
use super::updates::Pending;
use super::widgets::{Icon, bad_line, button, caps_job, chip, copy_button, icon_line, warn_line};
use crate::fmt;
use crate::modfile::{self, Picked};
use crate::modget;
use crate::modlib::{self as lib, Entry};
use crate::trial;

const ROW_TIP: &str = "A .asi, .dll or .zip you downloaded yourself. A copy is looked at, \
    then installed on trial with a checkpoint of your saves. Nothing in it is run.";
const PLAIN_IMPORTS: &str = "Nothing unusual found in what it imports. That is not a promise: \
    a file can do more than its imports show.";
const CHECKPOINT: &str = "Before any file goes in: a backup of your saves \
    (\"Before installing …\" on the save timeline) and a note of the mods that are on. \
    If the game then crashes with it on, the launcher offers to turn it off and to give your saves back. \
    After two runs that end well, its trial is over.";

/// Where an added file is.
#[derive(Default)]
enum Flow {
    #[default]
    Idle,
    /// Copied and looked at, off the window's thread.
    Looking(Pending<Result<Picked, String>>),
    /// The sheet waits for an answer.
    Review(Box<Picked>),
    /// The install, the sheet still up.
    Installing {
        picked: Box<Picked>,
        done: Pending<Result<trial::Installed, String>>,
    },
}

#[derive(Default)]
pub(super) struct FileView {
    flow: Flow,
    /// Why the last file was refused or did not go in: under the button
    /// until the next one.
    failed: Option<String>,
    /// The library's trial notes are read again once the game is not
    /// running, so they hold the new mod before anything writes them.
    reload: bool,
    /// `LARPCITY_PREVIEW_MODFILE` was looked for, and a file came from it:
    /// that one is never installed.
    #[cfg(feature = "preview")]
    preview: (bool, bool),
}

/// Why Install cannot be pressed now, if it cannot.
fn why_not(playing: bool, installing: bool, strong: bool, sure: bool) -> Option<&'static str> {
    if installing {
        Some("Installing…")
    } else if playing {
        Some("Close the game first: nothing is installed while it runs.")
    } else if strong && !sure {
        Some("Read the warnings above first.")
    } else {
        None
    }
}

impl FileView {
    /// A file is looked at, asked about or put in.
    pub(super) fn open_now(&self) -> bool {
        !matches!(self.flow, Flow::Idle)
    }

    /// A file is going in.
    pub(super) fn installing(&self) -> bool {
        matches!(self.flow, Flow::Installing { .. })
    }
}

impl App {
    /// Under the Mods page's head: the button, and why the last file did
    /// not go in.
    pub(super) fn modfile_row(&mut self, ui: &mut egui::Ui) {
        let mut pick = false;
        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            pick = self.modfile_button(ui);
            ui.label(
                RichText::new("Copied, checked, installed on trial. Nothing is run.")
                    .size(12.5)
                    .color(WEAK),
            );
        });
        self.modfile_failed(ui);
        ui.add_space(6.0);
        if pick {
            self.modfile_pick(ui.ctx());
        }
    }

    /// "Add a mod file you downloaded…" alone (Glass puts it beside the
    /// Mods page's filters). Whether it was pressed: `modfile_pick` then.
    pub(super) fn modfile_button(&mut self, ui: &mut egui::Ui) -> bool {
        #[cfg(feature = "preview")]
        self.modfile_preview();
        let looking = matches!(self.modfile.flow, Flow::Looking(_));
        let words = if looking {
            "Looking at the file…"
        } else {
            "Add a mod file you downloaded…"
        };
        button(ui, None, words, false, !looking)
            .on_hover_text(ROW_TIP)
            .clicked()
    }

    /// Why the last file did not go in, if it did not.
    pub(super) fn modfile_failed(&mut self, ui: &mut egui::Ui) {
        if let Some(why) = self.modfile.failed.clone() {
            bad_line(ui, &why);
        }
    }

    /// Whether adding or installing must wait: the game runs, an update
    /// or the mod hunt has the mods, or the library is adding a mod.
    fn modfile_held(&mut self, ctx: &egui::Context) -> bool {
        if self.game.phase().busy() {
            self.toast(
                ctx,
                Icon::Clock,
                WARN,
                "Close the game first: nothing is added or changed while it runs",
            );
            return true;
        }
        if self.mods_held(ctx) {
            return true;
        }
        if self.modfile_library_busy() {
            self.toast(
                ctx,
                Icon::Clock,
                WARN,
                "One mod at a time: wait for the library's to finish",
            );
            return true;
        }
        false
    }

    /// The library is downloading, showing or installing a mod (asking
    /// GitHub about one is no matter): its rows', and the updates Your mods
    /// offers.
    fn modfile_library_busy(&self) -> bool {
        let busy = |e: &Entry| {
            self.trial_smart(e)
                .busy
                .is_some_and(|b| b != "Asking GitHub…")
        };
        self.modlib.entries.iter().any(busy)
            || self.trial.newer().into_iter().any(|n| {
                let repo = lib::Repo {
                    id: n.id,
                    full_name: n.repo,
                    description: String::new(),
                    stars: 0,
                    license: String::new(),
                    pushed: 0,
                    fork: false,
                    topics: Vec::new(),
                    archived: false,
                    created: 0,
                };
                busy(&Entry::of(repo))
            })
    }

    pub(super) fn modfile_pick(&mut self, ctx: &egui::Context) {
        if !matches!(self.modfile.flow, Flow::Idle) || self.modfile_held(ctx) {
            return;
        }
        if let Some(src) = pick_mod_file(crate::update::downloads().as_deref()) {
            self.modfile_look(src);
        }
    }

    /// The copy and the look start.
    fn modfile_look(&mut self, src: PathBuf) {
        self.modfile.failed = None;
        let root = self.paths.root.clone();
        match Pending::spawn("mod-file", self.wake.clone(), move || {
            modfile::bring_in(&root, &src)
        }) {
            Some(p) => self.modfile.flow = Flow::Looking(p),
            None => self.modfile.failed = Some("The look could not start: try again.".into()),
        }
    }

    /// Once a frame, after the library's sheet: the look's and the
    /// install's answers, the trial notes read again, and the sheet.
    pub(super) fn modfile_frame(&mut self, ctx: &egui::Context) {
        self.modfile_poll(ctx);
        self.modfile_sheet(ctx);
    }

    fn modfile_poll(&mut self, ctx: &egui::Context) {
        match &self.modfile.flow {
            Flow::Looking(p) => {
                if let Some(result) = p.take() {
                    self.modfile.flow = match result {
                        Ok(picked) => Flow::Review(Box::new(picked)),
                        Err(why) => {
                            self.modfile.failed = Some(why);
                            Flow::Idle
                        }
                    };
                }
            }
            Flow::Installing { done, .. } => {
                if let Some(result) = done.take()
                    && let Flow::Installing { picked, .. } = std::mem::take(&mut self.modfile.flow)
                {
                    let p = &picked.prepared;
                    modget::clear_quarantine(&self.paths.root, &p.repo, &p.tag);
                    match result {
                        Ok(done) => {
                            let mut words =
                                format!("{} installed on trial. {}", done.name, done.checkpoint);
                            if !done.kept_aside.is_empty() {
                                words.push_str(&format!(
                                    " Kept beside it: {}.",
                                    done.kept_aside.join(", ")
                                ));
                            }
                            words.push_str(" Its switch is under Your mods.");
                            self.toast(ctx, Icon::Check, GOOD, words);
                        }
                        Err(why) => self.modfile.failed = Some(why),
                    }
                    self.modfile.reload = true;
                    self.refresh_mods();
                }
            }
            Flow::Idle | Flow::Review(_) => {}
        }
        // The library's view of the notes holds the new mod before it
        // writes them again (a run's end, a switch).
        if self.modfile.reload && !self.game.phase().busy() {
            self.modfile.reload = false;
            self.trial_reload();
        }
    }

    /// The confirmation sheet, over everything else.
    fn modfile_sheet(&mut self, ctx: &egui::Context) {
        let (picked, installing) = match &self.modfile.flow {
            Flow::Review(p) => (p.as_ref(), false),
            Flow::Installing { picked, .. } => (picked.as_ref(), true),
            Flow::Idle | Flow::Looking(_) => return,
        };
        let p = &picked.prepared;
        let strong = p.strong();
        let screen = ctx.content_rect();
        let w = 640.0f32.min(screen.width() - 48.0).max(360.0);
        let max_h = (screen.height() - 120.0).max(320.0);
        let playing = self.game.phase().busy();
        let (mut install, mut cancel) = (false, false);
        let sure_id = Id::unique(("mod-file-sure", &p.sha256));
        let mut sure = ctx.data(|d| d.get_temp::<bool>(sure_id)).unwrap_or(false);
        let blocked = why_not(playing, installing, !strong.is_empty(), sure);
        let glass = super::glass::on();
        let shown = if glass {
            super::glass::sheet::shown(ctx, Id::unique("mod-file-sheet-shown"), None)
        } else {
            1.0
        };
        let modal = if glass {
            use super::glass::{sheet, tokens};
            egui::Modal::new(Id::unique("mod-file-sheet"))
                .area(
                    egui::Modal::default_area(Id::unique("mod-file-sheet")).anchor(
                        egui::Align2::CENTER_CENTER,
                        egui::vec2(0.0, sheet::offset(shown)),
                    ),
                )
                .frame(
                    egui::Frame::new()
                        .fill(Color32::from_rgb(0x1C, 0x18, 0x31))
                        .stroke(egui::Stroke::new(1.0, tokens::white(12)))
                        .corner_radius(tokens::R_SHEET)
                        .shadow(egui::Shadow {
                            offset: [0, 18],
                            blur: 60,
                            spread: 0,
                            color: tokens::shadow(0.6),
                        })
                        .inner_margin(26.0),
                )
                .backdrop_color(sheet::backdrop(shown))
        } else {
            egui::Modal::new(Id::unique("mod-file-sheet"))
                .frame(
                    egui::Frame::new()
                        .fill(PANEL)
                        .stroke(egui::Stroke::new(1.0, EDGE))
                        .corner_radius(8.0)
                        .inner_margin(22.0),
                )
                .backdrop_color(Color32::from_black_alpha(170))
        };
        let modal = modal.show(ctx, |ui| {
            ui.set_width(w - 44.0);
            ui.spacing_mut().item_spacing.y = 5.0;
            ui.label(caps_job("Install on trial", display_strong(11.0), WEAK));
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(&picked.name)
                        .font(display_light(28.0))
                        .color(TEXT),
                );
                chip(ui, &modfile::SIGN.label(), WEAK).on_hover_text(lib::NOT_TESTED_TIP);
            });
            line(ui, &modfile::source_words(&p.repo), 13.0, SOFT);
            ui.add_space(6.0);
            egui::ScrollArea::vertical()
                .max_height(max_h - 210.0)
                .show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 4.0;
                    head(ui, "Files");
                    for f in &p.files {
                        line(
                            ui,
                            &format!(
                                "mods\\{}   {}",
                                f.rel.replace('/', "\\"),
                                fmt::bytes(f.size)
                            ),
                            12.5,
                            SOFT,
                        );
                    }
                    if !p.left_out.is_empty() {
                        let names: Vec<String> = p
                            .left_out
                            .iter()
                            .take(6)
                            .map(|(n, _)| lib::plain(n))
                            .collect();
                        line(
                            ui,
                            &format!("Left out of the zip: {}.", names.join(", ")),
                            12.0,
                            WEAK,
                        );
                    }
                    ui.horizontal(|ui| {
                        let sha = format!(
                            "{} ({})   SHA-256 {}",
                            p.asset,
                            fmt::bytes(p.asset_size),
                            modget::short_sha(&p.sha256)
                        );
                        ui.label(RichText::new(sha).font(mono(11.5)).color(WEAK));
                        if copy_button(ui, "Copy", false, true)
                            .on_hover_text(p.sha256.as_str())
                            .clicked()
                        {
                            ui.ctx().copy_text(p.sha256.clone());
                        }
                    });
                    head(ui, "A look inside (nothing was run)");
                    for f in &p.files {
                        let Some(facts) = &f.facts else { continue };
                        let mut words = vec![facts.kind_words()];
                        if facts.signature_block {
                            words.push("has a signature block (not checked)".into());
                        }
                        line(
                            ui,
                            &format!("{}: {}.", modget::leaf(&f.rel), words.join(", ")),
                            12.5,
                            SOFT,
                        );
                        for c in &facts.can {
                            icon_line(
                                ui,
                                Icon::Info,
                                &format!("It {}.", c.words()),
                                if c.strong() { BAD } else { WARN },
                            );
                        }
                        for why in &facts.packed {
                            icon_line(ui, Icon::Warn, &format!("It looks packed: {why}."), BAD);
                        }
                        if facts.can.is_empty() && facts.packed.is_empty() {
                            line(ui, PLAIN_IMPORTS, 12.0, WEAK);
                        }
                    }
                    head(ui, "The checkpoint");
                    line(ui, CHECKPOINT, 12.5, SOFT);
                });
            ui.add_space(8.0);
            if let Some(words) = &picked.replaces {
                warn_line(ui, words);
            }
            if !strong.is_empty() {
                for why in &strong {
                    bad_line(ui, why);
                }
                ui.horizontal(|ui| {
                    super::widgets::toggle(ui, &mut sure);
                    ui.label(
                        RichText::new("I have read this and want it installed anyway")
                            .size(13.0)
                            .color(TEXT),
                    );
                });
            }
            if playing {
                warn_line(
                    ui,
                    "Close the game first: nothing is installed while it runs.",
                );
            }
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                let words = if installing {
                    "Installing…"
                } else if strong.is_empty() {
                    "Install with a checkpoint"
                } else {
                    "Install anyway"
                };
                let r = button(ui, None, words, true, blocked.is_none());
                if r.on_disabled_hover_text(blocked.unwrap_or_default())
                    .clicked()
                {
                    install = true;
                }
                if button(ui, None, "Cancel", false, !installing)
                    .on_hover_text(
                        "The copy is removed from the quarantine; your own file stays where it is",
                    )
                    .clicked()
                {
                    cancel = true;
                }
            });
        });
        ctx.data_mut(|d| d.insert_temp(sure_id, sure));
        if glass {
            super::glass::sheet::step_back(ctx, shown);
        }
        if installing {
            return;
        }
        if modal.should_close() {
            cancel = true;
        }
        if cancel {
            ctx.data_mut(|d| d.remove::<bool>(sure_id));
            if let Flow::Review(picked) = std::mem::take(&mut self.modfile.flow) {
                modget::clear_quarantine(
                    &self.paths.root,
                    &picked.prepared.repo,
                    &picked.prepared.tag,
                );
            }
        } else if install {
            self.modfile_install(ctx);
        }
    }

    /// Install: on trial, with its checkpoint, off the window's thread.
    fn modfile_install(&mut self, ctx: &egui::Context) {
        if self.modfile_held(ctx) {
            return;
        }
        #[cfg(feature = "preview")]
        if self.modfile.preview.1 {
            self.toast(ctx, Icon::Info, WEAK, "The preview installs nothing");
            return;
        }
        let Flow::Review(picked) = std::mem::take(&mut self.modfile.flow) else {
            return;
        };
        self.refresh_mods();
        let on_now: Vec<String> = self
            .mods
            .iter()
            .filter(|m| m.enabled)
            .map(|m| m.display.clone())
            .collect();
        let root = self.paths.root.clone();
        let (file, mods_dir, data) = (
            trial::notes(&root),
            root.join("mods"),
            self.saves_data_dir(),
        );
        let (name, prepared) = (picked.name.clone(), picked.prepared.clone());
        let done = Pending::spawn("mod-file-install", self.wake.clone(), move || {
            let now = fmt::now();
            let stamp = crate::config::stamp(now);
            let req = trial::Request {
                file: &file,
                mods_dir: &mods_dir,
                root: &root,
                data: &data,
                name: &name,
                now,
                stamp: &stamp,
                on_now,
            };
            modfile::install(&req, &prepared)
        });
        self.modfile.flow = match done {
            Some(done) => Flow::Installing { picked, done },
            None => {
                self.toast(
                    ctx,
                    Icon::Info,
                    BAD,
                    "The install could not start: try again",
                );
                Flow::Review(picked)
            }
        };
    }

    /// `LARPCITY_PREVIEW_MODFILE` (preview builds only): a path, looked at
    /// once as if it were picked, for the sheet's pictures. Nothing is
    /// installed in a preview.
    #[cfg(feature = "preview")]
    fn modfile_preview(&mut self) {
        if std::mem::replace(&mut self.modfile.preview.0, true) {
            return;
        }
        if let Ok(path) = std::env::var("LARPCITY_PREVIEW_MODFILE") {
            self.modfile.preview.1 = true;
            self.modfile_look(PathBuf::from(path));
        }
    }
}

fn line(ui: &mut egui::Ui, text: &str, size: f32, colour: Color32) {
    ui.add(Label::new(RichText::new(text).size(size).color(colour)).wrap());
}

fn head(ui: &mut egui::Ui, text: &str) {
    ui.add_space(8.0);
    ui.label(caps_job(text, display_strong(10.5), TEXT));
}

/// The file picker, opening in Downloads: mod files first, any file on
/// request (a program picked is refused with its reason).
#[cfg(windows)]
fn pick_mod_file(start: Option<&Path>) -> Option<PathBuf> {
    let mut dialog = rfd::FileDialog::new()
        .set_title("Choose a mod file you downloaded (.asi, .dll or .zip)")
        .add_filter("Mod file", &["asi", "dll", "zip"])
        .add_filter("Any file", &["*"]);
    if let Some(dir) = start {
        dialog = dialog.set_directory(dir);
    }
    dialog.pick_file()
}

#[cfg(not(windows))]
fn pick_mod_file(_start: Option<&Path>) -> Option<PathBuf> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    /// After a crash the launcher offers to turn the mod off (it no longer
    /// does it by itself), and both install sheets say so the same way.
    #[test]
    fn the_checkpoint_says_what_a_crash_does_as_the_library_does() {
        assert!(CHECKPOINT.contains("offers to turn it off"), "{CHECKPOINT}");
        assert!(!CHECKPOINT.contains("turns it off"), "{CHECKPOINT}");
        let library = include_str!("modtrial.rs");
        assert!(library.contains("offers to turn it off"));
        assert!(!library.contains("the launcher turns it off"));
    }

    /// The notes are read again after an added file goes in, without the
    /// start's work (an install cut short undone, the Play page's notes
    /// replaced).
    /// Play waits for an install under way: F5 works with the sheet up,
    /// and the end of a run would write the trial notes without the mod.
    #[test]
    fn play_waits_while_a_mod_goes_in_and_a_new_start_ends_the_crash_offer() {
        let ui = include_str!("../ui.rs");
        let launch = ui.split("fn launch_game_as(").nth(1).and_then(|s| s.split("\n    fn ").next()).expect("launch_game_as");
        let held = launch.find("self.install_holds_play(ctx)").expect("held");
        assert!(held < launch.find("self.safe_start_answer(").expect("asked"), "held before anything is asked or written");
        assert!(launch.contains("self.trial_offer_over();"));
        // The PC test waits for the Safe Mode question's answer too.
        assert!(include_str!("testcard.rs").contains("!self.askfirst.asks_safe()"));
        let trial = include_str!("modtrial.rs");
        let again = trial.split("Some(Act::OnAgain(i)) =>").nth(1).and_then(|s| s.split("Some(Act::Remove").next()).expect("turn it on again");
        assert!(again.contains("self.trial_switch_at(&ctx, i, true)") && !again.contains("r.id"), "by place: added files have no id");
    }

    #[test]
    fn an_added_file_reloads_the_notes_and_nothing_else() {
        let poll = include_str!("modfile.rs").split("fn modfile_sheet(").next().unwrap();
        assert!(poll.contains("self.trial_reload();"));
        assert!(!poll.contains("self.trial_at_start();"));
    }

    #[test]
    fn install_waits_for_the_game_and_a_second_click() {
        assert_eq!(why_not(false, false, false, false), None);
        assert_eq!(why_not(false, false, true, true), None);
        assert!(
            why_not(false, false, true, false).is_some(),
            "a strong warning wants the second click"
        );
        assert!(
            why_not(true, false, false, false)
                .unwrap()
                .contains("Close the game")
        );
        assert!(why_not(false, true, false, false).is_some(), "not twice");
    }
}
