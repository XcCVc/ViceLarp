//! The mods ViceLarp has checked itself: the "Tested" sign in the mod
//! library. Every other mod the library lists comes from GitHub as it is and
//! carries the "Not tested" sign.
//!
//! A mod is listed here only after:
//! - its whole source was read at `commit`, with nothing found that reaches
//!   the network (unless that is what the mod is for, and it says so), starts
//!   programs, or reads or writes outside its own files and the game's;
//! - V2's CI built it from that commit (never a prebuilt binary from its
//!   releases), and the zip carries what was built, under `extras\mods\`;
//! - its way of loading was checked against larp's mod loader
//!   (`apps/larp/src/mods.rs`) or ViceHook's.
//!
//! Its sign says "Tested" only for one run in the game (`played`); one
//! checked but not played yet says "Not tested" like any other. `tested`
//! says, for each, exactly what was checked, and the library shows it.

/// Where a tested mod's files come from when the player turns it on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    /// A download the launcher does itself, pinned by SHA-256
    /// (`ready::fetch`), into `mods\`.
    Fetch(crate::ready::Fetch),
    /// Files the zip carries under `extras\` (GG Extras: `extras\GG-Extras.asi`),
    /// copied into `mods\`.
    Extras(&'static [&'static str]),
    /// Files the zip carries under `extras\mods\`, copied into `mods\`.
    ExtrasMods(&'static [&'static str]),
}

/// What a tested mod needs besides larp.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Needs {
    /// It loads from `mods\` by itself.
    Nothing,
    /// ViceHook, which comes with Kerosene.
    ViceHook,
    /// The Kerosene menu (an addon for it).
    Kerosene,
}

/// A mod V2 has checked.
#[derive(Debug, Clone, Copy)]
pub struct Vetted {
    /// GitHub `owner/name`, matched against the library's entries without
    /// regard to case. Empty for one that lives in this repository.
    pub repo: &'static str,
    /// The GitHub repository id, matched when `repo` is empty or renamed.
    pub github_id: u64,
    /// Shown name.
    pub name: &'static str,
    /// What it does, in one line, in V2's words.
    pub what: &'static str,
    /// The commit its source was read at and built from (or the pinned
    /// release, for Kerosene).
    pub commit: &'static str,
    pub source: Source,
    pub needs: Needs,
    /// Its license (SPDX).
    pub license: &'static str,
    /// The keys it uses in game.
    pub keys: &'static str,
    /// Exactly what was checked, for the sign's tooltip.
    pub tested: &'static str,
    /// Run in the game by ViceLarp's makers. Only then does its sign say
    /// Tested; one checked but not played says Not tested, with `tested`
    /// on its hover.
    pub played: bool,
}

/// GG Police's file, under `extras\` in the zip and in `mods\` once added.
pub const GG_POLICE: &str = "GG-Police.asi";

pub const VETTED: &[Vetted] = &[
    Vetted {
        repo: "ACDevkit/Kerosene",
        github_id: 0,
        name: "Kerosene",
        what: "The mod menu and trainer: player, vehicles, weapons, world, teleports. Brings ViceHook, which loads ViceHook plugins.",
        commit: "0.10.1-alpha (larp zip, SHA-256 pinned in ready.rs)",
        source: Source::Fetch(crate::ready::Fetch::Kerosene),
        needs: Needs::Nothing,
        license: "MIT",
        keys: "F3 menu, Home clean mode, F4 ghost, End noclip, F12 first person",
        tested: "Release zip pinned by SHA-256 and checked before it is unpacked; its keys moved off ViceLarp's F5 to F11; ViceLarp's own patches built in CI.",
        played: true,
    },
    Vetted {
        repo: "",
        github_id: 0,
        name: "GG Extras",
        what: "ViceLarp's own addon for Kerosene: player, vehicle, weapon, world and fun pages, also shown in GG Mod (F9).",
        commit: "this repository (mods/gg-extras)",
        source: Source::Extras(&["GG-Extras.asi"]),
        needs: Needs::Kerosene,
        license: "GPL-3.0-or-later",
        keys: "In Kerosene's menu: Addons > GG Extras; F9 GG Mod",
        tested: "Written in this repository and built by ViceLarp's CI with MSVC from it.",
        played: true,
    },
    Vetted {
        repo: "",
        github_id: 0,
        name: "GG Police",
        what: "ViceLarp's own police addon: go on duty, stop and search anyone, check IDs, arrest, fine or warn; patrol vehicle, police loadout and callouts. Off by default.",
        commit: "this repository (mods/gg-police)",
        source: Source::Extras(&[GG_POLICE]),
        needs: Needs::Kerosene,
        license: "GPL-3.0-or-later",
        keys: "F9 > Addons > Police",
        tested: "Written in this repository and built by ViceLarp's CI with MSVC from it; its tests run it against a \
                 fake ViceHook and a fake Kerosene, with and without the bridge; not checked in game yet.",
        played: false,
    },
    Vetted {
        repo: "",
        github_id: 0,
        name: "Mission Skipper",
        what: "Marks a story mission on offer as completed and moves the story on. Copies and checks your saves before every skip.",
        commit: "this repository (mods/mission-skipper)",
        source: Source::Extras(&["MissionSkipper.asi"]),
        needs: Needs::Kerosene,
        license: "GPL-3.0-or-later",
        keys: "In Kerosene's menu: Addons > Mission Skipper",
        tested: "Written in this repository and built by ViceLarp's CI with MSVC from it; its tests run it against a \
                 fake ViceHook; not played by us.",
        played: false,
    },
    Vetted {
        repo: "iamdopamine/Meritline",
        github_id: 0,
        name: "Meritline",
        what: "Achievements for the story: an overlay that lists them, tracks your progress and pops up when one unlocks.",
        commit: "v1.1.0 (d33af30a997427f66673c0508d158834da350a14); the author's release DLL, SHA-256 pinned in ready.rs",
        source: Source::Fetch(crate::ready::Fetch::Meritline),
        needs: Needs::Nothing,
        license: "MIT",
        keys: "Ctrl+Shift+F8 or the controller's Guide button opens it; Q/E or LB/RB switch its tabs while open; \
               Ctrl+Shift+Alt+T shows a sample pop-up; Ctrl+Shift+Alt+F8 opens its settings. \
               Ctrl+Shift+F8 also counts as F8 for LarpCity (vehicle camera); its keys are changed in its settings.",
        tested: "Source read in full at v1.1.0 (d33af30); the DLL is the author's release build, pinned by SHA-256, \
                 its imports and strings checked against the source; loads from mods\\ through larp's mod loader \
                 (checked by reading both, not run); not played by us.",
        played: false,
    },
    Vetted {
        repo: "AzaelMew/nocrashcam",
        github_id: 1_489_850_350,
        name: "nocrashcam",
        what: "No crash camera (the slow-motion crash shot) while you are in a vehicle.",
        commit: "cdeea37170e6c4f9da3d05d70e9c671737987cc2",
        source: Source::ExtrasMods(&[crate::modman::NOCRASHCAM]),
        needs: Needs::Nothing,
        license: "GPL-3.0-only",
        keys: "None",
        tested: "Source read in full at cdeea37, built by ViceLarp's CI from it (Rust 1.98.1, MSVC); loads from mods\\ \
                 through larp's mod loader, or ViceHook's when Kerosene is in (checked by reading, not run); \
                 not played by us.",
        played: false,
    },
];

/// The tested entry for a GitHub repository, if V2 has checked it.
pub fn find(repo: &str, github_id: u64) -> Option<&'static Vetted> {
    VETTED.iter().find(|v| {
        (!v.repo.is_empty() && v.repo.eq_ignore_ascii_case(repo))
            || (v.github_id != 0 && v.github_id == github_id)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn found_by_name_in_any_case_or_by_id() {
        assert_eq!(find("acdevkit/kerosene", 1).map(|v| v.name), Some("Kerosene"));
        assert!(find("someone/else", 7).is_none());
        // An entry of this repository matches no GitHub name.
        assert!(find("", 0).is_none());
    }

    #[test]
    fn gg_police_is_a_kerosene_addon_shown_in_gg_mod() {
        let v = VETTED.iter().find(|v| v.name == "GG Police").expect("GG Police is listed");
        assert_eq!(v.source, Source::Extras(&[GG_POLICE]));
        assert_eq!(GG_POLICE, "GG-Police.asi");
        assert_eq!(v.needs, Needs::Kerosene);
        assert_eq!(v.keys, "F9 > Addons > Police");
        assert!(v.repo.is_empty() && v.github_id == 0, "it lives in this repository");
        assert!(v.tested.contains("not checked in game"), "the sign says it was not played");
    }

    /// "Tested" on the Mods page means run in the game. A mod only checked
    /// on this PC's host or against a stand-in says Not tested, and its
    /// record says what was checked and that it was not played.
    #[test]
    fn only_a_mod_run_in_the_game_says_tested() {
        let played: Vec<&str> = VETTED.iter().filter(|v| v.played).map(|v| v.name).collect();
        assert_eq!(played, ["Kerosene", "GG Extras"]);
        for v in VETTED.iter().filter(|v| !v.played) {
            let t = v.tested.to_ascii_lowercase();
            assert!(t.contains("not played by us") || t.contains("not checked in game"), "{}: {t}", v.name);
        }
        assert!(!VETTED.iter().find(|v| v.name == "GG Police").is_some_and(|v| v.played));
    }

    #[test]
    fn every_entry_says_what_was_tested_and_where_its_files_come_from() {
        for v in VETTED {
            assert!(!v.tested.is_empty() && !v.what.is_empty() && !v.license.is_empty(), "{}", v.name);
            match v.source {
                Source::Extras(files) | Source::ExtrasMods(files) => {
                    assert!(!files.is_empty(), "{}", v.name);
                    assert!(
                        files.iter().all(|f| {
                            let f = f.to_ascii_lowercase();
                            f.ends_with(".dll") || f.ends_with(".asi")
                        }),
                        "{}",
                        v.name
                    );
                }
                Source::Fetch(_) => {}
            }
        }
    }

    #[test]
    fn every_addon_of_this_repository_is_built_and_shipped() {
        let ci = include_str!("../../../.github/workflows/ci.yml");
        let has = |start: &str, end: &str| ci.lines().map(str::trim).any(|l| l.starts_with(start) && l.ends_with(end));
        for v in VETTED {
            let Source::Extras(files) = v.source else { continue };
            for f in files {
                assert!(has("cp mods/", &format!("/build/{f} dist/extras/")), "{f} is not staged in extras\\");
            }
        }
        assert!(has("run: call mods\\mission-skipper\\build.bat", " test"), "Mission Skipper's tests run in CI");
        assert!(has("run: call mods\\gg-police\\build.bat", " test"), "GG Police's tests run in CI");
        assert!(has("cp mods/mission-skipper/", "Restore-Mission-Skip-Backup.cmd dist/"), "the addon names the restore tool");
    }

    #[test]
    fn every_extras_mod_is_built_from_the_commit_listed_and_shipped_with_its_licence() {
        let ci = include_str!("../../../.github/workflows/ci.yml");
        let fetches = [
            ("AzaelMew/nocrashcam", include_str!("../../../mods/nocrashcam/fetch.sh")),
        ];
        let mut seen = 0;
        for v in VETTED {
            let Source::ExtrasMods(files) = v.source else { continue };
            seen += 1;
            let (_, fetch) = fetches.iter().find(|(r, _)| *r == v.repo).unwrap_or_else(|| panic!("no fetch.sh for {}", v.name));
            // fetch.sh takes the very commit listed here, from the listed repository, and checks it.
            assert_eq!(v.commit.len(), 40, "{}", v.name);
            assert!(fetch.contains(&format!("commit=\"{}\"", v.commit)), "{}", v.name);
            assert!(fetch.contains(&format!("repo=\"https://github.com/{}.git\"", v.repo)), "{}", v.name);
            assert!(fetch.contains("[ \"$got\" = \"$commit\" ] || {"), "{}", v.name);
            // The short commit in the tested text is that commit.
            assert!(v.tested.contains(&format!("at {},", &v.commit[..7])), "{}", v.name);
            // Line by line: a Windows checkout has ci.yml with CRLF endings.
            for f in files {
                let stem = f.rsplit_once('.').map_or(*f, |(s, _)| s);
                let staged = ci.lines().map(str::trim).any(|l| {
                    l.starts_with("cp mods/") && l.ends_with(&format!("/build/{f} dist/extras/mods/"))
                });
                let licence = ci
                    .lines()
                    .map(str::trim)
                    .any(|l| l.starts_with("cp ") && l.ends_with(&format!(" dist/extras/mods/{stem}/LICENSE.txt")));
                assert!(staged, "{f} is not staged in extras\\mods\\");
                assert!(licence, "{f} has no licence beside it");
            }
        }
        assert_eq!(seen, fetches.len(), "a fetch.sh for each extras mod, and no other");
    }
}
