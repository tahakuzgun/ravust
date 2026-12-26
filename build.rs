//! Compiles the small program that lies in the place of build scripts (`src/stand_in.rs`). Its bytes become a part of the tool. When that does
//! not work they are empty, and the tool puts a copy of itself there.

use std::path::Path;
use std::process::Command;

fn main() {
    for f in ["build.rs", "src/stand_in.rs", "src/name.rs", "src/cold/behind.rs"] { println!("cargo::rerun-if-changed={f}"); }
    let var = |n: &str| std::env::var(n).unwrap_or_default();
    let to = Path::new(&var("OUT_DIR")).join("stand_in.exe");
    let options = ["--edition=2024", "--crate-name=stand_in", "--crate-type=bin", "-Copt-level=s", "-Clto=fat", "-Ccodegen-units=1", "-Cpanic=abort", "-Cstrip=symbols"];
    let made = var("CARGO_CFG_TARGET_OS") == "windows"
        && Command::new(var("RUSTC")).args(options).args(["--target", &var("TARGET"), "src/stand_in.rs", "-o"]).arg(&to).status().is_ok_and(|s| s.success());
    if !made && let Err(e) = std::fs::write(&to, b"") { println!("cargo::error=cannot write {}: {e}", to.display()); }
    libraries();
}

/// Cargo starts this program once for every crate. Windows would load the libraries below each time, and they bring the whole window system
/// with them, although only a search for Microsoft's compiler needs them. So they are loaded when somebody calls into them. This halves
/// what a start costs.
fn libraries() {
    let is = |name: &str, value: &str| std::env::var(name).is_ok_and(|v| v == value);
    if !is("CARGO_CFG_TARGET_OS", "windows") || !is("CARGO_CFG_TARGET_ENV", "msvc") { return; }
    for library in ["ole32", "oleaut32", "userenv", "advapi32"] { println!("cargo::rustc-link-arg-bins=/DELAYLOAD:{library}.dll"); }
    println!("cargo::rustc-link-arg-bins=delayimp.lib");
}
