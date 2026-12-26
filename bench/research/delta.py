"""python delta.py <older library> <newer library>: the newer one alone, and as a difference to the older one.
The difference is what a stream over both files grows by when the second one is added (long distance matching, as `zstd --patch-from`)."""
import re, sys, time, zstandard as z
a, b = (open(p, 'rb').read() for p in sys.argv[1:3]); M = 1 << 20
def members(d):
    i = 8; out = []
    while i < len(d): n = d[i:i + 16].rstrip(); s = int(d[i + 48:i + 58]); out.append((n, d[i + 60:i + 60 + s])); i += 60 + s + (s & 1)
    return out
# rustc draws a word for every run and writes it into the names of the objects.
plain = lambda x: re.sub(rb'\.[0-9a-z]{7}(?=[.-](?:rcgu|cgu))', b'.0000000', x)
ma, mb = members(a), members(b); have = {plain(x) for _, x in ma}
print(f'{len(a) / M:.1f} MB -> {len(b) / M:.1f} MB, {len(mb)} members, the same but for the random word: {sum(plain(x) in have for _, x in mb)} ({sum(len(x) for _, x in mb if plain(x) in have) / M:.1f} MB)')
for level in (1, 3, 9):
    p = z.ZstdCompressionParameters.from_level(level, window_log=29, enable_ldm=True, ldm_hash_log=22); c = z.ZstdCompressor(compression_params=p)
    def size(d): t = time.process_time(); n = len(c.compress(d)); return n, time.process_time() - t
    (na, _), (nb, tb), (ab, tab) = size(a), size(b), size(a + b)
    print(f'  level {level}: alone {nb / M:6.2f} MB ({tb:.1f} s), difference {(ab - na) / M:6.2f} MB ({tab:.1f} s for both)', flush=True)
