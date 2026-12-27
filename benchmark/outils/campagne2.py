import subprocess,sys,json,os,time,ctypes,psutil
RES=os.environ['RES']; J=os.environ.get('JOURNAL','campagne2.txt')
ctypes.windll.kernel32.SetThreadExecutionState(0x80000003)
O=['GDLHVTK','KTVHLDG','LGHDKVT','VKGTLDH','THDKGLV']
E=[('points.py','vide',5),('points.py','petite',5),('points.py','grosse',5),('points.py','nombreuses',5),('points.py','large',5),('points.py','textes',5),('defile.py','defile',10),('defile.py','rafale',10),
('points.py','repos',5),('points.py','sql1',5),('points.py','sql2',5),('points.py','w_maj',5),('points.py','w_suppr',5),('points.py','w_index',5),('points.py','w_resume',5),('points.py','w_vacuum',5),
('fichiers.py','export',3),('fichiers.py','exportj',3),('fichiers.py','importe',3),('fichiers.py','script',3),('points.py','disque2',1)]
seuls=sys.argv[1].split(',') if len(sys.argv)>1 else None; apps=os.environ.get('APPS','GDLHVTK'); lent=set()
class Entree(ctypes.Structure): _fields_=[('s',ctypes.c_uint),('t',ctypes.c_uint)]
def entree():
    l=Entree(8,0); ctypes.windll.user32.GetLastInputInfo(ctypes.byref(l)); return l.t
def calme(s=20):
    dit_=False
    while ((ctypes.windll.kernel32.GetTickCount()-entree())&0xFFFFFFFF)<s*1000:
        if not dit_: dit('machine utilisee, attente'); dit_=True
        time.sleep(2)
def lire(): return open(RES,'rb').read() if os.path.exists(RES) else None
def dit(*a):
    with open(J,'a',encoding='utf8') as f: print(time.strftime('%H:%M:%S'),*a,file=f,flush=True)
for f,t,n in E:
    if seuls and t not in seuls: continue
    for p in range(int(os.environ.get('P',n))):
        for a in [q for q in O[p%5] if q in apps]:
            if (t,a) in lent or (t=='importe' and a=='K'): continue
            while not psutil.sensors_battery().power_plugged: dit('sur batterie, attente'); time.sleep(60)
            for essai in range(6):
                calme(); avant=lire(); e0=entree()
                c=[sys.executable,f]+([t,a]); t0=time.time()
                try: o=subprocess.run(c,capture_output=True,text=True,encoding='utf8',errors='replace',timeout=560); s=' | '.join(l[:150] for l in o.stdout.split('\n') if l[:7].strip() and l[0] not in ' [(b')+o.stderr[-300:]
                except subprocess.TimeoutExpired: s='DELAI'
                subprocess.run([sys.executable,'tuer.py'],capture_output=True); d=time.time()-t0; dit(t,p,a,round(d),'s',s)
                if entree()==e0: break
                dit('ESSAI JETE, souris ou clavier utilises',t,p,a)
                if avant is None: os.path.exists(RES) and os.remove(RES)
                else: open(RES,'wb').write(avant)
            if f=='fichiers.py' and d>85: lent.add((t,a))
            time.sleep(1.5)
    dit('=== fini',t)
dit('FIN')
