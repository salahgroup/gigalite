import os; BASE=os.environ.get('GIGALITE_BENCH','C:/gigalite-banc').replace('\\','/')
import sys
from outil import *
import outil, socket, json, base64, struct, urllib.request
CONC=BASE+'/conc/'
PROF=CONC+'prof/'
EXE={'D':CONC+'db4s/DB Browser for SQLite.exe','G':G,'L':CONC+'letos/Letos/letos.exe','H':CONC+'heidi/heidisql.exe','V':CONC+'dbeaver/dbeaver/dbeaver.exe','T':CONC+'dbgate/DbGate.exe','K':CONC+'beekeeper/Beekeeper Studio.exe'}
NOM={'D':'DB Browser','G':'GigaLite','L':'Letos (ex-SQLiteStudio)','H':'HeidiSQL','V':'DBeaver','T':'DbGate','K':'Beekeeper Studio'}
DOS={'L':'letos','H':'heidi','V':'dbeaver','T':'dbgate','K':'beekeeper'}
def environ(a,**k):
    e=env()
    if a in DOS:
        p=PROF+DOS[a]; e.update(APPDATA=p.replace('/','\\')+'\\Roaming',LOCALAPPDATA=p.replace('/','\\')+'\\Local')
        if a in 'TK': e.update(WORKSPACE_DIR=p+'/ws')
    e.update(k); return e
class Multi(App):
    def __init__(s,a,*args,env=None,titre=None,mini=(700,400)):
        s.app=a; s.titre=titre; s.mini=mini; c=[EXE[a],*args]
        if a=='D': c=[EXE['D'],'-S',B+'db4s.ini',*args]
        s.port=None
        if a in 'TK':
            k=socket.socket(); k.bind(('127.0.0.1',0)); s.port=k.getsockname()[1]; k.close()
            c+=['--remote-debugging-port=%d'%s.port,'--remote-allow-origins=*','--user-data-dir='+PROF+DOS[a]+'/ud','--disable-features=CalculateNativeWinOcclusion','--disable-backgrounding-occluded-windows']
        s.t0=time.perf_counter(); si=subprocess.STARTUPINFO(); si.dwFlags=1; si.wShowWindow=4
        s.p=subprocess.Popen(c,env=environ(a,**(env or {})),startupinfo=si,stdout=subprocess.DEVNULL,stderr=subprocess.DEVNULL); TOUS.append(s.p); s.ps=psutil.Process(s.p.pid); s.h=None; s.arbre(); s.fini_cpu={}
    def arbre(s):
        try: s.procs=[s.ps]+s.ps.children(recursive=True)
        except psutil.Error: s.procs=[]
        s.t_arbre=time.perf_counter(); return s.procs
    def vues(s): return [w for q in s.procs for w in windows(q.pid)]
    def window(s,limit=90):
        while time.perf_counter()-s.t0<limit:
            if time.perf_counter()-s.t_arbre>.2: s.arbre()
            for h,n,r in s.vues():
                if r[2]>s.mini[0] and r[3]>s.mini[1] and (s.titre is None or s.titre(n)):
                    s.h=h; s.r=r; s.t_win=time.perf_counter()-s.t0
                    try: s.cam=Cam(h); s.prev=None
                    except Exception: time.sleep(.01); continue
                    u.SetWindowPos(h,1,60,40,1376,899,0x10); return s
            if s.p.poll() is not None and not s.arbre(): raise SystemExit('mort '+str(s.p.returncode))
            time.sleep(.002)
        raise SystemExit('pas de fenetre')
    def cpu(s):
        t=0
        for q in s.procs:
            try: c=q.cpu_times(); s.fini_cpu[q.pid]=c.user+c.system
            except psutil.Error: pass
        return sum(s.fini_cpu.values())
    def io(s):
        t=0
        for q in s.procs:
            try: c=q.io_counters(); t+=c.read_bytes+c.write_bytes
            except psutil.Error: pass
        return t
    def calm(s,t0=None,calm=1.5,limit=120,seuil=60,busy=.12):
        t0=t0 or s.t0; last=getattr(s,'prev',None); tl=t0; log=[]; hist=[]; vues=None; tour=0; entree=time.perf_counter()
        busy={'T':.3,'K':.3,'V':.3}.get(s.app,busy)
        while True:
            t=time.perf_counter(); tour+=1
            while s.cam.frames:
                tf,a=s.cam.frames.pop(0); s.last=a; b=a[32:]
                if last is None or last.shape!=b.shape or np.count_nonzero(b!=last)>seuil: tl=max(tf,t0); log.append((round((tl-t0)*1000,1),b)); last=b
                if len(log)>60: del log[1:20]
            if t-s.t_arbre>.5: s.arbre()
            v=s.vues()
            if v!=vues:
                if vues is not None: tl=max(tl,t); log.append((round((t-t0)*1000,1),None))
                vues=v
            hist.append((t,s.cpu(),s.io()))
            while hist[0][0]<t-calm: hist.pop(0)
            s.log=log; s.prev=last
            if t-tl>calm and t-entree>calm and hasattr(s,'last') and (hist[-1][1]-hist[0][1])<busy*calm and hist[-1][2]-hist[0][2]<4e5:
                if s.repond(): return (tl-t0)*1000
            if t-t0>limit: return None
            time.sleep(.01)
    def mem(s):
        s.arbre(); m=0
        for q in s.procs:
            try: m+=q.memory_full_info().uss
            except psutil.Error: pass
        return m/2**20,
    def photo(s,n): save(s.cam.now[1],n)
    def close(s):
        try: s.cam.close()
        except AttributeError: pass
        for q in s.arbre()[::-1]:
            try: q.kill()
            except psutil.Error: pass
        time.sleep(.6)
    def cdp(s,attente=30):
        t=time.time()
        while time.time()-t<attente:
            try:
                L=[x for x in json.load(urllib.request.urlopen('http://127.0.0.1:%d/json'%s.port,timeout=2)) if x['type']=='page' and not x['url'].startswith('devtools')]
                if L: s.ws=WS(L[0]['webSocketDebuggerUrl']); return s
            except Exception: pass
            time.sleep(.2)
        raise SystemExit('pas de cdp')
    def js(s,e):
        r=s.ws.cmd('Runtime.evaluate',expression=e,returnByValue=True,awaitPromise=True,userGesture=True)
        if 'exceptionDetails' in r: raise RuntimeError(str(r['exceptionDetails'])[:400])
        return r['result'].get('value')
    def jclic(s,x,y,n=1,b='left',modal=False):
        s.ws.cmd('Input.dispatchMouseEvent',type='mouseMoved',x=x,y=y); t=time.perf_counter()
        for i in range(1,n+1):
            s.ws.cmd('Input.dispatchMouseEvent',type='mousePressed',x=x,y=y,button=b,clickCount=i); (s.ws.envoie if modal else s.ws.cmd)('Input.dispatchMouseEvent',type='mouseReleased',x=x,y=y,button=b,clickCount=i)
        return t
    def jtape(s,t): s.ws.cmd('Input.insertText',text=t); return time.perf_counter()
    def jtouche(s,k,code,vk,mod=0):
        t=time.perf_counter(); s.ws.cmd('Input.dispatchKeyEvent',type='rawKeyDown',key=k,code=code,windowsVirtualKeyCode=vk,modifiers=mod); s.ws.cmd('Input.dispatchKeyEvent',type='char',text='\r') if vk==13 else None; s.ws.cmd('Input.dispatchKeyEvent',type='keyUp',key=k,code=code,windowsVirtualKeyCode=vk,modifiers=mod); return t
    def ou(s,texte,sel='*',k=0,exact=True):
        return s.js("(()=>{const t=%s,o=[...document.querySelectorAll(%s)].filter(e=>{const x=String(e.innerText||e.value||e.placeholder||e.title||'').trim();return (%s?x===t:x.includes(t))&&e.getClientRects().length&&![...e.children].some(c=>{const y=String(c.innerText||'').trim();return %s?y===t:y.includes(t)})});const e=o[%d];if(!e)return null;const r=e.getBoundingClientRect();return [r.x+r.width/2,r.y+r.height/2,o.length]})()"%(json.dumps(texte),json.dumps(sel),str(exact).lower(),str(exact).lower(),k))
class WS:
    def __init__(s,url):
        h,p=url[5:].split('/',1); ho,po=h.split(':'); s.s=socket.create_connection((ho,int(po)),timeout=60); s.b=b''
        s.s.sendall(('GET /%s HTTP/1.1\r\nHost: %s\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: %s\r\nSec-WebSocket-Version: 13\r\n\r\n'%(p,h,base64.b64encode(os.urandom(16)).decode())).encode())
        while b'\r\n\r\n' not in s.b: s.b+=s.s.recv(4096)
        s.b=s.b.split(b'\r\n\r\n',1)[1]; s.n=0
    def lit(s,n):
        while len(s.b)<n:
            d=s.s.recv(1<<16)
            if not d: raise OSError('ferme')
            s.b+=d
        r,s.b=s.b[:n],s.b[n:]; return r
    def msg(s):
        o=b''
        while True:
            a,b=s.lit(2); n=b&127
            if n==126: n=struct.unpack('>H',s.lit(2))[0]
            elif n==127: n=struct.unpack('>Q',s.lit(8))[0]
            d=s.lit(n)
            if a&15 in(1,2,0): o+=d
            if a&128 and a&15<3: return json.loads(o)
    def envoie(s,m,**p):
        s.n+=1; d=json.dumps(dict(id=s.n,method=m,params=p)).encode(); k=os.urandom(4); n=len(d)
        s.s.sendall(b'\x81'+(bytes([128|n]) if n<126 else b'\xfe'+struct.pack('>H',n) if n<65536 else b'\xff'+struct.pack('>Q',n))+k+bytes(c^k[i%4] for i,c in enumerate(d)))
    def cmd(s,m,**p):
        s.envoie(m,**p)
        while True:
            r=s.msg()
            if r.get('id')==s.n:
                if 'error' in r: raise RuntimeError(str(r['error']))
                return r['result']
u.ChildWindowFromPointEx.argtypes=[W.HWND,W.POINT,C.c_uint]; u.ChildWindowFromPointEx.restype=W.HWND
def cible(h,px,py):
    r=W.RECT(); C.windll.dwmapi.DwmGetWindowAttribute(h,9,C.byref(r),16); X,Y=r.left+px,r.top+py
    while True:
        p=W.POINT(X,Y); u.ScreenToClient(h,C.byref(p)); c=u.ChildWindowFromPointEx(h,p,1)
        if not c or c==h: return h,p.x,p.y
        h=c
def pc(h,px,py,n=1,b=0,mod=0):
    h,x,y=cible(h,px,py); l=(y<<16)|(x&0xFFFF); d,f,dd,v=((0x201,0x202,0x203,1),(0x204,0x205,0x206,2))[b]; u.PostMessageW(h,0x200,0,l); time.sleep(.02); t=time.perf_counter()
    for i in range(n): u.PostMessageW(h,dd if i%2 else d,v|mod,l); u.PostMessageW(h,f,mod,l)
    return t
def car(h,s):
    for c in s: u.PostMessageW(h,0x102,ord(c),1); time.sleep(.005)
def tch(h,vk):
    sc=u.MapVirtualKeyW(vk,0)|(0x100 if 0x21<=vk<=0x2E else 0); t=time.perf_counter(); u.PostMessageW(h,0x100,vk,1|(sc<<16)); time.sleep(.01); u.PostMessageW(h,0x101,vk,0xC0000001|(sc<<16)); return t
def adopte(x,h=None):
    x.arbre(); x.h=h or max(x.vues(),key=lambda w:w[2][2]*w[2][3])[0]; u.SetWindowPos(x.h,1,60,40,1376,899,0x10); x.cam=Cam(x.h); x.prev=None; time.sleep(.6); return x
def bouton(h,n):
    for c in enfants(h):
        b=C.create_unicode_buffer(100); u.GetWindowTextW(c,b,100)
        if b.value.replace('&','')==n and u.IsWindowVisible(c) : u.PostMessageW(c,0xF5,0,0); return True
class MII(C.Structure): _fields_=[('cb',C.c_uint),('mask',C.c_uint),('type',C.c_uint),('state',C.c_uint),('id',C.c_uint),('sub',C.c_void_p),('a',C.c_void_p),('b',C.c_void_p),('data',C.c_void_p),('txt',C.c_wchar_p),('cch',C.c_uint),('bmp',C.c_void_p)]
u.SendMessageW.restype=C.c_ssize_t; u.GetMenuItemCount.argtypes=[C.c_void_p]; u.GetMenuItemInfoW.argtypes=[C.c_void_p,C.c_uint,C.c_bool,C.c_void_p]
def menu(x,texte,proprio=None):
    x.arbre(); m=[w[0] for w in x.vues() if classe(w[0])=='#32768'][-1]; hm=u.SendMessageW(m,0x1E1,0,0)&0xFFFFFFFFFFFFFFFF; tout=[]
    for i in range(u.GetMenuItemCount(hm)):
        b=C.create_unicode_buffer(200); q=MII(); q.cb=C.sizeof(MII); q.mask=0x42; q.txt=C.cast(b,C.c_wchar_p); q.cch=200; u.GetMenuItemInfoW(hm,i,True,C.byref(q)); t=b.value.split('\t')[0].replace('&',''); tout.append(t)
        if t==texte: u.PostMessageW(proprio or x.h,0x111,q.id,0); time.sleep(.2); u.PostMessageW(proprio or x.h,0x1F,0,0); return time.perf_counter()
    raise SystemExit('menu: '+repr(tout))
u.GetMenu.restype=C.c_void_p; u.GetSubMenu.restype=C.c_void_p; u.GetSubMenu.argtypes=[C.c_void_p,C.c_int]
def menus(hm,niv=0):
    o=[]
    for i in range(u.GetMenuItemCount(hm)):
        b=C.create_unicode_buffer(200); q=MII(); q.cb=C.sizeof(MII); q.mask=0x46; q.txt=C.cast(b,C.c_wchar_p); q.cch=200; u.GetMenuItemInfoW(hm,i,True,C.byref(q)); t=b.value.split('\t')[0].replace('&',''); o.append((niv,t,q.id))
        if q.sub: o+=menus(q.sub,niv+1)
    return o
def cmd_h(x,texte):
    i=[q for n,t,q in menus(u.GetMenu(x.h)) if t.startswith(texte)][0]; t=time.perf_counter(); u.PostMessageW(x.h,0x111,i,0); return t
