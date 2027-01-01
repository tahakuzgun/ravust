//! Linking. During a normal build this program stands in for the linker, runs the real one, and keeps the command with
//! the program's own object files. Later the same program can be linked from them without rustc.

use crate::inplace::Done;
use crate::name::NAME;
use crate::objects::Symbols;
use crate::state;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::ffi::OsString;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};

const DIR: &str = var!("LINK_DIR");
const REAL: &str = var!("LINKER");
const ASSIST: &str = var!("ASSIST");
/// The notes about the program rest (`rest.rs`): nothing is kept for linking again.
const REST: &str = var!("REST");

#[derive(Default, Serialize, Deserialize)]
struct Record {
    program: String,
    args: Vec<String>,
    cwd: PathBuf,
    env: BTreeMap<String, String>,
    /// Libraries and objects from outside the kept folder.
    inputs: BTreeMap<String, (u64, u128)>,
    outputs: Vec<PathBuf>,
}

pub struct Made { pub outputs: Vec<PathBuf>, pub sources: crate::objects::Sources, pub wanted: Vec<u64> }

pub enum Again { Unchanged, Linked, Impossible(String) }

/// Makes rustc call this program instead of the linker.
pub fn prepare(rustc: &mut Command, dir: &Path, linker: Option<&str>) {
    let Ok(me) = std::env::current_exe() else { return };
    let mut arg = OsString::from("-Clinker=");
    arg.push(me);
    rustc.arg(arg).env(DIR, dir).env(REAL, linker.unwrap_or(""));
}

/// The same for a crate that is always compiled: only to add what libraries no longer hold.
pub fn assist(rustc: &mut Command, dir: &Path, linker: Option<&str>) {
    if fs::create_dir_all(dir).is_ok() { prepare(rustc, dir, linker); rustc.env(ASSIST, "1"); }
}

/// Only to link in place.
pub fn prepare_resting(rustc: &mut Command, dir: &Path, linker: Option<&str>) { prepare(rustc, dir, linker); rustc.env(REST, "1"); }

/// Drops a link record that does not come from the build that began at `start`.
pub fn expect_since(dir: &Path, start: u128) {
    let file = dir.join("link.json");
    if !state::stamp(&file).is_some_and(|s| s.1 >= start) { let _ = fs::remove_file(file); }
}

/// Are we called as a linker? Then do it and return the exit code.
pub fn as_linker(raw: &[OsString]) -> Option<i32> {
    let dir = PathBuf::from(std::env::var_os(DIR)?);
    let (program, first) = real(&std::env::var(REAL).unwrap_or_default());
    let code = linked(raw, &dir, &program, &first);
    // One line that names the step and the file, whatever the linker has said. Without it a link could fail and nobody knew why.
    if code != 0 {
        let out = expand(raw).and_then(|a| made(&a)).unwrap_or_else(|| dir.display().to_string());
        eprintln!("{NAME}: the link of {out} failed: {program} ended with code {code}{}", if SILENT.load(Ordering::Relaxed) { " and gave no reason, also when it was called once more as rustc asked for it" } else { "" });
    }
    Some(code)
}

/// The last linker that failed gave no reason. Somebody may have ended it, or the memory was full, so it gets another chance.
static SILENT: AtomicBool = AtomicBool::new(false);

/// The file that the linker was to make: `/OUT:x` for Microsoft's and `rust-lld`, `-o x` for the others.
fn made(args: &[String]) -> Option<String> {
    args.iter().find_map(|a| a.get(..5).filter(|f| f.eq_ignore_ascii_case("/OUT:") || f.eq_ignore_ascii_case("-OUT:")).and_then(|_| a.get(5..))).map(str::to_owned)
        .or_else(|| args.iter().position(|a| a == "-o").and_then(|i| args.get(i + 1)).cloned())
}

fn linked(raw: &[OsString], dir: &Path, program: &str, first: &[String]) -> i32 {
    let Some(given) = expand(raw) else { return as_given(program, first, raw, dir) };
    let mut args: Vec<String> = first.iter().cloned().chain(given).collect();
    if std::env::var_os(REST).is_some() && std::env::var_os(ASSIST).is_none() && let Some(code) = hand_on(program, first, raw, &args, dir) { return code; }
    let more = ghosts(dir, &args);
    let added = !more.is_empty();
    args.extend(more);
    let assist = std::env::var_os(ASSIST).is_some();
    if assist && crate::phone::small_dll(&args, dir) { return 0; }
    // It may be this tool that stood in the way. What rustc asked for must work whenever it works without the tool.
    let whatever = |code: i32| if code == OURS || code != 0 && (added || SILENT.load(Ordering::Relaxed)) { as_given(program, first, raw, dir) } else { code };
    if assist {
        let code = whatever(call(program, &args, dir, None, &BTreeMap::new()));
        if code == 0 { crate::phone::after(&args, dir); }
        return code;
    }
    if std::env::var_os(REST).is_some() { return whatever(link(program, &args, dir, None, &BTreeMap::new())); }
    let name = dir.file_name().unwrap_or_default().to_string_lossy().into_owned();
    // The linker only reads them, so the objects get their second names beside it. What is known of the last link stays until this one is good.
    let (code, taken) = std::thread::scope(|s| {
        let taken = s.spawn(|| { let _t = state::timed("record: beside", &name); take(dir, program.to_owned(), args.iter().filter(|a| !a.ends_with(".kept.o")).cloned()) });
        (whatever(link(program, &args, dir, None, &BTreeMap::new())), taken.join().ok().flatten())
    });
    let _t = state::timed("record", &name);
    if code != 0 { let _ = state::remove_folder(&dir.join(TAKEN)); }
    else if taken.and_then(|r| settle_record(dir, &r)).is_none() { let _ = fs::remove_file(dir.join("link.json")); }
    code
}

/// Another linker than Microsoft's cannot patch, and when two parts are refused as well nothing is left to win. Then it gets the very arguments of rustc, and nobody makes a key, keeps the program or looks for code that a library
/// has lost: a linker that misses such code says so, and only then the long way is gone. `None`: it was no such program, or the linker did not succeed.
fn hand_on(program: &str, first: &[String], raw: &[OsString], args: &[String], dir: &Path) -> Option<i32> {
    if is_microsofts(program) || !crate::once::takes(program) || crate::rest::never_hands_off() { return None; }
    let packages = crate::once::packages_of(args);
    let is_for_good = crate::once::refuses(&packages);
    if !is_for_good && !crate::rest::Links::load(dir).is_refused_for(&packages) { return None; }
    let name = dir.file_name().unwrap_or_default().to_string_lossy();
    crate::same::make_room(dir, args, None);
    let begun = std::time::Instant::now();
    let made = { let _t = state::timed("link handed on", &name); Command::new(program).args(first).args(raw).env_remove(DIR).env_remove(REAL).env_remove(REST).output().ok()? };
    if !made.status.success() { return None; }
    use std::io::Write;
    let _ = std::io::stdout().write_all(&made.stdout);
    let _ = std::io::stderr().write_all(&made.stderr);
    let mut times = crate::rest::Links::load(dir);
    times.handed_on(packages, is_for_good, u64::try_from(begun.elapsed().as_millis()).unwrap_or(u64::MAX));
    times.save(dir);
    Some(0)
}

/// The linker with the very arguments of rustc.
fn as_given(program: &str, first: &[String], raw: &[OsString], dir: &Path) -> i32 {
    let mut c = Command::new(program);
    c.args(first).args(raw).env_remove(DIR).env_remove(REAL).env_remove(ASSIST).env_remove(REST);
    run(&mut c, program, dir, false, None)
}

/// Only Microsoft's linker patches a program (`inplace.rs`). `rust-lld` and others always link from nothing, or in two parts (`once.rs`).
pub fn is_microsofts(program: &str) -> bool { Path::new(program).file_name().is_some_and(|n| n.eq_ignore_ascii_case("link.exe")) }

fn real(set: &str) -> (String, Vec<String>) {
    if set.is_empty() {
        let found = find_msvc_tools::find_tool("x86_64", "link.exe").map(|t| t.path().to_string_lossy().into_owned());
        return (found.unwrap_or_else(|| "link.exe".into()), Vec::new());
    }
    let lld = Path::new(set).file_stem().is_some_and(|s| s == "rust-lld" || s == "lld");
    (set.to_owned(), if lld { vec!["-flavor".into(), "link".into()] } else { Vec::new() })
}

/// Flags that name a file the linker makes, or that only a debugger looks for.
pub const MADE: &[&str] = &["OUT", "IMPLIB", "PDB", "PDBSTRIPPED", "PDBALTPATH", "MAP", "LLDMAP", "ILK", "MANIFESTFILE", "LTCGOUT", "PGD", "WINMDFILE", "IDLOUT", "TLBOUT"];

/// An argument as its flag with the colon, the `@` that some flags want before a file, and the file. The linker takes `-` for `/`.
pub fn parts(a: &str) -> (&str, &str, &str) {
    let end = a.strip_prefix(['/', '-']).and_then(|r| r.find(':')).map_or(0, |i| i + 2);
    let (flag, rest) = a.split_at(end);
    let (at, file) = rest.split_at(usize::from(end > 0 && rest.starts_with('@')));
    (flag, at, file)
}

/// Contents of `@file` arguments in the form rustc writes them: one quoted argument a line, UTF-16 for link.exe.
fn expand(args: &[OsString]) -> Option<Vec<String>> {
    let mut out = Vec::new();
    for a in args {
        let a = a.to_str()?;
        let Some(file) = a.strip_prefix('@') else { out.push(a.to_owned()); continue };
        let bytes = fs::read(file).ok()?;
        let text = if bytes.starts_with(&[0xff, 0xfe]) {
            String::from_utf16(&bytes[2..].chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect::<Vec<_>>()).ok()?
        } else { String::from_utf8(bytes).ok()? };
        for l in text.lines() { out.push(l.strip_prefix('"').and_then(|l| l.strip_suffix('"')).unwrap_or(l).replace("\\\"", "\"")); }
    }
    Some(out)
}

/// Links when the program would be another one than the one that is there.
fn link(program: &str, args: &[String], dir: &Path, cwd: Option<&Path>, env: &BTreeMap<String, String>) -> i32 {
    let name = dir.file_name().unwrap_or_default().to_string_lossy();
    let is_off = std::env::var_os(var!("NO_SAME")).is_some();
    let _known = crate::slots::Contents::of(dir);
    let mut own = crate::same::Own::of(args, dir);
    let may = !is_off && { let _t = state::timed("same: own", &name); own.may_be_kept(dir) };
    let key = { let _t = state::timed("same", &name); if may { crate::same::key(dir, program, args, cwd, env, &own, None) } else { None } };
    if let Some(k) = &key && crate::same::reuse(dir, k, args, cwd) {
        if let Some(cwd) = cwd && crate::inplace::came_back(program, args, dir, cwd, env) { crate::cold::work_later(); }
        return 0;
    }
    // Nothing that is kept is made from these objects, so nobody has to wait for the key. It is made beside the link, only to keep the program by it.
    let before = if is_off || may { None } else { crate::same::Before::of(program, args, cwd, env) };
    crate::same::make_room(dir, args, cwd);
    let (code, key) = std::thread::scope(|s| {
        let late = before.as_ref().map(|b| s.spawn(|| { let _t = state::timed("same: beside", &name); crate::same::late(); crate::same::key(dir, program, args, cwd, env, &own, Some(b)) }));
        let code = make(program, args, dir, cwd, env);
        (code, late.map_or(key, |l| l.join().ok().flatten()))
    });
    // What was read may not be what the linker has read.
    if code == 0 && let Some(k) = &key && before.is_none_or(|b| b.is_still_so()) { crate::same::keep(dir, k, args, cwd); }
    code
}

/// Links in place when that is possible, otherwise from nothing.
fn make(program: &str, args: &[String], dir: &Path, cwd: Option<&Path>, env: &BTreeMap<String, String>) -> i32 {
    let mut times = crate::rest::Links::load(dir);
    // For tests: every link in place, also of a program that is so small that it is not worth it.
    let now = std::env::var_os(var!("INPLACE")).is_some_and(|v| v == "now");
    let ms = |t: std::time::Instant| u64::try_from(t.elapsed().as_millis()).unwrap_or(u64::MAX);
    let prepare = || crate::inplace::prepare(program, args, dir, cwd, env);
    // Of a large project the own part alone takes longer than to patch the program of last time.
    let mut tried = None;
    // Whoever asks for two parts (`RAVUST_ONCE=1`) gets them.
    let may_place = !now && !crate::once::is_for_all();
    if may_place && times.prefers_place() {
        let begun = std::time::Instant::now();
        let done = crate::inplace::link(program, args, dir, cwd, env, now, times.is_short(), |a| call(program, a, dir, cwd, env));
        if done == Done::Yes { times.in_place(ms(begun)); times.save(dir); return 0; }
        tried = Some(done);
    }
    let begun = std::time::Instant::now();
    let packages = if times.is_long() == Some(true) { crate::once::packages_of(args) } else { String::new() };
    let refused = !packages.is_empty() && (crate::once::refuses(&packages) || times.is_refused(&packages));
    // rustc deletes the objects when this process ends.
    let (mut once, mut ready) = std::thread::scope(|s| {
        let p = (tried == Some(Done::Later)).then(|| s.spawn(prepare));
        (if refused { crate::once::Done::No } else { crate::once::link(program, args, dir, cwd, env, times.is_long()) }, p.and_then(|p| p.join().ok().flatten()))
    });
    // That it is for an installer says nothing about the next link.
    if once == crate::once::Done::No && (!refused || crate::once::refuses(&packages)) && !packages.is_empty() && !crate::once::is_for_an_installer(args, dir) { times.refuse(packages); }
    if once == crate::once::Done::Yes {
        times.in_parts(ms(begun));
        times.save(dir);
        if tried.is_none() && may_place && times.prefers_place() { ready = prepare(); }
        if ready.is_some_and(crate::inplace::Prepared::keep) { crate::cold::work_later(); }
        return 0;
    }
    let done = if once == crate::once::Done::Later || ready.is_some() { Done::No } else if let Some(t) = tried { t } else if !now && times.rest() {
        // What lies there is about a program of long ago, and it takes space.
        let _ = fs::remove_dir_all(dir.join("inplace"));
        Done::No
    } else {
        let begun = std::time::Instant::now();
        let done = crate::inplace::link(program, args, dir, cwd, env, now, times.is_short(), |a| call(program, a, dir, cwd, env));
        if done == Done::Yes { times.in_place(ms(begun)); times.save(dir); return 0; }
        done
    };
    let mut took = 0;
    let mut ordinary = || { let begun = std::time::Instant::now(); let code = call(program, args, dir, cwd, env); took = ms(begun); code };
    let (code, prepared) = if done == Done::Later {
        std::thread::scope(|s| { let p = s.spawn(prepare); (ordinary(), p.join().ok().flatten()) })
    } else { (ordinary(), ready) };
    if code == 0 {
        times.from_nothing(took);
        // rustc's own files are still there.
        if once == crate::once::Done::Unknown && times.is_long() == Some(true) { once = crate::once::link(program, args, dir, cwd, env, Some(true)); }
        times.parts = match once { crate::once::Done::Yes | crate::once::Done::Later => Some(true), crate::once::Done::No => Some(false), crate::once::Done::Unknown => None };
        times.save(dir);
        if once == crate::once::Done::Later || prepared.is_some_and(crate::inplace::Prepared::keep) { crate::cold::work_later(); }
    } else if done == Done::Failed { crate::inplace::try_again(dir); }
    code
}

/// Exit code when the linker could not do its work because of this tool.
const OURS: i32 = 101;

/// The file for the arguments of a call. It lies where rustc puts its own: `link.exe` does not open an argument file whose name is longer than
/// 260 letters, and names in the target folder can be. One crate's folder always gets the same name, in case the linker compares it.
pub fn arguments_file(dir: &Path, args: &[String]) -> std::io::Result<PathBuf> {
    let text: String = args.iter().map(|a| format!("\"{}\"\n", a.replace('"', "\\\""))).collect();
    let bytes: Vec<u8> = std::iter::once(0xfeffu16).chain(text.encode_utf16()).flat_map(u16::to_le_bytes).collect();
    let file = std::env::temp_dir().join(format!("{NAME}-link-{:016x}.rsp", crate::objects::hash64(dir.to_string_lossy().as_bytes())));
    if fs::write(&file, &bytes).is_ok() { return Ok(file); }
    let file = dir.join("link.rsp");
    fs::write(&file, bytes).map(|()| file)
}

fn call(program: &str, args: &[String], dir: &Path, cwd: Option<&Path>, env: &BTreeMap<String, String>) -> i32 {
    let _t = state::timed(if args.iter().any(|a| a == "/INCREMENTAL") { "link in place" } else { "link" }, &dir.file_name().unwrap_or_default().to_string_lossy());
    let explain = std::env::var_os(var!("TIMES"));
    let in_place = args.iter().any(|a| a == "/INCREMENTAL");
    let all: Vec<String> = args.iter().map(String::as_str).chain(explain.iter().filter(|_| in_place).flat_map(|_| ["/VERBOSE:INCR", "/TIME"])).skip_while(|a| *a == "-flavor" || *a == "link").map(str::to_owned).collect();
    let file = match arguments_file(dir, &all) { Ok(f) => f, Err(e) => { eprintln!("{NAME}: the linker's arguments cannot be written: {e}"); return OURS } };
    let held = held(&file);
    let mut c = Command::new(program);
    c.args(args.iter().take_while(|a| *a == "-flavor" || *a == "link"));
    c.arg(format!("@{}", file.display())).envs(env).env_remove(DIR).env_remove(REAL).env_remove(ASSIST).env_remove(REST);
    if let Some(d) = cwd { c.current_dir(d); }
    let code = run(&mut c, program, dir, in_place, file.file_name().and_then(|n| n.to_str()));
    drop(held);
    let _ = fs::remove_file(file);
    code
}

/// While this is open nobody deletes the file, and everybody can read it: `uninstall` takes the files of this kind out of the folder for temporary
/// files, and those of a link in another project that runs just now lie there, too. Without them that link failed, and its program was never patched again.
#[cfg(windows)]
pub fn held(file: &Path) -> Option<fs::File> {
    use std::os::windows::fs::OpenOptionsExt;
    const SHARE_READ: u32 = 1;
    fs::File::options().read(true).share_mode(SHARE_READ).open(file).ok()
}
#[cfg(not(windows))]
pub fn held(_: &Path) -> Option<fs::File> { None }

/// Starts `rust-lld` without a word on the screen. `Err`: what it did not like.
pub fn own_part(lld: &Path, args: &[String], dir: &Path, cwd: Option<&Path>, env: &BTreeMap<String, String>) -> Result<(), String> {
    let _t = state::timed("link own part", &dir.file_name().unwrap_or_default().to_string_lossy());
    let explain = std::env::var_os(var!("TIMES"));
    let args: Vec<String> = args.iter().cloned().chain(explain.iter().map(|_| "/TIME".to_owned())).collect();
    let file = arguments_file(dir, &args).map_err(|e| e.to_string())?;
    let held = held(&file);
    let begun = std::time::Instant::now();
    let mut c = Command::new(lld);
    c.args(["-flavor", "link"]).arg(format!("@{}", file.display())).envs(env).env_remove(DIR).env_remove(REAL).env_remove(ASSIST).env_remove(REST).stdin(Stdio::null());
    if let Some(d) = cwd { c.current_dir(d); }
    let mut used = None;
    let o = c.stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().and_then(|mut p| {
        let (mut stdout, mut stderr) = (Vec::new(), Vec::new());
        let (mut out, mut err) = (p.stdout.take(), p.stderr.take());
        std::thread::scope(|s| {
            s.spawn(|| err.as_mut().map(|e| std::io::Read::read_to_end(e, &mut stderr)));
            if let Some(o) = &mut out { let _ = std::io::Read::read_to_end(o, &mut stdout); }
        });
        let status = p.wait()?;
        used = ravust_os::processor_time(&p);
        Ok(std::process::Output { status, stdout, stderr })
    });
    drop(held);
    let _ = fs::remove_file(file);
    let o = o.map_err(|e| e.to_string())?;
    if let Some(mut f) = explain {
        f.push(".link");
        let end = format!("== {} own part processor {} ms, waited {} ms\n", dir.file_name().unwrap_or_default().to_string_lossy(), used.unwrap_or(0), begun.elapsed().as_millis());
        if let Ok(mut f) = fs::OpenOptions::new().create(true).append(true).open(f) { let _ = f.write_all(&[&o.stdout[..], end.as_bytes()].concat()); }
    }
    if o.status.success() { return Ok(()); }
    let said = [o.stderr, o.stdout].concat();
    let said = String::from_utf8_lossy(&said);
    Err(said.lines().find(|l| l.contains("error")).unwrap_or("no message").trim().to_owned())
}

/// Starts the linker and waits for it. `own`: name of the argument file this tool wrote.
fn run(c: &mut Command, program: &str, dir: &Path, in_place: bool, own: Option<&str>) -> i32 {
    let explain = std::env::var_os(var!("TIMES"));
    let begun = std::time::Instant::now();
    // rustc shows what a linker prints. From link.exe it takes only lines with an error code, but it knows link.exe by its
    // name, so that is done here. The rest is progress in the language of the user.
    let quiet = Path::new(program).file_name().is_some_and(|n| n.eq_ignore_ascii_case("link.exe"));
    c.stdout(Stdio::piped()).stderr(Stdio::piped());
    let wait = |c: &mut Command| {
        let mut p = c.spawn()?;
        let (mut stdout, mut stderr) = (Vec::new(), Vec::new());
        let (out, err) = (p.stdout.take(), p.stderr.take());
        std::thread::scope(|s| {
            s.spawn(|| err.map(|mut e| std::io::Read::read_to_end(&mut e, &mut stderr)));
            out.map_or(Ok(0), |mut o| std::io::Read::read_to_end(&mut o, &mut stdout))
        })?;
        let status = p.wait()?;
        Ok::<_, std::io::Error>((std::process::Output { status, stdout, stderr }, ravust_os::processor_time(&p)))
    };
    match wait(c) {
        Ok((o, used)) => {
            // Why the linker did not work in place, and where its time went, beside the file for the times.
            if let Some(mut f) = explain {
                f.push(".link");
                let end = format!("== {} {} processor {} ms, waited {} ms\n", dir.file_name().unwrap_or_default().to_string_lossy(), if in_place { "in place" } else { "from nothing" }, used.unwrap_or(0), begun.elapsed().as_millis());
                if let Ok(mut f) = fs::OpenOptions::new().create(true).append(true).open(f) { let _ = f.write_all(&[if in_place { &o.stdout[..] } else { &[] }, end.as_bytes()].concat()); }
            }
            let code = |l: &[u8]| memchr::memmem::find_iter(l, b"LNK").any(|i| l.get(i + 3..i + 7).is_some_and(|d| d.iter().all(u8::is_ascii_digit)) && l.get(i..i + 7) != Some(b"LNK6004"));
            let mut told = !o.stderr.trim_ascii().is_empty();
            let _ = std::io::stderr().write_all(&o.stderr);
            for l in o.stdout.split_inclusive(|b| *b == b'\n').filter(|l| !quiet || code(l)) { told |= !l.trim_ascii().is_empty(); let _ = std::io::stdout().write_all(l); }
            SILENT.store(!o.status.success() && !told, Ordering::Relaxed);
            // `LNK1104`: a file cannot be opened.
            let has = |w: &str| memchr::memmem::find(&o.stdout, w.as_bytes()).is_some();
            if !o.status.success() && has("LNK1104") && own.is_some_and(has) { return OURS; }
            o.status.code().unwrap_or(1)
        }
        Err(e) => { SILENT.store(false, Ordering::Relaxed); eprintln!("{NAME}: cannot start {program}: {e}"); OURS }
    }
}

/// The objects of a link that is not finished yet.
const TAKEN: &str = "objects-new";

/// The first part of the record of a link. It can run beside that link: it touches nothing of the last one, and a library that is written meanwhile
/// has another time than the one that is noted here.
fn take(dir: &Path, program: String, args: impl Iterator<Item = String>) -> Option<Record> {
    let (kept, new) = (dir.join("objects"), dir.join(TAKEN));
    if new.exists() { state::remove_folder(&new).ok()?; }
    fs::create_dir_all(&new).ok()?;
    let temp = fs::canonicalize(std::env::temp_dir()).ok();
    let mut r = Record { program, cwd: std::env::current_dir().ok()?, ..Record::default() };
    for k in ["LIB", "LIBPATH", "PATH", "INCLUDE", "VSLANG", "TMP", "TEMP"] { if let Ok(v) = std::env::var(k) { r.env.insert(k.into(), v); } }
    let mut keep: Vec<(PathBuf, PathBuf)> = Vec::new();
    let mut names = std::collections::HashSet::new();
    for a in args {
        let (flag, at, path) = parts(&a);
        let p = Path::new(path);
        let name = flag.trim_matches(['/', '-', ':']).to_ascii_uppercase();
        if name == "OUT" { r.outputs.push(p.to_path_buf()); }
        // Whatever is a file is read, whichever flag stands before it.
        if MADE.contains(&name.as_str()) || !p.is_file() { r.args.push(a); continue; }
        // rustc's own temporary folder lies in the system's one or, in newer versions, beside the output.
        let in_temp = p.parent().and_then(Path::file_name).is_some_and(|n| n.to_string_lossy().starts_with("rustc")) && !p.ancestors().any(|a| a.ends_with("lib/rustlib"))
            || temp.as_ref().is_some_and(|t| fs::canonicalize(p).is_ok_and(|p| p.starts_with(t)));
        let ext = p.extension().unwrap_or_default().to_string_lossy().to_lowercase();
        // Import libraries rustc writes for `raw-dylib`, exports lists and the program's own objects disappear after the link.
        if in_temp || ext == "o" {
            // A library unpacked into the temporary folder may come from a crate that changes later.
            if in_temp && ext == "rlib" { return None; }
            // Two files with one name, in whatever letters, would be one there.
            let to = kept.join(p.file_name()?);
            if !names.insert(to.file_name()?.to_string_lossy().to_lowercase()) { return None; }
            r.args.push(format!("{flag}{at}{}", to.display()));
            keep.push((p.to_owned(), new.join(p.file_name()?)));
        } else {
            r.inputs.insert(path.to_owned(), state::stamp(p)?);
            r.args.push(a);
        }
    }
    if r.outputs.is_empty() || !state::for_each(&keep, |(from, to)| fs::hard_link(from, to).is_ok() || fs::copy(from, to).is_ok()).into_iter().all(|k| k) { return None; }
    Some(r)
}

/// The second part, when the link was good.
fn settle_record(dir: &Path, r: &Record) -> Option<()> {
    let (kept, new) = (dir.join("objects"), dir.join(TAKEN));
    crate::versions::empty_objects(dir);
    if fs::rename(&new, &kept).is_err() {
        // Somebody has a file in there open, as a virus scanner does.
        fs::create_dir_all(&kept).ok()?;
        let files: Vec<PathBuf> = fs::read_dir(&new).ok()?.map(|f| f.map(|f| f.path())).collect::<Result<_, _>>().ok()?;
        if !state::for_each(&files, |f| state::place(f, &kept.join(f.file_name().unwrap_or_default())).is_ok()).into_iter().all(|k| k) { return None; }
        let _ = state::remove_folder(&new);
    }
    keep_outputs(dir, r).ok()?;
    state::write_atomic(&dir.join("link.json"), &serde_json::to_vec(r).ok()?).ok()
}

/// What was linked from outside the kept folder, by content. A macro that comes back with the same is the same file, so that the crates
/// that use it can stay.
fn contents(r: &Record) -> String {
    r.inputs.iter().map(|(p, (size, time))| {
        let c = Path::new(p).extension().filter(|e| *e == "rlib").and_then(|_| crate::slots::content(Path::new(p)));
        c.map_or_else(|| format!("{p} {size} {time}\n"), |c| format!("{p} {c}\n"))
    }).collect()
}

pub fn note_contents(dir: &Path) {
    let done = load(dir).and_then(|r| state::write_atomic(&dir.join("contents"), contents(&r).as_bytes()).ok());
    if done.is_none() { let _ = fs::remove_file(dir.join("contents")); }
}

/// The objects are those of an earlier state, and the program that is there is another one: `again` has to link, whatever it finds.
pub fn must_link(dir: &Path) -> Option<()> {
    let mut r = load(dir)?;
    for s in r.inputs.values_mut() { *s = (0, 0); }
    if r.inputs.is_empty() { return None; }
    state::write_atomic(&dir.join("link.json"), &serde_json::to_vec(&r).ok()?).ok()
}

/// Does something that was linked name a library by its place? Then nothing in the record tells whether that library is still the same.
fn names_a_place(dir: &Path, r: &Record) -> bool {
    let mut files: Vec<PathBuf> = r.inputs.keys().map(PathBuf::from).filter(|p| p.extension().is_some_and(|e| e == "rlib" || e == "lib" || e == "obj") && !p.parent().is_some_and(crate::same::is_of_the_system)).collect();
    let Ok(own) = fs::read_dir(dir.join("objects")) else { return !r.inputs.is_empty() };
    files.extend(own.filter_map(Result::ok).map(|f| f.path()).filter(|p| p.extension().is_some_and(|e| e == "o")));
    state::for_each(&files, |f| crate::slots::names_a_place(f)).contains(&true)
}

/// Would linking what lies in this folder again give the same file?
pub fn fits(dir: &Path) -> bool {
    let Some(mut r) = load(dir) else { return false };
    for (p, s) in &mut r.inputs { let Some(now) = state::stamp(Path::new(p)) else { return false }; *s = now; }
    !names_a_place(dir, &r) && fs::read_to_string(dir.join("contents")).is_ok_and(|t| t == contents(&r))
}

/// The program of an earlier state lies in the folder again. If everything it was linked from is the same, `again` puts it into place.
pub fn settle(dir: &Path) -> Option<()> {
    let mut r = load(dir)?;
    for o in &r.outputs { if o.is_file() { fs::remove_file(o).ok()?; } }
    let now: Option<BTreeMap<String, (u64, u128)>> = r.inputs.keys().map(|p| Some((p.clone(), state::stamp(Path::new(p))?))).collect();
    let then = std::mem::replace(&mut r.inputs, now?);
    if fs::read_to_string(dir.join("contents")).ok()? != contents(&r) || names_a_place(dir, &r) { r.inputs = then; return None; }
    state::write_atomic(&dir.join("link.json"), &serde_json::to_vec(&r).ok()?).ok()
}

/// Cargo deletes a program before it calls the compiler again, so a second name for the file is kept here.
fn keep_outputs(dir: &Path, r: &Record) -> std::io::Result<()> {
    for o in &r.outputs { state::place(o, &dir.join(o.file_name().unwrap_or_default()))?; }
    Ok(())
}

/// Objects for functions that a library's metadata promises, its new objects no longer hold, and this program needs:
/// the crate made some generic code for everybody and stopped using it itself.
fn ghosts(dir: &Path, args: &[String]) -> Vec<String> {
    let Some(root) = dir.parent() else { return Vec::new() };
    let gone: Vec<(PathBuf, Vec<u64>)> = fs::read_dir(root).into_iter().flatten().filter_map(Result::ok).map(|e| e.path())
        .filter_map(|p| { let g = state::read_u64(&p.join("gone"))?; Some((p, g)) }).filter(|(_, g)| !g.is_empty()).collect();
    if gone.is_empty() { return Vec::new(); }
    let mut all = Symbols::default();
    let mut libraries = Vec::new();
    for a in args {
        let p = Path::new(parts(a).2);
        // Only crates of this build can use code of a managed crate.
        if p.extension().is_some_and(|e| e == "o") { if let Ok(d) = fs::read(p) { let _ = all.add_object(&d); } }
        else if p.extension().is_some_and(|e| e == "rlib") && let Some(unit) = crate::wrapper::unit_of(p).and_then(|u| Some(root.join(u.file_name()?))) {
            if let Some(w) = state::read_u64(&unit.join("wanted")) { all.wanted.extend(w); }
            libraries.push((unit, p));
        }
    }
    all.wanted.sort_unstable();
    let mut files = Vec::new();
    for (unit, g) in gone {
        let need: Vec<u64> = g.iter().copied().filter(|s| all.wanted.binary_search(s).is_ok()).collect();
        if need.is_empty() || !libraries.iter().any(|(u, l)| *u == unit && is_noted(u, l)) { continue; }
        let Some(objects) = fs::read(unit.join("first.rlib")).ok().and_then(|r| crate::objects::only(&r, &g, &need)) else { continue };
        for (i, o) in objects.into_iter().enumerate() {
            let f = dir.join(format!("{}-{i}.kept.o", unit.file_name().unwrap_or_default().to_string_lossy()));
            // A new file: the linker's place may know the one of before by a second name.
            if state::write_atomic(&f, &o).is_ok() { files.push(f.to_string_lossy().into_owned()); }
        }
    }
    files
}

/// Does a library in this profile lack code that its metadata promises? Then only this tool can link what stands above it.
pub fn has_ghosts(dir: &Path) -> bool {
    let Some(Ok(all)) = dir.parent().map(fs::read_dir) else { return true };
    all.filter_map(Result::ok).any(|e| { let f = e.path().join("gone"); fs::metadata(&f).is_ok_and(|m| m.len() > 0) && state::read_u64(&f).is_none_or(|g| !g.is_empty()) })
}

/// Is this the library that the notes in the unit's folder speak of? A build without this tool puts another one into its place, which has all
/// the code its metadata promises.
fn is_noted(unit: &Path, library: &Path) -> bool {
    let (Some(now), Some(name), Ok(ids)) = (state::stamp(library), library.file_name(), fs::read_to_string(unit.join("ids"))) else { return false };
    let noted = |(size, time): (u64, u128)| { let line = format!("{}\t{size}\t{time}\t", name.to_string_lossy()); ids.lines().any(|l| l.starts_with(&line)) };
    // On a drive where a file cannot have two names, cargo's one is a copy with a time of its own.
    let kept = unit.join(name);
    noted(now) || state::stamp(&kept).is_some_and(|k| k.0 == now.0 && noted(k)) && state::hash_file(&kept).is_some_and(|h| state::hash_file(library) == Some(h))
}

fn load(dir: &Path) -> Option<Record> { serde_json::from_slice(&fs::read(dir.join("link.json")).ok()?).ok() }

pub fn recorded(dir: &Path) -> Option<Made> {
    let r = load(dir)?;
    let mut s = Symbols::default();
    let files: Vec<PathBuf> = fs::read_dir(dir.join("objects")).ok()?.filter_map(Result::ok).map(|f| f.path()).filter(|f| f.extension().is_some_and(|e| e == "o")).collect();
    for one in state::for_each(&files, |f| { let mut s = Symbols::default(); s.add_object(&fs::read(f).ok()?)?; Some(s) }) { s.join(one?); }
    s.finish();
    Some(Made { outputs: r.outputs, sources: s.sources, wanted: s.wanted })
}

/// Links again when a library changed since the last link.
pub fn again(dir: &Path) -> Again {
    let Some(mut r) = load(dir) else { return Again::Impossible("no link record".into()) };
    let _known = crate::slots::Contents::of(dir);
    let mut same = !names_a_place(dir, &r);
    for (path, known) in &mut r.inputs {
        let Some(now) = state::stamp(Path::new(path)) else { return Again::Impossible(format!("{path} is gone")) };
        if now != *known { same = false; *known = now; }
    }
    if same {
        for o in &r.outputs {
            if !o.is_file() && state::place(&dir.join(o.file_name().unwrap_or_default()), o).is_err() { return Again::Impossible("the program is gone".into()); }
        }
        return Again::Unchanged;
    }
    // The linker must not write into a file that has a second name.
    for o in &r.outputs { let _ = fs::remove_file(o); }
    let mut args = r.args.clone();
    args.extend(ghosts(dir, &args));
    let code = link(&r.program, &args, dir, Some(&r.cwd), &r.env);
    if code != 0 { return Again::Impossible(format!("linking again failed with {code}")); }
    if keep_outputs(dir, &r).is_err() { return Again::Impossible("the program cannot be kept".into()); }
    if serde_json::to_vec(&r).ok().and_then(|b| state::write_atomic(&dir.join("link.json"), &b).ok()).is_none() { let _ = fs::remove_file(dir.join("link.json")); }
    Again::Linked
}

/// The record of the last link as text, for another checkout.
pub fn record_text(dir: &Path) -> Option<String> { load(dir)?; fs::read_to_string(dir.join("link.json")).ok() }

/// What a call of rustc lets the linker read and write.
pub struct Reach { read: Vec<PathBuf>, handed: Vec<PathBuf>, out: PathBuf, state: PathBuf, known: BTreeMap<PathBuf, bool> }

impl Reach {
    /// `folders`: where libraries may come from. `handed`: files that the call names one by one. Links and spellings do not matter, so every folder is compared by its own name on the drive.
    pub fn new<'a>(folders: impl Iterator<Item = &'a Path>, handed: &[PathBuf], out: &Path, state: &Path) -> Self {
        let own = |p: &Path| fs::canonicalize(p).unwrap_or_else(|_| p.to_owned());
        let mut read: Vec<PathBuf> = folders.map(own).collect();
        read.sort();
        read.dedup();
        Self { read, handed: handed.iter().map(|p| own(p)).collect(), out: own(out), state: own(state), known: BTreeMap::new() }
    }
    /// May the linker look for libraries in this folder?
    fn is_searched(&mut self, folder: &Path) -> bool {
        if let Some(k) = self.known.get(folder) { return *k; }
        // The compiler's own libraries, and those of the system's.
        let of_the_compiler = folder.ancestors().any(|a| a.ends_with("lib/rustlib")) || crate::cold::store::is_toolchain(folder);
        let ok = of_the_compiler || fs::canonicalize(folder).is_ok_and(|f| self.read.binary_search(&f).is_ok() || f.starts_with(&self.state));
        self.known.insert(folder.to_owned(), ok);
        ok
    }
    fn is_read(&mut self, file: &Path) -> bool { self.is_searched(file.parent().unwrap_or(file)) || !self.handed.is_empty() && fs::canonicalize(file).is_ok_and(|f| self.handed.contains(&f)) }
    /// `None`: everything that the record names is in reach. Otherwise the first thing that is not.
    fn beyond(&mut self, r: &Record) -> Option<String> {
        for a in &r.args {
            let (flag, _, path) = parts(a);
            let p = Path::new(path);
            // A name without a folder is looked for in the folders that the other arguments name.
            if !p.is_absolute() { continue; }
            let name = flag.trim_matches(['/', '-', ':']).to_ascii_uppercase();
            let parent = p.parent().unwrap_or(p);
            let ok = if name == "LIBPATH" { !p.is_dir() || self.is_searched(p) }
                else if MADE.contains(&name.as_str()) { fs::canonicalize(parent).is_ok_and(|f| f == self.out || f.starts_with(&self.state)) }
                else { self.is_read(p) };
            if !ok { return Some(path.to_owned()); }
        }
        r.inputs.keys().find(|p| !self.is_read(Path::new(p))).cloned()
    }
}

/// Links a program from the objects in `dir` as another checkout did. `record` has the names of this one already.
pub fn link_kept(dir: &Path, record: &str, reach: &mut Reach) -> Result<(), String> {
    let mut r: Record = serde_json::from_str(record).map_err(|e| e.to_string())?;
    if let Some(p) = reach.beyond(&r) { return Err(format!("{p} is not in a folder of this call")); }
    // Where this process may write, and what is in reach, belongs to the session and not to the program.
    for k in ["TMP", "TEMP"] { if let Ok(v) = std::env::var(k) { r.env.insert(k.into(), v); } }
    // rustc added the folder with the linker's helpers (`rc.exe`).
    let path = [r.env.remove("PATH"), std::env::var("PATH").ok()].into_iter().flatten().collect::<Vec<_>>().join(";");
    r.env.insert("PATH".into(), path);
    for (path, known) in &mut r.inputs { *known = state::stamp(Path::new(path)).ok_or_else(|| format!("{path} is not there"))?; }
    r.cwd = std::env::current_dir().map_err(|e| e.to_string())?;
    for o in &r.outputs { let _ = fs::remove_file(o); }
    let mut args = r.args.clone();
    args.extend(ghosts(dir, &args));
    let code = link(&r.program, &args, dir, Some(&r.cwd), &r.env);
    if code != 0 {
        let gone = r.args.iter().find(|a| Path::new(a).is_absolute() && !Path::new(a).is_file()).map(|a| format!(", {a} is not there")).unwrap_or_default();
        return Err(format!("linking failed with {code}{gone}"));
    }
    keep_outputs(dir, &r).map_err(|e| e.to_string())?;
    state::write_atomic(&dir.join("link.json"), &serde_json::to_vec(&r).map_err(|e| e.to_string())?).map_err(|e| e.to_string())
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    /// A record from another folder whose names were not all changed: nothing of it may be linked or written.
    #[test]
    #[cfg_attr(not(windows), ignore = "not switched on there yet")]
    fn nothing_beyond_the_folders_of_a_call() {
        let root = std::env::temp_dir().join(format!("{NAME}-reach-{}", std::process::id()));
        for d in ["one/deps", "two/deps", "two/state/objects", "elsewhere"] { fs::create_dir_all(root.join(d)).unwrap(); }
        for f in ["one/deps/libx.rlib", "two/deps/libx.rlib", "two/state/objects/a.o", "elsewhere/app.manifest", "elsewhere/other.lib"] { fs::write(root.join(f), b"").unwrap(); }
        let name = |f: &str| root.join(f).to_string_lossy().into_owned();
        let beyond = |args: &[String], inputs: &[String]| {
            let r = Record { args: args.to_vec(), inputs: inputs.iter().map(|i| (i.clone(), (0, 0))).collect(), ..Record::default() };
            // The folder in another spelling than in the record.
            Reach::new(std::iter::once(Path::new(&name("two/../two/deps").replace('\\', "/"))), &[root.join("elsewhere/app.manifest")], &root.join("two/deps"), &root.join("two/state")).beyond(&r)
        };
        let good = [name("two/deps/libx.rlib"), name("two/state/objects/a.o"), "kernel32.lib".into(), "/DEBUG".into(), format!("/OUT:{}", name("two/deps/app.exe")), format!("/LIBPATH:{}", name("two/deps")), format!("/MANIFESTINPUT:{}", name("elsewhere/app.manifest"))];
        let found = beyond(&good, &[name("two/deps/libx.rlib")]);
        let bad: Vec<_> = [name("one/deps/libx.rlib"), format!("/WHOLEARCHIVE:{}", name("one/deps/libx.rlib")), format!("/OUT:{}", name("one/deps/app.exe")), format!("/LIBPATH:{}", name("one/deps")), name("elsewhere/other.lib")].into_iter().filter(|a| beyond(std::slice::from_ref(a), &[]).is_none()).collect();
        let input = beyond(&[], &[name("one/deps/libx.rlib")]);
        fs::remove_dir_all(&root).unwrap();
        assert_eq!(found, None);
        assert!(bad.is_empty() && input.is_some(), "{bad:?}");
    }

    #[test]
    fn a_file_is_found_behind_every_flag() {
        assert_eq!(parts(r"/WHOLEARCHIVE:C:\p\x.lib"), ("/WHOLEARCHIVE:", "", r"C:\p\x.lib"));
        assert_eq!(parts(r"-ORDER:@C:\p\order.txt"), ("-ORDER:", "@", r"C:\p\order.txt"));
        assert_eq!(parts(r"C:\p\x.lib"), ("", "", r"C:\p\x.lib"));
        assert_eq!(parts("/DEBUG"), ("", "", "/DEBUG"));
        assert_eq!(parts("-flavor"), ("", "", "-flavor"));
    }
}
