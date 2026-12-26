"""Builds a project from nothing and says where the time went: python cold.py <ripgrep|nushell|bevy> [--release] [--jobs N] [--keep]
Every compiler call is timed (`bench/tracer`, TRACE_ALL), cargo's own report adds the build scripts. One JSON file per run in results/cold."""
import argparse, collections, glob, json, os, re, shutil, sys, time, run
H = os.path.dirname(os.path.abspath(__file__))
P = {'ripgrep': ['build'], 'bevy': ['build', '--example', 'breakout'], 'nushell': ['build']}
FRONT = ('expand', 'resolve', 'type_check', 'analysis', 'borrow', 'coherence', 'parse', 'metadata')
def units(target):
    """What `cargo build --timings` recorded: start, duration and kind of every unit."""
    f = max(glob.glob(os.path.join(target, 'cargo-timings', 'cargo-timing-*.html')), key=os.path.getmtime)
    return json.loads(re.search(r'const UNIT_DATA = (\[.*?\]);\n', open(f, encoding='utf8').read(), re.S)[1])
def main():
    p = argparse.ArgumentParser(); p.add_argument('project', choices=P); p.add_argument('--release', action='store_true'); p.add_argument('--jobs', default=str(os.cpu_count()))
    p.add_argument('--keep', action='store_true'); p.add_argument('--root', default=os.path.join(H, 'projects')); p.add_argument('--target'); p.add_argument('--tag', default='plain')
    p.add_argument('--env', action='append', default=[]); a = p.parse_args()
    target = a.target or os.path.join(H, 'target', f'cold-{a.project}'); shutil.rmtree(target, ignore_errors=True)
    trace = os.path.join(H, 'results', 'raw', f'cold-{a.tag}-{a.project}.jsonl'); os.makedirs(os.path.dirname(trace), exist_ok=True)
    if os.path.exists(trace): os.remove(trace)
    tracer = os.path.join(H, 'target', 'tracer', 'release', 'tracer.exe')
    env = dict(os.environ, CARGO_TERM_COLOR='never', CARGO_BUILD_JOBS=a.jobs, CARGO_TARGET_DIR=target, RUSTC_WRAPPER=tracer, RUSTUP_TOOLCHAIN='stable', TRACE_LOG=trace, TRACE_ALL='1')
    for k in ('CI', 'RUSTFLAGS'): env.pop(k, None)
    env |= dict(x.split('=', 1) for x in a.env)
    cmd = ['cargo', *P[a.project], '--timings', *(['--release'] if a.release else [])]; t0 = time.time()
    code, wall, cpu, procs, busy, held = run.run(cmd, os.path.join(a.root, a.project), env, trace + '.log', 0x4000)
    if code: sys.exit(f'build failed, see {trace}.log')
    U = [dict(json.loads(l)) for l in open(trace, encoding='utf8')]
    for u in U:
        q = collections.Counter()
        for x in u.pop('passes'): q[x['pass']] += x['time']
        u['passes'] = {k: round(v, 3) for k, v in q.items() if v >= .01}; u['a'] = round(u.pop('t0') - t0, 3); u['b'] = round(u.pop('t1') - t0, 3)
    T = units(target); d = dict(project=a.project, release=a.release, tag=a.tag, jobs=a.jobs, wall=round(wall, 2), cpu=round(cpu, 2), busy=round(busy, 2), at=round(t0), rustc=U, cargo=T)
    os.makedirs(os.path.join(H, 'results', 'cold'), exist_ok=True); out = os.path.join(H, 'results', 'cold', f"{a.tag}-{a.project}{'-release' if a.release else ''}.json"); json.dump(d, open(out, 'w', encoding='utf8'))
    if not a.keep: shutil.rmtree(target, ignore_errors=True)
    report(d)
def report(d):
    U, T = d['rustc'], d['cargo']; s = lambda f: sum(u['cpu'] for u in U if f(u))
    print(f"{d['project']}{' release' if d['release'] else ''}: wall {d['wall']} s, cpu {d['cpu']} s, others used {d['busy']:.0%} of the machine, {len(U)} compiler calls, {len(T)} units")
    scripts = [t for t in T if 'run' in t.get('target', '') or t.get('mode') == 'run-custom-build']
    macro = lambda u: u['kind'] == 'proc-macro'; build = lambda u: u['crate'].startswith('build_script')
    print(f"  compiler cpu {s(lambda u: 1):.0f}: macros {s(macro):.0f}, build scripts compiled {s(build):.0f}, the rest {s(lambda u: not macro(u) and not build(u)):.0f}; running build scripts {sum(t['duration'] for t in scripts):.0f} s of wall in {len(scripts)}")
    q = collections.Counter()
    for u in U: q.update(u['passes'])
    print('  passes (wall in the compiler, summed):', ', '.join(f'{k} {v:.0f}' for k, v in q.most_common(16)))
    print('  heaviest:', ', '.join(f"{u['crate']} {u['cpu']:.0f}" for u in sorted(U, key=lambda u: -u['cpu'])[:14]))
    # The longest chain: go back from the last unit to whatever ended right before it began.
    if T:
        by = {t['i']: t for t in T}; pre = collections.defaultdict(list)
        for t in T:
            for k in ('unblocked_units', 'unblocked_rmeta_units'):
                for j in t.get(k, []): pre[j].append((t['start'] + (t.get('rmeta_time') if k == 'unblocked_rmeta_units' and t.get('rmeta_time') else t['duration']), t['i']))
        t = max(T, key=lambda t: t['start'] + t['duration']); chain = []
        while t:
            chain.append(f"{t['name']}{'(run)' if t.get('mode') == 'run-custom-build' else ''} {t['duration']:.1f}"); w = pre.get(t['i']); t = by[max(w)[1]] if w else None
        print('  last chain, end first:', ' <- '.join(chain[:18]))
if __name__ == '__main__':
    if len(sys.argv) > 1 and sys.argv[1].endswith('.json'): report(json.load(open(sys.argv[1], encoding='utf8')))
    else: main()
