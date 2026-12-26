"""python named.py <project> <commits>: for every commit that changes the visible part of a library, which crates above it
name anything that changed? Text only. A name is what a changed line or the item around it defines. Common names count as named, so
this is on the careful side, except for what is reached without a name (a new implementation of a trait)."""
import collections, os, re, subprocess, sys, tomllib
P, n = sys.argv[1], int(sys.argv[2]); W = re.compile(r'[A-Za-z_]\w*')
DEF = re.compile(r'\b(?:fn|struct|enum|trait|type|const|static|union|mod|macro_rules!)\s+([A-Za-z_]\w*)'); FIELD = re.compile(r'^\s*(?:pub(?:\([^)]*\))?\s+)?([a-z_]\w*)\s*:'); VARIANT = re.compile(r'^\s*([A-Z]\w*)\s*(?:[,({=]|$)')
def git(*a): return subprocess.run(['git', '-C', P, *a], capture_output=True).stdout.decode('utf8', 'replace')
root = git('ls-tree', '-r', '--name-only', 'HEAD').split('\n'); crates = {}
for f in root:
    if f.endswith('Cargo.toml') and f.startswith('crates/'):
        t = tomllib.loads(git('show', 'HEAD:' + f)); name = t.get('package', {}).get('name')
        if name: crates[name] = (os.path.dirname(f), {**t.get('dependencies', {}), **{k: v for x in t.get('target', {}).values() for k, v in x.get('dependencies', {}).items()}})
names = {c: d for c, (d, _) in crates.items()}; down = {c: {k for k in deps if k in crates} for c, (_, deps) in crates.items()}
def above(c):
    out, todo = set(), [c]
    while todo:
        x = todo.pop()
        for u, d in down.items():
            if x in d and u not in out: out.add(u); todo.append(u)
    return out
words = {}
for c, d in names.items():
    w = set()
    for f in root:
        if f.startswith(d + '/src/') and f.endswith('.rs'): w |= set(W.findall(open(os.path.join(P, f), encoding='utf8', errors='replace').read()))
    words[c] = w
total = kept = commits = none = 0; hist = collections.Counter()
for c in git('rev-list', '--no-merges', f'--max-count={n}', 'HEAD').split()[:-1]:
    for crate, d in names.items():
        up = above(crate)
        if len(up) < 3: continue
        diff = git('diff', '-U0', c + '~', c, '--', d + '/src')
        if not diff: continue
        got = set(); path = None; new = None
        for l in diff.split('\n'):
            if l.startswith('@@'):
                h = l.split('@@')[-1]; got |= set(DEF.findall(h))
            elif l[:1] in '+-' and l[:3] not in ('+++', '---'):
                got |= set(DEF.findall(l[1:])); got |= set(FIELD.findall(l[1:])); got |= set(VARIANT.findall(l[1:]))
        got -= {'tests', 'test'}
        if not got: continue
        # What the lower crate itself builds on a changed name is not followed here.
        hit = {u for u in up if words[u] & got}; total += len(up); kept += len(up) - len(hit); commits += 1; none += not hit; hist[round(10 * (1 - len(hit) / len(up)))] += 1
print(os.path.basename(P), 'changes of a crate with three or more above it:', commits, '| crates above that name nothing that changed: %d of %d (%.0f %%)' % (kept, total, 100 * kept / max(1, total)), '| nobody names it:', none, dict(sorted(hist.items())))
