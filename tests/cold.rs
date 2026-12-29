//! Two projects that share dependencies and a store. Each program must print what it prints without the tool, whatever
//! changed in between.
#![allow(clippy::unwrap_used, clippy::panic, clippy::expect_used)]

mod compiler;

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

const LIB: &str = r#"
include!(concat!(env!("OUT_DIR"), "/made.rs"));
#[derive(derive::Number)] pub struct Counted;
pub fn all() -> String {
    let folder = std::path::Path::new(env!("OUT_DIR"));
    format!("made {MADE} | asked {} | number {} | feature {} | text {} | the folder has it {}", option_env!("ASKED").unwrap_or("-"), Counted::number(), cfg!(feature = "more"), include_str!("text.txt").trim(), folder.join("made.rs").is_file())
}
"#;
const DERIVE: &str = "extern crate proc_macro;\n#[proc_macro_derive(Number)] pub fn number(_: proc_macro::TokenStream) -> proc_macro::TokenStream { \"impl Counted { pub fn number() -> u32 { 1 } }\".parse().unwrap() }\n";
const BUILD: &str = r#"
use std::{env, fs, path::Path};
fn main() {
    let out = env::var("OUT_DIR").unwrap();
    let watched = env::var("WATCHED").unwrap_or_default();
    println!("cargo::rerun-if-env-changed=WATCHED");
    println!("cargo::rerun-if-env-changed=FLAVOUR");
    let text = if watched.is_empty() { String::new() } else { println!("cargo::rerun-if-changed={watched}"); fs::read_to_string(&watched).unwrap() };
    println!("cargo::rustc-check-cfg=cfg(nothing)");
    fs::write(Path::new(&out).join("made.rs"), format!("pub const MADE: &str = {:?};", format!("{} {}", env::var("FLAVOUR").unwrap_or("plain".into()), text.trim()))).unwrap();
    if env::var_os("CLIMBS").is_some() { fs::write(Path::new(&out).join("../beside.txt"), "x").unwrap(); }
}
"#;

const INCREMENTAL: (&str, &str) = ("INCREMENTAL", "1");

struct Place { root: PathBuf }

impl Place {
    fn new(name: &str) -> Self {
        let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("cold-{name}"));
        let _ = fs::remove_dir_all(&root);
        let p = Self { root };
        p.write("packages/dep/Cargo.toml", "[package]\nname = \"dep\"\nversion = \"1.0.0\"\nedition = \"2024\"\n[features]\nmore = []\n[dependencies]\nderive = { path = \"../derive\" }\n[workspace]\n");
        p.write("packages/dep/src/lib.rs", LIB);
        p.write("packages/dep/src/text.txt", "one");
        p.write("packages/dep/build.rs", BUILD);
        p.write("packages/derive/Cargo.toml", "[package]\nname = \"derive\"\nversion = \"1.0.0\"\nedition = \"2024\"\n[lib]\nproc-macro = true\n[workspace]\n");
        p.write("packages/derive/src/lib.rs", DERIVE);
        for app in ["first", "second"] {
            p.write(&format!("{app}/Cargo.toml"), "[package]\nname = \"app\"\nversion = \"1.0.0\"\nedition = \"2024\"\n[features]\nmore = [\"dep/more\"]\n[dependencies]\ndep = { path = \"../packages/dep\" }\n[workspace]\n");
            p.write(&format!("{app}/src/main.rs"), "fn main() { println!(\"{}\", dep::all()); }");
        }
        p
    }
    fn write(&self, file: &str, text: &str) {
        let f = self.root.join(file);
        fs::create_dir_all(f.parent().unwrap()).unwrap();
        fs::write(f, text).unwrap();
    }
    /// What the program prints, and what happened to each unit.
    fn build(&self, app: &str, env: &[(&str, &str)], args: &[&str]) -> (String, String) {
        let log = self.root.join("log");
        let _ = fs::remove_file(&log);
        let run = |tool: bool| {
            let target = self.root.join(app).join(if tool { "target" } else { "plain" });
            let mut c = Command::new("cargo");
            if let Some((_, t)) = env.iter().find(|e| e.0 == "TOOLCHAIN") { c = Command::new("rustup"); c.args(["run", t, "cargo"]); }
            c.arg("build").args(args).current_dir(self.root.join(app)).env("CARGO_TARGET_DIR", &target).env("CARGO_INCREMENTAL", if env.contains(&INCREMENTAL) { "1" } else { "0" }).env_remove("CARGO_BUILD_RUSTC_WRAPPER").env("RUSTC_WRAPPER", "").envs(env.iter().copied());
            if tool { c.env("RUSTC_WRAPPER", env!("CARGO_BIN_EXE_ravust")).env("RAVUST_COLD_DIR", self.root.join("store")).env("RAVUST_COLD_LOG", &log).env("RAVUST_COLD_PACKAGES", self.root.join("packages")); }
            // Everything within the build, so that the next one finds it; tests/later.rs is about the work after it.
            if tool && !env.iter().any(|e| e.0 == "RAVUST_COLD_PACK") { c.env("RAVUST_COLD_PACK", "0"); }
            let out = c.output().unwrap();
            assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
            // Cargo has to be content with what it finds.
            let again = c.output().unwrap();
            assert!(!String::from_utf8_lossy(&again.stderr).contains("Compiling"), "built again: {}", String::from_utf8_lossy(&again.stderr));
            let exe = target.join("debug").join(format!("app{}", std::env::consts::EXE_SUFFIX));
            String::from_utf8(Command::new(exe).output().unwrap().stdout).unwrap()
        };
        let with = run(true);
        let _ = fs::remove_dir_all(self.root.join(app).join("plain"));
        assert_eq!(with, run(false), "the program of an ordinary build says something else");
        (with, fs::read_to_string(&log).unwrap_or_default())
    }
    fn clean(&self, app: &str) { let _ = fs::remove_dir_all(self.root.join(app).join("target")); }
}

fn taken(log: &str) -> usize { log.lines().filter(|l| l.contains(": taken")).count() }

#[test]
#[cfg_attr(not(windows), ignore = "not switched on there yet")]
fn a_second_project_takes_everything() {
    let p = Place::new("second");
    let (one, log) = p.build("first", &[], &[]);
    assert_eq!(taken(&log), 0, "{log}");
    let (two, log) = p.build("second", &[], &[]);
    // The macro, the build script, its run, and the library.
    // The program itself is linked again from its objects.
    let program = if cfg!(windows) { assert!(log.contains("app program: linked from kept objects"), "{log}"); 1 } else { 0 };
    assert_eq!((one, taken(&log), log.lines().count()), (two, 4, 4 + program), "{log}");
    p.clean("second");
    assert_eq!(taken(&p.build("second", &[], &[]).1), 4);
}

/// A project can hand variables to every build script (`[env]`). sccache asks for one that holds the project's folder. It says nothing about
/// the result. Any other variable counts, and the note names it.
#[test]
#[cfg_attr(not(windows), ignore = "not switched on there yet")]
fn variables_that_a_project_sets() {
    let p = Place::new("variables");
    for app in ["first", "second"] { p.write(&format!("{app}/.cargo/config.toml"), "[env]\nSCCACHE_BASEDIRS = { value = \"\", relative = true }\n"); }
    p.build("first", &[], &[]);
    let (_, log) = p.build("second", &[], &[]);
    assert_eq!(taken(&log), 4, "{log}");
    p.write("second/.cargo/config.toml", "[env]\nSOME_FOLDER = { value = \"\", relative = true }\n");
    p.clean("second");
    let (_, log) = p.build("second", &[], &[]);
    assert!(log.contains("script: run") && log.contains("another value of SOME_FOLDER"), "{log}");
}

/// The library of a package is one file for all target folders. Whoever writes into it does no harm to the next project.
#[test]
#[cfg_attr(not(windows), ignore = "not switched on there yet")]
fn target_folders_share_one_file() {
    let p = Place::new("shared");
    p.build("first", &[], &[]);
    let find = |d: &str| walk(&p.root.join(d)).into_iter().filter(|f| f.file_name().is_some_and(|n| n.to_string_lossy().starts_with("libdep") && n.to_string_lossy().ends_with(".rlib"))).collect::<Vec<_>>();
    let (kept, mine) = (find("store/entry").remove(0), find("first/target").remove(0));
    let time = |f: &Path| fs::metadata(f).unwrap().modified().unwrap();
    assert_eq!(time(&kept), time(&mine));
    // One write reaches both names, so it is one file.
    let mut data = fs::read(&mine).unwrap();
    data.push(0);
    fs::write(&mine, &data).unwrap();
    assert_eq!(fs::read(&kept).unwrap(), data, "it is the same file");
    let last = data.len() - 9;
    data[last] ^= 1;
    fs::write(&mine, &data[..data.len() - 1]).unwrap();
    let (_, log) = p.build("second", &[], &[]);
    assert!(log.contains("dep lib: compiled") && log.contains("gone or damaged"), "{log}");
    // The tool switched off, a build in the first folder makes a file of its own.
    fs::File::options().write(true).open(p.root.join("packages/dep/src/lib.rs")).unwrap().set_modified(std::time::SystemTime::now()).unwrap();
    let before = fs::read(find("store/entry").remove(0)).unwrap();
    p.build("second", &[("RAVUST_OFF", "1")], &[]);
    p.build("second", &[("ASKED", "later")], &[]);
    let after = find("store/entry").into_iter().map(|f| fs::read(f).unwrap()).filter(|d| *d == before).count();
    assert_eq!(after, 1, "the store has changed");
}

/// A shared file lives as long as one folder has a name for it: neither `cargo clean` nor a store that drops an entry takes it from
/// anybody else.
#[test]
#[cfg_attr(not(windows), ignore = "not switched on there yet")]
fn cleaning_one_side_leaves_the_other() {
    let p = Place::new("cleaned");
    p.build("first", &[], &[]);
    p.build("second", &[], &[]);
    let read = |d: &str| { let mut l: Vec<_> = walk(&p.root.join(d)).into_iter().filter(|f| f.extension().is_some_and(|e| e == "rlib")).map(|f| (f.file_name().unwrap().to_owned(), fs::read(f).unwrap())).collect(); l.sort(); l };
    let (kept, mine) = (read("store/entry"), read("second/target"));
    assert!(!kept.is_empty() && !mine.is_empty());
    let clean = Command::new("cargo").arg("clean").current_dir(p.root.join("first")).env("CARGO_TARGET_DIR", p.root.join("first/target")).output().unwrap();
    assert!(clean.status.success(), "{}", String::from_utf8_lossy(&clean.stderr));
    assert!(read("first/target").is_empty() && read("store/entry") == kept && read("second/target") == mine);
    // The store is as good as before, for the cleaned folder too.
    assert_eq!(taken(&p.build("first", &[], &[]).1), 4);
    // The store has no room and drops what it can. The files of build scripts stay, because code may name them at run time.
    fs::remove_file(p.root.join("store/tidied")).unwrap();
    p.build("first", &[("RAVUST_COLD_GB", "0"), ("ASKED", "for one more")], &[]);
    let left: Vec<PathBuf> = fs::read_dir(p.root.join("store/entry")).unwrap().map(|e| e.unwrap().path()).collect();
    assert!(read("store/entry").is_empty() && !left.is_empty() && left.iter().all(|e| e.join("stdout").is_file()), "{left:?}");
    assert!(read("second/target") == mine && !read("first/target").is_empty());
    // Cargo has nothing to do in a folder whose entries are gone, and a changed program links with the files that are left.
    p.write("second/src/main.rs", "fn main() { println!(\"again {}\", dep::all()); }");
    let (said, log) = p.build("second", &[], &[]);
    assert!(said.starts_with("again") && !log.contains("dep lib"), "{said}{log}");
}

/// zlib and libgit2: cargo tells the upper script where the lower one put its files, and that is another folder in every project.
#[test]
fn a_script_that_needs_the_files_of_another_one() {
    let p = Place::new("links");
    let package = |name: &str, needs: &str, script: &str, lib: &str| {
        p.write(&format!("packages/{name}/Cargo.toml"), &format!("[package]\nname = \"{name}\"\nversion = \"1.0.0\"\nedition = \"2024\"\nlinks = \"{name}\"\n[dependencies]\n{needs}\n[workspace]\n"));
        p.write(&format!("packages/{name}/build.rs"), script);
        p.write(&format!("packages/{name}/src/lib.rs"), lib);
    };
    package("low", "", "fn main() { let out = std::env::var(\"OUT_DIR\").unwrap(); std::fs::write(format!(\"{out}/number.txt\"), \"7\").unwrap(); println!(\"cargo::metadata=root={out}\"); println!(\"cargo::rerun-if-changed=build.rs\"); }", "");
    package("high", "low = { path = \"../low\" }", "fn main() { let (out, low) = (std::env::var(\"OUT_DIR\").unwrap(), std::env::var(\"DEP_LOW_ROOT\").unwrap()); std::fs::copy(format!(\"{low}/number.txt\"), format!(\"{out}/copy.txt\")).unwrap(); println!(\"cargo::rustc-env=LOW={low}\"); println!(\"cargo::rustc-env=COPY={out}/copy.txt\"); println!(\"cargo::rustc-link-search=native={low}\"); println!(\"cargo::rerun-if-changed=build.rs\"); }",
        "pub fn number() -> &'static str { include_str!(env!(\"COPY\")) }");
    for app in ["first", "second"] {
        p.write(&format!("{app}/Cargo.toml"), "[package]\nname = \"app\"\nversion = \"1.0.0\"\nedition = \"2024\"\n[dependencies]\nhigh = { path = \"../packages/high\" }\n[workspace]\n");
        p.write(&format!("{app}/src/main.rs"), "fn main() { println!(\"{}\", high::number()); }");
    }
    p.build("first", &[], &[]);
    let (said, log) = p.build("second", &[], &[]);
    assert!(said.trim() == "7" && !log.lines().any(|l| !l.contains(": taken in") && !l.contains("app program: linked from kept objects")), "{said}{log}");
    // Cargo reads this project's folder, not the kept one.
    let outputs: Vec<String> = walk(&p.root.join("second/target")).into_iter().filter(|f| f.file_name().is_some_and(|n| n == "stdout" || n == "output")).filter_map(|f| fs::read_to_string(f).ok()).filter(|t| t.contains("LOW=")).collect();
    assert!(!outputs.is_empty() && outputs.iter().all(|t| t.contains("second") && !t.contains("store")), "{outputs:?}");
    // The lower one says something else: the upper one runs again.
    p.write("packages/low/build.rs", &fs::read_to_string(p.root.join("packages/low/build.rs")).unwrap().replace("\"7\"", "\"8\""));
    p.clean("second");
    assert_eq!(p.build("second", &[], &[]).0.trim(), "8");
}

fn walk(d: &Path) -> Vec<PathBuf> { fs::read_dir(d).into_iter().flatten().filter_map(Result::ok).map(|e| e.path()).flat_map(|p| if p.is_dir() { walk(&p) } else { vec![p] }).collect() }

/// What rustc made in this profile: in `build/<crate>/<hash>/out`, with older cargos all together in `deps`.
fn made(profile: &Path) -> Vec<PathBuf> { ["build", "deps"].into_iter().flat_map(|d| walk(&profile.join(d))).collect() }
fn library(profile: &Path, name: &str) -> PathBuf { made(profile).into_iter().find(|f| f.extension().is_some_and(|e| e == "rlib") && f.file_name().unwrap().to_string_lossy().starts_with(&format!("lib{name}"))).unwrap() }

/// The project's own crates come from the store in every checkout of it, unless the folder is part of the program.
#[test]
#[cfg_attr(not(windows), ignore = "not switched on there yet")]
fn own_crates() {
    let p = Place::new("own");
    // `word` writes a constant; `names` writes the folder of the package it is used in, which cargo only tells the macro. `words` has the
    // first, `tells` has both. Nobody can see from outside which macro of a crate asks for the folder, so all of `tells` counts as asking.
    let word = "extern crate proc_macro;\n#[proc_macro] pub fn word(_: proc_macro::TokenStream) -> proc_macro::TokenStream { \"3\".parse().unwrap() }\n";
    let names = "#[proc_macro] pub fn names(_: proc_macro::TokenStream) -> proc_macro::TokenStream { format!(\"{:?}\", std::env::var(\"CARGO_MANIFEST_DIR\").unwrap()).parse().unwrap() }\n";
    for app in ["first", "second"] {
        p.write(&format!("{app}/Cargo.toml"), "[package]\nname = \"app\"\nversion = \"1.0.0\"\nedition = \"2024\"\n[dependencies]\nown = { path = \"own\" }\nshows = { path = \"shows\" }\nasks = { path = \"asks\" }\ninlines = { path = \"inlines\" }\nbeside = { path = \"beside\" }\n[workspace]\n");
        p.write(&format!("{app}/src/main.rs"), "fn main() { let there = |f: &str| std::path::Path::new(f).parent().unwrap().join(\"src/main.rs\").canonicalize().unwrap() == std::path::Path::new(concat!(env!(\"CARGO_MANIFEST_DIR\"), \"/src/main.rs\")).canonicalize().unwrap(); let trace = own::trace(); let at = trace.lines().find_map(|l| Some(l.trim().strip_prefix(\"at \")?.rsplit_once(\"lib.rs\")?.0).filter(|p| p.contains(\"own\"))).unwrap_or_else(|| panic!(\"{trace}\")); println!(\"{} {} {} {} {} {}\", own::place(), there(shows::FOLDER), there(asks::folder()), there(inlines::folder::<u8>()), there(at.trim_end_matches(['/', '\\\\']).trim_end_matches(\"src\")), beside::word()); }");
        let package = |name: &str, more: &str, lib: &str| {
            p.write(&format!("{app}/{name}/Cargo.toml"), &format!("[package]\nname = \"{name}\"\nversion = \"1.0.0\"\nedition = \"2024\"\n{more}"));
            p.write(&format!("{app}/{name}/src/lib.rs"), lib);
        };
        let uses = "[dependencies]\nwords = { path = \"../words\" }\n";
        let tells = "[dependencies]\ntells = { path = \"../tells\" }\n";
        package("words", "[lib]\nproc-macro = true\n", word);
        package("tells", "[lib]\nproc-macro = true\n", &format!("{word}{names}"));
        package("own", uses, "pub fn place() -> String { format!(\"{} {} {} {}\", file!(), line!(), words::word!(), include_str!(concat!(env!(\"CARGO_MANIFEST_DIR\"), \"/text.txt\"))) }\n// The debugger's names of the files, through the program's debug information.\npub fn trace() -> String { std::backtrace::Backtrace::force_capture().to_string() }");
        p.write(&format!("{app}/own/text.txt"), "text");
        package("shows", "", "pub const FOLDER: &str = env!(\"CARGO_MANIFEST_DIR\");");
        package("asks", tells, "pub fn folder() -> &'static str { tells::names!() }");
        // Uses the harmless macro of the crate that has both.
        package("beside", tells, "pub fn word() -> u32 { tells::word!() }");
        // Nobody has compiled this one: the folder stands only in the metadata.
        package("inlines", tells, "pub fn folder<T>() -> &'static str { tells::names!() }");
    }
    // The log also says why something is for one folder only. What happened to a crate is the line with one of these two words.
    let how = |log: &str, l: &str| log.lines().find_map(|x| x.strip_prefix(l)?.split([',', ' ']).nth(1).filter(|w| ["taken", "compiled"].contains(w)).map(str::to_owned)).unwrap_or_default();
    let four = |log: &str| ["words proc-macro", "own lib", "shows lib", "asks lib", "inlines lib"].map(|l| how(log, l)).join(" ");
    assert_eq!(p.build("first", &[("RAVUST_COLD_OWN", "no")], &[]).1, "", "switched off");
    for more in [&[][..], &[INCREMENTAL]] {
        for app in ["first", "second"] { p.clean(app); }
        p.build("first", more, &[]);
        let (said, log) = p.build("second", more, &[]);
        assert_eq!(four(&log), "taken taken compiled compiled compiled", "{log}");
        assert!(said.contains("3 text true true true true"), "{said}");
        assert!(how(&log, "beside lib") == "compiled" && said.trim().ends_with("true 3"), "{said}{log}");
        // Each folder has its own version of the ones that name it.
        for app in ["first", "second"] {
            p.clean(app);
            let (said, log) = p.build(app, more, &[]);
            assert_eq!(four(&log), "taken taken taken taken taken", "{log}");
            assert!(said.contains("3 text true true true true"), "{said}");
        }
    }
    // The kept library is the very file that was compiled in the first folder. A new one there takes its place and leaves the kept one
    // alone, with the tool and without. For that the first folder has to compile it, so this part has a store of its own.
    let (store, aside) = (p.root.join("store"), p.root.join("store-aside"));
    fs::rename(&store, &aside).unwrap();
    for off in [&[INCREMENTAL][..], &[INCREMENTAL, ("RAVUST_OFF", "1")]] {
        let _ = fs::remove_dir_all(&store);
        p.clean("first");
        let (_, log) = p.build("first", &[INCREMENTAL], &[]);
        assert_eq!(how(&log, "own lib"), "compiled", "{log}");
        let library = || library(&p.root.join("first/target/debug"), "own");
        let before = fs::read(library()).unwrap();
        p.write("first/own/text.txt", "edited in the first");
        p.build("first", off, &[]);
        assert!(fs::read(library()).unwrap() != before);
        p.write("first/own/text.txt", "text");
        p.clean("second");
        let (said, log) = p.build("second", &[INCREMENTAL], &[]);
        assert!(said.contains("3 text true true true true") && four(&log) == "taken taken compiled compiled compiled", "{said}{log}");
    }
    fs::remove_dir_all(&store).unwrap();
    fs::rename(&aside, &store).unwrap();
    p.write("second/own/text.txt", "another");
    p.clean("second");
    let (said, log) = p.build("second", &[], &[]);
    assert!(said.contains("another") && four(&log) == "taken compiled taken taken taken", "{said}{log}");
    p.write("second/own/src/lib.rs", "pub fn place() -> String { \"moved\".to_owned() }\npub fn trace() -> String { std::backtrace::Backtrace::force_capture().to_string() }");
    p.clean("second");
    assert!(p.build("second", &[], &[]).0.contains("moved"));
}

/// A crate looks for the top of the repository and for a folder with logs when it runs. Both are another thing in every checkout and after
/// every commit, and no macro reads them.
#[test]
#[cfg_attr(not(windows), ignore = "not switched on there yet")]
fn folders_that_change_all_the_time() {
    let p = Place::new("logs");
    let looks = |word: &str| format!("pub fn say() -> String {{ let is = |f: &str| std::path::Path::new(f).is_dir(); format!(\"{word} {{}} {{}}\", words::word!(), is(\".git\") || is(\"../logs\")) }}\n");
    let commit = |app: &str, text: &str| { p.write(&format!("{app}/.git/index"), text); p.write(&format!("{app}/logs/x.txt"), text); };
    for app in ["first", "second"] {
        p.write(&format!("{app}/Cargo.toml"), "[package]\nname = \"app\"\nversion = \"1.0.0\"\nedition = \"2024\"\n[dependencies]\nlooks = { path = \"looks\" }\n[workspace]\n");
        p.write(&format!("{app}/src/main.rs"), "fn main() { println!(\"{}\", looks::say()); }");
        p.write(&format!("{app}/words/Cargo.toml"), "[package]\nname = \"words\"\nversion = \"1.0.0\"\nedition = \"2024\"\n[lib]\nproc-macro = true\n");
        p.write(&format!("{app}/words/src/lib.rs"), "extern crate proc_macro;\n#[proc_macro] pub fn word(_: proc_macro::TokenStream) -> proc_macro::TokenStream { \"3\".parse().unwrap() }\n");
        p.write(&format!("{app}/looks/Cargo.toml"), "[package]\nname = \"looks\"\nversion = \"1.0.0\"\nedition = \"2024\"\n[dependencies]\nwords = { path = \"../words\" }\n");
        p.write(&format!("{app}/looks/src/lib.rs"), &looks("one"));
        commit(app, app);
    }
    p.build("first", &[INCREMENTAL], &[]);
    let (_, log) = p.build("second", &[INCREMENTAL], &[]);
    assert!(log.contains("looks lib: taken"), "{log}");
    // To another branch and back.
    let edits = p.root.join("edits");
    for (word, compiled) in [("two", true), ("one", false)] {
        commit("first", word);
        p.write("first/looks/src/lib.rs", &looks(word));
        let _ = fs::remove_file(&edits);
        let (said, _) = p.build("first", &[INCREMENTAL, ("RAVUST_LOG", edits.to_str().unwrap())], &[]);
        let log = fs::read_to_string(&edits).unwrap();
        assert!(said.starts_with(word) && log.contains("looks Lib: compiled") == compiled, "{word}: {said}{log}");
    }
}

/// Checkouts in folders such as `new\\run`: cargo reads values of variables with `\\n` and `\\r` as line ends. A value that comes out wrong
/// would make cargo stop, or build again for ever; `build` looks at both. One folder has a space in its name.
#[test]
#[cfg_attr(not(windows), ignore = "not switched on there yet")]
fn folders_that_look_like_escapes() {
    let p = Place::new("letters");
    let places = ["new/run", "red/0 new", "next/nn"];
    for app in places {
        p.write(&format!("{app}/Cargo.toml"), "[package]\nname = \"app\"\nversion = \"1.0.0\"\nedition = \"2024\"\n[dependencies]\nreads = { path = \"reads\" }\nnames = { path = \"names\" }\n[workspace]\n");
        p.write(&format!("{app}/src/main.rs"), "fn main() { println!(\"{} {}\", reads::text(), std::path::Path::new(names::FOLDER).join(\"src/lib.rs\").is_file()); }");
        p.write(&format!("{app}/reads/Cargo.toml"), "[package]\nname = \"reads\"\nversion = \"1.0.0\"\nedition = \"2024\"\n");
        p.write(&format!("{app}/reads/src/lib.rs"), "pub fn text() -> &'static str { include_str!(concat!(env!(\"CARGO_MANIFEST_DIR\"), \"/note.txt\")) }");
        p.write(&format!("{app}/reads/note.txt"), "note");
        p.write(&format!("{app}/names/Cargo.toml"), "[package]\nname = \"names\"\nversion = \"1.0.0\"\nedition = \"2024\"\n");
        p.write(&format!("{app}/names/src/lib.rs"), "pub const FOLDER: &str = env!(\"CARGO_MANIFEST_DIR\");");
    }
    for (i, app) in places.into_iter().enumerate() {
        let (said, log) = p.build(app, &[INCREMENTAL], &[]);
        assert_eq!(said.trim(), "note true", "{app}");
        assert_eq!((log.contains("reads lib: taken"), log.contains("names lib: compiled")), (i > 0, true), "{app}\n{log}");
        // The values cargo reads are the ones of this folder.
        let folder = p.root.join(app).join("reads").to_string_lossy().replace('/', "\\");
        let files: Vec<String> = made(&p.root.join(app).join("target/debug")).into_iter().filter(|f| f.extension().is_some_and(|e| e == "d") && f.file_name().is_some_and(|n| n.to_string_lossy().starts_with("reads"))).map(|f| fs::read_to_string(f).unwrap()).collect();
        assert!(!cfg!(windows) || files.len() == 1 && files[0].lines().any(|l| l == format!("# env-dep:CARGO_MANIFEST_DIR={}", folder.replace('\\', "\\\\"))), "{folder}\n{files:?}");
        // A changed note is seen, so the file's name in the list is right too.
        if i > 0 {
            p.write(&format!("{app}/reads/note.txt"), "another note");
            assert_eq!(p.build(app, &[INCREMENTAL], &[]).0.trim(), "another note true", "{app}");
        }
    }
}

/// An edit inside a function in one checkout, then the same version in another: both the edited crate and the ones above it are there.
#[test]
#[cfg_attr(not(windows), ignore = "not switched on there yet")]
fn an_edit_reaches_the_next_checkout() {
    let p = Place::new("edit");
    for app in ["first", "second"] {
        p.write(&format!("{app}/Cargo.toml"), "[package]\nname = \"app\"\nversion = \"1.0.0\"\nedition = \"2024\"\n[dependencies]\nabove = { path = \"above\" }\n[workspace]\n");
        p.write(&format!("{app}/src/main.rs"), "fn main() { println!(\"{}\", above::text()); }");
        p.write(&format!("{app}/above/Cargo.toml"), "[package]\nname = \"above\"\nversion = \"1.0.0\"\nedition = \"2024\"\n[dependencies]\nbelow = { path = \"../below\" }\n");
        p.write(&format!("{app}/above/src/lib.rs"), "pub fn text() -> String { format!(\"above {}\", below::text()) }");
        p.write(&format!("{app}/below/Cargo.toml"), "[package]\nname = \"below\"\nversion = \"1.0.0\"\nedition = \"2024\"\n");
        p.write(&format!("{app}/below/src/lib.rs"), "pub fn text() -> String { \"one\".to_owned() }");
    }
    p.build("first", &[INCREMENTAL], &[]);
    for app in ["first", "second"] { p.write(&format!("{app}/below/src/lib.rs"), "pub fn text() -> String { \"two\".to_owned() }"); }
    let entries = || fs::read_dir(p.root.join("store/entry")).unwrap().count();
    let before = entries();
    assert!(p.build("first", &[INCREMENTAL], &[]).0.contains("above two"));
    // Nobody has asked for it yet, so it takes no room.
    assert_eq!(entries(), before);
    let (said, log) = p.build("second", &[INCREMENTAL], &[]);
    assert!(log.matches("below lib: fetched from").count() == 1 && entries() == before + 1, "{log}");
    assert!(said.contains("above two") && taken(&log) == 2, "{said}{log}");
    // A third checkout with a version nobody has compiled: only that crate is compiled, because the one above cannot see the difference.
    fn copy(from: &Path, to: &Path) { for e in fs::read_dir(from).unwrap().map(|e| e.unwrap()) { let there = to.join(e.file_name()); if e.file_name() == "target" || e.file_name() == "plain" { continue; } if e.path().is_dir() { fs::create_dir_all(&there).unwrap(); copy(&e.path(), &there); } else { fs::copy(e.path(), there).unwrap(); } } }
    fs::create_dir_all(p.root.join("third")).unwrap();
    copy(&p.root.join("second"), &p.root.join("third"));
    p.write("third/below/src/lib.rs", "pub fn text() -> String { \"three\".to_owned() }");
    let (said, log) = p.build("third", &[INCREMENTAL], &[]);
    assert!(said.contains("above three"), "{said}{log}");
    if compiler::keeps() { assert!(log.contains("above lib: taken") && log.contains("below lib: compared with another version") && !log.contains("compiled"), "{said}{log}"); }
    else { assert!(log.contains("above lib: compiled"), "{said}{log}"); }
    // The same with a change that can be seen above.
    p.clean("third");
    p.write("third/below/src/lib.rs", "pub fn text() -> &'static str { \"four\" }");
    let (said, log) = p.build("third", &[INCREMENTAL], &[]);
    assert!(said.contains("above four") && log.contains("above lib: compiled"), "{said}{log}");
}

/// Before version 1.100 cargo starts a build script by a second name, `build-script-build`, and all crates share one folder.
#[test]
#[cfg_attr(not(windows), ignore = "not switched on there yet")]
fn a_script_under_its_second_name() {
    let p = Place::new("name");
    p.build("first", &[], &[]);
    let stub = walk(&p.root.join("first/target")).into_iter().find(|f| f.file_name().unwrap().to_str().unwrap().starts_with("build_script_build") && f.extension().is_some_and(|e| e == std::env::consts::EXE_EXTENSION) && !f.to_str().unwrap().contains(".real")).unwrap();
    let other = stub.with_file_name(format!("build-script-build{}", std::env::consts::EXE_SUFFIX));
    let _ = fs::remove_file(&other);
    fs::hard_link(&stub, &other).unwrap();
    let out = p.root.join("out");
    fs::create_dir_all(&out).unwrap();
    let ran = Command::new(&other).current_dir(p.root.join("packages/dep")).env("OUT_DIR", &out).env("RAVUST_COLD_DIR", p.root.join("store")).env("RAVUST_COLD_PACKAGES", p.root.join("packages")).output().unwrap();
    assert!(ran.status.success() && String::from_utf8_lossy(&ran.stdout).contains("rerun-if-env-changed=WATCHED") && out.join("made.rs").is_file(), "{ran:?}");
    // Without the script behind it, cargo must hear of it.
    for f in walk(stub.parent().unwrap()) { if f.to_str().unwrap().contains(".real") { fs::remove_file(f).unwrap(); } }
    assert!(!Command::new(&other).env("OUT_DIR", &out).output().unwrap().status.success());
}

/// The same with an older cargo, when one is installed.
#[test]
#[cfg_attr(not(windows), ignore = "not switched on there yet")]
fn an_older_cargo() {
    let list = Command::new("rustup").args(["toolchain", "list"]).output().map(|o| String::from_utf8_lossy(&o.stdout).into_owned()).unwrap_or_default();
    let Some(old) = list.lines().filter_map(|l| l.split(' ').next()).find(|t| t.starts_with("1.9")) else { eprintln!("no older toolchain, not tested"); return };
    let p = Place::new("older");
    let env = [("TOOLCHAIN", old)];
    p.build("first", &env, &[]);
    let (_, log) = p.build("second", &env, &[]);
    assert!(log.contains("dep lib: taken") && log.contains("script: taken"), "{log}");
    // Another library that came first into the folder all crates share is nothing the macro or the build script is made of.
    p.write("packages/other/Cargo.toml", "[package]\nname = \"other\"\nversion = \"1.0.0\"\nedition = \"2024\"\n[workspace]\n");
    p.write("packages/other/src/lib.rs", "pub fn nothing() {}");
    let manifest = fs::read_to_string(p.root.join("second/Cargo.toml")).unwrap().replace("[workspace]", "other = { path = \"../packages/other\" }\n[workspace]");
    p.write("second/Cargo.toml", &manifest);
    p.clean("second");
    let target = p.root.join("second/target");
    let first = Command::new("rustup").args(["run", old, "cargo", "build", "-p", "other"]).current_dir(p.root.join("second")).env("CARGO_TARGET_DIR", &target).env("CARGO_INCREMENTAL", "0").env("RUSTC_WRAPPER", env!("CARGO_BIN_EXE_ravust")).env("RAVUST_COLD_DIR", p.root.join("store")).env("RAVUST_COLD_PACKAGES", p.root.join("packages")).output().unwrap();
    assert!(first.status.success(), "{first:?}");
    let (_, log) = p.build("second", &env, &[]);
    assert!(taken(&log) == 4 && !log.contains("compiled"), "{log}");
}

/// The objects of a program are kept too, and the next checkout only links. Not when the program names its folder.
#[test]
#[cfg_attr(not(windows), ignore = "not switched on there yet")]
fn a_program_in_the_next_checkout() {
    let p = Place::new("program");
    let source = "mod more;\nfn main() { let words: Vec<String> = [\"b\", \"a\"].iter().map(|w| w.to_string()).collect(); println!(\"{} {} {} {words:?}\", own::all(), file!(), more::line()); }";
    for app in ["first", "second"] {
        p.write(&format!("{app}/Cargo.toml"), "[package]\nname = \"app\"\nversion = \"1.0.0\"\nedition = \"2024\"\n[dependencies]\nown = { path = \"own\" }\n[workspace]\n");
        p.write(&format!("{app}/own/Cargo.toml"), "[package]\nname = \"own\"\nversion = \"1.0.0\"\nedition = \"2024\"\n");
        p.write(&format!("{app}/own/src/lib.rs"), "pub fn all() -> String { format!(\"{} {}\", file!(), line!()) }");
        p.write(&format!("{app}/src/main.rs"), source);
        p.write(&format!("{app}/src/more.rs"), "pub fn line() -> u32 { line!() }");
    }
    let (_, log) = p.build("first", &[INCREMENTAL], &[]);
    fs::write(p.root.join("log1"), &log).unwrap(); assert!(log.contains("app program: objects kept"), "{log}");
    let (_, log) = p.build("second", &[INCREMENTAL], &[]);
    assert!(log.contains("app program: linked from kept objects"), "{log}");
    // The program names nothing of the first checkout, and the debugger opens the files of this one. (Names of objects stay. Nobody opens
    // those: rustc deletes them after every link.)
    let has = |file: &str, text: String| { let data = fs::read(p.root.join("second/target/debug").join(file)).unwrap().to_ascii_lowercase(); [text.to_lowercase(), text.to_lowercase().replace('\\', "/")].iter().any(|t| data.windows(t.len()).any(|w| w == t.as_bytes())) };
    let folder = |app: &str| p.root.join(app).to_str().unwrap().replace('/', "\\");
    assert!(!has("app.exe", folder("first")) && has("app.pdb", folder("second") + "\\src\\main.rs"));
    for f in ["\\src\\main.rs", "\\src\\more.rs", "\\own\\src\\lib.rs"] { assert!(!has("app.pdb", folder("first") + f), "{f}"); }
    // From there an edit goes on as always.
    p.write("second/src/more.rs", "pub fn line() -> u32 { 100 + line!() }");
    let (said, log) = p.build("second", &[INCREMENTAL], &[]);
    assert!(said.contains("101") && !log.contains("app program: linked"), "{said}{log}");
    // Another source, and a library below with another interface, are other programs.
    p.clean("second");
    let (said, log) = p.build("second", &[INCREMENTAL], &[]);
    assert!(said.contains("101") && !log.contains("app program: linked"), "{said}{log}");
    for app in ["first", "second"] { p.clean(app); p.write(&format!("{app}/src/main.rs"), "mod more;\nfn main() { println!(\"{} {}\", env!(\"CARGO_MANIFEST_DIR\").len(), more::line() + own::all().len() as u32); }"); }
    p.build("first", &[INCREMENTAL], &[]);
    let (_, log) = p.build("second", &[INCREMENTAL], &[]);
    assert!(!log.contains("app program: linked"), "{log}");
}

/// A package that is a DLL too comes without a metadata file, and its library names the output folder. The program above it is kept all the same, but
/// not when the package shows it something else.
#[test]
#[cfg_attr(not(windows), ignore = "not switched on there yet")]
fn a_program_above_a_package_that_is_a_dll_too() {
    let p = Place::new("dll-too");
    p.write("packages/both/Cargo.toml", "[package]\nname = \"both\"\nversion = \"1.0.0\"\nedition = \"2024\"\n[lib]\ncrate-type = [\"cdylib\", \"rlib\"]\n[workspace]\n");
    p.write("packages/both/src/lib.rs", "pub const N: u32 = 7;\npub fn all() -> String { format!(\"both {}\", inner()) }\nfn inner() -> u32 { 1 }");
    for app in ["first", "second"] {
        p.write(&format!("{app}/Cargo.toml"), "[package]\nname = \"app\"\nversion = \"1.0.0\"\nedition = \"2024\"\n[dependencies]\nboth = { path = \"../packages/both\" }\n[workspace]\n");
        p.write(&format!("{app}/src/main.rs"), "fn main() { println!(\"{} {}\", both::all(), both::N); }");
    }
    let (_, log) = p.build("first", &[INCREMENTAL], &[]);
    assert!(log.contains("app program: objects kept"), "{log}");
    let (said, log) = p.build("second", &[INCREMENTAL], &[]);
    assert!(said.contains("both 1 7") && log.contains("app program: linked from kept objects"), "{said}{log}");
    // The number stands in the objects of the program.
    p.clean("second");
    p.write("packages/both/src/lib.rs", "pub const N: u32 = 8;\npub fn all() -> String { format!(\"both {}\", inner()) }\nfn inner() -> u32 { 2 }");
    let (said, log) = p.build("second", &[INCREMENTAL], &[]);
    assert!(said.contains("both 2 8") && !log.contains("app program: linked"), "{said}{log}");
    // Only the inside of a function: the program takes the function from the library of now.
    p.clean("second");
    p.write("packages/both/src/lib.rs", "pub const N: u32 = 8;\npub fn all() -> String { format!(\"both {}\", inner()) }\nfn inner() -> u32 { 3 }");
    let (said, log) = p.build("second", &[INCREMENTAL], &[]);
    assert!(said.contains("both 3 8"), "{said}{log}");
}

/// Metadata says which objects of a program fit, never which machine code goes into it. Here the package takes in a library of another
/// language: with another content of it the metadata stays, and the program in the next checkout has to run what lies there now.
#[test]
#[cfg_attr(not(windows), ignore = "not switched on there yet")]
fn a_program_runs_the_code_of_now_below_the_same_metadata() {
    let p = Place::new("dll-too-native");
    p.write("packages/both/Cargo.toml", "[package]\nname = \"both\"\nversion = \"1.0.0\"\nedition = \"2024\"\n[lib]\ncrate-type = [\"cdylib\", \"rlib\"]\n[workspace]\n");
    p.write("packages/both/build.rs", "fn main() { let out = std::env::var(\"OUT_DIR\").unwrap(); println!(\"cargo::rerun-if-changed=inner.rs\\ncargo::rustc-link-search=native={out}\\ncargo::rustc-link-lib=static=inner\");\nassert!(std::process::Command::new(std::env::var(\"RUSTC\").unwrap()).args([\"--crate-type=staticlib\", \"--crate-name=inner\", \"--edition=2024\", \"inner.rs\", \"-o\"]).arg(format!(\"{out}/inner.lib\")).status().unwrap().success()); }");
    p.write("packages/both/src/lib.rs", "unsafe extern \"C\" { fn inner_number() -> u32; }\npub fn all() -> u32 { unsafe { inner_number() } }");
    let inner = |n: u32| p.write("packages/both/inner.rs", &format!("#[unsafe(no_mangle)] pub extern \"C\" fn inner_number() -> u32 {{ {n} }}"));
    inner(1);
    for app in ["first", "second"] {
        p.write(&format!("{app}/Cargo.toml"), "[package]\nname = \"app\"\nversion = \"1.0.0\"\nedition = \"2024\"\n[dependencies]\nboth = { path = \"../packages/both\" }\n[workspace]\n");
        p.write(&format!("{app}/src/main.rs"), "fn main() { println!(\"number {}\", both::all()); }");
    }
    let (said, log) = p.build("first", &[INCREMENTAL], &[]);
    assert!(said.contains("number 1") && log.contains("app program: objects kept"), "{said}{log}");
    inner(2);
    let (said, log) = p.build("second", &[INCREMENTAL], &[]);
    assert!(said.contains("number 2"), "{said}{log}");
    // And back, where a whole program of before may lie.
    inner(1);
    p.clean("second");
    let (said, log) = p.build("second", &[INCREMENTAL], &[]);
    assert!(said.contains("number 1"), "{said}{log}");
}

/// The same for test programs, and for a file that a build script hands to the linker.
#[test]
#[cfg_attr(not(windows), ignore = "not switched on there yet")]
fn tests_and_link_arguments_in_the_next_checkout() {
    let p = Place::new("tests");
    for app in ["first", "a-longer-second"] {
        p.write(&format!("{app}/Cargo.toml"), "[package]\nname = \"app\"\nversion = \"1.0.0\"\nedition = \"2024\"\n[dependencies]\nown = { path = \"own\" }\n[workspace]\n");
        p.write(&format!("{app}/build.rs"), "fn main() { let d = std::env::var(\"CARGO_MANIFEST_DIR\").unwrap(); println!(\"cargo::rerun-if-changed=app.manifest\\ncargo::rustc-link-arg-bins=/MANIFEST:EMBED\\ncargo::rustc-link-arg-bins=/MANIFESTINPUT:{d}\\\\app.manifest\"); }");
        p.write(&format!("{app}/app.manifest"), "<assembly xmlns=\"urn:schemas-microsoft-com:asm.v1\" manifestVersion=\"1.0\"></assembly>");
        p.write(&format!("{app}/own/Cargo.toml"), "[package]\nname = \"own\"\nversion = \"1.0.0\"\nedition = \"2024\"\n");
        p.write(&format!("{app}/own/src/lib.rs"), "pub fn all() -> String { file!().to_owned() }");
        p.write(&format!("{app}/src/main.rs"), "fn main() { println!(\"{}\", own::all()); }\n#[test] fn right() { assert_eq!(own::all().len(), own::all().len()); }");
    }
    let (_, log) = p.build("first", &[INCREMENTAL], &["--tests", "--bins"]);
    assert_eq!(log.matches("app program: objects kept").count(), 2, "{log}");
    let (_, log) = p.build("a-longer-second", &[INCREMENTAL], &["--tests", "--bins"]);
    assert_eq!(log.matches("app program: linked from kept objects").count(), 2, "{log}");
    let test = walk(&p.root.join("a-longer-second/target/debug")).into_iter().find(|f| f.extension().is_some_and(|e| e == "exe") && f.file_name().unwrap().to_str().unwrap().starts_with("app-")).unwrap();
    let said = Command::new(test).output().unwrap();
    assert!(said.status.success() && String::from_utf8_lossy(&said.stdout).contains("1 passed"));
    // Another manifest is another program.
    p.clean("a-longer-second");
    p.write("a-longer-second/app.manifest", "<assembly xmlns=\"urn:schemas-microsoft-com:asm.v1\" manifestVersion=\"1.0\"> </assembly>");
    let (_, log) = p.build("a-longer-second", &[INCREMENTAL], &["--bins"]);
    assert!(!log.contains("app program: linked"), "{log}");
}

/// What the rebuild side has to know about a library comes with it. It is the same as if the library had been read here.
#[test]
#[cfg_attr(not(windows), ignore = "not switched on there yet")]
fn symbols_come_with_the_library() {
    let p = Place::new("symbols");
    for app in ["first", "a-longer-second"] {
        p.write(&format!("{app}/Cargo.toml"), "[package]\nname = \"app\"\nversion = \"1.0.0\"\nedition = \"2024\"\n[dependencies]\nabove = { path = \"above\" }\n[workspace]\n");
        p.write(&format!("{app}/src/main.rs"), "fn main() { println!(\"{}\", above::text()); }");
        p.write(&format!("{app}/above/Cargo.toml"), "[package]\nname = \"above\"\nversion = \"1.0.0\"\nedition = \"2024\"\n[dependencies]\nbelow = { path = \"../below\" }\n");
        p.write(&format!("{app}/above/src/lib.rs"), "pub fn text() -> String { below::twice(1u8) + &below::twice(\"a\") }");
        p.write(&format!("{app}/below/Cargo.toml"), "[package]\nname = \"below\"\nversion = \"1.0.0\"\nedition = \"2024\"\n");
        p.write(&format!("{app}/below/src/lib.rs"), "pub fn twice<T: std::fmt::Debug>(x: T) -> String {\n    assert!(line!() > 1);\n    format!(\"{x:?}{x:?}\") }");
    }
    let told = |app: &str, name: &str| {
        let dir = fs::read_dir(p.root.join(app).join("target/debug/.ravust")).unwrap().map(|e| e.unwrap().path()).find(|d| d.file_name().unwrap().to_str().unwrap().starts_with(name)).unwrap();
        let state: serde_json::Value = serde_json::from_slice(&fs::read(dir.join("state.json")).unwrap()).unwrap();
        (fs::read(dir.join("defined")).unwrap(), fs::read(dir.join("wanted")).unwrap(), state["sources"].to_string())
    };
    p.build("first", &[INCREMENTAL], &[]);
    let (_, log) = p.build("a-longer-second", &[INCREMENTAL], &[]);
    assert!(log.contains("above lib: taken"), "{log}");
    let (above, below) = (told("a-longer-second", "above"), told("a-longer-second", "below"));
    assert!(above.2.contains("below/src/lib.rs") && !above.2.contains("/first/"), "{}", above.2);
    assert!(!walk(&p.root.join("a-longer-second/target")).iter().any(|f| f.to_str().unwrap().ends_with(".symbols")));
    // The same folder without the notes: everything is read.
    for f in walk(&p.root.join("store/entry")) { if f.file_name().unwrap() == "symbols" { fs::remove_file(f).unwrap(); } }
    p.clean("a-longer-second");
    p.build("a-longer-second", &[INCREMENTAL], &[]);
    assert!(above == told("a-longer-second", "above") && below == told("a-longer-second", "below"));
}

/// Also without incremental compilation, as on a build server and in release builds. With link time optimisation the libraries are compiled
/// again inside the program, so there it is always compiled.
#[test]
#[cfg_attr(not(windows), ignore = "not switched on there yet")]
fn a_release_program_in_the_next_checkout() {
    let p = Place::new("release");
    let name = |app: &str| { let m = fs::read_to_string(p.root.join(app).join("Cargo.toml")).unwrap(); p.write(&format!("{app}/Cargo.toml"), &(m + "[profile.whole]\ninherits = \"release\"\nlto = true\n")); };
    for app in ["first", "second"] { name(app); }
    let folder = |app: &str, profile: &str| p.root.join(app).join("target").join(profile).join("app.exe");
    let make = |app: &str, profile: &str| {
        let log = p.root.join("log");
        let _ = fs::remove_file(&log);
        let out = Command::new("cargo").args(["build", "--profile", profile]).current_dir(p.root.join(app)).env("CARGO_TARGET_DIR", p.root.join(app).join("target")).env("RUSTC_WRAPPER", env!("CARGO_BIN_EXE_ravust"))
            .env("RAVUST_COLD_DIR", p.root.join("store")).env("RAVUST_COLD_LOG", &log).env("RAVUST_COLD_PACKAGES", p.root.join("packages")).output().unwrap();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        (Command::new(folder(app, profile)).output().unwrap().stdout, fs::read_to_string(&log).unwrap())
    };
    let (one, log) = make("first", "release");
    assert!(log.contains("app program: objects kept"), "{log}");
    let (two, log) = make("second", "release");
    assert!(log.contains("app program: linked from kept objects") && one == two && !one.is_empty(), "{log}");
    make("first", "whole");
    let (two, log) = make("second", "whole");
    assert!(!log.contains("linked from kept objects") && one == two, "{log}");
    // Nothing of the links stays behind.
    assert!(!fs::read_dir(p.root.join("store/make")).unwrap().any(|e| e.unwrap().path().is_dir()));
}

/// What an edit made lies in the first checkout only. When it was compiled again there, or is gone, the second one compiles.
#[test]
fn an_edit_that_is_no_longer_there() {
    let p = Place::new("later");
    for app in ["first", "second"] {
        p.write(&format!("{app}/Cargo.toml"), "[package]\nname = \"app\"\nversion = \"1.0.0\"\nedition = \"2024\"\n[dependencies]\nbelow = { path = \"below\" }\n[workspace]\n");
        p.write(&format!("{app}/src/main.rs"), "fn main() { println!(\"{:?}\", below::text()); }");
        p.write(&format!("{app}/below/Cargo.toml"), "[package]\nname = \"below\"\nversion = \"1.0.0\"\nedition = \"2024\"\n");
        p.write(&format!("{app}/below/src/lib.rs"), "pub fn text() -> String { \"one\".to_owned() }");
    }
    let say = |app: &str, text: &str| p.write(&format!("{app}/below/src/lib.rs"), text);
    p.build("first", &[INCREMENTAL], &[]);
    say("first", "pub fn text() -> &'static str { \"two\" }");
    p.build("first", &[INCREMENTAL], &[]);
    say("first", "pub fn text() -> (u8, &'static str) { (3, \"three\") }");
    p.build("first", &[INCREMENTAL], &[]);
    say("second", "pub fn text() -> &'static str { \"two\" }");
    let (said, log) = p.build("second", &[INCREMENTAL], &[]);
    assert!(said.contains("two") && !log.contains("fetched"), "{said}{log}");
    // Written over in place, as no compiler does it.
    let library = library(&p.root.join("first/target/debug"), "below");
    let mut data = fs::read(&library).unwrap();
    data.push(0);
    fs::write(&library, data).unwrap();
    p.clean("second");
    say("second", "pub fn text() -> (u8, &'static str) { (3, \"three\") }");
    let (said, log) = p.build("second", &[INCREMENTAL], &[]);
    assert!(said.contains("three") && !log.contains("fetched"), "{said}{log}");
}

#[test]
#[cfg_attr(not(windows), ignore = "not switched on there yet")]
fn the_doctor_measures_and_writes_one_setting() {
    let p = Place::new("doctor");
    p.build("first", &[], &[]);
    let ask = |args: &[&str]| {
        let out = Command::new(env!("CARGO_BIN_EXE_ravust")).arg("doctor").args(args).current_dir(p.root.join("first")).env("CARGO_TARGET_DIR", p.root.join("first").join("target")).env("CARGO_INCREMENTAL", "0")
            .env("RUSTC_WRAPPER", env!("CARGO_BIN_EXE_ravust")).env("RAVUST_COLD_DIR", p.root.join("store")).env("RAVUST_COLD_PACKAGES", p.root.join("packages")).output().unwrap();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        String::from_utf8(out.stdout).unwrap()
    };
    let said = ask(&[]);
    assert!(said.contains("compiling 1 again: dep") && said.matches(" less: ").count() == 2, "{said}");
    p.write("first/Cargo.toml", &fs::read_to_string(p.root.join("first/Cargo.toml")).unwrap().replace('\n', "\r\n"));
    ask(&["--apply", "none"]);
    let text = fs::read_to_string(p.root.join("first/Cargo.toml")).unwrap();
    assert!(text.ends_with("[profile.dev.package.\"*\"]\r\ndebug = \"none\"\r\n") && !text.replace("\r\n", "").contains('\n'), "{text}");
    assert!(ask(&[]).contains("already off"));
}

#[test]
#[cfg_attr(not(windows), ignore = "not switched on there yet")]
fn a_check_compiles_and_compares() {
    let p = Place::new("check");
    p.build("first", &[], &[]);
    let (_, log) = p.build("second", &[("RAVUST_COLD_VERIFY", "1")], &[]);
    assert_eq!((log.matches("verified, the same").count(), log.matches("DIFFERENT").count()), (3, 0), "{log}");
}

/// With incremental compilation rustc draws a name for every run, which is no difference. A changed byte of code is one.
#[test]
#[cfg_attr(not(windows), ignore = "not switched on there yet")]
fn a_check_of_own_crates_leaves_out_the_name_of_the_run() {
    let p = Place::new("run");
    for app in ["first", "second"] {
        let manifest = fs::read_to_string(p.root.join(app).join("Cargo.toml")).unwrap().replace("[workspace]", "own = { path = \"own\" }\n[workspace]");
        p.write(&format!("{app}/Cargo.toml"), &manifest);
        p.write(&format!("{app}/src/main.rs"), "fn main() { println!(\"{}{}\", dep::all(), own::place()); }");
        p.write(&format!("{app}/own/Cargo.toml"), "[package]\nname = \"own\"\nversion = \"1.0.0\"\nedition = \"2024\"\n");
        p.write(&format!("{app}/own/src/lib.rs"), "pub fn place() -> String { format!(\"{} {}\", file!(), line!()) }");
    }
    let own = [INCREMENTAL];
    p.build("first", &own, &[]);
    let check = [own[0], ("RAVUST_COLD_VERIFY", "1")];
    let (_, log) = p.build("second", &check, &[]);
    assert!(log.contains("own lib: verified, the same") && !log.contains("DIFFERENT"), "{log}");
    let kept = fs::read_dir(p.root.join("store/entry")).unwrap().filter_map(|e| fs::read_dir(e.unwrap().path()).unwrap().find_map(|f| { let f = f.unwrap().path(); f.file_name()?.to_str()?.starts_with("libown").then_some(f).filter(|f| f.extension().is_some_and(|x| x == "rlib")) })).next().unwrap();
    let mut library = fs::read(&kept).unwrap();
    let at = library.windows(5).rposition(|w| w == b".text").unwrap();
    library[at + 1] = b'T';
    fs::write(&kept, library).unwrap();
    p.clean("second");
    let (_, log) = p.build("second", &check, &[]);
    assert!(log.contains("own lib: verified, DIFFERENT"), "{log}");
}

#[test]
#[cfg_attr(not(windows), ignore = "not switched on there yet")]
fn whatever_enters_a_crate_counts() {
    let p = Place::new("counts");
    p.build("first", &[], &[]);
    let differs = |what: &str, env: &[(&str, &str)], args: &[&str]| {
        p.clean("second");
        let (said, log) = p.build("second", env, args);
        assert!(log.lines().any(|l| l.starts_with("dep lib: compiled")), "{what}: {log}");
        said
    };
    assert!(differs("a variable the source names", &[("ASKED", "yes")], &[]).contains("asked yes"));
    assert!(differs("a feature", &[], &["--features", "more"]).contains("feature true"));
    differs("a compiler flag", &[("RUSTFLAGS", "-Coverflow-checks=off")], &[]);
    differs("a setting of the profile", &[("CARGO_PROFILE_DEV_OPT_LEVEL", "1")], &[]);
    assert!(differs("a variable of the build script", &[("FLAVOUR", "sweet")], &[]).contains("made sweet"));
    p.write("packages/dep/src/text.txt", "two");
    assert!(differs("an included file", &[], &[]).contains("text two"));
    p.write("packages/dep/src/lib.rs", &LIB.replace("made {MADE}", "MADE {MADE}"));
    assert!(differs("the source", &[], &[]).contains("MADE plain"));
    p.write("packages/derive/src/lib.rs", &DERIVE.replace("{ 1 }", "{ 2 }"));
    assert!(differs("a macro", &[], &[]).contains("number 2"));
    // Back again: all of the first results are still there.
    p.write("packages/dep/src/text.txt", "one");
    p.write("packages/dep/src/lib.rs", LIB);
    p.write("packages/derive/src/lib.rs", DERIVE);
    p.clean("second");
    let (_, log) = p.build("second", &[], &[]);
    assert_eq!(taken(&log), 4, "{log}");
}

#[test]
#[cfg_attr(not(windows), ignore = "not switched on there yet")]
fn a_file_that_a_build_script_watches() {
    let p = Place::new("watched");
    let file = p.root.join("outside.txt");
    p.write("outside.txt", "a");
    let env = [("WATCHED", file.to_str().unwrap())];
    p.build("first", &env, &[]);
    assert_eq!(taken(&p.build("second", &env, &[]).1), 4);
    p.write("outside.txt", "b, longer");
    p.clean("second");
    let (said, log) = p.build("second", &env, &[]);
    assert!(said.contains("plain b, longer") && log.contains("script: run"), "{said}{log}");
}

#[test]
#[cfg_attr(not(windows), ignore = "not switched on there yet")]
fn a_build_script_that_writes_elsewhere_is_not_shared() {
    let p = Place::new("climbs");
    let env = [("CLIMBS", "1")];
    for app in ["first", "second"] {
        let (_, log) = p.build(app, &env, &[]);
        assert!(log.contains("dep script: "), "{log}");
        assert!(!log.contains("dep script: taken"), "{log}");
        // Beside the script's output folder: `build/dep/<hash>/out`, with older cargos `build/dep-<hash>/out`.
        let found = walk(&p.root.join(app).join("target/debug/build")).into_iter().any(|f| f.ends_with("beside.txt") && f.with_file_name("out").is_dir());
        assert!(found, "the file is where the script put it");
    }
}

#[test]
#[cfg_attr(not(windows), ignore = "not switched on there yet")]
fn a_damaged_store_does_no_harm() {
    let p = Place::new("damaged");
    p.build("first", &[], &[]);
    let entries: Vec<PathBuf> = fs::read_dir(p.root.join("store/entry")).unwrap().filter_map(Result::ok).map(|e| e.path()).collect();
    for e in &entries { for f in fs::read_dir(e).unwrap().filter_map(Result::ok).map(|f| f.path()).filter(|f| f.extension().is_some_and(|x| x == "rlib")) { fs::remove_file(f).unwrap(); } }
    p.build("second", &[], &[]);
    fs::remove_dir_all(p.root.join("store/entry")).unwrap();
    p.clean("second");
    p.build("second", &[], &[]);
    p.write("store/index/zz/broken.json", "{");
    p.clean("second");
    assert_eq!(taken(&p.build("second", &[], &[]).1), 4);
}
