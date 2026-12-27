from outil import *
K=C.windll.kernel32; K.OpenProcess.restype=C.c_void_p
def cycles(h):
    v=C.c_ulonglong(); K.QueryProcessCycleTime(C.c_void_p(h),C.byref(v)); return v.value
def repos(a,duree=30):
    x=App(a,'-t','t',B+'essai.db'); x.window(); x.calm(limit=20); x.cam.close(); time.sleep(8)
    h=K.OpenProcess(0x1000,False,x.p.pid); n=x.ps.num_ctx_switches().voluntary; c=cycles(h); time.sleep(duree); r=(cycles(h)-c)/1e6; n=x.ps.num_ctx_switches().voluntary-n; K.CloseHandle(C.c_void_p(h)); x.close(); return round(r,3),n
if __name__=='__main__':
    for p in range(5):
        for a in ('DG' if p%2==0 else 'GD'): print(a,'millions de cycles, reveils sur 30 s :',*repos(a),flush=True)
