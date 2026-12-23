//! Auto-tune: the performance profile (`crate::perfprofile`) that suits
//! this PC, from what the launcher detects: the card's maker and memory,
//! the display's rate, and whether it runs under Wine or Proton.
//!
//! The decision ([`recommend`]):
//!
//! | card's own memory      | display          | profile     |
//! |------------------------|------------------|-------------|
//! | 6 GB or less           | any              | Potato      |
//! | not known, or < 15 GB  | any              | Balanced    |
//! | 15 GB and up           | under 100 Hz     | Max quality |
//! | 15 GB and up           | 100 to 143 Hz    | Balanced    |
//! | 15 GB and up           | 144 Hz and up    | High FPS    |
//! | an RX 9070 (Windows)   | 120 Hz and up    | Smooth frame gen, with MVFG |
//!
//! The maker decides the values inside the profile (`perfprofile::Machine`):
//! DLSS on an NVIDIA RTX card, FSR on every other (AMD, Intel, an NVIDIA
//! GTX); FSR 4 on an RX 9000 under Windows. Under Wine or Proton the same
//! table holds, with what is known not to work there left out: FSR 4 (AMD's
//! Windows driver is not there) and, as everywhere, AMD's own frame pacing
//! and frame generation on async compute, which no profile turns on (larp
//! keeps both off by default under Wine).
//!
//! When it acts ([`offer`]): it only suggests, Apply or Not now, once for
//! each PC it has seen ([`fingerprint`]). One exception, asked for: on an RX
//! 9070, a first start whose graphics were never picked, here or in F10,
//! begins with its profile ([`is_default`]), and the first start's card says
//! so. Settings a player has are never changed by it.

use crate::gpu;
use crate::perfprofile::{Machine, Profile};
use crate::potato;

/// The profile for `m`.
pub fn recommend(m: &Machine) -> Profile {
    match m.vram_mb {
        Some(mb) if potato::suits(mb) => Profile::Potato,
        // Half of a 120 Hz display is the 60 that generated frames need.
        Some(mb) if mb >= gpu::SERIES_X_FROM_MB && m.rx9070() && m.refresh_hz.is_some_and(|hz| hz >= 120) => {
            Profile::FrameGen
        }
        Some(mb) if mb >= gpu::SERIES_X_FROM_MB => match m.refresh_hz {
            Some(hz) if hz >= 144 => Profile::HighFps,
            Some(hz) if hz >= 100 => Profile::Balanced,
            _ => Profile::MaxQuality,
        },
        _ => Profile::Balanced,
    }
}

/// The same where the card's own answer is known: one that runs the game
/// only with `crate::cardcheck::OPTION` (`old`) draws it in a slower way,
/// whatever memory it has, so the lightest profile suits it.
pub fn recommend_on(m: &Machine, old: bool) -> Profile {
    if old { Profile::Potato } else { recommend(m) }
}

/// Whether `p` is what a new install begins with on `m`, not only suggested:
/// Smooth frame gen on an RX 9070.
pub fn is_default(p: Profile, m: &Machine) -> bool {
    p == Profile::FrameGen && m.rx9070()
}

/// Whether F10's file (`text`; none: no file) leaves the picture's settings
/// a profile sets as the game has them. One the player picked there is
/// theirs, so nothing is applied over it.
pub fn f10_untouched(text: Option<&str>) -> bool {
    let Some(text) = text else { return true };
    ["upscaler", "upscaler_mode", "fsr_version", "frame_generation", "frame_generator", "frame_rate", "even_pacing"]
        .iter()
        .all(|key| crate::holdswitch::value_of(text, key).is_none_or(|v| matches!(v.trim(), "" | "default")))
}

/// The PC in a few words: `AMD Radeon RX 9070 XT, 16 GB, 165 Hz, Windows`.
pub fn detected(m: &Machine, card_name: Option<&str>) -> String {
    let mut parts = vec![card_name.filter(|n| !n.trim().is_empty()).map_or("No graphics card found".to_owned(), |n| n.trim().to_owned())];
    if let Some(mb) = m.vram_mb {
        parts.push(memory_words(mb));
    }
    if let Some(hz) = m.refresh_hz {
        parts.push(format!("{hz} Hz"));
    }
    parts.push(if m.wine { "Wine/Proton" } else { "Windows" }.into());
    parts.join(", ")
}

/// A card's memory as it is sold: 16,304 MB is "16 GB", 4,080 MB "4 GB".
pub fn memory_words(mb: u64) -> String {
    let gb = mb as f64 / 1024.0;
    if gb >= 1.0 {
        format!("{} GB", gb.round() as u64)
    } else {
        format!("{mb} MB")
    }
}

/// What the suggestion was answered for: the card, its memory, the display
/// and Wine. A change of any of them offers the suggestion again.
pub fn fingerprint(m: &Machine, card_name: Option<&str>) -> String {
    format!(
        "{}|{}|{}|{}",
        card_name.unwrap_or("").trim().replace('|', "/"),
        m.vram_mb.unwrap_or(0),
        m.refresh_hz.unwrap_or(0),
        if m.wine { "wine" } else { "windows" }
    )
}

/// What auto-tune does now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Offer {
    /// Nothing to show.
    Quiet,
    /// Show the card: Apply or Not now. Nothing is applied by itself.
    Suggest(Profile),
    /// A first start on a PC this is the default of ([`is_default`]): apply
    /// it, and say so.
    Begin(Profile),
}

/// Whose start this is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Player {
    /// Graphics were picked before: they are the player's.
    Installed,
    /// A first start whose graphics were never picked
    /// (`crate::firstrun::wants_recommended`).
    New,
    /// The same, with nothing picked in F10 either ([`f10_untouched`]), on a
    /// PC the recommended profile is the default of ([`is_default`]).
    NewOnDefault,
}

/// The auto-tune decision for this start.
/// - `card_known`: a card was found (nothing is decided without one).
/// - `asked`: "Detect again" was pressed: suggest even where answered.
/// - `seen`: `autotune_seen`; `print`: this PC's [`fingerprint`].
pub fn offer(
    card_known: bool,
    player: Player,
    asked: bool,
    seen: &str,
    print: &str,
    current: Profile,
    recommended: Profile,
) -> Offer {
    if !card_known {
        return Offer::Quiet;
    }
    if seen != print {
        match player {
            Player::NewOnDefault => return Offer::Begin(recommended),
            Player::New => return Offer::Suggest(recommended),
            Player::Installed => {}
        }
    }
    if asked || (seen != print && current != recommended) {
        return Offer::Suggest(recommended);
    }
    Offer::Quiet
}

/// Whether the launcher runs under Wine (or Proton, which is Wine): ntdll
/// exports `wine_get_version`, as larp's own check reads it
/// (`larp_gpu::host::on_wine`); failing that, Wine's own registry key
/// (`HKCU\Software\Wine`). The preview off Windows: `LARPCITY_PREVIEW_WINE`.
pub fn on_wine() -> bool {
    wine_version().is_some() || wine_key()
}

/// Wine's version, where it says (`wine_get_version`).
#[cfg(windows)]
pub fn wine_version() -> Option<String> {
    use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
    use windows::core::{s, w};
    // SAFETY: lookups in ntdll, which every process has loaded; Wine's
    // export takes nothing and returns a static, terminated string.
    unsafe {
        let ntdll = GetModuleHandleW(w!("ntdll.dll")).ok()?;
        let f = GetProcAddress(ntdll, s!("wine_get_version"))?;
        let f: extern "C" fn() -> *const std::ffi::c_char = std::mem::transmute(f);
        let p = f();
        let text = if p.is_null() { String::new() } else { std::ffi::CStr::from_ptr(p).to_string_lossy().into_owned() };
        Some(text.trim().to_owned())
    }
}

#[cfg(not(windows))]
pub fn wine_version() -> Option<String> {
    std::env::var("LARPCITY_PREVIEW_WINE").ok().map(|v| if v.trim() == "1" { "9.0".into() } else { v })
}

#[cfg(windows)]
fn wine_key() -> bool {
    use windows::Win32::Foundation::ERROR_SUCCESS;
    use windows::Win32::System::Registry::{HKEY, HKEY_CURRENT_USER, KEY_READ, RegCloseKey, RegOpenKeyExW};
    use windows::core::w;
    let mut key = HKEY::default();
    // SAFETY: opens a key for reading into `key`, closed at once.
    unsafe {
        if RegOpenKeyExW(HKEY_CURRENT_USER, w!(r"Software\Wine"), None, KEY_READ, &mut key) == ERROR_SUCCESS {
            let _ = RegCloseKey(key);
            return true;
        }
    }
    false
}

#[cfg(not(windows))]
fn wine_key() -> bool {
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::perfprofile::{self, Field, targets};

    fn pc(vendor: u32, device: u32, gb: Option<u64>, hz: Option<u32>, wine: bool) -> Machine {
        Machine { vendor, device, vram_mb: gb.map(|g| g * 1024 - 80), refresh_hz: hz, wine, display: None }
    }

    fn upscaler(m: &Machine) -> &'static str {
        targets(recommend(m), m).iter().find(|(f, _)| *f == Field::Upscaler).map_or("", |(_, v)| v)
    }

    fn fsr_version(m: &Machine) -> Option<&'static str> {
        targets(recommend(m), m).iter().find(|(f, _)| *f == Field::FsrVersion).map(|(_, v)| *v)
    }

    #[test]
    fn a_card_that_needs_the_old_card_option_gets_the_lightest_and_no_other_does() {
        let rx580 = pc(gpu::AMD, 0x6fdf, Some(8), Some(60), false);
        assert_eq!((recommend_on(&rx580, true), recommend_on(&rx580, false)), (Profile::Potato, Profile::Balanced));
        let rx9070 = pc(gpu::AMD, 0x7550, Some(16), Some(165), false);
        assert_eq!(recommend_on(&rx9070, false), recommend(&rx9070));
    }

    /// The whole table: every maker, each memory tier, each display tier,
    /// with and without Wine.
    #[test]
    fn the_decision_table() {
        let makers = [
            (gpu::AMD, 0x7550),    // RX 9070 XT (RDNA 4)
            (gpu::AMD, 0x744c),    // RX 7900 XTX (RDNA 3)
            (gpu::NVIDIA, 0x2684), // RTX 4090
            (gpu::NVIDIA, 0x2184), // GTX 1660
            (gpu::INTEL, 0x56a0),  // Arc A770
            (0x1234, 0x0001),      // another maker
        ];
        // (memory in GB, display Hz, profile)
        let table: &[(Option<u64>, Option<u32>, Profile)] = &[
            (Some(4), Some(60), Profile::Potato),
            (Some(4), Some(165), Profile::Potato),
            (Some(6), Some(144), Profile::Potato),
            (Some(8), Some(60), Profile::Balanced),
            (Some(8), Some(240), Profile::Balanced),
            (Some(12), Some(144), Profile::Balanced),
            (Some(12), None, Profile::Balanced),
            (Some(16), Some(60), Profile::MaxQuality),
            (Some(16), Some(75), Profile::MaxQuality),
            (Some(16), None, Profile::MaxQuality),
            (Some(16), Some(100), Profile::Balanced),
            (Some(16), Some(120), Profile::Balanced),
            (Some(16), Some(143), Profile::Balanced),
            (Some(16), Some(144), Profile::HighFps),
            (Some(24), Some(165), Profile::HighFps),
            (Some(24), Some(240), Profile::HighFps),
            (None, Some(165), Profile::Balanced),
            (None, None, Profile::Balanced),
        ];
        for &(vendor, device) in &makers {
            for &(gb, hz, want) in table {
                for wine in [false, true] {
                    let m = pc(vendor, device, gb, hz, wine);
                    // An RX 9070 under Windows on 120 Hz and up: generated frames.
                    let rx9070 = (vendor, device, wine) == (gpu::AMD, 0x7550, false);
                    let fast = gb.is_some_and(|g| g >= 16) && hz.is_some_and(|h| h >= 120);
                    let want = if rx9070 && fast { Profile::FrameGen } else { want };
                    assert_eq!(recommend(&m), want, "{vendor:#x}/{device:#x} {gb:?} GB {hz:?} Hz wine {wine}");
                }
            }
        }
    }

    #[test]
    fn the_maker_decides_the_upscaler_and_wine_the_fsr_version() {
        for wine in [false, true] {
            let at = |vendor, device| pc(vendor, device, Some(16), Some(165), wine);
            // NVIDIA RTX: DLSS; a GTX: FSR.
            assert_eq!(upscaler(&at(gpu::NVIDIA, 0x2684)), "dlss");
            assert_eq!(upscaler(&pc(gpu::NVIDIA, 0x2184, Some(8), Some(60), wine)), "fsr");
            // AMD, Intel, others: FSR.
            assert_eq!(upscaler(&at(gpu::AMD, 0x7550)), "fsr");
            assert_eq!(upscaler(&at(gpu::AMD, 0x744c)), "fsr");
            assert_eq!(upscaler(&at(gpu::INTEL, 0x56a0)), "fsr");
            assert_eq!(upscaler(&at(0x1234, 1)), "fsr");
            // FSR 4 on an RX 9000 under Windows only.
            assert_eq!(fsr_version(&at(gpu::AMD, 0x7550)), (!wine).then_some("default"));
            assert_eq!(fsr_version(&at(gpu::AMD, 0x744c)), None);
            assert_eq!(fsr_version(&at(gpu::NVIDIA, 0x2684)), None);
        }
    }

    #[test]
    fn under_wine_no_profile_turns_on_what_larp_keeps_off_there() {
        let m = pc(gpu::AMD, 0x7550, Some(16), Some(165), true);
        for p in perfprofile::ALL {
            for (f, _) in targets(p, &m) {
                assert_ne!(f, Field::FsrVersion, "{p:?}");
            }
        }
        // AMD's frame pacing and async compute are not among the fields at all.
        let mut s = crate::config::Settings::default();
        for p in perfprofile::ALL {
            perfprofile::apply(&mut s, p, &m);
            assert!(s.fsr_fg_pacing.is_empty() && s.fg_async.is_empty() && s.fsr_version.is_empty());
        }
    }

    #[test]
    fn the_pc_is_named_in_a_few_words_with_its_pick() {
        let m = pc(gpu::AMD, 0x7550, Some(16), Some(165), false);
        assert_eq!(detected(&m, Some("AMD Radeon RX 9070 XT")), "AMD Radeon RX 9070 XT, 16 GB, 165 Hz, Windows");
        assert_eq!(recommend(&m).name(), "Smooth frame gen");
        let w = pc(gpu::NVIDIA, 0x2184, Some(6), None, true);
        assert_eq!(detected(&w, Some(" GTX 1660 ")), "GTX 1660, 6 GB, Wine/Proton");
        assert_eq!(recommend(&w).name(), "Potato");
        assert_eq!(detected(&Machine::default(), None), "No graphics card found, Windows");
        assert_eq!(memory_words(4_080), "4 GB");
        assert_eq!(memory_words(512), "512 MB");
    }

    #[test]
    fn the_fingerprint_changes_with_the_card_the_display_and_wine() {
        let m = pc(gpu::AMD, 0x7550, Some(16), Some(165), false);
        let a = fingerprint(&m, Some("RX 9070 XT"));
        assert_eq!(a, fingerprint(&m, Some("RX 9070 XT")));
        assert_ne!(a, fingerprint(&Machine { refresh_hz: Some(60), ..m }, Some("RX 9070 XT")));
        assert_ne!(a, fingerprint(&Machine { wine: true, ..m }, Some("RX 9070 XT")));
        assert_ne!(a, fingerprint(&m, Some("RX 7900 XT")));
        assert!(!fingerprint(&m, Some("a|b")).contains("a|b"));
    }

    #[test]
    fn every_player_gets_only_a_suggestion_nothing_is_applied_by_itself() {
        use Profile::*;
        let print = "pc";
        // No card: nothing.
        assert_eq!(offer(false, Player::New, false, "", print, Custom, HighFps), Offer::Quiet);
        // A first start with graphics never picked: suggested, Apply or Not now.
        assert_eq!(offer(true, Player::New, false, "", print, Custom, HighFps), Offer::Suggest(HighFps));
        // Potato mode too.
        assert_eq!(offer(true, Player::New, false, "", print, Custom, Potato), Offer::Suggest(Potato));
        // A first start answered with Not now: quiet, as for anyone.
        assert_eq!(offer(true, Player::New, false, print, print, Custom, HighFps), Offer::Quiet);
        // An installed player: suggested, never applied.
        assert_eq!(offer(true, Player::Installed, false, "", print, Custom, HighFps), Offer::Suggest(HighFps));
        // Answered for this PC: quiet, until the PC changes or Detect again.
        assert_eq!(offer(true, Player::Installed, false, print, print, Custom, HighFps), Offer::Quiet);
        assert_eq!(offer(true, Player::Installed, false, "old pc", print, Custom, HighFps), Offer::Suggest(HighFps));
        assert_eq!(offer(true, Player::Installed, true, print, print, Custom, HighFps), Offer::Suggest(HighFps));
        // Already on the recommended profile: nothing to suggest.
        assert_eq!(offer(true, Player::Installed, false, "", print, HighFps, HighFps), Offer::Quiet);
        // Detect again says so even then.
        assert_eq!(offer(true, Player::Installed, true, print, print, HighFps, HighFps), Offer::Suggest(HighFps));
    }

    /// A new install on an RX 9070 begins with its profile, once; a player's
    /// own settings, picked here or in F10, and every other card do not.
    #[test]
    fn a_new_install_on_an_rx_9070_begins_with_smooth_frame_gen() {
        use Profile::*;
        let m = pc(gpu::AMD, 0x7550, Some(16), Some(165), false);
        assert!(is_default(recommend(&m), &m));
        assert_eq!(offer(true, Player::NewOnDefault, false, "", "pc", Custom, FrameGen), Offer::Begin(FrameGen));
        // Answered or begun on this PC before: quiet.
        assert_eq!(offer(true, Player::NewOnDefault, false, "pc", "pc", Custom, FrameGen), Offer::Quiet);
        // An installed player: suggested only.
        assert_eq!(offer(true, Player::Installed, false, "", "pc", Custom, FrameGen), Offer::Suggest(FrameGen));
        for other in [
            pc(gpu::AMD, 0x7550, Some(16), Some(60), false),
            pc(gpu::AMD, 0x7550, Some(16), Some(165), true),
            pc(gpu::AMD, 0x7590, Some(16), Some(165), false),
            pc(gpu::AMD, 0x744c, Some(24), Some(165), false),
            pc(gpu::NVIDIA, 0x2684, Some(24), Some(240), false),
        ] {
            assert!(!is_default(recommend(&other), &other), "{other:?}");
        }
        // What it sets: FSR (4, the newest), MVFG at 2x, 80 fps: 160 on 165 Hz.
        let got = targets(recommend(&m), &m);
        for want in [(Field::Upscaler, "fsr"), (Field::FsrVersion, "default"), (Field::FrameGeneration, "2x"), (Field::FrameGenerator, "mvfg"), (Field::FrameRate, "80")] {
            assert!(got.contains(&want), "{want:?} in {got:?}");
        }
    }

    #[test]
    fn a_pick_made_in_f10_is_the_players() {
        assert!(f10_untouched(None) && f10_untouched(Some("")));
        assert!(f10_untouched(Some("[picture]\nhdr = off\nframe_rate = default\n")));
        assert!(!f10_untouched(Some("[picture]\nframe_rate = 120\n")));
        assert!(!f10_untouched(Some("[picture]\nframe_generation = 4x\n")));
        assert!(!f10_untouched(Some("[picture]\nupscaler = fsr\n")));
    }

    #[test]
    fn not_under_wine_in_the_tests() {
        // The tests run natively (Linux, or Windows); the preview's switch unset.
        if std::env::var_os("LARPCITY_PREVIEW_WINE").is_none() && !cfg!(windows) {
            assert!(!on_wine());
        }
    }
}
