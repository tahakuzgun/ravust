//! One image of the packages serves many programs (`src/once.rs`). Each has to be the program that an ordinary link makes of the same things.
#![cfg(windows)]
#![allow(clippy::unwrap_used, clippy::panic)]

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

struct Place { root: PathBuf, bad: Vec<String>, name: String }

/// A library for the linker with one function, as a build script makes it with a compiler for C.
const MAKE: &str = r##"fn library(out: &str, name: &str, source: &str) {
    let from = format!("{out}/{name}.rs"); std::fs::write(&from, format!("#![no_std]\n{source}\n")).unwrap();
    assert!(std::process::Command::new(std::env::var("RUSTC").unwrap()).args(["--edition=2024", "--crate-type=rlib", "-Ccodegen-units=1", "--crate-name", name, "-o"]).arg(format!("{out}/{name}.lib")).arg(&from).status().unwrap().success());
}
"##;

impl Place {
    fn new(name: &str) -> Self {
        let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join("shared-image").join(name);
        let _ = fs::remove_dir_all(&root);
        Self { root, bad: Vec::new(), name: name.into() }
    }
    fn write(&self, file: &str, text: &str) {
        let f = self.root.join(file);
        fs::create_dir_all(f.parent().unwrap()).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(20));
        fs::write(f, text).unwrap();
    }
    fn package(&self, name: &str, lib: &str, build: &str) {
        self.write(&format!("packages/{name}/Cargo.toml"), &format!("[package]\nname = \"{name}\"\nversion = \"0.1.0\"\nedition = \"2024\"\n"));
        self.write(&format!("packages/{name}/.cargo-checksum.json"), "{\"files\":{}}");
        self.write(&format!("packages/{name}/src/lib.rs"), lib);
        if !build.is_empty() { self.write(&format!("packages/{name}/build.rs"), &format!("{MAKE}{build}")); }
    }
    fn app(&self, at: &str, needs: &[&str], main: &str) {
        self.write(&format!("{at}/.cargo/config.toml"), &format!("[source.crates-io]\nreplace-with = \"folder\"\n[source.folder]\ndirectory = '{}'\n", self.root.join("packages").display()));
        self.write(&format!("{at}/Cargo.toml"), &format!("[package]\nname = \"app\"\nversion = \"0.1.0\"\nedition = \"2024\"\n[workspace]\n[dependencies]\n{}", needs.iter().map(|n| format!("{n} = \"0.1.0\"\n")).collect::<String>()));
        self.write(&format!("{at}/src/main.rs"), main);
    }
    fn command(&self, program: &str, at: &str, tool: bool) -> Command {
        let mut c = Command::new(program);
        for v in ["RUSTC_WORKSPACE_WRAPPER", "RUSTFLAGS", "CARGO_INCREMENTAL"] { c.env_remove(v); }
        c.current_dir(self.root.join(at)).env("CARGO_TARGET_DIR", self.root.join(at).join(if tool { "with" } else { "without" })).env("RUSTC_WRAPPER", if tool { env!("CARGO_BIN_EXE_ravust") } else { "" })
            .env("RAVUST_COLD_DIR", self.root.join("store")).env("RAVUST_COLD_PACKAGES", self.root.join("packages")).env("RAVUST_COLD_LOG", self.root.join("log")).env("RAVUST_TEST_CARGO", "nobody.exe")
            .env("RAVUST_COLD_PACK", "0").env("RAVUST_ONCE", "1");
        c
    }
    /// The same as cargo alone? And was the program one of two parts?
    fn both(&mut self, at: &str, env: &[(&str, &str)], what: &str) -> bool {
        let _ = fs::remove_file(self.root.join("log"));
        let run = |tool: bool| { let o = self.command("cargo", at, tool).envs(env.iter().copied()).args(["run", "--offline"]).output().unwrap(); assert!(o.status.success() || !tool, "{what}: {}", String::from_utf8_lossy(&o.stderr)); assert!(o.status.success(), "cargo alone, {what}: {}", String::from_utf8_lossy(&o.stderr)); String::from_utf8_lossy(&o.stdout).trim().to_owned() };
        let (with, without) = (run(true), run(false));
        let split = fs::read(self.root.join(at).join("with/debug/app.exe")).unwrap().windows(18).any(|w| w == b"p\0a\0c\0k\0a\0g\0e\0s\0-\0");
        println!("{} {what}: {with}, cargo {without}, in two parts {split}", self.name);
        if with != without { self.bad.push(format!("{} {what}: {with} instead of {without}, in two parts {split}", self.name)); }
        split
    }
    fn quiet(&self) {
        assert!(self.command(env!("CARGO_BIN_EXE_ravust"), ".", true).arg("tidy-store").arg(self.root.join("store")).env_remove("RAVUST_COLD_PACK").status().unwrap().success());
        println!("{}", fs::read_to_string(self.root.join("log")).unwrap_or_default().lines().filter(|l| l.contains("image")).collect::<Vec<_>>().join("\n"));
    }
    fn end(self) { assert!(self.bad.is_empty(), "{}", self.bad.join("\n")); }
}

fn library(file: &Path, n: u32) {
    let from = file.with_extension("rs");
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::thread::sleep(std::time::Duration::from_millis(20));
    fs::write(&from, format!("#![no_std]\n#[unsafe(no_mangle)] pub extern \"C\" fn extra() -> u32 {{ {n} }}\n")).unwrap();
    assert!(Command::new("rustc").args(["--edition=2024", "--crate-type=rlib", "--crate-name=extra", "-o"]).arg(file).arg(&from).status().unwrap().success());
}

/// A package asks for `extra.lib`, and the person has put it where the linker looks by itself: beside `Cargo.toml`, or in a folder of the variable `LIB`.
#[test]
fn a_library_that_the_person_brings() {
    for way in ["beside", "variable"] {
        let mut p = Place::new(way);
        p.package("dep", "unsafe extern \"C\" { fn extra() -> u32; }\npub fn get() -> u32 { unsafe { extra() } }\n", "fn main() { println!(\"cargo::rustc-link-lib=extra\"); }\n");
        for (at, n) in [("first", 100), ("second", 200)] {
            p.app(at, &["dep"], "fn main() { println!(\"{}\", dep::get()); }\n");
            library(&p.root.join(at).join(if way == "beside" { "extra.lib" } else { "libs/extra.lib" }), n);
        }
        let lib = |p: &Place, at: &str| if way == "beside" { std::env::var("LIB").unwrap_or_default() } else { format!("{};{}", p.root.join(at).join("libs").display(), std::env::var("LIB").unwrap_or_default()) };
        let (first, second) = (lib(&p, "first"), lib(&p, "second"));
        let set = |v: &'static str| v;
        let env = |l: &str| if way == "beside" { Vec::new() } else { vec![(set("LIB"), l.to_owned())] };
        let go = |p: &mut Place, at: &str, l: &str, what: &str| { let e = env(l); p.both(at, &e.iter().map(|(k, v)| (*k, v.as_str())).collect::<Vec<_>>(), what) };
        go(&mut p, "first", &first, "first");
        p.quiet();
        p.write("first/src/main.rs", "fn main() { println!(\"edited {}\", dep::get()); }\n");
        go(&mut p, "first", &first, "edited");
        library(&p.root.join(if way == "beside" { "first/extra.lib" } else { "first/libs/extra.lib" }), 300);
        p.write("first/src/main.rs", "fn main() { println!(\"another library {}\", dep::get()); }\n");
        go(&mut p, "first", &first, "another library");
        go(&mut p, "second", &second, "second folder");
        p.end();
    }
}

/// Two packages bring a library of C with the same name in it, in different versions. The linker takes the first one, and which one that is changes with the order of the packages, which follows the source.
#[test]
fn one_name_in_two_packages() {
    let mut p = Place::new("order");
    for (n, v) in [("aaa", 1), ("bbb", 2)] {
        p.package(n, &format!("unsafe extern \"C\" {{ fn who() -> u32; }}\npub fn get() -> u32 {{ unsafe {{ who() }} }}\n"),
            &format!("fn main() {{ let out = std::env::var(\"OUT_DIR\").unwrap(); library(&out, \"who_{n}\", \"#[unsafe(no_mangle)] pub extern \\\"C\\\" fn who() -> u32 {{ {v} }}\"); println!(\"cargo::rustc-link-search={{out}}\\ncargo::rustc-link-lib=who_{n}\"); }}\n"));
    }
    let (one, two) = ("use aaa::get as a; use bbb::get as b;\nfn main() { println!(\"X {} {}\", a(), b()); }\n", "use bbb::get as b; use aaa::get as a;\nfn main() { println!(\"X {} {}\", a(), b()); }\n");
    p.app("first", &["aaa", "bbb"], one);
    p.app("second", &["aaa", "bbb"], two);
    p.both("first", &[], "first");
    p.quiet();
    p.write("first/src/main.rs", &one.replace('X', "Y"));
    p.both("first", &[], "edited");
    p.write("first/src/main.rs", &two.replace('X', "Z"));
    p.both("first", &[], "the other order");
    p.both("second", &[], "second folder");
    p.end();
}

/// Two packages take functions of the same DLL of Windows without a library (`raw-dylib`). rustc makes one for each of them, and both have the same tables in them.
#[test]
fn two_packages_with_the_same_file_of_windows() {
    let mut p = Place::new("raw");
    for (n, f, v) in [("aaa", "GetCurrentProcessId", "std::process::id()"), ("bbb", "GetCurrentThreadId", "0")] {
        p.package(n, &format!("#[link(name = \"kernel32\", kind = \"raw-dylib\")] unsafe extern \"system\" {{ fn {f}() -> u32; fn GetACP() -> u32; }}\npub fn get() -> bool {{ unsafe {{ GetACP() != 0 && {f}() != {v}{} }} }}\n", if n == "aaa" { " + 1" } else { "" }), "");
    }
    let main = |w: &str| format!("fn main() {{ println!(\"{w} {{}} {{}}\", aaa::get(), bbb::get()); }}\n");
    p.app("first", &["aaa", "bbb"], &main("X"));
    p.both("first", &[], "first");
    p.quiet();
    p.write("first/src/main.rs", &main("Y"));
    if !p.both("first", &[], "edited") { p.bad.push("no image serves it".into()); }
    p.end();
}

/// The program loads the image with functions of Windows. When a generic function of a package calls them, the project has a copy of it, and the image has places for what it calls. Those are of
/// no use before the image is there (issue 26).
#[test]
fn a_project_that_calls_what_loads_the_image() {
    let mut p = Place::new("loads");
    p.package("dep", r#"#[link(name = "kernel32", kind = "raw-dylib")] unsafe extern "system" {
    fn LoadLibraryExW(n: *const u16, f: isize, how: u32) -> isize; fn GetStdHandle(n: u32) -> isize; fn WriteFile(h: isize, b: *const u8, n: u32, done: *mut u32, o: usize) -> i32;
    fn FatalAppExitW(a: u32, t: *const u16); fn ExitProcess(c: u32) -> !;
}
pub fn all<T: AsRef<str>>(name: T) -> bool { unsafe {
    let (name, mut done): (Vec<u16>, _) = (name.as_ref().encode_utf16().chain([0]).collect(), 0);
    if std::env::args().count() == 7 { FatalAppExitW(0, name.as_ptr()); ExitProcess(3) }
    LoadLibraryExW(name.as_ptr(), 0, 0) != 0 && WriteFile(GetStdHandle(-11i32 as u32), b"said ".as_ptr(), 5, &raw mut done, 0) != 0 && done == 5
} }
pub fn theirs() -> bool { all(String::from("kernel32.dll")) }
"#, "");
    let main = |word: &str| format!("fn main() {{ println!(\"{word} {{}} {{}}\", dep::theirs(), dep::all(\"kernel32.dll\")); }}\n");
    p.app("first", &["dep"], &main("X"));
    p.both("first", &[], "first");
    p.quiet();
    p.write("first/src/main.rs", &main("Y"));
    if !p.both("first", &[], "edited") { p.bad.push("no image serves it".into()); }
    p.end();
}

/// Two DLLs whose names differ only after the dot have tables of the same name, and the linker takes those of the first.
#[test]
fn two_files_of_windows_with_almost_one_name() {
    let p = Place::new("almost");
    for (n, file, f) in [("aaa", "winspool.drv", "DeletePrinterDriverA"), ("bbb", "winspool.dll", "DeletePrinterDriverW")] {
        p.package(n, &format!("#[link(name = \"{file}\", kind = \"raw-dylib\", modifiers = \"+verbatim\")] unsafe extern \"system\" {{ fn {f}(); }}\npub fn get() -> bool {{ {f} as *const () as usize != 0 }}\n"), "");
    }
    p.app("first", &["aaa", "bbb"], "fn main() { println!(\"{}\", std::env::args().count() == 1 || aaa::get() && bbb::get()); }\n");
    assert!(p.command("cargo", "first", true).args(["build", "--offline"]).output().unwrap().status.success());
    p.quiet();
    let log = fs::read_to_string(p.root.join("log")).unwrap();
    assert!(log.contains("DESCRIPTOR_winspool is in"), "{log}");
}

/// Packages that do something at the start do it in the order in which they are linked.
#[test]
fn the_order_of_the_starts() {
    let mut p = Place::new("starts");
    p.package("list", "pub static LIST: std::sync::Mutex<Vec<u32>> = std::sync::Mutex::new(Vec::new());\n", "");
    for (n, v) in [("aaa", 1), ("bbb", 2)] {
        p.package(n, &format!("extern \"C\" fn start() {{ list::LIST.lock().unwrap().push({v}); }}\n#[used] #[unsafe(link_section = \".CRT$XCU\")] static START: extern \"C\" fn() = start;\npub fn get() -> u32 {{ {v} }}\n"), "");
        p.write(&format!("packages/{n}/Cargo.toml"), &format!("[package]\nname = \"{n}\"\nversion = \"0.1.0\"\nedition = \"2024\"\n[dependencies]\nlist = \"0.1.0\"\n"));
    }
    let say = "fn main() { println!(\"X {} {} {:?}\", a(), b(), list::LIST.lock().unwrap()); }\n";
    let (one, two) = (format!("use aaa::get as a; use bbb::get as b;\n{say}"), format!("use bbb::get as b; use aaa::get as a;\n{say}"));
    p.app("first", &["aaa", "bbb", "list"], &one);
    p.app("second", &["aaa", "bbb", "list"], &two);
    p.both("first", &[], "first");
    p.quiet();
    p.write("first/src/main.rs", &one.replace('X', "Y"));
    p.both("first", &[], "edited");
    p.write("first/src/main.rs", &two.replace('X', "Z"));
    p.both("first", &[], "the other order");
    p.both("second", &[], "second folder");
    p.end();
}

/// The image of a program with more packages: what one of them brings must not take the place of what this program has.
#[test]
fn an_image_with_a_package_more() {
    let mut p = Place::new("more");
    for (n, v) in [("aaa", 1), ("bbb", 2)] {
        p.package(n, &format!("unsafe extern \"C\" {{ fn who() -> u32; }}\npub fn get() -> u32 {{ unsafe {{ who() }} }}\n"),
            &format!("fn main() {{ let out = std::env::var(\"OUT_DIR\").unwrap(); library(&out, \"who_{n}\", \"#[unsafe(no_mangle)] pub extern \\\"C\\\" fn who() -> u32 {{ {v} }}\"); println!(\"cargo::rustc-link-search={{out}}\\ncargo::rustc-link-lib=who_{n}\"); }}\n"));
    }
    p.app("first", &["aaa", "bbb"], "fn main() { println!(\"{} {}\", aaa::get(), bbb::get()); }\n");
    p.both("first", &[], "first");
    p.quiet();
    for n in ["bbb", "aaa"] { p.app(n, &[n], &format!("fn main() {{ println!(\"alone {{}}\", {n}::get()); }}\n")); p.both(n, &[], n); }
    p.end();
}

/// An object of a library that nobody asks for stays out of an ordinary program, with what it would do at the start.
#[test]
fn a_start_that_nobody_asks_for() {
    let mut p = Place::new("unasked");
    p.package("dep", "unsafe extern \"C\" { fn part() -> u32; }\n#[unsafe(no_mangle)] pub static mut RAN: u32 = 0;\npub fn get() -> u32 { unsafe { part() } }\npub fn ran() -> u32 { unsafe { RAN } }\npub mod other { unsafe extern \"C\" { fn asked() -> u32; } pub fn get() -> u32 { unsafe { asked() } } }\n",
        "fn main() { let out = std::env::var(\"OUT_DIR\").unwrap(); library(&out, \"parts\", \"#[unsafe(no_mangle)] pub extern \\\"C\\\" fn part() -> u32 { 5 }\"); library(&out, \"more\", \"unsafe extern \\\"C\\\" { static mut RAN: u32; } extern \\\"C\\\" fn start() { unsafe { RAN = 9; } } #[used] #[unsafe(link_section = \\\".CRT$XCU\\\")] static START: extern \\\"C\\\" fn() = start; #[unsafe(no_mangle)] pub extern \\\"C\\\" fn asked() -> u32 { 6 }\"); println!(\"cargo::rustc-link-search={out}\\ncargo::rustc-link-lib=parts\\ncargo::rustc-link-lib=more\"); }\n");
    p.app("first", &["dep"], "fn main() { println!(\"X {} {}\", dep::get(), dep::ran()); }\n");
    p.app("second", &["dep"], "fn main() { println!(\"X {} {} {}\", dep::get(), dep::ran(), dep::other::get()); }\n");
    for at in ["first", "second"] { p.both(at, &[], at); }
    p.quiet();
    for at in ["first", "second"] { let f = format!("{at}/src/main.rs"); let t = fs::read_to_string(p.root.join(&f)).unwrap(); p.write(&f, &t.replace('X', "Y")); p.both(at, &[], &format!("{at} edited")); }
    p.end();
}

/// A library of C has a function that the project may write itself: the linker takes the project's, and the one in the library stays out.
#[test]
fn a_function_that_the_project_replaces() {
    let mut bad = Vec::new();
    for way in ["itself", "crate", "library", "later"] {
        let mut p = Place::new(&format!("replaces-{way}"));
        p.package("dep", "unsafe extern \"C\" { fn asks() -> u32; }\npub fn get() -> u32 { unsafe { asks() } }\n",
            "fn main() { let out = std::env::var(\"OUT_DIR\").unwrap(); library(&out, \"asks\", \"unsafe extern \\\"C\\\" { fn hook() -> u32; } #[unsafe(no_mangle)] pub extern \\\"C\\\" fn asks() -> u32 { unsafe { hook() } }\"); library(&out, \"hook\", \"#[unsafe(no_mangle)] pub extern \\\"C\\\" fn hook() -> u32 { 1 }\"); println!(\"cargo::rustc-link-search={out}\\ncargo::rustc-link-lib=asks\\ncargo::rustc-link-lib=hook\"); }\n");
        let own = "#[unsafe(no_mangle)] pub extern \"C\" fn hook() -> u32 { 7 }\n";
        let main = |word: &str, with: bool| format!("{}fn main() {{ println!(\"{word} {{}}\", dep::get()); {} }}\n", if with && ["itself", "later"].contains(&way) { own } else { "" }, if with && way == "crate" { "near::touch();" } else { "" });
        p.app("first", &["dep"], &main("X", way != "later"));
        if way == "crate" {
            let t = fs::read_to_string(p.root.join("first/Cargo.toml")).unwrap();
            p.write("first/Cargo.toml", &format!("{t}near = {{ path = \"near\" }}\n"));
            p.write("first/near/Cargo.toml", "[package]\nname = \"near\"\nversion = \"0.1.0\"\nedition = \"2024\"\n");
            p.write("first/near/src/lib.rs", &format!("{own}pub fn touch() {{}}\n"));
        }
        if way == "library" { p.write("first/build.rs", &format!("{MAKE}fn main() {{ let out = std::env::var(\"OUT_DIR\").unwrap(); library(&out, \"mine\", \"#[unsafe(no_mangle)] pub extern \\\"C\\\" fn hook() -> u32 {{ 7 }}\"); println!(\"cargo::rustc-link-search={{out}}\\ncargo::rustc-link-lib=mine\"); }}\n")); }
        p.both("first", &[], "first");
        p.quiet();
        p.write("first/src/main.rs", &main("Y", true));
        p.both("first", &[], "edited");
        bad.append(&mut p.bad);
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

/// What runs at the end: values of threads that are dropped, text that is not written yet, the message and the code of every way out.
#[test]
fn how_a_program_ends() {
    let mut p = Place::new("ends");
    p.package("dep", "pub struct Loud(pub &'static str); impl Drop for Loud { fn drop(&mut self) { println!(\"{} gone\", self.0); } }\nthread_local! { pub static THEIRS: Loud = Loud(\"theirs\"); }\npub fn touch() { THEIRS.with(|_| ()); }\n#[inline(never)] pub fn deep(n: u64) -> u64 { let a = std::hint::black_box([n; 200]); if n == u64::MAX { 0 } else { deep(n + 1) + a[(n % 200) as usize] } }\npub fn fail() { let v: Vec<u32> = Vec::new(); std::hint::black_box(v[std::env::args().count()]); }\n", "");
    let main = "use dep::*;\nthread_local! { static MINE: Loud = Loud(\"mine\"); }\nfn main() -> Result<(), String> {\n    println!(\"X\"); let way = std::env::args().nth(1).unwrap_or_default();\n    touch(); MINE.with(|_| ()); let _here = Loud(\"here\");\n    std::thread::spawn(|| { MINE.with(|_| ()); touch(); }).join().unwrap();\n    std::thread::spawn(|| { touch(); MINE.with(|_| ()); std::thread::sleep(std::time::Duration::from_secs(60)); }); std::thread::sleep(std::time::Duration::from_millis(50));\n    print!(\"no end of the line\");\n    match way.as_str() { \"exit\" => std::process::exit(3), \"panic\" => fail(), \"own\" => panic!(\"own {}\", 1), \"abort\" => std::process::abort(), \"error\" => return Err(\"an error\".into()), \"deep\" => { deep(0); } \"thread\" => { let _ = std::thread::Builder::new().stack_size(1 << 16).spawn(|| deep(0)).unwrap().join(); } \"twice\" => { struct D; impl Drop for D { fn drop(&mut self) { panic!(\"second\"); } } let _d = D; fail(); } _ => {} }\n    Ok(())\n}\n";
    p.app("first", &["dep"], main);
    p.both("first", &[], "first");
    p.quiet();
    p.write("first/src/main.rs", &main.replace("\"X\"", "\"Y\""));
    assert!(p.both("first", &[], "edited"));
    for way in ["", "exit", "panic", "own", "abort", "error", "deep", "thread", "twice"] { for trace in ["0", "1"] {
        // A panic inside of a panic writes addresses, and those are others in two parts.
        if way == "twice" && trace == "1" { continue; }
        // Neither the place in memory nor the name of the thread's number is the same in two runs.
        let say = |tool: &str| { let o = Command::new(p.root.join("first").join(tool).join("debug/app.exe")).arg(way).env("RUST_BACKTRACE", trace).current_dir(&p.root).output().unwrap(); let e = String::from_utf8_lossy(&o.stderr).into_owned(); let e: String = e.split('(').map(|x| x.trim_start_matches(|c: char| c.is_ascii_digit())).collect(); format!("{:?}\n{}\n{e}", o.status.code(), String::from_utf8_lossy(&o.stdout)) };
        let (mut a, mut b) = (say("with"), say("without"));
        if way == "twice" { for t in [&mut a, &mut b] { t.truncate(t.find("stack backtrace").unwrap()); } }
        if a != b { p.bad.push(format!("{way} RUST_BACKTRACE={trace}:\n{a}\n--- instead of\n{b}")); }
    } }
    p.end();
}

/// Two programs have the same packages, and only one asks for the part of a C library that does something at the start. The image is made for both.
#[test]
fn a_start_that_only_another_program_asks_for() {
    let mut p = Place::new("woken");
    p.package("list", "#[unsafe(no_mangle)] pub static mut RAN: u32 = 0;\npub fn ran() -> u32 { unsafe { RAN } }\n", "");
    p.package("more", "unsafe extern \"C\" { fn asked() -> u32; }\npub fn calm() -> u32 { 3 }\npub mod other { pub fn get() -> u32 { unsafe { super::asked() } } }\n",
        "fn main() { let out = std::env::var(\"OUT_DIR\").unwrap(); library(&out, \"part\", \"unsafe extern \\\"C\\\" { static mut RAN: u32; } extern \\\"C\\\" fn start() { unsafe { RAN = 9; } } #[used] #[unsafe(link_section = \\\".CRT$XCU\\\")] static START: extern \\\"C\\\" fn() = start; #[unsafe(no_mangle)] pub extern \\\"C\\\" fn asked() -> u32 { 6 }\"); println!(\"cargo::rustc-link-search={out}\\ncargo::rustc-link-lib=part\"); }\n");
    p.app("first", &["list", "more"], "use list::ran; use more as _;\nfn main() { println!(\"X {}\", ran()); }\n");
    p.app("second", &["list", "more"], "use list::ran; use more::other::get;\nfn main() { println!(\"X {} {}\", ran(), get()); }\n");
    for at in ["first", "second"] { p.both(at, &[], at); }
    p.quiet();
    for at in ["second", "first"] { let f = format!("{at}/src/main.rs"); let t = fs::read_to_string(p.root.join(&f)).unwrap(); p.write(&f, &t.replace('X', "Y")); p.both(at, &[], &format!("{at} edited")); }
    p.end();
}

/// Folders with letters of other languages, a space, and names that are longer than the linker's old limit.
#[test]
fn folders_with_other_letters() {
    let long = format!("gölge ağacı/{}", "uzun-bir-klasör-adı/".repeat(5));
    let mut bad = Vec::new();
    for name in ["Masaüstü şığ 日本", long.trim_end_matches('/')] {
        let mut p = Place::new(name);
        p.package("dep", "#[inline(never)] pub fn get() -> String { std::backtrace::Backtrace::force_capture().to_string().lines().filter(|l| l.contains(\"dep::get\") || l.contains(\"dep\\\\src\")).map(|l| l.trim_start_matches(|c: char| c == ' ' || c == ':' || c.is_ascii_digit()).to_owned()).collect::<Vec<_>>().join(\"|\") }\n", "");
        let main = "fn main() { println!(\"X {} {}\", dep::get(), std::env::current_exe().unwrap().file_name().unwrap().to_string_lossy()); }\n";
        p.app("first", &["dep"], main);
        p.both("first", &[], "first");
        p.quiet();
        p.write("first/src/main.rs", &main.replace('X', "Y"));
        let split = p.both("first", &[], "edited");
        if !split { p.bad.push(format!("{name}: not in two parts\n{}", fs::read_to_string(p.root.join("log")).unwrap_or_default())); }
        // Alone, so that it has to find the image in the store.
        let away = p.root.join("başka yer").join("app.exe");
        fs::create_dir_all(away.parent().unwrap()).unwrap();
        fs::copy(p.root.join("first/with/debug/app.exe"), &away).unwrap();
        let o = Command::new(&away).output().unwrap();
        if !String::from_utf8_lossy(&o.stdout).starts_with('Y') { p.bad.push(format!("{name}: a copy says {:?} {}", o.status.code(), String::from_utf8_lossy(&o.stderr))); }
        bad.append(&mut p.bad);
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

/// The store is emptied, or goes for good, while a copy of a program runs with the image in it. The program goes on, and so does the next build.
#[test]
fn the_store_goes_while_a_copy_runs() {
    for way in [&["clean", "--all"][..], &["uninstall"]] {
        let mut p = Place::new(&format!("running-{}", way[0]));
        p.package("dep", "#[inline(never)] pub fn late() -> usize { std::backtrace::Backtrace::force_capture().to_string().len() / 1_000_000 }\npub fn get() -> u32 { 5 }\n", "");
        let main = "fn main() { if std::env::args().count() > 1 { std::thread::sleep(std::time::Duration::from_secs(8)); } println!(\"X {} {}\", dep::get(), dep::late()); }\n";
        p.app("first", &["dep"], main);
        p.both("first", &[], "first");
        p.quiet();
        p.write("first/src/main.rs", &main.replace('X', "Y"));
        assert!(p.both("first", &[], "edited"));
        let away = p.root.join("away/app.exe");
        fs::create_dir_all(away.parent().unwrap()).unwrap();
        fs::copy(p.root.join("first/with/debug/app.exe"), &away).unwrap();
        let mut runs = Command::new(&away).arg("wait").stdout(std::process::Stdio::piped()).spawn().unwrap();
        std::thread::sleep(std::time::Duration::from_secs(1));
        let begun = std::time::Instant::now();
        let o = p.command(env!("CARGO_BIN_EXE_ravust"), ".", true).args(way).env("CARGO_HOME", p.root.join("home")).output().unwrap();
        println!("{way:?} {:?} after {:?}: {}{}", o.status.code(), begun.elapsed(), String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr));
        assert!(runs.try_wait().unwrap().is_none(), "the program ended before");
        let mut said = String::new();
        std::io::Read::read_to_string(runs.stdout.as_mut().unwrap(), &mut said).unwrap();
        assert!(runs.wait().unwrap().success() && said.trim() == "Y 5 0", "{said}");
        println!("left: {:?}", fs::read_dir(p.root.join("store")).map(|d| d.map(|e| e.unwrap().file_name()).collect::<Vec<_>>()));
        // Its own beside it is there still.
        let o = Command::new(p.root.join("first/with/debug/app.exe")).output().unwrap();
        assert_eq!(String::from_utf8_lossy(&o.stdout).trim(), "Y 5 0");
        p.write("first/src/main.rs", &main.replace('X', "Z"));
        p.both("first", &[], "the next build");
        p.quiet();
        p.write("first/src/main.rs", &main.replace('X', "W"));
        assert!(p.both("first", &[], "with a new image"));
        p.end();
    }
}

/// `cargo clean` while the image is made: the linker finds its files no more. That says nothing about the packages, so the next build asks again.
#[test]
fn the_target_folder_goes_while_the_image_is_made() {
    let mut p = Place::new("goes");
    p.package("dep", "unsafe extern \"C\" { fn part() -> u32; }\npub fn get() -> u32 { unsafe { part() } }\n",
        "fn main() { let out = std::env::var(\"OUT_DIR\").unwrap(); library(&out, \"part\", \"#[unsafe(no_mangle)] pub extern \\\"C\\\" fn part() -> u32 { 5 }\"); println!(\"cargo::rustc-link-search={out}\\ncargo::rustc-link-lib=part\"); }\n");
    let main = "fn main() { println!(\"X {}\", dep::get()); }\n";
    p.app("first", &["dep"], main);
    p.both("first", &[], "first");
    fn find(d: &Path, name: &str) -> Vec<PathBuf> { fs::read_dir(d).into_iter().flatten().filter_map(Result::ok).map(|e| e.path()).flat_map(|f| if f.is_dir() { find(&f, name) } else if f.file_name().is_some_and(|n| n == name) { vec![f] } else { Vec::new() }).collect() }
    let libraries = find(&p.root.join("first/with"), "part.lib");
    assert!(!libraries.is_empty());
    // Its first half is made, and then the folder goes.
    let mut work = p.command(env!("CARGO_BIN_EXE_ravust"), ".", true).arg("tidy-store").arg(p.root.join("store")).env_remove("RAVUST_COLD_PACK").spawn().unwrap();
    while find(&p.root.join("store/once"), "good-light").is_empty() { assert!(work.try_wait().unwrap().is_none()); std::thread::yield_now(); }
    for l in libraries { let _ = fs::remove_file(l); }
    work.wait().unwrap();
    println!("{}", fs::read_to_string(p.root.join("log")).unwrap());
    fs::remove_dir_all(p.root.join("first/with")).unwrap();
    p.write("first/src/main.rs", &main.replace('X', "Y"));
    p.both("first", &[], "after cargo clean");
    p.quiet();
    p.write("first/src/main.rs", &main.replace('X', "Z"));
    assert!(p.both("first", &[], "edited"), "{}", fs::read_to_string(p.root.join("log")).unwrap());
    p.end();
}

fn compile(p: &Place, name: &str, main: &str, to: &str) -> PathBuf {
    p.write(&format!("{name}.rs"), main);
    let to = p.root.join(to);
    fs::create_dir_all(to.parent().unwrap()).unwrap();
    assert!(Command::new("rustc").arg(p.root.join(format!("{name}.rs"))).arg("-o").arg(&to).status().unwrap().success());
    to
}

/// A `cargo clean` of another project says nothing about these packages. The image is made although one runs all the time.
#[test]
fn a_clean_of_another_folder_does_not_hold_the_image_back() {
    let mut p = Place::new("elsewhere");
    // It is found by its name and its words.
    let cargo = compile(&p, "wait", "fn main() { std::thread::sleep(std::time::Duration::from_secs(300)); }", "tool/cargo.exe");
    p.package("dep", "pub fn get() -> u32 { 5 }\n", "");
    let main = "fn main() { println!(\"X {}\", dep::get()); }\n";
    p.app("first", &["dep"], main);
    p.both("first", &[], "first");
    let mut clean = Command::new(cargo).arg("clean").spawn().unwrap();
    p.quiet();
    let (runs, log) = (clean.try_wait().unwrap().is_none(), fs::read_to_string(p.root.join("log")).unwrap());
    let _ = clean.kill();
    let _ = clean.wait();
    assert!(runs && log.contains(": made"), "{log}");
    p.write("first/src/main.rs", &main.replace('X', "Y"));
    assert!(p.both("first", &[], "edited"));
    p.end();
}

/// The linker of the image holds the packages open, and it looks around only every twenty seconds, as on a full computer. `cargo clean` waits for it.
#[cfg(debug_assertions)]
#[test]
fn cargo_clean_waits_while_the_image_is_made() {
    let p = &mut Place::new("cleaned");
    let slow = compile(p, "slow", "use std::os::windows::fs::OpenOptionsExt; fn main() { let _held = std::fs::File::options().read(true).share_mode(1).open(std::env::var(\"HOLD\").unwrap()).unwrap(); std::fs::write(std::env::var(\"BEGAN\").unwrap(), \"\").unwrap(); std::thread::sleep(std::time::Duration::from_secs(40)); }", "slow.exe");
    p.package("dep", "pub fn get() -> u32 { 5 }\n", "");
    p.app("first", &["dep"], "fn main() { println!(\"X {}\", dep::get()); }\n");
    p.both("first", &[], "first");
    let file = fs::read_dir(p.root.join("store/once")).unwrap().map(|e| e.unwrap().path().join("request.json")).find(|f| f.is_file()).unwrap();
    let mut r: serde_json::Value = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
    let held = r["packages"].as_array().unwrap().iter().map(|l| l.as_str().unwrap().to_owned()).find(|l| l.contains("libdep")).unwrap();
    assert!(Path::new(&held).starts_with(p.root.join("first/with")), "{held}");
    let began = p.root.join("began");
    r["lld"] = slow.to_string_lossy().into();
    r["env"]["HOLD"] = held.clone().into();
    r["env"]["BEGAN"] = began.to_string_lossy().into();
    fs::write(&file, serde_json::to_vec(&r).unwrap()).unwrap();
    let mut work = p.command(env!("CARGO_BIN_EXE_ravust"), ".", true).arg("tidy-store").arg(p.root.join("store")).env_remove("RAVUST_COLD_PACK").env("RAVUST_TEST_PACE", "20000").spawn().unwrap();
    for i in 0.. { if began.exists() { break; } assert!(i < 1800, "the image was not begun"); std::thread::sleep(std::time::Duration::from_millis(100)); }
    let begun = std::time::Instant::now();
    let o = p.command("cargo", "first", true).args(["clean", "--offline"]).output().unwrap();
    let took = begun.elapsed();
    let _ = work.kill();
    let _ = work.wait();
    assert!(o.status.success(), "clean took {took:?}: {}", String::from_utf8_lossy(&o.stderr));
    assert!(took.as_secs() < 15 && !Path::new(&held).exists(), "it waited for the next look: {took:?}");
}
