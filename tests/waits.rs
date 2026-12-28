//! Builds that want the same thing wait for each other. One that hangs must not hang the others.
#![allow(clippy::unwrap_used, clippy::panic, clippy::expect_used)]
#![cfg(windows)]

mod small;
use small::Project;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

fn below(dir: &Path) -> Vec<PathBuf> { std::fs::read_dir(dir).into_iter().flatten().filter_map(Result::ok).map(|e| e.path()).collect() }

/// The locks of everything the first build made are held, as if another build had stopped in the middle of its work, and the results are not there. A crate with a build script, two
/// libraries and a program.
#[test]
fn a_build_goes_on_when_another_one_hangs() {
    let mut p = Project::new("waits", "a", "include!(concat!(env!(\"OUT_DIR\"), \"/n.rs\"));\n", "pub fn show() -> String { base::n().to_string() }",
        &[("base/build.rs", "fn main() { println!(\"cargo::rerun-if-changed=build.rs\"); std::fs::write(std::path::Path::new(&std::env::var(\"OUT_DIR\").unwrap()).join(\"n.rs\"), \"pub fn n() -> u32 { 1 }\").unwrap(); }\n")]);
    p.env.push(("RAVUST_TEST_LIMIT", "300".into()));
    assert_eq!(p.build(true).0, "1");
    let locks: Vec<PathBuf> = below(&p.store.join("make")).into_iter().filter(|f| f.extension().is_some_and(|e| e == "lock")).collect();
    assert!(locks.len() > 2, "the first build has left its locks: {locks:?}");
    std::fs::remove_dir_all(p.store.join("entry")).unwrap();
    p.clean();
    let held: Vec<std::fs::File> = locks.iter().map(|f| { let f = std::fs::File::options().write(true).open(f).unwrap(); f.lock().unwrap(); f }).collect();
    let (mut cargo, begun) = (p.start(), Instant::now());
    let done = loop {
        if let Some(s) = cargo.try_wait().unwrap() { break Some(s); }
        if begun.elapsed() > Duration::from_secs(60) { break None; }
        std::thread::sleep(Duration::from_millis(50));
    };
    // Whoever waits still goes on now, so that nothing is left over.
    drop(held);
    if done.is_none() { cargo.wait().unwrap(); }
    assert!(done.is_some_and(|s| s.success()), "the build waited for the one that hangs");
    // `ravust why` reads it from there.
    let told = std::fs::read_to_string(p.root.join("with/debug/.ravust/log")).unwrap();
    assert!(told.lines().any(|l| l.starts_with(|c: char| c.is_ascii_hexdigit()) && l.contains("\tbase\t") && l.contains("went on alone")), "{told}");
    assert_eq!(p.both(), ("1".to_owned(), None));
}
