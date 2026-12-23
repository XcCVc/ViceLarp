//! The launcher's small conveniences, kept in one place on [`super::App`]:
//! the command palette and shortcut sheet (`cmdpal`), Glass's search on
//! the Graphics page, the window's maximized state and the start page.

use super::cmdpal;

#[derive(Default)]
pub struct Qol {
    /// The command palette and the shortcut sheet.
    pub pal: cmdpal::Palette,
    /// What is typed in Glass's search box on the Graphics page.
    pub graphics_query: String,
    /// The box stands over the page's sections, not at its top (Glass, a
    /// window wide enough for them); set as each frame starts.
    pub search_aside: bool,
    /// Whether the window is maximized, as last seen (None: not told yet).
    pub maximized: Option<bool>,
    /// The preview's one drop (`LARPCITY_PREVIEW_DROP`), or its one close
    /// (`LARPCITY_PREVIEW_CLOSEASK`), is made.
    #[cfg(feature = "preview")]
    pub preview_dropped: bool,
    /// The settings backups as last read (None: read at the next look).
    pub backups: Option<Vec<crate::setbackup::Kept>>,
    /// The settings of the last good run and when it ended, as last read
    /// (None: read at the next look).
    pub last_good: Option<Option<(crate::setbackup::Kept, String)>>,
    /// What differs from the last good run's settings, and when it was
    /// read (`ctx` time): read again a moment later, or with `last_good`.
    pub since_good: Option<(f64, crate::setbackup::SinceGood)>,
    /// The text size last handed to egui as its zoom (0: none yet).
    pub zoom: f32,
    /// How much of it is the window's own size ([`own_zoom`]).
    pub own_zoom: f32,
    /// The window was asked to close while this job ran: the question is up.
    pub close_ask: Option<String>,
    /// "Quit anyway" was picked: the next close goes through.
    pub quit_anyway: bool,
    /// The last Graphics change, to undo while its note shows (`undo`).
    pub undo: Option<super::undo::Last>,
    /// The window's title as last set.
    pub title: String,
}

use eframe::egui::{self, vec2};

use super::widgets::Icon;
use super::{App, Page, glass};

impl App {
    /// Glass's search box on the Graphics page, over its sections when they
    /// show (`graphics_search_aside`), else at the page's top: the rows
    /// narrow to the ones whose name, line or section holds every word
    /// typed, and "No setting matches" stands in for none. True when
    /// nothing matches (the page has nothing more to draw). Classic has no
    /// box.
    pub(super) fn graphics_search(&mut self, ui: &mut egui::Ui) -> bool {
        if !glass::on() {
            return false;
        }
        use glass::tokens::*;
        if !self.qol.search_aside {
            ui.add_space(4.0);
            let w = (ui.available_width() * 0.5).clamp(240.0, 420.0);
            search_field(ui, &mut self.qol.graphics_query, w);
            ui.add_space(RHYTHM - 8.0);
        }
        let query = self.qol.graphics_query.clone();
        super::cmdpal::set_filter(ui.ctx(), Page::Graphics, &query);
        if query.trim().is_empty() || !super::cmdpal::matching_rows(super::cmdpal::rows(), Page::Graphics, &query).is_empty() {
            return false;
        }
        let mut clear = false;
        super::widgets::card(ui, Icon::Info, "Search", |ui| {
            clear = glass::rows::empty_state(
                ui,
                Icon::Info,
                "No setting matches",
                &format!("Nothing on this page is called \"{}\". Try another word, such as \"frame\" or \"FSR\".", query.trim()),
                Some(("Clear search", false, true)),
            );
        });
        if clear {
            self.qol.graphics_query.clear();
        }
        super::cmdpal::clear_filter(ui.ctx());
        true
    }
}

impl App {
    /// The search box at the top of the sections' column, in `rect`; gives
    /// where the sections start under it.
    pub(super) fn graphics_search_aside(&mut self, ui: &mut egui::Ui, rect: egui::Rect) -> f32 {
        let r = egui::Rect::from_min_size(rect.min, vec2(rect.width(), 36.0));
        let mut child = ui.new_child(egui::UiBuilder::new().id_salt("g-search-aside").max_rect(r));
        search_field(&mut child, &mut self.qol.graphics_query, r.width());
        r.bottom() + 14.0
    }
}

/// The search box, `w` wide with its Clear: Escape clears it too.
fn search_field(ui: &mut egui::Ui, query: &mut String, w: f32) {
    use glass::tokens::*;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        let clear_w = if query.is_empty() { 0.0 } else { 64.0 };
        let field = ui.add(
            egui::TextEdit::singleline(query)
                .hint_text("Search settings")
                .font(body(BODY))
                .desired_width(w - clear_w)
                .margin(vec2(10.0, 7.0)),
        );
        let field = field.on_hover_text("Type part of a setting's name, such as \"tearing\" or \"FSR\"");
        if field.has_focus() && ui.input(|i| i.key_pressed(egui::Key::Escape)) {
            query.clear();
        }
        if !query.is_empty() && super::widgets::button(ui, None, "Clear", false, true).clicked() {
            query.clear();
        }
    });
}

/// A page's key in `launcher.ini` (`crate::prefs::PAGES`, in the order of
/// the pages).
pub fn page_key(page: Page) -> &'static str {
    let i = super::PAGES.iter().position(|p| p.0 == page).unwrap_or(0);
    crate::prefs::PAGES[i]
}

/// The page of a key; Play for anything else.
pub fn page_of_key(key: &str) -> Page {
    crate::prefs::PAGES.iter().position(|k| *k == key).map_or(Page::Play, |i| super::PAGES[i].0)
}

impl App {
    /// At start: the page the last start ended on, unless "Open on Play"
    /// is on (the preview's page, when it is asked for one, wins).
    pub(super) fn qol_at_start(&mut self) {
        #[cfg(feature = "preview")]
        if std::env::var_os("LARPCITY_PREVIEW_PAGE").is_some() {
            return;
        }
        self.page = page_of_key(self.settings.prefs.start_page());
    }

    /// Every frame: whether the window is maximized (not while minimized,
    /// so a window minimized from maximized comes back maximized).
    pub(super) fn qol_track(&mut self, ctx: &egui::Context) {
        let (minimized, maximized) = ctx.input(|i| (i.viewport().minimized.unwrap_or(false), i.viewport().maximized));
        if !minimized && let Some(m) = maximized {
            self.qol.maximized = Some(m);
        }
        // The game's lines wake the window only while it is in front.
        let focused = ctx.input(|i| i.focused);
        self.game.set_watching(in_front(minimized, focused));
        // The window's title: the page, or that the game runs.
        let page = super::PAGES.iter().find(|p| p.0 == self.page).map_or("", |p| p.2);
        let phase = self.game.phase();
        let title = window_title(page, &phase, self.run_kind == super::RunKind::Safe || self.game.recovering());
        if title != self.qol.title {
            ctx.send_viewport_cmd(egui::ViewportCommand::Title(title.clone()));
            self.qol.title = title;
        }
        // Glass's accent, as picked (read by its widgets as they paint).
        glass::tokens::set_accent(self.settings.prefs.accent_index());
        glass::follow_accent(ctx);
        glass::tokens::set_compact(self.settings.prefs.compact);
        // The text size, as egui's zoom, as far as the window has room:
        // handed over when it changes only, so Ctrl+Plus and Ctrl+Minus
        // (egui's own) still work until the window is resized.
        // In Glass 100% is the size that suits the window (`own_zoom`).
        let window = ctx.content_rect().size() * ctx.zoom_factor();
        let own = if glass::on() { own_zoom(window) } else { 1.0 };
        let zoom = fit_zoom(self.settings.prefs.zoom() * own, window);
        self.qol.own_zoom = own;
        if (zoom - self.qol.zoom).abs() > 1e-3 {
            ctx.set_zoom_factor(zoom);
            self.qol.zoom = zoom;
        }
    }

    /// As the window closes: the page and the maximized state, kept for the
    /// next start (only then, so a page change writes nothing).
    pub(super) fn qol_on_exit(&mut self) {
        if let Some(m) = self.qol.maximized {
            self.settings.prefs.maximized = m;
        }
        self.settings.prefs.last_page = page_key(self.page).to_owned();
    }

    /// Under the look's switch, in Glass only (Classic stays as it was):
    /// the accent, the text size and the density. (The start page's switch
    /// is on Tools, behind "Show advanced options".)
    pub(super) fn look_extras(&mut self, ui: &mut egui::Ui) {
        if !glass::on() {
            return;
        }
        super::widgets::divider(ui);
        super::widgets::setting(ui, "Accent", "The colour of Play and of each section's main button.", |ui| {
            const OPTIONS: [(&str, &str, Option<Icon>); 4] = [
                (crate::prefs::ACCENTS[0].0, crate::prefs::ACCENTS[0].1, None),
                (crate::prefs::ACCENTS[1].0, crate::prefs::ACCENTS[1].1, None),
                (crate::prefs::ACCENTS[2].0, crate::prefs::ACCENTS[2].1, None),
                (crate::prefs::ACCENTS[3].0, crate::prefs::ACCENTS[3].1, None),
            ];
            super::widgets::segmented(ui, "qol-accent", &mut self.settings.prefs.accent, &OPTIONS);
        });
        super::widgets::divider(ui);
        super::widgets::setting(ui, "Launcher text size", "The launcher's text only; the game's stays as it is.", |ui| {
            const OPTIONS: [(&str, &str, Option<Icon>); 4] = [("90", "90%", None), ("100", "100%", None), ("115", "115%", None), ("130", "130%", None)];
            let mut size = self.settings.prefs.text_size.to_string();
            let mut picked = super::widgets::segmented(ui, "qol-text-size", &mut size, &OPTIONS);
            let now = (self.qol.zoom / self.qol.own_zoom.max(0.1) * 100.0).round() as u32;
            if self.qol.zoom > 0.0 && now < self.settings.prefs.text_size {
                picked = picked.on_hover_text(format!(
                    "This window has room for {now}%: a larger or maximized window shows {}%.",
                    self.settings.prefs.text_size
                ));
            }
            if picked.changed()
                && let Ok(v) = size.parse::<u32>()
                && crate::prefs::TEXT_SIZES.contains(&v)
            {
                self.settings.prefs.text_size = v;
            }
        });
        super::widgets::divider(ui);
        super::widgets::setting(ui, "Density", "Compact draws the rows of every list closer together.", |ui| {
            const OPTIONS: [(&str, &str, Option<Icon>); 2] = [("comfortable", "Comfortable", None), ("compact", "Compact", None)];
            let mut density = if self.settings.prefs.compact { "compact" } else { "comfortable" }.to_owned();
            if super::widgets::segmented(ui, "qol-density", &mut density, &OPTIONS).changed() {
                self.settings.prefs.compact = density == "compact";
            }
        });
    }
}

/// The window's title (the taskbar's and Alt+Tab's): the page, or that
/// the game starts or runs.
pub fn window_title(page: &str, phase: &crate::run::Phase, safe: bool) -> String {
    use crate::run::Phase;
    let what = match phase {
        Phase::Preparing => "Starting the game",
        Phase::Running { .. } if safe => "Playing in safe mode",
        Phase::Running { .. } => "Playing",
        _ if page.is_empty() => return "ViceLarp".to_owned(),
        _ => page,
    };
    format!("{what} - ViceLarp")
}

/// Whether the window is in front to be looked at: not minimized, and
/// focused (behind the game while it runs, it is not).
pub fn in_front(minimized: bool, focused: bool) -> bool {
    !minimized && focused
}

/// The wait to the next tick of the play time while the game runs: a
/// second while the window is in front; none at all otherwise, so the
/// launcher sleeps behind the game (minimized, or on another screen) and
/// the next look at it catches the time up.
pub fn clock_tick(minimized: bool, focused: bool) -> Option<std::time::Duration> {
    in_front(minimized, focused).then_some(std::time::Duration::from_secs(1))
}

/// [`clock_tick`] for this window, asked for.
pub fn play_clock(ctx: &egui::Context) {
    let (minimized, focused) = ctx.input(|i| (i.viewport().minimized.unwrap_or(false), i.focused));
    if let Some(after) = clock_tick(minimized, focused) {
        ctx.request_repaint_after(after);
    }
}

/// The smallest window every page is laid out for, in the screen's points
/// (the window's own minimum, `main.rs`).
const ROOM: egui::Vec2 = egui::vec2(960.0, 640.0);

/// The window from which the launcher is drawn larger, in the screen's
/// points: up to it the pages fill the window at their own size.
const GROWS_FROM: egui::Vec2 = egui::vec2(1920.0, 1080.0);
/// The most it is drawn larger by itself (a 4K screen at Windows' 100%).
const GROWS_TO: f32 = 1.75;

/// How much larger than its own size the launcher is drawn in a window of
/// `window` screen points, in steps of 5%: 1.0 up to 1920x1080, 1.25 at
/// 2560x1440, 1.75 at 3840x2160. Three quarters of the window's own growth,
/// so a larger window still shows more as well. (Points are after Windows'
/// display scaling, so a screen already scaled there is not grown twice.)
pub fn own_zoom(window: egui::Vec2) -> f32 {
    if window.x <= 0.0 || window.y <= 0.0 {
        return 1.0;
    }
    let grown = (window.x / GROWS_FROM.x).min(window.y / GROWS_FROM.y) - 1.0;
    let zoom = 1.0 + 0.75 * grown.max(0.0);
    ((zoom * 20.0 + 0.05).floor() / 20.0).clamp(1.0, GROWS_TO)
}

/// The zoom for a text size of `want` (1.0 = 100%) in a window of `window`
/// screen points: a larger size only as far as the window still holds the
/// pages' smallest layout, in steps of 5%, never under 100%.
pub fn fit_zoom(want: f32, window: egui::Vec2) -> f32 {
    if want <= 1.0 || window.x <= 0.0 || window.y <= 0.0 {
        return want;
    }
    let room = (window.x / ROOM.x).min(window.y / ROOM.y);
    want.min(((room * 20.0 + 1e-3).floor() / 20.0).max(1.0))
}

/// A window's `[x, y, w, h]` as egui gives it (in its points, which the
/// text size scales) in the screen's points, as launcher.ini keeps it and
/// the next start opens it: else a larger text size would shrink the
/// window at every start.
pub fn screen_points(r: [f32; 4], zoom: f32) -> [f32; 4] {
    r.map(|v| v * zoom)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_larger_window_is_drawn_larger_and_a_small_one_as_it_was() {
        use egui::vec2;
        for (w, h, want) in [
            (960.0, 640.0, 1.0),
            (1180.0, 760.0, 1.0),
            (1920.0, 1080.0, 1.0),
            // 2560x1440 at Windows' 125%, and at 100%.
            (2048.0, 1152.0, 1.05),
            (2560.0, 1440.0, 1.25),
            // Its height with a title bar and the taskbar off.
            (2560.0, 1369.0, 1.2),
            (3840.0, 2160.0, 1.75),
            (7680.0, 4320.0, GROWS_TO),
            // Wide and low: no taller than it has room for.
            (3440.0, 1080.0, 1.0),
            (0.0, 0.0, 1.0),
        ] {
            assert!((own_zoom(vec2(w, h)) - want).abs() < 1e-4, "{w}x{h}: {}", own_zoom(vec2(w, h)));
        }
        // Never so large that a page loses parts a smaller window shows: what
        // is left at that size is at least a 1920x1080 window's room.
        for (w, h) in [(2560.0, 1440.0), (3440.0, 1440.0), (3840.0, 2160.0), (2200.0, 1240.0)] {
            let z = own_zoom(vec2(w, h));
            assert!(w / z >= 1919.0 && h / z >= 1079.0, "{w}x{h} at {z}");
        }
    }

    #[test]
    fn the_title_names_the_page_or_the_game_running() {
        use crate::run::Phase;
        assert_eq!(window_title("Graphics", &Phase::Idle, false), "Graphics - ViceLarp");
        let running = Phase::Running { pid: 1, since: std::time::Instant::now() };
        assert_eq!(window_title("Graphics", &running, false), "Playing - ViceLarp");
        assert_eq!(window_title("Play", &running, true), "Playing in safe mode - ViceLarp");
        assert_eq!(window_title("Play", &Phase::Preparing, false), "Starting the game - ViceLarp");
        assert_eq!(window_title("", &Phase::Idle, false), "ViceLarp");
        // Every title still holds the name the window is found by.
        for (_, _, name, _) in super::super::PAGES {
            assert!(window_title(name, &Phase::Idle, false).contains("ViceLarp"));
        }
    }

    #[test]
    fn while_the_game_runs_the_launcher_ticks_only_in_front() {
        use std::time::Duration;
        // (minimized, focused): in front, a tick a second for the clock.
        assert_eq!(clock_tick(false, true), Some(Duration::from_secs(1)));
        // Minimized ("Minimize while playing"), or behind the game: no
        // timer at all.
        assert_eq!(clock_tick(true, false), None);
        assert_eq!(clock_tick(true, true), None);
        assert_eq!(clock_tick(false, false), None);
        assert!(in_front(false, true) && !in_front(true, true) && !in_front(false, false));
    }

    #[test]
    fn a_larger_text_size_stops_where_the_window_has_no_more_room() {
        let near = |a: f32, b: f32| (a - b).abs() < 1e-4;
        // 1280x720: room for 112.5%, so 110%.
        assert!(near(fit_zoom(1.3, egui::vec2(1280.0, 720.0)), 1.10));
        assert!(near(fit_zoom(1.15, egui::vec2(1280.0, 720.0)), 1.10));
        // 1920x1080 and larger: all of it.
        assert!(near(fit_zoom(1.3, egui::vec2(1920.0, 1009.0)), 1.3));
        assert!(near(fit_zoom(1.15, egui::vec2(2560.0, 1400.0)), 1.15));
        // Smaller sizes always fit; the smallest window gets 100%.
        assert!(near(fit_zoom(0.9, egui::vec2(960.0, 640.0)), 0.9));
        assert!(near(fit_zoom(1.3, egui::vec2(960.0, 640.0)), 1.0));
        assert!(near(fit_zoom(1.0, egui::vec2(0.0, 0.0)), 1.0));
        assert!(near(fit_zoom(1.3, egui::vec2(800.0, 500.0)), 1.0));
    }

    #[test]
    fn the_window_is_kept_in_screen_points_whatever_the_text_size() {
        // 1280x720 on screen at 130%: egui reports it as 985x554.
        let seen = [100.0 / 1.3, 50.0 / 1.3, 1280.0 / 1.3, 720.0 / 1.3];
        let kept = screen_points(seen, 1.3);
        for (a, b) in kept.iter().zip([100.0, 50.0, 1280.0, 720.0]) {
            assert!((a - b).abs() < 0.01, "{kept:?}");
        }
        assert_eq!(screen_points([1.0, 2.0, 3.0, 4.0], 1.0), [1.0, 2.0, 3.0, 4.0]);
    }

    #[test]
    fn every_page_has_a_key_and_back() {
        for (page, ..) in super::super::PAGES {
            assert_eq!(page_of_key(page_key(page)), page);
        }
        assert_eq!(page_key(Page::Graphics), "graphics");
        assert_eq!(page_of_key("nonsense"), Page::Play);
    }

    #[test]
    fn the_text_size_row_offers_every_size() {
        let src = include_str!("qol.rs");
        for size in crate::prefs::TEXT_SIZES {
            assert!(src.contains(&format!("(\"{size}\", \"{size}%\", None)")), "{size}");
        }
    }
}

/// Where screenshots of the game land: Windows' own captures (Win+Alt+
/// PrtScn, the Game Bar) under the user's Videos, else Win+PrtScn's under
/// Pictures; the captures folder when neither is there yet.
pub fn screenshot_dir(profile: &std::path::Path, is_dir: impl Fn(&std::path::Path) -> bool) -> std::path::PathBuf {
    let captures = profile.join("Videos").join("Captures");
    let shots = profile.join("Pictures").join("Screenshots");
    if is_dir(&captures) || !is_dir(&shots) { captures } else { shots }
}

impl App {
    /// Glass's "Folders and cache" row on the Tools page: the game's folder
    /// and where screenshots land, after the launcher's own folders.
    pub(super) fn more_folder_buttons(&mut self, ui: &mut egui::Ui) {
        if !glass::on() {
            return;
        }
        let game = crate::config::clean_path(&self.settings.game_dir).map(std::path::PathBuf::from);
        let shots = std::env::var_os("USERPROFILE").map(|p| screenshot_dir(std::path::Path::new(&p), std::path::Path::is_dir));
        for (name, dir, create) in [("Game", game, false), ("Screenshots", shots, true)] {
            let hover = dir.as_ref().map_or_else(|| "Not known on this PC yet".to_owned(), |d| d.display().to_string());
            if super::widgets::button(ui, Some(Icon::Folder), name, false, dir.is_some()).on_hover_text(hover).clicked()
                && let Some(dir) = dir
            {
                // Windows makes the captures folder at the first capture.
                if create {
                    let _ = std::fs::create_dir_all(&dir);
                }
                crate::run::open(&dir);
            }
        }
    }
}

#[cfg(test)]
mod folder_tests {
    use std::path::{Path, PathBuf};

    #[test]
    fn screenshots_open_where_windows_keeps_them() {
        let p = Path::new("/profile");
        let captures = PathBuf::from("/profile/Videos/Captures");
        let shots = PathBuf::from("/profile/Pictures/Screenshots");
        assert_eq!(super::screenshot_dir(p, |d| d == captures), captures);
        assert_eq!(super::screenshot_dir(p, |d| d == shots), shots);
        assert_eq!(super::screenshot_dir(p, |_| true), captures);
        assert_eq!(super::screenshot_dir(p, |_| false), captures);
    }
}

/// The file to take from a drop: the first one with a path (a drop of
/// several takes the first).
pub fn dropped_path(paths: &[Option<std::path::PathBuf>]) -> Option<std::path::PathBuf> {
    paths.iter().flatten().next().cloned()
}

impl App {
    /// Files dragged over the window: a note over everything saying what a
    /// drop does; a file dropped: read as the Tools page's "Choose a zip…"
    /// reads one, and the Tools page opened on its answer.
    pub(super) fn drop_frame(&mut self, ctx: &egui::Context) {
        #[allow(unused_mut)]
        let (mut hovering, mut dropped) = ctx.input(|i| {
            (!i.raw.hovered_files.is_empty(), dropped_path(&i.raw.dropped_files.iter().map(|f| Some(f.path()).filter(|p| !p.as_os_str().is_empty()).map(std::path::Path::to_path_buf)).collect::<Vec<_>>()))
        });
        // The preview, for screenshots: `LARPCITY_PREVIEW_DROP=hover` shows
        // the note, a path drops that file once, a few seconds in.
        #[cfg(feature = "preview")]
        match std::env::var("LARPCITY_PREVIEW_DROP").ok() {
            Some(v) if v == "hover" => hovering = true,
            Some(v) if !self.qol.preview_dropped && ctx.input(|i| i.time) > 3.0 => {
                self.qol.preview_dropped = true;
                dropped = Some(std::path::PathBuf::from(v));
            }
            Some(_) if !self.qol.preview_dropped => ctx.request_repaint_after(std::time::Duration::from_millis(500)),
            _ => {}
        }
        if let Some(path) = dropped {
            if self.drop_zip(path) {
                self.go(Page::Tools, ctx);
                self.toast(ctx, Icon::Disk, super::theme::GOOD, "Reading the zip: its install offer is on the Tools page");
            } else {
                self.toast(ctx, Icon::Info, super::theme::WEAK, "One moment: the updater is busy (Tools page)");
            }
            return;
        }
        if !hovering {
            return;
        }
        let g = glass::on();
        let screen = ctx.content_rect();
        let p = ctx.layer_painter(egui::LayerId::new(egui::Order::Foreground, egui::Id::unique("qol-drop")));
        let (dim, edge, ink, sub, radius) = if g {
            (glass::tokens::DIM, glass::tokens::TIDE, glass::tokens::TEXT, glass::tokens::TEXT_2, glass::tokens::R_SHEET)
        } else {
            (egui::Color32::from_black_alpha(170), super::theme::ACCENT, super::theme::TEXT, super::theme::SOFT, 4.0)
        };
        p.rect_filled(screen, 0.0, dim);
        let card = egui::Rect::from_center_size(screen.center(), vec2(460.0_f32.min(screen.width() - 48.0), 150.0));
        p.rect(card, radius, if g { egui::Color32::from_rgb(0x1A, 0x16, 0x2C) } else { super::theme::PANEL }, egui::Stroke::new(2.0, edge), egui::StrokeKind::Inside);
        super::widgets::paint_icon(&p, Icon::Disk, card.center() - vec2(0.0, 36.0), 26.0, edge);
        let font = |size: f32, strong: bool| match (g, strong) {
            (true, true) => glass::tokens::strong(size),
            (true, false) => glass::tokens::body(size),
            (false, true) => super::theme::semibold(size),
            (false, false) => super::theme::regular(size),
        };
        p.text(card.center() + vec2(0.0, 6.0), egui::Align2::CENTER_CENTER, "Drop a ViceLarp zip to install it", font(17.0, true), ink);
        p.text(
            card.center() + vec2(0.0, 32.0),
            egui::Align2::CENTER_CENTER,
            "It is checked first; the install offer opens on the Tools page.",
            font(13.0, false),
            sub,
        );
    }
}

#[cfg(test)]
mod drop_tests {
    use std::path::PathBuf;

    #[test]
    fn a_drop_takes_its_first_file_with_a_path() {
        assert_eq!(super::dropped_path(&[]), None);
        assert_eq!(super::dropped_path(&[None]), None);
        let a = PathBuf::from("ViceLarp-1a2b3c4d.zip");
        assert_eq!(super::dropped_path(&[None, Some(a.clone()), Some(PathBuf::from("b.zip"))]), Some(a));
    }

    #[test]
    fn a_file_that_is_not_a_package_gets_the_updaters_own_answer() {
        let dir = std::env::temp_dir().join(format!("qol-drop-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let text = dir.join("notes.txt");
        std::fs::write(&text, b"not a zip").unwrap();
        let why = crate::update::candidate(&text).map(|_| ()).unwrap_err().to_string();
        assert!(why.contains("Nothing was changed"), "{why}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}

impl App {
    /// "Back up my settings": launcher.ini written first, so the copy is
    /// what the window shows.
    pub(super) fn back_up_settings(&mut self, ctx: &egui::Context) {
        self.save_now();
        self.qol.backups = None;
        match crate::setbackup::back_up(&self.paths.root, &crate::run::now_stamp()) {
            Ok(k) => self.toast(
                ctx,
                Icon::Disk,
                super::theme::GOOD,
                format!("Settings backed up: {} files in {}\\{}", k.files, crate::setbackup::DIR, k.name),
            ),
            Err(e) => self.toast(ctx, Icon::Warn, super::theme::WARN, format!("The settings could not be backed up: {e}")),
        }
    }

    /// Puts a settings backup back (the settings now are backed up first),
    /// and reads launcher.ini again; the play time and the runs stay as
    /// they are now.
    fn restore_settings(&mut self, ctx: &egui::Context, kept: &crate::setbackup::Kept) {
        if self.game.phase().busy() {
            self.toast(ctx, Icon::Info, super::theme::WEAK, "Close the game first: it reads these files while it runs.");
            return;
        }
        self.save_now();
        self.qol.backups = None;
        self.qol.last_good = None;
        self.qol.since_good = None;
        match crate::setbackup::restore(&self.paths.root, &kept.name, &crate::run::now_stamp()) {
            Ok(done) => {
                if let crate::config::IniRead::Text(text) = crate::config::read_ini(&self.paths.settings_file()) {
                    let on_disk = crate::config::Settings::parse(&text);
                    let mut back = on_disk.clone();
                    back.keep_records_of(&self.settings);
                    self.settings = back;
                    // launcher.ini now holds the backup's older play time
                    // and runs: written again at once with today's, so a
                    // start right after (as the toast asks) reads them.
                    self.saved = on_disk;
                    self.save_now();
                }
                self.toast(
                    ctx,
                    Icon::Check,
                    super::theme::GOOD,
                    format!(
                        "{} put back from {}. The ones before are backed up as {}. Start ViceLarp again so every part reads them.",
                        if done.files == 1 { "1 settings file".to_owned() } else { format!("{} settings files", done.files) },
                        kept.when(),
                        done.before.name
                    ),
                );
            }
            Err(e) => self.toast(ctx, Icon::Warn, super::theme::WARN, format!("Nothing was put back: {e}")),
        }
    }

    /// A normal run ended: if it played a few minutes and did not crash,
    /// the settings it started with become the last good run's.
    pub(super) fn last_good_after_run(&mut self, phase: &crate::run::Phase, counted: bool, played: u64) {
        let crate::run::Phase::Ended { code, .. } = phase else { return };
        if !counted || played < crate::setbackup::GOOD_RUN_SECS {
            return;
        }
        let lines: Vec<String> = self.game.lines.lock().map(|l| l.iter().cloned().collect()).unwrap_or_default();
        if crate::hunt::outcome(*code, self.game.stopped(), &lines) != crate::hunt::Outcome::Clean {
            return;
        }
        match crate::setbackup::run_was_good(&self.paths.root, &crate::run::now_stamp()) {
            Ok(()) => (self.qol.last_good, self.qol.since_good) = (None, None),
            Err(why) => self.game.push(format!("[launcher] the settings of this good run were not kept: {why}")),
        }
        // The game file check's list: the game folder as it is after a
        // good run, listed on a thread of its own (no file is read).
        if let Some(folder) = self.settings.game_exe().and_then(|p| p.parent().map(std::path::Path::to_path_buf)) {
            let root = self.paths.root.clone();
            let _ = std::thread::Builder::new().name("game-files".into()).spawn(move || {
                let _ = crate::gamefiles::keep(&root, &folder);
            });
        }
    }

    /// Glass's Tools page: "Back up my settings" and the last backups, each
    /// with Restore. Saves have their own backups above.
    pub(super) fn settings_backups_card(&mut self, ui: &mut egui::Ui) {
        if !glass::on() {
            return;
        }
        let ctx = ui.ctx().clone();
        let kept = self.qol.backups.get_or_insert_with(|| crate::setbackup::list(&self.paths.root)).clone();
        let good = self.qol.last_good.get_or_insert_with(|| crate::setbackup::last_good(&self.paths.root)).clone();
        // What differs from that run's settings: read again every moment
        // or so (a few small files), so a change made on another page shows.
        let since = good.as_ref().map(|_| {
            let t = ctx.input(|i| i.time);
            match &self.qol.since_good {
                Some((at, since)) if t - at < SINCE_GOOD_EVERY && *at <= t => since.clone(),
                _ => {
                    let since = crate::setbackup::since_good(&self.paths.root, &self.settings);
                    self.qol.since_good = Some((t, since.clone()));
                    since
                }
            }
        });
        let mut back_up = false;
        let mut put_back = None;
        let busy = self.game.phase().busy();
        super::widgets::card(ui, Icon::Disk, "Settings backups", |ui| {
            let minutes = crate::setbackup::GOOD_RUN_SECS / 60;
            match &good {
                Some((k, when)) => {
                    let ended = if when.is_empty() { String::new() } else { format!(", ended {when}") };
                    super::widgets::setting(
                        ui,
                        "Your last good run",
                        &format!(
                            "The settings your last run of {minutes} minutes or more without a crash started with{ended}. \
                             If a change makes the game crash, put them back: the settings now are backed up first, \
                             and your play time and runs stay."
                        ),
                        |ui| {
                            if super::widgets::button(ui, None, "Put back", false, !busy)
                                .on_hover_text(format!("{}\\{}", crate::setbackup::DIR, crate::setbackup::LAST_GOOD))
                                .clicked()
                            {
                                put_back = Some(k.clone());
                            }
                        },
                    );
                    if let Some(since) = &since {
                        since_good_lines(ui, since);
                    }
                }
                None => super::widgets::setting(
                    ui,
                    "Your last good run",
                    &format!(
                        "Kept by itself after a run of {minutes} minutes or more that ends without a crash: \
                         the settings it started with, to put back after a change that makes the game crash."
                    ),
                    |_| {},
                ),
            }
            super::widgets::divider(ui);
            super::widgets::setting(
                ui,
                "Back up my settings",
                "Every .ini of ViceLarp and its mods. Saves are not in it.",
                |ui| {
                    back_up = super::widgets::button(ui, None, "Back up now", false, true)
                        .on_hover_text(
                            "The launcher's, larp's, F10's, the controls and each mod's own, into settings-backups\\",
                        )
                        .clicked();
                },
            );
            for k in kept.iter().take(crate::setbackup::LISTED) {
                super::widgets::divider(ui);
                let files = if k.files == 1 { "1 file".to_owned() } else { format!("{} files", k.files) };
                super::widgets::setting(ui, &k.when(), &format!("{files} · restoring backs up the settings now first"), |ui| {
                    if super::widgets::button(ui, None, "Restore", false, !busy)
                        .on_hover_text(format!("{}\\{}", crate::setbackup::DIR, k.name))
                        .clicked()
                    {
                        put_back = Some(k.clone());
                    }
                });
            }
            if kept.is_empty() {
                super::widgets::divider(ui);
                ui.label(
                    egui::RichText::new("No settings backup yet.")
                        .font(glass::tokens::body(glass::tokens::FOOTNOTE))
                        .color(glass::tokens::TEXT_2),
                );
            }
        });
        if back_up {
            self.back_up_settings(&ctx);
        }
        if let Some(k) = put_back {
            self.restore_settings(&ctx, &k);
        }
    }
}

/// How often, at most, the card reads the settings files again to say
/// what changed since the last good run (seconds).
const SINCE_GOOD_EVERY: f64 = 2.0;
/// How many changed settings the card names before "and N more".
const SINCE_GOOD_SHOWN: usize = 5;
/// How many other files it names.
const SINCE_GOOD_FILES: usize = 4;

/// "Changed since then" under "Your last good run": each setting that is
/// not what that run started with (was, struck through, then now), the
/// mods turned on or off since, then the other settings files that differ. After a crash, the cause is
/// most often in this list.
fn since_good_lines(ui: &mut egui::Ui, since: &crate::setbackup::SinceGood) {
    use egui::RichText;
    use glass::tokens::{FOOTNOTE, TEXT, TEXT_2, TEXT_3, TIDE, body, strong};
    let line = |ui: &mut egui::Ui, text: String, colour| {
        ui.add(egui::Label::new(RichText::new(text).font(body(FOOTNOTE)).color(colour)).wrap());
    };
    ui.horizontal_top(|ui| {
        ui.add_space(glass::rows::LEAD);
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 3.0;
            if since.is_empty() {
                line(ui, "Nothing has changed since then.".to_owned(), TEXT_3);
                return;
            }
            ui.add_space(4.0);
            ui.label(RichText::new("Changed since then").font(strong(FOOTNOTE)).color(TEXT));
            // One label a line (a row of labels would stand as tall as a
            // button each): the name, the value then struck through, now.
            for c in since.settings.iter().take(SINCE_GOOD_SHOWN) {
                let part = |colour, strong_font: bool, struck: bool| egui::TextFormat {
                    font_id: if strong_font { strong(FOOTNOTE) } else { body(FOOTNOTE) },
                    color: colour,
                    strikethrough: if struck { egui::Stroke::new(1.0, colour) } else { egui::Stroke::NONE },
                    ..Default::default()
                };
                let mut job = egui::text::LayoutJob::default();
                job.append(&c.what, 0.0, part(TEXT_2, false, false));
                job.append(&c.was, 8.0, part(TEXT_3, false, true));
                job.append("→", 6.0, part(TEXT_3, false, false));
                job.append(&c.now, 6.0, part(TIDE, true, false));
                ui.add(egui::Label::new(job).wrap());
            }
            let more = since.settings.len().saturating_sub(SINCE_GOOD_SHOWN);
            if more > 0 {
                line(ui, format!("and {more} more {}", if more == 1 { "setting" } else { "settings" }), TEXT_3);
            }
            if !since.mods_on.is_empty() {
                line(ui, names_words("Mods on since then", &since.mods_on), TEXT_2);
            }
            if !since.mods_off.is_empty() {
                line(ui, names_words("Mods off since then", &since.mods_off), TEXT_2);
            }
            if !since.files.is_empty() {
                line(ui, files_words(&since.files), TEXT_2);
            }
        });
    });
}

/// The other settings files that differ, named, the first few.
pub fn files_words(files: &[String]) -> String {
    names_words(if files.len() == 1 { "Also differs" } else { "Also differ" }, files)
}

/// `lead`, then the first few of `names` and how many more.
pub fn names_words(lead: &str, names: &[String]) -> String {
    let named = names.iter().take(SINCE_GOOD_FILES).cloned().collect::<Vec<_>>().join(", ");
    let more = names.len().saturating_sub(SINCE_GOOD_FILES);
    if more > 0 { format!("{lead}: {named} and {more} more") } else { format!("{lead}: {named}") }
}

/// The job a close would stop, named: the updater's first, then the
/// shader prep, then a task (by its title).
pub fn job_words(update: Option<&str>, prep: bool, tool: Option<&str>) -> Option<String> {
    if let Some(words) = update {
        return Some(words.to_owned());
    }
    if prep {
        return Some("The shader prep is running".to_owned());
    }
    let title = tool?.trim();
    Some(if title.is_empty() { "A task is running".to_owned() } else { format!("\"{title}\" is running") })
}

/// The question asked when the window is closed while a job runs, in
/// words: the job's name and what quitting does to it.
pub fn close_words(job: &str) -> (String, &'static str) {
    (
        format!("{job}. Quit anyway?"),
        "Quitting now stops it part way; it can be started again next time. Your saves and settings are not touched.",
    )
}

impl App {
    /// A job of the launcher's own going now, named for the close question:
    /// an update, a download, a check of the files, the shader prep or a
    /// task such as a save backup. The game itself, and files half swapped,
    /// already keep the window open by themselves (`ui.rs`).
    pub(super) fn running_job(&self) -> Option<String> {
        // The preview, for screenshots: `LARPCITY_PREVIEW_CLOSEASK` is a job
        // that runs, with the question up from the start.
        #[cfg(feature = "preview")]
        if let Ok(job) = std::env::var("LARPCITY_PREVIEW_CLOSEASK") {
            return Some(job);
        }
        let tool = self.tool.is_busy().then(|| self.tool.title());
        job_words(self.update_job_words(), self.prepcard.running(), tool.as_deref())
    }

    /// Closing the window: at once, unless a job runs; then a question
    /// naming it, "Keep ViceLarp open" or "Quit anyway". Asked once per
    /// close; it goes away by itself (and the window closes) if the job
    /// ends first.
    pub(super) fn close_frame(&mut self, ctx: &egui::Context) {
        #[allow(unused_mut)]
        let mut asked = ctx.input(|i| i.viewport().close_requested());
        #[cfg(feature = "preview")]
        if !self.qol.preview_dropped && std::env::var_os("LARPCITY_PREVIEW_CLOSEASK").is_some() {
            self.qol.preview_dropped = true;
            asked = true;
        }
        if asked && !self.qol.quit_anyway && !self.game.phase().busy() && !self.update_holds_close()
            && let Some(job) = self.running_job()
        {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
            ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
            self.qol.close_ask = Some(job);
        }
        if self.qol.close_ask.is_none() {
            return;
        }
        match self.running_job() {
            Some(job) => self.qol.close_ask = Some(job),
            None => {
                // What held the close is done: the close goes on.
                self.qol.close_ask = None;
                self.qol.quit_anyway = true;
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                return;
            }
        }
        let job = self.qol.close_ask.clone().unwrap_or_default();
        let (title, line) = close_words(&job);
        let g = glass::on();
        let w = 460.0f32.min(ctx.content_rect().width() - 64.0);
        let mut keep = false;
        let mut quit = false;
        let modal = egui::Modal::new(egui::Id::unique("qol-close-ask"))
            .frame(cmdpal::sheet_frame(g))
            .backdrop_color(cmdpal::backdrop(g))
            .show(ctx, |ui| {
                ui.set_width(w);
                ui.add(egui::Label::new(egui::RichText::new(&title).font(cmdpal::font_strong(g, 18.0)).color(cmdpal::ink(g, 1))).wrap());
                ui.add_space(6.0);
                ui.add(egui::Label::new(egui::RichText::new(line).font(cmdpal::font_body(g, 14.0)).color(cmdpal::ink(g, 2))).wrap());
                ui.add_space(14.0);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let k = super::widgets::button(ui, None, "Keep ViceLarp open", true, true);
                    if !k.has_focus() && ui.memory(|m| m.focused().is_none()) {
                        k.request_focus();
                    }
                    keep |= k.clicked();
                    quit |= super::widgets::button(ui, None, "Quit anyway", false, true).clicked();
                });
            });
        if modal.should_close() || keep {
            self.qol.close_ask = None;
        } else if quit {
            self.qol.close_ask = None;
            self.qol.quit_anyway = true;
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
    }
}

#[cfg(test)]
mod close_tests {
    use super::*;

    #[test]
    fn the_other_files_that_differ_are_named_the_first_few() {
        let names = |n: usize| (1..=n).map(|i| format!("f{i}.ini")).collect::<Vec<_>>();
        assert_eq!(files_words(&names(1)), "Also differs: f1.ini");
        assert_eq!(files_words(&names(2)), "Also differ: f1.ini, f2.ini");
        assert_eq!(files_words(&names(6)), "Also differ: f1.ini, f2.ini, f3.ini, f4.ini and 2 more");
        assert_eq!(names_words("Mods on since then", &names(1)), "Mods on since then: f1.ini");
    }

    #[test]
    fn the_close_question_names_the_job_and_what_quitting_does() {
        let (title, line) = close_words("An update is being installed");
        assert_eq!(title, "An update is being installed. Quit anyway?");
        assert!(line.contains("stops it") && line.contains("not touched"));
    }

    #[test]
    fn nothing_running_closes_at_once_and_a_job_is_named() {
        assert_eq!(job_words(None, false, None), None);
        assert_eq!(job_words(None, false, Some("Back up saves")).as_deref(), Some("\"Back up saves\" is running"));
        assert_eq!(job_words(None, false, Some(" ")).as_deref(), Some("A task is running"));
        assert_eq!(job_words(None, true, Some("Back up saves")).as_deref(), Some("The shader prep is running"));
        assert_eq!(
            job_words(Some("A new build is downloading"), true, None).as_deref(),
            Some("A new build is downloading")
        );
    }
}

/// The player's setup, as "Copy my setup" puts it in words: no folder, no
/// file path, no user name.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Setup {
    pub build: String,
    pub card: Option<String>,
    pub driver: Option<String>,
    pub display_hz: Option<u32>,
    pub profile: String,
    pub console: String,
    pub controls: String,
    pub upscaler: String,
    pub frame_gen: String,
    pub cap: String,
    pub mods_on: Vec<String>,
}

/// [`Setup`] as plain text, a line each, for a forum post or a report.
pub fn setup_text(s: &Setup) -> String {
    let mut out = vec!["ViceLarp setup".to_owned(), format!("Build: {}", s.build.replace("  ", " "))];
    out.push(format!("Card: {}", s.card.as_deref().unwrap_or("not found")));
    if let Some(d) = &s.driver {
        out.push(format!("Driver: {d}"));
    }
    if let Some(hz) = s.display_hz {
        out.push(format!("Display: {hz} Hz"));
    }
    out.push(format!("Performance profile: {}", s.profile));
    out.push(format!("Console: {}", s.console));
    out.push(format!("Controls: {}", s.controls));
    out.push(format!("Upscaler: {}", s.upscaler));
    out.push(format!("Frame generation: {}", s.frame_gen));
    out.push(format!("Frame rate: {}", s.cap));
    // A mod's file name only (never where it is), in case one is a path.
    let names: Vec<&str> = s
        .mods_on
        .iter()
        .map(|m| m.rsplit(['\\', '/']).next().unwrap_or(m).trim())
        .filter(|m| !m.is_empty())
        .collect();
    out.push(match names.len() {
        0 => "Mods on: none".to_owned(),
        n => format!("Mods on: {n} ({})", names.join(", ")),
    });
    out.join("\n") + "\n"
}

impl App {
    /// The setup as it is now.
    pub(super) fn setup_now(&mut self) -> Setup {
        let profile = crate::perfprofile::Profile::parse(&self.settings.perf_profile).map_or("Custom", |p| p.name());
        let upscaler = match self.settings.upscaler.as_str() {
            "" => "From F10".to_owned(),
            u => crate::config::label(crate::config::UPSCALERS, u),
        };
        Setup {
            build: super::updates::this_build(crate::update::running().as_ref()),
            card: self.card.as_ref().map(crate::gpu::Card::summary),
            driver: self.card.as_ref().and_then(crate::gpu::Card::driver_text),
            display_hz: self.refresh_hz,
            profile: profile.to_owned(),
            console: super::short_console(&self.settings.console).to_owned(),
            controls: super::short_controls(&self.settings.controls).to_owned(),
            upscaler,
            frame_gen: self.fg_spec(),
            cap: super::frame_rate_words(&self.settings.frame_rate),
            mods_on: self.mods.iter().filter(|m| m.enabled).map(|m| m.display.clone()).collect(),
        }
    }

    /// "Copy my setup": the setup as text on the clipboard, and a toast.
    pub(super) fn copy_setup(&mut self, ctx: &egui::Context) {
        let text = setup_text(&self.setup_now());
        ctx.copy_text(text);
        self.toast(ctx, Icon::Check, super::theme::GOOD, "Your setup is copied: paste it in a post or a report");
    }

    /// Glass's "Copy my setup" button, in the Tools page's Check row.
    pub(super) fn copy_setup_button(&mut self, ui: &mut egui::Ui) {
        if !glass::on() {
            return;
        }
        if super::widgets::button(ui, Some(Icon::Log), "Copy my setup", false, true)
            .on_hover_text("Build, card, driver and the settings a run starts with, as text; no folders or names")
            .clicked()
        {
            self.copy_setup(ui.ctx());
        }
    }
}

#[cfg(test)]
mod setup_tests {
    use super::*;

    fn sample() -> Setup {
        Setup {
            build: "0.1.0  ·  local build".into(),
            card: Some("AMD Radeon RX 9070 XT (AMD, RDNA 4), 16.0 GB of its own memory".into()),
            driver: Some("32.0.21001.9024".into()),
            display_hz: Some(165),
            profile: "High FPS".into(),
            console: "Console by card".into(),
            controls: "Xbox controller".into(),
            upscaler: "AMD FSR".into(),
            frame_gen: "2x · FSR".into(),
            cap: "144 fps cap".into(),
            mods_on: vec!["trainer.asi".into(), "C:\\Users\\someone\\mods\\menu.dll".into()],
        }
    }

    #[test]
    fn the_setup_reads_as_one_line_a_setting() {
        let text = setup_text(&sample());
        for line in [
            "ViceLarp setup",
            "Build: 0.1.0 · local build",
            "Card: AMD Radeon RX 9070 XT (AMD, RDNA 4), 16.0 GB of its own memory",
            "Driver: 32.0.21001.9024",
            "Display: 165 Hz",
            "Performance profile: High FPS",
            "Upscaler: AMD FSR",
            "Frame generation: 2x · FSR",
            "Frame rate: 144 fps cap",
            "Mods on: 2 (trainer.asi, menu.dll)",
        ] {
            assert!(text.lines().any(|l| l == line), "{line:?} in\n{text}");
        }
    }

    #[test]
    fn the_setup_carries_no_folder_or_user_name() {
        let text = setup_text(&sample());
        assert!(!text.contains('\\') && !text.contains("Users") && !text.contains("someone"), "{text}");
        // What is not known is left out, or said so.
        let bare = setup_text(&Setup { card: None, driver: None, display_hz: None, ..sample() });
        assert!(bare.contains("Card: not found") && !bare.contains("Driver:") && !bare.contains("Display:"));
        assert!(setup_text(&Setup { mods_on: vec![], ..sample() }).contains("Mods on: none"));
    }
}

/// A control the keyboard's Tab or the controller has just moved to, on a
/// page (in a scrolling area) but out of view, or behind Glass's top bar or Play
/// bar: the page scrolls it to the middle. The sidebar and the Play bar
/// never scroll the page.
pub fn keep_in_view(ui: &egui::Ui, response: &egui::Response, rect: egui::Rect) {
    if !response.gained_focus() || !(ui.input(|i| i.key_pressed(egui::Key::Tab)) || super::padnav::moved(ui.ctx())) {
        return;
    }
    if !ui.stack().iter().any(|f| f.kind() == Some(egui::UiKind::ScrollArea)) {
        return;
    }
    let screen = ui.ctx().content_rect();
    if !in_view(ui.clip_rect(), screen, rect) {
        ui.scroll_to_rect(rect, Some(egui::Align::Center));
    }
}

/// Whether `rect` is wholly in the part of the page's view `clip` that
/// Glass's top bar and Play bar leave clear on `screen`.
pub fn in_view(clip: egui::Rect, screen: egui::Rect, rect: egui::Rect) -> bool {
    use glass::tokens::{PLAY_BAR_H, TOP_BAR_H};
    let clear = egui::Rect::from_min_max(
        egui::pos2(clip.left(), clip.top().max(screen.top() + TOP_BAR_H)),
        egui::pos2(clip.right(), clip.bottom().min(screen.bottom() - PLAY_BAR_H)),
    );
    clear.contains_rect(rect)
}

#[cfg(test)]
mod view_tests {
    use super::*;
    use eframe::egui::{Rect, pos2};

    #[test]
    fn a_control_behind_a_bar_or_past_the_view_is_not_in_view() {
        let screen = Rect::from_min_max(pos2(0.0, 0.0), pos2(1280.0, 720.0));
        let clip = Rect::from_min_max(pos2(232.0, 0.0), pos2(1280.0, 720.0));
        let at = |y: f32| Rect::from_min_max(pos2(900.0, y), pos2(1000.0, y + 30.0));
        assert!(in_view(clip, screen, at(300.0)));
        assert!(!in_view(clip, screen, at(900.0)), "below the view");
        assert!(!in_view(clip, screen, at(650.0)), "behind the Play bar");
        assert!(!in_view(clip, screen, at(20.0)), "behind the top bar");
    }
}

/// What an Escape closes, the nearest first: nothing of the page's while a
/// sheet is up (the palette, the key bindings, the close question and the
/// rest close on it themselves), else Glass's Undo note.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EscCloses {
    UndoNote,
    Nothing,
}

pub fn esc_closes(sheet_up: bool, undo_note: bool) -> EscCloses {
    if sheet_up {
        EscCloses::Nothing
    } else if undo_note {
        EscCloses::UndoNote
    } else {
        EscCloses::Nothing
    }
}

/// Whether a sheet (egui's modal kind) was up at the last frame: its keys
/// are its own then.
pub fn sheet_up(ctx: &egui::Context) -> bool {
    ctx.memory(|m| m.top_modal_layer()).is_some()
}

/// Whether a sheet other than the palette and the shortcut sheet was up
/// at the last frame (the key bindings, What's new, the close question…):
/// the palette's keys wait for it to close.
pub fn other_sheet_up(ctx: &egui::Context) -> bool {
    let ours = [egui::Id::unique("qol-palette"), egui::Id::unique("qol-shortcuts")];
    ctx.memory(|m| m.top_modal_layer()).is_some_and(|l| !ours.contains(&l.id))
}

impl App {
    /// Escape, once the sheets have had it: see [`esc_closes`].
    pub(super) fn escape_frame(&mut self, ctx: &egui::Context) {
        if !ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            return;
        }
        if esc_closes(sheet_up(ctx), self.qol.undo.is_some()) == EscCloses::UndoNote {
            self.qol.undo = None;
        }
        ctx.request_repaint();
    }
}

#[cfg(test)]
mod esc_tests {
    use super::*;

    #[test]
    fn escape_closes_the_nearest_thing_first() {
        assert_eq!(esc_closes(false, true), EscCloses::UndoNote);
        assert_eq!(esc_closes(false, false), EscCloses::Nothing);
        // A sheet up has the Escape to itself.
        assert_eq!(esc_closes(true, true), EscCloses::Nothing);
        // Signs open no panel, so Escape asks no one about one.
        let src = include_str!("qol.rs").split("mod esc_tests").next().unwrap_or_default();
        assert!(!src.contains("guideui::close") && !src.contains("SignPanel"));
    }

    #[test]
    fn a_sheet_is_known_by_the_layer_egui_keeps_for_it() {
        let ctx = egui::Context::default();
        let frame = |show: &dyn Fn(&egui::Context)| {
            ctx.run_pass(egui::RawInput::default(), |ctx| show(ctx)).textures_delta.clear();
        };
        frame(&|_| {});
        assert!(!sheet_up(&ctx) && !other_sheet_up(&ctx));
        // The palette is up: a sheet, but the palette's own.
        frame(&|ctx| {
            egui::Modal::new(egui::Id::unique("qol-palette")).show(ctx, |_| {});
        });
        frame(&|ctx| {
            egui::Modal::new(egui::Id::unique("qol-palette")).show(ctx, |_| {});
        });
        assert!(sheet_up(&ctx) && !other_sheet_up(&ctx));
        // Another sheet (the key bindings): not the palette's.
        frame(&|ctx| {
            egui::Modal::new(egui::Id::unique("keys-sheet")).show(ctx, |_| {});
        });
        frame(&|ctx| {
            egui::Modal::new(egui::Id::unique("keys-sheet")).show(ctx, |_| {});
        });
        assert!(sheet_up(&ctx) && other_sheet_up(&ctx));
        // Gone the frame after it is not drawn.
        frame(&|_| {});
        frame(&|_| {});
        assert!(!sheet_up(&ctx));
    }
}

/// Where the bar's status chip leads, and what it says on hover: a section
/// of the Play page by its title ("Play" is the page's top, where a bad end
/// is told), or `None` while nothing needs the player. A bad end comes
/// first, then the Ready list's first problem, then its first thing to
/// check; nothing while the game starts or runs.
pub(super) fn chip_goes(busy: bool, ended_badly: bool, rows: &[glass::play::ReadyRow]) -> Option<(&'static str, String)> {
    use glass::widgets::Status;
    if busy {
        return None;
    }
    if ended_badly {
        return Some(("Play", "The last start went wrong: see what happened on the Play page".to_owned()));
    }
    let row = rows
        .iter()
        .find(|r| r.status == Status::Problem)
        .or_else(|| rows.iter().find(|r| r.status == Status::NeedsCheck))?;
    Some((row.jump.unwrap_or("Play"), format!("{}: {}. Open it on the Play page", row.title, row.detail)))
}

impl App {
    /// Glass's status chip in the bar opens what needs the player: see
    /// [`chip_goes`]. Looked at only while it is hovered or pressed.
    pub(super) fn chip_opens(&mut self, ui: &mut egui::Ui, chip: &egui::Response) {
        let phase = self.game.phase();
        let busy = phase.busy();
        let ended_badly = matches!(phase, crate::run::Phase::Ended { code, .. } if code != Some(0))
            || matches!(phase, crate::run::Phase::Failed(_));
        let response = ui.interact(chip.rect, chip.id.with("opens"), egui::Sense::click());
        glass::widgets::focus_ring(ui, &response, chip.rect, chip.rect.height() / 2.0);
        if !(response.hovered() || response.clicked() || response.has_focus()) {
            return;
        }
        let rows = if busy || ended_badly { Vec::new() } else { self.ready_rows_now(ui.input(|i| i.time)) };
        let Some((title, words)) = chip_goes(busy, ended_badly, &rows) else { return };
        let response = response.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(words);
        if response.clicked() {
            let ctx = ui.ctx().clone();
            self.go(Page::Play, &ctx);
            glass::play::jump_to(&ctx, title);
        }
    }
}

#[cfg(test)]
mod chip_tests {
    use super::*;
    use glass::play::{Folder, ReadyFacts, ready_rows};
    use glass::widgets::Status;

    fn rows(folder: Folder, larp_ok: bool) -> Vec<glass::play::ReadyRow> {
        ready_rows(&ReadyFacts { folder, larp_ok, card: true, cannot: None, summary: None, mods: None, mods_words: "", controls: "" })
    }

    #[test]
    fn the_chip_leads_to_what_needs_the_player_first() {
        // No game folder: the Ready list, where its row is.
        let rows_now = rows(Folder::None, true);
        let (to, words) = chip_goes(false, false, &rows_now).unwrap();
        assert_eq!(to, "Ready");
        assert!(words.starts_with("Game folder: No folder picked yet"), "{words}");
        // larp.exe missing: its row on the list too.
        let rows_now = rows(Folder::Found, false);
        assert_eq!(chip_goes(false, false, &rows_now).unwrap().0, "Ready");
        // A bad end is told at the top of the page, before the rest.
        let rows = rows(Folder::None, true);
        assert_eq!(chip_goes(false, true, &rows).unwrap().0, "Play");
        // Nothing while the game starts or runs.
        assert_eq!(chip_goes(true, true, &rows), None);
    }

    #[test]
    fn a_problem_comes_before_a_thing_to_check_and_all_clear_leads_nowhere() {
        let row = |title: &'static str, status, jump| glass::play::ReadyRow {
            icon: Icon::Shield,
            title,
            detail: "words".into(),
            more: String::new(),
            status,
            button: None,
            click: None,
            jump,
        };
        let rows = vec![
            row("Game folder", Status::Ready, Some("Game folder")),
            row("Driver", Status::NeedsCheck, Some("Ready check")),
            row("Shaders", Status::Problem, Some("Shaders")),
        ];
        assert_eq!(chip_goes(false, false, &rows).unwrap().0, "Shaders");
        assert_eq!(chip_goes(false, false, &rows[..2]).unwrap().0, "Ready check");
        assert_eq!(chip_goes(false, false, &rows[..1]), None);
        assert_eq!(chip_goes(false, false, &[]), None);
    }
}
