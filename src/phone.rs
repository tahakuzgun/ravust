//! Libraries that only phones need. The template of Tauri, and of others that also build for phones, asks for a crate as `staticlib`, `cdylib` and
//! `rlib` at once. The program on this computer takes the `rlib`. The other two are written anew at every edit: 1 GB for the static library of a
//! small Tauri project, and a whole link for the DLL, which then exports nothing.
//!
//! A DLL that exports nothing has no function that anybody could call, and neither has the static library of the same crate: `#[no_mangle]` puts a
//! function into both. So in a development build a small file takes the place of each. It never works in silence: whoever loads the DLL
//! gets an error from Windows, and whoever links the library an error from the linker with the reason in it. The DLL is linked once for real for
//! every set of packages, and what counts is what that one exports.

use crate::call::Call;
use crate::{coff, linker, state};
use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};

/// Tells the linker's turn that the DLL may be left out.
const SPARE: &str = var!("SPARE");
/// There after rustc has run: the DLL exports nothing.
const NOTHING: &str = "exports-nothing";
/// The packages for which a real DLL exported nothing.
const SEEN: &str = "exported-nothing";
/// There while the crate exports something, so that rustc is asked for everything at once.
const SOMETHING: &str = "exports";
/// What a linker says when it is given our static library as a whole. A name that nobody has.
const REASON: &str = concat!("left_out_by_", name!(), "_because_nothing_is_exported__set_", var!("PHONE"), "_1_to_get_this_library");

/// The compiler's arguments without the static library, when it can be left out.
pub fn without(call: &Call, raw: &[OsString], dir: &Path) -> Option<Vec<OsString>> {
    let has = |t: &str| call.crate_types.iter().any(|c| c == t);
    if !call.msvc || call.test || !call.unoptimised() || std::env::var_os(var!("PHONE")).is_some() || dir.join(SOMETHING).exists() { return None; }
    if !has("staticlib") || !has("cdylib") || !(has("rlib") || has("lib")) || call.crate_types.len() != 3 || !call.emit.iter().all(|e| matches!(e.as_str(), "dep-info" | "metadata" | "link")) || !call.emit.iter().any(|e| e == "link") { return None; }
    // Cargo writes a very long call into a file.
    if raw.iter().any(|a| a.to_str().is_none_or(|a| a.starts_with('@'))) { return None; }
    let mut out = Vec::with_capacity(raw.len());
    let mut rest = raw.iter();
    let mut gone = 0;
    while let Some(a) = rest.next() {
        if a == "--crate-type=staticlib" { gone += 1; continue; }
        if a == "--crate-type" { let v = rest.next()?; if v == "staticlib" { gone += 1; continue; } out.push(a.clone()); out.push(v.clone()); continue; }
        out.push(a.clone());
    }
    let _ = fs::remove_file(dir.join(NOTHING));
    (gone == 1).then_some(out)
}

/// For the compiler that runs with [`without`].
pub fn prepare(c: &mut std::process::Command) { c.env(SPARE, "1"); }

/// After that compiler: writes the small library. `false`: the crate exports something, and the whole call has to be made.
pub fn finish(call: &Call, dir: &Path) -> bool {
    if !dir.join(NOTHING).is_file() { let _ = fs::write(dir.join(SOMETHING), b""); return false; }
    // Another name of the same file lies in cargo's folder above, and the whole library may be in use there.
    let file = call.out_dir.join(format!("{}.lib", call.stem()));
    let _ = fs::remove_file(&file);
    state::write_atomic(&file, &library()).is_ok()
}

/// In the linker's turn, for a crate that is always compiled: puts the small DLL there, when it can be one.
pub fn small_dll(args: &[String], dir: &Path) -> bool {
    std::env::var_os(SPARE).is_some() && look(args).is_some_and(|(out, key)| fs::read_to_string(dir.join(SEEN)).is_ok_and(|s| s == key) && put(&out, dir).is_some())
}

/// After an ordinary link of a DLL: does it export anything?
pub fn after(args: &[String], dir: &Path) {
    let Some(out) = dll(args) else { return };
    if exports(&out) == Some(0) && let Some((_, key)) = look(args) {
        let _ = fs::remove_file(dir.join(SOMETHING));
        let _ = state::write_atomic(&dir.join(SEEN), key.as_bytes()).and_then(|()| fs::write(dir.join(NOTHING), b""));
    } else { let _ = fs::remove_file(dir.join(SEEN)); }
}

fn dll(args: &[String]) -> Option<PathBuf> {
    if !args.iter().any(|a| a.eq_ignore_ascii_case("/DLL")) { return None; }
    args.iter().find_map(|a| { let (flag, _, file) = linker::parts(a); flag.get(1..).is_some_and(|f| f.eq_ignore_ascii_case("OUT:")).then(|| PathBuf::from(file)) }).filter(|f| f.extension().is_some_and(|e| e.eq_ignore_ascii_case("dll")))
}

/// How many functions a DLL gives by name or number.
fn exports(file: &Path) -> Option<usize> {
    let d = fs::read(file).ok()?;
    let pe = object::read::pe::PeFile64::parse(d.as_slice()).ok()?;
    Some(pe.export_table().ok()?.map_or(0, |t| t.addresses().len()))
}

/// Where the DLL goes, and words for everything but the crate's own objects. `None`: the crate itself exports something, or does something when the DLL is loaded.
fn look(args: &[String]) -> Option<(PathBuf, String)> {
    let out = dll(args)?;
    let mut words = vec!["1".to_owned()];
    for a in args {
        let (flag, _, file) = linker::parts(a);
        let name = || Path::new(file).file_name().unwrap_or_default().to_string_lossy().into_owned();
        match flag.trim_start_matches(['/', '-']).to_ascii_uppercase().as_str() {
            "DEF:" => if has_exports(&fs::read_to_string(file).ok()?) { return None; },
            "EXPORT:" | "INCLUDE:" | "ENTRY:" | "WHOLEARCHIVE:" => return None,
            "OUT:" | "IMPLIB:" | "PDB:" | "NATVIS:" => {}
            "" if file.ends_with(".o") || file.ends_with(".obj") => {
                if gives_something(&coff::read(&fs::read(file).ok()?)?) { return None; }
            }
            // Another crate of the project keeps its name when it is edited, and so does a library of C.
            "" if file.ends_with(".rlib") && !is_package(Path::new(file)) => {
                for (_, m) in coff::members(&fs::read(file).ok()?)? { if gives_something(&coff::read(m)?) { return None; } }
                words.push(name());
            }
            "" if !file.starts_with('/') && Path::new(file).is_file() && !file.ends_with(".rlib") => words.push(format!("{} {}", name(), crate::state::hash_file(Path::new(file))?)),
            // rustc makes some of them in a new folder for each call.
            "" if !file.starts_with('/') => words.push(name()),
            _ => words.push(a.clone()),
        }
    }
    Some((out, crate::cold::hash(&words.iter().map(String::as_str).collect::<Vec<_>>())))
}

/// Does it do something when the DLL is loaded, or export something?
fn gives_something(o: &coff::Object) -> bool { o.odd.is_some() || o.starts.iter().any(|s| s.starts_with(".CRT$X")) || o.asks.to_ascii_lowercase().contains("export") }

/// Packages come from the store, where they have one time, or with the compiler. A change gives them another name.
fn is_package(library: &Path) -> bool { library.ancestors().any(|a| a.ends_with("lib/rustlib")) || fs::metadata(library).and_then(|m| m.modified()).is_ok_and(|t| t == std::time::UNIX_EPOCH + crate::state::SHARED) }

/// Does the list for the linker name anything? `LIBRARY`, `EXPORTS`, and then a line for each.
fn has_exports(list: &str) -> bool { list.trim_start_matches('\u{feff}').lines().map(str::trim).any(|l| !l.is_empty() && !l.starts_with(';') && l != "EXPORTS" && l != "LIBRARY" && !l.starts_with("LIBRARY ")) }

fn put(out: &Path, dir: &Path) -> Option<()> {
    for e in ["dll", "pdb", "dll.lib", "dll.exp"] { let f = out.with_extension(e); if f.exists() { fs::remove_file(f).ok()?; } }
    fs::write(out, program()).ok()?;
    fs::write(dir.join(NOTHING), b"").ok()
}

/// A DLL whose start says why it is none and then no: Windows ends `LoadLibrary` with 1114, "a dynamic link library (DLL) initialization routine failed".
fn program() -> Vec<u8> {
    let say = concat!("This DLL was left out by ", name!(), ", because the crate exports nothing. Set ", var!("PHONE"), "=1 to get it.\r\n");
    // One section with everything, at 0x1000 in memory and at 0x200 in the file: code, words, and the two functions of Windows.
    const AT: usize = 0x1000;
    let mut s = vec![0; 0x100 + say.len()];
    s[0x100..].copy_from_slice(say.as_bytes());
    s.resize(0x200, 0);
    let mut put = |at: usize, b: &[u8]| s[at..at + b.len()].copy_from_slice(b);
    let word = |n: usize| (n as u32).to_le_bytes();
    // At 0x80 the list of libraries, at 0xb0 what is wanted from it, at 0xc8 the same as Windows fills it in, then the names.
    put(0x80, &word(AT + 0xb0)); put(0x8c, &word(AT + 0xe0)); put(0x90, &word(AT + 0xc8));
    for t in [0xb0, 0xc8] { put(t, &word(AT + 0x50)); put(t + 8, &word(AT + 0x60)); }
    put(0xe0, b"kernel32.dll\0"); put(0x50, b"\0\0WriteFile\0"); put(0x60, b"\0\0GetStdHandle\0");
    // The place of something, counted from the end of an instruction.
    let from = |end: usize, to: usize| ((to as i64 - end as i64) as i32).to_le_bytes();
    // cmp edx, 1; jne end; sub rsp, 56; mov ecx, STD_ERROR_HANDLE; call GetStdHandle
    put(0, &[0x83, 0xfa, 0x01, 0x75, 0x35, 0x48, 0x83, 0xec, 0x38, 0xb9, 0xf4, 0xff, 0xff, 0xff, 0xff, 0x15]); put(16, &from(20, 0xd0));
    // mov rcx, rax; lea rdx, words; mov r8d, length; lea r9, [rsp + 40]; mov qword [rsp + 32], 0; call WriteFile; add rsp, 56
    put(20, &[0x48, 0x89, 0xc1, 0x48, 0x8d, 0x15]); put(26, &from(30, 0x100)); put(30, &[0x41, 0xb8]); put(32, &word(say.len()));
    put(36, &[0x4c, 0x8d, 0x4c, 0x24, 0x28, 0x48, 0xc7, 0x44, 0x24, 0x20, 0, 0, 0, 0, 0xff, 0x15]); put(52, &from(56, 0xc8)); put(56, &[0x48, 0x83, 0xc4, 0x38]);
    // end: xor eax, eax; ret
    put(60, &[0x31, 0xc0, 0xc3]);
    s[4] = 60 - 5;
    let mut d = vec![0; 0x200];
    let mut put = |at: usize, b: &[u8]| d[at..at + b.len()].copy_from_slice(b);
    let half = u16::to_le_bytes;
    put(0, b"MZ"); put(0x3c, &word(0x80)); put(0x80, b"PE\0\0");
    // x64, one section, a head of 240 bytes; can run, knows large addresses, is a DLL.
    put(0x84, &half(0x8664)); put(0x86, &half(1)); put(0x94, &half(240)); put(0x96, &half(0x2022));
    let head = 0x98;
    put(head, &half(0x20b)); put(head + 4, &word(0x200)); put(head + 16, &word(AT)); put(head + 20, &word(AT)); put(head + 24, &0x1_8000_0000u64.to_le_bytes());
    put(head + 32, &word(0x1000)); put(head + 36, &word(0x200)); put(head + 40, &half(6)); put(head + 48, &half(6)); put(head + 56, &word(0x2000)); put(head + 60, &word(0x200));
    // No window and no console; may lie anywhere, and its data is no code.
    put(head + 68, &half(2)); put(head + 70, &half(0x160));
    for (i, n) in [0x10_0000u64, 0x1000, 0x10_0000, 0x1000].iter().enumerate() { put(head + 72 + 8 * i, &n.to_le_bytes()); }
    put(head + 108, &word(16)); put(head + 120, &word(AT + 0x80)); put(head + 124, &word(40)); put(head + 112 + 12 * 8, &word(AT + 0xc8)); put(head + 116 + 12 * 8, &word(24));
    let section = head + 240;
    // Windows writes the places of the functions into it.
    put(section, b".text"); put(section + 8, &word(0x200)); put(section + 12, &word(AT)); put(section + 16, &word(0x200)); put(section + 20, &word(0x200)); put(section + 36, &word(0xe000_0020));
    d.extend(s);
    d
}

/// A library with one object that gives nothing. Whoever wants a function finds none, and whoever takes the whole library is told why.
fn library() -> Vec<u8> {
    let ask = format!("/INCLUDE:{REASON} ");
    let mut o = Vec::new();
    let size = (ask.len() as u32).to_le_bytes();
    // x64, one section with directions for the linker, and one name that nobody sees: without any, `link.exe` calls the library damaged.
    o.extend(0x8664u16.to_le_bytes()); o.extend(1u16.to_le_bytes()); o.extend([0; 4]); o.extend((60 + ask.len() as u32).to_le_bytes()); o.extend(1u32.to_le_bytes()); o.extend([0; 4]);
    o.extend(b".drectve"); o.extend([0; 8]); o.extend(size); o.extend(60u32.to_le_bytes()); o.extend([0; 12]); o.extend(0x0010_0a00u32.to_le_bytes());
    o.extend(ask.as_bytes());
    o.extend(b"@feat.00"); o.extend([0, 0, 0, 0, 0xff, 0xff, 0, 0, 3, 0]); o.extend(4u32.to_le_bytes());
    let mut d = b"!<arch>\n".to_vec();
    let mut member = |name: &str, data: &[u8]| {
        d.extend(format!("{name:<16}{:<12}{:<6}{:<6}{:<8}{:<10}`\n", 0, 0, 0, 0, data.len()).as_bytes());
        d.extend(data);
        if data.len() % 2 == 1 { d.push(b'\n'); }
    };
    // The list of names is empty, in both forms that Microsoft's linker reads.
    member("/", &[0; 4]);
    member("/", &[1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
    member("left-out.obj/", &o);
    // The second list holds the place of each object.
    let at = u32::try_from(8 + 60 + 4 + 60 + 12).unwrap_or_default();
    d[8 + 60 + 4 + 60 + 4..8 + 60 + 4 + 60 + 8].copy_from_slice(&at.to_le_bytes());
    d
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn both_small_files_are_what_they_say() {
        let d = program();
        let pe = object::read::pe::PeFile64::parse(d.as_slice()).unwrap();
        assert!(pe.export_table().unwrap().is_none());
        let l = library();
        let all = coff::members(&l).unwrap();
        assert_eq!(all.len(), 1);
        let o = coff::read(all[0].1).unwrap();
        assert!(o.gives.is_empty() && o.wants.is_empty() && o.asks.contains(REASON));
        assert!(has_exports("LIBRARY\nEXPORTS\n    run\n") && !has_exports("LIBRARY\r\nEXPORTS\r\n"));
    }
}
