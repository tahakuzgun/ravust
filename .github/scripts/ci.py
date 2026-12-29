"""What the workflows run on the runners of Windows and Linux. Every command also works on your own computer.

  python .github/scripts/ci.py suites quick 1/4     the first quarter of the suites that guard against a wrong program
  python .github/scripts/ci.py suites all 1/1       every suite
  python .github/scripts/ci.py audit mini2 10       ten random edits in a small workspace, machine code compared with rustc's
  python .github/scripts/ci.py random 4             four minutes of random workspaces and edits, compared with cargo
  python .github/scripts/ci.py compare              ripgrep built by cargo and by Ravust: crates compiled, seconds, what the program prints
  python .github/scripts/ci.py merge <folder>       all results in one file, and a summary for the page of the run
  python .github/scripts/ci.py licenses <file>      the licences of all crates that are part of ravust.exe, as they ask for
  python .github/scripts/ci.py exe                  target/release/ravust.exe as it is given to others, without the paths of this computer
  python .github/scripts/ci.py paths <ravust.exe>   whether a program holds a path of this computer

On Linux the program is `ravust`.
`audit`, `random` and `compare` need a program: `--tool <ravust.exe>`, and `compare` takes `--main <ravust.exe>` as well. `--out <file>` keeps the result as JSON.
The exit code is 1 when something is wrong. Nothing here changes a setting of cargo or touches the store you use every day."""
import argparse, glob, json, os, re, shutil, signal, subprocess, sys, time

WINDOWS = os.name == 'nt'

# With `CI` set, cargo leaves incremental compilation off. The suites are about somebody who edits at a desk, where it is on.
os.environ.pop('CI', None)

HERE = os.path.dirname(os.path.abspath(__file__))
REPO = os.path.dirname(os.path.dirname(HERE))
WORK = os.path.join(os.environ.get('RUNNER_TEMP') or os.path.join(REPO, 'target'), 'ci')

# Seconds of every suite on a Ryzen 9600X (six test threads, Rust 1.101.0). They only decide which suites run together. A suite that is missing
# here counts as 30 seconds and runs in `all`, so nobody can forget one.
SECONDS = dict(
    bins=15, above=23, ahead=40, attack=28, back=60, bodies=25, chain=45, checks=20, cold=51, commands=2, compressed=20, config=3, damage=39, everywhere=40, exact=68,
    first_edit=54, first_use=18, kept_objects=6, later=4, link=22, macros=75, many=23, moved=38, old=30, once=87, os=3, other_targets=3, outside=77, outside_store=32, phone=9,
    places=37, recorded=14, release=13, rest=23, same=13, same_program=86, second=16, settings=43, shared_image=171, stand_in=4, state_above=16,
    stopped=15, store=51, surroundings=46, thinner=3, together=12, uninstall=30, unseen=6, versions=62)
# These fail when Ravust makes a wrong program, or takes something out of a target folder that is needed (`old`). The others are about disk space, commands, settings and speed, and run every night.
QUICK = ['bins', 'above', 'attack', 'back', 'bodies', 'cold', 'damage', 'everywhere', 'exact', 'first_edit', 'kept_objects', 'link', 'macros', 'moved', 'named', 'old', 'once', 'os', 'other_targets', 'others', 'outside',
         'places', 'recorded', 'same_program', 'state_above', 'surroundings', 'unseen']
LONGEST = 900  # A suite that needs more seconds hangs.

# A public project of nine crates and 37 packages, always the same commit (release 15.1.0).
RIPGREP = ('https://github.com/BurntSushi/ripgrep', 'af60c2de9d85e7f3d81c78601669468cf02dabab')
EDITS = [  # what it is, file, the line, what is put behind it. Both edits can be seen in what the program prints.
    ('One function changed, bottom crate', 'crates/globset/src/glob.rs', '    pub fn build(&self) -> Result<Glob, Error> {\n',
     '        if std::env::var_os("RAVUST_PROBE").is_some() { eprintln!("the bottom crate was changed"); }\n'),
    ('One function changed, the program', 'crates/core/main.rs', 'fn run(result: crate::flags::ParseResult<HiArgs>) -> anyhow::Result<ExitCode> {\n',
     '    if std::env::var_os("RAVUST_PROBE").is_some() { eprintln!("the program was changed"); }\n')]


def rust():
    return subprocess.run(['rustc', '-V'], capture_output=True, text=True, check=True).stdout.split()[1]


def run(cmd, log, limit, **more):
    """Exit code and output. When the time is over, this process and what it started are stopped."""
    with open(log, 'wb') as f:
        p = subprocess.Popen(cmd, stdout=f, stderr=subprocess.STDOUT, stdin=subprocess.DEVNULL, start_new_session=not WINDOWS, **more)
        try:
            code = p.wait(limit)
        except subprocess.TimeoutExpired:
            if WINDOWS:
                subprocess.run(['taskkill', '/T', '/F', '/PID', str(p.pid)], capture_output=True)
            else:
                os.killpg(p.pid, signal.SIGKILL)
            p.wait()
            code = 'timeout'
    with open(log, encoding='utf8', errors='replace') as f:
        return code, f.read()


def quiet_folder(name):
    """A temp folder with a long name. The runner's own one has a short name in it (RUNNER~1), which rustc and cargo write in two ways."""
    d = os.path.join(WORK, name)
    os.makedirs(d, exist_ok=True)
    return d


def suites(a):
    known = ['bins', 'os'] + sorted(os.path.basename(f)[:-3] for f in glob.glob(os.path.join(REPO, 'tests', '*.rs')))
    gone = [s for s in QUICK if s not in known]
    if gone:
        sys.exit(f'QUICK in ci.py names suites that do not exist: {gone}')
    part, of = map(int, a.part.split('/'))
    groups = [[] for _ in range(of)]
    for s in sorted(QUICK if a.which == 'quick' else known, key=lambda s: -SECONDS.get(s, 30)):
        min(groups, key=lambda g: sum(SECONDS.get(x, 30) for x in g)).append(s)
    mine = groups[part - 1]
    temp = quiet_folder('temp')
    env = dict(os.environ, TEMP=temp, TMP=temp, TMPDIR=temp, CARGO_TERM_COLOR='never')
    # `os` are the tests of crates/os.
    pick = lambda s: ['-p', 'ravust', '--bins'] if s == 'bins' else ['-p', 'ravust-os', '--lib'] if s == 'os' else ['-p', 'ravust', '--test', s]
    print('suites:', *mine, flush=True)
    own = [s for s in mine if s != 'os']
    if own and subprocess.run(['cargo', 'test', '--locked', '--no-run', *[x for s in own for x in pick(s)]], cwd=REPO, env=env).returncode:
        return [dict(name='the tests do not compile', ok=False, failed=[], passed=0, seconds=0)]
    rows = []
    for s in mine:
        begun = time.time()
        code, text = run(['cargo', 'test', '--locked', '--no-fail-fast', *pick(s)], os.path.join(WORK, 'suite.log'), LONGEST, cwd=REPO, env=env)
        failed = re.findall(r'^test (\S+) .*\bFAILED$', text, re.M)
        rows.append(dict(name=s, ok=code == 0, passed=sum(map(int, re.findall(r'^test result: .*? (\d+) passed', text, re.M))), failed=failed, seconds=round(time.time() - begun)))
        left_out = sum(map(int, re.findall(r'^test result: .*? (\d+) ignored', text, re.M)))
        if code == 'timeout':
            rows[-1]['failed'].append(f'stopped after {LONGEST // 60} minutes')
        print(f"{'ok  ' if code == 0 else 'FAIL'} {s}: {rows[-1]['passed']} passed, {left_out} left out, {rows[-1]['seconds']} s", *failed, flush=True)
        # What a test left out or did on another drive, because this one cannot do it.
        print(*re.findall(r'(?:NOT TESTED|TESTED ELSEWHERE).*\n', text), sep='', end='', flush=True)
        if code != 0:
            print(text, flush=True)
    return rows


def checkout(url, commit, folder):
    if not os.path.exists(folder):
        subprocess.run(['git', 'init', '-q', folder], check=True)
        for c in (['config', 'core.autocrlf', 'false'], ['fetch', '-q', '--depth', '1', url, commit], ['checkout', '-q', '--detach', 'FETCH_HEAD']):
            subprocess.run(['git', *c], cwd=folder, check=True)
    return folder


def audit(a):
    """bench/audit.py with the toolchain that is set here, not with `stable`."""
    bench = os.path.join(REPO, 'bench')
    for d in ('projects', 'target', os.path.join('results', 'raw')):
        os.makedirs(os.path.join(bench, d), exist_ok=True)
    if a.project == 'ripgrep':
        checkout(*RIPGREP, os.path.join(bench, 'projects', 'ripgrep'))
    else:
        subprocess.run([sys.executable, 'mini.py', 'projects'], cwd=bench, check=True)
    code = ("import os, sys; sys.path.insert(0, os.getcwd()); import prepare; e = prepare.env; "
            "prepare.env = lambda more=None: e(dict(more or {}, RUSTUP_TOOLCHAIN=os.environ.get('RUSTUP_TOOLCHAIN') or 'stable')); "
            "import audit; audit.main()")
    seed = a.seed or 1
    env = dict(os.environ, RAVUST_EXE=a.tool, BENCH_PRIORITY='normal', RAVUST_COLD_DIR=quiet_folder('audit-store'), PYTHONIOENCODING='utf8')
    begun = time.time()
    done, text = run([sys.executable, '-u', '-c', code, a.project, '--random', str(a.count), '--seed', str(seed)], os.path.join(WORK, 'audit.log'), a.limit * 60, cwd=bench, env=env)
    print(text, flush=True)
    end = re.search(r"^edits (.*) different programs (\d+)$", text, re.M)
    same = re.search(r"'comparisons': (\d+)", end[1]) if end else None
    ok = done == 0 and bool(same) and end[2] == '0'
    return [dict(name=f'{a.project}, random edits, machine code', ok=ok, passed=int(same[1]) if same else 0, seconds=round(time.time() - begun),
                 failed=[] if ok else [f'seed {seed}: ' + (f'{end[2]} different programs' if end and end[2] != '0' else 'no result')])]


def random(a):
    seed = a.seed or int(os.environ.get('GITHUB_RUN_ID') or time.time()) % 1000000
    top = quiet_folder('random')
    begun = time.time()
    code, text = run([sys.executable, '-u', '-X', 'utf8', os.path.join(REPO, 'bench', 'random_edits.py'), top, str(seed), str(a.minutes)], os.path.join(WORK, 'random.log'), a.minutes * 60 + 600,
                     env=dict(os.environ, RAVUST_EXE=a.tool))
    print(text[-20000:], flush=True)
    end = re.search(r'^random\d+: (\d+) steps, .* (\d+) red$', text, re.M)
    ok = code == 0 and bool(end) and end[1] != '0' and end[2] == '0'
    return [dict(name='random workspaces and edits', ok=ok, passed=int(end[1]) if end else 0, failed=[] if ok else [f'seed {seed}'], seconds=round(time.time() - begun))]


def rest(temp, store):
    """Until the work that Ravust does after a build has ended."""
    # Neither of them is there on the other system.
    if WINDOWS:
        import msvcrt
    else:
        import fcntl
    def busy():
        if os.path.exists(os.path.join(store, 'new')):
            return True
        for f in glob.glob(os.path.join(temp, 'ravust-worker-*')):
            try:
                with open(f, 'r+b') as h:
                    if WINDOWS:
                        msvcrt.locking(h.fileno(), msvcrt.LK_NBLCK, 1)
                        msvcrt.locking(h.fileno(), msvcrt.LK_UNLCK, 1)
                    else:
                        fcntl.flock(h, fcntl.LOCK_EX | fcntl.LOCK_NB)
            except OSError:
                return True
        return False
    end = time.time() + 180
    time.sleep(1)
    while busy() and time.time() < end:
        time.sleep(.5)


def compare(a):
    tools = [('cargo', None)] + ([('main', os.path.abspath(a.main))] if a.main else []) + [('this', a.tool)]
    source = checkout(*RIPGREP, os.path.join(WORK, 'ripgrep'))
    subprocess.run(['cargo', 'fetch', '--locked'], cwd=source, check=True)
    steps, said, bad = {}, {}, []
    for who, tool in tools:
        top = os.path.join(WORK, 'compare', who)
        shutil.rmtree(top, ignore_errors=True)
        store, temp = os.path.join(top, 'store'), os.path.join(top, 'temp')
        os.makedirs(temp)
        env = {k: v for k, v in os.environ.items() if not k.startswith(('RAVUST', 'SCCACHE', 'RUSTC', 'RUSTFLAGS', 'CARGO_TARGET', 'CARGO_BUILD'))}
        env.update(TEMP=temp, TMP=temp, TMPDIR=temp, CARGO_TERM_COLOR='never', RUSTC_WRAPPER=tool or '', RAVUST_COLD_DIR=store)
        for d in ('one', 'two'):
            shutil.copytree(source, os.path.join(top, d))
        for step, folder, edit in [('First build', 'one', None), ('A second folder', 'two', None)] + [(e[0], 'two', e[1:]) for e in EDITS]:
            at = os.path.join(top, folder)
            if edit:
                f, line, new = edit
                with open(os.path.join(at, f), encoding='utf8', newline='') as h:
                    text = h.read()
                assert text.count(line) == 1, (f, line)
                with open(os.path.join(at, f), 'w', encoding='utf8', newline='') as h:
                    h.write(text.replace(line, line + new))
            begun = time.time()
            code, text = run(['cargo', 'build', '--offline', '--locked', '--message-format=json-render-diagnostics'], os.path.join(top, 'build.log'), 1200, cwd=at, env=env)
            wall = time.time() - begun
            if code:
                print(text[-6000:], flush=True)
                if who == 'cargo':
                    sys.exit('cargo alone cannot build the project')
                steps.setdefault(step, {})[who] = None
                if who == 'this':
                    bad.append(f'{step}: the build fails')
                continue
            if tool:
                o = subprocess.run([tool, 'why', '--json'], cwd=at, env=env, capture_output=True, text=True, encoding='utf8')
                count = sum(c['what'].startswith('compiled') for c in json.loads(o.stdout)['crates'])
            else:
                units = [json.loads(l) for l in text.splitlines() if l.startswith('{')]
                count = sum(u.get('reason') == 'compiler-artifact' and not u['fresh'] for u in units)
            steps.setdefault(step, {})[who] = dict(crates=count, seconds=round(wall, 1))
            o = [subprocess.run([os.path.join(at, 'target', 'debug', 'rg.exe' if WINDOWS else 'rg'), *args], cwd=source, env=dict(env, RAVUST_PROBE='1'), capture_output=True, text=True, encoding='utf8')
                 for args in (['--version'], ['--sort', 'path', '-g', '*.rs', '-c', r'fn \w+'], ['--sort', 'path', '-n', 'unsafe', 'crates'])]
            said[who, step] = [(x.returncode, x.stdout, x.stderr) for x in o]
            if who == 'this' and said[who, step] != said['cargo', step]:
                bad.append(f'{step}: the program prints something else')
            print(f'{who:6} {step}: {count} crates compiled, {wall:.1f} s', flush=True)
            if tool:
                rest(temp, store)
    if not any('changed' in e for _, _, e in said['cargo', EDITS[-1][0]]):
        sys.exit('the edits cannot be seen in what the program prints, so this compares nothing')
    return [dict(name='ripgrep prints the same as with cargo', ok=not bad, passed=sum(k[0] == 'this' for k in said) - len(bad), failed=bad, seconds=0)], [dict(step=s, **v) for s, v in steps.items()]


def merge(a):
    all = dict(rows=[], compare=[], compare_linux=[])
    for f in sorted(glob.glob(os.path.join(a.folder, '**', '*.json'), recursive=True)):
        with open(f, encoding='utf8') as h:
            one = json.load(h)
        all['rows'] += [dict(r, rust=one['rust']) for r in one['rows']]
        table = 'compare_linux' if one['rust'].endswith('Linux') else 'compare'
        all[table] = one.get('compare') or all[table]
    red = [r for r in all['rows'] if not r['ok']]
    text = [f"{sum(r['passed'] for r in all['rows'])} tests and comparisons passed, {len(red)} groups failed.", '']
    if red:
        text += ['| Failed | Rust | |', '|---|---|---|'] + [f"| {r['name']} | {r['rust']} | {', '.join(r['failed'])[:500]} |" for r in red] + ['']
    for title, table in (('ripgrep', all['compare']), ('ripgrep on Linux', all['compare_linux'])):
        if not table:
            continue
        names = [n for n in ('cargo', 'main', 'this') if n in table[0]]
        cell = lambda c: f"{c['crates']} crates, {c['seconds']} s" if c else 'failed'
        text += [f'| {title} | ' + ' | '.join(names) + ' |', '|---' * (len(names) + 1) + '|'] + [f"| {s['step']} | " + ' | '.join(cell(s.get(n)) for n in names) + ' |' for s in table] + ['']
    print('\n'.join(text))
    if os.environ.get('GITHUB_STEP_SUMMARY'):
        with open(os.environ['GITHUB_STEP_SUMMARY'], 'a', encoding='utf8') as h:
            h.write('\n'.join(text))
    if a.out:
        with open(a.out, 'w', encoding='utf8') as h:
            json.dump(all, h)


def licenses(a):
    """BSD and MIT ask that their text goes with the program."""
    said = subprocess.run(['cargo', 'metadata', '--format-version', '1', '--locked', '--filter-platform', 'x86_64-pc-windows-msvc'], cwd=REPO, capture_output=True, text=True, encoding='utf8', check=True)
    parts = []
    for p in sorted(json.loads(said.stdout)['packages'], key=lambda p: (p['name'], p['version'])):
        if not p['source']:
            continue
        top = os.path.dirname(p['manifest_path'])
        texts = [f for f in glob.glob(os.path.join(top, '**', '*'), recursive=True) if re.match(r'(LICEN[CS]E|COPYING|NOTICE|UNLICENSE)', os.path.basename(f), re.I) and os.path.isfile(f)]
        if not texts:
            print(f"::warning::{p['name']} {p['version']} brings no text of its licence ({p['license']})")
        parts.append(f"{'=' * 80}\n{p['name']} {p['version']}, {p['license']}, {p['repository'] or ''}\n")
        for f in sorted(texts):
            with open(f, encoding='utf8', errors='replace') as h:
                parts.append(f'--- {os.path.relpath(f, top)}\n{h.read().strip()}\n')
    with open(a.file, 'w', encoding='utf8', newline='\n') as h:
        h.write('ravust.exe holds code from these packages.\n\n' + '\n'.join(parts))


def home(var, name):
    return os.environ.get(var) or os.path.join(os.path.expanduser('~'), name)


def exe(a):
    """rustc writes the path of a source file into every message about a panic. When two of these fit, it takes the last one."""
    names = [(os.path.expanduser('~'), 'home'), (home('CARGO_HOME', '.cargo'), 'cargo'), (home('RUSTUP_HOME', '.rustup'), 'rustup'), (REPO, 'ravust')]
    env = dict(os.environ, CARGO_ENCODED_RUSTFLAGS='\x1f'.join(f'--remap-path-prefix={path}={name}' for path, name in names))
    if subprocess.run(['cargo', 'build', '--release', '--locked', '--bin', 'ravust'], cwd=REPO, env=env).returncode:
        sys.exit(1)
    target = os.environ.get('CARGO_TARGET_DIR') or os.path.join(REPO, 'target')
    a.file = os.path.join(target, 'release', 'ravust.exe')
    paths(a)


def paths(a):
    """In any case of the letters, with both kinds of slashes, single and double, and with one or two bytes for a letter."""
    plain = lambda b: re.sub(rb'[\\/]+', rb'\\', b.replace(b'\0', b'').lower())
    with open(a.file, 'rb') as h:
        text = plain(h.read())
    folders = {os.path.expanduser('~'), home('CARGO_HOME', '.cargo'), home('RUSTUP_HOME', '.rustup'), REPO, *(os.environ[v] for v in ('RUNNER_TEMP', 'TEMP', 'CARGO_TARGET_DIR') if os.environ.get(v))}
    found = {m.group().decode(errors='replace') for f in folders for m in re.finditer(re.escape(plain(f.encode())) + rb'[ -~]{0,80}', text)}
    if found:
        sys.exit('\n'.join([f'{a.file} holds paths of this computer:', *sorted(found)[:40]]))
    print(f'{a.file} holds no path of this computer. Looked for: ' + ', '.join(sorted(folders)))


def main():
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    c = p.add_subparsers(dest='what', required=True)
    x = c.add_parser('suites'); x.add_argument('which', choices=['quick', 'all']); x.add_argument('part'); x.set_defaults(do=suites)
    x = c.add_parser('audit'); x.add_argument('project', choices=['mini', 'mini2', 'ripgrep']); x.add_argument('count', type=int); x.add_argument('--limit', type=int, default=60, help='minutes'); x.set_defaults(do=audit)
    x = c.add_parser('random'); x.add_argument('minutes', type=int); x.set_defaults(do=random)
    x = c.add_parser('compare'); x.add_argument('--main'); x.set_defaults(do=compare)
    for n in ('audit', 'random'):
        c.choices[n].add_argument('--seed', type=int)
    x = c.add_parser('merge'); x.add_argument('folder'); x.set_defaults(do=merge)
    x = c.add_parser('licenses'); x.add_argument('file'); x.set_defaults(do=licenses)
    c.add_parser('exe').set_defaults(do=exe)
    x = c.add_parser('paths'); x.add_argument('file'); x.set_defaults(do=paths)
    for n, x in c.choices.items():
        x.add_argument('--out')
        if n in ('audit', 'random', 'compare'):
            x.add_argument('--tool', required=True)
    a = p.parse_args()
    if a.what in ('merge', 'licenses', 'exe', 'paths'):
        return a.do(a)
    if hasattr(a, 'tool'):
        a.tool = os.path.abspath(a.tool)
    os.makedirs(WORK, exist_ok=True)
    r = a.do(a)
    rows, table = r if isinstance(r, tuple) else (r, None)
    if a.out:
        with open(a.out, 'w', encoding='utf8') as h:
            json.dump(dict(rust=rust() + ('' if WINDOWS else ', Linux'), rows=rows, compare=table), h)
    red = [r for r in rows if not r['ok']]
    print('all of it passed' if not red else 'FAILED: ' + '; '.join(f"{r['name']} {' '.join(r['failed'])}" for r in red))
    sys.exit(bool(red))


if __name__ == '__main__':
    main()
