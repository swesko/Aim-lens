//! Updating Aim Lens in place: finding the folder it is already in, swapping
//! the program files, and gathering sessions that ended up in several folders.
//! The parts that need Windows are in setup.rs.

use crate::{calibrate, store};
use std::collections::BTreeSet;
use std::io;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

pub const RECORDER: &str = "AimLens.exe";
pub const WINDOW: &str = "AimLensStudio.exe";

// ---------------------------------------------------------------- the package

const MAGIC: &[u8; 8] = b"AIMPACK1";

/// FNV-1a, to notice a damaged download.
fn checksum(b: &[u8]) -> u64 {
    b.iter().fold(0xcbf2_9ce4_8422_2325, |h, &x| (h ^ x as u64).wrapping_mul(0x100_0000_01b3))
}

/// The setup program with files added at its end.
pub fn pack(setup: &[u8], files: &[(String, Vec<u8>)]) -> Vec<u8> {
    let mut body = Vec::new();
    for (name, data) in files {
        let z = miniz_oxide::deflate::compress_to_vec(data, 9);
        body.extend((name.len() as u32).to_le_bytes());
        body.extend(name.as_bytes());
        body.extend((data.len() as u64).to_le_bytes());
        body.extend((z.len() as u64).to_le_bytes());
        body.extend(z);
    }
    let mut out = setup.to_vec();
    let sum = checksum(&body);
    out.extend(&body);
    out.extend(sum.to_le_bytes());
    out.extend((body.len() as u64).to_le_bytes());
    out.extend(MAGIC);
    out
}

/// The files at the end of a setup program.
pub fn unpack(exe: &[u8]) -> Result<Vec<(String, Vec<u8>)>, String> {
    let bad = || "This setup file is incomplete. Download it again.".to_string();
    let n = exe.len();
    if n < 24 || &exe[n - 8..] != MAGIC {
        return Err(bad());
    }
    let num = |at: usize| u64::from_le_bytes(exe[at..at + 8].try_into().unwrap());
    let (sum, len) = (num(n - 24), num(n - 16) as usize);
    let start = (n - 24).checked_sub(len).ok_or_else(bad)?;
    let mut b = &exe[start..n - 24];
    if checksum(b) != sum {
        return Err(bad());
    }
    fn take<'a>(b: &mut &'a [u8], k: usize) -> Option<&'a [u8]> {
        let (a, rest) = b.split_at_checked(k)?;
        *b = rest;
        Some(a)
    }
    let mut out = Vec::new();
    while !b.is_empty() {
        let mut one = || -> Option<(String, Vec<u8>)> {
            let k = u32::from_le_bytes(take(&mut b, 4)?.try_into().ok()?) as usize;
            let name = String::from_utf8(take(&mut b, k)?.to_vec()).ok()?;
            let size = u64::from_le_bytes(take(&mut b, 8)?.try_into().ok()?) as usize;
            let z = u64::from_le_bytes(take(&mut b, 8)?.try_into().ok()?) as usize;
            let data = miniz_oxide::inflate::decompress_to_vec_with_limit(take(&mut b, z)?, size).ok()?;
            (data.len() == size).then_some((name, data))
        };
        out.push(one().ok_or_else(bad)?);
    }
    Ok(out)
}

// ---------------------------------------------------------------- finding Aim Lens

#[derive(Clone, Debug, PartialEq)]
pub struct Found {
    pub dir: PathBuf,
    pub last_used: SystemTime,
    pub sessions: usize,
    /// empty before 2.3.1
    pub version: String,
}

/// An Aim Lens folder that has been used. A freshly unpacked download has the
/// programs but no log, settings or sessions.
pub fn look(dir: &Path) -> Option<Found> {
    if !dir.join(RECORDER).is_file() {
        return None;
    }
    let used = ["aimlens.log", "aimlens.ini", "status.json"].iter().filter_map(|f| dir.join(f).metadata().ok()?.modified().ok()).max();
    let sessions = recordings(dir).len();
    if used.is_none() && sessions == 0 {
        return None;
    }
    Some(Found {
        dir: dir.to_path_buf(),
        last_used: used.unwrap_or(SystemTime::UNIX_EPOCH),
        sessions,
        version: store::read_status(dir).map(|s| s.version).filter(|v| !v.is_empty()).or_else(|| logged_version(dir)).unwrap_or_default(),
    })
}

/// The version that was started last, from the log. The status file has none
/// once the recorder has closed.
fn logged_version(dir: &Path) -> Option<String> {
    let log = String::from_utf8_lossy(&std::fs::read(dir.join("aimlens.log")).ok()?).into_owned();
    log.lines().rev().find_map(|l| Some(l.split_once("Aim Lens ")?.1.strip_suffix(" started")?.to_string()))
}

/// Looks for Aim Lens in these folders and up to `depth` levels below them.
pub fn scan(roots: &[PathBuf], depth: usize) -> Vec<Found> {
    let mut seen = BTreeSet::new();
    let mut out = Vec::new();
    let mut todo: Vec<(PathBuf, usize)> = roots.iter().map(|r| (r.clone(), depth)).collect();
    // a level with thousands of folders shouldn't keep anyone waiting
    let mut left = 20_000;
    while let Some((dir, depth)) = todo.pop() {
        let key = dir.canonicalize().unwrap_or_else(|_| dir.clone());
        // a folder can be reached twice, with a different depth to go
        if !seen.insert((key.clone(), depth)) || left == 0 {
            continue;
        }
        left -= 1;
        if let Some(f) = look(&dir) {
            if !out.iter().any(|o: &(PathBuf, Found)| o.0 == key) {
                out.push((key, f));
            }
            continue;
        }
        if depth == 0 {
            continue;
        }
        for e in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
            if e.file_type().map(|t| t.is_dir()).unwrap_or(false) {
                todo.push((e.path(), depth - 1));
            }
        }
    }
    out.into_iter().map(|o| o.1).collect()
}

/// The folder to update: the one an earlier setup used, or else the one with
/// the most sessions (the newest of them if they tie).
pub fn choose(found: &[Found], remembered: Option<&Path>) -> Option<usize> {
    let same = |a: &Path, b: &Path| a == b || matches!((a.canonicalize(), b.canonicalize()), (Ok(x), Ok(y)) if x == y);
    if let Some(i) = remembered.and_then(|r| found.iter().position(|f| same(&f.dir, r))) {
        return Some(i);
    }
    (0..found.len()).max_by_key(|&i| (found[i].sessions, found[i].last_used))
}

/// Is version `a` newer than `b`? An empty version is older than any other.
pub fn newer(a: &str, b: &str) -> bool {
    let v = |s: &str| s.split('.').map(|p| p.parse::<u32>().unwrap_or(0)).collect::<Vec<_>>();
    v(a) > v(b)
}

// ---------------------------------------------------------------- the update

/// Puts the files in the folder. If one can't be written, the ones already
/// swapped go back, so the old version still works.
pub fn replace_files(dir: &Path, files: &[(String, Vec<u8>)]) -> io::Result<()> {
    std::fs::create_dir_all(dir)?;
    let old = |name: &str| dir.join(format!("{name}.old"));
    let mut done: Vec<(&str, bool)> = Vec::new();
    let mut run = || -> io::Result<()> {
        for (name, data) in files {
            let new = dir.join(format!("{name}.new"));
            std::fs::write(&new, data)?;
            let had = dir.join(name).exists();
            if had {
                let _ = std::fs::remove_file(old(name));
                if let Err(e) = std::fs::rename(dir.join(name), old(name)) {
                    let _ = std::fs::remove_file(&new);
                    return Err(e);
                }
            }
            done.push((name, had));
            std::fs::rename(&new, dir.join(name))?;
        }
        Ok(())
    };
    let r = run();
    for (name, had) in done {
        if r.is_err() {
            let _ = std::fs::remove_file(dir.join(name));
            let _ = std::fs::remove_file(dir.join(format!("{name}.new")));
            if had {
                let _ = std::fs::rename(old(name), dir.join(name));
            }
        } else {
            let _ = std::fs::remove_file(old(name));
        }
    }
    r
}

const IMPORTED: &str = "imported.txt";

fn recordings(dir: &Path) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = std::fs::read_dir(store::sessions_dir(dir))
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        // an empty file is a recording that was cut off before it began
        .filter(|p| p.extension().is_some_and(|x| x == "aimrec") && p.metadata().map(|m| m.len() > 0).unwrap_or(false))
        .collect();
    v.sort();
    v
}

fn same_file(a: &Path, b: &Path) -> bool {
    matches!((a.metadata(), b.metadata()), (Ok(x), Ok(y)) if x.len() == y.len()) && matches!((std::fs::read(a), std::fs::read(b)), (Ok(x), Ok(y)) if x == y)
}

/// Recordings in `from` that `target` doesn't have, and never got from there
/// before: one that was brought over and then deleted stays deleted.
pub fn missing(target: &Path, from: &Path) -> Vec<PathBuf> {
    let before: BTreeSet<String> = std::fs::read_to_string(target.join(IMPORTED)).unwrap_or_default().lines().map(String::from).collect();
    recordings(from)
        .into_iter()
        .filter(|p| !before.contains(&p.to_string_lossy().to_string()))
        .filter(|p| !p.file_name().map(|n| same_file(p, &store::sessions_dir(target).join(n))).unwrap_or(false))
        .collect()
}

/// Copies what `from` has and `target` doesn't: recordings with their names and
/// notes, calibrations, aim tests and mouse checks. Nothing in `from` changes.
/// Returns how many recordings were copied.
pub fn bring_over(target: &Path, from: &Path) -> io::Result<usize> {
    let to = store::sessions_dir(target);
    std::fs::create_dir_all(&to)?;
    let mut note = std::fs::read_to_string(target.join(IMPORTED)).unwrap_or_default();
    let list = missing(target, from);
    for p in &list {
        let stem = p.file_stem().unwrap_or_default().to_string_lossy().to_string();
        let mut name = stem.clone();
        let mut k = 2;
        while to.join(format!("{name}.aimrec")).exists() {
            name = format!("{stem}-{k}");
            k += 1;
        }
        // the notes first: the window reads a recording as soon as it is there
        if p.with_extension("json").exists() {
            std::fs::copy(p.with_extension("json"), to.join(format!("{name}.json")))?;
        }
        std::fs::copy(p, to.join(format!("{name}.aimrec")))?;
        let report = from.join("reports").join(format!("{stem}.html"));
        if report.exists() {
            let _ = std::fs::create_dir_all(target.join("reports"));
            let _ = std::fs::copy(report, target.join("reports").join(format!("{name}.html")));
        }
        note.push_str(&format!("{}\n", p.to_string_lossy()));
        std::fs::write(target.join(IMPORTED), &note)?;
    }
    for f in ["aimtest_history.csv", "mousecheck_history.csv"] {
        let read = |d: &Path| std::fs::read_to_string(d.join(f)).unwrap_or_default();
        // each line starts with its date
        let mine = read(target);
        let all: BTreeSet<String> = mine.lines().chain(read(from).lines()).filter(|l| !l.trim().is_empty()).map(String::from).collect();
        if all.len() > mine.lines().filter(|l| !l.trim().is_empty()).count() {
            store::write_atomic(&target.join(f), &(all.into_iter().collect::<Vec<_>>().join("\n") + "\n"));
        }
    }
    if from.join(calibrate::HISTORY_FILE).exists() {
        let mut runs = calibrate::load_history(target);
        let n = runs.len();
        for r in calibrate::load_history(from) {
            if !runs.iter().any(|x| x.id == r.id && x.date == r.date) {
                runs.push(r);
            }
        }
        if runs.len() > n {
            runs.sort_by(|a, b| a.date.cmp(&b.date));
            calibrate::save_history(target, &runs);
        }
    }
    Ok(list.len())
}

/// Uses the settings of the folder that was used last. The replaced ones are
/// kept as aimlens.ini.old.
pub fn take_settings(target: &Path, from: &Path) -> io::Result<()> {
    let ini = target.join("aimlens.ini");
    if from.join("aimlens.ini").exists() {
        if ini.exists() {
            std::fs::copy(&ini, target.join("aimlens.ini.old"))?;
        }
        std::fs::copy(from.join("aimlens.ini"), &ini)?;
    }
    if from.join("mousecheck.txt").exists() {
        std::fs::copy(from.join("mousecheck.txt"), target.join("mousecheck.txt"))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("aimlens-install-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn install(dir: &Path, version: &str, recs: &[(&str, &str)]) {
        std::fs::create_dir_all(dir.join("sessions")).unwrap();
        std::fs::write(dir.join(RECORDER), "old recorder").unwrap();
        std::fs::write(dir.join("aimlens.ini"), format!("dpi=800\n# {version}\n")).unwrap();
        store::write_status(dir, &store::Status { version: version.into(), ..Default::default() });
        for (stem, data) in recs {
            std::fs::write(dir.join("sessions").join(format!("{stem}.aimrec")), data).unwrap();
            std::fs::write(dir.join("sessions").join(format!("{stem}.json")), format!("{{\"name\":\"{data}\",\"note\":\"\"}}")).unwrap();
        }
    }

    #[test]
    fn a_package_comes_back_whole_and_damage_is_noticed() {
        let files = vec![("a.exe".to_string(), vec![7u8; 50_000]), ("ü.txt".to_string(), b"hello".to_vec()), ("empty".to_string(), vec![])];
        let mut p = pack(b"MZ setup", &files);
        assert_eq!(unpack(&p).unwrap(), files);
        assert!(unpack(&p[..p.len() - 3]).is_err());
        p[20] ^= 1;
        assert!(unpack(&p).is_err());
        assert!(unpack(b"MZ setup").is_err());
    }

    #[test]
    fn finds_used_folders_and_picks_the_one_with_the_history() {
        let root = temp("scan");
        install(&root.join("claude/aimlens"), "2.3.3", &[("aim-1", "a"), ("aim-2", "b")]);
        install(&root.join("claude/AimLens-2_4_0"), "2.4.0", &[("aim-3", "c"), ("aim-4", "")]);
        // unpacked, never started
        std::fs::create_dir_all(root.join("claude/new")).unwrap();
        std::fs::write(root.join("claude/new").join(RECORDER), "x").unwrap();
        let f = scan(&[root.join("claude"), root.clone()], 2);
        assert_eq!(f.len(), 2, "{f:?}");
        let i = choose(&f, None).unwrap();
        assert!(f[i].dir.ends_with("aimlens") && f[i].sessions == 2 && f[i].version == "2.3.3");
        let j = choose(&f, Some(&root.join("claude/AimLens-2_4_0"))).unwrap();
        assert!(f[j].dir.ends_with("AimLens-2_4_0") && f[j].sessions == 1);
        assert_eq!(choose(&[], None), None);
        // a closed recorder leaves a status without a version
        let d = root.join("claude/aimlens");
        store::write_status(&d, &store::Status::default());
        std::fs::write(d.join("aimlens.log"), "x  recorder Aim Lens 2.3.2 started\nx  recorder Aim Lens 2.3.3 started\nx  window   Aim Lens window opened\n").unwrap();
        assert_eq!(look(&d).unwrap().version, "2.3.3");
        assert!(newer("2.10.0", "2.9.1") && newer("2.4.0", "") && !newer("2.4.0", "2.4.0"));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn sessions_come_together_once() {
        let root = temp("merge");
        let (a, b) = (root.join("a"), root.join("b"));
        install(&a, "2.3.3", &[("aim-1", "one"), ("aim-2", "two")]);
        install(&b, "2.4.0", &[("aim-1", "one"), ("aim-2", "other"), ("aim-3", "three"), ("aim-4", "")]);
        std::fs::write(a.join("mousecheck_history.csv"), "2026-12-20 10:00,1000\n").unwrap();
        std::fs::write(b.join("mousecheck_history.csv"), "2026-12-19 10:00,500\n2026-12-20 10:00,1000\n").unwrap();
        assert_eq!(missing(&a, &b).len(), 2);
        assert_eq!(bring_over(&a, &b).unwrap(), 2);
        let read = |p: &str| std::fs::read_to_string(a.join("sessions").join(p)).unwrap();
        assert_eq!((read("aim-2.aimrec"), read("aim-2-2.aimrec"), read("aim-3.aimrec")), ("two".into(), "other".into(), "three".into()));
        assert!(read("aim-2-2.json").contains("other"));
        assert_eq!(std::fs::read_to_string(a.join("mousecheck_history.csv")).unwrap(), "2026-12-19 10:00,500\n2026-12-20 10:00,1000\n");
        // deleted afterwards: it doesn't come back with the next update
        std::fs::remove_file(a.join("sessions/aim-3.aimrec")).unwrap();
        assert_eq!(bring_over(&a, &b).unwrap(), 0);
        take_settings(&a, &b).unwrap();
        assert!(std::fs::read_to_string(a.join("aimlens.ini")).unwrap().contains("2.4.0"));
        assert!(std::fs::read_to_string(a.join("aimlens.ini.old")).unwrap().contains("2.3.3"));
        assert_eq!(recordings(&b).len(), 3, "the other folder stays as it was");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_failed_update_leaves_the_old_version() {
        let d = temp("swap");
        std::fs::write(d.join("one.exe"), "old one").unwrap();
        // a folder in the way of the second file's temporary name makes it fail
        std::fs::create_dir_all(d.join("two.exe.new")).unwrap();
        let files = [("one.exe".to_string(), b"new one".to_vec()), ("two.exe".to_string(), b"new two".to_vec())];
        assert!(replace_files(&d, &files).is_err());
        assert_eq!(std::fs::read_to_string(d.join("one.exe")).unwrap(), "old one");
        assert!(!d.join("one.exe.old").exists() && !d.join("two.exe").exists());
        std::fs::remove_dir(d.join("two.exe.new")).unwrap();
        replace_files(&d, &files).unwrap();
        assert_eq!(std::fs::read_to_string(d.join("one.exe")).unwrap(), "new one");
        assert_eq!(std::fs::read_dir(&d).unwrap().count(), 2);
        let _ = std::fs::remove_dir_all(&d);
    }
}
