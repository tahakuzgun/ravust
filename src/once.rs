//! Linking the packages once (`docs/link-once.md`). Nearly all of a link is code that never changes: the packages and the standard library. That
//! part is linked once into an image of its own, which always lies at the same address. After an edit only the project's own objects are linked, by
//! `rust-lld`, against the addresses in that image. The image lies in the store, for every folder and every program with the same packages. It is
//! made while nobody builds. Until it is there, and whenever something is not known for certain, the program is linked as cargo does it.

use crate::coff;
use crate::objects::hash64;
use crate::reach::{self, Member};
use crate::seal::Seal;
use crate::state;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// Changes when an image is made in another way.
const FORMAT: &str = "once 13";
/// An object file keeps a fixed address in 32 bits, so both images lie below 4 GB.
const PACKAGES: u64 = 0x2000_0000;
const PROGRAM: u64 = 0x1000_0000;
/// A call reaches 2 GB, counted from the program.
const HIGHEST: u64 = PROGRAM + 0x7000_0000;
const REQUEST: &str = "request.json";
const FAILED: &str = "failed";
/// Names that a package leaves to others, or has only until somebody gives a better one. When the project gives one, the image has the wrong one.
const LEFT: &str = "left-to-others";
/// What an image is made of, so that a program with fewer packages finds it too. First a word for the linker and the allocator, then a line each:
/// `+` may also be in there for others, `!` only for a program that has it as well, because it does something at the start or decides something: it gives a name that
/// another one gives, too. Those with `!` and `=` have to be there in the same order.
const HOLDS: &str = "holds";
/// Objects that do something at the start, a line of names each, first all that packages have and then those that are in the image. The linker takes one only when
/// somebody asks for a name in it, and the image is made for everything that several programs ask for ([`WANTS`]).
const STARTERS: &str = "starters";
const WOKEN: &str = "woken";
/// Where the image has its lists for the start and the end, a line each: the place in the file, and the length ([`is_emptied`]).
const LISTS: &str = "lists";
/// What in there has something for the start or for threads that `symbols.o` did not name when the image was made: a line for each object, with the names that only it gives and hashes of all names that lead to it ([`crate::reach`]).
const LEADS: &str = "leads";
/// The same before it is known which of them are in the image.
const LEADS_ALL: &str = "leads-all";
/// The seal ([`Seal`]) of what was found in the packages themselves, so that a second image of them does not have to look again.
const READ: &str = "read";
const OF_PACKAGES: [&str; 6] = [LEADS_ALL, ASKED, STARTERS, EXPORTS, HOLDS, LEFT];
const WANTS: &str = "wants";
/// What is noted for each kind of an image, under its name with the end of the kind.
const OF_IMAGE: [&str; 4] = [INNER, LISTS, WOKEN, LEADS];
/// Names in the image that are of no package: of C libraries and of the C runtime.
const INNER: &str = "of-others";
/// Crates of the project that packages need, a line each with the name of the library. A person can put a crate from a folder into the place of a package (`[patch]`), and then packages stand above it. It
/// goes into the image as well, in the image of another name that [`NEXT`] says. Beside a program the same list says what the last link has learned.
const NEEDED: &str = "needed";
const NEXT: &str = "next";
/// Packages that go with the project instead: they have something for the start that `symbols.o` does not name, and nothing in the image asks for them. So the linker itself finds out whether it is in the program.
const KEPT_OUT: &str = "kept-out";
/// All of them together must not be larger, because they are linked at every edit.
const MOST_KEPT_OUT: u64 = 32 << 20;
/// Libraries that packages ask for by a name: it, and what was found under it ([`found`]).
const ASKED: &str = "asked";
/// Names that packages give to whoever asks the program for them (`/EXPORT`), a line each: the name, and what it is called inside.
const EXPORTS: &str = "exports";
/// A line in there that is no name: packages have something that has to run after what the project may have.
const LATE: &str = " late";
/// The debug information of all packages needs several times the memory of all the rest (12 GB for Bevy). So there is first an image without it, which
/// nearly every computer can make, and then one with names and lines. Until that is there, a backtrace has no names for functions of packages.
struct Kind { good: &'static str, names: &'static str, end: &'static str, debug: Debug }
#[derive(PartialEq, PartialOrd, Clone, Copy)]
enum Debug { None, /** Names and lines of all functions, for backtraces and stepping. */ Lines, /** The types of their variables too. */ Whole }
const LIGHT: Kind = Kind { good: "good-light", names: "names-light", end: "-light", debug: Debug::None };
const LINES: Kind = Kind { good: "good", names: "names", end: "", debug: Debug::Lines };
const WHOLE: Kind = Kind { good: "good-full", names: "names-full", end: "-full", debug: Debug::Whole };
/// Who works while nobody builds: how it waits for that, whether somebody builds now, and how it starts a program that nobody shall notice.
pub struct Quiet<'a> { pub pause: &'a dyn Fn(), pub is_busy: &'a dyn Fn() -> bool, /** Somebody wants the work to end. */ pub is_stopped: &'a dyn Fn() -> bool, pub low: &'a dyn Fn(&mut std::process::Command) }

/// For tests: `RAVUST_TEST_CARGO` names another program to look for, because on a computer where others build a new cargo starts all the time.
#[cfg(debug_assertions)]
fn cargos() -> Vec<u32> { ravust_os::running(std::env::var(var!("TEST_CARGO")).as_deref().unwrap_or(crate::system::CARGO)) }
#[cfg(not(debug_assertions))]
fn cargos() -> Vec<u32> { ravust_os::running(crate::system::CARGO) }

/// Until no cargo runs, a minute at most: on some computers one always does.
fn no_cargo(quiet: &Quiet<'_>) { for _ in 0..240 { if (quiet.is_stopped)() || cargos().is_empty() { return; } std::thread::sleep(std::time::Duration::from_millis(250)); } }

/// `RAVUST_ONCE=full`: whoever looks into the variables of packages with a debugger.
fn wanted() -> Debug { if std::env::var_os(var!("ONCE")).is_some_and(|v| v == "full") { Debug::Whole } else { Debug::Lines } }

#[derive(PartialEq, Debug)]
pub enum Done { /** The program is where rustc wants it. */ Yes, /** Not for this program. */ No, /** The image was asked for, and the ordinary link follows. */ Later, /** There is none, and it was not asked for, because nobody knows yet whether the link is long. */ Unknown }

/// What the packages' image is made from.
#[derive(Serialize, Deserialize)]
struct Request { frame: String, /** One for each package, and then for the rest. */ parts: Vec<String>, program: String, args: Vec<String>, wants: Vec<String>, packages: Vec<String>, natives: Vec<PathBuf>, shim: String, /** The libraries of the C runtime, when it is linked into the program. */ #[serde(default)] inside: Vec<PathBuf>, /** The words of the programs that ask ([`packages_of`]). */ #[serde(default)] words: Vec<String>, /** What `symbols.o` names in the form of Rust. */ #[serde(default)] first: Vec<String>, /** All Rust libraries as they stand in the call, those of them that are the project's, and what the project asks of itself. */ #[serde(default)] order: Vec<String>, #[serde(default)] own: Vec<String>, #[serde(default)] within: Vec<String>, full: bool, env: BTreeMap<String, String>, cwd: PathBuf, lld: PathBuf }

/// The arguments of one link, sorted.
#[derive(Default)]
struct Parts { out: PathBuf, own: Vec<String>, own_libraries: Vec<String>, packages: Vec<String>, both: Vec<String>, only_own: Vec<String>, natives: Vec<PathBuf>, /** Each part has the exceptions of C++ to itself ([`runtime`]). */ apart: bool, /** The C runtime is linked into the program: its libraries. */ inside: Vec<PathBuf>, /** All Rust libraries as they stand in the call. */ order: Vec<String> }

impl Parts {
    /// Puts libraries of the project with these names to the packages. Is there one? That is never wrong: every object is in one of the parts, and the image is named by what is in it.
    fn give_away(&mut self, names: &HashSet<String>) -> bool {
        let is = |f: &String| Path::new(f).file_name().is_some_and(|n| names.contains(&*n.to_string_lossy()));
        if !self.own_libraries.iter().any(is) { return false; }
        let given: HashSet<String> = self.own_libraries.iter().filter(|f| is(f)).chain(&self.packages).cloned().collect();
        self.own_libraries.retain(|f| !is(f));
        self.packages = self.order.iter().filter(|f| given.contains(*f)).cloned().collect();
        true
    }
    /// The other way round.
    fn keep_out(&mut self, names: &HashSet<String>) -> bool {
        let is = |f: &String| Path::new(f).file_name().is_some_and(|n| names.contains(&*n.to_string_lossy()));
        if !self.packages.iter().any(is) { return false; }
        let own: HashSet<String> = self.packages.iter().filter(|f| is(f)).chain(&self.own_libraries).cloned().collect();
        self.packages.retain(|f| !is(f));
        self.own_libraries = self.order.iter().filter(|f| own.contains(*f)).cloned().collect();
        true
    }
}
/// The names in such a list.
fn needed_in(folder: &Path, list: &str) -> HashSet<String> { fs::read_to_string(folder.join(list)).unwrap_or_default().lines().map(str::to_owned).collect() }

/// What the project's own objects give and want.
#[derive(Default)]
struct Own { /** By the project itself, without C libraries, which are in both links. */ alone: HashSet<String>, starts: bool, /** Objects of libraries that have something for the start. */ starters: Vec<Starter>, /** What `symbols.o` asks for, by its place there. */ asked_first: HashMap<String, usize>, /** Hashes of what the objects of the call ask for. */ asked_by_call: HashSet<u64>, /** The objects of the call and those of the libraries, for [`reach::reached`]. */ members: (Vec<Member>, Vec<Member>), /** What any object may give, and whether nobody can write to it. */ shared: HashMap<String, bool>, gives: HashMap<String, bool>, wants: HashSet<String>, /** What it wants of itself. */ within: Vec<String>, /** What it asks C libraries for that the linker is given by themselves. */ of_c: HashSet<String>, /** Those libraries. */ c: Vec<Native>, shim: Vec<String>, shim_gives: HashSet<String> }

/// `RAVUST_ONCE=1`: for small programs too.
pub fn is_for_all() -> bool { std::env::var_os(var!("ONCE")).is_some_and(|v| v == "1" || v == "full") }
/// `RAVUST_ONCE=0` turns it off.
fn is_on() -> bool { cfg!(windows) && std::env::var_os(var!("ONCE")).is_none_or(|v| v != "0") }

/// What `cargo install` makes leaves the target folder for good, and it can be a development build (`--debug`). No call of rustc says that it is for that, so the question is whether any runs.
fn is_installed() -> bool { ravust_os::running(crate::system::CARGO).into_iter().filter_map(ravust_os::command_line).any(|l| l.split_ascii_whitespace().skip(1).any(|w| w == "install")) }

/// Where a program has its C runtime.
#[derive(PartialEq)]
enum Runtime {
    /// In files of its own.
    Shared,
    /// Its start with its exceptions is linked into the program, and the rest is shared (`static_vcruntime`, every program made with Tauri). Memory, files, `errno`, locales and signals are in the
    /// shared rest. What each part has to itself then is what `vcruntime` keeps for a thread: the exception that is being handled, for `throw;` and `current_exception`, how many are on their way, for
    /// `uncaught_exceptions`, and the translator of `_set_se_translator`. Rust asks for none of them, C++ does ([`of_cpp`], [`APART`]).
    Apart,
    /// All of it is linked into the program (`+crt-static`). It goes into the packages' image, begins the program from there ([`coff::door`]), and is the only one: the project's part is linked without
    /// any library of a C runtime. What the project asks for and the image does not have is an error of the linker then, and the ordinary link follows.
    Inside,
}
fn runtime(args: &[String]) -> Runtime {
    let low: Vec<String> = args.iter().map(|a| a.to_ascii_lowercase()).collect();
    if !low.iter().any(|a| a.contains("libcmt") && !a.contains("nodefaultlib")) { return Runtime::Shared; }
    let is = |flag: &str, name: &str| low.iter().any(|a| a.strip_prefix(['/', '-']).and_then(|a| a.strip_prefix(flag)).is_some_and(|v| v.trim_matches('"').trim_end_matches(".lib") == name));
    let shared = is("nodefaultlib:", "libucrt") && is("nodefaultlib:", "msvcrt") && is("defaultlib:", "ucrt") && !low.iter().any(|a| a.contains("libucrt") && !a.contains("nodefaultlib"));
    if shared { Runtime::Apart } else { Runtime::Inside }
}
/// The libraries of a C runtime that is linked into a program, and one more for C++, which is there only when somebody asks for it. Then those of every other kind: the project's part gets none of all these.
const INSIDE: [&str; 4] = ["libcmt", "libvcruntime", "libucrt", "libcpmt"];
const OTHERS: [&str; 12] = ["libcmtd", "libvcruntimed", "libucrtd", "libcpmtd", "msvcrt", "msvcrtd", "vcruntime", "vcruntimed", "ucrt", "ucrtd", "msvcprt", "msvcprtd"];
/// What a project may ask the C runtime for after its next edit: compilers and Rust's standard library do so for ordinary code. It goes into the image from the beginning.
const USUAL: &str = "memcpy memmove memset memcmp memchr strlen __chkstk _fltused __CxxFrameHandler3 __C_specific_handler _CxxThrowException acos acosh asin asinh atan atan2 atanh cbrt ceil copysign cos cosh erf erfc exp exp2 \
    expm1 fabs fdim floor fma fmod hypot ldexp lgamma lround log log10 log1p log2 nearbyint pow rint round sin sinh sqrt tan tanh tgamma trunc acosf acoshf asinf asinhf atanf atan2f atanhf cbrtf ceilf copysignf cosf coshf erff \
    erfcf expf exp2f expm1f fabsf fdimf floorf fmaf fmodf hypotf ldexpf lgammaf lroundf logf log10f log1pf log2f nearbyintf powf rintf roundf sinf sinhf sqrtf tanf tanhf tgammaf truncf";
/// Names of the C runtime that every image has to itself. The project's part never gets those of the other one: whoever asks for more of them than [`coff::thread_locals`] gives keeps the ordinary link.
fn is_of_each(name: &str) -> bool { ["_tls_", "__tls_", "__dyn_tls_", "__xl_", "__xc_", "__xi_", "__xp_", "__xt_", "__xd_", "_load_config_", "__ImageBase"].iter().any(|p| name.starts_with(p)) }
/// Names of packages that tell the parts of such a program from one another.
const APART: &[&str] = &["uncaught_exception", "_set_se_translator"];
/// A name in the form that only C++ writes. Rust's panics have the type of all types.
fn of_cpp(name: &str) -> bool { name.starts_with('?') && name != "??_7type_info@@6B@" }

/// The linker that comes with Rust and makes both parts anyway. What it is asked for has the same form as for Microsoft's.
fn is_rust_lld(program: &str) -> bool { Path::new(program).file_stem().is_some_and(|n| n.eq_ignore_ascii_case("rust-lld")) }
/// Can a program be made in two parts whose linker is this one?
pub fn takes(program: &str) -> bool { crate::linker::is_microsofts(program) || is_rust_lld(program) }
/// It is several linkers in one, and the first two words say which.
fn after_flavor(args: &[String]) -> &[String] { match args { [a, b, rest @ ..] if a == "-flavor" && b == "link" => rest, _ => args } }

/// `Err`: why it is not known whether the program can be linked in two parts.
fn sort(program: &str, args: &[String], dir: &Path, places: &Places) -> Result<Parts, String> {
    let has = |w: &str| args.iter().any(|a| a.eq_ignore_ascii_case(w));
    if !takes(program) { return Err("another linker".into()); }
    let kind = runtime(args);
    let mut p = Parts { apart: kind == Runtime::Apart, ..Parts::default() };
    if kind == Runtime::Inside { p.inside = INSIDE[..3].iter().map(|n| places.any(n).ok_or_else(|| format!("the C runtime is linked into the program, and {n}.lib is not found"))).collect::<Result<_, _>>()?; }
    let root = dir.parent().ok_or("no folder")?;
    let folder = root.parent().and_then(Path::file_name).unwrap_or_default();
    // Cargo's name for the folder of `dev` and `test`. There the project's own crates may be optimised as well, as Bevy advises; functions with the same code are then not made one.
    if folder == "release" || !has("/DEBUG") || !(has("/OPT:REF,NOICF") || has("/OPT:REF,ICF") && folder == "debug") { return Err("not a development build".into()); }
    if is_installed() { return Err("cargo installs a program".into()); }
    for a in args {
        let low = a.to_ascii_lowercase();
        if let Some(rest) = low.strip_prefix(['/', '-']) {
            let (flag, value) = rest.split_once(':').map_or((rest, ""), |(f, _)| (f, &a[f.len() + 2..]));
            match flag {
                "out" => p.out = value.into(),
                "debug" | "opt" | "nologo" | "wx" => {}
                "libpath" => p.both.push(a.clone()),
                "nodefaultlib" if !value.is_empty() => p.both.push(a.clone()),
                "defaultlib" => { p.natives.extend(places.find(value)); p.both.push(a.clone()); }
                "nxcompat" | "ignore" => p.both.push(a.clone()),
                "pdbaltpath" => p.both.push(a.clone()),
                // rustc writes the files for the debugger into a new folder for each link.
                "subsystem" | "entry" | "stack" | "heap" | "natvis" => p.only_own.push(a.clone()),
                _ => return Err(format!("the linker's argument {a}")),
            }
            continue;
        }
        let file = Path::new(a);
        match file.extension().and_then(|e| e.to_str()).unwrap_or_default().to_ascii_lowercase().as_str() {
            "o" | "obj" => p.own.push(a.clone()),
            "rlib" => { p.order.push(a.clone()); if is_own(file, root) { p.own_libraries.push(a.clone()); } else { p.packages.push(a.clone()); } }
            // Compiled resources go into both parts, whatever the file is called: a package that asks its own image for an icon finds it there, and the project finds it in the program.
            "res" if !is_resource(&if file.is_absolute() { file.to_owned() } else { places.cwd.join(file) }) => return Err(format!("the file {a}")),
            "lib" | "a" | "res" => {
                if file.is_absolute() { p.natives.push(file.to_owned()); } else { p.natives.extend(places.find(a)); }
                p.both.push(a.clone());
            }
            _ => return Err(format!("the file {a}")),
        }
    }
    if p.out.extension().is_none_or(|e| !e.eq_ignore_ascii_case("exe")) { return Err("the result is no program".into()); }
    if p.own.is_empty() || p.packages.is_empty() { return Err("nothing to split".into()); }
    Ok(p)
}

/// Where the linker looks for a library that is named without a folder: where it was started, then the folders of the call, then those of the variable `LIB`.
struct Places { cwd: PathBuf, folders: Vec<PathBuf> }
impl Places {
    fn new(args: &[String], cwd: &Path, env: &BTreeMap<String, String>) -> Self {
        let more = args.iter().filter(|a| a.get(1..9).is_some_and(|f| f.eq_ignore_ascii_case("libpath:"))).map(|a| PathBuf::from(a[9..].trim_matches('"')));
        let lib = env.get("LIB").cloned().or_else(|| std::env::var("LIB").ok()).unwrap_or_default();
        Self { cwd: cwd.to_owned(), folders: more.chain(std::env::split_paths(&lib).filter(|f| !f.as_os_str().is_empty())).collect() }
    }
    /// `None`: it is one of the system, or there is none.
    fn find(&self, name: &str) -> Option<PathBuf> { self.any(name).filter(|f| !f.parent().is_some_and(crate::same::is_of_the_system)) }
    fn any(&self, name: &str) -> Option<PathBuf> {
        let name = name.trim_matches('"');
        let name = if Path::new(name).extension().is_none() { format!("{name}.lib") } else { name.to_owned() };
        std::iter::once(&PathBuf::new()).chain(&self.folders).map(|f| self.cwd.join(f).join(&name)).find(|f| f.is_file())
    }
}

/// The libraries of a call that are neither the system's nor Rust's, and those that the words of an object ask for.
pub fn natives(args: &[String], cwd: &Path, env: &BTreeMap<String, String>) -> impl Fn(&[u8]) -> Vec<PathBuf> {
    let places = Places::new(args, cwd, env);
    let called: Vec<String> = args.iter().filter_map(|a| if a.starts_with('/') { asked_library(a) } else { Path::new(a).extension().is_some_and(|e| e.eq_ignore_ascii_case("lib")).then(|| a.clone()) }).collect();
    move |words| {
        let asked: Vec<String> = if words.is_empty() { called.clone() } else { linker_words(&String::from_utf8_lossy(words)).iter().filter_map(|w| asked_library(w)).collect() };
        let mut out: Vec<PathBuf> = Vec::new();
        for f in asked.iter().filter_map(|n| places.find(n)) { if !out.contains(&f) { out.push(f); } }
        out
    }
}
fn asked_library(word: &str) -> Option<String> { word.split_once(':').filter(|w| w.0.get(1..).is_some_and(|f| f.eq_ignore_ascii_case("defaultlib"))).map(|w| w.1.to_owned()) }

/// How a library that is no package stands in the image's list.
pub fn of_native(f: &Path) -> Result<String, String> {
    Ok(format!("{} {}", f.file_name().unwrap_or_default().to_string_lossy(), crate::slots::content(f).map(|c| c.to_string()).or_else(|| state::hash_file(f)).ok_or_else(|| format!("{} cannot be read", f.display()))?))
}
/// What a name for the linker stands for now, `-` for one of the system.
fn found(places: &Places, name: &str) -> String { places.find(name).map_or_else(|| "-".into(), |f| of_native(&f).unwrap_or_default()) }

/// A crate of the project, or anything whose origin is not certain. Packages come from the store, where they have one time, or with the compiler.
fn is_own(library: &Path, root: &Path) -> bool {
    if library.ancestors().any(|a| a.ends_with("lib/rustlib")) { return false; }
    let managed = crate::wrapper::unit_of(library).and_then(|u| Some(root.join(u.file_name()?).join("state.json").is_file())).unwrap_or(false);
    managed || !fs::metadata(library).and_then(|m| m.modified()).is_ok_and(|t| t == std::time::UNIX_EPOCH + state::SHARED)
}

/// Twice in every program and harmless: constants whose name is their value, and the type of a panic, which Windows compares by its name.
/// Names that C++ lets every object give, and that may be there in both parts. Any other one is refused, a function as well: libraries of C++ use the address of a constant or of a function to tell types apart, and that has to be the
/// same one in the whole program. These nobody uses so:
/// * What the compiler makes itself: types (`??_R`) and what is thrown (`_CT`, `_CTA`, `_TI`), which the runtime compares by name, texts, whose place is never promised, and numbers.
/// * Functions of the namespace `std` itself, and its tables of functions. Not its constants: an `error_category` is one, and is told apart by its address. What a function keeps for itself has a name of its own, and is refused by that.
/// * Five of the runtime's headers. Two variables stay 0. They stand for the note which commands the processor has when nobody gives that one, and only choose the quicker way. One says how `printf` reads a text, and the beginning of a
///   program and that of a library both set it to the same (`is_shared`: each part has such a beginning).
fn may_be_in_both(name: &str, is_code: bool, is_fixed: bool, is_shared: bool) -> bool {
    match name {
        "??2@YAPEAX_KPEAX@Z" | "_Avx2WmemEnabledWeakValue" | "__isa_available_default" => true,
        "__local_stdio_printf_options" | "_vfprintf_l" | "?_OptionsStorage@?1??__local_stdio_printf_options@@9@4_KA" => is_shared,
        _ => name.starts_with("??_R0") || is_fixed && (["_CT??_R0", "_CTA", "_TI", "??_R", "??_C@"].iter().any(|p| name.starts_with(p)) || may_be_twice(name) || (is_code || name.starts_with("??_7")) && name.starts_with('?') && ravust_os::cpp_name(name).is_some_and(|n| n.starts_with("std::"))),
    }
}
fn may_be_twice(name: &str) -> bool { ["__real@", "__xmm@", "__ymm@", "__zmm@"].iter().any(|p| name.starts_with(p)) || name.ends_with("___rust_panic_type_info") }

fn is_resource(file: &Path) -> bool {
    use std::io::Read;
    let mut d = [0; 8];
    fs::File::open(file).and_then(|mut f| f.read_exact(&mut d)).is_ok() && coff::is_resource(&d)
}

/// A C library that is no part of a crate: names that its own code and variables have, and names it asks for. What it only hands on from a DLL is not among them, that may be there twice.
struct Native { name: String, gives: HashSet<String>, wants: HashSet<String> }
impl Native {
    fn read(f: &Path) -> Result<Self, String> {
        let mut n = Self { name: f.file_name().unwrap_or_default().to_string_lossy().into_owned(), gives: HashSet::new(), wants: HashSet::new() };
        let d = fs::read(f).map_err(|e| format!("{}: {e}", f.display()))?;
        if coff::is_resource(&d) { return Ok(n); }
        for (_, m) in coff::members(&d).ok_or_else(|| format!("{} has an unknown form", f.display()))? {
            if coff::import_table(m).is_some() { continue; }
            let o = coff::read(m).ok_or_else(|| format!("{} has an unknown form", f.display()))?;
            n.gives.extend(o.gives.into_iter().map(|g| g.0));
            n.wants.extend(o.wants);
        }
        Ok(n)
    }
}
/// The linker would put such a library into both parts, and what it counts or keeps would be there twice. Nothing tells whether it keeps anything: a variable of C can have no name. So both parts must not
/// use the same one, not by way of another library either. `asked`: what the project's part wants. `inner`: what the image has that is of no package.
fn is_twice(c: &[Native], asked: &HashSet<String>, inner: &HashSet<&str>) -> Option<String> {
    let mut used: Vec<bool> = c.iter().map(|n| n.gives.iter().any(|g| asked.contains(g))).collect();
    loop {
        let more: Vec<usize> = (0..c.len()).filter(|i| !used[*i] && c.iter().zip(&used).any(|(n, u)| *u && n.wants.iter().any(|w| c[*i].gives.contains(w)))).collect();
        if more.is_empty() { break; }
        for i in more { used[i] = true; }
    }
    c.iter().zip(used).find(|(n, u)| *u && n.gives.iter().any(|g| inner.contains(g.as_str()))).map(|(n, _)| n.name.clone())
}

impl Own {
    fn read(p: &Parts) -> Result<Self, String> {
        let files: Vec<(&str, bool)> = p.own.iter().map(|f| (f.as_str(), true)).chain(p.own_libraries.iter().map(|f| (f.as_str(), false))).chain(p.natives.iter().filter_map(|f| Some((f.to_str()?, false)))).collect();
        let read = state::for_each(&files, |(f, alone)| {
            let d = fs::read(f).map_err(|e| format!("{f}: {e}"))?;
            let strange = || format!("{f} has an unknown form");
            if coff::is_resource(&d) { return Ok(Vec::new()); }
            let with = |o: coff::Object| { let m = Member::of(&o); (o, m) };
            if *alone { return Ok(vec![with(coff::read(&d).ok_or_else(strange)?)]); }
            coff::members(&d).ok_or_else(strange)?.into_iter().map(|(at, m)| coff::read(m).map(|o| with(coff::Object { at, ..o })).ok_or_else(strange)).collect::<Result<Vec<_>, String>>()
        });
        let mut own = Self::default();
        let (mut call, mut libraries) = (Vec::new(), Vec::new());
        for (i, ((f, alone), objects)) in files.iter().zip(read).enumerate() {
            for (o, member) in objects? {
                if *alone { call.push(member); } else { libraries.push(member); }
                // rustc writes it for each program, with everything that has to be in it although nobody may ask for it. It is the first file of the call.
                if i == 0 && Path::new(f).file_name().is_some_and(|n| n == "symbols.o") { own.asked_first = o.wants.iter().cloned().zip(0..).collect(); }
                if let Some(s) = o.odd { return Err(format!("the section {s}, which not every program has")); }
                if *alone && o.gives.iter().any(|g| g.0.ends_with("___rust_alloc")) { own.shim.push((*f).to_owned()); own.shim_gives.extend(o.gives.iter().map(|g| g.0.clone())); }
                // Those of the packages run first now. That is no other order only where nobody asks for one.
                if let Some(s) = o.starts.iter().find(|s| s.starts_with(".CRT$XC") && s.as_str() < ".CRT$XCU" || s.starts_with(".CRT$XI")) { return Err(format!("{s}, which has to run before the packages")); }
                if p.apart && let Some(n) = o.gives.iter().map(|g| &g.0).chain(&o.wants).find(|n| of_cpp(n)) { return Err(format!("C++ in the project ({n}), and each part would have its own exceptions")); }
                // The runtime in the image asks the project's part only for what every compiler writes for the start ([`coff::first`]), and not for the end or for a thread.
                if !p.inside.is_empty() && let Some(s) = o.starts.iter().find(|s| *s != ".CRT$XCU") { return Err(format!("the C runtime is linked into the program, and the project has {s}, which it would not run")); }
                // Windows calls these before the program begins, and the packages are not there yet.
                if let Some(s) = o.starts.iter().find(|s| s.starts_with(".CRT$XL")) { return Err(format!("the project has {s}, which runs before the packages are there")); }
                own.starts |= o.starts.iter().any(|s| s.starts_with(".CRT$XC"));
                if *alone { own.asked_by_call.extend(o.wants.iter().map(|n| hash64(n.as_bytes()))); }
                // Whether it is written to, for those that any object may give.
                own.shared.extend(o.any.iter().filter(|n| !n.starts_with("_R") && !n.starts_with("_ZN")).map(|n| (n.clone(), o.fixed.contains(n))));
                if !*alone && o.starts.iter().any(|s| s.starts_with(".CRT$XC")) { own.starters.push(Starter { library: (*f).to_owned(), names: o.gives.iter().map(|g| g.0.clone()).collect(), any: o.any.clone(), begin: Begin::Own((*f).to_owned(), o.at) }); }
                if !p.natives.iter().any(|n| n.as_os_str() == *f) { own.alone.extend(o.gives.iter().map(|g| g.0.clone())); }
                for (n, data) in o.gives { *own.gives.entry(n).or_default() |= data; }
                // What a C library asks another one for is asked only when the project uses the first one ([`is_twice`]).
                if !p.natives.iter().any(|n| n.as_os_str() == *f) { own.of_c.extend(o.wants.iter().cloned()); }
                own.wants.extend(o.wants);
            }
        }
        own.members = (call, libraries);
        // The door to the allocator is made for each program, and the packages go through it. Behind it has to be one of theirs.
        let [shim] = &own.shim[..] else { return Err("no allocator, or several".into()) };
        let d = fs::read(shim).map_err(|e| e.to_string())?;
        if let Some(n) = coff::read(&d).into_iter().flat_map(|o| o.wants).find(|n| own.gives.contains_key(n)) { return Err(format!("an allocator of the project ({n})")); }
        let mut given = std::mem::take(&mut own.wants);
        own.c = p.natives.iter().map(|f| Native::read(f)).collect::<Result<_, _>>()?;
        own.of_c.retain(|n| own.c.iter().any(|c| c.gives.contains(n)));
        own.within = given.iter().filter(|n| !own.shim_gives.contains(*n) && own.gives.contains_key(*n)).cloned().collect();
        given.retain(|n| own.shim_gives.contains(n) || !own.gives.contains_key(n));
        own.wants = given;
        Ok(own)
    }
}

/// Words for everything that goes into the packages' image: the linker with the allocator, and one for each part. The names that a program wants are no part of it: what the image lacks comes out
/// of the packages into the program.
fn key(program: &str, p: &Parts, own: &Own) -> Result<(String, Vec<String>), String> {
    let _t = state::timed("packages' key", "");
    let of = state::for_each(&p.packages, of_package);
    let mut parts = Vec::new();
    for (f, o) in p.packages.iter().zip(of) { parts.push(o.ok_or_else(|| format!("{f} cannot be read"))?); }
    // Not where a library lies: that is another place in every checkout, and rustc writes some of them into a new folder for each link.
    parts.extend(p.both.iter().filter(|a| !a.to_ascii_lowercase().starts_with("/libpath") && !Path::new(a).is_absolute()).cloned());
    for f in &p.natives { parts.push(of_native(f)?); }
    let allocator = own.shim.first().and_then(|s| fs::read(s).ok()).and_then(|d| coff::code_of(&d)).map(|c| blake3::hash(&c).to_hex().to_string()).ok_or("the allocator has an unknown form")?;
    let mut frame = vec![FORMAT.to_owned(), format!("{:?}", state::stamp(Path::new(program))), allocator];
    if !p.inside.is_empty() { frame.push("the C runtime inside 2".into()); frame.extend(p.inside.iter().map(|f| format!("{} {:?}", f.display(), state::stamp(f)))); }
    Ok((crate::cold::hash(&frame.iter().map(String::as_str).collect::<Vec<_>>()), parts))
}

/// How a package stands in the image's list.
fn of_package(f: &String) -> Option<String> {
    let file = Path::new(f);
    let name = file.file_name().unwrap_or_default().to_string_lossy().into_owned();
    crate::slots::content(file).map(|c| format!("{name} {c}")).or_else(|| state::stamp(file).map(|s| format!("{name} {} {}", s.0, s.1)))
}
fn name_for(frame: &str, parts: &[String]) -> String { crate::cold::hash(&std::iter::once(frame).chain(parts.iter().map(String::as_str)).collect::<Vec<_>>()) }

/// An image that was made for more packages than this program has. `better`: only one with names and lines.
fn larger(store: &Path, frame: &str, parts: &[String], better: bool) -> Option<PathBuf> {
    fs::read_dir(store).ok()?.filter_map(Result::ok).map(|e| e.path()).filter(|i| [&WHOLE, &LINES, &LIGHT].iter().any(|k| (!better || k.debug != Debug::None) && i.join(k.good).is_file())).find(|i| {
        let Ok(t) = fs::read_to_string(i.join(HOLDS)) else { return false };
        let mut lines = t.lines();
        if lines.next() != Some(frame) { return false; }
        serves(lines, parts)
    })
}

/// Is an image with this list ([`HOLDS`]) what an ordinary link of `parts` would make of them? A library may stand there twice.
fn serves<'a>(list: impl Iterator<Item = &'a str>, parts: &[String]) -> bool {
    let mine: HashSet<&str> = parts.iter().map(String::as_str).collect();
    let (mut there, mut order) = (HashSet::new(), Vec::new());
    for l in list {
        let (Some(sign), Some(part)) = (l.get(..1), l.get(1..)) else { return false };
        if !mine.contains(part) { if sign == "!" { return false; } continue; }
        if there.insert(part) && sign != "+" { order.push(part); }
    }
    let ordered: HashSet<&str> = order.iter().copied().collect();
    let mut seen = HashSet::new();
    there.len() == mine.len() && parts.iter().map(String::as_str).filter(|p| ordered.contains(p) && seen.insert(*p)).eq(order.iter().copied())
}

fn store() -> Option<PathBuf> { crate::cold::root().filter(|r| r.is_dir()).map(|r| r.join("once")) }
/// Never the same one twice. The program asks Windows for the image by this name, so it can only start with the one whose addresses it has. An
/// image that is made again for the same packages may have others.
fn new_name(key: &str, kind: &Kind) -> String {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos());
    format!("packages-{}{}", &crate::cold::hash(&[key, kind.end, &now.to_string(), &std::process::id().to_string()])[..16], kind.end)
}
fn name_of(image: &Path, kind: &Kind) -> Option<String> { title_in(&Seal::read(image, kind.good)?) }
fn title_in(seal: &Seal) -> Option<String> { seal.head().lines().next().map(str::to_owned) }

/// An image and all that was noted about it, as it was when it was sealed.
struct Whole { title: String, names: Names, texts: HashMap<&'static str, String> }
impl Whole {
    /// `Ok(None)`: something of it is damaged or gone. Length and time of every file are asked for at each link, and what is read is compared with its hash. The image itself is read only before it gets a place beside a
    /// program where it was not, and when somebody did something to it since this program was linked last: `out` and `dir` say where. `Err`: it cannot be read now.
    fn open(image: &Path, kind: &Kind, out: &Path, dir: &Path) -> Result<Option<Self>, String> {
        let _t = state::timed("addresses", "");
        let Some(seal) = Seal::read(image, kind.good).filter(|s| s.is_there(image)) else { return Ok(None) };
        let Some(title) = title_in(&seal) else { return Ok(None) };
        let take = |n: &str| seal.take(image, n).map_err(|e| format!("{n} of the packages' image cannot be read: {e}"));
        let mut texts = HashMap::new();
        for n in [LEFT, ASKED, EXPORTS, HOLDS] { let Some(t) = take(n)?.and_then(|t| String::from_utf8(t).ok()) else { return Ok(None) }; texts.insert(n, t); }
        for n in OF_IMAGE { let Some(t) = take(&format!("{n}{}", kind.end))?.and_then(|t| String::from_utf8(t).ok()) else { return Ok(None) }; texts.insert(n, t); }
        let Some(names) = take(kind.names)?.and_then(Names::from) else { return Ok(None) };
        if (is_new(image, &title, out, dir) || !is_seen(image, &title, dir)) && !is_whole(&seal, image, &title)? { return Ok(None); }
        Ok(Some(Self { title, names, texts }))
    }
    fn text(&self, name: &str) -> &str { self.texts.get(name).map_or("", String::as_str) }
}
/// Is the image what it was? All of it is read for that.
fn is_whole(seal: &Seal, image: &Path, title: &str) -> Result<bool, String> { let _t = state::timed("is the packages' image whole", ""); seal.is_whole(image, &format!("{title}.dll")).map_err(|e| format!("the packages' image cannot be read: {e}")) }
/// Does it get a place beside a program where it was not?
fn is_new(image: &Path, title: &str, out: &Path, dir: &Path) -> bool { missing(image, title, out, dir).iter().any(|(f, _)| f.extension().is_some_and(|e| e == "dll")) }

/// Beside a program: the image that it was linked with last, and when Windows saw the last change of that file. Nobody can set that time, but a second name for the file is a change, too.
const SEEN: &str = "seen";
fn state_of(image: &Path, title: &str) -> Option<String> { Some(format!("{title} {}", ravust_os::change_time(&image.join(title).with_extension("dll"))?)) }
fn is_seen(image: &Path, title: &str, dir: &Path) -> bool { state_of(image, title).is_some_and(|s| fs::read_to_string(dir.join("once").join(SEEN)).is_ok_and(|t| t == s)) }

/// A damaged image is used by nobody any more, and the next link asks for a new one. The files themselves go when that is made.
fn spoil(image: &Path, kind: &Kind) -> Result<(), String> {
    crate::cold::log(&format!("packages' image {}{}: a file of it is damaged or gone, so it is made again", image.file_name().unwrap_or_default().to_string_lossy().get(..16).unwrap_or_default(), kind.end));
    match fs::remove_file(image.join(kind.good)) { Err(e) if image.join(kind.good).exists() => Err(format!("the packages' image is damaged and cannot be removed: {e}")), _ => Ok(()) }
}

/// Addresses by name: a hash of the name and the place, sorted. A program asks for some hundred of more than a million.
struct Names(Vec<u8>);
const ENTRY: usize = 20;
fn mark(name: &[u8]) -> [u8; 16] { let mut m = [0; 16]; m.copy_from_slice(&blake3::hash(name).as_bytes()[..16]); m }
impl Names {
    fn from(d: Vec<u8>) -> Option<Self> { (d.len() % ENTRY == 0 && !d.is_empty()).then_some(Self(d)) }
    fn find(&self, name: &str) -> Option<u32> {
        let m = mark(name.as_bytes());
        let (mut low, mut high) = (0, self.0.len() / ENTRY);
        while low < high {
            let mid = (low + high) / 2;
            let e = &self.0[mid * ENTRY..(mid + 1) * ENTRY];
            match e[..16].cmp(&m) { std::cmp::Ordering::Less => low = mid + 1, std::cmp::Ordering::Greater => high = mid, std::cmp::Ordering::Equal => return Some(u32::from_le_bytes([e[16], e[17], e[18], e[19]])) }
        }
        None
    }
    fn write(file: &Path, mut all: Vec<([u8; 16], u32)>) -> std::io::Result<()> {
        all.sort_unstable();
        all.dedup_by_key(|e| e.0);
        state::write_atomic(file, &all.iter().flat_map(|(m, a)| m.iter().copied().chain(a.to_le_bytes())).collect::<Vec<u8>>())
    }
}

/// `is_long`: whether the ordinary link takes long, when that is known.
pub fn link(program: &str, args: &[String], dir: &Path, cwd: Option<&Path>, env: &BTreeMap<String, String>, is_long: Option<bool>) -> Done {
    let args = after_flavor(args);
    let is_long = if is_for_all() { Some(true) } else { is_long };
    if !is_on() || is_long == Some(false) { return Done::No; }
    let name = dir.file_name().unwrap_or_default().to_string_lossy().into_owned();
    match attempt(program, args, dir, cwd, env, is_long.is_some()) {
        Ok(d) => d,
        // Of a program whose link may be short nobody wants to hear it.
        Err(_) if is_long.is_none() => Done::No,
        Err(why) => { crate::cold::log(&format!("{name}: linked as always: {why}")); Done::No }
    }
}

/// A word for the packages of a link, by their names and times and not by the folder: those that are shared, and what comes with the compiler. Made for every link, so nothing is read.
pub fn packages_of(args: &[String]) -> String {
    let rlibs = args.iter().filter(|a| a.ends_with(".rlib")).filter_map(|a| Some((a, state::stamp(Path::new(a))?, fs::metadata(a).ok()?.modified().ok()?)));
    let all: Vec<String> = rlibs.filter(|(a, _, time)| *time == std::time::UNIX_EPOCH + state::SHARED || Path::new(a).ancestors().any(|p| p.ends_with("lib/rustlib"))).map(|(a, s, _)| format!("{} {s:?}", Path::new(a).file_name().unwrap_or_default().to_string_lossy())).collect();
    crate::cold::hash(&all.iter().map(String::as_str).collect::<Vec<_>>())
}

/// In the store, beside the images: for the packages of a program ([`packages_of`]) the image that no program can be linked with, whatever is in the project. The quiet work finds that out, so nobody has to read the project's
/// objects for it.
const REFUSED: &str = "once-refused";
/// In such an image, when it could be made: why.
const REFUSES: &str = "refuses";
pub fn refuses(packages: &str) -> bool {
    if !is_on() || is_for_all() || packages.is_empty() { return false; }
    let Some(root) = crate::cold::root() else { return false };
    fs::read_to_string(root.join(REFUSED).join(packages)).is_ok_and(|i| is_name(&i) && [REFUSES, FAILED].iter().any(|f| root.join("once").join(&i).join(f).is_file()))
}
fn is_name(image: &str) -> bool { !image.is_empty() && image.bytes().all(|b| b.is_ascii_hexdigit()) }
fn refuse_all(image: &Path, r: &Request) {
    let (Some(name), Some(root)) = (image.file_name(), image.parent().and_then(Path::parent)) else { return };
    let d = root.join(REFUSED);
    let _ = fs::create_dir_all(&d);
    for w in &r.words { let _ = state::write_atomic(&d.join(w), name.to_string_lossy().as_bytes()); }
}

/// Lies beside a program that is compiled with `--cfg dev`.
const FOR_HERE: &str = "for-here";
/// `tauri build` puts the program into an installer, also a development build (`--debug`), and nothing else: on the other computer the packages would be
/// missing. It also writes into a variable of the tauri crate in there. The only thing that tells it from `cargo build` and `tauri dev` is this word, which
/// Tauri's build script sets for those two.
pub fn note_call(dir: &Path, args: &[String]) {
    let file = dir.join(FOR_HERE);
    let _ = if args.windows(2).any(|a| a[0] == "--cfg" && a[1] == "dev") { fs::write(file, b"") } else { fs::remove_file(file) };
}
pub fn is_for_an_installer(args: &[String], dir: &Path) -> bool {
    !dir.join(FOR_HERE).exists() && args.iter().filter_map(|a| Path::new(a).file_name()).any(|n| { let n = n.to_string_lossy(); n.starts_with("libtauri-") && n.ends_with(".rlib") })
}

fn attempt(program: &str, args: &[String], dir: &Path, cwd: Option<&Path>, env: &BTreeMap<String, String>, may_ask: bool) -> Result<Done, String> {
    let _t = state::timed("own part", &dir.file_name().unwrap_or_default().to_string_lossy());
    let Some(store) = store() else { return Ok(Done::No) };
    // More arguments, which nobody reads here.
    if let Some(v) = ["LINK", "_LINK_"].into_iter().find(|v| env.get(*v).is_some_and(|t| !t.is_empty()) || std::env::var_os(v).is_some_and(|t| !t.is_empty())) { return Err(format!("the variable {v}")); }
    if is_for_an_installer(args, dir) { return Err("a program with Tauri that is not built for this computer alone (`--cfg dev` is missing)".into()); }
    let places = Places::new(args, &match cwd { Some(c) => c.to_owned(), None => std::env::current_dir().map_err(|e| e.to_string())? }, env);
    let mut p = sort(program, args, dir, &places)?;
    let (mut needed, mut kept_out) = (needed_in(dir, NEEDED), needed_in(dir, KEPT_OUT));
    p.give_away(&needed);
    p.keep_out(&kept_out);
    let mut rounds = 0;
    let (own, frame, parts, mine) = loop {
        let own = { let _t = state::timed("own objects", ""); Own::read(&p)? };
        let (frame, parts) = key(program, &p, &own)?;
        let image = store.join(name_for(&frame, &parts));
        // Packages stand above crates of the project. That was found out when the image was made.
        let (more, out) = (needed_in(&image, NEEDED), needed_in(&image, KEPT_OUT));
        let is_other = p.give_away(&more) | p.keep_out(&out);
        if !is_other { break (own, frame, parts, image); }
        rounds += 1;
        if rounds > 8 { return Err("it is not known which crates go with the packages".into()); }
        for (list, all, new) in [(NEEDED, &mut needed, more), (KEPT_OUT, &mut kept_out, out)] {
            if new.is_empty() { continue; }
            all.extend(new);
            let _ = state::write_atomic(&dir.join(list), all.iter().map(|n| format!("{n}\n")).collect::<String>().as_bytes());
        }
    };
    // The one that is made for this program goes first, then one with more in it. One that is damaged goes, and what is left is looked at again.
    let (image, borrowed, there) = loop {
        let exact = [WHOLE.good, LINES.good].iter().any(|g| mine.join(g).is_file());
        let other = if exact { None } else { larger(&store, &frame, &parts, true).or_else(|| if mine.join(LIGHT.good).is_file() { None } else { larger(&store, &frame, &parts, false) }) };
        let (borrowed, image) = (other.is_some(), other.unwrap_or_else(|| mine.clone()));
        if let Ok(why) = fs::read_to_string(image.join(FAILED)) { return Err(format!("the packages cannot be linked alone: {why}")); }
        let Some(kind) = [&WHOLE, &LINES, &LIGHT].into_iter().find(|k| image.join(k.good).is_file()) else { break (image, borrowed, None) };
        if let Some(w) = Whole::open(&image, kind, &p.out, dir)? { break (image, borrowed, Some((kind, w))); }
        spoil(&image, kind)?;
    };
    let lld = p.packages.iter().find_map(|f| Path::new(f).ancestors().find(|a| a.ends_with("x86_64-pc-windows-msvc"))).map(|t| t.join("bin/rust-lld.exe")).filter(|l| l.is_file()).ok_or("no rust-lld beside the compiler")?;
    if there.is_none() && !may_ask { return Ok(Done::Unknown); }
    if !borrowed && there.as_ref().is_none_or(|(k, _)| k.debug < wanted()) { ask(&image, (&frame, &parts), &packages_of(args), program, &p, &own, cwd, env, &lld).map_err(|e| format!("the packages' image cannot be asked for: {e}"))?; }
    let Some((kind, whole_image)) = there else {
        crate::cold::log(&format!("{}: linked as always: the packages' image is not made yet", dir.file_name().unwrap_or_default().to_string_lossy()));
        return Ok(Done::Later);
    };
    let (names, title) = (&whole_image.names, &whole_image.title);
    let left = whole_image.text(LEFT);
    for l in whole_image.text(ASKED).lines() { if let Some((name, was)) = l.split_once('\t') && found(&places, name) != was { return Err(format!("a package asks for {name}, and here that is another library")); } }
    if let Some(n) = left.lines().find(|n| own.alone.contains(*n) && !own.shim_gives.contains(*n)) { return Err(format!("the project gives {n}, which a package leaves to others")); }
    if own.starts && p.inside.is_empty() && left.lines().any(|n| n == LATE) { return Err("something of the project has to run before something of a package".into()); }
    if p.apart && let Some(n) = left.lines().find(|n| APART.iter().any(|a| n.contains(a))) { return Err(format!("a package asks for {n}, and each part would have its own exceptions")); }
    let woken: Vec<Starter> = whole_image.text(WOKEN).lines().map(|l| Starter::read(l, &p, &parts)).collect::<Option<_>>().ok_or("what runs at the start cannot be read")?;
    // The image has what any object of the project asks for, or did once. Whether this program takes such an object is another question, and what it would not take must not run. What `symbols.o` names is always taken.
    // For the rest somebody who is in the program for certain has to ask for something that leads there.
    let leads: Vec<(&str, HashSet<u64>)> = whole_image.text(LEADS).lines().map(|l| { let (names, asked) = l.split_once('\t')?; Some((names, asked.split_ascii_whitespace().map(|h| u64::from_str_radix(h, 16).ok()).collect::<Option<_>>()?)) }).collect::<Option<_>>().ok_or("what leads to the start cannot be read")?;
    let is_named = |names: &str| names.split(' ').any(|n| own.asked_first.contains_key(n));
    let gives: HashSet<u64> = if leads.is_empty() { HashSet::new() } else { own.alone.iter().map(|n| hash64(n.as_bytes())).collect() };
    // Not every object of a library is in the program. Without such a line nobody has to know that.
    let reached = if leads.is_empty() { HashSet::new() } else { let _t = state::timed("what the program asks for", ""); reach::reached(&own.members.0, &own.members.1) };
    let mut open = leads.iter().filter(|(names, asked)| !is_named(names) && (asked.is_disjoint(&reached) || !asked.is_disjoint(&gives))).map(|l| l.0.to_owned());
    let mut unknown = woken.iter().map(|s| s.names.iter().filter(|n| !s.any.contains(n)).map(String::as_str).collect::<Vec<_>>().join(" ")).filter(|names| !is_named(names) && !leads.iter().any(|l| l.0 == *names));
    if let Some(l) = open.next().or_else(|| unknown.next()) { return Err(format!("something in the packages' image runs at the start, and perhaps this program never asked for it ({})", l.split(' ').next().unwrap_or_default())); }
    // The project's part is linked by `rust-lld`. When the program is, too, it finds the order itself.
    let by_itself = is_rust_lld(program) && !woken.iter().any(|s| matches!(s.begin, Begin::Itself));
    let (begins, stand_ins) = if by_itself { (Vec::new(), stand_ins(&woken, &own, &p.order, names)?) } else { (in_order(own.starters, woken, own.starts, &p.order, &own.asked_first, is_rust_lld(program))?, Vec::new()) };
    let is_begun = own.starts || !begins.is_empty() || !stand_ins.is_empty();
    let is_shared = p.inside.is_empty();
    let may_be = |n: &str| own.shared.get(n).is_some_and(|fixed| may_be_in_both(n, own.gives.get(n) == Some(&false), *fixed, is_shared));
    // Whoever asks for this in the image would have got the project's.
    let of_rust = |n: &str| n.starts_with("_R") || n.starts_with("_ZN");
    let inner: HashSet<&str> = whole_image.text(INNER).lines().collect();
    if let Some(n) = own.alone.iter().filter(|n| !own.shim_gives.contains(*n) && !of_rust(n) && !may_be_twice(n)).find(|n| (inner.contains(n.as_str()) || names.find(n).is_some()) && !may_be(n)) { return Err(format!("the project gives {n}, which a package has, too")); }
    // A variable that both parts bring would live twice, and each would see its own. Functions of C++ in a library that the project itself names have two addresses then ([`may_be_in_both`]).
    if let Some(n) = own.gives.iter().filter(|(n, data)| (**data || !of_rust(n)) && !own.shim_gives.contains(*n) && !may_be_twice(n)).map(|(n, _)| n).find(|n| names.find(n).is_some() && !may_be(n)) { return Err(format!("{n} is in both parts")); }
    let whole = !p.inside.is_empty();
    if whole && !own.alone.contains("main") { return Err("the C runtime is linked into the program, and the project has no main".into()); }
    let mut wants: Vec<String> = own.wants.iter().cloned().collect();
    if whole { wants.extend([BEGIN, coff::MAIN, coff::STARTS].map(str::to_owned)); }
    let more = fetch(&p, names, &inner, &mut wants)?;
    // Libraries that an object names by itself (`pragma comment(lib)`) are not in the call.
    let mut c = own.c;
    for (name, _) in whole_image.text(ASKED).lines().filter_map(|l| l.split_once('\t')) {
        if let Some(f) = places.find(name) && !p.natives.contains(&f) { c.push(Native::read(&f)?); }
    }
    if !c.is_empty() {
        let asked: HashSet<String> = wants.iter().cloned().chain(own.of_c).collect();
        if let Some(n) = is_twice(&c, &asked, &inner) { return Err(format!("the project and a package use the C library {n}, and each part would have its own")); }
    }
    wants.sort_unstable();
    let found: Vec<(&str, u32)> = wants.iter().filter(|n| !coff::BEFORE.contains(&n.as_str()) && !stand_ins.iter().any(|s| s.names.contains(*n))).filter_map(|n| Some((n.as_str(), names.find(n)?))).collect();
    let work = dir.join("once");
    fs::create_dir_all(&work).and_then(|()| fs::write(work.join("places.obj"), coff::places(&found))).map_err(|e| e.to_string())?;
    let mut a: Vec<String> = ["/NOLOGO", "/FIXED", "/DYNAMICBASE:NO", "/HIGHENTROPYVA:NO", "/OPT:NOREF,NOICF", "/DEBUG"].map(str::to_owned).to_vec();
    a.extend([format!("/OUT:{}", p.out.display()), format!("/BASE:0x{PROGRAM:X}")]);
    // They are in the image now, and the program sends on whoever looks for them.
    let mut sent = false;
    for (name, inside) in whole_image.text(EXPORTS).lines().filter_map(|l| l.split_once(' ')) { if !own.alone.contains(name) && names.find(inside).is_some() { a.push(format!("/EXPORT:{name}={title}.{name}")); sent = true; } }
    if sent { a.push("/NOIMPLIB".into()); }
    let flag = |f: &str| p.only_own.iter().find(|a| a.get(1..f.len() + 1).is_some_and(|s| s.eq_ignore_ascii_case(f)));
    let next = flag("entry:").map_or(BEGIN, |a| &a[7..]).to_owned();
    if whole && next != BEGIN { return Err(format!("the C runtime is linked into the program, which begins at {next}")); }
    if flag("subsystem:").is_none_or(|s| s[11..].to_ascii_lowercase().starts_with("console")) { if flag("subsystem:").is_none() { a.push("/SUBSYSTEM:CONSOLE".into()); } } else if flag("entry:").is_none() { return Err("a program without a console that does not say where it begins".into()); }
    a.extend(p.only_own.iter().filter(|a| Some(*a) != flag("entry:")).cloned());
    a.push(format!("/ENTRY:{}", coff::START));
    fs::write(work.join("start.obj"), coff::start(&format!("{title}.dll"), &image.join(title).with_extension("dll").to_string_lossy(), &next, match (whole, is_begun) { (false, _) => &[], (true, false) => &[("main", coff::MAIN)], (true, true) => &[("main", coff::MAIN), (coff::FIRST, coff::STARTS)] })).map_err(|e| e.to_string())?;
    if whole && is_begun { let file = work.join("first.obj"); fs::write(&file, coff::first()).map_err(|e| e.to_string())?; a.push(file.to_string_lossy().into_owned()); }
    a.extend(p.own.iter().filter(|o| !own.shim.contains(o)).cloned());
    // The linker takes files in the order of the call, and objects of libraries after all of them. So the ones whose order counts are files here, and their libraries are not asked for them any more.
    for (i, b) in begins.iter().enumerate() {
        let file = work.join(format!("begin-{i}.obj"));
        let bytes = match b { Begin::Own(library, at) => bytes(Path::new(library), *at).ok_or_else(|| format!("{library} cannot be read"))?, Begin::Image(list) => coff::list(list), Begin::Itself => continue };
        fs::write(&file, bytes).map_err(|e| e.to_string())?;
        a.push(file.to_string_lossy().into_owned());
    }
    // In the places of the packages.
    for (i, l) in p.order.iter().enumerate() {
        if let Some(s) = stand_ins.iter().find(|s| s.library == i) {
            let file = work.join(format!("package-{i}.lib"));
            fs::write(&file, &s.bytes).map_err(|e| e.to_string())?;
            a.push(file.to_string_lossy().into_owned());
        }
        if p.own_libraries.contains(l) { a.push(l.clone()); }
    }
    a.extend([work.join("places.obj"), work.join("start.obj")].map(|f| f.to_string_lossy().into_owned()));
    if more { a.extend(p.packages.iter().cloned()); }
    // Without the libraries of the runtime. Another one would have its own memory and files, and nobody would hear of it.
    if whole {
        let file = work.join("locals.obj");
        fs::write(&file, coff::thread_locals()).map_err(|e| e.to_string())?;
        a.push(file.to_string_lossy().into_owned());
        a.extend(INSIDE.iter().chain(&OTHERS).map(|n| format!("/NODEFAULTLIB:{n}.lib")));
    }
    let of_runtime = |a: &str| { let low = a.to_ascii_lowercase(); let name = low.strip_prefix("/defaultlib:").unwrap_or(&low); Path::new(name.trim_matches('"')).file_name().is_some_and(|n| { let n = n.to_string_lossy(); let n = n.trim_end_matches(".lib"); INSIDE.contains(&n) || OTHERS.contains(&n) }) };
    a.extend(p.both.iter().filter(|a| !whole || !of_runtime(a)).cloned());
    crate::linker::own_part(&lld, &a, dir, cwd, env).map_err(|e| { let _ = fs::remove_file(&p.out); format!("the own part cannot be linked: {e}") })?;
    if reserved(&p.out).is_none_or(|n| n > RESERVED) { let _ = fs::remove_file(&p.out); return Err("the program asks for so much stack or heap that Windows may lay it where the packages belong".into()); }
    if room(&p.out).is_none_or(|n| n >= PACKAGES - PROGRAM) { let _ = fs::remove_file(&p.out); return Err("the project is larger than 256 MB".into()); }
    lay(&image, title, &p.out, dir).map_err(|e| { let _ = fs::remove_file(&p.out); format!("the packages' image cannot be laid beside the program: {e}") })?;
    if !is_emptied(&p.out.with_file_name(title).with_extension("dll"), whole_image.text(LISTS), whole_image.text(WOKEN)) {
        let _ = fs::remove_file(&p.out);
        // All of them are made again, and the next link asks for it.
        for k in [&WHOLE, &LINES, &LIGHT] { let _ = fs::remove_file(image.join(k.good)); }
        return Err("the packages' image still runs at the start what the project's part runs".into());
    }
    if let Some(s) = state_of(&image, title) { let _ = fs::write(work.join(SEEN), s); }
    let _ = state::touch(&image.join(kind.good));
    Ok(Done::Yes)
}

/// Windows lays the stack of the first thread and the first heap before anything of the program runs, and below 4 GB there are few places for a large one.
const RESERVED: u64 = 64 << 20;
/// What a program wants of both, the larger one, from its head.
fn reserved(program: &Path) -> Option<u64> {
    use std::io::Read;
    let mut d = Vec::new();
    fs::File::open(program).ok()?.take(4096).read_to_end(&mut d).ok()?;
    let at = u32::from_le_bytes(d.get(0x3c..0x40)?.try_into().ok()?) as usize + 24;
    let long = |i: usize| Some(u64::from_le_bytes(d.get(at + i..at + i + 8)?.try_into().ok()?));
    Some(long(72)?.max(long(88)?))
}

/// Bytes that a program takes in memory, from its head.
fn room(program: &Path) -> Option<u64> {
    use std::io::Read;
    let mut d = Vec::new();
    fs::File::open(program).ok()?.take(4096).read_to_end(&mut d).ok()?;
    let word = |at: usize| Some(u32::from_le_bytes(d.get(at..at + 4)?.try_into().ok()?));
    Some(u64::from(word(word(0x3c)? as usize + 24 + 56)?))
}

/// Where the C runtime begins a program with a `main`, with a console or without one.
const BEGIN: &str = "mainCRTStartup";

/// What the image lacks comes out of its library. The object that has it needs others in turn, and what of that is in the image has to be found
/// there: without this the linker would take half of the standard library a second time. Is there anything to take?
/// What comes with it is in the project's part then, and is compared with the image like the project's own.
fn fetch(p: &Parts, names: &Names, inner: &HashSet<&str>, wants: &mut Vec<String>) -> Result<bool, String> {
    let mut known: HashSet<String> = wants.iter().cloned().collect();
    let mut todo: HashSet<String> = wants.iter().filter(|n| names.find(n).is_none()).cloned().collect();
    if todo.is_empty() { return Ok(false); }
    let _t = state::timed("more from packages", "");
    let lists = state::for_each(&p.packages, |f| coff::index(Path::new(f)));
    let mut taken: HashSet<(usize, usize)> = HashSet::new();
    while !todo.is_empty() {
        let mut new: Vec<(usize, usize)> = Vec::new();
        for (i, l) in lists.iter().enumerate() { for (n, at) in l.iter().flat_map(|l| coff::entries(l)) { if std::str::from_utf8(n).is_ok_and(|n| todo.contains(n)) && taken.insert((i, at)) { new.push((i, at)); } } }
        todo.clear();
        for (i, at) in new {
            let o = part(Path::new(&p.packages[i]), at).ok_or_else(|| format!("{} cannot be read", p.packages[i]))?;
            // A package that the image lacks may bring such a table as well.
            if let Some(s) = o.odd { return Err(format!("the section {s} of a package that is not in the image")); }
            if let Some(s) = o.starts.iter().find(|s| s.starts_with(".CRT$XC") || s.starts_with(".CRT$XI")) { return Err(format!("{s} of a package that is not in the image, which would run after all that are")); }
            if p.apart && let Some(n) = o.gives.iter().map(|g| &g.0).chain(&o.wants).find(|n| of_cpp(n)) { return Err(format!("C++ of a package that is not in the image ({n}), and each part would have its own exceptions")); }
            if let Some(s) = o.starts.first() { return Err(format!("{s} of a package that is not in the image")); }
            let is_both = |(n, data): &&(String, bool)| (*data || !n.starts_with("_R") && !n.starts_with("_ZN")) && !may_be_twice(n) && (names.find(n).is_some() || inner.contains(n.as_str())) && !(o.any.contains(n) && may_be_in_both(n, !data, o.fixed.contains(n), p.inside.is_empty()));
            if let Some((n, _)) = o.gives.iter().find(is_both) { return Err(format!("{n} is in the image, and in a part of a package that is not")); }
            let told: Vec<String> = linker_words(&o.asks).iter().filter_map(|w| w.split_once(':')).filter(|w| w.0.get(1..).is_some_and(|f| f.eq_ignore_ascii_case("include"))).map(|w| w.1.to_owned()).collect();
            for n in o.wants.into_iter().chain(told) { if known.insert(n.clone()) { if names.find(&n).is_none() { todo.insert(n.clone()); } wants.push(n); } }
        }
    }
    Ok(!taken.is_empty())
}

/// An object that has something for the start: the library it is in (empty: none of the call's Rust libraries), all names it gives, and those of them that others may give as well.
struct Starter { library: String, names: Vec<String>, any: Vec<String>, begin: Begin }
/// Where that is: in a library of the project, in the packages' image at these addresses, or in there where only the runtime of the image finds it.
enum Begin { Own(String, usize), Image(Vec<u64>), Itself }
impl Starter {
    /// A line of [`WOKEN`].
    fn read(line: &str, p: &Parts, parts: &[String]) -> Option<Self> {
        let mut l = line.split('\t');
        let (id, names, any, at) = (l.next()?, l.next()?, l.next()?, l.next()?);
        let words = |t: &str| t.split_ascii_whitespace().map(str::to_owned).collect();
        let library = parts.iter().take(p.packages.len()).position(|x| x == id).map(|i| p.packages[i].clone()).unwrap_or_default();
        let begin = if at == "-" { Begin::Itself } else { Begin::Image(at.split_ascii_whitespace().map(|a| u64::from_str_radix(a, 16).ok()).collect::<Option<_>>()?) };
        Some(Self { library, names: words(names), any: words(any), begin })
    }
}

/// What stands in the project's part for a package that has something for the start: where the package stands in the call, all names in there, and the library ([`coff::stand_in`]).
struct StandIn { library: usize, names: HashSet<String>, bytes: Vec<u8> }

/// `rust-lld` first looks through the libraries as they stand in the call, each in the order of its names, for what the files of the call ask for. It reads these objects in that order, and what they ask for comes behind them, and so
/// on. In the project's part all of this happens again as in one piece: its own objects ask as they always do, and the packages' objects that start something are there as stand-ins. The packages in the image ask the project's
/// libraries for nothing ([`with_the_project`]), so what is missing there changes nothing. `Err`: a package's object is not one that `symbols.o` names, or one of its names may come from another object.
fn stand_ins(woken: &[Starter], own: &Own, libraries: &[String], names: &Names) -> Result<Vec<StandIn>, String> {
    let mut all: BTreeMap<usize, Vec<&Starter>> = BTreeMap::new();
    for s in woken {
        let is_known = s.names.iter().any(|n| own.asked_first.contains_key(n)) && !s.any.iter().any(|n| own.asked_by_call.contains(&hash64(n.as_bytes()))) && coff::is_sorted(Path::new(&s.library));
        let library = libraries.iter().position(|l| *l == s.library).filter(|_| is_known);
        all.entry(library.ok_or_else(|| format!("several objects have something that runs at the start, and it is not known when that of {} runs", s.names.first().map_or("", String::as_str)))?).or_default().push(s);
    }
    all.into_iter().map(|(library, starters)| {
        let mut objects = Vec::new();
        for s in starters {
            let Begin::Image(functions) = &s.begin else { return Err("the image runs something at the start itself".into()) };
            let given: Vec<(&str, u32)> = s.names.iter().filter(|n| own.wants.contains(*n) && !s.any.contains(n)).map(|n| Some((n.as_str(), names.find(n)?))).collect::<Option<_>>().ok_or("a name of the image has no address")?;
            objects.push((given, functions.as_slice()));
        }
        Ok(StandIn { library, names: objects.iter().flat_map(|o| o.0.iter().map(|n| n.0.to_owned())).collect(), bytes: coff::stand_in(&objects) })
    }).collect()
}

/// What libraries have for the start, in the order of a program in one piece. There the objects of the project come first, in the order of the call. Then Microsoft's linker goes through the libraries as they
/// stand in the call and takes out of each what is asked for, in the order in which that was asked. The first who asks is `symbols.o`, and it names whatever Rust has for the start. So its order counts
/// within a library, whoever else asks for something there. This was measured with 50 programs whose objects ask for each other at random. `Err`: the order hangs on more than that.
fn in_order(own: Vec<Starter>, woken: Vec<Starter>, of_project: bool, libraries: &[String], asked: &HashMap<String, usize>, is_lld: bool) -> Result<Vec<Begin>, String> {
    let is_named = |s: &Starter| s.names.iter().any(|n| asked.contains_key(n));
    let count = own.len() + woken.len();
    let (own, hidden): (Vec<Starter>, Vec<Starter>) = own.into_iter().partition(is_named);
    // Whether one that `symbols.o` does not name is in the program the linker finds out: it takes such an object out of the library when somebody asks for it, and that is after all files of the call.
    if let Some(s) = hidden.first().filter(|_| count > 1) { return Err(format!("several objects have something that runs at the start, and it is not known when that of {} runs", s.names.first().map_or("", String::as_str))); }
    let mut all: Vec<Starter> = own.into_iter().chain(woken).collect();
    if all.is_empty() { return Ok(Vec::new()); }
    // One alone runs after the project's objects. Only the image itself can run some, and that is before them.
    if count == 1 && (!of_project || !matches!(all[0].begin, Begin::Itself)) { return Ok(all.pop().into_iter().map(|s| s.begin).collect()); }
    let mut sorted = Vec::new();
    for s in all {
        let name = s.names.first().cloned().unwrap_or_default();
        let unknown = || format!("several objects have something that runs at the start, and it is not known when that of {name} runs");
        if is_lld || matches!(s.begin, Begin::Itself) || s.any.iter().any(|n| asked.contains_key(n)) { return Err(unknown()); }
        let library = libraries.iter().position(|l| *l == s.library).ok_or_else(unknown)?;
        let first = s.names.iter().filter_map(|n| asked.get(n)).min().ok_or_else(unknown)?;
        sorted.push(((library, *first), s.begin));
    }
    sorted.sort_by_key(|s| s.0);
    if sorted.windows(2).any(|w| w[0].0 == w[1].0) { return Err("several objects of a library have something that runs at the start, and their order is not known".into()); }
    let mut out: Vec<Begin> = Vec::new();
    for (_, b) in sorted { if let (Begin::Image(new), Some(Begin::Image(last))) = (&b, out.last_mut()) { last.extend(new); } else { out.push(b); } }
    Ok(out)
}

/// Where the image's file has what lies at this address, by its head.
fn place_in(head: &[u8], at: u64) -> Option<u64> {
    let word = |at: usize| head.get(at..at + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]));
    let pe = word(0x3c)? as usize;
    let (sections, optional) = (word(pe + 6)? as usize & 0xffff, word(pe + 20)? as usize & 0xffff);
    let rva = u32::try_from(at.checked_sub(PACKAGES)?).ok()?;
    (0..sections).map(|i| pe + 24 + optional + 40 * i).find_map(|s| { let (from, size, file) = (word(s + 12)?, word(s + 16)?, word(s + 20)?); (rva >= from && rva - from < size).then(|| u64::from(rva - from + file)) })
}

/// The lists that the C runtime of the image goes through, for [`LISTS`]: between the marks that it has at their beginning and end itself. `None`: they are not known.
fn lists_of(image: &Path, there: &HashMap<&str, u64>) -> Option<String> {
    use std::io::Read;
    let mut head = Vec::new();
    fs::File::open(image).ok()?.take(4096).read_to_end(&mut head).ok()?;
    let mut out = String::new();
    for (from, to) in [("__xi_a", "__xi_z"), ("__xc_a", "__xc_z"), ("__xp_a", "__xp_z"), ("__xt_a", "__xt_z")] {
        match (there.get(from), there.get(to)) { (Some(a), Some(b)) if b >= a => out += &format!("{} {}\n", place_in(&head, *a)?, b - a), (None, None) if from != "__xc_a" => {} _ => return None }
    }
    Some(out)
}

/// Is nothing in the lists of this image that the project's part runs? The finished file is read for that, whatever was done to it before: a function that stands in both lists runs twice, and a chain of what packages have registered
/// becomes a circle. It is asked after an image is made, at every link, and when a program comes back. `woken`: what was taken out.
fn is_emptied(file: &Path, lists: &str, woken: &str) -> bool {
    use std::io::{Read, Seek, SeekFrom};
    let Some(taken) = woken.lines().filter_map(|l| l.rsplit_once('\t')).filter(|l| l.1 != "-").flat_map(|l| l.1.split_ascii_whitespace()).map(|a| u64::from_str_radix(a, 16).ok()).collect::<Option<HashSet<u64>>>() else { return false };
    if taken.is_empty() { return true; }
    let read = || {
        let mut f = fs::File::open(file).ok()?;
        let mut all = Vec::new();
        for l in lists.lines() {
            let (at, long) = l.split_once(' ')?;
            let (at, long): (u64, u64) = (at.parse().ok()?, long.parse().ok()?);
            f.seek(SeekFrom::Start(at)).ok()?;
            if Read::by_ref(&mut f).take(long).read_to_end(&mut all).ok()? as u64 != long { return None; }
        }
        Some(all)
    };
    !lists.is_empty() && read().is_some_and(|all| !all.chunks_exact(8).any(|w| w.try_into().is_ok_and(|w| taken.contains(&u64::from_le_bytes(w)))))
}

/// The same for one that lies beside a program. What it had for the start is written down in the store.
fn is_emptied_there(image: &Path, title: &str, file: &Path) -> bool {
    let end = title.get(TITLE.len() + 16..).unwrap_or_default();
    let read = |n: &str| fs::read_to_string(image.join(format!("{n}{end}")));
    matches!((read(LISTS), read(WOKEN)), (Ok(l), Ok(w)) if is_emptied(file, &l, &w))
}

/// Takes what lies in the image's list for the start out of it, so that the project's part can run it in the right order. The names of the pieces, with the number of functions in each; their addresses. `None`: they
/// are not all where they should be.
fn take_out(image: &mut fs::File, pieces: &[(usize, u64)]) -> std::io::Result<Option<Vec<u64>>> {
    use std::io::{Read, Seek, SeekFrom, Write};
    // `rust-lld` writes through a view of the file. Until that is on the disk Windows drops zeros that are written into it, without an error, and only zeros. Measured: lost 25 times of 25, and never when this comes before.
    image.sync_all()?;
    let mut head = Vec::new();
    image.seek(SeekFrom::Start(0))?;
    Read::by_ref(image).take(4096).read_to_end(&mut head)?;
    let place = |at: u64| place_in(&head, at);
    let mut found = Vec::new();
    for (count, at) in pieces {
        for i in 0..*count as u64 {
            let Some(place) = place(at + 8 * i) else { return Ok(None) };
            let mut function = [0; 8];
            image.seek(SeekFrom::Start(place))?;
            image.read_exact(&mut function)?;
            let function = u64::from_le_bytes(function);
            // An empty place is allowed there.
            if function == 0 { continue; }
            if !(PACKAGES..HIGHEST).contains(&function) { return Ok(None); }
            image.seek(SeekFrom::Start(place))?;
            image.write_all(&[0; 8])?;
            found.push(function);
        }
    }
    image.sync_all()?;
    Ok(Some(found))
}

/// An object as it lies in a library.
fn bytes(library: &Path, at: usize) -> Option<Vec<u8>> {
    use std::io::{Read, Seek, SeekFrom};
    let mut f = fs::File::open(library).ok()?;
    f.seek(SeekFrom::Start(at as u64)).ok()?;
    let mut h = [0; 60];
    f.read_exact(&mut h).ok()?;
    let mut d = vec![0; std::str::from_utf8(&h[48..58]).ok()?.trim().parse().ok()?];
    f.read_exact(&mut d).ok()?;
    Some(d)
}

fn part(library: &Path, at: usize) -> Option<coff::Object> {
    let d = bytes(library, at)?;
    // An import, or the metadata.
    if !coff::is_object(&d) { return Some(coff::Object::default()); }
    coff::read(&d)
}

/// The folders of a profile where cargo puts programs. It gives those of `deps` a second name in one of the others.
fn places(profile: &Path) -> [PathBuf; 3] { [profile.to_owned(), profile.join("deps"), profile.join("examples")] }

/// The image lies beside the program, under a second name, so that a target folder is whole without the store. A program that was copied takes the one in the store.
fn lay(image: &Path, title: &str, out: &Path, dir: &Path) -> std::io::Result<()> { missing(image, title, out, dir).iter().try_for_each(|(from, to)| state::place(from, to)) }
/// What of it is not there yet: from where and to where.
fn missing(image: &Path, title: &str, out: &Path, dir: &Path) -> Vec<(PathBuf, PathBuf)> {
    let more = dir.parent().and_then(Path::parent).map(places).into_iter().flatten();
    // The name stands for the content, and a copy has the time of the first one. Windows gives a copy its whole length before the content, so one that was stopped half way has only the length.
    out.parent().map(Path::to_owned).into_iter().chain(more).filter(|p| p.is_dir()).flat_map(|to| ["dll", "pdb"].map(|e| (image.join(title).with_extension(e), to.join(title).with_extension(e))))
        .filter(|(from, to)| from.is_file() && state::stamp(to).is_none_or(|t| state::stamp(from) != Some(t))).collect()
}

/// The image that a program was linked against, by its name. `None`: it is no program of ours in two parts.
fn image_of(program: &Path) -> Option<String> {
    use std::io::Read;
    let mut d = Vec::new();
    let mut f = fs::File::open(program).ok()?;
    Read::by_ref(&mut f).take(4096).read_to_end(&mut d).ok()?;
    let at = u32::from_le_bytes(d.get(0x3c..0x40)?.try_into().ok()?) as usize;
    if d.get(at + 48..at + 56)? != PROGRAM.to_le_bytes() { return None; }
    f.read_to_end(&mut d).ok()?;
    let wide = |s: &str| s.encode_utf16().flat_map(u16::to_le_bytes).collect::<Vec<u8>>();
    let from = memchr::memmem::find(&d, &wide(TITLE))?;
    let name: String = char::decode_utf16(d[from..].chunks_exact(2).take(64).map(|c| u16::from_le_bytes([c[0], c[1]]))).map_while(|c| c.ok().filter(|c| c.is_ascii_alphanumeric() || *c == '-')).collect();
    is_title(&name).then_some(name)
}
const TITLE: &str = "packages-";
fn is_title(name: &str) -> bool { name.strip_prefix(TITLE).and_then(|r| r.split_at_checked(16)).is_some_and(|(h, end)| h.bytes().all(|b| b.is_ascii_hexdigit()) && [&WHOLE, &LINES, &LIGHT].iter().any(|k| k.end == end)) }

/// A program of before comes back. Is its image still there? `true` for a program in one piece.
pub fn is_complete(program: &Path, out: &Path, dir: &Path) -> bool {
    let Some(title) = image_of(program) else { return true };
    let file = format!("{title}.dll");
    let images = || store().and_then(|s| fs::read_dir(s).ok()).into_iter().flatten().filter_map(Result::ok).map(|e| e.path());
    // The one in the store says whether those beside the program are whole.
    if let Some(i) = images().find(|i| i.join(&file).is_file()) {
        // One that is laid there anew has to be what it was.
        let is_good = || [&WHOLE, &LINES, &LIGHT].iter().filter_map(|k| Seal::read(&i, k.good)).any(|s| title_in(&s).as_ref() == Some(&title) && s.is_there(&i) && is_whole(&s, &i, &title) == Ok(true));
        if is_new(&i, &title, out, dir) && !is_good() { return false; }
        return lay(&i, &title, out, dir).is_ok() && is_emptied_there(&i, &title, &out.with_file_name(&file));
    }
    let all = dir.parent().and_then(Path::parent).map(places).into_iter().flatten().filter(|p| p.is_dir()).all(|p| p.join(&file).is_file());
    all && out.with_file_name(&file).is_file()
}

/// The output folder that a package's library lies in: `<profile>/deps`, with a newer cargo `<profile>/build/<package>/<hash>/out`.
fn profile_of(library: &Path) -> Option<&Path> {
    let folder = library.parent()?;
    if folder.ends_with("deps") { folder.parent() } else { folder.ancestors().nth(3).filter(|b| b.ends_with("build"))?.parent() }
}

/// Writes down what the image is to be made from. Several programs may ask for the same one, and it gets what each of them wants.
#[allow(clippy::too_many_arguments)]
fn ask(image: &Path, (frame, parts): (&str, &[String]), word: &str, program: &str, p: &Parts, own: &Own, cwd: Option<&Path>, env: &BTreeMap<String, String>, lld: &Path) -> std::io::Result<()> {
    fs::create_dir_all(image)?;
    if let Some(profile) = p.packages.iter().find_map(|f| profile_of(Path::new(f))) { crate::inplace::Watch::prepare(profile); }
    let shim = image.join("allocator.o");
    // rustc deletes it after the link.
    if let Some(s) = own.shim.first() && state::hash_file(Path::new(s)) != state::hash_file(&shim) { fs::copy(s, &shim)?; }
    let file = image.join(REQUEST);
    let before = fs::read(&file).ok().and_then(|b| serde_json::from_slice::<Request>(&b).ok());
    let mut wants: std::collections::BTreeSet<String> = own.wants.iter().filter(|n| !own.shim_gives.contains(*n)).cloned().collect();
    let mut words = vec![word.to_owned()];
    if let Some(b) = before { let n = wants.len(); wants.extend(b.wants.iter().cloned()); let is_known = b.words.contains(&words[0]); if !is_known { words.extend(b.words.iter().cloned()); } else { words.clone_from(&b.words); } if is_known && wants.len() == b.wants.len() && n > 0 && b.full == (wanted() == Debug::Whole) && b.packages.iter().map(Path::new).chain(b.natives.iter().map(PathBuf::as_path)).all(Path::is_file) { return Ok(()); } }
    // rustc deletes its own folder after the link.
    let (mut args, mut natives) = (p.both.clone(), p.natives.clone());
    for f in natives.iter_mut().filter(|f| f.parent().and_then(Path::file_name).is_some_and(|n| n.to_string_lossy().starts_with("rustc"))) {
        let kept = image.join(f.file_name().unwrap_or_default());
        fs::copy(&*f, &kept)?;
        for a in args.iter_mut().filter(|a| Path::new(a) == f.as_path()) { *a = kept.to_string_lossy().into_owned(); }
        *f = kept;
    }
    let env = ["LIB", "LIBPATH", "PATH", "INCLUDE", "TMP", "TEMP"].iter().filter_map(|k| Some(((*k).to_owned(), std::env::var(k).ok()?))).chain(env.clone()).collect();
    let r = Request { frame: frame.to_owned(), parts: parts.to_vec(), program: program.to_owned(), args, wants: wants.into_iter().collect(), packages: p.packages.clone(), natives, shim: shim.to_string_lossy().into_owned(), inside: p.inside.clone(), words, first: { let mut f: Vec<String> = own.asked_first.keys().filter(|n| n.starts_with("_R") || n.starts_with("_ZN")).cloned().collect(); f.sort_unstable(); f }, order: p.order.clone(), own: p.own_libraries.clone(), within: own.within.clone(), full: wanted() == Debug::Whole, env, cwd: cwd.map(Path::to_owned).map_or_else(std::env::current_dir, Ok)?, lld: lld.to_owned() };
    state::write_atomic(&file, &serde_json::to_vec(&r)?)
}

/// Makes the images that programs have asked for. `root`: the store.
pub fn make_waiting(root: &Path, quiet: &Quiet<'_>) {
    let request = |i: &Path| fs::read(i.join(REQUEST)).ok().and_then(|b| serde_json::from_slice::<Request>(&b).ok());
    let mut all: std::collections::VecDeque<PathBuf> = { let mut all: Vec<(usize, PathBuf)> = fs::read_dir(root.join("once")).into_iter().flatten().filter_map(Result::ok).filter_map(|e| Some((request(&e.path())?.parts.len(), e.path()))).collect();
    // The largest first: the program, and then its tests and examples, which mostly have fewer packages and need none of their own.
    all.sort_unstable_by(|a, b| b.cmp(a)); all.into_iter().map(|a| a.1).collect() };
    while let Some(image) = all.pop_front() {
        if ![&WHOLE, &LINES, &LIGHT].iter().any(|k| image.join(k.good).is_file()) && request(&image).is_some_and(|r| larger(&root.join("once"), &r.frame, &r.parts, true).is_some()) { let _ = state::remove_folder(&image); continue; }
        let title = image.file_name().unwrap_or_default().to_string_lossy().into_owned();
        let mut came = 0;
        let end = loop {
            (quiet.pause)();
            no_cargo(quiet);
            if (quiet.is_stopped)() { return; }
            match make(&image, &title, quiet) { Ok(true) => break "made".to_owned(), Ok(false) if came < 5 => came += 1, Ok(false) => break "a build came in between, it is made another time".to_owned(), Err(why) => break why }
        };
        crate::cold::log(&format!("packages' image {}: {end}", &title[..title.len().min(16)]));
        if let Ok(next) = fs::read_to_string(image.join(NEXT)) && fs::remove_file(image.join(NEXT)).is_ok() { all.push_front(root.join("once").join(next)); }
    }
}

/// `Ok(false)`: somebody builds. `Err`: not now or never, and why.
fn make(image: &Path, key: &str, quiet: &Quiet<'_>) -> Result<bool, String> {
    let r: Request = fs::read(image.join(REQUEST)).ok().and_then(|b| serde_json::from_slice(&b).ok()).ok_or("the request cannot be read")?;
    if !r.packages.iter().map(Path::new).chain(r.natives.iter().map(PathBuf::as_path)).all(Path::is_file) { let _ = fs::remove_file(image.join(REQUEST)); return Err("the packages are no longer there".into()); }
    let read: u64 = r.packages.iter().filter_map(|a| fs::metadata(a).ok()).map(|m| m.len()).sum();
    if ravust_os::on_battery() { return Err("not made on battery".into()); }
    if crate::cold::store::is_full(image) || ravust_os::free_space(image).is_some_and(|free| free < (2 << 30) + read) { return Err("too little room on the drive".into()); }
    for kind in [&LIGHT, if r.full { &WHOLE } else { &LINES }] {
        if image.join(kind.good).is_file() { continue; }
        // Measured with the packages of Bevy: 6 GB of libraries, most of them debug information.
        let need = (2 << 30) + match kind.debug { Debug::Whole => 2 * read, Debug::Lines => read * 2 / 3, Debug::None => read / 2 };
        if let Some(free) = ravust_os::free_memory() && free < need { return Err(format!("{} MB of memory are free and {} are needed{}", free >> 20, need >> 20, if kind.debug != Debug::None { ", so it stays without debug information for now" } else { "" })); }
        if !make_one(image, key, kind, &r, quiet)? { return Ok(false); }
    }
    let _ = fs::remove_file(image.join(REQUEST));
    Ok(true)
}

/// `Ok(false)`: somebody builds.
fn make_one(image: &Path, key: &str, kind: &Kind, r: &Request, quiet: &Quiet<'_>) -> Result<bool, String> {
    // A full drive says nothing about the packages, and the linker has already deleted what it could not finish.
    let is_full = || crate::cold::store::is_full(image) || crate::cold::store::was_full(&fs::read(image.join("said")).map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default());
    // The image is named by what was there when it was asked for. A person can lay another library in the place while nobody builds, and a crate of the project ([`needed`]) is another one after every edit. So it
    // is looked at before the work and after it, and nothing that was read in between counts when it is not the same.
    let is_as_asked = || state::for_each(&r.packages, of_package).iter().zip(&r.parts).all(|(now, was)| now.as_ref() == Some(was)) && r.parts.len() >= r.packages.len() && r.natives.iter().all(|f| of_native(f).is_ok_and(|p| r.parts.contains(&p)));
    let changed = || { let _ = fs::remove_file(image.join(REQUEST)); Err("a library has changed since it was asked for".to_owned()) };
    if !is_as_asked() { return changed(); }
    let give_up = |why: String| { if !is_as_asked() { return changed(); } if is_full() { return Err(format!("the drive is full: {why}")); } let _ = fs::write(image.join(FAILED), &why); if !image.join(NEXT).is_file() { refuse_all(image, r); } let _ = fs::remove_file(image.join(REQUEST)); Err(why) };
    if !Seal::read(image, READ).is_some_and(|s| s.is_there(image) && OF_PACKAGES.iter().all(|f| s.is_whole(image, f).is_ok_and(|w| w))) {
        match left(&r.packages, &r.natives, &r.first.iter().map(String::as_str).collect(), r.inside.is_empty(), quiet)? { None => return Ok(false), Some(Err(why)) => return give_up(why), Some(Ok((l, alone, exports, asked, starters, is_open))) => {
            if !is_as_asked() { return changed(); }
            // Who has something for the start without a name for it, and is no C library. One alone the runtime of the image can run.
            let hidden: HashSet<usize> = starters.iter().filter(|(i, l)| *i < r.packages.len() && l.ends_with("\t-")).map(|s| s.0).collect();
            if starters.len() > 1 && !hidden.is_empty() {
                match with_the_project(r, hidden, quiet)? { None => return Ok(false), Some(None) => {} Some(Some(out)) => {
                    if !is_as_asked() { return changed(); }
                    without(image, r, &out).map_err(|e| e.to_string())?;
                    return give_up(format!("{} go with the project, because something in them runs at the start", out.iter().filter_map(|f| Path::new(f).file_name()).map(|n| n.to_string_lossy()).collect::<Vec<_>>().join(", ")));
                } }
            }
            let (packages, natives) = (r.packages.len(), r.parts.len().saturating_sub(r.natives.len()));
            let holds: String = std::iter::once(r.frame.clone()).chain(r.parts.iter().enumerate().map(|(i, p)| {
                let of = if i < packages { Some(i) } else { i.checked_sub(natives).map(|n| packages + n) };
                format!("{}{p}", match of { Some(i) if alone.contains(&i) => '!', Some(_) => '+', None => '=' })
            })).map(|l| l + "\n").collect();
            // Read once more, and only when there is one.
            let files: Vec<PathBuf> = r.packages.iter().map(PathBuf::from).chain(r.natives.iter().cloned()).collect();
            let first: HashSet<&str> = r.first.iter().map(String::as_str).collect();
            let leads = { let _t = state::timed("what leads to the start", ""); if is_open { let Some((l, _)) = reach::woken(&files, &first, quiet.is_busy) else { return if (quiet.is_busy)() { Ok(false) } else { Err("the packages cannot be read".into()) } }; l } else { Vec::new() } };
            let leads: String = leads.into_iter().map(|w| format!("{}\t{}\n", w.names.join(" "), w.asked.iter().map(|h| format!("{h:x}")).collect::<Vec<_>>().join(" "))).collect();
            let starters: String = starters.into_iter().filter_map(|(i, l)| Some(format!("{}\t{l}\n", r.parts.get(if i < packages { i } else { natives + i - packages })?))).collect();
            let places = Places::new(&r.args, &r.cwd, &r.env);
            let asked: String = asked.iter().map(|n| format!("{n}\t{}\n", found(&places, n))).collect();
            state::write_atomic(&image.join(LEADS_ALL), leads.as_bytes()).and_then(|()| state::write_atomic(&image.join(ASKED), asked.as_bytes())).and_then(|()| state::write_atomic(&image.join(STARTERS), starters.as_bytes())).and_then(|()| state::write_atomic(&image.join(EXPORTS), exports.as_bytes())).and_then(|()| state::write_atomic(&image.join(HOLDS), holds.as_bytes())).and_then(|()| state::write_atomic(&image.join(LEFT), l.as_bytes())).and_then(|()| Seal::write(image, READ, "", &OF_PACKAGES)).map_err(|e| e.to_string())?;
        } }
    }
    // Pieces of one that was not finished.
    let kept: Vec<String> = fs::read_to_string(image.join(KEPT)).unwrap_or_default().lines().map(str::to_owned).collect();
    let made: Vec<String> = [&WHOLE, &LINES, &LIGHT].iter().filter_map(|k| name_of(image, k)).collect();
    for f in fs::read_dir(image).into_iter().flatten().filter_map(Result::ok).map(|e| e.path()) {
        if f.file_stem().is_some_and(|s| { let s = s.to_string_lossy(); s.starts_with(TITLE) && !made.iter().chain(&kept).any(|m| s == *m) }) { let _ = fs::remove_file(f); }
    }
    let title = new_name(key, kind);
    let at = |e: &str| image.join(&title).with_extension(e);
    let mut a: Vec<String> = ["/NOLOGO", "/DLL", "/FIXED", "/DYNAMICBASE:NO", "/HIGHENTROPYVA:NO", "/OPT:NOREF,NOICF", "/INCREMENTAL:NO", "/IGNORE:4281", "/ERRORREPORT:NONE"].map(str::to_owned).to_vec();
    if kind.debug != Debug::None { a.push("/DEBUG".into()); }
    // Without debug information `rust-lld` needs half the time of Microsoft's linker.
    let program = if kind.debug == Debug::Whole && !is_rust_lld(&r.program) { r.program.clone() } else { a.splice(0..0, ["-flavor".to_owned(), "link".to_owned()]); r.lld.to_string_lossy().into_owned() };
    a.extend([format!("/BASE:0x{PACKAGES:X}"), format!("/OUT:{}", at("dll").display()), format!("/MAP:{}", at("map").display())]);
    a.push(r.shim.clone());
    let door = image.join("door.obj");
    fs::write(&door, if r.inside.is_empty() { coff::entry() } else { coff::door() }).map_err(|e| e.to_string())?;
    let whose = image.join("whose.obj");
    fs::write(&whose, coff::whose()).map_err(|e| e.to_string())?;
    a.extend([door, whose].map(|f| f.to_string_lossy().into_owned()));
    a.push(format!("/ENTRY:{}", coff::DOOR));
    if !r.inside.is_empty() { a.push(format!("/INCLUDE:{BEGIN}")); }
    let lean = image.join("lean");
    let packages = if kind.debug == Debug::Lines { let _t = state::timed("packages without types", ""); match without_types(&r.packages, &lean, quiet)? { Some(l) => l, None => return Ok(false) } } else { r.packages.clone() };
    a.extend(packages);
    a.extend(r.args.iter().cloned());
    // A name that no package gives is one of the system or of the project. To demand it here would be an error.
    let wanted: std::collections::BTreeSet<&str> = r.wants.iter().map(String::as_str).chain(if r.inside.is_empty() { "" } else { USUAL }.split_ascii_whitespace()).collect();
    let givers: Vec<&Path> = r.packages.iter().map(Path::new).chain(r.inside.iter().map(PathBuf::as_path)).collect();
    let given: HashSet<Vec<u8>> = state::for_each(&givers, |f| coff::index(f).map(|l| coff::entries(&l).filter(|e| std::str::from_utf8(e.0).is_ok_and(|n| wanted.contains(n))).map(|e| e.0.to_vec()).collect::<Vec<_>>()).unwrap_or_default()).into_iter().flatten().collect();
    a.extend(wanted.iter().filter(|n| given.contains(n.as_bytes()) && (r.inside.is_empty() || !is_of_each(n))).map(|n| format!("/INCLUDE:{n}")));
    let begun = std::time::Instant::now();
    let end = quietly(&program, &a, image, r, quiet);
    let _ = state::remove_folder(&lean);
    let gone = || !r.packages.iter().map(Path::new).chain(r.natives.iter().map(PathBuf::as_path)).all(Path::is_file);
    match end? { Some(0) => {} None => return Ok(false),
        // `cargo clean`. The next build asks again.
        Some(_) if gone() => { let _ = fs::remove_file(image.join(REQUEST)); return Err("the packages went while they were linked".into()); }
        Some(c) => {
            let why = format!("the linker ended with {c}{}", said(image));
            if !r.own.is_empty() && why.contains("undefined symbol") && is_as_asked() {
                match needed(r, quiet)? { None => return Ok(false), Some(n) if n.is_empty() => {} Some(n) => {
                    again(image, r, &n).map_err(|e| e.to_string())?;
                    return give_up(format!("packages need {}, so that goes with them", n.iter().filter_map(|f| Path::new(f).file_name()).map(|n| n.to_string_lossy()).collect::<Vec<_>>().join(", ")));
                } }
            }
            return give_up(why);
        } }
    let list = fs::read(at("map")).map_err(|e| e.to_string())?;
    let from: HashSet<&str> = r.packages.iter().filter_map(|f| Path::new(f).file_stem()?.to_str()).collect();
    let text = String::from_utf8_lossy(&list);
    // The C runtime is in both parts, and each uses its own. When it is linked into the program it is only in here, and the project's part gets the addresses of all of it.
    let of_runtime = |n: &str, l: &str| !r.inside.is_empty() && INSIDE.iter().any(|i| l.eq_ignore_ascii_case(i)) && !is_of_each(n);
    let names: Vec<([u8; 16], u32)> = coff::map(&text).filter(|(_, at, _)| (PACKAGES..HIGHEST).contains(at)).filter(|(n, _, o)| o.split_once(':').map_or_else(|| *o == "allocator.o" || *n == coff::MAIN || *n == coff::STARTS, |(l, _)| from.contains(l) || of_runtime(n, l))).filter_map(|(n, at, _)| Some((mark(n.as_bytes()), u32::try_from(at).ok()?))).collect();
    let inner: String = coff::map(&text).filter(|(_, _, o)| o.split_once(':').is_none_or(|(l, _)| !from.contains(l)) && *o != "allocator.o" && *o != "door.obj" && *o != "whose.obj").map(|(n, _, _)| format!("{n}\n")).collect();
    let there: HashMap<&str, u64> = coff::map(&text).map(|m| (m.0, m.1)).collect();
    // Those that are there. One without a name that only it gives is always counted.
    let is_there = |names: &str| names.is_empty() || names.split(' ').any(|n| there.contains_key(n));
    let leads: String = fs::read_to_string(image.join(LEADS_ALL)).map_err(|e| e.to_string())?.lines().filter(|l| l.split('\t').next().is_some_and(is_there)).map(|l| format!("{l}\n")).collect();
    let mut woken = String::new();
    let mut file = fs::File::options().read(true).write(true).open(at("dll")).map_err(|e| e.to_string())?;
    for l in fs::read_to_string(image.join(STARTERS)).map_err(|e| e.to_string())?.lines() {
        let Some((before, pieces)) = l.rsplit_once('\t') else { return Err("what starts cannot be read".into()) };
        if !before.split(['\t', ' ']).any(|n| there.contains_key(n)) { continue; }
        let words: Vec<&str> = pieces.split(' ').collect();
        let places: Option<Vec<(usize, u64)>> = words.chunks(2).map(|w| Some((w[0].parse().ok()?, *there.get(w.get(1)?)?))).collect();
        let found = match places { Some(places) => match take_out(&mut file, &places).map_err(|e| e.to_string())? { Some(l) => Some(l), None => return give_up(format!("what runs at the start is not in its place ({pieces})")) }, None => None };
        // Of several pieces of one object some alone cannot be there.
        woken += &format!("{before}\t{}\n", found.map_or_else(|| "-".to_owned(), |l| l.iter().map(|a| format!("{a:x}")).collect::<Vec<_>>().join(" ")));
    }
    drop(file);
    let Some(lists) = lists_of(&at("dll"), &there) else { return give_up("the image's lists for the start are not where they should be".into()) };
    // The runtime of the image would run these before all others, and their place among them is not known. So every program is refused ([`in_order`]).
    if woken.lines().count() > 1 && woken.lines().any(|l| l.ends_with("\t-")) { fs::write(image.join(REFUSES), "several objects have something that runs at the start, and not all have a name").map_err(|e| e.to_string())?; refuse_all(image, r); }
    for (file, words) in [(&*format!("{INNER}{}", kind.end), inner), (&*format!("{LISTS}{}", kind.end), lists.clone()), (&*format!("{WOKEN}{}", kind.end), woken.clone()), (&*format!("{LEADS}{}", kind.end), leads), (WANTS, r.wants.join("\n"))] { state::write_atomic(&image.join(file), words.as_bytes()).map_err(|e| e.to_string())?; }
    if names.is_empty() { return give_up("the linker's list has no names".into()); }
    if coff::map(&text).any(|(_, at, _)| at >= HIGHEST && at <= u64::from(u32::MAX) * 2) { return give_up("the packages are larger than 1.5 GB".into()); }
    let count = names.len();
    Names::write(&image.join(kind.names), names).map_err(|e| e.to_string())?;
    for e in ["map", "exp", "lib"] { let _ = fs::remove_file(at(e)); }
    if !is_as_asked() { return changed(); }
    match starts(image, &title, r, quiet)? { Some(0) => {} None => return Ok(false), Some(c) => return give_up(format!("Windows does not start a program with it ({c:#x})")) }
    if !is_emptied(&at("dll"), &lists, &woken) { crate::cold::log(&format!("packages' image {}{}: its list for the start is not empty, so it is made again", &key[..16], kind.end)); return Ok(false); }
    let mut files: Vec<String> = OF_IMAGE.iter().map(|n| format!("{n}{}", kind.end)).chain([LEFT, ASKED, EXPORTS, HOLDS, kind.names].map(str::to_owned)).collect();
    files.extend(["dll", "pdb"].iter().filter(|e| at(e).is_file()).map(|e| format!("{title}.{e}")));
    Seal::write(image, kind.good, &format!("{title}\n{count} names, {} ms", begun.elapsed().as_millis()), &files.iter().map(String::as_str).collect::<Vec<_>>()).map_err(|e| e.to_string())?;
    crate::cold::log(&format!("packages' image {}{}: {count} names, {} ms", &key[..16], kind.end, begun.elapsed().as_millis()));
    Ok(true)
}

/// Which libraries of the project packages ask for something, and those that these ask in turn. `None`: somebody builds.
fn needed(r: &Request, quiet: &Quiet<'_>) -> Result<Option<Vec<String>>, String> {
    let _t = state::timed("what packages need of the project", "");
    let names = |f: &String| coff::index(Path::new(f)).map(|l| coff::entries(&l).map(|e| hash64(e.0)).collect::<Vec<_>>()).unwrap_or_default();
    let mut given: HashMap<u64, usize> = HashMap::new();
    for (i, l) in state::for_each(&r.own, names).into_iter().enumerate() { for n in l { given.entry(n).or_insert(i); } }
    // What a package gives as well it does not ask the project for.
    for some in r.packages.chunks(64) { for l in state::for_each(some, names) { for n in l { given.remove(&n); } } }
    let mut found: std::collections::BTreeSet<usize> = std::collections::BTreeSet::new();
    let mut todo: Vec<String> = r.packages.clone();
    while !todo.is_empty() {
        let mut new = std::collections::BTreeSet::new();
        for some in todo.chunks(16) {
            if (quiet.is_busy)() { return Ok(None); }
            for l in state::for_each(some, |f| {
                let d = fs::read(f).map_err(|e| format!("{f}: {e}"))?;
                let mut asked = HashSet::new();
                for (_, m) in coff::members(&d).unwrap_or_default() { for n in coff::read(m).map(|o| o.wants).unwrap_or_default() { if let Some(i) = given.get(&hash64(n.as_bytes())) { asked.insert(*i); } } }
                Ok::<_, String>(asked)
            }) { new.extend(l?); }
        }
        todo = new.iter().filter(|i| found.insert(**i)).map(|i| r.own[*i].clone()).collect();
    }
    Ok(Some(found.into_iter().map(|i| r.own[i].clone()).collect()))
}

/// The packages that have to leave the image with these: all that ask for something of theirs, and all that ask for something of those. `Some(None)`: too much.
#[allow(clippy::option_option)]
fn with_the_project(r: &Request, mut out: HashSet<usize>, quiet: &Quiet<'_>) -> Result<Option<Option<Vec<String>>>, String> {
    let _t = state::timed("what goes with the project", "");
    let mut all: Vec<(HashSet<u64>, Vec<u64>)> = Vec::new();
    for some in r.packages.chunks(16) {
        if (quiet.is_busy)() { return Ok(None); }
        for l in state::for_each(some, |f| {
            let d = fs::read(f).map_err(|e| format!("{f}: {e}"))?;
            let (mut gives, mut wants) = (HashSet::new(), Vec::new());
            for (_, m) in coff::members(&d).ok_or_else(|| format!("{f} has an unknown form"))? {
                let o = coff::read(m).ok_or_else(|| format!("{f} has an unknown form"))?;
                gives.extend(o.gives.iter().map(|g| hash64(g.0.as_bytes())));
                wants.extend(o.wants.iter().chain(&o.weak).map(|n| hash64(n.as_bytes())));
                wants.extend(linker_words(&o.asks).iter().filter_map(|w| w.split_once(':')).filter(|w| w.0.get(1..).is_some_and(|f| f.eq_ignore_ascii_case("include"))).map(|w| hash64(w.1.as_bytes())));
            }
            wants.sort_unstable();
            wants.dedup();
            Ok::<_, String>((gives, wants))
        }) { all.push(l?); }
    }
    let mut new: Vec<usize> = out.iter().copied().collect();
    while let Some(o) = new.pop() {
        for (i, (_, wants)) in all.iter().enumerate() { if !out.contains(&i) && wants.iter().any(|w| all[o].0.contains(w)) { out.insert(i); new.push(i); } }
    }
    let files: Vec<String> = out.iter().map(|i| r.packages[*i].clone()).collect();
    let size: u64 = files.iter().filter_map(|f| fs::metadata(f).ok()).map(|m| m.len()).sum();
    if size > MOST_KEPT_OUT || files.iter().any(|f| Path::new(f).ancestors().any(|p| p.ends_with("lib/rustlib"))) { return Ok(Some(None)); }
    Ok(Some(Some(files)))
}

/// Asks for the image without these packages.
fn without(image: &Path, r: &Request, out: &[String]) -> std::io::Result<()> {
    let bad = |f: &str| std::io::Error::other(format!("{f} cannot be read"));
    let (mut packages, mut parts) = (Vec::new(), Vec::new());
    for (f, p) in r.packages.iter().zip(&r.parts) { if !out.contains(f) { packages.push(f.clone()); parts.push(p.clone()); } }
    parts.extend(r.parts.iter().skip(r.packages.len()).cloned());
    let name = name_for(&r.frame, &parts);
    let to = image.with_file_name(&name);
    fs::create_dir_all(&to)?;
    let shim = to.join("allocator.o");
    fs::copy(&r.shim, &shim)?;
    // They ask the others for something, as the project does.
    let mut wants: std::collections::BTreeSet<String> = r.wants.iter().cloned().collect();
    for f in out { for (_, m) in coff::members(&fs::read(f)?).ok_or_else(|| bad(f))? { wants.extend(coff::read(m).ok_or_else(|| bad(f))?.wants); } }
    let own = r.order.iter().filter(|f| r.own.contains(f) || out.contains(f)).cloned().collect();
    let new = Request { frame: r.frame.clone(), parts, program: r.program.clone(), args: r.args.clone(), wants: wants.into_iter().collect(), packages, natives: r.natives.clone(), shim: shim.to_string_lossy().into_owned(), inside: r.inside.clone(), words: r.words.clone(), first: r.first.clone(), order: r.order.clone(), own, within: r.within.clone(), full: r.full, env: r.env.clone(), cwd: r.cwd.clone(), lld: r.lld.clone() };
    state::write_atomic(&to.join(REQUEST), &serde_json::to_vec(&new)?)?;
    let names: String = out.iter().filter_map(|f| Path::new(f).file_name()).map(|n| format!("{}\n", n.to_string_lossy())).collect();
    state::write_atomic(&image.join(KEPT_OUT), names.as_bytes())?;
    fs::write(image.join(NEXT), name)
}

/// Asks for the image with these libraries of the project in it.
fn again(image: &Path, r: &Request, more: &[String]) -> std::io::Result<()> {
    let bad = |f: &str| std::io::Error::other(format!("{f} cannot be read"));
    let packages: Vec<String> = r.order.iter().filter(|f| r.packages.contains(f) || more.contains(f)).cloned().collect();
    let mut parts = Vec::new();
    for f in &packages { parts.push(of_package(f).ok_or_else(|| bad(f))?); }
    parts.extend(r.parts.iter().skip(r.packages.len()).cloned());
    let name = name_for(&r.frame, &parts);
    let to = image.with_file_name(&name);
    fs::create_dir_all(&to)?;
    let shim = to.join("allocator.o");
    fs::copy(&r.shim, &shim)?;
    // What the rest of the project asks these libraries for.
    let gives: HashSet<Vec<u8>> = more.iter().filter_map(|f| coff::index(Path::new(f))).flat_map(|l| coff::entries(&l).map(|e| e.0.to_vec()).collect::<Vec<_>>()).collect();
    let (asked, within): (Vec<String>, Vec<String>) = r.within.iter().cloned().partition(|n| gives.contains(n.as_bytes()));
    let wants = r.wants.iter().cloned().chain(asked).collect::<std::collections::BTreeSet<_>>().into_iter().collect();
    let own = r.own.iter().filter(|f| !more.contains(f)).cloned().collect();
    let new = Request { frame: r.frame.clone(), parts, program: r.program.clone(), args: r.args.clone(), wants, packages, natives: r.natives.clone(), shim: shim.to_string_lossy().into_owned(), inside: r.inside.clone(), words: r.words.clone(), first: r.first.clone(), order: r.order.clone(), own, within, full: r.full, env: r.env.clone(), cwd: r.cwd.clone(), lld: r.lld.clone() };
    state::write_atomic(&to.join(REQUEST), &serde_json::to_vec(&new)?)?;
    let names: String = more.iter().filter_map(|f| Path::new(f).file_name()).map(|n| format!("{}\n", n.to_string_lossy())).collect();
    state::write_atomic(&image.join(NEEDED), names.as_bytes())?;
    fs::write(image.join(NEXT), name)
}

/// The names of [`LEFT`], one a line, which packages and libraries change a program by being there or by their order, [`EXPORTS`], what is asked for by name, [`STARTERS`], and whether one of these, or one for threads, is not in `first`.
type Left = (String, HashSet<usize>, String, std::collections::BTreeSet<String>, Vec<(usize, String)>, bool);
/// Reads the packages as they were made, because an image does not show any more what it has decided. `Err`: something that has to be in the program itself. `None`: somebody builds.
fn left(packages: &[String], natives: &[PathBuf], first: &HashSet<&str>, is_shared: bool, quiet: &Quiet<'_>) -> Result<Option<Result<Left, String>>, String> {
    let _t = state::timed("what packages leave open", "");
    let (mut starters, mut is_open) = (Vec::new(), false);
    let (mut all, mut weak, mut gives, mut alone, mut exports, mut asked) = (std::collections::BTreeSet::new(), HashSet::new(), Vec::new(), HashSet::new(), std::collections::BTreeSet::new(), std::collections::BTreeSet::new());
    let files: Vec<&Path> = packages.iter().map(Path::new).chain(natives.iter().map(PathBuf::as_path)).collect();
    for some in files.chunks(16) {
        if (quiet.is_busy)() { return Ok(None); }
        for l in state::for_each(some, |f| {
            let name = f.display();
            let d = fs::read(f).map_err(|e| format!("{name}: {e}"))?;
            let mut l = Leaves::default();
            // A package can look for them in its own file, and must not find those of another program.
            if coff::is_resource(&d) { l.starts = true; return Ok(Ok(l)); }
            // The same function of the same file of Windows is the same one, whoever names it.
            l.gives.extend(coff::imports(&d).into_iter().map(|(n, file)| (n, Way::Import(file))));
            for (_, m) in coff::members(&d).ok_or_else(|| format!("{name} has an unknown form"))? {
                let o = coff::read(m).ok_or_else(|| format!("{name} has an unknown form"))?;
                l.starts |= !o.starts.is_empty() || o.odd.is_some();
                l.is_open |= !o.starts.is_empty() && !o.gives.iter().any(|g| first.contains(g.0.as_str()));
                if !o.gives.is_empty() && o.starts.iter().any(|s| s.starts_with(".CRT$XC") || s.starts_with(".CRT$XI")) {
                    let pieces: Option<Vec<String>> = o.begins.iter().map(|(n, count)| n.as_ref().map(|n| format!("{count} {n}"))).collect();
                    l.starters.push(format!("{}\t{}\t{}", o.gives.iter().map(|g| g.0.as_str()).collect::<Vec<_>>().join(" "), o.any.join(" "), pieces.map_or_else(|| "-".to_owned(), |p| p.join(" "))));
                }
                // A program calls these when its first thread ends, and a library when Windows takes it away.
                if is_shared && o.wants.iter().any(|n| n == "__tlregdtor") { return Ok(Err(format!("{name} has a thread local of C++ that does something at the end"))); }
                l.weak.extend(o.weak);
                let table = coff::import_table(m);
                l.gives.extend(o.gives.into_iter().filter(|(n, _)| !n.starts_with("_R") && !n.starts_with("_ZN")).map(|(n, _)| { let way = if let Some(t) = table { Way::Table(t) } else if o.any.contains(&n) { Way::Any } else { Way::Alone }; (n, way) }));
                for s in o.starts { if s.starts_with(".CRT$XC") { if s.as_str() > ".CRT$XCU" { l.names.push(LATE.into()); } } else if s.starts_with(".CRT$XP") || s.starts_with(".CRT$XT") { return Ok(Err(format!("{name} has {s}, which has to run at the end of the program"))); } }
                for a in linker_words(&o.asks) {
                    let (flag, value) = a.split_once(':').unwrap_or((&a, ""));
                    let is = |f: &str| flag.get(1..).is_some_and(|x| x.eq_ignore_ascii_case(f));
                    // The image cannot say that for the program.
                    if is("stack") || is("heap") { return Ok(Err(format!("{name} has {a}"))); }
                    if is("defaultlib") { l.asked.push(value.to_owned()); }
                    if is("export") {
                        let mut v = value.split(',').next().unwrap_or_default().split('=');
                        if let Some(name_out) = v.next() { let inside = v.next().unwrap_or(name_out); if inside.contains('.') { return Ok(Err(format!("{name} has {a}, which leads to another library"))); } l.exports.push(format!("{name_out} {inside}")); l.starts = true; }
                    }
                    if is("alternatename") { let n: Vec<String> = value.split('=').next().map(str::to_owned).into_iter().collect(); l.weak.extend(n.iter().cloned()); l.names.extend(n); }
                }
                // A name in Rust's own form holds the crate it is from, so the project cannot give it.
                l.names.extend(o.wants.into_iter().filter(|n| !n.starts_with("_R") && !n.starts_with("_ZN")));
            }
            Ok::<_, String>(Ok(l))
        }) { match l? { Ok(l) => { is_open |= l.is_open; exports.extend(l.exports); asked.extend(l.asked); starters.extend(l.starters.into_iter().map(|s| (gives.len(), s))); if l.starts { alone.insert(gives.len()); } all.extend(l.names); weak.extend(l.weak); gives.push(l.gives); } Err(why) => return Ok(Some(Err(why))) } }
    }
    alone.extend(gives.iter().enumerate().filter(|(_, g)| g.iter().any(|(n, _)| weak.contains(n))).map(|(i, _)| i));
    // Two with the same name: which one the program gets hangs on their order, and each linker has its own rule for it.
    let mut first: HashMap<&str, (usize, &Way)> = HashMap::new();
    for (i, g) in gives.iter().enumerate() {
        for (n, way) in g {
            let (before, other) = *first.entry(n).or_insert((i, way));
            if before == i || may_be_twice(n) { continue; }
            match (other, way) {
                (Way::Import(a), Way::Import(b)) if a == b => {}
                // Every library of imports has them, and each of the same DLL the same ones.
                (Way::Table(a), Way::Table(b)) if a == b => {}
                // The same function by way of another file of Windows, or the same text in a header.
                (Way::Import(_), Way::Import(_)) | (Way::Any, Way::Any) => alone.extend([before, i]),
                _ => return Ok(Some(Err(format!("{n} is in {} and in {}", files[before].display(), files[i].display())))),
            }
        }
    }
    Ok(Some(Ok((all.into_iter().map(|n| n + "\n").collect(), alone, exports.into_iter().map(|n| n + "\n").collect(), asked, starters, is_open))))
}
/// What one library leaves: names for others, those it has only until somebody gives a better one, what it gives, what it hands on, and the libraries it asks for, and its lines of [`STARTERS`].
#[derive(Default)]
struct Leaves { names: Vec<String>, weak: Vec<String>, gives: Vec<(String, Way)>, exports: Vec<String>, asked: Vec<String>, starters: Vec<String>, /** It does something at the start. */ starts: bool, /** And nobody names it for the program. */ is_open: bool }

/// How a library gives a name. `Any`: another one of the same name will do.
#[derive(PartialEq)]
enum Way { /** From this file, which Windows loads. */ Import(String), /** A table of imports with this in it. */ Table([u8; 32]), Any, Alone }

/// What an object asks of the linker, without the quotes. A name in quotes can have spaces in it.
pub fn linker_words(text: &str) -> Vec<String> {
    let mut inside = false;
    text.split(|c: char| { if c == '"' { inside = !inside; } !inside && (c.is_ascii_whitespace() || c == '\0') }).filter(|w| !w.is_empty()).map(|w| w.replace('"', "")).collect()
}

/// Copies of the libraries without the types of their variables. `None`: somebody builds.
fn without_types(packages: &[String], to: &Path, quiet: &Quiet<'_>) -> Result<Option<Vec<String>>, String> {
    let _ = state::remove_folder(to);
    fs::create_dir_all(to).map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    for some in packages.chunks(16) {
        if (quiet.is_busy)() { let _ = state::remove_folder(to); return Ok(None); }
        out.extend(state::for_each(some, |f| {
            let Some(d) = fs::read(f).ok().and_then(|d| coff::lean(&d)) else { return f.clone() };
            let file = to.join(Path::new(f).file_name().unwrap_or_default());
            // The name may be there twice, and an object that cannot be written stays as it is.
            if file.exists() || fs::write(&file, d).is_err() { return f.clone(); }
            file.to_string_lossy().into_owned()
        }));
    }
    Ok(Some(out))
}

/// A program that does nothing but load the image. Now is the time to learn that the address is not free on this computer.
fn starts(image: &Path, title: &str, r: &Request, quiet: &Quiet<'_>) -> Result<Option<i32>, String> {
    let object = image.join("probe.obj");
    // `start: xor eax, eax; ret`
    let mut d = vec![0x64, 0x86, 1, 0, 0, 0, 0, 0, 64, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0];
    d.extend(b".text\0\0\0"); d.extend([0; 8]); d.extend(4u32.to_le_bytes()); d.extend(60u32.to_le_bytes()); d.extend([0; 12]); d.extend(0x6050_0020u32.to_le_bytes());
    d.extend([0x31, 0xc0, 0xc3, 0x90]);
    d.extend(b"start\0\0\0"); d.extend([0, 0, 0, 0, 1, 0, 0x20, 0, 2, 0]); d.extend(4u32.to_le_bytes());
    fs::write(&object, d).map_err(|e| e.to_string())?;
    let program = image.join("probe.exe");
    let begin = image.join("start.obj");
    fs::write(&begin, coff::start(&format!("{title}.dll"), &image.join(title).with_extension("dll").to_string_lossy(), "start", &[])).map_err(|e| e.to_string())?;
    let a: Vec<String> = ["-flavor", "link", "/NOLOGO", &format!("/ENTRY:{}", coff::START), "/SUBSYSTEM:CONSOLE", "/NODEFAULTLIB", "/FIXED", "/DYNAMICBASE:NO", "/HIGHENTROPYVA:NO"].map(str::to_owned).into_iter()
        .chain([format!("/BASE:0x{PROGRAM:X}"), format!("/OUT:{}", program.display()), object.to_string_lossy().into_owned(), begin.to_string_lossy().into_owned(), "kernel32.lib".into()])
        .chain(r.args.iter().filter(|a| a.get(1..9).is_some_and(|f| f.eq_ignore_ascii_case("libpath:"))).cloned())
        // The program's manifest says which version of a library of Windows the packages get, and an old one may lack what they ask for.
        .chain(r.natives.iter().filter(|f| is_resource(f)).map(|f| f.to_string_lossy().into_owned())).collect();
    match quietly(&r.lld.to_string_lossy(), &a, image, r, quiet)? { Some(0) => {} None => return Ok(None), Some(c) => return Err(format!("the probe cannot be linked ({c}){}", said(image))) }
    ravust_os::no_error_boxes();
    // Only with the libraries of Windows: one that lies elsewhere would have to be there for every program that uses the image.
    let bare = Request { env: std::iter::once(("PATH".to_owned(), std::env::var("SystemRoot").map(|r| format!("{r}\\System32;{r}")).unwrap_or_default())).collect(), cwd: image.to_owned(), ..fs::read(image.join(REQUEST)).ok().and_then(|b| serde_json::from_slice(&b).ok()).ok_or("the request cannot be read")? };
    let code = quietly(&program.to_string_lossy(), &[], image, &bare, quiet)?;
    for f in [object, begin, program] { let _ = fs::remove_file(f); }
    Ok(code)
}

fn said(image: &Path) -> String { fs::read(image.join("said")).map(|b| String::from_utf8_lossy(&b).lines().filter(|l| l.contains("error") || l.contains("LNK")).take(2).map(|l| format!("; {}", l.trim())).collect()).unwrap_or_default() }

/// Starts a program that nobody shall notice, and ends it when somebody begins to build: it holds the libraries open. `None`: it was ended.
fn quietly(program: &str, args: &[String], image: &Path, r: &Request, quiet: &Quiet<'_>) -> Result<Option<i32>, String> {
    let text = |e: std::io::Error| e.to_string();
    let skip = args.iter().take_while(|a| *a == "-flavor" || *a == "link").count();
    let mut c = Command::new(program);
    c.args(&args[..skip]);
    let file = image.join("arguments");
    if args.len() > skip {
        let words: String = args[skip..].iter().map(|a| format!("\"{}\"\n", a.replace('"', "\\\""))).collect();
        fs::File::create(&file).and_then(|mut f| f.write_all(&std::iter::once(0xfeffu16).chain(words.encode_utf16()).flat_map(u16::to_le_bytes).collect::<Vec<_>>())).map_err(text)?;
        c.arg(format!("@{}", file.display()));
    }
    let out = fs::File::create(image.join("said")).map_err(text)?;
    c.current_dir(if r.cwd.is_dir() { &r.cwd } else { image }).envs(&r.env).stdin(Stdio::null()).stderr(out.try_clone().map_err(text)?).stdout(out);
    (quiet.low)(&mut c);
    let there = cargos();
    // The linker holds packages open. Whoever deletes the target folder waits until it has ended.
    let profile = r.packages.iter().find_map(|p| profile_of(Path::new(p))).unwrap_or(Path::new(""));
    // Microsoft's lets nobody delete what it reads, `rust-lld` does.
    let watch = if crate::linker::is_microsofts(program) { let Some(w) = crate::inplace::Watch::alone(profile) else { return Ok(None) }; w } else { crate::inplace::Watch::over(profile) };
    if watch.is_late { return Ok(None); }
    let mut p = c.spawn().map_err(text)?;
    let code = loop {
        match p.try_wait().map_err(text)? { Some(s) => break s.code().or(Some(-1)), None => watch.wait() }
        if watch.is_wanted() || (quiet.is_busy)() || cargos().iter().any(|c| !there.contains(c)) { ravust_os::end(&mut p); break None; }
    };
    let _ = fs::remove_file(file);
    Ok(code)
}

/// For how long an image stays that no program in a target folder has, and how many of them at most: one is as large as the packages of a project.
const DAYS: u64 = 14;
const MOST: usize = 4;
/// After that only the part that a program needs to run stays, for programs that somebody has copied.
const COPIES: u64 = 60;
/// The names of those, a line each.
const KEPT: &str = "kept";

/// Deletes images that are not used.
pub fn sweep(root: &Path) {
    let used: HashSet<String> = crate::cold::users::folders(root).iter().flat_map(|p| beside(p)).collect();
    let below = |d: &Path| fs::read_dir(d).into_iter().flatten().filter_map(Result::ok).map(|e| e.path()).collect::<Vec<_>>();
    let days = |f: &Path| fs::metadata(f).and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok()).map_or(0, |a| a.as_secs() / 86400);
    let title = |f: &Path| f.extension().is_some_and(|e| e == "dll").then(|| f.file_stem().map(|s| s.to_string_lossy().into_owned())).flatten().filter(|n| is_title(n));
    let mut all: Vec<(std::time::SystemTime, PathBuf)> = Vec::new();
    for image in below(&root.join("once")) {
        let list = image.join(KEPT);
        let mut kept: Vec<String> = fs::read_to_string(&list).unwrap_or_default().lines().map(str::to_owned).collect();
        if !kept.is_empty() && days(&list) > COPIES {
            kept.retain(|k| used.contains(k) || fs::remove_file(image.join(k).with_extension("dll")).is_err());
            let _ = if kept.is_empty() { fs::remove_file(&list) } else { fs::write(&list, kept.join("\n")) };
        }
        let last = [WHOLE.good, LINES.good, LIGHT.good, FAILED, REQUEST].iter().filter_map(|f| fs::metadata(image.join(f)).and_then(|m| m.modified()).ok()).max();
        let names: Vec<String> = below(&image).iter().filter_map(|f| title(f)).collect();
        if let Some(t) = last { if !names.iter().any(|n| used.contains(n) && !kept.contains(n)) { all.push((t, image)); } } else if names.is_empty() { let _ = state::remove_folder(&image); } else if kept.is_empty() { let _ = fs::write(&list, names.join("\n")); }
    }
    all.sort_unstable_by(|a, b| b.cmp(a));
    for f in below(&root.join(REFUSED)) { if !fs::read_to_string(&f).is_ok_and(|i| is_name(&i) && root.join("once").join(i).is_dir()) { let _ = fs::remove_file(f); } }
    for (_, p) in all.iter().enumerate().filter(|(i, (t, _))| *i >= MOST || t.elapsed().is_ok_and(|a| a.as_secs() > DAYS * 86400)).map(|(_, e)| e) {
        // First the mark, so that nobody uses what is half deleted.
        for k in [&WHOLE, &LINES, &LIGHT] { let _ = fs::remove_file(p.join(k.good)); }
        if [&WHOLE, &LINES, &LIGHT].iter().any(|k| p.join(k.good).exists()) { continue; }
        let files = below(p);
        let names: Vec<String> = files.iter().filter_map(|f| title(f)).collect();
        if !names.is_empty() && fs::write(p.join(KEPT), names.join("\n")).is_err() { continue; }
        for f in files { if title(&f).is_none() && !f.ends_with(KEPT) { let _ = if f.is_dir() { fs::remove_dir_all(f) } else { fs::remove_file(f) }; } }
    }
}

/// Deletes all images. One that a running program holds open is left to [`sweep`].
pub fn clear(root: &Path) {
    for image in fs::read_dir(root.join("once")).into_iter().flatten().filter_map(Result::ok).map(|e| e.path()) {
        for k in [&WHOLE, &LINES, &LIGHT] { let _ = fs::remove_file(image.join(k.good)); }
        if ![&WHOLE, &LINES, &LIGHT].iter().any(|k| image.join(k.good).exists()) { let _ = fs::remove_dir_all(image); }
    }
    let _ = fs::remove_dir(root.join("once"));
    let _ = fs::remove_dir_all(root.join(REFUSED));
}

/// The images that lie beside the programs of a folder, after those are gone that none of the programs has.
fn beside(profile: &Path) -> HashSet<String> {
    let files: Vec<PathBuf> = places(profile).iter().flat_map(|d| fs::read_dir(d).into_iter().flatten().filter_map(Result::ok).map(|e| e.path())).collect();
    let is = |f: &Path, e: &str| f.extension().is_some_and(|x| x.eq_ignore_ascii_case(e));
    // Copies that were stopped ([`state::place`]). One that is being made is younger.
    let is_old = |f: &Path| fs::metadata(f).and_then(|m| m.created()).ok().and_then(|t| t.elapsed().ok()).is_some_and(|a| a.as_secs() > 3600);
    for f in files.iter().filter(|f| is(f, "part") && f.file_name().is_some_and(|n| n.to_string_lossy().split('.').next().is_some_and(is_title)) && is_old(f)) { let _ = fs::remove_file(f); }
    let name = |f: &Path| f.file_stem().map(|s| s.to_string_lossy().into_owned()).filter(|n| is_title(n));
    let mut there: HashSet<String> = files.iter().filter(|f| is(f, "dll")).filter_map(|f| name(f)).collect();
    if there.len() < 2 { return there; }
    // A link that ends right now lays its image after the program, and should this take it away all the same, the program finds the one in the store.
    let have: HashSet<String> = files.iter().filter(|f| is(f, "exe")).filter_map(|f| image_of(f)).collect();
    for f in files.iter().filter(|f| is(f, "dll") || is(f, "pdb")) { if let Some(n) = name(f) && !have.contains(&n) { let _ = fs::remove_file(f); } }
    there.retain(|n| have.contains(n) || places(profile).iter().any(|d| d.join(n).with_extension("dll").is_file()));
    there
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn which_programs_an_image_serves() {
        let list = |l: &'static str| l.split(' ').collect::<Vec<_>>();
        let parts = |l: &str| l.split(' ').map(str::to_owned).collect::<Vec<_>>();
        let holds = "+std !one +calm !two =kernel32.lib =ntdll.lib";
        for (mine, yes) in [
            ("std one calm two kernel32.lib ntdll.lib", true), ("one std two kernel32.lib calm ntdll.lib", true), ("one two std", true), ("one one two one std", true),
            ("std two one calm", false), ("std one calm", false), ("std one two more", false), ("one two ntdll.lib kernel32.lib", false),
        ] { assert_eq!(serves(list(holds).into_iter(), &parts(mine)), yes, "{mine}"); }
    }

    #[cfg(windows)]
    #[test]
    #[allow(clippy::unwrap_used)]
    fn a_copy_that_was_stopped_goes() {
        use std::os::windows::fs::FileTimesExt;
        let d = std::env::temp_dir().join(format!("ravust-stopped-{}", std::process::id()));
        fs::create_dir_all(&d).unwrap();
        for (name, hours) in [("packages-0123456789abcdef-light.dll.7.part", 2), ("packages-0123456789abcdef.pdb.7.part", 2), ("packages-0123456789abcdef.dll.8.part", 0), ("mine.dll.7.part", 2), ("packages-of-mine.part", 2)] {
            let f = fs::File::create(d.join(name)).unwrap();
            f.set_times(fs::FileTimes::new().set_created(std::time::SystemTime::now() - std::time::Duration::from_secs(hours * 3600 + 60))).unwrap();
        }
        beside(&d);
        let mut left: Vec<String> = fs::read_dir(&d).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
        left.sort();
        fs::remove_dir_all(&d).unwrap();
        assert_eq!(left, ["mine.dll.7.part", "packages-0123456789abcdef.dll.8.part", "packages-of-mine.part"]);
    }

    #[test]
    fn what_an_object_asks_for() {
        assert_eq!(linker_words("   /DEFAULTLIB:\"my lib.lib\" \"/EXPORT:a=b,DATA\" -defaultlib:x\0"), ["/DEFAULTLIB:my lib.lib", "/EXPORT:a=b,DATA", "-defaultlib:x"]);
    }
}
