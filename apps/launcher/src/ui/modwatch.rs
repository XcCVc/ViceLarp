//! Autopilot for mods' side of the window (`crate::modwatch`): the mods on
//! at each normal start and how the run ended, kept when it ends; the Mods
//! page's card (Glass) and the Play page's Ready row that name the mod that
//! came on before a crash or a slower run, with one button to turn it off
//! and Undo. Nothing is turned off without that click.

use eframe::egui::{self, Label, RichText};

use super::App;
use super::glass::{tokens::*, widgets as gw};
use super::theme::{BAD, GOOD, WARN};
use super::widgets::{Icon, NoticeTone};
use crate::hunt;
use crate::modman::ModEntry;
use crate::modwatch::{self, Finding, Group, Happened, ModRun};
use crate::run::Phase;

#[derive(Default)]
pub(super) struct ModWatchView {
    /// The mods on when the running game started (none: not a normal
    /// start).
    starting: Option<Vec<String>>,
    /// What the last Turn off did, for its Undo.
    done: Option<Done>,
    /// A preview's finding (nothing on the disk changes).
    preview: Option<Finding>,
    #[cfg(feature = "preview")]
    previewed: bool,
}

struct Done {
    name: String,
    turned: Vec<ModEntry>,
}

/// What a click asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::ui) enum Act {
    /// Turn off the finding's suspect at this place (the newest first).
    TurnOff(usize),
    Undo,
    KeepOn,
    /// The Play row itself: the Mods page, where the card is.
    Show,
}

/// The Play page's Ready row for it: its detail, the hover's words, its
/// button and the click it makes, and whether it wants a look.
pub(in crate::ui) struct Row {
    pub detail: String,
    pub more: String,
    pub button: String,
    pub act: Act,
    pub wants_look: bool,
}

impl App {
    /// At a normal start: the mods that will load (none when mods are off).
    pub(super) fn modwatch_at_start(&mut self) {
        self.refresh_mods();
        let mods = if self.mods_load() {
            self.mods.iter().filter(|m| m.enabled).map(|m| m.display.clone()).collect()
        } else {
            Vec::new()
        };
        self.modwatch.starting = Some(mods);
    }

    /// A start that is not a normal run (safe mode, a round of the mod
    /// hunt) keeps nothing.
    pub(super) fn modwatch_not_counted(&mut self) {
        self.modwatch.starting = None;
    }

    /// A normal run ended: kept with its mods and whether it crashed. A
    /// start that did not get as far as the mods is not kept.
    pub(super) fn modwatch_after_run(&mut self, phase: &Phase, counted: bool, played: u64) {
        let Some(mods) = self.modwatch.starting.take() else { return };
        let Phase::Ended { code, .. } = phase else { return };
        if !counted {
            return;
        }
        let lines: Vec<String> = self.game.lines.lock().map(|l| l.iter().cloned().collect()).unwrap_or_default();
        let crashed = match hunt::outcome(*code, self.game.stopped(), &lines) {
            hunt::Outcome::Crashed => true,
            hunt::Outcome::Clean => false,
            hunt::Outcome::NotRun => return,
        };
        // A new run says whether the mod turned off was the cause: its Undo
        // goes (the mod can be turned back on in the list).
        self.modwatch.done = None;
        modwatch::keep(
            &mut self.settings.mod_runs,
            ModRun { number: self.settings.sessions, ended: crate::fmt::now(), seconds: played, crashed, mods, kept: false },
        );
    }

    /// What Autopilot for mods finds now (none while the mod hunt has the
    /// mods folder, or once the player kept them on).
    pub(super) fn modwatch_finding(&mut self) -> Option<Finding> {
        #[cfg(feature = "preview")]
        self.modwatch_preview();
        if let Some(f) = &self.modwatch.preview {
            return self.modwatch.done.is_none().then(|| f.clone());
        }
        // Mods that do not load (turned off on the Mods page) are no cause.
        if self.hunt_going() || !self.settings.mod_menu || self.settings.mod_runs.is_empty() {
            return None;
        }
        if !self.mods_scanned {
            self.refresh_mods();
        }
        let on_now: Vec<String> = self.mods.iter().filter(|m| m.enabled).map(|m| m.display.clone()).collect();
        let files = self.trial_groups();
        let groups: Vec<Group> = files
            .iter()
            .map(|(name, files, installed)| Group { name, files: files.iter().map(String::as_str).collect(), installed: *installed })
            .collect();
        modwatch::find(&self.settings.mod_runs, &self.settings.runs, &on_now, &groups)
    }

    /// The Ready row on Play: the newest mod and its button, or Undo of
    /// the last Turn off.
    pub(in crate::ui) fn modwatch_row(&mut self) -> Option<Row> {
        if let Some(f) = self.modwatch_finding() {
            let first = f.suspects.first()?;
            let detail = modwatch::short(&f);
            let mut more = modwatch::what(&f);
            if f.suspects.len() > 1 {
                more.push_str(" The Mods page lists each.");
            }
            return Some(Row { detail, more, button: format!("Turn off {}", first.name), act: Act::TurnOff(0), wants_look: true });
        }
        let done = self.modwatch.done.as_ref()?;
        Some(Row {
            detail: format!("{} is off: the next start shows whether it was the cause", done.name),
            more: String::new(),
            button: "Undo".to_owned(),
            act: Act::Undo,
            wants_look: false,
        })
    }

    /// Does what a click on the card or the row asks.
    pub(in crate::ui) fn modwatch_act(&mut self, ctx: &egui::Context, act: Act) {
        match act {
            Act::Show => self.go(super::Page::Mods, ctx),
            Act::KeepOn => {
                if self.modwatch.preview.take().is_some() {
                    return;
                }
                // Kept with the run in launcher.ini: the card does not come
                // back for it after a restart.
                if let Some(f) = self.modwatch_finding()
                    && let Some(r) = self.settings.mod_runs.iter_mut().rev().find(|r| r.number == f.run)
                {
                    r.kept = true;
                }
            }
            Act::TurnOff(i) => {
                let Some(f) = self.modwatch_finding() else { return };
                let Some(s) = f.suspects.get(i).cloned() else { return };
                if self.game.phase().busy() {
                    self.toast(ctx, Icon::Clock, WARN, "Close the game first: mods are not changed while it runs");
                    return;
                }
                if self.modwatch.preview.is_some() {
                    self.modwatch.done = Some(Done { name: s.name.clone(), turned: Vec::new() });
                    self.toast(ctx, Icon::Check, GOOD, format!("{} is off. Undo is on the Mods page.", s.name));
                    return;
                }
                if self.mods_held(ctx) {
                    return;
                }
                self.refresh_mods();
                match modwatch::turn_off(&self.mods, &s.files) {
                    Ok(turned) => {
                        self.refresh_mods();
                        self.trial.version += 1;
                        if turned.is_empty() {
                            self.toast(ctx, Icon::Info, WARN, format!("{} is already off", s.name));
                        } else {
                            self.toast(ctx, Icon::Check, GOOD, format!("{} is off. Undo is on the Mods page.", s.name));
                            self.modwatch.done = Some(Done { name: s.name, turned });
                        }
                    }
                    Err(e) => {
                        self.refresh_mods();
                        self.toast(ctx, Icon::Warn, BAD, e);
                    }
                }
            }
            Act::Undo => {
                let Some(done) = self.modwatch.done.take() else { return };
                if self.game.phase().busy() {
                    self.modwatch.done = Some(done);
                    self.toast(ctx, Icon::Clock, WARN, "Close the game first: mods are not changed while it runs");
                    return;
                }
                if self.modwatch.preview.is_none() && self.mods_held(ctx) {
                    self.modwatch.done = Some(done);
                    return;
                }
                let back = modwatch::turn_back_on(&done.turned);
                self.refresh_mods();
                self.trial.version += 1;
                match back {
                    Ok(()) => self.toast(ctx, Icon::Check, GOOD, format!("{} is on again", done.name)),
                    Err(e) => self.toast(ctx, Icon::Warn, BAD, e),
                }
            }
        }
    }

    /// The Mods page's card (Glass): what happened with the run's own
    /// figures, each mod that came on (the newest first) with its button,
    /// and Undo once one is off.
    pub(super) fn modwatch_card(&mut self, ui: &mut egui::Ui) {
        if !super::glass::on() {
            return;
        }
        let mut act: Option<Act> = None;
        if let Some(done) = &self.modwatch.done {
            let title = format!("{} is off", done.name);
            gw::notice_with(ui, "modwatch-done", NoticeTone::Ok, "Autopilot", &title, |ui| {
                ui.add(
                    Label::new(
                        RichText::new("Renamed to .off, nothing deleted. The next start shows whether it was the cause.")
                            .font(body(FOOTNOTE))
                            .color(TEXT_2),
                    )
                    .wrap(),
                );
                if gw::button(ui, None, "Undo", false, true, false, 0.0).clicked() {
                    act = Some(Act::Undo);
                }
            });
        }
        if let Some(f) = self.modwatch_finding() {
            let one = f.suspects.len() == 1;
            let title = match (&f.happened, one) {
                (Happened::Crashed { .. }, true) => format!("The last run crashed after {} came on", f.suspects[0].name),
                (Happened::Crashed { .. }, false) => format!("The last run crashed after {} mods came on", f.suspects.len()),
                (Happened::Slower { .. }, true) => format!("The last run was slower after {} came on", f.suspects[0].name),
                (Happened::Slower { .. }, false) => format!("The last run was slower after {} mods came on", f.suspects.len()),
            };
            gw::notice_with(ui, "modwatch", NoticeTone::Warn, "Autopilot", &title, |ui| {
                ui.add(Label::new(RichText::new(modwatch::what(&f)).font(body(FOOTNOTE)).color(TEXT_2)).wrap());
                ui.add_space(2.0);
                for (i, s) in f.suspects.iter().enumerate() {
                    ui.horizontal(|ui| {
                        if gw::button(ui, None, &format!("Turn off {}", s.name), i == 0, true, false, 0.0)
                            .on_hover_text(format!("Renames {} to .off: nothing is deleted, and Undo puts it back", s.files.join(", ")))
                            .clicked()
                        {
                            act = Some(Act::TurnOff(i));
                        }
                        if i == 0 && !one {
                            ui.label(RichText::new("the newest").font(body(CAPTION)).color(TEXT_3));
                        }
                    });
                }
                ui.add_space(2.0);
                ui.horizontal(|ui| {
                    ui.add(
                        Label::new(
                            RichText::new("Nothing is turned off until you click. Turn off renames its files to .off; Undo puts them back.")
                                .font(body(CAPTION))
                                .color(TEXT_3),
                        )
                        .wrap(),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if gw::button(ui, None, if one { "Keep it on" } else { "Keep them on" }, false, true, false, 0.0).clicked() {
                            act = Some(Act::KeepOn);
                        }
                    });
                });
            });
        }
        if let Some(act) = act {
            let ctx = ui.ctx().clone();
            self.modwatch_act(&ctx, act);
        }
    }

    /// `LARPCITY_PREVIEW_MODWATCH=crash|slower` (preview builds only): a
    /// finding worked out by the real rules from runs made up here (the
    /// preview folder's Kerosene and GG Extras came on before the last
    /// one). Turn off changes nothing on the disk.
    #[cfg(feature = "preview")]
    fn modwatch_preview(&mut self) {
        if std::mem::replace(&mut self.modwatch.previewed, true) {
            return;
        }
        let Ok(kind) = std::env::var("LARPCITY_PREVIEW_MODWATCH") else { return };
        let now = crate::fmt::now();
        let h = |number: u32, crashed: bool, mods: &[&str]| ModRun {
            number,
            ended: now - u64::from(10 - number) * 3_600,
            seconds: 1_460,
            crashed,
            mods: mods.iter().map(|m| (*m).to_owned()).collect(),
            kept: false,
        };
        let run = |number: u32, average: f64, low: f64| crate::runs::Run {
            number,
            ended: now - u64::from(10 - number) * 3_600,
            seconds: 1_460,
            build: None,
            report: crate::run::FrameReport {
                average_fps: average,
                p99_ms: 9.0,
                low1_fps: low,
                on_screen_fps: None,
                compiled: None,
                card_busy: None,
                card_at_limit: None,
                card_memory: None,
            },
            switches: vec![("frame_rate".into(), "144".into())],
        };
        let crashed = kind == "crash";
        let history = vec![
            h(6, false, &[]),
            h(7, false, &[]),
            h(8, false, &["Kerosene.asi"]),
            h(9, crashed, &["Kerosene.asi", "GG-Extras.asi"]),
        ];
        let runs = vec![run(6, 141.2, 96.4), run(7, 138.7, 92.1), run(9, 104.3, 58.6)];
        let on: Vec<String> = ["Kerosene.asi", "GG-Extras.asi"].iter().map(|m| (*m).to_owned()).collect();
        self.modwatch.preview = modwatch::find(&history, &runs, &on, &[]);
    }
}
