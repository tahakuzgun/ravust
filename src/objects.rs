//! Reading and patching of `.rlib` files: metadata, symbols, and the source files that show up in the machine code.

use object::read::archive::ArchiveFile;
use object::{Object, ObjectSymbol};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

pub fn hash64(b: &[u8]) -> u64 {
    // FNV-1a with a final mix; collisions only cost a rebuild that was not needed or are caught by the linker.
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    for c in b.chunks(8) {
        let mut w = [0u8; 8];
        w[..c.len()].copy_from_slice(c);
        h = (h ^ u64::from_le_bytes(w) ^ (c.len() as u64) << 56).wrapping_mul(0x9e37_79b9_7f4a_7c15);
        h ^= h >> 32;
    }
    h
}

/// With `-C incremental` rustc draws a name for every run and writes it into the names of its object files, so two ordinary
/// builds differ there: in the archive's list, in the debug information, and in the checksum of those sections. This is the
/// library without that name, for comparing two of them.
pub fn without_run_name(mut rlib: Vec<u8>) -> Vec<u8> {
    let Some(at) = memchr::memmem::find(&rlib, b".rcgu.o") else { return rlib };
    let Some(run) = at.checked_sub(8).map(|s| rlib[s..at].to_vec()).filter(|r| r[0] == b'.' && r[1..].iter().all(u8::is_ascii_alphanumeric)) else { return rlib };
    for i in memchr::memmem::find_iter(&rlib.clone(), &run) { rlib[i + 1..i + 8].fill(b'0'); }
    let parts: Vec<_> = ArchiveFile::parse(&*rlib).into_iter().flat_map(|a| a.members().flatten().map(|m| m.file_range()).collect::<Vec<_>>()).collect();
    for (start, size) in parts {
        let Some(o) = rlib.get_mut(start as usize..(start + size) as usize) else { continue };
        let word = |o: &[u8], i: usize| o.get(i..i + 4).map_or(0, |b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as usize);
        // An object with many sections has a longer head and records of 20 bytes.
        let big = o.starts_with(&[0, 0, 0xff, 0xff]);
        if !big && !o.starts_with(&[0x64, 0x86]) { continue; }
        // The time made from the content is another one because of that name too.
        if let Some(at) = time_field(o) { o[at..at + 4].fill(0); }
        let (table, count, each) = if big { (word(o, 48), word(o, 52), 20) } else { (word(o, 8), word(o, 12), 18) };
        let mut i = 0;
        while i < count {
            let Some(r) = o.get_mut(table + i * each..table + (i + 2) * each) else { break };
            let more = r[each - 1] as usize;
            if r.starts_with(b".debug$S") && r[each - 2] == 3 && more > 0 { r[each + 8..each + 12].fill(0); }
            i += 1 + more;
        }
    }
    rlib
}

/// What a library brings into a program: the content of its objects without debug information, and files of other kinds whole.
pub fn code(rlib: &[u8]) -> Option<Vec<&[u8]>> {
    use object::ObjectSection;
    let mut parts = Vec::new();
    for m in ArchiveFile::parse(rlib).ok()?.members() {
        let m = m.ok()?;
        if m.name().starts_with(b"lib.rmeta") { continue; }
        let data = m.data(rlib).ok()?;
        let Ok(o) = object::File::parse(data) else { parts.push(data); continue };
        for s in o.sections() { if !s.name().is_ok_and(|n| n.starts_with(".debug")) { parts.push(s.data().ok()?); } }
    }
    Some(parts)
}

/// The same of one object.
pub fn code_of(object: &[u8]) -> Option<Vec<&[u8]>> {
    use object::ObjectSection;
    object::File::parse(object).ok()?.sections().filter(|s| !s.name().is_ok_and(|n| n.starts_with(".debug"))).map(|s| s.data().ok()).collect()
}

/// Everything in a library but metadata and debug information: names and content of the sections, and the names of the symbols. Two
/// folders with the same source give the same.
pub fn sketch(rlib: &[u8]) -> Option<Vec<blake3::Hash>> {
    use object::ObjectSection;
    let mut all = Vec::new();
    for m in ArchiveFile::parse(rlib).ok()?.members() {
        let m = m.ok()?;
        if m.name().starts_with(b"lib.rmeta") { continue; }
        let data = m.data(rlib).ok()?;
        let mut h = blake3::Hasher::new();
        let Ok(o) = object::File::parse(data) else { all.push(blake3::hash(data)); continue };
        for s in o.sections() { let n = s.name().ok()?; if !n.starts_with(".debug") { h.update(n.as_bytes()).update(&s.size().to_le_bytes()).update(s.data().ok()?); } }
        for s in o.symbols() { let n = s.name_bytes().ok()?; if !n.starts_with(b".debug") { h.update(n).update(b"\0"); } }
        all.push(h.finalize());
    }
    all.sort_by_key(|h| *h.as_bytes());
    Some(all)
}

/// The part of a procedural macro or dynamic library that holds rustc's metadata, and the parts that hold the program.
pub fn metadata_and_code(file: &[u8]) -> Option<(Vec<&[u8]>, Vec<&[u8]>)> {
    use object::ObjectSection;
    let (mut meta, mut code) = (Vec::new(), Vec::new());
    for s in object::File::parse(file).ok()?.sections() { if s.name().is_ok_and(|n| n == ".rustc") { &mut meta } else { &mut code }.push(s.data().ok()?); }
    Some((meta, code))
}

#[derive(Default)]
pub struct Symbols {
    /// Global symbols the objects define.
    pub defined: Vec<u64>,
    /// Global symbols they expect from elsewhere.
    pub wanted: Vec<u64>,
    /// Lines of Rust source files that the debug information and panic messages name. File names are written
    /// as [`tidy`] does it. Line 0 stands for "somewhere in this file".
    pub sources: Sources,
}

pub type Sources = BTreeMap<String, BTreeSet<u32>>;

impl Symbols {
    /// `None`: the object has debug information in a form that nobody here reads. The compiler can make such objects without a word in the call,
    /// when it is one for another system: for `x86_64-pc-windows-gnu` the tables of Linux lie in an object of Windows.
    pub fn add_object(&mut self, data: &[u8]) -> Option<()> {
        use object::ObjectSection;
        let file = object::File::parse(data).ok()?;
        let is_elf = file.format() == object::BinaryFormat::Elf;
        if !is_elf && file.format() != object::BinaryFormat::Coff || !is_elf && file.sections().any(|s| s.name_bytes().is_ok_and(|n| n.starts_with(b".debug_") || n.starts_with(b".zdebug_"))) { return None; }
        for s in file.symbols() {
            if !s.is_global() { continue; }
            let name = s.name_bytes().ok()?;
            if s.is_undefined() { self.wanted.push(hash64(name)); } else { self.defined.push(hash64(name)); }
        }
        if is_elf { return crate::dwarf::lines(&file, &mut self.sources); }
        if lines(&file, &mut self.sources).is_none() { for f in names(data) { self.sources.entry(f).or_default().insert(0); } }
        Some(())
    }
    /// Those of another object. [`Self::finish`] comes after the last one.
    pub fn join(&mut self, other: Self) {
        self.defined.extend(other.defined);
        self.wanted.extend(other.wanted);
        for (f, l) in other.sources { self.sources.entry(f).or_default().extend(l); }
    }
    /// For another checkout, which need not read the library then.
    pub fn to_bytes(&self) -> Option<Vec<u8>> {
        let mut out = format!("{} {}\n", self.defined.len(), self.wanted.len()).into_bytes();
        for w in self.defined.iter().chain(&self.wanted) { out.extend(w.to_le_bytes()); }
        out.extend(serde_json::to_vec(&self.sources).ok()?);
        Some(out)
    }
    pub fn from_bytes(d: &[u8]) -> Option<Self> {
        let (head, d) = d.split_at(memchr::memchr(b'\n', d)?);
        let (a, b) = std::str::from_utf8(head).ok()?.split_once(' ')?;
        let (a, b): (usize, usize) = (a.parse().ok()?, b.parse().ok()?);
        let (words, json) = d[1..].split_at_checked(a.checked_add(b)?.checked_mul(8)?)?;
        let mut words = words.chunks_exact(8).map(|c| { let mut w = [0; 8]; w.copy_from_slice(c); u64::from_le_bytes(w) });
        Some(Self { defined: words.by_ref().take(a).collect(), wanted: words.collect(), sources: serde_json::from_slice(json).ok()? })
    }
    /// The names of files below `folders` as they are here: (there, here).
    pub fn bring_home(&mut self, folders: &[(String, String)]) {
        let folders: Vec<(String, String)> = folders.iter().map(|(a, b)| (tidy(a.as_bytes()), tidy(b.as_bytes()))).collect();
        self.sources = std::mem::take(&mut self.sources).into_iter().map(|(f, l)| {
            let new = folders.iter().find_map(|(there, here)| f.strip_prefix(there.as_str()).filter(|r| r.starts_with('/')).map(|r| format!("{here}{r}")));
            (new.unwrap_or(f), l)
        }).collect();
    }
    pub fn finish(&mut self) {
        for v in [&mut self.defined, &mut self.wanted] { v.sort_unstable(); v.dedup(); }
        let d = std::mem::take(&mut self.wanted);
        self.wanted = d.into_iter().filter(|x| self.defined.binary_search(x).is_err()).collect();
    }
}

pub fn tidy(name: &[u8]) -> String { crate::system::path(&String::from_utf8_lossy(name)) }

/// Every `something.rs` in the bytes, back to the first character that cannot be part of a path.
fn names(data: &[u8]) -> BTreeSet<String> {
    let (mut last, mut out) = (0, BTreeSet::new());
    for at in memchr::memmem::find_iter(data, b".rs") {
        if data.get(at + 3).is_some_and(|c| c.is_ascii_alphanumeric() || *c == b'_') { continue; }
        let mut from = at;
        while from > last && at - from < 400 && !matches!(data[from - 1], 0..=31 | b'"' | b'<' | b'>' | b'|' | b'*' | b'?') { from -= 1; }
        last = at + 3;
        if from < at { out.insert(tidy(&data[from..at + 3])); }
    }
    out
}

/// Files and lines of the CodeView tables and of the `Location` constants behind panics. `None` for anything unexpected.
fn lines(file: &object::File<'_>, into: &mut Sources) -> Option<()> {
    use object::{ObjectSection, RelocationTarget};
    if file.format() != object::BinaryFormat::Coff { return None; }
    let word = |d: &[u8], o: usize| -> Option<u32> { Some(u32::from_le_bytes(d.get(o..o + 4)?.try_into().ok()?)) };
    let (mut strings, mut files, mut tables): (&[u8], &[u8], Vec<(u32, &[u8])>) = (&[], &[], Vec::new());
    for s in file.sections().filter(|s| s.name_bytes().is_ok_and(|n| n == b".debug$S")) {
        let d = s.data().ok()?;
        if d.is_empty() { continue; }
        if word(d, 0)? != 4 { return None; }
        let mut at = 4;
        while at + 8 <= d.len() {
            let (kind, len) = (word(d, at)?, word(d, at + 4)? as usize);
            let body = d.get(at + 8..at + 8 + len)?;
            match kind { 0xf3 => strings = body, 0xf4 => files = body, 0xf2 | 0xf6 => tables.push((kind, body)), _ => {} }
            at = (at + 8 + len).next_multiple_of(4);
        }
    }
    // An object names the same few files and lines thousands of times: collect by the file's number first.
    let mut found: HashMap<u32, Vec<u32>> = HashMap::new();
    for (kind, d) in tables {
        if kind == 0xf2 {
            // Header of 12 bytes, then blocks: file, number of lines, size, and for each line its offset and number.
            let columns = d.get(6)? & 1 == 1;
            let mut at = 12;
            while at + 12 <= d.len() {
                let (id, n, size) = (word(d, at)?, word(d, at + 4)? as usize, word(d, at + 8)? as usize);
                if size != 12 + n * if columns { 12 } else { 8 } { return None; }
                let list = found.entry(id).or_default();
                for l in d.get(at + 12..at + 12 + n * 8)?.chunks_exact(8) { let l = word(l, 4)? & 0xff_ffff; if l != 0xfe_efee && l != 0xf0_0f00 && list.last() != Some(&l) { list.push(l); } }
                at += size;
            }
        } else {
            let more = word(d, 0)? == 1;
            let mut at = 4;
            while at + 12 <= d.len() {
                found.entry(word(d, at + 4)?).or_default().push(word(d, at + 8)?);
                at += 12;
                if more { at += 4 + 4 * word(d, at)? as usize; }
            }
        }
    }
    for (id, mut list) in found {
        let text = strings.get(word(files, id as usize)? as usize..)?;
        list.sort_unstable();
        list.dedup();
        into.entry(tidy(text.split(|c| *c == 0).next()?)).or_default().extend(list);
    }
    // A `Location` is a pointer to the file name, its length, line and column.
    let mut paths = HashMap::new();
    let mut found = BTreeSet::new();
    for s in file.sections().filter(|s| s.name_bytes().is_ok_and(|n| n.starts_with(b".rdata"))) {
        let Ok(d) = s.data() else { continue };
        let text = d.strip_suffix(&[0]).unwrap_or(d);
        if text.len() < 1000 && text.ends_with(b".rs") && !text.contains(&0) { paths.insert(s.index(), (text.len() as u64, tidy(text))); } else { found.append(&mut names(d)); }
    }
    for f in found { into.entry(f).or_default().insert(0); }
    if paths.is_empty() { return Some(()); }
    for s in file.sections() {
        if s.name_bytes().is_ok_and(|n| n.starts_with(b".debug")) { continue; }
        for (at, r) in s.relocations() {
            let RelocationTarget::Symbol(x) = r.target() else { continue };
            let Some((len, path)) = file.symbol_by_index(x).ok().and_then(|x| x.section_index()).and_then(|i| paths.get(&i)) else { continue };
            let d = s.data().ok()?;
            let at = at as usize;
            let line = match d.get(at + 8..at + 16) { Some(l) if u64::from_le_bytes(l.try_into().ok()?) == *len => word(d, at + 16).unwrap_or(0), _ => 0 };
            into.entry(path.clone()).or_default().insert(line);
        }
    }
    Some(())
}

pub fn of_rlib(data: &[u8]) -> Option<Symbols> {
    let mut objects = Vec::new();
    for m in ArchiveFile::parse(data).ok()?.members() {
        let m = m.ok()?;
        if m.name().ends_with(b".o") { objects.push(m.data(data).ok()?); }
    }
    // A big crate has hundreds of them, and whoever waits for this one is often the last link of a build.
    let mut s = Symbols::default();
    for o in crate::state::for_each(&objects, |o| { let mut s = Symbols::default(); s.add_object(o).map(|()| s) }) { s.join(o?); }
    s.finish();
    Some(s)
}

/// Exact bytes of the metadata member.
#[cfg(test)]
pub fn metadata(rlib: &[u8]) -> Option<&[u8]> {
    ArchiveFile::parse(rlib).ok()?.members().filter_map(Result::ok).find(|m| m.name() == b"lib.rmeta")?.data(rlib).ok()
}

/// The same archive with other content for the members that `change` gives one for. `None` when it gives up or when the layout is not
/// one this code knows.
pub fn with_members(rlib: &[u8], mut change: impl FnMut(&[u8], &[u8]) -> Option<Option<Vec<u8>>>) -> Option<Vec<u8>> {
    if rlib.get(..8)? != b"!<arch>\n" { return None; }
    let names: HashMap<u64, Vec<u8>> = ArchiveFile::parse(rlib).ok()?.members().map(|m| { let m = m.ok()?; Some((m.file_range().0, m.name().to_vec())) }).collect::<Option<_>>()?;
    let (mut out, mut starts, mut lists) = (rlib[..8].to_vec(), HashMap::new(), Vec::new());
    let mut at = 8usize;
    while at < rlib.len() {
        let h = rlib.get(at..at + 60)?;
        if h.get(58..60)? != b"`\n" { return None; }
        let name = std::str::from_utf8(&h[..16]).ok()?.trim_end();
        let size: usize = std::str::from_utf8(&h[48..58]).ok()?.trim().parse().ok()?;
        let data = rlib.get(at + 60..at + 60 + size)?;
        if name == "/SYM64/" || name.starts_with("__.SYMDEF") || name == "/<ECSYMBOLS>/" { return None; }
        starts.insert(at, out.len());
        let new = match names.get(&(at as u64 + 60)) { Some(n) if name != "/" && name != "//" => change(n, data)?, _ => None };
        // The symbol tables in front hold the offset of every member.
        if name == "/" { lists.push((out.len() + 60, size)); }
        let new = new.as_deref().unwrap_or(data);
        out.extend_from_slice(&h[..48]);
        out.extend_from_slice(format!("{:<10}", new.len()).as_bytes());
        out.extend_from_slice(&h[58..60]);
        out.extend_from_slice(new);
        if new.len() & 1 == 1 { out.push(b'\n'); }
        at += 60 + size + (size & 1);
    }
    if lists.is_empty() { return None; }
    let word = |b: &[u8], o: usize| -> Option<[u8; 4]> { b.get(o..o + 4)?.try_into().ok() };
    for (i, (d, size)) in lists.into_iter().enumerate() {
        let big = i == 0;
        let n = word(&out, d)?;
        let n = if big { u32::from_be_bytes(n) } else { u32::from_le_bytes(n) } as usize;
        if 4 + n * 4 > size { return None; }
        for k in 0..n {
            let o = d + 4 + k * 4;
            let v = word(&out, o)?;
            let v = u32::try_from(*starts.get(&(if big { u32::from_be_bytes(v) } else { u32::from_le_bytes(v) } as usize))?).ok()?;
            out[o..o + 4].copy_from_slice(&if big { v.to_be_bytes() } else { v.to_le_bytes() });
        }
    }
    // Read it back: same members, and the index still points at member headers.
    let b = ArchiveFile::parse(out.as_slice()).ok()?;
    let mut again: Vec<Vec<u8>> = b.members().map(|m| Some(m.ok()?.name().to_vec())).collect::<Option<_>>()?;
    let mut before: Vec<Vec<u8>> = names.into_values().collect();
    again.sort();
    before.sort();
    if again != before { return None; }
    if let Ok(Some(symbols)) = b.symbols() {
        let heads: HashSet<u64> = starts.values().map(|s| *s as u64).collect();
        for s in symbols { if !heads.contains(&s.ok()?.offset().0) { return None; } }
    }
    Some(out)
}

/// A library whose debug information names other folders. `None`: it cannot be done, the names stay as they are.
pub fn in_folders(rlib: &[u8], folders: &[(String, String)]) -> Option<Vec<u8>> {
    let one = |data: &[u8]| -> Option<Option<Vec<u8>>> {
        let mut new = crate::debug_names::rename(data, folders).ok()?;
        // Another content needs another time.
        if let Some(n) = &mut new && let Some(at) = time_field(n) && n[at..at + 4] != [0; 4] { n[at..at + 4].fill(0); let t = time_of(n); n[at..at + 4].copy_from_slice(&t); }
        Some(new)
    };
    let objects: Vec<&[u8]> = ArchiveFile::parse(rlib).ok()?.members().map(|m| { let m = m.ok()?; Some((m.name().ends_with(b".o"), m.data(rlib).ok()?)) }).collect::<Option<Vec<_>>>()?.into_iter().filter(|m| m.0).map(|m| m.1).collect();
    // A crate above waits for the largest library of the project, and its objects have nothing to do with one another.
    let next = std::sync::atomic::AtomicUsize::new(0);
    let made: Vec<std::sync::OnceLock<Option<Option<Vec<u8>>>>> = objects.iter().map(|_| std::sync::OnceLock::new()).collect();
    let work = || while let Some(i) = Some(next.fetch_add(1, std::sync::atomic::Ordering::Relaxed)).filter(|i| *i < objects.len()) { let _ = made[i].set(one(objects[i])); };
    let threads = if rlib.len() < 8 << 20 { 1 } else { std::thread::available_parallelism().map_or(1, usize::from).min(4) };
    std::thread::scope(|s| { for _ in 1..threads { s.spawn(work); } work(); });
    let mut made = made.into_iter();
    with_members(rlib, |name, _| if name.ends_with(b".o") { made.next()?.into_inner()? } else { Some(None) })
}

/// Where an object of machine code for Windows holds the time it was made.
fn time_field(o: &[u8]) -> Option<usize> {
    // Two forms of the head. The second one with version 0 or 1 is no such object.
    let at = if o.starts_with(&[0x64, 0x86]) { 4 } else if o.starts_with(&[0, 0, 0xff, 0xff]) && o.get(4).is_some_and(|v| *v >= 2) { 8 } else { return None };
    (o.len() >= at + 4).then_some(at)
}

/// The time in the first bytes of an object; 0 when there is none.
pub fn time(head: &[u8]) -> u64 { time_field(head).map_or(0, |at| u32::from_le_bytes([head[at], head[at + 1], head[at + 2], head[at + 3]]).into()) }

pub fn is_object(o: &[u8]) -> bool { time_field(o).is_some() }

/// Source files and lines that one object names.
pub fn sources_of(o: &[u8]) -> Option<Sources> { let mut s = Symbols::default(); s.add_object(o)?; Some(s.sources) }

/// The same for one whose content was changed.
pub fn stamp_anew(o: &mut [u8]) { if let Some(at) = time_field(o) { o[at..at + 4].fill(0); } stamp(o); }

/// Gives a single object the time that stands for its content.
pub fn stamp(o: &mut [u8]) {
    if let Some(at) = time_field(o) && o[at..at + 4] == [0; 4] { let t = time_of(o); o[at..at + 4].copy_from_slice(&t); }
}

fn time_of(o: &[u8]) -> [u8; 4] {
    let h = blake3::hash(o);
    let t = [h.as_bytes()[0], h.as_bytes()[1], h.as_bytes()[2], h.as_bytes()[3]];
    if t == [0; 4] { [1, 0, 0, 0] } else { t }
}

/// What `link.exe` needs to see which objects of a library are the ones of last time: rustc writes no time into them, and gives them
/// a new name in every run. Here the time is made from the content, and the word of the run in the names is always the same.
/// Returns the places to change, or nothing when the library has all that.
pub fn stamps(rlib: &[u8]) -> Vec<(usize, Vec<u8>)> {
    let (mut out, mut objects) = (Vec::new(), Vec::new());
    if rlib.get(..8) != Some(b"!<arch>\n") { return out; }
    let mut at = 8;
    while let Some(h) = rlib.get(at..at + 60) {
        let Some(size) = std::str::from_utf8(&h[48..58]).ok().and_then(|s| s.trim().parse::<usize>().ok()) else { return Vec::new() };
        let Some(data) = rlib.get(at + 60..at + 60 + size) else { return Vec::new() };
        if h.starts_with(b"// ") {
            for i in memchr::memmem::find_iter(data, b".rcgu.o") {
                let Some(run) = i.checked_sub(RUN.len()) else { continue };
                if run > 0 && data[run - 1] == b'.' && data[run..i].iter().all(u8::is_ascii_alphanumeric) && data[run..i] != *RUN { out.push((at + 60 + run, RUN.to_vec())); }
            }
        } else if let Some(f) = time_field(data) && data[f..f + 4] == [0; 4] { objects.push((at + 60 + f, data)); }
        at += 60 + size + (size & 1);
    }
    out.extend(objects.iter().map(|o| o.0).zip(crate::state::for_each(&objects, |o| time_of(o.1).to_vec())));
    out
}

/// Where a member called `lib.rmeta` lies in the file: its head and the length of its content. Reads only the heads.
fn find_metadata(f: &mut std::fs::File) -> Option<(u64, usize)> {
    use std::io::{Read, Seek, SeekFrom};
    let end = f.metadata().ok()?.len();
    let mut magic = [0; 8];
    f.seek(SeekFrom::Start(0)).ok()?;
    f.read_exact(&mut magic).ok()?;
    if &magic != b"!<arch>\n" { return None; }
    let (mut at, mut h) = (8, [0; 60]);
    while at + 60 <= end {
        f.seek(SeekFrom::Start(at)).ok()?;
        f.read_exact(&mut h).ok()?;
        if h[58..60] != *b"`\n" { return None; }
        let size: usize = std::str::from_utf8(&h[48..58]).ok()?.trim().parse().ok()?;
        if h.starts_with(NAME) { return (at + 60 + size as u64 <= end).then_some((at, size)); }
        at += 60 + (size + (size & 1)) as u64;
    }
    None
}

/// The metadata inside of a library. Nothing else of the file is read.
pub fn metadata_in(library: &std::path::Path) -> Option<Vec<u8>> {
    use std::io::{Read, Seek, SeekFrom};
    let mut f = std::fs::File::open(library).ok()?;
    let (at, size) = find_metadata(&mut f)?;
    let mut meta = vec![0; size];
    f.seek(SeekFrom::Start(at + 60)).ok()?;
    f.read_exact(&mut meta).ok()?;
    Some(meta)
}

/// Changes the hashes of other crates in the metadata of a library or a metadata file, where they are. `names`: so many names of the file
/// are ours. If it has more, somebody else uses it too, and a new file is written.
pub fn change_hashes(file: &std::path::Path, changes: &[([u8; 16], [u8; 16])], names: u32) -> std::io::Result<()> {
    use std::io::{Error, Read, Seek, SeekFrom, Write};
    let mut f = std::fs::File::options().read(true).write(true).open(file)?;
    let (from, size) = if file.extension().is_some_and(|e| e == "rlib") {
        find_metadata(&mut f).map(|(at, size)| (at + 60, size)).ok_or_else(|| Error::other("unknown library format"))?
    } else { (0, usize::try_from(f.metadata()?.len()).map_err(Error::other)?) };
    if ravust_os::names_of(&f).is_none_or(|n| n > names) {
        drop(f);
        let mut data = std::fs::read(file)?;
        let part = usize::try_from(from).ok().and_then(|a| data.get_mut(a..a + size)).ok_or_else(|| Error::other("unknown library format"))?;
        for (a, b) in changes { crate::meta::replace(part, a, b); }
        return crate::state::write_atomic(file, &data);
    }
    let mut meta = vec![0; size];
    f.seek(SeekFrom::Start(from))?;
    f.read_exact(&mut meta)?;
    for (a, b) in changes {
        for at in memchr::memmem::find_iter(&meta, a) { f.seek(SeekFrom::Start(from + at as u64))?; f.write_all(b)?; }
    }
    Ok(())
}

const NAME: &[u8; 16] = b"lib.rmeta/      ";
/// Nobody looks for a member with this name. Everything here that skips metadata skips it too.
const OLD: &[u8; 16] = b"lib.rmeta.new/  ";

/// Gives the library `new`, which rustc has just written and nobody else has, the metadata of `from`. The objects stay where they are:
/// the metadata goes to the end, and the one that was there gets another name. A library of 300 MB is not written a second time.
pub fn take_metadata(new: &std::path::Path, from: &std::path::Path) -> Option<()> {
    use std::io::{Read, Seek, SeekFrom, Write};
    let mut f = std::fs::File::open(from).ok()?;
    let (at, size) = find_metadata(&mut f)?;
    let mut meta = vec![0; 60 + size];
    f.seek(SeekFrom::Start(at)).ok()?;
    f.read_exact(&mut meta).ok()?;
    if size & 1 == 1 { meta.push(b'\n'); }
    let mut n = std::fs::File::options().read(true).write(true).open(new).ok()?;
    let (there, _) = find_metadata(&mut n)?;
    let end = n.seek(SeekFrom::End(0)).ok()?;
    // A library whose last member has an odd length ends with a line feed.
    if end & 1 == 1 { return None; }
    n.write_all(&meta).ok()?;
    n.seek(SeekFrom::Start(there)).ok()?;
    n.write_all(OLD).ok()?;
    (find_metadata(&mut n)? == (end, size)).then_some(())
}

const RUN: &[u8; 7] = b"0000000";

/// The library that [`stamp_file`] wrote into last, by size and time. A call makes one.
static LAST: std::sync::Mutex<Option<((u64, u128), Vec<u8>)>> = std::sync::Mutex::new(None);
/// The content of a library, which this process may have at hand.
pub fn library(file: &std::path::Path) -> std::io::Result<Vec<u8>> {
    let last = LAST.lock().ok().and_then(|mut l| l.take());
    match last { Some((s, data)) if crate::state::stamp(file) == Some(s) => Ok(data), _ => std::fs::read(file) }
}

/// Writes [`stamps`] into a library. `own`: nobody else has this file, so it can be changed where it is.
pub fn stamp_file(file: &std::path::Path, own: bool) -> std::io::Result<()> {
    use std::io::{Seek, SeekFrom, Write};
    let stamp = || crate::state::stamp(file);
    // This process has just done that, and reading a big library takes a while.
    if !own && LAST.lock().is_ok_and(|l| l.as_ref().is_some_and(|(s, _)| stamp() == Some(*s))) { return Ok(()); }
    let mut data = std::fs::read(file)?;
    let new = stamps(&data);
    if own {
        if !new.is_empty() {
            let mut f = std::fs::File::options().write(true).open(file)?;
            for (at, b) in new { f.seek(SeekFrom::Start(at as u64))?; f.write_all(&b)?; data[at..at + b.len()].copy_from_slice(&b); }
        }
        if let Ok(mut l) = LAST.lock() { *l = stamp().map(|s| (s, data)); }
        return Ok(());
    }
    if new.is_empty() { return Ok(()); }
    for (at, b) in new { data[at..at + b.len()].copy_from_slice(&b); }
    crate::state::write_atomic(file, &data)
}

/// Old objects cut down to the functions in `need`. The metadata may promise generic functions that the new objects no
/// longer hold because the crate itself stopped using them (`gone`). The old machine code is still right: its source is
/// visible code, which did not change. Every other symbol of the old objects becomes a reference to the new ones.
pub fn only(rlib: &[u8], gone: &[u64], need: &[u64]) -> Option<Vec<Vec<u8>>> {
    use object::{ObjectSection, RelocationTarget};
    let mut keep: HashSet<u64> = need.iter().copied().collect();
    let mut objects = Vec::new();
    for m in ArchiveFile::parse(rlib).ok()?.members() {
        let m = m.ok()?;
        if !m.name().ends_with(b".o") { continue; }
        let data = m.data(rlib).ok()?;
        objects.push((data, object::File::parse(data).ok()?, partners(data)?));
    }
    // What the kept functions call may be gone as well.
    loop {
        let before = keep.len();
        for (_, file, partner) in &objects {
            let home: HashSet<usize> = file.symbols().filter(|s| s.is_global() && s.name_bytes().is_ok_and(|n| keep.contains(&hash64(n)))).filter_map(|s| s.section_index()).map(|i| i.0).collect();
            if home.is_empty() { continue; }
            for s in file.sections().filter(|s| home.contains(&s.index().0) || partner.get(&s.index().0).is_some_and(|p| home.contains(p))) {
                for (_, r) in s.relocations() {
                    let RelocationTarget::Symbol(x) = r.target() else { continue };
                    let x = file.symbol_by_index(x).ok()?;
                    let h = hash64(x.name_bytes().ok()?);
                    if x.is_global() && gone.contains(&h) { keep.insert(h); }
                }
            }
        }
        if keep.len() == before { break; }
    }
    let mut out = Vec::new();
    for (data, file, partner) in &objects {
        if file.symbols().any(|s| s.is_global() && !s.is_undefined() && s.name_bytes().is_ok_and(|n| keep.contains(&hash64(n)))) { out.push(cut(data, file, partner, gone, &keep)?); }
    }
    Some(out)
}

/// Offset of the symbol table, size of a symbol, offset of the section headers.
pub fn tables(data: &[u8]) -> Option<(usize, usize, usize)> {
    let word = |o: usize| -> Option<usize> { Some(u32::from_le_bytes(data.get(o..o + 4)?.try_into().ok()?) as usize) };
    match object::FileKind::parse(data).ok()? {
        object::FileKind::Coff => Some((word(8)?, 18, 20 + (word(16)? & 0xffff))),
        object::FileKind::CoffBig => Some((word(48)?, 20, 56)),
        _ => None,
    }
}

/// Sections that live and die with another one (unwind tables of a function): their number, and that of the other.
fn partners(data: &[u8]) -> Option<HashMap<usize, usize>> {
    let (table, size, _) = tables(data)?;
    let count_at = if size == 18 { 12 } else { 52 };
    let count = u32::from_le_bytes(data.get(count_at..count_at + 4)?.try_into().ok()?) as usize;
    let mut out = HashMap::new();
    let mut i = 0;
    while i < count {
        let s = data.get(table + i * size..table + (i + 1) * size)?;
        let (section, class, aux) = if size == 18 { (i32::from(i16::from_le_bytes([s[12], s[13]])), s[16], s[17]) } else { (i32::from_le_bytes([s[12], s[13], s[14], s[15]]), s[18], s[19]) };
        // The record behind a static symbol of a section says how the linker treats it; 5 is "together with".
        if class == 3 && aux > 0 && section > 0 {
            let a = data.get(table + (i + 1) * size..table + (i + 2) * size)?;
            if a[14] == 5 { out.insert(section as usize, usize::from(u16::from_le_bytes([a[12], a[13]])) | if size == 20 { usize::from(u16::from_le_bytes([a[16], a[17]])) << 16 } else { 0 }); }
        }
        i += 1 + usize::from(aux);
    }
    Some(out)
}

/// Every function that is not kept becomes local to the object, where nothing uses it any more, and the kept ones call the
/// new version through an added reference.
fn cut(data: &[u8], file: &object::File<'_>, partner: &HashMap<usize, usize>, gone: &[u64], keep: &HashSet<u64>) -> Option<Vec<u8>> {
    let (table, size, sections) = tables(data)?;
    let at_count = if size == 18 { 12 } else { 52 };
    let word = |o: usize| -> Option<u32> { Some(u32::from_le_bytes(data.get(o..o + 4)?.try_into().ok()?)) };
    let count = word(at_count)? as usize;
    let end = table + count * size;
    let class = size - 2;
    let mut out = data.get(..end)?.to_vec();
    let mut home = HashSet::new();
    // Index of a dropped symbol, or of one that nobody defines any more.
    let (mut dropped, mut nowhere) = (HashSet::new(), HashSet::new());
    for s in file.symbols().filter(|s| s.is_global()) {
        let h = hash64(s.name_bytes().ok()?);
        let i = s.index().0;
        if s.is_undefined() {
            if !gone.contains(&h) || keep.contains(&h) { continue; }
            // Only dead code names it. A constant without a section asks the linker for nothing.
            nowhere.insert(i);
            let at = table + i * size;
            out[at + 12..at + class - 2].fill(0xff);
            out[at + class] = 3;
            continue;
        }
        if keep.contains(&h) { home.insert(s.section_index()?.0); continue; }
        dropped.insert(i);
        out[table + i * size + class] = 3;
    }
    let (mut added, mut index) = (Vec::new(), HashMap::new());
    for n in 1..=file.sections().count() {
        let header = sections + (n - 1) * 40;
        let (mut from, mut relocations) = (word(header + 24)? as usize, word(header + 32)? as usize & 0xffff);
        // More than 65535: the first entry holds the number.
        if word(header + 36)? & 0x0100_0000 != 0 && relocations == 0xffff { relocations = (word(from)? as usize).checked_sub(1)?; from += 10; }
        let kept = home.contains(&n) || partner.get(&n).is_some_and(|p| home.contains(p));
        for r in 0..relocations {
            let at = from + r * 10;
            let to = word(at + 4)? as usize;
            if !kept {
                // Dead code; type 0 means "nothing to do".
                if nowhere.contains(&to) { out.get_mut(at + 8..at + 10)?.fill(0); }
            } else if dropped.contains(&to) && !home.contains(&file.symbol_by_index(object::SymbolIndex(to)).ok()?.section_index()?.0) {
                let new = *index.entry(to).or_insert_with(|| {
                    let mut s = data[table + to * size..table + (to + 1) * size].to_vec();
                    s[8..class].fill(0);
                    s[class] = 2;
                    s[class + 1] = 0;
                    added.extend_from_slice(&s);
                    count + added.len() / size - 1
                });
                out.get_mut(at + 4..at + 8)?.copy_from_slice(&u32::try_from(new).ok()?.to_le_bytes());
            }
        }
    }
    out.get_mut(at_count..at_count + 4)?.copy_from_slice(&u32::try_from(count + added.len() / size).ok()?.to_le_bytes());
    out.extend_from_slice(&added);
    // The table of long names follows the symbols.
    out.extend_from_slice(data.get(end..)?);
    object::File::parse(out.as_slice()).ok()?;
    Some(out)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::{stamps, time_of};

    fn archive(members: &[(&str, &[u8])]) -> Vec<u8> {
        let mut a = b"!<arch>\n".to_vec();
        for (n, d) in members {
            a.extend(format!("{n:<16}{:<12}{:<6}{:<6}{:<8}{:<10}`\n", 0, 0, 0, 644, d.len()).bytes());
            a.extend_from_slice(d);
            if d.len() & 1 == 1 { a.push(b'\n'); }
        }
        a
    }
    fn stamped(mut a: Vec<u8>) -> Vec<u8> { for (at, b) in stamps(&a) { a[at..at + b.len()].copy_from_slice(&b); } a }

    #[test]
    fn times_follow_the_content() {
        let small = |last: u8| [&[0x64, 0x86, 1, 0, 0, 0, 0, 0], &[7u8; 30][..], &[last]].concat();
        let big = [&[0u8, 0, 0xff, 0xff, 2, 0, 0x64, 0x86, 0, 0, 0, 0][..], &[9; 30]].concat();
        // What a library holds for a function of a DLL begins the same way, and its fields are others.
        let import = [&[0u8, 0, 0xff, 0xff, 0, 0, 0x64, 0x86, 0, 0, 0, 0][..], &[9; 30]].concat();
        let make = |run: &str, last: u8| archive(&[("//", format!("a.b.{run}.rcgu.o/\na.c.{run}.rcgu.o/\n").as_bytes()), ("/0", &small(last)), ("/20", &big), ("i.dll/", &import), ("lib.rmeta/", b"rust")]);
        let one = stamped(make("0abc123", 1));
        assert_eq!(one, stamped(make("1xyz789", 1)), "the run's name is gone");
        let two = stamped(make("0abc123", 2));
        let places: Vec<usize> = (0..one.len()).filter(|i| one[*i] != two[*i]).collect();
        // Another content: another time, only in that object.
        let object = one.windows(4).position(|w| w == [0x64, 0x86, 1, 0]).unwrap_or_default();
        assert!(places.contains(&(object + 38)) && places.iter().all(|p| (object + 4..object + 8).contains(p) || *p == object + 38) && places.len() > 1, "{places:?}");
        assert_eq!(one[object + 4..object + 8], time_of(&small(1)));
        assert!(one.windows(import.len()).any(|w| w == import), "import objects stay as they are");
        assert!(stamps(&one).is_empty(), "once is enough");
        // The metadata of another library, without writing the objects again.
        let file = |n: &str| std::env::temp_dir().join(format!("ravust-take-{}-{n}", std::process::id()));
        let (new, from) = (file("new"), file("from"));
        for last in [&b"rust"[..], b"old metadata", b"odd"] {
            std::fs::write(&new, &one).unwrap();
            std::fs::write(&from, archive(&[("/0", &small(5)), ("lib.rmeta/", last)])).unwrap();
            super::take_metadata(&new, &from).unwrap();
            let made = std::fs::read(&new).unwrap();
            assert_eq!(super::metadata(&made), Some(last));
            assert_eq!(made[..object + 38], one[..object + 38]);
            assert_eq!(made.len(), one.len() + 60 + last.len().next_multiple_of(2));
            let all: Vec<Vec<u8>> = object::read::archive::ArchiveFile::parse(&*made).unwrap().members().map(|m| m.unwrap().name().to_vec()).collect();
            assert_eq!(all.iter().filter(|n| *n == b"lib.rmeta").count(), 1, "{all:?}");
        }
        std::fs::write(&from, archive(&[("/0", &small(5))])).unwrap();
        assert!(super::take_metadata(&new, &from).is_none() && super::take_metadata(&from, &new).is_none());
        for f in [new, from] { let _ = std::fs::remove_file(f); }
        assert!(stamps(&one[..one.len() - 3]).is_empty() && stamps(b"!<arch>\nshort").is_empty() && stamps(b"").is_empty(), "an unknown layout is left alone");
    }

    #[test]
    fn hashes_change_in_our_own_file_only() {
        let file = |n: &str| std::env::temp_dir().join(format!("ravust-hash-{}-{n}", std::process::id()));
        let meta = [&b"head"[..], &[5; 16], b"middle", &[5; 16], &[6; 16], b"end"].concat();
        let changed = [&b"head"[..], &[8; 16], b"middle", &[8; 16], &[9; 16], b"end"].concat();
        // The same bytes in an object are no hash.
        let make = |m: &[u8]| archive(&[("/0", &[&[0x64, 0x86][..], &[5; 20]].concat()), ("lib.rmeta/", m)]);
        for (end, before, after) in [("a.rlib", make(&meta), make(&changed)), ("a.rmeta", meta.clone(), changed.clone())] {
            let (kept, out, other) = (file(end), file(&format!("out.{end}")), file(&format!("other.{end}")));
            std::fs::write(&kept, &before).unwrap();
            std::fs::hard_link(&kept, &out).unwrap();
            super::change_hashes(&kept, &[([5; 16], [8; 16]), ([6; 16], [9; 16])], 2).unwrap();
            assert_eq!(std::fs::read(&kept).unwrap(), after);
            assert_eq!(std::fs::read(&out).unwrap(), after, "changed where it is");
            // A third name: somebody else has the file.
            std::fs::hard_link(&kept, &other).unwrap();
            super::change_hashes(&kept, &[([8; 16], [5; 16]), ([9; 16], [6; 16])], 2).unwrap();
            assert_eq!(std::fs::read(&kept).unwrap(), before);
            assert_eq!(std::fs::read(&other).unwrap(), after, "not ours alone");
            for f in [kept, out, other] { std::fs::remove_file(f).unwrap(); }
        }
    }

    /// The smallest object for Windows, with one section of this name.
    fn object_with(section: &str) -> Vec<u8> {
        let mut o = [&[0x64u8, 0x86, 1, 0][..], &[0; 4], &64u32.to_le_bytes(), &0u32.to_le_bytes(), &[0; 4]].concat();
        // A name of more than eight letters stands in the list of long names, whose first four bytes are its length.
        o.extend(b"/4\0\0\0\0\0\0");
        for n in [0u32, 0, 4, 60, 0, 0, 0, 0x4200_0040] { o.extend(n.to_le_bytes()); }
        o.extend(4u32.to_le_bytes());
        o.extend((section.len() as u32 + 5).to_le_bytes());
        o.extend(section.as_bytes());
        o.push(0);
        o
    }

    #[test]
    fn only_debug_information_that_is_understood() {
        let known = |o: &[u8]| super::Symbols::default().add_object(o).is_some();
        assert!(known(&object_with(".debug$S__")) && known(&object_with(".rdata$cst")));
        assert!(!known(&object_with(".debug_line")) && !known(&object_with(".debug_info")) && !known(&object_with(".zdebug_info")));
        // One for Linux without any, and one for a processor whose tables only the linker finishes.
        let mut elf = [&b"\x7fELF\x02\x01\x01"[..], &[0; 9], &[1, 0, 62, 0, 1, 0, 0, 0], &[0; 32], &[64, 0, 0, 0, 0, 0, 64, 0, 0, 0, 0, 0]].concat();
        elf.resize(64, 0);
        assert!(object::File::parse(&*elf).is_ok() && known(&elf));
        elf[18] = 243;
        assert!(object::File::parse(&*elf).is_ok() && !known(&elf));
    }

    /// By hand: where the time goes when a large library of the project is taken. `RAVUST_LIBRARY` names a packed one.
    #[test]
    #[ignore = "needs a library"]
    fn how_long_a_large_library_takes() {
        let Some(f) = std::env::var_os("RAVUST_LIBRARY").map(std::path::PathBuf::from) else { return };
        let from = vec![(std::env::var("RAVUST_FROM").unwrap(), std::env::var("RAVUST_TO").unwrap())];
        for _ in 0..3 {
            let t = std::time::Instant::now(); let data = crate::cold::store::read(&f).unwrap(); let a = t.elapsed();
            let t = std::time::Instant::now(); let _ = blake3::hash(&data); let h = t.elapsed();
            let t = std::time::Instant::now(); let new = super::in_folders(&data, &from); let b = t.elapsed();
            let n = new.unwrap_or_default(); let to = f.with_extension("out");
            let t = std::time::Instant::now(); std::fs::write(&to, &n).unwrap(); let c = t.elapsed();
            println!("{} MB: unpacked {a:?}, of that the hash {h:?}, names {b:?} ({} MB), written {c:?}", data.len() >> 20, n.len() >> 20);
        }
    }
}
