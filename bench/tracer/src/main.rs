//! Measuring stand-in for rustc: runs it, adds pass timings for workspace crates, writes one line per call.
use std::{env, fs::OpenOptions, io::Write, process::{Command, Stdio}, time::{SystemTime, UNIX_EPOCH}};
use std::os::windows::io::AsRawHandle;
#[link(name = "kernel32")]
unsafe extern "system" { fn GetProcessTimes(process: *mut core::ffi::c_void, times: *mut u64, exit: *mut u64, kernel: *mut u64, user: *mut u64) -> i32; }
/// CPU seconds of a child that has ended, without its own children.
fn cpu(child: &std::process::Child) -> f64 {
    let (mut a, mut b, mut k, mut u) = (0, 0, 0, 0);
    // SAFETY: the handle belongs to `child` and is open; the four places are valid for writing.
    unsafe { GetProcessTimes(child.as_raw_handle().cast(), &mut a, &mut b, &mut k, &mut u) };
    (k + u) as f64 / 1e7
}
fn now() -> f64 { SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs_f64()).unwrap_or(0.0) }
fn main() {
    let mut a = env::args().skip(1);
    let rustc = a.next().unwrap_or_else(|| "rustc".into());
    let args: Vec<String> = a.collect();
    // Long command lines come in a file.
    let all: Vec<String> = args.iter().flat_map(|a| match a.strip_prefix('@') { Some(f) => std::fs::read_to_string(f).unwrap_or_default().lines().map(str::to_owned).collect(), None => vec![a.clone()] }).collect();
    let name = all.iter().position(|x| x == "--crate-name").and_then(|i| all.get(i + 1)).cloned().unwrap_or_default();
    let log = env::var("TRACE_LOG").unwrap_or_default();
    // Only path crates are compiled incrementally; those are the ones an edit reaches.
    let ours = env::var_os("TRACE_ALL").is_some() || all.iter().any(|x| x.starts_with("incremental="));
    let after = |key: &str| all.iter().position(|x| x == key).and_then(|i| all.get(i + 1)).cloned().unwrap_or_default();
    let kind = if all.iter().any(|x| x == "--test") { "test".into() } else { after("--crate-type") };
    let hash = all.iter().find_map(|x| x.strip_prefix("metadata=")).unwrap_or_default().to_owned();
    let level = all.iter().find_map(|x| x.strip_prefix("opt-level=")).unwrap_or("0").to_owned();
    let mut c = Command::new(&rustc);
    c.args(&args);
    if log.is_empty() || !ours || name.is_empty() {
        let s = c.status();
        std::process::exit(s.ok().and_then(|s| s.code()).unwrap_or(101));
    }
    c.arg("-Ztime-passes").arg("-Ztime-passes-format=json").env("RUSTC_BOOTSTRAP", "1").stdin(Stdio::null());
    c.stderr(Stdio::piped());
    let t0 = now();
    let mut child = match c.spawn() { Ok(c) => c, Err(e) => { eprintln!("{e}"); std::process::exit(101) } };
    let mut passes = String::new();
    // Up to here the front end, afterwards code generation.
    let mut front = 0.0;
    if let Some(err) = child.stderr.take() {
        use std::io::{BufRead, BufReader};
        for l in BufReader::new(err).lines().map_while(Result::ok) {
            if let Some(p) = l.strip_prefix("time: ") { if !passes.is_empty() { passes.push(',') } passes.push_str(p); }
            else { if front == 0.0 && l.contains("\"artifact\"") && l.contains(".rmeta") { front = cpu(&child); } eprintln!("{l}"); }
        }
    }
    let code = child.wait().ok().and_then(|s| s.code()).unwrap_or(101);
    let line = format!("{{\"crate\":\"{name}\",\"kind\":\"{kind}\",\"hash\":\"{hash}\",\"opt\":\"{level}\",\"cpu\":{:.3},\"front\":{front:.3},\"t0\":{t0:.4},\"t1\":{:.4},\"passes\":[{passes}]}}\n", cpu(&child), now());
    if let Ok(mut f) = OpenOptions::new().create(true).append(true).open(&log) { let _ = f.write_all(line.as_bytes()); }
    std::process::exit(code);
}
