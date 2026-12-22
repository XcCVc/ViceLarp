//! The launcher's mod manager: list the mods the runtime would load, and turn
//! each on or off, without the player leaving for a file explorer.
//!
//! The runtime (`apps/larp/src/mods.rs`) loads every `.dll` and `.asi` from
//! `<larp-root>\mods`, `<larp-root>\bin\mods` and `%LOCALAPPDATA%\larp\mods`,
//! deduplicated by file name. This mirrors that view, and disables a mod by
//! renaming it to `…​.off` — a name the loader ignores — so turning it off and
//! on again is lossless and needs no list to maintain.
//!
//! The classification is a pure function over file names, tested on any host;
//! only the directory list and the rename touch the disk.

use std::path::{Path, PathBuf};

/// A mod file found in one of the mods folders.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModEntry {
    /// The file name as it is (or would be) when enabled, e.g. `trainer.dll`.
    pub display: String,
    /// The file on disk right now (ends in `.off` when disabled).
    pub path: PathBuf,
    pub enabled: bool,
}

/// Is this file name a mod, and if so its enabled name and whether it is on?
/// `trainer.dll` → on; `trainer.asi` → on; `trainer.dll.off` → off; anything
/// else → not a mod.
pub fn classify(name: &str) -> Option<(String, bool)> {
    larp_core::modqueue::classify(name)
}

/// The file name a mod takes when turned off.
pub fn disabled_name(enabled: &str) -> String {
    format!("{enabled}.off")
}

/// Merge several folders' listings into one view, deduplicated by the enabled
/// name (case-insensitively), sorted by name. `folders` is `(dir,
/// file-names-in-it)`. A copy that is on wins over one turned off (it is the
/// one that loads), then the first folder (the order the runtime loads them).
pub fn collect(folders: &[(PathBuf, Vec<String>)]) -> Vec<ModEntry> {
    larp_core::modqueue::collect(folders)
        .into_iter()
        .map(|f| ModEntry { display: f.display, path: f.path, enabled: f.enabled })
        .collect()
}

/// The mods folders, in the order the runtime loads them: beside the Larp
/// root, in `bin\`, and (on Windows) under the user's local app data.
pub fn mod_dirs(root: &Path) -> Vec<PathBuf> {
    let mut dirs = vec![root.join("mods"), root.join("bin").join("mods")];
    #[cfg(windows)]
    if let Ok(local) = std::env::var("LOCALAPPDATA") {
        dirs.push(Path::new(&local).join("larp").join("mods"));
    }
    dirs
}

/// Read the mods folders off the disk and return the merged, sorted view.
pub fn scan(root: &Path) -> Vec<ModEntry> {
    collect(&listings(&mod_dirs(root)))
}

/// Each folder of `dirs` with the names of the files in it (none for a
/// folder that is not there).
pub fn listings(dirs: &[PathBuf]) -> Vec<(PathBuf, Vec<String>)> {
    dirs.iter()
        .cloned()
        .map(|dir| {
            let names = std::fs::read_dir(&dir)
                .map(|rd| {
                    rd.flatten()
                        .filter(|e| e.file_type().map(|t| t.is_file()).unwrap_or(false))
                        .map(|e| e.file_name().to_string_lossy().into_owned())
                        .collect()
                })
                .unwrap_or_default();
            (dir, names)
        })
        .collect()
}

/// The Kerosene mod menu and GG Extras, LarpCity's addon for it, as the
/// Mods card looks for them.
pub const KEROSENE: &str = "Kerosene.asi";
/// ViceHook, which Kerosene brings and its menu imports, and which loads
/// the `.asi` mods beside it.
pub const VICEHOOK: &str = "ViceHook.dll";
pub const GG_EXTRAS: &str = "GG-Extras.asi";
/// The tested mods' files in `mods\`: Meritline's download (`ready::Fetch::Meritline`)
/// and the one the zip carries in `extras\mods\`.
pub const MERITLINE: &str = "Achievements.dll";
pub const NOCRASHCAM: &str = "nocrashcam.asi";

/// The entry with this enabled name, if the mods folders have it.
pub fn find<'a>(mods: &'a [ModEntry], name: &str) -> Option<&'a ModEntry> {
    mods.iter().find(|m| m.display.eq_ignore_ascii_case(name))
}

/// Copy a mod file (e.g. `extras\GG-Extras.asi`) into `mods_dir`, switched
/// on: a `.off` copy of the same name is removed so it can't shadow it.
pub fn add_copy(src: &Path, mods_dir: &Path) -> std::io::Result<PathBuf> {
    let name = src
        .file_name()
        .ok_or_else(|| std::io::Error::new(std::io::ErrorKind::InvalidInput, "no file name"))?;
    std::fs::create_dir_all(mods_dir)?;
    let dest = mods_dir.join(name);
    std::fs::copy(src, &dest)?;
    let off = mods_dir.join(disabled_name(&name.to_string_lossy()));
    if off.exists() {
        std::fs::remove_file(&off)?;
    }
    Ok(dest)
}

/// Put `src` in an installed mod's place, on or off as it is. It is copied
/// beside it first: when that fails, or the game holds the file, the old one
/// stays.
pub fn replace_copy(src: &Path, entry: &ModEntry) -> std::io::Result<()> {
    let mut name = entry.path.file_name().unwrap_or_default().to_owned();
    name.push(".new");
    let beside = entry.path.with_file_name(name);
    let done = std::fs::copy(src, &beside).and_then(|_| std::fs::rename(&beside, &entry.path));
    if done.is_err() {
        let _ = std::fs::remove_file(&beside);
    }
    done
}

/// What the launcher says when switching mod `name` failed (`r`, from
/// [`set_enabled`]): why, so the switch that flips back is not a mystery;
/// nothing when it worked.
pub fn switch_failed(name: &str, r: &std::io::Result<PathBuf>) -> Option<String> {
    r.as_ref().err().map(|e| format!("Couldn't switch {name}: {e}"))
}

/// Turn a mod on or off by renaming it (`…​.off` when off). Returns the file's
/// new path. A no-op rename (already in the wanted state) still succeeds.
///
/// Never written over: when a file has the new name already, the same
/// bytes are one copy too many and this one goes; a different file stays,
/// and the switch says both are there.
pub fn set_enabled(entry: &ModEntry, enable: bool) -> std::io::Result<PathBuf> {
    if enable == entry.enabled {
        return Ok(entry.path.clone());
    }
    let dir = entry.path.parent().unwrap_or_else(|| Path::new("."));
    let target = if enable {
        dir.join(&entry.display)
    } else {
        dir.join(disabled_name(&entry.display))
    };
    if std::fs::symlink_metadata(&target).is_ok() {
        if same_bytes(&entry.path, &target) {
            std::fs::remove_file(&entry.path)?;
            return Ok(target);
        }
        let name = |p: &Path| p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        return Err(std::io::Error::new(
            std::io::ErrorKind::AlreadyExists,
            format!(
                "{} and {} are both in {}, and differ: remove the one you do not want",
                name(&entry.path),
                name(&target),
                dir.display()
            ),
        ));
    }
    std::fs::rename(&entry.path, &target)?;
    Ok(target)
}

/// Whether two files hold the same bytes.
fn same_bytes(a: &Path, b: &Path) -> bool {
    let (Ok(ma), Ok(mb)) = (std::fs::metadata(a), std::fs::metadata(b)) else {
        return false;
    };
    if !ma.is_file() || !mb.is_file() || ma.len() != mb.len() {
        return false;
    }
    matches!((std::fs::read(a), std::fs::read(b)), (Ok(x), Ok(y)) if x == y)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classify_knows_dll_asi_and_off() {
        assert_eq!(classify("trainer.dll"), Some(("trainer.dll".into(), true)));
        assert_eq!(classify("hook.asi"), Some(("hook.asi".into(), true)));
        assert_eq!(classify("Trainer.DLL"), Some(("Trainer.DLL".into(), true)));
        assert_eq!(classify("trainer.dll.off"), Some(("trainer.dll".into(), false)));
        assert_eq!(classify("Hook.ASI.off"), Some(("Hook.ASI".into(), false)));
        assert_eq!(classify("readme.txt"), None);
        assert_eq!(classify("notes.off"), None); // .off but not of a mod
        assert_eq!(classify("data.pak"), None);
    }

    #[test]
    fn disabled_name_appends_off() {
        assert_eq!(disabled_name("trainer.dll"), "trainer.dll.off");
    }

    #[test]
    fn collect_dedupes_by_name_first_folder_wins_and_sorts() {
        let a = PathBuf::from("C:/Larp/mods");
        let b = PathBuf::from("C:/Larp/bin/mods");
        let folders = vec![
            (
                a.clone(),
                vec!["zebra.dll".to_owned(), "alpha.asi".to_owned(), "note.txt".to_owned()],
            ),
            (
                b.clone(),
                // alpha.asi repeats (ignored — a wins); beta is new.
                vec!["alpha.asi".to_owned(), "beta.dll.off".to_owned()],
            ),
        ];
        let got = collect(&folders);
        assert_eq!(got.len(), 3, "{got:?}");
        // Sorted: alpha, beta, zebra.
        assert_eq!(got[0].display, "alpha.asi");
        assert_eq!(got[0].path, a.join("alpha.asi"));
        assert!(got[0].enabled);
        assert_eq!(got[1].display, "beta.dll");
        assert!(!got[1].enabled, "beta is the .off copy");
        assert_eq!(got[2].display, "zebra.dll");
    }

    #[test]
    fn mod_dirs_lists_root_and_bin() {
        let dirs = mod_dirs(Path::new("C:/Larp"));
        assert!(dirs.contains(&PathBuf::from("C:/Larp/mods")));
        assert!(dirs.contains(&PathBuf::from("C:/Larp").join("bin").join("mods")));
    }

    #[test]
    fn set_enabled_on_an_already_right_state_is_a_noop() {
        let e = ModEntry {
            display: "x.dll".into(),
            path: PathBuf::from("C:/Larp/mods/x.dll"),
            enabled: true,
        };
        // Wants enabled, already enabled: returns the same path, touches nothing.
        assert_eq!(set_enabled(&e, true).unwrap(), e.path);
    }

    #[test]
    fn find_matches_the_enabled_name_case_insensitively() {
        let mods = collect(&[(
            PathBuf::from("C:/Larp/mods"),
            vec!["kerosene.ASI.off".to_owned(), "ViceHook.dll".to_owned()],
        )]);
        let k = find(&mods, KEROSENE).expect("found");
        assert!(!k.enabled);
        assert!(find(&mods, GG_EXTRAS).is_none());
    }

    #[test]
    fn add_copy_puts_the_file_in_switched_on() {
        let base = std::env::temp_dir().join(format!("larpcity-modman-{}", std::process::id()));
        let extras = base.join("extras");
        let mods = base.join("mods");
        std::fs::create_dir_all(&extras).unwrap();
        std::fs::create_dir_all(&mods).unwrap();
        let src = extras.join(GG_EXTRAS);
        std::fs::write(&src, b"new").unwrap();
        std::fs::write(mods.join(disabled_name(GG_EXTRAS)), b"old").unwrap();

        let dest = add_copy(&src, &mods).unwrap();
        assert_eq!(dest, mods.join(GG_EXTRAS));
        assert_eq!(std::fs::read(&dest).unwrap(), b"new");
        assert!(!mods.join(disabled_name(GG_EXTRAS)).exists(), "the .off copy is gone");
        let got = scan_dir(&mods);
        assert_eq!(got.len(), 1);
        assert!(got[0].enabled);
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn a_replaced_mod_stays_on_or_off_and_a_failed_copy_leaves_the_old_one() {
        let base = std::env::temp_dir().join(format!("larpcity-modman-replace-{}", std::process::id()));
        let mods = base.join("mods");
        std::fs::create_dir_all(&mods).unwrap();
        let src = base.join(GG_EXTRAS);
        std::fs::write(&src, b"new").unwrap();
        for name in [GG_EXTRAS.to_owned(), disabled_name(GG_EXTRAS)] {
            std::fs::write(mods.join(&name), b"old").unwrap();
            let before = scan_dir(&mods);
            assert!(replace_copy(&base.join("missing.asi"), &before[0]).is_err());
            assert_eq!(std::fs::read(mods.join(&name)).unwrap(), b"old");
            replace_copy(&src, &before[0]).unwrap();
            assert_eq!(std::fs::read(mods.join(&name)).unwrap(), b"new");
            assert_eq!(scan_dir(&mods), before, "{name}: on or off as it was");
            assert_eq!(std::fs::read_dir(&mods).unwrap().count(), 1, "nothing left beside it");
            std::fs::remove_file(mods.join(&name)).unwrap();
        }
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn the_copy_that_loads_is_the_one_shown() {
        let on_later = collect(&[
            (PathBuf::from("a"), vec!["Hook.asi.off".to_owned()]),
            (PathBuf::from("b"), vec!["hook.asi".to_owned()]),
        ]);
        assert_eq!(on_later.len(), 1);
        assert!(on_later[0].enabled);
        assert_eq!(on_later[0].path, PathBuf::from("b").join("hook.asi"));
        // In one folder, whatever order the disk lists them in.
        let one = collect(&[(PathBuf::from("a"), vec!["x.dll.off".to_owned(), "x.dll".to_owned()])]);
        assert!(one[0].enabled);
        // Two on: the first folder's loads.
        let two = collect(&[
            (PathBuf::from("a"), vec!["y.asi".to_owned()]),
            (PathBuf::from("b"), vec!["y.asi".to_owned()]),
        ]);
        assert_eq!(two[0].path, PathBuf::from("a").join("y.asi"));
    }

    #[test]
    fn a_switch_never_writes_over_another_file() {
        let base = std::env::temp_dir().join(format!("larpcity-modman-over-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&base).unwrap();
        // Off and on copies that differ: neither is lost.
        std::fs::write(base.join("a.asi"), b"new").unwrap();
        std::fs::write(base.join("a.asi.off"), b"old").unwrap();
        let on = ModEntry { display: "a.asi".into(), path: base.join("a.asi"), enabled: true };
        let said = switch_failed("a.asi", &set_enabled(&on, false)).expect("refused, and said why");
        assert!(said.starts_with("Couldn't switch a.asi:") && said.contains("a.asi.off") && said.contains("differ"), "{said}");
        assert_eq!(std::fs::read(base.join("a.asi")).unwrap(), b"new");
        assert_eq!(std::fs::read(base.join("a.asi.off")).unwrap(), b"old");
        // The same bytes twice: one copy goes, the switch is done.
        std::fs::write(base.join("b.dll"), b"same").unwrap();
        std::fs::write(base.join("b.dll.off"), b"same").unwrap();
        let off = ModEntry { display: "b.dll".into(), path: base.join("b.dll.off"), enabled: false };
        let done = set_enabled(&off, true);
        assert_eq!(switch_failed("b.dll", &done), None);
        assert_eq!(done.unwrap(), base.join("b.dll"));
        assert!(!base.join("b.dll.off").exists());
        assert_eq!(std::fs::read(base.join("b.dll")).unwrap(), b"same");
        let _ = std::fs::remove_dir_all(&base);
    }

    fn scan_dir(dir: &Path) -> Vec<ModEntry> {
        let names = std::fs::read_dir(dir)
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        collect(&[(dir.to_owned(), names)])
    }
}
