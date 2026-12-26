"""python lines.py <image> <file part> <line> ...: ask dbghelp for the address of a source line, and back, and for the name of the function."""
import ctypes as c, sys, os
k=c.windll.kernel32; d=c.WinDLL('dbghelp'); P=c.c_void_p(0x77); V=c.c_void_p; Q=c.c_uint64; D=c.c_uint32
class L(c.Structure): _fields_=[('size',D),('key',V),('line',D),('file',c.c_char_p),('addr',Q)]
class S(c.Structure): _fields_=[('size',D),('ti',D),('r',Q*2),('i',D),('sz',D),('mod',Q),('fl',D),('val',Q),('addr',Q),('reg',D),('sc',D),('tag',D),('nl',D),('mx',D),('name',c.c_char*2000)]
d.SymSetOptions(0x10|0x2); d.SymInitialize.argtypes=[V,c.c_char_p,c.c_int]; d.SymInitialize(P,None,0)
d.SymLoadModuleEx.argtypes=[V,V,c.c_char_p,c.c_char_p,Q,D,V,D]; d.SymLoadModuleEx.restype=Q
img=os.path.abspath(sys.argv[1]); base=d.SymLoadModuleEx(P,None,img.encode(),None,0,0,None,0); print(os.path.basename(img),'at',hex(base))
E=c.WINFUNCTYPE(c.c_int,c.POINTER(c.c_char*4096),V); 
d.SymGetLineFromAddr64.argtypes=[V,Q,c.POINTER(D),c.POINTER(L)]; d.SymFromAddr.argtypes=[V,Q,c.POINTER(Q),c.POINTER(S)]; d.SymGetLineFromName64.argtypes=[V,c.c_char_p,c.c_char_p,D,c.POINTER(D),c.POINTER(L)]
for f,n in zip(sys.argv[2::2],sys.argv[3::2]):
    l=L(size=c.sizeof(L)); x=D()
    if not d.SymGetLineFromName64(P,None,f.encode(),int(n),c.byref(x),c.byref(l)): print(f,n,'not found',k.GetLastError()); continue
    b=L(size=c.sizeof(L)); y=D(); s=S(size=88,mx=1990); z=Q(); d.SymGetLineFromAddr64(P,l.addr,c.byref(y),c.byref(b)); d.SymFromAddr(P,l.addr,c.byref(z),c.byref(s)); print(f,n,'->',hex(l.addr),'->',b.file.decode(),b.line,s.name.decode(),f'+{z.value}')
