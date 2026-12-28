//! What a link in two images (`once.rs`) has to know of an object file: the names it gives and the names it wants, and whether it has a section
//! that is not in every program.

use std::path::Path;

/// Sections that every program has. A table that is collected in a section of its own (`linkme`) would be cut in two.
const ORDINARY: &[&str] = &[
    ".text", ".textbss", ".rdata", ".data", ".bss", ".pdata", ".xdata", ".idata", ".didat", ".edata", ".tls", ".CRT", ".00cfg", ".fptable", "_RDATA", ".rsrc", ".reloc", ".gfids", ".giats", ".gljmp",
    ".msvcjmc", ".gxfg", ".retplne", ".voltbl", ".debug", ".drectve", ".llvm", ".llvmbc", ".llvmcmd", ".llvm_addrsig", ".chks64", ".rmeta", ".rmeta-link", ".gehcont", ".sxdata",
];

#[derive(Default)]
pub struct Object { /** Those of [`Object::any`] that nobody can write to. */ pub fixed: Vec<String>, /** Where it lies in its library, when the reader says so. */ pub at: usize, /** Each piece it has in the lists for the start: its name, when it has one that is there once and lies in `.CRT$XCU`, and how many functions are in it. */ pub begins: Vec<(Option<String>, usize)>, /** Whether it is a variable or a constant, and not code. */ pub gives: Vec<(String, bool)>, pub wants: Vec<String>, /** Those of them for which it has something else when nobody gives them. */ pub weak: Vec<String>, /** Those it gives for which any other one of the same name will do, as the compiler says: what stands in a header of C. */ pub any: Vec<String>, pub odd: Option<String>, /** Tables of what runs at the start and at the end (`.CRT$...`). */ pub starts: Vec<String>, /** What the object itself asks of the linker. */ pub asks: String }

fn word(d: &[u8], at: usize) -> Option<usize> { Some(u32::from_le_bytes(d.get(at..at + 4)?.try_into().ok()?) as usize) }
fn half(d: &[u8], at: usize) -> Option<usize> { Some(u16::from_le_bytes(d.get(at..at + 2)?.try_into().ok()?) as usize) }
fn text(d: &[u8], at: usize) -> Option<String> { let t = d.get(at..)?; String::from_utf8(t[..memchr::memchr(0, t)?].to_vec()).ok() }

/// An object for this processor, with the ordinary head or the long one. An import (a head of the same kind without a version) is none.
pub fn is_object(d: &[u8]) -> bool { d.starts_with(&[0x64, 0x86]) || d.starts_with(&[0, 0, 0xff, 0xff]) && half(d, 4).is_some_and(|v| v >= 2) }

/// Compiled resources can carry the name of a library.
pub fn is_resource(d: &[u8]) -> bool { d.starts_with(&[0, 0, 0, 0, 0x20, 0, 0, 0]) }

/// How far the list of sections reaches. `None`: this is no object for this processor.
pub fn head(d: &[u8]) -> Option<usize> {
    if !is_object(d) { return None; }
    let (count, head) = if d.starts_with(&[0, 0, 0xff, 0xff]) { (word(d, 44)?, 56) } else { (half(d, 2)?, 20 + half(d, 16)?) };
    Some(head + 40 * count)
}
/// Size and place of what the object asks of the linker. `d` reaches as far as [`head`] says.
pub fn places_of_words(d: &[u8]) -> Vec<(usize, usize)> { sections(d).filter(|s| s.0 == b".drectve").map(|s| (s.1, s.2)).collect() }

/// Name, size and place of each section, without anything else being read. Long names are cut.
fn sections(d: &[u8]) -> impl Iterator<Item = (&[u8], usize, usize)> {
    let big = d.starts_with(&[0, 0, 0xff, 0xff]);
    let (count, head) = if big { (word(d, 44), 56) } else { (half(d, 2), 20 + half(d, 16).unwrap_or(0)) };
    (0..count.unwrap_or(0)).filter_map(move |i| { let at = head + 40 * i; Some((d.get(at..at + 8)?, word(d, at + 16)?, word(d, at + 20)?)) })
}
/// Does it have something for the start or the end of a program, or for its threads? Quicker than to read all of it.
pub fn starts_something(d: &[u8]) -> bool { sections(d).any(|s| s.0.starts_with(b".CRT")) }
/// What the object itself asks of the linker.
pub fn words(d: &[u8]) -> Vec<u8> { sections(d).filter(|s| s.0 == b".drectve").filter_map(|(_, n, from)| d.get(from..from + n)).collect::<Vec<_>>().join(&b' ') }

/// `None`: something in it is not as expected.
pub fn read(d: &[u8]) -> Option<Object> {
    let big = d.starts_with(&[0, 0, 0xff, 0xff]);
    if big && half(d, 6)? != 0x8664 { return None; }
    let (sections, table, count, head, size) = if big { (word(d, 44)?, word(d, 48)?, word(d, 52)?, 56, 20) } else { (half(d, 2)?, word(d, 8)?, word(d, 12)?, 20 + half(d, 16)?, 18) };
    let names = table + count * size;
    let mut o = Object::default();
    let mut code = Vec::with_capacity(sections);
    let mut writable = Vec::with_capacity(sections);
    let mut any = vec![false; sections];
    let mut lists = Vec::new();
    for i in 0..sections {
        let at = head + 40 * i;
        let short = d.get(at..at + 8)?;
        let name = if short[0] == b'/' { text(d, names + std::str::from_utf8(&short[1..]).ok()?.trim_end_matches('\0').parse::<usize>().ok()?)? } else { String::from_utf8_lossy(short).trim_end_matches('\0').to_owned() };
        if !ORDINARY.iter().any(|k| name.strip_prefix(k).is_some_and(|r| r.is_empty() || r.starts_with(['$', '.']))) { o.odd.get_or_insert_with(|| name.clone()); }
        code.push(word(d, at + 36)? & 0x20 != 0);
        writable.push(word(d, at + 36)? & 0x8000_0000 != 0);
        if name.starts_with(".CRT$XC") || name.starts_with(".CRT$XI") { lists.push((i + 1, name == ".CRT$XCU")); o.begins.push((None, word(d, at + 16)? / 8)); }
        if name.starts_with(".CRT") { o.starts.push(name); } else if name == ".drectve" { let (n, from) = (word(d, at + 16)?, word(d, at + 20)?); o.asks.push_str(&String::from_utf8_lossy(d.get(from..from + n)?)); o.asks.push(' '); }
    }
    let mut i = 0;
    while i < count {
        let at = table + i * size;
        let value = word(d, at + 8)?;
        let (section, class, more) = if big { (word(d, at + 12)?, *d.get(at + 18)?, *d.get(at + 19)?) } else { (half(d, at + 12)?, *d.get(at + 16)?, *d.get(at + 17)?) };
        i += 1 + usize::from(more);
        // The section's own symbol says how the linker chooses between several: any, one of the same size or content, the largest.
        if class == 3 && value == 0 && more > 0 && section > 0 && let Some(a) = any.get_mut(section - 1) && word(d, head + 40 * (section - 1) + 36)? & 0x1000 != 0 { *a = matches!(*d.get(at + size + 14)?, 2 | 3 | 4 | 6); }
        // External, and weak.
        if class != 2 && class != 105 { continue; }
        let short = d.get(at..at + 8)?;
        let name = if short[..4] == [0; 4] { text(d, names + word(short, 4)?)? } else { String::from_utf8(short.to_vec()).ok()?.trim_end_matches('\0').to_owned() };
        if section == 0 && value == 0 { if class == 105 { o.weak.push(name.clone()); } o.wants.push(name); } else { if section == 0 || any.get(section - 1) == Some(&true) { if section > 0 && writable.get(section - 1) == Some(&false) { o.fixed.push(name.clone()); } o.any.push(name.clone()); } else if value == 0 && let Some(i) = lists.iter().position(|l| *l == (section, true)) { o.begins[i].0.get_or_insert_with(|| name.clone()); } o.gives.push((name, section == 0 || !code.get(section - 1).copied().unwrap_or(false))); }
    }
    Some(o)
}

/// What an object does, without its debug information, which has the path of the program it was made for: the bytes of its sections, and for each
/// place in them that the linker fills in the kind and the name it refers to.
pub fn code_of(d: &[u8]) -> Option<Vec<u8>> {
    if !d.starts_with(&[0x64, 0x86]) { return None; }
    let (sections, table, count, head) = (half(d, 2)?, word(d, 8)?, word(d, 12)?, 20 + half(d, 16)?);
    let mut out = Vec::new();
    for at in (0..sections).map(|i| head + 40 * i) {
        let name = d.get(at..at + 8)?;
        if name.starts_with(b".debug") { continue; }
        // A long name is only a place in the table of names.
        if name[0] == b'/' { return None; }
        let (size, data, places, n) = (word(d, at + 16)?, word(d, at + 20)?, word(d, at + 24)?, half(d, at + 32)?);
        out.extend_from_slice(name);
        out.extend_from_slice(d.get(at + 36..at + 40)?);
        out.extend_from_slice(if data == 0 { &[] } else { d.get(data..data + size)? });
        for r in (0..n).map(|i| places + 10 * i) {
            out.extend_from_slice(d.get(r..r + 4)?);
            out.extend_from_slice(d.get(r + 8..r + 10)?);
            let s = table + 18 * word(d, r + 4)?;
            let short = d.get(s..s + 8)?;
            out.extend(if short[..4] == [0; 4] { text(d, table + 18 * count + word(short, 4)?)?.into_bytes() } else { short.to_vec() });
            out.push(0);
        }
    }
    let o = read(d)?;
    for n in o.gives.iter().map(|g| &g.0).chain(&o.wants) { out.extend_from_slice(n.as_bytes()); out.push(0); }
    Some(out)
}

/// The objects of a library, one after the other. `None`: it is no library. What is no object for this processor is left out.
pub fn members(d: &[u8]) -> Option<Vec<(usize, &[u8])>> {
    if !d.starts_with(b"!<arch>\n") { return None; }
    let (mut at, mut out) = (8, Vec::new());
    while let Some(h) = d.get(at..at + 60) {
        let size: usize = std::str::from_utf8(&h[48..58]).ok()?.trim().parse().ok()?;
        let part = d.get(at + 60..at + 60 + size)?;
        if !h.starts_with(b"/ ") && !h.starts_with(b"//") && is_object(part) { out.push((at, part)); }
        at += 60 + size + (size & 1);
    }
    Some(out)
}

/// What a library for the linker gives of another one that Windows loads with the program: each name with the file it is in.
pub fn imports(d: &[u8]) -> Vec<(String, String)> {
    let (mut at, mut out) = (8, Vec::new());
    while let Some(h) = d.get(at..at + 60) {
        let Some(size) = std::str::from_utf8(&h[48..58]).ok().and_then(|s| s.trim().parse::<usize>().ok()) else { break };
        if let Some(part) = d.get(at + 60..at + 60 + size) && part.starts_with(&[0, 0, 0xff, 0xff, 0, 0]) && let Some(name) = text(part, 20) && let Some(file) = text(part, 21 + name.len()) { out.push((name, file.to_ascii_lowercase())); }
        at += 60 + size + (size & 1);
    }
    out
}

/// What an object of an import library holds that is only a table of imports (`__IMPORT_DESCRIPTOR_*`, the ends of the tables). Two that hold the
/// same are the same part of a program, whoever made them. The name of the DLL counts without its letters' case, as in Windows.
pub fn import_table(d: &[u8]) -> Option<[u8; 32]> {
    if d.starts_with(&[0, 0, 0xff, 0xff]) { return None; }
    let (sections, table, count, head) = (half(d, 2)?, word(d, 8)?, word(d, 12)?, 20 + half(d, 16)?);
    let name = |at: usize| { let s = d.get(at..at + 8)?; if s[..4] == [0; 4] { text(d, table + count * 18 + word(s, 4)?) } else { Some(String::from_utf8_lossy(s).trim_end_matches('\0').to_owned()) } };
    let mut all = Vec::new();
    // Only there it is the name of the DLL. In the object of one function the same section holds the function's name.
    let is_head = (0..sections).any(|i| d.get(head + 40 * i..head + 40 * i + 8) == Some(b".idata$2"));
    for at in (0..sections).map(|i| head + 40 * i) {
        let section = String::from_utf8_lossy(d.get(at..at + 8)?).trim_end_matches('\0').to_owned();
        if section.starts_with(".debug") || section == ".drectve" && word(d, at + 16)? == 0 { continue; }
        if !section.starts_with(".idata$") { return None; }
        let (size, from) = (word(d, at + 16)?, word(d, at + 20)?);
        let mut data = if from == 0 { vec![0; size] } else { d.get(from..from + size)?.to_vec() };
        // Microsoft's librarian fills the name of the DLL up to an even length, rustc does not.
        if is_head && section == ".idata$6" { data.make_ascii_lowercase(); while data.last() == Some(&0) { data.pop(); } }
        let from = word(d, at + 24)?;
        let mut asks = (0..half(d, at + 32)?).map(|i| { let r = from + 10 * i; let to = table + 18 * word(d, r + 4)?; Some((word(d, r)?, half(d, r + 8)?, name(to)?, if *d.get(to + 16)? == 104 { 0 } else { word(d, to + 8)? })) }).collect::<Option<Vec<_>>>()?;
        asks.sort();
        all.push(format!("{section} {data:?} {asks:?}"));
    }
    if all.is_empty() { return None; }
    all.sort();
    Some(*blake3::hash(all.join("\n").as_bytes()).as_bytes())
}

/// The index of a library: every name, and the place of the object that gives it.
pub fn index(file: &Path) -> Option<Vec<u8>> {
    use std::io::Read;
    let mut f = std::fs::File::open(file).ok()?;
    let mut h = [0; 68];
    f.read_exact(&mut h).ok()?;
    if !h.starts_with(b"!<arch>\n/ ") { return None; }
    let mut d = vec![0; std::str::from_utf8(&h[56..66]).ok()?.trim().parse().ok()?];
    f.read_exact(&mut d).ok()?;
    Some(d)
}
/// Does a library have the second list of names, which is in the order of the alphabet? `rust-lld` goes by it.
pub fn is_sorted(file: &Path) -> bool {
    use std::io::{Read, Seek, SeekFrom};
    let Some(first) = index(file) else { return false };
    let at = 68 + first.len() + (first.len() & 1);
    let mut h = [0; 2];
    std::fs::File::open(file).and_then(|mut f| { f.seek(SeekFrom::Start(at as u64))?; f.read_exact(&mut h) }).is_ok() && h == *b"/ "
}
pub fn entries(index: &[u8]) -> impl Iterator<Item = (&[u8], usize)> {
    let n = |i: usize| index.get(i * 4..i * 4 + 4).and_then(|b| b.try_into().ok()).map_or(0, u32::from_be_bytes) as usize;
    let count = n(0);
    index.get(4 + count * 4..).unwrap_or_default().split(|b| *b == 0).take(count).enumerate().map(move |(i, name)| (name, n(i + 1)))
}

/// The debug information of the types in short: every record that no name of a function needs becomes the same small one (`void`), so that the
/// linker has next to nothing to merge. The records are counted, so each has to stay at its number. What stays: the functions that were inlined,
/// where they belong to, and the names of the types that have them. `None`: another form, for example one that leads to another file.
fn few_types(d: &[u8]) -> Option<Vec<u8>> {
    if word(d, 0)? != 4 { return None; }
    let (mut at, mut all) = (4, Vec::new());
    while at < d.len() { let n = half(d, at)? + 2; all.push(d.get(at..at + n).filter(|r| r.len() >= 4)?); at += n; }
    if all.iter().any(|r| matches!(half(r, 2), Some(0x1515 | 0x1509 | 0x14))) { return None; }
    let owners: std::collections::HashSet<usize> = all.iter().filter(|r| half(r, 2) == Some(0x1602)).filter_map(|r| word(r, 4)?.checked_sub(0x1000)).collect();
    let mut out = vec![4, 0, 0, 0];
    for (i, r) in all.iter().enumerate() {
        let kind = half(r, 2)?;
        if (0x1601..=0x1605).contains(&kind) { out.extend_from_slice(r); continue; }
        let names = match kind { _ if !owners.contains(&i) => None, 0x1504 | 0x1505 => Some((20, true)), 0x1506 => Some((12, true)), 0x1507 => Some((16, false)), _ => None };
        let Some((mut from, sized)) = names else { out.extend([10, 0, 1, 0x10, 3, 0, 0, 0, 0, 0, 0xf2, 0xf1]); continue; };
        // A number below 0x8000 stands there itself, a larger one follows its kind.
        if sized { from += match half(r, from)? { n if n < 0x8000 => 2, 0x8000 => 3, 0x8001 | 0x8002 => 4, 0x8003 | 0x8004 => 6, 0x8009 | 0x800a => 10, _ => return None }; }
        let begin = out.len();
        out.extend([0, 0]);
        out.extend(u16::try_from(kind).ok()?.to_le_bytes());
        // No members, and only a word ahead of the real one.
        out.extend([0, 0]);
        out.extend(u16::try_from(half(r, 6)? | 0x80).ok()?.to_le_bytes());
        out.extend(match kind { 0x1506 => vec![0; 4], 0x1507 => [&r[8..12], &[0; 4]].concat(), _ => vec![0; 12] });
        if sized { out.extend([0, 0]); }
        out.extend_from_slice(r.get(from..)?);
        // The old filling may be too much or too little for the new length; it is cut off behind the last name.
        while out.last().is_some_and(|b| *b >= 0xf1) { out.pop(); }
        while (out.len() - begin) % 4 != 0 { let left = 4 - (out.len() - begin) % 4; out.push(0xf0 | u8::try_from(left).ok()?); }
        let n = u16::try_from(out.len() - begin - 2).ok()?.to_le_bytes();
        out[begin..begin + 2].copy_from_slice(&n);
    }
    Some(out)
}

/// The same object with [`few_types`]. `None`: it has none, or it stays as it is.
fn lean_object(d: &[u8]) -> Option<Vec<u8>> {
    let big = d.starts_with(&[0, 0, 0xff, 0xff]);
    let (sections, table, head) = if big { (word(d, 44)?, word(d, 48)?, 56) } else { (half(d, 2)?, word(d, 8)?, 20 + half(d, 16)?) };
    let mut out = d.get(..head + 40 * sections)?.to_vec();
    let mut found = false;
    let number = |n: usize| u32::try_from(n).ok().map(u32::to_le_bytes);
    for i in 0..sections {
        let at = head + 40 * i;
        let (size, data, places, lines) = (word(d, at + 16)?, word(d, at + 20)?, word(d, at + 24)?, word(d, at + 28)?);
        if lines != 0 { return None; }
        if data != 0 && size != 0 {
            let old = d.get(data..data + size)?;
            let few = if d.get(at..at + 8)? == b".debug$T" { few_types(old) } else { None };
            found |= few.is_some();
            let new = few.as_deref().unwrap_or(old);
            while out.len() % 4 != 0 { out.push(0); }
            let to = out.len();
            out[at + 16..at + 20].copy_from_slice(&number(new.len())?);
            out[at + 20..at + 24].copy_from_slice(&number(to)?);
            out.extend_from_slice(new);
        }
        if places != 0 {
            let mut count = half(d, at + 32)?;
            // More than 65,534: the first one holds the number.
            if count == 0xffff && word(d, at + 36)? & 0x0100_0000 != 0 { count = word(d, places)?; }
            let to = out.len();
            out[at + 24..at + 28].copy_from_slice(&number(to)?);
            out.extend_from_slice(d.get(places..places + 10 * count)?);
        }
    }
    if !found { return None; }
    let (to, field) = (out.len(), if big { 48 } else { 8 });
    out[field..field + 4].copy_from_slice(&number(to)?);
    out.extend_from_slice(d.get(table..)?);
    Some(out)
}

/// The same library, its objects with the names and lines of all functions and without the types of their variables, and without the part that
/// only the compiler reads.
pub fn lean(d: &[u8]) -> Option<Vec<u8>> {
    if !d.starts_with(b"!<arch>\n") { return None; }
    let (mut at, mut out, mut moved, mut lists) = (8, b"!<arch>\n".to_vec(), std::collections::HashMap::new(), Vec::new());
    while let Some(h) = d.get(at..at + 60) {
        let size: usize = std::str::from_utf8(&h[48..58]).ok()?.trim().parse().ok()?;
        let part = d.get(at + 60..at + 60 + size)?;
        let next = at + 60 + size + (size & 1);
        if h.starts_with(b"lib.rmeta") { at = next; continue; }
        moved.insert(at, out.len());
        if h.starts_with(b"/ ") { lists.push(out.len() + 60); }
        let new = if is_object(part) && !h.starts_with(b"/ ") && !h.starts_with(b"//") { lean_object(part) } else { None };
        let new = new.as_deref().unwrap_or(part);
        out.extend_from_slice(&h[..48]);
        out.extend_from_slice(format!("{:<10}", new.len()).as_bytes());
        out.extend_from_slice(&h[58..]);
        out.extend_from_slice(new);
        if new.len() % 2 == 1 { out.push(b'\n'); }
        at = next;
    }
    // Where each object begins now. The second list, which Microsoft's tools write, has its numbers the other way round.
    for (i, l) in lists.into_iter().enumerate() {
        let read = |b: &[u8]| -> Option<usize> { let b = b.try_into().ok()?; Some(if i == 0 { u32::from_be_bytes(b) } else { u32::from_le_bytes(b) } as usize) };
        for n in 0..read(out.get(l..l + 4)?)? {
            let w = l + 4 + 4 * n;
            let to = u32::try_from(*moved.get(&read(out.get(w..w + 4)?)?)?).ok()?;
            out[w..w + 4].copy_from_slice(&if i == 0 { to.to_be_bytes() } else { to.to_le_bytes() });
        }
    }
    Some(out)
}

/// An object without code that gives names their places. A place has to be below 4 GB.
pub fn places(names: &[(&str, u32)]) -> Vec<u8> {
    let (mut table, mut long) = (Vec::with_capacity(names.len() * 18), Vec::new());
    for (name, at) in names {
        let n = name.as_bytes();
        if n.len() <= 8 { table.extend_from_slice(n); table.resize(table.len() + 8 - n.len(), 0); } else {
            table.extend([0; 4]);
            table.extend(u32::try_from(4 + long.len()).unwrap_or(u32::MAX).to_le_bytes());
            long.extend_from_slice(n);
            long.push(0);
        }
        table.extend(at.to_le_bytes());
        // An address that is no part of a section, no type, external.
        table.extend([0xff, 0xff, 0, 0, 2, 0]);
    }
    let mut d = vec![0x64, 0x86, 0, 0, 0, 0, 0, 0];
    d.extend(20u32.to_le_bytes());
    d.extend(u32::try_from(names.len()).unwrap_or(u32::MAX).to_le_bytes());
    d.extend([0; 4]);
    d.extend(table);
    d.extend(u32::try_from(4 + long.len()).unwrap_or(u32::MAX).to_le_bytes());
    d.extend(long);
    d
}

/// Where a program begins that has its packages in an image of its own ([`start`]).
pub const START: &str = concat!(name!(), "_start");

/// What [`start`] calls before the image is there. The image may have places for the same functions, and a program must not take those: they are of no use until it is loaded.
pub const BEFORE: [&str; 5] = ["__imp_LoadLibraryExW", "__imp_GetStdHandle", "__imp_WriteFile", "__imp_FatalAppExitW", "__imp_ExitProcess"];

/// An object with [`START`]: it loads the image, first the one beside the program and then `file`, and goes on to `next`, where the program begins otherwise. Windows could load the image
/// itself, but it looks only beside the program or only in one place, and then a program that was copied does not start, or none does when the store is gone. Without the image it says so and
/// ends with the code that Windows has for a missing library. A program with no place for words shows them in a window. `told`: the C runtime is in the image ([`door`]) and has to be told where
/// these names of the project are, each with its place there.
pub fn start(name: &str, file: &str, next: &str, told: &[(&'static str, &'static str)]) -> Vec<u8> {
    let wide = |s: &str| s.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect::<Vec<u8>>();
    let say = format!("The part of this program that holds its packages cannot be loaded: {name}. {} looked for it beside the program and as {file}. Build the program again, or copy that file too. With {}=0 a program is made in one piece.\n", crate::name::NAME, var!("ONCE"));
    let texts = [wide(name), wide(file), say.clone().into_bytes(), wide(&say)];
    let (mut data, mut at) = (Vec::new(), Vec::new());
    for t in texts { at.push(u32::try_from(data.len()).unwrap_or_default()); data.extend(t); data.resize(data.len().next_multiple_of(8), 0); }
    let [load, handle, write, exit_with, exit] = BEFORE;
    let mut names = vec![START, "", load, handle, write, exit_with, exit, next, ""];
    names.extend(told.iter().flat_map(|t| [t.0, t.1]));
    let (mut code, mut places): (Vec<u8>, Vec<(u32, u32, u16)>) = Default::default();
    // The place of a name, counted from the end of the instruction (`REL32`). In `.rdata` it stands with what has to be added.
    let mut put = |bytes: &[u8], of: Option<(u32, u32)>| {
        code.extend(bytes);
        if let Some((symbol, add)) = of { places.push((code.len() as u32, symbol, 4)); code.extend(add.to_le_bytes()); }
        code.len()
    };
    // sub rsp, 56
    put(&[0x48, 0x83, 0xec, 0x38], None);
    let mut jumps = Vec::new();
    for t in &at[..2] {
        // lea rcx, text; xor edx, edx; xor r8d, r8d; call; test rax, rax; jnz loaded
        put(&[0x48, 0x8d, 0x0d], Some((1, *t))); put(&[0x31, 0xd2, 0x45, 0x31, 0xc0, 0xff, 0x15], Some((2, 0)));
        jumps.push(put(&[0x48, 0x85, 0xc0, 0x0f, 0x85, 0, 0, 0, 0], None));
    }
    // mov ecx, STD_ERROR_HANDLE; call; lea rdx, [rax - 1]; cmp rdx, -3; ja window
    put(&[0xb9, 0xf4, 0xff, 0xff, 0xff, 0xff, 0x15], Some((3, 0)));
    let none = put(&[0x48, 0x8d, 0x50, 0xff, 0x48, 0x83, 0xfa, 0xfd, 0x77, 0], None);
    // mov rcx, rax; lea rdx, text; mov r8d, length; lea r9, [rsp + 40]; mov qword [rsp + 32], 0; call; test eax, eax; jnz end
    put(&[0x48, 0x89, 0xc1, 0x48, 0x8d, 0x15], Some((1, at[2])));
    put(&[0x41, 0xb8], None); put(&(say.len() as u32).to_le_bytes(), None);
    put(&[0x4c, 0x8d, 0x4c, 0x24, 0x28, 0x48, 0xc7, 0x44, 0x24, 0x20, 0, 0, 0, 0, 0xff, 0x15], Some((4, 0)));
    let said = put(&[0x85, 0xc0, 0x75, 0], None);
    // window: xor ecx, ecx; lea rdx, text; call
    let window = put(&[], None);
    put(&[0x31, 0xc9, 0x48, 0x8d, 0x15], Some((1, at[3]))); put(&[0xff, 0x15], Some((5, 0)));
    // end: mov ecx, STATUS_DLL_NOT_FOUND; call
    let end = put(&[], None);
    put(&[0xb9, 0x35, 0x01, 0x00, 0xc0, 0xff, 0x15], Some((6, 0)));
    // loaded: add rsp, 56; jmp next. In between for each name: lea rax, name; mov [its place], rax
    let loaded = put(&[], None);
    for i in 0..told.len() as u32 { put(&[0x48, 0x8d, 0x05], Some((9 + 2 * i, 0))); put(&[0x48, 0x89, 0x05], Some((10 + 2 * i, 0))); }
    put(&[0x48, 0x83, 0xc4, 0x38, 0xe9], Some((7, 0)));
    for j in jumps { code[j - 4..j].copy_from_slice(&((loaded - j) as u32).to_le_bytes()); }
    code[none - 1] = (window - none) as u8;
    code[said - 1] = (end - said) as u8;
    // How to get out of here, for whoever walks the stack: 4 bytes of beginning, in which 56 bytes were taken.
    let (from, size) = (data.len() as u32, code.len() as u32);
    data.extend([1, 4, 1, 0, 4, 0x62, 0, 0]);
    let walk: Vec<u8> = [0, size, from].into_iter().flat_map(u32::to_le_bytes).collect();
    let sections: [(&[u8; 8], &[u8], &[(u32, u32, u16)], u32); 3] = [(b".text\0\0\0", &code, &places, 0x6050_0020), (b".rdata\0\0", &data, &[], 0x4040_0040), (b".pdata\0\0", &walk, &[(0, 8, 3), (4, 8, 3), (8, 1, 3)], 0x4030_0040)];
    let (mut heads, mut body) = (Vec::new(), Vec::new());
    for (name, bytes, places, flags) in sections {
        let begin = 20 + 40 * 3 + body.len();
        body.extend(bytes);
        for (at, symbol, kind) in places { body.extend(at.to_le_bytes()); body.extend(symbol.to_le_bytes()); body.extend(kind.to_le_bytes()); }
        heads.extend(name);
        for n in [0, 0, bytes.len(), begin, if places.is_empty() { 0 } else { begin + bytes.len() }, 0, places.len()] { heads.extend((n as u32).to_le_bytes()); }
        heads.extend(flags.to_le_bytes());
    }
    let mut d = vec![0x64, 0x86, 3, 0, 0, 0, 0, 0];
    d.extend(((20 + heads.len() + body.len()) as u32).to_le_bytes());
    d.extend((names.len() as u32).to_le_bytes());
    d.extend([0; 4]);
    d.extend(heads);
    d.extend(body);
    let mut long = Vec::new();
    for (i, n) in names.iter().enumerate() {
        // The two without a name are the places of `.rdata` and `.text`.
        if n.is_empty() { d.extend(b"$"); d.extend([0; 7]); } else { d.extend([0; 4]); d.extend((4 + long.len() as u32).to_le_bytes()); long.extend(n.as_bytes()); long.push(0); }
        let (section, kind) = match i { 0 => (1u16, 2u8), 1 => (2, 3), 8 => (1, 3), _ => (0, 2) };
        d.extend([0; 4]); d.extend(section.to_le_bytes()); d.extend([0, 0, kind, 0]);
    }
    d.extend((4 + long.len() as u32).to_le_bytes());
    d.extend(long);
    d
}

/// Where Windows calls the packages' image, and the place in it for the address of `main`, when the C runtime is in there ([`door`]).
pub const DOOR: &str = concat!(name!(), "_door");
pub const MAIN: &str = concat!(name!(), "_main");
/// The place in the image for the address of [`FIRST`], and an object of the project's part that has it.
pub const STARTS: &str = concat!(name!(), "_starts");
pub const FIRST: &str = concat!(name!(), "_first");

/// An object for a packages' image that has the program's C runtime in it. That one is the only one, and it begins the program as it does in one piece: [`start`] writes down where the project's
/// `main` is and goes on to the runtime's own beginning, which calls the `main` in here.
/// * Windows has to find a door in the image, or it would not tell the thread locals in there of the end of a thread. Behind it is nothing: the beginning for libraries would start the runtime a
///   second time and write at the end what a program in one piece loses.
/// * The list of what runs at the start (`.CRT$XCU`) lies in the other part, where the runtime does not look. This object is the only one that has something in that list here, and what it has calls
///   [`first`].
pub fn door() -> Vec<u8> {
    // door: mov eax, 1; ret; two bytes of nothing; main: jmp [MAIN]; two more; starts: mov rax, [STARTS]; test rax, rax; jz none; jmp rax; none: ret
    let code = [0xb8, 1, 0, 0, 0, 0xc3, 0xcc, 0xcc, 0xff, 0x25, 0, 0, 0, 0, 0xcc, 0xcc, 0x48, 0x8b, 0x05, 0, 0, 0, 0, 0x48, 0x85, 0xc0, 0x74, 2, 0xff, 0xe0, 0xc3];
    small(&[(b".text\0\0\0", &code, &[(10, 2, 4), (19, 3, 4)], 0x6050_0020), (b".data\0\0\0", &[0; 16], &[], 0xc040_0040), (b".CRT$XCU", &[0; 8], &[(0, 4, 1)], 0x4040_0040)],
        &[(DOOR, 1, 0), ("main", 1, 8), (MAIN, 2, 0), (STARTS, 2, 8), ("$starts", 1, 16)])
}

/// An object for every packages' image. Whoever asks Windows in there which file its code is in (`GetModuleHandleExW`) hears that it is the program. Rust's standard library does: in a library it would
/// drop the values of the first thread before what C has registered for the end, and in a program it does so after that.
pub fn whose() -> Vec<u8> {
    let (mut code, mut places): (Vec<u8>, Vec<(u32, u32, u16)>) = Default::default();
    let data: Vec<u8> = "kernel32.dll\0".encode_utf16().flat_map(u16::to_le_bytes).chain(*b"GetModuleHandleExW\0\0\0\0").chain([1, 4, 1, 0, 4, 0x62, 0, 0]).collect();
    let mut put = |bytes: &[u8], of: Option<(u32, u32)>| {
        code.extend(bytes);
        if let Some((symbol, add)) = of { places.push((code.len() as u32, symbol, 4)); code.extend(add.to_le_bytes()); }
        code.len()
    };
    // sub rsp, 56; the three words it is asked with into their places; lea rcx, "kernel32.dll"; call GetModuleHandleW
    put(&[0x48, 0x83, 0xec, 0x38, 0x89, 0x4c, 0x24, 0x40, 0x48, 0x89, 0x54, 0x24, 0x48, 0x4c, 0x89, 0x44, 0x24, 0x50, 0x48, 0x8d, 0x0d], Some((1, 0))); put(&[0xff, 0x15], Some((2, 0)));
    // mov rcx, rax; lea rdx, "GetModuleHandleExW"; call GetProcAddress
    put(&[0x48, 0x89, 0xc1, 0x48, 0x8d, 0x15], Some((1, 26))); put(&[0xff, 0x15], Some((3, 0)));
    // the three words back; call rax; test eax, eax; jz end
    let none = put(&[0x8b, 0x4c, 0x24, 0x40, 0x48, 0x8b, 0x54, 0x24, 0x48, 0x4c, 0x8b, 0x44, 0x24, 0x50, 0xff, 0xd0, 0x85, 0xc0, 0x74, 0], None);
    // mov rcx, [the answer's place]; lea rdx, this image; cmp [rcx], rdx; jne other
    put(&[0x48, 0x8b, 0x4c, 0x24, 0x50, 0x48, 0x8d, 0x15], Some((4, 0)));
    let not_here = put(&[0x48, 0x39, 0x11, 0x75, 0], None);
    // xor ecx, ecx; call GetModuleHandleW; mov rcx, [the answer's place]; mov [rcx], rax
    put(&[0x31, 0xc9, 0xff, 0x15], Some((2, 0)));
    let other = put(&[0x48, 0x8b, 0x4c, 0x24, 0x50, 0x48, 0x89, 0x01], None);
    // other: mov eax, 1; end: add rsp, 56; ret
    let end = put(&[0xb8, 1, 0, 0, 0], None);
    let size = put(&[0x48, 0x83, 0xc4, 0x38, 0xc3], None) as u32;
    code[none - 1] = (end - none) as u8;
    code[not_here - 1] = (other - not_here) as u8;
    let walk: Vec<u8> = [0, size, data.len() as u32 - 8].into_iter().flat_map(u32::to_le_bytes).collect();
    small(&[(b".text\0\0\0", &code, &places, 0x6050_0020), (b".data\0\0\0", &[0; 8], &[(0, 5, 1)], 0xc040_0040), (b".rdata\0\0", &data, &[], 0x4040_0040), (b".pdata\0\0", &walk, &[(0, 5, 3), (4, 5, 3), (8, 1, 3)], 0x4030_0040)],
        &[("__imp_GetModuleHandleExW", 2, 0), ("$texts", 3, 0), ("__imp_GetModuleHandleW", 0, 0), ("__imp_GetProcAddress", 0, 0), ("__ImageBase", 0, 0), ("$text", 1, 0)])
}

/// An object with [`DOOR`] for a packages' image whose C runtime lies in files of its own. The runtime of a library keeps a list for the end that runs when Windows takes the library away, and that is after
/// everything else. The one of a program hands what it is given (`atexit`) to the common list, which runs in the order of a program in one piece. The image is a part of the program, so it says so before the
/// runtime begins in here. At the end there is nothing left for it to do.
pub fn entry() -> Vec<u8> {
    // test edx, edx; jne on; mov eax, 1; ret; on: cmp edx, 1; jne go
    let mut code = vec![0x85, 0xd2, 0x75, 6, 0xb8, 1, 0, 0, 0, 0xc3, 0x83, 0xfa, 1, 0x75, 0];
    let begin = code.len();
    // sub rsp, 56; the three words it is asked with into their places; mov ecx, 1; call
    code.extend([0x48, 0x83, 0xec, 0x38, 0x48, 0x89, 0x4c, 0x24, 0x40, 0x89, 0x54, 0x24, 0x48, 0x4c, 0x89, 0x44, 0x24, 0x50, 0xb9, 1, 0, 0, 0, 0xe8]);
    let call = code.len();
    // the three words back; add rsp, 56; go: jmp
    code.extend([0, 0, 0, 0, 0x48, 0x8b, 0x4c, 0x24, 0x40, 0x8b, 0x54, 0x24, 0x48, 0x4c, 0x8b, 0x44, 0x24, 0x50, 0x48, 0x83, 0xc4, 0x38]);
    let go = code.len();
    code[begin - 1] = (go - begin) as u8;
    code.extend([0xe9, 0, 0, 0, 0]);
    let walk: Vec<u8> = [begin as u32, go as u32, 0].into_iter().flat_map(u32::to_le_bytes).collect();
    small(&[(b".text\0\0\0", &code, &[(call as u32, 2, 4), (go as u32 + 1, 3, 4)], 0x6050_0020), (b".rdata\0\0", &[1, 4, 1, 0, 4, 0x62, 0, 0], &[], 0x4040_0040), (b".pdata\0\0", &walk, &[(0, 1, 3), (4, 1, 3), (8, 4, 3)], 0x4030_0040)],
        &[(DOOR, 1, 0), ("$text", 1, 0), ("__scrt_initialize_onexit_tables", 0, 0), ("_DllMainCRTStartup", 0, 0), ("$walk", 2, 0)])
}

/// An object that has these functions of the packages' image in the list for the start.
pub fn list(functions: &[u64]) -> Vec<u8> {
    let all: Vec<u8> = functions.iter().flat_map(|f| f.to_le_bytes()).collect();
    small(&[(b".CRT$XCU", &all, &[], 0x4040_0040)], &[("$list", 1, 0)])
}

/// A library that stands for one of the packages' image: for each object with something for the start one that gives the same names, with their addresses in the image, and has the functions in its own list. So the linker comes
/// to it when it would come to the real one. The names are in the order of the alphabet, as Microsoft's librarian and rustc write them.
pub fn stand_in(objects: &[(Vec<(&str, u32)>, &[u64])]) -> Vec<u8> {
    let made: Vec<Vec<u8>> = objects.iter().map(|(names, functions)| {
        let all: Vec<u8> = functions.iter().flat_map(|f| f.to_le_bytes()).collect();
        // Section -1: an address that is no part of one.
        let names: Vec<(&str, u16, u32)> = names.iter().map(|(n, at)| (*n, 0xffff, *at)).collect();
        small(&[(b".CRT$XCU", &all, &[], 0x4040_0040)], &names)
    }).collect();
    let mut names: Vec<(&str, usize)> = objects.iter().enumerate().flat_map(|(i, o)| o.0.iter().map(move |n| (n.0, i))).collect();
    names.sort_unstable();
    let size = 4 + 4 * names.len() + names.iter().map(|n| n.0.len() + 1).sum::<usize>();
    let mut at = 8 + 60 + size + (size & 1);
    let places: Vec<u32> = made.iter().map(|m| { let here = at; at += 60 + m.len() + (m.len() & 1); here as u32 }).collect();
    let mut index = (names.len() as u32).to_be_bytes().to_vec();
    for (_, i) in &names { index.extend(places[*i].to_be_bytes()); }
    for (n, _) in &names { index.extend(n.as_bytes()); index.push(0); }
    let mut d = b"!<arch>\n".to_vec();
    for (name, m) in std::iter::once(("/".to_owned(), &index)).chain(made.iter().enumerate().map(|(i, m)| (format!("{i}.o/"), m))) {
        d.extend(format!("{name:<16}{:<12}{:<6}{:<6}{:<8}{:<10}`\n", 0, 0, 0, 644, m.len()).bytes());
        d.extend(m);
        if m.len() & 1 == 1 { d.push(b'\n'); }
    }
    d
}

/// An object for the project's part with [`FIRST`]: it calls what the project has for the start, one after the other, as the C runtime does (`_initterm`). A panic or a crash in one of them goes on to
/// whoever has called this, and that is the runtime.
pub fn first() -> Vec<u8> {
    let (mut code, mut places): (Vec<u8>, Vec<(u32, u32, u16)>) = Default::default();
    let mut put = |bytes: &[u8], of: Option<u32>| {
        code.extend(bytes);
        if let Some(symbol) = of { places.push((code.len() as u32, symbol, 4)); code.extend([0; 4]); }
        code.len()
    };
    // sub rsp, 56; lea rax, list
    put(&[0x48, 0x83, 0xec, 0x38, 0x48, 0x8d, 0x05], Some(1));
    // mov [rsp + 32], rax; again: mov rax, [rsp + 32]; lea rdx, its end; cmp rax, rdx; jae done
    let again = put(&[0x48, 0x89, 0x44, 0x24, 0x20], None);
    put(&[0x48, 0x8b, 0x44, 0x24, 0x20, 0x48, 0x8d, 0x15], Some(2));
    let end = put(&[0x48, 0x39, 0xd0, 0x73, 0], None);
    // lea rcx, [rax + 8]; mov [rsp + 32], rcx; mov rax, [rax]; test rax, rax; jz again; call rax; jmp again
    let empty = put(&[0x48, 0x8d, 0x48, 0x08, 0x48, 0x89, 0x4c, 0x24, 0x20, 0x48, 0x8b, 0x00, 0x48, 0x85, 0xc0, 0x74, 0], None);
    let done = put(&[0xff, 0xd0, 0xeb, 0], None);
    // done: add rsp, 56; ret
    let size = put(&[0x48, 0x83, 0xc4, 0x38, 0xc3], None) as u32;
    code[end - 1] = (done - end) as u8;
    code[empty - 1] = (again as i64 - empty as i64) as u8;
    code[done - 1] = (again as i64 - done as i64) as u8;
    let walk: Vec<u8> = [0, size, 0].into_iter().flat_map(u32::to_le_bytes).collect();
    let read = 0x4040_0040;
    small(&[(b".text\0\0\0", &code, &places, 0x6050_0020), (b".CRT$XCA", &[0; 8], &[], read), (b".CRT$XCZ", &[0; 8], &[], read), (b".rdata\0\0", &[1, 4, 1, 0, 4, 0x62, 0, 0], &[], read), (b".pdata\0\0", &walk, &[(0, 0, 3), (4, 0, 3), (8, 3, 3)], 0x4030_0040)],
        &[("$text", 1, 0), ("$list", 2, 0), ("$end", 3, 0), ("$walk", 4, 0), (FIRST, 1, 0)])
}

/// The head of a program's thread locals, as the C runtime has it (`tlssup.c`). Each image needs its own, and here the runtime is in the other one.
pub fn thread_locals() -> Vec<u8> {
    let mut head = [0; 40];
    // The first entry of the list is the runtime's own mark.
    head[24] = 8;
    let (read, write) = (0x4040_0040, 0xc040_0040);
    small(&[(b".tls\0\0\0\0", &[0; 8], &[], write), (b".tls$ZZZ", &[0; 8], &[], write), (b".CRT$XLA", &[0; 8], &[], read), (b".CRT$XLZ", &[0; 8], &[], read), (b".data\0\0\0", &[0; 8], &[], write),
        (b".rdata$T", &head, &[(0, 0, 1), (8, 1, 1), (16, 2, 1), (24, 3, 1)], read)],
        &[("_tls_start", 1, 0), ("_tls_end", 2, 0), ("_tls_index", 5, 0), ("__xl_a", 3, 0), ("__xl_z", 4, 0), ("_tls_used", 6, 0)])
}

/// A small object. Of a section: its name, what is in it, its places for the linker and its kind. Of a place: where it is, the number of the name, and its kind (1: the address, 4: counted from
/// the end of the instruction). Of a name: the number of the section, 0 for one of others, and where in it. One that begins with `$` is seen by nobody else.
type Section<'a> = (&'a [u8; 8], &'a [u8], &'a [(u32, u32, u16)], u32);
fn small(sections: &[Section<'_>], names: &[(&str, u16, u32)]) -> Vec<u8> {
    let (mut heads, mut body) = (Vec::new(), Vec::new());
    for (name, bytes, places, flags) in sections {
        let begin = 20 + 40 * sections.len() + body.len();
        body.extend(*bytes);
        for (at, symbol, kind) in *places { body.extend(at.to_le_bytes()); body.extend(symbol.to_le_bytes()); body.extend(kind.to_le_bytes()); }
        heads.extend(*name);
        for n in [0, 0, bytes.len(), begin, if places.is_empty() { 0 } else { begin + bytes.len() }, 0, places.len()] { heads.extend((n as u32).to_le_bytes()); }
        heads.extend(flags.to_le_bytes());
    }
    let mut d = vec![0x64, 0x86, sections.len() as u8, 0, 0, 0, 0, 0];
    d.extend(((20 + heads.len() + body.len()) as u32).to_le_bytes());
    d.extend((names.len() as u32).to_le_bytes());
    d.extend([0; 4]);
    d.extend(heads);
    d.extend(body);
    let mut long = Vec::new();
    for (n, section, at) in names {
        d.extend([0; 4]); d.extend((4 + long.len() as u32).to_le_bytes()); long.extend(n.as_bytes()); long.push(0);
        d.extend(at.to_le_bytes()); d.extend(section.to_le_bytes()); d.extend([0, 0, if n.starts_with('$') { 3 } else { 2 }, 0]);
    }
    d.extend((4 + long.len() as u32).to_le_bytes());
    d.extend(long);
    d
}

/// Every name that others can use in an image, from the list the linker writes (`/MAP`): its address, and the library and object it is from.
pub fn map(list: &str) -> impl Iterator<Item = (&str, u64, &str)> {
    list.lines().take_while(|l| l.trim() != "Static symbols").filter_map(|l| {
        let mut w = l.split_ascii_whitespace();
        let place = w.next()?;
        if place.len() != 13 || place.as_bytes()[4] != b':' { return None; }
        Some((w.next()?, w.next().filter(|a| a.len() == 16).and_then(|a| u64::from_str_radix(a, 16).ok())?, w.next_back().unwrap_or_default()))
    })
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn small_objects_can_be_read_again() {
        let o = read(&door()).unwrap();
        assert_eq!(o.gives, [(DOOR.to_owned(), false), ("main".to_owned(), false), (MAIN.to_owned(), true), (STARTS.to_owned(), true)]);
        assert!(o.wants.is_empty() && o.odd.is_none() && o.starts == [".CRT$XCU"]);
        let o = read(&whose()).unwrap();
        assert_eq!(o.gives, [("__imp_GetModuleHandleExW".to_owned(), true)]);
        assert!(o.wants == ["__imp_GetModuleHandleW", "__imp_GetProcAddress", "__ImageBase"] && o.odd.is_none());
        let o = read(&entry()).unwrap();
        assert!(o.gives == [(DOOR.to_owned(), false)] && o.wants == ["__scrt_initialize_onexit_tables", "_DllMainCRTStartup"] && o.odd.is_none());
        let all = stand_in(&[(vec![("second", 7), ("b", 8)], &[1]), (vec![("a", 9)], &[2, 3])]);
        let objects = members(&all).unwrap();
        assert_eq!(objects.iter().map(|(_, m)| read(m).unwrap().gives.into_iter().map(|g| g.0).collect::<Vec<_>>()).collect::<Vec<_>>(), [vec!["second", "b"], vec!["a"]]);
        assert_eq!(entries(&all[68..]).map(|(n, at)| (n, objects.iter().position(|o| o.0 == at).unwrap())).collect::<Vec<_>>(), [(&b"a"[..], 1), (b"b", 0), (b"second", 0)]);
        let o = read(&list(&[1, 2])).unwrap();
        assert!(o.gives.is_empty() && o.wants.is_empty() && o.begins == [(None, 2)]);
        let o = read(&thread_locals()).unwrap();
        assert!(o.wants.is_empty() && o.odd.is_none() && o.gives.contains(&("_tls_used".to_owned(), true)));
        let o = read(&first()).unwrap();
        assert!(o.gives == [(FIRST.to_owned(), false)] && o.wants.is_empty() && o.starts == [".CRT$XCA", ".CRT$XCZ"]);
        let wants = |whole: bool| read(&start("a.dll", "C:\\a.dll", "next", if whole { &[("main", MAIN)] } else { &[] })).unwrap().wants;
        assert!(wants(true).ends_with(&["main".to_owned(), MAIN.to_owned()]) && !wants(false).contains(&"main".to_owned()));
    }

    #[test]
    fn places_can_be_read_again() {
        let o = read(&places(&[("short", 0x2000_1234), ("a_name_that_is_longer", 0x2000_0010)])).unwrap();
        assert_eq!(o.gives.iter().map(|g| g.0.as_str()).collect::<Vec<_>>(), ["short", "a_name_that_is_longer"]);
        assert!(o.wants.is_empty() && o.odd.is_none());
    }

    /// As rustc and Microsoft's librarian write them: the head of the table for one DLL.
    fn table_for(name: &[u8], debug: bool) -> Vec<u8> {
        let mut sections: Vec<(&[u8], &[u8])> = vec![(b".idata$2", &[0; 20]), (b".idata$6", name)];
        if debug { sections.insert(0, (b".debug$S", b"by LIB")); }
        let mut at = 20 + 40 * sections.len();
        let (mut heads, mut data) = (Vec::<u8>::new(), Vec::<u8>::new());
        for (n, d) in &sections {
            heads.extend(*n);
            for v in [0, 0, d.len(), at, 0, 0, 0, 0] { heads.extend(u32::try_from(v).unwrap().to_le_bytes()); }
            data.extend(*d);
            at += d.len();
        }
        let mut o = vec![0x64, 0x86, u8::try_from(sections.len()).unwrap(), 0, 0, 0, 0, 0];
        o.extend(u32::try_from(at).unwrap().to_le_bytes());
        o.extend([0; 8]);
        o.extend(heads);
        o.extend(data);
        o
    }

    #[test]
    fn whose_table_of_imports() {
        let of = |n: &[u8], debug| import_table(&table_for(n, debug)).unwrap();
        assert_eq!(of(b"advapi32.dll\0", false), of(b"ADVAPI32.dll\0\0", true));
        assert_ne!(of(b"winspool.drv\0", false), of(b"winspool.dll\0", false));
        let function = |n: &[u8]| { let mut o = table_for(n, false); o[27] = b'4'; import_table(&o).unwrap() };
        assert_ne!(function(b"\x01\0Foo\0"), function(b"\x01\0foo\0"), "the name of a function");
        let mut code = table_for(b"a.dll\0", false);
        code[20..28].copy_from_slice(b".text\0\0\0");
        assert_eq!(import_table(&code), None);
    }

    #[test]
    fn a_list_of_the_linker() {
        let t = " Address         Publics by Value              Rva+Base               Lib:Object\r\n\r\n 0000:00000000       __ImageBase                0000000020000000     <linker-defined>\r\n 0001:00000010       work                       0000000020001010 f   libdep:one.o\r\n 0003:00000000       value                      0000000020003000     libdep:one.o\r\n\r\n entry point at        0001:00000100\r\n\r\n Static symbols\r\n\r\n 0001:00000020       hidden   0000000020001020 f   libdep:one.o\r\n";
        assert_eq!(map(t).collect::<Vec<_>>(), [("__ImageBase", 0x2000_0000, "<linker-defined>"), ("work", 0x2000_1010, "libdep:one.o"), ("value", 0x2000_3000, "libdep:one.o")]);
    }
}
