//! What this tool may do on the system it runs on. Everything here was made on Windows and rests on how files, links and objects are there.
//! Whatever is not proven for another system is off there, and cargo and rustc do their work as if nobody stood between them.
//!
//! There is no variable to switch one on: a wrong program is worse than a slow build. A part is switched on together with its tests.

/// The crates of the project: those above an edit that nobody can see stay as they are, and earlier states come back (`wrapper.rs`).
pub const ABOVE: bool = cfg!(any(windows, target_os = "linux"));
/// What another build of this computer has compiled is taken from the store (`cold/unit.rs`).
pub const STORE: bool = cfg!(windows);
/// What a build script said and wrote is taken from there as well (`cold/script.rs`).
pub const SCRIPTS: bool = cfg!(windows);

/// A path as this system tells two of them apart. On Windows upper and lower case and the kind of slash say nothing. Elsewhere `Lib.rs` and
/// `lib.rs` are two files, and a backslash is a letter like others.
pub fn path(name: &str) -> String { if cfg!(windows) { name.replace('\\', "/").to_lowercase() } else { name.to_owned() } }

/// The name of cargo's program in the list of processes.
pub const CARGO: &str = if cfg!(windows) { "cargo.exe" } else { "cargo" };

/// A word for the run of cargo that has started this process. No other run ever has the same.
pub fn build() -> Option<String> {
    // Cargo gives its calls a semaphore, and on Windows that has a name of chance. Elsewhere it is an open file, with the same number every time.
    if cfg!(windows) { std::env::var("CARGO_MAKEFLAGS").ok().filter(|m| m.contains("jobserver")) } else { ravust_os::above(CARGO) }
}
