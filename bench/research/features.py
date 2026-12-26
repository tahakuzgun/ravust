"""python features.py <checkout> <commit A or -> <commit B or -> [--tests]: no build, only `cargo tree`.
Which packages does B compile that A did not, and why: another version, another feature, or only because something below changed? A
feature is empty when no file of the package asks for its name; it only stands for other features. With --tests B is the same commit
with the dependencies of its tests. Packages that are not on this computer are looked up in the index of the registry by cargo itself."""
import collections, glob, os, re, subprocess, sys, tempfile, shutil
src, a, b = sys.argv[1:4]; tests = '--tests' in sys.argv; T = 'x86_64-pc-windows-msvc'; R = [p for p in glob.glob(os.path.expanduser('~/.cargo/registry/src/*'))]
def tree(commit, edges):
    if commit != '-': subprocess.run(['git', '-C', src, 'checkout', '-q', '-f', commit], check=True)
    e = dict(os.environ, RUSTUP_TOOLCHAIN='1.100.1'); e.pop('RUSTC_WRAPPER', None)
    r = subprocess.run(['cargo', 'tree', '--locked', *(['--offline'] if os.environ.get('OFFLINE') else []), '--workspace', '--target', T, '-e', edges, '--prefix', 'depth', '-f', '\t{p}\t{f}'], cwd=src, env=e, capture_output=True, text=True, encoding='utf8')
    if r.returncode: sys.exit(r.stderr[-1500:])
    nodes, below, stack = {}, collections.defaultdict(set), []
    for l in r.stdout.splitlines():
        if '\t' not in l: continue
        d, p, f = l.split('\t')[:3]; d = int(d); f = f.replace(' (*)', ''); p = re.sub(r' \((?!proc-macro).*?\)', '', p).replace(' (*)', '').strip(); k = (p.replace(' (proc-macro)', ''), tuple(x for x in f.strip().split(',') if x))
        nodes[k] = 'proc-macro' in p; stack = stack[:d]
        if stack: below[stack[-1]].add(k)
        stack.append(k)
    return nodes, below
def asks(pkg, feature):
    name, v = pkg.rsplit(' v', 1)
    for r in R:
        d = os.path.join(r, f'{name}-{v}')
        if os.path.isdir(d):
            for f in glob.glob(d + '/**/*.rs', recursive=True):
                t = open(f, encoding='utf8', errors='replace').read()
                if re.search(r'feature\s*=\s*"%s"' % re.escape(feature), t) or 'CARGO_FEATURE_' + feature.upper().replace('-', '_') in t: return True
            return False
    return None
def identity(nodes, below):
    memo = {}
    def go(k):
        if k in memo: return memo[k]
        memo[k] = 0; memo[k] = hash((k, tuple(sorted(go(x) for x in below[k])))); return memo[k]
    return {k: go(k) for k in nodes}
A, Ab = tree(a, 'normal,build'); B, Bb = tree(b, 'normal,build,dev' if tests else 'normal,build')
ia, ib = set(identity(A, Ab).values()), identity(B, Bb); new = [k for k in B if ib[k] not in ia]; names = collections.defaultdict(list)
for k in A: names[k[0]].append(set(k[1]))
fresh, version, empty, real, unknown, follow = [], [], [], [], [], 0
plain = {k[0].rsplit(' v', 1)[0] for k in A}
for k in new:
    if k in A: follow += 1
    elif k[0] not in names: (version if k[0].rsplit(' v', 1)[0] in plain else fresh).append(k[0])
    else:
        d = min((set(k[1]) ^ o for o in names[k[0]]), key=len); say = {f: asks(k[0], f) for f in d}
        (unknown if None in say.values() else real if any(say.values()) else empty).append((k[0], sorted(d)))
print(f'packages {len(A)} -> {len(B)}, compiled again {len(new)}: new {len(fresh)}, other version {len(version)}, a feature that is asked for {len(real)}, an empty feature {len(empty)}, not on this computer {len(unknown)}, only because of something below {follow}')
def above(roots):
    up = collections.defaultdict(set); [up[y].add(x) for x in Bb for y in Bb[x]]; out, todo = set(), [k for k in B if k[0] in roots]
    while todo:
        x = todo.pop()
        for u in up[x]:
            if u not in out: out.add(u); todo.append(u)
    return out
hard = above({*version, *fresh, *(p for p, _ in real), *(p for p, _ in unknown)}); soft = [k for k in new if k in A and k not in hard]
print(f'of those below which only empty features changed: {len(soft)}'); print('empty:', empty[:20]); print('asked for:', real[:20]); print('versions:', sorted(version)[:40]); print('unknown:', unknown[:10])
