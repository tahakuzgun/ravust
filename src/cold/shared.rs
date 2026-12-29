//! A folder that two computers of one person use together (`RAVUST_SHARED`). It is a second store behind the own one.
//!
//! One result is one file there: `ravust-1/<start of key>/<key>/<entry>`. It appears by a rename, holds a hash of all it has, and says which files
//! went into it. What comes from there is compared with the files of this computer by content and becomes an entry of the own store, so a
//! program is never made from the shared folder itself. Whoever may write there can change your programs.
//!
//! No build waits for this folder. It is asked with a time limit, and one that does not answer is left alone for a while. What was made here
//! is handed over after the build (`pack.rs`).

use super::store::{self, Made};
use crate::state::{identify, set_time, write_atomic};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::{Duration, SystemTime};

/// Bump when the files there look different.
const LAYOUT: &str = concat!(name!(), "-1");
const MAGIC: &[u8] = concat!(name!(), " shared result 1\n").as_bytes();
const HASH: usize = 32;
/// Names of results in the own store that are still to be handed over, each with the folder in it.
const WAITING: &str = "share";
/// Is there while the folder is left alone.
const AWAY: &str = "away";
const LEFT_ALONE: Duration = Duration::from_secs(600);
/// A result that nobody could hand over for so long stays here.
const TOO_OLD: Duration = Duration::from_secs(7 * 24 * 3600);
/// So long a build waits for the first answer.
const ANSWER: Duration = Duration::from_millis(1000);
/// And for a file: a second, and one more for so many bytes.
const SPEED: u64 = 10 << 20;

#[derive(Serialize, Deserialize)]
struct Head { key: String, made: Made, lasting: Vec<String>, files: Vec<(String, usize)> }

fn folder() -> Option<PathBuf> { std::env::var_os(var!("SHARED")).map(PathBuf::from).filter(|d| d.is_absolute()) }

fn place(folder: &Path, key: &str) -> PathBuf { folder.join(LAYOUT).join(&key[..2]).join(key) }

/// Notes a new result for later. Nothing here may stop a build.
pub fn remember(root: &Path, key: &str, made: &Made) {
    if let Some(f) = folder() && let Some(f) = f.to_str() { let d = root.join(WAITING); let _ = fs::create_dir_all(&d).and_then(|()| write_atomic(&d.join(format!("{key}-{}", made.entry)), f.as_bytes())); }
}

/// The work after a build. `calm` waits until no build runs; `false`: the rest is for the next time.
pub fn hand_over(root: &Path, calm: &dyn Fn() -> bool) {
    for e in fs::read_dir(root.join(WAITING)).into_iter().flatten().filter_map(Result::ok) {
        let name = e.file_name().to_string_lossy().into_owned();
        let Some((key, entry)) = name.split_once('-').filter(|(k, e)| store::is_id(k) && store::is_id(e)) else { continue };
        if !calm() { return; }
        let Ok(to) = fs::read_to_string(e.path()).map(PathBuf::from) else { continue };
        // The folder itself is never made: where a drive is missing, this would fill another one.
        let done = to.is_dir() && match give(root, &to, key, entry) { Ok(()) => true, Err(e) => { super::log(&format!("{entry} shared: not handed over, {e}")); false } };
        let is_old = e.metadata().and_then(|m| m.modified()).is_ok_and(|t| t.elapsed().is_ok_and(|a| a > TOO_OLD));
        if done || is_old { let _ = fs::remove_file(e.path()); }
    }
}

/// An entry that is not there any more, or is damaged, is no error: there is nothing to give.
fn give(root: &Path, folder: &Path, key: &str, entry: &str) -> io::Result<()> {
    let to = place(folder, key).join(entry);
    let dir = store::entry(root, entry);
    let Some(made) = store::made(root, key, entry).filter(|m| !m.bound && store::is_whole(&dir)) else { return Ok(()) };
    if to.is_file() { return Ok(()); }
    let data = pack(&dir, key, made)?;
    let new = folder.join(LAYOUT).join("new");
    fs::create_dir_all(&new)?;
    fs::create_dir_all(to.parent().unwrap_or(folder))?;
    let new = new.join(format!("{}-{entry}", super::everywhere::computer(root).unwrap_or_default()));
    fs::write(&new, data).and_then(|()| fs::rename(&new, &to)).inspect_err(|_| { let _ = fs::remove_file(&new); })
}

fn pack(dir: &Path, key: &str, mut made: Made) -> io::Result<Vec<u8>> {
    // Times and folders of this computer say nothing on another one.
    made.home.clear();
    for id in made.inputs.values_mut() { id.time = 0; }
    let mut head = Head { key: key.to_owned(), made, lasting: store::shared(dir), files: Vec::new() };
    let mut all = Vec::new();
    for e in fs::read_dir(dir)? {
        let e = e?;
        if e.file_name() != "stderr" && store::is_ours(&e.file_name()) { continue; }
        let name = e.file_name().into_string().ok().filter(|n| is_name(n) && e.path().is_file()).ok_or_else(|| io::Error::other("a file with an unusual name"))?;
        let data = store::read(&e.path())?;
        head.files.push((name, data.len()));
        all.extend_from_slice(&data);
    }
    let text = serde_json::to_vec(&head)?;
    let inner = zstd::encode_all(&[&(text.len() as u64).to_le_bytes()[..], &text, &all].concat()[..], 3)?;
    Ok([MAGIC, blake3::hash(&inner).as_bytes(), &inner].concat())
}

/// `None`: damaged, or something else.
fn unpack(data: &[u8]) -> Option<(Head, Vec<u8>)> {
    let (hash, inner) = data.strip_prefix(MAGIC)?.split_at_checked(HASH)?;
    if blake3::hash(inner).as_bytes() != hash { return None; }
    let mut all = zstd::decode_all(inner).ok()?;
    let start = 8 + usize::try_from(u64::from_le_bytes(all.get(..8)?.try_into().ok()?)).ok()?;
    let head: Head = serde_json::from_slice(all.get(8..start)?).ok()?;
    all.drain(..start);
    let sum = head.files.iter().try_fold(0usize, |n, f| n.checked_add(f.1))?;
    (sum == all.len() && store::is_id(&head.made.entry) && !head.made.bound && head.files.iter().all(|f| is_name(&f.0) && (f.0 == "stderr" || !store::is_ours(f.0.as_ref())))
        && head.lasting.iter().all(|l| head.files.iter().any(|f| f.0 == *l))).then_some((head, all))
}

/// A name that stays in its folder on every system.
fn is_name(n: &str) -> bool { !n.is_empty() && n.len() < 200 && !n.starts_with('.') && !n.ends_with('.') && n.bytes().all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b)) }

/// Looks for a result there and makes an entry of the own store from it. `home` names the folders of this computer, `value` gives a variable and
/// `file` the place of a file here. `false`: nothing that fits.
pub fn fetch(root: &Path, key: &str, home: &str, value: &dyn Fn(&str) -> Option<String>, file: &dyn Fn(&str) -> PathBuf) -> bool {
    let Some(folder) = folder().filter(|_| !is_left_alone(root) && !store::is_full(root)) else { return false };
    let Ok(all) = ask(folder.clone(), place(&folder, key)) else { let _ = fs::create_dir_all(root.join(WAITING)).and_then(|()| crate::state::mark(&root.join(WAITING).join(AWAY))); return false };
    for data in all {
        let Some((head, bytes)) = unpack(&data).filter(|(h, _)| h.key == key) else { super::log(&format!("{key} shared: a damaged file is left alone")); continue };
        if take_in(root, head, &bytes, home, value, file).is_some() { return true; }
    }
    false
}

fn is_left_alone(root: &Path) -> bool { fs::metadata(root.join(WAITING).join(AWAY)).and_then(|m| m.modified()).is_ok_and(|t| t.elapsed().is_ok_and(|e| e < LEFT_ALONE)) }

struct Slow;

/// The files of one key. The system can hold a call to a computer that is switched off for a minute, so another thread asks, and nobody waits
/// for its end.
fn ask(folder: PathBuf, at: PathBuf) -> Result<Vec<Vec<u8>>, Slow> {
    let (say, hear) = mpsc::channel::<Option<Result<u64, Vec<u8>>>>();
    std::thread::spawn(move || {
        #[cfg(debug_assertions)]
        if let Some(ms) = std::env::var(var!("TEST_SLOW_SHARE")).ok().and_then(|v| v.parse().ok()) { std::thread::sleep(Duration::from_millis(ms)); }
        let Ok(list) = fs::read_dir(&at) else {
            // Nothing for this key, or no folder at all?
            if folder.is_dir() { let _ = say.send(None); }
            return;
        };
        for f in list.take(store::VARIANTS).filter_map(Result::ok).map(|e| e.path()) {
            let Ok(m) = fs::metadata(&f) else { continue };
            if say.send(Some(Ok(m.len()))).is_err() { return; }
            // Somebody may take the folder away in the middle.
            let Ok(data) = fs::read(&f) else { return };
            if say.send(Some(Err(data))).is_err() { return; }
        }
        let _ = say.send(None);
    });
    let (mut all, mut limit) = (Vec::new(), ANSWER);
    loop {
        match hear.recv_timeout(limit).map_err(|_| Slow)? {
            None => return Ok(all),
            Some(Ok(size)) => limit = ANSWER + Duration::from_secs(size / SPEED),
            Some(Err(data)) => { all.push(data); limit = ANSWER; }
        }
    }
}

/// Everything it read has to be the same here, by content: size and time say nothing about a file of another computer.
fn take_in(root: &Path, head: Head, bytes: &[u8], home: &str, value: &dyn Fn(&str) -> Option<String>, file: &dyn Fn(&str) -> PathBuf) -> Option<()> {
    let mut made = head.made;
    if made.env.iter().any(|(k, v)| value(k).map(|v| store::hash(&[&v])) != *v) { return None; }
    let mut inputs = BTreeMap::new();
    for (name, there) in &made.inputs {
        let here = identify(&file(name), None).filter(|h| h.hash == there.hash)?;
        inputs.insert(name.clone(), here);
    }
    // From here on it is one of this computer.
    made.inputs = inputs;
    home.clone_into(&mut made.home);
    let to = store::entry(root, &made.entry);
    if !store::is_whole(&to) {
        let _ = fs::remove_dir_all(&to);
        let new = store::begin(root).ok()?;
        let write = || -> io::Result<()> {
            let mut at = 0;
            for (name, size) in &head.files {
                fs::write(new.join(name), &bytes[at..at + size])?;
                if head.lasting.contains(name) { set_time(&new.join(name), SystemTime::UNIX_EPOCH + crate::state::SHARED)?; }
                at += size;
            }
            store::note_shared(&new, &head.lasting)?;
            store::seal(&new)?;
            fs::rename(&new, &to)
        };
        if write().is_err() { let _ = fs::remove_dir_all(&new); return None; }
    }
    store::keep(root, &head.key, made).ok()
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn a_damaged_file_is_nothing() {
        let dir = std::env::temp_dir().join(format!("{}-shared-{}", crate::name::NAME, std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        for (n, t) in [("liba-1.rlib", "library"), ("stderr", "said"), ("how.json", "of this computer")] { fs::write(dir.join(n), t).unwrap(); }
        let key = store::hash(&["key"]);
        let made = Made { entry: store::hash(&["entry"]), home: "/home/me".into(), ..Made::default() };
        let data = pack(&dir, &key, made.clone()).unwrap();
        fs::write(dir.join("a name"), "").unwrap();
        assert!(pack(&dir, &key, made).is_err(), "a name that is not for every system");
        fs::remove_dir_all(&dir).unwrap();
        let (head, _) = unpack(&data).unwrap();
        let mut names: Vec<_> = head.files.iter().map(|f| f.0.as_str()).collect();
        names.sort_unstable();
        assert_eq!((names, head.made.home.as_str()), (vec!["liba-1.rlib", "stderr"], ""));
        for i in 0..data.len() { let mut d = data.clone(); d[i] ^= 1; assert!(unpack(&d).is_none(), "byte {i}"); assert!(unpack(&data[..i]).is_none(), "{i} bytes"); }
        for n in ["../a", "a/b", "a\\b", "c:a", "", "..", ".a", "a."] { assert!(!is_name(n), "{n}"); }
    }
}
