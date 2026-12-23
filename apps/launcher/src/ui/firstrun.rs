//! "Getting ready": the first start's card at the top of the Play page. It
//! runs what the launcher already has as one flow (finds the game, finds
//! the saves, offers the settings for the card, offers the missing
//! runtimes with their size) and says "Ready" when the game can start
//! (`crate::firstrun`). Nothing is changed or downloaded without a click.

use eframe::egui::{self, RichText, Sense, vec2};

use super::theme::*;
use super::widgets::{self, Icon, button, card_with, chip};
use super::{App, Page, anim, pick_folder};
use crate::autotune::Offer;
use crate::config;
use crate::firstrun::{self, Pick, Saves, State};
use crate::perfprofile::Profile;
use crate::ready::Fetch;
use crate::savefind::Notice;

/// What the first start has done so far.
#[derive(Default)]
pub(super) struct FirstRunView {
    /// When the card first showed (seconds of the window's clock).
    since: Option<f64>,
    /// When every step first settled.
    ready_at: Option<f64>,
    /// The settings step: none until decided; then the profile offered,
    /// what Apply set, or the settings kept.
    pick: Option<Pick>,
    /// The profile offered, for Apply.
    offered: Option<Profile>,
    /// The runtimes' button was clicked: they are fetched from then on.
    get: bool,
    /// Downloads started this start (one try each; "Try again" clears it).
    tried: Vec<Fetch>,
    /// Titles with saves in this folder, and when that was read.
    saves_here: usize,
    saves_read: Option<f64>,
    /// "Hide" was clicked.
    hidden: bool,
}

/// What a click on the card asks for, done once it is drawn.
enum Act {
    Browse,
    Retry,
    Graphics,
    Apply,
    NotNow,
    Play,
    Hide,
}

const STEPS: [&str; 4] = ["Game", "Saves", "Settings for your card", "Runtimes"];

impl App {
    /// A first start: no game started from this launcher yet.
    fn first_start(&self) -> bool {
        #[cfg(feature = "preview")]
        if std::env::var_os("LARPCITY_PREVIEW_FIRSTRUN").is_some() {
            return !self.firstrun.hidden;
        }
        self.settings.sessions == 0 && !self.firstrun.hidden
    }

    /// Each frame: on a first start, works out the settings to offer for
    /// the card (once) and, once the player asked for them, starts the next
    /// missing runtime download.
    pub(super) fn poll_firstrun(&mut self, ctx: &egui::Context) {
        if !self.first_start() {
            return;
        }
        let now = ctx.input(|i| i.time);
        self.firstrun.since.get_or_insert(now);
        if self.firstrun.pick.is_none() {
            let s = &self.settings;
            let wants = self.card.is_some()
                && firstrun::wants_recommended(
                    true,
                    &s.console,
                    &s.upscaler,
                    &s.upscaler_scale,
                    &s.frame_rate,
                );
            // The profile for this PC (`perfprofile`), offered.
            let offer = if wants { self.tune_first_offer() } else { Offer::Quiet };
            self.firstrun.pick = Some(match offer {
                Offer::Suggest(p) => {
                    self.firstrun.offered = Some(p);
                    Pick::Offered(p.name().to_owned(), p == Profile::Potato)
                }
                // This card's default (`autotune::is_default`): with its Undo
                // on the Graphics page, as if Apply was clicked.
                Offer::Begin(p) => {
                    self.tune_first_answer(ctx, Some(p));
                    Pick::Applied(self.picked_words())
                }
                Offer::Quiet => Pick::Kept,
            });
        }
        #[cfg(feature = "preview")]
        if std::env::var_os("LARPCITY_PREVIEW_FIRSTRUN").is_some() {
            return;
        }
        if self.tool.is_busy() || self.game.phase().busy() || self.moving.is_some() {
            return;
        }
        self.refresh_ready(now, false);
        let Some(checks) = self.fresh_checks() else {
            return;
        };
        let missing = firstrun::missing(&checks);
        if let Some(f) = firstrun::fetch_now(&missing, &self.firstrun.tried, self.firstrun.get) {
            self.firstrun.tried.push(f);
            self.fetch_runtime(f);
        }
    }

    /// The ready check, when it was worked out for the settings as they are.
    fn fresh_checks(&self) -> Option<Vec<crate::ready::Check>> {
        let key = self.ready_key();
        self.ready.lock().ok().and_then(|r| {
            r.as_ref()
                .filter(|(k, _)| *k == key)
                .map(|(_, c)| c.clone())
        })
    }

    /// "FSR · Balanced · 120 fps cap", for the settings step.
    fn picked_words(&self) -> String {
        let s = &self.settings;
        let mut words = vec![config::label(config::UPSCALERS, &s.upscaler)];
        if !s.upscaler_scale.is_empty() {
            words.push(config::label(config::UPSCALER_SCALES, &s.upscaler_scale));
        }
        words.push(super::frame_rate_words(&s.frame_rate));
        if !matches!(s.frame_generation.as_str(), "" | "off" | "default") {
            let generator = config::label(config::FRAME_GENERATORS, &s.frame_generator);
            words.push(format!("{} generated frames ({generator})", s.frame_generation));
        }
        words.join("  ·  ")
    }

    fn firstrun_steps(&mut self, now: f64) -> [State; 4] {
        #[cfg(feature = "preview")]
        if let Ok(kind) = std::env::var("LARPCITY_PREVIEW_FIRSTRUN") {
            return preview_steps(&kind);
        }
        let exe = self.settings.game_exe();
        let there = exe.as_ref().is_some_and(|e| e.is_file());
        let game = firstrun::game(
            exe.as_deref(),
            there,
            self.detect_busy(),
            self.detect_scanned(),
            self.detected().map(|d| d.len()),
        );

        if self.firstrun.saves_read.is_none_or(|t| now - t > 3.0) {
            self.firstrun.saves_here =
                crate::saves::titles_with_saves(&self.saves_data_dir()).len();
            self.firstrun.saves_read = Some(now);
        }
        let search = if self.savefind.searching() {
            Saves::Searching(self.savefind.looked())
        } else {
            match &self.savefind.notice {
                Notice::Searching => Saves::Searching(self.savefind.looked()),
                Notice::Using => Saves::Copying,
                Notice::Found(_) | Notice::Picked { .. } => Saves::Offered,
                Notice::Done(what) => Saves::Copied(what.clone()),
                Notice::Failed(why) => Saves::Failed(why.clone()),
                Notice::Hidden | Notice::NotFound { .. } => Saves::Quiet,
            }
        };
        let saves = firstrun::saves(&search, self.firstrun.saves_here);

        let card = self.card.as_ref().map(|c| c.name.as_str());
        let settings = firstrun::settings(card, self.firstrun.pick.as_ref());

        let title = self.tool.title();
        let fetching = [Fetch::Agility, Fetch::Fsr]
            .into_iter()
            .find(|f| self.tool.is_busy() && title == format!("Get {}", f.label()));
        let checks = self.fresh_checks();
        let runtimes =
            firstrun::runtimes(checks.as_deref(), fetching, &self.firstrun.tried, self.firstrun.get);

        [game, saves, settings, runtimes]
    }

    /// The card. Gone once the game has started from here, or after "Hide".
    pub(super) fn firstrun_card(&mut self, ui: &mut egui::Ui) {
        if !self.first_start() {
            return;
        }
        let ctx = ui.ctx().clone();
        let now = ctx.input(|i| i.time);
        let steps = self.firstrun_steps(now);
        // larp.exe beside the launcher too: the card says "Ready" only when
        // Play would start the game.
        let steps_done = firstrun::ready(&steps);
        let ready = steps_done && self.ready();
        if ready {
            self.firstrun.ready_at.get_or_insert(now);
        } else {
            self.firstrun.ready_at = None;
            // Spinners turn while a step works; a step waiting on the
            // player (a folder to pick) draws nothing new until a click or
            // a thread wakes the window.
            if steps.iter().any(|s| matches!(s, firstrun::State::Busy(_))) {
                ctx.request_repaint_after(std::time::Duration::from_millis(250));
            } else if steps.iter().any(|s| matches!(s, firstrun::State::Wait(_))) {
                ctx.request_repaint_after(std::time::Duration::from_secs(1));
            }
        }
        let since = self.firstrun.since.unwrap_or(now);
        let took = self.firstrun.ready_at.map(|at| firstrun::took(at - since));
        let settled = firstrun::settled_count(&steps);
        let busy = self.tool.is_busy() || self.game.phase().busy();
        let missing = self.fresh_checks().map(|c| firstrun::missing(&c)).unwrap_or_default();
        let get_words = firstrun::get_words(&missing);
        let get = self.firstrun.get;
        // (A card that only needs an option on is set up as any other.)
        let cannot = self.card_cannot().filter(|c| !c.option);
        let potato = matches!(self.firstrun.pick, Some(Pick::Offered(_, true)));
        let mut act = None;

        card_with(
            ui,
            Icon::Spark,
            "Getting ready",
            |ui| {
                if ready {
                    chip(ui, "Ready", GOOD);
                } else {
                    chip(ui, &format!("{settled} of {}", steps.len()), ACCENT);
                }
            },
            |ui| {
                let intro = if cannot.is_some() {
                    "This PC's graphics card can't run the game (see the top of the page), so there is no need to set up or download anything yet."
                } else if ready {
                    firstrun::ready_words(&steps)
                } else if steps_done {
                    "All found, but bin\\larp.exe is missing: keep ViceLarp.exe in the Larp folder next to bin\\."
                } else {
                    "First start: ViceLarp finds the game and your saves. Settings and downloads wait for your click."
                };
                ui.label(RichText::new(intro).size(13.0).color(SOFT));
                ui.add_space(10.0);
                // A bar across the card, gliding to the share settled.
                let share = widgets::glide(
                    &ctx,
                    egui::Id::unique("firstrun-bar"),
                    settled as f32 / steps.len() as f32,
                    0.45,
                );
                let (bar, _) = ui.allocate_exact_size(vec2(ui.available_width(), 3.0), Sense::hover());
                ui.painter().rect_filled(bar, 1.5, HAIRLINE);
                let mut fill = bar;
                fill.set_width(bar.width() * share);
                ui.painter()
                    .rect_filled(fill, 1.5, if ready { GOOD } else { ACCENT });
                ui.add_space(12.0);

                for (i, (name, state)) in STEPS.iter().zip(&steps).enumerate() {
                    if i > 0 {
                        ui.add_space(10.0);
                    }
                    step_row(ui, now, name, state, |ui| match (i, state) {
                        (0, State::Need(_)) => {
                            if button(ui, Some(Icon::Folder), "Browse…", true, true).clicked() {
                                act = Some(Act::Browse);
                            }
                        }
                        (2, State::Done(_)) => {
                            if button(ui, None, "Graphics", false, true)
                                .on_hover_text("Every setting, to change what was picked")
                                .clicked()
                            {
                                act = Some(Act::Graphics);
                            }
                        }
                        (2, State::Offer(_)) if potato => {
                            if button(ui, None, "Graphics", true, true).clicked() {
                                act = Some(Act::Graphics);
                            }
                        }
                        (2, State::Offer(_)) => {
                            // Right to left: Apply ends up first.
                            if button(ui, None, "Not now", false, true).clicked() {
                                act = Some(Act::NotNow);
                            }
                            if button(ui, Some(Icon::Check), "Apply", true, true)
                                .on_hover_text("Undo is on the Graphics page")
                                .clicked()
                            {
                                act = Some(Act::Apply);
                            }
                        }
                        (3, State::Offer(_)) => {
                            let words = if get { "Try again" } else { get_words.as_str() };
                            if button(ui, None, words, true, !busy).clicked() {
                                act = Some(Act::Retry);
                            }
                        }
                        _ => {}
                    });
                }

                ui.add_space(14.0);
                ui.horizontal(|ui| {
                    if ready {
                        ui.label(
                            RichText::new(took.as_deref().unwrap_or("Ready"))
                                .font(display(22.0))
                                .color(TEXT),
                        );
                        ui.add_space(12.0);
                        if button(ui, Some(Icon::Play), "Play", true, !busy).clicked() {
                            act = Some(Act::Play);
                        }
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if button(ui, None, "Hide", false, true)
                            .on_hover_text("Hide this card until the next start")
                            .clicked()
                        {
                            act = Some(Act::Hide);
                        }
                    });
                });
            },
        );

        match act {
            Some(Act::Browse) => {
                if let Some(dir) = pick_folder() {
                    self.settings.game_dir = dir.to_string_lossy().into_owned();
                }
            }
            Some(Act::Retry) => {
                self.firstrun.get = true;
                self.firstrun.tried.clear();
            }
            Some(Act::Graphics) => self.go(Page::Graphics, &ctx),
            Some(Act::Apply) => {
                let p = self.firstrun.offered.take();
                self.tune_first_answer(&ctx, p);
                self.firstrun.pick = Some(Pick::Applied(self.picked_words()));
            }
            Some(Act::NotNow) => {
                self.firstrun.offered = None;
                self.tune_first_answer(&ctx, None);
                self.firstrun.pick = Some(Pick::Kept);
            }
            Some(Act::Play) => self.start_game(&ctx),
            Some(Act::Hide) => self.firstrun.hidden = true,
            None => {}
        }
    }
}

/// One step: its mark, its name and where it stands, and `action` on the
/// right.
fn step_row(ui: &mut egui::Ui, now: f64, name: &str, state: &State, action: impl FnOnce(&mut egui::Ui)) {
    let (colour, text_colour) = match state {
        State::Wait(_) => (FAINT, WEAK),
        State::Busy(_) => (ACCENT, SOFT),
        State::Done(_) => (GOOD, SOFT),
        State::Offer(_) => (ACCENT, TEXT),
        State::Need(_) => (BAD, TEXT),
    };
    let lit = anim::toward(
        ui.ctx(),
        egui::Id::unique(("firstrun-step", name)),
        state.settled(),
        0.35,
    );
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = 12.0;
        let (mark, _) = ui.allocate_exact_size(vec2(22.0, 22.0), Sense::hover());
        let p = ui.painter();
        let c = mark.center();
        match state {
            State::Busy(_) => widgets::spinner(p, c, 8.0, now, ACCENT),
            State::Wait(_) => {
                p.circle_stroke(c, 7.0, egui::Stroke::new(1.2, FAINT));
            }
            _ => {
                p.circle_filled(c, 10.0, colour.gamma_multiply(0.14 + 0.1 * lit));
                p.circle_stroke(c, 10.0, egui::Stroke::new(1.0, colour.gamma_multiply(0.6)));
                let icon = match state {
                    State::Done(_) => Icon::Check,
                    State::Offer(_) => Icon::Info,
                    _ => Icon::Warn,
                };
                widgets::paint_icon(p, icon, c, 11.0, colour);
            }
        }
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            ui.horizontal(|ui| {
                ui.label(RichText::new(name).font(semibold(14.0)).color(TEXT));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), action);
            });
            ui.add(egui::Label::new(RichText::new(state.text()).size(12.5).color(text_colour)).wrap());
        });
    });
}

/// Fixed steps for screenshots: `working` mid-way, anything else ready.
#[cfg(feature = "preview")]
fn preview_steps(kind: &str) -> [State; 4] {
    if kind == "working" {
        [
            State::Done("Found in D:\\XboxGames\\Game\\Content".into()),
            State::Busy("Looking for your saves on every drive… 18,240 folders so far".into()),
            State::Done("AMD Radeon RX 9070: AMD FSR  ·  Balanced  ·  120 fps cap".into()),
            State::Busy("Getting AMD FSR files…".into()),
        ]
    } else {
        [
            State::Done("Found in D:\\XboxGames\\Game\\Content".into()),
            State::Done("Your saves are here".into()),
            State::Done("AMD Radeon RX 9070: AMD FSR  ·  Balanced  ·  120 fps cap".into()),
            State::Done("Direct3D 12 runtime and AMD FSR in place".into()),
        ]
    }
}
