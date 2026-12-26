"""What `cargo check` says after random edits, with the tool and with cargo alone: every warning and error, in two checkouts that share a store.

python random_checks.py <folder> <seed> <minutes>     RAVUST_EXE names the tool. Crates and edits are those of `random_edits.py`, without its
`allow(warnings)`. A fifth of the steps has an error in it. `--keep-going`, so that what is said does not depend on which crate was first."""
import os, random, re, shutil, subprocess, sys, time
import random_edits as g
TOP, seed, minutes = g.TOP, g.seed, g.minutes
r = random.Random(seed); w = g.W(r, seed % 2 == 1); top = f'{TOP}/checks{seed}'; shutil.rmtree(top, ignore_errors=True); laid = {'a': {}, 'longer-name': {}}
def files():
    f = {n: t.replace('#![allow(warnings)]\n', '') for n, t in w.files().items()}
    # Warnings that show code of the crate below, and some that name a line only.
    for i, c in w.c.items(): f[f'c{i}/src/lib.rs'] += f'#[deprecated(note = "since {c["items"][0]["v"] if c["items"] else 0}")] pub fn old() {{ }}\n' + ''.join(f'fn uses_old{d}() {{ c{d}::old(); }}\n' for d in c['deps'])
    return f
def lay(at, new):
    time.sleep(.03)
    for f in laid[at]:
        if f not in new: os.remove(f'{top}/{at}/{f}')
    for f in new:
        if new[f] != laid[at].get(f): p = f'{top}/{at}/{f}'; os.makedirs(os.path.dirname(p), exist_ok=True); open(p, 'wb').write(new[f].encode())
    laid[at] = dict(new)
def cargo(at, args, tool):
    e = {k: v for k, v in os.environ.items() if not k.startswith(('RAVUST', 'SCCACHE', 'CARGO_TARGET'))}; tgt = 'with' if tool else 'without'
    e.update({f'GEN_{k}': v for k, v in w.env.items()}, GEN_ASKED='0', RUSTC_WRAPPER=g.TOOL if tool else '', CARGO_TARGET_DIR=f'{top}/{at}/{tgt}', RAVUST_COLD_DIR=f'{top}/store', RAVUST_COLD_PACK='0', RAVUST_COLD_PACKAGES=f'{top}/packages', RAVUST_LOG=f'{top}/log')
    if tool and os.path.exists(f'{top}/log'): os.remove(f'{top}/log')
    o = subprocess.run(['cargo', *args, '--keep-going', '--offline'], cwd=f'{top}/{at}', env=e, capture_output=True, text=True, encoding='utf8', errors='replace')
    said = ['']
    for l in o.stderr.replace(f'\\{tgt}\\', '\\target\\').splitlines():
        if re.match(r'\s*(Checking|Compiling|Finished|Blocking|Locking|Dirty|Fresh)\b', l): continue
        if re.match(r'warning|error', l): said.append('')
        # Of a library and its tests cargo says an equal warning once, beside the one that ended later.
        said[-1] += re.sub(r'\(\d+ duplicates?\)|\(run `cargo.*|; \d+ warnings? emitted| generated \d+ warnings?.*', '', l).rstrip() + '\n'
    return o.returncode, sorted(s for s in said if s.strip() and 'build failed, waiting' not in s)
end = time.time() + minutes * 60; step = 0; old = []
while time.time() < end:
    step += 1; before = w.state(); what = ['first'] if step == 1 else [w.edit() for _ in range(r.choice([1, 1, 2]))]
    if old and r.random() < .15: w.back(r.choice(old)); what = ['back']
    old = (old + [w.state()])[-6:]; new = files()
    if r.random() < .2: x = r.choice([f for f in new if f.endswith('.rs') and f[0] == 'c']); e = r.choice(g.ERRORS); new[x] += f'\n{e}\n'; what.append(f'broken: {x} {e}')
    at = r.choice(['a', 'a', 'a', 'longer-name']); lay(at, new)
    if r.random() < .07: shutil.rmtree(f'{top}/{at}/with', ignore_errors=True); what.append('cleaned')
    args = r.choice([['check'], ['check'], ['check'], ['check', '--all-targets'], ['build']])
    a, b = cargo(at, args, True), cargo(at, args, False); print(f'{step} {what} {at} {" ".join(args)} tool {a[0]} plain {b[0]}, {len(b[1])} messages', flush=True)
    if a != b:
        # Cargo alone from nothing decides.
        shutil.rmtree(f'{top}/{at}/without'); c = cargo(at, args, False)
        if a == c: print('  cargo alone was old'); continue
        print(f'RED step {step}'); print(open(f'{top}/log', encoding='utf8').read() if os.path.exists(f'{top}/log') else '')
        print('--- only with the tool\n' + '\n'.join(s for s in a[1] if s not in c[1])[:3000]); print('--- only with cargo\n' + '\n'.join(s for s in c[1] if s not in a[1])[:3000]); sys.exit(1)
print(f'checks{seed}: {step} steps, nothing')
