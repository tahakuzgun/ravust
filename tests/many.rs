//! Several projects, checkouts, versions of Rust and profiles, built at the same moment with one store.
#![allow(clippy::unwrap_used, clippy::panic, clippy::expect_used)]
#![cfg(windows)]
mod place;

use place::Place;
use std::fs;
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, SystemTime};

/// Newer than the oldest version the tool knows, and another than the one that is set here. `None` when there is no such one.
fn another_version() -> Option<String> {
    let all = String::from_utf8(Command::new("rustup").args(["toolchain", "list"]).output().ok()?.stdout).ok()?;
    let mine = String::from_utf8(Command::new("rustc").arg("-V").output().ok()?.stdout).ok()?;
    all.lines().filter_map(|l| l.split_whitespace().next()).filter(|n| n.starts_with("1.") && !mine.contains(&format!(" {} ", n.split('-').next().unwrap_or_default()))).max_by_key(|n| n.split(['.', '-']).nth(1).and_then(|m| m.parse::<u32>().ok())).map(str::to_owned)
}

#[test]
fn built_at_the_same_moment() {
    let p = Place::new("many");
    p.write("packages/dep/build.rs", "fn main() { std::fs::write(std::path::Path::new(&std::env::var(\"OUT_DIR\").unwrap()).join(\"made.rs\"), \"pub const MADE: u32 = 5;\").unwrap(); }\n");
    // A quarter of the package is enough here.
    let library = fs::read_to_string(p.root.join("packages/dep/src/lib.rs")).unwrap().lines().skip(2250).collect::<Vec<_>>().join("\n");
    p.write("packages/dep/src/lib.rs", &format!("include!(concat!(env!(\"OUT_DIR\"), \"/made.rs\"));\n{library}"));
    // `one` and `copy` are checkouts of the same project; `edited` is a third with another text; `other` is another project.
    for (app, text) in [("one", "same"), ("copy", "same"), ("edited", "new"), ("other", "else")] {
        p.write(&format!("{app}/Cargo.toml"), &format!("[package]\nname = \"{}\"\nversion = \"1.0.0\"\nedition = \"2024\"\n[dependencies]\ndep = {{ path = \"../packages/dep\" }}\nown = {{ path = \"own\" }}\n[workspace]\n", if app == "other" { "other" } else { "app" }));
        p.write(&format!("{app}/own/Cargo.toml"), "[package]\nname = \"own\"\nversion = \"1.0.0\"\nedition = \"2024\"\n");
        p.write(&format!("{app}/own/src/lib.rs"), &format!("pub fn text() -> String {{ format!(\"{text} {{}} {{}}\", if cfg!(debug_assertions) {{ \"dev\" }} else {{ \"release\" }}, env!(\"CARGO_MANIFEST_DIR\")) }}"));
        p.write(&format!("{app}/src/main.rs"), "fn main() { println!(\"{} {} {}\", own::text(), dep::MADE, dep::text()); }");
    }
    p.ravust(&["limit", "15MB"]);
    let version = another_version();
    let stop = AtomicBool::new(false);
    std::thread::scope(|s| {
        // Somebody cleans all the time.
        s.spawn(|| { for i in 0.. { if stop.load(Ordering::Relaxed) { break; } let (code, text) = p.ravust(if i % 2 == 0 { &["clean", "--all"][..] } else { &["clean"] }); assert_eq!(code, 0, "{text}"); std::thread::sleep(Duration::from_millis(700)); } });
        let builds: Vec<_> = ["one", "copy", "edited", "other"].into_iter().flat_map(|app| [None, version.as_deref()].into_iter().enumerate().filter(|(i, v)| *i == 0 || v.is_some()).flat_map(move |(i, v)| [false, true].map(|r| (app, i, v, r)))).map(|(app, i, version, release)| {
            let p = &p;
            s.spawn(move || {
                let mut c = p.command("cargo", app);
                c.args(["run", "--offline"]).env("CARGO_TARGET_DIR", p.root.join(app).join(format!("target{i}"))).env("CARGO_BUILD_JOBS", "1");
                if release { c.arg("--release"); }
                if let Some(v) = version { c.env("RUSTUP_TOOLCHAIN", v); }
                let o = c.output().unwrap();
                assert!(o.status.success(), "{app} {version:?} {release}\n{}", String::from_utf8_lossy(&o.stderr));
                let text = match app { "edited" => "new", "other" => "else", _ => "same" };
                assert_eq!(String::from_utf8_lossy(&o.stdout).trim(), format!("{text} {} {} 5 from the package", if release { "release" } else { "dev" }, p.root.join(app).join("own").display()));
            })
        }).collect();
        let ended: Vec<_> = builds.into_iter().map(std::thread::ScopedJoinHandle::join).collect();
        stop.store(true, Ordering::Relaxed);
        for e in ended { if let Err(e) = e { std::panic::resume_unwind(e); } }
    });
    // Once more without the cleaning, then the store is in order and below its limit.
    for app in ["one", "copy"] { fs::remove_dir_all(p.root.join(app).join("target0")).unwrap(); let o = p.command("cargo", app).args(["run", "--offline"]).env("CARGO_TARGET_DIR", p.root.join(app).join("target0")).output().unwrap(); assert!(o.status.success()); }
    assert!(fs::read_to_string(p.root.join("log")).unwrap().contains("dep lib: taken"));
    p.rest();
    assert!(p.json(&["status", "--json"])["store"]["bytes_on_disk"].as_u64().unwrap() <= 15 << 20);
}

/// Without incremental compilation, as sccache wants it and as it is on build servers, the build script of a project is kept too.
#[test]
fn a_build_script_of_the_project() {
    let p = Place::new("script");
    for app in ["first", "second"] {
        p.write(&format!("{app}/build.rs"), "fn main() { println!(\"cargo::rustc-env=HERE={}\", std::env::var(\"CARGO_MANIFEST_DIR\").unwrap()); }");
        p.write(&format!("{app}/src/main.rs"), "fn main() { println!(\"{} {}\", dep::text(), env!(\"HERE\")); }");
    }
    for app in ["first", "second", "second"] {
        let _ = fs::remove_dir_all(p.root.join(app).join("target"));
        assert_eq!(p.build(app, &[("RAVUST_COLD_PACK", "0")]).0, format!("from the package {}", p.root.join(app).display()));
    }
}

#[test]
fn who_uses_what() {
    let p = Place::new("users");
    p.build("first", &[]);
    p.build("second", &[]);
    p.rest();
    let s = p.json(&["status", "--json"]);
    let folders = s["store"]["folders"].as_array().unwrap().clone();
    assert_eq!(folders.len(), 2, "{s}");
    for f in &folders { assert!(f["results"].as_u64().unwrap() > 0 && f["bytes_on_disk"].as_u64().unwrap() > f["bytes_on_disk_only_here"].as_u64().unwrap(), "{s}"); }
    assert_eq!(s["store"]["bytes_on_disk_without_a_folder"], 0, "{s}");
    // One project is deleted: the other still uses the package. Then both are gone, and a month later so are the results.
    let old = || for e in fs::read_dir(p.store().join("entry")).unwrap().map(|e| e.unwrap().path().join("contents")) { fs::File::options().write(true).open(e).unwrap().set_modified(SystemTime::now() - Duration::from_secs(31 * 86400)).unwrap(); };
    let tidy = || assert!(p.command(env!("CARGO_BIN_EXE_ravust"), "first").arg("tidy-store").arg(p.store()).status().unwrap().success());
    fs::remove_dir_all(p.root.join("second")).unwrap();
    old();
    tidy();
    assert!(p.libraries("store/entry").len() == 1 && p.json(&["status", "--json"])["store"]["folders"].as_array().unwrap().len() == 1);
    fs::remove_dir_all(p.root.join("first/target")).unwrap();
    assert!(p.json(&["status", "--json"])["store"]["bytes_on_disk_without_a_folder"].as_u64().unwrap() > 0);
    p.build("first", &[]);
    fs::remove_dir_all(p.root.join("first/target")).unwrap();
    p.rest();
    assert_eq!(p.libraries("store/entry").len(), 1, "a new checkout may come in the next month");
    old();
    tidy();
    assert!(p.left().is_empty(), "{:?}", p.left());
}
