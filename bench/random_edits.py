"""Random small workspaces and random edits, every one compared with cargo alone.

Cargo alone has a target folder of its own that goes through the same steps, so that a fault of cargo's is not taken for one of the tool. When the
two differ, a build from nothing decides. A third of the steps is broken first: an error together with a module, a text or a variable that comes
or goes, or a file that is missing. Both must fail. Then it is taken back (sometimes with the old times of the files) or repaired, and the next
step edits what was touched. The tool has two target folders in the checkout and one of a second checkout, which all go through the same store. Every
call names them in another spelling, and some start in the folder of a package or name its manifest.

python random_edits.py <folder> <seed> <minutes> [plain]      RAVUST_EXE names the tool, `plain` leaves out stopped builds and builds beside it.
Five crates, a procedural macro and a program. The program prints a value for every item, so one line tells which item is wrong. A wrong state is
kept as `<folder>/random<seed>/red<step>`. Only processes that this script has started are stopped."""
import copy, glob, json, os, random, shutil, signal, subprocess, sys, time
WINDOWS = os.name == 'nt'; EXE = '.exe' if WINDOWS else ''
TOP, seed, minutes, MODE = os.path.abspath(sys.argv[1]), int(sys.argv[2]), float(sys.argv[3]), sys.argv[4] if len(sys.argv) > 4 else 'all'
TOOL = os.path.abspath(os.environ.get('RAVUST_EXE') or os.path.join(os.path.dirname(os.path.abspath(__file__)), '..', 'target', 'release', 'ravust' + EXE))
def toml(n, deps=(), rest='', ed='2024'): return f'[package]\nname = "{n}"\nversion = "0.1.0"\nedition = "{ed}"\n{rest}\n[dependencies]\n' + ''.join(f'{d} = {{ path = "../{d}" }}\n' for d in deps)
class P:
    def __init__(s, name, files, sub='a'):
        s.name = name; s.top = f'{TOP}/{name}'; s.root = f'{s.top}/{sub}'; s.env = {}
        if sub == 'a': shutil.rmtree(s.top, ignore_errors=True)
        for f, t in files.items(): s.write(f, t)
    def write(s, f, t):
        p = os.path.join(s.root, f); os.makedirs(os.path.dirname(p), exist_ok=True)
        if isinstance(t, str): t = t.encode()
        open(p, 'wb').write(t)
    def edit(s, f, a, b, n=1):
        t = open(os.path.join(s.root, f), encoding='utf8').read(); assert t.count(a) == n, (f, a, t.count(a)); time.sleep(.03); s.write(f, t.replace(a, b))
    def cargo(s, tool, args=('build',), env={}, clean=False):
        e = {k: v for k, v in os.environ.items() if not k.startswith(('RAVUST', 'SCCACHE'))}
        tgt = f'{s.root}/target' if tool else f'{s.root}/{"clean" if clean else "plain"}'
        s.log = f'{s.top}/log'; s.clog = f'{s.top}/clog'
        for l in (s.log, s.clog):
            if tool and os.path.exists(l): os.remove(l)
        if clean: shutil.rmtree(tgt, ignore_errors=True)
        e.update(CARGO_TARGET_DIR=tgt, RUSTC_WRAPPER=TOOL if tool else '', RAVUST_COLD_DIR=f'{s.top}/store', RAVUST_LOG=s.log, RAVUST_COLD_LOG=s.clog, CARGO_BUILD_JOBS=os.environ.get('CARGO_BUILD_JOBS', '4'), RAVUST_COLD_PACK='0', RAVUST_COLD_PACKAGES=os.path.normpath(f'{s.top}/packages')); e.update(s.env); e.update(env)
        o = subprocess.run(['cargo', *args, '--offline'], cwd=s.root, env=e, capture_output=True, text=True, encoding='utf8', errors='replace')
        return o.returncode, o.stderr
    def out(s, tool):
        o = subprocess.run([f'{s.root}/{"target" if tool else "plain"}/debug/app{EXE}'], capture_output=True, text=True, encoding='utf8', errors='replace', cwd=s.root); return f'{o.returncode} {o.stdout.strip()} {o.stderr.strip()[:300]}'
KINDS = ['plain','generic','inline','const','struct','trait','static','tls','extern','privconst','closure','line','vec','panic','drop','bag','constfn','inner','dynf','enum','gline','far','farfn','lineconst','twin','derived','atarg','atdefault','atassoc','atarray','atenum','atstatic','attrait','inconst','inlength','inblock','injected']
# Every second seed is about lines that move: more of these items, and mostly edits that move them. Few items, because one that is compiled
# rightly hides another one beside it.
PLACED = ['line', 'gline', 'panic', 'lineconst'] + [k for k in KINDS if k.startswith(('at', 'in'))]
def item(r, k, n):
    v, w = n['v'], n['w']; a = f'k{n["id"]}'; T = f'T{n["id"]}'; nl = '\n' * n['nl']; pub = n['pub']
    here = f'#[track_caller] {pub}const fn {a}_here() -> u32 {{ std::panic::Location::caller().line() }}\n'
    return {
     'plain': f'pub fn {a}() -> u64 {{{nl} {v} }}',
     'generic': f'{pub}fn {a}_h() -> u64 {{{nl} {v} }}\npub fn {a}<T: std::fmt::Debug>(t: T) -> String {{{nl} format!("{{t:?}} {{}} {w}", {a}_h()) }}',
     'inline': f'#[inline] pub fn {a}() -> u64 {{{nl} {v} + {a}_q() }}\n{pub}fn {a}_q() -> u64 {{ {w} }}',
     'const': f'pub const {a.upper()}: u64 = {v};',
     'struct': f'#[derive(Debug, Clone, Default)] pub struct {T} {{ pub a: [u8; {w % 7 + 1}], b: u{[8,16,32,64][v % 4]} }}\nimpl {T} {{ pub fn new() -> Self {{{nl} Self {{ a: [{v % 200}; {w % 7 + 1}], b: {w % 100} }} }} pub fn b(&self) -> u64 {{ self.b as u64 }} }}',
     'trait': f'pub trait {T} {{ fn d(&self) -> u64 {{{nl} {v} + self.o() }} fn o(&self) -> u64; }}\nimpl {T} for u8 {{ fn o(&self) -> u64 {{{nl} {w} }} }}',
     'static': f'static {a.upper()}: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new({v});\npub fn {a}() -> u64 {{{nl} {a.upper()}.fetch_add({w}, std::sync::atomic::Ordering::Relaxed); {a.upper()}.load(std::sync::atomic::Ordering::Relaxed) }}',
     'tls': f'thread_local! {{ static {a.upper()}: std::cell::Cell<u64> = const {{ std::cell::Cell::new({v}) }}; }}\npub fn {a}() -> u64 {{{nl} {a.upper()}.with(|c| {{ c.set(c.get() + {w}); c.get() }}) }}',
     'extern': f'#[unsafe(no_mangle)] pub extern "C" fn ex_{n["id"]}_{w % 2}() -> u64 {{{nl} {v} }}\npub fn {a}() -> u64 {{ ex_{n["id"]}_{w % 2}() }}',
     'privconst': f'{pub}const {a.upper()}: u64 = {v};\npub fn {a}<T>(_: T) -> u64 {{{nl} {a.upper()} + {w} }}',
     'closure': f'pub fn {a}() -> impl Fn(u64) -> u64 {{{nl} let k = {v}u{[16,32,64][w % 3]}; move |x| x + k as u64 }}',
     'derived': f'#[derive(mac::Sized)] pub struct {T};\n{pub}const {T}_BASE: usize = {v % 30 + 1};\n{pub}fn {T}_go() -> u64 {{{nl} {w} }}',
     'far': f'pub(crate) const {a.upper()}: usize = {w % 9 + 1};', 'farfn': f'pub(crate) fn {a}_far() -> u{[8,16,32,64][w % 4]} {{{nl} {v} }}',
     'lineconst': f'{pub}const {a.upper()}_P: u32 = line!();{nl}\npub const {a.upper()}: u32 = {a.upper()}_P + line!();',
     'twin': f'pub mod p{n["id"]} {{ const N: usize = {v % 3 + 1}; pub struct S(pub [u8; N]); }}\npub mod q{n["id"]} {{ const N: usize = {w % 3 + 1}; pub struct S(pub [u8; N]); }}',
     'line': f'pub fn {a}<T>(_: T) -> u32 {{{nl} line!() + {v} }}',
     'gline': f'#[inline] pub fn {a}() -> u32 {{{nl} std::panic::Location::caller().line() + {v} }}',
     'vec': f'#[derive(Clone)] pub struct {T}(pub u64);\npub fn {a}() -> usize {{{nl} ' + (f'let mut v: Vec<{T}> = Vec::new(); v.insert(0, {T}(1)); v.extend(vec![{T}(2); {w % 5}]); v.len()' if v % 2 else f'{w}') + ' }',
     'panic': f'pub fn {a}<T>(_: T) -> u64 {{{nl} if std::hint::black_box({v}) % 2 == 0 {{ panic!("p{w}") }} {v} }}',
     'drop': f'pub struct {T}(pub u64);\nimpl Drop for {T} {{ fn drop(&mut self) {{{nl} print!("d{v} {{}} ", self.0); }} }}',
     'bag': f'pub struct {T}<T>(pub T);\nimpl<T: Clone> {T}<T> {{ {pub}fn p(&self) -> u64 {{ {w} }} pub fn n(&self) -> u64 {{{nl} vec![self.0.clone(); {v % 9}].len() as u64 + self.p() }} }}',
     'constfn': f'pub const fn {a}(x: u64) -> u64 {{{nl} x * {v} + {w} }}',
     'inner': f'pub mod m{n["id"]} {{ use super::*; {pub}const L: usize = {v % 9 + 1}; pub struct S(pub [u8; L]);\n pub fn f<T: Default>() -> (usize, T) {{{nl} ({w}, T::default()) }} }}',
     'dynf': f'pub fn {a}() -> Box<dyn Fn() -> u64> {{{nl} let q = {v}u64; Box::new(move || {{ struct Z; impl Drop for Z {{ fn drop(&mut self) {{ print!("z{w} ") }} }} let _z = Z; q }}) }}',
     'atarg': f'{here}pub struct {T}<const L: u32>;\nimpl<const L: u32> {T}<L> {{ pub fn at(&self) -> u32 {{ L }} }}\npub type {T}At = {T}<{{ {a}_here() }}>;\npub const {a.upper()}: {T}At = {T};',
     'atdefault': f'{here}pub struct {T}<const L: u32 = {{ {a}_here() }}>;\nimpl<const L: u32> {T}<L> {{ pub fn at(&self) -> u32 {{ L }} }}',
     'atassoc': f'{here}pub trait {T} {{ type A; }}\nimpl {T} for u8 {{ type A = [u8; {a}_here() as usize]; }}',
     'atarray': f'pub type {T} = [u8; line!() as usize];',
     'atenum': f'{here}pub enum {T} {{ A = {a}_here() as isize }}',
     'atstatic': f'{here}pub static {a.upper()}: u32 = {a}_here();',
     'attrait': f'{here}pub trait {T} {{ const L: u32 = {a}_here(); }}\nimpl {T} for u8 {{}}',
     'inconst': f'{here}pub fn {a}<T>(_: T) -> u32 {{{nl} const L: u32 = {a}_here(); L }}',
     'inlength': f'{here}pub fn {a}<T>(_: T) -> usize {{{nl} [0u8; {a}_here() as usize].len() }}',
     'inblock': f'pub fn {a}<T>(_: T) -> u32 {{{nl} const {{ std::panic::Location::caller().line() }} }}',
     'injected': f'{here}pub struct {T}<T>(pub T);\nimpl<T> {T}<T> {{ pub const L: u32 = {a}_here(); }}',
     'enum': f'#[derive(Debug, Clone, Copy, PartialEq)] pub enum {T} {{ A = {v % 50}, B = {v % 50 + 1 + w % 9} }}\n' + (f'impl {T} {{ {pub}fn z(self) -> u64 {{ self as u64 }} }} pub fn {a}<T>(_: T) -> u64 {{ {T}::B.z() }}'),
    }[k]
def near(n, home):
    # The other half of an item that lies in a module: it stands in the root and goes by the path.
    a, at = f'k{n["id"]}', f'crate::{home}::' if home else 'crate::'
    if n['k'] == 'far': return f'pub struct T{n["id"]}(pub [u8; {at}{a.upper()}]);\n'
    if n['k'] == 'farfn': return f'pub fn {a}<T>(_: T) -> impl std::fmt::Debug + Sized {{ {at}{a}_far() }}\n'
    return ''
def use(c, k, n):
    a, T, U = f'{c}k{n["id"]}', f'{c}T{n["id"]}', f'{c}k{n["id"]}'.replace(f'k{n["id"]}', f'K{n["id"]}')
    e = {'inconst': f'{a}(1u8)', 'inlength': f'{a}(1u8)', 'inblock': f'{a}(1u8)', 'injected': f'{T}::<u8>::L', 'atarg': f'{U}.at()', 'atdefault': f'{{ let x: {T} = {T}; x.at() }}', 'atassoc': f'size_of::<<u8 as {T}>::A>()', 'atarray': f'size_of::<{T}>()', 'atenum': f'{T}::A as u32', 'atstatic': f'{U}', 'attrait': f'<u8 as {T}>::L', 'plain': f'{a}()','generic': f'{a}(("x", 3u8))','inline': f'{a}()','const': f'{U}','struct': f'({T}::new(), {T}::new().b(), size_of::<{T}>())','trait': f'{{ use {T}; (7u8.d(), <dyn Fn(&dyn {T}) -> u64>::call_it(&|x: &dyn {T}| x.d(), &1u8)) }}','static': f'{a}()','tls': f'{a}()','extern': f'{a}()','privconst': f'{a}(1i8)','closure': f'({a}()(1), size_of_val(&{a}()))','line': f'{a}(1u8)','gline': f'{a}()','vec': f'({a}(), {{ let mut v: Vec<{T}> = Vec::new(); v.insert(0, {T}(4)); v.clone().len() }})','panic': f'std::panic::catch_unwind(|| {a}("s")).is_ok()','drop': f'{T}({n["id"]}).0','bag': f'{T}(5u16).n()','constfn': f'{{ const C: u64 = {a}(3); (C, {a}(4)) }}','inner': f'({c}m{n["id"]}::f::<u16>(), size_of::<{c}m{n["id"]}::S>())','dynf': f'{a}()()','derived': f'({T}::SIZE, {T}::go(1u8), size_of::<[u8; {T}::SIZE]>())', 'far': f'size_of::<{T}>()', 'farfn': f'({a}(1u8), size_of_val(&{a}(1u8)))', 'lineconst': f'{{ const C: [u8; {U} as usize] = [0; {U} as usize]; C.len() }}', 'twin': f'(size_of::<{c}p{n["id"]}::S>(), size_of::<{c}q{n["id"]}::S>())', 'enum': f'({T}::A as u8, {T}::B, {a}(1u8))'}[k]
    if k == 'trait': e = f'{{ use {T} as _; let d: &dyn {T} = &1u8; ({T}::d(&7u8), {T}::d(d)) }}'
    return e
class W:
    def __init__(s, r, lines=False):
        s.r = r; s.lines = lines; s.next = 0; s.c = {}; s.mac = 1; s.feat = 0
        s.env = {k: '1' for k in range(3)}; s.asked = 0; s.hit = ('', 0)
        for i in range(5): s.c[i] = {'texts': {1: (r.randint(0, 3), 1)}, 'envs': [], 'deps': sorted(r.sample(range(i), min(i, r.randint(1, 3)))) if i else [], 'mods': {1: ('ma', 0), 2: ('mb', 1), 3: ('mc', 0)}, 'items': [s.new() for _ in range(r.randint(1, 3) if lines else r.randint(4, 9))], 'uses': []}
        for i in s.c:
            for d in s.c[i]['deps']: s.c[i]['uses'] += [(d, n['id']) for n in s.c[d]['items'] if r.random() < .5]
    def new(s): s.next += 1; r = s.r; return {'id': s.next, 'k': r.choice(KINDS if not s.lines or r.random() < .5 else PLACED), 'v': r.randint(0, 99), 'w': r.randint(0, 99), 'nl': r.randint(0, 2), 'pub': r.choice(['', 'pub(crate) ']), 'm': r.choice([0, 0, 1, 2, 3])}
    def state(s): return copy.deepcopy((s.c, s.mac, s.feat, s.env))
    def back(s, t): s.c, s.mac, s.feat, s.env = copy.deepcopy(t)
    def tree(s, i):
        # The list of files or variables that the compiler reads gets longer or shorter.
        r = s.r; c = s.c[i]; op = r.random(); k = r.randint(1, 3); s.hit = ('text', k) if op < .35 else ('var', k - 1) if op < .5 else ('item', k)
        if op < .35:
            if k in c['texts']: del c['texts'][k]; return f'c{i} text {k} gone'
            c['texts'][k] = (r.randint(0, 3), r.randint(0, 99)); return f'c{i} text {k} new'
        if op < .5:
            v = k - 1
            if v in c['envs']: c['envs'].remove(v); return f'c{i} variable {v} not read'
            c['envs'].append(v); return f'c{i} variable {v} read'
        if op < .65: c['mods'][k] = (c['mods'][k][0], 1 - c['mods'][k][1]); return f'c{i} other file for module {k}'
        if op < .8: c['mods'][k] = (f'm{r.randint(10, 99)}x{k}', c['mods'][k][1]); return f'c{i} module {k} renamed'
        l = [n for n in c['items'] if n['m'] == k]
        if l:
            for n in l: n['m'] = 0
            return f'c{i} module {k} emptied'
        for n in c['items'][:2]: n['m'] = k
        return f'c{i} module {k} filled'
    def inside(s, i):
        # What lies in one of these files, or in a variable.
        r = s.r; c = s.c[i]; l = [('text', k) for k in c['texts']] + [('var', v) for v in c['envs']] + [('item', n) for n in c['items'] if n['m']]
        if not l: return s.edit()
        # First of all what `tree` has just changed.
        t, k = r.choice([x for x in l if x[0] == s.hit[0] and (x[1]['m'] if x[0] == 'item' else x[1]) == s.hit[1]] or l)
        if t == 'text': c['texts'][k] = (c['texts'][k][0], r.randint(0, 99)); return f'c{i} text {k} edited'
        if t == 'var': s.env[k] = str(r.randint(0, 99)); return f'variable {k}'
        k['v'] = r.randint(0, 99); return f'c{i} {k["k"]}{k["id"]}.v in module {k["m"]}'
    def edit(s):
        if s.r.random() < (.6 if s.lines else .12):
            # Lines move and nothing else changes: before one item, so all below it in the file.
            i = s.r.choice(list(s.c)); l = s.c[i]['items']
            if l: n = s.r.choice(l[:3] + l); n['gap'] = s.r.randint(0, 3); return f'c{i} {n["gap"]} lines before {n["k"]}{n["id"]}'
        if s.r.random() < .2: i = s.r.choice(list(s.c)); return s.r.choice([s.tree, s.inside, s.inside])(i)
        r = s.r; i = r.choice(list(s.c)); c = s.c[i]; op = r.random()
        if r.random() < .08:
            if 5 in s.c: del s.c[5]; return 'crate c5 gone'
            s.c[5] = {'texts': {}, 'envs': [], 'deps': sorted(r.sample(range(5), 2)), 'mods': {1: ('ma', 0), 2: ('mb', 1), 3: ('mc', 0)}, 'items': [s.new() for _ in range(5)], 'uses': []}
            for d in s.c[5]['deps']: s.c[5]['uses'] += [(d, n['id']) for n in s.c[d]['items'] if r.random() < .5]
            return 'crate c5 new'
        if r.random() < .06: s.mac = r.randint(1, 9); return f'macro {s.mac}'
        if r.random() < .06: s.feat = 1 - s.feat; return f'feature {s.feat}'
        if r.random() < .2:
            k = r.randint(1, 3); op = r.random()
            if op < .4: c['mods'][k] = (c['mods'][k][0], 1 - c['mods'][k][1]); return f'c{i} other file for module {k}'
            if op < .7: c['mods'][k] = (f'm{r.randint(10, 99)}x{k}', c['mods'][k][1]); return f'c{i} module {k} renamed'
            for n in c['items']:
                if n['m'] == k: n['m'] = r.randint(0, 3)
            return f'c{i} module {k} emptied'
        if op < .55 and c['items']:
            n = r.choice(c['items']); f = r.choice(['v', 'v', 'v', 'w', 'w', 'nl', 'pub']); n[f] = {'v': r.randint(0, 99), 'w': r.randint(0, 99), 'nl': r.randint(0, 2), 'pub': r.choice(['', 'pub(crate) '])}[f]; return f'c{i} {n["k"]}{n["id"]}.{f}'
        if op < .7: n = s.new(); c['items'].insert(r.randint(0, len(c['items'])), n); return f'c{i} new {n["k"]}{n["id"]}'
        if op < .8 and len(c['items']) > 2:
            n = c['items'].pop(r.randrange(len(c['items'])))
            for x in s.c.values(): x['uses'] = [u for u in x['uses'] if u[1] != n['id']]
            return f'c{i} gone {n["k"]}{n["id"]}'
        if op < .9: r.shuffle(c['items']); return f'c{i} order'
        if c['deps']:
            d = r.choice(c['deps']); l = [n['id'] for n in s.c[d]['items'] if (d, n['id']) not in c['uses']]
            if l: c['uses'].append((d, r.choice(l))); return f'c{i} uses {c["uses"][-1]}'
        return 'nothing'
    def files(s):
        f = {'Cargo.toml': '[workspace]\nresolver = "3"\nmembers = [' + ''.join(f'"c{i}", ' for i in s.c) + '"app", "mac"]\n', 'mac/Cargo.toml': toml('mac', rest='[lib]\nproc-macro = true\n'), 'mac/src/lib.rs': f'extern crate proc_macro; use proc_macro::TokenStream;\n#[proc_macro_derive(Sized)] pub fn s(t: TokenStream) -> TokenStream {{ let n = t.into_iter().filter(|t| matches!(t, proc_macro::TokenTree::Ident(_))).nth(2).unwrap().to_string(); let asked: usize = std::env::var("GEN_ASKED").unwrap().parse().unwrap(); format!("impl {{n}} {{{{ pub const SIZE: usize = {{n}}_BASE + {s.mac} + {{asked}}; pub fn go<T>(_: T) -> u64 {{{{ {{n}}_go() }}}} }}}}").parse().unwrap() }}\n'}
        for i, c in s.c.items():
            by = {(d, n['id']): n for d in s.c for n in s.c[d]['items']}
            body = '\n'.join('\n' * n.get('gap', 0) + item(s.r, n['k'], n) for n in c['items'] if n['m'] == 0) + '\n' + ''.join(near(n, c['mods'][n['m']][0] if n['m'] else '') for n in c['items'])
            for k, (name, deep) in c['mods'].items():
                l = ['\n' * n.get('gap', 0) + item(s.r, n['k'], n) for n in c['items'] if n['m'] == k]
                if l: f[f'c{i}/src/{name}/mod.rs' if deep else f'c{i}/src/{name}.rs'] = 'use super::*;\n' * (k == 2) + '\n'.join(l) + '\n'; body = f'mod {name}; pub use {name}::*;\n' + body
            show = ''.join(f'    v.push(format!("c{i} {n["k"]}{n["id"]} {{:?}}", {use("", n["k"], n)}));\n' for n in c['items'] if n['id'] % 3) + ''.join(f'    v.push(format!("c{i} of c{d} {by[(d, x)]["k"]}{x} {{:?}}", {use(f"c{d}::", by[(d, x)]["k"], by[(d, x)])}));\n' for d, x in c['uses'])
            for k, (shape, v) in c['texts'].items():
                f[f'c{i}/src/text{k}.txt'] = f'text {v}'; t = f'include_str!("text{k}.txt")'
                body += [f'pub fn text{k}() -> &\'static str {{ {t} }}', f'pub const TEXT{k}: &str = {t};\npub fn text{k}() -> &\'static str {{ TEXT{k} }}', f'#[inline] pub fn text{k}() -> &\'static str {{ {t} }}', f'const TEXT{k}: usize = {t}.len();\npub fn text{k}() -> [u8; TEXT{k}] {{ let mut b = [0; TEXT{k}]; b.copy_from_slice({t}.as_bytes()); b }}'][shape] + '\n'
                show += f'    v.push(format!("c{i} text{k} {{:?}}", text{k}()));\n'
            for v in c['envs']: body += f'pub fn env{v}() -> Option<&\'static str> {{ option_env!("GEN_{v}") }}\n'; show += f'    v.push(format!("c{i} env{v} {{:?}}", env{v}()));\n'
            f[f'c{i}/src/lib.rs'] = f'#![allow(warnings)]\n{body}\npub fn show() -> Vec<String> {{\n    let mut v = Vec::new();\n{show}    v\n}}\n'; f[f'c{i}/Cargo.toml'] = toml(f'c{i}', [f'c{d}' for d in c['deps']] + ['mac'], rest='[features]\nmore = []\n' + ('default = ["more"]\n' if s.feat and i < 2 else '')); f[f'c{i}/src/lib.rs'] += '#[cfg(feature = "more")] pub fn feat<T>(_: T) -> u8 { 1 }\n#[cfg(not(feature = "more"))] pub fn feat<T>(_: T) -> u8 { 0 }\n'
        f['app/Cargo.toml'] = toml('app', [f'c{i}' for i in s.c])
        f['app/src/main.rs'] = 'fn main() { std::panic::set_hook(Box::new(|i| { let b = std::backtrace::Backtrace::force_capture().to_string(); let mut n = 0; for l in b.lines().map(str::trim) { if l.starts_with("at ") && !l.contains("rustc") { n += 1; if n < 4 { println!("  {}", l.rsplit([\'\\\\\', \'/\']).next().unwrap()); } } } println!("panic {}", i.location().unwrap()); }));\n' + ''.join(f'    for l in c{i}::show() {{ println!("{{l}}"); }}\n' + ''.join(f'    println!("app of c{i} text{k} {{:?}}", c{i}::text{k}());\n' for k in s.c[i]['texts']) for i in s.c) + '}\n'
        return f
def spell(r, path, cwd):
    """One folder in one of the ways in which people and tools write it."""
    p = os.path.normpath(path); way = r.randrange(9 if cwd else 7)
    if not WINDOWS:
        # A letter in another case or a backslash is another folder here.
        if way == 1: return p + '/'
        if way == 2: return p.replace('/', '//')[1:]
        if way == 3: return f'{os.path.dirname(p)}/./{os.path.basename(p)}'
        if way == 4: return f'{p}/../{os.path.basename(p)}'
        return os.path.relpath(p, cwd) + '/' * (way - 7) if way > 6 else p
    if way == 0: return p
    if way == 1: return p.replace('\\', '/')
    if way == 2: k = r.randrange(3, len(p)); return p[:k] + p[k:].replace('\\', '/')
    if way == 3: return p.lower()
    if way == 4: return f'{p}\\..\\{os.path.basename(p)}'
    if way == 5: return p[0].swapcase() + p[1:]
    if way == 6: return p + r.choice('/\\')
    return os.path.relpath(p, cwd).replace('\\', '/' if way == 7 else '\\')
def call(r, root, args, tgt):
    """Arguments and start folder of a cargo call for the whole program."""
    way = r.random(); cwd = root
    if way < .2: cwd = f'{root}/{r.choice(["app", "c0", "c1/src"])}'; args = [*args, '-p', 'app']
    elif way < .3: cwd = TOP; args = [*args, '--manifest-path', spell(r, f'{root}/app', cwd).rstrip('/\\') + '/Cargo.toml']
    t = spell(r, f'{root}/{tgt}', cwd)
    # Cargo takes the names of all sources from the folder it is started in.
    if r.random() < .5: cwd = spell(r, cwd, None)
    if r.random() < .5: return [*args, '--target-dir', t], cwd, {}
    return args, cwd, {'CARGO_TARGET_DIR': t}
def strangers(top, folder):
    """Libraries of other target folders that the last link in this one has used. The program may be right for now, but it will not see an edit."""
    whole = lambda f: os.path.normcase(os.path.abspath(f)); own = whole(folder) + os.sep; l = []
    for f in glob.glob(f'{folder}/debug/.ravust/app-*/link.json'):
        l += [k for k in json.load(open(f, encoding='utf8'))['inputs'] if whole(k).startswith(whole(top) + os.sep) and not whole(k).startswith(own)]
    return l
def begin(cmd, **more): return subprocess.Popen(cmd, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, start_new_session=not WINDOWS, **more)
def kill(p):
    """With all that it has started."""
    if WINDOWS: subprocess.run(['taskkill', '/T', '/F', '/PID', str(p.pid)], capture_output=True)
    elif p.poll() is None: os.killpg(p.pid, signal.SIGKILL)
# Most of them come after rustc has written its list of files.
ERRORS = ['fn broken() -> u32 { "x" }', 'fn broken() -> u32 { nothing_of_this_name() }', 'fn broken() -> u32 { "x" }', 'fn broken( {', 'use crate::nothing_of_this_name;', 'fn broken() { let s = String::new(); drop(s); drop(s); }', 'const BROKEN: () = panic!();', 'compile_error!("broken");', 'mod nowhere;', 'const BROKEN: &str = include_str!("nowhere.txt");']
def main():
    r = random.Random(seed); w = W(r, seed % 2 == 1); p = P(f'random{seed}', w.files()); end = time.time() + minutes * 60; now = w.files(); step = 0; red = 0; old = []; focus = None; count = {'failing': 0, 'old': 0}
    def env(): return {**{f'GEN_{k}': v for k, v in w.env.items()}, 'GEN_ASKED': str(w.asked)}
    ways = random.Random(seed + 1); second = {}; stay = None; work = None
    def tool(root, tgt):
        args, cwd, more = call(ways, root, ['build'], tgt)
        e = {k: v for k, v in os.environ.items() if not k.startswith(('RAVUST', 'SCCACHE', 'CARGO_TARGET'))}; e.update(RUSTC_WRAPPER=TOOL, RAVUST_COLD_DIR=f'{p.top}/store', RAVUST_LOG=p.log, CARGO_BUILD_JOBS=os.environ.get('CARGO_BUILD_JOBS', '4'), RAVUST_COLD_PACK='0', RAVUST_COLD_PACKAGES=os.path.normpath(f'{p.top}/packages')); e.update(env()); e.update(more); e.update(patch())
        if os.path.exists(p.log): os.remove(p.log)
        o = subprocess.run(['cargo', *args, '--offline'], cwd=cwd, env=e, capture_output=True, text=True, encoding='utf8', errors='replace')
        return o.returncode, f'{" ".join(args)} in {cwd} {more}\n{o.stderr}'
    def start(args, tgt='target'):
        args, cwd, more = call(ways, p.root, args, tgt)
        e = {k: v for k, v in os.environ.items() if not k.startswith(('RAVUST', 'SCCACHE'))}; e.pop('CARGO_TARGET_DIR', None); e.update(RUSTC_WRAPPER=TOOL, RAVUST_COLD_DIR=f'{p.top}/store', CARGO_BUILD_JOBS=os.environ.get('CARGO_BUILD_JOBS', '4'), RAVUST_COLD_PACK='0', RAVUST_COLD_PACKAGES=os.path.normpath(f'{p.top}/packages')); e.update(env()); e.update(more); e.update(patch())
        return begin(['cargo', *args, '--offline'], cwd=cwd, env=e)
    # A program is patched only when the quiet work has made what that needs, or at once when it is told so.
    def patch(): return {'RAVUST_INPLACE': 'now'} if ways.random() < .4 else {}
    def quiet():
        e = {k: v for k, v in os.environ.items() if not k.startswith(('RAVUST', 'SCCACHE'))}; e.update(RAVUST_TEST_CARGO='nobody.exe', RAVUST_COLD_DIR=f'{p.top}/store', RAVUST_COLD_LOG=f'{p.top}/quiet.log')
        return begin([TOOL, 'tidy-store', os.path.normpath(f'{p.top}/store')], env=e)
    def lay(new, times={}):
        nonlocal now
        time.sleep(.03)
        for f in now:
            if f not in new: os.remove(f'{p.root}/{f}')
        for f in new:
            if new[f] != now.get(f):
                p.write(f, new[f])
                if f in times: os.utime(f'{p.root}/{f}', ns=(times[f], times[f]))
        now = new
    def differ(what, a, b, log):
        nonlocal red
        red += 1; print(f'RED step {step} {what}\n{log}'); la, lb = a.split('\n'), b.split('\n')
        print('\n'.join([f'  tool  {x}\n  plain {y}' for x, y in zip(la, lb) if x != y][:8]) or a[-1500:] + '\n--- plain\n' + b[-1500:], flush=True)
        shutil.copytree(p.root, f'{p.top}/red{step}', ignore=shutil.ignore_patterns('target', 'plain', 'other', 'clean'), dirs_exist_ok=True)
    def log(): return open(p.log, encoding='utf8').read() if os.path.exists(p.log) else ''
    p.env = env(); a, e = p.cargo(True); assert a == 0, e[-3000:]
    b, e = p.cargo(False); assert b == 0, e[-3000:]
    while time.time() < end and not red:
        step += 1; before = w.state(); good = now
        if focus in w.c and r.random() < .7: what = [w.inside(focus)]
        elif r.random() < .3 and old: w.c = copy.deepcopy(r.choice(old)); what = ['back to an older version']
        else: what = [w.edit() for _ in range(r.choice([1, 1, 1, 2, 4]))]
        focus = None; times = {}
        if r.random() < .35:
            # Broken first. Only the crate with the error may get its old times back: it was not compiled, others may have been.
            i = focus = r.choice(list(w.c)); at = f'c{i}/src/'; what.append(w.tree(i)); bad = dict(w.files()); l = [f for f in bad if f.startswith(at)]
            times = {f: os.stat(f'{p.root}/{f}').st_mtime_ns for f in good if f.startswith(at)}
            gone = [f for f in l if not f.endswith('/lib.rs')]
            if gone and r.random() < .15: x = r.choice(gone); del bad[x]; what.append(f'broken: {x} is missing')
            else: x = r.choice([f for f in l if f.endswith('.rs')]); e = r.choice(ERRORS); bad[x] += '\n' + e + '\n'; what.append(f'broken: {x} {e}')
            for turn in range(r.choice([1, 1, 2])):
                lay(bad); p.env = env(); a, ea = tool(p.root, 'target'); lg = log(); b, eb = p.cargo(False); count['failing'] += 1
                if (a == 0) != (b == 0): differ(what + ['one of them does not fail'], f'exit code {a}\n{ea}', f'exit code {b}\n{eb}', lg); break
                if b == 0: print('GEN invalid: it does not fail', step, what); return
                bad = {f: t + ('\n// again\n' if f == x else '') for f, t in bad.items()}
            if red: break
            if r.random() < .6: w.back(before); what.append('taken back'); times = times if r.random() < .5 else {}
            else: what.append('repaired'); times = {}
        elif r.random() < .15:
            # A build of this text is stopped, and then the text of before is there again.
            lay(w.files()); p.env = env(); k = start(['build']); time.sleep(r.random() * 2.5); kill(k); k.wait()
            w.back(before); what.append('stopped and taken back')
        if r.random() < .06:
            # Nobody tells cargo that the macro reads this one, so only a build from nothing has the new value: all folders go, the store stays.
            w.asked = r.randint(0, 5); what.append(f'the macro is told {w.asked}')
            for d in [f'{p.root}/target', f'{p.root}/other', f'{p.top}/b/target', f'{p.root}/plain']: shutil.rmtree(d, ignore_errors=True)
        new = w.files(); lay(new, times); p.env = env(); old.append(copy.deepcopy(w.c)); old[:-6] = []
        if times: what.append('with the old times')
        if r.random() < .1:
            for f in r.sample(sorted(new), 3): p.write(f, new[f]); what.append(f'saved again: {f}')
        how = r.random() if MODE == 'all' else 1; q = None
        if what[0].startswith('back') and how > .4: how = .1
        if how < .2:
            how = 'killed'
            for _ in range(r.choice([1, 1, 2, 3])): k = start(['build']); time.sleep(r.random() * 2.5); kill(k); k.wait()
        elif how < .3: q = start(['check']); how = 'check beside'
        elif how < .4: q = start(['build'], 'other'); how = 'another folder beside'
        else: how = ''
        # Mostly the first folder. The others are built now and then, so they are many steps behind. Sometimes two of them are deleted and built
        # one after the other: the second takes from the store what the first has left, and the next step goes on in it.
        places = [(p.root, 'target'), (p.root, 'other'), (f'{p.top}/b', 'target')]; b = None
        if not stay and r.random() < .3: todo = [(x, True) for x in r.sample(places[:2] if r.random() < .7 else places, 2)]
        else: todo = [(stay or r.choice([places[0]] * 7 + [places[1]] * 2 + [places[2]]), not stay and r.random() < .1)]
        stay = todo[1][0] if len(todo) > 1 else None
        # The quiet work after a build. It is stopped at any moment, or goes on beside the next steps.
        if work and work.poll() is not None: work = None
        if not work and ways.random() < .5:
            work = quiet(); time.sleep(ways.random() * 12); what.append('quiet work')
            if ways.random() < .3: kill(work); work.wait(); work = None; what[-1] += ' stopped'
        for (at, tgt), fresh in todo:
            if at != p.root:
                for f in [f for f in second if f not in now]: os.remove(f'{at}/{f}')
                for f in now:
                    if second.get(f) != now[f]: os.makedirs(os.path.dirname(f'{at}/{f}'), exist_ok=True); open(f'{at}/{f}', 'wb').write(now[f].encode())
                second = dict(now)
            if q and (fresh or tgt == 'other'): q.wait()
            # Nobody deletes a folder in which a file is open.
            if fresh and work: kill(work); work.wait(); work = None
            if fresh: shutil.rmtree(f'{at}/{tgt}', ignore_errors=True)
            where = f'{os.path.basename(at)}/{tgt}' + (' cleaned' if fresh else '')
            t0 = time.time(); a, ea = tool(at, tgt); t1 = time.time(); lg = log() + ea[:400]
            if q: q.wait()
            if b is None: b, eb = p.cargo(False)
            t2 = time.time()
            print(f'{step} {what} {how} {where} tool {t1-t0:.1f} plain {t2-t1:.1f}', flush=True)
            wrong = strangers(p.top, f'{at}/{tgt}')
            if work and ways.random() < .5: kill(work); work.wait(); work = None
            if wrong: differ(what + [how, where, 'linked with a library of another folder'], '\n'.join(wrong), '', lg); break
            oa, ob = (p2(p, f'{at}/{tgt}') if a == 0 else ea[-1500:]), (p2(p, f'{p.root}/plain') if b == 0 else eb[-1500:])
            if oa != ob:
                c, ec = p.cargo(False, clean=True); oc = p2(p, f'{p.root}/clean') if c == 0 else ec[-1500:]
                if c != 0: print('GEN invalid', step, what, ec[-1500:]); return
                if oa != oc: differ(what + [how, where], oa, oc, lg); break
                count['old'] += 1; print(f'{step} cargo alone gives an old program here, the tool does not', flush=True)
                for f in now: p.write(f, now[f])
            elif b != 0: print('GEN invalid', step, what, eb[-1500:]); return
    if work: kill(work); work.wait()
    print(f'random{seed}: {step} steps, {count["failing"]} failing builds, {count["old"]} times cargo alone was old, {red} red', flush=True)
def p2(p, tgt):
    o = subprocess.run([f'{tgt}/debug/app{EXE}'], capture_output=True, text=True, encoding='utf8', errors='replace', cwd=p.root); return f'{o.returncode}\n{o.stdout}\n{o.stderr[:500]}'
if __name__ == '__main__': main()
