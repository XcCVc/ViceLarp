//! Glass's window: a sidebar of pages at the left (icon and name, a pill
//! sliding to the one picked; nothing at its foot), the page in a column
//! with its large title, which shrinks into a top bar as the page scrolls,
//! and the bar at the foot with Play.
//! What the pages hold, and what the bar says, is Classic's code.

use eframe::egui::{
    self, Align, Align2, Color32, Id, Layout, Margin, Rect, RichText, Sense, Stroke, Ui, pos2, vec2,
};

use super::super::{App, Bar, PAGES, Page, anim, widgets as classic};
use super::{backdrop, bench, framepath};
use super::tokens::*;
use super::widgets as glass;
use crate::motion;
use crate::run::{self, Phase};
use classic::{Icon, Launch};

/// The sidebar's groups, in order: a caption (none for the first) and its
/// pages.
pub const GROUPS: [(&str, &[Page]); 4] = [
    ("", &[Page::Play]),
    ("Library", &[Page::Mods, Page::Runs]),
    ("Settings", &[Page::Graphics, Page::Controls, Page::Language]),
    ("More", &[Page::Tools, Page::About]),
];

/// Space between two groups, and the height of a group's caption.
const GROUP_GAP: f32 = 8.0;
const CAPTION_H: f32 = 24.0;

/// Where the sidebar's rows sit, top down from the first: each page with
/// its row's top, in the sidebar's order; and each caption with its top.
pub fn nav_layout() -> ([(Page, f32); 8], [(&'static str, f32); 3]) {
    let mut rows = [(Page::Play, 0.0); 8];
    let mut captions = [("", 0.0); 3];
    let (mut y, mut n, mut c) = (0.0, 0, 0);
    for (g, (caption, pages)) in GROUPS.iter().enumerate() {
        if g > 0 {
            y += GROUP_GAP;
            captions[c] = (*caption, y);
            c += 1;
            y += CAPTION_H;
        }
        for page in pages.iter() {
            rows[n] = (*page, y);
            n += 1;
            y += SIDEBAR_ROW_H + 2.0;
        }
    }
    (rows, captions)
}

/// A page's title as the sidebar and the large title say it.
fn title(page: Page) -> &'static str {
    PAGES.iter().find(|p| p.0 == page).map_or("", |p| p.2)
}

/// The glass under "Saved" over Play's scene.
pub const SAVED_GROUND: f32 = 0.82;

impl App {
    /// The whole window in Glass, once a frame.
    pub(in crate::ui) fn glass_frame(&mut self, ui: &mut Ui) {
        // The backdrop under the whole window, the sidebar's place too,
        // painted once the page is drawn (it shades round the hero and
        // under the page's text); the bar lets some of it through.
        let back = backdrop::Slots::reserve(ui.painter());
        egui::Panel::left("g-sidebar")
            .exact_size(SIDEBAR_W)
            .resizable(false)
            .frame(egui::Frame::new().fill(BAY_NIGHT))
            .show(ui, |ui| self.sidebar(ui));

        // Not on the Play page: its hero has Play, larger.
        if super::super::bar_shown(self.page) {
            egui::Panel::bottom("g-play-bar")
                .exact_size(PLAY_BAR_H)
                .resizable(false)
                .frame(
                    egui::Frame::new()
                        .fill(backdrop::glass(BAY_NIGHT, backdrop::BAR_SHOWS))
                        .inner_margin(Margin::symmetric(GUTTER as i8, 0)),
                )
                .show(ui, |ui| self.glass_play_bar(ui));
        }

        egui::CentralPanel::default()
            .frame(egui::Frame::new().inner_margin(Margin::ZERO))
            .show(ui, |ui| {
                let panel = ui.max_rect();
                let held = self.welcome.holds_page();
                let since = if held { f64::INFINITY } else { self.page_since };
                anim::begin_page(ui.ctx(), since, self.page_travel);
                if held {
                    ui.set_invisible();
                }
                let slide = anim::page_slide(ui.ctx());
                ui.multiply_opacity(anim::page_fade(ui.ctx()));
                let page = self.page;
                let parts = bench::arrange(page, panel.width() - 2.0 * GUTTER);
                // Mods' panel is its picked mod's, not an option's.
                bench::begin(ui.ctx(), page, parts.panel.is_some() && bench::has(page));
                let from = panel.left() + GUTTER;
                let right = parts.panel.map_or(parts.column.0 + parts.column.1, |x| x + parts.panel_w);
                // Every page of cards is shaded from side to side; Play has
                // its own scene, and with no run yet there is nothing to
                // read below the first card.
                let bare = page == Page::Play || (page == Page::Runs && self.settings.runs.is_empty());
                self.detail_beside = parts.panel.is_some();
                self.parts_at = (!bare).then(|| (from + parts.nav.unwrap_or(parts.column.0), from + right));
                // (With no room for the panel, Graphics draws the path itself.)
                let path = (page == Page::Graphics && parts.panel.is_some()).then(|| self.frame_path());
                // Play's first screen: its scene edge to edge, no title.
                let play = page == Page::Play;
                // Graphics' search stands over its sections when they show,
                // so the page starts with its first section.
                self.qol.search_aside = page == Page::Graphics && parts.nav.is_some();
                let out = egui::ScrollArea::vertical()
                    .id_salt(("g-page", page as u8))
                    .auto_shrink(false)
                    .show(ui, |ui| super::super::padnav::follows(ui, |ui| {
                        let (left, width) = match play {
                            true => super::playscreen::column(panel.width(), parts.column),
                            false => parts.column,
                        };
                        if play {
                            self.play_screen(ui, panel.size());
                            ui.add_space(RHYTHM);
                        } else {
                            // A page picked in the sidebar comes in from the
                            // side of the sidebar it was picked on: from
                            // below or above.
                            ui.add_space((TOP_BAR_H - 6.0 + slide).max(0.0));
                        }
                        ui.horizontal_top(|ui| {
                            ui.spacing_mut().item_spacing.x = 0.0;
                            // In the middle of a window wider than its parts.
                            ui.add_space(GUTTER + left);
                            ui.allocate_ui_with_layout(vec2(width, 0.0), Layout::top_down(Align::Min), |ui| {
                                ui.set_width(width);
                                ui.spacing_mut().item_spacing = vec2(8.0, 8.0);
                                if !play {
                                    // The page's top, when the bar's chip asks for
                                    // it; not one of its sections.
                                    super::play::land(ui, title(page));
                                    bench::from_here(ui.ctx());
                                    large_title(ui, title(page));
                                    ui.add_space(RHYTHM - 8.0);
                                } else {
                                    bench::from_here(ui.ctx());
                                }
                                match page {
                                    Page::Play => self.play_page(ui),
                                    Page::Mods => self.mods_page(ui),
                                    Page::Runs => self.runs_page(ui),
                                    Page::Graphics => self.graphics_page(ui),
                                    Page::Controls => self.controls_page(ui),
                                    Page::Tools => self.tools_page(ui),
                                    Page::Language => self.language_page(ui),
                                    Page::About => self.about_page(ui),
                                }
                            });
                        });
                        ui.add_space(GUTTER);
                    }));
                let offset = out.state.clamped_offset().y;
                let top = panel.top() + TOP_BAR_H + 10.0;
                let at = |x: f32, w: f32| Rect::from_min_max(pos2(panel.left() + GUTTER + x, top), pos2(panel.left() + GUTTER + x + w, panel.bottom() - RHYTHM));
                if let Some(x) = parts.nav {
                    let at_end = offset > 1.0 && offset + out.inner_rect.height() >= out.content_size.y - 2.0;
                    let mut room = at(x, bench::NAV_W);
                    if self.qol.search_aside {
                        room.min.y = self.graphics_search_aside(ui, room);
                    }
                    bench::nav(ui, room, top + 90.0, at_end);
                }
                if let Some(x) = parts.panel {
                    let mut room = at(x, parts.panel_w);
                    if bench::has_detail(page) {
                        self.mods_detail_panel(ui, room);
                    } else {
                        // Each page's live instrument, then the option told.
                        room.min.y = match page {
                            Page::Controls => self.controls_panel(ui, room),
                            Page::Language => self.language_panel(ui, room),
                            Page::Tools => self.this_pc_panel(ui, room),
                            _ => room.min.y,
                        };
                        bench::panel(ui, room, path.as_ref());
                    }
                }
                // On Play the bar stays clear over the scene, and turns to
                // glass as the scene's foot passes under it.
                let (offset, over) = match play {
                    true => (offset - (panel.height() - super::playscreen::PEEK - TOP_BAR_H - 46.0).max(0.0), offset < panel.height() - super::playscreen::PEEK - TOP_BAR_H),
                    false => (offset, false),
                };
                self.top_bar_glass(ui, panel, offset, title(page), over);
            });
        self.paint_backdrop(ui, &back);
        super::dock::cast_shadow(ui);
    }

    /// What the next start draws and shows (`framepath`): the launcher's
    /// rows, F10's where they are left to it.
    pub(in crate::ui) fn frame_path(&mut self) -> framepath::Path {
        let fg = self.fg_runs();
        let word = |own: &str, key: &str| {
            let seen = self.f10_seen.switch(key);
            if own.is_empty() && seen != "default" { seen.to_owned() } else { own.to_owned() }
        };
        let resolution = word(&self.settings.resolution, "resolution");
        let upscaler = word(&self.settings.upscaler, "upscaler");
        let scale = word(&self.settings.upscaler_scale, "upscaler_scale");
        let vram_mb = self.card.as_ref().map(|c| c.vram_mb);
        // Left to the game: 4K on Series X; Series S's own is not known here.
        let output = framepath::size_of(&resolution)
            .or_else(|| (super::super::screen_files(&self.settings, &self.paths).series_x(&self.settings, vram_mb)).then_some((3840, 2160)));
        let off = upscaler == "off";
        framepath::Path {
            render: output.map(|o| if off { o } else { framepath::rendered(o, &scale) }),
            output,
            upscaler: match upscaler.as_str() {
                "off" => None,
                "dlss" => Some("DLSS"),
                "dittosr" => Some("DittoSR"),
                _ => Some("FSR"),
            },
            cap: framepath::cap_of(&self.fg_cap()),
            fg,
            screen: self.display,
            hz: self.refresh_hz,
        }
    }

    /// The backdrop into its places: under the sky the skyline shows, round
    /// the hero if it was drawn, still unless it may move.
    fn paint_backdrop(&mut self, ui: &Ui, back: &backdrop::Slots) {
        let ctx = ui.ctx();
        self.welcome.skyline.read_clock(ctx);
        let inputs = backdrop::Inputs {
            sidebar: SIDEBAR_W,
            bar: if super::super::bar_shown(self.page) { PLAY_BAR_H } else { 0.0 },
            page: PAGES.iter().position(|p| p.0 == self.page).unwrap_or(0),
            sky: self.welcome.skyline.sky(),
            // Play's scene is edge to edge: no hero in a column to shade
            // round, and nothing of the backdrop's lights would show.
            hero: None,
            lights: self.page != Page::Play,
            scene: super::playscreen::scene_rect(ctx),
            parts: self.parts_at,
            game_running: self.game.phase().busy(),
            reduce_motion: self.settings.reduce_motion,
            moving: self.settings.moving_background,
            shown: anim::page_fade(ctx),
        };
        backdrop::paint(ctx, ui.painter(), back, inputs);
    }

    /// The sidebar: the dock (`dock`), with the mark and name and the
    /// pages.
    fn sidebar(&mut self, ui: &mut Ui) {
        self.dock(ui);
    }

    /// The bar over the page: clear at the top of the page, glass once the
    /// page scrolls under it, the large title shrinking into it; whether
    /// the settings are saved at its right.
    fn top_bar_glass(&mut self, ui: &mut Ui, panel: Rect, offset: f32, title: &str, over_scene: bool) {
        let ctx = ui.ctx().clone();
        let bar = Rect::from_min_size(panel.min, vec2(panel.width(), TOP_BAR_H));
        let p = ui.painter().with_clip_rect(bar);
        let collapse = collapse(offset);
        if collapse > 0.0 {
            // Opaque once the title is in it: bright controls scrolled
            // under the bar (the Mods page's switches) must not show through.
            p.rect_filled(bar, 0.0, fade(Color32::from_rgb(0x10, 0x0D, 0x22), collapse));
            p.rect_filled(
                Rect::from_min_max(pos2(bar.left(), bar.bottom() - 1.0), bar.right_bottom()),
                0.0,
                fade(white(9), collapse),
            );
            let size = motion::lerp(LARGE_TITLE * 0.7, BAR_TITLE, collapse);
            let rise = 10.0 * (1.0 - collapse);
            p.text(
                pos2(bar.center().x, bar.center().y + rise),
                Align2::CENTER_CENTER,
                title,
                display(size),
                fade(TEXT, collapse),
            );
        }
        let fresh = {
            let age = (anim::now(&ctx) - self.saved_at) as f32;
            let t = 1.0 - motion::progress(age, anim::secs(&ctx, 1.6));
            if t > 0.0 {
                ctx.request_repaint();
            }
            t
        };
        let (word, dot) = match &self.save_error {
            Some(_) => ("Not saved", ALERT),
            None => ("Saved", mix(TEXT_3, SIGNAL, fresh)),
        };
        // Over Play's sky it stands on glass of its own, and only while there
        // is something to say: a change just written, or one that was not.
        let shown = if !over_scene || self.save_error.is_some() { 1.0 } else { (fresh * 3.0).min(1.0) };
        if shown <= 0.0 {
            return;
        }
        let ink = mix(if over_scene { TEXT_2 } else { TEXT_3 }, TEXT, fresh);
        let words = p.layout_no_wrap(word.to_owned(), body(FOOTNOTE), ink);
        let at = Align2::RIGHT_CENTER.anchor_size(pos2(bar.right() - GUTTER, bar.center().y), words.size());
        if over_scene {
            let pill = Rect::from_min_max(pos2(at.left() - 24.0, at.top() - 6.0), pos2(at.right() + 14.0, at.bottom() + 6.0));
            p.rect_filled(pill, pill.height() / 2.0, fade(BAY_NIGHT, SAVED_GROUND * shown));
        }
        p.galley_with_override_text_color(at.min, words, fade(ink, shown));
        p.circle_filled(pos2(at.left() - 9.0, bar.center().y), 3.0 + fresh, fade(dot, shown));
        ui.interact(at.expand2(vec2(16.0, 8.0)), Id::unique("g-saved"), Sense::hover())
            .on_hover_text(match &self.save_error {
                Some(e) => e.clone(),
                None => "Changes are written to launcher.ini as you make them".into(),
            });
    }

    /// The bar at the foot in Glass: a lamp and what the game is doing,
    /// what the next start will be, and Play.
    fn glass_play_bar(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        let phase = self.game.phase();
        let bar = ui.max_rect();
        let full = bar.expand2(vec2(GUTTER, 0.0));
        let p = ui.painter().clone();
        p.rect_filled(Rect::from_min_size(full.left_top(), vec2(full.width(), 1.0)), 0.0, white(8));
        let Bar { lamp_colour, state, launch, detail, .. } = self.bar_state(&ctx, &phase);
        // Safe mode beside Play on every page, while a start is possible.
        let safe_button = matches!(launch, Launch::Ready | Launch::Stopped);
        let lamp = recolour(lamp_colour);
        // The chip: what the game is doing, or, at rest, whether a start
        // can be made.
        let (chip_words, lamp) = match &phase {
            Phase::Idle if self.ready() && self.card_cannot().is_none() => ("Ready", SIGNAL),
            Phase::Idle => (glass::Status::Problem.words(), ALERT),
            _ => (state, lamp),
        };
        // The line beside it: what the bar has to say, else the profile and
        // the last run. While the game runs the clock is on the button, so
        // the line says how long in words, or what the bar has to say.
        let detail_empty = detail.is_empty();
        let line = match (&phase, detail_empty) {
            (Phase::Running { since, .. }, true) => running_line(since.elapsed().as_secs()),
            (_, false) => detail,
            (_, true) => context_line(
                super::super::short_console(&self.settings.console),
                self.settings.sessions,
                &crate::fmt::ago(self.settings.last_played, crate::fmt::now()),
            ),
        };
        let mut start_safe = false;
        // The bar's words and buttons line up with the page's column, or with
        // its list and the detail beside it.
        let parts = bench::arrange(self.page, bar.width());
        let (left, column) = match parts.panel {
            Some(x) if bench::has_detail(self.page) => (parts.column.0, x + parts.panel_w - parts.column.0),
            _ => parts.column,
        };
        let side = (bar.width() - left - column).max(0.0);
        ui.horizontal_centered(|ui| {
            ui.add_space(left);
            let beside = if safe_button { 140.0 } else { 0.0 };
            let text_w = (ui.available_width() - side - 208.0 - 40.0 - beside).max(160.0);
            ui.allocate_ui_with_layout(vec2(text_w, 32.0), Layout::left_to_right(Align::Center), |ui| {
                ui.set_min_size(vec2(text_w, 32.0));
                ui.spacing_mut().item_spacing.x = 12.0;
                ui.spacing_mut().interact_size.y = 18.0;
                let blink = match &phase {
                    Phase::Preparing => anim::ambient_phase(&ctx, 0.9)
                        .map_or(1.0, |t| 0.35 + 0.65 * (1.0 - (2.0 * t - 1.0).abs())),
                    _ => 1.0,
                };
                // The chip comes in with each change, its dot sending a
                // ring out once.
                let since = anim::shown_since(&ctx, Id::unique(("g-play-state", chip_words)));
                let age = (anim::now(&ctx) - since) as f32;
                let words = motion::spring(motion::progress(age, anim::secs(&ctx, STATE)));
                let chip = ui
                    .scope(|ui| {
                        ui.multiply_opacity(words);
                        glass::chip(ui, chip_words, fade(lamp, blink), true)
                    })
                    .inner;
                self.chip_opens(ui, &chip);
                let dot = pos2(chip.rect.left() + 12.0, chip.rect.center().y);
                p.circle_filled(dot, 9.0, fade(lamp, 0.14 * blink));
                let ring = motion::progress(age, anim::secs(&ctx, 0.6));
                if ring < 1.0 {
                    ctx.request_repaint();
                    p.circle_stroke(dot, 4.0 + 10.0 * motion::ease_out(ring), Stroke::new(1.5, fade(lamp, 0.8 * (1.0 - ring))));
                }
                // Whole pieces of the line, as many as fit: a number is never
                // cut in half. All of it on hover when some are left out.
                let font = body(FOOTNOTE + 0.5);
                let room = ui.available_width();
                let shown = fit_pieces(&line, |s| {
                    p.layout_no_wrap(s.to_owned(), font.clone(), TEXT_2).size().x <= room
                });
                let label = egui::Label::new(RichText::new(shown.as_str()).font(font).color(TEXT_2)).truncate();
                let said = ui.add(label);
                if shown != line {
                    said.on_hover_text(line.as_str());
                }
            });
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.add_space(side);
                let clicked = match launch {
                    Launch::Running => {
                        let secs = match &phase {
                            Phase::Running { since, .. } => since.elapsed().as_secs(),
                            _ => 0,
                        };
                        glass::launch_button(ui, Launch::Running, Some(secs)).clicked()
                    }
                    Launch::Launching => {
                        glass::launch_button(ui, Launch::Launching, None);
                        ui.add_space(4.0);
                        if classic::button(ui, None, "Cancel", false, true)
                            .on_hover_text("Stop starting the game")
                            .clicked()
                        {
                            self.game.stop();
                        }
                        false
                    }
                    other => glass::launch_button(ui, other, None).clicked() && other != Launch::NotReady,
                };
                if clicked {
                    if launch == Launch::Running {
                        self.game.stop();
                    } else {
                        self.start_game(&ctx);
                    }
                }
                if safe_button {
                    ui.add_space(6.0);
                    start_safe = classic::button(ui, Some(Icon::Shield), "Safe mode", false, true)
                        .on_hover_text(
                            "Start once with every mod off and plain graphics (no frame generation, no upscaler, 60 fps, no HDR). Nothing is saved: the next Play is a normal one.",
                        )
                        .clicked();
                }
                if let Phase::Ended { zip: Some(zip), .. } = &phase {
                    ui.add_space(6.0);
                    if classic::button(ui, Some(Icon::Folder), "Open logs", false, true).clicked() {
                        run::open(zip.parent().unwrap_or(&self.paths.logs()));
                    }
                }
            });
        });
        if start_safe {
            self.launch_safe(&ctx);
        }
    }
}

/// A line of pieces ("a · b · c") cut to what `fits`, a whole piece at a
/// time: the middle ones go first, right to left (the first is who, the
/// last what it comes to), then the first. One piece left that still does
/// not fit is handed back as it is, for the label to cut.
pub fn fit_pieces(line: &str, fits: impl Fn(&str) -> bool) -> String {
    if fits(line) {
        return line.to_owned();
    }
    let sep = if line.contains("  ·  ") { "  ·  " } else { " · " };
    let mut pieces: Vec<&str> = line.split('·').map(str::trim).filter(|s| !s.is_empty()).collect();
    while pieces.len() > 1 {
        let gone = if pieces.len() > 2 { pieces.len() - 2 } else { 0 };
        pieces.remove(gone);
        let joined = pieces.join(sep);
        if fits(&joined) {
            return joined;
        }
    }
    pieces.first().map_or_else(|| line.to_owned(), |s| (*s).to_owned())
}

/// The bar's line while the game runs and there is nothing else to say.
pub fn running_line(secs: u64) -> String {
    if secs < 60 {
        return "The game has just started".into();
    }
    format!("In game for {}", crate::fmt::play_time(secs))
}

/// The bar's line at rest: the console profile, and when the game was last
/// played, as the other pages' lines start.
pub fn context_line(profile: &str, sessions: u32, ago: &str) -> String {
    if sessions == 0 {
        format!("{profile} · No runs yet")
    } else {
        format!("{profile} · Last run {ago}")
    }
}

/// How far the large title has shrunk into the top bar, 0 to 1, by how far
/// the page has scrolled.
pub fn collapse(offset: f32) -> f32 {
    if offset.is_nan() {
        return 0.0;
    }
    ((offset - 12.0) / 34.0).clamp(0.0, 1.0)
}

/// The page's large title: Segoe UI Variable Display at 34.
fn large_title(ui: &mut Ui, title: &str) {
    ui.add(egui::Label::new(RichText::new(title).font(display(LARGE_TITLE)).color(TEXT)));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_running_line_says_how_long_in_words() {
        assert_eq!(running_line(59), "The game has just started");
        assert_eq!(running_line(1517), "In game for 25 min");
        assert_eq!(running_line(3720), "In game for 1 h 02 min");
    }

    #[test]
    fn the_bar_line_loses_whole_pieces_never_half_a_number() {
        let line = "Console by card  ·  Xbox controller  ·  144 fps cap × 2x FSR = 288 on screen";
        let under = |n: usize| move |s: &str| s.chars().count() <= n;
        // Room for all of it: as it is.
        assert_eq!(fit_pieces(line, under(200)), line);
        // The controller goes first, then the profile.
        assert_eq!(fit_pieces(line, under(60)), "Console by card  ·  144 fps cap × 2x FSR = 288 on screen");
        assert_eq!(fit_pieces(line, under(40)), "144 fps cap × 2x FSR = 288 on screen");
        // Even that does not fit: handed back for the label to cut.
        assert_eq!(fit_pieces(line, under(10)), "144 fps cap × 2x FSR = 288 on screen");
        // The Play page's line, with its own spacing.
        let rest = "Console by card · Last run 4 days ago";
        assert_eq!(fit_pieces(rest, under(20)), "Last run 4 days ago");
        // One piece: unchanged.
        assert_eq!(fit_pieces("bin\\larp.exe is missing", under(5)), "bin\\larp.exe is missing");
        // Four pieces: the middle ones from the right.
        assert_eq!(fit_pieces("a · b · c · d", under(9)), "a · b · d");
    }

    #[test]
    fn the_sidebar_holds_every_page_once_in_its_groups() {
        let (rows, captions) = nav_layout();
        for (page, _, _, _) in PAGES {
            assert_eq!(rows.iter().filter(|r| r.0 == page).count(), 1);
        }
        let order = rows.map(|r| r.0);
        assert!(
            order == [Page::Play, Page::Mods, Page::Runs, Page::Graphics, Page::Controls, Page::Language, Page::Tools, Page::About]
        );
        assert_eq!(captions.map(|c| c.0), ["Library", "Settings", "More"]);
        // Rows step by a row; a group starts 8 px and a caption lower.
        assert_eq!(rows[0].1, 0.0);
        assert_eq!(rows[1].1, SIDEBAR_ROW_H + 2.0 + GROUP_GAP + CAPTION_H);
        assert_eq!(rows[2].1 - rows[1].1, SIDEBAR_ROW_H + 2.0);
        assert!(captions.windows(2).all(|w| w[0].1 < w[1].1));
    }

    #[test]
    fn the_bar_says_the_profile_and_the_last_run() {
        // Read as on every other page: the console, then the runs.
        assert_eq!(context_line("Console by card", 0, "never"), "Console by card · No runs yet");
        assert_eq!(context_line("Series X", 4, "3 days ago"), "Series X · Last run 3 days ago");
    }

    #[test]
    fn the_large_title_shrinks_into_the_bar_as_the_page_scrolls() {
        assert_eq!(collapse(0.0), 0.0);
        assert_eq!(collapse(12.0), 0.0);
        assert!((collapse(29.0) - 0.5).abs() < 1e-6);
        assert_eq!(collapse(46.0), 1.0);
        assert_eq!(collapse(9000.0), 1.0);
        assert_eq!(collapse(-50.0), 0.0);
        assert_eq!(collapse(f32::NAN), 0.0);
    }
}
