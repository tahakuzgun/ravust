"""Edits with cargo alone, on a raw and on a compressed copy of one target folder, by turns."""
import os,subprocess,time,shutil,statistics,sys,re
import psutil
W=os.environ['WORK']; rg=os.path.join(W,'rg'); env={k:v for k,v in os.environ.items() if k not in('RUSTC_WRAPPER','CARGO_INCREMENTAL')}
from size import walk,disk
def press(d):
    fs=[os.path.abspath(p) for p,x in walk(d) if x.st_size>=8192 and disk(p)>=x.st_size]; i=0
    while i<len(fs):
        b=[];n=0
        while i<len(fs) and n+len(fs[i])<24000: b.append(fs[i]); n+=len(fs[i])+3; i+=1
        subprocess.run(['compact','/c','/i','/a','/exe:xpress16k',*b],stdout=subprocess.DEVNULL,creationflags=0x08000000)
import ctypes
from ctypes import wintypes as w
K=ctypes.WinDLL('kernel32'); K.CreateJobObjectW.restype=w.HANDLE; K.AssignProcessToJobObject.argtypes=[w.HANDLE,w.HANDLE]; K.QueryInformationJobObject.argtypes=[w.HANDLE,ctypes.c_int,ctypes.c_void_p,w.DWORD,ctypes.c_void_p]
def build(t):
    """processor seconds of cargo and all it starts"""
    e=dict(env,CARGO_TARGET_DIR=t); j=K.CreateJobObjectW(None,None)
    p=subprocess.Popen(['cargo','+1.101.0','build','-q'],cwd=rg,env=e,stderr=subprocess.PIPE,creationflags=0x08000000); assert K.AssignProcessToJobObject(j,int(p._handle))
    _,err=p.communicate()
    if p.returncode: sys.exit(err.decode())
    b=(ctypes.c_int64*8)(); assert K.QueryInformationJobObject(j,1,b,48,None); K.CloseHandle(w.HANDLE(j)); return (b[0]+b[1])/1e7
def size(t): return sum({x.st_ino:disk(p) for p,x in walk(t)}.values())/1e6
subprocess.run(['git','checkout','-q','--detach','3f565b58cc85a655b552ddcfad1e31b60bdc374f'],cwd=rg)
for n in ('raw','small'): shutil.rmtree(os.path.join(W,'e-'+n),ignore_errors=True)
raw,small=[os.path.join(W,'e-'+n) for n in('raw','small')]
for t in(raw,small): build(t)
press(small); print(f'raw {size(raw):.0f} MB, small {size(small):.0f} MB',flush=True)
for name,file,find in (('program','crates/core/main.rs','fn run(result: crate::flags::ParseResult<HiArgs>) -> anyhow::Result<ExitCode> {'),('globset','crates/globset/src/glob.rs','    pub fn build(&self) -> Result<Glob, Error> {')):
    f=os.path.join(rg,file); was=open(f,encoding='utf8',newline='').read(); assert was.count(find)==1; r={raw:[],small:[]}
    for i in range(12):
        for t in ((raw,small) if i%2 else (small,raw)):
            open(f,'w',encoding='utf8',newline='').write(was.replace(find,find+f' let _x = {i}{len(t)}usize;')); time.sleep(.3)
            r[t].append(build(t))
            if t==small and i>=2: press(small)
    open(f,'w',encoding='utf8',newline='').write(was)
    print(name,'raw',' '.join(f'{x:.2f}' for x in r[raw]),'median',round(statistics.median(r[raw][2:]),2),'least',min(r[raw][2:]),'| small',' '.join(f'{x:.2f}' for x in r[small]),'median',round(statistics.median(r[small][2:]),2),'least',min(r[small][2:]),flush=True)
print(f'raw {size(raw):.0f} MB, small {size(small):.0f} MB')
