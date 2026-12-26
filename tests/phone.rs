//! A crate that is also asked for as a static library and as a DLL, for phones (`src/phone.rs`). When it exports nothing, both are left out, and
//! whoever uses them all the same hears of it. When it exports something, both are what rustc makes.
#![cfg(windows)]
#![allow(clippy::unwrap_used, clippy::panic, clippy::expect_used)]

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

/// Loads a DLL and looks for a function: `0 0` when Windows does not load it.
const LOAD: &str = r#"unsafe extern "system" { fn LoadLibraryW(name: *const u16) -> isize; fn GetProcAddress(h: isize, name: *const u8) -> usize; fn SetErrorMode(mode: u32) -> u32; }
fn main() { let a: Vec<String> = std::env::args().collect(); let name: Vec<u16> = a[1].encode_utf16().chain([0]).collect(); let f = format!("{}\0", a[2]);
unsafe { SetErrorMode(1); let h = LoadLibraryW(name.as_ptr()); println!("{} {}", u32::from(h != 0), u32::from(h != 0 && GetProcAddress(h, f.as_ptr()) != 0)); } }
"#;

struct Place { root: PathBuf }

impl Place {
    fn new(name: &str, lib: &str) -> Self {
        let p = Self { root: Path::new(env!("CARGO_TARGET_TMPDIR")).join("phone").join(name) };
        let _ = fs::remove_dir_all(&p.root);
        p.write("Cargo.toml", "[package]\nname = \"app\"\nversion = \"0.1.0\"\nedition = \"2024\"\n[lib]\nname = \"app_lib\"\ncrate-type = [\"staticlib\", \"cdylib\", \"rlib\"]\n[workspace]\n");
        p.write("src/lib.rs", lib);
        p.write("src/main.rs", "fn main() { app_lib::run() }\n");
        p
    }
    fn write(&self, file: &str, text: &str) {
        let f = self.root.join(file);
        fs::create_dir_all(f.parent().unwrap()).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(20));
        fs::write(f, text).unwrap();
    }
    fn cargo(&self, args: &[&str], env: &[(&str, &str)]) -> (String, String) {
        let mut c = Command::new("cargo");
        for v in ["RUSTC_WORKSPACE_WRAPPER", "RUSTFLAGS", "CARGO_INCREMENTAL", "RAVUST_PHONE"] { c.env_remove(v); }
        let o = c.current_dir(&self.root).args(args).arg("--offline").env("CARGO_TARGET_DIR", self.root.join("target")).env("RUSTC_WRAPPER", env!("CARGO_BIN_EXE_ravust")).env("RAVUST_COLD_DIR", self.root.join("store")).env("RAVUST_COLD_PACK", "0").envs(env.iter().copied()).output().unwrap();
        let said = String::from_utf8_lossy(&o.stderr).into_owned();
        assert!(o.status.success(), "{said}");
        (String::from_utf8_lossy(&o.stdout).trim().to_owned(), said)
    }
    fn file(&self, name: &str) -> PathBuf { self.root.join("target/debug").join(name) }
    fn size(&self, name: &str) -> u64 { fs::metadata(self.file(name)).unwrap().len() }
    /// Does Windows load the DLL, and does it have this function?
    fn loads(&self, function: &str) -> (bool, bool) {
        // Not the file itself: the next build wants to write it.
        let copy = self.root.join("copy.dll");
        fs::copy(self.file("app_lib.dll"), &copy).unwrap();
        let load = self.root.join("load.exe");
        if !load.is_file() { self.write("load.rs", LOAD); assert!(Command::new("rustc").current_dir(&self.root).args(["--edition=2024", "load.rs", "-o", "load.exe"]).status().unwrap().success()); }
        let o = Command::new(load).arg(&copy).arg(function).output().unwrap();
        match String::from_utf8_lossy(&o.stdout).trim() { "0 0" => (false, false), "1 0" => (true, false), "1 1" => (true, true), o => panic!("{o}") }
    }
    /// What the linker says to a program that takes the whole static library.
    fn whole(&self) -> String {
        self.write("other.rs", "fn main() {}\n");
        let o = Command::new("rustc").current_dir(&self.root).args(["other.rs", "-o", "other.exe"]).arg(format!("-Clink-arg=/WHOLEARCHIVE:{}", self.file("app_lib.lib").display())).output().unwrap();
        assert!(!o.status.success());
        String::from_utf8_lossy(&o.stderr).into_owned()
    }
}

const SMALL: u64 = 4096;

#[test]
fn left_out_while_nothing_is_exported() {
    let p = Place::new("nothing", "pub fn run() { println!(\"one\") }\n");
    assert_eq!(p.cargo(&["run"], &[]).0, "one");
    assert!(p.size("app_lib.lib") < SMALL && p.loads("run") == (true, false), "the first DLL is a real one: it shows that nothing is exported");
    p.write("src/lib.rs", "pub fn run() { println!(\"two\") }\n");
    assert_eq!(p.cargo(&["run"], &[]).0, "two");
    assert!(p.size("app_lib.lib") < SMALL && p.size("app_lib.dll") < SMALL && !p.loads("run").0);
    assert!(p.whole().contains("left_out_by_"), "{}", p.whole());
    let o = Command::new(p.root.join("load.exe")).arg(p.root.join("copy.dll")).arg("run").output().unwrap();
    let said = String::from_utf8_lossy(&o.stderr).into_owned();
    assert_eq!(said.matches("RAVUST_PHONE=1").count(), 1, "{said}");
    assert!(!p.cargo(&["build"], &[]).1.contains("Compiling"));
    // Now there is something to call.
    p.write("src/lib.rs", "pub fn run() { println!(\"three\") }\n#[unsafe(no_mangle)] pub extern \"C\" fn reach() -> u32 { 3 }\n");
    assert_eq!(p.cargo(&["run"], &[]).0, "three");
    assert!(p.size("app_lib.lib") > 1 << 20 && p.loads("reach") == (true, true));
    p.write("src/lib.rs", "pub fn run() { println!(\"four\") }\n#[unsafe(no_mangle)] pub extern \"C\" fn reach_more() -> u32 { 3 }\n");
    assert_eq!(p.cargo(&["run"], &[]).0, "four");
    assert!(p.size("app_lib.lib") > 1 << 20 && p.loads("reach_more") == (true, true));
    assert!(!p.cargo(&["build"], &[]).1.contains("Compiling"));
    // And gone again: the first build after it notices, the next one leaves both out.
    for n in ["five", "six", "seven"] { p.write("src/lib.rs", &format!("pub fn run() {{ println!(\"{n}\") }}\n")); assert_eq!(p.cargo(&["run"], &[]).0, n); }
    assert!(p.size("app_lib.lib") < SMALL && p.size("app_lib.dll") < SMALL);
    p.write("src/lib.rs", "pub fn run() { println!(\"eight\") }\n");
    p.cargo(&["build"], &[("RAVUST_PHONE", "1")]);
    assert!(p.size("app_lib.lib") > 1 << 20 && p.loads("run").0);
}

/// Something that runs when the DLL is loaded is a use of it, and a release build is what is handed on.
#[test]
fn what_rustc_makes_in_every_other_case() {
    let start = |n: u32| format!("pub fn run() {{ println!(\"{n}\") }}\n#[used] #[unsafe(link_section = \".CRT$XCU\")] static START: extern \"C\" fn() = {{ extern \"C\" fn f() {{}} f }};\n");
    let p = Place::new("start", &start(1));
    for n in 1..4 { p.write("src/lib.rs", &start(n)); assert_eq!(p.cargo(&["run"], &[]).0, n.to_string()); assert!(p.size("app_lib.lib") > 1 << 20 && p.loads("run").0, "{n}"); }
    let p = Place::new("release", "pub fn run() { println!(\"1\") }\n");
    p.cargo(&["build", "--release"], &[]);
    p.write("src/lib.rs", "pub fn run() { println!(\"2\") }\n");
    p.cargo(&["build", "--release"], &[]);
    assert!(fs::metadata(p.root.join("target/release/app_lib.lib")).unwrap().len() > 1 << 20);
}

/// Another crate of the project, and a library that its build script makes, keep their file name when they are edited. What they begin to export or
/// to do when the DLL is loaded has to be in the next DLL.
#[test]
fn another_crate_of_the_project_begins_to_give_something() {
    let part = |more: &str| format!("pub fn part() -> u32 {{ {} }}\n{more}\n", if more.contains("fn more") { "more()" } else { "1" });
    let export = "#[unsafe(no_mangle)] pub extern \"C\" fn reach() -> u32 { 5 }\npub fn uses() -> u32 { reach() }\n";
    // As an object of C with `__declspec(dllexport)`: rustc knows nothing of it.
    let asks = "unsafe extern \"C\" { fn reach() -> u32; }\nstd::arch::global_asm!(\".globl reach\", \"reach:\", \"mov eax, 5\", \"ret\", \".section .drectve,\\\"yn\\\"\", \".ascii \\\" /EXPORT:reach \\\"\", \".text\");\npub fn more() -> u32 { unsafe { reach() } }\n#[used] static USES: fn() -> u32 = more;\n";
    let start = "#[used] #[unsafe(link_section = \".CRT$XCU\")] static START: extern \"C\" fn() = { extern \"C\" fn f() { println!(\"started\"); } f };\n";
    let mut bad = Vec::new();
    for (name, more) in [("export", export), ("asks", asks), ("start", start)] {
        let p = Place::new(name, "pub fn run() { println!(\"{}\", part::part()) }\n");
        p.write("Cargo.toml", "[package]\nname = \"app\"\nversion = \"0.1.0\"\nedition = \"2024\"\n[lib]\nname = \"app_lib\"\ncrate-type = [\"staticlib\", \"cdylib\", \"rlib\"]\n[workspace]\n[dependencies]\npart = { path = \"part\" }\n");
        p.write("part/Cargo.toml", "[package]\nname = \"part\"\nversion = \"0.1.0\"\nedition = \"2024\"\n");
        p.write("part/src/lib.rs", &part(""));
        p.cargo(&["run"], &[]);
        p.write("part/src/lib.rs", &part("// again"));
        p.cargo(&["run"], &[]);
        assert!(!p.loads("reach").0, "{name}: left out while nothing is given");
        p.write("part/src/lib.rs", &part(more));
        p.cargo(&["run"], &[]);
        let said = || { fs::copy(p.file("app_lib.dll"), p.root.join("copy.dll")).unwrap(); let o = Command::new(p.root.join("load.exe")).arg(p.root.join("copy.dll")).arg("reach").output().unwrap(); String::from_utf8_lossy(&o.stdout).split_whitespace().collect::<Vec<_>>().join(" ") };
        let with = said();
        p.cargo(&["build"], &[("RUSTC_WRAPPER", ""), ("CARGO_TARGET_DIR", p.root.join("plain").to_str().unwrap())]);
        fs::copy(p.root.join("plain/debug/app_lib.dll"), p.root.join("copy.dll")).unwrap();
        let o = Command::new(p.root.join("load.exe")).arg(p.root.join("copy.dll")).arg("reach").output().unwrap();
        let without = String::from_utf8_lossy(&o.stdout).split_whitespace().collect::<Vec<_>>().join(" ");
        println!("{name}: {with}, cargo {without}, library {}", p.size("app_lib.lib"));
        if with != without { bad.push(format!("{name}: {with} instead of {without}")); }
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}
