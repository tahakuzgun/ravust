//! Packages of another branch leave the target folder after some days (`src/cold/old.rs`), and the way back compiles nothing.
#![allow(clippy::unwrap_used, clippy::panic)]

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, SystemTime};

struct Place { root: PathBuf }

fn walk(d: &Path) -> Vec<PathBuf> { fs::read_dir(d).into_iter().flatten().filter_map(Result::ok).map(|e| e.path()).flat_map(|p| if p.is_dir() { walk(&p) } else { vec![p] }).collect() }

impl Place {
    fn write(&self, file: &str, text: &str) {
        let f = self.root.join(file);
        fs::create_dir_all(f.parent().unwrap()).unwrap();
        std::thread::sleep(Duration::from_millis(20));
        fs::write(f, text).unwrap();
    }
    fn command(&self, program: &str) -> Command {
        let mut c = Command::new(program);
        for v in ["RUSTC_WORKSPACE_WRAPPER", "RUSTFLAGS", "CARGO_INCREMENTAL"] { c.env_remove(v); }
        c.current_dir(self.root.join("app")).env("CARGO_TARGET_DIR", self.root.join("target")).env("RUSTC_WRAPPER", env!("CARGO_BIN_EXE_ravust")).env("RAVUST_COLD_DIR", self.root.join("store"))
            .env("RAVUST_COLD_PACKAGES", self.root.join("packages")).env("RAVUST_COLD_LOG", self.root.join("log")).env("RAVUST_TEST_CARGO", "nobody.exe").env("RAVUST_COLD_PACK", "0");
        c
    }
    /// What the program says, and what the store did.
    fn run(&self) -> (String, String) {
        let _ = fs::remove_file(self.root.join("log"));
        let o = self.command("cargo").args(["run", "--offline"]).output().unwrap();
        assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
        (String::from_utf8_lossy(&o.stdout).trim().to_owned(), fs::read_to_string(self.root.join("log")).unwrap_or_default())
    }
    fn tidy(&self) { let _ = fs::remove_file(self.root.join("log")); assert!(self.command(env!("CARGO_BIN_EXE_ravust")).arg("tidy-store").arg(self.root.join("store")).env_remove("RAVUST_COLD_PACK").status().unwrap().success()); }
    /// The app with one of the two forms of a package.
    fn branch(&self, more: bool) { self.write("app/Cargo.toml", &format!("[package]\nname = \"app\"\nversion = \"0.1.0\"\nedition = \"2024\"\n[dependencies]\ndep = {{ version = \"0.1.0\"{} }}\nsame = \"0.1.0\"\n[workspace]\n", if more { ", features = [\"more\"]" } else { "" })); }
    fn libraries(&self) -> Vec<String> {
        let mut l: Vec<String> = walk(&self.root.join("target/debug/build")).iter().filter(|f| f.extension().is_some_and(|e| e == "rlib" || e == "dll")).map(|f| f.file_name().unwrap().to_string_lossy().split('-').next().unwrap().to_owned()).collect();
        l.sort();
        l
    }
}

fn project(name: &str) -> Place {
    let p = Place { root: Path::new(env!("CARGO_TARGET_TMPDIR")).join("old").join(name) };
    let _ = fs::remove_dir_all(&p.root);
    let package = |name: &str, rest: &str, lib: &str| {
        p.write(&format!("packages/{name}/Cargo.toml"), &format!("[package]\nname = \"{name}\"\nversion = \"0.1.0\"\nedition = \"2024\"\n{rest}"));
        p.write(&format!("packages/{name}/.cargo-checksum.json"), "{\"files\":{}}");
        p.write(&format!("packages/{name}/src/lib.rs"), lib);
    };
    package("low", "[features]\nmore = []\n", "pub fn low() -> u32 { if cfg!(feature = \"more\") { 2 } else { 1 } }");
    package("same", "", "pub fn same() -> u32 { 7 }");
    package("helper", "", "pub fn say() { println!(\"cargo::rustc-env=SAID=yes\"); }");
    package("mac", "[lib]\nproc-macro = true\n", "#[proc_macro] pub fn three(_: proc_macro::TokenStream) -> proc_macro::TokenStream { \"3\".parse().unwrap() }");
    package("dep", "[features]\nmore = [\"low/more\"]\n[dependencies]\nlow = \"0.1.0\"\nmac = \"0.1.0\"\n[build-dependencies]\nhelper = \"0.1.0\"\n", "pub fn dep() -> String { format!(\"{} {} {}\", low::low(), mac::three!(), env!(\"SAID\")) }");
    p.write("packages/dep/build.rs", "fn main() { helper::say() }");
    p.write("app/.cargo/config.toml", &format!("[source.crates-io]\nreplace-with = \"folder\"\n[source.folder]\ndirectory = '{}'\n", p.root.join("packages").display()));
    p.write("app/src/main.rs", "fn main() { println!(\"{} {}\", dep::dep(), same::same()); }");
    p
}

#[test]
#[cfg_attr(not(windows), ignore = "not switched on there yet")]
fn packages_of_another_branch() {
    let p = project("branch");
    p.branch(false);
    assert_eq!(p.run().0, "1 3 yes 7");
    p.tidy();
    let one = p.libraries();
    p.branch(true);
    let notes: Vec<PathBuf> = walk(&p.root.join("target/debug/build/app")).into_iter().filter(|f| f.extension().is_some_and(|e| e == "json")).collect();
    assert_eq!(p.run().0, "2 3 yes 7");
    let two = p.libraries();
    assert_eq!((one, two.clone()), (["libdep", "libhelper", "liblow", "libsame", "mac"].map(str::to_owned).to_vec(), ["libdep", "libdep", "libhelper", "liblow", "liblow", "libsame", "mac"].map(str::to_owned).to_vec()));
    p.tidy();
    assert_eq!(p.libraries(), two, "somebody may go back today");
    assert!(!notes.is_empty());
    for n in &notes { fs::File::options().write(true).open(n).unwrap().set_modified(SystemTime::now() - Duration::from_secs(4 * 24 * 3600)).unwrap(); }
    // While cargo is in there nothing leaves.
    let lock = fs::File::options().read(true).write(true).open(p.root.join("target/debug/.cargo-lock")).unwrap();
    lock.lock().unwrap();
    p.tidy();
    assert_eq!(p.libraries(), two);
    drop(lock);
    p.tidy();
    assert_eq!(p.libraries(), ["libdep", "libhelper", "liblow", "libsame", "mac"]);
    let (said, log) = p.run();
    assert!(said == "2 3 yes 7" && log.is_empty(), "{log}");
    p.branch(false);
    let (said, log) = p.run();
    assert_eq!(said, "1 3 yes 7");
    assert_eq!(p.libraries(), two);
    let made: Vec<&str> = log.lines().filter(|l| !l.contains(": taken")).collect();
    assert!(log.matches(": taken").count() >= 2 && made.is_empty(), "{log}");
}

/// After they are gone: a program of before that somebody still starts, cargo alone, checks and tests, in both forms, and then the tool again.
#[test]
#[cfg_attr(not(windows), ignore = "not switched on there yet")]
fn everything_goes_on_after_they_left() {
    let p = project("after");
    let program = p.root.join("target/debug/app.exe");
    let run = |c: &mut Command, what: &str| { let o = c.env("RAVUST_ONCE", "1").output().unwrap(); assert!(o.status.success(), "{what}: {}", String::from_utf8_lossy(&o.stderr)); String::from_utf8_lossy(&o.stdout).trim().to_owned() };
    let cargo = |what: &[&str]| run(p.command("cargo").args(what).arg("--offline"), &what.join(" "));
    let quiet = || { run(p.command(env!("CARGO_BIN_EXE_ravust")).arg("tidy-store").arg(p.root.join("store")).env_remove("RAVUST_COLD_PACK"), "quiet"); };
    let main = |n: u32| p.write("app/src/main.rs", &format!("fn main() {{ println!(\"{n} {{}} {{}}\", dep::dep(), same::same()); }}\n#[test] fn t() {{ assert_eq!(same::same(), 7); assert!(dep::dep().ends_with(\"3 yes\")); }}\n"));
    p.branch(false);
    for n in 1..4 { main(n); assert_eq!(cargo(&["run"]), format!("{n} 1 3 yes 7")); quiet(); }
    let split = fs::read(&program).unwrap().windows(18).any(|w| w == b"p\0a\0c\0k\0a\0g\0e\0s\0-\0");
    let old = program.with_file_name("before.exe");
    fs::copy(&program, &old).unwrap();
    for what in ["test", "check"] { cargo(&[what]); }
    let notes: Vec<PathBuf> = walk(&p.root.join("target/debug/build/app")).into_iter().filter(|f| f.extension().is_some_and(|e| e == "json")).collect();
    p.branch(true);
    main(4);
    for what in ["test", "check"] { cargo(&[what]); }
    assert_eq!(cargo(&["run"]), "4 2 3 yes 7");
    let before = p.libraries().len();
    for n in &notes { fs::File::options().write(true).open(n).unwrap().set_modified(SystemTime::now() - Duration::from_secs(4 * 24 * 3600)).unwrap(); }
    quiet();
    println!("in two parts {split}, libraries {before} and then {}", p.libraries().len());
    assert!(p.libraries().len() < before);
    assert_eq!(run(&mut Command::new(&old), "a program of before"), "3 1 3 yes 7");
    let alone = |what: &[&str]| run(p.command("cargo").args(what).arg("--offline").env("RUSTC_WRAPPER", ""), "cargo alone");
    // The tool, cargo alone and the tool again, with a change between and without.
    for (round, more) in [(5, false), (6, true), (7, false)] {
        p.branch(more);
        let form = if more { 2 } else { 1 };
        main(round);
        let want = format!("{round} {form} 3 yes 7");
        if round == 5 { assert_eq!(alone(&["run"]), want); alone(&["test"]); alone(&["check"]); }
        assert_eq!(cargo(&["run"]), want);
        for what in ["test", "check"] { cargo(&[what]); }
        assert_eq!(alone(&["run"]), want);
        for n in walk(&p.root.join("target/debug/build/app")).into_iter().filter(|f| f.extension().is_some_and(|e| e == "json")) { fs::File::options().write(true).open(n).unwrap().set_modified(SystemTime::now() - Duration::from_secs(4 * 24 * 3600)).unwrap(); }
        quiet();
    }
}

/// Each feature of the program gives it another form. The three newest stay, the others go after a day, with what the tool kept for them, and the way back works.
#[test]
fn old_forms_of_a_program() {
    let p = project("forms");
    // On Linux the store is not switched on yet, and nobody else makes its folder, where the work after a build looks for target folders.
    fs::create_dir_all(p.root.join("store")).unwrap();
    p.write("app/src/main.rs", "fn main() { println!(\"{}\", [cfg!(feature = \"a\"), cfg!(feature = \"b\"), cfg!(feature = \"c\")].map(|f| if f { \"1\" } else { \"0\" }).concat()); }");
    p.write("app/Cargo.toml", "[package]\nname = \"app\"\nversion = \"0.1.0\"\nedition = \"2024\"\n[features]\na = []\nb = []\nc = []\n[workspace]\n");
    let build = |features: &str| { let o = p.command("cargo").args(["run", "--offline", "--features", features]).output().unwrap(); assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr)); String::from_utf8_lossy(&o.stdout).trim().to_owned() };
    let debug = p.root.join("target/debug");
    let count = || {
        let units = fs::read_dir(debug.join("build/app")).unwrap().count();
        let ours = fs::read_dir(debug.join(".ravust")).unwrap().filter(|e| e.as_ref().unwrap().file_name().to_string_lossy().starts_with("app-")).count();
        (units, ours)
    };
    // On Linux rustc makes the program, and the tool keeps nothing for it.
    let kept = |units: usize| (units, if cfg!(windows) { units } else { 0 });
    let forms = [("", "000"), ("a", "100"), ("b", "010"), ("c", "001"), ("a,b", "110")];
    for (days, (features, says)) in [9, 8, 7, 6, 5].into_iter().zip(forms) {
        assert_eq!(build(features), says);
        // From the oldest to the newest.
        let note = walk(&debug.join("build/app")).into_iter().filter(|f| f.extension().is_some_and(|e| e == "json")).max_by_key(|f| fs::metadata(f).unwrap().modified().unwrap()).unwrap();
        fs::File::options().write(true).open(note).unwrap().set_modified(SystemTime::now() - Duration::from_secs(days * 24 * 3600)).unwrap();
    }
    assert_eq!(count(), kept(5));
    p.tidy();
    assert_eq!(count(), kept(3));
    for (features, says) in forms.into_iter().rev() { assert_eq!(build(features), says); }
    assert_eq!(count(), kept(5));
    p.tidy();
    assert_eq!(count(), kept(3), "the two that were made today, and the newest of the others");
}
