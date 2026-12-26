//! Together with sccache or another wrapper that was there before.
#![allow(clippy::unwrap_used, clippy::panic, clippy::expect_used)]
#![cfg(windows)]
mod place;

use place::Place;
use std::fs;
use std::path::Path;
use std::process::Command;

const RAVUST: &str = env!("CARGO_BIN_EXE_ravust");

/// Exit code and everything said, in the first project with a cargo home of its own.
fn run(p: &Place, program: &str, args: &[&str], env: &[(&str, &str)]) -> (i32, String) {
    fs::create_dir_all(p.root.join("home")).unwrap();
    let mut c = p.command(program, "first");
    c.args(args).env_remove("RUSTC_WRAPPER").env_remove("CARGO_BUILD_RUSTC_WRAPPER").env("CARGO_HOME", p.root.join("home")).env("RAVUST_COLD_PACK", "0").envs(env.iter().copied());
    let o = c.output().unwrap();
    (o.status.code().unwrap(), format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr)))
}

/// A wrapper that notes each call and then does as `end` says.
fn wrapper(p: &Place, name: &str, end: &str) -> String {
    p.write(&format!("{name}.rs"), &format!("fn main() {{ let a: Vec<_> = std::env::args_os().skip(1).collect(); use std::io::Write; std::fs::File::options().create(true).append(true).open({:?}).unwrap().write_all(b\"call\\n\").unwrap(); {end} }}", p.root.join(format!("{name}.log"))));
    let exe = p.root.join(format!("{name}.exe"));
    assert!(Command::new("rustc").arg(p.root.join(format!("{name}.rs"))).arg("-o").arg(&exe).status().unwrap().success());
    exe.to_str().unwrap().to_owned()
}
const GOOD: &str = "std::process::exit(std::process::Command::new(&a[0]).args(&a[1..]).status().unwrap().code().unwrap())";
fn calls(p: &Place, name: &str) -> usize { fs::read_to_string(p.root.join(format!("{name}.log"))).unwrap_or_default().lines().count() }
fn config(p: &Place) -> String { fs::read_to_string(p.root.join("first/.cargo/config.toml")).unwrap_or_default() }

#[test]
fn a_variable_that_wins_over_the_file() {
    let p = Place::new("variable");
    let other = wrapper(&p, "sccache", GOOD);
    for name in ["RUSTC_WRAPPER", "CARGO_BUILD_RUSTC_WRAPPER"] {
        let env = [(name, other.as_str())];
        let (code, said) = run(&p, RAVUST, &["setup", "--here"], &env);
        assert!(code == 1 && said.contains("NOT in use") && said.contains(&format!("Remove-Item Env:{name}")), "{said}");
        let (_, said) = run(&p, RAVUST, &["status"], &env);
        assert!(said.starts_with("off for") && said.contains(name), "{said}");
        let s: serde_json::Value = serde_json::from_str(&run(&p, RAVUST, &["status", "--json"], &env).1).unwrap();
        assert!(s["project"]["on"] == false && s["project"]["why_not"].as_str().unwrap().contains(name), "{s}");
        // Without the variable the tool is on, and the other one comes after it.
        assert!(run(&p, RAVUST, &["status"], &[]).1.starts_with("on for") && config(&p).contains("sccache.exe"), "{}", config(&p));
        // A second time from a window without the variable changes nothing.
        let before = config(&p);
        assert_eq!(run(&p, RAVUST, &["setup", "--here"], &[]).0, 0);
        assert_eq!(config(&p), before);
        assert_eq!(run(&p, RAVUST, &["setup", "--undo", "--here"], &[]).0, 0);
        assert!(!p.root.join("first/.cargo/config.toml").exists(), "nothing was there before\n{}", config(&p));
    }
    // Set and empty means no wrapper; and the variable may name this tool.
    assert!(run(&p, RAVUST, &["setup", "--here"], &[("RUSTC_WRAPPER", "")]).1.contains("NOT in use"));
    assert!(run(&p, RAVUST, &["status"], &[("RUSTC_WRAPPER", RAVUST)]).1.starts_with("on for"));
}

#[test]
fn alone_and_back() {
    let p = Place::new("alone");
    let other = wrapper(&p, "sccache", GOOD);
    let before = format!("[build]\nrustc-wrapper = '{other}'\njobs = 3\n");
    p.write("first/.cargo/config.toml", &before);
    // In front of it, then alone, then in front again: undo always gives what was there.
    for steps in [&[&["setup", "--here"][..]][..], &[&["setup", "--here", "--alone"]], &[&["setup", "--here"], &["setup", "--here", "--alone"]], &[&["setup", "--here", "--alone"], &["setup", "--here"]]] {
        for s in steps { let (code, said) = run(&p, RAVUST, s, &[]); assert_eq!(code, 0, "{said}"); }
        let alone = steps.last().unwrap().len() == 3;
        assert_eq!(config(&p).contains("RAVUST_NEXT"), !alone, "{}", config(&p));
        assert_eq!(run(&p, RAVUST, &["setup", "--undo", "--here"], &[]).0, 0);
        let now: toml_edit::DocumentMut = config(&p).parse().unwrap();
        assert_eq!((now["build"]["rustc-wrapper"].as_str(), now["build"]["jobs"].as_integer(), now.get("env").is_none()), (Some(other.as_str()), Some(3), true), "{}", config(&p));
    }
    // Everybody's file names the other one, the project's own does not.
    p.write("home/config.toml", &before);
    fs::remove_file(p.root.join("first/.cargo/config.toml")).unwrap();
    assert!(run(&p, RAVUST, &["status"], &[]).1.contains("setup` goes in front of it"));
    for s in [&["setup", "--here"][..], &["setup", "--here", "--alone"]] {
        assert_eq!(run(&p, RAVUST, s, &[]).0, 0);
        assert_eq!(run(&p, RAVUST, &["setup", "--undo", "--here"], &[]).0, 0);
        assert!(!p.root.join("first/.cargo/config.toml").exists(), "{s:?}\n{}", config(&p));
    }
}

#[test]
fn the_next_one_is_gone_or_broken() {
    let p = Place::new("next");
    p.write("first/Cargo.toml", "[package]\nname = \"app\"\nversion = \"1.0.0\"\nedition = \"2024\"\n[lib]\ncrate-type = [\"cdylib\", \"rlib\"]\n[dependencies]\ndep = { path = \"../packages/dep\" }\n[workspace]\n");
    p.write("first/src/lib.rs", "pub fn text() -> &'static str { dep::text() }");
    p.write("first/src/main.rs", "fn main() { println!(\"{}\", app::text()); }");
    let (good, broken) = (wrapper(&p, "good", GOOD), wrapper(&p, "broken", "drop(a); eprintln!(\"broken: no server\"); std::process::exit(2)"));
    let gone = p.root.join("gone.exe").to_str().unwrap().to_owned();
    for (next, line) in [(good.as_str(), ""), (broken.as_str(), "does not work"), (gone.as_str(), "is not there"), (RAVUST, "")] {
        for d in ["first/target", "store"] { let _ = fs::remove_dir_all(p.root.join(d)); }
        let env = [("RUSTC_WRAPPER", RAVUST), ("RAVUST_NEXT", next)];
        // Optimised crates of the project are what this tool leaves to the next one.
        let (code, said) = run(&p, "cargo", &["run", "--release", "--offline"], &env);
        assert!(code == 0 && said.contains("from the package"), "{next}\n{said}");
        assert_eq!(said.matches("rustc is called without it").count(), usize::from(!line.is_empty()), "{said}");
        assert!(said.contains(line), "{said}");
        // An error in the source stays one, and is said once.
        p.write("first/src/main.rs", "fn main() { println!(\"{}\", app::nothing()); }");
        let (code, said) = run(&p, "cargo", &["build", "--release", "--offline"], &env);
        assert!(code == 101 && said.matches("error[E0425]").count() == 1, "{next}\n{said}");
        p.write("first/src/main.rs", "fn main() { println!(\"{}\", app::text()); }");
    }
    assert!(calls(&p, "good") > 0 && calls(&p, "broken") > 0);
}

#[test]
fn tools_that_call_cargo_themselves() {
    let p = Place::new("tools");
    let on = [("RUSTC_WRAPPER", RAVUST)];
    let good = |what: &str, args: &[&str], env: &[(&str, &str)]| { let (code, said) = run(&p, "cargo", args, env); assert_eq!(code, 0, "{what}\n{said}"); said };
    good("build", &["build", "--offline"], &on);
    // What rust-analyzer starts, in the same folder, and clippy.
    for args in [&["check", "--offline", "--workspace", "--message-format=json-diagnostic-rendered-ansi", "--all-targets", "--keep-going"][..], &["clippy", "--offline"], &["test", "--offline"], &["doc", "--offline"]] { good(args[0], args, &on); }
    let workspace = wrapper(&p, "between", GOOD);
    good("a wrapper for the project's crates", &["build", "--offline"], &[on[0], ("RUSTC_WORKSPACE_WRAPPER", &workspace)]);
    // Another linker.
    let root = String::from_utf8(Command::new("rustc").args(["--print", "sysroot"]).output().unwrap().stdout).unwrap();
    let lld = Path::new(root.trim()).join("lib/rustlib/x86_64-pc-windows-msvc/bin/rust-lld.exe");
    for linker in ["rust-lld", lld.to_str().unwrap()] {
        p.write("first/.cargo/config.toml", &format!("[target.x86_64-pc-windows-msvc]\nlinker = '{linker}'\n"));
        let said = good(linker, &["run", "--offline"], &on);
        assert!(said.contains("from the package"));
        p.write("packages/dep/src/lib.rs", "pub fn text() -> &'static str { \"from the package, edited\" }");
        assert!(good(linker, &["run", "--offline"], &on).contains("edited"));
        p.write("packages/dep/src/lib.rs", "pub fn text() -> &'static str { \"from the package\" }");
    }
}
