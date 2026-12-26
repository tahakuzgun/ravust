//! Knows a damaged file of the store again. A power cut can leave a file with its whole length and zeros in the place of its content, and a drive or another program can change one at any time.
//! Whoever makes several files that belong together writes a seal last: length and hash of each, and a hash of these lines. So neither a file nor the seal is ever believed as it stands.

use crate::state;
use std::fs;
use std::io::{Error, ErrorKind, Read, Result, Seek, SeekFrom};
use std::path::Path;

/// `head`: what else is written down, some lines. `files`: a line each, its name, length, time and hash.
pub struct Seal { head: String, files: Vec<(String, u64, u128, String)> }

/// Bytes that one thread hashes.
const PIECE: u64 = 4 << 20;
/// A mark before the last line.
const END: &str = "= ";

/// What a file holds: the hashes of its pieces, hashed once more. The library of all packages of an engine has 220 MB, and with one thread that takes four times as long.
fn content(file: &Path) -> Result<String> {
    let size = fs::metadata(file)?.len();
    let pieces: Vec<u64> = (0..size.div_ceil(PIECE).max(1)).map(|i| i * PIECE).collect();
    let one = |from: &u64| -> Result<blake3::Hash> {
        let mut f = fs::File::open(file)?;
        f.seek(SeekFrom::Start(*from))?;
        let mut h = blake3::Hasher::new();
        std::io::copy(&mut f.take(PIECE), &mut h)?;
        Ok(h.finalize())
    };
    let mut all = blake3::Hasher::new();
    for h in state::with_threads(&pieces, 4, one) { all.update(h?.as_bytes()); }
    Ok(of(&all))
}
fn of(h: &blake3::Hasher) -> String { h.finalize().to_hex()[..32].to_owned() }
fn hash(data: &[u8]) -> String {
    let mut all = blake3::Hasher::new();
    if data.is_empty() { all.update(blake3::hash(&[]).as_bytes()); }
    for p in data.chunks(PIECE as usize) { all.update(blake3::hash(p).as_bytes()); }
    of(&all)
}

impl Seal {
    /// Seals the files of a folder. They are on the drive before the seal is.
    pub fn write(dir: &Path, name: &str, head: &str, files: &[&str]) -> Result<()> {
        let mut text = format!("{head}\n");
        for f in files {
            let file = dir.join(f);
            fs::File::options().write(true).open(&file)?.sync_all()?;
            let (size, time) = state::stamp(&file).ok_or(ErrorKind::NotFound)?;
            text += &format!("{f}\t{size}\t{time}\t{}\n", content(&file)?);
        }
        text += &format!("{END}{}", hash(text.as_bytes()));
        state::write_atomic(&dir.join(name), text.as_bytes())
    }

    /// `None`: there is none, or it is damaged.
    pub fn read(dir: &Path, name: &str) -> Option<Self> {
        let text = fs::read_to_string(dir.join(name)).ok()?;
        let (lines, end) = text.rsplit_once(END)?;
        if end != hash(lines.as_bytes()) { return None; }
        let (mut head, mut files) = (String::new(), Vec::new());
        for l in lines.lines() {
            if let [name, size, time, hash] = l.split('\t').collect::<Vec<_>>()[..] { files.push((name.to_owned(), size.parse().ok()?, time.parse().ok()?, hash.to_owned())); } else { head += l; head += "\n"; }
        }
        Some(Self { head, files })
    }

    pub fn head(&self) -> &str { &self.head }

    /// The content of a file, if it is the one that was sealed. `Ok(None)`: it is another one, or gone. `Err`: it cannot be read now, which says nothing about it.
    pub fn take(&self, dir: &Path, name: &str) -> Result<Option<Vec<u8>>> {
        let Some(f) = self.files.iter().find(|f| f.0 == name) else { return Ok(None) };
        match fs::read(dir.join(name)) { Ok(d) => Ok((d.len() as u64 == f.1 && hash(&d) == f.3).then_some(d)), Err(e) if e.kind() == ErrorKind::NotFound => Ok(None), Err(e) => Err(e) }
    }

    /// Have all files the length and the time that they had? This costs nothing.
    pub fn is_there(&self, dir: &Path) -> bool { self.files.iter().all(|(n, size, time, _)| state::stamp(&dir.join(n)) == Some((*size, *time))) }

    /// Does this file hold what it held? It is read for that.
    pub fn is_whole(&self, dir: &Path, name: &str) -> Result<bool> {
        let Some(f) = self.files.iter().find(|f| f.0 == name) else { return Ok(false) };
        match content(&dir.join(name)) { Ok(h) => Ok(h == f.3), Err(e) if e.kind() == ErrorKind::NotFound => Ok(false), Err(e) => Err(Error::new(e.kind(), format!("{name}: {e}"))) }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "only for measuring"]
    fn what_a_look_at_a_file_costs() {
        let file = std::env::var(var!("TEST_FILE")).unwrap();
        for _ in 0..5 { let begun = std::time::Instant::now(); let h = content(Path::new(&file)).unwrap(); println!("{h} {} us", begun.elapsed().as_micros()); }
    }

    #[test]
    fn every_kind_of_harm_is_seen() {
        let dir = std::env::temp_dir().join(format!("{}-seal-{}", crate::name::NAME, std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let long: Vec<u8> = (0..3 * PIECE + 5).map(|i| (i % 251) as u8).collect();
        for (n, d) in [("short", &b"text"[..]), ("empty", b""), ("long", &long)] { fs::write(dir.join(n), d).unwrap(); }
        Seal::write(&dir, "good", "a title\nand more", &["short", "empty", "long"]).unwrap();
        let s = Seal::read(&dir, "good").unwrap();
        assert_eq!(s.head(), "a title\nand more\n");
        assert!(s.is_there(&dir) && s.is_whole(&dir, "long").unwrap() && s.take(&dir, "long").unwrap().unwrap() == long && s.take(&dir, "empty").unwrap().unwrap().is_empty());
        assert!(s.take(&dir, "other").unwrap().is_none() && !s.is_whole(&dir, "other").unwrap());
        for n in ["short", "long"] {
            let (d, time) = (fs::read(dir.join(n)).unwrap(), fs::metadata(dir.join(n)).unwrap().modified().unwrap());
            let mut last = d.clone();
            last.iter_mut().last().into_iter().for_each(|b| *b = 0);
            for (harm, long) in [(d[..d.len() / 2].to_vec(), false), (Vec::new(), false), (vec![0; d.len()], true), (last, true)] {
                fs::write(dir.join(n), &harm).unwrap();
                fs::File::options().write(true).open(dir.join(n)).unwrap().set_modified(time).unwrap();
                assert!(s.is_there(&dir) == long && !s.is_whole(&dir, n).unwrap() && s.take(&dir, n).unwrap().is_none());
            }
            fs::write(dir.join(n), &d).unwrap();
            assert!(!s.is_there(&dir), "another time");
            fs::File::options().write(true).open(dir.join(n)).unwrap().set_modified(time).unwrap();
            assert!(s.is_there(&dir));
        }
        fs::remove_file(dir.join("long")).unwrap();
        assert!(!s.is_there(&dir) && !s.is_whole(&dir, "long").unwrap() && s.take(&dir, "long").unwrap().is_none());
        let whole = fs::read(dir.join("good")).unwrap();
        for at in 0..whole.len() {
            let mut d = whole.clone();
            d[at] ^= 0x5a;
            fs::write(dir.join("good"), &d).unwrap();
            assert!(Seal::read(&dir, "good").is_none(), "byte {at}");
            fs::write(dir.join("good"), &whole[..at]).unwrap();
            assert!(Seal::read(&dir, "good").is_none(), "cut at {at}");
        }
        fs::remove_dir_all(&dir).unwrap();
    }
}
