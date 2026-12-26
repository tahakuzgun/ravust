"""The same first builds with nothing, with sccache, with sccache at its best (`sccache-ci`: incremental compilation off, because sccache
keeps nothing that is compiled with it), and with ravust: python compare.py <project>[,..] [--tools plain,sccache,ravust] [--rounds N]
fill: nothing kept yet. second: another checkout of the project in another folder, what the first one made is kept. again: the target
folder of the second checkout deleted. One line a build in results/cold/compare.jsonl. CPU seconds are those of cargo and everything
it started, the server of sccache included."""
import argparse, json, os, shutil, sys, time
H = os.path.dirname(os.path.abspath(__file__)); sys.path.insert(0, os.path.dirname(H)); import run
P = {'ripgrep': 'build', 'bevy': 'build --example breakout', 'nushell': 'build', 'game': 'build', 'names': 'build'}
def size(p): return sum(os.path.getsize(os.path.join(r, f)) for r, _, fs in os.walk(p) for f in fs)
p = argparse.ArgumentParser(); p.add_argument('projects'); p.add_argument('--tools', default='plain,sccache,ravust'); p.add_argument('--rounds', type=int, default=1); p.add_argument('--steps', default='fill,second,again')
p.add_argument('--ravust', default=os.path.join(os.path.dirname(os.path.dirname(H)), 'target', 'release', 'ravust.exe')); p.add_argument('--sccache', default=shutil.which('sccache') or r'C:\RavenNode\sccache\sccache.exe')
p.add_argument('--jobs', default=str(os.cpu_count())); p.add_argument('--work', default=os.path.join(os.path.dirname(H), 'target', 'compare')); p.add_argument('--projects-dir', default=os.path.join(os.path.dirname(H), 'projects')); p.add_argument('--keep', action='store_true'); p.add_argument('--env', action='append', default=[]); a = p.parse_args()
os.makedirs(os.path.join(os.path.dirname(H), 'results', 'cold'), exist_ok=True); out = open(os.path.join(os.path.dirname(H), 'results', 'cold', 'compare.jsonl'), 'a', encoding='utf8')
for name in a.projects.split(','):
    for r in range(a.rounds):
        for tool in a.tools.split(','):
            store = os.path.join(a.work, f'store-{tool}'); shutil.rmtree(store, ignore_errors=True)
            for step in a.steps.split(','):
                src = os.path.join(a.work, f'{name}-' + ('one' if step == 'fill' else 'two'))
                if not os.path.isdir(src): shutil.copytree(os.path.join(a.projects_dir, name), src)
                target = os.path.join(src, 'target'); shutil.rmtree(target, ignore_errors=True)
                env = {k: v for k, v in os.environ.items() if k not in ('CI', 'RUSTFLAGS', 'RUSTC_WRAPPER')} | dict(RUSTC_WRAPPER='', RUSTUP_TOOLCHAIN='stable', CARGO_TERM_COLOR='never', CARGO_NET_OFFLINE='true', CARGO_BUILD_JOBS=a.jobs, CARGO_TARGET_DIR=target)
                env |= dict(x.split('=', 1) for x in a.env)
                build = f'cargo {P[name]}'
                if tool.startswith('ravust'): env |= dict(RUSTC_WRAPPER=a.ravust, RAVUST_COLD_DIR=store, RAVUST_COLD_LOG=os.path.join(a.work, f'{name}-{tool}-{step}.log'), BENCH='1')
                if tool.startswith('sccache'):
                    if tool == 'sccache-ci': env['CARGO_INCREMENTAL'] = '0'
                    env |= dict(RUSTC_WRAPPER=a.sccache, SCCACHE_DIR=store, SCCACHE_SERVER_PORT='4999', SCCACHE_CACHE_SIZE='40G', SCCACHE_BASEDIRS=src)
                    build = f'"{a.sccache}" --start-server & {build} & call set E=%^errorlevel% & "{a.sccache}" --stop-server & call exit %^E%'
                log = os.path.join(a.work, f'{name}-{tool}-{step}.txt')
                if os.path.exists(env.get('RAVUST_COLD_LOG', '-')): os.remove(env['RAVUST_COLD_LOG'])
                t = time.time(); code, wall, cpu, procs, busy, held = run.run(f'cmd /s /c "{build}"', src, env, log, 0x40)
                if code or ' Finished ' not in open(log, encoding='utf8', errors='replace').read(): sys.exit(f'{name} {tool} {step}: build failed ({code}), see {log}')
                d = dict(project=name, tool=tool, step=step, wall=round(wall, 1), cpu=round(cpu, 1), busy=round(busy, 2), held=held, jobs=a.jobs, disk=a.work[:1], procs=procs, target_mb=size(target) >> 20, store_mb=size(store) >> 20, at=round(t), env=a.env)
                out.write(json.dumps(d) + '\n'); out.flush(); print(f"{name} {tool:10} {step:6} wall {wall:7.1f} s  cpu {cpu:7.1f} s  others {busy:.0%}{' FROZEN' if held else ''}  target {d['target_mb']} MB  kept {d['store_mb']} MB", flush=True)
                if not a.keep: shutil.rmtree(target, ignore_errors=True)
            if not a.keep: shutil.rmtree(store, ignore_errors=True)
