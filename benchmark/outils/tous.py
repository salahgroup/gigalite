from multi import *
from outil import projet
import shutil
RES=os.environ.get('RES','tous.json')
R=json.load(open(B+RES)) if os.path.exists(B+RES) else {}
def note(e,a,v,**k):
    global R
    if v is not None: v=round(v,1)
    R=json.load(open(B+RES)) if os.path.exists(B+RES) else {}
    R.setdefault(e,{}).setdefault(a,[]).append(v); print(f'{e:34} {a} {v}',k or '',flush=True); json.dump(R,open(B+RES,'w'),indent=1,ensure_ascii=False)
def propre(a):
    if a in DOS:
        shutil.rmtree(PROF+DOS[a],ignore_errors=True); shutil.copytree(CONC+'prof0/'+DOS[a],PROF+DOS[a],dirs_exist_ok=True)
    if a=='L' and os.path.exists(CONC+'letos0'):
        d=os.environ['LOCALAPPDATA']+'/letos.org'; shutil.rmtree(d,ignore_errors=True); shutil.copytree(CONC+'letos0',d,dirs_exist_ok=True)
    if a=='H':
        shutil.copyfile(CONC+'heidi0.txt',CONC+'heidi/portable_settings.txt'); shutil.rmtree(CONC+'heidi/Backups',ignore_errors=True)
def lance(a,db=None,projet=None,args=(),**k):
    propre(a)
    if a in 'DG': c=[projet or (db and B+db)] if projet or db else []
    if a=='H': c=['--nettype=10','--library=sqlite3.dll','--host='+B+db] if db else []
    if a in 'LK': c=[B+db] if db else []
    if a=='V': c=['-data',PROF+'dbeaver/ws','-nosplash']+(['-con','driver=sqlite_jdbc|database='+B+db+'|name=base|connect=true|save=false|openConsole=true'] if db else [])
    if a=='T': c=[]; k['env']=dict(CONNECTIONS='base',LABEL_base='base',ENGINE_base='sqlite@dbgate-plugin-sqlite',FILE_base=B+db) if db else None
    x=Multi(a,*list(args),*c,mini=(600,400),**k); x.window(); r=x.calm(limit=60)
    if a in 'TK': x.cdp()
    if a=='T' and db: r+=geste(x,lambda:x.jclic(114,109))
    x.pret=r; x.xh={'textes.db':1065,'nombreuses.db':1065}.get(db,1008); return x
def geste(x,f,limit=60,calm=1.5):
    x.calm(t0=time.perf_counter(),limit=6,calm=.3); t=f(); x.depart=t; return x.calm(t0=t,limit=limit,calm=calm)
def dbl(h,px,py): pc(h,px,py); time.sleep(.09); return pc(h,px,py)
def table(x):
    a=x.app
    if a=='L': return geste(x,lambda:dbl(x.h,92,206))+geste(x,lambda:pc(x.h,365,108))
    if a=='H': return geste(x,lambda:pc(x.h,66,133,2))+geste(x,lambda:pc(x.h,90,155))+geste(x,lambda:pc(x.h,getattr(x,'xh',1008),89))
    if a=='V': return geste(x,lambda:pc(x.h,12,138))+geste(x,lambda:pc(x.h,28,156))+geste(x,lambda:pc(x.h,96,174,2))+geste(x,lambda:pc(x.h,463,124))
    if a=='T': return geste(x,lambda:x.jclic(97,440))
    if a=='K': return geste(x,lambda:x.jclic(97,151,2))
    return 0
SQLGROS={'filtre':"SELECT * FROM mesures WHERE message LIKE '%f93a1c80%';",'tri':"SELECT * FROM mesures ORDER BY valeur DESC, id LIMIT 100;",'stat':"SELECT capteur, count(*), avg(valeur), min(horodatage), max(horodatage) FROM mesures GROUP BY capteur ORDER BY 3 DESC LIMIT 100;"}
SQLMOY={'groupes':"SELECT produit, count(*) AS n, sum(qte*prix) AS total, avg(prix) FROM ventes GROUP BY produit ORDER BY total DESC LIMIT 100;",
'jointure':"SELECT c.ville, count(*) AS n, sum(v.qte*v.prix) AS ca FROM ventes v JOIN clients c ON c.id=v.client GROUP BY c.ville ORDER BY ca DESC LIMIT 100;",
'fenetre':"SELECT client, prix, rang FROM (SELECT client, prix, row_number() OVER (PARTITION BY client ORDER BY prix DESC) AS rang FROM ventes) WHERE rang=1 ORDER BY prix DESC, client LIMIT 100;",
'texte':"SELECT count(*), max(length(produit)) FROM ventes WHERE produit LIKE '%lou%5' OR upper(produit) LIKE 'VIS%9';"}
def editeur(x):
    a=x.app
    if a=='L': pc(x.h,245,72); time.sleep(1.5)
    if a=='H': pc(x.h,1008,89) if False else pc(x.h,[c for c in onglets_h(x)][0],89); time.sleep(1)
    if a=='T': x.jtouche('T','KeyT',84,2); time.sleep(2)
def onglets_h(x): return [780]
def lancer(x,q):
    a=x.app; n=getattr(x,'long',0)
    if a in 'LHV':
        p={'L':(600,250),'H':(500,130),'V':(600,200)}[a]; pc(x.h,*p); time.sleep(.2); h=x.h if a=='L' else cible(x.h,*p)[0]
        if n: tch0(h,0x23); time.sleep(.2)
        for _ in range(n): tch0(h,8)
        time.sleep(.5 if n else 0); car(h,q); time.sleep(1)
        go=lambda:{'L':lambda:pc(x.h,405,141),'V':lambda:pc(x.h,356,119),'H':lambda:tch(x.h,0x78)}[a]()
    if a in 'TK':
        x.jclic(700,250); time.sleep(.2); x.jtouche('a','KeyA',65,2); x.jtape(q); time.sleep(1); p=x.ou('Run All' if a=='K' else 'Execute',exact=False); go=lambda:x.jclic(p[0],p[1])
    x.long=len(q); return geste(x,go,limit=int(os.environ.get("LIM",90)),calm=2)
def tch0(h,vk):
    sc=u.MapVirtualKeyW(vk,0); u.PostMessageW(h,0x100,vk,1|(sc<<16)); u.PostMessageW(h,0x101,vk,0xC0000001|(sc<<16)); time.sleep(.004)
def chaud(f):
    with open(B+f,'rb') as h:
        while h.read(1<<24): pass
def requetes(a,db,Q,pre,tab):
    chaud(db)
    if a in 'DG':
        for n,q in Q.items():
            x=lance(a,projet=projet('q',db,tab,sql=q)); time.sleep(.5); v=geste(x,(lambda:pc(x.h,128,120)) if a=='D' else (lambda:clic(x,68,163)),limit=int(os.environ.get("LIM",90)),calm=2); note(pre+n,a,v); x.photo(f'q-{a}-{n}.png'); x.close()
        return
    x=lance(a,db); editeur(x)
    for n,q in Q.items(): v=lancer(x,q); note(pre+n,a,v); x.photo(f'q-{a}-{n}.png')
    x.close()
def depart(a):
    x=lance(a); note('depart: pret',a,x.pret); note('depart: memoire',a,x.mem()[0]); x.photo(f'd-{a}.png'); x.close()
    x=lance(a,'essai.db',args=['-t','t'] if a in 'DG' else []); v=x.pret+table(x); note('petite: donnees visibles',a,v); note('petite: memoire',a,x.mem()[0]); x.photo(f'e-{a}.png'); x.close()
def gros(a):
    chaud('gros.db'); x=lance(a,'gros.db',args=['-t','mesures'] if a in 'DG' else []); v=x.pret+table(x); note('gros: donnees visibles',a,v); note('gros: memoire',a,x.mem()[0]); x.photo(f'g-{a}.png'); x.close()
def sqlg(a): requetes(a,'gros.db',SQLGROS,'gros: ','mesures')
def sqlm(a): requetes(a,'moyen.db',SQLMOY,'sql: ','ventes')
def disque(a):
    if a=='G': note('disque',a,os.path.getsize(G)/2**20); return
    d={'D':'db4s','L':'letos/Letos','H':'heidi','V':'dbeaver','T':'dbgate','K':'beekeeper'}[a]; note('disque',a,sum(os.path.getsize(os.path.join(r,f)) for r,_,fs in os.walk(CONC+d) for f in fs)/2**20+(11.8 if a=='V' else 0))
if __name__=='__main__':
    for t in sys.argv[1].split(','):
        for a in sys.argv[2]:
            try: globals()[t](a)
            except BaseException as e:
                import traceback; print('ECHEC',t,a,traceback.format_exc()[-500:],flush=True)
                for p in psutil.process_iter(['exe']):
                    e=(p.info['exe'] or '').replace('\\','/')
                    if e.startswith(CONC):
                        try: p.kill()
                        except psutil.Error: pass
                time.sleep(1)
