//! Glass's versions of the shared helpers in `ui::widgets`, with the same
//! signatures: `ui::widgets` hands each call here when the window is in
//! Glass, so every page gets them without a branch of its own. Every
//! control answers the pointer through `touch` (lift, rim, press) and moves
//! on the one spring.

use eframe::egui::{
    self, Align, Align2, Color32, FontId, Id, Label, Layout, Margin, Pos2, Rect, Response, RichText,
    Sense, Shape, Stroke, StrokeKind, Ui, UiBuilder, emath::TSTransform, pos2, text::LayoutJob,
    vec2,
};

use super::super::anim;
use super::super::theme::{self, Tween};
use super::super::widgets::{self as classic, Icon, Launch, NoticeTone};
use super::depth::{self, Tilt};
use super::fx;
use super::tokens::*;
use super::touch::{self, Touch};
use crate::config;
use crate::motion;

/// A value on the spring toward `target` (`classic::glide_with`).
pub(super) fn spring_to(ctx: &egui::Context, id: Id, target: f32, secs: f32) -> f32 {
    classic::glide_with(ctx, id, target, secs, motion::spring)
}

/// `rect` as drawn for `t`: raised by its hover, scaled by its press.
fn pressed(rect: Rect, t: &Touch) -> Rect {
    theme::scaled(rect, t.scale).translate(t.lift)
}

// ------------------------------------------------------------- feedback ---

/// The accent's ring round a control with the keyboard's focus: it grows
/// out to the control's radius plus 3 as the focus arrives.
pub fn focus_ring(ui: &Ui, response: &Response, rect: Rect, radius: f32) {
    // Tabbed to below or above the page's view: the page scrolls to it.
    super::super::qol::keep_in_view(ui, response, rect);
    let t = spring_to(
        ui.ctx(),
        response.id.with("g-focus-ring"),
        if response.has_focus() { 1.0 } else { 0.0 },
        HOVER,
    );
    if t > 0.01 {
        let out = R_FOCUS_OUT * t;
        ui.painter().rect_stroke(
            rect.expand(out),
            corner(radius + out),
            Stroke::new(2.0, fade(accent(), t)),
            StrokeKind::Outside,
        );
    }
}

/// The ring round the text field being typed in, which egui draws itself:
/// found by the keyboard's focus once a frame, and grown in the same way.
pub fn text_focus(ctx: &egui::Context) {
    let focused = ctx.memory(|m| m.focused());
    let id = Id::unique("g-text-focus");
    let target = focused.filter(|_| ctx.egui_wants_keyboard_input());
    let rect = target.and_then(|f| ctx.read_response(f)).map(|r| r.rect);
    let t = spring_to(ctx, id, if rect.is_some() { 1.0 } else { 0.0 }, HOVER);
    if let Some(r) = rect {
        ctx.data_mut(|d| d.insert_temp(id.with("rect"), r));
    }
    let Some(r) = ctx.data(|d| d.get_temp::<Rect>(id.with("rect"))) else { return };
    if t > 0.01 {
        let p = ctx.layer_painter(egui::LayerId::new(egui::Order::Foreground, id));
        let out = R_FOCUS_OUT * t;
        p.rect_stroke(r.expand(out), corner(R_CONTROL + out), Stroke::new(2.0, fade(accent(), t * 0.9)), StrokeKind::Outside);
    }
}

// ----------------------------------------------------------------- type ---

/// A label that was spaced capitals in Classic: sentence case in the text
/// face, a little larger, no tracking.
pub fn label_job(text: &str, font: FontId, colour: Color32) -> LayoutJob {
    let mut job = LayoutJob::default();
    job.append(
        &super::sentence(text),
        0.0,
        egui::TextFormat {
            font_id: strong(super::label_size(font.size)),
            color: colour,
            ..Default::default()
        },
    );
    job
}

// ------------------------------------------------------------- controls ---

/// An iOS switch: Signal green when on, a white thumb that slides on the
/// spring, grows 2 px under the pointer and stretches while pressed. As it
/// travels the thumb squashes and stretches and the green runs in behind
/// it like a wave (`fx`). Nothing flies out of it.
pub fn toggle(ui: &mut Ui, on: &mut bool) -> Response {
    let (rect, mut response) = ui.allocate_exact_size(vec2(51.0, 31.0), Sense::click());
    if response.clicked() {
        *on = !*on;
        response.mark_changed();
    }
    let ctx = ui.ctx().clone();
    // A click moves the knob from the next frame, once the page has kept
    // it: a switch whose page takes the click back (Potato mode asks
    // first) stays where it is instead of flashing green.
    let seen = response.id.with("g-seen");
    let last = ctx.data_mut(|d| {
        let last = d.get_temp::<bool>(seen).unwrap_or(*on);
        d.insert_temp(seen, *on);
        last
    });
    let to = if response.changed() { last } else { *on };
    if response.changed() {
        ctx.request_repaint();
    }
    let (knob, speed) = fx::travel(&ctx, response.id.with("g-knob"), if to { 1.0 } else { 0.0 });
    // The green chases the thumb: behind it on the way on, ahead of it on
    // the way off, so the wave shows beside it.
    let k = knob.clamp(0.0, 1.0);
    let lit = if to { k.powf(1.7) } else { k.powf(0.6) };
    let t = touch::touch(ui, &response, true, 1.0);
    let reduced = anim::reduced(&ctx);
    let r = rect.translate(t.lift);
    let d = 27.0 + 2.0 * t.hover * (1.0 - t.press);
    let stretch = if reduced { 0.0 } else { 6.0 * t.press };
    let inset = (r.height() - d) / 2.0;
    let travel = r.width() - 2.0 * inset - d - stretch;
    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        let radius = pill(r.height());
        let mut shapes = Vec::with_capacity(12);
        fx::halo(&mut shapes, r, radius, SIGNAL, lit);
        shapes.push(Shape::rect_filled(r, corner(radius), white(16 + (6.0 * t.light()) as u8)));
        shapes.push(Shape::mesh(fx::wave(r, lit, speed, SIGNAL)));
        depth::surface_shapes(&mut shapes, r, radius, 0.0, Color32::TRANSPARENT, Tilt::NONE);
        shapes.push(Shape::mesh(fx::over(r, radius, t.hover, &t.fx, SIGNAL, 1.0)));
        // The thumb, stretched along its travel by its speed and squashed
        // against the end it lands on.
        let (sx, sy) = if reduced {
            (1.0, 1.0)
        } else {
            let ((a, b), (c, e)) = (fx::stretch(speed * travel), fx::impact(knob));
            (a * c, b * e)
        };
        let room = r.shrink(1.0);
        let centre = pos2(r.left() + inset + (d + stretch) / 2.0 + travel * knob, r.center().y);
        let thumb = Rect::from_center_size(centre, vec2((d + stretch) * sx, (d * sy).min(room.height())));
        let thumb = thumb.translate(vec2((room.left() - thumb.left()).max(0.0) + (room.right() - thumb.right()).min(0.0), 0.0));
        shapes.push(Shape::mesh(fx::ball_shadow(thumb, t.hover * (1.0 - t.press))));
        shapes.push(Shape::rect_filled(thumb, corner(pill(thumb.height())), Color32::WHITE));
        shapes.push(Shape::mesh(fx::ball(thumb)));
        p.add(Shape::Vec(shapes));
    }
    focus_ring(ui, &response, rect, pill(rect.height()));
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// An iOS segmented control: a glass track, a lighter thumb with a thin rim
/// of the accent that slides to the pick (its front edge leading, settling
/// on it), and a tint and a light on the segment under the pointer.
pub fn segmented(ui: &mut Ui, id: &str, value: &mut String, options: &[(&str, &str, Option<Icon>)]) -> Response {
    let font = strong(13.5);
    let pad = 16.0;
    let mut total = 4.0;
    let mut widths = [0.0f32; 16];
    for (i, (_, words, _)) in options.iter().enumerate().take(16) {
        let w = ui.painter().layout_no_wrap((*words).to_owned(), font.clone(), TEXT).size().x + pad * 2.0;
        widths[i] = w;
        total += w;
    }
    let (rect, mut response) = ui.allocate_exact_size(vec2(total, 32.0), Sense::hover());
    let ctx = ui.ctx().clone();
    let p = ui.painter().clone();
    p.rect_filled(rect, corner(9.0), white(8));
    let base = Id::unique(("g-segmented", id));
    let slot = |i: usize| {
        let x = rect.left() + 2.0 + widths[..i].iter().sum::<f32>();
        Rect::from_min_size(pos2(x, rect.top() + 2.0), vec2(widths[i], rect.height() - 4.0))
    };
    // The pick is taken first, so the thumb starts for it in the frame of
    // the click.
    let hits: [Option<Response>; 16] = std::array::from_fn(|i| {
        options.get(i).map(|_| ui.interact(slot(i), base.with(i), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand))
    });
    for (i, (v, _, _)) in options.iter().enumerate().take(16) {
        if hits[i].as_ref().is_some_and(|r| r.clicked() && value.as_str() != *v) {
            *value = (*v).to_owned();
            response.mark_changed();
        }
    }
    let picked = options.iter().position(|o| o.0 == value.as_str());
    let mut span = None;
    if let Some(i) = picked {
        let s = slot(i);
        let (l, r) = fx::glide(&ctx, base.with("g-glide"), s.left(), s.right());
        let thumb = Rect::from_x_y_ranges(l..=r, s.y_range()).shrink2(vec2(0.0, fx::squash(r - l, s.width()) / 2.0));
        let lit = fx::Lit { radius: 7.0, level: 1.0, fill: Color32::from_rgb(0x4A, 0x45, 0x63), tint: accent(), glow: 0.0, hover: 0.0 };
        fx::surface(&p, thumb, lit, &fx::Live::NONE);
        p.rect_stroke(thumb, corner(7.0), Stroke::new(1.0, fade(accent(), 0.55)), StrokeKind::Inside);
        span = Some((l, r));
    }
    for (i, (_, words, _)) in options.iter().enumerate().take(16) {
        let s = slot(i);
        let Some(r) = &hits[i] else { continue };
        let on = picked == Some(i);
        let t = touch::touch(ui, r, !on, 0.0);
        let face = pressed(s, &t);
        if t.hover > 0.01 && !on {
            p.rect_filled(face, corner(7.0), white((6.0 * t.hover) as u8));
        }
        fx::spot(&p, face, 7.0, &t.fx, Color32::WHITE);
        // The words brighten as the thumb comes over them.
        let under = span.map_or(0.0, |(l, r)| ((r.min(s.right()) - l.max(s.left())) / s.width()).clamp(0.0, 1.0));
        let colour = mix(mix(TEXT_2, TEXT, t.hover), TEXT, under);
        p.text(face.center(), Align2::CENTER_CENTER, *words, font.clone(), colour);
        focus_ring(ui, r, s, 7.0);
    }
    response
}

/// A drop-down's chevron, turning over as the list opens (on the spring).
pub fn chevron_icon(id: Id) -> impl FnOnce(&Ui, Rect, &egui::style::WidgetVisuals, bool) + 'static {
    move |ui, rect, visuals, open| {
        let t = spring_to(ui.ctx(), id.with("g-chevron"), if open { 1.0 } else { 0.0 }, STATE);
        let c = rect.center();
        let w = rect.width().min(9.0) / 2.0;
        let a = t * std::f32::consts::PI;
        let (sin, cos) = a.sin_cos();
        let rot = |v: egui::Vec2| c + vec2(v.x * cos - v.y * sin, v.x * sin + v.y * cos);
        ui.painter().line(
            vec![rot(vec2(-w, -w * 0.5)), rot(vec2(0.0, w * 0.5)), rot(vec2(w, -w * 0.5))],
            Stroke::new(1.6, mix(visuals.fg_stroke.color, accent(), t)),
        );
    }
}

/// A drop-down: a lit glass field whose list opens as a floating glass
/// menu, scaling in from the field on the spring, a check drawing itself
/// in by the value picked. The field is drawn here, not by egui, so it can
/// rise under the pointer with its words and chevron; a new value rolls
/// in.
pub fn combo(ui: &mut Ui, id: &str, value: &mut String, choices: &[(&str, &str)], width: f32) -> Response {
    let before = value.clone();
    let open = Id::unique(("g-combo-open", id));
    let mut layer = None;
    let fill = ui.visuals().widgets.inactive.bg_fill;
    let icon_at = open.with("g-icon");
    // egui's own frame and words are kept clear; the field is painted below.
    let style = ui.style().clone();
    let w = &mut ui.visuals_mut().widgets;
    for v in [&mut w.inactive, &mut w.hovered, &mut w.active, &mut w.open] {
        clear_frame(v);
    }
    let check = open.with("g-check");
    let shown = config::label(choices, value);
    let inner = egui::ComboBox::from_id_salt(id)
        .width(width)
        .height(360.0)
        .selected_text(RichText::new(shown.as_str()).color(Color32::TRANSPARENT))
        .icon(move |ui, rect, _, _| {
            ui.ctx().data_mut(|d| d.insert_temp(icon_at, rect));
        })
        .show_ui(ui, |ui| super::super::padnav::follows(ui, |ui| {
            layer = Some(ui.layer_id());
            let drawn = fx::drawn_in(ui.ctx(), check, true, STATE);
            for (v, words) in choices {
                let r = ui.selectable_value(value, (*v).to_owned(), *words);
                if value.as_str() == *v {
                    let words_w = ui.painter().layout_no_wrap((*words).to_owned(), egui::TextStyle::Body.resolve(ui.style()), TEXT).size().x;
                    if r.rect.width() - words_w - 2.0 * ui.spacing().button_padding.x >= 22.0 {
                        let c = pos2(r.rect.right() - 14.0, r.rect.center().y);
                        fx::tick(ui.painter(), fx::check_mark(c, 10.0), drawn, Stroke::new(1.8, accent()));
                    }
                }
            }
        }));
    ui.set_style(style);
    let mut r = inner.response;
    let ctx = ui.ctx().clone();
    if inner.inner.is_none() {
        fx::drawn_in(&ctx, check, false, STATE);
    }
    let t = spring_to(&ctx, open.with("t"), if inner.inner.is_some() { 1.0 } else { 0.0 }, STATE);
    if inner.inner.is_none() {
        // Closed: the next opening starts from the field again.
        ctx.data_mut(|d| d.remove::<Tween>(open.with("t")));
    } else if let Some(layer) = layer
        && t < 1.0
        && !anim::reduced(&ctx)
    {
        let anchor = r.rect.center_bottom();
        let s = motion::lerp(0.92, 1.0, t);
        let to = TSTransform::from_translation(anchor.to_vec2())
            * TSTransform::from_scaling(s)
            * TSTransform::from_translation(-anchor.to_vec2());
        ctx.transform_layer_shapes(layer, to);
    }
    let opened = spring_to(&ctx, open.with("g-glow"), if inner.inner.is_some() { 1.0 } else { 0.0 }, STATE);
    // Under the pointer the field rises, its rim brightens and a soft light
    // comes up inside it and follows the pointer, as every other control's
    // does; open, its rim takes the accent.
    let t = touch::touch(ui, &r, true, 1.0);
    let field = pressed(r.rect, &t);
    let font = egui::TextStyle::Body.resolve(ui.style());
    let pad = ui.spacing().button_padding;
    let words = if *value != before { config::label(choices, value) } else { shown };
    if ui.is_rect_visible(r.rect) {
        let p = ui.painter();
        let lit = fx::Lit { radius: R_CONTROL, level: t.level, fill, tint: Color32::WHITE, glow: 0.0, hover: t.light() };
        fx::surface(p, field, lit, &t.fx);
        let rim = white((10.0 + 14.0 * t.hover) as u8);
        p.rect_stroke(field, corner(R_CONTROL), Stroke::new(1.0, mix(rim, fade(accent(), 0.7), opened)), StrokeKind::Inside);
        let icon = ctx.data(|d| d.get_temp::<Rect>(icon_at)).unwrap_or_else(|| {
            let w = ui.spacing().icon_width;
            Rect::from_center_size(pos2(r.rect.right() - pad.x - w / 2.0, r.rect.center().y), vec2(w, w))
        });
        let icon = Rect::from_center_size(field.center() + (icon.center() - r.rect.center()) * t.scale, icon.size());
        let text = Rect::from_min_max(
            pos2(field.left() + pad.x, field.top()),
            pos2(icon.left() - ui.spacing().icon_spacing, field.bottom()),
        );
        fx::rolled(p, text, field, &words, fx::roll(&ctx, open, &words), font, TEXT);
        chevron_icon(open)(ui, icon, &ui.visuals().widgets.inactive, inner.inner.is_some());
    }
    if *value != before {
        r.mark_changed();
    }
    focus_ring(ui, &r, r.rect, R_CONTROL);
    r
}

/// A frame egui would draw, made clear (the field is drawn by hand).
fn clear_frame(w: &mut egui::style::WidgetVisuals) {
    w.bg_fill = Color32::TRANSPARENT;
    w.weak_bg_fill = Color32::TRANSPARENT;
    w.bg_stroke = Stroke::NONE;
}

/// The light over a drop-down egui draws itself (the performance profile,
/// the run to compare with): the light from above, the lip, the spotlight
/// and a sheen as the pointer comes in, a ripple when pressed.
pub fn field_light(ui: &Ui, response: &Response) {
    let ctx = ui.ctx();
    let hover = spring_to(ctx, response.id.with("g-field"), if response.hovered() { 1.0 } else { 0.0 }, HOVER);
    let live = fx::track(ui, response.id.with("g-field-fx"), response, true, hover, 1.0);
    if ui.is_rect_visible(response.rect) {
        ui.painter().add(Shape::mesh(fx::over(response.rect, R_CONTROL, hover, &live, Color32::WHITE, 1.0)));
    }
}

/// A line with a chevron that opens what is under it: the chevron turns
/// and nudges 2 px under the pointer. Whether it is open.
pub fn disclosure(ui: &mut Ui, id: Id, text: &str) -> bool {
    let mut open = ui.ctx().data(|d| d.get_temp::<bool>(id)).unwrap_or(false);
    let galley = ui.painter().layout_no_wrap(text.to_owned(), strong(14.0), TEXT_2);
    let (rect, response) = ui.allocate_exact_size(vec2(galley.size().x + 24.0, 28.0), Sense::click());
    if response.clicked() {
        open = !open;
        ui.ctx().data_mut(|d| d.insert_temp(id, open));
    }
    let turn = spring_to(ui.ctx(), id.with("g-turn"), if open { 1.0 } else { 0.0 }, STATE);
    let t = touch::touch(ui, &response, true, 0.0);
    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        if t.hover > 0.01 {
            p.rect_filled(rect.expand2(vec2(6.0, 0.0)), corner(R_CONTROL), white((5.0 * t.hover) as u8));
        }
        let ink = mix(TEXT_2, TEXT, t.hover);
        let a = turn * std::f32::consts::FRAC_PI_2;
        let (sin, cos) = a.sin_cos();
        let nudge = if anim::reduced(ui.ctx()) { 0.0 } else { 2.0 * t.hover };
        let c = pos2(rect.left() + 6.0 + nudge, rect.center().y);
        let points = [vec2(-2.5, -4.5), vec2(2.5, 0.0), vec2(-2.5, 4.5)]
            .map(|v| c + vec2(v.x * cos - v.y * sin, v.x * sin + v.y * cos));
        p.line(points.to_vec(), Stroke::new(1.6, mix(ink, accent(), turn)));
        p.galley_with_override_text_color(pos2(rect.left() + 20.0, rect.center().y - galley.size().y / 2.0), galley, ink);
    }
    focus_ring(ui, &response, rect, R_CONTROL);
    response.on_hover_cursor(egui::CursorIcon::PointingHand);
    open
}

// ----------------------------------------------------------------- rows ---

/// A row of a grouped list that answers the pointer: a soft highlight
/// comes up behind it, reaching the group's edges.
pub fn hover_row<R>(ui: &mut Ui, salt: impl std::hash::Hash + std::fmt::Debug, add: impl FnOnce(&mut Ui) -> R) -> R {
    let wash = ui.painter().add(Shape::Noop);
    let inner = ui.scope(add);
    let rect = inner.response.rect.expand2(vec2(GROUP_PAD - 6.0, dense(6.0, 3.0)));
    let over = ui.rect_contains_pointer(rect) && ui.is_enabled();
    let id = ui.make_persistent_id(("g-row", salt));
    let t = spring_to(ui.ctx(), id, if over { 1.0 } else { 0.0 }, HOVER);
    if t > 0.01 {
        ui.painter().set(wash, fx::row_wash(rect, t));
    }
    inner.inner
}

/// A setting in a grouped list: its title and a one-line footnote on the
/// left (each cut to its line, whole on hover), its control on the right.
/// Every row with a footnote stands as tall as the next. An option with
/// guidance (`guideui`) shows its sign for this PC while the pointer rests
/// on its title.
pub fn setting(ui: &mut Ui, title: &str, about: &str, control: impl FnOnce(&mut Ui)) {
    // With the workbench's panel on show, the panel tells it (`bench`).
    let guidance = if super::bench::panel_on(ui.ctx()) { None } else { super::super::guideui::find(ui.ctx(), title) };
    let from = ui.cursor().min;
    let wide = ui.available_width();
    hover_row(ui, title, |ui| {
        anim::entering(ui, |ui, _| {
            let width = ui.available_width();
            let lead = super::rows::SETTING_LEAD;
            // The control's room: a share of the row, or what the control
            // took last frame when it is wider (a six-way picker). When
            // that leaves the words too little, it goes under them.
            // A row whose control drew nothing last frame (a line of
            // facts) gives its words the whole row.
            let usual = (width * 0.38).clamp(150.0, 300.0);
            let need_id = ui.make_persistent_id(("g-setting-control", title));
            let need = ui.ctx().data(|d| d.get_temp::<f32>(need_id)).unwrap_or(0.0);
            let control_w = control_room(usual, need);
            // A small control (a switch, a short note) still gets the usual
            // room, drawn at its right edge; the words run up to what it
            // took last frame rather than stopping a dropdown's width short.
            let narrow_id = need_id.with("narrow");
            let narrow = ui.ctx().data(|d| d.get_temp::<f32>(narrow_id)).unwrap_or(0.0);
            let beside = words_room(control_w, narrow);
            let under = beside > width - lead - SETTING_WORDS_MIN - 24.0;
            let words_w = if under || control_w == 0.0 { width - lead } else { width - lead - beside - 24.0 };
            super::rows::set_inset(ui.ctx(), lead);
            // The words first, from the top; then the control, centred on
            // them at the right (or under them).
            let top = ui.cursor().min;
            let words = ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = 0.0;
                ui.set_min_height(dense(ROW_MIN_H, 36.0) - 12.0);
                ui.add_space(lead);
                ui.allocate_ui_with_layout(vec2(words_w, 0.0), Layout::top_down(Align::Min), |ui| {
                    ui.spacing_mut().item_spacing.y = 2.0;
                    ui.spacing_mut().interact_size.y = 18.0;
                    let name = ui.add(Label::new(RichText::new(title).font(body(BODY)).color(TEXT)).truncate());
                    if let Some(g) = &guidance {
                        name.on_hover_ui(|ui| super::super::guideui::hover(ui, g));
                    }
                    if !about.is_empty() {
                        ui.add(Label::new(RichText::new(about).font(body(FOOTNOTE)).color(TEXT_2)).truncate());
                    }
                });
            });
            let h = words.response.rect.height().max(dense(ROW_MIN_H, 36.0) - 12.0);
            let (at, layout) = if under {
                let y = top.y + h + 6.0;
                (Rect::from_min_max(pos2(top.x + lead, y), pos2(top.x + width, y + 32.0)), Layout::left_to_right(Align::Center))
            } else {
                (Rect::from_min_max(pos2(top.x + width - control_w, top.y), pos2(top.x + width, top.y + h)), Layout::right_to_left(Align::Center))
            };
            let shown = ui.scope_builder(egui::UiBuilder::new().max_rect(at).layout(layout), control);
            // Only a control wider than the usual room is kept: one that
            // fills the room it is given never asks for more.
            let took = shown.response.rect.width();
            let keep = control_kept(took, usual);
            if (keep - need).abs() > 0.5 {
                ui.ctx().data_mut(|d| d.insert_temp(need_id, keep));
                ui.ctx().request_repaint();
            }
            // Measured under the words too: a switch put there for want of
            // room comes back beside them once its own width is known.
            let small = narrow_kept(took, control_w);
            if (small - narrow).abs() > 0.5 {
                ui.ctx().data_mut(|d| d.insert_temp(narrow_id, small));
                ui.ctx().request_repaint();
            }
        })
    });
    super::bench::option(ui, title, about, Rect::from_min_size(from, vec2(wide, ui.cursor().top() - from.y)));
}

/// The room an option row keeps at its right for its control: the usual
/// share, what a wider control took last frame (`need`), or none where the
/// control drew nothing (`need` below zero, [`control_kept`]).
fn control_room(usual: f32, need: f32) -> f32 {
    if need < 0.0 { 0.0 } else { usual.max(need) }
}

/// The room an option row's words leave at their right: what a small
/// control took last frame (`narrow`, [`narrow_kept`]), else the control's
/// whole room. A control that fills its room never counts as small, so a
/// row whose switch turns into a dropdown gets its room back next frame.
fn words_room(control_w: f32, narrow: f32) -> f32 {
    if narrow > 0.5 && narrow < control_w { narrow } else { control_w }
}

/// What an option row remembers of a control that `took` less than its
/// `room`: that width (at least a switch's), or 0 when it filled the room
/// or drew nothing.
fn narrow_kept(took: f32, room: f32) -> f32 {
    if took > 0.5 && took < room - 0.5 { took.max(NARROW_MIN) } else { 0.0 }
}

/// The least room kept for a small control, so a note of a word or two
/// does not crowd the words.
const NARROW_MIN: f32 = 56.0;

/// What an option row remembers of the width its control `took`: that
/// width when wider than the usual room, -1 when it drew nothing, else 0.
fn control_kept(took: f32, usual: f32) -> f32 {
    if took > usual + 0.5 {
        took
    } else if took < 0.5 {
        -1.0
    } else {
        0.0
    }
}

/// A hairline between rows, inset from the left and running to the
/// group's right edge.
pub fn divider(ui: &mut Ui) {
    ui.add_space(dense(5.0, 1.0));
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 1.0), Sense::hover());
    let t = anim::enter(ui.ctx());
    let inset = super::rows::inset(ui.ctx());
    theme::rule(ui.painter(), rect.left() + inset, rect.right() + GROUP_PAD, rect.top(), t, SEPARATOR);
    ui.add_space(dense(5.0, 1.0));
}

/// A section: its name in sentence case in secondary text, what
/// `trailing` puts beside it, and `add` in a grouped inset list.
pub fn card_with(ui: &mut Ui, title: &str, trailing: impl FnOnce(&mut Ui), add: impl FnOnce(&mut Ui)) {
    super::play::land(ui, title);
    anim::entering(ui, |ui, _| {
        section_head(ui, title, subtitle(title), trailing);
        group(ui, add);
    });
    ui.add_space(SECTION_GAP);
}

/// The space between one section and the next.
pub const SECTION_GAP: f32 = 32.0;
/// How far a group's footnote starts in, under the group's text.
pub const GROUP_FOOT_INSET: f32 = GROUP_PAD;
/// The least room an option row leaves its words beside its control; with
/// less, the control goes under them.
const SETTING_WORDS_MIN: f32 = 220.0;

/// A section's head: its title (17 semibold), `sub` under it in secondary
/// text when a page gives one (one line, cut), and `trailing` at the right.
pub fn section_head(ui: &mut Ui, title: &str, sub: &str, trailing: impl FnOnce(&mut Ui)) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 10.0;
        ui.add_space(2.0);
        // The title alone is painted once its controls are laid out, on
        // their middle: they are taller than the row starts as.
        let alone = sub.is_empty().then(|| {
            let words = super::sentence(title);
            let galley = ui.painter().layout_no_wrap(words.to_string(), strong(HEADLINE), TEXT);
            let (rect, response) = ui.allocate_exact_size(galley.size(), Sense::hover());
            response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, words.to_string()));
            (ui.painter().add(Shape::Noop), galley, rect)
        });
        if alone.is_none() {
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 1.0;
                ui.label(RichText::new(super::sentence(title)).font(strong(HEADLINE)).color(TEXT));
                ui.add(Label::new(RichText::new(sub).font(body(FOOTNOTE)).color(TEXT_2)).truncate());
            });
        }
        let controls = ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            let before = ui.next_widget_position();
            trailing(ui);
            (ui.next_widget_position() != before).then(|| ui.min_rect().center().y)
        });
        if let Some((slot, galley, rect)) = alone {
            let middle = controls.inner.unwrap_or(rect.center().y);
            let at = pos2(rect.left(), middle - galley.size().y / 2.0);
            ui.painter().set(slot, egui::epaint::TextShape::new(at, galley, TEXT));
        }
    });
    ui.add_space(6.0);
}

/// A section's subtitle, by its title: none. A section is its title and
/// its rows; what a row does is said on the row. Kept for the pages that
/// still ask for one.
pub fn subtitle(_title: &str) -> &'static str {
    ""
}

/// A grouped inset list round what `add` puts in: glass at level 1, the
/// list's radius, its inner margin.
pub fn group<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    super::rows::set_inset(ui.ctx(), 0.0);
    let bg = ui.painter().add(Shape::Noop);
    let inner = egui::Frame::new()
        .inner_margin(Margin::symmetric(GROUP_PAD as i8, dense(12.0, 6.0) as i8))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing = vec2(8.0, dense(8.0, 4.0));
            add(ui)
        });
    let rect = inner.response.rect;
    let mut shapes = Vec::with_capacity(5);
    depth::surface_shapes(&mut shapes, rect, R_GROUP, 1.0, GLASS, Tilt::NONE);
    ui.painter().set(bg, Shape::Vec(shapes));
    inner.inner
}

// --------------------------------------------------------- small things ---

/// A tag: a pill of glass, with a dot in `colour` when it is a status; it
/// brightens under the pointer.
pub fn chip(ui: &mut Ui, text: &str, colour: Color32, status: bool) -> Response {
    let ink = if status { TEXT } else { TEXT_2 };
    let galley = ui.painter().layout_no_wrap(super::sentence(text).into_owned(), strong(CAPTION), ink);
    let dot = if status { 14.0 } else { 0.0 };
    let size = vec2(galley.size().x + 20.0 + dot, 22.0);
    let (rect, response) = ui.allocate_exact_size(size, Sense::hover());
    let t = spring_to(ui.ctx(), response.id.with("g-chip"), if response.hovered() { 1.0 } else { 0.0 }, HOVER);
    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        let tint = super::tokens::recolour(colour);
        let (fill, rim) = if status {
            (fade(tint, 0.12 + 0.06 * t), fade(tint, 0.24 + 0.12 * t))
        } else {
            (white((8.0 + 6.0 * t) as u8), white((8.0 + 8.0 * t) as u8))
        };
        p.rect_filled(rect, corner(pill(rect.height())), fill);
        p.rect_stroke(rect, corner(pill(rect.height())), Stroke::new(1.0, rim), StrokeKind::Inside);
        fx::chip(ui, p, &response, rect, t, tint);
        if status {
            let c = pos2(rect.left() + 12.0, rect.center().y);
            p.circle_filled(c, 3.5 + 0.5 * t, theme::lerp_colour(super::tokens::recolour(colour), Color32::WHITE, 0.15 * t));
        }
        p.galley(pos2(rect.left() + 10.0 + dot, rect.center().y - galley.size().y / 2.0), galley, ink);
    }
    response
}

/// A key on a keyboard.
pub fn keycap(ui: &mut Ui, key: &str) {
    let galley = ui.painter().layout_no_wrap(key.to_owned(), strong(CAPTION), TEXT);
    let w = (galley.size().x + 14.0).max(26.0);
    let (rect, _) = ui.allocate_exact_size(vec2(w, 24.0), Sense::hover());
    let p = ui.painter();
    depth::surface(p, rect, 6.0, 1.0, white(10), Tilt::NONE);
    p.add(Shape::mesh(fx::gloss(rect, 6.0, 0.0)));
    p.galley(rect.center() - galley.size() / 2.0, galley, TEXT);
}

/// A note set apart: a quiet glass panel with the text, its colour only in
/// a 2 px rule down its left edge.
pub fn callout(ui: &mut Ui, colour: Color32, text: &str) {
    let id = ui.scope_id().with(("g-callout", text));
    let t = anim::reveal(ui.ctx(), id, motion::MOVE);
    let tint = super::tokens::recolour(colour);
    ui.scope(|ui| {
        ui.multiply_opacity(t);
        let frame = egui::Frame::new()
            .fill(GLASS_HI)
            .corner_radius(corner(R_CONTROL))
            .inner_margin(Margin { left: 16, right: 14, top: 10, bottom: 10 })
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.add(Label::new(RichText::new(text).font(body(FOOTNOTE + 0.5)).color(TEXT)).wrap());
            });
        let r = frame.response.rect;
        // The rule keeps inside the rounded corners.
        let rule = Rect::from_min_max(pos2(r.left(), r.top() + R_CONTROL / 2.0), pos2(r.left() + 2.0, r.bottom() - R_CONTROL / 2.0));
        ui.painter().rect_filled(rule, corner(1.0), tint);
    });
    ui.add_space(4.0);
}

// ---------------------------------------------------------------- tiles ---

/// How a tile leans toward the pointer: its tilt this frame, eased on the
/// spring as the pointer comes and goes (none with motion reduced), and
/// where the light is.
pub fn tilt(ui: &Ui, response: &Response, rect: Rect) -> (Tilt, Pos2) {
    let ctx = ui.ctx();
    if anim::reduced(ctx) {
        return (Tilt::NONE, rect.center());
    }
    let over = response.hovered();
    let pointer = ctx.pointer_hover_pos().filter(|_| over);
    let lean = depth::lean(rect, pointer);
    let id = response.id;
    let amount = spring_to(ctx, id.with("g-tilt"), if over { 1.0 } else { 0.0 }, HOVER);
    let x = spring_to(ctx, id.with("g-lean-x"), lean.x, HOVER);
    let y = spring_to(ctx, id.with("g-lean-y"), lean.y, HOVER);
    let at = pos2(
        rect.center().x + x * rect.width() / 2.0,
        rect.center().y + y * rect.height() / 2.0,
    );
    (Tilt::new(vec2(x, y), amount), at)
}

/// A figure on a glass tile that tilts toward the pointer: its caption in
/// secondary text over the figure in tabular digits.
pub fn stat(ui: &mut Ui, width: f32, icon: Icon, tint: Color32, value: &str, caption: &str) {
    let (rect, response) = ui.allocate_exact_size(vec2(width, 96.0), Sense::hover());
    let shown = anim::figure(ui.ctx(), response.id.with("figure"), value);
    let (tilt, at) = tilt(ui, &response, rect);
    let lift = spring_to(ui.ctx(), response.id.with("g-lift"), if response.hovered() { 1.0 } else { 0.0 }, HOVER);
    if !ui.is_rect_visible(rect) {
        return;
    }
    let p = ui.painter();
    depth::surface(p, rect, R_GROUP, 1.0 + lift, mix(GLASS, GLASS_HI, lift), tilt);
    depth::shine(p, rect, R_GROUP, at, tilt);
    let o = rect.min + tilt.content;
    let clip = p.with_clip_rect(rect.intersect(ui.clip_rect()));
    icon_tile(&clip, Rect::from_min_size(o + vec2(16.0, 16.0), vec2(28.0, 28.0)), icon, recolour(tint));
    let mut job = label_job(caption, strong(FOOTNOTE), TEXT_2);
    job.wrap = egui::text::TextWrapping::truncate_at_width(width - 68.0);
    let g = clip.layout_job(job);
    clip.galley(o + vec2(54.0, 30.0 - g.size().y / 2.0), g, TEXT_2);
    let (number, unit) = classic::split_unit(&shown);
    classic::paint_reading(&clip, o + vec2(15.0, 52.0), number, unit, 26.0, TEXT);
}

// --------------------------------------------------------------- notice ---

fn over_scene_id() -> Id {
    Id::unique("g-over-scene")
}

/// What is drawn next stands over a scene (the Play page's), not the
/// page's shade: the notices put dark glass under them.
pub fn set_over_scene(ctx: &egui::Context, on: bool) {
    ctx.data_mut(|d| d.insert_temp(over_scene_id(), on));
}

pub fn over_scene(ctx: &egui::Context) -> bool {
    ctx.data(|d| d.get_temp(over_scene_id())).unwrap_or(false)
}

/// `top` laid over `under` (both premultiplied): one colour.
pub fn on_top(top: Color32, under: Color32) -> Color32 {
    let k = 1.0 - f32::from(top.a()) / 255.0;
    let add = |t: u8, u: u8| (f32::from(t) + f32::from(u) * k).round().min(255.0) as u8;
    Color32::from_rgba_premultiplied(add(top.r(), under.r()), add(top.g(), under.g()), add(top.b(), under.b()), add(top.a(), under.a()))
}

/// A notice across the page: a glass panel with a dot in its tone, its tag
/// and title, and what `add` puts under them; it unfolds to its height the
/// first time it shows.
pub fn notice_with(ui: &mut Ui, id: &str, tone: NoticeTone, tag: &str, title: &str, add: impl FnOnce(&mut Ui)) {
    let ctx = ui.ctx().clone();
    let id = Id::unique(("notice", id));
    let now = anim::now(&ctx);
    let fresh = anim::shown_since(&ctx, id) >= now;
    let (height_id, grow_id) = (id.with("g-height"), id.with("g-grow"));
    if fresh {
        ctx.data_mut(|d| {
            d.remove::<f32>(height_id);
            d.remove::<Tween>(grow_id);
        });
    }
    let measured: f32 = ctx.data(|d| d.get_temp(height_id)).unwrap_or(0.0);
    let shown_h = spring_to(&ctx, grow_id, measured, STATE);
    let fade_in = if measured > 0.0 { (shown_h / measured).clamp(0.0, 1.0) } else { 0.0 };
    let width = ui.available_width();
    // Room for the shadow under it.
    let (outer, _) = ui.allocate_exact_size(vec2(width, shown_h.max(0.0)), Sense::hover());
    let mut child = ui.new_child(
        UiBuilder::new()
            .max_rect(Rect::from_min_size(outer.min, vec2(width, 4000.0)))
            .layout(Layout::top_down(Align::Min)),
    );
    child.set_clip_rect(outer.expand2(vec2(40.0, 30.0)).intersect(ui.clip_rect()));
    child.multiply_opacity(fade_in);
    let colour = super::tokens::recolour(tone.colour());
    let bg = child.painter().add(Shape::Noop);
    let frame = egui::Frame::new()
        .inner_margin(Margin { left: 20, right: 18, top: 14, bottom: 16 })
        .show(&mut child, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing = vec2(8.0, 6.0);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                let (r, _) = ui.allocate_exact_size(vec2(10.0, 18.0), Sense::hover());
                ui.painter().circle_filled(r.center(), 4.0, colour);
                if !tag.is_empty() {
                    ui.label(RichText::new(super::sentence(tag)).font(strong(FOOTNOTE)).color(colour));
                    ui.add_space(2.0);
                }
                ui.add(Label::new(RichText::new(title).font(strong(HEADLINE - 1.0)).color(TEXT)).wrap());
            });
            ui.add_space(2.0);
            add(ui);
        });
    let rect = frame.response.rect;
    // Over the scene: its glass on dark glass, so its words read.
    let fill = if over_scene(&ctx) { on_top(GLASS_HI, fade(BAY_NIGHT, super::playscreen::NOTICE_GROUND)) } else { GLASS_HI };
    let mut shapes = Vec::with_capacity(6);
    depth::surface_shapes(&mut shapes, rect, R_GROUP, 1.0, fill, Tilt::NONE);
    child.painter().set(bg, Shape::Vec(shapes));
    let height = rect.height();
    if (height - measured).abs() > 0.5 {
        ctx.data_mut(|d| d.insert_temp(height_id, height));
        ctx.request_repaint();
    }
    if shown_h > 0.5 {
        ui.add_space(RHYTHM - 4.0);
    }
}

// -------------------------------------------------------------- buttons ---

/// A button. Plain ones are glass that lifts a level and brightens its rim
/// under the pointer; `primary` ones are Sodium. A press sinks it below
/// rest at 0.97.
#[allow(clippy::too_many_arguments)]
pub fn button(
    ui: &mut Ui,
    icon: Option<Icon>,
    text: &str,
    primary: bool,
    enabled: bool,
    copies: bool,
    min_w: f32,
) -> Response {
    let font = strong(14.0);
    let galley = ui.painter().layout_no_wrap(text.to_owned(), font.clone(), TEXT);
    let done = copies.then(|| ui.painter().layout_no_wrap("Copied".to_owned(), font.clone(), TEXT));
    let opens = matches!(icon, Some(Icon::Folder | Icon::Log));
    let words = done.as_ref().map_or(galley.size().x, |d| galley.size().x.max(d.size().x + 16.0));
    let w = (words + 32.0 + if opens { 14.0 } else { 0.0 }).max(min_w);
    let sense = if enabled { Sense::click() } else { Sense::hover() };
    let (rect, response) = ui.allocate_exact_size(vec2(w, 32.0), sense);
    let t = touch::touch(ui, &response, enabled, 1.0);
    let turned = if copies { classic::copied(ui, &response) } else { 0.0 };
    if ui.is_rect_visible(rect) {
        let r = pressed(rect, &t);
        let p = ui.painter();
        let light = t.light();
        let (fill, fg) = match (enabled, primary) {
            (false, _) => (white(4), TEXT_3),
            (true, true) => (mix(accent(), accent_hi(), light), SODIUM_INK),
            (true, false) => (white((9.0 + 6.0 * light) as u8), TEXT),
        };
        // Lit glass (a primary one glows in its own colour), with the
        // spotlight, sheen and ripple over it.
        let glow = if primary && enabled { 0.3 + 0.7 * light } else { 0.0 };
        let tint = if primary { fill } else { Color32::WHITE };
        fx::surface(p, r, fx::Lit { radius: R_CONTROL, level: t.level, fill, tint, glow, hover: light }, &t.fx);
        if enabled && light > 0.0 {
            // The rim brightens.
            p.rect_stroke(r, corner(R_CONTROL), Stroke::new(1.0, white((10.0 * light) as u8)), StrokeKind::Inside);
        }
        let text_pos = pos2(
            r.center().x - galley.size().x / 2.0 - if opens { 7.0 } else { 0.0 },
            r.center().y - galley.size().y / 2.0,
        );
        if turned < 1.0 {
            p.galley_with_override_text_color(text_pos - vec2(0.0, 7.0 * turned), galley.clone(), fade(fg, 1.0 - turned));
        }
        if let (Some(done), true) = (&done, turned > 0.0) {
            let lift = 7.0 * (1.0 - turned);
            let width = done.size().x + 16.0;
            let left = r.center().x - width / 2.0;
            let c = pos2(left + 5.0, r.center().y + lift);
            let ink = if primary { SODIUM_INK } else { SIGNAL };
            let tick = Stroke::new(1.8, fade(ink, turned));
            fx::tick(p, [c + vec2(-4.0, 0.0), c + vec2(-1.2, 3.0), c + vec2(4.5, -3.5)], turned, tick);
            p.galley_with_override_text_color(pos2(left + 16.0, r.center().y - done.size().y / 2.0 + lift), done.clone(), fade(ink, turned));
        }
        if opens {
            let nudge = if anim::reduced(ui.ctx()) { 0.0 } else { 1.5 * light };
            let c = pos2(r.right() - 15.0 + nudge, r.center().y - nudge);
            let s = Stroke::new(1.4, fade(fg, 0.8));
            p.line_segment([c + vec2(-3.0, 3.0), c + vec2(3.0, -3.0)], s);
            p.line(vec![c + vec2(-1.0, -3.0), c + vec2(3.0, -3.0), c + vec2(3.0, 1.0)], s);
        }
    }
    focus_ring(ui, &response, rect, R_CONTROL);
    if enabled { response.on_hover_cursor(egui::CursorIcon::PointingHand) } else { response }
}

/// The one button that deletes: Alert-tinted glass that lifts and
/// warms under the pointer.
pub fn danger_button(ui: &mut Ui, text: &str) -> Response {
    let font = strong(14.0);
    let galley = ui.painter().layout_no_wrap(text.to_owned(), font, ALERT);
    let (rect, response) = ui.allocate_exact_size(vec2(galley.size().x + 32.0, 32.0), Sense::click());
    let t = touch::touch(ui, &response, true, 1.0);
    if ui.is_rect_visible(rect) {
        let r = pressed(rect, &t);
        let p = ui.painter();
        let fill = fade(ALERT, 0.12 + 0.14 * t.light());
        fx::surface(p, r, fx::Lit { radius: R_CONTROL, level: t.level, fill, tint: ALERT, glow: 0.0, hover: t.light() }, &t.fx);
        p.galley_with_override_text_color(r.center() - galley.size() / 2.0, galley, mix(ALERT, TEXT, 0.3 * t.light()));
    }
    focus_ring(ui, &response, rect, R_CONTROL);
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// A link: Tide, its underline drawing in from the left under the pointer.
pub fn link(ui: &mut Ui, text: RichText, url: &str) -> Response {
    let label = Label::new(text.color(TIDE)).sense(Sense::click());
    let response = ui.add(label).on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(url);
    let t = spring_to(ui.ctx(), response.id.with("g-link"), if response.hovered() { 1.0 } else { 0.0 }, HOVER);
    if t > 0.01 {
        let r = response.rect;
        let x = r.left() + r.width() * t;
        ui.painter().line_segment([pos2(r.left(), r.bottom()), pos2(x, r.bottom())], Stroke::new(1.2, TIDE));
    }
    if response.clicked() {
        ui.ctx().open_url(egui::OpenUrl::new_tab(url));
    }
    focus_ring(ui, &response, response.rect.expand(2.0), 4.0);
    response
}

// ---------------------------------------------------------- Play button ---

#[derive(Clone, Copy)]
struct Morph {
    now: Launch,
    was: Launch,
    since: f64,
}

/// The Play button in Glass: a Sodium pill with depth when there is a game
/// to start, glass while it starts (a light crossing it), runs (a beating
/// Signal dot and the time; Stop in Alert under the pointer) or cannot.
/// A new state's word slides up into place on the spring.
pub fn launch_button(ui: &mut Ui, state: Launch, elapsed: Option<u64>) -> Response {
    let live = matches!(state, Launch::Ready | Launch::Running | Launch::Stopped);
    let lit_now = matches!(state, Launch::Ready | Launch::Stopped);
    let sense = if live { Sense::click() } else { Sense::hover() };
    let (rect, response) = ui.allocate_exact_size(vec2(208.0, 48.0), sense);
    let ctx = ui.ctx().clone();
    let id = Id::unique("g-launch-button");
    let now = anim::now(&ctx);
    let m = ctx.data_mut(|d| {
        let m = d.get_temp_mut_or_insert_with(id, || Morph { now: state, was: state, since: f64::NEG_INFINITY });
        if m.now != state {
            m.was = m.now;
            m.now = state;
            m.since = now;
        }
        *m
    });
    let raw = motion::progress((now - m.since) as f32, anim::secs(&ctx, STATE));
    if raw < 1.0 {
        ctx.request_repaint();
    }
    let swap = motion::spring(raw);
    let lit = spring_to(&ctx, id.with("lit"), if lit_now { 1.0 } else { 0.0 }, STATE);
    let t = touch::touch(ui, &response, live, 2.0);
    let r = pressed(rect, &t);
    let p = ui.painter();
    let light = t.light();
    let stop = if state == Launch::Running { t.hover } else { 0.0 };
    let glass = mix(white(10 + (5.0 * light) as u8), fade(ALERT, 0.28), stop);
    let fill = mix(glass, mix(accent(), accent_hi(), light), lit);
    depth::surface(p, r, 12.0, if live { t.level } else { 0.5 }, fill, Tilt::NONE);
    if lit > 0.0 {
        // A warm glow under the lit button.
        p.add(egui::epaint::RectShape::filled(r.translate(vec2(0.0, 6.0)).shrink(10.0), corner(12.0), fade(accent(), 0.20 * lit * (0.6 + 0.4 * light))).with_blur_width(24.0));
    }
    // The light over it: from above, the lip, and under the pointer the
    // spotlight, a sheen, a ripple.
    p.add(Shape::mesh(fx::over(r, 12.0, light, &t.fx, fill, 1.0)));
    let clip = p.with_clip_rect(r.intersect(ui.clip_rect()));
    let ink = |s: Launch| match s {
        Launch::NotReady => TEXT_3,
        Launch::Ready | Launch::Stopped => mix(TEXT, SODIUM_INK, lit),
        _ => TEXT,
    };
    let beat = motion::beat(elapsed.unwrap_or(0), anim::reduced(&ctx) || elapsed.is_none());
    let font = strong(HEADLINE);
    let words = |s: Launch| match s {
        Launch::NotReady | Launch::Ready => "Play",
        Launch::Launching => "Starting",
        Launch::Running => "Running",
        Launch::Stopped => "Play again",
    };
    let label = |s: Launch, dy: f32, alpha: f32| {
        if alpha <= 0.0 {
            return;
        }
        let c = r.center() + vec2(0.0, dy);
        if s == Launch::Running {
            let run = alpha * (1.0 - stop);
            let a = clip.text(c - vec2(0.0, 9.0 * stop), Align2::CENTER_CENTER, "Running", font.clone(), fade(TEXT, run));
            let b = clip.text(c + vec2(0.0, 9.0 * (1.0 - stop)), Align2::CENTER_CENTER, "Stop", font.clone(), fade(TEXT, alpha * stop));
            let x = motion::lerp(a.left(), b.left(), stop) - 12.0;
            clip.circle_filled(pos2(x, c.y), 4.0, fade(mix(fade(SIGNAL, beat), ALERT, stop), alpha));
            if let Some(secs) = elapsed {
                classic::paint_figure(&clip, pos2(r.right() - 14.0, c.y), Align2::RIGHT_CENTER, &classic::run_clock(secs), theme::display(11.5), fade(TEXT_2, alpha));
            }
            return;
        }
        let colour = fade(ink(s), alpha);
        clip.text(c, Align2::CENTER_CENTER, words(s), font.clone(), colour);
        if matches!(s, Launch::Ready | Launch::Stopped) {
            clip.text(pos2(r.right() - 14.0, c.y), Align2::RIGHT_CENTER, "F5", strong(CAPTION), fade(colour, 0.55));
        }
    };
    if swap < 1.0 && m.was != m.now {
        label(m.was, -12.0 * swap, 1.0 - swap);
    }
    label(m.now, 12.0 * (1.0 - swap), if m.was == m.now { 1.0 } else { swap });
    if state == Launch::Launching
        && let Some(phase) = anim::ambient_phase(&ctx, 1.2)
    {
        let mut shapes = Vec::with_capacity(1);
        let at = pos2(r.left() - 40.0 + phase * (r.width() + 80.0), r.center().y);
        depth::highlight(&mut shapes, r, 12.0, at, r.width() * 0.5, 0.12);
        clip.add(Shape::Vec(shapes));
    }
    focus_ring(ui, &response, rect, 12.0);
    match state {
        Launch::NotReady => response.on_hover_text("Pick the game folder first"),
        Launch::Ready | Launch::Stopped => response
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .on_hover_text("Start the game  (F5 or Ctrl+Enter)"),
        Launch::Running => response
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .on_hover_text("Stop the game (it closes without saving)"),
        Launch::Launching => response,
    }
}

// ---------------------------------------------------------- list pieces ---

/// A 16 px icon in a 28 px squircle of its tint.
pub fn icon_tile(p: &egui::Painter, rect: Rect, icon: Icon, tint: Color32) {
    p.rect_filled(rect, corner(8.0), fade(tint, 0.18));
    p.rect_stroke(rect, corner(8.0), Stroke::new(1.0, fade(tint, 0.22)), StrokeKind::Inside);
    classic::paint_icon(p, icon, rect.center(), 15.0, tint);
}

/// The status a row or chip says, in one of three words and colours, the
/// same on every page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    Ready,
    NeedsCheck,
    Problem,
}

impl Status {
    pub fn words(self) -> &'static str {
        match self {
            Self::Ready => "Ready",
            Self::NeedsCheck => "Needs check",
            Self::Problem => "Problem",
        }
    }

    pub fn colour(self) -> Color32 {
        match self {
            Self::Ready => SIGNAL,
            Self::NeedsCheck => SODIUM,
            Self::Problem => ALERT,
        }
    }
}

/// Where a small graph's points fall in `rect`: `values` oldest first,
/// spread across it, the newest at its right edge, scaled to their own
/// range but never less than `span` (a value that barely moves stays a
/// calm line in the middle, not noise blown up).
pub fn spark_points(values: &[f32], span: f32, rect: Rect) -> Vec<Pos2> {
    let n = values.len();
    if n == 0 {
        return Vec::new();
    }
    let (lo, hi) = values.iter().fold((f32::MAX, f32::MIN), |(a, b), v| (a.min(*v), b.max(*v)));
    let range = (hi - lo).max(span.max(f32::EPSILON));
    let floor = (lo + hi) / 2.0 - range / 2.0;
    let (top, bottom) = (rect.top() + 2.0, rect.bottom() - 2.0);
    values
        .iter()
        .enumerate()
        .map(|(i, v)| {
            let x = if n == 1 { rect.right() } else { rect.left() + rect.width() * i as f32 / (n - 1) as f32 };
            let k = ((v - floor) / range).clamp(0.0, 1.0);
            pos2(x, bottom - (bottom - top) * k)
        })
        .collect()
}

/// A tiny live graph of `values` (oldest first) in `tint`: a thin line, a
/// faint light under it and a dot on the newest. Still: it is drawn as the
/// readings are, with no motion of its own, so it costs a frame only when
/// a reading comes.
pub fn spark(ui: &mut Ui, values: &[f32], span: f32, size: egui::Vec2, tint: Color32) -> Response {
    let (rect, response) = ui.allocate_exact_size(size, Sense::hover());
    if values.is_empty() || !ui.is_rect_visible(rect) {
        return response;
    }
    let line = spark_points(values, span, rect);
    let p = ui.painter();
    if line.len() > 1 {
        let mut mesh = egui::Mesh::default();
        for (i, q) in line.iter().enumerate() {
            mesh.colored_vertex(*q, fade(tint, 0.18));
            mesh.colored_vertex(pos2(q.x, rect.bottom()), Color32::TRANSPARENT);
            if i > 0 {
                let k = 2 * i as u32;
                mesh.add_triangle(k - 2, k - 1, k);
                mesh.add_triangle(k - 1, k + 1, k);
            }
        }
        p.add(Shape::mesh(mesh));
        p.add(Shape::line(line.clone(), Stroke::new(1.4, fade(tint, 0.9))));
    }
    if let Some(last) = line.last() {
        p.circle_filled(*last, 2.5, tint);
    }
    response
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_row_without_a_control_gives_its_words_the_whole_row() {
        let usual = 300.0;
        // Nothing drawn: remembered as none, and no room kept for it.
        assert_eq!(control_kept(0.0, usual), -1.0);
        assert_eq!(control_room(usual, control_kept(0.0, usual)), 0.0);
        // A usual control keeps the usual room; a wide one its own width.
        assert_eq!(control_kept(120.0, usual), 0.0);
        assert_eq!(control_room(usual, 0.0), usual);
        assert_eq!(control_kept(420.0, usual), 420.0);
        assert_eq!(control_room(usual, 420.0), 420.0);
        // A control that comes back after none gets its room again.
        assert_eq!(control_room(usual, control_kept(80.0, usual)), usual);
    }

    #[test]
    fn a_small_control_lets_the_words_run_up_to_it() {
        let room = 300.0;
        // A switch: the words stop at it, not a dropdown's width short.
        assert_eq!(narrow_kept(52.0, room), 56.0);
        assert_eq!(words_room(room, narrow_kept(52.0, room)), 56.0);
        // A short note keeps its own width.
        assert_eq!(narrow_kept(120.0, room), 120.0);
        // A dropdown that fills its room is never small.
        assert_eq!(narrow_kept(room, room), 0.0);
        assert_eq!(words_room(room, narrow_kept(room, room)), room);
        // Nothing drawn: nothing remembered here (control_kept handles it).
        assert_eq!(narrow_kept(0.0, room), 0.0);
        // A remembered width past the room (the window narrowed) is ignored.
        assert_eq!(words_room(200.0, 250.0), 200.0);
    }

    #[test]
    fn a_small_graph_spans_its_box_and_keeps_a_calm_line_calm() {
        let r = Rect::from_min_size(pos2(10.0, 20.0), vec2(100.0, 24.0));
        assert!(spark_points(&[], 5.0, r).is_empty());
        // One reading: a dot at the right, in the middle.
        let one = spark_points(&[48.6], 5.0, r);
        assert_eq!(one, vec![pos2(110.0, 32.0)]);
        // Oldest at the left, newest at the right, all inside.
        let pts = spark_points(&[0.0, 50.0, 100.0], 5.0, r);
        assert_eq!((pts[0].x, pts[2].x), (10.0, 110.0));
        assert!(pts.iter().all(|q| r.contains(*q)));
        assert!(pts[0].y > pts[1].y && pts[1].y > pts[2].y, "higher values higher up");
        // A value that moves by a tenth of a degree under a 5 degree span
        // stays near the middle.
        let calm = spark_points(&[48.6, 48.7, 48.6], 5.0, r);
        assert!(calm.iter().all(|q| (q.y - 32.0).abs() < 1.0), "{calm:?}");
        // Flat and spanless: still a line, not a division by nothing.
        assert!(spark_points(&[3.0, 3.0], 0.0, r).iter().all(|q| q.y.is_finite()));
    }

    #[test]
    fn every_status_has_its_word_and_colour() {
        assert_eq!(Status::Ready.colour(), SIGNAL);
        assert_eq!(Status::NeedsCheck.colour(), SODIUM);
        assert_eq!(Status::Problem.colour(), ALERT);
        assert_eq!(Status::NeedsCheck.words(), "Needs check");
    }

    #[test]
    fn a_section_is_its_title_and_its_rows_with_no_line_under_the_title() {
        for t in ["Game folder", "This session", "Display", "Updates", "Look", "Your photos", "Font", "Profile", "This PC"] {
            assert_eq!(subtitle(t), "", "{t}");
        }
        let ctx = egui::Context::default();
        ctx.set_fonts(crate::ui::theme::classic_fonts());
        let painted = crate::ui::guideui::testing::frames(&ctx, 2, None, |ui| {
            card_with(ui, "Display", |_| {}, |ui| {
                ui.label("A row");
            });
        });
        assert!(painted.says("Display") && painted.says("A row"), "{:?}", painted.words);
        assert_eq!(painted.words.len(), 2, "{:?}", painted.words);
    }

    /// Two option rows, one with an option's sign and a short footnote, one
    /// with a footnote far too long for a line; each row's height.
    fn two_rows(ui: &mut Ui, heights: &mut Vec<f32>) {
        ui.set_width(640.0);
        let long = "Words that go on and on past the end of any line this row has room for. ".repeat(5);
        heights.clear();
        for (title, about) in [("Window", "Short."), ("Something new", long.as_str())] {
            let top = ui.cursor().min.y;
            setting(ui, title, about, |ui| {
                toggle(ui, &mut false);
            });
            heights.push(ui.cursor().min.y - top);
        }
    }

    #[test]
    fn an_option_row_is_one_even_line_with_no_tile_or_sign() {
        let ctx = egui::Context::default();
        ctx.set_fonts(crate::ui::theme::classic_fonts());
        crate::ui::guideui::testing::install(&ctx);
        let mut heights = Vec::new();
        let painted = crate::ui::guideui::testing::frames(&ctx, 3, None, |ui| two_rows(ui, &mut heights));
        // The long footnote is cut to one line: both rows stand as tall.
        assert!((heights[0] - heights[1]).abs() < 0.5, "row heights {heights:?}");
        // No icon tile at the left, and the sign is not on the row.
        let tiles: Vec<_> = painted.boxes.iter().filter(|(r, _)| (r.width() - 28.0).abs() < 0.5 && (r.height() - 28.0).abs() < 0.5).collect();
        assert!(tiles.is_empty(), "icon tiles {tiles:?}");
        assert!(!painted.says("Recommended"), "{:?}", painted.words);
        assert!(painted.says("Window"));
    }

    #[test]
    fn an_options_sign_shows_when_the_pointer_rests_on_its_name() {
        let ctx = egui::Context::default();
        ctx.set_fonts(crate::ui::theme::classic_fonts());
        crate::ui::guideui::testing::install(&ctx);
        let mut heights = Vec::new();
        // The pointer on "Window", wherever this system's fonts put it.
        let rest = crate::ui::guideui::testing::frames(&ctx, 3, None, |ui| two_rows(ui, &mut heights));
        let name = rest.places.iter().find(|(w, _)| w == "Window").expect("the row's name").1.center();
        let painted = crate::ui::guideui::testing::frames(&ctx, 5, Some(name), |ui| two_rows(ui, &mut heights));
        assert!(painted.says("For this PC: Recommended"), "{:?}", painted.words);
    }

    /// How far past `rect` anything painted in `frames` reached.
    fn overreach(frames: &[crate::ui::guideui::testing::Painted], rect: Rect) -> f32 {
        frames
            .iter()
            .flat_map(|f| f.reach.iter())
            .map(|r| (rect.left() - r.left()).max(r.right() - rect.right()).max(rect.top() - r.top()).max(r.bottom() - rect.bottom()))
            .fold(0.0, f32::max)
    }

    #[test]
    fn a_switch_turned_on_moves_its_knob_and_sends_nothing_flying() {
        use crate::ui::guideui::testing;
        let ctx = egui::Context::default();
        ctx.set_fonts(crate::ui::theme::classic_fonts());
        let on = std::cell::Cell::new(false);
        let at = std::cell::Cell::new(Rect::NOTHING);
        let draw = |ui: &mut Ui| {
            ui.add_space(100.0);
            ui.horizontal(|ui| {
                ui.add_space(100.0);
                let mut v = on.get();
                at.set(toggle(ui, &mut v).rect);
                on.set(v);
            });
        };
        testing::frames(&ctx, 2, None, draw);
        let at = at.get();
        let frames = testing::click(&ctx, 2.0, at.center(), 40, draw);
        assert!(on.get(), "the click turned it on");
        // Its steady glow keeps close to it; no burst or bloom flies out.
        let out = overreach(&frames, at);
        assert!(out <= 14.0, "painted {out} px past the switch");
    }

    #[test]
    fn a_pick_slides_the_thumb_and_sends_nothing_flying() {
        use crate::ui::guideui::testing;
        let ctx = egui::Context::default();
        ctx.set_fonts(crate::ui::theme::classic_fonts());
        let value = std::cell::RefCell::new("a".to_owned());
        let at = std::cell::Cell::new(Rect::NOTHING);
        let draw = |ui: &mut Ui| {
            ui.add_space(100.0);
            ui.horizontal(|ui| {
                ui.add_space(100.0);
                at.set(segmented(ui, "t", &mut value.borrow_mut(), &[("a", "First", None), ("b", "Second", None)]).rect);
            });
        };
        testing::frames(&ctx, 2, None, draw);
        let at = at.get();
        let frames = testing::click(&ctx, 2.0, pos2(at.right() - 20.0, at.center().y), 40, draw);
        assert_eq!(*value.borrow(), "b");
        // The thumb's soft shadow keeps close; nothing flies out.
        let out = overreach(&frames, at);
        assert!(out <= 12.0, "painted {out} px past the picker");
    }

    #[test]
    fn a_callout_is_a_quiet_panel_with_a_rule_of_its_colour_at_the_left() {
        use crate::ui::guideui::testing;
        let ctx = egui::Context::default();
        ctx.set_fonts(crate::ui::theme::classic_fonts());
        let painted = testing::frames(&ctx, 3, None, |ui| callout(ui, ALERT, "Something to know."));
        // No tinted wash and no dot: a neutral fill, and the colour only in
        // a 2 px rule down the left edge.
        assert_eq!(painted.circles, 0);
        assert!(painted.boxes.iter().any(|(_, fill)| *fill == GLASS_HI), "{:?}", painted.boxes);
        assert!(painted.boxes.iter().any(|(r, fill)| (r.width() - 2.0).abs() < 0.01 && *fill == ALERT), "{:?}", painted.boxes);
        assert!(!painted.boxes.iter().any(|(r, fill)| r.width() > 2.5 && fill.r() > fill.g() + 20), "{:?}", painted.boxes);
    }
}
