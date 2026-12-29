//! The first build: crates that some other build of this machine has already compiled are taken from a store.
//!
//! Dependencies are the same in every project, checkout and worktree, yet each target folder compiles them again. Two things
//! are kept here for all of them, below one folder of the user:
//! * what rustc made from a dependency: library, procedural macro or build script (`unit.rs`),
//! * what a dependency's build script printed and wrote when it ran (`script.rs`).
//!
//! Nothing is guessed: a result is used only when every input is the same (see `docs/first-build.md`).

mod doctor;
pub(crate) mod later;
pub(crate) mod pack;
mod behind;
mod script;
mod everywhere;
mod shared;
pub mod squeeze;
pub(crate) mod store;
mod unit;
pub(crate) mod thin;
mod old;
pub(crate) mod users;

pub use doctor::doctor;
pub use pack::{BESIDE, TIDY, busy, take_up, work as tidy_store};

/// Something waits for a moment without a build.
pub fn work_later() { if let Some(root) = store::root().filter(|r| r.is_dir()) { pack::start(&root); } }
pub use store::{hash, root};
pub use script::{is_script, run as run_script};
pub use unit::below_of;
pub use unit::program::{keep as keep_program, run as run_program, take as take_program};
pub use unit::{again, call_of, keep_made, keep_noted, near, note, run, symbols_of, taken_or_made, words};

/// `RAVUST_COLD=0` leaves every first build to rustc.
fn is_off() -> bool { !crate::system::STORE || std::env::var_os(var!("COLD")).is_some_and(|v| v == "0") || std::env::var_os(var!("OFF")).is_some() }

/// What the store has done with this call, for `ravust why`.
static LAST: std::sync::Mutex<String> = std::sync::Mutex::new(String::new());
pub fn last() -> Option<String> { LAST.lock().ok().map(|l| l.clone()).filter(|l| !l.is_empty()) }

/// That this call did not wait any longer for another build, for `ravust why`.
static ALONE: std::sync::Mutex<String> = std::sync::Mutex::new(String::new());
pub fn alone() -> Option<String> { ALONE.lock().ok().map(|l| l.clone()).filter(|l| !l.is_empty()) }
pub(crate) fn goes_on_alone(seconds: u64) {
    let what = format!("waited {seconds} s for another build that makes the same, and went on alone");
    log(&what);
    if let Ok(mut a) = ALONE.lock() { *a = what; }
}

/// The variables that a macro nobody knows may read, as one word.
pub fn environment_hash() -> String { environment_without(&|_| false) }

pub fn environment_without(left_out: &dyn Fn(&str) -> bool) -> String {
    let mut l: Vec<String> = script::environment(None).into_iter().filter(|(k, _)| !left_out(k)).map(|(k, v)| format!("{k}={v}")).collect();
    l.sort();
    store::hash(&l.iter().map(String::as_str).collect::<Vec<_>>())
}

pub(crate) const NOTHING_KEPT: &str = "nothing kept for this call";

/// One line a unit into the file that `RAVUST_COLD_LOG` names.
pub(crate) fn log(line: &str) {
    use std::io::Write;
    // The key holds the variables, so with another value nothing is found, and nobody would find out why.
    let more = script::about_variables().filter(|_| line.contains(NOTHING_KEPT)).map(|m| line.replace(NOTHING_KEPT, &format!("{NOTHING_KEPT}, {m}")));
    let line = more.as_deref().unwrap_or(line);
    if let Ok(mut l) = LAST.lock() { line.split_once(": ").map_or(line, |(_, what)| what).clone_into(&mut l); }
    let Some(file) = std::env::var_os(var!("COLD_LOG")) else { return };
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(file) { let _ = f.write_all(format!("{line}\n").as_bytes()); }
}
