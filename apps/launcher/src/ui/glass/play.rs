//! The Play page's ready checks: what a start needs, one row each, with a
//! button only where something is wrong. The rows are made here for both
//! looks: Classic lists them in `pages`; Glass sets them in one strip
//! along the foot of the page's first screen (`playscreen`), with the
//! game folder's path in the column under it. Every word is the
//! launcher's own.

use eframe::egui::{self, Align, Layout, Rect, RichText, Sense, Ui, pos2, vec2};

use super::super::theme::mono;
use super::super::modwatch::{Act, Row as ModsRow};
use super::super::{App, Page, anim, pick_folder, short_controls, widgets as classic};
use super::tokens::*;
use super::widgets::{self as glass, Status};
use crate::cardcheck::Cannot;
use crate::ready::{FSR_VERSIONS, Level};
use crate::readysum::{Fix, Item, Shaders, Summary};
use classic::Icon;

/// The status a check's level reads as.
pub fn status_of(level: Level) -> Status {
    match level {
        Level::Bad => Status::Problem,
        Level::Warn | Level::Note => Status::NeedsCheck,
        Level::Ok => Status::Ready,
    }
}

/// What a row's button or a click on the row does.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(in crate::ui) enum Do {
    Fix(Fix),
    /// Pick the game folder in a dialog.
    Browse,
    /// Open or close the game folder's path under the list.
    Folder,
    Mods(Act),
    Controls,
    /// The Graphics page, at Old graphics card.
    OldCard,
}

/// A row of the Ready list.
#[derive(Clone, Debug, PartialEq)]
pub(in crate::ui) struct ReadyRow {
    pub icon: Icon,
    pub title: &'static str,
    pub detail: String,
    /// Everything it says, for its hover (empty: the detail is all).
    pub more: String,
    pub status: Status,
    /// Its one button: only when something is wrong (or to undo a change).
    pub button: Option<(String, Do)>,
    /// What a click on the row opens.
    pub click: Option<Do>,
    /// The section it is in, for the bar's chip (`qol::chip_goes`).
    pub jump: Option<&'static str>,
}

/// Where the game folder stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Folder {
    None,
    Missing,
    Found,
}

/// What the Ready list is made from.
pub(in crate::ui) struct ReadyFacts<'a> {
    pub folder: Folder,
    pub larp_ok: bool,
    /// A DirectX 12 card was found.
    pub card: bool,
    /// None of the PC's cards can run the game (`crate::cardcheck`).
    pub cannot: Option<&'a Cannot>,
    /// The ready check and the shaders, summed up; `None` while the checks
    /// are made.
    pub summary: Option<&'a Summary>,
    /// Autopilot for mods (`modwatch`): a mod that came on before a crash
    /// or a slower run, or the Undo of its Turn off.
    pub mods: Option<&'a ModsRow>,
    /// How the mods stand when nothing wants a look ("3 on").
    pub mods_words: &'a str,
    pub controls: &'a str,
}

/// The ready checks each row of the list sums up (the rest are Game files).
const RUNTIME: [&str; 4] = ["Direct3D 12 runtime", "AMD FSR", "NVIDIA DLSS", FSR_VERSIONS];
const MOD_CHECKS: [&str; 2] = ["Mod keys", "Same mod twice"];
const FOLDER_CHECK: &str = "Game folder";

/// The section the list is under.
pub const READY: &str = "Ready";

fn row(icon: Icon, title: &'static str, detail: &str, status: Status) -> ReadyRow {
    ReadyRow { icon, title, detail: detail.to_owned(), more: String::new(), status, button: None, click: None, jump: Some(READY) }
}

/// A row for the summary's `items` (worst first): the worst one's line,
/// all of them on hover, and the first one's fix that has one; `fine`
/// when there are none.
fn group(icon: Icon, title: &'static str, items: &[&Item], fine: &str) -> ReadyRow {
    let Some(first) = items.first() else {
        return row(icon, title, fine, Status::Ready);
    };
    let detail = match items.len() {
        1 => first.line.clone(),
        n => format!("{} · {} more", first.line, n - 1),
    };
    let more = items
        .iter()
        .map(|i| format!("{}: {}", i.title, if i.detail.is_empty() { &i.line } else { &i.detail }))
        .collect::<Vec<_>>()
        .join("\n");
    let button = items.iter().find_map(|i| i.fix).map(|f| (f.words().to_owned(), Do::Fix(f)));
    ReadyRow { more, button, ..row(icon, title, &detail, status_of(first.level)) }
}

/// The Ready list: Game folder, Runtime pieces (and the graphics card when
/// none was found), then, once both are in place, Game files, Shaders,
/// Mods and Controls.
pub(in crate::ui) fn ready_rows(f: &ReadyFacts) -> Vec<ReadyRow> {
    let items = |pick: &dyn Fn(&str) -> bool| -> Vec<&Item> {
        f.summary.map(|s| s.items.iter().filter(|i| pick(i.title)).collect()).unwrap_or_default()
    };
    let browse = Some(("Browse…".to_owned(), Do::Browse));
    let mut folder = match f.folder {
        Folder::None => ReadyRow { button: browse, ..row(Icon::Folder, "Game folder", "No folder picked yet", Status::Problem) },
        Folder::Missing => ReadyRow {
            button: browse,
            ..row(Icon::Folder, "Game folder", "game_scarlett_master.exe is not there", Status::Problem)
        },
        Folder::Found => group(Icon::Folder, "Game folder", &items(&|t| t == FOLDER_CHECK), "game_scarlett_master.exe found"),
    };
    folder.click = Some(Do::Folder);
    let mut rows = vec![folder];
    rows.push(if f.larp_ok {
        group(Icon::Tools, "Runtime pieces", &items(&|t| RUNTIME.contains(&t)), "In place")
    } else {
        row(Icon::Tools, "Runtime pieces", "bin\\larp.exe is missing: keep ViceLarp.exe in the Larp folder", Status::Problem)
    });
    if !f.card {
        rows.push(ReadyRow {
            more: "The game needs one with shader model 6.6 and ray tracing.".to_owned(),
            ..row(Icon::Chip, "Graphics card", "No DirectX 12 card was found", Status::Problem)
        });
    } else if let Some(c) = f.cannot {
        // The first row: with it, the others change nothing.
        let button = c.option.then(|| ("Show option".to_owned(), Do::OldCard));
        let r = ReadyRow { more: c.more(), button, ..row(Icon::Chip, "Graphics card", c.short(), Status::Problem) };
        rows.insert(0, r);
    }
    if f.folder != Folder::Found || !f.larp_ok {
        return rows;
    }
    match f.summary {
        None => rows.push(row(Icon::Shield, "Game files", "Checking what a start needs…", Status::NeedsCheck)),
        Some(s) => {
            let known = |t: &str| t == FOLDER_CHECK || t == "Shaders" || RUNTIME.contains(&t) || MOD_CHECKS.contains(&t);
            rows.push(group(Icon::Shield, "Game files", &items(&|t| !known(t)), "In place"));
            let shaders = items(&|t| t == "Shaders");
            rows.push(match (shaders.first(), &s.shaders) {
                // The row is short: "not checked" says it, the line is its hover.
                (Some(i), Shaders::NotChecked) => ReadyRow {
                    more: i.line.clone(),
                    ..group(Icon::Bolt, "Shaders", &shaders, "")
                }
                .with_detail("Not checked yet"),
                (Some(_), _) => group(Icon::Bolt, "Shaders", &shaders, ""),
                (None, Shaders::Ready) => row(Icon::Bolt, "Shaders", "Prepared for this build and driver", Status::Ready),
                (None, _) => row(Icon::Bolt, "Shaders", "Nothing to prepare yet", Status::Ready),
            });
        }
    }
    rows.push(match f.mods {
        Some(m) => ReadyRow {
            more: m.more.clone(),
            button: Some((m.button.clone(), Do::Mods(m.act))),
            click: Some(Do::Mods(Act::Show)),
            ..row(Icon::Spark, "Mods", &m.detail, if m.wants_look { Status::NeedsCheck } else { Status::Ready })
        },
        None => {
            let mut r = group(Icon::Spark, "Mods", &items(&|t| MOD_CHECKS.contains(&t)), f.mods_words);
            if r.status != Status::Ready {
                r.button = Some(("See mods".to_owned(), Do::Mods(Act::Show)));
            }
            ReadyRow { click: Some(Do::Mods(Act::Show)), ..r }
        }
    });
    rows.push(ReadyRow { click: Some(Do::Controls), ..row(Icon::Pad, "Controls", f.controls, Status::Ready) });
    rows
}

impl ReadyRow {
    fn with_detail(mut self, detail: &str) -> Self {
        self.detail = detail.to_owned();
        self
    }
}

/// The hero's title and the line under it: the game's state (`words`,
/// `hero_words`), or "Almost ready" and the first problem when the game
/// could start but something on the list is wrong.
pub(in crate::ui) fn hero_title(words: (String, String), rows: &[ReadyRow]) -> (String, String) {
    match rows.iter().find(|r| r.status == Status::Problem) {
        Some(r) if words.0 == "Ready to play" => ("Almost ready".to_owned(), format!("{}: {}", r.title, r.detail)),
        _ => words,
    }
}

/// The hero's words while the game starts or runs (none at rest): with
/// no bar on the Play page, the hero says it. `safe`: a safe mode start.
pub(in crate::ui) fn playing_words(phase: &crate::run::Phase, safe: bool) -> Option<(String, String)> {
    use crate::run::Phase;
    let (title, detail) = match phase {
        Phase::Preparing => ("Starting the game", "It opens in its own window".to_owned()),
        Phase::Running { since, .. } => ("Playing", super::shell::running_line(since.elapsed().as_secs())),
        _ => return None,
    };
    let detail = if safe { "Safe mode: every mod off, nothing is saved".to_owned() } else { detail };
    Some((title.to_owned(), detail))
}

/// `text` cut in the middle to at most `max` characters, with an
/// ellipsis where it was cut: a path keeps its drive and its last folder.
pub fn middle(text: &str, max: usize) -> std::borrow::Cow<'_, str> {
    let n = text.chars().count();
    if n <= max || max < 5 {
        return text.into();
    }
    let keep = max - 1;
    let head = keep / 2;
    let tail = keep - head;
    let mut s: String = text.chars().take(head).collect();
    s.push('…');
    s.extend(text.chars().skip(n - tail));
    s.into()
}

/// Asks the section titled `title` to be scrolled to on the next frame.
pub fn jump_to(ctx: &egui::Context, title: &str) {
    ctx.data_mut(|d| d.insert_temp(jump_id(), std::sync::Arc::<str>::from(title)));
    ctx.request_repaint();
}

/// Whether the section titled `title` is being jumped to.
pub fn jumping_to(ctx: &egui::Context, title: &str) -> bool {
    ctx.data(|d| d.get_temp::<std::sync::Arc<str>>(jump_id())).as_deref() == Some(title)
}

fn jump_id() -> egui::Id {
    egui::Id::unique("g-jump")
}

/// Called where a section titled `title` starts: scrolls it under the top
/// bar if it was asked for.
pub fn land(ui: &Ui, title: &str) {
    super::bench::section(ui.ctx(), title, ui.cursor().top());
    if !jumping_to(ui.ctx(), title) {
        return;
    }
    ui.ctx().data_mut(|d| d.remove::<std::sync::Arc<str>>(jump_id()));
    let at = ui.cursor().min;
    let rect = Rect::from_min_size(pos2(at.x, at.y - TOP_BAR_H - 12.0), vec2(1.0, 1.0));
    let animation = if anim::reduced(ui.ctx()) {
        egui::style::ScrollAnimation::none()
    } else {
        egui::style::ScrollAnimation::default()
    };
    ui.scroll_to_rect_animation(rect, Some(Align::TOP), animation);
}

/// Whether the game folder's path is open under the list (it is anyway
/// while the folder is wrong).
fn folder_open_id() -> egui::Id {
    egui::Id::unique("play-folder-open")
}

/// The game folder's section in Glass's column.
pub const FOLDER_SECTION: &str = "Game folder";

/// Opens the game folder's path and goes to it (a click on its check in
/// the strip).
pub fn show_folder(ctx: &egui::Context) {
    ctx.data_mut(|d| d.insert_temp(folder_open_id(), true));
    jump_to(ctx, FOLDER_SECTION);
}

impl App {
    /// The Ready list's rows now (both looks, and the bar's chip).
    pub(in crate::ui) fn ready_rows_now(&mut self, now: f64) -> Vec<ReadyRow> {
        let summary = (self.ready() && self.moving_percent().is_none()).then(|| self.ready_summary(now)).flatten();
        let folder = match self.settings.game_exe() {
            Some(_) if self.game_ok() => Folder::Found,
            Some(_) => Folder::Missing,
            None => Folder::None,
        };
        let mods = self.modwatch_row();
        let mods_words = if !self.settings.mod_menu {
            "Off: the Mod Menu switch is off".to_owned()
        } else {
            match self.mods.iter().filter(|m| m.enabled).count() {
                0 => "None on".to_owned(),
                1 => "1 on".to_owned(),
                n => format!("{n} on"),
            }
        };
        let cannot = self.card_cannot();
        ready_rows(&ReadyFacts {
            folder,
            larp_ok: self.files_seen().1,
            card: self.card.is_some(),
            cannot: cannot.as_ref(),
            summary: summary.as_ref(),
            mods: mods.as_ref(),
            mods_words: &mods_words,
            controls: short_controls(&self.settings.controls),
        })
    }

    /// Whether the game folder's path shows under the list.
    pub(in crate::ui) fn folder_open(&self, ctx: &egui::Context) -> bool {
        !self.game_ok() || ctx.data(|d| d.get_temp(folder_open_id())).unwrap_or(false)
    }

    /// Does what a Ready row's button or a click on it asks.
    pub(in crate::ui) fn ready_do(&mut self, ctx: &egui::Context, d: Do) {
        match d {
            Do::Fix(f) => self.apply_fix(ctx, f),
            Do::Browse => {
                if let Some(dir) = pick_folder() {
                    self.settings.game_dir = dir.to_string_lossy().into_owned();
                }
            }
            Do::Folder => {
                let open: bool = ctx.data(|d| d.get_temp(folder_open_id())).unwrap_or(false);
                ctx.data_mut(|d| d.insert_temp(folder_open_id(), !open));
            }
            // Classic has the mods on this page, under the list.
            Do::Mods(Act::Show) if !super::on() => {}
            Do::Mods(act) => self.modwatch_act(ctx, act),
            Do::Controls => self.go(Page::Controls, ctx),
            Do::OldCard => {
                self.go(Page::Graphics, ctx);
                super::super::cmdpal::ask_goto(ctx, crate::cardcheck::OPTION);
            }
        }
    }

    /// The game folder's section in the column under the first screen:
    /// its path, Auto-detect and Browse, while it is open (always while
    /// the folder is wrong).
    pub(in crate::ui) fn glass_folder_section(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        if !self.folder_open(&ctx) {
            return;
        }
        land(ui, FOLDER_SECTION);
        let ok = self.game_ok();
        let mut close = false;
        glass::section_head(ui, FOLDER_SECTION, "", |ui| {
            if ok && glass::button(ui, None, "Done", false, true, false, 0.0).on_hover_text("Fold the path away").clicked() {
                close = true;
            }
        });
        glass::group(ui, |ui| self.glass_folder_path(ui));
        ui.add_space(glass::SECTION_GAP);
        if close {
            ctx.data_mut(|d| d.insert_temp(folder_open_id(), false));
        }
    }

    /// The game folder's path: in mono, cut in the middle
    /// (whole on hover, a click edits it), Auto-detect and Browse at its
    /// right; the sweep under it.
    fn glass_folder_path(&mut self, ui: &mut Ui) {
        let editing_id = egui::Id::unique("g-folder-edit");
        let mut editing: bool = ui.ctx().data(|d| d.get_temp(editing_id)).unwrap_or(false);
        ui.horizontal(|ui| {
            ui.set_min_height(ROW_MIN_H);
            ui.spacing_mut().item_spacing.x = 12.0;
            let room = (ui.available_width() - 236.0).max(160.0);
            let font = mono(13.0);
            if editing {
                let edit = ui.add(
                    egui::TextEdit::singleline(&mut self.settings.game_dir)
                        .desired_width(room)
                        .font(font)
                        .margin(vec2(10.0, 7.0))
                        .hint_text("D:\\Games\\...\\Content"),
                );
                if !edit.has_focus() && !edit.lost_focus() && !edit.gained_focus() {
                    edit.request_focus();
                }
                if edit.lost_focus() {
                    self.settings.game_dir = self.settings.game_dir.trim().trim_matches('"').to_owned();
                    editing = false;
                }
            } else {
                let path = self.settings.game_dir.as_str();
                let fits = (room / (13.0 * 0.6)).floor() as usize;
                let (shown, ink) = if path.is_empty() { ("Click to type the folder".into(), TEXT_3) } else { (middle(path, fits), TEXT) };
                let response = ui
                    .allocate_ui_with_layout(vec2(room, 30.0), Layout::left_to_right(Align::Center), |ui| {
                        ui.set_width(room);
                        ui.add(egui::Label::new(RichText::new(shown).font(mono(13.0)).color(ink)).sense(Sense::click()).truncate())
                    })
                    .inner
                    .on_hover_cursor(egui::CursorIcon::Text)
                    .on_hover_text(if path.is_empty() { "Click to type the folder" } else { path });
                glass::focus_ring(ui, &response, response.rect.expand(2.0), 6.0);
                if response.clicked() {
                    editing = true;
                }
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                if glass::button(ui, None, "Browse…", false, true, false, 0.0).on_hover_text("Pick the folder in a dialog").clicked()
                    && let Some(dir) = pick_folder()
                {
                    self.settings.game_dir = dir.to_string_lossy().into_owned();
                }
                let scanning = self.detect_busy();
                if glass::button(ui, None, "Auto-detect", false, !scanning, false, 0.0)
                    .on_hover_text("Sweep every drive for the game and pick it for you")
                    .clicked()
                {
                    self.start_detect();
                }
            });
        });
        self.detect_strip(ui);
        ui.ctx().data_mut(|d| d.insert_temp(editing_id, editing));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::readysum;

    fn facts<'a>(folder: Folder, larp_ok: bool, summary: Option<&'a Summary>) -> ReadyFacts<'a> {
        ReadyFacts { folder, larp_ok, card: true, cannot: None, summary, mods: None, mods_words: "2 on", controls: "Keyboard" }
    }

    #[test]
    fn a_long_path_is_cut_in_the_middle() {
        let p = "D:\\Games\\Some Store\\Some Game\\Content";
        assert_eq!(middle(p, 100), p);
        let cut = middle(p, 20);
        assert_eq!(cut.chars().count(), 20);
        assert!(cut.starts_with("D:\\Games\\"));
        assert!(cut.ends_with("Content"));
        assert!(cut.contains('…'));
        assert_eq!(middle("short", 3), "short");
    }

    #[test]
    fn the_ready_list_says_what_is_missing_first_and_nothing_more() {
        let rows = ready_rows(&facts(Folder::None, true, None));
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].status, Status::Problem);
        assert_eq!(rows[0].button, Some(("Browse…".to_owned(), Do::Browse)));
        assert_eq!(rows[1].status, Status::Ready);
        assert_eq!(rows[1].button, None, "no button when nothing is wrong");
        let rows = ready_rows(&facts(Folder::Found, false, None));
        assert_eq!(rows[1].title, "Runtime pieces");
        assert_eq!(rows[1].status, Status::Problem);
        // No DirectX 12 card: its own row, said once.
        let rows = ready_rows(&ReadyFacts { card: false, ..facts(Folder::None, true, None) });
        let card = rows.iter().find(|r| r.title == "Graphics card").expect("the card's row");
        assert_eq!((card.status, card.detail.as_str()), (Status::Problem, "No DirectX 12 card was found"));
        assert!(card.more.contains("shader model 6.6 and ray tracing"));
    }

    #[test]
    fn the_ready_list_is_one_row_each_with_one_button_where_something_is_wrong() {
        let rows = ready_rows(&facts(Folder::Found, true, None));
        let titles: Vec<_> = rows.iter().map(|r| r.title).collect();
        assert_eq!(titles, ["Game folder", "Runtime pieces", "Game files", "Mods", "Controls"]);
        assert_eq!(rows[2].detail, "Checking what a start needs…");

        let clear = readysum::summarize(&[], Shaders::Ready, false);
        let rows = ready_rows(&facts(Folder::Found, true, Some(&clear)));
        let titles: Vec<_> = rows.iter().map(|r| r.title).collect();
        assert_eq!(titles, ["Game folder", "Runtime pieces", "Game files", "Shaders", "Mods", "Controls"]);
        assert!(rows.iter().all(|r| r.status == Status::Ready), "all ready");
        assert!(rows.iter().all(|r| r.button.is_none()), "nothing wrong, no buttons");
        assert_eq!(rows[4].detail, "2 on");
        assert_eq!(rows[5].click, Some(Do::Controls));

        // Two checks of a row: the worst one's line, both on hover, the fix.
        use crate::ready::{Check, Fetch};
        let checks = [
            Check { level: Level::Warn, title: "NVIDIA DLSS", text: "Not found. More words.".into(), fetch: None },
            Check { level: Level::Bad, title: "Direct3D 12 runtime", text: "Missing: get it".into(), fetch: Some(Fetch::Agility) },
            Check { level: Level::Warn, title: "Mod keys", text: "Two mods ask for F5".into(), fetch: None },
        ];
        let s = readysum::summarize(&checks, Shaders::Never, false);
        let rows = ready_rows(&facts(Folder::Found, true, Some(&s)));
        let runtime = &rows[1];
        assert_eq!((runtime.status, runtime.detail.as_str()), (Status::Problem, "Missing · 1 more"));
        assert!(runtime.more.contains("NVIDIA DLSS: Not found. More words."), "{}", runtime.more);
        assert_eq!(runtime.button, Some(("Get it".to_owned(), Do::Fix(Fix::Get(Fetch::Agility)))));
        let shaders = rows.iter().find(|r| r.title == "Shaders").expect("a shaders row");
        assert_eq!((shaders.status, shaders.button.clone()), (Status::NeedsCheck, Some(("Prepare now".to_owned(), Do::Fix(Fix::Prepare)))));
        let mods = rows.iter().find(|r| r.title == "Mods").expect("a mods row");
        assert_eq!((mods.status, mods.detail.as_str()), (Status::NeedsCheck, "Two mods ask for F5"));
        assert_eq!(mods.button, Some(("See mods".to_owned(), Do::Mods(Act::Show))));

        // Not checked: a short line, the whole one on hover.
        let unchecked = readysum::summarize(&[], Shaders::NotChecked, false);
        let rows = ready_rows(&facts(Folder::Found, true, Some(&unchecked)));
        let shaders = rows.iter().find(|r| r.title == "Shaders").expect("a shaders row");
        assert_eq!(shaders.detail, "Not checked yet");
        assert!(shaders.more.contains("build and driver"), "{}", shaders.more);
        assert_eq!(shaders.button, Some(("Check".to_owned(), Do::Fix(Fix::CheckShaders))));
    }

    #[test]
    fn a_mod_that_came_on_before_a_crash_has_its_button_and_its_undo_stays() {
        let look = ModsRow { detail: "Trainer came on before a crash".into(), more: String::new(), button: "Turn off Trainer".into(), act: Act::TurnOff(0), wants_look: true };
        let clear = readysum::summarize(&[], Shaders::Ready, false);
        let rows = ready_rows(&ReadyFacts { mods: Some(&look), ..facts(Folder::Found, true, Some(&clear)) });
        let mods = rows.iter().find(|r| r.title == "Mods").unwrap();
        assert_eq!((mods.status, mods.button.clone()), (Status::NeedsCheck, Some(("Turn off Trainer".to_owned(), Do::Mods(Act::TurnOff(0))))));
        // The way back after Turn off: Undo, though nothing is wrong.
        let undo = ModsRow { detail: "Trainer is off".into(), more: String::new(), button: "Undo".into(), act: Act::Undo, wants_look: false };
        let rows = ready_rows(&ReadyFacts { mods: Some(&undo), ..facts(Folder::Found, true, Some(&clear)) });
        let mods = rows.iter().find(|r| r.title == "Mods").unwrap();
        assert_eq!((mods.status, mods.button.clone()), (Status::Ready, Some(("Undo".to_owned(), Do::Mods(Act::Undo)))));
    }

    #[test]
    fn the_hero_says_almost_ready_with_the_first_problem() {
        let words = ("Ready to play".to_owned(), "60 fps".to_owned());
        let clear = readysum::summarize(&[], Shaders::Ready, false);
        let rows = ready_rows(&facts(Folder::Found, true, Some(&clear)));
        assert_eq!(hero_title(words.clone(), &rows), words);
        let rows = ready_rows(&ReadyFacts { card: false, ..facts(Folder::Found, true, Some(&clear)) });
        assert_eq!(hero_title(words, &rows), ("Almost ready".to_owned(), "Graphics card: No DirectX 12 card was found".to_owned()));
        // A card that can't run the game comes first, whatever else is wrong.
        let old = crate::cardcheck::tests_too_old_card();
        for (folder, summary) in [(Folder::Found, Some(&clear)), (Folder::None, None)] {
            let rows = ready_rows(&ReadyFacts { cannot: Some(&old), ..facts(folder, true, summary) });
            assert_eq!((rows[0].title, rows[0].status), ("Graphics card", Status::Problem));
            assert_eq!(rows[0].detail, "Can't run the game");
            assert!(rows[0].more.starts_with("AMD Radeon R9 200 Series has no"), "{}", rows[0].more);
            assert!(rows[0].more.contains("nothing is wrong with your files"), "{}", rows[0].more);
            assert_eq!(rows[0].button, None, "nothing here fixes it");
        }
        // One the option starts the game on is led to it.
        for card in [crate::cardcheck::tests_no_ray_tracing(), crate::cardcheck::tests_old_card()] {
            let rows = ready_rows(&ReadyFacts { cannot: Some(&card), ..facts(Folder::Found, true, Some(&clear)) });
            assert_eq!((rows[0].detail.as_str(), rows[0].status), ("Option is off", Status::Problem));
            assert_eq!(rows[0].button, Some(("Show option".to_owned(), Do::OldCard)));
        }
        // Not ready at all: the state's own words.
        let find = ("Let's find your game".to_owned(), "Pick the folder".to_owned());
        let rows = ready_rows(&facts(Folder::None, true, None));
        assert_eq!(hero_title(find.clone(), &rows), find);
    }

    #[test]
    fn with_no_bar_on_play_the_hero_says_the_game_is_starting_or_running() {
        use crate::run::Phase;
        assert_eq!(playing_words(&Phase::Idle, false), None);
        assert_eq!(playing_words(&Phase::Failed("x".into()), false), None);
        let (title, detail) = playing_words(&Phase::Preparing, false).expect("starting");
        assert_eq!((title.as_str(), detail.as_str()), ("Starting the game", "It opens in its own window"));
        let since = std::time::Instant::now();
        let (title, detail) = playing_words(&Phase::Running { pid: 1, since }, false).expect("running");
        assert_eq!((title.as_str(), detail.as_str()), ("Playing", "The game has just started"));
        // A safe mode start says so, and that it keeps nothing.
        let (_, detail) = playing_words(&Phase::Running { pid: 1, since }, true).expect("safe");
        assert_eq!(detail, "Safe mode: every mod off, nothing is saved");
    }

    #[test]
    fn levels_read_as_the_three_statuses() {
        assert_eq!(status_of(Level::Ok), Status::Ready);
        assert_eq!(status_of(Level::Note), Status::NeedsCheck);
        assert_eq!(status_of(Level::Warn), Status::NeedsCheck);
        assert_eq!(status_of(Level::Bad), Status::Problem);
    }
}
