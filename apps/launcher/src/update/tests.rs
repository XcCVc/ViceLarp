//! The updater against real zips, written here into temporary folders:
//! stored and deflated files, packages good and bad, swaps that fail half
//! way, and starts after a cut-short update. The repair's tests
//! (`repair/tests.rs`) write their folders and zips with the same helpers.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use super::*;
use crate::crc32;

// ------------------------------------------------------ a small zip writer ---

/// How a test file goes into the zip.
#[derive(Clone, Copy)]
enum How {
    Stored,
    Deflated,
}

/// One file of a test zip, with what may be made wrong in it.
struct Item {
    name: String,
    data: Vec<u8>,
    how: How,
    method: Option<u16>,
    flags: u16,
    crc: Option<u32>,
    size: Option<u32>,
}

fn item(name: &str, data: &[u8], how: How) -> Item {
    Item {
        name: name.to_owned(),
        data: data.to_vec(),
        how,
        method: None,
        flags: 0,
        crc: None,
        size: None,
    }
}

/// A zip of `items`, as a zip tool writes one: local headers and data, the
/// central directory, the end record with `comment`.
fn zip_bytes(items: &[Item], comment: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut dir = Vec::new();
    for it in items {
        let packed = match it.how {
            How::Stored => it.data.clone(),
            How::Deflated => miniz_oxide::deflate::compress_to_vec(&it.data, 6),
        };
        let method = it.method.unwrap_or(match it.how {
            How::Stored => 0,
            How::Deflated => 8,
        });
        let crc = it.crc.unwrap_or_else(|| crc32::of(&[&it.data]));
        let size = it.size.unwrap_or(it.data.len() as u32);
        let offset = out.len() as u32;
        let name = it.name.as_bytes();
        // The local header, with an extra field the directory does not
        // have: the data is found through the local lengths.
        let extra = [0xCAu8, 0xFE, 4, 0, 1, 2, 3, 4];
        out.extend_from_slice(&0x0403_4b50u32.to_le_bytes());
        for v in [20u16, it.flags, method, 0, 0x21] {
            out.extend_from_slice(&v.to_le_bytes());
        }
        for v in [crc, packed.len() as u32, size] {
            out.extend_from_slice(&v.to_le_bytes());
        }
        out.extend_from_slice(&(name.len() as u16).to_le_bytes());
        out.extend_from_slice(&(extra.len() as u16).to_le_bytes());
        out.extend_from_slice(name);
        out.extend_from_slice(&extra);
        out.extend_from_slice(&packed);

        dir.extend_from_slice(&0x0201_4b50u32.to_le_bytes());
        for v in [0x031Eu16, 20, it.flags, method, 0, 0x21] {
            dir.extend_from_slice(&v.to_le_bytes());
        }
        for v in [crc, packed.len() as u32, size] {
            dir.extend_from_slice(&v.to_le_bytes());
        }
        for v in [name.len() as u16, 0, 0, 0, 0] {
            dir.extend_from_slice(&v.to_le_bytes());
        }
        dir.extend_from_slice(&0u32.to_le_bytes());
        dir.extend_from_slice(&offset.to_le_bytes());
        dir.extend_from_slice(name);
    }
    let dir_at = out.len() as u32;
    out.extend_from_slice(&dir);
    out.extend_from_slice(&0x0605_4b50u32.to_le_bytes());
    for v in [0u16, 0, items.len() as u16, items.len() as u16] {
        out.extend_from_slice(&v.to_le_bytes());
    }
    out.extend_from_slice(&(dir.len() as u32).to_le_bytes());
    out.extend_from_slice(&dir_at.to_le_bytes());
    out.extend_from_slice(&(comment.len() as u16).to_le_bytes());
    out.extend_from_slice(comment);
    out
}

pub(super) const COMMIT: &str = "1a2b3c4d5e6f708192a3b4c5d6e7f8091a2b3c4d";
pub(super) const TIME: u64 = 1_765_400_000;

pub(super) fn build_txt(commit: &str, time: u64) -> String {
    format!("product=ViceLarp\nversion=2.0.0-amd\ncommit={commit}\ntime={time}\n")
}

/// A package's files plus its `build.txt` and `manifest.sha256` as CI
/// writes them (the manifest lists `build.txt`, not itself).
pub(super) fn package_files(
    files: &[(&str, &[u8])],
    commit: &str,
    time: u64,
) -> Vec<(String, Vec<u8>)> {
    let mut all: Vec<(String, Vec<u8>)> = files
        .iter()
        .map(|(n, d)| ((*n).to_owned(), d.to_vec()))
        .collect();
    all.push((BUILD_FILE.into(), build_txt(commit, time).into_bytes()));
    all.sort();
    let manifest: String = all
        .iter()
        .map(|(n, d)| format!("{} *{n}\n", sha256::hex(&sha256::digest(d))))
        .collect();
    all.push((MANIFEST_FILE.into(), manifest.into_bytes()));
    all
}

/// Writes `files` as a zip at `path`, under `prefix` (`""` or `"Larp/"`),
/// every other file deflated.
pub(super) fn write_zip(path: &Path, files: &[(String, Vec<u8>)], prefix: &str) {
    let items: Vec<Item> = files
        .iter()
        .enumerate()
        .map(|(i, (n, d))| {
            item(
                &format!("{prefix}{n}"),
                d,
                if i % 2 == 0 {
                    How::Deflated
                } else {
                    How::Stored
                },
            )
        })
        .collect();
    std::fs::write(path, zip_bytes(&items, b"")).unwrap();
}

/// A folder of its own under the system's temporary folder.
pub(super) fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("larp-update-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

pub(super) fn put(root: &Path, rel: &str, data: &[u8]) {
    let path = under(root, rel);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, data).unwrap();
}

pub(super) fn get(root: &Path, rel: &str) -> Option<Vec<u8>> {
    std::fs::read(under(root, rel)).ok()
}

/// Every file and folder under `root`, with each file's bytes.
pub(super) fn tree(root: &Path) -> BTreeMap<String, Option<Vec<u8>>> {
    let mut out = BTreeMap::new();
    let mut stack = vec![root.to_owned()];
    while let Some(dir) = stack.pop() {
        for entry in std::fs::read_dir(&dir).unwrap().flatten() {
            let path = entry.path();
            let rel = path
                .strip_prefix(root)
                .unwrap()
                .to_string_lossy()
                .replace('\\', "/");
            if entry.file_type().unwrap().is_dir() {
                out.insert(format!("{rel}/"), None);
                stack.push(path);
            } else {
                out.insert(rel, Some(std::fs::read(&path).unwrap()));
            }
        }
    }
    out
}

/// A Larp folder as a player has it: an older build, and their own files.
fn installed_folder(root: &Path) {
    put(root, EXE, b"old launcher");
    put(root, "bin/larp.exe", b"old larp");
    put(root, "bin/shader-replace/a.bin", b"old shader table");
    put(root, "mods/Kerosene.asi", b"old kerosene");
    put(root, "mods/README.txt", b"mods readme");
    put(root, "fonts/Amiri-Regular.ttf", b"the same font");
    put(root, "README-ViceLarp.txt", b"old readme");
    put(root, "cache/shaders/0001.bin", b"compiled shader");
    put(root, "data/saves/slot1.sav", b"a save");
    put(root, "launcher.ini", b"[launcher]\ngame_dir=D:\\Game\n");
    put(root, "controls.ini", b"controls");
    let old = package_files(
        &[
            (EXE, b"old launcher".as_slice()),
            ("bin/larp.exe", b"old larp".as_slice()),
        ],
        &"0".repeat(40),
        TIME - 1000,
    );
    for (n, d) in &old {
        if n == BUILD_FILE || n == MANIFEST_FILE {
            put(root, n, d);
        }
    }
}

/// The newer package's files.
fn newer_files() -> Vec<(&'static str, &'static [u8])> {
    [
        (EXE, "new launcher"),
        ("bin/larp.exe", "new larp"),
        ("bin/shader-replace/a.bin", "new shader table"),
        ("mods/Kerosene.asi", "new kerosene"),
        ("mods/README.txt", "mods readme"),
        ("fonts/Amiri-Regular.ttf", "the same font"),
        ("README-ViceLarp.txt", "new readme"),
        ("gg-sdk/gg_engine.h", "// the header"),
        (WHATS_NEW_FILE, "Faster starts.\r\nFewer hitches.\r\n"),
    ]
    .into_iter()
    .map(|(name, text)| (name, text.as_bytes()))
    .collect()
}

fn newer_zip(dir: &Path) -> PathBuf {
    let zip = dir.join("ViceLarp-1a2b3c4d.zip");
    write_zip(&zip, &package_files(&newer_files(), COMMIT, TIME), "");
    zip
}

// ------------------------------------------------------------------ tests ---

#[test]
fn a_good_package_installs_and_leaves_the_players_files_alone() {
    let base = scratch("good");
    let (root, downloads) = (base.join("Larp"), base.join("Downloads"));
    std::fs::create_dir_all(&downloads).unwrap();
    installed_folder(&root);
    let before = tree(&root);
    let zip = newer_zip(&downloads);

    let progress = Progress::default();
    let done = install(&zip, &root, &progress).expect("installs");
    assert_eq!(done.build.commit, COMMIT);
    assert_eq!(progress.now().0, Stage::Replacing);
    // The font and the mods readme were already as the package has them.
    let unchanged = 2;
    assert_eq!(done.replaced, newer_files().len() + 2 - unchanged);
    for (name, data) in newer_files() {
        assert_eq!(get(&root, name).as_deref(), Some(data), "{name}");
    }
    assert_eq!(installed(&root).map(|b| b.commit), Some(COMMIT.to_owned()));
    // The player's own files are as they were.
    for rel in [
        "cache/shaders/0001.bin",
        "data/saves/slot1.sav",
        "launcher.ini",
        "controls.ini",
    ] {
        assert_eq!(get(&root, rel), before[rel].clone(), "{rel}");
    }
    // The old files wait beside the new ones; an unchanged one was not touched.
    assert_eq!(
        get(&root, "ViceLarp.exe.old-update").as_deref(),
        Some(b"old launcher".as_slice())
    );
    assert_eq!(
        get(&root, "bin/larp.exe.old-update").as_deref(),
        Some(b"old larp".as_slice())
    );
    assert!(!under(&root, "fonts/Amiri-Regular.ttf.old-update").exists());
    assert!(!root.join(STAGING).exists() && !root.join(JOURNAL).exists());

    // The next start: nothing to undo, and the old files go.
    assert_eq!(recover(&root), None);
    assert!(sweep(&root).is_empty());
    let after = tree(&root);
    assert!(
        after.keys().all(|k| !k.ends_with(ASIDE)),
        "{:?}",
        after.keys()
    );
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn a_file_that_does_not_match_its_manifest_is_refused_and_nothing_changes() {
    let base = scratch("bad-sha");
    let root = base.join("Larp");
    installed_folder(&root);
    let before = tree(&root);
    let mut files = package_files(&newer_files(), COMMIT, TIME);
    // larp.exe changed after the manifest was written.
    files
        .iter_mut()
        .find(|(n, _)| n == "bin/larp.exe")
        .unwrap()
        .1 = b"tampered larp".to_vec();
    let zip = base.join("ViceLarp-bad.zip");
    write_zip(&zip, &files, "");

    let err = install(&zip, &root, &Progress::default()).unwrap_err();
    assert!(
        matches!(&err, Error::Damaged(why) if why.contains("larp.exe")),
        "{err:?}"
    );
    assert_eq!(tree(&root), before);

    // A file whose CRC in the zip is wrong is refused the same way.
    let mut items: Vec<Item> = package_files(&newer_files(), COMMIT, TIME)
        .iter()
        .map(|(n, d)| item(n, d, How::Deflated))
        .collect();
    items
        .iter_mut()
        .find(|i| i.name == "bin/larp.exe")
        .unwrap()
        .crc = Some(0xDEAD_BEEF);
    std::fs::write(&zip, zip_bytes(&items, b"")).unwrap();
    let err = install(&zip, &root, &Progress::default()).unwrap_err();
    assert!(
        matches!(&err, Error::Damaged(why) if why.contains("CRC")),
        "{err:?}"
    );
    assert_eq!(tree(&root), before);
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn names_that_could_leave_the_folder_are_refused() {
    let base = scratch("traversal");
    let root = base.join("Larp");
    installed_folder(&root);
    let before = tree(&root);
    for evil in [
        "../evil.txt",
        "bin/../../evil.txt",
        "/abs/evil.txt",
        "\\lead.txt",
        "..\\evil.txt",
        "C:/Windows/evil.txt",
        "C:evil.txt",
        "bin/larp.exe:stream",
        "nul\0name.txt",
        "bin/CON.txt",
    ] {
        let mut files = package_files(&newer_files(), COMMIT, TIME);
        files.push((evil.to_owned(), b"x".to_vec()));
        let zip = base.join("ViceLarp-evil.zip");
        write_zip(&zip, &files, "");
        let err = install(&zip, &root, &Progress::default()).unwrap_err();
        assert_eq!(err, Error::UnsafeName(evil.to_owned()), "{evil:?}");
        assert!(candidate(&zip).is_err(), "{evil:?}");
        assert_eq!(tree(&root), before, "{evil:?}");
    }
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn safe_paths_are_kept_and_backslashes_read_as_slashes() {
    assert_eq!(safe_path("bin\\larp.exe").as_deref(), Some("bin/larp.exe"));
    assert_eq!(safe_path("./fonts//a.ttf").as_deref(), Some("fonts/a.ttf"));
    assert_eq!(safe_path("mods/").as_deref(), Some("mods"));
    assert_eq!(
        safe_path("gg-sdk/gg_engine.h").as_deref(),
        Some("gg-sdk/gg_engine.h")
    );
    for bad in [
        "", "/", "..", "a/..", "a/../b", "/x", "\\x", "D:x", "a:b", "x\0", "a/b.", "a /b",
        "COM1.txt", "aux",
    ] {
        assert_eq!(safe_path(bad), None, "{bad:?}");
    }
}

#[test]
fn a_zip_from_before_the_updater_is_refused_plainly() {
    let base = scratch("before");
    let root = base.join("Larp");
    installed_folder(&root);
    let before = tree(&root);
    let zip = base.join("ViceLarp-old.zip");

    // Neither list, as the zips were until now.
    let plain: Vec<(String, Vec<u8>)> = newer_files()
        .iter()
        .map(|(n, d)| ((*n).into(), d.to_vec()))
        .collect();
    write_zip(&zip, &plain, "");
    assert_eq!(
        install(&zip, &root, &Progress::default()),
        Err(Error::BeforeUpdater)
    );
    assert_eq!(candidate(&zip), Err(Error::BeforeUpdater));

    // build.txt without the manifest is no better.
    let mut half = plain.clone();
    half.push((BUILD_FILE.into(), build_txt(COMMIT, TIME).into_bytes()));
    write_zip(&zip, &half, "");
    assert_eq!(
        install(&zip, &root, &Progress::default()),
        Err(Error::BeforeUpdater)
    );
    assert!(Error::BeforeUpdater.to_string().contains("by hand"));
    assert_eq!(tree(&root), before);
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn the_zip_and_its_manifest_must_list_the_same_files() {
    let base = scratch("lists");
    let root = base.join("Larp");
    installed_folder(&root);
    let before = tree(&root);
    let zip = base.join("ViceLarp-lists.zip");

    // A file the manifest does not have.
    let mut files = package_files(&newer_files(), COMMIT, TIME);
    files.push(("bin/extra.dll".into(), b"unlisted".to_vec()));
    write_zip(&zip, &files, "");
    let err = install(&zip, &root, &Progress::default()).unwrap_err();
    assert!(
        matches!(&err, Error::Incomplete(why) if why.contains("extra.dll")),
        "{err:?}"
    );

    // A file the manifest lists that the zip lacks.
    let mut files = package_files(&newer_files(), COMMIT, TIME);
    files.retain(|(n, _)| n != "bin/larp.exe");
    write_zip(&zip, &files, "");
    let err = install(&zip, &root, &Progress::default()).unwrap_err();
    assert!(
        matches!(&err, Error::Incomplete(why) if why.contains("larp.exe")),
        "{err:?}"
    );

    // A package that would write the player's settings or saves.
    for theirs in [
        "launcher.ini",
        "data/saves/slot1.sav",
        "cache/x.bin",
        "mods/Kerosene/Kerosene.ini",
        "update-state.txt",
    ] {
        let mut listed = newer_files();
        listed.push((theirs, b"overwritten"));
        write_zip(&zip, &package_files(&listed, COMMIT, TIME), "");
        let err = install(&zip, &root, &Progress::default()).unwrap_err();
        assert!(matches!(err, Error::Incomplete(_)), "{theirs}: {err:?}");
    }
    assert_eq!(tree(&root), before);
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn a_failure_in_the_middle_of_the_swap_puts_every_file_back() {
    let base = scratch("middle");
    let root = base.join("Larp");
    installed_folder(&root);
    // Where the package puts a file there is a folder: the swap gets past
    // bin\, extras\ and fonts\ first (the order is by path), then stops.
    put(&root, "gg-sdk/gg_engine.h/inside.txt", b"in the way");
    let before = tree(&root);
    let mut files = newer_files();
    files.push(("extras/GG-Extras.asi", b"new addon"));
    files.push(("fonts/new/Family.ttf", b"a new font"));
    let zip = base.join("ViceLarp-middle.zip");
    write_zip(&zip, &package_files(&files, COMMIT, TIME), "");

    let err = install(&zip, &root, &Progress::default()).unwrap_err();
    match &err {
        Error::Swap { file, undo, .. } => {
            assert_eq!(file, "gg-sdk/gg_engine.h");
            assert_eq!(undo, &Ok(()));
        }
        other => panic!("{other:?}"),
    }
    assert!(err.to_string().contains("put back"));
    // Exactly as before: old files back, new ones and their folders gone,
    // no journal, no staging.
    assert_eq!(tree(&root), before);
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn a_mod_turned_off_stays_off() {
    let base = scratch("off");
    let root = base.join("Larp");
    installed_folder(&root);
    std::fs::rename(
        under(&root, "mods/Kerosene.asi"),
        under(&root, "mods/Kerosene.asi.off"),
    )
    .unwrap();
    let zip = newer_zip(&base);

    install(&zip, &root, &Progress::default()).expect("installs");
    assert_eq!(
        get(&root, "mods/Kerosene.asi.off").as_deref(),
        Some(b"new kerosene".as_slice())
    );
    assert!(
        !under(&root, "mods/Kerosene.asi").exists(),
        "the update did not turn it on"
    );
    assert!(under(&root, "mods/Kerosene.asi.off.old-update").exists());
    assert!(sweep(&root).is_empty());
    assert!(!under(&root, "mods/Kerosene.asi.off.old-update").exists());

    // A mod that is on gets its own name.
    assert_eq!(target_of(&root, "bin/larp.exe"), "bin/larp.exe");
    put(&root, "mods/Other.asi", b"on");
    put(&root, "mods/Other.asi.off", b"a stale copy");
    assert_eq!(target_of(&root, "mods/Other.asi"), "mods/Other.asi");
    // Outside the mods folders, a .off file is not a disabled mod.
    put(&root, "extras/GG-Extras.asi.off", b"x");
    assert_eq!(
        target_of(&root, "extras/GG-Extras.asi"),
        "extras/GG-Extras.asi"
    );
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn the_start_removes_what_an_update_left_and_nothing_else() {
    let base = scratch("sweep");
    let root = base.join("Larp");
    installed_folder(&root);
    put(&root, "ViceLarp.exe.old-update", b"old launcher");
    put(&root, "bin/larp.exe.old-update", b"old larp");
    put(&root, "manifest.sha256.old-update", b"old list");
    put(&root, "update-staging/bin/larp.exe", b"half unpacked");
    // Not in the installed manifest: not the updater's to remove.
    put(&root, "notes.txt.old-update", b"the player's");

    assert_eq!(recover(&root), None);
    assert!(!root.join(STAGING).exists());
    assert!(sweep(&root).is_empty());
    for gone in [
        "ViceLarp.exe.old-update",
        "bin/larp.exe.old-update",
        "manifest.sha256.old-update",
    ] {
        assert!(!under(&root, gone).exists(), "{gone}");
    }
    assert!(under(&root, "notes.txt.old-update").exists());
    assert_eq!(
        get(&root, "bin/larp.exe").as_deref(),
        Some(b"old larp".as_slice())
    );
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn an_update_a_power_cut_stopped_is_undone_at_the_next_start() {
    let base = scratch("journal");
    let root = base.join("Larp");
    installed_folder(&root);
    let before = tree(&root);
    // The journal as the swap wrote it, then the state it stopped in:
    // bin\larp.exe swapped, the readme moved aside but its new one not in
    // yet, a new header in place, the launcher not reached.
    let journal = format!(
        "{JOURNAL_HEAD}\ncommit={COMMIT}\nr README-ViceLarp.txt\nr bin/larp.exe\nn gg-sdk/gg_engine.h\nr {EXE}\n"
    );
    put(&root, JOURNAL, journal.as_bytes());
    std::fs::rename(
        under(&root, "bin/larp.exe"),
        under(&root, "bin/larp.exe.old-update"),
    )
    .unwrap();
    put(&root, "bin/larp.exe", b"new larp");
    std::fs::rename(
        under(&root, "README-ViceLarp.txt"),
        under(&root, "README-ViceLarp.txt.old-update"),
    )
    .unwrap();
    put(&root, "gg-sdk/gg_engine.h", b"// the header");
    put(&root, "update-staging/README-ViceLarp.txt", b"new readme");

    assert_eq!(recover(&root), Some(Ok(())));
    let mut after = tree(&root);
    // The folder made for the new file stays, empty.
    assert_eq!(after.remove("gg-sdk/"), Some(None));
    assert_eq!(after, before);
    assert!(sweep(&root).is_empty());
    // Once undone, a start has nothing more to do.
    assert_eq!(recover(&root), None);
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn an_update_not_all_put_back_keeps_its_old_files_and_blocks_the_next() {
    let base = scratch("stuck");
    let root = base.join("Larp");
    installed_folder(&root);
    // bin\larp.exe set aside, and a folder now has its name: it cannot be
    // put back.
    let journal = format!("{JOURNAL_HEAD}\ncommit={COMMIT}\nr bin/larp.exe\n");
    put(&root, JOURNAL, journal.as_bytes());
    std::fs::rename(
        under(&root, "bin/larp.exe"),
        under(&root, "bin/larp.exe.old-update"),
    )
    .unwrap();
    put(&root, "bin/larp.exe/in-the-way.txt", b"a folder");

    assert!(matches!(recover(&root), Some(Err(_))));
    assert!(root.join(JOURNAL).exists());
    // The start's sweep keeps the only copy of the old file.
    assert!(sweep(&root).is_empty());
    assert_eq!(
        get(&root, "bin/larp.exe.old-update").as_deref(),
        Some(b"old larp".as_slice())
    );
    // And no other update goes over it.
    let zip = newer_zip(&base);
    let refused = install(&zip, &root, &Progress::default()).expect_err("refused");
    assert!(refused.to_string().contains(JOURNAL), "{refused}");
    assert_eq!(
        get(&root, "bin/larp.exe.old-update").as_deref(),
        Some(b"old larp".as_slice())
    );
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn a_file_renamed_out_of_the_way_by_an_undo_is_swept() {
    let base = scratch("undone");
    let root = base.join("Larp");
    installed_folder(&root);
    put(&root, &format!("{EXE}{UNDONE}"), b"the launcher that was running");
    assert!(sweep(&root).is_empty());
    assert!(!under(&root, &format!("{EXE}{UNDONE}")).exists());
    assert!(under(&root, EXE).exists());
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn a_package_inside_one_folder_installs() {
    let base = scratch("folder");
    let root = base.join("Larp");
    installed_folder(&root);
    let zip = base.join("ViceLarp-folder.zip");
    let files = package_files(&newer_files(), COMMIT, TIME);
    let mut items = vec![
        item("Larp/", b"", How::Stored),
        item("Larp/bin/", b"", How::Stored),
    ];
    items.extend(
        files
            .iter()
            .map(|(n, d)| item(&format!("Larp/{n}"), d, How::Deflated)),
    );
    // Outside the package's folder: not part of it, never installed.
    items.push(item("Other/readme.txt", b"beside the package", How::Stored));
    std::fs::write(&zip, zip_bytes(&items, b"")).unwrap();

    let c = candidate(&zip).expect("reads");
    assert_eq!(c.commit, COMMIT);
    install(&zip, &root, &Progress::default()).expect("installs");
    assert_eq!(
        get(&root, "bin/larp.exe").as_deref(),
        Some(b"new larp".as_slice())
    );
    assert!(!root.join("Other").exists() && !root.join("Larp").exists());

    // Two folders down is not a package.
    write_zip(&zip, &files, "Larp/inner/");
    assert_eq!(candidate(&zip), Err(Error::BeforeUpdater));
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn newer_older_same_and_unknown() {
    let running = stamp(Some(COMMIT), Some(&TIME.to_string()));
    assert_eq!(running.as_ref().map(|s| s.time), Some(TIME));
    let other = "f".repeat(40);
    assert_eq!(
        relation(running.as_ref(), &other, TIME + 1),
        Relation::Newer
    );
    assert_eq!(
        relation(running.as_ref(), &other, TIME - 1),
        Relation::Older
    );
    assert_eq!(relation(running.as_ref(), &other, TIME), Relation::Older);
    assert_eq!(
        relation(running.as_ref(), &COMMIT.to_ascii_uppercase(), TIME + 5),
        Relation::Same
    );
    // A local build has no stamp: nothing is newer than it.
    assert_eq!(stamp(None, None), None);
    assert_eq!(stamp(Some(COMMIT), None), None);
    assert_eq!(stamp(Some(""), Some("5")), None);
    assert_eq!(stamp(Some(COMMIT), Some("soon")), None);
    assert_eq!(relation(None, &other, TIME + 1), Relation::Unknown);

    let found = |commit: &str, time: u64| Candidate {
        path: PathBuf::from(format!("{commit}.zip")),
        version: "2.0.0-amd".into(),
        commit: commit.into(),
        time,
        whats_new: None,
    };
    let list = vec![
        found(&"a".repeat(40), TIME + 50),
        found(&"b".repeat(40), TIME + 90),
        found(COMMIT, TIME),
    ];
    assert_eq!(
        newest_newer(&list, running.as_ref()).map(|c| c.time),
        Some(TIME + 90)
    );
    assert_eq!(newest_newer(&list, None), None);
    assert_eq!(newest_newer(&list[2..], running.as_ref()), None);

    // Going back: the newest of the older zips; none for a local build, and
    // none when every zip is this build or newer.
    let older = vec![
        found(&"c".repeat(40), TIME - 90),
        found(&"d".repeat(40), TIME - 10),
        found(COMMIT, TIME),
        found(&"b".repeat(40), TIME + 90),
    ];
    assert_eq!(newest_older(&older, running.as_ref()).map(|c| c.time), Some(TIME - 10));
    assert_eq!(newest_older(&older, None), None);
    assert_eq!(newest_older(&older[2..], running.as_ref()), None);
}

#[test]
fn zips_are_found_by_name_and_read_by_their_build() {
    let base = scratch("find");
    let (downloads, root) = (base.join("Downloads"), base.join("Larp"));
    std::fs::create_dir_all(&downloads).unwrap();
    std::fs::create_dir_all(&root).unwrap();
    let newer = "b".repeat(40);
    write_zip(
        &downloads.join("ViceLarp-bbbbbbbb.zip"),
        &package_files(&newer_files(), &newer, TIME + 500),
        "",
    );
    write_zip(
        &downloads.join("vicelarp-0123.zip"),
        &package_files(&newer_files(), COMMIT, TIME),
        "",
    );
    // The same build again, beside the launcher: listed once.
    write_zip(
        &root.join("LarpCity-V2-copy.zip"),
        &package_files(&newer_files(), &newer, TIME + 500),
        "",
    );
    // Not ViceLarp's name, not a zip, not readable, from before the updater.
    write_zip(
        &downloads.join("other.zip"),
        &package_files(&newer_files(), &"c".repeat(40), TIME + 900),
        "",
    );
    std::fs::write(downloads.join("ViceLarp-notes.txt"), "x").unwrap();
    std::fs::write(downloads.join("ViceLarp-broken.zip"), "not a zip").unwrap();
    let plain: Vec<(String, Vec<u8>)> = newer_files()
        .iter()
        .map(|(n, d)| ((*n).into(), d.to_vec()))
        .collect();
    write_zip(&downloads.join("ViceLarp-ancient.zip"), &plain, "");

    let found = candidates(&[downloads.clone(), root.clone(), downloads.clone()]);
    let commits: Vec<&str> = found.iter().map(|c| c.short()).collect();
    assert_eq!(commits, ["bbbbbbbb", "1a2b3c4d"]);
    assert_eq!(found[0].version, "2.0.0-amd");
    assert_eq!(
        found[0].whats_new.as_deref(),
        Some("Faster starts.\r\nFewer hitches.\r\n")
    );
    let running = stamp(Some(COMMIT), Some(&TIME.to_string()));
    assert_eq!(
        newest_newer(&found, running.as_ref()).map(|c| c.time),
        Some(TIME + 500)
    );
    assert!(
        zip_name("LARPCITY-V2.zip") && zip_name("vicelarp.ZIP") && !zip_name("vicelarp.zip.txt")
    );
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn a_long_whats_new_is_cut_to_64_kib() {
    let base = scratch("whatsnew");
    let long = "é".repeat(40_000);
    let mut files = newer_files();
    files.retain(|(n, _)| *n != WHATS_NEW_FILE);
    files.push((WHATS_NEW_FILE, long.as_bytes()));
    let zip = base.join("ViceLarp-long.zip");
    write_zip(&zip, &package_files(&files, COMMIT, TIME), "");
    let text = candidate(&zip).unwrap().whats_new.unwrap();
    assert_eq!(text.len(), 64 * 1024);
    assert!(text.chars().all(|c| c == 'é'));
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn the_zip_reader_reads_stored_and_deflated_files_and_refuses_the_rest() {
    let base = scratch("reader");
    let zip = base.join("t.zip");
    let big: Vec<u8> = (0..300_000u32)
        .map(|i| (i % 251) as u8 ^ (i / 1000) as u8)
        .collect();
    let items = vec![
        item("a/stored.txt", b"stored bytes", How::Stored),
        item("b\\deflated.bin", &big, How::Deflated),
        item("empty.txt", b"", How::Deflated),
        item("folder/", b"", How::Stored),
    ];
    // A comment at the end, with the end record's signature inside it.
    std::fs::write(&zip, zip_bytes(&items, b"note PK\x05\x06 inside")).unwrap();
    let (mut z, entries) = zip::Zip::open(&zip).unwrap();
    let names: Vec<&str> = entries.iter().map(|e| e.name.as_str()).collect();
    assert_eq!(
        names,
        ["a/stored.txt", "b/deflated.bin", "empty.txt", "folder"]
    );
    assert!(entries[3].dir && !entries[0].dir);
    assert_eq!(z.read(&entries[0], 100).unwrap(), b"stored bytes");
    assert_eq!(z.read(&entries[1], 1 << 20).unwrap(), big);
    assert_eq!(z.read(&entries[2], 10).unwrap(), b"");
    assert!(z.read(&entries[1], 1000).is_err(), "larger than asked for");

    let refused = |items: Vec<Item>| {
        std::fs::write(&zip, zip_bytes(&items, b"")).unwrap();
        match zip::Zip::open(&zip) {
            Err(e) => e,
            Ok(_) => panic!("opened"),
        }
    };
    let mut bzip = item("x.bin", b"data", How::Stored);
    bzip.method = Some(12);
    assert!(matches!(refused(vec![bzip]), Error::Unreadable(w) if w.contains("method 12")));
    let mut locked = item("x.bin", b"data", How::Stored);
    locked.flags = 1;
    assert!(matches!(refused(vec![locked]), Error::Unreadable(w) if w.contains("encrypted")));
    let mut zip64 = item("x.bin", b"data", How::Stored);
    zip64.size = Some(u32::MAX);
    assert!(matches!(refused(vec![zip64]), Error::Unreadable(w) if w.contains("Zip64")));
    // A file claiming far more than deflate makes of its size.
    let mut bomb = item("x.bin", b"tiny", How::Deflated);
    bomb.size = Some(500 << 20);
    assert!(matches!(refused(vec![bomb]), Error::Unreadable(w) if w.contains("deflate")));

    // Cut off: no end record.
    let whole = zip_bytes(&[item("x.bin", b"data", How::Stored)], b"");
    std::fs::write(&zip, &whole[..whole.len() - 10]).unwrap();
    assert!(matches!(zip::Zip::open(&zip), Err(Error::Unreadable(_))));
    std::fs::write(&zip, b"PK").unwrap();
    assert!(matches!(zip::Zip::open(&zip), Err(Error::Unreadable(_))));

    // A deflated file whose size says more than its data holds.
    let mut short = item("x.bin", &big, How::Deflated);
    short.size = Some(big.len() as u32 + 10);
    std::fs::write(&zip, zip_bytes(&[short], b"")).unwrap();
    let (mut z, entries) = zip::Zip::open(&zip).unwrap();
    assert!(matches!(
        z.read(&entries[0], 1 << 20),
        Err(Error::Damaged(_))
    ));
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn build_and_manifest_lists_read_as_ci_writes_them() {
    let b = Build::parse(&format!(
        "product=ViceLarp\r\nversion=2.0.0-amd\r\ncommit={}\r\ntime={TIME}\r\n",
        COMMIT.to_ascii_uppercase()
    ))
    .unwrap();
    assert_eq!(
        (b.version.as_str(), b.commit.as_str(), b.time),
        ("2.0.0-amd", COMMIT, TIME)
    );
    assert!(Build::parse(&build_txt(COMMIT, TIME).replace("ViceLarp", "Other")).is_err());
    assert!(Build::parse(&build_txt("abc", TIME)).is_err());
    assert!(Build::parse(&build_txt(COMMIT, TIME).replace(&TIME.to_string(), "")).is_err());

    let h = sha256::hex(&sha256::digest(b"x"));
    let m = Manifest::parse(&format!("{h} *bin/larp.exe\r\n{h}  fonts/a b.ttf\n\n")).unwrap();
    assert_eq!(m.files.len(), 2);
    assert_eq!(m.files[1].0, "fonts/a b.ttf");
    assert_eq!(m.get("bin/larp.exe"), Some(sha256::digest(b"x")));
    assert!(matches!(
        Manifest::parse(&format!("{h} bin/larp.exe\n")),
        Err(Error::Unreadable(_))
    ));
    assert!(matches!(
        Manifest::parse("abc *x\n"),
        Err(Error::Unreadable(_))
    ));
    assert!(matches!(
        Manifest::parse(&format!("{h} *../x\n")),
        Err(Error::UnsafeName(_))
    ));
    assert!(matches!(
        Manifest::parse(&format!("{h} *a\n{h} *A\n")),
        Err(Error::Unreadable(_))
    ));
}

#[test]
fn files_go_in_by_path_with_the_launcher_last() {
    let mut targets = vec![
        EXE,
        "mods/Kerosene.asi",
        MANIFEST_FILE,
        "bin/larp.exe",
        BUILD_FILE,
        "README-ViceLarp.txt",
    ];
    targets.sort_by_cached_key(|t| order(t));
    assert_eq!(
        targets,
        [
            "README-ViceLarp.txt",
            "bin/larp.exe",
            "mods/Kerosene.asi",
            BUILD_FILE,
            MANIFEST_FILE,
            EXE
        ]
    );
}

// ------------------------------------------------------ on Windows itself ---
//
// What only Windows does: it names the Downloads folder, and it keeps a
// running program's file from being written over (moving it is allowed). CI's
// Windows job runs these on Windows itself.

/// The launcher that is running, for the test below: this test program,
/// copied, started on this test alone. It waits until it is ended.
#[cfg(windows)]
#[test]
#[ignore = "a stand-in for a running launcher, started by another test"]
fn stand_in_launcher_waits() {
    std::thread::sleep(std::time::Duration::from_secs(60));
}

/// Wine runs these too (CI's Wine job), but it lets a running program's file
/// be written over and has a Downloads folder of its own: there they say
/// nothing. Wine always has its winecfg.exe; Windows never does.
#[cfg(windows)]
fn on_wine() -> bool {
    std::env::var_os("SystemRoot")
        .is_some_and(|root| PathBuf::from(root).join("System32").join("winecfg.exe").is_file())
}

#[cfg(windows)]
#[test]
fn windows_names_the_downloads_folder() {
    if on_wine() {
        return;
    }
    let dir = downloads().expect("a Downloads folder");
    assert!(dir.is_absolute(), "{}", dir.display());
}

#[cfg(windows)]
#[test]
fn the_running_launcher_is_moved_aside_replaced_and_restarted() {
    use std::process::{Command, Stdio};
    use std::time::Duration;

    if on_wine() {
        return;
    }
    let base = scratch("running");
    let (root, downloads) = (base.join("Larp"), base.join("Downloads"));
    std::fs::create_dir_all(&root).unwrap();
    std::fs::create_dir_all(&downloads).unwrap();
    let launcher = root.join(EXE);
    std::fs::copy(std::env::current_exe().unwrap(), &launcher).unwrap();
    let mut running = Command::new(&launcher)
        .args(["--ignored", "--exact", "update::tests::stand_in_launcher_waits"])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("the stand-in starts");
    // Windows keeps the running launcher's file from being written over.
    assert!(std::fs::write(&launcher, b"over it").is_err());

    // The newer launcher: a small program of Windows' own that ends at once.
    let system = PathBuf::from(std::env::var_os("SystemRoot").unwrap()).join("System32");
    let newer = std::fs::read(system.join("whoami.exe")).unwrap();
    let files = package_files(&[("A.txt", b"a".as_slice()), (EXE, newer.as_slice())], COMMIT, TIME);
    let zip = downloads.join("ViceLarp-1a2b3c4d.zip");
    write_zip(&zip, &files, "");
    let installed = install(&zip, &root, &Progress::default());
    let old = aside(&launcher);
    let swapped = std::fs::read(&launcher).ok();
    // The old launcher's file cannot go while it runs: the sweep leaves it.
    let left_while_running = sweep(&root);
    let restarted = restart(&root);
    let _ = running.kill();
    let _ = running.wait();
    // Once it has ended, the sweep at the next start removes it.
    let mut left = sweep(&root);
    for _ in 0..50 {
        if left.is_empty() {
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
        left = sweep(&root);
    }

    let installed = installed.expect("installs over a running launcher");
    assert_eq!(installed.build.commit, COMMIT);
    assert_eq!(swapped.as_deref(), Some(newer.as_slice()), "the new launcher is in place");
    assert_eq!(left_while_running, vec![old.clone()]);
    restarted.expect("the new launcher starts");
    assert!(left.is_empty(), "{left:?}");
    assert!(!old.exists());
    let _ = std::fs::remove_dir_all(&base);
}

// ------------------------------------------- real builds, end to end ---

/// Every file under `root` with its SHA-256, by path from the root.
fn hashed(root: &Path) -> BTreeMap<String, [u8; 32]> {
    let mut out = BTreeMap::new();
    let mut stack = vec![root.to_owned()];
    while let Some(dir) = stack.pop() {
        for entry in std::fs::read_dir(&dir).unwrap().flatten() {
            let path = entry.path();
            if entry.file_type().unwrap().is_dir() {
                stack.push(path);
            } else {
                let rel = path.strip_prefix(root).unwrap().to_string_lossy().replace('\\', "/");
                out.insert(rel, sha256::digest(&std::fs::read(&path).unwrap()));
            }
        }
    }
    out
}

/// The installed build's manifest: path to SHA-256, and `build.txt`'s own.
fn manifest_of(root: &Path) -> BTreeMap<String, [u8; 32]> {
    let text = std::fs::read_to_string(root.join(MANIFEST_FILE)).expect("manifest.sha256");
    text.lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| {
            let (hex, name) = l.split_once(" *").or_else(|| l.split_once("  ")).expect("manifest line");
            (name.trim().replace('\\', "/"), sha256::parse_hex(hex.trim()).expect("hex"))
        })
        .collect()
}

/// A player's folder as it looks after weeks of play: every kind of file
/// the launcher, the game, larp.exe and the mods write, and things the
/// player put there by hand.
fn players_things(root: &Path, off_mod: Option<&str>) -> Vec<String> {
    let mut made = Vec::new();
    let mut add = |rel: &str, data: Vec<u8>| {
        put(root, rel, &data);
        made.push(rel.to_owned());
    };
    let ini = "[launcher]\ngame_dir=D:\\Games\\Larp\\game\nlook=classic\nperf_profile=high-fps\n\
               autotune_seen=1\nfps_cap=144\nupscaler=fsr\nfsr_version=newest\nframe_gen=2\n\
               language=ar\narabic_font=Cairo\nreduce_motion=1\nwelcome_seen=2026-12-14.3\n";
    add("launcher.ini", ini.as_bytes().to_vec());
    add("options.ini", b"[graphics]\nrender_scale=0.67\nhdr=1\n".to_vec());
    add("controls.ini", b"profile=custom\nsprint=LShift\njump=Space\n".to_vec());
    add("mod-queue.ini", b"[queue]\nadd=extras/MyMod.asi\n".to_vec());
    add("bin/larp.ini", b"[larp]\nshader_threads=6\n".to_vec());
    add("game-dir.txt", b"D:\\Games\\Larp\\game".to_vec());
    // Big and binary, so a copy that rewrote them would show.
    let big: Vec<u8> = (0..3_000_000u32).map(|i| (i.wrapping_mul(2_654_435_761) >> 13) as u8).collect();
    add("cache/shaders/pipelines.bin", big.clone());
    add("cache/shaders/driver-7f3a.bin", big[..400_000].to_vec());
    add("data/runs/run-23.txt", b"avg=104.2\nlow1=71.3\np99=14.10\n".to_vec());
    add("data/timeline/2026-12-14.txt", b"backed up slot 1\n".to_vec());
    add("saves/SaveGame1.sav", big[..250_000].to_vec());
    add("saves/SaveGame2.sav", big[7..90_007].to_vec());
    add("save-backups/2026-12-14_2131/SaveGame1.sav", big[..250_000].to_vec());
    add("logs/play.log", b"[info] started\n[info] 144 fps cap\n".to_vec());
    add("logs/freezes.txt", b"12:01:33 stall 410 ms in streaming\n".to_vec());
    add("mods/Kerosene/settings.ini", b"[menu]\nkey=F3\ntheme=2\n".to_vec());
    add("mods/Kerosene/teleports.json", b"[{\"name\":\"home\",\"x\":1,\"y\":2}]".to_vec());
    add("mods/MyOwnMod.asi", b"MZ a mod the player added".to_vec());
    add("mods/MyOwnMod/config.json", b"{\"on\":true}".to_vec());
    add("extras/MyMod.asi", b"MZ another".to_vec());
    add("screenshots/photo-0001.png", big[..120_000].to_vec());
    add("notes.txt", b"the player's own notes".to_vec());
    // A packaged mod the player turned off: its file renamed to `.off`.
    if let Some(name) = off_mod {
        let from = under(root, name);
        let to = under(root, &modman::disabled_name(name));
        std::fs::rename(&from, &to).expect("turn the mod off");
    }
    made
}

/// Real ViceLarp zips, oldest first, in `VICELARP_UPDATE_ZIPS` (separated by
/// `;`): the first installed into an empty folder, the player's files added,
/// then each newer one installed over it as the Tools page does. After each:
/// every packaged file is what the manifest says, the player's files are
/// byte for byte as they were, a mod turned off is still off, and nothing of
/// the update is left behind. Run with
/// `VICELARP_UPDATE_ZIPS='a.zip;b.zip' cargo test ... -- --ignored real_builds`.
#[test]
#[ignore = "needs real ViceLarp zips"]
fn real_builds_update_in_place_and_keep_everything_of_the_players() {
    let Ok(list) = std::env::var("VICELARP_UPDATE_ZIPS") else {
        panic!("set VICELARP_UPDATE_ZIPS");
    };
    let zips: Vec<PathBuf> = list.split(';').filter(|s| !s.is_empty()).map(PathBuf::from).collect();
    assert!(zips.len() >= 2, "two zips or more");
    let base = scratch("real-builds");
    let root = base.join("Larp");
    std::fs::create_dir_all(&root).unwrap();

    let first = install(&zips[0], &root, &Progress::default()).expect("first build installs");
    eprintln!("installed {} ({} files)", first.build.commit, first.replaced);
    assert_eq!(recover(&root), None);
    sweep(&root);
    // Turn off a mod the package ships, if it ships one.
    let off = manifest_of(&root)
        .keys()
        .find(|k| k.starts_with("mods/") && modman::classify(k.rsplit('/').next().unwrap()).is_some_and(|(_, on)| on))
        .cloned();
    let mine = players_things(&root, off.as_deref());
    let kept = hashed(&root);

    for zip in &zips[1..] {
        let progress = Progress::default();
        let done = install(zip, &root, &progress).unwrap_or_else(|e| panic!("{}: {e}", zip.display()));
        eprintln!("updated to {} ({} files replaced)", done.build.commit, done.replaced);
        assert_eq!(recover(&root), None, "nothing to undo after a clean update");
        sweep(&root);
        let now = hashed(&root);
        // The player's files: there, and the same bytes.
        for rel in &mine {
            assert_eq!(now.get(rel), kept.get(rel), "player's file changed: {rel}");
        }
        // The packaged files: as the new manifest says (a turned-off mod
        // under its `.off` name).
        let manifest = manifest_of(&root);
        for (rel, sha) in &manifest {
            let at = if off.as_deref() == Some(rel.as_str()) {
                assert!(!now.contains_key(rel), "the mod turned off came back on: {rel}");
                modman::disabled_name(rel)
            } else {
                rel.clone()
            };
            assert_eq!(now.get(&at), Some(sha), "packaged file wrong: {at}");
        }
        // Nothing of the update left: no staging, journal or set-aside file.
        assert!(!root.join(STAGING).exists(), "staging left");
        assert!(!root.join(JOURNAL).exists(), "journal left");
        assert!(now.keys().all(|k| !k.ends_with(ASIDE) && !k.ends_with(UNDONE)), "set-aside files left");
        // Every file is either the package's or the player's.
        for rel in now.keys() {
            let known = manifest.contains_key(rel)
                || rel == BUILD_FILE
                || rel == MANIFEST_FILE
                || mine.contains(rel)
                || off.as_ref().is_some_and(|o| *rel == modman::disabled_name(o))
                || kept.contains_key(rel);
            assert!(known, "a file came from nowhere: {rel}");
        }
        // Installing the same zip again changes nothing.
        let again = install(zip, &root, &Progress::default()).expect("same build again");
        // Only the manifest, which cannot list its own SHA-256, is written
        // again, the same bytes.
        assert!(again.replaced <= 1, "the same build replaced {} files", again.replaced);
        sweep(&root);
        assert_eq!(hashed(&root), now, "installing the same build again changed the folder");
    }
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn settings_backups_are_the_players_and_a_package_may_not_write_them() {
    assert!(players("settings-backups/20261215-094100/launcher.ini"));
    assert!(players("Settings-Backups/20261215-094100/bin/larp.ini"));
    assert!(players("settings-backups/notes.txt"));
    assert!(!players("bin/larp.exe"));
}

#[test]
fn problem_reports_are_the_players_and_a_package_may_not_write_them() {
    use crate::problems::store::{LOG_FILE, QUEUE_DIR, SEEN_FILE, SENT_DIR};
    for rel in [
        format!("logs/{LOG_FILE}"),
        format!("logs/{SEEN_FILE}"),
        format!("logs/{QUEUE_DIR}/20261215-103100-crash-0a1b2c3d.txt"),
        format!("logs/{SENT_DIR}/20261215-103100-crash-0a1b2c3d.txt"),
        "logs/problems-20261215-103140.zip".to_owned(),
    ] {
        assert!(players(&rel), "{rel}");
    }
}

#[test]
fn an_update_without_room_on_the_drive_is_refused_before_a_file_is_written() {
    use super::{ROOM_PAST, room_for};
    const MB: u64 = 1 << 20;
    assert_eq!(room_for(300 * MB, Some(300 * MB + ROOM_PAST)), Ok(()));
    assert_eq!(room_for(300 * MB, None), Ok(()), "not known: let through");
    let refused = room_for(300 * MB, Some(100 * MB)).unwrap_err();
    assert!(refused.starts_with("Unpacking needs 556 MB free"), "{refused}");
    assert!(refused.contains("and 100 MB is free"), "{refused}");
    assert!(room_for(300 * MB, Some(300 * MB + ROOM_PAST - 1)).is_err());
    assert_eq!(room_for(u64::MAX, Some(u64::MAX)), Ok(()), "no overflow");
    // As the install reports it.
    assert!(super::Error::Disk(refused).to_string().ends_with("make room, then try again. Nothing was changed."));
}

/// An update by itself installs only the very file GitHub names.
#[test]
fn only_the_file_github_names_is_the_release() {
    let dir = std::env::temp_dir().join(format!("vicelarp-release-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let zip = dir.join("ViceLarp-bbbbbbbb.zip");
    std::fs::write(&zip, b"abc").unwrap();
    let abc = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
    assert_eq!(is_release(&zip, abc), Ok(()));
    assert_eq!(is_release(&zip, &abc.to_uppercase()), Ok(()));
    assert_eq!(is_release(&zip, &abc.replace("ba", "bb")), Err(Error::NotTheRelease));
    assert_eq!(is_release(&zip, ""), Err(Error::NotTheRelease), "no sum, no install");
    std::fs::write(&zip, b"abd").unwrap();
    assert_eq!(is_release(&zip, abc), Err(Error::NotTheRelease));
    assert!(matches!(is_release(&dir.join("gone.zip"), abc), Err(Error::Unreadable(_))));
    let _ = std::fs::remove_dir_all(&dir);
}
