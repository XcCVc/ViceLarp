//! GG Engine: the in-game modding menu (F11, or RB + d-pad up on a
//! controller). A panel in the launcher's look, as tall as the screen and
//! docked against a side of it so the game stays in view, with pages
//! of the settings that matter while playing (each changed exactly as the
//! F10 menu changes it: written at once, given to the game at once or at
//! the next start), favorites, the menu's own look, and the controls of
//! mods that register through the C interface (`api`, `include/gg_engine.h`).
//!
//! Three parts:
//! - [`input`], from the game's input poll (`modules::gameinput`): the
//!   menu's keys and buttons, the title given nothing while it is open
//!   (and while the keys that closed it are still down);
//! - a worker thread ("gg-engine") that animates and paints: it reads what
//!   to show under the menu's lock, the settings outside it, eases every
//!   moving part by the time that passed, paints the picture
//!   (`paint`, letters from GDI, `gdi`) and gives each new one to the
//!   overlay (`larp_gpu::overlay::show_gg`); the present only copies it;
//! - the mod interface (`api`).

mod api;
mod gdi;
mod modmenu;
mod modpage;
mod paint;
mod pointer;
mod prompt;
mod shots;
mod tabs;

pub use api::{GgApi, gg_get_api, init_mod, loaded, table};
pub use modmenu::{input as mod_input, is_open as mod_is_open, key_vk as mod_key_vk};
pub use prompt::input as prompt_input;

use std::collections::{HashMap, VecDeque};
#[cfg(not(test))]
use std::sync::atomic::AtomicBool;
use std::sync::atomic::{AtomicU8, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};

use larp_gpu::overlay::{self, GgSide};

use crate::settings::{self, gg_bridge};
use paint::{
    Cap, Card, Chips, Control, FaceButton, Hint, Model, RowView, TabView, ToastKind, ToastView,
};
use pointer::{Hit, Pointer};
use tabs::{ACCENTS, Act, CHORDS, Entry, KEYS, PREFS, Pref, SPEEDS, TABS, TabKind};

/// Pad buttons (`modules::gameinput`'s bits): d-pad up, the right bumper,
/// the sticks' clicks.
const DPAD_UP: u32 = 0x40;
const RB: u32 = 0x800;
const LEFT_STICK: u32 = 0x1000;
const RIGHT_STICK: u32 = 0x2000;

/// Whether `pads` hold the controller chord `choice` (an index of `CHORDS`).
fn chord_held(choice: usize, pads: u32) -> bool {
    let all = match choice {
        0 => RB | DPAD_UP,
        1 => LEFT_STICK | RIGHT_STICK,
        _ => return false,
    };
    pads & all == all
}

/// The Home card's ray-tracing value: on with the card's DXR tier, or off and
/// why (switched off in the settings, a card below tier 1.1, which the title's
/// inline ray queries need, or a failed set-up).
fn ray_tracing_line(rt: larp_gpu::RayTracing) -> String {
    use larp_gpu::RayTracing;
    match rt {
        RayTracing::On(tier) => format!("On  ·  DXR {tier}"),
        RayTracing::SwitchedOff => "Off  ·  switched off".to_owned(),
        RayTracing::BelowTier(tier) => format!("Off  ·  tier {tier}, needs 1.1"),
        RayTracing::Failed => "Off  ·  set-up failed, see log".to_owned(),
    }
}

/// A held direction repeats after this, then this often (as the F10 menu's).
const REPEAT_AFTER: Duration = Duration::from_millis(330);
const REPEAT_EVERY: Duration = Duration::from_millis(75);
/// The longest the title is kept from the keys that closed the menu.
const SWALLOW_MAX: Duration = Duration::from_secs(2);
/// How long a second press of an action that asks is waited for.
const ARMED_FOR: Duration = Duration::from_secs(3);

#[cfg(not(test))]
static OPEN: AtomicBool = AtomicBool::new(false);
#[cfg(test)]
static OPEN: OpenFlag = OpenFlag(0);
static KEY_VK: AtomicU8 = AtomicU8::new(0x7A);
/// The frame rate as last measured (f32 bits; NaN before the first).
static FPS: AtomicU32 = AtomicU32::new(0x7FC0_0000);
/// The output the overlay last drew on: width << 32 | height (0 before the first).
static OUTPUT: AtomicU64 = AtomicU64::new(0);
static STATE: Mutex<Option<Gg>> = Mutex::new(None);
static WORKER: OnceLock<std::thread::Thread> = OnceLock::new();

/// Whether the menu is open.
pub fn is_open() -> bool {
    OPEN.load(Ordering::Relaxed)
}

/// A menu's open flag under test (0: this menu, 1: GG Mod), kept per thread.
/// The flag is what `settings::is_open` reads, and the mouse tests send clicks
/// that it refuses while a menu is open: the harness runs tests on parallel
/// threads, and a menu a test makes for itself (`Gg::new`) must not read as
/// open to the test beside it. The game keeps one flag for all its threads.
#[cfg(test)]
struct OpenFlag(usize);

#[cfg(test)]
thread_local! {
    static OPEN_FLAGS: [std::cell::Cell<bool>; 2] = const { [std::cell::Cell::new(false), std::cell::Cell::new(false)] };
}

#[cfg(test)]
impl OpenFlag {
    fn load(&self, _: Ordering) -> bool {
        OPEN_FLAGS.with(|f| f[self.0].get())
    }

    fn store(&self, open: bool, _: Ordering) {
        OPEN_FLAGS.with(|f| f[self.0].set(open));
    }
}

/// The key that opens the menu (its virtual-key code): the title is never given
/// it. Zero when the menu is off, so the title keeps every key.
pub fn key_vk() -> u8 {
    if !enabled() {
        return 0;
    }
    KEY_VK.load(Ordering::Relaxed)
}

/// The frame rate as last measured, 0 before the first measure.
pub fn fps() -> f32 {
    let f = f32::from_bits(FPS.load(Ordering::Relaxed));
    if f.is_finite() { f } else { 0.0 }
}

fn lock() -> MutexGuard<'static, Option<Gg>> {
    STATE.lock().unwrap_or_else(|e| e.into_inner())
}

/// Whether the GG Engine is on, from `LARP_GG` (read once, cached). The
/// launcher's "Mod Menu off" sets `LARP_GG=off`; unset leaves it on, the
/// default, so nothing changes for anyone who does not ask.
fn enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| gg_enabled_value(std::env::var("LARP_GG").ok().as_deref()))
}

/// `LARP_GG`'s meaning: `off`, `0`, `false`, `no` and `disabled` (any case,
/// trimmed) turn the menu off; anything else, and unset, leave it on.
fn gg_enabled_value(v: Option<&str>) -> bool {
    !matches!(
        v.map(|s| s.trim().to_ascii_lowercase()).as_deref(),
        Some("off" | "0" | "false" | "no" | "disabled")
    )
}

#[cfg(test)]
mod enable_tests {
    use super::gg_enabled_value;

    #[test]
    fn only_explicit_off_words_disable_the_menu() {
        for off in ["off", "OFF", " off ", "0", "false", "No", "disabled"] {
            assert!(!gg_enabled_value(Some(off)), "{off:?} should disable");
        }
        for on in ["on", "1", "true", "yes", "", "f11", "anything"] {
            assert!(gg_enabled_value(Some(on)), "{on:?} should stay on");
        }
        assert!(gg_enabled_value(None), "unset stays on");
    }
}

/// Wakes the painting thread, started the first time.
fn wake() {
    let t = WORKER.get_or_init(|| {
        match std::thread::Builder::new()
            .name("gg-engine".into())
            .spawn(worker)
        {
            Ok(h) => h.thread().clone(),
            Err(e) => {
                tracing::warn!("gg engine: no painting thread ({e})");
                std::thread::current()
            }
        }
    });
    t.unpark();
}

/// Keys and buttons held when the menu closed: the title gets nothing until
/// they are up (or [`SWALLOW_MAX`] passed).
struct Swallow {
    actions: u32,
    pads: u32,
    vks: Vec<u8>,
    until: Instant,
}

impl Swallow {
    fn active(&self, held: u32, pads: u32, vks: &[u8], now: Instant) -> bool {
        now < self.until
            && ((held & self.actions) != 0
                || (pads & self.pads) != 0
                || self.vks.iter().any(|v| vks.contains(v)))
    }
}

struct Toast {
    text: String,
    kind: ToastKind,
    born: Instant,
    life: Duration,
}

/// The menu's state: what it shows and how it got there (the painting
/// thread animates towards it).
struct Gg {
    open: bool,
    /// When it last opened or closed, and how far open it was then.
    moved: Instant,
    from: f32,
    tab: usize,
    sel: [usize; TABS.len()],
    /// When the tab last changed, and which way (1 to the next).
    tab_moved: Instant,
    tab_dir: f32,
    held: u32,
    pads: u32,
    vks: Vec<u8>,
    toggle_held: bool,
    /// The tab before the right bumper turned the page, while it stays held:
    /// the bumper may be the start of the chord that closes the menu, which
    /// then goes back to that tab.
    rb_page: Option<usize>,
    repeat: Option<(u32, Instant)>,
    swallow: Option<Swallow>,
    from_pad: bool,
    prefs: [usize; PREFS.len()],
    /// The preferences and favorites were read from the menu's file.
    read: bool,
    favorites: Vec<String>,
    toasts: Vec<Toast>,
    /// When a row's value last changed, by its id (it glows for a moment).
    flash: HashMap<String, Instant>,
    /// An action pressed once that asks for a second press.
    armed: Option<(Act, Instant)>,
    /// One more at every press the menu took (the painting thread reads the rows again).
    version: u64,
    /// The row or page name under the mouse pointer.
    hover: Option<Hit>,
    /// A fine wheel's turn short of a notch.
    wheel_rest: i32,
    /// The page and row the menu's file has as the last ([`last_value`]),
    /// and a new one for the painting thread to write there.
    saved_last: String,
    save_last: Option<String>,
}

/// The key of the menu's file that keeps the page and row it was closed on.
const LAST_KEY: &str = "gg_last";

/// The page and row a menu was closed on, as its file keeps them: the
/// page's name, a slash, the row.
fn last_value(page: &str, row: usize) -> String {
    format!("{page}/{row}")
}

/// The page (by its name among `labels`) and the row `text` names, if that
/// page is still there; a row past the page's end is taken back to its last
/// when the rows are read.
fn parse_last<'a>(text: &str, labels: impl Iterator<Item = &'a str>) -> Option<(usize, usize)> {
    let (page, row) = text.trim().rsplit_once('/')?;
    let row: usize = row.trim().parse().ok()?;
    let mut labels = labels;
    let tab = labels.position(|l| l.eq_ignore_ascii_case(page.trim()))?;
    Some((tab, row.min(999)))
}

/// A notice added to `toasts`: the same notice again soon after replaces the
/// last (a value stepped through quickly); at most three are kept.
fn push_toast(toasts: &mut Vec<Toast>, text: &str, kind: ToastKind, now: Instant, life: Duration) {
    if let Some(last) = toasts.last_mut()
        && last.kind == kind
        && now.saturating_duration_since(last.born) < Duration::from_millis(900)
        && last.text.split("  ·  ").next() == text.split("  ·  ").next()
    {
        last.text = text.to_owned();
        last.born = now - Duration::from_millis(220).min(now.saturating_duration_since(last.born));
        last.life = life;
        return;
    }
    toasts.push(Toast {
        text: text.to_owned(),
        kind,
        born: now,
        life,
    });
    if toasts.len() > 3 {
        toasts.remove(0);
    }
}

/// The toasts still showing at `now`, each with how far in it is (0 to 1).
fn toast_views(toasts: &mut Vec<Toast>, now: Instant, speed: f32) -> Vec<ToastView> {
    toasts.retain(|t| now.saturating_duration_since(t.born) < t.life);
    toasts
        .iter()
        .map(|t| {
            let age = now.saturating_duration_since(t.born).as_secs_f32();
            let left = t.life.as_secs_f32() - age;
            let fade = 0.22 * speed.max(0.01);
            let shown = if speed == 0.0 {
                1.0
            } else {
                (age / fade).min(left / fade).clamp(0.0, 1.0)
            };
            ToastView {
                text: t.text.clone(),
                kind: t.kind,
                shown,
            }
        })
        .collect()
}

impl Gg {
    fn new(now: Instant) -> Gg {
        let mut prefs = [0; PREFS.len()];
        for p in PREFS {
            prefs[p as usize] = p.default();
        }
        Gg {
            open: false,
            moved: now,
            from: 0.0,
            tab: 0,
            sel: [0; TABS.len()],
            tab_moved: now - Duration::from_secs(5),
            tab_dir: 0.0,
            held: 0,
            pads: 0,
            vks: Vec::new(),
            toggle_held: false,
            rb_page: None,
            repeat: None,
            swallow: None,
            from_pad: false,
            prefs,
            read: false,
            favorites: Vec::new(),
            toasts: Vec::new(),
            flash: HashMap::new(),
            armed: None,
            version: 0,
            hover: None,
            wheel_rest: 0,
            saved_last: String::new(),
            save_last: None,
        }
    }

    fn pref(&self, p: Pref) -> usize {
        self.prefs[p as usize]
    }

    /// Turns to page `to` (a click on its name): whether it turned.
    fn turn_to(&mut self, to: usize, now: Instant) -> bool {
        if to == self.tab || to >= TABS.len() {
            return false;
        }
        self.tab_dir = if to > self.tab { 1.0 } else { -1.0 };
        self.tab = to;
        self.tab_moved = now;
        self.armed = None;
        true
    }

    /// The mouse pointer moved onto `hit`: whether what it lights changed.
    fn point(&mut self, hit: Hit) -> bool {
        let to = matches!(hit, Hit::Row(_) | Hit::Tab(_)).then_some(hit);
        std::mem::replace(&mut self.hover, to) != to
    }

    /// A click on `hit`: a page's name turns to that page, a row is chosen and
    /// pressed as Enter presses it, anything else (a heading, the panel's
    /// other parts, the game beside it) is left alone. Whether it took the click.
    fn click(&mut self, hit: Hit, now: Instant) -> bool {
        self.from_pad = false;
        match hit {
            Hit::Tab(t) => self.turn_to(t, now),
            Hit::Row(i) => {
                let list = listed(self.tab, &self.favorites);
                if list.get(i).is_none_or(|(e, _)| matches!(e, Entry::ModHeader(_))) {
                    return false;
                }
                if self.sel[self.tab] != i {
                    self.sel[self.tab] = i;
                    self.armed = None;
                }
                self.act(settings::CONFIRM, now);
                true
            }
            Hit::Panel | Hit::Outside => false,
        }
    }

    /// The wheel turned `delta`: the highlight moves a row a notch (the list
    /// scrolls with it), and stops at either end. Whether it moved.
    fn wheel(&mut self, delta: i32) -> bool {
        self.from_pad = false;
        let n = pointer::notches(&mut self.wheel_rest, delta);
        if n == 0 {
            return false;
        }
        let list = listed(self.tab, &self.favorites);
        if list.is_empty() {
            return false;
        }
        let heading: Vec<bool> = list.iter().map(|(e, _)| matches!(e, Entry::ModHeader(_))).collect();
        let was = skip_headers(&list, self.sel[self.tab]);
        let mut at = was;
        for _ in 0..n.unsigned_abs().min(8) {
            at = pointer::wheel_step(&heading, at, n > 0);
        }
        self.sel[self.tab] = at;
        if at != was {
            self.armed = None;
        }
        at != was
    }

    /// Reads the preferences and favorites from the menu's file.
    fn read_prefs(&mut self, now: Instant) {
        self.read = true;
        for p in PREFS {
            if let Some(i) = gg_bridge::value(p.key()).and_then(|v| p.parse(&v)) {
                self.prefs[p as usize] = i;
            }
        }
        KEY_VK.store(
            KEYS[self.pref(Pref::Key).min(KEYS.len() - 1)].1,
            Ordering::Relaxed,
        );
        if let Some(v) = gg_bridge::value(LAST_KEY) {
            self.restore_last(&v);
        }
        self.favorites = gg_bridge::value("gg_favorites")
            .map(|v| {
                v.split(',')
                    .map(|s| s.trim().to_owned())
                    .filter(|s| !s.is_empty())
                    .collect()
            })
            .unwrap_or_default();
        if self.pref(Pref::StartHint) == 0 {
            let key = KEYS[self.pref(Pref::Key)].0;
            let chord = self.pref(Pref::Chord);
            let pad = if chord + 1 < CHORDS.len() {
                format!("  ·  {} on a controller", CHORDS[chord])
            } else {
                String::new()
            };
            self.toast_at(
                &format!("GG Engine ready: press {key}{pad}"),
                ToastKind::Info,
                now,
                Duration::from_millis(4200),
            );
        }
    }

    /// The page and row the menu was last closed on, from its file's `text`,
    /// with "Reopen on the last tab" on.
    fn restore_last(&mut self, text: &str) {
        self.saved_last = text.trim().to_owned();
        if self.pref(Pref::Remember) == 0
            && let Some((tab, row)) = parse_last(text, TABS.iter().map(|t| t.label))
        {
            self.tab = tab;
            self.sel[tab] = row;
        }
    }

    /// Closing: the page and row to keep for the next start, if they changed
    /// (written by the painting thread, never by the game's input).
    fn note_last(&mut self) {
        if self.pref(Pref::Remember) != 0 {
            return;
        }
        let v = last_value(TABS[self.tab].label, self.sel[self.tab]);
        if v != self.saved_last {
            self.saved_last.clone_from(&v);
            self.save_last = Some(v);
        }
    }

    fn set_pref(&mut self, p: Pref, to: usize) {
        self.prefs[p as usize] = to;
        let stored = p.stored(to);
        gg_bridge::set_value(p.key(), (to != p.default()).then_some(stored.as_str()));
        if p == Pref::Key {
            KEY_VK.store(KEYS[to.min(KEYS.len() - 1)].1, Ordering::Relaxed);
        }
    }

    fn save_favorites(&self) {
        let joined = self.favorites.join(",");
        gg_bridge::set_value(
            "gg_favorites",
            (!joined.is_empty()).then_some(joined.as_str()),
        );
    }

    fn speed(&self) -> f32 {
        SPEEDS[self.pref(Pref::Anim).min(SPEEDS.len() - 1)].1
    }

    /// How far open the menu is, 0 to 1 (linear; the picture eases it).
    fn opening(&self, now: Instant) -> f32 {
        let s = self.speed();
        let t = now.saturating_duration_since(self.moved).as_secs_f32();
        match (self.open, s == 0.0) {
            (true, true) => 1.0,
            (false, true) => 0.0,
            (true, false) => (self.from + t / (0.24 * s)).min(1.0),
            (false, false) => (self.from - t / (0.17 * s)).max(0.0),
        }
    }

    fn open_menu(&mut self, now: Instant) {
        self.from = self.opening(now);
        self.moved = now;
        self.open = true;
        self.swallow = None;
        self.repeat = None;
        self.armed = None;
        self.rb_page = None;
        self.hover = None;
        if self.pref(Pref::Remember) != 0 {
            self.tab = 0;
        }
        OPEN.store(true, Ordering::Relaxed);
    }

    /// Closes for the other GG menu, opening. Its chord shares this one's
    /// bumper: a tab RB turned on the way to it is turned back.
    fn give_way(&mut self, now: Instant) {
        if let Some(tab) = self.rb_page.take() {
            self.tab = tab;
        }
        self.close(now, false);
    }

    fn close(&mut self, now: Instant, swallow: bool) {
        self.from = self.opening(now);
        self.moved = now;
        self.open = false;
        self.repeat = None;
        self.armed = None;
        self.rb_page = None;
        self.hover = None;
        self.swallow = swallow.then(|| Swallow {
            actions: self.held,
            pads: self.pads,
            vks: self.vks.clone(),
            until: now + SWALLOW_MAX,
        });
        self.note_last();
        OPEN.store(false, Ordering::Relaxed);
    }

    fn toast_at(&mut self, text: &str, kind: ToastKind, now: Instant, life: Duration) {
        push_toast(&mut self.toasts, text, kind, now, life);
    }

    /// A notice of a change, if the preference allows.
    fn notice(&mut self, text: &str, kind: ToastKind, now: Instant) {
        if self.pref(Pref::Toasts) == 0 {
            self.toast_at(text, kind, now, Duration::from_millis(1900));
        }
    }

    /// One poll of the input: whether the title gets nothing from it.
    fn poll(&mut self, held: u32, pads: u32, vks: &[u8], now: Instant) -> bool {
        let key = vks.contains(&key_vk());
        let chord = chord_held(self.pref(Pref::Chord), pads);
        let toggle = key || chord;
        let toggled = toggle && !self.toggle_held;
        self.toggle_held = toggle;
        if pads & RB == 0 {
            self.rb_page = None;
        }
        let pressed = held & !self.held;
        self.held = held;
        self.pads = pads;
        self.vks.clear();
        self.vks.extend_from_slice(vks);
        if !vks.is_empty() {
            self.from_pad = false;
        } else if pads != 0 {
            self.from_pad = true;
        }
        if toggled && !self.open && gg_bridge::f10_open() {
            // The F10 menu has the keys (it may be waiting for one to bind).
            return false;
        }
        if toggled {
            self.version += 1;
            if self.open {
                if let Some(tab) = self.rb_page.take().filter(|_| chord) {
                    self.tab = tab;
                }
                self.close(now, true);
            } else {
                self.open_menu(now);
            }
            return true;
        }
        if !self.open {
            if let Some(sw) = &self.swallow {
                if sw.active(held, pads, vks, now) {
                    return true;
                }
                self.swallow = None;
            }
            return false;
        }
        if pressed & settings::TOGGLE != 0 {
            // The F10 menu's key or buttons: it takes over in this same poll.
            self.close(now, false);
            return false;
        }
        if modmenu::chord_held(pads) {
            // GG Mod's chord: it opens in this same poll and closes this menu,
            // whose selection its d-pad press does not move.
            return true;
        }
        const DIRECTIONS: u32 = settings::UP | settings::DOWN | settings::LEFT | settings::RIGHT;
        let mut act = pressed & !(settings::TOGGLE | settings::FIRST_PERSON);
        match self.repeat {
            _ if pressed & DIRECTIONS != 0 => {
                let d = pressed & DIRECTIONS;
                self.repeat = Some((d & d.wrapping_neg(), now + REPEAT_AFTER));
            }
            Some((d, _)) if held & d == 0 => self.repeat = None,
            Some((d, at)) if now >= at => {
                act |= d;
                self.repeat = Some((d, now + REPEAT_EVERY));
            }
            _ => {}
        }
        if act != 0 {
            let tab = self.tab;
            self.act(act, now);
            if pressed & settings::NEXT_PAGE != 0 && pads & RB != 0 && self.tab != tab {
                self.rb_page.get_or_insert(tab);
            }
            self.version += 1;
        }
        true
    }

    fn act(&mut self, act: u32, now: Instant) {
        let n = TABS.len();
        if act & settings::BACK != 0 {
            self.close(now, true);
            return;
        }
        if act & (settings::PREV_PAGE | settings::NEXT_PAGE) != 0 {
            let next = act & settings::NEXT_PAGE != 0;
            self.tab = if next {
                (self.tab + 1) % n
            } else {
                (self.tab + n - 1) % n
            };
            self.tab_moved = now;
            self.tab_dir = if next { 1.0 } else { -1.0 };
            self.armed = None;
            return;
        }
        let list = listed(self.tab, &self.favorites);
        if list.is_empty() {
            return;
        }
        let at = skip_headers(&list, self.sel[self.tab]);
        if act & (settings::UP | settings::DOWN) != 0 {
            let len = list.len();
            let step = if act & settings::UP != 0 { len - 1 } else { 1 };
            let mut i = at;
            loop {
                i = (i + step) % len;
                if !matches!(list[i].0, Entry::ModHeader(_)) || i == at {
                    break;
                }
            }
            self.sel[self.tab] = i;
            self.armed = None;
            return;
        }
        let (e, row) = list[at].clone();
        if act & settings::RESET_ALL != 0 {
            self.pin(e, now);
        } else if act & (settings::LEFT | settings::RIGHT | settings::CONFIRM | settings::RESET)
            != 0
        {
            self.change(e, row, act, now);
        }
    }

    /// Pins the row to Favorites, or unpins it.
    fn pin(&mut self, e: Entry, now: Instant) {
        let Some(id) = e.id(mod_key) else {
            self.toast_at(
                "This row cannot be pinned",
                ToastKind::Info,
                now,
                Duration::from_millis(1400),
            );
            return;
        };
        if let Some(i) = self.favorites.iter().position(|f| *f == id) {
            self.favorites.remove(i);
            self.toast_at(
                "Unpinned from Favorites",
                ToastKind::Info,
                now,
                Duration::from_millis(1400),
            );
        } else {
            self.favorites.push(id);
            self.toast_at(
                "Pinned to Favorites",
                ToastKind::Done,
                now,
                Duration::from_millis(1400),
            );
        }
        self.save_favorites();
    }

    fn change(&mut self, e: Entry, row: Option<gg_bridge::Row>, act: u32, now: Instant) {
        let reset = act & settings::RESET != 0;
        let right = act & settings::RIGHT != 0;
        let left = act & settings::LEFT != 0;
        let confirm = act & settings::CONFIRM != 0;
        let id = e.id(mod_key);
        match e {
            Entry::Setting(key) => {
                let Some(row) = row else { return };
                let note = match (row.switch, row.flip) {
                    (Some(on), Some(flip)) if !reset => {
                        let want = if confirm { !on } else { right };
                        if want == on {
                            return;
                        }
                        gg_bridge::set(key, flip);
                        None
                    }
                    _ => {
                        let slider = tabs::numeric(&row.values) && row.values.len() >= 4;
                        let at = row.index.unwrap_or(0);
                        if slider
                            && !reset
                            && ((left && at == 0) || (right && at + 1 >= row.values.len()))
                        {
                            return;
                        }
                        let bits = if reset {
                            settings::RESET
                        } else if left {
                            settings::LEFT
                        } else if right {
                            settings::RIGHT
                        } else {
                            settings::CONFIRM
                        };
                        gg_bridge::press(key, bits)
                    }
                };
                let after = gg_bridge::rows(&[key]).pop().flatten();
                if let Some(id) = id {
                    self.flash.insert(id, now);
                }
                match (note, after) {
                    (Some(note), _) => {
                        self.toast_at(&note, ToastKind::Warn, now, Duration::from_millis(2600))
                    }
                    (None, Some(a))
                        if a.value != row.value
                            || a.index != row.index
                            || a.switch != row.switch =>
                    {
                        let (kind, when) = if a.live && !a.pending {
                            (ToastKind::Done, "now")
                        } else {
                            (ToastKind::Later, "at next start")
                        };
                        self.notice(
                            &format!("{}  ·  {}  ·  {when}", a.label, a.value),
                            kind,
                            now,
                        );
                    }
                    _ => {}
                }
            }
            Entry::Pref(p) => {
                let n = p.values().len();
                let at = self.pref(p);
                let to = if reset {
                    p.default()
                } else if p.switch() {
                    // Their values are On, Off.
                    if confirm { 1 - at } else { usize::from(left) }
                } else if left {
                    if at == 0 { n - 1 } else { at - 1 }
                } else {
                    (at + 1) % n
                };
                if to == at {
                    return;
                }
                self.set_pref(p, to);
                if let Some(id) = id {
                    self.flash.insert(id, now);
                }
                self.notice(
                    &format!("{}  ·  {}", p.label(), p.values()[to]),
                    ToastKind::Done,
                    now,
                );
            }
            Entry::Act(a) => {
                if !(confirm || right) {
                    return;
                }
                if a.asks()
                    && !self.armed.is_some_and(|(b, at)| {
                        b == a && now.saturating_duration_since(at) < ARMED_FOR
                    })
                {
                    self.armed = Some((a, now));
                    self.toast_at(
                        &format!("Press again: {}", a.label().to_lowercase()),
                        ToastKind::Warn,
                        now,
                        ARMED_FOR,
                    );
                    return;
                }
                self.armed = None;
                self.run(a, now);
            }
            Entry::Perf => {
                use larp_gpu::overlay::perf::{Size, set_size, size};
                let at = size() as u32;
                let to = if reset {
                    0
                } else if left {
                    (at + 2) % 3
                } else {
                    (at + 1) % 3
                };
                if to == at {
                    return;
                }
                set_size(Size::of(to));
                if let Some(id) = id {
                    self.flash.insert(id, now);
                }
                self.notice(
                    &format!("Performance panel  ·  {}", PERF_SIZES[to as usize]),
                    ToastKind::Done,
                    now,
                );
            }
            Entry::Mod(cid) => {
                if let Some((label, shown)) = mod_change(cid, act) {
                    if let Some(id) = id {
                        self.flash.insert(id, now);
                    }
                    self.notice(&format!("{label}  ·  {shown}"), ToastKind::Done, now);
                }
            }
            Entry::ModHeader(_) | Entry::Loaded(_) | Entry::InGgMod(_) => {}
        }
    }

    fn run(&mut self, a: Act, now: Instant) {
        match a {
            Act::OpenF10 => {
                self.close(now, false);
                gg_bridge::open_f10();
            }
            Act::Restart => {
                self.toast_at("Restarting…", ToastKind::Later, now, Duration::from_secs(3));
                if !gg_bridge::restart() {
                    self.toast_at(
                        "Could not start the game again",
                        ToastKind::Warn,
                        now,
                        Duration::from_secs(3),
                    );
                }
            }
            Act::ResetPrefs => {
                for p in PREFS {
                    self.set_pref(p, p.default());
                }
                self.toast_at(
                    "GG Engine preferences reset",
                    ToastKind::Done,
                    now,
                    Duration::from_millis(1800),
                );
            }
            Act::ClearFavorites => {
                self.favorites.clear();
                self.save_favorites();
                self.toast_at(
                    "Favorites cleared",
                    ToastKind::Done,
                    now,
                    Duration::from_millis(1800),
                );
            }
            Act::AnalogTriggers => {
                let on = crate::modules::gameinput::mouse::toggle_analog_triggers();
                self.notice(
                    &format!("{}  ·  {}", a.label(), if on { "On" } else { "Off" }),
                    ToastKind::Done,
                    now,
                );
            }
        }
    }

    /// What the painting thread needs, the toasts that ended taken away.
    fn snapshot(&mut self, now: Instant) -> Snap {
        let speed = self.speed();
        self.flash
            .retain(|_, at| now.saturating_duration_since(*at) < Duration::from_millis(600));
        if self
            .armed
            .is_some_and(|(_, at)| now.saturating_duration_since(at) >= ARMED_FOR)
        {
            self.armed = None;
        }
        let toasts = toast_views(&mut self.toasts, now, speed);
        Snap {
            open: self.open,
            opening: self.opening(now),
            tab: self.tab,
            sel: self.sel[self.tab],
            tab_age: now.saturating_duration_since(self.tab_moved).as_secs_f32(),
            tab_dir: self.tab_dir,
            prefs: self.prefs,
            favorites: self.favorites.clone(),
            toasts,
            flash: self
                .flash
                .iter()
                .map(|(k, at)| (k.clone(), now.saturating_duration_since(*at).as_secs_f32()))
                .collect(),
            from_pad: self.from_pad,
            armed: self.armed.map(|(a, _)| a),
            version: self.version,
            hover: self.hover,
            save_last: self.save_last.take(),
        }
    }
}

/// A press on a mod's control (`act`, the menu's actions pressed): the
/// control's label and its value as shown after, if it changed. Shared by the
/// GG Engine's Mods tab and the GG Mod menu.
fn mod_change(cid: usize, act: u32) -> Option<(String, String)> {
    let reset = act & settings::RESET != 0;
    let right = act & settings::RIGHT != 0;
    let left = act & settings::LEFT != 0;
    let confirm = act & settings::CONFIRM != 0;
    let (kind, steps, step, label) = {
        let r = api::registry();
        let c = r.controls.get(cid)?;
        (c.kind.clone(), c.steps(), c.step_of(), c.label.clone())
    };
    let value = match kind {
        api::Kind::Toggle if reset => 0.0,
        api::Kind::Toggle => {
            let on = step != 0;
            let want = if confirm { !on } else { right };
            if want == on {
                return None;
            }
            f32::from(u8::from(want))
        }
        api::Kind::Button => {
            if !(confirm || right) {
                return None;
            }
            0.0
        }
        api::Kind::Label(_) => return None,
        api::Kind::Slider { .. } | api::Kind::Choice(_) => {
            let wraps = matches!(kind, api::Kind::Choice(_));
            let to = if reset {
                0
            } else if left {
                if step == 0 {
                    if wraps { steps - 1 } else { 0 }
                } else {
                    step - 1
                }
            } else if step + 1 >= steps {
                if wraps { 0 } else { step }
            } else {
                step + 1
            };
            if to == step {
                return None;
            }
            let r = api::registry();
            r.controls.get(cid).map_or(0.0, |c| c.value_at(to))
        }
    };
    api::set_from_menu(cid, value).map(|shown| (label, shown))
}

const PERF_SIZES: [&str; 3] = ["Off", "Small", "Full"];

/// A notice from a mod (or anything else): shown in the menu, or alone at the
/// top of the screen while the menu is closed.
fn toast(text: &str, kind: ToastKind) {
    toast_for(text, kind, Duration::from_millis(2600));
}

/// A notice from the input layer (what `F5` just switched), shown as a mod's is.
pub(crate) fn notice(text: &str) {
    toast(text, ToastKind::Info);
}

/// [`toast`], shown for `life`.
fn toast_for(text: &str, kind: ToastKind, life: Duration) {
    let now = Instant::now();
    lock()
        .get_or_insert_with(|| Gg::new(now))
        .toast_at(text, kind, now, life);
    wake();
}

/// Closes the menu for the GG Mod menu, which just opened (what is held is the
/// GG Mod menu's to swallow).
fn close_for_other() {
    let now = Instant::now();
    let mut guard = lock();
    if let Some(g) = guard.as_mut().filter(|g| g.open) {
        g.give_way(now);
        g.version += 1;
        drop(guard);
        wake();
    }
}

/// Opens the menu from the GG Mod menu's "GG Engine" row (that menu closes itself).
fn open_from_other() {
    let now = Instant::now();
    let mut guard = lock();
    let g = guard.get_or_insert_with(|| Gg::new(now));
    if !g.open {
        g.open_menu(now);
        g.version += 1;
    }
    drop(guard);
    wake();
}

/// A mouse message of the game's window while a menu is open (only then does
/// `gameinput::mouse` pass them on, with the cursor let go): a move lights
/// what is under the pointer, a left click takes it, the wheel moves the
/// highlight. Nothing for a closed menu.
#[cfg(windows)]
pub(crate) fn window_message(hwnd: windows_sys::Win32::Foundation::HWND, message: u32, wparam: usize, lparam: isize) {
    use windows_sys::Win32::UI::WindowsAndMessaging as wm;
    let menu = if is_open() {
        0
    } else if modmenu::is_open() {
        1
    } else {
        return;
    };
    let at = || {
        let (x, y) = ((lparam & 0xffff) as i16 as i32, ((lparam >> 16) & 0xffff) as i16 as i32);
        let mut rect = windows_sys::Win32::Foundation::RECT::default();
        // SAFETY: a plain query on the window whose message this is.
        if unsafe { wm::GetClientRect(hwnd, &mut rect) } == 0 {
            return None;
        }
        let client = ((rect.right - rect.left).max(0) as u32, (rect.bottom - rect.top).max(0) as u32);
        Some((x, y, client))
    };
    let ev = match message {
        wm::WM_MOUSEMOVE => match at() {
            Some((x, y, client)) => Pointer::Move { x, y, client },
            None => return,
        },
        wm::WM_LBUTTONDOWN => match at() {
            Some((x, y, client)) => Pointer::Press { x, y, client },
            None => return,
        },
        wm::WM_MOUSEWHEEL => Pointer::Wheel(i32::from((wparam >> 16) as u16 as i16)),
        _ => return,
    };
    if menu == 0 {
        pointer_on(ev);
    } else {
        modmenu::pointer_on(ev);
    }
}

/// The pointer on this menu, while it is open.
fn pointer_on(ev: Pointer) {
    let Some(hits) = pointer::hits(0) else { return };
    let now = Instant::now();
    let changed = {
        let mut guard = lock();
        let Some(g) = guard.as_mut().filter(|g| g.open) else {
            return;
        };
        let hit = ev.hit(&hits).unwrap_or(Hit::Outside);
        let (changed, pressed) = match ev {
            Pointer::Move { .. } => (g.point(hit), false),
            Pointer::Press { .. } => {
                let lit = g.point(hit);
                let took = g.click(hit, now);
                (lit || took, took)
            }
            Pointer::Wheel(delta) => {
                let moved = g.wheel(delta);
                (moved, moved)
            }
        };
        if pressed {
            g.version += 1;
        }
        changed
    };
    if changed {
        wake();
    }
}

/// The settings menu's input, then the GG menu's share of a poll: `held`,
/// the menu actions held (`settings::UP` and the rest), `pads` the digital
/// pad buttons held, `vks` the keys held. Whether the title gets nothing
/// from this poll.
pub fn input(held: u32, pads: u32, vks: &[u8]) -> bool {
    // Menu off: the title gets the whole poll, nothing is swallowed.
    if !enabled() {
        return false;
    }
    // Photos' notice and the built-in benchmark row; Esc stops that run
    // (not an Esc that closes a menu: this poll is the menus' first).
    shots::start();
    shots::input(vks, crate::settings::is_open());
    let now = Instant::now();
    let opened;
    let (block, first, busy) = {
        let mut guard = lock();
        let g = guard.get_or_insert_with(|| Gg::new(now));
        let first = !g.read && gg_bridge::ready();
        if first {
            g.read_prefs(now);
        }
        let was = (
            g.open,
            g.sel,
            g.tab,
            g.toasts.len(),
            g.prefs,
            g.favorites.len(),
        );
        let was_open = g.open;
        let block = g.poll(held, pads, vks, now);
        opened = g.open && !was_open;
        let changed =
            was != (
                g.open,
                g.sel,
                g.tab,
                g.toasts.len(),
                g.prefs,
                g.favorites.len(),
            ) || g.flash.values().any(|t| *t == now);
        (block, first, changed || first || g.open)
    };
    if first {
        api::restore_saved();
    }
    if opened {
        modmenu::close_for_other();
    }
    if busy {
        wake();
    }
    block
}

/// What the painting thread reads of the menu's state at one moment.
struct Snap {
    open: bool,
    opening: f32,
    tab: usize,
    sel: usize,
    tab_age: f32,
    tab_dir: f32,
    prefs: [usize; PREFS.len()],
    favorites: Vec<String>,
    toasts: Vec<ToastView>,
    flash: HashMap<String, f32>,
    from_pad: bool,
    armed: Option<Act>,
    version: u64,
    hover: Option<Hit>,
    /// The page and row closed on, to keep in the menu's file.
    save_last: Option<String>,
}

impl Snap {
    fn pref(&self, p: Pref) -> usize {
        self.prefs[p as usize]
    }

    fn speed(&self) -> f32 {
        SPEEDS[self.pref(Pref::Anim).min(SPEEDS.len() - 1)].1
    }

    fn accent(&self) -> ((u8, u8, u8), (u8, u8, u8)) {
        let a = ACCENTS[self.pref(Pref::Accent).min(ACCENTS.len() - 1)];
        (a.1, a.2)
    }
}

/// The key a mod's control is pinned under (Favorites are kept comma-separated).
fn mod_key(id: usize) -> Option<String> {
    let r = api::registry();
    let c = r.controls.get(id)?;
    let m = r.mods.get(c.m)?;
    Some(pin_key(&m.name, &c.label))
}

fn pin_key(name: &str, label: &str) -> String {
    format!("{name}/{label}").replace(',', ";")
}

/// A tab's rows: each entry with the setting's row (for a setting). Settings
/// with no row as things stand (a start option hidden on this machine) are
/// left out, so the input and the picture count the same rows.
fn listed(tab: usize, favorites: &[String]) -> Vec<(Entry, Option<gg_bridge::Row>)> {
    let entries: Vec<Entry> = match TABS[tab].kind {
        TabKind::Fixed(list) => list.to_vec(),
        TabKind::Favorites => favorites
            .iter()
            .filter_map(|id| {
                Entry::from_id(id).or_else(|| {
                    let key = id.strip_prefix("m:")?;
                    let r = api::registry();
                    (0..r.controls.len())
                        .find(|&c| {
                            pin_key(&r.mods[r.controls[c].m].name, &r.controls[c].label) == key
                        })
                        .map(Entry::Mod)
                })
            })
            .collect(),
        TabKind::Mods => {
            let r = api::registry();
            let mut list = Vec::new();
            for (i, m) in r.mods.iter().enumerate() {
                list.push(Entry::ModHeader(i));
                // Controls on a GG Mod page show there (F9), one row here points to them.
                list.extend(
                    m.controls
                        .iter()
                        .filter(|&&c| r.controls[c].page.is_none())
                        .map(|&c| Entry::Mod(c)),
                );
                if m.controls.iter().any(|&c| r.controls[c].page.is_some()) {
                    list.push(Entry::InGgMod(i));
                }
            }
            if !r.loaded.is_empty() {
                list.push(Entry::ModHeader(usize::MAX));
                list.extend((0..r.loaded.len()).map(Entry::Loaded));
            }
            list
        }
    };
    let keys: Vec<&str> = entries
        .iter()
        .filter_map(|e| {
            if let Entry::Setting(k) = e {
                Some(*k)
            } else {
                None
            }
        })
        .collect();
    let mut rows = gg_bridge::rows(&keys).into_iter();
    entries
        .into_iter()
        .filter_map(|e| match e {
            Entry::Setting(_) => rows.next().flatten().map(|r| (e, Some(r))),
            _ => Some((e, None)),
        })
        .collect()
}

/// Row `at` of `list`, or the first after it that is no heading (the last row past the end).
fn skip_headers(list: &[(Entry, Option<gg_bridge::Row>)], at: usize) -> usize {
    let at = at.min(list.len().saturating_sub(1));
    (at..list.len())
        .find(|&i| !matches!(list[i].0, Entry::ModHeader(_)))
        .unwrap_or(at)
}

/// A row as painted (its animated parts at their targets; the painting thread eases them).
fn view(e: Entry, row: Option<&gg_bridge::Row>, s: &Snap) -> RowView {
    let id = e.id(mod_key);
    let star = id.as_ref().is_some_and(|id| s.favorites.contains(id));
    let flash = id
        .as_ref()
        .and_then(|id| s.flash.get(id))
        .map_or(0.0, |age| (1.0 - age / 0.5).max(0.0));
    let mut v = RowView {
        label: String::new(),
        value: String::new(),
        control: Control::Info,
        dim: false,
        pending: false,
        live: true,
        star,
        warn: false,
        knob: 0.0,
        fill: 0.0,
        flash,
        about: String::new(),
        notes: Vec::new(),
    };
    match e {
        Entry::Setting(_) => {
            let Some(r) = row else { return v };
            v.label = r.label.clone();
            v.value = r.value.clone();
            v.dim = r.dim;
            v.pending = r.pending;
            v.live = r.live;
            v.about = r.about.clone();
            v.notes = r.notes.clone();
            v.control = match (r.switch, r.index) {
                (Some(on), _) => {
                    v.knob = f32::from(u8::from(on));
                    Control::Switch
                }
                (None, Some(at)) if r.values.len() >= 2 => {
                    let n = r.values.len();
                    v.fill = at as f32 / (n - 1) as f32;
                    Control::Choice {
                        n,
                        at,
                        slider: n >= 4 && tabs::numeric(&r.values),
                    }
                }
                _ => Control::Info,
            };
        }
        Entry::Pref(p) => {
            let at = s.pref(p);
            let values = p.values();
            v.label = p.label().to_owned();
            v.value = values[at].to_owned();
            v.about = p.about().to_owned();
            if p.switch() {
                v.knob = f32::from(u8::from(at == 0));
                v.control = Control::Switch;
            } else {
                let n = values.len();
                v.fill = at as f32 / (n - 1).max(1) as f32;
                v.control = Control::Choice {
                    n,
                    at,
                    slider: matches!(p, Pref::Scale | Pref::Opacity),
                };
            }
        }
        Entry::Act(a) => {
            v.label = a.label().to_owned();
            v.value = if s.armed == Some(a) {
                "Again?".to_owned()
            } else {
                a.button().to_owned()
            };
            v.about = a.about().to_owned();
            v.control = Control::Button;
        }
        Entry::Perf => {
            let at = larp_gpu::overlay::perf::size() as usize;
            let key = larp_gpu::overlay::perf::KEY_NAME;
            v.label = format!("Performance panel ({key})");
            v.value = PERF_SIZES[at.min(2)].to_owned();
            v.about = format!(
                "The corner panel of frame times, GPU load and memory, as {key} cycles it: off, small, full. \
                 Right after a stutter, {} keeps the last {} s of frame times in logs\\ for Send problems.",
                larp_core::freezeclip::KEY_NAME,
                larp_core::freezeclip::SECS
            );
            v.control = Control::Choice {
                n: 3,
                at,
                slider: false,
            };
            v.fill = at as f32 / 2.0;
        }
        Entry::ModHeader(m) => mod_header_view(m, &mut v),
        Entry::Mod(cid) => mod_view(cid, &mut v),
        Entry::InGgMod(m) => {
            let r = api::registry();
            let n = r
                .mods
                .get(m)
                .map_or(0, |md| md.controls.iter().filter(|&&c| r.controls[c].page.is_some()).count());
            let key = modmenu::key_name();
            v.label = format!("In GG Mod ({key})");
            v.value = format!("{n} controls");
            v.about = format!("This mod put these controls on the GG Mod menu's pages: press {key} (RB + D-pad Down on a controller) to use them.");
            v.control = Control::Info;
        }
        Entry::Loaded(i) => {
            let r = api::registry();
            v.label = r.loaded.get(i).cloned().unwrap_or_default();
            v.value = "Loaded".to_owned();
            v.about = "A DLL larp loaded from a mods folder. It registered nothing with GG Engine; a mod that exports gg_mod_init gets its own switches, sliders and buttons here.".to_owned();
            v.control = Control::Info;
        }
    }
    v
}

/// A mod's name over its controls (`m`, `usize::MAX` for the DLLs that registered nothing).
fn mod_header_view(m: usize, v: &mut RowView) {
    let r = api::registry();
    match r.mods.get(m) {
        Some(md) => {
            v.label = md.name.clone();
            v.value = match (md.version.is_empty(), md.author.is_empty()) {
                (false, false) => {
                    format!("v{}  ·  {}", md.version.trim_start_matches('v'), md.author)
                }
                (false, true) => format!("v{}", md.version.trim_start_matches('v')),
                (true, false) => md.author.clone(),
                (true, true) => String::new(),
            };
        }
        None => {
            v.label = "Loaded from the mods folders".to_owned();
            v.value = format!("{} files", r.loaded.len());
        }
    }
    v.control = Control::Header;
}

/// A mod's control as a row: its label, value, help and control.
fn mod_view(cid: usize, v: &mut RowView) {
    let r = api::registry();
    if let Some(c) = r.controls.get(cid) {
        v.label = c.label.clone();
        v.about = if let Some(why) = &c.off {
            // Greyed out by the mod (`set_disabled`): why, in its place.
            v.dim = true;
            why.clone()
        } else if c.about.is_empty() {
            r.mods.get(c.m).map(|m| m.about.clone()).unwrap_or_default()
        } else {
            c.about.clone()
        };
        v.value = c.shown();
        v.control = match &c.kind {
            api::Kind::Toggle => {
                v.knob = f32::from(u8::from(c.value != 0.0));
                Control::Switch
            }
            api::Kind::Slider { .. } | api::Kind::Choice(_) => {
                let (n, at) = (c.steps(), c.step_of().min(c.steps().saturating_sub(1)));
                v.fill = at as f32 / (n - 1).max(1) as f32;
                Control::Choice {
                    n,
                    at,
                    slider: matches!(c.kind, api::Kind::Slider { .. }),
                }
            }
            api::Kind::Button => Control::Button,
            api::Kind::Label(_) => Control::Info,
        };
    }
}

/// The footer's key hints for the keyboard, an Xbox pad or a PlayStation pad.
fn hints(s: &Snap, ps: bool) -> Vec<Hint> {
    key_hints(s.from_pad, ps, KEYS[s.pref(Pref::Key).min(KEYS.len() - 1)].0)
}

/// The label of the hint for turning the page.
const PAGE_HINT: &str = "Tabs";

/// The footer's key hints, by whether the pad was used last, whether its
/// prompts are PlayStation's and the key that closes the menu.
fn key_hints(from_pad: bool, ps: bool, close: &str) -> Vec<Hint> {
    let key = |t: &str| Cap::Key(t.to_owned());
    if !from_pad {
        return vec![
            Hint {
                keys: vec![key("↑"), key("↓")],
                label: "Move".into(),
            },
            Hint {
                keys: vec![key("←"), key("→")],
                label: "Change".into(),
            },
            Hint {
                keys: vec![key("Space")],
                label: "Default".into(),
            },
            Hint {
                keys: vec![key("F")],
                label: "Pin".into(),
            },
            Hint {
                keys: vec![key("Q"), key("E")],
                label: PAGE_HINT.into(),
            },
            Hint {
                keys: vec![key(close)],
                label: "Close".into(),
            },
        ];
    }
    let (a, b, x, y, lb, rb) = if ps {
        (
            FaceButton::Cross,
            FaceButton::Circle,
            FaceButton::Square,
            FaceButton::Triangle,
            "L1",
            "R1",
        )
    } else {
        (
            FaceButton::A,
            FaceButton::B,
            FaceButton::X,
            FaceButton::Y,
            "LB",
            "RB",
        )
    };
    vec![
        Hint {
            keys: vec![key("D-pad")],
            label: "Move".into(),
        },
        Hint {
            keys: vec![Cap::Face(a)],
            label: "Change".into(),
        },
        Hint {
            keys: vec![Cap::Face(x)],
            label: "Default".into(),
        },
        Hint {
            keys: vec![Cap::Face(y)],
            label: "Pin".into(),
        },
        Hint {
            keys: vec![key(lb), key(rb)],
            label: PAGE_HINT.into(),
        },
        Hint {
            keys: vec![Cap::Face(b)],
            label: "Close".into(),
        },
    ]
}

/// Takes the hint for turning the page out of the footer's: the header shows
/// it beside the page's name.
fn take_page_hint(hints: &mut Vec<Hint>) -> Option<Hint> {
    let at = hints.iter().position(|h| h.label == PAGE_HINT)?;
    Some(hints.remove(at))
}

/// The frame rate on screen: the swap chain's presents and, under AMD's
/// frame generation swap chain, the frames it generated itself.
struct Meter {
    last: Option<(Instant, u64)>,
    fps: Option<f32>,
    history: VecDeque<f32>,
    pushed: Instant,
}

impl Meter {
    fn sample(&mut self, now: Instant) {
        let presents = overlay::perf::shown();
        let Some((at, was)) = self.last else {
            self.last = Some((now, presents));
            return;
        };
        let dt = now.saturating_duration_since(at).as_secs_f32();
        if dt < 0.25 {
            return;
        }
        let rate = presents.saturating_sub(was) as f32 / dt;
        let f = self.fps.map_or(rate, |f| f * 0.4 + rate * 0.6);
        self.fps = Some(f);
        FPS.store(f.to_bits(), Ordering::Relaxed);
        self.last = Some((now, presents));
        if now.saturating_duration_since(self.pushed) >= Duration::from_millis(500) {
            self.pushed = now;
            self.history.push_back(f);
            while self.history.len() > 60 {
                self.history.pop_front();
            }
        }
    }
}

/// The parts that move, eased towards their targets by the time that passed.
#[derive(Default)]
struct Anim {
    last: Option<Instant>,
    tab: Option<usize>,
    tab_at: f32,
    sel_at: f32,
    scroll: f32,
    knobs: HashMap<String, f32>,
    fills: HashMap<String, f32>,
}

impl Anim {
    /// `v` a step towards `to`, by a time constant `tau` (seconds, 0: at once).
    fn ease(v: &mut f32, to: f32, dt: f32, tau: f32, eps: f32) -> bool {
        if tau <= 0.0 || (*v - to).abs() < eps {
            *v = to;
            return false;
        }
        *v += (to - *v) * (1.0 - (-dt / tau).exp());
        if (*v - to).abs() < eps {
            *v = to;
            return false;
        }
        true
    }
}

/// A menu's layout as last measured, and what it was measured for: the
/// output, the size preference, the card, the menu and the text's look.
/// The page names are measured again only when one of those changes.
type LayoutMemo = Option<((u64, usize, bool, paint::Theme, (u64, bool)), paint::Layout)>;

/// The layout of the menu `theme` with the page names `labels`, for the
/// output `out` and the size preference `size`.
fn layout_of<'a, G: paint::Glyphs>(
    memo: &mut LayoutMemo,
    out: u64,
    size: usize,
    card: bool,
    theme: paint::Theme,
    labels: impl Iterator<Item = &'a str>,
    g: &mut paint::Cached<G>,
) -> paint::Layout {
    let key = (out, size, card, theme, paint::look_now());
    if let Some((k, lay)) = memo
        && *k == key
    {
        return *lay;
    }
    let lay = paint::layout_for(paint::Layout::fit(out, tabs::scale(size)), labels, card, g);
    *memo = Some((key, lay));
    lay
}

fn painter(w: u32, h: u32, px: Vec<[u8; 4]>) -> overlay::Painter {
    let px = Arc::new(px);
    Arc::new(move |ow: u32, oh: u32| {
        let out = (u64::from(ow) << 32) | u64::from(oh);
        if OUTPUT.swap(out, Ordering::Relaxed) != out
            && let Some(t) = WORKER.get()
        {
            t.unpark();
        }
        Some((w, h, px.as_ref().clone()))
    })
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Showing {
    Nothing,
    Menu,
    Toasts,
}

/// The painting thread: forever, the menu's next picture when anything moved.
fn worker() {
    let mut glyphs: Option<paint::Cached<gdi::Gdi>> = None;
    let mut glyphs_failed = false;
    let mut base = None;
    let mut layout: LayoutMemo = None;
    let mut last: Option<Model> = None;
    let mut last_toasts: Option<(Vec<ToastView>, f32)> = None;
    let mut showing = Showing::Nothing;
    let mut meter = Meter {
        last: None,
        fps: None,
        history: VecDeque::new(),
        pushed: Instant::now(),
    };
    let mut anim = Anim::default();
    // The rows as last read (tab, menu version, mods version, when), and whether the prompts are PlayStation's.
    let mut cached: Option<(
        (usize, u64, usize, Instant),
        Vec<(Entry, Option<gg_bridge::Row>)>,
        bool,
    )> = None;
    loop {
        let began = Instant::now();
        meter.sample(began);
        let snap = lock().as_mut().map(|g| g.snapshot(began));
        let Some(snap) = snap else {
            std::thread::park_timeout(Duration::from_millis(500));
            continue;
        };
        if let Some(v) = &snap.save_last {
            // Here, not on the game's input thread: the file is written.
            gg_bridge::set_value(LAST_KEY, Some(v));
        }
        if glyphs.is_none() && !glyphs_failed {
            match gdi::Gdi::new(larp_core::i18n::language().starts_with("zh")) {
                Some(g) => glyphs = Some(paint::Cached::new(g)),
                None => {
                    glyphs_failed = true;
                    tracing::warn!("gg engine: no GDI device context; the menu cannot be drawn");
                }
            }
        }
        let Some(g) = glyphs.as_mut() else {
            std::thread::park_timeout(Duration::from_millis(500));
            continue;
        };
        let out = OUTPUT.load(Ordering::Relaxed);
        let k = paint::Layout::fit(out, tabs::scale(snap.pref(Pref::Scale))).k;
        let speed = snap.speed();
        if !snap.open && snap.opening <= 0.0 {
            let accent = snap.accent();
            anim.last = None;
            if last.take().is_some() {
                // Closed: nothing left to point at.
                pointer::publish(0, None);
            }
            // The notices, and a mod's prompt under them.
            let mut strip = snap.toasts;
            let prompt = prompt::lines(began);
            let only_prompt = strip.is_empty();
            strip.extend(prompt);
            if !strip.is_empty() {
                let moving = strip.iter().any(|t| t.shown < 1.0);
                let now_toasts = (strip, k);
                if last_toasts.as_ref() != Some(&now_toasts) || showing != Showing::Toasts {
                    match paint::paint_toasts(&now_toasts.0, k, accent, g) {
                        Some((w, h, px)) => overlay::show_gg(painter(w, h, px), GgSide::Top),
                        None => overlay::hide_gg(),
                    }
                    last_toasts = Some(now_toasts);
                    showing = Showing::Toasts;
                }
                // A new prompt wakes the thread; one not said again is over within this.
                pause(began, moving, Duration::from_millis(if only_prompt { 250 } else { 100 }));
                continue;
            }
            if showing != Showing::Nothing {
                overlay::hide_gg();
                showing = Showing::Nothing;
                last_toasts = None;
            }
            std::thread::park_timeout(Duration::from_millis(500));
            continue;
        }
        last_toasts = None;

        // The rows and their targets: read again after a press, a change of a
        // mod, or a quarter of a second (a change from elsewhere), not at every
        // frame, so the settings' lock is left to the game.
        let mods = api::CHANGES.load(Ordering::Relaxed);
        let fresh = cached.as_ref().is_some_and(|((tab, version, m, at), ..)| {
            *tab == snap.tab
                && *version == snap.version
                && *m == mods
                && began.saturating_duration_since(*at) < Duration::from_millis(250)
        });
        if !fresh {
            let list = listed(snap.tab, &snap.favorites);
            let ps = gg_bridge::rows(&["+prompts"])
                .pop()
                .flatten()
                .and_then(|r| r.index)
                == Some(2);
            cached = Some(((snap.tab, snap.version, mods, began), list, ps));
        }
        let Some((_, list, ps)) = cached.as_ref() else {
            continue;
        };
        let (list, ps) = (list, *ps);
        let mut rows: Vec<RowView> = list
            .iter()
            .map(|(e, r)| view(*e, r.as_ref(), &snap))
            .collect();
        let ids: Vec<String> = list
            .iter()
            .enumerate()
            .map(|(i, (e, _))| e.id(mod_key).unwrap_or_else(|| format!("#{i}")))
            .collect();
        let sel = skip_headers(list, snap.sel);
        let card = TABS[snap.tab].label == "Home";
        let lay = layout_of(
            &mut layout,
            out,
            snap.pref(Pref::Scale),
            card,
            paint::Theme::Engine,
            TABS.iter().map(|t| t.label),
            g,
        );
        let shown_rows = lay.visible_rows() as f32;

        // Ease what moves.
        let dt = anim.last.map_or(0.0, |t| {
            began.saturating_duration_since(t).as_secs_f32().min(0.1)
        });
        anim.last = Some(began);
        let tau = |base: f32| base * speed;
        let mut moving = false;
        if anim.tab != Some(snap.tab) {
            // A new tab: its highlight and scroll start where they belong.
            let first = anim.tab.is_none();
            anim.tab = Some(snap.tab);
            anim.sel_at = sel as f32;
            anim.scroll = scroll_target(sel, rows.len(), shown_rows, anim.scroll.min(sel as f32));
            if first {
                anim.tab_at = snap.tab as f32;
            }
        }
        moving |= Anim::ease(&mut anim.tab_at, snap.tab as f32, dt, tau(0.06), 0.002);
        moving |= Anim::ease(&mut anim.sel_at, sel as f32, dt, tau(0.045), 0.002);
        let scroll_to = scroll_target(sel, rows.len(), shown_rows, anim.scroll);
        moving |= Anim::ease(&mut anim.scroll, scroll_to, dt, tau(0.06), 0.002);
        for (r, id) in rows.iter_mut().zip(&ids) {
            if r.control == Control::Switch {
                let v = anim.knobs.entry(id.clone()).or_insert(r.knob);
                moving |= Anim::ease(v, r.knob, dt, tau(0.04), 0.004);
                r.knob = *v;
            }
            if let Control::Choice { .. } = r.control {
                let v = anim.fills.entry(id.clone()).or_insert(r.fill);
                moving |= Anim::ease(v, r.fill, dt, tau(0.05), 0.003);
                r.fill = *v;
            }
            moving |= r.flash > 0.0;
        }
        let shift_for = 0.2 * speed;
        let shift = if shift_for > 0.0 && snap.tab_age < shift_for {
            moving = true;
            let t = snap.tab_age / shift_for;
            snap.tab_dir * (1.0 - t) * (1.0 - t) * (1.0 - t)
        } else {
            0.0
        };
        moving |= snap.opening > 0.0 && snap.opening < 1.0;
        moving |= snap.toasts.iter().any(|t| t.shown < 1.0);

        let tab = &TABS[snap.tab];
        let count = match tab.kind {
            TabKind::Favorites => format!("{} pinned", rows.len()),
            TabKind::Mods => {
                let r = api::registry();
                format!("{} mods  ·  {} controls", r.mods.len(), r.controls.len())
            }
            TabKind::Fixed(_) => format!(
                "{} settings",
                rows.iter().filter(|r| r.control != Control::Header).count()
            ),
        };
        let empty = rows.is_empty().then(|| match tab.kind {
            TabKind::Favorites => "Nothing pinned yet. Press F (Y on a controller) on any row to pin it here.".to_owned(),
            TabKind::Mods => "No mods yet. Put a DLL that exports gg_mod_init in a mods folder (docs/gg-engine.md) and its switches, sliders and buttons show up here.".to_owned(),
            TabKind::Fixed(_) => "Nothing to show here on this machine.".to_owned(),
        });
        let card = card.then(|| {
            let out = OUTPUT.load(Ordering::Relaxed);
            let find = |key: &'static str| {
                list.iter()
                    .find(|(e, _)| *e == Entry::Setting(key))
                    .and_then(|(_, r)| r.as_ref())
                    .map(|r| r.value.clone())
            };
            let mut lines = Vec::new();
            if out != 0 {
                lines.push((
                    "Output".to_owned(),
                    format!("{} × {}", out >> 32, out & 0xFFFF_FFFF),
                ));
            }
            if let Some(u) = find("upscaler") {
                lines.push(("Upscaler".to_owned(), u));
            }
            if let Some(f) = find("frame_generation") {
                lines.push(("Frame gen".to_owned(), f));
            }
            if let Some(rt) = larp_gpu::ray_tracing() {
                lines.push(("Ray tracing".to_owned(), ray_tracing_line(rt)));
            }
            Card {
                fps: meter.fps,
                history: meter.history.iter().copied().collect(),
                lines,
            }
        });
        let mut footer = if snap.pref(Pref::Hints) == 0 {
            hints(&snap, ps)
        } else {
            Vec::new()
        };
        let page_hint = take_page_hint(&mut footer);
        let model = Model {
            theme: paint::Theme::Engine,
            lay,
            accent: snap.accent(),
            opacity: tabs::opacity(snap.pref(Pref::Opacity)),
            side: snap.pref(Pref::Side).min(2) as u8,
            open: snap.opening,
            tabs: TABS
                .iter()
                .map(|t| TabView {
                    icon: t.icon,
                    letter: t.letter,
                    label: t.label.to_owned(),
                    about: t.about.to_owned(),
                })
                .collect(),
            tab: snap.tab,
            tab_at: anim.tab_at,
            shift,
            title: tab.label.to_owned(),
            count,
            rows,
            sel,
            hover_row: match snap.hover {
                Some(Hit::Row(i)) => Some(i),
                _ => None,
            },
            hover_tab: match snap.hover {
                Some(Hit::Tab(t)) => Some(t),
                _ => None,
            },
            sel_at: anim.sel_at,
            scroll: anim.scroll,
            chips: (snap.pref(Pref::Stats) == 0).then(|| Chips {
                fps: meter.fps.map(|f| f.round() as u32),
                gpu: overlay::perf::gpu_busy().map(|b| b.round().clamp(0.0, 100.0) as u32),
            }),
            card,
            empty,
            page_hint,
            hints: footer,
            motion: speed > 0.0,
            toasts: snap.toasts.clone(),
            version: format!("v{}", env!("CARGO_PKG_VERSION")),
        };
        if last.as_ref() != Some(&model) || showing != Showing::Menu {
            let (w, h, px) = paint::paint(&model, g, &mut base);
            let side = match model.side {
                0 => GgSide::Left,
                1 => GgSide::Right,
                _ => GgSide::Middle,
            };
            overlay::show_gg(painter(w, h, px), side);
            pointer::publish(0, Some(hits_of(&model, (w, h), out, side, g)));
            last = Some(model);
            showing = Showing::Menu;
        }
        pause(began, moving, Duration::from_millis(250));
    }
}

/// Where the panel `m` (a picture `size` big, docked to `side` on the output
/// `out`) puts its page names and rows, for the mouse pointer.
fn hits_of<G: paint::Glyphs>(
    m: &Model,
    size: (u32, u32),
    out: u64,
    side: GgSide,
    g: &mut paint::Cached<G>,
) -> pointer::Hits {
    let out = ((out >> 32) as u32, out as u32);
    let mut tabs = [paint::Rect::default(); paint::MAX_TABS];
    let (tab_count, _) = paint::tab_rects(&m.lay, m.tabs.iter().map(|t| t.label.as_str()), g, &mut tabs);
    pointer::Hits {
        at: overlay::gg_origin(size, out, side),
        out,
        lay: m.lay,
        tabs,
        tab_count,
        scroll: m.scroll,
        rows: m.rows.len(),
    }
}

/// Waits for the next frame: about a sixtieth of a second while something
/// moves, else until woken or `idle` passed.
fn pause(began: Instant, moving: bool, idle: Duration) {
    if moving {
        let frame = Duration::from_micros(16_667);
        if let Some(rest) = frame.checked_sub(began.elapsed()) {
            std::thread::sleep(rest);
        }
    } else {
        std::thread::park_timeout(idle);
    }
}

/// The first row to show so that `sel` is in view with a row of room around it.
fn scroll_target(sel: usize, count: usize, shown: f32, now: f32) -> f32 {
    let max = (count as f32 - shown).max(0.0);
    let sel = sel as f32;
    let mut to = now.round();
    if sel < to + 1.0 {
        to = sel - 1.0;
    }
    if sel > to + shown - 2.0 {
        to = sel - shown + 2.0;
    }
    to.clamp(0.0, max)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_page_keys_move_from_the_footer_to_the_header() {
        for (from_pad, ps) in [(false, false), (true, false), (true, true)] {
            let mut footer = key_hints(from_pad, ps, "F11");
            let n = footer.len();
            let page = take_page_hint(&mut footer).expect("the page keys");
            assert_eq!(page.keys.len(), 2);
            assert_eq!(footer.len(), n - 1);
            assert!(footer.iter().all(|h| h.label != PAGE_HINT));
            assert_eq!(footer.last().map(|h| h.label.as_str()), Some("Close"));
            assert!(take_page_hint(&mut footer).is_none());
        }
        assert!(take_page_hint(&mut Vec::new()).is_none(), "hints switched off: none in the header");
    }

    #[test]
    fn the_scroll_keeps_a_row_of_room_and_stays_in_the_list() {
        assert_eq!(scroll_target(0, 20, 9.0, 0.0), 0.0);
        assert_eq!(scroll_target(8, 20, 9.0, 0.0), 1.0);
        assert_eq!(scroll_target(19, 20, 9.0, 0.0), 11.0);
        assert_eq!(scroll_target(3, 20, 9.0, 5.0), 2.0);
        assert_eq!(scroll_target(5, 6, 9.0, 0.0), 0.0);
    }

    #[test]
    fn easing_reaches_its_target_and_off_is_at_once() {
        let mut v = 0.0;
        assert!(!Anim::ease(&mut v, 1.0, 0.016, 0.0, 0.001));
        assert_eq!(v, 1.0);
        let mut v = 0.0;
        let mut steps = 0;
        while Anim::ease(&mut v, 1.0, 0.016, 0.045, 0.002) {
            steps += 1;
            assert!(steps < 100);
        }
        assert_eq!(v, 1.0);
        assert!(steps > 3);
    }

    #[test]
    fn the_menu_opens_and_closes_on_its_key_and_the_title_gets_nothing_meanwhile() {
        let now = Instant::now();
        let mut g = Gg::new(now);
        // F11 down: opens; held: nothing more; the title gets nothing.
        assert!(g.poll(0, 0, &[0x7A], now));
        assert!(g.open);
        assert!(g.poll(0, 0, &[0x7A], now));
        assert!(g.open);
        // Up, then down again: closes, and swallows the key until it is up.
        assert!(g.poll(0, 0, &[], now));
        assert!(g.poll(0, 0, &[0x7A], now));
        assert!(!g.open);
        assert!(g.poll(0, 0, &[0x7A], now));
        assert!(!g.poll(0, 0, &[], now));
        OPEN.store(false, Ordering::Relaxed);
    }

    #[test]
    fn gg_mods_chord_leaves_this_menu_as_it_was() {
        let now = Instant::now();
        let mut g = Gg::new(now);
        g.poll(0, RB | DPAD_UP, &[], now);
        g.poll(0, 0, &[], now);
        assert!(g.open);
        let (tab, sel) = (g.tab, g.sel);
        // RB turns the tab; d-pad down with it is GG Mod's chord, not a move
        // here (nor the start of a held direction's repeat).
        g.poll(settings::NEXT_PAGE, RB, &[], now);
        assert_ne!(g.tab, tab);
        assert!(g.poll(settings::NEXT_PAGE | settings::DOWN, RB | modmenu::DPAD_DOWN, &[], now));
        assert_eq!(g.sel, sel);
        assert!(g.repeat.is_none());
        // GG Mod opens and closes this one: on the tab it was on before the bumper.
        g.give_way(now);
        assert!(!g.open);
        assert_eq!(g.tab, tab);
        assert_eq!(g.rb_page, None);
        OPEN.store(false, Ordering::Relaxed);
    }

    fn settings_tab() -> usize {
        TABS.iter().position(|t| t.label == "GG settings").unwrap()
    }

    #[test]
    fn a_click_turns_to_a_page_or_presses_a_row_and_anywhere_else_does_nothing() {
        // Its changes go to the menu's file: none is installed meanwhile.
        let _globals = crate::settings::test_globals();
        let now = Instant::now();
        let mut g = Gg::new(now);
        g.open_menu(now);
        let t = settings_tab();
        assert!(g.click(Hit::Tab(t), now));
        assert_eq!((g.tab, g.tab_dir), (t, 1.0));
        assert!(!g.click(Hit::Tab(t), now), "its own page: nothing");
        assert!(!g.click(Hit::Tab(TABS.len() + 3), now), "no such page: nothing");
        let (tab, sel, prefs, favorites) = (g.tab, g.sel, g.prefs, g.favorites.clone());
        for hit in [Hit::Outside, Hit::Panel, Hit::Row(999)] {
            assert!(!g.click(hit, now), "{hit:?}");
        }
        assert_eq!((g.tab, g.sel, g.prefs, g.favorites.clone()), (tab, sel, prefs, favorites));
        assert!(g.open, "a click beside the panel leaves it open");
        // A row: chosen and pressed as Enter presses it (the accent steps on).
        let accent = TABS[t].kind;
        assert!(matches!(accent, TabKind::Fixed(l) if l[0] == Entry::Pref(Pref::Accent)));
        assert!(g.click(Hit::Row(0), now));
        assert_eq!(g.pref(Pref::Accent), 1);
        // A switch flips; a click on the chosen row presses it again.
        let stats = 5;
        assert!(matches!(TABS[t].kind, TabKind::Fixed(l) if l[stats] == Entry::Pref(Pref::Stats)));
        assert!(g.click(Hit::Row(stats), now));
        assert_eq!((g.sel[t], g.pref(Pref::Stats)), (stats, 1));
        assert!(g.click(Hit::Row(stats), now));
        assert_eq!(g.pref(Pref::Stats), 0);
        // An action that asks: the first click asks, the second does it.
        g.favorites.push("p:gg_accent".into());
        let clear = 12;
        assert!(matches!(TABS[t].kind, TabKind::Fixed(l) if l[clear] == Entry::Act(Act::ClearFavorites)));
        g.click(Hit::Row(clear), now);
        assert_eq!(g.armed.map(|a| a.0), Some(Act::ClearFavorites));
        assert_eq!(g.favorites.len(), 1);
        g.click(Hit::Row(clear), now);
        assert!(g.favorites.is_empty());
        OPEN.store(false, Ordering::Relaxed);
    }

    #[test]
    fn the_wheel_moves_the_highlight_a_row_a_notch_and_stops_at_the_ends() {
        let now = Instant::now();
        let mut g = Gg::new(now);
        g.open_menu(now);
        let t = settings_tab();
        g.turn_to(t, now);
        assert!(g.wheel(-120));
        assert_eq!(g.sel[t], 1);
        assert!(!g.wheel(-60), "half a notch: not yet");
        assert!(g.wheel(-60));
        assert_eq!(g.sel[t], 2);
        assert!(g.wheel(360));
        assert_eq!(g.sel[t], 0);
        assert!(!g.wheel(120), "the top: it stays");
        assert_eq!(g.sel[t], 0);
        g.wheel(-120 * 100);
        assert_eq!(g.sel[t], 8, "at most eight rows for one message");
        assert!(!g.from_pad);
        OPEN.store(false, Ordering::Relaxed);
    }

    #[test]
    fn the_pointer_lights_rows_and_page_names_only_and_a_closed_menu_forgets_it() {
        let now = Instant::now();
        let mut g = Gg::new(now);
        g.open_menu(now);
        assert!(g.point(Hit::Row(2)));
        assert!(!g.point(Hit::Row(2)), "the same row: nothing to paint");
        assert!(g.point(Hit::Tab(1)));
        assert!(g.point(Hit::Panel));
        assert_eq!(g.hover, None);
        assert!(!g.point(Hit::Outside));
        g.point(Hit::Row(1));
        assert_eq!(g.snapshot(now).hover, Some(Hit::Row(1)));
        g.close(now, false);
        assert_eq!(g.hover, None);
        // The keys work as before after the mouse.
        g.open_menu(now);
        let tab = g.tab;
        g.poll(settings::NEXT_PAGE, 0, &[0x45], now);
        assert_eq!(g.tab, (tab + 1) % TABS.len());
        OPEN.store(false, Ordering::Relaxed);
    }

    #[test]
    fn the_last_page_and_row_are_kept_by_name_and_read_back() {
        let labels = || TABS.iter().map(|t| t.label);
        assert_eq!(parse_last(&last_value("Performance", 3), labels()), Some((2, 3)));
        assert_eq!(parse_last(" camera & driving / 1 ", labels()), Some((3, 1)));
        assert_eq!(parse_last("Gone/1", labels()), None, "a page no longer there");
        for bad in ["", "Home", "Home/", "Home/x", "/3", "Home/-1"] {
            assert_eq!(parse_last(bad, labels()), None, "{bad:?}");
        }
        assert_eq!(parse_last("Home/99999999", labels()), Some((0, 999)));
    }

    #[test]
    fn closing_notes_the_page_and_row_once_and_the_next_start_opens_there() {
        let now = Instant::now();
        let mut g = Gg::new(now);
        g.open_menu(now);
        g.turn_to(2, now);
        g.sel[2] = 4;
        g.close(now, false);
        assert_eq!(g.snapshot(now).save_last.as_deref(), Some("Performance/4"));
        assert_eq!(g.snapshot(now).save_last, None, "written once");
        // Closed again where it was: nothing to write.
        g.open_menu(now);
        g.close(now, false);
        assert_eq!(g.snapshot(now).save_last, None);
        // The next start: on that page and row.
        let mut next = Gg::new(now);
        next.restore_last("Performance/4");
        assert_eq!((next.tab, next.sel[2]), (2, 4));
        next.open_menu(now);
        assert_eq!(next.tab, 2);
        // With "Reopen on the last tab" off, nothing is kept or restored.
        let mut off = Gg::new(now);
        off.prefs[Pref::Remember as usize] = 1;
        off.restore_last("Performance/4");
        assert_eq!(off.tab, 0);
        off.open_menu(now);
        off.turn_to(3, now);
        off.close(now, false);
        assert_eq!(off.snapshot(now).save_last, None);
        // A row past a page's end is the last row once the rows are read.
        let list = [(Entry::Perf, None), (Entry::Act(Act::OpenF10), None)];
        assert_eq!(skip_headers(&list, 999), 1);
        OPEN.store(false, Ordering::Relaxed);
    }

    #[test]
    fn the_home_cards_ray_tracing_line_names_the_tier() {
        use larp_gpu::RayTracing;
        assert_eq!(ray_tracing_line(RayTracing::On("1.1".to_owned())), "On  ·  DXR 1.1");
        assert_eq!(ray_tracing_line(RayTracing::BelowTier("1.0".to_owned())), "Off  ·  tier 1.0, needs 1.1");
        // Switched off in the settings: the card is not blamed.
        assert_eq!(ray_tracing_line(RayTracing::SwitchedOff), "Off  ·  switched off");
        assert_eq!(ray_tracing_line(RayTracing::Failed), "Off  ·  set-up failed, see log");
    }

    #[test]
    fn rb_and_dpad_up_open_it_and_both_sticks_stay_the_games_focus() {
        let now = Instant::now();
        let mut g = Gg::new(now);
        // Both sticks clicked is the game's Focus: it reaches the game.
        assert!(!g.poll(0, LEFT_STICK | RIGHT_STICK, &[], now));
        assert!(!g.open);
        assert!(!g.poll(0, RB, &[], now));
        assert!(g.poll(0, RB | DPAD_UP, &[], now));
        assert!(g.open);
        // L3 + R3 when chosen; nothing when off.
        let mut g = Gg::new(now);
        g.prefs[Pref::Chord as usize] = 1;
        assert!(!g.poll(0, RB | DPAD_UP, &[], now));
        assert!(g.poll(0, LEFT_STICK | RIGHT_STICK, &[], now));
        let mut g = Gg::new(now);
        g.prefs[Pref::Chord as usize] = 2;
        assert!(!g.poll(0, RB | DPAD_UP, &[], now));
        assert!(!g.poll(0, LEFT_STICK | RIGHT_STICK, &[], now));
        assert!(!g.open);
        OPEN.store(false, Ordering::Relaxed);
    }

    #[test]
    fn closing_with_the_chord_undoes_the_tab_its_bumper_turned() {
        let now = Instant::now();
        let mut g = Gg::new(now);
        assert!(g.poll(0, RB | DPAD_UP, &[], now));
        g.poll(0, 0, &[], now);
        let tab = g.tab;
        g.poll(settings::NEXT_PAGE, RB, &[], now);
        assert_eq!(g.tab, (tab + 1) % TABS.len());
        assert!(g.poll(settings::NEXT_PAGE | settings::UP, RB | DPAD_UP, &[], now));
        assert!(!g.open);
        assert_eq!(g.tab, tab);
        OPEN.store(false, Ordering::Relaxed);
    }

    #[test]
    fn a_kept_chord_from_before_the_choice_no_longer_takes_focus() {
        // "on" meant L3 + R3: it now reads as the default, RB + d-pad up.
        assert_eq!(Pref::Chord.parse("on"), None);
        assert_eq!(Pref::Chord.default(), 0);
        assert_eq!(Pref::Chord.parse("off"), Some(2));
        assert_eq!(Pref::Chord.parse("l3 + r3"), Some(1));
        assert_eq!(Pref::Chord.parse(&Pref::Chord.stored(0)), Some(0));
        assert!(!Pref::Chord.switch());
    }

    #[test]
    fn the_f10_key_hands_over_and_tabs_wrap() {
        let now = Instant::now();
        let mut g = Gg::new(now);
        g.poll(0, 0, &[0x7A], now);
        g.poll(0, 0, &[], now);
        g.poll(settings::PREV_PAGE, 0, &[0x51], now);
        assert_eq!(g.tab, TABS.len() - 1);
        g.poll(0, 0, &[], now);
        g.poll(settings::NEXT_PAGE, 0, &[0x45], now);
        assert_eq!(g.tab, 0);
        g.poll(0, 0, &[], now);
        // F10 while open: closes without swallowing, so the F10 menu opens on it.
        assert!(!g.poll(settings::TOGGLE, 0, &[0x79], now));
        assert!(!g.open);
        assert!(g.swallow.is_none());
        OPEN.store(false, Ordering::Relaxed);
    }

    #[test]
    fn opening_runs_from_closed_to_open_and_off_jumps() {
        let now = Instant::now();
        let mut g = Gg::new(now);
        g.open_menu(now);
        assert_eq!(g.opening(now), 0.0);
        assert!((g.opening(now + Duration::from_millis(120)) - 0.5).abs() < 0.01);
        assert_eq!(g.opening(now + Duration::from_secs(1)), 1.0);
        g.prefs[Pref::Anim as usize] = 3;
        assert_eq!(g.opening(now), 1.0);
        OPEN.store(false, Ordering::Relaxed);
    }

    #[test]
    fn the_scale_follows_the_outputs_height_up_to_a_cap() {
        let k = |w: u64, h: u64, size: usize| paint::Layout::fit((w << 32) | h, tabs::scale(size)).k;
        assert_eq!(paint::Layout::fit(0, tabs::scale(2)).k, 1.0);
        assert!((k(2560, 1440, 2) - 1.333).abs() < 0.02);
        // 2x capped at 1.6, then down to a 64th: 102/64.
        assert_eq!(k(3840, 2160, 2), 102.0 / 64.0);
        assert!(k(3840, 2160, 5) <= 1.6);
        // The largest size on a small window: the panel keeps its least height.
        assert!(paint::Layout::fit((800u64 << 32) | 600, tabs::scale(5)).h() >= 640.0);
    }
}
