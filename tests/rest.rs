//! What costs more than it gives is left out (`docs/rest.md`), and the program is the one that cargo makes alone.
#![cfg(windows)]
#![allow(clippy::unwrap_used, clippy::panic)]

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

/// `small`: the tool may keep its hands off a program that is linked in no time. Most tests here are about links that programs of this size would not get.
struct Project { root: PathBuf, small: bool, /** Programs may be made in two parts. */ parts: bool }

const ALONE: &str = "[package]\nname = \"app\"\nversion = \"0.1.0\"\nedition = \"2024\"\n[workspace]\n";

impl Project {
    fn new(name: &str) -> Self {
        let p = Self { root: Path::new(env!("CARGO_TARGET_TMPDIR")).join(name), small: false, parts: false };
        let _ = fs::remove_dir_all(&p.root);
        p.write("Cargo.toml", ALONE);
        p
    }
    fn write(&self, file: &str, text: &str) {
        std::thread::sleep(std::time::Duration::from_millis(20));
        let f = self.root.join(file);
        fs::create_dir_all(f.parent().unwrap()).unwrap();
        fs::write(f, text).unwrap();
    }
    fn cargo(&self, target: &str, wrapper: &str) -> (bool, String) {
        let mut c = Command::new(env!("CARGO"));
        c.args(["build", "--offline"]).current_dir(&self.root).env("CARGO_TARGET_DIR", self.root.join(target)).env("RAVUST_HANDS_OFF", if self.small { "1" } else { "0" }).env("RUSTC_WRAPPER", wrapper).env("RAVUST_COLD_DIR", self.root.join("store")).env("RAVUST_LOG", self.root.join("log")).env("RAVUST_TIMES", self.root.join("times")).env("RAVUST_ONCE", "0").env("RAVUST_COLD_PACK", "0").env_remove("RUSTC_WORKSPACE_WRAPPER").env_remove("RUSTFLAGS");
        if self.parts { c.env_remove("RAVUST_ONCE"); }
        let o = c.output().unwrap();
        (o.status.success(), String::from_utf8_lossy(&o.stderr).into_owned())
    }
    /// What the process does that works when no build runs.
    fn quiet(&self) {
        let o = Command::new(env!("CARGO_BIN_EXE_ravust")).arg("tidy-store").arg(self.root.join("store")).env("RAVUST_COLD_DIR", self.root.join("store")).env("RAVUST_TEST_CARGO", "nobody.exe").output().unwrap();
        assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    }
    /// How the last links of the program were made: `true` for one that patched the program before.
    fn links(&self) -> Vec<bool> {
        let all = fs::read(self.root.join("times.link")).unwrap_or_default();
        let _ = fs::remove_file(self.root.join("times.link"));
        String::from_utf8_lossy(&all).lines().filter(|l| l.starts_with("== app-")).map(|l| l.contains(" in place ")).collect()
    }
    fn place(&self) -> PathBuf { fs::read_dir(self.root.join("with/debug/.ravust")).unwrap().map(|e| e.unwrap().path()).find(|d| d.file_name().unwrap().to_string_lossy().starts_with("app-")).unwrap().join("inplace") }
    /// What the program says, and what the tool did for it.
    fn build(&self) -> (String, String) {
        let one = |target: &str, wrapper: &str| {
            let _ = fs::remove_file(self.root.join("log"));
            let (good, said) = self.cargo(target, wrapper);
            assert!(good, "{said}");
            let o = Command::new(self.root.join(target).join("debug/app.exe")).output().unwrap();
            assert!(o.status.success(), "{target}: the program ended with {:?}", o.status);
            (String::from_utf8(o.stdout).unwrap(), fs::read_to_string(self.root.join("log")).unwrap_or_default().lines().filter(|l| l.starts_with("app ")).collect::<String>())
        };
        let (with, said) = one("with", env!("CARGO_BIN_EXE_ravust"));
        assert_eq!(with, one("without", "").0, "{said}");
        (with, said)
    }
}

fn main(n: u32) -> String { format!("fn own() -> u32 {{ {n} }}\nfn main() {{ println!(\"{{}}\", own()); }}\n") }

#[test]
fn a_program_alone_rests_and_wakes() {
    let p = Project { small: true, ..Project::new("rest-alone") };
    p.write(".git/HEAD", "no log here, so nobody knows of branches");
    p.write("src/main.rs", &main(1));
    let (_, said) = p.build();
    assert!(!said.contains("resting"), "the next folder needs the first build: {said}");
    for n in 2..5 {
        p.write("src/main.rs", &main(n));
        let (out, said) = p.build();
        assert_eq!(out.trim(), n.to_string());
        assert!(said.contains("resting"), "{said}");
    }
    p.write("src/main.rs", "fn main() { wrong }\n");
    assert!(!p.cargo("with", env!("CARGO_BIN_EXE_ravust")).0);
    // What was there before the first edit comes back without the compiler, and from now on the notes are kept again.
    p.write("src/main.rs", &main(1));
    let (_, said) = p.build();
    assert!(said.contains("back"), "{said}");
    p.write("src/main.rs", &main(6));
    let (_, said) = p.build();
    assert!(!said.contains("resting"), "{said}");
    p.write("src/main.rs", &main(1));
    let (_, said) = p.build();
    assert!(said.contains("back"), "{said}");
}

#[test]
fn a_program_that_gets_a_library_does_not_rest() {
    let p = Project::new("rest-library");
    for n in 1..4 { p.write("src/main.rs", &main(n)); p.build(); }
    p.write("low/Cargo.toml", "[package]\nname = \"low\"\nversion = \"0.1.0\"\nedition = \"2024\"\n");
    let low = |n: u32| format!("pub fn n() -> u32 {{ {n} }}\n#[inline(never)] pub fn all<T: std::fmt::Debug>(t: T) -> String {{ format!(\"{{t:?}}\") }}\npub fn uses() -> String {{ {} }}\n", if n < 3 { "all(vec![1u8])" } else { "String::new()" });
    p.write("low/src/lib.rs", &low(1));
    p.write("Cargo.toml", &ALONE.replace("[workspace]", "[dependencies]\nlow = { path = \"low\" }\n[workspace]"));
    p.write("src/main.rs", "fn main() { println!(\"{} {} {}\", low::n(), low::all(vec![1u8]), low::uses()); }\n");
    let (_, said) = p.build();
    assert!(!said.contains("resting"), "{said}");
    // The last edit takes away code that the program borrowed from the library.
    for n in 2..4 { p.write("low/src/lib.rs", &low(n)); let (_, said) = p.build(); assert!(!said.contains("resting"), "{said}"); }
    // Without the library again.
    p.write("Cargo.toml", ALONE);
    for n in 7..10 { p.write("src/main.rs", &main(n)); assert_eq!(p.build().0.trim(), n.to_string()); }
}

/// A line of the log that git writes.
fn moved(p: &Project, line: &str) {
    let log = p.root.join(".git/logs/HEAD");
    let before = fs::read_to_string(&log).unwrap_or_default();
    p.write(".git/logs/HEAD", &format!("{before}{line}\n"));
}

/// With git the notes rest at every edit, also after somebody came back, and are written after a change of branch.
#[test]
fn git_tells_when_the_notes_are_worth_it() {
    let p = Project { small: true, ..Project::new("rest-git") };
    moved(&p, "0 1 A <a> 1 +0000\tclone: from there");
    p.write("src/main.rs", &main(1));
    p.build();
    let build = |n: u32| { p.write("src/main.rs", &main(n)); let (out, said) = p.build(); assert_eq!(out.trim(), n.to_string()); said };
    for n in 2..4 { let said = build(n); assert!(said.contains("resting"), "{said}"); }
    moved(&p, "1 2 A <a> 1 +0000\tcommit: three");
    let said = build(4);
    assert!(said.contains("resting"), "a commit is no change of branch: {said}");
    let said = build(1);
    assert!(said.contains("back"), "{said}");
    let said = build(5);
    assert!(said.contains("resting"), "{said}");
    moved(&p, "2 3 A <a> 1 +0000\tcheckout: moving from main to other");
    let said = build(6);
    assert!(!said.contains("resting"), "{said}");
    moved(&p, "3 1 A <a> 1 +0000\tcheckout: moving from other to main");
    let said = build(1);
    assert!(said.contains("back"), "{said}");
    moved(&p, "1 3 A <a> 1 +0000\tcheckout: moving from main to other");
    let said = build(6);
    assert!(said.contains("back"), "{said}");
}

fn with_library(p: &Project) {
    moved(p, "0 1 A <a> 1 +0000\tclone: from there");
    p.write("low/Cargo.toml", "[package]\nname = \"low\"\nversion = \"0.1.0\"\nedition = \"2024\"\n");
    p.write("Cargo.toml", &ALONE.replace("[workspace]", "[dependencies]\nlow = { path = \"low\" }\n[workspace]"));
}
/// The last links of the program took so long.
fn took(p: &Project, ms: u32) {
    let file = p.place().with_file_name("links.json");
    // What the tool has noted about two parts stays.
    let mut l: serde_json::Value = fs::read(&file).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_else(|| serde_json::json!({}));
    for (k, v) in [("plain", ms), ("before", ms), ("since", 0), ("then", 0), ("whole", 0)] { l[k] = v.into(); }
    l["place"] = serde_json::json!([]);
    p.write(file.strip_prefix(&p.root).unwrap().to_str().unwrap(), &l.to_string());
}

/// For an edited program whose link is short rustc is called as cargo does it: no linker of ours, no notes. A library that changes wakes them.
#[test]
fn hands_off_a_program_that_is_linked_in_no_time() {
    let p = Project { small: true, ..Project::new("rest-hands-off") };
    with_library(&p);
    let low = |n: u32| p.write("low/src/lib.rs", &format!("pub fn n() -> u32 {{ hidden() }}\nfn hidden() -> u32 {{ {n} }}\n"));
    let app = |n: u32| p.write("src/main.rs", &format!("fn main() {{ println!(\"{{}} {n}\", low::n()); }}\n"));
    (low(1), app(1));
    p.build();
    p.links();
    for n in 2..5 {
        took(&p, 100);
        app(n);
        let (out, said) = p.build();
        assert_eq!((out.trim(), p.links().len()), (format!("1 {n}").as_str(), 0), "{said}");
        assert!(said.contains("resting"), "{said}");
    }
    // Compiled once with cargo's time, and only linked from then on.
    for n in 2..5 { low(n); let (out, said) = p.build(); assert_eq!(out.trim(), format!("{n} 4")); assert!(!said.contains("resting") && (n == 2 || said.contains("linked again")), "{said}"); }
    took(&p, 100);
    app(5);
    let (out, said) = p.build();
    assert_eq!((out.trim(), said.contains("resting")), ("4 5", true), "{said}");
    // Taken back.
    app(4);
    let (out, said) = p.build();
    assert_eq!((out.trim(), said.contains("back")), ("4 4", true), "{said}");
    // The library changed since the state that would come back was made.
    took(&p, 100);
    app(6);
    p.build();
    low(7);
    app(4);
    assert_eq!(p.build().0.trim(), "7 4");
    // A long link goes through the tool, and the notes rest all the same.
    took(&p, 5000);
    p.links();
    app(8);
    let (out, said) = p.build();
    assert_eq!((out.trim(), said.contains("resting"), p.links().is_empty()), ("7 8", true, false), "{said}");
}

/// The library lost generic code that its kept metadata still promises. Only the tool can link what uses it.
#[test]
fn hands_on_when_a_library_has_lost_code() { lost_code(&Project { small: true, ..Project::new("rest-lost-code") }); }

fn lost_code(p: &Project) {
    with_library(p);
    let low = |body: &str| p.write("low/src/lib.rs", &format!("#[inline(never)] pub fn all<T: std::fmt::Debug>(t: T) -> String {{ format!(\"{{t:?}}\") }}\npub fn uses() -> String {{ hidden() }}\nfn hidden() -> String {{ {body} }}\n"));
    let app = |n: u32| p.write("src/main.rs", &format!("fn main() {{ println!(\"{{}} {{}} {n}\", low::all(vec![1u8]), low::uses()); }}\n"));
    low("all(vec![1u8])");
    app(1);
    p.build();
    low("String::new()");
    p.build();
    for n in 2..4 { took(p, 100); app(n); assert_eq!(p.build().0.trim(), format!("[1]  {n}")); }
}

/// The programs of this project are made by the linker that comes with rustc.
fn with_lld(p: &Project) { p.write(".cargo/config.toml", "[target.x86_64-pc-windows-msvc]\nlinker = 'rust-lld'\n"); }

/// `rust-lld` and a program that is not made in two parts (`RAVUST_ONCE=0` in these tests): this tool can win nothing at the link after an edit, however long it takes.
#[test]
fn hands_off_a_program_that_another_linker_makes() {
    let p = Project { small: true, ..Project::new("rest-lld") };
    with_library(&p);
    with_lld(&p);
    let low = |n: u32| p.write("low/src/lib.rs", &format!("pub fn n() -> u32 {{ hidden() }}\nfn hidden() -> u32 {{ {n} }}\n"));
    let app = |n: u32| p.write("src/main.rs", &format!("fn main() {{ println!(\"{{}} {n}\", low::n()); }}\n"));
    (low(1), app(1));
    p.build();
    assert_eq!(p.links(), [false], "the first link goes through the tool, for the next folder");
    for n in 2..4 {
        took(&p, 5000);
        app(n);
        let (out, said) = p.build();
        assert_eq!((out.trim(), said.contains("resting"), p.links().len()), (format!("1 {n}").as_str(), true, 0), "{said}");
    }
    // A library that changes wakes the notes, and then the program is only linked.
    for n in 2..4 { low(n); let (out, said) = p.build(); assert_eq!(out.trim(), format!("{n} 3")); assert!(!said.contains("resting") && (n == 2 || said.contains("linked again")), "{said}"); }
    // To another branch and back.
    moved(&p, "1 2 A <a> 1 +0000\tcheckout: moving from main to other");
    app(4);
    assert_eq!(p.build().0.trim(), "3 4");
    moved(&p, "2 1 A <a> 1 +0000\tcheckout: moving from other to main");
    app(3);
    let (out, said) = p.build();
    assert_eq!((out.trim(), said.contains("back")), ("3 3", true), "{said}");
    // Microsoft's linker from now on: nothing of the other one is in its way.
    app(5);
    p.build();
    p.write(".cargo/config.toml", "");
    for n in 5..8 { took(&p, 5000); app(n); assert_eq!(p.build().0.trim(), format!("3 {n}")); p.quiet(); }
}

/// A program that fills a table of its own cannot be made in two parts. That is found out once for the same packages, and not at every edit.
#[test]
fn a_refusal_of_two_parts_is_remembered() {
    let p = Project { parts: true, ..Project::new("rest-refused") };
    let app = |n: u32| p.write("src/main.rs", &format!("#[used] #[unsafe(link_section = \"tab$m\")] static TABLE: u32 = 1;\nfn main() {{ println!(\"{n}\"); }}\n"));
    app(1);
    p.build();
    let asked = || { let t = fs::read_to_string(p.root.join("times")).unwrap_or_default(); let _ = fs::remove_file(p.root.join("times")); t.lines().filter(|l| l.starts_with("own part\tapp-")).count() };
    asked();
    for n in 2..6 {
        took(&p, 5000);
        app(n);
        assert_eq!((p.build().0.trim(), asked()), (n.to_string().as_str(), usize::from(n == 2)), "edit {n}");
    }
}

/// `rust-lld` and a program that can be made in two parts: with a long link the tool stays, and an edit links only the project's part.
#[test]
fn hands_on_with_rust_lld_when_two_parts_are_possible() {
    let p = Project { small: true, parts: true, ..Project::new("rest-lld-parts") };
    with_library(&p);
    with_lld(&p);
    let app = |n: u32| p.write("src/main.rs", &format!("fn main() {{ println!(\"{{}} {n}\", low::n()); }}\n"));
    p.write("low/src/lib.rs", "pub fn n() -> u32 { 7 }\n");
    app(1);
    p.build();
    let split = || fs::read(p.root.join("with/debug/app.exe")).unwrap().windows(18).any(|w| w == b"p\0a\0c\0k\0a\0g\0e\0s\0-\0");
    for n in 2..5 {
        took(&p, 5000);
        app(n);
        let _ = p.links();
        let (out, said) = p.build();
        assert_eq!((out.trim(), p.links().len(), split()), (format!("7 {n}").as_str(), 1, n > 2), "{said}");
        p.quiet();
    }
}

/// The library has lost code that its metadata still promises: with this linker, too, the tool has to be there.
#[test]
fn hands_on_with_another_linker_when_a_library_has_lost_code() {
    let p = Project { small: true, ..Project::new("rest-lld-lost-code") };
    with_lld(&p);
    lost_code(&p);
}

/// The first edit is compiled whatever a build script has left, so nobody reads that before. An edit that is taken back is found all the same.
#[test]
fn the_first_edit_asks_only_for_its_own_source() {
    let p = Project { small: true, ..Project::new("rest-first") };
    moved(&p, "0 1 A <a> 1 +0000\tclone: from there");
    p.write("build.rs", "fn main() { let d = std::env::var(\"OUT_DIR\").unwrap(); std::fs::write(format!(\"{d}/n.txt\"), std::fs::read(\"n.txt\").unwrap()).unwrap(); println!(\"cargo::rerun-if-changed=n.txt\"); }\n");
    p.write("n.txt", "one");
    let main = |n: u32| p.write("src/main.rs", &format!("fn main() {{ println!(\"{{}} {n}\", include_str!(concat!(env!(\"OUT_DIR\"), \"/n.txt\"))); }}\n"));
    // How often the folders of the build script were read for the program.
    let read = || { let t = fs::read_to_string(p.root.join("times")).unwrap_or_default(); let _ = fs::remove_file(p.root.join("times")); t.lines().filter(|l| l.starts_with("around\tapp\t")).count() };
    main(1);
    p.build();
    assert_eq!(read(), 1);
    for n in 2..4 {
        main(n);
        let (out, said) = p.build();
        assert_eq!((out.trim(), said.contains("resting"), read()), (format!("one {n}").as_str(), true, 0), "{said}");
    }
    main(1);
    let (out, said) = p.build();
    assert_eq!((out.trim(), said.contains("back")), ("one 1", true), "{said}");
    // Source and script at once, and only then the source is taken back: the state of the first build does not fit any more.
    (p.write("n.txt", "two"), main(5));
    assert_eq!(p.build().0.trim(), "two 5");
    main(1);
    assert_eq!(p.build().0.trim(), "two 1");
    p.write("n.txt", "one");
    assert_eq!(p.build().0.trim(), "one 1");
}

/// A table that a crate collects in a section of its own must not have gaps, also when the section is new and nothing is known of the program.
#[test]
fn a_section_that_came_while_the_notes_rested() {
    let p = Project::new("rest-section");
    let table = |n: u32| format!("#[used] #[unsafe(link_section = \"tab$a\")] static A: u64 = 0;\nmod one {{ #[used] #[unsafe(link_section = \"tab$m\")] pub static X: u64 = {n}; }}\nmod two {{ #[used] #[unsafe(link_section = \"tab$m\")] pub static Y: u64 = 7; }}\n#[used] #[unsafe(link_section = \"tab$z\")] static Z: u64 = 0;\nfn main() {{ println!(\"{{}} {{}}\", (&raw const Z as usize - &raw const A as usize) / 8, one::X + two::Y); }}\n");
    for n in 1..5 { p.write("src/main.rs", &main(n)); p.build(); }
    for n in 1..5 { p.write("src/main.rs", &table(n)); assert_eq!(p.build().0.trim(), format!("3 {}", n + 7)); }
}

/// While cargo waits, nothing is made for the links to come. That happens in the quiet, and only then a program is patched.
#[test]
fn an_edit_never_waits_for_the_next_one() {
    let p = Project::new("rest-later");
    let text = |n: u32| format!("mod part {{ pub fn f(x: u32) -> String {{ format!(\"{{x}} {n}\") }} }}\nfn main() {{ println!(\"{{}} {{}}\", part::f({n}), std::env::args().count()); }}\n");
    // A program this small would soon rest, because for it the ordinary link is the faster one.
    let edit = |n: u32| { if n > 1 { let _ = fs::remove_file(p.place().with_file_name("links.json")); } p.write("src/main.rs", &text(n)); assert_eq!(p.build().0.trim(), format!("{n} {n} 1")); p.links() };
    assert_eq!(edit(1), [false]);
    p.quiet();
    assert!(!p.place().exists(), "a program that is linked once takes no more space");
    assert_eq!(edit(2), [false], "the first edit is linked as cargo does it");
    assert!(p.place().join("waiting.json").is_file());
    // Somebody types on before it was quiet.
    assert_eq!(edit(3), [false]);
    p.quiet();
    assert!(!p.place().join("waiting.json").exists());
    assert_eq!(edit(4), [true]);
    assert_eq!(edit(5), [true], "nothing has to be made anew for it");
    // The quiet work was stopped in the middle, and the computer with it.
    fs::write(p.place().join("busy"), "").unwrap();
    fs::write(p.place().join("app.exe"), "half").unwrap();
    assert_eq!(edit(6), [false]);
    p.quiet();
    assert_eq!(edit(7), [true]);
    // Another process works there: nobody waits for it.
    let held = fs::File::options().write(true).open(p.place().join("alone")).unwrap();
    held.lock().unwrap();
    assert_eq!(edit(8), [false]);
    drop(held);
    // What it left is one edit older, and good all the same.
    assert_eq!(edit(9), [true]);
    // An error of the linker is the person's own, and does not end linking in place.
    p.write("src/main.rs", "unsafe extern \"C\" { fn nobody_has_this(); }\nfn main() { unsafe { nobody_has_this() } }\n");
    assert!(!p.cargo("with", env!("CARGO_BIN_EXE_ravust")).0);
    p.links();
    assert!(!p.place().with_file_name("objects-new").exists());
    edit(10);
    p.quiet();
    assert_eq!(edit(11), [true]);
}

/// The program of a branch that was built before is put back as it was, and what the linker could patch is that of the other branch. The quiet work makes
/// it for the one that is there.
#[test]
fn the_first_edit_on_an_earlier_branch_is_linked_in_place() {
    let p = Project::new("rest-back");
    // Nobody tells of branches here. The repository around the tests would say that all of this is one.
    fs::create_dir_all(p.root.join(".git")).unwrap();
    let low = |n: u32| format!("pub fn n() -> u32 {{ {n} }}\n{}", (0..n).map(|i| format!("pub mod m{i} {{ #[inline(never)] pub fn f() -> String {{ format!(\"{{}}\", {n} + {i}) }} }}\n")).collect::<String>());
    let main = |l: u32, m: u32| format!("mod own {{ pub fn f(x: u32) -> String {{ format!(\"{{x}} {m}\") }} }}\nfn main() {{ println!(\"{{}} {{}} {{}}\", low::n(), own::f({m}), {}); }}\n", (0..l).map(|i| format!("low::m{i}::f().len()")).collect::<Vec<_>>().join(" + "));
    p.write("low/Cargo.toml", "[package]\nname = \"low\"\nversion = \"0.1.0\"\nedition = \"2024\"\n");
    p.write("Cargo.toml", &ALONE.replace("[workspace]", "[dependencies]\nlow = { path = \"low\" }\n[workspace]"));
    let write = |l: u32, m: u32| { let _ = fs::read_dir(p.root.join("with/debug/.ravust")).is_ok_and(|_| fs::remove_file(p.place().with_file_name("links.json")).is_ok()); p.write("low/src/lib.rs", &low(l)); p.write("src/main.rs", &main(l, m)); };
    let edit = |l: u32, m: u32| { write(l, m); let (out, said) = p.build(); assert_eq!(out.trim(), format!("{l} {m} {m} {l}")); (p.links(), said.contains("back")) };
    edit(2, 1);
    edit(2, 2);
    p.quiet();
    edit(4, 3);
    p.quiet();
    assert_eq!(edit(4, 4), (vec![true], false), "the example itself is wrong");
    // Back, and an edit there. Twice, because now that branch has the program that can be patched.
    assert_eq!(edit(2, 2), (vec![], true));
    p.quiet();
    assert_eq!(edit(2, 5), (vec![true], false));
    assert_eq!(edit(4, 4), (vec![], true));
    p.quiet();
    assert_eq!(edit(4, 6), (vec![true], false));
    // Somebody types on before it was quiet, and a library is another one when it is.
    assert_eq!(edit(2, 5), (vec![], true));
    assert_eq!(edit(2, 7).0, [false]);
    assert_eq!(edit(4, 6), (vec![], true));
    write(5, 8);
    p.write("src/main.rs", "fn main() { wrong }\n");
    assert!(!p.cargo("with", env!("CARGO_BIN_EXE_ravust")).0);
    p.quiet();
    edit(5, 9);
    p.quiet();
    assert_eq!(edit(5, 10), (vec![true], false));
    // The objects are gone before it is quiet.
    assert_eq!(edit(4, 6), (vec![], true));
    fs::remove_dir_all(p.place().with_file_name("objects")).unwrap();
    p.quiet();
    assert!(!p.place().join("busy").exists() && !p.place().join("waiting.json").exists() && !p.place().join("failed").exists());
    edit(4, 11);
    p.quiet();
    assert_eq!(edit(4, 12), (vec![true], false));
}

/// With a longer list of objects the linker does not patch the program but starts from nothing, and that takes longer than an ordinary link.
#[test]
fn many_new_objects_are_no_reason_to_wait() {
    let p = Project::new("rest-longer");
    let text = |n: u32, parts: usize| (0..parts).map(|i| format!("mod part{i} {{ pub fn f(x: u32) -> String {{ format!(\"{{x}} {n} {i}\") }} }}\n")).collect::<String>() + &format!("fn main() {{ println!(\"{{}} {{}}\", part0::f({n}), [{}].len()); }}\n", (0..parts).map(|i| format!("part{i}::f(1)")).collect::<Vec<_>>().join(", "));
    let edit = |n: u32, parts: usize| { if n > 1 { let _ = fs::remove_file(p.place().with_file_name("links.json")); } p.write("src/main.rs", &text(n, parts)); assert_eq!(p.build().0.trim(), format!("{n} {n} 0 {parts}")); p.links() };
    assert_eq!((edit(1, 3), edit(2, 3)), (vec![false], vec![false]));
    p.quiet();
    assert_eq!((edit(3, 3), edit(4, 10)), (vec![true], vec![true]));
    assert_eq!(edit(5, 150), [false]);
    assert!(p.place().join("waiting.json").is_file());
    p.quiet();
    assert_eq!((edit(6, 150), edit(7, 3), edit(8, 150)), (vec![true], vec![true], vec![true]));
}

/// A library is built again between the ordinary link and the quiet work, by a build that then ends with an error.
#[test]
fn a_library_that_changed_before_the_quiet() {
    let p = Project::new("rest-between");
    let low = |n: u32| format!("pub fn n() -> u32 {{ {n} }}\npub mod more {{ pub fn text(x: u32) -> String {{ format!(\"{{x}} {n}\") }} }}\n");
    let main = |n: u32| format!("fn main() {{ println!(\"{{}} {{}} {n}\", low::n(), low::more::text({n})); }}\n");
    p.write("low/Cargo.toml", "[package]\nname = \"low\"\nversion = \"0.1.0\"\nedition = \"2024\"\n");
    p.write("Cargo.toml", &ALONE.replace("[workspace]", "[dependencies]\nlow = { path = \"low\" }\n[workspace]"));
    let edit = |l: u32, m: u32| { p.write("low/src/lib.rs", &low(l)); p.write("src/main.rs", &main(m)); assert_eq!(p.build().0.trim(), format!("{l} {m} {l} {m}")); };
    edit(1, 1);
    edit(1, 2);
    p.write("low/src/lib.rs", &low(3));
    p.write("src/main.rs", "fn main() { wrong }\n");
    assert!(!p.cargo("with", env!("CARGO_BIN_EXE_ravust")).0);
    p.quiet();
    for (l, m) in [(3, 3), (3, 4), (1, 2), (5, 2), (5, 6)] { edit(l, m); p.quiet(); }
}

/// Stands for a linker that works for a long time and holds the program open.
const SLOW: &str = "use std::os::windows::fs::OpenOptionsExt; fn main() { let f = std::env::var(\"HOLD\").unwrap(); let _held = std::fs::File::options().write(true).create(true).share_mode(0).open(f).unwrap(); std::fs::write(std::env::var(\"BEGAN\").unwrap(), \"\").unwrap(); std::thread::sleep(std::time::Duration::from_secs(40)); }";

/// A program whose next link waits to be prepared, and a linker that works for a long time.
fn with_a_slow_linker(name: &str) -> Project {
    let p = Project::new(name);
    p.write("slow.rs", SLOW);
    assert!(Command::new("rustc").args(["slow.rs", "-o", "slow.exe"]).current_dir(&p.root).status().unwrap().success());
    for n in 1..3 { p.write("src/main.rs", &main(n)); p.build(); }
    p
}

/// Lets the quiet work begin with that linker and does `what`. The linker ends by itself, whatever becomes of the test.
fn meanwhile(p: &Project, what: &dyn Fn()) { meanwhile_with(p, &[], what); }
fn meanwhile_with(p: &Project, more: &[(&str, &str)], what: &dyn Fn()) {
    let (file, began) = (p.place().join("waiting.json"), p.root.join("began"));
    let mut w: serde_json::Value = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
    w["program"] = p.root.join("slow.exe").to_string_lossy().into();
    w["env"]["HOLD"] = more.iter().find(|m| m.0 == "TEST_HOLD").map_or_else(|| p.place().join("app.exe").to_string_lossy().into_owned(), |m| m.1.to_owned()).into();
    w["env"]["BEGAN"] = began.to_string_lossy().into();
    fs::write(&file, serde_json::to_vec(&w).unwrap()).unwrap();
    let mut quiet = Command::new(env!("CARGO_BIN_EXE_ravust")).arg("tidy-store").arg(p.root.join("store")).env("RAVUST_COLD_DIR", p.root.join("store")).env("RAVUST_COLD_LOG", p.root.join("quiet.log")).envs(more.iter().copied()).spawn().unwrap();
    for i in 0.. { if began.exists() { break; } assert!(i < 1800, "the quiet work did not begin"); std::thread::sleep(std::time::Duration::from_millis(100)); }
    what();
    let _ = quiet.kill();
    let _ = quiet.wait();
}

/// The quiet work gives way to whoever comes.
#[test]
fn a_build_does_not_wait_for_the_quiet_work() {
    let p = with_a_slow_linker("rest-build");
    meanwhile(&p, &|| {
        p.write("src/main.rs", &main(3));
        let begun = std::time::Instant::now();
        assert_eq!(p.build().0.trim(), "3");
        assert!(begun.elapsed().as_secs() < 35, "the build waited");
        // The linker is ended, so nobody holds the program there any more.
        assert!(!p.place().join("app.exe").exists() || fs::remove_file(p.place().join("app.exe")).is_ok(), "the quiet linker still works");
    });
}

/// A build of another project, which shares the store, is no reason to stop, and none to wait before the work begins.
#[test]
fn another_project_does_not_hold_the_quiet_work_back() {
    let p = with_a_slow_linker("rest-other");
    p.write("other/Cargo.toml", "[package]\nname = \"other\"\nversion = \"0.1.0\"\nedition = \"2024\"\n[workspace]\n");
    p.write("other/src/main.rs", "fn main() {}\n");
    // As a build that runs all the time.
    let build = fs::File::options().create(true).write(true).truncate(false).open(p.root.join("store/busy")).unwrap();
    build.lock_shared().unwrap();
    let begun = std::time::Instant::now();
    meanwhile(&p, &|| {
        assert!(begun.elapsed().as_secs() < 30, "the quiet work waited for another project");
        let o = Command::new(env!("CARGO")).args(["build", "--offline"]).current_dir(p.root.join("other")).env("CARGO_TARGET_DIR", p.root.join("other/target")).env("RUSTC_WRAPPER", env!("CARGO_BIN_EXE_ravust")).env("RAVUST_COLD_DIR", p.root.join("store")).env("RAVUST_COLD_PACK", "0").output().unwrap();
        assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
        assert!(fs::File::open(p.place().join("app.exe")).is_err(), "the quiet linker was ended by the build of another project");
    });
}

#[test]
fn cargo_clean_meets_no_open_file() {
    let p = with_a_slow_linker("rest-clean");
    meanwhile(&p, &|| {
        let begun = std::time::Instant::now();
        let o = Command::new(env!("CARGO")).args(["clean", "--offline"]).current_dir(&p.root).env("CARGO_TARGET_DIR", p.root.join("with")).env("RUSTC_WRAPPER", env!("CARGO_BIN_EXE_ravust")).output().unwrap();
        let took = begun.elapsed().as_millis();
        if !o.status.success() { std::thread::sleep(std::time::Duration::from_secs(2)); }
        assert!(o.status.success(), "clean took {took} ms: {}\nthe quiet work says: {}", String::from_utf8_lossy(&o.stderr), fs::read_to_string(p.root.join("quiet.log")).unwrap_or_default());
        std::thread::sleep(std::time::Duration::from_secs(5));
        assert!(!p.root.join("with/debug").exists(), "the quiet work brought the target folder back");
    });
}

/// A `cargo clean` somewhere else is no reason to end, neither one that runs already nor one that begins.
#[test]
fn a_clean_of_another_folder_does_not_hold_the_quiet_work_back() {
    let p = with_a_slow_linker("rest-elsewhere");
    // It is found by its name and its words, and stays for a while.
    p.write("wait.rs", "fn main() { std::thread::sleep(std::time::Duration::from_secs(60)); }");
    fs::create_dir_all(p.root.join("tool")).unwrap();
    assert!(Command::new("rustc").args(["wait.rs", "-o", "tool/cargo.exe"]).current_dir(&p.root).status().unwrap().success());
    let clean = || Command::new(p.root.join("tool/cargo.exe")).arg("clean").spawn().unwrap();
    let mut all = vec![clean()];
    let held = std::cell::Cell::new(false);
    let more = std::cell::RefCell::new(&mut all);
    meanwhile(&p, &|| {
        more.borrow_mut().push(clean());
        std::thread::sleep(std::time::Duration::from_secs(2));
        held.set(fs::File::open(p.place().join("app.exe")).is_err());
    });
    for mut c in all { let _ = c.kill(); let _ = c.wait(); }
    assert!(held.get(), "the quiet linker was ended");
}

/// `ravust remove` deletes our folder, and the quiet work neither stands in its way nor brings it back.
#[test]
fn remove_ends_the_quiet_work() {
    let p = with_a_slow_linker("rest-remove");
    meanwhile(&p, &|| {
        let o = Command::new(env!("CARGO_BIN_EXE_ravust")).args(["remove", "--here"]).current_dir(&p.root).env("CARGO_TARGET_DIR", p.root.join("with")).env("RAVUST_COLD_DIR", p.root.join("store")).output().unwrap();
        assert!(o.status.success(), "{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr));
        std::thread::sleep(std::time::Duration::from_secs(3));
        assert!(!p.root.join("with/debug/.ravust").exists(), "it is back, or was never deleted");
    });
}

/// Somebody has a file of our folder open for a moment, as a virus scanner does. That is no error.
#[cfg(windows)]
#[test]
fn remove_waits_for_a_file_that_is_open() {
    use std::os::windows::fs::OpenOptionsExt;
    let p = Project::new("rest-open");
    p.write("src/main.rs", &main(1));
    p.build();
    let held = fs::File::options().write(true).create(true).truncate(false).share_mode(0).open(p.root.join("with/debug/.ravust/held")).unwrap();
    let other = std::thread::spawn(move || { std::thread::sleep(std::time::Duration::from_millis(1200)); drop(held); });
    let o = Command::new(env!("CARGO_BIN_EXE_ravust")).args(["remove", "--here"]).current_dir(&p.root).env("CARGO_TARGET_DIR", p.root.join("with")).env("RAVUST_COLD_DIR", p.root.join("store")).output().unwrap();
    other.join().unwrap();
    assert!(o.status.success(), "{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr));
    assert!(!p.root.join("with/debug/.ravust").exists());
}

/// The same when the quiet work looks around only every twenty seconds, as on a full computer: cargo waits for it.
#[cfg(debug_assertions)]
#[test]
fn cargo_clean_waits_for_a_slow_quiet_work() {
    let p = with_a_slow_linker("rest-slow");
    meanwhile_with(&p, &[("RAVUST_TEST_PACE", "20000")], &|| {
        for _ in 0..2 {
            let begun = std::time::Instant::now();
            let o = Command::new(env!("CARGO")).args(["clean", "--offline"]).current_dir(&p.root).env("CARGO_TARGET_DIR", p.root.join("with")).output().unwrap();
            assert!(o.status.success(), "clean took {} ms: {}", begun.elapsed().as_millis(), String::from_utf8_lossy(&o.stderr));
            assert!(begun.elapsed().as_secs() < 15, "it waited for the next look");
            std::thread::sleep(std::time::Duration::from_secs(4));
            assert!(!p.root.join("with/debug").exists(), "the quiet work brought the target folder back");
        }
    });
}

/// `link.exe` lets nobody delete a library while it reads it, and cargo deletes the old one of a crate before it calls the compiler. The quiet work looks around only every twenty seconds here, as on a computer that has no time for it.
#[cfg(debug_assertions)]
#[test]
fn a_build_waits_for_the_linker_of_the_quiet_work() {
    let p = Project::new("rest-held");
    with_library(&p);
    p.write("slow.rs", "use std::os::windows::fs::OpenOptionsExt; fn main() { let f = std::env::var(\"HOLD\").unwrap(); let _held = std::fs::File::options().read(true).share_mode(1).open(f).unwrap(); std::fs::write(std::env::var(\"BEGAN\").unwrap(), \"\").unwrap(); std::thread::sleep(std::time::Duration::from_secs(40)); }");
    assert!(Command::new("rustc").args(["slow.rs", "-o", "slow.exe"]).current_dir(&p.root).status().unwrap().success());
    p.write("low/src/lib.rs", "pub fn n() -> u32 { 1 }\n");
    let text = |n: u32| format!("fn own() -> u32 {{ {n} }}\nfn main() {{ println!(\"{{}} {{}}\", own(), low::n()); }}\n");
    for n in 1..3 { p.write("src/main.rs", &text(n)); p.build(); }
    let file = p.place().join("waiting.json");
    let w: serde_json::Value = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
    // cargo's own name for the library, as the linker gets it.
    let library = w["args"].as_array().unwrap().iter().map(|a| a.as_str().unwrap()).find(|a| a.ends_with(".rlib") && a.contains("liblow-")).unwrap().to_owned();
    meanwhile_with(&p, &[("RAVUST_TEST_PACE", "20000"), ("TEST_HOLD", &library)], &|| {
        p.write("low/src/lib.rs", "pub fn n() -> u32 { 7 }\n");
        let begun = std::time::Instant::now();
        let (good, said) = p.cargo("with", env!("CARGO_BIN_EXE_ravust"));
        assert!(good, "{said}");
        assert!(begun.elapsed().as_secs() < 15, "it waited for the next look");
    });
    assert_eq!(p.build().0.trim(), "2 7");
}

/// A build was stopped while its objects went to the place where the ones of an earlier link still waited for the quiet work.
#[cfg(debug_assertions)]
#[test]
fn objects_of_two_builds_are_not_mixed() {
    let p = Project::new("rest-mixed");
    let low = |n: u32| format!("pub fn n() -> u32 {{ {n} }}\n");
    let text = |n: u32| format!("fn own() -> u32 {{ {n} }}\nfn main() {{ println!(\"{{}} {{}}\", own(), low::n()); }}\n");
    p.write("low/Cargo.toml", "[package]\nname = \"low\"\nversion = \"0.1.0\"\nedition = \"2024\"\n");
    p.write("low/src/lib.rs", &low(1));
    p.write("Cargo.toml", &ALONE.replace("[workspace]", "[dependencies]\nlow = { path = \"low\" }\n[workspace]"));
    for n in 1..3 { p.write("src/main.rs", &text(n)); p.build(); }
    assert!(p.place().join("waiting.json").is_file());
    p.write("src/main.rs", &text(3));
    let o = Command::new(env!("CARGO")).args(["build", "--offline"]).current_dir(&p.root).env("CARGO_TARGET_DIR", p.root.join("with")).env("RUSTC_WRAPPER", env!("CARGO_BIN_EXE_ravust")).env("RAVUST_COLD_DIR", p.root.join("store")).env("RAVUST_COLD_PACK", "0").env("RAVUST_ONCE", "0").env("RAVUST_HANDS_OFF", "0").env("RAVUST_TEST_CUT", "app/slots").output().unwrap();
    assert!(!o.status.success(), "nothing was stopped");
    p.quiet();
    // The text of before is back, with the objects it had, and only the library makes a new link necessary.
    p.write("src/main.rs", &text(2));
    assert_eq!(p.build().0.trim(), "2 1");
    for l in 2..4 {
        p.write("low/src/lib.rs", &low(l));
        let (out, said) = p.build();
        assert_eq!(out.trim(), format!("2 {l}"));
        assert!(said.contains("linked again"), "the old objects have to be linked: {said}");
        p.quiet();
    }
    for n in [3, 2, 4] { p.write("src/main.rs", &text(n)); assert_eq!(p.build().0.trim(), format!("{n} 3")); }
}
