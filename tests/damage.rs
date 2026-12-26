//! Whatever has happened to the store: a build gives the right program, does not fail, and the next one finds the store in order.
#![allow(clippy::unwrap_used, clippy::panic, clippy::expect_used)]
#![cfg(windows)]
mod place;

use place::Place;
use std::fs;
use std::path::{Path, PathBuf};

/// A package with a macro, a build script and a large library, used by both projects.
fn with_all_kinds(name: &str) -> Place {
    let p = Place::new(name);
    p.write("packages/mac/Cargo.toml", "[package]\nname = \"mac\"\nversion = \"1.0.0\"\nedition = \"2024\"\n[lib]\nproc-macro = true\n[workspace]\n");
    p.write("packages/mac/src/lib.rs", "extern crate proc_macro;\n#[proc_macro] pub fn seven(_: proc_macro::TokenStream) -> proc_macro::TokenStream { \"7\".parse().unwrap() }\n");
    p.write("packages/dep/Cargo.toml", "[package]\nname = \"dep\"\nversion = \"1.0.0\"\nedition = \"2024\"\n[dependencies]\nmac = { path = \"../mac\" }\n[workspace]\n");
    p.write("packages/dep/build.rs", "fn main() { std::fs::write(std::path::Path::new(&std::env::var(\"OUT_DIR\").unwrap()).join(\"made.rs\"), \"pub const MADE: u32 = 5;\").unwrap(); println!(\"cargo::rustc-env=SAID=told\"); }\n");
    let many: String = (0..100).map(|i| format!("#[derive(Debug, Clone, PartialEq)] pub struct S{i} {{ pub a: u32, pub b: Option<String> }}\n")).collect();
    p.write("packages/dep/src/lib.rs", &format!("{many}include!(concat!(env!(\"OUT_DIR\"), \"/made.rs\"));\npub fn text() -> String {{ format!(\"{{}} {{MADE}} {{}}\", mac::seven!(), env!(\"SAID\")) }}\n"));
    p
}

const RIGHT: &str = "7 5 told";
const QUIET: (&str, &str) = ("RAVUST_COLD_PACK", "0");

fn files(dir: &Path, wanted: &dyn Fn(&str) -> bool) -> Vec<PathBuf> {
    let mut l = Vec::new();
    for e in fs::read_dir(dir).into_iter().flatten().map(|e| e.unwrap()) {
        if e.path().is_dir() { l.extend(files(&e.path(), wanted)); } else if wanted(&e.file_name().to_string_lossy()) { l.push(e.path()); }
    }
    l
}

/// Does `harm` to a store that is in order, builds the second project, and then a third time after everything was built anew.
fn survives(p: &Place, what: &str, heals: bool, harm: &dyn Fn(&Path)) {
    let _ = fs::remove_dir_all(p.store());
    let _ = fs::remove_file(p.store());
    for app in ["first", "second"] { let _ = fs::remove_dir_all(p.root.join(app).join("target")); }
    assert_eq!(p.build("first", &[QUIET]).0, RIGHT);
    harm(&p.store());
    let (said, log) = p.build("second", &[QUIET]);
    assert_eq!(said, RIGHT, "{what}\n{log}");
    // Neither the commands nor the work beside the build stumble over it.
    assert!(p.command(env!("CARGO_BIN_EXE_ravust"), "first").arg("tidy-store").arg(p.store()).status().unwrap().success(), "{what}");
    assert_eq!(p.ravust(&["status", "--json"]).0, 0, "{what}");
    // A macro that was linked again is another file, so what uses it may be made once more; then all is there.
    let mut log = String::new();
    for _ in 0..2 {
        let _ = fs::remove_dir_all(p.root.join("first/target"));
        let (said, now) = p.build("first", &[QUIET]);
        assert_eq!(said, RIGHT, "{what}\n{now}");
        log = now;
    }
    if heals { assert!(["dep lib", "mac proc-macro", "build_script_build bin", "dep script"].iter().all(|u| log.contains(&format!("{u}: taken"))), "{what}: not in order again\n{log}"); }
}

fn cut(files: &[PathBuf], to: impl Fn(u64) -> u64) {
    assert!(!files.is_empty());
    for f in files { let f = fs::File::options().write(true).open(f).unwrap(); let n = f.metadata().unwrap().len(); f.set_len(to(n)).unwrap(); }
}

#[test]
fn files_cut_off() {
    let p = with_all_kinds("cut");
    for end in [".rlib", ".rmeta", ".dll", ".exe", ".d", "made.rs"] {
        survives(&p, &format!("half of {end}"), true, &|s| cut(&files(&s.join("entry"), &|n| n.ends_with(end)), |n| n / 2));
    }
}

/// The power was cut: Windows had noted how long a file is, and its content had not reached the drive.
#[test]
fn files_that_end_in_zeros() {
    let p = with_all_kinds("zeros");
    for end in [".rlib", ".rmeta", ".dll", ".exe", ".d", "made.rs"] {
        survives(&p, &format!("no content in {end}"), true, &|s| for f in files(&s.join("entry"), &|n| n.ends_with(end)) {
            // The time stays too.
            let time = fs::metadata(&f).unwrap().modified().unwrap();
            let mut data = fs::read(&f).unwrap();
            let from = if data.len() > 9000 { data.len() / 2 } else { 0 };
            data[from..].fill(0);
            fs::write(&f, data).unwrap();
            fs::File::options().write(true).open(&f).unwrap().set_modified(time).unwrap();
        });
    }
}

/// A build script can write a file of any kind, also one that is meant to end in zeros.
#[test]
fn a_file_of_a_script_that_ends_in_zeros() {
    let p = Place::new("zeros-of-a-script");
    p.write("packages/dep/build.rs", "fn main() { let mut d = vec![7u8; 3000]; d.extend([0; 2000]); std::fs::write(std::path::Path::new(&std::env::var(\"OUT_DIR\").unwrap()).join(\"table.bin\"), d).unwrap(); }\n");
    p.write("packages/dep/src/lib.rs", "pub fn text() -> String { include_bytes!(concat!(env!(\"OUT_DIR\"), \"/table.bin\")).iter().map(|b| u32::from(*b)).sum::<u32>().to_string() }\n");
    let again = |app: &str| { let _ = fs::remove_dir_all(p.root.join(app).join("target")); p.build(app, &[QUIET]) };
    assert_eq!(again("first").0, "21000");
    let (said, log) = again("second");
    assert!(said == "21000" && log.contains("dep script: taken"), "{log}");
    for f in files(&p.store().join("entry"), &|n| n == "table.bin") { fs::write(f, vec![0; 5000]).unwrap(); }
    let (said, log) = again("second");
    assert!(said == "21000" && !log.contains("dep script: taken"), "{log}");
    assert!(again("first").1.contains("dep script: taken"), "in order again");
}

#[test]
fn notes_cut_off() {
    let p = with_all_kinds("notes");
    for name in ["contents", "shared", "stderr", "stdout", "how.json"] {
        // rustc and the script said nothing on stderr, so there is nothing to cut.
        if name != "stderr" { survives(&p, &format!("empty {name}"), true, &|s| cut(&files(&s.join("entry"), &|n| n == name), |_| 0)); }
        survives(&p, &format!("no {name}"), true, &|s| files(&s.join("entry"), &|n| n == name).iter().for_each(|f| fs::remove_file(f).unwrap()));
    }
}

#[test]
fn lists_cut_off() {
    let p = with_all_kinds("lists");
    survives(&p, "half a list", true, &|s| cut(&files(&s.join("index"), &|_| true), |n| n / 2));
    survives(&p, "empty lists", true, &|s| cut(&files(&s.join("index"), &|_| true), |_| 0));
}

#[test]
fn lists_of_another_version() {
    let p = with_all_kinds("versions");
    p.write("outside/mine.txt", "not of the store");
    for text in ["[{\"entry\":\"0123\"}]", "{\"version\":9}", "[{\"entry\":\"../../outside\",\"inputs\":{},\"env\":{}}]"] {
        survives(&p, text, true, &|s| files(&s.join("index"), &|_| true).iter().for_each(|f| fs::write(f, text).unwrap()));
    }
    assert!(p.root.join("outside/mine.txt").is_file(), "a list must not lead out of the store");
    survives(&p, "other notes", true, &|s| for n in ["packed.json", "limit", "tidied"] { fs::write(s.join(n), "\u{0}\u{0}\u{0}").unwrap(); });
}

#[test]
fn folders_that_cannot_be_written() {
    let p = with_all_kinds("folders");
    // A file in the place of a folder: everything that shall be written below fails, as on a drive that is full.
    for name in ["entry", "index", "make", "projects"] {
        survives(&p, &format!("{name} is a file"), false, &|s| { let _ = fs::remove_dir_all(s.join(name)); fs::write(s.join(name), "").unwrap(); });
    }
    survives(&p, "the store is a file", false, &|s| { fs::remove_dir_all(s).unwrap(); fs::write(s, "").unwrap(); });
    survives(&p, "empty entries", true, &|s| for e in fs::read_dir(s.join("entry")).unwrap().map(|e| e.unwrap().path()) { fs::remove_dir_all(&e).unwrap(); fs::create_dir(&e).unwrap(); });
    survives(&p, "busy is a folder", true, &|s| { fs::remove_file(s.join("busy")).unwrap(); fs::create_dir(s.join("busy")).unwrap(); });
}

#[test]
fn a_drive_that_is_nearly_full() {
    let p = with_all_kinds("full");
    let full = ("RAVUST_COLD_FREE_GB", "999999999");
    let (said, log) = p.build("first", &[QUIET, full]);
    assert!(said == RIGHT && p.left().is_empty() && files(&p.store().join("index"), &|_| true).is_empty(), "{log}{:?}", p.left());
    // What is there is used all the same.
    fs::remove_dir_all(p.root.join("first/target")).unwrap();
    p.build("first", &[QUIET]);
    let kept = p.left();
    let (said, log) = p.build("second", &[QUIET, full]);
    assert!(said == RIGHT && log.contains("dep lib: taken") && log.contains("dep script: taken") && p.left() == kept, "{log}");
}

/// The store lies on another drive than the project, and that one becomes full while the compiler writes. A compiler in front of the real
/// one plays this part: below the store's folder it writes half a file and stops.
#[test]
fn a_drive_that_fills_up_while_compiling() {
    let p = with_all_kinds("filling");
    let real = PathBuf::from(String::from_utf8(std::process::Command::new("rustc").args(["--print", "sysroot"]).output().unwrap().stdout).unwrap().trim());
    let bin = p.root.join("toolchain");
    fs::create_dir_all(&bin).unwrap();
    // The tool tells compilers apart by the main library beside them.
    for e in fs::read_dir(real.join("bin")).unwrap().map(|e| e.unwrap()).filter(|e| { let n = e.file_name().to_string_lossy().into_owned(); n.starts_with("rustc_driver") && n.ends_with(".dll") }) { fs::write(bin.join(e.file_name()), "").unwrap(); }
    p.write("fake.rs", &format!(r#"fn main() {{
        let a: Vec<String> = std::env::args().skip(1).collect();
        let out = a.iter().position(|x| x == "--out-dir").map(|i| a[i + 1].clone()).unwrap_or_default();
        if out.contains("make") {{ std::fs::write(std::path::Path::new(&out).join("libhalf.rlib"), "half").unwrap(); eprintln!("error: failed to write: There is not enough space on the disk. (os error 112)"); std::process::exit(1); }}
        std::process::exit(std::process::Command::new({:?}).args(&a).status().unwrap().code().unwrap());
    }}"#, real.join("bin/rustc.exe")));
    let fake = bin.join("rustc.exe");
    assert!(std::process::Command::new("rustc").arg(p.root.join("fake.rs")).arg("-o").arg(&fake).status().unwrap().success());
    let (said, log) = p.build("first", &[QUIET, ("RUSTC", fake.to_str().unwrap())]);
    assert_eq!(said, RIGHT, "{log}");
    assert!(files(&p.store(), &|n| n == "libhalf.rlib").is_empty() && !log.contains("dep lib"), "{log}");
}
