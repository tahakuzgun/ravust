//! One rustc call for a dependency.

use crate::name::NAME;
pub mod program;

use super::later::{self, Later};
use super::{everywhere, log, shared, store};
use crate::state::{hash_file, identify, stamp};
use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsString;
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::UNIX_EPOCH;

/// Lies beside the output folder of a build script's run and names the kept folder with the same content.
pub use super::behind::SAME_AS;
/// The program for the place of a build script (`stand_in.rs`). Empty when it could not be made.
const STAND_IN: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/stand_in.exe"));

#[derive(Clone, Default)]
struct Unit {
    args: Vec<String>,
    /// The arguments without what differs from one target folder to the next.
    key: Vec<String>,
    name: String,
    kind: String,
    out: PathBuf,
    extra: String,
    externs: Vec<(String, PathBuf)>,
    dep_dirs: Vec<PathBuf>,
    /// Every folder in which the call lets rustc and the linker look for libraries.
    search: Vec<PathBuf>,
    /// Files that the call hands to the linker itself. Their content counts.
    handed: Vec<PathBuf>,
    whose: Whose,
    /// A program or test of the project. Only its objects are kept (`program.rs`).
    program: bool,
    /// The compiler puts the code of the libraries into the program itself.
    lto: bool,
    /// `cargo check`: only metadata is made and nothing is linked, whatever kind of crate it is.
    check: bool,
    /// What a macro was made from, in names that are the same on every computer. A linker writes other bytes on each.
    made_from: Option<String>,
}

/// Stands for the kind of crate in what is noted about a check.
const CHECK: &str = "check";

/// Where a crate comes from decides what its folder means.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Whose {
    /// A package from a registry: its folder is the same for every project.
    #[default]
    Package,
    /// A crate of the project. Compiled where cargo wants it, and used in every checkout that holds the same files.
    Own,
}

/// Stand for the project's folder and for the folder of this profile's output in what is shared between checkouts.
const OWN: &str = concat!("/", name!(), "-project");
const PROFILE: &str = concat!("/", name!(), "-profile");

/// The kept twin of a path below a build script's output folder.
fn twin(path: &Path) -> Option<PathBuf> {
    let (out, kept) = twin_folder(path)?;
    path.strip_prefix(out).map(|r| if r.as_os_str().is_empty() { kept.clone() } else { kept.join(r) }).ok()
}

/// The output folder that a path lies in, and its kept twin. The mark beside the folder says which one, and what was in the folder then: a
/// script that runs without this tool writes other files there and knows of no mark.
pub fn twin_folder(path: &Path) -> Option<(&Path, PathBuf)> {
    // One call asks for the same few folders again and again.
    static KNOWN: std::sync::Mutex<BTreeMap<PathBuf, Option<PathBuf>>> = std::sync::Mutex::new(BTreeMap::new());
    let out = path.ancestors().take(8).filter(|p| p.file_name().is_some_and(|n| n == "out")).find(|p| p.with_file_name(SAME_AS).is_file())?;
    let look = || {
        let text = fs::read_to_string(out.with_file_name(SAME_AS)).ok()?;
        let (kept, list) = text.split_once('\n')?;
        (Path::new(kept).is_dir() && list_of(out).is_some_and(|l| l == list)).then(|| PathBuf::from(kept))
    };
    let kept = KNOWN.lock().ok()?.entry(out.to_owned()).or_insert_with(look).clone()?;
    Some((out, kept))
}

/// Name, size and time of every file below a folder, in one hash.
pub fn list_of(dir: &Path) -> Option<String> {
    fn walk(dir: &Path, out: &mut Vec<String>) -> Option<()> {
        for e in fs::read_dir(dir).ok()? {
            let e = e.ok()?;
            let m = e.metadata().ok()?;
            if m.is_dir() { out.push(format!("{}\\", e.path().display())); walk(&e.path(), out)?; } else { out.push(format!("{} {} {:?}", e.path().display(), m.len(), m.modified().ok()?)); }
        }
        Some(())
    }
    let mut l = Vec::new();
    walk(dir, &mut l)?;
    l.sort();
    Some(store::hash(&l.iter().map(String::as_str).collect::<Vec<_>>()))
}

impl Unit {
    /// `None` for calls this module leaves alone.
    fn parse(raw: &[OsString], whose: Whose, program: bool) -> Option<Self> {
        let mut args = Vec::new();
        for a in raw {
            let a = a.to_str()?;
            if let Some(file) = a.strip_prefix('@') { args.extend(fs::read_to_string(file).ok()?.lines().map(str::to_owned)); } else { args.push(a.to_owned()); }
        }
        let mut u = Self { whose, program, ..Self::default() };
        let mut test = false;
        let mut linked_with = false;
        let mut from_outside: Vec<(usize, PathBuf)> = Vec::new();
        let mut i = 0;
        while i < args.len() {
            // `-C x`, `-Cx`, `--flag x` and `--flag=x` become a pair.
            let a = args[i].clone();
            let (flag, value, step) = if a == "-C" || a == "-L" || a == "-l" || a == "-Z" || a == "-A" || a == "-W" || a == "-D" || a == "-F" { (a.clone(), args.get(i + 1)?.clone(), 2) }
                else if a.len() > 2 && matches!(&a[..2], "-C" | "-L" | "-l" | "-Z") { (a[..2].to_owned(), a[2..].to_owned(), 1) }
                else if let Some((f, v)) = a.split_once('=').filter(|(f, _)| f.starts_with("--")) { (f.to_owned(), v.to_owned(), 1) }
                else if matches!(a.as_str(), "--crate-name" | "--crate-type" | "--emit" | "--out-dir" | "--extern" | "--edition" | "--cfg" | "--check-cfg" | "--target" | "--cap-lints" | "--error-format" | "--json" | "--codegen" | "--color" | "--diagnostic-width" | "--remap-path-prefix" | "--sysroot") { (a.clone(), args.get(i + 1)?.clone(), 2) }
                else { (a.clone(), String::new(), 1) };
            i += step;
            match flag.as_str() {
                "--crate-name" => u.name = value.clone(),
                "--crate-type" => { if !u.kind.is_empty() { return None; } u.kind = value.clone(); }
                "--out-dir" => { u.out = value.into(); continue; }
                "--emit" => if value.split(',').any(|e| !matches!(e, "dep-info" | "metadata" | "link")) || !value.contains("dep-info") { return None; } else if !value.contains("link") { if program || !value.contains("metadata") { return None; } u.check = true; },
                "--extern" => if let Some((n, p)) = value.split_once('=') { u.externs.push((n.to_owned(), p.into())); u.args.extend([flag, value.clone()]); continue; },
                "-L" => {
                    let (kind, dir) = value.split_once('=').unwrap_or(("all", &value));
                    u.search.push(dir.into());
                    if kind == "dependency" { u.dep_dirs.push(dir.into()); u.args.extend([flag, value.clone()]); continue; }
                    // The twin's name contains the identity of its content. Any other folder counts by path and files.
                    let dir = PathBuf::from(dir);
                    let (dir, files) = match twin(&dir) { Some(t) => (t, String::new()), None => { from_outside.push((u.key.len() + 2, dir.clone())); (dir, String::new()) } };
                    u.search.push(dir.clone());
                    let value = format!("{kind}={}", dir.to_str()?);
                    u.key.extend([flag.clone(), value.clone(), files]);
                    u.args.extend([flag, value]);
                    continue;
                }
                "-C" | "--codegen" => {
                    if let Some(v) = value.strip_prefix("extra-filename=") { u.extra = v.to_owned(); }
                    // Where rustc keeps what it needs for the next compilation says nothing about the result.
                    if value.starts_with("incremental=") && whose != Whose::Package { u.key.push("incremental".into()); u.args.extend([flag, value]); continue; }
                    if ["incremental", "save-temps", "profile-", "instrument-coverage"].iter().any(|p| value.starts_with(p)) { return None; }
                    u.lto |= value.starts_with("linker-plugin-lto") || value.starts_with("lto") && !matches!(value.as_str(), "lto=off" | "lto=no" | "lto=false" | "lto=n");
                    // A library is not linked. For the others a linker or a file by name would have to be looked at.
                    let named = value.starts_with("linker=") && value != "linker=rust-lld" || value.starts_with("link-arg") && value.contains(['/', '\\', '.']);
                    // `link-arg=/MANIFESTINPUT:<file>`: the file counts by its content.
                    let file = value.split_once('=').filter(|_| program && named && value.starts_with("link-arg=")).map(|(_, v)| Path::new(v.split_once(':').filter(|(f, _)| f.starts_with('/')).map_or(v, |(_, p)| p)));
                    let file = file.and_then(|f| { let h = hash_file(f)?; u.handed.push(f.into()); Some(h) });
                    match file { Some(h) => u.key.push(h), None => linked_with |= named && !(program && is_plain_flag(&value)) }
                }
                "--target" => if value.ends_with(".json") { return None; },
                "--test" => test = true,
                // It only makes rustc check its own state.
                "-Z" if value == "incremental-verify-ich" => { u.args.extend([flag, value]); continue; }
                "-o" | "--print" | "-" | "-Z" | "--sysroot" => return None,
                "--diagnostic-width" | "--color" => { u.args.extend([flag, value]); continue; }
                _ => {}
            }
            u.key.extend([flag.clone(), value]);
            u.args.extend(args[i - step..i].iter().cloned());
        }
        // The output folder may come after `-L`.
        for (at, dir) in from_outside { u.key[at] = libraries(&dir, &u.profile().join(crate::name::FOLDER).join(crate::state::NOTES)); }
        if u.check {
            matches!(u.kind.as_str(), "" | "bin" | "lib" | "rlib" | "proc-macro").then_some(())?;
            if u.kind.is_empty() && !test { return None; }
            CHECK.clone_into(&mut u.kind);
            return (!u.name.is_empty() && u.out.is_absolute()).then_some(u);
        }
        if test && !program { return None; }
        let is_script = u.kind == "bin" && u.name.starts_with("build_script_");
        if program { (whose == Whose::Own && (u.kind == "bin" || test && matches!(u.kind.as_str(), "" | "lib" | "rlib"))).then_some(())?; "bin".clone_into(&mut u.kind); }
        else { (matches!(u.kind.as_str(), "lib" | "rlib" | "proc-macro") || is_script).then_some(())?; }
        (!u.name.is_empty() && u.out.is_absolute() && !(linked_with && u.kind != "lib" && u.kind != "rlib")).then_some(u)
    }

    /// Name of the files without `lib` and ending.
    fn stem(&self) -> String { format!("{}{}", self.name, self.extra) }

    fn has_unknown_macros(&self) -> bool { crate::beside::reaches_macros(self.externs.iter().map(|e| e.1.as_path()), self.dep_dirs.iter().map(PathBuf::as_path)) }

    /// `target/debug` or `target/release`.
    fn profile(&self) -> &Path { self.out.ancestors().skip(1).take(4).find(|p| p.join("build").is_dir()).unwrap_or(&self.out) }

    fn is_linked(&self) -> bool { !self.program && (self.kind == "bin" || self.kind == "proc-macro") }

    /// Before version 1.100 cargo puts all libraries of a profile into one folder, `deps`, and what lies there when a macro is linked depends
    /// on what was faster. So every library notes the ones below it. `None` when one of them has no note, because somebody else made it.
    fn below(&self) -> Option<Vec<PathBuf>> {
        let mut all: BTreeSet<PathBuf> = BTreeSet::new();
        for (_, file) in &self.externs {
            all.insert(file.with_extension(if file.extension()? == "rmeta" { "rlib" } else { file.extension()?.to_str()? }));
            all.extend(fs::read_to_string(below_file(file)?).ok()?.lines().map(PathBuf::from));
        }
        Some(all.into_iter().collect())
    }

    /// Written before the compiler starts: the crates above begin before this one is finished.
    fn note_below(&self) {
        if self.kind == "bin" || self.check || self.out.file_name().is_none_or(|n| n != "deps") { return; }
        let file = self.out.join(format!("{}{}.below", self.name, self.extra));
        match self.below() {
            Some(l) => { let _ = fs::create_dir_all(&self.out).and_then(|()| crate::state::write_atomic(&file, l.iter().map(|p| p.to_string_lossy()).collect::<Vec<_>>().join("\n").as_bytes())); }
            None => { let _ = fs::remove_file(&file); }
        }
    }

    /// What a macro could read without telling (`beside.rs`), when the crate can reach one that may. `None`: too much to look at.
    fn read(&self, home: &Home) -> Option<Option<String>> {
        if self.whose == Whose::Package || !self.has_unknown_macros() { return Some(None); }
        crate::beside::anywhere(&store::root()?.join("make"), &|t| home.leave(t)).map(Some)
    }

    /// Lies beside a macro that was made with the words. Its metadata is compressed, so the file itself does not show them.
    fn words_file(&self) -> PathBuf { self.out.join(format!("{}{WITH_WORDS}", self.stem())) }

    /// Was the library that lies in cargo's folder now made with the words? `None`: there is none, and then cargo compiles all above it, too.
    fn had_words(&self) -> Option<bool> {
        if self.kind == "proc-macro" { return self.out.join(format!("{}{}{}", std::env::consts::DLL_PREFIX, self.stem(), std::env::consts::DLL_SUFFIX)).is_file().then(|| self.words_file().is_file()); }
        Some(everywhere::is_named_in(&fs::read(self.out.join(format!("lib{}.rmeta", self.stem()))).ok()?))
    }

    /// rustc shall write the words of `home` for the folders of this computer. A build script never leaves it, and it opens files.
    fn use_words(&mut self, home: &Home) {
        let is_macro = self.kind == "proc-macro";
        let without = !home.everywhere || self.is_script() || is_macro && std::env::current_dir().map_or(true, |d| everywhere::asks_for_its_file(&d));
        // Before the compiler starts. When it fails, the old macro stays, and that was made in the same way.
        if is_macro && self.whose == Whose::Package { let _ = if without { fs::remove_file(self.words_file()) } else { fs::create_dir_all(&self.out).and_then(|()| fs::write(self.words_file(), b"")) }; }
        if without { return; }
        // The last one that fits counts, and the longest come first.
        for (word, folder, _) in home.spelled.iter().rev() { self.args.push(format!("--remap-path-prefix={folder}={word}")); }
    }

    /// Does this result depend on something of this computer that no key can hold?
    fn is_local(&self) -> bool { self.is_linked() || self.is_native() || self.has_unknown_macros() }

    /// The word stands for whatever this processor can do.
    fn is_native(&self) -> bool { self.key.iter().any(|k| k == "target-cpu=native" || k == "tune-cpu=native") }

    /// Everything that enters the crate apart from the files its source names. `read`: see [`Self::read`].
    fn key(&mut self, rustc: &Path, home: &Home, read: Option<&str>) -> Option<String> {
        // What only this computer has.
        let mut mine = Vec::new();
        let here = std::env::current_dir().ok()?.to_str()?.to_owned();
        let mut parts = vec![store::FORMAT.to_owned(), if home.everywhere { everywhere::compiler(&store::root()?, rustc)? } else { store::compiler(rustc)? }, home.leave(here), format!("{:?}", self.whose)];
        if home.everywhere {
            // The compiler's content tells the systems apart already. Said aloud, because Windows and Linux may never take each other's results.
            parts.push(format!("{} {} {}", everywhere::FORMAT, std::env::consts::OS, std::env::consts::ARCH));
            if self.is_local() { mine.push(everywhere::computer(&store::root()?)?); }
        }
        parts.extend(self.key.iter().map(|k| home.leave(k.clone())));
        if let Some(read) = read {
            // If a macro puts the folder into the code, `bound` sees that.
            parts.push(read.to_owned());
            // It cannot see a number that was made of the folder's name. Then this result is good for this folder alone.
            if crate::beside::makes_something_of_the_folder().is_some() { parts.push(format!("{} {}", home.id(), std::env::var("CARGO_MANIFEST_DIR").unwrap_or_default())); }
            let env: Vec<String> = super::script::environment(None).into_iter().map(|(k, v)| format!("{k}={}", home.leave(v))).collect();
            super::script::note_variables(&format!("{}{} {}", self.name, self.extra, self.kind), &env);
            parts.extend(env);
        }
        for (name, path) in &self.externs {
            // A program is linked here, so only what the compiler reads of a library counts, and that is its metadata.
            let meta = path.with_extension("rmeta");
            let only = self.program && !self.lto;
            // Of a crate that is a DLL too, cargo asks for no metadata file. The library names the output folder for the debugger, so as a whole it is another one in every checkout.
            let inside = if only && !meta.is_file() && path.extension().is_some_and(|e| e == "rlib") { crate::objects::metadata_in(path) } else { None };
            parts.push(format!("{name} {}", match inside { Some(m) => blake3::hash(&m).to_hex().to_string(), None => id(if only && meta.is_file() { &meta } else { path })? }));
        }
        // The store may have come from another one.
        if self.is_native() { parts.push(std::env::var("PROCESSOR_IDENTIFIER").ok()?); }
        if self.is_linked() || self.program && self.lto {
            // The linker takes the machine code of every library below, not only of the direct ones.
            for d in &self.dep_dirs { parts.push(if d.file_name().is_some_and(|n| n == "deps") && let Some(l) = self.below() { by_content(&l)? } else { libraries_by_content(d)? }); }
            if home.everywhere { mine.push(store::tools()); } else { parts.push(store::tools()); }
        }
        if self.program { parts.push("program".into()); if !self.lto { parts.push(store::tools()); } }
        for (k, v) in variables() { parts.push(format!("{k}={}", home.leave(v))); }
        let hash = |parts: &[String]| store::hash(&parts.iter().map(String::as_str).collect::<Vec<_>>());
        // One that may read files, or is made for this processor, is known by its bytes only.
        self.made_from = (home.everywhere && self.kind == "proc-macro" && !self.is_native() && !self.has_unknown_macros()).then(|| hash(&parts));
        parts.extend(mine);
        Some(hash(&parts))
    }

    /// Notes for the crates above what a macro was made from. They ask for that instead of its bytes ([`id`]), so they have the same key on every
    /// computer. Not for one that holds something of this computer (`bound`).
    fn note_made_from(&self, made: &store::Made) {
        let Some(from) = self.made_from.as_ref().filter(|_| !made.bound) else { return };
        let mut parts = vec!["made from".to_owned(), from.clone()];
        parts.extend(made.inputs.iter().map(|(p, i)| format!("{p} {}", i.hash)));
        parts.extend(made.env.iter().map(|(k, v)| format!("{k}={v:?}")));
        let file = self.out.join(format!("{}{}{}{}", std::env::consts::DLL_PREFIX, self.name, self.extra, std::env::consts::DLL_SUFFIX));
        let Some(stamp) = stamp(&file) else { return };
        let _ = crate::state::write_atomic(&was(&file), format!("{:?}\n{}", Some(stamp), store::hash(&parts.iter().map(String::as_str).collect::<Vec<_>>())).as_bytes());
    }
}

/// Cargo has heard of the metadata of a kept result and has begun the crates above. If the rest cannot be written now, the build has to end: a compiler would announce it again.
static ANNOUNCED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

fn is_announced(line: &str) -> bool { line.contains("\"$message_type\":\"artifact\"") }

/// `link-arg=/WX`, `link-arg=/STACK:8388608`: nothing that could be a file.
fn is_plain_flag(value: &str) -> bool { value.strip_prefix("link-arg=/").is_some_and(|v| v.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, ':' | ',' | '-' | '_'))) }

/// Variables cargo or the user sets for rustc. The crate itself may read others; those stand in the dep-info file.
fn variables() -> Vec<(String, String)> {
    const NOT: [&str; 12] = ["CARGO_MAKEFLAGS", "CARGO_PRIMARY_PACKAGE", "CARGO_TARGET_DIR", "CARGO_BUILD_TARGET_DIR", "CARGO_BUILD_BUILD_DIR", "CARGO_BUILD_JOBS", "CARGO_BUILD_RUSTC_WRAPPER", "RUSTC_WRAPPER", "RUST_LOG", "RUST_BACKTRACE", "RUST_RECURSION_COUNT", "CARGO_SBOM_PATH"];
    const LINK: [&str; 7] = ["LIB", "LIBPATH", "LINK", "_LINK_", "INCLUDE", "SDKROOT", "SOURCE_DATE_EPOCH"];
    let mut l: Vec<(String, String)> = std::env::vars().filter(|(k, _)| {
        (k.starts_with("CARGO") || k.starts_with("RUST")) && !NOT.contains(&k.as_str()) && !k.starts_with("CARGO_TERM_") && !k.starts_with("CARGO_NET_") && !k.starts_with("CARGO_HTTP_") && !k.starts_with("CARGO_REGISTR") || LINK.contains(&k.as_str())
    }).collect();
    l.sort();
    l
}

/// Content of a file as its identity. A larger file is read once, and a note beside it says what was found: a macro is asked for by every
/// crate that uses it, and a library by every macro above.
///
/// A library from another checkout got the names of this one. It counts as what it was before.
fn id(path: &Path) -> Option<String> {
    if let Ok(text) = fs::read_to_string(was(path)) && let Some((then, hash)) = text.split_once('\n') && then == format!("{:?}", stamp(path)) {
        // Few libraries are ever asked for by content, so the hash of the one it was is taken only then.
        let Some(kept) = hash.strip_prefix(AS_IN) else { return Some(hash.to_owned()) };
        // An entry that was made again can hold another result under the same name.
        if let Some((kept, number)) = kept.split_once('\n') && store::number(Path::new(kept)).as_deref() == Some(number) && let Ok(d) = store::read(Path::new(kept)) { return Some(blake3::hash(&d).to_hex().to_string()); }
    }
    let before = stamp(path)?;
    let hash = hash_file(path)?;
    // Not about a file that somebody writes at this moment.
    if before.0 >= NOTED && stamp(path) == Some(before) { let _ = crate::state::write_atomic(&was(path), format!("{:?}\n{hash}", Some(before)).as_bytes()); }
    Some(hash)
}

/// Reading a file of this size takes as long as writing a note about it.
const NOTED: u64 = 1 << 18;

/// Stands before the name of the kept file whose content counts.
const AS_IN: &str = "as in ";

/// Ending of [`Unit::words_file`].
pub const WITH_WORDS: &str = ".words";

fn was(library: &Path) -> PathBuf { let mut n = library.as_os_str().to_owned(); n.push(".was"); n.into() }

/// Names and contents of the libraries in a folder outside the project.
fn libraries(dir: &Path, notes: &Path) -> String {
    let mut l: Vec<String> = fs::read_dir(dir).into_iter().flatten().filter_map(Result::ok).map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| matches!(e.to_str(), Some("lib" | "a" | "dll" | "so" | "dylib" | "o" | "obj"))))
        .map(|p| format!("{} {}", p.display(), crate::state::hash_large(&p, notes).unwrap_or_default())).collect();
    l.sort();
    l.join("\n")
}

/// The note beside a library or macro (`Unit::note_below`).
fn below_file(library: &Path) -> Option<PathBuf> { let stem = library.file_stem()?.to_str()?; Some(library.with_file_name(format!("{}.below", if library.extension()? == "dll" { stem } else { stem.strip_prefix("lib").unwrap_or(stem) }))) }

/// All libraries and macros below this one, by its note.
pub fn below_of(library: &Path) -> Option<Vec<PathBuf>> { Some(fs::read_to_string(below_file(library)?).ok()?.lines().map(PathBuf::from).collect()) }

fn by_content(files: &[PathBuf]) -> Option<String> {
    let mut l = files.iter().map(|p| Some(format!("{} {}", p.file_name()?.to_str()?, id(p)?))).collect::<Option<Vec<_>>>()?;
    l.sort();
    Some(l.join("\n"))
}

fn libraries_by_content(dir: &Path) -> Option<String> {
    let mut l = Vec::new();
    for p in fs::read_dir(dir).ok()?.filter_map(Result::ok).map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e == "rlib" || e == "dll" || e == "so")) { l.push(format!("{} {}", p.file_name()?.to_str()?, id(&p)?)); }
    l.sort();
    Some(l.join("\n"))
}

/// The forms in which a path can stand in text: as it is, in JSON, and with cargo's mixed slashes.
fn forms(path: &str) -> [String; 2] { [path.replace('\\', "\\\\"), path.to_owned()] }

/// A path in one spelling, whole.
fn plain(path: &str, base: &str) -> String { crate::wrapper::plain_path(&Path::new(base).join(path).to_string_lossy()) }

fn same(a: &str, b: &str) -> bool { plain(a, "") == plain(b, "") }

/// Names of the output folder and of a build script's folder: as rustc is told, and as cargo knows them.
struct Names { out: (String, String), script: Option<(String, String)>, home: Home }

/// The folders of a project, for its own crates: another checkout has the same files elsewhere.
#[derive(Clone, Default)]
struct Home {
    /// The folders of this computer, for a package whose result shall be the same on every one (`everywhere.rs`).
    everywhere: bool,
    folders: Vec<(&'static str, String)>,
    /// The folders in every spelling: as cargo writes them, and as the system does. rustc hands the linker some paths in the second one, and
    /// people write the target folder with `/`, with `..` or by way of a link.
    spelled: Vec<(&'static str, String, usize)>,
}

impl Home {
    fn of(u: &Unit, root: &Path) -> Option<Self> {
        if u.whose == Whose::Package {
            // Cargo may take a crate above for up to date and compile this one again, after a build that ended early. What is above knows this
            // one by a hash that its names are part of, so they stay as they are in this folder, whatever the setting says by now.
            let is_wanted = u.had_words().unwrap_or_else(|| !super::is_off() && everywhere::is_wanted());
            let folders = if is_wanted { everywhere::folders(root) } else { None };
            return Some(folders.map_or_else(Self::default, |f| Self { everywhere: true, ..Self::new(f) }));
        }
        let here = std::env::current_dir().ok()?.to_str()?.to_owned();
        // The output folder can lie inside the project, so it comes first.
        let profile = u.out.ancestors().nth(4).filter(|p| p.join("build").is_dir()).unwrap_or(&u.out).to_str()?.to_owned();
        Some(Self::new(vec![(PROFILE, profile), (OWN, here)]))
    }
    fn new(folders: Vec<(&'static str, String)>) -> Self {
        let mut spelled = Vec::new();
        for (i, (word, f)) in folders.iter().enumerate() {
            spelled.push((*word, f.clone(), i));
            if let Some(s) = fs::canonicalize(f).ok().as_deref().and_then(Path::to_str).map(|s| s.strip_prefix(r"\\?\UNC\").map_or_else(|| s.strip_prefix(r"\\?\").unwrap_or(s).to_owned(), |s| format!(r"\\{s}"))) && s.replace('\\', "/").to_lowercase() != f.replace('\\', "/").to_lowercase() { spelled.push((*word, s, i)); }
        }
        Self { everywhere: false, folders, spelled }
    }
    /// The text as it is in every checkout. The kind of slash and upper and lower case do not matter, so nothing keeps the name of this one.
    fn leave(&self, text: String) -> String {
        self.spelled.iter().fold(text, |t, (word, f, _)| {
            let mut places = Vec::new();
            places_of(t.as_bytes(), f, |from, to| if places.last().is_none_or(|(_, end)| *end <= from) { places.push((from, to)); });
            if places.is_empty() { return t; }
            let (mut new, mut at) = (String::with_capacity(t.len()), 0);
            for (from, to) in places { new.push_str(&t[at..from]); new.push_str(word); at = to; }
            new.push_str(&t[at..]);
            new
        })
    }
    /// The text for this checkout. In JSON a backslash is written twice.
    fn enter(&self, text: String, json: bool) -> String { self.folders.iter().fold(text, |t, (word, f)| t.replace(word, &forms(f)[usize::from(!json)])) }
    /// Folders of the checkout `there` that have another name here.
    fn changes(there: &str, here: &Self) -> Vec<(String, String)> { there.split('|').zip(&here.folders).filter(|(there, here)| *there != here.1).map(|(there, here)| (there.to_owned(), here.1.clone())).collect() }
    fn id(&self) -> String { self.folders.iter().map(|f| f.1.as_str()).collect::<Vec<_>>().join("|") }
    fn project(&self) -> &str { self.folders.last().map_or("", |f| &f.1) }

    /// Every place in `data` that names one of the folders: which one, and where the name ends. Upper and lower case and the kind of
    /// slash do not matter.
    fn named(&self, data: &[u8], mut found: impl FnMut(&str, usize)) {
        for (_, spelling, i) in &self.spelled { places_of(data, spelling, |_, end| found(&self.folders[*i].1, end)); }
    }
}

/// Where `data` names a folder: from, to.
fn places_of(data: &[u8], folder: &str, mut found: impl FnMut(usize, usize)) {
    let f = folder.as_bytes();
    let Some(first) = f.first() else { return };
    let slash = |b: Option<&u8>| matches!(b, Some(b'/' | b'\\'));
    for at in memchr::memchr2_iter(first.to_ascii_lowercase(), first.to_ascii_uppercase(), data) {
        let mut i = at;
        let same = f.iter().all(|c| {
            if slash(Some(c)) { let ok = slash(data.get(i)); i += 1; if data.get(i) == Some(&b'\\') { i += 1; } ok } else { let ok = data.get(i).is_some_and(|d| d.eq_ignore_ascii_case(c)); i += 1; ok }
        });
        // `C:/project` is not named in `C:/project-2`.
        if same && (slash(f.last()) || !data.get(i).is_some_and(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))) { found(at, i); }
    }
}

/// The value of a variable for rustc, when it names the output folder of the crate's script: `OUT_DIR` itself, and what the
/// script passed on (`cargo::rustc-env=GENERATED=<OUT_DIR>/types.rs`).
fn kept_name(name: &str, value: &str, script: &Option<(String, String)>) -> Option<String> {
    let (kept, real) = script.as_ref().filter(|_| !name.eq_ignore_ascii_case("PATH"))?;
    let new = value.replace(real, kept).replace(&real.replace('\\', "/"), &kept.replace('\\', "/"));
    (new != value).then_some(new)
}

impl Names {
    /// The other way round, for the output folder and the project.
    fn kept(&self, text: String) -> String { self.home.leave(forms(&self.out.1).iter().zip(forms(&self.out.0)).fold(text, |t, (r, k)| t.replace(r, &k))) }
    /// The same text as if rustc had worked in cargo's folders.
    fn told(&self, text: String, json: bool) -> String {
        // The store has a word here too, and rustc's folder lies in it.
        let text = if self.home.everywhere { self.home.enter(text, json) } else { text };
        self.home.enter(std::iter::once(&self.out).chain(&self.script).fold(text, |t, (kept, real)| forms(kept).iter().zip(forms(real)).fold(t, |t, (k, r)| t.replace(k, &r))), json)
    }
}

/// Takes a dependency from the store or compiles it and keeps it. `None`: not a call for the store.
///
/// rustc works in a folder of the store whose name follows from the key. So the result is the same whoever makes it, and no
/// project's folder stands in it.
pub fn run(rustc: &OsString, raw: &[OsString]) -> Option<i32> { taken_or_made(rustc, raw, &|_| {}, None, false).map(|r| r.0) }

/// What rustc has to be told as well when the store does nothing for this call: a package keeps the names it has in this folder.
pub fn words(raw: &[OsString]) -> Vec<OsString> {
    if !std::env::current_dir().is_ok_and(|d| store::is_package(&d)) { return Vec::new(); }
    let more = || {
        let mut u = Unit::parse(raw, Whose::Package, false)?;
        let home = Home::of(&u, &store::root()?)?;
        let own = u.args.len();
        u.use_words(&home);
        Some(u.args.split_off(own))
    };
    more().unwrap_or_default().into_iter().map(OsString::from).collect()
}

/// A call that the store knows, with everything that names it.
struct Known {
    u: Unit, root: PathBuf, home: Home, key: String, make: PathBuf, names: Names,
    /// This process has asked for the same call before, so [`READ`] is from then. The first time is always before the compiler starts.
    again: bool,
}

/// What a macro could read at the first look of this process.
static READ: std::sync::OnceLock<Option<String>> = std::sync::OnceLock::new();

/// Set by [`again`].
static AGAIN: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// This process makes its crate anew whatever the store has, and the result takes the place of the old one: somebody has saved the source
/// again without a change, so that a macro looks at the clock or the database once more.
pub fn again() { AGAIN.store(true, std::sync::atomic::Ordering::Relaxed); }
fn is_again() -> bool { AGAIN.load(std::sync::atomic::Ordering::Relaxed) }

impl Known {
    fn of(rustc: &OsString, raw: &[OsString]) -> Option<Self> { Self::of_kind(rustc, raw, false) }
    fn of_kind(rustc: &OsString, raw: &[OsString], program: bool) -> Option<Self> {
        if super::is_off() { return None; }
        // Clippy goes through the same door and makes only metadata, too, but it reads settings of its own.
        let is_rustc = Path::new(rustc).file_stem().is_some_and(|s| s.eq_ignore_ascii_case("rustc"));
        let whose = if store::is_package(&std::env::current_dir().ok()?) { Whose::Package } else {
            if std::env::var(var!("COLD_OWN")).is_ok_and(|v| v == "no" || v == "0") { return None; }
            Whose::Own
        };
        // Cargo compiles a package that lies in a folder of its own like a crate of the project: with `-C incremental`.
        let mut u = Unit::parse(raw, whose, program).or_else(|| if whose == Whose::Package { Unit::parse(raw, Whose::Own, program) } else { None })?;
        if u.check && !is_rustc { return None; }
        let root = store::root()?;
        u.note_below();
        let home = Home::of(&u, &root)?;
        u.use_words(&home);
        let noted = std::env::var(later::KEY).ok().filter(|k| std::env::var_os(later::KEEP).is_some() && store::is_id(k));
        let read = if noted.is_some() { None } else { u.read(&home)? };
        let key = if let Some(k) = noted { k } else { let _t = crate::state::timed("key", &u.name); u.key(Path::new(rustc), &home, read.as_deref())? };
        let again = READ.get().is_some();
        READ.get_or_init(|| read);
        let script = std::env::var("OUT_DIR").ok().as_deref().and_then(|r| Some((twin(Path::new(r))?.to_str()?.to_owned(), r.to_owned())));
        let make = root.join("make").join(&key);
        let names = Names { out: (make.to_str()?.to_owned(), u.out.to_str()?.to_owned()), script, home: home.clone() };
        Some(Self { u, root, home, key, make, names, again })
    }
    fn value(&self, k: &str) -> Option<String> { std::env::var(k).ok().map(|v| self.home.leave(kept_name(k, &v, &self.names.script).unwrap_or(v))) }
    fn find(&self) -> Result<store::Made, String> {
        store::find(&self.root, &self.key, &self.home.id(), &|k| self.value(k), &|f| PathBuf::from(self.home.enter(f.to_owned(), false)))
    }
    /// Could a macro read the same before the compiler began at `start` as now? If not, nobody knows which of the two is in the result.
    /// `looked`: this process has looked before the compiler began.
    fn is_still(&self, start: u128, looked: bool) -> bool {
        match READ.get() {
            // The same content before and after can have been another one in between.
            Some(read) if looked => self.u.read(&self.home).is_some_and(|now| now == *read) && (read.is_none() || !crate::beside::written_since(start)),
            _ => self.u.whose == Whose::Package || !self.u.has_unknown_macros() || crate::beside::quiet_since(start),
        }
    }
    /// Makes the result that is there for this very source one that is not whole, so that nobody takes it any more.
    fn drop_old(&self) {
        for _ in 0..store::VARIANTS { let Ok(made) = self.find() else { return }; if !store::spoil(&store::entry(&self.root, &made.entry)) { return; } }
    }
    /// One at a time: somebody else may be making the same crate at this moment.
    fn begin(&self) -> Option<fs::File> {
        if store::is_full(&self.root) { log(&format!("{} {}: not kept, the drive of the store is nearly full", self.u.name, self.u.kind)); return None; }
        fs::create_dir_all(self.make.parent()?).ok()?;
        let lock = fs::File::create(self.make.with_extension("lock")).ok()?;
        if !store::waited_for(&lock) { return None; }
        // `sweep` takes old ones away, but none that somebody holds.
        let _ = lock.set_modified(std::time::SystemTime::now());
        Some(lock)
    }
    /// Notes where the library lies that was just compiled.
    fn leave_for_later(&self, said: &str, start: u128, state: &Path, looked: bool, call: Option<later::Call>) {
        let _t = crate::state::timed("later", &self.u.name);
        let stem = format!("{}{}", self.u.name, self.u.extra);
        let note = || -> Result<(), String> {
            if !self.is_still(start, looked) { return Err(MOVED.into()); }
            let made = self.u.inputs(&self.u.out.join(format!("{stem}.d")), start, &self.names)?;
            let files = later::files(&self.u.out, &stem, self.u.check).ok_or("the files are not where they should be")?;
            let hashes = if self.u.check { later::hashes(&self.u.out, &stem) } else { Vec::new() };
            Later { key: self.key.clone(), made, out: self.u.out.clone(), files, hashes, script: self.names.script.clone(), said: said.to_owned(), state: state.to_owned(), call, plain: !self.u.has_notes() }.write(&self.root).map_err(|e| e.to_string())
        };
        if let Err(e) = note() { log(&format!("{} {}: not noted, {e}", self.u.name, self.u.kind)); }
    }

    /// Makes an entry from what lies in another target folder. `same`: the call is the one that made it, so there is nothing to compare.
    fn fetch(&self, rustc: &OsString, same: bool) -> bool {
        let Some(l) = later::find(&self.root, &self.key) else { return false };
        // Only when it is the same source: the entry would be of no use here.
        if !same && l.made.env.iter().any(|(k, v)| self.value(k).map(|v| store::hash(&[&v])) != *v) { return false; }
        if !same && l.made.inputs.iter().any(|(p, id)| identify(Path::new(&self.home.enter(p.clone(), false)), None).is_none_or(|now| now.hash != id.hash)) { return false; }
        let mut u = self.u.clone();
        u.out.clone_from(&l.out);
        if l.plain { u.without_notes(); }
        let home = Home::new(self.home.folders.iter().map(|f| f.0).zip(l.made.home.split('|').map(str::to_owned)).collect());
        let Some(out) = l.out.to_str() else { return false };
        let names = Names { out: (self.names.out.0.clone(), out.to_owned()), script: l.script.clone(), home };
        let make = || -> Result<(), String> {
            let text = |e: std::io::Error| e.to_string();
            self.empty().ok_or("no folder")?;
            if u.program { program::gather(&u, &self.make, &names, &l.state)?; } else { u.gather(&self.make, &names).map_err(text)?; }
            // The notes are read before the last look at the files: whoever compiles there now has changed those first.
            let (facts, symbols, record) = if u.program { (None, None, None) } else { (crate::wrapper::facts(&l.state), crate::wrapper::symbols(&l.state), fs::read(l.state.join(crate::record::FILE)).ok()) };
            if !l.is_there() || !l.is_copy(&self.make) { return Err("it was compiled again in the meantime".into()); }
            store::write_how(&self.make, &u.how(rustc, &self.names, 0)?).map_err(text)?;
            let package = std::env::var("CARGO_MANIFEST_DIR").map(|v| names.home.enter(self.home.leave(v), false)).unwrap_or_default();
            let entry = u.keep_as(&self.root, &self.key, &self.make, l.made.clone(), &l.said, &names, &package)?;
            // A result is noted before its state is written, so they can still be about the source of before.
            if let Some(facts) = facts.filter(|f| crate::wrapper::is_about(f, l.made.inputs.values().map(|i| i.hash.as_str()))) { note(&store::entry(&self.root, &entry), &facts, symbols.as_deref(), record.as_deref()); }
            Ok(())
        };
        let done = make();
        log(&match &done { Ok(()) => format!("{} {}: fetched from {}", u.name, u.kind, l.out.display()), Err(e) => format!("{} {}: not fetched, {e}", u.name, u.kind) });
        done.is_ok()
    }

    fn empty(&self) -> Option<()> {
        let _ = fs::remove_dir_all(&self.make);
        fs::create_dir_all(&self.make).ok()
    }
}

/// For a crate of the project whose source the store does not know: puts a library from another version of the source into cargo's
/// folder and returns what was noted about it with [`note`]. `None` also when the very source is known.
///
/// The second value: it was made in another checkout and holds the name of that folder, although not where a crate above could see it.
pub fn near(rustc: &OsString, raw: &[OsString]) -> Option<(Vec<u8>, bool)> {
    let k = Known::of(rustc, raw).filter(|k| k.u.whose == Whose::Own && k.u.kind != "proc-macro")?;
    if k.find().is_ok() || std::env::var_os(var!("COLD_VERIFY")).is_some() { return None; }
    // The very version may lie in another target folder.
    // What is fetched can name the folder it was made in. Then it is one to compare with.
    { let _lock = k.begin()?; if k.find().is_ok() || k.fetch(rustc, false) && k.find().is_ok() { return None; } }
    let made = store::near(&k.root, &k.key, &k.home.id(), &|n| k.value(n), &|m| k.u.is_foreign_inside_only(&k.root, m, &k.home))?;
    let dir = store::entry(&k.root, &made.entry);
    let facts = fs::read(dir.join(store::FACTS)).ok().filter(|f| crate::wrapper::is_about(f, made.inputs.values().map(|i| i.hash.as_str())))?;
    k.u.restore(&dir, &made.entry, &made.home, &k.names, false).ok()?;
    let foreign = !made.is_for(&k.home.id());
    log(&format!("{} {}: compared with {}", k.u.name, k.u.kind, if foreign { "the one of another folder" } else { "another version" }));
    Some((facts, foreign))
}

const MOVED: &str = "a file that a macro may read was changed while the compiler ran";

/// Lays `facts` beside a kept result.
pub fn note(entry: &Path, facts: &[u8], symbols: Option<&[u8]>, record: Option<&[u8]>) {
    let _ = crate::state::write_atomic(&entry.join(store::FACTS), facts);
    if let Some(s) = symbols { let _ = crate::state::write_atomic(&entry.join(store::SYMBOLS), s); }
    if let Some(r) = record { let _ = crate::state::write_atomic(&entry.join(store::RECORD), r); }
}

/// Lies beside a library that came from the store: what [`crate::objects::of_rlib`] would find in it.
fn symbols_file(library: &Path) -> PathBuf { let mut n = library.as_os_str().to_owned(); n.push(".symbols"); n.into() }

/// The symbols of a library that has just been put here by the store. The note serves once.
pub fn symbols_of(library: &Path) -> Option<crate::objects::Symbols> {
    let file = symbols_file(library);
    let data = fs::read(&file).ok()?;
    let _ = fs::remove_file(&file);
    let rest = data.strip_prefix(format!("{:?}\n", stamp(library)).as_bytes())?;
    crate::objects::Symbols::from_bytes(rest)
}

/// Keeps what lies in cargo's folder for this call: a crate of the project that was compiled by somebody else and is as good for every
/// checkout as one from nothing.
pub fn keep_made(rustc: &OsString, raw: &[OsString], said: &str, start: u128, state: &Path) {
    let Some(k) = Known::of(rustc, raw).filter(|k| k.u.whose == Whose::Own) else { return };
    if k.find().is_ok() { return; }
    k.leave_for_later(&k.names.kept(said.to_owned()), start, state, k.again, None);
}

pub fn call_of(rustc: &OsString, raw: &[OsString], program: bool) -> Option<later::Call> {
    // A long call comes in a file, and cargo deletes it when the compiler has ended.
    let mut args = Vec::new();
    for a in std::iter::once(rustc).chain(raw) {
        let a = a.to_str()?;
        if let Some(file) = a.strip_prefix('@') { args.extend(fs::read_to_string(file).ok()?.lines().map(str::to_owned)); } else { args.push(a.to_owned()); }
    }
    let own = std::env::vars().filter(|(k, _)| k.starts_with(crate::name::PREFIX) || k == "OUT_DIR" || k.eq_ignore_ascii_case("PATH"));
    Some(later::Call { args, cwd: std::env::current_dir().ok()?, env: variables().into_iter().chain(own).collect(), program })
}

/// The work after a build, for one result that its first build left where it was (`later::settle`). `None`: an ordinary call.
pub fn keep_noted(args: &[OsString]) -> Option<i32> {
    let program = std::env::var(later::KEEP).ok()? == "program";
    let done = args.split_first().and_then(|(rustc, raw)| {
        let k = Known::of_kind(rustc, raw, program)?;
        let _lock = k.begin()?;
        (k.find().is_ok() || k.fetch(rustc, true)).then_some(())
    });
    Some(i32::from(done.is_none()))
}

/// Exit code, what rustc said, and the folder of a new entry. `set_up` may add to the call when something has to be compiled. `state`: the
/// folder with the crate's state, and whether the crate was compiled in this target folder before. Its library stays where it is until
/// another checkout asks for it, or, when it is the first one, until the build is over (`later.rs`). `without_notes`: rustc shall leave none for
/// its next compile.
pub fn taken_or_made(rustc: &OsString, raw: &[OsString], set_up: &dyn Fn(&mut Command), state: Option<(&Path, bool)>, without_notes: bool) -> Option<(i32, String, Option<PathBuf>)> {
    let mut k = Known::of(rustc, raw)?;
    let verify = std::env::var_os(var!("COLD_VERIFY")).is_some_and(|v| v == "1");
    // What is compiled to be compared has to be made in the same way.
    let is_kept_plain = verify && k.u.whose == Whose::Own && k.u.has_notes() && k.find().ok().and_then(|m| store::how(&store::entry(&k.root, &m.entry))).is_some_and(|h| !h.args.iter().any(|a| a.starts_with("incremental=")));
    if k.u.whose == Whose::Own && (without_notes || is_kept_plain) { k.u.without_notes(); }
    let Known { u, root, home, key, make, names, .. } = &k;
    let begun = std::time::Instant::now();
    let _t = crate::state::timed("store", &u.name);
    let take = |made: store::Made| match u.restore(&store::entry(root, &made.entry), &made.entry, &made.home, names, true) {
        Ok(said) => { u.note_made_from(&made); log(&format!("{} {}: taken in {} ms", u.name, u.kind, begun.elapsed().as_millis())); Ok((0, said, None)) }
        // The next build finds the crate not finished and makes it.
        Err(e) if ANNOUNCED.load(std::sync::atomic::Ordering::Relaxed) => { eprintln!("{NAME}: {} could not be put into its folder: {e}. Please build again.", u.name); Ok((101, String::new(), None)) }
        Err(e) => Err(format!("the kept files cannot be used: {e}")),
    };
    if is_again() { k.drop_old(); }
    if !verify && let Ok(made) = k.find() && let Ok(done) = take(made) { return Some(done); }
    let _lock = k.begin()?;
    let (known, why) = match k.find() { Ok(made) if verify => (Some(made), String::new()), Ok(made) => match take(made) { Ok(done) => return Some(done), Err(why) => (None, why) }, Err(why) => (None, why) };
    if !verify && !is_again() && known.is_none() && u.whose == Whose::Own && k.fetch(rustc, false) && let Ok(made) = k.find() && let Ok(done) = take(made) { return Some(done); }
    if !verify && !is_again() && known.is_none() && home.everywhere && !u.is_local() && shared::fetch(root, key, &home.id(), &|n| k.value(n), &|f| PathBuf::from(home.enter(f.to_owned(), false))) && let Ok(made) = k.find() {
        log(&format!("{} {}: fetched from the shared folder", u.name, u.kind));
        if let Ok(done) = take(made) { return Some(done); }
    }
    k.empty()?;
    // Files that the kept ones shall replace: cargo would start the crates above with the ones the compiler has just made.
    let held = known.is_some() && u.whose == Whose::Own;
    let (code, start, mut said) = { let _t = crate::state::timed("rustc", &u.name); u.compile(rustc, make, names, held, set_up) };
    // The crate can take in a file that its script has written elsewhere, by a way that begins in the script's folder. The twin of that folder
    // lies in another place.
    if code != 0 && names.script.as_ref().is_some_and(|(kept, _)| Path::new(kept).ancestors().nth(4).is_some_and(|e| e.join(super::script::BY_CONTENT).is_file())) {
        let _ = fs::remove_dir_all(make);
        eprintln!("{NAME}: {} is compiled again without the store", u.name);
        return None;
    }
    if code != 0 && u.whose == Whose::Package && store::was_full(&said) {
        // The project may lie on another drive, and there the build goes on.
        let _ = fs::remove_dir_all(make);
        eprintln!("{NAME}: the drive of the store is full; {} is compiled again without it", u.name);
        return None;
    }
    if code == 0 && u.whose == Whose::Own {
        said = names.kept(said);
        // The linker tells changed objects by their time. It belongs to the library that is kept.
        let _ = crate::objects::stamp_file(&u.out.join(format!("lib{}{}.rlib", u.name, u.extra)), true);
        if let Some((state, edited)) = state.filter(|(_, edited)| !verify && !u.is_linked() && (*edited || super::pack::works_later())) {
            k.leave_for_later(&said, start, state, true, if edited { None } else { call_of(rustc, raw, false) });
            let _ = fs::remove_dir_all(make);
            if !edited { store::tidy(root); }
            log(&format!("{} {}: compiled in {} ms, {why}", u.name, u.kind, begun.elapsed().as_millis()));
            return Some((code, names.told(said, true), None));
        }
        if !k.is_still(start, true) { let _ = fs::remove_dir_all(make); log(&format!("{} {}: not kept, {MOVED}", u.name, u.kind)); return Some((code, names.told(said, true), None)); }
        if let Err(e) = u.gather(make, names) { log(&format!("{} {}: not kept, {e}", u.name, u.kind)); return Some((code, names.told(said, true), None)); }
    }
    let mut new = None;
    if code == 0 {
        if let Some(store::Made { entry, home: from, .. }) = &known {
            let (kept, elsewhere) = (store::entry(root, entry), *from != home.id());
            u.verify(&kept, make, elsewhere, home.everywhere);
            // Go on with the kept files: a macro that was linked again is another file for the crates above, and so is a library with the names of
            // this folder. Those would then be compiled as new ones and compared with nothing.
            if (u.is_linked() || elsewhere) && let Err(e) = u.restore(&kept, entry, from, names, false) { eprintln!("{NAME}: {} could not be put into its folder: {e}. Please build again.", u.name); return Some((101, String::new(), None)); }
            if held { for l in said.lines().filter(|l| is_announced(l)) { eprintln!("{}", names.told(l.to_owned(), true)); } }
        } else { match u.finish(rustc, root, key, make, start, &said, names) { Ok(entry) => new = Some(store::entry(root, &entry)), Err(e) => log(&format!("{} {}: not kept, {e}", u.name, u.kind)) } }
    }
    let _ = fs::remove_dir_all(make);
    store::tidy(root);
    log(&format!("{} {}: compiled in {} ms, {why}", u.name, u.kind, begun.elapsed().as_millis()));
    Some((code, names.told(said, true), new))
}

impl Unit {
    /// A crate that is edited is compiled where cargo wants it: rustc writes the folder into every object, and with another
    /// one at each edit it would throw away all machine code it has kept for the next compilation.
    fn gather(&self, make: &Path, names: &Names) -> std::io::Result<()> {
        let mine = format!("{}{}.", self.name, self.extra);
        // What a build left beside it does not belong to a check.
        for e in fs::read_dir(&self.out)?.filter_map(Result::ok) {
            let name = e.file_name().to_string_lossy().into_owned();
            if name.strip_prefix("lib").unwrap_or(&name).strip_prefix(&mine).is_none_or(|end| !matches!(end, "rlib" | "rmeta" | "d" | "dll" | "dll.lib" | "dll.exp" | "exe" | "pdb" | "so" | "dylib") || self.check && !matches!(end, "rmeta" | "d")) { continue; }
            if name.ends_with(".d") { fs::write(make.join(name), crate::call::change_dep_info(&fs::read_to_string(e.path())?, |t| names.kept(t)))?; continue; }
            // Neither rustc nor this program writes into a library that is there: a new one takes its name. So a second name will do.
            if !name.ends_with(".rlib") || fs::hard_link(e.path(), make.join(&name)).is_err() { store::copy(&e.path(), &make.join(name))?; }
        }
        Ok(())
    }

    fn restore(&self, dir: &Path, entry: &str, home: &str, names: &Names, aloud: bool) -> std::io::Result<String> {
        fs::create_dir_all(&self.out)?;
        // A package holds no folder that would need another name.
        let folders = if names.home.everywhere { Vec::new() } else { Home::changes(home, &names.home) };
        let mut said = names.told(fs::read_to_string(dir.join("stderr"))?, true);
        let file = |e: &str| dir.join(format!("lib{}{}.{e}", self.name, self.extra));
        // The names in a large library take seconds, and the crates above need only the metadata. It goes out as soon as nothing can turn out to be damaged any more:
        // cargo must hear of a file once, so from there on nobody can compile the crate instead.
        let early = aloud && self.whose == Whose::Own && !self.program && matches!(self.kind.as_str(), "lib" | "rlib") && !folders.is_empty() && file("rmeta").is_file() && file("rlib").is_file();
        let library = if early { Some(store::read(&file("rlib"))?) } else { None };
        if early {
            for e in ["d", "rmeta"] { self.hand_over(&if e == "d" { dir.join(format!("{}{}.d", self.name, self.extra)) } else { file(e) }, names)?; }
            let (now, later): (Vec<&str>, Vec<&str>) = said.split_inclusive('\n').partition(|l| is_announced(l) && l.contains("\"emit\":\"metadata\""));
            if !now.is_empty() { ANNOUNCED.store(true, std::sync::atomic::Ordering::Relaxed); std::io::stderr().write_all(now.concat().as_bytes())?; }
            #[cfg(debug_assertions)]
            match std::env::var(var!("TEST_CUT")).ok().as_deref().and_then(|c| c.strip_prefix(&self.name)?.strip_prefix('/')) {
                Some("announced") => return Err(std::io::Error::other("cut for a test")),
                Some("killed") => std::process::abort(),
                Some("slow") => std::thread::sleep(std::time::Duration::from_secs(4)),
                _ => {}
            }
            said = later.concat();
        }
        for e in fs::read_dir(dir)?.filter_map(Result::ok) {
            let kind = e.path().extension().map(|x| x.to_string_lossy().into_owned()).unwrap_or_default();
            if early && (kind == "rmeta" || kind == "d") { continue; }
            if !folders.is_empty() && kind == "rlib" && self.bring_home(&e.path(), library.as_deref(), &folders)? { continue; }
            self.hand_over(&e.path(), names)?;
        }
        self.stand_in(entry)?;
        if self.whose == Whose::Own && !self.is_linked() && let Some(mut s) = fs::read(dir.join(store::SYMBOLS)).ok().and_then(|d| crate::objects::Symbols::from_bytes(&d)) {
            let library = self.out.join(format!("lib{}{}.rlib", self.name, self.extra));
            s.bring_home(&folders);
            if let Some(b) = s.to_bytes() { fs::write(symbols_file(&library), [format!("{:?}\n", stamp(&library)).as_bytes(), &b].concat())?; }
        }
        // It says itself which metadata it belongs to.
        if self.whose == Whose::Own && !self.is_linked() && let Ok(r) = fs::read(dir.join(store::RECORD)) { fs::write(crate::record::beside(&self.out.join(format!("lib{}{}.rmeta", self.name, self.extra))), r)?; }
        self.note(entry);
        // Cargo must hear of a file once.
        if aloud { std::io::stderr().write_all(said.as_bytes())?; }
        Ok(if early { names.told(fs::read_to_string(dir.join("stderr"))?, true) } else { said })
    }

    /// A library from another checkout gets the names of this one's files, so that a debugger opens these.
    fn bring_home(&self, file: &Path, read: Option<&[u8]>, folders: &[(String, String)]) -> std::io::Result<bool> {
        let mine;
        let data = if let Some(d) = read { d } else { mine = store::read(file)?; &mine };
        let Some(new) = crate::objects::in_folders(data, folders) else { return Ok(false) };
        let to = self.out.join(file.file_name().unwrap_or_default());
        crate::state::write_atomic(&to, &new)?;
        // Without a number the library counts as what it is now.
        if let Some(n) = store::number(file) { fs::write(was(&to), format!("{:?}\n{AS_IN}{}\n{n}", stamp(&to), file.display()))?; }
        Ok(true)
    }

    /// A library of a package: nobody edits it, and it is the same file in every target folder.
    fn is_shared(&self, file: &Path) -> bool { self.whose == Whose::Package && file.extension().is_some_and(|e| e == "rlib") && file.with_extension("rmeta").is_file() }

    /// Gives cargo's folder one file of a result.
    fn hand_over(&self, file: &Path, names: &Names) -> std::io::Result<()> {
        let Some(name) = file.file_name().filter(|n| !store::is_ours(n)) else { return Ok(()) };
        let to = self.out.join(name);
        if self.is_shared(file) { return store::share(file, &to); }
        // Cargo starts this program in the script's place and knows nothing of the script, so that needs no copy.
        if self.is_script() && file.extension().map_or(cfg!(not(windows)), |e| e == "exe") { return store::link(file, &super::script::real(&to)); }
        if file.extension().is_some_and(|e| e == "d") { return fs::write(to, crate::call::change_dep_info(&fs::read_to_string(file)?, |t| names.told(t, false))); }
        if file.extension().is_none_or(|e| e != "rmeta") { return store::copy(file, &to); }
        // Every crate above asks for the content of this metadata, and it is in memory now.
        let hash = store::copy_metadata(file, &to)?;
        fs::write(was(&to), format!("{:?}\n{hash}", stamp(&to)))
    }

    /// The build script of a package, started by way of this program.
    fn is_script(&self) -> bool { !self.program && self.kind == "bin" && self.whose == Whose::Package }

    /// A list of what went into this profile's folder, for `ravust doctor`, and so that the store keeps it as long as the folder is there.
    fn note(&self, entry: &str) {
        let Some(profile) = super::users::profile_of(&self.out) else { return };
        let place = super::users::place(&self.out, &format!("{}{}", self.name, self.extra));
        if let Ok(mut f) = fs::OpenOptions::new().create(true).append(true).open(profile.join(concat!(name!(), "-units"))) { let _ = f.write_all(format!("{} {entry}\n", place.display()).as_bytes()); }
    }

    /// Puts a small program in the place of a build script; the script itself lies beside it.
    fn stand_in(&self, entry: &str) -> std::io::Result<()> {
        if !self.is_script() { return Ok(()); }
        let exe = self.out.join(format!("{}{}{}", self.name, self.extra, std::env::consts::EXE_SUFFIX));
        let (me, real) = (std::env::current_exe()?, super::script::real(&exe));
        // One of its own for each script: cargo compares the time of every script with the times before and after it, and all names of a file have one.
        match me.to_str().filter(|_| !STAND_IN.is_empty()) {
            Some(me) => { store::absent(&exe)?; fs::write(super::behind::tool_file(&real), me)?; fs::write(&exe, STAND_IN)?; }
            None => store::copy(&me, &exe)?,
        }
        fs::write(super::script::id_file(&real), entry)
    }

    /// Runs rustc in `make`. Cargo's folder has the metadata before cargo hears of it. `held`: it does not hear of any file yet.
    fn compile(&self, rustc: &OsString, make: &Path, names: &Names, held: bool, set_up: &dyn Fn(&mut Command)) -> (i32, u128, String) {
        // Not by way of the next wrapper (`next.rs`): sccache would keep the same files a second time, and when it has them it announces
        // them under the place where they were first made, so cargo would start the crates above before they are here.
        let mut c = Command::new(rustc);
        let mut args = self.args.clone();
        args.extend(["--out-dir".to_owned(), if self.whose == Whose::Own { names.out.1.clone() } else { names.out.0.clone() }]);
        // Long command lines come in a file, and go on in one.
        let file = make.with_extension("args");
        if args.iter().map(|a| a.len() + 3).sum::<usize>() > 30_000 && fs::write(&file, args.join("\n")).is_ok() { c.arg(format!("@{}", file.display())); } else { c.args(&args); }
        for (k, v) in std::env::vars() { if let Some(new) = kept_name(&k, &v, &names.script) { c.env(k, new); } }
        set_up(&mut c);
        let start = crate::state::begin();
        let mut child = match c.stderr(Stdio::piped()).spawn() { Ok(c) => c, Err(e) => { eprintln!("{NAME}: cannot start the compiler: {e}"); return (101, 0, String::new()); } };
        let mut said = String::new();
        let _ = fs::create_dir_all(&self.out);
        if let Some(err) = child.stderr.take() {
            for line in BufReader::new(err).split(b'\n').map_while(Result::ok) {
                let line = format!("{}\n", String::from_utf8_lossy(&line));
                // Cargo starts the crates above as soon as a file is announced, so it has to be there.
                let file = is_announced(&line).then(|| serde_json::from_str::<serde_json::Value>(&line).ok()).flatten().and_then(|v| v.get("artifact")?.as_str().map(PathBuf::from));
                if self.whose == Whose::Own { crate::wrapper::heard(&line); }
                if self.whose != Whose::Own && let Some(f) = file && let Err(e) = self.hand_over(&f, names) { eprintln!("{NAME}: {}: {e}", f.display()); }
                if !held || !is_announced(&line) { let _ = std::io::stderr().write_all(names.told(line.clone(), true).as_bytes()); }
                said.push_str(&line);
            }
        }
        let code = child.wait().ok().and_then(|s| s.code()).unwrap_or(101);
        let _ = fs::remove_file(&file);
        (code, start, said)
    }

    /// The key stays: where rustc keeps its notes, and whether it does, says nothing about what the code does.
    fn without_notes(&mut self) {
        self.args = crate::call::without_notes(&self.args);
    }
    fn has_notes(&self) -> bool { self.args.iter().any(|a| a.starts_with("incremental=")) }

    /// Gives cargo the rest of the files and makes the folder an entry.
    #[allow(clippy::too_many_arguments)]
    fn finish(&self, rustc: &OsString, root: &Path, key: &str, make: &Path, start: u128, said: &str, names: &Names) -> Result<String, String> {
        let text = |e: std::io::Error| e.to_string();
        // Files that were announced are there already, and all of them when rustc worked there.
        for e in fs::read_dir(make).map_err(text)?.filter_map(Result::ok) {
            let there = fs::metadata(self.out.join(e.file_name())).is_ok_and(|m| e.metadata().is_ok_and(|n| n.len() == m.len()) && m.modified().ok() >= e.metadata().ok().and_then(|n| n.modified().ok()));
            if self.whose == Whose::Own { break; }
            if !there || e.path().extension().is_some_and(|x| x == "d") { self.hand_over(&e.path(), names).map_err(text)?; }
        }
        let ms = std::time::SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_nanos()).saturating_sub(start) / 1_000_000;
        store::write_how(make, &self.how(rustc, names, ms as u64)?).map_err(text)?;
        let made = self.inputs(&make.join(format!("{}{}.d", self.name, self.extra)), start, names);
        let kept = made.and_then(|made| self.keep_as(root, key, make, made, said, names, &std::env::var("CARGO_MANIFEST_DIR").unwrap_or_default()));
        if let Ok(entry) = &kept { self.note(entry); }
        if self.is_script() {
            let exe = self.out.join(format!("{}{}{}", self.name, self.extra, std::env::consts::EXE_SUFFIX));
            // Not kept: cargo gets the script itself.
            match &kept { Ok(entry) => self.stand_in(entry).map_err(text)?, Err(_) => fs::rename(super::script::real(&exe), &exe).map_err(text)? }
        }
        kept
    }

    /// How this call can be repeated, for `doctor`.
    fn how(&self, rustc: &OsString, names: &Names, ms: u64) -> Result<store::How, String> {
        Ok(store::How { name: self.name.clone(), kind: self.kind.clone(), rustc: rustc.to_string_lossy().into_owned(), args: self.args.clone(), cwd: std::env::current_dir().map_err(|e| e.to_string())?, env: variables().into_iter().chain(names.script.as_ref().map(|s| ("OUT_DIR".to_owned(), s.0.clone()))).collect(), ms })
    }

    /// What the compiler read, from the list it wrote.
    fn inputs(&self, list: &Path, start: u128, names: &Names) -> Result<store::Made, String> {
        let (files, env) = crate::call::dep_info(list).ok_or("no file list")?;
        let files: Vec<String> = files.into_iter().map(|f| if self.whose == Whose::Own { names.kept(f) } else { f }).collect();
        let mut made = store::Made { home: names.home.id(), ..store::Made::default() };
        let as_kept = |t: String| if self.whose == Whose::Own { names.kept(t) } else { names.home.leave(t) };
        for f in files.iter().filter(|f| !f.starts_with(&names.out.0)) {
            let id = identify(Path::new(&names.home.enter(f.clone(), false)), None).ok_or_else(|| format!("{f} cannot be read"))?;
            if crate::state::saved_since(Path::new(&names.home.enter(f.clone(), false)), &id, start) && !names.script.as_ref().is_some_and(|(k, _)| f.starts_with(k)) { return Err(format!("{f} was saved while the compiler ran")); }
            made.inputs.insert(as_kept(f.clone()), id);
        }
        // What the source read; `None` when it was not set.
        if self.whose == Whose::Own || names.home.everywhere {
            let named = |v: &str| { let mut n = v.contains(OWN) || v.contains(PROFILE); names.home.named(v.as_bytes(), |_, _| n = true); n };
            for (k, _) in env.iter().filter(|(_, v)| v.as_deref().is_some_and(named)) {
                let sources: Vec<String> = made.inputs.keys().filter(|f| f.ends_with(".rs")).filter_map(|f| fs::read_to_string(names.home.enter(f.clone(), false)).ok()).collect();
                if !crate::beside::names_files_only(k, sources.iter().map(String::as_str)) { log(&format!("{} {}: for this folder only, it reads {k}", self.name, self.kind)); made.bound = true; break; }
            }
        }
        // The metadata names the files as the compiler was told, and a crate above can show that name. Cargo names the project's files from the
        // project's folder. One with its whole path inside of it would be shown in this folder everywhere.
        made.bound |= self.check && self.whose == Whose::Own && made.inputs.keys().any(|f| f.contains(OWN) || f.contains(PROFILE));
        // As every checkout has it. Where rustc has worked in cargo's folder the list still has this one's names, and no other would find the result.
        made.env = env.into_iter().map(|(k, v)| (k, v.map(|v| store::hash(&[&as_kept(v)])))).collect::<BTreeMap<_, _>>();
        Ok(made)
    }

    #[allow(clippy::too_many_arguments)]
    fn keep_as(&self, root: &Path, key: &str, make: &Path, mut made: store::Made, said: &str, names: &Names, package: &str) -> Result<String, String> {
        let text = |e: std::io::Error| e.to_string();
        if self.whose == Whose::Own {
            let files: BTreeSet<String> = made.inputs.keys().map(|f| plain(&names.home.enter(f.clone(), false), names.home.project())).collect();
            let named = self.named(make, &files, &names.home, package).map_err(text)?;
            // When the source asks for a folder, which one is not known.
            if !made.bound { made.named.clone_from(&named); }
            made.bound |= !named.is_empty();
        }
        let mut said = std::borrow::Cow::Borrowed(said);
        if names.home.everywhere {
            if let Some(what) = self.names_this_computer(make, &names.home).map_err(text)? { log(&format!("{} {}: for this computer only, {what}", self.name, self.kind)); made.bound = true; }
            said = names.home.leave(said.into_owned()).into();
            let list = make.join(format!("{}{}.d", self.name, self.extra));
            fs::read_to_string(&list).and_then(|t| fs::write(&list, crate::call::change_dep_info(&t, |t| names.home.leave(t)))).map_err(text)?;
        }
        let shared: Vec<String> = fs::read_dir(make).map_err(text)?.filter_map(Result::ok).filter(|e| self.is_shared(&e.path()) && std::env::var_os(var!("COLD_COPY")).is_none()).map(|e| e.file_name().to_string_lossy().into_owned()).collect();
        store::note_shared(make, &shared).map_err(text)?;
        fs::write(make.join("stderr"), said.as_bytes()).and_then(|()| store::seal(make)).map_err(text)?;
        // Two results of one call with the same inputs are the same; the name says so.
        let mut parts = vec![key.to_owned()];
        parts.extend(made.inputs.iter().map(|(p, i)| format!("{p} {}", i.hash)));
        parts.extend(made.env.iter().map(|(k, v)| format!("{k}={v:?}")));
        if made.bound { parts.push(if made.named.is_empty() { made.home.clone() } else { made.named.join("|") }); }
        made.entry = store::hash(&parts.iter().map(String::as_str).collect::<Vec<_>>());
        let to = store::entry(root, &made.entry);
        if !to.is_dir() { fs::create_dir_all(to.parent().unwrap_or(root)).and_then(|()| fs::rename(make, &to)).map_err(text)?; }
        let entry = made.entry.clone();
        self.note_made_from(&made);
        let to_share = (names.home.everywhere && !made.bound && !self.is_local()).then(|| made.clone());
        store::keep(root, key, made).map_err(text)?;
        if let Some(made) = to_share { shared::remember(root, key, &made); }
        Ok(entry)
    }

    /// Does a file of the result still name a folder of this computer? rustc was told other names, so then the source has asked for one.
    fn names_this_computer(&self, make: &Path, home: &Home) -> std::io::Result<Option<String>> {
        for e in fs::read_dir(make)?.filter_map(Result::ok) {
            let name = e.file_name().to_string_lossy().into_owned();
            // The debug information of what is linked is all about places, and Microsoft's linker leaves two files beside it that nobody reads for a macro.
            if name.ends_with(".d") || self.is_linked() && [".pdb", ".lib", ".exp"].iter().any(|e| name.ends_with(e)) || store::is_ours(&e.file_name()) { continue; }
            let data = fs::read(e.path())?;
            let itself = |end: usize| self.is_linked() && make.file_name().and_then(|n| n.to_str()).is_some_and(|key| data.get(end..end + key.len() + 6).is_some_and(|t| t.eq_ignore_ascii_case(format!("\\make\\{key}").as_bytes())));
            let mut folder = None;
            home.named(&data, |f, end| if !itself(end) { folder.get_or_insert_with(|| f.to_owned()); });
            let folder = folder.or_else(|| home.spelled.iter().find(|(_, f, _)| everywhere::is_wide_in(&data, f)).map(|(_, f, _)| f.clone()));
            if let Some(f) = folder { return Ok(Some(format!("{name} names {f}"))); }
        }
        Ok(None)
    }

    /// Does the result name the project's folder in a place where another checkout would need another name? The names of source files
    /// are no such place: rustc writes them for messages and for the debugger, and the same file lies in the other checkout. But
    /// `env!("CARGO_MANIFEST_DIR")` or a macro can make the folder part of the program. Returns the folders that are named so.
    fn named(&self, make: &Path, files: &BTreeSet<String>, home: &Home, package: &str) -> std::io::Result<Vec<String>> {
        let mut l = BTreeSet::new();
        // For a package in the project's top folder a text with its folder looks like rustc's own note of the working directory.
        let unclear = same(package, home.project()) && self.has_unknown_macros();
        for e in fs::read_dir(make)?.filter_map(Result::ok) {
            let name = e.file_name().to_string_lossy().into_owned();
            if [".pdb", ".d", ".exp", ".lib"].iter().any(|e| name.ends_with(e)) || store::is_ours(&e.file_name()) { continue; }
            let data = fs::read(e.path())?;
            let mut look = |data: &[u8], strict: bool| for (folder, tail) in self.names_of(data, strict, files, home, unclear) {
                if l.is_empty() { log(&format!("{} {}: for this folder only, {name} names {folder}{tail}", self.name, self.kind)); }
                l.insert(folder);
            };
            if name.ends_with(".rlib") {
                for part in crate::objects::code(&data).ok_or_else(|| std::io::Error::other("unknown library format"))? { look(part, true); }
            } else if name.ends_with(".o") { for part in crate::objects::code_of(&data).ok_or_else(|| std::io::Error::other("unknown object format"))? { look(part, true); }
            } else if name.ends_with(".rmeta") { look(&data, false); } else if let Some((meta, code)) = crate::objects::metadata_and_code(&data) {
                for part in meta { look(part, false); }
                for part in code { look(part, true); }
            } else { look(&data, true); }
        }
        Ok(l.into_iter().collect())
    }

    /// Folders of `home` that `data` names, with what follows. In code (`strict`) every place counts, except that the output folder stands in what
    /// is linked, as the place of the debug information. In metadata the names of source files do not count.
    fn names_of(&self, data: &[u8], strict: bool, files: &BTreeSet<String>, home: &Home, unclear: bool) -> Vec<(String, String)> {
        let mut l = Vec::new();
        home.named(data, |folder, end| {
            let tail: String = data[end..].iter().take(400).take_while(|b| (32..127).contains(*b)).map(|b| char::from(*b)).collect();
            let whole = plain(&format!("{folder}{tail}"), home.project());
            let source = files.iter().any(|f| whole.starts_with(f.as_str()));
            let output = whole.starts_with(&plain(&self.out.to_string_lossy(), home.project()));
            let itself = !tail.starts_with(['/', '\\']);
            if if strict { !output } else { !(source || output || itself && !unclear) } { l.push((folder.to_owned(), tail)); }
        });
        l
    }

    /// A library that holds the name of another checkout's folder: is that inside of its code only? What a macro has made of the folder can
    /// be anywhere and in any form, so then it is not certain. What the source makes of it is for the caller to compare.
    fn is_foreign_inside_only(&self, root: &Path, made: &store::Made, here: &Home) -> bool {
        if self.has_unknown_macros() || made.home.split('|').count() != here.folders.len() { return false; }
        let there = Home::new(here.folders.iter().zip(made.home.split('|')).map(|((word, _), f)| (*word, f.to_owned())).collect());
        let files: BTreeSet<String> = made.inputs.keys().map(|f| plain(&there.enter(f.clone(), false), there.project())).collect();
        // rustc writes the working directory into every library. For a package in the project's top folder that cannot be told from its own folder.
        let unclear = std::env::var("CARGO_MANIFEST_DIR").is_ok_and(|v| same(&v, here.project()));
        store::read(&store::entry(root, &made.entry).join(format!("lib{}{}.rmeta", self.name, self.extra))).is_ok_and(|m| self.names_of(&m, false, &files, &there, unclear).is_empty())
    }

    /// `RAVUST_COLD_VERIFY=1`: compiles although a result is kept, and says where the two differ.
    ///
    /// `elsewhere`: it was made in another folder of the project. Then rustc's notes about files differ, and code and data are compared.
    fn verify(&self, kept: &Path, make: &Path, elsewhere: bool, has_words: bool) {
        let mut bad = Vec::new();
        for e in fs::read_dir(kept).into_iter().flatten().filter_map(Result::ok) {
            let name = e.file_name();
            // Microsoft's linker writes the time into what it links.
            if store::is_ours(&name) || self.is_linked() && !name.to_string_lossy().ends_with(".d") { continue; }
            // Kept lists have words in the place of this computer's folders.
            if name.to_string_lossy().ends_with(".d") && has_words { continue; }
            let (Some(old), Some(new)) = (store::read(&e.path()).ok(), fs::read(make.join(&name)).ok()) else { bad.push(name.to_string_lossy().into_owned()); continue; };
            if elsewhere && !name.to_string_lossy().ends_with(".rlib") { continue; }
            if elsewhere && crate::objects::sketch(&old) == crate::objects::sketch(&new) { continue; }
            if old != new && crate::objects::without_run_name(old) != crate::objects::without_run_name(new) { bad.push(name.to_string_lossy().into_owned()); }
        }
        log(&format!("{} {}: verified, {}", self.name, self.kind, if bad.is_empty() { "the same".to_owned() } else { format!("DIFFERENT {}", bad.join(", ")) }));
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    /// Whoever writes a folder down, it is taken out of what is shared.
    #[cfg(windows)]
    #[test]
    fn a_folder_in_every_spelling() {
        let real = std::env::temp_dir().join(format!("Unit-Home-{}", std::process::id()));
        fs::create_dir_all(real.join("Target/Debug")).unwrap();
        let own = fs::canonicalize(&real).unwrap().to_str().unwrap().trim_start_matches(r"\\?\").to_owned();
        // As with `CARGO_TARGET_DIR=x/../Target`.
        let home = Home::new(vec![(PROFILE, format!("{}/x/../Target/Debug", own.replace('\\', "/"))), (OWN, own.clone())]);
        let leave = |t: &str| home.leave(t.to_owned());
        let slashes = own.replace('\\', "/");
        let all = [
            (format!(r"{own}\Target\Debug\deps\x.rlib"), format!(r"{PROFILE}\deps\x.rlib")),
            (format!("{}/target/debug/deps/x.rlib", slashes.to_lowercase()), format!("{PROFILE}/deps/x.rlib")),
            (format!("a {slashes}/x/../Target/Debug, {slashes}/src"), format!("a {PROFILE}, {OWN}/src")),
            (format!(r#""{}\\src\\main.rs""#, own.replace('\\', r"\\")), format!(r#""{OWN}\\src\\main.rs""#)),
            (format!("{slashes}-2/src"), format!("{slashes}-2/src")),
        ].map(|(t, wanted)| (leave(&t), wanted));
        let back = home.enter(all[0].0.clone(), false);
        fs::remove_dir_all(&real).unwrap();
        for (found, wanted) in all { assert_eq!(found, wanted); }
        assert_eq!(back, format!(r"{slashes}/x/../Target/Debug\deps\x.rlib"));
    }

    /// A library that got the names of this folder counts as the kept one it was made from, until that entry is made again.
    #[test]
    fn a_kept_library_that_was_made_again() {
        let root = std::env::temp_dir().join(format!("unit-again-{}", std::process::id()));
        let (entry, library) = (root.join("entry"), root.join("libx.rlib"));
        let kept = entry.join("libx.rlib");
        let make = |text: &str| { let _ = fs::remove_dir_all(&entry); fs::create_dir_all(&entry).unwrap(); fs::write(&kept, text).unwrap(); store::seal(&entry).unwrap(); };
        let hash = |text: &str| blake3::hash(text.as_bytes()).to_hex().to_string();
        make("one");
        fs::write(&library, "one, with the names of this folder").unwrap();
        fs::write(was(&library), format!("{:?}\n{AS_IN}{}\n{}", stamp(&library), kept.display(), store::number(&kept).unwrap())).unwrap();
        let before = id(&library).unwrap();
        make("two");
        let after = id(&library).unwrap();
        fs::remove_dir_all(&root).unwrap();
        assert_eq!([before, after], [hash("one"), hash("one, with the names of this folder")]);
    }
}
