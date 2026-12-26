//! A folder for the tests that need files compressed by Windows. Not every drive can hold them: on GitHub's computers the one with the repository can't, and the system's can.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// The folder of all tests, or one on the drive of the person's own files. `None`: neither of them can, and there is nothing to test. What was found goes past the test runner, which shows nothing of a test that
/// is good.
pub fn folder(name: &str) -> Option<PathBuf> {
    let mut said = String::new();
    let own = PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap()).join("Temp").join("ravust-tests");
    let found = [Path::new(env!("CARGO_TARGET_TMPDIR")).to_owned(), own].into_iter().find(|dir| {
        fs::create_dir_all(dir).unwrap();
        let (file, text) = (dir.join(format!("probe-{name}-{}", std::process::id())), b"the same words over and over ".repeat(9000));
        fs::write(&file, &text).unwrap();
        let o = Command::new("compact").args(["/c", "/i", "/a", "/exe:xpress16k"]).arg(&file).stdin(Stdio::null()).output().unwrap();
        let small = ravust_os::size_on_disk(&file).unwrap() < text.len() as u64 / 2;
        fs::remove_file(&file).unwrap();
        if !small { said += &format!(" {} compresses nothing, compact.exe says: {}", dir.display(), String::from_utf8_lossy(&o.stdout).split_whitespace().collect::<Vec<_>>().join(" ")); }
        small
    });
    if !said.is_empty() {
        let what = found.as_ref().map_or_else(|| "NOT TESTED".to_owned(), |d| format!("TESTED ELSEWHERE, in {}", d.display()));
        std::io::stderr().write_all(format!("{what}: {name}:{said}\n").as_bytes()).unwrap();
    }
    found
}
