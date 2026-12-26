//! Optimised programs in a second checkout: the same machine code as without the tool, whatever the profile says.
#![allow(clippy::unwrap_used, clippy::panic, clippy::expect_used)]
#![cfg(windows)]
mod place;

use object::{Object, ObjectSection};
use place::Place;
use std::fs;
use std::path::Path;

fn code(exe: &Path) -> Vec<u8> { let d = fs::read(exe).unwrap(); object::File::parse(&*d).unwrap().section_by_name(".text").unwrap().data().unwrap().to_vec() }

fn project(name: &str, profile: &str) -> Place {
    let p = Place::new(name);
    p.write("packages/dep/src/lib.rs", "pub fn text() -> &'static str { \"from the package\" }\n#[inline] pub fn twice(x: u64) -> u64 { x * 2 }\npub fn sum(v: &[u64]) -> u64 { v.iter().map(|x| x ^ 3).sum() }\n");
    for app in ["first", "second"] {
        p.write(&format!("{app}/Cargo.toml"), &format!("[package]\nname = \"app\"\nversion = \"1.0.0\"\nedition = \"2024\"\n[dependencies]\ndep = {{ path = \"../packages/dep\" }}\nown = {{ path = \"own\" }}\n[workspace]\n[profile.release]\n{profile}"));
        p.write(&format!("{app}/own/Cargo.toml"), "[package]\nname = \"own\"\nversion = \"1.0.0\"\nedition = \"2024\"\n[dependencies]\ndep = { path = \"../../packages/dep\" }\n");
        p.write(&format!("{app}/own/src/lib.rs"), OWN);
        p.write(&format!("{app}/src/main.rs"), "fn main() { let v: Vec<u64> = (0..std::env::args().count() as u64 * 9).collect(); println!(\"{} {} {}\", dep::text(), own::work(&v), std::panic::catch_unwind(|| own::name()).unwrap()); }");
    }
    p
}
const OWN: &str = "#[inline(never)] pub fn work(v: &[u64]) -> u64 { v.iter().map(|x| dep::twice(*x) + 1).sum::<u64>() + dep::sum(v) }\npub fn name() -> &'static str { file!() }\n";

/// With LTO the program itself is compiled in every folder (`linked` is false): rustc hands the linker libraries that it has changed for
/// this one program.
///
/// First and second folder, an edit in the second, and each time the program that cargo makes alone.
fn check(p: &Place, flags: &str, linked: bool) {
    let run = |app: &str, tool: bool| {
        let _ = fs::remove_file(p.root.join("log"));
        let mut c = p.command("cargo", app);
        c.args(["run", "--release", "--offline"]).env("RUSTFLAGS", flags).env("RAVUST_COLD_PACK", "0");
        if !tool { c.env_remove("RUSTC_WRAPPER").env("CARGO_BUILD_RUSTC_WRAPPER", "").env("CARGO_TARGET_DIR", p.root.join(app).join("plain")); }
        let o = c.output().unwrap();
        assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
        let exe = p.root.join(app).join(if tool { "target" } else { "plain" }).join("release/app.exe");
        (String::from_utf8_lossy(&o.stdout).trim().to_owned(), code(&exe), fs::read_to_string(p.root.join("log")).unwrap_or_default())
    };
    let same = |what: &str| { let (a, b) = (run("second", true), run("second", false)); assert!(a.0 == b.0 && a.1 == b.1, "{what}: other code\n{}\n{}\n{}", a.0, b.0, a.2); a.2 };
    run("first", true);
    let log = same("second checkout");
    assert!(log.contains("own lib: taken"), "{log}");
    assert_eq!(log.contains("app program: linked from kept objects"), linked, "{log}");
    // The body of a function that is not in the metadata: only with LTO does the program hold it itself.
    p.write("second/own/src/lib.rs", &OWN.replace("+ 1)", "+ 5)"));
    same("an edit");
    p.write("second/own/src/lib.rs", OWN);
    same("and back");
    let _ = fs::remove_dir_all(p.root.join("second/target"));
    p.write("second/own/src/lib.rs", &OWN.replace("+ 1)", "+ 7)"));
    same("another source in a new folder");
}

#[test]
fn ordinary() { check(&project("release", "debug = 1\n"), "", true); }
#[test]
fn thin_lto() { check(&project("release-thin", "lto = \"thin\"\n"), "", false); }
#[test]
fn fat_lto_one_unit() { check(&project("release-fat", "lto = \"fat\"\ncodegen-units = 1\nstrip = \"symbols\"\nopt-level = 3\n"), "", false); }
#[test]
fn for_this_processor() { check(&project("release-native", "codegen-units = 4\n"), "-Ctarget-cpu=native", true); }
