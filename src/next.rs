//! Another wrapper behind this one, such as sccache (`RAVUST_NEXT`, written by `setup`). It helps where this tool does nothing. If it is
//! gone or broken, rustc is called without it: nobody's build may stop because of a cache.

use crate::name::NAME;
use std::ffi::OsString;
use std::io::{self, BufRead, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus};

pub const NEXT: &str = var!("NEXT");

/// Never this program itself: that would go round for ever.
fn set() -> Option<OsString> { std::env::var_os(NEXT).filter(|n| !n.is_empty() && Path::new(n).file_stem().is_none_or(|s| s != NAME)) }

/// The program that a word in a setting stands for: a path, or a name that lies on the search path.
pub fn program(word: &Path) -> Option<PathBuf> {
    let there = |p: PathBuf| if p.is_file() { Some(p) } else { let mut e = p.into_os_string(); e.push(std::env::consts::EXE_SUFFIX); Some(PathBuf::from(e)).filter(|p| p.is_file()) };
    if word.components().count() > 1 { return there(word.to_owned()); }
    std::env::split_paths(&std::env::var_os("PATH")?).find_map(|d| there(d.join(word)))
}

/// Marks of builds that ended long ago (`say`).
pub fn sweep() {
    for e in std::fs::read_dir(std::env::temp_dir()).into_iter().flatten().filter_map(Result::ok).filter(|e| e.file_name().to_string_lossy().starts_with(concat!(name!(), "-next-"))) {
        if e.metadata().and_then(|m| m.modified()).is_ok_and(|t| t.elapsed().is_ok_and(|a| a.as_secs() > 24 * 3600)) { let _ = std::fs::remove_file(e.path()); }
    }
}

/// One line a build, not one a crate.
fn say(what: &str) {
    let build = crate::system::build().unwrap_or_default();
    let mark = std::env::temp_dir().join(format!("{NAME}-next-{:016x}", crate::objects::hash64(format!("{build}{what}").as_bytes())));
    if std::fs::File::create_new(mark).is_ok() { eprintln!("{NAME}: {what}; rustc is called without it"); }
}

/// Ends when the command has. What it says goes on at once, and into `heard`.
fn status(c: &mut Command, heard: Option<&mut Vec<u8>>) -> io::Result<ExitStatus> {
    let Some(heard) = heard else { return c.status() };
    let mut child = c.stderr(std::process::Stdio::piped()).spawn()?;
    if let Some(err) = child.stderr.take() {
        let (mut err, mut line) = (io::BufReader::new(err), Vec::new());
        while err.read_until(b'\n', &mut line).is_ok_and(|n| n > 0) {
            let _ = io::stderr().write_all(&line);
            heard.append(&mut line);
        }
    }
    child.wait()
}

/// Calls rustc by way of the next wrapper.
pub fn call(rustc: &OsString, args: &[OsString], mut heard: Option<&mut Vec<u8>>) -> io::Result<ExitStatus> {
    if let Some(next) = set() {
        match program(Path::new(&next)) {
            // sccache itself goes on without its server when it is told to.
            Some(p) => match status(Command::new(p).arg(rustc).args(args).env("SCCACHE_IGNORE_SERVER_IO_ERROR", "1"), heard.as_deref_mut()) {
                // rustc ends with 1 or 101 when something is wrong with the source, sccache with 2 when something is wrong with itself.
                Ok(s) if s.code() != Some(2) => return Ok(s),
                _ => say(&format!("{} does not work", next.to_string_lossy())),
            },
            None => say(&format!("{} is not there", next.to_string_lossy())),
        }
    }
    status(Command::new(rustc).args(args), heard)
}
