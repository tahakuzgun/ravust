//! Keeps target folders small. What the compiler made lies there for days and is read now and then: libraries, metadata, objects, debug
//! information and rustc's own notes for the next edit. When no build runs, Windows compresses them with a method that costs almost nothing.
//! They keep their name, content, times and links, and every program reads them as before.
//!
//! The debug information of a package's macro goes, as it does in every folder that takes the macro from the store: cargo does not ask for
//! it, and only the backtrace of a macro that fails would read it.
//!
//! Not taken: programs (somebody may hand them on) and what the linker works on in place, because Windows unpacks a file as a whole when
//! somebody opens it for writing. An edit takes as long with small files as with plain ones.

use crate::inplace::{is_building, watched, Quiet, Watch};
use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

const KINDS: &[&str] = &["rlib", "rmeta", "o", "bin", "pdb", "lib", "a", "dll"];
/// Less than this in one target folder waits for the next time.
const WORTH: u64 = 16 << 20;
/// Bytes and letters of one command.
const PART: (u64, usize) = (64 << 20, 24_000);
/// Lies in our folder when the drive cannot do it.
const PLAIN: &str = "plain";

/// Files of these kinds that the compiler made in this profile's folder, with their size.
fn files(profile: &Path) -> Vec<(PathBuf, u64)> {
    fn walk(dir: &Path, to: &mut Vec<(PathBuf, u64)>) {
        for e in fs::read_dir(dir).into_iter().flatten().filter_map(Result::ok) {
            // A link to a folder is none, so nothing outside is touched.
            let (path, Ok(kind)) = (e.path(), e.file_type()) else { continue };
            if kind.is_dir() { if e.file_name() != "inplace" { walk(&path, to); } continue; }
            if !kind.is_file() || !path.extension().and_then(|x| x.to_str()).is_some_and(|x| KINDS.contains(&x)) { continue; }
            if path.extension().is_some_and(|x| x == "dll") && !of_package(&path) { continue; }
            if let Ok(m) = e.metadata() && m.len() >= super::pack::SMALL { to.push((path, m.len())); }
        }
    }
    let mut all = Vec::new();
    for d in ["deps", "examples", "build", "incremental", crate::name::FOLDER] { walk(&profile.join(d), &mut all); }
    all
}

/// Did rustc make this file from a package of a registry? It has written beside it what it was made from.
fn of_package(file: &Path) -> bool {
    fs::read_to_string(file.with_extension("d")).ok().and_then(|l| source(&l)).is_some_and(|s| super::store::is_package(&s))
}

/// The first file that something was made from, without its ending.
fn source(list: &str) -> Option<PathBuf> { list.lines().next()?.split_once(".d: ").map(|(_, from)| from.split(".rs").next().unwrap_or_default().replace("\\ ", " ").into()) }

/// The same for what lies in the folder of one of cargo's units.
pub fn source_of(out: &Path) -> Option<PathBuf> {
    let list = fs::read_dir(out).ok()?.filter_map(Result::ok).map(|e| e.path()).find(|f| f.extension().is_some_and(|x| x == "d"))?;
    source(&fs::read_to_string(list).ok()?)
}

/// Debug information of the macros and build scripts of packages. A library that programs load has it too, and cargo gives that a second name beside them.
fn needless(profile: &Path) -> Vec<PathBuf> {
    // rustc writes a script's list under the name with the hash, and all of this is in the folder of one unit.
    let of_script = |f: &Path| f.file_stem().is_some_and(|n| n.to_string_lossy().starts_with("build_script_")) && f.parent().is_some_and(|d| d.file_name().is_some_and(|n| n == "out") && source_of(d).is_some_and(|s| super::store::is_package(&s)));
    files(profile).into_iter().map(|f| f.0).filter(|f| f.extension().is_some_and(|x| x == "pdb") && ravust_os::links(f) == Some(1) && (f.with_extension("dll").is_file() && of_package(f) || of_script(f))).collect()
}

/// The files that are to be compressed now.
fn left(profile: &Path) -> Vec<(PathBuf, u64)> {
    // The linker changes the debug information in our folder in place, and cargo's is a second name of the same file.
    let stamp = |f: &Path| crate::state::stamp(f);
    let patched: BTreeSet<(u64, u128)> = fs::read_dir(profile.join(crate::name::FOLDER)).into_iter().flatten().filter_map(Result::ok).flat_map(|e| fs::read_dir(e.path().join("inplace")).into_iter().flatten().filter_map(Result::ok)).filter(|e| e.path().extension().is_some_and(|x| x == "pdb")).filter_map(|e| stamp(&e.path())).collect();
    files(profile).into_iter().filter(|(f, size)| {
        if f.extension().is_some_and(|e| e == "pdb") && stamp(f).is_none_or(|s| patched.contains(&s)) { return false; }
        ravust_os::size_on_disk(f).is_some_and(|d| d >= *size)
    }).collect()
}

/// Bytes that the files of this profile's folder take less than they hold.
pub fn saved(profile: &Path) -> u64 {
    // A file with several names is counted once in all.
    files(profile).iter().filter_map(|(f, size)| { let less = size.saturating_sub(ravust_os::size_on_disk(f)?); (less > 0).then(|| less / u64::from(ravust_os::links(f).unwrap_or(1).max(1))) }).sum()
}

fn is_off() -> bool { std::env::var_os(var!("SMALL_TARGET")).is_some_and(|v| v == "0") }

/// Compresses what is there, only while nobody builds, in this folder or in another one: all of them share the drive. It ends at once when a build comes, and begins again when that one is over, a few
/// times at most. `calm` waits for a quiet moment and says whether there is one; without it the folder stays as it is. `is_busy`: does anybody build?
pub fn thin(profile: &Path, calm: &dyn Fn() -> bool, is_busy: &dyn Fn() -> bool, quiet: &Quiet<'_>) {
    let plain = profile.join(crate::name::FOLDER).join(PLAIN);
    if is_off() || plain.exists() { return; }
    let comes = || (quiet.is_stopped)() || is_busy();
    let beside = Quiet { until: quiet.until, is_stopped: &comes, low: quiet.low };
    for _ in 0..5 {
        if !calm() { crate::cold::log(&format!("{}: not compressed, somebody builds", profile.display())); return; }
        while is_building(profile) { if (quiet.is_stopped)() || std::time::Instant::now() >= quiet.until { return; } std::thread::sleep(std::time::Duration::from_secs(1)); }
        let watch = Watch::over(profile);
        if watch.is_late { std::thread::sleep(std::time::Duration::from_secs(1)); continue; }
        for f in needless(profile) { let _ = fs::remove_file(f); }
        let left = left(profile);
        if left.iter().map(|f| f.1).sum::<u64>() < WORTH { return; }
        crate::cold::log(&format!("{}: compressing {} files", profile.display(), left.len()));
        if once(left, profile, &plain, &watch, &beside) || watch.is_cleaned() { return; }
    }
}

/// `false`: somebody came.
fn once(left: Vec<(PathBuf, u64)>, profile: &Path, plain: &Path, watch: &Watch, quiet: &Quiet<'_>) -> bool {
    let (mut part, mut bytes, mut letters, mut first): (Vec<PathBuf>, u64, usize, bool) = (Vec::new(), 0, 0, true);
    let all = left.len();
    for (i, (file, size)) in left.into_iter().enumerate() {
        bytes += size;
        letters += file.as_os_str().len() + 3;
        part.push(file);
        if bytes < PART.0 && letters < PART.1 && i + 1 < all { continue; }
        let Some(mut c) = super::pack::compact(&part) else { return true };
        (quiet.low)(&mut c);
        if watched(&mut c, "target folder", profile, watch, quiet, &|| !profile.is_dir()).is_none() { return false; }
        // A drive with another file system, or a Windows that is too old.
        if first && !part.iter().any(|f| fs::metadata(f).is_ok_and(|m| ravust_os::size_on_disk(f).is_some_and(|d| d < m.len()))) { if part.iter().any(|f| f.is_file()) { let _ = fs::write(plain, b""); } return true; }
        first = false;
        part.clear();
        (bytes, letters) = (0, 0);
    }
    true
}

#[cfg(all(test, windows))]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use std::time::Duration;

    fn quiet<'a>(is_stopped: &'a dyn Fn() -> bool) -> Quiet<'a> { Quiet { until: std::time::Instant::now() + Duration::from_secs(60), is_stopped, low: &|_| () } }

    /// What is taken and what not, and that nothing but the room on the disk is another one afterwards.
    #[test]
    fn only_what_the_compiler_made_and_nobody_works_on() {
        let Some(profile) = super::super::pack::folder_to_press("thin") else { return };
        let text = b"the same words over and over ".repeat(120_000);
        let yes = ["deps/libserde-1.rlib", "deps/libserde-1.rmeta", "deps/run_script-3.pdb", "incremental/other-2/s-1/dep-graph.bin", "incremental/other-2/s-1/a.o", ".ravust/other-2/first.rlib", ".ravust/versions/other-2@1-2-3/objects/a.o", "build/serde/11/out/libserde.rlib", "deps/app_two-5.pdb"];
        let no = ["deps/app-4.exe", "deps/app-4.pdb", "build/app/44/out/app.pdb", ".ravust/app-4/inplace/app.pdb", "deps/data.txt", "output.bin"].map(|f| f.replace(".ravust", crate::name::FOLDER));
        let yes = yes.map(|f| f.replace(".ravust", crate::name::FOLDER));
        for f in yes.iter().chain(&no) { fs::create_dir_all(profile.join(f).parent().unwrap()).unwrap(); fs::write(profile.join(f), &text).unwrap(); std::thread::sleep(Duration::from_millis(2)); }
        // One file that the linker changes, with the names that cargo wants.
        for f in ["deps/app-4.pdb", "build/app/44/out/app.pdb"] { fs::remove_file(profile.join(f)).unwrap(); fs::hard_link(profile.join(&no[3]), profile.join(f)).unwrap(); }
        // Two macros, one of a package and one of the project.
        for (name, from) in [("deps/macro-5", super::super::store::registry().unwrap().join("index/macro-1.0.0/src/lib.rs")), ("deps/mine-6", PathBuf::from("mine\\src\\lib.rs"))] {
            for e in ["dll", "pdb"] { fs::write(profile.join(name).with_extension(e), &text).unwrap(); }
            fs::write(profile.join(name).with_extension("d"), format!("C:\\x\\{name}.d: {}\n", from.display())).unwrap();
        }
        let look = |f: &String| { let m = fs::metadata(profile.join(f)).unwrap(); (m.len(), m.modified().unwrap(), m.created().unwrap(), fs::read(profile.join(f)).unwrap() == text) };
        let before: Vec<_> = yes.iter().map(look).collect();
        let small = |f: &String| ravust_os::size_on_disk(&profile.join(f)).unwrap() < text.len() as u64 / 2;
        thin(&profile, &|| true, &|| false, &quiet(&|| true));
        thin(&profile, &|| true, &|| true, &quiet(&|| false));
        thin(&profile, &|| false, &|| false, &quiet(&|| false));
        assert!(!yes.iter().chain(&no).all(small), "a build runs, and nothing is done to the end");
        thin(&profile, &|| true, &|| false, &quiet(&|| false));
        let (taken, not) = (yes.iter().filter(|f| !small(f)).collect::<Vec<_>>(), no.iter().filter(|f| small(f)).collect::<Vec<_>>());
        let there = |f: &str| profile.join(f).is_file();
        assert!(small(&"deps/macro-5.dll".into()) && !small(&"deps/mine-6.dll".into()) && !there("deps/macro-5.pdb") && there("deps/mine-6.pdb"));
        let after: Vec<_> = yes.iter().map(look).collect();
        let saved = saved(&profile);
        fs::remove_dir_all(&profile).unwrap();
        assert!(taken.is_empty() && not.is_empty(), "left out: {taken:?}, but taken: {not:?}");
        assert!(before == after && saved > 6 * text.len() as u64 / 2);
    }

    /// Ended at any moment, every file is whole.
    #[test]
    fn ended_in_the_middle() {
        let profile = std::env::temp_dir().join(format!("{}-thin-cut-{}", crate::name::NAME, std::process::id()));
        let _ = fs::remove_dir_all(&profile);
        fs::create_dir_all(profile.join("deps")).unwrap();
        let text = |i: u32| (0..1_500_000u32).flat_map(|n| (n / 7 ^ i).to_le_bytes()).collect::<Vec<u8>>();
        for i in 0..12 { fs::write(profile.join(format!("deps/lib{i}.rlib")), text(i)).unwrap(); }
        for step in 1..12u32 {
            let begun = std::time::Instant::now();
            let _ = once(left(&profile), &profile, &profile.join(PLAIN), &Watch::over(&profile), &quiet(&|| begun.elapsed() > Duration::from_millis(u64::from(step) * 15)));
            for i in 0..12 { assert!(fs::read(profile.join(format!("deps/lib{i}.rlib"))).unwrap() == text(i), "file {i}, step {step}"); }
        }
        fs::remove_dir_all(&profile).unwrap();
    }
}
