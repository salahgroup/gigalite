from points import *
def grille(a): return {'G':(600,400),'D':(500,400),'L':(700,400),'H':(700,400),'V':(700,400),'T':(800,350),'K':(600,400)}[a]
def hasard():
    import random
    z=time.perf_counter()+random.random()*.03
    while time.perf_counter()<z: pass
def pret(a):
    chaud('moyen.db'); x=lance(a,'moyen.db',args=['-t','clients'] if a in 'DG' else []); table(x); p=grille(a)
    if a in 'TK': x.jclic(*p)
    elif a in 'DG': clic(x,*p)
    else: pc(x.h,*p)
    time.sleep(1); x.photo(f'v0-{a}.png'); return x,x.h if a in 'DGL' else cible(x.h,*p)[0]
def defile(a):
    x,h=pret(a); V=[]
    for i in range(int(os.environ.get('N','14'))):
        x.calm(t0=time.perf_counter(),limit=6,calm=.4); hasard(); t=x.jtouche('PageDown','PageDown',34) if a in 'TK' else tch(h,0x22); v=x.calm(t0=t,limit=20,calm=.7); n=len([l for l in x.log if l[1] is not None])
        if n: V.append(v)
        if i in(0,12): x.photo(f'v{1+(i>0)}-{a}.png')
    x.close(); W=sorted(V[2:] if len(V)>6 else V); m=sum(W)/max(1,len(W)); print([round(v) for v in W]); note('page',a,m if W else None,n=len(W),mediane=W and round(W[len(W)//2],1),pire=W and round(W[-1]))
def rafale(a):
    x,h=pret(a); x.calm(t0=time.perf_counter(),limit=6,calm=.4); hasard(); t=time.perf_counter()
    for i in range(30):
        if a in 'TK':
            for e in ('rawKeyDown','keyUp'): x.ws.envoie('Input.dispatchKeyEvent',type=e,key='PageDown',code='PageDown',windowsVirtualKeyCode=34)
        else: u.PostMessageW(h,0x100,0x22,1|(0x151<<16)); u.PostMessageW(h,0x101,0x22,0xC0000001|(0x151<<16))
    v=x.calm(t0=t,limit=60,calm=1.5); x.photo(f'v3-{a}.png'); x.close(); note('rafale',a,v)
if __name__=='__main__':
    for a in sys.argv[2]:
        for t in sys.argv[1].split(','):
            try: globals()[t](a)
            except BaseException as e:
                import traceback; print('ECHEC',t,a,traceback.format_exc()[-600:],flush=True)
    nettoie()
