"""The first build of a project on a computer, and the first edit after it. python first.py <folder with projects and cargo-home> <work folder>
<project,..> <rounds> cargo|<label>=<ravust.exe> ... [--rust <toolchain>] [--trace]
Every round builds with every program in turn, each from an empty target folder and an empty store, so a slow moment of the computer does not
fall on one of them. Then one line of the program is changed. The tool's work after a build is left for later and done between the two, as it
is on a computer where somebody looks at the result for a moment. A label that begins with `old`: nothing is left for later.
Prints seconds on the clock, and processor seconds of cargo and everything it started."""
import json, os, shutil, stat, statistics, subprocess, sys, time
import run
args = sys.argv[1:]; rust = args.pop(args.index('--rust') + 1) if '--rust' in args else 'stable'; trace = '--trace' in args; args = [a for a in args if a not in ('--rust', '--trace')]
source, work = map(os.path.abspath, args[:2]); projects, rounds, tools = args[2].split(','), int(args[3]), [a.split('=', 1) if '=' in a else [a, None] for a in args[4:]]; os.makedirs(work, exist_ok=True)
EDITS = {'ripgrep': ('crates/core/main.rs', 'fn main() -> ExitCode {'), 'miniserve': ('src/main.rs', 'fn main() -> Result<()> {')}
known = json.load(open(os.path.join(source, 'projects.json'), encoding='utf8')); found = {}
def gone(d):
    if os.path.isdir(d): shutil.rmtree(d, onerror=lambda f, p, e: (os.chmod(p, stat.S_IWRITE), f(p)))
def busy(): a = run.times(); time.sleep(1); return run.times() - a
def rest():
    """Until the computer has done nothing for two seconds."""
    quiet = 0
    for _ in range(40):
        quiet = quiet + 1 if busy() < .5 else 0
        if quiet == 2: return
for project in projects:
    root = os.path.join(work, 'at-' + project); gone(root)
    subprocess.run(['git', 'clone', '-q', '--local', '--no-checkout', '-c', 'core.autocrlf=false', os.path.join(source, 'projects', project), root], check=True); subprocess.run(['git', '-C', root, 'checkout', '-q', '--detach', known[project]['base']], check=True)
    file, line = EDITS[project]; file = os.path.join(root, file); text = open(file, encoding='utf8', newline='').read(); assert text.count(line) == 1, (project, line)
    for i in range(rounds):
        for label, exe in tools[i % len(tools):] + tools[:i % len(tools)]:
            target, store = os.path.join(work, 'target'), os.path.join(work, 'store'); gone(target); gone(store); open(file, 'w', encoding='utf8', newline='').write(text)
            env = {k: v for k, v in os.environ.items() if k not in ('CI', 'RUSTFLAGS', 'RUSTC_WRAPPER') and not k.startswith('RAVUST')} | dict(CARGO_HOME=os.path.join(source, 'cargo-home'), RUSTUP_TOOLCHAIN=rust, CARGO_TERM_COLOR='never', CARGO_NET_OFFLINE='true', CARGO_BUILD_JOBS=str(os.cpu_count()), CARGO_TARGET_DIR=target)
            if exe: env |= dict(RUSTC_WRAPPER=os.path.abspath(exe), RAVUST_COLD_DIR=store, RAVUST_COLD_PACK='0' if label.startswith('old') else 'later')
            if trace and exe: env['RAVUST_TIMES'] = os.path.join(work, f'times-{project}-{label}-{i}.txt')
            for step in ('first', 'edit'):
                if step == 'edit': open(file, 'w', encoding='utf8', newline='').write(text.replace(line, line + '\n    std::hint::black_box(1u64);'))
                rest(); log = os.path.join(work, f'{project}-{label}-{step}.log'); code, wall, cpu, *_ = run.run(['cargo', 'build'], root, env, log)
                if code: print(open(log, encoding='utf8', errors='replace').read()[-2000:]); sys.exit(f'{project} {label} {step}: the build failed')
                after = 0
                if exe and step == 'first': rest(); a = run.times(); subprocess.run([env['RUSTC_WRAPPER'], 'tidy-store', store], env=env); after = run.times() - a
                found.setdefault((project, step, label), []).append((wall, cpu)); print(f'{project:10} {step:6} {label:8} clock {wall:6.2f} processor {cpu:7.1f} afterwards {after:5.1f}', flush=True)
print()
for (project, step, label), l in sorted(found.items()): print(f'{project:10} {step:6} {label:8} median clock {statistics.median(w for w, _ in l):6.2f}  processor {statistics.median(c for _, c in l):7.1f}  of {len(l)}')
