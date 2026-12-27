import os,sys
import points as P
from points import *
from reveil import entree,souris,sous
import multi,outil
def idle(): return ((C.windll.kernel32.GetTickCount()-entree())&0xFFFFFFFF)/1000
print('inactif depuis',round(idle()),'s',flush=True)
EXE={'ancien':B+'gigalite-fige.exe','nouveau':B+'gigalite-souris.exe'}
for tour in range(int(sys.argv[1])):
    for n in [sys.argv[2]]:
        chaud('essai.db'); x=lance('G','essai.db',args=['-t','t']); table(x); time.sleep(1)
        exe=x.ps.exe() if hasattr(x,'ps') else psutil.Process(x.p.pid).exe(); assert exe.lower().endswith(os.path.basename(EXE[n])),exe
        px,py=souris(); u.SetWindowPos(W.HWND(x.h),W.HWND(-1),max(0,px-900),max(0,py-650),0,0,0x11); time.sleep(1.5)
        r=[n,'sous' if sous(x.h) else 'PAS sous']; e=entree()
        for mode,pas in (('calme',0),('grille 20/s',.05),('grille 125/s',.008),('balayage 20/s',.05)):
            c=cycles(x); t=time.perf_counter(); i=0
            while time.perf_counter()-t<4:
                if pas:
                    X,Y=(400+i%300,300+i%7) if 'grille' in mode else (40+(i*37)%1250,60+(i*23)%760)
                    u.PostMessageW(x.h,0x200,0,(Y<<16)|X); i+=1; time.sleep(pas)
                else: time.sleep(.1)
            r.append(f"{mode} {(cycles(x)-c)/(time.perf_counter()-t)/1e6:.1f}")
        print(*r,'ENTREE' if entree()!=e else '',sep=' | ',flush=True); x.close()
nettoie()
