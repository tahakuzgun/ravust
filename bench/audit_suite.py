"""Runs a project's own tests on programs made by the tool (dependents kept, linked in place) and on ordinary ones; the lists
of results must be the same. python audit_suite.py <project> <edits>"""
import glob, os, random, re, shutil, sys, run, prepare
H = os.path.dirname(os.path.abspath(__file__)); src = open(os.path.join(H, 'audit.py'), encoding='utf8').read().rsplit('main()', 1)[0]; g = {'__name__': 'audit', '__file__': os.path.join(H, 'audit.py')}; exec(compile(src, 'audit.py', 'exec'), g)
name, n = sys.argv[1], int(sys.argv[2]); root = os.path.join(H, 'projects', name); target = os.path.join(H, 'target', name + '-suite'); log = os.path.join(H, 'results', 'raw', 'suite-' + name)
def test(off):
    e = prepare.env({'CARGO_TARGET_DIR': target, 'RUSTC_WRAPPER': g['TOOL'], 'RAVUST_LOG': log + '.ravust'} | ({'RAVUST_OFF': '1'} if off else {}))
    if os.path.exists(log + '.ravust'): os.remove(log + '.ravust')
    # Tests that start the program look for it one folder above themselves, where cargo 1.100 no longer puts it.
    build = run.run(['cargo', 'test', '--workspace', '--no-run'], root, e, log + '.log')
    if build[0]: return [], build[0], build[2], 0, 0
    made = open(log + '.ravust', encoding='utf8').read() if os.path.exists(log + '.ravust') else ''
    for exe in glob.glob(os.path.join(target, 'debug', '*.exe')):
        for t in glob.glob(os.path.join(target, 'debug', 'build', '*', '*', 'out', 'integration-*.exe')): shutil.copy(exe, os.path.dirname(os.path.dirname(t)))
    c = run.run(['cargo', 'test', '--workspace', '--no-fail-fast'], root, e, log + '.log'); t = open(log + '.log', encoding='utf8', errors='replace').read()
    return sorted(re.findall(r'^test (.*?) \.\.\. (\w+)', t, re.M)), c[0], c[2], made.count(': kept\n'), made.count('linked again')
rnd = random.Random(7); print('first', *test(False)[1:]); bad = 0
for i in range(n):
    f, old, new = g['random_edit'](root, rnd)
    try:
        open(f, 'w', encoding='utf8', newline='').write(new); a = test(False)
        if not a[0]: print(i, 'does not compile', os.path.relpath(f, root)); continue
        os.utime(f); b = test(True); same = a[0] == b[0] and a[1] == b[1]; bad += not same
        print(i, 'same' if same else 'DIFFERENT', len(a[0]), 'tests, failed', sum(r != 'ok' for _, r in a[0] if r != 'ignored'), f'cpu {a[2]:.0f} / {b[2]:.0f} s, kept {a[3]}, linked again {a[4]}', os.path.relpath(f, root), flush=True)
        if not same: print(set(a[0]) ^ set(b[0]))
    finally: open(f, 'w', encoding='utf8', newline='').write(old)
print('different', bad)
