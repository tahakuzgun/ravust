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
