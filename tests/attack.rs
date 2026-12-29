//! Edits and projects that were built to make the tool give a wrong program. Every one of them was red once.
#![allow(clippy::unwrap_used, clippy::panic, clippy::expect_used)]

mod compiler;
mod small;
use small::{Project, toml};
use std::fs;
use std::path::Path;
use std::process::Command;

type Case<'a> = (&'a str, &'a str, &'a str, &'a [(&'a str, &'a str)], &'a [(&'a str, &'a str, &'a str)]);

/// Builds, makes the edits, builds again. All cases run, and those that give another program are named together.
fn try_all(cases: &[Case<'_>], env: &[(&'static str, &'static str)]) {
    let mut bad = Vec::new();
    for (name, base, middle, files, edits) in cases {
        let mut p = Project::new(name, "a", base, middle, files);
        p.env = env.iter().map(|(k, v)| (*k, (*v).to_owned())).collect();
        let (first, wrong) = p.both();
        assert!(wrong.is_none(), "{name}: {wrong:?}");
        for (file, from, to) in *edits { p.change(file, from, to); }
        let (second, wrong) = p.both();
        assert_ne!(first, second, "{name}: the edit does nothing, so the case shows nothing");
        if let Some(w) = wrong { bad.push(format!("{name}: {w}")); }
    }
    assert!(bad.is_empty(), "{} of {} are wrong\n{}", bad.len(), cases.len(), bad.join("\n"));
}

const LIB: &str = "base/src/lib.rs";

/// Private items that are the same text in two places, or that visible code reaches by a way the tool does not see.
#[test]
fn private_items_reach_dependents() {
    let size = "pub fn show() -> String { size_of::<base::S>().to_string() }";
    try_all(&[
        ("two constants change places", "pub mod small { const N: usize = 4; pub struct Buf(pub [u8; N]); }\npub mod big { const N: usize = 8; pub struct Buf(pub [u8; N]); }\n",
            "pub fn show() -> String { format!(\"{} {}\", size_of::<base::small::Buf>(), size_of::<base::big::Buf>()) }", &[],
            &[(LIB, "N: usize = 4", "N: usize = 9"), (LIB, "N: usize = 8", "N: usize = 4"), (LIB, "N: usize = 9", "N: usize = 8")]),
        ("one of two equal constants goes", "pub const N: usize = 9;\npub mod small { use super::*; const N: usize = 4; pub struct Buf(pub [u8; N]); }\npub mod big { const N: usize = 4; pub struct Buf(pub [u8; N]); }\n",
            "pub fn show() -> String { format!(\"{} {}\", size_of::<base::small::Buf>(), size_of::<base::big::Buf>()) }", &[], &[(LIB, "use super::*; const N: usize = 4;", "use super::*;")]),
        ("two const methods change places", "pub struct A; pub struct B;\nimpl A { const fn k() -> usize { 4 } }\nimpl B { const fn k() -> usize { 8 } }\nimpl A { pub const K: usize = Self::k(); }\nimpl B { pub const K: usize = Self::k(); }\n",
            "pub fn show() -> String { format!(\"{} {}\", base::A::K, base::B::K) }", &[], &[(LIB, "{ 4 }", "{ 9 }"), (LIB, "{ 8 }", "{ 4 }"), (LIB, "{ 9 }", "{ 8 }")]),
        ("the root file has another name", "", size, &[("base/Cargo.toml", &toml("base", &[], "[lib]\npath = \"src/engine.rs\"")), ("base/src/engine.rs", "mod shapes; pub use shapes::S;\npub(crate) const N: usize = 4;\n"), ("base/src/shapes.rs", "pub struct S(pub [u8; crate::N]);\n")],
            &[("base/src/engine.rs", "= 4", "= 8")]),
        ("an included file uses it", "const N: usize = 4;\ninclude!(\"table.rs\");\n", size, &[("base/src/table.rs", "pub struct S(pub [u8; N]);\n")], &[(LIB, "= 4", "= 8")]),
        ("the crate has a second name", "extern crate self as engine; mod shapes; pub use shapes::S;\npub(crate) const N: usize = 4;\n", size, &[("base/src/shapes.rs", "pub struct S(pub [u8; engine::N]);\n")], &[(LIB, "= 4", "= 8")]),
        ("a derive names it", "#[derive(mac::Size)] pub struct S;\nconst BASE: usize = 4;\n", "pub fn show() -> String { base::S::SIZE.to_string() }",
            &[("base/Cargo.toml", &toml("base", &["mac"], "")), ("mac/Cargo.toml", &toml("mac", &[], "[lib]\nproc-macro = true")), ("mac/src/lib.rs", "extern crate proc_macro; use proc_macro::TokenStream;\n#[proc_macro_derive(Size)] pub fn s(_: TokenStream) -> TokenStream { \"impl S { pub const SIZE: usize = BASE + 1; }\".parse().unwrap() }\n")], &[(LIB, "= 4", "= 8")]),
        ("a macro of another crate names it", "other::make!();\nconst BASE: usize = 4;\n", "pub fn show() -> String { base::SIZE.to_string() }",
            &[("base/Cargo.toml", &toml("base", &["other"], "")), ("other/Cargo.toml", &toml("other", &[], "")), ("other/src/lib.rs", "#[macro_export] macro_rules! make { () => { pub const SIZE: usize = BASE + 1; } }\n")], &[(LIB, "= 4", "= 8")]),
    ], &[]);
}

/// A macro call among the arguments of a well-known one can hold an `impl`.
#[test]
fn a_macro_inside_a_known_one_counts() {
    try_all(&[("nested", "pub trait V { const V: u32; }\npub struct S;\nmacro_rules! imp { ($v:expr) => {{ impl crate::V for crate::S { const V: u32 = $v; } 0 }} }\npub fn a() { println!(\"{}\", imp!(1)) }\n",
        "pub fn show() -> String { <base::S as base::V>::V.to_string() }", &[], &[(LIB, "imp!(1)", "imp!(2)")])], &[]);
}

/// A trait that is imported privately changes what `S.n()` means, also when its name is in capitals or stands before `::Out`.
#[test]
fn imported_traits_are_not_taken_for_types() {
    let files: &[(&str, &str)] = &[("base/src/t.rs", "pub trait SHOW { fn n(self) -> u32; } impl<T: Copy> SHOW for T { fn n(self) -> u32 { 2 } }\npub trait Show { type Out; fn n(self) -> u32; } impl<T: Copy> Show for T { type Out = u8; fn n(self) -> u32 { 2 } }\n")];
    let base = "mod t;\n#[derive(Clone, Copy)] pub struct S;\npub trait Low { fn n(&self) -> u32; } impl Low for S { fn n(&self) -> u32 { 1 } }\npub fn g<T>(_: T) -> u32 { S.n() }\n";
    try_all(&[
        ("capitals", base, "pub fn show() -> String { base::g(1).to_string() }", files, &[(LIB, "mod t;", "mod t; use t::SHOW;")]),
        ("associated type", base, "pub fn show() -> String { base::g(1).to_string() }", files, &[(LIB, "mod t;", "mod t; use t::Show; fn p() -> <S as Show>::Out { 1 }")]),
    ], &[]);
}

/// Constants hold numbers of lines and text of the source, and nothing in the machine code of a dependent says where they come from.
#[test]
fn constants_made_of_the_source_text() {
    let show = "pub fn show() -> String { base::E.to_string() }";
    try_all(&[
        ("line in a constant", "pub fn a() -> u32 {\n 1 }\npub const E: u32 = line!();\n", show, &[], &[(LIB, "{\n 1 }", "{\n\n 1 }")]),
        ("line in a constant of a type", "pub fn a() -> u32 {\n 1 }\npub struct S; impl S { pub const E: u32 = line!(); }\n", "pub fn show() -> String { base::S::E.to_string() }", &[], &[(LIB, "{\n 1 }", "{\n\n 1 }")]),
        ("line in a const fn", "pub fn a() -> u32 {\n 1 }\npub const fn id() -> u32 { line!() }\n", "const ID: u32 = base::id(); pub fn show() -> String { ID.to_string() }", &[], &[(LIB, "{\n 1 }", "{\n\n 1 }")]),
        ("line of a call in a constant", "pub fn a() -> u32 {\n 1 }\n#[track_caller] const fn here() -> u32 { std::panic::Location::caller().line() }\npub const E: u32 = here();\n", show, &[], &[(LIB, "{\n 1 }", "{\n\n 1 }")]),
        ("number of an enum", "pub fn a() -> u32 {\n 1 }\npub enum K { A = line!() as isize }\n", "pub fn show() -> String { (base::K::A as u8).to_string() }", &[], &[(LIB, "{\n 1 }", "{\n\n 1 }")]),
        ("a macro of this crate asks for its line", "macro_rules! at { () => { line!() } }\npub fn a() -> u32 {\n 1 }\npub const E: u32 = at!();\n", show, &[], &[(LIB, "{\n 1 }", "{\n\n 1 }")]),
        ("spaces in stringify", "pub const E: &str = stringify!(a+b);\n", show, &[], &[(LIB, "a+b", "a + b")]),
        ("source file as text", "pub const E: &str = include_str!(\"t.rs\");\n", show, &[("base/src/t.rs", "pub fn a() { 1; }\n")], &[("base/src/t.rs", "1;", "2;")]),
    ], &[]);
}

/// The names of source files in the machine code are not the ones the tool looks for.
#[test]
fn renamed_source_paths() {
    try_all(&[("remap", "pub fn g<T>(_: T) -> u32 { 1 }\n", "pub fn show() -> String { base::g(1).to_string() }", &[], &[(LIB, "{ 1 }", "{ 2 }")])], &[("RUSTFLAGS", "--remap-path-prefix=base\\src=/code")]);
}

/// The hidden body decides what `type IntoIter = impl Iterator` is.
#[test]
fn an_associated_type_that_a_body_defines() {
    try_all(&[("opaque", "#![feature(impl_trait_in_assoc_type)]\npub struct S; impl IntoIterator for S { type Item = u8; type IntoIter = impl Iterator<Item = u8>; fn into_iter(self) -> Self::IntoIter { vec![1u8].into_iter() } }\n",
        "pub fn show() -> String { let f = base::S.into_iter(); format!(\"{} {}\", size_of_val(&f), f.count()) }", &[], &[(LIB, "vec![1u8].into_iter()", "std::iter::once(1u8)")])], &[("RUSTC_BOOTSTRAP", "1")]);
}

const MACRO: &str = "extern crate proc_macro; use proc_macro::TokenStream;\n#[proc_macro] pub fn count(_: TokenStream) -> TokenStream { let d = std::path::Path::new(&std::env::var(\"CARGO_MANIFEST_DIR\").unwrap()).join(\"migrations\"); std::fs::read_dir(d).unwrap().count().to_string().parse().unwrap() }\n";
const COUNTS: &str = "pub fn n() -> usize { mac::count!() }\npub const N: usize = mac::count!();\n";
const SHOWS: &str = "pub fn show() -> String { format!(\"{} {}\", base::n(), base::N) }";

/// `sqlx migrate build-script` writes this build script so that a new file reaches the macro. Cargo then calls rustc, and it has to run.
#[test]
fn a_build_script_asks_for_a_new_run_of_a_macro() {
    let p = Project::new("migrations", "a", COUNTS, SHOWS, &[("base/Cargo.toml", &toml("base", &["mac"], "")), ("mac/Cargo.toml", &toml("mac", &[], "[lib]\nproc-macro = true")), ("mac/src/lib.rs", MACRO),
        ("base/build.rs", "fn main() { println!(\"cargo::rerun-if-changed=migrations\"); }\n"), ("base/migrations/1.sql", "")]);
    assert_eq!(p.both(), ("1 1".to_owned(), None));
    p.write("base/migrations/2.sql", "");
    assert_eq!(p.both(), ("2 2".to_owned(), None));
    p.write("base/migrations/3.sql", "");
    p.change(LIB, "usize { mac", "usize { 10 + mac");
    assert_eq!(p.both(), ("13 3".to_owned(), None));
}

/// What a macro reads outside its package: settings in the project's top folder, also when git ignores them, and what the source names. For a
/// macro that can open files every file of the project counts, also one that a server writes there all the time. For one that opens none it does
/// not.
#[test]
fn files_of_a_macro_outside_the_package() {
    const READS: &str = "extern crate proc_macro; use proc_macro::TokenStream;\n#[proc_macro] pub fn text(t: TokenStream) -> TokenStream { let f = std::path::Path::new(&std::env::var(\"CARGO_MANIFEST_DIR\").unwrap()).join(t.to_string().trim_matches('\"')); format!(\"{:?}\", std::fs::read_to_string(f).unwrap()).parse().unwrap() }\n#[proc_macro] pub fn setting(_: TokenStream) -> TokenStream { let f = std::path::Path::new(&std::env::var(\"CARGO_MANIFEST_DIR\").unwrap()).join(\"../.env\"); format!(\"{:?}\", std::fs::read_to_string(f).unwrap()).parse().unwrap() }\n";
    let lib = "pub fn n() -> String { format!(\"{} {} {}\", mac::text!(\"../queries/one.txt\"), mac::text!(\"../notes.log\"), mac::setting!()) }\npub fn other() -> u32 { 1 }\n";
    let members = "[workspace]\nresolver = \"3\"\nmembers = [\"base\", \"middle\", \"app\", \"mac\"]\n";
    let p = Project::new("outside", "a", lib, "pub fn show() -> String { base::n() }", &[("base/Cargo.toml", &toml("base", &["mac"], "")), ("mac/Cargo.toml", &toml("mac", &[], "[lib]\nproc-macro = true")), ("mac/src/lib.rs", READS), ("Cargo.toml", members),
        ("base/build.rs", "fn main() { println!(\"cargo::rerun-if-changed=../again\"); }\n"), ("again", "1"), ("queries/one.txt", "a"), ("notes.log", "b"), (".env", "c"), (".gitignore", ".env\n*.log\n"), ("server.out", "1")]);
    let mut shown = ["a".to_owned(), "b".to_owned(), "c".to_owned()];
    assert_eq!(p.both(), (shown.join(" "), None));
    for (i, file) in ["queries/one.txt", "notes.log", ".env"].into_iter().enumerate() {
        shown[i] = format!("new{i}");
        p.write(file, &shown[i]);
        // Cargo calls rustc when the build script asks for it.
        p.write("again", file);
        assert_eq!(p.both(), (shown.join(" "), None), "{file}");
    }
    // Cargo calls rustc for an edit. Nobody can know whether the macro made public code out of the other file, so the crates above are compiled.
    p.write("server.out", "2");
    p.change(LIB, "u32 { 1 }", "u32 { 2 }");
    let (said, log) = p.build(true);
    // On Linux rustc makes the program, and the log says nothing about it.
    assert!(["base Lib", "middle Lib", "app Linked"][..if cfg!(windows) { 3 } else { 2 }].iter().all(|c| log.contains(&format!("{c}: compiled"))) && !log.contains("interface kept"), "{log}");
    assert_eq!(said, p.build(false).0);
    // The same with a macro that opens no file: only the edit counts.
    let p = Project::new("outside, computed", "a", "pub fn n() -> String { mac::text!(\"a\").to_owned() }\npub fn other() -> u32 { 1 }\n", "pub fn show() -> String { base::n() }", &[("base/Cargo.toml", &toml("base", &["mac"], "")), ("mac/Cargo.toml", &toml("mac", &[], "[lib]\nproc-macro = true")),
        ("mac/src/lib.rs", "extern crate proc_macro; use proc_macro::TokenStream;\n#[proc_macro] pub fn text(t: TokenStream) -> TokenStream { t }\n"), ("Cargo.toml", members), ("server.out", "1")]);
    assert_eq!(p.both(), ("a".to_owned(), None));
    p.write("server.out", "2");
    p.change(LIB, "u32 { 1 }", "u32 { 2 }");
    let (_, log) = p.build(true);
    if compiler::keeps() { assert!(log.contains("base Lib: compiled, interface kept") && log.contains("middle Lib: kept"), "{log}"); }
    else { assert!(log.contains("base Lib: compiled, this version of the tool was not tested with this compiler"), "{log}"); }
}

/// A second checkout, where the macro finds another number of files. `sqlx`, `askama` and others hand their macros on from a library.
#[test]
fn another_checkout_with_other_files_for_a_macro() {
    for (name, on, lib, dir) in [("handed on", "face", COUNTS.replace("mac::", "face::"), "migrations"), ("hidden folder", "mac", COUNTS.to_owned(), ".sqlx")] {
        let make = |folder: &str| Project::new(name, folder, &lib, SHOWS, &[("base/Cargo.toml", &toml("base", &[on], "")), ("mac/Cargo.toml", &toml("mac", &[], "[lib]\nproc-macro = true")), ("mac/src/lib.rs", &MACRO.replace("migrations", dir)),
            ("face/Cargo.toml", &toml("face", &["mac"], "")), ("face/src/lib.rs", "pub use mac::*;\n"), (&format!("base/{dir}/1.sql"), "")]);
        assert_eq!(make("a").both(), ("1 1".to_owned(), None), "{name}");
        let b = make("b");
        b.write(&format!("base/{dir}/2.sql"), "");
        assert_eq!(b.both(), ("2 2".to_owned(), None), "{name}");
    }
}

/// Two archives unpacked with the time their makers have set: the same size, the same time, another content.
#[test]
fn another_checkout_with_the_same_times() {
    for (folder, n) in [("a", "1"), ("b", "2")] {
        let p = Project::new("times", folder, &format!("pub fn n() -> u32 {{ {n} }}\n"), "pub fn show() -> String { base::n().to_string() }", &[]);
        fs::File::options().write(true).open(p.root.join(LIB)).unwrap().set_modified(std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_600_000_000)).unwrap();
        assert_eq!(p.both(), (n.to_owned(), None));
    }
}

/// The folder's name goes into a number, and only the number is in the program.
#[test]
fn another_checkout_with_a_number_made_of_its_folder() {
    for folder in ["a", "longer"] {
        let p = Project::new("number", folder, "", "", &[]);
        for d in ["base", "middle", "app"] { fs::remove_dir_all(p.root.join(d)).unwrap(); }
        p.write("Cargo.toml", &format!("{}[workspace]\nmembers = [\"app\"]\ndefault-members = [\"app\"]\n", toml("base", &[], "")));
        p.write("src/lib.rs", "pub const N: usize = env!(\"CARGO_MANIFEST_DIR\").len();\n");
        p.write("app/Cargo.toml", "[package]\nname = \"app\"\nversion = \"0.1.0\"\nedition = \"2024\"\n[dependencies]\nbase = { path = \"..\" }\n");
        p.write("app/src/main.rs", "fn main() { println!(\"{}\", base::N); }\n");
        assert_eq!(p.both(), (p.root.to_str().unwrap().len().to_string(), None));
    }
}

/// `#[link(name = "number")]` in the source and only the folder from the build script. No `-l` tells of the library.
#[test]
fn a_native_library_named_in_the_source() {
    let Some(archiver) = find_msvc_tools::find_tool("x86_64", "lib.exe") else { println!("no lib.exe, nothing tested"); return };
    let p = Project::new("native", "a", "#[link(name = \"number\", kind = \"static\")] unsafe extern \"C\" { fn native_number() -> u32; }\npub fn n() -> u32 { unsafe { native_number() } }\n", "pub fn show() -> String { base::n().to_string() }",
        &[("base/build.rs", "fn main() { println!(\"cargo::rerun-if-changed=native/number.lib\"); println!(\"cargo::rustc-link-search=native={}/native\", std::env::var(\"CARGO_MANIFEST_DIR\").unwrap()); }\n"), ("base/native/x.txt", "")]);
    for n in ["1", "2"] {
        let dir = p.root.join("base").join("made");
        p.write("base/made/x.rs", &format!("#![no_std]\n#[unsafe(no_mangle)] pub extern \"C\" fn native_number() -> u32 {{ {n} }}\n"));
        assert!(Command::new("rustc").current_dir(&dir).args(["--crate-type=lib", "--emit=obj", "-Cpanic=abort", "-Copt-level=1", "-o", "x.obj", "x.rs"]).status().unwrap().success());
        assert!(Command::new(archiver.path()).current_dir(&dir).args(["/NOLOGO", "/OUT:../native/number.lib", "x.obj"]).output().unwrap().status.success());
        assert_eq!(p.both(), (n.to_owned(), None));
    }
}

/// A file of settings in which everything is commented out is not empty. `setup` and `remove` must leave a person's notes where they are.
#[test]
#[cfg_attr(not(windows), ignore = "not switched on there yet")]
fn settings_that_are_only_notes_survive() {
    let home = Path::new(env!("CARGO_TARGET_TMPDIR")).join("small").join("settings");
    let _ = fs::remove_dir_all(&home);
    fs::create_dir_all(&home).unwrap();
    let file = home.join("config.toml");
    let run = |what: &str| assert!(Command::new(env!("CARGO_BIN_EXE_ravust")).arg(what).current_dir(&home).env("CARGO_HOME", &home).env("RAVUST_COLD_DIR", home.join("store")).env_remove("RUSTC_WRAPPER").env_remove("CARGO_BUILD_RUSTC_WRAPPER").output().unwrap().status.success(), "{what}");
    let mut bad = Vec::new();
    for text in ["# proxy of the company\n# jobs = 4 while gaming\n", "[build]\n# jobs = 4\n", "[build]\n# jobs = 4\n\n[net]\noffline = false\n", "# head\n[env] # why\n# FOO = \"1\"\n", "[build]\nrustc-wrapper = \"sccache\" # shared\njobs = 4\n", "[build]\r\njobs = 4\r\n"] {
        fs::write(&file, text).unwrap();
        run("setup");
        run("remove");
        let now = fs::read_to_string(&file).unwrap_or_else(|_| "(the file is gone)".into());
        if now != text { bad.push(format!("{text:?} became {now:?}")); }
    }
    assert!(bad.is_empty(), "{} are changed\n{}", bad.len(), bad.join("\n"));
}
