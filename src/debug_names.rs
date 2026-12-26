//! Folder names in debug information.
//!
//! rustc writes the full name of every source file into the objects, for the debugger. A library that was made in one checkout of
//! a project and is used in another one should name the files of the second. Names can have other lengths there, so the parts that
//! hold them are written anew: the table of strings and the list of files in `.debug$S`, and the strings in `.debug$T`.
//! See Microsoft's CodeView format as LLVM documents it ("The PDB File Format", "CodeView Symbol/Type Records").

use std::collections::BTreeMap;

const SYMBOLS_HEAD: u32 = 4;
const FILES: u32 = 0xf4;
const STRINGS: u32 = 0xf3;
const STRING_ID: u16 = 0x1605;

fn word(d: &[u8], at: usize) -> Option<u32> { Some(u32::from_le_bytes(d.get(at..at + 4)?.try_into().ok()?)) }
fn put(d: &mut [u8], at: usize, v: usize) -> Option<()> { d.get_mut(at..at + 4)?.copy_from_slice(&u32::try_from(v).ok()?.to_le_bytes()); Some(()) }

/// The name with the first folder that fits replaced. `None`: it lies in none of them.
fn renamed(name: &[u8], folders: &[(String, String)]) -> Option<Vec<u8>> {
    folders.iter().find_map(|(from, to)| {
        let rest = name.strip_prefix(from.as_bytes())?;
        rest.first().is_none_or(|c| matches!(c, b'/' | b'\\')).then(|| [to.as_bytes(), rest].concat())
    })
}

/// `.debug$S` with other names. `Ok(None)`: it names none of the folders. The error means a form this code does not know.
/// The second value says from which old offset on everything stands how much further back.
type Shifted = (Vec<u8>, Vec<(usize, isize)>);
fn symbols(d: &[u8], folders: &[(String, String)]) -> Result<Option<Shifted>, ()> {
    if word(d, 0) != Some(SYMBOLS_HEAD) { return Err(()); }
    // (kind, start of the content, length)
    let mut parts = Vec::new();
    let mut at = 4;
    while at + 8 <= d.len() {
        let (kind, len) = (word(d, at).ok_or(())?, word(d, at + 4).ok_or(())? as usize);
        if at + 8 + len > d.len() { return Err(()); }
        parts.push((kind, at + 8, len));
        at = (at + 8 + len).next_multiple_of(4);
    }
    let Some(&(_, start, len)) = parts.iter().find(|p| p.0 == STRINGS) else { return Ok(None) };
    let (mut strings, mut places, mut any) = (Vec::with_capacity(len + 256), BTreeMap::new(), false);
    let mut at = 0;
    while at < len {
        let end = memchr::memchr(0, &d[start + at..start + len]).ok_or(())?;
        places.insert(at, strings.len());
        let name = &d[start + at..start + at + end];
        match renamed(name, folders) { Some(n) => { any = true; strings.extend_from_slice(&n); } None => strings.extend_from_slice(name) }
        strings.push(0);
        at += end + 1;
    }
    if !any { return Ok(None); }
    let (mut out, mut shifts) = (d[..4].to_vec(), Vec::new());
    for (kind, start, len) in parts {
        let mut content = if kind == STRINGS { strings.clone() } else { d[start..start + len].to_vec() };
        if kind == FILES {
            let mut at = 0;
            while at + 6 <= content.len() {
                let old = word(&content, at).ok_or(())? as usize;
                put(&mut content, at, *places.get(&old).ok_or(())?).ok_or(())?;
                at = (at + 6 + usize::from(content[at + 4])).next_multiple_of(4);
            }
        }
        out.extend_from_slice(&kind.to_le_bytes());
        out.extend_from_slice(&u32::try_from(content.len()).map_err(|_| ())?.to_le_bytes());
        shifts.push((start, out.len().cast_signed() - start.cast_signed()));
        out.extend_from_slice(&content);
        while out.len() % 4 != 0 { out.push(0); }
    }
    Ok(Some((out, shifts)))
}

/// `.debug$T` with other names.
fn types(d: &[u8], folders: &[(String, String)]) -> Result<Option<Vec<u8>>, ()> {
    if word(d, 0) != Some(SYMBOLS_HEAD) { return Err(()); }
    let (mut out, mut any, mut at) = (d[..4].to_vec(), false, 4);
    while at + 4 <= d.len() {
        let len = usize::from(u16::from_le_bytes([d[at], d[at + 1]]));
        let record = d.get(at..at + 2 + len).ok_or(())?;
        at += 2 + len;
        if u16::from_le_bytes([record[2], record[3]]) == STRING_ID && len > 6 {
            let end = memchr::memchr(0, &record[8..]).ok_or(())?;
            if let Some(name) = renamed(&record[8..8 + end], folders) {
                any = true;
                let mut new = record[..8].to_vec();
                new.extend_from_slice(&name);
                new.push(0);
                // Filling up to four bytes counts down to 0xf1.
                while new.len() % 4 != 0 { new.push(0xf0 + (4 - new.len() % 4) as u8); }
                let len = u16::try_from(new.len() - 2).map_err(|_| ())?;
                new[..2].copy_from_slice(&len.to_le_bytes());
                out.extend_from_slice(&new);
                continue;
            }
        }
        out.extend_from_slice(record);
    }
    Ok(any.then_some(out))
}

/// The checksum that a section has in the symbol table: CRC-32 without the last inversion.
fn checksum(d: &[u8]) -> u32 {
    let table: Vec<u32> = (0..256u32).map(|i| (0..8).fold(i, |c, _| if c & 1 == 1 { c >> 1 ^ 0xedb8_8320 } else { c >> 1 })).collect();
    d.iter().fold(u32::MAX, |c, b| c >> 8 ^ table[((c ^ u32::from(*b)) & 0xff) as usize])
}

/// An object file whose debug information names other folders. `Ok(None)`: nothing to change.
pub fn rename(d: &[u8], folders: &[(String, String)]) -> Result<Option<Vec<u8>>, ()> {
    let (table, size, heads) = crate::objects::tables(d).ok_or(())?;
    let big = size == 20;
    let count = if big { word(d, 44).ok_or(())? as usize } else { usize::from(u16::from_le_bytes([d[2], d[3]])) };
    let mut new = BTreeMap::new();
    let content = |i: usize| -> Option<(&[u8], usize)> { let h = heads + i * 40; let (len, at) = (word(d, h + 16)? as usize, word(d, h + 20)? as usize); if at == 0 { return Some((&[], 0)); } Some((d.get(at..at + len)?, at)) };
    for i in 0..count {
        let h = heads + i * 40;
        match d.get(h..h + 8).ok_or(())? {
            b".debug$S" => if let Some(s) = symbols(content(i).ok_or(())?.0, folders)? { new.insert(i, s); },
            b".debug$T" => if let Some(t) = types(content(i).ok_or(())?.0, folders)? { new.insert(i, (t, Vec::new())); },
            _ => {}
        }
    }
    if new.is_empty() { return Ok(None); }
    let mut out = d[..heads + count * 40].to_vec();
    for i in 0..count {
        let h = heads + i * 40;
        let (old, at) = content(i).ok_or(())?;
        let changed = new.get(&i);
        let (from, few, flags) = (word(d, h + 24).ok_or(())? as usize, usize::from(u16::from_le_bytes([d[h + 32], d[h + 33]])), word(d, h + 36).ok_or(())?);
        if d[h + 34] != 0 || d[h + 35] != 0 { return Err(()); }
        // With more than 65535 relocations the first one holds the number.
        let many = flags & 0x0100_0000 != 0 && few == 0xffff;
        let relocations = if many { word(d, from).ok_or(())? as usize } else { few };
        if at != 0 {
            while out.len() % 4 != 0 { out.push(0); }
            let data = changed.map_or(old, |c| &c.0);
            let here = out.len();
            put(&mut out, h + 16, data.len()).ok_or(())?;
            put(&mut out, h + 20, here).ok_or(())?;
            out.extend_from_slice(data);
        }
        if relocations == 0 { continue; }
        let mut list = d.get(from..from + relocations * 10).ok_or(())?.to_vec();
        if let Some((_, shifts)) = changed.filter(|c| !c.1.is_empty()) {
            for r in list.chunks_mut(10).skip(usize::from(many)) {
                let place = word(r, 0).ok_or(())? as usize;
                let (_, by) = shifts.iter().rev().find(|(start, _)| *start <= place).ok_or(())?;
                put(r, 0, place.checked_add_signed(*by).ok_or(())?).ok_or(())?;
            }
        } else if changed.is_some() { return Err(()); }
        let here = out.len();
        put(&mut out, h + 24, here).ok_or(())?;
        out.extend_from_slice(&list);
    }
    let symbols = out.len();
    put(&mut out, if big { 48 } else { 8 }, symbols).ok_or(())?;
    out.extend_from_slice(d.get(table..).ok_or(())?);
    // The record behind the symbol of a section repeats its length.
    let n = word(d, if big { 52 } else { 12 }).ok_or(())? as usize;
    let mut i = 0;
    while i < n {
        let s = symbols + i * size;
        let r = out.get(s..s + size).ok_or(())?;
        let (section, class, more) = if big { (word(r, 12).ok_or(())? as usize, r[18], r[19]) } else { (usize::from(u16::from_le_bytes([r[12], r[13]])), r[16], r[17]) };
        if class == 3 && more > 0 && let Some((data, _)) = section.checked_sub(1).and_then(|i| new.get(&i)) {
            put(&mut out, s + size, data.len()).ok_or(())?;
            let old = word(&out, s + size + 8).ok_or(())?;
            if old != 0 { out[s + size + 8..s + size + 12].copy_from_slice(&checksum(data).to_le_bytes()); }
        }
        i += 1 + usize::from(more);
    }
    object::File::parse(out.as_slice()).map_err(|_| ())?;
    Ok(Some(out))
}
