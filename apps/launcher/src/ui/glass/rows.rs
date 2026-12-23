//! The pieces Glass's pages beyond Play are built from, at Play's level:
//! a row of a grouped list with its icon in a tinted squircle, its title,
//! its one-line detail and what acts on it at the right; chips for counts;
//! a mod's monogram; an empty state; and a band of large figures between
//! thin rules.

use eframe::egui::{
    self, Align, Align2, Color32, Id, Label, Layout, Rect, Response, RichText, Sense, Shape, Stroke,
    StrokeKind, Ui, UiBuilder, pos2, vec2,
};

use super::super::anim;
use super::super::widgets::{self as classic, Icon};
use super::tokens::*;
use super::widgets::{focus_ring, icon_tile};

/// A value on the spring toward `target`.
fn spring_to(ctx: &egui::Context, id: Id, target: f32, secs: f32) -> f32 {
    classic::glide_with(ctx, id, target, secs, crate::motion::spring)
}

/// Where a row's text starts: past its 28 px icon and the gap after it.
pub const LEAD: f32 = 40.0;
/// Where an option row's words start (`widgets::setting`): at its left,
/// with no icon before them.
pub const SETTING_LEAD: f32 = 0.0;
/// Where a mod row's text starts: past its 40 px monogram.
pub const LEAD_WIDE: f32 = 56.0;

fn inset_id() -> Id {
    Id::unique("g-row-inset")
}

/// Says how far the hairlines of the group being drawn start in (from its
/// rows' left): past the icons when its rows have them.
pub fn set_inset(ctx: &egui::Context, inset: f32) {
    ctx.data_mut(|d| d.insert_temp(inset_id(), inset));
}

/// How far the hairlines of the group being drawn start in.
pub fn inset(ctx: &egui::Context) -> f32 {
    ctx.data(|d| d.get_temp(inset_id())).unwrap_or(0.0)
}

// ----------------------------------------------------------------- rows ---

/// A row of a grouped list, at Play's level: its icon in a 28 px squircle
/// of `tint`, its title and a one-line detail (whole on hover), and what
/// `trailing` puts at the right (laid out first, so the words take only
/// the room it leaves), then a chevron when `more`. The row lights to the
/// group's edges under the pointer and its chevron nudges. Gives the row's
/// response (clicks only when `more`; a button in it keeps its own).
#[allow(clippy::too_many_arguments)]
pub fn list_row(
    ui: &mut Ui,
    salt: impl std::hash::Hash + std::fmt::Debug,
    icon: Icon,
    tint: Color32,
    title: &str,
    detail: &str,
    more: bool,
    trailing: impl FnOnce(&mut Ui),
) -> Response {
    let width = ui.available_width();
    let id = ui.make_persistent_id(("g-list-row", salt));
    let h = if detail.is_empty() { dense(ROW_MIN_H, 36.0) } else { dense(52.0, 44.0) };
    let wash = ui.painter().add(Shape::Noop);
    let sense = if more { Sense::click() } else { Sense::hover() };
    let (rect, _) = ui.allocate_exact_size(vec2(width, h), Sense::hover());
    // Sensed before what the row holds, so a button in it keeps its own.
    let response = ui.interact(rect, id, sense);
    set_inset(ui.ctx(), LEAD);
    let over = ui.rect_contains_pointer(rect.expand2(vec2(GROUP_PAD - 6.0, 4.0)));
    let t = spring_to(ui.ctx(), id.with("wash"), if over { 1.0 } else { 0.0 }, HOVER);

    // What acts on it, from the right.
    let mut right = ui.new_child(
        UiBuilder::new()
            .id_salt(id.with("trailing"))
            .max_rect(rect)
            .layout(Layout::right_to_left(Align::Center)),
    );
    right.spacing_mut().item_spacing.x = 8.0;
    if more {
        let (r, _) = right.allocate_exact_size(vec2(12.0, 20.0), Sense::hover());
        let nudge = if anim::reduced(ui.ctx()) { 0.0 } else { 2.0 * t };
        let c = r.center() + vec2(nudge, 0.0);
        right.painter().line(
            vec![c + vec2(-2.5, -5.0), c + vec2(2.5, 0.0), c + vec2(-2.5, 5.0)],
            Stroke::new(1.6, mix(TEXT_3, TEXT_2, t)),
        );
    }
    trailing(&mut right);
    let used = right.min_rect();
    let text_right = if used.width() > 0.5 { used.left() - 16.0 } else { rect.right() };

    if ui.is_rect_visible(rect) {
        let tile = Rect::from_center_size(pos2(rect.left() + 14.0, rect.center().y), vec2(28.0, 28.0));
        icon_tile(ui.painter(), tile, icon, tint);
    }
    let text_h = if detail.is_empty() { 20.0 } else { 38.0 };
    let text_rect = Rect::from_min_max(
        pos2(rect.left() + LEAD, rect.center().y - text_h / 2.0),
        pos2(text_right.max(rect.left() + LEAD + 60.0), rect.center().y + text_h / 2.0),
    );
    let mut words = ui.new_child(
        UiBuilder::new()
            .id_salt(id.with("words"))
            .max_rect(text_rect)
            .layout(Layout::top_down(Align::Min)),
    );
    words.spacing_mut().item_spacing.y = 1.0;
    words.add(Label::new(RichText::new(title).font(body(BODY)).color(TEXT)).truncate());
    if !detail.is_empty() {
        words.add(Label::new(RichText::new(detail).font(body(FOOTNOTE)).color(TEXT_2)).truncate());
    }

    let lit = rect.expand2(vec2(GROUP_PAD - 6.0, 4.0));
    if t > 0.01 {
        ui.painter().set(wash, super::fx::row_wash(lit, t));
    }
    if !more {
        return response;
    }
    let response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
    focus_ring(ui, &response, lit, R_CONTROL);
    response
}

/// A hairline between rows, inset to where the rows' text starts
/// (`inset`), running to the group's right edge.
pub fn hairline(ui: &mut Ui, inset: f32) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 1.0), Sense::hover());
    ui.painter().rect_filled(
        Rect::from_min_max(pos2(rect.left() + inset, rect.top()), pos2(rect.right() + GROUP_PAD, rect.bottom())),
        0.0,
        SEPARATOR,
    );
}

/// A row whose detail is read rather than glanced at: its icon in a 28 px
/// squircle, what `head` puts on the first line (a title, a link), and
/// `detail` wrapped whole under it. Lights to the group's edges under the
/// pointer like the others.
pub fn wrap_row(
    ui: &mut Ui,
    salt: impl std::hash::Hash + std::fmt::Debug,
    icon: Icon,
    tint: Color32,
    head: impl FnOnce(&mut Ui),
    detail: &str,
) -> Response {
    let width = ui.available_width();
    let id = ui.make_persistent_id(("g-wrap-row", salt));
    let wash = ui.painter().add(Shape::Noop);
    let top = ui.cursor().min;
    set_inset(ui.ctx(), LEAD);
    let words = ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        ui.set_min_height(dense(ROW_MIN_H, 36.0) - 8.0);
        ui.add_space(LEAD);
        ui.allocate_ui_with_layout(vec2(width - LEAD - 8.0, 0.0), Layout::top_down(Align::Min), |ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            ui.add_space(4.0);
            head(ui);
            if !detail.is_empty() {
                ui.add(Label::new(RichText::new(detail).font(body(FOOTNOTE)).color(TEXT_2)).wrap());
            }
            ui.add_space(4.0);
        });
    });
    let rect = Rect::from_min_size(top, vec2(width, words.response.rect.height()));
    let tile = Rect::from_center_size(pos2(rect.left() + 14.0, rect.top() + rect.height().min(64.0) / 2.0), vec2(28.0, 28.0));
    icon_tile(ui.painter(), tile, icon, tint);
    let lit = rect.expand2(vec2(GROUP_PAD - 6.0, 2.0));
    let over = ui.rect_contains_pointer(lit) && ui.is_enabled();
    let t = spring_to(ui.ctx(), id.with("wash"), if over { 1.0 } else { 0.0 }, HOVER);
    if t > 0.01 {
        ui.painter().set(wash, super::fx::row_wash(lit, t));
    }
    ui.interact(rect, id, Sense::hover())
}

/// A group with nothing in it yet: its icon in a quiet 28 px tile, one
/// line in primary text, a footnote under it, and an action at the right.
/// Its words start where every other row's do ([`LEAD`]), so it lines up
/// with the rows around it. Whether the action was pressed.
pub fn empty_state(ui: &mut Ui, icon: Icon, line: &str, footnote: &str, action: Option<(&str, bool, bool)>) -> bool {
    let mut pressed = false;
    set_inset(ui.ctx(), LEAD);
    let width = ui.available_width();
    let label_w = action.map(|(label, ..)| ui.painter().layout_no_wrap(label.to_owned(), strong(14.0), TEXT).size().x);
    let action_w = empty_action_w(label_w);
    let top = ui.cursor().min;
    let words = ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        ui.set_min_height(dense(52.0, 44.0) - 8.0);
        ui.add_space(LEAD);
        let room = (width - LEAD - action_w).max(160.0);
        ui.allocate_ui_with_layout(vec2(room, 0.0), Layout::top_down(Align::Min), |ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            ui.add(Label::new(RichText::new(line).font(strong(BODY)).color(TEXT)).truncate());
            if !footnote.is_empty() {
                ui.add(Label::new(RichText::new(footnote).font(body(FOOTNOTE)).color(TEXT_2)).wrap());
            }
        });
    });
    let h = words.response.rect.height();
    let tile = Rect::from_center_size(pos2(top.x + 14.0, top.y + h.min(64.0) / 2.0), vec2(28.0, 28.0));
    icon_tile(ui.painter(), tile, icon, TEXT_2);
    if let Some((label, primary, enabled)) = action {
        let at = Rect::from_min_max(pos2(top.x + width - action_w, top.y), pos2(top.x + width, top.y + h));
        ui.scope_builder(UiBuilder::new().max_rect(at).layout(Layout::right_to_left(Align::Center)), |ui| {
            pressed = super::widgets::button(ui, None, label, primary, enabled, false, 0.0).clicked();
        });
    }
    pressed
}

/// The room an empty group keeps at its right for a button whose words are
/// `label_w` wide: the 180 px it always kept, or the button's own width
/// (its 32 px padding) and a 16 px gap when that is more.
fn empty_action_w(label_w: Option<f32>) -> f32 {
    label_w.map_or(0.0, |w| (w + 32.0 + 16.0).max(180.0))
}

/// A 40 px squircle of `tint`, for a monogram or a large icon.
pub fn squircle(p: &egui::Painter, rect: Rect, tint: Color32) {
    p.rect_filled(rect, corner(11.0), fade(tint, 0.16));
    p.rect_stroke(rect, corner(11.0), Stroke::new(1.0, fade(tint, 0.24)), StrokeKind::Inside);
}

/// A name's monogram: the first letters of its first two words, or the
/// first letter of a single word, in capitals.
pub fn monogram(name: &str) -> String {
    let mut words = name
        .split(|c: char| c.is_whitespace() || c == '-' || c == '_' || c == '.')
        .filter(|w| w.chars().next().is_some_and(char::is_alphanumeric));
    let mut out = String::new();
    for w in words.by_ref().take(2) {
        if let Some(c) = w.chars().next() {
            out.extend(c.to_uppercase());
        }
    }
    if out.is_empty() { "?".to_owned() } else { out }
}

/// A mod's monogram in its 40 px squircle.
pub fn paint_monogram(p: &egui::Painter, rect: Rect, name: &str, tint: Color32) {
    squircle(p, rect, tint);
    let letters = monogram(name);
    let size = if letters.chars().count() > 1 { 15.0 } else { 18.0 };
    p.text(rect.center(), Align2::CENTER_CENTER, letters, strong(size), tint);
}

// ---------------------------------------------------------------- chips ---

/// The tone of a chip: a status in its colour, or plain glass.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    Plain,
    Tide,
    Good,
    Warn,
    Bad,
}

impl Tone {
    pub fn colour(self) -> Color32 {
        match self {
            Self::Plain => TEXT_2,
            Self::Tide => TIDE,
            Self::Good => SIGNAL,
            Self::Warn => SODIUM,
            Self::Bad => ALERT,
        }
    }
}

/// A chip with a count: the figure in semibold, then its words, in a pill
/// of its tone; it brightens under the pointer.
pub fn stat_chip(ui: &mut Ui, figure: &str, words: &str, tone: Tone) -> Response {
    let fig = ui.painter().layout_no_wrap(figure.to_owned(), strong(FOOTNOTE), TEXT);
    let txt = ui.painter().layout_no_wrap(words.to_owned(), body(FOOTNOTE), TEXT_2);
    let dot = if tone == Tone::Plain { 0.0 } else { 14.0 };
    let gap = if figure.is_empty() { 0.0 } else { 5.0 };
    let size = vec2(fig.size().x + gap + txt.size().x + 24.0 + dot, 28.0);
    let (rect, response) = ui.allocate_exact_size(size, Sense::hover());
    let t = spring_to(ui.ctx(), response.id.with("g-stat-chip"), if response.hovered() { 1.0 } else { 0.0 }, HOVER);
    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        let tint = tone.colour();
        let (fill, rim) = if tone == Tone::Plain {
            (white((7.0 + 5.0 * t) as u8), white((9.0 + 8.0 * t) as u8))
        } else {
            (fade(tint, 0.10 + 0.06 * t), fade(tint, 0.22 + 0.12 * t))
        };
        p.rect_filled(rect, corner(pill(rect.height())), fill);
        p.rect_stroke(rect, corner(pill(rect.height())), Stroke::new(1.0, rim), StrokeKind::Inside);
        super::fx::chip(ui, p, &response, rect, t, tint);
        let mut x = rect.left() + 12.0;
        if dot > 0.0 {
            p.circle_filled(pos2(x + 3.5, rect.center().y), 3.5 + 0.5 * t, tint);
            x += dot;
        }
        let fw = fig.size().x;
        p.galley(pos2(x, rect.center().y - fig.size().y / 2.0), fig, TEXT);
        p.galley(pos2(x + fw + gap, rect.center().y - txt.size().y / 2.0), txt, mix(TEXT_2, TEXT, 0.4 * t));
    }
    response
}

/// A chip with a small icon before its words, in a pill of its tone: a
/// mod's Tested, what it needs, where it comes from.
pub fn icon_chip(ui: &mut Ui, icon: Option<Icon>, text: &str, tone: Tone) -> Response {
    let ink = if tone == Tone::Plain { TEXT_2 } else { TEXT };
    let galley = ui.painter().layout_no_wrap(super::sentence(text).into_owned(), strong(CAPTION), ink);
    let lead = if icon.is_some() { 15.0 } else { 0.0 };
    let size = vec2(galley.size().x + 20.0 + lead, 22.0);
    let (rect, response) = ui.allocate_exact_size(size, Sense::hover());
    let t = spring_to(ui.ctx(), response.id.with("g-icon-chip"), if response.hovered() { 1.0 } else { 0.0 }, HOVER);
    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        let tint = tone.colour();
        let (fill, rim) = if tone == Tone::Plain {
            (white((7.0 + 6.0 * t) as u8), white((8.0 + 8.0 * t) as u8))
        } else {
            (fade(tint, 0.12 + 0.06 * t), fade(tint, 0.26 + 0.12 * t))
        };
        p.rect_filled(rect, corner(pill(rect.height())), fill);
        p.rect_stroke(rect, corner(pill(rect.height())), Stroke::new(1.0, rim), StrokeKind::Inside);
        super::fx::chip(ui, p, &response, rect, t, tint);
        if let Some(icon) = icon {
            classic::paint_icon(p, icon, pos2(rect.left() + 15.0, rect.center().y), 11.0, if tone == Tone::Plain { TEXT_2 } else { tint });
        }
        p.galley(pos2(rect.left() + 10.0 + lead, rect.center().y - galley.size().y / 2.0), galley, mix(ink, TEXT, 0.3 * t));
    }
    response
}

// -------------------------------------------------------------- figures ---

/// One figure of a band: its caption, its value and unit, and under it the
/// change against another run in its verdict's colour (none: nothing).
pub struct Figure<'a> {
    pub caption: &'a str,
    pub value: String,
    pub unit: &'a str,
    pub change: Option<(String, Color32, &'a str)>,
}

/// Figures side by side in large Bahnschrift between thin rules, as Play's
/// Last run has them, at `size`. A change answers its hover with what it
/// means. One too wide for its figure's column leaves out its share ("(+3.9%)":
/// the hover has it): the band is never wider than the room it is given.
pub fn figure_band(ui: &mut Ui, figures: &[Figure], size: f32) {
    let n = figures.len().max(1);
    let width = ui.available_width();
    let gap = 32.0;
    let w = (width - gap * (n as f32 - 1.0)) / n as f32;
    let row = ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = gap;
        for f in figures {
            ui.vertical(|ui| {
                ui.set_width(w);
                ui.spacing_mut().item_spacing.y = 2.0;
                classic::readout(ui, w, f.caption, &f.value, f.unit, size);
                match &f.change {
                    Some((words, colour, tip)) => {
                        let font = strong(FOOTNOTE);
                        let measure = |s: &str| ui.painter().layout_no_wrap(s.to_owned(), font.clone(), *colour).size();
                        let whole = measure(words);
                        let short = words.split_once(" (").map_or(words.as_str(), |(first, _)| first);
                        let (said, sz) = if whole.x <= w { (words.as_str(), whole) } else { (short, measure(short)) };
                        let (rect, response) = ui.allocate_exact_size(vec2((sz.x + 6.0).min(w), sz.y + 2.0), Sense::hover());
                        classic::paint_figure(ui.painter(), rect.left_top(), Align2::LEFT_TOP, said, font, *colour);
                        if !tip.is_empty() {
                            response.on_hover_text(*tip);
                        } else if said.len() < words.len() {
                            response.on_hover_text(words);
                        }
                    }
                    None => ui.add_space(17.0),
                }
            });
        }
    });
    let rect = row.response.rect;
    for i in 1..n {
        let x = rect.left() + i as f32 * (w + gap) - gap / 2.0;
        ui.painter().rect_filled(
            Rect::from_min_max(pos2(x, rect.top() + 4.0), pos2(x + 1.0, rect.bottom() - 4.0)),
            0.0,
            SEPARATOR,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A fill of a cool cyan-blue (Tide's hue) at any opacity.
    fn tide_tinted(c: Color32) -> bool {
        let a = c.a();
        if a == 0 {
            return false;
        }
        let un = |v: u8| v as f32 * 255.0 / a as f32;
        let (r, g, b) = (un(c.r()), un(c.g()), un(c.b()));
        g > r + 60.0 && b > r + 60.0
    }

    #[test]
    fn an_empty_group_is_neutral_glass_with_no_tint() {
        // One accent in content: an empty group is quiet glass; only its
        // button carries the accent.
        let ctx = egui::Context::default();
        let empty = crate::ui::guideui::testing::frames(&ctx, 3, None, |ui| {
            empty_state(ui, Icon::Globe, "Nothing here yet", "A footnote.", Some(("Refresh", true, true)));
        });
        assert!(empty.says("Nothing here yet"));
        assert!(!empty.boxes.iter().any(|(_, fill)| tide_tinted(*fill)), "{:?}", empty.boxes);
    }

    #[test]
    fn a_band_of_figures_is_never_wider_than_its_room() {
        let change = |s: &str| Some((s.to_owned(), Color32::WHITE, ""));
        let figures = || {
            vec![
                Figure { caption: "Average", value: "87.6".into(), unit: "fps", change: change("+3.3 fps (+3.9%)") },
                Figure { caption: "1% low", value: "64.1".into(), unit: "fps", change: change("+1.3 fps (+2.1%)") },
                Figure { caption: "99th percentile", value: "15.40".into(), unit: "ms", change: change("-1.30 ms (-7.8%)") },
                Figure { caption: "On screen", value: "161".into(), unit: "fps", change: change("+9.0 fps (+5.9%)") },
                Figure { caption: "Played", value: "45 min".into(), unit: "", change: None },
            ]
        };
        let ctx = egui::Context::default();
        let band = |room: f32| {
            let mut took = 0.0;
            let seen = crate::ui::guideui::testing::frames(&ctx, 3, None, |ui| {
                let shown = ui.scope(|ui| {
                    ui.set_max_width(room);
                    figure_band(ui, &figures(), 24.0);
                });
                took = shown.response.rect.width();
            });
            // Digits are painted one by one: the share's bracket and the
            // change's sign tell which was said.
            (took, seen.says("("), seen.says("+"))
        };
        // Whatever the room, down to a narrow window's: never past it. The
        // shares are said where they fit, and only there.
        let mut said = Vec::new();
        for room in (520..=1200).step_by(20) {
            let (took, whole, short) = band(room as f32);
            assert!(took <= room as f32 + 0.5, "{took} in {room}");
            assert!(short, "the change itself is always said ({room})");
            said.push(whole);
        }
        assert!(!said[0] && said[said.len() - 1]);
        assert!(said.is_sorted(), "from one width on: {said:?}");
    }

    #[test]
    fn an_empty_groups_button_keeps_its_words_clear_of_it() {
        // A short button keeps the 180 px it always had.
        assert_eq!(empty_action_w(Some(100.0)), 180.0);
        // A wider one ("Play at Native (AA only)") gets its own width, its
        // padding and a gap, so a wrapped footnote never runs under it.
        assert_eq!(empty_action_w(Some(159.0)), 159.0 + 32.0 + 16.0);
        assert_eq!(empty_action_w(None), 0.0);
    }

    #[test]
    fn a_monogram_is_one_or_two_capitals() {
        assert_eq!(monogram("Kerosene"), "K");
        assert_eq!(monogram("GG Extras"), "GE");
        assert_eq!(monogram("Mission Skipper"), "MS");
        assert_eq!(monogram("nocrashcam"), "N");
        assert_eq!(monogram("free-camera mod plus"), "FC");
        assert_eq!(monogram("  "), "?");
        assert_eq!(monogram("é-clair"), "ÉC");
    }

    #[test]
    fn every_tone_has_its_colour() {
        assert_eq!(Tone::Good.colour(), SIGNAL);
        assert_eq!(Tone::Bad.colour(), ALERT);
        assert_eq!(Tone::Warn.colour(), SODIUM);
        assert_eq!(Tone::Tide.colour(), TIDE);
        assert_eq!(Tone::Plain.colour(), TEXT_2);
    }
}
