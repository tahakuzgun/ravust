//! Writes other line numbers into finished machine code.
//!
//! A crate that has compiled a generic function of another one for itself holds that function's lines: in the line tables of the debug
//! information, in its list of inlined functions, and in the `Location` behind every panic. When the function only moves, these numbers are all
//! that rustc would write differently, together with the checksum of the source file and those of the sections. So they are written into the
//! finished library. Whatever this code does not know leads to `None`, and then the crate is compiled.

use crate::objects::{self, Sources};
use std::collections::{BTreeMap, HashMap, HashSet};

/// Stands for "nobody can say where these lines went".
pub const BARRED: i32 = i32::MAX;

/// Where the visible code of a source file went.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Moved {
    pub file: String,
    /// First and last line of each piece as they were, and by how much it moved.
    pub pieces: Vec<(u32, u32, i32)>,
    /// Kind and bytes of the checksum of the new text.
    pub sum: (u8, Vec<u8>),
}

impl Moved {
    pub fn line(&self, old: u32) -> Option<u32> {
        let mut by = None;
        for (_, _, b) in self.pieces.iter().filter(|p| (p.0..=p.1).contains(&old)) {
            if *b == BARRED || by.is_some_and(|x| x != *b) { return None; }
            by = Some(*b);
        }
        // Larger numbers mean something else in the tables.
        old.checked_add_signed(by?).filter(|l| old > 0 && *l > 0 && *l < 0xf0_0000)
    }
}

/// `Err`: more than one of the files could be meant.
pub type Find<'a> = &'a dyn Fn(&str) -> Result<Option<&'a Moved>, ()>;

/// The same list with the new lines. `None` when one of them is not known.
pub fn follow(sources: &Sources, find: Find<'_>) -> Option<Sources> {
    sources.iter().map(|(f, l)| Some((f.clone(), match find(f).ok()? { Some(m) => l.iter().map(|l| m.line(*l)).collect::<Option<_>>()?, None => l.clone() }))).collect()
}

fn word(d: &[u8], at: usize) -> Option<u32> { Some(u32::from_le_bytes(d.get(at..at + 4)?.try_into().ok()?)) }
fn half(d: &[u8], at: usize) -> Option<usize> { Some(u16::from_le_bytes(d.get(at..at + 2)?.try_into().ok()?).into()) }
fn size(d: &[u8], at: usize) -> Option<usize> { usize::try_from(word(d, at)?).ok() }

/// Name, content and relocations of a section: where they lie in the file.
struct Section { name: Vec<u8>, at: usize, len: usize, relocations: Vec<(usize, usize, usize)> }

/// The parts of a COFF object, in either of its two forms.
struct Object { sections: Vec<Section>, /** For each symbol the number of its section. */ symbols: HashMap<usize, usize>, /** Where the checksum of a section stands. */ sums: HashMap<usize, usize> }

impl Object {
    fn of(o: &[u8]) -> Option<Self> {
        let big = o.starts_with(&[0, 0, 0xff, 0xff]);
        if !big && !o.starts_with(&[0x64, 0x86]) { return None; }
        let (count, table, symbols, each) = if big { (size(o, 44)?, 56, (size(o, 48)?, size(o, 52)?), 20) } else { (half(o, 2)?, 20 + half(o, 16)?, (size(o, 8)?, size(o, 12)?), 18) };
        let strings = symbols.0 + symbols.1 * each;
        let mut sections = Vec::new();
        for i in 0..count {
            let h = o.get(table + i * 40..table + i * 40 + 40)?;
            let short = h[..8].split(|c| *c == 0).next()?;
            let name = if let Some(n) = short.strip_prefix(b"/") { o.get(strings + std::str::from_utf8(n).ok()?.parse::<usize>().ok()?..)?.split(|c| *c == 0).next()?.to_vec() } else { short.to_vec() };
            let (len, at) = (size(h, 16)?, size(h, 20)?);
            // Without content there is nothing to look at.
            let (at, len) = if at == 0 { (0, 0) } else { (at, len) };
            o.get(at..at + len)?;
            let (mut first, mut n) = (size(h, 24)?, half(h, 32)?);
            if n == 0xffff && word(h, 36)? & 0x0100_0000 != 0 { n = size(o, first)?.checked_sub(1)?; first += 10; }
            let relocations = (0..n).map(|r| { let r = first + r * 10; Some((size(o, r)?, size(o, r + 4)?, half(o, r + 8)?)) }).collect::<Option<_>>()?;
            sections.push(Section { name, at, len, relocations });
        }
        let (mut of, mut sums, mut i) = (HashMap::new(), HashMap::new(), 0);
        while i < symbols.1 {
            let at = symbols.0 + i * each;
            let s = o.get(at..at + each)?;
            let section = if big { size(s, 12)? } else { half(s, 12)? };
            let (class, more) = (s[each - 2], usize::from(s[each - 1]));
            if (1..=count).contains(&section) {
                of.insert(i, section - 1);
                if class == 3 && more > 0 && word(s, 8)? == 0 { sums.insert(section - 1, at + each + 8); }
            }
            i += 1 + more;
        }
        Some(Self { sections, symbols: of, sums })
    }
}

/// The checksum of a section, as LLVM writes it.
fn checksum(data: &[u8]) -> u32 {
    static TABLE: std::sync::OnceLock<[u32; 256]> = std::sync::OnceLock::new();
    let table = TABLE.get_or_init(|| { let mut t = [0; 256]; for (i, t) in (0u32..).zip(t.iter_mut()) { *t = (0..8).fold(i, |c, _| if c & 1 == 1 { c >> 1 ^ 0xedb8_8320 } else { c >> 1 }); } t });
    data.iter().fold(0, |c, b| c >> 8 ^ table[(c as u8 ^ b) as usize])
}

/// Parts of a `.debug$S` section: kind, where the content begins, its length.
fn tables(o: &[u8], s: &Section) -> Option<Vec<(u32, usize, usize)>> {
    if s.len == 0 { return Some(Vec::new()); }
    if word(o, s.at)? != 4 { return None; }
    let (mut at, end, mut out) = (4, s.len, Vec::new());
    while at + 8 <= end {
        let (kind, len) = (word(o, s.at + at)?, size(o, s.at + at + 4)?);
        if at + 8 + len > end { return None; }
        out.push((kind, s.at + at + 8, len));
        at = (at + 8 + len).next_multiple_of(4);
    }
    Some(out)
}

/// Name, number, and the place of the checksum with its length and kind, for every source file an object names.
fn files(o: &[u8], object: &Object) -> Option<Vec<(String, u32, usize, usize, u8)>> {
    let (mut strings, mut list) = (None, None);
    for s in object.sections.iter().filter(|s| s.name == b".debug$S") {
        for (kind, at, len) in tables(o, s)? {
            let place = match kind { 0xf3 => &mut strings, 0xf4 => &mut list, _ => continue };
            // One of each belongs to the whole object.
            if place.replace((at, len)).is_some() { return None; }
        }
    }
    let (Some((names, long)), Some((list, len))) = (strings, list) else { return Some(Vec::new()) };
    let (mut at, mut out) = (0, Vec::new());
    while at + 6 <= len {
        let name = size(o, list + at)?;
        if name >= long { return None; }
        let name = objects::tidy(o.get(names + name..names + long)?.split(|c| *c == 0).next()?);
        let (n, kind) = (usize::from(*o.get(list + at + 4)?), *o.get(list + at + 5)?);
        if at + 6 + n > len { return None; }
        out.push((name, u32::try_from(at).ok()?, list + at + 6, n, kind));
        at = (at + 6 + n).next_multiple_of(4);
    }
    Some(out)
}

/// The checksums of the source files a library was made from.
pub fn sums(rlib: &[u8]) -> Option<BTreeMap<String, (u8, Vec<u8>)>> {
    let mut all = BTreeMap::new();
    for (at, len) in members(rlib)? {
        let o = rlib.get(at..at + len)?;
        for (name, _, at, n, kind) in files(o, &Object::of(o)?)? { all.insert(name, (kind, o.get(at..at + n)?.to_vec())); }
    }
    Some(all)
}

/// Where the objects of a library lie. `None` when something else is in it.
fn members(rlib: &[u8]) -> Option<Vec<(usize, usize)>> {
    if rlib.get(..8)? != b"!<arch>\n" { return None; }
    let (mut at, mut out) = (8, Vec::new());
    while at < rlib.len() {
        let h = rlib.get(at..at + 60)?;
        let len: usize = std::str::from_utf8(&h[48..58]).ok()?.trim().parse().ok()?;
        if h.starts_with(b"/ ") || h.starts_with(b"// ") || h.starts_with(b"lib.rmeta") { } else if objects::is_object(rlib.get(at + 60..at + 60 + len)?) { out.push((at + 60, len)); } else { return None; }
        at += 60 + len + (len & 1);
    }
    Some(out)
}

/// Writes the new lines into every object of a library. The size of everything stays. `names`: the last part of the names of the files that
/// moved, `known`: all lines that the library holds.
pub fn write(rlib: &mut [u8], names: &[&str], known: &Sources, find: Find<'_>) -> Option<()> {
    let names: Vec<_> = names.iter().map(|n| memchr::memmem::Finder::new(n.as_bytes())).collect();
    let mut found = Sources::new();
    for (at, len) in members(rlib)? {
        let o = rlib.get_mut(at..at + len)?;
        // Reading all tables of a large library takes longer than looking for a name.
        if !names.iter().any(|n| n.find(o).is_some()) { continue; }
        for (f, l) in object(o, find)? { found.entry(f).or_default().extend(l); }
    }
    // An object that was left out has none of these lines.
    let ours = known.iter().filter_map(|(f, l)| match find(f) { Ok(None) => None, Ok(Some(_)) => Some(Some((f, l))), Err(()) => Some(None) }).collect::<Option<BTreeMap<_, _>>>()?;
    (ours == found.iter().collect()).then_some(())
}

/// Returns the lines of before in the files that moved.
fn object(o: &mut [u8], find: Find<'_>) -> Option<Sources> {
    let before = objects::sources_of(o)?;
    let mut held = Sources::new();
    for (f, l) in &before { if find(f).ok()?.is_some() { held.insert(f.clone(), l.clone()); } }
    if held.is_empty() { return Some(held); }
    let after = follow(&before, find)?;
    let parts = Object::of(o)?;
    // LLVM's own form of the code, and the tables of a coverage or profile build, hold lines of their own.
    if parts.sections.iter().any(|s| [&b".llvm"[..], b"__llvm", b".lcov", b".lprf"].iter().any(|n| s.name.starts_with(n))) { return None; }
    let mut new: Vec<(usize, Vec<u8>)> = Vec::new();
    let mut ours: HashMap<u32, &Moved> = HashMap::new();
    for (name, number, at, len, kind) in files(o, &parts)? {
        let Some(m) = find(&name).ok()? else { continue };
        if m.sum.0 != kind || m.sum.1.len() != len { return None; }
        new.push((at, m.sum.1.clone()));
        ours.insert(number, m);
    }
    for s in parts.sections.iter().filter(|s| s.name == b".debug$S") {
        for (kind, at, len) in tables(o, s)? {
            if kind == 0xf2 {
                let columns = if half(o, at + 6)? & 1 == 1 { 12 } else { 8 };
                let mut i = 12;
                while i + 12 <= len {
                    let (file, n, whole) = (word(o, at + i)?, size(o, at + i + 4)?, size(o, at + i + 8)?);
                    if whole != 12 + n * columns || i + whole > len { return None; }
                    if let Some(m) = ours.get(&file) {
                        for l in 0..n {
                            let place = at + i + 12 + l * 8 + 4;
                            let was = word(o, place)?;
                            // These two say that a step belongs to no line.
                            if matches!(was & 0xff_ffff, 0xfe_efee | 0xf0_0f00) { continue; }
                            new.push((place, (was & 0xff00_0000 | m.line(was & 0xff_ffff)?).to_le_bytes().to_vec()));
                        }
                    }
                    i += whole;
                }
            } else if kind == 0xf6 {
                let more = word(o, at)? == 1;
                let mut i = 4;
                while i + 12 <= len {
                    if let Some(m) = ours.get(&word(o, at + i + 4)?) { new.push((at + i + 8, m.line(word(o, at + i + 8)?)?.to_le_bytes().to_vec())); }
                    i += 12;
                    if more { i += 4 + 4 * size(o, at + i)?; }
                }
            }
        }
    }
    // The name of a file stands alone in a section when a `Location` points to it, with a zero behind it. A text with the same letters that is
    // meant for something else has none.
    let mut paths: HashMap<usize, &Moved> = HashMap::new();
    for (i, s) in parts.sections.iter().enumerate().filter(|(_, s)| s.name.starts_with(b".rdata")) {
        let d = o.get(s.at..s.at + s.len)?;
        let text = d.strip_suffix(&[0]).unwrap_or(d);
        if text.len() < 1000 && text.ends_with(b".rs") && !text.contains(&0) && let Some(m) = find(&objects::tidy(text)).ok()? {
            if text.len() == d.len() { return None; }
            paths.insert(i, m);
        }
    }
    let mut touched = HashSet::new();
    for s in parts.sections.iter().filter(|s| !s.name.starts_with(b".debug")) {
        for (at, symbol, kind) in &s.relocations {
            let Some((name, m)) = parts.symbols.get(symbol).and_then(|x| Some((x, paths.get(x)?))) else { continue };
            let d = o.get(s.at..s.at + s.len)?;
            // A pointer to the name, its length, line and column, and nothing else.
            if !s.name.starts_with(b".rdata") || s.len != 24 || *at != 0 || *kind != 1 || s.relocations.len() != 1 || d[..8] != [0; 8] || d[8..16] != (parts.sections[*name].len as u64 - 1).to_le_bytes() { return None; }
            new.push((s.at + 16, m.line(word(d, 16)?)?.to_le_bytes().to_vec()));
        }
    }
    let mut order: Vec<usize> = (0..parts.sections.len()).filter(|i| parts.sections[*i].len > 0).collect();
    order.sort_by_key(|i| parts.sections[*i].at);
    for (at, _) in &new {
        let i = *order.get(order.partition_point(|i| parts.sections[*i].at <= *at).checked_sub(1)?)?;
        if parts.sections[i].at + parts.sections[i].len <= *at { return None; }
        touched.insert(i);
    }
    for i in &touched { let s = &parts.sections[*i]; if let Some(at) = parts.sums.get(i) && size(o, *at - 8)? != s.len { return None; } }
    for (at, b) in new { o.get_mut(at..at + b.len())?.copy_from_slice(&b); }
    for i in touched { let s = &parts.sections[i]; if let Some(at) = parts.sums.get(&i) { let c = checksum(&o[s.at..s.at + s.len]); o[*at..at + 4].copy_from_slice(&c.to_le_bytes()); } }
    objects::stamp_anew(o);
    // Read again with the code that finds the users of a line: nothing of before may be left.
    (objects::sources_of(o)? == after).then_some(held)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use std::path::Path;
    use std::process::Command;

    const BASE: &str = r#"
pub fn plain(x: usize) -> usize {
    // 1
    x + 1
}
pub fn generic<T: Into<usize>>(t: T) -> usize { let n = t.into(); assert!(n < 100, "too large: {n}"); n }
#[inline] pub fn small(x: usize) -> usize {
    x.checked_sub(5).expect("small")
}
#[inline(always)] pub fn tiny(x: usize) -> usize { small(x)
    + 1 }
pub fn each<F: Fn(usize) -> usize>(l: &[usize], f: F) -> usize { let g = |x: &usize| { let y = f(*x); y.checked_mul(2).unwrap() }; l.iter().map(g).sum() }
pub trait Named { fn at(&self) -> String { std::panic::Location::caller().to_string() } fn pick(&self, i: usize) -> u8 { let v: Vec<u8> = vec![1; 3]; v[i] } }
impl Named for u8 {}
"#;
    const USER: &str = "pub fn a(n: usize) -> usize { base::generic(n) + base::each(&[1, 2, n], |x| x + 1) + base::small(n) + base::tiny(n) }\npub fn b() -> Box<dyn base::Named> { Box::new(3u8) }\n";

    /// The library of `USER` that rustc makes with this text below it.
    fn made(at: &Path, base: &str, more: &[&str]) -> (Vec<u8>, Vec<u8>) {
        std::fs::create_dir_all(at.join("out")).unwrap();
        std::fs::write(at.join("base.rs"), base).unwrap();
        std::fs::write(at.join("user.rs"), USER).unwrap();
        for c in ["base", "user"] {
            let o = Command::new("rustc").current_dir(at).args(["--edition=2024", "--crate-type=lib", "--emit=metadata,link", "-Cembed-bitcode=no", "-Cdebuginfo=2", "--crate-name", c, &format!("{c}.rs"), "--out-dir", "out", "--extern", "base=out/libbase.rlib"]).args(more).output().unwrap();
            assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
        }
        let read = |c: &str| { let f = at.join("out").join(format!("lib{c}.rlib")); objects::stamp_file(&f, true).unwrap(); std::fs::read(f).unwrap() };
        (read("base"), read("user"))
    }
    fn objects_of(rlib: &[u8]) -> Vec<Vec<u8>> { members(rlib).unwrap().into_iter().map(|(a, n)| rlib[a..a + n].to_vec()).collect() }

    /// What is written here is what rustc writes, byte for byte.
    #[test]
    #[cfg_attr(not(windows), ignore = "not switched on there yet")]
    fn the_same_as_from_the_compiler() {
        let top = std::env::temp_dir().join(format!("ravust-lines-{}", std::process::id()));
        for (n, more) in [&["-Cdebug-assertions=on"][..], &["-Cdebug-assertions=on", "-Ccodegen-units=1"], &["-Cdebuginfo=1"]].into_iter().enumerate() {
            let at = top.join(n.to_string());
            let (_, was) = made(&at, BASE, more);
            for by in [1usize, 3, 300, 70_000] {
                let (base, is) = made(&at, &BASE.replace("    // 1\n", &format!("    // 1\n{}", "\n".repeat(by))), more);
                let sum = sums(&base).unwrap().into_iter().find(|(f, _)| f.ends_with("base.rs")).unwrap().1;
                let by = i32::try_from(by).unwrap();
                let moved = Moved { file: "base.rs".into(), pieces: (6..=20).map(|l| (l, l, by)).collect(), sum };
                let find = |f: &str| Ok(f.ends_with("base.rs").then_some(&moved));
                assert!(objects_of(&was) != objects_of(&is), "the example itself is wrong");
                let mut now = was.clone();
                let known = objects::of_rlib(&was).unwrap().sources;
                write(&mut now, &["base.rs"], &known, &find).unwrap();
                assert!(write(&mut was.clone(), &["other.rs"], &known, &find).is_none(), "a library that was not looked through");
                let (a, b) = (objects_of(&now), objects_of(&is));
                assert_eq!(a.len(), b.len());
                for (i, (a, b)) in a.iter().zip(&b).enumerate() { assert!(a == b, "{more:?}, {by} lines, object {i}: {} of {} bytes differ, the first at {:?}", a.iter().zip(b).filter(|(a, b)| a != b).count(), a.len(), a.iter().zip(b).position(|(a, b)| a != b)); }
                // A line that nobody can follow: nothing is made of it.
                let barred = Moved { pieces: moved.pieces.iter().map(|p| if p.0 == 6 { (6, 6, BARRED) } else { *p }).collect(), ..moved.clone() };
                assert!(write(&mut was.clone(), &["base.rs"], &known, &|f: &str| Ok(f.ends_with("base.rs").then_some(&barred))).is_none());
                assert!(write(&mut was.clone(), &["base.rs"], &known, &|_: &str| Err(())).is_none());
            }
        }
        let _ = std::fs::remove_dir_all(top);
    }

    #[test]
    fn a_line_goes_one_way() {
        let m = Moved { pieces: vec![(3, 5, 2), (5, 7, 2), (9, 12, -4), (12, 14, 1), (20, 22, BARRED)], ..Moved::default() };
        assert_eq!([0, 2, 3, 5, 7, 8, 9, 12, 13, 21].map(|l| m.line(l)), [None, None, Some(5), Some(7), Some(9), None, Some(5), None, Some(14), None]);
    }
}
