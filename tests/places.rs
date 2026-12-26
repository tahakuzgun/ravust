//! Values that hold the line of their own call, and where such a value can stand. Each is moved by one line and compared with cargo alone.
#![allow(clippy::unwrap_used, clippy::panic, clippy::expect_used)]

mod small;
use small::Project;

const LIB: &str = "base/src/lib.rs";
const ASKS: &str = "#[track_caller] pub const fn here() -> usize { std::panic::Location::caller().line() as usize }\npub struct N<const L: usize>; impl<const L: usize> N<L> { pub const V: usize = L; }\nmacro_rules! make { ($($t:tt)*) => { $($t)* } }\n";
const SHOW: &str = "pub fn show() -> String { base::a(1u8).to_string() }";

/// (what, the library with `@` where the new line goes, what the dependent does)
fn moved(set: &str, cases: &[(&str, &str, &str)], env: &[(&'static str, &'static str)]) {
    let mut bad = Vec::new();
    for (name, lib, middle) in cases {
        let mut p = Project::new(&format!("{set}, {name}"), "a", &format!("{ASKS}{lib}"), middle, &[]);
        p.env = env.iter().map(|(k, v)| (*k, (*v).to_owned())).collect();
        let (first, wrong) = p.both();
        assert!(wrong.is_none(), "{name}: {wrong:?}");
        p.change(LIB, "/*@*/", "\n");
        let (second, wrong) = p.both();
        assert_ne!(first, second, "{name}: the edit does nothing, so the case shows nothing");
        if let Some(w) = wrong { bad.push(format!("{name}: {w}")); }
    }
    assert!(bad.is_empty(), "{} of {} are wrong\n{}", bad.len(), cases.len(), bad.join("\n"));
}

#[test]
fn inside_the_arguments_of_a_macro() {
    let e = "pub fn show() -> String { base::E.to_string() }";
    moved("macro", &[
        ("a constant", "make! {\n pub const A: usize = 1;\n/*@*/ pub const E: usize = here();\n}\n", e),
        ("a type", "make! {\n pub const A: usize = 1;\n/*@*/ pub type T = N<{ here() }>;\n}\n", "pub fn show() -> String { base::T::V.to_string() }"),
        ("an enum", "make! {\n pub enum K { A = 1,\n/*@*/ B = here() as isize }\n}\n", "pub fn show() -> String { (base::K::B as usize).to_string() }"),
        ("a constant function", "make! {\n pub const A: usize = 1;\n/*@*/ pub const fn f() -> usize { here() }\n}\n", "pub const X: usize = base::f(); pub fn show() -> String { X.to_string() }"),
    ], &[]);
}

const BODIES: &[(&str, &str, &str)] = &[
    ("length in a generic body", "/*@*/pub fn a<T>(_: T) -> usize { let y = [0u8; here()]; y.len() }\n", SHOW),
    ("const block in a generic body", "/*@*/pub fn a<T>(_: T) -> usize { const { here() } }\n", SHOW),
    ("constant in a generic body", "/*@*/pub fn a<T>(_: T) -> usize { const L: usize = here(); L }\n", SHOW),
    ("static in a generic body", "/*@*/pub fn a<T>(_: T) -> usize { static L: usize = here(); L }\n", SHOW),
    ("argument in a generic body", "/*@*/pub fn a<T>(_: T) -> usize { N::<{ here() }>::V }\n", SHOW),
    ("enum in a generic body", "/*@*/pub fn a<T>(_: T) -> usize { enum K { A = here() as isize } K::A as usize }\n", SHOW),
    ("length in an inline body", "/*@*/#[inline] pub fn a(_: u8) -> usize { [0u8; here()].len() }\n", SHOW),
    ("two lines", "pub fn a<T>(_: T) -> usize {\n/*@*/ const L: usize = here();\n L }\n", SHOW),
    ("constant two lines above", "pub fn a<T>(_: T) -> usize {\n let x = 0;\n/*@*/ const L: usize = here();\n x + L }\n", SHOW),
];
#[test]
fn inside_a_body_that_others_compile() { moved("body", BODIES, &[]); }
#[test]
fn inside_a_body_that_others_optimize() { moved("optimized", BODIES, &[("CARGO_PROFILE_DEV_OPT_LEVEL", "3")]); }
#[test]
fn inside_a_body_without_line_numbers() { moved("no lines", BODIES, &[("CARGO_PROFILE_DEV_OPT_LEVEL", "3"), ("CARGO_PROFILE_DEV_DEBUG", "0")]); }

/// `pub use dep::*` hands on `n`, and a private `n` in the same module takes it away. Nothing in this crate says `n`.
#[test]
fn a_private_name_hides_one_from_a_star() {
    let mut bad = Vec::new();
    for (name, base, to) in [("item", "/*@*/pub use dep::*;\n", "fn n() {} "), ("import", "/*@*/pub use dep::*;\n", "use std::process::id as n; "), ("beside a star", "/*@*/pub use dep::*;\n", "use dep::{m as n, inner::*}; ")] {
        let p = Project::new(&format!("hides, {name}"), "a", base, "pub fn show() -> String { base::n().to_string() }", &[("base/Cargo.toml", &small::toml("base", &["dep"], "")), ("dep/Cargo.toml", &small::toml("dep", &[], "")), ("dep/src/lib.rs", "pub fn n() -> u32 { 1 }\npub fn m() {}\npub mod inner {}\n")]);
        assert_eq!(p.both(), ("1".to_owned(), None));
        p.change(LIB, "/*@*/", to);
        let [with, without] = [true, false].map(|tool| p.succeeds(tool));
        if with != without { bad.push(format!("{name}: builds with the tool: {with}, without: {without}")); }
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

/// The other way round: a private name goes, and with it what hid the trait of the same name behind the star. The crates above that import
/// everything get that trait, and `S.m()` means something else.
#[test]
fn a_private_name_that_goes_uncovers_one_from_a_star() {
    let mut bad = Vec::new();
    for (name, base) in [("item", "pub use dep::*;\n/*@*/struct T;/*@*/\n"), ("import", "pub use dep::*;\n/*@*/use std::process::Child as T;/*@*/\n"), ("restricted", "pub use dep::*;\n/*@*/pub(crate) struct T;/*@*/\n"), ("a module further", "mod inner { pub use dep::*;\n/*@*/ struct T;/*@*/ }\npub use inner::*;\n"),
        ("by a macro", "macro_rules! out { () => { pub use dep::*; } }\nout!();\n/*@*/struct T;/*@*/\n")] {
        for goes in [true, false] {
            let part = base.split("/*@*/").nth(1).unwrap();
            let (with, without) = (base.replace("/*@*/", ""), base.replace("/*@*/", "").replace(part, ""));
            let (first, second) = if goes { (&with, &without) } else { (&without, &with) };
            let p = Project::new(&format!("uncovers, {name} {goes}"), "a", first, "use base::*; use low::*;\npub struct S; impl Low for S {} impl dep::T for S {}\npub fn show() -> String { S.m().to_string() }",
                &[("base/Cargo.toml", &small::toml("base", &["dep"], "")), ("dep/Cargo.toml", &small::toml("dep", &[], "")), ("dep/src/lib.rs", "pub trait T: Sized { fn m(self) -> u32 { 2 } }\n"),
                ("low/Cargo.toml", &small::toml("low", &[], "")), ("low/src/lib.rs", "pub trait Low { fn m(&self) -> u32 { 1 } }\n"), ("middle/Cargo.toml", &small::toml("middle", &["base", "dep", "low"], ""))]);
            let (said, wrong) = p.both();
            assert!(wrong.is_none() && said == if goes { "1" } else { "2" }, "{name}: {said} {wrong:?}");
            p.write(LIB, second);
            let (now, wrong) = p.both();
            assert_ne!(now, said, "{name}: the edit does nothing");
            if let Some(w) = wrong { bad.push(format!("{name}, {}: {w}", if goes { "goes" } else { "comes" })); }
        }
    }
    assert!(bad.is_empty(), "{} are wrong\n{}", bad.len(), bad.join("\n"));
}

/// A macro of another crate stands in a hidden body. What it writes there is an `impl` that everybody sees, and it names a private constant.
#[test]
fn a_macro_in_a_body_names_a_private_constant() {
    let p = Project::new("macro in a body", "a", "pub trait V { const V: u32; }\npub struct S;\nconst BASE: u32 = 4;\npub fn a() { other::make!(); }\n", "pub fn show() -> String { <base::S as base::V>::V.to_string() }",
        &[("base/Cargo.toml", &small::toml("base", &["other"], "")), ("other/Cargo.toml", &small::toml("other", &[], "")), ("other/src/lib.rs", "#[macro_export] macro_rules! make { () => { impl crate::V for crate::S { const V: u32 = crate::BASE; } } }\n")]);
    assert_eq!(p.both(), ("4".to_owned(), None));
    p.change(LIB, "= 4", "= 8");
    assert_eq!(p.both(), ("8".to_owned(), None));
}
