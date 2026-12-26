"""python shapes.py <repository> [commits]: text only. How often would each promise of "relink, don't rebuild" matter?
Every changed .rs file of a commit is put into one class: only comments and blanks, only doc comments (or those and comments), or code."""
import re, subprocess, sys, collections
repo, n = sys.argv[1], int(sys.argv[2]) if len(sys.argv) > 2 else 300
git = lambda *a: subprocess.run(['git', '-C', repo, *a], capture_output=True, text=True, encoding='utf8', errors='replace').stdout
T = re.compile(r'(?P<doc>//[/!](?!/)[^\n]*|/\*[*!](?![*/]).*?\*/)|(?P<com>//[^\n]*|/\*.*?\*/)|(?P<str>b?c?r(?P<h>#*)".*?"(?P=h)|[bc]?"(?:\\.|[^"\\])*"|b?\'(?:\\.[^\']*|[^\'\\])\')|(?P<ws>\s+)|(?P<x>\w+|.)', re.S)
def parts(t):
    code, doc = [], []
    for m in T.finditer(t):
        if m['doc']: doc.append(m['doc'])
        elif not m['com'] and not m['ws']: code.append(m[0])
    return [c for i, c in enumerate(code) if not (c == ',' and i + 1 < len(code) and code[i + 1] in ')]}')], doc
files, commits = collections.Counter(), collections.Counter()
for c in git('rev-list', '--no-merges', f'--max-count={n}', 'HEAD', '--', '*.rs').split():
    kinds = set()
    for l in git('diff', '--no-renames', '--name-status', c + '~', c, '--', '*.rs').splitlines():
        s, f = l.split('\t')[:2]
        if 'tests/' in f or 'examples/' in f or 'benches/' in f: continue
        if s != 'M': kinds.add('code'); files['code'] += 1; continue
        (a, da), (b, db) = parts(git('show', f'{c}~:{f}')), parts(git('show', f'{c}:{f}'))
        k = 'code' if a != b else 'doc' if da != db else 'comment or layout'
        kinds.add(k); files[k] += 1
    if kinds: commits['code' if 'code' in kinds else 'doc' if 'doc' in kinds else 'comment or layout'] += 1
print(repo, 'commits', dict(commits), 'files', dict(files))
