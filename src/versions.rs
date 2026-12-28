//! Earlier states of the project's own crates. Who goes back to a branch, or takes an edit back, gets what was built then.
//!
//! Before a crate is compiled anew, what is kept of it gets a second name in `versions` beside the crates' folders. No file is copied or
//! read for that. A state comes back only when everything that made it is the same again: the call, the dependencies, the sources and what
//! else was read, and every crate below has the metadata it had then. Its folder lies in the target folder, so `cargo clean` ends it too.

use crate::state::{self, FileId, State};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::{Error, Read, Result};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

pub const FOLDER: &str = "versions";
/// Crates below with the hash of their metadata. A state can fit to more than one such set: a crate stays although something below got
/// new metadata, when it contains none of the code that changed.
pub type Below = Vec<BTreeMap<String, String>>;
const BELOW: &str = "below";
const UNDER: &str = "under";
const READ: &str = "read";
const BORN: &str = "born";
/// The list of source files that rustc wrote for cargo.
pub const LIST: &str = "d";
/// States of one crate.
const MOST: usize = 5;
/// Sets of crates below that are remembered for one state.
const SETS: usize = 16;

/// What has to be the same again.
#[derive(Serialize, Deserialize)]
struct Look {
    format: u32,
    call: String,
    externs: Vec<(String, String)>,
    generated: String,
    env: Vec<(String, Option<String>)>,
    inputs: BTreeMap<String, String>,
    /// For a crate that can reach a macro that may read anything (`beside.rs`): the content of all it could have read.
    read: Option<String>,
    /// What a macro was linked from.
    contents: Option<String>,
    below: Below,
}

/// The present, to compare with.
pub struct Now<'a> { pub call: &'a str, pub externs: &'a [(String, String)], pub generated: &'a str, pub known: Option<&'a State>, pub below: Option<BTreeMap<String, String>> }

fn seconds() -> u64 { SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs()) }

pub fn hash_of(unit: &Path) -> Option<[u8; 16]> {
    let file = fs::read_to_string(unit.join("out")).ok()?;
    let mut head = [0u8; 40];
    fs::File::open(file).ok()?.read_exact(&mut head).ok()?;
    crate::meta::hash(&head)
}

/// The hash of the metadata in an earlier state.
pub fn hash_in(version: &Path) -> Option<[u8; 16]> {
    let file = fs::read_dir(version).ok()?.filter_map(std::result::Result::ok).map(|e| e.path()).find(|p| p.extension().is_some_and(|e| e == "rmeta"))?;
    let mut head = [0u8; 40];
    fs::File::open(file).ok()?.read_exact(&mut head).ok()?;
    crate::meta::hash(&head)
}

/// The hash that rustc gave the metadata in an earlier state. It may have another one now, only because of the crates below.
pub fn first_hash_in(version: &Path) -> Option<[u8; 16]> {
    let s: State = serde_json::from_slice(&fs::read(version.join("state.json")).ok()?).ok()?;
    s.made.map(|m| m.0).or_else(|| hash_in(version))
}

/// Names of all managed crates below, from the folders of the direct ones. Every crate writes its list before it is compiled, so the ones
/// above find it, also when they start as soon as the metadata exists.
pub fn note_under(dir: &Path, direct: &[PathBuf]) {
    let all: BTreeSet<String> = direct.iter().filter(|d| d.join("out").is_file()).flat_map(|d| under(d).into_iter().chain([d.to_string_lossy().into_owned()])).collect();
    let text: String = all.iter().map(|u| format!("{u}\n")).collect();
    let file = dir.join(UNDER);
    if fs::read_to_string(&file).is_ok_and(|t| t == text) { return; }
    if fs::create_dir_all(dir).and_then(|()| state::write_atomic(&file, text.as_bytes())).is_err() { let _ = fs::remove_file(file); }
}
fn under(dir: &Path) -> Vec<String> { fs::read_to_string(dir.join(UNDER)).unwrap_or_default().lines().map(str::to_owned).collect() }

/// Cargo's lists of the source files of all managed crates below this one.
pub fn sources_below(dir: &Path) -> Option<Vec<PathBuf>> {
    Some(under(dir).iter().filter_map(|u| { let out = PathBuf::from(fs::read_to_string(Path::new(u).join("out")).ok()?); let stem = out.file_stem()?.to_str()?; Some(out.with_file_name(format!("{}.d", stem.strip_prefix("lib").unwrap_or(stem)))) }).collect())
}

/// They with their metadata of now. `None` when one of them has none.
pub fn below(dir: &Path) -> Option<BTreeMap<String, String>> {
    if !dir.join(UNDER).is_file() { return None; }
    under(dir).into_iter().map(|u| { let h = hash_of(Path::new(&u))?; Some((u, h.iter().map(|b| format!("{b:02x}")).collect())) }).collect()
}

fn sets(dir: &Path) -> Below { fs::read(dir.join(BELOW)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default() }

/// Writes down what lies below a state that was just made (`new`) or was just found to be good with it.
pub fn stands_on(dir: &Path, below: Option<BTreeMap<String, String>>, new: bool) {
    if new { let _ = state::write_atomic(&dir.join(BORN), seconds().to_string().as_bytes()); }
    let Some(b) = below else { let _ = fs::remove_file(dir.join(BELOW)); return };
    let mut all = if new { Vec::new() } else { sets(dir) };
    if all.last() == Some(&b) { return; }
    all.retain(|s| *s != b);
    all.push(b);
    if all.len() > SETS { all.remove(0); }
    let done = serde_json::to_vec(&all).ok().and_then(|t| state::write_atomic(&dir.join(BELOW), &t).ok());
    if done.is_none() { let _ = fs::remove_file(dir.join(BELOW)); }
}

/// Files and variables. A variable that only a macro reads does not make cargo call rustc again, but when it does, the macro sees the new one.
fn read_now(root: &Path) -> Option<String> { crate::beside::anywhere(&root.join("reads"), &|t| t).map(with_environment) }
fn with_environment(files: String) -> String { format!("{files} {}", crate::cold::environment_hash()) }

/// What a macro could have read for a state that was just made, for [`note`]. `None`, when some of it was written after `start`, while the
/// compiler ran.
pub fn noted(root: &Path, macros_read: &str, start: u128) -> Option<String> {
    if macros_read == "not known" { return None; }
    crate::beside::anywhere_quiet(&root.join("reads"), &|t| t, start).map(with_environment)
}
pub fn note(dir: &Path, noted: Option<String>) {
    if noted.and_then(|t| state::write_atomic(&dir.join(READ), t.as_bytes()).ok()).is_none() { let _ = fs::remove_file(dir.join(READ)); }
}

/// Files of a crate's folder that make up its state. `program`: what is linked is made again from its objects.
fn files(dir: &Path, program: bool) -> Vec<PathBuf> {
    fs::read_dir(dir).into_iter().flatten().filter_map(std::result::Result::ok).map(|e| e.path()).filter(|p| {
        let name = p.file_name().unwrap_or_default().to_string_lossy();
        matches!(&*name, "state.json" | "ids" | "defined" | "wanted" | "gone" | "first.rlib" | "link.json" | "contents" | crate::record::FILE | BELOW | BORN | READ | LIST) || name.ends_with(".rlib") || name.ends_with(".rmeta") || !program && name.ends_with(".dll")
    }).collect()
}

fn link(from: &Path, to: &Path) -> Result<()> { state::place(from, to) }

struct Entry { path: PathBuf, unit: String, born: u64, away: u64, bytes: u64 }

/// `<crate>@<born>-<put away>-<bytes>`
fn entries(root: &Path) -> Vec<Entry> {
    fs::read_dir(root.join(FOLDER)).into_iter().flatten().filter_map(std::result::Result::ok).filter_map(|e| {
        let name = e.file_name().to_string_lossy().into_owned();
        let (unit, rest) = name.rsplit_once('@')?;
        let mut n = rest.split('-').map(|n| n.parse().ok());
        Some(Entry { path: e.path(), unit: unit.to_owned(), born: n.next()??, away: n.next()??, bytes: n.next()?? })
    }).collect()
}

/// How many earlier states there are, and the bytes on the disk that only they need.
pub fn size(root: &Path) -> (usize, u64) {
    let below = |d: &Path| fs::read_dir(d).into_iter().flatten().filter_map(std::result::Result::ok).map(|e| e.path()).collect::<Vec<_>>();
    let all = entries(root);
    let files = all.iter().flat_map(|e| below(&e.path).into_iter().chain(below(&e.path.join("objects")))).filter(|f| f.is_file() && ravust_os::links(f) == Some(1));
    (all.len(), files.filter_map(|f| ravust_os::size_on_disk(&f)).sum())
}

/// Gives the present state of the crate a second name.
pub fn put_away(root: &Path, dir: &Path, s: &State, program: bool) -> Result<()> {
    // A build that was stopped can have put new files beside the old notes. Such a mixture would come back later as the state it is not.
    for (path, id) in s.outputs.iter().filter(|_| !program) {
        let file = dir.join(Path::new(path).file_name().unwrap_or_default());
        // Cargo gives what `check` made the time at which it called, so with another time the content has to tell.
        if state::stamp(&file) != Some((id.size, id.time)) && (id.hash.is_empty() || state::hash_file(&file).as_deref() != Some(id.hash.as_str())) { return Err(Error::other("the files are not the ones of the state")); }
    }
    let time = |f: &str| state::stamp(&dir.join(f)).map(|s| s.1);
    if time("link.json") > time("state.json") { return Err(Error::other("linked after the state was written")); }
    let below = sets(dir);
    // Without this nothing tells whether it fits later.
    if below.is_empty() { return Ok(()); }
    let look = Look { format: s.format, call: s.call.clone(), externs: s.externs.clone(), generated: s.generated.clone(), env: s.env.clone(), inputs: s.inputs.iter().map(|(p, i)| (p.clone(), i.hash.clone())).collect(), read: fs::read_to_string(dir.join(READ)).ok(), contents: fs::read_to_string(dir.join("contents")).ok().filter(|_| !program), below };
    if s.macros_read.is_some() && look.read.is_none() { return Ok(()); }
    let unit = dir.file_name().unwrap_or_default().to_string_lossy().into_owned();
    let text = serde_json::to_vec(&look)?;
    let same: Vec<Entry> = entries(root).into_iter().filter(|e| e.unit == unit && fs::read(e.path.join("look")).is_ok_and(|t| t == text)).collect();
    let all = root.join(FOLDER);
    let make = all.join(format!("{unit}.{}.new", std::process::id()));
    // One that never got its objects, because the compiler found an error after it.
    if let Some(p) = pending(dir) { let _ = fs::remove_file(dir.join(PENDING)); let _ = fs::remove_dir_all(p.make); }
    let _ = fs::remove_dir_all(&make);
    fs::create_dir_all(&make)?;
    let born = fs::read_to_string(dir.join(BORN)).ok().and_then(|b| b.parse().ok()).unwrap_or_else(seconds);
    let mut bytes = 0;
    let done = (|| {
        for f in files(dir, program) { let to = make.join(f.file_name().unwrap_or_default()); link(&f, &to)?; bytes += fs::metadata(&to)?.len(); }
        if let Ok(list) = fs::read_dir(dir.join("objects")) {
            if !program { fs::create_dir(make.join("objects"))?; }
            for f in list { let f = f?; if !program { link(&f.path(), &make.join("objects").join(f.file_name()))?; } bytes += f.metadata()?.len(); }
        }
        // Last: an entry without it is not one.
        fs::write(make.join("look"), &text)
    })();
    if done.is_err() { let _ = fs::remove_dir_all(&make); return done; }
    let p = Pending { make, unit, born, bytes, same: same.into_iter().map(|e| e.path).collect(), objects: listed(&dir.join("objects")) };
    if program && dir.join("objects").is_dir() { return state::write_atomic(&dir.join(PENDING), &serde_json::to_vec(&p)?).inspect_err(|_| { let _ = fs::remove_dir_all(&p.make); }); }
    p.enter(root)?;
    tidy(root, &p.unit);
    Ok(())
}

/// An earlier state of a program that has everything but its objects. There are hundreds of them, and most edits replace them all: so their
/// folder is not given second names now and deleted later, it moves when the next link needs its place. Until then, and when that link never
/// comes, the present state is whole. Who changes the folder `objects` calls [`empty_objects`], and a note
/// about other objects than the ones that lie there is not used.
#[derive(Serialize, Deserialize)]
struct Pending { make: PathBuf, unit: String, born: u64, bytes: u64, same: Vec<PathBuf>, /** Names, sizes and times of the objects it is about. */ objects: String }
const PENDING: &str = "away";

fn pending(dir: &Path) -> Option<Pending> { serde_json::from_slice(&fs::read(dir.join(PENDING)).ok()?).ok() }

fn listed(dir: &Path) -> String {
    let mut all: Vec<String> = fs::read_dir(dir).into_iter().flatten().filter_map(std::result::Result::ok).map(|e| { let m = e.metadata().ok(); format!("{:?} {:?}\n", e.file_name(), m.map(|m| (m.len(), m.modified().ok()))) }).collect();
    all.sort();
    blake3::hash(all.concat().as_bytes()).to_hex().to_string()
}

/// When somebody holds the folder open and it cannot move.
fn second_names(from: &Path, to: &Path) -> Result<()> {
    // Under this name only when it is whole.
    let part = to.with_extension("part");
    let _ = state::remove_folder(&part);
    fs::create_dir(&part)?;
    let files: Vec<PathBuf> = fs::read_dir(from)?.map(|f| f.map(|f| f.path())).collect::<Result<_>>()?;
    state::for_each(&files, |f| link(f, &part.join(f.file_name().unwrap_or_default()))).into_iter().collect::<Result<()>>()?;
    fs::rename(part, to)
}

/// Makes room for other objects. The ones that are there go to the earlier state that waits for them.
pub fn empty_objects(dir: &Path) {
    let _ = finish(dir, true);
    let _ = state::remove_folder(&dir.join("objects"));
}

/// Gives the earlier state its objects, if one waits for them, and says where it lies now. It can be stopped after every step and called again.
pub fn finish(dir: &Path, limits: bool) -> Result<Option<PathBuf>> {
    if !dir.join(PENDING).exists() { return Ok(None); }
    let (Some(p), Some(root)) = (pending(dir), dir.parent()) else { return fs::remove_file(dir.join(PENDING)).map(|()| None) };
    let to = p.make.join("objects");
    let moved = if !p.make.is_dir() || to.is_dir() { Ok(()) } else if listed(&dir.join("objects")) != p.objects { Err(Error::other("other objects")) } else { fs::rename(dir.join("objects"), &to).or_else(|_| second_names(&dir.join("objects"), &to)) };
    // Nothing of a state that did not become whole.
    if moved.is_err() { let _ = fs::remove_dir_all(&p.make); }
    let at = if p.make.is_dir() { Some(p.enter(root)?) } else { None };
    fs::remove_file(dir.join(PENDING))?;
    if limits { tidy(root, &p.unit); }
    Ok(at)
}

/// Another name for a folder. Windows refuses that as long as somebody has a file in it open, and a virus scanner looks at every new name of a program or a
/// macro. Without a second try the state would be lost, and the way back to it would compile.
fn moved(from: &Path, to: &Path) -> Result<()> {
    const DENIED: i32 = 5;
    const SHARED: i32 = 32;
    for _ in 0..25 {
        match fs::rename(from, to) { Err(e) if matches!(e.raw_os_error(), Some(DENIED | SHARED)) => std::thread::sleep(std::time::Duration::from_millis(10)), r => return r }
    }
    fs::rename(from, to)
}

impl Pending {
    /// From here on it is found.
    fn enter(&self, root: &Path) -> Result<PathBuf> {
        let (Self { make, unit, born, bytes, same, .. }, all) = (self, root.join(FOLDER));
        for e in same { let _ = state::remove_folder(&e.join("objects")); let _ = fs::remove_dir_all(e); }
        // Others may have gone in this very second. This one is the last of them all.
        let mut away = entries(root).iter().filter(|e| e.unit == *unit).map(|e| e.away + 1).max().unwrap_or(0).max(seconds());
        while all.join(format!("{unit}@{born}-{away}-{bytes}")).exists() { away += 1; }
        let to = all.join(format!("{unit}@{born}-{away}-{bytes}"));
        moved(make, &to).inspect_err(|_| { let _ = fs::remove_dir_all(make); })?;
        Ok(to)
    }
}

/// Bytes that earlier states of one target folder may take.
fn limit() -> u64 {
    let gb = std::env::var(var!("VERSIONS_GB")).ok().and_then(|v| v.parse::<f64>().ok()).filter(|v| *v >= 0.0).unwrap_or(4.0);
    (gb * 1e9) as u64
}

/// Seconds that a state stood. A shorter time is none: in quick edits the time a crate takes to compile would count, and then one crate keeps the state that
/// another one drops. Whoever goes back to it finds only half of it.
const STOOD: u64 = 60;

/// The crate is no longer in this folder, and its earlier states are for nobody.
pub fn forget(root: &Path, dir: &Path) {
    let unit = dir.file_name().unwrap_or_default().to_string_lossy();
    for e in entries(root).into_iter().filter(|e| e.unit == unit) { let _ = state::remove_folder(&e.path.join("objects")); let _ = fs::remove_dir_all(&e.path); }
}

/// Holds the limit. What stood for a long time goes later than what was typed over after a minute. The two that were put away last stay in
/// any case: somebody goes to and fro between them.
fn tidy(root: &Path, unit: &str) {
    // What a stopped build had begun to put away. A day, because another build may be at it now.
    for e in fs::read_dir(root.join(FOLDER)).into_iter().flatten().filter_map(std::result::Result::ok).filter(|e| e.file_name().to_string_lossy().ends_with(".new")) {
        if e.metadata().and_then(|m| m.modified()).is_ok_and(|t| t.elapsed().is_ok_and(|a| a.as_secs() > 24 * 3600)) { let _ = fs::remove_dir_all(e.path()); }
    }
    let mut all = entries(root);
    all.sort_by_key(|e| std::cmp::Reverse(e.away));
    let last: Vec<PathBuf> = all.iter().filter(|e| e.unit == unit).take(2).map(|e| e.path.clone()).collect();
    let stood = |e: &Entry| Some(e.away.saturating_sub(e.born)).filter(|s| *s >= STOOD).map_or(0, |s| s.min(6 * 3600));
    all.sort_by_key(|e| std::cmp::Reverse((last.contains(&e.path), e.away + 4 * stood(e))));
    let (mut bytes, mut mine, most) = (0u64, 0, limit());
    for e in all {
        bytes += e.bytes;
        if e.unit == unit { mine += 1; }
        if bytes > most || e.unit == unit && mine > MOST { let _ = state::remove_folder(&e.path.join("objects")); let _ = fs::remove_dir_all(&e.path); bytes -= e.bytes; }
    }
}

/// An earlier state that fits to the present.
pub fn find(root: &Path, dir: &Path, now: &Now<'_>, program: bool) -> Option<PathBuf> {
    let unit = dir.file_name()?.to_string_lossy().into_owned();
    let below = now.below.as_ref()?;
    let mut mine: Vec<Entry> = entries(root).into_iter().filter(|e| e.unit == unit).collect();
    // The state of just now can be the right one, too: git writes the files anew on every way back, and by their times alone it is another one.
    if let Some(p) = pending(dir).filter(|p| p.make.is_dir()) { mine.push(Entry { path: p.make, unit, born: p.born, away: u64::MAX, bytes: p.bytes }); }
    mine.sort_by_key(|e| std::cmp::Reverse(e.away));
    let mut hashes: BTreeMap<String, Option<String>> = BTreeMap::new();
    let mut hash = |p: &str| hashes.entry(p.to_owned()).or_insert_with(|| state::identify(Path::new(p), now.known.and_then(|k| k.inputs.get(p))).map(|i: FileId| i.hash)).clone();
    let mut read = None;
    mine.into_iter().find(|e| {
        let Some(l) = fs::read(e.path.join("look")).ok().and_then(|t| serde_json::from_slice::<Look>(&t).ok()) else { return false };
        l.format == state::FORMAT * 1000 + crate::interface::RULES && l.call == now.call && l.externs == now.externs && l.generated == now.generated && l.below.contains(below)
            && (program || !e.path.join("link.json").is_file() || crate::linker::fits(&e.path))
            && l.env.iter().all(|(k, v)| std::env::var(k).ok() == *v)
            && l.inputs.iter().all(|(p, h)| hash(p).as_ref() == Some(h))
            && (l.read.is_none() || l.read == *read.get_or_insert_with(|| read_now(root)))
    }).map(|e| e.path)
}

/// Is there an earlier state of this crate that was made from these texts (file and hash)? Nothing else is asked, so it may still not fit.
pub fn had(root: &Path, dir: &Path, now: &BTreeMap<&str, String>) -> bool {
    let unit = dir.file_name().unwrap_or_default().to_string_lossy().into_owned();
    let waiting = pending(dir).map(|p| p.make);
    entries(root).into_iter().filter(|e| e.unit == unit).map(|e| e.path).chain(waiting).any(|p| {
        // What cannot be read has to be looked at in the long way.
        let Some(l) = fs::read(p.join("look")).ok().and_then(|t| serde_json::from_slice::<Look>(&t).ok()) else { return true };
        l.inputs.iter().all(|(f, h)| now.get(f.as_str()) == Some(h))
    })
}

/// Puts an earlier state back into the crate's folder. When this is cut off, the mark stays and the crate is compiled. `version` says afterwards where
/// it lies: one that waited for its objects moves when it gets them.
pub fn put_back(version: &mut PathBuf, dir: &Path, program: bool) -> Result<State> {
    fs::write(dir.join(state::CHANGING), b"")?;
    // Without the limits, which could take away what is to come back.
    if let Some(at) = finish(dir, false)? && !version.is_dir() { *version = at; }
    let version = &*version;
    for f in files(dir, program) { fs::remove_file(f)?; }
    let _ = fs::remove_dir_all(dir.join("objects"));
    // The linker's notes are about the macro that was here.
    if !program && dir.join("inplace").is_dir() { fs::remove_dir_all(dir.join("inplace"))?; }
    for f in files(version, program) { link(&f, &dir.join(f.file_name().unwrap_or_default()))?; }
    if let Ok(list) = fs::read_dir(version.join("objects")) {
        fs::create_dir(dir.join("objects"))?;
        for f in list { let f = f?; link(&f.path(), &dir.join("objects").join(f.file_name()))?; }
    }
    let mut s: State = serde_json::from_slice(&fs::read(dir.join("state.json"))?)?;
    // The files got another time when somebody used them in between. Nobody writes into them as long as they have a name here.
    // A program is linked again anyway.
    for (path, id) in s.outputs.iter_mut().filter(|_| !program) {
        let Some((size, time)) = state::stamp(&dir.join(Path::new(path).file_name().unwrap_or_default())) else { return Err(Error::other("a file is missing")) };
        if size != id.size { return Err(Error::other("a file has another size")); }
        id.time = time;
    }
    // The content is the same, times may be others.
    if s.macros_read.is_some() {
        s.macros_read = Some(crate::beside::here(s.inputs.keys(), &s.named, u128::MAX).ok_or_else(|| Error::other("too many files"))?);
        // Git has written the sources anew. That is no wish to see the macros run once more.
        for (path, id) in &mut s.inputs { if let Some((size, time)) = state::stamp(Path::new(path)).filter(|n| n.0 == id.size) { (id.size, id.time) = (size, time); } }
    }
    Ok(s)
}

/// Crates that stand on this one.
pub fn above(root: &Path, unit: &str) -> Vec<PathBuf> {
    fs::read_dir(root).into_iter().flatten().filter_map(std::result::Result::ok).map(|e| e.path()).filter(|d| under(d).iter().any(|u| u == unit)).collect()
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    /// Two states of one size can be put away within one second, as with an edit that is taken back at once.
    #[test]
    fn states_of_one_second_do_not_push_each_other_out() {
        let root = std::env::temp_dir().join(format!("versions-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let dir = root.join("low-1");
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("d"), "").unwrap();
        for (f, t) in [(BELOW, "[{}]"), (BORN, "7"), ("state.json", "{}")] { fs::write(dir.join(f), t).unwrap(); }
        for call in ["one", "two", "three"] { put_away(&root, &dir, &State { call: call.into(), ..State::default() }, false).unwrap(); }
        assert_eq!(entries(&root).len(), 3);
        fs::remove_dir_all(&root).unwrap();
    }

    /// Five states that stood for hours, and then somebody goes to and fro between two others. These two must not go for the old ones.
    #[test]
    fn the_last_two_states_stay() {
        let root = std::env::temp_dir().join(format!("versions-last-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let dir = root.join("low-1");
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("d"), "").unwrap();
        let away = |call: &str, stood: u64| {
            for (f, t) in [(BELOW, "[{}]".to_owned()), (BORN, (seconds() - stood).to_string()), ("state.json", "{}".to_owned())] { fs::write(dir.join(f), t).unwrap(); }
            put_away(&root, &dir, &State { call: call.into(), ..State::default() }, false).unwrap();
        };
        let there = |call: &str| entries(&root).iter().any(|e| fs::read_to_string(e.path.join("look")).unwrap().contains(&format!("\"{call}\"")));
        for old in ["1", "2", "3", "4", "5"] { away(old, 5 * 3600); }
        for (call, other) in [("to", "5"), ("fro", "to"), ("to", "fro"), ("fro", "to")] {
            away(call, 1);
            assert!(there(call) && there(other), "{call} was put away, {other} before it");
            assert_eq!(entries(&root).len(), MOST);
        }
        fs::remove_dir_all(&root).unwrap();
    }

    /// Somebody looks into a file at the moment when the state gets its name.
    #[cfg(windows)]
    #[test]
    fn a_state_that_is_looked_at_is_kept() {
        let root = std::env::temp_dir().join(format!("versions-open-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let make = root.join(FOLDER).join("low-1.1.new");
        fs::create_dir_all(&make).unwrap();
        fs::write(make.join("look"), "one").unwrap();
        let open = fs::File::open(make.join("look")).unwrap();
        let looks = std::thread::spawn(move || { std::thread::sleep(std::time::Duration::from_millis(60)); drop(open); });
        let at = Pending { make, unit: "low-1".into(), born: 7, bytes: 3, same: Vec::new(), objects: String::new() }.enter(&root).unwrap();
        looks.join().unwrap();
        assert_eq!(fs::read_to_string(at.join("look")).unwrap(), "one");
        fs::remove_dir_all(&root).unwrap();
    }

    /// Six quick edits. One crate took longer to compile in the first build, the other one in the second. Both have to drop the same state, or a way back
    /// finds the one and not the other.
    #[test]
    fn all_crates_drop_the_same_state() {
        let root = std::env::temp_dir().join(format!("versions-same-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let left = |unit: &str, stood: [u64; 6]| {
            let dir = root.join(unit);
            fs::create_dir_all(&dir).unwrap();
            fs::write(dir.join("d"), "").unwrap();
            for (call, stood) in ["a", "b", "c", "d", "e", "f"].into_iter().zip(stood) {
                for (f, t) in [(BELOW, "[{}]".to_owned()), (BORN, (seconds() - stood).to_string()), ("state.json", "{}".to_owned())] { fs::write(dir.join(f), t).unwrap(); }
                put_away(&root, &dir, &State { call: call.into(), ..State::default() }, false).unwrap();
            }
            let mut calls: Vec<String> = entries(&root).iter().filter(|e| e.unit == unit).map(|e| serde_json::from_slice::<Look>(&fs::read(e.path.join("look")).unwrap()).unwrap().call).collect();
            calls.sort();
            calls.concat()
        };
        assert_eq!([left("low-1", [9, 1, 1, 1, 1, 1]), left("high-1", [1, 9, 1, 1, 1, 1])], ["bcdef", "bcdef"]);
        fs::remove_dir_all(&root).unwrap();
    }

    /// The objects of a program move to its earlier state, wherever the build before was stopped and however often it failed.
    #[test]
    fn an_earlier_program_gets_the_objects_of_its_own_state() {
        let root = std::env::temp_dir().join(format!("away-{}", std::process::id()));
        let dir = root.join("app-1");
        let objects = |d: &Path| fs::read_to_string(d.join("objects/a.o")).ok();
        let new = || {
            let _ = fs::remove_dir_all(&root);
            fs::create_dir_all(dir.join("objects")).unwrap();
            for (f, t) in [(BELOW, "[{}]"), (BORN, "7"), ("state.json", "{}"), ("objects/a.o", "one")] { fs::write(dir.join(f), t).unwrap(); }
        };
        let away = |call: &str| put_away(&root, &dir, &State { call: call.into(), ..State::default() }, true).unwrap();
        let linked = |text: &str| { finish(&dir, true).unwrap(); let _ = fs::remove_dir_all(dir.join("objects")); fs::create_dir(dir.join("objects")).unwrap(); fs::write(dir.join("objects/a.o"), text).unwrap(); };
        // Two errors of the compiler, then a build that works.
        new();
        for call in ["one", "one", "one"] { away(call); assert_eq!((objects(&dir).as_deref(), entries(&root).len()), (Some("one"), 0), "nothing is taken away before the link"); }
        assert_eq!(fs::read_dir(root.join(FOLDER)).unwrap().count(), 1, "what waited in vain is gone");
        linked("two");
        assert_eq!(entries(&root).iter().map(|e| objects(&e.path)).collect::<Vec<_>>(), [Some("one".into())]);
        away("two");
        linked("three");
        let mut all: Vec<_> = entries(&root).iter().map(|e| (objects(&e.path), fs::read_to_string(e.path.join("look")).unwrap().contains("\"one\""))).collect();
        all.sort();
        assert_eq!(all, [(Some("one".into()), true), (Some("two".into()), false)]);
        // Somebody else has put other objects there.
        new();
        away("one");
        fs::write(dir.join("objects/a.o"), "of another state").unwrap();
        linked("two");
        assert_eq!(entries(&root).len(), 0, "an earlier state with the objects of another one");
        // Somebody holds the folder open, so it cannot move.
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            new();
            away("one");
            let held = fs::File::options().read(true).share_mode(3).custom_flags(0x0200_0000).open(dir.join("objects")).unwrap();
            assert!(fs::rename(dir.join("objects"), root.join("elsewhere")).is_err(), "the folder is not held");
            finish(&dir, true).unwrap();
            drop(held);
            assert_eq!(entries(&root).iter().map(|e| objects(&e.path)).collect::<Vec<_>>(), [Some("one".into())], "second names");
        }
        // Stopped after the folder has moved, and after the state was entered.
        for step in [1, 2] {
            new();
            away("one");
            let p = pending(&dir).unwrap();
            fs::rename(dir.join("objects"), p.make.join("objects")).unwrap();
            if step == 2 { p.enter(&root).unwrap(); }
            linked("two");
            linked("three");
            assert_eq!(entries(&root).iter().map(|e| objects(&e.path)).collect::<Vec<_>>(), [Some("one".into())], "stopped after step {step}");
        }
        fs::remove_dir_all(&root).unwrap();
    }
}
