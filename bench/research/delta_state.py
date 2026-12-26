"""python delta_state.py <state A> <state B>: rustc's incremental state of one version, and of a second one as a difference."""
import glob, os, sys, time, zstandard as z, graph
M = 1 << 20
def read(d, what): return b''.join(open(f, 'rb').read() for f in sorted(glob.glob(os.path.join(graph.newest(d), what))))
c = lambda: z.ZstdCompressor(compression_params=z.ZstdCompressionParameters.from_level(1, window_log=30, enable_ldm=True, ldm_hash_log=23))
for what in ('dep-graph.bin', 'query-cache.bin', '*.o', '*.bc', 'metadata.rmeta'):
    a, b = read(sys.argv[1], what), read(sys.argv[2], what)
    if not b: continue
    t = time.process_time(); ab = len(c().compress(a + b)); t = time.process_time() - t
    print(f'{what:16} {len(b) / M:7.1f} MB, alone {len(c().compress(b)) / M:6.1f}, difference {(ab - len(c().compress(a))) / M:6.1f}  ({t:.1f} s for both)', flush=True)
