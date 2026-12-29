//! rustc keeps its state for the crate that is compiled, and takes answers of the crates below for unchanged by their hash. Here it checks
//! every one of them (`-Zincremental-verify-ich`), not one of 32 as usual, and stops when an answer is another one.
#![allow(clippy::unwrap_used, clippy::panic, clippy::expect_used)]

mod small;
use small::Project;

const PARTS: &str = "pub const MOST: u64 = 5;\npub fn plain(x: &[u8]) -> bool { x.is_empty() }\npub enum Bad { A, B(u8) }\n";
const WIDE: &str = "pub fn wide<T: Into<usize>>(t: T) -> usize { let n = t.into(); assert!(n < 100); n }\n";
const APP: &str = "use middle::*;\nfn main() { println!(\"{} {}\", show(3), plain(&[])); }\n";

fn project(name: &str, folder: &str, base: &str, middle: &str, more: &[(&str, &str)]) -> Project {
    let files: Vec<_> = [("app/src/main.rs", APP)].into_iter().chain(more.iter().copied()).collect();
    let mut p = Project::new(&format!("state above, {name}"), folder, base, middle, &files);
    p.env = vec![("RUSTC_BOOTSTRAP", "1".into()), ("RUSTFLAGS", "-Zincremental-verify-ich".into())];
    p
}

fn right(p: &Project, what: &str) -> String {
    let (with, log) = p.build(true);
    assert_eq!(with, p.build(false).0, "{what}: {log}");
    log
}

/// Lines move below a crate that is kept, and one of the names it hands on stands behind them.
#[test]
fn a_name_that_is_handed_on_moves() {
    let base = format!("// top\n{PARTS}{WIDE}");
    for (name, middle) in [("lines within", "pub use base::*;\npub fn show(n: u8) -> usize { base::wide(n) }\n"), ("no lines within", "pub use base::*;\npub fn show(n: u8) -> usize { n.into() }\n")] {
        let p = project(name, "a", &base, middle, &[]);
        right(&p, "at first");
        for more in ["// top\n// more", "// top\n// more\n// more"] {
            p.change("base/src/lib.rs", "// top", more);
            right(&p, "after the lines moved");
            // Now the program is compiled with the state of before.
            p.write("app/src/main.rs", &APP.replace("show(3)", &format!("show({})", 3 + more.len())));
            right(&p, "after an edit above");
        }
        p.write("base/src/lib.rs", &base);
        p.write("app/src/main.rs", &APP.replace("show(3)", "show(50)"));
        right(&p, "after going back below");
    }
}

/// The first edit in a new folder: what the store gave says that its source files lie in the folder where it was made.
#[test]
#[cfg_attr(not(windows), ignore = "not switched on there yet")]
fn the_folder_of_the_library_below_changes() {
    let (base, parts, wide) = ("pub mod parts;\npub mod wide;\npub use wide::wide;\n", PARTS, format!("pub fn quiet(n: usize) -> usize {{\n    n + 1\n}}\n{WIDE}"));
    let files = [("base/src/parts.rs", parts), ("base/src/wide.rs", &*wide)];
    for (name, middle) in [("folder", "pub use base::parts::*;\npub fn show(n: u8) -> usize { base::wide(n) }\n"), ("folder, no lines within", "pub use base::parts::*;\npub fn show(n: u8) -> usize { n.into() }\n")] {
        right(&project(name, "a", base, middle, &files), "the first folder");
        let p = project(name, "b", base, middle, &files);
        let log = right(&p, "a new folder");
        assert!(!log.contains("base Lib: compiled"), "the example shows nothing: {log}");
        // The program came from the store too. This makes rustc's state for it.
        p.write("app/src/main.rs", &APP.replace("show(3)", "show(5)"));
        right(&p, "an edit of the program");
        p.change("base/src/wide.rs", "    n + 1\n", "    if n == 77 { return 0; }\n    n + 1\n");
        p.write("app/src/main.rs", &APP.replace("show(3)", "show(4)"));
        let log = right(&p, "the first edit there");
        assert!(log.contains("middle Lib: kept"), "the example shows nothing: {log}");
    }
}
