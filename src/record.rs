//! What the compiler itself says about a crate. In an incremental build rustc keeps a hash of the result of every question it asked about
//! the source (`dep-graph.bin`), and beside its node "Metadata" stands which of these results went into the `.rmeta`. Two versions of a
//! crate with the same results have the same metadata, but for the places in the source and what is taken from the syntax tree itself. For
//! those two the text has to answer (`interface.rs`).
//!
//! The file is an internal format, so only the releases whose list of questions is known here are read, only as a whole, and only when it
//! says at its end what was found in it.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};

/// The release as rustc writes it into the file, and how many kinds of questions it counts there.
const RELEASE: (&str, usize) = ("1.101.0 (4fe83d837 2026-12-22)", 337);
/// Their names, in the order of their numbers.
const KINDS: &str = include_str!("record_kinds.txt");

/// Answers about places. The rules on lines see to them.
const PLACES: &[&str] = &["def_span", "def_ident_span", "source_span"];
/// The syntax tree and what name resolution hands over. Every edit changes them; what of them reaches the metadata, the text shows.
const TREE: &[&str] = &["hir_owner", "lower_to_hir", "hir_crate_items", "resolutions", "hir_attr_map"];
/// The first has no hash. It follows from `adt_def` and `type_of` of the fields, which have one. The second is the list of all bodies, and
/// what the metadata has of each of them is asked for by itself.
const FOLLOWS: &[&str] = &["params_in_repr", "mir_keys"];
/// Answers without a word about what an item is: a yes or no, and the names in an `impl`.
const NO_USE: &[&str] = &["cross_crate_inlinable", "associated_item_def_ids"];
/// Hash of the answer "a module" to `def_kind` and of "public" to `visibility`: both are the first of their list and nothing else.
const FIRST: [u8; 16] = 0x3809_4201_9dd8_a6fe_1379_3817_0a0c_cf21_u128.to_le_bytes();

/// What a question was asked about (for an item: hash of the crate, hash of its path), its kind, and the hash of the answer.
type Answer = ([u8; 16], u16, [u8; 16]);

/// One hash for everything the metadata says about an item. A large crate has 270 000 answers about 40 000 items.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Record {
    /// Hash of the crate the results belong to, as it stands in the metadata.
    of: [u8; 16],
    /// The lowest three bits of the hash say what kind of item it is.
    items: Vec<([u8; 16], u64)>,
    /// Where the constants and constant functions of `impl` blocks stand, by the hash of their path. One that a macro wrote can hold the line
    /// of its call without a word about it in any answer: the compiler asks for that place only when it works the value out.
    places: Vec<(u64, u64)>,
}
const PUBLIC_ITEM: u64 = 1;
const PRIVATE_ITEM: u64 = 2;
const MODULE_ITEM: u64 = 4;

fn number_of(name: &str) -> Option<u16> { KINDS.lines().position(|k| k == name).and_then(|n| u16::try_from(n).ok()) }
pub fn name_of(kind: u16) -> &'static str { KINDS.lines().nth(usize::from(kind)).unwrap_or("?") }

fn number(from: &mut &[u8]) -> Option<usize> {
    let mut n = 0usize;
    for i in 0..9 {
        let (b, rest) = from.split_first()?;
        *from = rest;
        n |= usize::from(b & 0x7f) << (7 * i);
        if b & 0x80 == 0 { return Some(n); }
    }
    None
}

/// A node: its head, how many bytes a pointer has, and the pointers to what was asked for its answer.
type Node<'a> = (&'a [u8], usize, &'a [u8]);
fn kind_of(n: &Node<'_>) -> u16 { u16::from_le_bytes([n.0[0], n.0[1]]) & 0x1ff }
fn about(n: &Node<'_>) -> [u8; 16] { let mut a = [0; 16]; a.copy_from_slice(&n.0[6..22]); a }
fn asked<'a>(n: &Node<'a>) -> impl Iterator<Item = usize> + use<'a> { n.2.chunks_exact(n.1).map(|e| e.iter().rev().fold(0usize, |n, b| n << 8 | usize::from(*b))) }

/// All questions of one compile.
struct Graph<'a> { nodes: Vec<Node<'a>>, metadata: usize }
/// What a pointer points at. `None`: nothing, so the file is damaged.
fn at<'g, 'a>(g: &'g Graph<'a>, e: usize) -> Option<&'g Node<'a>> { g.nodes.get(e).filter(|n| !n.0.is_empty()) }

/// Reads the whole file. `None`: not one that is known, or anything in it does not fit.
fn read(file: &[u8]) -> Option<Graph<'_>> {
    let rest = file.strip_prefix(b"RSIC")?.get(2..)?;
    let (length, rest) = rest.split_first()?;
    let rest = rest.strip_prefix(RELEASE.0.as_bytes()).filter(|_| usize::from(*length) == RELEASE.0.len())?;
    let body = rest.get(8..)?.strip_suffix(b"rust-end-file")?;
    let (body, totals) = body.split_at_checked(body.len().checked_sub(24)?)?;
    let total = |i: usize| Some(usize::try_from(u64::from_le_bytes(totals.get(i * 8..i * 8 + 8)?.try_into().ok()?)).ok()?);
    let (highest, nodes, edges) = (total(0)?, total(1)?, total(2)?);
    // Every node is longer than that.
    if nodes > body.len() / 38 || highest > body.len() { return None; }
    let metadata = number_of("Metadata")?;
    let mut at: Vec<Node<'_>> = vec![(&[], 1, &[]); highest];
    let mut counts = vec![0usize; RELEASE.1];
    let (mut left, mut seen, mut wanted) = (body, 0usize, None::<usize>);
    for _ in 0..nodes {
        let (head, more) = left.split_at_checked(38)?;
        left = more;
        let bits = u16::from_le_bytes([head[0], head[1]]);
        let (kind, width) = (bits & 0x1ff, usize::from(bits >> 9 & 3) + 1);
        let count = match bits >> 11 { 0 => number(&mut left)?, n => usize::from(n) - 1 };
        let (list, more) = left.split_at_checked(count.checked_mul(width)?)?;
        left = more;
        let index = u32::from_le_bytes(head[2..6].try_into().ok()?) as usize;
        *at.get_mut(index).filter(|p| p.0.is_empty())? = (head, width, list);
        *counts.get_mut(usize::from(kind))? += 1;
        seen += count;
        if kind == metadata && wanted.replace(index).is_some() { return None; }
    }
    for c in counts { if number(&mut left)? != c { return None; } }
    // How many sessions the file has seen.
    number(&mut left)?;
    if !left.is_empty() || seen != edges { return None; }
    Some(Graph { nodes: at, metadata: wanted? })
}

fn numbers(lists: &[&[&str]]) -> Option<HashSet<u16>> { lists.iter().flat_map(|l| l.iter()).map(|n| number_of(n)).collect() }

impl Graph<'_> {
    fn answers(&self) -> Option<Vec<Answer>> {
        let skipped = numbers(&[PLACES, TREE, FOLLOWS])?;
        let mut answers = Vec::new();
        for e in asked(&self.nodes[self.metadata]) {
            let node = at(self, e)?;
            let kind = kind_of(node);
            if skipped.contains(&kind) { continue; }
            let answer: [u8; 16] = node.0[22..38].try_into().ok()?;
            // Without a hash nobody can say that it is the same.
            if answer == [0; 16] { return None; }
            answers.push((about(node), kind, answer));
        }
        answers.sort_unstable();
        Some(answers)
    }

    /// See [`Record`].
    fn places(&self, families: &HashMap<u64, (u64, u8)>) -> Option<Vec<(u64, u64)>> {
        let [value, sig, span, source] = [number_of("mir_for_ctfe")?, number_of("fn_sig")?, number_of("def_span")?, number_of("source_span")?];
        let (mut worked_out, mut functions, mut spans) = (HashSet::new(), HashSet::new(), HashMap::<u64, Vec<u8>>::new());
        for e in asked(&self.nodes[self.metadata]) {
            let node = at(self, e)?;
            let (kind, item) = (kind_of(node), local(&about(node)));
            if kind == value { worked_out.insert(item); }
            if kind == sig { functions.insert(item); }
            if kind == span || kind == source { let s = spans.entry(item).or_default(); s.extend(kind.to_le_bytes()); s.extend(&node.0[22..38]); }
        }
        // What stands in a function that is not constant is nobody's business outside.
        let in_impl = |mut item: u64| loop {
            let Some((around, kind)) = families.get(&item) else { return false };
            if *kind == IMPL { return true; }
            if functions.contains(around) && !worked_out.contains(around) { return false; }
            item = *around;
        };
        let mut places = worked_out.iter().filter(|i| in_impl(**i)).map(|i| Some((*i, crate::objects::hash64(spans.get(i)?)))).collect::<Option<Vec<_>>>()?;
        places.sort_unstable();
        Some(places)
    }

    /// Does anything in the metadata about an item of `from` rest on one of `hidden`? It is followed through what the metadata does not
    /// have itself; what it has is asked in its turn. Lists of the whole crate (about nothing, or about its root) have to be the same and are not
    /// followed.
    fn leads_to(&self, hidden: &dyn Fn(&[u8; 16]) -> bool, from: &dyn Fn(&[u8; 16]) -> bool, root: u64) -> Option<bool> {
        let whole = |a: &[u8; 16]| *a == [0; 16] || local(a) == root;
        let not = numbers(&[PLACES, TREE, FOLLOWS, NO_USE])?;
        let mut seen = vec![false; self.nodes.len()];
        let mut left = Vec::new();
        for e in asked(&self.nodes[self.metadata]) {
            let n = at(self, e)?;
            seen[e] = true;
            let a = about(n);
            if !not.contains(&kind_of(n)) && !whole(&a) && from(&a) { left.push(e); }
        }
        while let Some(n) = left.pop() {
            for e in asked(&self.nodes[n]) {
                let a = about(at(self, e)?);
                if whole(&a) { continue; }
                if hidden(&a) { return Some(true); }
                if !std::mem::replace(&mut seen[e], true) { left.push(e); }
            }
        }
        Some(false)
    }
}

/// The end of a session folder's name: the hash of the crate, in 36 digits, as rustc writes it.
fn digits(of: [u8; 16]) -> String {
    let mut n = u128::from_le_bytes(of);
    let mut out = [b'0'; 25];
    for d in out.iter_mut().rev() { *d = b"0123456789abcdefghijklmnopqrstuvwxyz"[(n % 36) as usize]; n /= 36; }
    String::from_utf8_lossy(&out).into_owned()
}

/// The record of the compile that wrote this metadata. `incremental`: rustc's folder for this crate and others of the profile.
/// A session that did not end well has another name, and the name of one that did ends with the hash of the crate.
pub fn of(incremental: &Path, crate_name: &str, meta: &[u8]) -> Option<Record> {
    let file = file(incremental, crate_name, meta)?;
    let graph = read(&file)?;
    Some(Record { places: graph.places(&crate::meta::families(meta)?)?, ..Record::new(crate::meta::hash(meta)?, &graph.answers()?) })
}

fn file(incremental: &Path, crate_name: &str, meta: &[u8]) -> Option<Vec<u8>> {
    let of = crate::meta::hash(meta)?;
    let end = format!("-{}", digits(of));
    let mut found: Vec<PathBuf> = Vec::new();
    for unit in std::fs::read_dir(incremental).ok()?.filter_map(Result::ok).filter(|e| e.file_name().to_string_lossy().rsplit_once('-').is_some_and(|(n, _)| n == crate_name)) {
        found.extend(std::fs::read_dir(unit.path()).ok()?.filter_map(Result::ok).filter(|e| { let n = e.file_name().to_string_lossy().into_owned(); n.starts_with("s-") && n.ends_with(&end) }).map(|e| e.path()));
    }
    // The same crate by two calls (`check` and `build`): which one was it?
    let [one] = &found[..] else { return None };
    std::fs::read(one.join("dep-graph.bin")).ok()
}

/// Lies in the folder of a crate beside the metadata it belongs to.
pub const FILE: &str = "record";

/// Lies beside metadata that came from the store.
pub fn beside(meta: &Path) -> PathBuf { meta.with_extension("rmeta.record") }

const MARK: &[u8] = b"ravust record 2\n";

impl Record {
    fn new(of: [u8; 16], answers: &[Answer]) -> Self {
        let (def_kind, visibility) = (number_of("def_kind"), number_of("visibility"));
        let mut bytes = Vec::new();
        let items = answers.chunk_by(|a, b| a.0 == b.0).map(|about| {
            bytes.clear();
            for (_, kind, answer) in about { bytes.extend(kind.to_le_bytes()); bytes.extend(answer); }
            let is = |kind: Option<u16>| about.iter().find(|a| Some(a.1) == kind).map(|a| a.2 == FIRST);
            let seen = match is(visibility) { None => 0, Some(true) => PUBLIC_ITEM, Some(false) => PRIVATE_ITEM };
            (about[0].0, crate::objects::hash64(&bytes) & !7 | seen | if is(def_kind) == Some(true) { MODULE_ITEM } else { 0 })
        }).collect();
        Self { of, items, places: Vec::new() }
    }

    pub fn to_bytes(&self) -> Vec<u8> {
        let mut out = [MARK, &self.of].concat();
        out.extend((self.places.len() as u64).to_le_bytes());
        for (item, place) in &self.places { out.extend(item.to_le_bytes()); out.extend(place.to_le_bytes()); }
        for (about, answers) in &self.items { out.extend(about); out.extend(answers.to_le_bytes()); }
        let end = crate::objects::hash64(&out);
        out.extend(end.to_le_bytes());
        out
    }

    /// The same record for metadata that got another hash.
    pub fn with_hash(mut bytes: Vec<u8>, hash: &[u8; 16]) -> Option<Vec<u8>> {
        let end = bytes.len().checked_sub(8)?;
        if !bytes.starts_with(MARK) || crate::objects::hash64(&bytes[..end]).to_le_bytes() != bytes[end..] { return None; }
        bytes.get_mut(MARK.len()..MARK.len() + 16)?.copy_from_slice(hash);
        let new = crate::objects::hash64(&bytes[..end]);
        bytes[end..].copy_from_slice(&new.to_le_bytes());
        Some(bytes)
    }

    /// `meta`: the metadata it has to belong to.
    pub fn from_bytes(bytes: &[u8], meta: &[u8]) -> Option<Self> {
        let (body, end) = bytes.split_last_chunk::<8>()?;
        if crate::objects::hash64(body) != u64::from_le_bytes(*end) { return None; }
        let (of, rest) = body.strip_prefix(MARK)?.split_first_chunk::<16>()?;
        if crate::meta::hash(meta)? != *of { return None; }
        let (count, rest) = rest.split_first_chunk::<8>()?;
        let (places, rest) = rest.split_at_checked(usize::try_from(u64::from_le_bytes(*count)).ok()?.checked_mul(16)?)?;
        let word = |b: &[u8]| Some(u64::from_le_bytes(b.try_into().ok()?));
        let places = places.chunks_exact(16).map(|p| Some((word(&p[..8])?, word(&p[8..])?))).collect::<Option<_>>()?;
        let (items, rest) = rest.as_chunks::<24>();
        if !rest.is_empty() || items.is_empty() { return None; }
        let items = items.iter().map(|i| Some((i[..16].try_into().ok()?, u64::from_le_bytes(i[16..].try_into().ok()?)))).collect::<Option<_>>()?;
        Some(Self { of: *of, items, places })
    }

    /// Is a public macro in here that the text does not have as such in a module? Another macro has made it.
    fn has_other_macros(&self, families: &HashMap<u64, (u64, u8)>, macros: &[&str]) -> bool {
        const MACRO: u8 = 7;
        let modules: HashSet<u64> = self.items.iter().filter(|i| i.1 & MODULE_ITEM != 0).map(|i| local(&i.0)).collect();
        self.items.iter().filter(|i| i.1 & PRIVATE_ITEM == 0).map(|i| local(&i.0)).any(|m| families.get(&m).is_some_and(|(around, kind)| {
            let is = |n: &&str| crate::meta::path(*around, &[&[MACRO], n.as_bytes(), &[0xff, 0, 0, 0, 0]].concat()) == m;
            *kind == MACRO && !(modules.contains(around) && macros.iter().any(is))
        }))
    }

    /// The items about which the metadata says something else now. A `use` that came or went is none of them: about it nothing is said, and
    /// what it means to others is said about them. Whether it hands something out, the text shows.
    fn changed(&self, new: &Self) -> HashSet<[u8; 16]> {
        if self.items == new.items { return HashSet::new(); }
        let (old, now): (HashMap<_, _>, HashMap<_, _>) = (self.items.iter().copied().collect(), new.items.iter().copied().collect());
        let mut other: HashSet<[u8; 16]> = old.iter().filter(|(k, v)| now.get(*k) != Some(v)).map(|(k, _)| *k).chain(now.keys().filter(|k| !old.contains_key(*k)).copied()).collect();
        for parent in old.keys().chain(now.keys()) {
            // They are counted from nought in every module and body. The one of the standard library in the root is not among the answers.
            let mut missing = 0;
            for n in 0u32.. {
                let mut import = *parent;
                import[8..].copy_from_slice(&path_of_import(&parent[8..], n).to_le_bytes());
                match (old.contains_key(&import), now.contains_key(&import)) { (false, false) => { missing += 1; if missing > 1 { break; } } (true, true) => {} _ => { other.remove(&import); } }
            }
        }
        other
    }
}

/// Did something change that an `impl` in a body says or rests on? Such an `impl` counts everywhere, and when a macro wrote it, the text does
/// not show it. `None`: not known.
pub fn bodies_differ(old: &Record, before: &[u8], after: &[u8], incremental: &Path, crate_name: &str) -> Option<bool> {
    // An `impl` that is around the item and does not stand in a module.
    let in_body = |mut item: u64, r: &HashMap<u64, u64>, f: &HashMap<u64, (u64, u8)>| loop {
        let Some((around, kind)) = f.get(&item) else { return false };
        if *kind == IMPL { return r.get(around).is_none_or(|k| k & MODULE_ITEM == 0); }
        item = *around;
    };
    let families = [crate::meta::families(before)?, crate::meta::families(after)?];
    let kinds = |r: &Record| r.items.iter().map(|i| (local(&i.0), i.1 & 7)).collect::<HashMap<_, _>>();
    let file = file(incremental, crate_name, after)?;
    let graph = read(&file)?;
    let new = Record::new(crate::meta::hash(after)?, &graph.answers()?);
    let sides = [(kinds(old), &families[0]), (kinds(&new), &families[1])];
    if !sides.iter().any(|(r, f)| f.keys().any(|i| in_body(*i, r, f))) { return Some(false); }
    let places: HashSet<_> = graph.places(sides[1].1)?.into_iter().collect();
    let before: HashSet<_> = old.places.iter().copied().collect();
    if places.symmetric_difference(&before).any(|p| sides.iter().any(|(r, f)| in_body(p.0, r, f))) { return Some(true); }
    let changed = old.changed(&new);
    if changed.iter().any(|c| sides.iter().any(|(r, f)| in_body(local(c), r, f))) { return Some(true); }
    let root = root_of(sides[1].1)?;
    graph.leads_to(&|a| changed.contains(a), &|a| in_body(local(a), &sides[1].0, sides[1].1), root)
}

fn root_of(families: &HashMap<u64, (u64, u8)>) -> Option<u64> { families.values().map(|f| f.0).find(|a| !families.contains_key(a)) }

/// How the metadata of a new compile differs from that of the kept one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Difference {
    /// In nothing but places and what is taken from the syntax tree.
    None,
    /// Only in what it says about private items that nothing else in it needs.
    Hidden,
    Seen,
}

/// `old`: the record kept with the metadata `before`. `after`: metadata that has just been written, with rustc's folder for this crate.
/// `macros`: names of the exported macros the text has. No answer shows the text of one, so there must not be another.
pub fn compare(old: &Record, before: &[u8], after: &[u8], incremental: &Path, crate_name: &str, macros: &[&str]) -> Option<Difference> {
    let file = file(incremental, crate_name, after)?;
    let graph = read(&file)?;
    let new = Record::new(crate::meta::hash(after)?, &graph.answers()?);
    let now = crate::meta::families(after)?;
    if new.has_other_macros(&now, macros) { return Some(Difference::Seen); }
    let changed = old.changed(&new);
    if changed.is_empty() { return Some(Difference::None); }
    let sides = [(old, crate::meta::families(before)?), (&new, now)].map(|(r, f)| (r.items.iter().map(|i| (local(&i.0), i.1 & 7)).collect::<HashMap<_, _>>(), f));
    // The private item around each of them, on both sides where it is there.
    let mut roots = HashSet::new();
    for c in changed.iter().map(local) {
        let mut found = 0;
        for (kinds, families) in &sides {
            if !families.contains_key(&c) { continue; }
            match hidden_root(c, kinds, families) { Some(r) => { roots.insert(r); found += 1; } None => return Some(Difference::Seen) }
        }
        if found == 0 { return Some(Difference::Seen); }
    }
    let families = &sides[1].1;
    let hidden = |about: &[u8; 16]| { let mut c = local(about); loop { if roots.contains(&c) { return true; } match families.get(&c) { Some(f) => c = f.0, None => return false } } };
    Some(if graph.leads_to(&hidden, &|a| !hidden(a), root_of(families)?)? { Difference::Seen } else { Difference::Hidden })
}

fn local(about: &[u8; 16]) -> u64 { about[8..].iter().rev().fold(0, |a, b| a << 8 | u64::from(*b)) }

/// The private item that this one is or stands in: one of a module, or a function or constant of an `impl`. `None`: others can name it, or
/// there is an `impl` in between, which counts everywhere.
const IMPL: u8 = 1;
fn hidden_root(mut item: u64, kinds: &HashMap<u64, u64>, families: &HashMap<u64, (u64, u8)>) -> Option<u64> {
    const TYPE: u8 = 5;
    const VALUE: u8 = 6;
    loop {
        // The root has nothing around itself.
        let (around, kind) = *families.get(&item)?;
        let is = kinds.get(&item).copied().unwrap_or_default();
        if kind == IMPL || is & MODULE_ITEM != 0 { return None; }
        let in_module = kinds.get(&around).is_some_and(|k| k & MODULE_ITEM != 0);
        let in_impl = families.get(&around).is_some_and(|f| f.1 == IMPL) && kind == VALUE;
        if is & PRIVATE_ITEM != 0 && matches!(kind, TYPE | VALUE) && (in_module || in_impl) { return Some(item); }
        item = around;
    }
}

/// Hash of the path of the `n`th `use` in an item.
fn path_of_import(parent: &[u8], n: u32) -> u64 {
    let n = n.to_le_bytes();
    crate::meta::path(parent.iter().rev().fold(0u64, |a, b| a << 8 | u64::from(*b)), &[3, n[0], n[1], n[2], n[3]])
}

/// The questions with another answer: kind, and whether it changed, came or went.
fn differences(old: &[Answer], new: &[Answer]) -> Vec<String> {
    let map = |a: &[Answer]| a.iter().map(|(about, kind, answer)| ((*about, *kind), *answer)).collect::<BTreeMap<_, _>>();
    let (old, new) = (map(old), map(new));
    let mut out: Vec<String> = old.iter().filter_map(|(k, v)| match new.get(k) { Some(n) if n == v => None, Some(_) => Some(format!("{} changed", name_of(k.1))), None => Some(format!("{} gone", name_of(k.1))) }).collect();
    out.extend(new.keys().filter(|k| !old.contains_key(*k)).map(|k| format!("{} new", name_of(k.1))));
    out.sort();
    out.dedup();
    out
}

/// `ravust record <incremental folder> <crate name> <rmeta>..`: how long reading takes, and what differs between two of them.
pub fn trial(args: &[std::ffi::OsString]) {
    let mut before: Option<(Vec<Answer>, Record, Vec<u8>)> = None;
    for three in args.chunks_exact(3) {
        let Ok(meta) = std::fs::read(&three[2]) else { println!("no metadata"); return };
        let start = std::time::Instant::now();
        let Some(a) = file(Path::new(&three[0]), &three[1].to_string_lossy(), &meta).and_then(|f| read(&f)?.answers()) else { println!("no record"); continue };
        let read = start.elapsed();
        let r = Record::new(crate::meta::hash(&meta).unwrap_or_default(), &a);
        let bytes = r.to_bytes();
        let same = Record::from_bytes(&bytes, &meta).as_ref() == Some(&r);
        let start2 = std::time::Instant::now();
        let families = crate::meta::families(&meta).map_or(0, |f| f.len());
        println!("{families} definitions read in {:.1} ms", start2.elapsed().as_secs_f64() * 1e3);
        println!("{} answers about {} items, {} bytes, read in {:.1} ms, written and read back ({same}) in {:.1} ms", a.len(), r.items.len(), bytes.len(), read.as_secs_f64() * 1e3, (start.elapsed() - read).as_secs_f64() * 1e3);
        if let Some((b, old, m)) = before {
            let start = std::time::Instant::now();
            println!("  {:?} in {:.1} ms: {}", compare(&old, &m, &meta, Path::new(&three[0]), &three[1].to_string_lossy(), &std::env::var("MACROS").unwrap_or_default().split(',').collect::<Vec<_>>()), start.elapsed().as_secs_f64() * 1e3, differences(&b, &a).join(", "));
        }
        before = Some((a, r, meta));
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn record(items: &[([u8; 16], u64)]) -> Record { let mut items = items.to_vec(); items.sort_unstable(); Record { of: [7; 16], items, places: vec![(3, 4)] } }
    fn meta(of: u8) -> Vec<u8> { [b"rust\0\0\0\x0c", &[0; 16][..], &[of; 16]].concat() }

    #[test]
    fn only_an_import_may_come_or_go() {
        let root = [5; 16];
        let import = |parent: [u8; 16], n| { let mut k = parent; k[8..].copy_from_slice(&path_of_import(&parent[8..], n).to_le_bytes()); k };
        let a = record(&[(root, 1), ([0; 16], 2), (import(root, 0), 3)]);
        let same = |a: &Record, b: &Record| a.changed(b).is_empty();
        assert!(same(&a, &a) && same(&a, &record(&[(root, 1), ([0; 16], 2), (import(root, 0), 3), (import(root, 1), 3)])) && same(&record(&[(root, 1)]), &record(&[(root, 1), (import(root, 1), 3)])) && same(&a, &record(&[(root, 1), ([0; 16], 2)])));
        assert!(!same(&a, &record(&[(root, 9), ([0; 16], 2), (import(root, 0), 3)])), "an answer changed");
        assert!(!same(&a, &record(&[(root, 1), ([0; 16], 2), (import(root, 0), 3), ([6; 16], 3)])), "another item came");
        assert!(!same(&a, &record(&[(root, 1), (import(root, 0), 3)])), "one went");
    }

    #[test]
    fn a_damaged_or_foreign_file_is_no_record() {
        let r = record(&[([5; 16], 1), ([6; 16], 2)]);
        let bytes = r.to_bytes();
        assert_eq!(Record::from_bytes(&bytes, &meta(7)), Some(r));
        assert_eq!(Record::from_bytes(&bytes, &meta(8)), None, "of other metadata");
        for i in 0..bytes.len() { let mut b = bytes.clone(); b[i] ^= 1; assert_eq!(Record::from_bytes(&b, &meta(7)), None, "{i}"); assert_eq!(Record::from_bytes(&bytes[..i], &meta(7)), None, "{i}"); }
    }

    /// A file with one node "Metadata" that points at the other ones.
    fn graph(release: &str, answers: &[(&str, u8, [u8; 16])], twice: bool) -> Vec<u8> {
        let mut f = [b"RSIC\0\0", &[release.len() as u8][..], release.as_bytes(), &[0; 8]].concat();
        let mut counts = vec![0u8; RELEASE.1];
        let mut node = |kind: &str, index: u32, about: u8, answer: [u8; 16], edges: &[u8]| {
            let k = number_of(kind).unwrap();
            counts[usize::from(k)] += 1;
            f.extend((k | (edges.len() as u16 + 1) << 11).to_le_bytes());
            f.extend(index.to_le_bytes());
            f.extend([about; 16]);
            f.extend(answer);
            f.extend(edges);
        };
        for (i, (kind, about, answer)) in answers.iter().enumerate() { node(kind, i as u32, *about, *answer, &[]); }
        let all: Vec<u8> = (0..answers.len() as u8).collect();
        let last = answers.len() as u32;
        node("Metadata", last, 0, [1; 16], &all);
        if twice { node("Metadata", last + 1, 1, [1; 16], &all); }
        let nodes = u64::from(last) + 1 + u64::from(twice);
        f.extend(counts);
        f.push(1);
        for n in [nodes, nodes, answers.len() as u64 * (1 + u64::from(twice))] { f.extend(n.to_le_bytes()); }
        f.extend(b"rust-end-file");
        f
    }

    #[test]
    fn reads_the_file_whole_or_not_at_all() {
        let some = [("fn_sig", 3, [1; 16]), ("def_span", 3, [2; 16]), ("hir_owner", 3, [2; 16]), (FOLLOWS[0], 3, [0; 16]), ("type_of", 2, [4; 16])];
        let good = graph(RELEASE.0, &some, false);
        let kinds: Vec<&str> = read(&good).unwrap().answers().unwrap().iter().map(|a| name_of(a.1)).collect();
        assert_eq!(kinds, ["type_of", "fn_sig"], "without places and the tree");
        assert_eq!(KINDS.lines().count(), RELEASE.1);
        assert!(read(&graph("1.101.0 (000000000 2026-12-22)", &some, false)).is_none() && read(&graph("1.102.0-nightly", &some, false)).is_none(), "another compiler");
        assert!(read(&graph(RELEASE.0, &some, true)).is_none(), "two lists");
        assert!(read(&graph(RELEASE.0, &[("fn_sig", 3, [0; 16])], false)).unwrap().answers().is_none(), "an answer without a hash");
        for cut in 0..good.len() { assert!(read(&good[..cut]).is_none(), "{cut}"); }
        assert!(read(&[&good[..good.len() - 13], b"\0", &good[good.len() - 13..]].concat()).is_none(), "something more in it");
    }
}
