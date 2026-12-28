//! What the first build of a project leaves for the time after it: the entry in the store is made later, and nobody may notice.
#![allow(clippy::unwrap_used, clippy::panic, clippy::expect_used)]

mod small;
use small::Project;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

const BASE: &str = "pub fn word() -> &'static str { \"one\" }\npub fn twice<T: Clone>(t: &T) -> (T, T) { (t.clone(), t.clone()) }\n";
const MIDDLE: &str = "pub fn show() -> String { format!(\"{} {:?}\", base::word(), base::twice(&1)) }\n";

/// A checkout whose builds leave their work for later and do not start it.
/// `RAVUST_ONCE=0`: on a full computer the link of the example takes as long as that of a large program, and the work for those waits for every cargo.
fn first(name: &str) -> Project {
    let mut p = Project::new(name, "a", BASE, MIDDLE, &[]);
    p.env = vec![("RAVUST_COLD_PACK", "later".into()), ("RAVUST_ONCE", "0".into()), ("RAVUST_COLD_LOG", p.store.with_file_name("log").to_str().unwrap().into())];
    fs::create_dir_all(&p.store).unwrap();
    assert_eq!(p.build(true).0, "one (1, 1)");
    assert_eq!(notes(&p).len(), 3, "two libraries and the program are left for later");
    p
}
/// The same source in another folder. It does the work of the store itself.
fn second(name: &str, first: &Project) -> Project {
    let mut p = Project::new(name, "b", BASE, MIDDLE, &[]);
    p.env = first.env.iter().filter(|e| e.0 != "RAVUST_COLD_PACK").cloned().collect();
    p
}
fn list(dir: &Path) -> Vec<PathBuf> { fs::read_dir(dir).into_iter().flatten().map(|e| e.unwrap().path()).collect() }
fn notes(p: &Project) -> Vec<PathBuf> { list(&p.store.join("later").join("unit")) }
fn entries(p: &Project) -> usize { list(&p.store.join("entry")).iter().filter(|d| d.join("contents").is_file()).count() }
fn work(p: &Project) -> Command {
    let mut c = Command::new(env!("CARGO_BIN_EXE_ravust"));
    c.arg("tidy-store").arg(&p.store).envs(p.env.iter().map(|e| (e.0, &e.1))).env_remove("RAVUST_COLD_PACK").stdout(Stdio::null()).stderr(Stdio::null());
    c
}
/// Until everything that waits for this work is done.
fn finish(p: &Project) {
    let begun = Instant::now();
    let waiting = || notes(p).iter().any(|n| fs::read_to_string(n).is_ok_and(|t| t.contains("\"call\":{")));
    let mut here: Option<std::process::Child> = None;
    while waiting() {
        if let Some(code) = here.as_mut().and_then(|c| c.try_wait().unwrap()) { assert!(code.success()); here = None; }
        if here.is_none() { here = Some(work(p).spawn().unwrap()); }
        assert!(begun.elapsed() < Duration::from_secs(120), "it never ends");
        std::thread::sleep(Duration::from_millis(100));
    }
    // What it does after that is nobody's business here.
    if let Some(mut c) = here { let _ = c.kill(); c.wait().unwrap(); }
}
/// Everything comes from the store, and the program is right.
fn takes_all(p: &Project, what: &str) {
    let log = p.env.iter().find(|e| e.0 == "RAVUST_COLD_LOG").unwrap().1.clone();
    let _ = fs::remove_file(&log);
    assert_eq!(p.build(true).0, "one (1, 1)", "{what}");
    let said = fs::read_to_string(&log).unwrap();
    for l in ["base lib: taken", "middle lib: taken", "app program: linked from kept objects"] { assert!(said.contains(l), "{what}: no \"{l}\" in\n{said}"); }
}

#[test]
#[cfg_attr(not(windows), ignore = "not switched on there yet")]
fn the_work_after_the_build_makes_the_entries() {
    let a = first("later-work");
    assert_eq!(entries(&a), 0);
    finish(&a);
    assert_eq!((notes(&a).len(), entries(&a)), (0, 3), "{}", fs::read_to_string(a.store.with_file_name("log")).unwrap());
    // Nothing of the first folder is needed any more.
    fs::remove_dir_all(&a.root).unwrap();
    takes_all(&second("later-work", &a), "after the work");
}

/// Behind a macro that nobody knows every variable counts, also one that a build script has set. The work after the build runs without those, and with
/// others of its own.
#[test]
#[cfg_attr(not(windows), ignore = "not switched on there yet")]
fn variables_that_only_the_compiler_had() {
    let files = [
        ("known/Cargo.toml", "[package]\nname = \"known\"\nversion = \"0.1.0\"\nedition = \"2024\"\n[lib]\nproc-macro = true\n"),
        ("known/src/lib.rs", "#[proc_macro] pub fn one(_: proc_macro::TokenStream) -> proc_macro::TokenStream { \"\\\"one\\\"\".parse().unwrap() }\n"),
        ("base/Cargo.toml", "[package]\nname = \"base\"\nversion = \"0.1.0\"\nedition = \"2024\"\n[dependencies]\nknown = { path = \"../known\" }\n"),
        ("base/build.rs", "fn main() { println!(\"cargo::rerun-if-changed=build.rs\\ncargo::rustc-env=MADE_BY=script\"); }\n"),
    ];
    let base = BASE.replace("\"one\"", "known::one!()");
    let mut a = Project::new("later-variables", "a", &base, MIDDLE, &files);
    a.env = vec![("RAVUST_COLD_PACK", "later".into()), ("RAVUST_ONCE", "0".into()), ("RAVUST_COLD_LOG", a.store.with_file_name("log").to_str().unwrap().into())];
    fs::create_dir_all(&a.store).unwrap();
    assert_eq!(a.build(true).0, "one (1, 1)");
    assert!(work(&a).env("SOMEBODY_ELSE", "1").status().unwrap().success());
    assert!(notes(&a).is_empty(), "{:?}", notes(&a).iter().map(|n| fs::read_to_string(n).unwrap().chars().take(400).collect::<String>()).collect::<Vec<_>>());
    fs::remove_dir_all(&a.root).unwrap();
    let mut b = Project::new("later-variables", "b", &base, MIDDLE, &files);
    b.env = a.env.iter().filter(|e| e.0 != "RAVUST_COLD_PACK").cloned().collect();
    takes_all(&b, "after the work");
}

/// A crate with many below it has a call that is too long for Windows. Cargo writes it into a file and deletes that after the compiler.
#[test]
#[cfg_attr(not(windows), ignore = "not switched on there yet")]
fn a_call_that_comes_in_a_file() {
    let flags = format!("[build]\nrustflags = [{}]\n", (0..400).map(|i| format!("\"--cfg=a{i}{}\"", "_long".repeat(20))).collect::<Vec<_>>().join(", "));
    let files = [(".cargo/config.toml", flags.as_str()), ("Cargo.toml", "[workspace]\nresolver = \"3\"\nmembers = [\"app\", \"base\", \"middle\"]\n")];
    let mut a = Project::new("later-long", "a", BASE, MIDDLE, &files);
    a.env = vec![("RAVUST_COLD_PACK", "later".into()), ("RAVUST_ONCE", "0".into()), ("RAVUST_COLD_LOG", a.store.with_file_name("log").to_str().unwrap().into())];
    fs::create_dir_all(&a.store).unwrap();
    assert_eq!(a.build(true).0, "one (1, 1)");
    assert!(notes(&a).iter().all(|n| fs::metadata(n).unwrap().len() > 40_000), "the calls are short");
    assert!(work(&a).status().unwrap().success());
    assert_eq!((notes(&a).len(), entries(&a)), (0, 3), "{}", fs::read_to_string(a.store.with_file_name("log")).unwrap());
    fs::remove_dir_all(&a.root).unwrap();
    let mut b = Project::new("later-long", "b", BASE, MIDDLE, &files);
    b.env = a.env.iter().filter(|e| e.0 != "RAVUST_COLD_PACK").cloned().collect();
    takes_all(&b, "after the work");
}

#[test]
#[cfg_attr(not(windows), ignore = "not switched on there yet")]
fn another_checkout_does_not_wait_for_it() {
    let a = first("later-asked");
    takes_all(&second("later-asked", &a), "before the work");
}

#[test]
#[cfg_attr(not(windows), ignore = "not switched on there yet")]
fn stopped_between_note_and_entry() {
    let a = first("later-killed");
    // Stopped again and again, each time a little later.
    let mut left = Duration::from_millis(3000);
    while !notes(&a).is_empty() {
        let mut p = work(&a).spawn().unwrap();
        let begun = Instant::now();
        while begun.elapsed() < left && p.try_wait().unwrap().is_none() { std::thread::sleep(Duration::from_millis(5)); }
        let _ = p.kill();
        p.wait().unwrap();
        // What was begun has another name than what is finished.
        assert!(notes(&a).len() + entries(&a) >= 3, "a note went before its entry was there");
        for d in list(&a.store.join("make")) { if d.is_dir() { fs::write(d.join("half"), "x").unwrap(); } }
        left += Duration::from_millis(120);
        assert!(left < Duration::from_secs(60), "it never ends");
    }
    fs::remove_dir_all(&a.root).unwrap();
    takes_all(&second("later-killed", &a), "after it was stopped");
}

#[test]
#[cfg_attr(not(windows), ignore = "not switched on there yet")]
fn an_edit_comes_before_the_work() {
    let a = first("later-edit");
    a.change("base/src/lib.rs", "\"one\"", "\"two\"");
    assert_eq!(a.build(true).0, "two (1, 1)");
    let link_waits = || list(&a.root.join("with/debug/.ravust")).iter().any(|d| d.join("inplace/waiting.json").is_file());
    assert!(link_waits(), "this test needs a link that is to be prepared");
    // Somebody works in this folder all the time, as an editor that checks the source. Links are not prepared then, and that must not hold up
    // the entries. This test itself stands for that cargo.
    let cargo = fs::File::options().write(true).open(a.root.join("with/debug/.cargo-lock")).unwrap();
    cargo.lock().unwrap();
    finish(&a);
    assert!(link_waits(), "the entries came only after the link, which waits until no cargo works here");
    drop(cargo);
    let b = second("later-edit", &a);
    let (said, wrong) = b.both();
    assert_eq!((said.as_str(), wrong), ("one (1, 1)", None), "the old source must not get what the new one made");
    b.change("base/src/lib.rs", "\"one\"", "\"two\"");
    b.clean();
    let (said, wrong) = b.both();
    assert_eq!((said.as_str(), wrong), ("two (1, 1)", None));
}

/// Whoever did the work was ended before it was done: with the job of a cargo that was broken off, or by the system. A later build that has
/// nothing for the store itself starts it again.
#[test]
#[cfg_attr(not(windows), ignore = "not switched on there yet")]
fn a_build_starts_the_work_that_somebody_left() {
    let mut a = first("later-lost");
    let mark = a.store.join("new");
    assert!(mark.is_file(), "the example itself is wrong");
    fs::File::options().write(true).open(&mark).unwrap().set_modified(std::time::SystemTime::now() - Duration::from_secs(600)).unwrap();
    let temp = a.store.with_file_name("temp");
    fs::create_dir_all(&temp).unwrap();
    a.env.retain(|e| e.0 != "RAVUST_COLD_PACK");
    a.env.extend([("RAVUST_COLD_PACK", "beside".into()), ("RAVUST_NO_INPLACE", "1".into()), ("TMP", temp.to_str().unwrap().into()), ("TEMP", temp.to_str().unwrap().into())]);
    a.change("base/src/lib.rs", "\"one\"", "\"two\"");
    assert_eq!(a.build(true).0, "two (1, 1)");
    let begun = Instant::now();
    while mark.exists() { assert!(begun.elapsed() < Duration::from_secs(120), "nobody does the work"); std::thread::sleep(Duration::from_millis(100)); }
}
