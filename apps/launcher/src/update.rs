//! The updater: installs a newer ViceLarp from a zip, in place of copying it
//! over the Larp folder by hand. The zip is one the player downloaded (looked
//! for in Downloads, on the Desktop, in the Larp folder and its `updates\`:
//! [`places`]) or one [`github`] fetched from the newest build on GitHub
//! into `updates\`; either way it is installed the same way.
//!
//! A package is a zip with `build.txt` (which build it is) and
//! `manifest.sha256` (every other file's SHA-256) at its root, or in one
//! folder at the zip's root. Installing it:
//!
//! 1. [`open`]: the zip's directory, the two lists, every packaged file
//!    matched against the manifest by name. A zip without the lists is from
//!    before the updater and is refused.
//! 2. [`Package::verify`]: every file unpacked and checked (CRC-32 and
//!    SHA-256). Nothing is written.
//! 3. [`Package::stage`]: the files that differ from what is installed,
//!    unpacked into `update-staging\` and checked again while written.
//! 4. [`swap`]: a journal (`update-state.txt`) first, then each file moved
//!    aside to `<name>.old-update` and the new one moved in, `ViceLarp.exe`
//!    last (a running exe can be renamed on Windows, not overwritten). Any
//!    step failing puts back every file done so far.
//! 5. At the next start, [`recover`] undoes a swap a power cut stopped (its
//!    journal is still there) and [`sweep`] removes the files set aside.
//!
//! Only the package's own files are ever written, moved or removed: never
//! `cache\`, `data\`, saves, logs or settings, and a package that lists one
//! of them is refused. A mod the player turned off (`crate::modman`:
//! `<name>.off`) gets the update under its `.off` name and stays off.
//!
//! [`repair`] puts back the installed build's missing or damaged files from
//! that same build's zip the same way, staging only those
//! ([`Package::stage_only`]).
//!
//! Everything that touches the disk takes the folders as arguments, for the
//! tests (`update/tests.rs`), which build real zips in temporary folders.

pub mod github;
pub mod repair;
pub(crate) mod sha256;
#[cfg(test)]
mod tests;
// The mod library's downloads are read with it too (`crate::modget`).
pub(crate) mod zip;

use std::collections::HashSet;
use std::fmt::Write as _;
use std::fs;
use std::io::{Read, Write as _};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU8, AtomicUsize, Ordering};

use sha256::Sha256;

use crate::{config, modman};

/// Which build a package is: `product=`, `version=`, `commit=`, `time=`.
pub const BUILD_FILE: &str = "build.txt";
/// Every packaged file's SHA-256 but its own: `<hex> *<path>`.
pub const MANIFEST_FILE: &str = "manifest.sha256";
/// What is new in the package, for the player.
pub const WHATS_NEW_FILE: &str = "WHATS-NEW.txt";
/// The launcher, at the package's root: replaced last.
pub const EXE: &str = "ViceLarp.exe";
/// Where the files are unpacked before they are swapped in.
pub const STAGING: &str = "update-staging";
/// The swap's journal, while it runs.
pub const JOURNAL: &str = "update-state.txt";
/// Added to a replaced file's name until the next start removes it.
pub const ASIDE: &str = ".old-update";
/// What a running file (the launcher) is renamed to when an update a power
/// cut stopped is undone: Windows lets a running program be renamed, not
/// removed. Swept like [`ASIDE`].
pub const UNDONE: &str = ".undone-update";
/// What the new launcher is started with after an update.
pub const UPDATED_ARG: &str = "--updated";
/// `build.txt`'s product.
const PRODUCT: &str = "ViceLarp";
/// How a package's file name starts (any case).
const NAMES: [&str; 2] = ["vicelarp", "larpcity-v2"];
/// A zip this large is no package.
const MAX_ZIP: u64 = 2 << 30;
const MAX_BUILD_FILE: u64 = 4096;
const MAX_MANIFEST: u64 = 4 << 20;
/// What is kept of `WHATS-NEW.txt`, and the largest one read at all.
const WHATS_NEW_KEPT: usize = 64 * 1024;
const WHATS_NEW_MOST: u64 = 16 << 20;
const JOURNAL_HEAD: &str = "ViceLarp update journal 1";

/// Why a package was not installed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    /// No `build.txt` or no `manifest.sha256`: a zip from before the updater.
    BeforeUpdater,
    /// Not a zip the updater reads, or its lists are not well formed.
    Unreadable(String),
    /// A name that could land outside the Larp folder.
    UnsafeName(String),
    /// A file that does not unpack to what the zip or the manifest says.
    Damaged(String),
    /// The zip and its manifest do not list the same files, or the package
    /// would write the player's own files.
    Incomplete(String),
    /// The Larp folder could not be written before the swap.
    Disk(String),
    /// Not the zip GitHub names for this build (an update by itself).
    NotTheRelease,
    /// A file could not be replaced: which, why, and whether every file was
    /// put back.
    Swap {
        file: String,
        why: String,
        undo: Result<(), String>,
    },
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::BeforeUpdater => f.write_str(
                "This zip is from before the updater: it has no build.txt and manifest.sha256. \
                 Copy it over your Larp folder by hand this once; later builds install here.",
            ),
            Error::Unreadable(why) => {
                write!(f, "The zip could not be read: {why}. Nothing was changed.")
            }
            Error::UnsafeName(name) => write!(
                f,
                "The zip has a file name that points outside the Larp folder ({name}). Nothing was changed."
            ),
            Error::Damaged(why) => {
                write!(f, "{why}. Nothing was changed; download the zip again.")
            }
            Error::Incomplete(why) | Error::Disk(why) => write!(f, "{why}. Nothing was changed."),
            Error::NotTheRelease => f.write_str(
                "The downloaded zip is not the one GitHub names for this build. Nothing was changed; \
                 Check GitHub downloads it again.",
            ),
            Error::Swap {
                file,
                why,
                undo: Ok(()),
            } => write!(
                f,
                "{} could not be replaced ({why}). Every file was put back as it was.",
                shown(file)
            ),
            Error::Swap {
                file,
                why,
                undo: Err(stuck),
            } => write!(
                f,
                "{} could not be replaced ({why}), and these could not be put back yet: {stuck}. \
                 ViceLarp tries again at its next start.",
                shown(file)
            ),
        }
    }
}

/// A path inside a package as it may be written under the Larp folder: `/`
/// between its parts (a `\` is read as one), no `.`, `..` or empty parts,
/// nothing absolute, no drive or `:` anywhere, no NUL or other control
/// character, and no name Windows cannot hold. None: refused.
pub(crate) fn safe_path(raw: &str) -> Option<String> {
    let text = raw.replace('\\', "/");
    if text.starts_with('/') {
        return None;
    }
    let mut parts = Vec::new();
    for part in text.split('/') {
        if part.is_empty() || part == "." {
            continue;
        }
        if part == ".."
            || part.ends_with(' ')
            || part.ends_with('.')
            || part
                .chars()
                .any(|c| c.is_control() || matches!(c, ':' | '<' | '>' | '"' | '|' | '?' | '*'))
        {
            return None;
        }
        let stem = part.split('.').next().unwrap_or(part).to_ascii_uppercase();
        let device = matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
            || (stem.len() == 4
                && (stem.starts_with("COM") || stem.starts_with("LPT"))
                && stem.as_bytes()[3].is_ascii_digit());
        if device {
            return None;
        }
        parts.push(part);
    }
    if parts.is_empty() {
        return None;
    }
    Some(parts.join("/"))
}

/// A package path as Windows writes it.
pub(crate) fn shown(rel: &str) -> String {
    rel.replace('/', std::path::MAIN_SEPARATOR_STR)
}

/// `rel` under `root`, part by part.
fn under(root: &Path, rel: &str) -> PathBuf {
    rel.split('/')
        .fold(root.to_path_buf(), |path, part| path.join(part))
}

/// Where `path` is set aside while it is replaced.
fn aside(path: &Path) -> PathBuf {
    with_suffix(path, ASIDE)
}

fn with_suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(suffix);
    PathBuf::from(name)
}

/// Takes `path` out of the way: removed, or, when it cannot be (the running
/// launcher), renamed to `<name>.undone-update` for [`sweep`] to remove.
fn take_away(path: &Path) -> std::io::Result<()> {
    let Err(e) = fs::remove_file(path) else {
        return Ok(());
    };
    let undone = with_suffix(path, UNDONE);
    if is_file(&undone) {
        let _ = fs::remove_file(&undone);
    }
    fs::rename(path, &undone).map_err(|_| e)
}

fn exists(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok()
}

fn is_file(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|m| m.is_file())
}

/// Whether the package path `rel` is the player's: saves, settings, cache,
/// logs, or the updater's own working files. A package listing one is
/// refused.
fn players(rel: &str) -> bool {
    let lower = rel.to_ascii_lowercase();
    let top = lower.split('/').next().unwrap_or_default();
    let folders = ["cache", "data", "logs", "saves", "save-backups", crate::setbackup::DIR, STAGING];
    let files = [
        "game-dir.txt",
        JOURNAL,
        crate::migrate::MARK,
        crate::modlib::CACHE_FILE,
    ];
    folders.iter().any(|f| top == f.to_ascii_lowercase())
        || (!lower.contains('/') && files.iter().any(|f| lower == f.to_ascii_lowercase()))
        || lower.ends_with(".ini")
        || lower.ends_with(ASIDE)
}

// ------------------------------------------------------------- the lists ---

/// What `build.txt` says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Build {
    pub version: String,
    /// The full commit, 40 lowercase hex digits.
    pub commit: String,
    /// The commit's time, in seconds since 1970.
    pub time: u64,
}

impl Build {
    pub fn parse(text: &str) -> Result<Build, String> {
        let (mut product, mut version, mut commit, mut time) = (None, None, None, None);
        for line in text.trim_start_matches('\u{feff}').lines() {
            let Some((key, value)) = line.split_once('=') else {
                continue;
            };
            let value = value.trim();
            match key.trim() {
                "product" => product = Some(value),
                "version" => version = Some(value),
                "commit" => commit = Some(value),
                "time" => time = Some(value),
                _ => {}
            }
        }
        if product != Some(PRODUCT) {
            return Err("its build.txt is not ViceLarp's".into());
        }
        let commit = commit
            .filter(|c| c.len() == 40 && c.chars().all(|c| c.is_ascii_hexdigit()))
            .ok_or("its build.txt has no commit")?;
        let time = time
            .and_then(|t| t.parse().ok())
            .ok_or("its build.txt has no time")?;
        Ok(Build {
            version: version.unwrap_or_default().to_owned(),
            commit: commit.to_ascii_lowercase(),
            time,
        })
    }
}

/// `manifest.sha256`: each file's path in the package and its SHA-256.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Manifest {
    pub files: Vec<(String, [u8; 32])>,
}

impl Manifest {
    /// One `<64 hex> *<path>` a line (or two spaces for ` *`), LF or CRLF.
    pub fn parse(text: &str) -> Result<Manifest, Error> {
        let mut files = Vec::new();
        let mut seen = HashSet::new();
        for (n, line) in text.trim_start_matches('\u{feff}').lines().enumerate() {
            if line.trim().is_empty() {
                continue;
            }
            let bad = || {
                Error::Unreadable(format!(
                    "line {} of {MANIFEST_FILE} is not `<sha256> *<path>`",
                    n + 1
                ))
            };
            let (hex, rest) = line.split_at_checked(64).ok_or_else(bad)?;
            let sha = sha256::parse_hex(hex).ok_or_else(bad)?;
            let raw = rest
                .strip_prefix(" *")
                .or_else(|| rest.strip_prefix("  "))
                .ok_or_else(bad)?;
            let path = safe_path(raw).ok_or_else(|| Error::UnsafeName(raw.to_owned()))?;
            if !seen.insert(path.to_ascii_lowercase()) {
                return Err(Error::Unreadable(format!(
                    "{MANIFEST_FILE} lists {path} twice"
                )));
            }
            files.push((path, sha));
        }
        Ok(Manifest { files })
    }

    fn get(&self, path: &str) -> Option<[u8; 32]> {
        self.files
            .iter()
            .find(|(p, _)| p == path)
            .map(|(_, sha)| *sha)
    }
}

// ----------------------------------------------------------- the package ---

/// The folder of the zip's `build.txt` (`""` or `"Larp/"`): at the top, or
/// in one folder when the zip was made around one.
fn package_root(entries: &[zip::Entry]) -> Result<String, Error> {
    let mut found = Vec::new();
    for e in entries.iter().filter(|e| !e.dir) {
        let (dir, file) = match e.name.rsplit_once('/') {
            Some((dir, file)) => (Some(dir), file),
            None => (None, e.name.as_str()),
        };
        if !file.eq_ignore_ascii_case(BUILD_FILE) {
            continue;
        }
        match dir {
            None => return Ok(String::new()),
            Some(dir) if !dir.contains('/') => found.push(dir),
            Some(_) => {}
        }
    }
    match found.as_slice() {
        [] => Err(Error::BeforeUpdater),
        [one] => Ok(format!("{one}/")),
        _ => Err(Error::Unreadable("it holds more than one package".into())),
    }
}

/// The file `name` at the package's root.
fn at_root<'a>(entries: &'a [zip::Entry], root: &str, name: &str) -> Option<&'a zip::Entry> {
    entries.iter().find(|e| {
        !e.dir
            && e.name.len() == root.len() + name.len()
            && e.name.starts_with(root)
            && e.name[root.len()..].eq_ignore_ascii_case(name)
    })
}

/// `WHATS-NEW.txt`, its first 64 KiB, if the package has one that reads.
fn whats_new(zip: &mut zip::Zip, entries: &[zip::Entry], root: &str) -> Option<String> {
    let entry = at_root(entries, root, WHATS_NEW_FILE)?;
    if entry.size > WHATS_NEW_MOST {
        return None;
    }
    let mut kept = Vec::new();
    zip.stream(entry, |piece| {
        let room = WHATS_NEW_KEPT - kept.len();
        kept.extend_from_slice(&piece[..piece.len().min(room)]);
        Ok(())
    })
    .ok()?;
    let text = String::from_utf8_lossy(&kept);
    // Cut in the middle of a letter: that letter goes.
    let text = if entry.size as usize > WHATS_NEW_KEPT {
        text.trim_end_matches('\u{fffd}')
    } else {
        &text
    };
    Some(text.to_owned())
}

/// A file of the package: its path there, its entry, its SHA-256 (none for
/// the manifest itself, and `build.txt` if the manifest leaves it out).
struct PackFile {
    path: String,
    entry: zip::Entry,
    sha: Option<[u8; 32]>,
}

/// An open package, its files matched with its manifest.
pub struct Package {
    zip: zip::Zip,
    pub build: Build,
    files: Vec<PackFile>,
}

/// Opens the package in `zip_path`: its build, its manifest, and its files,
/// each in the manifest and each of the manifest's in the zip. Their
/// contents are checked by [`Package::verify`].
pub fn open(zip_path: &Path) -> Result<Package, Error> {
    let (mut zip, entries) = zip::Zip::open(zip_path)?;
    let root = package_root(&entries)?;
    let (Some(build_entry), Some(manifest_entry)) = (
        at_root(&entries, &root, BUILD_FILE),
        at_root(&entries, &root, MANIFEST_FILE),
    ) else {
        return Err(Error::BeforeUpdater);
    };
    let build = Build::parse(&String::from_utf8_lossy(
        &zip.read(build_entry, MAX_BUILD_FILE)?,
    ))
    .map_err(Error::Unreadable)?;
    let manifest = Manifest::parse(&String::from_utf8_lossy(
        &zip.read(manifest_entry, MAX_MANIFEST)?,
    ))?;
    let mut files = Vec::new();
    let mut seen = HashSet::new();
    for e in entries.iter().filter(|e| !e.dir) {
        let Some(path) = e.name.strip_prefix(root.as_str()) else {
            continue;
        };
        if !seen.insert(path.to_ascii_lowercase()) {
            return Err(Error::Unreadable(format!("it holds {path} twice")));
        }
        if players(path) {
            return Err(Error::Incomplete(format!(
                "The package would write {}, which is yours, not the package's",
                shown(path)
            )));
        }
        let sha = manifest.get(path);
        let lists = e.name == manifest_entry.name || e.name == build_entry.name;
        if sha.is_none() && !lists {
            return Err(Error::Incomplete(format!(
                "{} is in the zip but not in its manifest",
                shown(path)
            )));
        }
        files.push(PackFile {
            path: path.to_owned(),
            entry: e.clone(),
            sha,
        });
    }
    if let Some((path, _)) = manifest
        .files
        .iter()
        .find(|(path, _)| !files.iter().any(|f| f.path == *path))
    {
        return Err(Error::Incomplete(format!(
            "{} is in the manifest but not in the zip",
            shown(path)
        )));
    }
    Ok(Package { zip, build, files })
}

/// How far an install has come: its stage, and files done of how many.
#[derive(Debug, Default)]
pub struct Progress {
    stage: AtomicU8,
    done: AtomicUsize,
    total: AtomicUsize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stage {
    Reading,
    Checking,
    Unpacking,
    Replacing,
}

impl Stage {
    pub fn label(self) -> &'static str {
        match self {
            Stage::Reading => "Reading the zip",
            Stage::Checking => "Checking every file",
            Stage::Unpacking => "Unpacking into update-staging",
            Stage::Replacing => "Replacing files",
        }
    }
}

impl Progress {
    fn begin(&self, stage: Stage, total: usize) {
        self.stage.store(stage as u8, Ordering::Relaxed);
        self.done.store(0, Ordering::Relaxed);
        self.total.store(total, Ordering::Relaxed);
    }

    fn step(&self) {
        self.done.fetch_add(1, Ordering::Relaxed);
    }

    /// At `stage`, `done` of `total`: the preview's stand-ins.
    #[cfg(feature = "preview")]
    pub fn stand_in(stage: Stage, done: usize, total: usize) -> Progress {
        let progress = Progress::default();
        progress.begin(stage, total);
        progress.done.store(done, Ordering::Relaxed);
        progress
    }

    /// The stage, files done, files in all.
    pub fn now(&self) -> (Stage, usize, usize) {
        let stage = match self.stage.load(Ordering::Relaxed) {
            1 => Stage::Checking,
            2 => Stage::Unpacking,
            3 => Stage::Replacing,
            _ => Stage::Reading,
        };
        (
            stage,
            self.done.load(Ordering::Relaxed),
            self.total.load(Ordering::Relaxed),
        )
    }
}

/// The SHA-256 of the file at `path`, if it is a file that reads.
fn file_sha(path: &Path) -> Option<[u8; 32]> {
    if !is_file(path) {
        return None;
    }
    let mut file = fs::File::open(path).ok()?;
    let mut sha = Sha256::default();
    let mut buf = vec![0u8; 64 * 1024];
    loop {
        let n = file.read(&mut buf).ok()?;
        if n == 0 {
            break;
        }
        sha.update(&buf[..n]);
    }
    Some(sha.finish())
}

/// Where a packaged file goes, from the root: its own path, or the `.off`
/// name of a mod the player turned off, so it stays off.
fn target_of(root: &Path, rel: &str) -> String {
    let path = under(root, rel);
    let is_mod = path
        .file_name()
        .and_then(|n| n.to_str())
        .and_then(modman::classify)
        .is_some_and(|(_, on)| on);
    let in_mods = path
        .parent()
        .is_some_and(|dir| modman::mod_dirs(root).iter().any(|d| d == dir));
    if is_mod && in_mods && !exists(&path) {
        let off = modman::disabled_name(rel);
        if is_file(&under(root, &off)) {
            return off;
        }
    }
    if !exists(&path)
        && let Some(found) = on_disk(root, rel)
    {
        return found;
    }
    rel.to_owned()
}

/// `rel` as it is spelled under `root` when only its case differs, as
/// Windows finds it whatever the case (a file named by hand, a folder made
/// by another tool); none when it is not there. On Windows the path itself
/// is found first; elsewhere (the preview, the tests) each part is looked
/// for.
fn on_disk(root: &Path, rel: &str) -> Option<String> {
    let mut dir = root.to_path_buf();
    let mut parts = Vec::new();
    for part in rel.split('/') {
        let name = if exists(&dir.join(part)) {
            part.to_owned()
        } else {
            fs::read_dir(&dir).ok()?.flatten().find_map(|e| {
                e.file_name()
                    .to_str()
                    .filter(|n| n.eq_ignore_ascii_case(part))
                    .map(str::to_owned)
            })?
        };
        dir.push(&name);
        parts.push(name);
    }
    Some(parts.join("/"))
}

/// The order files are swapped in: by path, then `build.txt`, the
/// manifest, and the launcher last.
fn order(target: &str) -> (u8, String) {
    let last = [BUILD_FILE, MANIFEST_FILE, EXE]
        .iter()
        .position(|n| target.eq_ignore_ascii_case(n))
        .map_or(0, |i| i as u8 + 1);
    (last, target.to_owned())
}

/// One file to swap in: its place from the root, and its staged copy.
#[derive(Debug)]
struct Step {
    target: String,
    staged: PathBuf,
}

/// A package unpacked into `update-staging\`, ready to swap in.
#[derive(Debug)]
pub struct Staged {
    root: PathBuf,
    pub build: Build,
    steps: Vec<Step>,
}

impl Staged {
    /// Where each staged file goes, from the root, in the order they go in.
    pub fn targets(&self) -> Vec<String> {
        self.steps.iter().map(|s| s.target.clone()).collect()
    }
}

impl Package {
    /// Unpacks every file, checking its CRC-32 and SHA-256 against the zip
    /// and the manifest. Nothing is written.
    pub fn verify(&mut self, progress: &Progress) -> Result<(), Error> {
        let Package { zip, files, .. } = self;
        progress.begin(Stage::Checking, files.len());
        for f in files.iter() {
            let mut sha = Sha256::default();
            zip.stream(&f.entry, |piece| {
                sha.update(piece);
                Ok(())
            })?;
            if f.sha.is_some_and(|want| sha.finish() != want) {
                return Err(Error::Damaged(format!(
                    "{} does not match the package's manifest",
                    shown(&f.path)
                )));
            }
            progress.step();
        }
        Ok(())
    }

    /// Unpacks the files that differ from those installed under `root` into
    /// `root\update-staging\` (a leftover one is emptied first), checking
    /// each again as it is written. On any error the folder is removed.
    pub fn stage(&mut self, root: &Path, progress: &Progress) -> Result<Staged, Error> {
        self.stage_some(root, None, progress)
    }

    /// [`Package::stage`] for the package's files in `only` (their paths
    /// in lowercase) and no other: a repair puts back the files missing or
    /// damaged, and leaves the rest as they are.
    pub fn stage_only(
        &mut self,
        root: &Path,
        only: &HashSet<String>,
        progress: &Progress,
    ) -> Result<Staged, Error> {
        self.stage_some(root, Some(only), progress)
    }

    fn stage_some(
        &mut self,
        root: &Path,
        only: Option<&HashSet<String>>,
        progress: &Progress,
    ) -> Result<Staged, Error> {
        let staging = root.join(STAGING);
        if exists(&staging) {
            fs::remove_dir_all(&staging)
                .map_err(|e| Error::Disk(format!("{STAGING} could not be emptied ({e})")))?;
        }
        let staged = self.stage_into(root, &staging, only, progress);
        if staged.is_err() {
            let _ = fs::remove_dir_all(&staging);
        }
        staged
    }

    fn stage_into(
        &mut self,
        root: &Path,
        staging: &Path,
        only: Option<&HashSet<String>>,
        progress: &Progress,
    ) -> Result<Staged, Error> {
        let Package { zip, files, build } = self;
        let need = files
            .iter()
            .filter(|f| only.is_none_or(|only| only.contains(&f.path.to_ascii_lowercase())))
            .map(|f| f.entry.size)
            .sum::<u64>();
        room_for(need, crate::ready::disk_free(root)).map_err(Error::Disk)?;
        progress.begin(Stage::Unpacking, files.len());
        let mut steps = Vec::new();
        for f in files.iter() {
            if only.is_some_and(|only| !only.contains(&f.path.to_ascii_lowercase())) {
                progress.step();
                continue;
            }
            let target = target_of(root, &f.path);
            // A file already as the package has it (a font, most often) is left be.
            if f.sha.is_none() || file_sha(&under(root, &target)) != f.sha {
                let staged = under(staging, &f.path);
                write_checked(zip, f, &staged)?;
                steps.push(Step { target, staged });
            }
            progress.step();
        }
        steps.sort_by_cached_key(|s| order(&s.target));
        Ok(Staged {
            root: root.to_owned(),
            build: build.clone(),
            steps,
        })
    }
}

/// Room left on the drive past the files an update unpacks.
pub const ROOM_PAST: u64 = 256 << 20;

/// Whether `free` bytes on the Larp folder's drive hold `need` bytes of
/// files to unpack and [`ROOM_PAST`] more, said before a file is written
/// (an unknown amount is let through: the writes still fail cleanly).
pub fn room_for(need: u64, free: Option<u64>) -> Result<(), String> {
    let want = need.saturating_add(ROOM_PAST);
    match free {
        Some(free) if free < want => Err(format!(
            "Unpacking needs {} free on the Larp folder's drive and {} is free: make room, then try again",
            crate::fmt::bytes(want),
            crate::fmt::bytes(free)
        )),
        _ => Ok(()),
    }
}

/// Unpacks `f` to `to`, checked, and on the disk for good before the swap.
fn write_checked(zip: &mut zip::Zip, f: &PackFile, to: &Path) -> Result<(), Error> {
    let failed = |e: std::io::Error| {
        Error::Disk(format!(
            "{} could not be written in {STAGING} ({e})",
            shown(&f.path)
        ))
    };
    if let Some(dir) = to.parent() {
        fs::create_dir_all(dir).map_err(failed)?;
    }
    let mut out = fs::File::create(to).map_err(failed)?;
    let mut sha = Sha256::default();
    zip.stream(&f.entry, |piece| {
        sha.update(piece);
        out.write_all(piece).map_err(failed)
    })?;
    if f.sha.is_some_and(|want| sha.finish() != want) {
        return Err(Error::Damaged(format!(
            "{} does not match the package's manifest",
            shown(&f.path)
        )));
    }
    out.sync_all().map_err(failed)
}

// -------------------------------------------------------------- the swap ---

/// What an update installed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Installed {
    pub build: Build,
    /// Files replaced or added.
    pub replaced: usize,
}

/// A file swapped so far: where, whether the old one was set aside, whether
/// the new one is in place, the folders made for it.
struct Done {
    target: PathBuf,
    aside: Option<PathBuf>,
    placed: bool,
    made: Vec<PathBuf>,
}

/// Swaps the staged files in, `ViceLarp.exe` last, under a journal; on any
/// failure every file done is put back. The files set aside stay until the
/// next start ([`sweep`]).
pub fn swap(staged: Staged, progress: &Progress) -> Result<Installed, Error> {
    let Staged {
        root, build, steps, ..
    } = staged;
    let staging = root.join(STAGING);
    let fail = |e: Error| {
        let _ = fs::remove_dir_all(&staging);
        e
    };
    // An earlier update a power cut stopped is not all put back yet: its
    // old files are the only copies, and stay until a start puts them back.
    if exists(&root.join(JOURNAL)) {
        return Err(fail(Error::Disk(format!(
            "an earlier update did not finish and {JOURNAL} is still there: start ViceLarp again to put its files back first"
        ))));
    }
    // An earlier update's old files go first: none may pass for this one's.
    for step in &steps {
        let old = aside(&under(&root, &step.target));
        if exists(&old) {
            fs::remove_file(&old).map_err(|e| {
                fail(Error::Disk(format!(
                    "{}{ASIDE} could not be removed ({e})",
                    shown(&step.target)
                )))
            })?;
        }
    }
    // What a start after a power cut puts back: `r` a file replaced, `n` new.
    let mut journal = format!("{JOURNAL_HEAD}\ncommit={}\n", build.commit);
    for step in &steps {
        let flag = if exists(&under(&root, &step.target)) {
            'r'
        } else {
            'n'
        };
        let _ = writeln!(journal, "{flag} {}", step.target);
    }
    config::write_replacing(&root.join(JOURNAL), journal)
        .map_err(|e| fail(Error::Disk(format!("{JOURNAL} could not be written ({e})"))))?;
    progress.begin(Stage::Replacing, steps.len());
    let mut done = Vec::new();
    for step in &steps {
        if let Err(why) = replace(&root, step, &mut done) {
            return Err(fail(give_back(&root, &done, &step.target, why)));
        }
        progress.step();
    }
    // Finished when the journal is gone.
    if let Err(e) = fs::remove_file(root.join(JOURNAL)) {
        return Err(fail(give_back(&root, &done, JOURNAL, e.to_string())));
    }
    let _ = fs::remove_dir_all(&staging);
    Ok(Installed {
        build,
        replaced: steps.len(),
    })
}

/// Puts back what was done, and says why it was.
fn give_back(root: &Path, done: &[Done], file: &str, why: String) -> Error {
    let undo = undo(done);
    if undo.is_ok() {
        let _ = fs::remove_file(root.join(JOURNAL));
    }
    Error::Swap {
        file: file.to_owned(),
        why,
        undo,
    }
}

/// Swaps one file in, recording each change in `done` as it is made.
fn replace(root: &Path, step: &Step, done: &mut Vec<Done>) -> Result<(), String> {
    let target = under(root, &step.target);
    match fs::symlink_metadata(&target) {
        Ok(meta) if meta.is_dir() => return Err("a folder has its name".into()),
        Ok(_) => {
            let old = aside(&target);
            if exists(&old) {
                fs::remove_file(&old)
                    .map_err(|e| format!("its older {ASIDE} could not be removed: {e}"))?;
            }
            fs::rename(&target, &old).map_err(|e| format!("it could not be moved aside: {e}"))?;
            done.push(Done {
                target: target.clone(),
                aside: Some(old),
                placed: false,
                made: Vec::new(),
            });
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            let mut made = Vec::new();
            let parents = make_parents(root, &target, &mut made);
            done.push(Done {
                target: target.clone(),
                aside: None,
                placed: false,
                made,
            });
            parents.map_err(|e| format!("its folder could not be made: {e}"))?;
        }
        Err(e) => return Err(e.to_string()),
    }
    fs::rename(&step.staged, &target)
        .map_err(|e| format!("the new file could not be put in place: {e}"))?;
    if let Some(last) = done.last_mut() {
        last.placed = true;
    }
    Ok(())
}

/// Makes the folders missing between `root` and `target`, listing each in
/// `made`.
fn make_parents(root: &Path, target: &Path, made: &mut Vec<PathBuf>) -> std::io::Result<()> {
    let mut missing = Vec::new();
    let mut dir = target.parent();
    while let Some(d) = dir {
        if d == root || exists(d) {
            break;
        }
        missing.push(d.to_owned());
        dir = d.parent();
    }
    for d in missing.into_iter().rev() {
        fs::create_dir(&d)?;
        made.push(d);
    }
    Ok(())
}

/// Puts back every file in `done`, last first: the new one removed, the old
/// one renamed back, the folders made for it removed.
fn undo(done: &[Done]) -> Result<(), String> {
    let mut stuck = Vec::new();
    for d in done.iter().rev() {
        if d.placed
            && let Err(e) = fs::remove_file(&d.target)
        {
            stuck.push(format!("{} ({e})", d.target.display()));
            continue;
        }
        if let Some(old) = &d.aside
            && let Err(e) = fs::rename(old, &d.target)
        {
            stuck.push(format!("{} ({e})", d.target.display()));
        }
        for dir in d.made.iter().rev() {
            let _ = fs::remove_dir(dir);
        }
    }
    if stuck.is_empty() {
        Ok(())
    } else {
        Err(stuck.join(", "))
    }
}

/// Installs the package in `zip_path` over `root`: open, verify, stage,
/// swap.
pub fn install(zip_path: &Path, root: &Path, progress: &Progress) -> Result<Installed, Error> {
    progress.begin(Stage::Reading, 0);
    let mut package = open(zip_path)?;
    package.verify(progress)?;
    let staged = package.stage(root, progress)?;
    drop(package);
    swap(staged, progress)
}

/// Whether the file at `zip_path` has the SHA-256 `sha` (64 hex digits):
/// before an update by itself, which no one looks at first.
pub fn is_release(zip_path: &Path, sha: &str) -> Result<(), Error> {
    use std::io::Read as _;
    let want = sha256::parse_hex(sha.trim()).ok_or(Error::NotTheRelease)?;
    let unread = |e: std::io::Error| Error::Unreadable(e.to_string());
    let mut file = fs::File::open(zip_path).map_err(unread)?;
    let mut hash = Sha256::default();
    let mut piece = vec![0u8; 1 << 16];
    loop {
        match file.read(&mut piece) {
            Ok(0) => break,
            Ok(n) => hash.update(&piece[..n]),
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            Err(e) => return Err(unread(e)),
        }
    }
    if hash.finish() == want { Ok(()) } else { Err(Error::NotTheRelease) }
}

/// Starts the launcher at `root` again, told it was just updated.
pub fn restart(root: &Path) -> std::io::Result<()> {
    std::process::Command::new(root.join(EXE))
        .arg(UPDATED_ARG)
        .current_dir(root)
        .spawn()
        .map(drop)
}

// ------------------------------------------------------------- the start ---

/// At every start, before anything else uses the folder: an update a power
/// cut stopped (its journal is still there) is undone, and the staging
/// folder an update left is removed. Some when there was one to undo:
/// whether every file was put back.
pub fn recover(root: &Path) -> Option<Result<(), String>> {
    let journal = root.join(JOURNAL);
    let undone = is_file(&journal).then(|| undo_journal(root, &journal));
    let staging = root.join(STAGING);
    if exists(&staging) {
        let _ = fs::remove_dir_all(&staging);
    }
    undone
}

fn undo_journal(root: &Path, journal: &Path) -> Result<(), String> {
    let text =
        fs::read_to_string(journal).map_err(|e| format!("{JOURNAL} could not be read ({e})"))?;
    let mut lines = text.lines();
    if lines.next().map(str::trim) != Some(JOURNAL_HEAD) {
        return Err(format!("{JOURNAL} is not the updater's"));
    }
    let steps: Vec<(bool, String)> = lines
        .filter_map(|line| {
            let (flag, path) = line.split_once(' ')?;
            let new = match flag {
                "r" => false,
                "n" => true,
                _ => return None,
            };
            Some((new, safe_path(path)?))
        })
        .collect();
    let mut stuck = Vec::new();
    for (new, rel) in steps.iter().rev() {
        let target = under(root, rel);
        let old = aside(&target);
        let put_back = if is_file(&old) {
            (if is_file(&target) {
                take_away(&target)
            } else {
                Ok(())
            })
            .and_then(|()| fs::rename(&old, &target))
        } else if *new && is_file(&target) {
            take_away(&target)
        } else {
            Ok(())
        };
        if let Err(e) = put_back {
            stuck.push(format!("{} ({e})", shown(rel)));
        }
    }
    if !stuck.is_empty() {
        return Err(stuck.join(", "));
    }
    fs::remove_file(journal).map_err(|e| format!("{JOURNAL} could not be removed ({e})"))
}

/// Removes the files an update set aside (`<name>.old-update`, and
/// `<name>.undone-update` from an update undone): those of the installed
/// manifest's paths, the launcher's and the package's two lists. What
/// could not be removed yet (the old launcher, while it is still closing)
/// is returned. Never while a journal is there: the files set aside are
/// then the only copies of the ones before the update.
pub fn sweep(root: &Path) -> Vec<PathBuf> {
    if exists(&root.join(JOURNAL)) {
        return Vec::new();
    }
    let mut paths: Vec<String> = [EXE, BUILD_FILE, MANIFEST_FILE].map(String::from).to_vec();
    if let Ok(text) = fs::read_to_string(root.join(MANIFEST_FILE))
        && let Ok(manifest) = Manifest::parse(&text)
    {
        paths.extend(manifest.files.into_iter().map(|(path, _)| path));
    }
    // The manifest lists the launcher too: each file once.
    paths.sort();
    paths.dedup();
    let mut stuck = Vec::new();
    for rel in paths {
        let mut names = vec![rel.clone()];
        if modman::classify(rel.rsplit('/').next().unwrap_or_default()).is_some_and(|(_, on)| on) {
            names.push(modman::disabled_name(&rel));
        }
        for name in names {
            let file = under(root, &name);
            for old in [aside(&file), with_suffix(&file, UNDONE)] {
                if is_file(&old) && fs::remove_file(&old).is_err() {
                    stuck.push(old);
                }
            }
        }
    }
    stuck
}

/// The installed build, from `root\build.txt`.
pub fn installed(root: &Path) -> Option<Build> {
    Build::parse(&fs::read_to_string(root.join(BUILD_FILE)).ok()?).ok()
}

// ------------------------------------------------------------ candidates ---

/// The build this launcher is, as CI stamped it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stamp {
    pub commit: String,
    pub time: u64,
}

/// A stamp from the build's two values; none unless both are there (a
/// local build has neither).
pub fn stamp(commit: Option<&str>, time: Option<&str>) -> Option<Stamp> {
    let commit = commit?.trim();
    let time = time?.trim().parse().ok()?;
    (!commit.is_empty()).then(|| Stamp {
        commit: commit.to_ascii_lowercase(),
        time,
    })
}

/// The running build's stamp (`crate::BUILD_SHA`, `crate::BUILD_TIME`).
pub fn running() -> Option<Stamp> {
    stamp(crate::BUILD_SHA, crate::BUILD_TIME)
}

/// A package next to the running build.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Relation {
    /// Made later, from another commit.
    Newer,
    /// Not newer: made earlier, or at the same time from another commit.
    Older,
    /// The running build's own commit.
    Same,
    /// The running build has no stamp (a local build).
    Unknown,
}

pub fn relation(running: Option<&Stamp>, commit: &str, time: u64) -> Relation {
    let Some(running) = running else {
        return Relation::Unknown;
    };
    if commit.eq_ignore_ascii_case(&running.commit) {
        Relation::Same
    } else if time > running.time {
        Relation::Newer
    } else {
        Relation::Older
    }
}

/// A ViceLarp zip found (or picked), by its `build.txt`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Candidate {
    pub path: PathBuf,
    pub version: String,
    /// The full commit, lowercase.
    pub commit: String,
    /// The commit's time, in seconds since 1970.
    pub time: u64,
    /// Its `WHATS-NEW.txt` (the first 64 KiB), if it has one.
    /// Shared, not copied: the window copies candidates often.
    pub whats_new: Option<std::sync::Arc<str>>,
}

impl Candidate {
    /// The commit's first 8 digits.
    pub fn short(&self) -> &str {
        short(&self.commit)
    }

    pub fn file_name(&self) -> String {
        self.path.file_name().map_or_else(
            || self.path.display().to_string(),
            |n| n.to_string_lossy().into_owned(),
        )
    }

    pub fn relation(&self, running: Option<&Stamp>) -> Relation {
        relation(running, &self.commit, self.time)
    }
}

/// A commit's first 8 digits.
pub fn short(commit: &str) -> &str {
    commit.get(..8).unwrap_or(commit)
}

/// Reads a zip's `build.txt` (and `WHATS-NEW.txt`) from its directory and
/// those two entries alone. A zip without `build.txt` and
/// `manifest.sha256` is [`Error::BeforeUpdater`].
pub fn candidate(zip_path: &Path) -> Result<Candidate, Error> {
    let (mut zip, entries) = zip::Zip::open(zip_path)?;
    let root = package_root(&entries)?;
    let (Some(build_entry), Some(_)) = (
        at_root(&entries, &root, BUILD_FILE),
        at_root(&entries, &root, MANIFEST_FILE),
    ) else {
        return Err(Error::BeforeUpdater);
    };
    let build = Build::parse(&String::from_utf8_lossy(
        &zip.read(build_entry, MAX_BUILD_FILE)?,
    ))
    .map_err(Error::Unreadable)?;
    Ok(Candidate {
        path: zip_path.to_owned(),
        version: build.version,
        commit: build.commit,
        time: build.time,
        whats_new: whats_new(&mut zip, &entries, &root).map(std::sync::Arc::from),
    })
}

/// Whether a file name is a ViceLarp zip's: `ViceLarp-1a2b3c4d.zip`,
/// GitHub's `vicelarp-<sha>.zip`, `LarpCity-V2-....zip`.
pub fn zip_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    lower.ends_with(".zip") && NAMES.iter().any(|n| lower.starts_with(n))
}

/// The ViceLarp zips in `dirs` (under 2 GiB, with a readable `build.txt`),
/// newest first, one per commit.
pub fn candidates(dirs: &[PathBuf]) -> Vec<Candidate> {
    let mut found = every_zip(dirs);
    found.sort_by(|a, b| b.time.cmp(&a.time).then_with(|| a.path.cmp(&b.path)));
    found.dedup_by(|later, kept| later.commit == kept.commit);
    found
}

/// Every ViceLarp zip in `dirs` (under 2 GiB, with a readable `build.txt`),
/// each folder looked in once, two of one build both kept.
fn every_zip(dirs: &[PathBuf]) -> Vec<Candidate> {
    let mut found: Vec<Candidate> = Vec::new();
    let mut looked: Vec<&PathBuf> = Vec::new();
    for dir in dirs {
        if looked.contains(&dir) {
            continue;
        }
        looked.push(dir);
        let Ok(list) = fs::read_dir(dir) else {
            continue;
        };
        for entry in list.flatten() {
            let name = entry.file_name();
            if !name.to_str().is_some_and(zip_name) {
                continue;
            }
            let path = entry.path();
            if !fs::metadata(&path).is_ok_and(|m| m.is_file() && m.len() < MAX_ZIP) {
                continue;
            }
            if let Ok(c) = candidate(&path) {
                found.push(c);
            }
        }
    }
    found
}

/// The newest of `found` that is newer than the running build; none for a
/// local build.
pub fn newest_newer<'a>(found: &'a [Candidate], running: Option<&Stamp>) -> Option<&'a Candidate> {
    found
        .iter()
        .filter(|c| c.relation(running) == Relation::Newer)
        .max_by_key(|c| c.time)
}

/// The build to go back to: the newest zip found that is older than the
/// running build (the updater keeps one in `updates\` for this:
/// `github::old_downloads`). None for a local build.
pub fn newest_older<'a>(found: &'a [Candidate], running: Option<&Stamp>) -> Option<&'a Candidate> {
    found
        .iter()
        .filter(|c| c.relation(running) == Relation::Older)
        .max_by_key(|c| c.time)
}

/// The player's Downloads folder.
#[cfg(windows)]
pub fn downloads() -> Option<PathBuf> {
    use windows::Win32::UI::Shell::FOLDERID_Downloads;
    crate::share::export::known_folder(&FOLDERID_Downloads, "Downloads").ok()
}

/// Elsewhere (the preview): `~/Downloads`.
#[cfg(not(windows))]
pub fn downloads() -> Option<PathBuf> {
    std::env::var_os("HOME").map(|home| PathBuf::from(home).join("Downloads"))
}

/// The player's Desktop.
#[cfg(windows)]
pub fn desktop() -> Option<PathBuf> {
    use windows::Win32::UI::Shell::FOLDERID_Desktop;
    crate::share::export::known_folder(&FOLDERID_Desktop, "Desktop").ok()
}

/// Elsewhere (the preview): `~/Desktop`.
#[cfg(not(windows))]
pub fn desktop() -> Option<PathBuf> {
    std::env::var_os("HOME").map(|home| PathBuf::from(home).join("Desktop"))
}

/// Where the zips are looked for: `downloads`, the `desktop`, the Larp
/// folder `root` and its `updates\` (where [`github`] puts them), each once.
pub fn places(downloads: Option<PathBuf>, desktop: Option<PathBuf>, root: &Path) -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = Vec::new();
    for dir in downloads.into_iter().chain(desktop).chain([root.join(github::FOLDER), root.to_owned()]) {
        if !dirs.contains(&dir) {
            dirs.push(dir);
        }
    }
    dirs
}

/// Which of [`places`] `zip` is in, in a few words.
pub fn place_of(zip: &Path, downloads: Option<&Path>, desktop: Option<&Path>, root: &Path) -> &'static str {
    let dir = zip.parent();
    if dir == Some(root.join(github::FOLDER).as_path()) {
        "From GitHub"
    } else if dir.is_some() && dir == downloads {
        "In Downloads"
    } else if dir.is_some() && dir == desktop {
        "On the Desktop"
    } else if dir == Some(root) {
        "In the Larp folder"
    } else {
        "Chosen zip"
    }
}
