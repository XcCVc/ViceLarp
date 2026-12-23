//! Performance profiles: eight named sets of settings the Graphics page
//! already has, picked in one step at the top of the page.
//!
//! A profile only sets what the launcher already sets: the frame-rate cap,
//! the upscaler and its render size, frame generation and its generator,
//! even frame pacing, the FSR version on an RX 9000 under Windows, or Potato
//! mode (`crate::potato`, which keeps its own way back). Nothing else, and no
//! frame rate is promised: a profile says what it changes, not what it gives.
//!
//! The values follow the PC ([`Machine`]): DLSS on an NVIDIA RTX card, FSR
//! on every other; FSR 4 (the version `Newest`) on an RX 9000 under Windows;
//! caps that fit the display's rate.
//!
//! Which profile is in force ([`current`]) is not stored as a fact: the one
//! last picked (`perf_profile` in `launcher.ini`) shows only while every
//! value it set is still as it set it. Changing any of them shows Custom,
//! and the values stay the player's. A `launcher.ini` from before the
//! profiles has none picked: Custom, its settings untouched.
//!
//! Picking one gives what changed, setting by setting ([`Applied::changes`]),
//! and its Undo puts back every value the pick changed that is still as the
//! pick left it ([`undo`]); one changed since keeps the newer choice.

use crate::config::{self, Choice, Settings};
use crate::gpu;
use crate::potato;

/// A profile.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Profile {
    MaxQuality,
    Balanced,
    HighFps,
    Competitive,
    FrameGen,
    Quiet,
    Potato,
    Custom,
}

/// All eight, in the order the chooser lists them.
pub const ALL: [Profile; 8] = [
    Profile::MaxQuality,
    Profile::Balanced,
    Profile::HighFps,
    Profile::Competitive,
    Profile::FrameGen,
    Profile::Quiet,
    Profile::Potato,
    Profile::Custom,
];

impl Profile {
    /// The value kept in `launcher.ini` (`perf_profile`).
    pub fn key(self) -> &'static str {
        match self {
            Self::MaxQuality => "max-quality",
            Self::Balanced => "balanced",
            Self::HighFps => "high-fps",
            Self::Competitive => "competitive",
            Self::FrameGen => "frame-gen",
            Self::Quiet => "quiet",
            Self::Potato => "potato",
            Self::Custom => "custom",
        }
    }

    pub fn parse(key: &str) -> Option<Self> {
        ALL.into_iter().find(|p| p.key() == key.trim())
    }

    /// Its name in the chooser.
    pub fn name(self) -> &'static str {
        match self {
            Self::MaxQuality => "Max quality",
            Self::Balanced => "Balanced",
            Self::HighFps => "High FPS",
            Self::Competitive => "Competitive",
            Self::FrameGen => "Smooth frame gen",
            Self::Quiet => "Quiet",
            Self::Potato => "Potato",
            Self::Custom => "Custom",
        }
    }

    /// What it does, in a line. No frame rate is named.
    pub fn about(self) -> &'static str {
        match self {
            Self::MaxQuality => {
                "The sharpest picture: full render size with the upscaler as anti-aliasing only, a 60 fps cap, no generated frames."
            }
            Self::Balanced => {
                "The everyday pick: Quality render size (Balanced below 16 GB), a cap of 60, or 120 on a fast display."
            }
            Self::HighFps => {
                "More frames for a fast display: Balanced render size and a cap at your display's rate, no generated frames."
            }
            Self::Competitive => {
                "The least delay from input to screen: Performance render size, a cap at your display's rate, no generated frames and no pacing wait."
            }
            Self::FrameGen => {
                "Smoother motion: generated frames at 2x from your card's own generator, a cap at half your display's rate (60 at least) so the frames made fit it, Quality render size, even frame pacing. Adds a little delay."
            }
            Self::Quiet => {
                "Less work for the card, so it runs cooler and quieter (and longer on a battery): a 30 or 40 fps cap, evenly paced."
            }
            Self::Potato => {
                "Potato mode: smooth over sharp for a weak PC. Lowers the output size, render size and textures; only ever lowers."
            }
            Self::Custom => "Your own values, as you set them on this page.",
        }
    }
}

/// [`Profile::about`] for this machine: on a screen the output is fitted to
/// ([`crate::fitscreen`]), the render size the profile sets there and the
/// output size; elsewhere as it is.
pub fn about_on(p: Profile, m: &Machine) -> std::borrow::Cow<'static, str> {
    let line = about_at(p, m);
    if p == Profile::FrameGen && m.generator() == "mvfg" {
        return line
            .replace(OWN_GENERATOR, "from MVFG, ViceLarp's own generator")
            .replace(" Quality render size", " Balanced render size")
            .into();
    }
    line
}

/// How Smooth frame gen's line names an automatic generator.
const OWN_GENERATOR: &str = "from your card's own generator";

fn about_at(p: Profile, m: &Machine) -> std::borrow::Cow<'static, str> {
    use std::borrow::Cow;
    let Some(output) = crate::fitscreen::fits(m.display).filter(|_| m.big_card()) else {
        return Cow::Borrowed(p.about());
    };
    let Some(scale) = targets(p, m).into_iter().find(|(f, _)| *f == Field::UpscalerScale).map(|(_, v)| v) else {
        return Cow::Borrowed(p.about());
    };
    let size = match scale {
        "native" => "full render size (the upscaler as anti-aliasing only)".to_owned(),
        v => format!("{} render size", config::label(config::UPSCALER_SCALES, v)),
    };
    let at = format!("at your {} output", output.replace('x', " x "));
    Cow::Owned(match p {
        Profile::Balanced => format!("The everyday pick: {size}, a cap of 60, or 120 on a fast display, {at}."),
        Profile::HighFps => {
            format!("More frames for a fast display: {size} and a cap at your display's rate, no generated frames, {at}.")
        }
        Profile::Competitive => format!(
            "The least delay from input to screen: {size}, a cap at your display's rate, no generated frames and no pacing wait, {at}."
        ),
        Profile::FrameGen => format!(
            "Smoother motion: generated frames at 2x from your card's own generator, a cap at half your display's rate (60 at least) so the frames made fit it, {size}, even frame pacing, {at}. Adds a little delay."
        ),
        _ => return Cow::Borrowed(p.about()),
    })
}

/// What the profiles' values follow: the card, the display, and Wine.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Machine {
    /// The card's PCI vendor id (`gpu::AMD`, ...); 0: no card found.
    pub vendor: u32,
    pub device: u32,
    /// The card's own memory in MB (none: not known).
    pub vram_mb: Option<u64>,
    pub refresh_hz: Option<u32>,
    /// Running under Wine or Proton (`crate::autotune::on_wine`).
    pub wine: bool,
    /// The primary display's size (`gpu::display_size`): a 1440p or 1080p
    /// one gets its own output size (`crate::fitscreen`).
    pub display: Option<(u32, u32)>,
}

impl Machine {
    pub fn of(card: Option<&gpu::Card>, refresh_hz: Option<u32>, wine: bool) -> Self {
        Self {
            vendor: card.map_or(0, |c| c.vendor),
            device: card.map_or(0, |c| c.device),
            vram_mb: card.map(|c| c.vram_mb).filter(|&mb| mb > 0),
            refresh_hz,
            wine,
            display: None,
        }
    }

    /// The same, on a display of `size`.
    pub fn on_display(self, size: Option<(u32, u32)>) -> Self {
        Self { display: size, ..self }
    }

    pub fn rdna4(&self) -> bool {
        self.vendor == gpu::AMD && gpu::amd_generation(self.device) == Some("RDNA 4")
    }

    /// An NVIDIA card with DLSS: an RTX one ([`nvidia_rtx`]).
    pub fn dlss(&self) -> bool {
        self.vendor == gpu::NVIDIA && nvidia_rtx(self.device)
    }

    /// The upscaler the profiles pick: DLSS where the card has it, FSR (which
    /// runs on every card) elsewhere.
    pub fn upscaler(&self) -> &'static str {
        if self.dlss() { "dlss" } else { "fsr" }
    }

    /// FSR 4 (the FSR version `Newest`) is picked: an RX 9000 under Windows.
    /// Under Wine, AMD's Windows driver that offers FSR 4 is not there, so
    /// the version is left as it is.
    pub fn fsr4(&self) -> bool {
        self.rdna4() && !self.wine
    }

    /// An RX 9070, 9070 XT or 9070 GRE under Windows: Smooth frame gen is its
    /// default there, with MVFG (`crate::autotune`).
    pub fn rx9070(&self) -> bool {
        gpu::is_rx9070(self.vendor, self.device) && !self.wine
    }

    /// The generator Smooth frame gen picks: MVFG on an RX 9070, elsewhere
    /// automatic, the card's own.
    pub fn generator(&self) -> &'static str {
        if self.rx9070() { "mvfg" } else { "" }
    }

    fn hz(&self) -> u32 {
        self.refresh_hz.unwrap_or(60)
    }

    /// Memory for the Series X profile, as `larp setup` draws the line.
    pub fn big_card(&self) -> bool {
        self.vram_mb.is_some_and(|mb| mb >= gpu::SERIES_X_FROM_MB)
    }
}

/// Whether an NVIDIA device id is an RTX card (DLSS needs its tensor cores):
/// Turing and later (0x1e00 up), except Turing's GTX 16 and MX cards
/// (TU116 at 0x2180-0x21ff, TU117 at 0x1f80-0x1fff), which have none.
/// An unknown id below Turing is not.
pub fn nvidia_rtx(device: u32) -> bool {
    device >= 0x1e00 && !(0x1f80..=0x1fff).contains(&device) && !(0x2180..=0x21ff).contains(&device)
}

/// Where a start's frame-rate cap could come from ([`cap_for_unset`]).
#[derive(Clone, Copy, Debug)]
pub struct Unset<'a> {
    /// The launcher's pick ("": F10 menu decides).
    pub launcher: &'a str,
    /// `frame_rate` in the F10 menu's file (none: no line).
    pub f10: Option<&'a str>,
    /// A variable of the player's sets `LARP_FRAME_RATE`.
    pub fixed: bool,
    /// The frame generation the start runs with (`off`, `2x` ...).
    pub generation: &'a str,
}

/// The most [`cap_for_unset`] fills in: the hold and Autopilot aim at the
/// cap, and Recommended picks the same on a fast screen.
const UNSET_CAP_AT_MOST: u32 = 120;

/// The cap a start takes when nobody chose one: none in the launcher, none
/// in F10's file, no variable. The game then ran its own 60 (an invisible
/// cap: frame generation showed 120 at most). On a display faster than
/// that: the display's rate over frame generation's multiplier
/// ([`cap_at_most`]), [`UNSET_CAP_AT_MOST`] at most, when that is above 60;
/// otherwise none.
pub fn cap_for_unset(u: Unset<'_>, hz: Option<u32>) -> Option<&'static str> {
    let f10_chose = u.f10.map(str::trim).is_some_and(|v| !v.is_empty() && !v.eq_ignore_ascii_case("default"));
    if !u.launcher.is_empty() || f10_chose || u.fixed {
        return None;
    }
    let times: u32 = u.generation.trim().trim_end_matches(['x', 'X']).parse().unwrap_or(1).max(1);
    let cap = cap_at_most((hz? / times).min(UNSET_CAP_AT_MOST));
    (cap.parse::<u32>().ok()? > 60).then_some(cap)
}

/// [`cap_for_unset`] for a start, once (`Settings::cap_fill` records it):
/// `f10` is F10's file, `vars` the player's own variables. Not while F10's
/// "Hold my frame rate" is on (it aims at the cap) nor on a card under
/// 15 GB, which keeps the game's steady 60. Sets the launcher's row (F10's
/// file takes it at Play and F10 can change it there) and says what changed.
pub fn fill_unset_cap(
    s: &mut Settings,
    f10: Option<&str>,
    vars: &[(String, String)],
    hz: Option<u32>,
    vram_mb: Option<u64>,
) -> Option<String> {
    if !s.cap_fill.is_empty()
        || f10.is_some_and(crate::holdswitch::is_on)
        || !vram_mb.is_some_and(|mb| mb >= gpu::SERIES_X_FROM_MB)
    {
        return None;
    }
    let outside = |name: &str| std::env::var(name).ok().filter(|v| !v.trim().is_empty());
    let var = |name: &str| {
        vars.iter()
            .rev()
            .find(|(k, v)| k.eq_ignore_ascii_case(name) && !v.trim().is_empty())
            .map(|(_, v)| v.clone())
            .or_else(|| outside(name))
    };
    let from_f10 = |key: &str| f10.and_then(|t| crate::holdswitch::value_of(t, key));
    let generation = var("LARP_FRAME_GENERATION")
        .or((!s.frame_generation.is_empty()).then(|| s.frame_generation.clone()))
        .or(from_f10("frame_generation").map(str::to_owned))
        .unwrap_or_else(|| "off".into());
    let unset = Unset {
        launcher: &s.frame_rate,
        f10: from_f10("frame_rate"),
        fixed: var("LARP_FRAME_RATE").is_some(),
        generation: &generation,
    };
    let cap = cap_for_unset(unset, hz)?;
    s.frame_rate = cap.into();
    s.cap_fill = cap.into();
    Some(format!(
        "No frame-rate cap was set, so the game held its own 60. Now {cap}, from your screen's {} Hz. Graphics > Frame-rate cap changes it.",
        hz.unwrap_or_default()
    ))
}

/// The largest frame-rate cap the launcher offers at or under `hz`, 30 at
/// least.
pub fn cap_at_most(hz: u32) -> &'static str {
    config::FRAME_RATES
        .iter()
        .filter_map(|c| c.0.parse::<u32>().ok().map(|n| (n, c.0)))
        .filter(|&(n, _)| n <= hz)
        .max_by_key(|&(n, _)| n)
        .map_or("30", |(_, v)| v)
}

/// The cap for frame generation at 2x on a display of `hz`: the highest
/// offered whose double does not pass the display (80 on 165 Hz: 160 on
/// screen), so the card makes no frame the display never shows; 60 at
/// least, as a lower rendered rate makes generated frames lag and smear.
pub fn frame_gen_cap(hz: u32) -> &'static str {
    match cap_at_most(hz / 2) {
        low if low.parse::<u32>().is_ok_and(|n| n < 60) => "60",
        cap => cap,
    }
}

/// A setting a profile changes (or shows as changed).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Field {
    Potato,
    Console,
    Resolution,
    Upscaler,
    UpscalerScale,
    FsrVersion,
    FrameGeneration,
    FrameGenerator,
    FrameRate,
    EvenPacing,
    CompileThreads,
    CardTimes,
}

/// Every field, in the order "what changed" lists them.
pub const FIELDS: &[Field] = &[
    Field::Potato,
    Field::Console,
    Field::Resolution,
    Field::Upscaler,
    Field::UpscalerScale,
    Field::FsrVersion,
    Field::FrameGeneration,
    Field::FrameGenerator,
    Field::FrameRate,
    Field::EvenPacing,
    Field::CompileThreads,
    Field::CardTimes,
];

fn on_off(on: bool) -> String {
    if on { "1" } else { "0" }.into()
}

impl Field {
    pub fn name(self) -> &'static str {
        match self {
            Self::Potato => "Potato mode",
            Self::Console => "Console profile",
            Self::Resolution => "Resolution",
            Self::Upscaler => "Upscaler",
            Self::UpscalerScale => "Render size",
            Self::FsrVersion => "FSR version",
            Self::FrameGeneration => "Frame generation",
            Self::FrameGenerator => "Frame generator",
            Self::FrameRate => "Frame-rate cap",
            Self::EvenPacing => "Even frame pacing",
            Self::CompileThreads => "Shader compile threads",
            Self::CardTimes => "Where frame time goes",
        }
    }

    fn choices(self) -> Option<&'static [Choice]> {
        Some(match self {
            Self::Console => config::CONSOLES,
            Self::Resolution => config::RESOLUTIONS,
            Self::Upscaler => config::UPSCALERS,
            Self::UpscalerScale => config::UPSCALER_SCALES,
            Self::FsrVersion => config::FSR_VERSIONS,
            Self::FrameGeneration => config::FRAME_GENERATIONS,
            Self::FrameGenerator => config::FRAME_GENERATORS,
            Self::FrameRate => config::FRAME_RATES,
            Self::CompileThreads => config::COMPILE_THREADS,
            Self::Potato | Self::EvenPacing | Self::CardTimes => return None,
        })
    }

    /// The value as `launcher.ini` keeps it (`1` / `0` for a switch).
    pub fn get(self, s: &Settings) -> String {
        match self {
            Self::Potato => on_off(s.potato),
            Self::Console => s.console.clone(),
            Self::Resolution => s.resolution.clone(),
            Self::Upscaler => s.upscaler.clone(),
            Self::UpscalerScale => s.upscaler_scale.clone(),
            Self::FsrVersion => s.fsr_version.clone(),
            Self::FrameGeneration => s.frame_generation.clone(),
            Self::FrameGenerator => s.frame_generator.clone(),
            Self::FrameRate => s.frame_rate.clone(),
            Self::EvenPacing => on_off(s.even_pacing),
            Self::CompileThreads => s.compile_threads.clone(),
            Self::CardTimes => on_off(s.card_times),
        }
    }

    /// Sets a value the launcher itself offers; any other is refused.
    /// Potato mode is not set here (it goes on and off with its backup,
    /// [`apply`] and [`undo`]).
    fn set(self, s: &mut Settings, v: &str) -> bool {
        match self.choices() {
            Some(choices) if !choices.iter().any(|c| c.0 == v) => return false,
            None if !matches!(v, "0" | "1") => return false,
            _ => {}
        }
        let v = v.to_owned();
        match self {
            Self::Potato => return false,
            Self::Console => s.console = v,
            Self::Resolution => s.resolution = v,
            Self::Upscaler => s.upscaler = v,
            Self::UpscalerScale => s.upscaler_scale = v,
            Self::FsrVersion => s.fsr_version = v,
            Self::FrameGeneration => s.frame_generation = v,
            Self::FrameGenerator => s.frame_generator = v,
            Self::FrameRate => s.frame_rate = v,
            Self::EvenPacing => s.even_pacing = v == "1",
            Self::CompileThreads => s.compile_threads = v,
            Self::CardTimes => s.card_times = v == "1",
        }
        true
    }

    /// The value in words.
    pub fn words(self, v: &str) -> String {
        match self.choices() {
            Some(choices) => config::label(choices, v),
            None => if v == "1" { "On" } else { "Off" }.into(),
        }
    }
}

/// The values `p` sets on `m`, field by field. Potato sets none here (Potato
/// mode lowers what it finds, `crate::potato`); Custom sets none.
pub fn targets(p: Profile, m: &Machine) -> Vec<(Field, &'static str)> {
    let hz = m.hz();
    let (scale, generation, cap, pacing) = match p {
        Profile::MaxQuality => ("native", "off", "60", false),
        Profile::Balanced => (
            if m.big_card() { "quality" } else { "balanced" },
            "off",
            if hz >= 120 { "120" } else { "60" },
            false,
        ),
        Profile::HighFps => ("balanced", "off", cap_at_most(hz), false),
        Profile::Competitive => ("performance", "off", cap_at_most(hz), false),
        // An RX 9070's default keeps the render size its High FPS has: the
        // game's own frames must hold about 60 for generated ones to feel right.
        Profile::FrameGen => (if m.rx9070() { "balanced" } else { "quality" }, "2x", frame_gen_cap(hz), true),
        // 40 divides a 120 or 240 Hz display's frames evenly; 30 the rest.
        Profile::Quiet => ("balanced", "off", if hz.is_multiple_of(40) { "40" } else { "30" }, true),
        Profile::Potato | Profile::Custom => return Vec::new(),
    };
    // A 1440p or 1080p screen: output at its size, rendering the rows the
    // scale rendered at the game's 4K output (`crate::fitscreen`).
    // Series X only (by memory, as `larp setup` picks the console left at
    // Auto): Series S's own output is already 1920x1080 or less.
    let fitted = crate::fitscreen::fits(m.display).filter(|_| m.big_card());
    let scale = match fitted.and_then(|r| r.split_once('x')?.1.parse::<u32>().ok()) {
        Some(h) => crate::fitscreen::scale_at(scale, crate::fitscreen::GAME_DEFAULT_HEIGHT, h),
        None => scale,
    };
    let mut out = Vec::new();
    if let Some(resolution) = fitted {
        out.push((Field::Resolution, resolution));
    }
    out.extend([(Field::Upscaler, m.upscaler()), (Field::UpscalerScale, scale)]);
    if m.fsr4() {
        out.push((Field::FsrVersion, "default"));
    }
    out.push((Field::FrameGeneration, generation));
    if generation != "off" {
        // MVFG on an RX 9070, else automatic: the card's own generator (what
        // really runs shows under the Graphics page's frame generation rows).
        out.push((Field::FrameGenerator, m.generator()));
    }
    out.push((Field::FrameRate, cap));
    out.push((Field::EvenPacing, if pacing { "1" } else { "0" }));
    out
}

/// Whether `s` holds every value `p` sets on `m` (Potato: Potato mode on).
pub fn holds(p: Profile, s: &Settings, m: &Machine) -> bool {
    match p {
        Profile::Custom => false,
        Profile::Potato => s.potato,
        _ => !s.potato && targets(p, m).iter().all(|&(f, v)| f.get(s) == v),
    }
}

/// The profile in force: the one last picked while it still holds; Potato
/// whenever Potato mode is on (however it was turned on); else Custom.
pub fn current(s: &Settings, m: &Machine) -> Profile {
    if s.potato {
        return Profile::Potato;
    }
    match Profile::parse(&s.perf_profile) {
        Some(p) if holds(p, s, m) => p,
        _ => Profile::Custom,
    }
}

/// Every field's value, Potato mode's backup and the profile picked.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Snapshot {
    values: Vec<(Field, String)>,
    potato_backup: String,
    perf_profile: String,
}

impl Snapshot {
    pub fn of(s: &Settings) -> Self {
        Self {
            values: FIELDS.iter().map(|&f| (f, f.get(s))).collect(),
            potato_backup: s.potato_backup.clone(),
            perf_profile: s.perf_profile.clone(),
        }
    }

    fn value(&self, f: Field) -> &str {
        self.values.iter().find(|(g, _)| *g == f).map_or("", |(_, v)| v)
    }
}

/// One line of what a pick changed: the setting, from, to (in words).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Change {
    pub name: &'static str,
    pub from: String,
    pub to: String,
}

/// A pick, kept for its Undo.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Applied {
    pub profile: Profile,
    pub before: Snapshot,
    pub after: Snapshot,
}

impl Applied {
    /// What the pick changed, in the order of [`FIELDS`].
    pub fn changes(&self) -> Vec<Change> {
        FIELDS
            .iter()
            .filter_map(|&f| {
                let (from, to) = (self.before.value(f), self.after.value(f));
                (from != to).then(|| Change { name: f.name(), from: f.words(from), to: f.words(to) })
            })
            .collect()
    }
}

/// Picks `p` on `m`: Potato mode off first when another profile is picked
/// (the player's own values come back, so nothing of it is left half on),
/// then the profile's values. Potato turns Potato mode on, as its own
/// switch does. Custom changes nothing and gives none.
pub fn apply(s: &mut Settings, p: Profile, m: &Machine) -> Option<Applied> {
    if p == Profile::Custom {
        return None;
    }
    let before = Snapshot::of(s);
    if p == Profile::Potato {
        potato::apply(s);
    } else {
        if s.potato {
            potato::undo(s);
        }
        for (f, v) in targets(p, m) {
            f.set(s, v);
        }
    }
    s.perf_profile = p.key().into();
    Some(Applied { profile: p, before, after: Snapshot::of(s) })
}

/// Takes a pick back: each value still as the pick left it goes back to
/// what it was before; one the player changed since keeps their choice.
/// Potato mode goes back with its backup when both are as the pick left
/// them. Returns how many settings were put back.
pub fn undo(s: &mut Settings, a: &Applied) -> usize {
    let mut put = 0;
    let potato_as_left = s.potato == (a.after.value(Field::Potato) == "1") && s.potato_backup == a.after.potato_backup;
    if potato_as_left && a.before.value(Field::Potato) != a.after.value(Field::Potato) {
        s.potato = a.before.value(Field::Potato) == "1";
        s.potato_backup = a.before.potato_backup.clone();
        put += 1;
    }
    for &f in FIELDS {
        if f == Field::Potato {
            continue;
        }
        let (was, left) = (a.before.value(f), a.after.value(f));
        if was != left && f.get(s) == left && f.set(s, was) {
            put += 1;
        }
    }
    if s.perf_profile == a.after.perf_profile {
        s.perf_profile = a.before.perf_profile.clone();
    }
    put
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Nothing anywhere asks for a cap (the launcher leaves it to F10, F10's
    /// file has none, no variable sets one): the game ran its own 60, an
    /// invisible cap, and frame generation showed 120 at most. Such a start
    /// takes the screen's rate over frame generation's multiplier, 120 at
    /// most: the hold and Autopilot aim at the cap, and Recommended's 120.
    #[test]
    fn a_cap_nobody_chose_takes_the_screens_rate() {
        let none = Unset { launcher: "", f10: None, fixed: false, generation: "off" };
        assert_eq!(cap_for_unset(none, Some(165)), Some("120"));
        assert_eq!(cap_for_unset(none, Some(144)), Some("120"));
        assert_eq!(cap_for_unset(none, Some(100)), Some("90"));
        assert_eq!(cap_for_unset(Unset { f10: Some("default"), ..none }, Some(165)), Some("120"));
        // Frame generation: what reaches the screen stays at its rate.
        assert_eq!(cap_for_unset(Unset { generation: "2x", ..none }, Some(165)), Some("80"));
        assert_eq!(cap_for_unset(Unset { generation: "2X", ..none }, Some(240)), Some("120"));
        // At or under 60 the game's own 60 already is the answer.
        assert_eq!(cap_for_unset(Unset { generation: "2x", ..none }, Some(120)), None);
        assert_eq!(cap_for_unset(Unset { generation: "3x", ..none }, Some(165)), None);
        assert_eq!(cap_for_unset(none, Some(60)), None);
        assert_eq!(cap_for_unset(none, None), None);
        // A cap chosen anywhere stays: the launcher, F10's file, a variable.
        assert_eq!(cap_for_unset(Unset { launcher: "60", ..none }, Some(165)), None);
        assert_eq!(cap_for_unset(Unset { launcher: "uncap", ..none }, Some(165)), None);
        assert_eq!(cap_for_unset(Unset { f10: Some("60"), ..none }, Some(165)), None);
        assert_eq!(cap_for_unset(Unset { f10: Some("uncap"), ..none }, Some(165)), None);
        assert_eq!(cap_for_unset(Unset { fixed: true, ..none }, Some(165)), None);
    }

    fn unset_cap() -> Settings {
        Settings { frame_rate: String::new(), frame_generation: String::new(), ..Settings::default() }
    }

    const BIG: Option<u64> = Some(16 * 1024);

    /// The fill reads frame generation where the start takes it from: a
    /// variable of the player's, then the launcher, then F10's file.
    #[test]
    fn the_fill_sets_the_launcher_row_once_and_says_so() {
        let mut s = unset_cap();
        let f10 = "[picture]\nframe_generation = 2x\n";
        let note = fill_unset_cap(&mut s, Some(f10), &[], Some(165), BIG).unwrap();
        assert_eq!(s.frame_rate, "80");
        assert!(note.contains("80") && note.contains("165"), "{note}");
        // Once: F10's "default" chosen after it, or the row cleared, stays.
        s.frame_rate.clear();
        assert_eq!(fill_unset_cap(&mut s, Some("[picture]\nframe_rate = default\n"), &[], Some(165), BIG), None);
        assert_eq!(s.frame_rate, "");
        // The launcher's frame generation over F10's.
        let mut s = Settings { frame_generation: "off".into(), ..unset_cap() };
        fill_unset_cap(&mut s, Some(f10), &[], Some(165), BIG);
        assert_eq!(s.frame_rate, "120");
        // A variable of the player's over both, in any case; a blank one is none.
        let mut s = Settings { frame_generation: "off".into(), ..unset_cap() };
        fill_unset_cap(&mut s, None, &[("larp_frame_generation".into(), "2x".into())], Some(165), BIG);
        assert_eq!(s.frame_rate, "80");
        let mut s = unset_cap();
        fill_unset_cap(&mut s, Some(f10), &[("LARP_FRAME_GENERATION".into(), " ".into())], Some(165), BIG);
        assert_eq!(s.frame_rate, "80");
    }

    #[test]
    fn the_fill_leaves_a_chosen_cap_the_hold_and_smaller_cards_alone() {
        // A variable that sets the cap.
        let mut s = unset_cap();
        assert_eq!(fill_unset_cap(&mut s, None, &[("Larp_Frame_Rate".into(), "60".into())], Some(165), BIG), None);
        // F10's file with a cap.
        assert_eq!(fill_unset_cap(&mut s, Some("[picture]\nframe_rate = 60\n"), &[], Some(165), BIG), None);
        // "Hold my frame rate" aims at the cap: its 60 stays.
        assert_eq!(fill_unset_cap(&mut s, Some("[picture]\nhold_frame_rate = on\n"), &[], Some(165), BIG), None);
        // A card under 15 GB keeps the game's steady 60; an unknown one too.
        assert_eq!(fill_unset_cap(&mut s, None, &[], Some(165), Some(8 * 1024)), None);
        assert_eq!(fill_unset_cap(&mut s, None, &[], Some(165), None), None);
        assert_eq!(s.frame_rate, "");
        assert_eq!(s.cap_fill, "");
    }

    /// On a fitted screen the profile's line names the render size it
    /// sets: High FPS said Balanced and set Ultra quality at 1440p.
    #[test]
    fn the_profile_line_names_the_render_size_it_sets_on_a_fitted_screen() {
        let qhd = Machine { display: Some((2560, 1440)), ..RX_9070_XT };
        let high = about_on(Profile::HighFps, &qhd);
        assert!(high.contains("Ultra quality render size") && !high.contains("Balanced render size"), "{high}");
        assert!(high.contains("2560 x 1440"), "{high}");
        assert!(about_on(Profile::Balanced, &qhd).contains("full render size"));
        assert!(about_on(Profile::FrameGen, &qhd).contains("Ultra quality render size"));
        assert!(about_on(Profile::FrameGen, &Machine { device: 0x744c, ..qhd }).contains("full render size"));
        for p in ALL {
            // Unfitted, the line is as before (but for the generator's name on
            // an RX 9070: `only_an_rx_9070_gets_mvfg_from_a_profile`).
            let other = Machine { device: 0x744c, ..RX_9070_XT };
            assert_eq!(about_on(p, &other), p.about(), "{p:?}");
            let line = about_on(p, &qhd);
            assert!(line.ends_with('.') && !line.contains('%') && !line.contains("fps more"), "{p:?}: {line}");
        }
        // A smaller card is not fitted: as before.
        let small = Machine { display: Some((2560, 1440)), ..RTX_4070 };
        assert_eq!(about_on(Profile::HighFps, &small), Profile::HighFps.about());
    }

    const RX_9070_XT: Machine =
        Machine { vendor: gpu::AMD, device: 0x7550, vram_mb: Some(16_304), refresh_hz: Some(165), wine: false, display: None };
    const RTX_4070: Machine =
        Machine { vendor: gpu::NVIDIA, device: 0x2786, vram_mb: Some(12_282), refresh_hz: Some(144), wine: false, display: None };
    const GTX_1660: Machine =
        Machine { vendor: gpu::NVIDIA, device: 0x2184, vram_mb: Some(6_144), refresh_hz: Some(60), wine: false, display: None };
    const ARC_A770: Machine =
        Machine { vendor: gpu::INTEL, device: 0x56a0, vram_mb: Some(16_032), refresh_hz: Some(60), wine: false, display: None };

    fn mine() -> Settings {
        Settings {
            console: "series-x".into(),
            resolution: "2560x1440".into(),
            frame_rate: "144".into(),
            upscaler: "fsr".into(),
            upscaler_scale: "quality".into(),
            frame_generation: "off".into(),
            compile_threads: "max".into(),
            ..Settings::default()
        }
    }

    fn value(p: Profile, m: &Machine, f: Field) -> Option<&'static str> {
        targets(p, m).into_iter().find(|(g, _)| *g == f).map(|(_, v)| v)
    }

    #[test]
    fn eight_profiles_with_their_own_keys_names_and_lines() {
        assert_eq!(ALL.len(), 8);
        for p in ALL {
            assert_eq!(Profile::parse(p.key()), Some(p));
            assert!(!p.name().is_empty() && p.about().ends_with('.'));
            // No profile promises a frame rate.
            assert!(!p.about().contains("fps more") && !p.about().contains('%'), "{p:?}");
        }
        assert_eq!(Profile::parse("nope"), None);
        let names: std::collections::HashSet<_> = ALL.iter().map(|p| p.name()).collect();
        assert_eq!(names.len(), 8);
    }

    #[test]
    fn every_value_a_profile_sets_is_one_the_launcher_offers() {
        for m in [RX_9070_XT, RTX_4070, GTX_1660, ARC_A770, Machine::default()] {
            for p in ALL {
                for (f, v) in targets(p, &m) {
                    let mut s = Settings::default();
                    assert!(f.set(&mut s, v), "{p:?} {f:?}={v}");
                    assert_eq!(f.get(&s), v);
                }
            }
        }
    }

    #[test]
    fn the_settings_each_profile_sets_on_an_rx_9070_xt_at_165_hz() {
        let m = RX_9070_XT;
        let t = |p| targets(p, &m);
        use Field::*;
        assert_eq!(
            t(Profile::MaxQuality),
            vec![(Upscaler, "fsr"), (UpscalerScale, "native"), (FsrVersion, "default"), (FrameGeneration, "off"), (FrameRate, "60"), (EvenPacing, "0")]
        );
        assert_eq!(
            t(Profile::Balanced),
            vec![(Upscaler, "fsr"), (UpscalerScale, "quality"), (FsrVersion, "default"), (FrameGeneration, "off"), (FrameRate, "120"), (EvenPacing, "0")]
        );
        assert_eq!(
            t(Profile::HighFps),
            vec![(Upscaler, "fsr"), (UpscalerScale, "balanced"), (FsrVersion, "default"), (FrameGeneration, "off"), (FrameRate, "165"), (EvenPacing, "0")]
        );
        assert_eq!(
            t(Profile::Competitive),
            vec![(Upscaler, "fsr"), (UpscalerScale, "performance"), (FsrVersion, "default"), (FrameGeneration, "off"), (FrameRate, "165"), (EvenPacing, "0")]
        );
        assert_eq!(
            t(Profile::FrameGen),
            vec![
                (Upscaler, "fsr"),
                // As its High FPS renders.
                (UpscalerScale, "balanced"),
                (FsrVersion, "default"),
                (FrameGeneration, "2x"),
                (FrameGenerator, "mvfg"),
                // 80 x 2 = 160 on the 165 Hz display, not 165 x 2 = 330.
                (FrameRate, "80"),
                (EvenPacing, "1")
            ]
        );
        assert_eq!(
            t(Profile::Quiet),
            vec![(Upscaler, "fsr"), (UpscalerScale, "balanced"), (FsrVersion, "default"), (FrameGeneration, "off"), (FrameRate, "30"), (EvenPacing, "1")]
        );
        assert!(t(Profile::Potato).is_empty() && t(Profile::Custom).is_empty());
    }

    /// MVFG only on an RX 9070 under Windows: every other card keeps the
    /// automatic generator it had, and the line says which one it is.
    #[test]
    fn only_an_rx_9070_gets_mvfg_from_a_profile() {
        let generator = |m: &Machine| value(Profile::FrameGen, m, Field::FrameGenerator);
        assert_eq!(generator(&RX_9070_XT), Some("mvfg"));
        for other in [
            Machine { wine: true, ..RX_9070_XT },
            Machine { device: 0x7590, ..RX_9070_XT },
            Machine { device: 0x744c, ..RX_9070_XT },
            RTX_4070,
            GTX_1660,
            ARC_A770,
            Machine::default(),
        ] {
            assert_eq!(generator(&other), Some(""), "{other:?}");
            assert!(about_on(Profile::FrameGen, &other).contains(OWN_GENERATOR), "{other:?}");
        }
        for display in [None, Some((2560, 1440))] {
            let line = about_on(Profile::FrameGen, &Machine { display, ..RX_9070_XT });
            assert!(line.contains("from MVFG") && !line.contains(OWN_GENERATOR), "{line}");
            assert!(!line.contains(" Quality render size"), "{line}");
        }
    }

    /// On a 2560x1440 or 1920x1080 screen every profile outputs at the
    /// screen's size, with the render size that keeps the rows its 4K
    /// output rendered; other screens keep the game's output.
    #[test]
    fn on_a_2k_or_1080p_screen_the_profiles_output_at_its_size() {
        let qhd = Machine { display: Some((2560, 1440)), ..RX_9070_XT };
        for (p, scale) in [
            (Profile::MaxQuality, "native"),
            (Profile::Balanced, "native"),
            (Profile::HighFps, "ultra quality"),
            (Profile::Competitive, "ultra quality"),
            (Profile::FrameGen, "ultra quality"),
            (Profile::Quiet, "ultra quality"),
        ] {
            assert_eq!(value(p, &qhd, Field::Resolution), Some("2560x1440"), "{p:?}");
            assert_eq!(value(p, &qhd, Field::UpscalerScale), Some(scale), "{p:?}");
        }
        // Smooth frame gen on another big card: as it was.
        let xtx = Machine { device: 0x744c, ..qhd };
        assert_eq!(value(Profile::FrameGen, &xtx, Field::UpscalerScale), Some("native"));
        let fhd = Machine { display: Some((1920, 1080)), ..ARC_A770 };
        assert_eq!(value(Profile::HighFps, &fhd, Field::Resolution), Some("1920x1080"));
        assert_eq!(value(Profile::Competitive, &fhd, Field::UpscalerScale), Some("native"));
        // A 12 GB card runs as Series S: never fitted, never native at 1080p.
        let small = Machine { display: Some((1920, 1080)), ..RTX_4070 };
        assert_eq!(value(Profile::Competitive, &small, Field::Resolution), None);
        assert_eq!(value(Profile::Competitive, &small, Field::UpscalerScale), Some("performance"));
        for other in [None, Some((3840, 2160)), Some((3440, 1440))] {
            let m = Machine { display: other, ..RX_9070_XT };
            assert_eq!(value(Profile::HighFps, &m, Field::Resolution), None, "{other:?}");
            assert_eq!(value(Profile::HighFps, &m, Field::UpscalerScale), Some("balanced"), "{other:?}");
        }
        // A profile applied on the 2K screen still holds.
        let mut s = Settings::default();
        apply(&mut s, Profile::HighFps, &qhd);
        assert_eq!(current(&s, &qhd), Profile::HighFps);
        assert_eq!((s.resolution.as_str(), s.upscaler_scale.as_str()), ("2560x1440", "ultra quality"));
    }

    #[test]
    fn the_upscaler_follows_the_card() {
        assert_eq!(value(Profile::Balanced, &RTX_4070, Field::Upscaler), Some("dlss"));
        assert_eq!(value(Profile::Balanced, &GTX_1660, Field::Upscaler), Some("fsr"));
        assert_eq!(value(Profile::Balanced, &ARC_A770, Field::Upscaler), Some("fsr"));
        assert_eq!(value(Profile::Balanced, &Machine::default(), Field::Upscaler), Some("fsr"));
        // FSR 4 only on an RX 9000 under Windows; elsewhere the version stays as it is.
        assert_eq!(value(Profile::Balanced, &RX_9070_XT, Field::FsrVersion), Some("default"));
        let wine = Machine { wine: true, ..RX_9070_XT };
        assert_eq!(value(Profile::Balanced, &wine, Field::FsrVersion), None);
        let rdna3 = Machine { device: 0x744c, ..RX_9070_XT };
        assert_eq!(value(Profile::Balanced, &rdna3, Field::FsrVersion), None);
        assert_eq!(value(Profile::Balanced, &RTX_4070, Field::FsrVersion), None);
    }

    #[test]
    fn rtx_cards_by_device_id() {
        for (id, rtx) in [
            (0x2684, true),  // RTX 4090
            (0x2786, true),  // RTX 4070
            (0x2504, true),  // RTX 3060
            (0x2b85, true),  // RTX 5090
            (0x1f08, true),  // RTX 2060
            (0x1e87, true),  // RTX 2080
            (0x2184, false), // GTX 1660
            (0x21c4, false), // GTX 1660 Super
            (0x1f82, false), // GTX 1650
            (0x1b80, false), // GTX 1080
            (0x1c03, false), // GTX 1060
        ] {
            assert_eq!(nvidia_rtx(id), rtx, "{id:#x}");
        }
    }

    #[test]
    fn caps_fit_the_display() {
        for (hz, cap) in [(60, "60"), (75, "70"), (100, "90"), (120, "120"), (144, "144"), (165, "165"), (170, "165"), (240, "240"), (360, "240"), (50, "40"), (24, "30")] {
            assert_eq!(cap_at_most(hz), cap, "{hz}");
        }
        // Frame generation at 2x: the highest cap whose double fits, 60 at least.
        for (hz, cap) in [(165, "80"), (144, "70"), (120, "60"), (240, "120"), (360, "165"), (170, "80"), (100, "60"), (60, "60"), (30, "60")] {
            assert_eq!(frame_gen_cap(hz), cap, "{hz}");
            let on_screen = cap.parse::<u32>().unwrap() * 2;
            assert!(hz < 120 || on_screen <= hz, "{hz}: {on_screen}");
        }
        let at = |hz| Machine { refresh_hz: hz, ..RX_9070_XT };
        assert_eq!(value(Profile::FrameGen, &at(Some(144)), Field::FrameRate), Some("70"));
        assert_eq!(value(Profile::FrameGen, &at(None), Field::FrameRate), Some("60"));
        assert_eq!(value(Profile::HighFps, &at(None), Field::FrameRate), Some("60"));
        assert_eq!(value(Profile::Balanced, &at(Some(144)), Field::FrameRate), Some("120"));
        assert_eq!(value(Profile::Balanced, &at(Some(75)), Field::FrameRate), Some("60"));
        assert_eq!(value(Profile::Quiet, &at(Some(120)), Field::FrameRate), Some("40"));
        assert_eq!(value(Profile::Quiet, &at(Some(240)), Field::FrameRate), Some("40"));
        assert_eq!(value(Profile::Quiet, &at(Some(144)), Field::FrameRate), Some("30"));
        assert_eq!(value(Profile::Quiet, &at(Some(60)), Field::FrameRate), Some("30"));
        // Balanced's render size by the card's memory, as the Recommended button.
        assert_eq!(value(Profile::Balanced, &RTX_4070, Field::UpscalerScale), Some("balanced"));
    }

    #[test]
    fn an_installed_players_settings_show_custom_and_are_not_changed() {
        let s = mine();
        let before = s.clone();
        assert_eq!(current(&s, &RX_9070_XT), Profile::Custom);
        assert_eq!(current(&Settings::default(), &RX_9070_XT), Profile::Custom);
        assert_eq!(s, before);
    }

    #[test]
    fn a_pick_shows_what_changed_and_holds_until_one_setting_changes() {
        let m = RX_9070_XT;
        let mut s = mine();
        let a = apply(&mut s, Profile::HighFps, &m).unwrap();
        assert_eq!(current(&s, &m), Profile::HighFps);
        assert_eq!(s.perf_profile, "high-fps");
        let changes = a.changes();
        let names: Vec<_> = changes.iter().map(|c| c.name).collect();
        assert_eq!(names, ["Render size", "FSR version", "Frame-rate cap"]);
        assert_eq!(changes[0], Change { name: "Render size", from: "Quality".into(), to: "Balanced".into() });
        assert_eq!(changes[2].to, "165 fps");
        // Anything else the player had stays.
        assert_eq!((s.console.as_str(), s.resolution.as_str(), s.compile_threads.as_str()), ("series-x", "2560x1440", "max"));
        // One setting changed: Custom, and the values stay the player's.
        s.frame_rate = "120".into();
        assert_eq!(current(&s, &m), Profile::Custom);
        assert_eq!(s.upscaler_scale, "balanced");
        // Back as the profile set it: the profile shows again.
        s.frame_rate = "165".into();
        assert_eq!(current(&s, &m), Profile::HighFps);
        // Another display: the profile's cap no longer holds.
        assert_eq!(current(&s, &Machine { refresh_hz: Some(60), ..m }), Profile::Custom);
    }

    #[test]
    fn undo_puts_back_exactly_what_the_pick_changed() {
        let m = RTX_4070;
        let mut s = mine();
        let before = s.clone();
        let a = apply(&mut s, Profile::FrameGen, &m).unwrap();
        assert_eq!((s.upscaler.as_str(), s.frame_generation.as_str(), s.even_pacing), ("dlss", "2x", true));
        let n = undo(&mut s, &a);
        assert_eq!(n, a.changes().len());
        assert_eq!(s, before);
        assert_eq!(current(&s, &m), Profile::Custom);
    }

    #[test]
    fn undo_keeps_a_setting_changed_since() {
        let m = RX_9070_XT;
        let mut s = mine();
        let a = apply(&mut s, Profile::Competitive, &m).unwrap();
        s.frame_rate = "60".into();
        undo(&mut s, &a);
        assert_eq!(s.frame_rate, "60");
        assert_eq!(s.upscaler_scale, "quality");
        assert!(s.perf_profile.is_empty());
    }

    #[test]
    fn potato_goes_on_with_its_backup_and_comes_off_for_another_profile() {
        let m = GTX_1660;
        let mut s = mine();
        let before = s.clone();
        let a = apply(&mut s, Profile::Potato, &m).unwrap();
        assert!(s.potato && !s.potato_backup.is_empty());
        assert_eq!(current(&s, &m), Profile::Potato);
        assert_eq!(a.changes()[0], Change { name: "Potato mode", from: "Off".into(), to: "On".into() });
        assert!(a.changes().iter().any(|c| c.name == "Resolution"));
        // Another profile: potato's values come back first, then the profile's.
        let b = apply(&mut s, Profile::Balanced, &m).unwrap();
        assert!(!s.potato && s.potato_backup.is_empty());
        assert_eq!(s.resolution, "2560x1440");
        assert_eq!(s.console, "series-x");
        assert_eq!(current(&s, &m), Profile::Balanced);
        // Its Undo turns potato back on as it was.
        undo(&mut s, &b);
        assert!(s.potato);
        assert_eq!(current(&s, &m), Profile::Potato);
        undo(&mut s, &a);
        assert_eq!(s, before);
    }

    #[test]
    fn potato_turned_on_by_its_own_switch_shows_as_potato() {
        let mut s = mine();
        potato::apply(&mut s);
        assert_eq!(current(&s, &RX_9070_XT), Profile::Potato);
        // Potato on leaves no other profile in force.
        s.perf_profile = "high-fps".into();
        assert!(!holds(Profile::HighFps, &s, &RX_9070_XT));
    }

    #[test]
    fn custom_changes_nothing() {
        let mut s = mine();
        assert_eq!(apply(&mut s, Profile::Custom, &RX_9070_XT), None);
        assert_eq!(s, mine());
    }

    #[test]
    fn picking_the_profile_in_force_again_changes_nothing() {
        let m = RX_9070_XT;
        let mut s = mine();
        apply(&mut s, Profile::Balanced, &m).unwrap();
        let again = apply(&mut s, Profile::Balanced, &m).unwrap();
        assert!(again.changes().is_empty());
    }
}
