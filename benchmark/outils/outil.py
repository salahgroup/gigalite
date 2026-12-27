import os; BASE=os.environ.get('GIGALITE_BENCH','C:/gigalite-banc').replace('\\','/')
import sys; sys.path.insert(0,BASE+'/outils_ui')
sys.stdout.reconfigure(encoding='utf8')
import atexit
TOUS=[]
atexit.register(lambda:[p.poll() is None and p.kill() for p in TOUS])
import ctypes as C, ctypes.wintypes as W, subprocess, time, os, numpy as np, psutil
from PIL import Image
B=BASE+'/bench/'
D=BASE+'/db64/app/DB Browser for SQLite.exe'
G=os.environ.get('EXE_G') or BASE+'/t/release/gigalite.exe'
u=C.windll.user32; u.SetProcessDPIAware()
from windows_capture import WindowsCapture
class Cam:
    def __init__(s,h):
        s.frames=[]; s.n=0; s.end=False
        kw=dict(cursor_capture=False,draw_border=False,window_hwnd=h,minimum_update_interval=1)
        c=WindowsCapture(**kw)
        @c.event
        def on_frame_arrived(frame,ctl):
            a=frame.frame_buffer; s.now=(frame.timespan/1e7,np.ascontiguousarray(a).view(np.uint32)[...,0].copy()&0xFFFFFF); s.n+=1
            s.frames.append(s.now)
            if len(s.frames)>400: s.frames.pop(0)
        @c.event
        def on_closed(): s.end=True
        s.ctl=c.start_free_threaded()
    def close(s):
        try: s.ctl.stop()
        except Exception: pass
def save(a,n):
    b=a.astype('<u4').view(np.uint8).reshape(a.shape+(4,)); Image.fromarray(b[...,[2,1,0]]).save(B+n)
ENUM=C.WINFUNCTYPE(C.c_bool,W.HWND,W.LPARAM)
def windows(pid):
    out=[]
    def f(h,_):
        p=W.DWORD(); u.GetWindowThreadProcessId(h,C.byref(p))
        if p.value==pid and u.IsWindowVisible(h):
            r=W.RECT(); u.GetWindowRect(h,C.byref(r)); n=C.create_unicode_buffer(300); u.GetWindowTextW(h,n,300)
            out.append((h,n.value,(r.left,r.top,r.right-r.left,r.bottom-r.top)))
        return True
    u.EnumWindows(ENUM(f),0); return out
def env(): return dict(os.environ,GIGALITE_CONFIG=B+'cfg',GIGALITE_LANG='fr')
def cmd(app,*a): return [D,'-S',B+'db4s.ini',*a] if app=='D' else [G,*a]
class App:
    def __init__(s,app,*a,exe=None):
        s.app=app; c=cmd(app,*a)
        if exe: c[0]=exe
        s.t0=time.perf_counter(); si=subprocess.STARTUPINFO(); si.dwFlags=1; si.wShowWindow=4; s.p=subprocess.Popen(c,env=env(),startupinfo=si); TOUS.append(s.p); s.ps=psutil.Process(s.p.pid); s.h=None
    def window(s,limit=60):
        while time.perf_counter()-s.t0<limit:
            for h,n,r in windows(s.p.pid):
                if r[2]>700 and r[3]>400 and ('DB Browser' in n or 'GigaLite' in n):
                    s.h=h; s.r=r; s.t_win=time.perf_counter()-s.t0
                    try: s.cam=Cam(h); s.prev=None
                    except Exception: time.sleep(.01); continue
                    u.SetWindowPos(h,1,120,60,0,0,0x11); return s
            if s.p.poll() is not None: raise SystemExit('mort '+str(s.p.returncode))
            time.sleep(.002)
        raise SystemExit('pas de fenetre')
    def cpu(s):
        t=s.ps.cpu_times(); return t.user+t.system
    def calm(s,t0=None,calm=1.5,limit=120,crop=None,seuil=60,busy=.12):
        t0=t0 or s.t0; vues=None; last=getattr(s,'prev',None); tl=t0; log=[]; hist=[]
        while True:
            t=time.perf_counter()
            while s.cam.frames:
                tf,a=s.cam.frames.pop(0); s.last=a; b=a[crop] if crop else a[32:]
                if last is None or last.shape!=b.shape or np.count_nonzero(b!=last)>seuil: tl=max(tf,t0); log.append((round((tl-t0)*1000,1),b)); last=b
            v=windows(s.p.pid)
            if v!=vues:
                if vues is not None: tl=max(tl,t); log.append((round((t-t0)*1000,1),None))
                vues=v
            io=s.ps.io_counters(); hist.append((t,s.cpu(),io.read_bytes+io.write_bytes))
            while hist[0][0]<t-calm: hist.pop(0)
            s.log=log; s.prev=last
            if not hasattr(s,'last') and s.cam.n: s.last=s.cam.now[1]
            if t-tl>calm and t-t0>calm and (hist[-1][1]-hist[0][1])<busy*calm and hist[-1][2]-hist[0][2]<2e5:
                if s.repond(): return (tl-t0)*1000
            if t-t0>limit: return None
            time.sleep(.004)
    def repond(s):
        r=C.c_size_t(); return bool(u.SendMessageTimeoutW(s.h,0,0,0,2,60,C.byref(r)))
    def click(s,x,y,n=1):
        s.k=1-getattr(s,'k',0); x+=s.k; l=(y<<16)|x; u.PostMessageW(s.h,0x200,0,l)
        for i in range(n):
            u.PostMessageW(s.h,0x203 if i%2 else 0x201,1,l); u.PostMessageW(s.h,0x202,0,l)
        return time.perf_counter()
    def key(s,vk):
        sc=u.MapVirtualKeyW(vk,0)|(0x100 if 0x21<=vk<=0x2E else 0); t=time.perf_counter(); u.PostMessageW(s.h,0x100,vk,1|(sc<<16)); time.sleep(.012); u.PostMessageW(s.h,0x101,vk,0xC0000001|(sc<<16)); return t
    def type(s,t):
        for c in t: s.key(u.VkKeyScanW(ord(c))&0xFF); time.sleep(.02)
    def mem(s):
        m=s.ps.memory_full_info(); return m.uss/2**20,m.private/2**20
    def close(s):
        try: s.cam.close()
        except AttributeError: pass
        s.p.poll() is None and s.p.kill(); s.p.wait(); time.sleep(.4)
    def quit(s):
        u.PostMessageW(s.h,0x10,0,0); s.p.wait(20); s.close()
def fix_geometry():
    x=App('D'); x.window(); time.sleep(2); u.ShowWindow(x.h,4); u.SetWindowPos(x.h,1,120,60,1376,899,0x10); time.sleep(1); x.quit()
def projet(nom,db,table=None,sort=None,filtre=None,sql=None,cols=None):
    import re
    tr=lambda s:s.replace('&','&amp;').replace('<','&lt;').replace('>','&gt;').replace('"','&quot;')
    x=open(B+'modele.sqbpro',encoding='utf8').read(); table=table or 't'
    x=x.replace('essai.db',db).replace('title="t"','title="%s"'%table).replace('"4,1:maint"','"4,%d:main%s"'%(len(table),table)).replace('name="t"','name="%s"'%table)
    if sort: x=x.replace('<sort/>','<sort><column index="%d" mode="%d"/></sort>'%sort)
    if filtre: x=x.replace('<filter_values/>','<filter_values><column index="%d" value="%s"/></filter_values>'%(filtre[0],tr(filtre[1])))
    if cols: x=re.sub('<column_widths>.*?</column_widths>','<column_widths>'+''.join('<column index="%d" value="%d"/>'%(i+1,c) for i,c in enumerate(cols))+'</column_widths>',x)
    if sql: x=x.replace('<sql name="SQL 1"></sql>','<sql name="SQL 1">%s</sql>'%tr(sql)).replace('current="1"/></window>','current="3"/></window>')
    open(B+nom+'.sqbpro','w',encoding='utf8').write(x); return B+nom+'.sqbpro'
def planche(noms,out,cols=2,w=950,h=620):
    o=Image.new('RGB',(w*cols,h*((len(noms)+cols-1)//cols)))
    for k,f in enumerate(noms):
        i=Image.open(B+f); i.thumbnail((w-10,h-10)); o.paste(i,((k%cols)*w,k//cols*h))
    o.save(B+out)
def classe(h):
    b=C.create_unicode_buffer(100); u.GetClassNameW(h,b,100); return b.value
def enfants(h):
    o=[]; u.EnumChildWindows(h,ENUM(lambda c,_:(o.append(c),True)[1]),0); return o
def fichier(pid,path,limit=15):
    path=path.replace('/','\\'); t=time.time()
    while time.time()-t<limit:
        for h,n,r in windows(pid):
            if classe(h)=='#32770':
                ed=[c for c in enfants(h) if classe(c)=='Edit' and u.IsWindowVisible(c)]
                bt=[c for c in enfants(h) if classe(c)=='Button' and u.GetDlgCtrlID(c)==1]
                if ed and bt:
                    time.sleep(.4); u.SendMessageW(ed[0],0x0C,0,path); time.sleep(.2); t0=time.perf_counter(); u.PostMessageW(bt[0],0xF5,0,0); return t0
        time.sleep(.05)
    raise SystemExit('pas de boite de fichier')
def img(x,px,py):
    r=W.RECT(); C.windll.dwmapi.DwmGetWindowAttribute(x.h,9,C.byref(r),16); p=W.POINT(r.left+px,r.top+py); u.ScreenToClient(x.h,C.byref(p)); return p.x,p.y
def clic(x,px,py,n=1): return x.click(*img(x,px,py),n)
def tape(x,t):
    for c in t:
        vk=0x60+int(c) if c.isdigit() else ord(c.upper()) if c.isalpha() else {' ':0x20}[c]; k=x.key(vk); time.sleep(.03)
    return k
def clic_h(h,px,py):
    r=W.RECT(); u.GetWindowRect(h,C.byref(r)); e=W.RECT(); C.windll.dwmapi.DwmGetWindowAttribute(h,9,C.byref(e),16); p=W.POINT(e.left+px,e.top+py); u.ScreenToClient(h,C.byref(p)); l=(p.y<<16)|(p.x&0xFFFF)
    u.PostMessageW(h,0x200,0,l); u.PostMessageW(h,0x201,1,l); u.PostMessageW(h,0x202,0,l); return time.perf_counter()
def photo(h,n):
    c=Cam(h); time.sleep(.5); f=c.now[1]; c.close(); save(f,n)
def fen(x): return [w for w in windows(x.p.pid) if w[0]!=x.h and w[2][2]>40]
