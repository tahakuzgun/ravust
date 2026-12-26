"""python thread_locals.py <output of --print link-args> ...: do the own objects of a program reach into a thread local that no own object defines?"""
import struct,sys,re,json,os
def scan(d):
    big=d[:4]==b'\0\0\xff\xff'
    n,ptr,ns,o,size,f=(struct.unpack_from('<I',d,44)[0],*struct.unpack_from('<II',d,48),56,20,'<IiHBB') if big else (struct.unpack_from('<H',d,2)[0],*struct.unpack_from('<II',d,8),20,18,'<IhHBB')
    text=ptr+ns*size; out=[]
    for i in range(n):
        name=d[o+40*i:o+40*i+8]
        rp,_,nr=struct.unpack_from('<IIH',d,o+40*i+24)
        if name.startswith(b'.debug') or name[:1]==b'/': 
            if name[:1]==b'/':
                q=text+int(name[1:].rstrip(b'\0')); 
                if d[q:q+6]==b'.debug': continue
            else: continue
        for r in range(nr):
            _,s,t=struct.unpack_from('<IIH',d,rp+10*r)
            if t in (10,11):
                p=ptr+s*size; v,sec=struct.unpack_from(f,d,p+8)[:2]; nm=d[p:p+8]
                if nm[:4]==b'\0\0\0\0': q=text+struct.unpack_from('<I',nm,4)[0]; nm=d[q:d.index(b'\0',q)]
                out.append((nm.rstrip(b'\0').decode(),sec!=0))
    return out
for l in sys.argv[1:]:
    t=open(l,encoding='utf8').read(); a=[json.loads(x) if x[0]=='"' else x for x in re.findall(r'"(?:[^"\\]|\\.)*"|\S+',t)]
    own=out=0; ex=set()
    for x in a:
        if x.endswith('.o') and os.path.exists(x) and 'symbols.o' not in x:
            for n,here in scan(open(x,'rb').read()):
                if here: own+=1
                else: out+=1; ex.add(n)
    print(l,'thread locals reached directly: own',own,'of others',out,sorted(ex)[:5])
