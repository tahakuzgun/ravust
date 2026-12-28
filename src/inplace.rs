//! Linking in place. `link.exe` can patch the program it made last time (`/INCREMENTAL`), but rustc's calls never let it:
//! rustc asks for `/OPT:REF`, which excludes it, cargo deletes the program first, and every object file gets a new name.
//! Here the linker works on a program of its own in our folder, with objects under names that stay
//! (`slots`). A library keeps its name, and all objects have a time made from their content (`objects::stamps`). The result is
//! copied to where rustc wanted it. Whatever goes wrong, the ordinary link follows.

use crate::state;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsString;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};

/// Sections a Rust program has anyway. In place, the linker leaves gaps between the pieces of a section. That is harmless
/// for these, but a table that a crate collects in a section of its own (`linkme`) would have holes.
const ORDINARY: &[&str] = &[
    ".text", ".textbss", ".rdata", ".data", ".bss", ".pdata", ".xdata", ".idata", ".didat", ".edata", ".tls", ".CRT", ".00cfg", ".fptable", "_RDATA", ".rsrc", ".reloc",
    ".gfids", ".giats", ".gljmp", ".msvcjmc", ".gxfg", ".retplne", ".voltbl", ".debug",
];

/// What a link waits for that is prepared while nobody builds.
#[derive(Serialize, Deserialize)]
struct Waiting { program: String, args: Vec<String>, cwd: PathBuf, env: BTreeMap<String, String>, name: String, /** Size and time of every library. */ libraries: Vec<(String, (u64, u128))>, /** Nothing is laid down yet, and the arguments are those of the ordinary link. */ #[serde(default)] to_lay: bool }
const WAITING: &str = "waiting.json";

/// The program to patch and the linker's notes about it. To make them takes longer than an ordinary link, and only the links after that one are
/// faster. So nobody waits for it: an edit without them is linked as cargo does it, the objects are laid down beside that, and the process that
/// works when no build runs makes them ([`prepare_waiting`]).
struct Place { work: PathBuf, name: OsString, _alone: fs::File }

impl Place {
    /// `None`: this program is not linked in place, or somebody works there now.
    fn open(program: &str, args: &[String], dir: &Path) -> Option<(Self, PathBuf)> {
        let has = |w: &str| args.iter().any(|a| a.eq_ignore_ascii_case(w));
        // `NOICF` is what rustc passes for a build without optimisation.
        if !crate::linker::is_microsofts(program) || !has("/DEBUG") || !has("/OPT:REF,NOICF") || args.iter().any(|a| a.to_ascii_uppercase().starts_with("/INCREMENTAL")) || std::env::var_os(var!("NO_INPLACE")).is_some() { return None; }
        // A build script is small, and nobody edits one again and again. What the linker needs for the next time is larger than the script.
        if dir.file_name().is_some_and(|n| n.to_string_lossy().starts_with("build_script_")) { return None; }
        let work = dir.join("inplace");
        let out = args.iter().find_map(|a| a.strip_prefix("/OUT:")).map(PathBuf::from)?;
        let name = out.file_name()?.to_owned();
        // The first link is an ordinary one. It shows which sections the program has, and a program that is linked only once
        // takes no extra space.
        let before = dir.join(&name);
        if !before.is_file() || work.join("failed").exists() || !is_ordinary(&before) { return None; }
        fs::create_dir_all(&work).ok()?;
        let place = Self::enter(work, name)?;
        // A build that was cut off leaves a program that is changed by half, or a slot with a new object under the name of the one before. The
        // mark says so. It lies there before anything is touched, and nothing of what it speaks of is used again.
        if place.busy().exists() {
            // Somebody holds the files open. What is changed by half must not be patched once more, so the ordinary link follows.
            for d in ["own", "libraries"] { if fs::remove_dir_all(place.work.join(d)).is_err() && place.work.join(d).exists() { return None; } }
            if !place.forget() { return None; }
        }
        Some((place, out))
    }

    /// The folder has to be there: whoever deletes the target folder does not want to find it again.
    fn enter(work: PathBuf, name: OsString) -> Option<Self> {
        let alone = fs::File::options().create(true).write(true).truncate(false).open(work.join("alone")).ok()?;
        alone.try_lock().ok()?;
        Some(Self { work, name, _alone: alone })
    }

    fn program(&self) -> PathBuf { self.work.join(&self.name) }
    fn busy(&self) -> PathBuf { self.work.join("busy") }
    fn careful(&self) -> PathBuf { self.work.join("careful") }
    /// Is there something that a link can patch? Since the last one the program lies in cargo's folder.
    fn is_ready(&self) -> bool { (self.program().is_file() || self.work.join(MADE).is_file()) && self.program().with_extension("ilk").is_file() && !self.work.join(WAITING).exists() }
    fn forget(&self) -> bool {
        for e in ["exe", "ilk", "pdb", "dll"] { let _ = fs::remove_file(self.program().with_extension(e)); }
        for f in [self.program(), self.work.join(MADE)] { let _ = fs::remove_file(f); }
        !self.program().exists() && !self.work.join(MADE).exists() && !self.program().with_extension("ilk").exists()
    }
    /// It does not work for this program. Nobody tries again.
    fn give_up(&self) {
        let _ = self.forget();
        for d in ["own", "libraries"] { let _ = fs::remove_dir_all(self.work.join(d)); }
        for f in [WAITING, "shared", "careful"] { let _ = fs::remove_file(self.work.join(f)); }
        let _ = fs::write(self.work.join("failed"), b"");
    }

    /// Lays the objects down for the linker.
    fn lay(&self, args: &[String], dir: &Path, stop: impl FnOnce(bool, bool) -> bool) -> Option<Laid> {
        let _t = state::timed("slots", &dir.file_name().unwrap_or_default().to_string_lossy());
        let made = arguments(args, dir, &self.work, self.name.as_ref(), stop)?;
        if made.stopped { return Some(made); }
        // The linker sees a change of a library by its time. The libraries that target folders share all have the same one.
        let libraries: String = args.iter().filter(|a| a.ends_with(".rlib")).filter_map(|a| Some(format!("{a} {:?}\n", state::stamp(Path::new(a)).filter(|_| shared(a))?))).collect();
        let list = self.work.join("shared");
        if fs::read_to_string(&list).unwrap_or_default() != libraries { if !self.forget() { return None; } let _ = fs::write(&list, libraries); }
        Some(made)
    }

    /// By what the objects that have something for the start come into the program ([`crate::reach::word`]). `args`: those of rustc, `laid`: what the linker gets for them.
    fn word(&self, args: &[String], laid: &Laid, dir: &Path, cwd: Option<&Path>, env: &BTreeMap<String, String>) -> Option<String> {
        let cwd = cwd.map(Path::to_owned).or_else(|| std::env::current_dir().ok())?;
        crate::reach::word(args, dir, &self.work.join("leads"), &crate::once::natives(args, &cwd, env), &laid.order, &laid.apart)
    }
    /// The word of the link from nothing that everything after it was patched into.
    fn begun(&self) -> PathBuf { self.work.join("begun") }
}

struct Laid { args: Vec<String>, /** The project's objects as the linker gets them, and the libraries whose objects it gets one by one. */ order: Vec<String>, apart: Vec<String>, /** There is code the last link did not have. */ grown: bool, /** Nothing was laid down, because the program would not be patched. */ stopped: bool }

/// What came of a link in place.
#[derive(PartialEq, Debug)]
pub enum Done { /** The program is where rustc wants it. */ Yes, /** An ordinary link has to follow. */ No, /** That too, and [`prepare`] beside it. */ Later, /** That too. The linker could not do it here. */ Failed }

/// `run` starts the linker with the given arguments and returns its exit code.
/// Microsoft's linker keeps every object of a library that was ever in the program. When it could be another program than one from nothing ([`Place::word`]), it is made from nothing.
/// `now`: for tests, everything at once while the build waits. `short`: the ordinary link takes hardly longer than a crash of the linker.
#[allow(clippy::too_many_arguments)]
pub fn link(program: &str, args: &[String], dir: &Path, cwd: Option<&Path>, env: &BTreeMap<String, String>, now: bool, short: bool, run: impl Fn(&[String]) -> i32) -> Done {
    let Some((place, out)) = Place::open(program, args, dir) else { return Done::No };
    if !place.is_ready() && !now { return Done::Later; }
    // Another program lies there by now, that of another branch or one that was signed. To lay the objects down for it would be in vain.
    if !now && !place.program().is_file() && last(dir, &place.work, place.name.as_ref()).is_none() { return if place.forget() { Done::Later } else { Done::No }; }
    if fs::write(place.busy(), b"").is_err() { return Done::No; }
    let _ = fs::remove_file(place.work.join(WAITING));
    let careful = place.careful().exists() || short && !now;
    // Where the linker would start from nothing, that takes longer than an ordinary link. It is done in the quiet, and the objects are laid down for it beside
    // the ordinary one.
    let made = place.lay(args, dir, |grown, longer| !now && (grown && careful || longer));
    if made.as_ref().is_some_and(|m| m.stopped) { return if place.forget() && fs::remove_file(place.busy()).is_ok() { Done::Later } else { Done::No }; }
    // In some programs the linker crashes (`LNK1000`) when a function came that it did not have before. Such a program is not patched
    // whenever that happens, and the next edits are again. Nobody knows before whether it is such a program, and for a small one that is not worth a try.
    if made.as_ref().is_some_and(|m| m.grown) && careful && !place.forget() { return Done::No; }
    fetch(dir, &place.work, place.name.as_ref());
    let patched = place.program().is_file();
    if made.is_some() && !patched && !now { let _ = fs::remove_file(place.busy()); return Done::Later; }
    let mut is_another = false;
    let done = made.is_some_and(|laid| std::thread::scope(|s| {
        // Beside the linker, so that nobody waits for it.
        let word = s.spawn(|| place.word(args, &laid, dir, cwd, env));
        let a = &laid.args;
        let code = run(a);
        let word = word.join().ok().flatten();
        let is_same = word.is_some() && fs::read_to_string(place.begun()).ok() == word;
        if code == 0 && !(patched && is_same) {
            if patched { crate::cold::log(&format!("{}: linked from nothing: what runs at the start may not be the same as in the program that was patched", dir.file_name().unwrap_or_default().to_string_lossy())); }
            is_another = true;
            // For tests at once, otherwise in the quiet.
            let Some(word) = word.filter(|_| now) else { return false };
            is_another = !(!patched || place.forget() && run(a) == 0) || fs::write(place.begun(), word).is_err();
            return !is_another;
        }
        match code {
        0 => true,
        // It ended by an exception, which has nothing to do with the program. What it was working on is not used again.
        1000 | i32::MIN..0 if patched => {
            let clean = place.forget() && fs::write(place.careful(), b"").is_ok();
            if clean && !now { return false; }
            is_another = word.is_none_or(|w| fs::write(place.begun(), w).is_err());
            clean && !is_another && run(a) == 0
        }
        _ => false,
        }
    }));
    if is_another { return if place.forget() && fs::remove_file(place.busy()).is_ok() { if now { Done::No } else { Done::Later } } else { Done::No }; }
    // The program that was looked at above can be an older one (`rest.rs`), and this one may have got such a section since.
    if done && is_ordinary(&place.program()) && deliver(dir, &place.work, place.name.as_ref(), &out).is_some() { return if fs::remove_file(place.busy()).is_ok() { Done::Yes } else { Done::No }; }
    if !done && patched && !now && place.careful().exists() && !place.program().exists() { return if fs::remove_file(place.busy()).is_ok() { Done::Later } else { Done::No }; }
    place.give_up();
    let _ = fs::remove_file(place.busy());
    Done::Failed
}

/// The ordinary link found the same error, so it was in the program.
pub fn try_again(dir: &Path) { let _ = fs::remove_file(dir.join("inplace").join("failed")); }

/// Objects that lie ready beside an ordinary link.
pub struct Prepared { place: Place, note: Waiting }

impl Prepared {
    /// That link was good, so the same can be done once more in the quiet.
    pub fn keep(self) -> bool { serde_json::to_vec(&self.note).is_ok_and(|n| state::write_atomic(&self.place.work.join(WAITING), &n).is_ok()) }
}

/// Beside an ordinary link: lays its objects down, for what the linker has to do with them later.
pub fn prepare(program: &str, args: &[String], dir: &Path, cwd: Option<&Path>, env: &BTreeMap<String, String>) -> Option<Prepared> {
    let (place, _) = Place::open(program, args, dir)?;
    fs::write(place.busy(), b"").ok()?;
    // For the quiet work ([`Watch`]). While cargo builds here nobody cleans.
    if let Some(first) = dir.parent().map(|d| d.join(FIRST)).filter(|f| !f.exists()) { let _ = fs::write(first, b""); }
    let _ = fs::remove_file(place.work.join(WAITING));
    if !place.forget() { return None; }
    let Some(laid) = place.lay(args, dir, |_, _| false) else { place.give_up(); let _ = fs::remove_file(place.busy()); return None };
    // The next edit may be another matter, so this is asked again each time.
    let Some(()) = place.word(args, &laid, dir, cwd, env).and_then(|w| fs::write(place.begun(), w).ok()) else { let _ = fs::remove_file(place.busy()); return None };
    let args = laid.args;
    let libraries = libraries(&args)?;
    // rustc deletes the files of its own folder after the link (import libraries of `raw-dylib`).
    let args = args.into_iter().map(|a| keep_temporary(&a, &place.work)).collect::<Option<_>>()?;
    let note = Waiting { program: program.to_owned(), args, cwd: cwd.map(Path::to_owned).or_else(|| std::env::current_dir().ok())?, env: environment(env), name: place.name.to_string_lossy().into_owned(), libraries, to_lay: false };
    fs::remove_file(place.busy()).ok()?;
    Some(Prepared { place, note })
}

fn environment(more: &BTreeMap<String, String>) -> BTreeMap<String, String> { ["LIB", "LIBPATH", "PATH", "INCLUDE", "VSLANG", "TMP", "TEMP"].iter().filter_map(|k| Some(((*k).to_owned(), std::env::var(k).ok()?))).chain(more.clone()).collect() }
fn libraries(args: &[String]) -> Option<Vec<(String, (u64, u128))>> { args.iter().filter(|a| is_library(a)).map(|a| Some((a.clone(), state::stamp(Path::new(a))?))).collect() }

/// A program of an earlier state was put back without a link, and what the linker could patch is another one. The next edit would find that out only
/// after it had laid everything down, and then link from nothing. So the quiet work makes it for this program. `args`: of a link from the kept objects,
/// which stay when this process ends. Only where the last edits were linked in place, and nobody waits for it: here one note is written.
pub fn came_back(program: &str, args: &[String], dir: &Path, cwd: &Path, env: &BTreeMap<String, String>) -> bool {
    let work = dir.join("inplace");
    if !work.join("own").is_dir() || crate::rest::Links::load(dir).rest() { return false; }
    let Some((place, _)) = Place::open(program, args, dir) else { return false };
    let wish = || {
        let note = Waiting { program: program.to_owned(), args: args.to_vec(), cwd: cwd.to_owned(), env: environment(env), name: place.name.to_string_lossy().into_owned(), libraries: libraries(args)?, to_lay: true };
        state::write_atomic(&work.join(WAITING), &serde_json::to_vec(&note).ok()?).ok()
    };
    wish().is_some()
}

fn is_library(a: &str) -> bool { let a = a.to_ascii_lowercase(); !a.starts_with('/') && (a.ends_with(".rlib") || a.ends_with(".lib")) && Path::new(&a).is_absolute() }

/// A file that lies in the folder rustc makes for one call gets a second name in ours.
fn keep_temporary(a: &str, work: &Path) -> Option<String> {
    // `/DEF:` and others name a file too.
    let (flag, file) = if a.starts_with('/') { a.split_at(a.find(':').map_or(0, |i| i + 1)) } else { ("", a) };
    let p = Path::new(file);
    if !p.is_absolute() || !p.is_file() || !p.parent().and_then(Path::file_name).is_some_and(|n| n.to_string_lossy().starts_with("rustc")) { return Some(a.to_owned()); }
    let to = work.join("kept").join(p.file_name()?);
    fs::create_dir_all(to.parent()?).ok()?;
    state::place(p, &to).ok()?;
    Some(format!("{flag}{}", to.display()))
}

/// Who works in the quiet: until when it waits for builds, whether it was asked to end, and how it starts a program that nobody shall notice.
pub struct Quiet<'a> { pub until: std::time::Instant, pub is_stopped: &'a dyn Fn() -> bool, pub low: &'a dyn Fn(&mut std::process::Command) }

/// Makes what the next link of the programs in these output folders can patch. A build somewhere else is no reason to wait.
pub fn prepare_waiting(profiles: &[PathBuf], quiet: &Quiet<'_>) {
    let (mut done, mut came, mut gone): (BTreeSet<PathBuf>, BTreeMap<PathBuf, u32>, BTreeSet<&PathBuf>) = Default::default();
    loop {
        let mut later = false;
        for profile in profiles {
            // A program that is linked now can wait for the quiet afterwards, also one that was looked at before.
            if is_building(profile) { later = true; done.retain(|w| !w.starts_with(profile)); continue; }
            if gone.contains(profile) { continue; }
            for work in fs::read_dir(profile.join(crate::name::FOLDER)).into_iter().flatten().filter_map(Result::ok).map(|e| e.path().join("inplace")).filter(|w| w.join(WAITING).is_file()) {
                if (quiet.is_stopped)() { return; }
                let times = came.entry(work.clone()).or_default();
                if *times == 5 || done.contains(&work) { continue; }
                let Some(watch) = Watch::alone(profile) else { later = true; break };
                let made = prepare_one(&work, profile, &watch, quiet);
                // Nothing is written there any more. The next build asks again, if there is one.
                if watch.is_cleaned() { gone.insert(profile); break; }
                drop(watch);
                if made != Some(false) { done.insert(work); continue; }
                // Somebody came in between. After some times it stays for the next occasion.
                *times += 1;
                if *times == 5 { crate::cold::log(&format!("{}: the next link was not prepared, a build came in between {times} times", work.parent().and_then(Path::file_name).unwrap_or_default().to_string_lossy())); }
                later = true;
            }
        }
        if !later || (quiet.is_stopped)() || std::time::Instant::now() >= quiet.until { return; }
        std::thread::sleep(std::time::Duration::from_secs(1));
    }
}

/// Does cargo work in this output folder? It holds a lock there from its start to its end, but not while the program of `cargo run` runs.
pub fn is_building(profile: &Path) -> bool {
    fs::read_dir(profile).into_iter().flatten().filter_map(Result::ok).filter(|e| { let n = e.file_name(); let n = n.to_string_lossy(); n.starts_with(".cargo") && n.ends_with("lock") })
        .any(|e| fs::File::options().write(true).open(e.path()).is_ok_and(|f| f.try_lock().is_err()))
}

/// Keeps cargo out of this output folder as long as the answer lives. `None`: one is in there.
pub fn alone(profile: &Path) -> Option<Vec<fs::File>> {
    fs::read_dir(profile).ok()?.filter_map(Result::ok).filter(|e| { let n = e.file_name(); let n = n.to_string_lossy(); n.starts_with(".cargo") && n.ends_with("lock") })
        .map(|e| { let f = fs::File::options().read(true).write(true).open(e.path()).ok()?; f.try_lock().ok()?; Some(f) }).collect()
}

/// Keeps every cargo out of this output folder, and tells when one comes: it opens the files for its locks first of all, and waits there until the guards
/// are gone. `None`: one is at work there, or there are no such files, so this cargo does it in another way.
pub fn guards(profile: &Path) -> Option<Vec<ravust_os::Guard>> {
    let all = fs::read_dir(profile).ok()?.filter_map(Result::ok).filter(|e| { let n = e.file_name(); let n = n.to_string_lossy(); n.starts_with(".cargo") && n.ends_with("lock") })
        .map(|e| ravust_os::Guard::on(&e.path())).collect::<Option<Vec<_>>>()?;
    (!all.is_empty()).then_some(all)
}

/// `cargo clean`, perhaps of this folder. When its command cannot be read it counts as one.
fn is_cleaning(process: u32) -> bool { ravust_os::command_line(process).is_none_or(|c| says_clean(&c)) }
fn is_for_packages(command: &str) -> bool { command.split_whitespace().any(|w| w.trim_matches('"').starts_with("-p") || w.trim_matches('"').starts_with("--package")) }
fn says_clean(command: &str) -> bool { command.split_whitespace().any(|w| w.trim_matches('"') == "clean") }

/// The linker needs several times the size of what it reads. With less it would push the programs of the person out of the memory.
fn is_room(args: &[String]) -> bool {
    let read: u64 = args.iter().filter(|a| !a.starts_with('/')).filter_map(|a| fs::metadata(a).ok()).map(|m| m.len()).sum();
    ravust_os::free_memory().is_none_or(|free| free > (2 << 30) + 4 * read)
}

/// `Some(false)`: it was ended because somebody needs the folder.
fn prepare_one(work: &Path, profile: &Path, watch: &Watch, quiet: &Quiet<'_>) -> Option<bool> {
    let read = || serde_json::from_slice::<Waiting>(&fs::read(work.join(WAITING)).ok()?).ok();
    let place = Place::enter(work.to_owned(), read()?.name.into())?;
    // Only now, because a build could have written another one.
    let mut w = read()?;
    if place.busy().exists() || watch.is_cleaned() { return None; }
    if watch.is_late { return Some(false); }
    // A library was built again since. The next link lays everything down anew.
    let same = || w.libraries.iter().all(|(f, s)| state::stamp(Path::new(f)) == Some(*s));
    if !same() { return fs::remove_file(work.join(WAITING)).ok().map(|()| true); }
    if ravust_os::on_battery() || !is_room(&w.args) { crate::cold::log(&format!("{}: the next link was not prepared, on battery or with too little free memory", w.name)); return None; }
    fs::write(place.busy(), b"").ok()?;
    if w.to_lay {
        let laid = if place.forget() { place.lay(&w.args, work.parent()?, |_, _| false) } else { None };
        let laid = laid.filter(|l| place.word(&w.args, l, work.parent().unwrap_or(work), Some(&w.cwd), &w.env).is_some_and(|t| fs::write(place.begun(), t).is_ok()));
        // A build that came meanwhile has other objects, and it found this folder taken.
        let is_late = watch.is_building(profile);
        let Some(laid) = laid.filter(|_| !is_late) else {
            if !is_late { let _ = fs::remove_file(work.join(WAITING)); }
            if place.forget() { let _ = fs::remove_file(place.busy()); }
            return Some(!is_late);
        };
        w.args = laid.args;
    }
    let file = crate::linker::arguments_file(work, &w.args).ok()?;
    let held = crate::linker::held(&file);
    let mut c = std::process::Command::new(&w.program);
    c.arg(format!("@{}", file.display())).current_dir(&w.cwd).envs(&w.env).stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null());
    (quiet.low)(&mut c);
    // The folder can also be deleted by hand.
    let done = watched(&mut c, &w.name, profile, watch, quiet, &|| !work.join(WAITING).exists());
    drop(held);
    let _ = fs::remove_file(file);
    let Some(good) = done else {
        // The objects are as they were, only what the linker made is half done.
        if place.forget() { let _ = fs::remove_file(place.busy()); }
        return Some(false);
    };
    let good = good && is_ordinary(&place.program());
    // Its notes would be about another library than the ones beside them.
    if !same() { if !place.forget() { return None; } } else if !good { place.give_up(); }
    let _ = fs::remove_file(work.join(WAITING));
    fs::remove_file(place.busy()).ok().map(|()| true)
}

/// Looks out for whoever deletes an output folder, as long as a program holds files of it open. `cargo clean` and the shells delete a folder in
/// the order of its names, and nothing that comes before this file is ever held. Who arrives at it waits until the `Watch` is gone. Without a guard
/// (another file system) only [`is_cleaning`] tells, which can be too late.
pub struct Watch { guard: Option<ravust_os::Guard>, /** On the files that cargo opens first, see [`Watch::alone`]. */ locks: Vec<ravust_os::Guard>, seen: std::cell::RefCell<Vec<u32>>, /** A `cargo clean` was at work already. */ pub is_late: bool }

const FIRST: &str = "!first";

impl Watch {
    pub fn over(profile: &Path) -> Self {
        let there = ravust_os::running(crate::system::CARGO);
        let (folder, cleans) = (profile.join(crate::name::FOLDER), || there.iter().any(|c| ravust_os::command_line(*c).is_some_and(|l| says_clean(&l))));
        let first = folder.join(FIRST);
        // One that is at work already may have passed the file, and then it is gone. If it is there, whoever cleans here comes to it still.
        let guard = if !folder.is_dir() || !first.is_file() && cleans() { None } else { ravust_os::Guard::on(&first) };
        let is_late = guard.is_none() && cleans();
        Self { guard, locks: Vec::new(), seen: there.into(), is_late }
    }

    /// The same for work that holds open what a build deletes. `link.exe` lets nobody delete a library that it reads, and cargo deletes the old library of a crate before it calls the compiler. That ended a build with
    /// "failed to remove file": looking for its lock now and then is too slow. So a cargo that comes waits at its first file, before it does anything, until the work has ended, and that is told at once.
    /// `None`: one builds there now. Where Windows has no such guards only the look at the lock is left.
    pub fn alone(profile: &Path) -> Option<Self> {
        // First, so that nothing else has to be asked while somebody builds.
        let locks = guards(profile);
        if locks.is_none() && is_building(profile) { return None; }
        Some(Self { locks: locks.unwrap_or_default(), ..Self::over(profile) })
    }

    /// Does anybody need the folder?
    pub fn is_wanted(&self) -> bool { self.is_cleaned() || self.locks.iter().any(ravust_os::Guard::is_wanted) }

    /// Does somebody build here, or is one waiting to? A look at the lock itself would wait for this guard for ever.
    pub fn is_building(&self, profile: &Path) -> bool { if self.locks.is_empty() { is_building(profile) } else { self.locks.iter().any(ravust_os::Guard::is_wanted) } }

    /// For a build that leaves work: the file is there from now on. If it is gone when the work begins, somebody has emptied the folder, and a
    /// `cargo clean` of another project is not taken for that.
    pub fn prepare(profile: &Path) {
        let folder = profile.join(crate::name::FOLDER);
        if folder.is_dir() && !folder.join(FIRST).is_file() { let _ = fs::write(folder.join(FIRST), b""); }
    }

    /// Is the folder being emptied? Nothing may be written there then.
    pub fn is_cleaned(&self) -> bool { self.guard.as_ref().is_some_and(ravust_os::Guard::is_wanted) }

    /// Until the next look, or until somebody wants to delete.
    pub fn wait(&self) {
        let long = pace();
        let all: Vec<&ravust_os::Guard> = self.guard.iter().chain(&self.locks).collect();
        if !all.is_empty() { let _ = ravust_os::Guard::wait_any(&all, long); } else { std::thread::sleep(std::time::Duration::from_millis(long.into())); }
    }

    /// Has a `cargo clean` begun since that does not wait at the guard? With one that is a clean for some packages only.
    pub fn cleans(&self) -> bool {
        let mut seen = self.seen.borrow_mut();
        let new: Vec<u32> = ravust_os::running(crate::system::CARGO).into_iter().filter(|c| !seen.contains(c)).collect();
        seen.extend(&new);
        if self.guard.is_some() { new.into_iter().any(|c| ravust_os::command_line(c).is_some_and(|l| says_clean(&l) && is_for_packages(&l))) } else { new.into_iter().any(is_cleaning) }
    }
}

/// Milliseconds between two looks. For tests: more of them, as on a computer that has no time for the quiet work.
#[cfg(debug_assertions)]
fn pace() -> u32 { std::env::var(var!("TEST_PACE")).ok().and_then(|p| p.parse().ok()).unwrap_or(20) }
#[cfg(not(debug_assertions))]
fn pace() -> u32 { 20 }

/// Runs a program that works on files of a target folder: was it good? `None` when it could not start or was ended, because somebody needs the
/// folder or `gone` says that there is none any more. It holds files open, so whoever builds or cleans there would get an error.
pub fn watched(c: &mut std::process::Command, name: &str, profile: &Path, watch: &Watch, quiet: &Quiet<'_>, gone: &dyn Fn() -> bool) -> Option<bool> {
    let begun = std::time::Instant::now();
    let mut child = c.spawn().ok()?;
    // Only this one: the others make something that the next edit waits for.
    if name == "target folder" { ravust_os::after_others(&child); }
    loop {
        match child.try_wait() { Ok(None) => {} Ok(Some(s)) => return Some(s.success()), Err(_) => { let _ = child.kill(); let _ = child.wait(); return Some(false); } }
        let why = if (quiet.is_stopped)() { Some("asked to stop") } else if watch.is_cleaned() || gone() { Some("the folder is being emptied") } else if watch.is_building(profile) { Some("a build in this folder") } else if watch.cleans() { Some("cargo clean") } else { None };
        if let Some(why) = why {
            let seen = begun.elapsed().as_millis();
            ravust_os::end(&mut child);
            crate::cold::log(&format!("{name}: the quiet work was ended after {seen} ms, gone after {} ms: {why}", begun.elapsed().as_millis()));
            return None;
        }
        watch.wait();
    }
}

fn is_ordinary(program: &Path) -> bool { sections(program).is_some_and(|s| s.iter().all(|s| ORDINARY.contains(&s.as_str()))) }

fn shared(file: &str) -> bool { fs::metadata(file).and_then(|m| m.modified()).is_ok_and(|t| t == std::time::UNIX_EPOCH + state::SHARED) }

/// Tells one linked program from another: size and the first part of the file, where the linker writes its time.
fn mark(file: &Path) -> Option<String> {
    let (size, time) = state::stamp(file)?;
    let mut head = Vec::new();
    fs::File::open(file).ok()?.take(4096).read_to_end(&mut head).ok()?;
    Some(format!("{size} {} {time}", blake3::hash(&head).to_hex()))
}

/// The program the linker made last time lies where cargo wants it, not a second time here. The linker works on a copy, and it takes one
/// only with the time it had. A program that somebody else changed in between is not used: then the linker starts from nothing.
fn fetch(dir: &Path, work: &Path, name: &Path) -> Option<()> {
    let (to, from) = (work.join(name), dir.join(name));
    let time = last(dir, work, name);
    let _ = fs::remove_file(work.join(MADE));
    if to.is_file() { return Some(()); }
    let time = time?;
    fs::copy(&from, &to).ok()?;
    let time = std::time::UNIX_EPOCH + std::time::Duration::from_nanos(time.parse().ok()?);
    if fs::File::options().write(true).open(&to).and_then(|f| f.set_modified(time)).is_err() { let _ = fs::remove_file(&to); }
    Some(())
}

const MADE: &str = "made";

/// Is the program that lies there the one that the linker made last? Then the time that the linker gave it.
fn last(dir: &Path, work: &Path, name: &Path) -> Option<String> {
    let made = fs::read_to_string(work.join(MADE)).ok()?;
    // That time, and the one it has since this tool used it last (`touch`).
    let (made, seen) = made.rsplit_once(' ')?;
    let (made, time) = made.rsplit_once(' ')?;
    (mark(&dir.join(name))?.rsplit_once(' ')? == (made, seen)).then(|| time.to_owned())
}

/// Gives a linked file the time of now, as cargo wants it, and remembers that it was this tool. A file that somebody else changed before
/// stays unknown.
pub fn touch(dir: &Path, file: &Path) -> std::io::Result<()> {
    let before = state::stamp(file);
    state::touch(file)?;
    let note = dir.join("inplace").join(MADE);
    if let Ok(text) = fs::read_to_string(&note) && let Some((made, seen)) = text.rsplit_once(' ')
        && before.is_some_and(|b| b.1.to_string() == seen) && let Some((_, now)) = state::stamp(file) { state::write_atomic(&note, format!("{made} {now}").as_bytes())?; }
    Ok(())
}

fn deliver(dir: &Path, work: &Path, name: &Path, out: &Path) -> Option<()> {
    let _t = state::timed("deliver", &name.to_string_lossy());
    let made = work.join(name);
    let mark = mark(&made)?;
    let _ = fs::remove_file(out);
    if fs::rename(&made, out).is_err() { fs::copy(&made, out).ok()?; }
    state::place(out, &dir.join(name)).ok()?;
    fs::write(work.join(MADE), format!("{mark} {}", mark.rsplit_once(' ')?.1)).ok()?;
    let pdb = made.with_extension("pdb");
    // The next link changes the same file, exactly as it is with cargo's own.
    if pdb.is_file() { state::place(&pdb, &out.with_extension("pdb")).ok()?; }
    Some(())
}

/// For tests: ends here as if the build had been stopped, when `RAVUST_TEST_CUT` is `<program>/<place>`.
#[cfg(debug_assertions)]
fn cut(name: &Path, place: &str) { if std::env::var(var!("TEST_CUT")).is_ok_and(|c| c == format!("{}/{place}", name.file_stem().unwrap_or_default().to_string_lossy())) { std::process::exit(9); } }
#[cfg(not(debug_assertions))]
fn cut(_: &Path, _: &str) {}

/// The same link with names that stay. `None` when a piece is missing.
fn arguments(args: &[String], dir: &Path, work: &Path, name: &Path, stop: impl FnOnce(bool, bool) -> bool) -> Option<Laid> {
    let mut slots = crate::slots::Slots::open(work.join("own"))?;
    let notes = work.join("libraries");
    fs::create_dir_all(&notes).ok()?;
    let mut out = Vec::with_capacity(args.len() + 100);
    let mut first = None;
    for a in args {
        if a.starts_with("/OUT:") { out.push(format!("/OUT:{}", work.join(name).display())); continue; }
        // After a crash Windows would write a report first, and that takes seconds (`/ERRORREPORT`).
        if a.eq_ignore_ascii_case("/OPT:REF,NOICF") { out.extend(["/INCREMENTAL", "/OPT:NOREF", "/OPT:NOICF", "/ERRORREPORT:NONE"].map(str::to_owned)); continue; }
        let p = Path::new(a);
        match p.extension().and_then(|e| e.to_str()) {
            Some("o") => {
                let file = p.file_name()?.to_str()?;
                slots.object(&part_name(file).unwrap_or_else(|| file.to_owned()), p)?;
                first.get_or_insert(out.len());
            }
            Some("rlib") => {
                let stem = p.file_stem()?.to_str()?;
                if dir.parent()?.join(stem.strip_prefix("lib").unwrap_or(stem)).join("state.json").is_file() { slots.library(p, &notes)?; }
                out.push(a.clone());
            }
            _ => out.push(a.clone()),
        }
    }
    let first = first?;
    out.splice(first..first, slots.finish(stop, || cut(name, "slots"))?);
    let (order, apart) = slots.order();
    Some(Laid { args: out, order, apart, grown: slots.grown, stopped: slots.stopped })
}

/// `crate-hash.<unit>.<random>.rcgu.o` without the word that is new in every run.
pub fn part_name(file: &str) -> Option<String> {
    let mut p: Vec<&str> = file.strip_suffix(".rcgu.o")?.split('.').collect();
    if p.len() < 3 { return None; }
    p.pop();
    Some(format!("{}.o", p.join(".")))
}

/// Names of the sections of a program.
fn sections(file: &Path) -> Option<Vec<String>> {
    let mut head = vec![0u8; 8192];
    let n = fs::File::open(file).ok()?.read(&mut head).ok()?;
    head.truncate(n);
    let word = |o: usize| -> Option<usize> { Some(u32::from_le_bytes(head.get(o..o + 4)?.try_into().ok()?) as usize) };
    let pe = word(60)?;
    if head.get(pe..pe + 4)? != b"PE\0\0" { return None; }
    let (count, optional) = (word(pe + 6)? & 0xffff, word(pe + 20)? & 0xffff);
    (0..count).map(|i| {
        let name = head.get(pe + 24 + optional + i * 40..pe + 32 + optional + i * 40)?;
        Some(String::from_utf8_lossy(name).trim_end_matches('\0').to_owned())
    }).collect()
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    /// An object with nothing but a time, which stands for its content.
    fn object(dir: &Path, name: &str, time: u32) -> String {
        let mut d = vec![0u8; 20];
        d[..2].copy_from_slice(&0x8664u16.to_le_bytes());
        d[4..8].copy_from_slice(&time.to_le_bytes());
        let f = dir.join(format!("app-1.{name}.run.rcgu.o"));
        fs::write(&f, d).unwrap();
        f.to_string_lossy().into_owned()
    }

    /// `link.exe` crashes in some programs when it patches them and an object is new (`LNK1000`). The build must not lose the link in
    /// place by that, and the next new object must not lead into the same crash.
    #[test]
    #[cfg_attr(not(windows), ignore = "not switched on there yet")]
    fn a_crash_of_the_linker_begins_anew() {
        let dir = std::env::temp_dir().join(format!("ravust-crash-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("cargo")).unwrap();
        // A real program: its sections are looked at.
        let program = std::env::current_exe().unwrap();
        fs::copy(&program, dir.join("app.exe")).unwrap();
        let made = dir.join("inplace").join("app.exe");
        // Whether there was a program to patch, for each start of the linker.
        let starts = RefCell::new(Vec::new());
        let link = |objects: &[String], crashes: bool| {
            starts.borrow_mut().clear();
            let args: Vec<String> = ["/DEBUG", "/OPT:REF,NOICF"].map(str::to_owned).into_iter().chain([format!("/OUT:{}", dir.join("cargo").join("app.exe").display())]).chain(objects.iter().cloned()).collect();
            let done = super::link("link.exe", &args, &dir, None, &BTreeMap::new(), true, false, |_| {
                let patch = made.is_file();
                starts.borrow_mut().push(patch);
                if patch && crashes { return 1000; }
                for f in [&made, &made.with_extension("ilk")] { fs::copy(&program, f).unwrap(); }
                0
            });
            (done == Done::Yes, starts.borrow().clone())
        };
        let [a, b, c] = ["a", "b", "c"].map(|n| object(&dir, n, 1));
        assert_eq!(link(&[a.clone()], false), (true, vec![false]));
        assert_eq!(link(&[a.clone(), b.clone()], false), (true, vec![true]), "a new object alone is no reason to begin anew");
        assert_eq!(link(&[a.clone(), b.clone(), c.clone()], true), (true, vec![true, false]));
        object(&dir, "a", 2);
        assert_eq!(link(&[a.clone(), b.clone(), c.clone()], false), (true, vec![true]), "an edit after the crash is patched again");
        let d = object(&dir, "d", 1);
        assert_eq!(link(&[a.clone(), b, c, d], true), (true, vec![false]), "a new object after a crash");
        // Stopped while the objects were written: under the name of one lies half of another.
        let all = || fs::read_dir(dir.join("inplace/own")).unwrap().map(|f| fs::read(f.unwrap().path()).unwrap()).collect::<Vec<_>>();
        assert_eq!(link(&[a.clone()], false).0, true);
        let half = b"half".to_vec();
        let slot = fs::read_dir(dir.join("inplace/own")).unwrap().map(|f| f.unwrap().path()).find(|f| fs::read(f).unwrap().len() == 20).unwrap();
        fs::remove_file(&slot).unwrap();
        fs::write(&slot, &half).unwrap();
        fs::write(dir.join("inplace/busy"), b"").unwrap();
        assert_eq!(link(&[a], false), (true, vec![false]));
        assert!(!all().contains(&half), "half an object was used again");
        let _ = fs::remove_dir_all(&dir);
    }

    /// A crash takes as long as half of a short link. So a new object in a small program is no try, an edit without one is patched.
    #[test]
    #[cfg_attr(not(windows), ignore = "not switched on there yet")]
    fn a_small_program_with_a_new_object() {
        let dir = std::env::temp_dir().join(format!("ravust-small-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("cargo")).unwrap();
        let program = std::env::current_exe().unwrap();
        fs::copy(&program, dir.join("app.exe")).unwrap();
        let made = dir.join("inplace").join("app.exe");
        let link = |objects: &[String], now: bool, short: bool| {
            let args: Vec<String> = ["/DEBUG", "/OPT:REF,NOICF"].map(str::to_owned).into_iter().chain([format!("/OUT:{}", dir.join("cargo").join("app.exe").display())]).chain(objects.iter().cloned()).collect();
            super::link("link.exe", &args, &dir, None, &BTreeMap::new(), now, short, |_| { for f in [&made, &made.with_extension("ilk")] { fs::copy(&program, f).unwrap(); } 0 })
        };
        let [a, b] = ["a", "b"].map(|n| object(&dir, n, 1));
        assert_eq!(link(std::slice::from_ref(&a), true, false), Done::Yes);
        object(&dir, "a", 2);
        assert_eq!(link(std::slice::from_ref(&a), false, true), Done::Yes, "nothing is new");
        assert_eq!(link(&[a.clone(), b.clone()], false, true), Done::Later);
        assert!(!made.with_extension("ilk").exists() && !dir.join("inplace/busy").exists(), "the next one begins anew");
        assert_eq!(link(std::slice::from_ref(&a), true, false), Done::Yes);
        assert_eq!(link(&[a, b], false, false), Done::Yes, "in a large one it is tried");
        let _ = fs::remove_dir_all(&dir);
    }
}
