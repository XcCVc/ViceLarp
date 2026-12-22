//! Whether the copy of a mod in `mods\` is the one this build comes with.
//! An unchanged mod has other bytes in every build: the time it was linked at
//! and the number of its debug file. Those are left out of the comparison, so
//! only a mod that did change is said to have an update.

use std::collections::HashMap;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::SystemTime;

/// Where a DLL says when it was built, not what it does: the stamps in its
/// header and its debug directory, and its debug file's number. Empty for
/// what is not a 64-bit DLL.
fn stamps(pe: &[u8]) -> Vec<Range<usize>> {
    let u16_at = |at: usize| Some(usize::from(u16::from_le_bytes(pe.get(at..at + 2)?.try_into().ok()?)));
    let u32_at = |at: usize| Some(u32::from_le_bytes(pe.get(at..at + 4)?.try_into().ok()?) as usize);
    let read = || -> Option<Vec<Range<usize>>> {
        let head = u32_at(0x3c)?;
        if pe.get(..2)? != b"MZ" || pe.get(head..head + 4)? != b"PE\0\0" {
            return None;
        }
        let (count, optional) = (u16_at(head + 6)?, head + 24);
        let sections = optional + u16_at(head + 20)?;
        if u16_at(optional)? != 0x20b {
            return None;
        }
        let mut out = Vec::with_capacity(8);
        out.push(head + 8..head + 12);
        // The debug directory is the seventh, eight bytes each from 112 on.
        if u32_at(optional + 108)? < 7 {
            return Some(out);
        }
        let (at, size) = (u32_at(optional + 160)?, u32_at(optional + 164)?);
        let Some(first) = (0..count).find_map(|k| {
            let s = sections + 40 * k;
            let (from, len, raw) = (u32_at(s + 12)?, u32_at(s + 16)?, u32_at(s + 20)?);
            (from..from.checked_add(len)?).contains(&at).then(|| raw.checked_add(at - from))?
        }) else {
            return Some(out);
        };
        for entry in (first..).step_by(28).take((size / 28).min(16)) {
            out.push(entry + 4..entry + 8);
            let (kind, data) = (u32_at(entry + 12)?, u32_at(entry + 24)?);
            if kind == 2 && pe.get(data..data.checked_add(4)?)? == b"RSDS" {
                out.push(data + 4..data + 24);
            }
        }
        out.retain(|r| r.end <= pe.len());
        Some(out)
    };
    read().unwrap_or_default()
}

/// Whether two files' bytes are the same mod.
fn same(mut a: Vec<u8>, mut b: Vec<u8>) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let (of_a, of_b) = (stamps(&a), stamps(&b));
    if of_a == of_b {
        for r in of_a {
            a[r.clone()].fill(0);
            b[r].fill(0);
        }
    }
    a == b
}

/// A file as it was when looked at: its length and when it was written.
type Seen = (u64, Option<SystemTime>);

fn seen(path: &Path) -> Option<Seen> {
    std::fs::metadata(path).ok().filter(std::fs::Metadata::is_file).map(|m| (m.len(), m.modified().ok()))
}

/// Whether the mod installed at `have` is another one than `ours`, which this
/// build comes with. Not when either can't be read. The page asks at every
/// frame: the files are read again only when one of them changed.
pub fn differs(have: &Path, ours: &Path) -> bool {
    type Known = HashMap<(PathBuf, PathBuf), (Seen, Seen, bool)>;
    static KNOWN: Mutex<Option<Known>> = Mutex::new(None);
    let (Some(a), Some(b)) = (seen(have), seen(ours)) else { return false };
    let key = (have.to_owned(), ours.to_owned());
    let mut known = KNOWN.lock().unwrap_or_else(|e| e.into_inner());
    let known = known.get_or_insert_default();
    if let Some((was_a, was_b, differs)) = known.get(&key)
        && (*was_a, *was_b) == (a, b)
    {
        return *differs;
    }
    let differs = match (std::fs::read(have), std::fs::read(ours)) {
        (Ok(x), Ok(y)) => !same(x, y),
        _ => return false,
    };
    known.insert(key, (a, b, differs));
    differs
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A DLL with one section that holds its code and its debug directory.
    fn dll(stamp: u32, number: u8, code: &[u8; 4]) -> Vec<u8> {
        let mut pe = vec![0u8; 0x300];
        let mut put = |at: usize, bytes: &[u8]| pe[at..at + bytes.len()].copy_from_slice(bytes);
        put(0, b"MZ");
        put(0x3c, &0x80u32.to_le_bytes());
        put(0x80, b"PE\0\0");
        put(0x86, &1u16.to_le_bytes());
        put(0x88, &stamp.to_le_bytes());
        put(0x94, &240u16.to_le_bytes());
        put(0x98, &0x20bu16.to_le_bytes());
        put(0x98 + 108, &16u32.to_le_bytes());
        put(0x98 + 160, &0x1010u32.to_le_bytes());
        put(0x98 + 164, &28u32.to_le_bytes());
        // The section: 0x1000 in memory, 0x200 in the file.
        put(0x188 + 12, &0x1000u32.to_le_bytes());
        put(0x188 + 16, &0x100u32.to_le_bytes());
        put(0x188 + 20, &0x200u32.to_le_bytes());
        put(0x200, code);
        put(0x210 + 4, &stamp.to_le_bytes());
        put(0x210 + 12, &2u32.to_le_bytes());
        put(0x210 + 24, &0x240u32.to_le_bytes());
        put(0x240, b"RSDS");
        put(0x244, &[number; 16]);
        pe
    }

    #[test]
    fn a_mod_built_again_is_the_same_and_a_changed_one_is_not() {
        let (old, again) = (dll(1, 1, b"code"), dll(2, 2, b"code"));
        assert_ne!(old, again);
        assert!(same(old.clone(), again), "only the stamps differ");
        assert!(!same(old.clone(), dll(1, 1, b"cod3")), "its code differs");
        assert!(!same(old.clone(), [old.clone(), vec![0]].concat()), "one is longer");
    }

    #[test]
    fn what_is_no_dll_or_a_broken_one_is_compared_as_it_is() {
        assert!(stamps(b"").is_empty());
        assert!(stamps(b"not a dll at all").is_empty());
        let whole = dll(1, 1, b"code");
        for end in 0..whole.len() {
            let cut = whole[..end].to_vec();
            assert!(stamps(&cut).iter().all(|r| r.end <= end), "cut at {end}");
            assert!(same(cut.clone(), cut));
        }
        // A directory that points past the end, and one of absurd length.
        for (at, v) in [(0x98 + 160, u32::MAX), (0x98 + 164, u32::MAX), (0x210 + 24, u32::MAX), (0x3c, u32::MAX)] {
            let mut bad = whole.clone();
            bad[at..at + 4].copy_from_slice(&v.to_le_bytes());
            assert!(same(bad.clone(), bad));
        }
    }

    #[test]
    fn the_files_are_read_again_when_one_changed() {
        let dir = std::env::temp_dir().join(format!("larpcity-samemod-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (have, ours) = (dir.join("have.asi"), dir.join("ours.asi"));
        std::fs::write(&ours, dll(2, 2, b"code")).unwrap();
        assert!(!differs(&have, &ours), "nothing installed, nothing to update");
        std::fs::write(&have, dll(1, 1, b"code")).unwrap();
        assert!(!differs(&have, &ours));
        std::fs::write(&have, [dll(1, 1, b"old!"), vec![0; 8]].concat()).unwrap();
        assert!(differs(&have, &ours));
        std::fs::copy(&ours, &have).unwrap();
        assert!(!differs(&have, &ours));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
