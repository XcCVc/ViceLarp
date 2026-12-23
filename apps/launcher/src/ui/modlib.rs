//! The Mods page: the mod library ([`crate::modlib`]). Its head counts the
//! mods checked, installed and on, with "Add a mod file you downloaded…"
//! under it (`ui/modfile.rs`); then the shelf of mods ViceLarp checked
//! itself, which install, switch and reinstall from here; then, in a
//! section of its own with Refresh, every other mod GitHub's search found,
//! by search, category, order and "Tested only", each with its sign and a
//! link to its page.
//!
//! Every row is a card of its own: name and owner, what it is, when it
//! was last updated, its special warning (`crate::modwarn`), and its
//! actions in fixed slots that line up from row to row: a spare (Remove,
//! Forget, Stop), the switch, Install (Download, Update), Info and GitHub. Info
//! unfolds a panel under the row. A tested mod installs as before, pinned
//! and built by ViceLarp; any other installs on trial (`ui/modtrial.rs`).
//!
//! The list draws only the rows in view, so a long one costs no more than
//! a short one.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use eframe::egui::{
    self, Align, Color32, Id, Label, Layout, Rect, RichText, Sense, Stroke, StrokeKind, UiBuilder,
    pos2, vec2,
};

use super::pages::progress;
use super::theme::*;
use super::widgets::{
    self, Icon, bad_line, button, button_wide, caps_job, focus_ring, icon_line, ok_line, paint_icon,
    toggle, warn_line,
};
use super::modtrial::{self, Smart};
use super::{App, anim};
use crate::fmt;
use crate::modlib::{self as lib, Action, Entry, Needs, Outcome, Query, Sort};
use crate::modman;
use crate::motion;
use crate::ready;
use crate::run::Wake;
use crate::vetted::{self, Source, Vetted};

mod browse;
mod glassview;

/// A row of the list, and of the shelf.
const ROW_H: f32 = 92.0;
/// The column the sign sits in, at a row's left.
const SIGN_W: f32 = 104.0;

/// The library as the page shows it, and its refresh.
#[derive(Default)]
pub(super) struct ModLib {
    /// The mods the cache holds, most stars first.
    pub(super) entries: Vec<Entry>,
    /// When the cache was written (seconds since 1970); `None`: no cache.
    written: Option<u64>,
    /// The cache read, or where it is.
    source: PathBuf,
    query: Query,
    /// The sort as the segmented control holds it.
    sort_key: String,
    /// The rows for `shown_for`: places in `entries`.
    shown: Vec<usize>,
    shown_for: Option<Query>,
    /// The refresh under way, or how the last ended (this session).
    status: Arc<Mutex<lib::Status>>,
    was_busy: bool,
    /// Whether this session looked at the cache's age on the Mods page.
    looked: bool,
    /// The list was missing or a day old at that look: Refresh is offered
    /// (its button lit) until a refresh brings a new one.
    old: bool,
    /// The installs' state the rows were worked out for (`TrialView::version`).
    shown_version: u64,
    /// Glass: which mods the list holds, the one picked, and whether the
    /// page was drawn once (`browse`).
    filter: browse::Filter,
    picked: Option<browse::Pick>,
    started: bool,
}

impl ModLib {
    /// Reads the cache at `path`.
    pub(super) fn load(&mut self, path: &Path) {
        self.source = path.to_path_buf();
        let text = std::fs::read_to_string(path).unwrap_or_default();
        self.entries = lib::library(lib::parse(&text));
        let now = std::time::SystemTime::now();
        self.written = lib::cache_age(path, now).map(|age| fmt::now().saturating_sub(age));
        self.shown_for = None;
        if self.sort_key.is_empty() {
            self.sort_key = "stars".into();
        }
    }

    /// How old the cache is, in seconds (`None`: there is none).
    pub(super) fn age(&self) -> Option<u64> {
        self.written.map(|w| fmt::now().saturating_sub(w))
    }

    pub(super) fn busy(&self) -> bool {
        self.status.lock().is_ok_and(|s| s.busy)
    }

    fn status(&self) -> lib::Status {
        self.status.lock().map(|s| s.clone()).unwrap_or_default()
    }

    /// Asks GitHub again on a thread of its own, into the cache; a refresh
    /// already under way is left to finish. The preview never asks.
    pub(super) fn refresh(&mut self, wake: Wake) {
        {
            let Ok(mut s) = self.status.lock() else {
                return;
            };
            if s.busy {
                return;
            }
            *s = lib::Status {
                busy: true,
                ..lib::Status::default()
            };
        }
        let status = Arc::clone(&self.status);
        let to = self.source.clone();
        let spawned = std::thread::Builder::new()
            .name("mod-library".into())
            .spawn(move || {
                #[cfg(feature = "preview")]
                let outcome = {
                    let _ = to;
                    Outcome::Failed("the preview does not ask GitHub".into())
                };
                #[cfg(not(feature = "preview"))]
                let outcome = lib::fetch(&to, |line| {
                    if let Ok(mut s) = status.lock() {
                        s.follow(line);
                    }
                    wake();
                });
                if let Ok(mut s) = status.lock() {
                    s.busy = false;
                    s.outcome = Some(outcome);
                }
                wake();
            });
        if spawned.is_err()
            && let Ok(mut s) = self.status.lock()
        {
            s.busy = false;
            s.outcome = Some(Outcome::Failed("could not start a thread".into()));
        }
    }

    /// The page's first look this session: the list is the cache as it is,
    /// and one missing or a day old is offered for Refresh. GitHub is
    /// asked only when Refresh is pressed.
    fn first_look(&mut self) {
        if !self.looked {
            self.looked = true;
            self.old = lib::is_old(self.age());
        }
    }

    /// Works out the rows for the page's query again, only when it changed.
    fn update_shown(&mut self, trial: &modtrial::TrialView) {
        if self.shown_for.as_ref() != Some(&self.query) || self.shown_version != trial.version {
            self.shown = lib::select_with(&self.entries, &self.query, |e| trial.known(e));
            self.shown_for = Some(self.query.clone());
            self.shown_version = trial.version;
        }
    }
}

/// What a row asked for, done once the page is drawn.
enum Do {
    Install(&'static Vetted),
    Switch(&'static Vetted, bool),
    Open(String),
    Copy(String),
    Refresh,
    /// Info pressed on the row with this key; the mod to ask GitHub about.
    Info(u64, Option<String>),
    AskAgain(u64, String),
    Download(u64, String),
    CancelDownload,
    SwitchMod(u64, bool),
    RemoveMod(u64),
}

/// What a row shows: an entry of the list, or of the shelf.
struct Row<'a> {
    key: Id,
    name: &'a str,
    owner: &'a str,
    about: &'a str,
    stars: Option<u32>,
    pushed: u64,
    license: &'a str,
    needs: Needs,
    vetted: Option<&'static Vetted>,
    /// Its sign, and the sign's tooltip.
    sign: lib::Sign,
    sign_tip: String,
    url: Option<String>,
    /// The Info panel's key: the repository's id, or one made of the name.
    info: u64,
    /// `owner/name`, for a mod that is not tested: what GitHub is asked.
    repo: Option<&'a str>,
}

/// A key for a shelf row the search did not find.
fn shelf_key(name: &str) -> u64 {
    name.bytes().fold(0xcbf2_9ce4_8422_2325u64, |h, b| (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)) | (1 << 63)
}

impl<'a> Row<'a> {
    fn of(e: &'a Entry, live: crate::sandboxed::Live) -> Self {
        let sign = lib::sign(e, live);
        Self {
            key: Id::unique(("modlib-row", e.repo.id)),
            name: e.repo.name(),
            owner: e.repo.owner(),
            about: &e.repo.description,
            stars: Some(e.repo.stars),
            pushed: e.repo.pushed,
            license: e.repo.license_words(),
            needs: e.needs,
            vetted: e.vetted,
            sign_tip: lib::sign_tip(e, sign),
            sign,
            url: Some(e.repo.url()),
            info: e.repo.id,
            repo: (!e.tested()).then_some(e.repo.full_name.as_str()),
        }
    }

    /// A tested mod on the shelf: in V2's words, with what the search
    /// found of it when it found it.
    fn shelf(v: &'static Vetted, found: Option<&'a Entry>) -> Self {
        let owner = v.repo.split_once('/').map_or("ViceLarp", |(o, _)| o);
        let mut row = match found {
            Some(e) => Row::of(e, crate::sandboxed::Live::default()),
            None => Row {
                key: Id::unique(("modlib-shelf", v.name)),
                name: v.name,
                owner,
                about: v.what,
                stars: None,
                pushed: 0,
                license: v.license,
                needs: Needs::of_vetted(v.needs),
                vetted: Some(v),
                sign: lib::vetted_sign(v),
                sign_tip: String::new(),
                url: (!v.repo.is_empty()).then(|| lib::repo_url(v.repo)),
                info: shelf_key(v.name),
                repo: None,
            },
        };
        row.info = shelf_key(v.name);
        row.key = Id::unique(("modlib-shelf", v.name));
        row.name = v.name;
        row.about = v.what;
        row.license = v.license;
        row.vetted = Some(v);
        row.sign = lib::vetted_sign(v);
        row.sign_tip = lib::tested_tip(v);
        row
    }
}

impl App {
    /// Reads the library's cache: the preview's own copy when it is given
    /// one (`LARPCITY_PREVIEW_MODLIB`), else `modlib.tsv` beside
    /// `launcher.ini`.
    pub(super) fn load_modlib(&mut self) {
        #[cfg(feature = "preview")]
        if let Some(path) = std::env::var_os("LARPCITY_PREVIEW_MODLIB") {
            self.modlib.load(Path::new(&path));
            return;
        }
        let path = lib::cache_path(&self.paths.root);
        self.modlib.load(&path);
    }

    /// At start the cache is only read: GitHub is asked only when Refresh
    /// is pressed on the Mods page, never by a start or by opening the page.
    pub(super) fn modlib_at_start(&mut self) {
        self.load_modlib();
    }

    /// Once a frame: when a refresh ends, the cache is read again and the
    /// player told.
    pub(super) fn poll_modlib(&mut self, ctx: &egui::Context) {
        let busy = self.modlib.busy();
        if self.modlib.was_busy && !busy {
            match self.modlib.status().outcome {
                Some(Outcome::Saved(_)) => {
                    let path = self.modlib.source.clone();
                    self.modlib.load(&path);
                    self.modlib.old = false;
                    let n = self.modlib.entries.len();
                    self.toast(
                        ctx,
                        Icon::Check,
                        GOOD,
                        format!("Mod library updated: {n} mods"),
                    );
                }
                Some(Outcome::Limited(_)) => {
                    self.toast(
                        ctx,
                        Icon::Warn,
                        WARN,
                        "GitHub asks to wait before searching again",
                    );
                }
                Some(Outcome::Failed(_)) | None => {
                    self.toast(ctx, Icon::Info, WEAK, "Couldn't update the mod library");
                }
            }
        }
        self.modlib.was_busy = busy;
    }

    pub(super) fn mods_page(&mut self, ui: &mut egui::Ui) {
        let mut todo: Option<Do> = None;
        // Opening the page asks GitHub nothing: Refresh does.
        self.modlib.first_look();
        if self.settings.mod_menu && !self.mods_scanned {
            self.refresh_mods();
        }
        self.library_head(ui);
        // Glass has the button beside its filters (`browse`).
        if !super::glass::on() {
            self.modfile_row(ui);
        }
        // Autopilot for mods (Glass): a mod that came on before a crash or
        // a slower run, with its Turn off and Undo.
        self.modwatch_card(ui);
        // Glass: one list of your mods, the checked ones or the online
        // library, and the picked one's detail (`browse`). Classic has your
        // mods on Play, then the shelf and the library here.
        if super::glass::on() {
            self.browse(ui, &mut todo);
        } else {
            self.shelf(ui, &mut todo);
            self.library_list(ui, &mut todo);
        }
        if let Some(d) = todo {
            self.apply(ui.ctx(), d);
        }
    }

    /// The page's head: the mods, and how many are installed and on.
    fn library_head(&mut self, ui: &mut egui::Ui) {
        let shelf = lib::tally(vetted::VETTED.iter().map(|v| lib::installed(&lib::files_of(v, &self.mods))));
        let library = lib::tally(self.trial_installed());
        let updates = vetted::VETTED.iter().filter(|v| lib::outdated(v, &self.mods, &self.paths.root)).count();
        let sub = lib::head_words(vetted::VETTED.len(), shelf.0 + library.0, shelf.1 + library.1, updates);
        super::pages::header(ui, "Mods", &sub);
    }

    /// The shelf: every mod V2 checked, found by the search or not.
    fn shelf(&mut self, ui: &mut egui::Ui, todo: &mut Option<Do>) {
        let shelf = lib::shelf(&self.modlib.entries);
        let busy = self.tool.is_busy() || self.game.phase().busy();
        let mod_menu = self.settings.mod_menu;
        let root = self.paths.root.clone();
        let mods = self.mods.clone();
        let tool_title = self.tool.title();
        let getting = self.tool.is_busy().then_some(tool_title);
        let entries = &self.modlib.entries;
        let (open_now, closing) = (self.trial.open, self.trial.closing);
        section(
            ui,
            "Checked by ViceLarp",
            |ui| {
                ui.label(
                    RichText::new(format!("{} mods", shelf.len()))
                        .size(12.5)
                        .color(WEAK),
                )
                .on_hover_text("Read and built by ViceLarp itself. Info says exactly what was checked.");
            },
            |ui| {
                if !mod_menu {
                    warn_line(
                        ui,
                        if super::glass::on() {
                            "Mods are off: Mod Menu (GG Engine) under Your mods is the switch that loads them."
                        } else {
                            "Mods are off: Mod Menu (GG Engine) on the Mods card is the switch that loads them."
                        },
                    );
                    ui.add_space(8.0);
                }
                ui.spacing_mut().item_spacing.y = 0.0;
                for &(v, at) in &shelf {
                    let found = at.map(|i| &entries[i]);
                    let row = Row::shelf(v, found);
                    let state = RowState::of(v, &mods, &root, busy, getting.as_deref());
                    let smart = shelf_smart(v, found, &mods);
                    let open = panel(ui.ctx(), open_now, closing, row.info);
                    if let Some(d) = paint_row(ui, &row, Some(&state), &smart, open_now == Some(row.info)) {
                        *todo = Some(d);
                    }
                    if open > 0.0 {
                        let lines = shelf_info(v, found, &mods);
                        let url = row.url.clone();
                        modtrial::info_panel(ui, row.info, open, &lines, |ui| info_buttons(ui, url.as_deref(), None, todo));
                    }
                }
                rule_below(ui);
            },
        );
    }

    /// The list: filters, then the rows in view.
    fn library_list(&mut self, ui: &mut egui::Ui, todo: &mut Option<Do>) {
        let busy = self.tool.is_busy() || self.game.phase().busy();
        let root = self.paths.root.clone();
        let mods = self.mods.clone();
        let tool_title = self.tool.title();
        let getting = self.tool.is_busy().then_some(tool_title);
        let total = self.modlib.entries.len();
        let counts = lib::counts(&self.modlib.entries);
        let refreshing = self.modlib.busy();
        let status = self.modlib.status();
        let written = self.modlib.written;
        let old = self.modlib.old;
        let (open_now, closing) = (self.trial.open, self.trial.closing);
        // The rows in view, worked out below, then drawn with what the app knows of each.
        let mut view: Option<(usize, usize, f32, f32)> = None;
        self.modlib.update_shown(&self.trial);
        let lib_state = &mut self.modlib;
        let mut refresh = false;
        let mut refresh_empty = false;
        section(
            ui,
            "More mods from GitHub",
            |ui| {
                // In Glass the empty list has Refresh in its own place.
                if !(super::glass::on() && total == 0) {
                    refresh = refresh_button(ui, &status, total == 0 || old);
                }
                if total > 0 {
                    ui.label(
                        RichText::new(format!("{total} mods"))
                            .size(12.5)
                            .color(WEAK),
                    );
                }
            },
            |ui| {
                if total == 0 && super::glass::on() {
                    refresh_empty = glassview::empty(ui, &status, refreshing);
                    return;
                }
                refresh_status(ui, &status, written, total);
                if total == 0 {
                    empty_state(ui, refreshing);
                    return;
                }
                ui.add_space(4.0);
                // Category, then search, order and "Tested only".
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
                    if filter_chip(ui, "All", total, lib_state.query.category.is_none()).clicked() {
                        lib_state.query.category = None;
                    }
                    for (c, n) in &counts {
                        if *n == 0 {
                            continue;
                        }
                        let on = lib_state.query.category == Some(*c);
                        if filter_chip(ui, c.label(), *n, on).clicked() {
                            lib_state.query.category = if on { None } else { Some(*c) };
                        }
                    }
                });
                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 12.0;
                    let w = (ui.available_width() - 470.0).clamp(180.0, 420.0);
                    ui.add(
                        egui::TextEdit::singleline(&mut lib_state.query.text)
                            .id_salt("modlib-search")
                            .desired_width(w)
                            .margin(vec2(10.0, 7.0))
                            .hint_text("Search names, owners and words"),
                    );
                    if widgets::segmented(
                        ui,
                        "modlib-sort",
                        &mut lib_state.sort_key,
                        &[
                            ("stars", "Stars", None),
                            ("updated", "Recently updated", None),
                            ("name", "Name", None),
                        ],
                    )
                    .changed()
                    {
                        lib_state.query.sort = match lib_state.sort_key.as_str() {
                            "updated" => Sort::Updated,
                            "name" => Sort::Name,
                            _ => Sort::Stars,
                        };
                    }
                });
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 10.0;
                    toggle(ui, &mut lib_state.query.tested_only)
                        .on_hover_text("Only the mods ViceLarp checked and ran in the game");
                    ui.label(RichText::new("Tested only").size(13.0).color(SOFT));
                    ui.add_space(10.0);
                    toggle(ui, &mut lib_state.query.installed_only)
                        .on_hover_text("Only the mods installed from this library");
                    ui.label(RichText::new("Installed").size(13.0).color(SOFT));
                    ui.add_space(10.0);
                    toggle(ui, &mut lib_state.query.download_only)
                        .on_hover_text("Only the mods GitHub was asked about (Info) and has a file for");
                    ui.label(RichText::new("Has a download").size(13.0).color(SOFT));
                });
                ui.add_space(6.0);
                let shown_n = lib_state.shown.len();
                ui.label(
                    RichText::new(if shown_n == total {
                        format!("Showing all {total}")
                    } else {
                        format!("Showing {shown_n} of {total}")
                    })
                    .size(12.0)
                    .color(WEAK),
                );
                ui.add_space(6.0);
                if shown_n == 0 {
                    icon_line(
                        ui,
                        Icon::Info,
                        "Nothing matches: try fewer words or another category.",
                        WEAK,
                    );
                    return;
                }

                // Only the rows in view are drawn; the space of the others
                // is kept. An open Info panel makes its row taller.
                let top = ui.cursor().top() + if super::glass::on() { glassview::LIST_SHIFT } else { 0.0 };
                let clip = ui.clip_rect();
                let extras: Vec<(usize, f32)> = [open_now, closing]
                    .into_iter()
                    .flatten()
                    .filter_map(|key| {
                        let at = lib_state.shown.iter().position(|&i| lib_state.entries[i].repo.id == key)?;
                        let t = panel(ui.ctx(), open_now, closing, key);
                        Some((at, modtrial::panel_height(ui.ctx(), key) * t))
                    })
                    .collect();
                view = Some(lib::rows_in_view(clip.top() - top, clip.bottom() - top, shown_n, ROW_H, &extras));
            },
        );
        if refresh || refresh_empty {
            *todo = Some(Do::Refresh);
        }
        let Some((first, last, above, below)) = view else {
            return;
        };
        // Outside the section's closure: each row asks the app what it knows.
        let shown: Vec<usize> = self.modlib.shown[first..last.max(first)].to_vec();
        ui.spacing_mut().item_spacing.y = 0.0;
        let glass = super::glass::on();
        // The section left its 40 of space under the filters: the rows sit in it.
        // (In Glass, its gap: the rows are a list of their own just under.)
        ui.add_space(if glass { 8.0 - super::glass::widgets::SECTION_GAP } else { -40.0 });
        let rows = |ui: &mut egui::Ui| {
            if above > 0.0 {
                ui.add_space(above);
            }
            for i in shown {
                let e = self.modlib.entries[i].clone();
                let row = Row::of(&e, self.trial.live(&e));
                let state = e.vetted.map(|v| RowState::of(v, &mods, &root, busy, getting.as_deref()));
                let smart = self.trial_smart(&e);
                let open = panel(ui.ctx(), open_now, closing, row.info);
                if let Some(d) = paint_row(ui, &row, state.as_ref(), &smart, open_now == Some(row.info)) {
                    *todo = Some(d);
                }
                if open > 0.0 {
                    let lines = self.trial_info(&e);
                    let url = row.url.clone();
                    let again = (!e.tested() && smart.busy.is_none()).then(|| (e.repo.id, e.repo.full_name.clone()));
                    modtrial::info_panel(ui, row.info, open, &lines, |ui| info_buttons(ui, url.as_deref(), again, todo));
                }
            }
            if below > 0.0 {
                ui.add_space(below);
            }
        };
        if glass {
            glassview::list(ui, rows);
            ui.add_space(super::glass::widgets::SECTION_GAP);
        } else {
            rows(ui);
            rule_below(ui);
            ui.add_space(40.0);
        }
    }

    /// Does what a row asked for.
    fn apply(&mut self, ctx: &egui::Context, d: Do) {
        match d {
            Do::Refresh => {
                self.modlib.refresh(self.wake.clone());
                // The installed mods are asked about too, for "Update".
                self.trial_refresh();
            }
            Do::Info(key, ask) => {
                if self.trial.open == Some(key) {
                    self.trial.closing = self.trial.open.take();
                } else {
                    self.trial.closing = self.trial.open.replace(key);
                    if let Some(repo) = ask {
                        self.trial_ask(key, &repo, false, false);
                    }
                }
            }
            Do::AskAgain(id, repo) => self.trial_ask(id, &repo, true, false),
            Do::Download(id, repo) => self.trial_download(ctx, id, &repo),
            Do::CancelDownload => self.trial_cancel(),
            Do::SwitchMod(id, on) => self.trial_switch(ctx, id, on),
            Do::RemoveMod(id) => self.trial_remove_id(ctx, id),
            Do::Open(url) => ctx.open_url(egui::OpenUrl::new_tab(url)),
            Do::Copy(url) => {
                // The button says "Copied" in place.
                ctx.copy_text(url);
            }
            Do::Switch(_, _) if self.mods_held(ctx) => {}
            Do::Switch(v, on) => {
                let mut failed = None;
                for f in lib::files_of(v, &self.mods) {
                    if let Err(e) = modman::set_enabled(&f, on) {
                        failed = Some(e);
                    }
                }
                self.refresh_mods();
                match failed {
                    Some(e) => self.toast(
                        ctx,
                        Icon::Info,
                        BAD,
                        format!("Couldn't switch {}: {e}", v.name),
                    ),
                    None => self.toast(
                        ctx,
                        Icon::Check,
                        GOOD,
                        format!("{} {}", v.name, if on { "on" } else { "off" }),
                    ),
                }
            }
            // A mod added mid-hunt would stop its next round.
            Do::Install(_) if self.hunt_going() && self.mods_held(ctx) => {}
            Do::Install(v) => match v.source {
                Source::Fetch(f) => {
                    let to = self.mods_folder();
                    self.tool.spawn(
                        &format!("Get {}", f.label()),
                        self.wake.clone(),
                        move || ready::fetch(f, &to),
                    );
                }
                Source::Extras(_) | Source::ExtrasMods(_) => {
                    let mods_dir = self.mods_folder();
                    let srcs = lib::extras_sources(v, &self.paths.root).unwrap_or_default();
                    // One that is in and off stays off.
                    self.refresh_mods();
                    let updated = lib::outdated(v, &self.mods, &self.paths.root);
                    let failed = srcs.iter().find_map(|src| {
                        let name = src.file_name().unwrap_or_default().to_string_lossy();
                        match modman::find(&self.mods, &name).filter(|m| !m.enabled) {
                            Some(off) => modman::replace_copy(src, off).err(),
                            None => modman::add_copy(src, &mods_dir).err(),
                        }
                    });
                    self.refresh_mods();
                    match failed {
                        Some(e) => self.toast(
                            ctx,
                            Icon::Info,
                            BAD,
                            format!("Couldn't add {}: {e}", v.name),
                        ),
                        None => self.toast(
                            ctx,
                            Icon::Check,
                            GOOD,
                            if updated { format!("{} updated", v.name) } else { format!("{} added to mods\\", v.name) },
                        ),
                    }
                }
            },
        }
    }
}

/// Refresh, at the library section's head; whether it was pressed. The
/// accent while it is offered: no list yet, or one a day old.
fn refresh_button(ui: &mut egui::Ui, status: &lib::Status, offered: bool) -> bool {
    let tip = if status.busy {
        "Asking GitHub now".to_owned()
    } else {
        format!(
            "Ask GitHub's public search again: {} searches, {} seconds apart, no account",
            lib::QUERIES.len(),
            lib::GAP_SECS
        )
    };
    button(ui, None, "Refresh", offered, !status.busy)
        .on_hover_text(tip)
        .clicked()
}

/// How the refresh goes or went, or when the library is from.
fn refresh_status(ui: &mut egui::Ui, status: &lib::Status, written: Option<u64>, total: usize) {
    ui.spacing_mut().item_spacing.y = 8.0;
    if status.busy {
        let words = if status.of > 0 {
            format!("Asking GitHub… {}/{}", status.step, status.of)
        } else {
            "Asking GitHub…".to_owned()
        };
        ui.horizontal(|ui| {
            let (rect, _) = ui.allocate_exact_size(vec2(16.0, 16.0), Sense::hover());
            widgets::spinner(
                ui.painter(),
                rect.center(),
                7.0,
                anim::now(ui.ctx()),
                ACCENT,
            );
            ui.label(RichText::new(words).size(12.5).color(SOFT));
        });
        if let Some(pct) = (status.step.saturating_sub(1) * 100).checked_div(status.of) {
            progress(ui, ui.available_width().min(320.0), pct);
        }
        return;
    }
    match &status.outcome {
        Some(Outcome::Saved(n)) => ok_line(ui, &format!("Updated: GitHub found {n} repositories.")),
        Some(Outcome::Limited(at)) => {
            let when = at
                .map(|at| at.saturating_sub(fmt::now()).div_ceil(60))
                .map_or("in a while".to_owned(), |m| format!("in {} min", m.max(1)));
            warn_line(
                ui,
                &format!(
                    "GitHub's limit for searches without an account is reached: try again {when}."
                ),
            );
        }
        Some(Outcome::Failed(e)) => bad_line(ui, &format!("Couldn't ask GitHub: {e}.")),
        None => match written {
            Some(t) if total > 0 => {
                ui.label(
                    RichText::new(format!(
                        "Found by GitHub's search {}; Refresh looks again. Any of them installs on trial, with a checkpoint of your saves.",
                        fmt::ago(t, fmt::now())
                    ))
                    .size(12.5)
                    .color(WEAK),
                );
            }
            Some(_) => {
                ui.label(
                    RichText::new("The last search found no mods.")
                        .size(12.5)
                        .color(WEAK),
                );
            }
            None => {}
        },
    }
}

/// No cache, nothing found: what Refresh does.
fn empty_state(ui: &mut egui::Ui, refreshing: bool) {
    let text = if refreshing {
        "The list fills in when the searches are done."
    } else {
        "Not asked yet. Refresh asks GitHub's public search for larp mods (no account, nothing \
         about you, about three minutes) and keeps the list until you refresh again."
    };
    ui.add(Label::new(RichText::new(text).size(13.0).color(SOFT)).wrap());
}

/// A numbered section across the whole column: a hairline, its number and
/// name in spaced capitals with `trailing` at the right, and what `add`
/// puts in under them. The list needs the width a two-column section would
/// give its name.
fn section(
    ui: &mut egui::Ui,
    title: &str,
    trailing: impl FnOnce(&mut egui::Ui),
    add: impl FnOnce(&mut egui::Ui),
) {
    if super::glass::on() {
        return super::glass::widgets::card_with(ui, title, trailing, add);
    }
    anim::entering(ui, |ui, t| {
        let full = ui.available_width();
        let top = ui.cursor().top();
        let left = ui.cursor().left();
        rule(ui.painter(), left, left + full, top, t, HAIRLINE);
        ui.add_space(18.0);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 10.0;
            ui.label(caps_job(title, display_strong(13.0), TEXT));
            ui.with_layout(Layout::right_to_left(Align::Center), trailing);
        });
        ui.add_space(12.0);
        ui.scope(add);
    });
    ui.add_space(40.0);
}

/// A category to filter by, with its count: raised with an accent
/// underline when picked.
fn filter_chip(ui: &mut egui::Ui, text: &str, count: usize, on: bool) -> egui::Response {
    let font = semibold(12.5);
    let words = ui
        .painter()
        .layout_no_wrap(text.to_owned(), font.clone(), TEXT);
    let figure = ui
        .painter()
        .layout_no_wrap(count.to_string(), regular(11.5), WEAK);
    let size = vec2(words.size().x + figure.size().x + 30.0, 28.0);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    let hover = anim::toward(
        ui.ctx(),
        response.id.with("hover"),
        response.hovered() && !on,
        motion::FAST,
    );
    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        if on {
            p.rect_filled(rect, 2.0, RAISED);
        }
        let edge = if on {
            EDGE_HI
        } else {
            lerp_colour(HAIRLINE, EDGE_HI, hover)
        };
        p.rect_stroke(rect, 2.0, Stroke::new(1.0, edge), StrokeKind::Inside);
        if on {
            p.rect_filled(
                Rect::from_min_max(
                    pos2(rect.left() + 8.0, rect.bottom() - 2.0),
                    pos2(rect.right() - 8.0, rect.bottom()),
                ),
                0.0,
                ACCENT,
            );
        }
        let ink = if on {
            TEXT
        } else {
            lerp_colour(SOFT, TEXT, hover)
        };
        let y = rect.center().y;
        let wx = rect.left() + 11.0;
        p.galley_with_override_text_color(pos2(wx, y - words.size().y / 2.0), words.clone(), ink);
        let fx = wx + words.size().x + 8.0;
        p.galley_with_override_text_color(
            pos2(fx, y - figure.size().y / 2.0),
            figure,
            if on { SOFT } else { WEAK },
        );
    }
    focus_ring(ui, &response, rect, 2.0);
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// A tested mod's state for its row: whether it is in and on, whether it
/// can be installed now, and why not.
struct RowState {
    actions: Vec<Action>,
    /// `None`: Install can be pressed now; else why not.
    blocked: Option<(&'static str, String)>,
    /// What Install does, for its tooltip.
    install_tip: String,
    /// It is being downloaded now.
    getting: bool,
    /// It is installed, and this build comes with a changed one.
    outdated: bool,
}

impl RowState {
    fn of(
        v: &'static Vetted,
        mods: &[modman::ModEntry],
        root: &Path,
        busy: bool,
        getting: Option<&str>,
    ) -> Self {
        let installed = lib::installed(&lib::files_of(v, mods));
        let actions = lib::actions(Some(v), installed, !v.repo.is_empty());
        let outdated = lib::outdated(v, mods, root);
        let (blocked, install_tip, getting) = match v.source {
            Source::Fetch(f) => {
                let title = format!("Get {}", f.label());
                let now = getting == Some(title.as_str());
                (
                    lib::install_blocked(true, busy, None),
                    format!(
                        "Downloads {} as ViceLarp checked it ({}), into mods\\",
                        v.name, v.commit
                    ),
                    now,
                )
            }
            Source::Extras(_) | Source::ExtrasMods(_) => {
                let srcs = lib::extras_sources(v, root).unwrap_or_default();
                let missing = srcs.iter().find(|p| !p.is_file());
                let rel = |p: &Path| {
                    p.strip_prefix(root)
                        .unwrap_or(p)
                        .to_string_lossy()
                        .replace('/', "\\")
                };
                (
                    lib::install_blocked(false, busy, missing.map(|p| rel(p)).as_deref()),
                    {
                        let files = srcs.iter().map(|p| rel(p)).collect::<Vec<_>>().join(", ");
                        if outdated {
                            format!("This build comes with a changed one: copies {files} over yours. It stays on or off as it is")
                        } else {
                            format!("Copies {files} into mods\\")
                        }
                    },
                    false,
                )
            }
        };
        Self {
            actions,
            blocked,
            install_tip,
            getting,
            outdated,
        }
    }

    /// Install's words and whether it stands out: `first` when the mod is not
    /// installed.
    fn install_words(&self, first: bool) -> (&'static str, bool) {
        match (self.getting, first, self.outdated) {
            (true, ..) => ("Installing…", first),
            (false, true, _) => ("Install", true),
            (false, false, true) => ("Update", true),
            (false, false, false) => ("Reinstall", false),
        }
    }
}

/// The Tested or Not tested sign at `at` (its left middle); its rect.
fn paint_sign(p: &egui::Painter, at: egui::Pos2, tested: bool) -> Rect {
    let (word, ink) = if tested {
        ("Tested", TEXT)
    } else {
        ("Not tested", WEAK)
    };
    let galley = p.layout_job(caps_job(word, display_strong(9.5), ink));
    let rect = Rect::from_min_size(pos2(at.x, at.y - 10.0), vec2(galley.size().x + 26.0, 20.0));
    let mark = pos2(rect.left() + 10.0, rect.center().y);
    if tested {
        p.rect_filled(rect, 2.0, GOOD.gamma_multiply(0.10));
        p.rect_stroke(
            rect,
            2.0,
            Stroke::new(1.0, GOOD.gamma_multiply(0.55)),
            StrokeKind::Inside,
        );
        paint_icon(p, Icon::Check, mark, 11.0, GOOD);
    } else {
        p.rect_stroke(rect, 2.0, Stroke::new(1.0, EDGE), StrokeKind::Inside);
        p.circle_stroke(mark, 3.5, Stroke::new(1.3, ACCENT.gamma_multiply(0.8)));
    }
    p.galley(
        pos2(rect.left() + 19.0, rect.center().y - galley.size().y / 2.0),
        galley,
        ink,
    );
    rect
}

/// A copy-sandbox scan's sign at `at` (its left middle), in the sign's
/// column: short words, as the full ones do not fit it (the tooltip has
/// them); its rect.
fn paint_scan_sign(p: &egui::Painter, at: egui::Pos2, v: crate::sandboxed::Verdict) -> Rect {
    use crate::sandboxed::Verdict;
    let (word, ink, edge) = match v {
        Verdict::Checked => ("Checked", TEXT, ACCENT.gamma_multiply(0.6)),
        Verdict::Warning(_) => ("Warning", TEXT, WARN.gamma_multiply(0.7)),
        Verdict::NothingToInstall => ("No install", WEAK, EDGE),
        Verdict::Tool | Verdict::NotTested(_) => ("Tool", WEAK, EDGE),
        Verdict::NeedsFile => ("Needs file", TEXT, ACCENT.gamma_multiply(0.6)),
    };
    let galley = p.layout_job(caps_job(word, display_strong(9.5), ink));
    let rect = Rect::from_min_size(pos2(at.x, at.y - 10.0), vec2(galley.size().x + 26.0, 20.0));
    let mark = pos2(rect.left() + 10.0, rect.center().y);
    p.rect_stroke(rect, 2.0, Stroke::new(1.0, edge), StrokeKind::Inside);
    match v {
        Verdict::Checked => paint_icon(p, Icon::Check, mark, 11.0, ACCENT),
        Verdict::Warning(_) => paint_icon(p, Icon::Warn, mark, 11.0, WARN),
        Verdict::NothingToInstall | Verdict::Tool | Verdict::NeedsFile | Verdict::NotTested(_) => {
            p.circle_filled(mark, 2.5, WEAK);
        }
    }
    p.galley(pos2(rect.left() + 19.0, rect.center().y - galley.size().y / 2.0), galley, ink);
    rect
}

/// One line of `text` from `at`, cut with "…" at `width`.
fn line(
    p: &egui::Painter,
    at: egui::Pos2,
    text: &str,
    font: egui::FontId,
    colour: Color32,
    width: f32,
) -> Rect {
    let mut job = egui::text::LayoutJob::single_section(
        text.to_owned(),
        egui::TextFormat::simple(font, colour),
    );
    job.wrap = egui::text::TextWrapping::truncate_at_width(width.max(10.0));
    let galley = p.layout_job(job);
    let rect = Rect::from_min_size(at, galley.size());
    p.galley(at, galley, colour);
    rect
}

/// How far the Info panel of the row `key` is open.
fn panel(ctx: &egui::Context, open: Option<u64>, closing: Option<u64>, key: u64) -> f32 {
    if open != Some(key) && closing != Some(key) {
        return 0.0;
    }
    modtrial::panel_open(ctx, key, open == Some(key))
}

/// The buttons at the foot of an Info panel.
fn info_buttons(ui: &mut egui::Ui, url: Option<&str>, again: Option<(u64, String)>, todo: &mut Option<Do>) {
    if let Some(url) = url
        && super::widgets::copy_button(ui, "Copy link", false, true).on_hover_text(url).clicked()
    {
        *todo = Some(Do::Copy(url.to_owned()));
    }
    if let Some((id, repo)) = again
        && button(ui, None, "Ask GitHub again", false, true)
            .on_hover_text("One question to GitHub about this mod's releases, with no account")
            .clicked()
    {
        *todo = Some(Do::AskAgain(id, repo));
    }
}

/// A tested mod's warnings: only what still holds for one ViceLarp read.
fn shelf_warnings(v: &Vetted, found: Option<&Entry>, mods: &[modman::ModEntry]) -> Vec<crate::modwarn::Warning> {
    let needs = Needs::of_vetted(v.needs);
    crate::modwarn::warnings(&crate::modwarn::About {
        tested: true,
        license: v.license,
        pushed: found.map_or(0, |e| e.repo.pushed),
        now: fmt::now(),
        needs,
        need_met: lib::need_met(needs, mods),
        category: found.map(|e| e.category),
        archived: false,
        words: "",
        no_download: false,
    })
}

fn shelf_smart(v: &Vetted, found: Option<&Entry>, mods: &[modman::ModEntry]) -> Smart {
    Smart { warnings: shelf_warnings(v, found, mods), ..Smart::default() }
}

/// The Info panel of a tested mod: ViceLarp's own record of it.
fn shelf_info(v: &Vetted, found: Option<&Entry>, mods: &[modman::ModEntry]) -> Vec<(String, String, Color32)> {
    let needs = Needs::of_vetted(v.needs);
    let mut out = vec![("About".to_owned(), v.what.to_owned(), SOFT)];
    let mut put = |k: &str, w: String, c: Color32| out.push((k.to_owned(), w, c));
    if !v.played {
        put("Tested", lib::NOT_PLAYED.to_owned(), WARN);
    }
    put("Checked", v.tested.to_owned(), SOFT);
    put("Version", v.commit.to_owned(), SOFT);
    if !v.keys.is_empty() {
        put("Keys", v.keys.to_owned(), SOFT);
    }
    put("Licence", v.license.to_owned(), SOFT);
    match lib::need_met(needs, mods) {
        Some(true) => put("Needs", format!("{}. Installed.", needs.about().trim_end_matches('.')), GOOD),
        Some(false) => put("Needs", format!("{}. Not installed.", needs.about().trim_end_matches('.')), BAD),
        None => put("Needs", needs.about().to_owned(), SOFT),
    }
    if let Some(e) = found {
        put("Stars", fmt::count(u64::from(e.repo.stars)), SOFT);
        if e.repo.pushed > 0 {
            put("Dates", format!("Its GitHub page was updated {} ({})", fmt::ago(e.repo.pushed, fmt::now()), fmt::date(e.repo.pushed)), SOFT);
        }
    }
    put("Goes in", "mods\\ in your Larp folder".to_owned(), SOFT);
    for w in shelf_warnings(v, found, mods) {
        put("Warning", format!("{}. {}", w.short(), w.long()), modtrial::severity_colour(w.severity()));
    }
    out
}

/// A small tag at `at` (its left middle) in `ink` inside a hairline of
/// `edge`; its rect.
fn paint_tag(p: &egui::Painter, at: egui::Pos2, word: &str, ink: Color32, edge: Color32) -> Rect {
    let galley = p.layout_job(caps_job(word, display_strong(9.5), ink));
    let rect = Rect::from_min_size(pos2(at.x, at.y - 9.0), vec2(galley.size().x + 14.0, 18.0));
    p.rect_stroke(rect, 2.0, Stroke::new(1.0, edge), StrokeKind::Inside);
    p.galley(pos2(rect.left() + 7.0, rect.center().y - galley.size().y / 2.0), galley, ink);
    rect
}

/// A row: the sign, the name and owner, what it is, when it was last
/// updated, its warning and what it needs; at the right Download (or its
/// switch, Update and Remove), Info and GitHub.
fn paint_row(ui: &mut egui::Ui, row: &Row, state: Option<&RowState>, smart: &Smart, info_open: bool) -> Option<Do> {
    if super::glass::on() {
        return glassview::paint_row(ui, row, state, smart, info_open);
    }
    let width = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(vec2(width, ROW_H), Sense::hover());
    if !ui.is_rect_visible(rect) {
        return None;
    }
    let p = ui.painter().clone();
    p.rect_filled(
        Rect::from_min_size(rect.min, vec2(width, 1.0)),
        0.0,
        HAIRLINE,
    );

    // The sign, and exactly what it means.
    let sign = match row.sign {
        lib::Sign::Tested => paint_sign(&p, pos2(rect.left(), rect.top() + 24.0), true),
        lib::Sign::NotTested => paint_sign(&p, pos2(rect.left(), rect.top() + 24.0), false),
        lib::Sign::Scanned(v) => paint_scan_sign(&p, pos2(rect.left(), rect.top() + 24.0), v),
    };
    ui.interact(sign, row.key.with("sign"), Sense::hover())
        .on_hover_text(row.sign_tip.as_str());

    let (todo, used_from) = actions(ui, row, state, smart, info_open, rect.right(), rect.top() + 9.0, true);
    let used = rect.right() - used_from;

    // The words, between the sign and the buttons.
    let x = rect.left() + SIGN_W;
    let text_w = rect.right() - x - used.max(120.0) - 24.0;
    let name = line(
        &p,
        pos2(x, rect.top() + 13.0),
        row.name,
        semibold(15.5),
        TEXT,
        text_w,
    );
    if !row.owner.is_empty() && name.right() + 40.0 < x + text_w {
        let by = format!("by {}", row.owner);
        line(
            &p,
            pos2(name.right() + 10.0, rect.top() + 16.0),
            &by,
            regular(12.5),
            WEAK,
            x + text_w - name.right() - 10.0,
        );
    }
    let about = match &smart.failed {
        Some(why) => why.as_str(),
        None if row.about.is_empty() => "No description.",
        None => row.about,
    };
    line(
        &p,
        pos2(x, rect.top() + 39.0),
        about,
        regular(13.0),
        if smart.failed.is_some() { WARN } else { SOFT },
        rect.right() - x - 8.0,
    );

    // When it was last updated, up front; then its warning, its trial,
    // what it needs and its stars.
    let now = fmt::now();
    let y = rect.top() + 63.0;
    let stale = crate::modwarn::stale(row.pushed, now);
    let (updated, ink) = match (row.pushed, stale) {
        (0, _) if row.stars.is_none() => ("Comes with ViceLarp".to_owned(), WEAK),
        (0, _) => ("Last update unknown".to_owned(), WEAK),
        (t, true) => (format!("Updated {} · stale", fmt::ago(t, now)), WARN),
        (t, false) => (format!("Updated {}", fmt::ago(t, now)), TEXT),
    };
    let mut right = line(&p, pos2(x, y), &updated, semibold(12.5), ink, 260.0).right();
    let mid = y + 8.0;
    if let Some(w) = crate::modwarn::primary(&smart.warnings) {
        let colour = modtrial::severity_colour(w.severity());
        let edge = if colour == WEAK { HAIRLINE } else { colour.gamma_multiply(0.6) };
        let tag = paint_tag(&p, pos2(right + 14.0, mid), &w.short(), if colour == WEAK { WEAK } else { TEXT }, edge);
        let mut tip = w.long();
        if smart.warnings.len() > 1 {
            tip.push_str(&format!("\n\n{} more in Info.", smart.warnings.len() - 1));
        }
        ui.interact(tag, row.key.with("warning"), Sense::hover()).on_hover_text(tip);
        right = tag.right();
    }
    if let Some((_, tag, trial)) = &smart.installed {
        let word = match trial {
            Some(t) => format!("{tag} · {t}"),
            None => format!("Installed {tag}"),
        };
        right = paint_tag(&p, pos2(right + 8.0, mid), &word, TEXT, ACCENT.gamma_multiply(0.6)).right();
    } else if smart.gone {
        right = paint_tag(&p, pos2(right + 8.0, mid), "Its files are gone", WARN, WARN.gamma_multiply(0.6)).right();
    }
    if right + 150.0 < rect.right() {
        let needs = paint_needs(&p, pos2(right + 8.0, mid), row.needs);
        ui.interact(needs, row.key.with("needs"), Sense::hover())
            .on_hover_text(row.needs.about());
        right = needs.right();
    }
    if let Some(stars) = row.stars
        && right + 70.0 < rect.right()
    {
        line(&p, pos2(right + 12.0, y + 1.0), &format!("★ {}", fmt::count(u64::from(stars))), regular(12.0), WEAK, 80.0);
    }
    todo
}

/// What can be done for a row, in fixed slots so every row's buttons line
/// up, the last ending at `right`, from `top`: a spare (Remove, Forget,
/// Stop), the switch, Install, Info and GitHub. `why_beside`: why Install
/// can't be pressed is said beside it (Glass says it in a chip instead).
/// What was asked for, and where the leftmost of them starts.
#[allow(clippy::too_many_arguments)]
fn actions(
    ui: &mut egui::Ui,
    row: &Row,
    state: Option<&RowState>,
    smart: &Smart,
    info_open: bool,
    right: f32,
    top: f32,
    why_beside: bool,
) -> (Option<Do>, f32) {
    // What can be done, in fixed slots so every row's buttons line up: a
    // spare (Remove, Forget, Stop), the switch, Install, Info, GitHub.
    let slots = slot_rects(right, top);
    let mut todo = None;
    let slot = |ui: &mut egui::Ui, at: usize, name: &str| {
        let mut child = ui.new_child(
            UiBuilder::new()
                .id_salt(row.key.with(("slot", name)))
                .max_rect(slots[at])
                .layout(Layout::right_to_left(Align::Center)),
        );
        child.spacing_mut().item_spacing.x = 8.0;
        child
    };
    let mut used_from = right;
    let mut mark = |r: Rect| used_from = used_from.min(r.left());
    if let Some(url) = &row.url {
        let mut s = slot(ui, GITHUB, "github");
        let r = button_wide(&mut s, Some(Icon::Folder), "GitHub", false, true, SLOTS[GITHUB]).on_hover_text(url.as_str());
        mark(r.rect);
        if r.clicked() {
            todo = Some(Do::Open(url.clone()));
        }
    }
    {
        let mut s = slot(ui, INFO, "info");
        let r = button_wide(&mut s, None, if info_open { "Close info" } else { "Info" }, false, true, SLOTS[INFO])
            .on_hover_text("Everything known about it, and what it needs on this PC");
        mark(r.rect);
        if r.clicked() {
            todo = Some(Do::Info(row.info, row.repo.map(str::to_owned)));
        }
    }
    if let (Some(v), Some(st)) = (row.vetted, state) {
        for a in &st.actions {
            match *a {
                Action::Install | Action::Reinstall => {
                    let (words, strong) = st.install_words(*a == Action::Install);
                    let free = st.blocked.is_none() && !st.getting;
                    let mut s = slot(ui, INSTALL, "install");
                    let r = button_wide(&mut s, None, words, strong, free, SLOTS[INSTALL]);
                    let tip = match (&st.blocked, st.getting) {
                        (Some((_, why)), _) => why.as_str(),
                        (None, true) => "Downloading it now",
                        (None, false) => st.install_tip.as_str(),
                    };
                    let r = r.on_hover_text(tip);
                    mark(r.rect);
                    if r.clicked() {
                        todo = Some(Do::Install(v));
                    }
                    // Why not, readable without a hover: beside the switch,
                    // or beside the button when there is none.
                    if let (Some((word, why)), false, true) = (&st.blocked, st.getting, why_beside) {
                        let switched = st.actions.iter().any(|a| matches!(a, Action::Switch(_)));
                        let room = if switched { slots[SPARE] } else { slots[SPARE].union(slots[SWITCH]) };
                        let mut s = ui.new_child(
                            UiBuilder::new()
                                .id_salt(row.key.with("why"))
                                .max_rect(room)
                                .layout(Layout::right_to_left(Align::Center)),
                        );
                        let w = s.label(RichText::new(*word).size(12.0).color(WEAK)).on_hover_text(why.as_str());
                        mark(w.rect);
                    }
                }
                Action::Switch(target) => {
                    let mut on = !target;
                    let mut s = slot(ui, SWITCH, "switch");
                    if switch(&mut s, &mut on, &mut mark) {
                        todo = Some(Do::Switch(v, on));
                    }
                }
                Action::OpenPage | Action::CopyLink => {}
            }
        }
    } else if let Some(repo) = row.repo {
        let id = row.info;
        let why = smart.blocked.as_deref();
        if let Some(words) = &smart.busy {
            if words.starts_with("Downloading") {
                let mut s = slot(ui, INSTALL, "install");
                let r = button_wide(&mut s, None, "Stop", false, true, SLOTS[INSTALL])
                    .on_hover_text("Stop the download; nothing is installed");
                mark(r.rect);
                if r.clicked() {
                    todo = Some(Do::CancelDownload);
                }
            }
            // The words take the spare and the switch's room.
            let mut s = ui.new_child(
                UiBuilder::new()
                    .id_salt(row.key.with("busy"))
                    .max_rect(slots[SPARE].union(slots[SWITCH]))
                    .layout(Layout::right_to_left(Align::Center)),
            );
            mark(s.label(RichText::new(words).size(12.5).color(SOFT)).rect);
        } else if let Some((on, tag, _)) = &smart.installed {
            let mut s = slot(ui, SPARE, "spare");
            let r = button_wide(&mut s, None, "Remove", false, true, SLOTS[SPARE])
                .on_hover_text("Moves its files to mods-removed\\ beside the launcher: nothing is deleted");
            mark(r.rect);
            if r.clicked() {
                todo = Some(Do::RemoveMod(id));
            }
            let mut now = *on;
            let mut s = slot(ui, SWITCH, "switch");
            if switch(&mut s, &mut now, &mut mark) {
                todo = Some(Do::SwitchMod(id, now));
            }
            if let Some(newer) = &smart.update {
                let mut s = slot(ui, INSTALL, "install");
                let r = button_wide(&mut s, None, "Update", true, why.is_none(), SLOTS[INSTALL]);
                let r = r.on_hover_text(why.map_or_else(
                    || format!("{tag} is installed; {newer} is out. It goes on trial again, with a new checkpoint"),
                    str::to_owned,
                ));
                mark(r.rect);
                if r.clicked() {
                    todo = Some(Do::Download(id, repo.to_owned()));
                }
            }
        } else {
            if smart.gone {
                let mut s = slot(ui, SPARE, "spare");
                let r = button_wide(&mut s, None, "Forget", false, true, SLOTS[SPARE])
                    .on_hover_text("Its files are gone from mods\\: take it off the launcher's list");
                mark(r.rect);
                if r.clicked() {
                    todo = Some(Do::RemoveMod(id));
                }
            }
            let mut s = slot(ui, INSTALL, "install");
            // (Glass keeps Sodium for one button in view: the list's are glass.)
            let r = button_wide(&mut s, None, "Download", !super::glass::on(), why.is_none(), SLOTS[INSTALL]).on_hover_text(why.unwrap_or(
                "Asks GitHub for its newest release and downloads it into a quarantine folder. \
                 Nothing is installed before you have seen what it is and confirmed",
            ));
            mark(r.rect);
            if r.clicked() {
                todo = Some(Do::Download(id, repo.to_owned()));
            }
        }
    }
    (todo, used_from)
}

/// The action column's slots, left to right: a spare (Remove, Forget,
/// Stop), the on/off switch, Install, Info and GitHub, each its width.
const SLOTS: [f32; 5] = [84.0, 74.0, 104.0, 94.0, 92.0];
const SPARE: usize = 0;
const SWITCH: usize = 1;
const INSTALL: usize = 2;
const INFO: usize = 3;
const GITHUB: usize = 4;
const SLOT_GAP: f32 = 8.0;

/// The slots' rects, the last ending at `right`, 30 high from `top`.
fn slot_rects(right: f32, top: f32) -> [Rect; 5] {
    let mut out = [Rect::NOTHING; 5];
    let mut x = right;
    for i in (0..SLOTS.len()).rev() {
        out[i] = Rect::from_min_max(pos2(x - SLOTS[i], top), pos2(x, top + 30.0));
        x -= SLOTS[i] + SLOT_GAP;
    }
    out
}

/// The on/off switch with its word, at the right of its slot; whether it
/// was flipped. `mark` is told where it is.
fn switch(ui: &mut egui::Ui, on: &mut bool, mark: &mut impl FnMut(Rect)) -> bool {
    let was = *on;
    let r = toggle(ui, on).on_hover_text(if was {
        "On: its files are in mods\\. Switch off to keep them as .off"
    } else {
        "Off: its files are kept as .off. Switch on to load it again"
    });
    let word = ui.label(RichText::new(if *on { "On" } else { "Off" }).size(12.5).color(if *on { TEXT } else { WEAK }));
    mark(r.rect.union(word.rect));
    r.changed()
}

/// The "needs" chip at `at` (its left middle): what the mod needs besides
/// larp. Its rect.
fn paint_needs(p: &egui::Painter, at: egui::Pos2, needs: Needs) -> Rect {
    let word = format!("Needs  {}", needs.label());
    let ink = if needs == Needs::Unknown { WEAK } else { SOFT };
    let galley = p.layout_job(caps_job(&word, display_strong(9.5), ink));
    let rect = Rect::from_min_size(pos2(at.x, at.y - 9.0), vec2(galley.size().x + 14.0, 18.0));
    p.rect_stroke(rect, 2.0, Stroke::new(1.0, HAIRLINE), StrokeKind::Inside);
    p.galley(
        pos2(rect.left() + 7.0, rect.center().y - galley.size().y / 2.0),
        galley,
        ink,
    );
    rect
}

/// The hairline under a list's last row.
fn rule_below(ui: &mut egui::Ui) {
    if super::glass::on() {
        return;
    }
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 1.0), Sense::hover());
    ui.painter().rect_filled(rect, 0.0, HAIRLINE);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(tag: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("vicelarp-modlib-page-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// Whether a search was started: under way, or already ended.
    fn searched(m: &ModLib) -> bool {
        let s = m.status();
        s.busy || s.outcome.is_some()
    }

    #[test]
    fn opening_the_page_starts_no_search() {
        let dir = temp("open");
        // No cache at all, and one two days old: the two that used to start
        // a search by themselves.
        let mut none = ModLib::default();
        none.load(&lib::cache_path(&dir));
        assert_eq!(none.age(), None);
        none.first_look();
        assert!(
            !searched(&none),
            "opening the page with no list started a search"
        );
        assert!(none.old, "no list: Refresh is offered");

        let path = lib::cache_path(&dir);
        std::fs::write(&path, "").unwrap();
        let two_days = std::time::SystemTime::now() - std::time::Duration::from_secs(2 * 24 * 3600);
        std::fs::File::options()
            .write(true)
            .open(&path)
            .unwrap()
            .set_modified(two_days)
            .unwrap();
        let mut old = ModLib::default();
        old.load(&path);
        assert!(old.age().is_some_and(|a| a >= 24 * 3600), "{:?}", old.age());
        old.first_look();
        assert!(
            !searched(&old),
            "opening the page with an old list started a search"
        );
        assert!(old.old, "a list two days old: Refresh is offered");

        // A list made a minute ago is not offered.
        std::fs::File::options()
            .write(true)
            .open(&path)
            .unwrap()
            .set_modified(std::time::SystemTime::now())
            .unwrap();
        let mut new = ModLib::default();
        new.load(&path);
        new.first_look();
        assert!(!searched(&new) && !new.old);

        // Refresh is the way: it does start one (the positive control).
        // Only in a preview build, where Refresh never asks GitHub: the
        // Windows test run (no preview) must not start a real search.
        #[cfg(feature = "preview")]
        {
            let wake: Wake = Arc::new(|| {});
            old.refresh(wake);
            assert!(searched(&old));
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}
