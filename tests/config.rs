//! Cargo's configuration belongs to the person who wrote it: after `remove` it has the same bytes as before `setup`.
#![allow(clippy::unwrap_used, clippy::panic, clippy::expect_used)]
#![cfg(windows)]

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

fn place(name: &str) -> PathBuf {
    let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("config-{name}"));
    let _ = fs::remove_dir_all(&root);
    for d in ["app/src", "app/.cargo", "home"] { fs::create_dir_all(root.join(d)).unwrap(); }
    fs::write(root.join("app/Cargo.toml"), "[package]\nname = \"app\"\nversion = \"0.1.0\"\nedition = \"2024\"\n[workspace]\n").unwrap();
    fs::write(root.join("app/src/main.rs"), "fn main() {}\n").unwrap();
    root
}

fn ravust(root: &Path, args: &[&str]) -> (i32, String) {
    let o = Command::new(env!("CARGO_BIN_EXE_ravust")).args(args).current_dir(root.join("app")).env_remove("RUSTC_WRAPPER").env_remove("RUSTC_WORKSPACE_WRAPPER").env_remove("CARGO_TARGET_DIR").env("CARGO_HOME", root.join("home")).env("RAVUST_COLD_DIR", root.join("store")).output().unwrap();
    (o.status.code().unwrap(), format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr)))
}

const WRITTEN: [&str; 14] = [
    "",
    "# only a comment, for later\n",
    "[build]\nrustc-wrapper = 'C:\\tools\\sccache.exe' # faster\njobs = 3\n",
    "[build]\n# what we use\nrustc-wrapper   =   \"sccache\"   # since May\n\n# the end\n",
    "[build]\r\nrustc-wrapper = \"sccache\"\r\njobs = 4\r\n\r\n[env]\r\nA = \"1\"\r\n",
    "# CRLF\r\n[alias]\r\nb = \"build\"\r\n",
    "[build]\n\n# nothing here yet\n",
    "[env]\n# nothing here either\n",
    "build.rustc-wrapper = \"sccache\"\nalias.b = \"build\"\n",
    "build = { jobs = 2, rustc-wrapper = \"sccache\" }\n",
    "build = { jobs = 2 }\nenv = { A = { value = \"x\", force = true } }",
    "[alias]\nb = \"build\"",
    "\u{feff}[alias]\nb = \"build\"\n",
    "[target.x86_64-pc-windows-msvc]\nlinker = 'rust-lld' # ours\n\n\n\n[build]\ntarget-dir = 'out'\n# last\n\n",
];

#[test]
fn the_same_bytes_as_before() {
    let root = place("bytes");
    let mut bad = Vec::new();
    for here in [true, false] {
        for (i, text) in WRITTEN.iter().enumerate() {
            let file = root.join(if here { "app/.cargo/config.toml" } else { "home/config.toml" });
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(&file, text).unwrap();
            let args = |a: &'static str| if here { vec![a, "--here"] } else { vec![a] };
            let (code, said) = ravust(&root, &args("setup"));
            assert_eq!(code, 0, "{i} {said}");
            let on = fs::read_to_string(&file).unwrap();
            assert!(on.contains("ravust"), "{i} {on}");
            // Twice is as good as once.
            assert_eq!(ravust(&root, &args("setup")).0, 0);
            assert_eq!(on, fs::read_to_string(&file).unwrap(), "{i}");
            assert_eq!(ravust(&root, &args("remove")).0, 0);
            let after = fs::read_to_string(&file).ok();
            if after.as_deref() != Some(text) { bad.push(format!("{i} here={here}\n--- before\n{text}\n--- after\n{after:?}")); }
            let _ = fs::remove_file(&file);
        }
    }
    assert!(bad.is_empty(), "{}", bad.join("\n\n"));
}

/// Between the two the person goes on writing in the file. That stays, and so does everything else.
#[test]
fn edited_while_it_was_on() {
    let root = place("edited");
    let file = root.join("app/.cargo/config.toml");
    let mut bad = Vec::new();
    for (i, text) in WRITTEN.iter().enumerate() {
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(&file, text).unwrap();
        assert_eq!(ravust(&root, &["setup", "--here"]).0, 0);
        let more = if text.contains("\r\n") { "\r\n[net]\r\nretry = 5 # mine\r\n" } else { "\n[net]\nretry = 5 # mine\n" };
        let on = fs::read_to_string(&file).unwrap();
        fs::write(&file, format!("{on}{more}")).unwrap();
        // A second `setup` must not take the file with its own words in it for what was there before.
        if i % 2 == 0 { assert_eq!(ravust(&root, &["setup", "--here"]).0, 0); }
        assert_eq!(ravust(&root, &["remove", "--here"]).0, 0);
        let after = fs::read_to_string(&file).unwrap();
        // A last line without an end has got one.
        let text = if text.is_empty() || text.ends_with('\n') { (*text).to_owned() } else { format!("{text}\n") };
        if after.trim() != format!("{text}{more}").trim() { bad.push(format!("{i}\n--- wanted\n{text}{more}\n--- after\n{after}")); }
    }
    assert!(bad.is_empty(), "{}", bad.join("\n\n"));
}

/// What cannot be read is not touched, and the message names the file.
#[test]
fn a_file_with_an_error_in_it() {
    let root = place("error");
    let file = root.join("app/.cargo/config.toml");
    fs::write(&file, "[build\njobs = 3\n").unwrap();
    for c in ["setup", "remove"] {
        let (code, said) = ravust(&root, &[c, "--here"]);
        assert!(code == 1 && said.contains("config.toml"), "{code} {said}");
        assert_eq!(fs::read_to_string(&file).unwrap(), "[build\njobs = 3\n");
    }
}

/// `setup --here`, and later `remove` without the word.
#[test]
fn remove_in_a_project_is_enough() {
    let root = place("either");
    let file = root.join("app/.cargo/config.toml");
    assert_eq!(ravust(&root, &["setup", "--here"]).0, 0);
    let (code, said) = ravust(&root, &["remove"]);
    assert!(code == 0 && said.contains("off: ") && !file.exists(), "{said}");
    assert!(ravust(&root, &["status"]).1.starts_with("off for"));
}
