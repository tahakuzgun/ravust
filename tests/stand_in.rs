//! Tries to deceive the small program that lies in the place of a build script: the tool that it starts is moved, broken or away for a while.
#![allow(clippy::unwrap_used, clippy::panic, clippy::expect_used)]
#![cfg(windows)]
mod place;

use place::Place;
use std::fs;

/// The script writes a file and says a variable; the package shows both.
fn with_a_script(name: &str) -> Place {
    let p = Place::new(name);
    p.write("packages/dep/build.rs", "fn main() { println!(\"cargo::rerun-if-env-changed=ASKED\"); let a = std::env::var(\"ASKED\").unwrap(); println!(\"cargo::rustc-env=MADE={a}\");\n    std::fs::write(std::path::Path::new(&std::env::var(\"OUT_DIR\").unwrap()).join(\"made.rs\"), format!(\"pub const FILE: &str = {a:?};\")).unwrap(); }\n");
    p.write("packages/dep/src/lib.rs", "include!(concat!(env!(\"OUT_DIR\"), \"/made.rs\"));\npub fn text() -> String { format!(\"{} {FILE}\", env!(\"MADE\")) }\n");
    fs::copy(env!("CARGO_BIN_EXE_ravust"), p.root.join("ravust.exe")).unwrap();
    p
}
/// One build. `Err`: what cargo said when it failed.
fn build(p: &Place, app: &str, tool: Option<&str>, asked: &str) -> Result<String, String> {
    let tool = tool.map_or(String::new(), |t| p.root.join(t).to_str().unwrap().to_owned());
    let o = p.command("cargo", app).args(["run", "--offline"]).env("RUSTC_WRAPPER", tool).env("ASKED", asked).env("RAVUST_COLD_PACK", "0").output().unwrap();
    if o.status.success() { Ok(String::from_utf8_lossy(&o.stdout).trim().to_owned()) } else { Err(String::from_utf8_lossy(&o.stderr).into_owned()) }
}
fn is(p: &Place, app: &str, tool: Option<&str>, asked: &str, what: &str, bad: &mut Vec<String>) {
    let said = build(p, app, tool, asked);
    if said.as_deref() != Ok(&format!("{asked} {asked}")) { bad.push(format!("{what}: {said:?} instead of {asked}")); }
}

/// With the tool and without it in turn. What the script itself writes must not get into the store, and an old mark must not lead there.
#[test]
fn the_tool_comes_and_goes() {
    let (p, mut bad) = (with_a_script("stand-in-turns"), Vec::new());
    let (tool, away) = (p.root.join("ravust.exe"), p.root.join("elsewhere.exe"));
    is(&p, "first", Some("ravust.exe"), "one", "the first build", &mut bad);
    fs::rename(&tool, &away).unwrap();
    is(&p, "first", None, "two", "without the tool", &mut bad);
    is(&p, "second", Some("elsewhere.exe"), "one", "another project after it", &mut bad);
    is(&p, "first", Some("elsewhere.exe"), "one", "the tool has moved", &mut bad);
    is(&p, "first", None, "six", "without it once more", &mut bad);
    is(&p, "first", Some("elsewhere.exe"), "six", "nothing is new for cargo", &mut bad);
    fs::rename(&away, &tool).unwrap();
    is(&p, "second", None, "two", "started by the path of before", &mut bad);
    is(&p, "second", Some("ravust.exe"), "six", "and back", &mut bad);
    fs::remove_dir_all(p.store()).unwrap();
    is(&p, "second", None, "ten", "the store was deleted", &mut bad);
    is(&p, "first", Some("ravust.exe"), "ten", "a new store", &mut bad);
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

/// An update that was stopped, or another program under this name: cargo alone does not need the tool, so the build must not fail.
#[test]
fn the_tool_cannot_be_started() {
    let (p, mut bad) = (with_a_script("stand-in-broken"), Vec::new());
    is(&p, "first", Some("ravust.exe"), "one", "the first build", &mut bad);
    let whole = fs::read(p.root.join("ravust.exe")).unwrap();
    for (what, content, asked) in [("an empty file", &whole[..0], "two"), ("the first half of it", &whole[..whole.len() / 2], "six"), ("a text", &b"moved to another folder\r\n"[..], "ten")] {
        fs::write(p.root.join("ravust.exe"), content).unwrap();
        is(&p, "first", None, asked, what, &mut bad);
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}
