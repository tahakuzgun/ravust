//! A question to a project's history: why does an edit reach the crates above, and which of them could notice it?
//! Used by `bench/coverage.py`; nothing in here decides about a build.

use crate::interface::{plain_function, only_for_tests, attributes, split_words};
use proc_macro2::{TokenStream, TokenTree};
use quote::ToTokens;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

/// One visible piece: what it is called, what it says, which names it uses.
#[derive(Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Debug)]
struct Piece { kind: &'static str, name: String, of: String, text: String }

fn words(t: TokenStream, out: &mut HashSet<String>) {
    for t in t {
        match t {
            TokenTree::Ident(i) => { out.insert(i.to_string()); }
            TokenTree::Group(g) => words(g.stream(), out),
            TokenTree::Literal(l) => out.extend(split_words(&l.to_string()).map(str::to_owned)),
            TokenTree::Punct(_) => {}
        }
    }
}

fn type_name(t: &syn::Type) -> String {
    match t { syn::Type::Path(p) => p.path.segments.last().map(|s| s.ident.to_string()).unwrap_or_default(), syn::Type::Reference(r) => type_name(&r.elem), _ => t.to_token_stream().to_string() }
}

fn pieces(items: &[syn::Item], out: &mut Vec<Piece>) {
    let is_public = |v: &syn::Visibility| matches!(v, syn::Visibility::Public(_));
    for i in items {
        if attributes(i).iter().any(only_for_tests) { continue; }
        let mut add = |kind: &'static str, name: String, of: String, text: String| out.push(Piece { kind, name, of, text });
        match i {
            syn::Item::Mod(m) => { if let Some((_, items)) = &m.content { pieces(items, out); } else { add("mod", m.ident.to_string(), String::new(), i.to_token_stream().to_string()); } }
            syn::Item::Fn(f) => {
                let hidden = plain_function(&f.attrs, &f.sig, &f.block, true);
                let kind = match (is_public(&f.vis), hidden) { (true, true) => "pub fn signature", (true, false) => "visible body", (false, true) => "private fn", (false, false) => "private visible body" };
                add(kind, f.sig.ident.to_string(), String::new(), if hidden { format!("{} {}", f.vis.to_token_stream(), f.sig.to_token_stream()) } else { i.to_token_stream().to_string() });
            }
            syn::Item::Impl(m) => {
                let of = type_name(&m.self_ty);
                let plain = m.generics.params.iter().all(|p| matches!(p, syn::GenericParam::Lifetime(_)));
                let head = m.trait_.as_ref().map(|t| t.1.segments.last().map(|s| s.ident.to_string()).unwrap_or_default());
                let text = format!("{} {} {} {}", m.generics.to_token_stream(), m.trait_.as_ref().map(|t| t.1.to_token_stream().to_string()).unwrap_or_default(), m.self_ty.to_token_stream(), m.generics.where_clause.to_token_stream());
                add(if head.is_some() { "trait impl" } else { "impl block" }, head.clone().unwrap_or_else(|| of.clone()), of.clone(), text);
                for x in &m.items {
                    match x {
                        syn::ImplItem::Fn(f) => {
                            let hidden = plain_function(&f.attrs, &f.sig, &f.block, plain);
                            let private = head.is_none() && !is_public(&f.vis);
                            let kind = match (private, hidden) { (true, _) => "private method", (false, true) => "method signature", (false, false) => "visible method body" };
                            let text = if hidden { format!("{} {}", f.vis.to_token_stream(), f.sig.to_token_stream()) } else { x.to_token_stream().to_string() };
                            add(kind, f.sig.ident.to_string(), of.clone(), text);
                        }
                        other => add("associated item", of.clone(), of.clone(), other.to_token_stream().to_string()),
                    }
                }
            }
            syn::Item::Trait(t) => add("trait", t.ident.to_string(), String::new(), i.to_token_stream().to_string()),
            syn::Item::Struct(t) => add("type", t.ident.to_string(), String::new(), i.to_token_stream().to_string()),
            syn::Item::Enum(t) => add("type", t.ident.to_string(), String::new(), i.to_token_stream().to_string()),
            syn::Item::Union(t) => add("type", t.ident.to_string(), String::new(), i.to_token_stream().to_string()),
            syn::Item::Type(t) => add("type", t.ident.to_string(), String::new(), i.to_token_stream().to_string()),
            syn::Item::Const(t) => add("const", t.ident.to_string(), String::new(), i.to_token_stream().to_string()),
            syn::Item::Static(t) => add("const", t.ident.to_string(), String::new(), i.to_token_stream().to_string()),
            syn::Item::Macro(m) => add("macro", m.ident.as_ref().or(m.mac.path.get_ident()).map(ToString::to_string).unwrap_or_default(), String::new(), i.to_token_stream().to_string()),
            syn::Item::Use(_) => add("import", String::new(), String::new(), i.to_token_stream().to_string()),
            _ => add("other", String::new(), String::new(), i.to_token_stream().to_string()),
        }
    }
}

/// The visible code of a file that others compile for themselves: what it is called, first and last line.
struct Lines(Vec<(String, u32, u32)>);
impl Lines {
    fn add(&mut self, name: String, i: &impl syn::spanned::Spanned) { let s = i.span(); self.0.push((name, s.start().line as u32, s.end().line as u32)); }
    fn of(&mut self, items: &[syn::Item]) {
        for i in items {
            match i {
                syn::Item::Mod(m) => if let Some((_, items)) = &m.content { self.of(items); },
                syn::Item::Fn(f) => self.add(f.sig.ident.to_string(), i),
                syn::Item::Impl(m) => for x in &m.items { if let syn::ImplItem::Fn(f) = x { self.add(f.sig.ident.to_string(), x); } },
                syn::Item::Trait(t) => for x in &t.items { if let syn::TraitItem::Fn(f) = x { self.add(f.sig.ident.to_string(), x); } },
                syn::Item::Struct(t) => self.add(t.ident.to_string(), i),
                syn::Item::Enum(t) => self.add(t.ident.to_string(), i),
                // What it defines is not known. The types among its arguments are the best guess.
                syn::Item::Macro(m) => { let mut w = HashSet::new(); words(m.mac.tokens.clone(), &mut w); for w in w { if w.starts_with(char::is_uppercase) { self.add(w, i); } } }
                _ => {}
            }
        }
    }
}

#[derive(Default, Clone)]
struct Crate { files: BTreeMap<String, Vec<Piece>>, all: HashSet<String>, facts: BTreeMap<String, crate::interface::Facts>, macros: BTreeSet<String> }

fn parse(text: &str) -> Option<(Vec<Piece>, HashSet<String>)> {
    let f = syn::parse_file(text).ok()?;
    let (mut p, mut w) = (Vec::new(), HashSet::new());
    pieces(&f.items, &mut p);
    words(text.parse().ok()?, &mut w);
    Some((p, w))
}

/// stdin: `T <root>` begins a tree, `C <name> <folder> <dep,dep>` a crate in it, `E <crate> <file> <new text file>` an edit.
pub fn run() -> i32 {
    let mut root = String::new();
    let mut crates: BTreeMap<String, Crate> = BTreeMap::new();
    let mut deps: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for l in std::io::stdin().lines().map_while(Result::ok) {
        match l.split('\t').collect::<Vec<_>>()[..] {
            ["T", r] => { root = r.to_owned(); crates.clear(); deps.clear(); }
            ["C", name, dir, on] => {
                let mut c = Crate::default();
                let mut files = Vec::new();
                crate::rust_files(&std::path::Path::new(&root).join(dir), &mut files);
                c.macros = files.iter().filter_map(|f| std::fs::read_to_string(f).ok()).flat_map(|t| crate::interface::macro_names(&t, &crate::world::World::default())).collect();
                for f in &files { if let Ok(t) = std::fs::read_to_string(f) { let i = crate::interface::of(&t, &c.macros, true); c.facts.insert(f.clone(), i); } }
                for f in files { if let Some((p, w)) = std::fs::read_to_string(&f).ok().and_then(|t| parse(&t)) { c.all.extend(w); c.files.insert(f, p); } }
                crates.insert(name.to_owned(), c);
                deps.insert(name.to_owned(), on.split(',').filter(|d| !d.is_empty()).map(str::to_owned).collect());
            }
            ["E", name, file, new] => println!("{}", edit(&crates, &deps, name, file, &std::fs::read_to_string(new).unwrap_or_default())),
            _ => {}
        }
    }
    0
}

/// `<kinds>\t<dependents>\t<dependents that could notice>\t<those and everything between them and the crate>\t..\t<dependents that are compiled>`.
/// The last number is an upper limit where only the crates that contain the code are compiled: all whose text has its name.
fn edit(crates: &BTreeMap<String, Crate>, deps: &BTreeMap<String, Vec<String>>, name: &str, file: &str, new: &str) -> String {
    let (Some(c), Some((after, _))) = (crates.get(name), parse(new)) else { return "not parsed\t0\t0\t0\t0\t0\t0".into() };
    let Some(before) = c.files.get(file) else { return "unknown file\t0\t0\t0\t0\t0\t0".into() };
    let is_type = |path: &str| {
        let (Some((root, _)), Some(last)) = (path.split_once("::"), path.rsplit("::").next()) else { return false };
        if matches!(root, "crate" | "self" | "super") { return crate::interface::defines_type(c.facts.values(), last); }
        if let Some((_, o)) = crates.iter().find(|(k, _)| k.replace('-', "_") == root) { return crate::interface::defines_type(o.facts.values(), last); }
        let home = std::env::home_dir().unwrap_or_default().join(".cargo/registry/src");
        let mut files = Vec::new();
        for d in std::fs::read_dir(home).into_iter().flatten().flatten().flat_map(|d| std::fs::read_dir(d.path()).into_iter().flatten().flatten()) {
            let n = d.file_name().to_string_lossy().replace('-', "_");
            if n.strip_prefix(root).is_some_and(|r| r.starts_with('_') && r[1..].starts_with(|c: char| c.is_ascii_digit())) { crate::rust_files(&d.path().join("src"), &mut files); }
        }
        let texts: Vec<String> = files.iter().filter_map(|f| std::fs::read_to_string(f).ok()).collect();
        crate::interface::text_defines_type(texts.iter().map(String::as_str), last)
    };
    let mut facts = c.facts.clone();
    facts.insert(file.to_owned(), crate::interface::of(new, &c.macros, true));
    let (x, y) = (crate::interface::Shown::of(&c.facts, &is_type), crate::interface::Shown::of(&facts, &is_type));
    let c2 = x.compare(&y, false);
    // The compiler has the last word on these: what it put into the metadata can be the same.
    let asks = if c2.hard.is_some() && x.compare_recorded(&y, false).hard.is_none() { "asks the compiler: " } else { "" };
    let verdict = if c2.hard.is_some() { crate::interface::Shown::difference(&[&c.facts, &facts], &is_type, &|h| split_words(new).chain(c.all.iter().map(String::as_str)).find(|w| crate::interface::word(w) == h).unwrap_or("?").to_owned()) } else if !c2.bodies.is_empty() { "body".into() } else if c2.moved.is_empty() { "same".into() } else { "moved".into() };
    let count = |p: &[Piece]| p.iter().fold(HashMap::new(), |mut m: HashMap<Piece, i32>, p| { *m.entry(p.clone()).or_default() += 1; m });
    let (a, b) = (count(before), count(&after));
    let changed: Vec<&Piece> = a.keys().filter(|k| b.get(k) != a.get(k)).chain(b.keys().filter(|k| !a.contains_key(k))).collect();
    let above = |start: &str| { let mut s = BTreeSet::from([start.to_owned()]); loop { let n = s.len(); for (c, d) in deps { if d.iter().any(|d| s.contains(d)) { s.insert(c.clone()); } } if s.len() == n { break; } } s.remove(start); s };
    let dependents = above(name);
    let mut kinds: BTreeSet<String> = changed.iter().map(|p| { let new = !before.iter().any(|q| q.name == p.name && q.of == p.of && q.kind == p.kind); format!("{}{}", if new { "new " } else { "" }, p.kind) }).collect();
    if kinds.is_empty() { kinds.insert("nothing visible".into()); }
    // Names whose meaning changed, and by and by everything visible that is written with them.
    let mut names: HashSet<String> = changed.iter().filter(|p| !p.kind.starts_with("private") && p.kind != "import").map(|p| p.name.clone()).filter(|n| !n.is_empty()).collect();
    let wide = changed.iter().any(|p| p.kind == "other" || p.kind == "macro" && p.name.is_empty());
    loop {
        let n = names.len();
        for (k, c) in crates {
            if k != name && !dependents.contains(k) { continue; }
            for p in c.files.values().flatten() {
                let own = if p.kind == "trait impl" || p.kind == "impl block" { &p.of } else { &p.name };
                if own.is_empty() || names.contains(own) || p.kind.starts_with("private") || p.kind == "import" { continue; }
                if split_words(&p.text).any(|w| names.contains(w)) { names.insert(own.clone()); }
            }
        }
        if names.len() == n { break; }
    }
    let direct: HashSet<String> = changed.iter().filter(|p| !p.kind.starts_with("private") && p.kind != "import").map(|p| p.name.clone()).collect();
    let touched = |set: &HashSet<String>| -> BTreeSet<&String> { dependents.iter().filter(|d| wide || crates.get(*d).is_some_and(|c| set.iter().any(|n| c.all.contains(n)))).collect() };
    let (loose, strict) = (touched(&direct), touched(&names));
    let between = |t: &BTreeSet<&String>| dependents.iter().filter(|d| t.contains(d) || { let up = above(d); t.iter().any(|t| up.contains(*t)) }).count();
    let compiled = if c2.hard.is_some() { dependents.len() } else {
        let mut lines = Lines(Vec::new());
        if let Ok(f) = std::fs::read_to_string(file).map_err(drop).and_then(|t| syn::parse_file(&t).map_err(drop)) { lines.of(&f.items); }
        let ranges: Vec<&(u32, u32)> = c2.moved.values().chain(c2.bodies.values()).flatten().collect();
        let mut code: HashSet<String> = lines.0.into_iter().filter(|(_, a, b)| ranges.iter().any(|(x, y)| a <= y && x <= b)).map(|l| l.0).collect();
        // Code that calls it and is compiled above in its turn.
        loop {
            let n = code.len();
            for p in crates.iter().filter(|(k, _)| *k == name || dependents.contains(*k)).flat_map(|(_, c)| c.files.values().flatten()) {
                if p.kind.contains("visible") && !code.contains(&p.name) && split_words(&p.text).any(|w| code.contains(w)) { code.insert(p.name.clone()); }
            }
            if code.len() == n { break; }
        }
        touched(&code).len()
    };
    format!("[{asks}{verdict}] {}\t{}\t{}\t{}\t{}\t{}\t{compiled}", kinds.into_iter().collect::<Vec<_>>().join("+"), dependents.len(), loose.len(), between(&loose), strict.len(), between(&strict))
}
