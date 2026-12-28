//! A crate that shows something new for certain does not keep the crates above waiting until its machine code is made (`docs/early-metadata.md`).
#![allow(clippy::unwrap_used, clippy::panic, clippy::expect_used)]
#![cfg(debug_assertions)]

mod small;
use small::Project;
use std::fs;
use std::time::{Duration, Instant};

const LIB: &str = "base/src/lib.rs";
const SHOW: &str = "pub fn show() -> String { format!(\"{} {}\", base::f1(1), base::S::default().two()) }\n";
const PRIVATE: &str = "fn p() -> u32 { 2 }";
const FIELD: (&str, &str) = ("pub one: u32 }", "pub one: u32, pub twenty: u64 }");

/// Its machine code takes far longer than all of `middle`.
fn slow() -> String {
    let lines = (0..30).map(|j| format!("s = format!(\"{{s}}{{}}\", x.wrapping_mul({j})); ")).collect::<String>();
    format!("#[derive(Default)] pub struct S {{ pub one: u32 }}\n{PRIVATE}\nimpl S {{ pub fn two(&self) -> u32 {{ p() }} }}\n") + &(0..150).map(|i| format!("pub fn f{i}(x: u32) -> usize {{ let mut s = String::new(); {lines}s.len() + {i} }}\n")).collect::<String>()
}
fn built(name: &str) -> Project { let p = Project::new(&format!("start early {name}"), "a", &slow(), SHOW, &[]); p.build(true); p }
fn at(log: &str, line: &str) -> Option<usize> { log.lines().position(|l| l.starts_with(line)) }

#[test]
#[cfg_attr(not(windows), ignore = "not switched on there yet")]
fn only_when_something_public_is_new() {
    let mut bad = Vec::new();
    for (name, from, to, early, two) in [
        ("a field", FIELD.0, FIELD.1, true, 2), ("a method", "impl S { ", "impl S { pub fn twenty(&self) -> u32 { 20 } ", true, 2), ("a function", PRIVATE, "pub fn twenty() {}\nfn p() -> u32 { 3 }", true, 3),
        ("a private function", PRIVATE, "fn p() -> u32 { twenty() } fn twenty() -> u32 { 20 }", false, 20), ("a function for tests", PRIVATE, "fn p() -> u32 { 3 } #[cfg(test)] pub fn twenty() {}", false, 3),
        ("a function that is not there", PRIVATE, "fn p() -> u32 { 3 } #[cfg(not(debug_assertions))] pub fn twenty() {}", false, 3), ("a body", PRIVATE, "fn p() -> u32 { 4 }", false, 4),
    ] {
        let p = built(name);
        p.change(LIB, from, to);
        let (said, log) = p.build(true);
        let (base, middle) = (at(&log, "base Lib: compiled").unwrap(), at(&log, "middle Lib: compiled"));
        // The one that is not there is another interface all the same, as it always was: only nobody starts early for it.
        if middle.is_some_and(|m| m < base) != early || middle.is_some() != (early || name.ends_with("not there")) { bad.push(format!("{name}: {log}")); }
        if !said.ends_with(&format!(" {two}")) { bad.push(format!("{name}: {said}")); }
        let (_, log) = p.build(true);
        if !log.is_empty() { bad.push(format!("{name}, again: {log}")); }
        p.change(LIB, to, from);
        if !p.build(true).0.ends_with(" 2") { bad.push(format!("{name}, taken back")); }
    }
    assert!(bad.is_empty(), "{} are wrong\n{}", bad.len(), bad.join("\n"));
}

/// The dependents have the new metadata when somebody takes the edit back, and the compiler still works on the machine code of it.
#[test]
#[cfg_attr(not(windows), ignore = "not switched on there yet")]
fn taken_back_while_the_compiler_runs() {
    let p = built("undone");
    let log = p.store.with_file_name("said");
    let mut p = p;
    p.env.push(("RAVUST_LOG", log.to_string_lossy().into_owned()));
    p.change(LIB, FIELD.0, FIELD.1);
    let mut b = p.start();
    let begun = Instant::now();
    while !fs::read_to_string(&log).is_ok_and(|t| t.contains("middle Lib")) { assert!(begun.elapsed() < Duration::from_secs(300) && b.try_wait().unwrap().is_none(), "middle waited"); std::thread::sleep(Duration::from_millis(5)); }
    p.change(LIB, FIELD.1, FIELD.0);
    assert!(!fs::read_to_string(&log).unwrap().contains("base Lib"), "too late");
    b.wait().unwrap();
    let mut bad = Vec::new();
    let said = p.both();
    assert!(said.0.ends_with(" 2") && said.1.is_none(), "{said:?}");
    // And once more with the new one, now that the old one is there again.
    p.change(LIB, FIELD.0, FIELD.1);
    p.says(&said.0, &mut bad, "again");
    assert!(bad.is_empty(), "{bad:?}");
}

/// The build ends after the message, by force or by an error that only the machine code shows.
#[test]
#[cfg_attr(not(windows), ignore = "not switched on there yet")]
fn ended_after_the_message() {
    for (name, cut, back) in [("stopped", "base/compiled", true), ("stopped-go-on", "base/compiled", false), ("stopped-both", "middle/made", true), ("stopped-both-go-on", "middle/made", false), ("error", "", true)] {
        let mut p = built(name);
        let to = if cut.is_empty() { format!("{} pub fn wrong() {{ const {{ assert!(size_of::<T>() > 9) }} }} pub fn asks() {{ wrong::<u8>() }}", FIELD.1).replace("fn wrong()", "fn wrong<T>()") } else { FIELD.1.to_owned() };
        p.change(LIB, FIELD.0, &to);
        p.env.push(("RAVUST_TEST_CUT", cut.to_owned()));
        assert!(!p.start().wait().unwrap().success(), "{name}: not stopped");
        p.env.clear();
        if back { p.change(LIB, &to, FIELD.0); }
        let said = p.both();
        assert!(said.0.ends_with(" 2") && said.1.is_none(), "{name}: {said:?}");
        // Another number in a body, so that everything above is used as it lies there.
        p.change(LIB, PRIVATE, "fn p() -> u32 { 5 }");
        let said = p.both();
        assert!(said.0.ends_with(" 5") && said.1.is_none(), "{name}, then a body: {said:?}");
    }
}
