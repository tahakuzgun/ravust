//! The size of the store, its limit, and the commands for it.
#![allow(clippy::unwrap_used, clippy::panic, clippy::expect_used)]
#![cfg(windows)]

mod place;
mod pressed;

use std::fs;
use place::Place;
use std::path::Path;
use std::time::Duration;

#[test]
fn compressed_after_the_build_and_still_the_same_file() {
    let Some(top) = pressed::folder("store") else { return };
    let p = Place::below(&top, "compressed");
    assert_eq!(p.build("first", &[]).0, "from the package");
    // Everything cargo said was read to its end here, so the process beside it does not hold cargo's streams.
    p.begun();
    assert!(p.is_working(), "it waits for the end of the build and is no part of it");
    // Nothing in the store is held open while it waits. It reads a list there when it begins and looks for a build now and then, which takes no time. Two seconds are less than it waits (`QUIET` in `cold/pack.rs`).
    let (store, aside) = (p.store(), p.root.join("aside"));
    let begun = std::time::Instant::now();
    let moved = |from: &Path, to: &Path| while let Err(e) = fs::rename(from, to) { assert!(begun.elapsed() < Duration::from_secs(2), "held open: {e}"); std::thread::sleep(Duration::from_millis(10)); };
    moved(&store, &aside);
    moved(&aside, &store);
    let mine = p.libraries("first/target").remove(0);
    let look = |f: &Path| { let m = fs::metadata(f).unwrap(); (m.len(), m.modified().unwrap(), m.created().unwrap(), fs::read(f).unwrap()) };
    let before = look(&mine);
    p.rest();
    let s = p.json(&["status", "--json"]);
    let (bytes, disk) = (s["store"]["bytes"].as_u64().unwrap(), s["store"]["bytes_on_disk"].as_u64().unwrap());
    assert!(bytes > 16 << 20 && disk * 2 < bytes, "{s}");
    assert!(look(&mine) == before, "size, times and content stay");
    assert!(ravust_os::size_on_disk(&mine).unwrap() * 2 < before.0, "one file with two names, so this one is small too");
    // Neither cargo nor the store sees a difference.
    let (said, log) = p.build("first", &[]);
    assert!(said == "from the package" && log.is_empty(), "{log}");
    let (said, log) = p.build("second", &[]);
    assert!(said == "from the package" && log.contains("dep lib: taken"), "{log}");
}

#[test]
fn a_build_beside_the_work_goes_on() {
    let p = Place::new("beside");
    p.build("first", &[("RAVUST_COLD_PACK", "0")]);
    assert!(!p.store().join("packed.json").exists() && !p.store().join("new").exists(), "switched off");
    fs::remove_dir_all(p.root.join("first/target")).unwrap();
    // A build that runs holds this; the work has to wait for it.
    let build = fs::File::options().create(true).write(true).truncate(false).open(p.store().join("busy")).unwrap();
    build.lock_shared().unwrap();
    let mut work = p.command(env!("CARGO_BIN_EXE_ravust"), "first").arg("tidy-store").arg(p.store()).arg("beside").spawn().unwrap();
    std::thread::sleep(Duration::from_secs(5));
    assert!(work.try_wait().unwrap().is_none() && !p.store().join("packed.json").exists());
    let (said, log) = p.build("second", &[]);
    assert!(said == "from the package" && log.contains("dep lib: taken"), "{log}");
    drop(build);
    assert!(work.wait().unwrap().success() && p.store().join("packed.json").exists());
}

#[test]
fn the_limit_holds_after_every_build() {
    let p = Place::new("limit");
    p.build("first", &[("RAVUST_COLD_PACK", "0")]);
    for (name, days) in [("aaa", 9), ("bbb", 5), ("ccc", 7)] { p.entry(name, 40, days, false); }
    assert_eq!(p.ravust(&["limit", "100MB"]).0, 0);
    // It was looked at a moment ago; another build that keeps something new is enough all the same.
    p.write("packages/dep/src/lib.rs", "pub fn text() -> &'static str { \"another\" }\n");
    assert_eq!(p.build("first", &[]).0, "another");
    p.rest();
    let (left, s) = (p.left(), p.json(&["status", "--json"]));
    assert!(!left.contains(&"aaa".to_owned()), "{left:?}");
    assert!(s["store"]["bytes_on_disk"].as_u64().unwrap() <= 100 << 20 && s["store"]["limit_from"] == "setting", "{s}");
}

#[test]
fn a_deletion_that_was_interrupted() {
    let p = Place::new("interrupted");
    p.entry("whole", 1, 1, false);
    p.entry("gone-7-half", 1, 1, false);
    fs::create_dir_all(p.store().join("entry/running/a")).unwrap();
    assert_eq!(p.ravust(&["clean"]).0, 0);
    assert_eq!(p.left(), ["running", "whole"], "the rest of the deletion goes, the folder of a script that runs stays");
    // While a file is open the entry stays as a whole.
    let open = { use std::os::windows::fs::OpenOptionsExt; fs::File::options().read(true).share_mode(1).open(p.store().join("entry/whole/libx.rlib")).unwrap() };
    let c = p.json(&["clean", "--all", "--json"]);
    assert_eq!((c["result"]["deleted"].as_u64(), c["result"]["in_use"].as_u64()), (Some(0), Some(1)), "{c}");
    assert!(p.store().join("entry/whole/contents").is_file());
    drop(open);
    assert_eq!(p.json(&["clean", "--all", "--json"])["result"]["deleted"], 1);
}

#[test]
fn two_at_once_delete_no_more_than_one() {
    let p = Place::new("two");
    for i in 0..10 { p.entry(&format!("e{i}"), 10, 20 - i, false); }
    p.ravust(&["limit", "70MB"]);
    let all: Vec<_> = (0..6).map(|_| p.command(env!("CARGO_BIN_EXE_ravust"), "first").arg("clean").spawn().unwrap()).collect();
    for mut c in all { assert!(c.wait().unwrap().success()); }
    assert_eq!(p.left(), ["e5", "e6", "e7", "e8", "e9"], "a fifth below the limit, the oldest first");
}

#[test]
fn commands() {
    let p = Place::new("commands");
    for (name, days, script) in [("old", 40, false), ("script", 41, true), ("new", 1, false)] { p.entry(name, 2, days, script); }
    // Wrong words change nothing and have an exit code of their own.
    for bad in [&["clean", "--al"][..], &["clean", "--older"], &["clean", "--older", "30"], &["limit", "much"], &["status", "--yaml"], &["cleann"]] { assert_eq!(p.ravust(bad).0, 2, "{bad:?}"); }
    assert_eq!(p.ravust(&["why", "--json"]).0, 1, "nothing was built yet");
    let c = p.json(&["clean", "--older", "30d", "--dry-run", "--json"]);
    assert_eq!((c["dry_run"].as_bool(), c["result"]["deleted"].as_u64(), p.left().len()), (Some(true), Some(1), 3));
    assert_eq!(p.ravust(&["clean", "--older", "30d"]).0, 0);
    assert_eq!(p.left(), ["new", "script"], "a program may read the files of a script when it runs");
    assert_eq!(p.json(&["limit", "--json"])["limit_from"], "default");
    assert_eq!(p.ravust(&["limit", "1.5GB"]).0, 0);
    assert_eq!(p.json(&["limit", "--json"])["limit_bytes"], 3u64 << 29);
    assert_eq!(p.ravust(&["clean", "--all"]).0, 0);
    assert!(p.left().is_empty() && p.json(&["limit", "--json"])["limit_bytes"] == 3u64 << 29, "the setting stays");
    // The store starts again from nothing.
    p.build("first", &[]);
    p.rest();
    p.ravust(&["clean", "--all"]);
    assert_eq!(p.build("first", &[]).0, "from the package");
    fs::remove_dir_all(p.root.join("first/target")).unwrap();
    assert!(p.build("first", &[]).1.contains("dep lib: compiled"));
    let s = p.json(&["status", "--json"]);
    assert!(s["store"]["results"].as_u64().unwrap() > 0 && s["project"]["root"].as_str().is_some(), "{s}");
}

/// Somebody edits a file of a package below a folder of vendored ones, and only its build script reads that file.
#[test]
fn an_edited_file_of_a_vendored_package() {
    let p = Place::new("vendored");
    p.write("packages/dep/src/lib.rs", "pub fn text() -> &'static str { env!(\"DATA\") }\n");
    for (what, names) in [("named", "println!(\"cargo::rerun-if-changed=data.txt\");"), ("not named", ""), ("its folder", "println!(\"cargo::rerun-if-changed=.\");")] {
        p.write("packages/dep/build.rs", &format!("fn main() {{ {names} println!(\"cargo::rustc-env=DATA={{}}\", std::fs::read_to_string(\"data.txt\").unwrap()); }}\n"));
        for n in ["one", "two"] {
            p.write("packages/dep/data.txt", n);
            for app in ["first", "second"] {
                let _ = fs::remove_dir_all(p.root.join(app).join("target"));
                let (said, log) = p.build(app, &[("RAVUST_COLD_PACK", "0")]);
                assert_eq!(said, n, "{what}\n{log}");
                if app == "second" { assert!(log.contains("dep script: taken"), "{what}\n{log}"); }
            }
        }
    }
}

/// A build script writes into its own package, or into the target folder. When both are made anew, the files must be there again.
#[test]
fn scripts_that_write_elsewhere() {
    let p = Place::new("elsewhere");
    let lib = fs::read_to_string(p.root.join("packages/dep/src/lib.rs")).unwrap().lines().next().unwrap().to_owned();
    p.write("packages/dep/src/lib.rs", &format!("{lib}\nmod bindings;\npub fn text() -> &'static str {{ bindings::TEXT }}\n"));
    p.write("packages/dep/build.rs", "fn main() { std::fs::write(\"src/bindings.rs\", \"pub const TEXT: &str = \\\"made\\\";\").unwrap(); println!(\"cargo::rerun-if-changed=build.rs\"); }\n");
    for app in ["first", "second", "first"] {
        let _ = fs::remove_file(p.root.join("packages/dep/src/bindings.rs"));
        let _ = fs::remove_dir_all(p.root.join(app).join("target"));
        let (said, log) = p.build(app, &[("RAVUST_COLD_PACK", "0")]);
        assert!(said == "made" && !log.contains("dep script: taken"), "{log}");
    }
    let p = Place::new("elsewhere-target");
    p.write("packages/dep/build.rs", "fn main() { let t = std::path::PathBuf::from(std::env::var(\"CARGO_TARGET_DIR\").unwrap()); std::fs::write(t.join(\"beside.txt\"), \"made\").unwrap(); }\n");
    for app in ["first", "second", "first"] {
        let _ = fs::remove_dir_all(p.root.join(app).join("target"));
        p.build(app, &[("RAVUST_COLD_PACK", "0")]);
        assert!(p.root.join(app).join("target/beside.txt").is_file(), "{app}");
    }
}

/// The registry of a company holds another version 1.0.0 today: the same names, sizes and times, one letter is another one.
#[test]
fn the_same_version_unpacked_again() {
    let p = Place::new("published-again");
    let home = p.root.join("home");
    let lib = fs::read_to_string(p.root.join("packages/dep/src/lib.rs")).unwrap();
    let unpack = |n: &str| {
        let _ = fs::remove_dir_all(home.join("registry/src"));
        let at = "home/registry/src/index-1/dep-1.0.0";
        p.write(&format!("{at}/Cargo.toml"), "[package]\nname = \"dep\"\nversion = \"1.0.0\"\nedition = \"2024\"\n[workspace]\n");
        p.write(&format!("{at}/data.txt"), n);
        p.write(&format!("{at}/build.rs"), "fn main() { println!(\"cargo::rustc-env=DATA={}\", std::fs::read_to_string(\"data.txt\").unwrap()); println!(\"cargo::rerun-if-changed=build.rs\"); }\n");
        p.write(&format!("{at}/src/lib.rs"), &lib.replace("\"from the package\"", &format!("concat!(\"text {n} \", env!(\"DATA\"))")));
        for f in ["Cargo.toml", "data.txt", "build.rs", "src/lib.rs"] { fs::File::options().write(true).open(p.root.join(at).join(f)).unwrap().set_modified(std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_153_704_088)).unwrap(); }
    };
    for app in ["first", "second"] { p.write(&format!("{app}/Cargo.toml"), "[package]\nname = \"app\"\nversion = \"1.0.0\"\nedition = \"2024\"\n[dependencies]\ndep = { path = \"../home/registry/src/index-1/dep-1.0.0\" }\n[workspace]\n"); }
    let env = [("RAVUST_COLD_PACK", "0"), ("RAVUST_COLD_PACKAGES", ""), ("CARGO_HOME", home.to_str().unwrap())];
    for n in ["a", "b"] {
        unpack(n);
        for app in ["first", "second"] {
            let _ = fs::remove_dir_all(p.root.join(app).join("target"));
            let (said, log) = p.build(app, &env);
            assert_eq!(said, format!("text {n} {n}"), "{log}");
            assert!(app == "first" || log.contains("dep lib: taken") && log.contains("dep-1.0.0 script: taken"), "{log}");
        }
    }
}

/// Another terminal has set a variable: scripts run again, and nothing is compiled when they make the same.
#[test]
fn a_script_in_another_environment() {
    let p = Place::new("environment");
    let script = |makes: &str| format!("fn main() {{ let out = std::path::PathBuf::from(std::env::var(\"OUT_DIR\").unwrap()); std::fs::create_dir_all(out.join(\"deep\")).unwrap(); std::fs::write(out.join(\"deep/n.rs\"), format!(\"pub const N: &str = {{:?}};\", {makes})).unwrap(); std::fs::write(out.join(\"place.txt\"), out.to_str().unwrap()).unwrap(); println!(\"cargo::rustc-env=PLACE={{}}\", out.display()); eprintln!(\"{{:?}}\", std::time::SystemTime::now()); }}\n");
    p.write("packages/dep/src/lib.rs", "include!(concat!(env!(\"OUT_DIR\"), \"/deep/n.rs\"));\npub fn text() -> String { format!(\"{N} {}\", include_str!(concat!(env!(\"OUT_DIR\"), \"/place.txt\")) == env!(\"PLACE\")) }\n");
    let build = |app: &str, value: &str| { let _ = fs::remove_dir_all(p.root.join(app).join("target")); p.build(app, &[("RAVUST_COLD_PACK", "0"), ("SOME_SESSION", value)]) };
    p.write("packages/dep/build.rs", &script("\"same\""));
    assert_eq!(build("first", "1").0, "same true");
    let entries = p.left().len();
    for (app, value) in [("second", "2"), ("first", "3")] {
        let (said, log) = build(app, value);
        assert!(said == "same true" && log.contains("another value of SOME_SESSION (if that does not matter: RAVUST_IGNORE_ENV=SOME_SESSION), with the same result as before") && log.contains("dep lib: taken"), "{log}");
        assert_eq!(p.left().len(), entries, "no second folder of the same files");
        assert!(build(app, value).1.contains("dep script: taken"), "{value}");
    }
    // The variable matters. Every value has its own files, also when an earlier one comes back in a new way.
    p.write("packages/dep/build.rs", &script("format!(\"value {}\", std::env::var(\"SOME_SESSION\").unwrap().trim())"));
    for value in ["1", "2", "1", "2 ", "1 "] {
        let (said, log) = build("second", value);
        assert_eq!(said, format!("value {} true", value.trim()), "{log}");
    }
    assert!(build("first", " 2").1.contains("dep lib: taken"), "the result of the value 2");
    // Two at once.
    p.write("packages/dep/build.rs", &script("\"both\""));
    for app in ["first", "second"] { let _ = fs::remove_dir_all(p.root.join(app).join("target")); }
    let all: Vec<_> = ["first", "second"].iter().map(|a| p.command("cargo", a).args(["run", "-q", "--offline"]).envs([("RAVUST_COLD_PACK", "0"), ("SOME_SESSION", *a)]).stdout(std::process::Stdio::piped()).spawn().unwrap()).collect();
    for c in all { let o = c.wait_with_output().unwrap(); assert!(o.status.success() && String::from_utf8_lossy(&o.stdout).trim() == "both true"); }
}

/// Variables of terminals and agents, and those the owner of a project names, change nothing. A script that asks for one gets the right answer.
#[test]
fn variables_of_the_window() {
    let p = Place::new("window");
    p.write("packages/dep/src/lib.rs", "pub fn text() -> &'static str { env!(\"SAID\") }\n");
    let build = |app: &str, env: &[(&str, &str)]| { let _ = fs::remove_dir_all(p.root.join(app).join("target")); let mut all = vec![("RAVUST_COLD_PACK", "0")]; all.extend(env); p.build(app, &all) };
    p.write("packages/dep/build.rs", "fn main() { println!(\"cargo::rustc-env=SAID=nothing\"); }\n");
    build("first", &[("WEZTERM_PANE", "1"), ("GITHUB_ENV", "1"), ("OWN_WINDOW", "1"), ("RAVUST_IGNORE_ENV", "own_window, OTHER_*")]);
    let (_, log) = build("second", &[("WEZTERM_PANE", "2"), ("GITHUB_ENV", "2"), ("OWN_WINDOW", "2"), ("OTHER_ONE", "2"), ("RAVUST_IGNORE_ENV", "own_window, OTHER_*")]);
    assert!(log.contains("dep script: taken"), "{log}");
    p.write("packages/dep/build.rs", "fn main() { println!(\"cargo::rustc-env=SAID={}\", std::env::var(\"WEZTERM_PANE\").unwrap()); }\n");
    for n in ["1", "2"] { let (said, log) = build("first", &[("WEZTERM_PANE", n)]); assert_eq!(said, n, "{log}"); }
}

/// A macro of the project shows the run of the build server as the version.
#[test]
fn a_macro_that_shows_the_run() {
    let p = Place::new("run-in-a-macro");
    p.write("first/mac/Cargo.toml", "[package]\nname = \"mac\"\nversion = \"1.0.0\"\nedition = \"2024\"\n[lib]\nproc-macro = true\n");
    p.write("first/mac/src/lib.rs", "extern crate proc_macro;\n#[proc_macro] pub fn run(_: proc_macro::TokenStream) -> proc_macro::TokenStream { format!(\"{:?}\", std::env::var(\"GITHUB_RUN_ID\").unwrap()).parse().unwrap() }\n");
    p.write("first/show/Cargo.toml", "[package]\nname = \"show\"\nversion = \"1.0.0\"\nedition = \"2024\"\n[dependencies]\nmac = { path = \"../mac\" }\n");
    p.write("first/show/src/lib.rs", "pub fn text() -> &'static str { mac::run!() }\n");
    p.write("first/Cargo.toml", "[package]\nname = \"app\"\nversion = \"1.0.0\"\nedition = \"2024\"\n[dependencies]\nshow = { path = \"show\" }\n[workspace]\n");
    p.write("first/src/main.rs", "fn main() { println!(\"{}\", show::text()); }");
    for n in ["41", "42", "41"] {
        let _ = fs::remove_dir_all(p.root.join("first/target"));
        let (said, log) = p.build("first", &[("RAVUST_COLD_PACK", "0"), ("GITHUB_RUN_ID", n)]);
        assert_eq!(said, n, "{log}");
    }
}

/// What a build script made counts for the limit, too, unless a target folder that is there uses it.
#[test]
fn the_limit_holds_for_build_scripts() {
    let p = Place::new("limit-scripts");
    p.write("packages/dep/src/lib.rs", "pub fn text() -> &'static str { \"small\" }\n");
    p.write("packages/dep/build.rs", "fn main() { std::fs::write(std::path::Path::new(&std::env::var(\"OUT_DIR\").unwrap()).join(\"made\"), vec![7; 3 << 20]).unwrap(); }\n");
    p.build("first", &[("RAVUST_COLD_PACK", "0")]);
    let script = p.left().into_iter().find(|e| p.store().join("entry").join(e).join("stdout").is_file()).unwrap();
    let old = |e: &str| fs::File::options().write(true).open(p.store().join("entry").join(e).join("contents")).unwrap().set_modified(std::time::SystemTime::now() - std::time::Duration::from_secs(30 * 86400)).unwrap();
    old(&script);
    for i in 0..10 { p.entry(&format!("s{i}"), 10, 20 - i, true); }
    p.entry("today", 10, 0, true);
    p.ravust(&["limit", "70MB"]);
    assert_eq!(p.ravust(&["clean"]).0, 0);
    let left = p.left();
    assert!(left.contains(&script), "a target folder uses it: {left:?}");
    assert!(left.contains(&"today".to_owned()) && !left.contains(&"s0".to_owned()) && !left.contains(&"s4".to_owned()) && left.contains(&"s9".to_owned()), "{left:?}");
    fs::remove_dir_all(p.root.join("first/target")).unwrap();
    old(&script);
    p.ravust(&["limit", "20MB"]);
    p.ravust(&["clean"]);
    let left = p.left();
    assert!(!left.contains(&script) && left.contains(&"today".to_owned()), "{left:?}");
}

/// The start of a file that `squeeze.rs` has packed.
fn is_packed(file: &Path) -> bool { fs::read(file).unwrap().starts_with(b"ravust packed") }

#[test]
fn own_libraries_are_packed_and_come_back() {
    let p = Place::new("packed");
    // The large part belongs to the project here.
    let text = fs::read_to_string(p.root.join("packages/dep/src/lib.rs")).unwrap().replace("from the package", "of our own");
    for app in ["first", "second", "third"] {
        p.write(&format!("{app}/Cargo.toml"), "[package]\nname = \"app\"\nversion = \"1.0.0\"\nedition = \"2024\"\n[dependencies]\ndepth = { path = \"depth\" }\n[workspace]\n");
        p.write(&format!("{app}/depth/Cargo.toml"), "[package]\nname = \"depth\"\nversion = \"1.0.0\"\nedition = \"2024\"\n");
        p.write(&format!("{app}/depth/src/lib.rs"), &text);
        p.write(&format!("{app}/src/main.rs"), "fn main() { println!(\"{}\", depth::text()); }");
    }
    p.build("first", &[]);
    p.rest();
    let kept = p.libraries("store/entry").remove(0);
    assert!(is_packed(&kept), "{}", kept.display());
    let s = p.json(&["status", "--json"]);
    assert!(s["store"]["bytes_on_disk"].as_u64().unwrap() * 3 < s["store"]["bytes"].as_u64().unwrap(), "{s}");
    let (said, log) = p.build("second", &[("RAVUST_COLD_PACK", "0")]);
    assert!(said == "of our own" && log.contains("depth lib: taken"), "{log}");
    // The library names the files of the folder it is in now, and is one that rustc and a debugger can read.
    let there = p.libraries("second/target").remove(0);
    assert!(!is_packed(&there) && is_packed(&kept));
    let packed = fs::read(&kept).unwrap();
    for (at, what) in [(packed.len() / 2, "in the middle"), (packed.len() - 9, "at the end")] {
        let mut bad = packed.clone();
        bad[at] ^= 1;
        fs::write(&kept, bad).unwrap();
        let _ = fs::remove_dir_all(p.root.join("third/target"));
        let (said, log) = p.build("third", &[("RAVUST_COLD_PACK", "0")]);
        assert!(said == "of our own" && log.contains("depth lib: compiled"), "{what}: {log}");
        fs::remove_dir_all(p.root.join("third/target")).unwrap();
        let (said, log) = p.build("third", &[("RAVUST_COLD_PACK", "0")]);
        assert!(said == "of our own" && log.contains("depth lib: taken"), "{what}: not in order again\n{log}");
    }
}

#[test]
fn packages_nobody_uses_are_packed_until_somebody_does() {
    let p = Place::new("cold");
    p.build("first", &[]);
    p.rest();
    let kept = p.libraries("store/entry").remove(0);
    let old = || for e in p.left() { fs::File::options().write(true).open(p.store().join("entry").join(e).join("contents")).unwrap().set_modified(std::time::SystemTime::now() - Duration::from_secs(2 * 86400)).unwrap(); };
    let tidy = || assert!(p.command(env!("CARGO_BIN_EXE_ravust"), "first").arg("tidy-store").arg(p.store()).status().unwrap().success());
    old();
    tidy();
    assert!(!is_packed(&kept), "a target folder has it as a link");
    fs::remove_dir_all(p.root.join("first/target")).unwrap();
    old();
    tidy();
    assert!(is_packed(&kept));
    let small = p.json(&["status", "--json"])["store"]["bytes_on_disk"].as_u64().unwrap();
    for app in ["first", "second"] {
        let (said, log) = p.build(app, &[("RAVUST_COLD_PACK", "0")]);
        assert!(said == "from the package" && log.contains("dep lib: taken"), "{log}");
    }
    assert_eq!(ravust_os::links(&kept), Some(3), "one file for the store and both folders again");
    // Where links do not work it is unpacked into the folder alone.
    for app in ["first", "second"] { fs::remove_dir_all(p.root.join(app).join("target")).unwrap(); }
    old();
    tidy();
    assert!(is_packed(&kept) && p.json(&["status", "--json"])["store"]["bytes_on_disk"].as_u64().unwrap() <= small + 4096);
    assert!(p.build("first", &[("RAVUST_COLD_PACK", "0"), ("RAVUST_COLD_COPY", "1")]).0 == "from the package" && is_packed(&kept));
}
