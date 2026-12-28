"""First full build of every bench project (idle priority, 4 jobs)."""
import os, sys
if os.name == 'nt': import run  # its jobs are those of Windows
H = os.path.dirname(os.path.abspath(__file__))
P = {'mini': ['build'], 'mini2': ['build'], 'ripgrep': ['build'], 'bevy': ['build', '--example', 'breakout'], 'nushell': ['build']}
def env(extra=None):
    e = dict(os.environ, RUSTUP_TOOLCHAIN='stable', CARGO_TERM_COLOR='never', CARGO_BUILD_JOBS=os.environ.get('BENCH_JOBS', '4'),
             RUSTC_WRAPPER=os.path.join(H, 'target', 'tracer', 'release', 'tracer.exe'))
    e.pop('TRACE_LOG', None); e.update(extra or {}); return e
if __name__ == '__main__':
    for n in sys.argv[1:] or P:
        r = run.run(['cargo', *P[n]], os.path.join(H, 'projects', n), env({'CARGO_TARGET_DIR': os.path.join(H, 'target', n)}), os.path.join(H, 'results', 'raw', f'prepare-{n}.log'))
        print(n, 'exit %d, wall %.0f s, cpu %.0f s, %d processes' % r[:4], flush=True)
