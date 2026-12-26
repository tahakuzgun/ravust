"""Everything that needs a quiet computer, one step after the other: python window.py <ravust.exe or -> <sccache.exe> [folder of projects]
RAVUST_OLD names the version whose difference in Bevy is looked for. With "-" the steps that need the new version are left out.
WINDOW_STEPS names the steps and their order, separated by commas.
With --check as the last word it only looks whether everything is there.
Each step writes results/window/<step>.txt while it runs and is not repeated when it was finished, so a stop loses one step at most."""
import os, shutil, subprocess, sys, time
look = sys.argv[-1] == '--check'; sys.argv = [a for a in sys.argv if a != '--check']
H = os.path.dirname(os.path.abspath(__file__)); os.chdir(H); out = os.path.join(H, 'results', 'window'); os.makedirs(out, exist_ok=True)
tool, sccache = '' if sys.argv[1] == '-' else os.path.abspath(sys.argv[1]), os.path.abspath(sys.argv[2]); old = os.environ.get('RAVUST_OLD', tool); projects = sys.argv[3] if len(sys.argv) > 3 else os.path.join(H, 'projects')
jobs = str(os.cpu_count()); py = [sys.executable, '-u', '-X', 'utf8']; compare = [*py, os.path.join('cold', 'compare.py')]; common = ['--jobs', jobs, '--ravust', tool, '--sccache', sccache, '--projects-dir', projects, '--work', os.path.join(H, 'target', 'compare')]
times = os.path.join(out, 'times.tsv'); bench = lambda project, tag, wrapper, only, *more: [*py, 'bench.py', project, '--rounds', '3', '--tries', '1', '--normal', '--jobs', jobs, '--target', project + '-w', '--tag', tag, '--wrapper', wrapper, '--only', only, *more]
tracer = os.path.join(H, 'target', 'tracer', 'release', 'tracer.exe')
steps = [
    ('bevy-same-edits', [*py, 'audit.py', 'bevy', '--random', '4', '--chain', '5', '--seed', '4', '--skip', '3'], {'RAVUST_EXE': old}),
    *[(f'{p}-{t}', [*compare, p, '--tools', t, '--steps', 'second,second,second' if t == 'plain' else 'fill,second,second,second', *common], {}) for p in ('nushell', 'ripgrep', 'names', 'game') for t in ('ravust', 'sccache', 'plain')],
    *[(f'{p}-{what}', c, {}) for p, edits in (('nushell', 'body,leaf,generic,signature'), ('bevy', 'body,leaf,generic')) for what, c in (
        ('edit-ravust', bench(p, 'w-ravust', tool, edits, '--env', 'RAVUST_TIMES=' + times, '--env', 'RAVUST_COLD_DIR=' + os.path.join(H, 'target', 'store-w'))),
        ('link', [*py, 'link.py', p + '-w', {'nushell': 'nu', 'bevy': 'breakout'}[p], '3']), ('edit-plain', bench(p, 'w-plain', '', edits)), ('edit-split', bench(p, 'w-split', tracer, 'body', '--trace')),
        ('edit-sccache', bench(p, 'w-sccache', sccache, 'body,generic', '--env', 'SCCACHE_DIR=' + os.path.join(H, 'target', 'sccache-w'), '--env', 'SCCACHE_SERVER_PORT=4998')))],
    # sccache keeps nothing that is compiled incrementally, so this is its best case.
    *[(f'{p}-sccache-ci', [*compare, p, '--tools', 'sccache-ci', '--steps', 'fill,second,second', *common], {}) for p in ('nushell', 'ripgrep')],
    # Without generic code shared between crates both ways must give the same bytes.
    ('bevy-strict', [*py, 'audit.py', 'bevy', '--random', '3', '--chain', '5', '--seed', '6', '--unshared', '--target', 'bevy-u'], {'RAVUST_EXE': old}),
    ('bevy-more', [*py, 'audit.py', 'bevy', '--random', '3', '--chain', '5', '--seed', '5'], {'RAVUST_EXE': old}),
]
if not tool: steps = [s for s in steps if not s[0].endswith(('ravust', 'link'))]
if os.environ.get('WINDOW_STEPS'): by = {s[0]: s for s in steps}; steps = [by[n] for n in os.environ['WINDOW_STEPS'].split(',')]
if look:
    ask = lambda *c, **k: (lambda r: (r.returncode, (r.stdout + r.stderr).strip()[-300:]))(subprocess.run(c, capture_output=True, text=True, encoding='utf8', errors='replace', **k))
    bad = 0
    def say(ok, *what):
        global bad
        bad += not ok; print('ok     ' if ok else 'MISSING', *what, flush=True)
    for what, f in (('new version', tool), ('old version', old), ('sccache', sccache), ('tracer', tracer)):
        if f: say(os.path.isfile(f), what, f)
    for f in [f for f in (tool, sccache) if f]: c = ask(f, '--version'); say(c[0] == 0, *c)
    for script in sorted({a for _, c, _ in steps for a in c if a.endswith('.py')}): compile(open(script, encoding='utf8').read(), script, 'exec'); say(True, 'reads', script)
    say(ask(*compare, '--help')[0] == 0, 'compare.py takes its arguments'); say(ask(*py, 'bench.py', '--help')[0] == 0, 'bench.py takes its arguments'); say(ask(*py, 'audit.py', '--help')[0] == 0, 'audit.py takes its arguments')
    for d in [os.path.join(H, 'projects', p) for p in ('bevy', 'nushell')] + [os.path.join(projects, p) for p in ('nushell', 'ripgrep', 'names', 'game')]:
        say(os.path.isfile(os.path.join(d, 'Cargo.lock')), 'project', d)
        c = ask('git', 'status', '--short', cwd=d) if os.path.isdir(os.path.join(d, '.git')) else (0, ''); say(c[1] == '', 'no left over edits in', d, c[1])
    say(shutil.disk_usage(H).free > 100e9, f'{shutil.disk_usage(H).free / 1e9:.0f} GB free, 100 are needed')
    print('finished steps that would be passed over:', [n for n, _, _ in steps if os.path.exists(os.path.join(out, n + '.done'))]); print('order:', ', '.join(n for n, _, _ in steps)); sys.exit(bad)
os.environ.setdefault('BENCH_TRIAL_LOG', os.path.join(out, 'trials.tsv'))
for name, cmd, env in steps:
    done = os.path.join(out, name + '.done')
    if os.path.exists(done): continue
    t = time.time(); print(time.strftime('%H:%M:%S'), name, flush=True)
    with open(os.path.join(out, name + '.txt'), 'w', encoding='utf8') as f: code = subprocess.run(cmd, stdout=f, stderr=subprocess.STDOUT, env=dict(os.environ, BENCH_JOBS=jobs, BENCH_PRIORITY='normal') | env).returncode
    print(time.strftime('%H:%M:%S'), name, f'exit {code}, {time.time() - t:.0f} s', flush=True)
    open(done if code == 0 else done[:-5] + '.failed', 'w').write(str(code))
