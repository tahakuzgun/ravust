"""python why.py <project folder> <target folder> <level> <steps...>: where does the time of crates above a changed one go?
A step is `<name>=<commit>` or `<name>=<commit>+<edit>`, edits: end, top (a new public function nobody uses, at the end or the
beginning of EDIT_FILE). For every crate: processor seconds, those until the metadata is out, code units, how many of them rustc wrote
anew, and how many of those hold the same bytes as before: work for nothing."""
import glob, hashlib, json, os, subprocess, sys, time
H = os.path.dirname(os.path.abspath(__file__)); sys.path.insert(0, os.path.join(H, '..')); import run
src, target, level = sys.argv[1:4]; out = os.environ.get('OUT', os.path.dirname(target)); jobs = os.environ.get('JOBS', '4')
def units():
    """For every state the objects and bitcode by name: time and hash."""
    r = {}
    for d in glob.glob(target + '/debug/incremental/*'):
        s = [x for x in glob.glob(d + '/s-*') if os.path.isfile(x + '/dep-graph.bin')]
        if s: s = max(s, key=os.path.getmtime); r[os.path.basename(d)] = {os.path.basename(f): (os.stat(f).st_mtime_ns, hashlib.blake2b(open(f, 'rb').read(), digest_size=16).digest()) for f in glob.glob(s + '/*.o') + glob.glob(s + '/*.bc')}
    return r
def step(name, what):
    commit, _, edit = what.partition('+'); subprocess.run(['git', '-C', src, 'checkout', '-q', '-f', commit], check=True)
    if edit:
        f = os.path.join(src, os.environ['EDIT_FILE']); t = open(f, encoding='utf8', newline='').read(); new = '\n/// Added.\npub fn added_by_the_trial(x: u32) -> u32 { x + 1 }\n'
        t = t + new if edit == 'end' else t.replace('\nuse ', new + 'use ', 1); open(f, 'w', encoding='utf8', newline='').write(t)
    log = os.path.join(out, f'{name}.trace'); open(log, 'w').close(); before = units()
    e = dict(os.environ, RUSTUP_TOOLCHAIN='1.100.1', CARGO_TERM_COLOR='never', RUSTC_WRAPPER=os.environ['TRACER'], CARGO_BUILD_JOBS=jobs, TRACE_LOG=log, CARGO_TARGET_DIR=target, CARGO_PROFILE_DEV_OPT_LEVEL=level, CARGO_PROFILE_DEV_DEBUG='line-tables-only', AWS_LC_SYS_PREBUILT_NASM='1'); e.pop('BENCH_PRIORITY', None)
    r = run.run(['cargo', 'build', '--config', 'profile.dev.package."*".opt-level=0', *os.environ.get('CARGO_MORE', '').split()], src, e, os.path.join(out, f'{name}.log'), priority=0x20)
    print('\n== %s (%s): exit %d, %.0f s waiting, %.1f processor seconds, others used %.0f %%' % (name, what, r[0], r[1], r[2], 100 * r[4]), flush=True)
    if r[0]: print(open(os.path.join(out, f'{name}.log'), encoding='utf8', errors='replace').read()[-1500:]); sys.exit(1)
    after = units(); rows = [json.loads(x) for x in open(log, encoding='utf8')]; total = [0.0] * 3; n = [0] * 4
    print('%-22s %-7s %7s %7s | %5s %5s %5s | longest passes' % ('crate', 'kind', 'cpu', 'front', 'units', 'anew', 'same'))
    for x in sorted(rows, key=lambda x: -x['cpu']):
        # The name of a state begins with the crate's name; a library and a program of one name are told apart by what changed.
        mine = [k for k in after if k.rsplit('-', 1)[0] == x['crate'] and before.get(k) != after[k]]; a = {}; b = {}
        for k in mine: a.update({(k, f): v for f, v in after[k].items() if f.endswith('.o')}); b.update({(k, f): v for f, v in before.get(k, {}).items() if f.endswith('.o')})
        anew = [k for k, v in a.items() if k not in b or b[k][0] != v[0]]; same = [k for k in anew if k in b and b[k][1] == a[k][1]]
        total[0] += x['cpu']; total[1] += x['front']; n[0] += len(a); n[1] += len(anew); n[2] += len(same)
        p = {}
        for q in x['passes']: p[q['pass']] = p.get(q['pass'], 0) + q['time']
        if x['cpu'] > 0.7: print('%-22s %-7s %7.1f %7.1f | %5d %5d %5d | %s' % (x['crate'], x['kind'][:7], x['cpu'], x['front'], len(a), len(anew), len(same), ', '.join('%s %.1f' % (k, v) for k, v in sorted(p.items(), key=lambda z: -z[1])[:9] if k != 'total' and v > .15)))
    print('all: %d crates, rustc %.1f, front end %.1f, units %d, written anew %d, of them with the same bytes %d' % (len(rows), total[0], total[1], *n[:3]), flush=True)
for s in sys.argv[4:]: step(*s.split('=', 1))
