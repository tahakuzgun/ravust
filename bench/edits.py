"""Whole edits, first without the tool and then with it, in the same order and in target folders of their own.
python edits.py <checkout> <work folder> <ravust exe> [--what "test --no-run"] [--kinds body,signature] [--rounds 2] [--only with|without]
For each kind the project first gets the edit, then as many more as there are rounds. With it: which program was linked how."""
import argparse, os, re, shutil, statistics as st, subprocess, time, run
p = argparse.ArgumentParser(); p.add_argument('checkout'); p.add_argument('work'); p.add_argument('exe'); p.add_argument('--what', default='build'); p.add_argument('--kinds', default='body,signature,new-file,undo,feature,dependency')
p.add_argument('--rounds', type=int, default=2); p.add_argument('--jobs', default='2'); p.add_argument('--only'); p.add_argument('--no-first', action='store_true'); p.add_argument('--links', action='store_true'); a = p.parse_args()
R = os.path.abspath(a.checkout); W = os.path.abspath(a.work); os.makedirs(W, exist_ok=True)
# Where the edits go: file, line that opens a function, and the manifest of the crate.
S = {'ripgrep': ('crates/globset/src/glob.rs', '    pub fn build(&self) -> Result<Glob, Error> {', 'crates/globset'),
     'nushell': ('crates/nu-protocol/src/span.rs', '    pub fn from_row_column(row: usize, col: usize, contents: &str) -> Span {', 'crates/nu-protocol')}
file, line, crate = S['nushell' if os.path.isdir(os.path.join(R, 'crates/nu-protocol')) else 'ripgrep']
def git(*x): return subprocess.run(['git', '-C', R, '-c', 'core.autocrlf=false', *x], capture_output=True, check=True).stdout.decode('utf8')
def put(f, t):
    f = os.path.join(R, f)
    if not os.path.exists(f) or open(f, encoding='utf8', newline='').read() != t: open(f, 'w', encoding='utf8', newline='').write(t)
known = {}
def back(f):
    if f not in known: known[f] = git('show', 'HEAD:' + f)
    return known[f]
def edit(kind, n):
    src = back(file); lib = crate + '/src/lib.rs'; toml = crate + '/Cargo.toml'; body = lambda n: src.replace(line, line + f' let bench_probe = {n}usize; std::hint::black_box(bench_probe);')
    assert src.count(line) == 1
    text = {file: src, lib: back(lib), toml: back(toml)}
    if kind == 'body': text[file] = body(n)
    if kind == 'signature': text[file] = src.replace(line, re.sub(r'(fn \w+)\(', lambda m: f"{m[1]}<'bench{n}>(", line))
    if kind == 'undo': text[file] = body(7 + n % 2)          # two states by turns, as after a branch switch or an undo
    if kind == 'new-file': put(f'{crate}/src/bench_{n}.rs', f'pub fn made() -> usize {{\n    {n}\n}}\n'); text[lib] = back(lib).rstrip('\n') + f'\nmod bench_{n};\n/// Made.\npub fn bench_made() -> usize {{ bench_{n}::made() }}\n'
    if kind == 'feature': text[toml] = re.sub(r'(?m)^\[features\]$', f'[features]\nbench-{n} = []', back(toml)) if '[features]' in back(toml) else back(toml) + f'\n[features]\nbench-{n} = []\n'
    if kind == 'dependency': text[toml] = re.sub(r'(?m)^\[dependencies\]$', '[dependencies]\n' + ('itoa = "1"\n' if n % 2 else 'ryu = "1"\n'), back(toml))
    for f, t in text.items(): put(f, t)
def build(tool):
    T = os.path.join(W, 'times')
    for f in (T, T + '.link'):
        if os.path.exists(f): os.remove(f)
    env = {**os.environ, 'CARGO_BUILD_JOBS': a.jobs, 'CARGO_TARGET_DIR': os.path.join(W, 'with' if tool else 'without'), 'RUSTC_WRAPPER': os.path.abspath(a.exe) if tool else '', 'RAVUST_COLD_DIR': os.path.join(W, 'store'), 'RUSTUP_TOOLCHAIN': 'stable', 'RAVUST_TIMES': T}
    log = os.path.join(W, 'last.log'); code, wall, cpu, _, busy, _ = run.run(['cargo', *a.what.split()], R, env, log)
    if code: print(open(log, encoding='utf8', errors='replace').read()[-1500:]); raise SystemExit(1)
    links = [l[3:].strip() for l in open(T + '.link', 'rb').read().decode('utf8', 'replace').splitlines() if l.startswith('== ')] if os.path.exists(T + '.link') else []
    s = {}
    for l in open(T, encoding='utf8') if os.path.exists(T) else []:
        x = l.rstrip('\n').split('\t')
        if len(x) == 5: n, c = s.get(x[0], (0, 0)); s[x[0]] = (n + 1, c + int(x[4]))
    if a.links and s: print('      ' + ', '.join(f'{w} {n}x {c / 1000:.2f}' for w, (n, c) in s.items()), flush=True)
    return cpu, wall, busy, links
try:
    if a.no_first: edit('none', 0)
    for tool in (False, True):
        if a.only and tool != (a.only == 'with'): continue
        name = 'with' if tool else 'without'; 
        if not a.no_first: edit('none', 0); c = build(tool); print(f'{name:8} first build        cpu {c[0]:6.1f}  wall {c[1]:6.1f}', flush=True)
        for kind in a.kinds.split(','):
            r = []
            for i in range(a.rounds + 1):
                edit(kind, 100 + i); c = build(tool); r.append(c); place = sum(' in place ' in l for l in c[3]); used = sum(int(l.split(' processor ')[1].split()[0]) for l in c[3]) / 1000
                print(f'{name:8} {kind:10} {i}  cpu {c[0]:6.1f}  wall {c[1]:6.1f}  others {c[2]:.2f}  links {len(c[3])}, {place} in place, {used:.1f} s', flush=True)
                if a.links: print('\n'.join('      ' + l for l in c[3]), flush=True)
            print(f'{name:8} {kind:10} == cpu {st.median(x[0] for x in r[1:]):6.1f}  wall {st.median(x[1] for x in r[1:]):6.1f}', flush=True)
finally: git('checkout', '-q', '--', '.'); git('clean', '-qfd')
