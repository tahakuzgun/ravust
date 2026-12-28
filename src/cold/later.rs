//! Results that stay where they are until somebody asks for them.
//!
//! After an edit the crates above are compiled again, build after build, and nearly none of these results is ever used elsewhere. Reading,
//! checking and copying them costs as much as the compiler itself in a small crate, and each fills the store. So the store only notes in
//! which target folder such a library lies. The first checkout that needs it makes the entry, if the files are still the same ones.
//!
//! The first build of a project leaves its own crates in the same way, so that nobody waits for the store. Such a note also says how the
//! compiler was called, and the work after the build makes the entries ([`settle`]). A note stays until its entry is there, and an entry
//! gets its name when it is finished, so whoever is stopped in between leaves nothing that is half done.

use super::store::{self, Made};
use crate::state::{hash_file, stamp, write_atomic};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Serialize, Deserialize)]
pub struct Later {
    pub key: String,
    pub made: Made,
    /// Cargo's folder with the files, and the files with size and time.
    pub out: PathBuf,
    pub files: Vec<(String, u64, u128)>,
    /// What a check made gets another time from cargo after the call. For these files the content tells.
    #[serde(default)]
    pub hashes: Vec<(String, String)>,
    /// The output folder of the crate's build script in that checkout, when it has a kept twin.
    pub script: Option<(String, String)>,
    pub said: String,
    /// What the rebuild side remembers there about the crate.
    pub state: PathBuf,
    /// From a first build: the work after it makes the entry without being asked.
    #[serde(default)]
    pub call: Option<Call>,
    /// Compiled without rustc's notes.
    #[serde(default)]
    pub plain: bool,
}

/// A call of the compiler. The variables are those that enter the key; tokens for registries are not among them.
#[derive(Clone, Serialize, Deserialize)]
pub struct Call { pub args: Vec<String>, pub cwd: PathBuf, pub env: Vec<(String, String)>, pub program: bool }

/// Names the kind of result in the process that makes one entry.
pub const KEEP: &str = var!("KEEP_NOTED");
/// The key that was found when the compiler ran. Behind an unknown macro every variable is part of it, also what a build script has set, and the
/// process that makes the entry does not have those.
pub const KEY: &str = var!("NOTED_KEY");

/// Variables that belong to one call of cargo and not to the machine.
pub fn is_of_call(name: &str) -> bool { name.starts_with("CARGO") || name.starts_with("RUST") || name.starts_with("DEP_") || name.starts_with(crate::name::PREFIX) || name == "OUT_DIR" }

/// Makes entries of what first builds have left in their folders. Each in a process of its own, because folder and variables of a call
/// belong to the whole process.
pub fn settle(root: &Path, pause: &dyn Fn(), is_stopped: &dyn Fn() -> bool) {
    let Ok(me) = std::env::current_exe() else { return };
    for file in fs::read_dir(root.join("later").join("unit")).into_iter().flatten().filter_map(Result::ok).map(|e| e.path()) {
        let Some(l) = read(&file) else { continue };
        let Some(call) = &l.call else { continue };
        pause();
        if is_stopped() { return; }
        let make = || {
            let mut c = std::process::Command::new(&me);
            for (k, _) in std::env::vars_os() { if is_of_call(&k.to_string_lossy()) { c.env_remove(k); } }
            let (program, args) = call.args.split_first()?;
            let file = std::env::temp_dir().join(format!("{}-args-{}", crate::name::NAME, l.key));
            let is_long = args.iter().map(|a| a.len() + 3).sum::<usize>() > 30_000;
            c.arg(program);
            if is_long { fs::write(&file, args.join("\n")).ok()?; c.arg(format!("@{}", file.display())); } else { c.args(args); }
            c.current_dir(&call.cwd).envs(call.env.iter().map(|(k, v)| (k, v))).env(var!("COLD_DIR"), root).env(KEEP, if call.program { "program" } else { "library" }).env(KEY, &l.key);
            c.stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null());
            let done = super::pack::low(&mut c).status().is_ok_and(|s| s.success());
            if is_long { let _ = fs::remove_file(file); }
            Some(done)
        };
        let done = l.is_there() && make() == Some(true);
        // A build may have written a new note in the meantime. That one stays.
        let Some(mut now) = read(&file).filter(|n| n.key == l.key && n.files == l.files) else { continue };
        if done || !now.is_there() {
            drop_pointer(root, &l.key, file.file_stem().and_then(|n| n.to_str()).unwrap_or_default());
            let _ = fs::remove_file(&file);
        } else {
            // Not possible from here. Another checkout can still ask for it.
            now.call = None;
            let _ = serde_json::to_vec(&now).map(|t| write_atomic(&file, &t));
        }
    }
}

fn unit(root: &Path, name: &str) -> PathBuf { root.join("later").join("unit").join(format!("{name}.json")) }
fn pointer(root: &Path, key: &str) -> PathBuf { root.join("later").join("key").join(key) }

/// Files that belong to one library, or to the metadata that a check made of it.
pub fn files(out: &Path, stem: &str, check: bool) -> Option<Vec<(String, u64, u128)>> {
    [format!("lib{stem}.rlib"), format!("lib{stem}.rmeta"), format!("{stem}.d")].into_iter().skip(usize::from(check)).map(|n| { let (size, time) = stamp(&out.join(&n))?; Some((n, size, time)) }).collect()
}

/// The files among them that cargo gives another time.
pub fn hashes(out: &Path, stem: &str) -> Vec<(String, String)> { let n = format!("lib{stem}.rmeta"); hash_file(&out.join(&n)).map(|h| (n, h)).into_iter().collect() }

impl Later {
    pub fn is_there(&self) -> bool {
        self.files.iter().all(|(n, size, time)| stamp(&self.out.join(n)).is_some_and(|now| now == (*size, *time) || now.0 == *size && self.hashes.iter().any(|(f, h)| f == n && hash_file(&self.out.join(n)).as_ref() == Some(h))))
    }

    /// Has what was copied from there to `dir` the content that was noted? Between two looks somebody can have written the file twice.
    pub fn is_copy(&self, dir: &Path) -> bool { self.hashes.iter().all(|(n, h)| hash_file(&dir.join(n)).as_ref() == Some(h)) }

    /// One note for a crate and target folder: an older one is about files that are gone.
    pub fn write(&self, root: &Path) -> std::io::Result<()> {
        let name = store::hash(&[&self.out.to_string_lossy(), self.files.first().map_or("", |f| &f.0)]);
        let (file, to) = (unit(root, &name), pointer(root, &self.key));
        for d in [&file, &to] { if let Some(d) = d.parent() { fs::create_dir_all(d)?; } }
        if let Some(old) = read(&file).filter(|o| o.key != self.key) { drop_pointer(root, &old.key, &name); }
        write_atomic(&file, &serde_json::to_vec(self)?)?;
        write_atomic(&to, name.as_bytes())?;
        tidy(root);
        Ok(())
    }
}

fn read(file: &Path) -> Option<Later> { serde_json::from_slice(&fs::read(file).ok()?).ok() }

fn drop_pointer(root: &Path, key: &str, name: &str) {
    let p = pointer(root, key);
    if fs::read_to_string(&p).is_ok_and(|n| n == name) { let _ = fs::remove_file(p); }
}

/// What some target folder has for this key. A note about files that changed since is thrown away.
pub fn find(root: &Path, key: &str) -> Option<Later> {
    // The name becomes part of a path.
    let name = fs::read_to_string(pointer(root, key)).ok().filter(|n| store::is_id(n))?;
    let l = read(&unit(root, &name)).filter(|l| l.key == key && l.is_there());
    if l.is_none() { drop_pointer(root, key, &name); }
    l
}

/// Once a day: notes about target folders that no longer exist go.
fn tidy(root: &Path) {
    let stamp = root.join("later").join("tidied");
    if fs::metadata(&stamp).and_then(|m| m.modified()).is_ok_and(|t| t.elapsed().is_ok_and(|a| a.as_secs() < 24 * 3600)) || crate::state::mark(&stamp).is_err() { return; }
    for e in fs::read_dir(root.join("later").join("unit")).into_iter().flatten().filter_map(Result::ok).filter(|e| store::is_mine(&e.file_name())) {
        if !read(&e.path()).is_some_and(|l| l.is_there()) { let _ = fs::remove_file(e.path()); }
    }
    for e in fs::read_dir(root.join("later").join("key")).into_iter().flatten().filter_map(Result::ok).filter(|e| store::is_mine(&e.file_name())) {
        if !fs::read_to_string(e.path()).is_ok_and(|n| unit(root, &n).is_file()) { let _ = fs::remove_file(e.path()); }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    /// Cargo changes the time of what a check made. The content then decides, and not the size.
    #[test]
    fn the_same_file_at_another_time() {
        let out = std::env::temp_dir().join(format!("later-{}", std::process::id()));
        fs::create_dir_all(&out).unwrap();
        for (n, text) in [("libx-1.rmeta", "one"), ("x-1.d", "list")] { fs::write(out.join(n), text).unwrap(); }
        let (files, hashes) = (files(&out, "x-1", true).unwrap(), hashes(&out, "x-1"));
        let l = Later { key: "k".into(), made: Made::default(), out: out.clone(), files, hashes, script: None, said: String::new(), state: PathBuf::new(), call: None, plain: false };
        assert!(l.is_there());
        let later = std::time::SystemTime::now() + std::time::Duration::from_secs(5);
        let time = |n: &str| crate::state::set_time(&out.join(n), later).unwrap();
        time("libx-1.rmeta");
        assert!(l.is_there() && l.is_copy(&out), "another time");
        fs::write(out.join("libx-1.rmeta"), "two").unwrap();
        time("libx-1.rmeta");
        assert!(!l.is_there() && !l.is_copy(&out), "another content of the same size");
        assert!(super::files(&out, "x-1", false).is_none(), "a build has a library, too");
        fs::remove_dir_all(out).unwrap();
    }
}
