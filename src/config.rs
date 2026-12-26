//! Cargo's configuration file, which belongs to a person. `setup` writes two or three lines into it, and `remove` gives back the bytes that
//! were there before.
//!
//! The text of before lies in the store (`settings/`). When the file is still the one that `setup` wrote, that text goes back. When somebody
//! has changed the file since, or the note is gone, only the lines of this tool are taken out.

use crate::cold::store;
use crate::next::NEXT;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};
use toml_edit::{DocumentMut, Item, Table, TableLike, Value, value};

/// What stood in the file before, when that is not what `NEXT` says. Empty: nothing.
pub const BEFORE: &str = var!("BEFORE");

/// How the text is written: with a mark at the beginning, and with which end of a line.
#[derive(Clone, Copy, Default)]
struct Form { mark: bool, crlf: bool }

impl Form {
    fn of(text: &str) -> Self { Self { mark: text.starts_with('\u{feff}'), crlf: text.contains("\r\n") } }
    fn write(self, text: &str) -> String {
        let text = text.replace("\r\n", "\n");
        format!("{}{}", if self.mark { "\u{feff}" } else { "" }, if self.crlf { text.replace('\n', "\r\n") } else { text })
    }
}

/// What the file was before and what `setup` made of it.
#[derive(Serialize, Deserialize)]
struct Note { file: PathBuf, before: Option<String>, after: String }

fn note_file(file: &Path) -> Option<PathBuf> { Some(store::root()?.join("settings").join(format!("{}.json", store::hash(&[&file.to_string_lossy().to_lowercase()])))) }
fn note(file: &Path) -> Option<Note> { serde_json::from_slice::<Note>(&fs::read(note_file(file)?).ok()?).ok().filter(|n| n.file == file) }

fn text(file: &Path) -> Result<Option<String>, String> {
    match fs::read_to_string(file) { Ok(t) => Ok(Some(t)), Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None), Err(e) => Err(format!("{}: {e}", file.display())) }
}

fn parse(file: &Path, text: &str) -> Result<DocumentMut, String> { text.strip_prefix('\u{feff}').unwrap_or(text).replace("\r\n", "\n").parse().map_err(|e| format!("{}: {e}", file.display())) }

pub fn read(file: &Path) -> Result<DocumentMut, String> { parse(file, &text(file)?.unwrap_or_default()) }

pub fn wrapper(d: &DocumentMut) -> Option<String> { d.get("build")?.get("rustc-wrapper")?.as_str().map(str::to_owned) }

/// The whole file or nothing: on a full drive the old one stays. A link stays a link.
fn write(file: &Path, text: &str) -> Result<(), String> {
    let to = fs::canonicalize(file).unwrap_or_else(|_| file.to_owned());
    fs::create_dir_all(to.parent().unwrap_or(Path::new("."))).and_then(|()| crate::state::write_atomic(&to, text.as_bytes())).map_err(|e| format!("{}: {e}", file.display()))
}

fn table<'a>(d: &'a mut DocumentMut, name: &str) -> Result<&'a mut dyn TableLike, String> {
    d.entry(name).or_insert(Item::Table(Table::new())).as_table_like_mut().ok_or_else(|| format!("[{name}] is not a table"))
}

/// A path between single quotes, as people write it. Spaces and a comment beside an old value stay.
fn set(t: &mut dyn TableLike, key: &str, new: &str) {
    let mut v: Value = if new.contains('\\') && !new.contains('\'') { format!("'{new}'").parse().unwrap_or_else(|_| new.into()) } else { new.into() };
    match t.get_mut(key).and_then(Item::as_value_mut) { Some(old) => { *v.decor_mut() = old.decor().clone(); *old = v; } None => { t.insert(key, value(v)); } }
}

/// Writes a changed file in the form it had.
pub fn rewrite(file: &Path, d: &DocumentMut) -> Result<(), String> { write(file, &Form::of(&text(file)?.unwrap_or_default()).write(&d.to_string())) }

/// The words of this tool for `file`: how cargo calls it, the wrapper behind it, and what stood there before.
pub struct Words<'a> { pub me: &'a str, pub next: Option<&'a str>, pub before: Option<&'a str> }

/// Writes the words into the file. `mine`: the name of this tool stands there already.
pub fn on(file: &Path, words: &Words, mine: bool, above: Option<&String>) -> Result<(), String> {
    let now = text(file)?;
    let mut d = parse(file, now.as_deref().unwrap_or_default())?;
    let before = if mine { without(file, now.as_deref().unwrap_or_default(), above)? } else { now.clone() };
    set(table(&mut d, "build")?, "rustc-wrapper", words.me);
    for (k, v) in [(NEXT, words.next), (BEFORE, words.before)] {
        match v { Some(v) => set(table(&mut d, "env")?, k, v), None => if let Some(e) = d.get_mut("env").and_then(Item::as_table_like_mut) { e.remove(k); } }
    }
    if !had(before.as_deref(), "env") && d.get("env").and_then(Item::as_table_like).is_some_and(|t| t.is_empty()) { d.remove("env"); }
    let after = Form::of(now.as_deref().unwrap_or_default()).write(&d.to_string());
    if now.as_deref() != Some(&after) { write(file, &after)?; }
    // Only for giving back the very same bytes; without it the words are taken out one by one.
    if let Some(n) = note_file(file) && let Some(dir) = n.parent() && let Ok(b) = serde_json::to_vec(&Note { file: file.to_owned(), before, after }) { let _ = fs::create_dir_all(dir).and_then(|()| crate::state::write_atomic(&n, &b)); }
    Ok(())
}

/// Did the text have a table of this name?
fn had(text: Option<&str>, name: &str) -> bool { text.is_some_and(|t| t.strip_prefix('\u{feff}').unwrap_or(t).parse::<DocumentMut>().is_ok_and(|d| d.contains_key(name))) }

/// The file as it was before; `None`: there was none.
fn without(file: &Path, now: &str, above: Option<&String>) -> Result<Option<String>, String> {
    let note = note(file);
    if let Some(n) = note.as_ref().filter(|n| n.after == now) { return Ok(n.before.clone()); }
    let old = note.as_ref().and_then(|n| n.before.as_deref());
    let mut d = parse(file, now)?;
    let next = super::cli::before(&d, above);
    // Only what this file itself had goes back into it.
    let build = table(&mut d, "build")?;
    match next { Some(n) => set(build, "rustc-wrapper", &n), None => { build.remove("rustc-wrapper"); } }
    if let Some(e) = d.get_mut("env").and_then(Item::as_table_like_mut) { e.remove(NEXT); e.remove(BEFORE); }
    for t in ["build", "env"] { if !had(old, t) && d.get(t).and_then(Item::as_table_like).is_some_and(|t| t.is_empty()) { d.remove(t); } }
    let text = Form::of(now).write(&d.to_string());
    Ok(Some(text).filter(|t| old.is_some() || !t.trim().is_empty()))
}

/// Puts back what the file was. False: this tool does not stand in it.
pub fn off(file: &Path, above: Option<&String>) -> Result<bool, String> {
    let Some(now) = text(file)? else { return Ok(false) };
    if !wrapper(&parse(file, &now)?).is_some_and(|w| super::cli::is_me(&w)) { return Ok(false); }
    match without(file, &now, above)? {
        Some(t) => write(file, &t)?,
        None => {
            fs::remove_file(file).map_err(|e| format!("{}: {e}", file.display()))?;
            // `setup` had to make the folder of a project that had none. One with anything in it stays.
            if let Some(dir) = file.parent().filter(|d| d.ends_with(".cargo")) { let _ = fs::remove_dir(dir); }
        }
    }
    if let Some(n) = note_file(file) { let _ = fs::remove_file(n); }
    Ok(true)
}
