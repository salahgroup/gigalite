import os; BASE=os.environ.get('GIGALITE_BENCH','C:/gigalite-banc').replace('\\','/')
import psutil
for p in psutil.process_iter(['exe','cmdline']):
    e=(p.info['exe'] or '').replace('\\','/'); c=' '.join(p.info['cmdline'] or [])
    if BASE+'/conc/' in e or (BASE+'/t/release/gigalite' in e) or 'fichiers.py' in c and 'python' in e: 
        try: print('tué',e[-40:]); p.kill()
        except psutil.Error: pass
