import os; BASE=os.environ.get('GIGALITE_BENCH','C:/gigalite-banc').replace('\\','/')
from outil import *
import json,random
R=json.load(open(B+os.environ.get('RES','res.json'))) if os.path.exists(B+os.environ.get('RES','res.json')) and os.environ.get('SUITE') else {}
def note(e,a,v,**k):
    R.setdefault(e,{}).setdefault(a,[]).append(v); print(f'{e:28} {a} {v}',k or '',flush=True); json.dump(R,open(B+os.environ.get('RES','res.json'),'w'),indent=1)
ALLER={'D':(720,853),'G':(205,839)}
def rempli(im,a):
    z=im[230:780,60:560]; return np.count_nonzero(z!=np.bincount((z.ravel()&0xFFFFFF).astype(np.int64)%65521).argmax()) if False else np.count_nonzero(z[:, 1:]!=z[:, :-1])>6000
def ouvre(a,*args,limit=120):
    x=App(a,*args); x.window(); x.fini=x.calm(limit=limit); return x
def gros(a,suite=('saut','sauts','molette','filtre','tri')):
    x=App(a,'-t','mesures',B+'gros.db'); x.window(); r=x.calm(limit=120); note('gros: tout affiché et compté',a,round(r))
    pre=next((t for t,b in x.log if b is not None and b.shape[0]>800 and rempli(b,a)),None); note('gros: premières lignes',a,pre)
    note('gros: mémoire (Mo)',a,round(x.mem()[0],1)); save(x.last,f'b-{a}-ouvert.png'); x.saut=False
    def va(n):
        clic(x,*((330,839) if a=='G' and x.saut else ALLER[a]),2 if a=='D' else 1); x.saut=True; time.sleep(.25)
        if a=='D':
            for _ in range(9): x.key(0x08)
        tape(x,str(n)); x.calm(t0=time.perf_counter(),limit=5,calm=.5); t=x.key(0x0D); return x.calm(t0=t,limit=100,calm=1.0)
    if 'saut' in suite: v=va(9000000); note('gros: aller à la ligne 9 000 000',a,round(v)); save(x.last,f'b-{a}-saut.png')
    if 'sauts' in suite:
        random.seed(3); v=[va(random.randrange(10**6,99*10**5)) for _ in range(6)]; note('gros: 6 sauts au hasard (moy.)',a,round(sum(v)/6)); save(x.last,f'b-{a}-sauts.png')
    if 'molette' in suite: molette(x,a)
    if 'filtre' in suite:
        clic(x,528,210) if a=='D' else clic(x,640,189); time.sleep(.4); t=tape(x,'9e3779b9'); note('gros: filtrer un texte',a,round(x.calm(t0=t,limit=250,calm=2.5) or -1)); save(x.last,f'b-{a}-filtre.png'); note('gros: mémoire après filtre',a,round(x.mem()[0],1))
    x.close()
    if 'tri' in suite:
        x=ouvre(a,'-t','mesures',B+'gros.db'); t=clic(x,350,189) if a=='D' else clic(x,430,165); v=x.calm(t0=t,limit=250,calm=2.5); note('gros: trier une colonne',a,v and round(v)); save(x.last,f'b-{a}-tri.png'); note('gros: mémoire après tri',a,round(x.mem()[0],1)); x.close()
def molette(x,a):
    if a=='G': u.PostMessageW(x.h,0x86,1,0); u.PostMessageW(x.h,7,0,0); time.sleep(.2)
    clic(x,300,400); x.calm(t0=time.perf_counter(),limit=5,calm=.6); t0=time.perf_counter(); x.cam.frames.clear(); ts=[]; k=0
    while time.perf_counter()-t0<4:
        u.PostMessageW(x.h,0x100,0x22,1|((u.MapVirtualKeyW(0x22,0)|0x100)<<16)); k+=1; fin=t0+k*.01
        while time.perf_counter()<fin:
            while x.cam.frames:
                f=x.cam.frames.pop(0); s=zlib.crc32(f[1][230:780,60:560].tobytes())
                if not ts or s!=ts[-1][1]: ts.append((f[0],s))
            time.sleep(.001)
    u.PostMessageW(x.h,0x101,0x22,0xC0000001|((u.MapVirtualKeyW(0x22,0)|0x100)<<16)); tt=[t0]+[t for t,_ in ts]; trous=[(b-c)*1000 for c,b in zip(tt,tt[1:])]
    note('gros: pages en continu, images/s',a,round(len(ts)/4,1)); note('gros: pages en continu, pire arrêt (ms)',a,round(max(trous or [4000])),ou=sorted(((round(b-c),round((d-t0)*1000)) for c,b,d in zip([0]*len(trous),trous,tt[1:])),reverse=True)[:4]); r=x.calm(t0=time.perf_counter(),limit=60,calm=1); save(x.last,f'b-{a}-molette.png')
import zlib
REQ={'groupes':"SELECT produit, count(*) AS n, sum(qte*prix) AS total, avg(prix) FROM ventes GROUP BY produit ORDER BY total DESC;",
'jointure':"SELECT c.ville, count(*) AS n, sum(v.qte*v.prix) AS ca FROM ventes v JOIN clients c ON c.id=v.client GROUP BY c.ville ORDER BY ca DESC;",
'tout':"SELECT * FROM ventes;",
'tri':"SELECT * FROM ventes ORDER BY prix, produit;",
'fenêtre':"SELECT id, client, prix, row_number() OVER (PARTITION BY client ORDER BY prix DESC) AS rang FROM ventes;",
'texte':"SELECT count(*), max(length(produit)) FROM ventes WHERE produit LIKE '%lou%5' OR upper(produit) LIKE 'VIS%9';"}
def sql(a,noms=REQ):
    for n in noms:
        f=projet('q','moyen.db','clients',sql=REQ[n]); x=ouvre(a,f); time.sleep(.5); t=clic(x,131,121) if a=='D' else clic(x,60,161); v=x.calm(t0=t,limit=200,calm=2); note('sql: '+n,a,v and round(v),pic=x.ps.memory_info().peak_wset>>20,fin=[l[0] for l in x.log][-4:]); save(x.last,f's-{a}-{list(REQ).index(n)}.png'); x.close()

import shutil, sqlite3, lot
def frais(src,nom='tmp.db'):
    f=B+nom
    for e in ('','-journal','-wal','-shm'):
        if os.path.exists(f+e): os.remove(f+e)
    shutil.copyfile(B+src,f)
    with open(f,'rb') as h:
        while h.read(1<<24): pass
    time.sleep(1); return f
def maintenant(): return time.perf_counter()
def attend(x,t=.6): x.calm(t0=maintenant(),limit=8,calm=t)
def depart(a):
    x=App(a); x.window(); note('départ: fenêtre vide prête',a,round(x.calm(limit=20)))
    note('départ: mémoire à vide (Mo)',a,round(x.mem()[0],1)); x.close()
    x=App(a,'-t','t',B+'essai.db'); x.window(); note('départ: ouvrir une petite base',a,round(x.calm(limit=20)))
    note('départ: mémoire, petite base (Mo)',a,round(x.mem()[0],1)); time.sleep(4); c=x.cpu(); time.sleep(10); note('départ: processeur au repos (ms/10 s)',a,round((x.cpu()-c)*1000))
    v=[]
    for k in range(3):
        for p in (((68,92),(247,92)) if a=='D' else ((55,82),(150,82))): t=clic(x,*p); v.append(x.calm(t0=t,limit=8,calm=.6))
    note("départ: changer d'onglet",a,round(sum(v)/6)); save(x.last,f'a-{a}.png'); x.close()
def disque(a):
    d=BASE+'/db64/app' if a=='D' else None
    t=sum(os.path.getsize(os.path.join(r,f)) for r,_,fs in os.walk(d) for f in fs) if d else os.path.getsize(G)
    note('départ: place sur le disque (Mo)',a,round(t/2**20,1))
def importe(a):
    f=frais('essai.db'); x=App(a,f,'--import-csv',B+'import.csv'); x.window(); x.calm(limit=30)
    if a=='D':
        time.sleep(1); h=fen(x)[0][0]; clic_h(h,150,75); time.sleep(2); t=clic_h(h,658,725)
    else: t=clic(x,1075,696)
    d=x.calm(t0=t,limit=250); e=0; save(x.last,f'i-{a}.png'); autres=[w[1:] for w in fen(x)]
    if a=='D':
        for w in fen(x): u.PostMessageW(w[0],0x100,0x0D,1); u.PostMessageW(w[0],0x101,0x0D,0xC0000001)
        time.sleep(.8)
    t=clic(x,462,64) if a=='D' else clic(x,1105,83); e=x.calm(t0=t,limit=60); pic=x.ps.memory_info().peak_wset>>20; x.close()
    c=sqlite3.connect(f)
    try: n=c.execute('select count(*),sum(qte) from import').fetchone()
    except Exception as z: n=str(z)
    c.close(); note('fichiers: importer un CSV de 2 M lignes',a,d and round(d+e),pic=pic,lignes=n,enreg=round(e),autres=autres)
def exporte(a,quoi,src='moyen.db'):
    f=B+'sortie.'+quoi; os.path.exists(f) and os.remove(f); petit=src!='moyen.db'
    x=App(a,B+src); x.window(); x.calm(limit=20)
    if a=='D':
        import uiautomation as ui
        clic(x,23,41); time.sleep(.7); h=fen(x)[0][0]
        try: ui.ControlFromHandle(h).MenuItemControl(Name='Exporter').GetExpandCollapsePattern().Expand()
        except Exception: pass
        time.sleep(.5); m=[w for w in fen(x) if w[0]!=h][0][0]; clic_h(m,60,{'sql':15,'csv':37,'json':59}[quoi]); time.sleep(1.2); w=fen(x); h=w[-1][0]; photo(h,f'x-D-{quoi}.png')
        if quoi!='sql' and not petit: clic_h(h,94,70); time.sleep(.3); clic_h(h,94,53); time.sleep(.3)
        clic_h(h,*({'csv':(397,390)}.get(quoi) or (w[-1][2][2]-16-130,w[-1][2][3]-8-22)))
    else:
        clic(x,30,47); attend(x,.4); clic(x,45,360); attend(x,.4); clic(x,290,362 if quoi!='sql' else 392); attend(x,.5)
        if quoi!='sql':
            if petit: clic(x,475,464); attend(x,.4); clic(x,410,420); attend(x,.4); save(x.last,'x-G-petit.png')
            else:
                clic(x,410,436); attend(x,.4)
                if quoi=='json': clic(x,475,480); attend(x,.4)
        save(x.last,f'x-G-{quoi}.png'); clic(x,*((921,557) if petit else {'csv':(922,590),'json':(922,574),'sql':(870,556)}[quoi]))
    t=fichier(x.p.pid,f)
    try: d=x.calm(t0=t,limit=250,calm=2); pic=x.ps.memory_info().peak_wset>>20; save(x.last,f'y-{a}-{quoi}.png')
    except psutil.NoSuchProcess: d='plante'; pic=0
    x.close()
    note(f'fichiers: exporter {"100 000" if petit else "5 M"} lignes en {quoi.upper()}',a,d if d=='plante' else d and round(d),pic=pic,suivi=[l[0] for l in x.log][:12],taille=os.path.exists(f) and os.path.getsize(f)>>20)
def scripts(a):
    for n,(q,src,v) in lot.SCRIPTS.items():
        d,pic,ok,k=lot.script(a,q,src,v); note('écriture: '+{'inserts':'500 000 INSERT','index':'2 index sur 5 M lignes','update':'modifier et supprimer 4 M lignes','colonne':'retirer une colonne'}[n],a,d,pic=pic,ok=ok)
def chiffre(a):
    exe=BASE+'/db64/app/DB Browser for SQLCipher.exe' if a=='D' else None
    x=App(a,'-t','ventes',B+'chiffre.db',exe=exe); time.sleep(2.5)
    if a=='D':
        w=windows(x.p.pid); print(w); h=min(w,key=lambda z:z[2][2]*z[2][3])[0]; photo(h,'k-D.png')
        for c in 'secret': u.PostMessageW(h,0x102,ord(c),1); time.sleep(.03)
        time.sleep(.3); t=time.perf_counter(); u.PostMessageW(h,0x100,0x0D,1); u.PostMessageW(h,0x101,0x0D,0xC0000001); x.window(); d=x.calm(t0=t,limit=90,calm=2)
    else:
        x.window(); time.sleep(1); x.calm(limit=20); save(x.cam.now[1],'k-G.png'); clic(x,695,452); attend(x,.4); tape(x,'secret'); attend(x,.5); save(x.last,'k-G2.png'); t=x.key(0x0D); d=x.calm(t0=t,limit=90,calm=2)
    note('chiffrée: ouvrir (5 M lignes)',a,round(d)); save(x.last,f'k-{a}-ouvert.png')
    clic(x,245,210) if a=='D' else clic(x,275,189); time.sleep(.4); t=tape(x,'rivet 99'); d=x.calm(t0=t,limit=200,calm=2.5); note('chiffrée: filtrer un texte',a,d and round(d)); save(x.last,f'k-{a}-filtre.png'); x.close()
if __name__=='__main__':
    q=sys.argv[1]
    if q=='gros': [gros(a,sys.argv[3].split(',')) if len(sys.argv)>3 else gros(a) for a in (sys.argv[2] if len(sys.argv)>2 else 'DG')]
    if q=='sql': [sql(a,sys.argv[3].split(',') if len(sys.argv)>3 else REQ) for a in (sys.argv[2] if len(sys.argv)>2 else 'DG')]
    if q in('depart','importe','scripts','chiffre'): [globals()[q](a) for a in (sys.argv[2] if len(sys.argv)>2 else 'DG')]
    if q=='petit': [exporte(a,'json','essai.db') for a in 'DG']
    if q=='exporte': [exporte(a,k) for k in (sys.argv[3].split(',') if len(sys.argv)>3 else ('csv','json','sql')) for a in (sys.argv[2] if len(sys.argv)>2 else 'DG')]
    if q=='campagne':
        for p in range(int(sys.argv[2])):
            print('PASSE',p,flush=True)
            for nom in ('disque','depart','petit','importe','chiffre','gros','sql','scripts','csv','sqlx','json'):
                for a in ('GD' if p%2==0 else 'DG'):
                    try:
                        if nom=='petit': exporte(a,'json','essai.db')
                        elif nom in('csv','json','sqlx'):
                            exporte(a,nom.replace('x',''))
                        else: globals()[nom](a)
                    except BaseException as e: print('ECHEC',nom,a,repr(e)[:200],flush=True); [z.poll() is None and z.kill() for z in TOUS]; time.sleep(1)
