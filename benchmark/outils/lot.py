from outil import *
import shutil, sqlite3, threading
def script(a,sql,src,verif,limit=300):
    f=B+'tmp.db'
    for e in ('','-journal','-wal','-shm'):
        if os.path.exists(f+e): os.remove(f+e)
    if src: shutil.copyfile(B+src,f)
    else: c=sqlite3.connect(f); c.execute('create table z(a)'); c.commit(); c.close()
    with open(f,'rb') as h:
        while h.read(1<<24): pass
    time.sleep(1)
    x=App(a,'-s',B+sql,f); x.window(); d=x.calm(limit=limit); ok=None
    if a=='D' and d is None: save(x.last,'bloque.png'); print(windows(x.p.pid))
    e=0
    if a=='D' and d: t=clic(x,462,64); e=x.calm(t0=t,limit=limit) or 0
    pic=x.ps.memory_info().peak_wset>>20; autres=[w[1:] for w in windows(x.p.pid) if w[0]!=x.h]
    x.close(); c=sqlite3.connect(f)
    try: ok=c.execute(verif).fetchone()[0]
    except Exception as e: ok=str(e)
    c.close(); return d and round(d+e),pic,ok,(round(e),autres)
SCRIPTS={'inserts':('inserts.sql',None,"select count(*)=500000 from ins"),
 'index':('index.sql','moyen.db',"select count(*)=2 from sqlite_schema where type='index'"),
 'update':('update.sql','moyen.db',"select not exists(select 1 from ventes where id<2000 and qte=7)"),
 'colonne':('colonne.sql','moyen.db',"select count(*)=5 from pragma_table_info('ventes')")}
if __name__=='__main__':
    for n,(q,s,v) in SCRIPTS.items():
        for x in 'DG': print(n,x,script(x,q,s,v),flush=True)
