//! Going back to a state that was built before: another branch, or an edit that was taken back. Nothing may be compiled a second time,
//! and the program must be the one a build without the tool makes.
#![allow(clippy::unwrap_used, clippy::panic, clippy::expect_used)]

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

/// Each file in some versions. They differ in a hidden body, a signature, a generic body, an inline one, a constant, moved lines.
const LOW: [&str; 7] = [
    "pub fn plain() -> u32 { 1 }\npub fn wide(x: u32) -> u32 { x }\npub const N: usize = 3;\n#[inline] pub fn quick() -> u32 { 10 }\npub fn any<T: std::fmt::Debug>(t: T) -> String { format!(\"a {t:?} {}\", line!()) }\n",
    "pub fn plain() -> u32 { 2 }\npub fn wide(x: u32) -> u32 { x }\npub const N: usize = 3;\n#[inline] pub fn quick() -> u32 { 10 }\npub fn any<T: std::fmt::Debug>(t: T) -> String { format!(\"a {t:?} {}\", line!()) }\n",
    "pub fn plain() -> u32 { 1 }\npub fn wide(x: impl Into<u32>) -> u32 { x.into() + 100 }\npub const N: usize = 3;\n#[inline] pub fn quick() -> u32 { 10 }\npub fn any<T: std::fmt::Debug>(t: T) -> String { format!(\"a {t:?} {}\", line!()) }\n",
    "pub fn plain() -> u32 { 1 }\npub fn wide(x: u32) -> u32 { x }\npub const N: usize = 3;\n#[inline] pub fn quick() -> u32 { 11 }\npub fn any<T: std::fmt::Debug>(t: T) -> String { format!(\"b {t:?} {}\", line!()) }\n",
    "pub fn plain() -> u32 { 3 }\npub fn wide(x: u32) -> u32 { x }\npub const N: usize = 4;\n\n#[inline] pub fn quick() -> u32 { 10 }\npub fn any<T: std::fmt::Debug>(t: T) -> String { format!(\"a {t:?} {}\", line!()) }\n",
    "pub fn plain() -> u32 { 1 }\npub fn wide(x: u32) -> u32 { x }\npub const N: usize = 3;\n#[inline] pub fn quick() -> u32 { 12 }\npub fn any<T: std::fmt::Debug>(t: T) -> String { format!(\"a {t:?} {}\", line!()) }\n",
    "pub fn plain() -> u32 { 9 }\npub fn wide(x: u32) -> u32 { x }\npub const N: usize = 3;\n#[inline] pub fn quick() -> u32 { 10 }\npub fn any<T: std::fmt::Debug>(t: T) -> String { format!(\"a {t:?} {}\", line!()) }\n",
];
const MIDDLE: [&str; 3] = [
    "pub fn all() -> String { format!(\"{} {} {} {} {}\", low::plain(), low::wide(7u32), [0u8; low::N].len(), low::quick(), low::any(1u8)) }\n",
    "pub fn all() -> String { format!(\"other {} {}\", low::plain(), low::any('x')) }\n",
    "mod more;\npub fn all() -> String { format!(\"more {} {}\", more::f(), low::quick()) }\n",
];
const MORE: &str = "pub fn f() -> usize { low::any(2u16).len() }\n";
const SIDE: [&str; 2] = ["pub fn side() -> String { low::any(\"s\") }\n", "pub fn side() -> String { format!(\"{} {}\", low::any(3u64), low::plain()) }\n"];
const HELPER: [&str; 3] = ["pub fn number() -> usize { 5 }\n", "pub fn number() -> usize { 6 }\n", "pub fn other() {}\npub fn number() -> usize { 7 }\n"];
const DERIVE: &str = "extern crate proc_macro;\n#[proc_macro] pub fn number(_: proc_macro::TokenStream) -> proc_macro::TokenStream { format!(\"{}usize\", helper::number()).parse().unwrap() }\n";
const APP: [&str; 2] = [
    "fn main() { println!(\"{} | {} | {} {}\", middle::all(), side::side(), derive::number!(), low::quick()); }\n",
    "fn main() { println!(\"app {} | {} {}\", middle::all(), side::side(), derive::number!()); }\n",
];

struct Project { root: PathBuf, _alone: fs::File, plain: HashMap<[usize; 5], String> }

impl Project {
    fn new(name: &str) -> Self {
        let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
        fs::create_dir_all(root.parent().unwrap()).unwrap();
        let alone = fs::File::create(root.with_extension("lock")).unwrap();
        alone.lock().unwrap();
        let _ = fs::remove_dir_all(&root);
        let _ = fs::remove_dir_all(root.with_extension("store"));
        let p = Self { root, _alone: alone, plain: HashMap::new() };
        p.write("Cargo.toml", "[workspace]\nresolver = \"3\"\nmembers = [\"low\", \"middle\", \"side\", \"helper\", \"derive\", \"app\"]\n");
        for (name, rest) in [
            ("low", ""), ("middle", "[dependencies]\nlow = { path = \"../low\" }\n"), ("side", "[dependencies]\nlow = { path = \"../low\" }\n"), ("helper", ""),
            ("derive", "[lib]\nproc-macro = true\n[dependencies]\nhelper = { path = \"../helper\" }\n"),
            ("app", "[dependencies]\nlow = { path = \"../low\" }\nmiddle = { path = \"../middle\" }\nside = { path = \"../side\" }\nderive = { path = \"../derive\" }\n"),
        ] { p.write(&format!("{name}/Cargo.toml"), &format!("[package]\nname = \"{name}\"\nversion = \"0.1.0\"\nedition = \"2024\"\n{rest}")); }
        p.write("derive/src/lib.rs", DERIVE);
        p.state([0; 5]);
        p
    }
    fn write(&self, file: &str, text: &str) {
        let f = self.root.join(file);
        // As git does it: a file that stays the same is not touched.
        if fs::read_to_string(&f).is_ok_and(|t| t == text) { return; }
        fs::create_dir_all(f.parent().unwrap()).unwrap();
        fs::write(f, text).unwrap();
    }
    /// A text beside the source of the program that a macro could read, other in each version.
    fn state(&self, [low, middle, side, helper, app]: [usize; 5]) {
        std::thread::sleep(std::time::Duration::from_millis(20));
        self.write("low/src/lib.rs", LOW[low]);
        self.write("middle/src/lib.rs", MIDDLE[middle]);
        if middle == 2 { self.write("middle/src/more.rs", MORE); } else { let _ = fs::remove_file(self.root.join("middle/src/more.rs")); }
        self.write("side/src/lib.rs", SIDE[side]);
        self.write("helper/src/lib.rs", HELPER[helper]);
        self.write("app/src/main.rs", APP[app]);
        self.write("app/note.txt", ["one", "two"][app]);
    }
    fn build(&self, target: &str, tool: bool) -> (String, Vec<String>) {
        let log = self.root.with_extension("log");
        let _ = fs::remove_file(&log);
        // Everything within the build, so that the next one finds it; tests/later.rs is about the work after it.
        let mut c = Command::new(env!("CARGO"));
        c.args(["build", "--offline"]).current_dir(&self.root).env("CARGO_TARGET_DIR", self.root.join(target)).env("RAVUST_LOG", &log);
        c.env("RUSTC_WRAPPER", if tool { env!("CARGO_BIN_EXE_ravust") } else { "" }).env("RAVUST_COLD_DIR", self.root.with_extension("store")).env("RAVUST_COLD_PACK", "0").env("RAVUST_HANDS_OFF", "0").env_remove("RUSTC_WORKSPACE_WRAPPER").env_remove("RUSTFLAGS");
        let o = c.output().unwrap();
        assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
        let run = Command::new(self.root.join(target).join("debug").join(format!("app{}", std::env::consts::EXE_SUFFIX))).output().unwrap();
        assert!(run.status.success());
        let compiled = fs::read_to_string(log).unwrap_or_default().lines().filter(|l| l.contains(": compiled")).map(str::to_owned).collect();
        (String::from_utf8(run.stdout).unwrap(), compiled)
    }
    /// A build that ends at a place in the tool as if it had been stopped.
    fn stopped(&self, target: &str, place: &str) {
        let mut c = Command::new(env!("CARGO"));
        c.args(["build", "--offline"]).current_dir(&self.root).env("CARGO_TARGET_DIR", self.root.join(target)).env("RUSTC_WRAPPER", env!("CARGO_BIN_EXE_ravust")).env("RAVUST_COLD_DIR", self.root.with_extension("store")).env("RAVUST_COLD_PACK", "0").env("RAVUST_HANDS_OFF", "0").env("RAVUST_TEST_CUT", place);
        assert!(!c.env_remove("RUSTC_WORKSPACE_WRAPPER").env_remove("RUSTFLAGS").output().unwrap().status.success(), "nothing stopped at {place}");
    }
    /// Builds with the tool, compares with a build without it, and tells what was compiled.
    fn at(&mut self, s: [usize; 5], what: &str) -> Vec<String> {
        self.state(s);
        let (out, compiled) = self.build("with", true);
        if !self.plain.contains_key(&s) { let p = self.build("without", false).0; self.plain.insert(s, p); }
        assert_eq!(out, self.plain[&s], "{what} {s:?}\n{}", fs::read_to_string(self.root.with_extension("log")).unwrap_or_default());
        compiled
    }
}

/// Two branches by turns, and three.
#[test]
#[cfg_attr(not(windows), ignore = "not switched on there yet")]
fn branches_by_turns() {
    let mut p = Project::new("back-branches");
    let (a, b, c) = ([0, 0, 0, 0, 0], [2, 2, 1, 1, 1], [4, 1, 1, 0, 0]);
    for (what, s) in [("first", a), ("second", b), ("third", c)] { assert!(!p.at(s, what).is_empty()); }
    for (what, s) in [("first again", a), ("second again", b), ("first once more", a), ("third again", c), ("second", b)] { assert_eq!(p.at(s, what), Vec::<String>::new(), "{what}"); }
}

/// One edit of each kind, taken back and made again.
#[test]
#[cfg_attr(not(windows), ignore = "not switched on there yet")]
fn edits_taken_back() {
    let mut p = Project::new("back-edits");
    let a = [0; 5];
    p.at(a, "first");
    for (what, b) in [("body", [1, 0, 0, 0, 0]), ("signature", [2, 0, 0, 0, 0]), ("generic and inline", [3, 0, 0, 0, 0]), ("constant and lines", [4, 0, 0, 0, 0]), ("new file", [0, 2, 0, 0, 0]), ("macro", [0, 0, 0, 1, 0]), ("program", [0, 0, 0, 0, 1])] {
        assert!(!p.at(b, what).is_empty(), "{what}");
        assert_eq!(p.at(a, what), Vec::<String>::new(), "{what} taken back");
        assert_eq!(p.at(b, what), Vec::<String>::new(), "{what} made again");
        assert_eq!(p.at(a, what), Vec::<String>::new(), "{what} taken back again");
    }
}

/// `cargo check` by turns on two branches, as an editor does it. Cargo gives the files of a check another time after every call. Nothing is
/// checked a second time, and the messages are the ones of a check without the tool, with the lines of now.
#[test]
#[cfg_attr(not(windows), ignore = "not switched on there yet")]
fn checks_of_two_branches_by_turns() {
    let p = Project::new("back-check");
    let check = |target: &str, tool: bool| {
        let log = p.root.with_extension("log");
        let _ = fs::remove_file(&log);
        let mut c = Command::new(env!("CARGO"));
        c.args(["check", "--offline"]).current_dir(&p.root).env("CARGO_TARGET_DIR", p.root.join(target)).env("RAVUST_LOG", &log);
        c.env("RUSTC_WRAPPER", if tool { env!("CARGO_BIN_EXE_ravust") } else { "" }).env("RAVUST_COLD_DIR", p.root.with_extension("store")).env("RAVUST_COLD_PACK", "0").env("RAVUST_HANDS_OFF", "0").env_remove("RUSTC_WORKSPACE_WRAPPER").env_remove("RUSTFLAGS");
        let o = c.output().unwrap();
        let said = String::from_utf8_lossy(&o.stderr).into_owned();
        let mut blocks: Vec<String> = said.split("\n\n").filter(|b| b.contains("-->")).map(|b| b.lines().skip_while(|l| !l.starts_with("warning: ") && !l.starts_with("error")).map(|l| format!("{l}\n")).collect()).collect();
        blocks.sort();
        let compiled: Vec<String> = fs::read_to_string(&log).unwrap_or_default().lines().filter(|l| l.contains(" Check: compiled")).map(str::to_owned).collect();
        (o.status.success(), blocks, compiled)
    };
    // On one side the program has a warning, which a crate that comes back has to say again.
    let at = |s: [usize; 5], what: &str| {
        p.state(s);
        if s[4] == 1 { p.write("app/src/main.rs", &format!("{}fn never() -> u32 {{ low::quick() }}\n", APP[1])); }
        let (with, without) = (check("with", true), check("without", false));
        assert_eq!((with.0, &with.1), (without.0, &without.1), "{what} {:?}", with.2);
        assert!(with.0, "{what}: {:?}", with.1);
        with.2
    };
    let (a, b) = ([0, 0, 0, 0, 0], [4, 1, 1, 1, 1]);
    for (what, s) in [("first", a), ("second", b)] { assert!(!at(s, what).is_empty(), "{what}"); }
    for (what, s) in [("first again", a), ("second again", b), ("first once more", a)] { assert_eq!(at(s, what), Vec::<String>::new(), "{what}"); }
    // An error above, after the crate below came back from the other branch: its note names the lines of now.
    for s in [b, a] {
        p.state(s);
        p.write("app/src/main.rs", "fn main() { low::quick(1); }\n");
        let (with, without) = (check("with", true), check("without", false));
        assert!(!with.0 && with.1.iter().any(|m| m.contains("function defined here")), "{:?}", with.1);
        assert_eq!(with.1, without.1);
    }
}

/// Any order of states: the program is always the right one.
#[test]
fn a_long_walk() {
    let mut p = Project::new("back-walk");
    let mut seed = 20_261_225u64;
    let mut next = |n: usize| { seed ^= seed << 13; seed ^= seed >> 7; seed ^= seed << 17; usize::try_from(seed % n as u64).unwrap() };
    let mut s = [0; 5];
    p.at(s, "first");
    for step in 0..40 {
        // Often one file, sometimes all, as with a branch.
        if next(4) == 0 { s = [next(5), next(3), next(2), next(2), next(2)]; } else { let i = next(5); s[i] = next([5, 3, 2, 2, 2][i]); }
        p.at(s, &format!("step {step}"));
    }
}

/// The build ends right after a lower crate came back. The crates above still hold generic code of the other state, and the lower one looks
/// finished to the next build.
#[test]
#[cfg_attr(not(windows), ignore = "not switched on there yet")]
#[cfg_attr(not(debug_assertions), ignore = "stops only a debug build")]
fn cut_off_between_two_crates() {
    let mut p = Project::new("back-between");
    let (a, b) = ([0; 5], [3, 0, 0, 0, 0]);
    p.at(a, "first");
    p.at(b, "generic code");
    p.state(a);
    p.stopped("with", "low/back");
    p.at(a, "after the cut");
    p.at(b, "and forth");
}

/// The build ends when a new library lies beside the notes about the old one. That mixture must not be kept as the old state.
#[test]
#[cfg_attr(not(windows), ignore = "not switched on there yet")]
#[cfg_attr(not(debug_assertions), ignore = "stops only a debug build")]
fn cut_off_before_the_notes() {
    let mut p = Project::new("back-notes");
    p.at([0; 5], "first");
    // The second library that keeps the interface of the first has the size of the third, so nobody sees the difference by that.
    let a = [1, 0, 0, 0, 0];
    p.at(a, "a hidden body");
    p.state([6, 0, 0, 0, 0]);
    p.stopped("with", "low/pin");
    p.at([2, 0, 0, 0, 0], "another edit");
    p.at(a, "back to the hidden body");
}

/// Every place where a build can end between two steps of the tool: where, the states built before, and the state it was on the way to.
const PLACES: [(&str, &[[usize; 5]], [usize; 5]); 11] = [
    // rustc is done, nothing is written down.
    ("middle/made", &[[0, 2, 0, 0, 0]], [0; 5]),
    ("derive/made", &[[0; 5]], [0, 0, 0, 2, 0]),
    ("app/made", &[[0; 5]], [0, 0, 0, 0, 1]),
    // The same for a library that is compared with the one before: with another interface, and with other generic code.
    ("low/compiled", &[[0; 5]], [2, 0, 0, 0, 0]),
    ("low/renewed", &[[0; 5]], [3, 0, 0, 0, 0]),
    // The new library lies in the folder, its interface is the old one.
    ("low/pin", &[[0; 5]], [1, 0, 0, 0, 0]),
    // The hashes of the crates below were written into the metadata.
    ("side/refresh", &[[0; 5]], [5, 0, 0, 0, 0]),
    // A macro was linked again because a crate below changed.
    ("derive/again", &[[0; 5]], [0, 0, 0, 1, 0]),
    // The state of now was put away, the one of before was put back, and it is in use.
    ("low/away", &[[0; 5], [3, 0, 0, 0, 0]], [0; 5]),
    ("low/putting", &[[0; 5], [3, 0, 0, 0, 0]], [0; 5]),
    ("low/back", &[[0; 5], [3, 0, 0, 0, 0]], [0; 5]),
];

/// Stops at every place and then builds what `after` says. Tells all places with a wrong program, not only the first one.
fn at_all_places(name: &str, after: fn([usize; 5], [usize; 5]) -> Vec<[usize; 5]>) {
    let wrong: Vec<String> = PLACES.iter().filter_map(|(place, before, to)| {
        std::panic::catch_unwind(|| {
            let mut p = Project::new(name);
            for s in *before { p.at(*s, place); }
            p.state(*to);
            p.stopped("with", place);
            for s in after(before[before.len() - 1], *to) { p.at(s, &format!("after a stop at {place}")); }
        }).err().map(|e| format!("{place}: {}", e.downcast_ref::<String>().map_or("?", String::as_str)))
    }).collect();
    assert!(wrong.is_empty(), "{} of {} places:\n{}", wrong.len(), PLACES.len(), wrong.join("\n"));
}

/// The build goes on after the stop.
#[test]
#[cfg_attr(not(windows), ignore = "not switched on there yet")]
#[cfg_attr(not(debug_assertions), ignore = "stops only a debug build")]
fn stopped_anywhere_and_built_again() { at_all_places("back-again", |before, to| vec![to, before, to]); }

/// The edit is taken back after the stop, and made again.
#[test]
#[cfg_attr(not(windows), ignore = "not switched on there yet")]
#[cfg_attr(not(debug_assertions), ignore = "stops only a debug build")]
fn stopped_anywhere_and_taken_back() { at_all_places("back-taken", |before, to| vec![before, to]); }

/// In a new folder the library starts as the one of a near version. The build ends before the notes say which source that was.
#[test]
#[cfg_attr(not(windows), ignore = "not switched on there yet")]
#[cfg_attr(not(debug_assertions), ignore = "stops only a debug build")]
fn cut_off_with_a_library_from_elsewhere() {
    let mut p = Project::new("back-elsewhere");
    p.at([0; 5], "first");
    let b = [1, 0, 0, 0, 0];
    p.state(b);
    p.stopped("second", "low/elsewhere");
    let (out, _) = p.build("second", true);
    let right = p.build("without", false).0;
    assert_eq!(out, right);
}

/// A build that was cut off while it put something back.
#[test]
#[cfg_attr(not(windows), ignore = "not switched on there yet")]
fn putting_back_was_cut_off() {
    let mut p = Project::new("back-cut");
    let (a, b) = ([0; 5], [2, 2, 1, 1, 1]);
    p.at(a, "first");
    p.at(b, "second");
    for e in fs::read_dir(p.root.join("with/debug/.ravust")).unwrap().map(|e| e.unwrap().path()).filter(|d| d.join("state.json").is_file()) {
        fs::write(e.join("changing"), b"").unwrap();
        // Half of the files are the ones of another state.
        if let Some(f) = fs::read_dir(&e).unwrap().map(|f| f.unwrap().path()).find(|f| f.extension().is_some_and(|x| x == "rlib")) { fs::remove_file(&f).unwrap(); fs::write(f, b"half").unwrap(); }
    }
    p.at(a, "back after the cut");
    p.at(b, "and forth");
    // A kept version that lost a file is not used.
    for e in fs::read_dir(p.root.join("with/debug/.ravust/versions")).unwrap().map(|e| e.unwrap().path()) { for f in fs::read_dir(&e).unwrap().map(|f| f.unwrap().path()) { if f.extension().is_some_and(|x| x == "rmeta" || x == "json") { fs::remove_file(f).unwrap(); } } }
    p.at(a, "without the files");
    p.at(b, "and forth again");
}
