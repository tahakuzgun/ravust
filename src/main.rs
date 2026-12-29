//! ravust: recompile only what a change can reach, link the rest again.
#[macro_use]
mod name;
mod ahead;
mod beside;
mod call;
mod calls;
mod cli;
mod coff;
mod cold;
mod config;
mod coverage;
mod debug_names;
mod dwarf;
mod inplace;
mod slots;
mod versions;
mod interface;
mod lines;
mod linker;
mod meta;
mod next;
mod objects;
mod once;
mod phone;
mod reach;
mod record;
mod rest;
mod same;
mod seal;
mod state;
mod system;
mod world;
mod wrapper;

use std::ffi::OsString;

fn main() {
    state::note_begin();
    let args: Vec<OsString> = std::env::args_os().skip(1).collect();
    // The work after a build does not count as a build.
    if let Some(code) = cold::keep_noted(&args) { std::process::exit(code); }
    // Tells the work on the store to wait (`cold/pack.rs`). It ends with the process.
    let busy = cold::busy(&args);
    if cold::is_script() { std::process::exit(cold::run_script()); }
    let name = |i: usize| args.get(i).and_then(|a| std::path::Path::new(a).file_stem()).map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    // `ravust rustc ...`, `ravust clippy-driver rustc ...`; checked first, because a macro may start cargo inside rustc.
    if name(0) == "rustc" || name(0) == "clippy-driver" { cold::take_up(); std::process::exit(wrapper::run(&args[0], &args[1..])); }
    // Another workspace wrapper in between: not ours to judge.
    if name(1) == "rustc" { std::process::exit(wrapper::plain(&args[0], &args[1..])); }
    if let Some(code) = linker::as_linker(&args) { std::process::exit(code); }
    if name(0) == cold::TIDY && let Some(root) = args.get(1) { drop(busy); return cold::tidy_store(std::path::Path::new(root), args.get(2).is_some_and(|a| a == cold::BESIDE)); }
    if name(0) == "pack-trial" { drop(busy); return cold::squeeze::trial(&args[1..]); }
    if name(0) == "record" { drop(busy); return record::trial(&args[1..]); }
    if args.first().is_some_and(|a| a == "coverage") { std::process::exit(coverage::run()); }
    if args.first().is_some_and(|a| a == "same-interface") { std::process::exit(same_interface()); }
    drop(busy);
    std::process::exit(cli::run(&args.iter().map(|a| a.to_string_lossy().into_owned()).collect::<Vec<_>>()));
}

/// Lines `<folder with .rs files>\t<file in it>\t<new text>` on stdin: what the tool would say about each edit.
fn same_interface() -> i32 {
    use std::collections::{BTreeMap, BTreeSet};
    let read = |p: &str| std::fs::read_to_string(p).unwrap_or_default();
    let mut known: (String, BTreeSet<String>, BTreeMap<String, interface::Facts>) = Default::default();
    for l in std::io::stdin().lines().map_while(Result::ok) {
        let [dir, file, new] = l.split('\t').collect::<Vec<_>>()[..] else { continue };
        if known.0 != dir {
            let mut list = Vec::new();
            rust_files(std::path::Path::new(dir), &mut list);
            let names: BTreeSet<String> = list.iter().flat_map(|f| interface::macro_names(&read(f), &world::World::default())).collect();
            known = (dir.to_owned(), names.clone(), list.into_iter().map(|f| { let t = read(&f); (f, interface::of(&t, &names, true)) }).collect());
        }
        let mut after = known.2.clone();
        after.insert(file.to_owned(), interface::of(&read(new), &known.1, true));
        let (a, b) = { let t = |p: &str| p.starts_with("crate::") && interface::defines_type(known.2.values(), p.rsplit("::").next().unwrap_or_default()); (interface::Shown::of(&known.2, &t), interface::Shown::of(&after, &t)) };
        let c = a.compare(&b, false);
        println!("{}", if c.hard.is_some() { "changed" } else if !c.bodies.is_empty() { "body" } else if c.moved.is_empty() { "same" } else { "moved" });
    }
    0
}

fn rust_files(dir: &std::path::Path, out: &mut Vec<String>) {
    for e in std::fs::read_dir(dir).into_iter().flatten().filter_map(Result::ok).map(|e| e.path()) {
        if e.is_dir() { rust_files(&e, out); } else if e.extension().is_some_and(|x| x == "rs") { out.push(e.to_string_lossy().into_owned()); }
    }
}
