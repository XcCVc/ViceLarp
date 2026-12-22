//! The GG Engine's mod interface: a C table of functions (`include/gg_engine.h`)
//! that a mod DLL gets from `gg_mod_init(const GgApi*)` when larp loads it,
//! or from `gg_get_api()` exported by larp.exe. A mod registers itself and
//! its controls (switches, sliders, choices, buttons, read-outs); each shows
//! as a row of the menu's Mods tab, or, after `set_page`, of a page of the
//! GG Mod menu (F9), its value kept in the menu's own file across runs. A change calls the mod back on a thread of its own
//! ("gg-mods"), never under a lock of ours, so a callback may call the
//! table again.

use std::collections::BTreeMap;
use std::ffi::{CStr, c_char, c_void};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{Sender, channel};
use std::sync::{Mutex, MutexGuard, OnceLock};

use crate::settings::gg_bridge;

/// The table's version; a mod checks `version >= 1` and `size` before using an
/// entry (`set_page` came with 2; the benchmark and photo entries with 3;
/// `look_assist` with 4; `prompt` with 5).
pub const VERSION: u32 = 5;

/// The GG Mod menu's pages a mod can put its controls on, as `set_page` names
/// them (any case). A name not among them puts them on the Addons page.
pub const PAGES: [&str; 9] =
    ["Player", "Vehicle", "Weapons", "Teleport", "World", "Fun", "Missions", "Photo", "Benchmark"];

/// The page `name` means: none for an empty one (the F11 Mods tab), one of
/// [`PAGES`] as it is written there, or the name as given (the Addons page).
pub(super) fn page_of(name: &str) -> Option<String> {
    let name = name.trim();
    if name.is_empty() {
        return None;
    }
    Some(
        PAGES
            .iter()
            .find(|p| p.eq_ignore_ascii_case(name))
            .map_or_else(|| name.to_owned(), |p| (*p).to_owned()),
    )
}

pub type OnInt = Option<unsafe extern "C" fn(value: i32, user: *mut c_void)>;
pub type OnFloat = Option<unsafe extern "C" fn(value: f32, user: *mut c_void)>;
pub type OnPress = Option<unsafe extern "C" fn(user: *mut c_void)>;

/// The table, laid out as `GgApi` in `include/gg_engine.h`.
#[repr(C)]
pub struct GgApi {
    pub version: u32,
    pub size: u32,
    pub register_mod: unsafe extern "C" fn(
        name: *const c_char,
        version: *const c_char,
        author: *const c_char,
        about: *const c_char,
    ) -> i32,
    pub add_toggle: unsafe extern "C" fn(
        m: i32,
        label: *const c_char,
        about: *const c_char,
        initial: i32,
        on_change: OnInt,
        user: *mut c_void,
    ) -> i32,
    pub add_slider: unsafe extern "C" fn(
        m: i32,
        label: *const c_char,
        about: *const c_char,
        min: f32,
        max: f32,
        step: f32,
        initial: f32,
        on_change: OnFloat,
        user: *mut c_void,
    ) -> i32,
    pub add_choice: unsafe extern "C" fn(
        m: i32,
        label: *const c_char,
        about: *const c_char,
        choices: *const *const c_char,
        count: i32,
        initial: i32,
        on_change: OnInt,
        user: *mut c_void,
    ) -> i32,
    pub add_button: unsafe extern "C" fn(
        m: i32,
        label: *const c_char,
        about: *const c_char,
        on_press: OnPress,
        user: *mut c_void,
    ) -> i32,
    pub add_label: unsafe extern "C" fn(m: i32, label: *const c_char, text: *const c_char) -> i32,
    pub set_label: unsafe extern "C" fn(control: i32, text: *const c_char) -> i32,
    pub get_value: unsafe extern "C" fn(control: i32) -> f32,
    pub set_value: unsafe extern "C" fn(control: i32, value: f32) -> i32,
    pub notify: unsafe extern "C" fn(text: *const c_char),
    pub menu_open: unsafe extern "C" fn() -> i32,
    pub fps: unsafe extern "C" fn() -> f32,
    pub log: unsafe extern "C" fn(text: *const c_char),
    /// Version 2: the GG Mod page the mod's next controls go on.
    pub set_page: unsafe extern "C" fn(m: i32, page: *const c_char) -> i32,
    /// Version 3: a benchmark window of `seconds` from the next present on,
    /// `scene` saying what it does (`larp_core::bench`); 1 if it started, 0
    /// if one is running.
    pub bench_begin: unsafe extern "C" fn(seconds: f32, scene: *const c_char) -> i32,
    /// Version 3: ends the window; 1 if it had filled and its result is
    /// written, 0 if it was cut short (nothing written) or none ran.
    pub bench_end: unsafe extern "C" fn() -> i32,
    /// Version 3: the seconds left of the window (above 0 while it waits
    /// for its first present or runs), 0 once it has filled (end it now),
    /// -1 while none is asked for.
    pub bench_left: unsafe extern "C" fn() -> f32,
    /// Version 3: a line in the countdown's corner (a run's 3-2-1 before
    /// its window opens); null or empty takes it away.
    pub bench_say: unsafe extern "C" fn(text: *const c_char),
    /// Version 3: hides (1) or shows again (0) V2's own panels: the
    /// performance panel, the pipelines' progress, notices, a benchmark's
    /// countdown. Menus opened by their keys still show.
    pub overlay_hidden: unsafe extern "C" fn(hidden: i32),
    /// Version 3: a photo of the next frame presented, without V2's panels,
    /// saved to `Pictures\LarpCity V2\photo-YYYYMMDD-HHMMSS.png`; 1 if
    /// asked, 0 if one is waiting already.
    pub photo: unsafe extern "C" fn() -> i32,
    /// Version 3: a colour filter over the picture while `overlay_hidden`
    /// is on (photo mode): 0 none, 1 Warm, 2 Cool, 3 Noir, 4 Vivid, 5 Film.
    pub photo_filter: unsafe extern "C" fn(filter: i32),
    /// Version 3: greys a control out, `reason` shown as its description
    /// (a change is refused with it); null or empty makes it usable again.
    pub set_disabled: unsafe extern "C" fn(control: i32, reason: *const c_char) -> i32,
    /// Version 4: for the next looks with the mouse, the player's own turn
    /// times `scale` (0.25 to 1) and the camera turned once by `yaw` (left)
    /// and `pitch` (up) radians (0.03 at most each); over when the mod stops
    /// calling. 1 if taken; 0 while the mouse does not turn the camera.
    pub look_assist: unsafe extern "C" fn(scale: f32, yaw: f32, pitch: f32) -> i32,
    /// Version 5: two lines at the top of the screen, what they are `about`
    /// and what each of two presses does, and the presses (`super::prompt`):
    /// `on_press` 0 or 1. Said again while it lasts (a second at most);
    /// no `first` takes it away. 1 while it is there.
    pub prompt: unsafe extern "C" fn(
        about: *const c_char,
        first: *const c_char,
        second: *const c_char,
        key_first: i32,
        key_second: i32,
        on_press: OnInt,
        user: *mut c_void,
    ) -> i32,
}

static API: GgApi = GgApi {
    version: VERSION,
    size: size_of::<GgApi>() as u32,
    register_mod: c_register_mod,
    add_toggle: c_add_toggle,
    add_slider: c_add_slider,
    add_choice: c_add_choice,
    add_button: c_add_button,
    add_label: c_add_label,
    set_label: c_set_label,
    get_value: c_get_value,
    set_value: c_set_value,
    notify: c_notify,
    menu_open: c_menu_open,
    fps: c_fps,
    log: c_log,
    set_page: c_set_page,
    bench_begin: super::shots::c_bench_begin,
    bench_end: super::shots::c_bench_end,
    bench_left: super::shots::c_bench_left,
    bench_say: super::shots::c_bench_say,
    overlay_hidden: super::shots::c_overlay_hidden,
    photo: super::shots::c_photo,
    photo_filter: super::shots::c_photo_filter,
    set_disabled: c_set_disabled,
    look_assist: c_look_assist,
    prompt: super::prompt::c_prompt,
};

/// The table, for a mod that asks larp.exe for it by name.
#[unsafe(no_mangle)]
pub extern "C" fn gg_get_api() -> *const GgApi {
    &API
}

/// The table.
pub fn table() -> &'static GgApi {
    &API
}

/// A control's kind and what it holds.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Kind {
    Toggle,
    Slider { min: f32, max: f32, step: f32 },
    Choice(Vec<String>),
    Button,
    Label(String),
}

/// A function of the mod and the pointer it is given back.
#[derive(Clone, Copy)]
pub(super) enum Call {
    Int(unsafe extern "C" fn(i32, *mut c_void), usize),
    Float(unsafe extern "C" fn(f32, *mut c_void), usize),
    Press(unsafe extern "C" fn(*mut c_void), usize),
    None,
    /// Not the mod's: the queued control values written ([`flush_saves`]).
    Save,
}

pub(super) struct Control {
    pub m: usize,
    pub label: String,
    pub about: String,
    pub kind: Kind,
    pub value: f32,
    /// The GG Mod page it shows on; none for the F11 Mods tab.
    pub page: Option<String>,
    /// Greyed out by the mod (`set_disabled`), and why.
    pub off: Option<String>,
    call: Call,
    /// The value kept from the last run was looked for.
    restored: bool,
}

impl Control {
    /// The values a slider steps through.
    pub fn steps(&self) -> usize {
        match &self.kind {
            Kind::Toggle => 2,
            Kind::Slider { min, max, step } => {
                (((max - min) / step.max(1e-6)).round() as usize + 1).clamp(2, 1001)
            }
            Kind::Choice(c) => c.len().max(1),
            Kind::Button | Kind::Label(_) => 0,
        }
    }

    /// The value at step `i`.
    pub fn value_at(&self, i: usize) -> f32 {
        match &self.kind {
            Kind::Slider { min, max, step } => (min + step * i as f32).min(*max),
            _ => i as f32,
        }
    }

    /// The step the value is at.
    pub fn step_of(&self) -> usize {
        match &self.kind {
            Kind::Slider { min, step, .. } => {
                ((self.value - min) / step.max(1e-6)).round().max(0.0) as usize
            }
            _ => self.value.max(0.0).round() as usize,
        }
    }

    /// The value as shown.
    pub fn shown(&self) -> String {
        match &self.kind {
            Kind::Toggle => if self.value != 0.0 { "On" } else { "Off" }.to_owned(),
            Kind::Slider { step, .. } => {
                if *step >= 1.0 && step.fract() == 0.0 {
                    format!("{}", self.value.round() as i64)
                } else if *step >= 0.1 {
                    format!("{:.1}", self.value)
                } else {
                    format!("{:.2}", self.value)
                }
            }
            Kind::Choice(c) => c.get(self.step_of()).cloned().unwrap_or_default(),
            Kind::Button => "Run".to_owned(),
            Kind::Label(t) => t.clone(),
        }
    }

    /// The key the value is kept under in the menu's file.
    fn store_key(&self, mods: &[Mod]) -> String {
        let clean = |s: &str| {
            s.chars()
                .map(|c| {
                    if c.is_ascii_alphanumeric() {
                        c.to_ascii_lowercase()
                    } else {
                        '_'
                    }
                })
                .collect::<String>()
        };
        format!(
            "gg_mod.{}.{}",
            clean(&mods[self.m].name),
            clean(&self.label)
        )
    }
}

pub(super) struct Mod {
    pub name: String,
    pub version: String,
    pub author: String,
    pub about: String,
    pub controls: Vec<usize>,
    /// The page its next controls go on (`set_page`).
    pub page: Option<String>,
}

#[derive(Default)]
pub(super) struct Registry {
    pub mods: Vec<Mod>,
    pub controls: Vec<Control>,
    /// DLLs larp loaded from the mods folders, by file name.
    pub loaded: Vec<String>,
}

static REGISTRY: Mutex<Registry> = Mutex::new(Registry {
    mods: Vec::new(),
    controls: Vec::new(),
    loaded: Vec::new(),
});
/// Bumped at every change of the registry or a value (the menu repaints).
pub(super) static CHANGES: AtomicUsize = AtomicUsize::new(0);

pub(super) fn registry() -> MutexGuard<'static, Registry> {
    REGISTRY.lock().unwrap_or_else(|e| e.into_inner())
}

/// Control values not yet written to the menu's file, by key (the last
/// value wins). They are written together on the "gg-mods" thread
/// ([`flush_saves`]), not on the thread that set them. A mod's "everything
/// off" on the title's script thread set a dozen, and each one wrote the
/// whole file.
static SAVES: Mutex<BTreeMap<String, String>> = Mutex::new(BTreeMap::new());

/// Queues `key = value`; true when the queue was empty (a write is to be
/// asked for: one asked for since takes this too).
fn queue_save(saves: &mut BTreeMap<String, String>, key: String, value: String) -> bool {
    let first = saves.is_empty();
    saves.insert(key, value);
    first
}

/// Keeps control value `v` under `key`: written soon, with any others set
/// meanwhile.
fn save_later(key: String, v: f32) {
    let ask = queue_save(&mut SAVES.lock().unwrap_or_else(|e| e.into_inner()), key, format!("{v}"));
    if ask {
        call_later(Call::Save, 0.0);
    }
}

/// A value queued and not yet written ([`SAVES`]).
fn queued(key: &str) -> Option<String> {
    SAVES.lock().unwrap_or_else(|e| e.into_inner()).get(key).cloned()
}

/// Writes the queued values, the file once.
fn flush_saves() {
    let saves = std::mem::take(&mut *SAVES.lock().unwrap_or_else(|e| e.into_inner()));
    if !saves.is_empty() {
        gg_bridge::set_values(saves.iter().map(|(k, v)| (k.as_str(), Some(v.as_str()))));
    }
}

/// Runs a mod's function on the "gg-mods" thread.
pub(super) fn call_later(call: Call, value: f32) {
    static TX: OnceLock<Mutex<Sender<(Call, f32)>>> = OnceLock::new();
    let tx = TX.get_or_init(|| {
        let (tx, rx) = channel::<(Call, f32)>();
        let spawned = std::thread::Builder::new()
            .name("gg-mods".into())
            .spawn(move || {
                for (call, value) in rx {
                    // SAFETY: a function the mod gave us with the pointer it gave
                    // with it, called as its type says.
                    unsafe {
                        match call {
                            Call::Int(f, user) => f(value.round() as i32, user as *mut c_void),
                            Call::Float(f, user) => f(value, user as *mut c_void),
                            Call::Press(f, user) => f(user as *mut c_void),
                            Call::None => {}
                            Call::Save => flush_saves(),
                        }
                    }
                }
            });
        if let Err(e) = spawned {
            tracing::warn!("gg engine: no thread for mod callbacks ({e})");
        }
        Mutex::new(tx)
    });
    let _ = tx
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .send((call, value));
}

/// Text from a mod: none for a null pointer, lossy UTF-8, at most 200 characters.
///
/// # Safety
/// `p` is null or a NUL-terminated string.
pub(super) unsafe fn text(p: *const c_char) -> Option<String> {
    if p.is_null() {
        return None;
    }
    // SAFETY: as the caller says.
    let s = unsafe { CStr::from_ptr(p) }.to_string_lossy();
    Some(s.chars().take(200).collect::<String>().trim().to_owned())
}

/// Registers a mod (one of the same name again gives the same id).
pub(super) fn register_mod(name: &str, version: &str, author: &str, about: &str) -> i32 {
    if name.is_empty() {
        return -1;
    }
    let mut r = registry();
    if let Some(i) = r.mods.iter().position(|m| m.name == name) {
        return i as i32;
    }
    r.mods.push(Mod {
        name: name.to_owned(),
        version: version.to_owned(),
        author: author.to_owned(),
        about: about.to_owned(),
        controls: Vec::new(),
        page: None,
    });
    CHANGES.fetch_add(1, Ordering::Relaxed);
    tracing::info!(mod_name = name, version, "gg engine: mod registered");
    (r.mods.len() - 1) as i32
}

/// Adds a control to mod `m`, its value the one kept from the last run when
/// there is one (the mod is then called with it); the control's id, or -1.
fn add(m: i32, label: &str, about: &str, kind: Kind, initial: f32, call: Call) -> i32 {
    if label.is_empty() {
        return -1;
    }
    let (id, key) = {
        let mut r = registry();
        let Some(m) = usize::try_from(m).ok().filter(|&m| m < r.mods.len()) else {
            return -1;
        };
        let page = r.mods[m].page.clone();
        // The same label again (the mod initialised twice) is the same control.
        if let Some(&id) = r.mods[m]
            .controls
            .iter()
            .find(|&&c| r.controls[c].label == label)
        {
            r.controls[id].call = call;
            r.controls[id].kind = kind;
            // Usable again until the mod says otherwise.
            if r.controls[id].off.take().is_some() {
                CHANGES.fetch_add(1, Ordering::Relaxed);
            }
            if r.controls[id].page != page {
                r.controls[id].page = page;
                CHANGES.fetch_add(1, Ordering::Relaxed);
            }
            return id as i32;
        }
        let mut c = Control {
            m,
            label: label.to_owned(),
            about: about.to_owned(),
            kind,
            value: initial,
            page,
            off: None,
            call,
            restored: false,
        };
        c.value = clamp(&c, initial);
        let key = c.store_key(&r.mods);
        let id = r.controls.len();
        r.controls.push(c);
        r.mods[m].controls.push(id);
        CHANGES.fetch_add(1, Ordering::Relaxed);
        (id, key)
    };
    restore(id, &key);
    id as i32
}

/// Control `id` given the value kept from the last run under `key`, once the
/// settings were read (the mod called with it when it differs).
fn restore(id: usize, key: &str) {
    if !gg_bridge::ready() {
        return;
    }
    // Read outside our lock.
    let saved = queued(key).or_else(|| gg_bridge::value(key)).and_then(|v| v.parse::<f32>().ok());
    let call = {
        let mut r = registry();
        let c = &mut r.controls[id];
        c.restored = true;
        let Some(v) = saved.filter(|_| !matches!(c.kind, Kind::Button | Kind::Label(_))) else {
            return;
        };
        let v = clamp(c, v);
        if v == c.value {
            return;
        }
        c.value = v;
        CHANGES.fetch_add(1, Ordering::Relaxed);
        (c.call, v)
    };
    call_later(call.0, call.1);
}

/// The kept values of controls a mod added before the settings were read.
pub(super) fn restore_saved() {
    let waiting: Vec<(usize, String)> = {
        let r = registry();
        r.controls
            .iter()
            .enumerate()
            .filter(|(_, c)| !c.restored)
            .map(|(i, c)| (i, c.store_key(&r.mods)))
            .collect()
    };
    for (id, key) in waiting {
        restore(id, &key);
    }
}

fn clamp(c: &Control, v: f32) -> f32 {
    match &c.kind {
        Kind::Toggle => f32::from(u8::from(v != 0.0)),
        Kind::Slider { min, max, step } => {
            let s = ((v - min) / step.max(1e-6)).round();
            (min + s * step).clamp(*min, *max)
        }
        Kind::Choice(list) => v.round().clamp(0.0, list.len().saturating_sub(1) as f32),
        Kind::Button | Kind::Label(_) => 0.0,
    }
}

/// Sets control `id` from the menu: kept in the file, the mod called.
/// The value as shown after (for a control the mod greyed out, why it is
/// not changed), or none for no such control.
pub(super) fn set_from_menu(id: usize, value: f32) -> Option<String> {
    let (call, v, key, shown) = {
        let mut r = registry();
        let key = r.controls.get(id)?.store_key(&r.mods);
        let c = r.controls.get_mut(id)?;
        if let Some(why) = &c.off {
            return Some(why.clone());
        }
        let v = clamp(c, value);
        if matches!(c.kind, Kind::Button) {
            (c.call, 0.0, None, c.shown())
        } else if matches!(c.kind, Kind::Label(_)) || v == c.value {
            return Some(c.shown());
        } else {
            c.value = v;
            (c.call, v, Some(key), c.shown())
        }
    };
    CHANGES.fetch_add(1, Ordering::Relaxed);
    if let Some(key) = key {
        save_later(key, v);
    }
    call_later(call, v);
    Some(shown)
}

/// The page mod `m`'s next controls go on (`page_of`'s meaning); whether there is such a mod.
pub(super) fn set_page(m: i32, page: &str) -> bool {
    let mut r = registry();
    match usize::try_from(m).ok().and_then(|m| r.mods.get_mut(m)) {
        Some(md) => {
            md.page = page_of(page);
            true
        }
        None => false,
    }
}

/// A switch for mod `m` labelled `label` (tests of the menus that list controls).
#[cfg(test)]
pub(super) fn add_for_test(m: i32, label: &str) -> usize {
    add(m, label, "", Kind::Toggle, 0.0, Call::None) as usize
}

/// Notes a DLL larp loaded from a mods folder (the Mods tab lists them).
pub fn loaded(name: &str) {
    let mut r = registry();
    if !r.loaded.iter().any(|n| n == name) {
        r.loaded.push(name.to_owned());
        CHANGES.fetch_add(1, Ordering::Relaxed);
    }
}

// ------------------------------------------------------------- C entries

unsafe extern "C" fn c_register_mod(
    name: *const c_char,
    version: *const c_char,
    author: *const c_char,
    about: *const c_char,
) -> i32 {
    // SAFETY: the header asks for NUL-terminated strings or null.
    let (name, version, author, about) =
        unsafe { (text(name), text(version), text(author), text(about)) };
    register_mod(
        &name.unwrap_or_default(),
        &version.unwrap_or_default(),
        &author.unwrap_or_default(),
        &about.unwrap_or_default(),
    )
}

unsafe extern "C" fn c_add_toggle(
    m: i32,
    label: *const c_char,
    about: *const c_char,
    initial: i32,
    on_change: OnInt,
    user: *mut c_void,
) -> i32 {
    let call = on_change.map_or(Call::None, |f| Call::Int(f, user as usize));
    // SAFETY: as in `c_register_mod`.
    let (label, about) = unsafe {
        (
            text(label).unwrap_or_default(),
            text(about).unwrap_or_default(),
        )
    };
    add(
        m,
        &label,
        &about,
        Kind::Toggle,
        f32::from(u8::from(initial != 0)),
        call,
    )
}

unsafe extern "C" fn c_add_slider(
    m: i32,
    label: *const c_char,
    about: *const c_char,
    min: f32,
    max: f32,
    step: f32,
    initial: f32,
    on_change: OnFloat,
    user: *mut c_void,
) -> i32 {
    if !(min.is_finite() && max.is_finite() && step.is_finite() && initial.is_finite())
        || max <= min
    {
        return -1;
    }
    let step = if step > 0.0 {
        step
    } else {
        (max - min) / 100.0
    };
    let call = on_change.map_or(Call::None, |f| Call::Float(f, user as usize));
    // SAFETY: as in `c_register_mod`.
    let (label, about) = unsafe {
        (
            text(label).unwrap_or_default(),
            text(about).unwrap_or_default(),
        )
    };
    add(
        m,
        &label,
        &about,
        Kind::Slider { min, max, step },
        initial,
        call,
    )
}

unsafe extern "C" fn c_add_choice(
    m: i32,
    label: *const c_char,
    about: *const c_char,
    choices: *const *const c_char,
    count: i32,
    initial: i32,
    on_change: OnInt,
    user: *mut c_void,
) -> i32 {
    if choices.is_null() || !(1..=64).contains(&count) {
        return -1;
    }
    // SAFETY: the header asks for `count` strings.
    let list: Vec<String> = (0..count as usize)
        .map(|i| unsafe { text(*choices.add(i)) }.unwrap_or_default())
        .collect();
    let call = on_change.map_or(Call::None, |f| Call::Int(f, user as usize));
    // SAFETY: as in `c_register_mod`.
    let (label, about) = unsafe {
        (
            text(label).unwrap_or_default(),
            text(about).unwrap_or_default(),
        )
    };
    add(m, &label, &about, Kind::Choice(list), initial as f32, call)
}

unsafe extern "C" fn c_add_button(
    m: i32,
    label: *const c_char,
    about: *const c_char,
    on_press: OnPress,
    user: *mut c_void,
) -> i32 {
    let call = on_press.map_or(Call::None, |f| Call::Press(f, user as usize));
    // SAFETY: as in `c_register_mod`.
    let (label, about) = unsafe {
        (
            text(label).unwrap_or_default(),
            text(about).unwrap_or_default(),
        )
    };
    add(m, &label, &about, Kind::Button, 0.0, call)
}

unsafe extern "C" fn c_add_label(m: i32, label: *const c_char, value: *const c_char) -> i32 {
    // SAFETY: as in `c_register_mod`.
    let (label, value) = unsafe {
        (
            text(label).unwrap_or_default(),
            text(value).unwrap_or_default(),
        )
    };
    add(m, &label, "", Kind::Label(value), 0.0, Call::None)
}

unsafe extern "C" fn c_set_label(control: i32, value: *const c_char) -> i32 {
    // SAFETY: as in `c_register_mod`.
    let value = unsafe { text(value) }.unwrap_or_default();
    let mut r = registry();
    match usize::try_from(control)
        .ok()
        .and_then(|c| r.controls.get_mut(c))
    {
        Some(c) if matches!(c.kind, Kind::Label(_)) => {
            if c.kind != Kind::Label(value.clone()) {
                c.kind = Kind::Label(value);
                CHANGES.fetch_add(1, Ordering::Relaxed);
            }
            1
        }
        _ => 0,
    }
}

unsafe extern "C" fn c_get_value(control: i32) -> f32 {
    let r = registry();
    usize::try_from(control)
        .ok()
        .and_then(|c| r.controls.get(c))
        .map_or(0.0, |c| c.value)
}

unsafe extern "C" fn c_set_value(control: i32, value: f32) -> i32 {
    if !value.is_finite() {
        return 0;
    }
    let (key, v) = {
        let mut r = registry();
        let Some(id) = usize::try_from(control)
            .ok()
            .filter(|&c| c < r.controls.len())
        else {
            return 0;
        };
        let key = r.controls[id].store_key(&r.mods);
        let c = &mut r.controls[id];
        if matches!(c.kind, Kind::Button | Kind::Label(_)) {
            return 0;
        }
        let v = clamp(c, value);
        if v == c.value {
            return 1;
        }
        c.value = v;
        (key, v)
    };
    CHANGES.fetch_add(1, Ordering::Relaxed);
    save_later(key, v);
    1
}

unsafe extern "C" fn c_set_disabled(control: i32, reason: *const c_char) -> i32 {
    // SAFETY: as in `c_register_mod`.
    let reason = unsafe { text(reason) }.filter(|t| !t.is_empty());
    let mut r = registry();
    match usize::try_from(control)
        .ok()
        .and_then(|c| r.controls.get_mut(c))
    {
        Some(c) => {
            if c.off != reason {
                c.off = reason;
                CHANGES.fetch_add(1, Ordering::Relaxed);
            }
            1
        }
        None => 0,
    }
}

unsafe extern "C" fn c_look_assist(scale: f32, yaw: f32, pitch: f32) -> i32 {
    i32::from(crate::mousehook::look_assist(scale, yaw, pitch))
}

unsafe extern "C" fn c_notify(text_ptr: *const c_char) {
    // SAFETY: as in `c_register_mod`.
    if let Some(t) = unsafe { text(text_ptr) }.filter(|t| !t.is_empty()) {
        super::toast(&t, super::paint::ToastKind::Info);
    }
}

unsafe extern "C" fn c_menu_open() -> i32 {
    i32::from(super::is_open() || super::modmenu::is_open())
}

unsafe extern "C" fn c_set_page(m: i32, page: *const c_char) -> i32 {
    // SAFETY: as in `c_register_mod`.
    let page = unsafe { text(page) }.unwrap_or_default();
    i32::from(set_page(m, &page))
}

unsafe extern "C" fn c_fps() -> f32 {
    super::fps()
}

unsafe extern "C" fn c_log(text_ptr: *const c_char) {
    // SAFETY: as in `c_register_mod`.
    if let Some(t) = unsafe { text(text_ptr) } {
        tracing::info!(target: "gg_mod", "{t}");
    }
}

/// Calls `gg_mod_init(const GgApi*)` of the DLL at `path` that larp loaded,
/// if it has one; whether it had.
pub fn init_mod(path: &std::path::Path) -> bool {
    use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    loaded(&name);
    let wide: Vec<u16> = path
        .as_os_str()
        .to_string_lossy()
        .encode_utf16()
        .chain([0])
        .collect();
    // SAFETY: plain lookups of a module larp loaded and one of its exports.
    let init = unsafe {
        let module = GetModuleHandleW(wide.as_ptr());
        if module.is_null() {
            return false;
        }
        GetProcAddress(module, c"gg_mod_init".as_ptr().cast())
    };
    let Some(init) = init else { return false };
    // SAFETY: the export the header declares: `void gg_mod_init(const GgApi*)`.
    let init: unsafe extern "C" fn(*const GgApi) = unsafe { std::mem::transmute(init) };
    tracing::info!(mod_file = %name, "gg engine: calling gg_mod_init");
    // SAFETY: as above; the table lives for the whole run.
    unsafe { init(&API) };
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_burst_of_set_values_asks_one_write_and_keeps_each_keys_last_value() {
        let mut saves = BTreeMap::new();
        // A mod's "everything off": many controls set at once, one write asked for.
        assert!(queue_save(&mut saves, "gg_mod.x.god_mode".into(), "1".into()));
        assert!(!queue_save(&mut saves, "gg_mod.x.invisible".into(), "0".into()));
        assert!(!queue_save(&mut saves, "gg_mod.x.god_mode".into(), "0".into()));
        assert_eq!(saves.len(), 2);
        assert_eq!(saves["gg_mod.x.god_mode"], "0");
        // Written (taken): the next value asks for a write of its own.
        std::mem::take(&mut saves);
        assert!(queue_save(&mut saves, "gg_mod.x.god_mode".into(), "1".into()));
    }

    fn control(kind: Kind, value: f32) -> Control {
        Control {
            m: 0,
            label: "x".into(),
            about: String::new(),
            kind,
            value,
            page: None,
            off: None,
            call: Call::None,
            restored: true,
        }
    }

    #[test]
    fn a_slider_steps_from_its_minimum_and_shows_its_precision() {
        let c = control(
            Kind::Slider {
                min: 0.5,
                max: 2.0,
                step: 0.25,
            },
            1.25,
        );
        assert_eq!(c.steps(), 7);
        assert_eq!(c.step_of(), 3);
        assert_eq!(c.value_at(6), 2.0);
        assert_eq!(c.shown(), "1.2");
        let whole = control(
            Kind::Slider {
                min: 0.0,
                max: 200.0,
                step: 10.0,
            },
            120.0,
        );
        assert_eq!(whole.shown(), "120");
    }

    #[test]
    fn values_are_kept_to_what_the_control_takes() {
        let s = control(
            Kind::Slider {
                min: 0.0,
                max: 10.0,
                step: 2.0,
            },
            0.0,
        );
        assert_eq!(clamp(&s, 5.2), 6.0);
        assert_eq!(clamp(&s, 99.0), 10.0);
        let t = control(Kind::Toggle, 0.0);
        assert_eq!(clamp(&t, 7.0), 1.0);
        let c = control(Kind::Choice(vec!["a".into(), "b".into()]), 0.0);
        assert_eq!(clamp(&c, 5.0), 1.0);
        assert_eq!(c.shown(), "a");
    }

    #[test]
    fn the_table_says_its_size_and_version() {
        let api = table();
        assert_eq!(api.version, VERSION);
        assert_eq!(api.size as usize, size_of::<GgApi>());
        assert!(std::ptr::eq(gg_get_api(), api));
        // As include/gg_engine.h lays it out: two u32, then twenty-four pointers.
        assert_eq!(size_of::<GgApi>(), 8 + 24 * size_of::<usize>());
        assert_eq!(
            std::mem::offset_of!(GgApi, log),
            8 + 12 * size_of::<usize>()
        );
        assert_eq!(
            std::mem::offset_of!(GgApi, set_page),
            8 + 13 * size_of::<usize>()
        );
        // Version 3's entries after version 2's, so a version-2 mod's
        // table is a prefix of this one.
        assert_eq!(std::mem::offset_of!(GgApi, bench_begin), 8 + 14 * size_of::<usize>());
        assert_eq!(std::mem::offset_of!(GgApi, bench_end), 8 + 15 * size_of::<usize>());
        assert_eq!(std::mem::offset_of!(GgApi, bench_left), 8 + 16 * size_of::<usize>());
        assert_eq!(std::mem::offset_of!(GgApi, bench_say), 8 + 17 * size_of::<usize>());
        assert_eq!(std::mem::offset_of!(GgApi, overlay_hidden), 8 + 18 * size_of::<usize>());
        assert_eq!(std::mem::offset_of!(GgApi, photo), 8 + 19 * size_of::<usize>());
        assert_eq!(std::mem::offset_of!(GgApi, photo_filter), 8 + 20 * size_of::<usize>());
        assert_eq!(std::mem::offset_of!(GgApi, set_disabled), 8 + 21 * size_of::<usize>());
        // Version 4's entry after version 3's.
        assert_eq!(std::mem::offset_of!(GgApi, look_assist), 8 + 22 * size_of::<usize>());
        // Version 5's after that.
        assert_eq!(std::mem::offset_of!(GgApi, prompt), 8 + 23 * size_of::<usize>());
    }

    #[test]
    fn look_assist_is_refused_while_the_mouse_does_not_turn_the_camera() {
        // No look hook in a test: nothing is kept and the mod is told so.
        assert_eq!(unsafe { c_look_assist(0.5, 0.01, 0.01) }, 0);
    }

    #[test]
    fn a_greyed_control_refuses_changes_with_its_reason_until_made_usable() {
        let m = register_mod("disabled test mod", "1", "", "");
        let t = add(m, "Free camera", "", Kind::Toggle, 0.0, Call::None);
        assert_eq!(unsafe { c_set_disabled(t, c"No camera renders here".as_ptr()) }, 1);
        assert_eq!(set_from_menu(t as usize, 1.0).as_deref(), Some("No camera renders here"));
        assert_eq!(unsafe { c_get_value(t) }, 0.0, "not changed");
        // (A change that goes through would write the menu's file: only
        // the state is looked at.)
        assert_eq!(unsafe { c_set_disabled(t, c"  ".as_ptr()) }, 1);
        assert_eq!(registry().controls[t as usize].off, None, "blank: usable");
        // Disabled again, then added again (the mod set up anew): usable.
        assert_eq!(unsafe { c_set_disabled(t, c"x".as_ptr()) }, 1);
        assert_eq!(add(m, "Free camera", "", Kind::Toggle, 0.0, Call::None), t);
        assert_eq!(registry().controls[t as usize].off, None);
        assert_eq!(unsafe { c_set_disabled(9999, c"x".as_ptr()) }, 0);
    }

    #[test]
    fn pages_are_named_in_any_case_and_others_go_to_addons() {
        assert_eq!(page_of("teleport").as_deref(), Some("Teleport"));
        assert_eq!(page_of("photo").as_deref(), Some("Photo"));
        assert_eq!(page_of("BENCHMARK").as_deref(), Some("Benchmark"));
        assert_eq!(page_of("  PLAYER ").as_deref(), Some("Player"));
        assert_eq!(page_of("My Stuff").as_deref(), Some("My Stuff"));
        assert_eq!(page_of(""), None);
        assert_eq!(page_of("   "), None);
    }

    #[test]
    fn controls_take_the_page_set_before_them_and_an_empty_one_puts_them_back_in_f11() {
        let m = register_mod("page test mod", "1", "", "");
        assert!(m >= 0);
        assert!(set_page(m, "vehicle"));
        let a = add(m, "Repair", "", Kind::Button, 0.0, Call::None);
        assert!(set_page(m, ""));
        let b = add(m, "Plain", "", Kind::Toggle, 0.0, Call::None);
        // Added again after a new page: the same control, moved.
        assert!(set_page(m, "Fun"));
        let b2 = add(m, "Plain", "", Kind::Toggle, 0.0, Call::None);
        assert_eq!(b, b2);
        let r = registry();
        assert_eq!(r.controls[a as usize].page.as_deref(), Some("Vehicle"));
        assert_eq!(r.controls[b as usize].page.as_deref(), Some("Fun"));
        drop(r);
        assert!(!set_page(9999, "Fun"));
    }
}
