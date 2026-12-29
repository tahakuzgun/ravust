//! The same calls on Linux. What has no counterpart there says so: nobody can hold back who opens a file, and nobody has to, because
//! Linux lets a file be deleted or replaced while somebody reads it.

use std::ffi::{CString, OsStr};
use std::fs;
use std::io;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::MetadataExt;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};

pub struct Guard;
impl Guard {
    pub fn on(_: &Path) -> Option<Self> { None }
    pub fn is_wanted(&self) -> bool { false }
    pub fn wait(&self, _: u32) -> bool { false }
    pub fn wait_any(_: &[&Self], _: u32) -> bool { false }
}

fn names(m: &fs::Metadata) -> Option<u32> { u32::try_from(m.nlink()).ok() }
pub fn links(file: &Path) -> Option<u32> { fs::metadata(file).ok().as_ref().and_then(names) }
pub fn names_of(file: &fs::File) -> Option<u32> { file.metadata().ok().as_ref().and_then(names) }

/// `st_blocks` counts pieces of 512 bytes, whatever the blocks of the file system are.
pub fn size_on_disk(file: &Path) -> Option<u64> { fs::metadata(file).ok().map(|m| m.blocks() * 512) }

pub fn free_space(folder: &Path) -> Option<u64> {
    let name = CString::new(folder.as_os_str().as_bytes()).ok()?;
    let mut to = std::mem::MaybeUninit::<libc::statvfs>::uninit();
    // SAFETY: `name` ends with a zero and lives until the call returns, and `to` is a valid place for the structure.
    if unsafe { libc::statvfs(name.as_ptr(), to.as_mut_ptr()) } != 0 { return None; }
    // SAFETY: the call has succeeded, so it has filled the structure.
    let s = unsafe { to.assume_init() };
    #[allow(clippy::unnecessary_cast, clippy::useless_conversion)] // Their width differs from one processor to the next.
    Some(u64::from(s.f_bavail).saturating_mul(s.f_frsize as u64))
}

/// Neither the size nor the content of a file tells whether these are changed: the times of these files come from another computer or another
/// system. FUSE is here because anything can be behind it.
const REMOTE: [u32; 17] = [
    0x6969,      // NFS
    0x517B,      // SMB
    0xFE53_4D42, // SMB 2
    0xFF53_4D42, // CIFS
    0x0102_1997, // 9P: a Windows drive in WSL 2
    0x5346_4846, // The same in WSL 1
    0x6573_5546, // FUSE, virtiofs
    0x00C3_6400, // Ceph
    0x5346_414F, // AFS
    0x6B41_4653, // AFS of the kernel
    0x7375_7245, // Coda
    0x564C,      // NCP
    0x0BD0_0BD0, // Lustre
    0x4750_4653, // GPFS
    0x0116_1970, // GFS 2
    0x7461_636F, // OCFS 2
    0x786F_4256, // A folder of the host in VirtualBox
];

pub fn is_remote(file: &Path) -> bool {
    let Ok(whole) = std::path::absolute(file) else { return false };
    // What is not there yet will lie where its folder does.
    let Some(there) = whole.ancestors().find(|p| p.exists()) else { return false };
    let Ok(name) = CString::new(there.as_os_str().as_bytes()) else { return false };
    let mut to = std::mem::MaybeUninit::<libc::statfs>::uninit();
    // SAFETY: `name` ends with a zero and lives until the call returns, and `to` is a valid place for the structure.
    if unsafe { libc::statfs(name.as_ptr(), to.as_mut_ptr()) } != 0 { return false; }
    // SAFETY: the call has succeeded, so it has filled the structure.
    let kind = unsafe { to.assume_init() }.f_type;
    // The number has 32 bits, and in a wider type some systems fill the rest with ones.
    #[allow(clippy::unnecessary_cast, clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    REMOTE.contains(&(kind as u32))
}

pub fn change_time(file: &Path) -> Option<u128> {
    let of = |m: fs::Metadata| Some(u128::try_from(m.ctime()).ok()? * 1_000_000_000 + u128::try_from(m.ctime_nsec()).ok()?);
    Some(fs::metadata(file).ok().and_then(of)?.max(fs::symlink_metadata(file).ok().and_then(of)?))
}

/// Milliseconds of the process itself, as on Windows, and not of those it has started. Only until somebody has waited for it: then Linux
/// forgets it, and another process can get its number.
pub fn processor_time(of: &Child) -> Option<u64> {
    let text = fs::read_to_string(format!("/proc/{}/stat", of.id())).ok()?;
    let mut fields = after_the_name(&text)?.split_ascii_whitespace();
    // The fields 14 and 15; the first one here is the third.
    let (user, kernel) = (fields.nth(11)?.parse::<u64>().ok()?, fields.next()?.parse::<u64>().ok()?);
    // SAFETY: takes a number and gives one.
    let ticks = u64::try_from(unsafe { libc::sysconf(libc::_SC_CLK_TCK) }).ok().filter(|t| *t > 0)?;
    Some((user + kernel) * 1000 / ticks)
}

/// The name of the program stands in brackets there and can hold brackets and spaces itself.
fn after_the_name(stat: &str) -> Option<&str> { stat.rsplit_once(')').map(|(_, rest)| rest) }

pub fn file_clock() -> Option<u128> {
    let mut to = std::mem::MaybeUninit::<libc::timespec>::uninit();
    // SAFETY: `to` has the size of what the system writes, and the system keeps no pointer to it.
    if unsafe { libc::clock_gettime(libc::CLOCK_REALTIME_COARSE, to.as_mut_ptr()) } != 0 { return None; }
    // SAFETY: the call succeeded, so all of it is written.
    let t = unsafe { to.assume_init() };
    Some(u128::try_from(t.tv_sec).ok()? * 1_000_000_000 + u128::try_from(t.tv_nsec).ok()?)
}

pub fn own_processor_time() -> Option<u64> {
    let mut to = std::mem::MaybeUninit::<libc::timespec>::uninit();
    // SAFETY: the clock is the one of this process, and `to` is a valid place for the structure.
    if unsafe { libc::clock_gettime(libc::CLOCK_PROCESS_CPUTIME_ID, to.as_mut_ptr()) } != 0 { return None; }
    // SAFETY: the call has succeeded, so it has filled the structure.
    let t = unsafe { to.assume_init() };
    #[allow(clippy::unnecessary_fallible_conversions, clippy::useless_conversion)] // As above.
    Some(u64::try_from(t.tv_sec).ok()? * 1000 + u64::try_from(t.tv_nsec).ok()? / 1_000_000)
}

/// Linux keeps the first 15 bytes of a name.
pub fn running(name: &str) -> Vec<u32> {
    let short = &name.as_bytes()[..name.len().min(15)];
    fs::read_dir("/proc").into_iter().flatten().filter_map(Result::ok).filter_map(|e| e.file_name().to_str()?.parse::<u32>().ok())
        .filter(|p| fs::read(format!("/proc/{p}/comm")).is_ok_and(|n| n.strip_suffix(b"\n").unwrap_or(&n) == short)).collect()
}

/// In the form of a Windows command line, words with a space in marks. Nothing for a process that has ended and that nobody has waited for.
pub fn command_line(process: u32) -> Option<String> {
    let all = fs::read(format!("/proc/{process}/cmdline")).ok().filter(|a| !a.is_empty())?;
    let words = all.strip_suffix(b"\0").unwrap_or(&all).split(|b| *b == 0).map(String::from_utf8_lossy);
    Some(words.map(|w| if w.is_empty() || w.contains(char::is_whitespace) { format!("\"{w}\"") } else { w.into_owned() }).collect::<Vec<_>>().join(" "))
}

/// Number and start of the process, and which start of the computer it was: numbers are given again.
pub fn above(name: &str) -> Option<String> {
    let mut process = std::os::unix::process::parent_id();
    while process > 1 {
        let stat = fs::read_to_string(format!("/proc/{process}/stat")).ok()?;
        let fields: Vec<&str> = after_the_name(&stat)?.split_ascii_whitespace().collect();
        let own = &stat[stat.find('(')? + 1..stat.rfind(')')?];
        if own.as_bytes() == &name.as_bytes()[..name.len().min(15)] {
            let started = fs::read_to_string("/proc/sys/kernel/random/boot_id").ok()?;
            return Some(format!("{process}-{}-{}", fields.get(19)?, started.trim()));
        }
        process = fields.get(1)?.parse().ok()?;
    }
    None
}

/// What the computer has, or what the container may still take when that is less.
pub fn free_memory() -> Option<u64> {
    let text = fs::read_to_string("/proc/meminfo").ok()?;
    let line = text.lines().find_map(|l| l.strip_prefix("MemAvailable:"))?;
    let all = line.trim().strip_suffix("kB")?.trim().parse::<u64>().ok()? << 10;
    Some(fs::read_to_string("/proc/self/cgroup").ok().and_then(|own| left_of_groups(&own, Path::new("/sys/fs/cgroup"))).map_or(all, |left| left.min(all)))
}

/// `own`: lines `<number>:<what it limits>:<folder>`. Version 2 has one line with nothing in the middle; in version 1 the memory has a line and a
/// tree of its own. Every group above has a limit as well. Inside of a container the folder may be told as the host sees it, and then only
/// the top of the tree is there.
fn left_of_groups(own: &str, top: &Path) -> Option<u64> {
    let number = |f: PathBuf| fs::read_to_string(f).ok()?.trim().parse::<u64>().ok();
    own.lines().filter_map(|l| { let mut p = l.splitn(3, ':'); p.next()?; Some((p.next()?, p.next()?)) }).filter_map(|(what, folder)| {
        let (top, most, now, cache) = if what.is_empty() { (top.to_owned(), "memory.max", "memory.current", "inactive_file ") }
            else if what.split(',').any(|w| w == "memory") { (top.join("memory"), "memory.limit_in_bytes", "memory.usage_in_bytes", "total_inactive_file ") }
            else { return None };
        let start = top.join(folder.trim_start_matches('/'));
        start.ancestors().take_while(|d| d.starts_with(&top)).filter_map(|d| {
            let most = number(d.join(most))?;
            // Files that were read once are given back when somebody needs the place.
            let given_back = fs::read_to_string(d.join("memory.stat")).ok().and_then(|s| s.lines().find_map(|l| l.strip_prefix(cache)?.trim().parse::<u64>().ok())).unwrap_or(0);
            Some(most.saturating_sub(number(d.join(now))?.saturating_sub(given_back)))
        }).min()
    }).min()
}

pub fn on_battery() -> bool { is_on_battery(Path::new("/sys/class/power_supply")) }

/// A computer without a battery is not on one, and neither is one whose mouse has a battery (`scope` is `Device`).
fn is_on_battery(supplies: &Path) -> bool {
    let all: Vec<PathBuf> = fs::read_dir(supplies).into_iter().flatten().filter_map(Result::ok).map(|e| e.path()).collect();
    let says = |d: &PathBuf, what: &str, text: &str| fs::read_to_string(d.join(what)).is_ok_and(|t| t.trim() == text);
    let is_fed = all.iter().any(|d| !says(d, "type", "Battery") && !says(d, "scope", "Device") && says(d, "online", "1"));
    !is_fed && all.iter().any(|d| says(d, "type", "Battery") && !says(d, "scope", "Device") && says(d, "status", "Discharging"))
}

/// Linux ties a child to its parent only at its start, and this gets one that runs already. Whoever asks is told so.
pub struct Job;
pub fn tie(_: &Child) -> Option<Job> { None }

pub fn hurry(_: &Child) {}
pub fn no_error_boxes() {}
pub fn cpp_name(_: &str) -> Option<String> { None }

/// Whoever works in the quiet was started behind all others ([`start_apart`]), and the programs it starts are so from the beginning.
pub fn after_others(_: &std::process::Child) {}

/// Apart: a session of its own, so that Ctrl+C in the terminal and its end do not reach it, and no open file of this process. A `flock` that
/// a script holds over `cargo build` would otherwise stay until the work has ended.
pub fn start_apart(program: &Path, args: &[&OsStr], folder: &Path) -> io::Result<()> {
    let mut c = Command::new(program);
    c.args(args).current_dir(folder).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    // SAFETY: what runs between fork and exec only calls the system, takes no lock and asks for no memory.
    unsafe { c.pre_exec(|| { libc::setsid(); close_on_exec(); yield_to_all(); Ok(()) }); }
    c.spawn().map(|_| ())
}

/// Every open file but the three streams is closed when the program begins. Not at once, because the standard library still tells an error through one.
fn close_on_exec() {
    const FIRST: libc::c_uint = 3;
    // SAFETY: takes three numbers and changes a mark of open files, which every program expects to have on them.
    if unsafe { libc::syscall(libc::SYS_close_range, FIRST, libc::c_uint::MAX, libc::CLOSE_RANGE_CLOEXEC) } == 0 { return; }
    // Before Linux 5.11.
    for f in 3..4096 {
        // SAFETY: a number that is no open file gives an error and does nothing.
        unsafe { libc::fcntl(f, libc::F_SETFD, libc::FD_CLOEXEC); }
    }
}

/// Only the time of the processor and of the drive that nobody else wants. Each of them may be refused, and then it is as it was.
fn yield_to_all() {
    const IDLE_CLASS: libc::c_int = 3 << 13;
    const OF_A_PROCESS: libc::c_int = 1;
    // SAFETY: zeros are a valid value for this structure of numbers, and it lives until the call returns. The rest takes numbers; 0 names this process.
    unsafe {
        let none: libc::sched_param = std::mem::zeroed();
        libc::sched_setscheduler(0, libc::SCHED_IDLE, &raw const none);
        libc::setpriority(libc::PRIO_PROCESS, 0, 19);
        libc::syscall(libc::SYS_ioprio_set, OF_A_PROCESS, 0, IDLE_CLASS);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::fd::AsRawFd;
    use std::time::{Duration, Instant};

    /// What is written after a look at the clock has no earlier time, and the clock gets past what was written before.
    #[test]
    #[allow(clippy::unwrap_used)]
    fn the_clock_of_files() {
        let d = folder("clock");
        for i in 0..50 {
            let before = file_clock().unwrap();
            fs::write(d.join("a"), i.to_string()).unwrap();
            let time = fs::metadata(d.join("a")).unwrap().modified().unwrap().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
            assert!(time >= before && change_time(&d.join("a")).unwrap() >= before, "{before} {time}");
            let end = Instant::now() + Duration::from_secs(1);
            while file_clock().unwrap() <= time { assert!(Instant::now() < end); std::thread::sleep(Duration::from_micros(300)); }
        }
        fs::remove_dir_all(d).unwrap();
    }

    /// A folder of this test, empty.
    fn folder(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("ravust-os-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).expect("a folder");
        d
    }
    fn write(file: PathBuf, text: &str) { fs::create_dir_all(file.parent().expect("a folder")).and_then(|()| fs::write(file, text)).expect("a file"); }
    fn until(what: &str, is: impl Fn() -> bool) { let begun = Instant::now(); while !is() { assert!(begun.elapsed() < Duration::from_secs(20), "{what}"); std::thread::sleep(Duration::from_millis(10)); } }

    #[test]
    fn names_sizes_and_times_of_a_file() {
        let d = folder("file");
        let (one, two) = (d.join("one"), d.join("two"));
        fs::write(&one, vec![7; 100_000]).expect("a file");
        fs::File::open(&one).and_then(|f| f.sync_all()).expect("on the disk");
        assert_eq!((links(&one), names_of(&fs::File::open(&one).expect("open"))), (Some(1), Some(1)));
        let before = change_time(&one).expect("a time");
        std::thread::sleep(Duration::from_millis(30));
        fs::hard_link(&one, &two).expect("a second name");
        assert_eq!((links(&one), names_of(&fs::File::open(&two).expect("open"))), (Some(2), Some(2)));
        assert!(size_on_disk(&one).is_some_and(|s| s >= 4096), "{:?}", size_on_disk(&one));
        // A program can set the time of the content back, but not this one.
        fs::File::options().write(true).open(&one).and_then(|f| f.set_modified(std::time::UNIX_EPOCH)).expect("another time");
        assert!(change_time(&one).expect("a time") > before);
        assert!(links(&d.join("none")).is_none() && change_time(&d.join("none")).is_none() && size_on_disk(&d.join("none")).is_none());
        let _ = fs::remove_dir_all(d);
    }

    #[test]
    fn the_drive_of_a_folder() {
        assert!(free_space(&std::env::temp_dir()).is_some_and(|f| f > 0));
        assert_eq!(free_space(Path::new("/there/is/no/such/folder")), None);
        assert!(!is_remote(Path::new("/proc/self/stat")) && !is_remote(Path::new("/there/is/no/such/folder")));
    }

    #[test]
    fn time_and_command_of_another_process() {
        // It works for a moment and then waits.
        let mut child = Command::new("sh").args(["-c", "i=0; while [ $i -lt 200000 ]; do i=$((i+1)); done; read x", "two words", "clean"]).stdin(Stdio::piped()).spawn().expect("sh");
        until("it never works", || processor_time(&child).is_some_and(|t| t >= 20));
        assert!(running("sh").contains(&child.id()) && !running("s").contains(&child.id()));
        let line = command_line(child.id()).expect("a command");
        assert!(line.starts_with("sh -c \"i=0;") && line.ends_with("\" \"two words\" clean"), "{line}");
        child.kill().expect("its end");
        until("it does not end", || command_line(child.id()).is_none());
        let _ = child.wait();
        assert_eq!((processor_time(&child), command_line(child.id())), (None, None));
        assert_eq!(after_the_name("7 (a) b) R 1"), Some(" R 1"));
        let before = own_processor_time().expect("a time");
        let begun = Instant::now();
        while own_processor_time().is_none_or(|t| t < before + 20) { assert!(begun.elapsed() < Duration::from_secs(20)); std::hint::black_box(0); }
    }

    /// The test runner's name is not known here, but its parents are the same for every question.
    #[test]
    fn a_process_above() {
        let parent = fs::read_to_string(format!("/proc/{}/comm", std::os::unix::process::parent_id())).expect("a parent");
        let word = above(parent.trim_end()).expect("the parent");
        assert!(word.starts_with(&format!("{}-", std::os::unix::process::parent_id())) && word.split('-').nth(1).is_some_and(|t| t.parse::<u64>().is_ok_and(|t| t > 0)), "{word}");
        assert_eq!(above(parent.trim_end()), Some(word));
        assert_eq!(above("nobody has this"), None);
    }

    #[test]
    fn memory_of_a_group() {
        assert!(free_memory().is_some_and(|m| m > 0));
        let d = folder("groups");
        assert_eq!(left_of_groups("0::/a/b\n", &d), None);
        for (f, t) in [("a/b/memory.max", "max\n"), ("a/b/memory.current", "5\n"), ("a/memory.max", "1000\n"), ("a/memory.current", "700\n"), ("a/memory.stat", "anon 1\ninactive_file 200\n"), ("memory.max", "5000\n"), ("memory.current", "100\n")] { write(d.join(f), t); }
        assert_eq!((left_of_groups("0::/a/b\n", &d), left_of_groups("0::/\n", &d), left_of_groups("3:cpu:/a\n", &d)), (Some(500), Some(4900), None));
        // Told as the host sees it.
        assert_eq!(left_of_groups("0::/docker/0123\n", &d), Some(4900));
        for (f, t) in [("memory/x/memory.limit_in_bytes", "900\n"), ("memory/x/memory.usage_in_bytes", "950\n"), ("memory/x/memory.stat", "total_inactive_file 60\n")] { write(d.join(f), t); }
        assert_eq!(left_of_groups("9:cpu,memory:/x\n", &d), Some(10));
        let _ = fs::remove_dir_all(d);
    }

    #[test]
    fn what_feeds_the_computer() {
        let d = folder("power");
        assert!(!is_on_battery(&d) && !is_on_battery(&d.join("none")));
        for (f, t) in [("mouse/type", "Battery\n"), ("mouse/scope", "Device\n"), ("mouse/status", "Discharging\n")] { write(d.join(f), t); }
        assert!(!is_on_battery(&d), "the battery of a mouse");
        for (f, t) in [("BAT0/type", "Battery\n"), ("BAT0/status", "Discharging\n"), ("AC/type", "Mains\n"), ("AC/online", "0\n")] { write(d.join(f), t); }
        assert!(is_on_battery(&d));
        write(d.join("AC/online"), "1\n");
        assert!(!is_on_battery(&d));
        let _ = fs::remove_dir_all(d);
    }

    /// Its own session, no file of this process, and it gives way to everybody.
    #[test]
    fn a_program_that_stays() {
        let d = folder("apart");
        let held = fs::File::create(d.join("held")).expect("a file");
        // As a shell or cargo hands it down.
        // SAFETY: the file is open, and only a mark of it changes.
        assert_eq!(unsafe { libc::fcntl(held.as_raw_fd(), libc::F_SETFD, 0) }, 0);
        let say = "cat /proc/$$/stat > stat; ls -l /proc/$$/fd > files; pwd > folder; echo \"$1\" > last";
        start_apart(Path::new("/bin/sh"), &["-c".as_ref(), say.as_ref(), "sh".as_ref(), "two words".as_ref()], &d).expect("it starts");
        until("it never ends", || fs::read_to_string(d.join("last")).is_ok_and(|t| t == "two words\n"));
        let read = |f: &str| fs::read_to_string(d.join(f)).expect("a file");
        let (stat, files) = (read("stat"), read("files"));
        let fields: Vec<&str> = after_the_name(&stat).expect("fields").split_ascii_whitespace().collect();
        let id = stat.split(' ').next().expect("a number");
        assert_eq!((fields[3], fields[16], fields[38]), (id, "19", "5"), "session, nice and kind of the process: {stat}");
        assert!(files.contains("/dev/null") && !files.contains("held"), "{files}");
        assert_eq!(read("folder").trim(), fs::canonicalize(&d).expect("a folder").to_string_lossy());
        let _ = fs::remove_dir_all(d);
    }
}
