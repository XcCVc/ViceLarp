//! Guidance on the options: for each one a sign (Highly recommended,
//! Recommended, Depends, Optional, Not important) worked out for this PC
//! from what the launcher knows, why, and what the option does and costs.
//! Guidance only: nothing here changes a setting. No frame rate is named
//! unless it is the player's own, from a run kept on the Runs page.

use crate::runs::Run;

/// How much an option matters on this PC.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sign {
    HighlyRecommended,
    Recommended,
    Depends,
    Optional,
    NotImportant,
}

impl Sign {
    pub fn label(self) -> &'static str {
        match self {
            Sign::HighlyRecommended => "Highly recommended",
            Sign::Recommended => "Recommended",
            Sign::Depends => "Depends",
            Sign::Optional => "Optional",
            Sign::NotImportant => "Not important",
        }
    }

    /// Shown by the "recommended for this PC" filter.
    pub fn recommended(self) -> bool {
        matches!(self, Sign::HighlyRecommended | Sign::Recommended)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Vendor {
    Amd,
    Nvidia,
    Intel,
    #[default]
    Unknown,
}

/// What the launcher knows of this PC and its runs.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Pc {
    pub vendor: Vendor,
    /// An RX 9000 (RDNA 4): FSR 4 runs on it.
    pub rdna4: bool,
    /// The card's own memory in MB (0: no card found).
    pub vram_mb: u64,
    pub refresh_hz: Option<u32>,
    /// AMD's FSR files are in place (none: the Ready check has not said).
    pub fsr_runtime: Option<bool>,
    /// The last kept run's average of the game's own frames, unless its
    /// lows were mostly compiling.
    pub last_average: Option<f64>,
}

/// The options with guidance, by the name their row shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Opt {
    Potato,
    Window,
    Resolution,
    Hdr,
    MotionBlur,
    NoTearing,
    FrameCap,
    EvenPacing,
    HoldFrameRate,
    FrameTimeLog,
    CardTimes,
    Upscaler,
    RenderSize,
    FrameGeneration,
    FrameGenerator,
    FsrVersion,
    FsrFgVersion,
    AmdPacing,
    FgAsync,
    CompileThreads,
    SkipIntro,
    OldCard,
    Console,
    PrepBeforePlay,
    PrepLowPriority,
    PrepWhenAway,
    PowerPlan,
    DefenderExclusion,
    NvidiaHeap,
    Minimize,
}

/// Every option and its row's name (`ui::widgets::setting` finds its sign
/// by it).
pub const OPTIONS: &[(Opt, &str)] = &[
    (Opt::Potato, "Potato mode"),
    (Opt::Window, "Window"),
    (Opt::Resolution, "Resolution"),
    (Opt::Hdr, "HDR10"),
    (Opt::MotionBlur, "Motion blur"),
    (Opt::NoTearing, "No tearing"),
    (Opt::FrameCap, "Frame-rate cap"),
    (Opt::EvenPacing, "Even frame pacing"),
    (Opt::HoldFrameRate, "Hold my frame rate"),
    (Opt::FrameTimeLog, "Frame-time log"),
    (Opt::CardTimes, "Where frame time goes (one run)"),
    (Opt::Upscaler, "Upscaler"),
    (Opt::RenderSize, "Render size"),
    (Opt::FrameGeneration, "Frame generation"),
    (Opt::FrameGenerator, "Frame generator"),
    (Opt::FsrVersion, "FSR version"),
    (Opt::FsrFgVersion, "FSR frame generation version"),
    (Opt::AmdPacing, "AMD frame pacing"),
    (Opt::FgAsync, "Frame generation on async compute"),
    (Opt::CompileThreads, "Shader compile threads"),
    (Opt::SkipIntro, "Skip the intro movie"),
    (Opt::OldCard, crate::cardcheck::OPTION),
    (Opt::Console, "Console profile"),
    (Opt::PrepBeforePlay, "Prepare automatically before Play"),
    (Opt::PrepLowPriority, "Low priority"),
    (Opt::PrepWhenAway, "Prepare after a driver update while I'm away"),
    (Opt::PowerPlan, "Power plan"),
    (Opt::DefenderExclusion, "Windows Defender exclusion"),
    (Opt::NvidiaHeap, "NVIDIA shader heap"),
    (Opt::Minimize, "Minimize while playing"),
];

/// The drawn example an option's panel shows (`ui::diagram`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Picture {
    /// A coarse grid of pixels resolving into a fine one.
    Upscale,
    /// The game's frames with generated ones between, and the frame held back.
    Generated,
    /// An uneven frame-time trace settling under a cap.
    Capped,
    /// Frames spaced unevenly, then evenly.
    Paced,
    /// Hitch spikes in a trace, flattened.
    Hitches,
    /// A torn frame beside a whole one.
    Tear,
    /// Brightness cut off at white, and carried on past it.
    Hdr,
    /// A window growing to the whole screen.
    Window,
    /// Output sizes, one inside another.
    Sizes,
    /// A trace written down line by line.
    Log,
    /// Work on one thread, and on several.
    Threads,
    /// The game's share of the processor beside another job's.
    Share,
    /// Memory in use against the card's own.
    Memory,
    /// The frame's time, cut into kinds of work.
    Slices,
}

/// What a panel says about an option on this PC.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Advice {
    pub sign: Sign,
    /// Why this sign, on this PC.
    pub why: String,
    /// What it does and what it costs.
    pub what: &'static str,
    pub picture: Picture,
}

const GB: u64 = 1024;

fn fps(v: f64) -> String {
    format!("{v:.0} fps")
}

/// The sign for `opt` on `pc`, with its reason. Where the launcher has no
/// evidence, the answer is Depends, and on what.
pub fn advice(opt: Opt, pc: &Pc) -> Advice {
    use Sign::*;
    let hz = pc.refresh_hz;
    let gb = (pc.vram_mb + 512) / GB;
    let amd = pc.vendor == Vendor::Amd;
    let (sign, why, what, picture): (Sign, String, &'static str, Picture) = match opt {
        Opt::Potato => {
            let what = "Lowers the render size and detail together so a small card stays smooth. Costs sharpness; your own values come back when you turn it off.";
            if pc.vram_mb == 0 {
                (Depends, "On the card's memory, which was not found: it is made for 6 GB or less.".into(), what, Picture::Memory)
            } else if pc.vram_mb <= 6 * GB + 512 {
                (Recommended, format!("Made for cards like yours ({gb} GB of its own memory)."), what, Picture::Memory)
            } else {
                (NotImportant, format!("Made for cards with 6 GB or less; yours has {gb} GB."), what, Picture::Memory)
            }
        }
        Opt::Window => (
            Recommended,
            "Borderless is the safe pick: Alt+Tab and Alt+Enter switch at once.".into(),
            "How the game takes the screen. Borderless fills it without owning it, so switching to another window is instant.",
            Picture::Window,
        ),
        Opt::Resolution => (
            Depends,
            "On your display: its own size is sharpest. Go lower only when the upscaler's lowest render size is still too slow.".into(),
            "The size of the picture sent to the display. The upscaler renders below it and scales up to it; a bigger output costs frames.",
            Picture::Sizes,
        ),
        Opt::Hdr => (
            Depends,
            "On your display: it helps only with an HDR display and Windows HDR turned on, which the launcher cannot see.".into(),
            "Sends brightness past ordinary white to an HDR display. No cost in frames; on a display without HDR the picture looks washed out.",
            Picture::Hdr,
        ),
        Opt::MotionBlur => (
            NotImportant,
            "A matter of taste. Off keeps the picture sharp while you turn; frame generation smears a blurred picture further.".into(),
            "The game's own blur on what moves. Made to hide a low frame rate, and there is less to hide the higher yours is.",
            Picture::Generated,
        ),
        Opt::NoTearing => (
            Depends,
            "On your display: leave it off with FreeSync or G-Sync; turn it on if you see a tear band.".into(),
            "Shows only whole frames, so no frame is cut across. It can add a little delay, and works against variable refresh rate.",
            Picture::Tear,
        ),
        Opt::FrameCap => {
            let what = "Stops the game drawing faster than the cap: steadier frame times, a cooler and quieter card. The game was made for 60, so go back to 60 if physics or animation act up.";
            match hz {
                Some(hz) if hz >= 120 => (
                    Recommended,
                    format!("Your display runs at {hz} Hz: a cap at or a little under it keeps frame times even."),
                    what,
                    Picture::Capped,
                ),
                Some(hz) => (Recommended, format!("Your display runs at {hz} Hz: frames past that are never shown."), what, Picture::Capped),
                None => (Recommended, "Match it to your display's refresh rate; frames past that are never shown.".into(), what, Picture::Capped),
            }
        }
        Opt::EvenPacing => (
            Depends,
            "On frame generation: it only matters with it on, and then only if generated frames feel uneven.".into(),
            "Spaces the frames evenly on their way to the display. Costs a little latency.",
            Picture::Paced,
        ),
        Opt::HoldFrameRate => (
            Optional,
            "Experimental, and not yet measured on any card: try it if the frame rate dips under your cap.".into(),
            "When frames come slower than the cap, a few in-game detail options step down, and back up when there is room; never above your own.",
            Picture::Capped,
        ),
        Opt::FrameTimeLog => (
            NotImportant,
            "Only for making graphs: the run's average and lows show on the Play page either way.".into(),
            "Writes every frame's time to logs\\frametimes.csv. A small file write while you play; nothing changes in the picture.",
            Picture::Log,
        ),
        Opt::CardTimes => (
            Optional,
            "A diagnostic for one run, for finding stutter; it turns itself off when the game closes.".into(),
            "Logs the card's time by kind of work for the next run. Costs a few frames a second while it is on, so that run's figures are not for comparing.",
            Picture::Slices,
        ),
        Opt::Upscaler => {
            let what = "Draws the game at a smaller size and rebuilds the full picture from it: more frames for a little softness. Frame generation needs one.";
            match pc.vendor {
                Vendor::Amd if pc.rdna4 && pc.fsr_runtime == Some(false) => (
                    HighlyRecommended,
                    "FSR 4 runs on your RX 9000, but AMD's FSR files are missing: get them in the Ready check (Play page).".into(),
                    what,
                    Picture::Upscale,
                ),
                Vendor::Amd if pc.rdna4 => (
                    HighlyRecommended,
                    "AMD FSR: your RX 9000 runs FSR 4, AMD's machine-learning upscaler.".into(),
                    what,
                    Picture::Upscale,
                ),
                Vendor::Amd => (Recommended, "AMD FSR is the fit for your Radeon.".into(), what, Picture::Upscale),
                Vendor::Nvidia => (Recommended, "DLSS on an RTX card; FSR on any other NVIDIA card.".into(), what, Picture::Upscale),
                Vendor::Intel => (Recommended, "FSR runs on Intel graphics; DLSS does not.".into(), what, Picture::Upscale),
                Vendor::Unknown => (Depends, "On your card, which was not found: FSR runs on every card, DLSS needs NVIDIA RTX.".into(), what, Picture::Upscale),
            }
        }
        Opt::RenderSize => {
            let what = "How much smaller than the output the game is drawn. Lower is faster and softer; Native draws full size and only smooths edges.";
            let start = if pc.vram_mb >= 15 * GB { "Quality" } else { "Balanced" };
            let why = match pc.last_average {
                Some(avg) => format!("On the frame rate you want: start at {start}, and go lower only if it is short. Your last run averaged {}.", fps(avg)),
                None => format!("On the frame rate you want: start at {start}, and go lower only if it is short."),
            };
            (Depends, why, what, Picture::Upscale)
        }
        Opt::FrameGeneration => {
            let what = "Shows made-up frames between the game's own, for smoother motion. It does not make the game answer faster: it holds a frame back, which adds delay.";
            let why = match pc.last_average {
                Some(avg) if avg >= 55.0 => format!("Your last run averaged {} of the game's own frames: enough for it to feel right.", fps(avg)),
                Some(avg) if avg < 50.0 => format!("Your last run averaged {} of the game's own frames: below about 50 it adds delay you can feel. Lower the render size first.", fps(avg)),
                Some(avg) => format!("Your last run averaged {} of the game's own frames, right at the edge: it is good from about 50 to 60 up.", fps(avg)),
                None => "Good once the game itself holds about 50 to 60 fps; below that it adds delay. No run is kept yet to tell.".into(),
            };
            (Depends, why, what, Picture::Generated)
        }
        Opt::FrameGenerator => (
            Recommended,
            if pc.rdna4 {
                "MVFG is what Smooth frame gen picks on an RX 9070: ViceLarp's own, 2x to 6x. Automatic picks FSR, which makes 2x.".into()
            } else {
                "Automatic picks your card's own. MVFG is for 3x to 6x; FSR makes 2x.".into()
            },
            "Which program makes the generated frames. They differ in how many they make and on which cards they run.",
            Picture::Generated,
        ),
        Opt::FsrVersion => {
            let what = "Which FSR upscaler runs. FSR 4 is sharper in motion and takes a little more of each frame than FSR 3.1.";
            if pc.rdna4 {
                (Recommended, "Newest: FSR 4 on your RX 9000.".into(), what, Picture::Upscale)
            } else if amd {
                (Optional, "Newest takes what AMD's runtime offers your card; FSR 3.1 takes less of each frame.".into(), what, Picture::Upscale)
            } else {
                (NotImportant, "An AMD card's switch, kept here so a choice made with a Radeon in can be put back.".into(), what, Picture::Upscale)
            }
        }
        Opt::FsrFgVersion => {
            let what = "Which FSR frame generation runs: FSR 4's machine-learning one (RX 9000, Windows 11) or FSR 3.1's.";
            if pc.rdna4 {
                (Depends, "On how it looks to you: Newest is FSR 4's; FSR 3.1 is the fallback if it stutters or flickers.".into(), what, Picture::Generated)
            } else {
                (NotImportant, "FSR 4's frame generation needs an RX 9000; your card runs FSR 3.1 either way.".into(), what, Picture::Generated)
            }
        }
        Opt::AmdPacing => (
            Optional,
            "Off until seen working on players' cards: try it if generated frames feel uneven.".into(),
            "Lets AMD's driver space the generated frames (RX 9000, Adrenalin 26.10.1 or later).",
            Picture::Paced,
        ),
        Opt::FgAsync => (
            Optional,
            "Off until seen working on players' cards: try it with FSR frame generation at 2x.".into(),
            "Makes the generated frames on a compute queue of its own, beside the game's drawing.",
            Picture::Threads,
        ),
        Opt::CompileThreads => (
            Recommended,
            "High finishes the first start sooner; lower it only if the PC must stay free for something else meanwhile.".into(),
            "How many processor threads compile shaders at the first start. More is sooner done, with the PC busier until then; no effect once they are compiled.",
            Picture::Threads,
        ),
        Opt::SkipIntro => (
            NotImportant,
            "Saves a few seconds at each start; nothing changes in game.".into(),
            "Goes straight to the title screen.",
            Picture::Window,
        ),
        Opt::OldCard => {
            let what = "Starts the game on a card with no ray tracing or no mesh shaders, where it stops by itself (exit 78). For: GTX 1650, RX 500, RX 5000, Vega. Not needed: GTX 1660, RTX 20 or RX 6000 and newer. Dark places stay too dark, see-through clothes may flicker, and it may be slow, freeze or crash.";
            if pc.rdna4 {
                (NotImportant, "Your RX 9000 has all of it: this changes nothing on it.".into(), what, Picture::Slices)
            } else {
                (Depends, "On the card: only one with no ray tracing or no mesh shaders needs it.".into(), what, Picture::Slices)
            }
        }
        Opt::Console => {
            let what = "Which console the game believes it runs on: Series X draws more and needs more card memory than Series S.";
            if pc.vram_mb == 0 {
                (Depends, "On the card's memory, which was not found: Series X from 15 GB up.".into(), what, Picture::Memory)
            } else {
                let pick = if pc.vram_mb >= 15 * GB { "Series X" } else { "Series S" };
                (Recommended, format!("Leave it to the card: with {gb} GB it picks {pick}."), what, Picture::Memory)
            }
        }
        Opt::PrepBeforePlay => (
            Recommended,
            "After each driver or ViceLarp update the shaders are made before the game starts, not as hitches while you play.".into(),
            "Checks the shaders at Play and prepares them first when they need it. Costs a wait before those starts; Skip this time starts at once.",
            Picture::Hitches,
        ),
        Opt::PrepLowPriority => (
            Optional,
            "Only for when you use the PC while it prepares: the prep then takes longer.".into(),
            "Preparing shaders leaves the processor to whatever else you are doing.",
            Picture::Share,
        ),
        Opt::PrepWhenAway => (
            Recommended,
            "A new driver's shaders are ready when you come back, with nothing to wait for at Play.".into(),
            "Prepares the shaders by itself when the PC has been left alone. Never while the game runs.",
            Picture::Hitches,
        ),
        Opt::PowerPlan => (
            Depends,
            "On your processor: a Ryzen X3D with two dies needs Balanced. The Windows check (\"Show advanced options\") says which fits yours.".into(),
            "The Windows power plan while the game runs; your own is put back after.",
            Picture::Share,
        ),
        Opt::DefenderExclusion => (
            Optional,
            "It can shorten the first start's compiling; not measured here.".into(),
            "Asks Windows Defender not to scan the pipeline cache folder as files are written to it. Needs Administrator once.",
            Picture::Share,
        ),
        Opt::NvidiaHeap => {
            let what = "A one-time fix for NVIDIA's driver that prevents 0x887A0005 device-lost crashes.";
            if pc.vendor == Vendor::Nvidia {
                (HighlyRecommended, "Your card is an NVIDIA one: run it once.".into(), what, Picture::Memory)
            } else {
                (NotImportant, "For NVIDIA cards only; yours is not one.".into(), what, Picture::Memory)
            }
        }
        Opt::Minimize => (
            NotImportant,
            "A matter of taste: the launcher draws nothing while the game runs either way.".into(),
            "Puts the launcher's window away when the game starts and brings it back when it ends.",
            Picture::Window,
        ),
    };
    Advice { sign, why, what, picture }
}

/// The run switch an option is kept under (`runs::SWITCHES`), for the
/// player's own before and after.
pub fn switch_key(opt: Opt) -> Option<&'static str> {
    Some(match opt {
        Opt::FrameCap => "frame_rate",
        Opt::Resolution => "resolution",
        Opt::Console => "console",
        Opt::Upscaler => "upscaler",
        Opt::RenderSize => "upscaler_scale",
        Opt::FrameGeneration => "frame_generation",
        Opt::FrameGenerator => "frame_generator",
        Opt::EvenPacing => "even_pacing",
        Opt::MotionBlur => "motion_blur",
        Opt::HoldFrameRate => "hold_frame_rate",
        Opt::FsrVersion => "fsr_version",
        Opt::FsrFgVersion => "fsr_fg_version",
        Opt::AmdPacing => "fsr_fg_swap_chain",
        Opt::FgAsync => "fg_async",
        _ => return None,
    })
}

/// The player's own before and after for `key`: the newest two kept runs
/// that differ in that switch and in no other, neither of them a run whose
/// lows were compiling or a timing run. `(value, average fps)` of the
/// earlier and the later.
pub fn own_runs(runs: &[Run], key: &str) -> Option<((String, f64), (String, f64))> {
    let fair = |r: &Run| !r.switches.is_empty() && !r.compile_run() && !r.timing_run();
    for (i, later) in runs.iter().enumerate().rev() {
        if !fair(later) {
            continue;
        }
        for earlier in runs[..i].iter().rev().filter(|r| fair(r)) {
            let (Some(a), Some(b)) = (earlier.switch(key), later.switch(key)) else {
                continue;
            };
            let others_same = earlier.switches.len() == later.switches.len()
                && earlier.switches.iter().all(|(k, v)| k == key || later.switch(k) == Some(v.as_str()));
            if a != b && others_same {
                return Some(((a.to_owned(), earlier.report.average_fps), (b.to_owned(), later.report.average_fps)));
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The preview's stand-in and the player's card: an RX 9070 XT, 16 GB,
    /// on a 165 Hz display, AMD's FSR files in place.
    fn rx9070xt() -> Pc {
        Pc {
            vendor: Vendor::Amd,
            rdna4: true,
            vram_mb: 16_304,
            refresh_hz: Some(165),
            fsr_runtime: Some(true),
            last_average: None,
        }
    }

    fn sign(opt: Opt, pc: &Pc) -> Sign {
        advice(opt, pc).sign
    }

    #[test]
    fn the_rx_9070_xt_gets_these_signs() {
        use Sign::*;
        let pc = rx9070xt();
        let want = [
            (Opt::Potato, NotImportant),
            (Opt::Window, Recommended),
            (Opt::Resolution, Depends),
            (Opt::Hdr, Depends),
            (Opt::MotionBlur, NotImportant),
            (Opt::NoTearing, Depends),
            (Opt::FrameCap, Recommended),
            (Opt::EvenPacing, Depends),
            (Opt::HoldFrameRate, Optional),
            (Opt::FrameTimeLog, NotImportant),
            (Opt::CardTimes, Optional),
            (Opt::Upscaler, HighlyRecommended),
            (Opt::RenderSize, Depends),
            (Opt::FrameGeneration, Depends),
            (Opt::FrameGenerator, Recommended),
            (Opt::FsrVersion, Recommended),
            (Opt::FsrFgVersion, Depends),
            (Opt::AmdPacing, Optional),
            (Opt::FgAsync, Optional),
            (Opt::CompileThreads, Recommended),
            (Opt::SkipIntro, NotImportant),
            (Opt::OldCard, NotImportant),
            (Opt::Console, Recommended),
            (Opt::PrepBeforePlay, Recommended),
            (Opt::PrepLowPriority, Optional),
            (Opt::PrepWhenAway, Recommended),
            (Opt::PowerPlan, Depends),
            (Opt::DefenderExclusion, Optional),
            (Opt::NvidiaHeap, NotImportant),
            (Opt::Minimize, NotImportant),
        ];
        assert_eq!(want.len(), OPTIONS.len(), "every option has a sign here");
        for (opt, s) in want {
            assert_eq!(sign(opt, &pc), s, "{opt:?}");
        }
        assert!(advice(Opt::Upscaler, &pc).why.contains("FSR 4"));
        assert!(advice(Opt::FrameCap, &pc).why.contains("165 Hz"));
        assert!(advice(Opt::Console, &pc).why.contains("16 GB") && advice(Opt::Console, &pc).why.contains("Series X"));
    }

    #[test]
    fn every_option_has_a_name_a_reason_and_what_it_costs() {
        let pcs = [rx9070xt(), Pc::default(), Pc { vendor: Vendor::Nvidia, vram_mb: 8_192, ..Pc::default() }];
        let mut names = std::collections::HashSet::new();
        for (opt, name) in OPTIONS {
            assert!(names.insert(*name), "{name} twice");
            for pc in &pcs {
                let a = advice(*opt, pc);
                assert!(a.why.len() > 20 && a.why.ends_with('.'), "{opt:?}: {}", a.why);
                assert!(a.what.len() > 20 && a.what.ends_with('.'), "{opt:?}: {}", a.what);
            }
        }
    }

    #[test]
    fn no_frame_rate_is_named_that_is_not_the_players_own() {
        // Without a kept run, no reason holds a figure followed by "fps"
        // but the two thresholds the frame generation line explains.
        let pc = rx9070xt();
        for (opt, _) in OPTIONS {
            let a = advice(*opt, &pc);
            for text in [a.why.as_str(), a.what] {
                let named = text.split(" fps").count() - 1;
                let allowed = usize::from(*opt == Opt::FrameGeneration && text.contains("about 50 to 60 fps"));
                assert!(named <= allowed, "{opt:?}: {text}");
                assert!(!text.contains('%'), "{opt:?}: {text}");
            }
        }
        // With one, it is that run's figure, as kept.
        let ran = Pc { last_average: Some(72.4), ..rx9070xt() };
        assert!(advice(Opt::FrameGeneration, &ran).why.contains("Your last run averaged 72 fps"));
        assert!(advice(Opt::RenderSize, &ran).why.contains("Your last run averaged 72 fps"));
    }

    #[test]
    fn frame_generation_depends_and_says_on_what_the_last_run_shows() {
        let why = |avg: Option<f64>| advice(Opt::FrameGeneration, &Pc { last_average: avg, ..rx9070xt() });
        for avg in [None, Some(30.0), Some(52.0), Some(90.0)] {
            assert_eq!(why(avg).sign, Sign::Depends);
        }
        assert!(why(None).why.contains("about 50 to 60 fps") && why(None).why.contains("No run is kept"));
        assert!(why(Some(38.0)).why.contains("adds delay you can feel"));
        assert!(why(Some(52.0)).why.contains("at the edge"));
        assert!(why(Some(90.0)).why.contains("enough for it to feel right"));
    }

    #[test]
    fn the_card_decides_the_upscaler_and_its_own_switches() {
        use Sign::*;
        let missing = Pc { fsr_runtime: Some(false), ..rx9070xt() };
        assert_eq!(sign(Opt::Upscaler, &missing), HighlyRecommended);
        assert!(advice(Opt::Upscaler, &missing).why.contains("missing"));
        // Not known yet reads as in place: no alarm before the check says.
        assert!(!advice(Opt::Upscaler, &Pc { fsr_runtime: None, ..rx9070xt() }).why.contains("missing"));
        let older = Pc { rdna4: false, ..rx9070xt() };
        assert_eq!(sign(Opt::Upscaler, &older), Recommended);
        assert_eq!(sign(Opt::FsrVersion, &older), Optional);
        assert_eq!(sign(Opt::FsrFgVersion, &older), NotImportant);
        let nvidia = Pc { vendor: Vendor::Nvidia, rdna4: false, vram_mb: 12_288, ..Pc::default() };
        assert_eq!(sign(Opt::Upscaler, &nvidia), Recommended);
        assert!(advice(Opt::Upscaler, &nvidia).why.contains("DLSS"));
        assert_eq!(sign(Opt::NvidiaHeap, &nvidia), HighlyRecommended);
        assert_eq!(sign(Opt::FsrVersion, &nvidia), NotImportant);
        // No card found: no guess.
        let none = Pc::default();
        assert_eq!(sign(Opt::Upscaler, &none), Depends);
        assert_eq!(sign(Opt::Potato, &none), Depends);
        assert_eq!(sign(Opt::Console, &none), Depends);
    }

    #[test]
    fn memory_decides_potato_mode_and_the_console() {
        let small = Pc { vram_mb: 4_080, rdna4: false, refresh_hz: Some(60), ..rx9070xt() };
        assert_eq!(sign(Opt::Potato, &small), Sign::Recommended);
        assert!(advice(Opt::Console, &small).why.contains("Series S"));
        assert!(advice(Opt::RenderSize, &small).why.contains("Balanced"));
        assert!(advice(Opt::RenderSize, &rx9070xt()).why.contains("Quality"));
        assert!(advice(Opt::FrameCap, &small).why.contains("60 Hz"));
        let mid = Pc { vram_mb: 8_192, ..small };
        assert_eq!(sign(Opt::Potato, &mid), Sign::NotImportant);
        assert!(Sign::HighlyRecommended.recommended() && Sign::Recommended.recommended());
        assert!(!Sign::Depends.recommended() && !Sign::Optional.recommended() && !Sign::NotImportant.recommended());
    }

    fn run(avg: f64, switches: &[(&str, &str)], compiled: Option<u64>) -> Run {
        Run {
            number: 1,
            ended: 1,
            seconds: 600,
            build: None,
            report: crate::run::FrameReport {
                average_fps: avg,
                p99_ms: 12.0,
                low1_fps: avg * 0.7,
                on_screen_fps: None,
                compiled,
                card_busy: None,
                card_at_limit: None,
                card_memory: None,
            },
            switches: switches.iter().map(|(k, v)| ((*k).to_owned(), (*v).to_owned())).collect(),
        }
    }

    #[test]
    fn his_own_before_and_after_needs_two_runs_that_differ_in_that_option_only() {
        let base = [("upscaler", "fsr"), ("upscaler_scale", "quality"), ("frame_rate", "144")];
        let lower = [("upscaler", "fsr"), ("upscaler_scale", "balanced"), ("frame_rate", "144")];
        let both = [("upscaler", "fsr"), ("upscaler_scale", "balanced"), ("frame_rate", "60")];
        let runs = vec![run(98.4, &base, None), run(112.0, &lower, None)];
        assert_eq!(
            own_runs(&runs, "upscaler_scale"),
            Some((("quality".to_owned(), 98.4), ("balanced".to_owned(), 112.0)))
        );
        // The same runs say nothing of an option that did not change.
        assert_eq!(own_runs(&runs, "frame_rate"), None);
        assert_eq!(own_runs(&runs, "hdr"), None);
        // Two options changed at once: not a comparison of either.
        let runs = vec![run(98.4, &base, None), run(60.0, &both, None)];
        assert_eq!(own_runs(&runs, "upscaler_scale"), None);
        assert_eq!(own_runs(&runs, "frame_rate"), None);
        // A run that was compiling is not compared; nor one without switches.
        let runs = vec![run(98.4, &base, None), run(70.0, &lower, Some(4_000))];
        assert_eq!(own_runs(&runs, "upscaler_scale"), None);
        let runs = vec![run(98.4, &[], None), run(112.0, &lower, None)];
        assert_eq!(own_runs(&runs, "upscaler_scale"), None);
        assert_eq!(own_runs(&[], "upscaler_scale"), None);
        // The newest pair wins.
        let runs = vec![run(90.0, &base, None), run(100.0, &lower, None), run(95.0, &base, None)];
        assert_eq!(own_runs(&runs, "upscaler_scale"), Some((("balanced".to_owned(), 100.0), ("quality".to_owned(), 95.0))));
        for (opt, _) in OPTIONS {
            if let Some(key) = switch_key(*opt) {
                assert!(crate::runs::SWITCHES.iter().any(|s| s.key == key), "{key}");
            }
        }
    }
}
