//! The folder that all projects of this user share.
//!
//! `index/<key>.json` lists what was made from a call with this key: the files and variables it read, and the entry that
//! holds the result. `entry/<id>/` holds the files. Entries appear by renaming a finished folder, so nobody sees half of one.

use super::pack::Size;
use super::squeeze;
use crate::state::{FileId, identify, write_atomic};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::io::{self, Read, Seek, Write};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// Bump when the meaning of a key or an entry changes.
pub const FORMAT: &str = concat!(name!(), " first build 8");
/// Results kept for one call, newest first.
pub const VARIANTS: usize = 8;

/// Something that was made once, and what must be the same to use it again.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Made {
    pub entry: String,
    /// Files it read.
    pub inputs: BTreeMap<String, FileId>,
    /// Variables the source read, with the hash of their values. Values themselves may be secret.
    pub env: BTreeMap<String, Option<String>>,
    /// The folders of the project it was made in; empty for a package from a registry.
    #[serde(default)]
    pub home: String,
    /// The result names those folders in the program itself, so it is good for no other checkout.
    #[serde(default)]
    pub bound: bool,
    /// Which of them; empty: all count.
    #[serde(default)]
    pub named: Vec<String>,
}

impl Made {
    /// May a checkout with these folders use it?
    pub fn is_for(&self, home: &str) -> bool { !self.bound || if self.named.is_empty() { self.home == home } else { self.named.iter().all(|f| home.split('|').any(|h| h == f)) } }
}

/// Every call runs in another folder, so a name that is not whole would mean many stores; then it is the usual place.
pub fn root() -> Option<PathBuf> {
    if let Some(d) = std::env::var_os(var!("COLD_DIR")).map(PathBuf::from).filter(|d| d.is_absolute()) { return Some(d); }
    let base = if cfg!(windows) { std::env::var_os("LOCALAPPDATA").map(PathBuf::from) } else { std::env::home_dir().map(|h| h.join(".cache")) };
    Some(base?.join(crate::name::NAME).join("store"))
}

pub fn hash(parts: &[&str]) -> String {
    let mut h = blake3::Hasher::new();
    for p in parts { h.update(&(p.len() as u64).to_le_bytes()).update(p.as_bytes()); }
    h.finalize().to_hex()[..32].to_owned()
}

fn index(root: &Path, key: &str) -> PathBuf { root.join("index").join(&key[..2]).join(format!("{key}.json")) }

/// What a list names. An entry has the hash as its name; anything else could lead out of the store, where damaged entries are deleted.
fn known(list: &Path) -> Vec<Made> { fs::read(list).ok().map(|b| of_list(&b)).unwrap_or_default() }

fn of_list(text: &[u8]) -> Vec<Made> {
    let mut l: Vec<Made> = serde_json::from_slice(text).unwrap_or_default();
    l.retain(|m| is_id(&m.entry));
    l
}

/// What [`hash`] gives, and the name of nearly everything here.
pub fn is_id(name: &str) -> bool { name.len() == 32 && name.bytes().all(|b| b.is_ascii_hexdigit()) }

/// Has the store made this file or folder? Somebody may have put the store into a folder with files of his own, and those stay whatever they
/// are called: `<id>`, `<id>.lock`, `new-<process>-<number>`, `gone-<process>-<name>`.
pub fn is_mine(name: &std::ffi::OsStr) -> bool {
    let Some(name) = name.to_str() else { return false };
    let numbered = |start: &str| name.strip_prefix(start).and_then(|n| n.split_once('-')).is_some_and(|(process, _)| !process.is_empty() && process.bytes().all(|b| b.is_ascii_digit()));
    is_id(name.split('.').next().unwrap_or_default()) || numbered("new-") || numbered(GONE)
}

/// A result for `key` whose inputs are all as they were. `value` gives the present value of a variable, `file` the place of a file.
pub fn find(root: &Path, key: &str, home: &str, value: &dyn Fn(&str) -> Option<String>, file: &dyn Fn(&str) -> PathBuf) -> Result<Made, String> {
    let list = known(&index(root, key));
    let registry = registry();
    let mut why = super::NOTHING_KEPT.to_owned();
    for made in list {
        if !made.is_for(home) { why = "it names the folder of another checkout".to_owned(); continue; }
        let env = made.env.iter().find(|(k, v)| value(k).map(|v| hash(&[&v])) != **v);
        if let Some((k, _)) = env { why = format!("variable {k} is different"); continue; }
        // Size and time say that a file is the same one only in one and the same place. An archive can give two checkouts the same times. What
        // cargo has unpacked from the registry is never written again, but it can be unpacked again: all packages have the same time, and the
        // registry of a company can hold another version 1.0.0 today. So the file has to be older than the result. Nobody can set the
        // time of a change back, unlike the other two; where the drive does not note it, the file must have been made before.
        let born = fs::metadata(entry(root, &made.entry)).and_then(|m| m.created()).ok();
        let nanos = |t: SystemTime| t.duration_since(SystemTime::UNIX_EPOCH).ok().map(|d| d.as_nanos());
        let older = |f: &Path| ravust_os::change_time(f).or_else(|| nanos(fs::metadata(f).ok()?.created().ok()?)).zip(born.and_then(nanos)).is_some_and(|(f, e)| f < e);
        let other = made.inputs.iter().find(|(p, id)| { let here = file(p); let same = registry.as_ref().is_some_and(|r| here.starts_with(r)) && older(&here); identify(&here, same.then_some(*id)).is_none_or(|now| now.hash != id.hash) });
        if let Some((p, _)) = other { why = format!("{p} is different"); continue; }
        let dir = entry(root, &made.entry);
        if !is_whole(&dir) {
            // Out of the way, or the next result could not take its place.
            let _ = fs::remove_dir_all(&dir);
            why = "the kept files are gone or damaged".to_owned();
            continue;
        }
        mark_used(&dir);
        return Ok(made);
    }
    Err(why)
}

pub fn entry(root: &Path, id: &str) -> PathBuf { root.join("entry").join(id) }

/// A result of the same call from another version of the source, with what is known about that version. The newest one; when there is none,
/// one that belongs to another checkout and passes `foreign`.
pub fn near(root: &Path, key: &str, home: &str, value: &dyn Fn(&str) -> Option<String>, foreign: &dyn Fn(&Made) -> bool) -> Option<Made> {
    let (mine, others): (Vec<Made>, Vec<Made>) = known(&index(root, key)).into_iter().partition(|m| m.is_for(home));
    mine.into_iter().chain(others.into_iter().filter(foreign)).filter(|m| m.env.iter().all(|(k, v)| value(k).map(|v| hash(&[&v])) == *v)).find(|m| { let dir = entry(root, &m.entry); dir.join(FACTS).is_file() && is_whole(&dir) })
}

/// Entries on the list of `key` that are whole, the newest first.
pub fn others(root: &Path, key: &str) -> Vec<String> { known(&index(root, key)).into_iter().map(|m| m.entry).filter(|id| is_whole(&entry(root, id))).collect() }

/// Held while a result is compared with the others of its kind and put beside them. `None`: go on without the store.
pub fn one_at_a_time(root: &Path, key: &str) -> Option<fs::File> {
    let f = super::pack::file(&root.join("make"), &format!("{key}.lock")).ok()?;
    waited_for(&f).then_some(f)
}

/// Waits until nobody else has this lock. Windows takes it from a process that ends in any way, but not from one that hangs, and then all other builds would hang as well.
/// So nobody waits longer than ten minutes: whoever does compiles for itself, which costs time and changes nothing about the result.
pub fn waited_for(f: &fs::File) -> bool {
    let most = std::env::var(var!("TEST_LIMIT")).ok().and_then(|v| v.parse().ok()).map_or(std::time::Duration::from_secs(600), std::time::Duration::from_millis);
    let (begun, mut pause) = (std::time::Instant::now(), std::time::Duration::from_millis(5));
    loop {
        match f.try_lock() { Ok(()) => return true, Err(fs::TryLockError::WouldBlock) => {} Err(fs::TryLockError::Error(_)) => return false }
        if begun.elapsed() >= most { super::goes_on_alone(begun.elapsed().as_secs()); return false; }
        std::thread::sleep(pause);
        pause = (pause * 2).min(std::time::Duration::from_millis(100));
    }
}

/// A new folder that becomes an entry with [`keep`].
pub fn begin(root: &Path) -> io::Result<PathBuf> {
    let time = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos());
    let dir = root.join("entry").join(format!("new-{}-{time:x}", std::process::id()));
    fs::create_dir_all(&dir)?;
    Ok(dir)
}

/// Every file below `dir` with its size.
fn contents(dir: &Path, at: &str, out: &mut Vec<String>) -> io::Result<()> {
    for e in fs::read_dir(dir)? {
        let e = e?;
        let name = format!("{at}{}", e.file_name().to_string_lossy());
        if e.file_type()?.is_dir() { contents(&e.path(), &format!("{name}/"), out)?; } else if !(at.is_empty() && is_half(&e.file_name())) && name != CONTENTS && name != HOW && name != NUMBER && name != FACTS && name != SYMBOLS && name != RECORD { out.push(format!("{} {name}", e.metadata()?.len())); }
    }
    Ok(())
}

const CONTENTS: &str = "contents";

/// How an entry was made, for `ravust doctor`.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct How { pub name: String, pub kind: String, pub rustc: String, pub args: Vec<String>, pub cwd: PathBuf, pub env: Vec<(String, String)>, pub ms: u64 }

/// What the rebuild side knows about a crate of the project (`wrapper.rs`), for a checkout with another version of it.
pub const FACTS: &str = "facts.json";

/// Symbols and lines of a library of the project (`objects::Symbols`), so that nobody has to read it again.
pub const SYMBOLS: &str = "symbols";

/// What the compiler says about the metadata of such a library (`record.rs`): 24 bytes an item, 0.8 MB for the largest crate of a big
/// project. Without it the first edit in a new folder is judged by its text alone.
pub const RECORD: &str = crate::record::FILE;

/// Drawn anew for every entry. The name of an entry comes from its inputs, so one that was made again has the same name and can hold another
/// result: a macro may read the clock. A note about a kept file says with this which one it speaks of.
const NUMBER: &str = "number";
pub fn number(kept: &Path) -> Option<String> { fs::read_to_string(kept.with_file_name(NUMBER)).ok() }

/// Lies beside the list of contents and is not part of the result.
const HOW: &str = "how.json";

pub fn how(dir: &Path) -> Option<How> { serde_json::from_slice(&fs::read(dir.join(HOW)).ok()?).ok() }

/// Names of the files in an entry that target folders share.
const SHARED: &str = "shared";

pub fn note_shared(dir: &Path, names: &[String]) -> io::Result<()> { if names.is_empty() { Ok(()) } else { fs::write(dir.join(SHARED), names.join("\n")) } }

/// How a program was linked from the objects in its entry.
pub const LINK: &str = "link.json";

/// The name that a file has while it is written (`state::write_atomic`). Another build may lay a note into an entry at any time; a moment later
/// the name is gone.
fn is_half(name: &std::ffi::OsStr) -> bool { Path::new(name).extension().and_then(|e| e.to_str()?.strip_prefix("tmp")).is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit())) }

/// Files of an entry that belong to the store and not to the result.
pub fn is_ours(name: &std::ffi::OsStr) -> bool { name == CONTENTS || name == HOW || name == FACTS || name == SYMBOLS || name == RECORD || name == SHARED || name == ZEROS || name == NUMBER || name == LINK || name == "stderr" || is_half(name) }

/// First word of a file that stands for metadata which lies in the library beside it.
const WITHIN: &str = concat!(name!(), "-within ");

/// rustc writes the metadata of a library twice: as a file of its own and into the library. The entry keeps the second, and a line that
/// says where it is: first byte, length, hash.
fn fold(dir: &Path) -> io::Result<()> {
    for e in fs::read_dir(dir)?.filter_map(Result::ok).map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "rmeta")) {
        if fs::metadata(&e)?.len() < super::pack::SMALL { continue; }
        let meta = fs::read(&e)?;
        let Some(at) = place_of(&e.with_extension("rlib"), &meta) else { continue };
        fs::write(&e, format!("{WITHIN}{at} {} {}", meta.len(), blake3::hash(&meta).to_hex()))?;
    }
    Ok(())
}

/// Where the metadata lies in a library.
fn place_of(library: &Path, meta: &[u8]) -> Option<u64> { place_in_list(library, meta).or_else(|| memchr::memmem::find(&fs::read(library).ok()?, meta).map(|n| n as u64)) }

/// The same without reading more than the list of the library's parts, and the part that can be the metadata.
fn place_in_list(library: &Path, meta: &[u8]) -> Option<u64> {
    const HEAD: usize = 60;
    /// rustc lays the metadata into an object file of its own.
    const AROUND: u64 = 1 << 12;
    let mut f = fs::File::open(library).ok()?;
    let mut start = [0; 8];
    f.read_exact(&mut start).ok()?;
    if &start != b"!<arch>\n" { return None; }
    let mut at = start.len() as u64;
    loop {
        let mut head = [0; HEAD];
        f.seek(io::SeekFrom::Start(at)).and_then(|_| f.read_exact(&mut head)).ok()?;
        let size: u64 = std::str::from_utf8(&head[48..58]).ok()?.trim_end().parse().ok()?;
        let inside = at + HEAD as u64;
        if size >= meta.len() as u64 && size - meta.len() as u64 <= AROUND {
            let mut part = vec![0; usize::try_from(size).ok()?];
            f.read_exact(&mut part).ok()?;
            if let Some(n) = memchr::memmem::find(&part, meta) { return Some(inside + n as u64); }
        }
        at = inside + size + size % 2;
    }
}

/// Debug information of a macro or a build script (`x.pdb` beside `x.dll` or `x.exe`). Only a debugger or the backtrace of a build script
/// that fails reads it. What a script itself has written lies deeper and stays.
fn leave_out(dir: &Path) -> io::Result<()> {
    for p in fs::read_dir(dir)?.filter_map(Result::ok).map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "pdb")) {
        if p.with_extension("dll").is_file() || p.with_extension("exe").is_file() { fs::remove_file(p)?; }
    }
    Ok(())
}

/// Hash of the metadata that stands for `file` in an entry, when it is written there.
pub fn hash_within(file: &Path) -> Option<String> {
    if fs::metadata(file).ok()?.len() >= 200 { return None; }
    let data = fs::read(file).ok()?;
    Some(std::str::from_utf8(data.strip_prefix(WITHIN.as_bytes())?).ok()?.rsplit(' ').next()?.to_owned())
}

/// A file of an entry as rustc has made it.
pub fn read(file: &Path) -> io::Result<Vec<u8>> {
    read_kept(file).inspect_err(|e| {
        // The next one who asks finds the entry incomplete and makes it anew.
        if e.kind() == io::ErrorKind::InvalidData && let Some(dir) = file.parent() { let _ = fs::remove_file(dir.join(CONTENTS)); }
    })
}

/// Size before it was packed, when it is (`squeeze.rs`).
pub fn packed(file: &Path) -> Option<u64> {
    if file.extension().is_none_or(|e| e != "rlib" && e != "o") { return None; }
    let mut start = [0; squeeze::START];
    fs::File::open(file).ok()?.read_exact(&mut start).ok()?;
    squeeze::size(&start)
}

fn read_kept(file: &Path) -> io::Result<Vec<u8>> {
    let data = fs::read(file)?;
    if squeeze::size(&data).is_some() { return squeeze::unpack(&data); }
    let Some(line) = data.strip_prefix(WITHIN.as_bytes()).filter(|_| data.len() < 200) else { return Ok(data) };
    let bad = || io::Error::new(io::ErrorKind::InvalidData, "the metadata is not where it should be");
    let line = std::str::from_utf8(line).map_err(|_| bad())?;
    let [at, size, hash] = line.split(' ').collect::<Vec<_>>()[..] else { return Err(bad()) };
    let (at, size): (u64, usize) = (at.parse().map_err(|_| bad())?, size.parse().map_err(|_| bad())?);
    if packed(&file.with_extension("rlib")).is_some() {
        let (from, all) = squeeze::metadata(&fs::read(file.with_extension("rlib"))?)?;
        let start = at.checked_sub(from).and_then(|n| usize::try_from(n).ok()).ok_or_else(bad)?;
        let meta = start.checked_add(size).and_then(|end| all.get(start..end)).ok_or_else(bad)?;
        return if blake3::hash(meta).to_hex().as_str() == hash { Ok(meta.to_vec()) } else { Err(bad()) };
    }
    let mut library = fs::File::open(file.with_extension("rlib"))?;
    if library.metadata()?.len() < at.saturating_add(size as u64) { return Err(bad()); }
    library.seek(io::SeekFrom::Start(at))?;
    let mut meta = vec![0; size];
    library.read_exact(&mut meta)?;
    if blake3::hash(&meta).to_hex().as_str() == hash { Ok(meta) } else { Err(bad()) }
}

/// Writes down what an entry holds, so that a missing or shortened file is noticed.
pub fn seal(dir: &Path) -> io::Result<()> {
    fold(dir)?;
    leave_out(dir)?;
    let time = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map_or(0, |d| d.as_nanos());
    fs::write(dir.join(NUMBER), &hash(&[&time.to_string(), &std::process::id().to_string(), &dir.to_string_lossy()])[..16])?;
    let mut l = Vec::new();
    contents(dir, "", &mut l)?;
    // A script can write files that are meant to end so.
    let zeros: Vec<String> = l.iter().filter_map(|l| l.split_once(' ')).filter(|(_, n)| ends_in_nothing(&dir.join(n))).map(|(_, n)| zeros_of(dir, n)).collect();
    if !zeros.is_empty() { fs::write(dir.join(ZEROS), zeros.join("\n"))?; l.push(format!("{} {ZEROS}", zeros.join("\n").len())); }
    l.sort();
    fs::write(dir.join(CONTENTS), l.join("\n"))
}

/// Files that say something about an entry. They are written again later, which would undo their compression.
pub fn is_note(name: &std::ffi::OsStr) -> bool { name == CONTENTS || name == FACTS || name == SYMBOLS || name == RECORD }

/// Takes the list of contents away: the next one who looks finds the entry incomplete.
pub fn spoil(dir: &Path) -> bool { fs::remove_file(dir.join(CONTENTS)).is_ok() }

/// Is this a finished entry?
pub fn is_sealed(dir: &Path) -> bool { dir.join(CONTENTS).is_file() }

/// The time of the last use, to the hour.
pub fn mark_used(dir: &Path) {
    let file = dir.join(CONTENTS);
    if stale(&file, 1) && let Ok(f) = fs::File::options().write(true).open(&file) { let _ = f.set_modified(SystemTime::now()); }
}

fn stale(file: &Path, hours: u64) -> bool { fs::metadata(file).and_then(|m| m.modified()).is_ok_and(|t| t.elapsed().is_ok_and(|a| a.as_secs() > hours * 3600)) }

/// Bytes the store may take on the disk when nothing else is said.
const BUDGET: u64 = 20 << 30;

/// Room that is left to others on the drive.
const FREE: u64 = 2 << 30;

/// Is the drive nearly full? Then nothing new is kept, and what is there is used as before. `RAVUST_COLD_FREE_GB` sets another number.
pub fn is_full(root: &Path) -> bool {
    let keep = std::env::var(var!("COLD_FREE_GB")).ok().and_then(|v| v.parse::<u64>().ok()).map_or(FREE, |n| n.saturating_mul(1 << 30));
    let there = root.ancestors().find(|p| p.is_dir()).unwrap_or(root);
    ravust_os::free_space(there).is_some_and(|free| free < keep)
}

/// Did the compiler, or Microsoft's linker, stop because the drive was full?
pub fn was_full(said: &str) -> bool { ["os error 112", "os error 39", "os error 28", "LNK1180", "no space left on device", "not enough space on the disk"].iter().any(|w| said.contains(w)) }

/// Bytes the store may take: `RAVUST_COLD_GB`, else what `ravust limit` has noted in the store.
pub fn budget() -> u64 { root().map_or(BUDGET, |r| limit(&r).0) }

/// The limit and who has set it.
pub fn limit(root: &Path) -> (u64, &'static str) {
    if let Some(n) = std::env::var(var!("COLD_GB")).ok().and_then(|v| v.parse::<u64>().ok()) { return (n.saturating_mul(1 << 30), "environment"); }
    match fs::read_to_string(root.join(LIMIT)).ok().and_then(|t| t.trim().parse().ok()) { Some(n) => (n, "setting"), None => (BUDGET, "default") }
}

const LIMIT: &str = "limit";
/// Cargo's files that `setup --here` has changed, one a line.
const SETUPS: &str = "setups";

pub fn setups(root: &Path) -> Vec<PathBuf> { fs::read_to_string(root.join(SETUPS)).unwrap_or_default().lines().map(PathBuf::from).collect() }

pub fn note_setup(root: &Path, file: &Path) -> io::Result<()> {
    let mut l = setups(root);
    if l.iter().any(|f| f == file) { return Ok(()); }
    l.push(file.to_owned());
    fs::create_dir_all(root)?;
    write_atomic(&root.join(SETUPS), l.iter().map(|f| f.to_string_lossy()).collect::<Vec<_>>().join("\n").as_bytes())
}

/// Deletes the store, and nothing else that may lie in the same folder.
pub fn delete_all(root: &Path) -> io::Result<()> {
    let working = super::pack::stop(root);
    let _alone = alone(root);
    let gone = |r: io::Result<()>| match r { Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e), _ => Ok(()) };
    for d in ["index", "entry", "make", "never", "later", "share", "settings", "once", crate::ahead::EDITED, super::users::LIST, THAWED] { empty(&root.join(d), 2)?; }
    drop((_alone, working));
    for f in ["busy", "computer", "new", "shrink", "tidied", "place", "rests", "packed.json", LIMIT, SETUPS] { gone(fs::remove_file(root.join(f)))?; }
    let _ = fs::remove_dir(root);
    if root.ends_with(Path::new(crate::name::NAME).join("store")) && let Some(d) = root.parent() { let _ = fs::remove_dir(d); }
    Ok(())
}

/// Locks, marks, copies of this program and arguments of the linker, in the folder for temporary files.
pub fn delete_temporary(root: &Path) {
    // When somebody has deleted the store by hand, the work on it ends by itself, and its program goes only then.
    let _ = super::pack::ended(root);
    // Work that has let go of its lock takes a moment to end, and Windows deletes no program that runs. The work of another store goes on.
    for i in 0..30 {
        if i > 0 { std::thread::sleep(std::time::Duration::from_millis(100)); }
        let mut runs = false;
        for e in fs::read_dir(std::env::temp_dir()).into_iter().flatten().filter_map(Result::ok) {
            let n = e.file_name();
            let n = n.to_string_lossy();
            if [concat!(name!(), "-worker-"), concat!(name!(), "-next-"), concat!(name!(), "-link-"), super::pack::TOOL].iter().any(|p| n.starts_with(p)) && fs::remove_file(e.path()).is_err() { runs |= n.starts_with(super::pack::TOOL); }
        }
        if !runs { return; }
    }
}

pub fn set_limit(root: &Path, bytes: u64) -> io::Result<()> { fs::create_dir_all(root)?; write_atomic(&root.join(LIMIT), bytes.to_string().as_bytes()) }

/// After something new was kept: the store goes back below its limit when the build is over (`pack.rs`). Once a day the build does
/// it itself, in case the other way does not work on this machine. That takes seconds in a large store, and all calls of a build come here: one does it, and
/// nobody waits for that one.
pub fn tidy(root: &Path) {
    let stamp = root.join("tidied");
    let is_due = || !stamp.is_file() || stale(&stamp, 24);
    // Asked again with the lock: another call may have done it since.
    if is_due() && let Some(_alone) = alone_now(root) && is_due() && crate::state::mark(&stamp).is_ok() { clean_alone(root, &What::Limit(budget()), false); }
    super::pack::start(root);
}

/// Bytes on the disk of all entries with the time of their last use, oldest first.
pub fn entries(root: &Path) -> Vec<(SystemTime, u64, PathBuf)> { sized(root).into_iter().map(|(t, s, p)| (t, s.disk, p)).collect() }

/// The same with both sizes.
pub fn sized(root: &Path) -> Vec<(SystemTime, Size, PathBuf)> {
    let known = super::pack::sizes(root);
    let mut l: Vec<_> = fs::read_dir(root.join("entry")).into_iter().flatten().filter_map(Result::ok).map(|e| e.path()).filter(|p| p.is_dir()).map(|p| {
        let used = fs::metadata(p.join(CONTENTS)).or_else(|_| fs::metadata(&p)).and_then(|m| m.modified()).unwrap_or(SystemTime::UNIX_EPOCH);
        let size = p.file_name().and_then(|n| known.get(n.to_str()?)).copied().unwrap_or_else(|| {
            let bytes = fs::read_to_string(p.join(CONTENTS)).unwrap_or_default().lines().filter_map(|l| l.split(' ').next()?.parse::<u64>().ok()).sum();
            Size { bytes, disk: bytes, tight: false }
        });
        (used, size, p)
    }).collect();
    l.sort_by(|a, b| (a.0, &a.2).cmp(&(b.0, &b.2)));
    l
}

/// Files a build script made. Code can name them in the store at run time (`env!("OUT_DIR")`), and nobody notes such a use.
pub fn is_in_use(used: SystemTime, dir: &Path) -> bool { dir.join("stdout").is_file() && used.elapsed().is_ok_and(|a| a.as_secs() < 60 * 24 * 3600) }

/// The same when the store is over its limit. Then only the files of a target folder that is still there stay. A variable with another value in
/// every window gives another run of every script, and in 60 days that would be many times the limit.
fn is_needed(used: SystemTime, dir: &Path, users: &std::collections::BTreeSet<String>) -> bool {
    is_in_use(used, dir) && dir.file_name().is_some_and(|n| users.contains(&*n.to_string_lossy()))
}

/// One at a time, or two builds would each take away as much as is too much.
fn alone(root: &Path) -> Option<fs::File> {
    let f = super::pack::file(root, "shrink").ok()?;
    f.lock().ok()?;
    Some(f)
}

/// The same without waiting. `None`: somebody else is at it.
fn alone_now(root: &Path) -> Option<fs::File> {
    let f = super::pack::file(root, "shrink").ok()?;
    f.try_lock().ok()?;
    Some(f)
}

/// The remains of builds and of deletions that were interrupted.
fn sweep(root: &Path) {
    for dir in ["make", "entry"] {
        for e in fs::read_dir(root.join(dir)).into_iter().flatten().filter_map(Result::ok).filter(|e| is_mine(&e.file_name())) {
            let (name, path) = (e.file_name().to_string_lossy().into_owned(), e.path());
            // A folder without a list of contents is one whose script runs at this moment, or was stopped.
            let rest = dir == "make" || name.starts_with("new-") || !is_sealed(&path);
            if name.starts_with(GONE) || rest && stale(&path, 24) { let _ = fs::remove_dir_all(&path).or_else(|_| fs::remove_file(&path)); }
        }
    }
}

const GONE: &str = "gone-";

/// Takes an entry away. It gets another name first, so whoever is using it finds either all files or none, also when the
/// computer stops in the middle. If a file of it is open the entry stays.
fn delete(root: &Path, dir: &Path) -> bool {
    let Some(name) = dir.file_name() else { return false };
    let gone = root.join("entry").join(format!("{GONE}{}-{}", std::process::id(), name.to_string_lossy()));
    if fs::rename(dir, &gone).is_err() { return false; }
    let _ = fs::remove_dir_all(gone);
    true
}

/// Deletes what was not used for the longest time until the store is a fifth below its budget.
pub fn shrink(root: &Path, budget: u64) { clean(root, &What::Limit(budget), false); }

/// What `clean` takes away.
pub enum What { Limit(u64), Older(std::time::Duration), All }

/// Number and size of the entries that `clean` has deleted, or would delete, and of what is left.
#[derive(Debug, Default, Serialize)]
pub struct Cleaned { pub deleted: usize, pub deleted_bytes_on_disk: u64, pub left: usize, pub left_bytes_on_disk: u64, pub in_use: usize }

pub fn clean(root: &Path, what: &What, only_say: bool) -> Cleaned {
    if !root.is_dir() { return Cleaned::default(); }
    let _alone = alone(root);
    clean_alone(root, what, only_say)
}

/// The caller holds [`alone`].
fn clean_alone(root: &Path, what: &What, only_say: bool) -> Cleaned {
    let mut c = Cleaned::default();
    if !only_say { sweep(root); }
    // What has no list of contents yet belongs to a build that is running.
    let all: Vec<_> = entries(root).into_iter().filter(|e| is_sealed(&e.2)).collect();
    (c.left, c.left_bytes_on_disk) = (all.len(), all.iter().map(|e| e.1).sum());
    // A build that is running reads the files of its scripts out of the store.
    let building = matches!(what, What::All) && !only_say && super::pack::is_building(root);
    let over = matches!(what, What::Limit(budget) if c.left_bytes_on_disk > *budget);
    let users = if over { super::users::all(root).into_values().flatten().collect() } else { std::collections::BTreeSet::new() };
    for (used, bytes, dir) in all {
        let goes = match what {
            What::Limit(budget) => over && c.left_bytes_on_disk > budget / 5 * 4,
            What::Older(age) => used.elapsed().is_ok_and(|a| a >= *age),
            What::All => true,
        };
        if !goes { break; }
        let stays = match what { What::Limit(_) => is_needed(used, &dir, &users), What::Older(_) => is_in_use(used, &dir), What::All => building && is_in_use(used, &dir) };
        if stays || !only_say && !delete(root, &dir) { c.in_use += 1; continue; }
        c.deleted += 1;
        c.deleted_bytes_on_disk += bytes;
        c.left -= 1;
        c.left_bytes_on_disk -= bytes;
    }
    if matches!(what, What::All) && !only_say { for d in ["index", "never", "later"] { let _ = empty(&root.join(d), 2); } if !building { crate::once::clear(root); let _ = fs::remove_dir_all(root.join(crate::ahead::EDITED)); } }
    c
}

/// Deletes what the store has written into one of its folders, and the folder when nothing else is in it. Goes on after an error and tells it.
fn empty(dir: &Path, deep: u32) -> io::Result<()> {
    let mut all = Ok(());
    for e in fs::read_dir(dir).into_iter().flatten().filter_map(Result::ok) {
        let (path, name) = (e.path(), e.file_name());
        let done = match (e.file_type()?.is_dir(), is_mine(&name)) {
            (true, true) => fs::remove_dir_all(path),
            (true, false) if deep > 0 => empty(&path, deep - 1),
            (false, true) => fs::remove_file(path),
            (false, false) if name == "tidied" => fs::remove_file(path),
            _ => Ok(()),
        };
        if done.as_ref().is_err_and(|e| e.kind() != io::ErrorKind::NotFound) { all = done; }
    }
    let _ = fs::remove_dir(dir);
    all
}

/// Deletes what no folder on this machine uses any more and nobody has asked for in a month, also when there is room: the results of
/// a project that was deleted. In that month a new checkout still finds them.
pub fn drop_unused(root: &Path) {
    let users = super::users::all(root);
    let _alone = alone(root);
    for (used, _, dir) in entries(root) {
        let named = dir.file_name().is_some_and(|n| users.values().any(|u| u.contains(&*n.to_string_lossy())));
        if is_sealed(&dir) && stale(&dir.join(CONTENTS), MONTH) && !named && !is_in_use(used, &dir) { delete(root, &dir); }
    }
    // Notes that a script cannot be shared: it may have been changed, or the machine.
    for f in fs::read_dir(root.join("never")).into_iter().flatten().filter_map(Result::ok).filter(|e| is_mine(&e.file_name())).map(|e| e.path()) { if stale(&f, MONTH) { let _ = fs::remove_file(f); } }
}

/// In hours.
const MONTH: u64 = 30 * 24;

/// Deletes entries that no call leads to any more, because newer results have taken their place on its list.
pub fn drop_unnamed(root: &Path) {
    let mut named = std::collections::BTreeSet::new();
    for file in fs::read_dir(root.join("index")).into_iter().flatten().filter_map(Result::ok).flat_map(|d| fs::read_dir(d.path()).into_iter().flatten().filter_map(Result::ok)).filter(|f| is_mine(&f.file_name())) {
        // A list that cannot be read now may be read a moment later.
        let Ok(data) = fs::read(file.path()) else { return };
        let list: Vec<String> = of_list(&data).into_iter().map(|m| m.entry).collect();
        if stale(&file.path(), 1) && !list.iter().any(|id| entry(root, id).is_dir()) { let _ = fs::remove_file(file.path()); }
        named.extend(list);
    }
    let _alone = alone(root);
    for (used, _, dir) in entries(root) {
        // An entry comes first and its line on the list a moment later.
        let young = !stale(&dir.join(CONTENTS), 1);
        if !young && !is_in_use(used, &dir) && dir.file_name().is_some_and(|n| !named.contains(&*n.to_string_lossy())) { delete(root, &dir); }
    }
}

/// Files of an entry that end in zeros and are right all the same, with the hash of their content.
const ZEROS: &str = "zeros";
fn zeros_of(dir: &Path, name: &str) -> String { format!("{} {name}", crate::state::hash_file(&dir.join(name)).unwrap_or_default()) }

/// Was the power cut before the file had reached the drive? Windows notes the size of a file at once and writes its content later, and what
/// was not written is read as zeros up to the end. Nothing that compilers write ends so: the last section of a program is filled up to 512
/// bytes. What ended so when it was kept stands in [`ZEROS`].
fn ends_in_nothing(file: &Path) -> bool {
    const LAST: usize = 1024;
    let last = || {
        let mut f = fs::File::open(file)?;
        let len = f.metadata()?.len();
        let mut end = vec![0; usize::try_from(len).unwrap_or(LAST).min(LAST)];
        f.seek(io::SeekFrom::Start(len - end.len() as u64))?;
        f.read_exact(&mut end)?;
        Ok::<_, io::Error>(end)
    };
    last().is_ok_and(|end| !end.is_empty() && end.iter().all(|b| *b == 0))
}

pub fn is_whole(dir: &Path) -> bool {
    let mut l = Vec::new();
    // Libraries that target folders share: whoever writes into one leaves another time.
    let shared = fs::read_to_string(dir.join(SHARED)).unwrap_or_default();
    if contents(dir, "", &mut l).is_err() || !shared.lines().all(|f| is_untouched(&dir.join(f))) { return false; }
    let zeros = fs::read_to_string(dir.join(ZEROS)).unwrap_or_default();
    if l.iter().filter_map(|l| l.split_once(' ')).any(|(_, name)| ends_in_nothing(&dir.join(name)) && !zeros.lines().any(|z| z == zeros_of(dir, name))) { return false; }
    l.sort();
    let Ok(text) = fs::read_to_string(dir.join(CONTENTS)) else { return false };
    if text == l.join("\n") { return true; }
    // A packed file stands in the list with the size it had.
    for line in &mut l { if let Some((_, name)) = line.split_once(' ') && let Some(n) = packed(&dir.join(name)) { *line = format!("{n} {name}"); } }
    l.sort();
    text == l.join("\n")
}

/// Names of the files that target folders have as links.
pub fn shared(dir: &Path) -> Vec<String> { fs::read_to_string(dir.join(SHARED)).unwrap_or_default().lines().map(str::to_owned).collect() }

/// Puts other bytes in the place of a file of an entry, in one step. `lasting`: with the time that all shared files have.
pub fn replace(root: &Path, file: &Path, data: &[u8], lasting: bool) -> io::Result<()> {
    // Not in the entry's folder, where a file more is one too many.
    fs::create_dir_all(root.join("make"))?;
    let new = root.join("make").join(format!("new-{}-{}", std::process::id(), hash(&[&file.to_string_lossy()])));
    let write = || {
        let mut f = fs::File::create(&new)?;
        f.write_all(data)?;
        if lasting { f.set_modified(SystemTime::UNIX_EPOCH + crate::state::SHARED)?; }
        drop(f);
        fs::rename(&new, file)
    };
    write().inspect_err(|_| { let _ = fs::remove_file(&new); })
}

/// Folder of notes about entries whose files are no longer packed.
pub const THAWED: &str = "thawed";

/// Unpacks a library that target folders share, for good: the next one gets a link again.
fn thaw(file: &Path) -> io::Result<()> {
    let (Some(id), Some(root)) = (file.parent().and_then(Path::file_name), file.ancestors().nth(3)) else { return Err(io::ErrorKind::NotFound.into()) };
    replace(root, file, &read(file)?, true)?;
    fs::create_dir_all(root.join(THAWED)).and_then(|()| fs::write(root.join(THAWED).join(id), b""))
}

pub fn write_how(dir: &Path, how: &How) -> io::Result<()> { fs::write(dir.join(HOW), serde_json::to_vec(how)?) }

/// What the list of `key` says about one entry.
pub fn made(root: &Path, key: &str, entry: &str) -> Option<Made> { known(&index(root, key)).into_iter().find(|m| m.entry == entry) }

/// Files `made` under `key`. The entry must be there already.
pub fn keep(root: &Path, key: &str, made: Made) -> io::Result<()> {
    let file = index(root, key);
    if let Some(d) = file.parent() { fs::create_dir_all(d)?; }
    let mut list = known(&file);
    list.retain(|m| m.entry != made.entry && (m.inputs.iter().map(|(p, i)| (p, &i.hash)).ne(made.inputs.iter().map(|(p, i)| (p, &i.hash))) || m.env != made.env || m.bound && m.home != made.home));
    list.insert(0, made);
    list.truncate(VARIANTS);
    write_atomic(&file, &serde_json::to_vec(&list)?)
}

/// For tests: stands still here for the file that `RAVUST_TEST_WAIT` names (`<place>/<file name>|<folder>`), until `<folder>/go` is there.
#[cfg(debug_assertions)]
pub fn wait_for_test(place: &str, file: &Path) {
    let Some(w) = std::env::var(var!("TEST_WAIT")).ok() else { return };
    let Some((what, dir)) = w.split_once('|') else { return };
    if !file.file_name().is_some_and(|n| what.strip_prefix(place).and_then(|w| w.strip_prefix('/')).is_some_and(|w| n.to_string_lossy() == w)) || Path::new(dir).join("go").exists() { return; }
    let _ = fs::write(Path::new(dir).join("here"), b"");
    let begun = std::time::Instant::now();
    while !Path::new(dir).join("go").exists() && begun.elapsed().as_secs() < 60 { std::thread::sleep(std::time::Duration::from_millis(5)); }
}
#[cfg(not(debug_assertions))]
pub fn wait_for_test(_: &str, _: &Path) {}

/// Gives a target folder the library `from` under a second name for the same file, so it takes no time and no space. Cargo compares
/// the newest file of a crate with those of the crates below, and that is the metadata beside this one, which is a copy with a time of
/// its own. The library itself gets one time for ever. If somebody writes into it, the time changes, and the store notices.
pub fn share(from: &Path, to: &Path) -> io::Result<()> {
    if std::env::var_os(var!("COLD_COPY")).is_some() { return copy(from, to); }
    if packed(from).is_some() && thaw(from).is_err() { return copy(from, to); }
    wait_for_test("share", from);
    // Without the right to write: a linker in the folder that this file came from would find it taken.
    if !is_untouched(from) { crate::state::set_time(from, SystemTime::UNIX_EPOCH + crate::state::SHARED)?; }
    absent(to)?;
    // Another drive, or a file system without links.
    fs::hard_link(from, to).or_else(|_| copy(from, to))?;
    // The work beside the build may have packed the file since it was looked at.
    unpacked(from, to)
}

/// Looks at what a target folder has got. A packed file there is one that nobody can read.
fn unpacked(from: &Path, to: &Path) -> io::Result<()> {
    if packed(to).is_none() { return Ok(()); }
    let data = read(from);
    absent(to)?;
    data.and_then(|d| fs::write(to, d))
}

fn is_untouched(file: &Path) -> bool { fs::metadata(file).and_then(|m| m.modified()).is_ok_and(|t| t == SystemTime::UNIX_EPOCH + crate::state::SHARED) }

/// A second name for a file of the store that cargo does not know and nobody writes into.
pub fn link(from: &Path, to: &Path) -> io::Result<()> {
    absent(to)?;
    fs::hard_link(from, to).or_else(|_| fs::copy(from, to).map(|_| ()))
}

pub fn absent(file: &Path) -> io::Result<()> { match fs::remove_file(file) { Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e), _ => Ok(()) } }

/// Copies a file and gives it the time of now, as if it had just been made.
pub fn copy(from: &Path, to: &Path) -> io::Result<()> {
    // Never write into a file that is there: the store may know it under another name.
    absent(to)?;
    let made = if from.extension().is_some_and(|e| e == "rmeta") || packed(from).is_some() { read(from).and_then(|d| fs::write(to, d)) } else { wait_for_test("copy", from); fs::copy(from, to).map(|_| ()) };
    // Not half a file, and a copy may be one that nobody may write into.
    made.and_then(|()| unpacked(from, to)).and_then(|()| crate::state::touch(to)).inspect_err(|_| { let _ = fs::remove_file(to); })
}

/// The same for metadata. Returns the hash of its content.
pub fn copy_metadata(from: &Path, to: &Path) -> io::Result<String> {
    absent(to)?;
    let data = read(from)?;
    fs::write(to, &data).and_then(|()| crate::state::touch(to)).inspect_err(|_| { let _ = fs::remove_file(to); })?;
    // `read` has compared the content with this one.
    Ok(hash_within(from).unwrap_or_else(|| blake3::hash(&data).to_hex().to_string()))
}

pub fn copy_tree(from: &Path, to: &Path) -> io::Result<()> {
    fs::create_dir_all(to)?;
    for e in fs::read_dir(from)? {
        let e = e?;
        let there = to.join(e.file_name());
        if e.file_type()?.is_dir() { copy_tree(&e.path(), &there)?; } else { copy(&e.path(), &there)?; }
    }
    Ok(())
}

/// Tells compilers apart without starting them: the name of rustc's main library contains a hash of its own. Two compilers that somebody has
/// built at home can have the same name and size, so the time counts too.
pub fn compiler(rustc: &Path) -> Option<String> {
    let dir = rustc.parent().filter(|d| d.is_absolute())?;
    let mut parts: Vec<String> = fs::read_dir(dir).ok()?.filter_map(Result::ok).filter_map(|e| {
        let name = e.file_name().into_string().ok()?;
        (name.starts_with("rustc_driver") && !name.ends_with(".pdb") || name.starts_with("rustc.") || name == "rustc").then(|| format!("{name} {:?}", crate::state::stamp(&e.path())))
    }).collect();
    // On other systems the library lies beside the folder of the programs.
    parts.extend(fs::read_dir(dir.join("../lib")).into_iter().flatten().filter_map(Result::ok).filter_map(|e| e.file_name().into_string().ok()).filter(|n| n.starts_with("librustc_driver")));
    parts.sort();
    parts.iter().any(|p| p.contains("rustc_driver")).then(|| parts.join("\n"))
}

/// The C compiler and linker that build scripts and rustc find on their own, and tools that build scripts start by name.
///
/// Looking through the whole search path takes 20 ms, and a build asks for every macro and build script. One cargo run gets one answer.
pub fn tools() -> String {
    let run = std::env::var("CARGO_MAKEFLAGS").ok().filter(|m| m.contains("jobserver"));
    // `shrink` throws old files in this folder away.
    let file = run.and_then(|r| Some(root()?.join("make").join(format!("{}.tools", hash(&[&r, &std::env::var("PATH").unwrap_or_default()])))));
    if let Some(t) = file.as_ref().and_then(|f| fs::read_to_string(f).ok()) { return t; }
    let found = look_for_tools();
    if let Some(f) = file { let _ = f.parent().map(fs::create_dir_all).transpose().and_then(|_| write_atomic(&f, found.as_bytes())); }
    found
}

fn look_for_tools() -> String {
    let mut all = Vec::new();
    if cfg!(windows) { all.extend(["cl.exe", "link.exe"].iter().filter_map(|t| find_msvc_tools::find_tool("x86_64", t)).map(|t| t.path().to_owned())); }
    let path = std::env::var_os("PATH").unwrap_or_default();
    let dirs: Vec<PathBuf> = std::env::split_paths(&path).collect();
    for t in ["cc", "gcc", "clang", "clang-cl", "cmake", "nasm", "ninja", "perl", "python", "python3", "pkg-config", "protoc", "bash"] {
        let name = if cfg!(windows) { format!("{t}.exe") } else { t.to_owned() };
        all.extend(dirs.iter().map(|d| d.join(&name)).find(|f| f.is_file()));
    }
    all.iter().map(|f| format!("{} {:?}\n", f.display(), crate::state::stamp(f))).collect()
}

/// Is this below the installed C compiler? Which one that is belongs to the key.
pub fn is_toolchain(path: &Path) -> bool {
    cfg!(windows) && find_msvc_tools::find_tool("x86_64", "cl.exe").is_some_and(|t| t.path().ancestors().find(|a| a.parent().and_then(Path::file_name).is_some_and(|n| n == "MSVC")).is_some_and(|v| path.starts_with(v)))
}

/// Is this below cargo's folder of unpacked packages, or below one that `RAVUST_COLD_PACKAGES` names (a vendor folder)?
pub fn is_package(path: &Path) -> bool {
    if std::env::var_os(var!("COLD_PACKAGES")).is_some_and(|l| std::env::split_paths(&l).any(|d| !d.as_os_str().is_empty() && path.starts_with(d))) { return true; }
    registry().is_some_and(|r| path.starts_with(r))
}

/// Did cargo unpack it from a registry?
pub fn is_unpacked(path: &Path) -> bool { registry().is_some_and(|r| path.starts_with(r)) }

/// Cargo's folder of unpacked packages.
pub fn registry() -> Option<PathBuf> { std::env::var_os("CARGO_HOME").map(PathBuf::from).or_else(|| std::env::home_dir().map(|h| h.join(".cargo"))).map(|h| h.join("registry").join("src")) }

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]
    use super::*;

    #[test]
    #[ignore = "only for measuring"]
    fn how_long_tools_take() {
        for _ in 0..3 { let t = std::time::Instant::now(); let n = look_for_tools().len(); println!("tools {} ms, {n}", t.elapsed().as_millis()); }
        let t = std::time::Instant::now(); let _ = find_msvc_tools::find_tool("x86_64", "cl.exe"); println!("find {} ms", t.elapsed().as_millis());
        let t = std::time::Instant::now(); println!("{}", compiler(Path::new(&std::env::var("RUSTC_PATH").unwrap())).unwrap().len()); println!("compiler {} us", t.elapsed().as_micros());
    }

    /// The same name and size, made at another time.
    #[test]
    fn two_compilers() {
        let root = std::env::temp_dir().join(format!("store-compilers-{}", std::process::id()));
        fs::create_dir_all(&root).unwrap();
        for f in ["rustc.exe", "rustc_driver-0123456789abcdef.dll"] { fs::write(root.join(f), b"one").unwrap(); }
        let one = compiler(&root.join("rustc.exe")).unwrap();
        assert!(one == compiler(&root.join("rustc.exe")).unwrap());
        fs::write(root.join("rustc_driver-0123456789abcdef.dll"), b"two").unwrap();
        fs::File::options().write(true).open(root.join("rustc_driver-0123456789abcdef.dll")).unwrap().set_modified(SystemTime::now() + std::time::Duration::from_secs(5)).unwrap();
        assert!(one != compiler(&root.join("rustc.exe")).unwrap());
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn metadata_is_kept_once() {
        let root = std::env::temp_dir().join(format!("store-once-{}", std::process::id()));
        fs::create_dir_all(&root).unwrap();
        let meta: Vec<u8> = (0..20_000u32).flat_map(u32::to_le_bytes).collect();
        let (file, library, out) = (root.join("libx.rmeta"), root.join("libx.rlib"), root.join("out.rmeta"));
        fs::write(&file, &meta).unwrap();
        fs::write(&library, [b"before".as_slice(), &meta, b"after"].concat()).unwrap();
        // Metadata without a library stays as it is.
        fs::write(root.join("liby.rmeta"), &meta).unwrap();
        seal(&root).unwrap();
        assert!(fs::metadata(&file).unwrap().len() < 200 && is_whole(&root));
        copy(&file, &out).unwrap();
        assert!(fs::read(&out).unwrap() == meta && read(&root.join("liby.rmeta")).unwrap() == meta);
        // Never something else in its place, and no file that looks finished.
        let mut other = fs::read(&library).unwrap();
        other[5000] ^= 1;
        fs::write(&library, other).unwrap();
        assert!(copy(&file, &out).is_err() && !out.exists());
        fs::write(&library, b"short").unwrap();
        assert!(copy(&file, &out).is_err() && !out.exists());
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn the_longest_unused_goes_first() {
        let root = std::env::temp_dir().join(format!("store-{}", std::process::id()));
        for (name, days) in [("old", 9), ("new", 1), ("middle", 5)] {
            let dir = entry(&root, name);
            fs::create_dir_all(&dir).unwrap();
            // Not zeros: a file that ends in them gets a note of its own, which counts too.
            fs::write(dir.join("lib"), vec![1; 1000]).unwrap();
            seal(&dir).unwrap();
            fs::File::options().write(true).open(dir.join(CONTENTS)).unwrap().set_modified(SystemTime::now() - std::time::Duration::from_secs(days * 86400)).unwrap();
        }
        let left = || { let mut l: Vec<_> = entries(&root).iter().map(|e| e.2.file_name().unwrap().to_string_lossy().into_owned()).collect(); l.sort(); l };
        shrink(&root, 5000);
        assert_eq!(left(), ["middle", "new", "old"], "there is room");
        shrink(&root, 2600);
        assert_eq!(left(), ["middle", "new"]);
        mark_used(&entry(&root, "middle"));
        shrink(&root, 1300);
        assert_eq!(left(), ["middle"], "it was used today");
        fs::remove_dir_all(&root).unwrap();
    }
}
