"""Run one command inside a Windows job object at low priority; report wall and CPU seconds of the whole tree, and how much of
the machine others used meanwhile. While the file named by
BENCH_PAUSE_FILE does not say "free" the whole tree is suspended. Such a run is marked as held, and its times mean nothing."""
import ctypes, ctypes.wintypes as w, subprocess, time, os
k = ctypes.WinDLL('kernel32', use_last_error=True)
k.CreateJobObjectW.restype = w.HANDLE; k.OpenProcess.restype = w.HANDLE
CORES = os.cpu_count()
class ACC(ctypes.Structure):
    _fields_ = [('user', ctypes.c_int64), ('kernel', ctypes.c_int64), ('pu', ctypes.c_int64), ('pk', ctypes.c_int64),
                ('faults', w.DWORD), ('total', w.DWORD), ('active', w.DWORD), ('term', w.DWORD)]
def paused():
    """BENCH_PAUSE_FILE says "free" and was written in the last 40 seconds, or nothing here may run."""
    f = os.environ.get('BENCH_PAUSE_FILE')
    if not f: return False
    try: return 'free' not in open(f).read() or time.time() - os.path.getmtime(f) > 40
    except OSError: return True
def note(what, cmd=''):
    """Start, freeze and end of every trial with the time of day, for whoever wants to know what else ran on this computer."""
    f = os.environ.get('BENCH_TRIAL_LOG')
    if f: open(f, 'a', encoding='utf8').write(f"{time.strftime('%Y-%m-%d %H:%M:%S')}\t{os.environ.get('COMPUTERNAME', '')}\t{os.getpid()}\t{what}\t{cmd if isinstance(cmd, str) else ' '.join(map(str, cmd))}\n")
def times():
    i, kk, u = (ctypes.c_uint64() for _ in range(3)); k.GetSystemTimes(ctypes.byref(i), ctypes.byref(kk), ctypes.byref(u)); return (kk.value + u.value - i.value) / 1e7
class LIST(ctypes.Structure): _fields_ = [('assigned', w.DWORD), ('listed', w.DWORD), ('pids', ctypes.c_size_t * 512)]
def still(job, stop, stopped={}):
    """Stops every process of the job, or lets them go on: a build at low priority still spoils a timing somebody else takes."""
    l = LIST(); k.QueryInformationJobObject(w.HANDLE(job), 3, ctypes.byref(l), ctypes.sizeof(l), None); nt = ctypes.WinDLL('ntdll')
    for pid in l.pids[:l.listed] if stop else list(stopped):
        if stop == (pid in stopped): continue
        h = k.OpenProcess(0x0800, False, pid)
        if stop and h: nt.NtSuspendProcess(w.HANDLE(h)); stopped[pid] = 1
        elif not stop: stopped.pop(pid); h and nt.NtResumeProcess(w.HANDLE(h))
        if h: k.CloseHandle(w.HANDLE(h))
def run(cmd, cwd, env, log=None, priority=0x40):  # 0x40 idle, 0x4000 below normal
    """(exit code, wall, cpu, processes, share of the machine used by others, was the pause file up)"""
    if os.environ.get('BENCH_PRIORITY') == 'normal': priority = 0x4000
    while paused(): time.sleep(3)
    # When this script is ended, everything it started ends too, also what is suspended.
    job = k.CreateJobObjectW(None, None); limit = (ctypes.c_byte * 144)(); limit[17] = 0x20; k.SetInformationJobObject(w.HANDLE(job), 9, limit, 144); out = open(log, 'wb') if log else subprocess.DEVNULL
    s = times(); t = time.perf_counter()
    p = subprocess.Popen(cmd, cwd=cwd, env=env, stdout=out, stderr=subprocess.STDOUT, stdin=subprocess.DEVNULL, creationflags=priority | 0x08000000)
    if not k.AssignProcessToJobObject(w.HANDLE(job), w.HANDLE(int(p._handle))): raise ctypes.WinError(ctypes.get_last_error())
    held = False; note('start', cmd)
    while True:
        try: code = p.wait(1.0); break
        except subprocess.TimeoutExpired:
            if paused():
                held = True; still(job, True); note('freeze')
                while paused(): time.sleep(1); still(job, True)
                still(job, False); note('go on')
    wall = time.perf_counter() - t; s = times() - s
    a = ACC(); k.QueryInformationJobObject(w.HANDLE(job), 1, ctypes.byref(a), ctypes.sizeof(a), None); k.CloseHandle(w.HANDLE(job))
    if log: out.close()
    note(f'end {code}')
    cpu = (a.user + a.kernel) / 1e7
    return code, wall, cpu, a.total, max(0.0, s - cpu) / (wall * CORES), held or paused()
