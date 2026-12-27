import os; BASE=os.environ.get('GIGALITE_BENCH','C:/gigalite-banc').replace('\\','/')
import sqlite3,random,time,os
B=BASE+'/bench/'
random.seed(7); t=time.time()
if os.path.exists(B+'moyen.db'): os.remove(B+'moyen.db')
c=sqlite3.connect(B+'moyen.db'); c.execute('pragma synchronous=off'); c.execute('pragma journal_mode=off')
c.execute('create table clients(id integer primary key, nom text, ville text, age integer)')
c.execute('create table ventes(id integer primary key, client integer, produit text, qte integer, prix real, le text)')
V=['Lyon','Paris','Lille','Nantes','Nice','Brest','Metz']; P=['vis','écrou','boulon','clou','rondelle','rivet']
c.executemany('insert into clients values(?,?,?,?)',((i,'Client %06d'%random.randrange(10**6),V[i%7],18+i%70) for i in range(1,100001)))
R=random.random
c.executemany('insert into ventes values(?,?,?,?,?,?)',((i,int(R()*100000)+1,P[int(R()*6)]+' '+str(int(R()*900)),int(R()*50)+1,round(R()*500,2),'20%02d-%02d-%02d'%(15+int(R()*10),int(R()*12)+1,int(R()*28)+1)) for i in range(1,5000001)))
c.commit(); print('moyen',os.path.getsize(B+'moyen.db')>>20,time.time()-t)
with open(B+'import.csv','w',encoding='utf8',newline='') as f:
    f.write('id,client,produit,qte,prix,le\n')
    for r in c.execute('select * from ventes limit 2000000'): f.write('%d,%d,%s,%d,%s,%s\n'%r)
with open(B+'inserts.sql','w',encoding='utf8') as f:
    f.write('CREATE TABLE ins(id integer primary key, client integer, produit text, qte integer, prix real, le text);\n')
    for r in c.execute('select * from ventes limit 500000'): f.write("INSERT INTO ins VALUES(%d,%d,'%s',%d,%s,'%s');\n"%r)
c.close()
open(B+'index.sql','w').write('CREATE INDEX ix_client ON ventes(client);\nCREATE INDEX ix_produit ON ventes(produit, prix);\n')
open(B+'update.sql','w').write("UPDATE ventes SET prix = round(prix * 1.1, 2), produit = upper(produit) WHERE qte > 10;\nDELETE FROM ventes WHERE qte = 7;\n")
open(B+'colonne.sql','w').write("ALTER TABLE ventes DROP COLUMN le;\n")
for f in ('import.csv','inserts.sql'): print(f,os.path.getsize(B+f)>>20)
print(time.time()-t)
