//! Builds a small workspace with the tool, changes one thing at a time, and compares what the program prints with the
//! same source built from nothing without the tool.
#![allow(clippy::unwrap_used, clippy::panic, clippy::expect_used)]

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

const BASE: &str = r#"
use std::fmt::Debug;
include!(concat!(env!("OUT_DIR"), "/made.rs"));
pub const CONST: u32 = 1;
pub static STATIC: u32 = 1;
pub const TEXT: &str = include_str!("text.txt");
pub fn plain() -> u32 { 1 }
fn helper() -> u32 { 1 }
fn private_only() -> u32 { 1 }
pub fn calls_private() -> u32 { private_only() }
pub fn generic<T: Debug>(t: T) -> String { format!("{t:?} {} {}", helper(), 1) }
pub fn line_of<T>(_: T) -> u32 { line!() }
pub fn place<T>(_: T) -> u32 { std::panic::Location::caller().line() }
#[inline] pub fn inlined() -> u32 { 1 }
pub const fn length() -> usize { 1 }
pub fn closure() -> impl Fn() -> u32 { || 1 }
pub async fn later() -> u32 { 1 }
#[macro_export] macro_rules! made_by_macro { () => { 1 } }
pub trait Shape { fn sides(&self) -> u32 { 1 } fn own(&self) -> u32; }
#[derive(Debug, Default, Clone)] pub struct Size { pub a: u32 }
pub struct Bag<T>(pub T);
impl<T: Clone> Bag<T> { pub fn twice(&self) -> usize { let v = vec![self.0.clone()]; v.len() } }
pub fn dynamic() -> Box<dyn Shape> { struct_impl::make() }
mod struct_impl { pub struct A; impl super::Shape for A { fn own(&self) -> u32 { 1 } } pub fn make() -> Box<dyn super::Shape> { Box::new(A) } }
pub struct Own(pub u8);
pub fn uses_generic_code() -> usize { let mut v: Vec<Own> = Vec::new(); v.insert(0, Own(1)); v.len() }
"#;
const MIDDLE: &str = r#"
pub use base::plain;
pub struct Mine; impl base::Shape for Mine { fn own(&self) -> u32 { 1 } }
#[derive(derive::Number)] pub struct WithNumber;
pub fn all() -> Vec<String> {
    use base::Shape;
    let block_on = |f: std::pin::Pin<Box<dyn Future<Output = u32>>>| { let mut f = f; match f.as_mut().poll(&mut std::task::Context::from_waker(std::task::Waker::noop())) { std::task::Poll::Ready(v) => v, _ => 0 } };
    vec![
        format!("made {}", base::MADE), format!("const {}", base::CONST), format!("static {}", base::STATIC), format!("text {}", base::TEXT.trim()),
        format!("plain {}", base::plain()), format!("private {}", base::calls_private()), format!("generic {}", base::generic("x")), format!("inlined {}", base::inlined()),
        format!("line {}", base::line_of(1u8)), format!("place {}", base::place(1u8)),
        format!("length {}", [0u8; base::length()].len()), format!("closure {}", base::closure()()), format!("later {}", block_on(Box::pin(base::later()))),
        format!("macro {}", base::made_by_macro!()), format!("shape {} {}", Mine.sides(), base::dynamic().own()), format!("size {:?} {}", base::Size::default(), std::mem::size_of::<base::Size>()),
        format!("bag {}", base::Bag(3u16).twice()), format!("number {}", WithNumber::number()), format!("own {}", base::uses_generic_code()),
    ]
}
"#;
const APP: &str = "fn main() { for l in middle::all() { println!(\"{l}\"); } println!(\"app {}\", app()); }\nfn app() -> usize { 0 }\n";
const DERIVE: &str = "extern crate proc_macro;\n#[proc_macro_derive(Number)] pub fn number(_: proc_macro::TokenStream) -> proc_macro::TokenStream { \"impl WithNumber { pub fn number() -> u32 { 1 } }\".parse().unwrap() }\n";
const BUILD: &str = "fn main() { let v = std::fs::read_to_string(\"value.txt\").unwrap(); println!(\"cargo::rerun-if-changed=value.txt\"); println!(\"cargo::rerun-if-changed=build.rs\"); std::fs::write(std::path::Path::new(&std::env::var(\"OUT_DIR\").unwrap()).join(\"made.rs\"), format!(\"pub const MADE: u32 = {};\", v.trim())).unwrap(); }\n";

struct Project { root: PathBuf, /** Held while the test runs: a second run of the tests must not touch the same folder. */ _alone: fs::File }

impl Project {
    fn new(name: &str) -> Self {
        let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
        fs::create_dir_all(root.parent().unwrap()).unwrap();
        let alone = fs::File::create(root.with_extension("lock")).unwrap();
        alone.lock().unwrap();
        let _ = fs::remove_dir_all(&root);
        let p = Self { root, _alone: alone };
        p.write("Cargo.toml", "[workspace]\nresolver = \"3\"\nmembers = [\"base\", \"middle\", \"app\", \"derive\"]\n");
        let toml = |name: &str, rest: &str| format!("[package]\nname = \"{name}\"\nversion = \"0.1.0\"\nedition = \"2024\"\n{rest}");
        p.write("base/Cargo.toml", &toml("base", ""));
        p.write("middle/Cargo.toml", &toml("middle", "[dependencies]\nbase = { path = \"../base\" }\nderive = { path = \"../derive\" }\n"));
        p.write("app/Cargo.toml", &toml("app", "[dependencies]\nbase = { path = \"../base\" }\nmiddle = { path = \"../middle\" }\n"));
        p.write("derive/Cargo.toml", &toml("derive", "[lib]\nproc-macro = true\n"));
        for (f, t) in [("base/src/lib.rs", BASE), ("base/src/text.txt", "1"), ("base/value.txt", "1"), ("base/build.rs", BUILD), ("middle/src/lib.rs", MIDDLE), ("app/src/main.rs", APP), ("derive/src/lib.rs", DERIVE)] { p.write(f, t); }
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
        // Some file systems keep time in coarse steps.
        std::thread::sleep(std::time::Duration::from_millis(20));
        self.write(file, &t.replace(from, to));
    }
    fn cargo(&self, target: &str, tool: bool) -> (bool, String, String) { self.command("build", target, tool) }
    fn command(&self, what: &str, target: &str, tool: bool) -> (bool, String, String) {
        let log = self.root.join("ravust.log");
        let _ = fs::remove_file(&log);
        let mut c = Command::new(env!("CARGO"));
        c.args([what, "--offline"]).current_dir(&self.root).env("CARGO_TARGET_DIR", self.root.join(target)).env("RAVUST_LOG", &log);
        c.env("RUSTC_WRAPPER", if tool { env!("CARGO_BIN_EXE_ravust") } else { "" }).env("RAVUST_COLD_DIR", self.root.join("store")).env_remove("RUSTC_WORKSPACE_WRAPPER").env_remove("RUSTFLAGS");
        // This one is about the linker's work in place: not in two parts, however long a link takes here, and what it needs is made before the next edit.
        let in_place = tool && self.root.ends_with("inplace");
        if in_place { c.env("RAVUST_INPLACE", "now").env("RAVUST_ONCE", "0").env("RAVUST_COLD_PACK", "later"); }
        let o = c.output().unwrap();
        if in_place { assert!(Command::new(env!("CARGO_BIN_EXE_ravust")).arg("tidy-store").arg(self.root.join("store")).env("RAVUST_INPLACE", "now").status().unwrap().success()); }
        (o.status.success(), fs::read_to_string(&log).unwrap_or_default(), String::from_utf8_lossy(&o.stderr).into_owned())
    }
    fn output(&self, target: &str) -> String {
        let o = Command::new(self.root.join(target).join("debug").join(format!("app{}", std::env::consts::EXE_SUFFIX))).output().unwrap();
        assert!(o.status.success(), "the program ended with {:?}", o.status);
        String::from_utf8(o.stdout).unwrap()
    }
    /// Builds with the tool, and the same source from nothing without it. Returns the log and the common output.
    fn both(&self) -> (String, String) {
        let (ok, log, err) = self.cargo("with", true);
        assert!(ok, "{err}");
        let with = self.output("with");
        let _ = fs::remove_dir_all(self.root.join("without"));
        let (ok, _, err) = self.cargo("without", false);
        assert!(ok, "{err}");
        assert_eq!(with, self.output("without"), "another program than a build from nothing\n{log}");
        (log, with)
    }
}

/// (what, file, from, to, line of the output that must change, may the dependents be kept?)
const EDITS: &[(&str, &str, &str, &str, &str, bool)] = &[
    ("plain body", "base/src/lib.rs", "fn plain() -> u32 { 1 }", "fn plain() -> u32 { 2 }", "plain 2", true),
    ("private function", "base/src/lib.rs", "fn private_only() -> u32 { 1 }", "fn private_only() -> u32 { 2 }", "private 2", true),
    ("new private function above visible code", "base/src/lib.rs", "{ private_only() }\npub fn generic", "{ other(3) as u32 }\nfn other(x: u8) -> u64 { u64::from(x) }\npub fn generic", "private 3", false),
    ("private function called by a generic one", "base/src/lib.rs", "fn helper() -> u32 { 1 }", "fn helper() -> u32 { 2 }", "generic \"x\" 2 1", true),
    ("its signature", "base/src/lib.rs", "fn helper() -> u32 { 2 }", "fn helper() -> u8 { 3 }", "generic \"x\" 3 1", false),
    ("method behind dyn", "base/src/lib.rs", "for A { fn own(&self) -> u32 { 1 }", "for A { fn own(&self) -> u32 { 2 }", "shape 1 2", true),
    ("generic body", "base/src/lib.rs", "helper(), 1)", "helper(), 2)", "generic \"x\" 3 2", false),
    ("inline body", "base/src/lib.rs", "fn inlined() -> u32 { 1 }", "fn inlined() -> u32 { 2 }", "inlined 2", false),
    ("const", "base/src/lib.rs", "CONST: u32 = 1", "CONST: u32 = 2", "const 2", false),
    ("static", "base/src/lib.rs", "STATIC: u32 = 1", "STATIC: u32 = 2", "static 2", false),
    ("const fn", "base/src/lib.rs", "fn length() -> usize { 1 }", "fn length() -> usize { 2 }", "length 2", false),
    ("impl Fn", "base/src/lib.rs", "{ || 1 }", "{ || 2 }", "closure 2", false),
    ("async fn", "base/src/lib.rs", "async fn later() -> u32 { 1 }", "async fn later() -> u32 { 2 }", "later 2", false),
    ("macro", "base/src/lib.rs", "() => { 1 }", "() => { 2 }", "macro 2", false),
    ("default method", "base/src/lib.rs", "fn sides(&self) -> u32 { 1 }", "fn sides(&self) -> u32 { 2 }", "shape 2 2", false),
    ("field", "base/src/lib.rs", "pub a: u32 }", "pub a: u32, pub b: u64 }", "size Size { a: 0, b: 0 } 16", false),
    ("generic method", "base/src/lib.rs", "vec![self.0.clone()]", "vec![self.0.clone(), self.0.clone()]", "bag 2", false),
    ("included file", "base/src/text.txt", "1", "2", "text 2", false),
    ("build script input", "base/value.txt", "1", "2", "made 2", false),
    ("procedural macro", "derive/src/lib.rs", "-> u32 { 1 }", "-> u32 { 2 }", "number 2", false),
    // A line more in a hidden body moves `line!()` in the generic function below it.
    ("line above visible code", "base/src/lib.rs", "fn plain() -> u32 { 2 }", "fn plain() -> u32 {\n 3 }", "plain 3", false),
    ("line below visible code", "base/src/lib.rs", "let mut v: Vec<Own>", "\n\nlet mut v: Vec<Own>", "own 1", true),
    ("middle body", "middle/src/lib.rs", "format!(\"plain {}\"", "format!(\"Plain {}\"", "Plain 3", true),
];

#[test]
#[cfg_attr(not(windows), ignore = "not switched on there yet")]
fn every_edit_gives_the_program_of_a_full_build() {
    let p = Project::new("edits");
    p.both();
    // Twice, because dependents that began early remember the crate differently.
    p.change("base/src/lib.rs", "pub const CONST", "pub const FIRST: u32 = 1;\npub const CONST");
    p.both();
    for (what, file, from, to, line, kept) in EDITS {
        p.change(file, from, to);
        let (log, out) = p.both();
        assert!(out.lines().any(|l| l == *line), "{what}: no line {line:?} in\n{out}");
        let dependent = if file.starts_with("middle") { "app Linked" } else { "middle Lib" };
        let was_kept = log.lines().any(|l| l.starts_with(dependent) && (l.ends_with("kept") || l.ends_with("linked again")));
        assert_eq!(was_kept, *kept, "{what}:\n{log}");
        println!("{what}: {}", if was_kept { "kept" } else { "rebuilt" });
        let (_, log, _) = p.cargo("with", true);
        assert!(log.is_empty(), "{what}: a second build is not idle\n{log}");
    }
}

#[test]
#[cfg_attr(not(windows), ignore = "not switched on there yet")]
fn an_error_in_between_costs_nothing() {
    let p = Project::new("error");
    p.both();
    p.change("base/src/lib.rs", "fn plain() -> u32 { 1 }", "fn plain() -> u32 { \"no\" }");
    let (ok, _, err) = p.cargo("with", true);
    assert!(!ok && err.contains("mismatched types"), "{err}");
    p.change("base/src/lib.rs", "{ \"no\" }", "{ 2 }");
    let (log, _) = p.both();
    assert!(log.contains("middle Lib: kept") && log.contains("app Linked: linked again"), "{log}");
}

/// The base crate stops using generic functions whose machine code it had made for everybody. Crates above use some of
/// them, and a crate compiled later asks for more.
#[test]
#[cfg_attr(not(windows), ignore = "not switched on there yet")]
fn generic_code_that_went_away_is_still_there_for_others() {
    let p = Project::new("gone");
    p.both();
    p.change("base/src/lib.rs", "{ let mut v: Vec<Own> = Vec::new(); v.insert(0, Own(1)); v.len() }", "{ 7 }");
    let (log, _) = p.both();
    assert!(log.contains("interface kept"), "{log}");
    p.change("app/src/main.rs", "-> usize { 0 }", "-> usize { let mut v: Vec<base::Own> = Vec::new(); v.insert(0, base::Own(1)); v.insert(0, base::Own(2)); v.len() }");
    let (log, out) = p.both();
    assert!(out.contains("app 2") && out.contains("own 7"), "{log}{out}");
    p.change("base/src/lib.rs", "{ 7 }", "{ 8 }");
    let (log, out) = p.both();
    assert!(out.contains("own 8"), "{log}{out}");
}

/// The linker changes the program it made before. It must be the right program every time: after small changes, after one
/// that does not fit into the old place, and when the files it works on are damaged or held by somebody.
#[test]
#[cfg_attr(not(windows), ignore = "not switched on there yet")]
fn linking_in_place_gives_the_same_program() {
    let p = Project::new("inplace");
    p.both();
    let work = || fs::read_dir(p.root.join("with/debug/.ravust")).unwrap().map(|e| e.unwrap().path()).find(|d| d.file_name().unwrap().to_string_lossy().starts_with("app-")).unwrap().join("inplace");
    let in_place = || work().join("app.ilk").is_file();
    p.change("base/src/lib.rs", "pub fn plain() -> u32 { 1 }", "pub fn plain() -> u32 { 2 }");
    assert!(p.both().1.contains("plain 2") && in_place());
    p.change("base/src/lib.rs", "pub fn plain() -> u32 { 2 }", "pub fn plain() -> u32 { 3 }");
    assert!(p.both().1.contains("plain 3") && in_place());
    // The program itself, compiled by rustc.
    p.change("app/src/main.rs", "-> usize { 0 }", "-> usize { 5 }");
    assert!(p.both().1.contains("app 5") && in_place());
    // Much more code than there was.
    let many: String = (0..400).map(|i| format!("    if std::hint::black_box({i}u32) == 1000 {{ println!(\"never {i} {{}}\", String::from(\"x\").repeat({i})); }}\n")).collect();
    p.change("base/src/lib.rs", "pub fn plain() -> u32 { 3 }", &format!("pub fn plain() -> u32 {{\n{many} 4 }}"));
    assert!(p.both().1.contains("plain 4") && in_place());
    p.change("base/src/lib.rs", &many, "");
    assert!(p.both().1.contains("plain 4") && in_place());
    // Damaged files of the last link.
    for (file, n) in [("app.ilk", 5), ("app.exe", 6), ("app.pdb", 7)] {
        // The program itself lies in the crate's folder until the linker works on it again.
        let f = [work().join(file), work().with_file_name(file)].into_iter().find(|f| f.is_file()).unwrap();
        let mut b = fs::read(&f).unwrap();
        let half = b.len() / 2;
        b.truncate(half);
        b[half / 2..].fill(0x5a);
        let _ = fs::remove_file(&f);
        fs::write(&f, b).unwrap();
        p.change("base/src/lib.rs", &format!(" {} }}", n - 1), &format!(" {n} }}"));
        assert!(p.both().1.contains(&format!("plain {n}")), "{file}");
        let _ = fs::remove_file(work().join("failed"));
        p.change("app/src/main.rs", &format!("-> usize {{ {n} }}"), &format!("-> usize {{ {} }}", n + 1));
        p.both();
    }
    // Somebody holds the program open.
    p.both();
    let held = fs::File::open(work().with_file_name("app.exe")).unwrap();
    p.change("base/src/lib.rs", " 7 }", " 8 }");
    assert!(p.both().1.contains("plain 8"));
    drop(held);
}

/// A `cdylib` is always compiled, by rustc and its linker. It too must find generic code that a library no longer makes.
#[test]
fn a_dynamic_library_finds_code_that_went_away() {
    let p = Project::new("dynamic");
    p.write("Cargo.toml", "[workspace]\nresolver = \"3\"\nmembers = [\"base\", \"middle\", \"app\", \"derive\", \"plugin\"]\n");
    p.write("plugin/Cargo.toml", "[package]\nname = \"plugin\"\nversion = \"0.1.0\"\nedition = \"2024\"\n[lib]\ncrate-type = [\"cdylib\"]\n[dependencies]\nbase = { path = \"../base\" }\n");
    p.write("plugin/src/lib.rs", "#[unsafe(no_mangle)] pub extern \"C\" fn number() -> u32 { base::plain() }\n");
    p.both();
    p.change("base/src/lib.rs", "{ let mut v: Vec<Own> = Vec::new(); v.insert(0, Own(1)); v.len() }", "{ 7 }");
    p.both();
    p.change("plugin/src/lib.rs", "{ base::plain() }", "{ let mut v: Vec<base::Own> = Vec::new(); v.insert(0, base::Own(1)); v.len() as u32 }");
    p.both();
}

/// Code for another target than the one the tool can link.
#[test]
fn other_targets_are_left_to_rustc() {
    let p = Project::new("target");
    let have = Command::new("rustc").args(["--print", "target-libdir", "--target", "wasm32-unknown-unknown"]).output().unwrap();
    if !Path::new(String::from_utf8_lossy(&have.stdout).trim()).is_dir() { println!("target not installed, nothing tested"); return; }
    p.write("Cargo.toml", "[workspace]\nresolver = \"3\"\nmembers = [\"base\", \"middle\", \"app\", \"derive\"]\n[workspace.lints.rust]\n");
    p.write(".cargo/config.toml", "[build]\ntarget = \"wasm32-unknown-unknown\"\n");
    for from in ["-> u32 { 1 }", "-> u32 { 2 }"] {
        let (ok, log, err) = p.cargo("with", true);
        assert!(ok, "{log}{err}");
        assert!(p.root.join("with/wasm32-unknown-unknown/debug/app.wasm").is_file());
        p.change("base/src/lib.rs", &format!("pub fn plain() {from}"), &format!("pub fn plain() {}", if from.contains('1') { "-> u32 { 2 }" } else { "-> u32 { 3 }" }));
    }
}

/// `cargo check`: dependents are kept in the same way, and every error and warning still appears.
#[test]
#[cfg_attr(not(windows), ignore = "not switched on there yet")]
fn check_finds_the_same_errors() {
    let p = Project::new("check");
    // Metadata points into the text of an exported macro, so the crates above follow when one moves. Here it stands above the edits.
    p.change("base/src/lib.rs", "#[macro_export] macro_rules! made_by_macro { () => { 1 } }\n", "");
    p.write("base/src/lib.rs", &format!("#[macro_export] macro_rules! made_by_macro {{ () => {{ 1 }} }}\n{}", fs::read_to_string(p.root.join("base/src/lib.rs")).unwrap()));
    let check = |tool: bool| {
        let (ok, log, err) = p.command("check", if tool { "with" } else { "without" }, tool);
        // Diagnostics without cargo's own lines, whose order and times vary.
        let status = ["Checking", "Compiling", "Finished", "Blocking", "Locking"];
        let err: String = err.lines().filter(|l| !status.iter().any(|s| l.trim_start().starts_with(s))).map(|l| format!("{l}\n")).collect();
        let mut lines: Vec<String> = err.split("\n\n").filter(|b| b.starts_with("warning: ") || b.starts_with("error")).filter(|b| !b.contains("generated") && !b.contains("could not compile")).map(str::to_owned).collect();
        lines.sort();
        (ok, log, lines)
    };
    let both = || { let (a, b) = (check(true), check(false)); assert_eq!((a.0, &a.2), (b.0, &b.2), "{}", a.1); a };
    p.change("middle/src/lib.rs", "pub struct Mine;", "pub struct Mine; fn unused() {}");
    assert!(both().2.iter().any(|l| l.contains("unused")));
    p.change("base/src/lib.rs", "fn plain() -> u32 { 1 }", "fn plain() -> u32 { 2 }");
    let (ok, log, lines) = both();
    assert!(ok && log.contains("middle Check: kept") && lines.iter().any(|l| l.contains("unused")), "{log}{lines:?}");
    // An error in the crate itself, then one that only the dependent has.
    p.change("base/src/lib.rs", "fn plain() -> u32 { 2 }", "fn plain() -> u32 { \"\" }");
    assert!(!both().0);
    p.change("base/src/lib.rs", "fn plain() -> u32 { \"\" }", "fn plain() -> u32 { 2 }");
    assert!(both().1.contains("middle Check: kept"));
    p.change("base/src/lib.rs", "pub fn inlined() -> u32", "pub fn inlined(_: u8) -> u32");
    let (ok, _, lines) = both();
    assert!(!ok && lines.iter().any(|l| l.contains("this function takes 1 argument")), "{lines:?}");
    p.change("base/src/lib.rs", "pub fn inlined(_: u8) -> u32", "pub fn inlined() -> u32");
    assert!(both().0);
    // A doc comment is visible to `cargo doc`, which reads what `check` made. The crate above stays, and its page of an item that comes from
    // below has the new words.
    p.change("base/src/lib.rs", "pub fn plain() -> u32 {", "/// Documented.\npub fn plain() -> u32 {");
    let log = both().1;
    assert!(log.contains("base Check: compiled, a doc comment changed") && log.contains("middle Check: kept"), "{log}");
    let (ok, _, err) = p.command("doc", "with", true);
    assert!(ok, "{err}");
    let page = fs::read_to_string(p.root.join("with/doc/middle/fn.plain.html")).unwrap();
    assert!(page.contains("Documented."), "{page}");
}

/// What `cargo check` says about a crate above names lines of the one below as they are now.
#[test]
#[cfg_attr(not(windows), ignore = "not switched on there yet")]
fn check_names_the_lines_of_now() {
    let p = Project::new("lines-in-check");
    // Metadata points into the text of an exported macro, so the crates above follow when one moves. Here it stands above the edits.
    p.change("base/src/lib.rs", "#[macro_export] macro_rules! made_by_macro { () => { 1 } }\n", "");
    p.write("base/src/lib.rs", &format!("#[macro_export] macro_rules! made_by_macro {{ () => {{ 1 }} }}\n{}", fs::read_to_string(p.root.join("base/src/lib.rs")).unwrap()));
    let messages = |tool: bool| {
        let (ok, log, err) = p.command("check", if tool { "with" } else { "without" }, tool);
        let mut blocks: Vec<String> = err.split("\n\n").map(|b| b.lines().skip_while(|l| !l.starts_with("warning: ") && !l.starts_with("error")).map(|l| format!("{l}\n")).collect::<String>()).filter(|b| b.contains("-->")).collect();
        blocks.sort();
        (ok, log, blocks)
    };
    let both = |what: &str| { let (a, b) = (messages(true), messages(false)); assert_eq!((a.0, &a.2), (b.0, &b.2), "{what}\n{}", a.1); a };
    both("first");
    // Three times over the same path: lines come, a doc comment comes, a line goes.
    for (what, from, to) in [("two lines more", "#[inline] pub fn inlined()", "\n\n#[inline] pub fn inlined()"), ("a doc comment", "#[inline] pub fn inlined()", "/// One.\n#[inline] pub fn inlined()"), ("a line less", "\n\n/// One.\n", "\n/// One.\n")] {
        p.change("base/src/lib.rs", from, to);
        let (ok, log, _) = both(what);
        assert!(ok && log.contains("middle Check: kept") && log.contains("app Check: kept"), "{what}\n{log}");
        // In the crate right above, and in one that stands on both and reads the metadata of both.
        p.change("middle/src/lib.rs", "pub struct Mine;", "pub struct Mine; pub fn wrong() { base::inlined(1); }");
        let (ok, log, found) = both(what);
        assert!(!ok && found.iter().any(|m| m.contains("function defined here")), "{what}\n{log}{found:?}");
        p.change("middle/src/lib.rs", " pub fn wrong() { base::inlined(1); }", "");
        p.change("app/src/main.rs", "fn app() -> usize {", "fn app() -> usize { base::inlined(1); let _ = middle::plain();");
        let (ok, log, found) = both(what);
        assert!(!ok && found.iter().any(|m| m.contains("function defined here")), "{what}\n{log}{found:?}");
        p.change("app/src/main.rs", " base::inlined(1); let _ = middle::plain();", "");
        assert!(both(what).0);
    }
    // The macro itself moves: compiled, and the lines are right too.
    p.change("base/src/lib.rs", "#[macro_export] macro_rules! made_by_macro", "\n\n#[macro_export] macro_rules! made_by_macro");
    assert!(both("the macro moved").0);
    p.change("middle/src/lib.rs", "pub struct Mine;", "pub struct Mine; pub fn wrong() { base::inlined(1); }");
    assert!(!both("an error after the macro moved").0);
}

/// A warning of a crate above can show the crate below, and a kept crate says again what it said. When that place moves, it has to look anew.
#[test]
fn a_warning_that_shows_a_crate_below() {
    let p = Project::new("warning-in-check");
    let messages = |tool: bool| {
        let (ok, log, err) = p.command("check", if tool { "with" } else { "without" }, tool);
        assert!(ok, "{err}");
        let mut blocks: Vec<String> = err.split("\n\n").filter(|b| b.contains("-->")).map(|b| b.lines().skip_while(|l| !l.starts_with("warning: ")).map(|l| format!("{l}\n")).collect()).collect();
        blocks.sort();
        (log, blocks)
    };
    // The warning shows where the constant stands.
    p.change("base/src/lib.rs", "#[macro_export] macro_rules! made_by_macro", "pub const PAIR: [u8; 2] = [1, 2];\n#[macro_export] macro_rules! made_by_macro");
    p.change("app/src/main.rs", "fn app() -> usize {", "fn app() -> usize { base::PAIR[0] = 5;");
    let shown = messages(true).1;
    assert_eq!(shown, messages(false).1);
    assert!(shown.iter().any(|m| m.contains("base")), "the example shows nothing of the crate below: {shown:?}");
    p.change("base/src/lib.rs", "pub const PAIR", "\n\npub const PAIR");
    let (log, now) = messages(true);
    assert_eq!(now, messages(false).1, "{log}");
    assert_ne!(now, shown);
}

/// Only the crates that contain a changed generic body are compiled again. The others stay, and a crate that is compiled
/// afterwards must still accept all of them together.
#[test]
#[cfg_attr(not(windows), ignore = "not switched on there yet")]
fn only_users_of_a_changed_body_are_compiled() {
    let p = Project::new("users");
    p.write("Cargo.toml", "[workspace]\nresolver = \"3\"\nmembers = [\"base\", \"middle\", \"app\", \"derive\", \"side\", \"over\"]\n");
    p.write("side/Cargo.toml", "[package]\nname = \"side\"\nversion = \"0.1.0\"\nedition = \"2024\"\n[dependencies]\nbase = { path = \"../base\" }\n");
    // Its own generic function calls one of `base`, but nothing here compiles either of them.
    p.write("side/src/lib.rs", "pub fn number() -> u32 { base::plain() }\npub struct Holds(pub base::Size);\npub fn passes_on<T: std::fmt::Debug>(t: T) -> String { base::generic(t) }\n");
    p.write("over/Cargo.toml", "[package]\nname = \"over\"\nversion = \"0.1.0\"\nedition = \"2024\"\n[dependencies]\nside = { path = \"../side\" }\n");
    p.write("over/src/lib.rs", "pub fn number() -> u32 { side::number() + 1 }\n");
    p.write("app/Cargo.toml", "[package]\nname = \"app\"\nversion = \"0.1.0\"\nedition = \"2024\"\n[dependencies]\nbase = { path = \"../base\" }\nmiddle = { path = \"../middle\" }\nside = { path = \"../side\" }\nover = { path = \"../over\" }\n");
    p.change("app/src/main.rs", "-> usize { 0 }", "-> usize { let s = side::Holds(base::Size::default()); over::number() as usize + side::passes_on(5).len() + s.0.a as usize }");
    // The exported macro stands above everything that changes, except one function.
    let made = "#[macro_export] macro_rules! made_by_macro { () => { 1 } }\n";
    p.change("base/src/lib.rs", made, "");
    p.change("base/src/lib.rs", "pub const CONST", &format!("pub fn early<T>(_: T) -> u32 {{ 1 }}\n{made}pub const CONST"));
    p.both();
    p.change("base/src/lib.rs", "pub const CONST", "pub const FIRST: u32 = 1;\npub const CONST");
    p.both();
    let says = |log: &str, start: &str, end: &str| log.lines().any(|l| l.starts_with(start) && l.contains(end));

    p.change("base/src/lib.rs", "helper(), 1)", "helper(), 222)");
    let (log, out) = p.both();
    assert!(out.contains("generic \"x\" 1 222") && says(&log, "base Lib", "crates use it"), "{log}{out}");
    assert!(says(&log, "side Lib", "kept") && says(&log, "over Lib", "kept") && says(&log, "middle Lib", "it contains code that changed below") && says(&log, "app Linked", "compiled"), "{log}");
    // A crate above both of them is compiled by rustc against new, renewed and kept metadata.
    p.change("app/src/main.rs", "fn app() -> usize {", "fn app() -> usize { let _more = middle::plain() + side::number();");
    p.both();
    p.change("over/src/lib.rs", "+ 1", "+ 2");
    p.both();
    // Now `side` itself, whose metadata carries the hash that was written in.
    p.change("side/src/lib.rs", "{ base::plain() }", "{ base::plain() + base::inlined() }");
    p.both();
    // The same line, but the macro below stands one byte further on.
    p.change("base/src/lib.rs", "(_: T) -> u32 { 1 }\n#[macro", "(_: T) -> u32 { 10 }\n#[macro");
    let (log, _) = p.both();
    assert!(says(&log, "base Lib", "an exported macro stands elsewhere") && !says(&log, "side Lib", "kept"), "{log}");
    // A line above visible code: only its users.
    p.change("base/src/lib.rs", "pub fn plain() -> u32 { 1 }", "pub fn plain() -> u32 {\n 1 }");
    let (log, _) = p.both();
    assert!(says(&log, "base Lib", "visible code moved") && says(&log, "over Lib", "kept") && says(&log, "middle Lib", "it contains code"), "{log}");
    // A default method; and a closure more, which gives other numbers to the definitions behind it.
    p.change("base/src/lib.rs", "fn sides(&self) -> u32 { 1 }", "fn sides(&self) -> u32 { 5 }");
    let (log, out) = p.both();
    assert!(out.contains("shape 5 1") && says(&log, "over Lib", "kept"), "{log}{out}");
    p.change("base/src/lib.rs", "let v = vec![self.0.clone()]; v.len()", "let v = vec![self.0.clone()]; let f = |x: usize| x + 6; f(v.len())");
    let (log, out) = p.both();
    assert!(out.contains("bag 7") && says(&log, "base Lib", "with other definitions") && !says(&log, "side Lib", "kept"), "{log}{out}");
    p.change("base/src/lib.rs", "x + 6", "x + 7");
    let (log, out) = p.both();
    assert!(out.contains("bag 8") && says(&log, "side Lib", "kept"), "{log}{out}");
    // An error in a crate that has to follow must not make it forget that.
    p.change("base/src/lib.rs", "x + 7", "x + 8");
    p.change("middle/src/lib.rs", "pub use base::plain;", "pub use base::plain; fn broken() -> u8 { \"\" }");
    assert!(!p.cargo("with", true).0);
    p.change("middle/src/lib.rs", " fn broken() -> u8 { \"\" }", "");
    assert!(p.both().1.contains("bag 9"));
}

/// A crate that is optimised, or has no debug information, shows no trace of a small function it took over from another.
#[test]
fn a_crate_without_traces_is_compiled_again() {
    for (name, profile) in [("folded", "opt-level = 3"), ("silent", "debug = false"), ("both", "opt-level = 3\ndebug = false")] {
        let p = Project::new(name);
        p.write("Cargo.toml", &format!("[workspace]\nresolver = \"3\"\nmembers = [\"base\", \"side\", \"app\"]\n[profile.dev.package.side]\n{profile}\n"));
        p.write("base/Cargo.toml", "[package]\nname = \"base\"\nversion = \"0.1.0\"\nedition = \"2024\"\n");
        p.write("base/src/lib.rs", "#[inline] pub fn small() -> u32 { 1 }\npub fn made<T: Default>(_: T) -> u32 { 1 }\npub fn plain() -> u32 { 1 }\n");
        p.write("side/Cargo.toml", "[package]\nname = \"side\"\nversion = \"0.1.0\"\nedition = \"2024\"\n[dependencies]\nbase = { path = \"../base\" }\n");
        p.write("side/src/lib.rs", "pub fn number() -> u32 { base::small() * 100 + base::made(0u8) * 10 + base::plain() }\n");
        p.write("app/Cargo.toml", "[package]\nname = \"app\"\nversion = \"0.1.0\"\nedition = \"2024\"\n[dependencies]\nside = { path = \"../side\" }\n");
        p.write("app/src/main.rs", "fn main() { println!(\"{}\", side::number()); }\n");
        p.both();
        for (from, to, out) in [("small() -> u32 { 1", "small() -> u32 { 2", "211"), ("(_: T) -> u32 { 1", "(_: T) -> u32 { 3", "231"), ("plain() -> u32 { 1", "plain() -> u32 { 4", "234")] {
            p.change("base/src/lib.rs", from, to);
            let (log, said) = p.both();
            assert!(said.contains(out), "{name}: {log}{said}");
        }
    }
}

/// Code that moved while nobody used it: a crate that starts to use it later must see the new lines.
#[test]
fn code_used_after_it_moved_has_the_new_lines() {
    let p = Project::new("later");
    p.change("base/src/lib.rs", "pub fn plain()", "pub fn at<T>(_: T) -> u32 { line!() }\npub fn plain()");
    let (_, out) = p.both();
    let line: u32 = out.lines().find_map(|l| l.strip_prefix("line ")).unwrap().parse().unwrap();
    p.change("base/src/lib.rs", "pub fn at<T>", "// one\n// two\npub fn at<T>");
    p.both();
    p.change("app/src/main.rs", "-> usize { 0 }", "-> usize { base::at(1u8) as usize * 1000 }");
    let (log, out) = p.both();
    assert!(out.contains("app ") && line > 0, "{log}{out}");
}

/// Cargo starts a crate when the metadata of the ones below exists. A small one is finished before their machine code is.
#[test]
#[cfg_attr(not(windows), ignore = "not switched on there yet")]
fn a_crate_that_overtakes_the_one_below_still_follows_it() {
    let p = Project::new("overtaking");
    let toml = |name: &str, on: &str| format!("[package]\nname = \"{name}\"\nversion = \"0.1.0\"\nedition = \"2024\"\n[dependencies]\n{on}");
    p.write("Cargo.toml", "[workspace]\nresolver = \"3\"\nmembers = [\"base\", \"side\", \"app\"]\n");
    p.write("base/Cargo.toml", &toml("base", ""));
    let many: String = (0..3000).map(|i| format!("pub fn f{i}(a: &str) -> String {{ format!(\"{{a}} {i} {{}}\", a.len()) }}\n")).collect();
    p.write("base/src/lib.rs", &format!("pub fn made<T: Default>(_: T) -> u32 {{ 1 }}\n{many}"));
    p.write("side/Cargo.toml", &toml("side", "base = { path = \"../base\" }\n"));
    p.write("side/src/lib.rs", "pub use base;\npub struct S;\n");
    p.write("app/Cargo.toml", &toml("app", "side = { path = \"../side\" }\n"));
    p.write("app/src/main.rs", "fn main() { let _ = side::S; println!(\"{}\", side::base::made(1u8)); }\n");
    p.both();
    for (from, to) in [("{ 1 }\npub fn f0", "{ 2 }\npub fn f0"), ("{ 2 }\npub fn f0", "{ 3 }\npub fn f0")] {
        p.change("base/src/lib.rs", from, to);
        let (log, out) = p.both();
        assert!(log.contains("side Lib: kept") && out.trim() == &to[2..3], "{log}{out}");
    }
}

/// Should kept crates ever not fit together, one build fails, and the next one starts from nothing.
#[test]
#[cfg_attr(not(windows), ignore = "not switched on there yet")]
fn crates_that_do_not_fit_are_dropped() {
    let p = Project::new("unfit");
    p.both();
    let units = || fs::read_dir(p.root.join("with/debug/.ravust")).unwrap().map(|e| e.unwrap().path()).collect::<Vec<_>>();
    let out = |name: &str| PathBuf::from(units().iter().find_map(|u| u.file_name()?.to_str()?.starts_with(name).then(|| fs::read_to_string(u.join("out")).unwrap())).unwrap());
    let hash = fs::read(out("base-")).unwrap()[24..40].to_vec();
    // Damaged where nobody looks: the kept copies, with the same size and time. The outputs are put back from them.
    let kept = units().into_iter().find(|u| u.file_name().unwrap().to_str().unwrap().starts_with("middle-")).unwrap();
    for ext in ["rmeta", "rlib"] {
        let from = kept.join(out("middle-").with_extension(ext).file_name().unwrap());
        let (mut data, time) = (fs::read(&from).unwrap(), fs::metadata(&from).unwrap().modified().unwrap());
        let at: Vec<usize> = (0..data.len() - 16).filter(|i| data[*i..*i + 16] == hash[..]).collect();
        assert_eq!(at.len(), 1);
        data[at[0]] ^= 0xff;
        for f in [&from, &out("middle-").with_extension(ext)] { fs::remove_file(f).unwrap(); }
        fs::write(&from, &data).unwrap();
        fs::File::options().write(true).open(&from).unwrap().set_modified(time).unwrap();
    }
    p.change("app/src/main.rs", "-> usize { 0 }", "-> usize { 1 }");
    let (ok, _, err) = p.cargo("with", true);
    assert!(!ok && err.contains("please build again") && units().iter().all(|u| !u.is_dir()), "{err}");
    assert!(p.both().1.contains("app 1"));
}
