"""size.py <target folder> <store>: MB by kind, each file once; what is a link into the store counts apart."""
import os,sys,ctypes,collections
g=ctypes.windll.kernel32.GetCompressedFileSizeW; g.restype=ctypes.c_uint32; hi=ctypes.c_uint32()
def disk(p): return g('\\\\?\\'+os.path.abspath(p),ctypes.byref(hi))+(hi.value<<32)
def walk(r):
    for d,_,n in os.walk(r):
        for f in n:
            p=os.path.join(d,f)
            try: yield p,os.stat(p)
            except OSError: pass
def sizes(t,s):
    store={x.st_ino:p for p,x in walk(s)} if s else {}
    seen=set(); k=collections.Counter(); own=shared=0
    # cargo's own names first, so that only what is extra is counted as ours
    for p,x in sorted(walk(t),key=lambda q:('.ravust' in q[0],'.ravust\\versions' in q[0].replace('/','\\'))):
        if x.st_ino in seen: continue
        seen.add(x.st_ino); b=disk(p); r=os.path.relpath(p,t).replace('\\','/'); e=os.path.splitext(p)[1]
        if x.st_ino in store: shared+=b; k['in the store']+=b; continue
        own+=b
        a='versions' if '.ravust/versions' in r else 'inplace' if '/inplace/' in r else 'ravust' if '.ravust' in r else 'incremental' if '/incremental/' in r else 'cargo'
        k[f'{a} {e}']+=b
    return own,shared,k
if __name__=='__main__':
    own,shared,k=sizes(sys.argv[1],sys.argv[2] if len(sys.argv)>2 else None)
    print(f'own {own/1e6:.0f} MB, shared with the store {shared/1e6:.0f} MB; '+', '.join(f'{n} {b/1e6:.0f}' for n,b in k.most_common(18) if b>5e5))
    if len(sys.argv)>2: print(f"store {sum({x.st_ino:disk(p) for p,x in walk(sys.argv[2])}.values())/1e6:.1f} MB")
