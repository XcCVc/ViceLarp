//! The launcher's window, drawn as an instrument panel: a bar across the
//! top with the pages (Play, Mods, Runs, Graphics, Controls, Tools,
//! Language, About) and an indicator that slides to the one picked, pages
//! whose sections come in one after another, notes that slide in at the
//! corner, and a bar at the foot with the game's state and the Play button.

mod anim;
mod askfirst;
mod autopilot;
mod cmdpal;
mod fgrow;
mod firstrun;
mod language;
mod less;
mod markpaint;
mod modkeys;
mod bestset;
mod modlib;
mod diagram;
mod modtrial;
mod modfile;
mod glass;
mod guideui;
mod hidden;
mod holdrow;
mod hunt;
mod playnotices;
mod modwatch;
mod pages;
mod padnav;
mod perfprofile;
mod phonemap;
mod potato;
mod profiles;
mod prepcard;
mod problems;
mod qol;
mod history;
mod undo;
mod runspage;
mod savebanner;
mod benchcard;
mod skyline;
mod testcard;
mod freezes;
mod tabdots;
mod theme;
mod thispc;
mod timeline;
mod toast;
mod whatsnew;
mod updates;
mod welcome;
mod widgets;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use eframe::egui::{
    self, Align2, Color32, Id, Key, Margin, Modifiers, Rect, Sense, Stroke, StrokeKind,
    ViewportCommand, pos2, vec2,
};

use crate::cardtimes;
use crate::config::{self, Layout as Paths, Settings};
use crate::detect::{self, Candidate};
use crate::fmt;
use crate::gpu::{self, Card};
use crate::modman::{self, ModEntry};
use crate::motion;
use crate::ready;
use crate::run::{self, Game, Phase, Tool, Wake};
use crate::runs;
use theme::*;
use widgets::{Icon, Launch, PlayState};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Page {
    Play,
    Mods,
    Runs,
    Graphics,
    Controls,
    Tools,
    Language,
    About,
}

/// The pages: each with its icon, its name and its key in Classic, whose
/// tabs are in this order ([`page_keys`] gives the key in either look).
const PAGES: [(Page, Icon, &str, &str); 8] = [
    (Page::Play, Icon::Play, "Play", "Ctrl+1"),
    (Page::Mods, Icon::Spark, "Mods", "Ctrl+2"),
    (Page::Runs, Icon::Gauge, "Runs", "Ctrl+3"),
    (Page::Graphics, Icon::Display, "Graphics", "Ctrl+4"),
    (Page::Controls, Icon::Pad, "Controls", "Ctrl+5"),
    (Page::Language, Icon::Globe, "Language", "Ctrl+6"),
    (Page::Tools, Icon::Tools, "Tools", "Ctrl+7"),
    (Page::About, Icon::Info, "About", "Ctrl+8"),
];

/// The pages in the order the look on show lists them: Glass's sidebar
/// (its groups) or Classic's tabs. Ctrl and a number opens the page at
/// that place, so the Nth page listed is Ctrl+N.
fn key_order(glass: bool) -> [Page; 8] {
    if glass { glass::shell::nav_layout().0.map(|r| r.0) } else { PAGES.map(|p| p.0) }
}

/// The key that opens `page` in the look on show (`glass` or not).
fn page_keys_in(page: Page, glass: bool) -> &'static str {
    const KEYS: [&str; 8] = ["Ctrl+1", "Ctrl+2", "Ctrl+3", "Ctrl+4", "Ctrl+5", "Ctrl+6", "Ctrl+7", "Ctrl+8"];
    key_order(glass).iter().position(|p| *p == page).map_or("", |i| KEYS[i])
}

/// The key that opens `page` now.
fn page_keys(page: Page) -> &'static str {
    page_keys_in(page, glass::on())
}

/// What the latest start was: a normal Play, safe mode, or a round of the
/// mod hunt. Neither of the last two keeps anything of its run (play time,
/// figures, Autopilot), so `launcher.ini` reads the same after it.
#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
enum RunKind {
    #[default]
    Normal,
    Safe,
    Hunt,
}

/// How big the cache folder is, counted on a thread of its own.
#[derive(Clone, Copy, Default)]
pub struct CacheStats {
    pub bytes: u64,
    pub files: u64,
}

/// Whether the bar at the foot is drawn on `page`: everywhere but Play,
/// where the hero's Play is the page's one. F5 starts the game anywhere.
fn bar_shown(page: Page) -> bool {
    page != Page::Play
}

/// Whether loops that run for their own sake (the skyline's drift, a
/// shimmer) may run: not while the game starts or runs, when the PC's time
/// is the game's.
fn loops_may_run(phase: &Phase) -> bool {
    !phase.busy()
}

/// The game's exe, as last looked at ([`App::files_seen`]).
struct FilesSeen {
    at: std::time::Instant,
    game_dir: String,
    game: bool,
}

pub struct App {
    /// The look the window is in now (`glass::apply`); a change of
    /// `settings.look` is applied at the next frame.
    look_shown: config::Look,
    paths: Paths,
    settings: Settings,
    saved: Settings,
    card: Option<Card>,
    refresh_hz: Option<u32>,
    /// The primary display's size (`gpu::display_size`).
    display: Option<(u32, u32)>,
    page: Page,
    page_since: f64,
    /// Which way the last page change went along the tabs (`anim::begin_page`).
    page_travel: f32,
    game: Arc<Game>,
    tool: Arc<Tool>,
    wake: Wake,
    last_phase: Phase,
    confirm_clear: bool,
    /// From where to where Glass's page of options reached (`glass::bench`).
    parts_at: Option<(f32, f32)>,
    /// The picked mod's detail has its place beside the list (`modlib`).
    detail_beside: bool,
    /// Glass's Controls page (`glass::controls`).
    controls: glass::controls::ControlsView,
    /// The launcher moved about with a controller (`padnav`).
    padnav: padnav::PadNav,
    /// Potato mode's two-click switch (`crate::potato::Confirm`).
    potato_confirm: crate::potato::Confirm,
    /// "Hold my frame rate": its first click asked, "Turn on" not yet.
    hold_confirm: crate::potato::Confirm,
    /// Tools' fixes that need Administrator: which one asks first.
    fix_asks: pages::FixAsks,
    close_blocked: bool,
    show_output: bool,
    save_error: Option<String>,
    /// `launcher.ini` writes, on threads of their own (`config::IniWrites`):
    /// the one on its way and what it holds, and when a failed one is tried
    /// again.
    ini_writes: config::IniWrites,
    ini_sent: Option<(u64, Settings)>,
    ini_retry_at: f64,
    /// When the settings changed while a field was being typed in: written
    /// once the typing pauses.
    ini_dirty_since: Option<f64>,
    /// `launcher.ini` was there but could not be read: never written over
    /// this session, so the player's settings are not lost.
    ini_unreadable: bool,
    grads: Gradients,
    cjk: LateFont,
    toasts: Vec<toast::Toast>,
    saved_at: f64,
    cache: Arc<Mutex<Option<CacheStats>>>,
    cache_busy: Arc<AtomicBool>,
    /// The ready check's result and what it was worked out for.
    ready: Arc<Mutex<Option<(String, Vec<ready::Check>)>>>,
    ready_busy: Arc<AtomicBool>,
    /// When the ready check last started (seconds of the window's clock).
    ready_at: f64,
    tool_was_busy: bool,
    window_now: Option<[f32; 4]>,
    started_at: Option<std::time::Instant>,
    /// Auto-detect: the candidates found (None until a sweep finishes), the
    /// sweep's busy flag, and whether its result has been acted on (so a
    /// found folder is filled in and announced only once).
    detected: Arc<Mutex<Option<Vec<Candidate>>>>,
    detect_busy: Arc<AtomicBool>,
    detect_seen: bool,
    /// Directories read so far by the running sweep, for a live count.
    detect_progress: Arc<std::sync::atomic::AtomicUsize>,
    /// The mods found in the mods folders, and whether they have been read yet.
    mods: Vec<ModEntry>,
    mods_scanned: bool,
    /// The mod library: GitHub's mods for larp, from `modlib.tsv`, and its
    /// refresh (`ui/modlib.rs`).
    modlib: modlib::ModLib,
    /// Mods installed from the library on trial (`ui/modtrial.rs`).
    trial: modtrial::TrialView,
    /// A mod file you downloaded, added on trial (`ui/modfile.rs`).
    modfile: modfile::FileView,
    /// Moving in from the folder played from (`crate::migrate`), while its
    /// shaders and mods are copied, and until the result is shown.
    moving: Option<Moving>,
    /// The switches the running game started with, kept with its figures
    /// when it ends.
    run_switches: Option<Vec<(String, String)>>,
    /// What the latest start was, and whether its end is still to be
    /// followed (`follow_phase`).
    run_kind: RunKind,
    run_open: bool,
    /// The kept run the Runs page compares the latest with, by its place
    /// (none: the one before the latest).
    compare_with: Option<usize>,
    /// The card's time a timing run logged, read from the logs on a thread
    /// of its own (none: not found, or not read yet).
    card_times: Arc<Mutex<Option<cardtimes::Found>>>,
    /// What the latest run timed by itself.
    card_samples: Arc<Mutex<cardtimes::Samples>>,
    card_times_busy: Arc<AtomicBool>,
    /// Which upscaler version answered in the latest run ("FSR 4.0.2"), read
    /// with the card's times.
    upscaler_ran: Arc<Mutex<Option<String>>>,
    /// The FSR pre-check: which FSR versions AMD's runtime offers on the
    /// card, asked before the game starts (`crate::fsrprobe`).
    fsr_probe: crate::fsrprobe::Asker,
    /// Whether a card of this PC can run the game at all, asked at the start
    /// where it is not known (`crate::cardcheck`).
    card_check: crate::cardcheck::Asker,
    /// "Find my saves": the Play page's notice and its search (`savebanner`).
    savefind: crate::savefind::Finder,
    /// The save timeline on the Tools page (`timeline`).
    timeline: timeline::TimelineView,
    /// "Hold my frame rate" on the Graphics page (`holdrow`).
    hold: crate::holdswitch::Switch,
    /// The graphics rows as the next start takes them (`crate::f10rows`).
    f10_seen: crate::f10rows::Seen,
    game_text: crate::gametext::GameText,
    /// The Tools page's Windows check (`crate::pccheck`).
    pc_check: crate::pccheck::Reader,
    /// The Arabic pack's font samples on the Language page.
    font_samples: language::FontSamples,
    /// Mod profiles (`crate::profiles`) and their row on the Mods card.
    files_seen: std::cell::RefCell<Option<FilesSeen>>,
    /// Whether larp.exe is in place, looked at on the ready check's timer
    /// ([`App::look_for_larp`]), not every frame.
    larp_there: bool,
    profiles: crate::profiles::Store,
    /// profiles.ini was there at start but could not be read: it is not
    /// written over.
    profiles_unreadable: Option<String>,
    profiles_view: profiles::ProfilesView,
    /// The first start's "Getting ready" card (`firstrun`).
    firstrun: firstrun::FirstRunView,
    /// The Runs page's benchmark results (`benchcard`).
    benches: benchcard::Benches,
    /// "Test my PC" (`testcard`).
    testpc: testcard::TestView,
    /// The frame rate now and the Discord status, on a thread of their own.
    presence: Option<crate::presence::Presence>,
    /// The Shaders card: `larp prep` and older caches (`prepcard`).
    prepcard: prepcard::PrepCard,
    /// Autopilot's notice after a run (`autopilot`).
    autopilot: autopilot::AutopilotView,
    /// What now asks first, said on the Play page (`askfirst`).
    askfirst: askfirst::AskFirstView,
    /// The "What's new" card over everything (`whatsnew`).
    whatsnew: whatsnew::WhatsNewView,
    /// The Updates card and the updater's threads (`updates`).
    updates: updates::UpdatesView,
    /// The mod hunt (`hunt`): finding the mod that crashes the game.
    hunt: hunt::HuntView,
    /// The welcome as the window opens (`welcome`).
    welcome: welcome::WelcomeView,
    /// The Graphics page's performance profiles and auto-tune (`perfprofile`).
    tune: perfprofile::TuneView,
    /// The Tools page's "This PC" readings (`thispc`).
    this_pc: thispc::ThisPcView,
    /// Autopilot for mods: the mods of each run, and its card (`modwatch`).
    modwatch: modwatch::ModWatchView,
    /// The Mods page's Mod keys card (`ui/modkeys.rs`).
    modkeys: modkeys::ModKeysView,
    /// The Runs page's Find my best settings card (`ui/bestset.rs`).
    best: bestset::BestView,
    /// The palette, the shortcut sheet and the other conveniences (`qol`).
    qol: qol::Qol,
    /// Problem reports: entries, the token and the queue (`problems`).
    problems: problems::ProblemsView,
}

/// What the bar at the foot says and offers (`App::bar_state`).
struct Bar {
    lamp_colour: Color32,
    state: &'static str,
    status: String,
    launch: Launch,
    detail: String,
    safe_button: bool,
}

struct Moving {
    from: std::path::PathBuf,
    progress: Arc<crate::migrate::Progress>,
    result: Arc<Mutex<Option<String>>>,
}

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>, paths: Paths) -> Self {
        #[cfg(windows)]
        title_bar::dark(cc);
        // Saves, settings and the root files of the folder played from come first,
        // so the settings read below are the player's own (`crate::migrate`).
        let local = std::env::var_os("LOCALAPPDATA").map(std::path::PathBuf::from);
        let moved = crate::migrate::source(&paths, local.as_deref()).map(|src| {
            let first = crate::migrate::quick(&src, &paths);
            (src, first)
        });
        // No launcher.ini yet (nor one moved in): a first start, whose card
        // is "Getting ready", not "What's new".
        let first_start = !paths.settings_file().is_file();
        // A power plan a launcher that ended mid-run left switched goes back,
        // unless that run's game is still going (its live file is fresh).
        if crate::pccheck::restore_path(&paths.root).is_file()
            && crate::live::read(&paths.logs(), 0, std::time::SystemTime::now()).is_none()
        {
            let root = paths.root.clone();
            std::thread::spawn(move || crate::pccheck::after_play(&root));
        }
        // Only a missing file starts from the defaults: one another program
        // holds is not written over with them.
        let (mut settings, ini_unreadable) = match config::read_ini(&paths.settings_file()) {
            config::IniRead::Text(text) => (Settings::parse(&text), None),
            config::IniRead::Missing => (Settings::default(), None),
            config::IniRead::Unreadable(e) => (Settings::default(), Some(e)),
        };
        // What the file holds: nothing is written until something changes
        // (a first start writes the file at once). What the read turned off
        // that acted by itself is written once and said once.
        let (held, switched_off) = settings.as_read();
        let loaded = (!first_start && ini_unreadable.is_none()).then_some(held);
        // The play tally's first start: it begins with the runs kept, once
        // (`crate::playstats`).
        if ini_unreadable.is_none() {
            settings.tally.seed(&settings.runs, settings.sessions, fmt::now(), crate::played::utc_offset());
            // What the kept runs already teach about the settings, for a
            // launcher that has learned nothing yet (an empty ledger again
            // learns only from the same runs: nothing is counted twice).
            if settings.costs.is_empty() {
                settings.costs = crate::costs::from_runs(&settings.runs);
            }
        }
        if settings.game_dir.is_empty()
            && let Ok(text) = std::fs::read_to_string(paths.game_dir_file())
            && let Some(dir) = text.lines().next().and_then(config::clean_path)
        {
            settings.game_dir = dir;
        }
        // What F10 changed of the shared graphics rows since the launcher
        // last saw them (a run started without it, a hand in the file).
        crate::f10rows::read_back_file(&mut settings, &paths);
        crate::saves::set_mirror(config::clean_path(&settings.backup_mirror).map(std::path::PathBuf::from));
        let (card, refresh_hz) = gpu::detect();
        let display = gpu::display_size();
        // For a player who has played: the output fitted to a 1440p or 1080p
        // screen where nothing chose one, and a frame-rate cap nobody chose
        // (the game held its own 60), each worked out and offered on the
        // Play page, never made by themselves (`askfirst`). The Series S
        // guard is kept in step at once and says what it changed
        // (`fitscreen::follow`).
        let (fit_offer, guard, cap_offer) = {
            let vram_mb = card.as_ref().map(|c| c.vram_mb);
            let played = settings.sessions > 0;
            let files = screen_files(&settings, &paths);
            let fit = played
                .then(|| askfirst::fit_offer(&mut settings, |s| files.fit(s, display, vram_mb)))
                .flatten();
            let guard = screen_files(&settings, &paths).follow(&mut settings, vram_mb);
            let files = screen_files(&settings, &paths);
            let cap = played
                .then(|| askfirst::cap_offer(&settings, |s| files.cap(s, refresh_hz, vram_mb)))
                .flatten();
            (fit, guard, cap)
        };
        let ctx = cc.egui_ctx.clone();
        let wake: Wake = Arc::new(move || ctx.request_repaint());
        // The preview opens on the page it is asked for, for screenshots.
        #[cfg(feature = "preview")]
        let page = match std::env::var("LARPCITY_PREVIEW_PAGE").as_deref() {
            Ok("mods") => Page::Mods,
            Ok("runs") => Page::Runs,
            Ok("graphics") => Page::Graphics,
            Ok("controls") => Page::Controls,
            Ok("tools") => Page::Tools,
            Ok("language") => Page::Language,
            Ok("about") => Page::About,
            _ => Page::Play,
        };
        #[cfg(not(feature = "preview"))]
        let page = Page::Play;
        // After the move above, which may bring the profiles file along.
        let (profiles, profiles_unreadable) = match crate::profiles::Store::load(&paths.root) {
            Ok(p) => (p, None),
            Err(e) => (crate::profiles::Store::default(), Some(e)),
        };
        // The look's fonts and egui's colours (Classic: `install_fonts` and
        // `style`, as always).
        glass::apply(&cc.egui_ctx, settings.look);
        let look_shown = settings.look;
        let mut app = Self {
            look_shown,
            saved: loaded.unwrap_or_else(|| Settings {
                game_dir: "\u{0}".into(),
                ..settings.clone()
            }),
            settings,
            paths,
            card,
            refresh_hz,
            display,
            page,
            page_since: 0.0,
            page_travel: 0.0,
            game: Arc::new(Game::default()),
            tool: Arc::new(Tool::default()),
            wake,
            last_phase: Phase::Idle,
            confirm_clear: false,
            fix_asks: pages::FixAsks::default(),
            parts_at: None,
            detail_beside: false,
            controls: glass::controls::ControlsView::default(),
            padnav: padnav::PadNav::default(),
            potato_confirm: {
                #[allow(unused_mut)]
                let mut c = crate::potato::Confirm::default();
                // The preview can open with the first click made, for screenshots.
                #[cfg(feature = "preview")]
                if std::env::var("LARPCITY_PREVIEW_POTATO").as_deref() == Ok("asked") {
                    c.click();
                }
                c
            },
            hold_confirm: crate::potato::Confirm::default(),
            close_blocked: false,
            show_output: false,
            save_error: ini_unreadable.as_ref().map(|e| {
                format!(
                    "launcher.ini could not be read ({e}): nothing is saved this time, so your settings in it are kept. Close what holds it and start ViceLarp again."
                )
            }),
            ini_writes: config::IniWrites::default(),
            ini_sent: None,
            ini_retry_at: f64::NEG_INFINITY,
            ini_dirty_since: None,
            ini_unreadable: ini_unreadable.is_some(),
            grads: Gradients::new(&cc.egui_ctx),
            cjk: LateFont::default(),
            toasts: Vec::new(),
            saved_at: -10.0,
            cache: Arc::new(Mutex::new(None)),
            cache_busy: Arc::new(AtomicBool::new(false)),
            ready: Arc::new(Mutex::new(None)),
            ready_busy: Arc::new(AtomicBool::new(false)),
            ready_at: f64::NEG_INFINITY,
            tool_was_busy: false,
            window_now: None,
            started_at: None,
            detected: Arc::new(Mutex::new(None)),
            detect_busy: Arc::new(AtomicBool::new(false)),
            detect_seen: false,
            detect_progress: Arc::new(std::sync::atomic::AtomicUsize::new(0)),
            mods: Vec::new(),
            mods_scanned: false,
            modlib: modlib::ModLib::default(),
            trial: modtrial::TrialView::default(),
            modfile: modfile::FileView::default(),
            moving: None,
            run_switches: None,
            run_kind: RunKind::Normal,
            run_open: false,
            compare_with: None,
            card_times: Arc::new(Mutex::new(None)),
            card_samples: Arc::default(),
            card_times_busy: Arc::new(AtomicBool::new(false)),
            upscaler_ran: Arc::new(Mutex::new(None)),
            fsr_probe: crate::fsrprobe::Asker::default(),
            card_check: crate::cardcheck::Asker::default(),
            savefind: crate::savefind::Finder::default(),
            timeline: timeline::TimelineView::default(),
            hold: Default::default(),
            f10_seen: Default::default(),
            game_text: Default::default(),
            pc_check: Default::default(),
            font_samples: Default::default(),
            files_seen: std::cell::RefCell::new(None),
            larp_there: false,
            profiles,
            profiles_unreadable,
            profiles_view: profiles::ProfilesView::default(),
            firstrun: firstrun::FirstRunView::default(),
            benches: benchcard::Benches::default(),
            testpc: testcard::TestView::default(),
            presence: None,
            prepcard: prepcard::PrepCard::default(),
            autopilot: autopilot::AutopilotView::default(),
            askfirst: askfirst::AskFirstView::default(),
            whatsnew: whatsnew::WhatsNewView::default(),
            updates: updates::UpdatesView::default(),
            hunt: hunt::HuntView::default(),
            welcome: welcome::WelcomeView::default(),
            tune: perfprofile::TuneView::default(),
            this_pc: thispc::ThisPcView::default(),
            modwatch: modwatch::ModWatchView::default(),
            modkeys: modkeys::ModKeysView::default(),
            best: bestset::BestView::default(),
            qol: qol::Qol::default(),
            problems: problems::ProblemsView::default(),
        };
        // The page the last start ended on.
        app.look_for_larp();
        // The FSR files' sums, kept so a start does not read them again.
        ready::keep_fsr_sums_in(app.paths.root.join("fsr-sums.txt"));
        app.qol_at_start();
        // No thread until it is wanted (`sync_presence`).
        app.presence = Some(crate::presence::Presence::new(
            Arc::clone(&app.game),
            app.paths.logs(),
            app.wake.clone(),
        ));
        #[cfg(feature = "preview")]
        if let Some(phase) = preview::phase() {
            if let Ok(mut p) = app.game.phase.lock() {
                *p = phase.clone();
            }
            app.last_phase = phase;
        }
        // The stand-in run's stutter map (preview builds only).
        #[cfg(feature = "preview")]
        if std::env::var_os("LARPCITY_PREVIEW_FREEZES").is_some() {
            crate::freezes::preview_into(&app.paths.logs());
        }
        #[cfg(feature = "preview")]
        if let Some(phase) = preview::safe() {
            if let Ok(mut p) = app.game.phase.lock() {
                *p = phase.clone();
            }
            app.last_phase = phase;
            app.run_kind = RunKind::Safe;
        }
        if let Some((src, first)) = moved {
            app.start_moving(&cc.egui_ctx, src, first);
        }
        // LarpCity.exe is ViceLarp.exe now: an old one beside it would save
        // launcher.ini without the keys it does not know (`crate::oldname`).
        if let Ok(me) = std::env::current_exe()
            && let (Some(dir), Some(name)) = (me.parent(), me.file_name().and_then(|n| n.to_str()))
            && crate::oldname::retire(dir, name)
        {
            app.toast(
                &cc.egui_ctx,
                Icon::Check,
                GOOD,
                "The launcher is ViceLarp.exe now: the old LarpCity.exe is LarpCity.exe.old",
            );
        }
        // The welcome plays over the first frames while the rest goes on.
        app.welcome_at_start(first_start);
        app.count_cache();
        // What now asks first, said and offered on the Play page.
        app.askfirst_at_start(&switched_off);
        app.askfirst.fit = fit_offer;
        app.askfirst.guard = guard;
        app.askfirst.cap = cap_offer;
        // Older copies of the cache Autopilot was deleting when it closed.
        app.autopilot_at_start();
        // A mod hunt going, and the mods of a round cut short put back.
        app.hunt_at_start();
        app.read_card_times();
        // A PC test a launcher closed during: its report, or a wait for its game.
        app.testpc_at_start();
        // The mod library's copy, asked for again when it is a day old.
        app.modlib_at_start();
        // Mods installed on trial: an install or a turn-off cut short, finished.
        app.trial_at_start();
        // The mod update watcher is not started here: Mods Refresh and
        // Tools Check run it (`trial_watch`).
        // No saves here (and none moved in above)? Look for them on every drive.
        app.saves_at_start();
        // A new build's first start: what changed, in a card over the rest.
        app.whatsnew_at_start(cc.egui_ctx.input(|i| i.time), first_start);
        // What an update left, cleaned up; the zips in Downloads, looked at once.
        app.updates_at_start(&cc.egui_ctx);
        // A run the launcher did not see end, then the problems waiting.
        app.problems_at_start();
        // A card the game can't start on is said now, not after a Play.
        if crate::cardcheck::worth_asking(app.card.as_ref(), app.settings.play_seconds, crate::autotune::on_wine()) {
            app.card_check.start(app.wake.clone());
        }
        // Nothing picked yet? Start sweeping the drives straight away, so a
        // suggestion is ready by the time the player looks at the Play page.
        if config::clean_path(&app.settings.game_dir).is_none() {
            app.start_detect();
        }
        app
    }

    /// Sweeps every drive for the game on a thread of its own, newest result
    /// replacing any earlier one. Cheap to call again (the button, or Play
    /// with no folder); a sweep already running is left to finish.
    fn start_detect(&mut self) {
        if self.detect_busy.swap(true, Ordering::Relaxed) {
            return;
        }
        if let Ok(mut d) = self.detected.lock() {
            *d = None;
        }
        self.detect_seen = false;
        self.detect_progress.store(0, Ordering::Relaxed);
        let slot = Arc::clone(&self.detected);
        let busy = Arc::clone(&self.detect_busy);
        let progress = Arc::clone(&self.detect_progress);
        let wake = self.wake.clone();
        let _ = std::thread::Builder::new()
            .name("game-detect".into())
            .spawn(move || {
                let found = detect::find_on_disk(&detect::ScanOpts::default(), &progress);
                if let Ok(mut d) = slot.lock() {
                    *d = Some(found);
                }
                busy.store(false, Ordering::Relaxed);
                wake();
            });
    }

    fn detect_busy(&self) -> bool {
        self.detect_busy.load(Ordering::Relaxed)
    }

    /// Directories the running sweep has read so far.
    fn detect_scanned(&self) -> usize {
        self.detect_progress.load(Ordering::Relaxed)
    }

    /// Re-read the mods folders into `self.mods`.
    fn refresh_mods(&mut self) {
        self.mods = modman::scan(&self.paths.root);
        self.mods_scanned = true;
    }

    /// The primary mods folder (`<root>\mods`), made if it is missing, so
    /// "Open folder" always lands somewhere and the loader has a place to look.
    fn mods_folder(&self) -> std::path::PathBuf {
        let dir = self.paths.root.join("mods");
        let _ = std::fs::create_dir_all(&dir);
        dir
    }

    /// Open a folder in the system file browser (Windows Explorer).
    #[cfg(windows)]
    fn open_folder(path: &std::path::Path) {
        let _ = std::process::Command::new("explorer.exe").arg(path).spawn();
    }
    #[cfg(not(windows))]
    fn open_folder(_path: &std::path::Path) {}

    /// The candidates from the last finished sweep (None while the first is
    /// still running).
    fn detected(&self) -> Option<Vec<Candidate>> {
        self.detected.lock().ok().and_then(|d| d.clone())
    }

    /// When a sweep finishes: if nothing is picked yet, fill in the best match
    /// and announce it (once); if the sweep found nothing, say so (once).
    fn poll_detect(&mut self, ctx: &egui::Context) {
        if self.detect_busy() || self.detect_seen {
            return;
        }
        let Some(found) = self.detected() else {
            return;
        };
        self.detect_seen = true;
        let empty = config::clean_path(&self.settings.game_dir).is_none();
        match detect::best(found) {
            Some(best) if empty => {
                self.settings.game_dir = best.dir.to_string_lossy().into_owned();
                self.toast(
                    ctx,
                    Icon::Spark,
                    GOOD,
                    format!("Found your game: {}", best.dir.display()),
                );
            }
            Some(_) => {}
            None if empty => self.toast(
                ctx,
                Icon::Info,
                WEAK,
                "No game found on your drives — pick the folder yourself.",
            ),
            None => {}
        }
    }

    /// Counts the cache folder's files and bytes on a thread of its own.
    fn count_cache(&self) {
        if self.cache_busy.swap(true, Ordering::Relaxed) {
            return;
        }
        let dir = self.paths.cache();
        let slot = Arc::clone(&self.cache);
        let busy = Arc::clone(&self.cache_busy);
        let wake = self.wake.clone();
        let _ = std::thread::Builder::new()
            .name("cache-size".into())
            .spawn(move || {
                let mut stats = CacheStats::default();
                let mut stack = vec![dir];
                while let Some(dir) = stack.pop() {
                    let Ok(entries) = std::fs::read_dir(&dir) else {
                        continue;
                    };
                    for entry in entries.flatten() {
                        let Ok(kind) = entry.file_type() else {
                            continue;
                        };
                        if kind.is_dir() {
                            stack.push(entry.path());
                        } else if let Ok(meta) = entry.metadata() {
                            stats.files += 1;
                            stats.bytes += meta.len();
                        }
                    }
                }
                if let Ok(mut s) = slot.lock() {
                    *s = Some(stats);
                }
                busy.store(false, Ordering::Relaxed);
                wake();
            });
    }

    /// Finds the card's time of the last timing run in the logs on a thread
    /// of its own: a long play.log takes a moment to read through.
    fn read_card_times(&self) {
        if self.card_times_busy.swap(true, Ordering::Relaxed) {
            return;
        }
        let logs = self.paths.logs();
        let slot = Arc::clone(&self.card_times);
        let samples = Arc::clone(&self.card_samples);
        let ran = Arc::clone(&self.upscaler_ran);
        let busy = Arc::clone(&self.card_times_busy);
        let wake = self.wake.clone();
        let _ = std::thread::Builder::new()
            .name("card-times".into())
            .spawn(move || {
                let found = cardtimes::find(&logs);
                if let Ok(mut s) = slot.lock() {
                    *s = found;
                }
                let timed = cardtimes::samples(&logs);
                if let Ok(mut s) = samples.lock() {
                    *s = timed;
                }
                let upscaler = cardtimes::upscaler_ran(&logs);
                if let Ok(mut s) = ran.lock() {
                    *s = upscaler;
                }
                busy.store(false, Ordering::Relaxed);
                wake();
            });
    }

    fn found_card_times(&self) -> Option<cardtimes::Found> {
        self.card_times.lock().ok().and_then(|f| f.clone())
    }

    /// What `run` timed by itself, if it is the latest.
    fn card_samples_of(&self, run: &runs::Run) -> Vec<cardtimes::Sample> {
        self.card_samples.lock().map(|s| s.of_run(run.ended).to_vec()).unwrap_or_default()
    }

    /// What the ready check depends on among the settings, and what the FSR
    /// pre-check knows.
    fn ready_key(&self) -> String {
        let s = &self.settings;
        let mut key = [
            &s.game_dir,
            &s.upscaler,
            &s.frame_generator,
            &s.console,
            &s.extra_env,
        ]
        .map(|v| v.as_str())
        .join("\u{1f}");
        key.push('\u{1f}');
        key.push_str(&format!("{:?}", self.fsr_shown()));
        key
    }

    /// What the FSR pre-check knows for the files, card and driver now.
    fn fsr_shown(&self) -> crate::fsrprobe::Shown {
        self.fsr_probe.shown(self.settings.fsr_probe.as_ref())
    }

    /// Whether FSR is of use here, so worth asking about: a Radeon, or FSR
    /// picked.
    fn fsr_wanted(&self) -> bool {
        self.card.as_ref().is_some_and(|c| c.vendor == gpu::AMD)
            || self.settings.upscaler == "fsr"
            || self.settings.frame_generator == "fsr"
    }

    /// Every frame: the FSR pre-check's answer taken in (and kept in
    /// launcher.ini), its probe ended while the game runs, and a look
    /// started when one is wanted and nothing else has the card or the
    /// files: no game, no download, no update, no move.
    fn poll_fsr_probe(&mut self) {
        if let Some(kept) = self.fsr_probe.take() {
            self.settings.fsr_probe = Some(kept);
        }
        if self.game.phase().busy() {
            self.fsr_probe.stop();
            return;
        }
        if !self.fsr_probe.wanted()
            || !self.fsr_wanted()
            || self.tool.is_busy()
            || self.updating()
            || self.moving_percent().is_some()
        {
            return;
        }
        let Some(card) = &self.card else { return };
        let env = self.settings.environment(&self.paths);
        let dir = ready::upscaler_dirs(&env, &self.paths.larp_exe, &self.paths.root).0;
        self.fsr_probe.start(dir, card, self.settings.fsr_probe.clone(), self.wake.clone());
    }

    /// Runs the ready check on a thread of its own when the settings it
    /// reads changed, every 20 s otherwise (a file put in place by hand),
    /// or at once with `now_please`.
    fn refresh_ready(&mut self, now: f64, now_please: bool) {
        let key = self.ready_key();
        let fresh = self
            .ready
            .lock()
            .ok()
            .is_some_and(|r| r.as_ref().is_some_and(|(k, _)| *k == key));
        if (fresh && !now_please && now - self.ready_at < 20.0)
            || self.ready_busy.swap(true, Ordering::Relaxed)
        {
            return;
        }
        self.ready_at = now;
        self.look_for_larp();
        // The FSR files may have changed too: the pre-check looks again
        // (their sums are read again only if they did).
        self.fsr_probe.want();
        let (settings, layout) = (self.settings.clone(), self.paths.clone());
        let amd = self.card.as_ref().is_some_and(|c| c.vendor == gpu::AMD);
        let rdna4 = self.card.as_ref().and_then(Card::amd_generation) == Some("RDNA 4");
        let fsr_offered = self.fsr_shown();
        let slot = Arc::clone(&self.ready);
        let busy = Arc::clone(&self.ready_busy);
        let wake = self.wake.clone();
        let _ = std::thread::Builder::new()
            .name("ready-check".into())
            .spawn(move || {
                let mut facts = ready::gather(&settings, &layout, amd);
                facts.fsr_offered = fsr_offered;
                facts.rdna4 = rdna4;
                let checks = ready::checks(&facts);
                if let Ok(mut r) = slot.lock() {
                    *r = Some((key, checks));
                }
                busy.store(false, Ordering::Relaxed);
                wake();
            });
    }

    fn cache_stats(&self) -> Option<CacheStats> {
        self.cache.lock().ok().and_then(|s| *s)
    }

    /// Writes `launcher.ini` (and `game-dir.txt` for the batch launchers)
    /// when anything changed, on a thread of its own: a click never waits
    /// on the disk. While a field is typed in, once the typing pauses.
    fn save_if_changed(&mut self, ctx: &egui::Context) {
        let now = ctx.input(|i| i.time);
        // A write done: what it wrote is what the file holds now.
        if let Some((number, result)) = self.ini_writes.take_done()
            && let Some((_, written)) = self.ini_sent.take_if(|(n, _)| *n == number)
        {
            match result {
                Ok(()) => {
                    let first = self.saved.game_dir == "\u{0}";
                    if !first {
                        self.saved_at = now;
                    }
                    self.save_error = None;
                    self.saved = written;
                }
                // Tried again in a moment: a file held for a moment (an
                // antivirus scan) is written once it is let go.
                Err(e) => {
                    self.save_error = Some(e);
                    self.ini_retry_at = now + 3.0;
                }
            }
        }
        // After an update the new launcher has started: launcher.ini is its.
        if self.updates.handed_over() || self.ini_unreadable {
            return;
        }
        if self.settings == self.saved {
            self.ini_dirty_since = None;
            return;
        }
        if self.ini_sent.as_ref().is_some_and(|(_, s)| *s == self.settings) {
            return;
        }
        if now < self.ini_retry_at {
            ctx.request_repaint_after(std::time::Duration::from_secs_f64(self.ini_retry_at - now));
            return;
        }
        const TYPING: f64 = 0.6;
        let since = *self.ini_dirty_since.get_or_insert(now);
        if ctx.text_edit_focused() && now - since < TYPING {
            ctx.request_repaint_after(std::time::Duration::from_secs_f64(TYPING - (now - since)));
            return;
        }
        self.ini_dirty_since = None;
        let files = self.ini_files();
        let wake = self.wake.clone();
        let number = self.ini_writes.send(files, move || wake());
        self.ini_sent = Some((number, self.settings.clone()));
    }

    /// Writes the settings now, after any write going: before the window
    /// closes, and before an update starts the new launcher.
    fn save_now(&mut self) {
        if self.ini_unreadable || self.settings == self.saved {
            return;
        }
        let files = self.ini_files();
        match self.ini_writes.now(&files) {
            Ok(()) => {
                self.saved = self.settings.clone();
                self.ini_sent = None;
                self.save_error = None;
            }
            Err(e) => self.save_error = Some(e),
        }
    }

    /// `launcher.ini` and, when the game folder changed, `game-dir.txt`.
    fn ini_files(&self) -> Vec<(std::path::PathBuf, String)> {
        let mut files = vec![(self.paths.settings_file(), self.settings.to_ini())];
        if self.settings.game_dir != self.saved.game_dir
            && let Some(dir) = config::clean_path(&self.settings.game_dir)
        {
            files.push((self.paths.game_dir_file(), format!("{dir}\r\n")));
        }
        files
    }

    fn game_ok(&self) -> bool {
        self.files_seen().0
    }

    fn ready(&self) -> bool {
        let (game, larp) = self.files_seen();
        game && larp
    }

    /// The card that can't run the game as the settings are
    /// (`crate::cardcheck`); Play stays there, a wrong answer stops nobody.
    fn card_cannot(&self) -> Option<crate::cardcheck::Cannot> {
        self.card_check.cannot(self.settings.old_card)
    }

    /// Whether larp.exe is in place: looked at when the ready check runs
    /// (every 20 s on the Play page, and at once after a download), never
    /// every frame.
    fn look_for_larp(&mut self) {
        self.larp_there = self.paths.larp_exe.is_file();
    }

    /// Whether the game's exe and larp.exe are there: the game's looked at
    /// no more than twice a second (the frame asks many times) and again at
    /// once when the game folder changes; larp.exe on the ready timer.
    fn files_seen(&self) -> (bool, bool) {
        let mut seen = self.files_seen.borrow_mut();
        let fresh = seen.as_ref().is_some_and(|s| {
            s.at.elapsed() < std::time::Duration::from_millis(500) && s.game_dir == self.settings.game_dir
        });
        if !fresh {
            *seen = Some(FilesSeen {
                at: std::time::Instant::now(),
                game_dir: self.settings.game_dir.clone(),
                game: self.settings.game_exe().is_some_and(|p| p.is_file()),
            });
        }
        (seen.as_ref().is_some_and(|s| s.game), self.larp_there)
    }

    /// Announces the first part of a move and copies the rest (shaders, mods)
    /// on a thread.
    fn start_moving(
        &mut self,
        ctx: &egui::Context,
        src: crate::migrate::Source,
        first: std::io::Result<crate::migrate::Brought>,
    ) {
        match first {
            Ok(b) => {
                let text = if b.titles > 0 {
                    format!(
                        "Your saves are here: brought over from {}. Copying your compiled shaders next.",
                        src.shown.display()
                    )
                } else {
                    format!("Copying the rest from {}", src.shown.display())
                };
                self.toast(ctx, Icon::Disk, GOOD, text);
            }
            Err(e) => {
                self.toast(
                    ctx,
                    Icon::Warn,
                    WARN,
                    format!(
                        "Could not bring your saves over from {}: {e}",
                        src.shown.display()
                    ),
                );
                return;
            }
        }
        let progress = Arc::new(crate::migrate::Progress::default());
        let result = Arc::new(Mutex::new(None));
        let (paths, wake) = (self.paths.clone(), self.wake.clone());
        let (p, r, from) = (
            Arc::clone(&progress),
            Arc::clone(&result),
            src.shown.clone(),
        );
        let spawned = std::thread::Builder::new().name("move-in".into()).spawn(move || {
            let text = match crate::migrate::slow(&src, &paths, &p) {
                Ok(b) => b.describe(&src.shown),
                Err(e) => format!("Your compiled shaders could not all be copied ({e}); the game compiles what is missing."),
            };
            if let Ok(mut slot) = r.lock() {
                *slot = Some(text);
            }
            // After the result is kept: the window takes it once this is set.
            p.finished.store(true, Ordering::Release);
            wake();
        });
        if spawned.is_ok() {
            self.moving = Some(Moving {
                from,
                progress,
                result,
            });
        }
    }

    /// Shows a finished move once, and keeps the window drawing while one runs.
    fn poll_moving(&mut self, ctx: &egui::Context) {
        let Some(m) = &self.moving else { return };
        if m.progress.busy() {
            ctx.request_repaint_after(std::time::Duration::from_millis(250));
            return;
        }
        let text = m.result.lock().ok().and_then(|mut r| r.take());
        self.moving = None;
        self.count_cache();
        self.prepcard.cache_changed();
        if let Some(text) = text {
            self.toast(ctx, Icon::Check, GOOD, text);
        }
    }

    /// While a move copies shaders: how far it is.
    fn moving_percent(&self) -> Option<u32> {
        self.moving
            .as_ref()
            .filter(|m| m.progress.busy())
            .map(|m| m.progress.percent())
    }

    fn start_game(&mut self, ctx: &egui::Context) {
        // Before the Shaders card's gate: no prep starts while the old
        // cache is copied in.
        if self.still_moving(ctx)
            || self.update_holds_play(ctx)
            || self.import_holds_play(ctx)
            || self.test_holds_play(ctx)
            || self.prep_holds_play(ctx)
        {
            return;
        }
        self.launch_game(ctx);
    }

    /// While a move copies shaders: says so, and true.
    fn still_moving(&mut self, ctx: &egui::Context) -> bool {
        let Some(pct) = self.moving_percent() else {
            return false;
        };
        self.toast(
            ctx,
            Icon::Disk,
            WARN,
            format!("One moment: still copying your compiled shaders ({pct}%)"),
        );
        true
    }

    /// Hands the Discord choice to the status thread, which runs only while
    /// it is on (cheap: every frame). Nothing on the pages shows a running
    /// game's frame rate live, so it never runs for that.
    fn sync_presence(&self) {
        if let Some(p) = &self.presence {
            p.configure(self.settings.discord_status, &self.settings.discord_app_id, false);
        }
    }

    /// Starts the game, past the Shaders card's gate.
    fn launch_game(&mut self, ctx: &egui::Context) {
        self.launch_game_as(ctx, run::Mode::Normal);
    }

    /// [`Self::launch_game`] in `mode`: a normal start, or one with Quick
    /// Resume's offer on for this start only (the Glass hero's Resume).
    fn launch_game_as(&mut self, ctx: &egui::Context, mode: run::Mode) {
        if self.still_moving(ctx)
            || self.update_holds_play(ctx)
            || self.import_holds_play(ctx)
            || self.test_holds_play(ctx)
            || self.install_holds_play(ctx)
            || !self.ready()
            || self.game.phase().busy()
        {
            return;
        }
        // The last run did not close cleanly: Safe Mode or a normal start,
        // asked first (`askfirst`).
        let Some(refuse_safe) = self.safe_start_answer(ctx, mode) else {
            return;
        };
        // What F10 changed in a run not read back (a mod hunt's round, a
        // start without the launcher) is taken before anything here reads
        // or writes the rows, not written over at this start.
        crate::f10rows::take_changes(&mut self.settings, &self.paths);
        self.f10_seen.forget();
        // The PC test's run has "Where frame time goes" on, before its
        // switches are read.
        let test = if mode == run::Mode::Normal { self.test_before_launch() } else { None };
        // The screen fit kept in step with the console and resolution this
        // start runs with (Autopilot's or the player's changes since).
        let vram_mb = self.card.as_ref().map(|c| c.vram_mb);
        // The Series S guard acts by itself (a boot crash otherwise) and
        // says so: in the run's log, a toast and a line on the Play page.
        if let Some(note) = screen_files(&self.settings, &self.paths).follow(&mut self.settings, vram_mb) {
            self.game.push(format!("[launcher] {note}"));
            self.toast(ctx, Icon::Display, GOOD, note.clone());
            self.askfirst.guard = Some(note);
        }
        // Nothing is asked of the card while the game starts and runs.
        self.fsr_probe.stop();
        self.card_check.stop();
        // Read now, as larp.exe takes them at its start: what the F10 menu
        // changes during the run counts for the next one.
        let mut switches = runs::switches_at_start(&self.settings, &self.paths, |k| std::env::var(k).ok());
        // What of the multiplier asked for runs on this card, kept with the run.
        runs::with_fg_runs(&mut switches, self.card.as_ref().map(|c| c.vendor));
        self.run_switches = Some(switches);
        // The mods that load, for Autopilot for mods when the run ends.
        self.modwatch_at_start();
        self.trial_offer_over();
        // The graphics rows go into the F10 menu's file, where F10 changes
        // them during the run; as variables (fixed for the run) only where
        // the file could not be written.
        let mut settings = self.settings.clone();
        settings.safe_mode_refused = refuse_safe;
        let rows = crate::f10rows::write_at_start(&self.settings, &self.paths);
        match &rows {
            Ok(done) if done.holds => self.settings.f10_synced = crate::f10rows::synced_at_start(&self.settings),
            Ok(_) => {}
            Err(_) => settings.live_as_env = true,
        }
        // The settings this run starts with, kept aside: they become the
        // last good run's if it plays a few minutes without a crash. The PC
        // test's run starts with its own timing switch on, so it keeps none.
        self.save_now();
        let kept = if test.is_some() {
            crate::setbackup::forget_start(&self.paths.root)
        } else {
            crate::setbackup::keep_at_start(&self.paths.root)
        };
        if let Err(why) = kept {
            self.game.push(format!("[launcher] the settings this run starts with were not kept aside: {why}"));
        }
        run::start_as(
            Arc::clone(&self.game),
            self.paths.clone(),
            settings,
            mode,
            self.wake.clone(),
        );
        self.game.push(match rows {
            Ok(done) => format!("[launcher] {}", done.said),
            Err(why) => format!(
                "[launcher] graphics rows passed as variables for this start, so their F10 rows are fixed until the next one: {why}"
            ),
        });
        self.run_kind = RunKind::Normal;
        self.run_open = true;
        self.problems_at_launch(None);
        if let Some(test) = test {
            self.test_launched(test, self.run_switches.clone().unwrap_or_default());
            self.toast(ctx, Icon::Play, GOOD, "Starting the game for the PC test");
            return;
        }
        if mode == run::Mode::Resume {
            self.toast(ctx, Icon::Play, GOOD, "Starting the game: GG Extras offers your spot once you are in free roam");
            return;
        }
        self.toast(ctx, Icon::Play, GOOD, "Starting the game");
    }

    /// The Glass hero's Resume: the game started as Play starts it, with
    /// Quick Resume's offer on for this start only, so GG Extras asks once
    /// the player is in free roam whether to go back to the spot it kept
    /// (`run::Mode::Resume`). Like safe mode it does not wait on a shader
    /// prep; while the PC test waits to start the game it leaves it be.
    fn launch_resume(&mut self, ctx: &egui::Context) {
        if !self.can_start_now(ctx) {
            return;
        }
        if self.test_starting() {
            self.toast(ctx, Icon::Clock, ACCENT, "The PC test starts the game next: Resume once it is done");
            return;
        }
        self.launch_game_as(ctx, run::Mode::Resume);
    }

    /// Whether a start past Play's gate (safe mode, a round of the mod hunt)
    /// can go now; if not, says why.
    fn can_start_now(&mut self, ctx: &egui::Context) -> bool {
        !(self.still_moving(ctx)
            || self.update_holds_play(ctx)
            || self.import_holds_play(ctx)
            || self.test_holds_play(ctx)
            || self.prep_holds_start(ctx)
            || !self.ready()
            || self.game.phase().busy())
    }

    /// Starts the game in safe mode, for this one start (`run::Mode::Safe`):
    /// nothing of the settings changes, so the next Play is a normal one.
    fn launch_safe(&mut self, ctx: &egui::Context) {
        if !self.can_start_now(ctx) {
            return;
        }
        self.run_switches = None;
        run::start_as(
            Arc::clone(&self.game),
            self.paths.clone(),
            self.settings.clone(),
            run::Mode::Safe,
            self.wake.clone(),
        );
        self.run_kind = RunKind::Safe;
        self.run_open = true;
        self.problems_at_launch(Some("safe mode: every mod off, plain graphics"));
        self.go(Page::Play, ctx);
        self.toast(ctx, Icon::Play, GOOD, "Starting in safe mode: every mod off, plain graphics, this start only");
    }

    fn go(&mut self, page: Page, ctx: &egui::Context) {
        if self.page != page {
            let at = |p: Page| {
                if glass::on() {
                    // Glass's sidebar has its own order.
                    glass::shell::nav_layout().0.iter().position(|q| q.0 == p).unwrap_or(0) as f32
                } else {
                    PAGES.iter().position(|q| q.0 == p).unwrap_or(0) as f32
                }
            };
            self.page_travel = (at(page) - at(self.page)).signum();
            self.page = page;
            self.page_since = ctx.input(|i| i.time);
            self.confirm_clear = false;
            self.potato_confirm.cancel();
            self.hold_confirm.cancel();
            self.fix_asks.cancel();
            if page == Page::Mods {
                // Files put into mods\ by hand since are there at once.
                self.mods_scanned = false;
            }
            if page == Page::Runs {
                // A play.log put in place by hand (or another launcher's run).
                self.read_card_times();
            }
        }
    }

    /// Follows the game's start and end: the window steps aside while it
    /// runs and comes back when it ends, and the play time is kept.
    fn follow_phase(&mut self, ctx: &egui::Context) {
        let phase = self.game.phase();
        let was_running = matches!(self.last_phase, Phase::Running { .. });
        let running = matches!(phase, Phase::Running { .. });
        if running && !was_running {
            self.started_at = Some(std::time::Instant::now());
            if self.settings.minimize_while_playing {
                ctx.send_viewport_cmd(ViewportCommand::Minimized(true));
            }
        }
        if !phase.busy() {
            self.close_blocked = false;
        }
        // Safe mode and the mod hunt's rounds keep nothing of their run: the
        // window comes back, and their own end below says what happened.
        if was_running && !running && self.run_kind != RunKind::Normal {
            self.started_at = None;
            self.run_switches = None;
            self.modwatch_not_counted();
            ctx.send_viewport_cmd(ViewportCommand::Minimized(false));
            ctx.send_viewport_cmd(ViewportCommand::Focus);
            self.count_cache();
        } else if was_running && !running {
            let mut played = 0;
            let counted = self.started_at.is_some();
            if let Some(since) = self.started_at.take() {
                played = since.elapsed().as_secs();
                self.settings.play_seconds += played;
                self.settings.sessions += 1;
                self.settings.last_played = fmt::now();
                let end = self.settings.last_played;
                self.settings.tally.add(self.settings.sessions, end.saturating_sub(played), end, crate::played::utc_offset());
            }
            ctx.send_viewport_cmd(ViewportCommand::Minimized(false));
            ctx.send_viewport_cmd(ViewportCommand::Focus);
            // The run's frame times as larp last logged them (its average,
            // 99th percentile and 1% low), kept for the Play page, and kept
            // whole with the switches it started with for the Runs page.
            // The F10 menu may have changed what the next start takes: its
            // changes to the shared rows become the launcher's.
            self.f10_seen.forget();
            crate::f10rows::read_back_file(&mut self.settings, &self.paths);
            let figures = self.game.report();
            let switches = self.run_switches.take().unwrap_or_default();
            let autopilot_switches = switches.clone();
            if let Some(report) = figures {
                let run = runs::Run {
                    number: self.settings.sessions,
                    ended: fmt::now(),
                    seconds: played,
                    build: crate::BUILD_SHA.map(|b| crate::update::short(b).to_owned()),
                    report,
                    switches,
                };
                // What it teaches about the settings, against each run kept before it.
                crate::costs::learn(&mut self.settings.costs, &self.settings.runs, &run, run.ended);
                runs::keep(&mut self.settings.runs, run);
                self.compare_with = None;
            }
            let report = figures.map(|r| r.short());
            if let Some(text) = &report {
                self.settings.last_report = text.clone();
            }
            // A diagnostic run is one run: its timings are in play.log, and
            // the next start is a normal one again.
            let timed = std::mem::take(&mut self.settings.card_times);
            // The PC test's run: the switch goes back to what the player
            // had, and the report is put together.
            let test = self.test_game_ended(ctx, &phase, played);
            self.read_card_times();
            self.autopilot_after_run(ctx, &phase, played, figures.is_some(), &autopilot_switches);
            self.modwatch_after_run(&phase, counted, played);
            self.last_good_after_run(&phase, counted, played);
            self.hunt_offer_after(&phase);
            // A mod on trial that was on for a crash is turned off: that is
            // the answer to this crash, before any hunt.
            if self.trial_after_run(ctx, &phase, played) {
                self.hunt_offer_drop();
            }
            // What the player asked for on the game's own Mods page (F9), now
            // that the game has closed: after the trial read the run as it was.
            self.trial_queue();
            match &phase {
                Phase::Ended { code: Some(0), .. } if test => self.toast(
                    ctx,
                    Icon::Clock,
                    ACCENT,
                    "Game closed. Putting your PC test report together (Runs page).",
                ),
                Phase::Ended { code: Some(0), .. } if timed => self.toast(
                    ctx,
                    Icon::Check,
                    GOOD,
                    "Game closed. Where the frame time went is on the Runs page (timing turned off again).",
                ),
                Phase::Ended { code: Some(0), .. } => match report {
                    Some(text) => self.toast(ctx, Icon::Check, GOOD, format!("Game closed. {text}")),
                    None => self.toast(ctx, Icon::Check, GOOD, "Game closed. See you soon."),
                },
                Phase::Ended { zip, .. } => {
                    self.show_output = true;
                    let mut text = if zip.is_some() {
                        "The game ended with an error: logs zipped".to_owned()
                    } else {
                        "The game ended with an error".to_owned()
                    };
                    // Glass: the way back from a change that crashes it.
                    if glass::on() && crate::setbackup::last_good(&self.paths.root).is_some() {
                        text.push_str(". Settings backups, on Tools, can put back the settings of your last good run.");
                    }
                    self.toast(ctx, Icon::Warn, WARN, text);
                }
                _ => {}
            }
            self.count_cache();
        }
        if matches!(phase, Phase::Failed(_)) && !matches!(self.last_phase, Phase::Failed(_)) {
            self.toast(ctx, Icon::Cross, BAD, "The game could not start");
        }
        // A start's end, once, whether it ran or not (it may fail, or be
        // called off, before the game is up).
        if self.run_open && !phase.busy() {
            self.run_open = false;
            // Its problem entry, after Autopilot read it (above: a normal
            // run seen running; any other start's notice is an older run's).
            let read = self.run_kind == RunKind::Normal && matches!(self.last_phase, Phase::Running { .. });
            self.problems_after_start(&phase, self.run_kind == RunKind::Hunt, read);
            match self.run_kind {
                RunKind::Normal => {}
                RunKind::Safe => self.safe_run_ended(ctx, &phase),
                RunKind::Hunt => self.hunt_round_ended(ctx, &phase),
            }
        }
        // A start that ended before the game ran (Cancel, a failure), or a
        // game that ended before a frame saw it run.
        if matches!(self.last_phase, Phase::Preparing) && !phase.busy() {
            match &phase {
                Phase::Ended { .. } => {
                    self.test_game_ended(ctx, &phase, 0);
                }
                _ => self.test_start_ended(&phase),
            }
        }
        if running {
            // The play time on the status line.
            qol::play_clock(ctx);
        }
        self.last_phase = phase;
    }

    /// Safe mode's run is over: what it showed, and that the next Play is a
    /// normal one again (nothing changed: there is nothing to put back).
    fn safe_run_ended(&mut self, ctx: &egui::Context, phase: &Phase) {
        match phase {
            Phase::Ended { code: Some(0), .. } => {
                self.toast(ctx, Icon::Check, GOOD, "Safe mode ended. The next Play starts with your own mods and settings.");
            }
            Phase::Ended { .. } if self.game.stopped() => {
                self.toast(ctx, Icon::Check, GOOD, "Safe mode ended. The next Play starts with your own mods and settings.");
            }
            Phase::Ended { .. } => {
                self.show_output = true;
                self.toast(ctx, Icon::Warn, WARN, "The game ended with an error with every mod off: not a mod's doing");
            }
            // Called off, or did not start: said already.
            _ => {}
        }
    }

    fn follow_tool(&mut self, ctx: &egui::Context) {
        let busy = self.tool.is_busy();
        if self.tool_was_busy && !busy {
            let title = self.tool.title();
            if title == "Clear cache" {
                self.count_cache();
            }
            if title.starts_with("Get ") {
                self.refresh_ready(ctx.input(|i| i.time), true);
            }
            // A download into mods\ (Kerosene, from the Mods card or the
            // mod library) or a backup changes what is in the mods folders.
            if title.starts_with("Get ") || title == "Back up saves" {
                self.refresh_mods();
            }
            self.toast(ctx, Icon::Check, GOOD, format!("{title}: done"));
        }
        self.tool_was_busy = busy;
    }

    fn shortcuts(&mut self, ctx: &egui::Context) {
        // Escape is only looked at, not taken: an open list or card closes
        // on it too.
        if ctx.input(|i| i.key_pressed(Key::Escape)) {
            self.confirm_clear = false;
            self.potato_confirm.cancel();
            self.hold_confirm.cancel();
            self.fix_asks.cancel();
        }
        // While a box takes typing, keys are the box's: no page change and
        // no start with half a path typed.
        if ctx.text_edit_focused() {
            return;
        }
        let pressed =
            |ctx: &egui::Context, m: Modifiers, k: Key| ctx.input_mut(|i| i.consume_key(m, k));
        for (i, key) in [
            Key::Num1,
            Key::Num2,
            Key::Num3,
            Key::Num4,
            Key::Num5,
            Key::Num6,
            Key::Num7,
            Key::Num8,
        ]
        .into_iter()
        .enumerate()
        {
            if pressed(ctx, Modifiers::COMMAND, key) {
                self.go(key_order(glass::on())[i], ctx);
            }
        }
        if pressed(ctx, Modifiers::NONE, Key::F5) || pressed(ctx, Modifiers::COMMAND, Key::Enter) {
            self.start_game(ctx);
        }
    }

    /// The window's place and size into the settings, for the next start;
    /// false when it is not known.
    fn keep_window(&mut self) -> bool {
        let Some([x, y, w, h]) = self.window_now else {
            return false;
        };
        self.settings.window = format!("{x:.0},{y:.0},{w:.0},{h:.0}");
        true
    }

    /// The window's place and size this frame, kept for the next start.
    fn track_window(&mut self, ctx: &egui::Context) {
        let (minimized, maximized, outer, inner) = ctx.input(|i| {
            let v = i.viewport();
            (
                v.minimized.unwrap_or(false),
                v.maximized.unwrap_or(false),
                v.outer_rect,
                v.inner_rect,
            )
        });
        // A maximized window keeps the place it had before, so the next
        // start does not open a window the size of the screen.
        if minimized || maximized {
            return;
        }
        if let (Some(outer), Some(inner)) = (outer, inner) {
            let r = [outer.min.x, outer.min.y, inner.width(), inner.height()];
            self.window_now = Some(qol::screen_points(r, ctx.zoom_factor()));
        }
    }
}

impl eframe::App for App {
    /// Run before every `ui`, and alone while the window is minimized
    /// ([`hidden`]): the close guard, and the window's return when the game
    /// ends while it is down.
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        let busy = self.game.phase().busy();
        let was_running = matches!(self.last_phase, Phase::Running { .. });
        if hidden::logic(ctx, busy, was_running) {
            self.close_blocked = true;
        }
    }

    fn raw_input_hook(&mut self, ctx: &egui::Context, raw: &mut egui::RawInput) {
        self.pad_input(ctx, raw);
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        #[cfg(feature = "preview")]
        preview::frame(&ctx, _frame);
        // Motion: none with "Reduce motion"; no loops while the game starts
        // or runs.
        anim::configure(&ctx, self.settings.reduce_motion, loops_may_run(&self.game.phase()));
        if self.settings.look != self.look_shown {
            // A switch of look: at once, on the same page.
            self.look_shown = self.settings.look;
            glass::apply(&ctx, self.look_shown);
        }
        self.cjk.poll(&ctx);
        self.follow_phase(&ctx);
        self.poll_moving(&ctx);
        self.follow_tool(&ctx);
        self.poll_detect(&ctx);
        self.poll_saves(&ctx);
        self.poll_firstrun(&ctx);
        self.poll_modlib(&ctx);
        self.poll_trial(&ctx);
        self.poll_prep(&ctx);
        self.poll_test(&ctx);
        self.poll_updates(&ctx);
        self.poll_problems();
        self.poll_fsr_probe();
        // No tool starts while an update replaces the files it uses.
        self.tool.hold(self.updating());
        // A key being bound takes the frame's keys before any shortcut.
        self.controls_capture(&ctx);
        if self.page != Page::Controls || self.game.phase().busy() {
            self.controls.rest();
        }
        self.shortcuts(&ctx);
        self.pad_acts(&ctx);
        self.track_window(&ctx);
        self.qol_track(&ctx);
        self.sync_presence();
        // The run reads these two switches as they are now, so one flipped
        // while the game is being started is not undone by the settings
        // Play was pressed with.
        crate::phonemap::set_wanted(self.settings.phone_map);
        crate::quickresume::set_offered(self.settings.offer_resume);
        // The game writes to the launcher's pipes: closing the launcher under
        // it would end its output mid-run, so the window waits for the game.
        if ctx.input(|i| i.viewport().close_requested()) && self.game.phase().busy() {
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            ctx.send_viewport_cmd(ViewportCommand::Minimized(true));
            self.close_blocked = true;
        }
        // Files half swapped: the window waits the moment it takes.
        if ctx.input(|i| i.viewport().close_requested()) && self.update_holds_close() {
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
        }

        self.guide_install(&ctx);
        if self.look_shown == config::Look::Glass {
            self.glass_frame(ui);
        } else {
            egui::Panel::top("top_bar")
                .exact_size(TOP_BAR)
                .resizable(false)
                .frame(
                    egui::Frame::new()
                        .fill(BG)
                        .inner_margin(Margin::symmetric(24, 0)),
                )
                .show(ui, |ui| self.top_bar(ui));

            // Not on the Play page: its hero has Play, larger.
            if bar_shown(self.page) {
                egui::Panel::bottom("play_bar")
                    .exact_size(PLAY_BAR)
                    .resizable(false)
                    .frame(
                        egui::Frame::new()
                            .fill(PANEL)
                            .inner_margin(Margin::symmetric(24, 0)),
                    )
                    .show(ui, |ui| self.play_bar(ui));
            }

            egui::CentralPanel::default()
                .frame(egui::Frame::new().fill(BG).inner_margin(Margin::ZERO))
                .show(ui, |ui| {
                    // Under the welcome the page waits unseen (`holds_page`); a
                    // page picked from the tabs slides and fades in as one.
                    let held = self.welcome.holds_page();
                    let since = if held { f64::INFINITY } else { self.page_since };
                    anim::begin_page(ui.ctx(), since, self.page_travel);
                    if held {
                        ui.set_invisible();
                    }
                    let slide = anim::page_slide(ui.ctx());
                    ui.multiply_opacity(anim::page_fade(ui.ctx()));
                    egui::ScrollArea::vertical()
                        .id_salt(("page", self.page as u8))
                        .auto_shrink(false)
                        .show(ui, |ui| padnav::follows(ui, |ui| {
                            // One column, at most COLUMN wide, in the middle of a
                            // wide window.
                            let full = ui.available_width();
                            let width = (full - 2.0 * SIDE).clamp(320.0, COLUMN);
                            let side = ((full - width) / 2.0).max(0.0);
                            ui.add_space(34.0);
                            ui.horizontal_top(|ui| {
                                ui.spacing_mut().item_spacing.x = 0.0;
                                ui.add_space((side + slide).max(0.0));
                                ui.allocate_ui_with_layout(
                                    vec2(width, 0.0),
                                    egui::Layout::top_down(egui::Align::Min),
                                    |ui| {
                                        ui.set_width(width);
                                        ui.spacing_mut().item_spacing = vec2(8.0, 8.0);
                                        match self.page {
                                            Page::Play => self.play_page(ui),
                                            Page::Mods => self.mods_page(ui),
                                            Page::Runs => self.runs_page(ui),
                                            Page::Graphics => self.graphics_page(ui),
                                            Page::Controls => self.controls_page(ui),
                                            Page::Tools => self.tools_page(ui),
                                            Page::Language => self.language_page(ui),
                                            Page::About => self.about_page(ui),
                                        }
                                    },
                                );
                            });
                            ui.add_space(24.0);
                        }));
                });
        }
        self.trial_sheet(&ctx);
        self.modfile_frame(&ctx);
        self.welcome_frame(&ctx, self.look_shown == config::Look::Glass);
        // The "What's new" card waits for the welcome to end.
        if !self.welcome.covering()
            && let Some(act) = self.whatsnew_card(&ctx)
        {
            self.whatsnew_act(&ctx, act);
        }
        self.cmdpal_frame(&ctx);
        self.drop_frame(&ctx);
        self.close_frame(&ctx);
        self.undo_frame(&ctx);
        self.escape_frame(&ctx);
        self.paint_toasts(&ctx);
        self.save_if_changed(&ctx);
        if self.look_shown == config::Look::Glass {
            // The focus ring of a field being typed in, and Classic's
            // colours in what the pages painted, in Glass's palette.
            glass::widgets::text_focus(&ctx);
            glass::recolour::frame(&ctx);
        }
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        // A prep or a check going is ended with the launcher.
        self.prepcard.end();
        self.fsr_probe.stop();
        self.card_check.stop();
        // After an update the new launcher has started and has launcher.ini:
        // this one saved before starting it.
        if self.updates.handed_over() {
            return;
        }
        // The window's place, and a change typed a moment ago.
        self.qol_on_exit();
        self.keep_window();
        self.save_now();
    }
}

/// The heights of the bars at the top and the foot.
const TOP_BAR: f32 = 56.0;
const PLAY_BAR: f32 = 84.0;
/// The room the Safe mode button takes beside Play.
const SAFE_BUTTON_W: f32 = 132.0;
/// The widest the pages' column grows, and the least room beside it.
const COLUMN: f32 = 1060.0;
const SIDE: f32 = 32.0;

// ---------------------------------------------------------------- frame ---

impl App {
    /// The bar across the top: the name, the pages as words in capitals
    /// with an accent line under the one picked that slides to the next,
    /// and at the right the card and whether the settings are saved.
    fn top_bar(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        let bar = ui.max_rect();
        let full = bar.expand2(vec2(24.0, 0.0));
        let p = ui.painter().clone();
        let cy = bar.center().y;
        p.rect_filled(
            Rect::from_min_max(pos2(full.left(), full.bottom() - 1.0), full.right_bottom()),
            0.0,
            HAIRLINE,
        );

        // The mark: the icon itself (`crate::icon_art`), and the name. The
        // window's one entrance: the mark comes up as the window opens and
        // the name slides out from behind it.
        // Its clock counts frames' time, at most a 30th of a second each, so
        // a slow first frame (fonts loading) cannot skip it.
        // The welcome, when it plays, is the entrance: it draws the mark and
        // the name itself until they land here.
        let owned = self.welcome.owns_brand(anim::reduced(&ctx));
        let shown = if owned { 0.0 } else { 1.0 };
        let age = if anim::reduced(&ctx) || self.welcome.played() {
            9.0
        } else {
            let dt = ctx.input(|i| i.unstable_dt).min(1.0 / 30.0);
            ctx.data_mut(|d| {
                let age = d.get_temp_mut_or_insert_with(Id::unique("brand-age"), || 0.0f32);
                if *age < 1.0 {
                    *age += dt;
                }
                *age
            })
        };
        if age < 1.0 {
            ctx.request_repaint();
        }
        let pop = motion::overshoot(motion::progress(age, 0.5));
        let mark = Rect::from_center_size(pos2(bar.left() + 14.0, cy), vec2(30.0, 30.0));
        self.welcome.slot = Some(mark);
        // Drawn as shapes (`markpaint`): sharp at any display scale.
        markpaint::paint(
            &p,
            theme::scaled(mark, 0.6 + 0.4 * pop),
            &markpaint::Parts::WHOLE,
            motion::progress(age, 0.25) * shown,
        );
        let out = motion::ease_out(motion::progress(age - 0.3, 0.55));
        let name = p.with_clip_rect(Rect::from_min_max(
            pos2(mark.right() + 2.0, full.top()),
            pos2(full.right(), full.bottom()),
        ));
        let slide = -18.0 * (1.0 - out);
        // ViceLarp: "Vice" in the text's colour, "Larp" in the logo's pink.
        let word = widgets::paint_caps(
            &name,
            pos2(mark.right() + 9.0 + slide, cy),
            Align2::LEFT_CENTER,
            "Vice",
            15.0,
            TEXT.gamma_multiply(out * shown),
        );
        let v2 = widgets::paint_caps(
            &name,
            pos2(word.right() + 1.0, cy),
            Align2::LEFT_CENTER,
            "Larp",
            15.0,
            LOGO_PINK.gamma_multiply(out * shown),
        );
        ui.interact(word.union(v2), Id::unique("wordmark"), Sense::hover())
            .on_hover_text(match self.welcome.summary() {
                Some(lines) => format!("ViceLarp, launcher {}\n\n{lines}", crate::VERSION),
                None => format!("ViceLarp, launcher {}", crate::VERSION),
            });

        // The pages, laid out first so the indicator can slide under them.
        let pad = 14.0;
        let mut x = v2.right() + 30.0;
        let mut tabs = Vec::with_capacity(PAGES.len());
        for (_, _, name, _) in PAGES {
            let w = p
                .layout_job(widgets::caps_job(name, display_strong(12.0), TEXT))
                .size()
                .x
                + pad * 2.0;
            tabs.push(Rect::from_min_max(
                pos2(x, full.top()),
                pos2(x + w, full.bottom()),
            ));
            x += w;
        }
        let tabs_end = x;
        let picked = PAGES.iter().position(|p| p.0 == self.page).unwrap_or(0);
        let (l, r) = widgets::span(
            &ctx,
            Id::unique("nav"),
            tabs[picked].left() + pad,
            tabs[picked].right() - pad,
        );
        p.rect_filled(
            Rect::from_min_max(pos2(l, full.bottom() - 2.0), pos2(r, full.bottom())),
            0.0,
            ACCENT,
        );
        let mut go = None;
        let dots = self.tab_dots();
        for (i, ((page, _, name, keys), rect)) in PAGES.iter().zip(&tabs).enumerate() {
            let response = ui
                .interact(*rect, Id::unique(("nav", i)), Sense::click())
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .on_hover_text(*keys);
            let selected = i == picked;
            let hover = anim::toward(
                &ctx,
                response.id.with("hover"),
                response.hovered() && !selected,
                motion::FAST,
            );
            let colour = if selected {
                TEXT
            } else {
                lerp_colour(WEAK, TEXT, hover)
            };
            widgets::paint_caps(&p, rect.center(), Align2::CENTER_CENTER, name, 12.0, colour);
            // Something there wants a look (`tabdots`).
            tabdots::paint(&p, &ctx, response.id, pos2(rect.right() - pad + 5.0, cy - 6.0), dots.of(*page));
            if hover > 0.0 {
                // A hairline wiping out from the middle under the pointer.
                let half = (rect.width() / 2.0 - pad) * hover;
                p.rect_filled(
                    Rect::from_min_max(
                        pos2(rect.center().x - half, full.bottom() - 1.0),
                        pos2(rect.center().x + half, full.bottom()),
                    ),
                    0.0,
                    EDGE_HI,
                );
            }
            widgets::focus_ring(ui, &response, rect.shrink2(vec2(4.0, 12.0)), 2.0);
            if response.clicked() {
                go = Some(*page);
            }
            // Arrow keys move along the pages while one has the focus.
            if response.has_focus() {
                let step = ui.input(|i| {
                    i.key_pressed(Key::ArrowRight) as i32 - i.key_pressed(Key::ArrowLeft) as i32
                });
                if step != 0 {
                    let next = (i as i32 + step).rem_euclid(PAGES.len() as i32) as usize;
                    go = Some(PAGES[next].0);
                    ui.memory_mut(|m| m.request_focus(Id::unique(("nav", next))));
                }
            }
        }
        if let Some(page) = go {
            self.go(page, &ctx);
        }

        // At the right: whether the settings are saved, and the card.
        let fresh = {
            let age = (anim::now(&ctx) - self.saved_at) as f32;
            let t = 1.0 - motion::progress(age, anim::secs(&ctx, 1.6));
            if t > 0.0 {
                ctx.request_repaint();
            }
            t
        };
        let (word, lamp_colour) = if self.save_error.is_some() {
            ("Not saved", BAD)
        } else {
            ("Saved", lerp_colour(FAINT, GOOD, fresh))
        };
        let saved = widgets::paint_caps(
            &p,
            pos2(bar.right(), cy),
            Align2::RIGHT_CENTER,
            word,
            10.5,
            lerp_colour(WEAK, TEXT, fresh),
        );
        widgets::lamp(&p, pos2(saved.left() - 9.0, cy), lamp_colour);
        let saved = saved.expand2(vec2(14.0, 6.0));
        ui.interact(saved, Id::unique("saved"), Sense::hover())
            .on_hover_text(match &self.save_error {
                Some(e) => e.clone(),
                None => "Changes are written to launcher.ini as you make them".into(),
            });
        if let Some(card) = &self.card {
            let mut words = vec![short_card(&card.name)];
            words.push(format!("{} GB", (card.vram_mb + 512) / 1024));
            if let Some(hz) = self.refresh_hz {
                words.push(format!("{hz} Hz"));
            }
            let text = words.join("  ·  ");
            let job = widgets::caps_job(&text, display_strong(10.5), WEAK);
            let w = p.layout_job(job).size().x;
            let right = saved.left() - 18.0;
            if right - w > tabs_end + 24.0 {
                let at = widgets::paint_caps(
                    &p,
                    pos2(right, cy),
                    Align2::RIGHT_CENTER,
                    &text,
                    10.5,
                    WEAK,
                );
                ui.interact(at, Id::unique("card"), Sense::hover())
                    .on_hover_text(card.summary());
            }
        }
    }

    /// What the bar at the foot says and offers, for either look: the
    /// lamp's colour, the state and status, the Play button's state, the
    /// line under them, and whether Safe mode is offered beside Play.
    fn bar_state(&mut self, ctx: &egui::Context, phase: &Phase) -> Bar {
        let (lamp_colour, state, status) = match status_line(phase) {
            // Idle: whether there is a game to start is the state.
            (_, "Idle", _) if self.ready() => match self.card_cannot() {
                Some(c) => (WARN, c.title(), String::new()),
                None => (GOOD, "Ready", String::new()),
            },
            (_, "Idle", _) => (WARN, "Not ready", String::new()),
            // Safe mode and the mod hunt say so while their start runs.
            (colour, _, status) if phase.busy() && self.run_kind == RunKind::Safe => (colour, "Safe mode", status),
            (colour, _, status) if phase.busy() && self.run_kind == RunKind::Hunt => (colour, "Mod hunt", status),
            (colour, _, status) if phase.busy() && self.game.recovering() => (colour, "Safe mode", status),
            other => other,
        };
        let launch = match &phase {
            Phase::Running { .. } => Launch::Running,
            Phase::Preparing => Launch::Launching,
            Phase::Ended { .. } if self.ready() => Launch::Stopped,
            _ if self.ready() => Launch::Ready,
            _ => Launch::NotReady,
        };
        if matches!(phase, Phase::Running { .. }) {
            // The play time on the status line.
            qol::play_clock(ctx);
        }
        let hunt_words = self
            .hunt_round_words()
            .filter(|_| phase.busy() && self.run_kind == RunKind::Hunt);
        let test_hint = self.test_hint(phase);
        let away = self.away_line();
        let waits = self.wait_words().map(|(what, then)| format!("{what}. {then}"));
        let pace = self.pace_words();
        let detail = match &phase {
            _ if self.close_blocked && phase.busy() => {
                "The launcher stays open while the game runs: stop the game, or close it in game, first.".into()
            }
            _ if phase.busy() && self.run_kind == RunKind::Safe => {
                "This start only: every mod off, plain graphics, 60 fps cap. Nothing is saved.".into()
            }
            _ if hunt_words.is_some() => hunt_words.unwrap_or_default(),
            _ if phase.busy() && self.game.recovering() => {
                "The last run crashed at its start, so this one has no mods and no frame generation, whatever F10 and the Graphics page say. The next Play is a normal one.".into()
            }
            Phase::Running { .. } if test_hint.is_some() => test_hint.unwrap_or_default(),
            Phase::Ended { zip: Some(zip), .. } => format!("Logs zipped: {}", zip.display()),
            Phase::Failed(e) => e.clone(),
            Phase::Ended { .. } if self.run_kind == RunKind::Safe => {
                "That was safe mode: the next Play is a normal one, with your mods and settings.".into()
            }
            _ if !self.game_ok() => "Pick the game folder on the Play page.".into(),
            _ if !self.files_seen().1 => "bin\\larp.exe is missing next to ViceLarp.exe.".into(),
            _ if waits.is_some() => waits.unwrap_or_default(),
            _ if away.is_some() => away.unwrap_or_default(),
            _ => format!(
                "{}  ·  {}  ·  {}",
                short_console(&self.settings.console),
                short_controls(&self.settings.controls),
                pace
            ),
        };

        // Safe mode, beside Play: secondary, and only while a start is
        // possible (the Play page's hero has its own).
        let safe_button = matches!(launch, Launch::Ready | Launch::Stopped);
        Bar { lamp_colour, state, status, launch, detail, safe_button }
    }

    /// The bar at the foot: a lamp and what the game is doing, what the
    /// next start will be, and the Play button through its states.
    fn play_bar(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        let phase = self.game.phase();
        let bar = ui.max_rect();
        let full = bar.expand2(vec2(24.0, 0.0));
        let p = ui.painter().clone();
        p.rect_filled(
            Rect::from_min_size(full.left_top(), vec2(full.width(), 1.0)),
            0.0,
            HAIRLINE,
        );
        if matches!(phase, Phase::Preparing) {
            // A light running along the top edge while the game starts.
            if let Some(phase) = anim::ambient_phase(&ctx, 1.6) {
                let w = full.width() * 0.22;
                let x = full.left() - w + phase * (full.width() + w);
                let run = Rect::from_min_size(pos2(x, full.top()), vec2(w, 2.0)).intersect(full);
                if run.width() > 0.0 {
                    ramp(&p, run, Color32::TRANSPARENT, ACCENT);
                }
            }
        }

        let Bar { lamp_colour, state, status, launch, detail, safe_button } = self.bar_state(&ctx, &phase);
        let mut start_safe = false;
        ui.horizontal_centered(|ui| {
            // Clear of the play button; a long reason (a path) is cut to one
            // line here and shown whole on hover.
            let beside = if safe_button { SAFE_BUTTON_W } else { 0.0 };
            let text_w = (ui.available_width() - 208.0 - 40.0 - beside).max(160.0);
            ui.allocate_ui_with_layout(
                vec2(text_w, 42.0),
                egui::Layout::top_down(egui::Align::Min),
                |ui| {
                    ui.set_min_size(vec2(text_w, 42.0));
                    ui.spacing_mut().item_spacing.y = 4.0;
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 10.0;
                        let (r, _) = ui.allocate_exact_size(vec2(8.0, 16.0), Sense::hover());
                        // The lamp blinks while the game starts, and holds while
                        // it runs.
                        let blink = match &phase {
                            Phase::Preparing => anim::ambient_phase(&ctx, 0.9)
                                .map_or(1.0, |t| 0.35 + 0.65 * (1.0 - (2.0 * t - 1.0).abs())),
                            _ => 1.0,
                        };
                        widgets::lamp(&p, r.center(), lamp_colour.gamma_multiply(blink));
                        // A change of state is told once: the lamp sends a
                        // ring out and the new words come up.
                        let since = anim::shown_since(&ctx, Id::unique(("play-state", state)));
                        let age = (anim::now(&ctx) - since) as f32;
                        let ring = motion::progress(age, anim::secs(&ctx, 0.6));
                        if ring < 1.0 {
                            ctx.request_repaint();
                            let half = 4.0 + 9.0 * motion::ease_out(ring);
                            p.rect_stroke(
                                Rect::from_center_size(r.center(), vec2(half, half) * 2.0),
                                2.0,
                                Stroke::new(1.0, lamp_colour.gamma_multiply(0.8 * (1.0 - ring))),
                                StrokeKind::Outside,
                            );
                        }
                        let words = motion::ease_out(motion::progress(age, anim::secs(&ctx, motion::MOVE)));
                        ui.scope(|ui| {
                            ui.multiply_opacity(words);
                            ui.spacing_mut().item_spacing.x = 10.0;
                            ui.label(widgets::caps_job(
                                state,
                                display_strong(11.0),
                                lerp_colour(SOFT, lamp_colour, 0.6),
                            ));
                            if !status.is_empty() {
                                ui.label(egui::RichText::new(status).font(semibold(14.0)).color(TEXT));
                            }
                        });
                    });
                    ui.horizontal(|ui| {
                        ui.add_space(18.0);
                        ui.add(
                            egui::Label::new(
                                egui::RichText::new(detail).font(regular(12.5)).color(WEAK),
                            )
                            .truncate(),
                        );
                    });
                },
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let clicked = match launch {
                    Launch::Running => {
                        let secs = match &phase {
                            Phase::Running { since, .. } => since.elapsed().as_secs(),
                            _ => 0,
                        };
                        widgets::running_button(ui, secs).clicked()
                    }
                    Launch::Launching => {
                        widgets::play_button(ui, &self.grads, PlayState::Starting, true);
                        // A start that hangs (a save backup on a slow disk,
                        // the card asked) can be called off.
                        ui.add_space(4.0);
                        if widgets::button(ui, None, "Cancel", false, true)
                            .on_hover_text("Stop starting the game")
                            .clicked()
                        {
                            self.game.stop();
                        }
                        false
                    }
                    Launch::Stopped => widgets::launch_button(ui, Launch::Stopped).clicked(),
                    Launch::Ready => {
                        widgets::play_button(ui, &self.grads, PlayState::Ready, true).clicked()
                    }
                    Launch::NotReady => {
                        widgets::play_button(ui, &self.grads, PlayState::NotReady, true);
                        false
                    }
                };
                if clicked {
                    if launch == Launch::Running {
                        self.game.stop();
                    } else {
                        self.start_game(&ctx);
                    }
                }
                if safe_button {
                    ui.add_space(4.0);
                    start_safe = widgets::button(ui, Some(Icon::Shield), "Safe mode", false, true)
                        .on_hover_text(
                            "Start once with every mod off and plain graphics (no frame generation, no upscaler, 60 fps, no HDR). Nothing is saved: the next Play is a normal one.",
                        )
                        .clicked();
                }
                if let Phase::Ended { zip: Some(zip), .. } = &phase {
                    ui.add_space(4.0);
                    if widgets::button(ui, Some(Icon::Folder), "Open logs", false, true).clicked() {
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

#[cfg(windows)]
fn elevated(program: &str, params: &str, dir: &std::path::Path) -> String {
    match run::elevated(program, params, dir) {
        Ok(0) => "Done.".into(),
        Ok(code) => format!("Ended with code {code}."),
        Err(e) => e,
    }
}

#[cfg(not(windows))]
fn elevated(_program: &str, _params: &str, _dir: &std::path::Path) -> String {
    "Runs as Administrator on Windows only.".into()
}

#[cfg(windows)]
fn pick_folder() -> Option<std::path::PathBuf> {
    rfd::FileDialog::new()
        .set_title("Pick the game folder (game_scarlett_master.exe)")
        .pick_folder()
}

#[cfg(not(windows))]
fn pick_folder() -> Option<std::path::PathBuf> {
    None
}

/// The title bar in the launcher's colours: dark, with the page's colour on
/// Windows 11 (Windows 10 takes the dark mode only).
#[cfg(windows)]
mod title_bar {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use windows::Win32::Foundation::{COLORREF, HWND};
    use windows::Win32::Graphics::Dwm::{
        DWMWA_BORDER_COLOR, DWMWA_CAPTION_COLOR, DWMWA_TEXT_COLOR, DWMWA_USE_IMMERSIVE_DARK_MODE,
        DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND, DwmSetWindowAttribute,
    };

    fn rgb(c: eframe::egui::Color32) -> COLORREF {
        COLORREF(u32::from(c.r()) | (u32::from(c.g()) << 8) | (u32::from(c.b()) << 16))
    }

    pub fn dark(cc: &eframe::CreationContext<'_>) {
        let Ok(handle) = cc.window_handle() else {
            return;
        };
        let RawWindowHandle::Win32(h) = handle.as_raw() else {
            return;
        };
        let hwnd = HWND(h.hwnd.get() as *mut core::ffi::c_void);
        let set = |attr: windows::Win32::Graphics::Dwm::DWMWINDOWATTRIBUTE, value: u32| {
            // SAFETY: `hwnd` is the live window eframe made; the value is a
            // 4-byte attribute DWM reads and does not keep.
            unsafe {
                let _ = DwmSetWindowAttribute(
                    hwnd,
                    attr,
                    std::ptr::from_ref(&value).cast(),
                    std::mem::size_of::<u32>() as u32,
                );
            }
        };
        set(DWMWA_USE_IMMERSIVE_DARK_MODE, 1);
        set(DWMWA_CAPTION_COLOR, rgb(super::BG).0);
        set(DWMWA_BORDER_COLOR, rgb(super::EDGE).0);
        set(DWMWA_TEXT_COLOR, rgb(super::TEXT).0);
        set(DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND.0 as u32);
    }
}

// --------------------------------------------------------------- pieces ---

/// The card's name without its maker's: "Radeon RX 9070 XT".
fn short_card(name: &str) -> String {
    short(&name.replace("AMD ", "").replace("NVIDIA ", ""), 24)
}

fn short(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_owned();
    }
    let mut s: String = text.chars().take(max - 1).collect();
    s.push('…');
    s
}

fn short_console(console: &str) -> &'static str {
    match console {
        "series-x" => "Series X",
        "series-s" => "Series S",
        _ => "Console by card",
    }
}

fn short_controls(controls: &str) -> &'static str {
    match controls {
        "kbm" => "Keyboard + mouse",
        "xbox" => "Xbox controller",
        "playstation" => "PlayStation controller",
        _ => "Controls from F10",
    }
}

fn frame_rate_words(rate: &str) -> String {
    match rate {
        "" => "frame rate from F10".into(),
        "uncap" => "uncapped".into(),
        r => format!("{r} fps cap"),
    }
}

/// The lamp's colour, the state in a word, and the line beside it.
fn status_line(phase: &Phase) -> (Color32, &'static str, String) {
    match phase {
        Phase::Idle => (WEAK, "Idle", "Ready".into()),
        Phase::Preparing => (WARN, "Starting", "Starting the game...".into()),
        Phase::Running { pid, since } => {
            let s = since.elapsed().as_secs();
            (
                GOOD,
                "Playing",
                format!(
                    "{}:{:02}:{:02}  ·  pid {pid}",
                    s / 3600,
                    (s / 60) % 60,
                    s % 60
                ),
            )
        }
        Phase::Ended {
            code: Some(0),
            after,
            ..
        } => (
            WEAK,
            "Closed",
            format!("Game closed after {}", fmt::play_time(after.as_secs())),
        ),
        Phase::Ended { code, .. } => (
            BAD,
            "Error",
            format!(
                "The game ended with an error ({})",
                code.map_or("no code".into(), |c| format!("code {c}"))
            ),
        ),
        Phase::Failed(_) => (BAD, "Failed", "Could not start".into()),
    }
}

/// The logo (`crate::icon_art`) as a texture, drawn once and kept, sharp
/// up to 64 points across at twice the pixels.
pub fn logo(ctx: &egui::Context) -> egui::TextureHandle {
    let id = Id::unique("vicelarp-logo");
    if let Some(t) = ctx.data(|d| d.get_temp::<egui::TextureHandle>(id)) {
        return t;
    }
    const N: usize = 128;
    let image = egui::ColorImage::from_rgba_unmultiplied([N, N], &crate::icon_art::draw(N as u32));
    let t = ctx.load_texture("vicelarp-logo", image, egui::TextureOptions::LINEAR);
    ctx.data_mut(|d| d.insert_temp(id, t.clone()));
    t
}

/// The window's icon: ViceLarp's logo, 64 x 64.
pub fn icon() -> egui::IconData {
    // The exe's own icon is the same drawing (`crate::icon_art`, build.rs).
    const N: u32 = 64;
    egui::IconData {
        rgba: crate::icon_art::draw(N),
        width: N,
        height: N,
    }
}

/// What the preview build can be asked for, for screenshots and checks:
/// `LARPCITY_PREVIEW_PHASE` (preparing, running, ended, failed) shows the
/// game in that state, and `LARPCITY_PREVIEW_FRAMES` prints a line for
/// every frame drawn, to count them and see what each one cost. `LARPCITY_PREVIEW_PAGE` opens a page
/// (mods, runs, graphics, controls, tools, about), and
/// `LARPCITY_PREVIEW_MODLIB` is a mod library cache to show in place of
/// `modlib.tsv` (the preview never asks GitHub), and
/// `LARPCITY_PREVIEW_MODTRIAL` a mod from it in one of its install states
/// (`ui/modtrial.rs`). `LARPCITY_PREVIEW_SAFE`
/// shows a safe-mode start (`safe`), and `LARPCITY_PREVIEW_HUNT` the mod
/// hunt in one of its states (`hunt::preview`).
#[cfg(feature = "preview")]
mod preview {
    use std::sync::OnceLock;
    use std::time::{Duration, Instant};

    use crate::run::Phase;

    /// One line a frame: its time, and the CPU the frame before took
    /// (building the page and turning it into triangles), in milliseconds.
    pub fn frame(ctx: &eframe::egui::Context, frame: &eframe::Frame) {
        static ON: OnceLock<bool> = OnceLock::new();
        if *ON.get_or_init(|| std::env::var_os("LARPCITY_PREVIEW_FRAMES").is_some()) {
            let cpu = frame.info().cpu_usage.unwrap_or(0.0) * 1000.0;
            eprintln!("frame {:.3} cpu {cpu:.2}", ctx.input(|i| i.time));
        }
    }

    pub fn phase() -> Option<Phase> {
        Some(
            match std::env::var("LARPCITY_PREVIEW_PHASE").ok()?.as_str() {
                "preparing" => Phase::Preparing,
                "running" => Phase::Running {
                    pid: 4242,
                    since: Instant::now()
                        .checked_sub(Duration::from_secs(1517))
                        .unwrap_or_else(Instant::now),
                },
                "ended" => Phase::Ended {
                    code: Some(0),
                    zip: None,
                    after: Duration::from_secs(3720),
                },
                "failed" => Phase::Failed("larp.exe could not be started (preview)".into()),
                _ => return None,
            },
        )
    }

    /// `LARPCITY_PREVIEW_SAFE`: a safe-mode start, `running`, `ended` (a
    /// clean end) or `error`.
    pub fn safe() -> Option<Phase> {
        Some(match std::env::var("LARPCITY_PREVIEW_SAFE").ok()?.as_str() {
            "running" => Phase::Running {
                pid: 4242,
                since: Instant::now()
                    .checked_sub(Duration::from_secs(95))
                    .unwrap_or_else(Instant::now),
            },
            "ended" => Phase::Ended {
                code: Some(0),
                zip: None,
                after: Duration::from_secs(600),
            },
            "error" => Phase::Ended {
                code: Some(-1_073_741_819),
                zip: None,
                after: Duration::from_secs(41),
            },
            _ => return None,
        })
    }
}

/// The files the screen fit reads beside the launcher's settings
/// (`crate::fitscreen`): the F10 menu's settings file and the menu's own
/// file beside it, and whether a variable of the player's fixes the output.
struct ScreenFiles {
    f10: Option<String>,
    menu: Option<String>,
    fixed: bool,
    /// The player's own variables (the frame-rate cap's fill reads them).
    vars: Vec<(String, String)>,
}

fn screen_files(settings: &Settings, paths: &Paths) -> ScreenFiles {
    let f10_path = crate::f10rows::file(settings, paths);
    let read = |p: Option<std::path::PathBuf>| p.and_then(|p| std::fs::read(p).ok()).map(|b| crate::runs::decode_text(&b));
    let extra = config::extra_vars(&settings.extra_env);
    ScreenFiles {
        f10: read(f10_path.clone()),
        menu: read(f10_path.map(|p| p.with_file_name(larp_core::menufile::NAME))),
        // Windows reads variable names in any case, as the launcher passes
        // the player's lines.
        fixed: crate::fitscreen::fixed_by(|v| std::env::var_os(v).is_some() || extra.iter().any(|(k, _)| k.eq_ignore_ascii_case(v))),
        vars: extra,
    }
}

impl ScreenFiles {
    fn around(&self, vram_mb: Option<u64>) -> crate::fitscreen::Around<'_> {
        crate::fitscreen::Around {
            f10: self.f10.as_deref(),
            menu: self.menu.as_deref(),
            vram_mb: vram_mb.filter(|&mb| mb > 0),
            fixed: self.fixed,
        }
    }

    fn fit(&self, s: &mut Settings, display: Option<(u32, u32)>, vram_mb: Option<u64>) -> Option<crate::fitscreen::Fitted> {
        crate::fitscreen::fit(s, display, self.around(vram_mb))
    }

    /// The next start runs as Series X (its own output is 4K).
    fn series_x(&self, s: &Settings, vram_mb: Option<u64>) -> bool {
        crate::fitscreen::series_x(s, self.around(vram_mb))
    }

    fn follow(&self, s: &mut Settings, vram_mb: Option<u64>) -> Option<String> {
        crate::fitscreen::follow(s, self.around(vram_mb))
    }

    /// A frame-rate cap nobody chose filled from the screen's rate
    /// (`perfprofile::fill_unset_cap`).
    fn cap(&self, s: &mut Settings, hz: Option<u32>, vram_mb: Option<u64>) -> Option<String> {
        crate::perfprofile::fill_unset_cap(s, self.f10.as_deref(), &self.vars, hz, vram_mb)
    }
}
