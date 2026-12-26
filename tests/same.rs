//! When everything that goes into a program is the same, it is not linked again.
#![cfg(windows)]
#![allow(clippy::unwrap_used, clippy::panic)]

mod pressed;

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

struct Project { root: PathBuf }

impl Project {
    fn new(name: &str) -> Self { Self::below(Path::new(env!("CARGO_TARGET_TMPDIR")), name) }
    fn below(top: &Path, name: &str) -> Self {
        let p = Self { root: top.join(name) };
        let _ = fs::remove_dir_all(&p.root);
        p.write("Cargo.toml", "[package]\nname = \"app\"\nversion = \"0.1.0\"\nedition = \"2024\"\n[dependencies]\nlow = { path = \"low\" }\n[workspace]\n");
        p.write("low/Cargo.toml", "[package]\nname = \"low\"\nversion = \"0.1.0\"\nedition = \"2024\"\n");
        p
    }
    fn write(&self, file: &str, text: &str) {
        std::thread::sleep(std::time::Duration::from_millis(20));
        let f = self.root.join(file);
        fs::create_dir_all(f.parent().unwrap()).unwrap();
        fs::write(f, text).unwrap();
    }
    /// Runs cargo with the tool, and says what the program or its tests printed and how many programs were linked.
    fn cargo(&self, what: &str) -> (String, usize) {
        let _ = fs::remove_file(self.root.join("times.link"));
        let o = Command::new(env!("CARGO")).args([what, "--offline"]).args((what == "test").then_some(["--", "--no-capture"]).into_iter().flatten()).current_dir(&self.root).env("CARGO_TARGET_DIR", self.root.join("with")).env("RUSTC_WRAPPER", env!("CARGO_BIN_EXE_ravust")).env("RAVUST_COLD_DIR", self.root.join("store")).env("RAVUST_COLD_PACK", "0").env("RAVUST_HANDS_OFF", "0").env("RAVUST_TEST_KEYS", self.root.join("keys")).env("RAVUST_TIMES", self.root.join("times")).env_remove("RUSTC_WORKSPACE_WRAPPER").env_remove("RUSTFLAGS").output().unwrap();
        assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
        (String::from_utf8_lossy(&o.stdout).into_owned(), fs::read_to_string(self.root.join("times.link")).unwrap_or_default().lines().filter(|l| l.starts_with("== app-")).count())
    }
}

/// `main` is not in the test program, so an edit there leaves it as it was.
#[test]
fn a_test_program_without_the_edited_code() {
    let p = Project::new("same-tests");
    let app = |n: u32, seen: u32| format!("fn seen() -> u32 {{ {seen} + low::n() }}\nfn main() {{ println!(\"{{}} {{}}\", seen(), {n}); }}\n#[test] fn t() {{ println!(\"seen {{}}\", seen()); }}\n");
    p.write("low/src/lib.rs", "pub fn n() -> u32 { 100 }\n");
    p.write("src/main.rs", &app(1, 1));
    assert_eq!(p.cargo("test").1, 1);
    for n in 2..4 {
        p.write("src/main.rs", &app(n, 1));
        let (said, links) = p.cargo("test");
        assert!(said.contains("seen 101"), "{said}");
        assert_eq!(links, 0, "edit {n} is not in the test program");
        assert_eq!(p.cargo("test").1, 0);
    }
    // Code that the tests use, here and in the library.
    p.write("src/main.rs", &app(3, 2));
    let (said, links) = p.cargo("test");
    assert!(said.contains("seen 102") && links == 1, "{links}: {said}");
    p.write("low/src/lib.rs", "pub fn n() -> u32 { 200 }\n");
    assert!(p.cargo("test").0.contains("seen 202"));
    // Text that is no code: the library is made anew, and nothing in it that a program could hold.
    p.write("low/src/lib.rs", "pub fn n() -> u32 { 200 } // more\n");
    let (said, links) = p.cargo("test");
    assert!(said.contains("seen 202") && links == 0, "{links}: {said}");
}

/// The program is not taken when somebody has worked on it, and not after a file that goes into it became another one.
#[test]
fn a_program_that_is_not_the_one_of_last_time() {
    let p = Project::new("same-other");
    p.write("low/src/lib.rs", "pub fn n() -> u32 { 100 }\n");
    let app = |more: &str| format!("fn main() {{ println!(\"{{}}\", low::n()); }}{more}\n");
    p.write("src/main.rs", &app(""));
    assert_eq!(p.cargo("run").1, 1);
    p.write("src/main.rs", &app(" // a"));
    assert_eq!(p.cargo("run"), ("100\n".to_owned(), 0));
    // As a tool that signs programs does it.
    let exe = p.root.join("with/debug/app.exe");
    let mut b = fs::read(&exe).unwrap();
    b.extend([0; 16]);
    std::thread::sleep(std::time::Duration::from_millis(20));
    fs::File::options().write(true).truncate(true).open(&exe).and_then(|mut f| std::io::Write::write_all(&mut f, &b)).unwrap();
    p.write("src/main.rs", &app(" // b"));
    assert_eq!(p.cargo("run"), ("100\n".to_owned(), 1));
    assert_eq!(fs::read(&exe).unwrap().len() + 16, b.len());
    // A build script gives another library of C, or here another argument, for the linker.
    p.write("build.rs", "fn main() { println!(\"cargo::rustc-link-arg-bins=/STACK:4194304\"); }\n");
    assert_eq!(p.cargo("run"), ("100\n".to_owned(), 1));
}

/// There and back again: the program of a branch that was built before is not linked again, and it is the one of that branch.
#[test]
fn back_on_an_earlier_branch() {
    let p = Project::new("same-back");
    let branch = |n: u32| {
        // As git does it.
        p.write(".git/HEAD", &format!("ref: refs/heads/b{n}\n"));
        p.write("low/src/lib.rs", &format!("pub fn n() -> u32 {{ {n} }}\npub fn text{n}() -> String {{ format!(\"low {n}\") }}\n"));
        p.write("src/main.rs", &format!("fn main() {{ println!(\"{n} {{}} {{}}\", low::n(), low::text{n}()); }}\n"));
        let (said, links) = p.cargo("run");
        assert_eq!(said, format!("{n} {n} low {n}\n"));
        links
    };
    assert_eq!([branch(1), branch(2)], [1, 1]);
    assert_eq!([branch(1), branch(2), branch(1), branch(2)], [0; 4]);
    // An edit after the way back is a new program, and the others are still there.
    assert_eq!([branch(3), branch(1), branch(2), branch(3)], [1, 0, 0, 0]);
    // The oldest goes first, and what lies there does not grow without end.
    for n in 4..9 { assert_eq!(branch(n), 1); }
    assert_eq!([branch(8), branch(1)], [0, 1]);
    let units = p.root.join("with/debug/.ravust");
    for unit in fs::read_dir(units).unwrap().map(|e| e.unwrap().path().join("last")).filter(|l| l.is_dir()) { assert!(fs::read_dir(unit).unwrap().count() <= 5); }
}

/// The linker is at work when somebody writes a library. The program holds the one of before, and nobody may find it by the new one.
#[cfg(debug_assertions)]
#[test]
fn a_library_that_changes_while_the_linker_works() {
    let p = Project::new("same-while");
    p.write("low/src/lib.rs", "pub fn n() -> u32 { 1 }\n");
    fs::create_dir_all(p.root.join("libs")).unwrap();
    let rustc = |args: &[&str]| assert!(Command::new("rustc").current_dir(&p.root).args(args).status().unwrap().success());
    for n in [100, 200] {
        p.write("extra.rs", &format!("#![no_std]\n#[unsafe(no_mangle)] pub extern \"C\" fn extra() -> u32 {{ {n} }}\n#[unsafe(no_mangle)] pub static __imp_extra: extern \"C\" fn() -> u32 = extra;\n"));
        rustc(&["--edition=2024", "--crate-type=rlib", "--crate-name=extra", "-o", &format!("{n}.lib"), "extra.rs"]);
    }
    fs::copy(p.root.join("100.lib"), p.root.join("libs/extra.lib")).unwrap();
    // The linker of this project works, and then the library is another one. Only after that the tool looks at it.
    p.write("slow.rs", "fn main() { let r = std::env::var(\"ROOT\").unwrap(); let c = std::process::Command::new(\"rust-lld\").args([\"-flavor\", \"link\"]).args(std::env::args_os().skip(1)).status().unwrap(); if !std::path::Path::new(&format!(\"{r}/written\")).exists() { std::fs::copy(format!(\"{r}/200.lib\"), format!(\"{r}/libs/extra.lib\")).unwrap(); std::fs::write(format!(\"{r}/written\"), \"\").unwrap(); } std::process::exit(c.code().unwrap()) }\n");
    rustc(&["slow.rs", "-o", "slow.exe"]);
    p.write("src/main.rs", "#[link(name = \"extra\", kind = \"dylib\")] unsafe extern \"C\" { fn extra() -> u32; }\nfn main() { println!(\"{} {}\", low::n(), unsafe { extra() }); }\n");
    let sys = Command::new("rustc").args(["--print", "sysroot"]).output().unwrap();
    let lld = Path::new(String::from_utf8(sys.stdout).unwrap().trim()).join("lib/rustlib/x86_64-pc-windows-msvc/bin");
    let path = std::env::join_paths(std::iter::once(lld).chain(std::env::split_paths(&std::env::var_os("PATH").unwrap()))).unwrap();
    let build = || {
        let o = Command::new(env!("CARGO")).args(["run", "--offline"]).current_dir(&p.root).env("PATH", &path).env("ROOT", &p.root).env("RAVUST_TEST_LATE", p.root.join("written")).env("RAVUST_ONCE", "0").env("CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_LINKER", p.root.join("slow.exe")).env("RUSTFLAGS", format!("-Lnative={}", p.root.join("libs").display())).env("CARGO_TARGET_DIR", p.root.join("with")).env("RUSTC_WRAPPER", env!("CARGO_BIN_EXE_ravust")).env("RAVUST_COLD_DIR", p.root.join("store")).env("RAVUST_COLD_PACK", "0").env_remove("RUSTC_WORKSPACE_WRAPPER").output().unwrap();
        assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
        String::from_utf8_lossy(&o.stdout).into_owned()
    };
    assert_eq!(build(), "1 100\n", "the example itself is wrong");
    assert!(p.root.join("written").exists());
    let text = fs::read_to_string(p.root.join("src/main.rs")).unwrap();
    p.write("src/main.rs", &format!("{text}// more\n"));
    assert_eq!(build(), "1 200\n");
}

/// After a build the libraries of build scripts are compressed, and they get second names. That changes nothing in them, and the way back to a branch
/// needs no linker.
#[test]
fn a_library_that_only_looks_changed() {
    let Some(top) = pressed::folder("look") else { return };
    let p = Project::below(&top, "same-look");
    p.write("low/src/lib.rs", "pub fn n() -> u32 { 1 }\n");
    p.write("extra.rs", "#![no_std]\n#[unsafe(no_mangle)] pub extern \"C\" fn extra() -> u32 { 100 }\n");
    fs::create_dir_all(p.root.join("libs")).unwrap();
    let mut rustc = Command::new("rustc");
    rustc.current_dir(&p.root).args(["--edition=2024", "--crate-type=rlib", "--crate-name=extra", "-o", "libs/extra.lib", "extra.rs"]);
    assert!(rustc.status().unwrap().success());
    p.write("build.rs", "fn main() { println!(\"cargo::rerun-if-changed=build.rs\\ncargo::rustc-link-search=native={}/libs\\ncargo::rustc-link-lib=dylib=extra\", std::env::var(\"CARGO_MANIFEST_DIR\").unwrap()); }\n");
    let branch = |n: u32| {
        p.write("src/main.rs", &format!("unsafe extern \"C\" {{ fn extra() -> u32; }}\nfn main() {{ println!(\"{n} {{}} {{}}\", low::n(), unsafe {{ extra() }}); }}\n"));
        let (said, links) = p.cargo("run");
        assert_eq!(said, format!("{n} 1 100\n"));
        links
    };
    assert_eq!([branch(1), branch(2)], [1, 1]);
    fs::hard_link(p.root.join("libs/extra.lib"), p.root.join("second-name")).unwrap();
    let small = Command::new("compact").args(["/c", "/a", "/exe:xpress16k"]).arg(p.root.join("libs/extra.lib")).stdout(std::process::Stdio::null()).status();
    assert!(small.unwrap().success());
    let library = p.root.join("libs/extra.lib");
    assert!(ravust_os::size_on_disk(&library).unwrap() < fs::metadata(&library).unwrap().len(), "it is not compressed");
    assert_eq!([branch(1), branch(2)], [0, 0]);
}

/// A library that a build script writes anew where it lies: the folder has the time of before, and sometimes the library itself, too.
#[test]
fn a_library_that_is_written_in_place() {
    const SCRIPT: &str = r##"use std::{env, fs, process::Command, time::{Duration, SystemTime}};
fn main() {
    println!("cargo::rerun-if-changed=value.txt");
    let (out, here) = (env::var("OUT_DIR").unwrap(), env::var("CARGO_MANIFEST_DIR").unwrap());
    let n = fs::read_to_string("value.txt").unwrap();
    fs::write(format!("{out}/extra.rs"), format!("#![no_std]\n#[unsafe(no_mangle)] pub extern \"C\" fn extra() -> u32 {{ {n} }}\n")).unwrap();
    assert!(Command::new(env::var("RUSTC").unwrap()).args(["--edition=2024", "--crate-type=rlib", "--crate-name=extra", "-o"]).arg(format!("{out}/extra.lib")).arg(format!("{out}/extra.rs")).status().unwrap().success());
    fs::create_dir_all("libs").unwrap();
    fs::copy(format!("{out}/extra.lib"), "libs/extra.lib").unwrap();
    if TIMED { fs::File::options().write(true).open("libs/extra.lib").unwrap().set_modified(SystemTime::UNIX_EPOCH + Duration::from_secs(1_500_000_000)).unwrap(); }
    println!("cargo::rustc-link-search=native={here}/libs");
    println!("ARGUMENT");
}
"##;
    let mut bad = Vec::new();
    for (name, argument, timed) in [
        ("by its name", "cargo::rustc-link-lib=dylib=extra", false), ("equal size and time", "cargo::rustc-link-lib=dylib=extra", true),
        ("a default library", "cargo::rustc-link-arg-bins=/DEFAULTLIB:extra.lib", false), ("a default library without its ending", "cargo::rustc-link-arg-bins=/DEFAULTLIB:extra", false),
        ("a whole library", "cargo::rustc-link-arg-bins=/WHOLEARCHIVE:extra.lib", false),
    ] {
        let p = Project::new(&format!("same-lib {name}"));
        p.write("low/src/lib.rs", "pub fn n() -> u32 { 1 }\n");
        p.write("value.txt", "100");
        p.write("build.rs", &SCRIPT.replace("TIMED", &timed.to_string()).replace("ARGUMENT", argument));
        p.write("src/main.rs", "unsafe extern \"C\" { fn extra() -> u32; }\nfn main() { println!(\"{}\", unsafe { extra() }); }\n");
        assert_eq!(p.cargo("run").0, "100\n", "{name}");
        p.write("value.txt", "200");
        let (said, links) = p.cargo("run");
        if said != "200\n" { bad.push(format!("{name}: {links} links, says {said}")); }
    }
    assert!(bad.is_empty(), "{} are the program of before\n{}", bad.len(), bad.join("\n"));
}
