//! What the tool remembers about one compiled crate. Everything lies in `<target>/<profile>/.ravust/<crate>-<hash>/`,
//! so `cargo clean` removes it together with the build output it describes.

use crate::interface::Facts;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

/// Bump when the format or the meaning of a field changes.
pub const FORMAT: u32 = 14;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileId { pub size: u64, pub time: u128, pub hash: String }

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct State {
    pub format: u32,
    pub crate_name: String,
    /// Hash of the command line, the environment cargo sets, and the compiler.
    pub call: String,
    /// Environment variables the source read, with their values.
    pub env: Vec<(String, Option<String>)>,
    /// Files the compiler read.
    pub inputs: BTreeMap<String, FileId>,
    /// Identity of every `--extern` file.
    pub externs: Vec<(String, String)>,
    /// Files of the build script's output folder and of native library folders.
    pub generated: String,
    /// The crate can reach a macro that may read anything (`beside.rs`), and what lay beside its source then.
    pub macros_read: Option<String>,
    /// Files outside the package that its source names, for the same purpose.
    pub named: Vec<String>,
    /// What the compiler wrote to stderr; shown again when the crate is not compiled.
    pub stderr: String,
    /// Output files with size and time, by extension.
    pub outputs: BTreeMap<String, FileId>,
    /// Identity that dependents see: hash of the metadata.
    pub id: String,
    /// Interface of every source file at the moment the metadata was made.
    pub interface: BTreeMap<String, Facts>,
    pub macros: BTreeSet<String>,
    /// Files that were changed since then.
    pub edited: BTreeSet<String>,
    /// Lines of other crates' source files named in the object code.
    pub sources: crate::objects::Sources,
    /// `sources` holds every function the crate compiled. Not so without debug information, or when the optimiser may have
    /// folded a small one away.
    pub traces: bool,
    /// Visible code that has moved since the metadata was made: its old lines, by file.
    pub moved: BTreeMap<String, Vec<(u32, u32)>>,
    /// Crates of this profile whose hash stands in the metadata, with that hash.
    pub hashes: BTreeMap<String, [u8; 16]>,
    /// The hash that rustc gave the metadata, and `hashes` as they were then. Only while the metadata has another one (`wrapper.rs`).
    pub made: Option<([u8; 16], BTreeMap<String, [u8; 16]>)>,
    /// Symbols the metadata promises that the objects no longer have.
    pub gone: Vec<u64>,
}

/// Lies beside the state while a kept library is changed where it is. If it stays, the build was cut off in the middle, and nothing in
/// the folder is used.
pub const CHANGING: &str = "changing";

/// Lies there while a compiler call works in the folder (`wrapper.rs`).
pub const OPEN: &str = "open";

impl State {
    pub fn load(dir: &Path) -> Option<Self> {
        if dir.join(CHANGING).exists() { return None; }
        let s: Self = serde_json::from_slice(&fs::read(dir.join("state.json")).ok()?).ok()?;
        (s.format == FORMAT * 1000 + crate::interface::RULES).then_some(s)
    }
    pub fn save(&mut self, dir: &Path) -> io::Result<()> {
        self.format = FORMAT * 1000 + crate::interface::RULES;
        write_atomic(&dir.join("state.json"), &serde_json::to_vec(self)?)?;
        match fs::remove_file(dir.join(CHANGING)) { Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e), _ => Ok(()) }
    }
}

/// Writes into the file `RAVUST_TIMES` names how long something took: what, when it began and when it ended, and the processor time this
/// process used for it, in milliseconds.
pub struct Timed { what: String, begun: u128, used: u64 }
pub fn timed(what: &str, name: &str) -> Option<Timed> {
    std::env::var_os(var!("TIMES"))?;
    Some(Timed { what: format!("{what}\t{name}"), begun: std::time::SystemTime::now().duration_since(UNIX_EPOCH).ok()?.as_millis(), used: ravust_os::own_processor_time().unwrap_or(0) })
}
/// The same for a program that this one has started and waited for.
pub fn used(what: &str, name: &str, child: &std::process::Child) {
    if let Some(mut t) = timed(what, name) { t.used = t.used.wrapping_sub(ravust_os::processor_time(child).unwrap_or(0)); }
}
impl Drop for Timed {
    fn drop(&mut self) {
        use std::io::Write;
        let Some(file) = std::env::var_os(var!("TIMES")) else { return };
        let now = std::time::SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis());
        if let Ok(mut f) = fs::OpenOptions::new().create(true).append(true).open(file) { let _ = f.write_all(format!("{}\t{}\t{now}\t{}\n", self.what, self.begun, ravust_os::own_processor_time().unwrap_or(0).wrapping_sub(self.used)).as_bytes()); }
    }
}

/// The same work for many files, with a few threads: a program has hundreds of objects, and the drive answers several questions at once.
/// The answers come in the order of the files.
pub fn for_each<T: Sync, R: Send>(all: &[T], work: impl Fn(&T) -> R + Sync) -> Vec<R> { with_threads(all, 16, work) }

/// `least`: fewer than that are not worth a thread.
pub fn with_threads<T: Sync, R: Send>(all: &[T], least: usize, work: impl Fn(&T) -> R + Sync) -> Vec<R> {
    let threads = std::thread::available_parallelism().map_or(1, std::num::NonZero::get).min(8);
    if all.len() < least || threads < 2 { return all.iter().map(work).collect(); }
    let work = &work;
    std::thread::scope(|s| {
        let parts: Vec<_> = all.chunks(all.len().div_ceil(threads)).map(|p| s.spawn(move || p.iter().map(work).collect::<Vec<_>>())).collect();
        parts.into_iter().flat_map(|t| t.join().unwrap_or_else(|e| std::panic::resume_unwind(e))).collect()
    })
}

/// Deletes a folder with many files in it.
pub fn remove_folder(dir: &Path) -> io::Result<()> {
    let files: Vec<_> = fs::read_dir(dir)?.filter_map(Result::ok).filter(|e| e.file_type().is_ok_and(|t| t.is_file())).map(|e| e.path()).collect();
    for_each(&files, |f| { let _ = fs::remove_file(f); });
    fs::remove_dir_all(dir)
}

pub fn write_atomic(path: &Path, data: &[u8]) -> io::Result<()> {
    let tmp = path.with_extension(format!("tmp{}", std::process::id()));
    // A drive that is full leaves the beginning of a file.
    fs::write(&tmp, data).and_then(|()| fs::rename(&tmp, path)).inspect_err(|_| { let _ = fs::remove_file(&tmp); })
}

pub fn write_u64(path: &Path, v: &[u64]) -> io::Result<()> { write_atomic(path, &v.iter().flat_map(|x| x.to_le_bytes()).collect::<Vec<_>>()) }

pub fn read_u64(path: &Path) -> Option<Vec<u64>> {
    let b = fs::read(path).ok()?;
    if b.len() % 8 != 0 { return None; }
    Some(b.chunks_exact(8).map(|c| { let mut w = [0; 8]; w.copy_from_slice(c); u64::from_le_bytes(w) }).collect())
}

/// The time of every file that several target folders share (`cold/store.rs`): 1 January 2001.
pub const SHARED: std::time::Duration = std::time::Duration::from_secs(978_307_200);

/// Size and time of a file. All shared files have the same time, so there it is the time when the file came into being.
pub fn stamp(path: &Path) -> Option<(u64, u128)> {
    let m = fs::metadata(path).ok()?;
    let nanos = |t: io::Result<std::time::SystemTime>| t.ok()?.duration_since(UNIX_EPOCH).ok();
    let time = nanos(m.modified())?;
    Some((m.len(), if time == SHARED { nanos(m.created()).unwrap_or(time) } else { time }.as_nanos()))
}

/// Below the tool's folder in a target folder: what large files held, see [`hash_large`].
pub const NOTES: &str = "contents";

pub fn hash_file(path: &Path) -> Option<String> {
    let mut f = fs::File::open(path).ok()?;
    let (mut h, mut buf) = (blake3::Hasher::new(), vec![0u8; 1 << 18]);
    loop { let n = f.read(&mut buf).ok()?; if n == 0 { break; } h.update(&buf[..n]); }
    Some(h.finalize().to_hex().to_string())
}

/// The same as [`hash_file`], but a large file is read once. Whoever unpacks or copies one with its old time makes another one of the same size and time, so what is remembered
/// counts only as long as the drive's own note of the last change is the same, too: nobody sets that one. `notes`: a folder that goes with `cargo clean`.
pub fn hash_large(file: &Path, notes: &Path) -> Option<String> {
    let known = || { let (size, time) = stamp(file)?; Some((size, time, if ravust_os::is_remote(file) { None } else { ravust_os::change_time(file) })) };
    let is = known()?;
    let (size, time, Some(changed)) = is else { return hash_file(file) };
    if size <= 4 << 20 { return hash_file(file); }
    let note = notes.join(&blake3::hash(std::path::absolute(file).ok()?.to_string_lossy().as_bytes()).to_hex()[..32]);
    let head = format!("{size} {time} {changed} ");
    if let Ok(t) = fs::read_to_string(&note) && let Some(hash) = t.strip_prefix(&head).filter(|h| h.len() == 64) { return Some(hash.to_owned()); }
    let begun = now();
    let hash = hash_file(file)?;
    // What was written a moment ago can be written again before the clock goes on.
    if changed.saturating_add(crate::slots::CLOCK) < begun && known() == Some(is) { let _ = fs::create_dir_all(notes).and_then(|()| write_atomic(&note, format!("{head}{hash}").as_bytes())); }
    Some(hash)
}

/// Identity of a file now. A file that kept size and time since `known` is taken as unchanged, like cargo does.
pub fn identify(path: &Path, known: Option<&FileId>) -> Option<FileId> {
    let (size, time) = stamp(path)?;
    let id = if let Some(k) = known && k.size == size && k.time == time { k.clone() } else { FileId { size, time, hash: hash_file(path)? } };
    if let Ok(whole) = std::path::absolute(path) && let Ok(mut seen) = SEEN.lock() { seen.entry(whole).or_insert_with(|| (now(), id.hash.clone())); }
    Some(id)
}

/// What every file held when this process looked at it for the first time, and when that look was over.
static SEEN: std::sync::Mutex<BTreeMap<PathBuf, (u128, String)>> = std::sync::Mutex::new(BTreeMap::new());

pub fn now() -> u128 { std::time::SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_nanos()) }

/// When this process began. What cargo waited for was written before.
static BEGUN: std::sync::OnceLock<u128> = std::sync::OnceLock::new();
pub fn note_begin() { BEGUN.get_or_init(now); }

/// The time to compare those of files with ([`saved_since`]), taken right before a compiler starts. On Linux the clock for files goes on in
/// steps of up to 10 ms, so a file that is saved now can have a time from before now. This one is of the same clock. And what a build script
/// has just written must not look as if it came later, so when this process is younger than a step, it waits for the next.
pub fn begin() -> u128 {
    let begun = *BEGUN.get_or_init(now);
    for _ in 0..100 {
        match ravust_os::file_clock() { None => return now(), Some(t) if t > begun => return t, Some(_) => std::thread::sleep(std::time::Duration::from_micros(300)) }
    }
    // Somebody has set the clock back.
    ravust_os::file_clock().unwrap_or_else(now)
}

/// Can the compiler, which began at `start` (see [`begin`]), have read something else than what the file holds now (`id`)? Then its result says nothing
/// about the file, and nobody may keep it.
///
/// The time of a file does not tell this alone: who moves a file here, or copies one with its time, brings an old time along. The system also
/// notes when anything about a file was changed. That says too much: a program that synchronises folders marks the files it has sent, a
/// moment after they were saved. So a file that this process saw with the same content before the compiler began counts as unchanged.
pub fn saved_since(file: &Path, id: &FileId, start: u128) -> bool {
    let changed = ravust_os::change_time(file);
    let start = start.saturating_sub(behind(file, changed.is_some()));
    if id.time >= start { return true; }
    if changed.is_none_or(|t| t < start) { return false; }
    let same = std::path::absolute(file).ok().and_then(|f| SEEN.lock().ok()?.get(&f).cloned()).is_some_and(|(when, hash)| when <= start && hash == id.hash);
    !same
}

/// How far the times on the drive of this file can lie behind those of this computer. `exact`: the drive notes the time of a change.
fn behind(file: &Path, exact: bool) -> u128 {
    const SECOND: u128 = 1_000_000_000;
    // FAT notes the time in steps of two seconds.
    if !ravust_os::is_remote(file) { return if exact { 0 } else { 2 * SECOND }; }
    static MEASURED: std::sync::OnceLock<Option<(PathBuf, u128)>> = std::sync::OnceLock::new();
    let drive = |p: &Path| std::path::absolute(p).ok().and_then(|p| p.components().next().map(|c| PathBuf::from(c.as_os_str())));
    // Another computer has another clock. A file of our own shows it, in the output folder, when that lies on the same drive.
    let measured = MEASURED.get_or_init(|| {
        let out = std::env::args_os().skip_while(|a| a != "--out-dir").nth(1).map(PathBuf::from)?;
        let probe = out.join(format!("{}-clock-{}", crate::name::NAME, std::process::id()));
        fs::write(&probe, b"").ok()?;
        let there = fs::metadata(&probe).and_then(|m| m.modified()).ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok());
        let here = now();
        let _ = fs::remove_file(&probe);
        Some((drive(&out)?, here.saturating_sub(there?.as_nanos())))
    });
    match measured { Some((d, n)) if drive(file).as_ref() == Some(d) => *n + 2 * SECOND, _ => 300 * SECOND }
}

/// Hash over names and contents of a folder tree.
///
/// A static library of C can have hundreds of megabytes, and every crate above asks for it. So the hash of a large file is remembered in `notes` ([`hash_large`]).
pub fn hash_tree(dir: &Path, h: &mut blake3::Hasher, only_files: bool, notes: &Path) {
    /// Paths in the order in which they count, and whether it is a file. `None`: a folder that is not there.
    fn walk(dir: &Path, only_files: bool, to: &mut Vec<Option<(PathBuf, bool)>>) {
        let Ok(list) = fs::read_dir(dir) else { to.push(None); return };
        let mut list: Vec<PathBuf> = list.filter_map(Result::ok).map(|e| e.path()).collect();
        list.sort();
        for p in list {
            let is_dir = p.is_dir();
            to.push(Some((p.clone(), !is_dir)));
            if is_dir && !only_files { walk(&p, false, to); }
        }
    }
    let mut all = Vec::new();
    walk(dir, only_files, &mut all);
    // What a script made of C is a few files of some megabytes each.
    let parts = with_threads(&all, 2, |e| {
        let Some((p, is_file)) = e else { return b"missing".to_vec() };
        let mut part = p.to_string_lossy().as_bytes().to_vec();
        if *is_file { part.extend(hash_large(p, notes).unwrap_or_default().as_bytes()); }
        part
    });
    for p in parts { h.update(&p); }
}

/// Replaces `to` by the content of `from`, as a hard link where the file system allows it. A copy gets its name when it is whole: whoever is stopped in between leaves nothing under it.
pub fn place(from: &Path, to: &Path) -> io::Result<()> {
    match fs::remove_file(to) { Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e), _ => {} }
    if fs::hard_link(from, to).is_ok() { return Ok(()); }
    let mut part = to.as_os_str().to_owned();
    part.push(format!(".{}.part", std::process::id()));
    let part = std::path::PathBuf::from(part);
    fs::copy(from, &part).and_then(|_| fs::rename(&part, to)).inspect_err(|_| { let _ = fs::remove_file(&part); })
}

pub fn touch(path: &Path) -> io::Result<()> { set_time(path, std::time::SystemTime::now()) }

/// An empty file whose time says when something was done or wished. Writing nothing into a file that is empty already leaves its time as it was, so the time is set.
pub fn mark(path: &Path) -> io::Result<()> { fs::write(path, b"").and_then(|()| touch(path)) }

/// Also for a file that nobody may write into: only the right to change what is noted about it is asked for.
pub fn set_time(path: &Path, time: std::time::SystemTime) -> io::Result<()> {
    let mut o = fs::File::options();
    #[cfg(windows)]
    { use std::os::windows::fs::OpenOptionsExt; const WRITE_ATTRIBUTES: u32 = 0x100; o.access_mode(WRITE_ATTRIBUTES); }
    #[cfg(not(windows))]
    o.write(true);
    o.open(path)?.set_modified(time)
}
