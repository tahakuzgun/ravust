"""python expand.py <toolchain> <macro library> <derive|bang|attr> <name> <file with old input> <file with new input>
Runs one procedural macro on two inputs with the program that every toolchain brings for rust-analyzer, and shows how the results differ.
The input has to be as rustc hands it over: `cfg` settled, and for a derive without the derive itself."""
import difflib, json, os, re, subprocess, sys, time
T = re.compile(r'''\s+|//[^\n]*|/\*.*?\*/|(?P<s>b?c?r(?P<h>\#*)".*?"(?P=h)|[bc]?"(?:\\.|[^"\\])*")|(?P<l>'(?:[A-Za-z_]\w*)(?!'))|(?P<c>b?'(?:\\.[^']*|[^'\\])')|(?P<n>\d[\w]*(?:\.\d[\w]*)?)|(?P<i>r\#\w+|[A-Za-z_]\w*)|(?P<o>[(\[{])|(?P<e>[)\]}])|(?P<p>.)''', re.S)
OPEN, CLOSE = {'(': 1, '{': 2, '[': 3}, {1: ')', 2: '}', 3: ']', 0: ''}
def tokens(t):
    """Nested lists; doc comments become `#[doc = ".."]`, as rustc does it."""
    t = re.sub(r'(?m)^(\s*)///(?!/)(.*)$', lambda m: m[1] + '#[doc = ' + json.dumps(m[2], ensure_ascii=False) + ']', t); stack = [[]]
    for m in T.finditer(t):
        if m['o']: stack.append([OPEN[m['o']]])
        elif m['e']: g = stack.pop(); stack[-1].append(('g', g[0], g[1:]))
        elif m['i']: stack[-1].append(('i', m['i']))
        elif m['l']: stack[-1] += [('p', "'", 1), ('i', m['l'][1:])]
        elif m['s'] or m['c'] or m['n']: stack[-1].append(('l', m[0]))
        elif m['p']: stack[-1].append(('p', m['p'], int(m.end() < len(t) and t[m.end()] in '!%&*+,-./:;<=>?@^|~$')))
    return stack[0]
def flat(root):
    s = dict(subtree=[], literal=[], punct=[], ident=[], token_tree=[], text=[]); known = {}
    def word(w):
        if w not in known: known[w] = len(s['text']); s['text'].append(w)
        return known[w]
    work = [(0, root)]; s['subtree'] += [0, 0, 0, 0, 0]; n = 1
    while work:
        at, l = work.pop(0); first = len(s['token_tree']); s['token_tree'] += [0] * len(l); s['subtree'][at * 5 + 3:at * 5 + 5] = [first, first + len(l)]
        for k, t in enumerate(l):
            if t[0] == 'g': s['subtree'] += [0, 0, t[1], 0, 0]; work.append((n, t[2])); v = n << 2; n += 1
            elif t[0] == 'l':
                x = t[1]; body, kind = x, 3
                if x[0] == '"': body, kind = x[1:-1], 5
                elif x[0] == "'": body, kind = x[1:-1], 2
                elif x[:2] == "b'": body, kind = x[2:-1], 1
                elif x[:2] == 'b"': body, kind = x[2:-1], 7
                elif x[0] == 'r': h = x.index('"') - 1; body, kind = x[h + 2:len(x) - 1 - h], 6 | h << 8
                elif '.' in x: kind = 4
                s['literal'] += [0, word(body), kind, 0xffffffff]; v = len(s['literal']) // 4 - 1 << 2 | 1
            elif t[0] == 'p': s['punct'] += [0, ord(t[1]), t[2]]; v = len(s['punct']) // 3 - 1 << 2 | 2
            else: raw = t[1].startswith('r#'); s['ident'] += [0, word(t[1][2 * raw:]), int(raw)]; v = len(s['ident']) // 3 - 1 << 2 | 3
            s['token_tree'][first + k] = v
    return s
def text(f):
    def go(at, deep):
        _, _, kind, lo, hi = f['subtree'][at * 5:at * 5 + 5]; out = []
        for v in f['token_tree'][lo:hi]:
            i, tag = v >> 2, v & 3
            if tag == 0: k = f['subtree'][i * 5 + 2]; o = {v: k for k, v in OPEN.items()}.get(k, ''); out.append(o + ('\n' if k == 2 else '') + go(i, deep + 1) + ('\n' if k == 2 else '') + CLOSE[k])
            elif tag == 1: out.append(f"{f['literal'][i * 4 + 2]}|{f['text'][f['literal'][i * 4 + 1]]}|")
            elif tag == 2: c = chr(f['punct'][i * 3 + 1]); out.append(c + ('\n' if c == ';' else ''))
            else: out.append(f['text'][f['ident'][i * 3 + 1]])
        return ' '.join(out)
    return go(0, 0)
if __name__ == '__main__':
    chain, lib, kind, name, old, new = sys.argv[1:7]; home = subprocess.run(['rustc', '+' + chain, '--print', 'sysroot'], capture_output=True, text=True).stdout.strip()
    p = subprocess.Popen([os.path.join(home, 'libexec', 'rust-analyzer-proc-macro-srv.exe')], stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True, encoding='utf8', env=dict(os.environ, RUST_ANALYZER_INTERNALS_DO_NOT_USE='1', PATH=os.path.join(home, 'bin') + os.pathsep + os.environ['PATH']))
    def ask(x): t = time.perf_counter(); p.stdin.write(json.dumps(x) + '\n'); p.stdin.flush(); r = json.loads(p.stdout.readline()); return r, time.perf_counter() - t
    r, s = ask({'ListMacros': {'dylib_path': lib}}); print('first answer after', round(s * 1000), 'ms;', [m[0] for m in r['ListMacros'].get('Ok', [])] or r)
    got = []
    for f in (old, new):
        body = open(f, encoding='utf8').read(); attr = None
        if kind == 'attr': attr, body = body.split('\n====\n')
        r, s = ask({'ExpandMacro': {'lib': lib, 'env': [['CARGO_MANIFEST_DIR', os.getcwd()]], 'current_dir': os.getcwd(), 'macro_body': flat(tokens(body)), 'macro_name': name, 'attributes': flat(tokens(attr)) if attr else None}})
        x = r.get('ExpandMacro', r); print(round(s * 1000, 1), 'ms', 'ok' if 'Ok' in x else x); got.append(text(x['Ok']) if 'Ok' in x else '')
    print('no answer' if not all(got) else 'the same' if got[0] == got[1] else 'different', len(got[0]), len(got[1])); a, b = (g.splitlines() for g in got)
    for l in difflib.unified_diff(a, b, n=2, lineterm=''): print(l[:260])
    p.stdin.close(); p.wait(10)
