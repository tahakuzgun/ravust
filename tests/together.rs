//! An editor that checks, a build, tests and the work on the store at the same time, in one folder and in two.
#![allow(clippy::unwrap_used, clippy::panic, clippy::expect_used)]
#![cfg(windows)]
mod place;

use place::Place;
use std::fs;

#[test]
fn an_editor_beside_the_builds() {
    let p = Place::new("editor");
    for app in ["first", "second"] {
        p.write(&format!("{app}/Cargo.toml"), "[package]\nname = \"app\"\nversion = \"1.0.0\"\nedition = \"2024\"\n[dependencies]\ndep = { path = \"../packages/dep\" }\nown = { path = \"own\" }\n[workspace]\n");
        p.write(&format!("{app}/own/Cargo.toml"), "[package]\nname = \"own\"\nversion = \"1.0.0\"\nedition = \"2024\"\n");
    }
    p.write("packages/dep/src/lib.rs", "pub fn text() -> &'static str { \"package\" }\n");
    let own = |app: &str, n: u32| { p.write(&format!("{app}/own/src/lib.rs"), &format!("pub fn n() -> u32 {{ {n} }}\n#[inline] pub fn twice() -> u32 {{ {} }}\n", n * 2)); p.write(&format!("{app}/src/main.rs"), "fn main() { println!(\"{} {} {}\", dep::text(), own::n(), own::twice()); }\n#[test] fn t() { assert_eq!(own::n() * 2, own::twice()); }\n"); };
    // What an editor does after every saved file, in the folder of the build and in one of its own.
    let kinds: [(&str, &[&str], &str); 4] = [("first", &["check", "--all-targets", "--message-format=json"], "target"), ("first", &["check", "--all-targets"], "target-editor"), ("first", &["test"], "target"), ("second", &["build", "--release"], "target")];
    for round in 1..=4u32 {
        for app in ["first", "second"] { own(app, round % 3); }
        std::thread::scope(|s| {
            for (app, args, target) in kinds {
                let p = &p;
                s.spawn(move || { let o = p.command("cargo", app).args(args).arg("--offline").env_remove("CARGO_INCREMENTAL").env("CARGO_BUILD_JOBS", "2").env("CARGO_TARGET_DIR", p.root.join(app).join(target)).output().unwrap(); assert!(o.status.success(), "{args:?}\n{}", String::from_utf8_lossy(&o.stderr)); });
            }
            for app in ["first", "second"] {
                let p = &p;
                s.spawn(move || { let o = p.command("cargo", app).args(["run", "--offline"]).env_remove("CARGO_INCREMENTAL").env("CARGO_BUILD_JOBS", "2").output().unwrap(); assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr)); assert_eq!(String::from_utf8_lossy(&o.stdout).trim(), format!("package {} {}", round % 3, round % 3 * 2), "{app}, round {round}"); });
            }
            s.spawn(|| for _ in 0..4 { assert!(p.command(env!("CARGO_BIN_EXE_ravust"), "first").arg("clean").status().unwrap().success()); });
        });
    }
    p.rest();
    assert!(fs::read_to_string(p.root.join("log")).unwrap().contains("own lib: taken"));
}
