"""One folder, one target folder, and what happens in a working day: a branch switch and back, one crate updated and back, the target
folder deleted (also what a CI machine does that keeps only the store). python moves.py <repo> <branch a> <branch b> <crate> <older version>
[--rounds N] [--tools ..]. The older branch and version must be downloaded before (cargo fetch). `ravust-here`: own crates too, for this
folder. One line a step in results/cold/moves.jsonl."""
import argparse, json, os, shutil, stat, subprocess, sys, time
H = os.path.dirname(os.path.abspath(__file__)); sys.path.insert(0, os.path.dirname(H)); import run
p = argparse.ArgumentParser(); p.add_argument('repo'); p.add_argument('a'); p.add_argument('b'); p.add_argument('crate'); p.add_argument('version')
p.add_argument('--tools', default='plain,sccache,ravust,ravust-here'); p.add_argument('--rounds', type=int, default=1); p.add_argument('--jobs', default='4')
p.add_argument('--ravust', default=os.path.join(os.path.dirname(os.path.dirname(H)), 'target', 'release', 'ravust.exe')); p.add_argument('--sccache', default=shutil.which('sccache') or 'sccache'); a = p.parse_args()
W = os.path.join(os.path.dirname(H), 'target', 'moves'); src = os.path.join(W, 'src'); target = os.path.join(src, 'target'); store = os.path.join(W, 'store')
os.makedirs(os.path.join(os.path.dirname(H), 'results', 'cold'), exist_ok=True); out = open(os.path.join(os.path.dirname(H), 'results', 'cold', 'moves.jsonl'), 'a', encoding='utf8')
base = {k: v for k, v in os.environ.items() if k not in ('CI', 'RUSTFLAGS', 'RUSTC_WRAPPER')} | dict(RUSTUP_TOOLCHAIN='stable', CARGO_TERM_COLOR='never', CARGO_NET_OFFLINE='true', CARGO_BUILD_JOBS=a.jobs, CARGO_TARGET_DIR=target, RUSTC_WRAPPER='')
def do(*c): subprocess.run(c, cwd=src, env=base, check=True, capture_output=True)
def go(branch): do('git', 'checkout', '-q', '-f', branch)
def clear(d):
    """git makes its files read-only, and Windows then keeps them."""
    def again(f, path, _): os.chmod(path, stat.S_IWRITE); f(path)
    if os.path.isdir(d): shutil.rmtree(d, onerror=again)
STEPS = [('first', lambda: go(a.a)), ('switch', lambda: go(a.b)), ('back', lambda: go(a.a)), ('update', lambda: do('cargo', 'update', '-p', a.crate, '--precise', a.version)),
         ('update back', lambda: go(a.a)), ('deleted', lambda: shutil.rmtree(target)), ('nothing', lambda: None)]
for r in range(a.rounds):
    for tool in a.tools.split(','):
        clear(W); os.makedirs(W); subprocess.run(['git', '-c', 'advice.detachedHead=false', 'clone', '-q', a.repo, src], check=True)
        env = dict(base)
        if tool.startswith('ravust'): env |= dict(RUSTC_WRAPPER=a.ravust, RAVUST_COLD_DIR=store, RAVUST_COLD_OWN={'ravust': 'no', 'ravust-here': 'here'}[tool])
        for step, move in STEPS:
            move(); build = 'cargo build --locked'
            if tool == 'sccache':
                env |= dict(RUSTC_WRAPPER=a.sccache, SCCACHE_DIR=store, SCCACHE_SERVER_PORT='4998', SCCACHE_CACHE_SIZE='40G')
                build = f'"{a.sccache}" --start-server & {build} & call set E=%^errorlevel% & "{a.sccache}" --stop-server & call exit %^E%'
            log = os.path.join(W, f'{step}.txt'); code, wall, cpu, procs, busy, held = run.run(f'cmd /s /c "{build}"', src, env, log, 0x40)
            text = open(log, encoding='utf8', errors='replace').read()
            if code or ' Finished ' not in text: sys.exit(f'{tool} {step}: build failed ({code}), see {log}')
            d = dict(repo=os.path.basename(a.repo), tool=tool, step=step, wall=round(wall, 1), cpu=round(cpu, 1), busy=round(busy, 2), compiled=text.count('Compiling '), at=round(time.time() - wall))
            out.write(json.dumps(d) + '\n'); out.flush(); print(f"{tool:12} {step:12} wall {wall:6.1f} s  cpu {cpu:6.1f} s  others {busy:.0%}  cargo names {d['compiled']} crates", flush=True)
clear(W)
