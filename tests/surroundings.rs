//! Folders and files as other people have them.
#![allow(clippy::unwrap_used, clippy::panic, clippy::expect_used)]
#![cfg(windows)]
mod place;

use place::Place;
use std::fs;
use std::path::Path;
use std::time::{Duration, SystemTime};

const QUIET: (&str, &str) = ("RAVUST_COLD_PACK", "0");

fn old(path: &Path) { use std::os::windows::fs::OpenOptionsExt; fs::File::options().write(true).custom_flags(0x0200_0000).open(path).unwrap().set_modified(SystemTime::now() - Duration::from_secs(90 * 86400)).unwrap(); }

/// The store is put into a folder where somebody has files of his own, with the names of folders that the store uses too.
#[test]
fn files_of_others_in_the_folder_of_the_store() {
    let p = Place::new("others");
    let mine = ["make/notes.txt", "make/project/main.c", "entry/holiday/picture.jpg", "entry/list.txt", "index/book.txt", "index/ab/word.txt", "never/ever.txt", "later/unit/plan.txt", "later/plan.txt", "projects/mine.txt", "thawed/fish.txt", "settings/mine.json", "mine.txt"];
    for f in mine { p.write(&format!("store/{f}"), "mine"); }
    for f in mine { let f = p.store().join(f); old(&f); old(f.parent().unwrap()); }
    assert_eq!(p.build("first", &[QUIET]).0, "from the package");
    assert_eq!(p.ravust(&["clean"]).0, 0);
    assert!(p.command(env!("CARGO_BIN_EXE_ravust"), "first").arg("tidy-store").arg(p.store()).status().unwrap().success());
    assert_eq!(p.ravust(&["clean", "--older", "1h"]).0, 0);
    assert_eq!(p.ravust(&["clean", "--all"]).0, 0);
    // The user's own settings lie elsewhere for this command.
    let o = p.command(env!("CARGO_BIN_EXE_ravust"), "first").arg("uninstall").env("CARGO_HOME", p.root.join("home")).output().unwrap();
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    let gone: Vec<_> = mine.into_iter().filter(|f| !p.store().join(f).is_file()).collect();
    assert!(gone.is_empty(), "deleted: {gone:?}");
}

/// Where a crate's library lies stands in a small file. A damaged one must not name something else.
#[test]
fn a_damaged_note_deletes_nothing_elsewhere() {
    let p = Place::new("elsewhere");
    let run = |ok: bool| { let o = p.command("cargo", "first").args(["build", "--offline"]).env_remove("CARGO_INCREMENTAL").output().unwrap(); assert_eq!(o.status.success(), ok, "{}", String::from_utf8_lossy(&o.stderr)); };
    p.write("first/src/lib.rs", "pub fn a() {}");
    run(true);
    p.write("mine.txt", "mine");
    let root = p.root.join("first/target/debug/.ravust");
    for d in fs::read_dir(&root).unwrap().map(|e| e.unwrap().path()).filter(|d| d.is_dir()) { fs::write(d.join("out"), p.root.join("mine.txt").to_str().unwrap()).unwrap(); }
    // rustc cannot find `app`, and the tool takes that as a sign that its own libraries do not fit.
    p.write("first/src/lib.rs", "extern crate app; pub fn a() {}");
    run(false);
    assert!(p.root.join("mine.txt").is_file(), "a note led out of the target folder");
}

/// A build script copies a file that may not be written to, as from a package or from a version control system that locks files.
#[test]
fn read_only_files() {
    let p = Place::new("read-only");
    p.write("packages/dep/data.txt", "5");
    p.write("packages/dep/build.rs", "fn main() { let to = std::path::Path::new(&std::env::var(\"OUT_DIR\").unwrap()).join(\"data.txt\"); std::fs::copy(\"data.txt\", &to).unwrap(); println!(\"cargo::rerun-if-changed=build.rs\"); }\n");
    p.write("packages/dep/src/lib.rs", "pub fn text() -> &'static str { include_str!(concat!(env!(\"OUT_DIR\"), \"/data.txt\")) }\n");
    for f in ["packages/dep/data.txt", "packages/dep/src/lib.rs", "first/src/main.rs", "first/Cargo.toml"] { let f = p.root.join(f); let mut r = fs::metadata(&f).unwrap().permissions(); r.set_readonly(true); fs::set_permissions(f, r).unwrap(); }
    let (said, log) = p.build("first", &[QUIET]);
    assert_eq!(said, "5", "{log}");
    let (said, log) = p.build("second", &[QUIET]);
    assert!(said == "5" && log.contains("dep script: taken"), "{log}");
    fs::remove_dir_all(p.root.join("first/target")).unwrap();
    assert_eq!(p.ravust(&["clean", "--all"]).0, 0);
    assert!(p.left().is_empty(), "{:?}", p.left());
}

/// A place that is not whole means another folder for every crate, some of them in cargo's own.
#[test]
fn a_store_without_a_whole_name() {
    let p = Place::new("relative");
    let o = p.command("cargo", "first").args(["build", "--offline"]).env("RAVUST_COLD_DIR", "kept").env("LOCALAPPDATA", p.root.join("user")).output().unwrap();
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    let strewn: Vec<_> = ["first/kept", "packages/dep/kept"].into_iter().filter(|d| p.root.join(d).exists()).collect();
    assert!(strewn.is_empty(), "{strewn:?}");
}

/// Two checkouts below folders with these names, the store in a third one, edits, and the program must be the right one.
#[test]
fn names_of_folders() {
    let long = "a".repeat(95);
    for (i, name) in ["with a space", "Türkçe İğne şĞıçö", "🦀 crab & co (1)", "100% #1 'x' [y] {z} @a", &long].into_iter().enumerate() {
        let p = Place::new(&format!("names-{i}"));
        let (one, two) = (format!("{name}/one"), format!("{name}/two"));
        for app in [&one, &two] {
            p.write(&format!("{app}/Cargo.toml"), &format!("[package]\nname = \"app\"\nversion = \"1.0.0\"\nedition = \"2024\"\n[dependencies]\ndep = {{ path = \"{}packages/dep\" }}\nown = {{ path = \"own\" }}\n[workspace]\n", "../".repeat(app.split('/').count())));
            p.write(&format!("{app}/own/Cargo.toml"), "[package]\nname = \"own\"\nversion = \"1.0.0\"\nedition = \"2024\"\n");
            p.write(&format!("{app}/own/src/lib.rs"), "pub fn place() -> &'static str { env!(\"CARGO_MANIFEST_DIR\") }\n");
            p.write(&format!("{app}/src/main.rs"), "#[path = \"şey.rs\"] mod other;\nfn main() { println!(\"{} {} {}\", dep::text(), other::n(), own::place()); }");
            p.write(&format!("{app}/src/şey.rs"), "pub fn n() -> u32 { 1 }\n");
        }
        p.write("packages/dep/build.rs", "fn main() { std::fs::write(std::path::Path::new(&std::env::var(\"OUT_DIR\").unwrap()).join(\"made.rs\"), \"pub const MADE: u32 = 5;\").unwrap(); }\n");
        p.write("packages/dep/src/lib.rs", "include!(concat!(env!(\"OUT_DIR\"), \"/made.rs\"));\npub fn text() -> u32 { MADE }\n");
        let store = p.root.join(name).join("store");
        let run = |app: &str, edited: &str| {
            let _ = fs::remove_file(p.root.join("log"));
            let o = p.command("cargo", app).args(["run", "--offline"]).env("CARGO_INCREMENTAL", edited).env("RAVUST_COLD_DIR", &store).output().unwrap();
            assert!(o.status.success(), "{app}\n{}", String::from_utf8_lossy(&o.stderr));
            (String::from_utf8_lossy(&o.stdout).trim().to_owned(), fs::read_to_string(p.root.join("log")).unwrap_or_default())
        };
        let right = |app: &str, n: u32| format!("5 {n} {}", p.root.join(app).join("own").display().to_string().replace('/', "\\"));
        assert_eq!(run(&one, "0").0.replace('/', "\\"), right(&one, 1));
        let (said, log) = run(&two, "0");
        assert_eq!(said.replace('/', "\\"), right(&two, 1));
        assert!(["dep lib", "dep script"].iter().all(|u| log.contains(&format!("{u}: taken"))), "{name}\n{log}");
        assert_eq!(run(&two, "1").0.replace('/', "\\"), right(&two, 1));
        p.write(&format!("{two}/src/şey.rs"), "pub fn n() -> u32 { 2 }\n");
        assert_eq!(run(&two, "1").0.replace('/', "\\"), right(&two, 2));
        p.write(&format!("{two}/src/şey.rs"), "pub fn n() -> u32 { 1 }\n");
        assert_eq!(run(&two, "1").0.replace('/', "\\"), right(&two, 1));
    }
}

/// `why` speaks of the last build, whatever kind it was, and of every crate in it.
#[test]
fn why_after_every_kind_of_build() {
    let p = Place::new("why");
    p.write("first/own/Cargo.toml", "[package]\nname = \"own\"\nversion = \"1.0.0\"\nedition = \"2024\"\n");
    p.write("first/own/src/lib.rs", "pub fn own() {}\n");
    p.write("first/Cargo.toml", "[package]\nname = \"app\"\nversion = \"1.0.0\"\nedition = \"2024\"\n[dependencies]\ndep = { path = \"../packages/dep\" }\nown = { path = \"own\" }\n[workspace]\n");
    fs::rename(p.root.join("second"), p.root.join("aside")).unwrap();
    let build = |more: &[&str]| { let o = p.command("cargo", "first").arg("build").args(more).arg("--offline").env_remove("CARGO_INCREMENTAL").env(QUIET.0, QUIET.1).output().unwrap(); assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr)); };
    let why = || p.json(&["why", "--json"])["crates"].as_array().unwrap().iter().map(|c| ["name", "kind", "what"].map(|f| c[f].as_str().unwrap().to_owned()).join(" ")).collect::<Vec<_>>();
    let has = |all: &[String], start: &str| assert!(all.iter().any(|l| l.starts_with(start)), "no `{start}` in {all:?}");
    // Cargo compiles a package that lies in a folder like a crate of the project, one from a registry never so.
    build(&[]);
    let all = why();
    has(&all, "dep Lib compiled"); has(&all, "own Lib compiled"); has(&all, "app Linked compiled");
    build(&["--release"]);
    let all = why();
    has(&all, "dep Package compiled"); has(&all, "own Lib compiled"); has(&all, "app Linked compiled");
    assert_eq!(all.len(), 3, "{all:?}");
    fs::remove_dir_all(p.root.join("first/target")).unwrap();
    build(&[]);
    let all = why();
    has(&all, "own Lib taken"); has(&all, "app Linked linked from kept objects");
    build(&["--release"]);
    let all = why();
    has(&all, "dep Package taken"); has(&all, "own Lib taken"); has(&all, "app Linked linked from kept objects");
    let (code, text) = p.ravust(&["why"]);
    assert!(code == 0 && text.contains("1 package taken from the store"), "{text}");
}
