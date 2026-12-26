"""Why do real edits reach the crates above, and how many of those could notice? python coverage.py <project> [commits]"""
import collections, difflib, os, shutil, subprocess, sys, tempfile, tomllib
H = os.path.dirname(os.path.abspath(__file__)); TOOL = os.environ.get('RAVUST_EXE') or os.path.join(H, '..', 'target', 'release', 'ravust.exe')
src = open(os.path.join(H, 'history.py'), encoding='utf8').read().rsplit('main()', 1)[0]; g = {'__name__': 'history', '__file__': os.path.join(H, 'history.py')}; exec(compile(src, 'history.py', 'exec'), g); git, hunks = g['git'], g['hunks']
name, n = sys.argv[1], int(sys.argv[2]) if len(sys.argv) > 2 else 60; p = os.path.join(H, 'projects', name); d = tempfile.mkdtemp(); q = subprocess.Popen([TOOL, 'coverage'], stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True, encoding='utf8')
rows = []
for c in git(p, 'rev-list', '--no-merges', f'--max-count={n}', 'HEAD').decode().split()[:-1]:
    files = [f for f in git(p, 'diff-tree', '--no-commit-id', '-r', '--diff-filter=M', '--name-only', c).decode().split('\n') if f.endswith('.rs') and '/src/' in f and f.startswith('crates/') and '/tests' not in f]
    if not files: continue
    root = os.path.join(d, c[:8]); os.makedirs(root); tar = subprocess.run(['git', '-C', p, '-c', 'core.autocrlf=false', 'archive', c + '~', 'crates', 'Cargo.toml'], capture_output=True).stdout; subprocess.run(['tar', '-xf', '-', '-C', root], input=tar)
    crates = {}
    for m in (os.path.join(b, f) for b, _, fs in os.walk(os.path.join(root, 'crates')) for f in fs if f == 'Cargo.toml'):
        t = tomllib.load(open(m, 'rb'))
        if 'package' in t: crates[t['package']['name']] = (os.path.relpath(os.path.dirname(m), root).replace('\\', '/'), set(t.get('dependencies', {})) | {x for y in t.get('target', {}).values() for x in y.get('dependencies', {})} | {v['package'] for v in t.get('dependencies', {}).values() if isinstance(v, dict) and 'package' in v})
    q.stdin.write(f'T\t{root}\n')
    for k, (dir_, on) in crates.items(): q.stdin.write(f"C\t{k}\t{dir_}/src\t{','.join(on & crates.keys())}\n")
    for f in files:
        k = next((k for k, v in sorted(crates.items(), key=lambda x: -len(x[1][0])) if f.startswith(v[0] + '/')), None)
        if not k: continue
        at = os.path.join(root, 'crates', f[7:]).replace('/', '\\'); old = open(at, encoding='utf8', newline='').read(); new = git(p, 'show', f'{c}:{f}').decode('utf8', 'replace')
        # The path the tool builds itself.
        shown = os.path.join(root, crates[k][0] + '/src') + at[len(os.path.join(root, crates[k][0].replace('/', '\\'), 'src')):]
        for t in list(hunks(old, new))[:30]:
            b = os.path.join(d, 'new.txt'); open(b, 'w', encoding='utf8', newline='').write(t); q.stdin.write(f'E\t{k}\t{shown}\t{b}\n'); q.stdin.flush(); r = q.stdout.readline().rstrip('\n').split('\t'); rows.append(r)
            if (show := os.environ.get('COVERAGE_SHOW')) and any(r[0].startswith(x) for x in show.split('|')): print('---', r[0], f, *[l for l in difflib.unified_diff(old.splitlines(), t.splitlines(), n=2, lineterm='') if l[:3] not in ('---', '+++')][:14], sep='\n')
    shutil.rmtree(root, ignore_errors=True)
q.stdin.close(); shutil.rmtree(d, ignore_errors=True)
print(name, len(rows), 'edits'); c = collections.Counter(r[0] for r in rows)
v = collections.Counter(r[0].split(']')[0] + ']' for r in rows); print('the tool today:', ', '.join(f'{k} {100 * n / len(rows):.0f}%' for k, n in v.most_common()))
for k, v in c.most_common(34):
    x = [list(map(int, r[1:])) for r in rows if r[0] == k]; s = [sum(y[i] for y in x) for i in range(len(x[0]))]
    print(f'{v:4} {100 * v / len(rows):4.0f} %  {k:90.90} crates above {s[0]:6}, name it {s[1]:5} (with those between {s[2] if len(s) > 2 else 0:5}), by closure {s[3] if len(s) > 3 else 0:5} ({s[4] if len(s) > 4 else 0:5})')
x = [list(map(int, r[1:])) for r in rows if len(r) > 4 and 'nothing visible' not in r[0]]; print('all visible', len(x), [sum(y[i] for y in x) for i in range(5)])
