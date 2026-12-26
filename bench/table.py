"""python table.py <tag> [<tag2> ...]: medians and spread of the edit-build loop; with a trace also where the time went."""
import json, os, statistics as st, sys
H = os.path.dirname(os.path.abspath(__file__))
def load(tag):
    d = {}
    for l in open(os.path.join(H, 'results', f'{tag}.jsonl'), encoding='utf8'):
        x = json.loads(l)
        if not x['held']: d.setdefault((x['project'], x['edit']), []).append(x)
    return d
def med(v): return st.median(v) if v else 0
def cover(units, end):
    """Wall time during which at least one compiler ran."""
    t = 0; last = 0
    for a, b in sorted((u['a'], u['b']) for u in units): t += max(0, b - max(a, last)); last = max(last, b)
    return t
tags = sys.argv[1:]; D = {t: load(t) for t in tags}
for key in D[tags[0]]:
    line = f'{key[0]:8} {key[1]:7}'
    for t in tags:
        v = D[t].get(key, []); w = [x['wall'] for x in v]
        if not w: line += f' | {t}: -'; continue
        line += f' | {t}: {med(w):6.2f} s ({min(w):.2f}-{max(w):.2f}, n={len(w)}) cpu {med([x["cpu"] for x in v]):6.1f}'
        if t == tags[0] and v[0].get('units') is not None:
            crates = med([len(x['units']) for x in v]); cargo = med([x['wall'] - cover(x['units'], x['wall']) for x in v])
            link = med([sum(u['allp'].get('run_linker', u['link']) for u in x['units'] if 'run_linker' in u['allp']) for x in v])
            last = med([max(x['units'], key=lambda u: u['b'])['total'] if x['units'] else 0 for x in v])
            gen = med([sum(u['codegen'] for u in x['units']) for x in v]); front = med([sum(u['total'] - u['codegen'] - u['allp'].get('link', 0) - u['allp'].get('finish_ongoing_codegen', 0) for u in x['units']) for x in v])
            line += f' crates {crates:.0f} cargo {cargo:.2f} front {front:.2f} codegen {gen:.2f} link {link:.2f} last {last:.2f}'
    print(line)
