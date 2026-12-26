//! A library that stands in `Cargo.toml` and is used by nobody yet, and then the first use of it in a place that no crate above sees.
#![allow(clippy::unwrap_used, clippy::panic, clippy::expect_used)]

mod small;
use small::{Project, toml};

const LIB: &str = "base/src/lib.rs";
const SHOW: &str = "pub fn show() -> String { base::a().to_string() }";

/// Was linked from the old list, and failed (LNK2019).
#[test]
fn a_library_is_linked_from_its_first_use_on() {
    let files: &[(&str, &str)] = &[("base/Cargo.toml", &toml("base", &["other", "mac"], "")), ("other/Cargo.toml", &toml("other", &["deep"], "")), ("other/src/lib.rs", "pub struct O(pub u32); pub fn five() -> O { O(deep::four() + 1) }\n"),
        ("deep/Cargo.toml", &toml("deep", &[], "")), ("deep/src/lib.rs", "pub fn four() -> u32 { 4 }\n"), ("mac/Cargo.toml", &toml("mac", &[], "[lib]\nproc-macro = true")),
        ("mac/src/lib.rs", "extern crate proc_macro; use proc_macro::TokenStream;\n#[proc_macro] pub fn seven(_: TokenStream) -> TokenStream { \"7\".parse().unwrap() }\n")];
    let mut bad = Vec::new();
    for (name, from, to, after) in [
        ("in a public function", "pub fn a() -> u32 { 1 }", "pub fn a() -> u32 { other::five().0 }", "5"),
        ("in a private function", "fn p() -> u32 { 2 }", "fn p() -> u32 { other::five().0 } fn a_new_one(o: other::O) -> u32 { o.0 }", "1"),
        ("with lines that move", "\npub fn g<T>", "\n\npub fn n() { other::five(); }\npub fn g<T>", "1"),
        ("of a macro", "pub fn a() -> u32 { 1 }", "pub fn a() -> u32 { mac::seven!() }", "7"),
        // The linker gets the name of a native library from the metadata, too.
        ("of a native library", "pub fn a() -> u32 { 1 }", "pub fn a() -> u32 { #[link(name = \"winmm\")] unsafe extern \"system\" { fn timeGetTime() -> u32; } if unsafe { timeGetTime() } == 0 { 8 } else { 9 } }", "9"),
        ("of a native library, by a private block", "fn p() -> u32 { 2 }", "#[link(name = \"winmm\")] unsafe extern \"system\" { fn timeGetTime() -> u32; } fn p() -> u32 { unsafe { timeGetTime() } }", "1"),
    ] {
        if cfg!(not(windows)) && name.contains("native") { continue; }
        let p = Project::new(&format!("first use {name}"), "a", "pub fn a() -> u32 { 1 }\nfn p() -> u32 { 2 }\npub fn b() -> u32 { p() }\npub fn g<T>(_: T) -> u32 { 3 }\n", &format!("{SHOW}\npub fn other() -> u32 {{ base::b() + base::g(1) }}"), files);
        p.says("1", &mut bad, &format!("{name}, first"));
        p.change(LIB, from, to);
        if !p.succeeds(true) { bad.push(format!("{name}: the build fails")); continue; }
        p.says(after, &mut bad, name);
    }
    assert!(bad.is_empty(), "{} are wrong\n{}", bad.len(), bad.join("\n"));
}
