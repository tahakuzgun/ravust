//! The command line cargo gives to rustc.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

#[derive(Debug, Default)]
pub struct Call {
    pub args: Vec<String>,
    pub crate_name: String,
    pub crate_types: Vec<String>,
    pub emit: Vec<String>,
    pub out_dir: PathBuf,
    pub extra: String,
    pub incremental: PathBuf,
    pub test: bool,
    pub externs: Vec<PathBuf>,
    /// The name in the source of each of them.
    pub extern_names: Vec<String>,
    pub native_dirs: Vec<PathBuf>,
    pub linker: Option<String>,
    /// Made for Windows with Microsoft's linker, on Windows: the only case in which this tool links.
    pub msvc: bool,
    /// Made for Linux, on Linux. Its libraries are kept above an edit, and rustc calls the linker itself.
    pub elf: bool,
    pub edition: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// Only metadata is made (`cargo check`).
    Check,
    /// An `.rlib` with its `.rmeta`.
    Lib,
    /// Something the linker makes: program, test, procedural macro.
    Linked,
}

impl Call {
    /// `None` when the call is something this tool leaves alone.
    pub fn parse(raw: &[OsString]) -> Option<Self> {
        let mut c = Self { msvc: cfg!(all(windows, target_env = "msvc")), elf: cfg!(target_os = "linux"), ..Self::default() };
        for a in raw {
            let a = a.to_str()?;
            if let Some(file) = a.strip_prefix('@') { c.args.extend(std::fs::read_to_string(file).ok()?.lines().map(str::to_owned)); }
            else { c.args.push(a.to_owned()); }
        }
        let args = std::mem::take(&mut c.args);
        let mut i = 0;
        while i < args.len() {
            let a = args[i].as_str();
            let next = args.get(i + 1).map(String::as_str);
            // `--flag value`, `--flag=value`
            let value = |name: &str| -> Option<(String, usize)> {
                if a == name { next.map(|n| (n.to_owned(), 2)) } else { a.strip_prefix(name).and_then(|r| r.strip_prefix('=')).map(|r| (r.to_owned(), 1)) }
            };
            let mut step = 1;
            if let Some((v, n)) = value("--crate-name") { c.crate_name = v; step = n; }
            else if let Some((v, n)) = value("--crate-type") { c.crate_types.extend(v.split(',').map(str::to_owned)); step = n; }
            else if let Some((v, n)) = value("--emit") { c.emit.extend(v.split(',').map(str::to_owned)); step = n; }
            else if let Some((v, n)) = value("--out-dir") { c.out_dir = v.into(); step = n; }
            else if let Some((v, n)) = value("--extern") {
                // `priv:name=path`
                if let Some((name, path)) = v.split_once('=') { c.externs.push(path.into()); c.extern_names.push(name.rsplit(':').next().unwrap_or(name).to_owned()); }
                step = n;
            }
            else if let Some((v, n)) = value("--target") { c.msvc = cfg!(windows) && v.contains("windows-msvc"); c.elf = cfg!(target_os = "linux") && v.contains("-linux-") && !v.ends_with(".json"); step = n; }
            else if let Some((v, n)) = value("--edition") { c.edition = v.parse().unwrap_or(0); step = n; }
            // `interface.rs` relies on libraries being built without it.
            else if let Some((v, n)) = value("--cfg") { if v == "test" { return None; } step = n; }
            else if a == "--test" { c.test = true; }
            else if a == "-o" || a == "--print" || a.starts_with("--print=") || a == "-" { return None; }
            else if a == "-L" || a.starts_with("-L") {
                let v = if a == "-L" { step = 2; next? } else { &a[2..] };
                let (kind, dir) = v.split_once('=').unwrap_or(("all", v));
                if kind != "dependency" && kind != "crate" { c.native_dirs.push(dir.into()); }
            }
            else if a == "-l" || a.starts_with("-l") { if a == "-l" { step = 2; } }
            else if a == "-C" || a == "--codegen" || a.starts_with("-C") {
                let v = if a == "-C" || a == "--codegen" { step = 2; next? } else { &a[2..] };
                if let Some(v) = v.strip_prefix("extra-filename=") { c.extra = v.to_owned(); }
                else if let Some(v) = v.strip_prefix("incremental=") { c.incremental = v.into(); }
                else if let Some(v) = v.strip_prefix("linker=") { c.linker = Some(v.to_owned()); }
                else if v.starts_with("lto") && !matches!(v, "lto=off" | "lto=no" | "lto=false" | "lto=n") || v.starts_with("linker-plugin-lto") || v.starts_with("save-temps") || v.starts_with("profile-") || v.starts_with("instrument-coverage") { return None; }
            }
            i += step;
        }
        c.args = args;
        if c.crate_types.is_empty() { c.crate_types.push("bin".into()); }
        (!c.crate_name.is_empty() && c.incremental.is_dir_name() && !c.out_dir.as_os_str().is_empty() && c.emit.iter().any(|e| e == "dep-info")).then_some(c)
    }
    pub fn kind(&self) -> Option<Kind> {
        let emits = |w: &str| self.emit.iter().any(|e| e == w);
        if self.emit.iter().any(|e| !matches!(e.as_str(), "dep-info" | "metadata" | "link")) { return None; }
        if !emits("link") { return emits("metadata").then_some(Kind::Check); }
        if self.test || self.crate_types.iter().all(|t| t == "bin" || t == "proc-macro") { return self.msvc.then_some(Kind::Linked); }
        // Which crates hold changed code is read out of the debug information, and only two forms of it are understood: Microsoft's, and that of
        // Linux (`dwarf.rs`), there as long as all of it lies in the objects. For other targets everything above an edit is compiled.
        ((self.msvc || self.elf && !self.splits()) && self.crate_types.iter().all(|t| t == "lib" || t == "rlib")).then_some(Kind::Lib)
    }
    /// Does the compiler put a part of the debug information into files of its own?
    fn splits(&self) -> bool { self.args.iter().any(|a| a.trim_start_matches("-C").strip_prefix("split-debuginfo=").is_some_and(|v| v != "off") || a.contains("split-dwarf")) }
    /// Name of the output files without `lib` and extension.
    pub fn stem(&self) -> String { format!("{}{}", self.crate_name, self.extra) }
    /// Name that is unique within the profile. Cargo may leave the hash out of a program's file name; then the folder tells.
    pub fn unit(&self) -> String {
        if !self.extra.is_empty() { return self.stem(); }
        unit_in(&self.crate_name, &self.out_dir)
    }
    pub fn root(&self) -> PathBuf { self.incremental.parent().unwrap_or(Path::new(".")).join(crate::name::FOLDER) }
    /// Does the object code carry line numbers?
    pub fn has_lines(&self) -> bool {
        let level = self.args.iter().filter_map(|a| a.strip_prefix("-Cdebuginfo=").or_else(|| a.strip_prefix("debuginfo="))).next_back();
        level.is_some_and(|l| l != "0" && l != "none") || level.is_none() && self.args.iter().any(|a| a == "-g")
    }
    /// Does this call make object code whose lines stand only where [`crate::lines`] looks? Every option has to be known for that.
    pub fn lines_can_be_written(&self) -> bool {
        const KNOWN: &[&str] = &[
            "opt-level", "debuginfo", "metadata", "extra-filename", "incremental", "embed-bitcode", "debug-assertions", "overflow-checks", "split-debuginfo", "linker", "link-arg", "link-args",
            "target-feature", "target-cpu", "codegen-units", "force-frame-pointers", "strip", "panic", "prefer-dynamic", "relocation-model", "lto", "linker-flavor", "symbol-mangling-version",
        ];
        let mut args = self.args.iter();
        let mut options = Vec::new();
        while let Some(a) = args.next() {
            if a == "-g" { continue; }
            // It only makes rustc check its own state.
            if a == "-Zincremental-verify-ich" { continue; }
            if a.starts_with("-Z") || a.contains("remap-path") || a.starts_with("-O") { return false; }
            if a == "-C" || a == "--codegen" { let Some(o) = args.next() else { return false }; options.push(o.as_str()); } else if let Some(o) = a.strip_prefix("-C").or_else(|| a.strip_prefix("--codegen=")) { options.push(o); }
        }
        self.unoptimised() && self.has_lines() && options.iter().all(|o| { let (name, value) = o.split_once('=').unwrap_or((o, "")); KNOWN.contains(&name) && (name != "lto" || value == "off" || value == "no") })
    }
    /// Without optimisation a function that this crate compiles for itself always leaves its line numbers in the objects.
    pub fn unoptimised(&self) -> bool {
        let mut levels = self.args.iter().zip(self.args.iter().skip(1).map(Some).chain([None])).filter_map(|(a, next)| {
            a.strip_prefix("-Copt-level=").or_else(|| (a == "-C").then(|| next?.strip_prefix("opt-level=")).flatten())
        });
        levels.all(|l| l == "0") && !self.args.iter().any(|a| a == "-O" || a.contains("inline-mir") || a.contains("mir-opt-level"))
    }
    pub fn dep_info(&self) -> PathBuf { self.out_dir.join(format!("{}.d", self.stem())) }
    pub fn output(&self, ext: &str) -> PathBuf { self.out_dir.join(format!("lib{}.{ext}", self.stem())) }
}

pub fn unit_in(name: &str, out_dir: &Path) -> String { format!("{name}-{}", &blake3::hash(out_dir.to_string_lossy().as_bytes()).to_hex()[..16]) }

trait DirName { fn is_dir_name(&self) -> bool; }
impl DirName for PathBuf { fn is_dir_name(&self) -> bool { self.parent().is_some_and(|p| !p.as_os_str().is_empty()) } }

/// Files and environment variables from the dep-info file, the same list cargo uses.
pub fn dep_info(path: &Path) -> Option<(Vec<String>, Vec<(String, Option<String>)>)> {
    let text = std::fs::read_to_string(path).ok()?;
    let (mut files, mut env) = (Vec::new(), Vec::new());
    for line in text.lines() {
        if let Some(e) = line.strip_prefix("# env-dep:") {
            let (k, v) = e.split_once('=').map_or((e, None), |(k, v)| (k, Some(v)));
            env.push((unescape(k), v.map(unescape)));
        } else if let Some(f) = line.strip_suffix(':') && !line.starts_with('#') { files.push(f.replace("\\ ", " ")); }
    }
    Some((files, env))
}

/// The dep-info file with every name and value passed through `change`, which sees them as they are. In the file two rules hold: values of
/// variables have `\\`, `\n` and `\r` for a backslash and line ends, lists of files have only `\ ` for a space inside a name.
pub fn change_dep_info(text: &str, change: impl Fn(String) -> String) -> String {
    text.split_inclusive('\n').map(|line| {
        let (line, end) = line.strip_suffix('\n').map_or((line, ""), |l| (l, "\n"));
        let new = match line.strip_prefix("# env-dep:") {
            Some(e) => match e.split_once('=') { Some((k, v)) => format!("# env-dep:{k}={}", escape(&change(unescape(v)))), None => line.to_owned() },
            // The spaces between names step aside, so that a name with a space is whole.
            None => change(line.replace("\\ ", "\u{2}").replace(' ', "\u{1}").replace('\u{2}', " ")).replace(' ', "\\ ").replace('\u{1}', " "),
        };
        new + end
    }).collect()
}

fn escape(s: &str) -> String { s.replace('\\', "\\\\").replace('\n', "\\n").replace('\r', "\\r") }

fn unescape(s: &str) -> String {
    let (mut out, mut it) = (String::new(), s.chars());
    while let Some(c) = it.next() {
        if c != '\\' { out.push(c); continue; }
        match it.next() { Some('n') => out.push('\n'), Some('r') => out.push('\r'), Some(c) => out.push(c), None => out.push('\\') }
    }
    out
}

/// The same call without `-C incremental`. Where rustc keeps its notes, and whether it does, says nothing about what the code does.
pub fn without_notes(args: &[String]) -> Vec<String> {
    let mut new: Vec<String> = Vec::with_capacity(args.len());
    for a in args {
        if a.starts_with("incremental=") && new.last().is_some_and(|l| l == "-C" || l == "--codegen") { new.pop(); } else if !a.starts_with("-Cincremental=") && !a.starts_with("--codegen=incremental=") { new.push(a.clone()); }
    }
    new
}

#[cfg(test)]
mod tests {
    use super::*;
    fn call(s: &str) -> Option<Call> { Call::parse(&s.split(' ').map(OsString::from).collect::<Vec<_>>()) }
    #[test]
    fn a_library_call() {
        let c = call("--crate-name a --edition=2024 src/lib.rs --crate-type lib --emit=dep-info,metadata,link --target x86_64-pc-windows-msvc -C debuginfo=2 -C extra-filename=-1f --out-dir t/debug/deps -C incremental=t/debug/incremental -L dependency=t/debug/deps --extern b=t/debug/deps/libb-2.rmeta -L native=x");
        let c = c.as_ref();
        assert_eq!(c.and_then(Call::kind), cfg!(windows).then_some(Kind::Lib));
        assert_eq!(c.map(Call::stem).as_deref(), Some("a-1f"));
        assert_eq!(c.map(|c| c.externs.len()), Some(1));
        assert_eq!(c.map(|c| c.native_dirs.len()), Some(1));
        assert_eq!(c.map(|c| c.root()), Some(Path::new("t/debug").join(crate::name::FOLDER)));
    }
    /// The lines of a function stand elsewhere in the objects for other targets, and nobody would see who holds an old one.
    #[test]
    fn a_library_for_another_target() {
        let kind = |target: &str, emit: &str| call(&format!("--crate-name a src/lib.rs --crate-type lib --emit={emit} -C extra-filename=-1f --out-dir t/deps -C incremental=t/i --target {target}")).and_then(|c| c.kind());
        for t in ["x86_64-pc-windows-gnu", "x86_64-unknown-linux-gnu", "aarch64-linux-android", "thumbv7em-none-eabihf", "wasm32-unknown-unknown"] { assert_eq!(kind(t, "dep-info,metadata,link"), (cfg!(target_os = "linux") && t.contains("-linux-")).then_some(Kind::Lib), "{t}"); }
        assert_eq!(kind("aarch64-pc-windows-msvc", "dep-info,metadata,link"), cfg!(windows).then_some(Kind::Lib));
        for split in ["split-debuginfo=unpacked", "split-debuginfo=packed", "split-debuginfo=off"] { assert_eq!(kind(&format!("x86_64-unknown-linux-gnu -C {split}"), "dep-info,metadata,link"), (cfg!(target_os = "linux") && split.ends_with("off")).then_some(Kind::Lib), "{split}"); }
        // A check makes no objects.
        assert_eq!(kind("x86_64-unknown-linux-gnu", "dep-info,metadata"), Some(Kind::Check));
    }
    /// Folders whose names begin with the letters of an escape: a lost backslash would give another folder without any error.
    #[test]
    fn folders_in_dep_info() {
        let text = |folder: &str| format!("C:\\t\\a.d: C:\\p\\{0}\\src\\lib.rs {1}\\src\\my\\ text.txt\n\n{1}\\src\\my\\ text.txt:\n\n# env-dep:CARGO_MANIFEST_DIR={2}\n# env-dep:LINES=one\\ntwo\\\\n\n# env-dep:UNSET\n", "x", folder.replace(' ', "\\ "), folder.replace('\\', "\\\\"));
        for (from, to) in [("/word", "C:\\new\\run"), ("/word", "C:\\r\\0 n"), ("C:\\new\\run", "/word"), ("C:\\two words\\nn", "/word")] {
            assert_eq!(change_dep_info(&text(from), |t| t.replace(from, to)), text(to));
        }
        assert_eq!(change_dep_info(&text("C:\\new"), |t| t), text("C:\\new"));
        assert_eq!(unescape("C:\\\\new\\\\run"), "C:\\new\\run");
    }
    #[test]
    fn calls_that_are_left_alone() {
        assert!(call("-vV").is_none());
        assert!(call("--crate-name a src/lib.rs --crate-type lib --emit=dep-info,metadata,link -C extra-filename=-1f --out-dir t/deps").is_none());
        assert!(call("--crate-name a src/main.rs --crate-type bin --emit=dep-info,link --out-dir t/x/out -C incremental=t/i").is_some_and(|c| c.unit() != c.stem()));
        assert!(call("--crate-name a src/lib.rs --crate-type lib --emit=dep-info,link -C lto=fat -C extra-filename=-1f --out-dir t/deps -C incremental=t/i").is_none());
        assert_eq!(call("--crate-name a src/lib.rs --crate-type cdylib --crate-type rlib --emit=dep-info,link -C extra-filename=-1f --out-dir t/deps -C incremental=t/i").and_then(|c| c.kind()), None);
    }
}
