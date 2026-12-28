//! Which source lines an object for Linux names: in its line tables, in what the debug information says about functions, inlined calls and
//! variables, and in the `Location` behind every panic. Everything this code does not know leads to `None`, and then the crate above an edit
//! is compiled.

use crate::objects::{Sources, tidy};
use gimli::{EndianSlice, RunTimeEndian, SectionId};
use object::{Architecture, Object, ObjectSection as _, ObjectSymbol, RelocationKind, RelocationTarget};
use std::collections::{BTreeMap, HashMap};

type Reader<'a> = EndianSlice<'a, RunTimeEndian>;
type Unit<'a> = gimli::Unit<Reader<'a>>;

pub fn lines(file: &object::File<'_>, into: &mut Sources) -> Option<()> {
    // On others a table can hold places that only the linker works out.
    if !matches!(file.architecture(), Architecture::X86_64 | Architecture::Aarch64 | Architecture::I386 | Architecture::Arm) { return None; }
    tables(file, into)?;
    texts(file, into)
}

/// The section with the numbers that the linker would write into it: where a text or a table begins.
fn linked(file: &object::File<'_>, name: &str) -> Option<Vec<u8>> {
    let Some(s) = file.section_by_name(name) else { return Some(Vec::new()) };
    if s.compressed_file_range().ok()?.format != object::CompressionFormat::None { return None; }
    let mut data = s.data().ok()?.to_vec();
    for (at, r) in s.relocations() {
        // The place of a variable of a thread, for example. No line depends on it.
        if r.kind() != RelocationKind::Absolute { continue; }
        let base = match r.target() {
            RelocationTarget::Symbol(i) => file.symbol_by_index(i).ok()?.address(),
            RelocationTarget::Section(_) | RelocationTarget::Absolute => 0,
            _ => return None,
        };
        let (at, long) = (usize::try_from(at).ok()?, usize::from(r.size()) / 8);
        let place = data.get_mut(at..at.checked_add(long)?).filter(|p| p.len() == 4 || p.len() == 8)?;
        let mut old = [0; 8];
        old[..long].copy_from_slice(place);
        let old = if r.has_implicit_addend() { u64::from_le_bytes(old) } else { 0 };
        place.copy_from_slice(&base.wrapping_add_signed(r.addend()).wrapping_add(old).to_le_bytes()[..long]);
    }
    Some(data)
}

/// Lines by the number of their file. The same few stand there thousands of times.
type Found = HashMap<u64, Vec<u32>>;

fn note(found: &mut Found, file: u64, line: u64) -> Option<()> {
    // Line 0 is code that belongs to no place in the source.
    if line == 0 { return Some(()); }
    let line = u32::try_from(line).ok()?;
    let l = found.entry(file).or_default();
    if l.last() != Some(&line) { l.push(line); }
    Some(())
}

fn tables(file: &object::File<'_>, into: &mut Sources) -> Option<()> {
    if !file.is_little_endian() { return None; }
    // Half of what the compiler knows lies in a file of its own then. An older way to press the tables has other names for them.
    if file.sections().any(|s| s.name_bytes().is_ok_and(|n| n.ends_with(b".dwo") || n.starts_with(b".zdebug_"))) { return None; }
    let load = |id: SectionId| match id {
        SectionId::DebugInfo | SectionId::DebugAbbrev | SectionId::DebugLine | SectionId::DebugStr | SectionId::DebugLineStr | SectionId::DebugStrOffsets | SectionId::DebugAddr => linked(file, id.name()).ok_or(()),
        _ => Ok(Vec::new()),
    };
    let sections = gimli::DwarfSections::load(load).ok()?;
    let all = file.section_by_name(".debug_line").map_or(0, |s| s.size());
    let dwarf = sections.borrow(|d| EndianSlice::new(d, RunTimeEndian::Little));
    let (mut units, mut seen) = (dwarf.units(), 0);
    while let Some(head) = units.next().ok()? {
        let unit = dwarf.unit(head).ok()?;
        let mut found = Found::new();
        if let Some(program) = unit.line_program.clone() {
            let h = program.header();
            // The length of a table does not count the field it stands in.
            seen += h.unit_length() + usize::from(h.format().initial_length_size());
            let mut rows = program.rows();
            while let Some((_, row)) = rows.next_row().ok()? {
                if !row.end_sequence() && let Some(l) = row.line() { note(&mut found, row.file_index(), l.get())?; }
            }
        }
        about(&unit, &mut found)?;
        for (number, mut lines) in found {
            lines.sort_unstable();
            lines.dedup();
            into.entry(name_of(&dwarf, &unit, number)?).or_default().extend(lines);
        }
    }
    // A table that belongs to no unit says something that nobody has read.
    (seen as u64 == all).then_some(())
}

/// The places that stand beside a function, a variable or an inlined call.
fn about(unit: &Unit<'_>, found: &mut Found) -> Option<()> {
    let mut entries = unit.entries_raw(None).ok()?;
    // A function that is made says only what differs from what was said about it before.
    let (mut files, mut open): (HashMap<usize, u64>, Vec<(usize, u64)>) = (HashMap::new(), Vec::new());
    while !entries.is_empty() {
        let at = entries.next_offset().0;
        let Some(kind) = entries.read_abbreviation().ok()? else { continue };
        let (mut declared, mut called, mut before) = ((None, None), (None, None), None);
        for spec in kind.attributes() {
            let a = entries.read_attribute(*spec).ok()?;
            match a.name() {
                gimli::DW_AT_decl_file => declared.0 = Some(a.udata_value()?),
                gimli::DW_AT_decl_line => declared.1 = Some(a.udata_value()?),
                gimli::DW_AT_call_file => called.0 = Some(a.udata_value()?),
                gimli::DW_AT_call_line => called.1 = Some(a.udata_value()?),
                gimli::DW_AT_specification | gimli::DW_AT_abstract_origin => match a.raw_value() {
                    gimli::AttributeValue::UnitRef(o) => before = Some(o.0),
                    // One in another unit.
                    gimli::AttributeValue::DebugInfoRef(o) => before = Some(o.to_unit_offset(&unit.header)?.0),
                    _ => return None,
                },
                gimli::DW_AT_GNU_dwo_name | gimli::DW_AT_dwo_name => return None,
                _ => {}
            }
        }
        if let Some(f) = declared.0 { files.insert(at, f); }
        match (declared, before) {
            ((Some(f), Some(l)), _) => note(found, f, l)?,
            ((None, Some(l)), Some(o)) => open.push((o, l)),
            // The same line in another file: which one it is stands elsewhere.
            ((Some(f), None), _) => found.entry(f).or_default().push(0),
            ((None, Some(_)), None) => return None,
            ((None, None), _) => {}
        }
        match called { (Some(f), Some(l)) => note(found, f, l)?, (None, None) => {} _ => return None }
    }
    for (o, l) in open { note(found, *files.get(&o)?, l)?; }
    Some(())
}

/// The whole name of a file.
fn name_of(dwarf: &gimli::Dwarf<Reader<'_>>, unit: &Unit<'_>, number: u64) -> Option<String> {
    let header = unit.line_program.as_ref()?.header();
    let file = header.file(number)?;
    let text = |v| dwarf.attr_string(unit, v).ok().map(|s| s.slice());
    let (name, folder) = (text(file.path_name())?, match file.directory(header) { Some(d) => text(d)?, None => b"" });
    let work = unit.comp_dir.map(|s| s.slice()).unwrap_or_default();
    let mut whole = Vec::new();
    for part in [work, folder, name] {
        if part.starts_with(b"/") { whole.clear(); } else if !whole.is_empty() && !part.is_empty() { whole.push(b'/'); }
        whole.extend_from_slice(part);
    }
    Some(tidy(&whole))
}

/// Names of source files that stand in the data. When a `Location` leads to one its line counts, in every other case any line of the file could be meant.
fn texts(file: &object::File<'_>, into: &mut Sources) -> Option<()> {
    /// A text, where the name begins in it, and whether something leads to it.
    struct Name { from: usize, to: usize, name: String, led: bool }
    // `.llvmbc` is the same code once more for the linker, with all names in one piece.
    let is_debug = |s: &object::Section<'_, '_>| s.name_bytes().is_ok_and(|n| [&b".debug"[..], b".rmeta", b".llvmbc", b".llvmcmd"].iter().any(|k| n.starts_with(k)));
    let mut names: BTreeMap<usize, Vec<Name>> = BTreeMap::new();
    for s in file.sections().filter(|s| !is_debug(s)) {
        let d = s.data().ok()?;
        let mut last = 0;
        for at in memchr::memmem::find_iter(d, b".rs") {
            if d.get(at + 3).is_some_and(|c| c.is_ascii_alphanumeric() || *c == b'_') { continue; }
            let mut from = at;
            while from > last && at - from < 4096 && !matches!(d[from - 1], 0..=31 | b'"' | b'<' | b'>' | b'|' | b'*' | b'?') { from -= 1; }
            last = at + 3;
            if from < at { names.entry(s.index().0).or_default().push(Name { from, to: at + 3, name: tidy(&d[from..at + 3]), led: false }); }
        }
    }
    if names.is_empty() { return Some(()); }
    for s in file.sections().filter(|s| !is_debug(s)) {
        // A `Location`: where the name is, its length, line and column.
        let d = s.data().ok()?;
        let place = if s.size() == 24 && file.is_64() { Some((u64::from_le_bytes(d.get(8..16)?.try_into().ok()?), u32::from_le_bytes(d.get(16..20)?.try_into().ok()?))) } else { None };
        for (at, r) in s.relocations() {
            let RelocationTarget::Symbol(i) = r.target() else { continue };
            let x = file.symbol_by_index(i).ok()?;
            let Some(names) = x.section_index().and_then(|i| names.get_mut(&i.0)) else { continue };
            let to = i128::from(x.address()) + i128::from(r.addend());
            let whole = r.kind() == RelocationKind::Absolute && r.size() == 64 && !r.has_implicit_addend();
            for n in names.iter_mut() {
                let (from, end) = (n.from as i128, n.to as i128);
                // Code counts from the end of the command, which lies up to eight bytes behind the number.
                if !(if whole { (from..end).contains(&to) } else { (from - 8..end).contains(&to) }) { continue; }
                n.led = true;
                let line = place.filter(|(long, _)| whole && at == 0 && to == from && i128::from(*long) == end - from).map_or(0, |p| p.1);
                into.entry(n.name.clone()).or_default().insert(line);
            }
        }
    }
    for n in names.into_values().flatten().filter(|n| !n.led) { into.entry(n.name).or_default().insert(0); }
    Some(())
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    #![allow(clippy::unwrap_used)]
    use crate::objects::{Symbols, of_rlib};
    use std::collections::BTreeSet;
    use std::path::Path;
    use std::process::Command;

    const LOW: &str = "\
pub fn plain() -> u32 {
    11
}
#[inline(always)]
pub fn inlined(x: u32) -> u32 {
    x.wrapping_mul(3)
}
pub fn generic<T: Copy>(v: &[T]) -> T {
    let first = v[0];
    if v.len() > 7 { panic!(\"too long\"); }
    first
}
#[macro_export]
macro_rules! here { () => { file!() } }
#[inline(always)]
pub fn name() -> &'static str {
    file!()
}
";
    const HIGH: &str = "pub fn show(v: &[u32]) -> u32 { low::generic(v) + low::inlined(low::plain()) }\n";

    /// The lines of `low.rs` that `high.rs` holds, compiled in this way.
    fn held(dir: &Path, high: &str, options: &[&str]) -> Option<BTreeSet<u32>> {
        let _ = std::fs::remove_dir_all(dir);
        std::fs::create_dir_all(dir.join("Src")).unwrap();
        for (f, t) in [("Src/low.rs", LOW), ("high.rs", high)] { std::fs::write(dir.join(f), t).unwrap(); }
        for (f, more) in [("Src/low.rs", &[][..]), ("high.rs", &["--extern", "low=liblow.rlib"])] {
            let o = Command::new("rustc").args(["--edition=2024", "--crate-type=lib", f]).args(options).args(more).current_dir(dir).output().unwrap();
            assert!(o.status.success(), "{options:?}: {}", String::from_utf8_lossy(&o.stderr));
        }
        let s: Symbols = of_rlib(&std::fs::read(dir.join("libhigh.rlib")).unwrap())?;
        let whole = std::fs::canonicalize(dir).unwrap().join("Src/low.rs").to_string_lossy().into_owned();
        // The name in a `Location` is the one of the call.
        assert!(s.sources.keys().filter(|f| f.contains("low.rs")).all(|f| *f == whole || f == "Src/low.rs"), "{:?}", s.sources.keys());
        Some(s.sources.iter().filter(|(f, _)| f.contains("low.rs")).flat_map(|(_, l)| l.iter().copied()).collect())
    }

    #[test]
    fn lines_of_another_crate() {
        let dir = std::env::temp_dir().join(format!("dwarf-lines-{}", std::process::id()));
        for more in [&["-Cdebuginfo=2"][..], &["-Cdebuginfo=1"], &["-Cdebuginfo=line-tables-only"], &["-Cdebuginfo=2", "-Cincremental=i"], &["-Cdebuginfo=2", "-Cdwarf-version=5"], &["-Cdebuginfo=2", "-Cdwarf-version=2"], &["-Cdebuginfo=2", "-O"], &["-Cdebuginfo=2", "-Copt-level=1", "-Cdwarf-version=5"], &["-Cdebuginfo=2", "-Ccodegen-units=1"]] {
            let lines = held(&dir, HIGH, more);
            assert!(lines.is_some(), "{more:?}: a form that is not known");
            let lines = lines.unwrap();
            // The optimiser makes one number of the inlined call, and no line of it is left. That is why such a crate always counts as a user (`State::traces`).
            let folds = more.iter().any(|o| *o == "-O" || o.starts_with("-Copt-level"));
            assert!([8, 9, 10].iter().all(|l| lines.contains(l)) && (folds || lines.contains(&5) || lines.contains(&6)), "{more:?}: {lines:?}");
            assert!(!lines.contains(&0) && [1, 2, 3, 14, 16, 17].iter().all(|l| !lines.contains(l)), "{more:?}: {lines:?}");
        }
        // The name of the file alone: nobody knows for which line it stands.
        for high in ["pub fn show() -> &'static str { low::name() }", "pub static NAMES: [&str; 2] = [\"Src/low.rs\", \"x\"];"] { assert!(held(&dir, high, &["-Cdebuginfo=2"]).unwrap().contains(&0), "{high}"); }
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn forms_that_are_not_read() {
        let dir = std::env::temp_dir().join(format!("dwarf-forms-{}", std::process::id()));
        assert!(held(&dir, HIGH, &["-Cdebuginfo=2", "-Csplit-debuginfo=unpacked"]).is_none());
        assert!(held(&dir, HIGH, &["-Cdebuginfo=2"]).is_some());
        // Half of an object, and one with a number more in the length of its table.
        let data = std::fs::read(dir.join("libhigh.rlib")).unwrap();
        let object = object::read::archive::ArchiveFile::parse(&*data).unwrap().members().flatten().find(|m| m.name().ends_with(b".rcgu.o")).unwrap().data(&*data).unwrap().to_vec();
        let known = |o: &[u8]| Symbols::default().add_object(o).is_some();
        assert!(known(&object) && !known(&object[..object.len() / 2]));
        let at = { use object::{Object, ObjectSection}; usize::try_from(object::File::parse(&*object).unwrap().section_by_name(".debug_line").unwrap().file_range().unwrap().0).unwrap() };
        for (place, by) in [(at, 1), (at, 0xff), (at + 4, 0x70)] { let mut o = object.clone(); o[place] = o[place].wrapping_add(by); assert!(!known(&o), "{place}"); }
        std::fs::remove_dir_all(dir).unwrap();
    }
}
