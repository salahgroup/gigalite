from tous import *
import fichiers, banc, winreg
def nettoie():
    k=winreg.OpenKey(winreg.HKEY_CURRENT_USER,'Software'); n=[winreg.EnumKey(k,i) for i in range(winreg.QueryInfoKey(k)[0])]
    def sup(p):
        with winreg.OpenKey(winreg.HKEY_CURRENT_USER,p) as q: s=[winreg.EnumKey(q,i) for i in range(winreg.QueryInfoKey(q)[0])]
        for x in s: sup(p+'\\'+x)
        winreg.DeleteKey(winreg.HKEY_CURRENT_USER,p)
    for x in n:
        if x.startswith('HeidiSQL Portable ') and x[18:].isdigit(): sup('Software\\'+x)
def memoires(x):
    x.arbre(); a=b=0
    for q in x.procs:
        try: m=q.memory_full_info(); a+=m.uss; b+=m.private
        except psutil.Error: pass
    return a/2**20,b/2**20
def vide(a):
    x=lance(a); note('lancer',a,x.pret); note('lancer_cpu',a,x.cpu()*1000); time.sleep(3); m=memoires(x); note('mem_vide',a,m[0]); note('reserve_vide',a,m[1]); x.photo(f'p-vide-{a}.png'); x.close()
def ouvre(a,db,nom,tab,repos=False):
    chaud(db); x=lance(a,db,args=['-t',tab] if a in 'DG' else []); v=x.pret+table(x); note(nom,a,v); time.sleep(3); m=memoires(x); note('mem_'+nom,a,m[0]); note('reserve_'+nom,a,m[1]); x.photo(f'p-{nom}-{a}.png')
    x.close()
def cycles(x):
    k=C.WinDLL('kernel32'); k.OpenProcess.restype=C.c_void_p; x.arbre(); t=0
    for q in x.procs:
        h=C.c_void_p(k.OpenProcess(0x1000,0,q.pid)); v=C.c_uint64(); k.QueryProcessCycleTime(h,C.byref(v)); k.CloseHandle(h); t+=v.value
    return t
def repos(a):
    chaud('essai.db'); x=lance(a,'essai.db',args=['-t','t'] if a in 'DG' else []); table(x); time.sleep(10); c=cycles(x); t=time.perf_counter(); time.sleep(30); note('repos',a,round((cycles(x)-c)/(time.perf_counter()-t)/1e6,3)); x.close()
def petite(a): ouvre(a,'essai.db','petite','t',True)
def grosse(a): ouvre(a,'gros.db','grosse','mesures')
def nombreuses(a): ouvre(a,'nombreuses.db','nombreuses','table_0001')
def large(a): ouvre(a,'large.db','large','large')
def textes(a): ouvre(a,'textes.db','textes','documents')
Q1={'groupes':SQLMOY['groupes'],'jointure':SQLMOY['jointure'],'fenetre':SQLMOY['fenetre'],'like':SQLMOY['texte'],
'distinct':"SELECT count(DISTINCT client), count(DISTINCT produit) FROM ventes;",
'absents':"SELECT ville, count(*) FROM clients WHERE id NOT IN (SELECT client FROM ventes WHERE qte = 50) GROUP BY ville;",
'recursive':"WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i+1 FROM n WHERE i < 10000000) SELECT sum(i*i%7) FROM n;",
'million':"SELECT * FROM ventes LIMIT 1000000;"}
Q2={'filtre':SQLGROS['filtre'],'tri':SQLGROS['tri'],'stat':SQLGROS['stat'],'compte':"SELECT count(*) FROM mesures WHERE valeur > 5000;",'loin':"SELECT * FROM mesures LIMIT 100 OFFSET 30000000;"}
def une(a,db,Q,tab): requetes(a,db,Q,'',tab)
def sql1(a): une(a,'moyen.db',Q1,'ventes')
def sql2(a): une(a,'gros.db',Q2,'mesures')
QE={'maj':"UPDATE ventes SET prix = round(prix * 1.1, 2), produit = upper(produit) WHERE qte > 10;",'suppr':"DELETE FROM ventes WHERE qte % 5 = 0;",'index':"CREATE INDEX ix_produit ON ventes(produit, prix);",'resume':"CREATE TABLE resume AS SELECT client, count(*) AS n, sum(qte*prix) AS total FROM ventes GROUP BY client;",'vacuum':"VACUUM;"}
VERIF={'maj':"select count(*),round(sum(prix)),sum(produit=upper(produit)) from ventes",'suppr':"select count(*),sum(qte) from ventes",'index':"select count(*) from ventes indexed by ix_produit where produit>'' and prix>0",'resume':"select count(*),sum(n),round(sum(total)) from resume",'vacuum':"select count(*),(select freelist_count from pragma_freelist_count) from ventes"}
def ecrit(a,n):
    f=banc.frais('moyen.db'); q=QE[n]
    if n=='vacuum': c=sqlite3.connect(f); c.execute('pragma synchronous=off'); c.execute('delete from ventes where id%3=0'); c.commit(); c.close()
    chaud('tmp.db'); e=0; av=os.path.getsize(f)
    if a in 'DG':
        x=lance(a,projet=projet('q','tmp.db','ventes',sql=q)); time.sleep(.5); sv=fichiers.Suivi(f)
        d=time.perf_counter(); v=geste(x,(lambda:pc(x.h,128,120)) if a=='D' else (lambda:clic(x,68,163)),limit=240,calm=2); x.photo(f'w-{n}-{a}.png')
        r=[(round((z-d)*1000),k) for z,k in sv.log]; print('  avant enregistrement',v and round(v),r[-3:])
        t=clic(x,462,64) if a=='D' else clic(x,1105,83); e=sv.fini(t,30) or 0; print('  enregistrer',round(e),[(round((z-t)*1000),k) for z,k in sv.log][-3:])
    else:
        x=lance(a,'tmp.db'); editeur(x); sv=fichiers.Suivi(f); os.environ['LIM']='240'; v=lancer(x,q); t=x.depart; x.photo(f'w-{n}-{a}.png'); r=[(round((z-t)*1000),k) for z,k in sv.log if z>t]; print('  journal',r[-3:],'ecran',v and round(v)); fin=[z for z,k in r if k[1]<0]; v=min(v,fin[-1]) if fin and v else v
    sv.go=False; time.sleep(.5); x.photo(f'w-{n}-{a}.png'); x.close()
    c=sqlite3.connect(f)
    try: r=c.execute(VERIF[n]).fetchone()
    except Exception as z: r=str(z)
    c.close(); ref=reference(n); bon=isinstance(r,tuple) and all(abs(p-q)<=1e-9*max(1,abs(q)) for p,q in zip(r,ref)); dt=os.path.getsize(f)-av
    if n=='vacuum' and dt>-1e6: bon=False
    note(n,a,v+e if v and bon else None,juste=bon,verif=r,taille=dt)
def reference(n):
    p=B+'reference.json'; d=json.load(open(p)) if os.path.exists(p) else {}
    if n not in d:
        f=B+'ref.db'; shutil.copyfile(B+'moyen.db',f); c=sqlite3.connect(f,isolation_level=None); c.execute('pragma synchronous=off')
        if n=='vacuum': c.execute('delete from ventes where id%3=0')
        c.execute(QE[n]); d[n]=c.execute(VERIF[n]).fetchone(); c.close(); os.remove(f); json.dump(d,open(p,'w'))
    return d[n]
import sqlite3
for n in QE: globals()['w_'+n]=(lambda n:lambda a:ecrit(a,n))(n)
def disque2(a): disque(a)
if __name__=='__main__':
    for a in sys.argv[2]:
        for t in sys.argv[1].split(','):
            try: globals()[t](a)
            except BaseException as e:
                import traceback; print('ECHEC',t,a,traceback.format_exc()[-600:],flush=True)
                for p in psutil.process_iter(['exe']):
                    if (p.info['exe'] or '').replace('\\','/').startswith(CONC):
                        try: p.kill()
                        except psutil.Error: pass
                time.sleep(1)
    nettoie()
