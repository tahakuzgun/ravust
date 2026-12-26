//! What leaves a target folder in the quiet must not be missed by anybody.
#![cfg(windows)]
#![allow(clippy::unwrap_used, clippy::panic)]

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

struct Place { root: PathBuf }

impl Place {
    fn new(name: &str) -> Self { let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("thinner-{name}")); let _ = fs::remove_dir_all(&root); Self { root } }
    fn write(&self, file: &str, text: &str) {
        let f = self.root.join(file);
        fs::create_dir_all(f.parent().unwrap()).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(20));
        fs::write(f, text).unwrap();
    }
    fn command(&self, program: &str) -> Command {
        let mut c = Command::new(program);
        for v in ["RUSTC_WORKSPACE_WRAPPER", "RUSTFLAGS", "CARGO_INCREMENTAL"] { c.env_remove(v); }
        c.current_dir(self.root.join("app")).env("CARGO_TARGET_DIR", self.root.join("target")).env("RUSTC_WRAPPER", env!("CARGO_BIN_EXE_ravust")).env("RAVUST_COLD_DIR", self.root.join("store"))
            .env("RAVUST_COLD_PACKAGES", self.root.join("packages")).env("RAVUST_TEST_CARGO", "nobody.exe").env("RAVUST_COLD_PACK", "0");
        c
    }
    fn run(&self, more: &[&str]) -> String {
        let o = self.command("cargo").args(["run", "--offline"]).args(more).output().unwrap();
        assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
        String::from_utf8_lossy(&o.stdout).trim().to_owned()
    }
    /// The work after a build.
    fn tidy(&self) { fs::write(self.root.join("store/new"), "").unwrap(); assert!(self.command(env!("CARGO_BIN_EXE_ravust")).arg("tidy-store").arg(self.root.join("store")).env_remove("RAVUST_COLD_PACK").status().unwrap().success()); }
}

/// A package that is a DLL of its own (`bevy_dylib`): its debug information belongs to the program that runs, not to a macro.
#[test]
fn the_lines_of_a_shared_library() {
    let p = Place::new("dylib");
    p.write("packages/shared/Cargo.toml", "[package]\nname = \"shared\"\nversion = \"0.1.0\"\nedition = \"2024\"\n[lib]\ncrate-type = [\"dylib\"]\n"); p.write("packages/shared/.cargo-checksum.json", "{\"files\":{}}");
    p.write("packages/shared/src/lib.rs", "#[inline(never)] pub fn trace() -> String { std::backtrace::Backtrace::force_capture().to_string() }\n");
    // Something for the store, else nobody knows of this target folder.
    p.write("packages/plain/Cargo.toml", "[package]\nname = \"plain\"\nversion = \"0.1.0\"\nedition = \"2024\"\n"); p.write("packages/plain/.cargo-checksum.json", "{\"files\":{}}");
    p.write("packages/plain/src/lib.rs", "pub fn one() -> u32 { 1 }\n");
    p.write("app/.cargo/config.toml", &format!("[source.crates-io]\nreplace-with = \"folder\"\n[source.folder]\ndirectory = '{}'\n", p.root.join("packages").display()));
    p.write("app/Cargo.toml", "[package]\nname = \"app\"\nversion = \"0.1.0\"\nedition = \"2024\"\n[dependencies]\nshared = \"0.1.0\"\nplain = \"0.1.0\"\n[workspace]\n");
    let main = "fn main() { assert_eq!(plain::one(), 1); let t = shared::trace(); println!(\"{}\", t.lines().any(|l| l.contains(\"lib.rs:1\") && l.contains(\"shared\"))); }\n";
    for f in ["src/main.rs", "examples/show.rs"] { p.write(&format!("app/{f}"), main); }
    let ways: [&[&str]; 2] = [&[], &["--example", "show"]];
    for w in ways { assert_eq!(p.run(w), "true", "before {w:?}"); }
    p.write("app/tests/it.rs", "#[test] fn it() { let t = shared::trace(); assert!(t.contains(\"lib.rs:1\"), \"{t}\"); }\n");
    assert!(p.command("cargo").args(["test", "--offline", "--test", "it"]).status().unwrap().success());
    p.tidy();
    let o = p.command("cargo").args(["test", "--offline", "--test", "it"]).output().unwrap();
    assert!(o.status.success(), "a test of the project: {}", String::from_utf8_lossy(&o.stdout));
    let bad: Vec<_> = ways.iter().filter(|w| p.run(w) != "true").collect();
    assert!(bad.is_empty(), "after the work in the quiet a backtrace has no line of the package: {bad:?}");
}
