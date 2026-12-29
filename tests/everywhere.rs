//! With `RAVUST_SHARED` two computers of one person give the same crate the same name and the same bytes, and nothing that names a
//! folder of one computer is good for the other. The second computer is another set of folders here.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

struct Computer { root: PathBuf }

/// Everything kept: key, whether it is good for one computer only, name of the entry.
type Kept = BTreeMap<String, Vec<(String, bool, String)>>;

impl Computer {
    fn new(test: &str, name: &str, packages: &[(&str, &str, &str)], main: &str) -> Self {
        let c = Self { root: Path::new(env!("CARGO_TARGET_TMPDIR")).join("everywhere").join(test).join(name) };
        let _ = fs::remove_dir_all(&c.root);
        let mut all = String::new();
        // As from a registry: cargo names a package in a folder of its own after that folder, one from a registry only after its version.
        c.write(".cargo/config.toml", "[source.crates-io]\nreplace-with = \"here\"\n[source.here]\ndirectory = \"packages\"\n");
        for (package, more, lib) in packages {
            c.write(&format!("packages/{package}/Cargo.toml"), &format!("[package]\nname = \"{package}\"\nversion = \"1.0.0\"\nedition = \"2024\"\n{more}"));
            c.write(&format!("packages/{package}/.cargo-checksum.json"), "{\"files\":{},\"package\":\"0000000000000000000000000000000000000000000000000000000000000000\"}");
            c.write(&format!("packages/{package}/src/lib.rs"), lib);
            c.write(&format!("packages/{package}/src/text.txt"), "text");
            all += &format!("{package} = \"1\"\n");
        }
        for app in ["first", "second"] {
            c.write(&format!("{app}/Cargo.toml"), &format!("[package]\nname = \"app\"\nversion = \"1.0.0\"\nedition = \"2024\"\n[workspace]\n[dependencies]\n{all}"));
            c.write(&format!("{app}/src/main.rs"), main);
        }
        c
    }
    fn write(&self, file: &str, text: &str) {
        let f = self.root.join(file);
        fs::create_dir_all(f.parent().unwrap()).unwrap();
        fs::write(f, text).unwrap();
    }
    /// What the program prints, and the log.
    fn build(&self, app: &str) -> (String, String) {
        let log = self.root.join("log");
        let _ = fs::remove_file(&log);
        let target = self.root.join(app).join("target");
        // Microsoft's linker writes the time. Another one is told here to write something of this computer.
        let path = if cfg!(windows) { std::env::var_os("PATH").unwrap() } else {
            self.write("bin/cc", &format!("#!/bin/sh\nPATH=\"${{PATH#*:}}\" exec cc \"$@\" -Wl,--build-id=0x{:08x}\n", self.root.as_os_str().len()));
            assert!(Command::new("chmod").arg("+x").arg(self.root.join("bin/cc")).status().unwrap().success());
            std::env::join_paths(std::iter::once(self.root.join("bin")).chain(std::env::split_paths(&std::env::var_os("PATH").unwrap()))).unwrap()
        };
        let out = Command::new("cargo").args(["build", "--offline"]).current_dir(self.root.join(app)).env("CARGO_TARGET_DIR", &target).env("CARGO_INCREMENTAL", "0").env("PATH", path)
            .env_remove("CARGO_BUILD_RUSTC_WRAPPER").env("RUSTC_WRAPPER", env!("CARGO_BIN_EXE_ravust")).env("RAVUST_SHARED", self.root.join("shared"))
            .env("RAVUST_COLD_DIR", self.root.join("store")).env("RAVUST_COLD_LOG", &log).env("RAVUST_COLD_PACKAGES", self.root.join("packages")).env("RAVUST_COLD_PACK", "0").output().unwrap();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        let exe = target.join("debug").join(format!("app{}", std::env::consts::EXE_SUFFIX));
        (String::from_utf8(Command::new(exe).output().unwrap().stdout).unwrap(), fs::read_to_string(&log).unwrap_or_default())
    }
    /// What is kept of `package`.
    fn kept(&self, package: &str) -> Kept {
        let mut all = Kept::new();
        for f in fs::read_dir(self.root.join("store/index")).unwrap().flat_map(|d| fs::read_dir(d.unwrap().path()).unwrap()).map(|f| f.unwrap().path()) {
            let list: serde_json::Value = serde_json::from_slice(&fs::read(&f).unwrap()).unwrap();
            for made in list.as_array().unwrap() {
                let entry = made["entry"].as_str().unwrap();
                let Some(name) = names(&self.root.join("store/entry").join(entry)).into_iter().find(|n| n.starts_with(&format!("lib{package}-")) && n.ends_with(".rlib")) else { continue };
                all.entry(name).or_default().push((f.file_stem().unwrap().to_str().unwrap().to_owned(), made["bound"].as_bool().unwrap(), entry.to_owned()));
            }
        }
        assert!(!all.is_empty(), "nothing kept of {package}");
        all
    }
    fn library(&self, kept: &Kept) -> Vec<Vec<u8>> {
        kept.iter().flat_map(|(name, l)| l.iter().map(move |(_, _, entry)| (name, entry))).flat_map(|(name, entry)| { let d = self.root.join("store/entry").join(entry); [d.join(name), d.join(name).with_extension("rmeta")] }).map(|f| fs::read(f).unwrap()).collect()
    }
}

fn walk(dir: &Path) -> Vec<PathBuf> { fs::read_dir(dir).unwrap().map(|e| e.unwrap().path()).flat_map(|p| if p.is_dir() { walk(&p) } else { vec![p] }).collect() }

fn names(dir: &Path) -> BTreeSet<String> { fs::read_dir(dir).into_iter().flatten().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect() }

fn two(test: &str, packages: &[(&str, &str, &str)], main: &str) -> [Computer; 2] { ["one", "another-with-a-longer-name"].map(|n| Computer::new(test, n, packages, main)) }

fn is_bound(kept: &Kept) -> bool { kept.values().flatten().all(|k| k.1) }

/// A crate that asks for nothing, one above it, and one that takes in a file by way of its folder.
#[test]
#[cfg_attr(not(windows), ignore = "not switched on there yet")]
fn the_same_names_and_bytes() {
    let packages = [
        ("below", "", "pub fn first(l: &[u8]) -> u8 { l[0] }\npub fn all<T: Clone>(t: &[T]) -> Vec<T> { t.to_vec() }"),
        ("above", "[dependencies]\nbelow = \"1\"\n", "pub fn one() -> u8 { below::first(&below::all(&[1u8, 2])) }"),
        // The linker writes other bytes on each computer, and the crate above still has one name. Only for a macro from the list of known ones, so it
        // borrows a name from there. Another one could read the name of the user.
        ("educe", "[lib]\nproc-macro = true\n", "#[proc_macro]\npub fn number(_: proc_macro::TokenStream) -> proc_macro::TokenStream { \"40 + 2\".parse().unwrap() }"),
        ("uses", "[dependencies]\neduce = \"1\"\n", "pub fn number() -> u8 { educe::number!() }"),
        ("takes", "", "pub const TEXT: &str = include_str!(concat!(env!(\"CARGO_MANIFEST_DIR\"), \"/src/text.txt\"));"),
    ];
    let all = two("same", &packages, "fn main() { println!(\"{} {} {}\", above::one(), uses::number(), takes::TEXT); }");
    for c in &all { assert_eq!(c.build("first").0, "1 42 text\n"); }
    for p in ["below", "above", "uses", "takes"] {
        let [a, b] = [0, 1].map(|i| all[i].kept(p));
        let said = |c: &Computer| fs::read_to_string(c.root.join("log")).unwrap_or_default();
        assert_eq!(a, b, "{p}\n{}\n{}", said(&all[0]), said(&all[1]));
        assert!(!is_bound(&a), "{p}");
        assert!(all[0].library(&a) == all[1].library(&b), "{p} has other bytes");
        for c in &all { let folder = c.root.to_str().unwrap().as_bytes(); assert!(!c.library(&a).iter().any(|d| d.windows(folder.len()).any(|w| w == folder)), "{p} names a folder"); }
    }
    let macros = [0, 1].map(|i| { let d = all[i].root.join("first/target"); walk(&d).into_iter().find(|f| f.file_name().is_some_and(|n| n.to_string_lossy().contains("educe-") && n.to_string_lossy().ends_with(std::env::consts::DLL_SUFFIX))).unwrap() });
    assert!(fs::read(&macros[0]).unwrap() != fs::read(&macros[1]).unwrap(), "the macros are the same file, so this shows nothing");
    // The next project on the same computer takes them, and cargo finds its files in the right places.
    let (said, log) = all[1].build("second");
    assert_eq!((said.as_str(), log.matches(" lib: taken").count()), ("1 42 text\n", 4), "{log}");
    assert_eq!(all[1].build("second").1, "", "built again");
    // An edit of a file that was taken in is noticed. Cargo itself never looks at such a file again, so in a new folder.
    all[1].write("packages/takes/src/text.txt", "new");
    fs::remove_dir_all(all[1].root.join("second/target")).unwrap();
    assert_eq!(all[1].build("second").0, "1 42 new\n");
}

/// The folder in the program itself, in plain letters and in those of Windows, and what is made of it: good for one computer only.
#[test]
#[cfg_attr(not(windows), ignore = "not switched on there yet")]
fn a_folder_in_the_program() {
    const WIDE: &str = "const S: &[u8] = env!(\"CARGO_MANIFEST_DIR\").as_bytes();\nconst fn wide() -> [u16; S.len()] { let mut w = [0; S.len()]; let mut i = 0; while i < S.len() { w[i] = S[i] as u16; i += 1; } w }\npub static NAME: [u16; S.len()] = wide();\npub fn text() -> String { String::from_utf16_lossy(&NAME) }";
    let packages = [("plain", "", "pub fn text() -> &'static str { env!(\"CARGO_MANIFEST_DIR\") }"), ("wide", "", WIDE), ("length", "", "pub const LENGTH: usize = env!(\"CARGO_MANIFEST_DIR\").len();")];
    let all = two("named", &packages, "fn main() { println!(\"{}|{}|{}\", plain::text(), wide::text(), length::LENGTH); }");
    for c in &all {
        let folder = |p: &str| c.root.join("packages").join(p).to_str().unwrap().to_owned();
        let right = |said: &str| said.trim().split('|').map(|t| t.replace('\\', "/")).eq([folder("plain").replace('\\', "/"), folder("wide").replace('\\', "/"), folder("length").len().to_string()]);
        for app in ["first", "second"] { let (said, log) = c.build(app); assert!(right(&said), "{said}"); assert!(app == "first" || log.matches(" lib: taken").count() == 3, "{log}"); }
    }
    for p in ["plain", "wide", "length"] {
        let [a, b] = [0, 1].map(|i| all[i].kept(p));
        assert!(is_bound(&a) && is_bound(&b), "{p} would be given to the other computer");
        assert!(a.values().flatten().all(|k| !b.values().flatten().any(|l| l.2 == k.2)), "{p}: two results with one name");
    }
}

/// A macro that has its folder in it can give every crate above another number.
#[test]
#[cfg_attr(not(windows), ignore = "not switched on there yet")]
fn a_folder_in_a_macro() {
    let packages = [
        ("displaydoc", "[lib]\nproc-macro = true\n", "const LENGTH: usize = env!(\"CARGO_MANIFEST_DIR\").len();\n#[proc_macro]\npub fn length(_: proc_macro::TokenStream) -> proc_macro::TokenStream { LENGTH.to_string().parse().unwrap() }"),
        ("unknown", "[lib]\nproc-macro = true\n", "#[proc_macro]\npub fn one(_: proc_macro::TokenStream) -> proc_macro::TokenStream { \"1\".parse().unwrap() }"),
        ("above_unknown", "[dependencies]\nunknown = \"1\"\n", "pub fn one() -> usize { unknown::one!() }"),
        ("asks", "[dependencies]\ndisplaydoc = \"1\"\n", "pub fn length() -> usize { displaydoc::length!() }"),
    ];
    let all = two("macro", &packages, "fn main() { println!(\"{}\", asks::length() * above_unknown::one()); }");
    for c in &all { for app in ["first", "second"] { assert_eq!(c.build(app).0, format!("{}\n", c.root.join("packages/displaydoc").as_os_str().len())); } }
    for p in ["asks", "above_unknown"] {
        let [a, b] = [0, 1].map(|i| all[i].kept(p).into_values().flatten().map(|k| k.0).collect::<BTreeSet<_>>());
        assert!(a.is_disjoint(&b), "{p} {a:?}");
    }
}

/// `target-cpu=native` means another processor on another computer.
#[test]
#[cfg_attr(not(windows), ignore = "not switched on there yet")]
fn made_for_this_processor() {
    let all = two("native", &[("fast", "", "pub fn one() -> u8 { 1 }")], "fn main() { println!(\"{}\", fast::one()); }");
    for c in &all { c.write("first/.cargo/config.toml", "[build]\nrustflags = [\"-Ctarget-cpu=native\"]\n"); assert_eq!(c.build("first").0, "1\n"); }
    // Elsewhere nothing says which processor it is, so nothing is kept.
    if cfg!(not(windows)) { assert!(all.iter().all(|c| names(&c.root.join("store/index")).is_empty())); return; }
    let [a, b] = [0, 1].map(|i| all[i].kept("fast").into_values().flatten().map(|k| k.0).collect::<BTreeSet<_>>());
    assert!(a.is_disjoint(&b), "{a:?}");
}
