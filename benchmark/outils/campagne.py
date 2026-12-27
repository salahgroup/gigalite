import subprocess,sys,json,os,time
RES=os.environ['RES']; LONG=60000; P=int(sys.argv[1]); D=int(sys.argv[2]) if len(sys.argv)>2 else 0
ORDRE=['GDLHVTK','KTVHLDG','LGHDKVT']
TESTS=[('tous.py','disque'),('tous.py','depart'),('tous.py','gros'),('tous.py','sqlm'),('tous.py','sqlg'),('fichiers.py','export'),('fichiers.py','importe'),('fichiers.py','script')]
CLE={'export':'fichiers: exporter 5 M lignes en CSV','importe':'fichiers: importer un CSV de 2 M lignes','script':'fichiers: script de 500 000 INSERT'}
def lit():
    try: return json.load(open(RES,encoding='cp1252'))
    except Exception: return {}
seuls=sys.argv[3].split(',') if len(sys.argv)>3 else None
for p in range(D,D+P):
    for f,t in TESTS:
        if seuls and t not in seuls: continue
        if t=='disque' and p: continue
        for a in [q for q in ORDRE[p%3] if q in os.environ.get('APPS','GDLHVTK')]:
            if f=='fichiers.py':
                if t in('importe','script') and a=='K': continue
                v=lit().get(CLE[t],{}).get(a,[])
                if v and (v[0] is None or v[0]>LONG): continue
            t0=time.time()
            try: o=subprocess.run([sys.executable,f,t,a],capture_output=True,text=True,errors='replace',timeout=460); s=o.stdout[-300:].strip().split('\n')[-1]
            except subprocess.TimeoutExpired: s='DELAI'
            subprocess.run([sys.executable,'tuer.py'],capture_output=True)
            print(p,t,a,round(time.time()-t0),'s |',s[:230],flush=True)
print('FINI',flush=True)
