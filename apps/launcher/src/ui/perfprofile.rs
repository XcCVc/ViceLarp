//! The Profile section at the top of the Graphics page (`crate::perfprofile`)
//! and auto-tune's pick in it (`crate::autotune`): "Recommended for this
//! PC" with its Apply, a drop-down of the eight profiles with the one that
//! suits this PC marked, the picked one's line, and what a pick changed
//! with its Undo.
//!
//! Potato is picked through Potato mode's own two clicks (its card, just
//! below): picking it here asks, as its switch does.

use eframe::egui::{self, RichText};

use super::theme::*;
use super::widgets::{self, Icon, button, card_with, setting};
use super::App;
use crate::autotune::{self, Offer};
use crate::perfprofile::{self, ALL, Applied, Machine, Profile};

/// The section's state.
#[derive(Default)]
pub struct TuneView {
    /// Wine, read once.
    wine: std::cell::OnceCell<bool>,
    /// The latest pick, for its list of changes and its Undo.
    last: Option<Applied>,
}

impl App {
    /// The PC as the profiles see it, and the card's name.
    pub(super) fn tune_machine(&self) -> (Machine, Option<String>) {
        let wine = *self.tune.wine.get_or_init(autotune::on_wine);
        // The output fitted to the screen only where the launcher has not
        // picked Series S (`crate::fitscreen`).
        let display = self.display.filter(|_| self.settings.console != "series-s");
        (
            Machine::of(self.card.as_ref(), self.refresh_hz, wine).on_display(display),
            self.card.as_ref().map(|c| c.name.clone()),
        )
    }

    /// The profile that suits this PC. By the card's own answer, not by the
    /// option: turned on where it changes nothing, it says nothing of the card.
    fn tune_recommended(&self, m: &Machine) -> Profile {
        autotune::recommend_on(m, self.card_check.option_helps())
    }

    /// A first start whose graphics were never picked: the profile that
    /// suits this PC, to offer or to begin with (quiet: nothing to offer, or
    /// answered for this PC). Nothing is applied here.
    pub(super) fn tune_first_offer(&self) -> Offer {
        let (m, name) = self.tune_machine();
        let recommended = self.tune_recommended(&m);
        let current = perfprofile::current(&self.settings, &m);
        let print = autotune::fingerprint(&m, name.as_deref());
        // (The upscaler, render size, cap and console: `wants_recommended`.)
        let s = &self.settings;
        let unset = [&s.frame_generation, &s.frame_generator, &s.fsr_version, &s.resolution].iter().all(|v| v.is_empty());
        let default = autotune::is_default(recommended, &m)
            && unset
            && autotune::f10_untouched(super::screen_files(&self.settings, &self.paths).f10.as_deref());
        let player = if default { autotune::Player::NewOnDefault } else { autotune::Player::New };
        autotune::offer(self.card.is_some(), player, false, &self.settings.autotune_seen, &print, current, recommended)
    }

    /// The first start's offer answered: Apply picks `p` as the Profile
    /// section does (with its Undo there); either answer is kept for this
    /// PC, so the Graphics page does not ask again.
    pub(super) fn tune_first_answer(&mut self, ctx: &egui::Context, apply: Option<Profile>) {
        let (m, name) = self.tune_machine();
        self.settings.autotune_seen = autotune::fingerprint(&m, name.as_deref());
        if let Some(p) = apply {
            self.pick_profile(ctx, p, &m);
        }
    }

    /// The Profile section, at the top of the Graphics page: the profile
    /// that suits this PC with its Apply (with a card known), the chooser,
    /// and what the last pick changed with its Undo.
    pub(super) fn profile_bar(&mut self, ui: &mut egui::Ui) {
        let (m, name) = self.tune_machine();
        let recommended = self.tune_recommended(&m);
        let current = perfprofile::current(&self.settings, &m);
        let print = autotune::fingerprint(&m, name.as_deref());
        let known = self.card.is_some();
        let mut pick: Option<Profile> = None;
        let mut undo = false;
        let mut keep = false;
        let body = |ui: &mut egui::Ui, pick: &mut Option<Profile>, undo: &mut bool, keep: &mut bool| {
            if known {
                let hover = format!(
                    "For {}: {}",
                    autotune::detected(&m, name.as_deref()),
                    crate::perfprofile::about_on(recommended, &m)
                );
                setting(ui, "Recommended for this PC", &recommended_line(recommended), |ui| {
                    match recommended_act(current, recommended) {
                        Rec::Apply => {
                            if button(ui, None, "Apply", true, true)
                                .on_hover_text(format!("{hover} What changes shows here, with Undo."))
                                .clicked()
                            {
                                *pick = Some(recommended);
                            }
                        }
                        Rec::InUse => {
                            ui.label(RichText::new("In use").size(13.0).color(SOFT)).on_hover_text(hover.as_str());
                        }
                    }
                });
                widgets::divider(ui);
            }
            let line = crate::perfprofile::about_on(current, &m);
            setting(ui, "Performance profile", &line, |ui| {
                if let Some(p) = profile_combo(ui, current, recommended, &m) {
                    *pick = Some(p);
                }
            });
            if let Some(a) = &self.tune.last {
                let changes = a.changes();
                ui.add_space(2.0);
                ui.label(
                    RichText::new(format!("{} changed, from the next start:", a.profile.name()))
                        .size(12.5)
                        .color(SOFT),
                );
                egui::Grid::new("profile_changes").num_columns(3).spacing([16.0, 3.0]).show(ui, |ui| {
                    for c in &changes {
                        ui.label(RichText::new(c.name).size(12.5).color(SOFT));
                        ui.label(RichText::new(&c.from).size(12.5).color(WEAK));
                        ui.label(RichText::new(format!("→  {}", c.to)).size(12.5).color(TEXT));
                        ui.end_row();
                    }
                });
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    if button(ui, None, "Undo", false, true).clicked() {
                        *undo = true;
                    }
                    if button(ui, None, "Keep", false, true).clicked() {
                        *keep = true;
                    }
                });
            }
        };
        card_with(ui, Icon::Gauge, "Profile", |_| {}, |ui| body(ui, &mut pick, &mut undo, &mut keep));

        let ctx = ui.ctx().clone();
        if keep {
            self.tune.last = None;
        }
        if undo && let Some(a) = self.tune.last.take() {
            let n = perfprofile::undo(&mut self.settings, &a);
            self.toast(&ctx, Icon::Check, GOOD, format!("{} undone: {n} settings put back", a.profile.name()));
        }
        if let Some(p) = pick {
            // A pick here answers the first start's offer for this PC.
            self.settings.autotune_seen = print;
            self.pick_profile(&ctx, p, &m);
        }
    }

    fn pick_profile(&mut self, ctx: &egui::Context, p: Profile, m: &Machine) {
        match p {
            Profile::Custom => {}
            // Potato mode's own two clicks: its card below shows what changes.
            Profile::Potato if !self.settings.potato => {
                self.tune.last = None;
                self.potato_confirm.click();
                // Glass may have the card at the foot of the page: it comes into view.
                if super::glass::on() {
                    super::glass::play::jump_to(ctx, "Potato mode");
                }
                self.toast(ctx, Icon::Gauge, ACCENT, "Potato mode: see what changes below, then Apply potato mode");
            }
            _ => match perfprofile::apply(&mut self.settings, p, m) {
                Some(a) if !a.changes().is_empty() => {
                    let n = a.changes().len();
                    self.toast(ctx, Icon::Check, GOOD, format!("{}: {n} settings changed", p.name()));
                    self.tune.last = Some(a);
                }
                _ => {
                    self.toast(ctx, Icon::Check, GOOD, format!("{} is already set", p.name()));
                }
            },
        }
    }
}

/// The profiles' drop-down: the one in force shown, the one that suits this
/// PC marked. Gives the profile picked.
fn profile_combo(ui: &mut egui::Ui, current: Profile, recommended: Profile, m: &Machine) -> Option<Profile> {
    let mut picked = None;
    let open = egui::Id::unique("perf_profile_open");
    let words = |p: Profile| {
        if p == recommended { format!("{}  ·  recommended", p.name()) } else { p.name().to_owned() }
    };
    let inner = egui::ComboBox::from_id_salt("perf_profile")
        .width(270.0)
        .height(360.0)
        .selected_text(RichText::new(words(current)).color(TEXT))
        .icon(widgets::chevron_icon(open))
        .show_ui(ui, |ui| super::padnav::follows(ui, |ui| {
            for (i, p) in ALL.into_iter().enumerate() {
                let t = widgets::unfold(ui, open, i);
                ui.scope(|ui| {
                    ui.multiply_opacity(t);
                    let r = ui.selectable_label(p == current, words(p)).on_hover_text(crate::perfprofile::about_on(p, m));
                    if r.clicked() && p != current {
                        picked = Some(p);
                    }
                });
            }
        }));
    if inner.inner.is_none() {
        widgets::folded(ui, open);
    }
    widgets::field_light(ui, &inner.response);
    widgets::focus_ring(ui, &inner.response, inner.response.rect, 3.0);
    picked
}

/// The "Recommended for this PC" row's trailing: Apply until the profile
/// is the one in use.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Rec {
    Apply,
    InUse,
}

fn recommended_act(current: Profile, recommended: Profile) -> Rec {
    if current == recommended { Rec::InUse } else { Rec::Apply }
}

/// The row's line: the profile and what it is for, short (its whole line
/// is on the hover).
fn recommended_line(p: Profile) -> String {
    let what = match p {
        Profile::MaxQuality => "the sharpest picture",
        Profile::Balanced => "the everyday pick",
        Profile::HighFps => "more frames for a fast display",
        Profile::Competitive => "the least delay from input to screen",
        Profile::FrameGen => "smoother motion with generated frames",
        Profile::Quiet => "less work, so the card runs cooler",
        Profile::Potato => "smooth over sharp for a weak PC",
        Profile::Custom => "your own values",
    };
    format!("{}: {what}.", p.name())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_recommended_row_offers_apply_until_it_is_in_use() {
        assert_eq!(recommended_act(Profile::Custom, Profile::HighFps), Rec::Apply);
        assert_eq!(recommended_act(Profile::Balanced, Profile::HighFps), Rec::Apply);
        assert_eq!(recommended_act(Profile::HighFps, Profile::HighFps), Rec::InUse);
        let bar = include_str!("perfprofile.rs");
        assert!(bar.contains("setting(ui, \"Recommended for this PC\""));
        assert!(bar.contains("\"Undo\""), "a pick shows what changed, with Undo");
    }

    #[test]
    fn the_recommended_row_says_its_line_in_60_characters_or_fewer() {
        for p in ALL {
            let line = recommended_line(p);
            assert!(line.starts_with(p.name()) && line.len() > p.name().len() + 10, "{line}");
            assert!(line.chars().count() <= 60, "{line}");
        }
    }
}
