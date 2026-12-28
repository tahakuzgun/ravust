//! `cargo check` in a second folder, on another branch, and beside a build. An editor starts one after every save, so what it says has to be
//! what cargo says alone: every warning and error, with the lines and folders of now.
#![allow(clippy::unwrap_used, clippy::panic, clippy::expect_used)]

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

struct Two { top: PathBuf }

/// Names of another length, so that a place that was only overwritten shows.
const FOLDERS: [&str; 2] = ["a", "a-longer-name"];

const DEP: &str = "include!(concat!(env!(\"OUT_DIR\"), \"/made.rs\"));\n#[derive(derive::Number)] pub struct Counted;\nfn nobody() {}\npub fn text(_: u32) -> String { format!(\"{MADE} {}\", Counted::number()) }\n";
const BUILD: &str = "fn main() { println!(\"cargo::rerun-if-changed=build.rs\"); std::fs::write(std::path::Path::new(&std::env::var(\"OUT_DIR\").unwrap()).join(\"made.rs\"), \"pub const MADE: u32 = 7;\\nfn made_for_nobody() {}\\npub fn shown(x: u32) -> u32 { x }\\n\").unwrap(); }\n";
const DERIVE: &str = "extern crate proc_macro;\n#[proc_macro_derive(Number)] pub fn number(_: proc_macro::TokenStream) -> proc_macro::TokenStream { \"impl Counted { pub fn number() -> u32 { 1 } }\".parse().unwrap() }\n";
const OWN_MACRO: &str = "extern crate proc_macro;\nfn unused_here() {}\n#[proc_macro] pub fn three(_: proc_macro::TokenStream) -> proc_macro::TokenStream { \"3u32\".parse().unwrap() }\n";
/// Its script writes a part of it into the target folder, so its messages and those of others can show that folder.
const MADE: &str = "include!(concat!(env!(\"OUT_DIR\"), \"/made.rs\"));\n";
const BASE: &str = "fn idle() {}\n/// Twice.\npub fn double(x: u32) -> u32 { x * 2 + 7 }\npub fn hidden() -> u32 { 1 }\n#[cfg(test)] mod tests { fn helper() {} #[test] fn it() { assert_eq!(super::double(1), 9); } }\n";
const MIDDLE: &str = "pub use base::double;\nfn alone() {}\npub fn all() -> String { format!(\"{} {} {}\", base::double(4), dep::text(1), mac::three!()) }\n";
const TOOL: &str = "fn main() { let spare = 1; println!(\"{}\", base::double(1)); }\n";
const APP: &str = "fn main() { let left = 1; println!(\"{} {} {}\", middle::all(), base::hidden(), made::shown(1)); }\n";

impl Two {
    fn new(name: &str) -> Self {
        let top = Path::new(env!("CARGO_TARGET_TMPDIR")).join("checks").join(name);
        let _ = fs::remove_dir_all(&top);
        let p = Self { top };
        let toml = |name: &str, rest: &str| format!("[package]\nname = \"{name}\"\nversion = \"0.1.0\"\nedition = \"2024\"\n{rest}");
        p.write("packages", "dep/Cargo.toml", &toml("dep", "[dependencies]\nderive = \"0.1.0\"\n"));
        p.write("packages", "dep/build.rs", BUILD);
        p.write("packages", "dep/src/lib.rs", DEP);
        p.write("packages", "derive/Cargo.toml", &toml("derive", "[lib]\nproc-macro = true\n"));
        p.write("packages", "derive/src/lib.rs", DERIVE);
        // A vendor folder: cargo treats what lies there like packages from the registry. One named by its folder is compiled like an own crate.
        for name in ["dep", "derive"] { p.write("packages", &format!("{name}/.cargo-checksum.json"), "{\"files\":{}}"); }
        for at in FOLDERS {
            // By its whole name: of `../packages` cargo makes `a/../packages`, and rustc writes that into a package, which then is another one in each folder.
            p.write(at, ".cargo/config.toml", &format!("[source.crates-io]\nreplace-with = \"folder\"\n[source.folder]\ndirectory = '{}'\n", p.top.join("packages").display()));
            p.write(at, "Cargo.toml", "[workspace]\nresolver = \"3\"\nmembers = [\"base\", \"middle\", \"app\", \"mac\", \"made\"]\n");
            p.write(at, "base/Cargo.toml", &toml("base", ""));
            p.write(at, "made/Cargo.toml", &toml("made", ""));
            p.write(at, "made/build.rs", BUILD);
            p.write(at, "mac/Cargo.toml", &toml("mac", "[lib]\nproc-macro = true\n"));
            p.write(at, "middle/Cargo.toml", &toml("middle", "[dependencies]\nbase = { path = \"../base\" }\nmac = { path = \"../mac\" }\ndep = \"0.1.0\"\n"));
            p.write(at, "app/Cargo.toml", &toml("app", "[dependencies]\nbase = { path = \"../base\" }\nmiddle = { path = \"../middle\" }\nmade = { path = \"../made\" }\n"));
            for (f, t) in [("made/src/lib.rs", MADE), ("base/src/bin/tool.rs", TOOL), ("base/src/lib.rs", BASE), ("mac/src/lib.rs", OWN_MACRO), ("middle/src/lib.rs", MIDDLE), ("app/src/main.rs", APP)] { p.write(at, f, t); }
        }
        p
    }
    fn write(&self, at: &str, file: &str, text: &str) {
        let f = self.top.join(at).join(file);
        fs::create_dir_all(f.parent().unwrap()).unwrap();
        // Some file systems keep time in coarse steps.
        std::thread::sleep(std::time::Duration::from_millis(20));
        fs::write(f, text).unwrap();
    }
    /// Did it work, what was said, and what happened to each crate: the notes of the store and those of the project's own crates.
    fn cargo(&self, at: &str, args: &[&str], tool: bool) -> (bool, Vec<String>, String) {
        let (root, logs) = (self.top.join(at), [self.top.join("store.log"), self.top.join("own.log")]);
        for l in &logs { let _ = fs::remove_file(l); }
        let target = if tool { "with" } else { "without" };
        let mut c = Command::new(env!("CARGO"));
        c.args(args).arg("--offline").current_dir(&root).env("CARGO_TARGET_DIR", root.join(target)).env("RAVUST_COLD_DIR", self.top.join("store")).env("RAVUST_COLD_PACKAGES", self.top.join("packages"));
        c.env("RAVUST_COLD_PACK", "0").env("RAVUST_COLD_LOG", &logs[0]).env("RAVUST_LOG", &logs[1]).env("RUSTC_WRAPPER", if tool { env!("CARGO_BIN_EXE_ravust") } else { "" });
        for v in ["RUSTC_WORKSPACE_WRAPPER", "RUSTFLAGS", "CARGO_INCREMENTAL", "CLIPPY_CONF_DIR", "CLIPPY_ARGS"] { c.env_remove(v); }
        let o = c.output().unwrap();
        // The order in which crates end differs from run to run, and the two target folders have other names.
        let text = String::from_utf8_lossy(&o.stderr).replace(&format!("{0}{target}{0}", std::path::MAIN_SEPARATOR), "/target/");
        let mut said: Vec<String> = Vec::new();
        for l in text.lines().filter(|l| !["Checking", "Compiling", "Finished", "Blocking", "Locking", "Documenting", "Generated"].iter().any(|s| l.trim_start().starts_with(s))) {
            // The last line of all belongs to no message, and stands behind the crate that ended last.
            if l.starts_with("warning") || l.starts_with("error") || l.starts_with("For more information about this error") || said.is_empty() { said.push(String::new()); }
            let last = said.last_mut().unwrap();
            // Of a library and its test cargo shows equal warnings once, and says `(1 duplicate)` beside the one that ended later.
            last.push_str(l.trim_end().split_once(" generated ").map_or(l.trim_end(), |(_, n)| &l[..l.len() - n.len() + n.find(" (").unwrap_or(n.len())]));
            last.push('\n');
        }
        let mut said: Vec<String> = said.into_iter().map(|s| s.trim_end().to_owned()).filter(|s| !s.is_empty() && !s.contains("build failed, waiting for other jobs")).collect();
        said.sort();
        (o.status.success(), said, logs.iter().map(|l| fs::read_to_string(l).unwrap_or_default()).collect())
    }
    /// What the tool says and cargo alone does not, as text.
    fn differs(&self, at: &str, args: &[&str], what: &str) -> Option<String> {
        let (with, without) = (self.cargo(at, args, true), self.cargo(at, args, false));
        ((with.0, &with.1) != (without.0, &without.1)).then(|| format!("{what}\n--- with the tool\n{}\n--- without\n{}\n{}", with.1.join("\n"), without.1.join("\n"), with.2))
    }
    /// With the tool and without it: both say the same. Returns whether it worked, what was said, and the notes.
    fn both(&self, at: &str, args: &[&str], what: &str) -> (bool, Vec<String>, String) {
        let (with, without) = (self.cargo(at, args, true), self.cargo(at, args, false));
        assert_eq!((with.0, &with.1), (without.0, &without.1), "{what}, {at}\n{}", with.2);
        with
    }
    fn output(&self, at: &str, target: &str) -> String {
        let o = Command::new(self.top.join(at).join(target).join("debug").join(format!("app{}", std::env::consts::EXE_SUFFIX))).output().unwrap();
        String::from_utf8(o.stdout).unwrap()
    }
}

/// Lines about crates for which rustc has run.
fn compiled(log: &str) -> Vec<&str> { log.lines().filter(|l| l.contains(": compiled")).collect() }

const CHECK: &[&str] = &["check"];
const ALL: &[&str] = &["check", "--all-targets"];

/// What another folder has checked is not checked again: packages, the project's own crates, its programs and tests.
#[test]
#[cfg_attr(not(windows), ignore = "not switched on there yet")]
fn in_a_second_folder() {
    let p = Two::new("second");
    let (ok, said, log) = p.both(FOLDERS[0], ALL, "first");
    assert!(ok, "{said:?}");
    for w in ["made_for_nobody", "idle", "alone", "unused_here", "helper", "spare", "left"] { assert!(said.iter().any(|s| s.contains(&format!("`{w}`"))), "the example should warn about {w}: {said:?}\n{log}"); }
    let (_, said, log) = p.both(FOLDERS[1], ALL, "second");
    for (name, kind) in [("dep", "check"), ("derive", "proc-macro"), ("mac", "check"), ("base", "check"), ("tool", "check"), ("middle", "check")] { assert!(log.contains(&format!("{name} {kind}: taken")), "{name}\n{log}"); }
    // A test of a crate is another call than the crate itself, and both are there.
    assert_eq!(log.matches("base check: taken").count(), 2, "{log}");
    p.write(FOLDERS[1], "app/src/main.rs", &APP.replace("made::shown(1)", "made::shown()"));
    let (ok, wrong, log) = p.both(FOLDERS[1], CHECK, "an error that shows a file from a script");
    assert!(!ok && wrong.iter().any(|s| s.contains("function defined here") && s.contains("made.rs")), "{wrong:?}\n{log}");
    assert!(!said.iter().chain(&wrong).any(|s| s.contains(&format!("\\{}\\{}\\", p.top.file_name().unwrap().to_string_lossy(), FOLDERS[0]))), "a message names the other folder: {said:?}");
}

/// A check makes less than a build. Neither may take what the other has left, in either order.
#[test]
#[cfg_attr(not(windows), ignore = "not switched on there yet")]
fn beside_a_build() {
    let p = Two::new("build");
    for (at, first, second) in [(FOLDERS[0], CHECK, &["build"][..]), (FOLDERS[1], &["build"][..], CHECK)] {
        for (args, what) in [(first, "first"), (second, "second"), (first, "again")] { assert!(p.both(at, args, what).0, "{at} {what}"); }
        assert_eq!(p.output(at, "with"), p.output(at, "without"));
    }
    // From nothing, with everything in the store.
    fs::remove_dir_all(p.top.join(FOLDERS[0]).join("with")).unwrap();
    for args in [&["build"][..], CHECK] {
        let (ok, _, log) = p.both(FOLDERS[0], args, "from the store");
        assert!(ok && log.contains(if args == CHECK { "dep check: taken" } else { "dep lib: taken" }), "{log}");
    }
    assert_eq!(p.output(FOLDERS[0], "with"), p.output(FOLDERS[0], "without"));
}

/// A branch that another folder had, a new one, and back. In between an edit below, a doc comment and an error above.
#[test]
#[cfg_attr(not(windows), ignore = "not switched on there yet")]
fn branches_and_edits_after_the_store() {
    let p = Two::new("branches");
    let other = (BASE.replace("x * 2", "x * 3").replace("/// Twice.", "/// Three times.\n/// Or so."), MIDDLE.replace("base::double(4)", "base::double(5)"));
    let to = |at: &str, branch: bool| { p.write(at, "base/src/lib.rs", if branch { &other.0 } else { BASE }); p.write(at, "middle/src/lib.rs", if branch { &other.1 } else { MIDDLE }); };
    p.both(FOLDERS[0], CHECK, "first");
    to(FOLDERS[0], true);
    p.both(FOLDERS[0], CHECK, "another branch");
    p.both(FOLDERS[1], CHECK, "the first branch in the second folder");
    to(FOLDERS[1], true);
    p.both(FOLDERS[1], CHECK, "another branch in the second folder");
    for at in FOLDERS {
        to(at, false);
        let (_, _, log) = p.both(at, CHECK, "back");
        assert_eq!(compiled(&log), Vec::<&str>::new(), "{at}: back\n{log}");
    }
    // The crates that came from the store follow what changes below them.
    let at = FOLDERS[1];
    p.write(at, "base/src/lib.rs", &BASE.replace("/// Twice.\n", "\n\n/// Twice.\n/// In more words.\n"));
    let (_, _, log) = p.both(at, CHECK, "lines and a doc comment below");
    assert!(log.contains("middle Check: kept") && log.contains("app Check: kept"), "{log}");
    p.write(at, "app/src/main.rs", &APP.replace("base::hidden()", "base::double(1, 2)"));
    let (ok, said, log) = p.both(at, CHECK, "an error above");
    assert!(!ok && said.iter().any(|s| s.contains("function defined here")), "{said:?}\n{log}");
    p.write(at, "app/src/main.rs", APP);
    assert!(p.both(at, CHECK, "without the error").0);
    // `cargo doc` reads what check made.
    let (ok, _, log) = p.cargo(at, &["doc", "--no-deps"], true);
    assert!(ok, "{log}");
    let page = fs::read_to_string(p.top.join(at).join("with/doc/middle/fn.double.html")).unwrap();
    assert!(page.contains("In more words."), "{page}");
}

/// A crate asks for its folder. The value is in what the check made, where a constant above can use it, so it is good for one folder.
#[test]
#[cfg_attr(not(windows), ignore = "not switched on there yet")]
fn a_folder_in_a_constant() {
    let p = Two::new("folder");
    for at in FOLDERS {
        p.write(at, "base/src/lib.rs", &format!("{BASE}pub const PLACE: &str = env!(\"CARGO_MANIFEST_DIR\");\n"));
        // Above, the length of the name decides whether there is an error.
        p.write(at, "middle/src/lib.rs", &format!("{MIDDLE}pub const LONG: [u8; base::PLACE.len()] = [0; {}];\n", p.top.join(FOLDERS[0]).join("base").to_string_lossy().len()));
    }
    assert!(p.both(FOLDERS[0], CHECK, "fits").0);
    // After an error cargo starts nothing new, so on a busy computer it is chance whether a crate beside it still gives its warning. This way all of them do.
    let all: Vec<&str> = CHECK.iter().copied().chain(["--keep-going"]).collect();
    assert!(!p.both(FOLDERS[1], &all, "is longer").0);
}

/// Without `-C incremental` the project's own crates and programs go to the store by another way.
#[test]
#[cfg_attr(not(windows), ignore = "not switched on there yet")]
fn without_incremental() {
    let p = Two::new("plain");
    for (at, n) in FOLDERS.into_iter().zip(0..) {
        let packages = fs::read_to_string(p.top.join(at).join(".cargo/config.toml")).unwrap();
        p.write(at, ".cargo/config.toml", &format!("{packages}[build]\nincremental = false\n"));
        let (ok, _, log) = p.both(at, ALL, "check");
        assert!(ok && (n == 0 || ["dep check: taken", "middle check: taken", "tool check: taken"].iter().all(|l| log.contains(l))), "{log}");
        assert!(p.both(at, &["build"], "build").0);
        assert_eq!(p.output(at, "with"), p.output(at, "without"));
    }
}

/// Clippy looks into a file with settings and makes only metadata, as a check does. Another setting has to give the other warning, also when the
/// target folder is new. And neither may take what the other has left.
#[test]
#[cfg_attr(not(windows), ignore = "not switched on there yet")]
fn clippy_reads_its_settings() {
    let p = Two::new("clippy");
    let at = FOLDERS[0];
    let clippy: &[&str] = &["clippy"];
    p.write(at, "middle/src/lib.rs", &format!("{MIDDLE}pub fn many(a: u8, b: u8, c: u8) -> u8 {{ a ^ b ^ c }}\n"));
    let warns = |said: &[String]| said.iter().any(|s| s.contains("too many arguments"));
    for (limit, expected) in [("7", false), ("2", true), ("7", false)] {
        p.write(at, "clippy.toml", &format!("too-many-arguments-threshold = {limit}\n"));
        let _ = fs::remove_dir_all(p.top.join(at).join("with"));
        assert_eq!(warns(&p.both(at, clippy, "clippy").1), expected, "at most {limit}");
        assert!(!warns(&p.both(at, CHECK, "check").1));
    }
}

/// Many edits in a row below, and after each one an error or a warning above that shows code from below: directly, through a crate in between,
/// through a macro, as a bound, as a remark in an attribute.
#[test]
#[cfg_attr(not(windows), ignore = "not switched on there yet")]
fn messages_after_many_edits_below() {
    let p = Two::new("many");
    let at = FOLDERS[0];
    let base = |above: &str, long: usize, note: &str, more: &str| format!("fn idle() {{\n{}}}\n{above}/// Twice.\npub fn double(x: u32) -> u32 {{ x * 2 + 7 }}\n{note}pub fn hidden() -> u32 {{ 1 }}\npub trait Low {{ fn low(&self, a: u8); }}\npub fn need<T: Low>(_: T) {{\n{more}}}\n#[macro_export] macro_rules! mk {{ ($n:ident) => {{ pub struct $n {{ pub a: u32 }} impl $n {{ pub fn len(&self, _: u32) {{}} }} }} }}\npub struct Shut {{ inside: u32 }}\nimpl Shut {{ pub fn new() -> Self {{ Shut {{ inside: 1 }} }} pub fn get(&self) -> u32 {{ self.inside }} }}\n", "    let _ = 1;\n".repeat(long));
    p.write(at, "middle/src/lib.rs", "pub use base::{double, need, Shut};\nbase::mk!(Made);\npub fn all() -> String { format!(\"{}\", base::hidden()) }\npub fn generic<T: base::Low>(t: T) { base::need(t) }\n");
    let good = "fn main() { println!(\"{} {}\", middle::all(), base::hidden()); }\n";
    let bad = ["fn main() { middle::double(); }\n", "fn main() { middle::Made { a: 1 }.len(); }\n", "fn main() { middle::need(1); }\n", "fn main() { middle::generic(1); }\n", "fn main() { let _ = middle::Shut::new().inside; }\n", "struct X; impl base::Low for X { fn low(&self) {} }\nfn main() { }\n"];
    let steps = [("", 40, "", ""), ("\n\n\n", 40, "", ""), ("", 0, "", ""), ("// ü\n", 0, "", "    let _ = 2;\n"), ("", 3, "#[deprecated = \"one\"]\n", ""), ("\n", 3, "#[deprecated = \"two\"]\n", ""), ("\n", 30, "#[must_use]\n", "\n\n"), ("", 1, "", "")];
    let mut wrong = Vec::new();
    for (i, (above, long, note, more)) in steps.into_iter().enumerate() {
        p.write(at, "base/src/lib.rs", &base(above, long, note, more));
        // Sometimes the crates above hear of two edits at once.
        if i % 3 != 2 { p.write(at, "app/src/main.rs", good); wrong.extend(p.differs(at, CHECK, &format!("step {i}, good"))); }
        for b in [bad[i % bad.len()], bad[(i + 2) % bad.len()]] { p.write(at, "app/src/main.rs", b); wrong.extend(p.differs(at, CHECK, &format!("step {i}, {b}"))); }
    }
    assert!(wrong.is_empty(), "{} are wrong\n{}", wrong.len(), wrong.join("\n\n"));
}
