"""Edit-build loop: python bench.py <project|all> [--rounds N] [--tag name] [--wrapper exe] [--env K=V]... [--only edit,edit] [--check] [--trace]
Edits one place, builds, puts one JSON line per build into results/<tag>.jsonl. table.py prints the table."""
import argparse, json, os, re, sys, time, run, prepare
H = os.path.dirname(os.path.abspath(__file__))
# (file, anchor line that ends with "{", kind). "body" puts a statement on the anchor line, so no line number moves.
E = {
 'ripgrep': {'leaf': ('crates/core/main.rs', 'fn eprint_nothing_searched() {', 'body'),
             'middle': ('crates/printer/src/util.rs', '    fn fractional_seconds(&self) -> f64 {', 'body'),
             'body': ('crates/globset/src/glob.rs', '    pub fn build(&self) -> Result<Glob, Error> {', 'body'),
             'comment': ('crates/globset/src/glob.rs', '    pub fn build(&self) -> Result<Glob, Error> {', 'comment'),
             'generic': ('crates/globset/src/lib.rs', "    pub fn new<P: AsRef<Path> + ?Sized>(path: &'a P) -> Candidate<'a> {", 'body'),
             'signature': ('crates/globset/src/glob.rs', '    pub fn build(&self) -> Result<Glob, Error> {', 'signature')},
 'nushell': {'leaf': ('src/main.rs', 'fn current_exe_directory() -> PathBuf {', 'body'),
             'middle': ('crates/nu-engine/src/env.rs', 'pub fn invalid_path_error(value: &Value) -> Option<ShellError> {', 'body'),
             'body': ('crates/nu-protocol/src/span.rs', '    pub fn from_row_column(row: usize, col: usize, contents: &str) -> Span {', 'body'),
             'comment': ('crates/nu-protocol/src/span.rs', '    pub fn from_row_column(row: usize, col: usize, contents: &str) -> Span {', 'comment'),
             'generic': ('crates/nu-protocol/src/engine/engine_state.rs', "    pub fn job_output_writer<W: Write + IsTerminal>(&self, stream: W) -> JobOutputWriter<'_, W> {", 'body'),
             'signature': ('crates/nu-protocol/src/span.rs', '    pub fn from_row_column(row: usize, col: usize, contents: &str) -> Span {', 'signature')},
 'bevy': {'leaf': ('examples/showcase/breakout.rs', 'fn main() {', 'body'),
          'middle': ('crates/bevy_ui/src/layout/mod.rs', ') {', 'body'),
          'body': ('crates/bevy_ecs/src/world/mod.rs', '    pub fn clear_trackers(&mut self) {', 'body'),
          'comment': ('crates/bevy_ecs/src/world/mod.rs', '    pub fn clear_trackers(&mut self) {', 'comment'),
          'generic': ('crates/bevy_ecs/src/world/mod.rs', "    pub fn entity_mut<F: WorldEntityFetch>(&mut self, entities: F) -> F::Mut<'_> {", 'body'),
          'signature': ('crates/bevy_ecs/src/world/mod.rs', '    pub fn clear_trackers(&mut self) {', 'signature')},
}
def edited(src, anchor, kind, n):
    nl = '\r\n' if '\r\n' in src else '\n'
    i = src.index('\n' + anchor + nl) + 1 + len(anchor)
    # A comment on a line of its own: every line below moves.
    if kind == 'comment': return src[:i] + nl + f'        // Bench comment {n}.' + src[i:]
    # The public signature: a caller may name one more lifetime, so every caller still compiles.
    if kind == 'signature': return src[:i - len(anchor)] + re.sub(r'(fn \w+)\(', lambda m: f"{m[1]}<'bench{n}>(", anchor) + src[i:]
    return src[:i] + f' let bench_probe = {n}usize; std::hint::black_box(bench_probe);' + src[i:]
def main():
    p = argparse.ArgumentParser(); p.add_argument('project'); p.add_argument('--rounds', type=int, default=5); p.add_argument('--tag', default='plain')
    p.add_argument('--wrapper'); p.add_argument('--env', action='append', default=[]); p.add_argument('--only'); p.add_argument('--check', action='store_true'); p.add_argument('--command', help='another cargo command, for example "test --no-run"')
    p.add_argument('--trace', action='store_true'); p.add_argument('--jobs', default='4'); p.add_argument('--target'); p.add_argument('--normal', action='store_true'); p.add_argument('--tries', type=int, default=4); p.add_argument('--quiet', type=float, default=.25)
    a = p.parse_args()
    for name in (E if a.project == 'all' else a.project.split(',')):
        root = os.path.join(H, 'projects', name); target = os.path.join(H, 'target', a.target or name)
        extra = dict(x.split('=', 1) for x in a.env); extra |= {'CARGO_TARGET_DIR': target, 'CARGO_BUILD_JOBS': a.jobs}
        if a.wrapper is not None: extra['RUSTC_WRAPPER'] = a.wrapper
        trace = os.path.join(H, 'results', 'raw', f'trace-{a.tag}.jsonl')
        cmd = ['cargo', *prepare.P[name]]
        if a.check: cmd[1] = 'check'
        if a.command: cmd[1:2] = a.command.split()
        def build(edit, r, e=None):
            if os.path.exists(trace): os.remove(trace)
            env = prepare.env(extra | ({'TRACE_LOG': trace} if a.trace else {}))
            log = os.path.join(H, 'results', 'raw', f'{a.tag}-{name}.log'); t0 = time.time()
            code, wall, cpu, procs, busy, held = run.run(cmd, root, env, log, 0x4000 if a.normal else 0x40)
            if code: sys.exit(f'{name} {edit}: build failed, see {log}')
            d = dict(project=name, edit=edit, round=r, wall=round(wall, 3), cpu=round(cpu, 3), procs=procs, busy=round(busy, 2), held=held, at=round(t0), start=t0,
                     tag=a.tag, check=a.check, command=a.command)
            if a.trace and os.path.exists(trace): d['units'] = split(trace, t0, t0 + wall)
            return d
        build('none', 0)
        with open(os.path.join(H, 'results', f'{a.tag}.jsonl'), 'a', encoding='utf8') as out:
            sites = {'none': None} | E[name]
            for edit, site in sites.items():
                if a.only and edit not in a.only.split(','): continue
                f = site and os.path.join(root, site[0]); src = site and open(f, encoding='utf8', newline='').read()
                try:
                    for r in range(a.rounds):
                        for tries in range(a.tries):
                            if site: open(f, 'w', encoding='utf8', newline='').write(edited(src, site[1], site[2], 1000 + int(time.time()) % 100000))
                            d = build(edit, r)
                            if not d['held'] and d['busy'] < a.quiet: break
                        out.write(json.dumps(d) + '\n'); out.flush(); print(name, edit, r, f"wall {d['wall']:.2f} cpu {d['cpu']:.2f} busy {d['busy']}", flush=True)
                finally:
                    if site: open(f, 'w', encoding='utf8', newline='').write(src)
                if site: build('back', 0)
def split(trace, t0, t1):
    """Per crate: wall span and the sums of the passes that matter."""
    u = []
    for l in open(trace, encoding='utf8'):
        d = json.loads(l); q = {}
        for x in d['passes']: q[x['pass']] = q.get(x['pass'], 0) + x['time']
        link = q.get('link_binary', 0) + q.get('link_rlib', 0) or q.get('link_crate', q.get('link', 0))
        u.append(dict(crate=d['crate'], a=round(d['t0'] - t0, 3), b=round(d['t1'] - t0, 3), total=round(q.get('total', 0), 3), link=round(q.get('run_linker', link), 3),
                      codegen=round(q.get('codegen_crate', 0), 3), llvm=round(q.get('LLVM_passes', 0), 3), meta=round(q.get('generate_crate_metadata', 0), 3), allp={k: round(v, 3) for k, v in q.items() if v > .02}))
    return u
if __name__ == '__main__': main()
