//! Libraries that no argument of the linker names: the link must not be left out when one of them is another one.
#![cfg(windows)]
#![allow(clippy::unwrap_used, clippy::panic)]

use std::fs;
use std::path::Path;
use std::process::Command;

#[test]
fn a_library_that_no_argument_names() {
    let mut bad = Vec::new();
    // As `#pragma comment(lib, "..")` leaves it in an object of C.
    let asked = |lib: &str| format!("core::arch::global_asm!(\".section .drectve,\\\"yni\\\"\", \".ascii \\\" /DEFAULTLIB:{lib} \\\"\", \".text\");\n");
    for name in ["whole", "relative", "variable", "answers", "crate", "crate edited", "below", "package"] {
        let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("unseen-{}", name.replace(' ', "-")));
        let _ = fs::remove_dir_all(&root);
        let write = |file: &str, text: &str| { let f = root.join(file); std::thread::sleep(std::time::Duration::from_millis(20)); fs::create_dir_all(f.parent().unwrap()).unwrap(); fs::write(f, text).unwrap(); };
        let whole = root.join("libs/extra.lib").to_string_lossy().replace('\\', "/");
        let asm = match name { "whole" | "below" => asked(&whole), "relative" => asked("libs/extra.lib"), _ => String::new() };
        // The one that names it is not the program: a crate of the project, or a package. In two cases only a comment there is another one.
        let (below, edited) = (["crate", "crate edited", "below", "package"].contains(&name), ["crate edited", "below"].contains(&name));
        let at = if name == "package" { "vendor/dep" } else { "dep" };
        let needs = match name { "package" => "[dependencies]\ndep = \"0.1\"\n", _ if below => "[dependencies]\ndep = { path = \"dep\" }\n", _ => "" };
        write("Cargo.toml", &format!("[package]\nname = \"app\"\nversion = \"0.1.0\"\nedition = \"2024\"\n[workspace]\n{needs}"));
        let dep = |n: &str| {
            let calls = if name == "below" { "pub fn get() -> u32 { 0 }".to_owned() } else { format!("{}unsafe extern \"C\" {{ fn extra() -> u32; }}\npub fn get() -> u32 {{ unsafe {{ extra() }} }}", asked(&whole)) };
            write(&format!("{at}/src/lib.rs"), &format!("{calls} // {n}\n"));
        };
        if below { write(&format!("{at}/Cargo.toml"), "[package]\nname = \"dep\"\nversion = \"0.1.0\"\nedition = \"2024\"\n"); dep("100"); }
        if name == "package" {
            write("vendor/dep/.cargo-checksum.json", "{\"files\":{},\"package\":null}");
            write(".cargo/config.toml", "[source.crates-io]\nreplace-with = \"vendored\"\n[source.vendored]\ndirectory = \"vendor\"\n");
        }
        fs::create_dir_all(root.join("libs")).unwrap();
        let library = |n: &str| {
            write("extra.rs", &format!("#![no_std]\n#[unsafe(no_mangle)] pub extern \"C\" fn extra() -> u32 {{ {n} }}\n"));
            assert!(Command::new("rustc").args(["--edition=2024", "--crate-type=rlib", "--crate-name=extra", "-o", "libs/extra.lib", "extra.rs"]).current_dir(&root).status().unwrap().success());
        };
        if name == "variable" { write(".cargo/config.toml", &format!("[env]\nLINK = \"{whole}\"\n")); }
        if name == "answers" { write("more.rsp", &whole); write(".cargo/config.toml", &format!("[target.x86_64-pc-windows-msvc]\nrustflags = [\"-Clink-arg=@{}\"]\n", root.join("more.rsp").to_string_lossy().replace('\\', "/"))); }
        let main = |n: &str| {
            let (calls, get) = match name { "below" => (format!("{asm}unsafe extern \"C\" {{ fn extra() -> u32; }}\n"), "unsafe { extra() } + dep::get()"), _ if below => (String::new(), "dep::get()"), _ => (format!("{asm}unsafe extern \"C\" {{ fn extra() -> u32; }}\n"), "unsafe { extra() }") };
            write("src/main.rs", &format!("{calls}fn main() {{ println!(\"{{}}\", {get}); }} // {n}\n"));
        };
        library("100");
        main("100");
        let run = || {
            let o = Command::new(env!("CARGO")).args(["run", "--offline"]).current_dir(&root).env("CARGO_TARGET_DIR", root.join("with")).env("RUSTC_WRAPPER", env!("CARGO_BIN_EXE_ravust")).env("RAVUST_COLD_DIR", root.join("store")).env("RAVUST_COLD_PACK", "0").env("RAVUST_COLD_PACKAGES", root.join("vendor")).env_remove("RUSTFLAGS").output().unwrap();
            assert!(o.status.success(), "{name}: {}", String::from_utf8_lossy(&o.stderr));
            String::from_utf8_lossy(&o.stdout).trim().to_owned()
        };
        assert_eq!(run(), "100", "{name}");
        for n in ["200", "300"] {
            library(n);
            if edited { dep(n); } else { main(n); }
            let said = run();
            if said != n { bad.push(format!("{name}: {said} instead of {n}")); }
        }
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}
