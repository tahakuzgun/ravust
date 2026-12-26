//! The commands a person types: `setup`, `remove`, `status`, `why`, `limit`, `clean`.

use crate::cold::store::{self, What};
use crate::name::{NAME, PREFIX};
use std::fs;
use std::path::{Path, PathBuf};
use toml_edit::DocumentMut;

use crate::config::{self, BEFORE, read, wrapper};
use crate::next::{NEXT, program};
fn help() -> String {
    format!("\
{NAME} - cargo recompiles only what a change can reach and links the rest again

    {NAME} setup            switch it on for everything you build with cargo
    {NAME} setup --here     switch it on for the project in this folder only
    {NAME} setup --alone    do not hand anything on to sccache or another wrapper that was there before
    {NAME} setup --undo     switch it off again (also: {NAME} remove); in a project's folder, also delete what it
                            kept there
    {NAME} setup --undo --here
    {NAME} uninstall        switch it off everywhere and delete all it has written; afterwards `cargo uninstall {NAME}`
    {NAME} status           what is kept, and how much space it takes
    {NAME} why              what happened to every crate in the last build, and the reason
    {NAME} doctor           what other settings would save on the first build of this project, measured

    {NAME} limit            how much the store of all projects may take
    {NAME} limit 10GB       set it; what was not used for the longest time goes first, after every build
    {NAME} clean            delete down to the limit now
    {NAME} clean --older 30d   everything that was not used for so long (h, d, w)
    {NAME} clean --all      everything that is kept for other projects and first builds
    {NAME} clean ... --dry-run  only say what would go

`status`, `why`, `limit` and `clean` print one JSON object with --json. No command asks a question.
Exit code: 0 done, 1 it did not work, 2 the command line is wrong.

Afterwards use `cargo build`, `cargo run`, `cargo test` and `cargo check` as always.
{PREFIX}OFF=1 in the environment leaves everything to rustc for one build.")
}

pub fn run(args: &[String]) -> i32 {
    let r = match args.first().map(String::as_str) {
        Some("setup" | "remove") if args[0] == "remove" || args.iter().any(|a| a == "--undo") => match only(args, &["--here", "--undo"]) { Ok(()) => remove(here(args)), Err(e) => return wrong(&e) },
        Some("setup") => match only(args, &["--here", "--alone"]) { Ok(()) => setup(here(args), args.iter().any(|a| a == "--alone")), Err(e) => return wrong(&e) },
        Some("uninstall") => match only(args, &[]) { Ok(()) => uninstall(), Err(e) => return wrong(&e) },
        Some("status") => match only(args, &["--json"]) { Ok(()) => status(json(args)), Err(e) => return wrong(&e) },
        Some("why") => match only(args, &["--json"]) { Ok(()) => why(json(args)), Err(e) => return wrong(&e) },
        Some("clean") => match what(args) { Ok(what) => clean(what, args.iter().any(|a| a == "--dry-run"), json(args)), Err(e) => return wrong(&e) },
        Some("limit") => match new_limit(args) { Ok(new) => limit(new, json(args)), Err(e) => return wrong(&e) },
        Some("doctor") => crate::cold::doctor(&args[1..]),
        Some("--version" | "-V") => { println!("{NAME} {}", env!("CARGO_PKG_VERSION")); Ok(()) }
        Some("help" | "--help" | "-h") | None => { println!("{}", help()); Ok(()) }
        Some(x) => return wrong(&format!("unknown command {x}\n\n{}", help())),
    };
    match r { Ok(()) => 0, Err(e) => { eprintln!("{NAME}: {e}"); 1 } }
}

fn wrong(why: &str) -> i32 { eprintln!("{NAME}: {why}"); 2 }

fn json(args: &[String]) -> bool { args.iter().any(|a| a == "--json") }

/// Nothing but these after the command: a misspelt word must not delete more than was meant.
fn only(args: &[String], known: &[&str]) -> Result<(), String> { args.iter().skip(1).find(|a| !known.contains(&a.as_str())).map_or(Ok(()), |a| Err(format!("{} does not know {a}", args[0]))) }

/// `10GB`, `1.5 gb`, `500MB`; a number alone counts gigabytes.
fn bytes(text: &str) -> Option<u64> {
    let t = text.trim().to_ascii_lowercase();
    let (n, unit) = t.split_at(t.find(|c: char| !c.is_ascii_digit() && c != '.').unwrap_or(t.len()));
    let shift = match unit.trim() { "" | "g" | "gb" | "gib" => 30, "m" | "mb" | "mib" => 20, "t" | "tb" | "tib" => 40, _ => return None };
    let n = n.parse::<f64>().ok().filter(|n| n.is_finite() && *n >= 0.0)?;
    Some((n * (1u64 << shift) as f64) as u64)
}

/// `30d`, `12h`, `2w`.
fn age(text: &str) -> Option<std::time::Duration> {
    let unit = text.chars().last()?;
    let hours = match unit { 'h' => 1, 'd' => 24, 'w' => 24 * 7, _ => return None };
    Some(std::time::Duration::from_secs(text[..text.len() - 1].parse::<u64>().ok()?.checked_mul(hours * 3600)?))
}

fn what(args: &[String]) -> Result<What, String> {
    let mut rest: Vec<String> = args.to_vec();
    let mut older = None;
    if let Some(i) = rest.iter().position(|a| a == "--older") {
        let text = rest.get(i + 1).ok_or("--older needs an age such as 30d")?;
        older = Some(age(text).ok_or_else(|| format!("{text} is no age; write 12h, 30d or 2w"))?);
        rest.drain(i..i + 2);
    }
    only(&rest, &["--all", "--dry-run", "--json"])?;
    let all = rest.iter().any(|a| a == "--all");
    match older { Some(_) if all => Err("--all and --older exclude each other".into()), Some(a) => Ok(What::Older(a)), None if all => Ok(What::All), None => Ok(What::Limit(store::budget())) }
}

fn root() -> Result<PathBuf, String> { store::root().ok_or_else(|| "this user has no folder for the store".into()) }

fn count(n: usize, what: &str) -> String { format!("{n} {what}{}", if n == 1 { "" } else { "s" }) }

fn mb(bytes: u64) -> String { if bytes >= 10 << 30 { format!("{:.1} GB", bytes as f64 / f64::from(1 << 30)) } else { format!("{} MB", bytes >> 20) } }

fn clean(what: What, only_say: bool, json: bool) -> Result<(), String> {
    let done = store::clean(&root()?, &what, only_say);
    if json { println!("{}", serde_json::json!({ "dry_run": only_say, "result": done })); return Ok(()); }
    println!("{} {}, {}; {} stay, {}", if only_say { "would delete" } else { "deleted" }, count(done.deleted, "result"), mb(done.deleted_bytes_on_disk), done.left, mb(done.left_bytes_on_disk));
    if done.in_use > 0 { println!("{} of them would have to go but are in use: files of build scripts stay for 60 days (over the limit: as long as their target folder is there), because a program can read them when it runs, and `clean --all` leaves them while a build is running", done.in_use); }
    if matches!(what, What::All) && done.deleted > 0 { println!("folders that were built keep working, except programs that read the files of a build script when they run: `cargo clean` and build those again"); }
    Ok(())
}

fn new_limit(args: &[String]) -> Result<Option<u64>, String> {
    let words: Vec<&String> = args.iter().skip(1).filter(|a| *a != "--json").collect();
    if words.is_empty() { return Ok(None); }
    let text = words.iter().map(|w| w.as_str()).collect::<String>();
    bytes(&text).map(Some).ok_or_else(|| format!("{text} is no size; write 10GB or 500MB"))
}

fn limit(new: Option<u64>, json: bool) -> Result<(), String> {
    let root = root()?;
    if let Some(n) = new { store::set_limit(&root, n).map_err(|e| format!("{}: {e}", root.display()))?; }
    let (bytes, from) = store::limit(&root);
    if json { println!("{}", serde_json::json!({ "limit_bytes": bytes, "limit_from": from })); return Ok(()); }
    println!("the store may take {} ({})", mb(bytes), match from { "environment" => concat!(var!("COLD_GB"), " in the environment, which wins over the setting"), "setting" => "your setting", _ => "nothing was set" });
    Ok(())
}

/// The folder of the workspace, and its target folder as cargo sees them.
pub(crate) fn project() -> Result<(PathBuf, PathBuf), String> {
    let out = std::process::Command::new("cargo").args(["metadata", "--no-deps", "--offline", "--format-version", "1"]).output().map_err(|e| format!("cannot start cargo: {e}"))?;
    if !out.status.success() { return Err(String::from_utf8_lossy(&out.stderr).trim().to_owned()); }
    let v: serde_json::Value = serde_json::from_slice(&out.stdout).map_err(|e| e.to_string())?;
    let dir = |k: &str| v.get(k).and_then(|x| x.as_str()).map(PathBuf::from).ok_or_else(|| format!("cargo metadata has no {k}"));
    let target = dir("build_directory").or_else(|_| dir("target_directory"))?;
    Ok((dir("workspace_root")?, target))
}

pub(crate) fn is_me(w: &str) -> bool { Path::new(w).file_stem().is_some_and(|s| s == NAME) }

/// A wrapper that a folder above or the user's own cargo configuration sets.
fn wrapper_above(root: &Path) -> Option<String> {
    let home = std::env::var_os("CARGO_HOME").map(PathBuf::from).or_else(|| std::env::home_dir().map(|h| h.join(".cargo")));
    root.ancestors().skip(1).map(|d| d.join(".cargo")).chain(home).flat_map(|d| [d.join("config.toml"), d.join("config")])
        .filter_map(|f| wrapper(&read(&f).ok()?)).find(|w| !w.is_empty())
}

fn config(root: &Path) -> PathBuf {
    let old = root.join(".cargo").join("config");
    if old.is_file() { old } else { root.join(".cargo").join("config.toml") }
}

fn here(args: &[String]) -> bool { args.iter().any(|a| a == "--here") }

/// The file to change, and a wrapper that another file sets for it.
fn place(here: bool) -> Result<(PathBuf, Option<String>), String> {
    if here { let (root, _) = project()?; return Ok((config(&root), wrapper_above(&root))); }
    let home = std::env::var_os("CARGO_HOME").map(PathBuf::from).or_else(|| std::env::home_dir().map(|h| h.join(".cargo"))).ok_or("cargo has no folder of its own here")?;
    let old = home.join("config");
    Ok((if old.is_file() { old } else { home.join("config.toml") }, None))
}

/// What this file had before `setup`: what to put back.
pub(crate) fn before(d: &DocumentMut, above: Option<&String>) -> Option<String> {
    let env = |k: &str| d.get("env")?.get(k)?.as_str().map(str::to_owned);
    match wrapper(d).filter(|w| !w.is_empty()) {
        Some(w) if is_me(&w) => match env(BEFORE) { Some(b) => Some(b).filter(|b| !b.is_empty()), None => env(NEXT).filter(|n| above != Some(n)) },
        w => w,
    }
}

/// A variable that cargo prefers to every file, with its value. Set and empty means no wrapper at all.
fn variable() -> Option<(&'static str, String)> {
    ["RUSTC_WRAPPER", "CARGO_BUILD_RUSTC_WRAPPER"].into_iter().find_map(|k| Some((k, std::env::var(k).ok()?)))
}

/// Why cargo does not call this tool although a file says so, and what to type.
fn overruled() -> Option<String> {
    let (name, value) = variable().filter(|(_, v)| !is_me(v))?;
    let is = if value.is_empty() { "is set to nothing, which means no wrapper".to_owned() } else { format!("is set to {value}") };
    Some(format!("{name} {is} in this environment, and cargo prefers that to every file\n    this window, PowerShell:  Remove-Item Env:{name}\n    this window, cmd:         set {name}=\n    for good, PowerShell:     [Environment]::SetEnvironmentVariable('{name}', $null, 'User')   and open a new window"))
}

fn setup(here: bool, alone: bool) -> Result<(), String> {
    if !cfg!(windows) { return Err("only Windows is supported so far".into()); }
    let (file, above) = place(here)?;
    let d = read(&file)?;
    let mine = before(&d, above.as_ref());
    let kept = d.get("env").and_then(|e| e.get(NEXT)).and_then(|n| n.as_str()).map(str::to_owned);
    let variable = variable().map(|v| v.1).filter(|w| !w.is_empty() && !is_me(w));
    let next = variable.or(kept).or_else(|| mine.clone()).or(above.clone()).filter(|w| !is_me(w) && !alone);
    let me = std::env::current_exe().map_err(|e| e.to_string())?;
    // By name when cargo finds this very program that way, so that the file fits other machines too.
    let on_path = std::env::var_os("PATH").is_some_and(|p| std::env::split_paths(&p).map(|d| d.join(format!("{NAME}{}", std::env::consts::EXE_SUFFIX))).find(|f| f.is_file()).is_some_and(|f| fs::canonicalize(f).ok() == fs::canonicalize(&me).ok()));
    let name = if on_path { NAME.to_owned() } else { me.to_string_lossy().into_owned() };
    // Undo finds the way back by itself when the next one is what this file or the one above had.
    let plain = if next.is_some() && (next == mine || mine.is_none() && next == above) { None } else { Some(mine.unwrap_or_default()) }.filter(|b| next.is_some() || !b.is_empty());
    config::on(&file, &config::Words { me: &name, next: next.as_deref(), before: plain.as_deref() }, wrapper(&d).is_some_and(|w| is_me(&w)), above.as_ref())?;
    // So that `uninstall` finds it.
    if here { let _ = root().and_then(|r| store::note_setup(&r, &file).map_err(|e| e.to_string())); }
    if let Some(why) = overruled() { return Err(format!("written to {}, but NOT in use: {why}", file.display())); }
    println!("on: {}", file.display());
    if let Some(n) = next { println!("{n} stays: what {NAME} does not keep itself goes on to it{}", if program(Path::new(&n)).is_some() { "" } else { " (it is not there now, so rustc is called)" }); }
    if let Some(w) = workspace_wrapper() { println!("{w}"); }
    println!("the next build of each crate is an ordinary one and is kept; from then on only what changed is compiled");
    Ok(())
}

/// clippy and others stand between cargo and rustc for the crates of the project.
fn workspace_wrapper() -> Option<String> {
    let k = ["RUSTC_WORKSPACE_WRAPPER", "CARGO_BUILD_RUSTC_WORKSPACE_WRAPPER"].into_iter().find(|k| std::env::var_os(k).is_some_and(|v| !v.is_empty()))?;
    Some(format!("{k} is set in this environment: the project's own crates go to that program, only packages come from the store"))
}

/// Everything this tool has written on this computer, except its own program.
fn uninstall() -> Result<(), String> {
    let store = root()?;
    for file in store::setups(&store).into_iter().filter(|f| f.is_file()) {
        // `<project>/.cargo/config.toml`
        let above = file.parent().and_then(Path::parent).and_then(wrapper_above);
        off(&file, above)?;
    }
    off(&place(false)?.0, None)?;
    let folders = crate::cold::users::all(&store);
    for f in folders.keys() {
        crate::cold::users::leave(f).map_err(|e| format!("{}: {e}; is a build running? Then type it again afterwards", f.display()))?;
        println!("cleaned {}", f.display());
    }
    if store.is_dir() {
        store::delete_all(&store).map_err(|e| format!("{}: {e}; is a build running? Then type it again afterwards", store.display()))?;
        println!("deleted {}", store.display());
    }
    store::delete_temporary(&store);
    println!("only the program itself is left: `cargo uninstall {NAME}`, or delete {}", std::env::current_exe().map_or_else(|_| NAME.to_owned(), |p| p.display().to_string()));
    Ok(())
}

fn remove(here: bool) -> Result<(), String> {
    let (file, above) = place(here)?;
    let mut was = off(&file, above)?;
    // Whoever types `remove` in a project wants it off there, also when `setup --here` had switched it on.
    if !here && let Ok((own, above)) = place(true) && own != file { was |= off(&own, above)?; }
    if !was { println!("it was not on in {}", file.display()); }
    // Outside of a project there is nothing more to do.
    let Ok((_, target)) = project() else { return Ok(()) };
    let mut all = Vec::new();
    kept(&target, 0, &mut all);
    // The work after a build writes there. It ends first, and as long as this lives none begins.
    let _quiet = if all.is_empty() { None } else { root().ok().and_then(|r| crate::cold::pack::stop(&r)) };
    for k in all { delete(&k).map_err(|e| format!("{}: {e}", k.display()))?; println!("deleted {}", k.display()); }
    Ok(())
}

/// A folder with all in it. Somebody can look at a file there just now, so it is tried for some seconds.
fn delete(folder: &Path) -> std::io::Result<()> {
    let mut last = Ok(());
    for i in 0..30 {
        if i > 0 { std::thread::sleep(std::time::Duration::from_millis(100)); }
        last = fs::remove_dir_all(folder);
        if last.is_ok() || !folder.exists() { return Ok(()); }
    }
    last
}

/// Puts back what a file of cargo's had before `setup`. False: it was not on there.
fn off(file: &Path, above: Option<String>) -> Result<bool, String> {
    let was = config::off(file, above.as_ref())?;
    if was { println!("off: {}", file.display()); }
    Ok(was)
}

/// Every `.ravust` folder below the target folder.
fn kept(dir: &Path, depth: u32, out: &mut Vec<PathBuf>) {
    for e in fs::read_dir(dir).into_iter().flatten().filter_map(Result::ok).filter(|e| e.file_type().is_ok_and(|t| t.is_dir())) {
        if e.file_name() == crate::name::FOLDER { out.push(e.path()); }
        else if depth < 2 && !matches!(e.file_name().to_str(), Some("deps" | "build" | "incremental" | "examples")) { kept(&e.path(), depth + 1, out); }
    }
}

fn status(json: bool) -> Result<(), String> {
    let mut folders = Vec::new();
    // Outside of a project there is still the store.
    let here = project().and_then(|(root, target)| {
        let named = wrapper(&read(&config(&root))?).filter(|w| !w.is_empty()).or_else(|| wrapper_above(&root));
        // `RUSTC_WRAPPER=ravust` needs no file.
        let on = variable().map_or_else(|| named.as_deref().is_some_and(is_me), |v| is_me(&v.1));
        let why_not = if on { None } else if named.as_deref().is_some_and(is_me) { overruled() } else { variable().map(|v| v.1).or(named).filter(|w| !w.is_empty()).map(|w| format!("cargo calls {w}; `{NAME} setup{}` goes in front of it and hands on to it", if wrapper_above(&root).as_ref() == Some(&w) { "" } else { " --here" })) };
        let mut all = Vec::new();
        kept(&target, 0, &mut all);
        for k in all {
            let (mut crates, mut own, mut shared) = (0usize, 0u64, 0u64);
            for unit in fs::read_dir(&k).into_iter().flatten().filter_map(Result::ok).map(|e| e.path()).filter(|p| p.is_dir() && !p.ends_with(crate::versions::FOLDER)) {
                crates += usize::from(unit.join("state.json").is_file());
                for f in fs::read_dir(&unit).into_iter().flatten().filter_map(Result::ok) {
                    let (p, size) = (f.path(), f.metadata().map(|m| m.len()).unwrap_or(0));
                    if p.is_dir() { own += fs::read_dir(&p).into_iter().flatten().filter_map(Result::ok).filter_map(|f| f.metadata().ok()).map(|m| m.len()).sum::<u64>(); }
                    else if p.extension().is_some_and(|e| e == "rlib" || e == "rmeta" || e == "exe" || e == "dll") && p.file_stem().is_none_or(|s| s != "first") { shared += size; }
                    else { own += size; }
                }
            }
            let earlier = crate::versions::size(&k);
            let less = k.parent().map_or(0, crate::cold::thin::saved);
            folders.push((k, crates, own, shared, earlier, less));
        }
        Ok((root, on, why_not))
    });
    let store = root()?;
    let all: Vec<_> = store::sized(&store).into_iter().filter(|e| store::is_sealed(&e.2)).collect();
    let (bytes, disk) = all.iter().fold((0, 0), |(a, b), e| (a + e.1.bytes, b + e.1.disk));
    let (limit, from) = store::limit(&store);
    // What each folder uses, and how much of it no other one does.
    let sizes: std::collections::BTreeMap<String, u64> = all.iter().filter_map(|e| Some((e.2.file_name()?.to_str()?.to_owned(), e.1.disk))).collect();
    let users = crate::cold::users::all(&store);
    let usage: Vec<(&PathBuf, usize, u64, u64)> = users.iter().map(|(folder, uses)| {
        let there: Vec<(&String, u64)> = uses.iter().filter_map(|id| Some((id, *sizes.get(id)?))).collect();
        let alone = there.iter().filter(|(id, _)| !users.iter().any(|(f, u)| f != folder && u.contains(*id))).map(|x| x.1).sum();
        (folder, there.len(), there.iter().map(|x| x.1).sum(), alone)
    }).collect();
    let nobody: u64 = sizes.iter().filter(|(id, _)| !users.values().any(|u| u.contains(*id))).map(|x| x.1).sum();
    let full = store::is_full(&store);
    if json {
        let project = here.as_ref().ok().map(|(root, on, why_not)| serde_json::json!({ "root": root, "on": on, "why_not": why_not, "note": workspace_wrapper(), "folders": folders.iter().map(|(path, crates, own, shared, earlier, less)| serde_json::json!({ "path": path, "crates": crates, "own_bytes": own, "shared_bytes": shared, "earlier_states": earlier.0, "earlier_states_bytes_on_disk": earlier.1, "saved_bytes_on_disk": less })).collect::<Vec<_>>() }));
        println!("{}", serde_json::json!({ "project": project, "store": { "path": store, "results": all.len(), "bytes": bytes, "bytes_on_disk": disk, "limit_bytes": limit, "limit_from": from, "drive_is_full": full, "bytes_on_disk_without_a_folder": nobody,
            "folders": usage.iter().map(|(path, results, disk, alone)| serde_json::json!({ "path": path, "results": results, "bytes_on_disk": disk, "bytes_on_disk_only_here": alone })).collect::<Vec<_>>() } }));
        return Ok(());
    }
    match here { Ok((root, on, why_not)) => println!("{} for {}{}", if on { "on" } else { "off" }, root.display(), why_not.map(|w| format!(": {w}")).unwrap_or_default()), Err(_) => println!("this folder belongs to no cargo project") }
    if let Some(w) = workspace_wrapper() { println!("{w}"); }
    for (k, crates, own, shared, earlier, less) in folders {
        println!("{}: {}, {} MB of its own, {} MB shared with cargo's files", k.display(), count(crates, "crate"), own >> 20, shared >> 20);
        if earlier.0 > 0 { println!("    {} for going back to a branch, {} on disk", count(earlier.0, "earlier state"), mb(earlier.1)); }
        if less >= 1 << 20 { println!("    {} less on the disk, because what the compiler made here is kept compressed", mb(less)); }
    }
    println!("store {}: {}, {} on disk, {} before compression, limit {}", store.display(), count(all.len(), "result"), mb(disk), mb(bytes), mb(limit));
    for (folder, results, disk, alone) in usage { println!("    {}: uses {results}, {} on disk, {} of it alone", folder.display(), mb(disk), mb(alone)); }
    if nobody >= 1 << 20 { println!("    {} for the next checkout; no folder uses them now, and after a month without use they go", mb(nobody)); }
    if full { println!("the drive of the store is nearly full, so nothing new is kept"); }
    Ok(())
}

fn why(json: bool) -> Result<(), String> {
    let (_, target) = project()?;
    let mut all = Vec::new();
    kept(&target, 0, &mut all);
    let newest = all.into_iter().map(|k| k.join("log")).filter_map(|f| Some((fs::metadata(&f).ok()?.modified().ok()?, f))).max().ok_or_else(|| format!("nothing was built with {NAME} yet"))?;
    let text = fs::read_to_string(&newest.1).map_err(|e| e.to_string())?;
    let lines: Vec<Vec<&str>> = text.lines().map(|l| l.split('\t').collect()).collect();
    // Lines of one build carry the id of the same cargo process.
    let id = lines.last().and_then(|l| l.first()).copied().unwrap_or_default();
    let last = lines.iter().filter(|l| l.first() == Some(&id));
    if json {
        let field = |l: &[&str], i: usize| l.get(i).copied().unwrap_or_default().to_owned();
        println!("{}", serde_json::json!({ "crates": last.map(|l| serde_json::json!({ "name": field(l, 1), "kind": field(l, 2), "what": field(l, 3) })).collect::<Vec<_>>() }));
        return Ok(());
    }
    // Hundreds of packages say the same.
    let (packages, own): (Vec<_>, Vec<_>) = last.partition(|l| l.get(2) == Some(&"Package"));
    for l in own { println!("{}", l[1..].join("  ")); }
    let (taken, made): (Vec<_>, Vec<_>) = packages.into_iter().partition(|l| l.get(3).is_some_and(|w| w.starts_with("taken")));
    if !taken.is_empty() { println!("{} taken from the store", count(taken.len(), "package")); }
    for l in made { println!("{}", l[1..].join("  ")); }
    Ok(())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn sizes_and_ages() {
        assert_eq!([bytes("10GB"), bytes("10"), bytes("1.5 gb"), bytes("500MB"), bytes("2T")], [Some(10 << 30), Some(10 << 30), Some(3 << 29), Some(500 << 20), Some(2 << 40)]);
        assert_eq!([bytes(""), bytes("GB"), bytes("-1"), bytes("10 apples"), bytes("1..2")], [None; 5]);
        assert_eq!([age("30d"), age("12h"), age("2w")].map(|a| a.unwrap().as_secs() / 3600), [720, 12, 336]);
        assert_eq!([age("30"), age("d"), age("-1d"), age("1y"), age("")], [None; 5]);
    }

    #[test]
    fn a_misspelt_word_deletes_nothing() {
        let what = |a: &[&str]| super::what(&a.iter().map(|a| (*a).to_owned()).collect::<Vec<_>>());
        assert!(matches!(what(&["clean", "--all", "--dry-run"]), Ok(What::All)));
        assert!(matches!(what(&["clean", "--older", "30d"]), Ok(What::Older(_))));
        for bad in [&["clean", "--al"][..], &["clean", "--older"], &["clean", "--older", "soon"], &["clean", "--all", "--older", "3d"], &["clean", "everything"]] { assert!(what(bad).is_err(), "{bad:?}"); }
    }
}
