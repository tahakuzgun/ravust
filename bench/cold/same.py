"""Is a program from kept crates the one rustc makes? python same.py <target made from the store> <target made without the tool>
Both must have been built in the same folder (move the first one away before the second build). Every object of every library and every
byte of data in it is compared: first the bytes, without the random word of the run; where they differ, function by function, so that
only the lender of a generic function may be another one. The programs are compared by section."""
import collections, os, sys, time
H = os.path.dirname(os.path.abspath(__file__)); sys.path.insert(0, os.path.dirname(H)); import audit
def files(t, ends): return {os.path.relpath(os.path.join(r, f), t): os.path.join(r, f) for r, _, fs in os.walk(os.path.join(t, 'debug', 'build')) if os.sep + 'out' in r for f in fs if f.endswith(ends)}
def parts(f):
    r = {}
    for n, b in audit.members(open(f, 'rb').read()):
        p = n.split('.')
        if n.startswith('lib.rmeta'): r[n] = b; continue
        if p[-2:] == ['rcgu', 'o']: n = '.'.join(p[:-3]) + '.o'
        b = audit.OWN_NAME.sub(lambda m: b'.' + b'0' * (len(m[0]) - 8) + b'.rcgu.o', b)
        try: b = audit.without_checksums(b)
        except Exception: pass
        r[n] = b
    return r
def plain(objects):
    """Code and data with the names they refer to, in rustc's order; without debug information."""
    r = []
    for b in objects:
        o = audit.Object(b); far = lambda k: o.symbols[k][0] if o.symbols[k][3] or o.symbols[k][2] <= 0 else (o.sections[o.symbols[k][2]][0], o.symbols[k][1:3])
        r.append(([(n, d, [(at, t, far(k)) for at, k, t in rel]) for n, d, rel in o.sections.values() if not n.startswith('.debug') and n != '.llvm_addrsig'], [v for v in o.symbols.values() if not v[0].startswith('.debug')]))
    return r
def compare(k):
    x, y = parts(a[k]), parts(b[k]); objects = lambda d: [v for n, v in sorted(d.items()) if n.endswith('.o')]
    if x == y: return k, 'the same bytes', [], ()
    code = lambda d: {n: v for n, v in d.items() if not n.startswith('lib.rmeta')}
    if code(x) == code(y): return k, 'same objects, other notes for the compiler', [], ()
    other = [n for n in code(x).keys() ^ code(y).keys()] + [n for n in code(x).keys() & code(y).keys() if not n.endswith('.o') and x[n] != y[n]]
    try:
        if not other and plain(objects(x)) == plain(objects(y)): return k, 'same code and data, other debug notes', [], ()
        wrong, moved, lent = audit.explain_crate(objects(x), objects(y))
    except Exception as e: wrong, moved, lent = [f'cannot be read: {e!r}'], [], []
    wrong += [n for n in other if not n.endswith('.o')]
    return (k, 'DIFFERENT', wrong, ()) if wrong else (k, 'same code, a generic function from another lender', moved, lent) if moved or lent else (k, 'same code and data, in other objects or order', [], ())
one, two = sys.argv[1:3]; a, b = files(one, '.rlib'), files(two, '.rlib')
if __name__ == '__main__':
    import multiprocessing
    C = collections.Counter(); bad = 0; everything = [], []; lenders = {}; t = time.time()
    for k in sorted(a.keys() ^ b.keys()): print('only in', 'the first' if k in a else 'the second', k); bad += 1
    both = sorted(a.keys() & b.keys(), key=lambda k: -os.path.getsize(a[k]))
    for k in both: everything[0].append((k, a[k])); everything[1].append((k, b[k]))
    with multiprocessing.Pool(10) as pool:
        for k, word, more, lent in pool.imap_unordered(compare, both):
            C[word] += 1
            if word == 'DIFFERENT': bad += 1; print(word, k, more[:5], flush=True)
            elif more or lent: lenders[k] = more, lent; print('lender', os.path.basename(k), len(more), 'held elsewhere,', len(lent), 'taken elsewhere', [n[:110] for n in [*more, *lent][:2]], flush=True)
    # A function from another lender must be the same function there.
    names = {n for _, lent in lenders.values() for n in lent}
    if names:
        held = [v for all in everything for _, f in all for n, v in parts(f).items() if n.endswith('.o') and not n.startswith('lib.rmeta') and any(m.encode() in v for m in names)]
        wrong = audit.same_code(names, held); bad += len(wrong); print(len(names), 'names taken elsewhere, not the same code:', wrong[:5])
    for f in [f for f in os.listdir(os.path.join(one, 'debug')) if f.endswith('.exe')]:
        s, u = (audit.sections(open(os.path.join(t, 'debug', f), 'rb').read()) for t in (one, two)); print(f, {n: 'same' if s.get(n) == u.get(n) else (len(s.get(n, b'')), len(u.get(n, b''))) for n in s.keys() | u.keys()})
    print(dict(C), 'unexplained:', bad, f'{time.time() - t:.0f} s'); sys.exit(bool(bad))
