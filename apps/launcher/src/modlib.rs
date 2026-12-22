//! The mod library: mods for larp that people publish on GitHub, found by
//! GitHub's repository search and kept in `modlib.tsv` beside
//! `launcher.ini`.
//!
//! Everything here but [`fetch`] is plain data work, tested on any host:
//! reading the cache, telling a mod from the rest of what the search finds
//! (live-action role-play, other games' "larp" mods, builds and launchers of
//! larp itself), a category and what each mod needs, and what the page may
//! offer for it. A mod V2 checked itself ([`crate::vetted`]) installs as V2
//! built it ([`actions`]); any other installs on trial, from its GitHub
//! release (`crate::modget`, `crate::trial`), only after the player has seen
//! what is in it and confirmed.
//!
//! The search runs in Windows PowerShell ([`SCRIPT`]): the launcher has no
//! HTTP or JSON code of its own. It asks without an account, so at most ten
//! searches a minute: the script waits [`GAP_SECS`] between them and stops
//! when GitHub says the limit is reached.

use std::path::{Path, PathBuf};

use crate::sandboxed::{self, Sandboxed};
use crate::vetted::{self, Vetted};

/// The cache, beside `launcher.ini`.
pub const CACHE_FILE: &str = "modlib.tsv";
/// How old the cache may grow before the Mods page offers Refresh (its
/// button lit). Nothing asks GitHub by itself.
pub const MAX_AGE_SECS: u64 = 24 * 60 * 60;
/// Seconds between two searches: GitHub allows ten a minute without an account.
pub const GAP_SECS: u32 = 7;
/// The most searches one refresh makes (a second page only for a search
/// with more than 100 results).
pub const MAX_REQUESTS: usize = 25;
/// What the searches look for.
pub const QUERIES: [&str; 20] = [
    "larp mod",
    "larp mods",
    "larpcity",
    "vicehook",
    "scripthookvi",
    "script hook vi",
    "vise plugin",
    "kerosene addon",
    "larp trainer",
    "larp menu",
    "larp asi",
    "larp plugin",
    "larp radio",
    "larp vr",
    "larp coop",
    "darner mod",
    "victory mod menu",
    "larp-amd",
    "larp overlay",
    "larp hud",
];
// Ten searches a minute without an account (one every six seconds, so
// seven), and every query asked at least once in about 25 searches.
const _: () = assert!(GAP_SECS >= 7 && QUERIES.len() <= MAX_REQUESTS && MAX_REQUESTS <= 25);

// ------------------------------------------------------------------ data ---

/// A repository as the search gave it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Repo {
    pub id: u64,
    /// `owner/name`.
    pub full_name: String,
    pub description: String,
    pub stars: u32,
    /// SPDX id; empty when none, `NOASSERTION` when GitHub could not tell.
    pub license: String,
    /// Last push, seconds since 1970 (0 when unknown).
    pub pushed: u64,
    pub fork: bool,
    pub topics: Vec<String>,
    /// Its author archived it (a cache written before this was asked: no).
    pub archived: bool,
    /// When it was made, seconds since 1970 (0 when unknown).
    pub created: u64,
}

impl Repo {
    pub fn owner(&self) -> &str {
        self.full_name.split_once('/').map_or("", |(o, _)| o)
    }

    pub fn name(&self) -> &str {
        self.full_name
            .split_once('/')
            .map_or(&self.full_name, |(_, n)| n)
    }

    /// Its page: always on github.com, whatever the cache said.
    pub fn url(&self) -> String {
        repo_url(&self.full_name)
    }

    /// The licence as it is shown: "No licence" when it has none.
    pub fn license_words(&self) -> &str {
        match self.license.as_str() {
            "" => "No licence",
            "NOASSERTION" => "Other licence",
            l => l,
        }
    }
}

pub fn repo_url(full_name: &str) -> String {
    format!("https://github.com/{full_name}")
}

/// The owner part of the key a mod file you added yourself is kept under
/// (`crate::modfile`).
pub(crate) const LOCAL_OWNER: &str = "local_file";

/// Whether `full_name` is the key of a mod file you added yourself.
pub(crate) fn is_local(full_name: &str) -> bool {
    full_name.split_once('/').is_some_and(|(owner, _)| owner.eq_ignore_ascii_case(LOCAL_OWNER))
}

/// `owner/name` with GitHub's characters only.
pub(crate) fn valid_full_name(s: &str) -> bool {
    let ok = |part: &str| {
        !part.is_empty()
            && part.len() <= 100
            && part
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
    };
    matches!(s.split_once('/'), Some((o, n)) if ok(o) && ok(n) && !n.contains('/'))
}

/// One line of the cache: id, full name, page, description, stars, licence,
/// last push, fork, topics (by commas), apart by tabs; then, in a cache
/// this build wrote, whether it is archived and when it was made. `None`
/// for a line that is not one.
pub fn parse_line(line: &str) -> Option<Repo> {
    let mut f: Vec<&str> = line.trim_end_matches('\r').split('\t').collect();
    let (archived, created) = match f.len() {
        9 => (false, 0),
        11 => {
            let created = parse_time(f[10].trim()).unwrap_or(0);
            let archived = match f[9].trim() {
                "1" => true,
                "0" | "" => false,
                _ => return None,
            };
            f.truncate(9);
            (archived, created)
        }
        _ => return None,
    };
    let [
        id,
        full_name,
        url,
        description,
        stars,
        license,
        pushed,
        fork,
        topics,
    ] = f[..]
    else {
        return None;
    };
    let id: u64 = id.trim().parse().ok().filter(|&i| i > 0)?;
    let full_name = full_name.trim();
    if !valid_full_name(full_name)
        || is_local(full_name)
        || !url.trim().eq_ignore_ascii_case(&repo_url(full_name))
    {
        return None;
    }
    let fork = match fork.trim() {
        "1" | "true" | "True" => true,
        "0" | "false" | "False" | "" => false,
        _ => return None,
    };
    Some(Repo {
        id,
        full_name: full_name.to_owned(),
        description: plain(description),
        stars: stars.trim().parse().ok()?,
        license: license.trim().to_owned(),
        pushed: parse_time(pushed.trim()).unwrap_or(0),
        fork,
        topics: topics
            .split(',')
            .map(|t| t.trim().to_ascii_lowercase())
            .filter(|t| !t.is_empty())
            .collect(),
        archived,
        created,
    })
}

/// `text` without what the launcher's faces cannot draw (emoji, their
/// joiners and flags, private-use glyphs), its spaces closed up.
pub fn plain(text: &str) -> String {
    let pictograph = |c: char| {
        matches!(
            u32::from(c),
            0x1F000..=0x1FAFF
                | 0x2600..=0x27BF
                | 0x2B00..=0x2BFF
                | 0xFE00..=0xFE0F
                | 0x200D
                | 0x20E3
                | 0xE000..=0xF8FF
                | 0xE0000..=0xE007F
        )
    };
    let kept: String = text.chars().filter(|&c| !pictograph(c)).collect();
    kept.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The cache's repositories, in its order, once each; lines that are not
/// one are skipped.
pub fn parse(text: &str) -> Vec<Repo> {
    let mut seen = std::collections::HashSet::new();
    text.lines()
        .filter_map(parse_line)
        .filter(|r| seen.insert(r.id))
        .collect()
}

/// `2026-12-08T21:04:11Z` (GitHub's times) as seconds since 1970.
pub fn parse_time(s: &str) -> Option<u64> {
    let b = s.as_bytes();
    if b.len() < 19 || b[4] != b'-' || b[7] != b'-' || !matches!(b[10], b'T' | b' ') {
        return None;
    }
    let num = |r: std::ops::Range<usize>| -> Option<i64> { s.get(r)?.parse().ok() };
    let (y, m, d) = (num(0..4)?, num(5..7)?, num(8..10)?);
    let (hh, mm, ss) = (num(11..13)?, num(14..16)?, num(17..19)?);
    if !(1..=12).contains(&m) || !(1..=31).contains(&d) || hh > 23 || mm > 59 || ss > 60 {
        return None;
    }
    // Howard Hinnant's days_from_civil, the inverse of `config::stamp`'s.
    let y = y - i64::from(m <= 2);
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * (m + if m > 2 { -3 } else { 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    u64::try_from(days * 86_400 + hh * 3_600 + mm * 60 + ss).ok()
}

// ----------------------------------------------------------------- cache ---

pub fn cache_path(root: &Path) -> PathBuf {
    root.join(CACHE_FILE)
}

/// How old the cache is, from its file's time (`None`: there is none).
pub fn cache_age(path: &Path, now: std::time::SystemTime) -> Option<u64> {
    let modified = std::fs::metadata(path).ok()?.modified().ok()?;
    Some(now.duration_since(modified).map_or(0, |d| d.as_secs()))
}

/// Whether the list is worth a Refresh: no cache, or one a day old or
/// older.
pub fn is_old(age: Option<u64>) -> bool {
    age.is_none_or(|a| a >= MAX_AGE_SECS)
}

// ---------------------------------------------------------------- filter ---

/// What a search result is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    /// A mod for the game under larp.
    Mod,
    /// larp itself, a build or fork of it, a launcher, a guide: not a mod.
    Runtime,
    /// Something else that matched the words: live-action role-play, another
    /// game, an empty repository.
    OffTopic,
}

/// A repository's words, lower case, for matching: its name (with `-`, `_`
/// and `.` as spaces), its description and topics (`-` and `_` as spaces).
struct Words {
    name: String,
    /// The description and topics.
    about: String,
    all: String,
    /// The description as written, for the few names told by their case
    /// (`VISE`, `VIctory`).
    cased: String,
}

impl Words {
    fn of(r: &Repo) -> Self {
        let spaced = |s: &str, dots: bool| -> String {
            s.chars()
                .map(|c| match c {
                    '-' | '_' => ' ',
                    '.' if dots => ' ',
                    c => c.to_ascii_lowercase(),
                })
                .collect::<String>()
                .to_lowercase()
        };
        let name = spaced(r.name(), true);
        let about = format!(
            "{} | {}",
            spaced(&r.description, false),
            spaced(&r.topics.join(" "), false)
        );
        Self {
            all: format!("{name} | {about}"),
            name,
            about,
            cased: r.description.clone(),
        }
    }
}

/// Whether `text` has `pat`: `=word` as a whole word, `<start` at the start
/// of a word, anything else anywhere.
fn has(text: &str, pat: &str) -> bool {
    let (needle, start, end) = match pat.as_bytes().first() {
        Some(b'=') => (&pat[1..], true, true),
        Some(b'<') => (&pat[1..], true, false),
        _ => (pat, false, false),
    };
    let edge = |c: Option<char>| c.is_none_or(|c| !c.is_alphanumeric());
    text.match_indices(needle).any(|(i, m)| {
        (!start || edge(text[..i].chars().next_back()))
            && (!end || edge(text[i + m.len()..].chars().next()))
    })
}

fn any(text: &str, pats: &[&str]) -> bool {
    pats.iter().any(|p| has(text, p))
}

/// Names only the game's modding world uses: the runtimes and their hooks.
const ECOSYSTEM: &[&str] = &[
    "larpcity",
    "=larp amd",
    "vicehook",
    "script hook vi",
    "scripthook vi",
    "scripthookvi",
    "shvi",
    "=kerosene",
    "=darner",
    "=foxhound",
    "ocean drive",
    "xbox series",
    "1.0.2.1",
    "=scarlett",
    "=leonida",
];

/// Names the modding world shares with everyone: `larp` is also live-action
/// role-play. With only these, the description must also talk about the game.
const ECOSYSTEM_WEAK: &[&str] = &["=larp", "=victory", "=vodka", "=cnf", "=vi"];

/// Words about the game, for a repository found by a weak name alone.
const GAME_WORDS: &[&str] = &[
    "story mode",
    "in game",
    "ingame",
    "vehicle",
    "teleport",
    "spawner",
    "=ped",
    "=peds",
    "=npc",
    "=npcs",
    "radio",
    "weapon",
    "=asi",
    ".asi",
    ".dll",
    "=dll",
    "native",
    "trainer",
    "mod menu",
    "=f4",
    "=f8",
    "=xbox",
    "=nvidia",
    "=amd",
    "proton",
    "rich presence",
    "achievement",
    "gearbox",
    "first person",
    "camera",
    "drone",
    "free roam",
    "freemode",
    "multiplayer",
    "overlay",
    "=hud",
    "bodyguard",
    "model swap",
    "=vr",
    "openxr",
    "playtime",
    "=menu",
];

/// What a mod calls itself.
const MOD_WORDS: &[&str] = &[
    "=mod",
    "=mods",
    "mod menu",
    "menu",
    "trainer",
    "plugin",
    "=asi",
    ".asi",
    ".dll",
    "script hook",
    "scripthook",
    "=hook",
    "overlay",
    "radio",
    "=vr",
    "openxr",
    "co op",
    "=coop",
    "multiplayer",
    "online",
    "camera",
    "=hud",
    "achievement",
    "translat",
    "tradu",
    "=yama",
    "=patch",
    "addon",
    "add on",
    "spawner",
    "swap",
    "editor",
    "drone",
    "gearbox",
    "presence",
    "interiors",
    "=npc",
    "=npcs",
    "speedometer",
    "stance",
    "weather",
    "cheat",
    "=sdk",
    "loader",
    "playtime",
    "freemode",
    "free roam",
    "=fpv",
    "force feedback",
    "icons",
    "extension",
    "script host",
    "scripting",
];

/// What larp itself, its builds and launchers say of themselves. These win
/// over a mod's words: a build "with an F4 mod menu" is still a build.
const RUNTIME_WORDS: &[&str] = &[
    "play your own copy",
    "run your own copy",
    "run your own xbox",
    "runs your own copy",
    "from your own copy",
    "from your own files",
    "your own copy of the game",
    "fork of larp",
    "fork of the larp",
    "fork of iceboerg",
    "=a fork of",
    "=larp fork",
    "=victory fork",
    "working fork",
    "tested fork",
    "build of larp",
    "build of the larp",
    "build on larp",
    "=larp amd 4",
    "build fixing",
    "no mesh",
    "build perso",
    "community build",
    "cnf build",
    "larp build",
    "tuned for",
    "optimized for",
    "optimised for",
    "compatibility layer for",
    "compatibility layer source",
    "compatibility layer build",
    "translation layer",
    "launcher for",
    "launcher para",
    "launcher de ",
    "launcher do ",
    "lanceur",
    "lanzador",
    "portable launcher",
    "windows launcher",
    "unified launcher",
    "launcher (",
    "launcher moderno",
    "启动器",
    "pc port is",
    "unofficial larp port",
    "emulator",
    "emulation",
    "emulação",
    "settings guide",
    "=guide",
    "=guia",
    "deployment",
    "optiscaler",
    "patch set for",
    "patches for",
    "larpcity/larp",
    "pr #",
    "larp with the",
    "=save backups",
    "exit code",
    "xbox series dump",
    "=dlss",
    "=fsr",
    "frame generation",
    "paquet de lancement",
    "personal larpcity",
    "ma version de larp",
];

/// What larp's builds also say, but a mod can too ("for the larp
/// compatibility layer", "with its own launcher"): these make it a build
/// only when it does not call itself a mod.
const RUNTIME_MAYBE: &[&str] = &[
    "=launcher",
    "=installer",
    "=updater",
    "=setup",
    "compatibility layer",
    "=fork",
    "rdna",
    "=rx",
    "=gtx",
    "=rtx",
    "=pascal",
    "pipelines",
];

/// What a mod calls itself when it also mentions a launcher.
const MOD_SUBJECT: &[&str] = &[
    "mod menu",
    "=menu",
    "trainer",
    "=mod",
    "=mods",
    "plugin",
    "addon",
    "add on",
    ".asi",
    "=kerosene",
];

/// What a mod with an installer of its own still is: its installer or
/// launcher comes with the mod.
const MOD_WITH_TOOL: &[&str] = &[
    "mod &",
    "mod and",
    "mod with",
    "icon installer",
    "and its launcher",
    "app that installs",
];

/// Other games' and other worlds' repositories the words also find, and what
/// no library should point at.
const OFF_TOPIC: &[&str] = &[
    // Other games' "larp" mods.
    "=eu4",
    "europa universalis",
    "hearts of iron",
    "=hoi4",
    "=vic 2",
    "victoria 2",
    "=vic2",
    "=osta",
    "muse dash",
    "cobblemon",
    "polytrack",
    "subway builder",
    "artemis",
    "petrograd",
    "minecraft",
    "spigot",
    "cloth config",
    "=smp",
    "roblox",
    "=luau",
    "monkeys realm",
    "garry",
    "=gmod",
    "destiny 2",
    "=cs2",
    "valorant",
    "fortnite",
    "vrchat",
    "j stars",
    // Live-action role-play and the like.
    "live action",
    "tabletop",
    "ttrpg",
    "in darkened dreams",
    "hogwarts",
    "mind's eye",
    // Other tools that say "larp", "trainer" or "plugin".
    "local ai refinement",
    "ear trainer",
    "relative pitch",
    "claude code",
    "agent skill",
    "=vencord",
    "betterdiscord",
    "equicord",
    "discord plugin",
    "discord badge",
    "wordpress",
    "moodle",
    "tradingview",
    "neovim",
    "=vim",
    "=vite",
    "vivaldi",
    "shopware",
    "=qgis",
    "redmine",
    "openwrt",
    "proxmox",
    "coffeescript",
    "=reels",
    "tiktok",
    "android developer",
    // Not something to point players at.
    "dlc unlocker",
    "=crack",
    "=cracked",
];

/// Whether a search result is a mod, and if not, what it is.
pub fn verdict(r: &Repo) -> Verdict {
    let w = Words::of(r);
    let cased_eco = w.cased.contains("VIctory") || has(&w.cased, "=VISE");
    let strong = cased_eco || any(&w.all, ECOSYSTEM);
    let weak = any(&w.all, ECOSYSTEM_WEAK);
    if any(&w.all, OFF_TOPIC) || !(strong || weak) {
        return Verdict::OffTopic;
    }
    // Nothing to say what it is: nothing to show either.
    if r.description.is_empty() {
        return Verdict::OffTopic;
    }
    if !strong && !any(&w.about, GAME_WORDS) {
        return Verdict::OffTopic;
    }
    let owner = r.owner().to_ascii_lowercase();
    if r.fork || owner == "larpcity" || owner == "larpcity-desktop" {
        return Verdict::Runtime;
    }
    let said = format!("{} | {}", w.name, w.about.split(" | ").next().unwrap_or(""));
    let runtime = any(&said, RUNTIME_WORDS)
        || has(&w.name, "launcher")
        || has(&w.name, "=larp amd")
        || has(&w.name, "=port");
    if runtime && !any(&said, MOD_WITH_TOOL) {
        return Verdict::Runtime;
    }
    if any(&said, RUNTIME_MAYBE) && !any(&said, MOD_SUBJECT) {
        return Verdict::Runtime;
    }
    if any(&w.all, MOD_WORDS) || any(&w.about, GAME_WORDS) {
        Verdict::Mod
    } else {
        Verdict::OffTopic
    }
}

// ------------------------------------------------------------ categories ---

/// Where a mod sits in the library.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Category {
    Menus,
    Hooks,
    Vehicles,
    Camera,
    Characters,
    World,
    Audio,
    Vr,
    Coop,
    Translations,
    Hud,
    Achievements,
    Tools,
    Other,
}

impl Category {
    pub const ALL: [Category; 14] = [
        Category::Menus,
        Category::Hooks,
        Category::Vehicles,
        Category::Camera,
        Category::Characters,
        Category::World,
        Category::Audio,
        Category::Vr,
        Category::Coop,
        Category::Translations,
        Category::Hud,
        Category::Achievements,
        Category::Tools,
        Category::Other,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Category::Menus => "Menus & trainers",
            Category::Hooks => "Script hooks & loaders",
            Category::Vehicles => "Vehicles",
            Category::Camera => "Camera",
            Category::Characters => "Characters",
            Category::World => "World",
            Category::Audio => "Audio & radio",
            Category::Vr => "VR",
            Category::Coop => "Co-op & online",
            Category::Translations => "Translations",
            Category::Hud => "HUD & overlays",
            Category::Achievements => "Achievements & stats",
            Category::Tools => "Tools",
            Category::Other => "Other",
        }
    }
}

/// The repository is a script hook or loader itself (not a plugin for one):
/// its name is the hook's, or it says it is one.
fn is_hook(w: &Words) -> bool {
    let squashed: String = w.name.chars().filter(|c| c.is_alphanumeric()).collect();
    let named = matches!(
        squashed.as_str(),
        "scripthookvi" | "scripthook" | "vicehook" | "vicehookcn" | "vicehookreloaded" | "vinet"
    ) || [
        "hook",
        "hookvi",
        "hookvidotnet",
        "modloader",
        "modloaderext",
        "modsdk",
    ]
    .iter()
    .any(|end| squashed.ends_with(end));
    named
        || any(
            &w.about,
            &[
                "script hook,",
                "script hook for",
                "plugin api",
                "plugin loader",
                "mod loader",
                "asi loader",
                "script host",
                "c# scripting",
            ],
        )
}

/// The category, by the first rule its words meet: the narrow ones before
/// the broad, so a co-op mod with a menu is under Co-op.
pub fn category(r: &Repo) -> Category {
    let w = Words::of(r);
    let t = w.all.as_str();
    let rules: &[(Category, &[&str])] = &[
        (Category::Vr, &["=vr", "openxr", "pcvr", "=vivr"]),
        (
            Category::Coop,
            &[
                "co op",
                "=coop",
                "multiplayer",
                "netplay",
                "two player",
                "2 player",
                "server directory",
            ],
        ),
        (
            Category::Translations,
            &["translat", "tradu", "=yama", "vertimas", "subtit"],
        ),
        (
            Category::Achievements,
            &["achievement", "достижения", "playtime"],
        ),
    ];
    for (cat, pats) in rules {
        if any(t, pats) {
            return *cat;
        }
    }
    if is_hook(&w) {
        return Category::Hooks;
    }
    if any(
        t,
        &[
            "mod menu",
            "trainer",
            "cheat",
            "mod menü",
            "menu de mod",
            "=menyoo",
        ],
    ) || any(&w.name, &["menu", "trainer"])
    {
        return Category::Menus;
    }
    let rules: &[(Category, &[&str])] = &[
        (
            Category::Audio,
            &[
                "radio", "music", "spotify", "=sound", "=sounds", "audio", "=song", "=songs",
            ],
        ),
        (Category::Tools, &["rich presence", "=discord", "=rpc"]),
        (
            Category::Camera,
            &[
                "camera",
                "=cam",
                "first person",
                "=fpv",
                "drone",
                "spectator",
                "vignette",
            ],
        ),
        (
            Category::World,
            &[
                "police",
                "=jobs",
                "real estate",
                "endgame",
                "free roam",
                "freemode",
                "interiors",
                "weather",
            ],
        ),
        (
            Category::Vehicles,
            &[
                "vehicle",
                "=car",
                "=cars",
                "gearbox",
                "stance",
                "handling",
                "steering",
                "force feedback",
                "ride height",
            ],
        ),
        (
            Category::Characters,
            &[
                "character",
                "protagonist",
                "play as",
                "model swap",
                "=ped",
                "=peds",
                "outfit",
                "wardrobe",
                "bodyguard",
                "=npc",
                "=npcs",
                "swap",
            ],
        ),
        (
            Category::Hud,
            &["=hud", "overlay", "speedometer", "icons", "coordinate"],
        ),
        (
            Category::World,
            &["world", "chores", "phone", "story", "zombie", "missions"],
        ),
        (
            Category::Tools,
            &[
                "tool",
                "editor",
                "=app",
                "installer",
                "unlocker",
                "=sdk",
                "=api",
            ],
        ),
    ];
    for (cat, pats) in rules {
        if any(t, pats) {
            return *cat;
        }
    }
    Category::Other
}

// ----------------------------------------------------------------- needs ---

/// What a mod needs besides larp, as its page says.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Needs {
    /// It loads from `mods\` by itself.
    DropIn,
    ViceHook,
    ScriptHookVi,
    Vise,
    /// An addon for the Kerosene menu.
    Kerosene,
    /// Its page does not say.
    Unknown,
}

impl Needs {
    pub fn label(self) -> &'static str {
        match self {
            Needs::DropIn => "Drop-in",
            Needs::ViceHook => "ViceHook",
            Needs::ScriptHookVi => "Script Hook VI",
            Needs::Vise => "VISE",
            Needs::Kerosene => "Kerosene addon",
            Needs::Unknown => "Unknown",
        }
    }

    /// What it means, for the chip's tooltip.
    pub fn about(self) -> &'static str {
        match self {
            Needs::DropIn => "Its page says it loads from mods\\ by itself.",
            Needs::ViceHook => "Needs ViceHook, which comes with Kerosene.",
            Needs::ScriptHookVi => "Needs Script Hook VI.",
            Needs::Vise => "Needs VISE.",
            Needs::Kerosene => "An addon for the Kerosene menu: needs Kerosene.",
            Needs::Unknown => "Its page does not say what it needs.",
        }
    }

    /// From a tested entry's own record.
    pub fn of_vetted(n: vetted::Needs) -> Self {
        match n {
            vetted::Needs::Nothing => Needs::DropIn,
            vetted::Needs::ViceHook => Needs::ViceHook,
            vetted::Needs::Kerosene => Needs::Kerosene,
        }
    }
}

/// What a mod needs, read from its words. A hook or loader needs nothing
/// more; otherwise the first framework it names, Kerosene before ViceHook
/// (Kerosene brings ViceHook), then Script Hook VI and VISE.
pub fn needs(r: &Repo) -> Needs {
    let w = Words::of(r);
    let t = w.all.as_str();
    let kerosene_addon = any(
        t,
        &[
            "kerosene addon",
            "addon for kerosene",
            "kerosene plugin",
            "for kerosene",
            "kerosene mod menu",
            "kerosene story",
        ],
    ) || (has(t, "=kerosene") && any(t, &["addon", "extension"]));
    if is_hook(&w) && !kerosene_addon {
        return Needs::DropIn;
    }
    if kerosene_addon {
        Needs::Kerosene
    } else if has(t, "vicehook") {
        Needs::ViceHook
    } else if any(
        t,
        &["scripthook vi", "script hook vi", "scripthookvi", "shvi"],
    ) {
        Needs::ScriptHookVi
    } else if has(&w.cased, "=VISE") || has(t, "vise plugin") {
        Needs::Vise
    } else if any(
        t,
        &[
            "drop in",
            "dropin",
            "one dll",
            "single dll",
            "one drop",
            ".asi mod",
            "asi plugin",
            ".asi",
            "=asi",
            ".dll",
            "=dll",
            "mod dll",
        ],
    ) {
        Needs::DropIn
    } else {
        Needs::Unknown
    }
}

// --------------------------------------------------------------- library ---

/// A mod as the library lists it, worked out once when the cache is read.
#[derive(Debug, Clone)]
pub struct Entry {
    pub repo: Repo,
    pub category: Category,
    pub needs: Needs,
    /// V2's own record, when V2 checked it: the Tested sign.
    pub vetted: Option<&'static Vetted>,
    /// A scan in a copy sandbox ([`crate::sandboxed`]), when one was made
    /// and it is not tested: its sign while it holds.
    pub sandboxed: Option<&'static Sandboxed>,
    /// The words searched, lower case: name, owner, description, topics.
    pub search: String,
}

impl Entry {
    pub fn of(repo: Repo) -> Self {
        let vetted = vetted::find(&repo.full_name, repo.id);
        let sandboxed = sandboxed::find(repo.id).filter(|_| vetted.is_none());
        // What a scan learned, while nothing was pushed since.
        let scanned = sandboxed
            .filter(|s| repo.pushed <= s.pushed)
            .and_then(|s| s.needs);
        // Its page's words first; a scan only where they say nothing.
        let needs = match (vetted, needs(&repo)) {
            (Some(v), _) => Needs::of_vetted(v.needs),
            (None, Needs::Unknown) => scanned.unwrap_or(Needs::Unknown),
            (None, said) => said,
        };
        let search = format!(
            "{} {} {}",
            repo.full_name.to_lowercase(),
            repo.description.to_lowercase(),
            repo.topics.join(" ")
        );
        Self {
            category: category(&repo),
            needs,
            vetted,
            sandboxed,
            search,
            repo,
        }
    }

    pub fn tested(&self) -> bool {
        self.vetted.is_some()
    }
}

/// The mods among the cache's repositories, most stars first. A tested one
/// is always kept, whatever its words.
pub fn library(repos: Vec<Repo>) -> Vec<Entry> {
    let mut out: Vec<Entry> = repos
        .into_iter()
        .filter(|r| vetted::find(&r.full_name, r.id).is_some() || verdict(r) == Verdict::Mod)
        .map(Entry::of)
        .collect();
    out.sort_by(|a, b| {
        b.repo
            .stars
            .cmp(&a.repo.stars)
            .then_with(|| a.repo.full_name.cmp(&b.repo.full_name))
    });
    out
}

/// How the list is ordered.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Sort {
    #[default]
    Stars,
    Updated,
    Name,
}

/// What the page asks of the list.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Query {
    pub text: String,
    pub category: Option<Category>,
    pub sort: Sort,
    pub tested_only: bool,
    /// Only mods that are in the mods folder.
    pub installed_only: bool,
    /// Only mods GitHub was asked about and has a file for.
    pub download_only: bool,
}

/// What the page knows of an entry besides the cache, for its filters.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Known {
    pub installed: bool,
    pub download: bool,
}

/// The entries the page shows for `q`, as places in `entries`.
#[cfg(test)]
pub fn select(entries: &[Entry], q: &Query) -> Vec<usize> {
    select_with(entries, q, |_| Known::default())
}

/// [`select`], with what the page knows of each entry for "Installed" and
/// "Has a download".
pub fn select_with(entries: &[Entry], q: &Query, known: impl Fn(&Entry) -> Known) -> Vec<usize> {
    let words: Vec<String> = q.text.split_whitespace().map(str::to_lowercase).collect();
    let mut out: Vec<usize> = entries
        .iter()
        .enumerate()
        .filter(|(_, e)| q.category.is_none_or(|c| e.category == c))
        .filter(|(_, e)| !q.tested_only || e.vetted.is_some_and(|v| v.played))
        .filter(|(_, e)| {
            let k = if q.installed_only || q.download_only { known(e) } else { Known::default() };
            (!q.installed_only || k.installed) && (!q.download_only || k.download)
        })
        .filter(|(_, e)| words.iter().all(|w| e.search.contains(w.as_str())))
        .map(|(i, _)| i)
        .collect();
    match q.sort {
        Sort::Stars => out.sort_by(|&a, &b| {
            entries[b]
                .repo
                .stars
                .cmp(&entries[a].repo.stars)
                .then(a.cmp(&b))
        }),
        Sort::Updated => out.sort_by(|&a, &b| {
            entries[b]
                .repo
                .pushed
                .cmp(&entries[a].repo.pushed)
                .then(a.cmp(&b))
        }),
        Sort::Name => out.sort_by_cached_key(|&i| entries[i].repo.name().to_lowercase()),
    }
    out
}

/// How many entries each category holds.
pub fn counts(entries: &[Entry]) -> Vec<(Category, usize)> {
    Category::ALL
        .iter()
        .map(|&c| (c, entries.iter().filter(|e| e.category == c).count()))
        .collect()
}

/// The Checked-by-V2 shelf: every tested mod, in [`vetted::VETTED`]'s order,
/// with its place in `entries` when the search found it.
pub fn shelf(entries: &[Entry]) -> Vec<(&'static Vetted, Option<usize>)> {
    vetted::VETTED
        .iter()
        .map(|v| {
            let at = entries
                .iter()
                .position(|e| e.vetted.is_some_and(|ev| same(ev, v)));
            (v, at)
        })
        .collect()
}

/// The same record of [`vetted::VETTED`] (a constant's items need not keep
/// one address).
pub fn same(a: &Vetted, b: &Vetted) -> bool {
    a.repo == b.repo && a.name == b.name && a.commit == b.commit
}

// ------------------------------------------------------------ smart rows ---

/// Whether what a mod needs is in the mods folders and on: `None` when it
/// needs nothing, or its page does not say.
pub fn need_met(needs: Needs, mods: &[crate::modman::ModEntry]) -> Option<bool> {
    let on = |name: &str| crate::modman::find(mods, name).is_some_and(|m| m.enabled);
    let stem_on = |stem: &str| {
        mods.iter().any(|m| m.enabled && m.display.rsplit_once('.').is_some_and(|(s, _)| s.eq_ignore_ascii_case(stem)))
    };
    match needs {
        Needs::DropIn | Needs::Unknown => None,
        Needs::Kerosene => Some(on(crate::modman::KEROSENE)),
        Needs::ViceHook => Some(on(crate::modman::VICEHOOK)),
        Needs::ScriptHookVi => Some(stem_on("ScriptHookVI")),
        Needs::Vise => Some(stem_on("VISE")),
    }
}

/// Where a mod of this kind goes, when the launcher knows: `mods\` for
/// one larp's loader, ViceHook or Kerosene loads from there (Kerosene's
/// addons sit beside it, as GG Extras does). Where Script Hook VI and VISE
/// look for theirs is not known here, so nothing is guessed.
pub fn place(needs: Needs) -> Option<&'static str> {
    match needs {
        Needs::DropIn | Needs::ViceHook | Needs::Kerosene | Needs::Unknown => Some("mods\\"),
        Needs::ScriptHookVi | Needs::Vise => None,
    }
}

/// Which of `n` rows of height `row` are in view between `top` and
/// `bottom` (measured from the list's top), when the rows in `extras`
/// (place, height) have a panel open under them: the first row to draw,
/// one past the last, and the space above and below them.
pub fn rows_in_view(top: f32, bottom: f32, n: usize, row: f32, extras: &[(usize, f32)]) -> (usize, usize, f32, f32) {
    let height = |i: usize| row + extras.iter().filter(|(at, _)| *at == i).map(|(_, h)| h.max(0.0)).sum::<f32>();
    let (mut first, mut last) = (n, n);
    let (mut y, mut above, mut below_from) = (0.0f32, 0.0f32, 0.0f32);
    for i in 0..n {
        let h = height(i);
        if first == n && y + h > top {
            first = i;
            above = y;
        }
        if first != n && last == n && y >= bottom {
            last = i;
            below_from = y;
        }
        y += h;
    }
    if first == n {
        above = y;
    }
    if last == n {
        below_from = y;
    }
    (first, last, above, y - below_from)
}

// ------------------------------------------------------------------ signs ---

/// The Not tested sign's tooltip, word for word.
pub const NOT_TESTED_TIP: &str =
    "Not checked by ViceLarp. Read its code and releases before running anything from it.";

/// The sign a row shows: Tested, a copy-sandbox scan's sign while it
/// holds, or Not tested.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sign {
    Tested,
    Scanned(sandboxed::Verdict),
    NotTested,
}

impl Sign {
    /// The words on the sign.
    pub fn label(self) -> String {
        match self {
            Sign::Tested => "Tested".into(),
            Sign::Scanned(v) => sandboxed::label(v),
            Sign::NotTested => "Not tested".into(),
        }
    }
}

/// An entry's sign, with what the launcher knows of it now (`live`): a
/// scan's sign falls back to Not tested once the repository moved on from
/// what was scanned ([`sandboxed::holds`]).
pub fn sign(e: &Entry, live: sandboxed::Live) -> Sign {
    if let Some(v) = e.vetted {
        return vetted_sign(v);
    }
    match e.sandboxed {
        Some(s) if sandboxed::holds(s, e.repo.pushed, live) => Sign::Scanned(s.verdict),
        _ => Sign::NotTested,
    }
}

/// A mod ViceLarp checked: Tested once it was run in the game, else Not
/// tested like any other ([`Vetted::played`]).
pub fn vetted_sign(v: &Vetted) -> Sign {
    if v.played { Sign::Tested } else { Sign::NotTested }
}

/// The start of a checked mod's tooltip and Info line while it has not been
/// run in the game.
pub const NOT_PLAYED: &str = "Not tested: not run in the game yet.";

/// The sign's tooltip. A scan that no longer holds says when it was made.
pub fn sign_tip(e: &Entry, sign: Sign) -> String {
    match (sign, e.vetted, e.sandboxed) {
        (_, Some(v), _) => tested_tip(v),
        (Sign::Scanned(_), _, Some(s)) => sandboxed::tip(s),
        (_, _, Some(s)) if matches!(s.verdict, sandboxed::Verdict::NotTested(_)) => {
            format!("{NOT_TESTED_TIP}\n\n{}", sandboxed::tip(s))
        }
        (_, _, Some(s)) => format!(
            "{NOT_TESTED_TIP}\n\nA scan on {} looked at it as it was then; it has changed on GitHub since.",
            s.date
        ),
        _ => NOT_TESTED_TIP.to_owned(),
    }
}

/// A checked mod's sign's tooltip: what V2 checked, in its record's own
/// words (after [`NOT_PLAYED`] while it has not been run in the game), then
/// what the mod does and its keys.
pub fn tested_tip(v: &Vetted) -> String {
    let checked = if v.played { v.tested.to_owned() } else { format!("{NOT_PLAYED} {}", v.tested) };
    let mut tip = format!("{checked}\n\n{}", v.what);
    if !v.keys.is_empty() {
        tip.push_str("\nKeys: ");
        tip.push_str(v.keys);
    }
    tip
}

// --------------------------------------------------------------- actions ---

/// What the page may offer for a tested mod, from V2's own record. A mod V2
/// has not checked has none of these: its install on trial is the page's
/// Download (`crate::modget`, `crate::trial`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Install,
    Reinstall,
    /// Turn it on (`true`) or off: its files renamed to and from `.off`.
    Switch(bool),
    OpenPage,
    CopyLink,
}

/// Whether a tested mod's files are in the mods folders.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Installed {
    No,
    On,
    Off,
}

/// The actions for a mod: `vetted` is V2's record of it, if any.
pub fn actions(vetted: Option<&Vetted>, installed: Installed, has_page: bool) -> Vec<Action> {
    let mut out = Vec::with_capacity(4);
    if vetted.is_some() {
        match installed {
            Installed::No => out.push(Action::Install),
            Installed::On => out.extend([Action::Switch(false), Action::Reinstall]),
            Installed::Off => out.extend([Action::Switch(true), Action::Reinstall]),
        }
    }
    if has_page {
        out.extend([Action::OpenPage, Action::CopyLink]);
    }
    out
}

/// The file names a tested mod puts in `mods\`, as the mod manager lists
/// them: its own list when it comes from the zip, else the name of its
/// download (`Kerosene` is `Kerosene.asi`), matched without regard to case,
/// spaces or dashes.
pub fn files_of(v: &Vetted, mods: &[crate::modman::ModEntry]) -> Vec<crate::modman::ModEntry> {
    use vetted::Source;
    match v.source {
        Source::Extras(files) | Source::ExtrasMods(files) => files
            .iter()
            .filter_map(|f| crate::modman::find(mods, f).cloned())
            .collect(),
        Source::Fetch(f) => {
            let key = |s: &str| -> String {
                s.chars()
                    .filter(char::is_ascii_alphanumeric)
                    .map(|c| c.to_ascii_lowercase())
                    .collect()
            };
            let names = [key(v.name), key(f.label())];
            mods.iter()
                .filter(|m| {
                    let stem = m
                        .display
                        .rsplit_once('.')
                        .map_or(m.display.as_str(), |(s, _)| s);
                    names.contains(&key(stem))
                })
                .cloned()
                .collect()
        }
    }
}

/// Whether a tested mod is in, and on.
pub fn installed(files: &[crate::modman::ModEntry]) -> Installed {
    if files.is_empty() {
        Installed::No
    } else if files.iter().any(|f| f.enabled) {
        Installed::On
    } else {
        Installed::Off
    }
}

/// Whether a tested mod from the zip is in `mods\` as another one than this
/// build comes with: an update of the launcher leaves installed mods alone.
pub fn outdated(v: &Vetted, mods: &[crate::modman::ModEntry], root: &Path) -> bool {
    extras_sources(v, root).unwrap_or_default().iter().any(|src| {
        src.file_name()
            .and_then(|n| crate::modman::find(mods, &n.to_string_lossy()))
            .is_some_and(|m| crate::samemod::differs(&m.path, src))
    })
}

/// How many of `states` are installed, and how many of those are on.
pub fn tally(states: impl IntoIterator<Item = Installed>) -> (usize, usize) {
    states.into_iter().fold((0, 0), |(n, on), s| match s {
        Installed::No => (n, on),
        Installed::On => (n + 1, on + 1),
        Installed::Off => (n + 1, on),
    })
}

/// Why a tested mod's Install can't be pressed now, if it can't, for its
/// hover: a download waits for the game or the tool under way; one that
/// comes in the zip needs its `missing` file in this copy of ViceLarp.
/// Each reason comes with a word or two shown beside the button.
pub fn install_blocked(download: bool, busy: bool, missing: Option<&str>) -> Option<(&'static str, String)> {
    match (download, busy, missing) {
        (true, true, _) => Some(("Busy", "Wait for the game or the download under way to finish".to_owned())),
        (false, _, Some(file)) => Some((
            "File missing",
            format!("{file} is not in this copy of ViceLarp: unzip the whole release over the Larp folder, then install it here"),
        )),
        _ => None,
    }
}

/// The Mods page's line under its title: what is checked, installed and on,
/// and how many this build comes with a changed copy of.
pub fn head_words(checked: usize, installed: usize, on: usize, updates: usize) -> String {
    let checked = format!("{checked} checked by ViceLarp");
    let words = match (installed, on) {
        (0, _) => format!("{checked} · none installed yet"),
        (n, on) if on == n => format!("{checked} · {n} installed, all on"),
        (n, 0) => format!("{checked} · {n} installed, all off"),
        (n, on) => format!("{checked} · {n} installed · {on} on"),
    };
    match updates {
        0 => words,
        1 => format!("{words} · 1 update"),
        n => format!("{words} · {n} updates"),
    }
}

/// Where a zip-carried tested mod's files are: `extras\` or `extras\mods\`
/// under the Larp folder. `None` for a download.
pub fn extras_sources(v: &Vetted, root: &Path) -> Option<Vec<PathBuf>> {
    use vetted::Source;
    match v.source {
        Source::Extras(files) => Some(files.iter().map(|f| root.join("extras").join(f)).collect()),
        Source::ExtrasMods(files) => Some(
            files
                .iter()
                .map(|f| root.join("extras").join("mods").join(f))
                .collect(),
        ),
        Source::Fetch(_) => None,
    }
}

// ----------------------------------------------------------------- fetch ---

/// Asks GitHub's search for every query (a second page only when one has
/// more than 100 results), [`GAP_SECS`] apart, and writes one line a
/// repository into `-To` through a `.part` file, so a cut-off refresh never
/// leaves half a cache. It prints what it does a line at a time:
/// `STEP <n> <of> <query>`, then `SAVED <count>`, or `LIMIT <reset time>`
/// when GitHub's limit is reached, or `ERROR <why>`.
pub const SCRIPT: &str = r#"param([Parameter(Mandatory=$true)][string]$To)
$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
[Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12
$queries = @(@QUERIES@)
$gap = @GAP@
$max = @MAX@
# No account, no token, nothing about the player: GitHub asks for a User-Agent.
$headers = @{ 'User-Agent' = 'ViceLarp-launcher'; 'Accept' = 'application/vnd.github+json' }
function Say([string]$s) { [Console]::Out.WriteLine($s); [Console]::Out.Flush() }
# Not `Clean`: that is a keyword in PowerShell 7.3 and later.
function Flat($v) { if ($null -eq $v) { return '' }; return ([string]$v -replace '[\t\r\n]+', ' ').Trim() }
function Header($resp, [string]$name) {
    try { $v = $resp.Headers[$name]; if ($v) { return [string]$v } } catch {}
    try { return [string]($resp.Headers.GetValues($name) | Select-Object -First 1) } catch {}
    return ''
}
$plan = New-Object System.Collections.ArrayList
foreach ($q in $queries) { [void]$plan.Add(@($q, 1)) }
$repos = [ordered]@{}
for ($i = 0; $i -lt $plan.Count; $i++) {
    $q = $plan[$i][0]; $page = $plan[$i][1]
    if ($i -gt 0) { Start-Sleep -Seconds $gap }
    Say "STEP $($i + 1) $($plan.Count) $q"
    $url = 'https://api.github.com/search/repositories?q=' + [Uri]::EscapeDataString($q) + "&per_page=100&page=$page"
    try {
        $r = Invoke-RestMethod -Uri $url -Headers $headers -UseBasicParsing -TimeoutSec 30
    } catch {
        $resp = $_.Exception.Response
        $code = 0
        if ($resp) { $code = [int]$resp.StatusCode }
        $left = Header $resp 'X-RateLimit-Remaining'
        $retry = Header $resp 'Retry-After'
        if ($code -eq 429 -or ($code -eq 403 -and ($left -eq '0' -or $retry))) {
            $reset = Header $resp 'X-RateLimit-Reset'
            if (-not $reset -and $retry) { $reset = [string]([DateTimeOffset]::UtcNow.ToUnixTimeSeconds() + [int]$retry) }
            Say "LIMIT $reset"
            exit 3
        }
        Say ("ERROR " + (Flat $_.Exception.Message))
        exit 2
    }
    foreach ($it in @($r.items)) {
        $key = [string]$it.id
        if ($key -and -not $repos.Contains($key)) { $repos[$key] = $it }
    }
    if ($page -eq 1 -and $r.total_count -gt 100 -and $plan.Count -lt $max) { [void]$plan.Add(@($q, 2)) }
}
# An empty answer never replaces a cache.
if ($repos.Count -eq 0) { Say 'ERROR GitHub found nothing'; exit 2 }
$lines = foreach ($it in $repos.Values) {
    $license = ''
    if ($it.license) { $license = Flat $it.license.spdx_id }
    $pushed = $it.pushed_at
    if ($pushed -is [DateTime]) { $pushed = $pushed.ToUniversalTime().ToString('yyyy-MM-ddTHH:mm:ssZ') }
    $fork = '0'
    if ($it.fork) { $fork = '1' }
    $topics = (@($it.topics) | ForEach-Object { Flat $_ }) -join ','
    $archived = '0'
    if ($it.archived) { $archived = '1' }
    $created = $it.created_at
    if ($created -is [DateTime]) { $created = $created.ToUniversalTime().ToString('yyyy-MM-ddTHH:mm:ssZ') }
    (@([string]$it.id, (Flat $it.full_name), (Flat $it.html_url), (Flat $it.description), [string]$it.stargazers_count, $license, (Flat $pushed), $fork, $topics, $archived, (Flat $created)) -join "`t")
}
$part = "$To.part"
[IO.File]::WriteAllText($part, ((@($lines) -join "`n") + "`n"), (New-Object Text.UTF8Encoding($false)))
if (Test-Path -LiteralPath $To) { [IO.File]::Replace($part, $To, [NullString]::Value) } else { [IO.File]::Move($part, $To) }
Say "SAVED $($repos.Count)"
"#;

/// The script with the queries, the gap and the most requests filled in.
pub fn script() -> String {
    let queries = QUERIES
        .iter()
        .map(|q| format!("'{}'", q.replace('\'', "''")))
        .collect::<Vec<_>>()
        .join(", ");
    SCRIPT
        .replace("@QUERIES@", &queries)
        .replace("@GAP@", &GAP_SECS.to_string())
        .replace("@MAX@", &MAX_REQUESTS.to_string())
}

/// A line the script printed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Line {
    Step {
        n: u32,
        of: u32,
    },
    Saved(usize),
    /// GitHub's limit: when it resets (seconds since 1970), if it said.
    Limit(Option<u64>),
    Error(String),
}

pub fn parse_script_line(line: &str) -> Option<Line> {
    let line = line.trim();
    let (word, rest) = line.split_once(' ').unwrap_or((line, ""));
    match word {
        "STEP" => {
            let mut it = rest.split_whitespace();
            let n = it.next()?.parse().ok()?;
            let of = it.next()?.parse().ok()?;
            Some(Line::Step { n, of })
        }
        "SAVED" => rest.trim().parse().ok().map(Line::Saved),
        "LIMIT" => Some(Line::Limit(rest.trim().parse().ok())),
        "ERROR" => Some(Line::Error(rest.trim().to_owned())),
        _ => None,
    }
}

/// How a refresh ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// The cache now holds this many repositories.
    Saved(usize),
    /// GitHub's limit was reached: try again after this time (seconds since
    /// 1970), if it said.
    Limited(Option<u64>),
    Failed(String),
}

/// A refresh under way, or how the last one ended.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Status {
    pub busy: bool,
    pub step: u32,
    pub of: u32,
    pub outcome: Option<Outcome>,
}

impl Status {
    /// Follows a line the script printed.
    pub fn follow(&mut self, line: Line) {
        match line {
            Line::Step { n, of } => (self.step, self.of) = (n, of),
            Line::Saved(n) => self.outcome = Some(Outcome::Saved(n)),
            Line::Limit(at) => self.outcome = Some(Outcome::Limited(at)),
            Line::Error(e) => self.outcome = Some(Outcome::Failed(e)),
        }
    }
}

/// Runs the search into `to` through Windows PowerShell, with no console
/// window, passing each line it prints to `on_line` as it comes. Gives how
/// it ended.
pub fn fetch(to: &Path, mut on_line: impl FnMut(Line)) -> Outcome {
    use std::io::{BufRead, Read};
    use std::process::{Command, Stdio};

    let file = std::env::temp_dir().join(format!("larpcity-modlib-{}.ps1", std::process::id()));
    if let Err(e) = std::fs::write(&file, script()) {
        return Outcome::Failed(format!("could not write {}: {e}", file.display()));
    }
    let mut cmd = Command::new("powershell.exe");
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd.args([
        "-NoProfile",
        "-NonInteractive",
        "-ExecutionPolicy",
        "Bypass",
        "-File",
    ])
    .arg(&file)
    .arg("-To")
    .arg(to)
    .current_dir(std::env::temp_dir())
    .stdin(Stdio::null())
    .stdout(Stdio::piped())
    .stderr(Stdio::piped());
    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) => {
            let _ = std::fs::remove_file(&file);
            return Outcome::Failed(format!("could not start Windows PowerShell: {e}"));
        }
    };
    // What it says on stderr, read beside stdout so neither pipe fills.
    let stderr = child.stderr.take().map(|mut s| {
        std::thread::spawn(move || {
            let mut text = String::new();
            let _ = s.read_to_string(&mut text);
            text
        })
    });
    let mut outcome = None;
    if let Some(out) = child.stdout.take() {
        for line in std::io::BufReader::new(out).lines().map_while(Result::ok) {
            if let Some(l) = parse_script_line(&line) {
                match &l {
                    Line::Saved(n) => outcome = Some(Outcome::Saved(*n)),
                    Line::Limit(at) => outcome = Some(Outcome::Limited(*at)),
                    Line::Error(e) => outcome = Some(Outcome::Failed(e.clone())),
                    Line::Step { .. } => {}
                }
                on_line(l);
            }
        }
    }
    let code = child.wait().ok().and_then(|s| s.code());
    let err = stderr.and_then(|t| t.join().ok()).unwrap_or_default();
    let _ = std::fs::remove_file(&file);
    outcome.unwrap_or_else(|| {
        let why = err
            .lines()
            .map(str::trim)
            .find(|l| !l.is_empty())
            .map_or_else(
                || format!("PowerShell ended with code {}", code.unwrap_or(-1)),
                str::to_owned,
            );
        Outcome::Failed(why)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::modman::ModEntry;

    #[test]
    fn a_disabled_install_says_why() {
        assert_eq!(install_blocked(true, false, None), None);
        assert_eq!(install_blocked(false, true, None), None);
        assert_eq!(
            install_blocked(true, true, None),
            Some(("Busy", "Wait for the game or the download under way to finish".to_owned()))
        );
        let (word, why) = install_blocked(false, false, Some("extras\\MissionSkipper.asi")).unwrap_or_default();
        assert_eq!(word, "File missing");
        assert!(why.starts_with("extras\\MissionSkipper.asi is not in this copy of ViceLarp"), "{why}");
    }

    /// A mod ViceLarp checked but never ran in the game has the library's
    /// Not tested sign, in a row of the list, on the shelf, on its hover
    /// and under Tested only; its hover still says what was checked.
    #[test]
    fn a_checked_mod_not_run_in_the_game_says_not_tested() {
        let named = |n: &str| vetted::VETTED.iter().find(|v| v.name == n).expect("listed");
        assert_eq!(vetted_sign(kerosene()), Sign::Tested);
        for name in ["GG Police", "Mission Skipper", "Meritline", "nocrashcam"] {
            let v = named(name);
            assert_eq!(vetted_sign(v), Sign::NotTested, "{name}");
            let tip = tested_tip(v);
            assert!(tip.starts_with("Not tested: not run in the game yet."), "{tip}");
            assert!(tip.contains(v.tested), "{name}: what was checked stays");
        }
        assert!(!tested_tip(kerosene()).starts_with("Not tested"));
        let text = [
            line(1_489_850_350, "AzaelMew/nocrashcam", "No crash camera", 4, "2026-11-01T00:00:00Z"),
            line(5, "ACDevkit/Kerosene", "The mod menu", 1, "2026-10-01T00:00:00Z"),
        ]
        .join("\n");
        let lib = library(parse(&text));
        let of = |n: &str| lib.iter().find(|e| e.repo.name() == n).expect("found");
        let crashcam = of("nocrashcam");
        assert!(crashcam.vetted.is_some());
        assert_eq!(sign(crashcam, crate::sandboxed::Live::default()), Sign::NotTested);
        assert!(sign_tip(crashcam, Sign::NotTested).starts_with("Not tested: not run in the game yet."));
        assert_eq!(sign(of("Kerosene"), crate::sandboxed::Live::default()), Sign::Tested);
        let tested = Query { tested_only: true, ..Query::default() };
        let names: Vec<&str> = select(&lib, &tested).into_iter().map(|i| lib[i].repo.name()).collect();
        assert_eq!(names, ["Kerosene"]);
    }

    #[test]
    fn the_head_counts_what_is_installed_and_on() {
        use Installed::{No, Off, On};
        assert_eq!(tally([On, No, Off, On, No]), (3, 2));
        assert_eq!(tally([]), (0, 0));
        assert_eq!(head_words(5, 0, 0, 0), "5 checked by ViceLarp · none installed yet");
        assert_eq!(head_words(5, 3, 2, 0), "5 checked by ViceLarp · 3 installed · 2 on");
        assert_eq!(head_words(5, 2, 2, 0), "5 checked by ViceLarp · 2 installed, all on");
        assert_eq!(head_words(5, 2, 0, 0), "5 checked by ViceLarp · 2 installed, all off");
        assert_eq!(head_words(5, 2, 0, 1), "5 checked by ViceLarp · 2 installed, all off · 1 update");
        assert_eq!(head_words(5, 3, 2, 2), "5 checked by ViceLarp · 3 installed · 2 on · 2 updates");
    }

    fn repo(name: &str, description: &str, topics: &[&str]) -> Repo {
        Repo {
            id: 1,
            full_name: name.to_owned(),
            description: description.to_owned(),
            stars: 0,
            license: String::new(),
            pushed: 0,
            fork: false,
            topics: topics.iter().map(|t| (*t).to_owned()).collect(),
            archived: false,
            created: 0,
        }
    }

    fn line(id: u64, name: &str, description: &str, stars: u32, pushed: &str) -> String {
        format!(
            "{id}\t{name}\thttps://github.com/{name}\t{description}\t{stars}\tMIT\t{pushed}\t0\tlarp,mod"
        )
    }

    fn kerosene() -> &'static Vetted {
        vetted::find("ACDevkit/Kerosene", 0).expect("Kerosene is tested")
    }

    // ------------------------------------------------------------ cache ---

    #[test]
    fn a_cache_line_is_read_field_by_field() {
        let r = parse_line(
            "42\tmaker/Palm-Menu\thttps://github.com/maker/Palm-Menu\tA mod menu for larp\t17\tGPL-3.0\t2026-12-08T21:04:11Z\t0\tLarp,Mod-Menu\r",
        )
        .expect("a good line");
        assert_eq!(r.id, 42);
        assert_eq!((r.owner(), r.name()), ("maker", "Palm-Menu"));
        assert_eq!(r.description, "A mod menu for larp");
        assert_eq!(r.stars, 17);
        assert_eq!(r.license_words(), "GPL-3.0");
        assert_eq!(r.pushed, parse_time("2026-12-08T21:04:11Z").unwrap());
        assert!(!r.fork);
        assert_eq!(r.topics, ["larp", "mod-menu"]);
        assert_eq!(r.url(), "https://github.com/maker/Palm-Menu");
    }

    #[test]
    fn bad_cache_lines_are_skipped_and_repeats_kept_once() {
        let good = line(
            7,
            "maker/sunset-trainer",
            "A trainer for larp",
            3,
            "2026-01-02T03:04:05Z",
        );
        let text = [
            good.as_str(),
            "",
            "not a cache line",
            // Too few fields, then too many.
            "8\tmaker/a\thttps://github.com/maker/a\tx\t1\tMIT\t2026-01-01T00:00:00Z\t0",
            "9\tmaker/b\thttps://github.com/maker/b\tx\t1\tMIT\t2026-01-01T00:00:00Z\t0\t\textra",
            // No id, a name GitHub would not give, a page that is not the repository's.
            "0\tmaker/c\thttps://github.com/maker/c\tx\t1\tMIT\t\t0\t",
            "10\tmaker/two words\thttps://github.com/maker/two words\tx\t1\tMIT\t\t0\t",
            "11\tmaker/d\thttps://elsewhere.example/maker/d\tx\t1\tMIT\t\t0\t",
            "12\tmaker\thttps://github.com/maker\tx\t1\tMIT\t\t0\t",
            // Stars and fork that are not numbers or flags.
            "13\tmaker/e\thttps://github.com/maker/e\tx\tmany\tMIT\t\t0\t",
            "14\tmaker/f\thttps://github.com/maker/f\tx\t1\tMIT\t\tperhaps\t",
            // The same repository again (the searches overlap).
            good.as_str(),
            "15\tmaker/g\thttps://github.com/maker/g\t\t0\t\tsoon\ttrue\t",
        ]
        .join("\n");
        let repos = parse(&text);
        let names: Vec<&str> = repos.iter().map(|r| r.full_name.as_str()).collect();
        assert_eq!(names, ["maker/sunset-trainer", "maker/g"]);
        // A time it cannot read is "unknown", not a reason to drop the line.
        assert_eq!(repos[1].pushed, 0);
        assert!(repos[1].fork);
        assert_eq!(repos[1].license_words(), "No licence");
    }

    #[test]
    fn the_list_never_holds_the_key_of_a_file_you_added() {
        let key = format!("{LOCAL_OWNER}/police-mod");
        assert!(valid_full_name(&key), "the key is an owner/name");
        assert!(is_local(&key) && is_local("Local_File/x"));
        assert!(!is_local("maker/police-mod") && !is_local("local_files/x") && !is_local(LOCAL_OWNER));
        // GitHub gives no owner with `_`; a cache line that says so anyway
        // is dropped, so no row (and no GitHub link) carries the key.
        let row = |owner: &str| format!("5\t{owner}/police-mod\thttps://github.com/{owner}/police-mod\tx\t1\tMIT\t\t0\t");
        assert!(parse_line(&row("maker")).is_some(), "the same line with a GitHub owner is read");
        assert!(parse_line(&row(LOCAL_OWNER)).is_none());
    }

    #[test]
    fn descriptions_lose_what_the_fonts_cannot_draw() {
        assert_eq!(
            plain("  \u{1F697} Fast  cars \u{2728}\u{FE0F} for larp "),
            "Fast cars for larp"
        );
        assert_eq!(
            plain("\u{1F1E7}\u{1F1F7} Tradução \u{1F468}\u{200D}\u{1F4BB}"),
            "Tradução"
        );
        assert_eq!(plain("中文 menu → F4"), "中文 menu → F4");
        let r = parse_line(
            "3\tmaker/fast\thttps://github.com/maker/fast\t\u{1F525} Hot mod\t1\t\t\t0\t",
        )
        .unwrap();
        assert_eq!(r.description, "Hot mod");
    }

    #[test]
    fn github_times_are_read_as_seconds_since_1970() {
        assert_eq!(parse_time("1970-01-01T00:00:00Z"), Some(0));
        assert_eq!(parse_time("2000-03-01T00:00:00Z"), Some(951_868_800));
        assert_eq!(parse_time("2024-02-29T12:34:56Z"), Some(1_709_210_096));
        assert_eq!(parse_time("2024-13-01T00:00:00Z"), None);
        assert_eq!(parse_time("2024-01-01T25:00:00Z"), None);
        assert_eq!(parse_time("yesterday"), None);
        assert_eq!(parse_time(""), None);
    }

    #[test]
    fn a_list_missing_or_a_day_old_is_offered_for_refresh() {
        assert!(is_old(None));
        assert!(!is_old(Some(0)));
        assert!(!is_old(Some(MAX_AGE_SECS - 1)));
        assert!(is_old(Some(MAX_AGE_SECS)));
        assert!(is_old(Some(MAX_AGE_SECS * 30)));
    }

    #[test]
    fn the_cache_age_comes_from_its_file() {
        use std::time::Duration;
        let dir = std::env::temp_dir().join(format!("larpcity-modlib-age-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = cache_path(&dir);
        assert!(path.ends_with(CACHE_FILE));
        let _ = std::fs::remove_file(&path);
        assert_eq!(cache_age(&path, std::time::SystemTime::now()), None);
        std::fs::write(&path, "").unwrap();
        let written = std::fs::metadata(&path).unwrap().modified().unwrap();
        assert_eq!(
            cache_age(&path, written + Duration::from_secs(90)),
            Some(90)
        );
        assert_eq!(
            cache_age(&path, written + Duration::from_secs(MAX_AGE_SECS + 5)),
            Some(MAX_AGE_SECS + 5)
        );
        // A clock set back reads as fresh, not as an error.
        assert_eq!(cache_age(&path, written - Duration::from_secs(60)), Some(0));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    // ----------------------------------------------------------- filter ---

    #[test]
    fn mods_for_the_game_are_kept() {
        for r in [
            repo(
                "maker/sunset-trainer",
                "A trainer for larp: god mode, teleports and a vehicle spawner.",
                &[],
            ),
            repo(
                "maker/neon-radio",
                "Your own playlist on the in-game radio, as a ViceHook plugin",
                &[],
            ),
            repo(
                "maker/palm-menu",
                "Mod menu for LarpCity, F8 to open",
                &["larp"],
            ),
            repo("maker/pier-camera", "Free camera for larp story mode", &[]),
            repo(
                "maker/tidal-teleports",
                "Kerosene addon with 300 more teleports",
                &[],
            ),
            repo(
                "maker/vise-weather",
                "A VISE plugin that changes the weather",
                &[],
            ),
            repo(
                "maker/shvi-tools",
                "Script Hook VI scripts: a speedometer and a trip meter",
                &[],
            ),
            // A mod that comes with its own installer is still a mod.
            repo(
                "maker/marina-mod",
                "A larp mod and its launcher, one dll",
                &[],
            ),
        ] {
            assert_eq!(verdict(&r), Verdict::Mod, "{}", r.full_name);
        }
    }

    #[test]
    fn larp_itself_its_builds_and_launchers_are_not_mods() {
        let mut forked = repo("maker/palm-menu", "Mod menu for LarpCity", &[]);
        forked.fork = true;
        for r in [
            forked,
            repo("LarpCity/anything", "A mod menu", &["larp"]),
            repo(
                "maker/friendly-launcher",
                "A friendly launcher for LarpCity",
                &[],
            ),
            repo("maker/larp-port", "LarpCity port for another system", &[]),
            repo(
                "maker/larp-rdna",
                "LARP AMD build tuned for RDNA 2 cards",
                &[],
            ),
            repo(
                "maker/larp-fsr",
                "larp with FSR frame generation and a mod menu",
                &["larpcity"],
            ),
            repo(
                "maker/larp-guide",
                "Settings guide for larp on a laptop, build 1.0.2.1",
                &[],
            ),
            repo(
                "maker/larp-emu",
                "An emulator front end for the Xbox Series build",
                &[],
            ),
            repo("maker/larp-amd", "Community build for older cards", &[]),
        ] {
            assert_eq!(verdict(&r), Verdict::Runtime, "{}", r.full_name);
        }
    }

    #[test]
    fn other_worlds_larp_and_other_games_are_left_out() {
        for r in [
            // Live-action role-play.
            repo(
                "guild/larp-costumes",
                "Costume tracker for our live action larp weekend",
                &[],
            ),
            repo(
                "guild/LARP-HACK",
                "A hacking puzzle for role play events",
                &[],
            ),
            repo("club/larp-mod", "A mod for our larp club website", &[]),
            // Other games' "larp" mods.
            repo(
                "dev/larp-events",
                "Larp events mod for Hearts of Iron IV",
                &[],
            ),
            repo("dev/larp-eu", "Larp flavour mod", &["eu4"]),
            repo("dev/larp-vic", "Victoria 2 larp mod", &[]),
            repo("dev/osta-larp", "Osta co-op larp mod", &[]),
            repo("dev/larp-rhythm", "Muse Dash larp chart mod", &[]),
            repo("dev/larp-pals", "Cobblemon larp mod", &[]),
            repo("dev/larp-track", "polytrack larp mod", &[]),
            // Other tools that say "larp" or "trainer".
            repo("dev/larp-ears", "LARP ear trainer for relative pitch", &[]),
            // Nothing that points at larp, or nothing said at all.
            repo("dev/space-trainer", "A trainer for a space game", &[]),
            repo("dev/vicehook", "", &[]),
            // Not something to point players at.
            repo("dev/larp-unlock", "DLC unlocker for larp", &[]),
        ] {
            assert_eq!(verdict(&r), Verdict::OffTopic, "{}", r.full_name);
        }
    }

    #[test]
    fn whole_words_are_matched_as_whole_words() {
        assert!(has("a vim plugin", "=vim"));
        assert!(!has("vimenu for larp", "=vim"));
        assert!(has("the vr mod", "=vr"));
        assert!(!has("over the river", "=vr"));
        assert!(has("menus galore", "<menu"));
        assert!(!has("submenus", "<menu"));
        assert!(has("submenus", "menu"));
    }

    // ------------------------------------------------------- categories ---

    #[test]
    fn each_mod_gets_one_category() {
        for (r, want) in [
            (
                repo("maker/neon-vr", "Play larp in VR with OpenXR", &[]),
                Category::Vr,
            ),
            (
                repo(
                    "maker/sunset-coop",
                    "Two player co-op for larp story mode",
                    &[],
                ),
                Category::Coop,
            ),
            // The narrow category before the broad: a co-op menu is co-op.
            (
                repo("maker/coop-menu", "Co-op mod menu for larp", &[]),
                Category::Coop,
            ),
            (
                repo("maker/larp-ptbr", "Tradução para português do larp", &[]),
                Category::Translations,
            ),
            (
                repo(
                    "maker/larp-trophies",
                    "Achievements and playtime for larp",
                    &[],
                ),
                Category::Achievements,
            ),
            (
                repo("maker/vicehook", "The plugin loader", &[]),
                Category::Hooks,
            ),
            (
                repo("maker/tiny-loader", "An ASI loader for larp", &[]),
                Category::Hooks,
            ),
            (
                repo("maker/palm-menu", "Something for larp", &[]),
                Category::Menus,
            ),
            (
                repo("maker/larp-thing", "A trainer for larp", &[]),
                Category::Menus,
            ),
            (
                repo(
                    "maker/larp-radio-plus",
                    "More stations on the in-game radio",
                    &[],
                ),
                Category::Audio,
            ),
            (
                repo("maker/larp-presence", "Discord rich presence for larp", &[]),
                Category::Tools,
            ),
            (
                repo("maker/larp-fpcam", "First person camera for larp", &[]),
                Category::Camera,
            ),
            (
                repo("maker/larp-police", "Police jobs for larp story mode", &[]),
                Category::World,
            ),
            (
                repo(
                    "maker/larp-gearbox",
                    "Manual gearbox for every vehicle",
                    &[],
                ),
                Category::Vehicles,
            ),
            (
                repo(
                    "maker/larp-wardrobe",
                    "Save outfits for the protagonist",
                    &[],
                ),
                Category::Characters,
            ),
            (
                repo("maker/larp-speedo", "A speedometer overlay", &[]),
                Category::Hud,
            ),
            (
                repo("maker/larp-zombies", "Zombie outbreak missions", &[]),
                Category::World,
            ),
            (
                repo("maker/larp-saves", "A save editor", &[]),
                Category::Tools,
            ),
            (
                repo("maker/larp-misc", "Something for larp", &[]),
                Category::Other,
            ),
        ] {
            assert_eq!(category(&r), want, "{}", r.full_name);
        }
        let labels: std::collections::HashSet<&str> =
            Category::ALL.iter().map(|c| c.label()).collect();
        assert_eq!(labels.len(), Category::ALL.len());
    }

    // ------------------------------------------------------------ needs ---

    #[test]
    fn what_a_mod_needs_is_read_from_its_words() {
        for (r, want) in [
            (
                repo(
                    "maker/tidal-teleports",
                    "Kerosene addon with more teleports (needs ViceHook)",
                    &[],
                ),
                Needs::Kerosene,
            ),
            (
                repo("maker/neon-radio", "A ViceHook plugin for the radio", &[]),
                Needs::ViceHook,
            ),
            (
                repo("maker/neon-radio", "A plugin for the radio", &["vicehook"]),
                Needs::ViceHook,
            ),
            (
                repo("maker/shvi-speedo", "Needs Script Hook VI", &[]),
                Needs::ScriptHookVi,
            ),
            (
                repo(
                    "maker/vise-weather",
                    "A VISE plugin that changes the weather",
                    &[],
                ),
                Needs::Vise,
            ),
            // "advise" is not VISE.
            (
                repo("maker/larp-tips", "Advise players to save often", &[]),
                Needs::Unknown,
            ),
            (
                repo("maker/marina", "One DLL: drop it in mods and play", &[]),
                Needs::DropIn,
            ),
            (
                repo("maker/marina", "Copy marina.asi into the mods folder", &[]),
                Needs::DropIn,
            ),
            // A hook or loader is what the others need, and needs nothing itself.
            (
                repo("maker/vicehook", "ViceHook itself", &[]),
                Needs::DropIn,
            ),
            (
                repo("maker/larp-thing", "A trainer for larp", &[]),
                Needs::Unknown,
            ),
        ] {
            assert_eq!(needs(&r), want, "{}: {}", r.full_name, r.description);
        }
        for n in [
            Needs::DropIn,
            Needs::ViceHook,
            Needs::ScriptHookVi,
            Needs::Vise,
            Needs::Kerosene,
            Needs::Unknown,
        ] {
            assert!(!n.label().is_empty() && !n.about().is_empty());
        }
    }

    // --------------------------------------------------- tested or not ---

    #[test]
    fn tested_is_v2s_own_record_and_nothing_else() {
        // V2's record, matched by name in any case.
        let e = Entry::of(repo("acdevkit/KEROSENE", "A mod menu", &[]));
        assert!(e.tested());
        assert!(same(e.vetted.unwrap(), kerosene()));
        assert_eq!(e.needs, Needs::of_vetted(kerosene().needs));
        // A look-alike name, a fork's owner, or the words "tested" are not.
        for name in [
            "acdevkit/kerosene-plus",
            "someone/Kerosene",
            "maker/tested-menu",
        ] {
            let e = Entry::of(repo(name, "Tested and safe Kerosene addon", &[]));
            assert!(!e.tested(), "{name}");
            assert!(e.vetted.is_none());
        }
    }

    #[test]
    fn the_library_keeps_mods_and_every_tested_one() {
        let text = [
            line(
                1,
                "maker/sunset-trainer",
                "A trainer for larp: teleports and a vehicle spawner",
                5,
                "2026-11-01T00:00:00Z",
            ),
            line(
                2,
                "guild/larp-costumes",
                "Costume tracker for our live action larp weekend",
                50,
                "2026-11-01T00:00:00Z",
            ),
            line(
                3,
                "maker/larp-launcher",
                "A friendly launcher for larp",
                40,
                "2026-11-01T00:00:00Z",
            ),
            line(
                4,
                "maker/neon-radio",
                "Your own playlist on the in-game radio, a ViceHook plugin",
                9,
                "2026-12-01T00:00:00Z",
            ),
            // Tested, kept even with no words to go by.
            line(5, "ACDevkit/Kerosene", "", 1, "2026-10-01T00:00:00Z"),
        ]
        .join("\n");
        let lib = library(parse(&text));
        let names: Vec<&str> = lib.iter().map(|e| e.repo.full_name.as_str()).collect();
        assert_eq!(
            names,
            [
                "maker/neon-radio",
                "maker/sunset-trainer",
                "ACDevkit/Kerosene"
            ]
        );
        assert_eq!(lib.iter().filter(|e| e.tested()).count(), 1);

        // The shelf has every tested mod, found or not.
        let shelf = shelf(&lib);
        assert_eq!(shelf.len(), vetted::VETTED.len());
        let (v, at) = shelf[0];
        assert!(same(v, &vetted::VETTED[0]));
        assert_eq!(at, Some(2));
        assert!(
            shelf
                .iter()
                .filter(|(v, _)| v.repo.is_empty())
                .all(|(_, at)| at.is_none())
        );
    }

    #[test]
    fn the_list_is_searched_filtered_and_sorted() {
        let text = [
            line(
                1,
                "maker/sunset-trainer",
                "A trainer for larp: teleports and a vehicle spawner",
                5,
                "2026-11-01T00:00:00Z",
            ),
            line(
                2,
                "maker/neon-radio",
                "Your own playlist on the in-game radio, a ViceHook plugin",
                9,
                "2026-12-01T00:00:00Z",
            ),
            line(
                3,
                "maker/Amber-menu",
                "A mod menu for larp",
                2,
                "2026-12-05T00:00:00Z",
            ),
            line(
                5,
                "ACDevkit/Kerosene",
                "The mod menu",
                1,
                "2026-10-01T00:00:00Z",
            ),
        ]
        .join("\n");
        let lib = library(parse(&text));
        let names = |q: &Query| -> Vec<&str> {
            select(&lib, q)
                .into_iter()
                .map(|i| lib[i].repo.name())
                .collect()
        };

        assert_eq!(
            names(&Query::default()),
            ["neon-radio", "sunset-trainer", "Amber-menu", "Kerosene"]
        );
        let by = |sort| Query {
            sort,
            ..Query::default()
        };
        assert_eq!(
            names(&by(Sort::Updated)),
            ["Amber-menu", "neon-radio", "sunset-trainer", "Kerosene"]
        );
        assert_eq!(
            names(&by(Sort::Name)),
            ["Amber-menu", "Kerosene", "neon-radio", "sunset-trainer"]
        );
        // Every word must be there, in any case.
        let text = |t: &str| Query {
            text: t.into(),
            ..Query::default()
        };
        assert_eq!(names(&text("MENU larp")), ["Amber-menu", "Kerosene"]);
        assert_eq!(names(&text("amber MENU")), ["Amber-menu"]);
        assert_eq!(names(&text("vicehook")), ["neon-radio"]);
        assert!(names(&text("nothing like this")).is_empty());
        let menus = Query {
            category: Some(Category::Menus),
            ..Query::default()
        };
        assert_eq!(names(&menus), ["sunset-trainer", "Amber-menu", "Kerosene"]);
        let tested = Query {
            tested_only: true,
            ..Query::default()
        };
        assert_eq!(names(&tested), ["Kerosene"]);

        let counts = counts(&lib);
        assert_eq!(counts.len(), Category::ALL.len());
        assert_eq!(counts.iter().map(|(_, n)| n).sum::<usize>(), lib.len());
    }

    // ---------------------------------------------------------- actions ---

    #[test]
    fn a_mod_v2_has_not_checked_never_offers_an_install() {
        for installed in [Installed::No, Installed::On, Installed::Off] {
            assert_eq!(
                actions(None, installed, true),
                [Action::OpenPage, Action::CopyLink]
            );
            assert!(actions(None, installed, false).is_empty());
        }
        // Through the library too: whatever its words say.
        let text = [
            line(
                1,
                "maker/sunset-trainer",
                "A tested, safe trainer for larp: one click install",
                5,
                "",
            ),
            line(
                2,
                "maker/Kerosene",
                "Kerosene addon, tested by ViceLarp",
                5,
                "",
            ),
        ]
        .join("\n");
        for e in library(parse(&text)) {
            assert!(!e.tested(), "{}", e.repo.full_name);
            for installed in [Installed::No, Installed::On, Installed::Off] {
                let offered = actions(e.vetted, installed, true);
                assert!(
                    offered
                        .iter()
                        .all(|a| matches!(a, Action::OpenPage | Action::CopyLink)),
                    "{}: {offered:?}",
                    e.repo.full_name
                );
            }
        }
    }

    #[test]
    fn a_tested_mod_installs_switches_and_reinstalls() {
        let k = Some(kerosene());
        assert_eq!(
            actions(k, Installed::No, true),
            [Action::Install, Action::OpenPage, Action::CopyLink]
        );
        assert_eq!(
            actions(k, Installed::On, true),
            [
                Action::Switch(false),
                Action::Reinstall,
                Action::OpenPage,
                Action::CopyLink
            ]
        );
        assert_eq!(
            actions(k, Installed::Off, false),
            [Action::Switch(true), Action::Reinstall]
        );
    }

    #[test]
    fn a_tested_mods_files_are_found_in_the_mods_folders() {
        let entry = |display: &str, enabled: bool| ModEntry {
            display: display.to_owned(),
            path: PathBuf::from(if enabled {
                display.to_owned()
            } else {
                format!("{display}.off")
            }),
            enabled,
        };
        let mods = [
            entry("Kerosene.asi", true),
            entry("GG-Extras.asi", false),
            entry("other.dll", true),
        ];
        let found = files_of(kerosene(), &mods);
        assert_eq!(found, [mods[0].clone()]);
        assert_eq!(installed(&found), Installed::On);
        assert_eq!(installed(&files_of(kerosene(), &mods[1..])), Installed::No);
        for v in vetted::VETTED {
            let root = Path::new("larp");
            match v.source {
                vetted::Source::Extras(files) | vetted::Source::ExtrasMods(files) => {
                    let found = files_of(v, &mods);
                    let want: Vec<&ModEntry> = files
                        .iter()
                        .filter_map(|f| crate::modman::find(&mods, f))
                        .collect();
                    assert_eq!(found.iter().collect::<Vec<_>>(), want, "{}", v.name);
                    let srcs = extras_sources(v, root).expect("from the zip");
                    assert_eq!(srcs.len(), files.len());
                    assert!(srcs.iter().all(|p| p.starts_with(root.join("extras"))));
                }
                vetted::Source::Fetch(_) => assert!(extras_sources(v, root).is_none()),
            }
        }
        let gg = vetted::VETTED
            .iter()
            .find(|v| v.source == vetted::Source::Extras(&["GG-Extras.asi"]));
        if let Some(gg) = gg {
            assert_eq!(installed(&files_of(gg, &mods)), Installed::Off);
        }
    }

    #[test]
    fn the_signs_say_what_was_checked_or_that_nothing_was() {
        let k = kerosene();
        let tip = tested_tip(k);
        assert!(tip.starts_with(k.tested));
        assert!(tip.contains(k.what) && tip.contains(k.keys));
        assert_eq!(
            NOT_TESTED_TIP,
            "Not checked by ViceLarp. Read its code and releases before running anything from it."
        );
    }

    // ----------------------------------------------------------- script ---

    #[test]
    fn the_script_asks_politely_and_writes_the_cache_whole() {
        let s = script();
        for p in ["@QUERIES@", "@GAP@", "@MAX@"] {
            assert!(!s.contains(p), "{p}");
        }
        for q in QUERIES {
            assert!(s.contains(&format!("'{q}'")), "{q}");
        }
        assert!(s.contains("https://api.github.com/search/repositories?q="));
        assert!(s.contains("&per_page=100&page="));
        assert!(s.contains("'User-Agent' = 'ViceLarp-launcher'"));
        assert!(s.contains("'Accept' = 'application/vnd.github+json'"));
        // No account: nothing that would carry a token or the player's name.
        assert!(!s.contains("Authorization") && !s.contains("USERNAME") && !s.contains("$env:"));
        // The gap and the most searches (held to GitHub's limit where they are set).
        assert!(
            s.contains(&format!("$gap = {GAP_SECS}")) && s.contains("Start-Sleep -Seconds $gap")
        );
        assert!(
            s.contains(&format!("$max = {MAX_REQUESTS}")) && s.contains("$plan.Count -lt $max")
        );
        // Stops at the limit and says when it resets.
        assert!(s.contains("X-RateLimit-Reset") && s.contains("Say \"LIMIT $reset\""));
        // Into a `.part` file first, then over the cache in one step.
        assert!(s.contains("$part = \"$To.part\""));
        assert!(s.contains("[IO.File]::Replace($part, $To"));
        assert!(s.contains("[IO.File]::Move($part, $To)"));
        // One cache line has the fields `parse_line` reads, in its order.
        assert!(s.contains("[string]$it.id, (Flat $it.full_name), (Flat $it.html_url), (Flat $it.description), [string]$it.stargazers_count, $license, (Flat $pushed), $fork, $topics"));
    }

    #[test]
    fn the_scripts_lines_are_followed() {
        assert_eq!(
            parse_script_line("STEP 7 22 larp mod"),
            Some(Line::Step { n: 7, of: 22 })
        );
        assert_eq!(parse_script_line("SAVED 532\r"), Some(Line::Saved(532)));
        assert_eq!(
            parse_script_line("LIMIT 1765400000"),
            Some(Line::Limit(Some(1_765_400_000)))
        );
        assert_eq!(parse_script_line("LIMIT "), Some(Line::Limit(None)));
        assert_eq!(
            parse_script_line("ERROR The remote name could not be resolved"),
            Some(Line::Error("The remote name could not be resolved".into()))
        );
        assert_eq!(parse_script_line("STEP seven"), None);
        assert_eq!(parse_script_line("WARNING: something"), None);
        assert_eq!(parse_script_line(""), None);

        let mut s = Status {
            busy: true,
            ..Status::default()
        };
        s.follow(Line::Step { n: 1, of: 20 });
        s.follow(Line::Step { n: 2, of: 21 });
        assert_eq!((s.step, s.of, s.outcome.clone()), (2, 21, None));
        s.follow(Line::Limit(Some(9)));
        assert_eq!(s.outcome, Some(Outcome::Limited(Some(9))));
        s.follow(Line::Saved(3));
        assert_eq!(s.outcome, Some(Outcome::Saved(3)));
    }

    #[test]
    fn a_cache_line_may_say_archived_and_when_it_was_made() {
        let base = line(7, "maker/sunset", "A trainer for larp", 3, "2026-01-02T03:04:05Z");
        let r = parse_line(&base).unwrap();
        assert_eq!((r.archived, r.created), (false, 0));
        let r = parse_line(&format!("{base}\t1\t2024-02-29T12:34:56Z")).unwrap();
        assert_eq!((r.archived, r.created), (true, 1_709_210_096));
        let r = parse_line(&format!("{base}\t0\t")).unwrap();
        assert_eq!((r.archived, r.created), (false, 0));
        assert!(parse_line(&format!("{base}\tperhaps\t")).is_none());
        assert!(parse_line(&format!("{base}\t1")).is_none());
        assert!(script().contains("$archived, (Flat $created)"));
    }

    #[test]
    fn what_a_mod_needs_is_met_only_when_it_is_there_and_on() {
        let m = |name: &str, on: bool| ModEntry { display: name.into(), path: PathBuf::from(name), enabled: on };
        let mods = [m("Kerosene.asi", true), m("ViceHook.dll", false), m("scripthookvi.dll", true)];
        assert_eq!(need_met(Needs::DropIn, &mods), None);
        assert_eq!(need_met(Needs::Unknown, &mods), None);
        assert_eq!(need_met(Needs::Kerosene, &mods), Some(true));
        assert_eq!(need_met(Needs::ViceHook, &mods), Some(false));
        assert_eq!(need_met(Needs::ScriptHookVi, &mods), Some(true));
        assert_eq!(need_met(Needs::Vise, &mods), Some(false));
        assert_eq!(need_met(Needs::Kerosene, &[]), Some(false));
        // Only the kinds whose place is known install from here.
        assert_eq!(place(Needs::Kerosene), Some("mods\\"));
        assert_eq!(place(Needs::ScriptHookVi), None);
        assert_eq!(place(Needs::Vise), None);
    }

    #[test]
    fn the_rows_in_view_follow_an_open_panel() {
        // Ten rows of 100; nothing open: rows 2..=4 for 250..450.
        assert_eq!(rows_in_view(250.0, 450.0, 10, 100.0, &[]), (2, 5, 200.0, 500.0));
        // A panel of 300 under row 1: row 2 now starts at 500.
        assert_eq!(rows_in_view(250.0, 450.0, 10, 100.0, &[(1, 300.0)]), (1, 2, 100.0, 800.0));
        assert_eq!(rows_in_view(550.0, 750.0, 10, 100.0, &[(1, 300.0)]), (2, 5, 500.0, 500.0));
        // Above, below and empty lists.
        assert_eq!(rows_in_view(-500.0, -100.0, 10, 100.0, &[]), (0, 0, 0.0, 1000.0));
        assert_eq!(rows_in_view(5000.0, 6000.0, 10, 100.0, &[]), (10, 10, 1000.0, 0.0));
        assert_eq!(rows_in_view(0.0, 100.0, 0, 100.0, &[(3, 50.0)]), (0, 0, 0.0, 0.0));
        // Every row is drawn once across a scroll, whatever is open.
        let extras = [(3, 120.0), (7, 40.0)];
        let (a, b, above, _) = rows_in_view(0.0, 400.0, 10, 100.0, &extras);
        let (c, _, above2, _) = rows_in_view(400.0, 800.0, 10, 100.0, &extras);
        assert_eq!((a, above), (0, 0.0));
        assert!(c <= b && above2 <= 400.0);
    }

    #[test]
    fn installed_and_has_a_download_filter_by_what_the_page_knows() {
        let text = [line(1, "maker/larp-menu", "A mod menu for larp", 5, ""), line(2, "maker/larp-radio", "A radio mod for larp", 3, "")].join("\n");
        let entries = library(parse(&text));
        assert_eq!(entries.len(), 2);
        let known = |e: &Entry| Known { installed: e.repo.id == 2, download: e.repo.id == 1 };
        let q = Query { installed_only: true, ..Query::default() };
        assert_eq!(select_with(&entries, &q, known), [1]);
        let q = Query { download_only: true, ..Query::default() };
        assert_eq!(select_with(&entries, &q, known), [0]);
        let q = Query { download_only: true, installed_only: true, ..Query::default() };
        assert_eq!(select_with(&entries, &q, known), Vec::<usize>::new());
        assert_eq!(select(&entries, &Query::default()).len(), 2);
    }
}
