//! What can reach a crate without rustc hearing of it.
//!
//! rustc names the files and variables it has read. A procedural macro may read others and tell nobody: `sqlx` looks at `migrations/` and
//! `.sqlx/`, `askama` at templates. A macro is a library, and its import table names every function of Windows it can call. One that cannot
//! open a file reads none (`can_only_compute`). For a crate that can reach one that does open files the whole project counts, whether its
//! source calls the macro or not, because an import can give a macro any name: every file in the workspace, and outside of it what a text
//! names and what the build script asks cargo to watch.

use crate::state::{self, FileId};
use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};

/// Procedural macros that look at nothing but the code they are given, not even at a variable. `paste` is none of them: `[<x env!("NAME")>]` reads a variable, and the
/// text can come from a macro of another crate, where nobody finds it.
const PURE: [&str; 39] = [
    "serde_derive", "serde_repr", "thiserror_impl", "clap_derive", "tokio_macros", "async_trait", "async_stream_impl", "futures_macro", "tracing_attributes", "strum_macros", "derive_more", "derive_more_impl",
    "bytemuck_derive", "zerocopy_derive", "zeroize_derive", "displaydoc", "yoke_derive", "zerofrom_derive", "zerovec_derive", "pin_project_internal", "darling_macro", "derive_builder_macro", "derive_setters", "educe",
    "enum_iterator_derive", "num_derive", "ref_cast_impl", "rustversion", "scroll_derive", "smart_default", "snafu_derive", "typed_builder_macro", "wasm_bindgen_macro", "windows_implement", "windows_interface", "miette_derive",
    "schemars_derive", "peg_macros", "pest_derive",
];

/// Files looked at for one crate. With more the crate is compiled every time.
const MOST: usize = 20_000;

fn is_unknown(file: &Path) -> bool {
    if !file.extension().is_some_and(|e| e == "dll" || e == "so" || e == "dylib") { return false; }
    let stem = file.file_stem().unwrap_or_default().to_string_lossy();
    let name = stem.rsplit_once('-').map_or(&*stem, |(n, _)| n);
    !PURE.contains(&name) && !PURE.contains(&name.strip_prefix("lib").unwrap_or(name))
}

/// Can the crate reach a macro that is not on the list? Then the environment counts, and the files as told above. A library may hand on the macros of another crate, so every folder counts in which
/// rustc looks for crates.
pub fn reaches_macros<'a>(externs: impl IntoIterator<Item = &'a Path>, _folders: impl IntoIterator<Item = &'a Path>) -> bool {
    externs.into_iter().any(is_unknown) || dlls().iter().any(|f| is_unknown(f))
}

/// The arguments of a call, also those that come in a file.
fn arguments(raw: &[OsString]) -> Vec<String> {
    let mut args = Vec::new();
    for a in raw {
        let a = a.to_string_lossy();
        match a.strip_prefix('@').and_then(|f| fs::read_to_string(f).ok()) { Some(t) => args.extend(t.lines().map(str::to_owned)), None => args.push(a.into_owned()) }
    }
    args
}

/// Folders named with `-L dependency=`.
pub fn dependency_folders(raw: &[OsString]) -> Vec<PathBuf> {
    arguments(raw).iter().filter_map(|a| a.strip_prefix("-L").unwrap_or(a).strip_prefix("dependency=")).map(PathBuf::from).collect()
}

type Found = Vec<(PathBuf, Option<(u64, u128)>)>;

/// Can this file be a setting of a macro?
fn is_setting(name: &str) -> bool {
    const KINDS: [&str; 7] = ["toml", "json", "json5", "yaml", "yml", "ron", "ini"];
    name.rsplit_once('.').is_some_and(|(_, e)| KINDS.contains(&e))
}

/// Size and time as the folder's list gives them, which is many times faster than to open every file.
fn listed(e: &fs::DirEntry) -> Option<(u64, u128)> {
    let m = e.metadata().ok()?;
    Some((m.len(), m.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok()?.as_nanos()))
}

fn is_same(a: &Path, b: &Path) -> bool { crate::wrapper::plain_path(&a.to_string_lossy()) == crate::wrapper::plain_path(&b.to_string_lossy()) }

/// The project that a crate belongs to.
struct Workspace {
    package: PathBuf,
    top: PathBuf,
    /// Has the top folder a package of its own?
    top_is_package: bool,
    /// Patterns of `members`, in parts, and of `exclude`.
    members: Vec<Vec<String>>,
    excluded: Vec<Vec<String>>,
    /// Folders that a dependency in the top `Cargo.toml` names.
    named: Vec<PathBuf>,
}

impl Workspace {
    fn of_call() -> Option<Self> {
        let mut w = Self { package: PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR")?), top: std::env::current_dir().ok()?, top_is_package: false, members: Vec::new(), excluded: Vec::new(), named: Vec::new() };
        let Some(d) = fs::read_to_string(w.top.join("Cargo.toml")).ok().and_then(|t| t.parse::<toml_edit::DocumentMut>().ok()) else { return Some(w) };
        w.top_is_package = d.contains_key("package");
        if let Some(space) = d.get("workspace") {
            let list = |name: &str| space.get(name).and_then(|m| m.as_array()).into_iter().flatten().filter_map(|m| m.as_str()).map(parts).collect();
            (w.members, w.excluded) = (list("members"), list("exclude"));
        }
        for table in [d.get("dependencies"), d.get("dev-dependencies"), d.get("build-dependencies"), d.get("workspace").and_then(|s| s.get("dependencies"))].into_iter().flatten() {
            w.named.extend(table.as_table_like().into_iter().flat_map(|t| t.iter()).filter_map(|(_, v)| v.get("path")?.as_str()).map(|p| w.top.join(p)));
        }
        Some(w)
    }

    /// Is this folder with a `Cargo.toml` another package of the project? One that the project does not list can be a template that a macro reads.
    fn is_another(&self, dir: &Path) -> bool {
        if is_same(dir, &self.package) { return false; }
        if is_same(dir, &self.top) { return self.top_is_package; }
        let Ok(path) = dir.strip_prefix(&self.top) else { return false };
        let path = parts(&path.to_string_lossy());
        !self.excluded.iter().any(|x| path.starts_with(x)) && (self.members.iter().any(|m| fits(m, &path)) || self.named.iter().any(|n| is_same(n, dir)))
    }

    /// Does this lie in another package of the project, whose Rust source [`Self::everything`] leaves out?
    fn is_in_another(&self, path: &Path) -> bool { path.starts_with(&self.top) && path.ancestors().take_while(|a| a.starts_with(&self.top)).find(|a| a.join("Cargo.toml").is_file()).is_some_and(|a| self.is_another(a)) }

    /// All files below `dir`. Left out: what cargo and npm put there, `.git` (see [`commit`]), and the Rust source of the other packages, because
    /// every edit there would compile all crates above that use a macro. A macro that reads that source is not noticed.
    fn everything(&self, dir: &Path, another: bool, out: &mut Found) -> Option<()> {
        // The folder's list tells what is a folder. To ask for each file apart takes ten times as long, and in a big project there are thousands.
        let list: Vec<fs::DirEntry> = fs::read_dir(dir).ok()?.filter_map(Result::ok).collect();
        let is_package = list.iter().any(|e| e.file_name().eq_ignore_ascii_case("Cargo.toml") && e.path().is_file());
        let another = if is_package { self.is_another(dir) } else { another };
        for e in list {
            let name = e.file_name();
            if name == ".git" { continue; }
            let p = e.path();
            // Behind a link lies something else than what the list says.
            if e.file_type().map_or(true, |t| t.is_symlink()) && p.is_dir() || e.file_type().is_ok_and(|t| t.is_dir()) {
                if name == "node_modules" || p.join("CACHEDIR.TAG").is_file() || name == "target" && is_package { continue; }
                self.everything(&p, another, out)?;
            } else if !(another && p.extension().is_some_and(|e| e == "rs") || name == "Cargo.lock") {
                if out.len() == MOST { return None; }
                out.push((p, listed(&e)));
            }
        }
        Some(())
    }

    /// Does [`Self::everything`] hold this file or folder, for the package and for the top folder?
    fn holds(&self, path: &Path) -> bool {
        if path.extension().is_some_and(|e| e == "rs") || path.file_name().is_some_and(|n| n == "Cargo.lock") { return false; }
        [&self.package, &self.top].into_iter().any(|base| path.starts_with(base) && path.ancestors().take_while(|a| a != base).all(|a| !a.file_name().is_some_and(|n| n == "target" || n == "node_modules" || n == ".git") && !a.join("CACHEDIR.TAG").is_file()))
    }
}

fn parts(path: &str) -> Vec<String> { path.split(['/', '\\']).filter(|p| !p.is_empty() && *p != ".").map(crate::system::path).collect() }

/// Does a pattern such as `crates/*` or `**/plugin-?` fit this path?
fn fits(pattern: &[String], path: &[String]) -> bool {
    fn word(p: &[u8], w: &[u8]) -> bool {
        match p.first() { None => w.is_empty(), Some(b'*') => (0..=w.len()).any(|i| word(&p[1..], &w[i..])), Some(b'?') => !w.is_empty() && word(&p[1..], &w[1..]), Some(c) => w.first() == Some(c) && word(&p[1..], &w[1..]) }
    }
    match pattern.first() {
        None => path.is_empty(),
        Some(p) if p == "**" => (0..=path.len()).any(|i| fits(&pattern[1..], &path[i..])),
        Some(p) => path.first().is_some_and(|w| word(p.as_bytes(), w.as_bytes())) && fits(&pattern[1..], &path[1..]),
    }
}

/// Files and variables that the crate's build script asks cargo to watch, and the variables that it sets for the crate.
fn watched() -> (Vec<PathBuf>, Vec<String>) {
    let (mut files, mut names) = (Vec::new(), Vec::new());
    let Some(out) = std::env::var_os("OUT_DIR").map(PathBuf::from) else { return (files, names) };
    let base = std::env::var_os("CARGO_MANIFEST_DIR").map(PathBuf::from).unwrap_or_default();
    for f in ["output", "stdout", "run/stdout", "run/output"] {
        for l in out.parent().and_then(|d| fs::read_to_string(d.join(f)).ok()).unwrap_or_default().lines() {
            let Some(l) = l.strip_prefix("cargo::").or_else(|| l.strip_prefix("cargo:")) else { continue };
            if let Some(p) = l.strip_prefix("rerun-if-changed=") { files.push(base.join(p.trim())); }
            if let Some(v) = l.strip_prefix("rerun-if-env-changed=") { names.push(v.trim().to_owned()); }
            if let Some((v, _)) = l.strip_prefix("rustc-env=").and_then(|v| v.split_once('=')) { names.push(v.trim().to_owned()); }
        }
    }
    (files, names)
}

/// The macros of the call that this process was started for, unknown ones and all others. Cargo starts one process for every call. They are
/// looked for once: before version 1.100 cargo puts all crates into one folder, and macros of others that appear there meanwhile say nothing
/// about this crate. There the notes tell which ones lie below it, if all are there.
fn dlls() -> &'static [PathBuf] {
    static ALL: std::sync::OnceLock<Vec<PathBuf>> = std::sync::OnceLock::new();
    ALL.get_or_init(|| {
        let raw: Vec<OsString> = std::env::args_os().skip(1).collect();
        let is_dll = |f: &Path| f.extension().is_some_and(|e| e == "dll" || e == "so" || e == "dylib");
        let externs: BTreeSet<PathBuf> = arguments(&raw).iter().filter_map(|a| a.strip_prefix("--extern=").unwrap_or(a).split_once('=')).map(|(_, f)| PathBuf::from(f)).filter(|f| is_dll(f) || f.extension().is_some_and(|e| e == "rlib" || e == "rmeta")).collect();
        let below: Option<Vec<Vec<PathBuf>>> = externs.iter().map(|f| crate::cold::below_of(f)).collect();
        let mut l: BTreeSet<PathBuf> = externs.into_iter().filter(|f| is_dll(f)).collect();
        if let Some(below) = below && !(l.is_empty() && below.is_empty()) { l.extend(below.into_iter().flatten().filter(|f| is_dll(f))); return l.into_iter().collect(); }
        for d in dependency_folders(&raw) { l.extend(fs::read_dir(d).into_iter().flatten().filter_map(Result::ok).map(|e| e.path()).filter(|f| is_dll(f))); }
        l.into_iter().collect()
    })
}

/// What a macro can look at.
#[derive(Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Debug, serde::Serialize, serde::Deserialize)]
enum Reads {
    #[default]
    Nothing,
    /// `Cargo.toml` of the package and of the project.
    Cargo,
    /// The files of the package too.
    Package,
    Everything,
}

/// Cargo sets it for the crates that are named with `-p` and for no others.
const NAMED: &str = "CARGO_PRIMARY_PACKAGE";

/// Variables in which `cmd`, PowerShell and Git Bash differ on one computer, and [`NAMED`]. A macro that wants one has its name inside, or gets it from the
/// source; of 55 macros in use none has. So whoever goes from one shell to the other, or names another crate, compiles nothing for it.
const OF_THE_SHELL: [&str; 26] = [
    NAMED,
    "PATH", "PATHEXT", "PSModulePath", "ACLOCAL_PATH", "CONFIG_SITE", "HOME", "HOSTNAME", "INFOPATH", "LANG", "MANPATH", "MINGW_CHOST", "MINGW_PACKAGE_PREFIX", "MINGW_PREFIX", "MSYSTEM_CARCH", "MSYSTEM_CHOST",
    "MSYSTEM_PREFIX", "ORIGINAL_PATH", "ORIGINAL_TEMP", "ORIGINAL_TMP", "PKG_CONFIG_PATH", "PKG_CONFIG_SYSTEM_INCLUDE_PATH", "PKG_CONFIG_SYSTEM_LIBRARY_PATH", "PLINK_PROTOCOL", "PS1", "SHELL",
];
/// Stands before the name of such a variable in the list of [`named`].
const VARIABLE: &str = "$";

/// What is known about the macros that a crate can reach.
#[derive(Default, serde::Serialize, serde::Deserialize)]
struct Macros {
    reads: Reads,
    /// One of them starts programs, git for example, and nobody knows what these read.
    starts: bool,
    /// One of them holds the text `.git`.
    git: bool,
    sources: Vec<Source>,
    /// Names of the macros that can make something of the project's folder.
    folder: Vec<String>,
    /// Those of [`OF_THE_SHELL`] whose names stand in a macro.
    variables: BTreeSet<String>,
}

/// Texts of one source folder of a macro.
#[derive(serde::Serialize, serde::Deserialize)]
struct Source {
    folder: PathBuf,
    /// The package it belongs to.
    package: PathBuf,
    /// From cargo's registry: never written again.
    fixed: bool,
    texts: BTreeSet<String>,
}

const FOLDER_VARIABLE: &str = "CARGO_MANIFEST_DIR";

/// Macros that open files, and of which their source says which: `Cargo.toml`. The text of that name comes from a library in them:
/// `bevy_macro_utils` (`BevyManifest::get_manifest_path`) and `proc-macro-crate` (`crate_name`) add `Cargo.toml` to it and open that file, and
/// the folder goes nowhere else but into the text of an error. `doctest_file` puts a file of the package into a doc comment. The versions are those whose source was read, the first two numbers of them.
/// A copy that lies elsewhere than in cargo's registry is on the list only as long as its own source does not name the variable.
const ASKS_FOR_CARGO_TOML: [(&str, &[&str]); 19] = [
    // They name it themselves: one opens `Cargo.toml` and `Cargo.toml.orig` there, the other the file it is given, and gives its text back.
    ("document_features", &["0.2"]), ("doctest_file", &["1.0", "1.1"]),
    ("bevy_animation_macros", &["0.17", "0.18", "0.19", "0.20"]), ("bevy_asset_macros", &["0.15", "0.16", "0.17", "0.18", "0.19", "0.20"]), ("bevy_derive", &["0.15", "0.16", "0.17", "0.18", "0.19", "0.20"]),
    ("bevy_ecs_macros", &["0.15", "0.16", "0.17", "0.18", "0.19", "0.20"]), ("bevy_encase_derive", &["0.15", "0.16", "0.17", "0.18", "0.19", "0.20"]), ("bevy_extract_macros", &["0.20"]),
    ("bevy_gizmos_macros", &["0.15", "0.16", "0.17", "0.18", "0.19", "0.20"]), ("bevy_material_macros", &["0.19", "0.20"]),
    // Writes a file below `target` when BEVY_REFLECT_AUTO_REGISTER_STATIC is set; that stands in the key like every variable.
    ("bevy_reflect_derive", &["0.15", "0.16", "0.17", "0.18", "0.19", "0.20"]), ("bevy_render_macros", &["0.15", "0.16", "0.17", "0.18", "0.19", "0.20"]),
    ("bevy_scene_macros", &["0.19", "0.20"]), ("bevy_state_macros", &["0.15", "0.16", "0.17", "0.18", "0.19", "0.20"]),
    ("num_enum_derive", &["0.6", "0.7"]), ("leafwing_input_manager_macros", &["0.17"]), ("borsh_derive", &["1.8"]), ("zbus_macros", &["5.19"]), ("zvariant_derive", &["5.15"]),
];

/// `name` and `version` of a package.
fn package_of(folder: &Path) -> Option<(String, String)> {
    let d: toml_edit::DocumentMut = fs::read_to_string(folder.join("Cargo.toml")).ok()?.parse().ok()?;
    let p = d.get("package")?;
    Some((p.get("name")?.as_str()?.replace('-', "_"), p.get("version").and_then(|v| v.as_str()).unwrap_or_default().to_owned()))
}

/// What stands between two quotes, inside a text or outside of one: a file that is only looked at too often does no harm.
fn texts(text: &str) -> impl Iterator<Item = &str> {
    text.split('"').filter(|t| is_name(t))
}

/// What [`named`] looks for in a source file. For one crate that is asked up to six times, and only what lies at the named places can have changed
/// since when the file has not.
struct Texts { variables: Vec<&'static str>, texts: Vec<String> }

impl Texts {
    fn of(file: &Path) -> Option<std::sync::Arc<Self>> {
        type Known = std::sync::Mutex<BTreeMap<PathBuf, ((u64, u128), std::sync::Arc<Texts>)>>;
        static KNOWN: Known = std::sync::Mutex::new(BTreeMap::new());
        let stamp = state::stamp(file)?;
        if let Some((s, t)) = KNOWN.lock().ok()?.get(file) && *s == stamp { return Some(t.clone()); }
        let text = fs::read_to_string(file).ok()?;
        let new = std::sync::Arc::new(Self { variables: OF_THE_SHELL.iter().filter(|n| text.contains(**n)).copied().collect(), texts: texts(&text).map(str::to_owned).collect() });
        KNOWN.lock().ok()?.insert(file.to_owned(), (stamp, new.clone()));
        Some(new)
    }
}

fn is_name(t: &str) -> bool { t.len() > 2 && t.len() < 200 && t.contains(['.', '/', '\\']) && t.chars().all(|c| c.is_alphanumeric() || "._-/\\: @+${}".contains(c)) }

impl Macros {
    /// For the call of this process. Dozens of macros are the rule for a game, so what they say is remembered by their size and time.
    fn of_call() -> &'static Self {
        static ALL: std::sync::OnceLock<Macros> = std::sync::OnceLock::new();
        ALL.get_or_init(|| {
            // `store.rs` throws old files in this folder away.
            Self::of(&dlls().iter().filter(|f| is_unknown(f)).cloned().collect::<Vec<_>>(), crate::cold::store::root().map(|r| r.join("make")).as_deref())
        })
    }

    fn of(files: &[PathBuf], memory: Option<&Path>) -> Self {
        if files.is_empty() { return Self::default(); }
        let remembered = |files: &[PathBuf], make: &dyn Fn() -> Self| {
            // Another version of this tool may see more in the same macro.
            let version = format!("{} {} {}", crate::cold::store::FORMAT, crate::interface::RULES, OF_THE_SHELL.len());
            let name = hash(&files.iter().map(|f| format!("{} {:?}", f.display(), state::stamp(f))).chain([version]).collect::<Vec<_>>());
            let memory = memory.map(|m| m.join(format!("{}.macros", &name[..32])));
            if let Some(m) = memory.as_ref().and_then(|f| serde_json::from_slice(&fs::read(f).ok()?).ok()) { return m; }
            let new = make();
            if let Some(f) = memory && let Ok(b) = serde_json::to_vec(&new) { let _ = f.parent().map(fs::create_dir_all).transpose().and_then(|_| state::write_atomic(&f, &b)); }
            new
        };
        let one = |f: &PathBuf| { let mut m = Self::default(); m.add(f); m };
        if let [f] = files { return remembered(files, &|| one(f)); }
        // Nearly every crate of a project sees another set of the same macros. Each macro is read once.
        remembered(files, &|| {
            let mut all = Self::default();
            for f in files { all.join(remembered(std::slice::from_ref(f), &|| one(f))); }
            all
        })
    }

    fn join(&mut self, other: Self) {
        for s in other.sources {
            match self.sources.iter_mut().find(|o| o.folder == s.folder) { Some(o) => o.texts.extend(s.texts), None => self.sources.push(s) }
        }
        self.folder.extend(other.folder);
        self.variables.extend(other.variables);
        (self.reads, self.starts, self.git) = (self.reads.max(other.reads), self.starts || other.starts, self.git || other.git);
    }

    fn add(&mut self, dll: &Path) {
        let mut data = fs::read(dll).ok();
        // One of another crate, in the folder that all share, can be on its way. A file that is older stays as it is.
        let is_new = || fs::metadata(dll).and_then(|m| m.modified()).is_ok_and(|t| t.elapsed().is_ok_and(|e| e.as_secs() < 10));
        for _ in 0..40 {
            if !cfg!(windows) || data.as_deref().and_then(imports).is_some_and(|i| !i.names.is_empty() && i.names.iter().all(|(l, n)| !l.is_empty() && !n.is_empty())) || !is_new() { break; }
            std::thread::sleep(std::time::Duration::from_millis(50));
            data = fs::read(dll).ok();
        }
        let has = |text: &str| data.as_ref().is_none_or(|d| memchr::memmem::find(d, text.as_bytes()).is_some());
        let imports = data.as_deref().and_then(imports);
        // Two names in Rust's library for Linux hold one of these: a language in debug information, and whether there is a folder with such files.
        const OF_RUST: [(&str, &str); 2] = [("DW_", "LANG"), ("DEBUG_", "PATH_EXISTS")];
        let names = |n: &str| data.as_ref().is_none_or(|d| memchr::memmem::find_iter(d, n.as_bytes()).any(|at| !OF_RUST.iter().any(|(before, word)| word.starts_with(n) && d[..at].ends_with(before.as_bytes()) && d[at..].starts_with(word.as_bytes()))));
        self.variables.extend(OF_THE_SHELL.iter().filter(|n| names(n)).map(ToString::to_string));
        // Who goes through all variables needs no name. A table that cannot be read could hold this function, too.
        if imports.as_ref().is_none_or(|i| i.delayed || i.names.iter().any(|(_, n)| n.starts_with("GetEnvironmentStrings"))) { self.variables.insert(NAMED.to_owned()); }
        // The text can also come from a library in the macro, so the file itself is asked.
        let computes = if cfg!(target_os = "linux") { data.as_deref().is_some_and(|d| has_known_libraries(d) && crate::calls::opens_nothing(d)) } else { imports.as_ref().is_some_and(|i| can_only_compute(i) && data.as_deref().is_some_and(|d| !finds_more(i, d, dll))) };
        let asks = has(FOLDER_VARIABLE);
        if computes && !asks { return; }
        let base = std::env::current_dir().unwrap_or_default();
        // Cargo leaves the list of source files beside everything that is compiled.
        let sources = |list: &Path| crate::call::dep_info(list).map(|(files, _)| files.into_iter().filter(|f| f.ends_with(".rs")).map(|f| base.join(f)).collect::<Vec<_>>());
        let own = sources(&list_of(dll));
        // A macro of the project can take its reading from another crate of the project.
        let below = crate::wrapper::unit_of(dll).and_then(|u| crate::versions::sources_below(&u)).unwrap_or_default();
        let (mut asks_itself, mut who, mut fixed, mut read) = (own.is_none(), None, false, Vec::<Source>::new());
        for (i, f) in own.iter().flatten().map(|f| (0, f.clone())).chain(below.iter().filter_map(|l| sources(l)).flatten().map(|f| (1, f))) {
            let Ok(text) = fs::read_to_string(&f) else { continue };
            asks_itself |= text.contains(FOLDER_VARIABLE);
            let folder = f.parent().map(Path::to_owned).unwrap_or_default();
            let package = f.ancestors().skip(1).find(|p| p.join("Cargo.toml").is_file()).unwrap_or(&folder).to_owned();
            if i == 0 && who.is_none() { who = package_of(&package); fixed = crate::cold::store::is_package(&package); }
            let at = read.iter().position(|s| s.folder == folder).unwrap_or_else(|| {
                read.push(Source { fixed: crate::cold::store::is_package(&package), folder, package, texts: BTreeSet::new() });
                read.len() - 1
            });
            read[at].texts.extend(texts(&text).map(str::to_owned));
        }
        let known = (fixed || !asks_itself).then_some(who).flatten().filter(|(name, version)| ASKS_FOR_CARGO_TOML.iter().any(|(n, l)| n == name && l.iter().any(|v| version.strip_prefix(v).is_some_and(|rest| rest.starts_with('.')))));
        if asks && known.is_none() { self.folder.push(dll.file_stem().unwrap_or_default().to_string_lossy().into_owned()); }
        if computes { return; }
        if let Some((name, _)) = known { self.reads = self.reads.max(if name == "doctest_file" { Reads::Package } else { Reads::Cargo }); return; }
        self.reads = Reads::Everything;
        self.git |= has(".git");
        // A table that cannot be read could name everything.
        self.starts |= match imports { Some(i) => i.delayed || i.names.iter().any(|(_, n)| starts_programs(n)), None => !data.as_deref().is_some_and(|d| has_known_libraries(d) && starts_nothing(d)) };
        for s in read { match self.sources.iter_mut().find(|o| o.folder == s.folder) { Some(o) => o.texts.extend(s.texts), None => self.sources.push(s) } }
    }
}

/// Cargo's list of the sources of a macro: `name-hash.d`, also where the macro itself is `libname-hash.so`.
fn list_of(macro_file: &Path) -> PathBuf {
    let list = macro_file.with_extension("d");
    let name = list.file_name().unwrap_or_default().to_string_lossy().into_owned();
    match name.strip_prefix("lib").filter(|_| macro_file.extension().is_some_and(|e| e != "dll")) { Some(n) => list.with_file_name(n), None => list }
}

/// What a library asks Windows for.
struct Imports { names: Vec<(String, String)>, delayed: bool }

/// The import table of a DLL. `None` when something in it is not as expected.
fn imports(data: &[u8]) -> Option<Imports> {
    let word = |o: usize| -> Option<usize> { Some(u32::from_le_bytes(data.get(o..o.checked_add(4)?)?.try_into().ok()?) as usize) };
    let half = |o: usize| -> Option<usize> { Some(u16::from_le_bytes(data.get(o..o.checked_add(2)?)?.try_into().ok()?).into()) };
    let text = |o: usize| -> Option<String> { let d = data.get(o..)?; Some(String::from_utf8_lossy(&d[..memchr::memchr(0, d)?]).into_owned()) };
    let pe = word(60)?;
    if data.get(pe..pe.checked_add(4)?)? != b"PE\0\0" { return None; }
    let (count, head) = (half(pe + 6)?, pe + 24);
    // 32 and 64 bits.
    let (folders, size) = match half(head)? { 0x20b => (head + 112, 8), 0x10b => (head + 96, 4), _ => return None };
    let first = head + half(pe + 20)?;
    let sections: Vec<[usize; 4]> = (0..count).map(|i| { let s = first + i * 40; Some([word(s + 8)?, word(s + 12)?, word(s + 16)?, word(s + 20)?]) }).collect::<Option<_>>()?;
    let at = |place: usize| sections.iter().find(|[memory, start, disk, _]| place >= *start && place - start < (*memory).max(*disk)).map(|[_, start, _, file]| place - start + file);
    let mut all = Imports { names: Vec::new(), delayed: word(folders + 13 * 8)? != 0 };
    let table = word(folders + 8)?;
    if table == 0 { return Some(all); }
    let mut row = at(table)?;
    while word(row + 12)? != 0 {
        let library = text(at(word(row + 12)?)?)?.to_lowercase();
        let mut entry = at(match word(row)? { 0 => word(row + 16)?, list => list })?;
        loop {
            let (low, high) = (word(entry)?, if size == 8 { word(entry + 4)? } else { 0 });
            if low == 0 && high == 0 { break; }
            let by_number = if size == 8 { high } else { low } >> 31 == 1;
            all.names.push((library.clone(), if by_number { format!("#{}", low & 0xffff) } else { text(at(low)? + 2)? }));
            entry += size;
        }
        row += 20;
    }
    Some(all)
}

/// Functions that a macro without any reading, clock and arithmetic aside, takes from Windows: Rust's library needs them for memory, threads,
/// variables and messages. Collected from such macros of nine toolchains, 1.97 to 1.101 and nightly, with and without optimization. Every
/// function of `std` that touches a file needs `GetFullPathNameW`, and it is not here. `std` finds `dbghelp.dll` with `LoadLibraryA` and
/// `GetProcAddress`; who opens a file with these two by hand is not noticed.
const HARMLESS: &str = "WaitOnAddress WakeByAddressAll WakeByAddressSingle ProcessPrng CloseHandle CreateMutexA DisableThreadLibraryCalls FlsAlloc FlsFree \
    FlsSetValue FormatMessageW GetConsoleMode GetConsoleOutputCP GetCurrentDirectoryW GetCurrentProcess GetCurrentProcessId GetCurrentThreadId GetEnvironmentVariableW \
    GetLastError GetModuleHandleExW GetModuleHandleW GetProcAddress GetProcessHeap GetStdHandle GetSystemTimeAsFileTime GetSystemTimePreciseAsFileTime HeapAlloc HeapFree \
    HeapReAlloc InitializeSListHead IsDebuggerPresent IsProcessorFeaturePresent IsThreadAFiber LoadLibraryA MultiByteToWideChar QueryPerformanceCounter ReleaseMutex \
    RtlCaptureContext RtlLookupFunctionEntry RtlVirtualUnwind SetLastError SetUnhandledExceptionFilter UnhandledExceptionFilter WaitForSingleObject WaitForSingleObjectEx \
    WideCharToMultiByte WriteConsoleW lstrlenW NtQueryVolumeInformationFile NtWriteFile RtlNtStatusToDosError";
/// The C library in a DLL of its own.
const OF_C: &str = "free _cexit _configure_narrow_argv _crt_atexit _execute_onexit_table _initialize_narrow_environment _initialize_onexit_table _initterm _initterm_e \
    _register_onexit_function _seh_filter_dll wcslen _CxxThrowException __C_specific_handler __CxxFrameHandler3 __std_type_info_destroy_list memcmp memcpy memmove memset";
/// With `+crt-static` the C library lies in every macro and brings these, two of which open and list files.
const OF_STATIC_C: &str = "CreateFileW DeleteCriticalSection EncodePointer EnterCriticalSection ExitProcess FindClose FindFirstFileExW FindNextFileW FlsGetValue FlushFileBuffers \
    FreeEnvironmentStringsW FreeLibrary GetACP GetCPInfo GetCommandLineA GetCommandLineW GetEnvironmentStringsW GetFileType GetModuleFileNameW GetOEMCP GetStartupInfoW GetStringTypeW HeapSize \
    InitializeCriticalSectionAndSpinCount InitializeCriticalSectionEx InterlockedFlushSList IsValidCodePage LCMapStringW LeaveCriticalSection LoadLibraryExW RaiseException RtlPcToFileHeader \
    RtlUnwindEx SetFilePointerEx SetStdHandle TerminateProcess TlsAlloc TlsFree TlsGetValue TlsSetValue VirtualProtect WriteFile";

/// Is there nothing in the table that is not known to be harmless? Names nobody has seen, libraries nobody has seen and a second table that is
/// read later mean no.
fn can_only_compute(i: &Imports) -> bool {
    let is_c = |l: &str| l.starts_with("vcruntime140") || l.starts_with("api-ms-win-crt-");
    let own_c = !i.names.iter().any(|(l, _)| is_c(l));
    !i.delayed && !i.names.is_empty() && i.names.iter().all(|(l, n)| {
        let one_of = |list: &str| list.split_whitespace().any(|w| w == n);
        if is_c(l) { return l.starts_with("api-ms-win-crt-math-") || one_of(OF_C); }
        (["kernel32.dll", "ntdll.dll", "bcryptprimitives.dll"].contains(&l.as_str()) || l.starts_with("api-ms-win-core-synch-")) && (one_of(HARMLESS) || own_c && one_of(OF_STATIC_C))
    })
}

/// Could the macro find other functions by their name, with `LoadLibraryA` and `GetProcAddress`? Then the names stand in it as texts. With the C
/// library inside they always do, so there only the names of libraries are looked at. A name put together at run time is not noticed.
fn finds_more(i: &Imports, data: &[u8], dll: &Path) -> bool {
    const FILES: [&str; 9] = ["fopen", "CreateFile", "OpenFile", "FindFirst", "CreateProcess", "ShellExec", "WinExec", "GetFileAttr", "WSASocket"];
    const LIBRARIES: [&str; 6] = ["kernel32", "ntdll", "vcruntime140", "vcruntime140_1", "bcryptprimitives", "dbghelp"];
    let own = dll.file_stem().unwrap_or_default().to_string_lossy().to_lowercase();
    let own_c = i.names.iter().any(|(_, n)| n == "CreateFileW");
    !own_c && FILES.iter().any(|w| memchr::memmem::find(data, w.as_bytes()).is_some())
        || [&b".dll"[..], b".DLL"].iter().any(|end| memchr::memmem::find_iter(data, end).any(|at| {
            let name: Vec<u8> = data[..at].iter().rev().take_while(|c| c.is_ascii_alphanumeric() || b"-_.".contains(c)).take(120).map(u8::to_ascii_lowercase).collect();
            let name: String = name.into_iter().rev().map(char::from).collect();
            // Texts lie side by side without a gap, so another one can stand before it.
            !(name.is_empty() || name.contains("api-ms-win-") || own_c && name.contains("ext-ms-") || !own.is_empty() && name.ends_with(&own) || LIBRARIES.iter().any(|l| name.ends_with(l)))
        }))
}

fn starts_programs(name: &str) -> bool {
    ["CreateProcess", "NtCreateUserProcess", "ShellExecute", "WinExec", "_spawn", "_wspawn", "_exec", "_wexec", "_popen", "_wpopen", "_wsystem"].iter().any(|p| name.starts_with(p)) && !name.starts_with("_execute_") || name == "system"
}

/// Is this a macro for Linux that can start no program? What it asks for stands in it by name, but not from which library, so only libraries count
/// that are known. Whether it can open a file is another question (`calls.rs`).
fn starts_nothing(data: &[u8]) -> bool {
    use object::{Object, ObjectSymbol, read::elf::ElfFile64};
    const STARTS: [&str; 9] = ["fork", "vfork", "clone", "exec", "fexec", "posix_spawn", "popen", "system", "wordexp"];
    let Ok(file) = ElfFile64::<object::Endianness>::parse(data) else { return false };
    let mut names = file.dynamic_symbols().filter(|s| s.is_undefined()).map(|s| s.name());
    let is_harmless = |n: &str| { let n = n.trim_start_matches('_'); !STARTS.iter().any(|s| n.starts_with(s)) && !["dlopen", "dlmopen", "libc_fork", "libc_system"].contains(&n) };
    // One without a single name is none that rustc has made.
    file.dynamic_symbols().any(|s| s.is_undefined()) && names.all(|n| n.is_ok_and(is_harmless))
}

/// Another library could do anything when the system loads it.
fn has_known_libraries(data: &[u8]) -> bool {
    const KNOWN: [&str; 9] = ["libc.", "libm.", "libgcc_s.", "libpthread.", "libdl.", "librt.", "libutil.", "ld-linux", "ld-musl"];
    object::read::elf::ElfFile64::parse(data).ok().and_then(|f| needed(&f)).is_some_and(|l| l.iter().all(|l| KNOWN.iter().any(|k| l.starts_with(k))))
}

/// The libraries that the system loads together with this one.
fn needed(file: &object::read::elf::ElfFile64<'_>) -> Option<Vec<String>> {
    use object::read::elf::{Dyn, FileHeader, SectionHeader};
    let (e, data, sections) = (file.endian(), file.data(), file.elf_section_table());
    let (table, strings) = file.elf_header().section_headers(e, data).ok()?.iter().find_map(|s| s.dynamic(e, data).ok().flatten())?;
    let strings = sections.strings(e, data, strings).ok()?;
    table.iter().filter(|d| d.d_tag(e) == u64::from(object::elf::DT_NEEDED)).map(|d| Some(String::from_utf8_lossy(d.string(e, strings).ok()?).into_owned())).collect()
}

/// Can a macro of this call make something of the name of the project's folder, a number for example, that nobody finds in the result?
pub fn makes_something_of_the_folder() -> Option<&'static str> { Macros::of_call().folder.first().map(String::as_str) }

/// `.git`, `../.git/HEAD`, but not `https://a.b/c.git`.
fn is_in_git(text: &str) -> bool { text.split(['/', '\\']).any(|p| p == ".git") }

/// What tells the commit: HEAD, the branch it names, the index, which git compares the files with, and the tags. `.git` as a whole is another
/// one in every checkout and after every commit, so it never counts, and these only when the macro or the source holds the text `.git`. In a second worktree `.git` is a file that names the folder.
fn commit(package: &Path) -> Vec<PathBuf> {
    let Some(git) = package.ancestors().map(|a| a.join(".git")).find(|g| g.exists()) else { return Vec::new() };
    let git = match fs::read_to_string(&git) { Ok(t) => git.with_file_name(t.trim().strip_prefix("gitdir:").unwrap_or_default().trim()), Err(_) => git };
    let common = fs::read_to_string(git.join("commondir")).map_or_else(|_| git.clone(), |c| git.join(c.trim()));
    let mut l = vec![git.join("HEAD"), git.join("index"), common.join("packed-refs"), common.join("refs").join("tags")];
    if let Some(name) = fs::read_to_string(git.join("HEAD")).ok().as_deref().and_then(|h| h.trim().strip_prefix("ref: ")) { l.push(common.join(name)); }
    l
}

/// Could this text name a file that is not there yet? Its last part has an ending.
fn could_be_a_file(text: &str) -> bool {
    let last = text.rsplit(['/', '\\']).next().unwrap_or_default();
    !text.contains([' ', ':', '@', '+', '$', '{', '}']) && last.rsplit_once('.').is_some_and(|(n, e)| !n.trim_matches('.').is_empty() && e.len() < 9 && e.starts_with(|c: char| c.is_ascii_alphabetic()) && e.chars().all(|c| c.is_ascii_alphanumeric()))
}

/// Files and folders outside of the project that a text in these files, in a setting or in the source of a macro names:
/// `migrate!("../migrations")`, `schema_path = "../schema.json"`. A macro gets every path from the code it is given, or from a setting, or it
/// knows the name itself. A file that is not there yet counts too, because a macro may take something else as long as it is missing.
pub fn named<'a>(files: impl IntoIterator<Item = &'a Path>) -> Vec<String> {
    let Some(w) = Workspace::of_call() else { return Vec::new() };
    let files: Vec<&Path> = files.into_iter().collect();
    // `var!("HOME")`
    let read: Vec<Option<std::sync::Arc<Texts>>> = state::for_each(&files, |f| Texts::of(f));
    let variables: BTreeSet<String> = read.iter().flatten().flat_map(|t| &t.variables).map(|n| format!("{VARIABLE}{n}")).collect();
    if Macros::of_call().reads != Reads::Everything { return variables.into_iter().collect(); }
    let (package, top) = (w.package.clone(), w.top.clone());
    let mut l = Named { of: w, found: BTreeSet::new(), missing: BTreeSet::new(), lists: BTreeMap::new() };
    let mut git = Macros::of_call().git;
    for (f, read) in files.into_iter().zip(read) {
        let Some(read) = read else { continue };
        let beside = std::path::absolute(f).ok().and_then(|f| f.parent().map(Path::to_owned)).unwrap_or_default();
        for t in &read.texts { git |= is_in_git(t); l.look(t, &[&package, &top, &beside], t.contains(".."), false); }
    }
    // Tauri takes the folder with the pages of an app from `tauri.conf.json`. A setting can also be written without quotes.
    for dir in BTreeSet::from([&package, &top]) {
        for e in fs::read_dir(dir).into_iter().flatten().filter_map(Result::ok) {
            let name = e.file_name().to_string_lossy().into_owned();
            if !is_setting(&name) || e.metadata().is_ok_and(|m| m.len() > BIGGEST_SETTING) { continue; }
            let Ok(mut text) = fs::read_to_string(e.path()) else { continue };
            // Cargo's own file names the packages beside this one. Only what it holds for others counts: rust-i18n finds its folder there.
            if name == "Cargo.toml" { text = metadata(&text); }
            let words = text.split(|c: char| c.is_whitespace() || "\"',;=[]{}()<>".contains(c)).filter(|w| is_name(w));
            for t in texts(&text).chain(words).collect::<BTreeSet<_>>() { l.look(t, &[&package, &top], t.contains(".."), false); }
        }
    }
    for (s, t) in Macros::of_call().sources.iter().flat_map(|s| s.texts.iter().map(move |t| (s, t))) {
        // What a macro from the registry finds beside its own source never changes.
        if s.fixed { l.look(t, &[&package, &top], t.contains(".."), true); } else { l.look(t, &[&package, &top], t.contains(".."), false); l.look(t, &[&s.folder, &s.package], true, false); }
    }
    if git { l.found.extend(commit(&package).into_iter().map(|f| f.to_string_lossy().into_owned())); }
    l.found.into_iter().chain(l.missing).chain(variables).collect()
}

/// The texts below `[package.metadata]`, each between quotes.
fn metadata(cargo: &str) -> String {
    fn add(i: &toml_edit::Item, out: &mut String) {
        if let Some(s) = i.as_str() { out.push_str(&format!("\"{s}\"\n")); }
        else if let Some(t) = i.as_table_like() { for (_, v) in t.iter() { add(v, out); } }
        else if let Some(l) = i.as_array() { for v in l { add(&toml_edit::Item::Value(v.clone()), out); } }
    }
    let mut out = String::new();
    if let Ok(d) = cargo.parse::<toml_edit::DocumentMut>() && let Some(m) = d.get("package").and_then(|p| p.get("metadata")) { add(m, &mut out); }
    out
}

/// Bytes. A setting that a person writes is smaller; lists that a program writes are not.
const BIGGEST_SETTING: u64 = 1 << 20;

/// Files that are not there yet and that are noted for one crate.
const MOST_MISSING: usize = 500;

struct Named {
    of: Workspace,
    found: BTreeSet<String>,
    missing: BTreeSet<String>,
    /// What lies in a folder, in small letters. Most texts are no files, and asking for each takes long.
    lists: BTreeMap<PathBuf, BTreeSet<String>>,
}

impl Named {
    /// `note`: also when it is missing. `only_files`: a word such as `../src` or `../assets` in a macro that everybody uses says nothing about the
    /// folder of that name here.
    fn look(&mut self, text: &str, bases: &[&PathBuf], note: bool, only_files: bool) {
        // `include_dir!("$CARGO_MANIFEST_DIR/../pages")`: the macro puts the folder in, and the package is one of the folders to look in.
        let text = text.replace("\\\\", "\\").replace("${CARGO_MANIFEST_DIR}", ".").replace("$CARGO_MANIFEST_DIR", ".");
        // `concat!(env!("CARGO_MANIFEST_DIR"), "/../number.txt")`
        let bare = text.trim_start_matches(['/', '\\']);
        for t in [Some(text.as_str()), Some(bare).filter(|b| b.len() < text.len() && b.len() > 2)].into_iter().flatten() {
            let first = t.split(['/', '\\']).next().unwrap_or_default();
            for base in bases {
                let list = || fs::read_dir(base).into_iter().flatten().filter_map(Result::ok).map(|e| e.file_name().to_string_lossy().to_lowercase()).collect();
                let possible = matches!(first, "" | "." | "..") || first.contains(':') || self.lists.entry((*base).clone()).or_insert_with(list).contains(&first.to_lowercase());
                if !possible && !note { continue; }
                let Ok(p) = std::path::absolute(base.join(t)) else { continue };
                // These never count as a whole, and what holds the project itself is no answer.
                // A folder in another package counts with its Rust source when somebody names it.
                if self.of.holds(&p) && !(possible && p.is_dir() && self.of.is_in_another(&p)) || self.of.package.starts_with(&p) || self.of.top.starts_with(&p) || p.file_name().is_some_and(|n| n == ".git" || n == "target" || n == "node_modules") { continue; }
                if possible && let Ok(m) = fs::metadata(&p) {
                    if !(only_files && m.is_dir()) { self.found.insert(p.to_string_lossy().into_owned()); }
                } else if note && self.missing.len() < MOST_MISSING && could_be_a_file(t) { self.missing.insert(p.to_string_lossy().into_owned()); }
            }
        }
    }
}

/// The files, and the variables with their values. `None`: too many, or nobody knows, because a macro starts programs.
fn all(named_there: Option<&[String]>) -> Option<(Found, Vec<String>)> {
    let _t = state::timed("look around", "");
    let (w, macros, mut l) = (Workspace::of_call()?, Macros::of_call(), Vec::new());
    let stamped = |p: PathBuf| { let s = state::stamp(&p); (p, s) };
    // Every macro can read variables.
    let (watched, variables) = watched();
    let variables = variables.into_iter().map(|n| { let v = std::env::var(&n); format!("{n}={v:?}") }).collect();
    match macros.reads {
        Reads::Nothing => return Some((l, variables)),
        Reads::Cargo | Reads::Package => {
            if macros.reads == Reads::Package { w.everything(&w.package, false, &mut l)?; }
            l.extend([&w.package, &w.top].into_iter().flat_map(|d| [d.join("Cargo.toml"), d.join("Cargo.toml.orig")]).map(stamped));
            l.sort();
            l.dedup();
            return Some((l, variables));
        }
        Reads::Everything => {}
    }
    if macros.starts { return None; }
    if !w.package.starts_with(&w.top) { w.everything(&w.package, false, &mut l)?; }
    w.everything(&w.top, false, &mut l)?;
    let found;
    let names = if let Some(n) = named_there { n } else {
        found = named(l.iter().map(|f| f.0.as_path()).filter(|f| f.starts_with(&w.package) && f.extension().is_some_and(|e| e == "rs")));
        &found
    };
    // Below a folder that is named, no source is left out. What a build script makes lies in cargo's output, and nobody lists it.
    let named_ones = Workspace { package: w.package.clone(), top: w.top.clone(), top_is_package: false, members: Vec::new(), excluded: Vec::new(), named: Vec::new() };
    for p in names.iter().filter(|n| !n.starts_with(VARIABLE)).map(PathBuf::from).chain(std::env::var_os("OUT_DIR").map(PathBuf::from)).chain(watched.into_iter().filter(|w| w.file_name().is_none_or(|n| n != ".git"))) {
        if p.is_dir() { named_ones.everything(&p, false, &mut l)?; } else { l.push(stamped(p)); }
    }
    l.sort();
    l.dedup();
    Some((l, variables))
}

/// For the same folder: the environment, and sizes and times of all these files but the ones in `known`, which are compared by themselves. `None`: too many, or
/// one was written after `start`, while the compiler ran. `named`: see [`named`], remembered from the last time.
pub fn here<'a>(known: impl IntoIterator<Item = &'a String>, named: &[String], start: u128) -> Option<String> {
    let base = std::env::current_dir().ok()?;
    let known: BTreeSet<String> = known.into_iter().map(|k| crate::wrapper::plain_path(&base.join(k).to_string_lossy())).collect();
    let (files, mut parts) = all(Some(named))?;
    // Nobody hears of a variable that a macro reads.
    let asked = |n: &str| Macros::of_call().variables.contains(n) || named.iter().any(|m| m.strip_prefix(VARIABLE) == Some(n));
    parts.push(crate::cold::environment_without(&|k| OF_THE_SHELL.iter().any(|n| n.eq_ignore_ascii_case(k) && !asked(n))));
    for (f, s) in files {
        if known.contains(&crate::wrapper::plain_path(&f.to_string_lossy())) { continue; }
        if s.is_some_and(|s| s.1 >= start) { return None; }
        parts.push(format!("{} {s:?}", f.display()));
    }
    Some(hash(&parts))
}

/// For another checkout: the content of all these files. Their hashes are remembered in `memory` by size and time, because one package can
/// hold gigabytes of pictures. `leave` takes the project's folder out of a name.
pub fn anywhere(memory: &Path, leave: &dyn Fn(String) -> String) -> Option<String> { content(all(None)?, memory, leave) }

/// The same when nothing of it was written since `start` ([`quiet_since`]). To find the files takes longer than everything else, so it is
/// done once for both questions.
pub fn anywhere_quiet(memory: &Path, leave: &dyn Fn(String) -> String, start: u128) -> Option<String> {
    let found = all(None)?;
    if !quiet(&found.0, start) { return None; }
    content(found, memory, leave)
}

fn content((files, names): (Found, Vec<String>), memory: &Path, leave: &dyn Fn(String) -> String) -> Option<String> {
    let mut parts: Vec<String> = names.into_iter().map(leave).collect();
    // One list for all crates of the project, because they look at nearly the same files.
    let memory = memory.join(format!("{}.files", &hash(&[std::env::current_dir().ok()?.to_string_lossy().into_owned()])[..32]));
    let old: BTreeMap<String, FileId> = fs::read(&memory).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
    let mut new = if old.len() < 2 * MOST { old.clone() } else { BTreeMap::new() };
    for (f, s) in files {
        let name = f.to_string_lossy().into_owned();
        let known = old.get(&name).filter(|o| s == Some((o.size, o.time))).cloned();
        let Some(id) = known.or_else(|| Some(FileId { size: s?.0, time: s?.1, hash: state::hash_file(&f)? })) else { parts.push(format!("{} missing", leave(name))); continue };
        parts.push(format!("{} {}", leave(name.clone()), id.hash));
        new.insert(name, id);
    }
    if new != old { let _ = memory.parent().map(fs::create_dir_all).transpose().and_then(|_| state::write_atomic(&memory, &serde_json::to_vec(&new)?)); }
    Some(hash(&parts))
}

/// Was one of these files written at `start` or later?
pub fn written_since(start: u128) -> bool { all(None).is_none_or(|(files, _)| files.iter().any(|(_, s)| s.is_some_and(|s| s.1 >= start))) }

/// Was nothing of all this written, moved here, added or removed since `start`, when the compiler began? For a caller who did not look at it
/// before. A folder tells of files that came or went. Who writes other files there meanwhile only makes that nothing is kept this time.
pub fn quiet_since(start: u128) -> bool { all(None).is_some_and(|(files, _)| quiet(&files, start)) }

fn quiet(files: &Found, start: u128) -> bool {
    let nanos = |t: std::io::Result<std::time::SystemTime>| t.ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_nanos());
    let folders: BTreeSet<&Path> = files.iter().filter_map(|f| f.0.parent()).collect();
    files.iter().all(|(_, s)| s.is_none_or(|s| s.1 < start)) && state::for_each(files, |(f, _)| ravust_os::change_time(f).is_none_or(|t| t < start)).into_iter().all(|q| q) && folders.into_iter().all(|d| fs::metadata(d).is_ok_and(|m| nanos(m.modified()) < start) || !d.exists())
}

fn hash(parts: &[String]) -> String {
    let mut h = blake3::Hasher::new();
    for p in parts { h.update(&(p.len() as u64).to_le_bytes()).update(p.as_bytes()); }
    h.finalize().to_hex().to_string()
}

/// Does the source use this variable only for the name of a file to include? Then a value with the project's folder in it says nothing about
/// the result. Any other use can: `env!("CARGO_MANIFEST_DIR").len()`.
pub fn names_files_only<'a>(variable: &str, sources: impl IntoIterator<Item = &'a str>) -> bool {
    let (mut all, mut safe) = (0, 0);
    for s in sources {
        let s: String = s.chars().filter(|c| !c.is_whitespace()).collect();
        all += s.matches(variable).count();
        for m in ["include!(concat!(env!(\"", "include_str!(concat!(env!(\"", "include_bytes!(concat!(env!(\""] { safe += s.matches(&format!("{m}{variable}\")")).count(); }
    }
    all > 0 && all == safe
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_that_only_names_files() {
        let only = |s: &str| names_files_only("OUT_DIR", [s]);
        assert!(only("include!( concat!(env!(\"OUT_DIR\"), \"/a.rs\"));"));
        assert!(!only("include!(concat!(env!(\"OUT_DIR\"), \"/a.rs\")); const N: usize = env!(\"OUT_DIR\").len();"));
        assert!(!only("macros::made!()"));
        assert!(!only("include!(concat!(env!(\"OUT_DIR\"), \"/a.rs\")); pub const D: Option<&str> = option_env!(\"OUT_DIR\");"));
    }

    /// `MACROS`: a folder with macros and cargo's lists beside them, at any depth. `PACKAGE` and `TOP`: a crate and its project.
    #[test]
    #[ignore = "only for measuring"]
    fn how_long_macros_take() {
        fn walk(d: &Path, all: &mut Vec<PathBuf>) { for e in fs::read_dir(d).into_iter().flatten().filter_map(Result::ok).map(|e| e.path()) { if e.is_dir() { walk(&e, all); } else if e.extension().is_some_and(|x| x == "dll") && e.with_extension("d").is_file() && is_unknown(&e) { all.push(e); } } }
        let of = |n: &str| PathBuf::from(std::env::var_os(n).unwrap_or_default());
        let mut files = Vec::new();
        walk(&of("MACROS"), &mut files);
        let memory = std::env::temp_dir().join(format!("macros-{}", std::process::id()));
        let whole = files.clone();
        for (what, less) in [("first", 0), ("remembered", 0), ("another set of them", 1), ("another set of them", 2), ("remembered", 2)] {
            files = whole[..whole.len().saturating_sub(less)].to_vec();
            let t = std::time::Instant::now();
            let m = Macros::of(&files, Some(&memory));
            let read = t.elapsed();
            println!("{what}: {} macros read in {read:?}, {} texts, {:?}, start programs: {}, bound to the folder by {:?}", files.len(), m.sources.iter().map(|s| s.texts.len()).sum::<usize>(), m.reads, m.starts, m.folder);
            if m.reads == Reads::Everything { for f in &files { let one = Macros::of(std::slice::from_ref(f), None); if one.reads == Reads::Everything { println!("  everything: {}", f.display()); } } }
        }
        let _ = fs::remove_dir_all(memory);
    }

    /// A path that stands in the source of a macro names a file it may read, wherever that lies. Without the list nobody would look at it.
    #[test]
    fn sources_of_a_macro_are_found() {
        let dir = std::env::temp_dir().join(format!("macros-list-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("m.rs"), "const T: &str = \"../far/one.txt\";").unwrap();
        fs::write(dir.join("m-01.d"), format!("m-01.d: {0}\n\n{0}:\n", dir.join("m.rs").display())).unwrap();
        for name in ["m-01.dll", "libm-01.so", "libm-01.dylib"] {
            fs::write(dir.join(name), "").unwrap();
            let m = Macros::of(&[dir.join(name)], None);
            assert!(m.sources.iter().any(|s| s.texts.iter().any(|t| t.contains("far/one.txt"))), "{name}: {}", serde_json::to_string(&m).unwrap());
        }
        fs::remove_dir_all(dir).unwrap();
    }

    /// What each macro says is remembered by itself and put together for every crate. It has to be what a reading of all of them gives.
    #[test]
    fn macros_remembered_one_by_one() {
        let dir = std::env::temp_dir().join(format!("macros-one-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let mut files = Vec::new();
        for (name, text, asks) in [("one", "\"../one.txt\"", true), ("two", "\"../two.txt\"", false), ("three", "\"three.json\"", true)] {
            fs::create_dir_all(dir.join("src")).unwrap();
            let (dll, source) = (dir.join(format!("{name}-0123456789abcdef.dll")), dir.join("src").join(format!("{name}.rs")));
            fs::write(&source, format!("const T: &str = {text};")).unwrap();
            fs::write(&dll, if asks { FOLDER_VARIABLE } else { "" }).unwrap();
            // Not one that is being written.
            fs::File::options().write(true).open(&dll).unwrap().set_modified(std::time::SystemTime::now() - std::time::Duration::from_secs(60)).unwrap();
            fs::write(dll.with_extension("d"), format!("{}: {1}\n\n{1}:\n", dll.display(), source.display())).unwrap();
            files.push(dll);
        }
        let memory = dir.join("memory");
        let say = |m: &Macros| serde_json::to_string(m).unwrap();
        for set in [&files[..1], &files[1..], &files[..], &files[..], &files[..2]] {
            let mut read = Macros::default();
            for f in set { read.add(f); }
            assert!(read.sources.iter().any(|s| !s.texts.is_empty()));
            assert_eq!(say(&Macros::of(set, Some(&memory))), say(&read));
        }
        assert_eq!(Macros::of(&files, Some(&memory)).folder.len(), 2);
        // A macro that was compiled again is read again.
        fs::write(dir.join("src/two.rs"), "const T: &str = \"../other.txt\";").unwrap();
        fs::write(&files[1], format!("new {FOLDER_VARIABLE}")).unwrap();
        fs::File::options().write(true).open(&files[1]).unwrap().set_modified(std::time::SystemTime::now() - std::time::Duration::from_secs(60)).unwrap();
        let now = Macros::of(&files, Some(&memory));
        assert!(now.folder.len() == 3 && say(&now).contains("../other.txt") && !say(&now).contains("../two.txt"));
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn members_of_a_project() {
        for (p, path, is) in [("crates/*", "crates/a", true), ("crates/*", "crates/a/b", false), ("a", "a", true), ("**/plugin-?", "x/y/plugin-1", true), ("cr*s/b", "crates/b", true), ("*", "a", true), ("*", "a/templates/b", false)] { assert_eq!(fits(&parts(p), &parts(path)), is, "{p} {path}"); }
    }

    #[test]
    fn tables_that_cannot_be_read() {
        // This program itself opens files and starts others.
        let own = fs::read(std::env::current_exe().unwrap()).unwrap();
        if cfg!(windows) { let i = imports(&own).unwrap(); assert!(!can_only_compute(&i) && i.names.iter().any(|(_, n)| n == "GetFullPathNameW") && i.names.iter().any(|(_, n)| starts_programs(n))); }
        for d in [&b""[..], b"MZ", &own[..own.len().min(4096)], &[0xff; 4096]] { assert!(imports(d).is_none_or(|i| !can_only_compute(&i))); }
        let table = |l: &str, n: &str, delayed| Imports { names: vec![(l.to_owned(), n.to_owned())], delayed };
        for (i, is) in [(table("kernel32.dll", "HeapAlloc", false), true), (table("kernel32.dll", "HeapAlloc", true), false), (table("other.dll", "HeapAlloc", false), false), (table("kernel32.dll", "LoadLibraryW", false), false), (table("kernel32.dll", "CreateFileW", false), true)] { assert_eq!(can_only_compute(&i), is, "{:?}", i.names); }
        // With the C library in a DLL of its own nothing but the macro itself can want to open a file.
        let mut i = table("kernel32.dll", "CreateFileW", false);
        i.names.push(("vcruntime140.dll".to_owned(), "memcpy".to_owned()));
        assert!(!can_only_compute(&i));
    }

    #[test]
    fn texts_in_git() {
        for (t, is) in [(".git", true), ("../.git/HEAD", true), ("https://a.b/c.git", false), (".gitignore", false)] { assert_eq!(is_in_git(t), is, "{t}"); }
    }

    #[test]
    fn texts_that_could_be_files() {
        for (t, is) in [("../x.txt", true), ("schema.json", true), ("..", false), ("1.0.0", false), (".env", false), ("a/b", false), ("say this. now", false)] { assert_eq!(could_be_a_file(t), is, "{t}"); }
    }

    #[test]
    fn a_macro_is_known_by_the_name_of_its_file() {
        for (f, unknown) in [("a/serde_derive-0123456789abcdef.dll", false), ("a/sqlx_macros-0123456789abcdef.dll", true), ("a/libserde_derive-01.so", false), ("a/libbase-01.rlib", false)] { assert_eq!(is_unknown(Path::new(f)), unknown, "{f}"); }
    }
}
