"""How often would real edits have been cut off? Walks the last commits of a project; one line per changed library file.
A commit is many edits at once, so this is a lower bound for the edit-run loop. python history.py <project> [commits]"""
import collections, os, subprocess, sys, tempfile
H = os.path.dirname(os.path.abspath(__file__)); TOOL = os.environ.get('RAVUST_EXE') or os.path.join(H, '..', 'target', 'release', 'ravust.exe')
def git(p, *a): return subprocess.run(['git', '-C', p, *a], capture_output=True).stdout
def hunks(old, new):
    """Every hunk of a file applied alone to the old text."""
    import difflib
    a, b = old.splitlines(True), new.splitlines(True)
    for tag, i, j, k, l in difflib.SequenceMatcher(None, a, b, autojunk=False).get_opcodes():
        if tag != 'equal': yield ''.join(a[:i] + b[k:l] + a[j:])
def main():
    """Each edit is applied alone to the crate as it was before the commit."""
    import shutil
    name, n = sys.argv[1], int(sys.argv[2]) if len(sys.argv) > 2 else 300
    p = os.path.join(H, 'projects', name); d = tempfile.mkdtemp(); lines, kinds = [], []
    for c in git(p, 'rev-list', '--no-merges', f'--max-count={n - 1}', 'HEAD').decode().split()[:-1]:
        files = [f for f in git(p, 'diff-tree', '--no-commit-id', '-r', '--diff-filter=M', '--name-only', c).decode().split('\n') if f.endswith('.rs') and '/src/' in f and f.startswith('crates/') and '/tests/' not in f and '/tests.rs' not in f]
        for crate in sorted({f.split('/src/')[0] for f in files}):
            root = os.path.join(d, c[:10], crate.replace('/', '_')); os.makedirs(root)
            tar = subprocess.run(['git', '-C', p, '-c', 'core.autocrlf=false', 'archive', c + '~', crate + '/src'], capture_output=True).stdout
            subprocess.run(['tar', '-xf', '-', '-C', root], input=tar)
            for f in files:
                if not f.startswith(crate + '/src/'): continue
                at = os.path.join(root, *f.split('/')); old = open(at, encoding='utf8', newline='').read(); new = git(p, 'show', f'{c}:{f}').decode('utf8', 'replace')
                for kind, texts in (('file', [new]), ('hunk', list(hunks(old, new))[:40])):
                    for t in texts:
                        b = os.path.join(d, f'{len(lines)}.txt'); open(b, 'w', encoding='utf8', newline='').write(t); lines.append(f'{root}\t{at}\t{b}'); kinds.append(kind)
    out = subprocess.run([TOOL, 'same-interface'], input='\n'.join(lines).encode(), capture_output=True).stdout.decode().split()
    c = collections.Counter(zip(kinds, out))
    for k in ('file', 'hunk'):
        t = sum(v for (a, _), v in c.items() if a == k)
        print(name, k, t, ' '.join(f'{x} {100 * c[k, x] / max(1, t):.0f}%' for x in ('same', 'moved', 'body', 'changed')), flush=True)
    shutil.rmtree(d, ignore_errors=True)
main()
