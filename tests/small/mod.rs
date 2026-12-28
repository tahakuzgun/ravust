//! A small workspace that is built with the tool and, from nothing, without it.
#![allow(dead_code)]

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

pub struct Project { pub root: PathBuf, pub store: PathBuf, pub env: Vec<(&'static str, String)> }

pub fn toml(name: &str, on: &[&str], more: &str) -> String {
    format!("[package]\nname = \"{name}\"\nversion = \"0.1.0\"\nedition = \"2024\"\n{more}\n[dependencies]\n{}", on.iter().map(|d| format!("{d} = {{ path = \"../{d}\" }}\n")).collect::<String>())
}

impl Project {
    /// `base`, `middle` which uses it, and the program. `files` come on top of that or in place of it.
    pub fn new(name: &str, folder: &str, base: &str, middle: &str, files: &[(&str, &str)]) -> Self { Self::below(Path::new(env!("CARGO_TARGET_TMPDIR")), name, folder, base, middle, files) }
    pub fn below(top: &Path, name: &str, folder: &str, base: &str, middle: &str, files: &[(&str, &str)]) -> Self {
        let top = top.join("small").join(name);
        let p = Self { root: top.join(folder), store: top.join("store"), env: Vec::new() };
        if folder == "a" { let _ = fs::remove_dir_all(&top); }
        p.write("Cargo.toml", "[workspace]\nresolver = \"3\"\nmembers = [\"*\"]\nexclude = [\"with\", \"without\"]\n");
        p.write("base/Cargo.toml", &toml("base", &[], ""));
        p.write("middle/Cargo.toml", &toml("middle", &["base"], ""));
        p.write("app/Cargo.toml", &toml("app", &["middle"], ""));
        p.write("base/src/lib.rs", base);
        p.write("middle/src/lib.rs", middle);
        p.write("app/src/main.rs", "fn main() { println!(\"{}\", middle::show()); }\n");
        for (f, t) in files { p.write(f, t); }
        p
    }
    pub fn write(&self, file: &str, text: &str) { let f = self.root.join(file); fs::create_dir_all(f.parent().unwrap()).unwrap(); std::thread::sleep(std::time::Duration::from_millis(5)); fs::write(f, text).unwrap(); }
    pub fn change(&self, file: &str, from: &str, to: &str) {
        let t = fs::read_to_string(self.root.join(file)).unwrap();
        assert_eq!(t.matches(from).count(), 1, "{from}");
        self.write(file, &t.replace(from, to));
    }
    pub fn build(&self, tool: bool) -> (String, String) { self.build_with(tool, &[]) }
    /// `more`: further arguments for cargo.
    pub fn build_with(&self, tool: bool, more: &[&str]) -> (String, String) {
        let (target, log) = (self.root.join(if tool { "with" } else { "without" }), self.store.with_file_name("log"));
        let _ = fs::remove_file(&log);
        if !tool { let _ = fs::remove_dir_all(&target); }
        let mut c = Command::new(env!("CARGO"));
        c.args(["build", "--offline"]).args(more).current_dir(&self.root).env("CARGO_TARGET_DIR", &target).env("RAVUST_LOG", &log).env("RAVUST_COLD_DIR", &self.store).env("RAVUST_COLD_PACK", "0");
        c.env("RUSTC_WRAPPER", if tool { env!("CARGO_BIN_EXE_ravust") } else { "" }).env_remove("RUSTC_WORKSPACE_WRAPPER").env_remove("RUSTFLAGS").envs(self.env.iter().map(|(k, v)| (k, v)));
        let o = c.output().unwrap();
        assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
        let said = Command::new(target.join("debug").join(format!("app{}", std::env::consts::EXE_SUFFIX))).output().unwrap();
        (String::from_utf8_lossy(&said.stdout).trim().to_owned(), fs::read_to_string(&log).unwrap_or_default())
    }
    /// Whether the build succeeds.
    pub fn succeeds(&self, tool: bool) -> bool {
        Command::new(env!("CARGO")).args(["build", "--offline"]).current_dir(&self.root).env("CARGO_TARGET_DIR", self.root.join(if tool { "with" } else { "without" })).env("RAVUST_COLD_DIR", &self.store).env("RAVUST_COLD_PACK", "0")
            .env("RUSTC_WRAPPER", if tool { env!("CARGO_BIN_EXE_ravust") } else { "" }).env_remove("RUSTC_WORKSPACE_WRAPPER").env_remove("RUSTFLAGS").output().unwrap().status.success()
    }
    /// The same command in the same folders without waiting for it.
    pub fn start(&self) -> std::process::Child {
        Command::new(env!("CARGO")).args(["build", "--offline"]).current_dir(&self.root).env("CARGO_TARGET_DIR", self.root.join("with")).env("RAVUST_COLD_DIR", &self.store).env("RAVUST_COLD_PACK", "0").env("RUSTC_WRAPPER", env!("CARGO_BIN_EXE_ravust"))
            .env_remove("RUSTC_WORKSPACE_WRAPPER").env_remove("RUSTFLAGS").envs(self.env.iter().map(|(k, v)| (k, v))).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).spawn().unwrap()
    }
    /// `cargo clean` for the folder of the tool. The store stays.
    pub fn clean(&self) { fs::remove_dir_all(self.root.join("with")).unwrap(); }
    /// Must say `text` with the tool and without.
    pub fn says(&self, text: &str, bad: &mut Vec<String>, what: &str) {
        let (said, wrong) = self.both();
        assert_eq!(said, text, "{what}: the example itself is wrong");
        if let Some(w) = wrong { bad.push(format!("{what}: {w}")); }
    }
    /// What the program says, and what is wrong with it.
    pub fn both(&self) -> (String, Option<String>) {
        let (with, log) = self.build(true);
        let (without, _) = self.build(false);
        let wrong = (with != without).then(|| format!("{with:?} with the tool, {without:?} without\n{log}"));
        (without, wrong)
    }
}
