//! The calls of the operating system that the standard library does not have. All unsafe code of the project is here.

use std::path::Path;

/// Bytes a file takes on the disk. Less than its size when Windows keeps it compressed.
pub fn size_on_disk(file: &Path) -> Option<u64> { imp::size_on_disk(file) }

/// Number of names a file has on its drive.
pub fn links(file: &Path) -> Option<u32> { imp::links(file) }

/// Bytes that this user may still write on the drive of this folder.
pub fn free_space(folder: &Path) -> Option<u64> { imp::free_space(folder) }

/// Starts a program that may outlive this one: no window, the lowest priority, and none of the open streams. The standard library hands
/// down every stream that this process has been given, also those it knows nothing of, and whoever reads what cargo says (`cargo build |
/// tee log`) would wait until the last holder has ended.
pub fn start_apart(program: &Path, args: &[&std::ffi::OsStr], folder: &Path) -> std::io::Result<()> { imp::start_apart(program, args, folder) }

/// Processor time in milliseconds that a process started by this one has used. It may have ended, but on Linux nobody
/// may have waited for it yet.
pub fn processor_time(of: &std::process::Child) -> Option<u64> { imp::processor_time(of) }

/// How many names the file has. `None` when the system does not say.
pub fn names_of(file: &std::fs::File) -> Option<u32> { imp::names_of(file) }

/// When a file was last changed in any way, in nanoseconds since 1970: written, given a name, or given other times or attributes. Nobody
/// sets this one, so it tells also of a file that was moved here with an old time. `None` where the drive does not note it (FAT, some
/// network drives). For a link it is the later one of the link and what it leads to.
pub fn change_time(file: &Path) -> Option<u128> { imp::change_time(file) }

/// The clock that gives files their times, where it is another one than that of programs: nanoseconds since 1970, in larger steps. A file that is
/// written from now on has no earlier time.
pub fn file_clock() -> Option<u128> { imp::file_clock() }

/// Does the file lie on another computer? That one may have another time.
pub fn is_remote(file: &Path) -> bool { imp::is_remote(file) }

/// The same for this process.
pub fn own_processor_time() -> Option<u64> { imp::own_processor_time() }

/// Numbers of the processes whose program has this name, on Windows with its `.exe`.
#[must_use]
pub fn running(name: &str) -> Vec<u32> { imp::running(name) }

/// The command a process was started with. `None` when it is gone or belongs to somebody else.
#[must_use]
pub fn command_line(process: u32) -> Option<String> { imp::command_line(process) }

/// The nearest process above this one whose program has this name, as a word that no other process ever has. Linux only: Windows does not say for
/// certain who has started a process.
#[must_use]
pub fn above(name: &str) -> Option<String> { imp::above(name) }

/// Bytes of memory that are free now.
#[must_use]
pub fn free_memory() -> Option<u64> { imp::free_memory() }

/// From now on a program that this process starts and that Windows cannot start ends with an error code. Without this a window would open.
pub fn no_error_boxes() { imp::no_error_boxes(); }

/// The readable name of something in C++, without its type, as Windows writes it: `std::vector<int,std::allocator<int> >::data`.
#[must_use]
pub fn cpp_name(name: &str) -> Option<String> { imp::cpp_name(name) }

/// From now on the drive serves this program after everybody else. The class of the lowest priority is only about the processor. It is a wish: where the system does not know it nothing changes.
pub fn after_others(child: &std::process::Child) { imp::after_others(child); }

/// Does the computer run on its battery?
#[must_use]
pub fn on_battery() -> bool { imp::on_battery() }

/// Lies on a file and tells when somebody wants to delete or change it. That one waits until this is dropped, so what is still open in the same
/// folder can be closed before it goes on. From the
/// first [`Guard::wait`] on this thread is served before others, for nobody shall wait long.
pub struct Guard(imp::Guard);

impl Guard {
    /// `None`: not possible here, or somebody has the file open. It is made when it is not there; its folder has to be.
    #[must_use]
    pub fn on(file: &Path) -> Option<Self> { imp::Guard::on(file).map(Self) }
    /// Does somebody want the file?
    #[must_use]
    pub fn is_wanted(&self) -> bool { self.0.is_wanted() }
    /// Waits that long at most for the same.
    #[must_use]
    pub fn wait(&self, milliseconds: u32) -> bool { self.0.wait(milliseconds) }
    /// The same for several, 64 at most: is one of them wanted?
    #[must_use]
    pub fn wait_any(all: &[&Self], milliseconds: u32) -> bool { imp::Guard::wait_any(&all.iter().map(|g| &g.0).collect::<Vec<_>>(), milliseconds) }
}

/// Ends the process when this is dropped, or when this process ends in whatever way.
pub struct Tie(#[allow(dead_code)] imp::Job);
pub fn tie(to: &std::process::Child) -> Option<Tie> { imp::tie(to).map(Tie) }

/// Ends a process of low priority at once: on a computer that is full of work it would not even get the time to go.
pub fn end(child: &mut std::process::Child) { imp::hurry(child); let _ = child.kill(); let _ = child.wait(); }

#[cfg(windows)]
mod imp {
    use std::ffi::c_void;
    use std::ffi::OsStr;
    use std::io;
    use std::os::windows::ffi::OsStrExt;
    use std::path::Path;

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetCompressedFileSizeW(name: *const u16, high: *mut u32) -> u32;
        fn GetFileInformationByHandle(file: *mut c_void, to: *mut FileInformation) -> i32;
        fn GetFileInformationByHandleEx(file: *mut c_void, class: i32, to: *mut Times, size: u32) -> i32;
        fn GetDriveTypeW(root: *const u16) -> u32;
        fn GetDiskFreeSpaceExW(folder: *const u16, mine: *mut u64, all: *mut u64, free: *mut u64) -> i32;
        fn CreateProcessW(name: *const u16, line: *mut u16, process: *const c_void, thread: *const c_void, inherit: i32, flags: u32, env: *const c_void, folder: *const u16, start: *const StartupInfo, made: *mut ProcessInformation) -> i32;
        fn CloseHandle(handle: *mut c_void) -> i32;
        fn GetCurrentProcess() -> *mut c_void;
        fn CreateToolhelp32Snapshot(what: u32, process: u32) -> *mut c_void;
        fn Process32FirstW(list: *mut c_void, to: *mut Running) -> i32;
        fn Process32NextW(list: *mut c_void, to: *mut Running) -> i32;
        fn GlobalMemoryStatusEx(to: *mut Memory) -> i32;
        fn GetSystemPowerStatus(to: *mut Power) -> i32;
        fn SetErrorMode(mode: u32) -> u32;
        fn SetPriorityClass(process: *mut c_void, class: u32) -> i32;
        fn CreateJobObjectW(attributes: *const c_void, name: *const u16) -> *mut c_void;
        fn SetInformationJobObject(job: *mut c_void, class: i32, to: *const Limits, size: u32) -> i32;
        fn AssignProcessToJobObject(job: *mut c_void, process: *mut c_void) -> i32;
        fn GetProcessTimes(process: *mut c_void, times: *mut u64, end: *mut u64, kernel: *mut u64, user: *mut u64) -> i32;
    }
    const INVALID_FILE_SIZE: u32 = u32::MAX;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    const IDLE_PRIORITY_CLASS: u32 = 0x40;

    #[repr(C)]
    struct StartupInfo { size: u32, texts: [*mut u16; 3], numbers: [u32; 8], show: u16, more: u16, reserved: *mut u8, streams: [*mut c_void; 3] }
    #[repr(C)]
    struct ProcessInformation { process: *mut c_void, thread: *mut c_void, process_id: u32, thread_id: u32 }

    /// The structure of the system: attributes, three times, volume, size, links, number of the file.
    #[repr(C)]
    #[derive(Default)]
    struct FileInformation { before: [u32; 10], links: u32, number: [u32; 2] }

    /// FILE_BASIC_INFO: created, read, written and changed, in steps of 100 nanoseconds since 1601, then the attributes.
    #[repr(C)]
    #[derive(Default)]
    struct Times { times: [i64; 4], attributes: u32 }

    fn changed(file: &Path, more: u32) -> Option<u128> {
        use std::os::windows::fs::OpenOptionsExt;
        use std::os::windows::io::AsRawHandle;
        const READ_ATTRIBUTES: u32 = 0x80;
        const BASIC_INFO: i32 = 0;
        const FROM_1601_TO_1970: i64 = 116_444_736_000_000_000;
        // Folders can be opened only with this.
        const BACKUP_SEMANTICS: u32 = 0x0200_0000;
        let f = std::fs::File::options().access_mode(READ_ATTRIBUTES).custom_flags(BACKUP_SEMANTICS | more).open(file).ok()?;
        let mut to = Times::default();
        // SAFETY: the handle is open until the end of this function, and `to` has the layout of the system's structure and its size is given.
        let ok = unsafe { GetFileInformationByHandleEx(f.as_raw_handle(), BASIC_INFO, &raw mut to, size_of::<Times>() as u32) };
        // Zero stands for a drive that has no such time.
        (ok != 0 && to.times[3] > FROM_1601_TO_1970).then(|| (to.times[3] - FROM_1601_TO_1970) as u128 * 100)
    }

    pub fn file_clock() -> Option<u128> { None }

    pub fn change_time(file: &Path) -> Option<u128> {
        const THE_LINK_ITSELF: u32 = 0x0020_0000;
        let is_link = std::fs::symlink_metadata(file).is_ok_and(|m| m.is_symlink());
        let own = if is_link { changed(file, THE_LINK_ITSELF) } else { None };
        Some(changed(file, 0)?.max(own.unwrap_or(0)))
    }

    pub fn is_remote(file: &Path) -> bool {
        use std::path::{Component, Prefix};
        const REMOTE: u32 = 4;
        let Ok(whole) = std::path::absolute(file) else { return false };
        let Some(Component::Prefix(p)) = whole.components().next() else { return false };
        match p.kind() {
            Prefix::UNC(..) | Prefix::VerbatimUNC(..) => true,
            Prefix::Disk(d) | Prefix::VerbatimDisk(d) => {
                let root = [u16::from(d), b':'.into(), b'\\'.into(), 0];
                // SAFETY: `root` ends with a zero and lives until the call returns.
                (unsafe { GetDriveTypeW(root.as_ptr()) }) == REMOTE
            }
            _ => false,
        }
    }

    pub fn links(file: &Path) -> Option<u32> {
        use std::os::windows::io::AsRawHandle;
        let f = std::fs::File::open(file).ok()?;
        let mut to = FileInformation::default();
        // SAFETY: the handle is open until the end of this function, and `to` has the size and layout the system writes.
        let ok = unsafe { GetFileInformationByHandle(f.as_raw_handle(), &raw mut to) };
        (ok != 0).then_some(to.links)
    }

    fn wide(text: &OsStr) -> Vec<u16> { text.encode_wide().chain([0]).collect() }

    pub fn free_space(folder: &Path) -> Option<u64> {
        let name = wide(folder.as_os_str());
        let mut mine = 0;
        // SAFETY: `name` ends with a zero and lives until the call returns, `mine` is a valid place for one number, and the two
        // pointers that are null are allowed to be.
        let ok = unsafe { GetDiskFreeSpaceExW(name.as_ptr(), &raw mut mine, std::ptr::null_mut(), std::ptr::null_mut()) };
        (ok != 0).then_some(mine)
    }

    /// One word of a command line, by the rules that programs take it apart with.
    fn quoted(word: &OsStr, out: &mut Vec<u16>) -> io::Result<()> {
        let word: Vec<u16> = word.encode_wide().collect();
        // Neither can be part of a path.
        if word.iter().any(|c| *c == 0 || *c == u16::from(b'"')) { return Err(io::ErrorKind::InvalidInput.into()); }
        out.push(b'"'.into());
        out.extend(&word);
        // Backslashes before the closing mark would hide it.
        out.extend(word.iter().rev().take_while(|c| **c == u16::from(b'\\')));
        out.push(b'"'.into());
        Ok(())
    }

    pub fn start_apart(program: &Path, args: &[&OsStr], folder: &Path) -> io::Result<()> {
        let mut line = Vec::new();
        quoted(program.as_os_str(), &mut line)?;
        for a in args { line.push(b' '.into()); quoted(a, &mut line)?; }
        line.push(0);
        let (name, folder) = (wide(program.as_os_str()), wide(folder.as_os_str()));
        let null = std::ptr::null_mut;
        let start = StartupInfo { size: size_of::<StartupInfo>() as u32, texts: [null(); 3], numbers: [0; 8], show: 0, more: 0, reserved: std::ptr::null_mut(), streams: [std::ptr::null_mut(); 3] };
        let mut made = ProcessInformation { process: std::ptr::null_mut(), thread: std::ptr::null_mut(), process_id: 0, thread_id: 0 };
        // SAFETY: all texts end with a zero and live until the call returns, `line` may be written to, both structures have the
        // layout of the system's header, and the pointers that are null are allowed to be.
        let ok = unsafe { CreateProcessW(name.as_ptr(), line.as_mut_ptr(), std::ptr::null(), std::ptr::null(), 0, CREATE_NO_WINDOW | IDLE_PRIORITY_CLASS, std::ptr::null(), folder.as_ptr(), &raw const start, &raw mut made) };
        if ok == 0 { return Err(io::Error::last_os_error()); }
        // SAFETY: the call has given both handles to this process, and nobody else has them.
        unsafe { CloseHandle(made.thread); CloseHandle(made.process); }
        Ok(())
    }

    /// `OVERLAPPED`
    #[repr(C)]
    struct Overlapped { state: [usize; 2], place: [u32; 2], event: *mut c_void }
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn CreateEventW(security: *const c_void, manual: i32, set: i32, name: *const u16) -> *mut c_void;
        fn DeviceIoControl(file: *mut c_void, what: u32, from: *const c_void, size: u32, to: *mut c_void, room: u32, count: *mut u32, call: *mut Overlapped) -> i32;
        fn WaitForSingleObject(handle: *mut c_void, milliseconds: u32) -> u32;
        fn WaitForMultipleObjects(count: u32, handles: *const *mut c_void, all: i32, milliseconds: u32) -> u32;
        fn CancelIoEx(file: *mut c_void, call: *mut Overlapped) -> i32;
        fn GetCurrentThread() -> *mut c_void;
        fn GetThreadPriority(thread: *mut c_void) -> i32;
        fn SetThreadPriority(thread: *mut c_void, priority: i32) -> i32;
    }

    /// An opportunistic lock of the kind that search and virus programs use: who reads the file does not end it.
    pub struct Guard { file: std::fs::File, call: *mut Overlapped, priority: std::cell::Cell<Option<i32>> }

    impl Guard {
        pub fn on(file: &Path) -> Option<Self> {
            use std::os::windows::fs::OpenOptionsExt;
            use std::os::windows::io::AsRawHandle;
            const OVERLAPPED: u32 = 0x4000_0000;
            const REQUEST_FILTER_OPLOCK: u32 = 0x0009_005C;
            const PENDING: i32 = 997;
            if !file.is_file() { std::fs::write(file, b"").ok()?; }
            let file = std::fs::File::options().read(true).custom_flags(OVERLAPPED).open(file).ok()?;
            // SAFETY: an event without a name, which only this value has.
            let event = unsafe { CreateEventW(std::ptr::null(), 1, 0, std::ptr::null()) };
            if event.is_null() { return None; }
            let call = Box::into_raw(Box::new(Overlapped { state: [0; 2], place: [0; 2], event }));
            // SAFETY: the file is open, and `call` stays where it is until the system has finished with it (`drop`).
            let done = unsafe { DeviceIoControl(file.as_raw_handle(), REQUEST_FILTER_OPLOCK, std::ptr::null(), 0, std::ptr::null_mut(), 0, std::ptr::null_mut(), call) };
            if done != 0 || io::Error::last_os_error().raw_os_error() != Some(PENDING) {
                // SAFETY: the system has refused the call, so it does not know `call` any more.
                unsafe { CloseHandle(event); drop(Box::from_raw(call)); }
                return None;
            }
            Some(Self { file, call, priority: std::cell::Cell::new(None) })
        }

        pub fn is_wanted(&self) -> bool { self.look(0) }

        pub fn wait(&self, milliseconds: u32) -> bool {
            self.hurry();
            self.look(milliseconds)
        }

        pub fn wait_any(all: &[&Self], milliseconds: u32) -> bool {
            const MOST: usize = 64;
            let Some(first) = all.first() else { return false };
            first.hurry();
            let events: Vec<*mut c_void> = all.iter().take(MOST)
                // SAFETY: each `call` lives as long as its value, which the caller has borrowed.
                .map(|g| unsafe { (*g.call).event }).collect();
            let count = events.len() as u32;
            // SAFETY: the list has that many handles, and all of them are open.
            unsafe { WaitForMultipleObjects(count, events.as_ptr(), 0, milliseconds) < count }
        }

        fn hurry(&self) {
            const TIME_CRITICAL: i32 = 15;
            if self.priority.get().is_none() {
                // SAFETY: this names the thread itself, which `drop` runs in too, because the pointer keeps this value there.
                unsafe { self.priority.set(Some(GetThreadPriority(GetCurrentThread()))); SetThreadPriority(GetCurrentThread(), TIME_CRITICAL); }
            }
        }

        fn look(&self, milliseconds: u32) -> bool {
            // SAFETY: `call` and its event live as long as this value.
            unsafe { WaitForSingleObject((*self.call).event, milliseconds) == 0 }
        }
    }

    impl Drop for Guard {
        fn drop(&mut self) {
            use std::os::windows::io::AsRawHandle;
            // SAFETY: the file is still open. The event is set when the system has finished with `call`, and only then it goes. Whoever waits
            // for the file goes on when the handle is closed, right after this.
            unsafe {
                CancelIoEx(self.file.as_raw_handle(), self.call);
                WaitForSingleObject((*self.call).event, u32::MAX);
                CloseHandle((*self.call).event);
                drop(Box::from_raw(self.call));
                if let Some(p) = self.priority.get() { SetThreadPriority(GetCurrentThread(), p); }
            }
        }
    }

    pub fn processor_time(of: &std::process::Child) -> Option<u64> {
        use std::os::windows::io::AsRawHandle;
        times(of.as_raw_handle())
    }

    pub fn names_of(file: &std::fs::File) -> Option<u32> {
        use std::os::windows::io::AsRawHandle;
        let mut all = FileInformation::default();
        // SAFETY: the handle belongs to `file`, which lives until the call returns, and `all` has the layout of the system's structure.
        let ok = unsafe { GetFileInformationByHandle(file.as_raw_handle(), &raw mut all) };
        (ok != 0).then_some(all.links)
    }

    /// `PROCESSENTRY32W`
    #[repr(C)]
    struct Running { size: u32, used: u32, id: u32, heap: usize, module: u32, threads: u32, parent: u32, base: i32, flags: u32, name: [u16; 260] }

    pub fn running(name: &str) -> Vec<u32> {
        let mut found = Vec::new();
        // SAFETY: 2 asks for the processes; the answer is a handle or -1.
        let list = unsafe { CreateToolhelp32Snapshot(2, 0) };
        if list.is_null() || list as isize == -1 { return found; }
        let mut one = Running { size: size_of::<Running>() as u32, used: 0, id: 0, heap: 0, module: 0, threads: 0, parent: 0, base: 0, flags: 0, name: [0; 260] };
        // SAFETY: the handle is a list of processes, and `one` says its own size.
        let mut more = unsafe { Process32FirstW(list, &raw mut one) } != 0;
        while more {
            let end = one.name.iter().position(|c| *c == 0).unwrap_or(one.name.len());
            if String::from_utf16_lossy(&one.name[..end]).eq_ignore_ascii_case(name) { found.push(one.id); }
            // SAFETY: as above.
            more = unsafe { Process32NextW(list, &raw mut one) } != 0;
        }
        // SAFETY: the handle was opened here and is used nowhere else.
        unsafe { CloseHandle(list); }
        found
    }

    #[link(name = "ntdll")]
    unsafe extern "system" { fn NtQueryInformationProcess(process: *mut c_void, what: i32, to: *mut c_void, size: u32, needed: *mut u32) -> i32; }
    #[link(name = "ntdll")]
    unsafe extern "system" { fn NtSetInformationProcess(process: *mut c_void, what: i32, from: *const c_void, size: u32) -> i32; }

    pub fn after_others(child: &std::process::Child) {
        use std::os::windows::io::AsRawHandle;
        const DRIVE_PRIORITY: i32 = 33;
        // The same that Windows gives its own work in the background.
        let very_low = 0u32;
        // SAFETY: the handle belongs to `child` and lives as long as it, and the value is as long as said. Whether it was taken is of no matter.
        unsafe { NtSetInformationProcess(child.as_raw_handle(), DRIVE_PRIORITY, (&raw const very_low).cast(), size_of::<u32>() as u32) };
    }

    #[link(name = "kernel32")]
    unsafe extern "system" { fn OpenProcess(rights: u32, inherit: i32, process: u32) -> *mut c_void; }

    pub fn command_line(process: u32) -> Option<String> {
        const LIMITED: u32 = 0x1000;
        const COMMAND_LINE: i32 = 60;
        // SAFETY: asks for a handle that can only read; the answer is null or a handle.
        let handle = unsafe { OpenProcess(LIMITED, 0, process) };
        if handle.is_null() { return None; }
        // The longest command is 32767 letters. Before the text stand its length in bytes and an address.
        let mut to = vec![0u64; 8200];
        let mut needed = 0;
        // SAFETY: the buffer is as long as said and lies on a border of eight bytes.
        let code = unsafe { NtQueryInformationProcess(handle, COMMAND_LINE, to.as_mut_ptr().cast(), (to.len() * 8) as u32, &raw mut needed) };
        // SAFETY: the handle was opened here and is used nowhere else.
        unsafe { CloseHandle(handle); }
        if code != 0 { return None; }
        let bytes: Vec<u8> = to.iter().flat_map(|w| w.to_le_bytes()).collect();
        let long = usize::from(u16::from_le_bytes([bytes[0], bytes[1]]));
        let at = usize::try_from(to[1]).ok()?.checked_sub(to.as_ptr() as usize)?;
        Some(String::from_utf16_lossy(&bytes.get(at..at + long)?.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect::<Vec<_>>()))
    }

    pub fn above(_: &str) -> Option<String> { None }

    /// `MEMORYSTATUSEX`
    #[repr(C)]
    #[derive(Default)]
    struct Memory { size: u32, load: u32, all: u64, free: u64, rest: [u64; 5] }

    pub fn free_memory() -> Option<u64> {
        let mut m = Memory { size: size_of::<Memory>() as u32, ..Memory::default() };
        // SAFETY: `m` has the layout the call expects and says its own size.
        (unsafe { GlobalMemoryStatusEx(&raw mut m) } != 0).then_some(m.free)
    }

    /// `SYSTEM_POWER_STATUS`
    #[repr(C)]
    #[derive(Default)]
    struct Power { line: u8, battery: u8, percent: u8, saver: u8, seconds: [u32; 2] }

    /// `JOBOBJECT_EXTENDED_LIMIT_INFORMATION`: two times, flags, sizes and numbers, then counters and memory.
    #[repr(C)]
    #[derive(Default)]
    struct Limits { times: [i64; 2], flags: u32, sets: [usize; 2], processes: u32, affinity: usize, classes: [u32; 2], counts: [u64; 6], memory: [usize; 4] }

    pub struct Job(*mut c_void);
    impl Drop for Job {
        fn drop(&mut self) {
            // SAFETY: the handle was given to `tie`, and only this closes it.
            unsafe { CloseHandle(self.0); }
        }
    }

    pub fn tie(to: &std::process::Child) -> Option<Job> {
        use std::os::windows::io::AsRawHandle;
        const EXTENDED_LIMITS: i32 = 9;
        const KILL_ON_JOB_CLOSE: u32 = 0x2000;
        // SAFETY: both may be null: nobody else gets the handle, and the job has no name.
        let job = unsafe { CreateJobObjectW(std::ptr::null(), std::ptr::null()) };
        if job.is_null() { return None; }
        let job = Job(job);
        let limits = Limits { flags: KILL_ON_JOB_CLOSE, ..Limits::default() };
        // SAFETY: `job` is open, `limits` has the layout and size of the system's structure, and the handle of the child lives as long as `to`.
        let ok = unsafe { SetInformationJobObject(job.0, EXTENDED_LIMITS, &raw const limits, size_of::<Limits>() as u32) != 0 && AssignProcessToJobObject(job.0, to.as_raw_handle()) != 0 };
        ok.then_some(job)
    }

    pub fn hurry(child: &std::process::Child) {
        use std::os::windows::io::AsRawHandle;
        const HIGH_PRIORITY_CLASS: u32 = 0x80;
        // SAFETY: takes a number, and the handle of the child lives as long as `child`.
        unsafe { SetPriorityClass(child.as_raw_handle(), HIGH_PRIORITY_CLASS); }
    }

    pub fn no_error_boxes() {
        // SAFETY: takes a number and changes nothing but a setting of this process: no window for a missing file, a crash or an unknown drive.
        unsafe { SetErrorMode(0x8003); }
    }

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn LoadLibraryExW(name: *const u16, file: *mut c_void, how: u32) -> *mut c_void;
        fn GetProcAddress(library: *mut c_void, name: *const u8) -> *mut c_void;
    }
    /// Only one at a time may ask that library.
    static DEBUG_HELP: std::sync::Mutex<()> = std::sync::Mutex::new(());
    pub fn cpp_name(name: &str) -> Option<String> {
        const FROM_SYSTEM: u32 = 0x800;
        const ONLY_THE_NAME: u32 = 0x1000;
        let _one = DEBUG_HELP.lock().ok()?;
        let library: Vec<u16> = "dbghelp.dll\0".encode_utf16().collect();
        let name = std::ffi::CString::new(name).ok()?;
        // SAFETY: both texts end with a zero, and the library stays loaded.
        let ask = unsafe { GetProcAddress(LoadLibraryExW(library.as_ptr(), std::ptr::null_mut(), FROM_SYSTEM), c"UnDecorateSymbolName".as_ptr().cast()) };
        if ask.is_null() { return None; }
        // SAFETY: this is how Microsoft describes that function.
        let ask: unsafe extern "system" fn(*const std::ffi::c_char, *mut u8, u32, u32) -> u32 = unsafe { std::mem::transmute(ask) };
        let mut to = vec![0u8; 16 << 10];
        // SAFETY: the name ends with a zero, and `to` is as long as is said.
        let n = unsafe { ask(name.as_ptr(), to.as_mut_ptr(), 16 << 10, ONLY_THE_NAME) } as usize;
        // One that fills the place may be cut off.
        if n == 0 || n + 2 >= to.len() { return None; }
        String::from_utf8(to[..n].to_vec()).ok()
    }

    pub fn on_battery() -> bool {
        let mut p = Power::default();
        // SAFETY: `p` has the layout the call expects.
        unsafe { GetSystemPowerStatus(&raw mut p) != 0 && p.line == 0 }
    }

    pub fn own_processor_time() -> Option<u64> {
        // SAFETY: gives a constant that stands for this process and has not to be closed.
        times(unsafe { GetCurrentProcess() })
    }

    /// `process` has to be a handle that stays open until this returns.
    fn times(process: *mut c_void) -> Option<u64> {
        let (mut begin, mut end, mut kernel, mut user) = (0, 0, 0, 0);
        // SAFETY: both callers give a handle that is open until the call returns, and the four places are valid. A FILETIME is two
        // halves of a 64-bit number, the lower one first, and a place for a `u64` is aligned well enough for it.
        let ok = unsafe { GetProcessTimes(process, &raw mut begin, &raw mut end, &raw mut kernel, &raw mut user) };
        (ok != 0).then_some((kernel + user) / 10_000)
    }

    pub fn size_on_disk(file: &Path) -> Option<u64> {
        // The whole path may be longer than the 260 letters of old programs.
        let whole = std::path::absolute(file).ok()?;
        let text = whole.as_os_str();
        let start = if text.to_string_lossy().starts_with(r"\\") { "" } else { r"\\?\" };
        let name: Vec<u16> = start.encode_utf16().chain(text.encode_wide()).chain([0]).collect();
        let mut high = 0;
        // SAFETY: `name` ends with a zero and lives until the call returns, `high` is a valid place for one number.
        let low = unsafe { GetCompressedFileSizeW(name.as_ptr(), &raw mut high) };
        // All ones can also be the lower half of a real size; the upper half tells for every file this is used for.
        (low != INVALID_FILE_SIZE || high != 0).then_some(u64::from(high) << 32 | u64::from(low))
    }
}

#[cfg(target_os = "linux")]
#[path = "linux.rs"]
mod imp;

#[cfg(not(any(windows, target_os = "linux")))]
mod imp {
    use std::path::Path;
    pub struct Guard;
    impl Guard {
        pub fn on(_: &Path) -> Option<Self> { None }
        pub fn is_wanted(&self) -> bool { false }
        pub fn wait(&self, _: u32) -> bool { false }
        pub fn wait_any(_: &[&Self], _: u32) -> bool { false }
    }
    #[cfg(unix)]
    pub fn links(file: &Path) -> Option<u32> { use std::os::unix::fs::MetadataExt; std::fs::metadata(file).ok().and_then(|m| u32::try_from(m.nlink()).ok()) }
    #[cfg(not(unix))]
    pub fn links(_: &Path) -> Option<u32> { None }
    #[cfg(unix)]
    pub fn size_on_disk(file: &Path) -> Option<u64> { use std::os::unix::fs::MetadataExt; std::fs::metadata(file).ok().map(|m| m.blocks() * 512) }
    #[cfg(not(unix))]
    pub fn size_on_disk(file: &Path) -> Option<u64> { std::fs::metadata(file).ok().map(|m| m.len()) }
    pub fn free_space(_: &Path) -> Option<u64> { None }
    #[cfg(unix)]
    pub fn change_time(file: &Path) -> Option<u128> {
        use std::os::unix::fs::MetadataExt;
        let of = |m: std::fs::Metadata| Some(u128::try_from(m.ctime()).ok()? * 1_000_000_000 + u128::try_from(m.ctime_nsec()).ok()?);
        Some(std::fs::metadata(file).ok().and_then(of)?.max(std::fs::symlink_metadata(file).ok().and_then(of)?))
    }
    #[cfg(not(unix))]
    pub fn change_time(_: &Path) -> Option<u128> { None }
    pub fn file_clock() -> Option<u128> { None }
    pub fn is_remote(_: &Path) -> bool { false }
    pub fn processor_time(_: &std::process::Child) -> Option<u64> { None }
    pub fn own_processor_time() -> Option<u64> { None }
    pub struct Job;
    pub fn tie(_: &std::process::Child) -> Option<Job> { None }
    pub fn hurry(_: &std::process::Child) {}
    pub fn after_others(_: &std::process::Child) {}
    pub fn running(_: &str) -> Vec<u32> { Vec::new() }
    pub fn command_line(_: u32) -> Option<String> { None }
    pub fn above(_: &str) -> Option<String> { None }
    pub fn free_memory() -> Option<u64> { None }
    pub fn no_error_boxes() {}
    pub fn cpp_name(_: &str) -> Option<String> { None }
    pub fn on_battery() -> bool { false }
    pub fn names_of(_: &std::fs::File) -> Option<u32> { None }
    /// Streams are handed down by name only here.
    pub fn start_apart(program: &Path, args: &[&std::ffi::OsStr], folder: &Path) -> std::io::Result<()> {
        use std::process::Stdio;
        std::process::Command::new(program).args(args).current_dir(folder).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().map(|_| ())
    }
}

#[cfg(all(test, windows))]
mod tests {
    use std::time::{Duration, Instant};

    /// Who deletes the file waits until the guard is gone, and then it works. Who reads it does not wait, and nobody is told.
    #[test]
    fn who_deletes_waits_for_the_guard() {
        let file = std::env::temp_dir().join(format!("guard-{}", std::process::id()));
        for _ in 0..3 {
            let guard = super::Guard::on(&file).expect("a guard");
            assert!(std::fs::read(&file).is_ok() && std::fs::metadata(&file).is_ok() && !guard.wait(50), "a reader is no reason");
            let (begun, name) = (Instant::now(), file.clone());
            let other = std::thread::spawn(move || (std::fs::remove_file(name), Instant::now()));
            assert!(guard.wait(10_000), "nobody said a word");
            assert!(begun.elapsed() < Duration::from_secs(5));
            std::thread::sleep(Duration::from_millis(300));
            assert!(!other.is_finished(), "it did not wait");
            let dropped = Instant::now();
            drop(guard);
            let (gone, at) = other.join().expect("the other one");
            assert!(gone.is_ok() && at >= dropped && !file.exists(), "{gone:?}");
        }
        // Nobody came.
        drop(super::Guard::on(&file));
        assert!(std::fs::remove_file(&file).is_ok());
    }

    #[test]
    fn the_command_of_another_process() {
        let mut child = std::process::Command::new("ping").args(["-n", "3", "127.0.0.1", "-w", "77"]).stdout(std::process::Stdio::null()).spawn().expect("ping");
        let line = super::command_line(child.id());
        let _ = child.kill();
        let _ = child.wait();
        assert!(line.as_deref().is_some_and(|l| l.ends_with("-n 3 127.0.0.1 -w 77")), "{line:?}");
        assert_eq!(super::command_line(0), None);
    }
}
