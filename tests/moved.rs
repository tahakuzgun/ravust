//! Lines that move below a crate that is kept: what could make the tool write a wrong number, or none where one is due.
#![allow(clippy::unwrap_used, clippy::panic, clippy::expect_used)]

mod small;
use small::{Project, toml};

const LIB: &str = "base/src/lib.rs";
const AT: &str = "#[track_caller] pub fn at() -> u32 { std::panic::Location::caller().line() }\n";
const MORE: (&str, &str, &str) = (LIB, "// here\n", "// here\n// more\n");

struct Case<'a> { name: &'a str, base: String, show: &'a str, files: Vec<(&'a str, String)>, env: Vec<(&'static str, String)>, edit: (&'a str, &'a str, &'a str) }

fn case<'a>(name: &'a str, base: impl Into<String>, show: &'a str) -> Case<'a> { Case { name, base: base.into(), show, files: Vec::new(), env: Vec::new(), edit: MORE } }
impl<'a> Case<'a> {
    fn file(mut self, f: &'a str, t: impl Into<String>) -> Self { self.files.push((f, t.into())); self }
    /// `base` depends on this one, too.
    fn below(self, name: &str, lib: &'a str, more: &str) -> Self {
        let (toml_at, lib_at) = if name == "mac" { ("mac/Cargo.toml", "mac/src/lib.rs") } else { ("other/Cargo.toml", "other/src/lib.rs") };
        self.file("base/Cargo.toml", toml("base", &[name], "")).file(toml_at, toml(name, &[], more)).file(lib_at, lib)
    }
    fn mac(self) -> Self { self.below("mac", MAC, "[lib]\nproc-macro = true\n") }
    fn edit(mut self, file: &'a str, from: &'a str, to: &'a str) -> Self { self.edit = (file, from, to); self }
    fn env(mut self, k: &'static str, v: &str) -> Self { self.env.push((k, v.to_owned())); self }
}

/// The line of its own call, as a plain number.
const MAC: &str = "use proc_macro::{Span, TokenStream};\nfn line() -> usize { Span::call_site().line() }\n#[proc_macro] pub fn number(_: TokenStream) -> TokenStream { format!(\"{}u32\", line()).parse().unwrap() }\n#[proc_macro] pub fn own_line(_: TokenStream) -> TokenStream { format!(\"impl crate::S {{ pub const LINE: usize = {}; }}\", line()).parse().unwrap() }\n#[proc_macro_derive(Lined)] pub fn lined(t: TokenStream) -> TokenStream { let l = t.into_iter().last().unwrap().span().line(); format!(\"impl Lined {{ pub const LINE: usize = {l}; }}\").parse().unwrap() }\n#[proc_macro_attribute] pub fn tail(_: TokenStream, t: TokenStream) -> TokenStream { format!(\"{t} pub const TAIL: usize = {};\", line()).parse().unwrap() }\n";
const NAMED: &str = "#[macro_export] macro_rules! ready { ($($t:tt)*) => { line!() } }\n#[macro_export] macro_rules! matches { ($($t:tt)*) => { line!() } }\n";
const G: &str = "pub fn show() -> String { base::g(1u8).to_string() }";

fn run(cases: Vec<Case<'_>>) {
    let mut bad = Vec::new();
    for c in cases {
        let files: Vec<(&str, &str)> = c.files.iter().map(|(f, t)| (*f, t.as_str())).collect();
        let mut p = Project::new(&format!("moved, {}", c.name), "a", &c.base, c.show, &files);
        p.env = c.env;
        let (first, wrong) = p.both();
        assert!(wrong.is_none(), "{}: {wrong:?}", c.name);
        p.change(c.edit.0, c.edit.1, c.edit.2);
        let (second, wrong) = p.both();
        assert_ne!(first, second, "{}: the edit does nothing, so the case shows nothing", c.name);
        if let Some(w) = wrong { bad.push(format!("{}: {w}", c.name)); }
    }
    assert!(bad.is_empty(), "{} are wrong\n{}", bad.len(), bad.join("\n"));
}

/// A macro of another crate that has the name of one of the standard library and comes in without its name being written.
#[test]
fn macros_named_like_those_of_std() {
    run(vec![
        case("a star", "use other::*;\n// here\npub fn g<T>(_: T) -> u32 { ready!(1) }\n", G).below("other", NAMED, ""),
        case("a prelude of its own", "pub mod prelude { pub use other::ready; }\nmod user;\npub use user::g;\n", G).below("other", NAMED, "").file("base/src/user.rs", "use crate::prelude::*;\n// here\npub fn g<T>(_: T) -> u32 { ready!(1) }\n").edit("base/src/user.rs", MORE.1, MORE.2),
        case("macro_use", "#[macro_use] extern crate other;\n// here\npub fn g<T>(_: T) -> u32 { matches!(1) }\n", G).below("other", NAMED, ""),
    ]);
}

/// Since 1.88 a macro can ask for the line of what it gets.
#[test]
fn macros_that_ask_for_their_line() {
    run(vec![
        case("a macro in a constant", "// here\npub const X: u32 = mac::number!();\n", "pub fn show() -> String { base::X.to_string() }").mac(),
        case("a macro in a generic function", "// here\npub fn g<T>(_: T) -> u32 { mac::number!() }\n", G).mac(),
        case("a derive", "// here\n#[derive(mac::Lined)] pub struct Lined { pub a: u8 }\n", "pub fn show() -> String { base::Lined::LINE.to_string() }").mac(),
        case("an attribute", "// here\n#[mac::tail] pub fn a() { }\n", "pub fn show() -> String { base::TAIL.to_string() }").mac(),
        case("a macro in a body nobody sees", "pub struct S;\n// here\npub fn a() { mac::own_line!(); }\n", "pub fn show() -> String { base::S::LINE.to_string() }").mac(),
        case("a derive on something handed on", "macro_rules! m { ($($t:tt)*) => { $($t)* } }\nm! {\n// here\n#[derive(mac::Lined)] pub struct Lined { pub a: u8 }\n}\n", "pub fn show() -> String { base::Lined::LINE.to_string() }").mac(),
        case("a line more inside of an item", "#[derive(mac::Lined)] pub struct Lined\n// here\n{ pub a: u8 }\n", "pub fn show() -> String { base::Lined::LINE.to_string() }").mac(),
        case("an attribute on a private item", "// here\n#[mac::tail] fn a() { }\n", "pub fn show() -> String { base::TAIL.to_string() }").mac(),
    ]);
}

#[test]
fn columns() {
    run(vec![
        case("a column in a constant", "pub const X: u32 = /* here */ column!();\n", "pub fn show() -> String { base::X.to_string() }").edit(LIB, "/* here */", "/* here and there */"),
        case("a column in a generic function", "pub fn g<T>(_: T) -> u32 { /* here */ column!() }\n", G).edit(LIB, "/* here */", "/* here and there */"),
        case("the column of a place", "#[track_caller] pub fn at() -> u32 { std::panic::Location::caller().column() }\npub fn g<T>(_: T) -> u32 { /* here */ at() }\n", G).edit(LIB, "/* here */", "/* here and there */"),
    ]);
}

/// The compiler writes another name for the file than the one it was read by, or two files have names that end alike.
#[test]
fn names_of_files() {
    let g = format!("{AT}// here\npub fn g<T>(_: T) -> u32 {{ at() }}\n");
    let own = "#[track_caller] fn at() -> u32 { std::panic::Location::caller().line() }\n// 2\n// 3\npub fn show() -> String {\n    let own = at();\n    format!(\"{} {own} {}\", base::g(1u8), at())\n}\n";
    let two = "pub fn show() -> String { format!(\"{} {}\", base::g(1u8), low::g(1u8)) }\n";
    let root = "[package]\nname = \"base\"\nversion = \"0.1.0\"\nedition = \"2024\"\n[workspace]\nresolver = \"3\"\nmembers = [\"middle\", \"app\"]\ndefault-members = [\"app\"]\nexclude = [\"with\", \"without\"]\n";
    let same = |n: u32| format!("{}// here\npub fn g<T>(_: T) -> u32 {{ crate::at() + {n} }}\n", "//\n".repeat(3));
    run(vec![
        case("remapped", &*g, G).env("RUSTFLAGS", "--remap-path-prefix=base=elsewhere"),
        case("remapped to another file", &*g, own).env("RUSTFLAGS", "--remap-path-prefix=base=middle"),
        case("the crate below is the root", "", own).file("Cargo.toml", root).file("src/lib.rs", g.replace("{ at() }", "{\n\n\n\n\n\n\n at() }")).file("middle/Cargo.toml", "[package]\nname = \"middle\"\nversion = \"0.1.0\"\nedition = \"2024\"\n[dependencies]\nbase = { path = \"..\" }\n").file("app/Cargo.toml", toml("app", &["middle"], "")).edit("src/lib.rs", MORE.1, MORE.2),
        case("one folder in another", &*g, two).file("Cargo.toml", "[workspace]\nresolver = \"3\"\nmembers = [\"app\", \"base\", \"middle\", \"deep/base\"]\n").file("deep/base/Cargo.toml", toml("low", &[], "")).file("deep/base/src/lib.rs", &*g)
            .file("middle/Cargo.toml", toml("middle", &["base"], "") + "low = { path = \"../deep/base\" }\n"),
        case("only the case differs", format!("{AT}pub mod a; pub mod b;\n"), "pub fn show() -> String { format!(\"{} {}\", base::a::same::g(1u8), base::b::same::g(1u8)) }").file("base/src/a.rs", "#[path = \"Same.rs\"] pub mod same;\n").file("base/src/b.rs", "pub mod same;\n")
            .file("base/src/Same.rs", same(0)).file("base/src/b/same.rs", same(0)).edit("base/src/Same.rs", MORE.1, MORE.2),
        case("a file that is taken in", format!("{AT}include!(\"gen.rs\");\n"), G).file("base/src/gen.rs", "// here\npub fn g<T>(_: T) -> u32 { at() }\n").edit("base/src/gen.rs", MORE.1, MORE.2),
        case("a file that is taken in by its full name", format!("{AT}include!(concat!(env!(\"CARGO_MANIFEST_DIR\"), \"/gen.rs\"));\n"), G).file("base/gen.rs", "// here\npub fn g<T>(_: T) -> u32 { at() }\n").edit("base/gen.rs", MORE.1, MORE.2),
    ]);
}

/// An optimised crate holds a line as a number that no table shows. Only the crate above is optimised.
#[test]
fn a_line_in_an_optimised_crate_above() {
    let g = format!("{AT}// here\npub fn g<T>(_: T) -> u32 {{ at() }}\n#[inline(always)] pub fn i() -> u32 {{ at() }}\n");
    let show = "pub fn show() -> String { format!(\"{} {}\", base::g(1u8), base::i()) }";
    let top = |more: &str| format!("[workspace]\nresolver = \"3\"\nmembers = [\"*\"]\nexclude = [\"with\", \"without\"]\n{more}");
    run(vec![
        case("a profile for one package", &*g, show).file("Cargo.toml", top("[profile.dev.package.middle]\nopt-level = 3\n")),
        case("a profile for size", &*g, show).file("Cargo.toml", top("[profile.dev.package.middle]\nopt-level = \"s\"\n")),
        case("all but the one below", &*g, show).file("Cargo.toml", top("[profile.dev]\nopt-level = 1\n[profile.dev.package.base]\nopt-level = 0\n")),
        case("flags", &*g, show).env("RUSTFLAGS", "-O"),
        case("other flags", &*g, show).env("RUSTFLAGS", "-Copt-level=2"),
    ]);
}

/// A crate that lies outside of the workspace is named by its whole path, and that name can be another one in the object code.
#[test]
fn a_crate_outside_of_the_workspace() {
    let g = format!("{AT}// here\npub fn g<T>(_: T) -> u32 {{ at() }}\n");
    let mut bad = Vec::new();
    for (name, remapped) in [("outside", false), ("outside-remapped", true)] {
        let mut p = Project::new(name, "a", "", "pub fn show() -> String { outer::g(1u8).to_string() }", &[("../outer/Cargo.toml", &toml("outer", &[], "")), ("../outer/src/lib.rs", &g), ("middle/Cargo.toml", &(toml("middle", &[], "") + "outer = { path = \"../../outer\" }\n"))]);
        let outer = p.store.with_file_name("outer");
        if remapped { p.env.push(("CARGO_ENCODED_RUSTFLAGS", format!("--remap-path-prefix={}=elsewhere", outer.display()))); }
        let lib = "../outer/src/lib.rs";
        let line = |n: usize| g.replace("// here\n", &"// here\n".repeat(n));
        for (n, says) in [(1, "3"), (2, "4"), (5, "7")] { p.write(lib, &line(n)); p.says(says, &mut bad, &format!("{name}, {n} lines")); }
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

/// The project is opened by way of another name of its folder, in turn with the first one.
#[cfg(windows)]
#[test]
fn a_folder_with_two_names() {
    let g = format!("{AT}// here\npub fn g<T>(_: T) -> u32 {{ at() }}\n");
    let p = Project::new("two-names", "a", &g, G, &[]);
    let (mut bad, other) = (Vec::new(), p.store.with_file_name("b"));
    assert!(std::process::Command::new("cmd").args(["/c", "mklink", "/J"]).arg(&other).arg(&p.root).output().unwrap().status.success());
    let q = Project { root: other, store: p.store.clone(), env: Vec::new() };
    for (n, at) in [(1, &p), (2, &q), (4, &q), (5, &p), (3, &q), (7, &p)] {
        at.write(LIB, &g.replace("// here\n", &"// here\n".repeat(n)));
        at.says(&(n + 2).to_string(), &mut bad, &format!("{n} lines in {}", at.root.display()));
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}
