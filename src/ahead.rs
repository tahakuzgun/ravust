//! What rustc remembers of its last compile, made before anybody edits (`docs/state-ahead.md`). In a new folder the crates of the project come from
//! the store, so there is nothing that rustc could go on from, and the first edit of a crate compiles all of it. Cargo alone has paid for that in the
//! first build. Here the work after a build compiles once more what somebody has edited lately in another folder, only for rustc's own notes in
//! `target/debug/incremental`. It is the very call that cargo made, so these are the notes that cargo's build would have left.
//!
//! rustc wants the same output folder, otherwise it throws the notes away. So it writes where cargo looks, and afterwards everything there is put back
//! as it was, with its time. No cargo gets into the folder meanwhile, with this tool or without it: the files that it locks first are guarded. As soon as one
//! comes there, the compiler is ended and everything put back, and only then that cargo goes on. A build in another folder disturbs nobody, the compiler has
//! the lowest priority. What came to nothing is tried again later.

use crate::call::Call;
use crate::cold::{hash, later, store};
use crate::state;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::{Duration, Instant, SystemTime};

/// Asks for the notes of one crate. It lies in the crate's folder.
const WISH: &str = "ahead.json";
/// The files of cargo's folder while the compiler writes there.
const KEPT: &str = "ahead";
/// Lies in the tool's folder, locked, as long as cargo's files may be others than the kept ones.
const OPEN: &str = "ahead-open";
/// Names of the crates that somebody has edited, in the store. The time of a file is that of the last edit.
pub const EDITED: &str = "edited";
/// An edit of so many days ago says nothing any more.
const DAYS: u64 = 30;
/// So many crates in one folder: their notes take space.
const MOST: usize = 8;
/// Of the programs that nobody has edited yet so many. In a project with one or two the work goes on in there, and with cargo alone every build makes
/// these notes. One with many is a folder of examples.
const PROGRAMS: usize = 2;
/// So often somebody may come in between, and so many milliseconds of the processor may be lost by that, until the notes are given up for good.
const TIMES: u32 = 8;
const SPENT: u64 = 150_000;
/// After somebody came in between the next try waits, each time twice as long as before, and this long at most.
const LONGEST: Duration = Duration::from_secs(120);
/// The compiler of a big crate needs several gigabytes, and its notes one.
const MEMORY: u64 = 6 << 30;
/// With less than this somebody needs it for something else.
const LEAST: u64 = 3 << 29;
const SPACE: u64 = 10 << 30;

#[derive(Serialize, Deserialize)]
struct Wish { name: String, id: String, /** Its notes are complete before it is linked, and it is not linked here. */ program: bool, call: later::Call, /** What the source reads, with what a build script has set. */ reads: Vec<(String, Option<String>)>, out: PathBuf, incremental: PathBuf, files: Vec<(String, u64, u128)>, /** Begun so often, and what that has cost in vain. */ tries: u32, spent: u64 }

impl Wish {
    fn stem(&self) -> &str { self.files.iter().find_map(|(f, ..)| f.strip_suffix(".d")).unwrap_or_default() }
}

/// What has to be put back: the crate's folder, and the files there and in cargo's folder.
#[derive(Serialize, Deserialize)]
struct Open { dir: PathBuf, out: PathBuf, files: Vec<(String, u64, u128)>, /** Of a program: its file, and what lay there. */ #[serde(default)] program: Option<(String, Option<(u64, u128)>)> }

impl Open {
    fn put_back(&self) -> std::io::Result<()> {
        let kept = self.dir.join(KEPT);
        for (f, size, time) in &self.files {
            let to = self.out.join(f);
            if state::stamp(&to) != Some((*size, *time)) { state::place(&kept.join(f), &to)?; }
        }
        let _ = fs::remove_dir_all(kept);
        Ok(())
    }
}

/// Puts back what a process has left that was ended by force, or with the computer. The metadata in cargo's folder can then be that of a source that was
/// never built, and what is kept for a crate must not begin with that. While somebody makes notes no cargo gets here, and who does all the same waits.
pub fn recover(folder: &Path) {
    let open = folder.join(OPEN);
    let Ok(mut file) = fs::File::options().read(true).write(true).open(&open) else { return };
    if file.lock().is_err() || !open.exists() { return; }
    let mut text = Vec::new();
    let _ = std::io::Read::read_to_end(&mut file, &mut text);
    // Not even written to its end: then nothing had begun.
    if let Ok(o) = serde_json::from_slice::<Open>(&text) {
        // The compiler was ended before it wrote the library. Another one is from a build since then, and everything beside it, too.
        // A program is never written here at all, so another one says the same, also one with an older time.
        if o.program.as_ref().is_none_or(|(f, was)| state::stamp(&o.out.join(f)) == *was) && o.files.iter().filter(|(f, ..)| f.ends_with(".rlib")).all(|(f, size, time)| state::stamp(&o.out.join(f)) == Some((*size, *time))) {
            if let Err(e) = o.put_back() { crate::cold::log(&format!("{}: not put back: {e}", o.dir.display())); return; }
            let objects = o.files.iter().find_map(|(f, ..)| f.strip_suffix(".d")).map_or_else(|| "/".into(), |stem| format!("{stem}."));
            for f in fs::read_dir(&o.out).into_iter().flatten().filter_map(Result::ok).filter(|e| { let n = e.file_name(); let n = n.to_string_lossy(); n.starts_with(&objects) && n.ends_with(".rcgu.o") }) { let _ = fs::remove_file(f.path()); }
        } else { let _ = fs::remove_dir_all(o.dir.join(KEPT)); }
    }
    let _ = fs::remove_file(&open);
}

/// Cargo calls a crate of the project the same in every folder of it: the number behind the name does not hold the folder.
fn id(call: &Call) -> String { hash(&[&call.crate_name, &call.stem()]) }

fn age(file: &Path) -> Option<Duration> { fs::metadata(file).and_then(|m| m.modified()).ok()?.elapsed().ok() }
fn is_new(file: &Path) -> bool { fs::metadata(file).is_ok() && age(file).is_none_or(|a| a.as_secs() < DAYS * 86400) }

/// Somebody has edited this library or program.
pub fn edited(call: &Call, dir: &Path) {
    let _ = fs::remove_file(dir.join(WISH));
    let Some(root) = store::root().filter(|r| r.is_dir()) else { return };
    let _ = fs::create_dir_all(root.join(EDITED)).and_then(|()| fs::write(root.join(EDITED).join(id(call)), b""));
}

/// This library or program came from the store. When it is one that gets edited, the work after the build makes rustc's notes for it.
/// `worked_on`: much of its source has changed here, and it was compiled without notes.
pub fn taken(rustc: &OsString, raw: &[OsString], call: &Call, dir: &Path, worked_on: bool) {
    if !Path::new(rustc).file_stem().is_some_and(|s| s.eq_ignore_ascii_case("rustc")) { return; }
    let Some(root) = store::root() else { return };
    let id = id(call);
    let program = call.kind() == Some(crate::call::Kind::Linked);
    if !program && !worked_on && !is_new(&root.join(EDITED).join(&id)) || !sessions(&call.incremental, &call.crate_name).is_empty() { return; }
    let wish = || {
        let files = files(&call.out_dir, &call.stem(), program)?;
        let reads = crate::call::dep_info(&call.dep_info())?.1.into_iter().map(|(k, _)| { let v = std::env::var(&k).ok(); (k, v) }).collect();
        let w = Wish { name: call.crate_name.clone(), id, program, call: crate::cold::call_of(rustc, raw, false)?, reads, out: std::path::absolute(&call.out_dir).ok()?, incremental: std::path::absolute(&call.incremental).ok()?, files, tries: 0, spent: 0 };
        state::write_atomic(&dir.join(WISH), &serde_json::to_vec(&w).ok()?).ok()
    };
    if wish().is_some() { crate::cold::work_later(); }
}

/// The files of a crate that rustc writes until its notes are complete. A program is linked only after that.
fn files(out: &Path, stem: &str, program: bool) -> Option<Vec<(String, u64, u128)>> {
    if !program { return later::files(out, stem, false); }
    let name = format!("{stem}.d");
    state::stamp(&out.join(&name)).map(|(size, time)| vec![(name, size, time)])
}

/// What rustc leaves in cargo's folder when it is ended: files of this crate, and folders with names like `rmetaX3vb9Q`
/// and `.tmpxWpcVz.temp-archive`. A test program that still runs
/// writes beside itself, in the same folder, and its files are not ours.
fn is_of_compiler(name: &str, files: &[(String, u64, u128)]) -> bool {
    let Some(stem) = files.iter().find_map(|(f, ..)| f.strip_suffix(".d")) else { return false };
    let own = |rest: &str| rest.strip_prefix(stem).is_some_and(|r| r.starts_with('.'));
    own(name) || name.strip_prefix("lib").is_some_and(own) || name.starts_with(".tmp") && name.ends_with(".temp-archive") || ["rmeta", "rustc"].iter().filter_map(|p| name.strip_prefix(p)).any(|r| r.len() == 6 && r.bytes().all(|b| b.is_ascii_alphanumeric()))
}

fn crate_folders(incremental: &Path, name: &str) -> Vec<PathBuf> {
    fs::read_dir(incremental).into_iter().flatten().filter_map(Result::ok).filter(|e| e.file_name().to_string_lossy().rsplit_once('-').is_some_and(|(n, _)| n == name)).map(|e| e.path()).collect()
}
/// Finished notes of a crate: rustc gives the folder its last name when nothing is written there any more, and only then links.
pub fn sessions(incremental: &Path, name: &str) -> Vec<PathBuf> {
    crate_folders(incremental, name).iter().flat_map(|d| fs::read_dir(d).into_iter().flatten().filter_map(Result::ok))
        .filter(|e| { let n = e.file_name(); let n = n.to_string_lossy(); n.starts_with("s-") && !n.ends_with("-working") && e.file_type().is_ok_and(|t| t.is_dir()) }).map(|e| e.path()).collect()
}

/// Forgets edits of long ago.
pub fn sweep(root: &Path) {
    for f in fs::read_dir(root.join(EDITED)).into_iter().flatten().filter_map(Result::ok).filter(|e| store::is_mine(&e.file_name())).map(|e| e.path()) { if !is_new(&f) { let _ = fs::remove_file(f); } }
}

/// How one attempt ended.
enum End { Done, /** Somebody builds or cleans in this folder, or wants the memory. */ Disturbed, /** Somebody is at work there, nothing was begun. */ Busy, /** Not at this moment. */ Later(&'static str), /** Never here. */ Never(String) }

/// Makes the notes that are wished for in these output folders, what was edited last before the rest. Each one is tried once; with `patient` again and
/// again, until they are all there or something else has to be done.
pub fn make_waiting(root: &Path, profiles: &[PathBuf], quiet: &crate::inplace::Quiet<'_>, patient: bool) {
    let mut not_before: HashMap<PathBuf, Instant> = HashMap::new();
    loop {
        let mut left = false;
        for profile in profiles {
            let mut all: Vec<(Option<SystemTime>, PathBuf)> = fs::read_dir(profile.join(crate::name::FOLDER)).into_iter().flatten().filter_map(Result::ok).map(|e| e.path())
                .filter_map(|d| { let w = read(&d)?; let time = |f: &Path| fs::metadata(f).and_then(|m| m.modified()).ok();
                    // Nobody has edited it elsewhere: its source came with another branch, here.
                    Some((time(&root.join(EDITED).join(&w.id)).or_else(|| if w.program { None } else { time(&d.join(WISH)) }), d))
                }).collect();
            all.sort_unstable_by(|a, b| b.cmp(a));
            // Without a time there are only programs, and they stand behind the rest.
            let most = MOST.min(all.iter().filter(|(t, _)| t.is_some()).count() + PROGRAMS);
            for (_, dir) in all.iter().skip(most) { let _ = fs::remove_file(dir.join(WISH)); }
            for (_, dir) in all.into_iter().take(most) {
                if (quiet.is_stopped)() { return; }
                if not_before.get(&dir).is_some_and(|t| Instant::now() < *t) { left = true; continue; }
                let begun = Instant::now();
                let (end, spent) = make(profile, &dir, quiet);
                let said = |what: &str| crate::cold::log(&format!("{}: {what}", dir.file_name().unwrap_or_default().to_string_lossy()));
                let took = format!("{} ms, {spent} ms of the processor", begun.elapsed().as_millis());
                match end {
                    End::Done => said(&format!("rustc's notes for the next edit made in {took}")),
                    End::Never(why) => said(&format!("no notes for the next edit: {why}")),
                    End::Busy => { left = true; break; }
                    End::Later(why) => {
                        if !patient { said(&format!("notes for the next edit not now: {why}")); }
                        not_before.insert(dir, Instant::now() + LONGEST);
                        left = true;
                        continue;
                    }
                    End::Disturbed => {
                        said(&format!("notes for the next edit not made, disturbed after {took}"));
                        // Whoever builds here builds again soon. A build that comes now can also have made the notes itself, and then nobody asks any more.
                        let Some(mut w) = read(&dir) else { continue };
                        w.spent += spent;
                        if w.tries < TIMES && w.spent < SPENT {
                            let _ = serde_json::to_vec(&w).map(|t| state::write_atomic(&dir.join(WISH), &t));
                            not_before.insert(dir, Instant::now() + LONGEST.min(Duration::from_secs(5 << w.tries.min(8))));
                            left = true;
                            // Somebody is there.
                            break;
                        }
                        said("no notes for the next edit: too often disturbed");
                    }
                }
                let _ = fs::remove_file(dir.join(WISH));
            }
        }
        if !patient || !left || (quiet.is_stopped)() || Instant::now() >= quiet.until || root.join("new").is_file() { return; }
        std::thread::sleep(Duration::from_secs(1));
    }
}

fn read(dir: &Path) -> Option<Wish> { serde_json::from_slice(&fs::read(dir.join(WISH)).ok()?).ok() }

/// The notes for one crate. Also how many milliseconds of the processor it took.
fn make(profile: &Path, dir: &Path, quiet: &crate::inplace::Quiet<'_>) -> (End, u64) {
    // Lives until everything is put back.
    let Some(guards) = crate::inplace::guards(profile) else { return (End::Busy, 0) };
    let mut spent = 0;
    let folder = profile.join(crate::name::FOLDER);
    recover(&folder);
    if folder.join(OPEN).exists() { return (End::Later("the files of the last time are not put back"), 0); }
    let end = make_alone(profile, dir, quiet, &guards, &mut spent).unwrap_or_else(|e| e);
    (end, spent)
}

fn make_alone(profile: &Path, dir: &Path, quiet: &crate::inplace::Quiet<'_>, guards: &[ravust_os::Guard], spent: &mut u64) -> Result<End, End> {
    let never = |e: std::io::Error| End::Never(e.to_string());
    // Only now, because a build could have written another one.
    let mut w = read(dir).ok_or(End::Never("nobody asks any more".into()))?;
    if !sessions(&w.incremental, &w.name).is_empty() { return Err(End::Never("there are some".into())); }
    // It may have been linked again since, for a library below. The source is still the one to begin with, and only its list has to be put back.
    if w.program { w.files = files(&w.out, w.stem(), true).ok_or(End::Never("no list of the source".into()))?; }
    if w.files.iter().any(|(f, size, time)| state::stamp(&w.out.join(f)) != Some((*size, *time))) { return Err(End::Never("the library is another one now".into())); }
    if ravust_os::on_battery() { return Err(End::Later("on battery")); }
    if ravust_os::free_memory().is_some_and(|m| m < MEMORY) { return Err(End::Later("too little free memory")); }
    if ravust_os::free_space(profile).is_some_and(|s| s < SPACE) { return Err(End::Later("too little space on the drive")); }
    let watch = crate::inplace::Watch::over(profile);
    if watch.is_late { return Err(End::Busy); }
    // Before anything begins: this process can be ended by force.
    w.tries += 1;
    serde_json::to_vec(&w).map_err(Into::into).and_then(|t| state::write_atomic(&dir.join(WISH), &t)).map_err(never)?;
    let kept = dir.join(KEPT);
    let names = || fs::read_dir(&w.out)?.map(|e| Ok(e?.file_name())).collect::<std::io::Result<HashSet<_>>>();
    let before = names().map_err(never)?;
    let folders = crate_folders(&w.incremental, &w.name);
    let keep = || -> std::io::Result<()> {
        let _ = fs::remove_dir_all(&kept);
        fs::create_dir_all(&kept)?;
        // rustc writes into the list, and gives new files the names of the others.
        for (f, ..) in &w.files { if f.ends_with(".d") { fs::copy(w.out.join(f), kept.join(f))?; } else { state::place(&w.out.join(f), &kept.join(f))?; } }
        Ok(())
    };
    keep().map_err(never)?;
    let open = profile.join(crate::name::FOLDER).join(OPEN);
    let to_put_back = Open { dir: dir.to_owned(), out: w.out.clone(), files: w.files.clone(), program: w.program.then(|| format!("{}.exe", w.stem())).map(|f| { let is = state::stamp(&w.out.join(&f)); (f, is) }) };
    let mark = || -> std::io::Result<fs::File> {
        let mut f = fs::File::options().read(true).write(true).create_new(true).open(&open)?;
        f.lock()?;
        std::io::Write::write_all(&mut f, &serde_json::to_vec(&to_put_back)?)?;
        // The computer can go off as well.
        f.sync_all()?;
        Ok(f)
    };
    let marked = mark().map_err(never)?;
    let (program, args) = w.call.args.split_first().ok_or(End::Never("no call".into()))?;
    let mut c = std::process::Command::new(program);
    for (k, _) in std::env::vars_os() { if later::is_of_call(&k.to_string_lossy()) { c.env_remove(k); } }
    // Long command lines come in a file.
    let file = kept.join("args");
    if args.iter().map(|a| a.len() + 3).sum::<usize>() > 30_000 && fs::write(&file, args.join("\n")).is_ok() { c.arg(format!("@{}", file.display())); } else { c.args(args); }
    for (k, v) in &w.reads { if let Some(v) = v { c.env(k, v); } else { c.env_remove(k); } }
    c.current_dir(&w.call.cwd).envs(w.call.env.iter().map(|(k, v)| (k, v))).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    // The compiler is ended when it has its notes, but it can be faster than that. The program that lies there may run, and nothing shall write into it.
    if w.program { c.arg(format!("-Clinker={}", kept.join("no-linker").display())); }
    (quiet.low)(&mut c);
    let end = match c.spawn() {
        Err(e) => End::Never(e.to_string()),
        Ok(mut rustc) => {
            // Without this the compiler would go on when somebody ends this process, and the guards would be gone.
            let tied = ravust_os::tie(&rustc);
            let mut end = if tied.is_none() { Some(End::Never("the compiler cannot be tied to this process".into())) } else { None };
            let mut looks = 0u32;
            while end.is_none() {
                // What is about this folder is seen at once, the rest now and then: to ask for it takes time itself.
                let is_wanted = guards.iter().enumerate().any(|(i, g)| if i == 0 { g.wait(20) } else { g.is_wanted() }) || watch.is_cleaned();
                looks += 1;
                let is_wanted = is_wanted || looks % 10 == 0 && ((quiet.is_stopped)() || !dir.join(WISH).exists() || watch.cleans() || ravust_os::free_memory().is_some_and(|m| m < LEAST));
                end = if !sessions(&w.incremental, &w.name).is_empty() { Some(End::Done) } else if is_wanted { Some(End::Disturbed) }
                    else { match rustc.try_wait() { Ok(None) => None, _ => Some(if sessions(&w.incremental, &w.name).is_empty() { End::Never("the compiler ended without them".into()) } else { End::Done }) } };
            }
            ravust_os::end(&mut rustc);
            *spent = ravust_os::processor_time(&rustc).unwrap_or(0);
            end.unwrap_or(End::Disturbed)
        }
    };
    let remove = |p: &Path| if p.is_dir() { fs::remove_dir_all(p) } else { fs::remove_file(p) };
    for n in names().unwrap_or_default().difference(&before).filter(|n| is_of_compiler(&n.to_string_lossy(), &w.files)) { let _ = remove(&w.out.join(n)); }
    if !matches!(end, End::Done) { for f in crate_folders(&w.incremental, &w.name).iter().filter(|f| !folders.contains(f)) { let _ = fs::remove_dir_all(f); } }
    match to_put_back.put_back() {
        Ok(()) => { drop(marked); let _ = fs::remove_file(&open); }
        // The next call of a compiler tries it again.
        Err(e) => crate::cold::log(&format!("{}: not put back: {e}", w.name)),
    }
    Ok(end)
}
