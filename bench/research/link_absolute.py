"""python link_absolute.py <link.exe> <rust-lld.exe> <empty folder>
The smallest input that Microsoft's linker gets wrong without a word: a REL32 reference to an absolute symbol in an image with a fixed address.
The program ends with the address of `far` as its exit code, 0x20001234. link.exe 14.44.35225 gives 0x30001234: the image's own address once too often."""
import os, struct, subprocess, sys
def obj(name, code, relocations, symbols):
    n = 1 if code else 0; head = 20 + 40 * n; names = b''; table = b''
    raw = code + b''.join(struct.pack('<IIH', *r) for r in relocations)
    section = b'.text\0\0\0' + struct.pack('<IIIIIIHHI', 0, 0, len(code), head, head + len(code), 0, len(relocations), 0, 0x60500020) if n else b''
    for text, value, number, kind in symbols: table += text.encode().ljust(8, b'\0') + struct.pack('<IhHBB', value, number, kind, 2, 0)
    open(name, 'wb').write(struct.pack('<HHIIIHH', 0x8664, n, 0, head + len(raw), len(symbols), 0, 0) + section + raw + table + struct.pack('<I', 4) + names)
os.chdir(sys.argv[3])
obj('a.obj', bytes.fromhex('488d0500000000c3'), [(3, 1, 4)], [('start', 0, 1, 32), ('far', 0, 0, 0)])   # start: lea rax, [far]; ret
obj('b.obj', b'', [], [('far', 0x20001234, -1, 0)])
for name, tool in (('link.exe', [sys.argv[1]]), ('rust-lld', [sys.argv[2], '-flavor', 'link'])):
    p = subprocess.run(tool + '/NOLOGO /ENTRY:start /SUBSYSTEM:CONSOLE /BASE:0x10000000 /FIXED /DYNAMICBASE:NO /NODEFAULTLIB a.obj b.obj /OUT:made.exe'.split(), capture_output=True)
    print(name, 'ends with', p.returncode, 'and the program says', hex(subprocess.run(['./made.exe']).returncode & 0xffffffff), 'expected 0x20001234')
