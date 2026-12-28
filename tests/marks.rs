//! Empty files whose time says when something was done. Writing nothing into a file that is empty already does not change its time.
#![allow(clippy::unwrap_used, clippy::panic, clippy::expect_used)]
#![cfg(windows)]

mod small;
use small::Project;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

const DAY: Duration = Duration::from_secs(24 * 3600);

fn project(name: &str) -> Project {
    let mut p = Project::new(name, "a", "pub fn n() -> u32 { 1 }\n", "pub fn show() -> String { base::n().to_string() }", &[]);
    // The build leaves the work after it, and does not start it.
    p.env.push(("RAVUST_COLD_PACK", "later".into()));
    p
}
fn age(file: &Path) -> Duration { std::fs::metadata(file).unwrap().modified().unwrap().elapsed().unwrap_or_default() }
fn make_old(file: &Path) { std::fs::File::options().write(true).open(file).unwrap().set_modified(SystemTime::now() - 2 * DAY).unwrap(); assert!(age(file) > DAY); }
/// An edit, and a crate that this folder has not built yet: the notes in the store are tidied after such a one, not after an edit of a crate that is known.
fn change(p: &Project, n: u32) {
    p.write("base/src/lib.rs", &format!("pub fn n() -> u32 {{ {n} }}\npub fn new_{n}() {{}}\n"));
    p.write(&format!("more_{n}/Cargo.toml"), &format!("[package]\nname = \"more_{n}\"\nversion = \"0.1.0\"\nedition = \"2021\"\n"));
    p.write(&format!("more_{n}/src/lib.rs"), "pub fn more() {}\n");
}

#[test]
fn what_is_done_once_a_day_is_not_done_for_every_crate() {
    let p = project("marks-once");
    assert_eq!(p.build(true).0, "1");
    let marks: Vec<PathBuf> = [p.store.join("tidied"), p.store.join("later").join("tidied")].into_iter().filter(|m| m.is_file()).collect();
    assert!(marks.contains(&p.store.join("tidied")), "the first build tidies the store");
    for m in &marks { make_old(m); }
    change(&p, 2);
    assert_eq!(p.build(true).0, "2");
    let old: Vec<_> = marks.iter().filter(|m| age(m) > DAY).collect();
    assert!(old.is_empty(), "still as old as before: {old:?}");
}

#[test]
fn nobody_waits_for_the_tidying_of_another_one() {
    let p = project("marks-wait");
    assert_eq!(p.build(true).0, "1");
    make_old(&p.store.join("tidied"));
    // Somebody tidies all the time.
    let other = std::fs::File::options().write(true).open(p.store.join("shrink")).unwrap();
    other.lock().unwrap();
    change(&p, 2);
    let (mut cargo, begun) = (p.start(), Instant::now());
    let done = loop {
        if let Some(s) = cargo.try_wait().unwrap() { break Some(s); }
        if begun.elapsed() > Duration::from_secs(60) { break None; }
        std::thread::sleep(Duration::from_millis(50));
    };
    // The calls that wait go on now, and cargo ends by itself.
    drop(other);
    if done.is_none() { cargo.wait().unwrap(); }
    assert!(done.is_some_and(|s| s.success()), "the build waited for the lock");
    assert_eq!(p.build(true).0, "2");
}
