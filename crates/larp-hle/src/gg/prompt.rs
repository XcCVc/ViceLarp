//! A mod's prompt (the GG API's version-5 entry, `prompt`): two lines at the
//! top of the screen while no menu is open, what they are about and what the
//! next press does, and the two presses themselves. A press is a key of the
//! mod's choice, or on a controller RB with the d-pad's right (the first) or
//! X (the second): RB with the d-pad up, down and left open the GG menus and
//! Kerosene's, which reads the pad itself. It reaches the mod on the "gg-mods" thread, as a
//! button's does, and the title never sees it.
//!
//! A mod says its prompt again while it lasts: [`LASTS`] after the last time
//! it is over, so a mod that stops leaves neither lines nor taken keys.
//! While there is none, a poll of the input reads one flag here.
//!
//! It stands back, lines and presses both, while a menu is open and while the
//! title is paused, in a shop's menu or on its map, where the host can tell
//! ([`playing`]); it cannot tell the title's phone. And a key that plays the
//! stand-in gamepad (`LARP_CONTROLS=pad`) stays the title's.

use std::ffi::{c_char, c_void};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

use super::api::{Call, OnInt, call_later, text};
use super::paint::{ToastKind, ToastView};
use crate::modules::gameinput::{LastInput, last_input, plays_pad};

/// How long a prompt lasts after the mod last said it.
const LASTS: Duration = Duration::from_secs(1);

/// The pad's right bumper (`modules::gameinput`'s bits), held for both presses.
const RB: u32 = 0x800;
/// The d-pad's right and X: the first press and the second.
const BUTTONS: [u32; 2] = [0x200, 0x10];

struct Prompt {
    about: String,
    /// What each press does; the second may do nothing (empty).
    does: [String; 2],
    /// Each press's key, 0 for none (a controller only).
    keys: [u8; 2],
    call: Call,
    until: Instant,
}

/// What a poll keeps from the title: keys (0 for none) and the pad's buttons.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Taken {
    pub keys: [u8; 2],
    pub pads: u32,
}

/// The two presses over the polls.
#[derive(Default)]
struct Watch {
    /// A prompt was there at the last poll.
    live: bool,
    /// Held since before the prompt came up: the title's, not a press.
    old: [bool; 2],
    down: [bool; 2],
    /// Taken by a press: kept from the title until let go, prompt or not.
    held: Taken,
}

impl Watch {
    /// One poll with the keys of the prompt there now (none: no prompt) and
    /// how many presses it has, `pads` the pad buttons held and `vks` the keys
    /// held: which press was made, and what the title must not see.
    fn poll(&mut self, prompt: Option<([u8; 2], usize)>, pads: u32, vks: &[u8]) -> (Option<usize>, Taken) {
        for k in &mut self.held.keys {
            if !vks.contains(k) {
                *k = 0;
            }
        }
        self.held.pads &= pads;
        let Some((keys, presses)) = prompt else {
            self.live = false;
            return (None, self.held);
        };
        let arrived = !std::mem::replace(&mut self.live, true);
        let mut pressed = None;
        for i in 0..2 {
            let key = keys[i] != 0 && vks.contains(&keys[i]);
            let pad = pads & RB != 0 && pads & BUTTONS[i] != 0;
            if arrived {
                self.old[i] = key || pad;
            }
            if !(key || pad) {
                self.old[i] = false;
                self.down[i] = false;
                continue;
            }
            // A press the prompt has not is the title's.
            if self.old[i] || i >= presses {
                continue;
            }
            if key {
                self.held.keys[i] = keys[i];
            }
            if pad {
                self.held.pads |= BUTTONS[i];
            }
            if !std::mem::replace(&mut self.down[i], true) {
                pressed.get_or_insert(i);
            }
        }
        (pressed, self.held)
    }
}

struct State {
    prompt: Option<Prompt>,
    watch: Watch,
}

static STATE: Mutex<State> = Mutex::new(State {
    prompt: None,
    watch: Watch { live: false, old: [false; 2], down: [false; 2], held: Taken { keys: [0; 2], pads: 0 } },
});
/// A prompt is there, or a press of the last one is still held.
static ACTIVE: AtomicBool = AtomicBool::new(false);
/// The last poll with a prompt found the title [`playing`]: the painting thread
/// goes by it, and asks nothing of the title itself.
static PLAYING: AtomicBool = AtomicBool::new(false);

fn lock() -> MutexGuard<'static, State> {
    STATE.lock().unwrap_or_else(|e| e.into_inner())
}

/// Whether prompts show and take presses: no menu over the game, and larp's
/// panels not hidden (photo mode).
fn on_screen() -> bool {
    !crate::settings::is_open() && !larp_gpu::overlay::hidden()
}

/// Whether the title is at play: not paused, in a shop's menu or on its map.
/// Where the host cannot tell a pause (another build, `LARP_CONTROLS=pad`:
/// `HudMenuState::Unavailable`) it counts as at play.
fn playing() -> bool {
    !crate::mousehook::hud_menu().blocks_vehicle_overrides() && !crate::mapmouse::is_map_active()
}

/// The keys that count now: one that plays the stand-in gamepad is the title's
/// (0: a controller only).
fn free(keys: [u8; 2]) -> [u8; 2] {
    keys.map(|k| if k != 0 && plays_pad(k) { 0 } else { k })
}

/// A poll's share: `pads` the pad buttons held, `vks` the keys held; `blocked`
/// when a menu has this poll. What the title must not see of it.
pub fn input(pads: u32, vks: &[u8], blocked: bool) -> Taken {
    if !ACTIVE.load(Ordering::Acquire) {
        return Taken::default();
    }
    let playing = playing();
    if PLAYING.swap(playing, Ordering::AcqRel) != playing {
        super::wake(); // the lines come or go now, not at the next look
    }
    let shows = !blocked && playing && on_screen();
    let mut state = lock();
    let State { prompt, watch } = &mut *state;
    if prompt.as_ref().is_some_and(|p| Instant::now() >= p.until) {
        *prompt = None;
    }
    let now = prompt.as_ref().filter(|_| shows).map(|p| (free(p.keys), if p.does[1].is_empty() { 1 } else { 2 }));
    let (pressed, taken) = watch.poll(now, pads, vks);
    let call = pressed.and_then(|i| prompt.as_ref().map(|p| (p.call, i)));
    if prompt.is_none() && taken == Taken::default() {
        ACTIVE.store(false, Ordering::Release);
        PLAYING.store(false, Ordering::Release);
    }
    drop(state);
    if let Some((call, i)) = call {
        call_later(call, i as f32);
    }
    taken
}

/// A key's name on its cap.
fn key_name(vk: u8) -> String {
    match vk {
        b'0'..=b'9' | b'A'..=b'Z' => char::from(vk).to_string(),
        0x60..=0x69 => format!("Num {}", vk - 0x60),
        0x70..=0x7B => format!("F{}", vk - 0x6F),
        _ => format!("Key {vk:02X}"),
    }
}

/// How press `i` is made on the device used last (`with`), the keys' where
/// nothing was used yet or the press has a key alone.
fn press_name(i: usize, keys: [u8; 2], with: Option<LastInput>) -> String {
    let (bumper, x) = match with {
        Some(LastInput::PlayStationPad) => ("R1", "Square"),
        // (By place: the left one is printed Y there.)
        Some(LastInput::NintendoPad) => ("R", "Y"),
        Some(LastInput::Pad) => ("RB", "X"),
        Some(LastInput::KeyboardMouse) | None if keys[i] != 0 => return key_name(keys[i]),
        _ => ("RB", "X"),
    };
    format!("{bumper} + {}", if i == 0 { "D-pad right" } else { x })
}

/// The prompt's lines, as `press_name` names the presses: `[Y]  Search      [N]  More`.
fn lines_of(about: &str, does: &[String; 2], keys: [u8; 2], with: Option<LastInput>) -> Vec<ToastView> {
    let view = |text: String, kind| ToastView { text, kind, shown: 1.0 };
    let mut out = Vec::new();
    if !about.is_empty() {
        out.push(view(about.to_owned(), ToastKind::Info));
    }
    let mut action = format!("[{}]  {}", press_name(0, keys, with), does[0]);
    if !does[1].is_empty() {
        action += &format!("      [{}]  {}", press_name(1, keys, with), does[1]);
    }
    out.push(view(action, ToastKind::Done));
    out
}

/// What the painting thread shows under the notices while no menu is open.
pub(super) fn lines(now: Instant) -> Vec<ToastView> {
    if !ACTIVE.load(Ordering::Acquire) || !PLAYING.load(Ordering::Acquire) || !on_screen() {
        return Vec::new();
    }
    said(now)
}

/// The lines of the prompt there at `now`, wherever they may show.
fn said(now: Instant) -> Vec<ToastView> {
    match &lock().prompt {
        Some(p) if now < p.until => lines_of(&p.about, &p.does, free(p.keys), last_input()),
        _ => Vec::new(),
    }
}

/// Says prompt `about` with what the two presses do, or takes it away (no
/// first press); whether it is there now, and whether anything to show changed.
fn say(about: String, does: [String; 2], keys: [u8; 2], call: Call, now: Instant) -> (bool, bool) {
    let mut state = lock();
    if does[0].is_empty() {
        return (false, state.prompt.take().is_some());
    }
    let same = state
        .prompt
        .as_ref()
        .is_some_and(|p| now < p.until && p.about == about && p.does == does && p.keys == keys);
    state.prompt = Some(Prompt { about, does, keys, call, until: now + LASTS });
    ACTIVE.store(true, Ordering::Release);
    (true, !same)
}

pub(super) unsafe extern "C" fn c_prompt(
    about: *const c_char,
    first: *const c_char,
    second: *const c_char,
    key_first: i32,
    key_second: i32,
    on_press: OnInt,
    user: *mut c_void,
) -> i32 {
    if !super::enabled() {
        return 0;
    }
    // SAFETY: the header asks for NUL-terminated strings or null.
    let (about, first, second) = unsafe { (text(about), text(first), text(second)) };
    let key = |k: i32| u8::try_from(k).unwrap_or(0);
    let call = on_press.map_or(Call::None, |f| Call::Int(f, user as usize));
    let (there, changed) = say(
        about.unwrap_or_default(),
        [first.unwrap_or_default(), second.unwrap_or_default()],
        [key(key_first), key(key_second)],
        call,
        Instant::now(),
    );
    if changed {
        super::wake();
    }
    i32::from(there)
}

/// A prompt's lines for the pictures of the menus (`paint`'s sample).
#[cfg(all(windows, test))]
pub(super) fn sample() -> Vec<ToastView> {
    let does = ["Take the gun".to_owned(), "Other: Cuff and arrest".to_owned()];
    lines_of("Dana Reyes, 34, WANTED: missed court. Found: Service Pistol, unlabelled pills, $42", &does, *b"YN", None)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::modules::gameinput::mouse::{self, test_lock};

    const Y: u8 = b'Y';
    const N: u8 = b'N';
    const KEYS: Option<([u8; 2], usize)> = Some(([Y, N], 2));

    #[test]
    fn a_press_is_told_once_and_kept_from_the_title_until_let_go() {
        let mut w = Watch::default();
        let took_y = Taken { keys: [Y, 0], pads: 0 };
        assert_eq!(w.poll(KEYS, 0, b"W"), (None, Taken::default()), "other keys are the title's");
        assert_eq!(w.poll(KEYS, 0, &[b'W', Y]), (Some(0), took_y));
        assert_eq!(w.poll(KEYS, 0, &[Y]), (None, took_y), "held: no second press");
        // The prompt went (the press was acted on): still the prompt's Y.
        assert_eq!(w.poll(None, 0, &[Y]), (None, took_y));
        assert_eq!(w.poll(None, 0, &[]), (None, Taken::default()));
        assert_eq!(w.poll(None, 0, &[Y]), (None, Taken::default()), "no prompt: the title's");
    }

    #[test]
    fn a_key_held_from_before_the_prompt_is_the_titles_until_pressed_again() {
        let mut w = Watch::default();
        assert_eq!(w.poll(KEYS, 0, &[N]), (None, Taken::default()));
        assert_eq!(w.poll(KEYS, 0, &[N]), (None, Taken::default()));
        assert_eq!(w.poll(KEYS, 0, &[]), (None, Taken::default()));
        assert_eq!(w.poll(KEYS, 0, &[N]), (Some(1), Taken { keys: [0, N], pads: 0 }));
    }

    #[test]
    fn a_controller_presses_with_the_right_bumper_held() {
        let (right, x) = (BUTTONS[0], BUTTONS[1]);
        let took = |pads| Taken { keys: [0; 2], pads };
        let mut w = Watch::default();
        assert_eq!(w.poll(KEYS, right | x, &[]), (None, took(0)), "without the bumper they are the title's");
        assert_eq!(w.poll(KEYS, 0, &[]), (None, took(0)));
        assert_eq!(w.poll(KEYS, RB, &[]), (None, took(0)));
        // The chords of the GG menus and of Kerosene's: up, down, left.
        for other in [0x40, 0x80, 0x100] {
            assert_eq!(w.poll(KEYS, RB | other, &[]), (None, took(0)), "{other:#x}");
        }
        assert_eq!(w.poll(KEYS, RB | right, &[]), (Some(0), took(right)));
        // The bumper let go first: the d-pad stays taken until it is up.
        assert_eq!(w.poll(KEYS, right, &[]), (None, took(right)));
        assert_eq!(w.poll(KEYS, 0, &[]), (None, took(0)));
        assert_eq!(w.poll(KEYS, RB | x, &[]), (Some(1), took(x)));
        // No keys at all: a controller still can.
        let mut w = Watch::default();
        let no_keys = Some(([0, 0], 2));
        assert_eq!(w.poll(no_keys, 0, &[0]), (None, took(0)));
        assert_eq!(w.poll(no_keys, RB | x, &[]), (Some(1), took(x)));
    }

    #[test]
    fn a_prompt_with_one_press_leaves_the_other_to_the_title() {
        let mut w = Watch::default();
        let one = Some(([Y, N], 1));
        assert_eq!(w.poll(one, 0, &[]), (None, Taken::default()));
        assert_eq!(w.poll(one, RB | BUTTONS[1], &[N]), (None, Taken::default()));
        assert_eq!(w.poll(one, RB | BUTTONS[1], &[N, Y]), (Some(0), Taken { keys: [Y, 0], pads: 0 }));
    }

    #[test]
    fn the_lines_name_the_device_used_last() {
        let does = ["Search them".to_owned(), "More".to_owned()];
        let action = |keys, with| lines_of("Hands up", &does, keys, with)[1].text.clone();
        let keys = [Y, N];
        assert_eq!(lines_of("Hands up", &does, keys, None)[0].text, "Hands up");
        assert_eq!(action(keys, None), "[Y]  Search them      [N]  More");
        assert_eq!(action(keys, Some(LastInput::KeyboardMouse)), action(keys, None));
        assert!(action(keys, Some(LastInput::Pad)).eq("[RB + D-pad right]  Search them      [RB + X]  More"));
        assert!(action(keys, Some(LastInput::PlayStationPad)).contains("[R1 + Square]  More"));
        assert!(action([0, 0], Some(LastInput::KeyboardMouse)).starts_with("[RB + D-pad right]"), "no key of its own");
        let one = lines_of("", &["Stop them".to_owned(), String::new()], keys, None);
        assert_eq!(one.len(), 1);
        assert_eq!(one[0].text, "[Y]  Stop them");
    }

    /// A prompt with two presses said now, nothing held.
    fn said_now(keys: [u8; 2]) {
        say("Hands up".into(), ["Search them".into(), "More".into()], keys, Call::None, Instant::now());
        input(0, &[], false);
    }

    /// The prompt and what holds it away taken back.
    fn over() {
        crate::mousehook::HUD_FOR_TEST.set(None);
        crate::mapmouse::set_map_active_for_test(false);
        say(String::new(), [String::new(), String::new()], [0; 2], Call::None, Instant::now());
        input(0, &[], false);
    }

    #[test]
    fn paused_or_on_the_map_no_prompt_shows_and_its_keys_are_the_titles() {
        use crate::mousehook::{HUD_FOR_TEST, HudMenuState};
        let _guard = test_lock();
        let shown = || !lines(Instant::now()).is_empty();
        let y = Taken { keys: [Y, 0], pads: 0 };
        for (menu, map, shows) in [
            (HudMenuState::Closed, false, true),
            (HudMenuState::Open, false, false),
            (HudMenuState::Unknown, false, false),
            (HudMenuState::Closed, true, false),
            // Another build, or `LARP_CONTROLS=pad`: the host cannot tell.
            (HudMenuState::Unavailable, false, true),
        ] {
            HUD_FOR_TEST.set(Some(menu));
            crate::mapmouse::set_map_active_for_test(map);
            said_now([Y, N]);
            assert_eq!(shown(), shows, "{menu:?}, map {map}");
            assert_eq!(input(0, &[Y], false), if shows { y } else { Taken::default() }, "{menu:?}, map {map}");
            input(0, &[], false);
        }
        // Paused with it on the screen: gone at that poll, back after, and a key still held then is no press.
        HUD_FOR_TEST.set(Some(HudMenuState::Closed));
        crate::mapmouse::set_map_active_for_test(false);
        said_now([Y, N]);
        assert!(shown());
        HUD_FOR_TEST.set(Some(HudMenuState::Open));
        assert_eq!(input(RB | BUTTONS[0], &[Y], false), Taken::default());
        assert!(!shown());
        HUD_FOR_TEST.set(Some(HudMenuState::Closed));
        assert_eq!(input(RB | BUTTONS[0], &[Y], false), Taken::default(), "held since the pause");
        assert!(shown());
        over();
    }

    #[test]
    fn a_key_that_plays_the_pad_stays_the_titles() {
        let _guard = test_lock();
        let action = || said(Instant::now())[1].text.clone();
        mouse::mnk_for_test(false);
        said_now([Y, N]);
        let (names, y, n) = (action(), input(0, &[Y], false), input(0, &[N], false));
        input(0, &[], false);
        said_now([b'U', b'O']);
        let u = input(0, b"U", false);
        mouse::mnk_for_test(true);
        said_now([Y, N]);
        let y_enhanced = input(0, &[Y], false);
        over();
        assert_eq!(y, Taken::default(), "Y is the stand-in pad's Y");
        assert_eq!(n, Taken { keys: [0, N], pads: 0 }, "N is no button of it");
        assert!(!names.contains("[Y]"), "{names}");
        assert_eq!(u, Taken { keys: [b'U', 0], pads: 0 });
        assert_eq!(y_enhanced, Taken { keys: [Y, 0], pads: 0 });
    }

    #[test]
    fn a_prompt_not_said_again_is_over_and_one_with_no_first_press_is_none() {
        let _guard = test_lock();
        let t0 = Instant::now();
        let does = |a: &str| [a.to_owned(), String::new()];
        assert_eq!(say("x".into(), does("Stop"), [Y, N], Call::None, t0), (true, true));
        assert_eq!(say("x".into(), does("Stop"), [Y, N], Call::None, t0), (true, false), "said again");
        assert_eq!(say("x".into(), does("Search"), [Y, N], Call::None, t0), (true, true));
        assert_eq!(said(t0).len(), 2);
        assert!(said(t0 + LASTS).is_empty(), "over a second after it was last said");
        assert_eq!(say(String::new(), does(""), [0, 0], Call::None, t0), (false, true));
        assert_eq!(say(String::new(), does(""), [0, 0], Call::None, t0), (false, false));
        assert!(said(t0).is_empty());
        assert_eq!(input(0, &[Y], false), Taken::default());
        assert!(!ACTIVE.load(Ordering::Acquire), "a poll finds nothing left to look after");
    }

    #[test]
    fn keys_have_names() {
        assert_eq!(key_name(b'U'), "U");
        assert_eq!(key_name(b'7'), "7");
        assert_eq!(key_name(0x70), "F1");
        assert_eq!(key_name(0x7B), "F12");
        assert_eq!(key_name(0x65), "Num 5");
    }
}
