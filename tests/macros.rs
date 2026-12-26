//! What macros can look at without telling anybody. Every example is built, the thing is changed, `cargo clean`, and built again: cargo alone runs the
//! macro then, so the tool must not take the result of before.
#![allow(clippy::unwrap_used, clippy::panic, clippy::expect_used)]
#![cfg(windows)]

mod small;
use small::{Project, toml};
use std::fs;
use std::path::Path;
use std::process::Command;

const NUMBER: &str = "pub fn show() -> String { base::n().to_string() }";
const USES: &str = "pub fn n() -> u32 { mac::number!() }\n";
const HEAD: &str = "extern crate proc_macro; use proc_macro::TokenStream; use std::path::{Path, PathBuf};\n#[allow(dead_code)] fn here() -> PathBuf { std::env::var_os(\"CARGO_MANIFEST_DIR\").unwrap().into() }\n#[allow(unused_imports)] use Path as _;\n";
const TOML: &str = "[lib]\nproc-macro = true";
/// The value as code.
fn number(body: &str) -> String { format!("{HEAD}#[proc_macro] pub fn number(t: TokenStream) -> TokenStream {{ let _ = &t; let n: String = {{ {body} }}; n.trim().parse().unwrap() }}\n") }

struct Look<'a> { what: &'a str, base: &'a str, mac: String, files: Vec<(&'a str, String)>, env: Vec<(&'static str, String)> }
impl<'a> Look<'a> {
    fn new(what: &'a str, body: &str) -> Self { Self { what, base: USES, mac: number(body), files: Vec::new(), env: Vec::new() } }
    /// `change` brings the project into the state in which the program says the number. `package`: the macro lies outside of the project and is
    /// taken for one that never changes, like all from a registry.
    fn at(self, bad: &mut Vec<String>, package: bool, change: &dyn Fn(&Project, &str)) {
        let what = format!("{}{}", self.what, if package { ", from a package" } else { "" });
        let dep = if package { "[package]\nname = \"base\"\nversion = \"0.1.0\"\nedition = \"2024\"\n[dependencies]\nmac = { path = \"../../packages/mac\" }\n".to_owned() } else { toml("base", &["mac"], "") };
        let mut p = Project::new(&format!("macro-{what}").replace([' ', ','], "-"), "a", self.base, NUMBER, &[("base/Cargo.toml", &dep)]);
        // Not every folder is a member.
        p.write("Cargo.toml", "[workspace]\nresolver = \"3\"\nmembers = [\"base\", \"middle\", \"app\"]\nexclude = [\"with\", \"without\"]\n");
        let at = if package { "../packages/mac" } else { "mac" };
        p.write(&format!("{at}/Cargo.toml"), &format!("{}{}", toml("mac", &[], TOML), if package { "[workspace]\n" } else { "" }));
        p.write(&format!("{at}/src/lib.rs"), &self.mac);
        for (f, t) in &self.files { p.write(f, t); }
        p.env = self.env;
        if package { p.env.push(("RAVUST_COLD_PACKAGES", p.root.parent().unwrap().join("packages").to_str().unwrap().to_owned())); }
        for n in ["1", "2", "1"] { change(&p, n); p.says(n, bad, &format!("{what}, {n}")); p.clean(); }
    }
}
fn done(bad: &[String]) { assert!(bad.is_empty(), "{} are wrong\n{}", bad.len(), bad.join("\n")); }
fn file(p: &Project, n: &str) { p.write("base/number.txt", n); }
/// So many entries in this folder, and nothing else.
fn fill(p: &Project, at: &str, n: &str) { let _ = fs::remove_dir_all(p.root.join(at)); for i in 0..n.parse().unwrap() { p.write(&format!("{at}/x{i}/up.sql"), "select 1"); } }

#[test]
fn files_and_folders() {
    let mut bad = Vec::new();
    for package in [false, true] {
        Look::new("a file beside the source", "std::fs::read_to_string(here().join(\"number.txt\")).unwrap()").at(&mut bad, package, &file);
        Look::new("whether a file is there", "String::from(if here().join(\"data\").join(\"mark\").exists() { \"1\" } else { \"2\" })").at(&mut bad, package, &|p, n| {
            p.write("base/data/x.txt", "");
            let f = p.root.join("base/data/mark");
            if n == "1" { fs::write(f, "").unwrap(); } else { fs::remove_file(f).unwrap(); }
        });
        Look::new("how many are in a folder", "std::fs::read_dir(here().join(\"things\")).unwrap().count().to_string()").at(&mut bad, package, &|p, n| fill(p, "base/things", n));
    }
    done(&bad);
}

/// The name is a plain word in the macro's own source, and the folder lies above the package: `embed_migrations!()`.
#[test]
fn a_folder_found_by_climbing_up() {
    let mut bad = Vec::new();
    for package in [false, true] {
        Look::new("climbing up", "let mut d = here(); while !d.join(\"migrations\").is_dir() { d = d.parent().unwrap().into(); } std::fs::read_dir(d.join(\"migrations\")).unwrap().count().to_string()").at(&mut bad, package, &|p, n| fill(p, "migrations", n));
    }
    done(&bad);
}

/// `include_dir!("templates")`: the macro gets the name, and what lies below has everything that a project has.
#[test]
fn all_files_below_a_folder() {
    let mut bad = Vec::new();
    let body = "fn all(d: &Path) -> usize { std::fs::read_dir(d).unwrap().map(|e| e.unwrap().path()).map(|p| if p.is_dir() { all(&p) } else { 1 }).sum() } (all(&here().join(t.to_string().trim_matches('\"'))) - 1).to_string()";
    for package in [false, true] {
        for (what, new) in [("a package in it", "templates/basic/src/new.rs"), ("a folder with a dot", "templates/.github/workflows/new.yml"), ("a log", "templates/log/new.log")] {
            let mut l = Look::new(what, body);
            l.base = "pub fn n() -> u32 { mac::number!(\"templates\") }\n";
            l.files = vec![("base/templates/basic/Cargo.toml", "[package]\n".into()), ("base/templates/basic/src/main.rs", String::new())];
            l.at(&mut bad, package, &|p, n| if n == "2" { p.write(&format!("base/{new}"), "x"); } else { let _ = fs::remove_file(p.root.join("base").join(new)); });
        }
    }
    done(&bad);
}

#[test]
fn ways_around() {
    let mut bad = Vec::new();
    for package in [false, true] {
        // `cmd` prints it; the macro itself opens nothing.
        Look::new("a program that the macro starts", "String::from_utf8(std::process::Command::new(\"cmd\").args([\"/d\", \"/c\", \"type\", \"number.txt\"]).current_dir(here()).output().unwrap().stdout).unwrap()").at(&mut bad, package, &file);
        // The variable stays the same, the file changes. It lies in the project, in no package.
        let what = "a path from a variable";
        let mut l = Look::new(what, "std::fs::read_to_string(std::env::var_os(\"MY_FILE\").unwrap()).unwrap()");
        let place = Path::new(env!("CARGO_TARGET_TMPDIR")).join("small").join(format!("macro-{what}{}", if package { ", from a package" } else { "" }).replace([' ', ','], "-")).join("a/.data/number.any");
        l.env = vec![("MY_FILE", place.to_str().unwrap().to_owned())];
        l.at(&mut bad, package, &|p, n| p.write(".data/number.any", n));
        for (what, name) in [("a derive with a helper attribute", "number.txt"), ("a derive and a plain word", "number")] {
            let mut l = Look::new(what, "");
            l.mac = format!("{HEAD}#[proc_macro_derive(Load, attributes(load))] pub fn load(t: TokenStream) -> TokenStream {{ let t = t.to_string(); let name = t.split('\"').nth(1).unwrap(); let n = std::fs::read_to_string(here().join(name)).unwrap(); format!(\"impl S {{{{ pub const N: u32 = {{n}}; }}}}\").parse().unwrap() }}\n");
            let base = format!("#[derive(mac::Load)] #[load(path = \"{name}\")] struct S;\npub fn n() -> u32 {{ S::N }}\n");
            l.base = &base;
            l.at(&mut bad, package, &|p, n| p.write(&format!("base/{name}"), n));
        }
    }
    let mut l = Look::new("through macro_rules of another crate", "std::fs::read_to_string(here().join(\"number.txt\")).unwrap()");
    l.base = "pub fn n() -> u32 { rules::made!() }\n";
    l.files = vec![("rules/Cargo.toml", toml("rules", &["mac"], "")), ("rules/src/lib.rs", "pub use mac;\n#[macro_export] macro_rules! made { () => { $crate::mac::number!() } }\n".into()), ("base/Cargo.toml", toml("base", &["rules"], ""))];
    l.at(&mut bad, false, &file);
    done(&bad);
}

/// The macro's own DLL imports nothing that opens files. Another DLL does it, which the macro loads by name, or which Windows loads with it.
#[test]
fn a_dll_that_does_the_reading() {
    let mut bad = Vec::new();
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("small-helper");
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("helper.rs"), "#[unsafe(no_mangle)] pub extern \"C\" fn helper_number() -> u32 { std::fs::read_to_string(std::path::Path::new(&std::env::var_os(\"CARGO_MANIFEST_DIR\").unwrap()).join(\"number.txt\")).unwrap().trim().parse().unwrap() }\n").unwrap();
    assert!(Command::new("rustc").current_dir(&dir).args(["--edition=2024", "--crate-type=cdylib", "helper.rs"]).status().unwrap().success());
    let path = std::env::join_paths(std::iter::once(dir).chain(std::env::split_paths(&std::env::var_os("PATH").unwrap()))).unwrap().into_string().unwrap();
    for package in [false, true] {
        for (what, body) in [
            ("a DLL that is loaded by name", "unsafe extern \"system\" { fn LoadLibraryA(n: *const u8) -> *mut u8; fn GetProcAddress(m: *mut u8, n: *const u8) -> Option<unsafe extern \"C\" fn() -> u32>; } unsafe { GetProcAddress(LoadLibraryA(c\"helper.dll\".as_ptr().cast()), c\"helper_number\".as_ptr().cast()).unwrap()().to_string() }"),
            ("a DLL that is linked", "#[link(name = \"helper\", kind = \"raw-dylib\")] unsafe extern \"C\" { fn helper_number() -> u32; } unsafe { helper_number().to_string() }"),
        ] {
            let mut l = Look::new(what, body);
            l.env = vec![("PATH", path.clone())];
            l.at(&mut bad, package, &file);
        }
    }
    done(&bad);
}

/// Nothing that opens files stands among the DLL's imports, but the names stand in it as text. A name that is put together at run time is a limit
/// that the documents tell.
#[test]
fn a_macro_that_asks_windows_for_the_function() {
    let mut bad = Vec::new();
    let body = "type Open = unsafe extern \"system\" fn(*const u16, u32, u32, *mut u8, u32, u32, *mut u8) -> *mut u8; type Read = unsafe extern \"system\" fn(*mut u8, *mut u8, u32, *mut u32, *mut u8) -> i32;
        unsafe extern \"system\" { fn LoadLibraryA(n: *const u8) -> *mut u8; fn GetProcAddress(m: *mut u8, n: *const u8) -> *mut u8; }
        let path: Vec<u16> = std::os::windows::ffi::OsStrExt::encode_wide(here().join(\"number.txt\").as_os_str()).chain([0]).collect();
        let (mut data, mut n, none) = ([0u8; 16], 0u32, std::ptr::null_mut());
        unsafe {
            let k = LoadLibraryA(c\"kernel32.dll\".as_ptr().cast());
            let open: Open = std::mem::transmute(GetProcAddress(k, c\"CreateFileW\".as_ptr().cast()));
            let read: Read = std::mem::transmute(GetProcAddress(k, c\"ReadFile\".as_ptr().cast()));
            assert!(read(open(path.as_ptr(), 0x8000_0000, 7, none, 3, 0x80, none), data.as_mut_ptr(), 16, &mut n, none) != 0);
        }
        String::from_utf8(data[..n as usize].to_vec()).unwrap()";
    for package in [false, true] { Look::new("asks Windows for the function", body).at(&mut bad, package, &file); }
    done(&bad);
}

/// With the C library inside of it a DLL has other imports.
#[test]
fn a_macro_with_the_c_library_inside() {
    let mut bad = Vec::new();
    for package in [false, true] {
        let mut l = Look::new("crt-static, reads", "std::fs::read_to_string(here().join(\"number.txt\")).unwrap()");
        l.env = vec![("RUSTFLAGS", "-Ctarget-feature=+crt-static".to_owned())];
        l.at(&mut bad, package, &file);
        // This one looks at nothing but its argument.
        let mut l = Look::new("crt-static, harmless", "t.to_string()");
        l.env = vec![("RUSTFLAGS", "-Ctarget-feature=+crt-static".to_owned())];
        l.at(&mut bad, package, &|p, n| p.write("base/src/lib.rs", &format!("pub fn n() -> u32 {{ mac::number!({n}) }}\n")));
    }
    done(&bad);
}

/// `git_version!()` says `-modified` when somebody has edited any file since the last commit, also one that nothing else reads.
#[test]
fn whether_the_project_is_as_it_was_committed() {
    let mut bad = Vec::new();
    for package in [false, true] {
        Look::new("git describe", "let o = std::process::Command::new(\"git\").args([\"describe\", \"--always\", \"--dirty=-modified\"]).current_dir(here()).output().unwrap(); assert!(o.status.success()); String::from(if String::from_utf8(o.stdout).unwrap().trim().ends_with(\"-modified\") { \"2\" } else { \"1\" })").at(&mut bad, package, &|p, n| {
            p.write("README.md", if n == "1" { "as committed" } else { "edited" });
            if p.root.join(".git").exists() { return; }
            p.write(".gitignore", "/with\n/without\n/log\n/Cargo.lock\n");
            for args in [&["init", "-q"][..], &["add", "."], &["-c", "user.name=test", "-c", "user.email=test@example.com", "-c", "commit.gpgsign=false", "commit", "-q", "-m", "first"]] { assert!(Command::new("git").current_dir(&p.root).args(args).output().unwrap().status.success(), "{args:?}"); }
        });
    }
    done(&bad);
}

/// The package's script calls a library of the project, and that library decides what lies in the script's folder. Only the library is edited.
#[test]
fn files_that_a_library_of_the_script_writes() {
    let mut bad = Vec::new();
    let mac = number("std::fs::read_dir(std::env::var_os(\"OUT_DIR\").unwrap()).unwrap().count().to_string()");
    let base = format!("{}[build-dependencies]\nwrite = {{ path = \"../write\" }}\n", toml("base", &["mac"], ""));
    let library = |n: &str| format!("pub fn all(to: &std::path::Path) {{ for i in 0..{n} {{ std::fs::write(to.join(format!(\"x{{i}}\")), \"\").unwrap(); }} }}\n");
    let p = Project::new("macro-script-library", "a", USES, NUMBER, &[("base/Cargo.toml", &base), ("base/build.rs", "fn main() { println!(\"cargo::rerun-if-changed=build.rs\"); write::all(std::path::Path::new(&std::env::var_os(\"OUT_DIR\").unwrap())); }\n"),
        ("mac/Cargo.toml", &toml("mac", &[], TOML)), ("mac/src/lib.rs", &mac), ("write/Cargo.toml", &toml("write", &[], "")), ("write/src/lib.rs", &library("1"))]);
    for n in ["1", "2", "3"] {
        p.write("write/src/lib.rs", &library(n));
        p.says(n, &mut bad, &format!("{n} files"));
        p.says(n, &mut bad, &format!("{n} files, built once more"));
    }
    p.clean();
    p.says("3", &mut bad, "after cargo clean");
    done(&bad);
}

/// Whether a crate calls a macro of somebody else cannot be seen from the name in front of the `!` alone. `use sqlx::test;` makes an ordinary
/// `#[test]` one that reads the folder `migrations`.
#[test]
fn a_macro_under_the_name_of_another_one() {
    let mut bad = Vec::new();
    let read = "std::fs::read_to_string(here().join(\"number.txt\")).unwrap()";
    let made = |kind: &str, args: &str, out: &str| format!("{HEAD}{kind}({args}) -> TokenStream {{ let _ = &t; let n = {read}; format!(\"{out}\").parse().unwrap() }}\n");
    let whole = "pub fn n() -> u32 {{ {n} }}";
    let cases = [
        ("one of the standard library", made("#[proc_macro] pub fn line", "t: TokenStream", "{n}"), "use mac::line;\npub fn n() -> u32 { line!() }\n"),
        ("another name for it", made("#[proc_macro] pub fn number", "t: TokenStream", "{n}"), "use mac::number as line;\npub fn n() -> u32 { line!() }\n"),
        ("one that is written in another module", made("#[proc_macro] pub fn number", "t: TokenStream", "{n}"), "mod own { macro_rules! number { () => { 7 } } pub fn seven() -> u32 { number!() } }\nuse mac::number;\npub fn n() -> u32 { own::seven() - 7 + number!() }\n"),
        ("an attribute of the compiler", made("#[proc_macro_attribute] pub fn test", "_: TokenStream, t: TokenStream", whole), "use mac::test;\n#[test] fn n() {}\n"),
        ("a derive of the standard library", made("#[proc_macro_derive(Hash)] pub fn hash", "t: TokenStream", "impl S {{ const N: u32 = {n}; }}"), "use mac::Hash;\n#[derive(Hash)] struct S;\npub fn n() -> u32 { S::N }\n"),
    ];
    for (what, mac, base) in cases {
        let mut l = Look::new(what, "");
        l.mac = mac;
        l.base = base;
        l.at(&mut bad, false, &file);
    }
    done(&bad);
}
