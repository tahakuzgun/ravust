//! Which macros of other crates can come into this one under a well-known name. `interface.rs` goes by names, and it cannot see what `use other::*`
//! brings, nor whether a crate called `tracing` is the well-known one. Both stand in cargo's lists of source files, beside every compiled crate.

use crate::call::Call;
use crate::interface;
use crate::state;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

/// Folder with what was found in each crate, by the size and time of its list.
const FOLDER: &str = "names";

#[derive(Default)]
pub struct World {
    /// Names in the source of the crates of the call, with the crate that each of them is.
    externs: BTreeMap<String, String>,
    /// Those that are not the well-known crate of their name.
    strangers: BTreeSet<String>,
    folders: Vec<PathBuf>,
    memory: PathBuf,
    lists: std::sync::OnceLock<BTreeMap<String, Vec<PathBuf>>>,
}

/// What a crate gives to somebody who takes all of it.
#[derive(Default, Clone, Serialize, Deserialize)]
struct Gives { stamp: (u64, u128), macros: BTreeSet<String>, /** Crate and name of what it takes from others by name, and all words of a `use` with a star. */ taken: BTreeSet<(String, String)>, stars: BTreeSet<String> }

/// Name of the crate in the name of a file: `libmy_macros-0123456789abcdef.rlib`.
fn crate_of(file: &Path) -> Option<String> {
    let stem = file.file_stem()?.to_str()?;
    let stem = if file.extension().is_some_and(|e| e == "dll" || e == "d") { stem } else { stem.strip_prefix("lib").unwrap_or(stem) };
    Some(stem.rsplit_once('-').map_or(stem, |(n, _)| n).to_owned())
}
fn list_of(library: &Path) -> Option<PathBuf> {
    let list = library.with_extension("d");
    if library.extension().is_some_and(|e| e == "dll") { return Some(list); }
    let name = list.file_name()?.to_str()?;
    Some(list.with_file_name(name.strip_prefix("lib").unwrap_or(name)))
}
fn sources(list: &Path) -> Option<Vec<PathBuf>> { Some(crate::call::dep_info(list)?.0.into_iter().filter(|f| f.ends_with(".rs")).map(PathBuf::from).collect()) }

/// Did somebody publish it, or does it come from somebody's repository? Then its name says which one it is. `cargo vendor` lays a file of
/// checksums beside each package.
fn is_published(source: &Path) -> bool {
    let checkouts = crate::cold::store::registry().and_then(|r| Some(r.parent()?.parent()?.join("git").join("checkouts")));
    crate::cold::store::is_package(source) || checkouts.is_some_and(|c| source.starts_with(c)) || source.ancestors().skip(1).take(8).any(|p| p.join(".cargo-checksum.json").is_file())
}
/// Is this the well-known crate of that name? `false` when nobody can tell.
fn is_known(name: &str, list: Option<&Path>) -> bool {
    interface::is_harmless_crate(name) && list.and_then(sources).and_then(|s| s.into_iter().next()).is_some_and(|s| is_published(&s))
}

impl World {
    pub fn of(call: &Call) -> Self {
        let mut w = Self { memory: call.root().join(FOLDER), ..Self::default() };
        for (name, file) in call.extern_names.iter().zip(&call.externs) {
            let Some(is) = crate_of(file) else { continue };
            if interface::is_harmless_crate(name) && !is_known(&is, list_of(file).as_deref()) { w.strangers.insert(name.clone()); }
            w.externs.insert(name.clone(), is);
        }
        let mut folders: BTreeSet<PathBuf> = call.externs.iter().filter_map(|e| e.parent().map(Path::to_owned)).collect();
        folders.extend(call.args.iter().filter_map(|a| a.strip_prefix("-L").unwrap_or(a).strip_prefix("dependency=")).map(PathBuf::from));
        w.folders = folders.into_iter().collect();
        w
    }

    /// Are the macros of what is called so in the source the well-known ones?
    pub fn is_harmless(&self, root: &str) -> bool { interface::is_harmless_crate(root) && !self.strangers.contains(root) }

    /// All names that a star behind one of these words can bring. One of them can be the crate.
    pub fn behind_a_star(&self, words: &[&str]) -> BTreeSet<String> {
        let (mut names, mut seen) = (BTreeSet::new(), BTreeSet::new());
        let mut open: Vec<String> = words.iter().filter(|w| !self.is_harmless(w)).filter_map(|w| self.externs.get(*w).cloned()).collect();
        while let Some(c) = open.pop() {
            if !seen.insert(c.clone()) { continue; }
            for list in self.lists().get(&c).into_iter().flatten().filter(|l| !is_known(&c, Some(l))) {
                let g = self.look(&c, list);
                names.extend(g.macros);
                // A word that is no crate is one of its own modules, which is read with the rest.
                let is_other = |n: &String| self.lists().get(n).is_some_and(|l| l.iter().any(|l| !is_known(n, Some(l))));
                names.extend(g.taken.into_iter().filter(|(from, _)| is_other(from)).map(|(_, n)| n));
                open.extend(g.stars.into_iter().filter(is_other));
            }
        }
        names
    }

    fn lists(&self) -> &BTreeMap<String, Vec<PathBuf>> {
        self.lists.get_or_init(|| {
            let mut all: BTreeMap<String, Vec<PathBuf>> = BTreeMap::new();
            for f in self.folders.iter().filter_map(|d| fs::read_dir(d).ok()).flatten().filter_map(Result::ok).map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e == "d")) {
                if let Some(c) = crate_of(&f) { all.entry(c).or_default().push(f); }
            }
            all
        })
    }

    fn look(&self, name: &str, list: &Path) -> Gives {
        let Some(stamp) = state::stamp(list) else { return Gives::default() };
        let memory = self.memory.join(format!("{name}-{:016x}", crate::objects::hash64(list.to_string_lossy().as_bytes())));
        if let Some(g) = fs::read(&memory).ok().and_then(|b| serde_json::from_slice::<Gives>(&b).ok()).filter(|g| g.stamp == stamp) { return g; }
        let base = std::env::current_dir().unwrap_or_default();
        let mut g = Gives { stamp, ..Gives::default() };
        for text in sources(list).into_iter().flatten().filter_map(|f| fs::read_to_string(base.join(f)).ok()) { interface::given(&text, &mut g.macros, &mut g.taken, &mut g.stars); }
        if let Ok(b) = serde_json::to_vec(&g) { let _ = fs::create_dir_all(&self.memory).and_then(|()| state::write_atomic(&memory, &b)); }
        g
    }
}
