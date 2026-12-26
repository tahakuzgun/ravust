//! Where the parts of a build script's stand-in lie. The stand-in is made of this file too (`stand_in.rs`), so nothing else of ours but the
//! name is used here.

use std::fs;
use std::path::{Path, PathBuf};

/// Lies beside a script's output folder that was taken from the store, and names what it is the same as.
pub const SAME_AS: &str = concat!(name!(), "-same-as");
/// How the stand-in starts the tool: `<tool> --build-script <stand-in> <what cargo has passed>`.
pub const CALL: &str = "--build-script";

pub fn real(exe: &Path) -> PathBuf { exe.with_extension(if cfg!(windows) { "real.exe" } else { "real" }) }

/// The name of the tool that the stand-in starts lies beside the real script.
pub fn tool_file(real: &Path) -> PathBuf { real.with_extension("tool") }

/// The script that belongs to this name.
pub fn behind(me: &Path) -> Option<PathBuf> {
    let direct = real(me);
    if direct.is_file() { return Some(direct); }
    let name = me.file_stem()?.to_str()?.replace('-', "_");
    let end = if cfg!(windows) { ".real.exe" } else { ".real" };
    let plain = me.with_file_name(format!("{name}{end}"));
    if plain.is_file() { return Some(plain); }
    let mine = format!("{name}-");
    let mut l: Vec<PathBuf> = fs::read_dir(me.parent()?).ok()?.filter_map(Result::ok).filter(|e| e.file_name().to_str().is_some_and(|n| n.strip_prefix(&mine).and_then(|n| n.strip_suffix(end)).is_some_and(|h| !h.contains(['-', '.'])))).map(|e| e.path()).collect();
    l.sort_by_key(|p| fs::metadata(p).and_then(|m| m.modified()).ok());
    l.pop()
}

/// From here on the folder can get other files, whoever writes them. With the mark of an earlier run the crate would be compiled from its files.
pub fn unmark() -> Result<(), String> {
    let Some(mark) = std::env::var_os("OUT_DIR").map(|o| Path::new(&o).with_file_name(SAME_AS)) else { return Ok(()) };
    match fs::remove_file(&mark) { Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(format!("{} cannot be deleted: {e}", mark.display())), _ => Ok(()) }
}
