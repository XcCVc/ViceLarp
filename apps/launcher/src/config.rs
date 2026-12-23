//! The launcher's settings: what it keeps in `launcher.ini` beside itself,
//! and the `larp.exe` command line and environment they make.
//!
//! Every graphics and controls choice has a "game decides" value that sets
//! no variable, so what the F10 menu keeps in `settings.ini` stays in force:
//! a `LARP_*` variable wins over it at every start.

use std::ffi::OsString;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

/// The title's executable in the game folder.
pub const GAME_EXE: &str = "game_scarlett_master.exe";

/// A choice: the value kept in `launcher.ini` (and given to the variable),
/// and the words shown. The empty value is "the game decides".
pub type Choice = (&'static str, &'static str);

pub const CONSOLES: &[Choice] = &[
    ("", "Auto (by your card's memory)"),
    ("series-x", "Series X (16 GB+ cards)"),
    ("series-s", "Series S (8-12 GB cards)"),
];

pub const CONTROLS: &[Choice] = &[
    ("", "F10 menu decides"),
    ("kbm", "Keyboard + mouse"),
    ("xbox", "Controller (Xbox buttons)"),
    ("playstation", "Controller (PlayStation buttons)"),
];

pub const DISPLAY_MODES: &[Choice] = &[
    ("borderless", "Borderless fullscreen"),
    ("windowed", "Windowed"),
];

pub const RESOLUTIONS: &[Choice] = &[
    ("", "Game default"),
    ("3840x2160", "3840 x 2160 (4K)"),
    ("2560x1440", "2560 x 1440"),
    ("1920x1080", "1920 x 1080"),
    ("1664x936", "1664 x 936"),
    ("1280x720", "1280 x 720"),
    ("3440x1440", "3440 x 1440 (ultrawide)"),
    ("3840x1200", "3840 x 1200 (super ultrawide)"),
    ("5120x1440", "5120 x 1440 (super ultrawide)"),
];

/// Caps for frame generation at 2x on a 144 or 165 Hz display (70 x 2 =
/// 140, 80 x 2 = 160: `perfprofile::frame_gen_cap`); What to try next's
/// ladder (`advice::higher_cap`) steps over them, as before they were
/// offered.
pub const FRAME_GEN_CAPS: [&str; 2] = ["70", "80"];

pub const FRAME_RATES: &[Choice] = &[
    ("", "F10 menu decides"),
    ("30", "30 fps"),
    ("40", "40 fps"),
    ("60", "60 fps"),
    ("70", "70 fps"),
    ("80", "80 fps"),
    ("90", "90 fps"),
    ("120", "120 fps"),
    ("144", "144 fps"),
    ("165", "165 fps"),
    ("240", "240 fps"),
    ("uncap", "Uncapped"),
];

pub const UPSCALERS: &[Choice] = &[
    ("", "F10 menu decides"),
    ("fsr", "AMD FSR"),
    ("dlss", "NVIDIA DLSS"),
    ("dittosr", "DittoSR"),
    ("off", "Off (the game's own)"),
];

pub const UPSCALER_SCALES: &[Choice] = &[
    ("", "F10 menu decides"),
    ("native", "Native (AA only)"),
    ("ultra quality", "Ultra quality"),
    ("quality", "Quality"),
    ("balanced", "Balanced"),
    ("performance", "Performance"),
    ("ultra performance", "Ultra performance"),
];

pub const FRAME_GENERATIONS: &[Choice] = &[
    ("", "F10 menu decides"),
    ("off", "Off"),
    ("2x", "2x"),
    ("3x", "3x"),
    ("4x", "4x"),
    ("5x", "5x"),
    ("6x", "6x"),
];

pub const FRAME_GENERATORS: &[Choice] = &[
    ("", "Automatic"),
    ("fsr", "AMD FSR"),
    ("dlss", "NVIDIA DLSS"),
    ("mvfg", "MVFG"),
    ("ditto", "DittoSR"),
];

/// The FSR upscaler's version (`LARP_FSR_VERSION`). `default` is the
/// runtime's own pick, its newest, and goes over a 3.1 kept in F10;
/// both words are read the same way by every larp.exe that has the switch.
pub const FSR_VERSIONS: &[Choice] = &[
    ("", "F10 menu decides"),
    ("default", "Newest"),
    ("3.1", "FSR 3.1"),
];

/// FSR frame generation's version (`LARP_FSR_FG_VERSION`), as above.
pub const FSR_FG_VERSIONS: &[Choice] = &[
    ("", "F10 menu decides"),
    ("default", "Newest"),
    ("3.1", "FSR 3.1"),
];

/// AMD's frame generation swap chain (`LARP_FSR_FG_PROXY`) and frame
/// generation on a compute queue of its own (`LARP_FG_ASYNC`): F10's
/// choice (off unless turned on there), or on or off from here.
pub const FSR_SWITCHES: &[Choice] = &[("", "F10 menu decides"), ("1", "On"), ("0", "Off")];

pub const COMPILE_THREADS: &[Choice] = &[
    ("", "Automatic"),
    ("low", "Low"),
    ("medium", "Medium"),
    ("high", "High"),
    ("max", "Max"),
];

pub const LANGUAGES: &[Choice] = &[
    ("", "System language"),
    ("en", "English"),
    ("de", "Deutsch"),
    ("fr", "Français"),
    ("es", "Español"),
    ("it", "Italiano"),
    ("pl", "Polski"),
    ("pt-BR", "Português (Brasil)"),
    ("ru", "Русский"),
    ("tr", "Türkçe"),
    ("zh-CN", "简体中文"),
    ("zh-TW", "繁體中文"),
    // In Latin letters: the window's text is not joined right to left (the
    // Language page draws the Arabic name itself).
    ("ar", "Arabic"),
];

/// The words for `value` among `choices` (the value itself when unknown).
pub fn label(choices: &[(&str, &str)], value: &str) -> String {
    choices
        .iter()
        .find(|c| c.0 == value)
        .map_or_else(|| value.to_owned(), |c| c.1.to_owned())
}

/// What the launcher keeps between starts.
#[derive(Debug, Clone, PartialEq)]
pub struct Settings {
    pub game_dir: String,
    pub console: String,
    pub controls: String,
    pub display_mode: String,
    pub resolution: String,
    pub frame_rate: String,
    pub upscaler: String,
    pub upscaler_scale: String,
    pub frame_generation: String,
    pub frame_generator: String,
    /// The FSR upscaler's version ([`FSR_VERSIONS`]); empty: F10's.
    pub fsr_version: String,
    /// FSR frame generation's version ([`FSR_FG_VERSIONS`]); empty: F10's.
    pub fsr_fg_version: String,
    /// AMD's frame generation swap chain, its driver's frame pacing
    /// ([`FSR_SWITCHES`]); empty: F10's.
    pub fsr_fg_pacing: String,
    /// Frame generation on a compute queue of its own ([`FSR_SWITCHES`]).
    pub fg_async: String,
    pub compile_threads: String,
    pub language: String,
    pub skip_intro: bool,
    pub hdr: bool,
    /// The game's motion blur (its own setting, on in the game); off here
    /// until it is asked for: at high frame rates it only smears.
    pub motion_blur: bool,
    pub no_tearing: bool,
    /// Start the game on a card without ray tracing or mesh shaders, where
    /// larp.exe stops by itself (`LARP_ALLOW_NO_RT=1`, `crate::cardcheck`).
    /// Nothing changes on a card that has both. Off by default:
    /// not tried on such a card.
    pub old_card: bool,
    pub even_pacing: bool,
    pub direct_mouse: bool,
    pub keyboard_driving: bool,
    pub vehicle_auto_center: bool,
    pub adaptive_triggers: bool,
    pub minimize_while_playing: bool,
    /// The GG Engine in-game mod menu (F11). On by default; off sets
    /// `LARP_GG=off` so the runtime leaves the menu and its input out.
    pub mod_menu: bool,
    /// Every frame's time in `logs\frametimes.csv` (`LARP_FRAMETIMES=1`).
    /// Off by default; the run's 99th percentile is logged either way.
    pub frametimes_csv: bool,
    /// The card's time by kind of work in `logs\play.log` for one run
    /// (`LARP_CARD_TIMES=1`): off by default, and turned off again when
    /// that run ends, since the timestamps cost a little frame time.
    pub card_times: bool,
    /// Copy the game's saves into `save-backups` before every start (the
    /// newest ten kept). On by default.
    pub backup_saves: bool,
    /// A second folder each save backup is copied to, best on another
    /// drive (`crate::saves::set_mirror`): empty is none. A launcher
    /// setting only.
    pub backup_mirror: String,
    /// The launcher's own animations off (pages, figures and switches
    /// change at once). A launcher setting only: nothing is passed to the
    /// game. Off by default.
    pub reduce_motion: bool,
    /// The launcher's look (`look=glass` or `look=classic`): Glass, the
    /// default, or the orange-on-black Classic look as it was. Switched on
    /// About, on Tools and at the foot of Glass's sidebar; a launcher
    /// setting only, nothing is passed to the game.
    pub look: Look,
    /// Glass's backdrop moves (`moving_background=on`, the default): it
    /// drifts and follows the pointer while the window is in front, and is
    /// a still picture while the game runs or with this off. A launcher
    /// setting only, nothing is passed to the game.
    pub moving_background: bool,
    /// The welcome as the window opens (`crate::welcome`): the mark drawing
    /// itself and what the launcher knows, once a start. On by default.
    pub welcome: bool,
    /// Glass's welcome at twice the speed (`welcome=short`; `welcome=1` or
    /// `full` plays it whole, `welcome=0` or `off` not at all). Classic's
    /// welcome is the same either way.
    pub welcome_short: bool,
    /// The ids of the greetings and tips the last starts showed
    /// ([`crate::welcome::Recent`]), so the next start picks others.
    pub welcome_recent: String,
    /// The driver and build the last start saw ([`crate::welcome::seen`]),
    /// so the welcome can say which of them is new.
    pub welcome_seen: String,
    /// V2's text: the library's font, its size, the digits and the shadow
    /// (the Language page). Not a variable: written into the F10 menu's own
    /// file (`crate::textstyle`).
    pub text: larp_core::uifont::Choice,
    /// Potato mode (`crate::potato`): smooth over sharp for a weak PC. Off
    /// by default; the page turns it on in two clicks.
    pub potato: bool,
    /// The player's own values potato mode changed, `key:value` apart by
    /// `|`, put back when it is turned off (empty while it is off).
    pub potato_backup: String,
    /// The performance profile last picked (`crate::perfprofile`), by its
    /// key; empty (the default, and every `launcher.ini` from before the
    /// profiles): none, shown as Custom. Only a label: the settings it set
    /// are the keys above, and changing any of them shows Custom again.
    pub perf_profile: String,
    /// The PC the auto-tune suggestion was last answered for
    /// (`crate::autotune::fingerprint`): it is not offered again until the
    /// card, its memory, the display's rate or Wine changes, or "Detect
    /// again". Empty: never.
    pub autotune_seen: String,
    /// "Playing on ViceLarp" in Discord while the game runs, under the
    /// player's own Discord application (`crate::discord`). A launcher
    /// setting only. Off by default; it does nothing until an ID is set.
    pub discord_status: bool,
    /// That application's ID (digits from discord.com/developers; not a
    /// secret). Empty by default: no status is sent.
    pub discord_app_id: String,
    /// Prepare the shaders (`larp prep`) before Play when the cache is not
    /// ready for this build and driver. Off by default: Play starts the game
    /// at once, as before; the Shaders card's Prepare button is always there.
    pub prep_before_play: bool,
    /// `larp prep` below normal priority. On by default.
    pub prep_low_priority: bool,
    /// "Prepare after a driver update while I'm away" (`crate::idleprep`):
    /// when the driver or larp changed, the prep starts by itself once the
    /// PC has had no input for a while. Off by default; turned on only
    /// after the page's warning.
    pub prep_when_away: bool,
    /// What the PC had (driver, larp build) when that last looked at it and
    /// decided (`crate::idleprep::fingerprint`): it starts at most once for
    /// each change, done, failed or stopped. Empty: never.
    pub prep_away_seen: String,
    /// The power plan while the game runs (`crate::pccheck::POWER_PLANS`):
    /// `keep` (the default) or `high`, put back when it ends.
    pub power_plan: String,
    /// "Your phone becomes the map" (`crate::phonemap`): a link for a phone
    /// on the same Wi-Fi while the game runs. Off by default.
    pub phone_map: bool,
    /// GG Extras offers to put you back where you left off
    /// (`crate::quickresume`). Off by default.
    pub offer_resume: bool,
    /// The cache identity (`crate::prep::identity_key`) whose last prep
    /// failed or left the cache unprepared, and why (empty: none). Play
    /// does not prepare it again by itself (on AMD a prep that crashes the
    /// driver's compiler twice leaves those pipelines out for good); a new
    /// build or driver, or Prepare, does.
    pub prep_failed: String,
    pub prep_failed_why: String,
    /// The newest "What's new" entry shown (`crate::whatsnew`): the card
    /// opens only for entries after it.
    pub whats_new_seen: String,
    /// The graphics rows as the launcher last wrote them into, or read them
    /// from, the F10 menu's settings file (`crate::f10rows`): `key=value`
    /// pairs apart by `|`. Empty: never yet, as in a `launcher.ini` from
    /// before the rows went into the file.
    pub f10_synced: String,
    /// The screen size the resolution fit was decided for
    /// (`crate::fitscreen`), once: empty, not yet.
    pub screen_fit: String,
    /// The frame-rate cap filled in where nobody chose one
    /// (`crate::perfprofile::fill_unset_cap`), once: empty, not yet.
    pub cap_fill: String,
    /// This start passes the graphics rows as variables, as before they
    /// went into the F10 menu's file (which locks their F10 rows for the
    /// run): only where the file could not be written. Never kept.
    pub live_as_env: bool,
    /// The commit of a newer ViceLarp zip the player chose to skip: not
    /// offered again (`App::newer_update`). Empty: none skipped.
    pub update_skipped: String,
    /// New builds on GitHub (`crate::update::github::MODES`): `auto` (the
    /// default: a newer one is downloaded and put in by itself, never while
    /// the game runs, `ui/updates/auto.rs`), `download` (put in on a
    /// click), `check` (only said) or `off`. Kept as `update_mode`; a file
    /// from before that is `auto`, or `off` where it was off
    /// ([`update_mode`]).
    pub github_updates: String,
    /// The commit an update by itself was last tried with, written before
    /// the try: each build is tried once.
    pub update_auto_tried: String,
    /// Which builds come from GitHub (`crate::update::github::CHANNELS`):
    /// `stable` (the default) or `beta` (the `beta/` folder's too, when it
    /// is newer). Written only when not `stable`.
    pub update_channel: String,
    /// When GitHub was last checked, in seconds since 1970 (0: never).
    pub github_checked: u64,
    /// When GitHub was last asked, at a start, about newer releases of the
    /// mods installed from the library (the mod update watcher), in seconds
    /// since 1970 (0: never).
    pub mods_checked: u64,
    /// More variables, one `NAME=value` a line (`#` starts a comment).
    pub extra_env: String,
    /// Seconds played through the launcher, all runs together.
    pub play_seconds: u64,
    /// Runs started through the launcher.
    pub sessions: u32,
    /// When the last run ended, in seconds since 1970 (0: never).
    pub last_played: u64,
    /// Play time day by day, the longest session and since when they are
    /// counted (`crate::playstats`): the Glass hero's figures.
    pub tally: crate::playstats::Tally,
    /// The last run's frame-time figures as the Play page shows them
    /// (empty: none reported yet).
    pub last_report: String,
    /// The last runs' figures and switches, the newest last
    /// ([`crate::runs::KEPT`] at most).
    pub runs: Vec<crate::runs::Run>,
    /// What each setting costs on this PC, learned from the runs
    /// (`crate::costs`).
    pub costs: Vec<crate::costs::Learned>,
    /// The mods each normal run started with and whether it crashed, the
    /// newest last ([`crate::modwatch::KEPT`] at most): Autopilot for mods.
    pub mod_runs: Vec<crate::modwatch::ModRun>,
    /// The window's place and size, `x,y,width,height` in points.
    pub window: String,
    /// "Test my PC" (`crate::testpc`): the test whose game runs or ran, or
    /// its result, as `testpc::State::to_line` keeps it (empty: none).
    pub pc_test: String,
    /// When the last whole-disk search for saves finished (seconds since
    /// 1970, 0: never), the data folder it was for, and the newest place it
    /// found (empty: none). A search that found nothing is not run again by
    /// itself within a day (`crate::savefind`).
    pub saves_searched: u64,
    pub saves_searched_for: String,
    pub saves_found: String,
    /// Places the player said hold saves that are not theirs ("Not mine").
    pub saves_not_mine: Vec<String>,
    /// Autopilot itself (`crate::autopilot`): it reads how each run ended
    /// and offers one change after a crash or a slow run. Off by default;
    /// off, a run's end is kept for the other pages and nothing is offered.
    pub autopilot: bool,
    /// Autopilot makes its one change a run by itself (only while
    /// [`Self::autopilot`] is on). Off by default: it then offers the
    /// change, made only by a click.
    pub autopilot_apply: bool,
    /// The offers the player said "Not now" to, by cause and change: not
    /// offered again (the Tools page's card can bring them back).
    pub autopilot_declined: Vec<(crate::autopilot::Cause, crate::autopilot::Step)>,
    /// The larp build and driver of the last run that ended well (empty:
    /// none seen yet), and the changes Autopilot made, the oldest first.
    pub autopilot_clean: String,
    pub autopilot_fixes: Vec<crate::autopilot::Fix>,
    /// Lines of Autopilot's history this build cannot read (another
    /// launcher's), written back as they were.
    pub autopilot_unread: Vec<crate::autopilot::Unread>,
    /// The FSR pre-check's answer (`crate::fsrprobe`): which FSR versions
    /// AMD's runtime offered on the card, with the files, card and driver it
    /// was asked for. None: not asked yet, or a kept one that cannot be
    /// trusted (asked again).
    pub fsr_probe: Option<crate::fsrprobe::Cached>,
    /// The window's maximized state, the start page and Glass's accent,
    /// text size and density (`crate::prefs`).
    pub prefs: crate::prefs::Prefs,
    /// `key=value` lines this build does not know (a newer launcher's),
    /// written back as they were so going back a version loses nothing.
    pub unknown: Vec<String>,
    /// The round of defaults the file was written for (`asks_first`): below
    /// [`ASKS_FIRST`], an older file whose switches that acted by
    /// themselves are turned off once as it is read ([`SwitchedOff`]).
    pub asks_first: u32,
    /// What that turned off in the file read, for the one notice that says
    /// so. Never written.
    pub migrated: Vec<SwitchedOff>,
    /// The player answered "Normal start" to the Safe Mode question for
    /// this start: larp.exe's own Safe Mode is refused (`saferun`). Set on
    /// the start's copy only; never read or written.
    pub safe_mode_refused: bool,
}

/// The round of defaults where nothing acts by itself but updates: every
/// launcher.ini this build writes says it (`asks_first=1`).
pub const ASKS_FIRST: u32 = 1;

/// A switch an older `launcher.ini` had on that acts without a click,
/// turned off once as the file is read. Those files wrote these on
/// every save, so the player's choice cannot be told from the old default;
/// the notice offers each back with one click.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SwitchedOff {
    /// Preparing the shaders while the PC is idle (`prep_when_away`).
    PrepWhenAway,
    /// The Discord status with no application ID: it never sent anything.
    DiscordStatus,
    /// Autopilot, whose notices after each run had no switch: it starts off
    /// for a player who had not let it make changes.
    Autopilot,
}

impl SwitchedOff {
    /// Its name in the notice.
    pub fn title(self) -> &'static str {
        match self {
            Self::PrepWhenAway => "Prepare shaders while I'm away",
            Self::DiscordStatus => "Discord status",
            Self::Autopilot => "Autopilot",
        }
    }

    /// What it does when on, in a line.
    pub fn about(self) -> &'static str {
        match self {
            Self::PrepWhenAway => "A full shader build when the PC is idle after an update.",
            Self::DiscordStatus => "It needs your own app ID, which was not set.",
            Self::Autopilot => "Offers one fix after a crash or a slow run.",
        }
    }

    pub fn is_on(self, s: &Settings) -> bool {
        match self {
            Self::PrepWhenAway => s.prep_when_away,
            Self::DiscordStatus => s.discord_status,
            Self::Autopilot => s.autopilot,
        }
    }

    /// "Turn back on": as the older file had it.
    pub fn turn_back_on(self, s: &mut Settings) {
        self.set(s, true);
    }

    /// Off again, as the change left it.
    pub fn turn_off(self, s: &mut Settings) {
        self.set(s, false);
    }

    fn set(self, s: &mut Settings, on: bool) {
        match self {
            Self::PrepWhenAway => s.prep_when_away = on,
            Self::DiscordStatus => s.discord_status = on,
            Self::Autopilot => {
                s.autopilot = on;
                if !on {
                    s.autopilot_apply = false;
                }
            }
        }
    }
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            game_dir: String::new(),
            console: String::new(),
            controls: String::new(),
            display_mode: "borderless".into(),
            resolution: String::new(),
            frame_rate: String::new(),
            upscaler: String::new(),
            upscaler_scale: String::new(),
            frame_generation: String::new(),
            frame_generator: String::new(),
            fsr_version: String::new(),
            fsr_fg_version: String::new(),
            fsr_fg_pacing: String::new(),
            fg_async: String::new(),
            compile_threads: "high".into(),
            language: String::new(),
            skip_intro: true,
            hdr: false,
            motion_blur: false,
            no_tearing: false,
            old_card: false,
            even_pacing: false,
            direct_mouse: true,
            keyboard_driving: true,
            vehicle_auto_center: false,
            adaptive_triggers: true,
            minimize_while_playing: true,
            mod_menu: true,
            frametimes_csv: false,
            card_times: false,
            backup_saves: true,
            backup_mirror: String::new(),
            reduce_motion: false,
            look: Look::Glass,
            moving_background: true,
            welcome: true,
            welcome_short: false,
            welcome_recent: String::new(),
            welcome_seen: String::new(),
            text: larp_core::uifont::Choice::default(),
            potato: false,
            potato_backup: String::new(),
            perf_profile: String::new(),
            autotune_seen: String::new(),
            discord_status: false,
            discord_app_id: String::new(),
            prep_before_play: false,
            prep_low_priority: true,
            prep_when_away: false,
            prep_away_seen: String::new(),
            power_plan: "keep".into(),
            phone_map: false,
            offer_resume: false,
            prep_failed: String::new(),
            prep_failed_why: String::new(),
            whats_new_seen: String::new(),
            f10_synced: String::new(),
            screen_fit: String::new(),
            cap_fill: String::new(),
            live_as_env: false,
            update_skipped: String::new(),
            github_updates: crate::update::github::AUTO.into(),
            update_auto_tried: String::new(),
            update_channel: "stable".into(),
            github_checked: 0,
            mods_checked: 0,
            extra_env: String::new(),
            play_seconds: 0,
            sessions: 0,
            last_played: 0,
            tally: crate::playstats::Tally::default(),
            last_report: String::new(),
            runs: Vec::new(),
            costs: Vec::new(),
            mod_runs: Vec::new(),
            window: String::new(),
            pc_test: String::new(),
            saves_searched: 0,
            saves_searched_for: String::new(),
            saves_found: String::new(),
            saves_not_mine: Vec::new(),
            autopilot: false,
            autopilot_apply: false,
            autopilot_declined: Vec::new(),
            autopilot_clean: String::new(),
            autopilot_fixes: Vec::new(),
            autopilot_unread: Vec::new(),
            fsr_probe: None,
            prefs: crate::prefs::Prefs::default(),
            unknown: Vec::new(),
            asks_first: ASKS_FIRST,
            migrated: Vec::new(),
            safe_mode_refused: false,
        }
    }
}

/// How the launcher's window looks (`launcher.ini`, `look`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Look {
    /// Glass: a sidebar, grouped lists, depth and springs. The default.
    #[default]
    Glass,
    /// The orange-on-black instrument panel, unchanged.
    Classic,
}

impl Look {
    pub const ALL: [Look; 2] = [Look::Glass, Look::Classic];

    /// Its value in `launcher.ini`.
    pub const fn key(self) -> &'static str {
        match self {
            Self::Glass => "glass",
            Self::Classic => "classic",
        }
    }

    /// The name the window shows.
    pub const fn name(self) -> &'static str {
        match self {
            Self::Glass => "Glass",
            Self::Classic => "Classic",
        }
    }

    /// A value from `launcher.ini` (any case); `None` for anything else, so
    /// a hand-edited typo keeps the default.
    pub fn parse(value: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|l| value.trim().eq_ignore_ascii_case(l.key()))
    }
}

fn flag(on: bool) -> &'static str {
    if on { "1" } else { "0" }
}

fn parse_flag(v: &str) -> Option<bool> {
    match v.trim().to_ascii_lowercase().as_str() {
        "1" | "on" | "true" | "yes" => Some(true),
        "0" | "off" | "false" | "no" => Some(false),
        _ => None,
    }
}

/// `text` on one line, as a value of `launcher.ini` must be.
fn one_line(text: &str) -> String {
    text.split(['\r', '\n']).map(str::trim).filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" ")
}

/// `x,y,width,height`, with a size a window could have.
fn parse_window(v: &str) -> Option<[f32; 4]> {
    let mut n = v.split(',').map(|p| p.trim().parse::<f32>().ok());
    let r = [n.next()??, n.next()??, n.next()??, n.next()??];
    let sane = n.next().is_none()
        && r.iter().all(|v| v.is_finite())
        && (-10_000.0..10_000.0).contains(&r[0])
        && (-10_000.0..10_000.0).contains(&r[1])
        && (640.0..10_000.0).contains(&r[2])
        && (480.0..10_000.0).contains(&r[3]);
    sane.then_some(r)
}

/// A value kept only if it is one of `choices` (an edited file cannot hand
/// `larp.exe` a value the launcher would not).
fn pick(choices: &[Choice], v: &str) -> Option<String> {
    let v = v.trim();
    choices.iter().any(|c| c.0 == v).then(|| v.to_owned())
}

/// What new builds on GitHub lead to (`update::github::MODES`), from the
/// file's `update_mode` and the `github_updates` older launchers wrote on
/// every save, where a choice cannot be told from their default: such a file
/// updates by itself from now on. Off stays off, whichever of the two says it.
fn update_mode(mode: &str, older: &str) -> &'static str {
    use crate::update::github::{AUTO, MODES};
    if older == "off" {
        return "off";
    }
    MODES.iter().find(|m| m.0 == mode).map_or(AUTO, |m| m.0)
}

/// Every key [`Settings::parse`] reads: any other `key=value` line is kept
/// as it was ([`Settings::unknown`]). The text style's keys
/// (`larp_core::uifont::KEYS`) and the FSR pre-check's
/// (`crate::fsrprobe::INI_KEYS`) are read too.
const KNOWN_KEYS: &[&str] = &[
    "adaptive_triggers",
    "asks_first",
    "autopilot",
    "autopilot_apply",
    "autopilot_declined",
    "autotune_seen",
    "autopilot_clean",
    "autopilot_fix",
    "backup_mirror",
    "backup_saves",
    "card_times",
    "compile_threads",
    "console",
    "controls",
    "cost",
    "counted_runs",
    "direct_mouse",
    "discord_app_id",
    "discord_status",
    "display_mode",
    "env",
    "even_pacing",
    "fg_async",
    "first_played",
    "frame_generation",
    "frame_generator",
    "frame_rate",
    "frametimes_csv",
    "fsr_fg_pacing",
    "fsr_fg_version",
    "fsr_version",
    "game_dir",
    "github_checked",
    "github_updates",
    "hdr",
    "keyboard_driving",
    "language",
    "last_played",
    "last_report",
    "last_search",
    "last_search_for",
    "last_search_found",
    "longest_session_s",
    "look",
    "minimize_while_playing",
    "mod_menu",
    "mod_run",
    "mods_checked",
    "motion_blur",
    "moving_background",
    "no_tearing",
    "not_mine",
    "offer_resume",
    "old_card",
    "pc_test",
    "perf_profile",
    "phone_map",
    "play_seconds",
    "played_day",
    "potato",
    "potato_backup",
    "power_plan",
    "prep_away_seen",
    "prep_before_play",
    "prep_failed",
    "prep_failed_why",
    "prep_low_priority",
    "prep_when_away",
    "reduce_motion",
    "resolution",
    "run",
    "sessions",
    "skip_intro",
    "tally_since",
    "update_auto_tried",
    "update_channel",
    "update_mode",
    "update_skipped",
    "upscaler",
    "upscaler_scale",
    "vehicle_auto_center",
    "welcome",
    "welcome_recent",
    "welcome_seen",
    "whats_new_seen",
    "f10_synced",
    "screen_fit",
    "cap_fill",
    "window",
];

/// At most this many unknown lines are kept, so a file filled by something
/// else cannot grow without end.
const UNKNOWN_KEPT: usize = 200;

impl Settings {
    /// Puts `now`'s records over these settings: the play time, the runs and
    /// what was learned from them, what the welcome and What's New last
    /// showed, the save search and the FSR check. A settings backup put back
    /// brings back the choices made then, never an older play time or fewer
    /// runs. The choices, Autopilot's changes to them included, stay.
    pub fn keep_records_of(&mut self, now: &Settings) {
        self.play_seconds = now.play_seconds;
        self.sessions = now.sessions;
        self.last_played = now.last_played;
        self.tally = now.tally.clone();
        self.last_report = now.last_report.clone();
        self.runs = now.runs.clone();
        self.costs = now.costs.clone();
        self.mod_runs = now.mod_runs.clone();
        self.window = now.window.clone();
        self.pc_test = now.pc_test.clone();
        self.welcome_recent = now.welcome_recent.clone();
        self.welcome_seen = now.welcome_seen.clone();
        self.whats_new_seen = now.whats_new_seen.clone();
        self.autotune_seen = now.autotune_seen.clone();
        self.screen_fit = now.screen_fit.clone();
        self.cap_fill = now.cap_fill.clone();
        self.prep_away_seen = now.prep_away_seen.clone();
        self.prep_failed = now.prep_failed.clone();
        self.prep_failed_why = now.prep_failed_why.clone();
        self.update_skipped = now.update_skipped.clone();
        self.update_auto_tried = now.update_auto_tried.clone();
        self.github_checked = now.github_checked;
        self.mods_checked = now.mods_checked;
        self.saves_searched = now.saves_searched;
        self.saves_searched_for = now.saves_searched_for.clone();
        self.saves_found = now.saves_found.clone();
        self.saves_not_mine = now.saves_not_mine.clone();
        self.fsr_probe = now.fsr_probe.clone();
        // What F10's files hold is as it was seen last: they are not in the
        // backup. The older note would take their values for newer changes of
        // F10's, and the next Play would undo what was just put back.
        self.f10_synced = now.f10_synced.clone();
        // "Not now" to Autopilot is an answer, as "Never" is to the fit.
        self.autopilot_declined = now.autopilot_declined.clone();
        // "Time the next run" is for one run: one asked for now stays, one
        // on when the backup was made does not come back.
        self.card_times = now.card_times;
    }

    /// One of the AMD FSR card's choices is set (not left to F10): the card
    /// shows then on any card, so that a choice made with a Radeon in can be
    /// put back after the card is changed.
    pub fn amd_fsr_set(&self) -> bool {
        [&self.fsr_version, &self.fsr_fg_version, &self.fsr_fg_pacing, &self.fg_async]
            .iter()
            .any(|v| !v.is_empty())
    }

    /// Reads `launcher.ini`'s text; unknown keys and values are skipped, so
    /// a newer or hand-edited file still loads.
    pub fn parse(text: &str) -> Self {
        let mut s = Self::default();
        let mut extra = Vec::new();
        let mut text_kept: Vec<(String, String)> = Vec::new();
        let mut fsr_kept: Vec<(String, String)> = Vec::new();
        let mut prefs_kept: Vec<(String, String)> = Vec::new();
        // The time of the last history line read, for a line after it that
        // has none of its own.
        let mut history_at = 0;
        let (mut mode, mut older_mode) = (String::new(), String::new());
        // A file without the key is from before [`ASKS_FIRST`].
        s.asks_first = 0;
        for line in text.lines() {
            let line = line.trim_start_matches('\u{feff}').trim();
            if line.is_empty()
                || line.starts_with('#')
                || line.starts_with(';')
                || line.starts_with('[')
            {
                continue;
            }
            let Some((key, value)) = line.split_once('=') else {
                continue;
            };
            let (key, value) = (key.trim(), value.trim());
            let choice = |field: &mut String, choices: &[Choice]| {
                if let Some(v) = pick(choices, value) {
                    *field = v;
                }
            };
            let toggle = |field: &mut bool| {
                if let Some(v) = parse_flag(value) {
                    *field = v;
                }
            };
            match key {
                "game_dir" => s.game_dir = value.to_owned(),
                "backup_mirror" => s.backup_mirror = value.trim().to_owned(),
                "console" => choice(&mut s.console, CONSOLES),
                "controls" => choice(&mut s.controls, CONTROLS),
                "display_mode" => choice(&mut s.display_mode, DISPLAY_MODES),
                "resolution" => choice(&mut s.resolution, RESOLUTIONS),
                "frame_rate" => choice(&mut s.frame_rate, FRAME_RATES),
                "upscaler" => choice(&mut s.upscaler, UPSCALERS),
                "upscaler_scale" => choice(&mut s.upscaler_scale, UPSCALER_SCALES),
                "frame_generation" => choice(&mut s.frame_generation, FRAME_GENERATIONS),
                "frame_generator" => choice(&mut s.frame_generator, FRAME_GENERATORS),
                "fsr_version" => choice(&mut s.fsr_version, FSR_VERSIONS),
                "fsr_fg_version" => choice(&mut s.fsr_fg_version, FSR_FG_VERSIONS),
                "fsr_fg_pacing" => choice(&mut s.fsr_fg_pacing, FSR_SWITCHES),
                "fg_async" => choice(&mut s.fg_async, FSR_SWITCHES),
                "compile_threads" => choice(&mut s.compile_threads, COMPILE_THREADS),
                "language" => choice(&mut s.language, LANGUAGES),
                "skip_intro" => toggle(&mut s.skip_intro),
                "hdr" => toggle(&mut s.hdr),
                "motion_blur" => toggle(&mut s.motion_blur),
                "no_tearing" => toggle(&mut s.no_tearing),
                "old_card" => toggle(&mut s.old_card),
                "even_pacing" => toggle(&mut s.even_pacing),
                "direct_mouse" => toggle(&mut s.direct_mouse),
                "keyboard_driving" => toggle(&mut s.keyboard_driving),
                "vehicle_auto_center" => toggle(&mut s.vehicle_auto_center),
                "adaptive_triggers" => toggle(&mut s.adaptive_triggers),
                "minimize_while_playing" => toggle(&mut s.minimize_while_playing),
                "mod_menu" => toggle(&mut s.mod_menu),
                "frametimes_csv" => toggle(&mut s.frametimes_csv),
                "card_times" => toggle(&mut s.card_times),
                "backup_saves" => toggle(&mut s.backup_saves),
                "reduce_motion" => toggle(&mut s.reduce_motion),
                "look" => {
                    if let Some(look) = Look::parse(value) {
                        s.look = look;
                    }
                }
                "moving_background" => toggle(&mut s.moving_background),
                "welcome" => match value.to_ascii_lowercase().as_str() {
                    "short" => (s.welcome, s.welcome_short) = (true, true),
                    "full" => (s.welcome, s.welcome_short) = (true, false),
                    _ => {
                        if let Some(v) = parse_flag(value) {
                            (s.welcome, s.welcome_short) = (v, false);
                        }
                    }
                },
                "welcome_recent" => s.welcome_recent = crate::welcome::Recent::parse(value).value(),
                "welcome_seen" => s.welcome_seen = value.to_owned(),
                k if larp_core::uifont::KEYS.contains(&k) => text_kept.push((k.to_owned(), value.to_owned())),
                k if crate::fsrprobe::INI_KEYS.contains(&k) => fsr_kept.push((k.to_owned(), value.to_owned())),
                k if crate::prefs::KEYS.contains(&k) => prefs_kept.push((k.to_owned(), value.to_owned())),
                "potato" => toggle(&mut s.potato),
                "potato_backup" => s.potato_backup = value.to_owned(),
                "perf_profile" => {
                    if crate::perfprofile::Profile::parse(value).is_some() {
                        s.perf_profile = value.to_owned();
                    }
                }
                "autotune_seen" => s.autotune_seen = value.to_owned(),
                "discord_status" => toggle(&mut s.discord_status),
                "discord_app_id" => s.discord_app_id = value.to_owned(),
                "prep_before_play" => toggle(&mut s.prep_before_play),
                "prep_low_priority" => toggle(&mut s.prep_low_priority),
                "prep_when_away" => toggle(&mut s.prep_when_away),
                "prep_away_seen" => s.prep_away_seen = value.to_owned(),
                "power_plan" => choice(&mut s.power_plan, crate::pccheck::POWER_PLANS),
                "phone_map" => toggle(&mut s.phone_map),
                "offer_resume" => toggle(&mut s.offer_resume),
                "prep_failed" => s.prep_failed = value.to_owned(),
                "prep_failed_why" => s.prep_failed_why = value.to_owned(),
                "whats_new_seen" => s.whats_new_seen = value.to_owned(),
                "f10_synced" => s.f10_synced = value.to_owned(),
                "screen_fit" => s.screen_fit = value.to_owned(),
                "cap_fill" => s.cap_fill = value.to_owned(),
                "update_skipped" => s.update_skipped = value.to_owned(),
                "github_updates" => older_mode = value.to_owned(),
                "update_mode" => mode = value.to_owned(),
                "update_auto_tried" => s.update_auto_tried = value.to_owned(),
                "update_channel" => choice(&mut s.update_channel, crate::update::github::CHANNELS),
                "github_checked" => s.github_checked = value.parse().unwrap_or(0),
                "mods_checked" => s.mods_checked = value.parse().unwrap_or(0),
                "env" => extra.push(value.to_owned()),
                "play_seconds" => s.play_seconds = value.parse().unwrap_or(0),
                "sessions" => s.sessions = value.parse().unwrap_or(0),
                "last_played" => s.last_played = value.parse().unwrap_or(0),
                "tally_since" => s.tally.since = value.parse().unwrap_or(0),
                "first_played" => s.tally.first_played = value.parse().unwrap_or(0),
                "longest_session_s" => s.tally.longest = value.parse().unwrap_or(0),
                "counted_runs" => s.tally.counted = value.parse().unwrap_or(0),
                "played_day" => {
                    if let Some(day) = crate::playstats::Tally::parse_day(value) {
                        s.tally.keep_day(day);
                    }
                }
                "last_report" => s.last_report = value.to_owned(),
                "run" => s.runs.extend(crate::runs::Run::parse_line(value)),
                "cost" => {
                    if s.costs.len() < crate::costs::KEPT {
                        s.costs.extend(crate::costs::Learned::parse_line(value));
                    }
                }
                "mod_run" => {
                    if let Some(r) = crate::modwatch::ModRun::parse_line(value) {
                        crate::modwatch::keep(&mut s.mod_runs, r);
                    }
                }
                "window" if parse_window(value).is_some() => s.window = value.to_owned(),
                "pc_test" => s.pc_test = value.to_owned(),
                "last_search" => s.saves_searched = value.parse().unwrap_or(0),
                "last_search_for" => s.saves_searched_for = value.to_owned(),
                "last_search_found" => s.saves_found = value.to_owned(),
                "not_mine" if !value.is_empty() => s.saves_not_mine.push(value.to_owned()),
                "asks_first" => s.asks_first = value.parse().unwrap_or(0),
                "autopilot" => toggle(&mut s.autopilot),
                "autopilot_apply" => toggle(&mut s.autopilot_apply),
                "autopilot_declined" => {
                    if let Some(offer) = crate::autopilot::parse_declined(value)
                        && !s.autopilot_declined.contains(&offer)
                        && s.autopilot_declined.len() < crate::autopilot::DECLINED_KEPT
                    {
                        s.autopilot_declined.push(offer);
                    }
                }
                "autopilot_clean" => s.autopilot_clean = value.to_owned(),
                "autopilot_fix" if !value.is_empty() => {
                    match crate::autopilot::Fix::parse_line(value) {
                        Some(fix) => {
                            history_at = fix.at;
                            s.autopilot_fixes.push(fix);
                        }
                        None => {
                            let unread = crate::autopilot::Unread::new(value, history_at);
                            history_at = unread.at;
                            s.autopilot_unread.push(unread);
                        }
                    }
                }
                // Keys this build reads, with a value it does not take, fall
                // back to their default; keys it does not know at all stay.
                k if !KNOWN_KEYS.contains(&k) && s.unknown.len() < UNKNOWN_KEPT => {
                    s.unknown.push(format!("{key}={value}"));
                }
                _ => {}
            }
        }
        s.github_updates = update_mode(&mode, &older_mode).to_owned();
        s.extra_env = extra.join("\n");
        s.text = larp_core::uifont::Choice::from_values(|key| {
            text_kept.iter().rev().find(|(k, _)| k == key).map(|(_, v)| v.clone())
        });
        s.fsr_probe = crate::fsrprobe::Cached::from_ini(|key| {
            fsr_kept.iter().rev().find(|(k, _)| k == key).map(|(_, v)| v.as_str())
        });
        s.prefs = crate::prefs::Prefs::from_ini(|key| {
            prefs_kept.iter().rev().find(|(k, _)| k == key).map(|(_, v)| v.as_str())
        });
        let extra = s.runs.len().saturating_sub(crate::runs::KEPT);
        s.runs.drain(..extra);
        crate::autopilot::trim(&mut s.autopilot_fixes);
        let extra = s
            .autopilot_unread
            .len()
            .saturating_sub(crate::autopilot::UNREAD_KEPT);
        s.autopilot_unread.drain(..extra);
        if s.asks_first < ASKS_FIRST {
            s.migrated = s.ask_first();
        }
        // A file from before the runs were kept has the last one's line
        // alone: its figures become the first run kept (its switches were
        // not), so the next run has one to be compared with.
        if s.runs.is_empty()
            && let Some(report) = crate::run::parse_short(&s.last_report)
        {
            s.runs.push(crate::runs::Run {
                number: s.sessions,
                ended: s.last_played,
                seconds: 0,
                build: None,
                report,
                switches: Vec::new(),
            });
        }
        s
    }

    /// An older file read ([`ASKS_FIRST`]): what acted by itself is turned
    /// off, once, and said. The switches it wrote on every save could
    /// be the old default as well as a choice; the choices it wrote only
    /// when made (`autopilot_apply`, the power plan, the profile, preparing
    /// before Play) are the player's and stay. Autopilot, which had no
    /// switch, is on for a player who let it make changes by itself.
    fn ask_first(&mut self) -> Vec<SwitchedOff> {
        let mut off = Vec::new();
        if self.prep_when_away {
            self.prep_when_away = false;
            off.push(SwitchedOff::PrepWhenAway);
        }
        if self.discord_status && self.discord_app_id.trim().is_empty() {
            self.discord_status = false;
            off.push(SwitchedOff::DiscordStatus);
        }
        self.autopilot = self.autopilot_apply;
        // Said to a player who has had its notices: one with runs behind them.
        if !self.autopilot && self.sessions > 0 {
            off.push(SwitchedOff::Autopilot);
        }
        self.asks_first = ASKS_FIRST;
        off
    }

    /// Just after the read: the copy of what the file holds (nothing is
    /// written until the settings differ from it) and what the read turned
    /// off, taken out to be said once. A file changed as it was read keeps
    /// the older marker in the copy, so the first save writes the change.
    pub fn as_read(&mut self) -> (Settings, Vec<SwitchedOff>) {
        let said = std::mem::take(&mut self.migrated);
        let mut held = self.clone();
        if !said.is_empty() {
            held.asks_first = 0;
        }
        (held, said)
    }

    /// The text `launcher.ini` keeps.
    pub fn to_ini(&self) -> String {
        let mut out =
            String::from("; ViceLarp launcher settings (written by ViceLarp.exe)\n[launcher]\n");
        let mut put = |k: &str, v: &str| {
            let _ = writeln!(out, "{k}={v}");
        };
        put("asks_first", &self.asks_first.to_string());
        put("game_dir", &self.game_dir);
        if !self.backup_mirror.is_empty() {
            put("backup_mirror", &self.backup_mirror);
        }
        put("console", &self.console);
        put("controls", &self.controls);
        put("display_mode", &self.display_mode);
        put("resolution", &self.resolution);
        put("frame_rate", &self.frame_rate);
        put("upscaler", &self.upscaler);
        put("upscaler_scale", &self.upscaler_scale);
        put("frame_generation", &self.frame_generation);
        put("frame_generator", &self.frame_generator);
        put("fsr_version", &self.fsr_version);
        put("fsr_fg_version", &self.fsr_fg_version);
        put("fsr_fg_pacing", &self.fsr_fg_pacing);
        put("fg_async", &self.fg_async);
        put("compile_threads", &self.compile_threads);
        put("language", &self.language);
        put("skip_intro", flag(self.skip_intro));
        put("hdr", flag(self.hdr));
        put("motion_blur", flag(self.motion_blur));
        put("no_tearing", flag(self.no_tearing));
        put("old_card", flag(self.old_card));
        put("even_pacing", flag(self.even_pacing));
        put("direct_mouse", flag(self.direct_mouse));
        put("keyboard_driving", flag(self.keyboard_driving));
        put("vehicle_auto_center", flag(self.vehicle_auto_center));
        put("adaptive_triggers", flag(self.adaptive_triggers));
        put("minimize_while_playing", flag(self.minimize_while_playing));
        put("mod_menu", flag(self.mod_menu));
        put("frametimes_csv", flag(self.frametimes_csv));
        put("card_times", flag(self.card_times));
        put("backup_saves", flag(self.backup_saves));
        put("reduce_motion", flag(self.reduce_motion));
        put("look", self.look.key());
        put("moving_background", if self.moving_background { "on" } else { "off" });
        put("welcome", if self.welcome && self.welcome_short { "short" } else { flag(self.welcome) });
        put(larp_core::uifont::FONT_KEY, self.text.family.map_or("", |f| f.name));
        put(larp_core::uifont::SIZE_KEY, &self.text.size.to_string());
        put(larp_core::uifont::NUMERALS_KEY, self.text.numerals.key());
        put(larp_core::uifont::SHADOW_KEY, flag(self.text.shadow));
        put("potato", flag(self.potato));
        if !self.potato_backup.is_empty() {
            put("potato_backup", &self.potato_backup);
        }
        if !self.perf_profile.is_empty() {
            put("perf_profile", &self.perf_profile);
        }
        if !self.autotune_seen.is_empty() {
            put("autotune_seen", &one_line(&self.autotune_seen));
        }
        put("discord_status", flag(self.discord_status));
        put("discord_app_id", self.discord_app_id.trim());
        put("prep_before_play", flag(self.prep_before_play));
        put("prep_low_priority", flag(self.prep_low_priority));
        put("prep_when_away", flag(self.prep_when_away));
        if !self.prep_away_seen.is_empty() {
            put("prep_away_seen", &one_line(&self.prep_away_seen));
        }
        put("power_plan", &self.power_plan);
        put("phone_map", flag(self.phone_map));
        put("offer_resume", flag(self.offer_resume));
        if !self.prep_failed.is_empty() {
            put("prep_failed", &self.prep_failed);
            put("prep_failed_why", &one_line(&self.prep_failed_why));
        }
        if !self.f10_synced.is_empty() {
            put("f10_synced", &one_line(&self.f10_synced));
        }
        if !self.screen_fit.is_empty() {
            put("screen_fit", &one_line(&self.screen_fit));
        }
        if !self.cap_fill.is_empty() {
            put("cap_fill", &one_line(&self.cap_fill));
        }
        if !self.whats_new_seen.is_empty() {
            put("whats_new_seen", &one_line(&self.whats_new_seen));
        }
        if !self.update_skipped.is_empty() {
            put("update_skipped", &one_line(&self.update_skipped));
        }
        put("update_mode", &self.github_updates);
        // For a launcher from before `update_mode`, after going back to it.
        put("github_updates", if self.github_updates == crate::update::github::AUTO { "check" } else { &self.github_updates });
        if !self.update_auto_tried.is_empty() {
            put("update_auto_tried", &one_line(&self.update_auto_tried));
        }
        put("autopilot", flag(self.autopilot));
        if self.update_channel != "stable" {
            put("update_channel", &self.update_channel);
        }
        if self.github_checked > 0 {
            put("github_checked", &self.github_checked.to_string());
        }
        if self.mods_checked > 0 {
            put("mods_checked", &self.mods_checked.to_string());
        }
        for line in self
            .extra_env
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty())
        {
            put("env", line);
        }
        out.push_str("\n[stats]\n");
        let mut put = |k: &str, v: &str| {
            let _ = writeln!(out, "{k}={v}");
        };
        put("play_seconds", &self.play_seconds.to_string());
        put("sessions", &self.sessions.to_string());
        put("last_played", &self.last_played.to_string());
        if self.tally.since > 0 {
            put("tally_since", &self.tally.since.to_string());
            if self.tally.first_played > 0 {
                put("first_played", &self.tally.first_played.to_string());
            }
            put("longest_session_s", &self.tally.longest.to_string());
            put("counted_runs", &self.tally.counted.to_string());
            for day in self.tally.day_lines() {
                put("played_day", &day);
            }
        }
        if !self.last_report.is_empty() {
            put("last_report", &self.last_report);
        }
        if !self.window.is_empty() {
            put("window", &self.window);
        }
        self.prefs.write(&mut put);
        if !self.pc_test.is_empty() {
            put("pc_test", &one_line(&self.pc_test));
        }
        if !self.welcome_seen.is_empty() {
            put("welcome_seen", &one_line(&self.welcome_seen));
        }
        let recent = crate::welcome::Recent::parse(&self.welcome_recent).value();
        if !recent.is_empty() {
            put("welcome_recent", &recent);
        }
        if !self.runs.is_empty() || !self.mod_runs.is_empty() || !self.costs.is_empty() {
            out.push_str("\n[runs]\n");
            for run in &self.runs {
                let _ = writeln!(out, "run={}", run.to_line());
            }
            for cost in &self.costs {
                let _ = writeln!(out, "cost={}", cost.to_line());
            }
            for run in &self.mod_runs {
                let _ = writeln!(out, "mod_run={}", run.to_line());
            }
        }
        if self.saves_searched > 0 || !self.saves_not_mine.is_empty() {
            out.push_str("\n[saves]\n");
            let mut put = |k: &str, v: &str| {
                let _ = writeln!(out, "{k}={v}");
            };
            if self.saves_searched > 0 {
                put("last_search", &self.saves_searched.to_string());
                put("last_search_for", &self.saves_searched_for);
                put("last_search_found", &self.saves_found);
            }
            for place in &self.saves_not_mine {
                put("not_mine", place);
            }
        }
        if self.autopilot_apply
            || !self.autopilot_declined.is_empty()
            || !self.autopilot_clean.is_empty()
            || !self.autopilot_fixes.is_empty()
            || !self.autopilot_unread.is_empty()
        {
            out.push_str("\n[autopilot]\n");
            if self.autopilot_apply {
                out.push_str("autopilot_apply=1\n");
            }
            for offer in &self.autopilot_declined {
                let line = crate::autopilot::declined_line(*offer);
                let _ = writeln!(out, "autopilot_declined={line}");
            }
            if !self.autopilot_clean.is_empty() {
                let _ = writeln!(out, "autopilot_clean={}", self.autopilot_clean);
            }
            for line in
                crate::autopilot::history_lines(&self.autopilot_fixes, &self.autopilot_unread)
            {
                let _ = writeln!(out, "autopilot_fix={line}");
            }
        }
        if let Some(kept) = &self.fsr_probe {
            out.push_str("\n[fsr]\n");
            for (k, v) in kept.ini_lines() {
                let _ = writeln!(out, "{k}={}", one_line(&v));
            }
        }
        if !self.unknown.is_empty() {
            out.push_str("\n; Kept for another ViceLarp version\n[kept]\n");
            for line in &self.unknown {
                out.push_str(line);
                out.push('\n');
            }
        }
        out
    }

    /// The window's place and size kept from the last run, if it is sane.
    pub fn window_rect(&self) -> Option<[f32; 4]> {
        parse_window(&self.window)
    }

    /// The game's executable, from the folder kept (or an executable picked
    /// in place of its folder).
    pub fn game_exe(&self) -> Option<PathBuf> {
        let dir = clean_path(&self.game_dir)?;
        let path = PathBuf::from(dir);
        if path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("exe"))
        {
            return Some(path);
        }
        Some(path.join(GAME_EXE))
    }

    /// Whether the frame-rate cap chosen is above what the game was made
    /// for (60), which the launcher warns about.
    pub fn frame_rate_above_sixty(&self) -> bool {
        self.frame_rate == "uncap" || self.frame_rate.parse::<u32>().is_ok_and(|r| r > 60)
    }

    /// `larp.exe`'s environment for this run.
    pub fn environment(&self, layout: &Layout) -> Vec<(String, String)> {
        let root = &layout.root;
        let dir = |parts: &[&str]| {
            parts
                .iter()
                .fold(root.clone(), |p, part| p.join(part))
                .to_string_lossy()
                .into_owned()
        };
        let mut env: Vec<(String, String)> = vec![
            ("LARP_CACHE_DIR".into(), dir(&["cache"])),
            ("LARP_DATA_DIR".into(), dir(&["data"])),
            ("LARP_DLSS_PATH".into(), dir(&["bin", "dlss"])),
            ("LARP_FSR_PATH".into(), dir(&["bin", "fsr"])),
            (
                "LARP_SHADER_REPLACE".into(),
                dir(&["bin", "shader-replace"]),
            ),
            ("LARP_CONTROLS_INI".into(), dir(&["controls.ini"])),
            ("LARP_SKIP_INTRO".into(), flag(self.skip_intro).into()),
            // Plain lines in play.log: the log's colour codes are for a
            // console, and its output goes to the window and a file here.
            ("NO_COLOR".into(), "1".into()),
        ];
        let mut set = |k: &str, v: &str| {
            if !v.is_empty() {
                env.push((k.to_owned(), v.to_owned()));
            }
        };
        // The options F10 changes too are not variables: a variable fixes its
        // F10 row for the run. The launcher writes them into the F10 menu's
        // files before the start (`crate::f10rows`), and passes them here
        // only where those could not be written.
        if self.live_as_env {
            for (var, value) in crate::f10rows::variables(self) {
                set(var, &value);
            }
        }
        set("LARP_PRELOAD_THREADS", &self.compile_threads);
        // Check folders (`larp config`) reports the game folder and its save
        // paths from this, and `census` / `translate` default to it; `run`
        // is given the executable itself.
        if let Some(dir) = self.game_exe().as_deref().and_then(Path::parent) {
            set("LARP_GAME_DIR", dir.to_string_lossy().as_ref());
        }
        if self.hdr {
            set("LARP_HDR", "1");
        }
        if self.no_tearing {
            set("LARP_NO_TEARING", "1");
        }
        if self.old_card {
            set("LARP_ALLOW_NO_RT", "1");
        }
        if self.even_pacing {
            set("LARP_EVEN_PACING", "1");
        }
        // The in-game mod menu is on by default; the launcher only speaks up
        // to turn it off (so "Mod Menu ON" needs no variable). Off means a
        // plain game: the menu is left out (`LARP_GG=off`) and the `mods\`
        // folders are not loaded (`LARP_NO_MODS`, the runtime's own switch).
        if !self.mod_menu {
            set("LARP_GG", "off");
            set("LARP_NO_MODS", "1");
        }
        // Every frame's time in logs\frametimes.csv; the whole run's line
        // (average, 99th percentile, 1% low) is logged without it too.
        if self.frametimes_csv {
            set("LARP_FRAMETIMES", "1");
        }
        // One diagnostic run: where the card's frame time goes, by kind of
        // work, in play.log (the launcher turns it off when the run ends).
        if self.card_times {
            set("LARP_CARD_TIMES", "1");
        }
        // Potato mode: streamed textures two levels coarser, the game's own
        // variable (the F10 menu's Texture detail).
        if self.potato {
            set("LARP_TEXTURE_DETAIL", crate::potato::TEXTURE_DETAIL);
        }
        match self.controls.as_str() {
            "kbm" => {
                set("LARP_CONTROLS", "mnk");
                set("LARP_PROMPTS", "keys");
                set(
                    "LARP_MOUSE_CAMERA",
                    if self.direct_mouse { "direct" } else { "stick" },
                );
                set("LARP_KEYBOARD_DRIVING", flag(self.keyboard_driving));
                set("LARP_VEHICLE_AUTO_CENTER", flag(self.vehicle_auto_center));
            }
            "xbox" => {
                set("LARP_CONTROLS", "pad");
                set("LARP_PROMPTS", "xbox");
            }
            "playstation" => {
                set("LARP_CONTROLS", "pad");
                set("LARP_PROMPTS", "playstation");
                // Off said as off: unset, the game's own `auto` turns them on.
                set("LARP_DS_TRIGGERS", flag(self.adaptive_triggers));
            }
            _ => {}
        }
        // The extra lines last: they win over the launcher's own.
        for (k, v) in extra_vars(&self.extra_env) {
            if !self.live_as_env && crate::f10rows::line_in_file(self, &k) {
                continue;
            }
            env.retain(|(name, _)| !name.eq_ignore_ascii_case(&k));
            env.push((k, v));
        }
        env
    }

    /// The settings a start in safe mode uses, for that one start (nothing of
    /// them is kept). As the player has them: where the game is and how he
    /// plays (console, controls, language, the intro), the compiler threads
    /// (Autopilot may have lowered them against a compiler crash), Old
    /// graphics card (without it such a card starts nothing) and the save
    /// backups. Every mod out: the Mod Menu switch off, the runtime's
    /// own plain game (`LARP_GG=off`, `LARP_NO_MODS=1`). Everything else at
    /// the launcher's default: the graphics, no "More variables" lines, no
    /// diagnostic run, the power plan left alone.
    pub fn safe_mode(&self) -> Settings {
        Settings {
            game_dir: self.game_dir.clone(),
            console: self.console.clone(),
            controls: self.controls.clone(),
            direct_mouse: self.direct_mouse,
            keyboard_driving: self.keyboard_driving,
            vehicle_auto_center: self.vehicle_auto_center,
            adaptive_triggers: self.adaptive_triggers,
            language: self.language.clone(),
            skip_intro: self.skip_intro,
            compile_threads: self.compile_threads.clone(),
            old_card: self.old_card,
            backup_saves: self.backup_saves,
            backup_mirror: self.backup_mirror.clone(),
            minimize_while_playing: self.minimize_while_playing,
            mod_menu: false,
            // Nothing is written into the F10 menu's files.
            live_as_env: true,
            ..Settings::default()
        }
    }

    /// `larp.exe`'s environment for a start in safe mode: that of
    /// [`Self::safe_mode`], with [`SAFE_VALUES`] where the launcher's
    /// defaults pass nothing and the F10 menu's saved values would count.
    pub fn safe_environment(&self, layout: &Layout) -> Vec<(String, String)> {
        let mut env = self.safe_mode().environment(layout);
        for (k, v) in SAFE_VALUES {
            env.retain(|(name, _)| name != k);
            env.push(((*k).to_owned(), (*v).to_owned()));
        }
        env
    }

    /// `larp.exe run`'s arguments for this run. The console is one only where
    /// the F10 menu's file does not hold it: the argument fixes its F10 row.
    /// The language goes by `--lang`, which fixes nothing, for what larp says
    /// before it reads that file.
    pub fn run_args(&self, game_exe: &Path) -> Vec<OsString> {
        let mut args: Vec<OsString> = vec![
            "run".into(),
            game_exe.as_os_str().to_owned(),
            "--execute".into(),
        ];
        if self.live_as_env && !self.console.is_empty() {
            args.push("--console".into());
            args.push(self.console.clone().into());
        }
        args.extend(self.lang_args());
        args
    }

    /// The language picked, for a command of `larp.exe`: none for the
    /// system's.
    pub fn lang_args(&self) -> Vec<OsString> {
        if self.language.is_empty() {
            return Vec::new();
        }
        vec!["--lang".into(), self.language.clone().into()]
    }

    /// [`Self::environment`] for `larp prep`, whose cache is named by the
    /// variables a run has. `larp run` sets FSR frame generation's version
    /// from the menu's file; a pick not yet written there is given here.
    pub fn prep_environment(&self, layout: &Layout) -> Vec<(String, String)> {
        const VERSION: &str = "LARP_FSR_FG_VERSION";
        let mut env = self.environment(layout);
        if self.fsr_fg_version == "3.1" && !env.iter().any(|(k, _)| k.eq_ignore_ascii_case(VERSION)) {
            env.push((VERSION.into(), self.fsr_fg_version.clone()));
        }
        env
    }
}

/// What a start in safe mode passes where "F10 menu decides" would let the
/// menu's saved values through: no frame generation, no upscaler but the
/// game's own (native size, should one run), the frame rate at 60, no HDR,
/// AMD's frame generation swap chain and async queue off, FSR at the
/// runtime's own versions, and no MFG Unlocker loaded even if one is in
/// larp's folder. The shader list a normal start keeps (the warm manifest,
/// one file that these values would name another build of) is left alone,
/// as larp's own Safe Mode leaves it. Existing variables only
/// (docs/environment-variables.md).
pub const SAFE_VALUES: &[(&str, &str)] = &[
    ("LARP_FRAME_RATE", "60"),
    ("LARP_UPSCALER", "off"),
    ("LARP_UPSCALER_SCALE", "native"),
    ("LARP_FRAME_GENERATION", "off"),
    ("LARP_FSR_VERSION", "default"),
    ("LARP_FSR_FG_VERSION", "default"),
    ("LARP_FSR_FG_PROXY", "0"),
    ("LARP_FG_ASYNC", "0"),
    ("LARP_HDR", "0"),
    ("LARP_MFG_UNLOCKER", "0"),
    ("LARP_WARM_MANIFEST", "0"),
];

/// The `NAME=value` lines of the extra variables, comments and malformed
/// lines left out.
pub fn extra_vars(text: &str) -> Vec<(String, String)> {
    text.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .filter_map(|l| {
            let (k, v) = l.split_once('=')?;
            let k = k.trim();
            let ok = !k.is_empty() && k.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
            ok.then(|| (k.to_owned(), v.trim().to_owned()))
        })
        .collect()
}

/// A path as typed or pasted: quotes, a BOM and a trailing separator off.
pub fn clean_path(text: &str) -> Option<String> {
    let t = text
        .trim()
        .trim_start_matches('\u{feff}')
        .trim()
        .trim_matches('"')
        .trim();
    let t = t.trim_end_matches(['\\', '/']);
    (!t.is_empty()).then(|| t.to_owned())
}

/// Where the launcher's runtime folder and `larp.exe` are.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Layout {
    /// The `Larp\` folder: `bin\`, `cache\`, `data\`, `logs\`.
    pub root: PathBuf,
    pub larp_exe: PathBuf,
}

impl Layout {
    /// From the launcher's own folder: beside `bin\larp.exe` (the package's
    /// root), or in `bin\` beside `larp.exe` itself.
    pub fn find(exe_dir: &Path, exists: impl Fn(&Path) -> bool) -> Self {
        let in_bin = exe_dir.join("bin").join("larp.exe");
        if exists(&in_bin) {
            return Self {
                root: exe_dir.to_owned(),
                larp_exe: in_bin,
            };
        }
        let beside = exe_dir.join("larp.exe");
        if exists(&beside) {
            let named_bin = exe_dir
                .file_name()
                .is_some_and(|n| n.eq_ignore_ascii_case("bin"));
            let root = match exe_dir.parent() {
                Some(parent) if named_bin => parent.to_owned(),
                _ => exe_dir.to_owned(),
            };
            return Self {
                root,
                larp_exe: beside,
            };
        }
        Self {
            root: exe_dir.to_owned(),
            larp_exe: in_bin,
        }
    }

    pub fn settings_file(&self) -> PathBuf {
        self.root.join("launcher.ini")
    }

    /// The batch launchers' `game-dir.txt`, read at the first start and
    /// written again so they keep working beside this one.
    pub fn game_dir_file(&self) -> PathBuf {
        self.root.join("game-dir.txt")
    }

    pub fn logs(&self) -> PathBuf {
        self.root.join("logs")
    }

    pub fn cache(&self) -> PathBuf {
        self.root.join("cache")
    }

    pub fn data(&self) -> PathBuf {
        self.root.join("data")
    }
}

/// Writes `bytes` to `path` whole or not at all: into `<name>.new` beside
/// it, flushed to the disk, then renamed over it, so a crash, a power cut or
/// a full disk mid-write leaves the old file, never half of the new one.
pub fn write_replacing(path: &Path, bytes: impl AsRef<[u8]>) -> std::io::Result<()> {
    use std::io::Write as _;
    let mut name = path.file_name().map(OsString::from).unwrap_or_default();
    name.push(".new");
    let tmp = path.with_file_name(name);
    let written = std::fs::File::create(&tmp).and_then(|mut f| {
        f.write_all(bytes.as_ref())?;
        f.sync_all()
    });
    match written.and_then(|()| std::fs::rename(&tmp, path)) {
        Ok(()) => Ok(()),
        Err(e) => {
            let _ = std::fs::remove_file(&tmp);
            Err(e)
        }
    }
}

/// A folder a `LARP_*` variable names, as `larp.exe` takes it: the last one
/// in `env` (a value under Tools → Advanced wins), spaces and quotes off as
/// cmd keeps them, and a relative one in the Larp folder (the game runs from
/// there). `None` when it is not set.
pub fn env_path(env: &[(String, String)], name: &str, root: &Path) -> Option<PathBuf> {
    env.iter()
        .rev()
        .find(|(k, _)| k.eq_ignore_ascii_case(name))
        .map(|(_, v)| v.trim().trim_matches('"').trim())
        .filter(|v| !v.is_empty())
        .map(|v| root.join(v))
}

/// What reading `launcher.ini` at start found.
#[derive(Debug)]
pub enum IniRead {
    /// No file yet: a first start.
    Missing,
    Text(String),
    /// There, but not readable (held by another program, no rights): the
    /// launcher then must not write over it.
    Unreadable(std::io::Error),
}

/// Reads a settings file, waiting a moment for one another program holds
/// (an antivirus scan, a backup tool), and decoding it as Notepad may have
/// saved it ([`decode_text`]).
pub fn read_ini(path: &Path) -> IniRead {
    let mut tries = 0;
    loop {
        match std::fs::read(path) {
            Ok(bytes) => return IniRead::Text(decode_text(&bytes)),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return IniRead::Missing,
            Err(e) if tries >= 4 => return IniRead::Unreadable(e),
            Err(_) => {
                tries += 1;
                std::thread::sleep(std::time::Duration::from_millis(100));
            }
        }
    }
}

/// Text in any form Notepad saves: UTF-8 (with or without its mark),
/// UTF-16 with its mark, or else the Western code page (Windows-1252), so a
/// path with an accent saved as "ANSI" still reads.
pub fn decode_text(bytes: &[u8]) -> String {
    let utf16 = |rest: &[u8], le: bool| {
        let units = rest.chunks_exact(2).map(|c| {
            if le {
                u16::from_le_bytes([c[0], c[1]])
            } else {
                u16::from_be_bytes([c[0], c[1]])
            }
        });
        char::decode_utf16(units)
            .map(|c| c.unwrap_or(char::REPLACEMENT_CHARACTER))
            .collect()
    };
    if let Some(rest) = bytes.strip_prefix(&[0xFF, 0xFE]) {
        return utf16(rest, true);
    }
    if let Some(rest) = bytes.strip_prefix(&[0xFE, 0xFF]) {
        return utf16(rest, false);
    }
    // Notepad's UTF-8 mark is not part of the first line.
    let bytes = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(bytes);
    match std::str::from_utf8(bytes) {
        Ok(text) => text.to_owned(),
        Err(_) => bytes.iter().map(|&b| windows_1252(b)).collect(),
    }
}

/// A byte of Windows-1252 as a character: Latin-1, but for 0x80-0x9F.
fn windows_1252(b: u8) -> char {
    const HIGH: [char; 32] = [
        '€', '\u{81}', '‚', 'ƒ', '„', '…', '†', '‡', 'ˆ', '‰', 'Š', '‹', 'Œ', '\u{8d}', 'Ž',
        '\u{8f}', '\u{90}', '‘', '’', '“', '”', '•', '–', '—', '˜', '™', 'š', '›', 'œ', '\u{9d}',
        'ž', 'Ÿ',
    ];
    match b {
        0x80..=0x9F => HIGH[usize::from(b - 0x80)],
        _ => char::from(b),
    }
}

/// `launcher.ini` written on threads of its own, so a click never waits on
/// the disk: the newest text is the one that lands, and the writes never
/// overlap. [`IniWrites::now`] writes at once, after any write going.
#[derive(Clone, Default)]
pub struct IniWrites {
    one_at_a_time: std::sync::Arc<std::sync::Mutex<()>>,
    newest: std::sync::Arc<std::sync::atomic::AtomicU64>,
    done: std::sync::Arc<std::sync::Mutex<Option<(u64, Result<(), String>)>>>,
}

impl IniWrites {
    /// Starts writing `files` (each path with its text, in order) and
    /// returns its number; `wake` is called once it is done.
    pub fn send(&self, files: Vec<(PathBuf, String)>, wake: impl Fn() + Send + 'static) -> u64 {
        let number = self
            .newest
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst)
            + 1;
        let me = self.clone();
        let theirs = files.clone();
        let spawned = std::thread::Builder::new()
            .name("launcher-ini".into())
            .spawn(move || {
                me.write_if_newest(number, &theirs);
                wake();
            });
        if spawned.is_err() {
            // No thread to be had: written here, as before.
            self.write_if_newest(number, &files);
        }
        number
    }

    fn write_if_newest(&self, number: u64, files: &[(PathBuf, String)]) {
        let _turn = self.one_at_a_time.lock().unwrap_or_else(|e| e.into_inner());
        // A newer text came while this one waited: that one is written.
        if self.newest.load(std::sync::atomic::Ordering::SeqCst) != number {
            return;
        }
        let result = write_files(files);
        *self.done.lock().unwrap_or_else(|e| e.into_inner()) = Some((number, result));
    }

    /// Writes `files` now, after any write going; a write still waiting
    /// is dropped, as this text is newer.
    pub fn now(&self, files: &[(PathBuf, String)]) -> Result<(), String> {
        self.newest
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let _turn = self.one_at_a_time.lock().unwrap_or_else(|e| e.into_inner());
        write_files(files)
    }

    /// The result of the newest write sent, once it is done.
    pub fn take_done(&self) -> Option<(u64, Result<(), String>)> {
        self.done.lock().ok()?.take()
    }
}

/// The first file is the one that counts; the rest (`game-dir.txt`) are
/// written as well as they can be.
fn write_files(files: &[(PathBuf, String)]) -> Result<(), String> {
    let Some(((path, text), rest)) = files.split_first() else {
        return Ok(());
    };
    for (path, text) in rest {
        let _ = write_replacing(path, text);
    }
    write_replacing(path, text).map_err(|e| {
        let name = path
            .file_name()
            .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
        format!("{name} could not be saved: {e}")
    })
}

/// `yyyymmdd-hhmmss` for seconds since 1970 (UTC), for log names.
pub fn stamp(unix_secs: u64) -> String {
    let days = (unix_secs / 86_400) as i64;
    let rem = unix_secs % 86_400;
    // Howard Hinnant's civil_from_days.
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!(
        "{y:04}{m:02}{d:02}-{:02}{:02}{:02}",
        rem / 3600,
        rem / 60 % 60,
        rem % 60
    )
}

/// The seconds since 1970 (UTC) a `yyyymmdd-hhmmss` [`stamp`] stands for.
pub fn unstamp(stamp: &str) -> Option<u64> {
    let b = stamp.as_bytes();
    if b.len() != 15 || b[8] != b'-' || !b.iter().enumerate().all(|(i, c)| i == 8 || c.is_ascii_digit()) {
        return None;
    }
    let digits = |r: std::ops::Range<usize>| stamp.get(r)?.parse::<i64>().ok();
    let (y, m, d) = (digits(0..4)?, digits(4..6)?, digits(6..8)?);
    let (hh, mm, ss) = (digits(9..11)?, digits(11..13)?, digits(13..15)?);
    if !(1..=12).contains(&m) || !(1..=31).contains(&d) || hh > 23 || mm > 59 || ss > 60 {
        return None;
    }
    // Howard Hinnant's days_from_civil, the inverse of `stamp`.
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    u64::try_from(days * 86_400 + hh * 3600 + mm * 60 + ss).ok()
}

#[cfg(test)]
mod tests {
    #[test]
    fn unstamp_reads_back_what_stamp_writes() {
        for secs in [0, 951_782_400, 1_796_774_399, 4_102_444_799] {
            assert_eq!(super::unstamp(&super::stamp(secs)), Some(secs));
        }
        for bad in ["", "20261211-20150", "20261211 201503", "2026121a-201503", "20261311-201503", "+0261211-201503"] {
            assert_eq!(super::unstamp(bad), None, "{bad}");
        }
    }

    #[test]
    fn write_replacing_swaps_the_whole_file_and_leaves_no_new_file() {
        let dir = std::env::temp_dir().join(format!("larp-write-replacing-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("launcher.ini");
        write_replacing(&path, "a=1\r\n").unwrap();
        write_replacing(&path, "b=2\r\n").unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "b=2\r\n");
        assert!(!dir.join("launcher.ini.new").exists());
        // A folder in the way: the error comes back, the old file stays.
        std::fs::create_dir_all(dir.join("x.ini")).unwrap();
        assert!(write_replacing(&dir.join("x.ini"), "c=3").is_err());
        assert!(!dir.join("x.ini.new").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    use super::*;

    fn layout() -> Layout {
        Layout {
            root: PathBuf::from("C:\\Larp"),
            larp_exe: PathBuf::from("C:\\Larp\\bin\\larp.exe"),
        }
    }

    fn get<'a>(env: &'a [(String, String)], k: &str) -> Option<&'a str> {
        env.iter().find(|(n, _)| n == k).map(|(_, v)| v.as_str())
    }

    #[test]
    fn a_backup_put_back_keeps_the_play_time_and_runs_of_now() {
        // What a backup taken a week ago holds: older choices, older records.
        let then = Settings {
            frame_rate: "60".into(),
            upscaler: "fsr".into(),
            play_seconds: 3_600,
            sessions: 2,
            whats_new_seen: "2026-12-08.1".into(),
            ..Settings::default()
        };
        let now = Settings {
            frame_rate: "uncap".into(),
            upscaler: "dlss".into(),
            play_seconds: 90_000,
            sessions: 31,
            last_played: 1_796_774_399,
            tally: crate::playstats::Tally { since: 1_796_000_000, longest: 9_000, counted: 31, ..Default::default() },
            runs: vec![kept_run(31, 120.0)],
            costs: crate::costs::Learned::parse_line("upscaler|dlss|fsr|2|0.100000|0.050000|1796774399")
                .into_iter()
                .collect(),
            whats_new_seen: "2026-12-15.5".into(),
            window: "120,80,1180,780".into(),
            ..Settings::default()
        };
        assert_eq!(now.costs.len(), 1);
        let mut back = Settings::parse(&then.to_ini());
        back.keep_records_of(&now);
        // The choices are the backup's...
        assert_eq!(back.frame_rate, "60");
        assert_eq!(back.upscaler, "fsr");
        // ...and nothing played, run, learned or seen since is lost.
        assert_eq!(back.play_seconds, 90_000);
        assert_eq!(back.sessions, 31);
        assert_eq!(back.last_played, now.last_played);
        assert_eq!(back.tally, now.tally);
        assert_eq!(back.runs, now.runs);
        assert_eq!(back.costs, now.costs);
        assert_eq!(back.whats_new_seen, "2026-12-15.5");
        assert_eq!(back.window, now.window);
        // Written out and read again (the next start), it is the same.
        assert_eq!(Settings::parse(&back.to_ini()), back);
    }

    #[test]
    fn settings_survive_a_round_trip_through_the_file() {
        let s = Settings {
            game_dir: "D:\\Games\\Город".into(),
            console: "series-x".into(),
            controls: "playstation".into(),
            frame_rate: "uncap".into(),
            upscaler: "fsr".into(),
            frame_generation: "2x".into(),
            hdr: true,
            skip_intro: false,
            extra_env: "LARP_FOO=1\nLARP_BAR=two words".into(),
            play_seconds: 7_380,
            sessions: 4,
            last_played: 1_796_774_399,
            window: "120,80,1180,780".into(),
            update_channel: "beta".into(),
            mods_checked: 1_796_770_000,
            ..Settings::default()
        };
        assert_eq!(Settings::parse(&s.to_ini()), s);
        assert!(!Settings::default().to_ini().contains("mods_checked"));
        // Stable is the default and is not written; anything unknown is stable.
        assert!(!Settings::default().to_ini().contains("update_channel"));
        assert_eq!(Settings::parse("update_channel=nightly\n").update_channel, "stable");
        assert_eq!(s.window_rect(), Some([120.0, 80.0, 1180.0, 780.0]));
        assert_eq!(Settings::parse(""), Settings::default());
        // The AMD FSR card shows on another card only while one of its choices is set.
        assert!(!Settings::default().amd_fsr_set());
        for set in [
            Settings { fsr_version: "3.1".into(), ..Settings::default() },
            Settings { fsr_fg_version: "default".into(), ..Settings::default() },
            Settings { fsr_fg_pacing: "1".into(), ..Settings::default() },
            Settings { fg_async: "0".into(), ..Settings::default() },
        ] {
            assert!(set.amd_fsr_set());
        }
    }

    #[test]
    fn a_window_place_that_could_not_be_a_window_is_dropped() {
        for bad in ["1,2,3", "0,0,100,100", "0,0,1200,800,9", "a,b,c,d", "0,0,inf,800"] {
            let s = Settings::parse(&format!("window={bad}\n"));
            assert_eq!(s.window, "", "{bad}");
            assert_eq!(s.window_rect(), None, "{bad}");
        }
        let s = Settings::parse("window=-1600, 40, 1280, 800\n");
        assert_eq!(s.window_rect(), Some([-1600.0, 40.0, 1280.0, 800.0]));
    }

    #[test]
    fn values_the_launcher_does_not_offer_are_skipped() {
        let s =
            Settings::parse("console=xbox-one\nframe_rate=59\nhdr=maybe\nupscaler=fsr\nnonsense\n");
        assert_eq!(s.console, "");
        assert_eq!(s.frame_rate, "");
        assert!(!s.hdr);
        assert_eq!(s.upscaler, "fsr");
    }

    #[test]
    fn game_decides_sets_no_variable() {
        let env = Settings::default().environment(&layout());
        for k in [
            "LARP_FRAME_RATE",
            "LARP_UPSCALER",
            "LARP_CONTROLS",
            "LARP_PROMPTS",
            "LARP_RESOLUTION",
            "LARP_DISPLAY_MODE",
            "LARP_LANGUAGE",
            "LARP_HDR",
        ] {
            assert_eq!(get(&env, k), None, "{k} was set");
        }
        let cache = layout().root.join("cache");
        assert_eq!(
            get(&env, "LARP_CACHE_DIR"),
            Some(cache.to_string_lossy().as_ref())
        );
        assert_eq!(get(&env, "LARP_SKIP_INTRO"), Some("1"));
        assert_eq!(get(&env, "LARP_PRELOAD_THREADS"), Some("high"));
    }

    /// Everything a player can change, away from its default.
    fn all_changed() -> Settings {
        Settings {
            game_dir: "D:\\Games\\Vice".into(),
            console: "series-s".into(),
            controls: "kbm".into(),
            direct_mouse: false,
            display_mode: "windowed".into(),
            resolution: "5120x1440".into(),
            frame_rate: "uncap".into(),
            upscaler: "fsr".into(),
            upscaler_scale: "performance".into(),
            frame_generation: "4x".into(),
            frame_generator: "mvfg".into(),
            fsr_version: "3.1".into(),
            fsr_fg_version: "3.1".into(),
            fsr_fg_pacing: "1".into(),
            fg_async: "1".into(),
            compile_threads: "low".into(),
            language: "de".into(),
            skip_intro: false,
            hdr: true,
            no_tearing: true,
            even_pacing: true,
            mod_menu: true,
            frametimes_csv: true,
            card_times: true,
            potato: true,
            power_plan: "high".into(),
            phone_map: true,
            extra_env: "LARP_TEXTURE_DETAIL=2\nLARP_NO_MODS=0\nLARP_FRAME_GENERATION=6x".into(),
            ..Settings::default()
        }
    }

    #[test]
    fn safe_mode_passes_every_mod_off_and_plain_graphics_and_no_extra_lines() {
        let s = all_changed();
        let before = s.clone();
        let env = s.safe_environment(&layout());
        let dir = |p: &str| layout().root.join(p).to_string_lossy().into_owned();
        let bin = |p: &str| layout().root.join("bin").join(p).to_string_lossy().into_owned();
        let game = Path::new("D:\\Games\\Vice").join(GAME_EXE);
        let game_dir = game.parent().unwrap().to_string_lossy().into_owned();
        let want: Vec<(String, String)> = [
            ("LARP_CACHE_DIR", dir("cache")),
            ("LARP_DATA_DIR", dir("data")),
            ("LARP_DLSS_PATH", bin("dlss")),
            ("LARP_FSR_PATH", bin("fsr")),
            ("LARP_SHADER_REPLACE", bin("shader-replace")),
            ("LARP_CONTROLS_INI", dir("controls.ini")),
            // The player's own: how he plays, not how it looks.
            ("LARP_SKIP_INTRO", "0".into()),
            ("NO_COLOR", "1".into()),
            // The rows of the F10 menu's files as variables: nothing is
            // written there.
            ("LARP_LANGUAGE", "de".into()),
            // The launcher's default, not the player's windowed.
            ("LARP_DISPLAY_MODE", "borderless".into()),
            ("LARP_PRELOAD_THREADS", "low".into()),
            ("LARP_GAME_DIR", game_dir),
            // Every mod out, as the Mod Menu switch turned off does it.
            ("LARP_GG", "off".into()),
            ("LARP_NO_MODS", "1".into()),
            ("LARP_CONTROLS", "mnk".into()),
            ("LARP_PROMPTS", "keys".into()),
            ("LARP_MOUSE_CAMERA", "stick".into()),
            ("LARP_KEYBOARD_DRIVING", "1".into()),
            ("LARP_VEHICLE_AUTO_CENTER", "0".into()),
            // In place of what F10 would decide.
            ("LARP_FRAME_RATE", "60".into()),
            ("LARP_UPSCALER", "off".into()),
            ("LARP_UPSCALER_SCALE", "native".into()),
            ("LARP_FRAME_GENERATION", "off".into()),
            ("LARP_FSR_VERSION", "default".into()),
            ("LARP_FSR_FG_VERSION", "default".into()),
            ("LARP_FSR_FG_PROXY", "0".into()),
            ("LARP_FG_ASYNC", "0".into()),
            ("LARP_HDR", "0".into()),
            ("LARP_MFG_UNLOCKER", "0".into()),
            // The normal start's shader list is left alone.
            ("LARP_WARM_MANIFEST", "0".into()),
        ]
        .into_iter()
        .map(|(k, v)| (k.to_owned(), v))
        .collect();
        assert_eq!(env, want);
        // Nothing of the player's own graphics, diagnostics or extra lines.
        for k in [
            "LARP_RESOLUTION",
            "LARP_FRAME_GENERATOR",
            "LARP_TEXTURE_DETAIL",
            "LARP_NO_TEARING",
            "LARP_EVEN_PACING",
            "LARP_FRAMETIMES",
            "LARP_CARD_TIMES",
        ] {
            assert_eq!(get(&env, k), None, "{k}");
        }
        // Each variable once.
        for (k, _) in &env {
            assert_eq!(env.iter().filter(|(n, _)| n == k).count(), 1, "{k}");
        }
        // The console is the player's; his settings are left as they were.
        let exe = Path::new("D:\\G\\game_scarlett_master.exe");
        assert_eq!(s.safe_mode().run_args(exe)[3..], ["--console", "series-s", "--lang", "de"].map(OsString::from));
        assert_eq!(s, before);
        assert_eq!(get(&s.environment(&layout()), "LARP_FRAME_GENERATION"), Some("6x"));
        assert_eq!(get(&s.environment(&layout()), "LARP_NO_MODS"), Some("0"));
        let safe = s.safe_mode();
        assert!(!safe.mod_menu && !safe.card_times && !safe.potato && !safe.phone_map);
        assert_eq!((safe.power_plan.as_str(), safe.extra_env.as_str()), ("keep", ""));
    }

    #[test]
    fn safe_mode_from_the_defaults_differs_only_by_its_own_values() {
        // A plain start that passes its rows as variables too.
        let plain = Settings { live_as_env: true, ..Settings::default() }.environment(&layout());
        let safe = Settings::default().safe_environment(&layout());
        let added: Vec<(&str, &str)> = safe
            .iter()
            .filter(|kv| !plain.contains(kv))
            .map(|(k, v)| (k.as_str(), v.as_str()))
            .collect();
        let mut want = vec![("LARP_GG", "off"), ("LARP_NO_MODS", "1")];
        want.extend_from_slice(SAFE_VALUES);
        assert_eq!(added, want);
        assert!(plain.iter().all(|kv| safe.contains(kv)), "nothing of a plain start is dropped");
    }

    #[test]
    fn safe_values_are_the_launchers_own_choices_and_documented_variables() {
        let docs = include_str!("../../../docs/environment-variables.md");
        for (k, _) in SAFE_VALUES {
            assert!(docs.contains(&format!("| `{k}` |")), "{k} is not a documented variable");
        }
        let value = |k: &str| SAFE_VALUES.iter().find(|(n, _)| *n == k).map(|(_, v)| *v).unwrap();
        let offered = |list: &[Choice], v: &str| list.iter().any(|(c, _)| *c == v);
        assert!(offered(FRAME_RATES, value("LARP_FRAME_RATE")));
        assert!(offered(UPSCALERS, value("LARP_UPSCALER")));
        assert!(offered(UPSCALER_SCALES, value("LARP_UPSCALER_SCALE")));
        assert!(offered(FRAME_GENERATIONS, value("LARP_FRAME_GENERATION")));
        assert!(offered(FSR_VERSIONS, value("LARP_FSR_VERSION")));
        assert!(offered(FSR_FG_VERSIONS, value("LARP_FSR_FG_VERSION")));
        assert!(offered(FSR_SWITCHES, value("LARP_FSR_FG_PROXY")));
        assert!(offered(FSR_SWITCHES, value("LARP_FG_ASYNC")));
        assert_eq!((value("LARP_FRAME_RATE"), value("LARP_FRAME_GENERATION")), ("60", "off"));
        assert_eq!((value("LARP_UPSCALER"), value("LARP_HDR")), ("off", "0"));
    }

    /// The safe values name another build of the shader list larp keeps
    /// (its warm manifest counts the upscaler and frame generation), and the
    /// list is one file: a safe start wrote over the normal one, and the next
    /// normal Play prepared every shader again. larp's own Safe Mode leaves
    /// it alone the same way.
    #[test]
    fn a_safe_start_leaves_the_shader_list_of_a_normal_start_alone() {
        let safe = Settings::default().safe_environment(&layout());
        assert_eq!(get(&safe, "LARP_WARM_MANIFEST"), Some("0"));
        assert_eq!(get(&Settings::default().environment(&layout()), "LARP_WARM_MANIFEST"), None);
        let larp = include_str!("../../larp/src/safe_mode.rs");
        assert!(larp.contains("const WARM_MANIFEST_VAR: &str = \"LARP_WARM_MANIFEST\";"));
    }

    #[test]
    fn controls_set_what_the_batch_launchers_set() {
        let kbm = Settings {
            controls: "kbm".into(),
            ..Settings::default()
        }
        .environment(&layout());
        assert_eq!(get(&kbm, "LARP_CONTROLS"), Some("mnk"));
        assert_eq!(get(&kbm, "LARP_PROMPTS"), Some("keys"));
        assert_eq!(get(&kbm, "LARP_MOUSE_CAMERA"), Some("direct"));
        assert_eq!(get(&kbm, "LARP_KEYBOARD_DRIVING"), Some("1"));
        assert_eq!(get(&kbm, "LARP_VEHICLE_AUTO_CENTER"), Some("0"));
        let ps = Settings {
            controls: "playstation".into(),
            ..Settings::default()
        }
        .environment(&layout());
        assert_eq!(get(&ps, "LARP_CONTROLS"), Some("pad"));
        assert_eq!(get(&ps, "LARP_PROMPTS"), Some("playstation"));
        assert_eq!(get(&ps, "LARP_DS_TRIGGERS"), Some("1"));
        assert_eq!(get(&ps, "LARP_MOUSE_CAMERA"), None);
        // Off says off: left unset, the game's own `auto` turned them on.
        let off = Settings { controls: "playstation".into(), adaptive_triggers: false, ..Settings::default() }
            .environment(&layout());
        assert_eq!(get(&off, "LARP_DS_TRIGGERS"), Some("0"));
    }

    #[test]
    fn extra_variables_win_and_bad_lines_are_dropped() {
        let s = Settings {
            frame_rate: "120".into(),
            extra_env:
                "# a comment\nLARP_FRAME_RATE=144\nnot a var\nBAD-NAME=1\n=empty\nLARP_X = y "
                    .into(),
            ..Settings::default()
        };
        let env = s.environment(&layout());
        assert_eq!(get(&env, "LARP_FRAME_RATE"), Some("144"));
        assert_eq!(
            env.iter().filter(|(k, _)| k == "LARP_FRAME_RATE").count(),
            1
        );
        assert_eq!(get(&env, "LARP_X"), Some("y"));
        assert_eq!(get(&env, "BAD-NAME"), None);
    }

    #[test]
    fn the_game_folder_reaches_larp_tools() {
        let unset = Settings::default().environment(&layout());
        assert_eq!(get(&unset, "LARP_GAME_DIR"), None);
        let dir = Path::new("Games").join("GTA");
        for picked in [dir.clone(), dir.join(GAME_EXE)] {
            let s = Settings {
                game_dir: picked.to_string_lossy().into_owned(),
                ..Settings::default()
            };
            let env = s.environment(&layout());
            assert_eq!(get(&env, "LARP_GAME_DIR"), Some(dir.to_string_lossy().as_ref()));
        }
    }

    #[test]
    fn run_args_name_the_console_only_when_one_is_chosen() {
        let exe = Path::new("D:\\G\\game_scarlett_master.exe");
        let auto = Settings::default().run_args(exe);
        assert_eq!(
            auto,
            ["run", "D:\\G\\game_scarlett_master.exe", "--execute"].map(OsString::from)
        );
        // Written into the F10 menu's file instead; the argument, which fixes
        // the F10 row, only where that could not be done.
        let mut x = Settings {
            console: "series-x".into(),
            ..Settings::default()
        };
        assert_eq!(x.run_args(exe), auto);
        x.live_as_env = true;
        assert_eq!(x.run_args(exe)[3..], ["--console", "series-x"].map(OsString::from));
        // The language fixes nothing either way.
        let ar = Settings { language: "ar".into(), ..Settings::default() };
        assert_eq!(ar.run_args(exe)[3..], ["--lang", "ar"].map(OsString::from));
    }

    #[test]
    fn the_game_folder_or_its_executable_is_accepted() {
        let s = |d: &str| Settings {
            game_dir: d.into(),
            ..Settings::default()
        };
        assert_eq!(
            s("  \"D:\\Games\\GTA\\\"  ").game_exe(),
            Some(PathBuf::from("D:\\Games\\GTA").join(GAME_EXE))
        );
        assert_eq!(
            s("D:\\Games\\GTA\\game_scarlett_master.exe").game_exe(),
            Some(PathBuf::from("D:\\Games\\GTA\\game_scarlett_master.exe"))
        );
        assert_eq!(s("\u{feff}  ").game_exe(), None);
    }

    #[test]
    fn mod_menu_is_on_by_default_and_only_speaks_up_to_turn_off() {
        // Default (on): no variables, the runtime's own defaults stand.
        let on = Settings::default().environment(&layout());
        assert_eq!(get(&on, "LARP_GG"), None);
        assert_eq!(get(&on, "LARP_NO_MODS"), None);
        // Off: the menu is left out and the mods folders are not loaded.
        let off = Settings {
            mod_menu: false,
            ..Settings::default()
        }
        .environment(&layout());
        assert_eq!(get(&off, "LARP_GG"), Some("off"));
        assert_eq!(get(&off, "LARP_NO_MODS"), Some("1"));
        // It survives the file round-trip.
        let s = Settings {
            mod_menu: false,
            ..Settings::default()
        };
        assert!(!Settings::parse(&s.to_ini()).mod_menu);
    }

    #[test]
    fn the_frame_time_csv_is_off_by_default_and_the_last_report_is_kept() {
        let off = Settings::default().environment(&layout());
        assert_eq!(get(&off, "LARP_FRAMETIMES"), None);
        let s = Settings {
            frametimes_csv: true,
            last_report: "125.7 fps average · 99th percentile 11.40 ms · 1% low 84.1 fps".into(),
            ..Settings::default()
        };
        assert_eq!(get(&s.environment(&layout()), "LARP_FRAMETIMES"), Some("1"));
        let back = Settings::parse(&s.to_ini());
        assert!(back.frametimes_csv);
        assert_eq!(back.last_report, s.last_report);
        // No report yet: no line for it.
        assert!(!Settings::default().to_ini().contains("last_report"));
    }

    fn kept_run(number: u32, average: f64) -> crate::runs::Run {
        crate::runs::Run {
            number,
            ended: 1_796_000_000 + u64::from(number),
            seconds: 600,
            build: None,
            report: crate::run::FrameReport {
                average_fps: average,
                p99_ms: 9.5,
                low1_fps: 70.25,
                on_screen_fps: Some(2.0 * average),
                compiled: Some(12),
                card_busy: Some(88.0),
                card_at_limit: Some(41.0),
                card_memory: None,
            },
            switches: vec![("submit_ahead".into(), "on".into()), ("frame_rate".into(), "uncap".into())],
        }
    }

    #[test]
    fn the_runs_survive_the_file_and_only_the_newest_eight_are_kept() {
        let s = Settings {
            last_report: "125.7 fps average · 99th percentile 11.40 ms · 1% low 84.1 fps".into(),
            runs: (1..=3).map(|n| kept_run(n, 100.0 + f64::from(n) / 10.0)).collect(),
            ..Settings::default()
        };
        let text = s.to_ini();
        assert!(text.contains("\n[runs]\nrun=n=1|"), "{text}");
        assert_eq!(Settings::parse(&text), s);
        // No runs: no section.
        assert!(!Settings::default().to_ini().contains("[runs]"));
        // A file edited to hold more keeps the newest; a broken line is skipped.
        let mut text = String::new();
        for n in 1..=10 {
            text.push_str(&format!("run={}\n", kept_run(n, 60.0).to_line()));
        }
        text.push_str("run=fps=1|garbled\nrun=\n");
        let back = Settings::parse(&text);
        let numbers: Vec<u32> = back.runs.iter().map(|r| r.number).collect();
        assert_eq!(numbers, [3, 4, 5, 6, 7, 8, 9, 10]);
    }

    #[test]
    fn an_older_file_with_only_the_last_report_keeps_it_as_a_run() {
        let old = "[launcher]\ngame_dir=D:\\G\n[stats]\nsessions=7\nlast_played=1796774399\n\
                   last_report=125.7 fps average · 99th percentile 11.40 ms · 1% low 84.1 fps · about 251 fps on screen · card busy 82%\n";
        let s = Settings::parse(old);
        assert_eq!(s.last_report, "125.7 fps average · 99th percentile 11.40 ms · 1% low 84.1 fps · about 251 fps on screen · card busy 82%");
        assert_eq!(s.runs.len(), 1);
        let run = &s.runs[0];
        assert_eq!((run.number, run.ended, run.seconds), (7, 1_796_774_399, 0));
        assert_eq!(
            (run.report.average_fps, run.report.p99_ms, run.report.low1_fps, run.report.on_screen_fps, run.report.card_busy),
            (125.7, 11.4, 84.1, Some(251.0), Some(82.0))
        );
        assert!(run.switches.is_empty());
        // Written again, it stays the one run.
        assert_eq!(Settings::parse(&s.to_ini()).runs, s.runs);
        // A last report that is not the launcher's line still loads and shows as it is.
        let odd = Settings::parse("last_report=something else\n");
        assert_eq!((odd.last_report.as_str(), odd.runs.len()), ("something else", 0));
    }

    #[test]
    fn old_graphics_card_is_off_by_default_and_lets_the_game_start_without_ray_tracing() {
        let on = Settings { old_card: true, ..Settings::default() };
        assert!(!Settings::default().old_card);
        assert_eq!(get(&Settings::default().environment(&layout()), "LARP_ALLOW_NO_RT"), None);
        assert_eq!(get(&on.environment(&layout()), "LARP_ALLOW_NO_RT"), Some("1"));
        assert!(Settings::parse(&on.to_ini()).old_card);
        assert!(!Settings::parse(&Settings::default().to_ini()).old_card);
        // Safe mode starts on that card too, and passes nothing on others.
        assert_eq!(get(&on.safe_environment(&layout()), "LARP_ALLOW_NO_RT"), Some("1"));
        assert_eq!(get(&Settings::default().safe_environment(&layout()), "LARP_ALLOW_NO_RT"), None);
    }

    #[test]
    fn card_times_are_off_by_default_and_set_the_runtime_switch_when_on() {
        assert_eq!(get(&Settings::default().environment(&layout()), "LARP_CARD_TIMES"), None);
        let s = Settings {
            card_times: true,
            ..Settings::default()
        };
        assert_eq!(get(&s.environment(&layout()), "LARP_CARD_TIMES"), Some("1"));
        assert!(Settings::parse(&s.to_ini()).card_times);
        assert!(!Settings::parse(&Settings::default().to_ini()).card_times);
    }

    #[test]
    fn a_pc_test_is_kept_under_stats_and_none_writes_nothing() {
        assert!(!Settings::default().to_ini().contains("pc_test"));
        let line = "running|launched=1796774399|card_times=0|key=F9|chord=1|menu=1|shaders=Not checked.|sw.frame_rate=120";
        let s = Settings {
            pc_test: line.into(),
            ..Settings::default()
        };
        let ini = s.to_ini();
        let stats = ini.split("[stats]").nth(1).unwrap_or_default();
        assert!(stats.contains(&format!("\npc_test={line}\n")), "{ini}");
        let back = Settings::parse(&ini);
        assert_eq!(back.pc_test, line);
        assert!(back.unknown.is_empty(), "a key of its own, not kept as unknown");
        // Written on one line, whatever it held.
        let s = Settings {
            pc_test: "done|file=vicelarp-test-1.txt\r\n[launcher]\ngame_dir=X".into(),
            ..Settings::default()
        };
        let back = Settings::parse(&s.to_ini());
        assert_eq!(back.pc_test, "done|file=vicelarp-test-1.txt [launcher] game_dir=X");
        assert_eq!(back.game_dir, "");
    }

    #[test]
    fn fsr_choices_leave_f10_alone_by_default_and_set_the_runtime_switches() {
        let env = Settings::default().environment(&layout());
        for k in ["LARP_FSR_VERSION", "LARP_FSR_FG_VERSION", "LARP_FSR_FG_PROXY", "LARP_FG_ASYNC"] {
            assert_eq!(get(&env, k), None, "{k} was set");
        }
        let s = Settings {
            fsr_version: "3.1".into(),
            fsr_fg_version: "default".into(),
            fsr_fg_pacing: "1".into(),
            fg_async: "0".into(),
            frame_generation: "6x".into(),
            frame_generator: "ditto".into(),
            ..Settings::default()
        };
        // F10 changes each of them too: no variables, written into its files
        // (`crate::f10rows`).
        let env = s.environment(&layout());
        for k in ["LARP_FSR_VERSION", "LARP_FSR_FG_VERSION", "LARP_FSR_FG_PROXY", "LARP_FG_ASYNC", "LARP_FRAME_GENERATION"] {
            assert_eq!(get(&env, k), None, "{k} was set");
        }
        // Where those could not be written, as variables.
        let env = Settings { live_as_env: true, ..s.clone() }.environment(&layout());
        assert_eq!(get(&env, "LARP_FSR_VERSION"), Some("3.1"));
        // `default`: the runtime's newest, over a 3.1 kept in F10.
        assert_eq!(get(&env, "LARP_FSR_FG_VERSION"), Some("default"));
        assert_eq!(get(&env, "LARP_FSR_FG_PROXY"), Some("1"));
        assert_eq!(get(&env, "LARP_FG_ASYNC"), Some("0"));
        // The shader prep makes its cache for the version the run will have.
        assert_eq!(get(&s.prep_environment(&layout()), "LARP_FSR_FG_VERSION"), None);
        let pinned = Settings { fsr_fg_version: "3.1".into(), ..s.clone() };
        assert_eq!(get(&pinned.environment(&layout()), "LARP_FSR_FG_VERSION"), None);
        assert_eq!(get(&pinned.prep_environment(&layout()), "LARP_FSR_FG_VERSION"), Some("3.1"));
        assert_eq!(crate::f10rows::pick_for_var(&s, "LARP_FRAME_GENERATION").as_deref(), Some("6x"));
        assert_eq!(crate::f10rows::pick_for_var(&s, "LARP_FRAME_GENERATOR").as_deref(), Some("ditto"));
        assert_eq!(Settings::parse(&s.to_ini()), s);
        // A value the launcher does not offer is passed over.
        let odd = Settings::parse("[launcher]\nfsr_version=4.9\nfg_async=maybe\n");
        assert_eq!((odd.fsr_version.as_str(), odd.fg_async.as_str()), ("", ""));
    }

    #[test]
    fn save_backups_are_on_by_default_and_round_trip() {
        assert!(Settings::default().backup_saves);
        let s = Settings {
            backup_saves: false,
            ..Settings::default()
        };
        assert!(!Settings::parse(&s.to_ini()).backup_saves);
        assert!(Settings::parse(&Settings::default().to_ini()).backup_saves);
    }

    #[test]
    fn the_play_tally_is_kept_in_stats_and_read_back() {
        let mut s = Settings { play_seconds: 454_440, sessions: 23, last_played: 1_797_000_000, ..Settings::default() };
        s.tally = crate::playstats::Tally {
            since: 1_796_600_000,
            first_played: 1_793_000_000,
            longest: 13_260,
            counted: 23,
            days: vec![(20_795, 3_600), (20_797, 8_040)],
        };
        let text = s.to_ini();
        let stats = &text[text.find("[stats]").expect("a stats section")..];
        for key in ["tally_since=1796600000", "first_played=1793000000", "longest_session_s=13260", "counted_runs=23", "played_day=20795:3600", "played_day=20797:8040"] {
            assert!(stats.contains(key), "{key} in {stats}");
        }
        let back = Settings::parse(&text);
        assert_eq!(back.tally, s.tally);
        assert_eq!((back.play_seconds, back.sessions), (454_440, 23));
        // Every key is one this build knows: none is kept as unknown.
        assert!(back.unknown.is_empty(), "{:?}", back.unknown);
        for key in ["tally_since", "first_played", "longest_session_s", "counted_runs", "played_day"] {
            assert!(KNOWN_KEYS.contains(&key), "{key}");
        }
        // Never seeded: nothing written, and a fresh file reads as never seeded.
        let fresh = Settings::default().to_ini();
        assert!(!fresh.contains("tally_since") && !fresh.contains("played_day"));
        assert_eq!(Settings::parse(&fresh).tally, crate::playstats::Tally::default());
        // A first run not seen by the tally: no first_played line.
        let mut later = s.clone();
        later.tally.first_played = 0;
        assert!(!later.to_ini().contains("first_played"));
        assert_eq!(Settings::parse(&later.to_ini()).tally.first_played, 0);
        // Broken or too many day lines: the broken ones skipped, the newest
        // fourteen kept.
        let mut odd = String::from("[stats]\ntally_since=5\nplayed_day=oops\nplayed_day=20000:99999999\n");
        for d in 0..20 {
            odd.push_str(&format!("played_day={}:60\n", 20_000 + d));
        }
        let back = Settings::parse(&odd);
        assert_eq!(back.tally.days.len(), crate::playstats::DAYS_KEPT);
        assert_eq!(back.tally.days.last(), Some(&(20_019, 60)));
        assert!(back.unknown.is_empty());
    }

    #[test]
    fn the_mods_of_each_run_are_kept_with_the_runs() {
        let mut s = Settings::default();
        assert!(!s.to_ini().contains("mod_run="), "nothing to keep: no line");
        for n in 1..=(crate::modwatch::KEPT as u32 + 3) {
            crate::modwatch::keep(
                &mut s.mod_runs,
                crate::modwatch::ModRun {
                    number: n,
                    ended: 1_800_000_000 + u64::from(n),
                    seconds: 300,
                    crashed: n % 2 == 0,
                    mods: vec!["a.asi".into(), "B b.dll".into()],
                    kept: n == 5,
                },
            );
        }
        let text = s.to_ini();
        assert!(text.contains("[runs]\nmod_run=n=4|"), "{text}");
        assert!(text.contains("mod_run=n=5|ended=1800000005|secs=300|end=ok|mods=a.asi/B b.dll|kept=1\n"), "{text}");
        let back = Settings::parse(&text);
        assert_eq!(back.mod_runs, s.mod_runs);
        assert!(back.unknown.is_empty(), "{:?}", back.unknown);
        // A line this build cannot read is left out, not kept as unknown.
        let back = Settings::parse("[runs]\nmod_run=n=x|end=?\n");
        assert!(back.mod_runs.is_empty() && back.unknown.is_empty());
    }

    #[test]
    fn the_save_search_is_remembered_in_its_own_section() {
        assert!(!Settings::default().to_ini().contains("[saves]"), "nothing to keep: no section");
        let s = Settings {
            window: "120,80,1180,780".into(),
            saves_searched: 1_796_774_399,
            saves_searched_for: "C:\\Larp\\data".into(),
            saves_not_mine: vec!["E:\\Old\\data".into(), "F:\\Copy".into()],
            ..Settings::default()
        };
        let text = s.to_ini();
        assert!(
            text.contains("\n[saves]\nlast_search=1796774399\nlast_search_for=C:\\Larp\\data\nlast_search_found=\nnot_mine=E:\\Old\\data\nnot_mine=F:\\Copy\n"),
            "{text}"
        );
        assert_eq!(Settings::parse(&text), s);
        let found = Settings { saves_found: "D:\\Games\\Larp\\data".into(), ..s };
        assert_eq!(Settings::parse(&found.to_ini()), found);
    }

    #[test]
    fn a_skipped_update_is_kept() {
        assert!(Settings::default().update_skipped.is_empty());
        let s = Settings {
            update_skipped: "5e6f7a8b00000000000000000000000000000000".into(),
            ..Settings::default()
        };
        assert_eq!(Settings::parse(&s.to_ini()), s);
    }

    #[test]
    fn the_welcome_is_on_by_default_round_trips_and_is_not_passed_to_the_game() {
        assert!(Settings::default().welcome);
        // A file from before the switch: on.
        assert!(Settings::parse("[launcher]\nreduce_motion=0\n").welcome);
        let off = Settings {
            welcome: false,
            welcome_seen: "driver=0020000012340010 build=abc".into(),
            ..Settings::default()
        };
        let ini = off.to_ini();
        assert!(ini.contains("\nwelcome=0\n"), "{ini}");
        let launcher = ini.split("[stats]").next().unwrap_or_default();
        assert!(launcher.contains("welcome=0"));
        assert!(ini.contains("\nwelcome_seen=driver=0020000012340010 build=abc\n"), "{ini}");
        let back = Settings::parse(&ini);
        assert_eq!(back, off);
        assert!(!Settings::default().to_ini().contains("welcome_seen"), "nothing seen: no line");
        assert_eq!(off.environment(&layout()), Settings::default().environment(&layout()));
    }

    #[test]
    fn the_welcome_can_be_short_and_what_it_said_round_trips_bounded() {
        let short = Settings::parse("[launcher]\nwelcome=short\n");
        assert_eq!((short.welcome, short.welcome_short), (true, true));
        for (value, on) in [("full", true), ("FULL", true), ("1", true), ("0", false), ("off", false)] {
            let s = Settings::parse(&format!("[launcher]\nwelcome={value}\n"));
            assert_eq!((s.welcome, s.welcome_short), (on, false), "{value}");
        }
        let ini = short.to_ini();
        assert!(ini.contains("\nwelcome=short\n"), "{ini}");
        assert_eq!(Settings::parse(&ini), short);
        // A value it does not know leaves the default: the whole reel.
        let odd = Settings::parse("[launcher]\nwelcome=sometimes\n");
        assert_eq!((odd.welcome, odd.welcome_short), (true, false));
        // What the last starts said: kept in [stats], read back, bounded.
        assert!(!Settings::default().to_ini().contains("welcome_recent"), "nothing said: no line");
        let tips: Vec<String> = (0..40).map(|i| format!("tip-{i}")).collect();
        let s = Settings::parse(&format!("[stats]\nwelcome_recent=lines:a,b,BAD tips:{}\n", tips.join(",")));
        let recent = crate::welcome::Recent::parse(&s.welcome_recent);
        assert_eq!(recent.lines, ["a", "b"]);
        assert_eq!(recent.tips.len(), crate::welcome::TIPS_KEPT);
        let ini = s.to_ini();
        let stats = ini.split("[stats]").nth(1).unwrap_or_default();
        assert!(stats.contains("\nwelcome_recent=lines:a,b tips:tip-28,"), "{ini}");
        assert_eq!(Settings::parse(&ini), s);
        assert_eq!(s.environment(&layout()), Settings::default().environment(&layout()));
    }

    #[test]
    fn the_look_is_glass_by_default_round_trips_and_is_not_passed_to_the_game() {
        assert_eq!(Settings::default().look, Look::Glass);
        let ini = Settings::default().to_ini();
        assert!(ini.contains("\nlook=glass\n"), "{ini}");
        let s = Settings {
            look: Look::Classic,
            ..Settings::default()
        };
        let ini = s.to_ini();
        let launcher = ini.split("[stats]").next().unwrap_or_default();
        assert!(launcher.contains("\nlook=classic\n"), "{ini}");
        assert_eq!(Settings::parse(&ini).look, Look::Classic);
        assert!(!Settings::parse(&ini).unknown.iter().any(|l| l.starts_with("look")));
        // Any case; anything else (or none) keeps Glass.
        assert_eq!(Settings::parse("[launcher]\nlook= Classic \n").look, Look::Classic);
        assert_eq!(Settings::parse("[launcher]\nlook=neon\n").look, Look::Glass);
        assert_eq!(Settings::parse("[launcher]\n").look, Look::Glass);
        assert_eq!(Look::parse("GLASS"), Some(Look::Glass));
        assert_eq!(Look::parse(""), None);
        for look in Look::ALL {
            assert_eq!(Look::parse(look.key()), Some(look));
        }
        assert_eq!(
            s.environment(&layout()),
            Settings::default().environment(&layout())
        );
    }

    #[test]
    fn the_moving_background_is_on_by_default_round_trips_and_is_not_passed_to_the_game() {
        assert!(Settings::default().moving_background);
        let ini = Settings::default().to_ini();
        // Under [launcher], beside the look, as on or off.
        let launcher = ini.split("[stats]").next().unwrap_or_default();
        assert!(launcher.contains("\nlook=glass\nmoving_background=on\n"), "{ini}");
        let off = Settings {
            moving_background: false,
            ..Settings::default()
        };
        let ini = off.to_ini();
        assert!(ini.contains("\nmoving_background=off\n"), "{ini}");
        let back = Settings::parse(&ini);
        assert!(!back.moving_background);
        assert_eq!(back, off);
        assert!(!back.unknown.iter().any(|l| l.starts_with("moving_background")));
        assert!(Settings::parse(&Settings::default().to_ini()).moving_background);
        // As the other switches are read: on and off, 1 and 0, any case;
        // anything else (or none) keeps it on.
        for (text, want) in [("off", false), ("0", false), (" OFF ", false), ("on", true), ("1", true), ("maybe", true)] {
            let s = Settings::parse(&format!("[launcher]\nmoving_background={text}\n"));
            assert_eq!(s.moving_background, want, "{text}");
        }
        assert!(Settings::parse("[launcher]\n").moving_background);
        assert_eq!(
            off.environment(&layout()),
            Settings::default().environment(&layout())
        );
    }

    #[test]
    fn reduce_motion_is_off_by_default_round_trips_and_is_not_passed_to_the_game() {
        assert!(!Settings::default().reduce_motion);
        let s = Settings {
            reduce_motion: true,
            ..Settings::default()
        };
        let ini = s.to_ini();
        assert!(ini.contains("\nreduce_motion=1\n"), "{ini}");
        // Under [launcher], with the other launcher switches.
        let launcher = ini.split("[stats]").next().unwrap_or_default();
        assert!(launcher.contains("reduce_motion=1"));
        assert!(Settings::parse(&ini).reduce_motion);
        assert!(!Settings::parse(&Settings::default().to_ini()).reduce_motion);
        assert_eq!(
            s.environment(&layout()),
            Settings::default().environment(&layout())
        );
    }

    #[test]
    fn arabic_and_the_text_choice_round_trip_and_the_choice_is_no_variable() {
        use larp_core::i18n::Numerals;
        use larp_core::uifont::{self, Choice};

        let fresh = Settings::parse(&Settings::default().to_ini());
        assert_eq!(fresh.text, Choice::default());
        assert_eq!(fresh.language, "", "Windows' language and the F10 menu decide until one is picked");
        let s = Settings {
            language: "ar".into(),
            text: Choice {
                family: uifont::family("Readex Pro"),
                size: 130,
                numerals: Numerals::ArabicIndic,
                shadow: false,
            },
            ..Settings::default()
        };
        let ini = s.to_ini();
        let launcher = ini.split("[stats]").next().unwrap_or_default();
        for line in ["language=ar", "font=Readex Pro", "font_size=130", "numerals=arabic", "text_shadow=0"] {
            assert!(launcher.contains(&format!("\n{line}\n")), "{line} in {ini}");
        }
        assert_eq!(Settings::parse(&ini), s);
        // A family not in the library, or a size not offered, is not taken.
        let edited = ini.replace("font=Readex Pro", "font=Comic Sans MS").replace("font_size=130", "font_size=500");
        let read = Settings::parse(&edited);
        assert_eq!((read.text.family, read.text.size), (None, 100));
        // Neither is a variable: both go into the F10 menu's files, and the
        // language also by `--lang`.
        assert_eq!(s.environment(&layout()), Settings::default().environment(&layout()));
        assert_eq!(s.lang_args(), ["--lang", "ar"].map(OsString::from));
    }

    #[test]
    fn the_discord_status_round_trips_and_is_not_passed_to_the_game() {
        let d = Settings::default();
        assert!(!d.discord_status && d.discord_app_id.is_empty());
        let s = Settings {
            discord_status: true,
            discord_app_id: " 123456789012345678 ".into(),
            ..Settings::default()
        };
        let ini = s.to_ini();
        let launcher = ini.split("[stats]").next().unwrap_or_default();
        assert!(launcher.contains("\ndiscord_status=1\ndiscord_app_id=123456789012345678\n"), "{ini}");
        let back = Settings::parse(&ini);
        assert_eq!((back.discord_status, back.discord_app_id.as_str()), (true, "123456789012345678"));
        // A file from before the setting: off, with no ID.
        let old = Settings::parse("[launcher]\nreduce_motion=1\n");
        assert!(!old.discord_status && old.discord_app_id.is_empty());
        assert_eq!(s.environment(&layout()), d.environment(&layout()));
    }

    #[test]
    fn a_normal_start_past_safe_mode_is_for_that_start_only() {
        let s = Settings { safe_mode_refused: true, ..Settings::default() };
        let ini = s.to_ini();
        assert!(!ini.contains("safe_mode_refused"), "{ini}");
        assert!(!Settings::parse(&ini).safe_mode_refused);
        assert!(!Settings::parse("[launcher]\nsafe_mode_refused=1\n").safe_mode_refused);
        assert_eq!(s.environment(&layout()), Settings::default().environment(&layout()));
    }

    #[test]
    fn caps_above_sixty_are_flagged() {
        let s = |r: &str| Settings {
            frame_rate: r.into(),
            ..Settings::default()
        };
        assert!(!s("").frame_rate_above_sixty());
        assert!(!s("60").frame_rate_above_sixty());
        assert!(s("120").frame_rate_above_sixty());
        assert!(s("uncap").frame_rate_above_sixty());
    }

    #[test]
    fn the_layout_is_found_from_the_root_or_from_bin() {
        let root = Path::new("/L");
        let at_root = Layout::find(root, |p| p == Path::new("/L/bin/larp.exe"));
        assert_eq!(
            at_root,
            Layout {
                root: root.into(),
                larp_exe: "/L/bin/larp.exe".into()
            }
        );
        let in_bin = Layout::find(Path::new("/L/bin"), |p| p == Path::new("/L/bin/larp.exe"));
        assert_eq!(in_bin.root, PathBuf::from("/L"));
        let elsewhere = Layout::find(Path::new("/X"), |p| p == Path::new("/X/larp.exe"));
        assert_eq!(
            elsewhere,
            Layout {
                root: "/X".into(),
                larp_exe: "/X/larp.exe".into()
            }
        );
    }

    #[test]
    fn stamps_are_utc_calendar_times() {
        assert_eq!(stamp(0), "19700101-000000");
        assert_eq!(stamp(951_782_400), "20000229-000000");
        assert_eq!(stamp(1_796_774_399), "20261208-235959");
    }

    #[test]
    fn settings_saved_by_notepad_in_any_encoding_still_read() {
        let line = "game_dir=D:\\Jeux\\Café\r\nhdr=1\r\n";
        let want = "D:\\Jeux\\Café";
        // UTF-8 with and without its mark.
        assert_eq!(Settings::parse(&decode_text(line.as_bytes())).game_dir, want);
        let mut marked = vec![0xEF, 0xBB, 0xBF];
        marked.extend_from_slice(line.as_bytes());
        assert_eq!(Settings::parse(&decode_text(&marked)).game_dir, want);
        // UTF-16 little and big endian, with their marks.
        let mut le = vec![0xFF, 0xFE];
        le.extend(line.encode_utf16().flat_map(u16::to_le_bytes));
        assert_eq!(Settings::parse(&decode_text(&le)).game_dir, want);
        let mut be = vec![0xFE, 0xFF];
        be.extend(line.encode_utf16().flat_map(u16::to_be_bytes));
        assert_eq!(Settings::parse(&decode_text(&be)).game_dir, want);
        // "ANSI": Windows-1252, where é is one byte and 0x80 is the euro.
        let ansi: Vec<u8> = line
            .chars()
            .map(|c| if c == 'é' { 0xE9 } else { c as u8 })
            .chain([0x80])
            .collect();
        let text = decode_text(&ansi);
        assert!(text.ends_with('€'));
        let s = Settings::parse(&text);
        assert_eq!(s.game_dir, want);
        assert!(s.hdr);
    }

    #[test]
    fn a_missing_settings_file_is_told_from_an_unreadable_one() {
        let dir = std::env::temp_dir().join(format!("vicelarp-ini-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        assert!(matches!(read_ini(&dir.join("launcher.ini")), IniRead::Missing));
        // A folder where the file should be: there, but not readable.
        std::fs::create_dir_all(dir.join("held.ini")).unwrap();
        assert!(matches!(read_ini(&dir.join("held.ini")), IniRead::Unreadable(_)));
        std::fs::write(dir.join("ok.ini"), "hdr=1\n").unwrap();
        assert!(matches!(read_ini(&dir.join("ok.ini")), IniRead::Text(t) if t == "hdr=1\n"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn keys_from_another_version_are_written_back_once() {
        let mut s = Settings::parse(
            "game_dir=D:\\Game\nfuture_switch=on\nfuture_list=a=b#c\nwindow=nonsense\n",
        );
        assert_eq!(s.unknown, ["future_switch=on", "future_list=a=b#c"]);
        s.hdr = true;
        // Read and written again and again, each kept once.
        for _ in 0..3 {
            s = Settings::parse(&s.to_ini());
        }
        assert_eq!(s.unknown, ["future_switch=on", "future_list=a=b#c"]);
        assert!(s.hdr);
        // Everything this build writes, it reads back as its own.
        let mut full = Settings::parse(&Settings::default().to_ini());
        full.extra_env = "LARP_X=1".into();
        full.discord_app_id = "123".into();
        full.saves_not_mine.push("E:\\x".into());
        full.autopilot_apply = true;
        full.autopilot = true;
        full.autopilot_declined = vec![(crate::autopilot::Cause::Hang, crate::autopilot::Step::CacheAside)];
        full.autopilot_clean = "build".into();
        full.prep_failed = "x".into();
        full.prep_away_seen = "y".into();
        full.window = "1,2,960,640".into();
        full.fsr_probe = Some(fsr_kept());
        assert!(Settings::parse(&full.to_ini()).unknown.is_empty());
        assert!(full.unknown.is_empty());
    }

    /// "Prepare after a driver update while I'm away" is off unless turned
    /// on, and what it last looked at is kept.
    #[test]
    fn the_prep_while_away_switch_and_what_it_saw_are_kept() {
        let s = Settings::default();
        assert!(!s.prep_when_away && s.prep_away_seen.is_empty());
        assert!(!s.to_ini().contains("prep_away_seen"), "nothing seen: no line");
        // A launcher.ini from before the switch: off.
        assert!(!Settings::parse("game_dir=D:\\Game\n").prep_when_away);
        let on = Settings { prep_when_away: true, prep_away_seen: "drv 1\nlarp 2".into(), ..Settings::default() };
        let back = Settings::parse(&on.to_ini());
        assert!(back.prep_when_away, "turned on after the change: kept");
        assert_eq!(back.prep_away_seen, "drv 1 larp 2", "kept on one line");
        assert!(back.unknown.is_empty());
    }

    /// An older `launcher.ini`, as every launcher before the change wrote
    /// it: the switches that acted by themselves on, always written.
    const OLDER: &str = "[launcher]\ngame_dir=D:\\Game\nhdr=1\ndiscord_status=1\ndiscord_app_id=\n\
                         prep_before_play=1\nprep_when_away=1\npower_plan=high\nperf_profile=high-fps\n\
                         github_updates=download\n[stats]\nsessions=12\n";

    #[test]
    fn nothing_but_updates_acts_by_itself_by_default() {
        let d = Settings::default();
        assert!(!d.prep_when_away, "prepare while away");
        assert_eq!(d.github_updates, "auto", "updates are the one thing that does");
        assert!(!d.discord_status, "Discord status");
        assert!(!d.autopilot && !d.autopilot_apply, "Autopilot");
        assert_eq!(d.asks_first, ASKS_FIRST);
        let text = d.to_ini();
        let launcher = text.split("[stats]").next().unwrap_or_default();
        assert!(launcher.contains("\nasks_first=1\n"), "{text}");
        assert!(launcher.contains("\nautopilot=0\n"), "{text}");
        // Read back: nothing to change, and nothing said.
        let back = Settings::parse(&text);
        assert!(back.migrated.is_empty(), "{:?}", back.migrated);
        assert_eq!(back, d);
    }

    #[test]
    fn an_older_file_has_what_acted_by_itself_turned_off_once() {
        let s = Settings::parse(OLDER);
        assert!(!s.prep_when_away);
        assert_eq!(s.github_updates, "auto", "updates act by themselves");
        assert!(!s.discord_status);
        assert!(!s.autopilot, "Autopilot's notices had no switch: it starts off");
        assert_eq!(
            s.migrated,
            [SwitchedOff::PrepWhenAway, SwitchedOff::DiscordStatus, SwitchedOff::Autopilot]
        );
        // Autopilot's notices stopping is said by itself too, and once.
        let quiet = Settings::parse("[launcher]\ngithub_updates=check\n[stats]\nsessions=3\n");
        assert_eq!(quiet.migrated, [SwitchedOff::Autopilot]);
        assert!(Settings::parse(&quiet.to_ini()).migrated.is_empty());
        // A file with nothing on that acted by itself: nothing to say.
        let quiet = Settings::parse("[launcher]\nwelcome=short\n");
        assert!(quiet.migrated.is_empty() && !quiet.autopilot);
        assert_eq!(s.asks_first, ASKS_FIRST);
        // Choices that were written only when made are the player's: kept.
        assert!(s.hdr && s.prep_before_play);
        assert_eq!((s.power_plan.as_str(), s.perf_profile.as_str()), ("high", "high-fps"));
        assert_eq!((s.game_dir.as_str(), s.sessions), ("D:\\Game", 12));
        assert!(s.unknown.is_empty(), "{:?}", s.unknown);
        // Written once with the marker, the next read changes nothing more:
        // a switch turned on again after the change stays on.
        let mut again = Settings::parse(&s.to_ini());
        assert!(again.migrated.is_empty());
        again.prep_when_away = true;
        again.github_updates = "download".into();
        again.autopilot = true;
        let kept = Settings::parse(&again.to_ini());
        assert!(kept.prep_when_away && kept.autopilot && kept.migrated.is_empty());
        assert_eq!(kept.github_updates, "download");
    }

    #[test]
    fn an_older_file_changed_as_it_is_read_is_written_once() {
        // The copy of what the file held carries the older marker, so the
        // first save writes the change (and an older launcher sees it).
        let mut s = Settings::parse(OLDER);
        let (held, said) = s.as_read();
        assert_eq!(said.len(), 3, "{said:?}");
        assert!(s.migrated.is_empty(), "said once, not kept");
        assert_eq!(held.asks_first, 0);
        assert_ne!(held, s, "a change to write");
        // Nothing changed as it was read: nothing to write.
        let mut d = Settings::parse(&Settings::default().to_ini());
        let (held, said) = d.as_read();
        assert!(said.is_empty());
        assert_eq!(held, d);
    }

    #[test]
    fn a_file_with_the_marker_keeps_every_switch_as_written() {
        let marked = format!("asks_first=1\nautopilot=1\n{OLDER}");
        let s = Settings::parse(&marked);
        assert!(s.prep_when_away && s.discord_status && s.autopilot);
        assert!(s.migrated.is_empty());
        // A newer launcher's later round is kept as it is.
        let newer = Settings::parse(&format!("asks_first=7\n{OLDER}"));
        assert!(newer.prep_when_away && newer.migrated.is_empty());
        assert!(newer.to_ini().contains("\nasks_first=7\n"));
        // A value that is no number reads as an older file's.
        assert!(!Settings::parse(&format!("asks_first=yes\n{OLDER}")).prep_when_away);
    }

    #[test]
    fn autopilot_starts_on_after_the_change_only_where_it_made_changes_by_itself() {
        let by_itself = Settings::parse(&format!("{OLDER}[autopilot]\nautopilot_apply=1\n"));
        assert!(by_itself.autopilot && by_itself.autopilot_apply);
        let offering = Settings::parse(OLDER);
        assert!(!offering.autopilot && !offering.autopilot_apply);
        // After the change the switch is the player's: making changes by
        // itself does not turn Autopilot on.
        let off = Settings::parse(&format!("asks_first=1\nautopilot=0\n{OLDER}[autopilot]\nautopilot_apply=1\n"));
        assert!(!off.autopilot && off.autopilot_apply);
    }

    #[test]
    fn a_discord_status_with_its_own_app_id_was_a_choice_and_stays() {
        let s = Settings::parse(&OLDER.replace("discord_app_id=", "discord_app_id=123456789012345678"));
        assert!(s.discord_status);
        assert!(!s.migrated.contains(&SwitchedOff::DiscordStatus));
    }

    #[test]
    fn everyone_updates_by_itself_from_now_on_but_who_turned_it_off() {
        let mode = |text: &str| Settings::parse(text).github_updates;
        // An older file, whose choice cannot be told from the old default.
        for older in ["check", "download", "anything", ""] {
            assert_eq!(mode(&format!("asks_first=1\ngithub_updates={older}\n")), "auto", "{older}");
        }
        assert_eq!(mode("asks_first=1\n"), "auto");
        assert_eq!(mode("asks_first=1\ngithub_updates=off\n"), "off");
        // Chosen in this launcher: kept as chosen.
        for chosen in ["auto", "download", "check", "off"] {
            let s = Settings { github_updates: chosen.into(), ..Settings::default() };
            assert_eq!(mode(&s.to_ini()), chosen);
        }
        // What a launcher from before it reads: its own words only.
        let text = Settings::default().to_ini();
        assert!(text.contains("\nupdate_mode=auto\n") && text.contains("\ngithub_updates=check\n"), "{text}");
        // Gone back to one, turned off there, and forward again: off.
        assert_eq!(mode("update_mode=auto\ngithub_updates=off\n"), "off");
        assert_eq!(mode("update_mode=auto\ngithub_updates=download\n"), "auto");
    }

    #[test]
    fn the_build_tried_by_itself_is_kept_and_a_settings_backup_does_not_forget_it() {
        assert!(Settings::default().update_auto_tried.is_empty());
        let s = Settings { update_auto_tried: "5e6f7a8b00000000000000000000000000000000".into(), ..Settings::default() };
        assert_eq!(Settings::parse(&s.to_ini()), s);
        let mut back = Settings::default();
        back.keep_records_of(&s);
        assert_eq!(back.update_auto_tried, s.update_auto_tried);
    }

    #[test]
    fn each_switch_turned_off_turns_back_on() {
        let mut s = Settings::parse(OLDER);
        for off in s.migrated.clone() {
            assert!(!off.is_on(&s), "{off:?}");
            assert!(!off.title().is_empty() && off.title().len() <= 60 && off.about().len() <= 60, "{off:?}");
            off.turn_back_on(&mut s);
            assert!(off.is_on(&s), "{off:?}");
        }
        assert!(s.prep_when_away && s.discord_status);
        // And off again: the same values as after the change.
        for off in s.migrated.clone() {
            off.turn_off(&mut s);
            assert!(!off.is_on(&s), "{off:?}");
        }
    }

    #[test]
    fn a_settings_backup_from_before_is_changed_the_same_way_and_keeps_its_own_marker() {
        // Put back from settings-backups\: the older copy is read by parse.
        let mut back = Settings::parse(OLDER);
        let now = Settings { asks_first: 9, sessions: 40, ..Settings::default() };
        back.keep_records_of(&now);
        assert_eq!(back.asks_first, ASKS_FIRST, "the marker is not a record");
        assert!(!back.prep_when_away);
        assert_eq!(back.sessions, 40);
    }

    /// "Not now" to Autopilot is an answer, like "Never" to the screen fit:
    /// a settings backup put back does not bring those offers back.
    #[test]
    fn a_settings_backup_put_back_keeps_todays_not_now_answers() {
        use crate::autopilot::{Cause, Step};
        let mut back = Settings::parse("[launcher]\nasks_first=1\nautopilot=1\n");
        let now = Settings {
            autopilot_declined: vec![(Cause::Hang, Step::CacheAside)],
            ..Settings::default()
        };
        back.keep_records_of(&now);
        assert_eq!(back.autopilot_declined, now.autopilot_declined);
        assert!(back.autopilot, "the switch is the backup's, a setting");
    }

    #[test]
    fn the_offers_autopilot_was_told_not_now_are_kept() {
        use crate::autopilot::{Cause, Step};
        let s = Settings {
            autopilot_declined: vec![(Cause::Pacing, Step::EvenPacing), (Cause::DeviceRemoved, Step::SeriesS)],
            ..Settings::default()
        };
        let text = s.to_ini();
        assert!(text.contains("\n[autopilot]\n"), "{text}");
        assert!(text.contains("\nautopilot_declined=pacing|even-pacing\n"), "{text}");
        let back = Settings::parse(&text);
        assert_eq!(back.autopilot_declined, s.autopilot_declined);
        assert!(back.unknown.is_empty(), "{:?}", back.unknown);
        // Broken lines are skipped, the same one is kept once, and a list
        // filled by something else stays bounded.
        let mut odd = String::from("autopilot_declined=pacing|nonsense\nautopilot_declined=oops\n");
        odd.push_str("autopilot_declined=pacing|even-pacing\nautopilot_declined=pacing|even-pacing\n");
        assert_eq!(Settings::parse(&odd).autopilot_declined, [(Cause::Pacing, Step::EvenPacing)]);
        let many: String = (0..100).map(|_| "autopilot_declined=hang|cache-aside\n").collect();
        assert_eq!(Settings::parse(&many).autopilot_declined.len(), 1);
        assert!(!Settings::default().to_ini().contains("autopilot_declined"));
    }

    fn fsr_kept() -> crate::fsrprobe::Cached {
        use crate::fsrprobe::{Answer, Cached, Key, Offered};
        Cached {
            key: Key { files: "0f".repeat(32), card: "AMD Radeon RX 9070 XT".into(), driver: "32.0.21001.9024".into() },
            answer: Answer::Offered(Offered {
                adapter: "AMD Radeon RX 9070 XT".into(),
                upscaler: vec!["4.1.2".into(), "3.1.6".into()],
                framegen: vec!["4.0.2".into()],
            }),
        }
    }

    #[test]
    fn the_fsr_pre_checks_answer_is_kept_in_its_own_section() {
        let s = Settings { fsr_probe: Some(fsr_kept()), ..Settings::default() };
        let text = s.to_ini();
        assert!(text.contains("\n[fsr]\nfsr_probe_for=1;"), "{text}");
        assert!(text.contains("\nfsr_probe_upscaler=4.1.2,3.1.6\n"), "{text}");
        assert_eq!(Settings::parse(&text), s);
        // None kept: no section.
        assert!(!Settings::default().to_ini().contains("[fsr]"));
        // A kept answer that cannot be trusted is dropped (asked again), never kept as an unknown line.
        let broken = text.replace("fsr_probe_for=1;", "fsr_probe_for=9;");
        let back = Settings::parse(&broken);
        assert_eq!(back.fsr_probe, None);
        assert!(back.unknown.is_empty(), "{:?}", back.unknown);
        let failed = Settings {
            fsr_probe: Some(crate::fsrprobe::Cached {
                answer: crate::fsrprobe::Answer::CouldNotAsk("the check crashed with code 0xC0000005".into()),
                ..fsr_kept()
            }),
            ..Settings::default()
        };
        assert_eq!(Settings::parse(&failed.to_ini()), failed);
    }

    #[test]
    fn the_newest_settings_land_and_none_overlap() {
        let dir = std::env::temp_dir().join(format!("vicelarp-writes-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let ini = dir.join("launcher.ini");
        let writes = IniWrites::default();
        let (tx, rx) = std::sync::mpsc::channel();
        let mut last = 0;
        for i in 0..20 {
            let tx = tx.clone();
            last = writes.send(vec![(ini.clone(), format!("n={i}\n"))], move || {
                let _ = tx.send(());
            });
        }
        drop(tx);
        while rx.recv_timeout(std::time::Duration::from_secs(10)).is_ok() {}
        assert_eq!(std::fs::read_to_string(&ini).unwrap(), "n=19\n");
        assert!(matches!(writes.take_done(), Some((n, Ok(()))) if n == last));
        // Written now, after the rest.
        writes.now(&[(ini.clone(), "n=final\n".into())]).unwrap();
        assert_eq!(std::fs::read_to_string(&ini).unwrap(), "n=final\n");
        assert!(!dir.join("launcher.ini.new").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn folders_in_variables_are_read_as_larp_reads_them() {
        let root = Path::new("L");
        let env = |v: &str| vec![("larp_data_dir".to_owned(), v.to_owned())];
        let abs = if cfg!(windows) { "D:\\Larp Saves" } else { "/larp saves" };
        assert_eq!(env_path(&env(&format!("\"{abs}\"")), "LARP_DATA_DIR", root), Some(PathBuf::from(abs)));
        assert_eq!(env_path(&env("  saves "), "LARP_DATA_DIR", root), Some(root.join("saves")));
        assert_eq!(env_path(&env(" \"\" "), "LARP_DATA_DIR", root), None);
        assert_eq!(env_path(&[], "LARP_DATA_DIR", root), None);
        // The last one wins, as in the game's environment.
        let two = vec![
            ("LARP_DATA_DIR".to_owned(), "a".to_owned()),
            ("LARP_DATA_DIR".to_owned(), "b".to_owned()),
        ];
        assert_eq!(env_path(&two, "LARP_DATA_DIR", root), Some(root.join("b")));
    }

    #[test]
    fn every_choice_list_holds_its_default() {
        let d = Settings::default();
        for (v, list) in [
            (&d.console, CONSOLES),
            (&d.controls, CONTROLS),
            (&d.display_mode, DISPLAY_MODES),
            (&d.resolution, RESOLUTIONS),
            (&d.frame_rate, FRAME_RATES),
            (&d.upscaler, UPSCALERS),
            (&d.upscaler_scale, UPSCALER_SCALES),
            (&d.frame_generation, FRAME_GENERATIONS),
            (&d.frame_generator, FRAME_GENERATORS),
            (&d.fsr_version, FSR_VERSIONS),
            (&d.fsr_fg_version, FSR_FG_VERSIONS),
            (&d.fsr_fg_pacing, FSR_SWITCHES),
            (&d.fg_async, FSR_SWITCHES),
            (&d.compile_threads, COMPILE_THREADS),
            (&d.language, LANGUAGES),
        ] {
            assert!(list.iter().any(|c| c.0 == v.as_str()), "{v:?}");
        }
    }

    #[test]
    fn the_performance_profile_and_the_auto_tune_answer_survive_the_file() {
        // An older file has neither: Custom, and the suggestion not answered.
        let old = Settings::parse("upscaler=fsr\nframe_rate=120\n");
        assert!(old.perf_profile.is_empty() && old.autotune_seen.is_empty());
        assert!(!old.to_ini().contains("perf_profile") && !old.to_ini().contains("autotune_seen"));
        let s = Settings {
            perf_profile: "high-fps".into(),
            autotune_seen: "AMD Radeon RX 9070 XT|16304|165|windows".into(),
            ..Settings::default()
        };
        let back = Settings::parse(&s.to_ini());
        assert_eq!(back.perf_profile, "high-fps");
        assert_eq!(back.autotune_seen, s.autotune_seen);
        assert!(back.unknown.is_empty());
        // A profile this build does not know reads as none (Custom), not kept as unknown.
        let odd = Settings::parse("perf_profile=turbo-ultra\n");
        assert!(odd.perf_profile.is_empty() && odd.unknown.is_empty());
    }
}
