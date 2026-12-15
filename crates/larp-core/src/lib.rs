//! Shared plumbing for every larp crate and tool.
//!
//! * [`config`]: where the user's files live (never inside the repository).
//! * [`policy`]: the runtime half of rule #1, refusing to write
//!   game-derived data into the source tree.
//! * [`logging`]: one tracing setup for all binaries.
//! * [`out`]: console lines that do not panic when they cannot be written.
//! * [`runinfo`]: facts about the run that the log's summaries repeat.
//! * [`pacing`]: the frame rate asked for (`LARP_FRAME_RATE`), one parser.
//! * [`uifont`]: the font library V2's own text is drawn in, and its keys.
//! * [`textdraw`]: one line of that text drawn into a mask (GDI, Windows).
//! * [`menufile`]: the F10 menu's own file, `menu_style.ini`.
//! * [`live`]: the game's frame rate now, in `logs\live.txt` for the launcher.
//! * [`prep`]: what `larp prep` and the launcher say to each other.
//! * [`hold`]: the frame-rate hold's decisions ("Hold my frame rate").
//! * [`bench`]: a benchmark's window of frames and its result file.
//! * [`hitches`]: why a frame was long, one record a hitch (`logs\freezes.txt`).
//! * [`png`]: a small PNG writer (screenshots, captures).
//! * [`modqueue`]: mod changes asked for in the game, for the launcher to make.
//! * [`upscale`]: the render size while an upscaler answers, on the title's grid.
//! * [`wine`]: whether the process runs under Wine.
//! * [`sha256`]: SHA-256, for the program's own file.

pub mod bench;
pub mod config;
pub mod frametimes;
pub mod hitches;
pub mod hold;
pub mod i18n;
pub mod live;
pub mod logging;
pub mod menufile;
pub mod modqueue;
pub mod pacing;
pub mod out;
pub mod pad;
pub mod png;
#[cfg(test)]
mod placeholders;
pub mod policy;
pub mod prep;
pub mod runinfo;
pub mod sha256;
pub mod switch;
pub mod textdraw;
pub mod uifont;
pub mod upscale;
pub mod wine;

pub use config::Config;
pub use policy::{PolicyError, ensure_outside_repo};

/// Native ultrawide output selected and verified by the runner before GPU startup.
pub static NATIVE_OUTPUT: std::sync::OnceLock<(u32, u32)> = std::sync::OnceLock::new();
