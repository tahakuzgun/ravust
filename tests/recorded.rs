//! Edits for which the compiler's own record says "the same", or that reach others by a way it does not name.
#![allow(clippy::unwrap_used, clippy::panic, clippy::expect_used)]

mod small;
use small::{Project, toml};

const LIB: &str = "base/src/lib.rs";
const VAL: &str = "pub fn show() -> String { base::val!().to_string() }";

/// Name, library, crate above, other files, the edit, what is said before and after.
type Case<'a> = (&'a str, &'a str, &'a str, &'a [(&'a str, &'a str)], (&'a str, &'a str, &'a str), [&'a str; 2]);

fn all(cases: &[Case<'_>]) {
    let mut bad = Vec::new();
    for (name, base, middle, files, (file, from, to), [before, after]) in cases {
        let p = Project::new(&format!("recorded, {name}"), "a", base, middle, files);
        p.says(before, &mut bad, &format!("{name}, first"));
        p.change(file, from, to);
        p.says(after, &mut bad, name);
        // And once more, against what was kept.
        p.change(file, to, from);
        p.says(before, &mut bad, &format!("{name}, back"));
    }
    assert!(bad.is_empty(), "{} are wrong\n{}", bad.len(), bad.join("\n"));
}

/// An exported macro is no question of the compiler. A macro can write one into a body, and a derive beside its type.
#[test]
fn exported_macros_that_a_macro_writes() {
    let derive = "extern crate proc_macro; use proc_macro::{TokenStream, TokenTree};\n#[proc_macro_derive(Val, attributes(value))] pub fn val(t: TokenStream) -> TokenStream {\n fn find(t: TokenStream) -> Option<String> { let mut named = false; for t in t { match t { TokenTree::Group(g) => { if named { return Some(g.stream().to_string()); } if let Some(f) = find(g.stream()) { return Some(f); } } TokenTree::Ident(i) => named = i.to_string() == \"value\", _ => {} } } None }\n format!(\"#[macro_export] macro_rules! val {{ () => {{ {} }} }}\", find(t).unwrap()).parse().unwrap() }\n";
    let foreign = "#[macro_export] macro_rules! make { ($v:expr) => { #[macro_export] macro_rules! val { () => { $v } } } }\n";
    let other: &[(&str, &str)] = &[("base/Cargo.toml", &toml("base", &["other"], "")), ("other/Cargo.toml", &toml("other", &[], "")), ("other/src/lib.rs", foreign)];
    all(&[
        ("own macro in a body", "macro_rules! m { ($v:expr) => { #[macro_export] macro_rules! val { () => { $v } } } }\npub fn a() { m!(4); }\n", VAL, &[], (LIB, "m!(4)", "m!(5)"), ["4", "5"]),
        ("foreign macro in a body", "pub fn a() { other::make!(4); }\n", VAL, other, (LIB, "make!(4)", "make!(5)"), ["4", "5"]),
        ("derive", "#[derive(mac::Val)] #[value(4)] pub struct S;\n", VAL, &[("base/Cargo.toml", &toml("base", &["mac"], "")), ("mac/Cargo.toml", &toml("mac", &[], "[lib]\nproc-macro = true")), ("mac/src/lib.rs", derive)], (LIB, "value(4)", "value(5)"), ["4", "5"]),
    ]);
}

/// A private function names a library for the first time. What was linked before does not have it.
#[test]
fn a_private_item_uses_a_library_for_the_first_time() {
    let other: &[(&str, &str)] = &[("base/Cargo.toml", &toml("base", &["other"], "")), ("other/Cargo.toml", &toml("other", &[], "")), ("other/src/lib.rs", "pub struct O(pub u32); pub fn five() -> O { O(5) }\n")];
    all(&[
        ("first use", "pub fn a() -> u32 { p(1) }\nfn p(x: u32) -> u32 { x }\n", "pub fn show() -> String { base::a().to_string() }", other, (LIB, "fn p(x: u32) -> u32 { x }", "fn p(_: u64) -> u32 { q(other::five()) }\nfn q(o: other::O) -> u32 { o.0 }"), ["1", "5"]),
        ("first use in a body", "pub fn a() -> u32 { 1 }\n", "pub fn show() -> String { base::a().to_string() }", other, (LIB, "{ 1 }", "{ other::five().0 }"), ["1", "5"]),
    ]);
}

/// The order of the methods of a private trait decides what a call through `dyn` in generic code reaches.
#[test]
fn private_items_that_others_compile_in() {
    let macros = "mod k { macro_rules! w { () => { 1 } } pub(crate) use w; } mod l { macro_rules! w { () => { 2 } } pub(crate) use w; } use k::w; ";
    let show = "pub fn show() -> String { base::g(1u8).to_string() }";
    all(&[
        ("order in a private trait", "trait H { fn a(&self) -> u32; fn b(&self) -> u32; }\nstruct Q; impl H for Q { fn a(&self) -> u32 { 1 } fn b(&self) -> u32 { 2 } }\nfn q() -> Box<dyn H> { Box::new(Q) }\npub fn g<T>(_: T) -> u32 { q().a() }\n", show, &[], (LIB, "fn a(&self) -> u32; fn b(&self) -> u32;", "fn b(&self) -> u32; fn z(&self) -> u32 { 9 } fn a(&self) -> u32;"), ["1", "1"]),
        ("constant by a private trait", "trait H { const N: u32; }\npub struct S; impl H for S { const N: u32 = K; }\nconst K: u32 = 1;\npub fn g<T>(_: T) -> u32 { <S as H>::N }\n", show, &[], (LIB, "K: u32 = 1", "K: u32 = 2"), ["1", "2"]),
        ("method by another macro of the same name", &format!("{macros}trait H {{ fn n(&self) -> u32; }} impl<T> H for T {{ fn n(&self) -> u32 {{ w!() }} }}\npub fn g<T>(t: T) -> u32 {{ t.n() }}\n"), show, &[], (LIB, "use k::w;", "use l::w;"), ["1", "2"]),
        ("private field type of a private type", "struct Q(u8, u32); struct P { q: Q }\nfn p() -> P { P { q: Q(1, 7) } }\npub fn g<T>(_: T) -> u32 { p().q.1 }\n", show, &[], (LIB, "struct Q(u8, u32); struct P { q: Q }\nfn p() -> P { P { q: Q(1, 7) } }", "struct Q(u64, u32); struct P { z: u64, q: Q }\nfn p() -> P { P { z: 3, q: Q(1, 8) } }"), ["7", "8"]),
        ("private function that generic code calls", "pub fn g<T>(_: T) -> u32 { p(3, 4) }\nfn p(a: u32, b: u32) -> u32 { a * 10 + b }\n", show, &[], (LIB, "fn p(a: u32, b: u32) -> u32", "fn p(b: u32, a: u32) -> u32"), ["34", "43"]),
    ]);
}
