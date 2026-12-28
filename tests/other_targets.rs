//! Libraries for another target than Windows with Microsoft's linker. Their debug information has another form, and nothing in it tells the tool
//! which crates hold a changed function. So all crates above an edit have to be compiled.
#![allow(clippy::unwrap_used)]

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

const BASE: &str = "pub struct Pair<T>(pub T);\nimpl<T> Pair<T> {\n    pub fn get(self) -> (T, u32) {\n        let n = 1234567;\n        (self.0, n)\n    }\n}\n";
const MIDDLE: &str = "pub fn show() -> u32 { let (a, b) = base::Pair(4u32).get(); a.wrapping_add(b) }\n";

fn libraries(dir: &Path, name: &str, all: &mut Vec<PathBuf>) {
    for e in fs::read_dir(dir).into_iter().flatten().map(|e| e.unwrap().path()) {
        // An earlier state stays there to come back, and nothing is linked from it.
        if e.ends_with(".ravust/versions") { continue; }
        if e.is_dir() { libraries(&e, name, all); } else if e.extension().is_some_and(|x| x == "rlib") && e.file_name().is_some_and(|n| n.to_string_lossy().starts_with(name)) { all.push(e); }
    }
}

/// `base` has a generic function, and `middle` holds a copy of it. Only the library is made, so no linker for the target is needed.
fn an_edit_below(target: &str) {
    let list = Command::new("rustc").args(["--print", "target-libdir", "--target", target]).output().unwrap();
    // The tests on GitHub install them.
    if !Path::new(String::from_utf8_lossy(&list.stdout).trim()).is_dir() { eprintln!("NOT TESTED: `rustup target add {target}` is missing"); return; }
    let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join("other-targets").join(target);
    let _ = fs::remove_dir_all(&root);
    let write = |file: &str, text: &str| { let f = root.join(file); fs::create_dir_all(f.parent().unwrap()).unwrap(); fs::write(f, text).unwrap(); };
    write("Cargo.toml", "[workspace]\nresolver = \"3\"\nmembers = [\"base\", \"middle\"]\n");
    for (name, on) in [("base", ""), ("middle", "base = { path = \"../base\" }\n")] { write(&format!("{name}/Cargo.toml"), &format!("[package]\nname = \"{name}\"\nversion = \"0.1.0\"\nedition = \"2024\"\n[dependencies]\n{on}")); }
    write("middle/src/lib.rs", MIDDLE);
    for number in [1_234_567u32, 7_654_321, 2_345_678] {
        std::thread::sleep(std::time::Duration::from_millis(20));
        write("base/src/lib.rs", &BASE.replace("1234567", &number.to_string()));
        let o = Command::new(env!("CARGO")).args(["build", "--offline", "-p", "middle", "--target", target]).current_dir(&root).env("CARGO_TARGET_DIR", root.join("out")).env("RAVUST_COLD_DIR", root.join("store")).env("RAVUST_COLD_PACK", "0")
            .env("RUSTC_WRAPPER", env!("CARGO_BIN_EXE_ravust")).env_remove("RUSTC_WORKSPACE_WRAPPER").env_remove("RUSTFLAGS").output().unwrap();
        assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
        let mut all = Vec::new();
        libraries(&root.join("out").join(target), "libmiddle", &mut all);
        assert!(!all.is_empty());
        for f in all {
            let holds = |n: u32| fs::read(&f).unwrap().windows(4).any(|w| w == n.to_le_bytes());
            let old: Vec<u32> = [1_234_567, 7_654_321, 2_345_678].into_iter().filter(|n| *n != number && holds(*n)).collect();
            assert!(holds(number) && old.is_empty(), "{} for {target} should hold {number}, but it still has {old:?}", f.display());
        }
    }
}

#[test]
fn windows_with_the_tools_of_gnu() { an_edit_below("x86_64-pc-windows-gnu"); }
#[test]
fn linux() { an_edit_below("x86_64-unknown-linux-gnu"); }
