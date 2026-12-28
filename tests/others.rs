//! Faults that other caches of rustc's results had, looked for here.
#![allow(clippy::unwrap_used, clippy::panic, clippy::expect_used)]
#![cfg(windows)]

mod small;
use small::{Project, toml};
use std::process::Command;

const NUMBER: &str = "pub fn show() -> String { base::n().to_string() }";
const MACRO: &str = "[lib]\nproc-macro = true";
fn done(bad: &[String]) { assert!(bad.is_empty(), "{} are wrong\n{}", bad.len(), bad.join("\n")); }
/// A crate outside of the project, taken for one from a registry.
fn package(p: &Project, name: &str, text: &str, of: &str, more: &str) {
    p.write(&format!("../packages/{name}/Cargo.toml"), &format!("[package]\nname = \"{name}\"\nversion = \"0.1.0\"\nedition = \"2024\"\n{more}\n{of}\n[workspace]\n"));
    p.write(&format!("../packages/{name}/src/lib.rs"), text);
}
fn with_packages(p: &mut Project) { let dir = p.root.parent().unwrap().join("packages"); p.env.push(("RAVUST_COLD_PACKAGES", dir.to_str().unwrap().to_owned())); }
fn clean(p: &Project) { if p.root.join("with").is_dir() { p.clean(); } }
/// `made/number.lib` beside the project, whose function says `n`; `large`: more than 4 MB. Its source and its object file lie elsewhere: beside the library their change would give it away.
fn native(p: &Project, archiver: &std::path::Path, n: &str, large: bool) -> std::path::PathBuf {
    let more = if large { "#[unsafe(no_mangle)] pub static NATIVE_DATA: [u8; 5 << 20] = [7; 5 << 20];\n" } else { "" };
    p.write("../making/x.rs", &format!("#![no_std]\n{more}#[unsafe(no_mangle)] pub extern \"C\" fn native_number() -> u32 {{ {n} }}\n"));
    let (dir, made) = (p.root.parent().unwrap().join("making"), p.root.parent().unwrap().join("made"));
    std::fs::create_dir_all(&made).unwrap();
    let _ = std::fs::remove_file(made.join("number.lib"));
    assert!(Command::new("rustc").current_dir(&dir).args(["--crate-type=lib", "--emit=obj", "-Cpanic=abort", "-Copt-level=1", "-o", "x.obj", "x.rs"]).status().unwrap().success());
    assert!(Command::new(archiver).current_dir(&dir).args(["/NOLOGO", "/OUT:../made/number.lib", "x.obj"]).output().unwrap().status.success());
    assert_eq!(std::fs::read_dir(&made).unwrap().count(), 1, "only the library lies there");
    made.join("number.lib")
}
fn uses(dep: &str) -> String { format!("[package]\nname = \"base\"\nversion = \"0.1.0\"\nedition = \"2024\"\n[dependencies]\n{dep} = {{ path = \"../../packages/{dep}\" }}\n") }

/// Windows takes 32,767 characters in one call. When a call is longer, cargo writes the arguments into a file and hands over `@<file>`. Here only a word in that file changes.
#[test]
fn a_call_that_comes_in_a_file() {
    let mut bad = Vec::new();
    // So many settings of the build script that the call is too long, and one that says the number.
    let script = "fn main() { println!(\"cargo::rerun-if-changed=../number.txt\"); println!(\"cargo::rustc-check-cfg=cfg(number, values(any()))\"); for i in 0..400 { println!(\"cargo::rustc-check-cfg=cfg(a_{i}_{0})\", \"x\".repeat(90)); println!(\"cargo::rustc-cfg=a_{i}_{0}\", \"x\".repeat(90)); }\n    println!(\"cargo::rustc-cfg=number=\\\"{}\\\"\", std::fs::read_to_string(\"../number.txt\").unwrap().trim()); }\n";
    let text = "#[cfg(number = \"1\")] pub fn n() -> u32 { 1 }\n#[cfg(number = \"2\")] pub fn n() -> u32 { 2 }\n";
    for outside in [false, true] {
        let what = if outside { "a package" } else { "a crate of the project" };
        let mut p = Project::new(&format!("in a file {what}").replace(' ', "-"), "a", if outside { "pub use dep::n;\n" } else { text }, NUMBER, &[]);
        if outside {
            package(&p, "dep", text, "", "");
            p.write("../packages/dep/build.rs", script);
            p.write("base/Cargo.toml", &uses("dep"));
            with_packages(&mut p);
        } else { p.write("base/build.rs", script); }
        let at = if outside { "../packages/number.txt" } else { "number.txt" };
        for n in ["1", "2", "1"] { p.write(at, n); p.says(n, &mut bad, &format!("{what}, number {n}")); }
        // And in a folder that has nothing yet, from the store.
        for n in ["2", "1"] { p.write(at, n); p.clean(); p.says(n, &mut bad, &format!("{what}, empty folder, number {n}")); }
    }
    done(&bad);
}

/// A crate from a registry uses a macro that asks for a variable and tells nobody. Cargo does not compile it again in the same folder when the variable changes, but in an empty one the new value counts.
#[test]
fn a_variable_that_the_macro_of_a_package_reads() {
    let mut bad = Vec::new();
    for (what, body) in [("the value", "std::env::var(\"MY_NUMBER\").unwrap()"), ("whether it is there", "String::from(if std::env::var_os(\"MY_FLAG\").is_some() { \"1\" } else { \"2\" })")] {
        let mut p = Project::new(&format!("package variable {what}").replace(' ', "-"), "a", "pub use dep::n;\n", NUMBER, &[("base/Cargo.toml", &uses("dep"))]);
        package(&p, "mac", &format!("extern crate proc_macro; use proc_macro::TokenStream;\n#[proc_macro] pub fn number(_: TokenStream) -> TokenStream {{ let n: String = {body}; n.parse().unwrap() }}\n"), "", MACRO);
        package(&p, "dep", "pub fn n() -> u32 { mac::number!() }\n", "[dependencies]\nmac = { path = \"../mac\" }", "");
        with_packages(&mut p);
        let first = p.env.len();
        for n in ["1", "2", "1"] {
            p.env.truncate(first);
            p.env.push(("MY_NUMBER", n.to_owned()));
            if n == "1" { p.env.push(("MY_FLAG", String::new())); }
            p.says(n, &mut bad, &format!("{what}, {n}"));
            p.clean();
        }
        // The value of the first build again: this time the package comes from the store.
        let (said, log) = p.build(true);
        println!("{what}: {said}\n{log}");
    }
    done(&bad);
}

/// `include_dir!`: the same number of files, only their names and texts are others, in the same folder and in a second checkout that shares the store.
#[test]
fn a_folder_with_other_files_in_a_second_checkout() {
    let mut bad = Vec::new();
    let mac = "extern crate proc_macro; use proc_macro::TokenStream;\n#[proc_macro] pub fn number(_: TokenStream) -> TokenStream { let d = std::path::Path::new(&std::env::var(\"CARGO_MANIFEST_DIR\").unwrap()).join(\"things\"); let mut n = 0; for e in std::fs::read_dir(d).unwrap() { let e = e.unwrap(); n += 10 * e.file_name().to_str().unwrap().len() + std::fs::read(e.path()).unwrap().len(); } n.to_string().parse().unwrap() }\n";
    let files = [("base/Cargo.toml", toml("base", &["mac"], "")), ("mac/Cargo.toml", toml("mac", &[], MACRO)), ("mac/src/lib.rs", mac.to_owned())];
    let files: Vec<(&str, &str)> = files.iter().map(|(f, t)| (*f, t.as_str())).collect();
    let fill = |p: &Project, name: &str, text: &str| { let _ = std::fs::remove_dir_all(p.root.join("base/things")); p.write(&format!("base/things/{name}"), text); };
    let one = Project::new("things", "a", "pub fn n() -> u32 { mac::number!() }\n", NUMBER, &files);
    let two = Project::new("things", "b", "pub fn n() -> u32 { mac::number!() }\n", NUMBER, &files);
    for (p, which) in [(&one, "first"), (&two, "second")] {
        for (name, text, n) in [("a.sql", "x", "51"), ("ab.sql", "x", "61"), ("a.sql", "xyz", "53"), ("a.sql", "x", "51")] {
            // Cargo hears of no file that a macro lists, so without the tool, too, only an empty folder shows the change.
            fill(p, name, text);
            clean(p);
            p.says(n, &mut bad, &format!("{which} checkout, {name} with {text}"));
        }
    }
    fill(&one, "a.sql", "x");
    fill(&two, "abc.sql", "xx");
    for (p, n) in [(&one, "51"), (&two, "72"), (&one, "51")] { clean(p); p.says(n, &mut bad, &format!("empty folder, {n}")); }
    done(&bad);
}

/// A library of C changes under its name and with its size: small, and with more than the 4 MB from which only size and time are looked at. For a crate of the project and for one from a registry.
#[test]
fn a_native_library_with_another_content() {
    let Some(archiver) = find_msvc_tools::find_tool("x86_64", "lib.exe") else { println!("no lib.exe, nothing tested"); return };
    let mut bad = Vec::new();
    for outside in [false, true] {
        for large in [false, true] {
            let what = format!("{}, {}", if outside { "a package" } else { "a crate of the project" }, if large { "large" } else { "small" });
            let text = "unsafe extern \"C\" { fn native_number() -> u32; }\npub fn n() -> u32 { unsafe { native_number() } }\n";
            let script = "fn main() { println!(\"cargo::rerun-if-changed=build.rs\"); println!(\"cargo::rustc-link-lib=static=number\"); println!(\"cargo::rustc-link-search=native={}/../../made\", std::env::var(\"CARGO_MANIFEST_DIR\").unwrap()); }\n";
            let mut p = Project::new(&format!("native {what}").replace([' ', ','], "-"), "a", if outside { "pub use dep::n;\n" } else { text }, NUMBER, &[]);
            if outside { package(&p, "dep", text, "", ""); p.write("../packages/dep/build.rs", script); p.write("base/Cargo.toml", &uses("dep")); with_packages(&mut p); } else { p.write("base/build.rs", script); }
            for n in ["1", "2", "1"] {
                native(&p, archiver.path(), n, large);
                // Cargo looks at no such file, so only an empty folder shows the new one.
                clean(&p);
                p.says(n, &mut bad, &format!("{what}, says {n}"));
            }
        }
    }
    done(&bad);
}

/// The same, by a tool that keeps the time of the file (`robocopy`, `tar`, a package manager): size and time are what they were. In the same folder, where somebody has only touched the source,
/// and from the store.
#[test]
fn a_native_library_with_another_content_and_the_old_time() {
    let Some(archiver) = find_msvc_tools::find_tool("x86_64", "lib.exe") else { println!("no lib.exe, nothing tested"); return };
    let mut bad = Vec::new();
    for (outside, large) in [(false, true), (true, true), (true, false)] {
        let what = format!("{}, {}, old time", if outside { "a package" } else { "a crate of the project" }, if large { "large" } else { "small" });
        let text = "unsafe extern \"C\" { fn native_number() -> u32; }\npub fn n() -> u32 { unsafe { native_number() } }\n";
        let script = "fn main() { println!(\"cargo::rerun-if-changed=build.rs\"); println!(\"cargo::rustc-link-lib=static=number\"); println!(\"cargo::rustc-link-search=native={}/../../made\", std::env::var(\"CARGO_MANIFEST_DIR\").unwrap()); }\n";
        let mut p = Project::new(&format!("native {what}").replace([' ', ','], "-"), "a", if outside { "pub use dep::n;\n" } else { text }, NUMBER, &[]);
        if outside { package(&p, "dep", text, "", ""); p.write("../packages/dep/build.rs", script); p.write("base/Cargo.toml", &uses("dep")); with_packages(&mut p); } else { p.write("base/build.rs", script); }
        let mut first = None;
        for n in ["1", "2", "3"] {
            let library = native(&p, archiver.path(), n, large);
            let file = std::fs::File::options().write(true).open(library).unwrap();
            let is = (file.metadata().unwrap().len(), file.metadata().unwrap().modified().unwrap());
            let (size, time) = *first.get_or_insert(is);
            assert_eq!(is.0, size, "the library has another size, so this shows nothing");
            file.set_modified(time).unwrap();
            drop(file);
            if outside { clean(&p); } else { p.write("base/src/lib.rs", text); }
            p.says(n, &mut bad, &format!("{what}, says {n}"));
        }
    }
    done(&bad);
}
