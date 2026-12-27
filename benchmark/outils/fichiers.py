from tous import *
import banc, sqlite3, zlib
def neuf(f):
    for g in __import__('glob').glob(B+f): os.remove(g)
def fin_fichier(x,f,t0,limit=240):
    import glob, hashlib
    der=None; t=t0
    while time.perf_counter()-t0<limit:
        try: g=[p for p in glob.glob(B+f) if os.path.getsize(p)>0]; s=(tuple(g),sum(os.path.getsize(p) for p in g),max([os.stat(p).st_mtime_ns for p in g] or [0]))
        except FileNotFoundError: continue
        n=time.perf_counter()
        if s!=der: der=s; t=n
        x.cam.frames.clear() if hasattr(x,'cam') else None
        if n-t>4 and s[1]:
            c=x.cpu(); time.sleep(1); 
            if x.cpu()-c<.4: return (t-t0)*1000
        time.sleep(.02)
    return None
def dlg(x,debut,limit=15,pas=()):
    t=time.time()
    while time.time()-t<limit:
        x.arbre()
        for w in x.vues():
            if w[1].startswith(debut): time.sleep(.5); return w[0]
        time.sleep(.1)
    raise SystemExit('pas de '+debut+' '+repr([w[1] for w in x.vues()]))
def choisit(x,path,limit=15):
    t=time.time()
    while time.time()-t<limit:
        x.arbre()
        for q in x.procs:
            try:
                if any(classe(w[0])=='#32770' for w in windows(q.pid)): return fichier(q.pid,path)
            except psutil.Error: pass
        time.sleep(.1)
    raise SystemExit('pas de boite')
def export(a):
    f='sortie-%s*.csv'%a; neuf(f); d=B+'sortie-%s.csv'%a; chaud('moyen.db'); plus=0
    if a in 'DG':
        x=lance(a,'moyen.db',args=[])
        if a=='D':
            import uiautomation as ui
            clic(x,23,41); time.sleep(.7); h=[w for w in fen(x)][0][0]
            try: ui.ControlFromHandle(h).MenuItemControl(Name='Exporter').GetExpandCollapsePattern().Expand()
            except Exception: pass
            time.sleep(.5); m=[w for w in fen(x) if w[0]!=h][0][0]; clic_h(m,60,37); time.sleep(1.2); w=fen(x); h=w[-1][0]; clic_h(h,94,70); time.sleep(.3); clic_h(h,94,53); time.sleep(.3); photo(h,'x-D.png'); clic_h(h,397,390)
        else:
            clic(x,30,47); banc.attend(x,.4); clic(x,45,360); banc.attend(x,.4); clic(x,290,362); banc.attend(x,.5); clic(x,408,420); banc.attend(x,.4); x.photo("x-G.png"); clic(x,921,605)
        t=fichier(x.p.pid,d)
    else:
        x=lance(a,'moyen.db')
        if a=='L':
            pc(x.h,95,226); time.sleep(.3); pc(x.h,95,226,1,1); time.sleep(.7); x.arbre(); l=[w for w in x.vues() if w[2][2]<400][0][0]; pc(l,70,257); h=dlg(x,'Export'); pc(h,560,501); time.sleep(.8); pc(h,320,195); time.sleep(.2); car(h,d); pc(h,40,324); time.sleep(.5); photo(h,'x-L.png'); t=pc(h,560,501)
        if a=='V':
            pc(x.h,12,138); time.sleep(1.5); pc(x.h,28,156); time.sleep(1.5); pc(x.h,80,192,1,1); time.sleep(1); menu(x,'Export Data'); h=dlg(x,'Data Transfer'); time.sleep(1); pc(h,200,292); time.sleep(.4)
            for i in range(3): bouton(h,'Next >'); time.sleep(1)
            for c in enfants(h):
                if classe(c)=='Edit':
                    b=C.create_unicode_buffer(300); u.SendMessageW(c,0xD,300,b)
                    if b.value[1:3]==':\\': u.SendMessageW(c,0x0C,0,B[:-1].replace('/','\\'))
                    if b.value.startswith('${table}'): u.SendMessageW(c,0x0C,0,'sortie-V')
            time.sleep(.5); photo(h,'x-V.png'); t=time.perf_counter(); bouton(h,'Proceed')
        if a=='T':
            geste(x,lambda:x.jclic(100,467)); p=x.ou('Export',exact=False); x.jclic(p[0],p[1]); time.sleep(.6); p=x.ou('CSV file'); x.jclic(p[0],p[1],modal=True); t=choisit(x,d)
        if a=='K':
            p=x.ou('ventes'); x.jclic(p[0],p[1],1,'right'); time.sleep(.6); p=x.ou('Export To File'); x.jclic(p[0],p[1]); time.sleep(1); p=x.ou('Choose'); x.jclic(p[0],p[1],modal=True); choisit(x,B[:-1]); time.sleep(1.5)
            p=x.js("(()=>{const e=[...document.querySelectorAll('input')].find(e=>String(e.value).startsWith('ventes_export'));const r=e.getBoundingClientRect();return [r.x+r.width/2,r.y+r.height/2]})()"); x.jclic(p[0],p[1]); x.jtouche('a','KeyA',65,2); x.jtape('sortie-K.csv'); time.sleep(.4); x.photo('x-K.png'); p=x.ou('Run'); t=x.jclic(p[0],p[1])
        if a=='H':
            editeur(x); plus=lancer(x,'SELECT * FROM ventes;'); pc(x.h,600,300,1,1); time.sleep(1)
            for k in (0x26,0x26,0x26,0x0D): u.PostMessageW(x.h,0x100,k,1); time.sleep(.15)
            h=dlg(x,'Exporter les lignes'); bouton(h,'Fichier'); time.sleep(.3); ed=[c for c in enfants(h) if classe(c)=='TButtonedEdit'][-1]; u.SendMessageW(ed,0x0C,0,d.replace('/','\\')); time.sleep(.4); photo(h,'x-H.png')
            rad=[c for c in enfants(h) if classe(c)=='TRadioButton']; ok=[u.SendMessageW(c,0xF0,0,0) for c in rad]; print('radios',ok); assert ok[0]==1
            t=time.perf_counter(); bouton(h,'OK')
    v=fin_fichier(x,f,t); m=x.mem()[0]; x.arbre(); x.photo('y-%s.png'%a); print([w[1:] for w in x.vues()]); x.close()
    import glob, hashlib
    g=glob.glob(B+f); n=sum(open(p,'rb').read().count(b'\n') for p in g); note('fichiers: exporter 5 M lignes en CSV',a,v and v+plus,lignes=n,mo=sum(map(os.path.getsize,g))>>20,md5=hashlib.md5(open(g[0],'rb').read().replace(b'\r\n',b'\n')).hexdigest() if g else None,mem=round(m)); neuf(f)
def lib(c,k):
    b=C.create_unicode_buffer(200); u.SendMessageW(c,0x148,k,b); return b.value
def exportj(a):
    f='sortie-%s*.json'%a; neuf(f); d=B+'sortie-%s.json'%a; chaud('moyen.db'); plus=0
    if a in 'DG':
        x=lance(a,'moyen.db',args=[])
        if a=='D':
            import uiautomation as ui
            clic(x,23,41); time.sleep(.7); h=[w for w in fen(x)][0][0]
            try: ui.ControlFromHandle(h).MenuItemControl(Name='Exporter').GetExpandCollapsePattern().Expand()
            except Exception: pass
            time.sleep(.5); m=[w for w in fen(x) if w[0]!=h][0][0]; clic_h(m,60,60); time.sleep(1.2); w=fen(x); h=w[-1][0]; clic_h(h,94,70); time.sleep(.3); clic_h(h,94,53); time.sleep(.3); clic_h(h,75,255); time.sleep(.3); photo(h,'xj-D.png'); clic_h(h,397,390)
        else:
            clic(x,30,47); banc.attend(x,.4); clic(x,45,360); banc.attend(x,.4); clic(x,290,362); banc.attend(x,.5); clic(x,408,420); banc.attend(x,.4); clic(x,474,464); banc.attend(x,.4); clic(x,408,501); banc.attend(x,.4); x.photo("xj-G.png"); clic(x,921,573)
        t=fichier(x.p.pid,d)
    else:
        x=lance(a,'moyen.db')
        if a=='L':
            pc(x.h,95,226); time.sleep(.3); pc(x.h,95,226,1,1); time.sleep(.7); x.arbre(); l=[w for w in x.vues() if w[2][2]<400][0][0]; pc(l,70,257); h=dlg(x,'Export'); pc(h,560,501); time.sleep(.8); pc(h,320,113); time.sleep(.6); x.arbre(); pp=[w for w in x.vues() if w[0] not in (h,x.h) and w[2][3]<200][0][0]; car(h,'JJ'); tch(pp,13); time.sleep(.6); pc(h,54,388); time.sleep(.3); pc(h,320,195); time.sleep(.2); car(h,d); pc(h,40,324); time.sleep(.5); photo(h,'xj-L.png'); t=pc(h,560,501)
        if a=='V':
            pc(x.h,12,138); time.sleep(1.5); pc(x.h,28,156); time.sleep(1.5); pc(x.h,80,192,1,1); time.sleep(1); menu(x,'Export Data'); h=dlg(x,'Data Transfer'); time.sleep(1); pc(h,180,344); time.sleep(.4)
            for i in range(3): bouton(h,'Next >'); time.sleep(1)
            for c in enfants(h):
                if classe(c)=='Edit':
                    b=C.create_unicode_buffer(300); u.SendMessageW(c,0xD,300,b)
                    if b.value[1:3]==':\\': u.SendMessageW(c,0x0C,0,B[:-1].replace('/','\\'))
                    if b.value.startswith('${table}'): u.SendMessageW(c,0x0C,0,'sortie-V')
            time.sleep(.5); photo(h,'xj-V.png'); t=time.perf_counter(); bouton(h,'Proceed')
        if a=='T':
            geste(x,lambda:x.jclic(100,467)); p=x.ou('Export',exact=False); x.jclic(p[0],p[1]); time.sleep(.6); p=x.ou('JSON'); x.jclic(p[0],p[1],modal=True); t=choisit(x,d)
        if a=='K':
            p=x.ou('ventes'); x.jclic(p[0],p[1],1,'right'); time.sleep(.6); p=x.ou('Export To File'); x.jclic(p[0],p[1]); time.sleep(1); p=x.ou('Choose'); x.jclic(p[0],p[1],modal=True); choisit(x,B[:-1]); time.sleep(1.5)
            p=x.js("(()=>{const e=[...document.querySelectorAll('input')].find(e=>String(e.value).startsWith('ventes_export'));const r=e.getBoundingClientRect();return [r.x+r.width/2,r.y+r.height/2]})()"); x.jclic(p[0],p[1]); x.jtouche('a','KeyA',65,2); x.jtape('sortie-K.json'); x.js("(()=>{const s=[...document.querySelectorAll('select')].find(s=>[...s.options].some(o=>o.text==='JSON'));s.selectedIndex=[...s.options].findIndex(o=>o.text==='JSON');s.dispatchEvent(new Event('change',{bubbles:true}))})()"); time.sleep(.6); x.photo('xj-K.png'); p=x.ou('Run'); t=x.jclic(p[0],p[1])
        if a=='H':
            editeur(x); plus=lancer(x,'SELECT * FROM ventes;'); pc(x.h,600,300,1,1); time.sleep(1)
            for k in (0x26,0x26,0x26,0x0D): u.PostMessageW(x.h,0x100,k,1); time.sleep(.15)
            h=dlg(x,'Exporter les lignes'); bouton(h,'Fichier'); time.sleep(.3); ed=[c for c in enfants(h) if classe(c)=='TButtonedEdit'][-1]; u.SendMessageW(ed,0x0C,0,d.replace('/','\\')); cb=[c for c in enfants(h) if classe(c).startswith('TComboBox')]
            for c in cb:
                q=u.SendMessageW(c,0x158,-1,C.c_wchar_p('JSON')) if False else next((k for k in range(u.SendMessageW(c,0x146,0,0)) if lib(c,k)=='JSON'),-1)
                if q>=0: u.SendMessageW(c,0x14E,q,0); u.SendMessageW(u.GetParent(c),0x111,(1<<16)|(u.GetDlgCtrlID(c)&0xFFFF),c)
            time.sleep(.5); u.SendMessageW(ed,0x0C,0,d.replace('/','\\')); time.sleep(.4); photo(h,'xj-H.png')
            rad=[c for c in enfants(h) if classe(c)=='TRadioButton']; ok=[u.SendMessageW(c,0xF0,0,0) for c in rad]; print('radios',ok); assert ok[0]==1
            t=time.perf_counter(); bouton(h,'OK')
    v=fin_fichier(x,f,t); m=x.mem()[0]; x.arbre(); x.photo('yj-%s.png'%a); print([w[1:] for w in x.vues()]); x.close()
    import glob, hashlib
    import re
    g=glob.glob(B+f); n=q=0; der=b''
    if a=='L' and g:
        for l in re.finditer(rb'\[\s*\d+,\s*\d+,\s*"[^"]*",\s*(\d+),',open(g[0],'rb').read()): n+=1; q+=int(l.group(1))
    for p in g if a!='L' else []:
        with open(p,'rb') as h:
            reste=b''
            while True:
                b=h.read(1<<26)
                if not b: break
                b=reste+b; m2=re.findall(rb'"qte"\s*:\s*"?(\d+)"?(?=[\s,}])',b); c=b.rfind(b'"qte"'); fin=re.search(rb'"qte"\s*:\s*"?\d+"?[\s,}]',b[c:]) if c>=0 else None
                n+=len(m2); q+=sum(map(int,m2)); reste=b[c+fin.end():] if fin else b[c:] if c>=0 else b[-20:]
    note('fichiers: exporter 5 M lignes en JSON',a,v and v+plus,lignes=n,qte=q,mo=sum(map(os.path.getsize,g))>>20,mem=round(m)); print(open(g[0],'rb').read(230) if g else None); neuf(f)
def verdict(e,a,v,f,t,**k):
    c=sqlite3.connect(f)
    try: n=c.execute('select count(*),sum(qte),sum(length(produit)),round(sum(prix)) from '+t).fetchone()
    except Exception as z: n=str(z)
    c.close(); note(e,a,v,lignes=n,**k)
def taille(p):
    try: return os.path.getsize(p)
    except OSError: return -1
def coche(f='m-D0.png'):
    from PIL import Image
    i=Image.open(B+f).convert('RGB'); return sum(1 for x in range(144,157) for y in range(69,82) if i.getpixel((x,y))[0]<120)>30
class Suivi:
    def fini(s,t,limit=60):
        while time.perf_counter()-t<limit:
            l=[z for z,e in s.log if e[1]<0 and z>t]
            if l and s.log[-1][1][1]<0 and time.perf_counter()-l[-1]>1.5: return (l[-1]-t)*1000
            time.sleep(.05)
        return None
    def __init__(s,f):
        import threading
        s.f=f; s.log=[]; s.go=True; s.t=threading.Thread(target=s.run,daemon=True); s.t.start()
    def run(s):
        der=None
        while s.go:
            e=tuple(taille(s.f+k) for k in ('','-journal','-wal'))
            if e!=der: s.log.append((time.perf_counter(),e)); der=e
            time.sleep(.005)
def attend_fin(x,t,limit=240,calm=3): return x.calm(t0=t,limit=limit,calm=calm)
def importe(a):
    f=banc.frais('essai.db'); chaud('import.csv'); csv=B+'import.csv'; e=0
    if a=='H': c=sqlite3.connect(f); c.execute('create table import(id integer,client integer,produit text,qte integer,prix real,le text)'); c.commit(); c.close()
    if a=='K': print('payant'); return
    x=lance(a,'tmp.db',args=['--import-csv',csv] if a in 'DG' else [])
    if a=='D': time.sleep(1); h=fen(x)[0][0]; photo(h,'m-D0.png'); coche() or clic_h(h,150,75); time.sleep(2); photo(h,'m-D1.png'); print('entete',coche('m-D1.png')); t=clic_h(h,658,725)
    if a=='G': x.photo('m-G0.png'); t=clic(x,1075,696)
    if a=='L':
        pc(x.h,250,42); time.sleep(.6); x.arbre(); l=[w for w in x.vues() if w[2][2]<400][0][0]; pc(l,60,204); h=dlg(x,'Import data'); pc(h,270,195); time.sleep(.2); car(h,csv); pc(h,40,324); time.sleep(.6); pc(h,460,414); time.sleep(1); photo(h,'m-L0.png'); t=pc(h,460,414)
    if a=='T':
        x.jclic(95,440,1,'right'); time.sleep(.6); p=x.ou('Import'); x.jclic(p[0],p[1]); time.sleep(2); p=x.ou('Add file(s)','input,button'); x.jclic(p[0],p[1],modal=True); choisit(x,csv); time.sleep(2.5); x.jclic(720,657,3); time.sleep(.2); x.jtouche('a','KeyA',65,2); x.jtape('import'); x.jclic(700,780); time.sleep(.6); x.photo('m-T0.png'); p=x.ou('Run',exact=False); t=x.jclic(p[0],p[1])
    if a=='V':
        pc(x.h,12,138); time.sleep(1.5); pc(x.h,75,156,1,1); time.sleep(1); menu(x,'Import Data'); h=dlg(x,'Data Transfer'); time.sleep(1); bouton(h,'Next >'); time.sleep(2); pc(h,262,115); choisit(x,csv); time.sleep(2)
        for i in range(3): bouton(h,'Next >'); time.sleep(1.5)
        photo(h,'m-V0.png'); t=time.perf_counter(); bouton(h,'Proceed')
    if a=='H':
        pc(x.h,66,133,2); time.sleep(1); pc(x.h,90,155); time.sleep(1); pc(x.h,264,63); h=dlg(x,'Importation'); E=enfants(h); val={}
        def lit(c): b=C.create_unicode_buffer(300); u.SendMessageW(c,0xD,300,b); return b.value
        for c in E:
            k=classe(c); v=lit(c)
            if k=='TButtonedEdit': u.SendMessageW(c,0x0C,0,csv.replace('/','\\'))
            if k=='TEdit' and v==';': u.SendMessageW(c,0x0C,0,',')
            if k=='TEdit' and v=='\\r\\n': u.SendMessageW(c,0x0C,0,NL)
            if k=='TComboBox': val[c]=v
        print(val); time.sleep(1); photo(h,'m-H0.png'); t=time.perf_counter(); bouton(h,'Importer')
    sv=Suivi(f); v=attend_fin(x,t); x.photo('m-%s.png'%a); x.arbre(); print([w[1:] for w in x.vues()],[l[0] for l in x.log][-4:])
    ti=t
    if a in 'DG':
        if a=='D':
            for w in fen(x): u.PostMessageW(w[0],0x100,0x0D,1); u.PostMessageW(w[0],0x101,0x0D,0xC0000001)
            time.sleep(.8)
        t=clic(x,462,64) if a=='D' else clic(x,1105,83); e=sv.fini(t); time.sleep(.5); x.photo('n-%s.png'%a)
    sv.go=False; r=lambda q:[(round((z-q)*1000),e) for z,e in sv.log]; print('import',r(ti)[:3],r(ti)[-3:]); print('enreg',r(t)[-4:]); x.close(); verdict('fichiers: importer un CSV de 2 M lignes',a,v and v+e,f,'import',enreg=round(e))
NL='\\r\\n' if b'\r\n' in open(B+'import.csv','rb').read(200) else '\\n'
def script(a):
    f=banc.frais('essai.db'); q=B+'dump.sql'; chaud('dump.sql'); sv=Suivi(f); plus=0; lim=int(os.environ.get('LIMS','150'))
    if a in 'DG':
        x=lance(a,'tmp.db',args=['-s',q],attendre=False) if 'attendre' in lance.__code__.co_varnames else lance(a,'tmp.db',args=['-s',q]); t=x.t0
        if a=='D': plus=x.pret; t=clic(x,462,64)
    else: x=lance(a,'tmp.db')
    if a=='L':
        pc(x.h,250,42); time.sleep(.6); x.arbre(); l=[w for w in x.vues() if w[2][2]<400][0][0]; pc(l,60,180); h=dlg(x,'Execute SQL'); pc(h,150,88); time.sleep(.2); car(h,q); time.sleep(.5); photo(h,'s-L0.png'); t=pc(h,264,436)
    if a=='T':
        x.jclic(114,109,1,'right'); time.sleep(.6); p=x.ou('Restore database backup'); x.jclic(p[0],p[1]); time.sleep(1.5); p=x.ou('Browse'); x.jclic(p[0],p[1]); time.sleep(1); x.jclic(561,215,modal=True); choisit(x,q); time.sleep(1); x.photo('s-T0.png'); p=x.ou('Run',exact=False); t=x.jclic(p[0],p[1])
    if a=='H':
        pc(x.h,524,63); choisit(x,q); fenetre=lambda s:[w[0] for w in (x.arbre(),x.vues())[1] if s in w[1]]
        while not fenetre('Confirmation'): time.sleep(.2)
        
        for _ in range(20):
            c=fenetre('Confirmation')
            if c: time.sleep(.4); bouton(c[0],'Oui') or bouton(c[0],'&Oui')
            if fenetre('Ouverture des'): break
            time.sleep(.3)
        time.sleep(.5); t=time.perf_counter(); print('direct',bouton(fenetre('Ouverture des')[0],'Exécuter le(s) fichier(s) directement'))
    if a=='V':
        pc(x.h,700,300); time.sleep(.3); pc(x.h,700,300,1,1); time.sleep(1); x.arbre(); m=[w[0] for w in x.vues() if classe(w[0])=='#32768'][-1]
        sub=u.GetSubMenu(u.SendMessageW(m,0x1E1,0,0)&0xFFFFFFFFFFFFFFFF,1); u.SendMessageTimeoutW(x.h,0x117,C.c_size_t(sub),1,2,3000,C.byref(C.c_size_t())); time.sleep(.5)
        i=[k for n,z,k in menus(sub) if z=='Import SQL script'][0]; u.PostMessageW(x.h,0x111,i,0); time.sleep(.3); u.PostMessageW(x.h,0x1F,0,0); t=choisit(x,q); plus=x.calm(t0=t,limit=60,calm=2); print('charge',plus); x.photo('s-V0.png'); t=pc(x.h,360,166)
    if a=='K':
        editeur(x); txt=open(q,encoding='utf8').read(); t=time.perf_counter(); x.ws.envoie('Input.insertText',text=txt) if hasattr(x,'ws') else x.jtape(txt); plus=x.calm(t0=t,limit=60,calm=3); print('colle',plus); x.photo('s-K0.png'); p=x.ou('Run All'); t=x.jclic(p[0],p[1],modal=True)
    e=sv.fini(t,lim); time.sleep(1); x.photo('s-%s.png'%a); x.arbre(); print([w[1] for w in x.vues()]); sv.go=False; print([(round((z-t)*1000),k) for z,k in sv.log][-4:],round(x.mem()[0])); x.close(); verdict('fichiers: script de 500 000 INSERT',a,e and e+(plus or 0),f,'ins',avant=round(plus or 0))
if __name__=='__main__':
    for a in sys.argv[2]:
        try: globals()[sys.argv[1]](a)
        except BaseException as e:
            import traceback; print('ECHEC',a,traceback.format_exc()[-700:],flush=True)
            for p in TOUS:
                try:
                    for q in psutil.Process(p.pid).children(recursive=True)+[psutil.Process(p.pid)]: q.kill()
                except psutil.Error: pass
