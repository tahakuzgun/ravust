"""python reach.py <queries.rs> <state A of the lower crate> <state B> <states of dependents compiled against A ...>
If only the lower crate went from A to B: which dependents had asked for anything that is answered differently now, and which of
their code units lie above such an answer (an upper limit: rustc stops where an answer comes out the same)."""
import collections, os, sys, graph
import numpy as np
N = graph.names(sys.argv[1]); I = {n: i for i, n in enumerate(N)}
ALWAYS = {I[n] for n in ('crate_hash', 'used_crate_source', 'crate_extern_paths', 'extra_filename', 'Null', 'Red', 'SideEffect', 'output_filenames')}
def table(inc, edges=False):
    s = graph.newest(inc) or inc; return graph.load(os.path.join(s, 'dep-graph.bin'), edges)
def d(t): return dict(zip(zip(t[1].tolist(), t[3].view('V16').ravel().tolist()), t[4].view('V16').ravel().tolist()))
a, b = d(table(sys.argv[2])), d(table(sys.argv[3])); changed = {i for i, v in a.items() if b.get(i) != v and i[0] not in ALWAYS}
own = collections.Counter(k[1][:8] for k in a if k[0] == I['hir_owner']).most_common(1)[0][0]
print('lower crate', own.hex(), 'nodes', len(a), len(b), 'changed', len(changed))
CGU = I['CompileCodegenUnit']
for inc in sys.argv[4:]:
    o, k, idx, key, val, lists, raw = table(inc, True); keys = key.view('V16').ravel().tolist(); kinds = k.tolist(); index = idx.tolist()
    mine = [i for i, x in enumerate(keys) if x[:8] == own]; unknown = [i for i in mine if (kinds[i], keys[i]) not in a]
    hit = [i for i, x in enumerate(keys) if (kinds[i], x) in changed]
    # Nodes come in the order they were finished, so what a node asked for stands before it, except in rare batches: repeat until still.
    red = set(index[i] for i in hit); n = -1
    while n != len(red):
        n = len(red)
        for i, (p, c, w) in enumerate(lists):
            if index[i] in red or not c: continue
            for j in range(p, p + c * w, w):
                if int.from_bytes(raw[j:j + w], 'little') in red: red.add(index[i]); break
    cgu = [i for i, x in enumerate(kinds) if x == CGU]; r = sum(index[i] in red for i in cgu)
    print(f'{os.path.basename(inc):34} asked {len(mine):7} about it ({len(unknown)} not to be judged), changed {len(hit):4}, code units {r} of {len(cgu)} above one,', dict(collections.Counter(N[kinds[i]] for i in hit).most_common(6)), flush=True)
