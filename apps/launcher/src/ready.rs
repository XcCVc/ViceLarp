//! The Play page's ready check: what a start needs that the launcher can see
//! before it starts (Microsoft's Direct3D 12 runtime beside `larp.exe`, the
//! upscaler's files when one is picked, the game's install folder, virtual
//! memory and disk), and the two downloads it can do for the player.
//!
//! The checks follow the preflight of Androtim/MiniXS-Launcher, and the
//! downloads MiniXS's `get-d3d12` and `get-fsr` (both GPL-3.0-or-later): the
//! same pinned packages, checked against the same SHA-256 sums. Nothing is
//! bundled: the files come from Microsoft (nuget.org) and AMD (the
//! FidelityFX SDK's signed binaries on GitHub) when the player asks, with
//! their licences saved beside them.

use std::path::{Path, PathBuf};

/// How a check came out, worst last.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Level {
    Ok,
    /// Worth knowing, nothing to fix.
    Note,
    Warn,
    Bad,
}

/// A download the launcher can do to fix a check.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fetch {
    /// Microsoft's Agility SDK runtime 1.620.2 into `D3D12\` beside `larp.exe`.
    Agility,
    /// AMD's FidelityFX SDK 2.4.0 DX12 runtime into the FSR folder.
    Fsr,
    /// The Kerosene mod menu (0.10.1-alpha, larp zip) into `mods\`: ViceHook,
    /// Kerosene and its data folder only (Mod Manager, not a ready check).
    Kerosene,
    /// Meritline 1.1.0, SumoNoir's achievement overlay (MIT): its author's
    /// release `Achievements.dll` into `mods\`, pinned by size and SHA-256,
    /// with its licence in `mods\Meritline\` (mod library, not a ready check).
    Meritline,
    /// Tetn_5's Arabic localization (v0.5): its release zip, pinned by
    /// size and SHA-256, of which only the strings pack and the four fonts
    /// (each pinned too) and its README go into `arabic\` beside `bin\`,
    /// where larp's `game_text` option reads them. Never its scripts.
    Arabic,
}

impl Fetch {
    pub fn label(self) -> &'static str {
        match self {
            Fetch::Agility => "Direct3D 12 runtime",
            Fetch::Fsr => "AMD FSR files",
            Fetch::Kerosene => "Kerosene",
            Fetch::Meritline => "Meritline",
            Fetch::Arabic => "Arabic pack",
        }
    }
}

/// The check that names the FSR versions AMD's runtime offers on the card
/// (`crate::fsrprobe`). Passed, it shows as a line of its own, not only as a
/// chip: the versions are what it is there to say.
pub const FSR_VERSIONS: &str = "FSR versions";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Check {
    pub level: Level,
    pub title: &'static str,
    pub text: String,
    pub fetch: Option<Fetch>,
}

/// The Agility SDK version larp is built for (`apps/larp/src/agility.rs`).
pub const AGILITY: u32 = 620;

/// What the checks look at, gathered off the window's thread.
#[derive(Clone, Debug, Default)]
pub struct Facts {
    /// The game's executable, when it is there.
    pub game_exe: Option<PathBuf>,
    /// `MicrosoftGame.config` beside it (an install folder has one).
    pub game_config: bool,
    /// `D3D12\D3D12Core.dll` beside `larp.exe`: `None` when missing,
    /// `Some(None)` when it is no Agility SDK runtime, else its version.
    pub agility: Option<Option<u32>>,
    pub fsr_dir: PathBuf,
    pub fsr_found: bool,
    /// The files are there but are not AMD's signed FidelityFX SDK
    /// [`FSR_SDK`] set ([`fsr_sdk_at`]): another release or a changed copy.
    pub fsr_other: bool,
    /// FSR picked for upscaling or frame generation.
    pub fsr_picked: bool,
    pub dlss_dir: PathBuf,
    pub dlss_found: bool,
    pub dlss_picked: bool,
    pub amd: bool,
    /// Commit (page file plus RAM) available and its limit, in bytes.
    pub commit: Option<(u64, u64)>,
    pub series_s: bool,
    /// Free bytes on the drive of the Larp folder (the shader cache).
    pub disk_free: Option<u64>,
    /// Free bytes on the drive of the data folder (the saves), when it is
    /// another drive than the Larp folder's (the disk guard).
    pub saves_free: Option<u64>,
    /// The data folder larp will use (`crate::saves::data_dir`).
    pub data_dir: PathBuf,
    /// Whether it holds saves of any title.
    pub saves_here: bool,
    /// Saves outside it, looked for only when it has none.
    pub saves_elsewhere: Vec<crate::saves::Elsewhere>,
    /// The game text the title's F10 settings pick (`crate::gametext`
    /// index: 0 English, else Arabic in a font) and whether the pack is in
    /// `arabic\`.
    pub game_text: usize,
    pub arabic_installed: bool,
    /// Whether larp.exe is a build that reads the pack (none: not known).
    pub larp_reads_arabic: Option<bool>,
    /// What AMD's FSR runtime offers on the card, as the FSR pre-check
    /// found it (`crate::fsrprobe`), and whether the card is an RX 9000.
    /// Filled in by the window, not by [`gather`].
    pub fsr_offered: crate::fsrprobe::Shown,
    pub rdna4: bool,
    /// What the mod keys check says of the mods' keys that clash with
    /// another key (`crate::modkeys`), none without a clash or with mods off.
    pub mod_keys: Option<String>,
    /// What it says of a mod that is on twice under two names.
    pub mod_twins: Option<String>,
    /// The game file check against the list kept after the last good run
    /// (`crate::gamefiles`), none without one.
    pub game_files: Option<crate::gamefiles::Verdict>,
}

const GB: u64 = 1 << 30;

/// Commit below which a long session can run out (MiniXS-Launcher's
/// thresholds): a Series S profile needs less than a Series X one.
pub fn commit_needed(series_s: bool) -> u64 {
    if series_s { 18 * GB } else { 26 * GB }
}

fn gb(bytes: u64) -> String {
    format!("{:.1} GB", bytes as f64 / GB as f64)
}

pub fn checks(f: &Facts) -> Vec<Check> {
    let mut out = Vec::new();
    let mut add = |level, title, text: String, fetch| {
        out.push(Check {
            level,
            title,
            text,
            fetch,
        })
    };

    if let Some(exe) = &f.game_exe
        && !f.game_config
    {
        let name = exe
            .file_name()
            .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
        add(
            Level::Warn,
            "Game folder",
            format!(
                "No MicrosoftGame.config beside {name}: pick the game's install folder (the one the \
                 store installed, usually ending in Content), not a copy of the executable."
            ),
            None,
        );
    }

    match f.agility {
        Some(Some(AGILITY)) => add(
            Level::Ok,
            "Direct3D 12 runtime",
            format!("Agility SDK 1.{AGILITY} beside larp.exe."),
            None,
        ),
        Some(Some(v)) => add(
            Level::Warn,
            "Direct3D 12 runtime",
            format!(
                "Agility SDK 1.{v} beside larp.exe: larp asks Windows for that version, but it is \
                 built for 1.{AGILITY}."
            ),
            Some(Fetch::Agility),
        ),
        Some(None) => add(
            Level::Bad,
            "Direct3D 12 runtime",
            "D3D12\\D3D12Core.dll beside larp.exe is not Microsoft's Agility SDK runtime.".into(),
            Some(Fetch::Agility),
        ),
        None => add(
            Level::Warn,
            "Direct3D 12 runtime",
            format!(
                "No D3D12\\D3D12Core.dll beside larp.exe: larp falls back to Windows' own Direct3D \
                 12, which on Windows 10 stops at Shader Model 6.5. Get Agility SDK 1.{AGILITY} \
                 (Microsoft, about 35 MB)."
            ),
            Some(Fetch::Agility),
        ),
    }

    let fsr_dir = f.fsr_dir.display();
    match (f.fsr_found, f.fsr_picked, f.amd) {
        // (Only where FSR is picked or the card is a Radeon is the checked set worth a fetch.)
        (true, picked, amd) if f.fsr_other && (picked || amd) => add(
            Level::Note,
            "AMD FSR",
            format!(
                "The FidelityFX files in {fsr_dir} are not AMD's signed SDK {FSR_SDK} set (another \
                 release, or changed). larp uses them as they are; Get it puts the checked {FSR_SDK} \
                 set in and keeps these in a previous-<date> folder there."
            ),
            Some(Fetch::Fsr),
        ),
        (true, _, _) if f.fsr_other => add(
            Level::Ok,
            "AMD FSR",
            format!("FidelityFX files in {fsr_dir} (another set than AMD's signed SDK {FSR_SDK})."),
            None,
        ),
        (true, _, _) => add(
            Level::Ok,
            "AMD FSR",
            format!("AMD FidelityFX SDK {FSR_SDK} runtime in {fsr_dir} (checked)."),
            None,
        ),
        (false, true, _) => add(
            Level::Warn,
            "AMD FSR",
            format!(
                "FSR is picked but {fsr_dir} has no amd_fidelityfx_loader_dx12.dll, so FSR is \
                 unavailable. Get AMD's FidelityFX SDK 2.4.0 runtime (about 90 MB)."
            ),
            Some(Fetch::Fsr),
        ),
        (false, false, true) => add(
            Level::Note,
            "AMD FSR",
            "Not installed. Your Radeon upscales and generates frames best with FSR.".into(),
            Some(Fetch::Fsr),
        ),
        (false, false, false) => {}
    }
    // What AMD's runtime offers on this card, asked before the game starts:
    // with the files in place, where FSR is of use.
    if f.fsr_found
        && (f.fsr_picked || f.amd)
        && let Some((level, text)) = crate::fsrprobe::ready_line(&f.fsr_offered, f.rdna4, f.fsr_picked)
    {
        add(level, FSR_VERSIONS, text, None);
    }

    if f.dlss_picked && !f.dlss_found {
        add(
            Level::Warn,
            "NVIDIA DLSS",
            format!(
                "DLSS is picked but {} has no nvngx_dlss.dll: copy bin\\dlss\\ from a LarpCity \
                 FULL package, or pick another upscaler.",
                f.dlss_dir.display()
            ),
            None,
        );
    }

    if let Some((free, limit)) = f.commit {
        let need = commit_needed(f.series_s);
        if free < need {
            add(
                Level::Warn,
                "Virtual memory",
                format!(
                    "{} free of a {} commit limit, under the {} a long session can use: let \
                     Windows manage the page file (System > About > Advanced system settings > \
                     Performance > Virtual memory) to avoid out-of-memory crashes.",
                    gb(free),
                    gb(limit),
                    gb(need)
                ),
                None,
            );
        } else {
            add(
                Level::Ok,
                "Virtual memory",
                format!("{} free of {}.", gb(free), gb(limit)),
                None,
            );
        }
    }

    if f.game_text > 0 {
        let font = crate::gametext::CHOICES[f.game_text.min(crate::gametext::CHOICES.len() - 1)]
            .1
            .trim_start_matches("Arabic · ");
        if f.larp_reads_arabic == Some(false) {
            add(
                Level::Note,
                "Game text",
                format!(
                    "Arabic in {font} is picked, but this larp.exe was built before Arabic game text, \
                     so the game stays in English until a ViceLarp build that has it. The choice{} \
                     stays.",
                    if f.arabic_installed { " and the pack" } else { "" }
                ),
                (!f.arabic_installed).then_some(Fetch::Arabic),
            );
        } else if f.arabic_installed {
            add(Level::Ok, "Game text", format!("Arabic, in {font}."), None);
        } else {
            add(
                Level::Warn,
                "Game text",
                format!(
                    "Arabic in {font} is picked, but the Arabic pack is not in arabic\\, so the game \
                     stays in English. Get it: Tetn_5's release, about 19 MB, every file checked."
                ),
                Some(Fetch::Arabic),
            );
        }
    }

    if !f.saves_here {
        use crate::saves::Elsewhere;
        let data = f.data_dir.display();
        match f.saves_elsewhere.first() {
            Some(Elsewhere::LarpFolder(folder)) => add(
                Level::Warn,
                "Saves",
                format!(
                    "No saves in {data}, but {} has saves: this launcher is not in the folder you \
                     played from. Close it, copy everything in this folder into {} (Replace), and \
                     start ViceLarp.exe there: your saves and compiled shaders are picked up as they \
                     are. Nothing is deleted either way. Or press \"Find my saves\" (Tools > \
                     Saves): it copies them into this folder for you, after a backup.",
                    folder.join("data").display(),
                    folder.display()
                ),
                None,
            ),
            Some(Elsewhere::LarpDefault(dir)) => add(
                Level::Warn,
                "Saves",
                format!(
                    "No saves in {data}, but {} has saves (larp.exe keeps them there when it is \
                     started without the launchers). Close the game and copy the folders in it \
                     (8 letters and numbers, each with saves\\ inside) into {data}. Copy, don't \
                     move: the originals stay as a backup. \"Find my saves\" (Tools > Saves) \
                     does that for you.",
                    dir.display()
                ),
                None,
            ),
            None => {}
        }
    }

    if let Some(free) = f.disk_free {
        if free < 2 * GB {
            add(
                Level::Bad,
                "Disk space",
                format!(
                    "Only {} free for the shader cache: it needs several GB.",
                    gb(free)
                ),
                None,
            );
        } else if free < 8 * GB {
            add(
                Level::Warn,
                "Disk space",
                format!("{} free: the shader cache grows to several GB.", gb(free)),
                None,
            );
        }
    }
    // The disk guard: the saves' own drive, when it is another one.
    if let Some(free) = f.saves_free {
        let place = f.data_dir.display();
        if free < SAVES_FREE_BAD {
            add(
                Level::Bad,
                "Saves drive",
                format!(
                    "Only {} free on the drive with your saves ({place}): a save written to a full \
                     drive can be cut short and lost. Free some space there before you play.",
                    gb(free)
                ),
                None,
            );
        } else if free < SAVES_FREE_WARN {
            add(
                Level::Warn,
                "Saves drive",
                format!("{} free on the drive with your saves ({place}): free some space so a save always fits.", gb(free)),
                None,
            );
        }
    }
    // The mod clash check: keys two things act on, and a mod on twice.
    if let Some(words) = &f.mod_keys {
        add(Level::Warn, "Mod keys", words.clone(), None);
    }
    if let Some(words) = &f.mod_twins {
        add(Level::Warn, "Same mod twice", words.clone(), None);
    }
    // The game file check: missing or emptied files warn; an update is a
    // note.
    if let Some(v) = &f.game_files {
        add(if v.warn { Level::Warn } else { Level::Ok }, "Game files", v.text.clone(), None);
    }
    out
}

/// The worst level of `checks`, `Ok` for none.
pub fn worst(checks: &[Check]) -> Level {
    checks.iter().map(|c| c.level).max().unwrap_or(Level::Ok)
}

/// The Agility SDK version of a `D3D12Core.dll` (its file version is
/// `1.<sdk>.<patch>.0`): from its `VS_FIXEDFILEINFO`, as larp reads it.
pub fn agility_version(dll: &[u8]) -> Option<u32> {
    let signature = 0xFEEF_04BD_u32.to_le_bytes();
    let at = dll.windows(4).position(|w| w == signature)?;
    let most = u32::from_le_bytes(dll.get(at + 8..at + 12)?.try_into().ok()?);
    let (major, minor) = (most >> 16, most & 0xffff);
    (major == 1 && minor >= 600).then_some(minor)
}

type CoreKey = (PathBuf, u64, Option<std::time::SystemTime>);
static CORE_SEEN: std::sync::Mutex<Option<(CoreKey, Option<u32>)>> = std::sync::Mutex::new(None);

/// [`agility_version`] of the `D3D12Core.dll` at `core`, `None` when there
/// is none to read. The check runs every 20 s: the file is read again only
/// when its size or time changed.
pub fn agility_at(core: &Path) -> Option<Option<u32>> {
    let meta = std::fs::metadata(core).ok()?;
    let key = (core.to_owned(), meta.len(), meta.modified().ok());
    let mut seen = CORE_SEEN.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((k, version)) = &*seen
        && *k == key
    {
        return Some(*version);
    }
    let version = agility_version(&std::fs::read(core).ok()?);
    *seen = Some((key, version));
    Some(version)
}

type Digest = [u8; 32];
static FSR_SEEN: std::sync::Mutex<Vec<(CoreKey, Digest)>> = std::sync::Mutex::new(Vec::new());

/// Whether `dir` holds AMD's signed FidelityFX SDK [`FSR_SDK`] files
/// ([`FSR_FILES`], [`FSR_SUMS`]): `None` when one is missing. The check runs
/// every 20 s and the upscaler alone is tens of MB, so a file is read again
/// only when its size or time changed.
pub fn fsr_sdk_at(dir: &Path) -> Option<bool> {
    let want: Vec<(&str, Option<Digest>)> = FSR_FILES
        .iter()
        .zip(FSR_SUMS)
        .map(|(name, sum)| (*name, crate::update::sha256::parse_hex(sum)))
        .collect();
    files_match(dir, &want)
}

/// [`fsr_sdk_at`] for any table of names and sums.
fn files_match(dir: &Path, want: &[(&str, Option<Digest>)]) -> Option<bool> {
    let names: Vec<&str> = want.iter().map(|(name, _)| *name).collect();
    let got = digests(dir, &names)?;
    // A file that cannot be read now is not called checked, and is read
    // again next time.
    Some(got.iter().zip(want).all(|(digest, (_, sum))| digest.is_some() && digest == sum))
}

/// The FSR files' identity for the FSR pre-check's answer
/// (`crate::fsrprobe::Key`): the SHA-256 of [`FSR_FILES`]' SHA-256s, in
/// hex. `None` when one is missing or cannot be read now. Read through the
/// same kept sums as [`fsr_sdk_at`], so a file is read again only when its
/// size or time changed.
pub fn fsr_files_identity(dir: &Path) -> Option<String> {
    let mut sha = crate::update::sha256::Sha256::default();
    for digest in digests(dir, &FSR_FILES)? {
        sha.update(&digest?);
    }
    Some(crate::update::sha256::hex(&sha.finish()))
}

/// Held while sums are read, so the ready check and the FSR pre-check
/// starting together read a file once, not once each.
static FSR_READING: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// Where the FSR files' sums are kept between starts ([`keep_fsr_sums_in`]).
static FSR_SUMS_FILE: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();

/// Keeps the FSR files' sums in `path` between starts, by each file's name,
/// size and time, so a start does not read the files (about 87 MB) again
/// when they are the same. Set once, at start.
pub fn keep_fsr_sums_in(path: PathBuf) {
    let _ = FSR_SUMS_FILE.set(path);
}

/// The SHA-256 of each of `names` in `dir` (none for one that cannot be read
/// now), read again only when a file's size or time changed; `None` when one
/// is missing.
fn digests(dir: &Path, names: &[&str]) -> Option<Vec<Option<Digest>>> {
    digests_kept(dir, names, FSR_SUMS_FILE.get().map(PathBuf::as_path))
}

/// A kept sum's key: the file's name, size and time (in nanoseconds since
/// 1970).
type KeptKey = (String, u64, u128);

fn kept_key(name: &str, meta: &std::fs::Metadata) -> Option<KeptKey> {
    let time = meta.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok()?.as_nanos();
    Some((name.to_owned(), meta.len(), time))
}

/// The sums kept in `path`: one line a file, its name, size, time and sum
/// between tabs. A line that makes no sense is passed over.
fn read_kept(path: &Path) -> Vec<(KeptKey, Digest)> {
    let small = std::fs::metadata(path).is_ok_and(|m| m.is_file() && m.len() <= 64 * 1024);
    let Some(text) = small.then(|| std::fs::read_to_string(path).ok()).flatten() else {
        return Vec::new();
    };
    text.lines()
        .filter_map(|line| {
            let mut f = line.split('\t');
            let name = f.next().filter(|n| !n.is_empty())?;
            let size = f.next()?.parse().ok()?;
            let time = f.next()?.parse().ok()?;
            let sum = crate::update::sha256::parse_hex(f.next()?)?;
            f.next().is_none().then(|| ((name.to_owned(), size, time), sum))
        })
        .collect()
}

/// [`digests`], with the sums kept on disk in `kept` (none: in memory only).
fn digests_kept(dir: &Path, names: &[&str], kept: Option<&Path>) -> Option<Vec<Option<Digest>>> {
    let _reading = FSR_READING.lock().unwrap_or_else(|e| e.into_inner());
    // Read from the disk once, and only if a sum is not known in memory.
    let mut on_disk: Option<Vec<(KeptKey, Digest)>> = None;
    let mut changed = false;
    let mut out = Vec::with_capacity(names.len());
    for name in names {
        let path = dir.join(name);
        let meta = std::fs::metadata(&path).ok().filter(|m| m.is_file())?;
        let key = (path, meta.len(), meta.modified().ok());
        let lock = || FSR_SEEN.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(d) = lock().iter().find(|(k, _)| *k == key).map(|(_, d)| *d) {
            out.push(Some(d));
            continue;
        }
        let by_name = kept.and(kept_key(name, &meta));
        let disk = on_disk.get_or_insert_with(|| kept.map(read_kept).unwrap_or_default());
        let from_disk = by_name.as_ref().and_then(|k| disk.iter().find(|(kk, _)| kk == k)).map(|(_, d)| *d);
        // Read without the lock held: the upscaler takes a moment.
        let digest = from_disk.or_else(|| file_digest(&key.0));
        if let Some(d) = digest {
            let mut seen = lock();
            seen.retain(|(k, _)| k.0 != key.0);
            seen.push((key.clone(), d));
            if let Some(k) = by_name.filter(|_| from_disk.is_none()) {
                disk.retain(|(kk, _)| kk.0 != k.0);
                disk.push((k, d));
                changed = true;
            }
        }
        out.push(digest);
    }
    if changed && let (Some(path), Some(disk)) = (kept, &on_disk) {
        let text: String = disk
            .iter()
            .map(|((name, size, time), d)| format!("{name}\t{size}\t{time}\t{}\n", crate::update::sha256::hex(d)))
            .collect();
        // Not kept: read again at the next start, as before.
        let _ = crate::config::write_replacing(path, text);
    }
    Some(out)
}

/// The SHA-256 of the file at `path`, read 1 MB at a time.
fn file_digest(path: &Path) -> Option<Digest> {
    use std::io::Read as _;
    let mut file = std::fs::File::open(path).ok()?;
    let mut sha = crate::update::sha256::Sha256::default();
    let mut buf = vec![0u8; 1 << 20];
    loop {
        match file.read(&mut buf) {
            Ok(0) => return Some(sha.finish()),
            Ok(n) => sha.update(&buf[..n]),
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            Err(_) => return None,
        }
    }
}

/// Where `D3D12Core.dll` goes: `D3D12\` beside `larp.exe`.
pub fn agility_dir(larp_exe: &Path) -> PathBuf {
    larp_exe.parent().unwrap_or(Path::new(".")).join("D3D12")
}

/// The FSR and DLSS folders `larp.exe` will be given (`LARP_FSR_PATH`,
/// `LARP_DLSS_PATH`), or the folders beside it it falls back to.
pub fn upscaler_dirs(env: &[(String, String)], larp_exe: &Path, root: &Path) -> (PathBuf, PathBuf) {
    let beside = larp_exe.parent().unwrap_or(Path::new("."));
    let pick = |name, fallback| {
        crate::config::env_path(env, name, root).unwrap_or_else(|| beside.join(fallback))
    };
    (pick("LARP_FSR_PATH", "fsr"), pick("LARP_DLSS_PATH", "dlss"))
}

/// Gathers the facts: files, then the system's memory and disk.
pub fn gather(
    settings: &crate::config::Settings,
    layout: &crate::config::Layout,
    amd: bool,
) -> Facts {
    let env = settings.environment(layout);
    let (fsr_dir, dlss_dir) = upscaler_dirs(&env, &layout.larp_exe, &layout.root);
    let game_exe = settings.game_exe().filter(|p| p.is_file());
    let game_config = game_exe
        .as_ref()
        .and_then(|p| p.parent())
        .is_some_and(|d| d.join("MicrosoftGame.config").is_file());
    let core = agility_dir(&layout.larp_exe).join("D3D12Core.dll");
    let agility = agility_at(&core);
    let fsr_sdk = fsr_sdk_at(&fsr_dir);
    let picked = |name: &str| settings.upscaler == name || settings.frame_generator == name;
    let data_dir = crate::saves::data_dir(&env, layout);
    let saves_here = !crate::saves::titles_with_saves(&data_dir).is_empty();
    let saves_free = if same_drive(&data_dir, &layout.root) { None } else { saves_drive_free(&data_dir) };
    let saves_elsewhere = if saves_here {
        Vec::new()
    } else {
        let local = std::env::var_os("LOCALAPPDATA").map(PathBuf::from);
        crate::saves::saves_elsewhere(&data_dir, &layout.root, local.as_deref())
    };
    // The mod clash check: only with mods on (the switch that loads them).
    let (mod_keys, mod_twins) = if settings.mod_menu {
        let mods = crate::modman::scan(&layout.root);
        let look = crate::modkeys::look(&mods, &layout.root, crate::textstyle::menu_file(settings, layout).as_deref());
        (crate::modkeys::clash_words(&look.keys, &look.clashes), crate::modkeys::twin_words(&crate::modkeys::twins(&mods)))
    } else {
        (None, None)
    };
    let game_files = game_exe.as_ref().and_then(|p| p.parent()).and_then(|dir| crate::gamefiles::check(&layout.root, dir));
    Facts {
        game_exe,
        game_config,
        agility,
        fsr_found: fsr_sdk.is_some(),
        fsr_other: fsr_sdk == Some(false),
        fsr_dir,
        fsr_picked: picked("fsr"),
        dlss_found: dlss_dir.join("nvngx_dlss.dll").is_file(),
        dlss_dir,
        dlss_picked: picked("dlss"),
        amd,
        commit: commit(),
        series_s: settings.console == "series-s",
        disk_free: disk_free(&layout.root),
        saves_free,
        saves_here,
        saves_elsewhere,
        data_dir,
        game_text: crate::gametext::picked(settings, layout),
        arabic_installed: arabic_installed(&arabic_dir(&layout.root)),
        larp_reads_arabic: crate::gametext::larp_reads_pack(&layout.larp_exe),
        fsr_offered: crate::fsrprobe::Shown::Nothing,
        rdna4: false,
        mod_keys,
        mod_twins,
        game_files,
    }
}

#[cfg(windows)]
fn commit() -> Option<(u64, u64)> {
    use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
    let mut status = MEMORYSTATUSEX {
        dwLength: size_of::<MEMORYSTATUSEX>() as u32,
        ..Default::default()
    };
    // SAFETY: a sized MEMORYSTATUSEX the call fills in.
    unsafe { GlobalMemoryStatusEx(&mut status) }.ok()?;
    (status.ullTotalPageFile > 0).then_some((status.ullAvailPageFile, status.ullTotalPageFile))
}

#[cfg(not(windows))]
fn commit() -> Option<(u64, u64)> {
    None
}

/// Whether two folders are on one drive, by their first part (`C:`, a
/// `\\server\share`, or `/`), letters' case aside: what the disk guard
/// needs to say a drive once.
fn same_drive(a: &Path, b: &Path) -> bool {
    match (a.components().next(), b.components().next()) {
        (Some(x), Some(y)) => x.as_os_str().eq_ignore_ascii_case(y.as_os_str()),
        _ => false,
    }
}

/// Free bytes where the saves go: the data folder, or the nearest folder
/// above it that is there (it is made at the first save).
fn saves_drive_free(data_dir: &Path) -> Option<u64> {
    data_dir.ancestors().find(|p| p.is_dir()).and_then(disk_free)
}

/// Below this free on the saves' drive, Play is held back: a save written
/// to a drive that fills up can be cut short.
pub const SAVES_FREE_BAD: u64 = GB / 2;

/// Below this, a warning: the shader cache or another program can take
/// the rest while you play.
pub const SAVES_FREE_WARN: u64 = 2 * GB;

#[cfg(windows)]
pub(crate) fn disk_free(dir: &Path) -> Option<u64> {
    use windows::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
    use windows::core::HSTRING;
    let mut free = 0u64;
    // SAFETY: a terminated path and one out value to fill in.
    unsafe { GetDiskFreeSpaceExW(&HSTRING::from(dir.as_os_str()), Some(&mut free), None, None) }
        .ok()?;
    Some(free)
}

#[cfg(not(windows))]
pub(crate) fn disk_free(_: &Path) -> Option<u64> {
    None
}

/// The download every script uses (`@GET@`): curl.exe with time limits
/// (a stalled connection is given up, not waited on for ever), and Windows'
/// own web client when curl.exe is missing or fails (a proxy it does not
/// see), into a temporary name first so a folder with `[` `]` in its name
/// works too. Paths are taken as they are (`-LiteralPath`) throughout.
const GET_PS1: &str = r#"function Get-Url([string]$Url, [string]$Out) {
    $tmp = Join-Path ([IO.Path]::GetTempPath()) ("vicelarp-dl-" + [guid]::NewGuid().ToString('N') + ".part")
    try {
        $got = $false
        if (Get-Command curl.exe -ErrorAction SilentlyContinue) {
            & curl.exe --location --fail --silent --show-error --connect-timeout 30 --speed-limit 1024 --speed-time 60 --retry 2 --output $tmp $Url
            $got = ($LASTEXITCODE -eq 0)
            if (-not $got) { Write-Output "  (curl.exe could not fetch it, code $($LASTEXITCODE): trying Windows' own web client)" }
        }
        if (-not $got) { Invoke-WebRequest -Uri $Url -OutFile $tmp -UseBasicParsing -TimeoutSec 60 }
        [IO.File]::Copy($tmp, $Out, $true)
    } finally { Remove-Item -LiteralPath $tmp -Force -ErrorAction SilentlyContinue }
}"#;

/// Downloads Agility SDK 1.620.2 from nuget.org into `-To`, checking the
/// package and both files against their SHA-256 sums (MiniXS's `get-d3d12`).
const AGILITY_PS1: &str = r#"param([Parameter(Mandatory=$true)][string]$To)
$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
[Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12
$version = '1.620.2'
$packageHash = '70489669C2BBEAF318B62D72B0AC3E753D521387BFC848C9763791C4E920BFCC'
$files = [ordered]@{
    'D3D12Core.dll'      = '70A6D47D335B4A15180544C01A35B84474522A369DC582D85FE057313A3AEAA0'
    'd3d12SDKLayers.dll' = '3140822F550003D322B0A0681E0C40AF7364C561296A1D7EEB96B3258C9CD32D'
}
$url = "https://www.nuget.org/api/v2/package/Microsoft.Direct3D.D3D12/$version"
@GET@
$have = $true
foreach ($name in $files.Keys) {
    $p = Join-Path $To $name
    if (-not (Test-Path -LiteralPath $p) -or (Get-FileHash -LiteralPath $p -Algorithm SHA256).Hash -ne $files[$name]) { $have = $false }
}
if ($have) { Write-Output "Agility SDK $version is already in $To (checked)."; exit 0 }
Write-Output "Downloading Microsoft's Agility SDK $version from nuget.org (about 35 MB)..."
[IO.Directory]::CreateDirectory($To) | Out-Null
$part = Join-Path ([IO.Path]::GetTempPath()) "vicelarp-agility-$PID.nupkg.part"
try {
    Get-Url $url $part
    $hash = (Get-FileHash -LiteralPath $part -Algorithm SHA256).Hash
    if ($hash -ne $packageHash) { throw "Package SHA-256 $hash, expected $packageHash" }
    Add-Type -AssemblyName System.IO.Compression.FileSystem
    $zip = [IO.Compression.ZipFile]::OpenRead($part)
    try {
        $lic = $zip.Entries | Where-Object FullName -eq 'LICENSE.txt' | Select-Object -First 1
        if ($lic) { [IO.Compression.ZipFileExtensions]::ExtractToFile($lic, (Join-Path $To 'microsoft-d3d12-license.txt'), $true) }
        foreach ($name in $files.Keys) {
            $entry = $zip.Entries | Where-Object FullName -eq "build/native/bin/x64/$name" | Select-Object -First 1
            if (-not $entry) { throw "The package has no build/native/bin/x64/$name" }
            $dest = Join-Path $To $name
            $tmp = "$dest.part"
            try {
                [IO.Compression.ZipFileExtensions]::ExtractToFile($entry, $tmp, $true)
                $h = (Get-FileHash -LiteralPath $tmp -Algorithm SHA256).Hash
                if ($h -ne $files[$name]) { throw "$name SHA-256 $h, expected $($files[$name])" }
                Move-Item -LiteralPath $tmp -Destination $dest -Force
            } finally { Remove-Item -LiteralPath $tmp -Force -ErrorAction SilentlyContinue }
            $len = (Get-Item -LiteralPath $dest).Length; $size = if ($len -lt 1MB) { "{0:N0} KB" -f ($len / 1KB) } else { "{0:N1} MB" -f ($len / 1MB) }; Write-Output ("  {0}  {1} (checked)" -f $name, $size)
        }
    } finally { $zip.Dispose() }
} finally { Remove-Item -LiteralPath $part -Force -ErrorAction SilentlyContinue }
Write-Output "Installed Agility SDK $version in $To. Its licence is microsoft-d3d12-license.txt there."
"#;

/// Downloads AMD's FidelityFX SDK 2.4.0 DX12 runtime into `-To`, each file
/// checked against its SHA-256 sum (MiniXS's `get-fsr`). All three are
/// downloaded and checked before any is moved in, so a download cut short
/// never leaves the loader without the rest ([`FSR_FILES`]). Files already
/// there that are not the checked ones are kept in `previous-<date>\`
/// first, never deleted; if moving the new ones in fails, the ones moved in
/// come out and every kept one goes back, so no mixed set is left.
const FSR_PS1: &str = r#"param([Parameter(Mandatory=$true)][string]$To)
$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
[Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12
$base = 'https://raw.githubusercontent.com/GPUOpen-LibrariesAndSDKs/FidelityFX-SDK/v2.4.0/Kits/FidelityFX'
$files = [ordered]@{
    'amd_fidelityfx_loader_dx12.dll'          = 'E2191D3C0828BE45EB8AFFD4E3EC0378F2293ADC345B772A7170EDCF3B021ECB'
    'amd_fidelityfx_upscaler_dx12.dll'        = 'AAD4FCCCCB29084A655F9A4F9F613BD22C8C03FB4A0F8840148CC6543B4CCACE'
    'amd_fidelityfx_framegeneration_dx12.dll' = 'E6843252F58B0341A0D80F6A20BC0D840643EE95BC48C22CAC08745344577BB6'
}
@GET@
Write-Output "Downloading AMD's FidelityFX SDK 2.4.0 runtime into $To..."
[IO.Directory]::CreateDirectory($To) | Out-Null
$staged = [ordered]@{}
try {
    foreach ($name in $files.Keys) {
        $dest = Join-Path $To $name
        if ((Test-Path -LiteralPath $dest) -and (Get-FileHash -LiteralPath $dest -Algorithm SHA256).Hash -eq $files[$name]) {
            Write-Output "  $name already there (checked)"; continue
        }
        $part = "$dest.part"
        $staged[$name] = $part
        Get-Url "$base/signedbin/$name" $part
        $h = (Get-FileHash -LiteralPath $part -Algorithm SHA256).Hash
        if ($h -ne $files[$name]) { throw "$name SHA-256 $h, expected $($files[$name])" }
    }
    $keep = Join-Path $To ('previous-' + (Get-Date -Format 'yyyy-MM-dd-HHmmss'))
    $kept = @()
    $placed = @()
    try {
        foreach ($name in $staged.Keys) {
            $dest = Join-Path $To $name
            if (Test-Path -LiteralPath $dest) {
                [IO.Directory]::CreateDirectory($keep) | Out-Null
                Move-Item -LiteralPath $dest -Destination (Join-Path $keep $name)
                $kept += $name
            }
        }
        foreach ($name in $staged.Keys) {
            $dest = Join-Path $To $name
            Move-Item -LiteralPath $staged[$name] -Destination $dest -Force
            $placed += $name
            $len = (Get-Item -LiteralPath $dest).Length; $size = if ($len -lt 1MB) { "{0:N0} KB" -f ($len / 1KB) } else { "{0:N1} MB" -f ($len / 1MB) }; Write-Output ("  {0}  {1} (checked)" -f $name, $size)
        }
    } catch {
        # All as it was, never half one set and half the other: the new files out
        # (fetched again at the next try), then every kept one back.
        foreach ($name in $placed) { Remove-Item -LiteralPath (Join-Path $To $name) -Force -ErrorAction SilentlyContinue }
        foreach ($name in $kept) {
            $dest = Join-Path $To $name
            if (-not (Test-Path -LiteralPath $dest)) { Move-Item -LiteralPath (Join-Path $keep $name) -Destination $dest }
        }
        # (The keep folder goes only if all went back: a folder delete that is not recursive.)
        if (Test-Path -LiteralPath $keep) { try { [IO.Directory]::Delete($keep) } catch { } }
        throw
    }
    if ($kept.Count -gt 0) { Write-Output "  The files there before are kept in $keep" }
} finally {
    foreach ($part in $staged.Values) { Remove-Item -LiteralPath $part -Force -ErrorAction SilentlyContinue }
}
try { Get-Url "$base/docs/license.md" (Join-Path $To 'amd-fidelityfx-license.md') } catch { Write-Output "  (licence file not fetched: $($_.Exception.Message))" }
Write-Output "Installed AMD FidelityFX SDK 2.4.0 in $To."
"#;

/// The FidelityFX runtime's files: the upscaler and frame generation load
/// through the first, so all of them are needed.
pub const FSR_FILES: [&str; 3] = [
    "amd_fidelityfx_loader_dx12.dll",
    "amd_fidelityfx_upscaler_dx12.dll",
    "amd_fidelityfx_framegeneration_dx12.dll",
];

/// The FidelityFX SDK release [`FSR_PS1`] installs, and the SHA-256 of each
/// of its signed [`FSR_FILES`] (the script holds the same sums; a test keeps
/// them equal).
pub const FSR_SDK: &str = "2.4.0";
pub const FSR_SUMS: [&str; 3] = [
    "E2191D3C0828BE45EB8AFFD4E3EC0378F2293ADC345B772A7170EDCF3B021ECB",
    "AAD4FCCCCB29084A655F9A4F9F613BD22C8C03FB4A0F8840148CC6543B4CCACE",
    "E6843252F58B0341A0D80F6A20BC0D840643EE95BC48C22CAC08745344577BB6",
];

/// The Kerosene release LarpCity installs: its larp zip, pinned by SHA-256
/// (read and checked before it was pinned: no network code, no loaders beyond
/// ViceHook). The two binaries are pinned too.
pub const KEROSENE_VERSION: &str = "0.10.1-alpha";
pub const KEROSENE_ZIP_SHA256: &str = "EAE4D5C6810EFA65087279B0241FBA6A45CDFAA9B43CEE0549D60D37D0FEF537";

/// The hotkeys written to a new `Kerosene\settings.ini`: Kerosene 0.10.1's
/// larp defaults (F5, F8, F11) are ViceLarp's back-on-foot, vehicle camera
/// and GG Engine keys, so these are the free ones (not F2, the overlay, nor
/// F9, GG Mod, either), the same as the automatic keys of LarpCity's fixed
/// Kerosene (mods/kerosene-larpcity), whose Teleport to Waypoint key is Page
/// Down. Never overwrites a file.
pub const KEROSENE_SETTINGS: &str = "# Kerosene settings, first written by the ViceLarp launcher.\n\
# ViceLarp keeps F2 (overlay), F5 (back on foot), F6 (free mouse), F7 (first person), F8 (vehicle camera),\n\
# F9 (GG Mod), F10 (settings) and F11 (GG Engine), so Kerosene's hotkeys are moved to free keys here.\n\
menu_key=F3\n\
clean_key=Home\n\
ghost_key=F4\n\
noclip_key=End\n\
first_person_key=F12\n\
waypoint_key=Page Down\n";

/// Downloads Kerosene's larp zip from its GitHub release into a temporary
/// file, checks it, and extracts only `mods\` (ViceHook.dll, Kerosene.asi,
/// Kerosene\) and the licences into `-To`, the Larp `mods` folder. Never the
/// zip's `bin\xinput1_4.dll`: ViceLarp loads ViceHook itself. A
/// Kerosene.asi with `Kerosene\LarpCity-fixes.txt` beside it is LarpCity's
/// fixed build (shipped in the LarpCity zip): kept, not replaced by the
/// release's.
const KEROSENE_PS1: &str = r#"param([Parameter(Mandatory=$true)][string]$To)
$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
[Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12
$version = '@VERSION@'
$zipHash = '@ZIPHASH@'
$files = @{
    'ViceHook.dll' = 'BECFED30AB81B0C15228C0E2239DA8719F4DDD421BAACF4A21E88857A420DD36'
    'Kerosene.asi' = 'F04C2167785F5DB2A87C5D74ABF32A1324BBD65EC05A0CA7735394CDB024FBDD'
}
$url = "https://github.com/ACDevkit/Kerosene/releases/download/v$version/Kerosene-$version-larp.zip"
$Settings = @'
@SETTINGS@
'@
@GET@
[IO.Directory]::CreateDirectory($To) | Out-Null
$root = [IO.Path]::GetFullPath($To).TrimEnd('\') + '\'
# LarpCity's fixed Kerosene (its notes beside it) stays: the release's would undo the fixes.
$keepFixed = (Test-Path -LiteralPath (Join-Path $root 'Kerosene.asi')) -and (Test-Path -LiteralPath (Join-Path $root 'Kerosene\LarpCity-fixes.txt'))
Write-Output "Downloading Kerosene $version (larp) from its GitHub release (about 3 MB)..."
$part = Join-Path ([IO.Path]::GetTempPath()) "larpcity-kerosene-$PID.zip.part"
try {
    Get-Url $url $part
    $hash = (Get-FileHash -LiteralPath $part -Algorithm SHA256).Hash
    if ($hash -ne $zipHash) { throw "Zip SHA-256 $hash, expected $zipHash (the release changed: nothing installed)" }
    Add-Type -AssemblyName System.IO.Compression.FileSystem
    $zip = [IO.Compression.ZipFile]::OpenRead($part)
    $count = 0
    try {
        foreach ($entry in $zip.Entries) {
            $name = $entry.FullName.Replace('\', '/')
            if ($name.EndsWith('/')) { continue }
            if ($name.StartsWith('mods/')) { $rel = $name.Substring(5) }
            elseif ($name.StartsWith('licenses/')) { $rel = 'Kerosene/licenses/' + $name.Substring(9) }
            else { continue }
            if ($keepFixed -and $rel -eq 'Kerosene.asi') { Write-Output "  Kerosene.asi: kept LarpCity's fixed build"; continue }
            $dest = [IO.Path]::GetFullPath((Join-Path $root $rel.Replace('/', '\')))
            if (-not $dest.StartsWith($root, [StringComparison]::OrdinalIgnoreCase)) { throw "Unsafe path in the zip: $name" }
            [IO.Directory]::CreateDirectory([IO.Path]::GetDirectoryName($dest)) | Out-Null
            $tmp = "$dest.part"
            try {
                [IO.Compression.ZipFileExtensions]::ExtractToFile($entry, $tmp, $true)
                $leaf = [IO.Path]::GetFileName($dest)
                if ($rel -eq $leaf -and $files.ContainsKey($leaf)) {
                    $h = (Get-FileHash -LiteralPath $tmp -Algorithm SHA256).Hash
                    if ($h -ne $files[$leaf]) { throw "$leaf SHA-256 $h, expected $($files[$leaf])" }
                    Write-Output "  $leaf (checked)"
                    # A copy the Mod Manager switched off would shadow the new one.
                    Remove-Item -LiteralPath "$dest.off" -Force -ErrorAction SilentlyContinue
                }
                Move-Item -LiteralPath $tmp -Destination $dest -Force
            } finally { Remove-Item -LiteralPath $tmp -Force -ErrorAction SilentlyContinue }
            $count++
        }
    } finally { $zip.Dispose() }
} finally { Remove-Item -LiteralPath $part -Force -ErrorAction SilentlyContinue }
foreach ($leaf in $files.Keys) { if (-not (Test-Path -LiteralPath (Join-Path $root $leaf))) { throw "The zip had no mods/$leaf" } }
Write-Output "  $count files into $root"
$ini = Join-Path $root 'Kerosene\settings.ini'
if (Test-Path -LiteralPath $ini) {
    Write-Output "  Kept your Kerosene\settings.ini (menu key as you set it)."
} else {
    [IO.File]::WriteAllText($ini, ($Settings.TrimEnd() -replace "`r?`n", "`r`n") + "`r`n")
    Write-Output "  Wrote Kerosene\settings.ini: menu F3, clean mode Home, ghost F4, noclip End, first person F12, waypoint Page Down."
}
$loader = Join-Path (Split-Path $root.TrimEnd('\')) 'bin\xinput1_4.dll'
if (Test-Path -LiteralPath $loader) { Write-Output "  Note: bin\xinput1_4.dll is there. ViceLarp loads ViceHook itself; if that file came from a Kerosene zip, you can delete it." }
Write-Output "Installed Kerosene $version. In game: F3 opens the menu (Addons > GG Extras if you added it)."
"#;

/// The Kerosene script with its pinned version and zip hash filled in.
pub fn kerosene_script() -> String {
    KEROSENE_PS1
        .replace("@VERSION@", KEROSENE_VERSION)
        .replace("@ZIPHASH@", KEROSENE_ZIP_SHA256)
        .replace("@SETTINGS@", KEROSENE_SETTINGS.trim_end())
}

/// The Meritline release LarpCity installs: its author's own build of tag
/// v1.1.0 (commit d33af30), pinned by size and SHA-256. Its source was read
/// in full at that commit, and the DLL's imports and strings were checked
/// against it. V2 does not build it: the overlay's images, built into the
/// DLL, are not covered by its MIT licence, so the zip does not carry it.
pub const MERITLINE_VERSION: &str = "1.1.0";
pub const MERITLINE_SIZE: u64 = 2_323_456;
pub const MERITLINE_SHA256: &str = "EF0A9709DEFBD341646112F527B5CF7514B3D1DBA03F80D5B9B1A13309ECE90C";

/// Meritline's licence (the MIT text of its LICENSE file), written to
/// `mods\Meritline\LICENSE.txt` beside the download, with its note on what
/// the licence does not cover.
pub const MERITLINE_LICENSE: &str = "MIT License

Copyright (c) 2026 SumoNoir

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the \"Software\"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED \"AS IS\", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.

Note from Meritline's LICENSE file, in short: this licence covers the code.
The achievement names and conditions come from a fan wiki (CC BY-SA 3.0).
The achievement images belong to the game's rights holders and are not
covered by this licence.

Source: https://github.com/iamdopamine/Meritline (tag v1.1.0, commit
d33af30a997427f66673c0508d158834da350a14). Installed by the ViceLarp
launcher from the author's release.
";

/// Downloads Meritline's `Achievements.dll` from its GitHub release into a
/// temporary file, checks its size and SHA-256, and moves it into `-To`, the
/// Larp `mods` folder, with its licence in `Meritline\LICENSE.txt`. Another
/// `Achievements.dll` there (on or switched off) whose hash differs is never
/// replaced: the script says so and changes nothing.
const MERITLINE_PS1: &str = r#"param([Parameter(Mandatory=$true)][string]$To)
$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
[Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12
$version = '@VERSION@'
$size = @SIZE@
$sha = '@SHA256@'
$file = '@FILE@'
$url = "https://github.com/iamdopamine/Meritline/releases/download/v$version/$file"
$License = @'
@LICENSE@
'@
@GET@
[IO.Directory]::CreateDirectory($To) | Out-Null
$root = [IO.Path]::GetFullPath($To).TrimEnd('\') + '\'
$dest = Join-Path $root $file
# An Achievements.dll that is not this release (another build, or another mod of that name) is the player's: kept.
foreach ($have in @($dest, "$dest.off")) {
    if (Test-Path -LiteralPath $have) {
        $h = (Get-FileHash -LiteralPath $have -Algorithm SHA256).Hash
        if ($h -ne $sha) {
            Write-Output "$(Split-Path $have -Leaf) is already in $root and is not Meritline $version (SHA-256 $h)."
            Write-Output "Nothing was changed. Rename or remove it, then get Meritline again."
            exit 2
        }
    }
}
Write-Output "Downloading Meritline $version ($file, about 2.2 MB) from its GitHub release..."
$part = Join-Path ([IO.Path]::GetTempPath()) "larpcity-meritline-$PID.dll.part"
$near = "$dest.part"
try {
    Get-Url $url $part
    $len = (Get-Item -LiteralPath $part).Length
    if ($len -ne $size) { throw "$file is $len bytes, expected $size (the release changed: nothing installed)" }
    $hash = (Get-FileHash -LiteralPath $part -Algorithm SHA256).Hash
    if ($hash -ne $sha) { throw "$file SHA-256 $hash, expected $sha (the release changed: nothing installed)" }
    Write-Output "  $file (checked: $size bytes, SHA-256 $sha)"
    $dir = Join-Path $root 'Meritline'
    [IO.Directory]::CreateDirectory($dir) | Out-Null
    [IO.File]::WriteAllText((Join-Path $dir 'LICENSE.txt'), ($License.TrimEnd() -replace "`r?`n", "`r`n") + "`r`n")
    Write-Output "  Meritline\LICENSE.txt"
    # Beside the target first (larp loads only .dll and .asi), then renamed into place.
    Move-Item -LiteralPath $part -Destination $near -Force
    Move-Item -LiteralPath $near -Destination $dest -Force
    # A copy the Mod Manager switched off (the same release, checked above) would shadow the new one.
    Remove-Item -LiteralPath "$dest.off" -Force -ErrorAction SilentlyContinue
} finally {
    Remove-Item -LiteralPath $part -Force -ErrorAction SilentlyContinue
    Remove-Item -LiteralPath $near -Force -ErrorAction SilentlyContinue
}
Write-Output "Installed Meritline $version in $root. In game: Ctrl+Shift+F8 or the controller's Guide button opens it."
"#;

/// The Meritline script with its pinned version, size, hash and licence
/// filled in.
pub fn meritline_script() -> String {
    MERITLINE_PS1
        .replace("@VERSION@", MERITLINE_VERSION)
        .replace("@FILE@", crate::modman::MERITLINE)
        .replace("@SIZE@", &MERITLINE_SIZE.to_string())
        .replace("@SHA256@", MERITLINE_SHA256)
        .replace("@LICENSE@", MERITLINE_LICENSE.trim_end())
}

/// The Arabic pack ViceLarp installs: Tetn_5's release v0.5 of
/// github.com/Tetn5/GTA6-Arabic, read whole before it was pinned: data only
/// (the strings pack, four font patches, a preview picture) beside a batch
/// file and scripts that patch and rebuild a port's source, which are never
/// taken. larp reads the pack itself (`larp_hle::gametext`).
pub const ARABIC_VERSION: &str = "0.5";
pub const ARABIC_ZIP_SIZE: u64 = 19_902_596;
pub const ARABIC_ZIP_SHA256: &str = "1491D104BC1290FEA4C280624F9538E12F6C0A4CF8690980299C96216F86B401";
/// The files taken from the zip, each with its SHA-256 (the README for its
/// credits and licence words; the rest is what larp reads).
pub const ARABIC_FILES: [(&str, &str); 7] = [
    ("ar_strings_packed.bin", "A9E13B16E0C08A5CAC44B5E5F0FA900DE2F965BF31843CC730213A1F02F8BD5D"),
    ("fonts/ar_font_ibm_plex.bin", "379B07B93E0C4AAA1A8D47758C1BEB9CFEC40E049F46514F53F7710EBFF1116A"),
    ("fonts/ar_font_thmanyah_sans.bin", "04092D4FD769C5978A8F44DDF5A322EF2CAE3637D73F25D9B9963F53DFB3B6B1"),
    ("fonts/ar_font_thmanyah_serif.bin", "55389A562A1333F0386E6A6FDA9AD76DC637C7E96C901AB43214987A240DCF62"),
    ("fonts/ar_font_tahoma.bin", "A6A39A6A3562B376766E7C7A856C55AE8D889A77A29BFF923DED757B642EE433"),
    ("README.md", "721D2B9EF2391027D5997CA112C39A33D53BC07D7467F6970096681488B03845"),
    // The pack's picture of its four fonts, cut into the Game text card's
    // font list (`crate::fontpreview`).
    ("font_preview.png", "20C7E78760EF100A2004BB451A26042A25AFAADE308425E20F697D390737337F"),
];

/// Downloads the Arabic pack's release zip into a temporary file, checks its
/// size and SHA-256, and extracts only the pinned files into `-To`, each
/// checked before it is moved in. Nothing else of the zip is written.
const ARABIC_PS1: &str = r#"param([Parameter(Mandatory=$true)][string]$To)
$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
[Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12
$version = '@VERSION@'
$size = @SIZE@
$zipHash = '@ZIPHASH@'
$files = @{
@FILES@
}
$url = "https://github.com/Tetn5/GTA6-Arabic/releases/download/v$version/GTA6-Arabic-v$version.zip"
@GET@
[IO.Directory]::CreateDirectory($To) | Out-Null
$root = [IO.Path]::GetFullPath($To).TrimEnd('\') + '\'
Write-Output "Downloading the Arabic pack v$version by Tetn_5 from its GitHub release (about 19 MB)..."
$part = Join-Path ([IO.Path]::GetTempPath()) "vicelarp-arabic-$PID.zip.part"
try {
    Get-Url $url $part
    $len = (Get-Item -LiteralPath $part).Length
    if ($len -ne $size) { throw "The zip is $len bytes, expected $size (the release changed: nothing installed)" }
    $hash = (Get-FileHash -LiteralPath $part -Algorithm SHA256).Hash
    if ($hash -ne $zipHash) { throw "Zip SHA-256 $hash, expected $zipHash (the release changed: nothing installed)" }
    Add-Type -AssemblyName System.IO.Compression.FileSystem
    $zip = [IO.Compression.ZipFile]::OpenRead($part)
    $done = @{}
    try {
        foreach ($entry in $zip.Entries) {
            $name = $entry.FullName.Replace('\', '/')
            if (-not $files.ContainsKey($name)) { continue }
            $dest = [IO.Path]::GetFullPath((Join-Path $root $name.Replace('/', '\')))
            if (-not $dest.StartsWith($root, [StringComparison]::OrdinalIgnoreCase)) { throw "Unsafe path in the zip: $name" }
            [IO.Directory]::CreateDirectory([IO.Path]::GetDirectoryName($dest)) | Out-Null
            $tmp = "$dest.part"
            try {
                [IO.Compression.ZipFileExtensions]::ExtractToFile($entry, $tmp, $true)
                $h = (Get-FileHash -LiteralPath $tmp -Algorithm SHA256).Hash
                if ($h -ne $files[$name]) { throw "$name SHA-256 $h, expected $($files[$name])" }
                Move-Item -LiteralPath $tmp -Destination $dest -Force
            } finally { Remove-Item -LiteralPath $tmp -Force -ErrorAction SilentlyContinue }
            $done[$name] = $true
            Write-Output "  $name (checked)"
        }
    } finally { $zip.Dispose() }
} finally { Remove-Item -LiteralPath $part -Force -ErrorAction SilentlyContinue }
foreach ($name in $files.Keys) { if (-not $done.ContainsKey($name)) { throw "The zip had no $name" } }
Write-Output "Installed the Arabic pack in $root. Pick Arabic under Game text, then play."
"#;

/// The Arabic pack script with its pinned version, size and hashes.
pub fn arabic_script() -> String {
    let files = ARABIC_FILES
        .iter()
        .map(|(name, hash)| format!("    '{name}' = '{hash}'"))
        .collect::<Vec<_>>()
        .join("\n");
    ARABIC_PS1
        .replace("@VERSION@", ARABIC_VERSION)
        .replace("@SIZE@", &ARABIC_ZIP_SIZE.to_string())
        .replace("@ZIPHASH@", ARABIC_ZIP_SHA256)
        .replace("@FILES@", &files)
}

/// Where larp reads the Arabic pack: `arabic\` in the Larp folder.
pub fn arabic_dir(root: &Path) -> PathBuf {
    root.join("arabic")
}

/// Whether the pack's files larp reads are all in `dir`.
pub fn arabic_installed(dir: &Path) -> bool {
    ARABIC_FILES.iter().filter(|(name, _)| name.ends_with(".bin")).all(|(name, _)| dir.join(name).is_file())
}

/// Runs `script` through Windows PowerShell with `args` after it, from a
/// file in the temporary folder named for `tag` (removed after); its exit
/// code and what it printed.
pub fn powershell(tag: &str, script: &str, args: &[std::ffi::OsString]) -> (Option<i32>, String) {
    let file = std::env::temp_dir().join(format!("larpcity-get-{tag}-{}.ps1", std::process::id()));
    if let Err(e) = std::fs::write(&file, script) {
        return (None, format!("could not write {}: {e}", file.display()));
    }
    let mut all: Vec<std::ffi::OsString> = vec![
        "-NoProfile".into(),
        "-NonInteractive".into(),
        "-ExecutionPolicy".into(),
        "Bypass".into(),
        "-File".into(),
        file.clone().into(),
    ];
    all.extend(args.iter().cloned());
    let mut cmd = crate::run::windows_powershell();
    cmd.args(&all).current_dir(std::env::temp_dir());
    // The downloads give up on a stalled connection by themselves; this is
    // the end of the road for anything else that never returns, so the
    // buttons it holds come back.
    let slot = std::sync::Mutex::new(None);
    let done = crate::prep::capture_within(cmd, POWERSHELL_LIMIT, &slot);
    let _ = std::fs::remove_file(&file);
    let mut out = crate::run::strip_ansi(&done.out);
    if done.timed_out {
        out.push_str(&format!(
            "\nStopped after {} minutes without an end: try again later.\n",
            POWERSHELL_LIMIT.as_secs() / 60
        ));
    }
    (done.code, out)
}

/// The longest a download script may run: 35 MB on a slow line, and then
/// some.
const POWERSHELL_LIMIT: std::time::Duration = std::time::Duration::from_secs(20 * 60);

/// Runs the download for `fetch` into `to` through Windows PowerShell and
/// returns what it printed.
pub fn fetch(fetch: Fetch, to: &Path) -> String {
    let built;
    let (tag, script) = match fetch {
        Fetch::Agility => ("agility", AGILITY_PS1),
        Fetch::Fsr => ("fsr", FSR_PS1),
        Fetch::Kerosene => {
            built = kerosene_script();
            ("kerosene", built.as_str())
        }
        Fetch::Meritline => {
            built = meritline_script();
            ("meritline", built.as_str())
        }
        Fetch::Arabic => {
            built = arabic_script();
            ("arabic", built.as_str())
        }
    };
    let script = script.replace("@GET@", GET_PS1);
    let (code, text) = powershell(tag, &script, &["-To".into(), to.into()]);
    match code {
        Some(0) => text,
        Some(c) => {
            format!("{text}\nThe download stopped (exit code {c}); nothing unchecked was kept.")
        }
        None => text,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arabic_picked_without_its_pack_is_a_warning_with_the_download() {
        let picked = Facts { game_text: 3, ..facts() };
        let check = checks(&picked).into_iter().find(|c| c.title == "Game text").unwrap();
        assert_eq!(check.level, Level::Warn);
        assert_eq!(check.fetch, Some(Fetch::Arabic));
        assert!(check.text.contains("Thmanyah Serif"), "{}", check.text);
        let ready = Facts { game_text: 1, arabic_installed: true, ..facts() };
        let check = checks(&ready).into_iter().find(|c| c.title == "Game text").unwrap();
        assert_eq!((check.level, check.text.as_str()), (Level::Ok, "Arabic, in IBM Plex Arabic."));
        assert!(checks(&facts()).iter().all(|c| c.title != "Game text"));
        let old = Facts { game_text: 1, arabic_installed: true, larp_reads_arabic: Some(false), ..facts() };
        let check = checks(&old).into_iter().find(|c| c.title == "Game text").unwrap();
        assert_eq!((check.level, check.fetch), (Level::Note, None));
        assert!(check.text.contains("built before"), "{}", check.text);
    }

    fn facts() -> Facts {
        Facts {
            game_exe: Some(PathBuf::from(r"D:\Game\Content\game.exe")),
            game_config: true,
            agility: Some(Some(AGILITY)),
            fsr_dir: PathBuf::from(r"C:\Larp\bin\fsr"),
            fsr_found: true,
            dlss_dir: PathBuf::from(r"C:\Larp\bin\dlss"),
            commit: Some((40 * GB, 64 * GB)),
            disk_free: Some(200 * GB),
            ..Facts::default()
        }
    }

    #[test]
    fn saves_in_another_folder_are_pointed_at_and_a_first_start_says_nothing() {
        use crate::saves::Elsewhere;
        let f = Facts { data_dir: PathBuf::from(r"C:\Downloads\LarpCity-V2\data"), ..facts() };
        // A first start, no saves anywhere: nothing to say.
        assert!(checks(&f).iter().all(|c| c.title != "Saves"));
        // Saves here: nothing to say either.
        let here = Facts {
            saves_here: true,
            saves_elsewhere: vec![Elsewhere::LarpFolder(PathBuf::from(r"C:\Games\Larp"))],
            ..f.clone()
        };
        assert!(checks(&here).iter().all(|c| c.title != "Saves"));
        // None here, some in the folder played from: a warning naming it.
        let moved = Facts { saves_elsewhere: vec![Elsewhere::LarpFolder(PathBuf::from(r"C:\Games\Larp"))], ..f.clone() };
        let c = checks(&moved);
        let s = c.iter().find(|c| c.title == "Saves").expect("a saves check");
        assert_eq!(s.level, Level::Warn);
        assert!(s.text.contains(r"C:\Games\Larp\data") || s.text.contains("C:\\Games\\Larp"), "{}", s.text);
        // None here, some in larp.exe's own folder.
        let default = Facts {
            saves_elsewhere: vec![Elsewhere::LarpDefault(PathBuf::from(r"C:\Users\me\AppData\Local\larp\data"))],
            ..f
        };
        let c = checks(&default);
        let s = c.iter().find(|c| c.title == "Saves").expect("a saves check");
        assert!(s.text.contains(r"AppData\Local\larp\data"), "{}", s.text);
        assert!(s.text.contains("Find my saves"), "{}", s.text);
    }

    #[test]
    fn a_complete_install_is_all_ok() {
        let c = checks(&facts());
        assert_eq!(worst(&c), Level::Ok, "{c:?}");
        assert!(c.iter().all(|c| c.fetch.is_none()));
    }

    #[test]
    fn a_missing_or_foreign_runtime_offers_the_download() {
        let mut f = facts();
        f.agility = None;
        let c = checks(&f);
        assert_eq!(worst(&c), Level::Warn);
        assert!(c.iter().any(|c| c.fetch == Some(Fetch::Agility)));
        f.agility = Some(None);
        assert_eq!(worst(&checks(&f)), Level::Bad);
        f.agility = Some(Some(618));
        let c = checks(&f);
        assert!(
            c.iter()
                .any(|c| c.level == Level::Warn && c.text.contains("1.618")),
            "{c:?}"
        );
    }

    #[test]
    fn fsr_is_asked_for_only_when_picked_or_on_a_radeon() {
        let mut f = facts();
        f.fsr_found = false;
        assert!(checks(&f).iter().all(|c| c.title != "AMD FSR"));
        f.amd = true;
        let note = checks(&f)
            .into_iter()
            .find(|c| c.title == "AMD FSR")
            .unwrap();
        assert_eq!((note.level, note.fetch), (Level::Note, Some(Fetch::Fsr)));
        f.fsr_picked = true;
        let warn = checks(&f)
            .into_iter()
            .find(|c| c.title == "AMD FSR")
            .unwrap();
        assert_eq!((warn.level, warn.fetch), (Level::Warn, Some(Fetch::Fsr)));
    }

    #[test]
    fn fsr_files_that_are_not_the_checked_set_are_a_note_never_a_download_by_itself() {
        let ok = checks(&facts()).into_iter().find(|c| c.title == "AMD FSR").unwrap();
        assert_eq!((ok.level, ok.fetch), (Level::Ok, None));
        assert!(ok.text.contains(FSR_SDK) && ok.text.contains("(checked)"), "{}", ok.text);
        let other = Facts { fsr_other: true, fsr_picked: true, amd: true, ..facts() };
        let c = checks(&other);
        let note = c.iter().find(|c| c.title == "AMD FSR").unwrap();
        assert_eq!((note.level, note.fetch), (Level::Note, Some(Fetch::Fsr)));
        assert!(note.text.contains("previous-"), "{}", note.text);
        // The first start fetches only what is missing: these stay.
        assert!(crate::firstrun::missing(&c).is_empty(), "{c:?}");
        // Neither picked nor a Radeon: no 90 MB fetch is offered for them.
        for (picked, amd) in [(true, false), (false, true), (false, false)] {
            let f = Facts { fsr_other: true, fsr_picked: picked, amd, ..facts() };
            let c = checks(&f).into_iter().find(|c| c.title == "AMD FSR").unwrap();
            if picked || amd {
                assert_eq!((c.level, c.fetch), (Level::Note, Some(Fetch::Fsr)), "{picked} {amd}");
            } else {
                assert_eq!((c.level, c.fetch), (Level::Ok, None));
                assert!(!c.text.contains("(checked)"), "{}", c.text);
            }
        }
    }

    #[test]
    fn fsr_files_are_checked_by_sha256_and_read_again_only_when_changed() {
        use crate::update::sha256::digest;
        let dir = std::env::temp_dir().join(format!("larp-fsr-sums-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let body = |n: usize| vec![n as u8; (1 << 20) + 1000 * n]; // past one read
        let want: Vec<(&str, Option<[u8; 32]>)> =
            ["a.dll", "b.dll"].iter().enumerate().map(|(n, f)| (*f, Some(digest(&body(n))))).collect();
        assert_eq!(files_match(&dir, &want), None, "none there");
        std::fs::write(dir.join("a.dll"), body(0)).unwrap();
        assert_eq!(files_match(&dir, &want), None, "one missing");
        std::fs::write(dir.join("b.dll"), body(1)).unwrap();
        assert_eq!(files_match(&dir, &want), Some(true));
        assert_eq!(files_match(&dir, &want), Some(true), "kept");
        std::fs::write(dir.join("b.dll"), body(2)).unwrap();
        assert_eq!(files_match(&dir, &want), Some(false), "another file, read again");
        let bad = [("a.dll", None)];
        assert_eq!(files_match(&dir, &bad), Some(false), "a sum that does not parse never matches");
        // A folder named like a file is not one.
        std::fs::remove_file(dir.join("a.dll")).unwrap();
        std::fs::create_dir(dir.join("a.dll")).unwrap();
        assert_eq!(files_match(&dir, &want), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_fsr_versions_line_shows_with_the_files_where_fsr_is_of_use() {
        use crate::fsrprobe::{Answer, Offered, Shown};
        let known = Shown::Known(Answer::Offered(Offered {
            adapter: "AMD Radeon RX 9070 XT".into(),
            upscaler: vec!["4.1.2".into(), "3.1.6".into()],
            framegen: vec!["4.0.2".into()],
        }));
        let f = Facts { amd: true, rdna4: true, fsr_offered: known, ..facts() };
        let c = checks(&f);
        let line = c.iter().find(|c| c.title == FSR_VERSIONS).expect("a line for the versions");
        assert_eq!((line.level, line.fetch), (Level::Ok, None));
        assert!(line.text.contains("FSR 4.1.2 upscaling") && line.text.contains("RX 9070 XT"), "{}", line.text);
        // The files' own check is as it was, and the check is ready.
        assert!(c.iter().any(|c| c.title == "AMD FSR" && c.level == Level::Ok));
        assert_eq!(worst(&c), Level::Ok);
        // Files missing: the download's line alone, no versions.
        let missing = checks(&Facts { fsr_found: false, ..f.clone() });
        assert!(missing.iter().all(|c| c.title != FSR_VERSIONS));
        assert!(missing.iter().any(|c| c.title == "AMD FSR" && c.fetch == Some(Fetch::Fsr)));
        // Neither a Radeon nor FSR picked: nothing said.
        assert!(checks(&Facts { amd: false, fsr_picked: false, ..f.clone() }).iter().all(|c| c.title != FSR_VERSIONS));
        // Could not ask: a note, never a blocker, and nothing for the first start to fetch.
        let failed = checks(&Facts { fsr_offered: Shown::Known(Answer::CouldNotAsk("x".into())), ..f.clone() });
        assert_eq!(failed.iter().find(|c| c.title == FSR_VERSIONS).map(|c| c.level), Some(Level::Note));
        assert_eq!(worst(&failed), Level::Note);
        assert!(crate::firstrun::missing(&failed).is_empty());
        // Asking: a note that it does, never a blocker.
        let asking = checks(&Facts { fsr_offered: Shown::Asking, ..f.clone() });
        assert_eq!(asking.iter().find(|c| c.title == FSR_VERSIONS).map(|c| c.level), Some(Level::Note));
        assert!(crate::firstrun::missing(&asking).is_empty());
        // Nothing known yet: no line.
        for quiet in [Shown::Nothing, Shown::NoFiles] {
            assert!(checks(&Facts { fsr_offered: quiet, ..f.clone() }).iter().all(|c| c.title != FSR_VERSIONS));
        }
    }

    #[test]
    fn the_fsr_files_identity_follows_what_is_in_them() {
        let dir = std::env::temp_dir().join(format!("larp-fsr-identity-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        assert_eq!(fsr_files_identity(&dir), None, "none there");
        for name in FSR_FILES {
            std::fs::write(dir.join(name), name).unwrap();
        }
        let first = fsr_files_identity(&dir).expect("all three there");
        assert_eq!(first.len(), 64);
        assert_eq!(fsr_files_identity(&dir).as_ref(), Some(&first), "kept");
        // Another loader (of another size, so read again): another identity.
        std::fs::write(dir.join(FSR_FILES[0]), "another loader").unwrap();
        let second = fsr_files_identity(&dir).expect("all three there");
        assert_ne!(second, first);
        std::fs::remove_file(dir.join(FSR_FILES[2])).unwrap();
        assert_eq!(fsr_files_identity(&dir), None, "one missing");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_fsr_sums_are_kept_between_starts_by_name_size_and_time() {
        let dir = std::env::temp_dir().join(format!("larp-fsr-kept-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let kept = dir.join("fsr-sums.txt");
        let file = dir.join("a.dll");
        // What a new start finds: nothing read yet in this run.
        let new_start = || FSR_SEEN.lock().unwrap().retain(|(k, _)| !k.0.starts_with(&dir));
        std::fs::write(&file, "first").unwrap();
        let read = digests_kept(&dir, &["a.dll"], Some(&kept)).unwrap()[0].unwrap();
        assert_eq!(Some(read), file_digest(&file));
        let text = std::fs::read_to_string(&kept).expect("kept on disk");
        assert!(text.starts_with("a.dll\t5\t"), "{text}");
        // The next start takes the kept sum and does not read the file:
        // a sum put in its place by hand comes back as it is.
        let real = crate::update::sha256::hex(&read);
        std::fs::write(&kept, text.replace(&real, &"07".repeat(32))).unwrap();
        new_start();
        assert_eq!(digests_kept(&dir, &["a.dll"], Some(&kept)).unwrap()[0], Some([7u8; 32]));
        // Another file under the same name (another size): read again.
        std::fs::write(&file, "second file").unwrap();
        new_start();
        let again = digests_kept(&dir, &["a.dll"], Some(&kept)).unwrap()[0];
        assert_eq!(again, file_digest(&file));
        let text = std::fs::read_to_string(&kept).unwrap();
        assert_eq!(text.lines().count(), 1, "one line a name: {text}");
        assert!(text.starts_with("a.dll\t11\t"), "{text}");
        // A kept file that makes no sense is passed over, never trusted.
        std::fs::write(&kept, "a.dll\tbig\tnow\tzz\n\u{0}\n").unwrap();
        new_start();
        assert_eq!(digests_kept(&dir, &["a.dll"], Some(&kept)).unwrap()[0], file_digest(&file));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_fsr_script_installs_the_release_and_sums_the_check_knows() {
        assert!(FSR_PS1.contains(&format!("/v{FSR_SDK}/")), "the download is the {FSR_SDK} tag");
        assert!(FSR_PS1.contains(&format!("FidelityFX SDK {FSR_SDK}")));
        for (name, sum) in FSR_FILES.iter().zip(FSR_SUMS) {
            assert!(crate::update::sha256::parse_hex(sum).is_some(), "{name}");
            let line = FSR_PS1.lines().find(|l| l.contains(&format!("'{name}'"))).expect(name);
            assert!(line.contains(&format!("'{sum}'")), "{name}: {line}");
        }
        // Old files are kept, never removed, and moved back if the swap fails.
        let pos = |needle: &str| FSR_PS1.find(needle).unwrap_or_else(|| panic!("{needle} not in the script"));
        let keep = pos("Move-Item -LiteralPath $dest -Destination (Join-Path $keep $name)");
        let swap = pos("Move-Item -LiteralPath $staged[$name] -Destination $dest -Force");
        let back = pos("Move-Item -LiteralPath (Join-Path $keep $name) -Destination $dest");
        assert!(pos("$h -ne $files[$name]") < keep && keep < swap && swap < back);
        assert!(!FSR_PS1.contains("Remove-Item -LiteralPath $dest"));
        // A failed swap leaves no mixed set: the new files moved in come out before the kept go back.
        let out = pos("foreach ($name in $placed) { Remove-Item -LiteralPath (Join-Path $To $name)");
        assert!(pos("$placed += $name") > swap && swap < out && out < back);
        assert!(!FSR_PS1.contains("Delete($keep, $true)"), "the keep folder is never deleted with what is in it");
    }

    #[test]
    fn the_disk_guard_watches_the_saves_drive_when_it_is_another() {
        let saves = |free: Option<u64>| {
            let f = Facts { data_dir: PathBuf::from(r"E:\Saves\data"), saves_free: free, ..facts() };
            checks(&f).into_iter().find(|c| c.title == "Saves drive")
        };
        assert!(saves(None).is_none());
        assert!(saves(Some(50 * GB)).is_none());
        let warn = saves(Some(SAVES_FREE_WARN - 1)).unwrap();
        assert_eq!(warn.level, Level::Warn);
        assert!(warn.text.contains(r"E:\Saves\data"), "{}", warn.text);
        let bad = saves(Some(100 << 20)).unwrap();
        assert_eq!(bad.level, Level::Bad);
        assert!(bad.text.contains("0.1 GB free") && bad.text.contains("cut short"), "{}", bad.text);
    }

    #[test]
    fn one_drive_is_said_once() {
        use std::path::Path;
        assert!(same_drive(Path::new("/larp/data"), Path::new("/larp")));
        assert!(same_drive(Path::new("C:/Larp/data"), Path::new("c:/Games")));
        assert!(!same_drive(Path::new("C:/Larp"), Path::new("E:/Saves")));
        assert!(!same_drive(Path::new("data"), Path::new("C:/Larp")));
        assert!(!same_drive(Path::new(""), Path::new("")));
    }

    #[test]
    fn mod_key_clashes_and_a_mod_on_twice_warn_but_never_stop_play() {
        let mut f = facts();
        assert!(!checks(&f).iter().any(|c| c.title == "Mod keys" || c.title == "Same mod twice"));
        f.mod_keys = Some("Speedo's ToggleKey is on F10".into());
        f.mod_twins = Some("A.asi and B.asi are the same file".into());
        let c = checks(&f);
        let level = |t: &str| c.iter().find(|c| c.title == t).map(|c| c.level);
        assert_eq!(level("Mod keys"), Some(Level::Warn));
        assert_eq!(level("Same mod twice"), Some(Level::Warn));
        assert!(worst(&c) < Level::Bad);
    }

    #[test]
    fn missing_game_files_warn_and_an_update_is_only_said() {
        use crate::gamefiles::Verdict;
        let level = |v: Option<Verdict>| checks(&Facts { game_files: v, ..facts() }).into_iter().find(|c| c.title == "Game files").map(|c| c.level);
        assert_eq!(level(None), None);
        assert_eq!(level(Some(Verdict { warn: true, text: "1 game file is missing".into() })), Some(Level::Warn));
        assert_eq!(level(Some(Verdict { warn: false, text: "The game was updated".into() })), Some(Level::Ok));
    }

    #[test]
    fn low_commit_and_disk_warn_by_profile() {
        let mut f = facts();
        f.commit = Some((20 * GB, 32 * GB));
        assert_eq!(worst(&checks(&f)), Level::Warn);
        f.series_s = true;
        assert_eq!(worst(&checks(&f)), Level::Ok);
        f.disk_free = Some(GB);
        assert_eq!(worst(&checks(&f)), Level::Bad);
    }

    #[test]
    fn a_copied_executable_without_its_config_is_flagged() {
        let mut f = facts();
        f.game_config = false;
        let c = checks(&f);
        assert!(
            c.iter()
                .any(|c| c.title == "Game folder" && c.text.contains("game.exe")),
            "{c:?}"
        );
    }

    #[test]
    fn dlss_picked_without_its_model_warns() {
        let mut f = facts();
        f.dlss_picked = true;
        assert!(checks(&f).iter().any(|c| c.title == "NVIDIA DLSS"));
        f.dlss_found = true;
        assert!(checks(&f).iter().all(|c| c.title != "NVIDIA DLSS"));
    }

    #[test]
    fn reads_the_agility_version_from_the_file_version() {
        let mut dll = vec![0u8; 64];
        dll.extend_from_slice(&0xFEEF_04BD_u32.to_le_bytes());
        dll.extend_from_slice(&0x0001_0000_u32.to_le_bytes()); // struct version
        dll.extend_from_slice(&((1u32 << 16) | 620).to_le_bytes()); // 1.620
        dll.extend_from_slice(&[0; 8]);
        assert_eq!(agility_version(&dll), Some(620));
        assert_eq!(agility_version(&dll[..60]), None);

        // From the file, and again when it is replaced.
        let dir = std::env::temp_dir().join(format!("larp-agility-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let core = dir.join("D3D12Core.dll");
        assert_eq!(agility_at(&core), None, "none there");
        std::fs::write(&core, &dll).unwrap();
        assert_eq!(agility_at(&core), Some(Some(620)));
        assert_eq!(agility_at(&core), Some(Some(620)), "kept");
        std::fs::write(&core, &dll[..60]).unwrap();
        assert_eq!(agility_at(&core), Some(None), "another file, read again");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn upscaler_folders_follow_the_environment_last_value() {
        let bin = Path::new("Larp").join("bin");
        let exe = bin.join("larp.exe");
        let env = vec![
            ("LARP_FSR_PATH".to_owned(), "first".to_owned()),
            ("larp_fsr_path".to_owned(), "ffx".to_owned()),
            ("LARP_DLSS_PATH".to_owned(), "  ".to_owned()),
        ];
        let (fsr, dlss) = upscaler_dirs(&env, &exe, Path::new("Larp"));
        // A relative folder is in the Larp folder, as larp.exe runs there.
        assert_eq!(fsr, Path::new("Larp").join("ffx"));
        assert_eq!(dlss, bin.join("dlss"), "a blank value falls back");
        assert_eq!(agility_dir(&exe), bin.join("D3D12"));
    }

    #[test]
    fn the_kerosene_script_is_pinned_and_takes_only_mods_and_licences() {
        let s = kerosene_script();
        for p in ["@VERSION@", "@ZIPHASH@", "@SETTINGS@"] {
            assert!(!s.contains(p), "{p} left in the script");
        }
        assert!(s.contains(KEROSENE_ZIP_SHA256));
        assert_eq!(KEROSENE_ZIP_SHA256.len(), 64);
        assert!(s.contains("Kerosene-$version-larp.zip"));
        assert!(s.contains(&format!("$version = '{KEROSENE_VERSION}'")));
        // Only mods/ and licenses/ are taken from the zip: never bin\xinput1_4.dll.
        assert!(s.contains("$name.StartsWith('mods/')"));
        assert!(s.contains("else { continue }"));
        assert!(!s.contains("bin/xinput1_4.dll"));
        // Both binaries are pinned, and a hash mismatch throws before anything is moved in.
        assert!(s.contains("'ViceHook.dll' = '") && s.contains("'Kerosene.asi' = '"));
        assert!(s.contains("if ($h -ne $files[$leaf]) { throw"));
        assert!(s.contains("} finally { Remove-Item -LiteralPath $tmp -Force -ErrorAction SilentlyContinue }"));
        // The settings text sits inside a here-string whose closing line is intact.
        assert!(s.contains("menu_key=F3\nclean_key=Home"));
        assert!(s.contains("first_person_key=F12\nwaypoint_key=Page Down\n'@\n"));
    }

    #[test]
    fn get_kerosene_keeps_the_fixed_build_the_larpcity_zip_ships() {
        // CI puts LarpCity's fixed Kerosene.asi in mods\ with its notes in
        // mods\Kerosene\; Get Kerosene sees those notes and leaves that asi.
        let ci = include_str!("../../../.github/workflows/ci.yml");
        assert!(ci.contains("cp mods/kerosene-larpcity/build/Kerosene.asi dist/mods/"));
        assert!(ci.contains("dist/mods/Kerosene/LarpCity-fixes.txt"));
        let s = kerosene_script();
        assert!(s.contains("Join-Path $root 'Kerosene\\LarpCity-fixes.txt'"));
        let skip = s.find("if ($keepFixed -and $rel -eq 'Kerosene.asi')").expect("the fixed build is skipped");
        let extract = s.find("ExtractToFile").expect("files are extracted");
        assert!(skip < extract, "checked before anything is written");
        // The release's ViceHook.dll still comes in, checked as before.
        assert!(s.contains("'ViceHook.dll' = 'BECFED30"));
    }

    #[test]
    fn kerosene_hotkeys_avoid_the_keys_larpcity_uses() {
        let taken = ["F2", "F5", "F6", "F7", "F8", "F9", "F10", "F11", larp_core::freezeclip::KEY_NAME];
        let keys: Vec<(&str, &str)> = KEROSENE_SETTINGS
            .lines()
            .filter(|l| !l.starts_with('#'))
            .filter_map(|l| l.split_once('='))
            .collect();
        let names: Vec<&str> = keys.iter().map(|(k, _)| *k).collect();
        assert_eq!(names, ["menu_key", "clean_key", "ghost_key", "noclip_key", "first_person_key", "waypoint_key"]);
        for (k, v) in &keys {
            assert!(!taken.contains(v), "{k}={v} is one of LarpCity's keys");
        }
        let mut vals: Vec<&str> = keys.iter().map(|(_, v)| *v).collect();
        vals.sort_unstable();
        vals.dedup();
        assert_eq!(vals.len(), keys.len(), "no two hotkeys share a key");
    }

    #[test]
    fn the_meritline_script_is_pinned_and_checks_before_it_moves_anything_in() {
        assert_eq!(Fetch::Meritline.label(), "Meritline");
        let s = meritline_script();
        for p in ["@VERSION@", "@FILE@", "@SIZE@", "@SHA256@", "@LICENSE@"] {
            assert!(!s.contains(p), "{p} left in the script");
        }
        assert_eq!(MERITLINE_SHA256.len(), 64);
        assert!(MERITLINE_SHA256.chars().all(|c| c.is_ascii_hexdigit() && !c.is_ascii_lowercase()));
        assert!(s.contains(&format!("$sha = '{MERITLINE_SHA256}'")));
        assert!(s.contains("$size = 2323456\n"));
        assert!(s.contains("$version = '1.1.0'") && s.contains("$file = 'Achievements.dll'"));
        assert!(s.contains("https://github.com/iamdopamine/Meritline/releases/download/v$version/$file"));
        // The download goes to a temporary .part file; size and hash are checked
        // before it comes anywhere near mods\.
        assert!(s.contains("[IO.Path]::GetTempPath()) \"larpcity-meritline-$PID.dll.part\""));
        let pos = |needle: &str| s.find(needle).unwrap_or_else(|| panic!("{needle} not in the script"));
        let download = pos("Get-Url $url $part");
        let size = pos("if ($len -ne $size) { throw");
        let hash = pos("if ($hash -ne $sha) { throw");
        let licence = pos("WriteAllText((Join-Path $dir 'LICENSE.txt')");
        let moved = pos("Move-Item -LiteralPath $part -Destination $near -Force");
        assert!(download < size && size < hash && hash < licence && licence < moved);
        // Removing a switched-off copy comes after the move, and the temp files go either way.
        assert!(moved < pos("Remove-Item -LiteralPath \"$dest.off\""));
        assert!(pos("} finally {\n    Remove-Item -LiteralPath $part") > moved);
    }

    #[test]
    fn every_download_script_gets_the_shared_download_and_takes_paths_literally() {
        for (name, script) in [
            ("agility", AGILITY_PS1.to_owned()),
            ("fsr", FSR_PS1.to_owned()),
            ("kerosene", kerosene_script()),
            ("meritline", meritline_script()),
            ("arabic", arabic_script()),
        ] {
            assert!(script.contains("@GET@"), "{name} has no place for the download");
            let full = script.replace("@GET@", GET_PS1);
            assert!(!full.contains('@') || !full.contains("@GET@"), "{name}");
            assert!(full.contains("function Get-Url"), "{name}");
            // The download is the shared one, with its time limits.
            assert_eq!(full.matches("& curl.exe").count(), 1, "{name}");
            assert!(full.contains("--speed-limit 1024 --speed-time 60"), "{name}");
            // Never a path read as a wildcard: `[` and `]` in a folder name work.
            for cmdlet in ["Test-Path", "Get-FileHash", "Remove-Item", "Move-Item", "Get-Item "] {
                for (at, _) in full.match_indices(cmdlet) {
                    let rest = &full[at + cmdlet.len()..];
                    assert!(rest.trim_start().starts_with("-LiteralPath"), "{name}: {cmdlet} without -LiteralPath");
                }
            }
            assert!(!full.contains("New-Item"), "{name}");
        }
    }

    #[test]
    fn get_meritline_keeps_another_achievements_dll_and_says_so() {
        let s = meritline_script();
        // Both the file and a switched-off copy are looked at before anything is downloaded.
        let check = s.find("foreach ($have in @($dest, \"$dest.off\"))").expect("existing files are checked");
        let stop = s.find("exit 2").expect("a foreign file stops the script");
        let download = s.find("Get-Url $url $part").expect("a download");
        assert!(check < stop && stop < download);
        assert!(s.contains("if ($h -ne $sha) {"));
        assert!(s.contains("is not Meritline $version (SHA-256 $h)."));
        assert!(s.contains("Nothing was changed. Rename or remove it, then get Meritline again."));
    }

    #[test]
    fn the_meritline_licence_is_a_text_file_with_the_mit_text_only() {
        let s = meritline_script();
        // Written as mods\Meritline\LICENSE.txt: never a .dll beside the mod.
        assert!(s.contains("$dir = Join-Path $root 'Meritline'"));
        assert!(s.contains("Write-Output \"  Meritline\\LICENSE.txt\""));
        assert!(MERITLINE_LICENSE.starts_with("MIT License\n\nCopyright (c) 2026 SumoNoir\n\nPermission is hereby granted"));
        assert!(MERITLINE_LICENSE.contains("OTHER DEALINGS IN THE\nSOFTWARE.\n"));
        // Its own note says what the licence leaves out, without a link.
        assert!(MERITLINE_LICENSE.contains("not\ncovered by this licence."));
        for word in ["GTA", "Grand Theft", "fandom", "://gta"] {
            assert!(!MERITLINE_LICENSE.contains(word), "{word} in the licence text");
        }
        // The licence sits inside a here-string whose closing line is intact.
        assert!(s.contains("Installed by the ViceLarp\nlauncher from the author's release.\n'@\n"));
        assert!(!MERITLINE_LICENSE.contains("\n'@"));
        assert_eq!(crate::modman::MERITLINE, "Achievements.dll");
    }
}
