//! `setup`, `why`, `status` and `remove` as a person uses them.
#![allow(clippy::unwrap_used, clippy::panic, clippy::expect_used)]

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

fn project(name: &str) -> PathBuf {
    let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    let _ = fs::remove_dir_all(&root);
    for (f, t) in [
        ("Cargo.toml", "[workspace]\nmembers = [\"low\", \"top\"]\nresolver = \"3\"\n"),
        ("low/Cargo.toml", "[package]\nname = \"low\"\nversion = \"0.1.0\"\nedition = \"2024\"\n"),
        ("low/src/lib.rs", "pub fn text() -> &'static str { \"one\" }\n"),
        ("top/Cargo.toml", "[package]\nname = \"top\"\nversion = \"0.1.0\"\nedition = \"2024\"\n[dependencies]\nlow = { path = \"../low\" }\n"),
        ("top/src/main.rs", "fn main() { println!(\"{}\", low::text()); }\n"),
    ] {
        fs::create_dir_all(root.join(f).parent().unwrap()).unwrap();
        fs::write(root.join(f), t).unwrap();
    }
    root
}

fn run(root: &Path, program: &str, args: &[&str]) -> (bool, String) {
    let o = Command::new(program).args(args).current_dir(root).env_remove("RUSTC_WRAPPER").env_remove("RUSTC_WORKSPACE_WRAPPER").env("CARGO_TARGET_DIR", root.join("target")).env("CARGO_HOME", root.join("home")).env("RAVUST_COLD_DIR", root.join("store")).output().unwrap();
    (o.status.success(), format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr)))
}

#[test]
#[cfg_attr(not(windows), ignore = "not switched on there yet")]
fn set_up_build_explain_remove() {
    let root = project("commands");
    let ravust = env!("CARGO_BIN_EXE_ravust");
    let file = root.join(".cargo/config.toml");
    let ok = |program: &str, args: &[&str]| { let (ok, text) = run(&root, program, args); assert!(ok, "{program} {args:?}\n{text}"); text };
    // What a project already has stays.
    fs::create_dir_all(root.join(".cargo")).unwrap();
    let before = "# ours\n[alias]\nb = \"build\"\n";
    fs::write(&file, before).unwrap();

    ok(ravust, &["setup", "--here"]);
    let after = fs::read_to_string(&file).unwrap();
    assert!(after.starts_with(before) && after.contains("rustc-wrapper"), "{after}");
    ok(ravust, &["setup", "--here"]);
    assert_eq!(after, fs::read_to_string(&file).unwrap(), "a second setup changes nothing");

    assert!(ok("cargo", &["run", "--offline"]).contains("one"));
    fs::write(root.join("low/src/lib.rs"), "pub fn text() -> &'static str { \"two\" }\n").unwrap();
    assert!(ok("cargo", &["run", "--offline"]).contains("two"));
    let why = ok(ravust, &["why"]);
    assert!(why.contains("low  Lib  compiled, interface kept") && why.contains("top  Linked  linked again"), "{why}");
    assert_eq!(why.lines().count(), 2, "only the last build\n{why}");
    let status = ok(ravust, &["status"]);
    assert!(status.starts_with("on for") && status.contains("2 crates"), "{status}");

    ok(ravust, &["remove", "--here"]);
    assert_eq!(before, fs::read_to_string(&file).unwrap());
    assert!(!root.join("target/debug/.ravust").exists());
    assert!(ok(ravust, &["status"]).starts_with("off for"));
    // Going on without it.
    fs::write(root.join("low/src/lib.rs"), "pub fn text() -> &'static str { \"three\" }\n").unwrap();
    assert!(ok("cargo", &["run", "--offline"]).contains("three"));
}

/// What cargo and rustc make of a project does not depend on whether the tool was ever there.
#[test]
#[cfg_attr(not(windows), ignore = "not switched on there yet")]
fn without_it_everything_is_as_before() {
    let root = project("before");
    let ravust = env!("CARGO_BIN_EXE_ravust");
    // Files of a build from nothing, by name. Without incremental compilation the same source gives the same bytes; what is linked holds
    // the time.
    let files = || {
        let _ = fs::remove_dir_all(root.join("target"));
        let o = Command::new("cargo").args(["build", "--offline"]).current_dir(&root).env_remove("RUSTC_WRAPPER").env("CARGO_INCREMENTAL", "0").env("CARGO_TARGET_DIR", root.join("target")).env("CARGO_HOME", root.join("home")).env("RAVUST_COLD_DIR", root.join("store")).output().unwrap();
        assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
        fn walk(d: &Path, all: &mut Vec<PathBuf>) { for e in fs::read_dir(d).unwrap().map(|e| e.unwrap().path()) { if e.is_dir() { walk(&e, all); } else { all.push(e); } } }
        let mut all = Vec::new();
        walk(&root.join("target"), &mut all);
        let mut list: Vec<(PathBuf, Vec<u8>)> = all.into_iter().map(|f| { let same = f.extension().is_some_and(|e| e == "rlib" || e == "rmeta" || e == "d"); let data = if same { fs::read(&f).unwrap() } else { Vec::new() }; (f, data) }).collect();
        list.sort();
        list
    };
    let names = |l: &[(PathBuf, Vec<u8>)]| l.iter().map(|f| f.0.clone()).collect::<Vec<_>>();
    let before = files();
    // Another project has the tool; this one has not.
    let other = project("before-other");
    assert!(run(&other, ravust, &["setup", "--here"]).0);
    let beside = files();
    assert_eq!(names(&before), names(&beside));
    assert!(before == beside && !root.join("store").exists());
    // On, used, and off again.
    assert!(run(&root, ravust, &["setup"]).0 && run(&root, "cargo", &["build", "--offline"]).0);
    assert!(root.join("target/debug/.ravust").is_dir());
    assert!(run(&root, ravust, &["setup", "--undo"]).0);
    let after = files();
    assert_eq!(names(&before), names(&after));
    assert!(before == after, "other bytes than before");
}

/// Once for the user, and every project has it.
#[test]
#[cfg_attr(not(windows), ignore = "not switched on there yet")]
fn set_up_for_every_project() {
    let root = project("everywhere");
    let ravust = env!("CARGO_BIN_EXE_ravust");
    fs::create_dir_all(root.join("home")).unwrap();
    fs::write(root.join("home/config.toml"), "[net]\nretry = 2\n").unwrap();
    // Not in a project: there is no Cargo.toml here.
    let ok = |at: &Path, program: &str, args: &[&str]| { let o = Command::new(program).args(args).current_dir(at).env_remove("RUSTC_WRAPPER").env("CARGO_TARGET_DIR", root.join("target")).env("CARGO_HOME", root.join("home")).env("RAVUST_COLD_DIR", root.join("store")).output().unwrap(); let text = format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr)); assert!(o.status.success(), "{program} {args:?}\n{text}"); text };
    ok(&root.join("home"), ravust, &["setup"]);
    assert!(!root.join(".cargo").exists());
    assert!(ok(&root, ravust, &["status"]).starts_with("on for"));
    assert!(ok(&root, "cargo", &["run", "--offline"]).contains("one") && root.join("target/debug/.ravust").is_dir());
    ok(&root, ravust, &["setup", "--undo"]);
    assert_eq!(fs::read_to_string(root.join("home/config.toml")).unwrap(), "[net]\nretry = 2\n");
    assert!(!root.join("target/debug/.ravust").exists());
}

#[test]
#[cfg_attr(not(windows), ignore = "not switched on there yet")]
fn another_wrapper_stays_in_the_chain() {
    let root = project("chain");
    let ravust = env!("CARGO_BIN_EXE_ravust");
    let file = root.join(".cargo/config.toml");
    fs::create_dir_all(root.join(".cargo")).unwrap();
    let before = "[build]\nrustc-wrapper = \"other-tool\"\njobs = 3\n";
    fs::write(&file, before).unwrap();
    assert!(run(&root, ravust, &["setup", "--here"]).0);
    let after = fs::read_to_string(&file).unwrap();
    assert!(after.contains("RAVUST_NEXT = \"other-tool\"") && after.contains("jobs = 3"), "{after}");
    assert!(run(&root, ravust, &["remove", "--here"]).0);
    assert_eq!(before, fs::read_to_string(&file).unwrap());
}

/// Two builds from the same terminal. Cargo gives the calls of both the same settings on Linux, and `why` took them for one.
#[test]
fn two_builds_are_two() {
    let root = project("two_builds");
    let ravust = env!("CARGO_BIN_EXE_ravust");
    let build = || { let o = Command::new("cargo").args(["build", "--offline"]).current_dir(&root).env("RUSTC_WRAPPER", ravust).env_remove("RUSTC_WORKSPACE_WRAPPER").env("CARGO_TARGET_DIR", root.join("target")).env("RAVUST_COLD_DIR", root.join("store")).output().unwrap(); assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr)); };
    let why = || { let (ok, text) = run(&root, ravust, &["why"]); assert!(ok, "{text}"); text };
    build();
    let first = why();
    assert_eq!(first.lines().count(), 2, "{first}");
    fs::write(root.join("top/src/main.rs"), "fn main() { println!(\"{} again\", low::text()); }\n").unwrap();
    build();
    let second = why();
    assert!(second.starts_with("top  ") && second.lines().count() == 1, "only the last build\n{second}");
}
