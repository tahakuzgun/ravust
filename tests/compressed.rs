//! Earlier states of a crate are compressed after a build, and come back as they were.
#![allow(clippy::unwrap_used, clippy::panic, clippy::expect_used)]
#![cfg(windows)]
mod pressed;
#[allow(dead_code)]
mod small;

use small::Project;
use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::time::{Duration, SystemTime};

/// A target folder with this many large objects, and whether an object is compressed.
fn with_objects(top: &std::path::Path, name: &str, many: u32, size: usize) -> (Project, Vec<PathBuf>) {
    let p = Project::below(top, name, "a", "pub fn n() -> u32 { 1 }\n", "pub fn show() -> String { base::n().to_string() }\n", &[]);
    p.build(true);
    let dir = p.root.join("with/debug/incremental/other-1/s-1");
    fs::create_dir_all(&dir).unwrap();
    let files: Vec<PathBuf> = (0..many).map(|i| dir.join(format!("{i}.o"))).collect();
    for (i, f) in files.iter().enumerate() { fs::write(f, text(i, size)).unwrap(); }
    (p, files)
}
fn text(i: usize, size: usize) -> Vec<u8> { format!("{i} the same words over and over ").into_bytes().into_iter().cycle().take(size).collect() }
fn is_small(f: &PathBuf) -> bool { ravust_os::size_on_disk(f).unwrap() < fs::metadata(f).unwrap().len() / 2 }
/// What every call of a build holds for as long as it runs.
fn a_build(p: &Project) -> fs::File { let f = fs::File::options().create(true).write(true).truncate(false).open(p.store.join("busy")).unwrap(); f.lock_shared().unwrap(); f }
fn tidy(p: &Project) -> Command { fs::write(p.store.join("new"), "").unwrap(); let mut c = Command::new(env!("CARGO_BIN_EXE_ravust")); c.arg("tidy-store").arg(&p.store); c }

/// Somebody builds in another folder and never ends. The folder stays as it is, and the work ends.
#[test]
fn nothing_is_compressed_while_somebody_builds() {
    let Some(top) = pressed::folder("busy") else { return };
    let (p, files) = with_objects(&top, "busy", 3, 8 << 20);
    let build = a_build(&p);
    assert!(tidy(&p).status().unwrap().success());
    assert!(!files.iter().any(is_small), "compressed beside a build that runs");
    drop(build);
    assert!(tidy(&p).status().unwrap().success());
    assert!(files.iter().all(is_small), "nobody builds, and still not compressed");
}

/// A build begins in another folder in the middle of the work.
#[test]
fn a_build_that_begins_ends_the_compressing() {
    let Some(top) = pressed::folder("begins") else { return };
    let (p, files) = with_objects(&top, "begins", 24, 16 << 20);
    let mut work = tidy(&p).spawn().unwrap();
    while !files.iter().any(is_small) { assert!(work.try_wait().unwrap().is_none(), "nothing was compressed"); std::thread::sleep(Duration::from_millis(2)); }
    let build = a_build(&p);
    assert!(work.wait().unwrap().success());
    let done = files.iter().filter(|f| is_small(f)).count();
    drop(build);
    assert!(done < files.len(), "all {done} were compressed beside the build");
    for (i, f) in files.iter().enumerate() { assert!(fs::read(f).unwrap() == text(i, 16 << 20), "{} is another one", f.display()); }
}

fn below(d: PathBuf) -> Vec<PathBuf> { fs::read_dir(d).into_iter().flatten().map(|e| e.unwrap().path()).collect() }

#[test]
fn a_compressed_state_comes_back() {
    let Some(top) = pressed::folder("states") else { return };
    let many: String = (0..800).map(|i| format!("#[derive(Debug, Clone, PartialEq, Default)] pub struct S{i} {{ pub a: u32, pub b: Option<String> }}\n")).collect();
    let text = |n: &str| format!("{many}pub fn number() -> u32 {{ {n} }}\npub fn words<T: std::fmt::Debug>(t: T) -> String {{ format!(\"{{t:?}} {n}\") }}\n#[inline] pub fn quick() -> u32 {{ {n} }}\n");
    let p = Project::below(&top, "compressed", "a", &text("1"), "pub fn show() -> String { format!(\"{} {} {} {:?}\", base::number(), base::words(1u8), base::quick(), base::S7::default()) }\n", &[]);
    let mut bad = Vec::new();
    p.says("1 1 1 1 S7 { a: 0, b: None }", &mut bad, "first");
    for n in ["2", "3"] { p.write("base/src/lib.rs", &text(n)); p.says(&format!("{n} 1 {n} {n} S7 {{ a: 0, b: None }}"), &mut bad, n); }
    let states = below(p.root.join("with/debug/.ravust/versions"));
    assert!(states.len() >= 2, "{states:?}");
    // As if they had been there for a while.
    for s in &states { fs::File::options().write(true).open(s.join("look")).unwrap().set_modified(SystemTime::now() - Duration::from_secs(3600)).unwrap(); }
    let small = || states.iter().flat_map(|s| below(s.clone()).into_iter().chain(below(s.join("objects")))).filter(|f| fs::metadata(f).is_ok_and(|m| m.is_file() && ravust_os::size_on_disk(f).is_some_and(|d| d < m.len() / 4 * 3))).count();
    let before = small();
    fs::write(p.store.join("new"), "").unwrap();
    assert!(Command::new(env!("CARGO_BIN_EXE_ravust")).arg("tidy-store").arg(&p.store).status().unwrap().success());
    assert!(small() > before + 1, "{before} and {} files are compressed", small());
    // Back, forth, an edit on top of a compressed state, and back again.
    for n in ["1", "3", "2", "1", "4", "1", "2"] {
        p.write("base/src/lib.rs", &text(n));
        p.says(&format!("{n} 1 {n} {n} S7 {{ a: 0, b: None }}"), &mut bad, &format!("to {n}"));
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}
