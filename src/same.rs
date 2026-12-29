//! A link that would give the program that is there already.
//!
//! After an edit rustc often makes the very same objects again: the test program of a crate does not hold what only `main` calls, and a
//! comment is no code. rustc links all the same, and in a large program that is most of the time. So the linker's work is known by what goes
//! into it: every argument, the content of the program's own objects, and the libraries. When all of it is the same as last time, the program
//! of last time is the answer. The last few are kept, for the way back to another branch.

use crate::{linker, state};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};

/// The last programs of a crate lie here, each in a folder with the name of what it was made from.
const LAST: &str = "last";
const NOTE: &str = "note.json";
/// So many are kept, as many as earlier states of a crate (`versions.rs`).
const MOST: usize = 5;
/// The programs before the present one may take this much together. The present one is only a second name.
const ROOM: u64 = 128 << 20;
/// A database that the next link patches has to be copied before. With git that is done when somebody leaves a state; without it nobody can
/// tell, so it happens at every edit, and only for programs that are not larger than this.
const COPIED: u64 = 32 << 20;

#[derive(Serialize, Deserialize)]
struct Note { key: String, #[serde(default)] own: Option<Vec<Object>>, used: u128, program: (u64, u128), database: Option<(u64, u128)>, head: Option<(u64, u128)> }

struct Kept { dir: PathBuf, note: Note }

impl Kept {
    fn program(&self, out: &Path) -> PathBuf { self.dir.join(out.file_name().unwrap_or_default()) }
    fn database(&self, out: &Path) -> PathBuf { self.program(out).with_extension("pdb") }
    fn bytes(&self) -> u64 { self.note.program.0 + self.note.database.map_or(0, |d| d.0) }
    fn save(&self) -> Option<()> { state::write_atomic(&self.dir.join(NOTE), &serde_json::to_vec(&self.note).ok()?).ok() }
    /// Somebody may have worked on the program since, to sign it for example.
    fn is_whole(&self, out: &Path) -> bool { state::stamp(&self.program(out)) == Some(self.note.program) && state::stamp(&self.database(out)) == self.note.database }
}

/// The programs that are kept, the one used last first. What has no note was not finished.
fn all(dir: &Path) -> Vec<Kept> {
    let mut all: Vec<Kept> = fs::read_dir(dir.join(LAST)).into_iter().flatten().filter_map(Result::ok).filter_map(|e| {
        let note = fs::read(e.path().join(NOTE)).ok().and_then(|b| serde_json::from_slice(&b).ok());
        if note.is_none() { let _ = fs::remove_dir_all(e.path()); }
        Some(Kept { dir: e.path(), note: note? })
    }).collect();
    all.sort_by_key(|k| std::cmp::Reverse(k.note.used));
    all
}

/// Another one after every change of branch, commit and reset. It decides about work, never about what a program is.
fn head(cwd: Option<&Path>) -> Option<(u64, u128)> {
    let git = git_folder(cwd)?;
    state::stamp(&git.join("logs").join("HEAD")).or_else(|| state::stamp(&git.join("HEAD")))
}

/// Where git keeps what belongs to this working tree.
pub fn git_folder(cwd: Option<&Path>) -> Option<PathBuf> {
    let cwd = match cwd { Some(c) => c.to_owned(), None => std::env::current_dir().ok()? };
    let git = cwd.ancestors().map(|a| a.join(".git")).find(|g| g.exists())?;
    // A second working tree has a file there that names the folder.
    Some(if git.is_file() { git.parent()?.join(fs::read_to_string(&git).ok()?.strip_prefix("gitdir:")?.trim()) } else { git })
}

fn now() -> u128 { std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos()) }

fn out(args: &[String]) -> Option<PathBuf> { args.iter().find_map(|a| a.strip_prefix("/OUT:")).map(PathBuf::from) }

/// Where the linker finds a library that is given by its name only: the folders of the command first, then those of `LIB`.
fn folders(args: &[String], lib: &str) -> Vec<PathBuf> {
    let own = args.iter().filter_map(|a| { let (flag, _, dir) = linker::parts(a); (flag_name(flag) == "LIBPATH").then(|| PathBuf::from(dir)) });
    own.chain(std::env::split_paths(lib)).collect()
}

fn flag_name(flag: &str) -> String { flag.trim_start_matches(['/', '-']).trim_end_matches(':').to_ascii_uppercase() }

/// The linker's own libraries and those of the system. Nobody writes them in place, and there are thousands.
pub fn is_of_the_system(folder: &Path) -> bool {
    let f = format!("{}/", crate::wrapper::plain_path(&folder.to_string_lossy()));
    ["/microsoft visual studio/", "/windows kits/", "/lib/rustlib/"].iter().any(|n| f.contains(n))
}

/// Tells a file from the one that lay there before. A copy keeps the time of what was copied, and a script can set any time; the system's own
/// note of the last change cannot be set. Where a drive has none the content is read.
fn mark(file: &Path) -> Option<String> {
    if is_thin(&fs::File::open(file).and_then(|f| { let mut b = Vec::new(); f.take(8).read_to_end(&mut b).map(|_| b) }).ok()?) { return None; }
    let changed = (!ravust_os::is_remote(file)).then(|| ravust_os::change_time(file)).flatten();
    Some(format!("{:?} {}", state::stamp(file)?, match changed { Some(t) => t.to_string(), None => state::hash_file(file)? }))
}

/// More than this is not read for every link.
const READ: u64 = 64 << 20;
fn hash(data: &[u8]) -> String { blake3::hash(data).to_hex().to_string() }

/// The same for a library that a script made. Windows notes a change also when a file is compressed in the quiet after a build or gets a second name, and
/// then no program would be found again on the way back to a branch. So the content tells.
fn mark_library(file: &Path) -> Option<String> {
    if fs::metadata(file).ok()?.len() > READ { return mark(file); }
    let data = fs::read(file).ok()?;
    (!is_thin(&data)).then(|| hash(&data))
}

/// A library that holds only the names of its objects (`llvm-ar --thin`). Nobody looks whether those changed.
fn is_thin(data: &[u8]) -> bool { data.starts_with(b"!<thin>") }

/// The libraries in a folder: an object can name one itself (`#pragma comment(lib, ..)`), and nobody else sees that.
fn libraries_in(folder: &Path) -> Option<String> {
    let mut l: Vec<String> = Vec::new();
    for e in fs::read_dir(folder).into_iter().flatten() {
        let p = e.ok()?.path();
        if p.extension().is_some_and(|e| e.eq_ignore_ascii_case("lib")) { l.push(format!("{} {}\n", p.display(), mark_library(&p)?)); }
    }
    l.sort();
    Some(l.concat())
}

/// Does an object in here name a library by a place (`#pragma comment(lib, "D:/x/extra.lib")`)? Nobody looks whether that one changed.
pub fn names_a_place(data: &[u8]) -> bool {
    is_thin(data) || ["DEFAULTLIB:", "defaultlib:"].iter().any(|w| memchr::memmem::find_iter(data, w).any(|i| {
        let name = &data[i + w.len()..];
        let (name, end): (_, &[u8]) = match name.strip_prefix(b"\"") { Some(n) => (n, b"\"\0"), None => (name, b" \0") };
        name.iter().take_while(|b| !end.contains(b)).any(|b| b"/\\:".contains(b))
    }))
}

/// Rustc makes such a file for one call, in a folder with another name each time, and the objects have a new word in theirs.
/// For a link without rustc they were kept (`linker.rs`).
fn is_own(p: &Path, objects: &Path) -> bool { p.extension().is_some_and(|e| e.eq_ignore_ascii_case("o")) || p.parent().is_some_and(|f| f == objects || f.file_name().is_some_and(|n| n.to_string_lossy().starts_with("rustc"))) }
fn own_name(p: &Path) -> Option<String> { let name = p.file_name()?.to_string_lossy(); Some(crate::inplace::part_name(&name).unwrap_or_else(|| name.to_string())) }

/// One of the program's own objects: its name, its size and its content.
type Object = (String, u64, String);

/// The program's own objects. Two links with one [`key`] have the same ones, so where one of them is another one no key is needed to know that the program
/// is new. An edit changes a few of hundreds, and they are the ones with the latest time: after the first look nearly always all is said.
pub struct Own { all: Option<Vec<(String, u64, PathBuf, u128)>>, /** Read already, because they are those of a kept program. */ known: HashMap<PathBuf, String> }

impl Own {
    pub fn of(args: &[String], dir: &Path) -> Self {
        let objects = dir.join("objects");
        let found = state::for_each(args, |a| {
            let (flag, _, file) = linker::parts(a);
            let p = Path::new(file);
            if !p.is_absolute() || !is_own(p, &objects) || p.is_dir() { return Some(None); }
            let (size, time) = state::stamp(p)?;
            Some(Some((format!("{flag}{}", own_name(p)?), size, p.to_owned(), time)))
        });
        Self { all: found.into_iter().collect::<Option<Vec<_>>>().map(|f| f.into_iter().flatten().collect()), known: HashMap::new() }
    }

    /// Can one of the kept programs be made from these?
    pub fn may_be_kept(&mut self, dir: &Path) -> bool {
        let kept: Option<Vec<Vec<Object>>> = all(dir).into_iter().map(|k| k.note.own).collect();
        let (Some(own), Some(mut kept)) = (&self.all, kept) else { return true };
        kept.retain(|k| k.len() == own.len() && k.iter().zip(own).all(|(k, o)| k.0 == o.0 && k.1 == o.1));
        let mut order: Vec<usize> = (0..own.len()).collect();
        order.sort_by_key(|i| std::cmp::Reverse(own[*i].3));
        for part in order.chunks(32) {
            if kept.is_empty() { break; }
            let read = state::for_each(part, |i| fs::read(&own[*i].2).ok().map(|d| hash(&d)));
            for (i, h) in part.iter().zip(read) {
                let Some(h) = h else { return true };
                kept.retain(|k| k[*i].2 == h);
                self.known.insert(own[*i].2.clone(), h);
            }
        }
        // Whether an object names a library by its place was asked for the ones of the kept program only.
        if kept.is_empty() { self.known.clear(); }
        !kept.is_empty()
    }
}

/// What a link is made from.
pub struct Key { name: String, own: Vec<Object> }

/// How everything was that a [`key`] is made from, before the linker began. The link itself writes into a folder where libraries are looked for, and
/// somebody may write a library while it works: such a program is not kept, because nobody knows which of the two it was made from.
pub struct Before { /** With their times. */ folders: Vec<(PathBuf, Option<(u64, u128)>)>, files: Vec<PathBuf>, stamps: Vec<Option<(u64, u128)>>, libraries: Vec<(PathBuf, Option<(u64, u128)>)>, out: Option<PathBuf> }

impl Before {
    pub fn of(program: &str, args: &[String], cwd: Option<&Path>, env: &BTreeMap<String, String>) -> Option<Self> {
        let cwd = match cwd { Some(c) => c.to_owned(), None => std::env::current_dir().ok()? };
        let lib = env.get("LIB").cloned().or_else(|| std::env::var("LIB").ok()).unwrap_or_default();
        let folders: Vec<_> = std::iter::once(cwd.clone()).chain(folders(args, &lib)).map(|d| { let s = state::stamp(&d); (d, s) }).collect();
        // Names without a folder are found in those above. The system's ones nobody writes in place.
        let read = args.iter().map(String::as_str).map(linker::parts).filter(|(flag, _, f)| !f.is_empty() && !["OUT", "PDBALTPATH", "LIBPATH"].contains(&flag_name(flag).as_str()));
        let mut files: Vec<PathBuf> = read.map(|(_, _, f)| cwd.join(f)).collect();
        files.push(program.into());
        // The linker takes a library with any ending.
        let named = args.iter().filter(|a| !a.starts_with(['/', '-']) && !Path::new(a).is_absolute());
        files.extend(named.flat_map(|a| folders.iter().filter(|(d, _)| !is_of_the_system(d)).map(move |(d, _)| d.join(a))));
        let libraries = libraries_of(&folders);
        let stamps = stamps(&files);
        Some(Self { folders, files, stamps, libraries, out: out(args).and_then(|o| Some(cwd.join(o).parent()?.to_owned())) })
    }
    /// A folder has a new time when a file came or went. In the one of the program that is the link itself, but no library may have come.
    pub fn is_still_so(&self) -> bool {
        self.folders.iter().skip(1).all(|(d, s)| Some(d) == self.out.as_ref() || state::stamp(d) == *s)
            && libraries_of(&self.folders) == self.libraries && stamps(&self.files) == self.stamps
    }
    fn time(&self, folder: &Path) -> Option<(u64, u128)> { self.folders.iter().find(|(d, _)| d == folder)?.1 }
}

fn stamps(files: &[PathBuf]) -> Vec<Option<(u64, u128)>> { state::for_each(files, |f| state::stamp(f)) }
fn libraries_of(folders: &[(PathBuf, Option<(u64, u128)>)]) -> Vec<(PathBuf, Option<(u64, u128)>)> {
    let mut all: Vec<_> = folders.iter().filter(|(d, _)| !is_of_the_system(d)).flat_map(|(d, _)| fs::read_dir(d).into_iter().flatten().filter_map(Result::ok).map(|e| e.path())).filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("lib"))).map(|p| { let s = state::stamp(&p); (p, s) }).collect();
    all.sort();
    all
}

/// For tests: waits until there is the file that `RAVUST_TEST_LATE` names.
#[cfg(debug_assertions)]
pub fn late() { if let Some(f) = std::env::var_os(var!("TEST_LATE")) { for _ in 0..600 { if Path::new(&f).exists() { return; } std::thread::sleep(std::time::Duration::from_millis(50)); } } }
#[cfg(not(debug_assertions))]
pub fn late() {}

/// What this link is made from. `before`: the link has begun since. `None` when a file cannot be read, or when the linker makes more than a program and its debug database.
pub fn key(dir: &Path, program: &str, args: &[String], cwd: Option<&Path>, env: &BTreeMap<String, String>, own: &Own, before: Option<&Before>) -> Option<Key> {
    out(args)?;
    if args.iter().map(|a| flag_name(linker::parts(a).0)).any(|f| linker::MADE.contains(&f.as_str()) && !["OUT", "PDBALTPATH"].contains(&f.as_str())) { return None; }
    // Without rustc between us and the linker the environment is the one that was noted.
    let var = |name: &str| env.get(name).cloned().or_else(|| std::env::var(name).ok()).unwrap_or_default();
    // More arguments, which nobody reads here. Hardly anybody uses them.
    if !var("LINK").is_empty() || !var("_LINK_").is_empty() { return None; }
    let cwd = match cwd { Some(c) => c.to_owned(), None => std::env::current_dir().ok()? };
    let folders = folders(args, &var("LIB"));
    let objects = dir.join("objects");
    let parts = state::for_each(args, |a| {
        let (flag, _, file) = linker::parts(a);
        let is = |line: String| Some((line, None));
        let named = flag_name(flag);
        if ["OUT", "PDBALTPATH", "LIBPATH"].contains(&named.as_str()) { return is(format!("{a}\n")); }
        let p = Path::new(file);
        // `kernel32.lib` is another file with another SDK.
        let library = !file.is_empty() && (flag.is_empty() && !a.starts_with(['/', '-']) || named == "DEFAULTLIB" || named == "WHOLEARCHIVE");
        // `/DEFAULTLIB:extra` means `extra.lib`.
        let p = if library && p.extension().is_none() { p.with_extension("lib") } else { p.to_owned() };
        let found = if p.is_absolute() { Some(p) } else if library { std::iter::once(&cwd).chain(&folders).map(|d| d.join(&p)).find(|f| f.is_file()) } else { Some(cwd.join(p)) };
        // Nobody knows where the linker finds a library that is not there.
        let Some(p) = found.filter(|p| p.is_file()) else { return if library { None } else { is(format!("{a}\n")) } };
        let kind = p.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
        if is_own(&p, &objects) {
            // The kept program was made from the same one, and it was looked at then.
            let (size, content) = if let Some(h) = own.known.get(&p) { (fs::metadata(&p).ok()?.len(), h.clone()) } else {
                let data = fs::read(&p).ok()?;
                if names_a_place(&data) { return None; }
                (data.len() as u64, hash(&data))
            };
            let name = format!("{flag}{}", own_name(&p)?);
            return Some((format!("{name} {content}\n"), Some((name, size, content))));
        }
        if kind == "rlib" && !p.parent().is_some_and(is_of_the_system) && crate::slots::names_a_place(&p) { return None; }
        // The metadata in a library is nothing for the linker. The times in the heads of its objects are made from their content.
        if kind == "rlib" && crate::wrapper::unit_of(&p).is_some() && let Some(c) = crate::slots::content(&p) { return is(format!("{a} {c:x}\n")); }
        // Libraries of packages are never written in place, and in many target folders they are one file whose change is told by every new name.
        if kind == "rlib" || p.parent().is_some_and(is_of_the_system) { return is(format!("{a} {} {:?}\n", p.display(), state::stamp(&p)?)); }
        if ["lib", "obj"].contains(&kind.as_str()) {
            let data = fs::read(&p).ok()?;
            if names_a_place(&data) { return None; }
            return is(format!("{a} {} {}\n", p.display(), hash(&data)));
        }
        is(format!("{a} {} {}\n", p.display(), mark(&p)?))
    });
    let (lines, objects): (Vec<String>, Vec<Option<Object>>) = parts.into_iter().collect::<Option<Vec<_>>>()?.into_iter().unzip();
    let mut text = lines.concat();
    // A folder has a new time when a file came or went, not when somebody writes into one.
    for d in std::iter::once(&cwd).chain(&folders) { text.push_str(&format!("{} {:?}\n{}", d.display(), if d == &cwd { None } else { before.map_or_else(|| state::stamp(d), |b| b.time(d)) }, if is_of_the_system(d) { String::new() } else { libraries_in(d)? })); }
    text.push_str(&format!("{program} {:?} {:?}", state::stamp(Path::new(program)), cwd));
    // The same files, and all the same a program in one part instead of two.
    if crate::once::is_for_an_installer(args, dir) { text.push_str(" for an installer"); }
    told(&text);
    Some(Key { name: hash(text.as_bytes()), own: objects.into_iter().flatten().collect() })
}

/// For tests: what every link was named by, one file each in the folder `RAVUST_TEST_KEYS`.
#[cfg(debug_assertions)]
fn told(text: &str) { if let Some(d) = std::env::var_os(var!("TEST_KEYS")) { let _ = fs::create_dir_all(&d); let _ = fs::write(Path::new(&d).join(format!("{}.txt", now())), text); } }
#[cfg(not(debug_assertions))]
fn told(_: &str) {}

/// This tool gives a program a new time, so that cargo takes it as fresh. That is no change by somebody else.
pub fn has_new_time(dir: &Path, program: &Path, before: Option<(u64, u128)>) {
    let now = state::stamp(program);
    for mut k in all(dir) { if Some(k.note.program) == before && state::stamp(&k.program(program)) == now && let Some(n) = now { k.note.program = n; let _ = k.save(); } }
}

/// Lays the program that was made from the very same things down where the linker should have made it.
pub fn reuse(dir: &Path, key: &Key, args: &[String], cwd: Option<&Path>) -> bool {
    let again = || {
        let out = out(args)?;
        let mut k = all(dir).into_iter().find(|k| k.note.key == key.name && k.is_whole(&out))?;
        let made = out.with_extension("pdb");
        // Its packages may be in an image that is gone.
        if !crate::once::is_complete(&k.program(&out), &out, dir) { return None; }
        state::place(&k.program(&out), &out).ok()?;
        if k.note.database.is_some() { state::place(&k.database(&out), &made).ok()?; } else { let _ = fs::remove_file(made); }
        // Cargo asks whether it is newer than what it was made from.
        state::touch(&out).ok()?;
        k.note.program = state::stamp(&out)?;
        k.note.used = now();
        k.note.head = head(cwd);
        k.save()
    };
    again().is_some()
}

/// Before a real link: no file that is kept may have a second name where the linker writes.
pub fn make_room(dir: &Path, args: &[String], cwd: Option<&Path>) {
    let (Some(out), all) = (out(args), all(dir)) else { return };
    let patched = out.file_name().map(|n| dir.join("inplace").join(n).with_extension("pdb")).and_then(|p| state::stamp(&p));
    let head = head(cwd);
    let mut bytes = 0;
    for (i, mut k) in all.into_iter().enumerate() {
        bytes += k.bytes();
        let mut good = i + 1 < MOST && bytes <= ROOM && k.is_whole(&out);
        if good && patched.is_some() && k.note.database == patched { good = (if head.is_some() { k.note.head != head } else { k.bytes() <= COPIED }) && own_database(&mut k, &out).is_some(); }
        if !good { bytes -= k.bytes(); let _ = fs::remove_dir_all(&k.dir); }
    }
    // Also when nothing is kept: the quiet work makes the debug information small, and Windows would unpack all of it for a linker that writes into it.
    for f in [out.with_extension("pdb"), out] { let _ = fs::remove_file(f); }
}

/// A copy in place of the second name.
fn own_database(k: &mut Kept, out: &Path) -> Option<()> {
    let (file, new) = (k.database(out), k.dir.join("new"));
    fs::copy(&file, &new).ok()?;
    fs::rename(&new, &file).ok()?;
    k.note.database = Some(state::stamp(&file)?);
    k.save()
}

/// Remembers what the linker just made.
pub fn keep(dir: &Path, key: &Key, args: &[String], cwd: Option<&Path>) {
    let Some(out) = out(args) else { return };
    let folder = dir.join(LAST).join(&key.name[..16]);
    let kept = || {
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(&folder).ok()?;
        let mut k = Kept { dir: folder.clone(), note: Note { key: key.name.clone(), own: Some(key.own.clone()), used: now(), program: (0, 0), database: None, head: head(cwd) } };
        // Only second names: a copy would take time and space.
        fs::hard_link(&out, k.program(&out)).ok()?;
        let made = out.with_extension("pdb");
        if made.is_file() { fs::hard_link(&made, k.database(&out)).ok()?; }
        k.note.program = state::stamp(&out)?;
        k.note.database = state::stamp(&made);
        k.save()
    };
    if kept().is_none() { let _ = fs::remove_dir_all(&folder); }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    /// Such a library stays the same when one of its objects gets other code of the same size.
    #[test]
    fn a_library_of_names_only() {
        let dir = std::env::temp_dir().join(format!("{}-same-thin-{}", crate::name::NAME, std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        for (head, kept) in [("!<thin>\n", false), ("!<arch>\n", true)] {
            let text = format!("{head}{:<48}{:<10}`\n", "part.o/", 4);
            fs::write(dir.join("one.lib"), &text).unwrap();
            fs::write(dir.join("one.a"), &text).unwrap();
            assert_eq!((mark(&dir.join("one.a")).is_some(), libraries_in(&dir).is_some(), !names_a_place(text.as_bytes())), (kept, kept, kept));
        }
        fs::remove_dir_all(&dir).unwrap();
    }
}
