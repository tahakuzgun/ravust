//! `ravust doctor`: what other settings would save when this project is built for the first time.
//!
//! It asks no opinions but compiles. The most expensive dependencies of the last build are compiled again with the other
//! setting, each right after the same crate with the present one, and the difference is counted up to all of them.

use crate::name::NAME;
use super::store::{self, How};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Instant;

/// Crates that are compiled for a trial.
const SAMPLE: usize = 4;

struct Change { name: &'static str, why: &'static str, key: &'static str, value: &'static str }

const CHANGES: [Change; 2] = [
    Change { name: "lines", why: "debug information of dependencies only for line numbers", key: "line-tables-only", value: "line-tables-only" },
    Change { name: "none", why: "no debug information for dependencies (a debugger cannot look into them)", key: "0", value: "none" },
];

pub fn doctor(args: &[String]) -> Result<(), String> {
    let (root, target) = crate::cli::project()?;
    if let [flag, name] = args && flag == "--apply" { return apply(&root, name); }
    if !args.is_empty() { return Err(format!("usage: {NAME} doctor [--apply lines|none]")); }
    println!("building once, so that only what this project uses now is looked at");
    let units = units(&target.join("debug"), &used(&root)?);
    if units.is_empty() { return Err(format!("no build to look at: run `{NAME} setup` and `cargo build` first")); }
    let total: u64 = units.iter().map(|u| u.ms).sum();
    println!("{} crates of others went into the last debug build; compiling them takes {:.0} s of compiler time", units.len(), total as f64 / 1000.0);
    settings(&units, total);
    twice(&units);
    Ok(())
}

/// Where everything lies that the program consists of (`users::place`). Cargo names them all, also those it does not compile again.
fn used(root: &Path) -> Result<BTreeSet<PathBuf>, String> {
    let out = Command::new("cargo").args(["build", "--message-format=json"]).current_dir(root).stderr(Stdio::inherit()).output().map_err(|e| format!("cannot start cargo: {e}"))?;
    if !out.status.success() { return Err("the project does not build".into()); }
    let file = |l: &str| -> Option<PathBuf> { serde_json::from_str::<serde_json::Value>(l).ok()?.get("filenames")?.get(0)?.as_str().map(PathBuf::from) };
    Ok(String::from_utf8_lossy(&out.stdout).lines().filter_map(file).filter_map(|f| super::users::place_of(&f)).collect())
}

/// Dependencies in this profile's folder with the way they were made.
fn units(profile: &Path, used: &BTreeSet<PathBuf>) -> Vec<How> {
    let Some(root) = store::root() else { return Vec::new() };
    let text = fs::read_to_string(profile.join(concat!(name!(), "-units"))).unwrap_or_default();
    // The last line of a crate counts.
    let last: BTreeMap<&str, &str> = text.lines().filter_map(|l| l.rsplit_once(' ')).filter(|(out, _)| used.contains(Path::new(out))).collect();
    last.values().filter_map(|e| store::how(&store::entry(&root, e))).filter(|h| h.kind != "check").collect()
}

fn debug(h: &How) -> bool { h.args.iter().any(|a| a.strip_prefix("debuginfo=").or_else(|| a.strip_prefix("-Cdebuginfo=")).is_some_and(|v| !matches!(v, "0" | "none"))) }

fn settings(units: &[How], total: u64) {
    let mut with: Vec<&How> = units.iter().filter(|u| debug(u) && u.kind != "bin").collect();
    with.sort_by_key(|u| std::cmp::Reverse(u.ms));
    let all: u64 = with.iter().map(|u| u.ms).sum();
    if with.is_empty() { println!("debug information: already off for dependencies"); return; }
    let sample = &with[..with.len().min(SAMPLE)];
    println!("compiling {} again: {}", sample.len(), sample.iter().map(|u| u.name.as_str()).collect::<Vec<_>>().join(", "));
    // Once each way without counting, so that all files are in memory.
    let now: Option<f64> = sample.iter().map(|u| { compile(u, None); compile(u, None) }).sum();
    for c in &CHANGES {
        let then: Option<f64> = sample.iter().map(|u| compile(u, Some(c.key))).sum();
        let (Some(now), Some(then)) = (now, then) else { println!("{}: could not be measured", c.why); continue };
        let share = 1.0 - then / now;
        println!("{:>4.0} s ({:.0} %) less: {}\n       {NAME} doctor --apply {}", share * all as f64 / 1000.0, share * all as f64 / total as f64 * 100.0, c.why, c.name);
    }
}

/// Seconds rustc takes for this crate, with other debug information.
fn compile(u: &How, debug: Option<&str>) -> Option<f64> {
    // The quicker of two: another program on the machine can only slow it down.
    Some(compile_once(u, debug)?.min(compile_once(u, debug)?))
}

fn compile_once(u: &How, debug: Option<&str>) -> Option<f64> {
    let out = std::env::temp_dir().join(format!("{NAME}-doctor-{}", std::process::id()));
    fs::create_dir_all(&out).ok()?;
    let args = u.args.iter().map(|a| match (debug, a.starts_with("debuginfo="), a.starts_with("-Cdebuginfo=")) { (Some(d), true, _) => format!("debuginfo={d}"), (Some(d), _, true) => format!("-Cdebuginfo={d}"), _ => a.clone() });
    let start = Instant::now();
    let done = Command::new(&u.rustc).args(args).arg("--out-dir").arg(&out).current_dir(&u.cwd).envs(u.env.iter().cloned()).output().ok()?;
    let took = start.elapsed().as_secs_f64();
    if !done.status.success() { super::log(&format!("doctor {}: {}", u.name, String::from_utf8_lossy(&done.stderr))); }
    let _ = fs::remove_dir_all(&out);
    done.status.success().then_some(took)
}

/// The same crate more than once: in several versions, or for the program and for macros with other settings.
fn twice(units: &[How]) {
    let version = |u: &How| u.env.iter().find(|(k, _)| k == "CARGO_PKG_VERSION").map(|(_, v)| v.clone()).unwrap_or_default();
    let mut by: BTreeMap<&str, Vec<(&How, String)>> = BTreeMap::new();
    for u in units.iter().filter(|u| u.kind == "lib" || u.kind == "rlib") { by.entry(&u.name).or_default().push((u, version(u))); }
    let (mut versions, mut settings) = (Vec::new(), Vec::new());
    for (name, mut list) in by.into_iter().filter(|(_, l)| l.len() > 1) {
        list.sort_by_key(|(u, _)| std::cmp::Reverse(u.ms));
        let different: BTreeSet<&String> = list.iter().map(|(_, v)| v).collect();
        let more: u64 = list[1..].iter().map(|(u, _)| u.ms).sum();
        if different.len() > 1 { versions.push((more, format!("{name} {}", different.into_iter().cloned().collect::<Vec<_>>().join(" ")))); } else { settings.push((more, name.to_owned())); }
    }
    for (mut list, what) in [(versions, "in more than one version (`cargo tree -d` shows who asks for them)"), (settings, "twice in the same version, for the program and for macros or build scripts")] {
        if list.is_empty() { continue; }
        list.sort_by_key(|(ms, _)| std::cmp::Reverse(*ms));
        println!("{:>4.0} s: {} crates are compiled {what}: {}", list.iter().map(|(ms, _)| ms).sum::<u64>() as f64 / 1000.0, list.len(), list.iter().take(6).map(|(_, n)| n.as_str()).collect::<Vec<_>>().join(", "));
    }
}

/// Writes one setting into the workspace's `Cargo.toml`.
fn apply(root: &Path, name: &str) -> Result<(), String> {
    let c = CHANGES.iter().find(|c| c.name == name).ok_or("known changes: lines, none")?;
    let file: PathBuf = root.join("Cargo.toml");
    let mut d = crate::config::read(&file)?;
    let mut at = d.as_table_mut();
    for key in ["profile", "dev", "package", "*"] {
        let item = at.entry(key).or_insert_with(|| { let mut t = toml_edit::Table::new(); t.set_implicit(key != "*"); toml_edit::Item::Table(t) });
        at = item.as_table_mut().ok_or_else(|| format!("{}: `{key}` is not a table", file.display()))?;
    }
    at.insert("debug", toml_edit::value(c.value));
    crate::config::rewrite(&file, &d)?;
    println!("{}: [profile.dev.package.\"*\"] debug = \"{}\"", file.display(), c.value);
    Ok(())
}
