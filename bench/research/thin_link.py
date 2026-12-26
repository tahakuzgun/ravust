"""python thin_link.py <output of --print link-args> <work folder> base|thin|full [own=<text in the path of a library that is the project's own>]...
By hand, not part of the tool: everything a program takes from packages is linked once into an image of its own at a fixed address, and the
program is linked from the project's own objects against the addresses of that image. Same object files as ever, no list of exported names.
The objects have to be there: `cargo rustc -- -C save-temps --print link-args > link.txt`. Only rust-lld makes the second step right; Microsoft's
linker takes the fixed addresses and writes a program that crashes."""
import json, os, re, struct, subprocess, sys, time
line = open(sys.argv[1], encoding='utf8').read(); a = [json.loads(x) if x[0] == '"' else x for x in re.findall(r'"(?:[^"\\]|\\.)*"|\S+', line)]; W = sys.argv[2]; what = sys.argv[3]; mine = [x[4:] for x in sys.argv[4:] if x.startswith('own=')]
os.makedirs(W, exist_ok=True); w = lambda n: os.path.join(W, n)
LINK, rest = a[0], a[1:]; BASE, EXE = 0x20000000, 0x10000000
vc = LINK.split('\\bin\\')[0]; kit = r'C:\Program Files (x86)\Windows Kits\10\Lib'; v = sorted(os.listdir(kit))[-1]
env = dict(os.environ, LIB=';'.join([vc + r'\lib\x64', rf'{kit}\{v}\ucrt\x64', rf'{kit}\{v}\um\x64']))
lld = os.environ.get('LLD') or subprocess.run(['rustc', '+' + os.environ.get('CHAIN', '1.101.0'), '--print', 'sysroot'], capture_output=True, text=True).stdout.strip() + r'\lib\rustlib\x86_64-pc-windows-msvc\bin\rust-lld.exe'
def coff(d):
    """(names defined for others, names wanted) of one object"""
    big = d[:4] == b'\0\0\xff\xff'
    if big: ptr, n = struct.unpack_from('<II', d, 48); size, f = 20, '<IiHBB'
    else: ptr, n = struct.unpack_from('<II', d, 8); size, f = 18, '<IhHBB'
    text = ptr + n * size; i = 0; de, un = set(), set()
    while i < n:
        o = ptr + i * size; name = d[o:o + 8]; val, sec, _, cls, aux = struct.unpack_from(f, d, o + 8); i += 1 + aux
        if cls not in (2, 105): continue
        if name[:4] == b'\0\0\0\0': p = text + struct.unpack_from('<I', name, 4)[0]; name = d[p:d.index(b'\0', p)]
        else: name = name.rstrip(b'\0')
        (un if sec == 0 and val == 0 else de).add(name.decode())
    return de, un
ORDINARY = re.compile(r'^(\.text|\.textbss|\.rdata|\.data|\.bss|\.pdata|\.xdata|\.idata|\.didat|\.edata|\.tls|\.CRT|\.00cfg|\.fptable|_RDATA|\.rsrc|\.reloc|\.gfids|\.giats|\.gljmp|\.msvcjmc|\.gxfg|\.retplne|\.voltbl|\.debug|\.drectve|\.llvm|\.chks64|\.rmeta|\.rmeta-link)(\$|$|\.)')
# Twice in every program and harmless: constants whose name is their value, and the type of a panic, which Windows compares by its name.
TWICE = re.compile(r'^__(real|xmm|ymm|zmm)@[0-9a-f]+$|___rust_panic_type_info$')
def sections(d):
    """Section names of one object that are not what every program has: a table that is collected there would be cut in two."""
    big = d[:4] == b'\0\0\xff\xff'; n, ptr, ns, o, size = (struct.unpack_from('<I', d, 44)[0], *struct.unpack_from('<II', d, 48), 56, 20) if big else (struct.unpack_from('<H', d, 2)[0], *struct.unpack_from('<II', d, 8), 20, 18)
    text = ptr + ns * size; out = set()
    for i in range(n):
        s = d[o + 40 * i:o + 40 * i + 8].rstrip(b'\0')
        if s[:1] == b'/': q = text + int(s[1:]); s = d[q:d.index(b'\0', q)]
        s = s.decode('utf8', 'replace')
        if not ORDINARY.match(s): out.add(s)
    return out
def members(p):
    d = open(p, 'rb').read()
    if d[:8] != b'!<arch>\n': yield p, d; return
    o = 8
    while o + 60 <= len(d):
        n, s = d[o:o + 16].rstrip(), int(d[o + 48:o + 58]); b = d[o + 60:o + 60 + s]; o += 60 + s + (s & 1)
        if n in (b'/', b'//') or b[:4] == b'\0\0\xff\xff' and b[4:6] == b'\0\0' or b[:2] not in (b'\x64\x86', b'\0\0'): continue
        yield p, b
is_own = lambda x: x.lower().endswith('.o') or x.endswith('.rlib') and any(m.replace('\\', '/') in x.replace('\\', '/') for m in mine)
# `symbols.o` is rustc's own: it asks for what packages register at the start and nobody names.
objs = [x for x in rest if x.endswith('.o') and os.path.exists(x)]; ownlib = [x for x in rest if x.endswith('.rlib') and is_own(x)]; packs = [x for x in rest if x.endswith('.rlib') and not is_own(x)]
sys_libs = [f'/LIBPATH:"{x[9:]}"' for x in rest if x.upper().startswith('/LIBPATH:')] + [f'"{x}"' if x.endswith('.lib') else x for x in rest if x.endswith('.lib') or x.lower().startswith('/defaultlib')]
t0 = time.perf_counter(); de, un, shim, odd = set(), set(), [], set()
for x in objs + ownlib:
    for p, d in members(x):
        s = coff(d)
        if x in objs and any('___rust_alloc' in n for n in s[0]): shim.append(x)
        de |= s[0]; un |= s[1]; odd |= sections(d)
objs = [x for x in objs if x not in shim]; sd = set()
for x in shim: sd |= coff(open(x, 'rb').read())[0]
CRT = re.compile(r'^(_tls_index|_tls_used|_fltused|main|mainCRTStartup|__CxxFrameHandler\d|_CxxThrowException|__chkstk|__security_\w+|__ImageBase|__C_specific_handler|_load_config_used)$')
want = sorted(n for n in (un - (de - sd)) if not CRT.match(n)); print(f'{len(objs)} own objects, {len(ownlib)} own libraries, {len(packs)} packages, {len(want)} names wanted, shim {len(shim)}; read in {time.perf_counter() - t0:.2f} s')
if odd: print('REFUSED: own objects with sections of their own:', sorted(odd)[:8])
def processor(h):
    import ctypes; f = [ctypes.c_uint64() for _ in range(4)]; ctypes.windll.kernel32.GetProcessTimes(ctypes.c_void_p(int(h)), *[ctypes.byref(x) for x in f]); return (f[2].value + f[3].value) / 1e7
def run(cmd, label):
    t = time.perf_counter(); r = subprocess.Popen(cmd, stdout=subprocess.PIPE, stderr=subprocess.PIPE, env=env); r.stdout, r.stderr = r.communicate(); s = time.perf_counter() - t; cpu = processor(r._handle)
    out = (r.stdout + r.stderr).decode('utf8', 'replace'); print(f'{label}: {s:.2f} s, {cpu:.2f} processor seconds, code {r.returncode}'); print('\n'.join(l[:300] for l in out.splitlines()[:25])); return r.returncode
if what == 'full':
    r = [f'"{x}"' if not x.startswith('/') else x for x in rest if not x.startswith(('/MANIFEST', '/OUT:', '/WX')) and x != '/DEBUG' and (not x.endswith('symbols.o') or os.path.exists(x))]
    for label, cmd, more in [('whole program, link.exe', [LINK], ['/DEBUG']), ('whole program, link.exe, no .pdb', [LINK], ['/DEBUG:NONE']), ('whole program, rust-lld', [lld, '-flavor', 'link'], ['/DEBUG']), ('whole program, rust-lld, no .pdb', [lld, '-flavor', 'link'], [])]:
        open(w('full.rsp'), 'w').write('\n'.join([f'/OUT:"{w("full.exe")}"'] + more + r))
        for _ in range(2): run(cmd + ['@' + w('full.rsp')], label)
    sys.exit(0)
if what == 'base':
    have = set()
    for x in packs:
        for p, d in members(x): have |= coff(d)[0]
    open(w('base.rsp'), 'w').write('\n'.join(['/NOLOGO', '/DLL', f'/OUT:"{w("packages.dll")}"', f'/IMPLIB:"{w("packages.lib")}"', f'/MAP:"{w("base.map")}"', f'/BASE:0x{BASE:X}', '/FIXED', '/DYNAMICBASE:NO', '/HIGHENTROPYVA:NO', '/OPT:NOREF,NOICF', *([] if os.environ.get('LIGHT') else ['/DEBUG', '/PDBALTPATH:%_PDB%']), '/INCREMENTAL:NO', '/IGNORE:4281']
        + [f'"{x}"' for x in shim + packs] + ([f'/WHOLEARCHIVE:"{x}"' for x in packs if 'compiler_builtins' not in x] if os.environ.get('WHOLE') else []) + sys_libs + [f'/INCLUDE:"{n}"' for n in want if n in have or n in sd] + ['/EXPORT:ravust_here=' + next(n for n in want if n in have and '4core' in n)]))
    sys.exit(run(([lld, '-flavor', 'link'] if os.environ.get('BASE_BY') == 'lld' else [LINK]) + ['@' + w('base.rsp')], 'packages image'))
t = time.perf_counter(); at = {}
for l in open(w('base.map'), encoding='utf8', errors='replace'):
    m = re.match(r'\s+[0-9a-f]{4}:[0-9a-f]{8}\s+(\S+)\s+([0-9a-f]{16})\s', l)
    if m: at[m[1]] = int(m[2], 16)
print(f'{len(at)} addresses read in {time.perf_counter() - t:.2f} s'); t = time.perf_counter()
twice = sorted(n for n in (de - sd) & at.keys() if not TWICE.search(n))
if twice: print('REFUSED: in both images:', len(twice), twice[:8])
# What the image does not hold comes out of its library into the program. That object needs others in turn, and those have to be found in the
# image too: without this the linker takes the standard library a second time.
if any(n not in at for n in want):
    maker, needs = {}, []
    for x in packs:
        for p, d in members(x):
            s = coff(d); needs.append(s[1])
            for n in s[0]: maker.setdefault(n, len(needs) - 1)
    todo, seen = [n for n in want if n not in at], set()
    while todo:
        k = maker.get(todo.pop())
        if k is None or k in seen: continue
        seen.add(k); new = [n for n in needs[k] if not CRT.match(n) and n not in want]; want += new; todo += [n for n in new if n not in at]
    want = sorted(set(want)); print(f'{len(seen)} objects of packages come into the program')
found = [n for n in want if n in at]; left = [n for n in want if n not in at]; print(len(found), 'found;', len(left), 'left for the libraries, e.g.', left[:12])
sym, strs = b'', b''
for n in found + ['@feat.00']:
    b = n.encode()
    if len(b) <= 8: nm = b.ljust(8, b'\0')
    else: nm = struct.pack('<II', 0, 4 + len(strs)); strs += b + b'\0'
    sym += nm + struct.pack('<IhHBB', at.get(n, 0), -1, 0, 2 if n in at else 3, 0)
open(w('stub.obj'), 'wb').write(struct.pack('<HHIIIHH', 0x8664, 0, 0, 20, len(found) + 1, 0, 0) + sym + struct.pack('<I', 4 + len(strs)) + strs)
out = w('program.exe'); keep = [x for x in rest if x.startswith(('/PDBALT', '/NXCOMPAT', '/SUBSYSTEM', '/ENTRY'))]
open(w('thin.rsp'), 'w').write('\n'.join(['/NOLOGO', f'/OUT:"{out}"', f'/BASE:0x{EXE:X}', '/FIXED', '/DYNAMICBASE:NO', '/HIGHENTROPYVA:NO', '/OPT:NOREF,NOICF', '/DEBUG', f'/MAP:"{w("own.map")}"', '/INCLUDE:__imp_ravust_here'] + keep + [f'"{x}"' for x in objs + ownlib + [w('stub.obj'), w('packages.lib')] + (packs if left else [])] + sys_libs))
print(f'address object written in {time.perf_counter() - t:.2f} s'); code = run([lld, '-flavor', 'link', '@' + w('thin.rsp')], 'the program')
# Objects also come from the project's own C libraries, so the finished images are compared. A function that lies in both does no harm. A
# variable would live twice.
def variables(file):
    out = {}
    for l in open(file, encoding='utf8', errors='replace'):
        if l.strip() == 'Static symbols': break
        m = re.match(r'\s+[0-9a-f]{4}:[0-9a-f]{8}\s+(\S+)\s+([0-9a-f]{16})\s+(.*)', l)
        if m and int(m[2], 16) >= EXE and not re.match(r'(f\s|f$)', m[3]) and not TWICE.search(m[1]): out[m[1]] = m[3].split()[-1] if m[3] else ''
    return out
if not code:
    t = time.perf_counter(); a, b = variables(w('own.map')), variables(w('base.map')); both = {n: o for n, o in a.items() if n in b}
    own = {n: o for n, o in both.items() if not re.search(r'(?i)(msvcrt|libcmt|vcruntime|ucrt|oldnames|kernel32|ntdll|packages|\.dll|<linker|<common|<absolute)', o)}
    print(f'{len(both)} variables and constants in both images, {len(own)} of them not from the C runtime ({time.perf_counter() - t:.2f} s)', sorted(own.items())[:12])
sys.exit(code)
