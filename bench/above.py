"""After how many of 271 real edits is nothing above compiled, and how many crates otherwise? A fixed measure for every change of the rules in src/interface.rs.
python above.py [other results to compare with]
Reads data/above.tsv and the history of projects/bevy, asks the finished program (RAVUST_EXE), compiles nothing. About five minutes with
an optimized program. The answers go to projects/above-<rules>.tsv; a second file given as an argument shows which edits changed sides."""
import collections, difflib, os, re, shutil, subprocess, sys, tempfile, tomllib
H = os.path.dirname(os.path.abspath(__file__)); P = os.environ.get('ABOVE_PROJECT') or os.path.join(H, 'projects', 'bevy')
TOOL = os.path.abspath(os.environ.get('RAVUST_EXE') or os.path.join(H, '..', 'target', 'release', 'ravust.exe'))
SOFT = ('[same]', '[moved]', '[body]')
def git(*a): return subprocess.run(['git', '-C', P, *a], capture_output=True, check=True).stdout
def hunks(old, new):
    """Every hunk alone in the old text, as in history.py."""
    a, b = old.splitlines(True), new.splitlines(True)
    return [''.join(a[:i] + b[k:l] + a[j:]) for tag, i, j, k, l in difflib.SequenceMatcher(None, a, b, autojunk=False).get_opcodes() if tag != 'equal']

def above(crates, start):
    s = {start}
    while (more := {c for c, (_, on) in crates.items() if on & s} - s): s |= more
    return [start, *sorted(s - {start})]

def definitions(folder):
    """A copy of cargo's registry that holds only what the question "is this a trait?" looks for. The full one is read for every import."""
    names = {n for b, _, fs in os.walk(os.path.join(P, 'crates')) for f in fs if f.endswith('.rs') for n in re.findall(r'\buse\s+(?:::)?(\w+)\s*(?:::|as)', open(os.path.join(b, f), encoding='utf8').read())}
    words = re.compile(r'\b(trait|as|struct|enum|union|type|const|static|fn|mod)\s+((?:r#)?\w+)'); src = os.path.expanduser('~/.cargo/registry/src')
    for r in os.listdir(src):
        for d in os.listdir(os.path.join(src, r)):
            m = re.match(r'(.+?)-\d', d)
            if not m or m[1].replace('-', '_') not in names or m[1].startswith('bevy'): continue
            found = dict.fromkeys(k for b, _, fs in os.walk(os.path.join(src, r, d, 'src')) for f in fs if f.endswith('.rs') for k in words.findall(open(os.path.join(b, f), encoding='utf8', errors='replace').read()))
            to = os.path.join(folder, '.cargo', 'registry', 'src', r, d, 'src'); os.makedirs(to); open(os.path.join(to, 'lib.rs'), 'w', encoding='utf8').write('\n'.join(map(' '.join, found)))

def main():
    rows = [l.rstrip('\n').split('\t') for l in open(os.path.join(H, 'data', 'above.tsv'), encoding='utf8') if not l.startswith('#')]
    d = tempfile.mkdtemp(prefix='above-'); home = os.path.join(d, 'home'); definitions(home); groups = collections.OrderedDict(); answers = {}; compiled = {}
    for r in rows: groups.setdefault((r[0], r[1]), []).append(r)
    q = subprocess.Popen([TOOL, 'coverage'], stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True, encoding='utf8', env={**os.environ, 'USERPROFILE': home, 'HOME': home})
    manifests = {}
    for (c, crate), rs in groups.items():
        if c not in manifests:
            manifests[c] = {}
            for m in git('ls-tree', '-r', '--name-only', c + '~', 'crates').decode().split('\n'):
                if m.endswith('/Cargo.toml') and 'package' in (t := tomllib.loads(git('show', f'{c}~:{m}').decode('utf8'))): manifests[c][t['package']['name']] = (os.path.dirname(m), set(t.get('dependencies', {})) | {x for y in t.get('target', {}).values() for x in y.get('dependencies', {})})
        all_ = manifests[c]; need = above(all_, crate) + sorted(all_[crate][1] & all_.keys() - {crate}); root = os.path.join(d, 'tree'); shutil.rmtree(root, ignore_errors=True); os.makedirs(root)
        subprocess.run(['tar', '-xf', '-', '-C', root], input=subprocess.run(['git', '-C', P, '-c', 'core.autocrlf=false', 'archive', c + '~', *[all_[x][0] for x in need]], capture_output=True, check=True).stdout, check=True)
        q.stdin.write(f'T\t{root}\n' + ''.join(f"C\t{x}\t{all_[x][0]}/src\t{','.join(all_[x][1] & all_.keys())}\n" for x in need))
        for r in rs:
            old = open(os.path.join(root, r[2]), encoding='utf8', newline='').read(); new = git('show', f'{c}:{r[2]}').decode('utf8', 'replace')
            # The path the tool builds itself.
            shown = os.path.join(root, all_[crate][0] + '/src') + r[2][len(all_[crate][0]) + 4:].replace('/', '\\'); b = os.path.join(d, 'new.txt'); open(b, 'w', encoding='utf8', newline='').write(hunks(old, new)[int(r[3])])
            q.stdin.write(f'E\t{crate}\t{shown}\t{b}\n'); q.stdin.flush(); a = q.stdout.readline().rstrip('\n').split('\t'); answers[tuple(r[:4])] = a[0]; compiled[tuple(r[:4])] = (int(a[1]), int(a[-1]))
    q.stdin.close(); shutil.rmtree(d, ignore_errors=True)
    bad = [k for k, v in answers.items() if v.startswith(('unknown', 'not parsed'))]; assert not bad, bad
    kind = {tuple(r[:4]): r[4] for r in rows}; hard = {k for k, v in answers.items() if not v.startswith(SOFT)}
    none = sum(v[1] == 0 for v in compiled.values()); by_name = 'by names, an upper limit'
    print(f'nothing above is compiled: {none} of {len(rows)} edits ({100 * none / len(rows):.1f} %; {by_name} for the others)')
    print(f'crates above that are compiled, per edit: {sum(v[1] for v in compiled.values()) / len(rows):.1f} of {sum(v[0] for v in compiled.values()) / len(rows):.1f} ({by_name})')
    print(f'all crates above are compiled: {len(hard)} of {len(rows)} edits ({100 * len(hard) / len(rows):.1f} %)'); left = collections.Counter(kind[k] or 'kept before' for k in hard); all_ = collections.Counter(kind.values())
    for k, n in all_.most_common(): print(f'{k or "kept before":12} {left[k or "kept before"]:4} of {n}')
    asks = collections.Counter(kind[k] or 'kept before' for k in hard if answers[k].startswith('[asks the compiler')); print(f'of those the compiler decides {sum(asks.values())}:', ', '.join(f'{n} {k}' for k, n in asks.most_common()))
    for k in sorted(k for k, t in kind.items() if t == 'needed' and k not in hard): print('KEPT ALTHOUGH IT IS NEEDED', *k, answers[k])
    out = os.path.join(H, 'projects', 'above-' + os.path.basename(TOOL).removesuffix('.exe') + '.tsv'); os.makedirs(os.path.dirname(out), exist_ok=True); open(out, 'w', encoding='utf8', newline='\n').write(''.join('\t'.join(k) + '\t' + v + '\n' for k, v in answers.items()))
    if len(sys.argv) > 1:
        was = {tuple(l.split('\t')[:4]): l.rstrip('\n').split('\t')[4] for l in open(sys.argv[1], encoding='utf8')}
        for k, v in answers.items():
            if was[k].startswith(SOFT) != v.startswith(SOFT): print(f'{was[k][:44]:44} -> {v[:44]:44}', kind[k], *k)
main()
