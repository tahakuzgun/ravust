"""Going back and forth between two commits in one target folder: python branches.py <checkout> <work folder> <ravust exe> <other commit>
[--with ravust,sccache,none] [--sccache exe] [--jobs 4]. Prints processor and waiting time of each step and what the folders take."""
import argparse, os, subprocess, run
p = argparse.ArgumentParser(); p.add_argument('checkout'); p.add_argument('work'); p.add_argument('exe'); p.add_argument('other'); p.add_argument('--with', dest='tools', default='ravust,sccache'); p.add_argument('--sccache'); p.add_argument('--jobs', default='4'); p.add_argument('--folders', help='target,store: use these inside the work folder'); p.add_argument('--turns', type=int, default=2); a = p.parse_args()
R = os.path.abspath(a.checkout); W = os.path.abspath(a.work); os.makedirs(W, exist_ok=True)
def git(*x): return subprocess.run(['git', '-C', R, *x], capture_output=True, text=True, check=True).stdout.strip()
def size(d):
    seen, n = set(), 0
    for r, _, F in os.walk(d):
        for f in F:
            try: s = os.stat(os.path.join(r, f))
            except OSError: continue
            if s.st_nlink > 1 and s.st_ino in seen: continue
            seen.add(s.st_ino); n += s.st_size
    return n / 1e6
home = git('rev-parse', 'HEAD'); other = git('rev-parse', a.other)
try:
    for tool in a.tools.split(','):
        T, S = os.path.join(W, 't-' + tool), os.path.join(W, 's-' + tool)
        if a.folders: T, S = (os.path.join(W, f) for f in a.folders.split(','))
        env = {**os.environ, 'CARGO_BUILD_JOBS': a.jobs, 'CARGO_TARGET_DIR': T, 'RUSTUP_TOOLCHAIN': 'stable', 'RUSTC_WRAPPER': {'ravust': os.path.abspath(a.exe), 'sccache': a.sccache and os.path.abspath(a.sccache), 'none': ''}[tool]}
        if tool == 'ravust': env |= {'RAVUST_COLD_DIR': S, 'RAVUST_LOG': os.path.join(W, 'log')}
        if tool == 'sccache': env |= {'SCCACHE_DIR': S, 'SCCACHE_SERVER_PORT': '4391', 'CARGO_INCREMENTAL': '0'}
        try:
            for step, c in [('first build', home), ('another branch', other)] + [(('back', home), ('there again', other))[i % 2] for i in range(2 * a.turns)]:
                git('checkout', '-q', c)
                if os.path.exists(os.path.join(W, 'log')): os.remove(os.path.join(W, 'log'))
                code, wall, cpu, _, busy, _ = run.run(['cargo', 'build'], R, env, os.path.join(W, 'last.log'))
                said = open(os.path.join(W, 'log'), encoding='utf8').read().splitlines() if os.path.exists(os.path.join(W, 'log')) else []
                print(f"{tool:8} {step:15} exit {code} cpu {cpu:7.1f} wall {wall:6.1f} others {busy:.2f} target {size(T):7.0f} MB store {size(S):6.0f} MB  compiled {sum(': compiled' in l for l in said)} of {len(said)}", flush=True)
        finally:
            if tool == 'sccache': subprocess.run([os.path.abspath(a.sccache), '--stop-server'], env=env, capture_output=True)
finally: git('checkout', '-q', home)
