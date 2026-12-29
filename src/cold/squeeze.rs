//! Stores a library in a fraction of its size, and gives back the same bytes.
//!
//! A general compressor sees a library as one long text. Most of it is debug information, and there the same type stands in every object of
//! the library, but with other numbers for the types it is made of, so no two copies are the same bytes. Here each type is written once
//! for the whole library, with its parts named by their place in that common list, and the objects say which ones they have. The rest is
//! sorted by kind before it is compressed: relocations with relocations, column by column, code with code.
//!
//! Nothing here has to understand everything. What does not look as expected is kept as it is, and a library is only replaced when
//! unpacking has given exactly the same bytes.

use std::collections::HashMap;
use std::io::{self, Read, Write};

const MAGIC: &[u8; 16] = b"ravust packed 1\n";
const HEAD: usize = 16 + 8 + 8 + 32 + 4;
/// The next levels save a hundredth and take up to twice the work.
const LEVEL: i32 = 6;
/// Repetitions are looked for as far back as this (a power of two).
const WINDOW: u32 = 26;

/// What lies together.
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(usize)]
enum Of { Meta, MetaKinds, MetaNumbers, Frame, Other, Head, Table, Gap, Code, Data, Unwind, Relocations, Symbols, Names, Types, TypeIds, Notes, Texts, Lines, Details }
const KINDS: usize = Of::Details as usize + 1;

/// Size of the file that was packed; `None`: this is no packed file.
pub fn size(start: &[u8]) -> Option<u64> { (start.len() >= HEAD && start.starts_with(MAGIC)).then(|| u64_at(start, 16)).flatten() }
pub const START: usize = HEAD;

fn u16_at(b: &[u8], at: usize) -> Option<u16> { Some(u16::from_le_bytes(b.get(at..at + 2)?.try_into().ok()?)) }
fn u32_at(b: &[u8], at: usize) -> Option<u32> { Some(u32::from_le_bytes(b.get(at..at + 4)?.try_into().ok()?)) }
fn u64_at(b: &[u8], at: usize) -> Option<u64> { Some(u64::from_le_bytes(b.get(at..at + 8)?.try_into().ok()?)) }
fn bad() -> io::Error { io::Error::new(io::ErrorKind::InvalidData, "the packed file is damaged") }

struct Out { streams: Vec<Vec<u8>> }

impl Out {
    #[allow(clippy::unnecessary_wraps)]
    fn put(&mut self, kind: Of, data: &[u8]) -> io::Result<()> { self.streams[kind as usize].extend_from_slice(data); Ok(()) }
}

/// One stream. Whoever unpacks it needs memory for the window, and all streams are unpacked at once, so none gets a larger one than it fills.
fn compress(data: &[u8]) -> io::Result<Vec<u8>> {
    let window = (usize::BITS - data.len().leading_zeros()).clamp(17, WINDOW);
    let mut e = zstd::Encoder::new(Vec::new(), LEVEL)?;
    e.window_log(window)?;
    e.long_distance_matching(window > 22)?;
    e.write_all(data)?;
    e.finish()
}

struct In<'a> { streams: Vec<zstd::Decoder<'static, &'a [u8]>> }

impl In<'_> {
    fn get(&mut self, kind: Of, to: &mut [u8]) -> io::Result<()> { self.streams[kind as usize].read_exact(to) }
    fn number(&mut self, kind: Of) -> io::Result<u32> { let mut b = [0; 4]; self.get(kind, &mut b)?; Ok(u32::from_le_bytes(b)) }
}

/// Rows of `width` bytes column by column; the numbers at `steps` as the difference to the row before.
fn columns(rows: &[u8], width: usize, steps: &[usize], out: &mut Vec<u8>) {
    let n = rows.len() / width;
    let mut t = rows.to_vec();
    for &s in steps {
        let mut before = 0u32;
        for i in 0..n { let p = &mut t[i * width + s..][..4]; let v = u32::from_le_bytes([p[0], p[1], p[2], p[3]]); p.copy_from_slice(&v.wrapping_sub(before).to_le_bytes()); before = v; }
    }
    out.clear();
    out.reserve(rows.len());
    for c in 0..width { out.extend((0..n).map(|i| t[i * width + c])); }
}

fn rows(columns: &[u8], width: usize, steps: &[usize], to: &mut [u8]) {
    let n = to.len() / width;
    for c in 0..width { for i in 0..n { to[i * width + c] = columns[c * n + i]; } }
    for &s in steps {
        let mut before = 0u32;
        for i in 0..n { let p = &mut to[i * width + s..][..4]; before = before.wrapping_add(u32::from_le_bytes([p[0], p[1], p[2], p[3]])); p.copy_from_slice(&before.to_le_bytes()); }
    }
}

/// Metadata is looked at in pieces of this size.
const BLOCK: usize = 8 << 10;

/// The distance up to 8 at which most bytes are equal; 0 when that says nothing.
fn table_width(b: &[u8]) -> usize {
    let equal = |w: usize| b.iter().zip(&b[w.min(b.len())..]).filter(|(a, b)| a == b).count();
    let best = (1..=8).map(|w| (equal(w), w)).max_by_key(|(n, w)| (*n, 9 - w)).unwrap_or_default();
    if best.0 * 3 > b.len() { best.1 } else { 0 }
}

/// Numbers of `width` bytes as the difference to the one before, column by column. What is left at the end stays as it is.
fn numbers(b: &[u8], width: usize, out: &mut Vec<u8>) {
    let n = b.len() / width;
    out.clear();
    out.resize(b.len(), 0);
    let mut before = 0u64;
    for (i, r) in b.chunks_exact(width).enumerate() {
        let mut v = [0; 8];
        v[..width].copy_from_slice(r);
        let v = u64::from_le_bytes(v);
        for (c, d) in v.wrapping_sub(before).to_le_bytes()[..width].iter().enumerate() { out[c * n + i] = *d; }
        before = v;
    }
    out[n * width..].copy_from_slice(&b[n * width..]);
}

fn from_numbers(t: &[u8], width: usize, to: &mut [u8]) {
    let n = to.len() / width;
    let mut before = 0u64;
    for (i, r) in to.chunks_exact_mut(width).enumerate() {
        let mut d = [0; 8];
        for (c, d) in d[..width].iter_mut().enumerate() { *d = t[c * n + i]; }
        before = before.wrapping_add(u64::from_le_bytes(d));
        r.copy_from_slice(&before.to_le_bytes()[..width]);
    }
    to[n * width..].copy_from_slice(&t[n * width..]);
}

/// Unpacks metadata of a known size.
fn read_metadata(from: &mut In<'_>, to: &mut [u8]) -> io::Result<()> {
    let mut t = vec![0; BLOCK];
    for b in to.chunks_mut(BLOCK) {
        let mut width = [0];
        from.get(Of::MetaKinds, &mut width)?;
        match width[0] { 0 => from.get(Of::Meta, b)?, w @ 1..=8 => { let t = &mut t[..b.len()]; from.get(Of::MetaNumbers, t)?; from_numbers(t, usize::from(w), b); } _ => return Err(bad()) }
    }
    Ok(())
}

/// A piece of an object file.
#[derive(Clone, Copy)]
struct Piece { at: usize, len: usize, what: What }
#[derive(Clone, Copy, PartialEq, Eq)]
enum What { Plain(Of), Rows(Of, usize), Types, Notes }

/// Length of the header, sections and width of a symbol. `None`: no object file for x86-64.
fn object(d: &[u8]) -> Option<(usize, usize, usize)> {
    if d.len() < 56 { return None; }
    if u16_at(d, 0)? == 0x8664 { return Some((20 + usize::from(u16_at(d, 16)?), usize::from(u16_at(d, 2)?), 18)); }
    // More than 65 000 sections.
    (u16_at(d, 0)? == 0 && u16_at(d, 2)? == 0xffff && u16_at(d, 4)? >= 2 && u16_at(d, 6)? == 0x8664).then_some((56, u32_at(d, 44)? as usize, 20))
}

/// The pieces of an object, from its header and table of sections alone, so that packing and unpacking see the same ones.
fn pieces(d: &[u8], header: usize, sections: usize, width: usize) -> Option<Vec<Piece>> {
    let start = header.checked_add(sections.checked_mul(40)?)?;
    let mut l = vec![];
    let mut add = |at: u32, len: usize, what: What| { if len > 0 { l.push(Piece { at: at as usize, len, what }); } };
    for s in d.get(header..start)?.as_chunks::<40>().0 {
        let name = &s[..8];
        let (size, raw, relocations, count) = (u32_at(s, 16)?, u32_at(s, 20)?, u32_at(s, 24)?, u16_at(s, 32)?);
        let what = if name == b".debug$T" { What::Types } else if name == b".debug$S" { What::Notes } else if name.starts_with(b".text") { What::Plain(Of::Code) }
            else if name.starts_with(b".xdata") || name.starts_with(b".pdata") { What::Plain(Of::Unwind) } else { What::Plain(Of::Data) };
        if raw != 0 { add(raw, size as usize, what); }
        if relocations != 0 { add(relocations, usize::from(count) * 10, What::Rows(Of::Relocations, 10)); }
    }
    let (symbols, count) = if width == 18 { (u32_at(d, 8)?, u32_at(d, 12)?) } else { (u32_at(d, 48)?, u32_at(d, 52)?) };
    if symbols != 0 {
        let len = (count as usize).checked_mul(width)?;
        add(symbols, len, What::Rows(Of::Symbols, width));
        let end = (symbols as usize).checked_add(len)?;
        add(u32::try_from(end).ok()?, d.len().checked_sub(end)?, What::Plain(Of::Names));
    }
    l.sort_by_key(|p| p.at);
    let mut all = Vec::with_capacity(l.len() * 2);
    let mut at = start;
    for p in l {
        if p.at < at || p.at.checked_add(p.len)? > d.len() { return None; }
        if p.at > at { all.push(Piece { at, len: p.at - at, what: What::Plain(Of::Gap) }); }
        at = p.at + p.len;
        all.push(p);
    }
    if at < d.len() { all.push(Piece { at, len: d.len() - at, what: What::Plain(Of::Gap) }); }
    // The notes name types, so those come first.
    all.sort_by_key(|p| (p.what != What::Types, p.at));
    Some(all)
}

/// Places in a type record where the number of another type stands. A kind that is missing here only costs space.
fn parts(r: &[u8], out: &mut Vec<usize>) {
    out.clear();
    let Some(kind) = u16_at(r, 2) else { return };
    let number = |at: usize| -> Option<usize> { let v = u16_at(r, at)?; Some(at + 2 + match v { 0..0x8000 => 0, 0x8000 => 1, 0x8001 | 0x8002 => 2, 0x8003..=0x8005 => 4, 0x8009 | 0x800a => 8, 0x8017 | 0x8018 => 16, _ => return None }) };
    let text = |at: usize| -> Option<usize> { Some(at + memchr::memchr(0, r.get(at..)?)? + 1) };
    match kind {
        0x1001 | 0x1205 | 0x1605 => out.push(4),
        0x1002 => { out.push(4); if u32_at(r, 8).is_some_and(|a| matches!(a >> 5 & 7, 2 | 3)) { out.push(12); } }
        0x1008 => out.extend([4, 12]),
        0x1009 => out.extend([4, 8, 12, 20]),
        0x1201 | 0x1604 => out.extend((0..u32_at(r, 4).unwrap_or(0).min(0x4000) as usize).map(|i| 8 + i * 4)),
        0x1603 => out.extend((0..usize::from(u16_at(r, 4).unwrap_or(0))).map(|i| 6 + i * 4)),
        0x1503 | 0x1601 | 0x1602 | 0x1606 | 0x1607 => out.extend([4, 8]),
        0x1504 | 0x1505 => out.extend([8, 12, 16]),
        0x1506 => out.push(8),
        0x1507 => out.extend([8, 12]),
        0x1203 => {
            let mut at = 4;
            while at + 4 <= r.len() {
                if r[at] >= 0xf0 { at += 1; continue; }
                let next = match u16_at(r, at) {
                    Some(0x150d) => { out.push(at + 4); number(at + 8).and_then(text) }
                    Some(0x1502) => number(at + 4).and_then(text),
                    Some(0x1510 | 0x150e) => { out.push(at + 4); text(at + 8) }
                    Some(0x1404 | 0x1409) => { out.push(at + 4); Some(at + 8) }
                    Some(0x1400) => { out.push(at + 4); number(at + 8) }
                    Some(0x1511) => { out.push(at + 4); text(at + if u16_at(r, at + 2).is_some_and(|a| matches!(a >> 2 & 7, 4 | 6)) { 12 } else { 8 }) }
                    _ => None,
                };
                let Some(n) = next else { break };
                at = n;
            }
        }
        _ => {}
    }
    out.retain(|p| p + 4 <= r.len());
}

/// The place of a type number in a debugger's note, for the kinds that are frequent.
fn part_of_note(r: &[u8]) -> Option<usize> {
    let at = match u16_at(r, 2)? { 0x1146 | 0x1147 | 0x110f | 0x1110 => 28, 0x113e | 0x1108 | 0x110c | 0x110d | 0x1107 | 0x114c | 0x1112 | 0x1113 => 4, 0x1111 => 8, 0x114d => 12, _ => return None };
    (at + 4 <= r.len()).then_some(at)
}

/// Numbers of an object's own types begin here; below are the built-in ones.
const FIRST: u32 = 0x1000;
/// Marks a number that names a place in the common list.
const COMMON: u32 = 1 << 31;

/// The types of the object at hand: their places in the common list, and back.
#[derive(Default)]
struct Local { common: Vec<u32>, own: HashMap<u32, u32> }

impl Local {
    fn clear(&mut self) { self.common.clear(); self.own.clear(); }
    fn add(&mut self, common: u32) { let n = self.common.len() as u32; self.own.entry(common).or_insert(n); self.common.push(common); }
    /// `None`: this number would not come back as it was.
    fn to_common(&self, v: u32) -> Option<u32> {
        if v < FIRST { return Some(v); }
        let c = *self.common.get((v - FIRST) as usize)?;
        (self.own.get(&c) == Some(&(v - FIRST))).then_some(c | COMMON)
    }
    fn to_own(&self, v: u32) -> Option<u32> { if v & COMMON == 0 { Some(v) } else { Some(self.own.get(&(v & !COMMON))? + FIRST) } }
}

struct Packer { out: Out, list: HashMap<Box<[u8]>, u32>, local: Local, buffer: Vec<u8> }

impl Packer {
    fn library(&mut self, data: &[u8]) -> io::Result<Option<u64>> {
        let mut meta = None;
        self.out.put(Of::Frame, &data[..8])?;
        let mut at = 8;
        while at < data.len() {
            let Some((len, next)) = member(data, at) else { return Ok(None) };
            self.out.put(Of::Frame, &data[at..at + 60])?;
            let d = &data[at + 60..at + 60 + len];
            if data[at..].starts_with(b"lib.rmeta/") || meta.is_none() && names_metadata(data, at) { meta = Some(at as u64 + 60); self.metadata(d)?; } else { self.object(d)?; }
            self.out.put(Of::Frame, &data[at + 60 + len..next])?;
            at = next;
        }
        Ok(Some(meta.unwrap_or(0)))
    }

    /// Metadata is half text and half tables of numbers that grow from row to row, of any width and without a list of where they lie.
    /// So each block is looked at for the distance at which its bytes repeat.
    fn metadata(&mut self, d: &[u8]) -> io::Result<()> {
        let mut t = Vec::new();
        for b in d.chunks(BLOCK) {
            let width = table_width(b);
            if width > 0 {
                numbers(b, width, &mut t);
                if zstd::bulk::compress(&t, 1)?.len() * 21 / 20 < zstd::bulk::compress(b, 1)?.len() { self.out.put(Of::MetaKinds, &[width as u8])?; self.out.put(Of::MetaNumbers, &t)?; continue; }
            }
            self.out.put(Of::MetaKinds, &[0])?;
            self.out.put(Of::Meta, b)?;
        }
        Ok(())
    }

    fn object(&mut self, d: &[u8]) -> io::Result<()> {
        let Some(((header, sections, _), l)) = object(d).and_then(|o| Some((o, pieces(d, o.0, o.1, o.2)?))) else { self.out.put(Of::Frame, &[0])?; return self.out.put(Of::Other, d) };
        self.out.put(Of::Frame, &[1])?;
        self.out.put(Of::Head, &d[..header])?;
        self.rows(Of::Table, &d[header..header + sections * 40], 40)?;
        self.local.clear();
        for p in l {
            let b = &d[p.at..p.at + p.len];
            match p.what {
                What::Plain(of) => self.out.put(of, b)?,
                What::Rows(of, w) => self.rows(of, b, w)?,
                What::Types => self.types(b)?,
                What::Notes => self.notes(b)?,
            }
        }
        Ok(())
    }

    fn rows(&mut self, of: Of, b: &[u8], width: usize) -> io::Result<()> {
        let mut t = std::mem::take(&mut self.buffer);
        columns(b, width, steps(of), &mut t);
        let r = self.out.put(of, &t);
        self.buffer = t;
        r
    }

    fn types(&mut self, b: &[u8]) -> io::Result<()> {
        // A second list in one object would begin its numbers anew.
        let before = self.list.len();
        let done = if self.local.common.is_empty() { self.enlist(b) } else { None };
        let Some((new, ids)) = done else {
            self.list.retain(|_, v| (*v as usize) < before);
            self.out.put(Of::Frame, &[0])?;
            return self.out.put(Of::Other, b);
        };
        self.out.put(Of::Frame, &[1])?;
        self.out.put(Of::Types, &new)?;
        self.out.put(Of::TypeIds, &ids)
    }

    fn enlist(&mut self, b: &[u8]) -> Option<(Vec<u8>, Vec<u8>)> {
        let (mut new, mut ids, mut places) = (Vec::new(), Vec::new(), Vec::new());
        let mut local = Local::default();
        if u32_at(b, 0)? != 4 { return None; }
        let (mut at, mut last) = (4, u32::MAX);
        while at < b.len() {
            let end = at + 2 + usize::from(u16_at(b, at)?);
            let mut r = b.get(at..end).filter(|r| r.len() >= 4)?.to_vec();
            parts(&r, &mut places);
            for &p in &places { let v = local.to_common(u32_at(&r, p)?)?; r[p..p + 4].copy_from_slice(&v.to_le_bytes()); }
            let next = self.list.len() as u32;
            let id = *self.list.entry(r.clone().into_boxed_slice()).or_insert(next);
            if id == next {
                // How far back a part lies says more than where: the same shape gives the same bytes.
                for &p in &places { let v = u32_at(&r, p)?; if v & COMMON != 0 { r[p..p + 4].copy_from_slice(&(COMMON | (id - (v & !COMMON))).to_le_bytes()); } }
                new.extend_from_slice(&r);
            }
            ids.extend_from_slice(&id.wrapping_sub(last).wrapping_sub(1).to_le_bytes());
            last = id;
            local.add(id);
            at = end;
        }
        self.local = local;
        Some((new, ids))
    }

    fn notes(&mut self, b: &[u8]) -> io::Result<()> {
        let Some(l) = parts_of_notes(b) else { self.out.put(Of::Frame, &[0])?; return self.out.put(Of::Other, b) };
        self.out.put(Of::Frame, &[1])?;
        self.out.put(Of::Notes, &(l.len() as u32).to_le_bytes())?;
        for (kind, at, len) in l {
            self.out.put(Of::Notes, &kind.to_le_bytes())?;
            self.out.put(Of::Notes, &(len as u32).to_le_bytes())?;
            let d = &b[at..at + len];
            match kind {
                SYMBOLS => match self.common_notes(d) { Some(t) => { self.out.put(Of::Frame, &[1])?; self.out.put(Of::Texts, &t)?; } None => { self.out.put(Of::Frame, &[0])?; self.out.put(Of::Texts, d)?; } },
                LINES if len >= 24 && len.is_multiple_of(8) => { self.out.put(Of::Notes, &d[..24])?; self.rows(Of::Lines, &d[24..], 8)?; }
                _ => self.out.put(Of::Details, d)?,
            }
        }
        Ok(())
    }

    fn common_notes(&self, d: &[u8]) -> Option<Vec<u8>> {
        let mut t = d.to_vec();
        let mut at = 0;
        while at < d.len() {
            let end = at + 2 + usize::from(u16_at(d, at)?);
            let r = d.get(at..end)?;
            if let Some(p) = part_of_note(r) { let v = self.local.to_common(u32_at(r, p)?)?; t[at + p..at + p + 4].copy_from_slice(&v.to_le_bytes()); }
            at = end;
        }
        Some(t)
    }
}

const SYMBOLS: u32 = 0xf1;
const LINES: u32 = 0xf2;
fn steps(of: Of) -> &'static [usize] { match of { Of::Relocations | Of::Lines => &[0, 4], _ => &[] } }

/// The parts of a `.debug$S` section: kind, place, length. `None`: something is between them that would be lost.
fn parts_of_notes(b: &[u8]) -> Option<Vec<(u32, usize, usize)>> {
    if u32_at(b, 0)? != 4 { return None; }
    let (mut l, mut at) = (Vec::new(), 4);
    while at < b.len() {
        let (kind, len) = (u32_at(b, at)?, u32_at(b, at + 4)? as usize);
        let end = (at + 8).checked_add(len)?;
        let next = end.checked_next_multiple_of(4)?;
        if b.get(end..next)?.iter().any(|c| *c != 0) { return None; }
        l.push((kind, at + 8, len));
        at = next;
    }
    Some(l)
}

/// Length of the archive member whose header lies at `at`, and where the next one begins.
fn member(data: &[u8], at: usize) -> Option<(usize, usize)> {
    let len: usize = std::str::from_utf8(data.get(at + 48..at + 58)?).ok()?.trim_end().parse().ok()?;
    let end = (at + 60).checked_add(len).filter(|e| *e <= data.len())?;
    Some((len, (end + len % 2).min(data.len())))
}

fn names_metadata(data: &[u8], at: usize) -> bool { data[at..].starts_with(b"lib.rmeta ") }

/// Stands for the place of the metadata when there is no library around the object.
const ALONE: u64 = u64::MAX;

/// The library in small. `None`: it is no library, or this would not give it back.
pub fn pack(data: &[u8]) -> io::Result<Option<Vec<u8>>> {
    let mut p = Packer { out: Out { streams: vec![Vec::new(); KINDS] }, list: HashMap::new(), local: Local::default(), buffer: Vec::new() };
    // An object alone has no metadata.
    let meta = if data.starts_with(b"!<arch>\n") { p.library(data)? } else if object(data).is_some() { p.object(data)?; Some(ALONE) } else { None };
    let Some(meta) = meta else { return Ok(None) };
    let mut packed = MAGIC.to_vec();
    packed.extend((data.len() as u64).to_le_bytes());
    packed.extend(meta.to_le_bytes());
    packed.extend(blake3::hash(data).as_bytes());
    packed.extend((KINDS as u32).to_le_bytes());
    let mut all = Vec::new();
    for raw in p.out.streams { let d = compress(&raw)?; packed.extend((raw.len() as u64).to_le_bytes()); packed.extend((d.len() as u64).to_le_bytes()); all.push(d); }
    for d in all { packed.extend(d); }
    // The one check that counts.
    Ok(unpack(&packed).is_ok_and(|d| d == data).then_some(packed))
}

/// The streams of a packed file, and their sizes unpacked.
fn streams(packed: &[u8]) -> io::Result<(Vec<&[u8]>, Vec<u64>)> {
    if size(packed).is_none() || u32_at(packed, HEAD - 4) != Some(KINDS as u32) { return Err(bad()); }
    let (mut l, mut sizes) = (Vec::new(), Vec::new());
    let mut at = HEAD + KINDS * 16;
    for k in 0..KINDS {
        let len = u64_at(packed, HEAD + k * 16 + 8).and_then(|n| usize::try_from(n).ok()).ok_or_else(bad)?;
        let end = at.checked_add(len).ok_or_else(bad)?;
        l.push(packed.get(at..end).ok_or_else(bad)?);
        sizes.push(u64_at(packed, HEAD + k * 16).ok_or_else(bad)?);
        at = end;
    }
    Ok((l, sizes))
}

fn decoder(stream: &[u8]) -> io::Result<zstd::Decoder<'static, &[u8]>> { let mut d = zstd::Decoder::with_buffer(stream)?; d.window_log_max(WINDOW.max(27))?; Ok(d) }

fn metadata_len(packed: &[u8], sizes: &[u64]) -> io::Result<usize> {
    let n = sizes[Of::Meta as usize].saturating_add(sizes[Of::MetaNumbers as usize]);
    // A damaged number must not take all memory.
    if n > size(packed).unwrap_or(0) || n > (packed.len() as u64).saturating_mul(4000) { return Err(bad()); }
    usize::try_from(n).map_err(|_| bad())
}

/// The metadata alone, and where it lies in the library.
pub fn metadata(packed: &[u8]) -> io::Result<(u64, Vec<u8>)> {
    let (l, sizes) = streams(packed)?;
    let mut d = vec![0; metadata_len(packed, &sizes)?];
    read_metadata(&mut In { streams: l.into_iter().map(decoder).collect::<io::Result<_>>()? }, &mut d)?;
    Ok((u64_at(packed, 24).ok_or_else(bad)?, d))
}

/// The library as it was, or an error.
pub fn unpack(packed: &[u8]) -> io::Result<Vec<u8>> {
    let (l, sizes) = streams(packed)?;
    let size = size(packed).and_then(|n| usize::try_from(n).ok()).ok_or_else(bad)?;
    // A damaged number must not take all memory.
    if size as u64 > (packed.len() as u64).saturating_mul(4000) { return Err(bad()); }
    let mut u = Unpacker { from: In { streams: l.into_iter().map(decoder).collect::<io::Result<_>>()? }, list: Vec::new(), texts: Vec::new(), local: Local::default(), buffer: Vec::new() };
    let meta = u64_at(packed, 24).ok_or_else(bad)?;
    let mut out = vec![0; size];
    if meta == ALONE { u.object(&mut out)?; } else { u.library(&mut out, meta as usize, metadata_len(packed, &sizes)?)?; }
    if blake3::hash(&out).as_bytes()[..] == packed[32..64] { Ok(out) } else { Err(bad()) }
}

/// `list`: where each type ends in `texts`.
struct Unpacker<'a> { from: In<'a>, list: Vec<usize>, texts: Vec<u8>, local: Local, buffer: Vec<u8> }

impl Unpacker<'_> {
    fn flag(&mut self) -> io::Result<bool> { let mut b = [0]; self.from.get(Of::Frame, &mut b)?; Ok(b[0] == 1) }

    fn library(&mut self, out: &mut [u8], meta: usize, meta_len: usize) -> io::Result<()> {
        self.from.get(Of::Frame, out.get_mut(..8).ok_or_else(bad)?)?;
        let mut at = 8;
        while at < out.len() {
            self.from.get(Of::Frame, out.get_mut(at..at + 60).ok_or_else(bad)?)?;
            let (len, next) = member(out, at).ok_or_else(bad)?;
            let d = &mut out[at + 60..at + 60 + len];
            if at + 60 == meta && len == meta_len { read_metadata(&mut self.from, d)?; } else { self.object(d)?; }
            self.from.get(Of::Frame, &mut out[at + 60 + len..next])?;
            at = next;
        }
        Ok(())
    }

    fn object(&mut self, d: &mut [u8]) -> io::Result<()> {
        if !self.flag()? { return self.from.get(Of::Other, d); }
        self.from.get(Of::Head, d.get_mut(..20).ok_or_else(bad)?)?;
        // The rest of the header, now that its length is known.
        let header = if u16_at(d, 0) == Some(0x8664) { 20 + usize::from(u16_at(d, 16).ok_or_else(bad)?) } else { 56 };
        self.from.get(Of::Head, d.get_mut(20..header).ok_or_else(bad)?)?;
        let (header, sections, width) = object(d).ok_or_else(bad)?;
        let end = sections.checked_mul(40).and_then(|n| n.checked_add(header)).ok_or_else(bad)?;
        self.rows(Of::Table, d.get_mut(header..end).ok_or_else(bad)?, 40)?;
        self.local.clear();
        for p in pieces(d, header, sections, width).ok_or_else(bad)? {
            let b = &mut d[p.at..p.at + p.len];
            match p.what {
                What::Plain(of) => self.from.get(of, b)?,
                What::Rows(of, w) => self.rows(of, b, w)?,
                What::Types => if self.flag()? { self.types(b)?; } else { self.from.get(Of::Other, b)?; },
                What::Notes => if self.flag()? { self.notes(b)?; } else { self.from.get(Of::Other, b)?; },
            }
        }
        Ok(())
    }

    fn rows(&mut self, of: Of, b: &mut [u8], width: usize) -> io::Result<()> {
        self.buffer.resize(b.len(), 0);
        self.from.get(of, &mut self.buffer)?;
        rows(&self.buffer, width, steps(of), b);
        Ok(())
    }

    fn types(&mut self, b: &mut [u8]) -> io::Result<()> {
        b.get_mut(..4).ok_or_else(bad)?.copy_from_slice(&4u32.to_le_bytes());
        let (mut at, mut last, mut places) = (4, u32::MAX, Vec::new());
        while at < b.len() {
            let id = last.wrapping_add(1).wrapping_add(self.from.number(Of::TypeIds)?);
            last = id;
            if id as usize == self.list.len() { self.one_more(&mut places)?; }
            let end = *self.list.get(id as usize).ok_or_else(bad)?;
            let start = if id == 0 { 0 } else { self.list[id as usize - 1] };
            let r = &self.texts[start..end];
            let to = b.get_mut(at..at + r.len()).ok_or_else(bad)?;
            to.copy_from_slice(r);
            parts(r, &mut places);
            for &p in &places { let v = self.local.to_own(u32_at(r, p).ok_or_else(bad)?).ok_or_else(bad)?; to[p..p + 4].copy_from_slice(&v.to_le_bytes()); }
            at += r.len();
            self.local.add(id);
        }
        Ok(())
    }

    /// Takes the next type into the common list.
    fn one_more(&mut self, places: &mut Vec<usize>) -> io::Result<()> {
        let (start, id) = (self.texts.len(), self.list.len() as u32);
        let mut len = [0; 2];
        self.from.get(Of::Types, &mut len)?;
        self.texts.extend(len);
        self.texts.resize(start + 2 + usize::from(u16::from_le_bytes(len)), 0);
        self.from.get(Of::Types, &mut self.texts[start + 2..])?;
        let r = &mut self.texts[start..];
        parts(r, places);
        for &p in places.iter() {
            let v = u32_at(r, p).ok_or_else(bad)?;
            if v & COMMON != 0 { r[p..p + 4].copy_from_slice(&(COMMON | id.checked_sub(v & !COMMON).ok_or_else(bad)?).to_le_bytes()); }
        }
        self.list.push(self.texts.len());
        Ok(())
    }

    fn notes(&mut self, b: &mut [u8]) -> io::Result<()> {
        b.get_mut(..4).ok_or_else(bad)?.copy_from_slice(&4u32.to_le_bytes());
        let mut at = 4;
        for _ in 0..self.from.number(Of::Notes)? {
            let (kind, size) = (self.from.number(Of::Notes)?, self.from.number(Of::Notes)?);
            let len = size as usize;
            b.get_mut(at..at + 8).ok_or_else(bad)?.copy_from_slice(&[kind.to_le_bytes(), size.to_le_bytes()].concat());
            let d = b.get_mut(at + 8..).and_then(|b| b.get_mut(..len)).ok_or_else(bad)?;
            match kind {
                SYMBOLS => { let common = self.flag()?; self.from.get(Of::Texts, d)?; if common { self.own_notes(d)?; } }
                LINES if len >= 24 && len.is_multiple_of(8) => { self.from.get(Of::Notes, &mut d[..24])?; self.rows(Of::Lines, &mut d[24..], 8)?; }
                _ => self.from.get(Of::Details, d)?,
            }
            at = (at + 8 + len).next_multiple_of(4);
        }
        if at == b.len() { Ok(()) } else { Err(bad()) }
    }

    fn own_notes(&self, d: &mut [u8]) -> io::Result<()> {
        let mut at = 0;
        while at < d.len() {
            let end = at + 2 + usize::from(u16_at(d, at).ok_or_else(bad)?);
            let r = d.get_mut(at..end).ok_or_else(bad)?;
            if let Some(p) = part_of_note(r) { let v = self.local.to_own(u32_at(r, p).ok_or_else(bad)?).ok_or_else(bad)?; r[p..p + 4].copy_from_slice(&v.to_le_bytes()); }
            at = end;
        }
        Ok(())
    }
}

/// `ravust pack-trial <files>`: sizes and times.
pub fn trial(files: &[std::ffi::OsString]) {
    let (mut all, mut made, mut same) = (0, 0, 0);
    let (mut pack_time, mut unpack_time) = (std::time::Duration::ZERO, std::time::Duration::ZERO);
    for f in files {
        let Ok(d) = std::fs::read(f) else { continue };
        let begun = std::time::Instant::now();
        let packed = pack(&d);
        pack_time += begun.elapsed();
        all += d.len();
        let Ok(Some(p)) = packed else { made += d.len(); println!("not packed: {}", f.to_string_lossy()); continue };
        let begun = std::time::Instant::now();
        same += usize::from(unpack(&p).is_ok_and(|u| u == d));
        unpack_time += begun.elapsed();
        made += p.len();
        if files.len() == 1 && let Ok((_, sizes)) = streams(&p) { for (k, size) in sizes.iter().enumerate() { println!("{k:3}{size:12}{:12}", u64_at(&p, HEAD + k * 16 + 8).unwrap_or(0)); } }
    }
    println!("{} files, {same} came back the same, {} MB -> {:.1} MB, packing {:.1} s, unpacking {:.1} s", files.len(), all / 1_000_000, made as f64 / 1e6, pack_time.as_secs_f64(), unpack_time.as_secs_f64());
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    /// A library with debug information and several objects, as rustc makes it.
    fn library() -> Vec<u8> {
        let dir = std::env::temp_dir().join(format!("squeeze-{}-{:?}", std::process::id(), std::thread::current().id()));
        std::fs::create_dir_all(&dir).unwrap();
        let text: String = (0..12).map(|i| format!("pub mod m{i} {{ #[derive(Debug, Clone, PartialEq)] pub struct S {{ pub a: u32, pub b: Option<String>, pub c: Vec<super::m{}::S> }} pub fn f(s: &S) -> String {{ format!(\"{{:?}} {{}}\", s, s.c.len()) }} }}\n", (i + 1) % 12)).collect();
        std::fs::write(dir.join("x.rs"), text).unwrap();
        let done = std::process::Command::new("rustc").args(["--crate-type=lib", "--edition=2024", "-g", "-Ccodegen-units=8", "x.rs"]).current_dir(&dir).status().unwrap();
        assert!(done.success());
        let d = std::fs::read(dir.join("libx.rlib")).unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
        d
    }

    #[test]
    #[cfg_attr(not(windows), ignore = "not switched on there yet")]
    fn the_same_bytes_come_back() {
        let d = library();
        let p = pack(&d).unwrap().unwrap();
        assert!(p.len() * 5 < d.len(), "{} of {}", p.len(), d.len());
        assert!(unpack(&p).unwrap() == d && size(&p) == Some(d.len() as u64) && size(&d).is_none());
        let (at, meta) = metadata(&p).unwrap();
        assert!(!meta.is_empty() && d[at as usize..].starts_with(&meta));
        // One object, no library, and something else.
        let (len, _) = (8..d.len()).step_by(2).filter(|i| d[*i..].starts_with(&[0x64, 0x86]) && d[i - 2..].starts_with(b"`\n")).find_map(|i| member(&d, i - 60).map(|m| (d[i..i + m.0].to_vec(), 0))).unwrap();
        assert!(unpack(&pack(&len).unwrap().unwrap()).unwrap() == len);
        assert!(pack(b"nothing of the kind, but long enough to be looked at as if it were one of them").unwrap().is_none());
    }

    /// Whatever stands in the file: the same bytes or `None`, and from a damaged packed file never other bytes.
    #[test]
    fn damage_is_noticed() {
        let d = library();
        let mut seed = 7u64;
        let mut next = |n: usize| { seed ^= seed << 13; seed ^= seed >> 7; seed ^= seed << 17; (seed % n as u64) as usize };
        for _ in 0..20 {
            let mut other = d.clone();
            for _ in 0..1 + next(4) { let at = next(other.len()); other[at] = next(256) as u8; }
            if next(4) == 0 { other.truncate(next(d.len())); }
            if let Some(p) = pack(&other).unwrap() { assert!(unpack(&p).unwrap() == other); }
        }
        let p = pack(&d).unwrap().unwrap();
        for _ in 0..120 {
            let mut other = p.clone();
            let at = next(other.len());
            other[at] ^= 1 << next(8);
            if next(5) == 0 { other.truncate(next(p.len())); }
            assert!(unpack(&other).map_or(true, |u| u == d), "byte {at}");
        }
    }
}
