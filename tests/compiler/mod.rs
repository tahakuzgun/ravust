//! What the tests have to know about the compiler they run with.
#![allow(clippy::unwrap_used)]

/// Does the tool leave the crates above an edit as they are with this compiler? It does so only with the releases in `src/meta.rs`; with any
/// other one it says so and compiles them.
pub fn keeps() -> bool {
    let known = include_str!("../../src/meta.rs").lines().find_map(|l| l.strip_prefix("const TESTED: std::ops::RangeInclusive<u32> = ")).unwrap();
    let (from, to) = known.trim_end_matches(';').split_once("..=").unwrap();
    let said = String::from_utf8(std::process::Command::new("rustc").arg("-V").output().unwrap().stdout).unwrap();
    let minor: u32 = said.split('.').nth(1).unwrap().parse().unwrap();
    (from.parse().unwrap()..=to.parse().unwrap()).contains(&minor)
}
