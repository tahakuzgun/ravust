//! Which target folders use the store, and what for.
//!
//! `projects/<hash>` in the store holds the name of one profile's folder (`<target>/debug`). What that folder uses is written down there
//! (`ravust-units`, and a line beside the output of each build script), so it goes away together with the project.

use super::store;
use super::unit::SAME_AS;
use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};

pub const LIST: &str = "projects";
const UNITS: &str = concat!(name!(), "-units");

/// The folder of the profile, `<target>/debug`, that this call of rustc works for.
pub fn profile(args: &[OsString]) -> Option<&Path> {
    let out = args.iter().position(|a| a == "--out-dir").and_then(|i| args.get(i + 1)).map(Path::new).filter(|p| p.is_absolute())?;
    profile_of(out)
}

/// The same for the folder that rustc writes into: `<profile>/build/<package>/<hash>/out`, with an older cargo `<profile>/deps`.
pub fn profile_of(out: &Path) -> Option<&Path> { out.ancestors().skip(1).take(4).find(|p| p.join("build").is_dir()) }

/// How the list of a profile names what it uses: by the crate's own folder. An older cargo puts all crates into one, there it is the file's
/// name without `lib` and extension. `name` has the hash in it.
pub fn place(out: &Path, name: &str) -> PathBuf { if out.ends_with("deps") || out.ends_with("examples") { out.join(name) } else { out.to_owned() } }

/// The same for a file that cargo names.
pub fn place_of(file: &Path) -> Option<PathBuf> {
    let stem = file.file_stem()?.to_str()?;
    let is_library = file.extension().is_some_and(|e| e == "rlib" || e == "rmeta");
    Some(place(file.parent()?, stem.strip_prefix("lib").filter(|_| is_library).unwrap_or(stem)))
}

/// Is it still there?
fn is_there(place: &Path) -> bool {
    let (Some(folder), Some(name)) = (place.parent(), place.file_name().and_then(|n| n.to_str())) else { return false };
    place.is_dir() || [format!("lib{name}.rlib"), format!("lib{name}.rmeta"), format!("{name}.dll"), format!("{name}.exe")].iter().any(|f| folder.join(f).is_file())
}

/// Writes down the folder that this call of rustc works for, once.
pub fn note(root: &Path, args: &[OsString]) {
    let Some(text) = profile(args).and_then(Path::to_str) else { return };
    let file = root.join(LIST).join(store::hash(&[text]));
    if root.is_dir() && !file.is_file() { let _ = fs::create_dir_all(root.join(LIST)).and_then(|()| crate::state::write_atomic(&file, text.as_bytes())); }
}

/// Every folder that is still there with the entries it uses. The names of the others are taken off the list.
pub fn all(root: &Path) -> BTreeMap<PathBuf, BTreeSet<String>> {
    let mut l = BTreeMap::new();
    for file in fs::read_dir(root.join(LIST)).into_iter().flatten().filter_map(Result::ok).filter(|e| store::is_mine(&e.file_name())).map(|e| e.path()) {
        let Ok(text) = fs::read_to_string(&file) else { continue };
        let profile = PathBuf::from(text);
        // The name of the note is made from the folder in it.
        let is_right = file.file_name().is_some_and(|n| *n == *store::hash(&[&profile.to_string_lossy()]));
        if is_right && profile.is_dir() { l.insert(profile.clone(), uses(&profile)); } else { let _ = fs::remove_file(&file); }
    }
    l
}

/// Target folders that use the store and are still there.
#[allow(dead_code)]
pub fn folders(root: &Path) -> Vec<PathBuf> { fs::read_dir(root.join(LIST)).into_iter().flatten().filter_map(|e| fs::read_to_string(e.ok()?.path()).ok()).map(PathBuf::from).filter(|p| p.is_dir()).collect() }

/// Takes everything of ours out of a target folder and leaves what cargo expects there.
pub fn leave(profile: &Path) -> std::io::Result<()> {
    let below = |d: &Path| fs::read_dir(d).into_iter().flatten().filter_map(Result::ok).map(|e| e.path()).collect::<Vec<_>>();
    let mut folders = below(&profile.join("build"));
    for _ in 0..2 { folders.extend(folders.clone().iter().flat_map(|d| below(d)).filter(|p| p.is_dir()).collect::<BTreeSet<_>>()); }
    folders.push(profile.join("deps"));
    for file in folders.iter().collect::<BTreeSet<_>>().into_iter().flat_map(|d| below(d)).filter(|p| p.is_file()) {
        let Some(name) = file.file_name().and_then(|n| n.to_str()) else { continue };
        // A project's own script may write a file with such a name, too.
        if let Some(script) = name.strip_suffix(".real.exe").filter(|_| super::script::id_file(&file).is_file()) {
            // The build script goes back to its place, also under cargo's second name for it.
            for f in [super::script::id_file(&file), super::behind::tool_file(&file)] { let _ = fs::remove_file(f); }
            let first = file.with_file_name(format!("{script}.exe"));
            crate::state::place(&file, &first)?;
            let second = file.with_file_name(format!("{}.exe", script.split_once('-').map_or(script, |(n, _)| n).replace('_', "-")));
            if second != first && second.is_file() { crate::state::place(&file, &second)?; }
            fs::remove_file(&file)?;
        } else if name == SAME_AS || [".rlib.was", ".rmeta.was", ".dll.was", ".so.was", ".below", ".rmeta.record", super::unit::WITH_WORDS].iter().any(|e| name.ends_with(e)) { fs::remove_file(&file)?; }
    }
    let _ = fs::remove_file(profile.join(UNITS));
    match fs::remove_dir_all(profile.join(crate::name::FOLDER)) { Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e), _ => Ok(()) }
}

/// What each crate's folder in this profile was filled from, by the last line for it.
pub fn entries_of(profile: &Path) -> BTreeMap<PathBuf, String> { fs::read_to_string(profile.join(UNITS)).unwrap_or_default().lines().filter_map(|l| l.rsplit_once(' ')).map(|(out, e)| (Path::new(out).components().collect(), e.to_owned())).collect() }

fn uses(profile: &Path) -> BTreeSet<String> {
    let text = fs::read_to_string(profile.join(UNITS)).unwrap_or_default();
    // The last line of a crate counts.
    let last: BTreeMap<&str, &str> = text.lines().filter_map(|l| l.rsplit_once(' ')).filter(|(place, _)| is_there(Path::new(place))).collect();
    let mut l: BTreeSet<String> = last.values().map(|e| (*e).to_owned()).collect();
    let below = |d: &Path| fs::read_dir(d).into_iter().flatten().filter_map(Result::ok).map(|e| e.path()).collect::<Vec<_>>();
    // `<store>/entry/<id>/a/b/c/out`. The note lies in `build/<package>/<hash>`, with an older cargo in `build/<package>-<hash>`.
    for run in below(&profile.join("build")).into_iter().flat_map(|p| std::iter::once(p.clone()).chain(below(&p))) {
        if let Ok(kept) = fs::read_to_string(run.join(SAME_AS)) && let Some(id) = Path::new(kept.lines().next().unwrap_or_default()).ancestors().nth(4).and_then(Path::file_name) { l.insert(id.to_string_lossy().into_owned()); }
    }
    l
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    /// Where the note of a script's run lies: with cargo 1.100, and before.
    #[test]
    fn both_layouts_of_a_target_folder() {
        let profile = std::env::temp_dir().join(format!("{}-layouts-{}", crate::name::NAME, std::process::id()));
        for (run, id) in [("build/zlib/0123456789abcdef", "a"), ("build/zlib-fedcba9876543210", "b")] {
            fs::create_dir_all(profile.join(run).join("out")).unwrap();
            fs::write(profile.join(run).join(SAME_AS), format!("{}\n0123", Path::new("store/entry").join(id).join("a/b/c/out").display())).unwrap();
        }
        // Libraries: one with a folder of its own, two in the common one, and one there that is gone.
        let (own, common) = (profile.join("build/dep/0011223344556677/out"), profile.join("deps"));
        for d in [&own, &common] { fs::create_dir_all(d).unwrap(); }
        for f in ["libone-11.rlib", "two-22.dll"] { fs::write(common.join(f), b"").unwrap(); }
        assert_eq!(place_of(&own.join("libdep-00.rmeta")), Some(own.clone()));
        assert_eq!((place_of(&common.join("libone-11.rmeta")), place_of(&common.join("two-22.dll"))), (Some(place(&common, "one-11")), Some(place(&common, "two-22"))));
        assert_eq!((profile_of(&own), profile_of(&common)), (Some(profile.as_path()), Some(profile.as_path())));
        let lines = [(own.clone(), "c"), (place(&common, "one-11"), "old"), (place(&common, "one-11"), "d"), (place(&common, "two-22"), "e"), (place(&common, "gone-33"), "f")];
        fs::write(profile.join(UNITS), lines.iter().map(|(p, id)| format!("{} {id}\n", p.display())).collect::<String>()).unwrap();
        let found = uses(&profile);
        fs::remove_dir_all(&profile).unwrap();
        assert_eq!(found, ["a", "b", "c", "d", "e"].map(str::to_owned).into());
    }
}
