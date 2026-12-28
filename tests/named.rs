//! Cargo sets `CARGO_PRIMARY_PACKAGE` for the crates that are named with `-p`. Naming another one is no change, unless somebody reads the variable.
#![allow(clippy::unwrap_used, clippy::panic, clippy::expect_used)]
#![cfg(windows)]

mod small;
use small::{Project, toml};

const APP: &[&str] = &["-p", "app"];
const BOTH: &[&str] = &["-p", "app", "-p", "base", "-p", "middle"];
const SHOW: &str = "pub fn show() -> String { base::n().to_string() }";

/// What `RAVUST_LOG` says about a library in the last build.
fn note(log: &str, name: &str) -> String { log.lines().filter_map(|l| l.strip_prefix(&format!("{name} Lib: "))).next_back().unwrap_or("not asked").to_owned() }

#[test]
fn naming_another_crate_is_no_change() {
    let p = Project::new("named-kept", "a", "pub fn n() -> u32 { inner() }\nfn inner() -> u32 { 1 }\n", SHOW, &[]);
    assert_eq!(p.build_with(true, APP).0, "1");
    let mut bad = Vec::new();
    // Each time only a private body changes, so `middle` can stay, whoever is named.
    for (n, named) in [(2, BOTH), (3, APP), (4, BOTH)] {
        p.write("base/src/lib.rs", &format!("pub fn n() -> u32 {{ inner() }}\nfn inner() -> u32 {{ {n} }}\n"));
        let (said, log) = p.build_with(true, named);
        assert_eq!(said, n.to_string(), "{log}");
        let (base, middle) = (note(&log, "base"), note(&log, "middle"));
        if !base.contains("interface kept") { bad.push(format!("{n}: base {base}")); }
        if middle.starts_with("compiled") { bad.push(format!("{n}: middle {middle}")); }
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

/// Builds with one crate named and then with all, with an edit in between that cargo hears of, and compares with cargo from nothing.
fn says_who_is_named(p: &Project, what: &str, bad: &mut Vec<String>) {
    for (i, (named, right)) in [(APP, "2"), (BOTH, "1"), (APP, "2"), (BOTH, "1")].into_iter().enumerate() {
        // Only a private body in `low` is another one: cargo asks for `base` again, and without the variable `base` could stay.
        p.write("low/src/lib.rs", &format!("// {i}\npub fn low() -> u32 {{ {i} }}\n"));
        let ((with, log), (without, _)) = (p.build_with(true, named), p.build_with(false, named));
        assert_eq!(without, right, "{what}: the example itself is wrong");
        if with != without { bad.push(format!("{what}, build {i}: {with} with the tool, {without} without\n{log}")); }
    }
}

#[test]
fn whoever_reads_it_is_compiled_again() {
    let mut bad = Vec::new();
    let own = "pub fn n() -> u32 { let _ = low::low(); if option_env!(\"CARGO_PRIMARY_PACKAGE\").is_some() { 1 } else { 2 } }\n";
    let p = Project::new("named-source", "a", own, SHOW, &[("base/Cargo.toml", &toml("base", &["low"], "")), ("low/Cargo.toml", &toml("low", &[], ""))]);
    says_who_is_named(&p, "the source", &mut bad);
    for (i, (what, base, body)) in [
        ("a macro that knows the name", "mac::number!()", "std::env::var_os(\"CARGO_PRIMARY_PACKAGE\").is_some()"),
        ("a macro that gets the name from the source", "mac::number!(CARGO_PRIMARY_PACKAGE)", "std::env::var_os(t.to_string()).is_some()"),
        ("a macro that goes through all", "mac::number!()", "std::env::vars_os().any(|(k, _)| k.to_string_lossy().ends_with(\"_PACKAGE\"))"),
    ].into_iter().enumerate() {
        let mac = format!("extern crate proc_macro; use proc_macro::TokenStream;\n#[proc_macro] pub fn number(t: TokenStream) -> TokenStream {{ let _ = &t; if {body} {{ \"1\" }} else {{ \"2\" }}.parse().unwrap() }}\n");
        let p = Project::new(&format!("named-macro-{i}"), "a", &format!("pub fn n() -> u32 {{ let _ = low::low(); {base} }}\n"), SHOW, &[
            ("base/Cargo.toml", &toml("base", &["low", "mac"], "")), ("low/Cargo.toml", &toml("low", &[], "")), ("mac/Cargo.toml", &toml("mac", &[], "[lib]\nproc-macro = true")), ("mac/src/lib.rs", &mac),
        ]);
        says_who_is_named(&p, what, &mut bad);
    }
    assert!(bad.is_empty(), "{} are wrong\n{}", bad.len(), bad.join("\n"));
}

/// `--no-deps` looks only at the crates that are named, and clippy goes by the variable.
#[test]
fn clippy_looks_at_a_crate_once_it_is_named() {
    let p = Project::new("named-clippy", "a", "pub fn n() -> u32 { let _ = low::low(); return 1; }\n", SHOW, &[("base/Cargo.toml", &toml("base", &["low"], "")), ("low/Cargo.toml", &toml("low", &[], ""))]);
    for (i, (named, warns)) in [(APP, false), (BOTH, true), (APP, false), (BOTH, true)].into_iter().enumerate() {
        p.write("low/src/lib.rs", &format!("pub fn low() -> u32 {{ {i} }}\n"));
        for tool in ["", env!("CARGO_BIN_EXE_ravust")] {
            let target = p.root.join(if tool.is_empty() { "without" } else { "with" });
            if tool.is_empty() { let _ = std::fs::remove_dir_all(&target); }
            let o = std::process::Command::new("cargo").args(["clippy", "--no-deps", "--offline"]).args(named).current_dir(&p.root).env("CARGO_TARGET_DIR", target).env("RAVUST_COLD_DIR", &p.store).env("RAVUST_COLD_PACK", "0")
                .env("RUSTC_WRAPPER", tool).env_remove("RUSTC_WORKSPACE_WRAPPER").env_remove("RUSTFLAGS").output().unwrap();
            let said = String::from_utf8_lossy(&o.stderr);
            assert!(o.status.success(), "{said}");
            assert_eq!(said.contains("needless_return"), warns, "build {i}, tool `{tool}`\n{said}");
        }
    }
}
