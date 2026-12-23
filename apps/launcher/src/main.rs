//! ViceLarp's launcher (`ViceLarp.exe`): one window to pick the game
//! folder, see the card and its recommended console, choose graphics,
//! frame rate and controls, run fixes, and start `bin\larp.exe` with all of
//! it, its output kept in `logs\` and zipped for a report when a run ends
//! badly.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]
// Off Windows only the settings and launch logic build, for their tests.
#![cfg_attr(not(windows), allow(dead_code, unused_mut, unused_imports))]

mod advice;
mod autopilot;
mod autotune;
mod bench;
mod bestset;
mod buildwatch;
mod cachefind;
mod cardcheck;
mod cardtimes;
mod config;
mod costs;
mod crc32;
mod detect;
mod f10rows;
mod fgtruth;
mod fitscreen;
mod firstrun;
mod discord;
mod faces;
mod fmt;
mod fontpreview;
mod fsrprobe;
mod freezes;
mod modfacts;
mod modfile;
mod modkeys;
mod modget;
mod modlib;
mod modman;
mod modqueue;
mod modwarn;
mod modwatch;
mod gpu;
mod guide;
mod live;
mod gamefiles;
mod gametext;
mod holdswitch;
mod hunt;
#[cfg(any(windows, feature = "preview"))]
mod icon_art;
mod idleprep;
mod migrate;
mod motion;
mod oldname;
mod profiles;
mod palette;
mod pccheck;
mod playstats;
mod pad;
mod perfprofile;
mod phonemap;
mod potato;
mod played;
mod prefs;
mod presence;
mod prep;
// Wired to the window in the slice after this one.
#[allow(dead_code)]
mod problems;
mod quickresume;
mod keybind;
mod keyref;
mod ready;
mod readysum;
mod run;
mod runs;
mod saferun;
mod savefind;
mod timeline;
mod trial;
mod saves;
mod setbackup;
mod share;
mod skyline_scene;
mod telemetry;
#[cfg(any(windows, feature = "preview"))]
mod single;
mod testpc;
mod textstyle;
#[cfg(any(windows, feature = "preview"))]
mod ui;
mod update;
// Its `Source::ExtrasMods` and `Needs::ViceHook` wait for the first entry
// that uses them; the mod library reads every variant.
#[allow(dead_code)]
mod vetted;
mod samemod;
mod sandboxed;
mod welcome;
mod whatsnew;

/// The build's version as it is shown and logged: `LARP_BUILD` where the
/// build sets it (the release build does, as `bin\larp.exe`'s log header
/// takes it), else the crate's own.
pub(crate) const VERSION: &str = version_of(option_env!("LARP_BUILD"));

const fn version_of(build: Option<&'static str>) -> &'static str {
    match build {
        Some(v) if !v.is_empty() => v,
        _ => env!("CARGO_PKG_VERSION"),
    }
}

/// The commit the release build was made from and that commit's time
/// (seconds since 1970), as CI stamps them (`LARP_BUILD_SHA`,
/// `LARP_BUILD_TIME`). A local build has neither: the updater then cannot
/// tell whether a zip is newer (`crate::update::running`).
pub(crate) const BUILD_SHA: Option<&str> = stamp_of(option_env!("LARP_BUILD_SHA"));
pub(crate) const BUILD_TIME: Option<&str> = stamp_of(option_env!("LARP_BUILD_TIME"));

const fn stamp_of(value: Option<&'static str>) -> Option<&'static str> {
    match value {
        Some(v) if !v.is_empty() => Some(v),
        _ => None,
    }
}

#[cfg(any(windows, feature = "preview"))]
fn main() -> eframe::Result {
    use eframe::egui;

    // `ViceLarp.exe --fsr-probe <folder>`: the FSR pre-check's own process
    // (`fsrprobe`), before the single-instance guard and any window. It
    // prints its answer and ends.
    #[cfg(windows)]
    if let Some(folder) = fsrprobe::probe_folder(std::env::args_os()) {
        std::process::exit(fsrprobe::probe_main(folder.as_deref()));
    }
    // `ViceLarp.exe --card-check`: whether the cards can run the game
    // (`cardcheck`), in the same way.
    #[cfg(windows)]
    if std::env::args_os().nth(1).is_some_and(|a| a == cardcheck::ARG) {
        std::process::exit(cardcheck::check_main());
    }
    let exe_dir = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(std::path::Path::to_path_buf))
        .unwrap_or_else(|| std::path::PathBuf::from("."));
    // One launcher at a time: a second one brings the first forward.
    let just_updated = std::env::args().any(|a| a == update::UPDATED_ARG);
    let Some(_only_one) = single::claim(just_updated) else {
        return Ok(());
    };
    let paths = config::Layout::find(&exe_dir, std::path::Path::is_file);
    // The window opens where it was left, if that place is still on a screen.
    let kept_settings = match config::read_ini(&paths.settings_file()) {
        config::IniRead::Text(t) => Some(config::Settings::parse(&t)),
        _ => None,
    };
    let kept = kept_settings.as_ref().and_then(config::Settings::window_rect).filter(|&r| on_screen(r));
    // Maximized when it was closed maximized (on the screen it was on).
    let maximized = kept_settings.as_ref().is_some_and(|s| s.prefs.maximized);
    let mut viewport = egui::ViewportBuilder::default()
        .with_title("ViceLarp")
        .with_inner_size([1180.0, 780.0])
        .with_min_inner_size([960.0, 640.0])
        .with_icon(std::sync::Arc::new(ui::icon()));
    if let Some([x, y, w, h]) = kept {
        viewport = viewport.with_position([x, y]).with_inner_size([w, h]);
    }
    if maximized {
        viewport = viewport.with_maximized(true);
    }
    let options = eframe::NativeOptions {
        viewport,
        centered: kept.is_none(),
        ..Default::default()
    };
    eframe::run_native(
        "ViceLarp",
        options,
        Box::new(move |cc| Ok(Box::new(ui::App::new(cc, paths)))),
    )
}

/// Whether the title bar of a window at `[x, y, w, h]` (in points) falls
/// on the desktop as it is now: a screen unplugged since must not leave the
/// launcher out of reach.
#[cfg(windows)]
fn on_screen([x, y, w, _]: [f32; 4]) -> bool {
    use windows::Win32::UI::HiDpi::GetDpiForSystem;
    use windows::Win32::UI::WindowsAndMessaging::{
        GetSystemMetrics, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN,
    };
    // SAFETY: plain queries without arguments to keep alive.
    let (left, top, wide, high, dpi) = unsafe {
        (
            GetSystemMetrics(SM_XVIRTUALSCREEN),
            GetSystemMetrics(SM_YVIRTUALSCREEN),
            GetSystemMetrics(SM_CXVIRTUALSCREEN),
            GetSystemMetrics(SM_CYVIRTUALSCREEN),
            GetDpiForSystem(),
        )
    };
    if wide <= 0 || high <= 0 {
        return false;
    }
    let scale = (dpi.max(96) as f32) / 96.0;
    let (left, top) = (left as f32 / scale, top as f32 / scale);
    let (right, bottom) = (left + wide as f32 / scale, top + high as f32 / scale);
    // At least 120 points of the title bar's width, and its top, on screen.
    x + w.min(240.0) > left + 120.0 && x < right - 120.0 && y >= top - 8.0 && y < bottom - 40.0
}

#[cfg(all(not(windows), feature = "preview"))]
fn on_screen(_: [f32; 4]) -> bool {
    true
}

#[cfg(not(any(windows, feature = "preview")))]
fn main() {
    eprintln!("The LarpCity launcher runs on Windows; on Linux, start larp through linux/run.sh.");
}

#[cfg(test)]
mod version_tests {
    use super::version_of;

    #[test]
    fn an_empty_stamp_is_no_stamp() {
        assert_eq!(super::stamp_of(Some("")), None);
        assert_eq!(super::stamp_of(None), None);
        assert_eq!(super::stamp_of(Some("1700000000")), Some("1700000000"));
    }

    #[test]
    fn the_release_build_shows_its_build_version_not_the_crates() {
        assert_eq!(version_of(Some("2.0.0-amd")), "2.0.0-amd");
        assert_eq!(version_of(Some("")), env!("CARGO_PKG_VERSION"));
        assert_eq!(version_of(None), env!("CARGO_PKG_VERSION"));
    }
}
