//! What runs at the start of a program, and whether it is in the program at all. An object of a library is taken when somebody asks for one of its names. `symbols.o`, which rustc writes for each program, names whatever Rust
//! has for the start, so that is always there. Of the rest (C++ with a variable that begins with the value of a function, a table of C for the start or for threads) the linker finds out whether it is taken, and here the same is
//! found out without it: from which names such an object is reached ([`Woken::asked`]), and which names a program asks for ([`reached`]).

use crate::coff;
use crate::objects::hash64;
use crate::state;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

/// An object, with its names as hashes.
#[derive(Default)]
pub struct Member { /** Names that nobody else may give. */ gives: Vec<u64>, /** Those for which another one of the same name will do. */ others: Vec<u64>, /** What it asks for and cannot do without. */ asks: Vec<u64>, /** Of one that has something for the start, for the end or for threads: the names that only it gives. */ starts: Option<Vec<String>> }

impl Member {
    pub fn of(o: &coff::Object) -> Self {
        let (any, weak): (HashSet<&str>, HashSet<&str>) = (o.any.iter().map(String::as_str).collect(), o.weak.iter().map(String::as_str).collect());
        let hash = |n: &str| hash64(n.as_bytes());
        let (others, gives): (Vec<_>, Vec<_>) = o.gives.iter().map(|g| g.0.as_str()).partition(|n| any.contains(n));
        // The linker is told to look for a name as well.
        let words = crate::once::linker_words(&o.asks);
        let told = words.iter().filter_map(|w| w.split_once(':')).filter(|w| w.0.get(1..).is_some_and(|f| f.eq_ignore_ascii_case("include"))).map(|w| hash(w.1));
        Self { asks: o.wants.iter().filter(|n| !weak.contains(n.as_str())).map(|n| hash(n)).chain(told).collect(), starts: (!o.starts.is_empty()).then(|| gives.iter().map(|n| (*n).to_owned()).collect()), gives: gives.into_iter().map(hash).collect(), others: others.into_iter().map(hash).collect() }
    }
}

/// The objects of a library. `None`: it cannot be read.
fn members(file: &Path) -> Option<Vec<Member>> {
    let d = fs::read(file).ok()?;
    if coff::is_resource(&d) { return Some(Vec::new()); }
    coff::members(&d)?.into_iter().map(|(_, m)| Some(Member::of(&coff::read(m)?))).collect()
}

/// An object that has something for the start and that `symbols.o` does not name.
pub struct Woken { pub names: Vec<String>, /** Whoever asks for one of these gets it, in the end. */ pub asked: HashSet<u64> }

/// All of them in these libraries. The second value: names by which one of them, or what leads to it, could be taken as well as something else, so that nobody can say which.
/// `first`: what `symbols.o` names. `None`: a library cannot be read, or `is_busy`.
pub fn woken(files: &[PathBuf], first: &HashSet<&str>, is_busy: &dyn Fn() -> bool) -> Option<(Vec<Woken>, HashSet<u64>)> {
    let is_open = |m: &Member| m.starts.as_ref().is_some_and(|names| !names.iter().any(|n| first.contains(n.as_str())));
    // Most programs have none, and then nothing more is read.
    let mut is_any = false;
    for some in files.chunks(32) {
        if is_busy() { return None; }
        for l in state::for_each(some, |f| {
            let d = fs::read(f).ok()?;
            if coff::is_resource(&d) { return Some(false); }
            Some(coff::members(&d)?.into_iter().filter(|(_, m)| coff::starts_something(m)).map(|(_, m)| Some(is_open(&Member::of(&coff::read(m)?)))).collect::<Option<Vec<_>>>()?.contains(&true))
        }) { is_any |= l?; }
    }
    if !is_any { return Some((Vec::new(), HashSet::new())); }
    let mut all: Vec<Member> = Vec::new();
    for some in files.chunks(32) {
        if is_busy() { return None; }
        for l in state::for_each(some, |f| members(f)) { all.extend(l?); }
    }
    let givers = givers(&all);
    let mut askers: Vec<(usize, usize)> = all.iter().enumerate().flat_map(|(i, m)| m.asks.iter().filter_map(|n| givers.get(n).copied().flatten()).map(move |g| (g, i))).collect();
    askers.sort_unstable();
    let (mut out, mut unclear) = (Vec::new(), HashSet::new());
    for (i, m) in all.iter().enumerate().filter(|(_, m)| is_open(m)) {
        let (mut seen, mut todo, mut asked) = (HashSet::from([i]), vec![i], HashSet::new());
        while let Some(i) = todo.pop() {
            let (sure, other): (Vec<u64>, Vec<u64>) = all[i].gives.iter().partition(|n| givers.get(n).copied().flatten() == Some(i));
            asked.extend(sure);
            unclear.extend(other.iter().chain(&all[i].others));
            let from = askers.partition_point(|a| a.0 < i);
            for (_, a) in askers[from..].iter().take_while(|a| a.0 == i) { if seen.insert(*a) { todo.push(*a); } }
        }
        out.push(Woken { names: m.starts.clone().unwrap_or_default(), asked });
    }
    // Somebody in there asks for one of those already.
    if all.iter().any(|m| m.asks.iter().any(|n| unclear.contains(n))) { unclear.insert(EVERYBODY); }
    Some((out, unclear))
}
/// Stands among the names that are not clear when a library asks for one of them.
const EVERYBODY: u64 = 0;

/// Who gives a name. `None`: several do, or another one would do as well.
fn givers(all: &[Member]) -> HashMap<u64, Option<usize>> {
    let mut givers: HashMap<u64, Option<usize>> = HashMap::new();
    for (i, m) in all.iter().enumerate() {
        for n in &m.gives { givers.entry(*n).and_modify(|g| if *g != Some(i) { *g = None; }).or_insert(Some(i)); }
        for n in &m.others { givers.insert(*n, None); }
    }
    // The other way round it could have been put back.
    for m in all { for n in &m.others { givers.insert(*n, None); } }
    givers
}

/// What a program asks for with certainty: its own objects, and those of the project's libraries that are taken for them.
pub fn reached(call: &[Member], libraries: &[Member]) -> HashSet<u64> {
    let mut givers = givers(libraries);
    // What an object of the call gives nobody looks for in a library.
    for m in call { for n in m.gives.iter().chain(&m.others) { givers.insert(*n, None); } }
    let mut out: HashSet<u64> = HashSet::new();
    let mut todo: Vec<u64> = call.iter().flat_map(|m| m.asks.iter().copied()).collect();
    let mut taken = HashSet::new();
    while let Some(n) = todo.pop() {
        if !out.insert(n) { continue; }
        if let Some(g) = givers.get(&n).copied().flatten() && taken.insert(g) { todo.extend(&libraries[g].asks); }
    }
    out
}

/// What the packages of a link have for the start that nobody names, kept from one link to the next.
#[derive(Default, Serialize, Deserialize)]
struct Known { /** These packages. */ key: String, /** What of them `symbols.o` named. */ named: Vec<String>, count: usize, asked: HashSet<u64>, unclear: HashSet<u64> }

/// A link in place begins from the program of the last one, and Microsoft's linker keeps every object that was ever in it, asked for or not. That is seen only when such an object has something for the start or the end. So this
/// says in a word by what those objects come into the program, and in which order. As long as the word stays the same they are in it, or not, as in a link from nothing. `None`: a link in place cannot say that here.
///
/// Why that is enough: `known` has every name that leads to such an object, through whatever library. So the linker takes an object that gives one of them only when it is asked for by an object that is in here with the same
/// words, and everything else that is asked for changes nothing about when that is.
/// * `objects`: the names of the project's objects in the order in which the linker gets them here. That is another one than rustc's.
/// * `apart`: libraries whose objects the linker gets one by one, so that all of them are in the program.
pub fn word(args: &[String], dir: &Path, note: &Path, natives: &dyn Fn(&[u8]) -> Vec<PathBuf>, objects: &[String], apart: &[String]) -> Option<String> {
    let _t = state::timed("what runs at the start", "");
    let stem = |f: &Path| { let s = f.file_stem().unwrap_or_default().to_string_lossy().into_owned(); s.strip_prefix("lib").map(str::to_owned).unwrap_or(s) };
    let of = |kind: &str| args.iter().map(PathBuf::from).filter(|f| f.extension().is_some_and(|e| e == kind)).collect::<Vec<_>>();
    let (own, mut files): (Vec<PathBuf>, Vec<PathBuf>) = of("rlib").into_iter().partition(|f| dir.parent().is_some_and(|d| d.join(stem(f)).join("state.json").is_file()));
    files.extend(natives(&[]));
    let call: Vec<(String, Vec<u8>)> = of("o").into_iter().map(|f| Some((f.file_name()?.to_str()?.to_owned(), fs::read(&f).ok()?))).collect::<Option<_>>()?;
    let first: Vec<String> = match call.first() { Some((n, d)) if n == "symbols.o" => coff::read(d)?.wants, _ => Vec::new() };
    let first: HashSet<&str> = first.iter().map(String::as_str).collect();
    // Some libraries that are no package rustc writes anew for each link, into another folder every time. So those count by name and content.
    let marks: String = files.iter().map(|f| if f.extension().is_some_and(|e| e == "rlib") { Some(format!("{} {:?}\n", f.display(), state::stamp(f)?)) } else { Some(crate::once::of_native(f).ok()? + "\n") }).collect::<Option<_>>()?;
    let key = format!("{:x}", hash64(marks.as_bytes()));
    let known = fs::read(note).ok().and_then(|b| serde_json::from_slice::<Known>(&b).ok()).filter(|k| k.key == key && k.named.iter().all(|n| first.contains(n.as_str())));
    let known = if let Some(k) = known { k } else {
        // Libraries that an object names by itself.
        let mut more = files.clone();
        let mut from = 0;
        while from < more.len() {
            let texts = state::for_each(&more[from..], |f| { let d = fs::read(f).ok()?; if coff::is_resource(&d) { return Some(Vec::new()); } Some(coff::members(&d)?.into_iter().flat_map(|(_, m)| { let mut t = coff::words(m); t.push(b' '); t }).collect::<Vec<u8>>()) });
            from = more.len();
            for t in texts { for f in natives(&t?) { if !more.contains(&f) { more.push(f); } } }
        }
        let (all, unclear) = woken(&more, &first, &|| false)?;
        let named = named(&more, &first)?;
        let k = Known { key, named, count: all.len(), asked: all.into_iter().flat_map(|w| w.asked).collect(), unclear };
        state::write_atomic(note, &serde_json::to_vec(&k).ok()?).ok()?;
        k
    };
    if known.unclear.contains(&EVERYBODY) { return None; }
    let read = state::for_each(&own, |f| {
        let d = fs::read(f).ok()?;
        let all = coff::members(&d)?;
        // Nothing that leads anywhere, and nothing of its own.
        if known.count == 0 && !all.iter().any(|(_, m)| coff::starts_something(m)) { return Some(Vec::new()); }
        all.into_iter().map(|(_, m)| Some(Member::of(&coff::read(m)?))).collect::<Option<Vec<Member>>>()
    }).into_iter().collect::<Option<Vec<_>>>()?;
    // Of the project's own ones nothing is known before the link.
    if read.iter().flatten().any(|m| m.starts.as_ref().is_some_and(|names| !names.iter().any(|n| first.contains(n.as_str())))) { return None; }
    if known.count == 0 { return Some("-".into()); }
    let mut asked = known.asked;
    if read.iter().flatten().any(|m| m.gives.iter().chain(&m.others).any(|n| asked.contains(n))) { return None; }
    loop {
        let before = asked.len();
        for m in read.iter().flatten() { if m.asks.iter().any(|n| asked.contains(n)) { asked.extend(&m.gives); } }
        if asked.len() == before { break; }
    }
    let unclear: HashSet<u64> = known.unclear.iter().copied().chain(read.iter().flatten().filter(|m| m.gives.iter().any(|n| asked.contains(n))).flat_map(|m| m.others.iter().copied())).collect();
    let call: Vec<(String, Member)> = call.into_iter().map(|(n, d)| Some((n, Member::of(&coff::read(&d)?)))).collect::<Option<_>>()?;
    if call.iter().map(|c| &c.1).chain(read.iter().flatten()).any(|m| m.asks.iter().any(|n| unclear.contains(n))) || call.iter().any(|c| c.1.gives.iter().chain(&c.1.others).any(|n| asked.contains(n))) { return None; }
    // With one alone the order in which it is asked for says nothing.
    let of = |m: &Member| { let mut seen = HashSet::new(); let mut l: Vec<u64> = m.asks.iter().copied().filter(|n| asked.contains(n) && seen.insert(*n)).collect(); if known.count == 1 { l.sort_unstable(); } l };
    let line = |all: Vec<&Member>| { let mut seen = HashSet::new(); let mut l: Vec<u64> = all.into_iter().flat_map(&of).filter(|n| seen.insert(*n)).collect(); if known.count == 1 { l.sort_unstable(); } l };
    let as_called = line(call.iter().map(|c| &c.1).collect());
    let by_name: BTreeMap<String, &Member> = call.iter().map(|(n, m)| (crate::inplace::part_name(n).unwrap_or_else(|| n.clone()), m)).collect();
    if line(objects.iter().map(|n| by_name.get(n).copied()).collect::<Option<Vec<_>>>()?) != as_called { return None; }
    let mut text = format!("{} {as_called:x?}\n", known.key);
    for (f, l) in own.iter().zip(&read) {
        let mut lines: Vec<String> = l.iter().filter_map(|m| { let mut g: Vec<u64> = m.gives.iter().copied().filter(|n| asked.contains(n)).collect(); g.sort_unstable(); let a = of(m); (!a.is_empty()).then(|| format!("{g:x?} {a:x?}\n")) }).collect();
        if !lines.is_empty() && apart.contains(&f.file_stem()?.to_str()?.to_owned()) { return None; }
        lines.sort_unstable();
        text += &format!("{}\n{}", f.display(), lines.concat());
    }
    text += &marks;
    Some(format!("{:x}", hash64(text.as_bytes())))
}

/// What `symbols.o` names of the objects that have something for the start.
fn named(files: &[PathBuf], first: &HashSet<&str>) -> Option<Vec<String>> {
    let mut out = Vec::new();
    for l in state::for_each(files, |f| {
        let d = fs::read(f).ok()?;
        if coff::is_resource(&d) { return Some(Vec::new()); }
        coff::members(&d)?.into_iter().filter(|(_, m)| coff::starts_something(m)).map(|(_, m)| Some(Member::of(&coff::read(m)?).starts.unwrap_or_default().into_iter().filter(|n| first.contains(n.as_str())).collect::<Vec<_>>())).collect::<Option<Vec<_>>>().map(|l| l.concat())
    }) { out.extend(l?); }
    Some(out)
}
