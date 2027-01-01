//! Keeps the store small: compresses what is new and removes what was not used for the longest time.
//!
//! The work is done by a process of its own (`ravust tidy-store`) that starts when something new was kept, waits until no
//! build is running, and has the lowest priority. The files are compressed by Windows itself. They keep their name, content, time
//! and hard links, whoever reads them notices nothing, and the copies in target folders become small as well, because they are the same files.

use super::store;
use crate::state::write_atomic;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;
#[cfg(windows)]
use std::process::Stdio;
use std::time::{Duration, Instant};

/// Smaller files take one or two blocks of the disk either way.
pub const SMALL: u64 = 8 << 10;
/// Less than this is left for the next time.
const WORTH: u64 = 16 << 20;
/// Bytes and letters of one command. Between two of them the work stops when a build has started.
const STEP: (u64, usize) = (64 << 20, 24_000);
/// A mark of this age that nobody has taken away belongs to work that somebody left, or that waits behind another one.
const LOST: Duration = Duration::from_secs(60);
/// So long no call may have come before a build counts as finished.
const QUIET: Duration = Duration::from_secs(3);
/// On a machine that builds without a break the work is done all the same.
const PATIENCE: Duration = Duration::from_secs(15 * 60);
/// So long one run may tidy, without the time it waits for builds. The next one goes on at the place where it stopped.
const LIMIT: Duration = Duration::from_secs(5 * 60);
/// After tidying nobody does it again for this many times as long as it took. A computer with many target folders would be at it all day otherwise.
const REST: u32 = 6;
/// Tidying that took less is no burden. It can keep something new itself, and that is packed in a second round right after it, or the last build of a day would leave it until the next one.
const SHORT: Duration = Duration::from_secs(60);
/// Where the last run stopped: the name of the step, or nothing when it came to the end.
const PLACE: &str = "place";
/// Its time says until when nobody tidies.
const RESTS: &str = "rests";

/// For tests: `RAVUST_TEST_TIDY` sets another limit, in milliseconds.
#[cfg(debug_assertions)]
fn most() -> Duration { std::env::var(var!("TEST_TIDY")).ok().and_then(|v| v.parse().ok()).map_or(LIMIT, Duration::from_millis) }
#[cfg(not(debug_assertions))]
fn most() -> Duration { LIMIT }

/// Size of an entry, and what it takes on the disk.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Size {
    pub bytes: u64,
    pub disk: u64,
    /// Its libraries are packed by `squeeze.rs`; if not, they may be later.
    #[serde(default)]
    pub tight: bool,
}

/// The entries that were compressed, or tried. It is only a note: without it everything is looked at again.
pub fn sizes(root: &Path) -> BTreeMap<String, Size> { fs::read(root.join("packed.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default() }

/// A file to lock. Windows locks only what was opened for writing, not for adding.
pub fn file(root: &Path, name: &str) -> io::Result<fs::File> { fs::File::options().create(true).write(true).truncate(false).open(root.join(name)) }

/// Held by the one process that works on this store. It lies elsewhere, so that the store can be moved or deleted while that one waits.
fn worker(root: &Path) -> io::Result<fs::File> {
    let name = format!("{}-worker-{}", crate::name::NAME, store::hash(&[&std::path::absolute(root)?.to_string_lossy().to_lowercase()]));
    file(&std::env::temp_dir(), &name)
}

/// Held by every call of a build for as long as it runs.
pub fn busy(args: &[std::ffi::OsString]) -> Option<fs::File> {
    let root = store::root().filter(|r| r.is_dir())?;
    super::users::note(&root, args);
    let f = file(&root, "busy").ok()?;
    f.try_lock_shared().ok()?;
    Some(f)
}

/// Whoever did the work was ended, with the job of a cargo that was broken off or by the system, or it could not start: a build begins it anew.
pub fn take_up() {
    let Some(root) = store::root() else { return };
    if fs::metadata(root.join("new")).and_then(|m| m.modified()).is_ok_and(|t| t.elapsed().is_ok_and(|e| e > LOST)) { start(&root); }
}

fn is_busy(root: &Path) -> bool { file(root, "busy").is_ok_and(|f| f.try_lock().is_err()) }

/// Is a build running? Between two of its calls there is a gap, so one look is not enough.
pub fn is_building(root: &Path) -> bool { (0..20).any(|i| { if i > 0 { std::thread::sleep(Duration::from_millis(25)); } is_busy(root) }) }

/// Does somebody work on the store after the build? If not, everything is done within it. With `RAVUST_COLD_PACK=later` a build leaves the
/// work and does not start it: whoever measures or tests calls `tidy-store` when it suits him.
pub fn works_later() -> bool { std::env::var_os(var!("COLD_PACK")).is_none_or(|v| v != "0") }

/// Starts the work beside the build unless it is waiting already. Nothing here may stop a build, so errors are not told.
pub fn start(root: &Path) {
    if !works_later() || crate::state::mark(&root.join("new")).is_err() || std::env::var_os(var!("COLD_PACK")).is_some_and(|v| v == "later") { return; }
    // Whoever holds this looks at `new` once more before it ends.
    if !worker(root).is_ok_and(|f| f.try_lock().is_ok()) { return; }
    let (Some(me), Ok(root)) = (copy_of_me(), std::path::absolute(root)) else { return };
    // Not in the project's folder: nobody could delete it meanwhile.
    // The work of another version may just have taken the copy away.
    let go = |me: &Path| ravust_os::start_apart(me, &[TIDY.as_ref(), root.as_os_str(), BESIDE.as_ref()], &std::env::temp_dir()).is_ok();
    if !go(&me) && let Some(me) = copy_of_me() { go(&me); }
}

/// Windows lets nobody replace a program that runs, and `cargo install` of a new version must not fail because of this work. So a copy does it.
/// It lies outside of the store, which can be moved or deleted while the work waits.
fn copy_of_me() -> Option<PathBuf> {
    let me = std::env::current_exe().ok()?;
    let (size, time) = crate::state::stamp(&me)?;
    let copy = std::env::temp_dir().join(format!("{TOOL}{size}-{time}.exe"));
    if !copy.is_file() {
        let new = copy.with_extension(format!("new{}", std::process::id()));
        fs::copy(&me, &new).ok()?;
        if fs::rename(&new, &copy).is_err() { let _ = fs::remove_file(&new); }
    }
    copy.is_file().then_some(copy)
}
pub const TOOL: &str = concat!(name!(), "-tool-");

/// Asks the work to end, and waits until it has.
pub fn stop(root: &Path) -> Option<fs::File> {
    if !root.is_dir() { return None; }
    crate::state::mark(&root.join(STOP)).ok()?;
    let f = worker(root).ok()?;
    let locked = f.lock();
    let _ = fs::remove_file(root.join(STOP));
    locked.ok().map(|()| f)
}
const STOP: &str = "stop";

/// Waits a moment for work that has lost its store.
pub fn ended(root: &Path) -> bool {
    let Ok(f) = worker(root) else { return true };
    (0..100).any(|i| { if i > 0 { std::thread::sleep(Duration::from_millis(100)); } f.try_lock().is_ok() })
}
/// The wish counts for two minutes, in case that whoever had it was ended before the mark was gone.
fn is_stopped(root: &Path) -> bool { !root.is_dir() || fs::metadata(root.join(STOP)).and_then(|m| m.modified()).is_ok_and(|t| t.elapsed().is_ok_and(|e| e < Duration::from_secs(120))) }

pub const TIDY: &str = "tidy-store";

/// No window, and only the time that nobody else wants.
pub fn low(c: &mut Command) -> &mut Command {
    #[cfg(windows)]
    { use std::os::windows::process::CommandExt; const NO_WINDOW: u32 = 0x0800_0000; const IDLE: u32 = 0x40; c.creation_flags(NO_WINDOW | IDLE); }
    c
}

/// What [`start`] says to the process it starts. Who starts the work by hand wants it now and does not wait for builds, as if they had never ended ([`PATIENCE`]). What makes
/// files smaller is left out then: it reads and writes gigabytes, and the builds wait for the drive.
pub const BESIDE: &str = "beside";

/// The work itself, in a process of its own.
pub fn work(root: &Path, beside: bool) {
    loop {
        let Ok(alone) = worker(root) else { return };
        // A call that looks whether somebody works here holds it for a moment.
        if !(0..10).any(|i| { if i > 0 { std::thread::sleep(Duration::from_millis(20)); } alone.try_lock().is_ok() }) { return; }
        let _ = fs::remove_file(root.join("new"));
        // Copies of other versions.
        let me = std::env::current_exe().ok();
        for e in fs::read_dir(std::env::temp_dir()).into_iter().flatten().filter_map(Result::ok).filter(|e| e.file_name().to_string_lossy().starts_with(TOOL)) { if me.as_ref() != Some(&e.path()) { let _ = fs::remove_file(e.path()); } }
        let until = Instant::now() + if beside { PATIENCE } else { Duration::ZERO };
        // First, because somebody may be editing: the next link is shorter then.
        let quiet = crate::inplace::Quiet { until, is_stopped: &|| is_stopped(root), low: &|c| { low(c); } };
        crate::inplace::prepare_waiting(&super::users::folders(root), &quiet);
        crate::ahead::make_waiting(root, &super::users::folders(root), &quiet, false);
        wait(root, until);
        let tidied = tidy(root, beside, until);
        if is_stopped(root) { return; }
        // What somebody came in between of. As the last, because it waits longer and longer, and nothing else shall wait for it.
        crate::ahead::make_waiting(root, &super::users::folders(root), &quiet, true);
        // Something is left, and a build that comes later takes it up. Whatever was built meanwhile waits for that one, too, or this would never end.
        if !matches!(tidied, Tidied::All) { let _ = crate::state::mark(&root.join("new")); }
        drop(alone);
        if matches!(tidied, Tidied::Part) || matches!(tidied, Tidied::Rests) || !root.join("new").is_file() { return; }
    }
}

/// How far the tidying came.
enum Tidied { All, Part, /** It is too early for the next time. */ Rests }

/// What is done one after the other. Those for a target folder come once for each.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Step { Settle, HandOver, Once, Old, Tighten, Compress, Versions, Thin, Sweep }

/// Tidies the store and the target folders, for a few minutes at most when it runs beside builds. Each step looks for what is left of it, so one that was cut off goes on where it was.
fn tidy(root: &Path, beside: bool, until: Instant) -> Tidied {
    if beside && fs::metadata(root.join(RESTS)).and_then(|m| m.modified()).is_ok_and(|t| t > std::time::SystemTime::now() && t.elapsed().is_err_and(|e| e.duration() <= LIMIT * REST)) { return Tidied::Rests; }
    let folders: BTreeSet<PathBuf> = super::users::folders(root).into_iter().collect();
    let each = |s: Step, name: &str| folders.iter().map(|f| (format!("{name} {}", f.display()), s, Some(f))).collect::<Vec<_>>();
    let one = |s: Step, name: &str| vec![(name.to_owned(), s, None)];
    let steps = [one(Step::Settle, "settle"), one(Step::HandOver, "hand over"), one(Step::Once, "once"), each(Step::Old, "old"), one(Step::Tighten, "tighten"), one(Step::Compress, "compress"),
        each(Step::Versions, "versions"), each(Step::Thin, "thin"), one(Step::Sweep, "sweep")].concat();
    let place = root.join(PLACE);
    // Whoever tidies by hand does all of it, and so does the next one when the folder it stopped at is gone.
    let first = fs::read_to_string(&place).ok().filter(|_| beside).and_then(|p| steps.iter().position(|s| s.0 == p)).unwrap_or(0);
    let (begun, waited, most) = (Instant::now(), std::cell::Cell::new(Duration::ZERO), most());
    let quiet_again = || { let t = Instant::now(); let is = wait(root, until); waited.set(waited.get() + t.elapsed()); is };
    let took = || begun.elapsed().saturating_sub(waited.get());
    let is_over = || is_stopped(root) || beside && took() >= most;
    let pause = || if is_busy(root) { quiet_again(); };
    // The same, and whether there is quiet now.
    let calm = || !is_over() && (!is_busy(root) || quiet_again());
    let mut stopped = None;
    for (i, (name, step, folder)) in steps.iter().enumerate().skip(first) {
        pause();
        if is_stopped(root) { return Tidied::Part; }
        if i > first && is_over() { stopped = Some(name); break; }
        match (step, folder) {
            // There are such entries only after a first build, and then no link waits for anything.
            (Step::Settle, _) => super::later::settle(root, &pause, &is_over),
            (Step::HandOver, _) => super::shared::hand_over(root, &calm),
            // Programs whose link is long get their packages in one piece for the next edit. One that is begun is finished, unless a build comes: half of it is worth nothing.
            (Step::Once, _) => crate::once::make_waiting(root, &crate::once::Quiet { pause: &pause, is_busy: &|| is_busy(root) || is_stopped(root), is_stopped: &is_over, low: &|c| { low(c); } }),
            (Step::Old, Some(f)) => { super::old::leave(root, f, &is_over); super::old::forms(f, &is_over); }
            (Step::Tighten, _) => tighten(root, WORTH, &calm),
            (Step::Compress, _) => compress(root, WORTH, &calm),
            (Step::Versions, Some(f)) => compress_versions(f, &calm),
            // After somebody came in between it waits for a quiet moment.
            (Step::Thin, Some(f)) => { let came = std::cell::Cell::new(false); super::thin::thin(f, &|| if came.replace(true) { !is_over() && quiet_again() } else { calm() }, &|| is_busy(root), &crate::inplace::Quiet { until, is_stopped: &is_over, low: &|c| { low(c); } }); }
            (Step::Sweep, _) => {
                store::drop_unnamed(root);
                store::drop_unused(root);
                crate::next::sweep();
                crate::ahead::sweep(root);
                crate::once::sweep(root);
                store::shrink(root, store::budget());
            }
            (_, None) => {}
        }
        // The last one is always done to its end. One that had a whole run for itself makes room for the next, or the rest would never have its turn.
        if is_over() && i + 1 < steps.len() { stopped = steps.get(i + usize::from(i == first)).map(|s| &s.0); break; }
    }
    if is_stopped(root) { return Tidied::Part; }
    let took = took();
    if beside && took >= SHORT.min(most) { let _ = fs::File::create(root.join(RESTS)).and_then(|f| f.set_modified(std::time::SystemTime::now() + took.min(LIMIT) * REST)); }
    match stopped {
        Some(name) => { super::log(&format!("tidying stopped after {} s, it goes on with {name}", took.as_secs())); let _ = write_atomic(&place, name.as_bytes()); Tidied::Part }
        None => { let _ = fs::remove_file(&place); if first == 0 { Tidied::All } else { Tidied::Part } }
    }
}

/// Until no build has run for a moment. `false`: one still runs, or somebody wants the work to end.
fn wait(root: &Path, until: Instant) -> bool {
    let mut since = Instant::now();
    while since.elapsed() < QUIET && Instant::now() < until && !is_stopped(root) {
        std::thread::sleep(Duration::from_millis(250));
        if is_busy(root) { since = Instant::now(); }
    }
    !is_stopped(root) && (since.elapsed() >= QUIET || !is_building(root))
}

struct New { id: String, bytes: u64, disk: u64, files: Vec<(PathBuf, u64)> }

/// Everything below an entry; files worth the work on their own.
fn look(dir: &Path, new: &mut New) {
    for e in fs::read_dir(dir).into_iter().flatten().filter_map(Result::ok) {
        let Ok(m) = e.metadata() else { continue };
        if m.is_dir() { look(&e.path(), new); continue; }
        let disk = ravust_os::size_on_disk(&e.path()).unwrap_or(m.len());
        new.bytes += store::packed(&e.path()).unwrap_or(m.len());
        new.disk += disk;
        if m.len() >= SMALL && disk >= m.len() && store::packed(&e.path()).is_none() && !store::is_note(&e.file_name()) { new.files.push((e.path(), m.len())); }
    }
}

/// A library that no target folder has as a link is packed after this time without use.
const COLD: Duration = Duration::from_secs(24 * 3600);

/// Packs the libraries that are written anew for every checkout, and those that nobody has a link to any more. This makes them several
/// times smaller than Windows can, but they have to be unpacked before anybody can read them.
pub fn tighten(root: &Path, worth: u64, calm: &dyn Fn() -> bool) {
    let mut done = sizes(root);
    for e in fs::read_dir(root.join(store::THAWED)).into_iter().flatten().filter_map(Result::ok).filter(|e| store::is_mine(&e.file_name())) { done.remove(&*e.file_name().to_string_lossy()); let _ = fs::remove_file(e.path()); }
    let mut new: Vec<(String, Vec<(PathBuf, bool)>)> = Vec::new();
    let mut bytes = 0;
    for (used, _, dir) in store::entries(root) {
        let Some(id) = dir.file_name().and_then(|n| n.to_str()).filter(|_| store::is_sealed(&dir)) else { continue };
        if done.get(id).is_some_and(|s| s.tight) { continue; }
        let (shared, unused) = (store::shared(&dir), used.elapsed().is_ok_and(|a| a >= COLD));
        let files: Vec<(PathBuf, bool)> = fs::read_dir(&dir).into_iter().flatten().filter_map(Result::ok).filter(|e| e.path().extension().is_some_and(|x| x == "rlib" || x == "o")).filter_map(|e| {
            let lasting = shared.iter().any(|s| *s == *e.file_name().to_string_lossy());
            let size = e.metadata().ok()?.len();
            if size < SMALL || lasting && !(unused && ravust_os::links(&e.path()) == Some(1)) || store::packed(&e.path()).is_some() { return None; }
            bytes += size;
            Some((e.path(), lasting))
        }).collect();
        if !files.is_empty() { new.push((id.to_owned(), files)); }
    }
    if bytes < worth { return; }
    for (id, files) in new {
        for (f, lasting) in files {
            if !calm() || is_stopped(root) { return; }
            // What cannot be packed is compressed like the rest.
            if let Ok(data) = fs::read(&f) && let Ok(Some(small)) = super::squeeze::pack(&data) { let _ = store::replace(root, &f, &small, lasting); }
        }
        let mut now = New { bytes: 0, disk: 0, files: Vec::new(), id };
        look(&store::entry(root, &now.id), &mut now);
        // The other files of the entry still have to be compressed.
        if now.bytes > 0 && now.files.is_empty() { done.insert(now.id, Size { bytes: now.bytes, disk: now.disk, tight: true }); } else { done.remove(&now.id); }
        if let Ok(text) = serde_json::to_vec(&done) { let _ = write_atomic(&root.join("packed.json"), &text); }
    }
}

/// Compresses the entries that are not on the list yet, when they have at least `worth` bytes. `calm` is called between two steps, and without quiet
/// the rest is left for the next time.
pub fn compress(root: &Path, worth: u64, calm: &dyn Fn() -> bool) {
    let mut done = sizes(root);
    let there: BTreeSet<String> = store::entries(root).into_iter().filter(|e| store::is_sealed(&e.2)).filter_map(|e| Some(e.2.file_name()?.to_str()?.to_owned())).collect();
    done.retain(|id, _| there.contains(id));
    let mut new: Vec<New> = there.into_iter().filter(|id| !done.contains_key(id)).map(|id| {
        let mut n = New { bytes: 0, disk: 0, files: Vec::new(), id };
        look(&store::entry(root, &n.id), &mut n);
        n
    }).collect();
    if new.iter().flat_map(|n| &n.files).map(|f| f.1).sum::<u64>() < worth { return; }
    // A big entry takes more than one command, a command takes many small entries.
    let (mut list, mut bytes, mut letters, mut whole): (Vec<PathBuf>, u64, usize, Vec<New>) = Default::default();
    let mut step = |list: &mut Vec<PathBuf>, whole: &mut Vec<New>| {
        if !list.is_empty() { if !calm() || is_stopped(root) { list.clear(); whole.clear(); return; } press(list); list.clear(); }
        for n in whole.drain(..) {
            let mut now = New { bytes: 0, disk: 0, files: Vec::new(), id: n.id };
            look(&store::entry(root, &now.id), &mut now);
            // Somebody may have removed it in between.
            if now.bytes > 0 { done.insert(now.id, Size { bytes: now.bytes, disk: now.disk, tight: false }); }
        }
        if let Ok(text) = serde_json::to_vec(&done) { let _ = write_atomic(&root.join("packed.json"), &text); }
    };
    for n in &mut new {
        for (f, size) in n.files.drain(..) {
            if bytes + size > STEP.0 || letters + f.as_os_str().len() + 3 > STEP.1 { step(&mut list, &mut whole); (bytes, letters) = (0, 0); }
            bytes += size;
            letters += f.as_os_str().len() + 3;
            list.push(f);
        }
        whole.push(New { id: n.id.clone(), bytes: 0, disk: 0, files: Vec::new() });
    }
    step(&mut list, &mut whole);
}

/// Earlier states of the project's crates (`versions.rs`). A file there with one name is used by nobody until its state comes back, and
/// then the compressed one is as good. What was typed over a moment ago is mostly gone again before the work would be worth it.
fn compress_versions(profile: &Path, calm: &dyn Fn() -> bool) {
    let old = |p: &Path| fs::metadata(p).and_then(|m| m.modified()).is_ok_and(|t| t.elapsed().is_ok_and(|e| e > Duration::from_secs(600)));
    let below = |d: &Path| fs::read_dir(d).into_iter().flatten().filter_map(Result::ok).map(|e| e.path()).collect::<Vec<_>>();
    for state in below(&profile.join(crate::name::FOLDER).join(crate::versions::FOLDER)).into_iter().filter(|d| old(&d.join("look"))) {
        let files: Vec<PathBuf> = below(&state).into_iter().chain(below(&state.join("objects"))).filter(|f| {
            let size = fs::metadata(f).ok().filter(fs::Metadata::is_file).map_or(0, |m| m.len());
            size >= SMALL && ravust_os::links(f) == Some(1) && ravust_os::size_on_disk(f).is_some_and(|d| d >= size)
        }).collect();
        for part in files.chunks(60) { if !calm() { return; } press(part); }
    }
}

/// Windows' own tool, with a method that every reader gets the plain file from. Its smallest one (`lzx`) takes ten times the work for a
/// quarter less, most of it in a process that is not ours, so that nobody sees whose it is. A file that is small already is not touched,
/// also when an earlier version of this tool used the other method. One that cannot be taken stays as it is.
#[cfg(windows)]
pub fn compact(files: &[PathBuf]) -> Option<Command> {
    let mut c = Command::new(PathBuf::from(std::env::var_os("SystemRoot")?).join("System32").join("compact.exe"));
    c.args(["/c", "/i", "/a", "/exe:xpress16k"]).args(files).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    Some(c)
}

#[cfg(not(windows))]
pub fn compact(_: &[PathBuf]) -> Option<Command> { None }

/// A folder for a test of compressed files. Not every drive can hold them, so there are two to choose from. What Windows' tool says goes past the test runner, which shows nothing of a test that is good.
#[cfg(all(test, windows))]
#[allow(clippy::unwrap_used)]
pub fn folder_to_press(name: &str) -> Option<PathBuf> {
    let mut said = String::new();
    let found = [std::env::temp_dir(), PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap()).join("Temp")].into_iter().map(|d| d.join(format!("{}-{name}-{}", crate::name::NAME, std::process::id()))).find(|dir| {
        let (file, text) = (dir.join("probe"), b"the same words over and over ".repeat(9000));
        let _ = fs::remove_dir_all(dir);
        fs::create_dir_all(dir).unwrap();
        fs::write(&file, &text).unwrap();
        let o = compact(std::slice::from_ref(&file)).unwrap().stdout(Stdio::piped()).stderr(Stdio::piped()).output().unwrap();
        let small = ravust_os::size_on_disk(&file).unwrap() < text.len() as u64 / 2;
        fs::remove_file(&file).unwrap();
        if small { return true; }
        fs::remove_dir_all(dir).unwrap();
        let ask = format!("Get-Volume -FilePath '{}' | Format-List DriveLetter,FileSystem,FileSystemType,DriveType", dir.parent().unwrap().display());
        let drive = Command::new("powershell").args(["-NoProfile", "-Command", &ask]).stdin(Stdio::null()).output().unwrap();
        let words = |b: &[u8]| String::from_utf8_lossy(b).split_whitespace().collect::<Vec<_>>().join(" ");
        said += &format!(" {} compresses nothing. compact.exe: {} {} The drive: {} {}", dir.display(), words(&o.stdout), words(&o.stderr), words(&drive.stdout), words(&drive.stderr));
        false
    });
    if !said.is_empty() {
        let what = found.as_ref().map_or_else(|| "NOT TESTED".to_owned(), |d| format!("TESTED ELSEWHERE, in {}", d.display()));
        std::io::Write::write_all(&mut std::io::stderr(), format!("{what}:{said}\n").as_bytes()).unwrap();
    }
    found
}

fn press(files: &[PathBuf]) { if let Some(mut c) = compact(files) && let Ok(mut child) = low(&mut c).spawn() { ravust_os::after_others(&child); let _ = child.wait(); } }

#[cfg(all(test, windows))]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn earlier_states_of_a_crate() {
        let Some(profile) = folder_to_press("states") else { return };
        let all = profile.join(crate::name::FOLDER).join(crate::versions::FOLDER);
        let text = b"the same words over and over ".repeat(9000);
        for (state, minutes) in [("a@1-2-3", 11), ("b@1-2-3", 1)] {
            fs::create_dir_all(all.join(state).join("objects")).unwrap();
            for f in ["first.rlib", "objects/x.o", "used.rlib", "look"] { fs::write(all.join(state).join(f), &text).unwrap(); }
            fs::hard_link(all.join(state).join("used.rlib"), profile.join(format!("{}.rlib", &state[..1]))).unwrap();
            fs::File::options().write(true).open(all.join(state).join("look")).unwrap().set_modified(std::time::SystemTime::now() - Duration::from_secs(minutes * 60)).unwrap();
        }
        let small = |f: &str| ravust_os::size_on_disk(&all.join(f)).unwrap() < text.len() as u64 / 4;
        compress_versions(&profile, &|| true);
        let found = ["a@1-2-3/first.rlib", "a@1-2-3/objects/x.o", "a@1-2-3/used.rlib", "b@1-2-3/first.rlib"].map(small);
        let same = fs::read(all.join("a@1-2-3/first.rlib")).unwrap() == text;
        fs::remove_dir_all(&profile).unwrap();
        assert_eq!(found, [true, true, false, false], "only what is old and has one name");
        assert!(same);
    }
}
