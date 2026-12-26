//! Findings of somebody who only read the source, as projects that show them.
#![allow(clippy::unwrap_used, clippy::panic, clippy::expect_used)]

mod small;
use small::{Project, toml};
use std::fs;
use std::process::Command;
use std::time::Duration;

const NUMBER: &str = "pub fn show() -> String { base::n().to_string() }";

fn done(bad: &[String]) { assert!(bad.is_empty(), "{} are wrong\n{}", bad.len(), bad.join("\n")); }

/// Starts a build, waits until the macro in it has said that it runs, makes the change, and waits for the end. The macro goes on after two seconds.
fn during(p: &Project, change: &dyn Fn()) {
    let began = p.root.join("began");
    let _ = fs::remove_file(&began);
    let mut build = p.start();
    while !began.exists() { assert!(build.try_wait().unwrap().is_none(), "the build ended before the macro ran"); std::thread::sleep(Duration::from_millis(5)); }
    change();
    assert!(build.wait().unwrap().success());
}
const SAY: &str = "let top = std::env::var(\"CARGO_MANIFEST_DIR\").unwrap(); let wait = || { std::fs::write(format!(\"{top}/../began\"), \"\").unwrap(); std::thread::sleep(std::time::Duration::from_secs(2)); };";
fn a_macro(name: &str, body: &str) -> String { format!("extern crate proc_macro; use proc_macro::TokenStream;\n#[proc_macro] pub fn {name}(t: TokenStream) -> TokenStream {{ {body} }}\n") }

/// OneDrive, `robocopy` and `mv` keep the time of a file. rustc has read the text of before, and the new one looks older than the build.
#[test]
fn a_file_moved_into_place_with_an_old_time() {
    let mut bad = Vec::new();
    let text = |n: u32| format!("educe::wait!{{}}\npub fn n() -> u32 {{ {n} }}\n");
    // A name of the list of macros that read nothing. With another one the files of the package would count too and hide this.
    let p = Project::new("moved", "a", &text(1), NUMBER, &[("base/Cargo.toml", &toml("base", &["educe"], "")), ("educe/Cargo.toml", &toml("educe", &[], "[lib]\nproc-macro = true")), ("educe/src/lib.rs", &a_macro("wait", &format!("{SAY} wait(); t")))]);
    during(&p, &|| {
        let new = p.root.join("new.rs");
        fs::write(&new, text(2)).unwrap();
        fs::File::options().write(true).open(&new).unwrap().set_modified(std::time::UNIX_EPOCH + Duration::from_secs(1_577_836_800)).unwrap();
        fs::rename(&new, p.root.join("base/src/lib.rs")).unwrap();
    });
    p.clean();
    p.says("2", &mut bad, "after cargo clean");
    let q = Project::new("moved", "b", &text(2), NUMBER, &[("base/Cargo.toml", &toml("base", &["educe"], "")), ("educe/Cargo.toml", &toml("educe", &[], "[lib]\nproc-macro = true")), ("educe/src/lib.rs", &a_macro("wait", &format!("{SAY} wait(); t")))]);
    q.says("2", &mut bad, "another checkout");
    done(&bad);
}

/// Before and after the macro has read it, in a library and in a program.
#[test]
fn a_file_of_a_macro_changed_while_rustc_runs() {
    let mut bad = Vec::new();
    let read = "let n = || std::fs::read_to_string(format!(\"{top}/number.txt\")).unwrap();";
    let mac = a_macro("read_first", &format!("{SAY} {read} let _ = t; let n = n(); wait(); n.trim().parse().unwrap()")) + &a_macro("wait_first", &format!("{SAY} {read} let _ = t; wait(); n().trim().parse().unwrap()")).replace("extern crate proc_macro; use proc_macro::TokenStream;", "");
    for name in ["read_first", "wait_first"] {
        for folder in ["base", "app"] {
            let what = format!("{name} in {folder}");
            let (base, app) = if folder == "base" { (format!("pub fn n() -> u32 {{ mac::{name}!() }}\n"), "fn main() { println!(\"{}\", middle::show()); }\n".to_owned()) } else { (String::from("pub fn n() -> u32 { 0 }\n"), format!("fn main() {{ let _ = middle::show(); println!(\"{{}}\", mac::{name}!()); }}\n")) };
            let p = Project::new(&what, "a", &base, NUMBER, &[("base/Cargo.toml", &toml("base", if folder == "base" { &["mac"] } else { &[] }, "")), ("app/Cargo.toml", &toml("app", if folder == "app" { &["middle", "mac"] } else { &["middle"] }, "")), ("app/src/main.rs", &app),
                ("mac/Cargo.toml", &toml("mac", &[], "[lib]\nproc-macro = true")), ("mac/src/lib.rs", &mac)]);
            let file = format!("{folder}/number.txt");
            p.write(&file, "1");
            during(&p, &|| p.write(&file, "2"));
            for n in ["2", "1"] { p.write(&file, n); p.clean(); p.says(n, &mut bad, &format!("{what}, number {n}")); }
        }
    }
    done(&bad);
}

/// `paste!` turns `[<n_ env!("X")>]` into a name with `std::env::var`, and rustc is not told. The crate here has only its name and does the same.
#[test]
fn a_variable_that_paste_reads() {
    let mut bad = Vec::new();
    let number = "paste::number!([<n_ env!(\"MY_NUMBER\")>])";
    // The macro gets the same tokens in all of them.
    let rules = |what: &str| format!("#[macro_export] macro_rules! number {{ ($x:tt) => {{ {what} }} }}\n");
    let cases: [(&str, String, String); 5] = [
        ("in the source", format!("pub fn n() -> u32 {{ {number} }}\n"), String::new()),
        ("with spaces and a comment", "pub fn n() -> u32 { paste::number!([ < n_ env /* the number */ ! ( \"MY_NUMBER\" ) > ]) }\n".into(), String::new()),
        ("in a macro of another crate", "pub fn n() -> u32 { rules::number!(x) }\n".into(), rules("$crate::paste::number!([<n_ env!(\"MY_NUMBER\")>])")),
        ("put together by a macro of another crate", "pub fn n() -> u32 { rules::number!(env) }\n".into(), rules("$crate::paste::number!([<n_ $x!(\"MY_NUMBER\")>])")),
        ("in a file that is taken in", "pub fn n() -> u32 { include!(\"number.txt\") }\n".into(), String::new()),
    ];
    for (what, base, rules) in cases {
        let mut p = Project::new(&format!("paste {what}"), "a", &base, NUMBER, &[("base/Cargo.toml", &toml("base", &["paste", "rules"], "")), ("base/src/number.txt", number), ("rules/Cargo.toml", &toml("rules", &["paste"], "")), ("rules/src/lib.rs", &format!("pub use paste;\n{rules}")),
            ("paste/Cargo.toml", &toml("paste", &[], "[lib]\nproc-macro = true")), ("paste/src/lib.rs", &a_macro("number", "assert!(t.to_string().replace(' ', \"\").contains(\"env!(\\\"MY_NUMBER\\\")\")); std::env::var(\"MY_NUMBER\").unwrap().parse().unwrap()"))]);
        for n in ["1", "2", "1"] { p.env = vec![("MY_NUMBER", n.to_owned())]; p.says(n, &mut bad, &format!("{what}, variable is {n}")); p.clean(); }
    }
    done(&bad);
}

/// The state of before comes back when the source does, but not when the macro would see another value of the variable now.
#[test]
fn an_earlier_state_with_another_variable() {
    let mut bad = Vec::new();
    for (what, folder) in [("library", "base"), ("program", "app")] {
        let text = |more: &str| if folder == "base" { format!("pub fn n() -> u32 {{ mac::number!() }}\n{more}") } else { format!("fn main() {{ let _ = middle::show(); println!(\"{{}}\", mac::number!()); }}\n{more}") };
        let file = if folder == "base" { "base/src/lib.rs" } else { "app/src/main.rs" };
        let mac = a_macro("number", "let _ = t; std::env::var(\"MY_NUMBER\").unwrap().parse().unwrap()");
        let base = if folder == "base" { text("") } else { "pub fn n() -> u32 { 0 }\n".to_owned() };
        let mut p = Project::new(&format!("earlier variable {what}"), "a", &base, NUMBER, &[("base/Cargo.toml", &toml("base", if folder == "base" { &["mac"] } else { &[] }, "")), ("app/Cargo.toml", &toml("app", if folder == "app" { &["middle", "mac"] } else { &["middle"] }, "")),
            ("mac/Cargo.toml", &toml("mac", &[], "[lib]\nproc-macro = true")), ("mac/src/lib.rs", &mac)]);
        p.write(file, &text(""));
        // Edited, and the edit taken back, each time with another value. At the end both are as they were at the start.
        for (step, more, n) in [("first", "", "1"), ("edited", "#[allow(dead_code)] fn more() {}\n", "1"), ("back with another value", "", "2"), ("edited again", "#[allow(dead_code)] fn more() {}\n", "3"), ("back with the first value", "", "1")] {
            p.env = vec![("MY_NUMBER", n.to_owned())];
            p.write(file, &text(more));
            p.says(n, &mut bad, &format!("{what}, {step}"));
        }
    }
    done(&bad);
}

/// The notes of the tool about a library are older than the library when somebody has built without the tool in between.
#[test]
fn old_generic_code_after_a_build_without_the_tool() {
    let mut bad = Vec::new();
    let base = |add: u32, n: &str| format!("pub fn g<T: Into<u32>>(t: T) -> u32 {{ t.into() + {add} }}\npub fn n() -> u32 {{\n {n} }}\n");
    let mut p = Project::new("without in between", "a", &base(10, "g(1u32)"), NUMBER, &[("app/Cargo.toml", &toml("app", &["middle", "base"], "")), ("app/src/main.rs", "fn main() { println!(\"{} {}\", middle::show(), base::g(1u32)); }\n")]);
    p.says("11 11", &mut bad, "first");
    p.write("base/src/lib.rs", &base(10, "1"));
    p.says("1 11", &mut bad, "not used in the library any more");
    p.env = vec![("RAVUST_OFF", "1".to_owned())];
    p.write("base/src/lib.rs", &base(20, "g(1u32)"));
    p.says("21 21", &mut bad, "without the tool");
    p.env.clear();
    p.change("app/src/main.rs", "{} {}", "{} {} !");
    p.says("21 21 !", &mut bad, "with it again");
    done(&bad);
}

/// Saving a file again is how somebody asks a macro to look once more at what only the macro knows.
#[test]
fn a_saved_file_lets_a_macro_look_again() {
    let mut bad = Vec::new();
    let code = a_macro("look", "let _ = t; std::fs::read_to_string(format!(\"{}/../../elsewhere.txt\", std::env::var(\"CARGO_MANIFEST_DIR\").unwrap())).unwrap().trim().parse().unwrap()");
    let base = "pub fn n() -> u32 { mac::look!() }\n";
    let p = Project::new("saved again", "a", base, NUMBER, &[("base/Cargo.toml", &toml("base", &["mac"], "")), ("mac/Cargo.toml", &toml("mac", &[], "[lib]\nproc-macro = true")), ("mac/src/lib.rs", &code)]);
    for n in ["1", "2", "3"] { p.write("../elsewhere.txt", n); p.write("base/src/lib.rs", base); p.says(n, &mut bad, &format!("saved again, {n}")); }
    done(&bad);
}

/// `target/debug/app.exe`, cargo's file in `deps` and the one the tool keeps are one file. An icon tool or `editbin` writes into it.
#[test]
fn a_program_changed_through_its_other_name() {
    let changed = |without: bool| {
        let mut p = Project::new("changed program", if without { "b" } else { "a" }, "pub fn n() -> u32 { 1 }\n", NUMBER, &[]);
        if without { p.env = vec![("RAVUST_OFF", "1".to_owned())]; }
        p.build(true);
        let exe = p.root.join("with/debug").join(format!("app{}", std::env::consts::EXE_SUFFIX));
        std::io::Write::write_all(&mut fs::OpenOptions::new().append(true).open(&exe).unwrap(), b"written by somebody else").unwrap();
        p.write("app/src/main.rs", &fs::read_to_string(p.root.join("app/src/main.rs")).unwrap());
        p.build(true);
        fs::read(&exe).unwrap().ends_with(b"written by somebody else")
    };
    assert!(!changed(true), "the example itself is wrong: cargo keeps it too");
    assert!(!changed(false), "the program still has what somebody else wrote into it");
}

/// The build script asks cargo to look at the library, and cargo calls rustc again.
#[test]
fn files_behind_a_flag_of_the_linker() {
    let Some(archiver) = find_msvc_tools::find_tool("x86_64", "lib.exe") else { println!("no lib.exe, nothing tested"); return };
    let mut bad = Vec::new();
    for (what, arg) in [("whole", "/WHOLEARCHIVE:{d}/native/number.lib"), ("dash", "-WHOLEARCHIVE:{d}/native/number.lib")] {
        let script = format!("fn main() {{ let d = std::env::var(\"CARGO_MANIFEST_DIR\").unwrap().replace('\\\\', \"/\"); println!(\"cargo::rerun-if-changed=native/number.lib\"); println!(\"cargo::rustc-link-arg={arg}\"); }}\n");
        let p = Project::new(&format!("flag {what}"), "a", "", "pub fn show() -> String { String::new() }", &[("app/build.rs", &script), ("app/native/x.txt", ""),
            ("app/src/main.rs", "unsafe extern \"C\" { safe fn native_number() -> u32; }\nfn main() { let _ = middle::show(); println!(\"{}\", native_number()); }\n")]);
        for n in ["1", "2"] {
            let dir = p.root.join("app/made");
            p.write("app/made/x.rs", &format!("#![no_std]\n#[unsafe(no_mangle)] pub extern \"C\" fn native_number() -> u32 {{ {n} }}\n"));
            assert!(Command::new("rustc").current_dir(&dir).args(["--crate-type=lib", "--emit=obj", "-Cpanic=abort", "-Copt-level=1", "-o", "x.obj", "x.rs"]).status().unwrap().success());
            assert!(Command::new(archiver.path()).current_dir(&dir).args(["/NOLOGO", "/OUT:../native/number.lib", "x.obj"]).output().unwrap().status.success());
            p.says(n, &mut bad, &format!("{what}, library says {n}"));
        }
    }
    done(&bad);
}

/// Our own files must not need a longer path than cargo's. Which length is the last one depends on cargo's layout and on the names of rustc's
/// objects, so it is looked for, and then the lengths just below it are built, edited, and built again.
#[test]
fn paths_near_the_limit() {
    let mut bad = Vec::new();
    let p = Project::new("long", "a", "pub fn n() -> u32 { 1 }\n", NUMBER, &[]);
    // Beside the workspace, whose members are all folders in it.
    let top = p.root.parent().unwrap();
    let start = top.to_str().unwrap().len() + 1;
    for release in [false, true] {
        let folder = |tool: bool, length: usize| top.join((if tool { "t" } else { "p" }).repeat(length - start));
        let build = |tool: bool, length: usize| {
            let target = folder(tool, length);
            let mut c = Command::new(env!("CARGO"));
            c.args(["build", "--offline"]).args(release.then_some("--release")).current_dir(&p.root).env("CARGO_TARGET_DIR", &target).env("RAVUST_COLD_DIR", &p.store).env("RAVUST_COLD_PACK", "0").env("RUSTC_WRAPPER", if tool { env!("CARGO_BIN_EXE_ravust") } else { "" }).env_remove("RUSTC_WORKSPACE_WRAPPER").env_remove("RUSTFLAGS");
            let o = c.output().unwrap();
            if !o.status.success() { return Err(String::from_utf8_lossy(&o.stderr).into_owned()); }
            let said = Command::new(target.join(if release { "release" } else { "debug" }).join(format!("app{}", std::env::consts::EXE_SUFFIX))).output().unwrap();
            Ok(String::from_utf8_lossy(&said.stdout).trim().to_owned())
        };
        p.write("base/src/lib.rs", "pub fn n() -> u32 { 1 }\n");
        let last = (start + 50..230).rev().step_by(4).find(|l| { let fine = build(false, *l).is_ok(); let _ = fs::remove_dir_all(folder(false, *l)); fine }).unwrap();
        println!("release: {release}, cargo can build with {last} letters");
        for length in (0..9).map(|i| last - i * 5) {
            for n in ["1", "2", "3"] {
                p.write("base/src/lib.rs", &format!("pub fn n() -> u32 {{ {n} }}\n"));
                match build(true, length) { Ok(said) if said == n => {} Ok(said) => bad.push(format!("{length} letters, release {release}: {said} for {n}")), Err(e) => { bad.push(format!("{length} letters, release {release}, version {n}\n{e}")); break; } }
            }
            let _ = fs::remove_dir_all(folder(true, length));
        }
    }
    done(&bad);
}

/// A macro sees the project's folder in a variable that rustc never mentions, and makes a number of it.
#[test]
fn a_number_that_a_macro_makes_of_the_folder() {
    let mut bad = Vec::new();
    let mac = a_macro("length", "let _ = t; std::env::var(\"CARGO_MANIFEST_DIR\").unwrap().len().to_string().parse().unwrap()");
    for (what, base, app) in [("library", "pub fn n() -> usize { mac::length!() }\n", "fn main() { println!(\"{}\", middle::show()); }\n"), ("program", "pub fn n() -> usize { 0 }\n", "fn main() { let _ = middle::show(); println!(\"{}\", mac::length!()); }\n")] {
        for folder in ["a", "longer"] {
            let p = Project::new(&format!("folder by a macro, {what}").replace([',', ' '], "-"), folder, base, NUMBER, &[("base/Cargo.toml", &toml("base", if what == "library" { &["mac"] } else { &[] }, "")), ("app/Cargo.toml", &toml("app", if what == "library" { &["middle"] } else { &["middle", "mac"] }, "")),
                ("app/src/main.rs", app), ("mac/Cargo.toml", &toml("mac", &[], "[lib]\nproc-macro = true")), ("mac/src/lib.rs", &mac)]);
            if let (_, Some(w)) = p.both() { bad.push(format!("{what} in the folder {folder}: {w}")); }
        }
    }
    done(&bad);
}

/// A build with an error writes the list of files that rustc read, and then the text of before is put back. Cargo must still know of the file
/// that only this text names. `between`: something else is built after the error.
#[test]
fn a_file_after_an_error_and_back() {
    let mut bad = Vec::new();
    for between in [false, true] {
        for folder in ["base", "app"] {
            let (file, full, broken, other) = if folder == "base" { ("base/src/lib.rs", "mod b;\npub fn n() -> u32 { b::n() }\n", "pub fn n() -> u32 { \"no number\" }\n", "pub fn n() -> u32 { 7 }\n") }
                else { ("app/src/main.rs", "mod b;\nfn main() { let _ = middle::show(); println!(\"{}\", b::n()); }\n", "fn main() { let _: u32 = middle::show(); }\n", "fn main() { let _ = middle::show(); println!(\"7\"); }\n") };
            let module = if folder == "base" { "base/src/b.rs" } else { "app/src/b.rs" };
            let what = format!("{folder}, something else in between: {between}");
            let p = Project::new(&format!("after an error {folder} {between}"), "a", "pub fn n() -> u32 { 0 }\n", NUMBER, &[(module, "pub fn n() -> u32 { 1 }\n"), (file, full)]);
            p.says("1", &mut bad, &format!("{what}, first"));
            p.write(file, broken);
            assert!(!p.start().wait().unwrap().success(), "the example itself is wrong");
            if between { p.write(file, other); p.says("7", &mut bad, &format!("{what}, another text")); }
            p.write(file, full);
            p.says("1", &mut bad, &format!("{what}, back"));
            for n in ["2", "3"] { p.write(module, &format!("pub fn n() -> u32 {{ {n} }}\n")); p.says(n, &mut bad, &format!("{what}, module says {n}")); }
        }
    }
    done(&bad);
}

/// The macro reads what stood there for a moment. Before and after the build the file is the same.
#[test]
fn a_file_of_a_macro_changed_and_changed_back() {
    let mut bad = Vec::new();
    let mac = a_macro("number", &format!("{SAY} let _ = t; wait(); let n = std::fs::read_to_string(format!(\"{{top}}/number.txt\")).unwrap(); wait(); n.trim().parse().unwrap()"));
    for folder in ["base", "app"] {
        let p = Project::new(&format!("changed back {folder}"), "a", if folder == "base" { "pub fn n() -> u32 { mac::number!() }\n" } else { "pub fn n() -> u32 { 0 }\n" }, NUMBER, &[("base/Cargo.toml", &toml("base", if folder == "base" { &["mac"] } else { &[] }, "")), ("app/Cargo.toml", &toml("app", if folder == "app" { &["middle", "mac"] } else { &["middle"] }, "")),
            ("app/src/main.rs", if folder == "base" { "fn main() { println!(\"{}\", middle::show()); }\n" } else { "fn main() { let _ = middle::show(); println!(\"{}\", mac::number!()); }\n" }), ("mac/Cargo.toml", &toml("mac", &[], "[lib]\nproc-macro = true")), ("mac/src/lib.rs", &mac)]);
        let file = format!("{folder}/number.txt");
        p.write(&file, "1");
        during(&p, &|| { p.write(&file, "2"); std::thread::sleep(Duration::from_secs(3)); p.write(&file, "1"); });
        for n in ["1", "2"] { p.write(&file, n); p.clean(); p.says(n, &mut bad, &format!("{folder}, number {n}")); }
    }
    done(&bad);
}

/// `dotenv!("MCP_SERVER")` and its like: the crate's source names the variable, the macro asks for it, and the name begins like those that
/// terminals and agents set.
#[test]
fn a_variable_of_the_project_with_a_name_like_those_of_the_window() {
    let mut bad = Vec::new();
    let mac = a_macro("dotenv", "std::env::var(t.to_string().trim_matches('\"')).unwrap().parse().unwrap()");
    for name in ["MCP_SERVER_PORT", "CLAUDE_MAX_TOKENS", "CHROME_VERSION", "CURSOR_SIZE", "SSH_PORT", "TERM_YEARS"] {
        let mut p = Project::new(&format!("like the window {name}"), "a", &format!("pub fn n() -> u32 {{ mac::dotenv!(\"{name}\") }}\n"), NUMBER, &[("base/Cargo.toml", &toml("base", &["mac"], "")), ("mac/Cargo.toml", &toml("mac", &[], "[lib]\nproc-macro = true")), ("mac/src/lib.rs", &mac)]);
        for n in ["1", "2"] { p.env = vec![(name, n.to_owned())]; p.says(n, &mut bad, &format!("{name} is {n}")); p.clean(); }
    }
    done(&bad);
}

/// The program was kept by a build into one target folder and is linked in another one of the same checkout. It must take the libraries that lie there. People and
/// tools write the folder in many ways, and rustc hands the linker its own.
#[cfg(windows)]
#[test]
fn a_kept_program_in_another_target_folder() {
    let mut bad = Vec::new();
    // The last one is `--target-dir with/one`, as people type it.
    let ways: [(&str, fn(&str) -> String); 6] = [("backslashes", |t| t.replace('/', "\\")), ("slashes", |t| t.replace('\\', "/")), ("both", |t| { let t = t.replace('\\', "/"); let (a, b) = t.split_at(t.len() / 2); a.replace('/', "\\") + b }), ("small letters", |t| t.replace('/', "\\").to_lowercase()), ("a step back", |t| format!("{t}\\..\\{}", t.rsplit(['/', '\\']).next().unwrap())), ("from here", |t| { let t = t.replace('\\', "/"); t[t.rfind("/with/").unwrap() + 1..].to_owned() })];
    for (what, way) in ways {
        // rustc names the libraries that the program uses itself in another way than those below them.
        let show = |n: u32| format!("pub fn show() -> String {{ (base::n() + {n}).to_string() }}\n");
        let p = Project::new(&format!("two-targets-{what}").replace(' ', "-"), "a", "pub fn n() -> u32 { 0 }\n", &show(1), &[]);
        let build = |folder: &str| {
            let target = way(p.root.join("with").join(folder).to_str().unwrap());
            let log = p.root.join("log");
            let _ = fs::remove_file(&log);
            let o = Command::new(env!("CARGO")).args(["run", "--offline"]).current_dir(&p.root).env("CARGO_TARGET_DIR", target).env("RAVUST_LOG", &log).env("RAVUST_COLD_DIR", &p.store).env("RAVUST_COLD_PACK", "0").env("RUSTC_WRAPPER", env!("CARGO_BIN_EXE_ravust")).env_remove("RUSTC_WORKSPACE_WRAPPER").env_remove("RUSTFLAGS").output().unwrap();
            assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
            (String::from_utf8_lossy(&o.stdout).trim().to_owned(), fs::read_to_string(&log).unwrap_or_default())
        };
        for (folder, n) in [("one", 1), ("two", 1), ("two", 2), ("one", 3), ("two", 4)] {
            if n > 1 { p.write("middle/src/lib.rs", &show(n)); }
            let (said, log) = build(folder);
            if said != n.to_string() { bad.push(format!("{what}, folder {folder}: {said} for {n}\n{log}")); }
        }
    }
    done(&bad);
}

/// The link in place lays the program's objects into numbered slots and writes last which slot holds which object. A build is stopped in between, and
/// the project goes back to a text whose objects are still there with their size and time.
#[cfg(all(windows, debug_assertions))]
#[test]
fn stopped_while_objects_go_into_their_slots() {
    let mut bad = Vec::new();
    let main = |n: u32| format!("fn own() -> u32 {{ {n} }}\nfn main() {{ println!(\"{{}} {{}}\", own(), middle::show()); }}\n");
    let middle = |n: u32| format!("pub fn show() -> String {{ (base::n() + {n}).to_string() }}\n");
    let mut met = 0;
    // Only the linker ends, or all ends and the mark of the call stays in the program's folder. Back to the last text, or to the one before.
    for (all, back) in [(false, 3), (true, 3), (false, 2), (true, 2)] {
        let what = format!("whole build stopped: {all}, back to {back}");
        let mut p = Project::new(&format!("slots-{all}-{back}"), "a", "pub fn n() -> u32 { 0 }\n", &middle(1), &[("app/src/main.rs", &main(1))]);
        // The first link is an ordinary one, the second makes the program that the third changes. Without this that is done in the quiet.
        p.env = vec![("RAVUST_INPLACE", "now".to_owned())];
        for n in 1..4 { p.write("app/src/main.rs", &main(n)); p.says(&format!("{n} 1"), &mut bad, &format!("{what}, before")); }
        p.write("app/src/main.rs", &main(4));
        p.env.push(("RAVUST_TEST_CUT", "app/slots".to_owned()));
        assert!(!p.start().wait().unwrap().success(), "nothing was stopped, the place is not reached");
        p.env.pop();
        let unit = fs::read_dir(p.root.join("with/debug/.ravust")).unwrap().map(|e| e.unwrap().path()).find(|d| d.file_name().unwrap().to_string_lossy().starts_with("app-")).unwrap();
        if all { fs::write(unit.join("open"), "").unwrap(); }
        // The slots hold the text that was never finished.
        met += 1;
        p.write("app/src/main.rs", &main(back));
        p.says(&format!("{back} 1"), &mut bad, &format!("{what}, back"));
        // Now the program is linked again with the objects that it had.
        p.write("middle/src/lib.rs", &middle(2));
        p.says(&format!("{back} 2"), &mut bad, &format!("{what}, a library edited"));
        p.write("app/src/main.rs", &main(5));
        p.says("5 2", &mut bad, &format!("{what}, edited"));
    }
    println!("{met} builds were stopped");
    done(&bad);
}
