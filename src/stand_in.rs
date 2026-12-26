//! Lies where cargo expects the build script of a package. It starts the tool, which looks whether the store has the result, and when the tool
//! is not on this computer any more, the script itself. A program of its own, because the tool would be copied into every target folder once a
//! script: it is fifty times larger. `build.rs` compiles it, and the tool carries it inside.
#![allow(dead_code)]

#[macro_use]
mod name;
#[path = "cold/behind.rs"]
mod behind;

use std::path::Path;
use std::process::{exit, Command};

fn main() {
    let fail = |why: String| -> ! { eprintln!("{}: {why}", name::NAME); exit(101) };
    let me = match std::env::current_exe() { Ok(m) => m, Err(e) => fail(e.to_string()) };
    // Cargo must not take silence for an answer.
    let Some(script) = behind::behind(&me) else { fail(format!("the build script that belongs to {} is gone; run `cargo clean`", me.display())) };
    let tool = std::fs::read_to_string(behind::tool_file(&script)).ok().filter(|t| Path::new(t).is_file());
    let args = || std::env::args_os().skip(1);
    if let Some(t) = tool {
        // Something else can lie there now, or half of it. Then the script does its own work.
        if let Ok(s) = Command::new(t).arg(behind::CALL).arg(&me).args(args()).status() { exit(s.code().unwrap_or(101)) }
    }
    if let Err(why) = behind::unmark() { fail(why) }
    match Command::new(&script).args(args()).status() { Ok(s) => exit(s.code().unwrap_or(101)), Err(e) => fail(format!("cannot start {}: {e}", script.display())) }
}
