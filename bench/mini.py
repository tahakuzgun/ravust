"""Makes the small workspaces for quick audits: python mini.py <folder of projects>
`mini`: nine libraries on top of and beside each other and one program; an edit and its comparison take seconds. `mini2`: the same with
generic functions that the libraries above use."""
import os, subprocess, sys
D = {'base': [], 'ecs': ['base'], 'asset': ['ecs'], 'mesh': ['ecs', 'asset'], 'image': ['asset'], 'render': ['mesh', 'image', 'ecs'], 'ui': ['ecs', 'asset', 'image'], 'ui_render': ['ui', 'render', 'mesh', 'asset', 'image', 'ecs'], 'gltf': ['mesh', 'asset', 'image']}
def make(root, generic):
    def w(f, t): f = os.path.join(root, f); os.makedirs(os.path.dirname(f), exist_ok=True); open(f, 'w', encoding='utf8', newline='\n').write(t)
    for n, d in D.items():
        item = n.title().replace('_', '') + 'Item'
        w(f'crates/{n}/Cargo.toml', f'[package]\nname = "{n}"\nversion = "0.1.0"\nedition = "2024"\n[dependencies]\n' + ''.join(f'{x} = {{ path = "../{x}" }}\n' for x in d))
        s = ''.join(f'pub fn {n}_{i}(x: usize) -> usize {{\n    let v: Vec<usize> = (0..x % 7).map(|k| k * {i + 2}).collect();\n    v.iter().sum::<usize>() + {" + ".join([str(i)] + [f"{q}::{q}_{i}(x)" for q in d])}\n}}\n' for i in range(6))
        s += f'pub struct {item} {{ pub name: String, pub size: usize }}\nimpl {item} {{\n    pub fn new(name: &str) -> Self {{\n        Self {{ name: name.to_owned(), size: name.len() }}\n    }}\n    pub fn show(&self) -> String {{\n        format!("{{}} {{}}", self.name, self.size)\n    }}\n}}\n'
        if generic: s += f'pub fn {n}_pick<T: Copy>(v: &[T]) -> Option<T> {{\n    v.first().copied()\n}}\npub fn {n}_picks(x: usize) -> usize {{\n    ' + ' + '.join([f'{n}_pick(&[x]).unwrap_or(0)'] + [f'{q}::{q}_pick(&[x, 1]).unwrap_or(1)' for q in d]) + '\n}\n'
        w(f'crates/{n}/src/lib.rs', s)
    w('Cargo.toml', '[package]\nname = "mini"\nversion = "0.1.0"\nedition = "2024"\n[dependencies]\nui_render = { path = "crates/ui_render" }\ngltf = { path = "crates/gltf" }\n[workspace]\nmembers = ["crates/*"]\n')
    w('src/main.rs', 'fn main() {\n    println!("{} {}", ui_render::ui_render_3(9), gltf::gltf_2(5));\n}\n'); w('.gitignore', 'target\n')
    for c in (['init', '-q'], ['config', 'core.autocrlf', 'false'], ['add', '-A'], ['-c', 'user.name=bench', '-c', 'user.email=bench@localhost', 'commit', '-qm', 'made by mini.py']): subprocess.run(['git', *c], cwd=root, check=True)
for name, generic in (('mini', False), ('mini2', True)):
    root = os.path.join(sys.argv[1], name)
    if not os.path.exists(root): make(root, generic); print(root)
