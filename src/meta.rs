//! The few bytes of a `.rmeta` file this tool looks at. Only for the versions of the format it knows.

use std::collections::{BTreeMap, BTreeSet, HashMap};

/// `METADATA_HEADER` of rustc 1.100 and of 1.101, then in both two positions of eight bytes, then the crate hash.
const HEADERS: [&[u8]; 2] = [b"rust\0\0\0\x0b", b"rust\0\0\0\x0c"];
const HASH: std::ops::Range<usize> = 24..40;

/// Releases of rustc 1.x this tool was tested with (`tests/same_program.rs`). What it leaves out rests on how the compiler
/// works inside, so with any other one, nightlies included, all dependents are compiled.
const TESTED: std::ops::RangeInclusive<u32> = 100..=101;

/// The release that wrote this file, if it is a finished one: rustc puts its version into every file.
fn release(meta: &[u8]) -> Option<u32> {
    let at = memchr::memmem::find(meta, b"rustc 1.")?;
    let text: String = meta[at + 8..].iter().take(40).map(|b| char::from(*b)).collect();
    let mut parts = text.split(' ').next().unwrap_or_default().split('.');
    let minor = parts.next()?.parse().ok()?;
    (parts.next().is_some_and(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit())) && parts.next().is_none()).then_some(minor)
}

/// Was this metadata written by a compiler this tool knows?
pub fn tested(meta: &[u8]) -> bool { release(meta).is_some_and(|m| TESTED.contains(&m)) }

/// The hash by which other crates refer to this one.
pub fn hash(meta: &[u8]) -> Option<[u8; 16]> { if !HEADERS.iter().any(|h| meta.starts_with(h)) { return None; } meta.get(HASH)?.try_into().ok() }

/// Table from the hash of every definition's path to its number, as rustc wrote it.
///
/// Other crates store the numbers. Two versions of a crate with the same table can take each other's place as far as the
/// numbers are concerned. Release 1.101 writes what it defines late in a list of its own behind the table; the second value is that list.
fn definitions(meta: &[u8]) -> Option<(&[u8], BTreeMap<[u8; 8], u32>)> {
    let mut at = memchr::memmem::find_iter(meta, b"ODHT");
    let start = at.next()?;
    // Seen twice, it could be anything.
    if at.next().is_some() { return None; }
    let h = meta.get(start..start + 32)?;
    // Sizes of a slot's mark, key, value, and of this header; then the number of entries and slots; then the version.
    if h[4..8] != [1, 8, 4, 32] || h[24..28] != [0, 0, 0, 2] { return None; }
    let slots = usize::try_from(u64::from_le_bytes(h[16..24].try_into().ok()?)).ok()?;
    if !slots.is_power_of_two() { return None; }
    // The marks are followed by a copy of the first 16.
    let end = start + 32 + slots.checked_mul(13)? + 16;
    let table = meta.get(start..end)?;
    // rustc writes the length in front of the table.
    let length = written(table.len());
    if !meta[..start].ends_with(&length) { return None; }
    let mut late = BTreeMap::new();
    if release(meta)? == 101 {
        let entries = u32::try_from(u64::from_le_bytes(h[8..16].try_into().ok()?)).ok()?;
        let mut rest = &meta[end..];
        let count = number(&mut rest)?;
        for _ in 0..count {
            let (hash, more) = rest.split_first_chunk::<8>()?;
            rest = more;
            late.insert(*hash, number(&mut rest)?);
        }
        // Their numbers go on where the table ends. If not, this is not that list.
        let numbers: BTreeSet<u32> = late.values().copied().collect();
        if !numbers.iter().copied().eq(entries..entries.checked_add(count)?) { return None; }
    }
    Some((table, late))
}

fn written(mut n: usize) -> Vec<u8> {
    let mut l = Vec::new();
    while n > 0x7f { l.push((n & 0x7f) as u8 | 0x80); n >>= 7; }
    l.push(n as u8);
    l
}

/// A number in seven bits a byte, the lowest first.
fn number(from: &mut &[u8]) -> Option<u32> {
    let mut n = 0u32;
    for i in 0..5 {
        let (b, rest) = from.split_first()?;
        *from = rest;
        n |= u32::from(b & 0x7f).checked_shl(7 * i)?;
        if b & 0x80 == 0 { return Some(n); }
    }
    None
}

/// Of every definition, by the hash of its path: the hash of the one around it and what it is (`DefPathData`), as release 1.101 writes them.
///
/// The list has no mark, so it is looked for by its first entry, and it counts only when every entry in it has the hash that the table says.
/// A few names stand in a list of the compiler and cannot be checked; what comes after them can.
pub fn families(meta: &[u8]) -> Option<HashMap<u64, (u64, u8)>> {
    if release(meta)? != 101 { return None; }
    let (table, late) = definitions(meta)?;
    let slots = (table.len() - 32 - 16) / 13;
    let (entries, marks) = table.get(32..)?.split_at_checked(slots * 12)?;
    let mut hashes: BTreeMap<u32, u64> = late.into_iter().map(|(h, n)| (n, u64::from_le_bytes(h))).collect();
    for (e, _) in entries.chunks_exact(12).zip(marks).filter(|(_, m)| **m & 0x80 == 0) { hashes.insert(u32::from_le_bytes(e[8..12].try_into().ok()?), u64::from_le_bytes(e[..8].try_into().ok()?)); }
    let count = u32::try_from(hashes.len()).ok()?;
    if !hashes.keys().copied().eq(0..count) { return None; }
    let hashes: Vec<u64> = hashes.into_values().collect();
    let mut found = memchr::memmem::find_iter(meta, &[0, 0, 0, 1, 0]).filter_map(|at| family(meta, at, &hashes));
    let one = found.next()?;
    found.next().is_none().then_some(one)
}

fn family(meta: &[u8], at: usize, hashes: &[u64]) -> Option<HashMap<u64, (u64, u8)>> {
    let mut left = meta.get(at..)?;
    let byte = |left: &mut &[u8]| { let (b, rest) = left.split_first()?; *left = rest; Some(*b) };
    // Most places that look like the first entry end at the second one.
    let mut out = Vec::new();
    for (i, hash) in hashes.iter().enumerate() {
        let around = match byte(&mut left)? { 0 if i == 0 => None, 1 if i > 0 => Some(number(&mut left)? as usize), _ => return None };
        let kind = byte(&mut left)?;
        let mut text = vec![kind];
        let mut known = true;
        // Types, values, macros, lifetimes and two kinds the compiler makes have a name.
        if matches!(kind, 5..=8 | 14 | 15) {
            let mut name = |from: &mut &[u8]| { let length = number(from)? as usize; let (n, rest) = from.split_at_checked(length)?; *from = rest; text.extend(n); text.push(0xff); Some(()) };
            match byte(&mut left)? {
                0 => { name(&mut left)?; if byte(&mut left)? != 0xc1 { return None; } }
                1 => { let mut there = meta.get(number(&mut left)? as usize..)?; name(&mut there)?; }
                2 => { number(&mut left)?; known = false; }
                _ => return None,
            }
        }
        text.extend(number(&mut left)?.to_le_bytes());
        let Some(around) = around else { continue };
        // The one around it stands before it, or was made late.
        let around = *hashes.get(around)?;
        if known && path(around, &text) != *hash { return None; }
        out.push((*hash, (around, kind)));
    }
    Some(out.into_iter().collect())
}

/// Hash of the path of a definition, as rustc makes it (`DefKey::compute_stable_hash`): SipHash-1-3 with 128 bits, of which the first half
/// counts, over the hash of the definition around it and what tells it from the others in there: kind, name, number.
pub fn path(around: u64, what: &[u8]) -> u64 {
    let mut v = [0x736f_6d65_7073_6575_u64, 0x646f_7261_6e64_6f6d ^ 0xee, 0x6c79_6765_6e65_7261, 0x7465_6462_7974_6573];
    let round = |v: &mut [u64; 4]| {
        v[0] = v[0].wrapping_add(v[1]); v[2] = v[2].wrapping_add(v[3]);
        v[1] = v[1].rotate_left(13) ^ v[0]; v[3] = v[3].rotate_left(16) ^ v[2];
        v[0] = v[0].rotate_left(32);
        v[2] = v[2].wrapping_add(v[1]); v[0] = v[0].wrapping_add(v[3]);
        v[1] = v[1].rotate_left(17) ^ v[2]; v[3] = v[3].rotate_left(21) ^ v[0];
        v[2] = v[2].rotate_left(32);
    };
    let mut take = |m: u64| { v[3] ^= m; round(&mut v); v[0] ^= m; };
    take(around);
    let (words, rest) = what.as_chunks::<8>();
    for w in words { take(u64::from_le_bytes(*w)); }
    let mut last = [0; 8];
    last[..rest.len()].copy_from_slice(rest);
    last[7] = (what.len() + 8) as u8;
    take(u64::from_le_bytes(last));
    v[2] ^= 0xee;
    for _ in 0..3 { round(&mut v); }
    v[0] ^ v[1] ^ v[2] ^ v[3]
}

pub fn same_definitions(a: &[u8], b: &[u8]) -> bool { hash(a).is_some() && hash(b).is_some() && a[..8] == b[..8] && release(a) == release(b) && definitions(a).zip(definitions(b)).is_some_and(|(a, b)| a == b) }

pub fn mentions(meta: &[u8], hash: &[u8; 16]) -> bool { memchr::memmem::find(meta, hash).is_some() }

/// The same for a word.
pub fn names(meta: &[u8], word: &str) -> bool { memchr::memmem::find(meta, word.as_bytes()).is_some() }

/// Those of these words that stand in it as a word of their own. The length in front of a name is no letter as long as it has fewer than 48, and longer
/// ones count as found.
pub fn words(meta: &[u8], wanted: &BTreeSet<String>) -> BTreeSet<String> {
    let wanted: HashMap<&[u8], &String> = wanted.iter().map(|w| (w.as_bytes(), w)).collect();
    let is_letter = |b: &u8| b.is_ascii_alphanumeric() || *b == b'_';
    // Every crate above waits for the answer, and nothing else runs meanwhile.
    let (mut parts, mut rest) = (Vec::new(), meta);
    while !rest.is_empty() {
        let end = rest.iter().skip(meta.len() / 32 + 1).position(|b| !is_letter(b)).map_or(rest.len(), |n| n + meta.len() / 32 + 1);
        let (part, more) = rest.split_at(end);
        parts.push(part);
        rest = more;
    }
    let found = crate::state::for_each(&parts, |p| p.split(|b| !is_letter(b)).filter_map(|w| wanted.get(w).copied()).collect::<BTreeSet<_>>());
    found.into_iter().flatten().chain(wanted.values().copied().filter(|w| w.len() >= 48 || !w.is_ascii())).cloned().collect()
}

/// In which order the names of the source files appear: the order of their numbers.
pub fn order(meta: &[u8], files: &[&str]) -> Vec<usize> {
    let mut at: Vec<(usize, usize)> = files.iter().enumerate().flat_map(|(i, f)| memchr::memmem::find_iter(meta, f.as_bytes()).map(move |p| (p, i)).collect::<Vec<_>>()).collect();
    at.sort_unstable();
    at.into_iter().map(|(_, i)| i).collect()
}

/// Replaces every mention of one crate hash by another.
pub fn replace(meta: &mut [u8], from: &[u8; 16], to: &[u8; 16]) {
    let at: Vec<usize> = memchr::memmem::find_iter(meta, from).collect();
    for i in at { meta[i..i + 16].copy_from_slice(to); }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    fn sample(number: u8) -> Vec<u8> {
        let mut m = [HEADERS[0], &[7; 16][..], &[number; 16][..], b"rustc 1.100.1 (x"].concat();
        m.extend([&[100][..], b"ODHT", &[1, 8, 4, 32], &3u64.to_le_bytes(), &4u64.to_le_bytes(), &[0, 0, 0, 2, 0xb7, 0xde, 0, 0], &[number / 10; 4 * 13 + 16], b"end"].concat());
        m
    }
    #[test]
    fn finds_hash_and_table() {
        let (a, b, c) = (sample(1), sample(2), sample(30));
        assert_eq!(hash(&a), Some([1; 16]));
        assert!(same_definitions(&a, &b) && !same_definitions(&a, &c));
        assert_eq!(hash(&a[1..]), None);
        for version in [0x0c, 0x0d] {
            let mut other = b.clone();
            other[7] = version;
            assert!(!same_definitions(&a, &other), "another version of the format");
            assert_eq!(hash(&other).is_some(), version == 0x0c, "one that nobody knows");
        }
        assert!(!same_definitions(&a[..a.len() - 10], &a[..a.len() - 10]), "a table that is cut off");
    }
    /// Release 1.101: three in the table, then a list of its own.
    #[test]
    fn definitions_made_late() {
        let sample = |late: &[(u8, u8)], count: u8| {
            let mut m = [HEADERS[1], &[7; 32][..], b"rustc 1.101.0 (x"].concat();
            m.extend([&[100][..], b"ODHT", &[1, 8, 4, 32], &3u64.to_le_bytes(), &4u64.to_le_bytes(), &[0, 0, 0, 2, 0xb7, 0xde, 0, 0], &[0; 4 * 13 + 16], &[count]].concat());
            for (hash, number) in late { m.extend([*hash; 8]); m.push(*number); }
            m
        };
        let a = sample(&[(5, 3), (6, 4)], 2);
        assert!(same_definitions(&a, &sample(&[(6, 4), (5, 3)], 2)), "in another order");
        assert!(!same_definitions(&a, &sample(&[(5, 4), (6, 3)], 2)), "other numbers");
        assert!(!same_definitions(&a, &sample(&[(5, 3), (7, 4)], 2)) && !same_definitions(&a, &sample(&[(5, 3)], 1)), "others");
        assert!(same_definitions(&sample(&[], 0), &sample(&[], 0)));
        for broken in [sample(&[(5, 3), (6, 4)], 3), sample(&[(5, 3), (6, 5)], 2), sample(&[(5, 3), (6, 3)], 2), sample(&[(5, 1), (6, 2)], 2)] { assert!(!same_definitions(&broken, &broken), "cannot be read"); }
    }

    /// The real thing, with the compiler that runs these tests.
    #[test]
    fn definitions_of_this_compiler() {
        let dir = std::env::temp_dir().join(format!("ravust-definitions-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let base = "pub trait T { fn f(&self) -> impl Iterator<Item = u32>; }\npub async fn g() -> u32 { 3 }\npub static A: &&u32 = &&7;\n";
        let make = |text: &str| {
            std::fs::write(dir.join("a.rs"), text).unwrap();
            let o = std::process::Command::new("rustc").args(["--edition=2024", "--crate-type=lib", "--emit=metadata", "-Copt-level=0", "a.rs", "-o", "a.rmeta"]).current_dir(&dir).output().unwrap();
            assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
            std::fs::read(dir.join("a.rmeta")).unwrap()
        };
        let a = make(base);
        if tested(&a) {
            assert_eq!(definitions(&a).unwrap().1.is_empty(), release(&a) != Some(101), "the example has definitions that are made late");
            assert!(same_definitions(&a, &make(&base.replace("{ 3 }", "{ 4 }"))));
            for more in ["pub trait U { fn k(&self) -> impl Copy; }", "pub async fn h() -> u32 { g().await }", "pub static B: &&&u32 = &&&9;", "pub static A2: &[&str] = &[\"x\"];"] { assert!(!same_definitions(&a, &make(&format!("{base}{more}\n"))), "{more}"); }
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn only_tested_compilers() {
        for v in ["1.100.1 (20ddd0171 2026-11-25)", "1.101.0 (4fe83d837 2026-12-22)"] { assert!(tested(format!("rust\0..rustc {v}").as_bytes()), "{v}"); }
        for v in ["1.99.1 (x", "1.102.0 (x", "1.101.0-nightly (x", "1.100.0-nightly (x", "1.100.0-beta.2 (x", "1.10.0 (x", "2.0.0 (x", ""] { assert!(!tested(format!("rust\0..rustc {v}").as_bytes()), "{v}"); }
    }
    #[test]
    fn order_of_files() { assert_eq!(order(b"..b.rs..a.rs..c.rs", &["a.rs", "b.rs", "none.rs"]), [1, 0]); }
    #[test]
    fn replaces_a_hash() {
        let mut m = [b"abc".as_slice(), &[5; 16], b"def", &[5; 16]].concat();
        replace(&mut m, &[5; 16], &[6; 16]);
        assert!(mentions(&m, &[6; 16]) && !mentions(&m, &[5; 16]) && m.len() == 38);
    }
}
