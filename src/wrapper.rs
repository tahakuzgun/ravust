//! Stands between cargo and rustc.
//!
//! For every incrementally compiled crate it answers one question: did anything that can reach this crate change?
//! * Nothing changed: the kept result is put back and rustc is not started.
//! * Only the libraries' machine code changed: a program is linked again from its kept objects.
//! * Something changed: rustc runs as always. If the change was only inside invisible function bodies, the new library
//!   gets the metadata it had before, so the crates above it fall into the first two cases.

use crate::record::Difference;
use crate::name::NAME;
use crate::call::{self, Call, Kind};
use crate::interface;
use crate::linker;
use crate::lines;
use crate::objects;
use crate::state::{self, FileId, State};
use crate::versions;
use crate::world::World;
use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsString;
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

pub fn run(rustc: &OsString, raw: &[OsString]) -> i32 {
    let call = Call::parse(raw);
    if let Some(call) = call.as_ref().filter(|_| crate::system::ABOVE) { crate::ahead::recover(&call.root()); }
    let Some(call) = call.filter(|_| crate::system::ABOVE && std::env::var_os(var!("OFF")).is_none()) else { return plain(rustc, raw) };
    let Some(kind) = call.kind() else { return other(rustc, raw, &call) };
    let mut job = Job { rustc, raw, dir: call.root().join(call.unit()), root: call.root(), call, kind, note: String::new(), once: false, rest: false, plain: false, read: std::cell::RefCell::default() };
    let all = state::timed("all", &job.call.crate_name);
    let code = job.work();
    drop(all);
    job.log();
    code
}

/// Hands the call on, through another wrapper (sccache) when the project has one.
pub fn plain(rustc: &OsString, raw: &[OsString]) -> i32 { handed_on(rustc, raw, None) }

/// `above`: the folder of the kept crates that this one may stand on.
fn handed_on(rustc: &OsString, raw: &[OsString], above: Option<&Path>) -> i32 {
    // Asked before the store takes the old library away.
    let words = crate::cold::words(raw);
    let kept = crate::cold::run(rustc, raw).or_else(|| crate::cold::run_program(rustc, raw));
    let code = kept.unwrap_or_else(|| {
        let mut said = Vec::new();
        let code = status(crate::next::call(rustc, &[raw, &words].concat(), above.is_some().then_some(&mut said)));
        if code != 0 && let Some(root) = above { start_over(root, &String::from_utf8_lossy(&said)); }
        code
    });
    tell(raw, kept.is_some(), code);
    code
}

/// The line for `ravust why` about a crate that is not compiled incrementally: a package, or any crate of a release build.
fn tell(raw: &[OsString], by_store: bool, code: i32) {
    let after = |f: &str| raw.iter().zip(raw.iter().skip(1)).find(|(a, _)| *a == f).and_then(|(_, v)| v.to_str());
    let (Some(profile), Some(name)) = (crate::cold::users::profile(raw), after("--crate-name")) else { return };
    let package = std::env::var("CARGO_PKG_NAME").unwrap_or_default();
    let name = if name.starts_with("build_script_") { format!("{package} (build script)") } else { name.to_owned() };
    let kind = if std::env::current_dir().is_ok_and(|d| crate::cold::store::is_package(&d)) { "Package" } else if after("--crate-type").is_some_and(|t| t == "lib" || t == "rlib") { "Lib" } else { "Linked" };
    let what = crate::cold::last().filter(|_| by_store).unwrap_or_else(|| if crate::system::STORE { "compiled, the store does not keep this kind of call" } else { "compiled, packages and programs are not kept on this system yet" }.into());
    let what = crate::cold::alone().unwrap_or(what);
    // The last word of the store can be about keeping the result.
    let what = if ["taken", "linked", "compiled"].iter().any(|w| what.starts_with(w)) { what } else { format!("compiled, {what}") };
    write_line(&profile.join(crate::name::FOLDER), &name, kind, &format!("{what}{}", if code == 0 { "" } else { ", with errors" }));
}

/// One line a crate for `ravust why`. The first field tells the cargo processes apart.
pub(crate) fn write_line(root: &Path, name: &str, kind: &str, what: &str) {
    let run = crate::system::build().unwrap_or_default();
    let file = root.join("log");
    if fs::metadata(&file).is_ok_and(|m| m.len() > 1 << 20) { let _ = fs::remove_file(&file); }
    let open = || fs::OpenOptions::new().create(true).append(true).open(&file);
    if let Ok(mut f) = open().or_else(|_| fs::create_dir_all(root).and_then(|()| open())) { let _ = f.write_all(format!("{:016x}\t{name}\t{kind}\t{what}\n", objects::hash64(run.as_bytes())).as_bytes()); }
}

/// A crate this tool does not manage but that may use managed ones (`cdylib`, `dylib`, `staticlib`).
fn other(rustc: &OsString, raw: &[OsString], call: &Call) -> i32 {
    if !call.msvc {
        if !call.elf { return plain(rustc, raw); }
        let _ = fs::create_dir_all(call.root()).and_then(|()| fs::write(call.root().join(OTHERS), b""));
        return handed_on(rustc, raw, Some(&call.root()));
    }
    let _ = fs::create_dir_all(call.root()).and_then(|()| fs::write(call.root().join(OTHERS), b""));
    let dir = call.root().join(call.unit());
    let run = |args: &[OsString], small: bool| {
        let mut c = Command::new(rustc);
        c.args(args);
        linker::assist(&mut c, &dir, call.linker.as_deref());
        if small { crate::phone::prepare(&mut c); }
        status(c.status())
    };
    if let Some(args) = crate::phone::without(call, raw, &dir) {
        let code = run(&args, true);
        if code != 0 { return code; }
        if crate::phone::finish(call, &dir) { write_line(&call.root(), &call.crate_name, "Linked", "compiled, without the libraries that only phones need"); return 0; }
    }
    run(raw, false)
}

/// rustc says that a crate below does not fit to another one. If it is a managed one, something here is wrong: drop all
/// of it, and take away the outputs too, so that cargo compiles every crate again.
fn start_over(root: &Path, stderr: &str) {
    if !stderr.contains("E0460") && !stderr.contains("E0463") { return; }
    let units: Vec<String> = fs::read_dir(root).into_iter().flatten().filter_map(Result::ok).map(|e| e.file_name().to_string_lossy().into_owned()).collect();
    if !units.iter().filter_map(|u| u.rsplit_once('-')).any(|(name, _)| stderr.contains(&format!("`{name}`"))) { return; }
    eprintln!("{NAME}: the kept crates do not fit together. Everything is dropped; please build again.");
    for u in units {
        let dir = root.join(u);
        // The note could be damaged, and only cargo's files for this profile are meant.
        let inside = |p: &Path| root.parent().is_some_and(|t| p.starts_with(t)) && !p.components().any(|c| c == std::path::Component::ParentDir) && p.extension().is_some_and(|e| e == "rmeta");
        if let Ok(out) = fs::read_to_string(dir.join("out")) && inside(Path::new(&out)) { let _ = fs::remove_file(out); }
        let _ = fs::remove_dir_all(dir);
    }
}

/// Exists when such a crate was built in this profile.
const OTHERS: &str = "others";

fn status(s: std::io::Result<std::process::ExitStatus>) -> i32 {
    match s { Ok(s) => s.code().unwrap_or(101), Err(e) => { eprintln!("{NAME}: cannot start the compiler: {e}"); 101 } }
}

/// What to do with a crate that was built before.
enum Next { Same, /** The same, but what it is linked from changed. */ Link, /** The same, but it contains code from below that changed. */ Below, Edited(Vec<String>), Compile(String), /** Whatever was built before. */ Once(String) }

struct Job<'a> { rustc: &'a OsString, raw: &'a [OsString], call: Call, kind: Kind, root: PathBuf, dir: PathBuf, note: String, /** A macro has to look again, whatever is known. */ once: bool, /** The notes about this program rest (`rest.rs`). */ rest: bool, /** rustc is called with the very arguments of cargo, and calls the linker itself. */ plain: bool, /** What was read beside the compiler. */ read: std::cell::RefCell<Option<Read>> }

/// The dependents may stay: with the metadata of before (true: which fits the source of now in every line, and nothing is missing), or with new metadata except for some of them.
enum Pinned { Kept(String, bool), Renewed(String, Around) }

/// Stands in the mark `must` when the lines of code from below are all that changed in a crate: what [`crate::lines`] has to write there. With
/// an empty mark, or one that does not fit, the crate is compiled.
#[derive(serde::Serialize, serde::Deserialize)]
struct Follow { format: u32, /** Size and time of the library that has the old lines. */ library: (u64, u128), steps: Vec<Step> }
/// One version of a crate below and the next: the hashes in their metadata, and what moved.
#[derive(serde::Serialize, serde::Deserialize)]
struct Step { unit: String, from: [u8; 16], to: [u8; 16], files: Vec<lines::Moved> }

/// What another checkout has to know about a kept library to judge its own version of the source against it.
#[derive(serde::Serialize, serde::Deserialize)]
struct Known { format: u32, inputs: BTreeMap<String, String>, interface: BTreeMap<String, interface::Facts>, macros: BTreeSet<String>, edited: BTreeSet<String> }

/// The source of a crate as [`Job::remember`] writes it down, and when the compiler began that made it.
struct Read { start: u128, inputs: BTreeMap<String, FileId>, macros: BTreeSet<String>, interface: BTreeMap<String, interface::Facts>, /** What a macro may have read, and what [`versions::noted`] says of it. */ beside: Option<(Vec<String>, String, Option<String>)> }

/// Whoever waits for the compiler to say which files it has read. A call is about one crate.
static WAITS: std::sync::Mutex<Option<std::sync::mpsc::Sender<()>>> = std::sync::Mutex::new(None);
/// A line of the compiler. It announces the list of files when it has read them all, long before the machine code is made.
pub(crate) fn heard(line: &str) { if line.contains("\"emit\":\"dep-info\"") { knows_the_files(); } }
fn knows_the_files() { if let Ok(mut w) = WAITS.lock() && let Some(w) = w.take() { let _ = w.send(()); } }

const KNOWN: u32 = state::FORMAT * 1000 + interface::RULES;

/// What enters a crate apart from its own source files.
#[derive(Clone)]
struct Around { call: String, externs: Vec<(String, String)>, generated: String }

impl Job<'_> {
    fn log(&self) {
        write_line(&self.root, &self.call.crate_name, &format!("{:?}", self.kind), &self.note);
        let add = |file: &Path, line: &str| { if let Ok(mut f) = fs::OpenOptions::new().create(true).append(true).open(file) { let _ = f.write_all(line.as_bytes()); } };
        if let Some(file) = std::env::var_os(var!("LOG")) { add(Path::new(&file), &format!("{} {:?}: {}\n", self.call.crate_name, self.kind, self.note)); }
    }

    /// A build can be stopped at any moment, and then files, lists and notes of this folder belong to different states. No single step has to
    /// care about that: as long as somebody works here the folder is marked, and whoever finds the mark of another one uses nothing of it.
    fn work(&mut self) -> i32 {
        let mark = self.dir.join(state::OPEN);
        if mark.exists() || fs::create_dir_all(&self.dir).and_then(|()| fs::write(&mark, b"")).is_err() { self.forget(); }
        // Also when nothing is compiled: a state of before can be brought back, and only linked.
        if self.kind == Kind::Linked { crate::once::note_call(&self.dir, &self.call.args); }
        let code = self.decide();
        if fs::remove_file(&mark).is_err() && mark.exists() { self.forget(); }
        code
    }

    /// No crate of the project stands below this program, so nothing but its own source can make it another one.
    fn stands_alone(&self) -> bool { self.is_program() && !self.call.externs.iter().any(|e| unit_of(e).is_some()) }

    /// Would cargo alone be done with the link before this tool has thought about it? The last links tell, or a linker for which this tool can do nothing: one that it
    /// does not know, or `rust-lld` and a program that cannot be made in two parts.
    /// A library below that has lost code needs the tool.
    fn hands_off(&self, alone: bool) -> bool {
        let links = crate::rest::Links::load(&self.dir);
        let is_in_vain = links.is_shortest() || self.call.linker.as_deref().is_some_and(|l| !linker::is_microsofts(l) && (!crate::once::takes(l) || links.is_refused_now()));
        is_in_vain && (alone || !linker::has_ghosts(&self.dir)) && !crate::rest::never_hands_off()
    }

    /// The call as cargo made it. Nothing is written down but what it was made from.
    fn resting(&mut self, mut notes: crate::rest::Notes) -> i32 {
        // What was known is about an older program from now on. Its objects go to the state that waits for them.
        versions::empty_objects(&self.dir);
        self.forget();
        for f in ["link.json", "wanted"] { let _ = fs::remove_file(self.dir.join(f)); }
        self.rest = true;
        self.plain = self.hands_off(self.stands_alone());
        if self.plain {
            // The linker writes into the file that is there, and that one can have another name with what is kept. Nothing of ours is worth its place, either.
            for e in ["exe", "pdb"] { let _ = fs::remove_file(self.call.out_dir.join(format!("{}.{e}", self.call.stem()))); }
            if self.dir.join("inplace").is_dir() { let _ = fs::remove_dir_all(self.dir.join("inplace")); }
        }
        let begun = std::time::Instant::now();
        let (code, _, _) = self.compile(None, false);
        if self.plain && code == 0 { let mut l = crate::rest::Links::load(&self.dir); l.alone(u64::try_from(begun.elapsed().as_millis()).unwrap_or(u64::MAX)); l.save(&self.dir); }
        self.note = if code == 0 { "compiled, resting: notes would cost more than they give".into() } else { "compiled, with errors".into() };
        if code == 0 && let Some((files, _)) = call::dep_info(&self.call.dep_info()) { notes.built(&self.dir, files); crate::rest::note_branch(&self.dir); }
        code
    }

    fn decide(&mut self) -> i32 {
        let mut notes = if self.is_program() { crate::rest::Notes::load(&self.dir) } else { crate::rest::Notes::default() };
        let alone = self.stands_alone();
        if notes.rest(&self.dir) && (alone || !crate::rest::never_hands_off()) {
            if !alone { self.note_under(); }
            crate::ahead::edited(&self.call, &self.dir);
            return self.resting(notes);
        }
        if let Some(old) = self.just_edited(alone) {
            self.note_under();
            crate::ahead::edited(&self.call, &self.dir);
            { let _t = state::timed("versions: put away", &self.call.crate_name); if let Err(e) = versions::put_away(&self.root, &self.dir, &old, true) { crate::cold::log(&format!("{}: its last state is not kept: {e}", self.call.crate_name)); } }
            if notes.lie_down(&self.dir, &old.inputs, alone) { return self.resting(notes); }
        }
        let Some(around) = ({ let _t = state::timed("around", &self.call.crate_name); self.around() }) else { self.note = "compiled, an input cannot be read".into(); return self.fresh(None) };
        // Dependents start before this crate is finished. They have to know that it is managed, and where its metadata lies.
        if self.kind != Kind::Linked { let _ = fs::create_dir_all(&self.dir).and_then(|()| state::write_atomic(&self.dir.join("out"), self.call.output("rmeta").to_string_lossy().as_bytes())); }
        self.note_under();
        let Some(old) = State::load(&self.dir) else {
            if self.back(&around, None) { return 0; }
            if let Some((old, changed)) = self.from_elsewhere(&around) { return self.candidate(old, around, &changed); }
            self.note = "compiled, first time".into();
            return self.fresh(Some(around));
        };
        let next = { let _t = state::timed("judge", &self.call.crate_name); self.judge(&old, &around) };
        if matches!(next, Next::Same) {
            match self.reuse(old) { Ok(()) => return 0, Err(why) => self.note = format!("compiled, {why}") }
            return self.fresh(Some(around));
        }
        if self.is_program() && matches!(next, Next::Compile(_)) && differs(&old, &around).is_none() { crate::ahead::edited(&self.call, &self.dir); }
        // Compiled before in this folder, before a change of branch or an edit that was taken back?
        if !matches!(next, Next::Once(_)) {
            let _t = state::timed("versions", &self.call.crate_name);
            if ({ let _t = state::timed("versions: put away", &self.call.crate_name); versions::put_away(&self.root, &self.dir, &old, self.is_program()).inspect_err(|e| crate::cold::log(&format!("{}: its last state is not kept: {e}", self.call.crate_name))).is_ok() }) && self.back(&around, Some(&old)) { return 0; }
            // It may have begun to put something back.
            if State::load(&self.dir).is_none() { self.note = "compiled, an earlier state could not be put back".into(); return self.fresh(Some(around)); }
        }
        match next {
            Next::Link => match self.reuse(old) { Ok(()) => 0, Err(why) => { self.note = format!("compiled, {why}"); self.fresh(Some(around)) } },
            Next::Same | Next::Below => self.renew(old, around),
            Next::Compile(_) if self.is_program() && (alone || differs(&old, &around).is_none() && !crate::rest::never_hands_off()) && notes.lie_down(&self.dir, &old.inputs, alone) => self.resting(notes),
            Next::Compile(why) => { self.note = why; self.fresh(Some(around)) }
            // The store has what the macros gave last time, and somebody wants them to look again.
            Next::Once(why) => { self.note = why; self.once = true; crate::cold::again(); self.fresh(Some(around)) }
            Next::Edited(changed) => self.candidate(old, around, &changed),
        }
    }

    fn note_under(&self) { versions::note_under(&self.dir, &self.call.externs.iter().filter_map(|e| unit_of(e)).collect::<Vec<_>>()); }

    /// The state of a program that somebody has edited since, on the same branch, to a text that no kept state was made from. It is compiled whatever else
    /// changed, and rests from then on. So nobody has to ask for the rest, which takes longest where a build script has left much.
    fn just_edited(&self, alone: bool) -> Option<State> {
        if !self.is_program() || !alone && crate::rest::never_hands_off() || crate::rest::went_elsewhere(&self.dir) != Some(false) { return None; }
        let old = State::load(&self.dir)?;
        let now: BTreeMap<&str, String> = old.inputs.iter().map(|(f, i)| Some((f.as_str(), state::identify(Path::new(f), Some(i))?.hash))).collect::<Option<_>>()?;
        let is_other = old.inputs.iter().any(|(f, i)| now.get(f.as_str()) != Some(&i.hash));
        let found = is_other && !versions::had(&self.root, &self.dir, &now);
        drop(now);
        found.then_some(old)
    }

    fn judge(&self, old: &State, around: &Around) -> Next {
        if let Some(why) = differs(old, around) { return Next::Compile(format!("compiled, {why}")); }
        // Own source files.
        let mut changed = Vec::new();
        let mut again = None;
        for (path, known) in &old.inputs {
            match state::identify(Path::new(path), Some(known)) {
                // Saved again without a change, as somebody does who wants a macro to look once more.
                Some(now) if now.hash == known.hash && now.time != known.time && old.macros_read.is_some() => { again.get_or_insert(path); }
                Some(now) if now.hash == known.hash => {}
                Some(_) => changed.push(path.clone()),
                None => return Next::Compile(format!("compiled, {path} is gone")),
            }
        }
        // A program that was edited is compiled, whatever else changed.
        let edited = || Next::Compile(format!("compiled, {} changed", changed.join(", ")));
        if self.is_program() && !changed.is_empty() && again.is_none() { return edited(); }
        // A macro may give something else although the source is the same, so nothing is compared then.
        if old.macros_read.is_some() && old.macros_read != crate::beside::here(old.inputs.keys(), &old.named, u128::MAX) { return Next::Compile("compiled, files that a macro may read changed".into()); }
        if let Some(path) = again { return Next::Once(format!("compiled, {path} was saved again")); }
        if changed.is_empty() {
            if self.must() { return Next::Below; }
            // A macro that is linked again is another file, and all its users are compiled. The one of before may be there.
            return if self.kind == Kind::Linked && !self.is_program() && !linker::fits(&self.dir) { Next::Link } else { Next::Same };
        }
        if self.kind == Kind::Linked || !changed.iter().all(|c| old.interface.contains_key(c)) { return edited(); }
        Next::Edited(changed)
    }

    /// A program is linked again from its kept objects. A macro is kept as the file it is: its users stay only with the same one.
    fn is_program(&self) -> bool { self.kind == Kind::Linked && self.call.crate_types != ["proc-macro"] }

    fn below(&self) -> Option<BTreeMap<String, String>> { versions::below(&self.dir) }

    /// For tests: ends here as if the build had been stopped, when `RAVUST_TEST_CUT` is `<crate>/<place>`.
    #[cfg(debug_assertions)]
    fn cut(&self, place: &str) { if std::env::var(var!("TEST_CUT")).is_ok_and(|c| c == format!("{}/{place}", self.call.crate_name)) { std::process::exit(9); } }
    #[cfg(not(debug_assertions))]
    #[allow(clippy::unused_self)]
    fn cut(&self, _: &str) {}

    /// Puts back an earlier state of this crate that fits to everything as it is now.
    fn back(&mut self, around: &Around, known: Option<&State>) -> bool {
        let now = versions::Now { call: &around.call, externs: &around.externs, generated: &around.generated, known, below: self.below() };
        let Some(mut version) = versions::find(&self.root, &self.dir, &now, self.is_program()) else { return false };
        // Crates above may contain code of the state that is here now, and by the identity alone they would stay. They get their mark first:
        // cargo starts them as soon as it hears of the metadata, and a build can be cut off at any place. One mark too many costs a look.
        if self.kind != Kind::Linked && known.and_then(|k| Some(k.made.as_ref()?.0)).or_else(|| versions::hash_of(&self.dir)) != versions::first_hash_in(&version) {
            let me = self.dir.to_string_lossy().into_owned();
            // `check` puts no code of others into a crate. Only a message can show some.
            let shown = known.filter(|_| self.kind == Kind::Check).map(|k| self.showing(k.inputs.keys()));
            for unit in versions::above(&self.root, &me).into_iter().filter(|u| shown.as_ref().is_none_or(|s| u.file_name().is_some_and(|n| s.contains(&*n.to_string_lossy())))) { if fs::write(unit.join(MUST), b"").is_err() && fs::remove_file(unit.join("state.json")).is_err() { return false; } }
        }
        self.cut("away");
        let Ok(s) = versions::put_back(&mut version, &self.dir, self.is_program()) else { return false };
        self.cut("putting");
        let ready = match self.kind { Kind::Linked if self.is_program() => linker::must_link(&self.dir), Kind::Linked => linker::settle(&self.dir), _ => Some(()) };
        if ready.is_none() || self.reuse(s).is_err() { let _ = fs::write(self.dir.join(state::CHANGING), b""); return false; }
        let _ = fs::remove_file(self.dir.join(MUST));
        self.cut("back");
        let _ = fs::remove_dir_all(version);
        self.note = format!("back, {}", self.note);
        true
    }

    /// `CARGO_PRIMARY_PACKAGE` says who was named with `-p`. rustc has the name only to propose it for a misspelt one, so it does not count for rustc. A source
    /// that reads it has it in the dep-info ([`State::env`]), and a macro that may read it has it in what [`crate::beside::here`] compares. Clippy asks for it
    /// (`--no-deps`), and nobody knows what another program in the compiler's place does.
    fn around(&self) -> Option<Around> {
        let mut h = blake3::Hasher::new();
        let mut line = |s: &str| { h.update(&(s.len() as u64).to_le_bytes()).update(s.as_bytes()); };
        for a in self.call.args.iter().filter(|a| !a.starts_with("--diagnostic-width")) { line(a); }
        line(&self.rustc.to_string_lossy());
        if let Some((size, time)) = state::stamp(Path::new(self.rustc)) { line(&format!("{size} {time}")); }
        line(&std::env::current_dir().ok()?.to_string_lossy());
        let is_rustc = Path::new(self.rustc).file_stem().is_some_and(|s| s.eq_ignore_ascii_case("rustc"));
        let mut env: Vec<(String, String)> = std::env::vars_os().map(|(k, v)| (k.to_string_lossy().into_owned(), v.to_string_lossy().into_owned())).filter(|(k, _)| {
            (k.starts_with("CARGO") || k.starts_with("RUST") || k.starts_with("CLIPPY") || k == "OUT_DIR") && !k.starts_with("CARGO_TERM_") && !k.starts_with("CARGO_BUILD_") && !k.starts_with("CARGO_REGISTR")
                && !matches!(k.as_str(), "RUSTC_WRAPPER" | "CARGO_MAKEFLAGS" | "CARGO_HOME" | "CARGO_TARGET_DIR" | "CARGO_INCREMENTAL" | "RUST_LOG" | "RUST_BACKTRACE" | "RUST_LIB_BACKTRACE" | "RUST_RECURSION_COUNT")
                && !(is_rustc && k == "CARGO_PRIMARY_PACKAGE")
        }).collect();
        env.sort();
        for (k, v) in env { line(&k); line(&v); }
        let call = h.finalize().to_hex().to_string();
        let mut externs = Vec::new();
        for e in &self.call.externs { externs.push((e.to_string_lossy().into_owned(), identity(e)?)); }
        let (mut h, notes) = (blake3::Hasher::new(), self.call.root().join(state::NOTES));
        if let Some(out) = std::env::var_os("OUT_DIR") { state::hash_tree(Path::new(&out), &mut h, false, &notes); }
        // The source can name a library too (`#[link]`), so the folders count without `-l`.
        for d in &self.call.native_dirs { state::hash_tree(d, &mut h, true, &notes); }
        Some(Around { call, externs, generated: h.finalize().to_hex().to_string() })
    }

    /// Everything as it was: put the outputs back, or link again when only machine code below changed. The error says why not.
    fn reuse(&mut self, mut old: State) -> Result<(), String> {
        let gone = |p: &Path| format!("{} is gone", p.display());
        self.lay_list()?;
        if self.kind == Kind::Linked {
            // The program has several names, and a tool that writes an icon or a signature into one of them changes them all. Cargo deletes its
            // own name before it calls, then the kept one would be handed out.
            for (path, id) in &old.outputs {
                let out = Path::new(path);
                let there = if out.is_file() { out.to_path_buf() } else { self.dir.join(out.file_name().unwrap_or_default()) };
                if state::stamp(&there) != Some((id.size, id.time)) && linker::must_link(&self.dir).is_none() { return Err(format!("{path} was changed")); }
            }
            let linked = match linker::again(&self.dir) { linker::Again::Unchanged => false, linker::Again::Linked => true, linker::Again::Impossible(why) => return Err(why) };
            self.cut("again");
            for (path, id) in &mut old.outputs {
                let (p, before) = (Path::new(path), state::stamp(Path::new(path)));
                crate::inplace::touch(&self.dir, p).map_err(|e| format!("{path}: {e}"))?;
                (id.size, id.time) = state::stamp(p).ok_or_else(|| gone(p))?;
                crate::same::has_new_time(&self.dir, p, before);
                // The same file, or on some drives a copy, which gets the same time for the question above.
                let kept = self.dir.join(p.file_name().unwrap_or_default());
                if state::stamp(&kept).is_some_and(|k| k.0 == id.size && k.1 != id.time) { fs::metadata(p).and_then(|m| m.modified()).and_then(|t| state::set_time(&kept, t)).map_err(|e| format!("{path}: {e}"))?; }
                if linked { id.hash = format!("{}:{}", id.size, id.time); }
            }
            self.note = if linked { "linked again" } else { "kept" }.into();
        } else {
            self.refresh_hashes(&mut old)?;
            for (path, id) in &mut old.outputs {
                let out = Path::new(path);
                let kept = self.dir.join(out.file_name().unwrap_or_default());
                // Cargo sets the time of what `check` made, and the kept file is the same file under another name.
                let same = state::stamp(&kept) == Some((id.size, id.time)) || !id.hash.is_empty() && state::hash_file(&kept).as_deref() == Some(id.hash.as_str());
                if !same { return Err(format!("{} was changed", kept.display())); }
                // A hard link shares its time with the kept file; a copy does not.
                state::place(&kept, out).and_then(|()| state::touch(out)).and_then(|()| state::touch(&kept)).map_err(|e| format!("{path}: {e}"))?;
                (id.size, id.time) = state::stamp(&kept).ok_or_else(|| gone(&kept))?;
            }
            self.note = "kept".into();
        }
        versions::stands_on(&self.dir, self.below(), false);
        if self.is_program() { crate::rest::note_branch(&self.dir); } else if self.kind == Kind::Linked { linker::note_contents(&self.dir); }
        self.write_ids(&old).and_then(|()| old.save(&self.dir)).map_err(|e| e.to_string())?;
        eprint!("{}", old.stderr);
        Ok(())
    }

    /// Only source files changed. Compile, and keep the old metadata when nothing visible changed.
    fn candidate(&mut self, old: State, around: Around, changed: &[String]) -> i32 {
        let start = now();
        // What others can see for certain now, whatever the comparison at the end would say. The crates above are all compiled again, so they need not wait.
        let new = std::cell::OnceCell::new();
        // So many files at once are another branch. Somebody who edits one or two goes on there, and the next compile needs the notes at once.
        let plain = self.without_notes(changed.len() > 3);
        let ((code, stderr, held), read) = self.beside(&around.call, start, || self.compile(Some(&|| {
            let is = self.shows_more(changed).is_some_and(|n| new.set(n).is_ok());
            // Only then all of the source is read, and with a compiler that still has the machine code to make nobody waits for that.
            if is { knows_the_files(); }
            is
        }), plain));
        self.read.replace(read);
        if code != 0 { eprint!("{held}"); self.note = "compiled, with errors".into(); return code; }
        self.cut("compiled");
        if self.kind == Kind::Lib { crate::ahead::edited(&self.call, &self.dir); }
        // Who has the new metadata already must not see the one of before put back.
        let pinned = if let Some(why) = new.into_inner() { Err((why, around)) } else { self.pin(&old, around, changed, &stderr, start) };
        match pinned {
            Ok(Pinned::Kept(n, whole)) => {
                self.note = format!("compiled, interface kept ({n})");
                // Another checkout with this version of the source can use it, together with the dependents that were kept.
                if whole && self.kind == Kind::Lib { crate::cold::keep_made(self.rustc, self.raw, &stderr, start, &self.dir); }
            }
            Ok(Pinned::Renewed(n, around)) => {
                self.note = format!("compiled, {n}");
                self.cut("renewed");
                if self.remember(around, stderr, start, Some(&old)).is_err() { self.forget(); }
            }
            Err((why, around)) => {
                self.note = format!("compiled, {why}");
                if self.remember(around, stderr, start, None).is_err() { self.forget(); }
            }
        }
        eprint!("{held}");
        if plain { crate::ahead::taken(self.rustc, self.raw, &self.call, &self.dir, true); }
        code
    }

    /// Shall this library be compiled without rustc's notes for the next time? After a change of branch in a folder that was filled from the store there
    /// are none to go on from, and writing some takes a sixth of the compiler's work and more. The quiet work makes them for what was edited lately, and
    /// for a crate of which many files changed while nothing below it did: all the others wait for that one, and their own notes gave nothing.
    /// `is_time`: this is such a moment. `RAVUST_PLAIN`: `0` never, `always` also in a first build, for tests.
    fn without_notes(&self, is_time: bool) -> bool {
        let asked = std::env::var(var!("PLAIN")).unwrap_or_default();
        crate::system::STORE && self.kind == Kind::Lib && self.call.unoptimised() && asked != "0" && (asked == "always" || is_time && crate::ahead::sessions(&self.call.incremental, &self.call.crate_name).is_empty())
    }

    /// Something public that was not there before, in one of the changed files: the compiler has just written its name into the metadata, and the kept one
    /// does not have the word at all. [`Self::pin`] would find the same, but only when the machine code is made, and a crate at the bottom of a
    /// project kept all others waiting until then. A wrong answer here costs time and nothing else: the new metadata stays as cargo knows it.
    fn shows_more(&self, changed: &[String]) -> Option<String> {
        if self.kind != Kind::Lib { return None; }
        let texts: Vec<String> = changed.iter().map(fs::read_to_string).collect::<Result<_, _>>().ok()?;
        // A short word stands in there by chance, between the bytes of a hash. In `tests/second.rs` that was an `n`.
        let mut names: BTreeSet<String> = texts.iter().flat_map(|t| interface::public_names(t)).filter(|n| n.len() > 5).collect();
        let _t = state::timed("shows more", &self.call.crate_name);
        for (of, there) in [(self.dir.join(format!("lib{}.rmeta", self.call.stem())), false), (self.call.output("rmeta"), true)] {
            if names.is_empty() { return None; }
            let words = crate::meta::words(&fs::read(of).ok()?, &names);
            names.retain(|n| words.contains(n) == there);
        }
        // The comparison of the source would say the same of every such item, and it takes half a second in a big crate.
        names.pop_first().map(|name| format!("the interface changed, `{name}` is new"))
    }

    /// A library that the new metadata names and the kept one does not. Whoever links a program above was told of the libraries by the kept
    /// one, so the linker would miss this one. What a library brings along itself stands beside it, and one that is used no more does no harm.
    fn first_use(&self, new: &[u8]) -> Option<String> {
        let Ok(before) = fs::read(self.dir.join(format!("lib{}.rmeta", self.call.stem()))) else { return Some("a library".into()) };
        self.call.externs.iter().map(|e| e.file_stem().unwrap_or_default().to_string_lossy().into_owned()).find(|e| match e.rsplit_once('-') {
            // Cargo gives every library an ending of its own, and the metadata names it.
            Some((_, end)) => crate::meta::names(new, end) && !crate::meta::names(&before, end),
            None => true,
        })
    }

    #[allow(clippy::type_complexity)]
    fn pin(&self, old: &State, around: Around, changed: &[String], stderr: &str, start: u128) -> Result<Pinned, (String, Around)> {
        let _t = state::timed("compare", &self.call.crate_name);
        macro_rules! no { ($($t:tt)*) => { return Err((format!($($t)*), around)) } }
        let Some(meta) = fs::read(self.call.output("rmeta")).ok().filter(|m| crate::meta::tested(m)) else { no!("this version of the tool was not tested with this compiler") };
        if self.kind == Kind::Lib && let Some(new) = self.first_use(&meta) { no!("{new} is used for the first time"); }
        let Some((files, env)) = call::dep_info(&self.call.dep_info()) else { no!("no dep-info") };
        if env != old.env { no!("another environment variable is read"); }
        if files.len() != old.inputs.len() || !files.iter().all(|f| old.inputs.contains_key(f)) { no!("other files are read"); }
        let mut now = old.clone();
        now.moved.clear();
        now.gone.clear();
        now.stderr = stderr.to_owned();
        let mut facts = old.interface.clone();
        let world = World::of(&self.call);
        for path in changed.iter().chain(&old.edited) {
            let Ok(text) = fs::read_to_string(path) else { no!("{path} cannot be read") };
            // The other files were read with the names of before.
            let names = interface::settled(interface::all_names(&text, &world).into_iter().chain(old.macros.iter().cloned()).collect());
            if interface::hides_a_known_one(&names.difference(&old.macros).cloned().collect()) { no!("{path} has another macro with a well-known name"); }
            facts.insert(path.clone(), interface::of(&text, &old.macros, self.call.edition >= 2021));
            let Some(id) = state::identify(Path::new(path), None) else { no!("{path} cannot be read") };
            if state::saved_since(Path::new(path), &id, start) { no!("{path} was saved while the compiler ran"); }
            now.inputs.insert(path.clone(), id);
            now.edited.insert(path.clone());
        }
        if now.macros_read.is_some() { look_beside(&mut now, start); }
        // Always compared with the source the metadata was made from, not with the last build.
        let known = std::cell::RefCell::new(BTreeMap::new());
        let is_type = |path: &str| *known.borrow_mut().entry(path.to_owned()).or_insert_with(|| self.is_type(path, &facts));
        let (was, is) = (interface::Shown::of(&old.interface, &is_type), interface::Shown::of(&facts, &is_type));
        let mut change = was.compare(&is, false);
        // The text finds more than there is. The compiler knows what it put into the metadata.
        let macros: Vec<&str> = facts.values().flat_map(|f| &f.macros.names).map(String::as_str).collect();
        let by_text = change.hard.is_none();
        if !by_text && matches!(self.recorded(|o, b, a, i, n| crate::record::compare(o, b, a, i, n, &macros)), Some(Difference::None | Difference::Hidden)) { change = was.compare_recorded(&is, false); }
        if change.hard.is_none() {
            // It can name every private item and ask for its own line. When none of that is another one it wrote the same as before. The record
            // would not say so after a line more, nor when it came with the library from another folder: it has places in it.
            let could = interface::body_calls_moved(&old.interface, &facts) || interface::body_calls(old.interface.values().chain(facts.values())) && (!by_text || was.private_differs(&is));
            if could && self.recorded(crate::record::bodies_differ) != Some(false) { no!("what a macro wrote into a body may have changed"); }
        }
        if let Some(what) = change.hard { no!("the interface of {what} changed"); }
        now.moved = change.moved;
        if self.kind == Kind::Check {
            // `check` puts no bodies into the metadata, except those the compiler evaluates. What other crates can see of the rest are lines, in
            // their messages, and doc comments, in what `cargo doc` makes of them. New metadata has both.
            let docs = was.compare(&is, true).hard.is_some();
            let users = self.showing(now.edited.iter());
            // An error or a warning that comes up there later would name the lines of before, so the metadata of before cannot stay.
            if docs || !users.is_empty() || !now.moved.is_empty() {
                let what = if docs { "a doc comment changed" } else if users.is_empty() { "visible code moved" } else { "messages of others show this code" };
                if change.macros_moved { no!("{what}, and an exported macro stands elsewhere"); }
                return match self.renewed(old, users, BTreeMap::new(), what) { Ok(n) => Ok(Pinned::Renewed(n, around)), Err(why) => Err((why, around)) };
            }
        } else {
            let (mut users, mut follow) = (BTreeSet::new(), BTreeMap::new());
            if !now.moved.is_empty() || !change.bodies.is_empty() {
                // Without line tables a number from `line!()` leaves no trace that could be looked for.
                if !self.call.has_lines() { no!("visible code changed, and there is no debug information"); }
                let base = std::env::current_dir().unwrap_or_default();
                let moves = self.moves(was.moves(&is), now.moved.keys());
                for (name, mut s) in self.others() {
                    // It has not followed the last time yet, and holds older lines than the ones that are looked for here.
                    let waiting = self.root.join(&name).join(MUST);
                    let mut before = None;
                    if waiting.exists() {
                        before = read_follow(&waiting);
                        let Some(sources) = before.as_ref().and_then(|f| follow_all(f, &s.sources, &base)) else { users.insert(name); continue };
                        s.sources = sources;
                    }
                    let holds = |l: &interface::Lines| l.iter().any(|(file, lines)| uses(&s.sources, file, lines, &base));
                    if !s.traces || holds(&change.bodies) { users.insert(name); continue; }
                    if !holds(&now.moved) { continue; }
                    let library = s.outputs.iter().find(|(p, _)| p.ends_with(".rlib")).map(|(_, id)| (id.size, id.time));
                    let known = lines::follow(&s.sources, &|f| the_one(&moves, f, &base)).is_some();
                    let steps = before.map(|f| f.steps).unwrap_or_default();
                    if let Some(library) = library.filter(|_| known) { follow.insert(name, Follow { format: KNOWN, library, steps }); } else { users.insert(name); }
                }
                for f in follow.values_mut() { f.steps.push(Step { unit: self.call.unit(), from: [0; 16], to: [0; 16], files: moves.clone() }); }
            }
            let needed = !users.is_empty() || !follow.is_empty() || !change.bodies.is_empty() || self.must();
            // Lines that only moved do not need new metadata, but a crate compiled later should see the new ones.
            if needed || !now.moved.is_empty() && !change.macros_moved {
                let what = if change.bodies.is_empty() { "visible code moved" } else { "the body of a visible function changed" };
                if change.macros_moved { no!("{what}, and an exported macro stands elsewhere"); }
                match self.renewed(old, users, follow, what) {
                    Ok(n) => return Ok(Pinned::Renewed(n, around)),
                    // On Linux the program is compiled by rustc whatever happens, and it would read the old lines from the metadata of before.
                    Err(why) if needed || self.call.elf => return Err((why, around)),
                    Err(_) => {}
                }
            }
        }
        if let Err(e) = self.refresh_hashes(&mut now) { no!("{e}"); }
        if self.kind == Kind::Lib {
            let (rlib, kept) = (self.call.output("rlib"), self.dir.join(format!("lib{}.rlib", self.call.stem())));
            let Ok(new) = fs::read(&rlib) else { no!("no library") };
            let Some(symbols) = objects::of_rlib(&new) else { no!("unknown object format") };
            let Some(promised) = state::read_u64(&self.dir.join("defined")) else { no!("no symbol list") };
            now.gone = promised.into_iter().filter(|s| symbols.defined.binary_search(s).is_err()).collect();
            now.sources = self.foreign(symbols.sources, &now.inputs);
            // The library as it was when the metadata was made. It still holds what the new one no longer does (see `linker::ghosts`).
            let first = self.dir.join("first.rlib");
            if !first.exists() && fs::hard_link(&kept, &first).or_else(|_| fs::copy(&kept, &first).map(|_| ())).is_err() { no!("the library cannot be kept"); }
            if !now.gone.is_empty() && self.root.join(OTHERS).exists() { no!("generic code went away, and a crate that is linked elsewhere may need it"); }
            if !now.gone.is_empty() && fs::read(&first).ok().and_then(|f| objects::only(&f, &now.gone, &now.gone)).is_none() { no!("generic code went away and cannot be kept"); }
            if state::write_u64(&self.dir.join("gone"), &now.gone).is_err() { no!("the symbol list cannot be written"); }
            // The kept file may be a hard link of a file in use: never write into it. The new one is still ours alone.
            if objects::take_metadata(&rlib, &kept).is_none() { no!("unknown library format"); }
            if state::place(&rlib, &kept).is_err() || state::write_u64(&self.dir.join("wanted"), &symbols.wanted).is_err() { no!("the library cannot be written"); }
        }
        self.cut("pin");
        let (rmeta, kept) = (self.call.output("rmeta"), self.dir.join(format!("lib{}.rmeta", self.call.stem())));
        if state::place(&kept, &rmeta).and_then(|()| state::touch(&rmeta)).is_err() { no!("the metadata cannot be written"); }
        for (path, id) in &mut now.outputs {
            let file = Path::new(path).file_name().unwrap_or_default();
            let _ = state::touch(&self.dir.join(file));
            let Some((size, time)) = state::stamp(&self.dir.join(file)) else { no!("a kept file is missing") };
            (id.size, id.time) = (size, time);
        }
        versions::stands_on(&self.dir, self.below(), true);
        versions::note(&self.dir, now.macros_read.as_deref().and_then(|m| versions::noted(&self.root, m, start)));
        if self.write_ids(&now).and_then(|()| self.keep_list()).and_then(|()| now.save(&self.dir)).is_err() { no!("the state cannot be written"); }
        Ok(Pinned::Kept(format!("{} moved, {} gone", now.moved.len(), now.gone.len()), now.moved.is_empty() && now.gone.is_empty()))
    }

    /// What the compiler says about the metadata it wrote now and the kept one.
    fn recorded<T>(&self, ask: impl Fn(&crate::record::Record, &[u8], &[u8], &Path, &str) -> Option<T>) -> Option<T> {
        let _t = state::timed("record", &self.call.crate_name);
        let kept = self.dir.join(format!("lib{}.rmeta", self.call.stem()));
        let (before, record, after) = (fs::read(kept).ok()?, fs::read(self.dir.join(crate::record::FILE)).ok()?, fs::read(self.call.output("rmeta")).ok()?);
        ask(&crate::record::Record::from_bytes(&record, &before)?, &before, &after, &self.call.incremental, &self.call.crate_name)
    }

    fn record_of(&self, meta: &[u8]) -> Option<crate::record::Record> { crate::record::of(&self.call.incremental, &self.call.crate_name, meta) }

    /// Is an imported path a type? Looks where the first word points: this crate, a crate of the project, or one from elsewhere.
    fn is_type(&self, path: &str, own: &BTreeMap<String, interface::Facts>) -> bool {
        let (Some((root, _)), Some(name)) = (path.split_once("::"), path.rsplit("::").next()) else { return false };
        if matches!(root, "crate" | "self" | "super") { return interface::defines_type(own.values(), name); }
        // A module of this crate can have the name of a dependency.
        let module = |f: &String| Path::new(f).file_stem().is_some_and(|s| s == root) || Path::new(f).parent().and_then(Path::file_name).is_some_and(|s| s == root);
        if own.keys().any(module) { return false; }
        let Some((_, file)) = self.call.extern_names.iter().zip(&self.call.externs).find(|(n, _)| *n == root) else { return false };
        let stem = file.file_stem().unwrap_or_default().to_string_lossy();
        let stem = stem.strip_prefix("lib").unwrap_or(&stem);
        if let Some(s) = State::load(&self.root.join(stem)) { return interface::defines_type(s.interface.values(), name); }
        // Cargo leaves the list of source files beside every library.
        let Some((files, _)) = call::dep_info(&file.with_file_name(format!("{stem}.d"))) else { return false };
        let texts: Vec<String> = files.iter().filter(|f| f.ends_with(".rs")).filter_map(|f| fs::read_to_string(f).ok()).collect();
        interface::text_defines_type(texts.iter().map(String::as_str), name)
    }

    /// The marker another crate leaves when this one contains code that changed there.
    fn must(&self) -> bool { self.dir.join(MUST).exists() }

    /// With the checksum of each file that has moved code, from the library that was just made. A file without one takes part in no table there,
    /// and then nobody can follow it.
    fn moves(&self, mut all: BTreeMap<String, Vec<(u32, u32, i32)>>, moved: std::collections::btree_map::Keys<'_, String, Vec<(u32, u32)>>) -> Vec<lines::Moved> {
        let sums = fs::read(self.call.output("rlib")).ok().and_then(|r| lines::sums(&r)).unwrap_or_default();
        let base = std::env::current_dir().unwrap_or_default();
        moved.map(|file| {
            let mut found = sums.iter().filter(|(f, _)| same_file(f, file, &base) != Some(false)).map(|(_, s)| s);
            let sum = found.next().cloned().filter(|s| found.all(|x| x == s));
            let pieces = all.remove(file).filter(|_| sum.is_some()).unwrap_or_else(|| vec![(0, u32::MAX, lines::BARRED)]);
            lines::Moved { file: base.join(file).to_string_lossy().into_owned(), pieces, sum: sum.unwrap_or_default() }
        }).collect()
    }

    /// Only lines of code from below are other ones: writes them into the kept library, as the compiler would. The error says why it has to
    /// do that itself. Nothing has changed then, or the state is marked as not whole.
    fn move_lines(&self, old: &mut State) -> Result<(), String> {
        let f = read_follow(&self.dir.join(MUST)).ok_or("it contains code that changed below")?;
        if self.kind != Kind::Lib || !self.call.lines_can_be_written() { return Err("this call makes lines that cannot be written".into()); }
        let (out, id) = old.outputs.iter_mut().find(|(p, _)| p.ends_with(".rlib")).ok_or("no kept library")?;
        let kept = self.dir.join(Path::new(out).file_name().unwrap_or_default());
        if f.library != (id.size, id.time) || state::stamp(&kept) != Some(f.library) { return Err("the lines are meant for another library".into()); }
        let mut at: BTreeMap<&str, [u8; 16]> = BTreeMap::new();
        for s in &f.steps {
            if at.get(s.unit.as_str()).or(old.hashes.get(&s.unit)).is_some_and(|h| *h != s.from) { return Err(format!("the lines are for another version of {}", s.unit)); }
            at.insert(&s.unit, s.to);
        }
        if let Some((u, _)) = at.iter().find(|(u, h)| self.hash_of(u) != Some(**h)) { return Err(format!("{u} is another one by now")); }
        let base = std::env::current_dir().map_err(|e| e.to_string())?;
        // A message about code below shows a place there.
        if f.steps.iter().flat_map(|s| &s.files).any(|m| shows(&old.stderr, &m.file, &base)) { return Err("a message shows a place below".into()); }
        if !old.gone.is_empty() { return Err("the linker needs an earlier library".into()); }
        let mut library = fs::read(&kept).map_err(|e| e.to_string())?;
        let mut sources = old.sources.clone();
        for s in &f.steps {
            let find = |f: &str| the_one(&s.files, f, &base);
            let new = lines::follow(&sources, &find).ok_or("a line below cannot be followed")?;
            let names: Vec<&str> = s.files.iter().filter_map(|m| Path::new(&m.file).file_name()?.to_str()).collect();
            lines::write(&mut library, &names, &sources, &find).ok_or("its machine code has lines in a form that is not known")?;
            sources = new;
        }
        self.cut("lines");
        // The next `State::save` takes the mark away.
        fs::write(self.dir.join(state::CHANGING), b"").and_then(|()| state::write_atomic(&kept, &library)).map_err(|e| e.to_string())?;
        // It is the library of before once more: what it lacks is nothing.
        let _ = fs::remove_file(self.dir.join("first.rlib"));
        self.cut("lines-placed");
        (id.size, id.time) = state::stamp(&kept).ok_or("no kept library")?;
        old.sources = sources;
        versions::stands_on(&self.dir, self.below(), true);
        Ok(())
    }

    /// Same source, but it contains code of another crate that changed: compile it, for its own dependents it stays the same.
    fn renew(&mut self, old: State, around: Around) -> i32 {
        self.note = "compiled, it contains code that changed below".into();
        if self.kind == Kind::Linked { return self.fresh(Some(around)); }
        let mut moved = old.clone();
        match self.move_lines(&mut moved).and_then(|()| self.reuse(moved)) {
            Ok(()) => {
                self.cut("lines-kept");
                if fs::remove_file(self.dir.join(MUST)).is_err() { self.forget(); }
                self.note = "kept, with other lines from below".into();
                return 0;
            }
            Err(why) => self.note = format!("compiled, {why}"),
        }
        let start = now();
        let (code, stderr, held) = self.compile(Some(&|| false), false);
        if code != 0 { eprint!("{held}"); self.note.push_str(", with errors"); return code; }
        match self.renewed(&old, BTreeSet::new(), BTreeMap::new(), "") {
            Ok(_) => match self.remember(around, stderr, start, Some(&old)) { Ok(()) => {} Err(e) => { self.note.push_str(&format!("; not remembered: {e}")); self.forget(); } },
            Err(why) => { self.note.push_str(&format!("; {why}")); if self.remember(around, stderr, start, None).is_err() { self.forget(); } }
        }
        eprint!("{held}");
        code
    }

    /// The new metadata goes out, and only the crates in `users` have to be compiled again; they get a marker. All others can
    /// stay as they are if the numbers of the definitions are the same: then only the crate's hash in their metadata has to
    /// follow. See `docs/why-it-is-correct.md`.
    fn renewed(&self, old: &State, mut users: BTreeSet<String>, mut follow: BTreeMap<String, Follow>, what: &str) -> Result<String, String> {
        if self.kind == Kind::Lib && !self.call.unoptimised() { return Err(format!("{what} in an optimised build")); }
        let kept = self.dir.join(format!("lib{}.rmeta", self.call.stem()));
        let (Ok(before), Ok(after)) = (fs::read(&kept), fs::read(self.call.output("rmeta"))) else { return Err("no metadata".into()) };
        if !crate::meta::same_definitions(&before, &after) { return Err(format!("{what}, with other definitions in it")); }
        // Metadata of others points into exported macros by the number of the file.
        if old.interface.values().any(|f| f.macros.nested) { return Err(format!("{what}, and a macro here makes exported macros")); }
        let files: Vec<&str> = old.interface.keys().map(String::as_str).collect();
        if old.interface.values().any(|f| !f.macros.places.is_empty()) && crate::meta::order(&before, &files) != crate::meta::order(&after, &files) { return Err(format!("{what}, and the files got other numbers")); }
        if self.kind == Kind::Check { self.mark(&users)?; return Ok(format!("{what}, {} crates show it", users.len())); }
        let promised = state::read_u64(&self.dir.join("defined")).ok_or("no symbol list")?;
        let symbols = fs::read(self.call.output("rlib")).ok().and_then(|r| objects::of_rlib(&r)).ok_or("unknown object format")?;
        let gone: Vec<u64> = promised.into_iter().filter(|s| symbols.defined.binary_search(s).is_err()).collect();
        for (name, s) in self.others() {
            // Who links against code that is no longer made here, and who lends such code from an older library of its own.
            let wants = !gone.is_empty() && state::read_u64(&self.root.join(&name).join("wanted")).unwrap_or_default().iter().any(|w| gone.binary_search(w).is_ok());
            if wants || !s.gone.is_empty() { users.insert(name); }
        }
        let (Some(from), Some(to)) = (crate::meta::hash(&before), crate::meta::hash(&after)) else { return Err("no hash".into()) };
        follow.retain(|u, _| !users.contains(u));
        for u in &users { fs::write(self.root.join(u).join(MUST), b"").map_err(|e| e.to_string())?; }
        for (u, f) in &mut follow {
            if let Some(s) = f.steps.last_mut() { (s.from, s.to) = (from, to); }
            serde_json::to_vec(f).map_err(std::io::Error::other).and_then(|t| state::write_atomic(&self.root.join(u).join(MUST), &t)).map_err(|e| e.to_string())?;
        }
        Ok(format!("{what}, {} crates use it{}", users.len(), if follow.is_empty() { String::new() } else { format!(", {} more get the new lines", follow.len()) }))
    }

    fn mark(&self, users: &BTreeSet<String>) -> Result<(), String> {
        for u in users { fs::write(self.root.join(u).join(MUST), b"").map_err(|e| e.to_string())?; }
        Ok(())
    }

    /// Crates above whose messages of last time show something of these files. A crate that is kept says the same again.
    fn showing<'a>(&self, files: impl Iterator<Item = &'a String> + Clone) -> BTreeSet<String> {
        versions::above(&self.root, &self.dir.to_string_lossy()).into_iter()
            .filter(|u| State::load(u).is_some_and(|s| files.clone().any(|f| mentions(&s.stderr, f))))
            .filter_map(|u| Some(u.file_name()?.to_string_lossy().into_owned())).collect()
    }

    /// Writes the present hashes of the crates below into the kept metadata, and gives it another hash of its own, as rustc does. For its
    /// state rustc takes the hash of a library as the hash of all that the library says. But some of it is read in the crates below: the
    /// places of what comes from them. With the old hash the crates above would take answers for unchanged that are not, and rustc, which
    /// checks some of them, would stop.
    fn refresh_hashes(&self, s: &mut State) -> Result<(), String> {
        if self.kind == Kind::Linked { return Ok(()); }
        let mut changes = Vec::new();
        let before = s.hashes.clone();
        for (unit, known) in &mut s.hashes {
            let now = self.hash_of(unit).ok_or_else(|| format!("no metadata of {unit}"))?;
            if now != *known { changes.push((std::mem::replace(known, now), now)); }
        }
        if changes.is_empty() { return Ok(()); }
        let own = versions::hash_in(&self.dir).ok_or("no kept metadata")?;
        let (first, on) = s.made.take().unwrap_or((own, before));
        // The same crate on the same ones below has the same hash, in every folder. With all as it was it has the first one again.
        let new = if on == s.hashes { first } else {
            let mut h = blake3::Hasher::new_derive_key("ravust: hash of kept metadata, 25 December 2026");
            h.update(&first);
            for (unit, hash) in &s.hashes { h.update(&(unit.len() as u64).to_le_bytes()).update(unit.as_bytes()).update(hash); }
            let mut new = [0; 16];
            h.finalize_xof().fill(&mut new);
            s.made = Some((first, on));
            new
        };
        if new != own { changes.push((own, new)); }
        // The next `State::save` takes the mark away.
        fs::write(self.dir.join(state::CHANGING), b"").map_err(|e| e.to_string())?;
        for ext in if self.kind == Kind::Check { &["rmeta"][..] } else { &["rmeta", "rlib"] } {
            let file = self.dir.join(format!("lib{}.{ext}", self.call.stem()));
            // Cargo gives what `check` made another time, so there the content has to tell whether this is still our file.
            if self.kind == Kind::Check && !s.outputs.iter().any(|(p, id)| p.ends_with(ext) && state::hash_file(&file).as_deref() == Some(id.hash.as_str())) { return Err(format!("{} was changed", file.display())); }
            // Ours: the kept file, the one where cargo wants it, and the library of before while it is still the same one.
            let first = *ext == "rlib" && state::stamp(&self.dir.join("first.rlib")).is_some_and(|s| state::stamp(&file) == Some(s));
            let out = state::stamp(&self.call.output(ext)).is_some_and(|s| state::stamp(&file) == Some(s));
            let names = 1 + u32::from(first) + u32::from(out);
            objects::change_hashes(&file, &changes, names).map_err(|e| format!("{}: {e}", file.display()))?;
            for (path, id) in &mut s.outputs { if path.ends_with(ext) {
                (id.size, id.time) = state::stamp(&file).ok_or("no kept file")?;
                if self.kind == Kind::Check { id.hash = state::hash_file(&file).ok_or("no kept file")?; }
            } }
        }
        // What the compiler said about this metadata belongs to it by its hash.
        let record = self.dir.join(crate::record::FILE);
        if let Some(r) = fs::read(&record).ok().and_then(|r| crate::record::Record::with_hash(r, &new)) { state::write_atomic(&record, &r).map_err(|e| e.to_string())?; }
        self.cut("refresh");
        Ok(())
    }

    /// Hash of a managed library, from the very file its dependents read. The copy in our folder can still be the one before:
    /// a small crate is finished before the machine code of the ones below.
    fn hash_of(&self, unit: &str) -> Option<[u8; 16]> { versions::hash_of(&self.root.join(unit)) }

    /// Drops the crate's own files and the ones no edit reaches (standard library, crates.io).
    fn foreign(&self, mut s: objects::Sources, own: &BTreeMap<String, FileId>) -> objects::Sources {
        let base = std::env::current_dir().unwrap_or_default();
        let own: BTreeSet<String> = own.keys().map(|k| plain_path(&base.join(k).to_string_lossy())).collect();
        s.retain(|f, _| !f.starts_with("/rustc/") && !f.contains("/.cargo/registry/") && !f.contains("/lib/rustlib/src/") && !own.contains(&plain_path(&base.join(f).to_string_lossy())));
        s
    }

    /// States of all other crates of this profile.
    fn others(&self) -> Vec<(String, State)> {
        let Ok(list) = fs::read_dir(&self.root) else { return Vec::new() };
        list.filter_map(Result::ok).map(|e| e.path()).filter(|p| *p != self.dir).filter_map(|p| Some((p.file_name()?.to_string_lossy().into_owned(), State::load(&p)?))).collect()
    }

    /// This crate is new in this folder, and another checkout has compiled another version of it. That library goes into place as if it had
    /// been made here, and the source of now is an edit of it: dependents may stay, and those the store has. Returns the files that differ.
    fn from_elsewhere(&self, around: &Around) -> Option<(State, Vec<String>)> {
        if self.kind != Kind::Lib { return None; }
        let (known, foreign) = crate::cold::near(self.rustc, self.raw)?;
        let mut known: Known = serde_json::from_slice(&known).ok().filter(|k: &Known| k.format == KNOWN)?;
        // Notes everything but the source, which is another one.
        self.remember(around.clone(), String::new(), now(), None).ok()?;
        self.cut("elsewhere");
        // Until the end of this function the notes say that the library was made from the source of now.
        let Some(mut s) = State::load(&self.dir) else { self.forget(); return None };
        if !s.inputs.keys().eq(known.inputs.keys()) { self.forget(); return None; }
        let mut changed = Vec::new();
        for (path, id) in &mut s.inputs { if let Some(h) = known.inputs.get(path).filter(|h| **h != id.hash) { changed.push(path.clone()); *id = FileId { hash: h.clone(), ..FileId::default() }; } }
        // The same source gives another crate where it asks for its folder. So the source of there is taken with another text in that place, and
        // the comparison says who can see it.
        if foreign {
            let mut asked = 0;
            for path in s.inputs.keys().filter(|p| p.ends_with(".rs")) {
                let Some(there) = fs::read_to_string(path).ok().and_then(|t| Some((interface::elsewhere(&t)?, t))) else { self.forget(); return None };
                if there.0 == there.1 { continue; }
                // How this file was over there is not known when it was edited, too.
                if changed.contains(path) { self.forget(); return None; }
                known.interface.insert(path.clone(), interface::of(&there.0, &known.macros, self.call.edition >= 2021));
                changed.push(path.clone());
                asked += 1;
            }
            if asked == 0 { self.forget(); return None; }
        }
        if changed.is_empty() || !changed.iter().all(|c| known.interface.contains_key(c)) { self.forget(); return None; }
        (s.interface, s.macros, s.edited) = (known.interface, known.macros, known.edited);
        if s.save(&self.dir).is_err() { self.forget(); return None; }
        Some((s, changed))
    }

    /// Lays beside a new entry of the store what [`Self::from_elsewhere`] needs.
    fn describe(&self, entry: Option<PathBuf>) {
        if let Some(entry) = entry && let Some(text) = facts(&self.dir) { crate::cold::note(&entry, &text, symbols(&self.dir).as_deref(), fs::read(self.dir.join(crate::record::FILE)).ok().as_deref()); }
    }

    /// Runs rustc. `hold` keeps back the message that lets cargo start the dependents early, unless it says that nobody has to wait.
    /// `plain`: rustc leaves no notes for the next compile.
    fn compile(&self, hold: Option<&dyn Fn() -> bool>, plain: bool) -> (i32, String, String) {
        let _t = state::timed("rustc", &self.call.crate_name);
        let mut c = Command::new(self.rustc);
        let args = if plain { crate::call::without_notes(&self.call.args) } else { Vec::new() };
        // Long command lines come in a file, and go on in one.
        let file = self.dir.join("args");
        if !plain { c.args(self.raw); }
        else if args.iter().map(|a| a.len() + 3).sum::<usize>() > 30_000 && fs::write(&file, args.join("\n")).is_ok() { c.arg(format!("@{}", file.display())); } else { c.args(&args); }
        c.stderr(Stdio::piped());
        if self.kind == Kind::Linked && !self.plain {
            let (dir, linker) = (&self.dir, self.call.linker.as_deref());
            if self.rest { linker::prepare_resting(&mut c, dir, linker); } else { linker::prepare(&mut c, dir, linker); }
        }
        let mut child = match c.spawn() { Ok(c) => c, Err(e) => { eprintln!("{NAME}: cannot start the compiler: {e}"); return (101, String::new(), String::new()) } };
        let (mut all, mut held) = (String::new(), String::new());
        if let Some(err) = child.stderr.take() {
            let mut err = BufReader::new(err);
            let mut line = Vec::new();
            while err.read_until(b'\n', &mut line).is_ok_and(|n| n > 0) {
                let text = String::from_utf8_lossy(&line);
                if hold.is_none() { heard(&text); }
                if let Some(may_go) = hold && text.contains("\"artifact\"") && text.contains(".rmeta") && !may_go() { held.push_str(&text); }
                else { eprint!("{text}"); }
                all.push_str(&text);
                line.clear();
            }
        }
        let code = status(child.wait());
        state::used("rustc itself", &self.call.crate_name, &child);
        if code == 0 && self.kind == Kind::Lib && self.call.msvc { let _ = objects::stamp_file(&self.call.output("rlib"), true); }
        if code != 0 { start_over(&self.root, &all); }
        (code, all, held)
    }

    /// From here on nobody may trust what is remembered about this crate.
    fn forget(&self) {
        for f in ["state.json", "ids", "first.rlib", "gone", crate::record::FILE] { let _ = fs::remove_file(self.dir.join(f)); }
    }

    fn fresh(&mut self, around: Option<Around>) -> i32 {
        // What is remembered stays valid until this succeeds, so a build with an error in between costs nothing later.
        // The folder also tells dependents that start early that this crate is managed.
        let _ = fs::create_dir_all(&self.dir);
        let start = now();
        // Another folder, or this one before a branch switch, may have made the same library (`cold.rs`).
        let macros = self.kind == Kind::Linked && self.call.crate_types == ["proc-macro"];
        let set_up = |c: &mut Command| if macros { linker::prepare(c, &self.dir, self.call.linker.as_deref()); };
        let edited = State::load(&self.dir).is_some() || crate::rest::Notes::known(&self.dir);
        let plain = self.without_notes(edited);
        // An edited program is not worth a place there. One whose macro looks again is: the store has the same source with the old answer.
        let program = self.kind == Kind::Linked && !macros && (!edited || self.once);
        let make = || {
            let mut note = None;
            let made = if self.kind != Kind::Linked || macros { crate::cold::taken_or_made(self.rustc, self.raw, &set_up, Some((&self.dir, edited)), plain) }
                else if program && let Some(said) = crate::cold::take_program(self.rustc, self.raw, &self.dir) { note = Some("linked from kept objects".to_owned()); Some((0, said, None)) } else { None };
            // The note says so far why the crate has to be made; somebody else may have done that.
            if made.is_some() && let Some(taken) = crate::cold::last().filter(|l| l.starts_with("taken")) { note = Some(taken); }
            if made.is_none() && let Some(alone) = crate::cold::alone() { note = Some(format!("compiled, {alone}")); }
            (made.is_some(), note, made.unwrap_or_else(|| { let (code, said, _) = self.compile(None, plain); (code, said, None) }))
        };
        let ((is_made, note, (code, stderr, entry)), read) = match &around { Some(a) => self.beside(&a.call, start, make), None => (make(), None) };
        self.read.replace(read);
        if let Some(n) = note { self.note = n; }
        let program = program && !is_made;
        if code != 0 { self.note.push_str(", with errors"); }
        if code == 0 && self.kind == Kind::Linked { linker::expect_since(&self.dir, start); }
        if code == 0 && program { crate::cold::keep_program(self.rustc, self.raw, &self.dir, &stderr, start, true); }
        if code == 0 && around.is_none() { self.forget(); }
        if code == 0 { self.cut("made"); }
        let is_program = self.is_program() && !self.call.test && !self.call.crate_name.starts_with("build_script_");
        let is_taken = code == 0 && !edited && (self.kind == Kind::Lib && self.note.starts_with("taken") || is_program && self.note.starts_with("linked from"));
        if code == 0 && let Some(around) = around && let Err(e) = self.remember(around, stderr, start, None) {
            self.note.push_str(&format!("; not remembered: {e}"));
            self.forget();
        } else if code == 0 && self.kind == Kind::Lib { self.describe(entry); }
        if is_taken || code == 0 && plain { crate::ahead::taken(self.rustc, self.raw, &self.call, &self.dir, false); }
        code
    }

    /// Compiles, and reads the source meanwhile, from the moment the compiler says which files it is made of. For a crate that is linked at the
    /// end of a build cargo waits until this process ends, and reading takes a tenth of a second and more.
    fn beside<R>(&self, call: &str, start: u128, make: impl FnOnce() -> R) -> (R, Option<Read>) {
        let (tell, told) = std::sync::mpsc::channel();
        let Ok(()) = WAITS.lock().map(|mut w| *w = Some(tell)) else { return (make(), None) };
        let (own, kind, dir, root) = (&self.call, self.kind, &self.dir, &self.root);
        std::thread::scope(|s| {
            let read = s.spawn(move || {
                told.recv().ok()?;
                let _t = state::timed("source beside", &own.crate_name);
                let mut read = read_source(call::dep_info(&own.dep_info())?.0, State::load(dir).as_ref(), own, kind, call, start).ok()?;
                // All macros have run before the compiler tells which files it has read, so what is written from here on they have not seen.
                if crate::beside::reaches_macros(own.externs.iter().map(PathBuf::as_path), []) {
                    let (named, seen) = beside_of(read.inputs.keys(), start);
                    let noted = versions::noted(root, &seen, start);
                    read.beside = Some((named, seen, noted));
                }
                Some(read)
            });
            let made = make();
            // Nothing was compiled, so nobody will tell.
            if let Ok(mut w) = WAITS.lock() { *w = None; }
            (made, read.join().ok().flatten())
        })
    }

    /// `same_for_others`: dependents must not see that this is a new version.
    fn remember(&self, around: Around, stderr: String, start: u128, same_for_others: Option<&State>) -> std::io::Result<()> {
        let _t = state::timed("remember", &self.call.crate_name);
        fs::create_dir_all(&self.dir)?;
        let before = State::load(&self.dir);
        self.forget();
        let missing = |what: &str| std::io::Error::other(what.to_owned());
        let (files, env) = call::dep_info(&self.call.dep_info()).ok_or_else(|| missing("dep-info"))?;
        let mut s = State { crate_name: self.call.crate_name.clone(), call: around.call, externs: around.externs, generated: around.generated, env, stderr, ..State::default() };
        let part = state::timed("remember: source", &self.call.crate_name);
        // The files have to be the ones that were read then, and nothing may have happened to them since the compiler began.
        let read = match self.read.take().filter(|r| r.start == start && files.len() == r.inputs.len() && files.iter().all(|f| r.inputs.get(f).is_some_and(|id| state::stamp(Path::new(f)) == Some((id.size, id.time)) && !state::saved_since(Path::new(f), id, start)))) {
            Some(r) => r,
            None => read_source(files, before.as_ref(), &self.call, self.kind, &s.call, start)?,
        };
        (s.inputs, s.macros, s.interface) = (read.inputs, read.macros, read.interface);
        let beside = read.beside;
        drop(part);
        let part = state::timed("remember: objects", &self.call.crate_name);
        let told = if self.kind == Kind::Lib { crate::cold::symbols_of(&self.call.output("rlib")) } else { None };
        if self.kind == Kind::Linked {
            let made = linker::recorded(&self.dir).ok_or_else(|| missing("link record"))?;
            s.sources = self.foreign(made.sources, &s.inputs);
            state::write_u64(&self.dir.join("wanted"), &made.wanted)?;
            for p in made.outputs {
                let (size, time) = state::stamp(&p).ok_or_else(|| missing("output"))?;
                s.outputs.insert(p.to_string_lossy().into_owned(), FileId { size, time, hash: format!("{size}:{time}") });
            }
        } else {
            for ext in ["rmeta", "rlib"] {
                let out = self.call.output(ext);
                if ext == "rlib" && self.kind == Kind::Check { continue; }
                let kept = self.dir.join(out.file_name().unwrap_or_default());
                // What the store gave can be a second name of its file.
                if ext == "rlib" && self.call.msvc && told.is_none() { objects::stamp_file(&out, false)?; }
                state::place(&out, &kept)?;
                let (size, time) = state::stamp(&kept).ok_or_else(|| missing("output"))?;
                // Two builds of one crate with the same metadata are the same for its dependents.
                let hash = if ext == "rmeta" { state::hash_file(&kept).ok_or_else(|| missing("output"))? } else { String::new() };
                if ext == "rmeta" { s.id = hash.clone(); }
                s.outputs.insert(out.to_string_lossy().into_owned(), FileId { size, time, hash });
            }
        }
        if self.kind != Kind::Linked {
            let kept = |ext: &str| self.dir.join(format!("lib{}.{ext}", self.call.stem()));
            let meta = fs::read(kept("rmeta"))?;
            // Both take long for a big crate, and the last link of a build may wait for this one.
            let library = if self.kind == Kind::Lib && told.is_none() { Some(objects::library(&kept("rlib"))?) } else { None };
            let (found, record) = std::thread::scope(|t| {
                let found = library.as_ref().map(|l| t.spawn(|| objects::of_rlib(l)));
                let record = self.keep_record(&meta);
                (found.and_then(|f| f.join().ok().flatten()), record)
            });
            record?;
            if self.kind == Kind::Lib {
                let symbols = match told {
                    Some(s) => s,
                    None => { let mut found = found.ok_or_else(|| missing("object format"))?; found.sources = self.foreign(found.sources, &s.inputs); found }
                };
                state::write_u64(&self.dir.join("defined"), &symbols.defined)?;
                state::write_u64(&self.dir.join("wanted"), &symbols.wanted)?;
                s.sources = symbols.sources;
            }
            for unit in fs::read_dir(&self.root)?.filter_map(Result::ok).map(|e| e.file_name().to_string_lossy().into_owned()).filter(|u| *u != self.call.unit()) {
                if let Some(h) = self.hash_of(&unit) && crate::meta::mentions(&meta, &h) { s.hashes.insert(unit, h); }
            }
        }
        drop(part);
        let part = state::timed("remember: macros", &self.call.crate_name);
        // With other names for the files in it nobody finds a line again.
        s.traces = self.kind == Kind::Check || self.call.has_lines() && self.call.unoptimised() && !self.call.args.iter().any(|a| a.contains("remap-path-prefix"));
        let mut noted = None;
        if let Some((named, seen, known)) = beside { (s.named, s.macros_read, noted) = (named, Some(seen), Some(known)); }
        else if crate::beside::reaches_macros(self.call.externs.iter().map(PathBuf::as_path), []) { look_beside(&mut s, start); }
        if let Some(old) = same_for_others { s.id.clone_from(&old.id); }
        drop(part);
        let part = state::timed("remember: below", &self.call.crate_name);
        versions::stands_on(&self.dir, self.below(), true);
        drop(part);
        let part = state::timed("remember: read", &self.call.crate_name);
        versions::note(&self.dir, noted.unwrap_or_else(|| s.macros_read.as_deref().and_then(|m| versions::noted(&self.root, m, start))));
        drop(part);
        let _part = state::timed("remember: notes", &self.call.crate_name);
        if self.is_program() { crate::rest::note_branch(&self.dir); } else if self.kind == Kind::Linked { linker::note_contents(&self.dir); }
        self.write_ids(&s)?;
        self.keep_list()?;
        s.save(&self.dir)?;
        // Only now: a build that was interrupted has to do this again.
        match fs::remove_file(self.dir.join(MUST)) { Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e), _ => Ok(()) }
    }

    /// rustc deletes its record with the next compile, and the next edit is compared with the metadata of now.
    fn keep_record(&self, meta: &[u8]) -> std::io::Result<()> {
        let _t = state::timed("remember: record", &self.call.crate_name);
        // What the store gave was compiled elsewhere, and its record came with it. That one serves once.
        let beside = crate::record::beside(&self.call.output("rmeta"));
        let given = fs::read(&beside).ok().filter(|r| crate::record::Record::from_bytes(r, meta).is_some());
        if given.is_some() { fs::remove_file(&beside)?; }
        given.or_else(|| Some(self.record_of(meta)?.to_bytes())).map_or(Ok(()), |r| state::write_atomic(&self.dir.join(crate::record::FILE), &r))
    }

    /// Cargo reads the list of source files after every call that succeeds. rustc writes it before it looks for errors, so after a compile
    /// that failed another list lies there. This one belongs to the state.
    fn keep_list(&self) -> std::io::Result<()> { state::write_atomic(&self.dir.join(versions::LIST), &fs::read(self.call.dep_info())?) }

    fn lay_list(&self) -> Result<(), String> {
        let (kept, file) = (self.dir.join(versions::LIST), self.call.dep_info());
        let list = fs::read(&kept).map_err(|_| format!("{} is gone", kept.display()))?;
        if fs::read(&file).is_ok_and(|l| l == list) { return Ok(()); }
        state::write_atomic(&file, &list).map_err(|e| format!("{}: {e}", file.display()))
    }

    /// `ids` lets a dependent identify the outputs without reading them: name, size, time, identity.
    fn write_ids(&self, s: &State) -> std::io::Result<()> {
        let mut text = String::new();
        for (path, f) in &s.outputs {
            let name = Path::new(path).file_name().unwrap_or_default().to_string_lossy().into_owned();
            let id = if s.id.is_empty() { &f.hash } else { &s.id };
            text.push_str(&format!("{}\t{}\t{}\t{}\n", name, f.size, f.time, id));
            if self.kind == Kind::Check { text.push_str(&format!("{name}\t{BY_CONTENT}\t{}\t{id}\n", f.hash)); }
        }
        state::write_atomic(&self.dir.join("ids"), text.as_bytes())
    }
}

/// Stands in `ids` in the place of the size: the next field is a hash of the content. Cargo changes the time of what `check` made.
const BY_CONTENT: &str = "content";

/// Do these [`facts`] speak of a library made from sources with these hashes?
pub fn is_about<'a>(facts: &[u8], sources: impl IntoIterator<Item = &'a str>) -> bool {
    let sources: BTreeSet<&str> = sources.into_iter().collect();
    serde_json::from_slice::<Known>(facts).is_ok_and(|k| k.inputs.values().all(|h| sources.contains(h.as_str())))
}

/// `before`: what is known of the last version. An error when a file was saved after the compiler began at `start`.
fn read_source(files: Vec<String>, before: Option<&State>, own: &Call, kind: Kind, call: &str, start: u128) -> std::io::Result<Read> {
    let missing = |what: &str| std::io::Error::other(what.to_owned());
    let mut r = Read { start, inputs: BTreeMap::new(), macros: BTreeSet::new(), interface: BTreeMap::new(), beside: None };
    let world = World::of(own);
    let looked = state::for_each(&files, |f| {
        let id = state::identify(Path::new(f), before.and_then(|b| b.inputs.get(f))).ok_or_else(|| missing(f))?;
        // rustc may have read the text before that. Nobody knows, so nothing is remembered.
        if state::saved_since(Path::new(f), &id, start) { return Err(missing(&format!("{f} was saved while the compiler ran"))); }
        let text = if kind != Kind::Linked && f.ends_with(".rs") { fs::read_to_string(f).ok() } else { None };
        Ok((id, text.map(|t| (interface::all_names(&t, &world), t))))
    });
    let mut texts = Vec::new();
    for (f, l) in files.into_iter().zip(looked) {
        let (id, text) = l?;
        if let Some((mut names, t)) = text { r.macros.append(&mut names); texts.push((f.clone(), t)); }
        r.inputs.insert(f, id);
    }
    r.macros = interface::settled(std::mem::take(&mut r.macros));
    // Reading the source takes longer than everything else here, and most files are the ones of last time.
    let before = before.filter(|b| b.macros == r.macros && b.call == call);
    let facts = state::for_each(&texts, |(f, t)| {
        let known = before.filter(|b| !b.edited.contains(f) && b.inputs.get(f).map(|i| &i.hash) == r.inputs.get(f).map(|i| &i.hash)).and_then(|b| b.interface.get(f)).cloned();
        known.unwrap_or_else(|| interface::of(t, &r.macros, own.edition >= 2021))
    });
    r.interface = texts.into_iter().map(|t| t.0).zip(facts).collect();
    Ok(r)
}

/// Notes what a macro may have read besides the source.
fn look_beside(s: &mut State, start: u128) {
    let (named, seen) = beside_of(s.inputs.keys(), start);
    (s.named, s.macros_read) = (named, Some(seen));
}
fn beside_of<'a>(inputs: impl Iterator<Item = &'a String> + Clone, start: u128) -> (Vec<String>, String) {
    let named = crate::beside::named(inputs.clone().map(Path::new));
    let seen = crate::beside::here(inputs, &named, start).unwrap_or_else(|| "not known".into());
    (named, seen)
}

/// What a library with this state holds, for another checkout.
pub fn symbols(dir: &Path) -> Option<Vec<u8>> {
    objects::Symbols { defined: state::read_u64(&dir.join("defined"))?, wanted: state::read_u64(&dir.join("wanted"))?, sources: State::load(dir)?.sources }.to_bytes()
}

/// What another checkout has to know about the crate with this state.
pub fn facts(dir: &Path) -> Option<Vec<u8>> {
    let s = State::load(dir)?;
    serde_json::to_vec(&Known { format: KNOWN, inputs: s.inputs.into_iter().map(|(p, i)| (p, i.hash)).collect(), interface: s.interface, macros: s.macros, edited: s.edited }).ok()
}

fn now() -> u128 { state::begin() }

fn differs(old: &State, now: &Around) -> Option<String> {
    if old.call != now.call { return Some("another command line or environment".into()); }
    if old.generated != now.generated { return Some("generated files changed".into()); }
    if old.externs.len() != now.externs.len() { return Some("other dependencies".into()); }
    if let Some((a, _)) = old.externs.iter().zip(&now.externs).find(|(a, b)| a != b) {
        return Some(format!("dependency {} changed", Path::new(&a.0).file_stem().unwrap_or_default().to_string_lossy()));
    }
    let (name, _) = old.env.iter().find(|(k, v)| std::env::var(k).ok() != *v)?;
    Some(format!("environment variable {name} changed"))
}

/// The folder of a dependency that this tool manages.
pub fn unit_of(file: &Path) -> Option<PathBuf> {
    let stem = file.file_stem()?.to_string_lossy();
    let bare = stem.strip_prefix("lib").unwrap_or(&stem);
    let root = file.ancestors().skip(1).take(6).map(|up| up.join(crate::name::FOLDER)).find(|r| r.is_dir())?;
    [bare, &stem, &call::unit_in(bare, file.parent()?), &call::unit_in(&stem, file.parent()?)].iter().map(|d| root.join(d)).find(|d| d.is_dir())
}

/// Identity of a dependency: the one its own state gives, or size and time for crates this tool does not manage.
fn identity(file: &Path) -> Option<String> {
    let (size, time) = state::stamp(file)?;
    let name = file.file_name()?.to_string_lossy();
    let stem = Path::new(file).file_stem()?.to_string_lossy();
    for up in file.ancestors().skip(1).take(6) {
        let root = up.join(crate::name::FOLDER);
        if !root.is_dir() { continue; }
        let bare = stem.strip_prefix("lib").unwrap_or(&stem);
        let mut managed = false;
        let mut by_content = Vec::new();
        for dir in [bare, &stem, &call::unit_in(bare, file.parent()?), &call::unit_in(&stem, file.parent()?)] {
            managed |= root.join(dir).is_dir();
            let Ok(ids) = fs::read_to_string(root.join(dir).join("ids")) else { continue };
            for l in ids.lines() {
                let f: Vec<&str> = l.split('\t').collect();
                if let [n, s, t, id] = f[..] && n == name && s == size.to_string() && t == time.to_string() { return Some(id.to_owned()); }
                if let [n, BY_CONTENT, hash, id] = f[..] && n == name { by_content.push((hash.to_owned(), id.to_owned())); }
            }
        }
        // Cargo starts dependents as soon as the metadata exists, before the crate is finished and has written its `ids`.
        if managed && file.extension().is_some_and(|e| e == "rmeta") {
            let hash = state::hash_file(file)?;
            return Some(by_content.into_iter().find(|(h, _)| *h == hash).map_or(hash, |(_, id)| id));
        }
        break;
    }
    Some(format!("{size}:{time}"))
}

/// See [`Follow`].
const MUST: &str = "must";

fn read_follow(file: &Path) -> Option<Follow> { serde_json::from_slice(&fs::read(file).ok()?).ok().filter(|f: &Follow| f.format == KNOWN) }

/// The file among `moves` that object code means with `shown`.
fn the_one<'a>(moves: &'a [lines::Moved], shown: &str, base: &Path) -> Result<Option<&'a lines::Moved>, ()> {
    let mut one = None;
    for m in moves { match same_file(shown, &m.file, base) { Some(false) => {} Some(true) if one.is_none() => one = Some(m), _ => return Err(()) } }
    Ok(one)
}
fn follow_all(f: &Follow, sources: &objects::Sources, base: &Path) -> Option<objects::Sources> { f.steps.iter().try_fold(sources.clone(), |s, step| lines::follow(&s, &|f| the_one(&step.files, f, base))) }

/// Does a message name this file, whole or as it is called in the folder of the call?
fn shows(text: &str, file: &str, base: &Path) -> bool { mentions(text, file) || Path::new(file).strip_prefix(base).is_ok_and(|f| mentions(text, &f.to_string_lossy())) }

fn mentions(text: &str, file: &str) -> bool { text.contains(file) || text.contains(&file.replace('\\', "\\\\")) || text.contains(&file.replace('\\', "/")) }

/// Does object code name one of these lines of `file` (relative to `base` or absolute)?
fn uses(sources: &objects::Sources, file: &str, moved: &[(u32, u32)], base: &Path) -> bool {
    sources.iter().filter(|(s, _)| same_file(s, file, base) != Some(false)).any(|(_, lines)| lines.contains(&0) || moved.iter().any(|(a, b)| lines.range(a..=b).next().is_some()))
}

/// `shown` is a path as it stands in object code: absolute, or relative to the folder the compiler ran in. `None`: it lies outside of that
/// folder and ends alike, so it may be the same file under another name of the folder, or that of another checkout.
fn same_file(shown: &str, file: &str, base: &Path) -> Option<bool> {
    let full = |p: &str| plain_path(&base.join(p).to_string_lossy());
    let (this, one) = (full(shown), full(file));
    if this == one { return Some(true); }
    let inside = this.starts_with(&format!("{}/", plain_path(&base.to_string_lossy())));
    if !inside && Path::new(file).is_relative() && this.ends_with(&format!("/{}", plain_path(file))) { None } else { Some(false) }
}

pub fn plain_path(p: &str) -> String {
    let mut out: Vec<&str> = Vec::new();
    let p = crate::system::path(p);
    for part in p.split('/') { match part { "." | "" => {} ".." => { out.pop(); } x => out.push(x) } }
    out.join("/")
}
