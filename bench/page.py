"""The table of the README: the same steps in several projects with cargo alone, with sccache, and with this tool.

  python page.py prepare <folder>                                      fetches projects and packages (needs the internet)
  python page.py run <folder> --tool <exe> --sccache <exe>             builds, hours; stop it whenever you like and start it again
  python page.py table <folder> [<folder of another computer> ...]     the table as Markdown

Every build is one line in <folder>/results.jsonl. A run that was stopped goes on with the block of steps it was in.
--away waits until nobody has touched the computer for five minutes, and repeats a build during which somebody came back.
--local <file.json> adds projects that are not public; see `local()`.

What is fair: sccache has its best settings (folders of both checkouts as base, crates of the project included), its server runs all
the time and its processor time counts. What this tool does after a build, compressing, is waited for and stands in a column of its own.
"""
import argparse, ctypes, ctypes.wintypes as w, hashlib, importlib.util, json, os, platform, shutil, statistics, stat, subprocess, sys, time
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import run

BODY = '\n    std::hint::black_box({n}u64);'
PROJECTS = {
    'ripgrep': dict(title='ripgrep', url='https://github.com/BurntSushi/ripgrep', base='15.1.0', edit=('crates/globset/src/glob.rs', '    pub fn build(&self) -> Result<Glob, Error> {')),
    'native': dict(title='small program with C libraries (aws-lc-rs, git2)', files={'Cargo.toml': '[package]\nname = "native"\nversion = "0.1.0"\nedition = "2024"\n\n[dependencies]\naws-lc-rs = "1"\ngit2 = "0.20"\n\n[workspace]\n',
        'src/main.rs': 'fn main() {\n    let sum = aws_lc_rs::digest::digest(&aws_lc_rs::digest::SHA256, b"text");\n    println!("{sum:?} {:?}", git2::Version::get());\n}\n', '.gitignore': '/target\n'},
        other=('src/main.rs', 'b"text"', 'b"another text"'), edit=('src/main.rs', 'fn main() {'), env={'AWS_LC_SYS_PREBUILT_NASM': '1'}),
    'miniserve': dict(title='miniserve, a web server', url='https://github.com/svenstaro/miniserve', base='v0.35.0', edit=('src/main.rs', 'fn main() -> Result<()> {')),
    'alacritty': dict(title='Alacritty, a desktop app', url='https://github.com/alacritty/alacritty', base='v0.17.0', edit=('alacritty_terminal/src/grid/mod.rs', '    pub fn clear_history(&mut self) {')),
    'nushell': dict(title='nushell', url='https://github.com/nushell/nushell', base='0.118.0', edit=('crates/nu-protocol/src/span.rs', '    pub fn from_row_column(row: usize, col: usize, contents: &str) -> Span {')),
    'game': dict(title='a small game on Bevy', files={'Cargo.toml': '[package]\nname = "game"\nversion = "0.1.0"\nedition = "2024"\n\n[dependencies]\nbevy = "0.20.1"\n\n[workspace]\n',
        'src/main.rs': 'use bevy::prelude::*;\n\nfn main() {\n    App::new().add_plugins(DefaultPlugins).add_systems(Startup, setup).add_systems(Update, turn).run();\n}\n\nfn setup(mut commands: Commands) {\n    commands.spawn(Camera2d);\n    commands.spawn(Sprite::from_color(Color::WHITE, Vec2::splat(64.0)));\n}\n\nfn turn(time: Res<Time>, mut all: Query<&mut Transform, With<Sprite>>) {\n    for mut t in &mut all { t.rotate_z(time.delta_secs()); }\n}\n', '.gitignore': '/target\n'},
        other=('src/main.rs', 'splat(64.0)', 'splat(96.0)'), edit=('src/main.rs', 'fn setup(mut commands: Commands) {')),
}
BACK = 20  # The other branch of a public project is so many commits before the release.
TOOLS = ('plain', 'sccache', 'ours')
STEPS = [('nothing', 'First build on the computer'), ('second', 'Second folder'), ('other', 'Another branch, first time'), ('back', 'Back to a branch that was built'), ('edit', 'One line changed'), ('undo', 'The line taken back'),
         ('fresh', 'Nothing changed'), ('tests', 'Tests, first time'), ('tests-edit', 'Tests, one line changed')]
LONG = ('nothing', 'second', 'other', 'tests')

k = run.k
def git(where, *a): return subprocess.run(['git', '-C', where, *a], check=True, capture_output=True, text=True).stdout.strip()
def gone(d):
    """Deletes a folder; files of git are read-only, and a virus scanner may hold a new one for a moment."""
    def again(f, p, e): os.chmod(p, stat.S_IWRITE); f(p)
    for i in range(60):
        if not os.path.lexists(d): return
        try: shutil.rmtree(d, onerror=again); return
        except OSError: time.sleep(1)
    sys.exit(f'{d} cannot be deleted')
def on_disk(*folders):
    """Bytes the files take on the disk after compression. A file with several names counts once."""
    seen, total = set(), 0
    k.GetCompressedFileSizeW.restype = w.DWORD
    for d in folders:
        for r, _, fs in os.walk(d):
            for f in fs:
                p = '\\\\?\\' + os.path.abspath(os.path.join(r, f))
                try: s = os.stat(p)
                except OSError: continue
                if s.st_nlink > 1:
                    if s.st_ino in seen: continue
                    seen.add(s.st_ino)
                high = w.DWORD(); low = k.GetCompressedFileSizeW(p, ctypes.byref(high)); total += low + (high.value << 32)
    return total
def last_touch():
    """Seconds since somebody used mouse or keyboard."""
    class L(ctypes.Structure): _fields_ = [('size', w.UINT), ('at', w.DWORD)]
    l = L(ctypes.sizeof(L), 0); ctypes.windll.user32.GetLastInputInfo(ctypes.byref(l)); return ((k.GetTickCount() - l.at) & 0xffffffff) / 1000

def local(file):
    """{"name": {"title", "path", "base", "other", "edit": [file, line], "build": "-p app", "env": {}, "arguments": "file.py"}}. `path` is a
    repository; `arguments` a script whose `arguments(checkout)` gives more words for cargo."""
    more = json.load(open(file, encoding='utf8')) if file else {}
    for p in more.values():
        if p.get('arguments'):
            spec = importlib.util.spec_from_file_location('arguments', p['arguments']); m = importlib.util.module_from_spec(spec); spec.loader.exec_module(m); p['arguments'] = m.arguments
    return more

def prepare(root, names):
    env = dict(os.environ, CARGO_HOME=os.path.join(root, 'cargo-home'), RUSTC_WRAPPER='', RUSTUP_TOOLCHAIN='stable'); os.makedirs(env['CARGO_HOME'], exist_ok=True)
    known = os.path.join(root, 'projects.json'); done = json.load(open(known, encoding='utf8')) if os.path.exists(known) else {}
    for n in names:
        p = PROJECTS[n]; d = os.path.join(root, 'projects', n)
        if n in done: continue
        gone(d); os.makedirs(d); fetch = ['cargo', 'fetch', '--locked', '--target', 'x86_64-pc-windows-msvc']
        if 'url' in p:
            subprocess.run(['git', 'clone', '-q', '-c', 'core.autocrlf=false', p['url'], d], check=True); base = git(d, 'rev-parse', p['base'] + '^{commit}'); other = git(d, 'rev-parse', f'{base}~{BACK}')
            for c in (other, base): git(d, 'checkout', '-q', '--detach', c); subprocess.run(fetch, cwd=d, env=env, check=True)
        else:
            for f, text in p['files'].items(): f = os.path.join(d, f); os.makedirs(os.path.dirname(f), exist_ok=True); open(f, 'w', newline='\n').write(text)
            subprocess.run(['cargo', 'generate-lockfile'], cwd=d, env=env, check=True); subprocess.run(fetch, cwd=d, env=env, check=True); git(d, 'init', '-q'); git(d, 'config', 'core.autocrlf', 'false')
            def commit(m): git(d, 'add', '-A'); git(d, '-c', 'user.name=bench', '-c', 'user.email=bench@localhost', 'commit', '-qm', m); return git(d, 'rev-parse', 'HEAD')
            base = commit('base'); f, a, b = p['other']; f = os.path.join(d, f); text = open(f, newline='').read(); assert text.count(a) == 1; open(f, 'w', newline='\n').write(text.replace(a, b)); other = commit('other'); git(d, 'checkout', '-q', '--detach', base)
        file, line = p['edit']
        for c in (other, base): assert git(d, 'show', f'{c}:{file}').count(line + '\n') == 1, (n, 'the line for the edit is not there once')
        done[n] = dict(base=base, other=other); json.dump(done, open(known, 'w', encoding='utf8'), indent=1); print(n, base[:12], other[:12], flush=True)

class Server:
    """sccache's server in a job of its own. It lives as long as the builds of one project, and its processor time counts."""
    def __init__(self, exe, env):
        self.job = k.CreateJobObjectW(None, None); limit = (ctypes.c_byte * 144)(); limit[17] = 0x20; k.SetInformationJobObject(w.HANDLE(self.job), 9, limit, 144)
        subprocess.run([exe, '--stop-server'], env=env, capture_output=True)
        self.exe, self.env = exe, env; self.p = subprocess.Popen([exe], env=dict(env, SCCACHE_START_SERVER='1', SCCACHE_NO_DAEMON='1'), stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, stdin=subprocess.DEVNULL, creationflags=0x08000000)
        k.AssignProcessToJobObject(w.HANDLE(self.job), w.HANDLE(int(self.p._handle))); time.sleep(2)
        if self.p.poll() is not None: sys.exit('the server of sccache does not start')
    def used(self): a = run.ACC(); k.QueryInformationJobObject(w.HANDLE(self.job), 1, ctypes.byref(a), ctypes.sizeof(a), None); return (a.user + a.kernel) / 1e7
    def stop(self): subprocess.run([self.exe, '--stop-server'], env=self.env, capture_output=True); k.CloseHandle(w.HANDLE(self.job)); self.p.wait(30)

class Series:
    """All steps of one project with one tool."""
    def __init__(self, a, name, p, tool):
        self.a, self.name, self.p, self.tool = a, name, p, tool; self.root = a.folder
        self.work = os.path.join(self.root, 'work', f'{name}-{tool}'); self.store = os.path.join(self.work, 'store'); self.one, self.two = (os.path.join(self.work, d) for d in ('one', 'two')); self.server = None
        self.version = a.versions[tool]; self.file = os.path.join(self.root, 'results.jsonl'); self.kept = [r for r in load(self.file) if (r['project'], r['tool'], r['version']) == (name, tool, self.version)]
    def has(self, step): return [r for r in self.kept if r['step'] == step]
    def write(self, **r):
        r = dict(project=self.name, title=self.p['title'], tool=self.tool, version=self.version, computer=self.a.computer, **r, at=time.strftime('%Y-%m-%d %H:%M:%S')); self.kept.append(r)
        with open(self.file, 'a', encoding='utf8') as f: f.write(json.dumps(r) + '\n')
    def env(self, where):
        e = {n: v for n, v in os.environ.items() if not n.startswith(('SCCACHE', self.a.prefix, 'CARGO', 'RUSTC', 'RUSTFLAGS')) and n != 'CI'}
        e |= dict(CARGO_HOME=self.p.get('cargo-home') or os.path.join(self.root, 'cargo-home'), RUSTC_WRAPPER='', RUSTUP_TOOLCHAIN='stable', CARGO_TERM_COLOR='never', CARGO_NET_OFFLINE='true', CARGO_TARGET_DIR=os.path.join(where, 'target'), CARGO_BUILD_JOBS=str(os.cpu_count()))
        e |= self.p.get('env', {})
        if self.tool == 'sccache': e |= dict(RUSTC_WRAPPER=self.a.sccache, SCCACHE_DIR=self.store, SCCACHE_CACHE_SIZE='100G', SCCACHE_SERVER_PORT='4999', SCCACHE_BASEDIRS=self.one + ';' + self.two, SCCACHE_ALLOW_INCREMENTAL='cache', SCCACHE_IDLE_TIMEOUT='0')
        if self.tool == 'ours': e |= {'RUSTC_WRAPPER': self.a.tool, self.a.prefix + 'COLD_DIR': self.store, self.a.prefix + 'COLD_GB': '100', self.a.prefix + 'COLD_PACK': '0', **self.p.get('env-ours', {})}
        return e
    def build(self, step, where, what='build'):
        """`step` None: not measured, only to get to a known state. False: somebody came back, and the build does not count."""
        log = os.path.join(self.work, f'{step or "settle"}.txt'); command = ['cargo', *what.split(), *self.p.get('build', '').split(), *(self.p['arguments'](where) if self.p.get('arguments') else [])]
        while self.a.away and last_touch() < 300: time.sleep(10)
        before = self.server.used() if self.server else 0; begun = time.time()
        code, wall, cpu, processes, others, held = run.run(command, where, self.env(where), log, 0x20)
        touched = self.a.away and last_touch() < time.time() - begun
        server = self.server.used() - before if self.server else 0; others = max(0.0, others - server / (wall * run.CORES))
        if code: sys.exit(f'{self.name} {self.tool} {step}: the build failed, see {log}')
        after = self.compress()
        if not step: return True
        # A long build is not made again; its line says that somebody was there.
        if touched and step not in LONG: print('  somebody came back, again', flush=True); return False
        self.write(step=step, wall=round(wall, 2), cpu=round(cpu + server, 2), after_wall=after[0], after_cpu=after[1], processes=processes, others=round(others, 3), held=bool(held or touched))
        print(f'  {self.name} {self.tool:8}{step:11}{wall:8.1f} s {cpu + server:8.1f} processor s, others {others:.0%}', flush=True)
        return True
    def compress(self):
        """What the tool does after a build, when the computer has nothing to do."""
        if self.tool != 'ours': return 0, 0
        code, wall, cpu, *_ = run.run([self.a.tool, 'tidy-store', self.store], self.work, self.env(self.one), None, 0x40); return round(wall, 1), round(cpu, 1)
    def enough(self, step, most=3):
        """Short steps three times, long ones less often."""
        r = self.has(step); return len(r) >= most or bool(r) and r[0]['wall'] > 600 or len(r) >= 2 and r[0]['wall'] > 240
    def edit(self):
        file, line = self.p['edit']; f = os.path.join(self.two, file); text = open(f, encoding='utf8', newline='').read(); end = '\r\n' if line + '\r\n' in text else '\n'
        assert text.count(line + end) == 1, (self.name, 'the line for the edit'); body = BODY.format(n=1000 + int(time.time()) % 1_000_000).replace('\n', end); open(f, 'w', encoding='utf8', newline='').write(text.replace(line + end, line + body + end))
    def undo(self): git(self.two, 'checkout', '-q', '--', '.')
    def run(self):
        done = {r['block'] for r in self.kept if r['step'] == 'done'}
        blocks = [b for b in ('nothing', 'second', 'edit', 'branch', 'tests', 'size') if b not in done]
        if not blocks: return
        print(f'{self.name} {self.tool}: {", ".join(blocks)}', flush=True)
        if blocks[0] == 'nothing':
            gone(self.work); os.makedirs(self.store)
            for d in (self.one, self.two): subprocess.run(['git', 'clone', '-q', '--local', '--no-checkout', '-c', 'core.autocrlf=false', self.p.get('path') or os.path.join(self.root, 'projects', self.name), d], check=True); git(d, 'checkout', '-q', '--detach', self.p['base'])
        if self.tool == 'sccache': self.server = Server(self.a.sccache, self.env(self.one))
        try:
            for b in blocks:
                if b not in ('nothing', 'second', 'size'): self.undo(); git(self.two, 'checkout', '-q', '--detach', self.p['base']); self.build(None, self.two)
                getattr(self, 'block_' + b)(); self.write(step='done', block=b)
        finally:
            if self.server: self.server.stop()
        gone(self.work)
    def block_nothing(self):
        if not self.has('nothing'): gone(os.path.join(self.one, 'target')); self.build('nothing', self.one)
        while not self.enough('fresh'): self.build('fresh', self.one)
    def block_second(self):
        while not self.enough('second'): gone(os.path.join(self.two, 'target')); self.build('second', self.two)
    def block_edit(self):
        while not self.enough('edit', 4): self.undo(); self.edit(); self.build('edit', self.two)
        while not self.has('undo'):
            self.undo()
            if self.build('undo', self.two): break
            self.edit(); self.build(None, self.two)
    def block_branch(self):
        def go(c, step): git(self.two, 'checkout', '-q', '--detach', c); return self.build(step, self.two)
        go(self.p['other'], None if self.has('other') else 'other'); at = 1
        while not self.enough('back', 4): go((self.p['other'], self.p['base'])[at], 'back'); at = 1 - at
    def block_tests(self):
        what = 'test --no-run'; self.build(None if self.has('tests') else 'tests', self.two, what)
        while not self.enough('tests-edit'): self.undo(); self.edit(); self.build('tests-edit', self.two, what)
    def block_size(self):
        targets = [os.path.join(d, 'target') for d in (self.one, self.two)]; self.write(step='size', store=on_disk(self.store), targets=on_disk(*targets), all=on_disk(self.store, *targets))

def load(file):
    if not os.path.exists(file): return []
    out = []
    for l in open(file, encoding='utf8'):
        try: out.append(json.loads(l))
        except ValueError: pass  # The last line of a run that was stopped.
    return out

def table(folders, out=sys.stdout):
    say = lambda text='': print(text, file=out)
    for folder in folders:
        rows = load(os.path.join(folder, 'results.jsonl'))
        if not rows: continue
        c = rows[-1]['computer']; say(f"\n## {c['processor']}, {c['cores']} threads, {c['memory']} GB\n\n{c['system']}, {c['rustc']}, {rows[0]['at'][:10]}. Seconds on the clock (processor seconds), median of the runs, with the range when it is wide.\n")
        for name in dict.fromkeys(r['project'] for r in rows):
            last = {t: next((r['version'] for r in reversed(rows) if (r['project'], r['tool']) == (name, t)), None) for t in TOOLS}
            of = lambda t, s: [r for r in rows if (r['project'], r['tool'], r['step'], r['version']) == (name, t, s, last[t])]
            say(f"### {next(r['title'] for r in rows if r['project'] == name)}\n\n| Step | cargo | sccache | ours | ours against cargo | ours against sccache |\n|---|---:|---:|---:|---:|---:|")
            for step, title in STEPS:
                cells, mid = [], {}
                for t in TOOLS:
                    v = [r for r in of(t, step) if not r['held']] or of(t, step)
                    if not v: cells.append('-'); continue
                    clock = [r['wall'] for r in v]; mid[t] = statistics.median(clock); f = (lambda x: f'{x:.0f}') if mid[t] >= 100 else (lambda x: f'{x:.1f}')
                    wide = f' [{f(min(clock))}-{f(max(clock))}]' if len(v) > 1 and max(clock) - min(clock) > 0.15 * mid[t] else ''
                    cells.append(f"{f(mid[t])}{wide} ({f(statistics.median(r['cpu'] for r in v))}){' *' if any(r['others'] > 0.08 or r['held'] for r in v) else ''}")
                times = [f"{mid[t] / mid['ours']:.1f}x" if t in mid and 'ours' in mid else '-' for t in ('plain', 'sccache')]
                say(f"| {title} | {' | '.join(cells + times)} |")
            for what, title in (('store', 'Store on the disk, GB'), ('all', 'Store and two target folders, GB')):
                s = [of(t, 'size')[-1:] for t in TOOLS]; say(f"| {title} | " + ' | '.join(f"{x[0][what] / 1e9:.2f}" if x else '-' for x in s) + ' | | |')
            after = [r['after_wall'] for r in of('ours', 'nothing')]
            if after: say(f"\nAfter the first build this tool compressed for {after[0]:.0f} s, at the lowest priority.")
            say()
    say('\\* other programs used more than 8 % of the processor.')

def computer():
    import winreg
    cpu = winreg.QueryValueEx(winreg.OpenKey(winreg.HKEY_LOCAL_MACHINE, r'HARDWARE\DESCRIPTION\System\CentralProcessor\0'), 'ProcessorNameString')[0].strip()
    class M(ctypes.Structure): _fields_ = [('size', w.DWORD), ('load', w.DWORD), ('all', ctypes.c_uint64), ('rest', ctypes.c_uint64 * 6)]
    m = M(ctypes.sizeof(M)); k.GlobalMemoryStatusEx(ctypes.byref(m)); rustc = subprocess.run(['rustc', '--version'], capture_output=True, text=True, env=dict(os.environ, RUSTUP_TOOLCHAIN='stable')).stdout.split()
    return dict(processor=cpu, cores=os.cpu_count(), memory=round(m.all / 2 ** 30), system=f'Windows {platform.version()}', rustc=' '.join(rustc[:2]))

if __name__ == '__main__':
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter); p.add_argument('what', choices=('prepare', 'run', 'table')); p.add_argument('folder', nargs='+'); p.add_argument('--tool'); p.add_argument('--sccache')
    p.add_argument('--projects', default=''); p.add_argument('--tools', default='ours,sccache,plain'); p.add_argument('--local'); p.add_argument('--away', action='store_true'); p.add_argument('--least-free', type=int, default=30, help='GB'); a = p.parse_args()
    if a.what == 'table': table(a.folder); sys.exit()
    a.folder = os.path.abspath(a.folder[0]); more = local(a.local); names = a.projects.split(',') if a.projects else [*PROJECTS, *more]
    if a.what == 'prepare': prepare(a.folder, [n for n in names if n in PROJECTS]); sys.exit()
    a.tool, a.sccache = os.path.abspath(a.tool), os.path.abspath(a.sccache); a.prefix = os.path.basename(a.tool).split('.')[0].split('-')[0].upper() + '_'; a.computer = computer()
    sccache = subprocess.run([a.sccache, '--version'], capture_output=True, text=True).stdout.strip(); a.versions = dict(plain=a.computer['rustc'], sccache=sccache, ours=hashlib.sha256(open(a.tool, 'rb').read()).hexdigest()[:12])
    known = json.load(open(os.path.join(a.folder, 'projects.json'), encoding='utf8'))
    for n in names:
        for t in a.tools.split(','):
            if shutil.disk_usage(a.folder).free < a.least_free << 30: sys.exit(f'less than {a.least_free} GB free')
            Series(a, n, {**PROJECTS[n], **known[n]} if n in PROJECTS else more[n], t).run()
        # Readable after every project, while the rest still runs.
        with open(os.path.join(a.folder, 'table.md'), 'w', encoding='utf8') as f: table([a.folder], f)
