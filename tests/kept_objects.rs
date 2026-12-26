//! Programs that are linked from the objects in the store.
#![allow(clippy::unwrap_used)]
#![cfg(windows)]
mod small;

use small::Project;
use std::fs;
use std::path::{Path, PathBuf};

fn files(dir: &Path, name: &str) -> Vec<PathBuf> {
    fs::read_dir(dir).into_iter().flatten().map(|e| e.unwrap().path()).flat_map(|p| if p.is_dir() { files(&p, name) } else if p.file_name().unwrap() == name { vec![p] } else { Vec::new() }).collect()
}

/// The linker cannot do its work with what the store has. Then rustc makes the program, and the build does not fail.
#[test]
fn a_failed_link_is_followed_by_the_compiler() {
    let p = Project::new("kept_objects", "a", "pub fn n() -> u32 { 7 }\n", "pub fn show() -> u32 { base::n() }\n", &[]);
    p.build(true);
    p.clean();
    let (said, log) = p.build(true);
    assert!(said == "7" && log.contains("app Linked: linked from kept objects"), "the example does not use the store:\n{log}");
    // The same length, so that the entry looks whole.
    let records = files(&p.store, "link.json");
    assert!(!records.is_empty());
    for r in records {
        let text = fs::read_to_string(&r).unwrap();
        assert!(text.contains("link.exe"), "{text}");
        fs::remove_file(&r).unwrap();
        fs::write(&r, text.replace("link.exe", "lonk.exe")).unwrap();
    }
    p.clean();
    let (said, log) = p.build(true);
    assert!(said == "7" && log.contains("app Linked: compiled"), "{said}\n{log}");
    // And the next edit finds everything in order.
    p.change("base/src/lib.rs", "7", "8");
    assert_eq!(p.build(true).0, "8");
}

/// A macro whose value comes from somewhere else, in the program itself and in a library. Somebody saves the source again to get the new
/// value, and it has to stay the new one when the target folder is deleted.
#[test]
fn the_store_has_what_a_macro_said_last() {
    let mac = "extern crate proc_macro;\n#[proc_macro] pub fn look(_: proc_macro::TokenStream) -> proc_macro::TokenStream { std::fs::read_to_string(format!(\"{}/../../elsewhere.txt\", std::env::var(\"CARGO_MANIFEST_DIR\").unwrap())).unwrap().trim().parse().unwrap() }\n";
    for (name, source, other) in [("said last lib", "base/src/lib.rs", "pub fn n() -> u32 { mac::look!() }\n"), ("said last app", "app/src/main.rs", "fn main() { println!(\"{}\", mac::look!()); }\n")] {
        let on = |c: &'static str, l: &[&str]| small::toml(c, l, "");
        let p = Project::new(name, "a", "pub fn n() -> u32 { 0 }\n", "pub fn show() -> u32 { base::n() }\n", &[
            ("mac/Cargo.toml", &small::toml("mac", &[], "[lib]\nproc-macro = true")), ("mac/src/lib.rs", mac),
            ("base/Cargo.toml", &on("base", &["mac"])), ("app/Cargo.toml", &on("app", &["middle", "mac"])), (source, other), ("../elsewhere.txt", "1"),
        ]);
        assert_eq!(p.build(true).0, "1", "{name}");
        p.write("../elsewhere.txt", "2");
        p.write(source, other);
        assert_eq!(p.build(true).0, "2", "{name}, saved again");
        p.clean();
        let (said, log) = p.build(true);
        assert_eq!(said, "2", "{name}, after the target folder was deleted\n{log}");
    }
}

/// rustc with this tool as its linker, as in a build. `folder` is where the tool keeps what it knows about the crate.
fn link_by_hand(name: &str, folder: &dyn Fn(&Path) -> PathBuf) {
    let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(&root).unwrap();
    fs::write(root.join("main.rs"), "fn main() { println!(\"linked\"); }\n").unwrap();
    let o = std::process::Command::new("rustc").args(["main.rs", "-Cdebuginfo=0", "-o", "main.exe"]).arg(format!("-Clinker={}", env!("CARGO_BIN_EXE_ravust")))
        .current_dir(&root).env("RAVUST_LINK_DIR", folder(&root)).env("RAVUST_LINKER", "").output().unwrap();
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    let said = std::process::Command::new(root.join("main.exe")).output().unwrap();
    assert_eq!(String::from_utf8_lossy(&said.stdout).trim(), "linked");
}

/// `link.exe` does not open an argument file whose name has more than 260 letters.
#[test]
fn a_crate_folder_with_a_long_name() {
    link_by_hand("long", &|root| {
        let mut d = root.to_path_buf();
        while d.as_os_str().len() < 270 { d.push("a-folder-with-a-long-name"); }
        fs::create_dir_all(&d).unwrap();
        d
    });
}

/// The same as in `src/objects.rs`: it gives the argument file its name.
fn hash64(b: &[u8]) -> u64 {
    // FNV-1a with a final mix; collisions only cost a rebuild that was not needed or are caught by the linker.
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    for c in b.chunks(8) {
        let mut w = [0u8; 8];
        w[..c.len()].copy_from_slice(c);
        h = (h ^ u64::from_le_bytes(w) ^ (c.len() as u64) << 56).wrapping_mul(0x9e37_79b9_7f4a_7c15);
        h ^= h >> 32;
    }
    h
}

/// The tool cannot write its own files. The build goes on as if it were not there.
#[test]
fn no_place_for_the_arguments() {
    let blocked = std::cell::RefCell::new(PathBuf::new());
    link_by_hand("no place", &|root| {
        // In TEMP a folder has the name of the file, and the other place lies below a file.
        let dir = root.join("main.rs").join("below-a-file");
        *blocked.borrow_mut() = std::env::temp_dir().join(format!("ravust-link-{:016x}.rsp", hash64(dir.to_string_lossy().as_bytes())));
        fs::create_dir_all(&*blocked.borrow()).unwrap();
        dir
    });
    fs::remove_dir(&*blocked.borrow()).unwrap();
}
