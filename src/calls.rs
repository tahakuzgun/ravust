//! Can a macro for Linux open a file? What it asks the system for doesn't tell: Rust's library reads the macro's own file for every backtrace, so
//! each macro asks for `open64`. This looks who gets there. When nobody but the backtrace does, the macro can only compute.
//!
//! All code is read, instruction by instruction, and every function that leads to one of the system's functions that aren't known to be harmless
//! is marked, then every function that leads to a marked one. The backtrace is where that ends. A mark on anything outside of Rust's own library
//! means that the macro can read, and so does everything that isn't as expected here.

use iced_x86::{Code, Decoder, DecoderOptions, FlowControl, Instruction, Mnemonic, OpKind, Register};
use object::elf;
use object::read::elf::{ElfFile64, FileHeader, SectionHeader};
use object::{LittleEndian, Object, ObjectSection, ObjectSymbol, ObjectSymbolTable, RelocationFlags, RelocationTarget, SymbolKind};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

/// Memory, threads, variables, time and messages. Names nobody has seen aren't here, so with another C library the macro counts as one that reads.
const HARMLESS: &str = "_ITM_deregisterTMCloneTable _ITM_registerTMCloneTable __cxa_finalize __cxa_thread_atexit_impl __errno_location __gmon_start__ __tls_get_addr \
    __xpg_strerror_r __stack_chk_fail abort bcmp memcmp memchr memrchr memcpy memmove memset strlen calloc malloc realloc free posix_memalign munmap mprotect close write writev \
    dl_iterate_phdr getcwd getenv getpid gettid getrandom clock_gettime nanosleep sched_yield pthread_self pthread_key_create pthread_key_delete pthread_setspecific pthread_getspecific \
    _Unwind_Backtrace _Unwind_DeleteException _Unwind_GetDataRelBase _Unwind_GetIP _Unwind_GetIPInfo _Unwind_GetLanguageSpecificData _Unwind_GetRegionStart _Unwind_GetTextRelBase \
    _Unwind_RaiseException _Unwind_Resume _Unwind_SetGR _Unwind_SetIP _Unwind_GetCFA _Unwind_FindEnclosingFunction";
/// The one door to all of the system. Rust's library waits for locks through it and asks for random numbers.
const DOOR: &str = "syscall";
/// gettid, futex and getrandom.
const THROUGH: [u64; 3] = [186, 202, 318];

/// The crates in the name of a function, each with what follows: `_RNvNtNtCs1a2b_3std3sys...` gives `std` and `3sys...`. The first one is where it is
/// written, the others are of what it was made for.
fn crates(name: &str) -> Vec<(&str, &str)> {
    let (mut all, mut rest) = (Vec::new(), name.strip_prefix("_R").unwrap_or_default());
    // `Cs`, a number in letters and digits, `_`, the length of the name, the name.
    while let Some(c) = rest.find("Cs") {
        rest = &rest[c + 2..];
        let Some((number, after)) = rest.split_once('_') else { break };
        let digits = after.bytes().take_while(u8::is_ascii_digit).count();
        let Some(n) = after[..digits].parse::<usize>().ok().filter(|n| *n > 0 && number.bytes().all(|b| b.is_ascii_alphanumeric())) else { continue };
        if let (Some(of), Some(then)) = (after.get(digits..digits + n), after.get(digits + n..)) { all.push((of, then)); rest = then; }
    }
    all
}
const OF_RUST: [&str; 3] = ["std", "core", "alloc"];
fn is_of_rust(name: &str) -> bool { crates(name).first().is_some_and(|(c, _)| OF_RUST.contains(c)) }
/// The backtrace reads the macro's own file, and the random numbers can come from a file of the system. When such a function was made for something of
/// another crate, that one's code can lie in it: `std` runs each thread in a function for backtraces.
fn is_harmless_part(name: &str) -> bool {
    const RANDOM: &str = "3sys6random5linux9getrandom";
    let all = crates(name);
    all.iter().all(|(c, _)| OF_RUST.contains(c)) && all.first().is_some_and(|(c, rest)| *c == "std" && (["12backtrace_rs", "3sys9backtrace", "9backtrace", "3sys6random"].iter().any(|p| rest.starts_with(p)) || rest.contains(RANDOM)))
}

/// Somebody who can be led to: a function by its address, or one of the system by its name.
#[derive(Clone, PartialEq, Eq, Hash)]
enum Who { Code(u64), System(String) }

struct Library<'a> {
    /// Code, by address: where it ends, its bytes, and whether it only leads on to the system.
    code: BTreeMap<u64, (u64, &'a [u8], bool)>,
    functions: BTreeMap<u64, Vec<&'a str>>,
    /// Places that hold the address of a function of the system, or of something in here.
    system: HashMap<u64, String>,
    inside: HashMap<u64, u64>,
    /// The table through which code finds addresses: from, to.
    tables: Vec<(u64, u64)>,
}

impl<'a> Library<'a> {
    fn of(data: &'a [u8]) -> Option<Self> {
        let file = ElfFile64::<LittleEndian>::parse(data).ok()?;
        if file.elf_header().e_machine(LittleEndian) != elf::EM_X86_64 { return None; }
        let mut l = Self { code: BTreeMap::new(), functions: BTreeMap::new(), system: HashMap::new(), inside: HashMap::new(), tables: Vec::new() };
        for s in file.sections() {
            let (name, from) = (s.name().ok()?, s.address());
            let head = s.elf_section_header();
            // Addresses in a form that isn't read here.
            if head.sh_type(LittleEndian) == elf::SHT_RELR { return None; }
            if [".got", ".got.plt"].contains(&name) { l.tables.push((from, from + s.size())); }
            if head.sh_flags(LittleEndian) & u64::from(elf::SHF_EXECINSTR) != 0 { l.code.insert(from, (from + s.size(), s.data().ok()?, name.starts_with(".plt"))); }
        }
        for s in file.symbols().filter(|s| s.kind() == SymbolKind::Text && s.section_index().is_some()) { l.functions.entry(s.address()).or_default().push(s.name().ok()?); }
        for (at, r) in file.dynamic_relocations()? {
            let RelocationFlags::Elf { r_type } = r.flags() else { return None };
            match r_type {
                elf::R_X86_64_GLOB_DAT | elf::R_X86_64_JUMP_SLOT | elf::R_X86_64_64 => {
                    let RelocationTarget::Symbol(i) = r.target() else { return None };
                    let s = file.dynamic_symbol_table()?.symbol_by_index(i).ok()?;
                    if s.is_undefined() { l.system.insert(at, s.name().ok()?.to_owned()); } else { l.inside.insert(at, s.address().wrapping_add_signed(r.addend())); }
                }
                elf::R_X86_64_RELATIVE => { l.inside.insert(at, u64::try_from(r.addend()).ok()?); }
                // Variables of a thread.
                elf::R_X86_64_DTPMOD64 | elf::R_X86_64_DTPOFF64 | elf::R_X86_64_TPOFF64 => {}
                _ => return None,
            }
        }
        // Without names nobody knows whose code it is.
        (!l.functions.is_empty() && !l.code.is_empty()).then_some(l)
    }

    fn section(&self, at: u64) -> Option<(u64, bool)> { self.code.range(..=at).next_back().filter(|(_, (end, _, _))| at < *end).map(|(from, (_, _, leads))| (*from, *leads)) }
    /// The function around an address. What lies in front of the first one of its section has none, and stands for itself.
    fn function(&self, at: u64) -> Option<u64> {
        let (from, _) = self.section(at)?;
        Some(self.functions.range(from..=at).next_back().map_or(from, |(f, _)| *f))
    }
    fn names(&self, function: u64) -> &[&'a str] { self.functions.get(&function).map_or(&[], |n| n) }
    fn is_in_table(&self, at: u64) -> bool { self.tables.iter().any(|(a, b)| (*a..*b).contains(&at)) }

    /// Does this function go through [`DOOR`] only with the numbers that are known? The address of the door can lie in a register for a while, and so
    /// can the number. So this follows both along all ways through the function.
    fn asks_for_known(&self, function: u64, doors: &HashMap<u64, String>) -> bool {
        let Some((from, _)) = self.section(function) else { return false };
        let Some((end, bytes, _)) = self.code.get(&from) else { return false };
        let end = self.functions.range(function + 1..*end).next().map_or(*end, |(a, _)| *a);
        let code: Vec<Instruction> = Decoder::with_ip(64, &bytes[(function - from) as usize..(end - from) as usize], function, DecoderOptions::NONE).into_iter().collect();
        let is_door = |x: &Instruction| { let [memory, near] = named(x); memory.and_then(|at| self.system.get(&at)).or_else(|| doors.get(&(near? & !15))).is_some_and(|n| n == DOOR) };
        let place: HashMap<u64, usize> = code.iter().enumerate().map(|(i, x)| (x.ip(), i)).collect();
        // Registers that may hold the address, one bit for each, and the number, when it is one on all ways.
        type Known = (u16, Option<u64>);
        let next = |i: usize| -> Vec<usize> {
            let x = &code[i];
            let to = named(x)[1].filter(|_| x.mnemonic() != Mnemonic::Call).and_then(|t| place.get(&t).copied());
            let goes_on = !matches!(x.flow_control(), FlowControl::UnconditionalBranch | FlowControl::IndirectBranch | FlowControl::Return | FlowControl::Exception | FlowControl::Interrupt);
            to.into_iter().chain((goes_on && i + 1 < code.len()).then_some(i + 1)).collect()
        };
        let mut led: HashSet<usize> = HashSet::from([0]);
        for i in 0..code.len() { led.extend(next(i)); }
        // The cases of a `match` are found through a table. Rust's own library is compiled code that everybody has. Of other code nobody knows it.
        let has_table = code.iter().any(|x| x.flow_control() == FlowControl::IndirectBranch && !x.is_ip_rel_memory_operand());
        if has_table && !self.names(function).iter().all(|n| is_of_rust(n)) { return false; }
        let all = code.iter().filter(|x| is_door(x) && x.mnemonic() == Mnemonic::Mov && x.op0_kind() == OpKind::Register).fold(0, |b, x| b | bit(x.op0_register()));
        let handed = [Register::RAX, Register::RCX, Register::RDX, Register::RSI, Register::RDI, Register::R8, Register::R9, Register::R10, Register::R11].iter().fold(0, |b, r| b | bit(*r));
        let mut before: Vec<Option<Known>> = vec![None; code.len()];
        let mut open: Vec<usize> = Vec::new();
        // Nobody is seen to lead to these: a case, or what is done when a panic comes by.
        for (i, b) in before.iter_mut().enumerate() { if i == 0 || !led.contains(&i) { *b = Some((if i == 0 { 0 } else { all }, None)); open.push(i); } }
        while let Some(i) = open.pop() {
            let (x, Some((mut held, mut number))) = (&code[i], before[i]) else { continue };
            let is_known = number.is_some_and(|n| THROUGH.contains(&n));
            let leaves = matches!(x.mnemonic(), Mnemonic::Call | Mnemonic::Jmp);
            // The first operand is only written to by these.
            let writes = x.op_count() > 0 && x.op0_kind() == OpKind::Register && (matches!(x.mnemonic(), Mnemonic::Mov | Mnemonic::Lea | Mnemonic::Pop | Mnemonic::Movzx | Mnemonic::Movsxd) || x.mnemonic() == Mnemonic::Xor && x.op0_register() == x.op1_register());
            let is_zero = x.mnemonic() == Mnemonic::Xor && writes;
            let reads = |r: Register| held & bit(r) != 0;
            let uses = reads(x.memory_base()) || reads(x.memory_index()) || !is_zero && (0..x.op_count()).any(|k| !(k == 0 && writes) && x.op_kind(k) == OpKind::Register && reads(x.op_register(k)));
            let is_load = is_door(x) && x.mnemonic() == Mnemonic::Mov && writes;
            if (uses || is_door(x) && !is_load) && !(leaves && is_known) { return false; }
            // In one of these it is handed to whoever is called, or back. After a call they hold something else.
            if x.mnemonic() == Mnemonic::Call || next(i).is_empty() {
                if held & handed != 0 && !(uses && is_known) { return false; }
                held &= !handed;
            }
            if writes { held &= !bit(x.op0_register()); }
            if is_load { held |= bit(x.op0_register()); }
            let of_number = bit(Register::RDI);
            if x.code() == Code::Mov_r32_imm32 && x.op0_register() == Register::EDI { number = Some(u64::from(x.immediate32())); }
            else if x.mnemonic() == Mnemonic::Call || (0..x.op_count()).any(|k| match x.op_kind(k) { OpKind::Register => bit(x.op_register(k)) == of_number, OpKind::MemoryESDI | OpKind::MemoryESEDI | OpKind::MemoryESRDI => true, _ => false }) { number = None; }
            for n in next(i) {
                let new = match before[n] { None => (held, number), Some((h, k)) => (h | held, if k == number { k } else { None }) };
                if before[n] != Some(new) { before[n] = Some(new); open.push(n); }
            }
        }
        true
    }

    /// Calls `each` with all instructions of a section. `false`: there is something that is none.
    fn read(&self, from: u64, mut each: impl FnMut(&Instruction) -> bool) -> bool {
        let Some((_, bytes, _)) = self.code.get(&from) else { return false };
        let mut starts: Vec<u64> = self.functions.range(from..from + bytes.len() as u64).map(|(a, _)| *a).collect();
        if starts.first() != Some(&from) { starts.insert(0, from); }
        let end = from + bytes.len() as u64;
        for (i, a) in starts.iter().enumerate() {
            let b = starts.get(i + 1).copied().unwrap_or(end);
            let mut d = Decoder::with_ip(64, &bytes[(a - from) as usize..(b - from) as usize], *a, DecoderOptions::NONE);
            let mut x = Instruction::default();
            while d.can_decode() {
                d.decode_out(&mut x);
                if x.is_invalid() {
                    // Zeros between two functions can end in the middle of one.
                    if bytes[(x.ip() - from) as usize..(b - from) as usize].iter().all(|b| *b == 0) { break; }
                    return false;
                }
                if !each(&x) { return false; }
            }
        }
        true
    }
}

/// One bit for each register, whatever part of it is meant.
fn bit(r: Register) -> u16 {
    use Register::*;
    const ALL: [[Register; 4]; 16] = [[RAX, EAX, AX, AL], [RCX, ECX, CX, CL], [RDX, EDX, DX, DL], [RBX, EBX, BX, BL], [RSP, ESP, SP, SPL], [RBP, EBP, BP, BPL], [RSI, ESI, SI, SIL], [RDI, EDI, DI, DIL],
        [R8, R8D, R8W, R8L], [R9, R9D, R9W, R9L], [R10, R10D, R10W, R10L], [R11, R11D, R11W, R11L], [R12, R12D, R12W, R12L], [R13, R13D, R13W, R13L], [R14, R14D, R14W, R14L], [R15, R15D, R15W, R15L]];
    ALL.iter().position(|names| names.contains(&r)).map_or(0, |i| 1 << i)
}

/// An address in here that an instruction names.
fn named(x: &Instruction) -> [Option<u64>; 2] {
    let near = |i: u32| matches!(x.op_kind(i), OpKind::NearBranch16 | OpKind::NearBranch32 | OpKind::NearBranch64);
    [x.is_ip_rel_memory_operand().then(|| x.ip_rel_memory_address()), (x.op_count() > 0 && near(0)).then(|| x.near_branch_target())]
}

/// Is nobody in this library able to open a file, but the backtrace? `false` too when it can't be told.
pub fn opens_nothing(data: &[u8]) -> bool { look(data).is_ok() }

/// The same with the reason why not.
fn look(data: &[u8]) -> Result<(), String> { judge(&Library::of(data).ok_or("not in a form that is known")?) }

fn judge(l: &Library<'_>) -> Result<(), String> {
    let is_harmless = |n: &str| HARMLESS.split_whitespace().any(|h| h == n);
    // Doors to the system in here, each a jump to what stands in the table.
    let mut doors: HashMap<u64, String> = HashMap::new();
    for (from, _) in l.code.iter().filter(|(_, (_, _, leads))| *leads) {
        let ok = l.read(*from, |x| { if let [Some(at), _] = named(x) && let Some(n) = l.system.get(&at) { doors.insert(x.ip() & !15, n.clone()); } true });
        if !ok { return Err("code that isn't known leads to the system".into()); }
    }
    let mut callers: HashMap<Who, BTreeSet<u64>> = HashMap::new();
    for (from, _) in l.code.iter().filter(|(_, (_, _, leads))| !*leads) {
        let mut wrong = String::new();
        let mut through = BTreeSet::new();
        let ok = l.read(*from, |x| {
            // Straight into the system, past the C library.
            if matches!(x.mnemonic(), Mnemonic::Syscall | Mnemonic::Sysenter | Mnemonic::Int) { wrong = format!("{x:?} in {:?}", l.names(x.ip())); return false; }
            let Some(me) = l.function(x.ip()) else { wrong = format!("no function at {:x}", x.ip()); return false };
            for at in named(x).into_iter().flatten() {
                let who = if let Some((_, leads)) = l.section(at) {
                    if leads { match doors.get(&(at & !15)) { Some(n) => Who::System(n.clone()), None => { wrong = format!("no door at {at:x}"); return false } } }
                    else { match l.function(at) { Some(f) => Who::Code(f), None => { wrong = format!("no function at {at:x}"); return false } } }
                } else if let Some(n) = l.system.get(&at) { Who::System(n.clone()) }
                else if let Some(f) = l.inside.get(&at).filter(|_| l.is_in_table(at)).and_then(|t| l.function(*t)) { Who::Code(f) }
                else { continue };
                if who == Who::Code(me) { continue; }
                if who == Who::System(DOOR.into()) { through.insert(me); } else { callers.entry(who).or_default().insert(me); }
            }
            true
        });
        if !ok { return Err(if wrong.is_empty() { "something in the code is no instruction".into() } else { wrong }); }
        for f in through { if !l.asks_for_known(f, &doors) { callers.entry(Who::System(DOOR.into())).or_default().insert(f); } }
    }
    // Somebody finds these through data, and nobody sees who.
    let hidden: HashSet<u64> = l.inside.iter().filter(|(at, _)| !l.is_in_table(**at)).filter_map(|(_, to)| l.function(*to)).collect();
    if let Some((_, n)) = l.system.iter().find(|(at, n)| !l.is_in_table(**at) && !is_harmless(n)) { return Err(format!("{n} stands in the data")); }
    let mut open: Vec<Who> = l.system.values().filter(|n| !is_harmless(n)).collect::<BTreeSet<_>>().into_iter().map(|n| Who::System(n.clone())).collect();
    let mut marked: HashMap<u64, Who> = HashMap::new();
    // From one who is marked down to the system, for whoever looks for the reason.
    let way = |mut w: Who, marked: &HashMap<u64, Who>| { let mut s = String::new(); loop { match w { Who::System(n) => return s + " leads to " + &n, Who::Code(f) => { s += &format!(" leads to {:?}", l.names(f)); match marked.get(&f) { Some(n) => w = n.clone(), None => return s } } } } };
    while let Some(w) = open.pop() {
        let Some(from) = callers.get(&w) else {
            // The linker leaves out what nobody uses. So somebody does, in a way that isn't seen here.
            if let Who::Code(f) = w { return Err(format!("nobody seems to call {:?}", l.names(f))); }
            continue;
        };
        for f in from {
            let names = l.names(*f);
            if marked.contains_key(f) || !names.is_empty() && names.iter().all(|n| is_harmless_part(n)) { continue; }
            if hidden.contains(f) { return Err(format!("{names:?} stands in the data and{}", way(w, &marked))); }
            if names.is_empty() || !names.iter().all(|n| is_of_rust(n)) { return Err(format!("{names:?}{}", way(w, &marked))); }
            marked.insert(*f, w.clone());
            open.push(Who::Code(*f));
        }
    }
    Ok(())
}

#[cfg(all(test, target_os = "linux", target_arch = "x86_64"))]
mod tests {
    #![allow(clippy::unwrap_used)]
    use std::path::Path;
    use std::process::Command;

    /// The macro `m!`, compiled in this way. `body` makes a number `n`.
    fn compiled(dir: &Path, name: &str, body: &str, options: &[&str]) -> Vec<u8> {
        let text = format!("extern crate proc_macro; use proc_macro::TokenStream;\n#[proc_macro] pub fn m(t: TokenStream) -> TokenStream {{ let t = t.to_string(); {body} n.to_string().parse().unwrap() }}\n");
        std::fs::write(dir.join(format!("{name}.rs")), text).unwrap();
        let o = Command::new("rustc").args(["--edition=2024", "--crate-type=proc-macro", "-Awarnings", &format!("{name}.rs")]).args(options).current_dir(dir).output().unwrap();
        assert!(o.status.success(), "{name}: {}", String::from_utf8_lossy(&o.stderr));
        std::fs::read(dir.join(format!("lib{name}.so"))).unwrap()
    }

    const COMPUTES: [(&str, &str); 5] = [
        ("length", "let n = t.len();"),
        ("map", "let mut m = std::collections::HashMap::new(); for c in t.chars() { *m.entry(c).or_insert(0usize) += 1; } let n = m.len();"),
        ("lock", "static L: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new()); L.lock().unwrap().push(t); let n = L.lock().unwrap().len();"),
        ("panics", "if t.is_empty() { panic!(\"nothing\"); } eprintln!(\"{t}\"); let n = std::panic::catch_unwind(|| 1).unwrap_or(0);"),
        ("variable", "let n = std::env::var(&t).map_or(0, |v| v.len());"),
    ];
    const READS: [(&str, &str); 16] = [
        ("text", "let n = std::fs::read_to_string(&t).unwrap().len();"),
        ("is_there", "let n = usize::from(std::path::Path::new(&t).exists());"),
        ("size", "let n = std::fs::metadata(&t).map_or(0, |m| m.len());"),
        ("list", "let n = std::fs::read_dir(&t).unwrap().count();"),
        ("open", "use std::io::Read; let mut b = [0]; let n = std::fs::File::open(&t).unwrap().read(&mut b).unwrap();"),
        ("link", "let n = std::fs::read_link(&t).unwrap().as_os_str().len();"),
        ("whole", "let n = std::fs::canonicalize(&t).unwrap().as_os_str().len();"),
        ("runs", "let n = std::process::Command::new(&t).output().unwrap().stdout.len();"),
        ("network", "let n = usize::from(std::net::TcpStream::connect(&*t).is_ok());"),
        // The code lies in a function for backtraces.
        ("thread", "let n = std::thread::spawn(move || std::fs::read(&t).unwrap().len()).join().unwrap();"),
        // Past Rust's library.
        ("of_c", "unsafe extern \"C\" { fn fopen(f: *const u8, how: *const u8) -> usize; } let n = unsafe { fopen(t.as_ptr(), t.as_ptr()) };"),
        ("door", "unsafe extern \"C\" { fn syscall(n: i64, ...) -> i64; } let n = unsafe { syscall(2, t.as_ptr(), 0) };"),
        ("door_by_number", "unsafe extern \"C\" { fn syscall(n: i64, ...) -> i64; } let n = unsafe { syscall(if t.len() > 3 { 202 } else { 2 }, t.as_ptr(), 0) };"),
        ("door_handed_on", "unsafe extern \"C\" { fn syscall(n: i64, ...) -> i64; } let f = std::hint::black_box(syscall as unsafe extern \"C\" fn(i64, ...) -> i64); let n = unsafe { f(2, t.as_ptr(), 0) };"),
        ("no_library", "let mut n = 2i64; unsafe { std::arch::asm!(\"syscall\", inout(\"rax\") n, in(\"rdi\") t.as_ptr(), in(\"rsi\") 0, in(\"rdx\") 0, out(\"rcx\") _, out(\"r11\") _) }"),
        // Found through a table.
        ("table", "static ALL: [fn(&str) -> usize; 2] = [|t| t.len(), |t| std::fs::read(t).map_or(0, |b| b.len())]; let n = ALL[std::hint::black_box(t.len() % 2)](&t);"),
    ];

    /// Each macro in three forms: as cargo makes it, optimised, and a little optimised in one piece.
    fn all(kind: &str, macros: &[(&str, &str)], is: impl Fn(&str, &[&str], Result<(), String>) + Sync) {
        let dir = std::env::temp_dir().join(format!("calls-{kind}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        for options in [&["-Cdebuginfo=0"][..], &["-Copt-level=3"], &["-Copt-level=1", "-Ccodegen-units=1", "-Cdebuginfo=2"]] {
            crate::state::for_each(macros, |(name, body)| is(name, options, super::look(&compiled(&dir, name, body, options))));
        }
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn macros_that_only_compute() { all("computes", &COMPUTES, |name, options, is| assert_eq!(is, Ok(()), "{name} {options:?}")); }
    #[test]
    fn macros_that_can_read() { all("reads", &READS, |name, options, is| assert!(is.is_err(), "{name} {options:?}")); }

    /// Without the names of its functions, and cut off, a macro counts as one that reads.
    #[test]
    fn what_is_not_known_can_read() {
        let dir = std::env::temp_dir().join(format!("calls-strange-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let good = compiled(&dir, "good", COMPUTES[0].1, &[]);
        assert_eq!(super::look(&good), Ok(()));
        assert!(!super::opens_nothing(&compiled(&dir, "bare", COMPUTES[0].1, &["-Cstrip=symbols"])));
        assert!(!super::opens_nothing(&good[..good.len() / 2]) && !super::opens_nothing(b"") && !super::opens_nothing(b"\x7fELF"));
        let mut other = good;
        other[18] = 183;
        assert!(!super::opens_nothing(&other), "another processor");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn crates_in_a_name() {
        assert_eq!(super::crates("_RNvNtNtCs1a2b_3std3sys2fs"), [("std", "3sys2fs")]);
        assert!(super::is_harmless_part("_RNvNtNtCs1a2b_3std3sys9backtrace4lock") && !super::is_harmless_part("_RINvNtNtCs1a2b_3std3sys9backtrace28___rust_begin_short_backtraceNCNvCs3c_4mine1m0E"));
        assert!(!super::is_harmless_part("_RNvNtNtCs1a2b_4mine3sys9backtrace4lock") && !super::is_harmless_part("_ZN3std3sys9backtrace4lock17h0E") && !super::is_harmless_part("open"));
        assert!(!super::is_of_rust("_RNvCs1a2b_4mine1mCs3c_3std") && !super::is_of_rust("read_it"));
    }

    /// `RAVUST_MACROS`: files with macros, each on its own line. Says for each what this finds, and how long it takes.
    #[test]
    #[ignore = "only for a look at macros by hand"]
    fn what_macros_can() {
        for f in std::env::var("RAVUST_MACROS").unwrap().lines() {
            let data = std::fs::read(f).unwrap();
            let t = std::time::Instant::now();
            let is = super::look(&data);
            println!("{} {:?} {} KB {f}: {is:?}", if is.is_ok() { "computes" } else { "can read" }, t.elapsed(), data.len() >> 10);
        }
    }
}
