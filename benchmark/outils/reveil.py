from points import *
class L(C.Structure): _fields_=[('s',C.c_uint),('t',C.c_uint)]
def entree():
    l=L(8,0);u.GetLastInputInfo(C.byref(l));return l.t
def souris():
    p=W.POINT();u.GetCursorPos(C.byref(p));return p.x,p.y
def sous(h):
    p=W.POINT();u.GetCursorPos(C.byref(p));u.WindowFromPoint.argtypes=[W.POINT];return u.GetAncestor(u.WindowFromPoint(p),2)==h
if __name__=='__main__':
    for a in sys.argv[1]:
        chaud('essai.db'); x=lance(a,'essai.db',args=['-t','t']); table(x); time.sleep(6)
        for mode in ('calme','bouge'):
            c=cycles(x); e=entree(); O=[]
            for i in range(30):
                if mode=='bouge':
                    for j in range(20): u.PostMessageW(x.h,0x200,0,((300+j)<<16)|(500+i*3+j)); time.sleep(.05)
                else: time.sleep(1)
                n=cycles(x); f=entree(); O.append((round((n-c)/1e6,1),f!=e,sous(x.h),x.p.pid==0)); c=n; e=f
            print(a,mode,'total/s',round(sum(o[0] for o in O)/30,2)); print('  Mc par s [entrée,sous le pointeur]',' '.join(f"{o[0]}{'e' if o[1] else ''}{'S' if o[2] else ''}" for o in O),flush=True)
        x.close()
