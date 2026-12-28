"""Is a build with the tool the same program? For every edit: build with the tool, take a fingerprint of all machine code,
then force the ordinary way (every dependent recompiled by rustc) in the same folder and compare byte by byte.
python audit.py <project> --random N [--seed S] [--chain edits before a comparison] [--back jumps between the states of the chain]"""
import argparse, glob, hashlib, json, os, random, re, struct, subprocess, sys, time, prepare
WINDOWS = os.name == 'nt'
if WINDOWS: import run
H = os.path.dirname(os.path.abspath(__file__)); TOOL = os.environ.get('RAVUST_EXE') or os.path.join(H, '..', 'target', 'release', 'ravust.exe' if WINDOWS else 'ravust')
def members(d):
    names = b''; o = 8
    while o + 60 <= len(d):
        n = d[o:o + 16].decode().rstrip(); s = int(d[o + 48:o + 58]); b = d[o + 60:o + 60 + s]; o += 60 + s + (s & 1)
        if n == '//': names = b
        elif n != '/': yield (re.split(rb'\0|/\n', names[int(n[1:]):], maxsplit=1)[0].decode() if n[1:].isdigit() else n if WINDOWS else n.rstrip('/')), b
def sections(d):
    """Sections of a program; the debug directory holds a time and an id that differ in every link."""
    pe = struct.unpack_from('<I', d, 60)[0]; n, opt = struct.unpack_from('<H', d, pe + 6)[0], struct.unpack_from('<H', d, pe + 20)[0]; t = pe + 24 + opt; r = {}
    for i in range(n):
        name = d[t + i * 40:t + i * 40 + 8].rstrip(b'\0').decode(); size, _, raw, off = struct.unpack_from('<IIII', d, t + i * 40 + 8)
        r[name] = d[off:off + min(size, raw)]
    return r
OWN_NAME = re.compile(rb'\.[0-9a-z]{4,13}\.rcgu\.o')
def without_checksums(d):
    """An object keeps a checksum of its line tables. They hold the object's own name, so the checksum follows the random word too."""
    if d[:4] == b'\0\0\xff\xff': sym, cnt, size = *struct.unpack_from('<II', d, 48), 20
    else: sym, cnt, size = *struct.unpack_from('<II', d, 8), 18
    d = bytearray(d); i = 0
    # The tool writes a time made of the content into the header, so that the linker can tell changed objects. rustc leaves it empty.
    at = 8 if d[:4] == b'\0\0\xff\xff' else 4; d[at:at + 4] = b'\0' * 4
    while i < cnt:
        o = sym + i * size; aux = d[o + size - 1]
        if aux and d[o + size - 2] == 3 and d[o:o + 8] == b'.debug$S': d[o + size + 8:o + size + 12] = b'\0' * 4
        i += 1 + aux
    return bytes(d)
def without_sources(d):
    """The object without the checksums of its source files, and those checksums. A debugger compares them with the file."""
    n, opt = struct.unpack_from('<H', d, 2)[0], struct.unpack_from('<H', d, 16)[0]; at = 20 + opt; found = set()
    if d[:4] == b'\0\0\xff\xff': n, at = struct.unpack_from('<I', d, 44)[0], 56
    b = bytearray(d)
    for i in range(n):
        h = at + i * 40
        if d[h:h + 8] != b'.debug$S': continue
        size, ptr = struct.unpack_from('<II', d, h + 16); o = ptr + 4; end = ptr + size
        while o + 8 <= end:
            kind, length = struct.unpack_from('<II', d, o); e = o + 8
            if kind == 0xf4:
                while e < o + 8 + length:
                    k = d[e + 4]; found.add(d[e + 6:e + 6 + k].hex()); b[e + 6:e + 6 + k] = b'\0' * k; e += (6 + k + 3) & ~3
            o += 8 + ((length + 3) & ~3)
    return bytes(b), found
OBJECTS = {}
def elf(d):
    """Sections and symbols of an object or a program for Linux: [(name, kind, flags, content, link, info, size of an entry)], [(name, value, section, is it seen outside)]."""
    if d[:6] != b'\x7fELF\x02\x01': sys.exit('not a file for Linux with 64 bits')
    table, = struct.unpack_from('<Q', d, 40); each, n, names = struct.unpack_from('<HHH', d, 58); heads = [struct.unpack_from('<IIQQQQIIQQ', d, table + i * each) for i in range(n)] if n else []
    if table and not n: n = struct.unpack_from('<Q', d, table + 32)[0]; heads = [struct.unpack_from('<IIQQQQIIQQ', d, table + i * each) for i in range(n)]
    if names == 0xffff: names = heads[0][6]
    data = [b'' if h[1] in (0, 8) else d[h[4]:h[4] + h[5]] for h in heads]; text = lambda t, at: t[at:t.index(b'\0', at)].decode('utf8', 'replace')
    parts = [(text(data[names], h[0]), h[1], h[2], h[5] if h[1] == 8 else b, h[6], h[7], h[9]) for h, b in zip(heads, data)]; symbols = []
    for _, kind, _, b, link, _, _ in parts:
        if kind != 2: continue
        more = next((x[3] for x in parts if x[1] == 18), b'')
        for i in range(len(b) // 24):
            name, info, _, sec, value, _ = struct.unpack_from('<IBBHQQ', b, i * 24)
            if sec == 0xffff: sec, = struct.unpack_from('<I', more, i * 4)
            symbols.append((text(data[link], name), value, 0 if sec >= 0xff00 and not more else sec, info >> 4 != 0))
    return parts, symbols
def fingerprint(target, tool):
    r = {}; OBJECTS.clear(); found = 0
    for f in glob.glob(os.path.join(target, 'debug', 'build', '*', '*', 'out', '*.rlib')):
        if not os.path.isdir(os.path.join(target, 'debug', '.ravust', os.path.basename(f)[3:-5])): continue
        found += 1
        for n, b in members(open(f, 'rb').read()):
            if n.startswith('lib.rmeta'): continue
            # rustc puts a random word of the run into the name of every object, and the object repeats its name. One that comes
            # from the incremental cache repeats the word of the run that made it.
            p = n.split('.')
            if p[-2:] == ['rcgu', 'o']: b = OWN_NAME.sub(lambda m: b'.' + b'0' * (len(m[0]) - 8) + b'.rcgu.o', b); b = without_checksums(b) if WINDOWS else b; n = '.'.join(p[:-3])
            if WINDOWS and n.count('.') and p[-1] == 'o':
                b, sources = without_sources(b); r[os.path.basename(f) + ':' + n + ':sources'] = ' '.join(sorted(sources))
            r[os.path.basename(f) + ':' + n] = hashlib.sha256(b).hexdigest(); OBJECTS[os.path.basename(f) + ':' + n] = b
    if not found: sys.exit('no crate is kept, so there is nothing to compare')
    # On Linux rustc makes every program itself, so only the finished ones are looked at.
    for f in [] if WINDOWS else [f for d in ('debug', os.path.join('debug', 'examples')) for f in glob.glob(os.path.join(target, d, '*')) if os.path.isfile(f) and open(f, 'rb').read(4) == b'\x7fELF' and not f.endswith('.so')]:
        s = {p[0]: p[3] for p in elf(open(f, 'rb').read())[0]}
        for n in ('.text', '.rodata', '.eh_frame'): r[os.path.basename(f) + '.exe:' + n] = hashlib.sha256(s.get(n, b'')).hexdigest()
    for f in glob.glob(os.path.join(target, 'debug', '*.exe')) + glob.glob(os.path.join(target, 'debug', 'examples', '*.exe')):
        s = sections(open(f, 'rb').read())
        # What the program was linked from: with the tool its own list, for rustc alone the newest finished folder of the incremental
        # compilation. After going back to an earlier state that folder still belongs to the last state that rustc has seen.
        name = os.path.basename(f)[:-4]; kept = glob.glob(os.path.join(target, 'debug', '.ravust', name.replace('-', '_') + '-*', 'objects')); own = {}
        if tool:
            if len(kept) != 1: sys.exit(f'{len(kept)} folders with objects of {name}')
            for o in glob.glob(os.path.join(kept[0], '*.rcgu.o')):
                part = os.path.basename(o).split('.')
                if len(part) == 5: own[part[1]] = o
        else:
            done = [d for d in glob.glob(os.path.join(target, 'debug', 'incremental', name.replace('-', '_') + '-*', 's-*')) if os.path.isdir(d) and not d.endswith('-working')]
            own = {os.path.basename(o)[:-2]: o for o in glob.glob(os.path.join(max(done, key=os.path.getmtime), '*.o'))} if done else {}
        for unit, o in own.items():
            k = name + ' itself:' + unit; b = open(o, 'rb').read()
            # rustc makes the doors to the allocator anew for every link and does not keep them in the incremental folder.
            if any(n.endswith('___rust_dealloc') for l in Object(b).defined.values() for n, _ in l): continue
            b = without_checksums(OWN_NAME.sub(lambda m: b'.' + b'0' * (len(m[0]) - 8) + b'.rcgu.o', b))
            b, sources = without_sources(b); r[k + ':sources'] = ' '.join(sorted(sources)); r[k] = hashlib.sha256(b).hexdigest(); OBJECTS[k] = b
        for n in ('.text', '.pdata'): r[os.path.basename(f) + ':' + n] = hashlib.sha256(s.get(n, b'')).hexdigest()
    return r
CRATE = re.compile(r'Cs[0-9A-Za-z]*_(\d+)_?(\w+)$')
def without_crate(name):
    i = len(name)
    while (i := name.rfind('Cs', 0, i)) > 2:
        m = CRATE.match(name, i)
        if m and int(m[1]) == len(m[2]): return name[:i]
    return name
PRIVATE = re.compile(r'^(\.L|anon|alloc_|vtable|__unnamed|\.[a-z])')
def generic(name):
    """The name without the crate that compiled it, for an instance of generic code; None for anything else. Such a name has a second
    path behind the first one."""
    if not name.startswith('_R'): return None
    cut = without_crate(name); return cut + '@' if cut != name and len(cut) > 4 and cut[2:].count('Cs') >= 1 else None
class Object:
    """What an object holds: {name: hash of the code or data}. A hash covers the bytes, the names of everything the code refers to, and
    the content of what has no name of its own, down to the last constant."""
    def __init__(o, d):
        if d[:4] == b'\0\0\xff\xff': n, sym, count, head, size = struct.unpack_from('<I', d, 44)[0], *struct.unpack_from('<II', d, 48), 56, 20
        else: n, sym, count, head, size = struct.unpack_from('<H', d, 2)[0], *struct.unpack_from('<II', d, 8), 20 + struct.unpack_from('<H', d, 16)[0], 18
        st = sym + count * size; o.symbols, o.defined, o.lent, o.known = {}, {}, set(), {}; text = lambda at: d[st + at:d.index(b'\0', st + at)].decode('utf8', 'replace'); i = 0
        while i < count:
            p = sym + i * size; z, at = struct.unpack_from('<II', d, p); name = text(at) if z == 0 else d[p:p + 8].rstrip(b'\0').decode('utf8', 'replace')
            value, sec = struct.unpack_from('<Ih' if size == 18 else '<Ii', d, p + 8); named = d[p + size - 2] == 2 and not PRIVATE.match(name)
            g = generic(name) if named else None; o.symbols[i] = (g or name, value, sec, named)
            if named and sec > 0: o.defined.setdefault(sec, []).append((g or name, value))
            elif g: o.lent.add(name)
            i += 1 + d[p + size - 1]
        o.sections = {}
        for i in range(n):
            h = head + i * 40; name = d[h:h + 8].rstrip(b'\0'); name = text(int(name[1:])) if name[:1] == b'/' else name.decode(); length, ptr, rel, _, nrel, _, flags = struct.unpack_from('<IIIIHHI', d, h + 16); first = 0
            if flags & 0x01000000: nrel, first = struct.unpack_from('<I', d, rel)[0], 1
            o.sections[i + 1] = name, d[ptr:ptr + length] if ptr else length, [struct.unpack_from('<IIH', d, rel + j * 10) for j in range(first, nrel)]
    def target(o, k, seen):
        name, value, sec, named = o.symbols[k]
        return name if named or sec <= 0 else f'{o.hash(sec, seen)}+{value}'
    def hash(o, sec, seen=()):
        if sec in seen: return f'above {len(seen) - seen.index(sec)}'
        if sec not in o.known:
            name, data, rel = o.sections[sec]; h = hashlib.sha256(repr((name.split('$')[0], data, [(a, t, o.target(k, (*seen, sec))) for a, k, t in rel])).encode()).hexdigest()
            # A loop looks different from each of its places, so only what was asked for first is remembered.
            if seen: return h
            o.known[sec] = h
        return o.known[sec]
    def owner(o, rel):
        """The function that an entry of the unwinder is about: its first reference leads to the function, by name or by section."""
        if not rel: return ''
        name, _, sec, named = o.symbols[rel[0][1]]
        return name if named or sec not in o.defined else o.defined[sec][0][0]
    def content(o):
        """Names with their hashes, and what only the unwinder or nobody names. Debug information is left to the comparison of bytes."""
        named, loose = {}, []
        for sec, (name, _, rel) in o.sections.items():
            if name.startswith('.debug') or name == '.llvm_addrsig': continue
            if sec in o.defined:
                for n, value in o.defined[sec]: named.setdefault(n, []).append(f'{o.hash(sec)}+{value}')
            # The tables behind it (.xdata) are part of its hash, because it refers to them.
            elif name.startswith('.pdata'): loose.append((o.owner(rel), name.split('$')[0], o.hash(sec)))
        return named, loose
class ElfObject(Object):
    """The same for Linux. All constant texts of an object lie in one section there, so a reference counts by the text it leads to. The table for the
    unwinder is one for the whole object: it is left to the comparison of bytes."""
    def __init__(o, d):
        parts, symbols = elf(d); o.symbols, o.defined, o.lent, o.known, o.sections, o.pooled = {}, {}, set(), {}, {}, {}
        for i, (name, value, sec, seen) in enumerate(symbols):
            named = seen and not PRIVATE.match(name); g = generic(name) if named else None; o.symbols[i] = (g or name, value, sec, named)
            if named and sec > 0: o.defined.setdefault(sec, []).append((g or name, value))
            elif g: o.lent.add(name)
        rel = {}
        for name, kind, _, b, _, info, _ in parts:
            if kind == 4: rel[info] = [struct.unpack_from('<QIIq', b, j * 24) for j in range(len(b) // 24)]
            elif kind == 9: sys.exit('relocations in a form that is not known')
        for i, (name, kind, flags, b, _, _, size) in enumerate(parts):
            if kind not in (0, 2, 3, 4, 17, 18): o.sections[i] = name, b, [(at, k, (t, add)) for at, t, k, add in rel.get(i, [])]
            if flags & 0x10: o.pooled[i] = size if not flags & 0x20 else 0
    def target(o, k, seen):
        (kind, add), (name, value, sec, named) = k[0], o.symbols[k[1]]
        if named or sec <= 0: return f'{name}+{add}'
        if sec not in o.pooled: return f'{o.hash(sec, seen)}+{value + add}'
        # Code counts from the end of the number.
        b, at = o.sections[sec][1], value + add + (4 if kind in (2, 4, 9, 41, 42) else 0); size = o.pooled[sec]
        if size: return repr((b[at // size * size:(at // size + 1) * size], at % size))
        start = b.rfind(b'\0', 0, max(at, 0)) + 1; return repr((b[start:b.find(b'\0', max(at, 0))], at - start))
    def hash(o, sec, seen=()):
        if sec in seen: return f'above {len(seen) - seen.index(sec)}'
        if sec not in o.known:
            name, data, rel = o.sections[sec]; kind = name
            # A function has a section of its own, with its name.
            for p in ('.text', '.rodata', '.data.rel.ro', '.data', '.bss', '.tdata', '.tbss', '.gcc_except_table'):
                if kind.startswith(p + '.'): kind = p; break
            h = hashlib.sha256(repr((kind, data, [(at, t[0], o.target((t, k), (*seen, sec))) for at, k, t in rel])).encode()).hexdigest()
            if seen: return h
            o.known[sec] = h
        return o.known[sec]
    def content(o):
        named = {}
        for sec, (name, _, _) in o.sections.items():
            if name.startswith('.debug') or name in ('.llvm_addrsig', '.eh_frame'): continue
            for n, value in o.defined.get(sec, []): named.setdefault(n, []).append(f'{o.hash(sec)}+{value}')
        return named, []
if not WINDOWS: Object = ElfObject
def content(objects):
    named, loose, lent = {}, [], set()
    for b in objects:
        o = Object(b); n, l = o.content(); loose += l; lent |= o.lent
        for k, v in n.items(): named.setdefault(k, set()).update(v)
    return named, loose, lent
def explain_crate(old, new):
    """What differs between two versions of a crate beyond the places where generic code was compiled. rustc spreads the functions over
    the objects by their number, so one copy more or less moves others: all objects are looked at together. Returns what is not
    explained, the generic functions that only one version holds, and the ones that the versions take from different crates."""
    (x, lx, bx), (y, ly, by) = content(old), content(new); moved = {n for n in x.keys() ^ y.keys() if n.endswith('@')}
    wrong = [f'{n} is another one' for n in x.keys() & y.keys() if not x[n] & y[n]] + [f'{n} only in one' for n in (x.keys() ^ y.keys()) - moved]
    left = lambda l: {q for q in l if q[0] not in moved}
    return wrong + [f'unwinding of {q[0]} differs' for q in left(lx) ^ left(ly)], sorted(moved), sorted(bx ^ by)
OF_RUST = set()
def of_rust():
    """What the libraries of the toolchain define. They stay as they are from build to build, so who takes code from there takes the same."""
    if not OF_RUST and not WINDOWS:
        folder = subprocess.run(['rustc', '--print', 'target-libdir'], env=prepare.env(), capture_output=True, text=True, check=True).stdout.strip()
        for f in glob.glob(os.path.join(folder, '*.rlib')):
            for n, b in members(open(f, 'rb').read()):
                if n.endswith('.o'): OF_RUST.update(name for name, _, sec, seen in elf(b)[1] if seen and sec > 0)
    return OF_RUST
def same_code(names, where):
    """Is a piece of generic code the same in every crate that holds one of these symbols?"""
    found = {}; names = [n for n in names if n not in of_rust()]
    for b in where:
        if not any(n.encode() in b for n in names): continue
        for n, v in Object(b).content()[0].items(): found.setdefault(n, []).append(v)
    return [n for n in {generic(n) for n in names} if n not in found or not set.intersection(*map(set, found[n]))]
def sections_of(d):
    """(name, bytes, relocations) of every section of a small object."""
    n, sym, cnt = struct.unpack_from('<H', d, 2)[0], *struct.unpack_from('<II', d, 8); st = sym + cnt * 18; r = []
    for i in range(n):
        h = 20 + i * 40; name = d[h:h + 8].rstrip(b'\0'); name = d[st + int(name[1:]):].split(b'\0', 1)[0] if name[:1] == b'/' else name
        size, ptr, rel, _, nr = struct.unpack_from('<IIIIH', d, h + 16); r.append((name.decode(), d[ptr:ptr + size], d[rel:rel + nr * 10]))
    return r
def symbols_of(d):
    """Raw names with their section and value, in the order of the table."""
    sym, cnt = struct.unpack_from('<II', d, 8); st = sym + cnt * 18; r = []; i = 0
    while i < cnt:
        o = sym + i * 18; z, a = struct.unpack_from('<II', d, o); raw = d[st + a:].split(b'\0', 1)[0] if z == 0 else d[o:o + 8].rstrip(b'\0')
        r.append((i, raw.decode('utf8', 'replace'), *struct.unpack_from('<IhH', d, o + 8), d[o + 16], d[o + 18:o + 18 * (1 + d[o + 17])].hex())); i += 1 + d[o + 17]
    return r
def where(a, b):
    """The first differing bytes of every section that differs."""
    r = [('symbol', p, q) for p, q in zip(symbols_of(a), symbols_of(b)) if p != q][:8]
    x, y = sections_of(a), sections_of(b); r += [] if len(x) == len(y) else [f'{len(x)} and {len(y)} sections']
    for p, q in zip(x, y):
        if p == q: continue
        at = next((i for i in range(min(len(p[1]), len(q[1]))) if p[1][i] != q[1][i]), min(len(p[1]), len(q[1])))
        r.append((p[0], q[0], len(p[1]), len(q[1]), sum(i != j for i, j in zip(p[1], q[1])), p[1][max(0, at - 40):at + 40], q[1][max(0, at - 40):at + 40], 'relocations ' + ('same' if p[2] == q[2] else 'differ')))
    return r
FN = re.compile(r'^( *)(pub(?:\([^)]*\))? )?((?:const |async |unsafe )*)fn \w+[^;{}]*\{[ \t]*\r?$', re.M)
def random_edit(root, rnd):
    files = [f for f in subprocess.run(['git', 'ls-files', 'crates/*/src/*.rs'], cwd=root, capture_output=True, text=True).stdout.split() if '/tests' not in f]
    while True:
        f = os.path.join(root, rnd.choice(files)); s = open(f, encoding='utf8', newline='').read(); m = list(FN.finditer(s))
        m = [x for x in m if 'const ' not in x.group(3)]
        if not m: continue
        x = rnd.choice(m); at = x.end(); n = rnd.randrange(1000, 99999)
        new = rnd.choice([f' let probe = {n}usize; std::hint::black_box(probe);', f' let probe: Vec<u{rnd.choice([8, 16, 32])}> = vec![{n % 200}]; std::hint::black_box(&probe);',
                          f'\n    // {n}\n    std::hint::black_box({n}usize);', f' if std::hint::black_box({n}usize) == 3 {{ panic!("probe {n}"); }}'])
        return f, s, s[:at] + new + s[at:]
def main():
    p = argparse.ArgumentParser(); p.add_argument('project'); p.add_argument('--random', type=int, default=0); p.add_argument('--seed', type=int, default=1); p.add_argument('--target'); p.add_argument('--skip', type=int, default=0, help='comparisons to pass over, with the same edits left for the rest'); p.add_argument('--chain', type=int, default=1, help='edits built one after another with the tool before the one comparison'); p.add_argument('--unshared', action='store_true', help='without generic code shared between crates, so that both ways must give the same bytes')
    p.add_argument('--back', type=int, default=0, help='after the edits, so many jumps to a state that was built before, as with branches'); p.add_argument('--logs', action='store_true', help='what the tool did in every build, in results/raw'); a = p.parse_args(); root = os.path.join(H, 'projects', a.project); target = os.path.join(H, 'target', a.target or a.project + '-r'); log = os.path.join(H, 'results', 'raw', f'audit-{a.project}')
    rnd = random.Random(a.seed); counts = {}; bad = 0
    def build(off):
        e = prepare.env({'CARGO_TARGET_DIR': target, 'RUSTC_WRAPPER': TOOL, 'RAVUST_LOG': log + '.ravust', 'RAVUST_NO_INPLACE': '1'} | ({'RAVUST_OFF': '1'} if off else {}) | ({'RUSTC_BOOTSTRAP': '1', 'RUSTFLAGS': '-Zshare-generics=n'} if a.unshared else {}))
        if os.path.exists(log + '.ravust'): os.remove(log + '.ravust')
        if WINDOWS: c = run.run(['cargo', *prepare.P[a.project]], root, e, log + '.log')
        else:
            begun = time.time()
            with open(log + '.log', 'wb') as out: c = subprocess.run(['cargo', *prepare.P[a.project]], cwd=root, env=e, stdout=out, stderr=out).returncode, time.time() - begun
        if a.logs and os.path.exists(log + '.ravust'): counts['builds'] = counts.get('builds', 0) + 1; open(log + '.steps', 'a', encoding='utf8').write(f"== build {counts['builds']}{' without the tool' if off else ''}\n" + open(log + '.ravust', encoding='utf8').read())
        return c[0], c[1], open(log + '.ravust', encoding='utf8').read().splitlines() if os.path.exists(log + '.ravust') else []
    if build(False)[0]: sys.exit('first build failed, see ' + log + '.log')
    since = set()  # files that were written since rustc alone has built
    for i in range(a.random):
        if i < a.skip:
            back = {}
            for _ in range(a.chain):
                f, old, new = random_edit(root, rnd); back.setdefault(f, old); open(f, 'w', encoding='utf8', newline='').write(new)
            for f, old in back.items(): open(f, 'w', encoding='utf8', newline='').write(old)
            continue
        saved = {}; rel = []; kept = []; cut = None; lines = []; wall = 0; failed = False; states = [{}]; at = 0
        try:
            for _ in range(a.chain):
                f, old, new = random_edit(root, rnd); since.add(f)
                open(f, 'w', encoding='utf8', newline='').write(new); code, w, now = build(False)
                if code:
                    # The edit is wrong only if rustc alone says so too.
                    keep = f"{log}-failed-{i}-{counts.get('FAILED WITH THE TOOL ONLY', 0)}"; text = open(log + '.log', encoding='utf8', errors='replace').read()
                    if build(True)[0]:
                        k = 'does not compile'; print('    does not compile', os.path.relpath(f, root), [l for l in open(log + '.log', encoding='utf8', errors='replace').read().splitlines() if l.startswith('error') or 'os error' in l][:4], flush=True)
                    else:
                        k = 'FAILED WITH THE TOOL ONLY'; bad += 1; open(keep + '.log', 'w', encoding='utf8').write(text + '\n' + '\n'.join(now)); print('    FAILED WITH THE TOOL ONLY', os.path.relpath(f, root), keep, [l for l in text.splitlines() if l.startswith('error') or 'caused by' in l.lower()][:4], flush=True)
                    counts[k] = counts.get(k, 0) + 1; open(f, 'w', encoding='utf8', newline='').write(old); failed = True; continue
                failed = False; saved.setdefault(f, old); states.append({**states[-1], f: new}); at = len(states) - 1; rel.append(os.path.relpath(f, root)); wall += w; lines += now
                kept += [l for l in now if l.endswith(': kept') or l.endswith('linked again')]; here = next((l for l in now if 'interface kept' in l or 'crates use it' in l), None); cut = cut or here
                counts['edits built'] = counts.get('edits built', 0) + 1; counts['edits cut off'] = counts.get('edits cut off', 0) + bool(here)
            # An edit that failed was taken back; the tool has not seen that yet.
            if failed and build(False)[0]: counts['FAILED WITH THE TOOL ONLY'] = counts.get('FAILED WITH THE TOOL ONLY', 0) + 1; bad += 1; print('    FAILED after an edit was taken back'); continue
            if not rel: continue
            for _ in range(a.back):
                at = rnd.choice([n for n in range(len(states)) if n != at])
                for f, old in saved.items():
                    text = states[at].get(f, old)
                    if open(f, encoding='utf8', newline='').read() != text: open(f, 'w', encoding='utf8', newline='').write(text)
                code, w, now = build(False); wall += w; lines += now; rel.append(f'-> {at}'); back = sum(': back' in l for l in now)
                counts['jumps'] = counts.get('jumps', 0) + 1; counts['crates put back'] = counts.get('crates put back', 0) + back; counts['jumps with rustc'] = counts.get('jumps with rustc', 0) + any('compiled' in l for l in now)
                if code: counts['FAILED WITH THE TOOL ONLY'] = counts.get('FAILED WITH THE TOOL ONLY', 0) + 1; bad += 1; failed = True; print('    FAILED after a jump', rel, flush=True); break
            if failed and a.back: continue
            one = fingerprint(target, True); before = dict(OBJECTS)
            # Also the files of the edit before, which were put back: the tool may have put their crates back as well. If this edit is in a file that is not built, rustc would do nothing here, and its
            # folder would still hold the objects of the edit before.
            for f in since: os.utime(f)
            code, plain, _ = build(True)
            if code: print('PLAIN BUILD FAILED', rel); bad += 1; continue
            since = set(saved)
            two = fingerprint(target, False); diff = sorted(k for k in one.keys() | two.keys() if one.get(k) != two.get(k))
            old_sources = [d for d in diff if d.endswith(':sources') and d in one and d in two]; diff = [d for d in diff if not d.endswith(':sources')]
            if old_sources: counts['objects with the checksum of an older source'] = counts.get('objects with the checksum of an older source', 0) + len(old_sources)
            counts['comparisons'] = counts.get('comparisons', 0) + 1; word = 'same'
            if diff:
                # A program differs when its libraries do; alone it needs an explanation of its own.
                word = 'shared'; crates = sorted({d.split(':')[0] for d in diff if '.exe:' not in d})
                if not crates: word = 'DIFFERENT'
                for c in crates:
                    of = lambda all: [o for k, o in all.items() if k.split(':')[0] == c]; wrong, moved, lent = explain_crate(of(before), of(OBJECTS))
                    # Another provider is fine when its code is the same, in the build with the tool and in the ordinary one.
                    wrong += [f'{n} is not the same code where it is taken from' for n in same_code(lent, [*before.values(), *OBJECTS.values()])] if lent else []
                    print(f'    {c}: {len(moved)} generic functions held by another crate {[m[:90] for m in moved[:3]]}; {len(lent)} taken from another crate {[m[:120] for m in lent[:4]]}; not explained: {wrong[:4]}')
                    if wrong or not (moved or lent):
                        word = 'DIFFERENT'; keep = os.path.join(H, 'results', 'raw', f'different-{a.project}-{a.seed}-{i}'); os.makedirs(keep, exist_ok=True)
                        for tag, all in (('tool', before), ('plain', OBJECTS)):
                            for k, o in all.items():
                                if k.split(':')[0] == c: open(os.path.join(keep, f"{re.sub('[^0-9A-Za-z_.-]', '_', k)[-90:]}.{tag}.o"), 'wb').write(o)
                counts[word] = counts.get(word, 0) + 1; bad += word == 'DIFFERENT'
            print(f"{i:3} {word:9} {len(old_sources):2} old checksums {wall:6.1f} s / {plain:6.1f} s  kept {len(kept):2}  {(cut or next((l for l in lines if 'with' not in l and 'kept' not in l), ''))[:110]}  {' '.join(rel)}", flush=True)
        finally:
            for f, old in saved.items(): open(f, 'w', encoding='utf8', newline='').write(old)
    print('edits', counts, 'different programs', bad)
    build(False)
if __name__ == "__main__": main()
