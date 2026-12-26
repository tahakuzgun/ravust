//! An edit that only moves visible code by some lines. The crates above hold machine code of it with the old line numbers; the new ones are
//! written into their finished libraries, and nothing above is compiled. Every answer here is compared with plain cargo's, panic lines included.
#![allow(clippy::unwrap_used, clippy::panic, clippy::expect_used)]
#![cfg(windows)]

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

struct Place { root: PathBuf }

/// `// 1` and `// 2` are places for more lines.
const BASE: &str = r#"
pub fn plain(x: usize) -> usize {
    // 1
    x + 1
}
pub fn generic<T: Into<usize>>(t: T) -> usize { let n = t.into(); assert!(n < 100, "too large: {n}"); n }
#[inline] pub fn small(x: usize) -> usize {
    x.checked_sub(5).expect("small")
}
pub fn each<F: Fn(usize) -> usize>(l: &[usize], f: F) -> usize { let g = |x: &usize| { let y = f(*x); y.checked_mul(2).unwrap() }; l.iter().map(g).sum() }
// 2
pub trait Named {
    fn at(&self) -> String { std::panic::Location::caller().to_string().replace('\\', "/") }
    fn pick(&self, i: usize) -> u8 { let v: Vec<u8> = vec![1; 3]; v[i] }
}
impl Named for u8 {}
"#;
const USES: &str = r#"
pub fn a(n: usize) -> usize { base::generic(n) + base::each(&[1, 2, n], |x| if x > 50 { usize::MAX } else { x }) }
pub fn b(n: usize) -> String { let _ = base::small(n); let t: Box<dyn base::Named> = Box::new(3u8); t.pick(n - 5); t.at() }
"#;
const MAIN: &str = r#"
fn main() {
    std::panic::set_hook(Box::new(|p| println!("panic at {}", p.location().unwrap().to_string().replace('\\', "/"))));
    println!("{}", plain::p());
    for n in [2, 6, 9, 60, 200] { println!("{n} {:?}", std::panic::catch_unwind(move || uses::a(n)).ok()); println!("{n} {:?}", std::panic::catch_unwind(move || uses::b(n)).ok()); }
}
"#;
/// A crate that tells where it is asked from.
const ASKS: &str = "#[track_caller] pub const fn here() -> u32 { std::panic::Location::caller().line() }\n#[macro_export] macro_rules! number { () => { line!() } }\npub struct Of<const N: usize>; impl<const N: usize> Of<N> { pub fn n() -> usize { N } }\n";

impl Place {
    /// `first` was built from nothing, and `second` has everything from the store.
    fn new(name: &str, base: &str, uses: &str) -> Self { Self::with(name, base, uses, &[]) }
    /// `more`: files in both folders, on top of the others or in their place.
    fn with(name: &str, base: &str, uses: &str, more: &[(&str, &str)]) -> Self {
        let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("first-edit-{name}"));
        let _ = fs::remove_dir_all(&root);
        let p = Self { root };
        for d in ["first", "second"] {
            p.write(&format!("{d}/Cargo.toml"), "[workspace]\nresolver = \"3\"\nmembers = [\"*\"]\nexclude = [\"target\", \"plain-target\"]\n");
            for (n, on, text) in [("asks", &[][..], ASKS), ("base", &["asks"][..], base), ("uses", &["base"], uses), ("plain", &["base"], "pub fn p() -> usize { base::plain(4) }\n"), ("app", &["uses", "plain"], MAIN)] {
                let on: String = on.iter().map(|d| format!("{d} = {{ path = \"../{d}\" }}\n")).collect();
                p.write(&format!("{d}/{n}/Cargo.toml"), &format!("[package]\nname = \"{n}\"\nversion = \"0.1.0\"\nedition = \"2024\"\n[dependencies]\n{on}"));
                p.write(&format!("{d}/{n}/src/{}.rs", if n == "app" { "main" } else { "lib" }), text);
            }
            for (f, text) in more { p.write(&format!("{d}/{f}"), text); }
        }
        p.build("first");
        let log = p.build("second");
        assert!(log.contains("base Lib: taken") && log.contains("uses Lib: taken"), "{log}");
        p
    }
    fn write(&self, file: &str, text: &str) { let f = self.root.join(file); fs::create_dir_all(f.parent().unwrap()).unwrap(); fs::write(f, text).unwrap(); }
    fn cargo(&self, at: &str, tool: bool, args: &[&str]) -> Command {
        let mut c = Command::new("cargo");
        c.args(args).arg("--offline").current_dir(self.root.join(at)).env("CARGO_TARGET_DIR", self.root.join(at).join(if tool { "target" } else { "plain-target" })).env("CARGO_INCREMENTAL", "1").env("RUSTC_WRAPPER", "").env_remove("RUSTFLAGS");
        if tool { c.env("RUSTC_WRAPPER", env!("CARGO_BIN_EXE_ravust")).env("RAVUST_COLD_DIR", self.root.join("store")).env("RAVUST_LOG", self.root.join("log")).env("RAVUST_COLD_PACK", "0"); }
        c
    }
    /// Builds with the tool, compares what the program says with plain cargo's, and gives back what happened to each crate.
    fn build(&self, at: &str) -> String {
        let _ = fs::remove_file(self.root.join("log"));
        let mut said = Vec::new();
        for tool in [true, false] {
            let o = self.cargo(at, tool, &["run", "-q"]).output().unwrap();
            assert!(o.status.success(), "{} {} {}", o.status, String::from_utf8_lossy(&o.stderr), String::from_utf8_lossy(&o.stdout));
            said.push(String::from_utf8(o.stdout).unwrap());
        }
        let log = fs::read_to_string(self.root.join("log")).unwrap_or_default();
        assert_eq!(said[0], said[1], "{log}");
        log
    }
    fn edit(&self, at: &str, text: &str) -> String { self.write(&format!("{at}/base/src/lib.rs"), text); self.build(at) }
}

fn lines_more(n: usize) -> String { BASE.replace("    // 1\n", &format!("    // 1\n{}", "\n".repeat(n))) }
fn spared(log: &str) -> bool { log.contains("base Lib: compiled") && log.contains("uses Lib: kept") && log.contains("plain Lib: kept") }
fn libraries(dir: &Path, name: &str) -> Vec<PathBuf> {
    fs::read_dir(dir).into_iter().flatten().map(|e| e.unwrap().path()).flat_map(|p| if p.is_dir() { libraries(&p, name) } else if p.extension().is_some_and(|e| e == "rlib") && p.file_name().unwrap().to_string_lossy().starts_with(name) { vec![p] } else { Vec::new() }).collect()
}

#[test]
fn a_line_more_in_the_lowest_crate() {
    let p = Place::new("line", BASE, USES);
    let kept: Vec<(PathBuf, Vec<u8>)> = libraries(&p.root.join("store/entry"), "libuses").into_iter().map(|f| (f.clone(), fs::read(f).unwrap())).collect();
    assert!(!kept.is_empty(), "the example itself is wrong");
    let log = p.edit("second", &lines_more(1));
    assert!(spared(&log), "{log}");
    // Down, up, far and back: the numbers of the last time are the ones to look for.
    for n in [3, 2, 300, 70000, 1, 0] { let log = p.edit("second", &lines_more(n)); assert!(!log.contains("uses Lib: compiled"), "{n}\n{log}"); }
    for (f, was) in kept { assert!(fs::read(&f).unwrap() == was, "a file of the store was changed"); }
    // The first folder has built everything itself.
    let log = p.edit("first", &lines_more(2));
    assert!(spared(&log), "{log}");
}

#[test]
fn the_crate_above_is_edited_afterwards() {
    let p = Place::new("above", BASE, USES);
    let log = p.edit("second", &lines_more(4));
    assert!(spared(&log), "{log}");
    // rustc must not find the old lines in what it kept from before.
    for (n, more) in [(1, "pub fn c() -> usize { base::generic(7usize) }\n"), (9, "// a line\npub fn c() -> usize { base::generic(8usize) }\n")] {
        p.write("second/uses/src/lib.rs", &format!("{USES}{more}"));
        p.build("second");
        let log = p.edit("second", &lines_more(n));
        assert!(spared(&log), "{log}");
    }
}

#[test]
fn moved_twice_before_the_crate_above_is_built() {
    let p = Place::new("twice", BASE, USES);
    for n in [1, 5, 2] {
        p.write("second/base/src/lib.rs", &lines_more(n));
        assert!(p.cargo("second", true, &["build", "-q", "-p", "base"]).status().unwrap().success());
    }
    let log = p.build("second");
    assert!(log.contains("uses Lib: kept"), "{log}");
}

/// More than lines: the crate above has to be compiled, or nobody would see the change.
#[test]
fn more_than_moved() {
    let p = Place::new("more", BASE, USES);
    let body = |n: usize, s: &str| lines_more(n).replace("x.checked_sub(5)", s);
    for (at, text) in [
        ("second", body(1, "x.checked_sub(5).filter(|_| x != 9)")),
        ("second", body(2, "\n    x.checked_sub(5)")),
        ("second", body(2, "    x.checked_sub(5)")),
        ("second", lines_more(2).replace("pub fn generic", "  pub fn generic")),
        ("second", lines_more(2).replace("// 2\n", "pub fn new() {}\n// 2\n\n")),
        ("second", lines_more(1).replace("fn at(&self)", "fn at(&self )")),
        // Another commit in the first folder in between.
        ("first", body(3, "x.checked_sub(6)")),
        ("second", body(3, "x.checked_sub(6)")),
        ("second", lines_more(0)),
    ] { p.edit(at, &text); }
}

/// Places that become a number or a text while compiling: no table shows them. Each alone, so that one that is noticed does not hide another.
#[test]
fn places_that_leave_no_trace() {
    let top = "macro_rules! at { () => { line!() } }\nmacro_rules! said { ($x:expr) => { format!(\"{} {}\", $x, line!()) } }\npub fn plain(x: usize) -> usize {\n    // 1\n    x + 1\n}\n";
    let cases = [
        ("line", "pub fn f<T>(_: T) -> u32 { line!() }", "base::f(1)"),
        ("const", "pub fn f<T>(_: T) -> u32 { const L: u32 = asks::here(); L }", "base::f(1)"),
        ("static", "pub fn f<T>(_: T) -> u32 { static L: u32 = asks::here(); L }", "base::f(1)"),
        ("length", "pub fn f<T>(_: T) -> usize { [0u8; asks::here() as usize].len() }", "base::f(1)"),
        ("block", "pub fn f<T>(_: T) -> u32 { const { std::panic::Location::caller().line() } }", "base::f(1)"),
        ("other-name", "use std::panic::Location as At; pub fn f<T>(_: T) -> u32 { const { At::caller().line() } }", "base::f(1)"),
        ("local", "pub fn f<T>(_: T) -> u32 { at!() }", "base::f(1)"),
        ("local-text", "pub fn f<T>(_: T) -> String { said!(1) }", "base::f(1)"),
        ("text", "pub fn f<T>(_: T) -> &'static str { concat!(\"event \", file!(), \":\", line!()) }", "base::f(1)"),
        ("renamed", "pub fn f<T>(_: T) -> u32 { use std::line as format; format!() }", "base::f(1)"),
        ("call", "pub fn f<T>(_: T) -> u32 { asks::here() }", "base::f(1)"),
        ("other-crate", "pub fn f<T>(_: T) -> u32 { asks::number!() }", "base::f(1)"),
        ("argument", "pub fn f<T>(_: T) -> usize { asks::Of::<{ asks::here() as usize }>::n() }", "base::f(1)"),
        ("in-trait", "pub trait P { const L: u32 = asks::here(); fn l(&self) -> u32 { Self::L } }", "{ struct Own; impl base::P for Own {} use base::P; Own.l() }"),
        ("of-type", "pub struct S<T>(pub T);\nimpl<T> S<T> { pub const L: u32 = asks::here(); pub fn l(&self) -> u32 { Self::L } }", "{ format!(\"{} {}\", base::S(1).l(), base::S::<u8>::L) }"),
        ("plain", "pub const L: u32 = asks::here();", "base::L"),
        ("a-value-like-a-place", "pub const F: &str = file!(); pub fn f<T>(_: T, i: usize) -> u8 { [1u8, 2][i] }", "{ static X: (&str, u32, u32) = (base::F, 7, 74); base::f(1, 1); format!(\"{X:?}\").replace('\\\\', \"/\") }"),
    ];
    let wrong = std::sync::Mutex::new(Vec::new());
    let one = |(name, item, call): &(&str, &str, &str)| {
        let base = format!("{top}{item}\n");
        let p = Place::new(&format!("no-trace-{name}"), &base, &format!("pub fn a(_: usize) -> String {{ {call}.to_string() }}\npub fn b(_: usize) {{}}\n"));
        for k in [1, 3] { p.edit("second", &base.replace("    // 1\n", &format!("    // 1\n{}", "\n".repeat(k)))); }
    };
    let (one, wrong) = (&one, &wrong);
    std::thread::scope(|s| for part in cases.chunks(5) { s.spawn(move || for c in part { if std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| one(c))).is_err() { wrong.lock().unwrap().push(c.0); } }); });
    assert!(wrong.lock().unwrap().is_empty(), "wrong: {wrong:?}");
}

#[test]
fn cut_off_while_the_lines_are_written() {
    let p = Place::new("cut", BASE, USES);
    for (i, cut) in ["base/renewed", "uses/lines", "uses/lines-placed", "uses/refresh", "uses/lines-kept"].into_iter().enumerate() {
        p.write("second/base/src/lib.rs", &lines_more(i + 1));
        assert!(!p.cargo("second", true, &["build", "-q"]).env("RAVUST_TEST_CUT", cut).output().unwrap().status.success(), "{cut} is never reached");
        p.build("second");
        let log = p.edit("second", &lines_more(i + 7));
        assert!(spared(&log), "{cut}\n{log}");
    }
}

/// The program is linked in place where that is possible, and has to notice that an object of the library is another one.
#[test]
fn a_program_that_was_linked_twice() {
    let p = Place::new("linked", BASE, USES);
    for n in 1..4 { p.write("second/app/src/main.rs", &format!("{MAIN}// {n}\nfn _more() -> usize {{ {n} }}\n")); p.build("second"); let log = p.edit("second", &lines_more(n * 2)); assert!(spared(&log), "{log}"); }
}

/// A macro of another crate in a body can write an `impl` that everybody sees, so the compiler's record is asked. The one that came with the
/// library is from the first folder, and what a macro of the project wrote has other answers there: they hold where the macro stands.
#[test]
fn a_macro_in_a_body_and_a_library_from_another_folder() {
    let base = format!("{BASE}#[derive(mac::Named)] pub struct S(pub u32);\npub fn calls(x: u32) -> u32 {{ let y = asks::number!(); if y == 0 {{ 1 }} else {{ x + 1 }} }}\nfn hidden() -> u32 {{ 3 }}\npub fn asks_hidden() -> u32 {{ hidden() }}\n");
    let mac = "use proc_macro::TokenStream;\n#[proc_macro_derive(Named)] pub fn named(_: TokenStream) -> TokenStream { \"const _: () = { impl Named for S { fn at(&self) -> String { format!(\\\"S{}\\\", self.0) } } };\".parse().unwrap() }\n";
    let toml = |name: &str, more: &str| format!("[package]\nname = \"{name}\"\nversion = \"0.1.0\"\nedition = \"2024\"\n{more}");
    let p = Place::with("macro-in-body", &base, &format!("{USES}pub fn s() -> String {{ use base::Named; base::S(base::calls(1)).at() }}\n"),
        &[("mac/Cargo.toml", &toml("mac", "[lib]\nproc-macro = true\n")), ("mac/src/lib.rs", mac), ("base/Cargo.toml", &toml("base", "[dependencies]\nasks = { path = \"../asks\" }\nmac = { path = \"../mac\" }\n"))]);
    let log = p.edit("second", &base.replace("{ x + 1 }", "{ x + 2 }"));
    assert!(spared(&log), "{log}");
    // The next edit is compared with the same record.
    let log = p.edit("second", &base.replace("{ x + 1 }", "{ x + 4 }").replace("{ 3 }", "{ 4 }"));
    assert!(spared(&log), "{log}");
}
