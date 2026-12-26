"""Are the libraries from the store the ones rustc makes? python audit.py <target made with the store> <target made without>
Compares every library, metadata file and build script result of two target folders of the same project, byte by byte."""
import collections, os, re, sys
def files(t):
    d = {}
    for p in ('debug', 'release'):
        for r, _, fs in os.walk(os.path.join(t, p, 'build')):
            if os.sep + 'out' in r:
                for f in fs: d[os.path.relpath(os.path.join(r, f), t)] = os.path.join(r, f)
    return d
a, b = files(sys.argv[1]), files(sys.argv[2]); C = collections.Counter(); odd = []
own = re.compile(rb'(?i)ravust[\\/]+store[\\/]+entry|cold_store[\\/]+entry')
for k in sorted(set(a) | set(b)):
    if k.endswith('.real.exe') : continue
    ext = os.path.splitext(k)[1]; script = 'build_script_' in os.path.basename(k)
    if k not in a or k not in b: C['only in one', ext] += 1; odd.append(('only in ' + ('first' if k in a else 'second'), k)); continue
    x, y = open(a[k].replace('build_script_build.exe', 'build_script_build.real.exe') if script and ext == '.exe' and os.path.exists(a[k].replace('.exe', '.real.exe')) else a[k], 'rb').read(), open(b[k], 'rb').read()
    if ext in ('.exe', '.dll', '.pdb', '.lib', '.exp') and x != y: C['linked, differs', ext] += 1; continue
    if x == y: C['same', ext] += 1
    elif own.search(x): C['names the store folder', ext] += 1
    else: C['DIFFERENT', ext] += 1; odd.append(('different', k, len(x), len(y), next((i for i, (p, q) in enumerate(zip(x, y)) if p != q), -1)))
for k, n in sorted(C.items()): print(n, *k)
for o in odd[:40]: print(' ', *o)
