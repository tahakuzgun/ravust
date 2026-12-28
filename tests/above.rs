//! Edits that nothing above can notice must compile nothing above, and the ones beside them that can be noticed must.
#![allow(clippy::unwrap_used, clippy::panic, clippy::expect_used)]

mod small;
use small::Project;
use std::fs;

const LIB: &str = "base/src/lib.rs";
/// With this in a crate the place of a constant can matter.
const HERE: &str = "#[track_caller] pub const fn here() -> u32 { std::panic::Location::caller().line() }\n";

/// The record of the compiler is read for this release only (`RELEASE` in src/record.rs). With another one the text decides alone: the
/// programs still have to be right, and more is compiled.
fn has_record() -> bool { String::from_utf8_lossy(&std::process::Command::new("rustc").arg("-V").output().unwrap().stdout).starts_with("rustc 1.101.0 (") }

/// The crates above stay as they are, and the program is the one of a full build.
#[test]
fn edits_that_nothing_above_can_notice() {
    let show = "pub fn show() -> String { format!(\"{} {} {}\", base::X, base::first(&[7, 8]), base::here()) }";
    let base = format!("{HERE}// here\npub const X: u32 = 3;\n// there\npub fn first(x: &[u32]) -> u32 {{ x[0] }}\n");
    let user = "use crate::a::{Tr as _, One};\n#[inline] pub fn seen() -> u32 { One(1).n() }\n";
    let traits = "pub trait Tr { fn n(&self) -> u32 { 5 } } impl<T> Tr for T { }\npub struct One(pub u32); pub struct Two;\n";
    let mut bad = Vec::new();
    for (name, base, show, file, from, to) in [
        ("a comment above a constant", base.as_str(), show, LIB, "// here\n", "// here\n// and more\n"),
        ("a comment above a slice in a signature", base.as_str(), show, LIB, "// there\n", "// there\n// and more\n"),
        ("a name beside a trait without one", "mod a; pub mod user;\n", "pub fn show() -> String { base::user::seen().to_string() }", "base/src/user.rs", "One}", "One, Two}"),
    ] {
        let p = Project::new(name, "a", base, show, &[("base/src/a.rs", traits), ("base/src/user.rs", user)]);
        p.build(true);
        p.change(file, from, to);
        let (said, log) = p.build(true);
        assert_eq!(said, p.build(false).0, "{name}:\n{log}");
        if !log.contains("middle Lib: kept") { bad.push(format!("{name}:\n{log}")); }
    }
    assert!(bad.is_empty(), "{} compile what lies above\n{}", bad.len(), bad.join("\n"));
}

/// The same line above a value that holds its own place.
#[test]
fn values_that_hold_their_place() {
    let mut bad = Vec::new();
    for (name, item, show) in [
        ("a place", "#[track_caller] pub const fn at() -> &'static std::panic::Location<'static> { std::panic::Location::caller() }\npub fn z() { }\n// here\npub const X: &std::panic::Location<'static> = at();\n", "pub fn show() -> String { base::X.line().to_string() }"),
        ("the default in a trait", "// here\npub trait T { const X: u32 = here(); }\npub struct S; impl T for S { }\n", "pub fn show() -> String { <base::S as base::T>::X.to_string() }"),
        ("the length of an array", "// here\npub struct S(pub [u8; here() as usize]);\n", "pub fn show() -> String { size_of::<base::S>().to_string() }"),
        ("an argument of a type", "pub struct N<const L: u32>; impl<const L: u32> N<L> { pub const V: u32 = L; }\n// here\npub type X = N<{ here() }>;\n", "pub fn show() -> String { base::X::V.to_string() }"),
        ("the default of an argument", "pub trait V { const V: u32; }\n// here\npub struct N<const L: u32 = { here() }>; impl<const L: u32> V for N<L> { const V: u32 = L; }\n", "pub fn show() -> String { <base::N as base::V>::V.to_string() }"),
        ("a constant of a generic type", "pub struct S<T>(pub T);\n// here\nimpl<T> S<T> { pub const X: u32 = here(); }\n", "pub fn show() -> String { base::S::<u8>::X.to_string() }"),
        ("a constant that a macro of this crate gets", "macro_rules! make { ($($t:tt)*) => { $($t)* } }\nmake! {\n pub const A: u32 = 1;\n// here\n pub const X: u32 = here();\n}\n", "pub fn show() -> String { base::X.to_string() }"),
        ("a field", "// here\npub const X: (u32, [u32; 2]) = (1, [2, here()]);\n", "pub fn show() -> String { base::X.1[1].to_string() }"),
    ] {
        let p = Project::new(name, "a", &format!("{HERE}{item}"), show, &[]);
        let (first, wrong) = p.both();
        assert!(wrong.is_none(), "{name}: {wrong:?}");
        p.change(LIB, "// here\n", "// here\n// and more\n");
        let (second, wrong) = p.both();
        assert_ne!(first, second, "{name}: the edit does nothing, so the case shows nothing");
        if let Some(w) = wrong { bad.push(format!("{name}: {w}")); }
    }
    assert!(bad.is_empty(), "{} are wrong\n{}", bad.len(), bad.join("\n"));
}

/// Edits where the text finds a difference and the compiler puts the same into the metadata; and beside them the ones that look alike and
/// change the program above.
#[test]
fn what_the_compiler_puts_into_the_metadata_decides() {
    let other = "#[macro_export] macro_rules! nothing { ($($t:tt)*) => { let _ = stringify!($($t)*); } }\n#[macro_export] macro_rules! make { ($v:expr) => { impl crate::V for crate::S { const V: u32 = $v; } } }\n#[macro_export] macro_rules! held { () => { impl crate::V for u8 { const V: u32 = crate::HELD; } } }\n#[macro_export] macro_rules! reexport { ($p:path) => { pub use $p; } }\n";
    let base = "pub trait V { const V: u32; }\npub struct S;\nmod x { pub fn n() -> u32 { 1 } } mod y { pub fn n() -> u32 { 2 } }\n/* In the root it could write a star, and then every private name there counts. */ pub mod out { other::reexport!(crate::x::n); }\npub fn a() -> u32 { other::nothing!(one); BASE as u32 }\npub fn b() { other::make!(4); other::held!(); }\nconst HELD: u32 = 1;\n#[derive(Default)] pub struct Field { a: u8 }\nfn q(x: u32) -> u32 { x }\npub fn c() -> u32 { q(1) }\nconst BASE: u32 = 4;\nstruct Alone(u32);\npub fn g<T: Copy>(_: T) -> u32 { p(3) }\nfn p(x: u32) -> u32 { x }\n";
    let show = "pub fn show() -> String { format!(\"{} {} {} {} {} {} {}\", base::a(), <base::S as base::V>::V, base::out::n(), base::g(1), base::c(), <u8 as base::V>::V, size_of::<base::Field>()) }";
    let mut bad = Vec::new();
    for (name, from, to, kept) in [
        ("the arguments of a macro in a body", "nothing!(one)", "nothing!(two)", true),
        ("a comment on a private type", "struct Alone", "/** a comment */ struct Alone", true),
        ("a private function that only a body calls", "fn q(x: u32) -> u32 { x }", "fn q(x: u64) -> u32 { x as u32 }", true),
        ("a new private function", "fn q(x", "fn new<T>(t: T) -> T { t } fn q(x", true),
        ("a private field", "Field { a: u8 }", "Field { a: u64 }", false),
        ("a private constant that a macro in a body puts into an impl", "HELD: u32 = 1", "HELD: u32 = 2", false),
        ("an import", "mod x", "use std::mem::take as _t; mod x", true),
        ("arguments that go into an impl", "make!(4)", "make!(5)", false),
        ("a macro that hands out something else", "crate::x::n", "crate::y::n", false),
        ("a private function that generic code calls", "p(3) }\nfn p(x: u32) -> u32 { x }", "p(3) }\nfn p(x: u64) -> u32 { x as u32 + 1 }", false),
    ] {
        let p = Project::new(&format!("record, {name}"), "a", base, show, &[("base/Cargo.toml", &small::toml("base", &["other"], "")), ("other/Cargo.toml", &small::toml("other", &[], "")), ("other/src/lib.rs", other)]);
        let (first, _) = p.build(true);
        p.change(LIB, from, to);
        let (said, log) = p.build(true);
        assert_eq!(said, p.build(false).0, "{name}:\n{log}");
        assert!(kept || said != first || name.contains("hands out"), "{name}: the edit does nothing");
        if log.contains("middle Lib: kept") != kept && (has_record() || !kept) { bad.push(format!("{name}:\n{log}")); }
    }
    assert!(bad.is_empty(), "{} are judged wrongly\n{}", bad.len(), bad.join("\n"));
}

/// The first edit in another folder: what the compiler said in the first one came with the library out of the store.
#[test]
#[cfg_attr(not(windows), ignore = "not switched on there yet")]
fn the_record_goes_into_another_folder() {
    let (lib, show) = ("pub fn a() -> u32 { let _ = line_of!(one); 4 }\nmacro_rules! line_of { ($a:ident) => { stringify!($a) } }\n", "pub fn show() -> String { base::a().to_string() }");
    let lib = &lib.split_inclusive('\n').rev().collect::<String>();
    let first = Project::new("record elsewhere", "a", lib, show, &[]);
    first.build(true);
    let second = Project::new("record elsewhere", "b", &lib.replace("(one)", "(two)"), show, &[]);
    let (said, log) = second.build(true);
    assert_eq!(said, "4");
    if !has_record() { return; }
    assert!(log.contains("base Lib: compiled, interface kept") && log.contains("middle Lib: taken"), "{log}");
    // And in the same folder after it was emptied.
    second.clean();
    second.build(true);
    second.change(LIB, "(two)", "(three)");
    let (_, log) = second.build(true);
    assert!(log.contains("middle Lib: kept"), "{log}");
}

/// The crate above keeps the metadata it was compiled with, and that is the kept one. When something else has it compiled days later, all
/// crates still have to fit together, and it has to find what the source says now.
#[test]
fn what_was_kept_fits_when_something_above_is_compiled_later() {
    let base = "/// one\n#[derive(Clone)] pub struct S(pub u32);\npub fn a() -> S { let _ = seen!(one); S(q(1)) }\nfn q(x: u32) -> u32 { x }\npub fn g<T>(_: T) -> u32 { 5 }\n";
    let lib = format!("macro_rules! seen {{ ($a:ident) => {{ stringify!($a) }} }}\n{base}");
    let middle = "pub fn show() -> String { base::a().0.to_string() }";
    let p = Project::new("kept, then compiled", "a", &lib, middle, &[("app/Cargo.toml", &small::toml("app", &["middle", "base"], "")), ("app/src/main.rs", "fn main() { println!(\"{} {}\", middle::show(), base::g(1)); }\n")]);
    let mut bad = Vec::new();
    p.says("1 5", &mut bad, "first");
    p.change(LIB, "fn q(x: u32) -> u32 { x }", "fn q(x: u64) -> u32 { x as u32 + 1 }");
    let (said, log) = p.build(true);
    assert!(said == "2 5" && (!has_record() || log.contains("middle Lib: kept")), "{said}\n{log}");
    for (file, from, to, says) in [
        ("middle/src/lib.rs", "base::a().0", "(base::a().0 + base::g(2))", "7 5"), ("app/src/main.rs", "base::g(1)", "base::g(1) + base::a().0", "7 7"), (LIB, "seen!(one)", "seen!(two)", "7 7"),
        (LIB, "{ 5 }", "{ 6 }", "8 8"), (LIB, "x as u32 + 1", "x as u32 + 2", "9 9"), ("middle/src/lib.rs", "base::a().0 +", "base::a().clone().0 +", "9 9"), (LIB, "pub struct S(pub u32);", "pub struct S(pub u32, u8); const _: S = S(1, 1);", ""),
    ] {
        if says.is_empty() { p.change(LIB, "S(q(1))", "S(q(1), 0)"); }
        p.change(file, from, to);
        p.says(if says.is_empty() { "9 9" } else { says }, &mut bad, to);
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

/// The outside of a library of macros says nothing about what its macros write. The record of its metadata is never asked.
#[test]
fn another_macro_with_the_same_outside_compiles_its_users() {
    let make = "use proc_macro::TokenStream;\n#[proc_macro] pub fn number(_: TokenStream) -> TokenStream { text().parse().unwrap() }\nfn text() -> &'static str { \"1\" }\n";
    let p = Project::new("a macro of another crate", "a", "pub fn a() -> u32 { make::number!() }\n", "pub fn show() -> String { base::a().to_string() }",
        &[("base/Cargo.toml", &small::toml("base", &["make"], "")), ("make/Cargo.toml", &small::toml("make", &[], "[lib]\nproc-macro = true\n")), ("make/src/lib.rs", make)]);
    assert_eq!(p.both(), ("1".to_owned(), None));
    p.change("make/src/lib.rs", "\"1\"", "\"2\"");
    assert_eq!(p.both(), ("2".to_owned(), None));
    let state = p.root.join("with/debug/.ravust");
    let with_record = std::fs::read_dir(state).unwrap().filter(|e| e.as_ref().unwrap().path().join("record").exists()).map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect::<Vec<_>>();
    assert!(with_record.iter().any(|u| u.starts_with("base-")) == has_record() && !with_record.iter().any(|u| u.starts_with("make-")), "{with_record:?}");
}
/// A macro of another crate stands in a hidden body. What it writes there is an `impl` that everybody sees, and it names a private constant.
#[test]
fn a_macro_in_a_body_names_a_private_constant() {
    let p = Project::new("macro in a body, private", "a", "pub trait V { const V: u32; }\npub struct S;\nconst BASE: u32 = 4;\npub fn a() { other::make!(); }\n", "pub fn show() -> String { <base::S as base::V>::V.to_string() }",
        &[("base/Cargo.toml", &small::toml("base", &["other"], "")), ("other/Cargo.toml", &small::toml("other", &[], "")), ("other/src/lib.rs", "#[macro_export] macro_rules! make { () => { impl crate::V for crate::S { const V: u32 = crate::BASE; } } }\n")]);
    assert_eq!(p.both(), ("4".to_owned(), None));
    p.change(LIB, "= 4", "= 8");
    assert_eq!(p.both(), ("8".to_owned(), None));
}

/// A macro of another crate stands in a hidden body. What it writes there is an `impl` that everybody sees, and it names a private constant.
#[test]
fn a_macro_in_a_body_calls_a_private_function() {
    let p = Project::new("macro in a body, function", "a", "pub trait V { fn v() -> u32; }\npub struct S<T>(pub T);\n#[inline] fn base() -> u32 { 4 }\npub fn a() { other::make!(); }\n", "pub fn show() -> String { <base::S<u8> as base::V>::v().to_string() }",
        &[("base/Cargo.toml", &small::toml("base", &["other"], "")), ("other/Cargo.toml", &small::toml("other", &[], "")), ("other/src/lib.rs", "#[macro_export] macro_rules! make { () => { impl<T> crate::V for crate::S<T> { fn v() -> u32 { crate::base() } } } }\n")]);
    assert_eq!(p.both(), ("4".to_owned(), None));
    p.change(LIB, "{ 4 }", "{ 8 }");
    assert_eq!(p.both(), ("8".to_owned(), None));
}

/// A macro in a body writes a macro that everybody can call. No answer of the compiler shows its text.
#[test]
fn a_macro_in_a_body_writes_an_exported_macro() {
    let lib = "macro_rules! make { ($v:expr) => { #[macro_export] macro_rules! val { () => { $v } } } }\npub fn a() { make!(4); }\n";
    let p = Project::new("macro in a body, macro", "a", lib, "pub fn show() -> String { base::val!().to_string() }", &[]);
    assert_eq!(p.both(), ("4".to_owned(), None));
    p.change(LIB, "make!(4)", "make!(5)");
    assert_eq!(p.both(), ("5".to_owned(), None));
}

/// Should kept crates ever not fit together under a program, that build fails, and the next one starts from nothing. On Linux rustc makes the
/// program itself, and somebody has to hear what it says.
#[test]
fn a_program_above_crates_that_do_not_fit() {
    let p = Project::new("unfit below", "a", "pub fn n() -> u32 { 1 }\n", "pub fn show() -> String { base::n().to_string() }\n", &[]);
    assert_eq!(p.both(), ("1".to_owned(), None));
    let units = || fs::read_dir(p.root.join("with/debug/.ravust")).unwrap().map(|e| e.unwrap().path()).collect::<Vec<_>>();
    let unit = |name: &str| units().into_iter().find(|u| u.file_name().unwrap().to_str().unwrap().starts_with(name)).unwrap();
    let out = |name: &str| std::path::PathBuf::from(fs::read_to_string(unit(name).join("out")).unwrap());
    let hash = fs::read(out("base-")).unwrap()[24..40].to_vec();
    // `middle` was made with another `base`, as far as its metadata says. Same size and time, in the kept copy too.
    let kept = unit("middle-");
    for ext in ["rmeta", "rlib"] {
        let shown = out("middle-").with_extension(ext);
        let from = kept.join(shown.file_name().unwrap());
        let (mut data, time) = (fs::read(&from).unwrap(), fs::metadata(&from).unwrap().modified().unwrap());
        let at: Vec<usize> = (0..data.len() - 16).filter(|i| data[*i..*i + 16] == hash[..]).collect();
        assert_eq!(at.len(), 1);
        data[at[0]] ^= 0xff;
        for f in [&from, &shown] { let _ = fs::remove_file(f); fs::write(f, &data).unwrap(); fs::File::options().write(true).open(f).unwrap().set_modified(time).unwrap(); }
    }
    p.write("app/src/main.rs", "fn main() { println!(\"{}!\", middle::show()); }\n");
    assert!(!p.succeeds(true), "the example shows nothing");
    assert!(!units().iter().any(|u| u.join("state.json").is_file()), "nothing was dropped");
    assert_eq!(p.both(), ("1!".to_owned(), None));
}
