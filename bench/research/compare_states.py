"""python compare_states.py <queries.rs> <state A of the lower crate> <state B> [states of dependents of A ...]
Which answers about the lower crate differ between two versions, and how many of those a dependent had asked for."""
import collections, os, sys, graph
import numpy as np
N = graph.names(sys.argv[1]); I = {n: i for i, n in enumerate(N)}
def table(inc):
    s = graph.newest(inc) or inc; o, k, _, key, val, _, _ = graph.load(os.path.join(s, 'dep-graph.bin'))
    ks = key.copy().view('V16').ravel(); vs = val.copy().view('V16').ravel()
    return o, k, ks, vs
def ident(k, ks): return [(int(a), b) for a, b in zip(k.tolist(), ks.tolist())]
oa, ka, xa, va = table(sys.argv[2]); ob, kb, xb, vb = table(sys.argv[3])
A = dict(zip(ident(ka, xa), va.tolist())); B = dict(zip(ident(kb, xb), vb.tolist()))
print('options', oa.hex(), ob.hex(), 'nodes', len(A), len(B)); changed = {i for i, v in A.items() if B.get(i) != v}
gone = sum(i not in B for i in changed); print(f'of A: {len(changed)} differ, {gone} of them are not in B')
c, t = collections.Counter(i[0] for i in changed if i in B), collections.Counter(i[0] for i in A)
for k, n in c.most_common(28): print(f'   {N[k]:42} {n:8} of {t[k]}')
for d in sys.argv[4:]:
    _, k, x, v = table(d); K = dict(zip(ident(k, x), v.tolist())); shared = {i for i in K if i in A}
    odd = [i for i in shared if K[i] != A[i]]; hit = [i for i in shared if i in changed]
    print(os.path.basename(d), len(K), 'nodes, about things A knows', len(shared), 'other answer than A gave itself', len(odd), 'changed in B', len(hit), collections.Counter(N[i[0]] for i in hit).most_common(14))
    print('    other answer:', collections.Counter(N[i[0]] for i in odd).most_common(10))
