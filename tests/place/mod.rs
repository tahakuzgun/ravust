//! Two projects that use the same package, and a store of their own.
#![allow(dead_code)]

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant, SystemTime};

pub struct Place { pub root: PathBuf }

impl Place {
    /// Two projects that use the same package.
    pub fn new(name: &str) -> Self { Self::below(Path::new(env!("CARGO_TARGET_TMPDIR")), name) }
    pub fn below(top: &Path, name: &str) -> Self {
        let root = top.join(format!("store-{name}"));
        let _ = fs::remove_dir_all(&root);
        let p = Self { root };
        // Large enough for the work to be worth it (16 MB, `WORTH` in `cold/pack.rs`): 18.6 MB with rustc 1.101, whose metadata is smaller, 21 with 1.100.
        let many: String = (0..3400).map(|i| format!("#[derive(Debug, Clone, PartialEq, PartialOrd, Default)] pub struct S{i} {{ pub a: u32, pub b: Option<String>, pub c: Vec<u64> }}\n")).collect();
        fs::create_dir_all(p.temp()).unwrap();
        p.write("packages/dep/Cargo.toml", "[package]\nname = \"dep\"\nversion = \"1.0.0\"\nedition = \"2024\"\n[workspace]\n");
        p.write("packages/dep/src/lib.rs", &format!("{many}pub fn text() -> &'static str {{ \"from the package\" }}\n"));
        for app in ["first", "second"] {
            p.write(&format!("{app}/Cargo.toml"), "[package]\nname = \"app\"\nversion = \"1.0.0\"\nedition = \"2024\"\n[dependencies]\ndep = { path = \"../packages/dep\" }\n[workspace]\n");
            p.write(&format!("{app}/src/main.rs"), "fn main() { println!(\"{}\", dep::text()); }");
        }
        p
    }
    pub fn write(&self, file: &str, text: &str) { let f = self.root.join(file); fs::create_dir_all(f.parent().unwrap()).unwrap(); fs::write(f, text).unwrap(); }
    pub fn temp(&self) -> PathBuf { self.root.join("temp") }
    pub fn store(&self) -> PathBuf { self.root.join("store") }
    pub fn command(&self, program: &str, at: &str) -> Command {
        let mut c = Command::new(program);
        c.current_dir(self.root.join(at)).env("CARGO_TARGET_DIR", self.root.join(at).join("target")).env("CARGO_INCREMENTAL", "0").env("RAVUST_COLD_DIR", self.store()).env("RAVUST_COLD_PACKAGES", self.root.join("packages"))
            .env("RAVUST_COLD_LOG", self.root.join("log")).env("RUSTC_WRAPPER", env!("CARGO_BIN_EXE_ravust")).env("RAVUST_TEST_CARGO", "nobody.exe").env("TEMP", self.temp()).env("TMP", self.temp());
        for v in ["RUSTC_WORKSPACE_WRAPPER", "RAVUST_COLD_GB", "RAVUST_COLD_PACK", "RUSTFLAGS"] { c.env_remove(v); }
        c
    }
    /// What the program prints after a build, and the notes about the package.
    pub fn build(&self, app: &str, env: &[(&str, &str)]) -> (String, String) {
        let _ = fs::remove_file(self.root.join("log"));
        let o = self.command("cargo", app).args(["run", "--offline"]).envs(env.iter().copied()).output().unwrap();
        assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
        (String::from_utf8_lossy(&o.stdout).trim().to_owned(), fs::read_to_string(self.root.join("log")).unwrap_or_default())
    }
    /// Exit code and what was said.
    pub fn ravust(&self, args: &[&str]) -> (i32, String) {
        let o = self.command(env!("CARGO_BIN_EXE_ravust"), "first").args(args).output().unwrap();
        (o.status.code().unwrap(), format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr)))
    }
    pub fn json(&self, args: &[&str]) -> serde_json::Value { let (code, text) = self.ravust(args); assert_eq!(code, 0, "{text}"); serde_json::from_str(&text).unwrap() }
    /// An entry made by hand, last used some days ago.
    pub fn entry(&self, name: &str, megabytes: usize, days: u64, script: bool) {
        let dir = self.store().join("entry").join(name);
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("libx.rlib"), vec![7; megabytes << 20]).unwrap();
        if script { fs::write(dir.join("stdout"), "").unwrap(); }
        fs::write(dir.join("contents"), format!("{} libx.rlib", megabytes << 20)).unwrap();
        fs::File::options().write(true).open(dir.join("contents")).unwrap().set_modified(SystemTime::now() - Duration::from_secs(days * 86400 + 60)).unwrap();
    }
    pub fn left(&self) -> Vec<String> { let mut l: Vec<String> = fs::read_dir(self.store().join("entry")).into_iter().flatten().map(|e| e.unwrap().file_name().into_string().unwrap()).collect(); l.sort(); l }
    pub fn libraries(&self, below: &str) -> Vec<PathBuf> {
        fn walk(d: &Path, all: &mut Vec<PathBuf>) { for e in fs::read_dir(d).unwrap().map(|e| e.unwrap().path()) { if e.is_dir() { walk(&e, all); } else if e.extension().is_some_and(|x| x == "rlib") && e.file_name().unwrap().to_string_lossy().starts_with("libdep") { all.push(e); } } }
        let mut all = Vec::new();
        walk(&self.root.join(below), &mut all);
        all
    }
    pub fn is_working(&self) -> bool { fs::read_dir(self.temp()).unwrap().map(|e| e.unwrap().path()).find(|f| f.file_name().unwrap().to_string_lossy().starts_with("ravust-worker-")).is_some_and(|f| fs::File::options().write(true).open(f).unwrap().try_lock().is_err()) }
    /// Until the process beside the build has taken up its work. It gets only the time that nobody else wants, so on a full computer the build can be over before it has begun. It holds its file first and
    /// then takes the mark away.
    pub fn begun(&self) {
        let begun = Instant::now();
        while self.store().join("new").is_file() && !self.is_working() { assert!(begun.elapsed() < Duration::from_secs(60), "it never begins"); std::thread::sleep(Duration::from_millis(20)); }
    }
    /// Until the process beside the build has ended.
    pub fn rest(&self) {
        let begun = Instant::now();
        while self.is_working() || self.store().join("new").is_file() { assert!(begun.elapsed() < Duration::from_secs(120), "it never ends"); std::thread::sleep(Duration::from_millis(100)); }
    }
}
