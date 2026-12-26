"""python same_program.py <project> <ravust.exe> <projects> [strict]: a second checkout from the store, then without the tool in the
same folder, then same.py on the two. The three builds are rows of compare.jsonl as well."""
import os, subprocess, sys, time
H = os.path.dirname(os.path.abspath(__file__)); W = os.path.join(os.path.dirname(H), 'target', 'compare'); project, tool, projects = sys.argv[1:4]; strict = sys.argv[4:] == ['strict']
run = lambda *a: subprocess.run([sys.executable, '-u', '-X', 'utf8', *a], cwd=os.path.dirname(H)).returncode
more = ['--env', 'RUSTC_BOOTSTRAP=1', '--env', 'RUSTFLAGS=-Zshare-generics=n'] if strict else []
make = lambda tools, steps: run(os.path.join(H, 'compare.py'), project, '--tools', tools, '--steps', steps, '--ravust', tool, '--projects-dir', projects, '--work', W, '--keep', *more)
import shutil; target = os.path.join(W, project + '-two', 'target'); aside = os.path.join(W, project + '-from-store'); shutil.rmtree(aside, ignore_errors=True)
if make('ravust', 'fill,second'): sys.exit(1)
shutil.rmtree(os.path.join(W, project + '-one', 'target'), ignore_errors=True); os.rename(target, aside)
if make('plain', 'second'): sys.exit(1)
sys.exit(run(os.path.join(H, 'same.py'), aside, target))
