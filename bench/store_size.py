"""What fills a store: python store_size.py <store>
By kind of file: how many, size, size on disk, how much of it is there twice (same content), and what zstd -3 (if the module is there) would make of it."""
import collections, ctypes, hashlib, os, sys
try: import zstandard
except ImportError: zstandard = None
root = sys.argv[1]; seen = set(); rows = collections.defaultdict(lambda: [0] * 6); files = set()
high = ctypes.c_ulong(); size_on_disk = ctypes.windll.kernel32.GetCompressedFileSizeW; size_on_disk.restype = ctypes.c_ulong
for d, _, names in os.walk(root):
    for n in names:
        p = os.path.join(d, n); s = os.stat(p)
        if s.st_ino in files: continue
        files.add(s.st_ino)
        stem, ext = os.path.splitext(n); kind = 'index' if os.sep + 'index' + os.sep in p else ext if ext in ('.rlib', '.rmeta', '.dll', '.exe', '.pdb', '.lib', '.a', '.o', '.obj', '.d', '.exp') else n if n in ('contents', 'how.json', 'facts.json', 'stderr', 'stdout', 'shared') else 'script output' if os.path.join('a', 'b', 'c', 'out') in p else 'other'
        data = open(p, 'rb').read(); h = hashlib.blake2b(data).digest(); r = rows[kind]
        r[0] += 1; r[1] += len(data); r[2] += size_on_disk('\\\\?\\' + os.path.abspath(p), ctypes.byref(high)) + (high.value << 32)
        if h in seen: r[3] += len(data)
        seen.add(h)
        if zstandard: r[4] += len(zstandard.compress(data, 3))
print(f'{"kind":14}{"files":>8}{"MB":>9}{"on disk":>9}{"twice":>8}{"zstd -3":>9}')
total = [sum(r[i] for r in rows.values()) for i in range(6)]
for k, r in sorted(rows.items(), key=lambda x: -x[1][1]) + [('all', total)]: print(f'{k:14}{r[0]:8}' + ''.join(f'{r[i] / 1e6:{w}.1f}' for i, w in ((1, 9), (2, 9), (3, 8), (4, 9))))
