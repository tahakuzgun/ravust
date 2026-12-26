//! Cargo's file of settings belongs to the person: after `setup` and `setup --undo` it is the same, byte by byte.
#![allow(clippy::unwrap_used, clippy::panic, clippy::expect_used)]
#![cfg(windows)]

use std::fs;
use std::path::Path;
use std::process::Command;

#[test]
fn the_same_afterwards() {
    let home = Path::new(env!("CARGO_TARGET_TMPDIR")).join("settings");
    let _ = fs::remove_dir_all(&home);
    fs::create_dir_all(&home).unwrap();
    let file = home.join("config.toml");
    let run = |args: &[&str]| {
        let o = Command::new(env!("CARGO_BIN_EXE_ravust")).args(args).current_dir(&home).env("CARGO_HOME", &home).env("RAVUST_COLD_DIR", home.join("store")).env_remove("RUSTC_WRAPPER").env_remove("CARGO_BUILD_RUSTC_WRAPPER").output().unwrap();
        assert!(o.status.success(), "{args:?} {}", String::from_utf8_lossy(&o.stderr));
    };
    let texts = [
        "# proxy of the company\n# jobs = 4 while gaming\n", "[build]\n# jobs = 4\n", "[build]\n# jobs = 4\n\n[net]\noffline = false\n", "# head\n[env] # why\n# FOO = \"1\"\n", "[build]\nrustc-wrapper = \"sccache\" # shared\njobs = 4\n",
        "[build]\nrustc-wrapper = 'C:\\tools\\sccache.exe'\n", "# one\r\n[net]\r\nretry = 2 # two\r\n\r\n# three\r\n", "\u{feff}[net]\nretry = 2\n", "[build]\njobs = 4", "build.jobs = 4\n[env]\nA = \"1\"\n", "[env]\nA = { value = \"x\", relative = true }\n\n[build]\n\n# end\n",
        "[build]\njobs = 4\n\n\n[target.x86_64-pc-windows-msvc]\nlinker = \"rust-lld\"\n", "env = { A = \"1\" }\n",
    ];
    let mut bad = Vec::new();
    for undo in [&["setup", "--undo"][..], &["uninstall"][..]] {
        for text in texts {
            fs::write(&file, text).unwrap();
            run(&["setup"]);
            let on = fs::read_to_string(&file).unwrap();
            assert!(on.contains("ravust"), "{on}");
            // Twice changes nothing.
            run(&["setup"]);
            if fs::read_to_string(&file).unwrap() != on { bad.push(format!("the second setup changed {on:?}")); }
            run(undo);
            let now = fs::read_to_string(&file).unwrap_or_else(|_| "(the file is gone)".into());
            if now != text { bad.push(format!("{text:?} became {now:?}")); }
        }
        // Without a file there is none again.
        fs::remove_file(&file).unwrap();
        run(&["setup"]);
        run(undo);
        assert!(!file.exists());
    }
    assert!(bad.is_empty(), "{} are changed\n{}", bad.len(), bad.join("\n"));
}
