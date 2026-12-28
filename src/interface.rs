//! What of a source file can reach another crate?
//!
//! A dependent crate never sees the body of an ordinary function: it calls it by symbol name. It does see the body when
//! the function is generic, `const`, `async`, `#[inline]`, a trait default method, or returns `impl Trait`. This module
//! hashes a file with the invisible bodies left out. Whatever is not understood stays in the hash, so a doubt costs a
//! rebuild and never a wrong program.

use crate::lines::BARRED;
use proc_macro2::{Delimiter, TokenStream, TokenTree};
use crate::world::World;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::ops::Range;
use syn::spanned::Spanned;
use syn::visit::{self, Visit};

/// Bump when the rules change: old state is then ignored.
pub const RULES: u32 = 23;

/// What one source file shows. Items that are private stand apart: they count only when visible code names them, and
/// that is decided for the whole crate in [`Shown::of`].
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Facts {
    core: Part,
    private: Vec<Private>,
    /// Holds visible code (bodies, macros) in which a method call could be resolved differently after a new import.
    code: bool,
    /// First words of the imports with a star. One that leads into this crate brings private names along.
    globs: BTreeSet<String>,
    /// The visible source without what the compiler's own record answers for (`Frame`), and the doc comments in it.
    frame: String,
    frame_docs: String,
    /// A macro that is not known stands in a body nobody sees. What it writes there can be an `impl`, which everybody sees.
    body_calls: bool,
    /// The places of these calls: such a macro can write the number of its line, too. Apart stand the macros of this crate, by name, because
    /// only `writers` among them can write something that is seen outside.
    body_at: u32,
    body_own: Vec<(u32, u32)>,
    /// Macros defined here whose text is an expression whatever they get, and all the others.
    plain_macros: BTreeSet<u32>,
    writers: BTreeSet<u32>,
    /// Modules with `pub use ..::*`, as text, or `*` when a macro may write one anywhere. A name there takes the place of one that came
    /// through the star, also when it is private, and gives it back when it goes.
    open: BTreeSet<String>,
    /// Inline modules, by name.
    inline: BTreeSet<String>,
    /// Names of the types and of the traits defined here, wherever they stand.
    pub types: BTreeSet<String>,
    pub traits: BTreeSet<String>,
    pub macros: Exported,
    /// The whole text. It counts when another file takes this one in as a text (`include_str!`).
    text: String,
    /// Modules declared here that lie in other files.
    outer: BTreeSet<String>,
}

/// Macros other crates can call. Their metadata points into the text of such a macro by file and byte.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Exported {
    /// Hash over the place of every token, for each macro.
    pub places: Vec<u32>,
    /// Names of those that are written as such and always there.
    pub names: Vec<String>,
    /// One is made by another macro. Then the pointer goes through a numbered expansion of this crate.
    pub nested: bool,
}

/// Says that an imported path (`a::b::Name`) is a type and not a trait. `false`: not known.
pub type IsType<'a> = &'a dyn Fn(&str) -> bool;

/// A piece of visible code.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
struct Place {
    first: u32,
    last: u32,
    /// Hash over line and column of every token, and the same with lines that count from the first one.
    hash: u32,
    form: u32,
    /// Its lines can be in machine code in a way that no table shows.
    hides: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
struct Part {
    tokens: String,
    places: Vec<Place>,
    /// Visible functions whose body only reaches crates that compile the function themselves: first line, last line, hash.
    soft: Vec<(u32, u32, String)>,
    /// Doc comments. Only `cargo doc` can show them in another crate.
    docs: String,
    /// Names it uses, except those behind a dot and those a `fn` defines.
    words: Vec<u32>,
    /// Names behind a dot: methods and fields.
    methods: Vec<u32>,
    /// Words in strings. `#[serde(with = "module")]` calls functions of a module that are named nowhere.
    quoted: Vec<u32>,
    /// Calls a macro, derive or attribute whose expansion is not known. It could name anything here and ask for its place.
    unknown: bool,
    /// A macro defined here asks for the place of its call, or a constant for that of its caller.
    asks: bool,
    /// Places of macro calls outside of functions that leave lines in a dependent, and of every token the compiler evaluates.
    calls_at: u32,
    all_at: u32,
    /// The same for what a macro of this crate gets inside of a function, and whether one here hands something on to a macro that is not known.
    own_at: u32,
    hands_on: bool,
    /// `include!` stands here.
    includes: bool,
    /// Files whose text a constant takes in, by name; 0 when the name is not in the call.
    texts: Vec<u32>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
struct Private { /** Its module lets a star out, and it is no method. */ in_open: bool, /** The modules and the `impl` around it: the same text elsewhere is another item. */ within: String, name: u32, method: bool, modules: Vec<u32>, part: Part, /** The path, when it could be a trait. */ maybe_trait: Option<String> }

/// The visible part of every file of a crate.
#[derive(Debug, PartialEq, Eq)]
pub struct Shown(BTreeMap<String, One>, /** Every name visible code uses. */ HashSet<u32>);

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct One {
    /// All pieces of the file by their text: the core under an empty name, private items under their own.
    pieces: BTreeMap<String, Piece>,
    /// Private items that count, and those of them that could change the meaning of visible code by being added: always, or
    /// only if that code used the name before.
    counted: BTreeSet<String>,
    /// Names of private items beside a star that leads out.
    in_open: BTreeSet<String>,
    /// Why each of them counts, and the hash of its name. Only for `coverage`.
    why: BTreeMap<String, (&'static str, u32)>,
    always: BTreeMap<String, Option<u32>>,
    docs: String,
    /// `Facts::frame` and `Facts::frame_docs`.
    frame: (String, String),
    macros: Exported,
    /// The whole text, when some file takes it in as such.
    text: Option<String>,
    /// Whether places count although no trace of them is left in a dependent: of macro calls, of everything, of calls of this crate's own macros.
    places: (bool, bool, bool),
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Piece { count: usize, calls_at: u32, all_at: u32, own_at: u32, tokens: String, places: Vec<Place>, soft: Vec<(u32, u32, String)> }

/// Lines (first, last) of the old source, by file.
pub type Lines = BTreeMap<String, Vec<(u32, u32)>>;

/// What an edit means for other crates.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Change {
    /// The file in which something changed that every dependent may see.
    pub hard: Option<String>,
    /// Functions with another body that dependents may have compiled into themselves.
    pub bodies: Lines,
    /// Visible code that now stands at another place.
    pub moved: Lines,
    /// An exported macro stands at another place.
    pub macros_moved: bool,
}

impl Piece {
    /// Does a place count here that is another one in `new`?
    fn stands_elsewhere(&self, new: &Self, places: (bool, bool, bool)) -> bool { places.0 && self.calls_at != new.calls_at || places.1 && self.all_at != new.all_at || places.2 && self.own_at != new.own_at }
}

impl Shown {
    pub fn of(files: &BTreeMap<String, Facts>, is_type: IsType<'_>) -> Self {
        let mut seen: BTreeMap<&String, Seen> = files.iter().map(|(n, f)| { let mut s = Seen::default(); s.add(&f.core); (n, s) }).collect();
        let mut all = Seen::default();
        for f in files.values() { all.add(&f.core); }
        // Macros that glue names together may name anything.
        let glue = ["paste", "concat_idents", "seq"].iter().any(|w| all.words.contains(&word(w)));
        // With a star import from inside the crate a private name can be used where nothing points to its module.
        let modules: HashSet<String> = files.keys().map(|f| module_name(f).to_owned()).chain(files.values().flat_map(|f| f.inline.iter().cloned())).collect();
        // The same holds for a file that is included: its text stands in the module of another one.
        let star = files.values().any(|f| f.core.includes) || files.values().flat_map(|f| &f.globs).any(|g| matches!(g.as_str(), "super" | "self" | "crate") || modules.contains(g));
        let wide = star && files.values().any(|f| f.code);
        // A file that no other one declares as a module is the root, whatever its name. Its items can be reached as `crate::x`, by another
        // name of the crate, and in old editions by nothing but `x`.
        let declared: HashSet<u32> = files.values().flat_map(|f| &f.outer).map(|m| word(m)).collect();
        let is_root = |home: u32| home == word("lib") || !declared.contains(&home);
        let mut open: Vec<(&String, usize, &Private, bool)> = files.iter().flat_map(|(n, f)| f.private.iter().enumerate().map(move |(i, p)| (n, i, p, (wide || f.code) && p.maybe_trait.as_ref().is_some_and(|t| !is_type(t))))).collect();
        let mut counted: BTreeMap<&String, BTreeMap<usize, &'static str>> = BTreeMap::new();
        let up = word("super");
        // A private item that visible code names is visible, and so is what it names in turn.
        loop {
            let before = open.len();
            open.retain(|(file, i, p, always)| {
                let home = module_of(file);
                // Another file reaches it through the name of its module, through `super`, or by a star.
                let reached = |s: &Seen| s.words.contains(&p.name) && (s.words.contains(&home) || s.words.contains(&up) || p.modules.iter().any(|m| s.words.contains(m)) || is_root(home));
                let why = if *always { Some("could be a trait") } else if glue { Some("a macro glues names together") } else if all.unknown { Some("a macro is not known") }
                    else if p.method && (all.words.contains(&p.name) || all.methods.contains(&p.name)) { Some("named as a method") }
                    else if seen.get(file).is_some_and(|s| s.words.contains(&p.name)) { Some("named in this file") }
                    else if star && all.words.contains(&p.name) { Some("named, and there is a star") }
                    else if seen.values().any(reached) { Some("named by a path") }
                    else if all.quoted.contains(&home) || p.modules.iter().any(|m| all.quoted.contains(m)) { Some("its module stands in a string") } else { None };
                if let Some(why) = why { all.add(&p.part); if let Some(s) = seen.get_mut(file) { s.add(&p.part); } counted.entry(file).or_default().insert(*i, why); }
                why.is_none()
            });
            if open.len() == before { break; }
        }
        let open_everywhere = files.values().any(|f| f.open.contains("*"));
        Self(files.iter().map(|(name, f)| {
            let mut one = One { docs: f.core.docs.clone(), frame: (f.frame.clone(), f.frame_docs.clone()), macros: f.macros.clone(), places: (all.asks || all.unknown, all.asks, all.hands_on), ..One::default() };
            if all.texts.contains(&word(name.rsplit(['/', '\\']).next().unwrap_or_default())) || all.texts.contains(&0) && all.quoted.contains(&module_of(name)) { one.text = Some(f.text.clone()); }
            one.pieces.insert(String::new(), Piece { count: 1, calls_at: f.core.calls_at, all_at: f.core.all_at, own_at: f.core.own_at, tokens: f.core.tokens.clone(), places: f.core.places.clone(), soft: f.core.soft.clone() });
            for p in &f.private {
                let at = one.pieces.entry(p.key()).or_default();
                at.count += 1;
                if p.in_open || open_everywhere && !p.method { one.in_open.insert(format!("{}|{}", p.within, p.name)); }
                at.tokens.clone_from(&p.part.tokens);
                at.calls_at = at.calls_at.rotate_left(5) ^ p.part.calls_at;
                at.all_at = at.all_at.rotate_left(5) ^ p.part.all_at;
                at.own_at = at.own_at.rotate_left(5) ^ p.part.own_at;
                at.places.extend(p.part.places.iter().cloned());
                at.soft.extend(p.part.soft.iter().cloned());
            }
            let mut docs = BTreeSet::new();
            for (i, why) in counted.get(name).into_iter().flatten() {
                let p = &f.private[*i];
                one.counted.insert(p.key());
                one.why.insert(p.key(), (why, p.name));
                // A new name can hide the one visible code meant until now. It is enough that this code used the name anywhere:
                // `crate::b::run` came through a star in `b` until `b` got its own. A method or a trait needs no such use.
                let anyhow = p.method || star || p.maybe_trait.as_ref().is_some_and(|t| !is_type(t));
                one.always.insert(p.key(), (!anyhow).then_some(p.name));
                docs.insert(&p.part.docs);
            }
            for d in docs { one.docs.push(' '); one.docs.push_str(d); }
            (name.clone(), one)
        }).collect(), all.words)
    }

    /// From this source to `new`. Private items that only the new source makes visible do not matter to code compiled before.
    pub fn compare(&self, new: &Self, with_docs: bool) -> Change {
        let mut c = Change::default();
        if self.0.len() != new.0.len() { c.hard = Some("the list of files".into()); }
        for (file, a) in &self.0 {
            let Some(b) = new.0.get(file) else { c.hard = Some(file.clone()); break };
            let mut same = !with_docs || a.docs == b.docs;
            same &= !self.hidden_by(a, b) && a.text == b.text;
            let places = (a.places.0 || b.places.0, a.places.1 || b.places.1, a.places.2 || b.places.2);
            c.macros_moved |= a.macros != b.macros;
            for key in std::iter::once("").chain(a.counted.iter().map(String::as_str)) {
                let (Some(x), Some(y)) = (a.pieces.get(key), b.pieces.get(key)) else { same = false; continue };
                if x.tokens != y.tokens || x.count != y.count || x.stands_elsewhere(y, places) || x.soft.len() != y.soft.len() { same = false; continue; }
                let bodies = x.soft.iter().zip(&y.soft).filter(|(p, q)| p.2 != q.2).map(|(p, _)| (p.0, p.1));
                c.bodies.entry(file.clone()).or_default().extend(bodies);
                let moved = c.moved.entry(file.clone()).or_default();
                if x.places.len() == y.places.len() { moved.extend(x.places.iter().zip(&y.places).filter(|(p, q)| p != q).map(|(p, _)| (p.first, p.last))); } else { moved.push((0, u32::MAX)); }
            }
            if !same { c.hard = Some(file.clone()); break; }
        }
        c.bodies.retain(|_, l| !l.is_empty());
        c.moved.retain(|_, l| !l.is_empty());
        c
    }
    /// Did any private item change, come or go, whether something names it or not?
    pub fn private_differs(&self, new: &Self) -> bool {
        let of = |s: &Self| s.0.iter().map(|(f, one)| (f.clone(), one.pieces.iter().filter(|(k, _)| !k.is_empty()).map(|(k, p)| (k.clone(), p.count, p.soft.iter().map(|s| s.2.clone()).collect::<Vec<_>>())).collect::<Vec<_>>())).collect::<Vec<_>>();
        of(self) != of(new)
    }
    /// The same question when the compiler itself says that the metadata of both sources answers every question alike (`record.rs`). Left
    /// for the text is what no answer shows: exported macros, what a module hands out, attributes, a place that a constant could ask for,
    /// and the lines of code that others have compiled into themselves.
    pub fn compare_recorded(&self, new: &Self, with_docs: bool) -> Change {
        let mut c = Change::default();
        if self.0.len() != new.0.len() { c.hard = Some("the list of files".into()); }
        for (file, a) in &self.0 {
            let Some(b) = new.0.get(file) else { c.hard = Some(file.clone()); break };
            let mut same = a.frame.0 == b.frame.0 && a.text == b.text && a.in_open == b.in_open && (!with_docs || a.docs == b.docs && a.frame.1 == b.frame.1);
            let places = (a.places.0 || b.places.0, a.places.1 || b.places.1, a.places.2 || b.places.2);
            c.macros_moved |= a.macros != b.macros;
            let (bodies, moved) = (c.bodies.entry(file.clone()).or_default(), c.moved.entry(file.clone()).or_default());
            for key in std::iter::once("").chain(a.counted.iter().map(String::as_str)) {
                let Some(x) = a.pieces.get(key) else { same = false; continue };
                // An item with another text. All its lines count as moved.
                let Some(y) = b.pieces.get(key).filter(|y| y.count == x.count) else {
                    same &= !x.stands_elsewhere(&Piece::default(), places);
                    moved.extend(x.places.iter().map(|p| (p.first, p.last)));
                    continue;
                };
                same &= !x.stands_elsewhere(y, places) && x.soft.len() == y.soft.len();
                bodies.extend(x.soft.iter().zip(&y.soft).filter(|(p, q)| p.2 != q.2).map(|(p, _)| (p.0, p.1)));
                if x.places.len() == y.places.len() { moved.extend(x.places.iter().zip(&y.places).filter(|(p, q)| p != q).map(|(p, _)| (p.first, p.last))); } else { moved.push((0, u32::MAX)); }
            }
            if !same { c.hard = Some(file.clone()); break; }
        }
        c.bodies.retain(|_, l| !l.is_empty());
        c.moved.retain(|_, l| !l.is_empty());
        c
    }
    /// Where every piece of visible code went, by file: the lines it had, and by how much it moved. A piece that has another form now, or in
    /// which a line can hide, is [`BARRED`].
    pub fn moves(&self, new: &Self) -> BTreeMap<String, Vec<(u32, u32, i32)>> {
        let mut all: BTreeMap<String, Vec<(u32, u32, i32)>> = BTreeMap::new();
        for (file, a) in &self.0 {
            let Some(b) = new.0.get(file) else { continue };
            let to = all.entry(file.clone()).or_default();
            for key in std::iter::once("").chain(a.counted.iter().map(String::as_str)) {
                let Some(x) = a.pieces.get(key) else { continue };
                // With another text it is gone from here, and a neighbour on the same line must not answer for it.
                let Some(y) = b.pieces.get(key).filter(|y| y.count == x.count) else { to.extend(x.places.iter().map(|p| (p.first, p.last, BARRED))); continue };
                if x.places.len() != y.places.len() { to.push((0, u32::MAX, BARRED)); continue; }
                to.extend(x.places.iter().zip(&y.places).map(|(p, q)| {
                    let by = i32::try_from(i64::from(q.first) - i64::from(p.first)).unwrap_or(BARRED);
                    (p.first, p.last, if p == q { 0 } else if p.form == q.form && q.last - q.first == p.last - p.first && !p.hides && !q.hides { by } else { BARRED })
                }));
            }
        }
        all
    }
    /// Whether `new` has an item that takes the place of what the old visible code meant.
    fn hidden_by(&self, old: &One, new: &One) -> bool {
        new.in_open != old.in_open || new.always.iter().any(|(item, name)| !old.counted.contains(item) && name.is_none_or(|n| self.1.contains(&n)))
    }
    /// The visible items of a file that are not the same and why they count, for `coverage`. `name_of` finds the word for a hash.
    pub fn difference(files: &[&BTreeMap<String, Facts>; 2], is_type: IsType<'_>, name_of: &dyn Fn(u32) -> String) -> String {
        let shown = files.map(|f| Self::of(f, is_type));
        let mut out = Vec::new();
        for (k, a) in files[0] {
            let (Some(b), Some((x, y))) = (files[1].get(k), shown[0].0.get(k).zip(shown[1].0.get(k))) else { continue };
            if a.core.tokens != b.core.tokens { out.push("core".to_owned()); continue; }
            let gone = x.counted.iter().filter(|c| !y.pieces.contains_key(*c)).filter_map(|c| x.why.get(c)).map(|w| ("gone or changed", w));
            let new = y.always.iter().filter(|(c, name)| !x.counted.contains(*c) && name.is_none_or(|n| shown[0].1.contains(&n))).filter_map(|(c, _)| y.why.get(c)).map(|w| ("new", w));
            let mut all: Vec<String> = gone.chain(new).map(|(what, (why, name))| format!("{what} {}: {why}", name_of(*name))).collect();
            if !all.is_empty() { all.sort(); all.dedup(); all.truncate(4); out.push(format!("private: {}", all.join(", "))); }
            else if x.pieces.iter().any(|(k, p)| y.pieces.get(k).is_some_and(|q| (k.is_empty() || x.counted.contains(k)) && p.stands_elsewhere(q, x.places))) { out.push("places".to_owned()); }
            else if x.text != y.text { out.push("text".to_owned()); }
        }
        out.join("+")
    }
}

#[derive(Default)]
struct Seen { words: HashSet<u32>, methods: HashSet<u32>, quoted: HashSet<u32>, unknown: bool, asks: bool, hands_on: bool, texts: HashSet<u32> }
impl Seen { fn add(&mut self, p: &Part) { self.words.extend(&p.words); self.methods.extend(&p.methods); self.quoted.extend(&p.quoted); self.unknown |= p.unknown; self.asks |= p.asks; self.hands_on |= p.hands_on; self.texts.extend(&p.texts); } }
impl Private { fn key(&self) -> String { format!("{}|{}", self.within, self.part.tokens) } }

/// Name of the module a file holds.
fn module_name(file: &str) -> &str {
    let mut parts = file.rsplit(['/', '\\']);
    let stem = parts.next().unwrap_or_default().trim_end_matches(".rs");
    if stem == "mod" { parts.next().unwrap_or_default() } else { stem }
}
fn module_of(file: &str) -> u32 { word(module_name(file)) }

pub fn word(s: &str) -> u32 { let h = crate::objects::hash64(s.trim_start_matches("r#").as_bytes()); (h ^ h >> 32) as u32 }

/// Could a macro have put something visible into a body that nobody sees?
pub fn body_calls<'a>(mut files: impl Iterator<Item = &'a Facts>) -> bool { files.any(|f| f.body_calls) }

/// Does such a macro stand at another place now?
pub fn body_calls_moved(old: &BTreeMap<String, Facts>, new: &BTreeMap<String, Facts>) -> bool {
    let all = || old.values().chain(new.values());
    let plain: HashSet<u32> = all().flat_map(|f| &f.plain_macros).copied().collect();
    let writers: HashSet<u32> = all().flat_map(|f| &f.writers).copied().collect();
    let own = |f: &Facts| f.body_own.iter().filter(|(n, _)| !plain.contains(n) || writers.contains(n)).copied().collect::<Vec<_>>();
    old.iter().any(|(n, a)| new.get(n).is_none_or(|b| a.body_at != b.body_at || own(a) != own(b)))
}

/// Names of `macro_rules!` macros defined in the file. And with a `?` before it each name of a well-known macro, derive or attribute that
/// means one of another crate somewhere in the file: `mac::event!`, `use mac::event`, `use mac::*`. When one of this crate has the name of one of
/// another (`mac::m!` beside `macro_rules! m`), it stands there twice.
pub fn macro_names(source: &str, world: &World) -> BTreeSet<String> { settled(all_names(source, world)) }

/// Leaves out what belongs to another crate and has a name that means nothing here.
pub fn settled(mut names: BTreeSet<String>) -> BTreeSet<String> {
    let own: BTreeSet<String> = names.iter().filter(|n| !n.starts_with('?')).cloned().collect();
    names.retain(|n| n.strip_prefix('?').is_none_or(|n| is_well_known(n) || own.contains(n)));
    names
}
fn is_well_known(name: &str) -> bool { is_known(name) || KNOWN_DERIVES.contains(&name) || KNOWN_ATTRIBUTES.contains(&name) }
pub fn is_harmless_crate(name: &str) -> bool { HARMLESS_CRATES.contains(&name) }

/// [`macro_names`] before all files of the crate are known.
pub fn all_names(source: &str, world: &World) -> BTreeSet<String> {
    let mut names = BTreeSet::new();
    for (at, _) in source.match_indices("macro_rules!") {
        let name: String = source[at + "macro_rules!".len()..].trim_start().chars().take_while(|c| c.is_alphanumeric() || *c == '_').collect();
        names.insert(name);
    }
    let is_word = |c: char| c.is_alphanumeric() || c == '_';
    let mut stars: Vec<Vec<&str>> = Vec::new();
    let mut strange = |root: &str, name: &str| { let (root, name) = (root.trim_start_matches("r#"), name.trim_start_matches("r#")); if !name.is_empty() && !world.is_harmless(root) { names.insert(format!("?{name}")); } };
    for (at, _) in source.match_indices('!') {
        let path = source[..at].trim_end();
        let start = path.rfind(|c: char| !is_word(c) && c != ':' && c != '#' && c != '$').map_or(0, |i| i + path[i..].chars().next().map_or(1, char::len_utf8));
        if let Some((_, name)) = path[start..].rsplit_once("::") {
            let root = path[start..].trim_start_matches(':').split("::").next().unwrap_or_default();
            strange(if name.len() + 2 == path.len() - start { "" } else { root }, name);
        } else if path[..start].trim_end().ends_with("::") { strange("", &path[start..]); } // `mac :: event!`
    }
    for (at, _) in source.match_indices("use") {
        if source[..at].ends_with(is_word) || source[at + 3..].starts_with(is_word) { continue; }
        imported(&source[at + 3..], &mut strange, &mut |words| stars.push(words.to_vec()));
    }
    // `#[macro_use] extern crate mac;` brings all of them, too.
    if source.contains("macro_use") { for (at, _) in source.match_indices("extern crate ") { stars.push(source[at + 13..].split(|c: char| !is_word(c)).take(1).collect()); } }
    for words in stars { names.extend(world.behind_a_star(&words).into_iter().map(|n| format!("?{n}"))); }
    names
}

/// The macros that a file of another crate gives to everybody, and what it may hand on from others: see `world.rs`.
pub fn given(source: &str, macros: &mut BTreeSet<String>, taken: &mut BTreeSet<(String, String)>, stars: &mut BTreeSet<String>) {
    let is_word = |c: char| c.is_alphanumeric() || c == '_';
    let first = |t: &str| t.trim_start().chars().take_while(|c| is_word(*c)).collect::<String>();
    for (at, _) in source.match_indices("macro_rules!") {
        // Attributes and comments stand between it and what is before.
        let before = &source[..at];
        let from = before.rfind([';', '}']).map_or(0, |i| i + 1);
        if before[from..].contains("macro_export") { macros.insert(first(&source[at + 12..])); }
    }
    for (at, _) in source.match_indices("proc_macro") {
        let rest = &source[at + 10..];
        if let Some(r) = rest.strip_prefix("_derive") { macros.insert(first(r.trim_start().trim_start_matches('('))); }
        else if (rest.starts_with(']') || rest.starts_with("_attribute]")) && let Some(i) = rest.find("fn ") { macros.insert(first(&rest[i + 3..])); }
    }
    for (at, _) in source.match_indices("use") {
        if source[..at].ends_with(is_word) || source[at + 3..].starts_with(is_word) { continue; }
        imported(&source[at + 3..], &mut |root, name| { if !root.is_empty() { taken.insert((root.trim_start_matches("r#").to_owned(), name.trim_start_matches("r#").to_owned())); } }, &mut |words| stars.extend(words.iter().map(|w| (*w).to_owned())));
    }
    macros.remove("");
}

/// Crates whose macros, derives and attributes with a well-known name are the well-known ones.
const HARMLESS_CRATES: &[&str] = &[
    "$crate", "crate", "self", "super", "std", "core", "alloc", "tracing", "log", "anyhow", "eyre", "color_eyre", "miette", "serde_json", "smallvec", "quote", "syn", "bitflags", "lazy_static", "cfg_if", "futures", "futures_util", "tokio",
    "indexmap", "maplit", "arrayvec", "uuid", "slotmap", "assert_matches", "memoffset", "pin_utils", "downcast_rs", "bevy", "bevy_log", "bevy_utils", "bevy_platform", "bevy_ecs", "bevy_app",
    "bevy_asset", "bevy_reflect", "bevy_render", "bevy_state", "bevy_material", "bevy_ui", "bevy_core_pipeline", "bevy_scene", "encase", "serde", "serde_derive", "serde_repr", "serde_with", "thiserror", "clap", "clap_derive", "derive_more", "strum", "strum_macros",
    "bytemuck", "bytemuck_derive", "zerocopy", "zerocopy_derive", "zeroize", "schemars", "bon", "typed_builder", "educe", "derivative", "arbitrary", "num_derive", "num_enum", "smart_default", "snafu", "ref_cast", "async_trait", "getset", "pin_project",
    "nu_protocol", "nu_derive_value",
];

/// Names of what a source file defines with a plain `pub`: items, methods, fields of such a type and variants. Not what macros write, and nothing
/// under a `cfg`: rustc writes the names of what it left out into the metadata, too, for its messages.
pub fn public_names(source: &str) -> BTreeSet<String> {
    fn is_sure(a: &[syn::Attribute]) -> bool { !a.iter().any(|a| a.path().is_ident("cfg") || a.path().is_ident("cfg_attr")) }
    struct Names(BTreeSet<String>);
    impl Names { fn add(&mut self, vis: &syn::Visibility, name: &syn::Ident) -> bool { let is = matches!(vis, syn::Visibility::Public(_)); if is { self.0.insert(name.to_string().trim_start_matches("r#").to_owned()); } is } }
    impl<'ast> Visit<'ast> for Names {
        fn visit_item(&mut self, i: &'ast syn::Item) {
            use syn::Item::*;
            if !is_sure(attributes(i)) { return; }
            match i {
                Fn(x) => { self.add(&x.vis, &x.sig.ident); }
                Const(x) => { self.add(&x.vis, &x.ident); }
                Static(x) => { self.add(&x.vis, &x.ident); }
                Type(x) => { self.add(&x.vis, &x.ident); }
                Trait(x) => { self.add(&x.vis, &x.ident); }
                Struct(x) => if self.add(&x.vis, &x.ident) { for f in x.fields.iter().filter(|f| is_sure(&f.attrs)) { if let Some(n) = &f.ident { self.add(&f.vis, n); } } }
                Enum(x) => if self.add(&x.vis, &x.ident) { for v in x.variants.iter().filter(|v| is_sure(&v.attrs)) { self.add(&x.vis, &v.ident); } }
                Mod(x) => { self.add(&x.vis, &x.ident); visit::visit_item_mod(self, x); }
                Impl(x) if x.trait_.is_none() => for i in &x.items { match i { syn::ImplItem::Fn(f) if is_sure(&f.attrs) => { self.add(&f.vis, &f.sig.ident); } syn::ImplItem::Const(c) if is_sure(&c.attrs) => { self.add(&c.vis, &c.ident); } _ => {} } }
                _ => {}
            }
        }
    }
    let mut names = Names(BTreeSet::new());
    if let Ok(f) = syn::parse_file(source) && is_sure(&f.attrs) { names.visit_file(&f); }
    names.0
}

/// Reads `mac::{event, other as info};` and says for each name the first word of its path. A name given by `as` belongs to nobody.
/// And for each star all words before it.
fn imported<'a>(text: &'a str, found: &mut impl FnMut(&str, &str), star: &mut impl FnMut(&[&'a str])) {
    let mut words: Vec<&str> = Vec::new();
    // Roots of the groups that are open.
    let (mut groups, mut root, mut last): (Vec<String>, String, String) = (Vec::new(), String::new(), String::new());
    let (mut rest, mut renamed) = (text, false);
    loop {
        rest = rest.trim_start();
        if let Some(r) = rest.strip_prefix("//") { rest = r.split_once('\n').map_or("", |r| r.1); continue; }
        if let Some(r) = rest.strip_prefix("/*") { rest = r.split_once("*/").map_or("", |r| r.1); continue; }
        let len = rest.find(|c: char| !(c.is_alphanumeric() || "_#$".contains(c))).unwrap_or(rest.len());
        if len > 0 {
            let word = &rest[..len];
            words.push(word.trim_start_matches("r#"));
            if word == "as" { renamed = true; } else { if root.is_empty() { root = word.to_owned(); } last = word.to_owned(); }
            rest = &rest[len..];
            continue;
        }
        let Some(sign) = rest.chars().next() else { return };
        if matches!(sign, ',' | '}' | ';') {
            // `use tracing::info as info` is what it was before.
            if !last.is_empty() { found(if renamed { "" } else { &root }, &last); }
            (last, renamed) = (String::new(), false);
            if sign == '}' && groups.pop().is_none() { return; }
            root = groups.last().cloned().unwrap_or_default();
        }
        match sign { '{' => groups.push(root.clone()), ':' | '*' | ',' | '}' => {} _ => return }
        if sign == ':' || sign == '{' { last.clear(); }
        if sign == '*' { star(&words); }
        rest = &rest[sign.len_utf8()..];
    }
}

/// `local_macros`: every `macro_rules!` name of the crate, because such a macro may hide a well-known one.
/// `modern`: edition 2021 or later, where a type's name in type position is never a trait.
pub fn of(source: &str, local_macros: &BTreeSet<String>, modern: bool) -> Facts {
    let source = strip_shebang(source.strip_prefix('\u{feff}').unwrap_or(source));
    let text = blake3::hash(source.as_bytes()).to_hex()[..32].to_owned();
    if let Some(f) = facts(source, local_macros, modern) { return Facts { text, ..f }; }
    // Not parsed (newer syntax, a fragment for `include!`): the whole text counts.
    let h = blake3::hash(source.as_bytes()).to_hex().to_string();
    let words: Vec<u32> = split(source).map(word).collect::<BTreeSet<_>>().into_iter().collect();
    Facts { core: Part { tokens: h.clone(), docs: h, places: Vec::new(), soft: Vec::new(), methods: words.clone(), quoted: words.clone(), words, unknown: true, asks: true, calls_at: 0, all_at: 0, own_at: 0, hands_on: true, includes: source.contains("include"), texts: if source.contains("include_") { vec![0] } else { Vec::new() } }, private: Vec::new(), code: true, globs: BTreeSet::from(["super".to_owned()]), body_calls: false, body_at: 0, body_own: Vec::new(), plain_macros: BTreeSet::new(), writers: BTreeSet::new(), frame: text.clone(), frame_docs: text.clone(), open: BTreeSet::new(), inline: BTreeSet::new(), types: BTreeSet::new(), traits: BTreeSet::new(), macros: Exported { places: Vec::new(), names: Vec::new(), nested: true }, text, outer: BTreeSet::new() }
}

fn strip_shebang(s: &str) -> &str {
    if s.starts_with("#!") && !s[2..].trim_start().starts_with('[') { s.split_once('\n').map_or("", |x| x.1) } else { s }
}

thread_local! {
    /// The names with a `?` of [`macro_names`] for the file that this thread reads, without the sign.
    static STRANGE: std::cell::RefCell<HashSet<String>> = std::cell::RefCell::default();
}
/// Could this derive or attribute be another one than the well-known one of this name?
fn is_strange(path: &syn::Path) -> bool {
    let word = |s: &syn::PathSegment| s.ident.to_string().trim_start_matches("r#").to_owned();
    path.segments.len() > 1 && !HARMLESS_CRATES.contains(&word(&path.segments[0]).as_str()) || path.segments.last().is_none_or(|s| STRANGE.with_borrow(|l| l.contains(&word(s))))
}

fn facts(source: &str, local_macros: &BTreeSet<String>, modern: bool) -> Option<Facts> {
    STRANGE.set(local_macros.iter().filter_map(|n| n.strip_prefix('?')).map(str::to_owned).collect());
    let file = syn::parse_file(source).ok()?;
    let mut find = Bodies::new(source, local_macros);
    Arguments(&mut find.evaluated).visit_file(&file);
    find.other_names = other_names(&file);
    Given(&mut find.given).visit_file(&file);
    // An unknown attribute on the crate itself could rewrite everything.
    if file.attrs.iter().all(harmless) { find.docs(&file.attrs); find.visit_file(&file); } else { find.code = true; }
    let stream: TokenStream = source.parse().ok()?;
    let mut parts: Vec<Feed> = (0..=find.private.len()).map(|_| Feed::default()).collect();
    parts[0].tokens.update(find.calls.as_bytes());
    for w in split(&find.calls) { parts[0].words.insert(word(w)); parts[0].methods.insert(word(w)); }
    let mut frame = Frame { find: &find, tokens: blake3::Hasher::new(), docs: blake3::Hasher::new() };
    frame.walk(stream.clone());
    let (frame, frame_docs) = (frame.tokens.finalize().to_hex()[..32].to_owned(), frame.docs.finalize().to_hex()[..32].to_owned());
    walk(stream, &find, &mut parts, 0, Way::default());
    let mut parts = parts.into_iter().map(Feed::finish);
    let core = parts.next()?;
    let mut private: Vec<Private> = find.private.iter().zip(parts).map(|(p, part)| Private { in_open: !p.method && find.open.contains(&format!("{:?}", p.modules)), within: p.within.clone(), name: word(&p.name), method: p.method, modules: p.modules.clone(), part, maybe_trait: None }).collect();
    let mut types = Types::default();
    // What a type is called in a module inside this file says nothing about a name outside of it, nor the other way round.
    if modern { types.visit_file(&file); }
    for l in find.imports {
        let words = l.path.iter().map(|w| word(w)).collect();
        let text = format!("{}|{}|{}", l.before, l.path.join("::"), l.name);
        let part = Part { tokens: blake3::hash(text.as_bytes()).to_hex()[..32].to_owned(), words, ..Part::default() };
        let maybe_trait = !surely_no_trait(&l.path, &l.name) && !(l.modules.is_empty() && types.0.contains(&l.name));
        private.push(Private { in_open: find.open.contains(&format!("{:?}", l.modules)), within: format!("{:?}", l.modules), name: word(&l.name), method: false, modules: l.modules, part, maybe_trait: maybe_trait.then(|| l.path.join("::")) });
    }
    let mut own = Macros { local: local_macros, plain: BTreeSet::new(), writers: BTreeSet::new() };
    own.visit_file(&file);
    let mut defined = Defined::default();
    defined.visit_file(&file);
    Some(Facts { core, private, code: find.code, globs: find.globs, body_calls: find.hidden.values().any(|k| !k.is_empty()), body_at: find.body_at, body_own: find.body_own, plain_macros: own.plain, writers: own.writers, frame, frame_docs, open: find.open, inline: find.inline, types: defined.types, traits: defined.traits, macros: find.exported, text: String::new(), outer: defined.outer })
}

/// Is the body of this function invisible to other crates? `plain`: not inside a generic `impl`.
pub fn plain_function(attrs: &[syn::Attribute], sig: &syn::Signature, block: &syn::Block, plain: bool) -> bool {
    let none = BTreeSet::new();
    let mut body = Body::new(&none);
    body.visit_block(block);
    plain && attrs.iter().all(harmless) && plain_signature(sig) && body.ok
}

pub fn split_words(text: &str) -> impl Iterator<Item = &str> { split(text) }

fn split(text: &str) -> impl Iterator<Item = &str> { text.split(|c: char| !c.is_alphanumeric() && c != '_').filter(|w| !w.is_empty()) }

#[derive(Default)]
struct Feed { tokens: blake3::Hasher, docs: blake3::Hasher, words: BTreeSet<u32>, methods: BTreeSet<u32>, quoted: BTreeSet<u32>, places: Vec<Place>, soft: Vec<(u32, u32, String)>, piece: usize, unknown: bool, asks: bool, calls_at: u32, all_at: u32, own_at: u32, hands_on: bool, includes: bool, texts: BTreeSet<u32> }

impl Feed {
    fn finish(self) -> Part {
        let hex = |h: blake3::Hasher| h.finalize().to_hex()[..32].to_owned();
        Part { tokens: hex(self.tokens), docs: hex(self.docs), places: self.places, soft: self.soft, words: self.words.into_iter().collect(), methods: self.methods.into_iter().collect(), quoted: self.quoted.into_iter().collect(), unknown: self.unknown, asks: self.asks, calls_at: self.calls_at, all_at: self.all_at, own_at: self.own_at, hands_on: self.hands_on, includes: self.includes, texts: self.texts.into_iter().collect() }
    }
}

/// Where in the source `walk` is.
#[derive(Clone, Copy, Default)]
struct Way {
    /// The piece of visible code around this place.
    piece: Option<usize>,
    /// Inside the body of a function whose lines every crate that compiles it shows.
    traced: bool,
    /// Among the arguments of a macro, which can see the spaces between them (`stringify!`).
    call: bool,
    /// Inside `macro_rules!`: places are those of the call.
    definition: bool,
    /// In an array whose length could be made of its place, or between `[` and `]` in a macro's arguments.
    evaluated: bool,
    /// Handed to a macro that is not known, or to one of this crate. It can ask each token for its place.
    given: bool,
    own: bool,
}

/// Is it certain that nothing in here is called? Only a call or a macro can ask where it stands (`Location::caller`, `line!`). Whatever
/// this list does not name could be a call: an operator, an index, a field behind a pointer, a tuple struct that looks like a function.
fn asks_nothing(e: &syn::Expr) -> bool {
    use syn::Expr::{Array, Binary, Block, Cast, Group, Lit, Paren, Path, Reference, Repeat, Struct, Tuple, Unary};
    // Between numbers an operator is the compiler's own.
    fn literal(e: &syn::Expr) -> bool {
        match e {
            Lit(e) => e.attrs.is_empty(),
            Paren(e) => e.attrs.is_empty() && literal(&e.expr),
            Group(e) => e.attrs.is_empty() && literal(&e.expr),
            Unary(e) => e.attrs.is_empty() && !matches!(e.op, syn::UnOp::Deref(_)) && literal(&e.expr),
            Binary(e) => e.attrs.is_empty() && literal(&e.left) && literal(&e.right),
            _ => false,
        }
    }
    fn is_name(e: &syn::Expr) -> bool {
        match e {
            Path(_) => true,
            Paren(e) => is_name(&e.expr),
            Group(e) => is_name(&e.expr),
            Block(e) => matches!(&e.block.stmts[..], [syn::Stmt::Expr(e, None)] if is_name(e)),
            _ => false,
        }
    }
    match e {
        Lit(_) | Unary(_) | Binary(_) => literal(e),
        // The value of another constant, whose own place is asked for there. `Name::<{ f() }>` has a group in it.
        Path(e) => e.attrs.is_empty() && !quote::ToTokens::to_token_stream(e).into_iter().any(|t| matches!(t, TokenTree::Group(_))),
        Paren(e) => e.attrs.is_empty() && asks_nothing(&e.expr),
        Group(e) => e.attrs.is_empty() && asks_nothing(&e.expr),
        // `&NAME` can become another type on the way, by a call that nobody wrote.
        Reference(e) => e.attrs.is_empty() && !is_name(&e.expr) && asks_nothing(&e.expr),
        Cast(e) => e.attrs.is_empty() && asks_nothing(&e.expr),
        Tuple(e) => e.attrs.is_empty() && e.elems.iter().all(asks_nothing),
        Array(e) => e.attrs.is_empty() && e.elems.iter().all(asks_nothing),
        Repeat(e) => e.attrs.is_empty() && asks_nothing(&e.expr) && asks_nothing(&e.len),
        Struct(e) => e.attrs.is_empty() && e.rest.is_none() && e.fields.iter().all(|f| f.attrs.is_empty() && asks_nothing(&f.expr)),
        Block(e) => e.attrs.is_empty() && e.label.is_none() && block_asks_nothing(&e.block),
        _ => false,
    }
}
fn block_asks_nothing(b: &syn::Block) -> bool { match &b.stmts[..] { [] => true, [syn::Stmt::Expr(e, None)] => asks_nothing(e), _ => false } }

/// Does a macro write `use ..::*`, or get a path that ends so? `rule`: its own text, where `$(..)*` stands for something else.
fn writes_star(t: TokenStream, rule: bool) -> bool {
    fn look(t: TokenStream, seen: &mut (bool, bool)) {
        let mut colon = false;
        for t in t {
            let star = matches!(&t, TokenTree::Punct(p) if p.as_char() == '*');
            seen.1 |= star && colon;
            colon = matches!(&t, TokenTree::Punct(p) if p.as_char() == ':');
            match t { TokenTree::Group(g) => look(g.stream(), seen), TokenTree::Ident(i) => seen.0 |= i == "use", _ => {} }
        }
    }
    let mut seen = (false, false);
    look(t, &mut seen);
    seen.1 && (seen.0 || !rule)
}

/// Is something called in here, as far as tokens tell? `name(..)`, `name::<T>(..)`, `(f)(..)`, `f[0](..)` or a macro.
fn holds_a_call(t: TokenStream) -> bool {
    let mut callable = false;
    t.into_iter().any(|t| {
        let before = std::mem::replace(&mut callable, matches!(&t, TokenTree::Ident(_) | TokenTree::Group(_)) || matches!(&t, TokenTree::Punct(p) if p.as_char() == '>'));
        match &t {
            TokenTree::Group(g) => before && g.delimiter() == Delimiter::Parenthesis || holds_a_call(g.stream()),
            TokenTree::Punct(p) => before && p.as_char() == '!',
            _ => false,
        }
    })
}

/// What stands between `[` and `]`: an array whose length is more than a number or a name?
fn length_may_ask(t: TokenStream) -> bool {
    let mut length = t.into_iter().skip_while(|t| !matches!(t, TokenTree::Punct(p) if p.as_char() == ';')).skip(1);
    length.any(|t| !matches!(&t, TokenTree::Ident(_) | TokenTree::Literal(_)) && !matches!(&t, TokenTree::Punct(p) if p.as_char() == ':'))
}

/// Values among the arguments of a type or a function (`Name<{ f() }>`), and blocks the compiler works out.
struct Arguments<'a>(&'a mut Vec<Range<usize>>);
impl<'ast> Visit<'ast> for Arguments<'_> {
    fn visit_generic_argument(&mut self, a: &'ast syn::GenericArgument) {
        let value = match a { syn::GenericArgument::Const(e) => Some(e), syn::GenericArgument::AssocConst(c) => Some(&c.value), _ => None };
        if value.is_some_and(|e| !asks_nothing(e)) { self.0.push(a.span().byte_range()); }
        visit::visit_generic_argument(self, a);
    }
    fn visit_const_param(&mut self, p: &'ast syn::ConstParam) {
        if p.default.as_ref().is_some_and(|e| !asks_nothing(e)) { self.0.push(p.span().byte_range()); }
        visit::visit_const_param(self, p);
    }
    fn visit_expr_const(&mut self, e: &'ast syn::ExprConst) { if !block_asks_nothing(&e.block) { self.0.push(e.span().byte_range()); } visit::visit_expr_const(self, e); }
}

/// Strings among the arguments of a macro.
fn literals(t: TokenStream, out: &mut Vec<String>) {
    for t in t {
        match t { TokenTree::Group(g) => literals(g.stream(), out), TokenTree::Literal(l) => if let syn::Lit::Str(s) = syn::Lit::new(l) { out.push(s.value()); }, _ => {} }
    }
}

fn mix(h: u32, at: proc_macro2::LineColumn) -> u32 { (h.rotate_left(5) ^ at.line as u32 ^ (at.column as u32) << 20).wrapping_mul(0x9e37_79b1) }

/// Macros of the standard library that leave no number of a line but the one of a panic, which stands in a `Location`.
const LEAVE_PLACES: &[&str] = &[
    "print", "println", "eprint", "eprintln", "format", "format_args", "write", "writeln", "panic", "assert", "assert_eq", "assert_ne",
    "debug_assert", "debug_assert_eq", "debug_assert_ne", "unreachable", "todo", "unimplemented", "vec", "matches", "concat", "stringify",
    "module_path", "env", "option_env", "include_str", "include_bytes", "cfg", "compile_error", "addr_of", "addr_of_mut", "ready",
];

/// Can this token bring the number of a line into machine code or data where no table shows it? `called`: the macro that it is the argument
/// of. `attribute`: it stands behind `#`. `before`: the sign before it.
fn hides_a_line(t: &TokenTree, before: char, called: Option<&str>, attribute: bool, find: &Bodies<'_>) -> bool {
    // An item inside of a function: its value is worked out while compiling. `*const T` and `'static` are none.
    if let TokenTree::Ident(i) = t { return i == "const" && before != '*' || i == "static" && before != '\''; }
    let TokenTree::Group(g) = t else { return false };
    if let Some(m) = called { return !LEAVE_PLACES.contains(&m) || find.local_macros.contains(m) || !is_harmless(m, find.local_macros) || find.other_names.contains(m); }
    if g.delimiter() != Delimiter::Bracket { return false; }
    if !attribute { return length_may_ask(g.stream()); }
    let plain = |m: &syn::Meta| m.path().get_ident().is_some_and(|i| ["doc", "inline", "allow", "warn", "deny", "expect", "must_use", "cold", "cfg", "track_caller", "deprecated", "default", "non_exhaustive", "repr", "serde"].iter().any(|n| i == n)) || m.path().segments.first().is_some_and(|s| s.ident == "clippy" || s.ident == "rustfmt");
    let known = |m: syn::Meta| match m {
        syn::Meta::List(l) if l.path.is_ident("derive") => l.parse_args_with(syn::punctuated::Punctuated::<syn::Path, syn::Token![,]>::parse_terminated).is_ok_and(|l| l.iter().all(|p| ["Debug", "Clone", "Copy", "PartialEq", "Eq", "PartialOrd", "Ord", "Hash", "Default", "Serialize", "Deserialize"].iter().any(|n| p.is_ident(n)) && !is_strange(p))),
        m => plain(&m),
    };
    !syn::parse2::<syn::Meta>(g.stream()).is_ok_and(known)
}

/// Names that a `use` gives to something that is not the macro of the standard library with this name.
fn other_names(file: &syn::File) -> HashSet<String> {
    struct Names(HashSet<String>);
    impl<'ast> Visit<'ast> for Names {
        fn visit_item_use(&mut self, u: &'ast syn::ItemUse) {
            fn leaves(t: &syn::UseTree, std: bool, out: &mut HashSet<String>) {
                match t {
                    syn::UseTree::Path(p) => leaves(&p.tree, std, out),
                    syn::UseTree::Group(g) => for t in &g.items { leaves(t, std, out); },
                    syn::UseTree::Name(n) if !std => { out.insert(n.ident.to_string()); }
                    syn::UseTree::Rename(r) => { out.insert(r.rename.to_string()); }
                    syn::UseTree::Name(_) | syn::UseTree::Glob(_) => {}
                }
            }
            let one = |t: &syn::UseTree, out: &mut _| { let std = matches!(t, syn::UseTree::Path(p) if ["std", "core", "alloc"].iter().any(|n| p.ident == n)); leaves(t, std, out); };
            if let syn::UseTree::Group(g) = &u.tree { for t in &g.items { one(t, &mut self.0); } } else { one(&u.tree, &mut self.0); }
        }
    }
    let mut n = Names(HashSet::new());
    n.visit_file(file);
    n.0
}

/// Items that a macro rewrites or gets to see, with an attribute or a derive that is not known.
struct Given<'a>(&'a mut Vec<Range<usize>>);
impl Given<'_> {
    fn look(&mut self, whole: &impl Spanned, attrs: &[syn::Attribute]) { if attrs.iter().any(|a| unknown_attribute(quote::ToTokens::to_token_stream(&a.meta))) { self.0.push(whole.span().byte_range()); } }
}
impl<'ast> Visit<'ast> for Given<'_> {
    fn visit_item(&mut self, i: &'ast syn::Item) { self.look(i, attributes(i)); visit::visit_item(self, i); }
    fn visit_impl_item(&mut self, i: &'ast syn::ImplItem) {
        use syn::ImplItem::{Const, Fn, Macro, Type};
        self.look(i, match i { Const(x) => &x.attrs, Fn(x) => &x.attrs, Macro(x) => &x.attrs, Type(x) => &x.attrs, _ => &[] });
        visit::visit_impl_item(self, i);
    }
    fn visit_trait_item(&mut self, i: &'ast syn::TraitItem) {
        use syn::TraitItem::{Const, Fn, Macro, Type};
        self.look(i, match i { Const(x) => &x.attrs, Fn(x) => &x.attrs, Macro(x) => &x.attrs, Type(x) => &x.attrs, _ => &[] });
        visit::visit_trait_item(self, i);
    }
    fn visit_foreign_item(&mut self, i: &'ast syn::ForeignItem) {
        use syn::ForeignItem::{Fn, Macro, Static, Type};
        self.look(i, match i { Fn(x) => &x.attrs, Macro(x) => &x.attrs, Static(x) => &x.attrs, Type(x) => &x.attrs, _ => &[] });
        visit::visit_foreign_item(self, i);
    }
}

/// Feeds every token to the part it belongs to: the visible core or a private item.
fn walk(stream: TokenStream, find: &Bodies<'_>, parts: &mut Vec<Feed>, into: usize, way: Way) {
    let piece = way.piece;
    // The macro whose call or definition begins with the last tokens: `name`, `name !`, `macro_rules ! name`. And `#`, `# !`.
    let (mut name, mut called, mut hash) = (None::<String>, None::<String>, false);
    let mut end_before = None;
    let mut own: Option<(usize, usize)> = None;
    let mut skip = 0;
    // Among the arguments of a macro nothing says where an item ends.
    let mut given_from_here = false;
    // The two tokens before: `.`, `f` for `fn`, or something else.
    let mut last = [' ', ' '];
    for t in stream {
        let range = t.span().byte_range();
        if range.start < skip { continue; }
        if own.is_some_and(|(_, end)| range.start >= end) { own = None; }
        if own.is_none() && let Some(i) = find.private.iter().position(|p| p.range.start == range.start) { own = Some((i + 1, find.private[i].range.end)); }
        if let Some(t) = find.tests.iter().find(|t| t.start == range.start) { skip = t.end; continue; }
        if let Some(i) = find.imports.iter().find(|i| i.whole.start == range.start) { skip = i.whole.end; continue; }
        let to = own.map_or(into, |o| o.0);
        if let Some(d) = find.docs.iter().find(|d| d.start == range.start) {
            skip = d.end;
            parts[to].docs.update(find.source_of(d).as_bytes());
            continue;
        }
        let code = piece.or_else(|| find.visible_code.iter().find(|c| c.contains(&range.start)).map(|c| c.start + 1));
        let f = &mut parts[to];
        if let Some(c) = code {
            let (at, end) = (t.span().start(), t.span().end());
            if f.piece != c { f.piece = c; f.places.push(Place { first: at.line as u32, last: at.line as u32, ..Place::default() }); }
            if let Some(p) = f.places.last_mut() {
                p.last = p.last.max(end.line as u32);
                p.hash = mix(p.hash, at);
                p.form = mix(p.form, proc_macro2::LineColumn { line: at.line - p.first as usize, column: at.column });
                p.hides |= way.evaluated || way.definition || find.evaluated.iter().any(|e| e.contains(&range.start)) || hides_a_line(&t, last[1], called.as_deref(), hash, find);
            }
        }
        let at = t.span().start();
        if way.evaluated || find.evaluated.iter().any(|e| e.contains(&range.start)) { f.all_at = mix(f.all_at, at); }
        if way.call && end_before.is_some_and(|e| e != range.start) { f.tokens.update(b"\x08"); }
        end_before = Some(range.end);
        let mut inside = Way { piece: code, given: way.given || given_from_here || find.given.iter().any(|g| g.contains(&range.start)), ..way };
        if !way.definition {
            let end = if let TokenTree::Group(g) = &t { g.span_close().start() } else { at };
            if inside.given { f.calls_at = mix(mix(f.calls_at, at), end); }
            if way.own { f.own_at = mix(mix(f.own_at, at), end); }
        }
        match &t {
            TokenTree::Ident(i) => {
                let i = i.to_string();
                if i == "caller" && (!way.traced || way.definition) { f.asks = true; }
                if called.as_deref() != Some("macro_rules") { called = None; name = Some(i); }
                hash = false;
            }
            TokenTree::Punct(p) => {
                called = name.take().filter(|n| p.as_char() == '!' && !NO_MACRO.contains(&n.as_str()));
                hash = p.as_char() == '#' || hash && p.as_char() == '!';
            }
            TokenTree::Literal(_) => (name, called, hash) = (None, None, false),
            TokenTree::Group(g) => {
                if let Some(m) = called.take() {
                    inside.call = true;
                    // It is not known where they go: into a constant, for example. Only a call among them can ask for its place.
                    inside.evaluated |= !way.traced && !way.definition && m != "macro_rules" && holds_a_call(g.stream());
                    f.includes |= m == "include";
                    if m == "include_str" || m == "include_bytes" {
                        let mut names = Vec::new();
                        literals(g.stream(), &mut names);
                        if names.is_empty() || g.stream().into_iter().any(|t| matches!(&t, TokenTree::Group(_))) && g.to_string().contains('$') { f.texts.insert(0); }
                        f.texts.extend(names.iter().map(|n| word(n.rsplit(['/', '\\']).next().unwrap_or_default())));
                    }
                    if m == "macro_rules" { inside.definition = true; }
                    else if m == "line" || m == "column" {
                        if way.definition { f.asks = true; } else if !way.traced { f.tokens.update(&mix(0, at).to_le_bytes()); }
                    } else {
                        let own = find.local_macros.contains(&m);
                        let known = is_harmless(&m, find.local_macros);
                        // `mac::m!` beside an own `m` is both.
                        let others = !own || means_another(&m, find.local_macros);
                        if !way.definition && !known {
                            if !way.traced { f.calls_at = mix(f.calls_at, at); }
                            if own { f.own_at = mix(f.own_at, at); inside.own = true; }
                            if others { f.calls_at = mix(f.calls_at, at); inside.given = true; }
                        }
                        if !known && others { f.unknown = true; f.hands_on |= way.definition; }
                    }
                }
                else if !hash && !way.traced && !way.definition && g.delimiter() == Delimiter::Bracket { inside.evaluated |= way.call || length_may_ask(g.stream()); }
                if hash && g.delimiter() == Delimiter::Bracket && unknown_attribute(g.stream()) { f.unknown = true; f.hands_on |= way.definition; given_from_here |= way.call && !way.definition; }
                (name, hash) = (None, false);
            }
        }
        let before = last;
        last = [before[1], match &t { TokenTree::Punct(p) => p.as_char(), TokenTree::Ident(i) if i == "fn" => 'f', _ => ' ' }];
        match t {
            TokenTree::Group(g) => {
                if g.delimiter() == Delimiter::Brace && let Some(rest) = find.hidden.get(&g.span_open().byte_range().start) {
                    f.tokens.update(b"\x01body").update(rest.as_bytes());
                    for w in split(rest) { f.words.insert(word(w)); f.methods.insert(word(w)); }
                    continue;
                }
                if g.delimiter() == Delimiter::Brace && let Some(rest) = find.soft.get(&g.span_open().byte_range().start) {
                    f.tokens.update(b"\x07soft").update(rest.as_bytes());
                    parts.push(Feed::default());
                    let body = parts.len() - 1;
                    walk(g.stream(), find, parts, body, Way { traced: true, ..inside });
                    let Some(b) = parts.pop() else { continue };
                    let f = &mut parts[to];
                    let first = f.places.last().map_or(0, |p| p.first);
                    if let Some(p) = f.places.last_mut() { for q in &b.places {
                        p.last = p.last.max(q.last);
                        p.hash = p.hash.rotate_left(7) ^ q.hash;
                        p.form = p.form.rotate_left(7) ^ mix(q.form, proc_macro2::LineColumn { line: (q.first - p.first) as usize, column: 0 });
                        p.hides |= q.hides;
                    } }
                    f.soft.push((first, g.span_close().end().line as u32, b.tokens.finalize().to_hex()[..32].to_owned()));
                    f.words.extend(b.words);
                    f.methods.extend(b.methods);
                    f.quoted.extend(b.quoted);
                    f.unknown |= b.unknown;
                    f.hands_on |= b.hands_on;
                    f.calls_at = f.calls_at.rotate_left(7) ^ b.calls_at;
                    f.own_at = f.own_at.rotate_left(7) ^ b.own_at;
                    f.asks |= b.asks;
                    f.includes |= b.includes;
                    f.texts.extend(b.texts);
                    continue;
                }
                let (open, close): (&[u8], &[u8]) = match g.delimiter() {
                    Delimiter::Parenthesis => (b"\x02(", b"\x02)"),
                    Delimiter::Brace => (b"\x02{", b"\x02}"),
                    Delimiter::Bracket => (b"\x02[", b"\x02]"),
                    Delimiter::None => (b"\x02<", b"\x02>"),
                };
                f.tokens.update(open);
                walk(g.stream(), find, parts, to, inside);
                parts[to].tokens.update(close);
            }
            TokenTree::Ident(i) => { let s = i.to_string(); 
                f.tokens.update(b"\x03").update(s.as_bytes());
                // `x.name` can only be a method or a field; in `a..name` the dots mean a range.
                if before[1] == 'f' { } else if before[1] == '.' && before[0] != '.' { f.methods.insert(word(&s)); } else { f.words.insert(word(&s)); }
            }
            TokenTree::Punct(p) => {
                let joint = if p.spacing() == proc_macro2::Spacing::Joint { b"\x04" } else { b"\x05" };
                f.tokens.update(joint).update(&(p.as_char() as u32).to_le_bytes());
            }
            TokenTree::Literal(l) => {
                let s = l.to_string();
                f.tokens.update(b"\x06").update(&(s.len() as u64).to_le_bytes()).update(s.as_bytes());
                // Attributes name functions in strings: `#[serde(default = "path")]`.
                for w in split(&s) { f.words.insert(word(w)); f.methods.insert(word(w)); f.quoted.insert(word(w)); }
            }
        }
    }
}

/// Arguments of these belong to a derive. They are no macro, and what the derive makes of them the compiler has asked about.
const HELPERS: &[&str] = &[
    "reflect", "require", "component", "template", "entity_event", "event_target", "entities", "uniform", "texture", "sampler", "storage", "dependency", "bind_group_data", "bindless", "extract_component_filter",
    "relationship", "relationship_target", "system_param", "query_data", "type_path", "serde", "strum", "error", "clap", "arg", "command", "value",
];
const LINTS: &[&str] = &["allow", "warn", "deny", "forbid", "expect"];

/// Hashes the source without tests, private items and imports, bodies, comments, lints and the arguments of derives. What stands in the
/// call or the text of a macro is taken whole.
struct Frame<'a> { find: &'a Bodies<'a>, tokens: blake3::Hasher, docs: blake3::Hasher }

impl Frame<'_> {
    fn walk(&mut self, stream: TokenStream) {
        let find = self.find;
        let mut skip = 0;
        // `name !` or `macro_rules ! name` was the last; `#` or `# !` was.
        let (mut ident, mut called, mut hash) = (false, false, false);
        for t in stream {
            let range = t.span().byte_range();
            if range.start < skip { continue; }
            let left_out = find.tests.iter().chain(find.imports.iter().map(|i| &i.whole)).chain(find.private.iter().map(|p| &p.range)).find(|r| r.start == range.start);
            if let Some(r) = left_out { skip = r.end; (ident, called, hash) = (false, false, false); continue; }
            match t {
                TokenTree::Group(g) => {
                    let at = g.span_open().byte_range().start;
                    if called { self.tokens.update(b"\x07").update(spaced(&g).as_bytes()); }
                    else if hash && g.delimiter() == Delimiter::Bracket { self.attribute(&g); }
                    else if g.delimiter() == Delimiter::Brace && (find.hidden.contains_key(&at) || find.soft.contains_key(&at)) { self.tokens.update(b"\x01"); }
                    else {
                        self.tokens.update(match g.delimiter() { Delimiter::Parenthesis => b"\x02(", Delimiter::Brace => b"\x02{", Delimiter::Bracket => b"\x02[", Delimiter::None => b"\x02<" });
                        self.walk(g.stream());
                        self.tokens.update(b"\x08");
                    }
                    (ident, called, hash) = (false, false, false);
                }
                TokenTree::Ident(i) => {
                    let i = i.to_string();
                    self.tokens.update(b"\x03").update(i.as_bytes());
                    (ident, hash) = (!NO_MACRO.contains(&i.as_str()), false);
                }
                // The mark of an attribute is written with it.
                TokenTree::Punct(p) if p.as_char() == '#' => (ident, called, hash) = (false, false, true),
                TokenTree::Punct(p) => {
                    if !hash { self.tokens.update(b"\x04").update(&(p.as_char() as u32).to_le_bytes()).update(&[u8::from(p.spacing() == proc_macro2::Spacing::Joint)]); }
                    called = p.as_char() == '!' && ident;
                    ident = false;
                    hash &= p.as_char() == '!';
                }
                TokenTree::Literal(l) => {
                    let s = l.to_string();
                    self.tokens.update(b"\x06").update(&(s.len() as u64).to_le_bytes()).update(s.as_bytes());
                    (ident, called, hash) = (false, false, false);
                }
            }
        }
    }

    fn attribute(&mut self, g: &proc_macro2::Group) {
        let mut inside = g.stream().into_iter();
        let first = match inside.next() { Some(TokenTree::Ident(i)) => i.to_string(), _ => String::new() };
        let second = inside.next();
        if first == "doc" && matches!(&second, Some(TokenTree::Punct(p)) if p.as_char() == '=') { self.docs.update(b"\x05").update(spaced(g).as_bytes()); return; }
        // `error::some_macro(..)` is none of them.
        let alone = !matches!(&second, Some(TokenTree::Punct(_)));
        if alone && LINTS.contains(&first.as_str()) { return; }
        let text = if alone && HELPERS.contains(&first.as_str()) { first } else { spaced(g) };
        self.tokens.update(b"\x05").update(&(text.len() as u64).to_le_bytes()).update(text.as_bytes());
    }
}

/// The tokens with what stands between them: `stringify!` can see the spaces.
fn spaced(g: &proc_macro2::Group) -> String { g.span().source_text().unwrap_or_else(|| g.to_string()) }

struct Found { within: String, range: Range<usize>, name: String, method: bool, modules: Vec<u32> }

/// One name of a private `use`.
struct Import { whole: Range<usize>, before: String, path: Vec<String>, name: String, modules: Vec<u32> }

#[derive(Default)]
struct Defined { /** Everything that is no trait: types, constants, functions, modules. */ types: BTreeSet<String>, traits: BTreeSet<String>, outer: BTreeSet<String> }
impl<'ast> Visit<'ast> for Defined {
    fn visit_item_struct(&mut self, i: &'ast syn::ItemStruct) { self.types.insert(i.ident.to_string()); }
    fn visit_item_enum(&mut self, i: &'ast syn::ItemEnum) { self.types.insert(i.ident.to_string()); }
    fn visit_item_union(&mut self, i: &'ast syn::ItemUnion) { self.types.insert(i.ident.to_string()); }
    fn visit_item_type(&mut self, i: &'ast syn::ItemType) { self.types.insert(i.ident.to_string()); }
    fn visit_item_const(&mut self, i: &'ast syn::ItemConst) { self.types.insert(i.ident.to_string()); }
    fn visit_item_static(&mut self, i: &'ast syn::ItemStatic) { self.types.insert(i.ident.to_string()); }
    fn visit_item_fn(&mut self, i: &'ast syn::ItemFn) { self.types.insert(i.sig.ident.to_string()); }
    fn visit_variant(&mut self, i: &'ast syn::Variant) { self.types.insert(i.ident.to_string()); }
    fn visit_item_mod(&mut self, i: &'ast syn::ItemMod) {
        self.types.insert(i.ident.to_string());
        if i.content.is_none() { self.outer.insert(i.ident.to_string()); }
        // `#[path = "windows/file.rs"]`
        for a in &i.attrs { if let Some(p) = path_in(a) { self.outer.insert(module_name(&p).to_owned()); } }
        visit::visit_item_mod(self, i);
    }
    fn visit_item_trait(&mut self, i: &'ast syn::ItemTrait) { self.traits.insert(i.ident.to_string()); }
    // `use x::Trait as Name` could give a trait the name of a type elsewhere.
    fn visit_use_rename(&mut self, i: &'ast syn::UseRename) { if i.rename != "_" { self.traits.insert(i.rename.to_string()); } }
    // What a macro defines is not known.
    fn visit_item_macro(&mut self, i: &'ast syn::ItemMacro) { if let Some(n) = &i.ident { self.types.insert(n.to_string()); } traits_in(i.mac.tokens.clone(), &mut self.traits); }
}

/// The file in `#[path = ".."]`, also inside `cfg_attr`.
fn path_in(a: &syn::Attribute) -> Option<String> {
    let value = |n: &syn::MetaNameValue| match &n.value { syn::Expr::Lit(l) if n.path.is_ident("path") => match &l.lit { syn::Lit::Str(s) => Some(s.value()), _ => None }, _ => None };
    match &a.meta {
        syn::Meta::NameValue(n) => value(n),
        syn::Meta::List(l) if l.path.is_ident("cfg_attr") => l.parse_args_with(syn::punctuated::Punctuated::<syn::Meta, syn::Token![,]>::parse_terminated).ok()?.iter().find_map(|m| if let syn::Meta::NameValue(n) = m { value(n) } else { None }),
        _ => None,
    }
}

fn traits_in(t: TokenStream, out: &mut BTreeSet<String>) {
    let mut after = false;
    for t in t {
        if let TokenTree::Group(g) = &t { traits_in(g.stream(), out); }
        let name = if let TokenTree::Ident(i) = &t { i.to_string() } else { String::new() };
        if after && !name.is_empty() { out.insert(name.clone()); }
        after = name == "trait";
    }
}

/// Does this crate define `name` as a type and nowhere as a trait?
pub fn defines_type<'a>(files: impl Iterator<Item = &'a Facts> + Clone, name: &str) -> bool { files.clone().any(|f| f.types.contains(name)) && !files.clone().any(|f| f.traits.contains(name)) }

/// The same for the text of a crate from elsewhere: a plain search for the words that define it.
pub fn text_defines_type<'a>(texts: impl Iterator<Item = &'a str>, name: &str) -> bool {
    let mut found = false;
    for t in texts {
        for (at, _) in t.match_indices(name) {
            if t[at + name.len()..].starts_with(|c: char| c.is_alphanumeric() || c == '_') { continue; }
            let before = t[..at].trim_end();
            if before.len() == at { continue; }
            match before.rsplit(|c: char| !c.is_alphanumeric()).next() { Some("trait" | "as") => return false, Some("struct" | "enum" | "union" | "type" | "const" | "static" | "fn" | "mod") => found = true, _ => {} }
        }
    }
    found
}

/// Names that stand where only a type can stand.
#[derive(Default)]
struct Types(HashSet<String>);
impl Types { fn single(&mut self, p: &syn::Path) { if p.leading_colon.is_none() && p.segments.len() == 1 && let Some(s) = p.segments.first() { self.0.insert(s.ident.to_string()); } } }
impl<'ast> Visit<'ast> for Types {
    fn visit_item_mod(&mut self, _: &'ast syn::ItemMod) {}
    // In `<S as Show>::Out` the path begins with the trait.
    fn visit_type_path(&mut self, t: &'ast syn::TypePath) { if let Some(q) = &t.qself { self.visit_type(&q.ty); for s in &t.path.segments { self.visit_path_arguments(&s.arguments); } } else { self.single(&t.path); visit::visit_type_path(self, t); } }
    fn visit_expr_path(&mut self, t: &'ast syn::ExprPath) { if let Some(q) = &t.qself { self.visit_type(&q.ty); for s in &t.path.segments { self.visit_path_arguments(&s.arguments); } } else { visit::visit_expr_path(self, t); } }
    fn visit_expr_struct(&mut self, e: &'ast syn::ExprStruct) { self.single(&e.path); visit::visit_expr_struct(self, e); }
    fn visit_pat_struct(&mut self, e: &'ast syn::PatStruct) { self.single(&e.path); visit::visit_pat_struct(self, e); }
    fn visit_pat_tuple_struct(&mut self, e: &'ast syn::PatTupleStruct) { self.single(&e.path); visit::visit_pat_tuple_struct(self, e); }
    fn visit_expr_call(&mut self, e: &'ast syn::ExprCall) { if let syn::Expr::Path(p) = &*e.func { self.single(&p.path); } visit::visit_expr_call(self, e); }
    // `Shape::Circle`: a variant. A trait's type is written with `<..>`.
    fn visit_path(&mut self, p: &'ast syn::Path) {
        if p.segments.len() == 2 && let (Some(a), Some(b)) = (p.segments.first(), p.segments.last()) {
            let b = b.ident.to_string();
            if b.starts_with(char::is_uppercase) && b.contains(char::is_lowercase) { self.0.insert(a.ident.to_string()); }
        }
        visit::visit_path(self, p);
    }
}

struct Bodies<'a> {
    source: &'a str,
    imports: Vec<Import>,
    /// Inline modules around the current place.
    modules: Vec<u32>,
    /// The `impl` around the current place.
    owner: String,
    /// Items that only exist in tests.
    tests: Vec<Range<usize>>,
    /// Offset of the opening brace of a hidden body, and the text of the calls in it that still count.
    hidden: HashMap<usize, String>,
    /// The same for visible functions whose body only matters to crates that compile it.
    soft: HashMap<usize, String>,
    private: Vec<Found>,
    /// Doc comments that no macro sees.
    docs: Vec<Range<usize>>,
    doc_text: HashMap<usize, String>,
    /// Places whose code can be compiled into another crate, so their line numbers can show up there.
    visible_code: Vec<Range<usize>>,
    other_names: HashSet<String>,
    /// Constants, `const` functions and the numbers of an enum: the compiler works them out, and only a value is left. Those that
    /// call nothing are not in here (see [`asks_nothing`]).
    evaluated: Vec<Range<usize>>,
    /// See [`Given`].
    given: Vec<Range<usize>>,
    /// See [`Facts::body_at`].
    body_at: u32,
    body_own: Vec<(u32, u32)>,
    /// Unknown macro calls in private items.
    calls: String,
    code: bool,
    globs: BTreeSet<String>,
    open: BTreeSet<String>,
    inline: BTreeSet<String>,
    exported: Exported,
    /// Inside something whose functions are visible (generic impl, trait, unknown attribute).
    closed: bool,
    /// Inside something a macro rewrites: nothing in it is left out.
    sealed: bool,
    local_macros: &'a BTreeSet<String>,
}

impl<'a> Bodies<'a> {
    fn new(source: &'a str, local_macros: &'a BTreeSet<String>) -> Self {
        Self { source, imports: Vec::new(), modules: Vec::new(), owner: String::new(), tests: Vec::new(), hidden: HashMap::new(), soft: HashMap::new(), private: Vec::new(), docs: Vec::new(), doc_text: HashMap::new(), visible_code: Vec::new(), other_names: HashSet::new(), evaluated: Vec::new(), given: Vec::new(), body_at: 0, body_own: Vec::new(), calls: String::new(), code: false, globs: BTreeSet::new(), open: BTreeSet::new(), inline: BTreeSet::new(), exported: Exported::default(), closed: false, sealed: false, local_macros }
    }
    fn source_of(&self, d: &Range<usize>) -> &str { self.doc_text.get(&d.start).map_or("", String::as_str) }
    /// A value the compiler works out. Its place counts when something in it could ask for the place.
    fn worked_out(&mut self, whole: &impl Spanned, value: &syn::Expr) { if !asks_nothing(value) { self.evaluated.push(whole.span().byte_range()); } }
    fn visible(&mut self, i: &impl Spanned) { self.visible_code.push(i.span().byte_range()); self.code = true; }

    fn docs(&mut self, attrs: &[syn::Attribute]) {
        if self.sealed || !attrs.iter().all(|a| harmless(a) || a.path().is_ident("inline") || only_std_derives(a) || a.path().is_ident("repr") || a.path().is_ident("default")) { return; }
        for a in attrs.iter().filter(|a| a.path().is_ident("doc") && matches!(&a.meta, syn::Meta::NameValue(n) if matches!(&n.value, syn::Expr::Lit(_)))) {
            let r = a.span().byte_range();
            if let syn::Meta::NameValue(n) = &a.meta && let syn::Expr::Lit(l) = &n.value && let syn::Lit::Str(s) = &l.lit { self.doc_text.insert(r.start, s.value()); }
            self.docs.push(r);
        }
    }

    fn function(&mut self, whole: &impl Spanned, attrs: &[syn::Attribute], sig: &syn::Signature, block: &syn::Block) {
        self.docs(attrs);
        if sig.constness.is_some() && !block_asks_nothing(block) { self.evaluated.push(block.span().byte_range()); }
        if !self.closed && attrs.iter().all(harmless) && plain_signature(sig) {
            let mut body = Body::new(self.local_macros);
            body.visit_block(block);
            if body.ok { self.body_at = self.body_at.rotate_left(7) ^ body.at; self.body_own.append(&mut body.own); self.hidden.insert(block.brace_token.span.open().byte_range().start, body.kept); return; }
        }
        self.soft(attrs, sig, block);
        self.visible(whole);
    }

    /// A generic or inline function and a default method are compiled in the crates that use them. Their body reaches nobody
    /// else, unless the compiler evaluates it (`const`) or its return type depends on it (`impl Trait`, `async`).
    fn soft(&mut self, attrs: &[syn::Attribute], sig: &syn::Signature, block: &syn::Block) {
        let inline = |a: &syn::Attribute| a.path().is_ident("inline") && matches!(a.meta, syn::Meta::Path(_));
        if self.sealed || !attrs.iter().all(|a| harmless(a) || inline(a)) || sig.constness.is_some() || sig.asyncness.is_some() || has_impl_or_macro(|f| f.visit_return_type(&sig.output)) { return; }
        let mut body = Body::new(self.local_macros);
        body.visit_block(block);
        if body.ok { self.body_own.append(&mut body.own); self.soft.insert(block.brace_token.span.open().byte_range().start, body.kept); }
    }

    /// A private item with this name counts only when visible code names it.
    fn private(&mut self, whole: &impl Spanned, vis: &syn::Visibility, attrs: &[syn::Attribute], name: String) { self.private_with(whole, vis, attrs, name, false, |_| {}); }

    fn private_with(&mut self, whole: &impl Spanned, vis: &syn::Visibility, attrs: &[syn::Attribute], name: String, method: bool, look: impl FnOnce(&mut Body<'_>)) {
        if !self.may_hide(vis, attrs) || name == "_" || name == "main" { return; }
        // Private or not, an `impl` inside a body is seen everywhere.
        let mut body = Body::new(self.local_macros);
        look(&mut body);
        if !body.ok { return; }
        self.calls.push_str(&body.kept);
        self.body_at = self.body_at.rotate_left(7) ^ body.at;
        self.body_own.append(&mut body.own);
        self.private.push(Found { within: format!("{:?}{}", self.modules, self.owner), range: whole.span().byte_range(), name, method, modules: self.modules.clone() });
    }

    fn may_hide(&self, vis: &syn::Visibility, attrs: &[syn::Attribute]) -> bool {
        let exported = attrs.iter().any(|a| ["no_mangle", "export_name", "link_section", "unsafe", "macro_use"].iter().any(|n| a.path().is_ident(n)));
        !self.sealed && !matches!(vis, syn::Visibility::Public(_)) && !exported && attrs.iter().all(|a| harmless(a) || a.path().is_ident("inline"))
    }

    fn nested(&mut self, closed: bool, sealed: bool, f: impl FnOnce(&mut Self)) {
        let before = (self.closed, self.sealed);
        self.closed |= closed;
        self.sealed |= sealed;
        f(self);
        (self.closed, self.sealed) = before;
    }

    fn data(&mut self, whole: &impl Spanned, vis: &syn::Visibility, attrs: &[syn::Attribute], name: &syn::Ident) {
        self.docs(attrs);
        // Derived code points at the type.
        if attrs.iter().any(|a| !harmless(a) && !a.path().is_ident("repr")) { self.visible(whole); }
        else if attrs.iter().all(harmless) { self.private(whole, vis, attrs, name.to_string()); }
    }
}

impl<'ast> Visit<'ast> for Bodies<'_> {
    // A library with dependents is never compiled with `cfg(test)`, so its test code does not exist for them.
    fn visit_item(&mut self, i: &'ast syn::Item) {
        if !self.sealed && attributes(i).iter().any(only_for_tests) { self.tests.push(i.span().byte_range()); return; }
        visit::visit_item(self, i);
    }
    fn visit_item_fn(&mut self, i: &'ast syn::ItemFn) {
        self.private_with(i, &i.vis, &i.attrs, i.sig.ident.to_string(), false, |b| b.visit_block(&i.block));
        self.function(i, &i.attrs, &i.sig, &i.block);
    }
    fn visit_impl_item_fn(&mut self, i: &'ast syn::ImplItemFn) { self.function(i, &i.attrs, &i.sig, &i.block); }
    fn visit_item_impl(&mut self, i: &'ast syn::ItemImpl) {
        self.docs(&i.attrs);
        // `type IntoIter = impl Iterator`: the bodies say what it is.
        let sealed = !i.attrs.iter().all(harmless) || i.items.iter().any(|x| matches!(x, syn::ImplItem::Type(t) if has_impl_or_macro(|f| f.visit_type(&t.ty))));
        if sealed { self.visible(i); }
        let owner = quote::ToTokens::to_token_stream(&i.self_ty).to_string() + &quote::ToTokens::to_token_stream(&i.generics).to_string();
        let outside = std::mem::replace(&mut self.owner, owner);
        self.nested(sealed || !only_lifetimes(&i.generics), sealed, |s| {
            if i.trait_.is_none() {
                for f in &i.items { if let syn::ImplItem::Fn(f) = f { s.private_with(f, &f.vis, &f.attrs, f.sig.ident.to_string(), true, |b| b.visit_block(&f.block)); } }
            }
            visit::visit_item_impl(s, i);
        });
        self.owner = outside;
    }
    fn visit_item_mod(&mut self, i: &'ast syn::ItemMod) {
        self.docs(&i.attrs);
        let sealed = !i.attrs.iter().all(harmless);
        if sealed { self.visible(i); }
        self.inline.insert(i.ident.to_string());
        self.modules.push(word(&i.ident.to_string()));
        self.nested(sealed, sealed, |s| visit::visit_item_mod(s, i));
        self.modules.pop();
    }
    // Default methods are generic over `Self`.
    fn visit_item_trait(&mut self, i: &'ast syn::ItemTrait) {
        self.docs(&i.attrs);
        if !i.attrs.iter().all(harmless) { self.visible(i); return; }
        for t in &i.items {
            if let syn::TraitItem::Const(c) = t && let Some((_, e)) = &c.default { self.worked_out(t, e); }
            let attrs = match t { syn::TraitItem::Fn(x) => &x.attrs, syn::TraitItem::Const(x) => &x.attrs, syn::TraitItem::Type(x) => &x.attrs, _ => continue };
            self.docs(attrs);
            if let syn::TraitItem::Fn(f) = t && let Some(b) = &f.default { self.soft(&f.attrs, &f.sig, b); self.visible(f); }
        }
    }
    fn visit_item_const(&mut self, i: &'ast syn::ItemConst) { self.docs(&i.attrs); self.worked_out(i, &i.expr); self.private_with(i, &i.vis, &i.attrs, i.ident.to_string(), false, |b| b.visit_expr(&i.expr)); }
    fn visit_item_static(&mut self, i: &'ast syn::ItemStatic) { self.docs(&i.attrs); self.worked_out(i, &i.expr); self.private_with(i, &i.vis, &i.attrs, i.ident.to_string(), false, |b| b.visit_expr(&i.expr)); }
    fn visit_item_type(&mut self, i: &'ast syn::ItemType) { self.docs(&i.attrs); self.private(i, &i.vis, &i.attrs, i.ident.to_string()); }
    fn visit_item_struct(&mut self, i: &'ast syn::ItemStruct) {
        self.data(i, &i.vis, &i.attrs, &i.ident);
        let sealed = !i.attrs.iter().all(|a| harmless(a) || only_std_derives(a) || a.path().is_ident("repr"));
        self.nested(false, sealed, |s| for f in &i.fields { s.docs(&f.attrs); });
    }
    fn visit_item_enum(&mut self, i: &'ast syn::ItemEnum) {
        self.data(i, &i.vis, &i.attrs, &i.ident);
        for v in &i.variants { if let Some((_, e)) = &v.discriminant { self.worked_out(e, e); } }
        let sealed = !i.attrs.iter().all(|a| harmless(a) || only_std_derives(a) || a.path().is_ident("repr"));
        self.nested(false, sealed, |s| for v in &i.variants { s.docs(&v.attrs); for f in &v.fields { s.docs(&f.attrs); } });
    }
    fn visit_item_union(&mut self, i: &'ast syn::ItemUnion) { self.data(i, &i.vis, &i.attrs, &i.ident); }
    fn visit_item_macro(&mut self, i: &'ast syn::ItemMacro) {
        self.visible(i);
        if i.attrs.iter().any(exports) {
            let mut h = blake3::Hasher::new();
            places_of(i.mac.tokens.clone(), &mut h);
            self.exported.places.push(first_word(&h));
            if let Some(n) = i.ident.as_ref().filter(|_| !i.attrs.iter().any(|a| a.path().is_ident("cfg") || a.path().is_ident("cfg_attr"))) { self.exported.names.push(n.to_string().trim_start_matches("r#").to_owned()); }
        }
        self.exported.nested |= names_export(i.mac.tokens.clone());
        let name = i.mac.path.segments.last().map(|s| s.ident.to_string()).unwrap_or_default();
        if writes_star(i.mac.tokens.clone(), name == "macro_rules") { self.open.insert("*".into()); }
        else if !is_harmless(&name, self.local_macros) { self.open.insert(format!("{:?}", self.modules)); }
    }
    fn visit_impl_item_macro(&mut self, i: &'ast syn::ImplItemMacro) { self.visible(i); }
    fn visit_impl_item_const(&mut self, i: &'ast syn::ImplItemConst) { self.docs(&i.attrs); self.worked_out(i, &i.expr); }
    fn visit_impl_item_type(&mut self, i: &'ast syn::ImplItemType) { self.docs(&i.attrs); }
    fn visit_item_use(&mut self, i: &'ast syn::ItemUse) {
        let mut leaves = Vec::new();
        let mut path = Vec::new();
        let mut always = Vec::new();
        use_leaves(&i.tree, &mut path, &mut leaves, &mut always);
        if has_glob(&i.tree) { glob_roots(&i.tree, true, &mut self.globs); if matches!(i.vis, syn::Visibility::Public(_)) { self.open.insert(format!("{:?}", self.modules)); } }
        if leaves.is_empty() || !self.may_hide(&i.vis, &i.attrs) { return; }
        let whole = i.span().byte_range();
        // `::a::X` is never the module `a` of this crate.
        let before = format!("{}{}", &self.source[whole.start..i.use_token.span.byte_range().start], if i.leading_colon.is_some() { "::" } else { "" });
        // A star and a trait without a name change what other code means and have no name to look for. They count, the names beside them do not.
        for a in always { self.calls.push_str(&format!("use {:?} {before} {a};\n", self.modules)); }
        self.imports.extend(leaves.into_iter().map(|(path, name)| Import { whole: whole.clone(), before: before.clone(), path, name, modules: self.modules.clone() }));
    }
}

fn exports(a: &syn::Attribute) -> bool { a.path().is_ident("macro_export") || a.path().is_ident("cfg_attr") && matches!(&a.meta, syn::Meta::List(l) if names_export(l.tokens.clone())) }
fn names_export(t: TokenStream) -> bool { t.into_iter().any(|t| match t { TokenTree::Ident(i) => i == "macro_export", TokenTree::Group(g) => names_export(g.stream()), _ => false }) }
fn places_of(t: TokenStream, h: &mut blake3::Hasher) {
    for t in t {
        let r = t.span().byte_range();
        h.update(&(r.start as u64).to_le_bytes()).update(&(r.end as u64).to_le_bytes());
        if let TokenTree::Group(g) = t { places_of(g.stream(), h); }
    }
}
fn first_word(h: &blake3::Hasher) -> u32 { let b = h.finalize(); u32::from_le_bytes([b.as_bytes()[0], b.as_bytes()[1], b.as_bytes()[2], b.as_bytes()[3]]) }

/// Collects (path, name in scope) of an import. Globs and `as _` go into `always`, as text.
fn use_leaves(t: &syn::UseTree, path: &mut Vec<String>, out: &mut Vec<(Vec<String>, String)>, always: &mut Vec<String>) {
    match t {
        syn::UseTree::Path(p) => { path.push(p.ident.to_string()); use_leaves(&p.tree, path, out, always); path.pop(); }
        syn::UseTree::Name(n) => {
            let name = if n.ident == "self" { path.last().cloned().unwrap_or_default() } else { n.ident.to_string() };
            let mut full = path.clone();
            if n.ident != "self" { full.push(name.clone()); }
            out.push((full, name));
        }
        syn::UseTree::Rename(r) if r.rename == "_" => always.push(format!("{}::{} as _", path.join("::"), r.ident)),
        syn::UseTree::Rename(r) => { let mut full = path.clone(); full.push(r.ident.to_string()); out.push((full, r.rename.to_string())); }
        syn::UseTree::Glob(_) => always.push(format!("{}::*", path.join("::"))),
        syn::UseTree::Group(g) => for t in &g.items { use_leaves(t, path, out, always); },
    }
}
fn has_glob(t: &syn::UseTree) -> bool {
    match t { syn::UseTree::Path(p) => has_glob(&p.tree), syn::UseTree::Glob(_) => true, syn::UseTree::Group(g) => g.items.iter().any(has_glob), _ => false }
}
/// First word of every path that ends in a star.
fn glob_roots(t: &syn::UseTree, first: bool, out: &mut BTreeSet<String>) {
    match t {
        syn::UseTree::Path(p) => if first { if has_glob(&p.tree) { out.insert(p.ident.to_string()); } },
        syn::UseTree::Group(g) => for t in &g.items { glob_roots(t, first, out); },
        syn::UseTree::Glob(_) => { out.insert("super".into()); }
        _ => {}
    }
}

/// A new trait in scope could change which method visible code calls. Functions, modules, constants and well-known types cannot.
fn surely_no_trait(path: &[String], name: &str) -> bool {
    let real = path.last().map_or(name, String::as_str);
    // Elsewhere a trait can be called `ext` or `GPIO`.
    let small = !real.chars().next().is_some_and(char::is_uppercase) || real.len() > 1 && !real.chars().any(char::is_lowercase);
    path.first().is_some_and(|r| r == "std" || r == "core" || r == "alloc") && (small || STD_TYPES.contains(&real))
}
const STD_TYPES: &[&str] = &[
    "HashMap", "HashSet", "BTreeMap", "BTreeSet", "VecDeque", "BinaryHeap", "LinkedList", "Arc", "Rc", "Weak", "Cell", "RefCell", "UnsafeCell", "OnceCell", "LazyCell",
    "Mutex", "RwLock", "Condvar", "Barrier", "Once", "OnceLock", "LazyLock", "Path", "PathBuf", "Duration", "Instant", "SystemTime", "Cow", "OsStr", "OsString", "File",
    "OpenOptions", "Command", "Stdio", "ExitCode", "Child", "PhantomData", "NonNull", "Range", "RangeInclusive", "Layout", "Box", "Vec", "String", "Pin", "Context", "Poll", "Waker",
    "TypeId", "ManuallyDrop", "MaybeUninit", "NonZero", "NonZeroU8", "NonZeroU32", "NonZeroU64", "NonZeroUsize", "BufReader", "BufWriter", "Cursor", "ErrorKind", "Entry", "Location",
    "Formatter", "Arguments", "Receiver", "Sender", "SyncSender", "JoinHandle", "Thread", "ThreadId", "CStr", "CString", "Utf8Error", "FromUtf8Error", "ParseIntError", "ParseFloatError",
];

fn only_std_derives(a: &syn::Attribute) -> bool {
    a.path().is_ident("derive") && a.parse_args_with(syn::punctuated::Punctuated::<syn::Path, syn::Token![,]>::parse_terminated).is_ok_and(|l| {
        l.iter().all(|p| ["Debug", "Clone", "Copy", "PartialEq", "Eq", "PartialOrd", "Ord", "Hash", "Default"].iter().any(|n| p.is_ident(n)) && !is_strange(p))
    })
}

/// Words that stand before `!` without being a macro.
const NO_MACRO: &[&str] = &["if", "while", "match", "return", "in", "else", "break", "yield", "move", "impl"];

/// Macros of others whose expansion names nothing of this crate that is not among their arguments, and does not ask for its place.
const KNOWN_MORE: &[&str] = &[
    "thread_local", "bitflags", "bitflags_match", "lazy_static", "cfg_if", "cfg_select", "assert_matches", "include", "macro_rules", "select", "join", "try_join", "tokio_join", "pin_mut", "offset_of", "size_of", "is_x86_feature_detected",
    "const_format_args", "try", "debug_assert_matches", "unreachable_unchecked", "indexmap", "indexset", "hashmap", "arrayvec", "concat_bytes", "asm", "global_asm", "naked_asm", "uuid", "new_key_type", "slotmap", "all_tuples", "all_tuples_enumerated", "all_tuples_with_size", "impl_downcast", "warn_once", "info_once", "error_once", "debug_once", "trace_once",
];
fn is_known(name: &str) -> bool { KNOWN.contains(&name) || KNOWN_MORE.contains(&name) }
/// See [`macro_names`] for `local`.
fn means_another(name: &str, local: &BTreeSet<String>) -> bool { local.contains(&format!("?{name}")) }
fn is_harmless(name: &str, local: &BTreeSet<String>) -> bool { is_known(name) && !means_another(name, local) }
/// Would a well-known macro be another one with one of these names?
pub fn hides_a_known_one(names: &BTreeSet<String>) -> bool { names.iter().any(|n| n.starts_with('?') || is_known(n)) }

/// What the `macro_rules!` macros of a file can write.
struct Macros<'a> { local: &'a BTreeSet<String>, plain: BTreeSet<u32>, writers: BTreeSet<u32> }
impl Macros<'_> {
    /// No item, no attribute that is not known, and no call but of macros that make expressions.
    fn is_plain(&self, t: TokenStream) -> bool {
        let (mut name, mut called, mut hash) = (None::<String>, None::<String>, false);
        for t in t {
            match t {
                TokenTree::Ident(i) => { (name, called, hash) = (Some(i.to_string()), None, false); }
                TokenTree::Punct(p) => { called = name.take().filter(|n| p.as_char() == '!' && !NO_MACRO.contains(&n.as_str())); hash = p.as_char() == '#' || hash && p.as_char() == '!'; }
                TokenTree::Literal(_) => (name, called, hash) = (None, None, false),
                TokenTree::Group(g) => {
                    if called.take().is_some_and(|m| !KNOWN.contains(&m.as_str()) || self.local.contains(&m) || means_another(&m, self.local)) || hash && unknown_attribute(g.stream()) || !self.is_plain(g.stream()) { return false; }
                    (name, hash) = (None, false);
                }
            }
        }
        true
    }
    /// Definitions among the tokens of another macro.
    fn nested(&mut self, t: TokenStream) {
        let mut last = [String::new(), String::new()];
        for t in t {
            if let TokenTree::Ident(i) = &t && last == ["macro_rules", "!"] { self.writers.insert(word(&i.to_string())); }
            last = [std::mem::take(&mut last[1]), t.to_string()];
            if let TokenTree::Group(g) = t { last[1].clear(); self.nested(g.stream()); }
        }
    }
}
impl<'ast> Visit<'ast> for Macros<'_> {
    fn visit_item_macro(&mut self, i: &'ast syn::ItemMacro) {
        if let Some(n) = &i.ident { let to = if !makes_items(i.mac.tokens.clone()) && self.is_plain(i.mac.tokens.clone()) { &mut self.plain } else { &mut self.writers }; to.insert(word(&n.to_string())); }
        self.nested(i.mac.tokens.clone());
    }
    fn visit_macro(&mut self, m: &'ast syn::Macro) { self.nested(m.tokens.clone()); }
}

/// Derives with the same property.
const KNOWN_DERIVES: &[&str] = &[
    "Debug", "Clone", "Copy", "PartialEq", "Eq", "PartialOrd", "Ord", "Hash", "Default", "Serialize", "Deserialize", "Serialize_repr", "Deserialize_repr", "Error", "Parser", "Subcommand", "Args", "ValueEnum",
    "Display", "From", "Into", "Deref", "DerefMut", "AsRef", "AsMut", "FromStr", "Add", "Sub", "Mul", "Div", "Neg", "Not", "Index", "IndexMut", "IntoIterator", "Constructor", "IsVariant", "Unwrap", "TryInto", "TryFrom",
    "EnumIter", "EnumString", "EnumCount", "AsRefStr", "IntoStaticStr", "VariantNames", "EnumDiscriminants", "EnumIs", "Pod", "Zeroable", "AnyBitPattern", "NoUninit", "CheckedBitPattern", "TransparentWrapper", "ByteEq", "ByteHash",
    "FromBytes", "IntoBytes", "KnownLayout", "Immutable", "Unaligned", "Zeroize", "ZeroizeOnDrop", "Diagnostic", "JsonSchema", "Builder", "TypedBuilder", "Educe", "Derivative", "Arbitrary", "FromPrimitive", "ToPrimitive", "SmartDefault", "Snafu", "EnumMessage", "RefCast", "RefCastCustom",
    "Component", "Resource", "Bundle", "Event", "EntityEvent", "Message", "Asset", "Reflect", "TypePath", "SystemParam", "SystemSet", "ScheduleLabel", "AppLabel", "States", "SubStates", "QueryData", "QueryFilter", "MapEntities", "VisitEntities",
    "VisitAssetDependencies", "FromTemplate", "ShaderType", "AsBindGroup", "ExtractComponent", "ExtractResource", "RenderLabel", "RenderSubGraph", "FromValue", "IntoValue",
];
/// Attributes that are no macro, belong to one of these derives, or are a macro with this property.
const KNOWN_ATTRIBUTES: &[&str] = &[
    "inline", "repr", "default", "derive", "test", "ignore", "should_panic", "macro_export", "global_allocator", "panic_handler", "link", "link_name", "target_feature", "used", "path", "derive_const", "bench", "no_implicit_prelude", "cfg_eval",
    "allow_internal_unstable", "rustc_diagnostic_item", "proc_macro", "proc_macro_derive", "proc_macro_attribute", "debugger_visualizer", "instruction_set", "no_link", "no_builtins", "coverage", "optimize", "type_const", "define_opaque",
    "serde", "serde_as", "error", "from", "source", "backtrace", "transparent", "clap", "arg", "command", "value", "group", "strum", "async_trait", "instrument", "bon", "builder", "setters", "getset", "zeroize", "bytemuck", "pin", "pin_project",
    "display", "into", "deref", "deref_mut", "as_ref", "educe", "derivative", "schemars", "num_enum", "snafu", "diagnostic", "help", "label", "source_code", "related", "arbitrary", "debug", "skip", "ref_cast_custom", "ref_cast", "nu_value",
    "reflect", "require", "component", "template", "entity_event", "event_target", "entities", "uniform", "texture", "sampler", "storage", "dependency", "bind_group_data", "bindless", "extract_app", "extract_component_filter",
    "extract_component_sync_target", "relationship", "relationship_target", "system_param", "query_data", "type_path", "type_name", "size", "align", "states",
];

/// What stands between `#[` and `]`: could it be a macro that is not known, or a derive of one?
fn unknown_attribute(t: TokenStream) -> bool {
    // `#[$meta]` in a macro of this crate: what it stands for is among the arguments of the call.
    if t.clone().into_iter().next().is_some_and(|t| matches!(t, TokenTree::Punct(p) if p.as_char() == '$')) { return false; }
    let Ok(m) = syn::parse2::<syn::Meta>(t) else { return true };
    fn unknown(m: syn::Meta) -> bool {
        let Some(last) = m.path().segments.last().map(|s| s.ident.to_string()) else { return true };
        let paths = |l: &syn::MetaList| l.parse_args_with(syn::punctuated::Punctuated::<syn::Path, syn::Token![,]>::parse_terminated);
        match (last.as_str(), &m) {
            ("derive", syn::Meta::List(l)) => paths(l).map_or(true, |l| l.iter().any(|p| is_strange(p) || p.segments.last().is_none_or(|s| !KNOWN_DERIVES.contains(&s.ident.to_string().as_str())))),
            ("cfg_attr", syn::Meta::List(l)) => l.parse_args_with(syn::punctuated::Punctuated::<syn::Meta, syn::Token![,]>::parse_terminated).map_or(true, |l| l.into_iter().skip(1).any(unknown)),
            ("unsafe", _) => false,
            _ => return (is_strange(m.path()) || !KNOWN_ATTRIBUTES.contains(&last.as_str())) && !harmless(&syn::Attribute { pound_token: Default::default(), style: syn::AttrStyle::Outer, bracket_token: Default::default(), meta: m }),
        }
    }
    unknown(m)
}

/// The calls of macros in here that are not known, with their arguments. Those of a known one can hold them.
/// `true`: one of them is not from this crate.
fn unknown_calls(t: TokenStream, local: &BTreeSet<String>, out: &mut String) -> bool {
    let mut foreign = false;
    // `a::b` before the mark, and the macro after it.
    let (mut path, mut called) = (String::new(), None::<String>);
    for t in t {
        match t {
            TokenTree::Ident(i) => { let i = i.to_string(); if !path.ends_with(':') { path.clear(); } path.push_str(&i); called = None; }
            TokenTree::Punct(p) if p.as_char() == ':' => { path.push(':'); called = None; }
            TokenTree::Punct(p) => { called = Some(std::mem::take(&mut path)).filter(|n| p.as_char() == '!' && !n.is_empty() && !NO_MACRO.contains(&n.as_str())); }
            TokenTree::Literal(_) => { path.clear(); called = None; }
            TokenTree::Group(g) => {
                path.clear();
                if let Some(n) = called.take() && let last = n.rsplit(':').next().unwrap_or_default() && (!KNOWN.contains(&last) || local.contains(last) || means_another(last, local)) {
                    out.push_str(&format!("{n}!{}\n", g.stream()));
                    foreign |= !local.contains(last) || means_another(last, local);
                } else { foreign |= unknown_calls(g.stream(), local, out); }
            }
        }
    }
    foreign
}

/// Every word before a `!`.
fn called_names(t: TokenStream, out: &mut BTreeSet<String>) {
    let mut name = None;
    for t in t {
        match t {
            TokenTree::Ident(i) => name = Some(i.to_string()),
            TokenTree::Punct(p) => if let Some(n) = name.take() && p.as_char() == '!' { out.insert(n); },
            TokenTree::Literal(_) => name = None,
            TokenTree::Group(g) => { name = None; called_names(g.stream(), out); }
        }
    }
}

/// Where every token stands.
fn all_places(t: TokenStream, h: u32) -> u32 {
    t.into_iter().fold(h, |h, t| { let h = mix(h, t.span().start()); if let TokenTree::Group(g) = t { mix(all_places(g.stream(), h), g.span_close().start()) } else { h } })
}

/// An attribute the compiler itself understands and that does not make the body visible.
fn harmless(a: &syn::Attribute) -> bool {
    let p = a.path();
    if p.segments.first().is_some_and(|s| p.segments.len() > 1 && (s.ident == "clippy" || s.ident == "rustfmt" || s.ident == "diagnostic")) { return true; }
    let Some(name) = p.get_ident().map(ToString::to_string) else { return false };
    match name.as_str() {
        "doc" | "allow" | "warn" | "deny" | "forbid" | "expect" | "must_use" | "cold" | "cfg" | "deprecated" | "no_mangle" | "export_name"
        | "link_section" | "track_caller" | "automatically_derived" | "non_exhaustive" | "path" | "feature" | "no_std" | "recursion_limit"
        | "type_length_limit" | "crate_type" | "crate_name" | "windows_subsystem" | "macro_use" | "warn_unused" => true,
        // `#[unsafe(no_mangle)]`
        "unsafe" => a.parse_args::<syn::Meta>().is_ok_and(|m| m.path().is_ident("no_mangle") || m.path().is_ident("export_name") || m.path().is_ident("link_section")),
        "inline" => a.parse_args::<syn::Ident>().is_ok_and(|i| i == "never"),
        // `#![cfg_attr(docsrs, feature(..))]` and lints; anything else could be a macro.
        "cfg_attr" => a.parse_args_with(syn::punctuated::Punctuated::<syn::Meta, syn::Token![,]>::parse_terminated).is_ok_and(|l| {
            l.iter().skip(1).all(|m| ["doc", "allow", "warn", "deny", "forbid", "expect", "feature", "no_std", "must_use", "deprecated", "cold", "track_caller"].iter().any(|n| m.path().is_ident(n)))
        }),
        _ => false,
    }
}

/// `#[cfg(test)]`, `#[cfg(all(test, ..))]`
pub fn only_for_tests(a: &syn::Attribute) -> bool {
    a.path().is_ident("cfg") && a.parse_args::<syn::Meta>().is_ok_and(|m| match &m {
        syn::Meta::Path(p) => p.is_ident("test"),
        syn::Meta::List(l) if l.path.is_ident("all") => l.parse_args_with(syn::punctuated::Punctuated::<syn::Meta, syn::Token![,]>::parse_terminated).is_ok_and(|l| l.iter().any(|m| m.path().is_ident("test") && matches!(m, syn::Meta::Path(_)))),
        _ => false,
    })
}

pub fn attributes(i: &syn::Item) -> &[syn::Attribute] {
    use syn::Item::*;
    match i {
        Const(x) => &x.attrs, Enum(x) => &x.attrs, ExternCrate(x) => &x.attrs, Fn(x) => &x.attrs, ForeignMod(x) => &x.attrs, Impl(x) => &x.attrs, Macro(x) => &x.attrs, Mod(x) => &x.attrs,
        Static(x) => &x.attrs, Struct(x) => &x.attrs, Trait(x) => &x.attrs, TraitAlias(x) => &x.attrs, Type(x) => &x.attrs, Union(x) => &x.attrs, Use(x) => &x.attrs, _ => &[],
    }
}

fn only_lifetimes(g: &syn::Generics) -> bool { g.params.iter().all(|p| matches!(p, syn::GenericParam::Lifetime(_))) }

fn plain_signature(s: &syn::Signature) -> bool {
    s.constness.is_none() && s.asyncness.is_none() && only_lifetimes(&s.generics) && !has_impl_or_macro(|f| f.visit_signature(s))
}

/// `impl Trait`, or a macro in type position, which may expand to it.
fn has_impl_or_macro(look: impl FnOnce(&mut FindImpl)) -> bool {
    let mut f = FindImpl(false);
    look(&mut f);
    f.0
}
struct FindImpl(bool);
impl<'ast> Visit<'ast> for FindImpl {
    fn visit_type_impl_trait(&mut self, _: &'ast syn::TypeImplTrait) { self.0 = true; }
    fn visit_macro(&mut self, _: &'ast syn::Macro) { self.0 = true; }
}

/// Looks for things in a body that reach outside: `impl` blocks, exported macros, modules, and macros that could make them.
struct Body<'a> { ok: bool, kept: String, /** See [`Facts::body_at`]. */ at: u32, /** See [`Facts::body_own`]. */ own: Vec<(u32, u32)>, local_macros: &'a BTreeSet<String>, types: HashSet<String> }

impl<'a> Body<'a> { fn new(local_macros: &'a BTreeSet<String>) -> Self { Self { ok: true, kept: String::new(), at: 0, own: Vec::new(), local_macros, types: HashSet::new() } } }

/// Traits with so many implementations that one more for a type nobody outside can name decides nothing there.
const COMMON_TRAITS: &[&str] = &["Debug", "Display", "Default", "Drop", "Iterator", "Clone", "Copy", "PartialEq", "Eq", "Hash", "PartialOrd", "Ord"];

impl Body<'_> {
    fn called(&mut self, m: &syn::Macro, foreign: bool) {
        let tokens = quote::ToTokens::to_token_stream(m);
        // The arguments of one of this crate can be a whole item.
        if foreign || makes_items(m.tokens.clone()) { self.at = all_places(tokens, self.at); return; }
        let mut names = BTreeSet::new();
        called_names(tokens.clone(), &mut names);
        let at = all_places(tokens, 0);
        self.own.extend(names.iter().filter(|n| self.local_macros.contains(*n)).map(|n| (word(n), at)));
    }
}

impl<'ast> Visit<'ast> for Body<'_> {
    fn visit_block(&mut self, b: &'ast syn::Block) {
        let outside = self.types.clone();
        for s in &b.stmts {
            match s {
                syn::Stmt::Item(syn::Item::Struct(x)) => { self.types.insert(x.ident.to_string()); }
                syn::Stmt::Item(syn::Item::Enum(x)) => { self.types.insert(x.ident.to_string()); }
                _ => {}
            }
        }
        visit::visit_block(self, b);
        self.types = outside;
    }
    fn visit_item(&mut self, i: &'ast syn::Item) {
        let attrs = match i {
            syn::Item::Use(x) => &x.attrs,
            syn::Item::Const(x) => &x.attrs,
            syn::Item::Static(x) => &x.attrs,
            syn::Item::Fn(x) => &x.attrs,
            syn::Item::Struct(x) => &x.attrs,
            syn::Item::Enum(x) => &x.attrs,
            syn::Item::Type(x) => &x.attrs,
            syn::Item::Impl(x) => {
                let local = matches!(&*x.self_ty, syn::Type::Path(p) if p.qself.is_none() && p.path.get_ident().is_some_and(|n| self.types.contains(&n.to_string())));
                let common = x.trait_.as_ref().is_none_or(|(_, t, _)| t.segments.last().is_some_and(|s| COMMON_TRAITS.iter().any(|c| s.ident == c)));
                if !local || !common { self.ok = false; return; }
                &x.attrs
            }
            _ => { self.ok = false; return; }
        };
        if attrs.iter().any(|a| ["no_mangle", "export_name", "link_section", "unsafe"].iter().any(|n| a.path().is_ident(n))) { self.ok = false; }
        visit::visit_item(self, i);
    }
    fn visit_attribute(&mut self, a: &'ast syn::Attribute) {
        if !harmless(a) && !only_std_derives(a) && !["inline", "rustfmt", "repr", "default"].iter().any(|n| a.path().is_ident(n)) { self.ok = false; }
    }
    fn visit_macro(&mut self, m: &'ast syn::Macro) {
        let name = m.path.segments.last().map(|s| s.ident.to_string()).unwrap_or_default();
        if KNOWN.contains(&name.as_str()) && !self.local_macros.contains(&name) && !means_another(&name, self.local_macros) && !makes_items(m.tokens.clone()) {
            let before = self.kept.len();
            let foreign = unknown_calls(m.tokens.clone(), self.local_macros, &mut self.kept);
            if self.kept.len() > before { self.called(m, foreign); }
            return;
        }
        // The arguments of one of this crate can hold a call of another one.
        self.called(m, !self.local_macros.contains(&name) || means_another(&name, self.local_macros) || unknown_calls(m.tokens.clone(), self.local_macros, &mut String::new()));
        // An unknown macro: the call itself stays part of the interface.
        for s in &m.path.segments { self.kept.push_str(&s.ident.to_string()); self.kept.push(':'); }
        self.kept.push('!');
        self.kept.push_str(&m.tokens.to_string());
        self.kept.push('\n');
    }
    fn visit_expr(&mut self, e: &'ast syn::Expr) {
        if matches!(e, syn::Expr::Verbatim(_)) { self.ok = false; }
        visit::visit_expr(self, e);
    }
}

fn makes_items(t: TokenStream) -> bool {
    t.into_iter().any(|t| match t {
        TokenTree::Ident(i) => ["impl", "macro_rules", "mod", "extern", "trait", "derive", "struct", "enum", "union"].iter().any(|n| i == n),
        TokenTree::Group(g) => makes_items(g.stream()),
        _ => false,
    })
}

/// Macros that expand to expressions only.
const KNOWN: &[&str] = &[
    "print", "println", "eprint", "eprintln", "format", "format_args", "write", "writeln", "panic", "assert", "assert_eq", "assert_ne",
    "debug_assert", "debug_assert_eq", "debug_assert_ne", "unreachable", "todo", "unimplemented", "vec", "matches", "dbg", "concat", "stringify",
    "line", "column", "file", "module_path", "env", "option_env", "include_str", "include_bytes", "cfg", "compile_error", "addr_of", "addr_of_mut",
    "ready", "pin", "trace", "debug", "info", "warn", "error", "log", "event", "span", "trace_span", "debug_span", "info_span", "warn_span",
    "error_span", "bail", "ensure", "anyhow", "eyre", "json", "smallvec", "quote", "quote_spanned", "parse_quote", "format_ident",
];

/// The source as if `env!` gave another text where it gives a path. `None`: the source can ask for a path in a way this does not understand.
pub fn elsewhere(text: &str) -> Option<String> {
    let is_path = |name: &str| std::env::var(name).is_ok_and(|v| v.contains(['/', '\\']));
    // Another name for the macro, and the path that `file!` gives.
    if ["env as ", "file!", "caller()", "include!"].iter().any(|w| text.contains(w)) { return None; }
    let mut out = String::with_capacity(text.len() + 64);
    let mut rest = text;
    while let Some(at) = rest.find("env!") {
        let option = rest[..at].ends_with("option_");
        let start = if option { at - "option_".len() } else { at };
        // `my_env!` is another macro, and nobody knows what it does.
        if rest[..start].chars().next_back().is_some_and(|c| c.is_alphanumeric() || c == '_') { return None; }
        let inner = rest[at + 4..].trim_start().strip_prefix('(')?.trim_start().strip_prefix('"')?;
        let (name, end) = inner.split_once('"')?;
        if !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') { return None; }
        let end = end.trim_start().strip_prefix(',').unwrap_or(end).trim_start();
        // `env!("X", "message")`
        let end = match end.strip_prefix('"') { Some(m) => m.split_once('"').filter(|(m, _)| !m.contains('\\'))?.1.trim_start(), None => end };
        let end = end.strip_prefix(')')?;
        if is_path(name) {
            out.push_str(&rest[..start]);
            out.push_str(if option { "Some(\"another folder\")" } else { "\"another folder\"" });
        } else { out.push_str(&rest[..rest.len() - end.len()]); }
        rest = end;
    }
    out.push_str(rest);
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn show(s: &str) -> Shown { Shown::of(&BTreeMap::from([("a.rs".to_owned(), of(s, &macro_names(s, &World::default()), true))]), &|p| p == "crate::known::Kind" || p == "crate::b::helper" || p == "crate::x::two") }
    /// Nothing that any other crate may see.
    fn t(a: &str, b: &str) -> bool { let c = show(a).compare(&show(b), false); c.hard.is_none() && c.bodies.is_empty() }

    #[test]
    fn plain_bodies_do_not_count() {
        for (a, b) in [
            ("pub fn a(x: u8) -> u8 { x }", "pub fn a(x: u8) -> u8 { println!(\"{x}\"); x + 1 }"),
            ("struct S; impl S { pub fn a(&self) -> u8 { 1 } }", "struct S; impl S { pub fn a(&self) -> u8 { 2 } }"),
            ("impl<'a> S<'a> { pub fn a(&'a self) { b() } }", "impl<'a> S<'a> { pub fn a(&'a self) { c() } }"),
            ("impl Iterator for S { fn next(&mut self) { 1 } }", "impl Iterator for S { fn next(&mut self) { 2 } }"),
            ("pub mod m { pub fn a() { 1; } }", "pub mod m { pub fn a() { 2; } }"),
            ("#[cfg(test)] mod t { struct A; }", "#[cfg(test)] mod t { struct B; }"),
            ("pub fn a() { }", "pub fn a() { } #[cfg(all(test, unix))] mod t { use super::*; } #[cfg(test)] use x::*;"),
            ("pub fn a() {} // one", "pub fn a() {\n}\n// two"),
            ("pub fn a() { #[derive(Debug, Clone)] enum A { B } }", "pub fn a() { #[derive(Debug)] struct A(u8); impl A { fn x(&self) { } } impl Drop for A { fn drop(&mut self) { } } }"),
        ] { assert!(t(a, b), "{a}  <>  {b}"); }
    }
    #[test]
    fn private_items_nobody_visible_names_do_not_count() {
        for (a, b) in [
            ("pub fn a() { }", "pub fn a() { b(1) } fn b(x: u8) { }"),
            ("pub fn a() { } fn b<T>(t: T) { 1; }", "pub fn a() { } fn b<T>(t: T) { 2; }"),
            ("pub fn a() { } pub(crate) const X: u8 = 1;", "pub fn a() { } pub(crate) const X: u8 = 2;"),
            ("impl S { pub fn a() { } }", "impl S { pub fn a() { } fn b(&self) -> u8 { 1 } }"),
            ("pub fn a() { }", "use std::collections::HashMap; pub fn a() { HashMap::new(); }"),
            ("pub fn a() { }", "use crate::b::Thing; pub fn a() { Thing.x(); }"),
            ("pub fn g<T>() { }", "use crate::b::helper; pub fn g<T>() { }"),
            // Known from elsewhere to be a type.
            ("pub fn g<X>(x: X) { x.len() }", "use crate::known::Kind; pub fn g<X>(x: X) { x.len() }"),
            // Names behind a dot, after `fn` and in a definition are not the private function.
            ("impl T for S { fn run(&self) { } } pub fn g<X>(x: X) { x.run() }", "impl T for S { fn run(&self) { } } pub fn g<X>(x: X) { x.run() } fn run(a: u8) { }"),
            ("use crate::x::{Len, one}; pub fn g<X>(x: X) { x.len() }", "use crate::x::{Len, one, two}; pub fn g<X>(x: X) { x.len() }"),
            ("pub fn g<X>(x: X) { x.len() }", "use crate::x::Thing; pub fn g<X>(x: X) { x.len() } fn p(t: Thing) { }"),
            ("pub fn g<X>(x: X) { x.len() }", "use crate::x::Thing; pub fn g<X>(x: X) { x.len() } fn p() { match y() { Thing::Red => 1, _ => 2 } }"),
            ("struct P { a: u8 } pub fn a() { }", "struct P { a: u16 } pub fn a() { }"),
            ("/// one\npub struct S;", "/// two\npub struct S;"),
            ("//! one\npub struct S;", "//! two\npub struct S;"),
            ("//! one\n#![forbid(unsafe_code)]\npub mod m { //! one\n }", "//! two\n#![forbid(unsafe_code)]\npub mod m { //! two\n }"),
            ("pub struct S { /// one\n a: u8 }", "pub struct S { /// two\n a: u8 }"),
        ] { assert!(t(a, b), "{a}  <>  {b}"); }
    }
    #[test]
    fn private_items_that_visible_code_names_count() {
        for (a, b) in [
            ("pub fn g<T>() { b(1) } fn b(x: u8) { }", "pub fn g<T>() { b(1) } fn b(x: u16) { }"),
            ("pub fn g<T>() { b(1) } fn b<T>(x: T) { c() } fn c() -> u8 { }", "pub fn g<T>() { b(1) } fn b<T>(x: T) { c() } fn c() -> u16 { }"),
            ("const X: usize = 1; pub struct S([u8; X]);", "const X: usize = 2; pub struct S([u8; X]);"),
            ("#[derive(Deserialize)] pub struct S { #[serde(default = \"d\")] a: u8 } fn d() -> u8 { 1 }", "#[derive(Deserialize)] pub struct S { #[serde(default = \"d\")] a: u8 } fn d() -> u16 { 1 }"),
            ("struct P { a: u8 } pub struct Q(P);", "struct P { a: u16 } pub struct Q(P);"),
            ("use a::X; pub fn f(x: X) { }", "use b::X; pub fn f(x: X) { }"),
            // A trait in scope may change what `x.len()` means.
            ("pub fn g<T>(x: T) { x.len() }", "use crate::b::Len; pub fn g<T>(x: T) { x.len() }"),
            ("pub fn a() { } mod m { use super::*; pub fn g<T>(x: T) { x.len() } }", "use crate::b::Len; pub fn a() { } mod m { use super::*; pub fn g<T>(x: T) { x.len() } }"),
            ("macro_rules! m { () => { b() } } fn b() -> u8 { 1 }", "macro_rules! m { () => { b() } } fn b() -> u16 { 1 }"),
            ("#[no_mangle] fn b() -> u8 { 1 }", "#[no_mangle] fn b() -> u16 { 1 }"),
            ("impl S { fn b(&self) -> u8 { 1 } #[inline] pub fn a(&self) { self.b() } }", "impl S { fn b(&self) -> u16 { 1 } #[inline] pub fn a(&self) { self.b() } }"),
            ("fn p() { impl X for Y { } }", "fn p() { impl X for Z { } }"),
            ("fn p<T>() { unknown!(1) }", "fn p<T>() { unknown!(2) }"),
            ("const P: u8 = { impl X for Y { } 1 };", "const P: u8 = { impl X for Z { } 1 };"),
            ("impl S { fn b(&self) -> u8 { 1 } pub fn a<T>(&self) { self.b() } }", "impl S { fn b(&self) -> u16 { 1 } pub fn a<T>(&self) { self.b() } }"),
            ("pub fn g<T>(e: usize) { 0..b() } fn b() -> usize { 1 }", "pub fn g<T>(e: usize) { 0..b() } fn b() -> u8 { 1 }"),
            ("#[derive(Serialize)] pub struct S { #[serde(with = \"secs\")] a: u8 } mod secs { pub(super) fn serialize<S>(s: S) { 1 } }", "#[derive(Serialize)] pub struct S { #[serde(with = \"secs\")] a: u8 } mod secs { pub(super) fn serialize<S>(s: S) { 2 } }"),
            ("paste! { pub fn g() { [<ge t>]() } } fn get() -> u8 { 1 }", "paste! { pub fn g() { [<ge t>]() } } fn get() -> u16 { 1 }"),
            ("use a::x; pub fn g<T>() { x() }", "use b::x; pub fn g<T>() { x() }"),
            ("pub fn g<X>(x: X) { x.len() }", "use crate::x::Thing; pub fn g<X>(x: X) { x.len() } fn p(t: &dyn Thing) { }"),
            ("#[thing] impl S { /// one\n fn b() { } }", "#[thing] impl S { /// two\n fn b() { } }"),
            ("#[derive(Parser)] pub struct S { /// one\n a: u8 }", "#[derive(Parser)] pub struct S { /// two\n a: u8 }"),
        ] { assert!(!t(a, b), "{a}  <>  {b}"); }
    }
    #[test]
    fn visible_bodies_count() {
        for (a, b) in [
            ("pub fn a<T>(x: T) { 1; }", "pub fn a<T>(x: T) { 2; }"),
            ("pub fn a(x: impl Fn()) { 1; }", "pub fn a(x: impl Fn()) { 2; }"),
            ("pub fn a() -> impl Fn() { || 1; }", "pub fn a() -> impl Fn() { || 2; }"),
            ("pub fn a() -> Box<impl Fn()> { 1 }", "pub fn a() -> Box<impl Fn()> { 2 }"),
            ("pub const fn a() -> u8 { 1 }", "pub const fn a() -> u8 { 2 }"),
            ("pub async fn a() -> u8 { 1 }", "pub async fn a() -> u8 { 2 }"),
            ("#[inline] pub fn a() { 1; }", "#[inline] pub fn a() { 2; }"),
            ("#[inline(always)] pub fn a() { 1; }", "#[inline(always)] pub fn a() { 2; }"),
            ("#[some::macro_] fn a() { 1; }", "#[some::macro_] fn a() { 2; }"),
            ("#[cfg_attr(x, inline)] fn a() { 1; }", "#[cfg_attr(x, inline)] fn a() { 2; }"),
            ("trait T { fn a() { 1; } }", "trait T { fn a() { 2; } }"),
            ("impl<T> S<T> { pub fn a() { 1; } }", "impl<T> S<T> { pub fn a() { 2; } }"),
            ("impl<const N: usize> S<N> { pub fn a() { 1; } }", "impl<const N: usize> S<N> { pub fn a() { 2; } }"),
            ("#[async_trait] impl S { fn a() { 1; } }", "#[async_trait] impl S { fn a() { 2; } }"),
            ("pub const A: u8 = { 1 };", "pub const A: u8 = { 2 };"),
            ("const _: () = { 1 };", "const _: () = { 2 };"),
            ("m! { fn a() { 1; } }", "m! { fn a() { 2; } }"),
            ("macro_rules! m { () => { fn a() { 1; } } }", "macro_rules! m { () => { fn a() { 2; } } }"),
            ("pub fn a() { impl X for Y {} }", "pub fn a() { impl X for Z {} }"),
            ("pub fn a() { mod m { } }", "pub fn a() { }"),
            ("pub fn a() { struct A; impl Shape for A { } }", "pub fn a() { struct A; impl Shape for A { fn b() { } } }"),
            ("pub fn a() { #[derive(Serialize)] struct A; }", "pub fn a() { #[derive(Serialize)] struct B; }"),
            ("pub fn a() { unknown!(1) }", "pub fn a() { unknown!(2) }"),
            ("pub fn a() { #[no_mangle] fn b() {} }", "pub fn a() { #[no_mangle] fn c() {} }"),
            ("pub fn a() { println!(\"{}\", { impl X for Y {} 1 }) }", "pub fn a() { println!(\"{}\", { impl X for Z {} 1 }) }"),
            ("fn a() {}", "pub fn a() {}"),
            ("pub fn a() { }", "pub fn a() { } #[cfg(any(test, unix))] pub mod t { }"),
            ("pub fn a() { }", "pub fn a() { } #[cfg(not(test))] pub mod t { }"),
            ("pub struct A(u8);", "pub struct A(u16);"),
            ("pub fn a() { }", "pub fn a() -> u8 { }"),
            ("use a::*;", "use b::*;"),
            ("impl T for A { }", "impl T for A { } impl T for B { }"),
        ] { assert!(!t(a, b), "{a}  <>  {b}"); }
    }
    #[test]
    fn only_the_unknown_call_among_known_ones_counts() {
        let f = |text: &str, n: &str| format!("pub fn a() {{ vec![format!(\"{text}\"), format!(\"{{}}\", x::made!({n})), 1 != 2] }}");
        assert!(t(&f("one", "1"), &f("two", "1")));
        assert!(!t(&f("one", "1"), &f("one", "2")));
        assert!(!t(&f("one", "1"), &f("one", "1").replace("x::", "y::")));
    }
    /// The place of a value counts only when something in it could ask for the place.
    /// A macro of another crate can write the line of anything it gets as a number.
    #[test]
    fn what_a_macro_gets_counts_with_its_place() {
        let hard = |a: &str| show(&a.replace('@', "")).compare(&show(&a.replace('@', "\n")), false).hard.is_some();
        for a in ["@#[derive(other::D)] pub struct S;", "#[derive(other::D)] pub struct S {@ pub a: u8 }", "#[derive(other::D)] pub struct S { pub a: u8 @}", "@#[other::x] fn p() {}", "pub struct S; impl S {@ #[other::x] pub fn a() {} }",
            "pub trait T {@ #[other::x] fn a(); }", "@other::m!(a);", "other::m!(a @ b);", "pub fn g<T>() {@ other::m!(); }", "pub fn g<T>() {@ #[derive(other::D)] struct S; }",
            "@#[derive(mac::Clone)] pub struct S;", "use mac::Clone;@ #[derive(Clone)] pub struct S;", "@#[mac::instrument] pub fn a() {}", "use mac::instrument;@ #[instrument] pub fn a() {}",
            "macro_rules! m { ($($t:tt)*) => { $($t)* } }@ m!(#[derive(other::D)] pub struct S;);", "macro_rules! m { ($($t:tt)*) => { $($t)* } } m! {@ #[derive(other::D)] pub struct S; }",
            "macro_rules! m { ($t:expr) => { other::x!($t) } } pub fn g<T>() { m!(@1); }", "bitflags! {@ #[derive(other::D)] pub struct S: u8 { } }"] { assert!(hard(a), "{a}"); }
        for a in ["@#[derive(Clone, Serialize)] pub struct S;", "@#[inline] pub fn a() {}", "use tracing::instrument;@ #[instrument] pub fn a() {}", "@#[derive(serde::Serialize)] pub struct S;", "#[derive(other::D)] pub struct S;@ pub fn a() {}", "pub fn g<T>() {@ m!(); } macro_rules! m { () => { 1 } }", "@pub fn a() { other::m!(); }"] { assert!(!hard(a), "{a}"); }
        let of = |s: &str| BTreeMap::from([("a.rs".to_owned(), of(s, &macro_names(s, &World::default()), true))]);
        let moved = |a: &str| body_calls_moved(&of(&a.replace('@', "")), &of(&a.replace('@', "\n")));
        for a in ["@pub fn a() { other::m!(); }", "pub fn a() { other::m!(1,@ 2); }", "pub fn a() { println!(\"{}\",@ other::m!()); }", "macro_rules! m { () => { other::x!() } }@ pub fn a() { m!(); }", "macro_rules! m { ($t:expr) => { $t } }@ pub fn a() { m!(other::x!()); }",
            "macro_rules! m { () => { impl S { pub const V: u32 = line!(); } } }@ pub fn a() { m!(); }", "macro_rules! m { () => { n!() } }@ pub fn a() { println!(\"{}\", m!()); }", "macro_rules! m { () => { impl S {} } }@ pub fn a<T>() { m!(); }",
            "macro_rules! m { ($($t:tt)*) => { $($t)* } }@ pub fn a() { m!(impl S {}); }", "@pub fn a() { mac::event!(1); }", "use mac::event;@ pub fn a() { event!(1); }", "use mac::event;@ const A: u32 = { event!(1); 1 };",
            "macro_rules! m { ($t:ty) => { 1 } }@ pub fn a() -> u32 { other::m!(crate::S); m!(u8) }"] { assert!(moved(a), "{a}"); }
        for a in ["pub fn a() { other::m!(); }@ pub fn b() { println!(); }", "macro_rules! m { () => { 1 } }@ pub fn a() { m!(); vec![m!()]; }", "use tracing::event;@ pub fn a() { event!(1); log::info!(\"a\"); }"] { assert!(!moved(a), "{a}"); }
        let names = |s: &str| macro_names(s, &World::default()).into_iter().collect::<Vec<_>>().join(" ");
        for (s, n) in [("use mac::event;", "?event"), ("pub use ::mac::{a::{info}, b as warn, self};", "?info ?warn"), ("use { log::info, /* ; */ mac::{ // }\n event} };", "?event"), ("use tracing::{self, event, info as other};", ""), ("::mac::event !(1)", "?event"),
            ("mac :: event!(1)", "?event"), ("use mac::{Builder, instrument, Other}; use serde::Serialize;", "?Builder ?instrument"), ("std::println!(); $crate::format!(); bevy::log::info!()", ""), ("a != b; x.use_event; reuse; '!'; \"use\"", ""), ("macro_rules! m {} m!() mac::m!()", "?m m"), ("m!() mac::m!()", "")] { assert_eq!(names(s), n, "{s}"); }
    }
    #[test]
    fn a_value_that_calls_nothing_has_no_place() {
        let asks = "#[track_caller] pub const fn here() -> u32 { std::panic::Location::caller().line() }\nmacro_rules! at { () => { here() } }\n";
        let moved = |item: &str| t(&format!("{asks}{item}"), &format!("{asks}// a comment\n{item}"));
        for item in ["pub const X: u32 = 3;", "pub static X: u32 = 1 << 3;", "pub const X: i8 = -(1 + 2) as i8;", "pub const X: &[u8] = &[1, 2];", "pub const X: S = S { a: OTHER, b: (1, u8::MAX) };", "pub const X: [u8; 4] = [0; 4];",
            "pub fn a(x: &[Entity]) { }", "impl Deref for S { type Target = [Entity]; }", "pub struct S([u8; 4], [u8; crate::N]);", "pub enum K { A = 4, B = 1 | 2 }", "pub trait T { const N: usize; const M: usize = 1; }", "impl<X> S<X> { pub const N: usize = X::N; }",
            "pub const fn a() -> u8 { 1 }", "pub const fn a() { }", "pub const fn new() -> S { S { a: 0 } }", "pub struct S(N<4>, N<{ 5 }>);", "all_tuples!(make, 0, 15, P);", "bitflags! { pub struct F: u32 { const A = 1 << 0; const B = 2; } }"] { assert!(moved(item), "{item}"); }
        for item in ["pub const X: u32 = here();", "pub const X: u32 = at!();", "pub const X: u32 = S.f();", "pub const X: u32 = A + B;", "pub const X: u32 = -A;", "pub const X: u32 = *A;", "pub const X: u32 = A[0];", "pub const X: u32 = A.b;", "pub const X: &u32 = &A;",
            "pub const X: S = S(1);", "pub const X: S = S { a: here() };", "pub const X: S = S { a: 1, ..here() };", "pub const X: u32 = { let a = 1; a };", "pub const X: u32 = const { here() };", "pub const X: fn() -> u32 = || 1;", "pub const X: u32 = if A { 1 } else { here() };", "pub const X: &[u32] = &[1, here()];",
            "pub const X: [u8; 4] = [here(); 4];", "pub const X: u32 = N::<{ here() }>::V;", "pub const X: Option<u32> = f()?;", "pub static X: u32 = here();", "pub enum K { A = here() as isize }", "pub trait T { const M: u32 = here(); }", "impl<X> S<X> { pub const N: u32 = X::here(); }", "pub const fn a() -> u32 { here() }",
            "pub struct S([u8; here() as usize]);", "pub struct S([u8; { here() as usize }]);", "pub fn a(x: [u8; A * 2]) { }", "pub struct S(N<{ here() }>);", "pub type T = N<{ [here()][0] }>;", "pub struct S<const L: u32 = { here() }>;", "make! { [u8, here()] }", "make! { pub const E: u32 = here(); }", "make! { pub type T = N<{ here::<u8>() }>; }", "make! { pub enum K { B = here() as isize } }", "make! { pub const E: u32 = at!(); }", "pub const X: &u32 = &(A);", "pub const X: &u32 = &{ A };"] { assert!(!moved(item), "{item}"); }
    }
    /// A star or a trait without a name counts, the names beside it only when visible code names them.
    #[test]
    fn names_beside_a_star_are_judged_alone() {
        for rest in ["b::Tr as _", "b::*"] {
            let f = |names: &str, end: &str| format!("use a::{{{names}{rest}}}; pub fn g(x: X) {{ }}{end}");
            assert!(t(&f("X, ", ""), &f("X, two, ", "")), "a name that nobody uses");
            assert!(t(&f("X, two, ", ""), &f("X, ", "")), "and away again");
            assert!(!t(&f("X, ", ""), &f("c::X, ", "")), "a name that visible code uses");
            assert!(!t(&f("X, ", ""), &f("X, ", "").replace("b::", "c::")), "{rest} from elsewhere");
            assert!(!t("use a::X; pub fn g(x: X) { }", &f("X, ", "")) && !t(&f("X, ", ""), "use a::X; pub fn g(x: X) { }"), "{rest} is new or gone");
            assert!(!t(&f("X, ", " mod m { }"), &format!("use a::X; pub fn g(x: X) {{ }} mod m {{ use a::{{two, {rest}}}; }}")), "{rest} in another module");
        }
        assert!(!t("use a::X; pub fn g(x: X) { }", "use ::a::X; pub fn g(x: X) { }"), "never the module of this crate");
    }
    /// Above, `base::n` came through the star. With a private `n` beside it that is an error, and somebody has to say so.
    #[test]
    fn a_new_name_beside_a_star_that_leads_out_counts() {
        for new in ["fn n() { }", "use std::mem::take as n;", "struct N;", "const N: u8 = 1;", "mod n { }"] { assert!(!t("pub use dep::*;", &format!("pub use dep::*; {new}")), "{new}"); }
        for (a, b) in [("pub use dep::*; fn n() { 1; }", "pub use dep::*; fn n() { 2; }"), ("pub mod m { pub use dep::*; }", "pub mod m { pub use dep::*; } fn n() { }"),
            ("use dep::*;", "use dep::*; fn n() { }"), ("pub use dep::*; fn n() { }", "pub use dep::*; fn n() -> u8 { 1 }"), ("pub use dep::*; pub struct S; impl S { }", "pub use dep::*; pub struct S; impl S { fn n() { } }")] { assert!(t(a, b), "{a}  <>  {b}"); }
        for (a, b) in [("pub mod m { pub use dep::*; }", "pub mod m { pub use dep::*; fn n() { } }"), ("pub use dep::*; fn n() { }", "pub use dep::*;"),
            ("macro_rules! out { () => { pub use dep::*; } } out!(); struct T;", "macro_rules! out { () => { pub use dep::*; } } out!();"), ("macro_rules! out { ($p:path) => { pub use $p; } } mod m { out!(dep::*); }", "macro_rules! out { ($p:path) => { pub use $p; } } mod m { out!(dep::*); struct T; }"),
            ("other::out!(); struct T;", "other::out!();")] { assert!(!t(a, b), "{a}  <>  {b}"); }
        assert!(t("macro_rules! m { ($($a:tt)*) => { $($a)* } } mod n { } struct T;", "macro_rules! m { ($($a:tt)*) => { $($a)* } } mod n { }"));
    }
    /// What the text still has to answer when the compiler says that all its answers are the same.
    #[test]
    fn the_text_answers_for_what_the_record_leaves_out() {
        let settled = |a: &str, b: &str| { let c = show(a).compare_recorded(&show(b), false); c.hard.is_none() && c.bodies.is_empty() };
        let known = "#[derive(Reflect, Debug)] ";
        for (a, b) in [
            ("/// one\n#[derive(Reflect)] pub struct S;", "/// two\n#[derive(Reflect)] pub struct S;"),
            (&*format!("{known} #[reflect(A)] pub struct S {{ /// a\n x: u8 }}"), &*format!("{known} #[reflect(A, B)] pub struct S {{ /// b\n #[reflect(ignore)] x: u8 }}").replace("#[reflect(ignore)] ", "")),
            ("pub fn a() { unknown!(1) }", "pub fn a() { unknown!(2) }"), ("unknown!(); pub fn a() { p() } fn p() -> u8 { 1 }", "unknown!(); pub fn a() { p(); } fn p() -> u16 { 1 }"),
            ("use a::B; pub fn a() { }", "use a::{B, C}; pub fn a() { }"), ("pub fn a() { }", "pub fn a() { } struct New;"), ("#[allow(x)] pub fn a() { }", "#[expect(y)] pub fn a() { }"),
        ] { assert!(settled(a, b), "{a}  <>  {b}"); }
        for (a, b) in [
            ("pub fn a() { }", "#[must_use] pub fn a() { }"), ("pub fn a() { }", "#[doc(hidden)] pub fn a() { }"), ("#[macro_export] macro_rules! m { () => { 1 } }", "#[macro_export] macro_rules! m { () => { 2 } }"),
            ("#[macro_export] macro_rules! m { () => { /// a\n struct S; } }", "#[macro_export] macro_rules! m { () => { /// b\n struct S; } }"), ("pub(crate) fn a() { }", "pub fn a() { }"), ("pub use a::B;", "pub use a::C;"),
            ("other::reexport!(a::B);", "other::reexport!(a::C);"), ("pub use dep::*; struct T;", "pub use dep::*;"), ("#[unsafe(no_mangle)] fn a() { }", "fn a() { }"), ("#[derive(A)] pub struct S;", "#[derive(B)] pub struct S;"),
            ("#[error::x(1)] pub struct S;", "#[error::x(2)] pub struct S;"), ("#[repr(C)] pub struct S;", "pub struct S;"), ("extern crate a as b;", "extern crate a as c;"), ("#![recursion_limit = \"1\"]", "#![recursion_limit = \"2\"]"),
            ("other::m!(a+b);", "other::m!(a + b);"), ("const X: u8 = f(); fn a() { x!(#[a] b) } pub fn n() { }", "const X: u8 = f(); fn a() { x!(#[a] b) } pub fn m() { }"), ("pub fn a<T>() { 1 }", "pub fn a<T>() { 2 }"),
        ] { assert!(!settled(a, b), "{a}  <>  {b}"); }
        let asks = "#[track_caller] pub const fn here() -> u32 { std::panic::Location::caller().line() }\n";
        assert!(!settled(&format!("{asks}pub const X: u32 = here();"), &format!("{asks}\npub const X: u32 = here();")));
        // The lines of a private function with another text count as moved: somebody above can hold them.
        let c = show("pub fn g<T>() { p::<T>() }\nfn p<T>() { /* a */ }").compare_recorded(&show("pub fn g<T>() { p::<T>() }\nfn p<U>() { }"), false);
        assert!(c.hard.is_none() && c.moved.get("a.rs").is_some_and(|m| m.contains(&(2, 2))), "{c:?}");
        let docs = |a: &str, b: &str| show(a).compare_recorded(&show(b), true).hard.is_none();
        assert!(!docs("/// one\n#[derive(Reflect)] pub struct S;", "/// two\n#[derive(Reflect)] pub struct S;"), "`cargo doc` shows them above");
    }
    #[test]
    fn private_items_differ_even_if_nobody_names_them() {
        let same = |a: &str, b: &str| !show(a).private_differs(&show(b));
        assert!(same("pub fn a() { 1; } fn p() { 1; }", "pub fn a() { 2; } fn p() { 2; }"), "bodies nobody sees");
        for (a, b) in [("const P: u8 = 1;", "const P: u8 = 2;"), ("#[inline] fn p() { 1; }", "#[inline] fn p() { 2; }"), ("fn p() { }", "fn p() -> u8 { 1 }"), ("", "struct P;"), ("use a::B;", "use a::C;")] { assert!(!same(a, b), "{a}  <>  {b}"); }
    }
    #[test]
    fn a_local_macro_with_a_known_name_counts() {
        assert!(t("pub fn a() { info!(1) }", "pub fn a() { info!(2) }"));
        let own = "macro_rules! info { () => {} } ";
        assert!(!t(&format!("{own}pub fn a() {{ info!(1) }}"), &format!("{own}pub fn a() {{ info!(2) }}")));
    }
    #[test]
    fn layout_follows_visible_code_only() {
        let same = |a: &str, b: &str| show(a).compare(&show(b), false).moved.is_empty();
        assert!(same("pub fn a() { 1; }\npub fn b<T>() { 1; }", "pub fn a() { 1; 2; }\npub fn b<T>() { 1; }"));
        assert!(!same("pub fn a() { 1; }\npub fn b<T>() { 1; }", "pub fn a() { 1;\n 2; }\npub fn b<T>() { 1; }"));
        assert!(same("pub fn b<T>() { 1; }\npub fn a() { 1; }", "pub fn b<T>() { 1; }\npub fn a() { 1;\n 2; }"));
        assert!(same("pub fn a() { 1; }\npub struct S;", "pub fn a() { 1;\n 2; }\npub struct S;"));
        assert!(!same("pub fn a() { 1; }\n#[derive(Clone)] pub struct S;", "pub fn a() { 1;\n 2; }\n#[derive(Clone)] pub struct S;"));
    }
    #[test]
    fn a_line_with_a_piece_that_changed_is_not_followed() {
        let text = |more: &str, number: &str| format!("{more}pub fn v<T>(t: T) -> u32 {{ p(t) }} fn p<T>(_: T) -> {number} {{ 1 }}\npub fn w<T>(_: T) {{ }}");
        let line = |a: &str, b: &str, l: u32| crate::lines::Moved { pieces: show(a).moves(&show(b)).remove("a.rs").unwrap_or_default(), ..crate::lines::Moved::default() }.line(l);
        assert_eq!([1, 2].map(|l| line(&text("", "u32"), &text("\n", "u32"), l)), [Some(2), Some(3)]);
        assert_eq!([1, 2].map(|l| line(&text("", "u32"), &text("\n", "u64"), l)), [None, Some(3)]);
    }

    #[test]
    fn moved_lines_are_the_old_ones() {
        let (a, b) = (show("pub fn b<T>() {\n1; }\npub fn a() { 1; }\npub fn c<T>() {\n1;\n}"), show("pub fn b<T>() {\n1; }\npub fn a() { 1;\n }\npub fn c<T>() {\n1;\n}"));
        assert_eq!(a.compare(&b, false).moved, BTreeMap::from([("a.rs".to_owned(), vec![(4, 6)])]));
    }
    #[test]
    fn exported_macros_stay_where_they_are() {
        let moved = |a: &str, b: &str| show(a).compare(&show(b), false).macros_moved;
        let m = "#[macro_export] macro_rules! m { () => { 1 } }";
        assert!(!moved(&format!("{m} pub fn a() {{ 1; }}"), &format!("{m} pub fn a() {{ 22; }}")));
        assert!(moved(&format!("pub fn a() {{ 1; }} {m}"), &format!("pub fn a() {{ 22; }} {m}")), "the same line, another byte");
        assert!(moved("#[macro_export] macro_rules! m { () => { 1 } }", "#[macro_export] macro_rules! m { () =>  { 1 }}"));
        assert!(!moved("pub fn a() { 1; } macro_rules! m { () => { 1 } }", "pub fn a() { 22; } macro_rules! m { () => { 1 } }"));
        let f = |s: &str| of(s, &BTreeSet::new(), true).macros.nested;
        assert!(!f(m) && f("macro_rules! outer { ($n:ident) => { #[macro_export] macro_rules! $n { () => { 1 } } } }"));
    }
    #[test]
    fn bodies_that_only_users_compile() {
        let soft = |a: &str, b: &str| { let c = show(a).compare(&show(b), false); c.hard.is_none().then_some(c.bodies.get("a.rs").cloned()).flatten() };
        let one = Some(vec![(1, 1)]);
        assert_eq!(soft("pub fn a<T>(x: T) { 1; }", "pub fn a<T>(x: T) { 2; }"), one);
        assert_eq!(soft("#[inline] pub fn a() { 1; }", "#[inline] pub fn a() { 2; }"), one);
        assert_eq!(soft("pub fn z() { }\ntrait T {\n/// x\nfn a() {\n1;\n} }", "pub fn z() { }\ntrait T {\n/// x\nfn a() {\n2;\n} }"), Some(vec![(4, 6)]));
        assert_eq!(soft("impl<T> S<T> { pub fn a() { 1; } pub fn b() { 1; } }", "impl<T> S<T> { pub fn a() { 1; } pub fn b() { b(1); } } fn b(x: u8) { }"), one);
        // The compiler evaluates it, or a type depends on it, or it is copied without a trace.
        for (a, b) in [
            ("pub const fn a<T>() -> u8 { 1 }", "pub const fn a<T>() -> u8 { 2 }"),
            ("pub async fn a<T>() -> u8 { 1 }", "pub async fn a<T>() -> u8 { 2 }"),
            ("pub fn a<T>() -> impl Fn() { || 1; }", "pub fn a<T>() -> impl Fn() { || 2; }"),
            ("#[inline(always)] pub fn a() { 1; }", "#[inline(always)] pub fn a() { 2; }"),
            ("#[thing] pub fn a<T>() { 1; }", "#[thing] pub fn a<T>() { 2; }"),
            ("pub fn a<T>() { 1; }", "pub fn a<T>() { impl X for Y { } }"),
            ("pub fn a<T>() { unknown!(1) }", "pub fn a<T>() { unknown!(2) }"),
            ("pub fn a<T>(x: T) { 1; }", "pub fn a<T>(x: T) { 2; } pub fn c() { }"),
            // The new names hide what visible code meant: a prelude name, another crate's by a star, a trait's method.
            ("pub fn a<T>() { 1; } pub fn b<T>() -> Vec<T> { }", "use crate::x::Vec; pub fn a<T>() { 2; } pub fn b<T>() -> Vec<T> { }"),
            ("use x::*; pub fn a<T>() { 1; } pub fn b<T>() { go() }", "use x::*; pub fn a<T>() { 2; } pub fn b<T>() { go() } fn go() { }"),
            ("impl T for S { } pub fn a<T>(s: S) { s.len() } impl S { }", "impl T for S { } pub fn a<T>(s: S) { s.len() } impl S { fn len(&self) { } }"),
            // The other visible function would now call another `len`.
            ("pub fn a<T>(x: T) { 1; } pub fn b<T>(x: T) { x.len() }", "use crate::b::Len; pub fn a<T>(x: T) { 2; } pub fn b<T>(x: T) { x.len() }"),
        ] { assert_eq!(soft(a, b), None, "{a}  <>  {b}"); assert!(show(a).compare(&show(b), false).hard.is_some(), "{a}  <>  {b}"); }
    }
    #[test]
    fn types_and_traits_are_told_apart() {
        let f = |t: &str| of(t, &BTreeSet::new(), true);
        let a = [f("mod m { pub struct A; } pub trait B { } mac! { trait C { } struct D; } use x::Y as E; pub enum F { }")];
        assert_eq!(["A", "B", "C", "D", "E", "F"].map(|n| defines_type(a.iter(), n)), [true, false, false, false, false, true]);
        let t = |n: &str| text_defines_type(["pub struct Abc;\npub  trait Def {}\nenum Def2 {}", "pub use x::Q as Abd; struct Abd;"].into_iter(), n);
        assert_eq!(["Abc", "Ab", "Def", "Def2", "Abd", "Q"].map(t), [true, false, false, true, false, false]);
    }
    #[test]
    fn private_names_reach_only_as_far_as_paths_lead() {
        let two = |a: &str, b: &str| Shown::of(&BTreeMap::from([("src/lib.rs".to_owned(), of("mod a; mod b;", &BTreeSet::new(), true)), ("src/a.rs".to_owned(), of(a, &BTreeSet::new(), true)), ("src/b.rs".to_owned(), of(b, &BTreeSet::new(), true))]), &|_| false);
        let same = |a: [&str; 2], b: [&str; 2]| two(a[0], a[1]).compare(&two(b[0], b[1]), false).hard.is_none();
        let user = "pub fn g<T>() { run() } pub fn run() { }";
        // Another `run` in another file is not meant.
        assert!(same([user, "fn run() -> u8 { }"], [user, "fn run() -> u16 { }"]));
        assert!(same([user, ""], [user, "fn run() { } use x::run;"]));
        // A star brought another crate's `run` into `b`, now `b` has its own.
        let user = "pub fn g<T>() { 1; crate::b::run() }";
        let new = "pub fn g<T>() { 2; crate::b::run() }";
        assert!(!same([user, "pub(crate) use x::*;"], [new, "pub(crate) use x::*; pub(crate) fn run() { }"]));
        // By path, by `super`, by a star inside the crate, by an import that is named in turn.
        for user in ["pub fn g<T>() { crate::b::run() }", "pub fn g<T>() { super::run() }", "use crate::b::*; pub fn g<T>() { run() }", "use b::*; pub fn g<T>() { run() }", "use crate::b::run; pub fn g<T>() { run() }", "use crate::b::run as go; pub fn g<T>() { go() }"] {
            assert!(!same([user, "pub(crate) fn run() -> u8 { }"], [user, "pub(crate) fn run() -> u16 { }"]), "{user}");
        }
    }
    #[test]
    fn docs_count_only_when_asked() {
        let (a, b) = (show("/// one\npub struct S;"), show("/// two\npub struct S;"));
        assert!(a.compare(&b, false).hard.is_none() && a.compare(&b, true).hard.is_some());
    }
}
