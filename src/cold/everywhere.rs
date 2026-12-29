//! Names that are the same on every computer of one person.
//!
//! Only with `RAVUST_SHARED`. Then the key of a package from a registry holds no place and no time of this computer: folders become fixed
//! words, and the compiler counts by its content. rustc gets the same words (`--remap-path-prefix`), so the files are the same too.
//! Whatever still names a folder of this computer is good for this computer alone, and so is all that cannot be told for certain.

use super::store;
use crate::state::{hash_file, write_atomic};
use std::fs;
use std::path::{Path, PathBuf};

/// Bump when a key means something else.
pub const FORMAT: &str = "everywhere 1";

const STORE: &str = concat!("/", name!(), "-store");
const PACKAGES: &str = concat!("/", name!(), "-packages");
const CARGO: &str = concat!("/", name!(), "-cargo");
const RUSTUP: &str = concat!("/", name!(), "-rustup");

pub fn is_wanted() -> bool { std::env::var_os(var!("SHARED")).is_some_and(|d| Path::new(&d).is_absolute()) }

/// Does this library name one of the words as a folder? The metadata of every package holds the place of its source.
pub fn is_named_in(library: &[u8]) -> bool {
    [STORE, PACKAGES, CARGO, RUSTUP].iter().any(|w| memchr::memmem::find_iter(library, w.as_bytes()).any(|at| matches!(library.get(at + w.len()), Some(b'/' | b'\\'))))
}

/// The folders of this computer and the words for them. One that lies in another comes first. `None`: they cannot all have a word.
pub fn folders(root: &Path) -> Option<Vec<(&'static str, String)>> {
    let below_home = |variable: &str, name: &str| std::env::var_os(variable).map(PathBuf::from).or_else(|| std::env::home_dir().map(|h| h.join(name)));
    let mut l = vec![(STORE, root.to_owned()), (CARGO, below_home("CARGO_HOME", ".cargo")?), (RUSTUP, below_home("RUSTUP_HOME", ".rustup")?)];
    let named: Vec<PathBuf> = std::env::var_os(var!("COLD_PACKAGES")).map(|v| std::env::split_paths(&v).filter(|p| !p.as_os_str().is_empty()).collect()).unwrap_or_default();
    if named.len() > 1 { return None; }
    l.extend(named.into_iter().map(|p| (PACKAGES, p)));
    // A word for a short name like `/` would stand for nearly everything.
    if l.iter().any(|(_, p)| !p.is_absolute() || p.components().count() < 3) { return None; }
    l.sort_by_key(|(_, p)| std::cmp::Reverse(p.as_os_str().len()));
    l.into_iter().map(|(w, p)| Some((w, p.to_str()?.trim_end_matches(['/', '\\']).to_owned()))).collect()
}

/// A name for this computer that no other has, made once. It stands in the key of what must stay here.
pub fn computer(root: &Path) -> Option<String> {
    use std::io::Write;
    let file = root.join("computer");
    let read = || fs::read_to_string(&file).ok().filter(|t| store::is_id(t));
    if let Some(t) = read() { return Some(t); }
    fs::create_dir_all(root).ok()?;
    let new = root.join(format!("computer.tmp{}", std::process::id()));
    // `RandomState` takes its numbers from the system.
    let chance = || std::hash::BuildHasher::hash_one(&std::collections::hash_map::RandomState::new(), std::time::SystemTime::now()).to_string();
    fs::File::create(&new).and_then(|mut f| f.write_all(store::hash(&[&chance(), &chance(), &root.to_string_lossy()]).as_bytes())).ok()?;
    // The first one wins, also when two builds come here at the same time.
    let _ = fs::hard_link(&new, &file);
    let _ = fs::remove_file(&new);
    read()
}

/// The compiler by its content. Reading it takes a while, so a note keeps the answer as long as [`store::compiler`] says the same.
pub fn compiler(root: &Path, rustc: &Path) -> Option<String> {
    let here = store::compiler(rustc)?;
    let note = root.join("make").join(format!("{}.compiler", store::hash(&[FORMAT, &rustc.to_string_lossy(), &here])));
    if let Some(t) = fs::read_to_string(&note).ok().filter(|t| store::is_id(t)) { return Some(t); }
    let bin = rustc.parent()?;
    let mut l = Vec::new();
    for (dir, start) in [(bin.to_owned(), "rustc"), (bin.join("../lib"), "librustc_driver")] {
        for e in fs::read_dir(&dir).into_iter().flatten().filter_map(Result::ok) {
            let name = e.file_name().into_string().ok()?;
            if name.starts_with(start) && !name.ends_with(".pdb") && e.path().is_file() { l.push(format!("{name} {}", hash_file(&e.path())?)); }
        }
    }
    if !l.iter().any(|n| n.contains("rustc_driver")) { return None; }
    l.sort();
    let all = store::hash(&l.iter().map(String::as_str).collect::<Vec<_>>());
    let _ = fs::create_dir_all(root.join("make")).and_then(|()| write_atomic(&note, all.as_bytes()));
    Some(all)
}

/// Does `data` name `folder` in letters of two bytes, as programs for Windows do?
pub fn is_wide_in(data: &[u8], folder: &str) -> bool {
    [folder.replace('\\', "/"), folder.replace('/', "\\")].iter().any(|f| memchr::memmem::find(data, &f.encode_utf16().flat_map(u16::to_le_bytes).collect::<Vec<u8>>()).is_some())
}

/// Does a source of the package ask for its own name? A macro can open files from there on, and a fixed word leads nowhere.
pub fn asks_for_its_file(package: &Path) -> bool {
    let mut files = Vec::new();
    super::script::files_of(package, &mut files).is_none()
        || files.iter().filter(|f| f.extension().is_some_and(|e| e == "rs")).any(|f| fs::read(f).map_or(true, |t| memchr::memmem::find(&t, b"file!").is_some() || memchr::memmem::find(&t, b".file()").is_some()))
}
