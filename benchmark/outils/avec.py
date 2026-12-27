import subprocess,sys,time
p=subprocess.Popen([sys.executable,'temoin.py'],creationflags=0x08000000); time.sleep(2)
try: subprocess.run(sys.argv[1:])
finally: p.kill()
