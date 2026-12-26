//! rustc's notes for the first edit in a new folder, made in the quiet after a build. They have to be those that cargo's own build would have left,
//! and everything else in the folder stays as it was.
#![allow(clippy::unwrap_used, clippy::panic, clippy::expect_used)]
#![cfg(all(windows, debug_assertions))]

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::SystemTime;

struct Place { root: PathBuf, cargo: String }

const BASE: &str = "mod a; mod b;\npub fn number() -> u32 { a::one() + b::two() }\npub fn each<T: std::fmt::Debug>(t: T) -> String { format!(\"{t:?}\") }\n";
const USES: &str = "pub fn text() -> String { format!(\"{} {}\", base::number(), base::each(3)) }\n";
/// Takes a while, so that somebody can come in between.
const SLOW: &str = "#![allow(long_running_const_eval)]\nconst fn long() -> u32 { let mut i = 0u32; let mut n = 1u32; while i < 6_000_000 { n = n.wrapping_mul(31).wrapping_add(i); i += 1; } n }\npub const LONG: u32 = long();\n";

impl Place {
    fn new(name: &str, base: &str) -> Self {
        let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("ahead-{name}"));
        let _ = fs::remove_dir_all(&root);
        // No real cargo counts: on a computer where others build a new one starts all the time.
        let p = Self { root, cargo: format!("ravust-nobody-{name}.exe") };
        for d in ["first", "second"] {
            p.write(&format!("{d}/Cargo.toml"), "[workspace]\nresolver = \"3\"\nmembers = [\"*\"]\nexclude = [\"target\"]\n");
            for (n, on, file, text) in [("base", "", "lib", base), ("uses", "base = { path = \"../base\" }\n", "lib", USES), ("app", "uses = { path = \"../uses\" }\n", "main", "fn main() { println!(\"{}\", uses::text()); }\n")] {
                p.write(&format!("{d}/{n}/Cargo.toml"), &format!("[package]\nname = \"{n}\"\nversion = \"0.1.0\"\nedition = \"2024\"\n[dependencies]\n{on}"));
                p.write(&format!("{d}/{n}/src/{file}.rs"), text);
            }
            p.write(&format!("{d}/base/src/a.rs"), "pub fn one() -> u32 { 1 }\n");
            p.write(&format!("{d}/base/src/b.rs"), "pub fn two() -> u32 { 2 }\n");
        }
        p
    }
    fn write(&self, file: &str, text: &str) { let f = self.root.join(file); fs::create_dir_all(f.parent().unwrap()).unwrap(); fs::write(f, text).unwrap(); }
    fn command(&self, program: &str, at: &str, tool: bool) -> Command {
        let mut c = Command::new(program);
        c.current_dir(self.root.join(at)).env("CARGO_TARGET_DIR", self.root.join(at).join("target")).env("CARGO_INCREMENTAL", "1").env("RUSTC_WRAPPER", if tool { env!("CARGO_BIN_EXE_ravust") } else { "" }).env_remove("RUSTFLAGS");
        c.env("RAVUST_COLD_DIR", self.root.join("store")).env("RAVUST_LOG", self.root.join("log")).env("RAVUST_COLD_LOG", self.root.join("quiet")).env("RAVUST_COLD_PACK", "later").env("RAVUST_TEST_CARGO", &self.cargo);
        c
    }
    fn run(&self, at: &str, tool: bool) -> (String, String) {
        let _ = fs::remove_file(self.root.join("log"));
        let o = self.command("cargo", at, tool).args(["run", "-q", "--offline"]).output().unwrap();
        assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
        (String::from_utf8(o.stdout).unwrap().trim().to_owned(), fs::read_to_string(self.root.join("log")).unwrap_or_default())
    }
    fn tidy(&self) -> Command { let mut c = self.command(env!("CARGO_BIN_EXE_ravust"), "first", true); c.arg("tidy-store").arg(self.root.join("store")).stdout(Stdio::null()); c }
    fn quiet(&self) -> String {
        let _ = fs::remove_file(self.root.join("quiet"));
        assert!(self.tidy().status().unwrap().success());
        fs::read_to_string(self.root.join("quiet")).unwrap_or_default()
    }
    /// Both folders are built, the second one from the store, and `base` was edited in the first.
    fn prepared(&self) -> BTreeMap<PathBuf, (u64, SystemTime, Vec<u8>)> {
        self.run("first", true);
        self.quiet();
        self.write("first/base/src/a.rs", "pub fn one() -> u32 { 11 }\n");
        assert_eq!(self.run("first", true).0, "13 3");
        let (said, log) = self.run("second", true);
        assert!(said == "3 3" && log.contains("base Lib: taken") && log.contains("uses Lib: taken"), "{log}");
        self.files()
    }
    /// What cargo sees in the second folder.
    fn files(&self) -> BTreeMap<PathBuf, (u64, SystemTime, Vec<u8>)> {
        let mut all = BTreeMap::new();
        for d in ["build", "deps"] { walk(&self.root.join("second/target/debug").join(d), &mut all); }
        all
    }
    fn notes(&self, name: &str) -> usize {
        fs::read_dir(self.root.join("second/target/debug/incremental")).into_iter().flatten().map(|e| e.unwrap()).filter(|e| e.file_name().to_string_lossy().starts_with(&format!("{name}-"))).flat_map(|e| fs::read_dir(e.path()).unwrap())
            .filter(|e| e.as_ref().unwrap().file_type().unwrap().is_dir()).count()
    }
    fn is_clean(&self) { assert!(fs::read_dir(self.root.join("second/target/debug/.ravust")).unwrap().all(|d| { let d = d.unwrap().path(); !d.join("ahead").exists() && !d.join("ahead.json").exists() })); }
}

fn walk(dir: &Path, all: &mut BTreeMap<PathBuf, (u64, SystemTime, Vec<u8>)>) {
    for e in fs::read_dir(dir).into_iter().flatten().map(|e| e.unwrap()) {
        let (p, m) = (e.path(), e.metadata().unwrap());
        if m.is_dir() { walk(&p, all); } else { all.insert(p.clone(), (m.len(), m.modified().unwrap(), fs::read(&p).unwrap())); }
    }
}
/// The objects in rustc's notes of one crate. Their names are the same after a compile from nothing, too, but not their times: rustc takes a kept one
/// over by a hard link.
fn objects(p: &Place, name: &str) -> BTreeSet<(std::ffi::OsString, SystemTime)> {
    let mut all = BTreeMap::new();
    for d in fs::read_dir(p.root.join("second/target/debug/incremental")).unwrap().map(|d| d.unwrap().path()) { if d.file_name().unwrap().to_string_lossy().starts_with(&format!("{name}-")) { walk(&d, &mut all); } }
    all.into_iter().filter(|(f, _)| f.extension().is_some_and(|e| e == "o")).map(|(f, m)| (f.file_name().unwrap().to_owned(), m.1)).collect()
}
fn differ(a: &BTreeMap<PathBuf, (u64, SystemTime, Vec<u8>)>, b: &BTreeMap<PathBuf, (u64, SystemTime, Vec<u8>)>) -> Vec<PathBuf> {
    a.keys().chain(b.keys()).filter(|k| a.get(*k) != b.get(*k)).cloned().collect()
}

/// The parts of the library, without the times in them: the tool writes its own there.
fn parts(files: &BTreeMap<PathBuf, (u64, SystemTime, Vec<u8>)>, name: &str) -> Vec<Vec<u8>> {
    let lib = files.iter().find(|(p, _)| { let n = p.file_name().unwrap().to_string_lossy().into_owned(); n.starts_with(&format!("lib{name}-")) && n.ends_with(".rlib") }).unwrap();
    let data = &lib.1.2;
    let (mut at, mut all) = (8, Vec::new());
    while at + 60 <= data.len() {
        let size: usize = std::str::from_utf8(&data[at + 48..at + 58]).unwrap().trim().parse().unwrap();
        let mut part = data[at + 60..at + 60 + size].to_vec();
        if part.starts_with(&[0x64, 0x86]) { part[4..8].fill(0); }
        all.push(part);
        at += 60 + size + size % 2;
    }
    assert!(all.len() > 3, "{}", all.len());
    // Every run of rustc has a word of its own, which stands in the names of its objects.
    let end = b".rcgu.o";
    let words: BTreeSet<Vec<u8>> = all.iter().flat_map(|p| p.windows(end.len()).enumerate().filter(|(_, w)| w == end).map(|(i, _)| { let from = p[..i].iter().rposition(|c| !c.is_ascii_alphanumeric()).unwrap() + 1; p[from..i].to_vec() }).collect::<Vec<_>>()).collect();
    for w in words { for p in &mut all { let at: Vec<usize> = p.windows(w.len()).enumerate().filter(|(_, x)| *x == w).map(|(i, _)| i).collect(); for i in at { p[i..i + w.len()].fill(b'?'); } } }
    // The checksum of the section that holds this word: name, value, section, kind and class take 18 bytes, then come its size and two counts.
    let name = b".debug$S\0\0\0\0";
    for p in &mut all { let at: Vec<usize> = p.windows(18).enumerate().filter(|(_, x)| x.starts_with(name) && x[16..] == [3, 1]).map(|(i, _)| i + 26).collect(); for i in at { p[i..i + 4].fill(0); } }
    all
}

#[test]
fn the_first_edit_goes_on_from_there() {
    let p = Place::new("edit", BASE);
    let before = p.prepared();
    assert_eq!(p.notes("base"), 0);
    let said = p.quiet();
    assert!(said.contains("notes for the next edit made"), "{said}");
    // Only for what was edited, and nothing that cargo looks at is another one.
    assert_eq!((p.notes("base"), p.notes("uses"), differ(&before, &p.files())), (1, 0, Vec::new()));
    p.is_clean();
    let (said, log) = p.run("second", true);
    assert!(said == "3 3" && log.is_empty(), "cargo calls nobody: {log}");
    // A second time there is nothing to do.
    let again = p.quiet();
    assert!(!again.contains("next edit"), "{again}");

    p.write("second/base/src/b.rs", "pub fn two() -> u32 { 22 }\n");
    let old = objects(&p, "base");
    let (said, log) = p.run("second", true);
    assert!(said == "23 3" && log.contains("base Lib: compiled"), "{log}");
    assert!(objects(&p, "base").intersection(&old).count() > 0, "nothing was used again");
    let ours = parts(&p.files(), "base");

    // The same with cargo alone, in the same place.
    fs::remove_dir_all(p.root.join("second/target")).unwrap();
    p.write("second/base/src/b.rs", "pub fn two() -> u32 { 2 }\n");
    p.run("second", false);
    std::thread::sleep(std::time::Duration::from_millis(20));
    p.write("second/base/src/b.rs", "pub fn two() -> u32 { 22 }\n");
    assert_eq!(p.run("second", false).0, "23 3");
    let cargos = parts(&p.files(), "base");
    // The tool adds the metadata of before, so that the crates above fit to it.
    let more: Vec<_> = ours.iter().filter(|o| !cargos.contains(o) && !o[20..].starts_with(b".rmeta\0")).map(|o| String::from_utf8_lossy(&o[..o.len().min(300)]).into_owned()).collect();
    let less: Vec<_> = cargos.iter().filter(|o| !ours.contains(o)).map(|o| String::from_utf8_lossy(&o[..o.len().min(300)]).into_owned()).collect();
    assert!(more.is_empty() && less.is_empty(), "another library than cargo's: only here {more:?}\nonly there {less:?}");
}

/// A program that came from the store gets its notes too, whether somebody has edited it or not. It may run meanwhile, and nothing writes into it.
#[test]
fn a_program_goes_on_from_there() {
    let p = Place::new("program", BASE);
    for d in ["first", "second"] {
        p.write(&format!("{d}/app/src/main.rs"), "mod c;\nmod d;\nfn main() { println!(\"{} {}\", uses::text(), c::three() + d::four()); std::thread::sleep(std::time::Duration::from_millis(std::env::args().skip(1).map(|a| a.parse::<u64>().unwrap()).sum())); }\n");
        p.write(&format!("{d}/app/src/c.rs"), "pub fn three() -> u32 { 3 }\n");
        p.write(&format!("{d}/app/src/d.rs"), "pub fn four() -> u32 { 4 }\n");
    }
    p.run("first", true);
    p.quiet();
    let (said, log) = p.run("second", true);
    assert!(said == "3 3 7" && log.contains("app Linked: linked from kept objects") && p.notes("app") == 0, "{log}");
    let before = p.files();
    let mut runs = Command::new(p.root.join("second/target/debug/app.exe")).arg("600000").stdout(Stdio::null()).spawn().unwrap();
    let said = p.quiet();
    runs.kill().unwrap();
    runs.wait().unwrap();
    assert!(said.contains("app-") && said.contains("notes for the next edit made"), "{said}");
    // Not for the libraries, which nobody has edited.
    assert_eq!((p.notes("app"), p.notes("uses"), p.notes("base"), differ(&before, &p.files())), (1, 0, 0, Vec::new()));
    p.is_clean();
    let (said, log) = p.run("second", true);
    assert!(said == "3 3 7" && log.is_empty(), "cargo calls nobody: {log}");
    let old = objects(&p, "app");
    p.write("second/app/src/c.rs", "pub fn three() -> u32 { 33 }\n");
    let (said, log) = p.run("second", true);
    assert!(said == "3 3 37" && log.contains("app Linked: compiled"), "{said} {log}");
    assert!(objects(&p, "app").intersection(&old).count() > 0, "nothing was used again");
    // It is a program that somebody edits now.
    assert_eq!(fs::read_dir(p.root.join("store/edited")).unwrap().count(), 1);
}

/// The work on a program's notes was ended by force. Its list of sources is put back, but not over that of a build since then, which was made without the tool,
/// also when the clock was set back meanwhile.
#[test]
fn a_program_ended_by_force() {
    for (is_built, clock) in [(false, false), (true, false), (true, true)] {
        let p = Place::new(if clock { "force-clock" } else if is_built { "force-built" } else { "force-program" }, BASE);
        p.run("first", true);
        p.quiet();
        p.run("second", true);
        let list = p.files().into_keys().find(|f| { let n = f.file_name().unwrap().to_string_lossy().into_owned(); n.starts_with("app") && n.ends_with(".d") }).unwrap();
        let name = list.file_name().unwrap().to_string_lossy().into_owned();
        let whole = fs::read(&list).unwrap();
        let m = fs::metadata(&list).unwrap();
        let folder = p.root.join("second/target/debug/.ravust");
        let dir = fs::read_dir(&folder).unwrap().map(|d| d.unwrap().path()).find(|d| d.join("ahead.json").exists() && d.to_string_lossy().contains("app-")).unwrap();
        fs::create_dir_all(dir.join("ahead")).unwrap();
        fs::copy(&list, dir.join("ahead").join(&name)).unwrap();
        let time = m.modified().unwrap().duration_since(SystemTime::UNIX_EPOCH).unwrap().as_nanos();
        let exe = list.with_extension("exe");
        let e = fs::metadata(&exe).unwrap();
        let of_exe = { let t = e.modified().unwrap(); if t == SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(978_307_200) { e.created().unwrap() } else { t } }.duration_since(SystemTime::UNIX_EPOCH).unwrap().as_nanos();
        fs::write(folder.join("ahead-open"), format!("{{\"dir\":{:?},\"out\":{:?},\"files\":[[{name:?},{},{time}]],\"program\":[{:?},[{},{of_exe}]]}}", dir, list.parent().unwrap(), m.len(), exe.file_name().unwrap(), e.len())).unwrap();
        fs::write(&list, "half of it").unwrap();
        std::thread::sleep(std::time::Duration::from_millis(50));
        if is_built {
            p.write("second/app/src/main.rs", "mod new;\nfn main() { println!(\"{} {}\", uses::text(), new::five()); }\n");
            p.write("second/app/src/new.rs", "pub fn five() -> u32 { 5 }\n");
            assert_eq!(p.run("second", false).0, "3 3 5");
            if clock { fs::File::options().write(true).open(&exe).unwrap().set_modified(m.modified().unwrap() - std::time::Duration::from_secs(3600)).unwrap(); }
        }
        // Any call of the compiler.
        p.write("second/uses/src/lib.rs", &format!("{USES}// more\npub fn more() {{}}\n"));
        assert!(p.command("cargo", "second", true).args(["build", "-q", "--offline", "-p", "uses"]).status().unwrap().success());
        let now = fs::read(&list).unwrap();
        if is_built { assert!(String::from_utf8_lossy(&now).contains("new.rs"), "the list of before lies over the one of now"); } else { assert_eq!(now, whole); }
        assert!(!folder.join("ahead-open").exists() && !dir.join("ahead").exists());
        assert_eq!(p.run("second", true).0, if is_built { "3 3 5" } else { "3 3" });
    }
}

/// The source reads a variable that its build script has set, and one that is not there. The work after a build runs without the first and with the second.
#[test]
fn variables_of_the_build_script() {
    let p = Place::new("variables", &format!("pub const BY: &str = env!(\"MADE_BY\");\npub const NOBODY: Option<&str> = option_env!(\"SOMEBODY_ELSE\");\n{BASE}"));
    for d in ["first", "second"] { p.write(&format!("{d}/base/build.rs"), "fn main() { println!(\"cargo::rerun-if-changed=build.rs\\ncargo::rustc-env=MADE_BY=script\"); }\n"); }
    let before = p.prepared();
    let _ = fs::remove_file(p.root.join("quiet"));
    assert!(p.tidy().env("SOMEBODY_ELSE", "1").status().unwrap().success());
    let said = fs::read_to_string(p.root.join("quiet")).unwrap();
    assert!(said.contains("notes for the next edit made") && p.notes("base") == 1 && differ(&before, &p.files()).is_empty(), "{said}{} {:?}", p.notes("base"), differ(&before, &p.files()));
    let old = objects(&p, "base");
    p.write("second/base/src/b.rs", "pub fn two() -> u32 { 22 }\n");
    assert_eq!(p.run("second", true).0, "23 3");
    assert!(objects(&p, "base").intersection(&old).count() > 0, "nothing was used again");
}

/// Somebody edits before the notes are made: they are made from what lies there, and the next build still sees the edit.
#[test]
fn edited_before_they_are_made() {
    let p = Place::new("before", BASE);
    let before = p.prepared();
    p.write("second/base/src/b.rs", "pub fn two() -> u32 { 22 }\n");
    let said = p.quiet();
    assert!(said.contains("notes for the next edit made") && differ(&before, &p.files()).is_empty(), "{said}{:?}", differ(&before, &p.files()));
    assert_eq!(p.run("second", true).0, "23 3");
    p.write("second/base/src/b.rs", "pub fn two( -> u32 { 22 }\n");
    assert!(!p.command("cargo", "second", true).args(["build", "-q", "--offline"]).stderr(Stdio::null()).status().unwrap().success());
    // Nothing of it outlives the tool.
    assert!(p.root.join("store/edited").exists() && p.command(env!("CARGO_BIN_EXE_ravust"), "first", true).arg("uninstall").env("CARGO_HOME", p.root.join("home")).stdout(Stdio::null()).status().unwrap().success() && !p.root.join("store").exists());
}

/// An error in the source: no notes, and nothing is harmed.
#[test]
fn an_error_in_the_source() {
    let p = Place::new("error", BASE);
    let before = p.prepared();
    p.write("second/base/src/b.rs", "pub fn two() -> u32 { \"no number\" }\n");
    let said = p.quiet();
    assert!(said.contains("no notes for the next edit") && differ(&before, &p.files()).is_empty() && p.notes("base") == 0, "{said}{:?}", differ(&before, &p.files()));
    p.is_clean();
    p.write("second/base/src/b.rs", "pub fn two() -> u32 { 22 }\n");
    assert_eq!(p.run("second", true).0, "23 3");
}

/// The compiler works in the second folder: it writes there from its first moment on.
fn begun(p: &Place, work: &mut std::process::Child) {
    let begun = std::time::Instant::now();
    let is_begun = || fs::read_dir(p.root.join("second/target/debug/incremental")).unwrap().any(|e| e.unwrap().file_name().to_string_lossy().starts_with("base-"));
    while !is_begun() { assert!(begun.elapsed().as_secs() < 60 && work.try_wait().unwrap().is_none(), "never begun"); std::thread::sleep(std::time::Duration::from_millis(5)); }
}

/// A cargo comes into the folder while the compiler works, or somebody asks the work to end, or ends it by force: the compiler ends at once, and all is
/// as before. After the cargo the work goes on by itself.
#[test]
fn somebody_comes_in_between() {
    for how in ["cargo", "stop", "force"] {
        let p = Place::new(how, &format!("{SLOW}{BASE}"));
        let before = p.prepared();
        let _ = fs::remove_file(p.root.join("quiet"));
        let mut work = p.tidy().arg("beside").spawn().unwrap();
        begun(&p, &mut work);
        if how == "stop" { fs::write(p.root.join("store/stop"), b"").unwrap(); } else if how == "force" { work.kill().unwrap(); }
        let begun = std::time::Instant::now();
        // As cargo does it: it opens the file, locks it, and then looks at the others.
        let lock = fs::File::options().read(true).write(true).open(p.root.join("second/target/debug/.cargo-lock")).unwrap();
        lock.lock().unwrap();
        let took = begun.elapsed();
        assert!(took.as_millis() < 2000, "{how}: cargo had to wait for {took:?}");
        if how != "force" { assert!(p.notes("base") == 0 && differ(&before, &p.files()).is_empty(), "{how} {:?}", differ(&before, &p.files())); }
        std::thread::sleep(std::time::Duration::from_millis(1500));
        if how != "force" { assert_eq!(p.notes("base"), 0, "{how}: somebody works there beside cargo"); }
        drop(lock);
        work.wait().unwrap();
        let _ = fs::remove_file(p.root.join("store/stop"));
        if how == "cargo" {
            let said = fs::read_to_string(p.root.join("quiet")).unwrap();
            assert!(said.contains("disturbed after") && said.contains("notes for the next edit made") && p.notes("base") == 1 && differ(&before, &p.files()).is_empty(), "{said}{:?}", differ(&before, &p.files()));
            p.is_clean();
        }
        // The library lies there whole, and nobody writes there any more.
        assert_eq!(p.run("second", true).0, "3 3", "{how}");
        p.write("second/base/src/b.rs", "pub fn two() -> u32 { 22 }\n");
        assert_eq!(p.run("second", true).0, "23 3", "{how}");
        assert_eq!(p.run("second", false).0, "23 3", "{how}");
    }
}

/// Somebody edits, the notes are made from that, and the computer goes off when the metadata lies there already. Then he takes his edit back. What is kept
/// for the crate must not begin with metadata of a source that was never built.
#[test]
fn ended_by_force_after_an_edit() {
    let many: String = (0..4000).map(|i| format!("pub fn f{i}(x: u64) -> u64 {{ let mut v = vec![x; 3]; v.push({i}); v.iter().sum() }}\n")).collect();
    let base = format!("{many}{BASE}");
    let p = Place::new("undone", &base);
    let before = p.prepared();
    p.write("second/base/src/lib.rs", &base.replace("{t:?}", "<{t:?}>"));
    let rmeta = before.keys().find(|f| { let n = f.file_name().unwrap().to_string_lossy().into_owned(); n.starts_with("libbase-") && n.ends_with(".rmeta") }).unwrap();
    let mut work = p.tidy().spawn().unwrap();
    begun(&p, &mut work);
    let is_old = || fs::metadata(rmeta).is_ok_and(|m| m.modified().unwrap() == before[rmeta].1);
    while is_old() { assert!(work.try_wait().unwrap().is_none(), "ended before"); std::thread::yield_now(); }
    work.kill().unwrap();
    work.wait().unwrap();
    assert!(!is_old(), "killed too late");
    p.write("second/base/src/lib.rs", &base);
    let (said, log) = p.run("second", true);
    assert_eq!(said, "3 3", "{log}");
    p.write("second/uses/src/lib.rs", &format!("{USES}// more\npub fn more() {{}}\n"));
    let (said, log) = p.run("second", true);
    assert_eq!(said, "3 3", "{log}");
    assert!(!p.root.join("second/target/debug/.ravust/ahead-open").exists());
    assert!(fs::read_dir(p.root.join("second/target/debug/.ravust")).unwrap().all(|d| !d.unwrap().path().join("ahead").exists()));
    assert!(!differ(&before, &p.files()).iter().any(|f| f.to_string_lossy().ends_with(".rcgu.o") && !before.contains_key(f)), "objects are left");
}

/// A test that still runs after the build writes beside its own program, in cargo's folder. That is not the compiler's file.
#[test]
fn a_running_test_writes_there() {
    let p = Place::new("beside", &format!("{SLOW}{BASE}"));
    let before = p.prepared();
    let deps = before.keys().find(|f| f.extension().is_some_and(|e| e == "rlib")).unwrap().parent().unwrap().to_owned();
    let mut work = p.tidy().spawn().unwrap();
    begun(&p, &mut work);
    fs::write(deps.join("test-of-somebody.db"), b"data").unwrap();
    fs::create_dir(deps.join("folder-of-somebody")).unwrap();
    fs::write(deps.join("folder-of-somebody/more"), b"data").unwrap();
    work.wait().unwrap();
    assert_eq!(p.notes("base"), 1);
    assert!(deps.join("test-of-somebody.db").is_file() && deps.join("folder-of-somebody/more").is_file(), "deleted");
}

/// Builds in other folders are no reason to stop, and there is always one on a computer where several people or agents work.
#[test]
fn somebody_builds_elsewhere() {
    let p = Place::new("elsewhere", &format!("{SLOW}{BASE}"));
    let before = p.prepared();
    let _ = fs::remove_file(p.root.join("quiet"));
    let exe = p.root.join(&p.cargo);
    fs::copy(r"C:\Windows\System32\ping.exe", &exe).unwrap();
    let mut work = p.tidy().spawn().unwrap();
    begun(&p, &mut work);
    let mut other = Command::new(&exe).args(["-n", "60", "127.0.0.1"]).stdout(Stdio::null()).spawn().unwrap();
    work.wait().unwrap();
    assert!(other.try_wait().unwrap().is_none());
    other.kill().unwrap();
    other.wait().unwrap();
    let said = fs::read_to_string(p.root.join("quiet")).unwrap();
    assert!(!said.contains("disturbed") && said.contains("notes for the next edit made") && p.notes("base") == 1 && differ(&before, &p.files()).is_empty(), "{said}");
}

/// Whose notes come to nothing again and again gets none.
#[test]
fn it_ends_for_good() {
    let p = Place::new("often", &format!("{SLOW}{BASE}"));
    p.prepared();
    let wish = fs::read_dir(p.root.join("second/target/debug/.ravust")).unwrap().map(|d| d.unwrap().path().join("ahead.json")).find(|f| f.exists() && f.to_string_lossy().contains("base-")).unwrap();
    let text = fs::read_to_string(&wish).unwrap();
    assert!(text.contains("\"tries\":0,"));
    fs::write(&wish, text.replace("\"tries\":0,", "\"tries\":7,")).unwrap();
    let mut work = p.tidy().arg("beside").spawn().unwrap();
    begun(&p, &mut work);
    drop(fs::File::options().read(true).write(true).open(p.root.join("second/target/debug/.cargo-lock")).unwrap());
    work.wait().unwrap();
    p.is_clean();
    assert!(fs::read_to_string(p.root.join("quiet")).unwrap().contains("too often disturbed") && p.notes("base") == 0);
}

/// The second folder has all from the store, and then the interface of the lowest crate is another one, as after a change of branch.
fn changed_below(name: &str, edited_lately: bool) -> Place {
    let p = Place::new(name, BASE);
    p.run("first", true);
    p.quiet();
    if edited_lately { p.write("first/uses/src/lib.rs", &format!("{USES}// edited\n")); p.run("first", true); }
    let (_, log) = p.run("second", true);
    assert!(log.contains("uses Lib: taken"), "{log}");
    p.write("second/base/src/lib.rs", &BASE.replace("number() -> u32 { a::one() + b::two() }", "number() -> u64 { u64::from(a::one() + b::two()) + 40 }"));
    let (said, log) = p.run("second", true);
    assert!(said == "43 3" && log.contains("uses Lib: compiled"), "{said}\n{log}");
    p
}

#[test]
fn a_crate_above_a_change_is_compiled_without_notes() {
    let p = changed_below("plain", false);
    // The edited one goes on from its notes the next time.
    assert_eq!((p.notes("base"), p.notes("uses")), (1, 0));
    // The first edit of the crate itself, and one more below it.
    p.write("second/uses/src/lib.rs", &USES.replace("{} {}", "<{} {}>"));
    let (said, log) = p.run("second", true);
    assert!(said == "<43 3>" && log.contains("uses Lib: compiled"), "{said}\n{log}");
    assert_eq!(p.notes("uses"), 1);
    p.write("second/base/src/b.rs", "pub fn two() -> u32 { 22 }\n");
    assert_eq!(p.run("second", true).0, "<63 3>");
}

/// Such a library in the store: another folder takes it, and what is compiled to be compared with it is made in the same way.
#[test]
fn made_without_notes_and_kept() {
    let p = Place::new("plain-kept", BASE);
    let build = |at: &str, name: &str, value: &str| {
        let _ = fs::remove_file(p.root.join("log"));
        let o = p.command("cargo", at, true).env(name, value).args(["run", "-q", "--offline"]).output().unwrap();
        assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
        assert_eq!(String::from_utf8(o.stdout).unwrap().trim(), "3 3");
        fs::read_to_string(p.root.join("log")).unwrap_or_default()
    };
    build("first", "RAVUST_PLAIN", "always");
    let incremental = p.root.join("first/target/debug/incremental");
    assert!(!fs::read_dir(&incremental).into_iter().flatten().any(|e| e.unwrap().file_name().to_string_lossy().starts_with("uses-")));
    p.quiet();
    let mut all = BTreeMap::new();
    walk(&p.root.join("store"), &mut all);
    let hows: Vec<String> = all.iter().filter(|(f, _)| f.file_name().is_some_and(|n| n == "how.json")).map(|(_, m)| String::from_utf8_lossy(&m.2).into_owned()).filter(|h| h.contains("\"name\":\"uses\"")).collect();
    assert!(hows.len() == 1 && !hows[0].contains("incremental="), "{hows:?}");
    let _ = fs::remove_file(p.root.join("quiet"));
    build("second", "RAVUST_COLD_VERIFY", "1");
    let said = fs::read_to_string(p.root.join("quiet")).unwrap();
    assert!(!said.contains("DIFFERENT") && said.lines().any(|l| l.starts_with("uses") && l.contains("verified, the same")), "{said}");
}

/// A change of branch brings many files of one crate. That one leaves no notes either, and the quiet work makes them, because somebody works on it.
#[test]
fn many_files_at_once() {
    let p = Place::new("plain-many", &BASE.replace("mod b;", "mod b; mod c; mod d;").replace("b::two()", "b::two() + c::NO + d::NO"));
    for at in ["first", "second"] { for m in ["c", "d"] { p.write(&format!("{at}/base/src/{m}.rs"), "pub const NO: u32 = 0;\n"); } }
    p.run("first", true);
    p.quiet();
    assert_eq!(p.run("second", true).0, "3 3");
    p.quiet();
    for (m, text) in [("a", "pub fn one() -> u32 { 11 }\n"), ("b", "pub fn two() -> u32 { 22 }\n"), ("c", "pub const NO: u32 = 100;\n"), ("d", "pub const NO: u32 = 1000;\n")] { p.write(&format!("second/base/src/{m}.rs"), text); }
    // The one above is another one as well, but it is compiled for the change below in any case, and nobody has edited it.
    p.write("second/uses/src/lib.rs", &format!("{USES}pub fn more() -> u32 {{ 1 }}\n"));
    let (said, log) = p.run("second", true);
    assert!(said == "1133 3" && log.contains("base Lib: compiled"), "{said}\n{log}");
    assert_eq!((p.notes("base"), p.notes("uses")), (0, 0));
    let before = p.files();
    let said = p.quiet();
    assert_eq!((p.notes("base"), p.notes("uses"), differ(&before, &p.files())), (1, 0, Vec::new()), "{said}");
    let old = objects(&p, "base");
    p.write("second/base/src/b.rs", "pub fn two() -> u32 { 23 }\n");
    assert_eq!(p.run("second", true).0, "1134 3");
    assert!(objects(&p, "base").intersection(&old).count() > 0, "nothing was used again");
}

/// 36 functions for the start of the program in 25 modules of different sizes, which do not stand in the order of their names.
fn modules() -> String {
    (0..25u32).map(|n| n * 11 % 25).map(|n| {
        let code: String = (0..[0, 2, 10, 60, 0][n as usize * 7 % 5]).map(|i| format!("pub fn f{i}(x: u32) -> String {{ format!(\"{{x}} {{:?}}\", vec![x; {i}]) }} ")).collect();
        let starts: String = [Some(n), (n < 11).then_some(n + 25)].into_iter().flatten().map(|s| format!("extern \"C\" fn s{s}() {{ crate::ALL.lock().unwrap().push({s}); }} #[used] #[unsafe(link_section = \".CRT$XCU\")] static S{s}: extern \"C\" fn() = s{s}; ")).collect();
        format!("pub mod {}{n} {{ {code}{starts}}}\n", ["a", "x", "c", "z", "b", "y"][n as usize % 6])
    }).collect::<String>() + "pub static ALL: std::sync::Mutex<Vec<u32>> = std::sync::Mutex::new(Vec::new());\n"
}
/// Every one of them has run, and none twice.
fn all_ran(said: &str) {
    let mut all: Vec<u32> = said.split_once('[').unwrap().1.split_once(']').unwrap().0.split(", ").map(|n| n.parse().unwrap()).collect();
    all.sort_unstable();
    assert_eq!(all, (0..36).collect::<Vec<_>>(), "{said}");
}

/// Without notes a crate is cut into other objects, and what its modules have for the start of the program (`inventory`, `ctor`) can run in another order than after an incremental build. rustc promises none
/// inside of a crate, and the program above decides as well which object the linker takes first. What has to hold: the objects are those that rustc makes from cargo's call without `-C incremental`, every function
/// runs once, and cargo's own link of the same libraries gives the same order.
#[test]
fn what_runs_at_the_start_without_notes() {
    let p = Place::new("plain-start", BASE);
    for at in ["first", "second"] { p.write(&format!("{at}/uses/src/lib.rs"), &(modules() + "pub fn text() -> String { format!(\"{} {:?}\", base::number(), ALL.lock().unwrap()) }\n")); }
    p.run("first", true);
    p.quiet();
    let (_, log) = p.run("second", true);
    assert!(log.contains("uses Lib: taken"), "{log}");
    p.write("second/base/src/lib.rs", &BASE.replace("number() -> u32 { a::one() + b::two() }", "number() -> u64 { u64::from(a::one() + b::two()) + 40 }"));
    let (said, log) = p.run("second", true);
    assert!(log.contains("uses Lib: compiled") && p.notes("uses") == 0, "{log}");
    all_ran(&said);
    let (files, ours) = (p.files(), parts(&p.files(), "uses"));
    // Only the program, by cargo alone, from nothing and with the libraries that lie there.
    for d in fs::read_dir(p.root.join("second/target/debug/incremental")).unwrap().map(|d| d.unwrap().path()) { if d.file_name().unwrap().to_string_lossy().starts_with("app-") { fs::remove_dir_all(d).unwrap(); } }
    std::thread::sleep(std::time::Duration::from_millis(20));
    p.write("second/app/src/main.rs", "fn main() { println!(\"{}\", uses::text()); }\n");
    assert_eq!(said, p.run("second", false).0, "another order than an ordinary link");
    let now = p.files();
    for (f, was) in files.iter().filter(|(f, _)| f.extension().is_some_and(|e| e == "rlib")) { assert!(now.get(f) == Some(was), "{} was compiled again", f.display()); }
    // Cargo's own call for this crate, and all it writes there, without the one option. With `CARGO_INCREMENTAL=0` cargo leaves it out as well, but gives the crate another number, which stands in every name.
    fs::remove_dir_all(p.root.join("second/target")).unwrap();
    let o = p.command("cargo", "second", false).args(["build", "-v", "--offline"]).output().unwrap();
    let said_v = String::from_utf8_lossy(&o.stderr).into_owned();
    let call = said_v.lines().find(|l| l.contains("--crate-name uses ")).unwrap().split_once("Running `").unwrap().1.trim_end().trim_end_matches('`');
    // Whole arguments, with the quotes that cargo prints around some: single ones, and double ones since release 1.101.
    let (mut args, mut quoted) = (vec![String::new()], None);
    for c in call.chars() { match (c, quoted) { ('\'' | '"', None) => quoted = Some(c), (c, Some(q)) if c == q => quoted = None, (' ', None) => args.push(String::new()), (c, _) => args.last_mut().unwrap().push(c) } }
    let n = args.iter().position(|a| a.starts_with("incremental=")).unwrap();
    assert_eq!(args[n - 1], "-C");
    args.drain(n - 1..=n);
    let o = p.command(&args[0], "second", false).args(&args[1..]).output().unwrap();
    assert!(o.status.success(), "{args:?} {}", String::from_utf8_lossy(&o.stderr));
    // All but the metadata, which names how the crate below was compiled.
    let objects = |all: &[Vec<u8>]| all.iter().filter(|p| p.starts_with(&[0x64, 0x86]) && !p.windows(6).any(|w| w == b".rmeta")).cloned().collect::<Vec<_>>();
    let (ours, theirs) = (objects(&ours), objects(&parts(&p.files(), "uses")));
    assert!(ours.len() > 1 && ours == theirs, "{} and {} objects, other ones: {:?}", ours.len(), theirs.len(), ours.iter().zip(&theirs).enumerate().filter(|(_, (a, b))| a != b).map(|(i, _)| i).collect::<Vec<_>>());
    let cargo = |incremental: &str| {
        fs::remove_dir_all(p.root.join("second/target")).unwrap();
        let o = p.command("cargo", "second", false).env("CARGO_INCREMENTAL", incremental).args(["run", "-q", "--offline"]).output().unwrap();
        assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
        String::from_utf8(o.stdout).unwrap().trim().to_owned()
    };
    // Otherwise this crate shows nothing.
    assert_ne!(cargo("0"), cargo("1"));
}

#[test]
fn one_that_was_edited_lately_gets_them_in_the_quiet() {
    let p = changed_below("plain-edited", true);
    assert_eq!(p.notes("uses"), 0);
    let before = p.files();
    let said = p.quiet();
    assert!(said.contains("notes for the next edit made"), "{said}");
    assert_eq!((p.notes("uses"), differ(&before, &p.files())), (1, Vec::new()));
    let old = objects(&p, "uses");
    p.write("second/uses/src/lib.rs", &USES.replace("{} {}", "<{} {}>"));
    assert_eq!(p.run("second", true).0, "<43 3>");
    assert!(objects(&p, "uses").intersection(&old).count() > 0, "nothing was used again");
}
