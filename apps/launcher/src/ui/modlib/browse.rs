//! The Mods page in Glass as one list and the picked mod's detail. At the
//! top, which mods the list holds (yours, the ones ViceLarp checked, the
//! online library), a search, the Mod Menu switch and the profile; then one
//! line a mod: its monogram, its name, one word of how it stands and its
//! switch. The picked mod's detail stands in the panel at the right on a
//! wide window (`glass::bench::arrange`), and opens under its line on a
//! narrow one: who made it, what it does, where its files go, its keys, its
//! trial, its warnings, tested or not in plain words, and its buttons. The
//! first mod is picked at the start; a click or the arrow keys pick another.

use super::*;
use crate::ui::glass::{depth, rows, tokens as g, widgets as gw};

/// Which mods the list holds.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(in crate::ui) enum Filter {
    #[default]
    Yours,
    Checked,
    Online,
}

/// The filters, as the segmented control at the top shows them.
const FILTERS: [(Filter, &str, &str); 3] = [
    (Filter::Yours, "yours", "Your mods"),
    (Filter::Checked, "checked", "Checked by ViceLarp"),
    (Filter::Online, "online", "Online library"),
];

/// The online library's orders: the sort, its words, its saved key.
const ORDERS: [(lib::Sort, &str, &str); 3] =
    [(lib::Sort::Stars, "Most stars", "stars"), (lib::Sort::Updated, "Recently updated", "updated"), (lib::Sort::Name, "By name", "name")];

/// The search field's hint, by filter.
const SEARCH_HINT: [&str; 3] = ["Search your mods", "Search the mods ViceLarp checked", "Search the online library"];

/// The mod picked: a file of yours (its name in lower case), one ViceLarp
/// checked (its name), or one of the online library (its repository id).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::ui) enum Pick {
    Mine(String),
    Checked(&'static str),
    Online(u64),
}

/// The mods the list holds now, in its order.
enum Places {
    Yours(Vec<usize>),
    Checked(Vec<&'static Vetted>),
    Online(Vec<usize>),
}

impl Places {
    fn len(&self) -> usize {
        match self {
            Places::Yours(v) | Places::Online(v) => v.len(),
            Places::Checked(v) => v.len(),
        }
    }
}

/// One line of the list.
struct Line {
    pick: Pick,
    name: String,
    word: String,
    /// Its switch, when it has one: on or off.
    switch: Option<bool>,
}

/// What a click asked for, done once the list and the detail are drawn.
enum Act {
    /// Picked: by a click (it may ask GitHub about it), or by a key.
    Pick(Pick, bool),
    Do(Do),
    /// A file of yours switched on or off.
    Toggle(String, bool),
    Update(u64, String),
    OpenFolder,
    Rescan,
}

/// A line's height.
const LINE_H: f32 = 52.0;

/// The Mod Menu switch's words, on and off.
const MENU_ON: &str = "On: F11 in game opens it, and your mods load.";
const MENU_OFF: &str = "Off: a plain game. No menu, no F11, no mods.";

/// The place picked after an arrow key: one down or up, held at the ends;
/// the first when none was.
fn step(at: Option<usize>, n: usize, down: bool) -> Option<usize> {
    if n == 0 {
        return None;
    }
    Some(match at {
        None => 0,
        Some(i) if down => (i + 1).min(n - 1),
        Some(i) => i.saturating_sub(1).min(n - 1),
    })
}

/// Whether every word of `text` is in `hay`, in any case.
fn matches(text: &str, hay: &str) -> bool {
    let hay = hay.to_lowercase();
    text.split_whitespace().all(|w| hay.contains(&w.to_lowercase()))
}

fn mine_key(m: &modman::ModEntry) -> String {
    m.display.to_ascii_lowercase()
}

/// The checked mod a file of yours belongs to.
fn vetted_of(m: &modman::ModEntry, mods: &[modman::ModEntry]) -> Option<&'static Vetted> {
    vetted::VETTED.iter().find(|v| lib::files_of(v, mods).iter().any(|f| f.path == m.path))
}

/// The word on a file of yours: an update out, else tested or not.
fn mine_word(newer: bool, checked: Option<&Vetted>) -> &'static str {
    match (newer, checked.map(lib::vetted_sign)) {
        (true, _) => "Update",
        (false, Some(lib::Sign::Tested)) => "Tested",
        _ => "Not tested",
    }
}

/// The word on a mod ViceLarp checked: not installed, else its sign.
fn checked_word(installed: lib::Installed, v: &Vetted) -> String {
    match installed {
        lib::Installed::No => "Not installed".to_owned(),
        _ => lib::vetted_sign(v).label(),
    }
}

/// The word on a mod of the online library: what is under way, its
/// install, its files gone, else its sign.
fn online_word(smart: &Smart, sign: lib::Sign) -> String {
    if let Some(busy) = &smart.busy {
        return if busy.starts_with("Downloading") { "Downloading".to_owned() } else { "Asking GitHub".to_owned() };
    }
    match (&smart.installed, smart.gone) {
        (Some((_, _, Some(_))), _) => "On trial".to_owned(),
        (Some(_), _) => "Installed".to_owned(),
        (None, true) => "Files gone".to_owned(),
        (None, false) => sign_word(sign).to_owned(),
    }
}

/// A sign in one word: what a scan found is told in the detail.
fn sign_word(sign: lib::Sign) -> &'static str {
    use crate::sandboxed::Verdict;
    match sign {
        lib::Sign::Tested => "Tested",
        lib::Sign::NotTested | lib::Sign::Scanned(Verdict::NotTested(_)) => "Not tested",
        lib::Sign::Scanned(Verdict::Warning(_)) => "Warning",
        lib::Sign::Scanned(Verdict::Checked) => "Scanned",
        lib::Sign::Scanned(Verdict::NothingToInstall) => "No file",
        lib::Sign::Scanned(Verdict::Tool) => "Tool",
        lib::Sign::Scanned(Verdict::NeedsFile) => "Needs a file",
    }
}

/// Tested or not, in plain words, for the detail's head.
fn tested_words(sign: lib::Sign, checked: Option<&Vetted>) -> String {
    match (sign, checked) {
        (lib::Sign::Tested, _) => "Tested: run in the game by ViceLarp's makers.".to_owned(),
        (_, Some(_)) => lib::NOT_PLAYED.to_owned(),
        (lib::Sign::Scanned(crate::sandboxed::Verdict::Warning(why)), None) => {
            format!("Warning: it {why}. Found in a scanned copy of its release.")
        }
        (lib::Sign::Scanned(crate::sandboxed::Verdict::Checked), None) => {
            "Scanned: nothing risky found in a copy of its release. Not run in the game.".to_owned()
        }
        (lib::Sign::Scanned(v), None) => format!("{}. Not run in the game.", crate::sandboxed::label(v)),
        (lib::Sign::NotTested, None) => format!("Not tested. {}", lib::NOT_TESTED_TIP),
    }
}

impl App {
    /// The Mods page in Glass below its head: which mods, the list, and the
    /// detail under the picked line when the window has no room beside it;
    /// the rest with "Show advanced options".
    pub(super) fn browse(&mut self, ui: &mut egui::Ui, todo: &mut Option<Do>) {
        let ctx = ui.ctx().clone();
        let wide = self.detail_beside;
        if !self.mods_scanned {
            self.refresh_mods();
        }
        if !self.modlib.started {
            self.modlib.started = true;
            if self.mods.is_empty() {
                self.modlib.filter = Filter::Checked;
            }
        }
        self.modlib.update_shown(&self.trial);
        let mut acts: Vec<Act> = Vec::new();
        self.browse_head(ui, &mut acts);

        let places = self.places();
        let n = places.len();
        // The picked one, while the list holds it; else its first.
        let mut at = self.modlib.picked.as_ref().and_then(|p| self.index_of(&places, p));
        if at.is_none() && n > 0 {
            at = Some(0);
            self.modlib.picked = Some(self.pick_at(&places, 0));
        }
        // The arrow keys, while no field has the keyboard and no sheet is up.
        let keys = !crate::ui::qol::sheet_up(&ctx) && ctx.memory(|m| m.focused().is_none());
        let (down, up) = if keys {
            ctx.input(|i| (i.key_pressed(egui::Key::ArrowDown), i.key_pressed(egui::Key::ArrowUp)))
        } else {
            (false, false)
        };
        let mut by_key = false;
        if (down || up)
            && let Some(i) = step(at, n, down)
            && Some(i) != at
        {
            at = Some(i);
            self.modlib.picked = Some(self.pick_at(&places, i));
            by_key = true;
        }

        if n == 0 {
            self.browse_empty(ui, &mut acts);
        } else {
            self.browse_list(ui, &places, at, wide, by_key, &mut acts);
        }
        for a in acts {
            self.browse_act(&ctx, a, todo);
        }
        self.browse_more(ui);
    }

    /// The top: the Mod Menu switch and the profile, for every list; then
    /// which mods, "Add a mod file you downloaded…", the search (and the
    /// online library's Refresh and narrowing).
    fn browse_head(&mut self, ui: &mut egui::Ui, acts: &mut Vec<Act>) {
        let mut key = FILTERS.iter().find(|f| f.0 == self.modlib.filter).map_or("yours", |f| f.1).to_owned();
        let options: Vec<(&str, &str, Option<Icon>)> = FILTERS.iter().map(|f| (f.1, f.2, None)).collect();
        let status = self.modlib.status();
        let online = self.modlib.filter == Filter::Online;
        let offered = self.modlib.entries.is_empty() || self.modlib.old;
        let words = if self.settings.mod_menu { MENU_ON } else { MENU_OFF };
        gw::group(ui, |ui| {
            widgets::setting(ui, "Mod Menu (GG Engine)", words, |ui| {
                toggle(ui, &mut self.settings.mod_menu);
            });
            widgets::divider(ui);
            widgets::setting(ui, "Mod profile", "A kept set of mods and settings.", |ui| {
                self.profile_picker(ui);
            });
        });
        ui.add_space(gw::SECTION_GAP - 8.0);
        let mut pick_file = false;
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(12.0, 10.0);
            if widgets::segmented(ui, "mods-filter", &mut key, &options).changed()
                && let Some(f) = FILTERS.iter().find(|f| f.1 == key)
            {
                self.modlib.filter = f.0;
                self.modlib.picked = None;
            }
            pick_file = self.modfile_button(ui);
        });
        self.modfile_failed(ui);
        if pick_file {
            self.modfile_pick(ui.ctx());
        }
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 12.0;
            let refresh_w = if online { 130.0 } else { 0.0 };
            ui.add(
                egui::TextEdit::singleline(&mut self.modlib.query.text)
                    .id_salt("modlib-search")
                    .desired_width((ui.available_width() - refresh_w).max(160.0))
                    .margin(vec2(10.0, 7.0))
                    .hint_text(SEARCH_HINT[self.modlib.filter as usize]),
            );
            if online && refresh_button(ui, &status, offered) {
                acts.push(Act::Do(Do::Refresh));
            }
        });
        if online && (status.busy || status.outcome.is_some()) {
            refresh_status(ui, &status, self.modlib.written, self.modlib.entries.len());
        }
        if online && !self.modlib.entries.is_empty() {
            ui.add_space(6.0);
            self.online_filters(ui);
        }
        ui.add_space(10.0);
    }

    /// The online library's narrowing: its kind, its order, installed only
    /// and with a download only, and how many it shows.
    fn online_filters(&mut self, ui: &mut egui::Ui) {
        let counts = lib::counts(&self.modlib.entries);
        let total = self.modlib.entries.iter().filter(|e| e.vetted.is_none()).count();
        let shown = self.modlib.shown.iter().filter(|&&i| self.modlib.entries[i].vetted.is_none()).count();
        let q = &mut self.modlib.query;
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(10.0, 8.0);
            // The kinds the library has, with how many of each.
            let kinds: Vec<(lib::Category, String)> =
                counts.iter().filter(|(_, n)| *n > 0).map(|(c, n)| (*c, format!("{} ({n})", c.label()))).collect();
            let mut choices: Vec<(&str, &str)> = vec![("", "Every kind")];
            choices.extend(kinds.iter().map(|(c, words)| (c.label(), words.as_str())));
            let mut kind = q.category.map_or(String::new(), |c| c.label().to_owned());
            if widgets::combo(ui, "modlib-kind", &mut kind, &choices, 190.0).changed() {
                q.category = kinds.iter().map(|(c, _)| *c).find(|c| c.label() == kind);
            }
            let orders: Vec<(&str, &str)> = ORDERS.iter().map(|(_, words, key)| (*key, *words)).collect();
            let mut order = ORDERS.iter().find(|o| o.0 == q.sort).map_or("stars", |o| o.2).to_owned();
            if widgets::combo(ui, "modlib-order", &mut order, &orders, 170.0).changed()
                && let Some((sort, _, key)) = ORDERS.iter().find(|o| o.2 == order)
            {
                q.sort = *sort;
                self.modlib.sort_key = (*key).to_owned();
            }
            let words = if shown == total { format!("{total} mods") } else { format!("{shown} of {total}") };
            ui.label(RichText::new(words).font(g::body(g::FOOTNOTE)).color(g::TEXT_3));
        });
        // The two narrowing switches on their own line, each with its words.
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 10.0;
            toggle(ui, &mut q.installed_only).on_hover_text("Only the mods installed from this library");
            ui.label(RichText::new("Installed").font(g::body(g::FOOTNOTE)).color(g::TEXT_2));
            ui.add_space(12.0);
            toggle(ui, &mut q.download_only).on_hover_text("Only the mods GitHub was asked about and has a file for");
            ui.label(RichText::new("Has a download").font(g::body(g::FOOTNOTE)).color(g::TEXT_2));
        });
    }

    /// The mods the list holds now, for the filter and the search.
    fn places(&self) -> Places {
        let text = self.modlib.query.text.as_str();
        match self.modlib.filter {
            Filter::Yours => Places::Yours(
                self.mods.iter().enumerate().filter(|(_, m)| matches(text, &m.display)).map(|(i, _)| i).collect(),
            ),
            Filter::Checked => Places::Checked(
                vetted::VETTED.iter().filter(|v| matches(text, &format!("{} {} {}", v.name, v.what, v.repo))).collect(),
            ),
            Filter::Online => Places::Online(
                self.modlib.shown.iter().copied().filter(|&i| self.modlib.entries[i].vetted.is_none()).collect(),
            ),
        }
    }

    fn pick_at(&self, places: &Places, i: usize) -> Pick {
        match places {
            Places::Yours(v) => Pick::Mine(mine_key(&self.mods[v[i]])),
            Places::Checked(v) => Pick::Checked(v[i].name),
            Places::Online(v) => Pick::Online(self.modlib.entries[v[i]].repo.id),
        }
    }

    fn index_of(&self, places: &Places, pick: &Pick) -> Option<usize> {
        match (places, pick) {
            (Places::Yours(v), Pick::Mine(k)) => v.iter().position(|&i| mine_key(&self.mods[i]) == *k),
            (Places::Checked(v), Pick::Checked(name)) => v.iter().position(|c| c.name == *name),
            (Places::Online(v), Pick::Online(id)) => v.iter().position(|&i| self.modlib.entries[i].repo.id == *id),
            _ => None,
        }
    }

    fn line_at(&self, places: &Places, i: usize) -> Line {
        match places {
            Places::Yours(v) => {
                let m = &self.mods[v[i]];
                let newer = crate::ui::pages::newer_for(m, &self.trial.newer(), &self.paths.root.join("mods")).is_some();
                let checked = vetted_of(m, &self.mods);
                let changed = checked.is_some_and(|v| lib::outdated(v, &self.mods, &self.paths.root));
                Line {
                    pick: Pick::Mine(mine_key(m)),
                    name: m.display.clone(),
                    word: mine_word(newer || changed, checked).to_owned(),
                    switch: Some(m.enabled),
                }
            }
            Places::Checked(v) => {
                let c = v[i];
                let installed = lib::installed(&lib::files_of(c, &self.mods));
                Line {
                    pick: Pick::Checked(c.name),
                    name: c.name.to_owned(),
                    word: if lib::outdated(c, &self.mods, &self.paths.root) { "Update".to_owned() } else { checked_word(installed, c) },
                    switch: (installed != lib::Installed::No).then_some(installed == lib::Installed::On),
                }
            }
            Places::Online(v) => {
                let e = &self.modlib.entries[v[i]];
                let smart = self.trial_smart(e);
                let sign = lib::sign(e, self.trial.live(e));
                Line {
                    pick: Pick::Online(e.repo.id),
                    name: e.repo.name().to_owned(),
                    word: online_word(&smart, sign),
                    switch: smart.installed.as_ref().map(|(on, _, _)| *on),
                }
            }
        }
    }

    /// The list: the lines in view, the picked one lit (and its detail
    /// under it when there is no panel beside the list).
    fn browse_list(&self, ui: &mut egui::Ui, places: &Places, at: Option<usize>, wide: bool, by_key: bool, acts: &mut Vec<Act>) {
        let ctx = ui.ctx().clone();
        let n = places.len();
        let detail_id = Id::unique("mods-detail-under");
        let detail_h: f32 = if wide { 0.0 } else { ctx.data(|d| d.get_temp(detail_id)).unwrap_or(320.0) };
        let extras: Vec<(usize, f32)> = if wide { Vec::new() } else { at.map(|i| (i, detail_h)).into_iter().collect() };
        let bg = ui.painter().add(egui::Shape::Noop);
        let inner = egui::Frame::new().inner_margin(egui::Margin::symmetric(g::GROUP_PAD as i8, 6)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 0.0;
            let top = ui.cursor().top();
            if let (Some(i), true) = (at, by_key) {
                let r = Rect::from_min_size(pos2(ui.cursor().left(), top + i as f32 * LINE_H), vec2(ui.available_width(), LINE_H));
                ui.scroll_to_rect(r.expand2(vec2(0.0, 24.0)), None);
            }
            let clip = ui.clip_rect();
            let (first, last, above, below) = lib::rows_in_view(clip.top() - top, clip.bottom() - top, n, LINE_H, &extras);
            if above > 0.0 {
                ui.add_space(above);
            }
            for i in first..last {
                let line = self.line_at(places, i);
                let picked = Some(i) == at;
                paint_line(ui, &line, picked, i == 0, acts);
                if picked && !wide {
                    let start = ui.cursor().top();
                    egui::Frame::new().inner_margin(egui::Margin { left: 8, right: 8, top: 4, bottom: 14 }).show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.spacing_mut().item_spacing.y = 6.0;
                        self.mod_detail(ui, acts, true);
                    });
                    let used = ui.cursor().top() - start;
                    if (used - detail_h).abs() > 0.5 {
                        ctx.data_mut(|d| d.insert_temp(detail_id, used));
                        ctx.request_repaint();
                    }
                }
            }
            if below > 0.0 {
                ui.add_space(below);
            }
        });
        let mut shapes = Vec::with_capacity(5);
        depth::surface_shapes(&mut shapes, inner.response.rect, g::R_GROUP, 1.0, g::GLASS, depth::Tilt::NONE);
        ui.painter().set(bg, egui::Shape::Vec(shapes));
        ui.add_space(gw::SECTION_GAP);
    }

    /// No mod in the list: what to do instead.
    fn browse_empty(&mut self, ui: &mut egui::Ui, acts: &mut Vec<Act>) {
        let searched = !self.modlib.query.text.trim().is_empty();
        match self.modlib.filter {
            _ if searched => {
                icon_line(ui, Icon::Info, "Nothing matches: try fewer words, or another list.", g::TEXT_2);
            }
            Filter::Online => {
                let status = self.modlib.status();
                if glassview::empty(ui, &status, self.modlib.busy()) {
                    acts.push(Act::Do(Do::Refresh));
                }
            }
            Filter::Yours | Filter::Checked => {
                let pressed = rows::empty_state(
                    ui,
                    Icon::Folder,
                    "No mods yet",
                    "Install one under Checked by ViceLarp, add a file you downloaded, or put .dll or .asi files in the mods folder.",
                    Some(("Open the mods folder", false, true)),
                );
                if pressed {
                    acts.push(Act::OpenFolder);
                }
            }
        }
        ui.add_space(gw::SECTION_GAP);
    }

    /// The rest, with "Show advanced options" (or the search, or a hunt
    /// going): the mods' keys, the hunt for the mod that crashes, the
    /// profiles to keep and remove, and the mods folder.
    fn browse_more(&mut self, ui: &mut egui::Ui) {
        let all = self.settings.prefs.all_options || crate::ui::cmdpal::filtering(ui.ctx());
        if all {
            self.modkeys_card(ui);
        }
        if all || self.hunt_going() {
            let on = self.mods.iter().filter(|m| m.enabled).count();
            gw::card_with(ui, "Find the mod that crashes", |_| {}, |ui| self.hunt_mods_row(ui, on));
        }
        if all || self.profile_naming() {
            gw::card_with(ui, "Mod profiles", |_| {}, |ui| self.profiles_row(ui));
        }
        if all {
            let mut acts = Vec::new();
            gw::card_with(ui, "Mods folder", |_| {}, |ui| {
                let on = self.mods.iter().filter(|m| m.enabled).count();
                widgets::setting(ui, "Installed mods", &crate::ui::pages::installed_words(on, self.mods.len()), |ui| {
                    if button(ui, Some(Icon::Folder), "Open folder", false, true).clicked() {
                        acts.push(Act::OpenFolder);
                    }
                    if button(ui, None, "Rescan", false, true).clicked() {
                        acts.push(Act::Rescan);
                    }
                });
            });
            let ctx = ui.ctx().clone();
            let mut todo = None;
            for a in acts {
                self.browse_act(&ctx, a, &mut todo);
            }
        }
        crate::ui::less::foot(ui, &mut self.settings.prefs.all_options);
    }

    /// The picked mod's detail in the panel beside the list (wide windows):
    /// it stays put while the list scrolls.
    pub(in crate::ui) fn mods_detail_panel(&mut self, ui: &mut egui::Ui, rect: Rect) {
        let ctx = ui.ctx().clone();
        if self.modlib.picked.is_none() {
            return;
        }
        let h_id = Id::unique("mods-detail-panel-h");
        let h = ctx.data(|d| d.get_temp::<f32>(h_id)).unwrap_or(rect.height()).min(rect.height());
        let bg = Rect::from_min_size(rect.min, vec2(rect.width(), h));
        ui.painter().rect_filled(bg, g::corner(g::R_GROUP), g::GLASS);
        ui.painter().rect_stroke(bg, g::corner(g::R_GROUP), Stroke::new(1.0, g::white(8)), StrokeKind::Inside);
        let mut acts = Vec::new();
        let out = ui.scope_builder(UiBuilder::new().id_salt("mods-detail").max_rect(rect.shrink(22.0)), |ui| {
            egui::ScrollArea::vertical().id_salt("mods-detail-scroll").auto_shrink([false, true]).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 6.0;
                super::super::padnav::follows(ui, |ui| self.mod_detail(ui, &mut acts, false));
            })
        });
        let used = out.inner.content_size.y.min(out.inner.inner_rect.height()) + 44.0;
        if (used - h).abs() > 0.5 {
            ctx.data_mut(|d| d.insert_temp(h_id, used));
            ctx.request_repaint();
        }
        let mut todo = None;
        for a in acts {
            self.browse_act(&ctx, a, &mut todo);
        }
        if let Some(d) = todo {
            self.apply(&ctx, d);
        }
    }

    /// The picked mod told in full, with what can be done for it.
    /// Under its line (`under`), the name is the line's: only who made it
    /// is said again.
    fn mod_detail(&self, ui: &mut egui::Ui, acts: &mut Vec<Act>, under: bool) {
        match self.modlib.picked.clone() {
            Some(Pick::Mine(k)) => self.mine_detail(ui, &k, acts, under),
            Some(Pick::Checked(name)) => {
                if let Some(v) = vetted::VETTED.iter().find(|v| v.name == name) {
                    self.checked_detail(ui, v, acts, under);
                }
            }
            Some(Pick::Online(id)) => {
                if let Some(e) = self.modlib.entries.iter().find(|e| e.repo.id == id) {
                    self.online_detail(ui, e, acts, under);
                }
            }
            None => {}
        }
    }

    fn mine_detail(&self, ui: &mut egui::Ui, key: &str, acts: &mut Vec<Act>, under: bool) {
        let Some(m) = self.mods.iter().find(|m| mine_key(m) == key) else { return };
        let root = &self.paths.root;
        let checked = vetted_of(m, &self.mods);
        let newer = self.trial.newer();
        let update = crate::ui::pages::newer_for(m, &newer, &root.join("mods"));
        let owner = checked.map_or("", |v| v.repo.split_once('/').map_or("ViceLarp", |(o, _)| o));
        let sign = checked.map_or(lib::Sign::NotTested, lib::vetted_sign);
        let tested = match checked {
            Some(v) => tested_words(sign, Some(v)),
            None => "Not tested: ViceLarp has not checked this file. Mods are native code: keep only ones you trust.".to_owned(),
        };
        detail_head(ui, &m.display, owner, &tested, sign == lib::Sign::Tested, under);
        let mut lines = vec![("Where".to_owned(), crate::ui::pages::mod_row_words(m, root), SOFT)];
        if let Some(v) = checked {
            let found = lib::shelf(&self.modlib.entries).into_iter().find(|(c, _)| lib::same(c, v)).and_then(|(_, at)| at);
            lines.extend(shelf_info(v, found.map(|i| &self.modlib.entries[i]), &self.mods));
            // What it is comes before where it is.
            if let Some(about) = lines.iter().position(|(what, ..)| what == "About") {
                lines[..=about].rotate_right(1);
            }
        }
        if let Some(n) = update {
            lines.push(("Update".to_owned(), n.row_words(), WARN));
        }
        detail_buttons(ui, |ui| {
            let mut on = m.enabled;
            if toggle(ui, &mut on).on_hover_text("On loads it with the game; off keeps its file as .off").changed() {
                acts.push(Act::Toggle(key.to_owned(), on));
            }
            ui.label(RichText::new(if m.enabled { "On" } else { "Off" }).font(g::body(g::FOOTNOTE)).color(g::TEXT_2));
            if let Some(n) = update
                && button(ui, None, "Update", true, true).on_hover_text(n.row_words()).clicked()
            {
                acts.push(Act::Update(n.id, n.repo.clone()));
            }
            let changed = checked.is_some_and(|v| lib::outdated(v, &self.mods, root));
            let (word, tip) = if changed {
                ("Update", "This build comes with a changed one: it goes over yours, on or off as yours is")
            } else {
                ("Reinstall", "Puts back the files ViceLarp checked")
            };
            if let Some(v) = checked
                && button(ui, None, word, changed, true).on_hover_text(tip).clicked()
            {
                acts.push(Act::Do(Do::Install(v)));
            }
            if button(ui, Some(Icon::Folder), "Open folder", false, true)
                .on_hover_text("Its folder in Explorer: delete its file there to remove it")
                .clicked()
            {
                acts.push(Act::OpenFolder);
            }
        });
        detail_lines(ui, &lines);
    }

    fn checked_detail(&self, ui: &mut egui::Ui, v: &'static Vetted, acts: &mut Vec<Act>, under: bool) {
        let busy = self.tool.is_busy() || self.game.phase().busy();
        let title = self.tool.title();
        let getting = self.tool.is_busy().then_some(title.as_str());
        let found = lib::shelf(&self.modlib.entries).into_iter().find(|(c, _)| lib::same(c, v)).and_then(|(_, at)| at);
        let found = found.map(|i| &self.modlib.entries[i]);
        let row = Row::shelf(v, found);
        let state = RowState::of(v, &self.mods, &self.paths.root, busy, getting);
        let sign = lib::vetted_sign(v);
        detail_head(ui, v.name, row.owner, &tested_words(sign, Some(v)), sign == lib::Sign::Tested, under);
        if let (Some((_, why)), false) = (&state.blocked, state.getting) {
            warn_line(ui, why);
        }
        detail_buttons(ui, |ui| {
            for a in &state.actions {
                match *a {
                    Action::Install | Action::Reinstall => {
                        let (words, strong) = state.install_words(*a == Action::Install);
                        let free = state.blocked.is_none() && !state.getting;
                        let tip = state.blocked.as_ref().map_or(state.install_tip.as_str(), |(_, why)| why.as_str());
                        if button(ui, None, words, strong, free).on_hover_text(tip).clicked() {
                            acts.push(Act::Do(Do::Install(v)));
                        }
                    }
                    Action::Switch(target) => {
                        let mut on = !target;
                        if toggle(ui, &mut on).on_hover_text("On loads it with the game; off keeps its files as .off").changed() {
                            acts.push(Act::Do(Do::Switch(v, on)));
                        }
                        ui.label(RichText::new(if !target { "On" } else { "Off" }).font(g::body(g::FOOTNOTE)).color(g::TEXT_2));
                    }
                    Action::OpenPage | Action::CopyLink => {}
                }
            }
            link_buttons(ui, row.url.as_deref(), acts);
        });
        detail_lines(ui, &shelf_info(v, found, &self.mods));
    }

    fn online_detail(&self, ui: &mut egui::Ui, e: &Entry, acts: &mut Vec<Act>, under: bool) {
        let smart = self.trial_smart(e);
        let sign = lib::sign(e, self.trial.live(e));
        detail_head(ui, e.repo.name(), e.repo.owner(), &tested_words(sign, None), false, under);
        if let Some(why) = &smart.failed {
            bad_line(ui, why);
        }
        let id = e.repo.id;
        let repo = e.repo.full_name.clone();
        let why = smart.blocked.clone();
        detail_buttons(ui, |ui| {
            if let Some(words) = &smart.busy {
                ui.label(RichText::new(words).font(g::body(g::FOOTNOTE)).color(g::TEXT_2));
                if words.starts_with("Downloading")
                    && button(ui, None, "Stop", false, true).on_hover_text("Stop the download; nothing is installed").clicked()
                {
                    acts.push(Act::Do(Do::CancelDownload));
                }
            } else if let Some((on, tag, _)) = &smart.installed {
                let mut now = *on;
                if toggle(ui, &mut now).on_hover_text("On loads it with the game; off keeps its files as .off").changed() {
                    acts.push(Act::Do(Do::SwitchMod(id, now)));
                }
                ui.label(RichText::new(if *on { "On" } else { "Off" }).font(g::body(g::FOOTNOTE)).color(g::TEXT_2));
                if let Some(newer) = &smart.update {
                    let tip = why.clone().unwrap_or_else(|| format!("{tag} is installed; {newer} is out. It goes on trial again, with a new checkpoint"));
                    if button(ui, None, "Update", true, why.is_none()).on_hover_text(tip).clicked() {
                        acts.push(Act::Do(Do::Download(id, repo.clone())));
                    }
                }
                if button(ui, None, "Remove", false, true)
                    .on_hover_text("Moves its files to mods-removed\\ beside the launcher: nothing is deleted")
                    .clicked()
                {
                    acts.push(Act::Do(Do::RemoveMod(id)));
                }
            } else {
                if smart.gone
                    && button(ui, None, "Forget", false, true)
                        .on_hover_text("Its files are gone from mods\\: take it off the launcher's list")
                        .clicked()
                {
                    acts.push(Act::Do(Do::RemoveMod(id)));
                }
                let tip = why.clone().unwrap_or_else(|| {
                    "Asks GitHub for its newest release and downloads it into a quarantine folder. \
                     Nothing is installed before you have seen what it is and confirmed"
                        .to_owned()
                });
                if button(ui, None, "Download", true, why.is_none()).on_hover_text(tip).clicked() {
                    acts.push(Act::Do(Do::Download(id, repo.clone())));
                }
            }
            link_buttons(ui, Some(&e.repo.url()), acts);
            if smart.busy.is_none()
                && button(ui, None, "Ask GitHub again", false, true)
                    .on_hover_text("One question to GitHub about this mod's releases, with no account")
                    .clicked()
            {
                acts.push(Act::Do(Do::AskAgain(id, repo.clone())));
            }
        });
        detail_lines(ui, &self.trial_info(e));
    }

    /// Does what the list or the detail asked for.
    fn browse_act(&mut self, ctx: &egui::Context, a: Act, todo: &mut Option<Do>) {
        match a {
            Act::Pick(p, clicked) => {
                // A mod of the online library picked by a click: GitHub is
                // asked once about its releases, as Info did.
                if clicked
                    && let Pick::Online(id) = &p
                    && let Some(repo) = self.modlib.entries.iter().find(|e| e.repo.id == *id).map(|e| e.repo.full_name.clone())
                {
                    self.trial_ask(*id, &repo, false, false);
                }
                self.modlib.picked = Some(p);
            }
            Act::Do(d) => *todo = Some(d),
            Act::Toggle(key, on) => {
                if self.mods_held(ctx) {
                    return;
                }
                if let Some(m) = self.mods.iter().find(|m| mine_key(m) == key).cloned() {
                    let switched = modman::set_enabled(&m, on);
                    if let Some(why) = modman::switch_failed(&m.display, &switched) {
                        self.toast(ctx, Icon::Info, BAD, why);
                    }
                }
                self.refresh_mods();
            }
            Act::Update(id, repo) => self.trial_download(ctx, id, &repo),
            Act::OpenFolder => {
                let dir = self.mods_folder();
                Self::open_folder(&dir);
            }
            Act::Rescan => self.refresh_mods(),
        }
    }
}

/// One line of the list: its monogram, name, word and switch; lit when
/// picked or under the pointer; a click picks it.
fn paint_line(ui: &mut egui::Ui, line: &Line, picked: bool, first: bool, acts: &mut Vec<Act>) {
    let width = ui.available_width();
    let (rect, response) = ui.allocate_exact_size(vec2(width, LINE_H), Sense::click());
    if !ui.is_rect_visible(rect) {
        return;
    }
    let p = ui.painter().clone();
    if !first {
        p.rect_filled(Rect::from_min_max(pos2(rect.left() + 48.0, rect.top()), pos2(rect.right(), rect.top() + 1.0)), 0.0, g::SEPARATOR);
    }
    let over = response.hovered();
    if picked || over {
        let lit = rect.shrink2(vec2(0.0, 3.0)).expand2(vec2(g::GROUP_PAD - 6.0, 0.0));
        p.rect_filled(lit, g::corner(g::R_CONTROL), g::white(if picked { 12 } else { 5 }));
        if picked {
            let bar = Rect::from_min_size(pos2(lit.left() + 3.0, lit.top() + 12.0), vec2(3.0, lit.height() - 24.0));
            p.rect_filled(bar, g::corner(2.0), g::accent());
        }
    }
    let tile = Rect::from_min_size(pos2(rect.left(), rect.center().y - 16.0), vec2(32.0, 32.0));
    let tint = if line.word == "Tested" { g::TIDE } else { g::TEXT_2 };
    rows::paint_monogram(&p, tile, &line.name, tint);

    // The switch at the right, then its word, then the name.
    let mut right = rect.right();
    if let Some(on) = line.switch {
        let slot = Rect::from_min_max(pos2(right - 56.0, rect.top()), pos2(right, rect.bottom()));
        let mut c = ui.new_child(UiBuilder::new().id_salt(("mod-line-switch", line.name.as_str())).max_rect(slot).layout(Layout::right_to_left(Align::Center)));
        let mut now = on;
        if toggle(&mut c, &mut now).changed() {
            acts.push(switch_act(&line.pick, now));
        }
        right = slot.left() - 8.0;
    }
    let ink = if line.word == "Warning" { g::SODIUM } else { g::TEXT_2 };
    let word = p.layout_no_wrap(line.word.clone(), g::body(g::FOOTNOTE), ink);
    let word_x = right - word.size().x;
    p.galley(pos2(word_x, rect.center().y - word.size().y / 2.0), word, ink);
    let name_x = tile.right() + 14.0;
    let name_w = (word_x - name_x - 16.0).max(40.0);
    let mut job = egui::text::LayoutJob::simple_singleline(line.name.clone(), g::strong(g::BODY), g::TEXT);
    job.wrap = egui::text::TextWrapping::truncate_at_width(name_w);
    let name = p.layout_job(job);
    p.galley(pos2(name_x, rect.center().y - name.size().y / 2.0), name, g::TEXT);
    let response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, picked, line.name.as_str()));
    if response.clicked() {
        acts.push(Act::Pick(line.pick.clone(), true));
    }
}

/// What a line's switch does, by what the line is.
fn switch_act(pick: &Pick, on: bool) -> Act {
    match pick {
        Pick::Mine(key) => Act::Toggle(key.clone(), on),
        Pick::Checked(name) => match vetted::VETTED.iter().find(|v| v.name == *name) {
            Some(v) => Act::Do(Do::Switch(v, on)),
            None => Act::Rescan,
        },
        Pick::Online(id) => Act::Do(Do::SwitchMod(*id, on)),
    }
}

/// The detail's head: the monogram, the name and who made it, then tested
/// or not in plain words.
fn detail_head(ui: &mut egui::Ui, name: &str, owner: &str, tested: &str, good: bool, under: bool) {
    if under {
        if !owner.is_empty() {
            ui.label(RichText::new(format!("by {owner}")).font(g::body(g::FOOTNOTE)).color(g::TEXT_2));
        }
    } else {
        detail_name(ui, name, owner, good);
    }
    ui.add_space(4.0);
    let ink = if good { g::SIGNAL } else { g::SODIUM };
    ui.add(Label::new(RichText::new(tested).font(g::strong(g::FOOTNOTE)).color(ink)).wrap());
    ui.add_space(6.0);
}

/// The panel's head: the monogram, the name and who made it.
fn detail_name(ui: &mut egui::Ui, name: &str, owner: &str, good: bool) {
    ui.horizontal(|ui| {
        let (tile, _) = ui.allocate_exact_size(vec2(48.0, 48.0), Sense::hover());
        rows::paint_monogram(ui.painter(), tile, name, if good { g::TIDE } else { g::TEXT_2 });
        ui.add_space(6.0);
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            ui.add(Label::new(RichText::new(name).font(g::display(22.0)).color(g::TEXT)).truncate());
            if !owner.is_empty() {
                ui.label(RichText::new(format!("by {owner}")).font(g::body(g::FOOTNOTE)).color(g::TEXT_2));
            }
        });
    });
}

/// The detail's facts under its buttons: each what it is, and its words
/// beside it (under it in a narrow panel).
fn detail_lines(ui: &mut egui::Ui, lines: &[(String, String, Color32)]) {
    let names = ui.available_width() >= FACTS_BESIDE;
    for (what, words, ink) in lines {
        // The Tested line is the head's.
        if what == "Tested" {
            continue;
        }
        let ink = if *ink == SOFT || *ink == WEAK { g::TEXT_2 } else { *ink };
        let value = |ui: &mut egui::Ui| ui.add(Label::new(RichText::new(words).font(g::body(g::FOOTNOTE + 0.5)).color(ink)).wrap());
        // What the mod is reads as a line of its own, no name before it.
        if what == "About" {
            value(ui);
            ui.add_space(6.0);
            continue;
        }
        if !names {
            ui.add_space(2.0);
            ui.label(RichText::new(what).font(g::strong(g::CAPTION)).color(g::TEXT_3));
            value(ui);
            continue;
        }
        // The name in a column of its own, its value beside it, both on the
        // value's first line.
        let top = ui.cursor().min;
        let name = ui.painter().layout_no_wrap(what.clone(), g::body(g::FOOTNOTE + 0.5), g::TEXT_3);
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            let (at, response) = ui.allocate_exact_size(vec2(FACT_NAME, name.size().y), Sense::hover());
            response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, what.clone()));
            ui.painter().galley(pos2(at.left(), top.y), name, g::TEXT_3);
            ui.vertical(value);
        });
        ui.add_space(3.0);
    }
}

/// The narrowest panel with the facts' names beside their values.
const FACTS_BESIDE: f32 = 280.0;
/// The column the names stand in.
const FACT_NAME: f32 = 78.0;

/// The detail's buttons under its head, wrapping as the panel's width
/// asks, then a rule above the facts.
fn detail_buttons(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui)) {
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(10.0, 10.0);
        add(ui);
    });
    ui.add_space(10.0);
    let r = ui.available_rect_before_wrap();
    ui.painter().hline(r.x_range(), r.top(), Stroke::new(1.0, g::SEPARATOR));
    ui.add_space(8.0);
}

/// GitHub and Copy link, for a mod with a page.
fn link_buttons(ui: &mut egui::Ui, url: Option<&str>, acts: &mut Vec<Act>) {
    let Some(url) = url else { return };
    if button(ui, Some(Icon::Globe), "GitHub", false, true).on_hover_text(url).clicked() {
        acts.push(Act::Do(Do::Open(url.to_owned())));
    }
    if widgets::copy_button(ui, "Copy link", false, true).on_hover_text(url).clicked() {
        acts.push(Act::Do(Do::Copy(url.to_owned())));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_arrow_keys_step_through_the_list_and_stop_at_its_ends() {
        assert_eq!(step(None, 0, true), None);
        assert_eq!(step(None, 5, true), Some(0));
        assert_eq!(step(None, 5, false), Some(0));
        assert_eq!(step(Some(0), 5, true), Some(1));
        assert_eq!(step(Some(4), 5, true), Some(4), "held at the last");
        assert_eq!(step(Some(0), 5, false), Some(0), "held at the first");
        assert_eq!(step(Some(3), 5, false), Some(2));
        assert_eq!(step(Some(9), 5, false), Some(4), "a list that got shorter");
        for n in 1..40 {
            let mut at = None;
            for _ in 0..n + 3 {
                at = step(at, n, true);
            }
            assert_eq!(at, Some(n - 1));
        }
    }

    #[test]
    fn the_search_takes_every_word_in_any_case() {
        assert!(matches("", "Kerosene"));
        assert!(matches("POLICE duty", "GG Police: go on duty"));
        assert!(!matches("police menu", "GG Police: go on duty"));
    }

    /// Each line says one short word of how its mod stands, and a mod
    /// ViceLarp checked but never ran in the game is not called tested.
    #[test]
    fn each_line_has_one_short_word() {
        let named = |n: &str| vetted::VETTED.iter().find(|v| v.name == n).expect("listed");
        assert_eq!(mine_word(true, Some(named("Kerosene"))), "Update");
        assert_eq!(mine_word(false, Some(named("Kerosene"))), "Tested");
        assert_eq!(mine_word(false, Some(named("GG Police"))), "Not tested");
        assert_eq!(mine_word(false, None), "Not tested");
        assert_eq!(checked_word(lib::Installed::No, named("Kerosene")), "Not installed");
        assert_eq!(checked_word(lib::Installed::On, named("GG Police")), "Not tested");
        assert_eq!(checked_word(lib::Installed::Off, named("GG Extras")), "Tested");
        let smart = Smart::default();
        assert_eq!(online_word(&smart, lib::Sign::NotTested), "Not tested");
        let trial = Smart { installed: Some((true, "v1".into(), Some("On trial: 1 of 3 clean runs".into()))), ..Smart::default() };
        assert_eq!(online_word(&trial, lib::Sign::NotTested), "On trial");
        let busy = Smart { busy: Some("Downloading 2 of 9 MB".into()), ..Smart::default() };
        assert_eq!(online_word(&busy, lib::Sign::NotTested), "Downloading");
        // A scan's sign in one word; its reasons are the detail's.
        use crate::sandboxed::Verdict;
        let scanned = |v| online_word(&Smart::default(), lib::Sign::Scanned(v));
        assert_eq!(scanned(Verdict::Warning("uses F5, which the game uses for back on foot")), "Warning");
        assert_eq!(scanned(Verdict::Checked), "Scanned");
        assert_eq!(scanned(Verdict::NothingToInstall), "No file");
        assert_eq!(scanned(Verdict::Tool), "Tool");
        assert_eq!(scanned(Verdict::NeedsFile), "Needs a file");
        assert!(tested_words(lib::Sign::Scanned(Verdict::Warning("starts other programs")), None).starts_with("Warning: it starts other programs."));
        assert!(tested_words(lib::Sign::NotTested, Some(named("GG Police"))).starts_with("Not tested: not run in the game yet."));
        assert!(tested_words(lib::Sign::Tested, Some(named("Kerosene"))).starts_with("Tested: run in the game"));
        assert!(tested_words(lib::Sign::NotTested, None).starts_with("Not tested. Not checked by ViceLarp."));
        for w in ["Update", "Tested", "Not tested", "Not installed", "On trial", "Installed", "Files gone", "Downloading", "Asking GitHub", "Warning", "Scanned", "No file", "Tool", "Needs a file"] {
            assert!(w.len() <= 14, "{w}");
        }
        // A row's helper text fits its line.
        for w in [MENU_ON, MENU_OFF] {
            assert!(w.chars().count() <= 60, "{w}");
        }
    }
}
