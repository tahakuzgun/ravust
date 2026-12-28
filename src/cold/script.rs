//! The run of a dependency's build script.
//!
//! This program lies where cargo expects the script and starts the real one beside it. The script writes into a folder of the
//! store instead of the project, and the result is copied to where cargo wanted it. So the next project gets the same files,
//! and code that contains the name of the folder is the same in every project.

use crate::name::NAME;
use super::behind::{behind, CALL, SAME_AS};
pub use super::behind::real;
use super::{log, store};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// Folders between an entry and the output folder. A script that climbs up from there to the project's target folder
/// leaves its files here, and that is how one notices.
const DEEP: [&str; 4] = ["a", "b", "c", "out"];

/// The identity of a build script lies beside it.
pub fn id_file(real: &Path) -> PathBuf { real.with_extension("id") }

/// Cargo's name for the file that runs, in the place of a build script. Until version 1.99 or so cargo starts it by a second name without
/// the hash: `build-script-build` for `build_script_build-<hash>`.
fn script_name() -> Option<PathBuf> { std::env::current_exe().ok().filter(|e| e.file_name().is_some_and(|n| { let n = n.to_string_lossy(); n.starts_with("build_script_") || n.starts_with("build-script-") })) }

/// Is this program running for a build script: called by its stand-in, or as a copy in its place?
pub fn is_script() -> bool { called_by().is_some() || script_name().is_some() }

fn called_by() -> Option<PathBuf> { let mut a = std::env::args_os().skip(1); a.next().filter(|a| *a == *CALL)?; a.next().map(PathBuf::from) }

/// What cargo has passed to the script.
fn passed() -> impl Iterator<Item = std::ffi::OsString> { std::env::args_os().skip(if called_by().is_some() { 3 } else { 1 }) }

/// Not part of the key: they change from one build or window to the next and say nothing about the machine.
const IGNORED: [&str; 42] = [
    "OUT_DIR", "NUM_JOBS", "CARGO_MAKEFLAGS", "MAKEFLAGS", "MFLAGS", "CARGO_TARGET_DIR", "CARGO_BUILD_TARGET_DIR", "CARGO_BUILD_BUILD_DIR", "CARGO_BUILD_JOBS", "CARGO_BUILD_RUSTC_WRAPPER", "RUSTC_WRAPPER",
    "RUST_LOG", "RUST_BACKTRACE", "RUST_RECURSION_COUNT", "TEMP", "TMP", "TMPDIR", "PWD", "OLDPWD", "SHLVL", "_", "PROMPT", "SESSIONNAME", "TERM", "TERM_PROGRAM", "TERM_PROGRAM_VERSION", "TERM_SESSION_ID", "COLORTERM",
    "WT_SESSION", "WT_PROFILE_ID", "COLUMNS", "LINES", "LS_COLORS", "SSH_CLIENT", "SSH_CONNECTION", "SSH_TTY", "SSH_AUTH_SOCK", "DISPLAY", "WINDOWID", "HISTFILE", "MSYSTEM", "EXEPATH",
];

/// Settings of cargo's output and of tools like this one. sccache decides with its own where a result is kept, never what it is.
const OF_TOOLS: [&str; 5] = ["SCCACHE_", "CARGO_TERM_", "CARGO_NET_", crate::name::PREFIX, "="];

/// Set by terminals, editors and agents, most with another value for every window. Whole names only: a project has names of its own that begin
/// like these (`MCP_SERVER_PORT`, `CHROME_VERSION`). One that is missing here costs a run of the scripts, one too many could give a wrong program.
const OF_THE_WINDOW: &[&str] = &[
    // Visual Studio Code, WezTerm, Alacritty, kitty, Ghostty, Zellij, tmux and ssh. Those of Windows Terminal and more of ssh are in `IGNORED`.
    "VSCODE_GIT_ASKPASS_NODE", "VSCODE_GIT_ASKPASS_MAIN", "VSCODE_GIT_ASKPASS_EXTRA_ARGS", "VSCODE_GIT_IPC_HANDLE", "VSCODE_INJECTION", "VSCODE_NONCE", "VSCODE_PID", "VSCODE_CWD",
    "VSCODE_IPC_HOOK", "VSCODE_IPC_HOOK_CLI", "VSCODE_NLS_CONFIG", "VSCODE_CODE_CACHE_PATH", "VSCODE_CRASH_REPORTER_PROCESS_TYPE", "VSCODE_ESM_ENTRYPOINT", "VSCODE_HANDLES_UNCAUGHT_ERRORS",
    "VSCODE_L10N_BUNDLE_LOCATION", "ELECTRON_RUN_AS_NODE", "ELECTRON_NO_ATTACH_CONSOLE", "CHROME_DESKTOP", "CHROME_CRASHPAD_PIPE_NAME", "GIT_ASKPASS", "GIT_EDITOR", "SSH_ASKPASS", "SSH_AGENT_PID",
    "WEZTERM_PANE", "WEZTERM_UNIX_SOCKET", "WEZTERM_EXECUTABLE", "WEZTERM_EXECUTABLE_DIR", "WEZTERM_CONFIG_FILE", "WEZTERM_CONFIG_DIR", "ALACRITTY_SOCKET", "ALACRITTY_LOG", "ALACRITTY_WINDOW_ID",
    "KITTY_WINDOW_ID", "KITTY_PID", "KITTY_PUBLIC_KEY", "KITTY_INSTALLATION_DIR", "KITTY_LISTEN_ON", "KITTY_SHELL_INTEGRATION", "GHOSTTY_BIN_DIR", "GHOSTTY_RESOURCES_DIR", "GHOSTTY_SHELL_FEATURES",
    "ZELLIJ", "ZELLIJ_SESSION_NAME", "ZELLIJ_SESSION_ID", "ZELLIJ_PANE_ID", "TMUX", "TMUX_PANE",
    // Coding agents.
    "AI_AGENT", "CLAUDECODE", "CLAUDE_AGENT_SDK_VERSION", "CLAUDE_EFFORT", "CLAUDE_PID", "CLAUDE_CODE_CHILD_SESSION", "CLAUDE_CODE_CHILD_NOTES_DIR", "CLAUDE_CODE_DESKTOP_APP_VERSION",
    "CLAUDE_CODE_ENTRYPOINT", "CLAUDE_CODE_EXECPATH", "CLAUDE_CODE_HOST_SESSION_ID", "CLAUDE_CODE_HOST_SHORT_SCRATCHPAD", "CLAUDE_CODE_HOST_SHORT_TEMP_DIRS", "CLAUDE_CODE_MESSAGING_SOCKET",
    "CLAUDE_CODE_MESSAGING_TOKEN", "CLAUDE_CODE_SESSION_ATTENDED", "CLAUDE_CODE_SESSION_ID", "CODEX_CI", "CODEX_SANDBOX", "CODEX_SANDBOX_NETWORK_DISABLED", "CODEX_SESSION_ID", "CODEX_THREAD_ID",
    "CODEX_TOOL_CALL_ID", "CURSOR_AGENT", "CURSOR_TRACE_ID", "GEMINI_CLI", "OPENCODE", "OPENCODE_CLIENT", "OPENCODE_PID",
    // Files of one step and a password of one job on a build server. The number of a run is not here: a program may show it as its version.
    "GITHUB_ENV", "GITHUB_OUTPUT", "GITHUB_PATH", "GITHUB_STEP_SUMMARY", "RUNNER_TEMP", "CI_JOB_TOKEN",
];

/// Variables that the owner of a project has named in `RAVUST_IGNORE_ENV`: `BUILD_WINDOW,MY_SHELL_*`.
fn is_named_by_the_owner(name: &str) -> bool {
    static NAMES: std::sync::OnceLock<Vec<String>> = std::sync::OnceLock::new();
    let l = NAMES.get_or_init(|| std::env::var(var!("IGNORE_ENV")).unwrap_or_default().split([',', ';']).map(|n| n.trim().to_owned()).filter(|n| !n.is_empty() && n != "*").collect());
    l.iter().any(|n| n.strip_suffix('*').map_or(name.eq_ignore_ascii_case(n), |p| name.get(..p.len()).is_some_and(|s| s.eq_ignore_ascii_case(p))))
}

/// The variables that a build script or an unknown macro may read. `program`: the script. When it holds the name of a variable of the
/// window, it can ask for it, and then that one counts like all others. Without a program the question is about a macro, and nobody looks into it.
pub fn environment(program: Option<&Path>) -> Vec<(String, String)> {
    let mut small: Option<Vec<u8>> = None;
    let mut is_asked = |name: &str| program.is_some_and(|p| {
        let small = small.get_or_insert_with(|| fs::read(p).unwrap_or_default().to_ascii_lowercase());
        memchr::memmem::find(small, name.to_ascii_lowercase().as_bytes()).is_some()
    });
    std::env::vars().filter(|(k, _)| {
        if IGNORED.contains(&k.as_str()) || OF_TOOLS.iter().any(|p| k.starts_with(p)) || is_named_by_the_owner(k) { return false; }
        !OF_THE_WINDOW.contains(&k.as_str()) || is_asked(k)
    }).collect()
}

/// Cargo puts the project's own output folders in front of the search path of a build script.
fn search_path(path: &str, out: &str) -> String {
    let project = Path::new(out).ancestors().nth(4).unwrap_or(Path::new(out)).to_owned();
    std::env::split_paths(path).filter(|p| !p.starts_with(&project)).map(|p| p.to_string_lossy().into_owned()).collect::<Vec<_>>().join("\n")
}

/// What cargo hands on from the scripts of the crates below (`DEP_Z_INCLUDE=<target folder>/...`) names this project. The script
/// gets the names of the kept twins instead, so libgit2 is the same in every project although zlib lies elsewhere in each.
#[derive(Default)]
struct Below {
    /// Variables with another value for the script.
    env: Vec<(String, String)>,
    /// Kept folder, folder of this project.
    folders: Vec<(String, String)>,
}

impl Below {
    /// `None`: something below cannot be shared, so neither can this.
    fn look(out: &str) -> Option<Self> {
        let project = Path::new(out).ancestors().nth(4)?;
        let mut b = Self::default();
        for (k, v) in std::env::vars().filter(|(k, _)| k.starts_with("DEP_")) {
            let mut new = v.clone();
            for p in std::env::split_paths(&v) {
                let Some((real, kept)) = super::unit::twin_folder(&p) else { continue };
                let (real, kept) = (real.to_str()?.to_owned(), kept.to_str()?.to_owned());
                new = new.replace(&real, &kept);
                if !b.folders.iter().any(|(k, _)| *k == kept) { b.folders.push((kept, real)); }
            }
            if new.replace('\\', "/").contains(&project.to_str()?.replace('\\', "/")) { return None; }
            if new != v { b.env.push((k, new)); }
        }
        Some(b)
    }
    fn holds(&self, p: &Path) -> bool { self.folders.iter().any(|(kept, _)| p.starts_with(kept)) }
}

/// Files of a package that are looked at. With more its script runs every time.
const MOST: usize = 20_000;

/// All files of the package, without version control and build output.
pub fn files_of(dir: &Path, out: &mut Vec<PathBuf>) -> Option<()> {
    for e in fs::read_dir(dir).ok()?.filter_map(Result::ok) {
        let p = e.path();
        if p.is_dir() { if e.file_name() != ".git" && !p.join("CACHEDIR.TAG").is_file() { files_of(&p, out)?; } } else if out.len() == MOST { return None; } else { out.push(p); }
    }
    Some(())
}

/// What is in the package. Cargo never writes again what it has unpacked from the registry, so there the name of the folder says all, together
/// with the time when it was unpacked. A folder that somebody has named as one of packages can be edited, and a script may read any file in
/// it without a word.
fn content(cwd: &Path) -> Option<String> {
    if store::is_unpacked(cwd) { return Some(format!("{:?}", fs::metadata(cwd).and_then(|m| m.created()).ok()?)); }
    let mut l = Vec::new();
    files_of(cwd, &mut l)?;
    l.sort();
    let parts: Vec<String> = l.iter().map(|f| format!("{} {}", f.display(), crate::state::hash_file(f).unwrap_or_default())).collect();
    Some(store::hash(&parts.iter().map(String::as_str).collect::<Vec<_>>()))
}

/// Keys of the run, with the environment and without it, and the environment.
fn key(real: &Path, entry: &str, cwd: &str, out: &str, below: &Below) -> Option<(String, String, Vec<String>)> {
    let mut parts = vec![store::FORMAT.to_owned(), entry.to_owned(), cwd.to_owned(), store::tools(), content(Path::new(cwd))?];
    let every = store::hash(&["in any environment"].into_iter().chain(parts.iter().map(String::as_str)).collect::<Vec<_>>());
    let mut env: Vec<String> = environment(Some(real)).into_iter().map(|(k, v)| if k.eq_ignore_ascii_case("PATH") { format!("PATH={}", search_path(&v, out)) } else { format!("{k}={}", below.env.iter().find(|(b, _)| *b == k).map_or(&v, |(_, new)| new)) }).collect();
    env.sort();
    parts.extend(env.iter().cloned());
    Some((store::hash(&parts.iter().map(String::as_str).collect::<Vec<_>>()), every, env))
}

/// Which variables have another value than the last time? A project that sets one to its own folder shares nothing, and nobody would find out
/// why. Only hashes are kept, because a value can be a password.
fn other_variables(memory: &Path, env: &[String]) -> Vec<String> {
    let now: BTreeMap<&str, String> = env.iter().filter_map(|e| e.split_once('=')).map(|(k, v)| (k, store::hash(&[v]))).collect();
    let old = fs::read_to_string(memory).unwrap_or_default();
    let old: BTreeMap<&str, String> = old.lines().filter_map(|l| l.split_once('=')).map(|(k, h)| (k, h.to_owned())).collect();
    if now.len() == old.len() && now.iter().all(|(k, v)| old.get(k) == Some(v)) { return Vec::new(); }
    let _ = crate::state::write_atomic(memory, now.iter().map(|(k, h)| format!("{k}={h}\n")).collect::<String>().as_bytes());
    if old.is_empty() { return Vec::new(); }
    now.keys().chain(old.keys()).filter(|k| now.get(*k) != old.get(*k)).map(|k| (*k).to_owned()).collect::<BTreeSet<_>>().into_iter().collect()
}

/// The same for a crate with a macro that may read any of them: [`super::log`] names them when the crate has to be compiled.
pub fn note_variables(unit: &str, env: &[String]) {
    let Some(root) = store::root().filter(|r| r.is_dir()) else { return };
    let others = other_variables(&root.join("make").join(format!("{}.env", store::hash(&["variables of a crate", unit]))), env);
    if !others.is_empty() && let Ok(mut l) = OTHERS.lock() { *l = others; }
}
static OTHERS: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());

/// What to say about variables with another value, for a person who can do something about it.
pub fn about_variables() -> Option<String> {
    let l = OTHERS.lock().ok()?;
    (!l.is_empty()).then(|| told(&l))
}
fn told(others: &[String]) -> String { format!("another value of {} (if that does not matter: {}={})", others.join(", "), var!("IGNORE_ENV"), others.join(",")) }

pub fn run() -> i32 {
    let Some(me) = called_by().or_else(|| std::env::current_exe().ok()) else { return 101 };
    // Cargo must not take silence for an answer.
    let Some(real) = behind(&me) else { eprintln!("{NAME}: the build script that belongs to {} is gone; run `cargo clean`", me.display()); return 101 };
    if let Err(why) = super::behind::unmark() { eprintln!("{NAME}: {why}"); return 101; }
    kept(&real).unwrap_or_else(|| match Command::new(&real).args(passed()).status() { Ok(s) => s.code().unwrap_or(101), Err(e) => { eprintln!("{NAME}: cannot start {}: {e}", real.display()); 101 } })
}

/// `None`: run the script as if nothing were here.
fn kept(real: &Path) -> Option<i32> {
    if super::is_off() || !crate::system::SCRIPTS { return None; }
    let out = std::env::var("OUT_DIR").ok()?;
    let cwd = std::env::current_dir().ok()?;
    if !store::is_package(&cwd) { return None; }
    let entry = fs::read_to_string(id_file(real)).ok().filter(|id| store::is_id(id))?;
    // Without a store the tool is not here any more, and this copy of it does not begin a new one.
    let root = store::root().filter(|r| r.is_dir())?;
    let name = cwd.file_name()?.to_string_lossy().into_owned();
    // Cargo hands on where the target folder of this project is. Who asks for it can read and write there.
    if TARGETS.iter().any(|t| std::env::var_os(t).is_some()) && fs::read(real).map_or(true, |d| names_a_target(&d)) { log(&format!("{name} script: run, it can ask for the target folder")); return by_content(real, &root, &out); }
    let Some(below) = Below::look(&out) else { log(&format!("{name} script: run, a script below it cannot be shared")); return None; };
    // Before the first look at a file: what is saved from here on may be another content than the one in the key. The clock for the times of
    // files ticks, with a slow timer every 16 ms, so a file that is saved now can have a time a little before.
    let start = std::time::SystemTime::now() - std::time::Duration::from_millis(20);
    let (key, every, env) = key(real, &entry, cwd.to_str()?, &out, &below)?;
    let begun = std::time::Instant::now();
    if root.join("never").join(&key).is_file() { log(&format!("{name} script: run, its result cannot be shared")); return None; }
    let marker = Path::new(&out).with_file_name(SAME_AS);
    let why = match store::find(&root, &key, "", &|k| std::env::var(k).ok(), &|f| f.into()) {
        Ok(made) => {
            let dir = store::entry(&root, &made.entry);
            let from = DEEP.iter().fold(dir.clone(), |d, x| d.join(x));
            if give(&dir, &from, &out, &marker, &below).is_ok() { log(&format!("{name} script: taken in {} ms", begun.elapsed().as_millis())); return Some(0); }
            "the kept files cannot be used".to_owned()
        }
        Err(why) => why,
    };
    let _ = fs::create_dir_all(root.join("make"));
    let others = other_variables(&root.join("make").join(format!("{}.env", store::hash(&[&entry, cwd.to_str()?]))), &env);
    let why = if others.is_empty() { why } else { format!("{why}, {}", told(&others)) };
    if store::is_full(&root) { log(&format!("{name} script: run, the drive of the store is nearly full")); return None; }
    // Its place must have its final name before the script runs, because files will contain that name.
    let new = store::begin(&root).ok()?;
    let id = store::hash(&[&key, new.to_str()?]);
    let dir = store::entry(&root, &id);
    fs::rename(&new, &dir).ok()?;
    let to = DEEP.iter().fold(dir.clone(), |d, x| d.join(x));
    fs::create_dir_all(&to).ok()?;
    // A program that the script starts (cargo) gets a target folder in the entry, and [`shared`] sees what it writes there.
    let targets = TARGETS.iter().filter(|t| std::env::var_os(t).is_some()).map(|t| (t, &dir));
    store::wait_for_test("script", &cwd);
    let done = Command::new(real).args(passed()).env("OUT_DIR", &to).envs(below.env.iter().map(|(k, v)| (k, v))).envs(targets).stdin(Stdio::null()).output().ok()?;
    let (said, err) = (String::from_utf8_lossy(&done.stdout).into_owned(), String::from_utf8_lossy(&done.stderr).into_owned());
    let made = if done.status.success() { shared(&dir, &to, &said, &cwd, &below, start) } else { Err("it failed".to_owned()) };
    match made {
        Ok(mut made) => {
            // Two builds can come here at the same time with the same result.
            let Some(_one) = store::one_at_a_time(&root, &every) else { let _ = fs::remove_dir_all(&dir); return None };
            if let Some(kept) = store::others(&root, &every).into_iter().find(|kept| is_same(&root, kept, &id, &said)) {
                // The script did run, and has made what it made before. So all that was compiled from that is still right.
                let there = store::entry(&root, &kept);
                let from = DEEP.iter().fold(there.clone(), |d, x| d.join(x));
                let _ = fs::remove_dir_all(&dir);
                made.entry.clone_from(&kept);
                if store::keep(&root, &key, made).is_err() || give(&there, &from, &out, &marker, &below).is_err() { return None; }
                store::mark_used(&there);
                let what = format!("run in {} ms, {why}, with the same result as before", begun.elapsed().as_millis());
                log(&format!("{name} script: {what}"));
                tell(&out, &name, &what);
                return Some(0);
            }
            made.entry = id;
            let done = fs::write(dir.join("stdout"), &said).and_then(|()| fs::write(dir.join("stderr"), &err)).and_then(|()| store::seal(&dir)).and_then(|()| give(&dir, &to, &out, &marker, &below));
            if let Err(e) = done {
                // A full drive, for example. No call leads to this folder, and files of a script stay for a long time.
                let _ = fs::remove_dir_all(&dir);
                log(&format!("{name} script: not kept, {e}"));
                return None;
            }
            // The list for any environment holds different results, so each line is told from the others by its entry.
            let line = store::Made { entry: made.entry.clone(), env: [(made.entry.clone(), None)].into(), ..store::Made::default() };
            let kept = store::keep(&root, &key, made).and_then(|()| store::keep(&root, &every, line));
            let what = format!("run in {} ms, {why}{}", begun.elapsed().as_millis(), if kept.is_err() { ", not kept" } else { "" });
            log(&format!("{name} script: {what}"));
            tell(&out, &name, &what);
            Some(0)
        }
        Err(why) => {
            // Once more in the real folder, so that messages and files name the right place.
            let _ = fs::remove_dir_all(&dir);
            // Another run can be shared when nobody saves a file meanwhile.
            if done.status.success() && !why.ends_with(SAVED) { let _ = fs::create_dir_all(root.join("never")).and_then(|()| fs::write(root.join("never").join(&key), &why)); }
            log(&format!("{name} script: cannot be shared, {why}"));
            None
        }
    }
}

/// Lies in an entry that was named after its content ([`by_content`]).
pub const BY_CONTENT: &str = "by-content";

/// Runs the script where cargo wants it, as if nothing were here, and gives its files a twin in the store whose name follows from what is in
/// them. In the next folder where the same comes out the twin is the same, and so is the crate that takes the files in. A file that names
/// its folder is another one in every folder.
fn by_content(real: &Path, root: &Path, out: &str) -> Option<i32> {
    let folder = Path::new(out);
    let beside = || fs::read_dir(folder.parent()?).ok()?.map(|e| Some(e.ok()?.file_name())).collect::<Option<std::collections::BTreeSet<_>>>();
    let before = beside();
    let done = Command::new(real).args(passed()).status().ok()?;
    // What it leaves beside its folder is not in the twin.
    if done.success() && before.is_some() && beside() == before && takes_files_only() { let _ = give_twin(root, folder); }
    Some(done.code().unwrap_or(101))
}

/// Does the package use the folder of its script for nothing but to take in files of it by their names? A program can also look for a file from
/// there on, up to the target folder, and find nothing where the twin lies.
fn takes_files_only() -> bool {
    let look = || -> Option<bool> {
        let cwd = std::env::current_dir().ok()?;
        let mut files = Vec::new();
        files_of(&cwd, &mut files)?;
        let texts: Vec<String> = files.iter().filter(|f| f.extension().is_some_and(|x| x == "rs") && **f != cwd.join("build.rs") && !f.starts_with(cwd.join("build"))).map(|f| fs::read(f).ok().map(|t| String::from_utf8_lossy(&t).into_owned())).collect::<Option<_>>()?;
        Some(crate::beside::names_files_only("OUT_DIR", texts.iter().map(String::as_str)))
    };
    look().unwrap_or(false)
}

fn give_twin(root: &Path, folder: &Path) -> Option<()> {
    /// Every file with its content, and every folder: a script can look whether one is there.
    fn walk(dir: &Path, whole: &Path, out: &mut Vec<String>) -> Option<()> {
        for e in fs::read_dir(dir).ok()? {
            let e = e.ok()?.path();
            let name = e.strip_prefix(whole).ok()?.to_str()?.replace('\\', "/");
            if e.is_dir() { out.push(format!("folder {name}")); walk(&e, whole, out)?; } else { out.push(format!("{} {name}", crate::state::hash_file(&e)?)); }
            if out.len() > MOST { return None; }
        }
        Some(())
    }
    let name = |dir: &Path| -> Option<String> {
        let mut parts = Vec::new();
        walk(dir, dir, &mut parts)?;
        parts.sort();
        Some(store::hash(&std::iter::once(BY_CONTENT).chain(parts.iter().map(String::as_str)).collect::<Vec<_>>()))
    };
    let id = name(folder)?;
    let dir = store::entry(root, &id);
    let kept = |d: &Path| DEEP.iter().fold(d.to_owned(), |d, x| d.join(x));
    let _one = store::one_at_a_time(root, &id)?;
    if !store::is_whole(&dir) {
        if store::is_full(root) { return None; }
        let _ = fs::remove_dir_all(&dir);
        let new = store::begin(root).ok()?;
        // Files of a script stay longer than others, and `stdout` is the sign for them.
        let made = store::copy_tree(folder, &kept(&new)).is_ok() && name(&kept(&new)).as_deref() == Some(id.as_str())
            && [BY_CONTENT, "stdout"].iter().all(|f| fs::write(new.join(f), b"").is_ok()) && store::seal(&new).and_then(|()| fs::rename(&new, &dir)).is_ok();
        if !made { let _ = fs::remove_dir_all(&new); return None; }
    }
    store::mark_used(&dir);
    fs::write(folder.with_file_name(SAME_AS), format!("{}\n{}", kept(&dir).display(), super::unit::list_of(folder)?)).ok()
}

/// Did this run (`new`, not sealed yet) make the same files and say the same as the one that is kept? Each has written into a folder with the
/// name of its entry, and that name can stand in the files; both are equally long. What was said on stderr reaches nobody but a person.
fn is_same(root: &Path, kept: &str, new: &str, said: &str) -> bool {
    let old = |text: Vec<u8>| {
        let mut t = text;
        let wide = |id: &str| id.encode_utf16().flat_map(u16::to_le_bytes).collect::<Vec<u8>>();
        for (from, to) in [(new.as_bytes().to_vec(), kept.as_bytes().to_vec()), (wide(new), wide(kept))] {
            let at: Vec<usize> = memchr::memmem::find_iter(&t, &from).collect();
            for a in at { t[a..a + to.len()].copy_from_slice(&to); }
        }
        t
    };
    fn walk(dir: &Path, below: &Path, out: &mut Vec<(PathBuf, u64)>) -> Option<()> {
        for e in fs::read_dir(dir.join(below)).ok()? {
            let e = e.ok()?;
            let (name, m) = (below.join(e.file_name()), e.metadata().ok()?);
            // A folder counts too: a script can look whether it is there.
            if m.is_dir() { out.push((name.clone(), u64::MAX)); walk(dir, &name, out)?; } else { out.push((name, m.len())); }
        }
        Some(())
    }
    let (kept, new) = (store::entry(root, kept), store::entry(root, new));
    if fs::read(kept.join("stdout")).ok() != Some(old(said.as_bytes().to_vec())) { return false; }
    let (mut a, mut b) = (Vec::new(), Vec::new());
    let first = Path::new(DEEP[0]);
    if walk(&kept, first, &mut a).is_none() || walk(&new, first, &mut b).is_none() { return false; }
    a.sort();
    b.sort();
    let small = |l: &[(PathBuf, u64)]| l.iter().map(|x| x.0.clone()).collect::<Vec<_>>();
    // A packed object has another length on the drive, so names first and then the content.
    small(&a) == small(&b) && b.iter().filter(|f| f.1 != u64::MAX).all(|(f, _)| store::read(&kept.join(f)).ok().zip(fs::read(new.join(f)).ok()).is_some_and(|(k, n)| k == old(n)))
}

/// Set by people, not by cargo. Without them a script does not know where the target folder is.
const TARGETS: [&str; 2] = ["CARGO_TARGET_DIR", "CARGO_BUILD_TARGET_DIR"];

/// Is one of them named in this program? Windows does not care about upper and lower case.
fn names_a_target(program: &[u8]) -> bool {
    let small = program.to_ascii_lowercase();
    TARGETS.iter().any(|t| memchr::memmem::find(&small, t.to_ascii_lowercase().as_bytes()).is_some())
}

/// May this result serve other projects? Then: what it depends on.
fn shared(dir: &Path, out: &Path, said: &str, cwd: &Path, below: &Below, start: std::time::SystemTime) -> Result<store::Made, String> {
    // Cargo cleans old packages and unpacks them again, and then such a file is missing.
    let mut files = Vec::new();
    files_of(cwd, &mut files).ok_or("its package has too many files")?;
    let is_new = |f: &Path| fs::metadata(f).is_ok_and(|m| [m.modified(), m.created()].into_iter().flatten().any(|t| t >= start));
    if let Some(f) = files.iter().find(|f| is_new(f)) { return Err(format!("it writes {} into its own package", f.display())); }
    let mut at = dir.to_owned();
    for x in DEEP {
        let names: Vec<_> = fs::read_dir(&at).map_err(|e| e.to_string())?.filter_map(Result::ok).map(|e| e.file_name()).collect();
        if names.iter().any(|n| n != x) { return Err("it writes above its output folder".into()); }
        at.push(x);
    }
    let mut made = store::Made::default();
    for line in said.lines() {
        let Some((kind, value)) = line.strip_prefix("cargo::").or_else(|| line.strip_prefix("cargo:")).and_then(|l| l.split_once('=')) else { continue };
        match kind {
            "rerun-if-changed" => {
                // Without `..`, or a file beside the package would look like one in it.
                let p = std::path::absolute(cwd.join(value)).map_err(|e| e.to_string())?;
                // The key holds what is in the package.
                if p.starts_with(cwd) || p.starts_with(out) || below.holds(&p) { continue; }
                if p.is_dir() { return Err(format!("it watches the folder {value}")); }
                // A file that is not there must stay away: such a result is not kept.
                let id = crate::state::identify(&p, None).ok_or_else(|| format!("it watches {value}, which is missing"))?;
                // It was looked at after the run. The script may have read what it held before.
                if crate::state::saved_since(&p, &id, start.duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos())) { return Err(format!("{value} {SAVED}")); }
                made.inputs.insert(p.to_string_lossy().into_owned(), id);
            }
            "rustc-link-search" => {
                let p = Path::new(value.split_once('=').map_or(value, |(_, v)| v));
                let p = if p.is_absolute() { std::path::absolute(p).map_err(|e| e.to_string())? } else { p.to_owned() };
                if p.is_absolute() && !p.starts_with(out) && !p.starts_with(cwd) && !below.holds(&p) && !store::is_package(&p) && !store::is_toolchain(&p) { return Err(format!("it uses libraries in {}", p.display())); }
            }
            _ => {}
        }
    }
    Ok(made)
}

const SAVED: &str = "was saved while it ran";

/// A line for `ravust why`.
fn tell(out: &str, name: &str, what: &str) {
    if let Some(profile) = Path::new(out).ancestors().find(|p| p.ends_with("build")).and_then(Path::parent) { crate::wrapper::write_line(&profile.join(crate::name::FOLDER), name, "Script", what); }
}

/// Copies the files to cargo's folder and says what the script said, with the names of this project's folders.
fn give(dir: &Path, from: &Path, out: &str, marker: &Path, below: &Below) -> std::io::Result<()> {
    // First, so that an entry that somebody deletes at this moment is noticed as gone.
    let read = |n: &str| fs::read_to_string(dir.join(n));
    let (err, said) = (read("stderr")?, read("stdout")?);
    store::copy_tree(from, Path::new(out))?;
    let from = from.to_string_lossy();
    let own = (from.to_string(), out.to_owned());
    let turned = |t: String| std::iter::once(&own).chain(&below.folders).fold(t, |t, (a, b)| [(a.replace('\\', "\\\\"), b.replace('\\', "\\\\")), (a.replace('\\', "/"), b.replace('\\', "/")), (a.clone(), b.clone())].iter().fold(t, |t, (a, b)| t.replace(a, b)));
    std::io::stderr().write_all(turned(err).as_bytes())?;
    std::io::stdout().write_all(turned(said).as_bytes())?;
    let list = super::unit::list_of(Path::new(out)).ok_or(std::io::ErrorKind::NotFound)?;
    fs::write(marker, format!("{from}\n{list}"))
}
