//! A macro in a body that nobody sees can write an `impl` that everybody sees. What it writes there must not become old.
#![allow(clippy::unwrap_used, clippy::panic, clippy::expect_used)]

mod small;
use small::{Project, toml};

const LIB: &str = "base/src/lib.rs";
/// `impl crate::S { pub const V: u32 = <what it gets>; }`, once under a name of its own and once under one that other crates use for a message.
const MAC: &str = "use proc_macro::TokenStream;\nfn write(t: TokenStream) -> TokenStream { format!(\"impl crate::S {{ pub const V: u32 = {t}; }}\").parse().unwrap() }\n#[proc_macro] pub fn value(t: TokenStream) -> TokenStream { write(t) }\n#[proc_macro] pub fn event(t: TokenStream) -> TokenStream { write(t) }\n
#[proc_macro_derive(Builder)] pub fn builder(t: TokenStream) -> TokenStream { write(format!(\"{}\", t.into_iter().next().unwrap().span().line()).parse().unwrap()) }
#[proc_macro_derive(Component)] pub fn component(_: TokenStream) -> TokenStream { write(\"crate::P\".parse().unwrap()) }
#[proc_macro_attribute] pub fn instrument(_: TokenStream, t: TokenStream) -> TokenStream { let l = t.clone().into_iter().next().unwrap().span().line(); let mut t = t; t.extend(write(format!(\"{l}\").parse().unwrap())); t }
";
const HERE: &str = "#[track_caller] const fn here() -> u32 { std::panic::Location::caller().line() }\npub struct S;\n";

/// Macros of another crate that are no program, and a function there that says where it was called.
const RULES: &str = "#[track_caller] pub const fn here() -> u32 { std::panic::Location::caller().line() }\n#[macro_export] macro_rules! place { ($t:ty) => { impl $t { pub const V: u32 = $crate::here(); } } }\n#[macro_export] macro_rules! length { ($t:ty) => { impl $t { pub const V: u32 = $crate::f::<$t>() as u32; } impl $crate::T for $t { type A = [u8; $crate::here() as usize]; } } }\n#[macro_export] macro_rules! function { ($t:ty) => { impl $t { pub const V: u32 = <$t>::v(); const fn v() -> u32 { $crate::here() } } } }\npub trait T { type A; }\npub const fn f<X: T>() -> usize { size_of::<X::A>() }\n";

fn run(cases: &[(&str, &str, &str, &str)]) {
    let mut bad = Vec::new();
    for (name, base, from, to) in cases {
        let files = [("mac/Cargo.toml", &*toml("mac", &[], "[lib]\nproc-macro = true\n")), ("mac/src/lib.rs", MAC), ("base/Cargo.toml", &*format!("{}log = {{ path = \"../other\", package = \"other\" }}\n", toml("base", &["mac", "rules", "hands", "names", "tracing"], ""))), ("rules/Cargo.toml", &*toml("rules", &[], "")), ("rules/src/lib.rs", RULES),
            ("hands/Cargo.toml", &*toml("hands", &["mac"], "")), ("hands/src/lib.rs", "pub mod inner;\npub use inner::*;\n"), ("hands/src/inner.rs", "pub use mac::*;\n"), ("names/Cargo.toml", &*toml("names", &["mac"], "")), ("names/src/lib.rs", "pub use mac::{event};\n"),
            ("tracing/Cargo.toml", &*toml("tracing", &["mac"], "")), ("tracing/src/lib.rs", "pub use mac::event;\n"), ("other/Cargo.toml", &*toml("other", &["mac"], "")), ("other/src/lib.rs", "pub use mac::event;\n")];
        let p = Project::new(&format!("bodies, {name}"), "a", &format!("{HERE}{base}"), "pub fn show() -> String { base::S::V.to_string() }", &files);
        let (first, wrong) = p.both();
        assert!(wrong.is_none(), "{name}: {wrong:?}");
        p.change(LIB, from, to);
        let (second, wrong) = p.both();
        assert_ne!(first, second, "{name}: the edit does nothing, so the case shows nothing");
        if let Some(w) = wrong { bad.push(format!("{name}: {w}")); }
    }
    assert!(bad.is_empty(), "{} are wrong\n{}", bad.len(), bad.join("\n"));
}
const MOVE: (&str, &str) = ("// here\n", "// here\n// more\n");

/// The call stands where it was, and what it names has another value.
#[test]
fn a_private_item_that_a_macro_names() {
    run(&[
        ("the place of a private constant", "pub fn a() { mac::value!(crate::P); }\n// here\nconst P: u32 = here();\n", MOVE.0, MOVE.1),
        ("the line of a private constant", "pub fn a() { mac::value!(crate::P); }\n// here\nconst P: u32 = line!();\n", MOVE.0, MOVE.1),
        ("the place of an associated constant", "pub fn a() { mac::value!(crate::Q::P); }\nstruct Q;\n// here\nimpl Q { const P: u32 = here(); }\n", MOVE.0, MOVE.1),
        ("the place of a number of an enum", "pub fn a() { mac::value!(crate::E::A as u32); }\n// here\n#[repr(u32)] enum E { A = here() }\n", MOVE.0, MOVE.1),
        ("the place in a private function", "pub fn a() { mac::value!(crate::p()); }\n// here\nconst fn p() -> u32 { here() }\n", MOVE.0, MOVE.1),
        ("a private function", "pub fn a() { mac::value!(crate::p()); }\nconst fn p() -> u32 { 7 }\n", "7", "8"),
        ("a private constant in a module", "pub fn a() { mac::value!(crate::m::P); }\nmod m {\n// here\npub const P: u32 = crate::here();\n}\n", MOVE.0, MOVE.1),
    ]);
}

/// A macro of the crate itself that writes the line of its call.
#[test]
fn an_own_macro_that_asks_for_its_line() {
    run(&[
        ("line", "macro_rules! own { () => { impl crate::S { pub const V: u32 = line!(); } } }\n// here\npub fn a() { own!(); }\n", MOVE.0, MOVE.1),
        ("one that calls another", "macro_rules! low { () => { line!() } }\nmacro_rules! own { () => { impl crate::S { pub const V: u32 = low!(); } } }\n// here\npub fn a() { own!(); }\n", MOVE.0, MOVE.1),
    ]);
}

/// The place is asked for by a function, in what the call gets or behind the macro. When the call stands in the text of a `macro_rules!`
/// macro, cargo alone keeps the old number, too: rustc takes it from its incremental state, and only a build from nothing is right. So there is
/// no such case here.
#[test]
fn a_place_that_another_crate_asks_for() {
    run(&[
        ("a call among the arguments", "// here\npub fn a() { mac::value!(crate::here()); }\n", MOVE.0, MOVE.1),
        ("a macro of the crate on the way", "macro_rules! own { () => { rules::place!(crate::S); } }\n// here\npub fn a() { own!(); }\n", MOVE.0, MOVE.1),
        ("a call outside of any function", "// here\nrules::place!(crate::S);\n", MOVE.0, MOVE.1),
        ("a value of the crate itself", "// here\nimpl S { pub const V: u32 = rules::here(); }\n", MOVE.0, MOVE.1),
    ]);
}

/// A name that other crates use for a macro which only makes an expression.
#[test]
fn a_macro_with_the_name_of_a_harmless_one() {
    run(&[
        ("by its path", "pub fn a() { mac::event!(7); }\n", "7", "8"),
        ("by its name", "use mac::event;\npub fn a() { event!(7); }\n", "7", "8"),
        ("in a function that others compile", "pub fn a<T>(_: T) { mac::event!(7); }\n", "7", "8"),
        ("outside of a function", "mac::event!(7);\n", "7", "8"),
    ]);
}

/// Derives and attributes of the project's own macros can have the names of well-known ones.
#[test]
fn a_derive_with_the_name_of_a_known_one() {
    run(&[
        ("a derive that writes its line", "// here\n#[derive(mac::Builder)] pub struct A;\n", MOVE.0, MOVE.1),
        ("a derive that names something private", "const P: u32 = 7;\n#[derive(mac::Component)] pub struct A;\n", "7", "8"),
        ("an attribute that writes its line", "// here\n#[mac::instrument] pub fn a() {}\n", MOVE.0, MOVE.1),
        ("a derive in a body", "// here\npub fn a() { #[derive(mac::Builder)] struct A; }\n", MOVE.0, MOVE.1),
    ]);
}

/// The same names, brought by a star: right from the macros, by way of a crate that hands them on, and with `#[macro_use]`.
#[test]
fn a_macro_behind_a_star() {
    run(&[
        ("a star", "use mac::*;\npub fn a() { event!(7); }\n", "7", "8"),
        ("a star in a list", "use mac::{value, *};\npub fn a() { event!(7); value!(3); }\npub struct T;\n", "value!(3); }\npub struct T;\n", "}\npub fn none() {}\n"),
        ("a star on a crate that has one", "use hands::*;\npub fn a() { event!(7); }\n", "7", "8"),
        ("a star on a crate that names it", "use names::*;\npub fn a() { event!(7); }\n", "7", "8"),
        ("a star in a module", "mod all { pub use hands::inner::*; }\nuse all::*;\npub fn a() { event!(7); }\n", "7", "8"),
        ("all of a crate", "#[macro_use] extern crate mac;\npub fn a() { event!(7); }\n", "7", "8"),
        ("a derive", "use mac::*;\n// here\n#[derive(Builder)] pub struct A;\n", MOVE.0, MOVE.1),
        ("an attribute", "use mac::*;\n// here\n#[instrument] pub fn a() {}\n", MOVE.0, MOVE.1),
    ]);
}

/// A crate of the project that has the name of a well-known one.
#[test]
fn a_crate_with_the_name_of_a_known_one() {
    run(&[
        ("by its path in tracing", "pub fn a() { tracing::event!(7); }\n", "7", "8"),
        ("by a use of tracing", "use tracing::event;\npub fn a() { event!(7); }\n", "7", "8"),
        ("by a star on tracing", "use tracing::*;\npub fn a() { event!(7); }\n", "7", "8"),
        ("under another name", "use log::event;\npub fn a() { event!(7); }\n", "7", "8"),
    ]);
}

/// A macro of another crate beside one of this crate with the same name, which makes only a number.
#[test]
fn a_macro_with_the_name_of_an_own_one() {
    run(&[
        ("by its path beside an own one", "macro_rules! value { ($t:tt) => { $t } }\npub fn a() -> u32 { mac::value!(7); value!(1) }\n", "7", "8"),
        ("its place beside an own one", "macro_rules! place { ($t:ty) => { 1 } }\n// here\npub fn a() -> u32 { rules::place!(crate::S); place!(u8) }\n", MOVE.0, MOVE.1),
    ]);
}
