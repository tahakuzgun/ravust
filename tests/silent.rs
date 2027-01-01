//! A link that fails says so in one line, and a linker that ends without a word is asked once more. On Linux rustc calls the linker itself.
#![cfg(windows)]
#![allow(clippy::unwrap_used, clippy::panic, clippy::expect_used)]

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

/// A linker that fails a number of times, with or without a word, and then hands on to the real one.
const LINKER: &str = r#"fn main() {
    let me = std::env::current_exe().unwrap();
    let file = me.with_file_name("fails");
    let left: u32 = std::fs::read_to_string(&file).unwrap().trim().parse().unwrap();
    if left > 0 {
        std::fs::write(&file, (left - 1).to_string()).unwrap();
        if me.with_file_name("speaks").is_file() { eprintln!("error: this is the reason"); }
        std::process::exit(1);
    }
    let out = std::env::args().skip(1).collect::<Vec<_>>();
    let s = std::process::Command::new(env!("REAL")).args(FLAVOR).args(out).status().unwrap();
    std::process::exit(s.code().unwrap_or(1));
}"#;

struct Place { root: PathBuf }

impl Place {
    fn new(name: &str) -> Self {
        let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join("silent").join(name);
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("app/src")).unwrap();
        fs::write(root.join("app/Cargo.toml"), "[package]\nname = \"app\"\nversion = \"0.1.0\"\nedition = \"2024\"\n[workspace]\n").unwrap();
        fs::write(root.join("app/src/main.rs"), "fn main() { println!(\"one\"); }\n").unwrap();
        // What rustc would call: `cc` on Linux, and on Windows the linker that every toolchain brings.
        let (real, flavor) = if cfg!(windows) {
            let o = Command::new("rustc").args(["--print", "target-libdir"]).output().unwrap();
            (Path::new(String::from_utf8_lossy(&o.stdout).trim()).with_file_name("bin").join("rust-lld.exe"), "[\"-flavor\", \"link\"]")
        } else { (PathBuf::from("cc"), "[\"\"; 0]") };
        fs::write(root.join("linker.rs"), LINKER.replace("FLAVOR", flavor)).unwrap();
        let o = Command::new("rustc").arg(root.join("linker.rs")).arg("-o").arg(root.join(format!("mylinker{}", std::env::consts::EXE_SUFFIX))).env("REAL", real).output().unwrap();
        assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
        Self { root }
    }
    fn build(&self, fails: u32) -> (bool, String) {
        fs::write(self.root.join("fails"), fails.to_string()).unwrap();
        let flags = format!("-Clinker={}", self.root.join(format!("mylinker{}", std::env::consts::EXE_SUFFIX)).display());
        let mut c = Command::new("cargo");
        c.args(["build", "--offline"]).current_dir(self.root.join("app")).env("CARGO_TARGET_DIR", self.root.join("target")).env("RUSTC_WRAPPER", env!("CARGO_BIN_EXE_ravust")).env_remove("RUSTC_WORKSPACE_WRAPPER")
            .env_remove("RUSTFLAGS").env("CARGO_ENCODED_RUSTFLAGS", flags).env("RAVUST_COLD_DIR", self.root.join("store")).env("RAVUST_COLD_PACK", "0");
        let o = c.output().unwrap();
        (o.status.success(), String::from_utf8_lossy(&o.stderr).into_owned())
    }
}

#[test]
fn a_linker_without_a_word_is_asked_again() {
    let p = Place::new("again");
    let (good, said) = p.build(1);
    assert!(good, "{said}");
    let o = Command::new(p.root.join("target/debug").join(format!("app{}", std::env::consts::EXE_SUFFIX))).output().unwrap();
    assert_eq!(String::from_utf8_lossy(&o.stdout).trim(), "one");
}

#[test]
fn a_failed_link_names_the_step_and_the_file() {
    let p = Place::new("names");
    for speaks in [false, true] {
        if speaks { fs::write(p.root.join("speaks"), "").unwrap(); }
        let (good, said) = p.build(1000);
        assert!(!good);
        let line = said.lines().find(|l| l.contains("ravust: the link of ")).unwrap_or_else(|| panic!("speaks: {speaks}, no line about it:\n{said}"));
        assert!(line.contains("app") && line.contains("mylinker") && line.contains("ended with code 1") && line.contains("gave no reason") != speaks, "{line}");
        assert_eq!(said.contains("this is the reason"), speaks, "{said}");
    }
}
