//! Objects for a link in place. `link.exe` starts from nothing as soon as the list of objects it is given gets longer or shorter, and
//! rustc cuts a crate into other pieces after nearly every edit that adds or removes a function. So the linker always gets the same
//! names here: a row of slots, some of them empty. An object takes a free slot, and one that is gone leaves an empty one behind.
//!
//! Objects inside libraries may come and go, with one exception: when a function moves from one object of a library to another while
//! an object that did not change calls it, the linker gives up. From then on all objects of this library get slots. Not from the
//! beginning, because thousands of objects by name cost the linker more than the work itself.

use crate::objects::hash64;
use crate::state;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fs;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

/// An object without code. It has one section `.debug$S` with nothing but a name: when an object loses all its debug information, the
/// linker leaves the old size in the `.pdb`, and Windows then finds no lines for the other objects either.
const EMPTY: [u8; 92] = [
    100, 134, 1, 0, 1, 0, 0, 0, 88, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 46, 100, 101, 98,
    117, 103, 36, 83, 0, 0, 0, 0, 0, 0, 0, 0, 28, 0, 0, 0, 60, 0, 0, 0, 0, 0, 0, 0,
    0, 0, 0, 0, 0, 0, 0, 0, 64, 0, 16, 66, 4, 0, 0, 0, 241, 0, 0, 0, 14, 0, 0, 0,
    12, 0, 1, 17, 0, 0, 0, 0, 101, 109, 112, 116, 121, 0, 0, 0, 4, 0, 0, 0,
];

/// What a slot holds: the object's name, and size and time of the file it came from.
type Names = BTreeMap<usize, (String, String)>;

pub struct Slots { dir: PathBuf, names: Names, count: usize, used: BTreeSet<usize>, /** An object came that the last link did not have, or a library got a new function. */ pub grown: bool, /** The list of objects is another one now, so the linker starts from nothing. */ pub longer: bool, /** Somebody did not want it any more. */ pub stopped: bool, /** What [`Self::finish`] writes: it is much, and several threads do it. */ work: Vec<(PathBuf, Source)>, notes: Vec<(PathBuf, Vec<u64>)> }

/// Where an object for a slot comes from.
enum Source { Object(PathBuf), Data(Vec<u8>), Empty }

impl Slots {
    pub fn open(dir: PathBuf) -> Option<Self> {
        fs::create_dir_all(&dir).ok()?;
        let text = fs::read_to_string(dir.join("names")).unwrap_or_default();
        let mut lines = text.lines();
        let count = lines.next().and_then(|l| l.parse().ok()).unwrap_or(0);
        let names = lines.filter_map(|l| { let mut p = l.splitn(3, '\t'); Some((p.next()?.parse().ok()?, (p.next()?.to_owned(), p.next()?.to_owned()))) }).collect();
        Some(Self { dir, names, count, used: BTreeSet::new(), grown: false, longer: false, stopped: false, work: Vec::new(), notes: Vec::new() })
    }

    fn file(&self, slot: usize) -> PathBuf { self.dir.join(format!("{slot}.o")) }

    /// Puts an object into the slot it had last time, or into a free one. `None` when two have one name or a file cannot be written.
    fn put(&mut self, name: &str, mark: String, source: impl FnOnce() -> Option<Source>) -> Option<()> {
        let slot = self.names.iter().find(|(_, n)| n.0 == name).map(|(s, _)| *s).or_else(|| (0..).find(|s| !self.names.contains_key(s)))?;
        if !self.used.insert(slot) { return None; }
        let file = self.file(slot);
        let known = self.names.insert(slot, (name.to_owned(), mark.clone()));
        self.grown |= known.is_none();
        if known.is_none_or(|k| k.1 != mark) || !file.is_file() { self.work.push((file, source()?)); }
        Some(())
    }

    pub fn object(&mut self, name: &str, from: &Path) -> Option<()> {
        let (size, time) = state::stamp(from)?;
        self.put(name, format!("{size} {time}"), || Some(Source::Object(from.to_owned())))
    }

    /// Has a function moved in a library of this project since the last link? Then all its objects get slots, from now on. That link starts
    /// from nothing, the next ones do not. `notes` is the folder where the content of the libraries at the last link is written down.
    pub fn library(&mut self, file: &Path, notes: &Path) -> Option<()> {
        let stem = file.file_stem()?.to_str()?;
        let lib = Library::read(file)?;
        let note = notes.join(stem);
        let start = format!("{stem}|");
        let before = state::read_u64(&note);
        let apart = self.names.values().any(|(n, _)| n.starts_with(&start)) || before.as_ref().is_some_and(|b| lib.moved(b));
        if apart {
            for m in &lib.members {
                // Without a time in the head nothing tells that an object changed.
                if m.time == 0 { return None; }
                self.put(&format!("{start}{}", m.name), format!("{} {}", m.size, m.time), || lib.data(m).map(Source::Data))?;
            }
        }
        let now = lib.note();
        self.grown |= before.as_ref().is_some_and(|b| lib.grown(b));
        if before.is_none_or(|b| b != now) { self.notes.push((note, now)); }
        Some(())
    }

    /// The names of what is in the slots, in their order, and the libraries whose objects are among them.
    pub fn order(&self) -> (Vec<String>, Vec<String>) {
        let (apart, own): (Vec<&String>, Vec<&String>) = self.names.values().map(|n| &n.0).partition(|n| n.contains('|'));
        let apart: BTreeSet<&str> = apart.into_iter().filter_map(|n| Some(n.split_once('|')?.0)).collect();
        (own.into_iter().cloned().collect(), apart.into_iter().map(str::to_owned).collect())
    }

    /// The files for the linker, in the same order every time. `stop`: asked with what is known by now ([`Self::grown`], [`Self::longer`]), before anything is
    /// written; everything stays as it was then. `written`: called when the slots are filled and the list is still the old one.
    pub fn finish(&mut self, stop: impl FnOnce(bool, bool) -> bool, written: impl FnOnce()) -> Option<Vec<String>> {
        let mut empty = Vec::new();
        for s in 0..self.count { if !self.used.contains(&s) { self.names.remove(&s); empty.push(s); } }
        self.names.retain(|s, _| self.used.contains(s));
        let need = self.used.last().map_or(0, |l| l + 1);
        // Some more than needed: the next edit may add a few.
        if need > self.count { self.longer = true; let more = need + need / 2 + 40; empty.extend((0..more).filter(|s| *s >= self.count && !self.used.contains(s))); self.count = more; }
        if stop(self.grown, self.longer) { self.stopped = true; return Some(Vec::new()); }
        for (f, n) in self.notes.drain(..) { state::write_u64(&f, &n).ok()?; }
        for s in empty { let f = self.file(s); if fs::metadata(&f).map_or(true, |m| m.len() != EMPTY.len() as u64) { self.work.push((f, Source::Empty)); } }
        let none = self.dir.join("empty");
        if fs::read(&none).ok().as_deref() != Some(&EMPTY) { put_file(&none, &EMPTY)?; }
        let done = state::for_each(&self.work, |(f, from)| match from {
            // A second name for the same file takes no space. Its time tells the linker of a change, whether it is newer or older.
            Source::Object(from) => state::place(from, f).ok(),
            Source::Data(d) => put_file(f, d),
            // One file for all of them, as far as the drive allows that many names.
            Source::Empty => { let _ = fs::remove_file(f); if fs::hard_link(&none, f).is_ok() { Some(()) } else { put_file(f, &EMPTY) } }
        });
        if done.contains(&None) { return None; }
        written();
        let text: String = std::iter::once(format!("{}\n", self.count)).chain(self.names.iter().map(|(s, (n, m))| format!("{s}\t{n}\t{m}\n"))).collect();
        state::write_atomic(&self.dir.join("names"), text.as_bytes()).ok()?;
        Some((0..self.count).map(|s| self.file(s).to_string_lossy().into_owned()).collect())
    }
}

/// Never into the file that is there: it could have a second name. A file that is the same keeps its time, by which the linker sees a change.
/// Whoever is stopped here leaves half a file. The mark `busy` (`inplace.rs`) lies there before the first one is touched.
fn put_file(file: &Path, data: &[u8]) -> Option<()> {
    if fs::read(file).is_ok_and(|d| d == data) { return Some(()); }
    match fs::remove_file(file) { Err(e) if e.kind() != std::io::ErrorKind::NotFound => return None, _ => {} }
    fs::write(file, data).ok()
}

/// A number for the content of a library: names, sizes and times of rustc's objects, and what else is in it as it is. `None` when an object has
/// no time that stands for it.
pub fn content(file: &Path) -> Option<u64> {
    let begun = state::now();
    let id = identity(file);
    let key = file.to_string_lossy();
    if let Some(i) = &id && let Ok(k) = KNOWN.lock() && let Some((was, content)) = k.get(&*key) && was == i { return Some(*content); }
    let content = read_content(file)?;
    // What was written a moment ago can be written again before the clock goes on, and nobody could tell the two apart.
    if let Some(i) = id && i.2.saturating_add(CLOCK) < begun && identity(file).as_ref() == Some(&i) && let Ok(mut k) = KNOWN.lock() { k.insert(key.into_owned(), (i, content)); }
    Some(content)
}

/// Contents that were read before, by the name of the file and what it was then: size, time, and the drive's own note of the last change, which nobody can set. Hashing the C libraries in the
/// packages took a good part of every link.
type Known = HashMap<String, (Identity, u64)>;
type Identity = (u64, u128, u128);
/// Does the file name a library by its place? See [`names_a_place`].
static PLACES: std::sync::LazyLock<std::sync::Mutex<HashMap<String, (Identity, bool)>>> = std::sync::LazyLock::new(Default::default);
const READ_PLACES: &str = "read-places";
static KNOWN: std::sync::LazyLock<std::sync::Mutex<Known>> = std::sync::LazyLock::new(Default::default);
/// Two seconds: the coarsest time that a drive keeps.
pub const CLOCK: u128 = 2_000_000_000;
/// Not `contents`: that is the note of what a macro was linked from (`linker.rs`).
const CONTENTS: &str = "read-contents";
/// `None`: only its content tells a file from another one, on a drive of another computer or one that notes no changes.
fn identity(file: &Path) -> Option<Identity> {
    if ravust_os::is_remote(file) { return None; }
    let (size, time) = state::stamp(file)?;
    Some((size, time, ravust_os::change_time(file)?))
}

/// For one link: what the last one in this folder has read is known from the beginning, and what this one has read is written down when the value is dropped.
pub struct Contents { file: PathBuf, before: Known, places: HashMap<String, (Identity, bool)> }
impl Contents {
    pub fn of(dir: &Path) -> Self {
        let file = dir.join(CONTENTS);
        let before = read_known(&file);
        if let Ok(mut k) = KNOWN.lock() { k.clone_from(&before); }
        let places: HashMap<_, _> = read_known(&dir.join(READ_PLACES)).into_iter().map(|(f, (i, names))| (f, (i, names != 0))).collect();
        if let Ok(mut k) = PLACES.lock() { k.clone_from(&places); }
        Self { file, before, places }
    }
}
const FIRST: &str = "1\n";
fn read_known(file: &Path) -> Known {
    let line = |l: &str| { let mut w = l.split('\t'); let mut n = || w.next()?.parse::<u128>().ok(); let (size, time, changed, content) = (n()?, n()?, n()?, n()?); Some((w.next()?.to_owned(), ((u64::try_from(size).ok()?, time, changed), u64::try_from(content).ok()?))) };
    // The first line says how the contents were reckoned.
    fs::read_to_string(file).ok().and_then(|t| t.strip_prefix(FIRST).map(|t| t.lines().filter_map(line).collect())).unwrap_or_default()
}
fn write_known<'a>(file: &Path, all: impl Iterator<Item = (&'a String, &'a Identity, u64)>) {
    let text: String = all.filter(|(f, _, _)| !f.contains(['\t', '\n', '\r']) && Path::new(f).is_file()).map(|(f, (size, time, changed), content)| format!("{size}\t{time}\t{changed}\t{content}\t{f}\n")).collect();
    let _ = state::write_atomic(file, (FIRST.to_owned() + &text).as_bytes());
}
impl Drop for Contents {
    fn drop(&mut self) {
        if let Ok(k) = KNOWN.lock() && *k != self.before { write_known(&self.file, k.iter().map(|(f, (i, c))| (f, i, *c))); }
        if let Ok(k) = PLACES.lock() && *k != self.places { write_known(&self.file.with_file_name(READ_PLACES), k.iter().map(|(f, (i, names))| (f, i, u64::from(*names)))); }
    }
}

/// Does an object, or one in a library, name another library by its place? No argument of the linker has that name, so nobody sees a change of it.
/// Only the heads of the objects are read, and only once for each file. `true` also when that cannot be read.
pub fn names_a_place(file: &Path) -> bool {
    let begun = state::now();
    let id = identity(file);
    let key = file.to_string_lossy();
    if let Some(i) = &id && let Ok(k) = PLACES.lock() && let Some((was, names)) = k.get(&*key) && was == i { return *names; }
    let names = read_places(file).unwrap_or(true);
    if let Some(i) = id && i.2.saturating_add(CLOCK) < begun && identity(file).as_ref() == Some(&i) && let Ok(mut k) = PLACES.lock() { k.insert(key.into_owned(), (i, names)); }
    names
}

fn read_places(file: &Path) -> Option<bool> {
    let mut f = fs::File::open(file).ok()?;
    let all: Vec<(u64, usize)> = if file.extension().is_some_and(|e| e == "rlib") { let l = Library::read(file)?; l.members.iter().chain(&l.others).map(|m| (m.at, m.size)).collect() } else { vec![(0, usize::try_from(f.metadata().ok()?.len()).ok()?)] };
    let mut read = |at: u64, size: usize| { f.seek(SeekFrom::Start(at)).ok()?; let mut d = vec![0; size]; f.read_exact(&mut d).ok()?; Some(d) };
    for (at, size) in all {
        let first = read(at, size.min(60))?;
        let Some(head) = crate::coff::head(&first) else {
            if crate::same::names_a_place(&read(at, size)?) { return Some(true); }
            continue;
        };
        if head > size { return None; }
        for (n, from) in crate::coff::places_of_words(&read(at, head)?) {
            if from.checked_add(n)? > size { return None; }
            if crate::same::names_a_place(&read(at + from as u64, n)?.to_ascii_lowercase()) { return Some(true); }
        }
    }
    Some(false)
}

fn read_content(file: &Path) -> Option<u64> {
    let l = Library::read(file)?;
    let foreign = |data: &[u8]| (!crate::same::names_a_place(data)).then(|| hash64(data));
    let mut text = String::new();
    for m in &l.members {
        // Other compilers write the second in which they ran.
        let own = m.name.ends_with(".rcgu.o");
        if own && m.time == 0 { return None; }
        text.push_str(&format!("{} {} {}\n", m.name, m.size, if own { m.time } else { foreign(&l.data(m)?)? }));
    }
    for m in &l.others { text.push_str(&format!("{} {} {}\n", m.name, m.size, foreign(&l.data(m)?)?)); }
    Some(hash64(text.as_bytes()))
}

struct Member { name: String, at: u64, size: usize, /** From the head of the object; it stands for the content. */ time: u64, symbols: Vec<u64> }
struct Library { file: PathBuf, members: Vec<Member>, /** Neither objects of the usual name nor what rustc writes for itself, `lib.rmeta` and `lib.rmeta-link`, which has a new name in it each time. */ others: Vec<Member> }

impl Library {
    /// Names of the objects and their symbols, from the archive's own index. The objects are not read.
    fn read(file: &Path) -> Option<Self> {
        let mut f = fs::File::open(file).ok()?;
        let end = f.metadata().ok()?.len();
        let mut magic = [0; 8];
        f.read_exact(&mut magic).ok()?;
        if &magic != b"!<arch>\n" { return None; }
        let (mut at, mut h) = (8u64, [0u8; 60]);
        let (mut index, mut long, mut found): (Vec<u8>, Vec<u8>, Vec<(u64, String, usize, u64)>) = Default::default();
        while at + 60 <= end {
            f.seek(SeekFrom::Start(at)).ok()?;
            f.read_exact(&mut h).ok()?;
            let size: usize = std::str::from_utf8(&h[48..58]).ok()?.trim().parse().ok()?;
            let name = std::str::from_utf8(&h[..16]).ok()?.trim_end().to_owned();
            if name == "/" && index.is_empty() { index = vec![0; size]; f.read_exact(&mut index).ok()?; }
            else if name == "//" { long = vec![0; size]; f.read_exact(&mut long).ok()?; }
            else if name != "/" {
                let mut head = [0; 12];
                let time = if size >= 12 { f.read_exact(&mut head).ok()?; crate::objects::time(&head) } else { 0 };
                found.push((at, name, size, time));
            }
            at += 60 + (size + (size & 1)) as u64;
        }
        let (mut members, mut others) = (BTreeMap::new(), Vec::new());
        for (at, name, size, time) in found {
            let name = match name.strip_prefix('/').map(str::parse::<usize>) {
                Some(Ok(o)) => { let t = long.get(o..)?; String::from_utf8(t[..t.iter().position(|b| matches!(b, 0 | b'\n'))?].to_vec()).ok()? }
                _ => name,
            };
            let name = name.trim_end_matches('/').to_owned();
            if name.ends_with(".o") { members.insert(at, Member { name, at: at + 60, size, time, symbols: Vec::new() }); }
            else if !name.starts_with("lib.rmeta") { others.push(Member { name, at: at + 60, size, time, symbols: Vec::new() }); }
        }
        // Number of symbols, for each the place of its object, and then the names one after the other.
        let word = |i: usize| Some(u32::from_be_bytes(index.get(i * 4..i * 4 + 4)?.try_into().ok()?));
        let n = word(0)? as usize;
        let mut names = index.get(4 + n * 4..)?.split(|b| *b == 0);
        for i in 0..n { let s = names.next()?; if let Some(m) = members.get_mut(&u64::from(word(i + 1)?)) { m.symbols.push(hash64(s)); } }
        Some(Self { file: file.to_owned(), members: members.into_values().collect(), others })
    }

    fn data(&self, m: &Member) -> Option<Vec<u8>> {
        let mut f = fs::File::open(&self.file).ok()?;
        f.seek(SeekFrom::Start(m.at)).ok()?;
        let mut d = vec![0; m.size];
        f.read_exact(&mut d).ok()?;
        Some(d)
    }

    /// Every symbol with the object that holds it.
    fn note(&self) -> Vec<u64> {
        let mut v: Vec<[u64; 2]> = self.members.iter().flat_map(|m| m.symbols.iter().map(|s| [*s, hash64(m.name.as_bytes())])).collect();
        v.sort_unstable();
        v.concat()
    }

    fn grown(&self, before: &[u64]) -> bool {
        let before: std::collections::HashSet<u64> = before.chunks_exact(2).map(|p| p[0]).collect();
        self.members.iter().any(|m| m.symbols.iter().any(|s| !before.contains(s)))
    }

    fn moved(&self, before: &[u64]) -> bool {
        let before: HashMap<u64, u64> = before.chunks_exact(2).map(|p| (p[0], p[1])).collect();
        self.members.iter().any(|m| { let id = hash64(m.name.as_bytes()); m.symbols.iter().any(|s| before.get(s).is_some_and(|b| *b != id)) })
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    /// An object with one section of words for the linker, in a library behind another one that has none.
    #[test]
    fn a_library_that_an_object_names_by_its_place() {
        let dir = std::env::temp_dir().join(format!("{}-places-{}", crate::name::NAME, std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let object = |words: &str| {
            let mut o = vec![0x64, 0x86, 1, 0]; o.extend([0; 16]);
            o.extend(b".drectve"); o.extend([0; 8]); o.extend((words.len() as u32).to_le_bytes()); o.extend(60u32.to_le_bytes()); o.extend([0; 16]);
            o.extend(words.as_bytes()); o
        };
        let library = |all: &[Vec<u8>]| {
            let mut l = b"!<arch>\n".to_vec();
            let index = [0u8; 4];
            l.extend(format!("{:<48}{:<10}`\n", "/", index.len()).bytes()); l.extend(index);
            for (i, o) in all.iter().enumerate() { l.extend(format!("{:<48}{:<10}`\n", format!("{i}.o/"), o.len()).bytes()); l.extend(o); if o.len() % 2 == 1 { l.push(b'\n'); } }
            l
        };
        let is = |name: &str, data: &[u8]| { let f = dir.join(name); fs::write(&f, data).unwrap(); names_a_place(&f) };
        let plain = object(" /DEFAULTLIB:extra /EXPORT:a ");
        let mut seen = vec![is("plain.rlib", &library(&[plain.clone(), plain.clone()])), is("plain.o", &plain)];
        for (i, w) in [" /DEFAULTLIB:C:/x/extra.lib ", " /DefaultLib:\"libs\\extra.lib\" "].iter().enumerate() {
            seen.extend([is(&format!("{i}.rlib"), &library(&[plain.clone(), object(w)])), is(&format!("{i}.o"), &object(w))]);
        }
        // Nobody can say what is in there.
        seen.push(is("cut.rlib", b"!<thin>\n"));
        fs::remove_dir_all(&dir).unwrap();
        assert_eq!(seen, [false, false, true, true, true, true, true]);
    }

    /// A library with one object of another compiler, whose content is all that tells it from the next one, and an index without a name.
    fn library(text: &str) -> Vec<u8> { [b"!<arch>\n", format!("{:<48}{:<10}`\n", "/", 4).as_bytes(), &[0; 4], format!("{:<48}{:<10}`\n", "a.obj/", text.len()).as_bytes(), text.as_bytes()].concat() }

    #[test]
    fn a_library_is_read_again_when_it_is_another_one() {
        let dir = std::env::temp_dir().join(format!("{}-contents-{}", crate::name::NAME, std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let (one, two, third) = (dir.join("one.lib"), dir.join("two.lib"), dir.join("third.lib"));
        let time = std::time::SystemTime::now() - std::time::Duration::from_secs(3600);
        let write = |f: &Path, text: &str| { fs::write(f, library(text)).unwrap(); state::set_time(f, time).unwrap(); };
        let is_known = |f: &Path| KNOWN.lock().unwrap().contains_key(&*f.to_string_lossy());
        write(&one, "aaaa");
        write(&two, "aaaa");
        let first = content(&one).unwrap();
        // Written just now: it may be written again in the same moment, with the same size and time.
        assert!(!is_known(&one));
        write(&one, "bbbb");
        let second = content(&one).unwrap();
        assert_ne!(first, second);
        std::thread::sleep(std::time::Duration::from_millis(2200));
        {
            let _known = Contents::of(&dir);
            assert_eq!((content(&one), content(&two)), (Some(second), Some(first)));
            assert!(is_known(&one) && is_known(&two));
            // The same size and the same time as before, written in place, and another file that takes the name.
            write(&two, "cccc");
            assert_ne!(content(&two), Some(first));
        }
        // The next link knows it from the folder, but no longer when another file lies there.
        KNOWN.lock().unwrap().clear();
        let _known = Contents::of(&dir);
        assert!(is_known(&one));
        assert_eq!(content(&one), Some(second));
        write(&third, "dddd");
        fs::rename(&third, &one).unwrap();
        assert_ne!(content(&one), Some(second));
        // Notes of another version, or broken ones, count for nothing.
        for text in ["", "0\n", "1\n1\t2\n", "1\nx\ty\tz\t1\tq\n"] { fs::write(dir.join(CONTENTS), text).unwrap(); assert!(Contents::of(&dir).before.is_empty()); }
        fs::remove_dir_all(&dir).unwrap();
    }
}
