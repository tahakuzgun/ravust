//! Packages of another branch. After a change of branch or of `Cargo.toml` a target folder keeps the libraries that no program of today is made
//! from: with a few versions of Bevy several times 6 GB. Cargo never takes them away. When none of the project's own crates above them was compiled
//! for some days they leave the folder. The store has each of them, packed as nobody has a link to it any more, so on the way back cargo asks for
//! them and nothing is compiled.
//!
//! Cargo's own notes say what is above what. They are only read for this: when they are misunderstood, a library is fetched once more. A library
//! that the store cannot give back whole stays, and so does everything below a build script, because cargo would run the script again.
//!
//! Old forms of a program go as well ([`forms`]). Those the store does not have, so cargo makes one anew that somebody wants again.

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

/// So many forms of one program stay. It gets another one with each feature, flag or version of a package that changes, and cargo keeps them all.
const FORMS: usize = 3;
/// One that was made since then stays in any case: somebody may go to and fro between more of them.
const NEW: Duration = Duration::from_secs(24 * 3600);

/// What a folder of ours says about the unit that it belongs to.
struct Ours { dir: PathBuf, /** Where cargo keeps what rustc made. */ out: PathBuf }

/// Those of which it is certain. Only where each unit has a folder of its own (since cargo 1.100).
fn ours(profile: &Path) -> Vec<Ours> {
    let build = profile.join("build");
    fs::read_dir(profile.join(crate::name::FOLDER)).into_iter().flatten().filter_map(Result::ok).map(|e| e.path()).filter_map(|dir| {
        let (link, state) = (fs::read(dir.join("link.json")), dir.join("state.json"));
        let j: serde_json::Value = serde_json::from_slice(&link.or_else(|_| fs::read(state)).ok()?).ok()?;
        // The record of a link has a list, the state of a crate has names with more about each.
        let outputs: Vec<&str> = match j.get("outputs")? { serde_json::Value::Array(l) => l.iter().map(|o| o.as_str()).collect::<Option<_>>()?, serde_json::Value::Object(m) => m.keys().map(String::as_str).collect(), _ => return None };
        let out = Path::new(outputs.first()?).parent()?.to_owned();
        // A target folder that has moved has other names in it.
        let is_sure = out.starts_with(&build) && out.ends_with("out") && outputs.iter().all(|o| Path::new(o).parent() == Some(&out));
        is_sure.then_some(Ours { dir, out })
    }).collect()
}

fn is_program(file: &Path) -> bool { file.is_file() && file.extension().map_or(!cfg!(windows), |e| e == "exe") }

/// Cargo's folders of programs of which there are enough newer forms. The same name with its source in another folder is another program: several projects can share a target folder.
fn too_many(profile: &Path, before: SystemTime) -> Vec<PathBuf> {
    let files = |d: &Path| fs::read_dir(d).into_iter().flatten().filter_map(Result::ok).map(|e| e.path()).collect::<Vec<_>>();
    let mut all: HashMap<(PathBuf, String, u64), Vec<(SystemTime, PathBuf)>> = HashMap::new();
    for (package, unit) in files(&profile.join("build")).into_iter().flat_map(|p| files(&p).into_iter().map(move |u| (p.clone(), u))) {
        let notes: Vec<PathBuf> = files(&unit.join("fingerprint")).into_iter().filter(|f| f.extension().is_some_and(|e| e == "json")).collect();
        // One note for each unit. With another number somebody does this in another way.
        let [note] = &notes[..] else { continue };
        let name = note.file_stem().unwrap_or_default().to_string_lossy().into_owned();
        if !["bin-", "test-", "example-", "bench-"].iter().any(|k| name.starts_with(k)) || !files(&unit.join("out")).iter().any(|f| is_program(f)) { continue; }
        // Cargo's number for the place of the source.
        let place = || serde_json::from_slice::<serde_json::Value>(&fs::read(note).ok()?).ok()?.get("path")?.as_u64();
        let (Some(place), Ok(made)) = (place(), fs::metadata(note).and_then(|m| m.modified())) else { continue };
        all.entry((package, name, place)).or_default().push((made, unit));
    }
    let mut out: Vec<PathBuf> = all.into_values().flat_map(|mut l| { l.sort(); l.into_iter().rev().skip(FORMS) }).filter(|(made, _)| *made < before).map(|(_, unit)| unit).collect();
    out.sort();
    out
}

/// Takes out of the folder the old forms of a program, and what belongs to a unit that cargo no longer has.
pub fn forms(profile: &Path, is_stopped: &dyn Fn() -> bool) {
    let Some(before) = SystemTime::now().checked_sub(NEW) else { return };
    let is_gone = |o: &Ours| o.out.parent().is_some_and(|u| !u.exists());
    let there = ours(profile);
    if is_stopped() || too_many(profile, before).is_empty() && !there.iter().any(is_gone) { return; }
    // Cargo relies on what it has seen, and nobody else may begin before this is over.
    let Some(_alone) = crate::inplace::alone(profile).filter(|l| !l.is_empty()) else { return };
    let there = ours(profile);
    let (mut programs, mut notes) = (0, 0);
    for unit in too_many(profile, before) {
        if is_stopped() { return; }
        // Somebody runs it: the system lets nobody write into it then.
        let is_free = |f: &Path| fs::File::options().write(true).open(f).is_ok();
        if !fs::read_dir(unit.join("out")).into_iter().flatten().filter_map(Result::ok).map(|e| e.path()).filter(|f| is_program(f)).all(|f| is_free(&f)) { continue; }
        // Cargo's note first. Without it cargo makes the program anew, whatever else is left if this is cut off.
        if fs::remove_dir_all(unit.join("fingerprint")).is_ok() { programs += usize::from(fs::remove_dir_all(&unit).is_ok()); }
    }
    let root = profile.join(crate::name::FOLDER);
    for o in there.iter().filter(|o| is_gone(o)) {
        if is_stopped() { return; }
        // Without its state nobody uses what is left.
        for f in ["state.json", "link.json"] { if fs::remove_file(o.dir.join(f)).is_err_and(|e| e.kind() != std::io::ErrorKind::NotFound) { return; } }
        crate::versions::forget(&root, &o.dir);
        notes += usize::from(crate::state::remove_folder(&o.dir).is_ok());
    }
    if programs + notes > 0 { super::log(&format!("{}: {programs} old forms of programs left the folder, and {notes} folders whose unit is gone", profile.display())); }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn old_forms_of_a_program() {
        let profile = std::env::temp_dir().join(format!("{}-forms-{}", crate::name::NAME, std::process::id())).join("debug");
        let _ = fs::remove_dir_all(&profile);
        let write = |f: PathBuf, t: &str| { fs::create_dir_all(f.parent().unwrap()).unwrap(); fs::write(f, t).unwrap(); };
        let end = if cfg!(windows) { ".exe" } else { "" };
        // The name of the unit, what it is, the number of its source's place, and its age in days.
        let unit = |hash: &str, kind: &str, place: u64, days: u64| {
            let u = profile.join("build/app").join(hash);
            let program = u.join("out").join(format!("app{end}"));
            write(program.clone(), "program");
            let note = u.join("fingerprint").join(format!("{kind}.json"));
            write(note.clone(), &serde_json::json!({ "path": place }).to_string());
            fs::File::options().write(true).open(&note).unwrap().set_modified(SystemTime::now() - Duration::from_secs(days * 24 * 3600)).unwrap();
            write(profile.join(crate::name::FOLDER).join(format!("app-{hash}")).join("link.json"), &serde_json::json!({ "outputs": [program] }).to_string());
        };
        for (i, days) in [9, 8, 7, 6, 5].into_iter().enumerate() { unit(&format!("a{i}"), "bin-app", 1, days); }
        for i in 0..4 { unit(&format!("b{i}"), "test-bin-app", 1, 0); }
        for i in 0..2 { unit(&format!("c{i}"), "bin-app", 2, 20); }
        unit("gone", "bin-app", 3, 2);
        // Another cargo, with another note.
        for i in 0..5 { unit(&format!("d{i}"), "bin-app", 4, 20); write(profile.join(format!("build/app/d{i}/fingerprint/bin-app.json")), "{}"); }
        fs::remove_dir_all(profile.join("build/app/gone")).unwrap();
        // Nobody knows whose this is.
        write(profile.join(crate::name::FOLDER).join("other/state.json"), "{\"outputs\":{\"/elsewhere/out/x\":1}}");
        write(profile.join(".cargo-lock"), "");
        let list = |d: PathBuf| { let mut l: Vec<String> = fs::read_dir(d).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect(); l.sort(); l };
        let there = || (list(profile.join("build/app")), list(profile.join(crate::name::FOLDER)));
        let before = there();
        let lock = fs::File::options().write(true).open(profile.join(".cargo-lock")).unwrap();
        lock.lock().unwrap();
        forms(&profile, &|| false);
        assert_eq!(there(), before, "cargo is in there");
        drop(lock);
        forms(&profile, &|| false);
        let (units, folders) = there();
        fs::remove_dir_all(profile.parent().unwrap()).unwrap();
        assert_eq!(units, ["a2", "a3", "a4", "b0", "b1", "b2", "b3", "c0", "c1", "d0", "d1", "d2", "d3", "d4"]);
        assert_eq!(folders, units.iter().map(|u| format!("app-{u}")).chain(["other".to_owned()]).collect::<Vec<_>>(), "what is left of ours");
    }
}
