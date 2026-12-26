//! Findings of somebody who only read the source, about the store and about build scripts in it.
#![allow(clippy::unwrap_used, clippy::panic, clippy::expect_used)]
#![cfg(windows)]
mod place;

use place::Place;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, SystemTime};

const QUIET: (&str, &str) = ("RAVUST_COLD_PACK", "0");

/// A package with this build script. The program prints what `text` gives.
fn with_script(name: &str, script: &str, text: &str) -> Place {
    let p = Place::new(name);
    p.write("packages/dep/build.rs", &format!("fn main() {{ let out = std::path::PathBuf::from(std::env::var(\"OUT_DIR\").unwrap()); {script} }}\n"));
    p.write("packages/dep/src/lib.rs", &format!("pub fn text() -> String {{ {text} }}\n"));
    p
}
fn clean(p: &Place, app: &str) { fs::remove_dir_all(p.root.join(app).join("target")).unwrap(); }
/// The same project built by cargo alone.
fn plain(p: &Place, app: &str, env: &[(&str, &str)]) -> String {
    let target = p.root.join("plain");
    let _ = fs::remove_dir_all(&target);
    let o = p.command("cargo", app).args(["run", "--offline"]).env("CARGO_TARGET_DIR", &target).env("RUSTC_WRAPPER", "").envs(env.iter().copied()).output().unwrap();
    assert!(o.status.success(), "the example itself is wrong: {}", String::from_utf8_lossy(&o.stderr));
    String::from_utf8_lossy(&o.stdout).trim().to_owned()
}
fn files(dir: &Path, wanted: &dyn Fn(&str) -> bool) -> Vec<PathBuf> {
    let mut l = Vec::new();
    for e in fs::read_dir(dir).into_iter().flatten().map(|e| e.unwrap()) {
        if e.path().is_dir() { l.extend(files(&e.path(), wanted)); } else if wanted(&e.file_name().to_string_lossy()) { l.push(e.path()); }
    }
    l
}

/// One result of the script can be shared and the next one cannot. What was noted for the first must not stand for the second.
#[test]
fn a_script_whose_result_can_only_sometimes_be_shared() {
    let p = with_script("sometimes", "println!(\"cargo::rerun-if-env-changed=MY_NUMBER\"); let n = std::env::var(\"MY_NUMBER\").unwrap_or(String::from(\"0\")); if n == \"1\" { println!(\"cargo::rerun-if-changed={}\", std::path::absolute(\"../../outside\").unwrap().display()); } std::fs::write(out.join(\"n.rs\"), n).unwrap();",
        "let n: u32 = include!(concat!(env!(\"OUT_DIR\"), \"/n.rs\")); n.to_string()");
    p.write("outside/x.txt", "");
    for (step, n) in [("first", "1"), ("not set", "0"), ("set again", "1"), ("not set again", "0")] {
        let env: Vec<(&str, &str)> = [QUIET].into_iter().chain((n == "1").then_some(("MY_NUMBER", "1"))).collect();
        assert_eq!(plain(&p, "first", &env), n, "the example itself is wrong");
        let (said, log) = p.build("first", &env);
        assert_eq!(said, n, "{step}\n{log}");
    }
}

/// The note beside a script's folder is older than the files in it when somebody has built without the tool in between.
#[test]
fn a_script_after_a_build_without_the_tool() {
    let p = with_script("without", "std::fs::write(out.join(\"n.rs\"), \"1\").unwrap();", "let n: u32 = include!(concat!(env!(\"OUT_DIR\"), \"/n.rs\")); n.to_string()");
    assert_eq!(p.build("first", &[QUIET]).0, "1");
    let script = fs::read_to_string(p.root.join("packages/dep/build.rs")).unwrap();
    p.write("packages/dep/build.rs", &script.replace("\"1\"", "\"2\""));
    assert_eq!(p.build("first", &[QUIET, ("RAVUST_OFF", "1")]).0, "2");
    let library = fs::read_to_string(p.root.join("packages/dep/src/lib.rs")).unwrap();
    p.write("packages/dep/src/lib.rs", &format!("{library}pub fn more() {{}}\n"));
    let (said, log) = p.build("first", &[QUIET]);
    assert_eq!(said, "2", "{log}");
}

/// Somebody edits a package in a vendor folder, and its script has told cargo which file it reads.
#[test]
fn a_file_that_a_vendored_script_announces() {
    let p = with_script("announced", "println!(\"cargo::rerun-if-changed=data.txt\"); std::fs::copy(\"data.txt\", out.join(\"data.txt\")).unwrap();", "include_str!(concat!(env!(\"OUT_DIR\"), \"/data.txt\")).to_owned()");
    for n in ["1", "2", "1"] {
        p.write("packages/dep/data.txt", n);
        assert_eq!(plain(&p, "first", &[]), n, "the example itself is wrong");
        let (said, log) = p.build("first", &[QUIET]);
        assert_eq!(said, n, "{log}");
        clean(&p, "first");
    }
}

/// The same with a file beside the package, which the script names with `..`.
#[test]
fn a_file_beside_a_vendored_package() {
    let p = with_script("beside-the-package", "println!(\"cargo::rerun-if-changed=../../data.txt\"); std::fs::copy(\"../../data.txt\", out.join(\"data.txt\")).unwrap();", "include_str!(concat!(env!(\"OUT_DIR\"), \"/data.txt\")).to_owned()");
    for n in ["1", "2", "1"] {
        p.write("data.txt", n);
        assert_eq!(plain(&p, "first", &[]), n, "the example itself is wrong");
        let (said, log) = p.build("first", &[QUIET]);
        assert_eq!(said, n, "{log}");
        clean(&p, "first");
    }
    // And one that did not change does no harm.
    let (_, log) = p.build("second", &[QUIET]);
    assert!(log.contains("dep script: taken"), "{log}");
}

/// The script has read the file and still works when somebody saves the file. Cargo runs it again, because it notes the time before the start.
#[test]
fn a_file_of_a_script_saved_while_the_script_runs() {
    let script = |top: &Path| format!("println!(\"cargo::rerun-if-changed=../../outside.txt\"); let n = std::fs::read_to_string(\"../../outside.txt\").unwrap(); std::fs::write({:?}, \"\").unwrap(); std::thread::sleep(std::time::Duration::from_secs(2)); std::fs::write(out.join(\"n.txt\"), n).unwrap();", top.join("began"));
    for tool in [false, true] {
        let p = with_script("saved", "", "include_str!(concat!(env!(\"OUT_DIR\"), \"/n.txt\")).to_owned()");
        p.write("packages/dep/build.rs", &format!("fn main() {{ let out = std::path::PathBuf::from(std::env::var(\"OUT_DIR\").unwrap()); {} }}\n", script(&p.root)));
        p.write("outside.txt", "1");
        let run = |app: &str, end: &str| { let mut c = p.command("cargo", app); c.args([end, "--offline"]).envs([QUIET]).stderr(std::process::Stdio::null()); if !tool { c.env("RUSTC_WRAPPER", ""); } c };
        let mut build = run("first", "build").spawn().unwrap();
        while !p.root.join("began").exists() { assert!(build.try_wait().unwrap().is_none(), "the example itself is wrong"); std::thread::sleep(Duration::from_millis(5)); }
        std::thread::sleep(Duration::from_millis(300));
        p.write("outside.txt", "2");
        assert!(build.wait().unwrap().success());
        for app in ["first", "second"] {
            let said = String::from_utf8(run(app, "run").output().unwrap().stdout).unwrap();
            assert_eq!(said.trim(), "2", "{app}, with the tool: {tool}");
        }
    }
}

/// The same with a file of the package, which the key has seen with its old content, just before the script starts.
#[cfg(debug_assertions)]
#[test]
fn a_file_of_a_package_saved_just_before_its_script_runs() {
    let p = with_script("saved-before", "println!(\"cargo::rerun-if-changed=data.txt\"); std::fs::copy(\"data.txt\", out.join(\"data.txt\")).unwrap();", "include_str!(concat!(env!(\"OUT_DIR\"), \"/data.txt\")).to_owned()");
    p.write("packages/dep/data.txt", "1");
    let wait = format!("script/dep|{}", p.root.display());
    let mut build = p.command("cargo", "first").args(["build", "--offline"]).envs([QUIET, ("RAVUST_TEST_WAIT", &wait)]).stderr(std::process::Stdio::null()).spawn().unwrap();
    while !p.root.join("here").exists() { assert!(build.try_wait().unwrap().is_none(), "the example itself is wrong"); std::thread::sleep(Duration::from_millis(5)); }
    p.write("packages/dep/data.txt", "2");
    fs::write(p.root.join("go"), "").unwrap();
    assert!(build.wait().unwrap().success());
    for (app, n) in [("second", "2"), ("first", "1")] {
        p.write("packages/dep/data.txt", n);
        let _ = fs::remove_dir_all(p.root.join(app).join("target"));
        let (said, log) = p.build(app, &[QUIET]);
        assert_eq!(said, n, "{log}");
    }
}

/// Cargo cleans the sources of a package and unpacks them again; what the script had written there is gone then.
#[test]
fn a_script_that_writes_into_its_package() {
    let p = with_script("writes", "drop(out); println!(\"cargo::rerun-if-changed=build.rs\"); std::fs::write(\"src/made.rs\", \"pub const MADE: u32 = 7;\").unwrap();", "MADE.to_string()");
    p.write("packages/dep/src/lib.rs", "include!(\"made.rs\");\npub fn text() -> String { MADE.to_string() }\n");
    let made = p.root.join("packages/dep/src/made.rs");
    for app in ["first", "second"] {
        let _ = fs::remove_file(&made);
        assert_eq!(plain(&p, app, &[]), "7", "the example itself is wrong");
        fs::remove_file(&made).unwrap();
        let (said, log) = p.build(app, &[QUIET]);
        assert_eq!(said, "7", "{log}");
        assert!(made.is_file(), "the script's file is missing\n{log}");
    }
}

/// A run that cannot be shared, or one without the tool, after one that was shared: the folder holds other files than the kept twin.
#[test]
fn a_script_that_runs_again_in_the_same_folder() {
    let away = std::env::temp_dir();
    let script = "println!(\"cargo::rerun-if-env-changed=X\"); println!(\"cargo::rerun-if-changed=build.rs\"); let x = std::env::var(\"X\").unwrap_or(\"0\".into()); if x == \"1\" { println!(\"cargo::rustc-link-search=native={}\", std::env::var(\"AWAY\").unwrap()); } std::fs::write(out.join(\"n.rs\"), format!(\"pub const N: u32 = {x};\")).unwrap();";
    let p = with_script("again-in-place", script, "");
    p.write("packages/dep/src/lib.rs", "include!(concat!(env!(\"OUT_DIR\"), \"/n.rs\"));\npub fn text() -> u32 { N }\n");
    let away = away.to_str().unwrap();
    for x in ["1", "0", "1", "2", "1", "0"] {
        let (said, log) = p.build("first", &[QUIET, ("X", x), ("AWAY", away)]);
        assert_eq!(said, x, "{log}");
    }
    // The tool is off while the script runs, and on again when only a variable of the crate itself changes.
    let p = with_script("again-without", script, "");
    p.write("packages/dep/src/lib.rs", "include!(concat!(env!(\"OUT_DIR\"), \"/n.rs\"));\npub fn text() -> String { format!(\"{N} {}\", option_env!(\"SEEN\").unwrap_or(\"-\")) }\n");
    assert_eq!(p.build("first", &[QUIET, ("X", "2")]).0, "2 -");
    assert_eq!(p.build("first", &[QUIET, ("X", "3"), ("RAVUST_OFF", "1")]).0, "3 -");
    let (said, log) = p.build("first", &[QUIET, ("X", "3"), ("SEEN", "yes")]);
    assert_eq!(said, "3 yes", "{log}");
}

/// Such scripts lay a DLL beside the program.
#[test]
fn a_script_that_writes_into_the_target_folder() {
    let p = with_script("beside", "drop(out); println!(\"cargo::rerun-if-changed=build.rs\"); if let Ok(t) = std::env::var(\"CARGO_TARGET_DIR\") { std::fs::write(std::path::Path::new(&t).join(\"beside.txt\"), \"7\").unwrap(); }", "String::from(\"x\")");
    plain(&p, "first", &[]);
    assert!(p.root.join("plain/beside.txt").is_file(), "the example itself is wrong");
    for app in ["first", "first", "second"] {
        let (_, log) = p.build(app, &[QUIET]);
        assert!(p.root.join(app).join("target/beside.txt").is_file(), "{app}: the script's file is missing\n{log}");
        clean(&p, app);
    }
}

/// Cargo gives every file that it unpacks one and the same time, so a package that was published again looks like the one of before.
#[test]
fn the_same_version_published_again() {
    let p = Place::new("again");
    let home = p.root.join("home");
    let file = home.join("registry/src/private/dep-1.0.0/src/lib.rs");
    p.write("home/registry/src/private/dep-1.0.0/Cargo.toml", "[package]\nname = \"dep\"\nversion = \"1.0.0\"\nedition = \"2024\"\n[workspace]\n");
    p.write("first/Cargo.toml", "[package]\nname = \"app\"\nversion = \"1.0.0\"\nedition = \"2024\"\n[dependencies]\ndep = { path = \"../home/registry/src/private/dep-1.0.0\" }\n[workspace]\n");
    for n in ["1", "2"] {
        p.write("home/registry/src/private/dep-1.0.0/src/lib.rs", &format!("pub fn text() -> u32 {{ {n} }}\n"));
        fs::File::options().write(true).open(&file).unwrap().set_modified(SystemTime::UNIX_EPOCH + Duration::from_secs(1_153_704_088)).unwrap();
        let env = [QUIET, ("CARGO_HOME", home.to_str().unwrap())];
        assert_eq!(plain(&p, "first", &env), n, "the example itself is wrong");
        let (said, log) = p.build("first", &env);
        assert_eq!(said, n, "{log}");
        clean(&p, "first");
    }
}

/// Two compilers whose files have the same names and sizes, as somebody gets who builds rustc at home.
#[test]
fn another_compiler_of_the_same_size() {
    let p = Place::new("compiler");
    p.write("packages/dep/src/lib.rs", "#![allow(unexpected_cfgs)]\npub fn text() -> u32 { if cfg!(second_one) { 2 } else { 1 } }\n");
    let rustc = String::from_utf8(Command::new("rustc").args(["--print", "sysroot"]).output().unwrap().stdout).unwrap();
    let real = Path::new(rustc.trim()).join("bin/rustc.exe");
    let mine = p.root.join("toolchain/bin/rustc.exe");
    for (n, cfg) in [("1", "--cfg=first_one_"), ("2", "--cfg=second_one")] {
        p.write("toolchain/main.rs", &format!("fn main() {{ let s = std::process::Command::new({:?}).args(std::env::args_os().skip(1)).arg({cfg:?}).status().unwrap(); std::process::exit(s.code().unwrap_or(1)); }}\n", real.to_str().unwrap()));
        p.write("toolchain/bin/rustc_driver-0123.dll", &format!("the compiler {n}"));
        let size = fs::metadata(&mine).map(|m| m.len()).ok();
        assert!(Command::new("rustc").args(["--edition=2024", "-Cdebuginfo=0", "-o"]).arg(&mine).arg(p.root.join("toolchain/main.rs")).status().unwrap().success());
        // The linker lays it there, and its size would tell the two apart.
        let _ = fs::remove_file(mine.with_extension("pdb"));
        assert!(size.is_none_or(|s| s == fs::metadata(&mine).unwrap().len()), "the example itself is wrong: another size");
        let env = [QUIET, ("RUSTC", mine.to_str().unwrap())];
        assert_eq!(plain(&p, "first", &env), n, "the example itself is wrong");
        let (said, log) = p.build("first", &env);
        assert_eq!(said, n, "{log}");
        clean(&p, "first");
    }
}

/// The power was cut before the content of a file had reached the drive: it has its length and holds zeros. Small metadata, and a file of a
/// kind that only the script knows.
#[test]
fn small_files_without_content() {
    for end in [".rmeta", "data.bin"] {
        let p = with_script(&format!("zeros-{}", end.trim_start_matches('.')), "println!(\"cargo::rerun-if-changed=build.rs\"); std::fs::write(out.join(\"data.bin\"), \"told\").unwrap();", "std::str::from_utf8(include_bytes!(concat!(env!(\"OUT_DIR\"), \"/data.bin\"))).unwrap().to_owned()");
        // Only a library reads the metadata of the one below; a program reads the library itself.
        for app in ["first", "second"] { p.write(&format!("{app}/src/lib.rs"), "pub fn text() -> String { dep::text() }\n"); p.write(&format!("{app}/src/main.rs"), "fn main() { println!(\"{}\", app::text()); }\n"); }
        assert_eq!(p.build("first", &[QUIET]).0, "told");
        let hit = files(&p.store().join("entry"), &|n| n.ends_with(end));
        assert!(!hit.is_empty(), "{end}: the example itself is wrong");
        for f in hit {
            let time = fs::metadata(&f).unwrap().modified().unwrap();
            fs::write(&f, vec![0; fs::metadata(&f).unwrap().len() as usize]).unwrap();
            fs::File::options().write(true).open(&f).unwrap().set_modified(time).unwrap();
        }
        // The library of the package has gone for lack of room, so it is compiled again with the script's file.
        if end == "data.bin" { for f in files(&p.store().join("entry"), &|n| n.starts_with("libdep") && n.ends_with(".rlib")) { fs::remove_dir_all(f.parent().unwrap()).unwrap(); } }
        let (said, log) = p.build("second", &[QUIET]);
        assert_eq!(said, "told", "{end}\n{log}");
    }
}

/// Some terminals and build servers set a variable to another value every time, and each value gives the scripts a new result.
#[test]
fn many_results_of_a_script_stay_below_the_limit() {
    const LIMIT: u64 = 12_000_000;
    // Three megabytes that no compression makes smaller, other ones every time.
    let p = with_script("limit", "println!(\"cargo::rerun-if-changed=build.rs\"); let mut x = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos() as u64 | 1; let mut d = Vec::new(); while d.len() < 3_000_000 { x ^= x << 13; x ^= x >> 7; x ^= x << 17; d.extend(x.to_le_bytes()); } std::fs::write(out.join(\"data.bin\"), d).unwrap();", "String::from(\"x\")");
    p.build("first", &[QUIET, ("GITHUB_RUN_ID", "0")]);
    fs::write(p.store().join("limit"), LIMIT.to_string()).unwrap();
    let size = || files(&p.store().join("entry"), &|_| true).iter().map(|f| fs::metadata(f).unwrap().len()).sum::<u64>();
    for run in 1..9 {
        clean(&p, "first");
        p.build("first", &[QUIET, ("GITHUB_RUN_ID", &run.to_string())]);
        // The daily look at the size, without waiting for a day.
        let (code, said) = p.ravust(&["clean"]);
        assert_eq!(code, 0, "{said}");
        assert!(size() <= LIMIT, "after {run} builds the store has {} bytes, its limit is {LIMIT}\n{said}", size());
        // And the folder that was just built still works.
        assert_eq!(p.build("first", &[QUIET, ("GITHUB_RUN_ID", &run.to_string())]).0, "x");
    }
}

/// The process that packs the store puts the packed library in place just after a build has looked whether it is packed.
#[cfg(debug_assertions)]
#[test]
fn a_library_that_is_packed_while_it_is_shared() { for how in ["share", "copy"] { packed_while(how); } }
#[cfg(debug_assertions)]
fn packed_while(how: &str) {
    let p = Place::new(&format!("while-{how}"));
    p.build("first", &[QUIET]);
    clean(&p, "first");
    let kept = files(&p.store().join("entry"), &|n| n.starts_with("libdep") && n.ends_with(".rlib")).pop().unwrap();
    let set = |f: &Path, t: SystemTime| fs::File::options().write(true).open(f).unwrap().set_modified(t).unwrap();
    let (raw, time) = (fs::read(&kept).unwrap(), fs::metadata(&kept).unwrap().modified().unwrap());
    for e in p.left() { set(&p.store().join("entry").join(e).join("contents"), SystemTime::now() - Duration::from_secs(2 * 86400)); }
    fs::write(p.store().join("new"), "").unwrap();
    assert!(p.command(env!("CARGO_BIN_EXE_ravust"), "first").arg("tidy-store").arg(p.store()).status().unwrap().success());
    let packed = fs::read(&kept).unwrap();
    assert!(packed.starts_with(b"ravust packed"), "the example itself is wrong: it was not packed");
    // In one step, as the store does it.
    let put = |data: &[u8]| { let new = p.root.join("new-file"); fs::write(&new, data).unwrap(); set(&new, time); fs::rename(&new, &kept).unwrap(); };
    put(&raw);
    let wait = format!("{how}/{}|{}", kept.file_name().unwrap().to_str().unwrap(), p.root.display());
    let mut build = p.command("cargo", "second").args(["build", "--offline"]).envs([QUIET, ("RAVUST_TEST_WAIT", &wait), if how == "copy" { ("RAVUST_COLD_COPY", "1") } else { QUIET }]).stderr(std::process::Stdio::piped()).spawn().unwrap();
    while !p.root.join("here").exists() { assert!(build.try_wait().unwrap().is_none(), "the example itself is wrong: nothing was shared"); std::thread::sleep(Duration::from_millis(5)); }
    put(&packed);
    fs::write(p.root.join("go"), "").unwrap();
    let o = build.wait_with_output().unwrap();
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    assert_eq!(p.build("second", &[QUIET]).0, "from the package");
}

/// Variables that look like those of a window or a run, read by a script whose program does not hold the whole name.
#[test]
fn a_script_that_reads_a_variable_without_holding_its_name() {
    let mut bad = Vec::new();
    for (what, script) in [
        ("all with a beginning", "let n: String = std::env::vars().filter(|(k, _)| k.starts_with(\"GHOSTTY_\")).map(|(_, v)| v).collect();"),
        ("put together", "let n = std::env::var([\"GHOSTTY\", \"SERVER\"].join(\"_\")).unwrap();"),
        ("the name in a file", "let n = std::env::var(std::fs::read_to_string(\"name.txt\").unwrap().trim()).unwrap();"),
        ("read by a program that it starts", "let n = String::from_utf8(std::process::Command::new(\"cmd\").args([\"/c\", \".\\\\show.cmd\"]).output().unwrap().stdout).unwrap();"),
    ] {
        let p = with_script(&format!("holds-{}", what.replace(' ', "-")), &format!("println!(\"cargo::rerun-if-changed=build.rs\"); {script} std::fs::write(out.join(\"n.rs\"), n.trim()).unwrap();"), "let n: u32 = include!(concat!(env!(\"OUT_DIR\"), \"/n.rs\")); n.to_string()");
        p.write("packages/dep/name.txt", "GHOSTTY_SERVER");
        p.write("packages/dep/show.cmd", "@echo %GHOSTTY_SERVER%\r\n");
        for n in ["1", "2"] {
            let env = [QUIET, ("GHOSTTY_SERVER", n)];
            assert_eq!(plain(&p, "first", &env), n, "{what}: the example itself is wrong");
            let (said, log) = p.build("first", &env);
            if said != n { bad.push(format!("{what}: {said} for {n}\n{log}")); }
            clean(&p, "first");
        }
    }
    assert!(bad.is_empty(), "{} are wrong\n{}", bad.len(), bad.join("\n"));
}

/// With `CARGO_TARGET_DIR` set, a script that knows this name runs in every folder (every script with `autocfg` does). What it makes is the
/// same, so the crate that takes it in is the same too, and all crates above it.
#[test]
fn a_script_that_could_ask_for_the_target_folder() {
    let p = with_script("could-ask", "let t = std::env::var_os(\"CARGO_TARGET_DIR\"); if t.is_some_and(|t| out.starts_with(\"nowhere\") && !t.is_empty()) { return; } std::fs::create_dir_all(out.join(\"in\")).unwrap(); std::fs::write(out.join(\"in/n.rs\"), std::env::var(\"MY_NUMBER\").unwrap_or(String::from(\"7\"))).unwrap(); println!(\"cargo::rerun-if-env-changed=MY_NUMBER\");",
        "let n: u32 = include!(concat!(env!(\"OUT_DIR\"), \"/in/n.rs\")); format!(\"{n} true\")");
    assert_eq!(p.build("first", &[QUIET]).0, "7 true");
    let (said, log) = p.build("second", &[QUIET]);
    assert!(said == "7 true" && log.contains("script: run") && log.contains("dep lib: taken"), "{said}\n{log}");
    // Another content is another crate, in both folders.
    for (app, n) in [("second", "8"), ("first", "8"), ("first", "7"), ("second", "7")] {
        let env = [QUIET, ("MY_NUMBER", n)];
        assert_eq!(plain(&p, app, &env), format!("{n} true"), "the example itself is wrong");
        let (said, log) = p.build(app, &env);
        assert_eq!(said, format!("{n} true"), "{log}");
    }
}

/// The same script writes beside its folder or names the folder in a file: then the result belongs to this folder alone.
#[test]
fn a_script_that_uses_the_target_folder() {
    for (name, script, text) in [
        ("climbs", "let _ = std::env::var(\"CARGO_TARGET_DIR\"); std::fs::write(out.join(\"../n.rs\"), \"7\").unwrap();", "let n: u32 = include!(concat!(env!(\"OUT_DIR\"), \"/../n.rs\")); n.to_string()"),
        ("deep", "let t = std::env::var(\"CARGO_TARGET_DIR\").unwrap(); std::fs::write(std::path::Path::new(&t).join(\"n.rs\"), \"7\").unwrap(); let up = \"../\".repeat(out.strip_prefix(&t).unwrap().components().count()); std::fs::write(out.join(\"up.rs\"), format!(\"include!(concat!(env!(\\\"OUT_DIR\\\"), \\\"/{up}n.rs\\\"))\")).unwrap();", "let n: u32 = include!(concat!(env!(\"OUT_DIR\"), \"/up.rs\")); n.to_string()"),
        ("names", "let t = std::env::var(\"CARGO_TARGET_DIR\").unwrap(); std::fs::write(std::path::Path::new(&t).join(\"n.txt\"), \"7\").unwrap(); std::fs::write(out.join(\"n.rs\"), format!(\"{:?}\", std::path::Path::new(&t).join(\"n.txt\"))).unwrap();", "std::fs::read_to_string(include!(concat!(env!(\"OUT_DIR\"), \"/n.rs\"))).unwrap()"),
    ] {
        let p = with_script(name, script, text);
        assert_eq!(plain(&p, "first", &[]), "7", "the example itself is wrong");
        for app in ["first", "second", "first"] {
            let (said, log) = p.build(app, &[QUIET]);
            assert_eq!(said, "7", "{name} {app}\n{log}");
            if app == "second" { clean(&p, "first"); assert_eq!(p.build("second", &[QUIET]).0, "7", "{name}"); }
        }
    }
}

/// The program finds a file at run time by a way that begins at `OUT_DIR` and climbs. Nothing fails at compile time then.
#[test]
fn a_file_found_by_climbing_when_the_program_runs() {
    let mut bad = Vec::new();
    // `beside`: the script writes next to its folder, and has done so before. `top`: into the target folder.
    for (name, script, text) in [
        ("beside", "let _ = std::env::var(\"CARGO_TARGET_DIR\"); println!(\"cargo::rerun-if-env-changed=MY_NUMBER\"); std::fs::write(out.join(\"../n.txt\"), std::env::var(\"MY_NUMBER\").unwrap_or(String::from(\"7\"))).unwrap();",
            "std::fs::read_to_string(std::path::Path::new(env!(\"OUT_DIR\")).parent().unwrap().join(\"n.txt\")).unwrap_or(String::from(\"nothing there\"))"),
        ("top", "println!(\"cargo::rerun-if-env-changed=MY_NUMBER\"); let t = std::env::var(\"CARGO_TARGET_DIR\").unwrap(); std::fs::write(std::path::Path::new(&t).join(\"n.txt\"), std::env::var(\"MY_NUMBER\").unwrap_or(String::from(\"7\"))).unwrap();",
            "std::path::Path::new(env!(\"OUT_DIR\")).ancestors().find_map(|d| std::fs::read_to_string(d.join(\"n.txt\")).ok()).unwrap_or(String::from(\"nothing there\"))"),
    ] {
        let p = with_script(&format!("climb-{name}"), script, text);
        for n in ["7", "8", "7"] {
            let env = [QUIET, ("MY_NUMBER", n)];
            let (right, said) = (plain(&p, "first", &env), p.build("first", &env));
            if said.0 != right { bad.push(format!("{name}, {n}: {:?} with the tool, {right:?} without\n{}", said.0, said.1)); }
        }
    }
    assert!(bad.is_empty(), "{} are wrong\n{}", bad.len(), bad.join("\n"));
}

/// A macro that writes into `OUT_DIR` itself, or lists it.
#[test]
fn a_macro_that_writes_into_the_folder_of_the_script() {
    let mut bad = Vec::new();
    let p = with_script("macro-writes", "let _ = std::env::var(\"CARGO_TARGET_DIR\"); std::fs::write(out.join(\"n.txt\"), \"7\").unwrap();", "mac::count!().to_string()");
    p.write("packages/mac/Cargo.toml", "[package]\nname = \"mac\"\nversion = \"0.1.0\"\nedition = \"2024\"\n[lib]\nproc-macro = true\n");
    p.write("packages/mac/src/lib.rs", "extern crate proc_macro; use proc_macro::TokenStream;\n#[proc_macro] pub fn count(_: TokenStream) -> TokenStream { let d = std::path::PathBuf::from(std::env::var(\"OUT_DIR\").unwrap()); let n = std::fs::read_dir(&d).unwrap().count(); std::fs::write(d.join(format!(\"more{n}\")), \"\").unwrap(); n.to_string().parse().unwrap() }\n");
    let toml = fs::read_to_string(p.root.join("packages/dep/Cargo.toml")).unwrap();
    p.write("packages/dep/Cargo.toml", &format!("{toml}\n[dependencies]\nmac = {{ path = \"../mac\" }}\n"));
    for app in ["first", "second", "first"] {
        clean_if(&p, app);
        let (right, said) = (plain(&p, app, &[QUIET]), p.build(app, &[QUIET]));
        if said.0 != right { bad.push(format!("{app}: {:?} with the tool, {right:?} without\n{}", said.0, said.1)); }
    }
    assert!(bad.is_empty(), "{} are wrong\n{}", bad.len(), bad.join("\n"));
}
fn clean_if(p: &Place, app: &str) { let _ = fs::remove_dir_all(p.root.join(app).join("target")); }
