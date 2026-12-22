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
//!
//! The maker decides the values inside the profile (`perfprofile::Machine`):
//! DLSS on an NVIDIA RTX card, FSR on every other (AMD, Intel, an NVIDIA
//! GTX); FSR 4 on an RX 9000 under Windows. Under Wine or Proton the same
//! table holds, with what is known not to work there left out: FSR 4 (AMD's
//! Windows driver is not there) and, as everywhere, AMD's own frame pacing
//! and frame generation on async compute, which no profile turns on (larp
//! keeps both off by default under Wine).
//!
//! When it acts ([`offer`]): on a first start whose graphics were never
//! picked, the profile is applied by itself (with Undo), except Potato mode,
//! which always asks first; otherwise it is only
//! suggested, Apply or Not now, once for each PC it has seen
//! ([`fingerprint`]).

use crate::gpu;
use crate::perfprofile::{Machine, Profile};
use crate::potato;

/// The profile for `m`.
pub fn recommend(m: &Machine) -> Profile {
    match m.vram_mb {
        Some(mb) if potato::suits(mb) => Profile::Potato,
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
    /// Show the card: Apply or Not now. Nothing is applied by itself, a
    /// first start's included.
    Suggest(Profile),
}

/// The auto-tune decision for this start.
/// - `card_known`: a card was found (nothing is decided without one).
/// - `new_player`: a first start whose graphics were never picked
///   (`crate::firstrun::wants_recommended`).
/// - `asked`: "Detect again" was pressed: suggest even where answered.
/// - `seen`: `autotune_seen`; `print`: this PC's [`fingerprint`].
pub fn offer(
    card_known: bool,
    new_player: bool,
    asked: bool,
    seen: &str,
    print: &str,
    current: Profile,
    recommended: Profile,
) -> Offer {
    if !card_known {
        return Offer::Quiet;
    }
    if new_player && seen != print {
        return Offer::Suggest(recommended);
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
        assert_eq!(recommend(&m).name(), "High FPS");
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
        assert_eq!(offer(false, true, false, "", print, Custom, HighFps), Offer::Quiet);
        // A first start with graphics never picked: suggested, Apply or Not now.
        assert_eq!(offer(true, true, false, "", print, Custom, HighFps), Offer::Suggest(HighFps));
        // Potato mode too.
        assert_eq!(offer(true, true, false, "", print, Custom, Potato), Offer::Suggest(Potato));
        // A first start answered with Not now: quiet, as for anyone.
        assert_eq!(offer(true, true, false, print, print, Custom, HighFps), Offer::Quiet);
        // An installed player: suggested, never applied.
        assert_eq!(offer(true, false, false, "", print, Custom, HighFps), Offer::Suggest(HighFps));
        // Answered for this PC: quiet, until the PC changes or Detect again.
        assert_eq!(offer(true, false, false, print, print, Custom, HighFps), Offer::Quiet);
        assert_eq!(offer(true, false, false, "old pc", print, Custom, HighFps), Offer::Suggest(HighFps));
        assert_eq!(offer(true, false, true, print, print, Custom, HighFps), Offer::Suggest(HighFps));
        // Already on the recommended profile: nothing to suggest.
        assert_eq!(offer(true, false, false, "", print, HighFps, HighFps), Offer::Quiet);
        // Detect again says so even then.
        assert_eq!(offer(true, false, true, print, print, HighFps, HighFps), Offer::Suggest(HighFps));
    }

    #[test]
    fn not_under_wine_in_the_tests() {
        // The tests run natively (Linux, or Windows); the preview's switch unset.
        if std::env::var_os("LARPCITY_PREVIEW_WINE").is_none() && !cfg!(windows) {
            assert!(!on_wine());
        }
    }
}
