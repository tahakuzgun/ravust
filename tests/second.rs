//! A library that names the folder it was made in belongs to one checkout. What is above it does not have to.
#![allow(clippy::unwrap_used, clippy::panic, clippy::expect_used)]

mod place;

use place::Place;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

fn write(root: &Path, file: &str, text: &str) { let f = root.join(file); fs::create_dir_all(f.parent().unwrap()).unwrap(); fs::write(f, text).unwrap(); }

/// When the store gets what a first build has made.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Kept { InTheBuild, AfterIt, WhenAsked }
const WAYS: [Kept; 3] = [Kept::InTheBuild, Kept::AfterIt, Kept::WhenAsked];

/// The work after a build. It ends at once when somebody else does the same at this moment.
fn settle(top: &Path) {
    let store = top.join("store");
    let waits = || fs::read_dir(store.join("later/unit")).into_iter().flatten().any(|e| fs::read_to_string(e.unwrap().path()).is_ok_and(|t| t.contains("\"call\":{")));
    for _ in 0..600 {
        if !waits() { return; }
        assert!(Command::new(env!("CARGO_BIN_EXE_ravust")).arg("tidy-store").arg(&store).env("RAVUST_COLD_LOG", top.join("log")).env_remove("RAVUST_COLD_PACK").status().unwrap().success());
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    panic!("the work after the build never ends");
}

/// Builds and runs the program. Returns what it says, and the notes about the crates.
/// `RAVUST_ONCE=0`: on a full computer this link takes as long as that of a large program, and the work for those waits a minute for every other cargo.
fn build(top: &Path, at: &str, tool: bool, way: Kept) -> (String, String) {
    let (root, log) = (top.join(at), top.join("log"));
    let target = root.join(if tool { "with" } else { "without" });
    let _ = fs::remove_file(&log);
    let mut c = Command::new(env!("CARGO"));
    c.args(["build", "--offline"]).current_dir(&root).env("CARGO_TARGET_DIR", &target).env("RAVUST_COLD_LOG", &log).env("RAVUST_COLD_DIR", top.join("store")).env("RAVUST_COLD_PACK", if way == Kept::InTheBuild { "0" } else { "later" });
    c.env("RUSTC_WRAPPER", if tool { env!("CARGO_BIN_EXE_ravust") } else { "" }).env_remove("RUSTC_WORKSPACE_WRAPPER").env_remove("RUSTFLAGS").env_remove("CARGO_INCREMENTAL").env("RAVUST_ONCE", "0");
    let o = c.output().unwrap();
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    let said = Command::new(target.join("debug").join(format!("app{}", std::env::consts::EXE_SUFFIX))).output().unwrap();
    (String::from_utf8_lossy(&said.stdout).trim().to_owned(), fs::read_to_string(&log).unwrap_or_default())
}

/// `base` is used by `middle`, that by the program. Returns whether `middle` came from the store in the second checkout.
fn try_one(name: &str, base: &str, middle: &str, way: Kept, level: u8) -> bool {
    let name = &format!("{name}-{way:?}-{level}");
    let top: PathBuf = Path::new(env!("CARGO_TARGET_TMPDIR")).join("second").join(name);
    let _ = fs::remove_dir_all(&top);
    fs::create_dir_all(top.join("store")).unwrap();
    // Names of another length, so that a number made of the name differs, too.
    for at in ["a", "a-longer-name"] {
        let root = top.join(at);
        write(&root, "Cargo.toml", &format!("[workspace]\nresolver = \"3\"\nmembers = [\"base\", \"middle\", \"app\"]\n[profile.dev]\nopt-level = {level}\n"));
        for (n, on, file, text) in [("base", "", "lib", base), ("middle", "base = { path = \"../base\" }", "lib", middle), ("app", "middle = { path = \"../middle\" }", "main", "fn main() { println!(\"{}\", middle::show()); }\n")] {
            write(&root, &format!("{n}/Cargo.toml"), &format!("[package]\nname = \"{n}\"\nversion = \"0.1.0\"\nedition = \"2024\"\n[dependencies]\n{on}\n"));
            write(&root, &format!("{n}/src/{file}.rs"), text);
        }
    }
    build(&top, "a", true, way);
    if way == Kept::AfterIt { settle(&top); }
    let (said, log) = build(&top, "a-longer-name", true, way);
    let (right, _) = build(&top, "a-longer-name", false, way);
    assert_eq!(said, right, "{name}\n{log}");
    assert!(!log.contains("base lib: taken"), "{name}: it names the other folder\n{log}");
    // The same folder once more, from nothing.
    settle(&top);
    fs::remove_dir_all(top.join("a-longer-name/with")).unwrap();
    let (said, again) = build(&top, "a-longer-name", true, way);
    assert_eq!(said, right, "{name}\n{again}");
    assert!(again.contains("middle lib: taken"), "{name}\n{again}");
    println!("{name}\n{log}");
    log.contains("middle lib: taken")
}

const SHOW: &str = "pub fn show() -> String { base::place() }\n";

#[test]
#[cfg_attr(not(windows), ignore = "not switched on there yet")]
fn inside_of_a_function() {
    let long = "pub fn place() -> String { let d = std::path::Path::new(env!(\"CARGO_MANIFEST_DIR\")); let mut s = String::new(); for p in d.components() { s.push_str(&format!(\"{p:?} \")); } if s.is_empty() { s.push('-'); } s }\npub fn other() -> &'static str { env!(\"CARGO_PKG_VERSION\") }\n";
    for way in WAYS { assert!(try_one("body", long, SHOW, way, 0), "nobody above sees it, {way:?}"); }
    assert!(try_one("body", long, SHOW, Kept::AfterIt, 1), "with a little optimisation, as an engine wants it");
}

#[test]
#[cfg_attr(not(windows), ignore = "not switched on there yet")]
fn where_others_see_it() {
    let n = "pub fn show() -> String { const N: [u8; base::N] = [1; base::N]; format!(\"{}\", N.len()) }\n";
    for way in WAYS { for (name, base, middle) in [
        ("constant", "pub const N: usize = env!(\"CARGO_MANIFEST_DIR\").len();\n", n),
        ("hidden-constant", "const M: usize = env!(\"CARGO_MANIFEST_DIR\").len();\npub const N: usize = M + 1;\n", n),
        ("const-fn", "const fn m() -> usize { env!(\"CARGO_MANIFEST_DIR\").len() }\npub const N: usize = m();\n", n),
        ("macro", "macro_rules! m { () => { env!(\"CARGO_MANIFEST_DIR\").len() } }\npub const N: usize = m!();\n", n),
        ("other-name", "use std::env as asked;\npub const N: usize = asked!(\"CARGO_MANIFEST_DIR\").len();\n", n),
        ("inline", "#[inline] pub fn place() -> String { env!(\"CARGO_MANIFEST_DIR\").len().to_string() }\n", SHOW),
        ("generic", "pub fn of<T: Default + std::fmt::Display>() -> String { format!(\"{}{}\", env!(\"CARGO_MANIFEST_DIR\").len(), T::default()) }\npub fn place() -> String { of::<u8>() }\n", "pub fn show() -> String { base::of::<u16>() }\n"),
        ("small", "pub fn n() -> usize { env!(\"CARGO_MANIFEST_DIR\").len() }\n", "pub fn show() -> String { base::n().to_string() }\n"),
    ] { 
        // Without optimisation nobody takes the code of a small function in.
        assert_eq!(try_one(name, base, middle, way, 0), name == "small", "{name}, {way:?}");
        if way == Kept::AfterIt { let taken = try_one(name, base, middle, way, 1); assert!(!taken || name == "small", "{name}, optimised"); }
    } }
}

/// Cargo compiles a package from a folder incrementally, also one that `RAVUST_COLD_PACKAGES` names.
#[test]
#[cfg_attr(not(windows), ignore = "not switched on there yet")]
fn a_package_in_a_folder_of_its_own() {
    let p = Place::new("incremental-package");
    p.build("first", &[("CARGO_INCREMENTAL", "1")]);
    let (said, log) = p.build("second", &[("CARGO_INCREMENTAL", "1")]);
    assert_eq!(said, "from the package");
    assert!(log.contains("dep lib: taken"), "{log}");
}

fn all(dir: &Path, out: &mut Vec<String>) {
    for p in fs::read_dir(dir).into_iter().flatten().map(|e| e.unwrap().path()) { if p.is_dir() { all(&p, out); } else { out.push(p.to_str().unwrap().replace('\\', "/")); } }
}

/// A large library of another folder takes seconds until its names are those of this one. The crates above need only the metadata, so they do not wait.
/// Two folders build at once. One of them writes a note into an entry of the store, under a name of its own until it is whole, while the other
/// takes that entry. The half note is nobody's result: it may be gone or held a moment later, and the build must not end with "Please build again".
#[test]
#[cfg(windows)]
fn a_note_that_is_written_at_this_moment() {
    use std::os::windows::fs::OpenOptionsExt;
    let top = Path::new(env!("CARGO_TARGET_TMPDIR")).join("second").join("half-note");
    let _ = fs::remove_dir_all(&top);
    fs::create_dir_all(top.join("store")).unwrap();
    for at in ["a", "second"] {
        let root = top.join(at);
        write(&root, "Cargo.toml", "[workspace]\nresolver = \"3\"\nmembers = [\"base\", \"app\"]\n");
        for (n, on, file, text) in [("base", "", "lib", "pub fn n() -> u32 { 41 }\npub fn of<T: Into<u32>>(t: T) -> u32 { t.into() + n() }\n"), ("app", "base = { path = \"../base\" }", "main", "fn main() { println!(\"{}\", base::of(1u8)); }\n")] {
            write(&root, &format!("{n}/Cargo.toml"), &format!("[package]\nname = \"{n}\"\nversion = \"0.1.0\"\nedition = \"2024\"\n[dependencies]\n{on}\n"));
            write(&root, &format!("{n}/src/{file}.rs"), text);
        }
    }
    build(&top, "a", true, Kept::InTheBuild);
    // The names that `state::write_atomic` gives them. Nobody else can open these files as long as the test holds them.
    let mut held = Vec::new();
    for e in fs::read_dir(top.join("store/entry")).unwrap().map(|e| e.unwrap().path()) {
        for n in ["facts.tmp4242", "symbols.tmp4242", "record.tmp4242"] { held.push(fs::OpenOptions::new().write(true).create_new(true).share_mode(0).open(e.join(n)).unwrap()); }
    }
    assert!(!held.is_empty());
    let (said, log) = build(&top, "second", true, Kept::InTheBuild);
    assert_eq!(said, "42");
    assert!(log.contains("base lib: taken"), "{log}");
    let mut files = Vec::new();
    all(&top.join("second").join("with"), &mut files);
    assert!(!files.iter().any(|f| f.contains(".tmp4242")), "{files:#?}");
}

#[test]
#[cfg_attr(not(windows), ignore = "not switched on there yet")]
fn a_crate_above_does_not_wait_for_the_library() {
    let top = Path::new(env!("CARGO_TARGET_TMPDIR")).join("second").join("early");
    let _ = fs::remove_dir_all(&top);
    fs::create_dir_all(top.join("store")).unwrap();
    for at in ["a", "second", "third", "fourth"] {
        let root = top.join(at);
        write(&root, "Cargo.toml", "[workspace]\nresolver = \"3\"\nmembers = [\"base\", \"middle\", \"app\"]\n");
        for (n, on, file, text) in [("base", "", "lib", "pub fn n() -> u32 { 41 }\npub fn of<T: Into<u32>>(t: T) -> u32 { t.into() + n() }\n"), ("middle", "base = { path = \"../base\" }", "lib", "pub fn show() -> String { format!(\"{}\", base::of(1u8)) }\n"), ("app", "middle = { path = \"../middle\" }", "main", "fn main() { println!(\"{}\", middle::show()); }\n")] {
            write(&root, &format!("{n}/Cargo.toml"), &format!("[package]\nname = \"{n}\"\nversion = \"0.1.0\"\nedition = \"2024\"\n[dependencies]\n{on}\n"));
            write(&root, &format!("{n}/src/{file}.rs"), text);
        }
    }
    build(&top, "a", true, Kept::InTheBuild);
    let run = |at: &str, cut: &str| {
        let _ = fs::remove_file(top.join("log"));
        let o = Command::new(env!("CARGO")).args(["build", "--offline"]).current_dir(top.join(at)).env("CARGO_TARGET_DIR", top.join(at).join("with")).env("RAVUST_COLD_LOG", top.join("log")).env("RAVUST_COLD_DIR", top.join("store")).env("RAVUST_COLD_PACK", "0")
            .env("RAVUST_TEST_CUT", cut).env("RUSTC_WRAPPER", env!("CARGO_BIN_EXE_ravust")).env_remove("RUSTC_WORKSPACE_WRAPPER").env_remove("RUSTFLAGS").env_remove("CARGO_INCREMENTAL").output().unwrap();
        (o.status.success(), String::from_utf8_lossy(&o.stderr).into_owned(), fs::read_to_string(top.join("log")).unwrap_or_default())
    };
    let ended_in_between = |at: &str| {
        let mut libraries = Vec::new();
        all(&top.join(at).join("with"), &mut libraries);
        assert!(libraries.iter().any(|f| f.ends_with(".rmeta")) && !libraries.iter().any(|f| f.contains("libbase") && f.ends_with(".rlib")), "{libraries:#?}");
        for f in libraries.iter().filter(|f| f.contains("libbase") && f.ends_with(".rmeta")) { fs::write(Path::new(f).with_extension("rlib"), b"!<arch>\nhalf").unwrap(); }
        let (good, said, log) = run(at, "");
        assert!(good && log.contains("base lib: taken"), "{said}\n{log}");
        assert_eq!(build(&top, at, true, Kept::InTheBuild).0, "42");
        assert_eq!(build(&top, at, false, Kept::InTheBuild).0, "42");
    };
    let (good, said, log) = run("second", "base/slow");
    assert!(good, "{said}");
    let at = |what: &str| log.find(what).unwrap_or_else(|| panic!("{what} is not there\n{log}"));
    assert!(at("middle lib: taken") < at("base lib: taken"), "{log}");
    assert_eq!(build(&top, "second", true, Kept::InTheBuild).0, "42");
    // The drive fails in between. Cargo has heard of the metadata once and must not hear of it again, and nothing half done may stay.
    let (good, said, log) = run("third", "base/announced");
    assert!(!good && said.contains("Please build again") && !said.contains("panicked"), "{said}\n{log}");
    ended_in_between("third");
    // The same when the process is ended by force. Beside it lies half a library with the time of now, as if somebody had written it in place.
    let (good, said, log) = run("fourth", "base/killed");
    assert!(!good && !said.contains("panicked"), "{said}\n{log}");
    ended_in_between("fourth");
}
