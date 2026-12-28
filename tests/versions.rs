//! Going back and forth between versions of a project, as `git checkout` does. Every step is compared with a build from nothing.
#![allow(clippy::unwrap_used, clippy::panic, clippy::expect_used)]

mod small;
use small::{Project, toml};
use std::fs;
use std::time::Duration;

const LIB: &str = "base/src/lib.rs";

/// A crate in which one thing at a time can be another. `{0}` to `{5}`.
fn base(v: [&str; 6]) -> String {
    format!("pub fn first() -> u32 {{{} 1 }}\npub fn plain() -> u32 {{ {} }}\npub fn generic<T: std::fmt::Debug>(t: T) -> String {{ format!(\"{{t:?}}{}\") }}\n#[inline] pub fn inline() -> u32 {{ {} }}\npub const C: u32 = {};\npub struct S(pub [u8; {}]);\npub fn line<T>(_: T) -> u32 {{ line!() }}\n#[cfg(feature = \"more\")] pub const F: u32 = 1;\n#[cfg(not(feature = \"more\"))] pub const F: u32 = 0;\npub struct Own(pub u8);\npub fn lends() -> usize {{ let mut v: Vec<Own> = Vec::new(); v.insert(0, Own(1)); v.len() + {} }}\n", v[0], v[1], v[2], v[3], v[4], v[5], v[1])
}
const A: [&str; 6] = ["", "1", "a", "1", "1", "1"];
const MIDDLE: &str = "pub fn show() -> String { let mut v = vec![base::Own(1)]; v.insert(0, base::Own(2)); format!(\"{} {} {} {} {} {} {} {} {} {}\", base::plain(), base::generic(1u8), base::inline(), base::C, size_of::<base::S>(), base::line(1u8), base::F, base::lends(), v.len(), over::show()) }\n";
const OVER: &str = "pub fn show() -> String { format!(\"{} {}\", base::plain(), size_of::<base::S>()) }\n";

fn project(name: &str, folder: &str) -> Project {
    Project::new(name, folder, &base(A), MIDDLE, &[("base/Cargo.toml", &toml("base", &[], "[features]\nmore = []\n")), ("middle/Cargo.toml", &toml("middle", &["base", "over"], "")), ("over/Cargo.toml", &toml("over", &["base"], "")), ("over/src/lib.rs", OVER)])
}
fn compare(p: &Project, what: &str, bad: &mut Vec<String>) { if let (_, Some(w)) = p.both() { bad.push(format!("{what}: {w}")); } }
fn done(bad: &[String]) { assert!(bad.is_empty(), "{} are wrong\n{}", bad.len(), bad.join("\n")); }

/// A, B, A, B for every kind of difference, and between them an edit that only the lower crate has.
#[test]
fn there_and_back() {
    let mut bad = Vec::new();
    let p = project("back", "a");
    compare(&p, "first", &mut bad);
    let mut kinds: Vec<(String, [&str; 6])> = ["line above", "plain", "generic", "inline", "constant", "layout"].iter().enumerate().map(|(i, k)| { let mut b = A; b[i] = if i == 0 { "\n\n" } else if i == 2 { "b" } else { "2" }; ((*k).to_owned(), b) }).collect();
    kinds.push(("everything".into(), ["\n", "3", "c", "3", "3", "3"]));
    for (what, b) in kinds {
        for (step, v) in [("to B", b), ("to A", A), ("to B again", b), ("an edit", { let mut c = b; c[1] = "77"; c }), ("to A after the edit", A)] {
            p.write(LIB, &base(v));
            compare(&p, &format!("{what}, {step}"), &mut bad);
        }
    }
    done(&bad);
}

/// A feature of the lower crate, and which version of a crate it uses. Both versions are in the program at the end.
#[test]
fn features_and_versions() {
    let mut bad = Vec::new();
    let p = project("features and versions", "a");
    for v in ["1", "2"] {
        p.write(&format!("deps/dep{v}/Cargo.toml"), &format!("[package]\nname = \"dep\"\nversion = \"{v}.0.0\"\nedition = \"2024\"\n[workspace]\n"));
        p.write(&format!("deps/dep{v}/src/lib.rs"), &format!("pub fn v<T>(_: T) -> u32 {{ {v} }}\npub const V: u32 = {v};\npub struct V(pub [u8; {v}]);\n").replace("pub struct V(", "pub struct W("));
    }
    p.write("Cargo.toml", "[workspace]\nresolver = \"3\"\nmembers = [\"base\", \"middle\", \"over\", \"app\"]\nexclude = [\"with\", \"without\", \"deps\"]\n");
    p.write("over/Cargo.toml", &toml("over", &["base"], "").replace("[dependencies]\n", "[dependencies]\ndep = { path = \"../deps/dep1\" }\n"));
    p.write("over/src/lib.rs", &OVER.replace("base::plain()", "base::plain() * 100 + dep::v(1u8) * 10 + dep::V"));
    p.write(LIB, &(base(A) + "pub fn d() -> u32 { dep::v(\"x\") * 10 + dep::V }\npub use dep::W;\n"));
    p.write("middle/src/lib.rs", &MIDDLE.replace("over::show())", "over::show() + &base::d().to_string() + &size_of::<base::W>().to_string())"));
    for (feature, v) in [("", "1"), ("\"more\"", "1"), ("", "1"), ("", "2"), ("\"more\"", "2"), ("", "1"), ("\"more\"", "2")] {
        p.write("base/Cargo.toml", &toml("base", &[], &format!("[features]\nmore = []\ndefault = [{feature}]\n")).replace("[dependencies]\n", &format!("[dependencies]\ndep = {{ path = \"../deps/dep{v}\" }}\n")));
        compare(&p, &format!("feature [{feature}], version {v}"), &mut bad);
    }
    done(&bad);
}

/// A file is saved while rustc runs, once with another text and once back to the old one.
#[test]
fn saved_while_it_is_compiled() {
    let mut bad = Vec::new();
    let p = project("saved", "a");
    let many: String = (0..2500).map(|i| format!("pub fn f{i}(a: &str) -> String {{ format!(\"{{a}} {i} {{}}\", a.len()) }}\n")).collect();
    let text = |n: &str| { let mut v = A; (v[1], v[4]) = (n, n); base(v) + &many };
    p.write(LIB, &text("1"));
    compare(&p, "first", &mut bad);
    for (i, wait) in [100u64, 250, 500, 800, 1200, 1800].iter().enumerate() {
        let (b, c) = (format!("{}", i * 2 + 10), format!("{}", i * 2 + 11));
        p.write(LIB, &text(&b));
        let mut build = p.start();
        std::thread::sleep(Duration::from_millis(*wait));
        p.write(LIB, &text(&c));
        if i % 2 == 0 { std::thread::sleep(Duration::from_millis(150)); p.write(LIB, &text(&b)); }
        build.wait().unwrap();
        compare(&p, &format!("saved after {wait} ms"), &mut bad);
        let q = project("saved", "b");
        q.write(LIB, &fs::read_to_string(p.root.join(LIB)).unwrap());
        compare(&q, &format!("second checkout, saved after {wait} ms"), &mut bad);
    }
    done(&bad);
}

/// An older version comes back while parts of the store are gone or cut short.
#[test]
#[cfg_attr(not(windows), ignore = "not switched on there yet")]
fn older_versions_with_holes_in_the_store() {
    let mut bad = Vec::new();
    let p = project("holes", "a");
    let mut b = A;
    (b[2], b[4]) = ("b", "2");
    for v in [A, b] { p.write(LIB, &base(v)); compare(&p, "fill", &mut bad); }
    for round in 0..6 {
        let mut entries: Vec<_> = fs::read_dir(p.store.join("entry")).unwrap().map(|e| e.unwrap().path()).collect();
        entries.sort();
        for (i, e) in entries.iter().enumerate().filter(|(i, _)| i % 3 == round % 3) {
            if round < 3 { let _ = fs::remove_dir_all(e); continue; }
            // Cut short, one kind of file at a time.
            for f in fs::read_dir(e).unwrap().map(|f| f.unwrap().path()).filter(|f| f.is_file()).skip(i % 2).step_by(2) { let n = fs::metadata(&f).unwrap().len(); let data = fs::read(&f).unwrap(); let _ = fs::remove_file(&f); fs::write(&f, &data[..n as usize / 2]).unwrap(); }
        }
        p.write(LIB, &base(if round % 2 == 0 { A } else { b }));
        if round % 2 == 1 { p.clean(); }
        compare(&p, &format!("round {round}"), &mut bad);
    }
    done(&bad);
}

/// Two checkouts that go back and forth at the same time, and a build that is stopped on the way.
#[test]
fn two_checkouts_at_once_and_a_stopped_build() {
    let mut bad = Vec::new();
    let (p, q) = (project("two", "a"), project("two", "b"));
    let mut b = A;
    (b[0], b[2], b[3], b[4]) = ("\n", "b", "2", "2");
    for round in 0..6 {
        let (x, y) = if round % 2 == 0 { (A, b) } else { (b, A) };
        p.write(LIB, &base(x));
        q.write(LIB, &base(y));
        let (mut one, mut two) = (p.start(), q.start());
        if round >= 3 {
            std::thread::sleep(Duration::from_millis(200 * round));
            // Only the process this test has started, with what it has started itself.
            let _ = std::process::Command::new("taskkill").args(["/T", "/F", "/PID", &one.id().to_string()]).output();
        }
        one.wait().unwrap();
        two.wait().unwrap();
        compare(&p, &format!("round {round}, first"), &mut bad);
        compare(&q, &format!("round {round}, second"), &mut bad);
    }
    done(&bad);
}

/// Another checkout has compiled another version of a crate, and its library goes into place to be compared. A build that is stopped just then
/// must not leave it there as the library of this version.
///
/// The moment is too short to stop a process in it. So the notes are read as soon as they are there, the build is stopped a little later, while
/// rustc runs, and the notes get the text they had: that is what a stop at that moment leaves on the disk. The mark that somebody works in the
/// folder belongs to it. On a slow computer rustc can be ended before the tool, which then takes the mark away as after any error.
#[test]
fn stopped_while_a_version_from_elsewhere_is_in_place() {
    let mut bad = Vec::new();
    let many: String = (0..1500).map(|i| format!("pub fn f{i}(a: &str) -> String {{ format!(\"{{a}} {i} {{}}\", a.len()) }}\n")).collect();
    let base = |n: u32| format!("pub fn n() -> u32 {{ {n} }}\n{many}");
    let show = "pub fn show() -> String { base::n().to_string() }\n";
    let p = Project::new("in place", "a", &base(1), show, &[]);
    compare(&p, "first", &mut bad);
    let mut met = 0;
    for round in 2..6 {
        let q = Project::new("in place", "b", &base(round), show, &[]);
        let _ = fs::remove_dir_all(q.root.join("with"));
        let now = blake3::hash(base(round).as_bytes()).to_hex().to_string();
        let mut build = q.start();
        let folder = q.root.join("with/debug/.ravust");
        let notes = || fs::read_dir(&folder).into_iter().flatten().filter_map(Result::ok).filter(|e| e.file_name().to_string_lossy().starts_with("base-")).find_map(|e| { let f = e.path().join("state.json"); Some((fs::read_to_string(&f).ok()?, f)) });
        let first = loop { if let Some(n) = notes() { break Some(n); } if build.try_wait().unwrap().is_some() { break None; } std::thread::yield_now(); };
        let _ = std::process::Command::new("taskkill").args(["/T", "/F", "/PID", &build.id().to_string()]).output();
        let stopped = !build.wait().unwrap().success();
        // Notes that already say which version the library is are no fault.
        if let Some((text, file)) = first.filter(|(t, _)| stopped && t.contains(&now)) { met += 1; fs::write(file.with_file_name("open"), "").unwrap(); fs::write(file, text).unwrap(); }
        compare(&q, &format!("stopped, version {round}"), &mut bad);
    }
    println!("{met} times the notes named the present source over the other library");
    done(&bad);
}

/// Git writes every file anew on the way back to a branch. By its time alone each one that a macro may read is another one then, but the content is what
/// counts, also for the program's state that was there until this moment.
#[test]
#[cfg_attr(not(windows), ignore = "not switched on there yet")]
fn a_program_with_a_macro_after_git_wrote_all_anew() {
    const MACRO: &str = "extern crate proc_macro;\n#[proc_macro] pub fn number(_: proc_macro::TokenStream) -> proc_macro::TokenStream { std::fs::read_to_string(std::path::Path::new(&std::env::var_os(\"CARGO_MANIFEST_DIR\").unwrap()).join(\"number.txt\")).unwrap().trim().parse().unwrap() }\n";
    // With crates of the project below the program and without.
    for (alone, logged) in [(false, false), (true, false), (false, true), (true, true)] {
        let main = |v: u32| if alone { format!("fn main() {{ println!(\"{{}} {v}\", mac::number!()); }}\n") } else { format!("fn main() {{ println!(\"{{}} {v} {{}}\", mac::number!(), middle::show().len()); }}\n") };
        let on = if alone { "" } else { "middle = { path = \"../middle\" }\n" };
        let mut p = Project::new(["anew", "anew-alone", "anew-git", "anew-alone-git"][usize::from(alone) + 2 * usize::from(logged)], "a", "pub fn base() {}\n", "pub fn show() -> String { String::from(\"m\") }\n", &[("app/Cargo.toml", &toml("app", &[], "").replace("[dependencies]\n", &format!("[dependencies]\nmac = {{ path = \"../../packages/mac\" }}\n{on}")))]);
        p.write("Cargo.toml", "[workspace]\nresolver = \"3\"\nmembers = [\"base\", \"middle\", \"app\"]\nexclude = [\"with\", \"without\"]\n");
        p.write("../packages/mac/Cargo.toml", &format!("{}[workspace]\n", toml("mac", &[], "[lib]\nproc-macro = true")));
        p.write("../packages/mac/src/lib.rs", MACRO);
        p.env.push(("RAVUST_COLD_PACKAGES", p.root.parent().unwrap().join("packages").to_str().unwrap().to_owned()));
        // Git's own log says that it was no edit. Without it a program with crates below keeps its notes at every edit (`rest.rs`).
        // The folder is there in any case and holds nothing at first: the repository around the tests would answer, too.
        fs::create_dir_all(p.root.join(".git")).unwrap();
        let (at, log) = (std::cell::Cell::new(0), std::cell::RefCell::new(String::new()));
        let git = |v: u32| {
            if logged && at.replace(v) != v { log.borrow_mut().push_str(&format!("{} {v} A <a> 1 +0000\tcheckout: moving from here to {v}\n", 3 - v)); p.write(".git/logs/HEAD", &log.borrow()); }
            p.write("app/number.txt", &format!("{v}0\n")); p.write("app/src/main.rs", &main(v)); p.write("app/README.md", "about it");
        };
        let end = if alone { "" } else { " 1" };
        // The state of just now, one that was left, that one again, and the other one twice.
        for (v, is_known) in [(1, false), (1, true), (2, false), (1, true), (1, true), (2, true), (2, true), (1, true)] {
            git(v);
            let (said, log) = p.build(true);
            assert_eq!(said, format!("{v}0 {v}{end}"), "{log}");
            let app = log.lines().find(|l| l.starts_with("app ")).unwrap_or("app: not called");
            println!("alone {alone}, git {logged}, {v}: {app}");
            assert_eq!(app.contains("compiled"), !is_known, "alone {alone}, git {logged}, state {v}: {app}");
        }
        assert_eq!(p.both().1, None);
        // Only the file that the macro reads.
        p.write("app/number.txt", "30\n");
        p.write("app/src/main.rs", &main(1));
        assert_eq!(p.build(true).0, format!("30 1{end}"));
    }
}
