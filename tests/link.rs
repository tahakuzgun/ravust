//! Linking in place: does the linker take only what changed, is the program the right one, and does a debugger still find
//! its way in it?
#![cfg(windows)]
#![allow(clippy::unwrap_used, clippy::panic, clippy::expect_used)]

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

const APP: &str = "fn main() { println!(\"{}\", middle::all()); println!(\"{}\", low::trace()); }\n";
const LOW: &str = "#[inline(never)] pub fn plain() -> usize { 1 }\n#[inline(never)] pub fn trace() -> String { std::backtrace::Backtrace::force_capture().to_string() }\npub fn pick<T: Copy>(v: &[T]) -> Option<T> { v.first().copied() }\n";

struct Project { root: PathBuf, _alone: fs::File }

impl Project {
    /// `middle` has many modules, so its library has many objects.
    fn new(name: &str) -> Self {
        let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
        fs::create_dir_all(root.parent().unwrap()).unwrap();
        let alone = fs::File::create(root.with_extension("lock")).unwrap();
        alone.lock().unwrap();
        let _ = fs::remove_dir_all(&root);
        let p = Self { root, _alone: alone };
        p.write("Cargo.toml", "[workspace]\nresolver = \"3\"\nmembers = [\"low\", \"middle\", \"app\"]\n");
        for (name, rest) in [("low", ""), ("middle", "low = { path = \"../low\" }\n"), ("app", "low = { path = \"../low\" }\nmiddle = { path = \"../middle\" }\n")] {
            p.write(&format!("{name}/Cargo.toml"), &format!("[package]\nname = \"{name}\"\nversion = \"0.1.0\"\nedition = \"2024\"\n[dependencies]\n{rest}"));
        }
        let modules: String = (0..60).map(|i| format!("pub mod m{i} {{ #[inline(never)] pub fn f(x: usize) -> String {{ format!(\"{{}}\", x + {i}) }} }}\n")).collect();
        let calls: String = (0..60).map(|i| format!("m{i}::f(low::plain()).len() + ")).collect();
        p.write("low/src/lib.rs", LOW);
        p.write("middle/src/lib.rs", &format!("{modules}pub fn all() -> usize {{ {calls} low::plain() * 1000 }}\n"));
        p.write("app/src/main.rs", APP);
        p
    }
    fn write(&self, file: &str, text: &str) {
        let f = self.root.join(file);
        fs::create_dir_all(f.parent().unwrap()).unwrap();
        fs::write(f, text).unwrap();
    }
    fn change(&self, file: &str, from: &str, to: &str) {
        let t = fs::read_to_string(self.root.join(file)).unwrap();
        assert_eq!(t.matches(from).count(), 1, "{from}");
        std::thread::sleep(std::time::Duration::from_millis(20));
        self.write(file, &t.replace(from, to));
    }
    /// What the program prints, and what the linker said when it worked in place.
    fn build(&self, target: &str, tool: bool) -> (String, String) {
        let times = self.root.join("times");
        let link = self.root.join("times.link");
        let _ = fs::remove_file(&link);
        let mut c = Command::new(env!("CARGO"));
        c.args(["build", "--offline"]).current_dir(&self.root).env("CARGO_TARGET_DIR", self.root.join(target)).env("RAVUST_TIMES", &times);
        c.env("RUSTC_WRAPPER", if tool { env!("CARGO_BIN_EXE_ravust") } else { "" }).env("RAVUST_COLD_DIR", self.root.join("store")).env("RAVUST_INPLACE", "now").env("RAVUST_ONCE", "0").env("RAVUST_NO_SAME", "1").env("RAVUST_COLD_PACK", "later").env_remove("RUSTC_WORKSPACE_WRAPPER").env_remove("RUSTFLAGS");
        let o = c.output().unwrap();
        assert!(o.status.success(), "{:?} in {target}: {}{}", o.status, String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr));
        let said = String::from_utf8_lossy(&fs::read(&link).unwrap_or_default()).into_owned();
        // What a link in place needs is made after the build.
        if tool { assert!(Command::new(env!("CARGO_BIN_EXE_ravust")).arg("tidy-store").arg(self.root.join("store")).env("RAVUST_INPLACE", "now").status().unwrap().success()); }
        let run = Command::new(self.root.join(target).join("debug/app.exe")).output().unwrap();
        assert!(run.status.success(), "the program ended with {:?}", run.status);
        (String::from_utf8(run.stdout).unwrap(), said)
    }
    fn unit(&self, name: &str) -> PathBuf {
        fs::read_dir(self.root.join("with/debug/.ravust")).unwrap().map(|e| e.unwrap().path()).find(|d| d.file_name().unwrap().to_string_lossy().starts_with(&format!("{name}-"))).unwrap()
    }
}

/// The numbers in the linker's first line, in every language in this order: new modules, changed ones, all.
fn modules(said: &str) -> [usize; 3] {
    let line = said.lines().next().unwrap_or_default();
    let n: Vec<usize> = line.split(|c: char| !c.is_ascii_digit()).filter_map(|w| w.parse().ok()).collect();
    n.try_into().unwrap_or_else(|_| panic!("the linker did not work in place:\n{said}"))
}

/// The lines of a backtrace that name files of the project.
fn own_lines(out: &str) -> Vec<String> { out.lines().filter(|l| l.contains(".rs:") && !l.contains("rustc")).map(|l| l.trim().to_owned()).collect() }

/// A crate that is kept gets a new time in every build. The linker must not take its objects for new ones.
#[test]
fn only_the_changed_objects_are_linked_again() {
    let p = Project::new("link-changed");
    p.build("with", true);
    // The first link in place makes the files the next one works on.
    p.change("low/src/lib.rs", "-> usize { 1 }", "-> usize { 2 }");
    p.build("with", true);
    for n in [3, 4] {
        p.change("low/src/lib.rs", &format!("-> usize {{ {} }}", n - 1), &format!("-> usize {{ {n} }}"));
        let (out, said) = p.build("with", true);
        assert_eq!(out.lines().next().unwrap().parse::<usize>().unwrap() / 1000, n);
        let [new, changed, all] = modules(&said);
        assert!(new == 0 && (1..=3).contains(&changed) && all > 60, "{said}");
    }
    // New metadata below: the numbers in the library of `middle` follow, its objects stay.
    p.change("low/src/lib.rs", "v.first().copied()", "v.last().copied()");
    p.build("with", true);
    p.change("low/src/lib.rs", "-> usize { 4 }", "-> usize { 5 }");
    let (_, said) = p.build("with", true);
    let [new, changed, _] = modules(&said);
    assert!(new == 0 && changed <= 3, "{said}");
}

/// A function that moved and grew is found under its new lines, in a program that was only patched.
#[test]
fn backtraces_show_the_lines_of_now() {
    let p = Project::new("link-lines");
    p.build("with", true);
    p.change("app/src/main.rs", "fn main() {", "fn main() {\n    let _ = 1;\n");
    p.build("with", true);
    p.change("low/src/lib.rs", "-> usize { 1 }", "-> usize {\n\n\n    2\n}");
    p.change("low/src/lib.rs", "-> String { std", "-> String {\n    let _x = plain();\n\n    std");
    let (with, said) = p.build("with", true);
    let (without, _) = p.build("without", false);
    modules(&said);
    assert_eq!(own_lines(&with), own_lines(&without));
    assert!(own_lines(&with).iter().any(|l| l.contains("low\\src\\lib.rs:9")), "{with}");
}

/// The linker was stopped in the middle of its work: what it left must not reach the program.
#[test]
fn a_link_that_was_cut_off_is_not_continued() {
    let p = Project::new("link-cut");
    p.build("with", true);
    p.change("low/src/lib.rs", "-> usize { 1 }", "-> usize { 2 }");
    p.build("with", true);
    let work = p.unit("app").join("inplace");
    let exe = work.join("app.exe");
    // Between two builds the program lies only where cargo wants it. While the linker works, a copy is here.
    let whole = p.unit("app").join("app.exe");
    let time = fs::metadata(&whole).unwrap().modified().unwrap();
    let mut b = fs::read(&whole).unwrap();
    // Half written: every text of the program is another one.
    let text = b"library/std";
    let places: Vec<usize> = b.windows(text.len()).enumerate().filter(|(_, w)| *w == text).map(|(i, _)| i).collect();
    assert!(!places.is_empty());
    for i in places { b[i] = b'#'; }
    fs::write(&exe, b).unwrap();
    fs::File::options().write(true).open(&exe).unwrap().set_modified(time).unwrap();
    fs::write(work.join("busy"), b"").unwrap();
    p.change("low/src/lib.rs", "-> usize { 2 }", "-> usize { 3 }");
    let (out, _) = p.build("with", true);
    assert_eq!(out.lines().next().unwrap().parse::<usize>().unwrap() / 1000, 3);
    let made = fs::read(p.root.join("with/debug/app.exe")).unwrap();
    assert!(!made.windows(text.len()).any(|w| w == b"#ibrary/std"), "the damaged program was used again");
    assert!(!work.join("busy").exists());
}

/// The program lies in the target folder once, and the linker still works in place on it. When somebody else changed it, nothing of it
/// may be used.
#[test]
fn the_program_is_kept_once() {
    let p = Project::new("link-once");
    p.build("with", true);
    for (from, to) in [("{ 1 }", "{ 2 }"), ("{ 2 }", "{ 3 }")] {
        p.change("low/src/lib.rs", &format!("-> usize {from}"), &format!("-> usize {to}"));
        let (_, said) = p.build("with", true);
        if to == "{ 3 }" { let [_, changed, all] = modules(&said); assert!(changed < all / 2, "{said}"); }
        assert!(!p.unit("app").join("inplace/app.exe").exists(), "a second copy of the program");
    }
    let exe = p.root.join("with/debug/app.exe");
    let mut b = fs::read(&exe).unwrap();
    let text = b"library/std";
    let places: Vec<usize> = b.windows(text.len()).enumerate().filter(|(_, w)| *w == text).map(|(i, _)| i).collect();
    assert!(!places.is_empty());
    for i in places { b[i] = b'#'; }
    std::thread::sleep(std::time::Duration::from_millis(20));
    // Written into the same file, as a program that signs or packs does it.
    fs::write(&exe, b).unwrap();
    p.change("low/src/lib.rs", "-> usize { 3 }", "-> usize { 4 }");
    let (out, _) = p.build("with", true);
    assert_eq!(out.lines().next().unwrap().parse::<usize>().unwrap() / 1000, 4);
    assert!(!fs::read(&exe).unwrap().windows(text.len()).any(|w| w == b"#ibrary/std"), "the changed program was used");
}

/// A shared library changed, which the linker cannot see by its time. The program of the last link lies in cargo's folder, and it must not
/// be fetched from there and patched.
#[test]
fn a_changed_shared_library_starts_from_nothing() {
    let p = Project::new("link-shared");
    p.build("with", true);
    for n in [2, 3] {
        p.change("low/src/lib.rs", &format!("-> usize {{ {} }}", n - 1), &format!("-> usize {{ {n} }}"));
        let (_, said) = p.build("with", true);
        if n == 3 { assert!(!said.contains("Pass 1:"), "{said}"); }
    }
    // The list of these libraries at the last link says something else than now.
    fs::write(p.unit("app").join("inplace/shared"), "libother.rlib (1, 1)\n").unwrap();
    p.change("low/src/lib.rs", "-> usize { 3 }", "-> usize { 4 }");
    let (out, said) = p.build("with", true);
    assert!(said.contains("Pass 1:"), "the old program was patched:\n{said}");
    assert_eq!(out.lines().next().unwrap().parse::<usize>().unwrap() / 1000, 4);
}

/// The program that was patched many times against one the same linker made from nothing: the same answers, also after code went away.
#[test]
fn a_patched_program_does_the_same() {
    let p = Project::new("link-same");
    p.build("with", true);
    let mut patched = 0;
    for (i, (from, to)) in [
        ("{ 1 }", "{ 2 }"), ("{ 2 }", "{ trace().len().min(3) }"), ("v.first().copied()", "v.iter().rev().next().copied()"), ("{ trace().len().min(3) }", "{ pick(&[4usize, 4]).unwrap_or(0) }"),
        ("{ pick(&[4usize, 4]).unwrap_or(0) }", "{ thread_local! { static T: std::cell::Cell<usize> = const { std::cell::Cell::new(5) }; } T.with(|t| t.get()) }"),
        ("{ thread_local! { static T: std::cell::Cell<usize> = const { std::cell::Cell::new(5) }; } T.with(|t| t.get()) }", "{ std::panic::catch_unwind(|| -> usize { panic!(\"six\") }).map_or(6, |v| v) }"),
    ].into_iter().enumerate() {
        p.change("low/src/lib.rs", from, to);
        let (with, said) = p.build("with", true);
        let (without, _) = p.build("without", false);
        assert_eq!(with.lines().next(), without.lines().next(), "{to}");
        assert_eq!(own_lines(&with), own_lines(&without), "{to}");
        // `Pass 1` belongs to a link from nothing. The linker asks for one itself when a symbol went away.
        if i > 0 && modules(&said)[2] > 60 && !said.contains("Pass 1:") { patched += 1; }
    }
    assert!(patched >= 4, "only {patched} times in place");
}

/// Functions come and go, in the program and in a library, and one moves into a new object while its caller stays as it is. All that
/// changes the number of objects, and the linker still has to work in place.
#[test]
fn objects_that_come_and_go() {
    let p = Project::new("link-slots");
    let low = |rest: &str| format!("{LOW}pub mod caller {{ unsafe extern \"C\" {{ fn moving(x: usize) -> usize; }} #[inline(never)] pub fn call(x: usize) -> usize {{ unsafe {{ moving(x) }} }} }}\n{rest}");
    let here = "pub mod one { pub fn some() -> usize { 1 } #[unsafe(no_mangle)] pub extern \"C\" fn moving(x: usize) -> usize { x + 1 } }\n";
    let more = "pub mod one { pub fn some() -> usize { extra::f() + 1 } #[unsafe(no_mangle)] pub extern \"C\" fn moving(x: usize) -> usize { x + 1 } pub mod extra { pub fn f() -> usize { vec![1u8, 2].len() } } }\n";
    let there = "pub mod one { pub fn some() -> usize { 2 } }\npub mod two { #[unsafe(no_mangle)] pub extern \"C\" fn moving(x: usize) -> usize { x + 2 } }\n";
    let app = |rest: &str| format!("fn main() {{ println!(\"{{}} {{}} {{}} {{}}\", middle::all(), low::caller::call(1), low::one::some(), more()); println!(\"{{}}\", low::trace()); }}\n{rest}");
    let small = "fn more() -> usize { 0 }\n";
    let large = "mod a { pub fn f() -> usize { [1usize, 2].iter().map(|x| x * 2).sum() } }\nmod b { pub fn g(v: Vec<u16>) -> usize { v.into_iter().filter(|x| *x > 1).count() } }\nfn more() -> usize { a::f() + b::g(vec![1, 2, 3]) }\n";
    p.write("low/src/lib.rs", &low(here));
    p.write("app/src/main.rs", &app(small));
    p.build("with", true);
    p.change("low/src/lib.rs", "-> usize { 1 }\n#[inline(never)] pub fn trace", "-> usize { 2 }\n#[inline(never)] pub fn trace");
    p.build("with", true);
    for (what, lib, main) in [("grows", here, large), ("a new object in the library", more, large), ("and it goes", here, large), ("moves", there, large), ("shrinks", there, small), ("moves back", here, small), ("and again", there, large)] {
        std::thread::sleep(std::time::Duration::from_millis(20));
        p.write("low/src/lib.rs", &low(lib).replacen("-> usize { 1 }", "-> usize { 2 }", 1));
        p.write("app/src/main.rs", &app(main));
        let (with, said) = p.build("with", true);
        let (without, _) = p.build("without", false);
        assert_eq!(with.lines().next(), without.lines().next(), "{what}");
        assert_eq!(own_lines(&with), own_lines(&without), "{what}");
        // After the first move in a library its objects are named one by one. The linker starts from nothing for that, once.
        assert!(what == "moves" || !said.contains("Pass 1:") && modules(&said)[0] == 0, "{what}:\n{said}");
    }
}

/// A build script that is linked again keeps nothing for the linker: that would be many times the size of the script.
#[test]
fn a_build_script_leaves_nothing_for_the_linker() {
    let p = Project::new("link-script");
    p.write("app/build.rs", "fn main() { println!(\"cargo::rustc-env=SAID={}\", low::plain()); }\n");
    let t = fs::read_to_string(p.root.join("app/Cargo.toml")).unwrap();
    p.write("app/Cargo.toml", &format!("{t}\n[build-dependencies]\nlow = {{ path = \"../low\" }}\n"));
    p.build("with", true);
    for n in [2, 3, 4] {
        p.change("low/src/lib.rs", &format!("-> usize {{ {} }}", n - 1), &format!("-> usize {{ {n} }}"));
        p.build("with", true);
    }
    let log = fs::read_to_string(p.root.join("with/debug/.ravust/log")).unwrap();
    assert!(log.contains("build_script_build\tLinked\tlinked again"), "the example does not link the script again:\n{log}");
    assert!(!p.unit("build_script_build").join("inplace").exists() && p.unit("app").join("inplace").exists());
}
