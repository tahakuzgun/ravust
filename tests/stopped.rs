//! A build that ends in the middle: window closed, Ctrl+C, process ended. The next one gives the right program as if nothing had happened.
#![allow(clippy::unwrap_used, clippy::panic, clippy::expect_used)]
#![cfg(windows)]
mod place;

use place::Place;
use std::fs;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::Duration;

/// A workspace of the kind people edit: `top` calls `middle`, `middle` calls `low`, and all use a package.
fn workspace(name: &str) -> Place {
    let p = Place::new(name);
    p.write("packages/dep/build.rs", "fn main() { std::fs::write(std::path::Path::new(&std::env::var(\"OUT_DIR\").unwrap()).join(\"made.rs\"), \"pub const MADE: u32 = 5;\").unwrap(); }\n");
    p.write("packages/dep/src/lib.rs", "include!(concat!(env!(\"OUT_DIR\"), \"/made.rs\"));\n");
    p.write("ws/Cargo.toml", "[workspace]\nmembers = [\"low\", \"middle\", \"top\"]\nresolver = \"3\"\n");
    for (krate, below) in [("low", "dep = { path = \"../../packages/dep\" }"), ("middle", "low = { path = \"../low\" }"), ("top", "low = { path = \"../low\" }\nmiddle = { path = \"../middle\" }")] {
        p.write(&format!("ws/{krate}/Cargo.toml"), &format!("[package]\nname = \"{krate}\"\nversion = \"0.1.0\"\nedition = \"2024\"\n[dependencies]\n{below}\n"));
    }
    text(&p, [0, 0, 0]);
    p
}

/// Writes a version of the source. The first number also changes what the crates above see when it is large.
fn text(p: &Place, n: [u32; 3]) {
    let set = |file: &str, text: String| if fs::read_to_string(p.root.join(file)).unwrap_or_default() != text { p.write(file, &text); };
    set("ws/low/src/lib.rs", format!("pub fn low() -> u32 {{ {} * 10 + dep::MADE }}\n{}", n[0], if n[0] > 5 { format!("pub const MORE: u32 = {};\n#[inline] pub fn more() -> u32 {{ MORE }}\n", n[0]) } else { "pub const MORE: u32 = 0;\n#[inline] pub fn more() -> u32 { MORE }\n".to_owned() }));
    set("ws/middle/src/lib.rs", format!("pub fn middle() -> u32 {{ low::low() + low::more() + {} }}\n", n[1]));
    set("ws/top/src/main.rs", format!("fn main() {{ println!(\"{{}} {{}}\", middle::middle(), {}) }}\n", n[2]));
}
fn right(n: [u32; 3]) -> String { format!("{} {}", n[0] * 10 + 5 + if n[0] > 5 { n[0] } else { 0 } + n[1], n[2]) }

fn cargo(p: &Place, args: &[&str]) -> Command { let mut c = p.command("cargo", "ws"); c.args(args).arg("--offline").env_remove("CARGO_INCREMENTAL"); c }
fn build(p: &Place) -> String {
    let o = cargo(p, &["run"]).output().unwrap();
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    String::from_utf8_lossy(&o.stdout).trim().to_owned()
}
fn unit(p: &Place, name: &str) -> PathBuf { fs::read_dir(p.root.join("ws/target/debug/.ravust")).unwrap().map(|e| e.unwrap().path()).find(|d| d.is_dir() && d.file_name().unwrap().to_string_lossy().starts_with(&format!("{name}-"))).unwrap() }

/// The program is linked, and the build ends before the tool has written down what it was made from.
#[test]
fn linked_but_not_noted() {
    let p = workspace("not-noted");
    assert_eq!(build(&p), right([0, 0, 0]));
    let note = unit(&p, "top").join("state.json");
    let before = fs::read(&note).unwrap();
    text(&p, [0, 0, 1]);
    assert_eq!(build(&p), right([0, 0, 1]));
    // As it is after a stop at that moment: the linker's side is new, the note is the old one, and the mark of the call is still there.
    fs::write(&note, before).unwrap();
    fs::write(unit(&p, "top").join("open"), "").unwrap();
    text(&p, [0, 0, 0]);
    assert_eq!(build(&p), right([0, 0, 0]));
}

/// The mark (`state::OPEN`) stands while the linker works, and a build that is through has taken it away.
#[test]
fn the_mark_stands_while_the_linker_works() {
    // One program and a library, so that nothing else is linked.
    let p = Place::new("mark");
    let build = |linker: Option<&str>| { let mut c = p.command("cargo", "first"); c.args(["build", "--offline"]).env_remove("CARGO_INCREMENTAL").stderr(Stdio::null()); if let Some(l) = linker { c.env("CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_LINKER", p.root.join(l)); } c };
    let marked = || fs::read_dir(p.root.join("first/target/debug/.ravust")).into_iter().flatten().map(|e| e.unwrap().path()).any(|d| d.join("open").exists());
    assert!(build(None).status().unwrap().success() && !marked());
    // A linker that never ends stands for the moment of the stop.
    p.write("slow.rs", "fn main() { std::thread::sleep(std::time::Duration::from_secs(60)); }");
    assert!(Command::new("rustc").arg(p.root.join("slow.rs")).arg("-o").arg(p.root.join("link.exe")).status().unwrap().success());
    let mut c = build(Some("link.exe")).spawn().unwrap();
    let begun = std::time::Instant::now();
    while !marked() && begun.elapsed() < Duration::from_secs(30) { std::thread::sleep(Duration::from_millis(50)); }
    let there = marked();
    c.kill().unwrap();
    c.wait().unwrap();
    assert!(there, "nothing says that the program is being changed");
}

/// Cargo is ended at any moment, and takes everything it has started with it. Then other edits, and a whole build.
#[test]
fn ended_at_any_moment() {
    let p = workspace("any-moment");
    // How long a build from nothing takes here.
    let begun = std::time::Instant::now();
    assert_eq!(build(&p), right([0, 0, 0]));
    let long = u64::try_from(begun.elapsed().as_millis()).unwrap();
    let mut seed = std::env::var("SEED").ok().and_then(|s| s.parse().ok()).unwrap_or(7u64);
    let mut random = |n: u64| { seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407); (seed >> 33) % n };
    let rounds = std::env::var("ROUNDS").ok().and_then(|s| s.parse().ok()).unwrap_or(5);
    for round in 0..rounds {
        let kind = random(10);
        if kind == 0 { let _ = fs::remove_dir_all(p.root.join("ws/target")); }
        if kind == 1 { let _ = fs::remove_dir_all(p.store()); }
        let mut stopped = Vec::new();
        for _ in 0..=random(3) {
            let n = [random(9) as u32, random(3) as u32, random(3) as u32];
            text(&p, n);
            let after = random(long);
            let mut c = cargo(&p, &["build"]).stderr(Stdio::null()).spawn().unwrap();
            std::thread::sleep(Duration::from_millis(after));
            let _ = c.kill();
            c.wait().unwrap();
            stopped.push((n, after));
        }
        // Often back to the text of before.
        let n = [random(9) as u32, random(3) as u32, random(3) as u32];
        text(&p, n);
        assert_eq!(build(&p), right(n), "round {round}, stopped {stopped:?}, then {n:?}");
    }
    // Nothing is left that only looks finished.
    p.rest();
    assert_eq!(p.ravust(&["status", "--json"]).0, 0);
}
