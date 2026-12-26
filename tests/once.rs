//! The packages are linked once, into an image of their own, and after an edit only the project's objects (`src/once.rs`). What the program says
//! has to be what it says without the tool, and where the program cannot be split it has to be the ordinary link.
#![cfg(windows)]
#![allow(clippy::unwrap_used, clippy::panic, clippy::expect_used)]

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

struct Place { root: PathBuf, small_too: bool }

/// Statics, thread locals, panics, errors and trait objects that cross the border between both parts.
const DEP: &str = r##"#![debugger_visualizer(natvis_file = "../show.natvis")]
#[link(name = "version", kind = "raw-dylib")] unsafe extern "system" { fn GetFileVersionInfoSizeW(f: *const u16, h: *mut u32) -> u32; } pub fn version() -> u32 { unsafe { GetFileVersionInfoSizeW([0u16].as_ptr(), &mut 0) } }
use std::cell::{Cell, RefCell};
thread_local! { pub static PLAIN: Cell<u32> = const { Cell::new(5) }; pub static LAZY: RefCell<Vec<u32>> = RefCell::new(vec![1, 2]); }
pub static mut COUNT: u32 = 40; pub static TABLE: [fn(u32) -> u32; 2] = [one, two];
pub fn one(x: u32) -> u32 { PLAIN.set(PLAIN.get() + x); PLAIN.get() }
pub fn two(x: u32) -> u32 { LAZY.with_borrow_mut(|v| { v.push(x); v.len() as u32 }) }
#[inline] pub fn near() -> *const u32 { &raw const COUNT }
pub fn far() -> *const u32 { &raw const COUNT }
pub trait T { fn say(&self) -> String { format!("default {}", self.n()) } fn n(&self) -> u32; }
pub struct A(pub u32); impl T for A { fn n(&self) -> u32 { self.0 } } impl Drop for A { fn drop(&mut self) { println!("A{} gone", self.0) } }
#[derive(Debug)] pub struct E(pub u32); impl std::fmt::Display for E { fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result { write!(f, "E{}", self.0) } } impl std::error::Error for E {}
pub fn fail(x: u32) -> Result<(), Box<dyn std::error::Error + Send + Sync>> { if x > 1 { std::panic::panic_any(E(x)) } Err(Box::new(E(x))) }
pub struct Way; impl Way { #[inline(always)] pub fn inner(&self) -> String { std::backtrace::Backtrace::force_capture().to_string() } #[inline(never)] pub fn outer(&self) -> String { self.inner() } }
"##;
/// It registers something at the start, and nobody names it.
const START: &str = "pub static RAN: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);\n#[used] #[unsafe(link_section = \".CRT$XCU\")] static START: extern \"C\" fn() = { extern \"C\" fn f() { RAN.store(7, std::sync::atomic::Ordering::SeqCst); } f };\n";
const MAIN: &str = r##"use dep::*;
struct Mine(u32); impl T for Mine { fn n(&self) -> u32 { self.0 * 2 } }
fn main() {
    std::panic::set_hook(Box::new(|i| println!("panic at {}", i.location().unwrap())));
    PLAIN.set(100); println!("{} {}", one(1), PLAIN.get()); LAZY.with_borrow_mut(|v| v.push(9)); println!("{} {:?}", two(8), LAZY.take());
    println!("{:?}", std::thread::spawn(|| { PLAIN.set(PLAIN.get() + 1); (one(1), two(3)) }).join().unwrap());
    println!("{} {} {}", near() == far(), unsafe { COUNT += 2; *far() }, TABLE[1](4)); println!("{}", TABLE[0] as usize == one as fn(u32) -> u32 as usize);
    let l: Vec<Box<dyn T>> = vec![Box::new(A(3)), Box::new(Mine(4))]; for x in &l { println!("{}", x.say()); } drop(l);
    println!("{:?} {:?}", fail(1).unwrap_err().downcast::<E>(), std::panic::catch_unwind(|| fail(7).is_ok()).unwrap_err().downcast_ref::<E>());
    println!("started {}", start::RAN.load(std::sync::atomic::Ordering::SeqCst)); println!("own {} {} {}", own::value(), version(), idle::idle());
    println!("{}", Way.outer().lines().filter(|l| !l.contains("rustc")).collect::<Vec<_>>().join("\n")); std::process::exit(3);
}
"##;

impl Place {
    fn new(name: &str, dep: &str, main: &str) -> Self {
        let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join("once").join(name);
        let _ = fs::remove_dir_all(&root);
        let p = Self { root, small_too: true };
        let toml = |name: &str, rest: &str| format!("[package]\nname = \"{name}\"\nversion = \"0.1.0\"\nedition = \"2024\"\n{rest}");
        for (n, text) in [("dep", dep), ("start", START), ("idle", "pub fn idle() -> u32 { 5 }\n")] {
            p.write(&format!("packages/{n}/Cargo.toml"), &toml(n, ""));
            p.write(&format!("packages/{n}/.cargo-checksum.json"), "{\"files\":{}}");
            p.write(&format!("packages/{n}/src/lib.rs"), text);
            p.write(&format!("packages/{n}/show.natvis"), "<?xml version=\"1.0\" encoding=\"utf-8\"?><AutoVisualizer xmlns=\"http://schemas.microsoft.com/vstudio/debugger/natvis/2010\"></AutoVisualizer>\n");
        }
        for at in ["first", "second"] {
            p.write(&format!("{at}/.cargo/config.toml"), &format!("[source.crates-io]\nreplace-with = \"folder\"\n[source.folder]\ndirectory = '{}'\n", p.root.join("packages").display()));
            p.write(&format!("{at}/Cargo.toml"), &format!("{}[workspace]\nmembers = [\"own\"]\n", toml("app", "[dependencies]\ndep = \"0.1.0\"\nidle = \"0.1.0\"\nstart = \"0.1.0\"\nown = { path = \"own\" }\n")));
            p.write(&format!("{at}/own/Cargo.toml"), &toml("own", ""));
            p.write(&format!("{at}/own/src/lib.rs"), "pub fn value() -> u32 { 1 }\n");
            p.write(&format!("{at}/src/main.rs"), main);
        }
        p
    }
    fn write(&self, file: &str, text: &str) {
        let f = self.root.join(file);
        fs::create_dir_all(f.parent().unwrap()).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(20));
        fs::write(f, text).unwrap();
    }
    fn command(&self, program: &str, at: &str, tool: bool) -> Command {
        let mut c = Command::new(program);
        c.current_dir(self.root.join(at)).env("CARGO_TARGET_DIR", self.root.join(at).join(if tool { "with" } else { "without" })).env("RUSTC_WRAPPER", if tool { env!("CARGO_BIN_EXE_ravust") } else { "" });
        c.env("RAVUST_COLD_DIR", self.root.join("store")).env("RAVUST_COLD_PACKAGES", self.root.join("packages")).env("RAVUST_COLD_LOG", self.root.join("log")).env("RAVUST_TEST_CARGO", "nobody.exe").env("RUST_BACKTRACE", "0")
            // The tests start the quiet work themselves.
            .env("RAVUST_COLD_PACK", "0");
        for v in ["RUSTC_WORKSPACE_WRAPPER", "RUSTFLAGS", "CARGO_INCREMENTAL"] { c.env_remove(v); }
        // These programs are small.
        if self.small_too { c.env("RAVUST_ONCE", "1"); } else { c.env_remove("RAVUST_ONCE"); }
        c
    }
    fn run(&self, at: &str, args: &[&str], tool: bool) -> (Option<i32>, String, String) {
        let o = self.command("cargo", at, tool).args(args).arg("--offline").output().unwrap();
        let said = String::from_utf8_lossy(&o.stderr).into_owned();
        assert!(!said.contains("error: could not compile"), "{said}");
        (o.status.code(), String::from_utf8_lossy(&o.stdout).into_owned(), said)
    }
    /// The same with the tool and without it; what the tool noted about links.
    fn both(&self, at: &str, args: &[&str], what: &str) -> (String, String) {
        let _ = fs::remove_file(self.root.join("log"));
        // `cargo test` says how long the tests took, and that is another time in each run.
        let run = |tool: bool| { let (code, said, err) = self.run(at, args, tool); (code, said.split_inclusive('\n').map(|l| l.split_once("; finished in ").map_or(l, |(l, _)| l)).collect::<String>(), err) };
        let (with, without) = (run(true), run(false));
        let log = fs::read_to_string(self.root.join("log")).unwrap_or_default();
        assert_eq!((with.0, &with.1), (without.0, &without.1), "{what}\n{log}\n{}", with.2);
        (with.1, log.lines().filter(|l| l.contains("linked") || l.contains("image")).map(|l| format!("{l}\n")).collect())
    }
    /// The work that is done while nobody builds.
    fn quiet(&self) -> String {
        let _ = fs::remove_file(self.root.join("log"));
        assert!(self.command(env!("CARGO_BIN_EXE_ravust"), "first", true).arg("tidy-store").arg(self.root.join("store")).env_remove("RAVUST_COLD_PACK").status().unwrap().success());
        fs::read_to_string(self.root.join("log")).unwrap_or_default().lines().filter(|l| l.contains("image")).map(|l| format!("{l}\n")).collect()
    }
    fn change(&self, file: &str, from: &str, to: &str) {
        let t = fs::read_to_string(self.root.join(file)).unwrap();
        assert_eq!(t.matches(from).count(), 1, "{from}");
        self.write(file, &t.replace(from, to));
    }
    /// Is the program that lies there one of two parts?
    fn is_split(&self, at: &str, program: &str) -> bool { fs::read(self.root.join(at).join("with/debug").join(program)).unwrap().windows(18).any(|w| w == b"p\0a\0c\0k\0a\0g\0e\0s\0-\0") }
}

/// The first link is the ordinary one, then the image is there: for edits of the program and of a crate below it, for a test and an example, and
/// in a second folder.
#[test]
fn after_an_edit_only_the_own_part() {
    let p = Place::new("edit", DEP, MAIN);
    let (_, log) = p.both("first", &["run"], "first");
    assert!(log.contains("app-") && log.contains("not made yet") && !p.is_split("first", "app.exe"), "{log}");
    let log = p.quiet();
    assert!(log.contains("-light: ") && log.contains(": made"), "{log}");
    for (what, file, from, to) in [("the program", "first/src/main.rs", "println!(\"own", "println!(\"my own"), ("a crate below it", "first/own/src/lib.rs", "{ 1 }", "{ 2 }"),
        ("something new of a package", "first/src/main.rs", "std::process::exit(3);", "let big = u128::MAX / (std::env::args().count() as u128 + 6); println!(\"{big} {}\", (big as f64) as i128); std::process::exit(4);")] {
        p.change(file, from, to);
        let (said, log) = p.both("first", &["run"], what);
        assert!(p.is_split("first", "app.exe") && said.contains("dep::Way::inner") && said.contains("dep\\src\\lib.rs:"), "{what}: {log}{said}");
    }
    p.write("first/examples/show.rs", "fn main() { println!(\"{} {} {}\", dep::one(2), own::value(), start::RAN.load(std::sync::atomic::Ordering::SeqCst)); }\n");
    let (said, log) = p.both("first", &["run", "--example", "show"], "an example");
    assert!(said.contains("7 2 7") && p.is_split("first", "examples/show.exe"), "{said}{log}");
    p.write("first/tests/check.rs", "#[test] fn it() { assert_eq!((dep::one(2), start::RAN.load(std::sync::atomic::Ordering::SeqCst)), (7, 7)); }\n");
    // Tests have a library more, the one that runs them. One image is made for all of them.
    p.both("first", &["test", "-q"], "the first test");
    let made = p.quiet();
    assert_eq!(made.matches("-light: ").count(), 1, "{made}");
    p.change("first/tests/check.rs", "fn it()", "fn it_again()");
    p.change("first/src/main.rs", "println!(\"my own", "println!(\"my very own");
    let (said, log) = p.both("first", &["test", "-q"], "a test");
    assert!(said.contains("1 passed") && !log.contains("linked as always"), "{said}{log}");
    let (_, log) = p.both("second", &["run"], "a second folder");
    assert!(p.is_split("second", "app.exe"), "{log}");
    // Without the package that does something at the start: with it, it would be another program.
    p.write("first/examples/small.rs", "fn main() { println!(\"{}\", dep::one(3)); }\n");
    let (_, log) = p.both("first", &["run", "--example", "small"], "an example with fewer packages");
    assert!(log.contains("not made yet") && !p.is_split("first", "examples/small.exe"), "{log}");
    let made = p.quiet();
    p.change("first/examples/small.rs", "one(3)", "one(4)");
    let (said, log) = p.both("first", &["run", "--example", "small"], "with an image of its own");
    assert!(said.contains('9') && p.is_split("first", "examples/small.exe"), "{made}{log}");
}

/// `tauri build --debug` puts only the program into its installer. Its build script does not set `dev` then, as it does for every other build.
#[test]
fn a_program_for_an_installer() {
    let p = Place::new("tauri", DEP, &format!("{MAIN}#[allow(dead_code)] fn t() -> u32 {{ tauri::t() }}\n"));
    p.write("packages/tauri/Cargo.toml", "[package]\nname = \"tauri\"\nversion = \"0.1.0\"\nedition = \"2024\"\n");
    p.write("packages/tauri/.cargo-checksum.json", "{\"files\":{}}");
    p.write("packages/tauri/src/lib.rs", "pub fn t() -> u32 { 3 }\n");
    p.change("first/Cargo.toml", "idle = \"0.1.0\"", "idle = \"0.1.0\"\ntauri = \"0.1.0\"");
    let script = |dev: &str| format!("fn main() {{ println!(\"cargo::rustc-check-cfg=cfg(dev)\\ncargo::rerun-if-changed=build.rs{dev}\"); }}\n");
    p.write("first/build.rs", &script("\\ncargo::rustc-cfg=dev"));
    p.both("first", &["run"], "first");
    p.quiet();
    p.change("first/src/main.rs", "println!(\"own", "println!(\"my own");
    let (_, log) = p.both("first", &["run"], "cargo build");
    assert!(p.is_split("first", "app.exe"), "{log}");
    // The notes say that a link from nothing is long. For such a program it is remembered that it cannot be linked in two parts, and this is no reason to.
    let notes = fs::read_dir(p.root.join("first/with/debug/.ravust")).unwrap().map(|e| e.unwrap().path().join("links.json")).find(|f| f.is_file()).unwrap();
    let long = || { let mut l: serde_json::Value = serde_json::from_slice(&fs::read(&notes).unwrap()).unwrap(); l["plain"] = 5000.into(); l["before"] = 5000.into(); fs::write(&notes, l.to_string()).unwrap(); };
    long();
    p.write("first/build.rs", &script(""));
    let (_, log) = p.both("first", &["run"], "tauri build");
    assert!(!p.is_split("first", "app.exe") && log.contains("Tauri"), "{log}");
    p.quiet();
    p.change("first/own/src/lib.rs", "{ 1 }", "{ 2 }");
    long();
    let (_, log) = p.both("first", &["run"], "an edit below, and tauri build");
    long();
    assert!(!p.is_split("first", "app.exe"), "{log}");
    p.write("first/build.rs", &script("\\ncargo::rustc-cfg=dev"));
    let (_, log) = p.both("first", &["run"], "cargo build again");
    assert!(p.is_split("first", "app.exe"), "{log}");
    p.write("first/build.rs", &script(""));
    p.change("first/own/src/lib.rs", "{ 2 }", "{ 3 }");
    let (_, log) = p.both("first", &["run"], "tauri build again, and an edit below");
    assert!(!p.is_split("first", "app.exe"), "{log}");
}

/// On a full drive no image is made and none is refused for good, and `clean --all` leaves none.
#[test]
fn a_full_drive_and_an_empty_store() {
    let p = Place::new("full", DEP, MAIN);
    p.both("first", &["run"], "first");
    let _ = fs::remove_file(p.root.join("log"));
    assert!(p.command(env!("CARGO_BIN_EXE_ravust"), "first", true).arg("tidy-store").arg(p.root.join("store")).env_remove("RAVUST_COLD_PACK").env("RAVUST_COLD_FREE_GB", "1000000").status().unwrap().success());
    let log = fs::read_to_string(p.root.join("log")).unwrap();
    assert!(log.contains("too little room on the drive"), "{log}");
    let log = p.quiet();
    assert!(log.contains(": made"), "{log}");
    p.change("first/src/main.rs", "println!(\"own", "println!(\"my own");
    p.both("first", &["run"], "edited");
    assert!(p.is_split("first", "app.exe") && p.root.join("store/once").exists());
    assert!(p.command(env!("CARGO_BIN_EXE_ravust"), "first", true).args(["clean", "--all"]).output().unwrap().status.success());
    assert!(!p.root.join("store/once").exists() && !p.root.join("store/edited").exists());
    // Its packages still lie beside it.
    assert_eq!(p.run("first", &["run"], true).0, Some(3));
    p.change("first/src/main.rs", "println!(\"my own", "println!(\"our own");
    p.both("first", &["run"], "edited again");
}

/// Somebody takes the program out of the target folder. It is optimised a little and has no console, as games do.
#[test]
fn a_program_that_is_copied() {
    let p = Place::new("copied", DEP, &format!("#![windows_subsystem = \"windows\"]\n{MAIN}"));
    let toml = fs::read_to_string(p.root.join("first/Cargo.toml")).unwrap();
    p.write("first/Cargo.toml", &format!("{toml}[profile.dev]\nopt-level = 1\n"));
    p.both("first", &["run"], "first");
    p.quiet();
    p.change("first/src/main.rs", "println!(\"own", "println!(\"my own");
    let (said, log) = p.both("first", &["run"], "edited");
    assert!(p.is_split("first", "app.exe"), "{log}");
    let debug = p.root.join("first/with/debug");
    let away = p.root.join("away/app.exe");
    fs::create_dir_all(away.parent().unwrap()).unwrap();
    fs::copy(debug.join("app.exe"), &away).unwrap();
    // Without its own .pdb no copy knows its lines, and that of an ordinary build neither.
    let words = |s: &str| s.split("   0: ").next().unwrap().to_owned();
    let said = words(&said);
    assert!(said.contains("my own"));
    let start = |f: &Path| { let o = Command::new(f).current_dir(&p.root).env("RUST_BACKTRACE", "0").output().unwrap(); (o.status.code().unwrap(), words(&String::from_utf8_lossy(&o.stdout)), String::from_utf8_lossy(&o.stderr).into_owned()) };
    for _ in 0..50 { let (code, out, err) = start(&away); assert_eq!((code, &out), (3, &said), "{err}"); }
    // Nobody has used the image for a long time and the target folder is gone, and later still.
    let image = fs::read_dir(p.root.join("store/once")).unwrap().next().unwrap().unwrap().path();
    let age = |name: &str, days: u64| for f in fs::read_dir(&image).unwrap().map(|e| e.unwrap().path()) { if f.file_name().unwrap().to_string_lossy().starts_with(name) { fs::File::options().write(true).open(f).unwrap().set_modified(std::time::SystemTime::now() - std::time::Duration::from_secs(days * 86400)).unwrap(); } };
    let files = || { let mut l: Vec<String> = fs::read_dir(&image).into_iter().flatten().map(|e| e.unwrap().path().extension().map(|e| e.to_string_lossy().into_owned()).unwrap_or_default()).collect(); l.sort(); l.dedup(); l };
    age("good", 20);
    p.quiet();
    assert!(files().contains(&"pdb".to_owned()), "the target folder has it still");
    let moved = p.root.join("first/other");
    fs::rename(p.root.join("first/with"), &moved).unwrap();
    p.quiet();
    assert_eq!(files(), ["", "dll"]);
    assert_eq!((start(&away).0, start(&away).1), (3, said.clone()));
    age("kept", 61);
    p.quiet();
    p.quiet();
    assert!(!image.exists());
    let (code, _, err) = start(&away);
    assert!(code == 0xc000_0135_u32 as i32 && err.contains("packages-") && err.contains("RAVUST_ONCE=0"), "{code:x} {err}");
    // What is in the target folder does not need the store.
    assert_eq!(start(&moved.join("debug/app.exe")).1, said);
}

/// A link of a tenth of a second is not worth a library of its own.
#[test]
fn a_small_program_by_itself() {
    let mut p = Place::new("small", DEP, MAIN);
    p.small_too = false;
    p.both("first", &["run"], "first");
    let made = p.quiet();
    p.change("first/src/main.rs", "println!(\"own", "println!(\"my own");
    p.both("first", &["run"], "edited");
    let long = fs::read_dir(p.root.join("first/with/debug/.ravust")).unwrap().filter_map(|d| fs::read_to_string(d.unwrap().path().join("links.json")).ok()).any(|t| t.split("\"plain\":").nth(1).unwrap().split(',').next().unwrap().parse::<u64>().unwrap() >= 700);
    assert!(long || made.is_empty() && !p.is_split("first", "app.exe") && !p.root.join("store/once").exists(), "{made}");
}

/// The work that waits for a quiet moment ends when somebody asks for it: `uninstall` and a new version wait for that.
#[test]
fn asked_to_stop_while_it_waits() {
    let p = Place::new("stop", DEP, MAIN);
    p.both("first", &["run"], "first");
    // This test counts as a cargo that never ends.
    let me = std::env::current_exe().unwrap();
    let mut work = p.command(env!("CARGO_BIN_EXE_ravust"), "first", true).arg("tidy-store").arg(p.root.join("store")).env_remove("RAVUST_COLD_PACK").env("RAVUST_TEST_CARGO", me.file_name().unwrap()).spawn().unwrap();
    std::thread::sleep(std::time::Duration::from_secs(5));
    assert!(work.try_wait().unwrap().is_none());
    let begun = std::time::Instant::now();
    assert!(p.command(env!("CARGO_BIN_EXE_ravust"), "first", true).arg("uninstall").env("CARGO_HOME", p.root.join("home")).status().unwrap().success());
    let took = begun.elapsed();
    work.wait().unwrap();
    assert!(took.as_secs() < 20 && !p.root.join("store").exists(), "{took:?}");
}

/// The images of packages go with the store. The program in the target folder has its own beside it and still starts.
#[test]
fn uninstalled_after_a_program_in_two_parts() {
    let p = Place::new("uninstall", DEP, MAIN);
    p.both("first", &["run"], "first");
    // With too little free memory there is an image without names only, and then the backtrace lacks them. That is said here.
    let made = p.quiet();
    assert!(made.contains(": made"), "{made}");
    p.change("first/src/main.rs", "println!(\"own", "println!(\"my own");
    p.both("first", &["run"], "edited");
    assert!(p.is_split("first", "app.exe") && p.root.join("store/once").exists());
    let start = || { let o = Command::new(p.root.join("first/with/debug/app.exe")).output().unwrap(); (o.status.code(), o.stdout) };
    let before = start();
    assert!(p.command(env!("CARGO_BIN_EXE_ravust"), "first", true).arg("uninstall").env("CARGO_HOME", p.root.join("home")).status().unwrap().success());
    assert!(!p.root.join("store").exists(), "{:?}", fs::read_dir(p.root.join("store")).unwrap().map(|e| e.unwrap().path()).collect::<Vec<_>>());
    assert_eq!(start(), before);
}

fn stays_ordinary(p: &Place, why: &str) {
    let (_, log) = p.both("first", &["run"], "first");
    let made = p.quiet();
    p.change("first/src/main.rs", "fn main() {", "fn main() { println!(\"edited\");");
    let (said, after) = p.both("first", &["run"], "edited");
    assert!(said.contains("edited") && !p.is_split("first", "app.exe"), "{after}");
    assert!(format!("{log}{made}{after}").contains(why), "{log}{made}{after}");
}

/// The other way round: after an edit it is linked in two parts, and says this.
fn is_in_two_parts(p: &Place, what: &str) {
    p.both("first", &["run"], "first");
    let made = p.quiet();
    p.change("first/src/main.rs", "fn main() {", "fn main() { println!(\"edited\");");
    let (said, log) = p.both("first", &["run"], "edited");
    assert!(said.contains("edited") && said.contains(what) && p.is_split("first", "app.exe"), "{said}{made}{log}");
}

/// A table that packages and the program fill together (`linkme`) would be cut in two, and nobody would hear of it.
#[test]
fn a_table_in_a_section_of_its_own() {
    let dep = "#[used] #[unsafe(link_section = \"tab$a\")] pub static HEAD: [u32; 0] = []; #[used] #[unsafe(link_section = \"tab$z\")] pub static TAIL: [u32; 0] = [];\n#[used] #[unsafe(link_section = \"tab$m\")] static ONE: u32 = 11;\npub fn table() -> usize { (&raw const TAIL as usize - &raw const HEAD as usize) / 4 }\n";
    stays_ordinary(&Place::new("table", dep, "#[used] #[unsafe(link_section = \"tab$m\")] static TWO: u32 = 22;\nfn main() { println!(\"{}\", dep::table()); }\n"), "the section tab$m");
}

#[test]
fn an_allocator_of_the_project() {
    let main = "use std::alloc::*; use std::sync::atomic::*;\nstruct A; static N: AtomicU32 = AtomicU32::new(0); unsafe impl GlobalAlloc for A { unsafe fn alloc(&self, l: Layout) -> *mut u8 { N.fetch_add(1, Ordering::SeqCst); unsafe { System.alloc(l) } } unsafe fn dealloc(&self, p: *mut u8, l: Layout) { unsafe { System.dealloc(p, l) } } }\n#[global_allocator] static G: A = A;\nfn main() { let v: Vec<String> = (0..9).map(|i| i.to_string()).collect(); println!(\"{} {}\", v.join(\",\"), N.load(Ordering::SeqCst) > 9); }\n";
    stays_ordinary(&Place::new("allocator", "", main), "an allocator of the project");
}

/// The image cannot be linked alone, because a piece of the project is missing.
#[test]
fn a_package_calls_the_program() {
    let dep = "unsafe extern \"Rust\" { fn given_by_the_program(x: u32) -> u32; }\npub fn call(x: u32) -> u32 { unsafe { given_by_the_program(x) } }\n";
    stays_ordinary(&Place::new("calls", dep, "#[unsafe(no_mangle)] fn given_by_the_program(x: u32) -> u32 { x * 3 }\nfn main() { println!(\"{}\", dep::call(5)); }\n"), "given_by_the_program");
}

/// A package has a value until somebody gives a better one. The image has chosen before it hears of the project's, and nothing would be said.
#[test]
fn a_value_that_the_project_replaces() {
    let dep = "#[unsafe(no_mangle)] pub static probe_default: u32 = 1; unsafe extern \"C\" { static probe_policy: u32; }\npub fn policy() -> u32 { unsafe { (&raw const probe_policy).read_volatile() } }\nstd::arch::global_asm!(\".section .drectve,\\\"yn\\\"\", \".ascii \\\" /ALTERNATENAME:probe_policy=probe_default \\\"\", \".text\");\n";
    stays_ordinary(&Place::new("replaced", dep, "#[unsafe(no_mangle)] pub static probe_policy: u32 = 7;\nfn main() { println!(\"{}\", dep::policy()); }\n"), "the project gives probe_policy");
}

/// What a package gives to others by name is found in the program itself, as before.
#[test]
fn a_package_exports_a_name() {
    let dep = "#[unsafe(no_mangle)] pub extern \"C\" fn probe_add(x: u32) -> u32 { x + 1 }\nstd::arch::global_asm!(\".section .drectve,\\\"yn\\\"\", \".ascii \\\" /EXPORT:probe_add \\\"\", \".text\");\n";
    let main = "#[link(name = \"kernel32\")] unsafe extern \"system\" { fn GetModuleHandleW(n: *const u16) -> usize; fn GetProcAddress(m: usize, n: *const u8) -> usize; }\nfn main() { println!(\"{} {}\", dep::probe_add(1), unsafe { GetProcAddress(GetModuleHandleW(std::ptr::null()), c\"probe_add\".as_ptr().cast()) } != 0); }\n";
    let p = Place::new("exports", dep, main);
    p.both("first", &["run"], "first");
    let made = p.quiet();
    p.change("first/src/main.rs", "fn main() {", "fn main() { println!(\"edited\");");
    let (said, log) = p.both("first", &["run"], "edited");
    assert!(said.contains("2 true") && p.is_split("first", "app.exe"), "{said}{made}{log}");
}

/// All packages start before the project now, and here the project asks to be first.
#[test]
fn the_project_starts_before_a_package() {
    let dep = "use std::sync::atomic::{AtomicU32, Ordering::SeqCst}; static N: AtomicU32 = AtomicU32::new(0); pub fn set(x: u32) { N.store(x, SeqCst); } pub fn get() -> u32 { N.load(SeqCst) }\nextern \"C\" fn late() { set(2); } #[used] #[unsafe(link_section = \".CRT$XCV\")] static LATE: extern \"C\" fn() = late;\n";
    for (name, at, why) in [("early", ".CRT$XCT", ".CRT$XCT, which has to run before"), ("usual", ".CRT$XCU", "has to run before something of a package")] {
        let main = format!("extern \"C\" fn early() {{ dep::set(1); }} #[used] #[unsafe(link_section = \"{at}\")] static EARLY: extern \"C\" fn() = early;\nfn main() {{ println!(\"{{}}\", dep::get()); }}\n");
        stays_ordinary(&Place::new(name, dep, &main), why);
    }
}

/// What a build script says to have the exceptions of the C runtime in the program and the rest from Windows (`static_vcruntime`, every program made with Tauri).
const MIXED: &str = "fn main() { for a in [\"/NODEFAULTLIB:libvcruntimed.lib\", \"/NODEFAULTLIB:vcruntime.lib\", \"/NODEFAULTLIB:vcruntimed.lib\", \"/NODEFAULTLIB:libcmtd.lib\", \"/NODEFAULTLIB:msvcrt.lib\", \"/NODEFAULTLIB:msvcrtd.lib\", \"/NODEFAULTLIB:libucrt.lib\", \"/NODEFAULTLIB:libucrtd.lib\", \"/DEFAULTLIB:libcmt.lib\", \"/DEFAULTLIB:libvcruntime.lib\", \"/DEFAULTLIB:ucrt.lib\"] { println!(\"cargo::rustc-link-arg={a}\"); } }\n";

/// Each part has its own exceptions of the C runtime then. Panics have to cross the border in both directions, one inside another and in threads, and memory and `errno` have to be the same ones.
#[test]
fn only_the_exceptions_are_linked_in() {
    let dep = r##"unsafe extern "C" { pub fn malloc(n: usize) -> *mut u8; pub fn free(p: *mut u8); fn _errno() -> *mut i32; }
pub struct Loud(pub u32); impl Drop for Loud { fn drop(&mut self) { println!("{} gone, panicking {}", self.0, std::thread::panicking()); } }
/// A panic is thrown and caught while another one is under way.
pub struct Inner; impl Drop for Inner { fn drop(&mut self) { println!("inner {:?}", std::panic::catch_unwind(|| std::panic::panic_any(1u32)).unwrap_err().downcast::<u32>()); } }
#[inline(never)] pub fn call(f: &dyn Fn(u32) -> u32, x: u32) -> u32 { let _l = Loud(x); let _i = Inner; f(x) }
#[inline(never)] pub fn caught(f: &(dyn Fn() + std::panic::RefUnwindSafe)) -> Option<u64> { std::panic::catch_unwind(f).err()?.downcast::<u64>().ok().map(|b| *b) }
#[inline(never)] pub fn fail(x: u64) -> u64 { let _l = Loud(x as u32); std::panic::panic_any(x) }
#[inline(never)] pub fn again(f: &(dyn Fn() + std::panic::RefUnwindSafe)) { if let Err(e) = std::panic::catch_unwind(f) { let _l = Loud(50); std::panic::resume_unwind(e) } }
#[inline(never)] pub fn block() -> *mut u8 { unsafe { malloc(100) } }
#[inline(never)] pub fn set(n: i32) { unsafe { *_errno() = n } }
"##;
    let main = r##"use dep::*; use std::panic::catch_unwind;
unsafe extern "C" { fn _errno() -> *mut i32; fn _msize(p: *mut u8) -> usize; }
struct Mine; impl Drop for Mine { fn drop(&mut self) { println!("mine {:?}", caught(&|| { fail(2); })); } }
fn all() {
    println!("{:?}", catch_unwind(|| fail(3)).unwrap_err().downcast::<u64>());
    println!("{:?}", caught(&|| std::panic::panic_any(4u64)));
    println!("{:?}", catch_unwind(|| { let _m = Mine; call(&|x| { let _m = Mine; std::panic::panic_any(x + 1) }, 5) }).unwrap_err().downcast::<u32>());
    println!("{:?}", catch_unwind(|| again(&|| again(&|| { let _m = Mine; fail(6); }))).unwrap_err().downcast::<u64>());
    println!("{:?}", caught(&|| { let e = catch_unwind(|| fail(7)).unwrap_err(); let _l = Loud(8); println!("{:?}", caught(&|| { fail(9); })); std::panic::resume_unwind(e) }));
    println!("{:?}", catch_unwind(|| { let v: Vec<u32> = Vec::new(); v[std::env::args().count()] }).unwrap_err().downcast::<String>());
}
fn main() {
    std::panic::set_hook(Box::new(|i| println!("panic at {}", i.location().unwrap())));
    all(); println!("{}", std::thread::spawn(all).join().is_ok()); println!("{:?}", std::thread::spawn(|| fail(10)).join().unwrap_err().downcast::<u64>());
    unsafe { let b = block(); println!("{}", _msize(b)); free(b); set(33); println!("{}", *_errno()); }
    println!("own {} {} {}", own::value(), idle::idle(), start::RAN.load(std::sync::atomic::Ordering::SeqCst));
    fail(11);
}
"##;
    let p = Place::new("mixed", dep, main);
    for at in ["first", "second"] { p.write(&format!("{at}/build.rs"), MIXED); }
    p.both("first", &["run"], "first");
    let made = p.quiet();
    p.change("first/src/main.rs", "println!(\"own", "println!(\"my own");
    let (said, log) = p.both("first", &["run"], "edited");
    assert!(said.contains("my own 1 5 7") && p.is_split("first", "app.exe"), "{made}{log}");
    let (_, log) = p.both("second", &["run"], "a second folder");
    assert!(p.is_split("second", "app.exe"), "{log}");
}

/// The own part of a large project takes longer than to patch a program in one piece. Then the first edit is linked in two parts, what the linker needs to patch is made in the quiet, and the next edits are
/// patched, as long as that is quicker.
#[test]
fn a_large_project_is_linked_in_place_after_the_first_edit() { large("large", false); }

/// Git tells that nobody changed the branch, so the notes about the program rest (`docs/rest.md`) and the program that was patched last stays where it was. A link in two parts in between takes nothing away
/// from it, and the next edit can be patched at once.
#[test]
fn a_large_project_with_git_is_linked_in_place_after_the_first_edit() { large("large-git", true); }

/// `git`: does it tell of branches? The folder has its own, because the repository around the tests would answer, too.
fn large(name: &str, git: bool) {
    let mut p = Place::new(name, DEP, MAIN);
    p.write("first/.git/HEAD", "ref: refs/heads/main\n");
    if git { p.write("first/.git/logs/HEAD", &format!("{} {} A <a> 1 +0000\tcommit (initial): one\n", "0".repeat(40), "1".repeat(40))); }
    // Not `RAVUST_ONCE=1`, which asks for two parts always. The notes say that the link is long.
    p.small_too = false;
    p.both("first", &["run"], "first");
    let state = fs::read_dir(p.root.join("first/with/debug/.ravust")).unwrap().map(|e| e.unwrap().path()).find(|d| d.file_name().unwrap().to_string_lossy().starts_with("app-")).unwrap();
    let links = || fs::read_to_string(state.join("links.json")).unwrap();
    let took = |split: u32, place: &str| { let mut l: serde_json::Value = serde_json::from_str(&links()).unwrap(); l["split"] = split.into(); l["plain"] = 5000.into(); l["before"] = 5000.into(); l["place"] = serde_json::from_str(place).unwrap(); fs::write(state.join("links.json"), l.to_string()).unwrap(); };
    // What the linker can patch, for whoever has to find out why an edit went the other way.
    let there = || fs::read_dir(state.join("inplace")).into_iter().flatten().chain(fs::read_dir(&state).unwrap()).map(|e| e.unwrap()).filter(|e| e.path().is_file()).map(|e| { let m = fs::metadata(e.path()).unwrap(); format!("{} {} {:?}{}\n", e.path().strip_prefix(&state).unwrap().display(), m.len(), m.modified().unwrap(), if e.file_name() == "made" { fs::read_to_string(e.path()).unwrap() } else { String::new() }) }).collect::<String>();
    let mut seen = String::new();
    let mut last = "println!(\"own".to_owned();
    let mut edit = |n: u32, split: bool| {
        seen += &format!("before edit {n}: {}\n{}", links(), there());
        let new = format!("println!(\"{n} own");
        p.change("first/src/main.rs", &last, &new);
        last = new;
        let (said, log) = p.both("first", &["run"], &format!("edit {n}"));
        assert!(said.contains(&format!("{n} own")) && p.is_split("first", "app.exe") == split, "edit {n}: {log}\n{}\n{}{seen}", links(), there());
        seen += &format!("after edit {n}: {}\n{}\n", links(), fs::read_to_string(p.root.join("log")).unwrap_or_default());
    };
    took(0, "[]");
    edit(0, false);
    p.quiet();
    took(1000, "[]");
    edit(1, true);
    assert!(!state.join("inplace/waiting.json").exists(), "a small project needs nothing else");
    took(5000, "[]");
    edit(2, true);
    assert!(state.join("inplace/waiting.json").exists());
    p.quiet();
    took(5000, "[]");
    edit(3, false);
    took(5000, "[300]");
    edit(4, false);
    // Patching lost.
    took(5000, "[6000]");
    edit(5, true);
    took(5000, "[300]");
    edit(6, !git);
    p.quiet();
    took(5000, "[300]");
    edit(7, false);
    println!("{seen}");
}

/// A crate from a folder in the place of a package (`[patch]`), as people do who repair one. It is a crate of the project, and packages stand above it. It goes with them, and so does the one below it.
#[test]
fn packages_above_a_crate_of_the_project() {
    let dep = "pub static N: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);\n#[inline(never)] pub fn one() -> u32 { low::made(1u32) + low::COUNT.fetch_add(1, std::sync::atomic::Ordering::SeqCst) }\n";
    let p = Place::new("patched", dep, "fn main() { println!(\"X {} {} {} {}\", dep::one(), low::made(2u32), low::COUNT.load(std::sync::atomic::Ordering::SeqCst), own::value()); }\n");
    let toml = |n: &str, rest: &str| format!("[package]\nname = \"{n}\"\nversion = \"0.1.0\"\nedition = \"2024\"\n{rest}");
    p.write("packages/dep/Cargo.toml", &toml("dep", "[dependencies]\nlow = \"0.1.0\"\n"));
    p.write("patched/low/Cargo.toml", &toml("low", "[dependencies]\nlowest = { path = \"../lowest\" }\n[workspace]\n"));
    p.write("patched/low/src/lib.rs", "pub static COUNT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(10);\npub fn made<T: Into<u32>>(n: T) -> u32 { inner(n.into()) }\n#[inline(never)] pub fn inner(n: u32) -> u32 { n + lowest::lowest() }\n");
    p.write("patched/lowest/Cargo.toml", &toml("lowest", "[workspace]\n"));
    p.write("patched/lowest/src/lib.rs", "#[inline(never)] pub fn lowest() -> u32 { 100 }\n");
    let c = fs::read_to_string(p.root.join("first/Cargo.toml")).unwrap();
    p.write("first/Cargo.toml", &(c.replace("[workspace]", "low = \"0.1.0\"\n[workspace]") + "[patch.crates-io]\nlow = { path = \"../patched/low\" }\n"));
    p.both("first", &["run"], "first");
    let made = p.quiet();
    assert!(made.contains("packages need liblow") && made.contains(": made"), "{made}");
    p.change("first/src/main.rs", "\"X ", "\"Y ");
    let (said, log) = p.both("first", &["run"], "edited");
    assert!(said.contains("Y 111 102 11 1") && p.is_split("first", "app.exe"), "{said}{log}");
    // The repaired crate is repaired once more: the ordinary link first, then two parts with the new one.
    p.change("patched/lowest/src/lib.rs", "100", "200");
    let (said, _) = p.both("first", &["run"], "the crate in the image is edited");
    assert!(said.contains("Y 211 202 11 1"), "{said}");
    let made = p.quiet();
    p.change("first/src/main.rs", "\"Y ", "\"Z ");
    let (said, log) = p.both("first", &["run"], "edited again");
    assert!(said.contains("Z 211 202 11 1") && p.is_split("first", "app.exe"), "{said}{made}{log}");
    // Two edits before the quiet comes: both images are asked for, and only the crate of the second one still lies there. Then the first of them comes back.
    for n in ["300", "400"] { p.change("patched/lowest/src/lib.rs", if n == "300" { "200" } else { "300" }, n); p.both("first", &["run"], n); }
    let made = p.quiet();
    assert!(made.contains("has changed since it was asked for"), "{made}");
    p.change("patched/lowest/src/lib.rs", "400", "300");
    p.both("first", &["run"], "the crate as it was before");
    p.change("first/src/main.rs", "\"Z ", "\"V ");
    let (said, log) = p.both("first", &["run"], "and an edit above it");
    assert!(said.contains("V 311 302 11 1"), "{said}{log}");
    let made = p.quiet();
    p.change("first/src/main.rs", "\"V ", "\"U ");
    let (said, log) = p.both("first", &["run"], "with its own image");
    assert!(said.contains("U 311 302 11 1") && p.is_split("first", "app.exe"), "{said}{made}{log}");
}

/// 36 functions for the start of the program in 25 modules of different sizes, which do not stand in the order of their names.
fn modules() -> String {
    (0..25u32).map(|n| n * 11 % 25).map(|n| {
        let code: String = (0..[0, 2, 10, 60, 0][n as usize * 7 % 5]).map(|i| format!("pub fn f{i}(x: u32) -> String {{ format!(\"{{x}} {{:?}}\", vec![x; {i}]) }} ")).collect();
        let starts: String = [Some(n), (n < 11).then_some(n + 25)].into_iter().flatten().map(|s| format!("extern \"C\" fn s{s}() {{ crate::ALL.lock().unwrap().push({s}); }} #[used] #[unsafe(link_section = \".CRT$XCU\")] static S{s}: extern \"C\" fn() = s{s}; ")).collect();
        format!("pub mod {}{n} {{ {code}{starts}}}\n", ["a", "x", "c", "z", "b", "y"][n as usize % 6])
    }).collect::<String>() + "pub static ALL: std::sync::Mutex<Vec<u32>> = std::sync::Mutex::new(Vec::new());\n"
}
/// Every one of them has run, and none twice.
fn all_ran(said: &str) {
    let mut all: Vec<u32> = said.split_once('[').unwrap().1.split_once(']').unwrap().0.split(", ").map(|n| n.parse().unwrap()).collect();
    all.sort_unstable();
    assert_eq!(all, (0..36).collect::<Vec<_>>(), "{said}");
}

/// A crate without notes has its functions for the start in many objects. In two parts they run in the order that cargo's own link gives the same libraries.
#[test]
fn starts_of_a_crate_without_notes() {
    let p = Place::new("no-notes-starts", "pub fn one() -> u32 { 1 }\n", "fn main() { println!(\"X {} {:?}\", dep::one(), own::ALL.lock().unwrap()); }\n");
    p.write("first/own/src/lib.rs", &modules());
    let run = |tool: bool| {
        let _ = fs::remove_file(p.root.join("log"));
        let o = p.command("cargo", "first", tool).env("CARGO_TARGET_DIR", p.root.join("first/with")).env("RAVUST_PLAIN", "always").args(["run", "--offline"]).output().unwrap();
        assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
        (String::from_utf8(o.stdout).unwrap(), String::from_utf8_lossy(&o.stderr).into_owned())
    };
    run(true);
    assert!(!fs::read_dir(p.root.join("first/with/debug/incremental")).unwrap().any(|e| e.unwrap().file_name().to_string_lossy().starts_with("own-")));
    let made = p.quiet();
    p.change("first/src/main.rs", "\"X ", "\"Y ");
    let (ours, _) = run(true);
    assert!(ours.starts_with("Y 1 [") && p.is_split("first", "app.exe"), "{ours}{made}");
    all_ran(&ours);
    // The program once more, by cargo alone.
    for d in fs::read_dir(p.root.join("first/with/debug/incremental")).unwrap().map(|d| d.unwrap().path()) { if d.file_name().unwrap().to_string_lossy().starts_with("app-") { fs::remove_dir_all(d).unwrap(); } }
    let main = fs::read_to_string(p.root.join("first/src/main.rs")).unwrap();
    p.write("first/src/main.rs", &main);
    let (cargos, said) = run(false);
    assert!(!said.contains("Compiling own") && !p.is_split("first", "app.exe"), "{said}");
    assert_eq!(ours, cargos);
}

/// The same place in the image, and that crate is compiled without rustc's notes after a change below it. Then the names of its objects are the same every time, and only what is in them tells one from
/// another. What it has for the start and the end keeps its order.
#[test]
fn a_crate_without_notes_in_the_image() {
    let p = Place::new("no-notes", "pub fn one() -> u32 { low::made() }\n", "fn main() { println!(\"X {} {} {:?}\", dep::one(), own::value(), low::ALL.lock().unwrap()); }\n");
    let toml = |n: &str, rest: &str| format!("[package]\nname = \"{n}\"\nversion = \"0.1.0\"\nedition = \"2024\"\n{rest}");
    p.write("packages/dep/Cargo.toml", &toml("dep", "[dependencies]\nlow = \"0.1.0\"\n"));
    p.write("patched/low/Cargo.toml", &toml("low", "[dependencies]\nlowest = { path = \"../lowest\" }\n[workspace]\n"));
    p.write("patched/low/src/lib.rs", &format!("pub static ALL: std::sync::Mutex<Vec<&str>> = std::sync::Mutex::new(Vec::new());\n#[inline(never)] pub fn made() -> u32 {{ lowest::number(1u32) }}\n{}{}", starter("crate::", "one"), starter("crate::", "two")));
    p.write("patched/lowest/Cargo.toml", &toml("lowest", "[workspace]\n"));
    p.write("patched/lowest/src/lib.rs", "pub fn number<T: Into<u32>>(n: T) -> u32 { n.into() + 100 }\n");
    let c = fs::read_to_string(p.root.join("first/Cargo.toml")).unwrap();
    p.write("first/Cargo.toml", &(c.replace("[workspace]", "low = \"0.1.0\"\n[workspace]") + "[patch.crates-io]\nlow = { path = \"../patched/low\" }\n"));
    p.both("first", &["run"], "first");
    let made = p.quiet();
    assert!(made.contains("packages need liblow") && made.contains(": made"), "{made}");
    p.change("first/src/main.rs", "\"X ", "\"Y ");
    let (said, log) = p.both("first", &["run"], "edited");
    assert!(said.contains("Y 101 1 ") && p.is_split("first", "app.exe"), "{said}{log}");
    let notes = p.root.join("first/with/debug/incremental");
    for (from, to, was, is) in [("100", "200", "\"Y ", "\"Z "), ("200", "300", "\"Z ", "\"W ")] {
        // As in a folder that was filled from the store.
        fs::remove_dir_all(&notes).unwrap();
        // Something new that is public, so that all above is compiled as after a change of branch.
        p.change("patched/lowest/src/lib.rs", &format!("+ {from} }}"), &format!("+ {to} }} pub fn new_{to}() {{}}"));
        let (said, _) = p.both("first", &["run"], "a change below the crate in the image");
        assert!(said.contains(&format!(" {} 1 ", to.parse::<u32>().unwrap() + 1)), "{said}");
        assert!(!fs::read_dir(&notes).unwrap().any(|e| e.unwrap().file_name().to_string_lossy().starts_with("low-")), "it was compiled with notes");
        let made = p.quiet();
        p.change("first/src/main.rs", was, is);
        let (said, log) = p.both("first", &["run"], "edited again");
        assert!(said.contains(&format!("{} {} 1 ", &is[1..2], to.parse::<u32>().unwrap() + 1)) && p.is_split("first", "app.exe"), "{said}{made}{log}");
    }
}

/// A C library that the linker is given by itself (`static:-bundle`, or `pragma comment(lib)` in an object). It has a variable that nobody can see, and the project and a package count in the same one: the
/// ordinary link stays. When only the package uses it, the program is made in two parts, until an edit asks for another piece of the library.
#[test]
fn a_c_library_is_there_once() {
    let source = [("count.c", "static int n; int open_value = 7; int counter_inc(void) { return ++n; }\n"), ("more.c", "int counter_inc(void); extern int open_value; int counter_two(void) { counter_inc(); open_value++; return counter_inc(); }\n")];
    let dep = "unsafe extern \"C\" { fn counter_inc() -> i32; static open_value: i32; }\n#[inline(never)] pub fn inc() -> i32 { unsafe { counter_inc() } } #[inline(always)] pub fn near() -> i32 { unsafe { counter_inc() } } #[inline(never)] pub fn value() -> i32 { unsafe { (&raw const open_value).read_volatile() } }\n";
    let main = "unsafe extern \"C\" { fn counter_inc() -> i32; }\nfn two() -> i32 { 0 }\nfn main() { println!(\"X {} {} {} {} {} {}\", dep::inc(), unsafe { counter_inc() }, dep::inc(), dep::near(), two(), dep::value()); }\n";
    for (kind, crt, both) in [("given", false, true), ("given", true, true), ("asked", false, true), ("given", false, false)] {
        let (dep, main) = if both { (dep.to_owned(), main.to_owned()) } else { (dep.replace("inline(always)", "inline(never)"), main.replace("unsafe { counter_inc() }", "dep::inc()")) };
        let p = Place::new(&format!("c-library-{kind}-{crt}-{both}"), &dep, &main);
        if crt { inside(&p); }
        let at = p.root.join("packages/dep");
        let run = |tool: &str, args: &[&str]| { let o = find_msvc_tools::find("x86_64-pc-windows-msvc", tool).expect("Microsoft's tools").current_dir(&at).args(args).output().unwrap(); assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stdout)); };
        for (name, text) in source { p.write(&format!("packages/dep/{name}"), text); run("cl.exe", &["/nologo", "/c", "/Zl", "/Z7", name]); }
        run("lib.exe", &["/nologo", "/OUT:counting.lib", "count.obj", "more.obj"]);
        // An object in the package's own library names the other one.
        p.write("packages/dep/names.c", "#pragma comment(lib, \"counting.lib\")\nint names_it(void) { return 3; }\n");
        run("cl.exe", &["/nologo", "/c", "/Zl", "/Z7", "names.c"]);
        run("lib.exe", &["/nologo", "/OUT:naming.lib", "names.obj"]);
        let words = if kind == "given" { "println!(\"cargo::rustc-link-lib=static:-bundle=counting\");" } else { "println!(\"cargo::rustc-link-lib=static=naming\");" };
        p.write("packages/dep/build.rs", &format!("fn main() {{ println!(\"cargo::rustc-link-search=native={{}}\", std::env::var(\"CARGO_MANIFEST_DIR\").unwrap()); {words} }}\n"));
        if kind == "asked" { p.write("packages/dep/src/lib.rs", &(dep.clone() + "unsafe extern \"C\" { fn names_it() -> i32; } #[used] static NAMES: unsafe extern \"C\" fn() -> i32 = names_it;\n")); }
        p.both("first", &["run"], "first");
        let made = p.quiet();
        p.change("first/src/main.rs", "\"X ", "\"Y ");
        let (said, log) = p.both("first", &["run"], "edited");
        assert!(said.contains("Y 1 2 3 4 0 7"), "{kind} {crt}: {said}{made}{log}");
        assert_eq!(p.is_split("first", "app.exe"), !both, "{kind} {crt}: {made}{log}");
        assert!(!both || kind == "asked" || log.contains("use the C library counting.lib"), "{kind} {crt}: {log}");
        p.change("first/src/main.rs", "fn two() -> i32 { 0 }", "unsafe extern \"C\" { fn counter_two() -> i32; } fn two() -> i32 { unsafe { counter_two() } }");
        let (said, log) = p.both("first", &["run"], "another piece of the library");
        assert!(said.contains("Y 1 2 3 4 6 8"), "{kind} {crt}: {said}{log}");
        assert!(!p.is_split("first", "app.exe"), "{kind} {crt}: {log}");
    }
}

/// Windows lays a large stack where the packages' image belongs, and the program would not start.
#[test]
fn a_program_with_a_large_stack() {
    for (size, stays) in [("268435456", true), ("0x4000000", false)] {
        let p = Place::new(&format!("stack-{size}"), "pub fn one() -> u32 { 1 }\n", "fn main() { println!(\"{}\", dep::one()); }\n");
        p.write("first/build.rs", &format!("fn main() {{ println!(\"cargo::rustc-link-arg-bins=/STACK:{size}\"); }}\n"));
        if stays { stays_ordinary(&p, "so much stack"); continue; }
        p.both("first", &["run"], "first");
        let made = p.quiet();
        p.change("first/src/main.rs", "fn main() {", "fn main() { println!(\"edited\");");
        let (_, log) = p.both("first", &["run"], "edited");
        assert!(p.is_split("first", "app.exe"), "{made}{log}");
    }
}

/// Only one of two programs has a file of resources. A package that looks into its own file must not find it for the other program.
#[test]
fn resources_of_another_program() {
    let dep = "#[link(name = \"kernel32\")] unsafe extern \"system\" { fn FindResourceW(m: usize, n: usize, t: usize) -> usize; } unsafe extern \"C\" { static __ImageBase: u8; }\n#[inline(never)] pub fn has() -> bool { unsafe { FindResourceW(&raw const __ImageBase as usize, 7, 10) != 0 } }\n";
    let main = "fn main() { println!(\"X {}\", dep::has()); }\n";
    let p = Place::new("other-resources", dep, main);
    p.write("first/src/bin/other.rs", main);
    p.write("first/build.rs", r##"fn main() {
    let entry = |kind: u16, name: u16, data: &[u8]| { let mut d = Vec::new(); for w in [data.len() as u32, 32] { d.extend(w.to_le_bytes()); } for h in [0xffff, kind, 0xffff, name] { d.extend(h.to_le_bytes()); } d.extend([0; 16]); d.extend(data); while d.len() % 4 != 0 { d.push(0); } d };
    let file = std::path::Path::new(&std::env::var("OUT_DIR").unwrap()).join("app.res");
    std::fs::write(&file, [entry(0, 0, b""), entry(10, 7, b"data")].concat()).unwrap();
    println!("cargo::rustc-link-arg-bin=app={}", file.display());
}
"##);
    p.both("first", &["run", "--bin", "app"], "the one with resources");
    p.quiet();
    for n in 1..3 {
        p.change("first/src/bin/other.rs", if n == 1 { "\"X " } else { "\"X 1 " }, &format!("\"X {} ", if n == 1 { "1" } else { "2" }));
        let (said, log) = p.both("first", &["run", "--bin", "other"], &format!("the other one, {n}"));
        assert!(said.contains("false"), "{said}{log}");
        p.quiet();
    }
}

/// Both register something at the start with the runtime in files of its own. There the packages' image is always first, and in one piece the project is.
#[test]
fn the_project_and_a_package_start_something() {
    let dep = "use std::sync::Mutex; pub static ALL: Mutex<Vec<u32>> = Mutex::new(Vec::new()); extern \"C\" fn theirs() { ALL.lock().unwrap().push(100); } #[used] #[unsafe(link_section = \".CRT$XCU\")] static THEIRS: extern \"C\" fn() = theirs;\n";
    is_in_two_parts(&Place::new("both-start", dep, "extern \"C\" fn mine() { dep::ALL.lock().unwrap().push(1); } #[used] #[unsafe(link_section = \".CRT$XCU\")] static MINE: extern \"C\" fn() = mine;\nfn main() { println!(\"{:?}\", dep::ALL.lock().unwrap()); }\n"), "[1, 100]");
}

/// Windows calls these before the program begins, and there they would call a package that is not there yet.
#[test]
fn a_project_that_hears_of_threads() {
    let dep = "use std::sync::atomic::*; static ALL: AtomicU32 = AtomicU32::new(0); #[inline(never)] pub fn note() -> u32 { ALL.fetch_add(1, Ordering::SeqCst) }\n";
    stays_ordinary(&Place::new("callback", dep, "use std::ffi::c_void; unsafe extern \"C\" { static _tls_used: u8; }\nextern \"system\" fn mine(_: *mut c_void, why: u32, _: *mut c_void) { if why == 1 { dep::note(); } } #[used] #[unsafe(link_section = \".CRT$XLB\")] static MINE: extern \"system\" fn(*mut c_void, u32, *mut c_void) = mine;\nfn main() { std::hint::black_box(&raw const _tls_used); std::thread::spawn(|| ()).join().unwrap(); println!(\"heard {}\", dep::note()); }\n"), "runs before the packages are there");
}

/// The person has asked for the linker that comes with Rust.
#[test]
fn a_program_that_rust_lld_links() {
    let p = Place::new("rust-lld", DEP, MAIN);
    for at in ["first", "second"] {
        let c = fs::read_to_string(p.root.join(at).join(".cargo/config.toml")).unwrap();
        p.write(&format!("{at}/.cargo/config.toml"), &format!("{c}[target.x86_64-pc-windows-msvc]\nlinker = \"rust-lld\"\n"));
    }
    p.both("first", &["run"], "first");
    let made = p.quiet();
    p.change("first/src/main.rs", "println!(\"own", "println!(\"my own");
    let (said, log) = p.both("first", &["run"], "edited");
    assert!(said.contains("my own") && p.is_split("first", "app.exe"), "{said}\n{made}{log}");
    let (_, log) = p.both("second", &["run"], "a second folder");
    assert!(p.is_split("second", "app.exe"), "{log}");
}

/// A name that only C++ writes: with exceptions in each part, C++ in the project could ask one part for what the other has.
#[test]
fn c_plus_plus_beside_exceptions_of_its_own() {
    let p = Place::new("mixed-cpp", "pub fn one() -> u32 { 1 }\n", "#[unsafe(export_name = \"?f@@YAHXZ\")] pub extern \"C\" fn f() -> i32 { 4 }\nfn main() { println!(\"{} {}\", dep::one(), f()); }\n");
    p.write("first/build.rs", MIXED);
    stays_ordinary(&p, "C++ in the project");
}

/// `+crt-static` for the computer the program is built for.
fn inside(p: &Place) {
    for at in ["first", "second"] {
        let c = fs::read_to_string(p.root.join(at).join(".cargo/config.toml")).unwrap();
        p.write(&format!("{at}/.cargo/config.toml"), &format!("{c}[target.x86_64-pc-windows-msvc]\nrustflags = [\"-Ctarget-feature=+crt-static\"]\n"));
    }
}

/// The whole C runtime in the program, and packages that use everything it keeps: files, `errno`, the locale, variables, the list for the end, `assert`. It is the only one, in the image, and begins the program from there.
#[test]
fn the_whole_c_runtime_is_linked_in() {
    let dep = r##"use std::ffi::{CStr, c_char, c_int, c_void};
unsafe extern "C" { fn malloc(n: usize) -> *mut c_void; fn free(p: *mut c_void); fn _errno() -> *mut c_int; fn atexit(f: extern "C" fn()) -> c_int; fn getenv(n: *const c_char) -> *const c_char; fn setlocale(k: c_int, n: *const c_char) -> *const c_char;
    fn puts(t: *const c_char) -> c_int; fn fflush(f: *mut c_void) -> c_int; fn abort() -> !; fn exit(c: c_int) -> !; fn _wassert(m: *const u16, f: *const u16, l: u32); fn toupper(c: c_int) -> c_int; fn strtol(t: *const c_char, e: *mut *mut c_char, b: c_int) -> i32;
    fn __p___argc() -> *mut c_int; fn _set_error_mode(m: c_int) -> c_int; fn _query_app_type() -> c_int; } #[link(name = "kernel32")] unsafe extern "system" { fn GetModuleHandleExW(f: u32, a: *const u16, m: *mut usize) -> i32; fn GetModuleHandleW(n: *const u16) -> usize; }
#[inline(never)] pub fn file() -> bool { let mut m = 0; unsafe { GetModuleHandleExW(4, file as *const () as *const u16, &mut m) != 0 && m == GetModuleHandleW(std::ptr::null()) && GetModuleHandleExW(0, wide("none.dll").as_ptr(), &mut m) == 0 && m == 0 } }
extern "C" fn last() { unsafe { puts(c"last of the package".as_ptr()); } }
fn wide(t: &str) -> Vec<u16> { t.encode_utf16().chain([0]).collect() }
pub struct Loud(pub &'static str); impl Drop for Loud { fn drop(&mut self) { println!("{} gone", self.0); } }
thread_local! { pub static THEIRS: Loud = const { Loud("theirs") }; }
#[inline(never)] pub fn begin() { unsafe { atexit(last); puts(c"written by C".as_ptr()); THEIRS.with(|_| ()); println!("arguments {} mode {}", *__p___argc(), _set_error_mode(3)); } }
#[inline(never)] pub fn flush() { unsafe { fflush(std::ptr::null_mut()); } }
#[inline(never)] pub fn numbers() -> String { unsafe { let p = malloc(64); let ok = !p.is_null(); free(p); *_errno() = 0; let n = strtol(c"99999999999999".as_ptr(), std::ptr::null_mut(), 10); format!("{ok} {n} {} {}", *_errno(), toupper(97)) } }
#[inline(never)] pub fn variable() -> String { unsafe { let v = getenv(c"SET_BY_RUST".as_ptr()); let w = getenv(c"FROM_OUTSIDE".as_ptr()); [v, w].iter().map(|v| if v.is_null() { "none".to_owned() } else { CStr::from_ptr(*v).to_string_lossy().into_owned() }).collect::<Vec<_>>().join(" ") } }
#[inline(never)] pub fn locale() -> String { unsafe { let one = CStr::from_ptr(setlocale(0, std::ptr::null())).to_string_lossy().into_owned(); setlocale(0, c"C".as_ptr()); one } }
#[inline(never)] pub fn end(way: &str) { unsafe { if _query_app_type() != 1 { println!("it would open a window"); std::process::exit(99); } match way { "assert" => _wassert(wide("1 == 2").as_ptr(), wide("dep.c").as_ptr(), 7), "abort" => abort(), "leave" => exit(5), _ => {} } } }
#[inline(never)] pub fn fail(x: u64) -> u64 { let _l = Loud("failed"); std::panic::panic_any(x) }
#[inline(never)] pub fn caught(f: &(dyn Fn() + std::panic::RefUnwindSafe)) -> Option<u64> { std::panic::catch_unwind(f).err()?.downcast::<u64>().ok().map(|b| *b) }
"##;
    let main = r##"use dep::*;
thread_local! { static MINE: Loud = const { Loud("mine") }; }
fn main() {
    let way = std::env::args().nth(1).unwrap_or_default();
    std::panic::set_hook(Box::new(|i| eprintln!("panic at {}", i.location().unwrap())));
    begin(); MINE.with(|_| ());
    unsafe { std::env::set_var("SET_BY_RUST", "now"); }
    println!("X {} {} {}", numbers(), variable(), locale());
    println!("{}", std::backtrace::Backtrace::force_capture().to_string().lines().filter(|l| !l.contains("rustc") && !l.contains("runtime")).collect::<Vec<_>>().join("\n"));
    println!("{:?} {:?}", caught(&|| std::panic::panic_any(4u64)), std::panic::catch_unwind(|| fail(3)).unwrap_err().downcast::<u64>());
    std::thread::spawn(|| { MINE.with(|_| ()); begin(); println!("{:.3}", std::hint::black_box(2f64).powf(0.5) + std::hint::black_box(1f64).sin() + (std::hint::black_box(7f64) % 3.0)); }).join().unwrap();
    println!("own {} {} {} {}", own::value(), idle::idle(), start::RAN.load(std::sync::atomic::Ordering::SeqCst), file());
    if way != "lost" { flush(); }
    end(&way);
    match way.as_str() { "exit" => std::process::exit(3), "panic" => panic!("own"), "lost" => std::process::exit(4), "stop" => std::process::abort(), "beside" => { std::thread::spawn(|| loop { numbers(); }); std::thread::sleep(std::time::Duration::from_millis(1)); } _ => {} }
}
"##;
    let p = Place::new("static", dep, main);
    inside(&p);
    p.both("first", &["run"], "first");
    let made = p.quiet();
    p.change("first/src/main.rs", "\"X ", "\"Y ");
    let (said, log) = p.both("first", &["run"], "edited");
    assert!(said.contains("Y true 2147483647 34 65 none none C") && said.contains("last of the package") && p.is_split("first", "app.exe"), "{said}\n{made}{log}");
    ravust_os::no_error_boxes();
    let mut bad = Vec::new();
    for way in ["", "exit", "lost", "panic", "stop", "abort", "leave", "assert"] {
        let say = |tool: &str| { let mut c = Command::new(p.root.join("first").join(tool).join("debug/app.exe")); let o = ended(c.arg(way).env("FROM_OUTSIDE", "seen").env("RUST_BACKTRACE", "0")); (o.0, o.1, o.2) };
        let (a, b) = (say("with"), say("without"));
        println!("{way}: {b:?}");
        if a != b { bad.push(format!("{way}:\n{a:?}\n--- instead of\n{b:?}")); }
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
    // Another thread takes and gives memory all the time while the program ends. It writes nothing: Windows ends it with the lock of the output in its hand, and then a program in one piece waits forever for its last words, too.
    for _ in 0..20 { let mut c = Command::new(p.root.join("first/with/debug/app.exe")); assert_eq!(ended(c.arg("beside")).0, Some(0)); }
    let (_, log) = p.both("second", &["run"], "a second folder");
    assert!(p.is_split("second", "app.exe"), "{log}");
}

/// Runs a program that could open a window and wait for somebody. After 20 seconds it is ended, and that is told as another code.
fn ended(c: &mut Command) -> (Option<i32>, String, String) {
    use std::io::Read;
    let mut child = c.stdin(std::process::Stdio::null()).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::piped()).spawn().unwrap();
    let (mut out, mut err) = (child.stdout.take().unwrap(), child.stderr.take().unwrap());
    let read = [std::thread::spawn(move || { let mut t = Vec::new(); let _ = out.read_to_end(&mut t); t }), std::thread::spawn(move || { let mut t = Vec::new(); let _ = err.read_to_end(&mut t); t })];
    let begun = std::time::Instant::now();
    let code = loop {
        if let Some(s) = child.try_wait().unwrap() { break s.code(); }
        if begun.elapsed().as_secs() > 20 { child.kill().unwrap(); child.wait().unwrap(); break Some(-999); }
        std::thread::sleep(std::time::Duration::from_millis(20));
    };
    let [out, err] = read.map(|r| String::from_utf8_lossy(&r.join().unwrap()).into_owned());
    (code, out, err)
}

/// The project shares everything that the runtime keeps with the packages: memory of one part is given back in the other, `errno`, the list for the end, the locale, signals, text that waits to be
/// written. Generic code of a package that asks for it becomes a part of the project.
#[test]
fn the_project_asks_the_c_runtime_inside() {
    let dep = r##"use std::ffi::{c_char, c_int}; unsafe extern "C" { fn malloc(n: usize) -> *mut u8; fn _errno() -> *mut c_int; fn puts(t: *const u8) -> c_int; fn atexit(f: extern "C" fn()) -> c_int; fn setlocale(k: c_int, t: *const u8) -> *const c_char; fn signal(n: c_int, f: usize) -> usize; fn raise(n: c_int) -> c_int; }
#[inline(never)] pub fn block() -> *mut u8 { unsafe { malloc(100) } } pub fn made<T>(n: T) -> (T, *mut u8) { (n, unsafe { malloc(101) }) }
#[inline(never)] pub fn number() -> i32 { unsafe { *_errno() } } extern "C" fn last() { unsafe { puts(b"last of the package\0".as_ptr()); } } extern "C" fn heard(n: c_int) { println!("heard {n}"); }
#[inline(never)] pub fn begin() { unsafe { puts(b"C of the package\0".as_ptr()); atexit(last); signal(8, heard as *const () as usize); } } #[inline(never)] pub fn send() { unsafe { raise(8); } }
#[inline(never)] pub fn locale() -> String { unsafe { std::ffi::CStr::from_ptr(setlocale(0, std::ptr::null())).to_string_lossy().into_owned() } }
"##;
    let main = r##"use std::ffi::{c_char, c_int}; unsafe extern "C" { fn free(p: *mut u8); fn _msize(p: *mut u8) -> usize; fn _errno() -> *mut c_int; fn puts(t: *const u8) -> c_int; fn atexit(f: extern "C" fn()) -> c_int; fn setlocale(k: c_int, t: *const u8) -> *const c_char; fn raise(n: c_int) -> c_int; }
extern "C" fn mine() { unsafe { puts(b"last of the project\0".as_ptr()); } }
fn main() { unsafe {
    dep::begin(); atexit(mine); puts(b"C of the project\0".as_ptr());
    let (a, (_, b)) = (dep::block(), dep::made(3u8)); println!("X {} {}", _msize(a), _msize(b)); free(a); free(b);
    *_errno() = 33; println!("{}", dep::number()); std::thread::spawn(|| println!("{}", dep::number())).join().unwrap();
    println!("{}", setlocale(0, b".UTF-8\0".as_ptr()).is_null()); println!("{}", dep::locale()); raise(8);
} }
"##;
    let p = Place::new("static-shared", dep, main);
    inside(&p);
    p.both("first", &["run"], "first");
    let made = p.quiet();
    p.change("first/src/main.rs", "\"X ", "\"Y ");
    let (said, log) = p.both("first", &["run"], "edited");
    assert!(said.contains("Y 100 101") && said.contains("last of the project") && said.contains("heard 8") && p.is_split("first", "app.exe"), "{said}\n{made}{log}");
    // Something that nobody asked for when the image was made. Another copy of the runtime would come with it.
    p.change("first/src/main.rs", "\"Y ", "\"Z ");
    p.change("first/src/main.rs", "fn free(p: *mut u8);", "fn free(p: *mut u8); fn _strdup(t: *const u8) -> *mut u8;");
    p.change("first/src/main.rs", "raise(8);", "raise(8); free(_strdup(b\"text\\0\".as_ptr()));");
    let (_, log) = p.both("first", &["run"], "asks for more");
    assert!(log.contains("_strdup") && !p.is_split("first", "app.exe"), "{log}");
}

/// C++ in a package: exceptions, objects that are made at the start and dropped at the end, values of a thread, text that waits, a real `assert`. C++ in the project keeps the ordinary link, because its
/// headers bring variables that the package has, too.
#[test]
fn c_plus_plus_and_the_c_runtime_inside() {
    let theirs = r##"#include <stdexcept>
#include <string>
#include <vector>
#include <iostream>
#include <cstdio>
#include <cassert>
struct Say { const char* n; Say(const char* n) : n(n) { printf("%s made\n", n); } ~Say() { printf("%s gone\n", n); } };
static Say at_start("static"); thread_local Say of_thread("of the thread");
extern "C" void fails(int n) { Say s("local"); if (n > 1) throw std::runtime_error("thrown " + std::to_string(n)); }
extern "C" int tries(int n) { of_thread.n = "of the thread"; try { fails(n); } catch (const std::exception& e) { std::cout << e.what() << " in flight " << std::uncaught_exceptions() << std::endl; try { throw; } catch (const std::runtime_error& again) { return (int)std::string(again.what()).size(); } } return 0; }
extern "C" void checks(int n) { assert(n == 1 && "one"); }
"##;
    let mine = "#include <stdexcept>\n#include <cstring>\n#include <cstdlib>\nextern \"C\" void fails(int n);\nextern \"C\" int catches(int n) { try { fails(n); } catch (const std::exception& e) { char* c = _strdup(e.what()); int l = (int)strlen(c); free(c); return l; } return -1; }\n";
    let main = r##"fn main() { let way = std::env::args().nth(1).unwrap_or_default(); println!("X {}", dep::tries(5)); std::thread::spawn(|| println!("{}", dep::tries(1))).join().unwrap(); if way == "assert" { dep::checks(2); } if way == "exit" { std::process::exit(3); } dep::checks(1); }
"##;
    let p = Place::new("static-cpp", "unsafe extern \"C\" { #[link_name = \"tries\"] fn inner(n: i32) -> i32; #[link_name = \"checks\"] fn inner_checks(n: i32); }\n#[inline(never)] pub fn tries(n: i32) -> i32 { unsafe { inner(n) } } #[inline(never)] pub fn checks(n: i32) { unsafe { inner_checks(n) } }\n", main);
    inside(&p);
    // Microsoft's compiler is there wherever its linker is. The names of the files are always the same, so an `assert` says the same.
    let library = |at: &str, name: &str, text: &str| {
        p.write(&format!("{at}/{name}.cpp"), text);
        let tool = |t: &str| { let mut c = find_msvc_tools::find("x86_64-pc-windows-msvc", t).expect("Microsoft's tools"); c.current_dir(p.root.join(at)); c };
        let ok = |c: &mut Command| { let o = c.output().unwrap(); assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stdout)); };
        ok(tool("cl.exe").args(["/nologo", "/c", "/MT", "/EHsc", "/Z7", "/std:c++17", &format!("{name}.cpp")]));
        ok(tool("lib.exe").args(["/nologo", &format!("/OUT:{name}.lib"), &format!("{name}.obj")]));
        p.write(&format!("{at}/build.rs"), &format!("fn main() {{ println!(\"cargo::rustc-link-search=native={{}}\", std::env::var(\"CARGO_MANIFEST_DIR\").unwrap()); println!(\"cargo::rustc-link-lib=static={name}\"); }}\n"));
    };
    library("packages/dep", "theirs", theirs);
    p.both("first", &["run"], "first");
    let made = p.quiet();
    p.change("first/src/main.rs", "\"X ", "\"Y ");
    let (said, log) = p.both("first", &["run"], "edited");
    assert!(said.contains("Y 8") && said.contains("static gone") && p.is_split("first", "app.exe"), "{said}\n{made}{log}");
    ravust_os::no_error_boxes();
    for way in ["assert", "exit"] {
        let say = |tool: &str| ended(Command::new(p.root.join("first").join(tool).join("debug/app.exe")).arg(way));
        let (a, b) = (say("with"), say("without"));
        println!("{way}: {b:?}");
        assert_eq!(a, b, "{way}");
    }
    // The project catches what the package has thrown. Each part has its own copy of what the compiler writes for that.
    library("first", "mine", mine);
    p.change("first/src/main.rs", "println!(\"Y {}\", dep::tries(5));", "unsafe extern \"C\" { fn catches(n: i32) -> i32; } println!(\"Z {} {}\", dep::tries(5), unsafe { catches(77) });");
    p.both("first", &["run"], "C++ in the project");
    let made = p.quiet();
    p.change("first/src/main.rs", "\"Z ", "\"Z  ");
    let (said, log) = p.both("first", &["run"], "C++ in the project, edited");
    assert!(said.contains("Z  8 9") && p.is_split("first", "app.exe"), "{said}{made}{log}");
}

/// A program without a console.
#[test]
fn no_console_and_the_c_runtime_inside() {
    let p = Place::new("static-window", "#[inline(never)] pub fn one() -> u32 { 1 }\n", "#![windows_subsystem = \"windows\"]\nfn main() { println!(\"X {}\", dep::one()); std::process::exit(4); }\n");
    inside(&p);
    p.both("first", &["run"], "first");
    let made = p.quiet();
    p.change("first/src/main.rs", "\"X ", "\"Y ");
    let (said, log) = p.both("first", &["run"], "edited");
    assert!(said.contains("Y 1") && p.is_split("first", "app.exe"), "{said}{made}{log}");
}

/// What the project has for the start (`inventory`, which nushell uses) runs once, in the order of a program in one piece: the program's, that of a crate below it, and then that of the packages. It can use
/// the C runtime, and what goes wrong in it ends the program in the same way. What the project has for the end keeps the ordinary link.
#[test]
fn the_project_has_a_start_and_the_c_runtime_inside() {
    let dep = "use std::sync::Mutex; pub static ALL: Mutex<Vec<u32>> = Mutex::new(Vec::new()); pub fn add(n: u32) { ALL.lock().unwrap().push(n); }\nextern \"C\" fn theirs() { add(100); } #[used] #[unsafe(link_section = \".CRT$XCU\")] static THEIRS: extern \"C\" fn() = theirs;\n";
    let own = "pub static SEEN: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);\nextern \"C\" fn early() { SEEN.fetch_add(1, std::sync::atomic::Ordering::SeqCst); } #[used] #[unsafe(link_section = \".CRT$XCU\")] static EARLY: extern \"C\" fn() = early;\npub fn value() -> u32 { SEEN.load(std::sync::atomic::Ordering::SeqCst) }\n";
    let main = r##"unsafe extern "C" { fn puts(t: *const u8) -> i32; fn atexit(f: extern "C" fn()) -> i32; fn abort() -> !; }
extern "C" fn last() { unsafe { puts(b"last\0".as_ptr()); } }
extern "C" fn one() { dep::add(own::value()); dep::add(1); unsafe { puts(b"early\0".as_ptr()); atexit(last); } println!("{:?}", std::panic::catch_unwind(|| std::panic::resume_unwind(Box::new(3u8))).unwrap_err().downcast::<u8>()); }
extern "C" fn two() { dep::add(2); match std::env::var("WRONG").as_deref() { Ok("abort") => unsafe { abort() }, Ok("panic") => panic!("at the start"), Ok("exit") => std::process::exit(6), _ => {} } }
#[used] #[unsafe(link_section = ".CRT$XCU")] static BOTH: [extern "C" fn(); 2] = [one, two];
fn main() { println!("X {:?} {} {:?}", dep::ALL.lock().unwrap(), own::value(), std::env::args().skip(1).collect::<Vec<_>>()); }
"##;
    ravust_os::no_error_boxes();
    for linker in ["link", "rust-lld"] {
        let p = Place::new(&format!("static-start-{linker}"), dep, main);
        inside(&p);
        for at in ["first", "second"] {
            p.write(&format!("{at}/own/src/lib.rs"), own);
            if linker == "rust-lld" { let c = fs::read_to_string(p.root.join(at).join(".cargo/config.toml")).unwrap(); p.write(&format!("{at}/.cargo/config.toml"), &c.replace("rustflags =", "linker = \"rust-lld\"\nrustflags =")); }
        }
        p.both("first", &["run"], "first");
        let made = p.quiet();
        p.change("first/src/main.rs", "\"X ", "\"Y ");
        let (said, log) = p.both("first", &["run"], "edited");
        assert!(said.contains("1, 2, 100] 1 []") && said.contains("last") && p.is_split("first", "app.exe"), "{linker}: {said}\n{made}{log}");
        for wrong in ["", "abort", "panic", "exit"] {
            let say = |tool: &str| { let o = ended(Command::new(p.root.join("first").join(tool).join("debug/app.exe")).args(["a", "b c"]).env("WRONG", wrong).env("RUST_BACKTRACE", "0")); (o.0, o.1, o.2.lines().map(|l| l.split(" (").next().unwrap().to_owned()).collect::<Vec<_>>()) };
            assert_eq!(say("with"), say("without"), "{linker} {wrong}");
        }
    }
    for at in [".CRT$XPU", ".CRT$XTU", ".CRT$XLB", ".CRT$XCV"] {
        let p = Place::new(&format!("static-other-{}", &at[5..]), "pub fn one() -> u32 { 1 }\n", &format!("extern \"C\" fn other() {{}} #[used] #[unsafe(link_section = \"{at}\")] static OTHER: extern \"C\" fn() = other;\nfn main() {{ println!(\"{{}}\", dep::one()); }}\n"));
        inside(&p);
        stays_ordinary(&p, &format!("the project has {at}"));
    }
}

/// A package asks Windows for something that only the newer version of a library has, and the program's manifest names that version (every program made with Tauri).
#[test]
fn a_manifest_says_which_library() {
    let dep = r##"#[link(name = "comctl32", kind = "raw-dylib")] unsafe extern "system" { fn TaskDialogIndirect(a: *const u8, b: *mut i32, c: *mut i32, d: *mut i32) -> i32; }
#[link(name = "kernel32")] unsafe extern "system" { fn FindResourceW(m: usize, n: usize, t: usize) -> usize; fn GetModuleHandleW(n: *const u16) -> usize; } unsafe extern "C" { static __ImageBase: u8; }
pub fn both() -> (bool, bool) { unsafe { (FindResourceW(GetModuleHandleW(std::ptr::null()), 1, 24) != 0, FindResourceW(&raw const __ImageBase as usize, 1, 24) != 0) } }
pub fn ask() -> i32 { unsafe { TaskDialogIndirect(std::ptr::null(), std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null_mut()) } }
"##;
    let build = r##"fn main() {
    let text = br#"<assembly xmlns="urn:schemas-microsoft-com:asm.v1" manifestVersion="1.0"><dependency><dependentAssembly><assemblyIdentity type="win32" name="Microsoft.Windows.Common-Controls" version="6.0.0.0" processorArchitecture="*" publicKeyToken="6595b64144ccf1df" language="*"/></dependentAssembly></dependency></assembly>"#;
    let entry = |kind: u16, name: u16, data: &[u8]| { let mut d = Vec::new(); for w in [data.len() as u32, 32] { d.extend(w.to_le_bytes()); } for h in [0xffff, kind, 0xffff, name] { d.extend(h.to_le_bytes()); } d.extend([0; 16]); d.extend(data); while d.len() % 4 != 0 { d.push(0); } d };
    let file = std::path::Path::new(&std::env::var("OUT_DIR").unwrap()).join("resource.lib");
    std::fs::write(&file, [entry(0, 0, b""), entry(24, 1, text)].concat()).unwrap();
    println!("cargo::rustc-link-arg-bins={}", file.display());
}
"##;
    // A file of compiled resources can be given as a library or as what it is.
    for kind in ["lib", "res"] {
        let build = &build.replace("resource.lib", &format!("resource.{kind}"));
        let p = Place::new(&format!("manifest-{kind}"), dep, "fn main() { println!(\"{:x} {} {} {}\", dep::ask(), own::value(), dep::both().0, dep::both().1); }\n");
        p.write("first/build.rs", build);
        p.both("first", &["run"], "first");
        let made = p.quiet();
        p.change("first/src/main.rs", "println!(\"", "println!(\"now ");
        let (said, log) = p.both("first", &["run"], "edited");
        assert!(said.contains("now ") && p.is_split("first", "app.exe"), "{said}{made}{log}");
        // The program has them itself, and so does the image, where a package looks for what is in its own file.
        assert!(said.contains(" 1 true true"), "{kind}: {said}");
    }
}

/// On another drive the image is copied, and Windows gives a copy its whole length before the content. Who is stopped in between leaves a file of the right size with only the beginning in it, and it must not stay.
#[test]
fn a_copy_of_the_image_that_was_stopped() {
    let p = Place::new("half-copy", "pub static ONE: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(1); #[inline(never)] pub fn one() -> u32 { ONE.load(std::sync::atomic::Ordering::SeqCst) }\n", "fn main() { println!(\"X {}\", dep::one()); }\n");
    p.both("first", &["run"], "first");
    p.quiet();
    p.change("first/src/main.rs", "\"X ", "\"Y ");
    p.both("first", &["run"], "in two parts");
    let mut count = 0;
    for f in fs::read_dir(p.root.join("first/with/debug")).unwrap().map(|e| e.unwrap().path()) {
        let n = f.file_name().unwrap().to_string_lossy().into_owned();
        if !n.starts_with("packages-") || !n.ends_with(".dll") { continue; }
        let mut d = fs::read(&f).unwrap();
        // What the packages' variables begin with is missing. With less than that Windows would not take the file, and the program would find the one in the store.
        let head = d.windows(8).position(|w| w == b".data\0\0\0").unwrap();
        let rest = u32::from_le_bytes(d[head + 20..head + 24].try_into().unwrap()) as usize;
        d[rest..].fill(0);
        // The one in the store is the same file.
        fs::remove_file(&f).unwrap();
        fs::write(&f, d).unwrap();
        count += 1;
    }
    assert!(count > 0);
    p.change("first/src/main.rs", "\"Y ", "\"Z ");
    assert!(p.both("first", &["run"], "edited").0.contains("Z 1") && p.is_split("first", "app.exe"));
}

/// A package with something for the start in two objects. The project asks for a method in the last of them. That name is the first one in the library, and the order at the start does not hang on it.
#[test]
fn a_package_starts_two_things() {
    let one = |n: &str, more: &str| format!("pub mod {n} {{ extern \"C\" fn run() {{ super::ALL.lock().unwrap().push(\"{n}\"); }} #[used] #[unsafe(link_section = \".CRT$XCU\")] static START_{n}: extern \"C\" fn() = run; {more} pub fn large(mut x: u32) -> u32 {{ {} x }} }}\n", "x = x.wrapping_mul(3) ^ 1; ".repeat(1500));
    // Large ones, or the compiler puts them into one object.
    let first = "pub struct Kind; impl Kind { #[inline(never)] pub fn five(&self) -> u32 { 5 } }";
    let dep = format!("#![allow(non_upper_case_globals)]\nuse std::sync::Mutex; pub static ALL: Mutex<Vec<&str>> = Mutex::new(Vec::new());\n{}{}{}{}", one("m1", ""), one("m2", ""), one("m3", ""), one("m4", first));
    is_in_two_parts(&Place::new("two-starts", &dep, "fn main() { println!(\"{:?} {}\", dep::ALL.lock().unwrap(), dep::m4::Kind.five()); }\n"), "[\"m1\", \"m2\", \"m3\", \"m4\"] 5");
}

/// What a crate has for the start: it writes down that it was called, and what is to be called at the end.
fn starter(journal: &str, name: &str) -> String {
    format!("mod start_{name} {{ unsafe extern \"C\" {{ fn atexit(f: extern \"C\" fn()) -> i32; fn puts(t: *const std::ffi::c_char) -> i32; }}\nextern \"C\" fn end() {{ unsafe {{ puts(c\"end of {name}\".as_ptr()); }} }} extern \"C\" fn run() {{ {journal}ALL.lock().unwrap().push(\"{name}\"); unsafe {{ atexit(end); }} }}\n#[used] #[unsafe(link_section = \".CRT$XCU\")] static NOW: extern \"C\" fn() = run; pub fn large(mut x: u32) -> u32 {{ {} x }} }}\n", "x = x.wrapping_mul(3) ^ 1; ".repeat(1500))
}

/// Packages and crates of the project that are called before the program begins and after it, in the order of a program in one piece: the libraries of the project stand between those of the packages there.
/// Edits add and take away such functions.
#[test]
fn starts_and_ends_in_their_order() {
    for crt in [false, true] {
        let dep = format!("use std::sync::Mutex; pub static ALL: Mutex<Vec<&str>> = Mutex::new(Vec::new());\n{}{}", starter("crate::", "dep_one"), starter("crate::", "dep_two"));
        let main = "#![allow(dead_code, unused_imports)]\nuse {alpha as _, last as _, own as _, zeta as _};\nunsafe extern \"C\" { fn atexit(f: extern \"C\" fn()) -> i32; fn puts(t: *const std::ffi::c_char) -> i32; }\nextern \"C\" fn end() { unsafe { puts(c\"end of main\".as_ptr()); } }\nfn main() { unsafe { atexit(end); } println!(\"X {:?}\", dep::ALL.lock().unwrap()); }\n";
        let p = Place::new(&format!("order-{crt}"), &dep, main);
        if crt { inside(&p); }
        let toml = |n: &str, more: &str| format!("[package]\nname = \"{n}\"\nversion = \"0.1.0\"\nedition = \"2024\"\n[dependencies]\ndep = \"0.1.0\"\n{more}");
        for (n, more) in [("alpha", ""), ("zeta", "")] {
            p.write(&format!("packages/{n}/Cargo.toml"), &toml(n, more));
            p.write(&format!("packages/{n}/.cargo-checksum.json"), "{\"files\":{}}");
            p.write(&format!("packages/{n}/src/lib.rs"), &format!("#![allow(dead_code)]\n{}{}", starter("dep::", &format!("{n}_one")), starter("dep::", &format!("{n}_two"))));
        }
        // `own` stands above a package, `last` beside all of them.
        p.write("first/own/Cargo.toml", &toml("own", "zeta = \"0.1.0\"\n"));
        p.write("first/own/src/lib.rs", &format!("#![allow(dead_code)]\nuse zeta as _;\n{}{}", starter("dep::", "own_one"), starter("dep::", "own_two")));
        p.write("first/last/Cargo.toml", &toml("last", ""));
        p.write("first/last/src/lib.rs", &format!("#![allow(dead_code)]\npub fn text() -> u32 {{ 1 }}\n{}", starter("dep::", "last_one")));
        p.change("first/Cargo.toml", "start = \"0.1.0\"", "start = \"0.1.0\"\nalpha = \"0.1.0\"\nzeta = \"0.1.0\"\nlast = { path = \"last\" }");
        p.change("first/Cargo.toml", "[\"own\"]", "[\"own\", \"last\"]");
        p.both("first", &["run"], "first");
        let made = p.quiet();
        let last = |more: &str| format!("#![allow(dead_code)]\npub fn text() -> u32 {{ 2 }}\n{more}");
        let edits = [("text", "first/src/main.rs", main.replace("\"X ", "\"Y "), 9), ("one of the project's less", "first/last/src/lib.rs", last(""), 8), ("two more", "first/last/src/lib.rs", last(&format!("{}{}", starter("dep::", "z_last"), starter("dep::", "a_last"))), 10),
            ("one in the program itself", "first/src/main.rs", main.to_owned() + &starter("dep::", "main_one"), 11), ("one more there", "first/src/main.rs", main.to_owned() + &starter("dep::", "main_one") + &starter("dep::", "a_main"), 12),
            ("two less", "first/own/src/lib.rs", "use zeta as _;\n".to_owned(), 10), ("as at the beginning", "first/src/main.rs", main.to_owned(), 8)];
        for (what, file, text, count) in edits {
            p.write(file, &text);
            let (said, log) = p.both("first", &["run"], &format!("{what}, {crt}"));
            assert_eq!(said.matches("end of").count(), count + 1, "{what}, {crt}: {said}");
            assert!(said.contains("alpha_two") && p.is_split("first", "app.exe"), "{what}, {crt}: {said}{made}{log}");
        }
    }
}

/// C has no list of what starts, so the linker comes to such an object when another one asks for something in it. Nobody knows when that is without all of them.
#[test]
fn c_that_starts_in_two_objects() {
    let dep = "unsafe extern \"C\" { fn first_one() -> i32; } pub fn all() -> i32 { unsafe { first_one() } }\n";
    let p = Place::new("c-starts", dep, "fn main() { println!(\"{}\", dep::all()); }\n");
    let at = p.root.join("packages/dep");
    let run = |tool: &str, args: &[&str]| { let o = find_msvc_tools::find("x86_64-pc-windows-msvc", tool).expect("Microsoft's tools").current_dir(&at).args(args).output().unwrap(); assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stdout)); };
    let piece = |n: u32| format!("static void run{n}(void) {{ all = all * 10 + {n}; }}\n#pragma section(\".CRT$XCU\", read)\n__declspec(allocate(\".CRT$XCU\")) void (*start{n})(void) = run{n};\n");
    p.write("packages/dep/a.c", &format!("int all; int second_one(void); int first_one(void) {{ return second_one(); }}\n{}", piece(1)));
    p.write("packages/dep/b.c", &format!("extern int all; int second_one(void) {{ return all; }}\n{}", piece(2)));
    for n in ["a.c", "b.c"] { run("cl.exe", &["/nologo", "/c", "/Zl", n]); }
    run("lib.exe", &["/nologo", "/OUT:starting.lib", "a.obj", "b.obj"]);
    p.write("packages/dep/build.rs", "fn main() { println!(\"cargo::rustc-link-search=native={}\", std::env::var(\"CARGO_MANIFEST_DIR\").unwrap()); println!(\"cargo::rustc-link-lib=static=starting\"); }\n");
    stays_ordinary(&p, "it is not known when");
}

/// The values of the first thread go after what was registered for the end, in both parts, whether `main` returns or somebody ends the program.
#[test]
fn values_of_the_first_thread_go_last() {
    let dep = "unsafe extern \"C\" { fn atexit(f: extern \"C\" fn()) -> i32; fn exit(n: i32) -> !; } pub fn leave() -> ! { unsafe { exit(4) } } #[link(name = \"kernel32\")] unsafe extern \"system\" { fn GetStdHandle(n: u32) -> usize; fn WriteFile(f: usize, t: *const u8, n: u32, m: *mut u32, o: usize) -> i32; }\n// Neither Rust nor C may keep it back so late.\npub fn say(t: &str) { let (t, mut n) = (format!(\"{t}\\n\"), 0); unsafe { WriteFile(GetStdHandle(-11i32 as u32), t.as_ptr(), t.len() as u32, &mut n, 0); } }\npub struct Loud(pub &'static str); impl Drop for Loud { fn drop(&mut self) { say(self.0); } }\nthread_local! { pub static THEIRS: Loud = const { Loud(\"theirs\") }; }\nextern \"C\" fn end() { say(\"end of the package\"); } #[inline(never)] pub fn begin() { unsafe { atexit(end); } THEIRS.with(|_| ()); }\n";
    let mine = "unsafe extern \"C\" { fn atexit(f: extern \"C\" fn()) -> i32; } extern \"C\" fn end() { dep::say(\"end of the project\"); } thread_local! { static MINE: dep::Loud = const { dep::Loud(\"mine\") }; }\n";
    for crt in [false, true] {
        // The second one has nothing of its own for the end.
        for (n, mine, own) in [("both", mine, "unsafe { atexit(end); } MINE.with(|_| ());"), ("package", "", "")] {
            let p = Place::new(&format!("goes-last-{n}-{crt}"), dep, &format!("{mine}fn main() {{ dep::begin(); {own} println!(\"X\"); match std::env::args().nth(1).as_deref() {{ Some(\"c\") => dep::leave(), Some(_) => std::process::exit(3), None => {{}} }} }}\n"));
            if crt { inside(&p); }
            p.both("first", &["run"], "first");
            let made = p.quiet();
            p.change("first/src/main.rs", "\"X\"", "\"Y\"");
            // Rust's `exit` does not call what C has registered.
            for (args, ends) in [(&["run"][..], true), (&["run", "--", "c"], true), (&["run", "--", "rust"], false)] {
                let (said, log) = p.both("first", args, &format!("{n}, {crt}, {args:?}"));
                assert!(said.contains("Y") && said.contains("end of the package") == ends && said.contains("theirs") && p.is_split("first", "app.exe"), "{n}, {crt}: {said}{made}{log}");
            }
        }
    }
}

/// `rust-lld` cannot patch, and with these packages no program can be made in two parts. The quiet work finds that out, so the first edit after it is linked as cargo does it and nobody reads the project's objects for it. When the
/// package is gone the program is made in two parts again.
#[test]
fn refused_before_the_first_edit() {
    let dep = "extern \"C\" fn last() {} #[used] #[unsafe(link_section = \".CRT$XPU\")] static LAST: extern \"C\" fn() = last; pub fn all() -> i32 { 12 }\n";
    let main = "fn main() { println!(\"X {} {}\", dep::all(), idle::idle()); }\n";
    let mut p = Place::new("refused-early", dep, main);
    p.small_too = false;
    let c = fs::read_to_string(p.root.join("first/.cargo/config.toml")).unwrap();
    p.write("first/.cargo/config.toml", &format!("{c}[target.x86_64-pc-windows-msvc]\nlinker = \"rust-lld\"\n"));
    // The notes say that a link takes long. Then two parts are worth it.
    let long = || for f in fs::read_dir(p.root.join("first/with/debug/.ravust")).unwrap().map(|e| e.unwrap().path().join("links.json")).filter(|f| f.parent().unwrap().file_name().unwrap().to_string_lossy().starts_with("app-") && f.is_file()) {
        let mut l: serde_json::Value = serde_json::from_slice(&fs::read(&f).unwrap()).unwrap();
        l["plain"] = 5000.into(); l["before"] = 5000.into();
        fs::write(&f, l.to_string()).unwrap();
    };
    let edited = |text: &str| {
        long();
        p.write("first/src/main.rs", text);
        let (times, log) = (p.root.join("times"), p.root.join("log"));
        for f in [&times, &log] { let _ = fs::remove_file(f); }
        let o = p.command("cargo", "first", true).env("RAVUST_TIMES", &times).args(["run", "--offline"]).output().unwrap();
        let without = p.run("first", &["run"], false);
        assert_eq!((o.status.code(), String::from_utf8_lossy(&o.stdout).into_owned()), (without.0, without.1), "{}", String::from_utf8_lossy(&o.stderr));
        (fs::read_to_string(times).unwrap_or_default(), fs::read_to_string(log).unwrap_or_default())
    };
    // Git tells that nobody changes the branch, so the notes rest at an edit.
    let (one, two) = ("1".repeat(40), "2".repeat(40));
    p.write("first/.git/logs/HEAD", &format!("{one} {two} A <a> 1 +0000\tcommit: one\n"));
    p.both("first", &["run"], "first");
    let (_, log) = edited(&main.replace("X ", "Y "));
    let made = p.quiet();
    for text in ["Z ", "V ", "W "] {
        let (times, log) = edited(&main.replace("X ", text));
        // The first one after the quiet work goes through this tool and straight on to the linker. After that rustc calls it itself.
        assert!(!times.contains("own part") && !times.contains("same"), "{text}: {made}{log}{times}");
        assert_eq!(times.contains("link handed on"), text == "Z ", "{text}: {made}{log}{times}");
        assert!(!p.is_split("first", "app.exe"));
    }
    // Not for good: `dep` goes.
    p.change("first/Cargo.toml", "dep = \"0.1.0\"\n", "");
    let main = "fn main() { println!(\"X {}\", idle::idle()); }\n";
    // Cargo gives it another folder now, and there it is not yet known how long a link takes.
    edited(main);
    edited(&main.replace("X ", "U "));
    let made = p.quiet() + &log;
    let (times, log) = edited(&main.replace("X ", "Y "));
    assert!(p.is_split("first", "app.exe"), "{made}{log}{times}");
}

/// A package with C++ that only a crate of the project uses. Two of its objects begin with the same name that nobody else sees. The package goes with the project, and the linker finds out which of the objects are in the program. An edit
/// begins and ends the use of each. In one piece `rust-lld` comes to them last. Microsoft's linker does not, so there the ordinary link stays.
#[test]
fn c_plus_plus_that_only_the_project_uses() {
    for (linker, crt) in [("rust-lld", false), ("rust-lld", true), ("link", false), ("link", true)] {
        let dep = format!("#![allow(dead_code)]\nuse std::sync::Mutex; pub static ALL: Mutex<Vec<String>> = Mutex::new(Vec::new()); #[unsafe(no_mangle)] pub extern \"C\" fn note_it(n: i32) {{ ALL.lock().unwrap().push(format!(\"C++ {{n}}\")); }}\n{}{}", starter("crate::", "dep_one"), starter("crate::", "dep_two")).replace("push(\"dep_one\")", "push(\"dep_one\".into())").replace("push(\"dep_two\")", "push(\"dep_two\".into())");
        let main = "#![allow(unused_imports)]\nuse {cpp as _, own as _};\nfn main() { println!(\"X {:?} {}\", dep::ALL.lock().unwrap(), 0); }\n";
        let p = Place::new(&format!("kept-out-{linker}-{crt}"), &dep, main);
        if crt { inside(&p); }
        if linker == "rust-lld" {
            let c = fs::read_to_string(p.root.join("first/.cargo/config.toml")).unwrap();
            p.write("first/.cargo/config.toml", &if crt { c.replace("rustflags =", "linker = \"rust-lld\"\nrustflags =") } else { format!("{c}[target.x86_64-pc-windows-msvc]\nlinker = \"rust-lld\"\n") });
        }
        let toml = |n: &str, more: &str| format!("[package]\nname = \"{n}\"\nversion = \"0.1.0\"\nedition = \"2024\"\n[dependencies]\ndep = \"0.1.0\"\n{more}");
        let at = p.root.join("packages/cpp");
        p.write("packages/cpp/Cargo.toml", &toml("cpp", ""));
        p.write("packages/cpp/.cargo-checksum.json", "{\"files\":{}}");
        // Who uses them has the call in its own object.
        p.write("packages/cpp/src/lib.rs", "use dep as _; unsafe extern \"C\" { fn value1() -> i32; fn value2() -> i32; } pub fn one<T>(_: T) -> i32 { unsafe { value1() } } pub fn two<T>(_: T) -> i32 { unsafe { value2() } }\n");
        let run = |tool: &str, args: &[&str]| { let o = find_msvc_tools::find("x86_64-pc-windows-msvc", tool).expect("Microsoft's tools").current_dir(&at).args(args).output().unwrap(); assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stdout)); };
        for n in [1, 2] {
            p.write(&format!("packages/cpp/c{n}.cpp"), &format!("extern \"C\" void note_it(int); extern \"C\" int puts(const char*); struct Kept{n} {{ int n; ~Kept{n}() {{ puts(\"gone {n}\"); }} }};\nstatic int make() {{ note_it({n}); return {n}; }}\nstatic int v0 = make();\nstatic Kept{n} kept;\nextern \"C\" int value{n}(void) {{ return v0 + kept.n; }}\n"));
            run("cl.exe", &["/nologo", "/c", "/Zl", &format!("c{n}.cpp")]);
        }
        run("lib.exe", &["/nologo", "/OUT:made.lib", "c1.obj", "c2.obj"]);
        p.write("packages/cpp/build.rs", "fn main() { println!(\"cargo::rustc-link-search=native={}\", std::env::var(\"CARGO_MANIFEST_DIR\").unwrap()); println!(\"cargo::rustc-link-lib=static=made\"); }\n");
        p.write("first/own/Cargo.toml", &toml("own", "cpp = \"0.1.0\"\n"));
        p.write("first/own/src/lib.rs", &format!("#![allow(dead_code)]\nuse cpp as _; pub mod a {{ unsafe extern \"C\" {{ fn value1() -> i32; }} pub fn far() -> i32 {{ unsafe {{ value1() }} }} }}\npub mod b {{ unsafe extern \"C\" {{ fn value2() -> i32; }} pub fn far() -> i32 {{ unsafe {{ value2() }} }} }}\n{}", starter("dep::", "own_one").replace("push(\"own_one\")", "push(\"own_one\".into())")));
        p.change("first/Cargo.toml", "start = \"0.1.0\"", "start = \"0.1.0\"\ncpp = \"0.1.0\"");
        p.both("first", &["run"], "first");
        let made = p.quiet();
        // The last one asks for the object itself, before anything else does.
        for (value, one, two) in [("0", false, false), ("own::a::far()", true, false), ("own::b::far() + own::a::far()", true, true), ("own::b::far()", false, true), ("1", false, false), ("cpp::one(2u8) + cpp::two(2u8)", true, true)] {
            p.write("first/src/main.rs", &main.replace("X ", "Y ").replace(", 0)", &format!(", {value})")));
            let (said, log) = p.both("first", &["run"], &format!("{linker} {crt} {value}"));
            assert_eq!((said.contains("C++ 1"), said.contains("gone 1"), said.contains("C++ 2"), said.contains("gone 2")), (one, one, two, two), "{linker} {crt} {value}: {said}");
            assert_eq!(p.is_split("first", "app.exe"), linker == "rust-lld", "{linker} {crt} {value}: {said}{made}{log}");
        }
    }
}

/// The only thing that starts is in a C++ library of the project. It runs when the program asks for something in its object, and only then.
#[test]
fn c_plus_plus_of_a_crate_of_the_project() {
    for (linker, crt) in [("link", false), ("link", true), ("rust-lld", false), ("rust-lld", true)] {
        let main = "#![allow(unused_imports)]\nuse own as _;\nfn main() { println!(\"X {} {}\", dep::one(), 0); }\n";
        let p = Place::new(&format!("own-cpp-{linker}-{crt}"), "pub fn one() -> u32 { 1 }\n", main);
        if crt { inside(&p); }
        if linker == "rust-lld" {
            let c = fs::read_to_string(p.root.join("first/.cargo/config.toml")).unwrap();
            p.write("first/.cargo/config.toml", &if crt { c.replace("rustflags =", "linker = \"rust-lld\"\nrustflags =") } else { format!("{c}[target.x86_64-pc-windows-msvc]\nlinker = \"rust-lld\"\n") });
        }
        // It has something for the start itself.
        p.change("first/Cargo.toml", "start = \"0.1.0\"\n", "");
        let at = p.root.join("first/own");
        p.write("first/own/made.cpp", "extern \"C\" int puts(const char*);\nstatic int make() { puts(\"made\"); return 7; }\nstatic int v0 = make();\nextern \"C\" int value(void) { return v0; }\n");
        let run = |tool: &str, args: &[&str]| { let o = find_msvc_tools::find("x86_64-pc-windows-msvc", tool).expect("Microsoft's tools").current_dir(&at).args(args).output().unwrap(); assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stdout)); };
        run("cl.exe", &["/nologo", "/c", "/Zl", "made.cpp"]);
        run("lib.exe", &["/nologo", "/OUT:made.lib", "made.obj"]);
        p.write("first/own/build.rs", "fn main() { println!(\"cargo::rustc-link-search=native={}\", std::env::var(\"CARGO_MANIFEST_DIR\").unwrap()); println!(\"cargo::rustc-link-lib=static=made\"); }\n");
        p.write("first/own/src/lib.rs", "pub mod a { unsafe extern \"C\" { fn value() -> i32; } pub fn far() -> i32 { unsafe { value() } } }\n");
        p.both("first", &["run"], "first");
        let made = p.quiet();
        for (value, is_in) in [("1", false), ("own::a::far()", true), ("2", false)] {
            p.write("first/src/main.rs", &main.replace(", 0)", &format!(", {value})")));
            let (said, log) = p.both("first", &["run"], &format!("{linker} {crt} {value}"));
            assert_eq!(said.contains("made"), is_in, "{linker} {crt} {value}: {said}");
            assert!(p.is_split("first", "app.exe"), "{linker} {crt} {value}: {made}{log}");
        }
    }
}

/// Several packages with C++ that starts something, asked for by crates of the project. `rust-lld` comes to them in the order in which the project's objects ask, and that is another one after an edit that only turns two lines
/// round. In two parts it is always the same one as in one piece.
#[test]
fn several_with_c_plus_plus_in_the_order_of_the_linker() {
    for crt in [false, true] {
        let dep = format!("#![allow(dead_code)]\nuse std::sync::Mutex; pub static ALL: Mutex<Vec<String>> = Mutex::new(Vec::new()); #[unsafe(no_mangle)] pub extern \"C\" fn note_it(n: i32) {{ ALL.lock().unwrap().push(format!(\"C++ {{n}}\")); }}\n{}{}", starter("crate::", "dep_one"), starter("crate::", "dep_two")).replace("push(\"dep_one\")", "push(\"dep_one\".into())").replace("push(\"dep_two\")", "push(\"dep_two\".into())");
        let main = "fn main() { println!(\"X {:?} {} {}\", dep::ALL.lock().unwrap(), last::far(), own::far()); }\n";
        let p = Place::new(&format!("several-cpp-{crt}"), &dep, main);
        if crt { inside(&p); }
        let c = fs::read_to_string(p.root.join("first/.cargo/config.toml")).unwrap();
        p.write("first/.cargo/config.toml", &if crt { c.replace("rustflags =", "linker = \"rust-lld\"\nrustflags =") } else { format!("{c}[target.x86_64-pc-windows-msvc]\nlinker = \"rust-lld\"\n") });
        let toml = |n: &str, more: &str| format!("[package]\nname = \"{n}\"\nversion = \"0.1.0\"\nedition = \"2024\"\n[dependencies]\ndep = \"0.1.0\"\n{more}");
        for n in 1..4 {
            let at = p.root.join(format!("packages/cpp{n}"));
            p.write(&format!("packages/cpp{n}/Cargo.toml"), &toml(&format!("cpp{n}"), ""));
            p.write(&format!("packages/cpp{n}/.cargo-checksum.json"), "{\"files\":{}}");
            p.write(&format!("packages/cpp{n}/src/lib.rs"), "use dep as _;\n");
            p.write(&format!("packages/cpp{n}/made.cpp"), &format!("extern \"C\" void note_it(int);\nstatic int make() {{ note_it({n}); return {n}; }}\nstatic int v0 = make();\nextern \"C\" int value{n}(void) {{ return v0; }}\n"));
            p.write(&format!("packages/cpp{n}/build.rs"), &format!("fn main() {{ println!(\"cargo::rustc-link-search=native={{}}\", std::env::var(\"CARGO_MANIFEST_DIR\").unwrap()); println!(\"cargo::rustc-link-lib=static=made{n}\"); }}\n"));
            let run = |tool: &str, args: &[&str]| { let o = find_msvc_tools::find("x86_64-pc-windows-msvc", tool).expect("Microsoft's tools").current_dir(&at).args(args).output().unwrap(); assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stdout)); };
            run("cl.exe", &["/nologo", "/c", "/Zl", "made.cpp"]);
            run("lib.exe", &["/nologo", &format!("/OUT:made{n}.lib"), "made.obj"]);
        }
        let uses = |list: &[u32], name: &str| format!("#![allow(dead_code)]\nuse {{cpp1 as _, cpp2 as _, cpp3 as _}}; unsafe extern \"C\" {{ {} }}\npub fn far() -> i32 {{ unsafe {{ {} 0 }} }}\n{}", (1..4).map(|n| format!("fn value{n}() -> i32; ")).collect::<String>(), list.iter().map(|n| format!("value{n}() + ")).collect::<String>(), starter("dep::", name).replace(&format!("push(\"{name}\")"), &format!("push(\"{name}\".into())")));
        let all = "cpp1 = \"0.1.0\"\ncpp2 = \"0.1.0\"\ncpp3 = \"0.1.0\"\n";
        for n in ["own", "last"] { p.write(&format!("first/{n}/Cargo.toml"), &toml(n, all)); }
        p.write("first/own/src/lib.rs", &uses(&[3, 1], "own_one"));
        p.write("first/last/src/lib.rs", &uses(&[2], "last_one"));
        p.change("first/Cargo.toml", "start = \"0.1.0\"", "start = \"0.1.0\"\nlast = { path = \"last\" }");
        p.change("first/Cargo.toml", "[\"own\"]", "[\"own\", \"last\"]");
        p.both("first", &["run"], "first");
        let made = p.quiet();
        let mut orders = std::collections::BTreeSet::new();
        for (file, name, list) in [("own", "own_one", &[1, 3][..]), ("own", "own_one", &[3, 1]), ("last", "last_one", &[3, 2, 1]), ("last", "last_one", &[1]), ("own", "own_one", &[2, 3, 1])] {
            p.write(&format!("first/{file}/src/lib.rs"), &uses(list, name));
            let (said, log) = p.both("first", &["run"], &format!("{crt} {file} {list:?}"));
            assert!(p.is_split("first", "app.exe"), "{crt} {file} {list:?}: {said}{made}{log}");
            orders.insert(said.split('[').nth(1).unwrap().split(']').next().unwrap().to_owned());
        }
        println!("{orders:?}");
        assert!(orders.len() > 1, "an edit of cargo's own program turns them round: {orders:?}");
    }
}

/// Two packages of C++ with the same header. One is in the image, the other one has something for the start and goes with the project. What the compiler writes into each object for an exception of the standard library is there in both parts,
/// and one catches what the other one throws. A variable in an inline function has one value in a program, so with one the ordinary link stays.
#[test]
fn the_same_c_plus_plus_in_both_parts() {
    let printf = "#include <cstdarg>\nstatic int say_it(const char* f, ...) { va_list a; va_start(a, f); int n = _vfprintf_l(stdout, f, nullptr, a); va_end(a); fflush(stdout); return n; }\nstatic int say() { return say_it(\"%s %d\\n\", \"by printf\", 5); }";
    for (what, crt, header, text, split) in [("throws", false, "", "0", true), ("throws", true, "", "0", true), ("prints", false, printf, "say()", true), ("prints", true, printf, "say()", false),
        ("counts", false, "inline int count() { static int n = 0; return ++n; }", "count()", false), ("counts", true, "inline int count() { static int n = 0; return ++n; }", "count()", false), ("inline", false, "inline int n = 3;", "++n", false),
        // Two ways to tell types apart by an address, and any other function of a person.
        ("id", false, "inline const char id = 7; extern \"C\" const void* seen(const void*);", "seen(&id) == &id", false), ("template", false, "template<class T> int type_id() { return sizeof(T); } extern \"C\" const void* seen(const void*);", "seen((const void*)&type_id<char>) == (const void*)&type_id<char>", false),
        ("function", true, "inline int twice(int n) { return 2 * n; }", "twice(4)", false), ("category", false, "#include <system_error>\nextern \"C\" const void* seen(const void*);", "seen(&std::generic_category()) == &std::generic_category()", false),
        ("special", false, "#include <system_error>\nstruct Mine {}; template<> struct std::is_error_code_enum<Mine> { inline static const char id = 7; }; extern \"C\" const void* seen(const void*);", "seen(&std::is_error_code_enum<Mine>::id) == &std::is_error_code_enum<Mine>::id", false),
        ("std", false, "#include <vector>\nstruct Mine { int n; };", "(int)std::vector<Mine>(5).size()", true)] {
        let main = "fn main() { let mut all = vec![own::far(1), images::caught(own::thrower()), images::caught(images::thrower()), own::caught(images::thrower())]; all.extend([images::more(), own::more(), images::more()]); println!(\"X {all:?} {}\", dep::one()); }\n";
        let p = Place::new(&format!("both-cpp-{what}-{crt}"), &format!("pub fn one() -> u32 {{ 1 }}\nstatic FIRST: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);\n/// The first one that anybody has shown.\n#[unsafe(no_mangle)] pub extern \"C\" fn seen(p: usize) -> usize {{ let _ = FIRST.compare_exchange(0, p, std::sync::atomic::Ordering::SeqCst, std::sync::atomic::Ordering::SeqCst); FIRST.load(std::sync::atomic::Ordering::SeqCst) }}\n#[allow(dead_code)] pub static ALL: std::sync::Mutex<Vec<&str>> = std::sync::Mutex::new(Vec::new());\n{}", starter("crate::", "dep_one")), main);
        if crt { inside(&p); }
        let c = fs::read_to_string(p.root.join("first/.cargo/config.toml")).unwrap();
        p.write("first/.cargo/config.toml", &if crt { c.replace("rustflags =", "linker = \"rust-lld\"\nrustflags =") } else { format!("{c}[target.x86_64-pc-windows-msvc]\nlinker = \"rust-lld\"\n") });
        let toml = |n: &str, more: &str| format!("[package]\nname = \"{n}\"\nversion = \"0.1.0\"\nedition = \"2024\"\n[dependencies]\n{more}");
        for (n, more) in [("images", ""), ("starts", "static int make() { int* p = new int[7]; p[6] = 7; int n = p[6]; delete[] p; return n; }\nstatic int v0 = make();\n")] {
            let at = p.root.join(format!("packages/{n}"));
            p.write(&format!("packages/{n}/Cargo.toml"), &toml(n, ""));
            p.write(&format!("packages/{n}/.cargo-checksum.json"), "{\"files\":{}}");
            p.write(&format!("packages/{n}/src/lib.rs"), &format!("#![allow(clippy::all)]\npub type F = extern \"C-unwind\" fn() -> i32; unsafe extern \"C-unwind\" {{ fn {n}_throws() -> i32; }} unsafe extern \"C\" {{ fn {n}_catches(f: F) -> i32; fn {n}_more() -> i32; fn {n}_value() -> i32; }}\nextern \"C-unwind\" fn it() -> i32 {{ unsafe {{ {n}_throws() }} }}\npub fn thrower() -> F {{ it }} pub fn caught(f: F) -> i32 {{ unsafe {{ {n}_catches(f) }} }} pub fn more() -> i32 {{ unsafe {{ {n}_more() }} }} pub fn value() -> i32 {{ unsafe {{ {n}_value() }} }}\n"));
            p.write(&format!("packages/{n}/made.cpp"), &format!("#include <new>\n#include <cstdio>\n{header}\n{more}int own_value = {}{};\nextern \"C\" int {n}_throws(void) {{ throw std::bad_array_new_length(); }}\nextern \"C\" int {n}_catches(int (*f)(void)) {{ try {{ return f(); }} catch (const std::bad_alloc& e) {{ return e.what()[0]; }} catch (...) {{ return -1; }} }}\nextern \"C\" int {n}_more(void) {{ return {text}; }}\nextern \"C\" int {n}_value(void) {{ return own_value; }}\n", n.len(), if more.is_empty() { "" } else { " + v0" }).replace("own_value", &format!("{n}_own")));
            p.write(&format!("packages/{n}/build.rs"), &format!("fn main() {{ println!(\"cargo::rustc-link-search=native={{}}\", std::env::var(\"CARGO_MANIFEST_DIR\").unwrap()); println!(\"cargo::rustc-link-lib=static=made_{n}\"); }}\n"));
            let run = |tool: &str, args: &[&str]| { let o = find_msvc_tools::find("x86_64-pc-windows-msvc", tool).expect("Microsoft's tools").current_dir(&at).args(args).output().unwrap(); assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stdout)); };
            run("cl.exe", &["/nologo", "/c", if crt { "/MT" } else { "/MD" }, "/EHs", "/std:c++17", "made.cpp"]);
            run("lib.exe", &["/nologo", &format!("/OUT:made_{n}.lib"), "made.obj"]);
        }
        p.write("first/own/Cargo.toml", &toml("own", "starts = \"0.1.0\"\n"));
        p.write("first/own/src/lib.rs", "pub fn far(n: i32) -> i32 { starts::value() + n } pub fn thrower() -> starts::F { starts::thrower() } pub fn caught(f: starts::F) -> i32 { starts::caught(f) } pub fn more() -> i32 { starts::more() }\n");
        p.change("first/Cargo.toml", "start = \"0.1.0\"", "start = \"0.1.0\"\nimages = \"0.1.0\"");
        p.both("first", &["run"], "first");
        let made = p.quiet();
        p.change("first/src/main.rs", "\"X ", "\"Y ");
        let (said, log) = p.both("first", &["run"], &format!("{what} {crt}"));
        assert!(said.contains("Y [14, 98, 98, 98,") && p.is_split("first", "app.exe") == split, "{what} {crt}: {said}{made}{log}");
    }
}

/// A file of the image was cut off, lost its content in a power cut, or is another one. No program is made with it, neither beside the ones that have a good copy nor in a new folder, and it is made again.
#[test]
fn a_damaged_image_is_not_used() {
    let p = Place::new("damaged", DEP, "fn main() { println!(\"X0 {} {}\", dep::one(2), own::value()); }\n");
    p.both("first", &["run"], "first");
    p.quiet();
    let mut n = 0;
    let mut edit = || { p.change("first/src/main.rs", &format!("X{n} "), &format!("X{} ", n + 1)); p.write("second/src/main.rs", &fs::read_to_string(p.root.join("first/src/main.rs")).unwrap()); n += 1; };
    let zeros = |d: &[u8]| { let mut d = d.to_vec(); let n = d.len(); d[n / 3..].fill(0); d };
    let other = |d: &[u8]| { let mut d = d.to_vec(); let n = d.len(); for k in 1..9 { d[n * k / 9] ^= 0x5a; } d };
    let half = |d: &[u8]| d[..d.len() / 2].to_vec();
    let kinds: [(&str, &str, Option<&dyn Fn(&[u8]) -> Vec<u8>>, bool); 9] = [("no image", ".dll", None, false), ("half an image", ".dll", Some(&half), false), ("zeros in the image", ".dll", Some(&zeros), false), ("other bytes in the image", ".dll", Some(&other), false), ("zeros in the same file", ".dll", Some(&zeros), true),
        ("half a seal", "good", Some(&half), false), ("other bytes in the seal", "good", Some(&other), false), ("other addresses", "names", Some(&other), false), ("another list", "of-others", Some(&zeros), false)];
    for (what, file, harm, same) in kinds {
        edit();
        let (_, log) = p.both("first", &["run"], what);
        assert!(p.is_split("first", "app.exe"), "before it, {what}: {log}");
        let mut harmed = 0;
        for f in fs::read_dir(p.root.join("store/once")).unwrap().flat_map(|e| fs::read_dir(e.unwrap().path()).unwrap()).map(|e| e.unwrap().path()) {
            let name = f.file_name().unwrap().to_string_lossy().into_owned();
            if !name.starts_with(file) && !name.ends_with(file) { continue; }
            harmed += 1;
            let (d, time) = (fs::read(&f).unwrap(), fs::metadata(&f).unwrap().modified().unwrap());
            // The one beside a program is the same file.
            if !same { fs::remove_file(&f).unwrap(); }
            let Some(harm) = harm else { continue };
            fs::write(&f, harm(&d)).unwrap();
            fs::File::options().write(true).open(&f).unwrap().set_modified(time).unwrap();
        }
        assert!(harmed > 0, "{what}");
        // Where it lies already, and in a folder where it does not.
        for at in ["first", "second"] {
            if at == "first" { edit(); } else { let _ = fs::remove_dir_all(p.root.join("second/with")); }
            let (_, log) = p.both(at, &["run"], &format!("{what}, {at}"));
            if at == "first" && !file.ends_with("dll") { assert!(log.contains("is damaged"), "{what}: {log}"); }
        }
        edit();
        p.both("first", &["run"], what);
        let made = p.quiet();
        edit();
        let (_, log) = p.both("first", &["run"], &format!("made again, {what}"));
        assert!(p.is_split("first", "app.exe") && made.contains(": made"), "{what}: {made}{log}");
    }
}

/// More than a thousand functions of packages that run at the start, each counted, with both linkers. Then the image's list is full again, as if Windows had lost that it was emptied: each would run twice.
#[test]
fn a_thousand_starts_run_once() {
    const COUNT: usize = 1100;
    for lld in [false, true] {
        let one = |n: usize| format!("extern \"C\" fn f{n}() {{ N[{n}].fetch_add(1, SeqCst); }} #[used] #[unsafe(link_section = \".CRT$XCU\")] static S{n}: extern \"C\" fn() = f{n};\n");
        let dep = format!("use std::sync::atomic::{{AtomicU32, Ordering::SeqCst}}; pub static N: [AtomicU32; {COUNT}] = [const {{ AtomicU32::new(0) }}; {COUNT}];\npub fn all() -> (usize, u32) {{ (N.iter().filter(|n| n.load(SeqCst) == 1).count(), N.iter().map(|n| n.load(SeqCst)).sum()) }}\n{}", (0..COUNT).map(one).collect::<String>());
        let p = Place::new(&format!("thousand-{lld}"), &dep, "fn main() { println!(\"X {:?}\", dep::all()); }\n");
        if lld { let c = fs::read_to_string(p.root.join("first/.cargo/config.toml")).unwrap(); p.write("first/.cargo/config.toml", &format!("{c}[target.x86_64-pc-windows-msvc]\nlinker = \"rust-lld\"\n")); }
        p.both("first", &["run"], "first");
        let made = p.quiet();
        p.change("first/src/main.rs", "\"X ", "\"Y ");
        let (said, log) = p.both("first", &["run"], "in two parts");
        assert!(said.contains("Y (1100, 1100)") && p.is_split("first", "app.exe"), "{lld}: {said}{made}{log}");
        let mut full = 0;
        for image in fs::read_dir(p.root.join("store/once")).unwrap().map(|e| e.unwrap().path()) {
            for f in fs::read_dir(&image).into_iter().flatten().map(|e| e.unwrap().path()).filter(|f| f.extension().is_some_and(|e| e == "dll")) {
                let end = f.file_stem().unwrap().to_string_lossy()["packages-0123456789abcdef".len()..].to_owned();
                let list: Vec<u8> = fs::read_to_string(image.join(format!("woken{end}"))).unwrap().lines().flat_map(|l| l.rsplit_once('\t').unwrap().1.split(' ').map(|a| u64::from_str_radix(a, 16).unwrap().to_le_bytes()).collect::<Vec<_>>()).flatten().collect();
                assert_eq!(list.len(), 8 * COUNT);
                let (mut d, time) = (fs::read(&f).unwrap(), fs::metadata(&f).unwrap().modified().unwrap());
                let mut empty = 0;
                let at = (0..d.len() / 8).find(|i| { empty = if d[8 * i..8 * i + 8] == [0; 8] { empty + 1 } else { 0 }; empty == COUNT }).unwrap();
                let from = 8 * (at + 1 - COUNT);
                d[from..from + list.len()].copy_from_slice(&list);
                // The one beside the program is the same file, and stays so.
                fs::write(&f, d).unwrap();
                fs::File::options().write(true).open(&f).unwrap().set_modified(time).unwrap();
                full += 1;
            }
        }
        assert!(full > 0);
        p.change("first/src/main.rs", "\"Y ", "\"Z ");
        assert!(p.both("first", &["run"], "with a full list").0.contains("Z (1100, 1100)"));
        // The next one is asked for and made. New texts, or the program of before would come back without a link.
        p.change("first/src/main.rs", "\"Z ", "\"V ");
        p.both("first", &["run"], "asks again");
        let made = p.quiet();
        p.change("first/src/main.rs", "\"V ", "\"W ");
        assert!(p.both("first", &["run"], "made again").0.contains("W (1100, 1100)") && p.is_split("first", "app.exe"), "{lld}: {made}");
    }
}

/// An inline function of C++ in a package and in a library that the program's own build script names: its address is the same one everywhere.
#[test]
fn c_plus_plus_that_the_program_links_itself() {
    let p = Place::new("own-library", "pub fn one() -> u32 { 1 }\n", "unsafe extern \"C\" { fn m_go() -> i32; }\nfn main() { println!(\"X {} {}\", unsafe { m_go() }, near::far()); }\n");
    inside(&p);
    p.write("packages/near/Cargo.toml", "[package]\nname = \"near\"\nversion = \"0.1.0\"\nedition = \"2024\"\n");
    p.write("packages/near/.cargo-checksum.json", "{\"files\":{}}");
    p.write("packages/near/src/lib.rs", "unsafe extern \"C\" { fn d_fn() -> *const u8; }\npub fn far() -> bool { unsafe { !d_fn().is_null() } }\n");
    let near = "inline int near_(int n) { return n * 3 + 1; }\n";
    p.write("packages/near/made.cpp", &format!("{near}extern \"C\" void* d_fn(void) {{ return (void*)&near_; }}\n"));
    p.write("first/made.cpp", &format!("{near}extern \"C\" void* d_fn(void);\nextern \"C\" int m_go(void) {{ return d_fn() == (void*)&near_; }}\n"));
    for (at, n) in [("packages/near", "made_near"), ("first", "made_own")] {
        p.write(&format!("{at}/build.rs"), &format!("fn main() {{ println!(\"cargo::rustc-link-search=native={{}}\", std::env::var(\"CARGO_MANIFEST_DIR\").unwrap()); println!(\"cargo::rustc-link-lib=static={n}\"); }}\n"));
        let run = |tool: &str, args: &[&str]| { let o = find_msvc_tools::find("x86_64-pc-windows-msvc", tool).expect("Microsoft's tools").current_dir(p.root.join(at)).args(args).output().unwrap(); assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stdout)); };
        run("cl.exe", &["/nologo", "/c", "/MT", "made.cpp"]);
        run("lib.exe", &["/nologo", &format!("/OUT:{n}.lib"), "made.obj"]);
    }
    p.change("first/Cargo.toml", "start = \"0.1.0\"", "start = \"0.1.0\"\nnear = \"0.1.0\"");
    p.both("first", &["run"], "first");
    p.quiet();
    p.change("first/src/main.rs", "\"X ", "\"Y ");
    assert!(p.both("first", &["run"], "in two parts").0.contains("Y 1 true"));
}

/// A library of C++ from these files, which the crate in that folder brings with it.
fn brings_c_plus_plus(p: &Place, at: &str, files: &[(&str, &str)]) {
    let run = |tool: &str, args: &[String]| { let o = find_msvc_tools::find("x86_64-pc-windows-msvc", tool).expect("Microsoft's tools").current_dir(p.root.join(at)).args(args).output().unwrap(); assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stdout)); };
    let mut lib = vec!["/nologo".to_owned(), "/OUT:made.lib".to_owned()];
    for (name, text) in files { p.write(&format!("{at}/{name}.cpp"), text); run("cl.exe", &["/nologo", "/c", "/Zl", "/std:c++17", "/Zc:threadSafeInit-", &format!("{name}.cpp")].map(str::to_owned)); lib.push(format!("{name}.obj")); }
    run("lib.exe", &lib);
    p.write(&format!("{at}/build.rs"), "fn main() { println!(\"cargo::rustc-link-search=native={}\", std::env::var(\"CARGO_MANIFEST_DIR\").unwrap()); println!(\"cargo::rustc-link-lib=static=made\"); }\n");
}
/// `rust-lld` makes the ordinary program.
fn by_rust_lld(p: &Place, crt: bool) {
    let c = fs::read_to_string(p.root.join("first/.cargo/config.toml")).unwrap();
    p.write("first/.cargo/config.toml", &if crt { c.replace("rustflags =", "linker = \"rust-lld\"\nrustflags =") } else { format!("{c}[target.x86_64-pc-windows-msvc]\nlinker = \"rust-lld\"\n") });
}
/// What starts something in C++, and prints that.
const MADE: &str = "extern \"C\" int puts(const char*);\nstatic int make() { puts(\"made\"); return 7; }\nstatic int v0 = make();\nextern \"C\" int value(void) { return v0; }\n";
/// Only `a` asks for it.
const TWO_OBJECTS: &str = "pub mod a { unsafe extern \"C\" { fn value() -> i32; } #[inline(never)] pub fn far() -> i32 { unsafe { value() } } }\npub mod b { #[inline(never)] pub fn plain() -> i32 { 8 } }\n";

/// The image has what any object of the project's libraries asks for. One of these objects that the program does not take is no reason to run what a package has for the start. Whether it is taken changes with an edit.
#[test]
fn what_only_an_object_beside_the_program_asks_for_does_not_run() {
    for (linker, crt) in [("link", false), ("link", true), ("rust-lld", false), ("rust-lld", true)] {
        let main = "fn main() { println!(\"X {} {}\", dep::one(), 0); }\n";
        let p = Place::new(&format!("beside-{linker}-{crt}"), "pub fn one() -> u32 { 1 }\nunsafe extern \"C\" { safe fn value() -> i32; }\n#[inline(always)] pub fn through() -> i32 { value() }\n", main);
        if crt { inside(&p); }
        if linker == "rust-lld" { by_rust_lld(&p, crt); }
        // It has something for the start itself.
        p.change("first/Cargo.toml", "start = \"0.1.0\"\n", "");
        brings_c_plus_plus(&p, "packages/dep", &[("made", MADE)]);
        p.write("first/own/src/lib.rs", TWO_OBJECTS);
        let of = |value: &str| main.replace(", 0)", &format!(", {value})"));
        p.write("first/src/main.rs", &of("own::b::plain()"));
        p.both("first", &["run"], "first");
        let made = p.quiet();
        for (value, is_in) in [("own::b::plain() + 1", false), ("own::a::far()", true), ("own::b::plain() + 2", false), ("dep::through()", true)] {
            p.write("first/src/main.rs", &of(value));
            let (said, log) = p.both("first", &["run"], &format!("{linker} {crt} {value}"));
            assert_eq!(said.contains("made"), is_in, "{linker} {crt} {value}: {said}");
            assert!(!is_in || p.is_split("first", "app.exe"), "{linker} {crt} {value}: {made}{log}");
        }
    }
}

/// After an edit the program needs an object of a package that is not in the image. It comes out of its library into the project's part, and must not bring a variable a second time that the image has.
#[test]
fn a_piece_of_a_package_that_the_image_lacks() {
    let common = "inline int& counter() { static int n = 0; return n; }\ninline int plain = 1000;\ntemplate<class T> struct Kept { static int s; }; template<class T> int Kept<T>::s = 100;\n";
    let files = [("one", format!("{common}extern \"C\" int one(void) {{ return ++counter() + ++plain + ++Kept<int>::s; }}\n")), ("counts", format!("{common}extern \"C\" int one(void); extern \"C\" int counts(void) {{ return one() + ++counter(); }}\n")), ("writes", format!("{common}extern \"C\" int one(void); extern \"C\" int writes(void) {{ return one() + ++plain; }}\n")), ("keeps", format!("{common}extern \"C\" int one(void); extern \"C\" int keeps(void) {{ return one() + ++Kept<int>::s; }}\n")), ("alone", "extern \"C\" int one(void); extern \"C\" int alone(void) { return one() + 3; }\n".to_owned())];
    let files: Vec<(&str, &str)> = files.iter().map(|(n, t)| (*n, t.as_str())).collect();
    let dep = "unsafe extern \"C\" { safe fn one() -> i32; }\n#[inline(never)] pub fn first() -> i32 { one() }\n";
    for (linker, crt) in [("link", false), ("rust-lld", true)] {
        let main = "fn main() { println!(\"X {} {} {}\", dep::first(), 0, dep::first()); }\n";
        let p = Place::new(&format!("lacks-{linker}-{crt}"), dep, main);
        if crt { inside(&p); }
        if linker == "rust-lld" { by_rust_lld(&p, crt); }
        brings_c_plus_plus(&p, "packages/dep", &files);
        p.both("first", &["run"], "first");
        let made = p.quiet();
        for (name, is_split) in [("alone", true), ("counts", false), ("writes", false), ("keeps", false), ("alone", true)] {
            p.write("first/src/main.rs", &format!("unsafe extern \"C\" {{ safe fn {name}() -> i32; }}\n{}", main.replace(", 0,", &format!(", {name}(),"))));
            let (_, log) = p.both("first", &["run"], &format!("{linker} {crt} {name}"));
            assert_eq!(p.is_split("first", "app.exe"), is_split, "{linker} {crt} {name}: {made}{log}");
        }
    }
}

/// Microsoft's linker patches its program of the last time and leaves every object of a library in it. What such an object has for the start would run although nobody asks for it any more.
#[test]
fn what_nobody_asks_for_any_more_does_not_run() {
    for crt in [false, true] {
        // For `raw-dylib` rustc writes a library into a new folder at each link.
        let main = "use start as _;\n#[link(name = \"kernel32\", kind = \"raw-dylib\")] unsafe extern \"system\" { safe fn GetTickCount() -> u32; }\nfn main() { println!(\"X {} {} {}\", dep::one(), 0, GetTickCount() > 0); }\n";
        // `start` runs something, too, so the order is not known and there are no two parts.
        let p = Place::new(&format!("nobody-any-more-{crt}"), "pub fn one() -> u32 { 1 }\nunsafe extern \"C\" { safe fn value() -> i32; }\n#[inline(always)] pub fn through() -> i32 { value() }\n", main);
        if crt { inside(&p); }
        let c = fs::read_to_string(p.root.join("first/.cargo/config.toml")).unwrap();
        p.write("first/.cargo/config.toml", &format!("{c}\n[env]\nRAVUST_INPLACE = \"now\"\n"));
        brings_c_plus_plus(&p, "packages/dep", &[("made", MADE)]);
        p.write("first/own/src/lib.rs", TWO_OBJECTS);
        let of = |value: &str| main.replace(", 0,", &format!(", {value},"));
        p.write("first/src/main.rs", &of("own::a::far()"));
        p.both("first", &["run"], "first");
        // Only a program that can be patched has this section.
        let is_patched = || fs::read(p.root.join("first/with/debug/app.exe")).unwrap().windows(6).any(|w| w == b".00cfg");
        let begun = || fs::read_dir(p.root.join("first/with/debug/.ravust")).unwrap().find_map(|d| fs::read_to_string(d.unwrap().path().join("inplace/begun")).ok());
        let mut before: Option<(bool, String)> = None;
        for (value, is_in) in [("own::a::far() + 1", true), ("own::a::far() + 2", true), ("own::a::far() + own::b::plain()", true), ("own::b::plain()", false), ("own::b::plain() + 1", false), ("own::a::far() + 3", true)] {
            p.quiet();
            p.write("first/src/main.rs", &of(value));
            let (said, log) = p.both("first", &["run"], &format!("{crt} {value}"));
            assert_eq!(said.matches("made").count(), usize::from(is_in), "{crt} {value}: {said}");
            assert!(is_patched(), "{crt} {value}: {log}");
            // It begins from nothing when that object comes or goes, and only then.
            let now = (is_in, begun().unwrap());
            if let Some(b) = &before { assert_eq!(b.1 == now.1, b.0 == is_in, "{crt} {value}"); }
            before = Some(now);
        }
    }
}
