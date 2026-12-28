//! The store must not give a result for a call that looks the same but reads something else. Each example is built twice, and the second time
//! something is different that no argument shows.
#![allow(clippy::unwrap_used, clippy::panic, clippy::expect_used)]

mod small;
use small::{Project, toml};
use std::fs;
use std::process::Command;

const NUMBER: &str = "pub fn show() -> String { base::n().to_string() }";
/// `mac::read!()` becomes the number in the file that the expression in `{}` names.
fn reads(path: &str) -> String { format!("extern crate proc_macro; use proc_macro::TokenStream;\n#[proc_macro] pub fn read(_: TokenStream) -> TokenStream {{ std::fs::read_to_string({path}).unwrap().trim().parse().unwrap() }}\n") }
const USES: &str = "pub fn n() -> u32 { mac::read!() }\n";
fn with_macro<'a>(mac: &'a str, base: &'a str, toml: &'a str) -> Vec<(&'a str, &'a str)> { vec![("base/Cargo.toml", base), ("mac/Cargo.toml", toml), ("mac/src/lib.rs", mac)] }

/// A file outside of the package, one beside the macro, and a variable that nobody tells cargo about. After `cargo clean` cargo reads them all again.
#[test]
fn what_a_macro_reads() {
    let (base, mac) = (toml("base", &["mac"], ""), toml("mac", &[], "[lib]\nproc-macro = true"));
    let mut bad = Vec::new();
    for (what, path) in [("a file in the project's top folder", "std::path::Path::new(&std::env::var(\"CARGO_MANIFEST_DIR\").unwrap()).join(\"../number.txt\")"), ("a file beside the macro", "concat!(env!(\"CARGO_MANIFEST_DIR\"), \"/number.txt\")"), ("a file in the working folder", "\"number.txt\"")] {
        let code = reads(path);
        let p = Project::new(what, "a", USES, NUMBER, &with_macro(&code, &base, &mac));
        for n in ["1", "2"] {
            p.write("number.txt", n);
            p.write("mac/number.txt", n);
            p.says(n, &mut bad, what);
            p.clean();
        }
        let q = Project::new(what, "b", USES, NUMBER, &with_macro(&code, &base, &mac));
        q.write("number.txt", "3");
        q.write("mac/number.txt", "3");
        q.says("3", &mut bad, &format!("{what}, second checkout"));
    }
    let code = reads("x").replace("std::fs::read_to_string(x)", "std::env::var(\"MY_NUMBER\")");
    let mut p = Project::new("a variable", "a", USES, NUMBER, &with_macro(&code, &base, &mac));
    for n in ["1", "2"] { p.env = vec![("MY_NUMBER", n.to_owned())]; p.says(n, &mut bad, "a variable"); p.clean(); }
    let p = Project::new("a variable of the build script", "a", USES, NUMBER, &with_macro(&code, &base, &mac));
    for n in ["1", "2", "1"] { p.write("base/build.rs", &format!("fn main() {{ println!(\"cargo::rustc-env=MY_NUMBER={n}\"); }}\n")); p.says(n, &mut bad, "a variable of the build script"); }
    assert!(bad.is_empty(), "{} are wrong\n{}", bad.len(), bad.join("\n"));
}

/// Names of files that a macro gets from the source. One begins with a slash, as in `concat!(env!("CARGO_MANIFEST_DIR"), "/../x.txt")`. The
/// other file is not there at first, and the macro takes a default.
#[test]
fn files_that_the_source_names_for_a_macro() {
    let mut bad = Vec::new();
    let mac = "extern crate proc_macro; use proc_macro::TokenStream;\n#[proc_macro] pub fn read(t: TokenStream) -> TokenStream { let t = t.to_string(); let f = format!(\"{}/{}\", std::env::var(\"CARGO_MANIFEST_DIR\").unwrap(), t.trim_matches('\"')); std::fs::read_to_string(f).unwrap_or(\"0\".to_owned()).trim().parse().unwrap() }\n";
    let (base, toml) = (toml("base", &["mac"], ""), toml("mac", &[], "[lib]\nproc-macro = true"));
    // Not a setting by its ending, so nothing else looks at it, and not below the package.
    for (name, text) in [("begins with a slash", "/../../notes.txt"), ("not there at first", "../../notes.txt")] {
        let p = Project::new(name, "a", &format!("pub fn n() -> u32 {{ mac::read!(\"{text}\") }}\n"), NUMBER, &with_macro(mac, &base, &toml));
        for n in ["0", "1", "2"] {
            if n != "0" { p.write("../notes.txt", n); }
            p.says(n, &mut bad, &format!("{name}, {n}"));
            p.clean();
        }
        fs::remove_file(p.root.join("../notes.txt")).unwrap();
        p.says("0", &mut bad, &format!("{name}, gone again"));
    }
    assert!(bad.is_empty(), "{} are wrong\n{}", bad.len(), bad.join("\n"));
}

/// A macro that puts a folder into the program and finds its name in a setting beside `Cargo.toml`, as Tauri does with the pages of an app.
/// A file that is added there is in no list that rustc writes.
#[test]
fn a_folder_that_a_setting_names_for_a_macro() {
    let mut bad = Vec::new();
    let mac = "extern crate proc_macro; use proc_macro::TokenStream;\n#[proc_macro] pub fn read(_: TokenStream) -> TokenStream { let d = std::env::var(\"CARGO_MANIFEST_DIR\").unwrap(); let t = std::fs::read_to_string(format!(\"{d}/app.conf.json\")).unwrap(); let pages = t.split('\"').nth(3).unwrap(); std::fs::read_dir(format!(\"{d}/{pages}\")).unwrap().count().to_string().parse().unwrap() }\n";
    let (base, toml) = (toml("base", &["mac"], ""), toml("mac", &[], "[lib]\nproc-macro = true"));
    // The second one stands in `Cargo.toml`, where rust-i18n finds the folder with the languages.
    let in_cargo = mac.replace("app.conf.json", "Cargo.toml").replace("nth(3)", "nth_back(1)");
    for (what, mac, base) in [("pages", mac, base.clone()), ("languages", &in_cargo, format!("{base}\n[package.metadata.languages]\nfolder = \"../../pages\"\n"))] {
        let p = Project::new(what, "a", USES, NUMBER, &with_macro(mac, &base, &toml));
        p.write("base/app.conf.json", if what == "pages" { "{ \"pages\": \"../../pages\" }" } else { "{}" });
        for (n, page) in [("1", "index.html"), ("2", "new.html")] {
            p.write(&format!("../pages/{page}"), "page");
            p.says(n, &mut bad, &format!("{what}, {page}"));
            p.clean();
        }
    }
    assert!(bad.is_empty(), "{} are wrong\n{}", bad.len(), bad.join("\n"));
}

/// `include_dir!("$CARGO_MANIFEST_DIR/../pages")`: the macro puts the value of the variable in.
#[test]
fn a_folder_that_is_named_with_a_variable() {
    let mut bad = Vec::new();
    let mac = "extern crate proc_macro; use proc_macro::TokenStream;\n#[proc_macro] pub fn read(t: TokenStream) -> TokenStream { let t = t.to_string().trim_matches('\"').replace(['{', '}'], \"\").replace(\"$CARGO_MANIFEST_DIR\", &std::env::var(\"CARGO_MANIFEST_DIR\").unwrap()); std::fs::read_dir(t).unwrap().count().to_string().parse().unwrap() }\n";
    let (base, toml) = (toml("base", &["mac"], ""), toml("mac", &[], "[lib]\nproc-macro = true"));
    // The last name stands for something else in most sources, but here a macro gets it.
    for (what, start, folder) in [("variable", "$CARGO_MANIFEST_DIR", "pages"), ("variable in brackets", "${CARGO_MANIFEST_DIR}", "pages"), ("called logs", "$CARGO_MANIFEST_DIR", "logs")] {
        let p = Project::new(what, "a", &format!("pub fn n() -> u32 {{ mac::read!(\"{start}/../../{folder}\") }}\n"), NUMBER, &with_macro(mac, &base, &toml));
        for (n, page) in [("1", "index.html"), ("2", "new.html")] {
            p.write(&format!("../{folder}/{page}"), "page");
            p.says(n, &mut bad, &format!("{what}, {page}"));
            p.clean();
        }
    }
    assert!(bad.is_empty(), "{} are wrong\n{}", bad.len(), bad.join("\n"));
}

/// A folder that a macro gets counts with everything in it: packages, folders of tools, logs. The name can be a plain word and need not be
/// the first argument.
#[test]
fn everything_in_a_folder_that_a_macro_gets() {
    let mut bad = Vec::new();
    let mac = "extern crate proc_macro; use proc_macro::*;\nfn last(t: TokenStream, l: &mut String) { for t in t { match t { TokenTree::Literal(x) => *l = x.to_string().trim_matches('\"').to_owned(), TokenTree::Group(g) => last(g.stream(), l), _ => {} } } }\nfn count(d: &std::path::Path) -> usize { std::fs::read_dir(d).unwrap().map(|e| e.unwrap().path()).map(|p| if p.is_dir() { count(&p) } else { 1 }).sum() }\n#[proc_macro] pub fn read(t: TokenStream) -> TokenStream { let mut l = String::new(); last(t, &mut l); count(&std::path::Path::new(&std::env::var(\"CARGO_MANIFEST_DIR\").unwrap()).join(l.trim_start_matches('/'))).to_string().parse().unwrap() }\n";
    let (base, toml) = (toml("base", &["mac"], ""), toml("mac", &[], "[lib]\nproc-macro = true"));
    for (what, call, folder, file) in [
        ("a package in it", "\"../../pages\"", "../pages", "basic/new.rs"), ("a folder of a tool in it", "\"../../pages\"", "../pages", ".github/ci.yml"), ("a log in it", "\"../../pages\"", "../pages", "basic/new.log"),
        ("a plain word", "\"templates\"", "base/templates", "basic/new.rs"), ("not the first argument", "path = \"../../cache\"", "../cache", "new.rs"), ("put together", "concat!(\"\", \"/../../logs\")", "../logs", "new.rs"),
    ] {
        let p = Project::new(what, "a", &format!("pub fn n() -> u32 {{ mac::read!({call}) }}\n"), NUMBER, &with_macro(mac, &base, &toml));
        p.write(&format!("{folder}/basic/Cargo.toml"), "[package]\nname = \"new\"\n");
        p.says("1", &mut bad, &format!("{what}, first"));
        p.clean();
        p.write(&format!("{folder}/{file}"), "new");
        p.says("2", &mut bad, what);
    }
    assert!(bad.is_empty(), "{} are wrong\n{}", bad.len(), bad.join("\n"));
}

/// Diesel's `embed_migrations!()` climbs from the package until it finds a folder `migrations`.
#[test]
fn migrations_above_the_package() {
    let mut bad = Vec::new();
    let mac = "extern crate proc_macro; use proc_macro::TokenStream;\n#[proc_macro] pub fn read(_: TokenStream) -> TokenStream { let d = std::env::var(\"CARGO_MANIFEST_DIR\").unwrap(); let m = std::path::Path::new(&d).ancestors().map(|a| a.join(\"migrations\")).find(|m| m.is_dir()).unwrap(); std::fs::read_dir(m).unwrap().count().to_string().parse().unwrap() }\n";
    let (base, toml) = (toml("base", &["mac"], ""), toml("mac", &[], "[lib]\nproc-macro = true"));
    let p = Project::new("migrations", "a", USES, NUMBER, &with_macro(mac, &base, &toml));
    p.change("Cargo.toml", "\"without\"]", "\"without\", \"migrations\"]");
    for n in ["1", "2"] {
        p.write(&format!("migrations/{n}/up.sql"), "select 1;");
        p.says(n, &mut bad, &format!("migration {n}"));
        p.clean();
    }
    // One that lies nearer.
    p.write("base/migrations/1/up.sql", "select 1;");
    p.says("1", &mut bad, "a nearer folder");
    assert!(bad.is_empty(), "{} are wrong\n{}", bad.len(), bad.join("\n"));
}

/// Files that nobody lists for cargo: what the build script made with the help of another crate, and the Rust source of another crate, whose
/// folder the source names.
#[test]
fn files_of_other_crates_for_a_macro() {
    let mut bad = Vec::new();
    let mac = |folder: &str| format!("extern crate proc_macro; use proc_macro::TokenStream;\n#[proc_macro] pub fn read(t: TokenStream) -> TokenStream {{ let _ = &t; let d = {folder}; std::fs::read_dir(d).unwrap().count().to_string().parse().unwrap() }}\n");
    let out = mac("std::env::var(\"OUT_DIR\").unwrap()");
    let source = mac("format!(\"{}/{}\", std::env::var(\"CARGO_MANIFEST_DIR\").unwrap(), t.to_string().trim_matches('\"'))");
    let maker = |n: usize| format!("pub fn make(out: &str) {{ for i in 0..{n} {{ std::fs::write(format!(\"{{out}}/{{i}}.txt\"), \"\").unwrap(); }} }}\n");
    let (base, toml_of_mac, one) = (toml("base", &["mac"], "[build-dependencies]\nmaker = { path = \"../maker\" }"), toml("mac", &[], "[lib]\nproc-macro = true"), maker(1));
    for (what, mac, lib) in [("made by a script", &out, USES), ("source of another crate", &source, "pub fn n() -> u32 { mac::read!(\"../mac/src\") }\n")] {
        let p = Project::new(what, "a", lib, NUMBER, &with_macro(mac, &base, &toml_of_mac));
        p.write("maker/Cargo.toml", &toml("maker", &[], ""));
        p.write("maker/src/lib.rs", &one);
        p.write("base/build.rs", "fn main() { maker::make(&std::env::var(\"OUT_DIR\").unwrap()); }\n");
        p.says("1", &mut bad, &format!("{what}, first"));
        p.clean();
        if what == "made by a script" { p.write("maker/src/lib.rs", &maker(2)); } else { p.write("mac/src/not_used.rs", ""); }
        p.says("2", &mut bad, what);
    }
    assert!(bad.is_empty(), "{} are wrong\n{}", bad.len(), bad.join("\n"));
}

/// A variable that only a macro reads, in the same folder. Cargo calls rustc because of an edit below.
#[test]
fn a_variable_of_a_macro_and_an_edit_below() {
    let mac = "extern crate proc_macro; use proc_macro::TokenStream;\n#[proc_macro] pub fn read(_: TokenStream) -> TokenStream { std::env::var(\"MY_NUMBER\").unwrap().parse().unwrap() }\n";
    let middle = "pub fn show() -> String { format!(\"{} {}\", base::n(), mac::read!()) }\n";
    let mut p = Project::new("a variable here", "a", "pub fn n() -> u32 { 5 }\n", middle, &[("middle/Cargo.toml", &toml("middle", &["base", "mac"], "")), ("mac/Cargo.toml", &toml("mac", &[], "[lib]\nproc-macro = true")), ("mac/src/lib.rs", mac)]);
    let mut bad = Vec::new();
    for (i, (n, number)) in [("5", "1"), ("6", "2"), ("7", "2")].into_iter().enumerate() {
        p.env = vec![("MY_NUMBER", number.to_owned())];
        p.write("base/src/lib.rs", &format!("pub fn n() -> u32 {{ {n} }}\n"));
        p.says(&format!("{n} {number}"), &mut bad, &format!("build {i}"));
    }
    assert!(bad.is_empty(), "{} are wrong\n{}", bad.len(), bad.join("\n"));
    // The same variables as last time: nothing above the edit is compiled.
    p.write("base/src/lib.rs", "pub fn n() -> u32 { 8 }\n");
    let (said, log) = p.build(true);
    assert!(said == "8 2" && log.contains("middle Lib: kept"), "{said}\n{log}");
    // Another terminal, with everything that a terminal and an editor set for one window.
    p.env.extend([("WT_SESSION", "0f0f"), ("WT_PROFILE_ID", "{1}"), ("TERM_PROGRAM", "vscode"), ("TERM_PROGRAM_VERSION", "1.0"), ("VSCODE_GIT_IPC_HANDLE", "pipe-9"), ("SESSIONNAME", "Other")].map(|(k, v)| (k, v.to_owned())));
    p.write("base/src/lib.rs", "pub fn n() -> u32 { 9 }\n");
    let (said, log) = p.build(true);
    assert!(said == "9 2" && log.contains("middle Lib: kept"), "{said}\n{log}");
    // Another shell: PowerShell and Git Bash set these.
    p.env.extend([("PSModulePath", "C:\\none".to_owned()), ("PATHEXT", ".COM;.EXE;.BAT;.CMD;.CPL".to_owned()), ("LANG", "C".to_owned()), ("PATH", format!("{}{}none", std::env::var("PATH").unwrap(), if cfg!(windows) { ";C:\\" } else { ":/" }))]);
    // On Linux cargo and rustup live in there, so that is another cargo.
    if cfg!(windows) { p.env.push(("HOME", "/c/none".to_owned())); }
    p.write("base/src/lib.rs", "pub fn n() -> u32 { 10 }\n");
    let (said, log) = p.build(true);
    assert!(said == "10 2" && log.contains("middle Lib: kept"), "{said}\n{log}");
    // A macro that wants one of these has the name inside, or gets it.
    let given = "extern crate proc_macro; use proc_macro::TokenStream;\n#[proc_macro] pub fn read(t: TokenStream) -> TokenStream { std::env::var(t.to_string().trim_matches('\"')).unwrap().parse().unwrap() }\n";
    for (what, mac, middle) in [("its own name", mac.replace("MY_NUMBER", "HOSTNAME"), middle.to_owned()), ("a name from the source", given.to_owned(), middle.replace("read!()", "read!(\"HOSTNAME\")"))] {
        let mut p = Project::new(what, "a", "pub fn n() -> u32 { 5 }\n", &middle, &[("middle/Cargo.toml", &toml("middle", &["base", "mac"], "")), ("mac/Cargo.toml", &toml("mac", &[], "[lib]\nproc-macro = true")), ("mac/src/lib.rs", &mac)]);
        for n in ["1", "2"] {
            p.env = vec![("HOSTNAME", n.to_owned())];
            p.write("base/src/lib.rs", &format!("pub fn n() -> u32 {{ {n} }}\n"));
            p.says(&format!("{n} {n}"), &mut bad, &format!("{what}, {n}"));
        }
    }
    assert!(bad.is_empty(), "{} are wrong\n{}", bad.len(), bad.join("\n"));
}

/// A program that prints its commit. One macro reads the files in `.git`, the other one runs git.
#[test]
fn the_commit_in_the_program() {
    let mut bad = Vec::new();
    let (base, toml) = (toml("base", &["mac"], ""), toml("mac", &[], "[lib]\nproc-macro = true"));
    let head = "extern crate proc_macro; use proc_macro::TokenStream;\n#[proc_macro] pub fn read(_: TokenStream) -> TokenStream";
    let files = format!("{head} {{ let h = std::fs::read_to_string(\"../.git/HEAD\").unwrap(); let r = h.trim().strip_prefix(\"ref: \").unwrap().to_owned(); std::fs::read_to_string(format!(\"../.git/{{r}}\")).unwrap().trim().parse().unwrap() }}\n");
    let runs = format!("{head} {{ let o = std::process::Command::new(\"git\").args([\"rev-list\", \"--count\", \"HEAD\"]).output().unwrap(); String::from_utf8(o.stdout).unwrap().trim().parse().unwrap() }}\n");
    // git-version says so when files were changed and not committed.
    let dirty = runs.replace("\"rev-list\", \"--count\", \"HEAD\"", "\"diff\", \"--name-only\", \"HEAD\"").replace("String::from_utf8(o.stdout).unwrap().trim()", "String::from_utf8(o.stdout).unwrap().lines().count().to_string()");
    for (what, mac) in [("reads the files", &files), ("runs git", &runs), ("sees changed files", &dirty)] {
        let p = Project::new(what, "a", USES, NUMBER, &with_macro(mac, &base, &toml));
        let git = |args: &[&str]| assert!(Command::new("git").args(["-c", "user.name=a", "-c", "user.email=a@example.com", "-c", "commit.gpgsign=false"]).args(args).current_dir(&p.root).output().unwrap().status.success(), "{args:?}");
        if what != "reads the files" { git(&["init", "-q", ".."]); }
        if what == "sees changed files" {
            for f in ["../one.txt", "../two.txt"] { p.write(f, "old"); git(&["add", f]); }
            git(&["commit", "-q", "-m", "first"]);
        }
        for n in ["1", "2"] {
            if what == "sees changed files" { p.write(if n == "1" { "../one.txt" } else { "../two.txt" }, "new"); } else if what == "runs git" { git(&["commit", "-q", "--allow-empty", "-m", n]); } else { p.write("../.git/HEAD", "ref: refs/heads/main\n"); p.write("../.git/refs/heads/main", n); }
            p.says(n, &mut bad, &format!("{what}, {n}"));
            p.clean();
        }
    }
    assert!(bad.is_empty(), "{} are wrong\n{}", bad.len(), bad.join("\n"));
}

/// While rustc runs, a file that only the macro reads becomes another one and then the old one again. The macro has read the other one.
#[test]
fn a_file_of_a_macro_that_goes_there_and_back() {
    let mut bad = Vec::new();
    let mac = "extern crate proc_macro; use proc_macro::TokenStream;\n#[proc_macro] pub fn read(_: TokenStream) -> TokenStream { let d = std::env::var(\"CARGO_MANIFEST_DIR\").unwrap(); let say = |w: &str| { std::fs::write(format!(\"{d}/../../{w}\"), \"\").unwrap(); std::thread::sleep(std::time::Duration::from_secs(1)); }; say(\"began\"); let n = std::fs::read_to_string(format!(\"{d}/number.txt\")).unwrap(); say(\"read\"); n.trim().parse().unwrap() }\n";
    let (base, toml) = (toml("base", &["mac"], ""), toml("mac", &[], "[lib]\nproc-macro = true"));
    let p = Project::new("there and back", "a", USES, NUMBER, &with_macro(mac, &base, &toml));
    p.write("base/number.txt", "1");
    let wait = |build: &mut std::process::Child, word: &str| while !p.root.join("..").join(word).exists() { assert!(build.try_wait().unwrap().is_none(), "the build ended before the macro said {word}"); std::thread::sleep(std::time::Duration::from_millis(5)); };
    let mut build = p.start();
    wait(&mut build, "began");
    p.write("base/number.txt", "2");
    wait(&mut build, "read");
    p.write("base/number.txt", "1");
    assert!(build.wait().unwrap().success());
    p.clean();
    p.says("1", &mut bad, "after cargo clean");
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

/// A package outside of the project that is taken for one that never changes, as below a vendor folder.
fn package(name: &str, folder: &str, build: &str) -> Project {
    let mut p = Project::new(name, folder, "pub fn n() -> u32 { dep::N }\n", NUMBER, &[("base/Cargo.toml", "[package]\nname = \"base\"\nversion = \"0.1.0\"\nedition = \"2024\"\n[dependencies]\ndep = { path = \"../../packages/dep\" }\n")]);
    p.write("../packages/dep/Cargo.toml", "[package]\nname = \"dep\"\nversion = \"1.0.0\"\nedition = \"2024\"\n[workspace]\n");
    p.write("../packages/dep/src/lib.rs", "include!(concat!(env!(\"OUT_DIR\"), \"/n.rs\"));\n");
    p.write("../packages/dep/build.rs", &format!("fn main() {{ let out = std::env::var(\"OUT_DIR\").unwrap(); let n: String = {build}; std::fs::write(format!(\"{{out}}/n.rs\"), format!(\"pub const N: u32 = {{}};\", n.trim())).unwrap(); }}\n"));
    p.env = vec![("RAVUST_COLD_PACKAGES", p.root.parent().unwrap().join("packages").to_str().unwrap().to_owned())];
    p
}

#[test]
fn what_a_build_script_reads() {
    let mut bad = Vec::new();
    // In its own folder, and it tells cargo so. Somebody edits a vendored package.
    let p = package("script and its own file", "a", "{ println!(\"cargo::rerun-if-changed=data.txt\"); std::fs::read_to_string(\"data.txt\").unwrap() }");
    for n in ["1", "2"] { p.write("../packages/dep/data.txt", n); p.says(n, &mut bad, "its own file"); p.clean(); }
    let p = package("script and a file it does not name", "a", "std::fs::read_to_string(\"data.txt\").unwrap()");
    for n in ["1", "2"] { p.write("../packages/dep/data.txt", n); p.says(n, &mut bad, "its own file, not named"); p.clean(); }
    // It climbs from its output folder to the project, and takes a default when nothing is there.
    let climbs = "{ let mut d = std::path::PathBuf::from(&out); loop { if let Ok(t) = std::fs::read_to_string(d.join(\"settings.txt\")) { break t; } if !d.pop() { break \"0\".to_owned(); } } }";
    for (folder, n) in [("a", "1"), ("b", "2")] { let p = package("script that climbs", folder, climbs); p.write("settings.txt", n); p.says(n, &mut bad, &format!("a file of the project, checkout {folder}")); }
    // The same with cargo's own variable for the place.
    let of_target = "std::fs::read_to_string(std::path::Path::new(&std::env::var(\"CARGO_TARGET_DIR\").unwrap()).join(\"../settings.txt\")).unwrap()";
    for (folder, n) in [("a", "1"), ("b", "2")] { let p = package("script and the target folder", folder, of_target); p.write("settings.txt", n); p.says(n, &mut bad, &format!("a file beside the target folder, checkout {folder}")); }
    assert!(bad.is_empty(), "{} are wrong\n{}", bad.len(), bad.join("\n"));
}

/// `current` leads to the first version and then to the second one.
#[test]
#[cfg_attr(not(windows), ignore = "not switched on there yet")]
fn a_junction_that_leads_elsewhere() {
    let mut bad = Vec::new();
    let one = Project::new("junction", "a", "pub fn n() -> u32 { 1 }\n", NUMBER, &[]);
    let _two = Project::new("junction", "b", "pub fn n() -> u32 { 2 }\n", NUMBER, &[]);
    let top = one.root.parent().unwrap().to_owned();
    for f in ["a", "b"] { fs::File::options().write(true).open(top.join(f).join("base/src/lib.rs")).unwrap().set_modified(std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_600_000_000)).unwrap(); }
    for (to, n) in [("a", "1"), ("b", "2"), ("a", "1")] {
        let link = top.join("current");
        let _ = fs::remove_dir(&link);
        assert!(Command::new("cmd").args(["/C", "mklink", "/J"]).arg(&link).arg(top.join(to)).output().unwrap().status.success());
        Project { root: link, store: one.store.clone(), env: Vec::new() }.says(n, &mut bad, &format!("junction to {to}"));
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

/// Another letter case of the same folder, and names of folders in the program.
#[test]
#[cfg_attr(not(windows), ignore = "not switched on there yet")]
fn folders_in_the_program() {
    let mut bad = Vec::new();
    let base = "pub fn n() -> String { format!(\"{} {} {}\", env!(\"OUT_DIR\"), M, file!()) }\nconst M: usize = env!(\"OUT_DIR\").len();\n";
    let show = "pub fn show() -> String { let t = base::n(); let t = t.replace(\"without\", \"with\"); let (a, b) = t.split_once(\" \").unwrap(); format!(\"{} {b}\", a.split(\"build\").next().unwrap()) }";
    let build = [("base/build.rs", "fn main() { println!(\"cargo::rerun-if-changed=build.rs\"); }\n")];
    for folder in ["a", "Second Folder", "ğüşİö"] {
        let p = Project::new("folders", folder, base, show, &build);
        // The length differs by the three letters of the other target folder's name.
        let (with, without) = (p.build(true), p.build(false));
        let number = |s: &str| s.rsplit(' ').nth(1).unwrap().parse::<usize>().unwrap();
        if with.0.split(' ').next() != without.0.split(' ').next() || number(&with.0) + 3 != number(&without.0) { bad.push(format!("{folder}: {} and {}\n{}", with.0, without.0, with.1)); }
    }
    let p = Project::new("folders", "a", base, show, &build);
    let lower = Project { root: p.root.parent().unwrap().join("A"), store: p.store.clone(), env: Vec::new() };
    p.build(true);
    lower.clean();
    let (with, without) = (lower.build(true).0, lower.build(false).0);
    if with.split(' ').next() != without.split(' ').next() { bad.push(format!("upper case: {with} and {without}")); }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

/// The processor's features, given in two ways, there and back.
#[test]
fn processor_features() {
    let mut bad = Vec::new();
    let mut p = Project::new("features of the processor", "a", "pub fn n() -> u32 { if cfg!(target_feature = \"avx2\") { 2 } else { 1 } }\n", NUMBER, &[]);
    for (flags, n) in [("", "1"), ("-Ctarget-feature=+avx2", "2"), ("", "1")] { p.env = vec![("RUSTFLAGS", flags.to_owned())]; p.says(n, &mut bad, &format!("RUSTFLAGS {flags}")); }
    p.env.clear();
    p.write("Cargo.toml", "[workspace]\nresolver = \"3\"\nmembers = [\"base\", \"middle\", \"app\"]\n");
    for (flags, n) in [("", "1"), ("\"-Ctarget-feature=+avx2\"", "2"), ("", "1")] { p.write(".cargo/config.toml", &format!("[build]\nrustflags = [{flags}]\n")); p.says(n, &mut bad, &format!("config {flags}")); p.clean(); }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

/// Libraries that only an argument of the linker names. The file keeps its name and place.
#[test]
fn files_for_the_linker() {
    let Some(archiver) = find_msvc_tools::find_tool("x86_64", "lib.exe") else { println!("no lib.exe, nothing tested"); return };
    let mut bad = Vec::new();
    for (what, arg) in [("whole path", "cargo::rustc-link-arg={}/native/number.lib"), ("name and folder", "cargo::rustc-link-arg=/LIBPATH:{}/native\\ncargo::rustc-link-arg=number.lib")] {
        let p = Project::new(&format!("linker {what}"), "a", "", "pub fn show() -> String { String::new() }", &[("base/native/x.txt", ""), ("app/build.rs", &format!("fn main() {{ let d = std::env::var(\"CARGO_MANIFEST_DIR\").unwrap(); println!(\"cargo::rerun-if-changed=build.rs\"); println!(\"{}\"); }}\n", arg.replacen("{}", "{d}", 9))),
            ("app/src/main.rs", "unsafe extern \"C\" { safe fn native_number() -> u32; }\nfn main() { let _ = middle::show(); println!(\"{}\", native_number()); }\n")]);
        for n in ["1", "2"] {
            let dir = p.root.join("app/made");
            p.write("app/native/x.txt", "");
            p.write("app/made/x.rs", &format!("#![no_std]\n#[unsafe(no_mangle)] pub extern \"C\" fn native_number() -> u32 {{ {n} }}\n"));
            assert!(Command::new("rustc").current_dir(&dir).args(["--crate-type=lib", "--emit=obj", "-Cpanic=abort", "-Copt-level=1", "-o", "x.obj", "x.rs"]).status().unwrap().success());
            assert!(Command::new(archiver.path()).current_dir(&dir).args(["/NOLOGO", "/OUT:../native/number.lib", "x.obj"]).output().unwrap().status.success());
            p.says(n, &mut bad, what);
            p.clean();
        }
    }
    assert!(bad.is_empty(), "{} are wrong\n{}", bad.len(), bad.join("\n"));
}

/// A library that names its folder where nobody sees it, and next to that a value made of the folder that a crate above does see. What is kept of
/// the first checkout must not reach the second one.
#[test]
fn a_value_made_of_the_folder_reaches_others() {
    let hidden = "pub fn hidden() -> usize { env!(\"CARGO_MANIFEST_DIR\").len() }\n";
    let n = "pub fn show() -> String { format!(\"{} {}\", base::N, base::hidden() - base::N) }";
    let size = "pub fn show() -> String { size_of::<base::S>().to_string() }";
    let other: &[(&str, &str)] = &[("other/Cargo.toml", &toml("other", &[], "")), ("other/src/lib.rs", "#[macro_export] macro_rules! here { () => { env!(\"CARGO_MANIFEST_DIR\") } }\n"), ("base/Cargo.toml", &toml("base", &["other"], ""))];
    let build: &[(&str, &str)] = &[("base/build.rs", "fn main() { let d = std::env::var(\"CARGO_MANIFEST_DIR\").unwrap(); println!(\"cargo::rustc-env=FOLDER={}\", std::path::Path::new(&d).parent().unwrap().file_name().unwrap().to_str().unwrap()); println!(\"cargo::rustc-env=SLASHED={}/x\", d.len()); println!(\"cargo::rerun-if-changed=build.rs\"); }\n")];
    let cases: &[(&str, &str, &str, &[(&str, &str)])] = &[
        ("a space before the mark", "pub const N: usize = env !(\"CARGO_MANIFEST_DIR\").len();\n", n, &[]),
        ("a comment inside", "pub const N: usize = env!(/* the folder */ \"CARGO_MANIFEST_DIR\").len();\n", n, &[]),
        ("another name on another line", "use std::env\n as asked;\npub const N: usize = asked!(\"CARGO_MANIFEST_DIR\").len();\n", n, &[]),
        ("by a group", "use std::{env  as asked};\npub const N: usize = asked!(\"CARGO_MANIFEST_DIR\").len();\n", n, &[]),
        ("a macro of another crate", "pub const N: usize = other::here!().len();\n", n, other),
        ("the size of a type", "const M: usize = env !(\"CARGO_MANIFEST_DIR\").len();\npub struct S(pub [u8; M]);\n", size, &[]),
        ("the size of a type, macro elsewhere", "pub struct S(pub [u8; other::here!().len()]);\n", size, other),
        ("the number of an enum", "const M: usize = other::here!().len();\npub enum K { A = M as isize }\npub const N: usize = K::A as usize;\n", n, other),
        ("an inline body", "#[inline] pub fn seen() -> usize { other::here!().len() }\n", "pub fn show() -> String { base::seen().to_string() }", other),
        ("a default method", "pub trait T { fn seen(&self) -> usize { env !(\"CARGO_MANIFEST_DIR\").len() } } impl T for u8 {}\n", "pub fn show() -> String { use base::T; 1u8.seen().to_string() }", &[]),
        ("the name of the folder alone", "pub const N: usize = env!(\"FOLDER\").len();\n", n, build),
        ("a number with a slash", "pub const F: &str = env!(\"SLASHED\");\n", "pub fn show() -> String { base::F.to_string() }", build),
        ("a trait by a constant", "pub struct A<const K: bool>; pub trait Said { fn said(&self) -> u8; } impl Said for A<true> { fn said(&self) -> u8 { 1 } } impl Said for A<false> { fn said(&self) -> u8 { 2 } }\npub fn it() -> A<{ other::here!().len() % 2 == 0 }> { A }\n", "pub fn show() -> String { use base::Said; base::it().said().to_string() }", other),
    ];
    let mut bad = Vec::new();
    for (name, base, show, files) in cases {
        for folder in ["a", "ab", "a-longer-name"] {
            let p = Project::new(&format!("folder, {name}").replace([',', ' '], "-"), folder, &format!("{hidden}{base}"), show, files);
            if let (_, Some(w)) = p.both() { bad.push(format!("{name}, {folder}: {w}")); }
        }
    }
    assert!(bad.is_empty(), "{} are wrong\n{}", bad.len(), bad.join("\n"));
}

/// A procedural macro runs code of a library of the project, and that library holds a native one whose object is called `x.obj`, as Microsoft's
/// tools name them. Only the native library changes, there and back.
#[test]
fn a_macro_that_holds_a_native_library() {
    let Some(archiver) = find_msvc_tools::find_tool("x86_64", "lib.exe") else { println!("no lib.exe, nothing tested"); return };
    let mut bad = Vec::new();
    let p = Project::new("macro and native", "a", "pub fn n() -> u32 { mac::number!() }\n", NUMBER, &[("base/Cargo.toml", &toml("base", &["mac"], "")), ("mac/Cargo.toml", &toml("mac", &["low"], "[lib]\nproc-macro = true")),
        ("mac/src/lib.rs", "extern crate proc_macro; use proc_macro::TokenStream;\n#[proc_macro] pub fn number(_: TokenStream) -> TokenStream { low::n().to_string().parse().unwrap() }\n"), ("low/Cargo.toml", &toml("low", &[], "")),
        ("low/src/lib.rs", "#[link(name = \"number\", kind = \"static\")] unsafe extern \"C\" { fn native_number() -> u32; }\npub fn n() -> u32 { unsafe { native_number() } }\n"),
        ("low/build.rs", "fn main() { println!(\"cargo::rerun-if-changed=native/number.lib\"); println!(\"cargo::rustc-link-search=native={}/native\", std::env::var(\"CARGO_MANIFEST_DIR\").unwrap()); }\n"), ("low/native/x.txt", "")]);
    for n in ["1", "2", "1", "3"] {
        let dir = p.root.join("low/made");
        p.write("low/made/x.rs", &format!("#![no_std]\n#[unsafe(no_mangle)] pub extern \"C\" fn native_number() -> u32 {{ {n} }}\n"));
        assert!(Command::new("rustc").current_dir(&dir).args(["--crate-type=lib", "--emit=obj", "-Cpanic=abort", "-Copt-level=1", "-o", "x.obj", "x.rs"]).status().unwrap().success());
        assert!(Command::new(archiver.path()).current_dir(&dir).args(["/NOLOGO", "/OUT:../native/number.lib", "x.obj"]).output().unwrap().status.success());
        p.says(n, &mut bad, &format!("native library says {n}"));
    }
    assert!(bad.is_empty(), "{} are wrong\n{}", bad.len(), bad.join("\n"));
}
