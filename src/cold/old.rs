//! Packages of another branch. After a change of branch or of `Cargo.toml` a target folder keeps the libraries that no program of today is made
//! from: with a few versions of Bevy several times 6 GB. Cargo never takes them away. When none of the project's own crates above them was compiled
//! for some days they leave the folder. The store has each of them, packed as nobody has a link to it any more, so on the way back cargo asks for
//! them and nothing is compiled.
//!
//! Cargo's own notes say what is above what. They are only read for this: when they are misunderstood, a library is fetched once more. A library
//! that the store cannot give back whole stays, and so does everything below a build script, because cargo would run the script again.

use super::{store, thin};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

/// So long nothing above was compiled.
const DAYS: Duration = Duration::from_secs(3 * 24 * 3600);

struct Unit { dir: PathBuf, made: SystemTime, below: Vec<String>, script: bool }

/// Cargo's units in a folder by the word that others name them with (since cargo 1.100, where each has a folder of its own).
fn units(profile: &Path) -> HashMap<String, Unit> {
    let below = |d: &Path| fs::read_dir(d).into_iter().flatten().filter_map(Result::ok).map(|e| e.path()).collect::<Vec<_>>();
    let mut all = HashMap::new();
    for dir in below(&profile.join("build")).iter().flat_map(|p| below(p)) {
        for note in below(&dir.join("fingerprint")).into_iter().filter(|f| f.extension().is_some_and(|e| e == "json")) {
            let read = || {
                let id = fs::read_to_string(note.with_extension("")).ok()?.trim().to_owned();
                let j: serde_json::Value = serde_json::from_slice(&fs::read(&note).ok()?).ok()?;
                // Each is a list: the package, the name, whether it is public, and the number that the other's note has as a word.
                let below = j.get("deps")?.as_array()?.iter().map(|d| Some(d.get(3)?.as_u64()?.to_le_bytes().iter().map(|b| format!("{b:02x}")).collect())).collect::<Option<Vec<String>>>()?;
                let name = note.file_name()?.to_string_lossy().into_owned();
                Some((id, Unit { dir: dir.clone(), made: fs::metadata(&note).and_then(|m| m.modified()).ok()?, below, script: name.starts_with("build-script-") || name.starts_with("run-build-script-") }))
            };
            if let Some((id, u)) = read() { all.insert(id, u); }
        }
    }
    all
}

/// All of them and what is below them. `None`: a note is missing.
fn reach<'a>(all: &'a HashMap<String, Unit>, from: impl Iterator<Item = &'a String>) -> Option<HashSet<&'a String>> {
    let (mut seen, mut todo) = (HashSet::new(), from.collect::<Vec<_>>());
    while let Some(id) = todo.pop() { if seen.insert(id) { todo.extend(&all.get(id)?.below); } }
    Some(seen)
}

/// The folders of packages that are only below crates of the project that nobody has compiled since `since`.
fn unused(profile: &Path, since: SystemTime) -> Option<Vec<PathBuf>> {
    let all = units(profile);
    let own: Vec<(&String, bool)> = all.iter().filter(|(_, u)| thin::source_of(&u.dir.join("out")).is_some_and(|s| !store::is_package(&s))).map(|(id, u)| (id, u.made >= since)).collect();
    // Nobody works here, or there is nothing else.
    if !own.iter().any(|o| o.1) || own.iter().all(|o| o.1) { return None; }
    let old = reach(&all, own.iter().filter(|o| !o.1).map(|o| o.0))?;
    let mut stay = reach(&all, own.iter().filter(|o| o.1).map(|o| o.0))?;
    stay.extend(reach(&all, all.iter().filter(|(_, u)| u.script).map(|(id, _)| id))?);
    let stay: HashSet<&Path> = stay.into_iter().filter_map(|id| Some(all.get(id)?.dir.as_path())).collect();
    let mut l: Vec<PathBuf> = old.into_iter().filter_map(|id| all.get(id)).map(|u| u.dir.join("out")).filter(|o| !stay.contains(o.parent().unwrap_or(o)) && thin::source_of(o).is_some_and(|s| store::is_package(&s))).collect();
    l.sort();
    l.dedup();
    Some(l)
}

/// Takes them out of the folder. `is_stopped`: somebody wants us to end.
pub fn leave(root: &Path, profile: &Path, is_stopped: &dyn Fn() -> bool) {
    let Some(since) = SystemTime::now().checked_sub(DAYS) else { return };
    let list = super::users::entries_of(profile);
    let Some(dirs) = unused(profile, since) else { return };
    let files: Vec<PathBuf> = dirs.iter().filter_map(|out| {
        let kept = store::entry(root, list.get(out)?);
        if !store::is_whole(&kept) { return None; }
        let mut l = Vec::new();
        for e in fs::read_dir(out).ok()?.filter_map(Result::ok) {
            let ours = e.path().extension().is_some_and(|x| ["rlib", "rmeta", "dll"].iter().any(|k| x == *k));
            if ours && !kept.join(e.file_name()).is_file() { return None; }
            if ours || e.path().extension().is_some_and(|x| x == "pdb") { l.push(e.path()); }
        }
        Some(l)
    }).flatten().collect();
    if files.is_empty() || is_stopped() { return; }
    // Cargo looks at everything once and then relies on it, so none may be here. The next one waits for this moment.
    let Some(_alone) = crate::inplace::alone(profile) else { return };
    let mut n = 0;
    for f in &files { if fs::remove_file(f).is_ok() { n += 1; } }
    super::log(&format!("{}: {n} files of packages that no program of these days is made from left the folder", profile.display()));
}
