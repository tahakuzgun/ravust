"""Reads rustc's own record of a compilation (`dep-graph.bin`, release 1.100): every question it asked, about which item, and a
fingerprint of the answer. Layout: `rustc_middle/src/dep_graph/serialized.rs`."""
import glob, os, re, struct
import numpy as np
KINDS_BITS = 9
def names(queries_rs):
    t = open(queries_rs, encoding='utf8').read()
    q = re.findall(r'^    query (\w+)', t, re.M); n = re.findall(r'^    non_query (\w+)', t, re.M)
    return n + q
def newest(inc):
    s = [d for d in glob.glob(os.path.join(inc, 's-*')) if os.path.isfile(os.path.join(d, 'dep-graph.bin'))]
    return max(s, key=os.path.getmtime) if s else None
def load(file, edges=False):
    """(hash of the options, kinds, keys, values, edges by node or None). Keys and values are 16 bytes each."""
    b = open(file, 'rb').read(); p = 7 + b[6]; options = b[p:p + 8]; p += 8
    assert b.endswith(b'rust-end-file'); top, count, _ = struct.unpack('<3Q', b[-37:-13])
    kinds = np.zeros(count, np.uint16); index = np.zeros(count, np.uint32); at = np.zeros(count, np.int64); lists = [] if edges else None
    unpack = struct.Struct('<HI').unpack_from; KB = KINDS_BITS; km = (1 << KB) - 1; shift = KB + 2
    for i in range(count):
        head, idx = unpack(b, p); kinds[i] = head & km; index[i] = idx; at[i] = p + 6; w = ((head >> KB) & 3) + 1; n = head >> shift; p += 38
        if n: n -= 1
        else:
            n = s = 0
            while True:
                c = b[p]; p += 1; n |= (c & 127) << s; s += 7
                if c < 128: break
        if edges: lists.append((p, n, w))
        p += n * w
    raw = np.frombuffer(b, np.uint8); rows = raw[at[:, None] + np.arange(32)]
    return options, kinds, index, rows[:, :16].copy(), rows[:, 16:].copy(), lists, b

