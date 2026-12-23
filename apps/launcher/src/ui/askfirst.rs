//! Nothing changes by itself: the Play page's notices for what used to act
//! without a click. Once after an older `launcher.ini` was read, the
//! switches that acted by themselves and are off now, each with a way
//! back ([`config::SwitchedOff`]). The screen fit and the frame-rate cap,
//! offered at the start instead of made ([`fit_offer`], [`cap_offer`]),
//! each with Apply, Not now and Never, and Undo once made. What the Series S
//! guard changed by itself, said until OK. And the switch that asks before
//! it turns on ([`ask_click`]), with its warning ([`asked`]).

use eframe::egui::{self, RichText};

use super::theme::*;
use super::{App, Page};
use super::widgets::{self, Icon, NoticeTone, button, notice_with};
use crate::config::{self, Settings, SwitchedOff};
use crate::fitscreen::Fitted;
use crate::potato::Confirm;

/// What the Play page's "asks first" notices hold.
#[derive(Default)]
pub(super) struct AskFirstView {
    /// The rows of the notice after an older file was read (empty: none).
    said: Vec<SwitchedOff>,
    /// The screen fit offered at this start (`fitscreen::fit`).
    pub(super) fit: Option<Fitted>,
    /// The fit Apply made, and what it changed, for its Undo.
    fit_made: Option<(Fitted, FitBefore)>,
    /// The frame-rate cap offered at this start (`perfprofile::fill_unset_cap`).
    pub(super) cap: Option<String>,
    /// The cap Apply set, and the cap before it, for its Undo.
    cap_made: Option<(String, String)>,
    /// What the Series S guard changed by itself (`fitscreen::follow`),
    /// said until OK.
    pub(super) guard: Option<String>,
    /// The start waiting on the Safe Mode question: the marker's time and
    /// how it was to start.
    safe_ask: Option<(u64, crate::run::Mode)>,
    /// The answer for the marker of that time: true for "Normal start".
    safe_answer: Option<(u64, bool)>,
}

impl AskFirstView {
    /// The Safe Mode question waits for its answer.
    pub(super) fn asks_safe(&self) -> bool {
        self.safe_ask.is_some()
    }
}

/// The Safe Mode question, before Play.
pub(super) const SAFE_WORDS: &str = "The last run did not close cleanly. Start in Safe Mode this \
                                     time? (mods off, frame generation off, windowed)";

/// What a start does about larp.exe's own Safe Mode.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum SafeStart {
    /// Ask first: the marker written at this time stands.
    Ask(u64),
    /// Start; `refuse`: the player said "Normal start" to this marker.
    Go { refuse: bool },
}

/// [`SafeStart`] for the marker that `stands` (`saferun::stands`) and the
/// last answer (the marker's time, and true for "Normal start").
pub(super) fn safe_start(stands: Option<u64>, answered: Option<(u64, bool)>) -> SafeStart {
    match (stands, answered) {
        (None, _) => SafeStart::Go { refuse: false },
        (Some(at), Some((was, refuse))) if was == at => SafeStart::Go { refuse },
        (Some(at), _) => SafeStart::Ask(at),
    }
}

/// The screen fit as an offer: worked out on a copy of the settings by
/// `fit` ([`crate::fitscreen::fit`]), never made here. A decision that
/// changes nothing (the screen's record) is kept at once, as `fit` keeps it.
pub(super) fn fit_offer(
    s: &mut Settings,
    fit: impl FnOnce(&mut Settings) -> Option<Fitted>,
) -> Option<Fitted> {
    let mut copy = s.clone();
    let fitted = fit(&mut copy);
    if fitted.is_none() {
        s.screen_fit = copy.screen_fit;
    }
    fitted
}

/// The fit's question.
pub(super) fn fit_words(f: &Fitted) -> String {
    format!(
        "Your screen is {}. Make the game output at that size, not 4K squeezed down? Same detail, \
         less work.",
        f.resolution.replace('x', " x ")
    )
}

/// "Never" to the fit: the screen kept as decided, so it is not offered
/// again (Graphics > Resolution still sets any size).
pub(super) fn never_fit(s: &mut Settings, display: Option<(u32, u32)>) {
    if let Some((w, h)) = display {
        s.screen_fit = format!("{w}x{h}");
    }
}

/// What a fit changes, to put back.
#[derive(Clone, Debug)]
pub(super) struct FitBefore {
    resolution: String,
    upscaler_scale: String,
}

impl FitBefore {
    pub(super) fn of(s: &Settings) -> Self {
        Self {
            resolution: s.resolution.clone(),
            upscaler_scale: s.upscaler_scale.clone(),
        }
    }

    /// Undo: the output and the render size back, and the screen kept as
    /// decided, so it is not offered again.
    pub(super) fn undo(&self, s: &mut Settings, display: Option<(u32, u32)>) {
        s.resolution = self.resolution.clone();
        s.upscaler_scale = self.upscaler_scale.clone();
        never_fit(s, display);
    }
}

/// The frame-rate cap as an offer: the cap `cap`
/// ([`crate::perfprofile::fill_unset_cap`]) would set, worked out on a copy.
pub(super) fn cap_offer(
    s: &Settings,
    cap: impl FnOnce(&mut Settings) -> Option<String>,
) -> Option<String> {
    let mut copy = s.clone();
    cap(&mut copy)?;
    Some(copy.frame_rate)
}

/// The cap's question.
pub(super) fn cap_words(hz: Option<u32>, cap: &str) -> String {
    format!(
        "Your screen runs at {} Hz. Raise the frame-rate cap to {cap}?",
        hz.unwrap_or_default()
    )
}

/// What `cap_fill` holds after "Never" or an Undo: no cap is offered again.
const CAP_NEVER: &str = "never";

/// "Never" to the cap.
pub(super) fn never_cap(s: &mut Settings) {
    if s.cap_fill.is_empty() {
        s.cap_fill = CAP_NEVER.into();
    }
}

/// Undo of a cap Apply set: the cap before it, and not offered again.
pub(super) fn undo_cap(s: &mut Settings, before: &str) {
    s.frame_rate = before.into();
    never_cap(s);
}

/// The notice's rows for what the read turned off. The Discord status is
/// left out: with no app ID of its own it never showed anything.
pub(super) fn rows(switched_off: &[SwitchedOff]) -> Vec<SwitchedOff> {
    switched_off.iter().copied().filter(|s| *s != SwitchedOff::DiscordStatus).collect()
}

/// A click on a switch that asks before it turns on: off, the first click
/// only asks ([`Confirm::Asked`]) and [`asked`] shows the warning; a click
/// while it asks takes that back; on, a click turns it off at once.
pub(super) fn ask_click(on: &mut bool, confirm: &mut Confirm) {
    if *on {
        *on = false;
        confirm.cancel();
    } else if confirm.asked() {
        confirm.cancel();
    } else {
        confirm.click();
    }
}

/// What a switch that asks shows: on, or asking.
pub(super) fn shown_on(on: bool, confirm: Confirm) -> bool {
    on || confirm.asked()
}

/// Under a switch that asks: the warning with `yes` and Cancel while it
/// asks. Turns `on` on with `yes`; gives whether it did.
pub(super) fn asked(
    ui: &mut egui::Ui,
    on: &mut bool,
    confirm: &mut Confirm,
    warning: &str,
    yes: &str,
) -> bool {
    if !confirm.asked() {
        return false;
    }
    widgets::callout(ui, Icon::Warn, WARN, warning);
    let mut turned_on = false;
    ui.horizontal_wrapped(|ui| {
        if button(ui, Some(Icon::Check), yes, true, true).clicked() {
            *on = confirm.confirm();
            turned_on = *on;
        }
        if button(ui, None, "Cancel", false, true).clicked() {
            confirm.cancel();
        }
    });
    turned_on
}

impl App {
    /// Just after the start: what the read of an older `launcher.ini`
    /// turned off, for the notice.
    pub(super) fn askfirst_at_start(&mut self, switched_off: &[config::SwitchedOff]) {
        self.askfirst.said = rows(switched_off);
    }

    /// Before a start in `mode`: whether larp.exe's own Safe Mode would
    /// start, unasked. If so the question goes on the Play page and the
    /// start waits (None); else whether "Normal start" refuses it.
    pub(super) fn safe_start_answer(
        &mut self,
        ctx: &egui::Context,
        mode: crate::run::Mode,
    ) -> Option<bool> {
        let env = self.settings.environment(&self.paths);
        let cache = crate::migrate::cache_dir(&env, &self.paths);
        let marker = crate::saferun::marker_at(&cache);
        let stands = crate::saferun::stands(&env, marker, &self.settings.mod_runs);
        match safe_start(stands, self.askfirst.safe_answer) {
            SafeStart::Go { refuse } => Some(refuse),
            SafeStart::Ask(at) => {
                self.askfirst.safe_ask = Some((at, mode));
                self.go(Page::Play, ctx);
                if super::glass::on() {
                    // It stands at the page's top.
                    super::glass::play::jump_to(ctx, "Play");
                }
                self.toast(ctx, Icon::Warn, WARN, "Safe Mode or a normal start? Pick one at the top of Play.");
                None
            }
        }
    }

    /// The Safe Mode question, until answered: the answer holds for that
    /// run's marker, and the start goes on.
    pub(super) fn askfirst_safe(&mut self, ui: &mut egui::Ui) {
        let Some((at, mode)) = self.askfirst.safe_ask else {
            return;
        };
        let title = "Start in Safe Mode?";
        let buttons = ["Safe Mode", "Normal start"];
        let Some(i) = widgets::notice(ui, "asks-first-safe", NoticeTone::Warn, title, SAFE_WORDS, &buttons)
        else {
            return;
        };
        self.askfirst.safe_ask = None;
        self.askfirst.safe_answer = Some((at, i != 0));
        let ctx = ui.ctx().clone();
        self.launch_game_as(&ctx, mode);
    }

    /// What the Series S guard changed by itself, until OK.
    pub(super) fn askfirst_guard(&mut self, ui: &mut egui::Ui) {
        let Some(note) = &self.askfirst.guard else {
            return;
        };
        let title = "Changed for this start";
        let ok = widgets::notice(
            ui,
            "asks-first-guard",
            NoticeTone::Neutral,
            title,
            note,
            &["OK"],
        );
        if ok.is_some() {
            self.askfirst.guard = None;
        }
    }

    /// The screen fit: offered, or made with its Undo.
    pub(super) fn askfirst_fit(&mut self, ui: &mut egui::Ui) {
        let vram_mb = self.card.as_ref().map(|c| c.vram_mb);
        if let Some((fitted, before)) = &self.askfirst.fit_made {
            let body = crate::fitscreen::words(fitted);
            let title = "Output fitted to your screen";
            match widgets::notice(
                ui,
                "asks-first-fit",
                NoticeTone::Ok,
                title,
                &body,
                &["OK", "Undo"],
            ) {
                Some(0) => self.askfirst.fit_made = None,
                Some(_) => {
                    before.undo(&mut self.settings, self.display);
                    self.askfirst.fit_made = None;
                }
                None => {}
            }
            return;
        }
        let Some(fitted) = &self.askfirst.fit else {
            return;
        };
        let body = fit_words(fitted);
        let buttons = ["Apply", "Not now", "Never"];
        let title = "Fit the output to your screen?";
        match widgets::notice(
            ui,
            "asks-first-fit",
            NoticeTone::Neutral,
            title,
            &body,
            &buttons,
        ) {
            Some(0) => {
                self.askfirst.fit = None;
                let before = FitBefore::of(&self.settings);
                let files = super::screen_files(&self.settings, &self.paths);
                match files.fit(&mut self.settings, self.display, vram_mb) {
                    Some(f) => self.askfirst.fit_made = Some((f, before)),
                    None => {
                        let ctx = ui.ctx().clone();
                        self.toast(
                            &ctx,
                            Icon::Info,
                            WEAK,
                            "Nothing to change: a size is set now.",
                        );
                    }
                }
            }
            Some(1) => self.askfirst.fit = None,
            Some(_) => {
                self.askfirst.fit = None;
                never_fit(&mut self.settings, self.display);
            }
            None => {}
        }
    }

    /// The frame-rate cap: offered, or set with its Undo.
    pub(super) fn askfirst_cap(&mut self, ui: &mut egui::Ui) {
        let vram_mb = self.card.as_ref().map(|c| c.vram_mb);
        if let Some((cap, before)) = &self.askfirst.cap_made {
            let body =
                format!("The frame-rate cap is {cap} now. Graphics > Frame-rate cap changes it.");
            let title = "Frame-rate cap raised";
            match widgets::notice(
                ui,
                "asks-first-cap",
                NoticeTone::Ok,
                title,
                &body,
                &["OK", "Undo"],
            ) {
                Some(0) => self.askfirst.cap_made = None,
                Some(_) => {
                    undo_cap(&mut self.settings, before);
                    self.askfirst.cap_made = None;
                }
                None => {}
            }
            return;
        }
        let Some(cap) = &self.askfirst.cap else {
            return;
        };
        let body = cap_words(self.refresh_hz, cap);
        let buttons = ["Apply", "Not now", "Never"];
        let title = "Raise the frame-rate cap?";
        match widgets::notice(
            ui,
            "asks-first-cap",
            NoticeTone::Neutral,
            title,
            &body,
            &buttons,
        ) {
            Some(0) => {
                self.askfirst.cap = None;
                let before = self.settings.frame_rate.clone();
                let files = super::screen_files(&self.settings, &self.paths);
                if files
                    .cap(&mut self.settings, self.refresh_hz, vram_mb)
                    .is_some()
                {
                    self.askfirst.cap_made = Some((self.settings.frame_rate.clone(), before));
                } else {
                    let ctx = ui.ctx().clone();
                    self.toast(
                        &ctx,
                        Icon::Info,
                        WEAK,
                        "Nothing to change: a cap is set now.",
                    );
                }
            }
            Some(1) => self.askfirst.cap = None,
            Some(_) => {
                self.askfirst.cap = None;
                never_cap(&mut self.settings);
            }
            None => {}
        }
    }

    /// Once after an older file: what is off now, each with a way back.
    pub(super) fn askfirst_said(&mut self, ui: &mut egui::Ui) {
        if self.askfirst.said.is_empty() {
            return;
        }
        let mut flip = None;
        let mut done = false;
        let rows = self.askfirst.said.clone();
        let settings = &self.settings;
        notice_with(
            ui,
            "asks-first",
            NoticeTone::Neutral,
            "",
            "ViceLarp now asks first",
            |ui| {
                ui.add(
                    egui::Label::new(
                        RichText::new(
                            "These worked without a click before and are off now. Turn one back \
                             on if you want it.",
                        )
                        .size(13.0)
                        .color(SOFT),
                    )
                    .wrap(),
                );
                ui.add_space(4.0);
                for row in &rows {
                    let on = row.is_on(settings);
                    ui.horizontal(|ui| {
                        let room = (ui.available_width() - 130.0).max(180.0);
                        ui.vertical(|ui| {
                            ui.set_width(room);
                            ui.spacing_mut().item_spacing.y = 1.0;
                            ui.label(RichText::new(row.title()).size(13.0).color(TEXT).strong());
                            ui.add(
                                egui::Label::new(RichText::new(row.about()).size(12.0).color(WEAK))
                                    .wrap(),
                            );
                        });
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            let words = if on { "Turn off" } else { "Turn back on" };
                            if button(ui, None, words, false, true).clicked() {
                                flip = Some((*row, !on));
                            }
                        });
                    });
                }
                ui.add_space(6.0);
                if button(ui, Some(Icon::Check), "OK", true, true).clicked() {
                    done = true;
                }
            },
        );
        if let Some((row, on)) = flip {
            if on {
                row.turn_back_on(&mut self.settings);
            } else {
                row.turn_off(&mut self.settings);
            }
        }
        if done {
            self.askfirst.said.clear();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_notice_lists_what_was_turned_off_but_not_an_unused_discord_status() {
        use SwitchedOff::*;
        assert_eq!(rows(&[PrepWhenAway, DiscordStatus, Autopilot]), [PrepWhenAway, Autopilot]);
        // Autopilot alone stopping is said; a Discord status that never
        // showed is not.
        assert_eq!(rows(&[Autopilot]), [Autopilot]);
        assert!(rows(&[DiscordStatus]).is_empty() && rows(&[]).is_empty());
    }

    #[test]
    fn each_row_turns_back_on_and_off_again() {
        let mut s = Settings::parse(
            "[launcher]\nprep_when_away=1\ndiscord_status=1\n[stats]\nsessions=2\n",
        );
        let listed = rows(&s.migrated);
        assert_eq!(listed.len(), 2);
        for row in &listed {
            assert!(!row.is_on(&s), "{row:?}");
            assert!(
                row.title().len() <= 60 && row.about().len() <= 60,
                "{row:?}"
            );
            row.turn_back_on(&mut s);
            assert!(row.is_on(&s), "{row:?}");
        }
        assert!(s.prep_when_away && s.autopilot);
        for row in &listed {
            row.turn_off(&mut s);
            assert!(!row.is_on(&s), "{row:?}");
        }
        // Autopilot off takes its "without asking" with it.
        s.autopilot = true;
        s.autopilot_apply = true;
        SwitchedOff::Autopilot.turn_off(&mut s);
        assert!(!s.autopilot_apply);
    }

    #[test]
    fn a_start_after_a_run_that_did_not_close_asks_once_for_that_run() {
        // Nothing stands: the start goes as saferun decides.
        assert_eq!(safe_start(None, None), SafeStart::Go { refuse: false });
        assert_eq!(safe_start(None, Some((5, true))), SafeStart::Go { refuse: false });
        // A marker stands: asked, then the answer holds for that marker.
        assert_eq!(safe_start(Some(5), None), SafeStart::Ask(5));
        assert_eq!(safe_start(Some(5), Some((5, true))), SafeStart::Go { refuse: true });
        assert_eq!(safe_start(Some(5), Some((5, false))), SafeStart::Go { refuse: false });
        // Another run that did not close: asked again.
        assert_eq!(safe_start(Some(6), Some((5, true))), SafeStart::Ask(6));
        assert!(SAFE_WORDS.len() <= 120, "{}", SAFE_WORDS.len());
        assert!(SAFE_WORDS.contains("mods off, frame generation off, windowed"));
    }

    /// Play asks before it reads or writes anything, and the answer goes
    /// with that start only.
    #[test]
    fn the_safe_mode_question_comes_before_play_changes_anything() {
        let ui = include_str!("../ui.rs");
        let launch = ui.split("fn launch_game_as(").nth(1).expect("launch_game_as");
        let launch = launch.split("\n    fn ").next().unwrap_or(launch);
        let asked = launch.find("self.safe_start_answer(ctx, mode)").expect("asked");
        let first = launch.find("crate::f10rows::take_changes(").expect("F10's changes taken");
        assert!(asked < first, "asked first");
        assert!(launch.contains("settings.safe_mode_refused = refuse_safe;"));
        assert!(!launch.contains("self.settings.safe_mode_refused"));
    }

    const QHD: Option<(u32, u32)> = Some((2560, 1440));

    fn big() -> crate::fitscreen::Around<'static> {
        crate::fitscreen::Around {
            vram_mb: Some(16_304),
            ..Default::default()
        }
    }

    #[test]
    fn the_screen_fit_is_offered_not_made_and_each_answer_has_a_way_back() {
        let mine = Settings {
            upscaler: "fsr".into(),
            upscaler_scale: "balanced".into(),
            ..Settings::default()
        };
        // Worked out on a copy: nothing changes until Apply.
        let mut s = mine.clone();
        let offer = fit_offer(&mut s, |s| crate::fitscreen::fit(s, QHD, big())).expect("offered");
        assert_eq!(offer.resolution, "2560x1440");
        assert_eq!(s, mine, "nothing changed");
        assert!(fit_words(&offer).len() <= 120, "{}", fit_words(&offer));
        // Apply makes it; Undo puts back what was there, and it is not offered again.
        let before = FitBefore::of(&s);
        assert!(crate::fitscreen::fit(&mut s, QHD, big()).is_some());
        assert_eq!(s.resolution, "2560x1440");
        before.undo(&mut s, QHD);
        assert_eq!(
            (s.resolution.as_str(), s.upscaler_scale.as_str()),
            ("", "balanced")
        );
        assert_eq!(
            fit_offer(&mut s.clone(), |s| crate::fitscreen::fit(s, QHD, big())),
            None
        );
        // Never: decided, never offered again, nothing else changed.
        let mut s = mine.clone();
        never_fit(&mut s, QHD);
        assert_eq!(s.screen_fit, "2560x1440");
        assert_eq!(
            fit_offer(&mut s, |s| crate::fitscreen::fit(s, QHD, big())),
            None
        );
        assert_eq!(
            (s.resolution.as_str(), s.upscaler_scale.as_str()),
            ("", "balanced")
        );
        // A screen with nothing to fit: the record is kept at once, nothing said.
        let mut s = mine.clone();
        let uhd = Some((3840, 2160));
        assert_eq!(
            fit_offer(&mut s, |s| crate::fitscreen::fit(s, uhd, big())),
            None
        );
        assert_eq!(s.screen_fit, "3840x2160");
        assert_eq!(s.resolution, "");
    }

    #[test]
    fn the_frame_rate_cap_is_offered_not_filled_and_never_stops_it() {
        let mine = Settings::default();
        let cap = |s: &mut Settings| {
            crate::perfprofile::fill_unset_cap(s, None, &[], Some(165), Some(16_304))
        };
        let mut s = mine.clone();
        let offer = cap_offer(&s, cap).expect("offered");
        assert_eq!(offer, "120");
        assert_eq!(s, mine, "nothing changed");
        assert_eq!(
            cap_words(Some(165), &offer),
            "Your screen runs at 165 Hz. Raise the frame-rate cap to 120?"
        );
        // Apply fills it; Undo puts the cap back and it is not offered again.
        let before = s.frame_rate.clone();
        assert!(cap(&mut s).is_some());
        assert_eq!(s.frame_rate, "120");
        undo_cap(&mut s, &before);
        assert_eq!(s.frame_rate, "");
        assert_eq!(cap_offer(&s, cap), None);
        // Never: not offered again, the cap untouched.
        let mut s = mine.clone();
        never_cap(&mut s);
        assert_eq!(cap_offer(&s, cap), None);
        assert_eq!(s.frame_rate, "");
    }

    #[test]
    fn a_switch_that_asks_turns_on_only_after_its_warning() {
        let (mut on, mut confirm) = (false, Confirm::default());
        ask_click(&mut on, &mut confirm);
        assert!(!on && confirm.asked(), "the first click only asks");
        assert!(shown_on(on, confirm), "shown on while it asks");
        ask_click(&mut on, &mut confirm);
        assert!(!on && !confirm.asked(), "a second click takes it back");
        ask_click(&mut on, &mut confirm);
        // The warning's yes turns it on.
        on = confirm.confirm();
        assert!(on && !confirm.asked());
        // On: one click turns it off, with no question.
        ask_click(&mut on, &mut confirm);
        assert!(!on && !confirm.asked());
        assert!(!shown_on(on, confirm));
    }
}
