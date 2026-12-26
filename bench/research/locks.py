"""python locks.py <repository> [commits]: no build and no network, only Cargo.lock in the history.
For every commit that touches Cargo.lock: how many packages are new or have another version, and how many are the same but stand above one
of those. The second number is the most that "a new minor version leaves the crates above alone" could ever save, if every interface stayed."""
import collections, subprocess, sys, tomllib, statistics
repo, n = sys.argv[1], int(sys.argv[2]) if len(sys.argv) > 2 else 300
git = lambda *a: subprocess.run(['git', '-C', repo, *a], capture_output=True, text=True, encoding='utf8').stdout
def lock(c):
    try: ps = tomllib.loads(git('show', f'{c}:Cargo.lock')).get('package', [])
    except tomllib.TOMLDecodeError: return None
    by = collections.defaultdict(list); [by[p['name']].append(p['version']) for p in ps]
    out = {}
    for p in ps:
        d = set()
        for x in p.get('dependencies', []):
            w = x.split(' '); d.add((w[0], w[1] if len(w) > 1 else by[w[0]][0] if by[w[0]] else ''))
        out[(p['name'], p['version'])] = (d, 'source' in p)
    return out
rows, only = [], 0
total = int(git('rev-list', '--count', '--no-merges', f'--max-count={n}', 'HEAD') or 0)
for c in git('rev-list', '--no-merges', f'--max-count={n}', 'HEAD', '--', 'Cargo.lock').split():
    a, b = lock(c + '~'), lock(c)
    if not a or not b: continue
    new = {k for k in b if k not in a and b[k][1]}; own = {k for k in b if not b[k][1]}
    if not new: only += 1; continue
    up = collections.defaultdict(set); [up[d].add(k) for k in b for d in b[k][0]]
    seen, todo = set(), list(new)
    while todo:
        for u in up[todo.pop()]:
            if u not in seen and u not in new: seen.add(u); todo.append(u)
    rows.append((len(b), len(new), len(seen - own), len(seen & own)))
q = lambda i: (statistics.median(r[i] for r in rows), sum(r[i] for r in rows)) if rows else 0
print(repo, f'last {total} commits; lock file with other packages in {len(rows)}, only own versions or removed {only}')
print('median, sum: packages', q(0), 'other version', q(1), 'same package above', q(2), 'own crates above', q(3))
