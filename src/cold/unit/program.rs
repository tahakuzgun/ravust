//! A program of the project in another checkout. What rustc made of its own source is kept, the objects, and how they were linked. The
//! link is done here: the program itself is large, holds the names of this checkout, and depends on every library below.

use super::{Home, Known, Names, Unit, Whose, call_of, fs, log, stamp, store};
use crate::cold::later::Later;
use crate::linker;
use std::ffi::OsString;
use std::io::Write;
use std::path::{Path, PathBuf};

/// The call that linked the program, with the names every checkout understands.
const LINK: &str = store::LINK;
/// Stands for the folder of the rebuild side in it. Its name differs from one checkout to the next.
const STATE: &str = concat!("/", name!(), "-state");
fn in_json(dir: &Path) -> String { dir.to_string_lossy().replace('\\', "\\\\") }

fn known(rustc: &OsString, raw: &[OsString]) -> Option<Known> { Known::of_kind(rustc, raw, true).filter(|k| k.u.whose == Whose::Own) }

/// Links the program from kept objects. `state`: the folder of the rebuild side. Returns what rustc said.
pub fn take(rustc: &OsString, raw: &[OsString], state: &Path) -> Option<String> {
    let k = known(rustc, raw)?;
    if std::env::var_os(var!("COLD_VERIFY")).is_some() { return None; }
    let begun = std::time::Instant::now();
    if super::is_again() { k.drop_old(); return None; }
    // It may still lie where another checkout has built it.
    let found = k.find().or_else(|why| { let lock = k.begin(); if lock.is_some() && k.fetch(rustc, false) { k.find() } else { Err(why) } });
    let made = match found { Ok(m) => m, Err(why) => { log(&format!("{} program: {why}", k.u.name)); return None; } };
    let dir = store::entry(&k.root, &made.entry);
    match k.link(&dir, &made.home, state) {
        Ok(said) => { k.u.note(&made.entry); log(&format!("{} program: linked from kept objects in {} ms", k.u.name, begun.elapsed().as_millis())); Some(said) }
        Err(e) => { log(&format!("{} program: the kept objects cannot be used: {e}", k.u.name)); None }
    }
}

/// A program that cargo does not compile incrementally: `--release`, or `CARGO_INCREMENTAL=0`. `None`: not a call for the store.
///
/// The first one in a folder is kept. An edit is compiled as without this tool, because nearly no edit is ever built elsewhere.
pub fn run(rustc: &OsString, raw: &[OsString]) -> Option<i32> {
    let u = &known(rustc, raw)?.u;
    let args: Vec<&str> = raw.iter().map(|a| a.to_str()).collect::<Option<_>>()?;
    let target = args.iter().zip(args.iter().skip(1)).find(|(f, _)| **f == "--target").map(|(_, v)| *v).or_else(|| args.iter().find_map(|a| a.strip_prefix("--target=")));
    if u.name.starts_with("build_script_") || !cfg!(all(windows, target_env = "msvc")) || target.is_some_and(|t| !t.contains("windows-msvc")) { return None; }
    let profile = u.out.ancestors().skip(1).take(4).find(|p| p.join("build").is_dir()).unwrap_or(&u.out);
    let state = profile.join(crate::name::FOLDER).join(format!("{}-whole", crate::call::unit_in(&format!("{}{}", u.name, u.extra), &u.out)));
    let done = state.join("done");
    let edited = done.is_file();
    // Only the mark stays: nobody links this program again from here.
    let leave = || { let _ = fs::remove_dir_all(&state); let _ = fs::create_dir_all(&state).and_then(|()| fs::write(&done, b"")); };
    if fs::create_dir_all(&state).is_err() { return None; }
    if take(rustc, raw, &state).is_some() { leave(); return Some(0); }
    if edited || std::env::var_os(var!("COLD_VERIFY")).is_some() { return None; }
    let start = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos());
    let mut c = std::process::Command::new(rustc);
    c.args(raw).stderr(std::process::Stdio::piped());
    linker::prepare(&mut c, &state, args.iter().find_map(|a| a.strip_prefix("-Clinker=").or_else(|| a.strip_prefix("linker="))));
    let mut child = c.spawn().ok()?;
    let mut said = String::new();
    if let Some(err) = child.stderr.take() {
        use std::io::{BufRead, Write};
        for line in std::io::BufReader::new(err).split(b'\n').map_while(Result::ok) {
            let line = format!("{}\n", String::from_utf8_lossy(&line));
            let _ = std::io::stderr().write_all(line.as_bytes());
            said.push_str(&line);
        }
    }
    let code = child.wait().ok().and_then(|s| s.code()).unwrap_or(101);
    if code == 0 { linker::expect_since(&state, start); keep(rustc, raw, &state, &said, start, false); leave(); }
    Some(code)
}

/// Keeps the objects of a program that was just made. `later`: they stay in `state`, so the work can wait until the build is over.
pub fn keep(rustc: &OsString, raw: &[OsString], state: &Path, said: &str, start: u128, later: bool) {
    let Some(k) = known(rustc, raw) else { return };
    let Some(_lock) = k.begin() else { return };
    if k.find().is_ok() { return; }
    if !k.is_still(start, k.again) { log(&format!("{} program: not kept, {}", k.u.name, super::MOVED)); return; }
    if later && crate::cold::pack::works_later() && k.leave(rustc, raw, state, said, start).is_some() { store::tidy(&k.root); log(&format!("{} program: noted", k.u.name)); return; }
    let done = k.fill(rustc, state, said, start);
    let _ = fs::remove_dir_all(&k.make);
    store::tidy(&k.root);
    match done { Ok(()) => log(&format!("{} program: objects kept", k.u.name)), Err(e) => log(&format!("{} program: not kept, {e}", k.u.name)) }
}

/// Puts together what an entry of a program needs, in `make`.
pub(super) fn gather(u: &Unit, make: &Path, names: &Names, state: &Path) -> Result<(), String> {
    let text = |e: std::io::Error| e.to_string();
    let record = linker::record_text(state).ok_or("no link record")?;
    // A second name for the same file: rustc and this program replace objects, they never write into one (`linker::record`, `versions.rs`).
    for f in fs::read_dir(state.join("objects")).map_err(text)?.filter_map(Result::ok) { let to = make.join(f.file_name()); fs::hard_link(f.path(), &to).or_else(|_| store::copy(&f.path(), &to)).map_err(text)?; }
    // A build at this moment takes the old objects away before it writes a new record.
    let mine = in_json(&state.join("objects")) + "\\\\";
    for name in record.split(mine.as_str()).skip(1).filter_map(|r| r.split('"').next()) { if !make.join(name).is_file() { return Err(format!("{name} is gone")); } }
    let d = format!("{}{}.d", u.name, u.extra);
    fs::write(make.join(&d), crate::call::change_dep_info(&fs::read_to_string(u.out.join(&d)).map_err(text)?, |t| names.kept(t))).map_err(text)?;
    fs::write(make.join(LINK), names.home.leave(record.replace(&in_json(state), STATE))).map_err(text)
}

impl Known {
    /// Notes where the objects lie. `None`: that was not possible.
    fn leave(&self, rustc: &OsString, raw: &[OsString], state: &Path, said: &str, start: u128) -> Option<()> {
        let made = self.u.inputs(&self.u.out.join(format!("{}{}.d", self.u.name, self.u.extra)), start, &self.names).ok()?;
        // It is written last, and anew after every link.
        let record = state.join(LINK);
        let (size, time) = stamp(&record)?;
        Later { key: self.key.clone(), made, out: self.u.out.clone(), hashes: Vec::new(), files: vec![(record.to_str()?.to_owned(), size, time)], script: self.names.script.clone(), said: self.names.kept(said.to_owned()), state: state.to_owned(), call: Some(call_of(rustc, raw, true)?), plain: false }.write(&self.root).ok()
    }

    fn fill(&self, rustc: &OsString, state: &Path, said: &str, start: u128) -> Result<(), String> {
        let text = |e: std::io::Error| e.to_string();
        let Self { u, names, make, .. } = self;
        self.empty().ok_or("no folder")?;
        gather(u, make, names, state)?;
        let list = u.out.join(format!("{}{}.d", u.name, u.extra));
        let made = u.inputs(&list, start, names)?;
        store::write_how(make, &u.how(rustc, names, 0)?).map_err(text)?;
        let entry = u.keep_as(&self.root, &self.key, make, made, &names.kept(said.to_owned()), names, &std::env::var("CARGO_MANIFEST_DIR").unwrap_or_default())?;
        u.note(&entry);
        Ok(())
    }

    fn link(&self, dir: &Path, home: &str, state: &Path) -> Result<String, String> {
        let text = |e: std::io::Error| e.to_string();
        let Self { u, names, .. } = self;
        let folders = Home::changes(home, &names.home);
        fs::create_dir_all(&u.out).map_err(text)?;
        let to = state.join("objects");
        crate::versions::empty_objects(state);
        fs::create_dir_all(&to).map_err(text)?;
        let files: Vec<PathBuf> = fs::read_dir(dir).map_err(text)?.filter_map(Result::ok).filter(|f| !store::is_ours(&f.file_name())).map(|f| f.path()).collect();
        let (lists, files): (Vec<_>, Vec<_>) = files.into_iter().partition(|f| f.extension().is_some_and(|e| e == "d"));
        for f in lists { u.hand_over(&f, names).map_err(text)?; }
        // Unpacked and written side by side: a program of the project can have hundreds of them, and the person waits.
        let unpacking = crate::state::timed("unpack objects", &u.name);
        for done in crate::state::for_each(&files, |f| {
            let data = store::read(f).map_err(text)?;
            // An object names its checkout for the debugger.
            let new = if folders.is_empty() || f.extension().is_none_or(|e| e != "o") { None } else { crate::debug_names::rename(&data, &folders).map_err(|()| "an object of an unknown kind")? };
            fs::write(to.join(f.file_name().unwrap_or_default()), new.as_deref().unwrap_or(&data)).map_err(text)
        }) { done?; }
        drop(unpacking);
        let record = fs::read_to_string(dir.join(LINK)).map_err(text)?;
        // The record names libraries, and it came from another folder. Nothing may be linked but what this very call names.
        let mut reach = linker::Reach::new(u.search.iter().map(PathBuf::as_path).chain(u.externs.iter().filter_map(|e| e.1.parent())), &u.handed, &u.out, state);
        linker::link_kept(state, &names.home.enter(record, true).replace(STATE, &in_json(state)), &mut reach)?;
        let said = names.told(fs::read_to_string(dir.join("stderr")).map_err(text)?, true);
        std::io::stderr().write_all(said.as_bytes()).map_err(text)?;
        Ok(said)
    }
}
