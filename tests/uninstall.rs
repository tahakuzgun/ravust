//! After `uninstall` nothing of the tool is left, and cargo goes on.
#![allow(clippy::unwrap_used, clippy::panic, clippy::expect_used)]
#![cfg(windows)]
mod place;

use place::Place;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

fn files(d: &Path, all: &mut Vec<PathBuf>) { for e in fs::read_dir(d).unwrap().map(|e| e.unwrap().path()) { if e.is_dir() { files(&e, all); } all.push(e); } }

#[test]
fn nothing_is_left() {
    let p = Place::new("uninstall");
    p.write("packages/dep/build.rs", "fn main() { println!(\"cargo::rerun-if-env-changed=ASKED\"); println!(\"cargo::rustc-env=MADE={}\", std::env::var(\"ASKED\").unwrap_or(\"none\".into())); }\n");
    p.write("packages/dep/src/lib.rs", "pub fn text() -> &'static str { env!(\"MADE\") }\n");
    p.write("home/config.toml", "[net]\nretry = 2\n");
    let run = |program: &str, app: &str, args: &[&str], asked: &str| {
        let mut c = p.command(program, app);
        c.args(args).env_remove("RUSTC_WRAPPER").env_remove("RAVUST_COLD_LOG").env("CARGO_HOME", p.root.join("home")).env("ASKED", asked).env("RAVUST_COLD_PACK", "0");
        let o = c.output().unwrap();
        let said = format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr));
        assert!(o.status.success(), "{program} {args:?}\n{said}");
        said
    };
    let ravust = env!("CARGO_BIN_EXE_ravust");
    // One project for itself, the other through the setting for everything.
    run(ravust, "first", &["setup", "--here"], "");
    run("cargo", "first", &["run", "--offline"], "one");
    run(ravust, "second", &["setup"], "");
    assert!(run("cargo", "second", &["run", "--offline"], "one").contains("one"));
    run("cargo", "second", &["run", "--offline"], "two");
    // Something of somebody else in the folder of the store.
    p.write("store/mine.txt", "not of this tool");
    let said = run(ravust, "second", &["uninstall"], "");
    assert!(said.contains("cargo uninstall ravust"), "{said}");
    assert_eq!(fs::read_to_string(p.root.join("home/config.toml")).unwrap(), "[net]\nretry = 2\n");
    assert!(!p.root.join("first/.cargo").exists());
    let mut all = Vec::new();
    files(&p.root, &mut all);
    let ours: Vec<_> = all.iter().filter(|f| { let n = f.file_name().unwrap().to_string_lossy().into_owned(); n.contains("ravust") || n.contains(".real") || n.ends_with(".below") || n.ends_with(".was") || f.parent() == Some(&p.store()) && n != "mine.txt" }).collect();
    assert!(ours.is_empty(), "{ours:?}\n{said}");
    // Cargo is content with what it finds, and a script that runs again is the real one.
    let said = run("cargo", "second", &["build", "--offline", "-v"], "two");
    assert!(!said.contains("Running"), "{said}");
    assert!(run("cargo", "second", &["run", "--offline"], "three").contains("three") && run("cargo", "first", &["run", "--offline"], "three").contains("three"));
    assert_eq!(fs::read_dir(p.store()).unwrap().count(), 1, "the store has not come back");
    // Twice does no harm.
    run(ravust, "first", &["uninstall"], "");
}

/// What lies in the place of a build script is no copy of the tool, and when somebody has simply deleted the tool, the script runs all the same.
#[test]
fn a_script_when_the_tool_is_gone() {
    let p = Place::new("gone");
    p.write("packages/dep/build.rs", "fn main() { println!(\"cargo::rerun-if-env-changed=ASKED\"); println!(\"cargo::rustc-env=MADE={}\", std::env::var(\"ASKED\").unwrap_or(\"none\".into())); }\n");
    p.write("packages/dep/src/lib.rs", "pub fn text() -> &'static str { env!(\"MADE\") }\n");
    let mine = p.root.join("ravust.exe");
    fs::copy(env!("CARGO_BIN_EXE_ravust"), &mine).unwrap();
    let (said, log) = p.build("first", &[("RUSTC_WRAPPER", mine.to_str().unwrap()), ("ASKED", "one"), ("RAVUST_COLD_PACK", "0")]);
    assert!(said == "one" && log.contains("script: "), "{said}\n{log}");
    let mut all = Vec::new();
    files(&p.root.join("first/target"), &mut all);
    let size = |f: &PathBuf| fs::metadata(f).unwrap().len();
    let there: Vec<_> = all.iter().filter(|f| { let n = f.file_name().unwrap().to_string_lossy().into_owned(); n.starts_with("build") && n.ends_with(".exe") }).map(|f| (f.strip_prefix(&p.root).unwrap(), size(f))).collect();
    assert!(there.len() > 1 && there.iter().all(|f| f.1 < 1 << 20 && f.1 * 5 < size(&mine)), "{there:?}");
    fs::remove_file(&mine).unwrap();
    for asked in ["two", "three"] { assert_eq!(p.build("first", &[("RUSTC_WRAPPER", ""), ("ASKED", asked)]).0, asked); }
    // Nor does it lie to cargo when its script is not there.
    for f in all.iter().filter(|f| f.to_string_lossy().contains(".real.exe")) { fs::remove_file(f).unwrap(); }
    let o = p.command("cargo", "first").args(["build", "--offline"]).env("RUSTC_WRAPPER", "").env("ASKED", "four").output().unwrap();
    assert!(!o.status.success());
}

/// The program can be replaced while the work after a build waits or runs, as `cargo install` does it, and `uninstall` ends that work.
#[test]
fn a_new_version_while_the_old_one_works() {
    let p = Place::new("upgrade");
    let mine = p.root.join("ravust.exe");
    fs::copy(env!("CARGO_BIN_EXE_ravust"), &mine).unwrap();
    let env = [("RUSTC_WRAPPER", mine.to_str().unwrap())];
    p.build("first", &env);
    assert!(p.is_working());
    fs::copy(env!("CARGO_BIN_EXE_ravust"), p.root.join("new.exe")).unwrap();
    fs::rename(p.root.join("new.exe"), &mine).unwrap();
    assert!(p.is_working(), "it goes on");
    // Both versions use one store.
    let (said, log) = p.build("second", &env);
    assert!(said == "from the package" && log.contains("dep lib: taken"), "{log}");
    let begun = std::time::Instant::now();
    assert_eq!(p.command(mine.to_str().unwrap(), "first").arg("uninstall").env("CARGO_HOME", p.root.join("home")).status().unwrap().code(), Some(0));
    assert!(begun.elapsed().as_secs() < 30 && !p.store().exists());
    let left: Vec<_> = fs::read_dir(p.temp()).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).filter(|n| n.starts_with("ravust-")).collect();
    assert!(left.is_empty(), "{left:?}");
}

/// Copies, locks and argument files lie in the folder for temporary files. They go too, also when somebody has deleted the store by hand.
#[test]
fn nothing_in_the_folder_for_temporary_files() {
    let mut bad = Vec::new();
    for by_hand in [false, true] {
        let p = Place::new(if by_hand { "temp by hand" } else { "temp" });
        let mine = p.root.join("ravust.exe");
        fs::copy(env!("CARGO_BIN_EXE_ravust"), &mine).unwrap();
        // `RAVUST_ONCE=0`: on a full computer this small link counts as a long one, and an image of the packages took longer than the test waits.
        let env = [("RUSTC_WRAPPER", mine.to_str().unwrap()), ("RAVUST_INPLACE", "now"), ("RAVUST_ONCE", "0")];
        p.build("first", &env);
        let main = fs::read_to_string(p.root.join("first/src/main.rs")).unwrap();
        for n in 0..3 { p.write("first/src/main.rs", &format!("{main}\n#[used] static N: u32 = {n};\n")); p.build("first", &env); }
        for _ in 0..600 { if !p.is_working() { break; } std::thread::sleep(std::time::Duration::from_millis(100)); }
        assert!(!p.is_working(), "the quiet work does not end");
        if by_hand { fs::remove_dir_all(p.store()).unwrap(); }
        let o = p.command(mine.to_str().unwrap(), "first").arg("uninstall").env("CARGO_HOME", p.root.join("home")).output().unwrap();
        assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
        let left: Vec<_> = fs::read_dir(p.temp()).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).filter(|n| n.starts_with("ravust")).collect();
        if !left.is_empty() { bad.push(format!("store deleted by hand: {by_hand}, left: {left:?}")); }
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

/// Another project is being linked meanwhile. The file with the arguments of its linker lies in the folder for temporary files, too, and stays until that link is done.
#[test]
fn a_link_of_another_project_goes_on() {
    let p = Place::new("linked-meanwhile");
    p.write("slow.rs", "fn main() { let a = std::env::args().nth(1).unwrap(); std::fs::write(\"began\", \"\").unwrap(); while !std::path::Path::new(\"go\").exists() { std::thread::sleep(std::time::Duration::from_millis(20)); } std::fs::write(\"said\", if std::fs::read(a.trim_start_matches('@')).is_ok() { \"there\" } else { \"gone\" }).unwrap(); }\n");
    assert!(Command::new("rustc").args(["slow.rs", "-o", "slow.exe"]).current_dir(&p.root).status().unwrap().success());
    fs::create_dir_all(p.root.join("crate")).unwrap();
    let mut link = Command::new(env!("CARGO_BIN_EXE_ravust")).arg("/OUT:program.exe").current_dir(&p.root).env("RAVUST_LINK_DIR", p.root.join("crate")).env("RAVUST_LINKER", p.root.join("slow.exe")).env("TEMP", p.temp()).env("TMP", p.temp()).spawn().unwrap();
    for i in 0.. { if p.root.join("began").exists() { break; } assert!(i < 3000 && link.try_wait().unwrap().is_none(), "the linker did not begin"); std::thread::sleep(std::time::Duration::from_millis(20)); }
    let o = p.command(env!("CARGO_BIN_EXE_ravust"), "first").arg("uninstall").env("CARGO_HOME", p.root.join("home")).output().unwrap();
    p.write("go", "");
    assert!(link.wait().unwrap().success() && o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    assert_eq!(fs::read_to_string(p.root.join("said")).unwrap(), "there");
    assert!(!fs::read_dir(p.temp()).unwrap().any(|e| e.unwrap().file_name().to_string_lossy().contains("-link-")), "it is left behind");
}
