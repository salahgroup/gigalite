use gigalite::db::engine::*;
use gigalite::db::schema::{Kind, Schema};
use gigalite::db::psort;
use gigalite::db::spool::I64List;
use gigalite::db::tools::{self, Outcome, Script};
use gigalite::db::view::{self, Query, TableView};
use gigalite::db::*;
use rusqlite::Connection;
use rusqlite::types::Value;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

fn dir() -> tempfile::TempDir {
    tempfile::tempdir().unwrap()
}
fn make(d: &tempfile::TempDir, name: &str, sql: &str) -> PathBuf {
    let p = d.path().join(name);
    Connection::open(&p).unwrap().execute_batch(sql).unwrap();
    p
}
fn open(p: &PathBuf) -> (Arc<Engine>, Arc<Schema>) {
    let e = Engine::open(OpenSpec::file(p)).unwrap();
    let s = schema(&e);
    (e, s)
}
fn schema(e: &Engine) -> Arc<Schema> {
    Arc::new(e.main("", |c, _| Schema::load(c)).wait().unwrap())
}
fn tview(e: &Arc<Engine>, s: &Schema, t: &str, q: Query) -> TableView {
    let t = Arc::new(s.table("main", t).unwrap().clone());
    let ix = s.indexes_of("main", &t.name).any(|i| !i.partial);
    TableView::new(e.clone(), t, ix, None, q, None)
}
fn settle(v: &mut TableView) {
    let t = std::time::Instant::now();
    while v.loading() {
        v.tick();
        assert!(t.elapsed().as_secs() < 60);
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    assert_eq!(v.error, None);
}
fn get(v: &mut TableView, i: u64) -> Arc<Row> {
    for _ in 0..20_000 {
        v.want(i, 1);
        v.tick();
        assert_eq!(v.error, None);
        if let Some(r) = v.row(i) {
            return r;
        }
        std::thread::sleep(std::time::Duration::from_micros(200));
    }
    panic!("ligne {i} jamais chargée")
}
const GAPS: &str = "CREATE TABLE t(id INTEGER PRIMARY KEY, a TEXT, n REAL);
 WITH RECURSIVE c(i) AS (VALUES(1) UNION ALL SELECT i+1 FROM c WHERE i<300000) INSERT INTO t SELECT i*3, 'v'||i, i/2.0 FROM c;";

#[test]
fn acces_direct_avec_trous() {
    let d = dir();
    let p = make(&d, "a.db", GAPS);
    let (e, s) = open(&p);
    let mut v = tview(&e, &s, "t", Query::default());
    settle(&mut v);
    assert!(v.exact());
    assert_eq!(v.rows(), 300_000);
    for i in [0, 1, 4095, 4096, 77_777, 149_999, 299_999] {
        assert_eq!(get(&mut v, i).cells[1], Cell::Text(format!("v{}", i + 1)), "ligne {i}");
    }
    assert_eq!(v.find_rowid(3 * 12_346).unwrap().wait().unwrap(), Some(12_345));
    assert_eq!(v.find_rowid(4).unwrap().wait().unwrap(), None);
    let t = v.table.clone();
    let r = e.write("", move |c, _| view::insert_row(c, &t, &[(0, Value::Integer(10)), (1, Value::Text("milieu".into()))])).wait().unwrap();
    assert!(e.dirty());
    assert!(v.note_insert(r));
    assert_eq!(v.rows(), 300_001);
    assert_eq!(get(&mut v, 3).cells[1], Cell::Text("milieu".into()));
    assert_eq!(get(&mut v, 200_000).cells[1], Cell::Text("v200000".into()));
    let t = v.table.clone();
    e.write("", move |c, x| view::delete_rows(c, x, &t, &[RowKey::Rowid(3), RowKey::Rowid(10)])).wait().unwrap();
    assert!(v.note_delete(&[(0, RowKey::Rowid(3)), (3, RowKey::Rowid(10))]));
    assert_eq!(get(&mut v, 0).cells[1], Cell::Text("v2".into()));
    assert_eq!(get(&mut v, 200_000).cells[1], Cell::Text("v200002".into()));
    e.rollback().wait().unwrap();
    assert!(!e.dirty());
}

#[test]
fn rowids_extremes_et_vides() {
    let d = dir();
    let p = make(
        &d,
        "x.db",
        "CREATE TABLE v(a); CREATE TABLE x(id INTEGER PRIMARY KEY, a); INSERT INTO x VALUES(-9223372036854775808,'min'),(0,'zero'),(9223372036854775807,'max');
         CREATE TABLE r(rowid TEXT, b); INSERT INTO r VALUES('piège',1); CREATE TABLE \"a\"\"b c\"(\"x\"\"y\"); INSERT INTO \"a\"\"b c\" VALUES(5);",
    );
    let (e, s) = open(&p);
    let mut v = tview(&e, &s, "v", Query::default());
    settle(&mut v);
    assert_eq!(v.rows(), 0);
    let mut v = tview(&e, &s, "x", Query::default());
    settle(&mut v);
    assert_eq!(v.rows(), 3);
    assert_eq!(get(&mut v, 2).cells[1], Cell::Text("max".into()));
    let mut v = tview(&e, &s, "r", Query::default());
    settle(&mut v);
    assert_eq!(get(&mut v, 0).key, RowKey::Rowid(1));
    let mut v = tview(&e, &s, "a\"b c", Query { filters: vec!["=5".into()], ..Default::default() });
    settle(&mut v);
    assert_eq!(v.rows(), 1);
}

#[test]
fn filtre_et_tri() {
    let d = dir();
    let p = make(&d, "a.db", GAPS);
    let (e, s) = open(&p);
    let q = Query { filters: vec!["".into(), "99".into()], ..Default::default() };
    let mut v = tview(&e, &s, "t", q.clone());
    settle(&mut v);
    let n: i64 = Connection::open(&p).unwrap().query_row("SELECT count(*) FROM t WHERE a LIKE '%99%'", [], |r| r.get(0)).unwrap();
    assert_eq!(v.rows(), n as u64);
    assert_eq!(get(&mut v, 0).cells[1], Cell::Text("v99".into()));
    let mut last = 0;
    for i in 0..500 {
        let RowKey::Rowid(r) = get(&mut v, i).key else { panic!() };
        assert!(r > last);
        last = r;
    }
    let mut v = tview(&e, &s, "t", Query { sort: vec![(2, true)], ..Default::default() });
    settle(&mut v);
    assert_eq!(get(&mut v, 0).cells[1], Cell::Text("v300000".into()));
    assert_eq!(get(&mut v, 299_999).cells[1], Cell::Text("v1".into()));
    assert_eq!(v.find_rowid(3).unwrap().wait().unwrap(), Some(299_999));
    e.write("", |c, _| Ok(c.execute("UPDATE t SET a='x99' WHERE id=3", [])?)).wait().unwrap();
    let mut v = tview(&e, &s, "t", q);
    settle(&mut v);
    assert_eq!(v.rows(), n as u64 + 1);
    e.rollback().wait().unwrap();
    let mut v = tview(&e, &s, "t", Query { where_sql: "id < 10 -- fin".into(), ..Default::default() });
    settle(&mut v);
    assert_eq!(v.rows(), 3);
}

#[test]
fn grosses_valeurs_jamais_chargees() {
    let d = dir();
    let p = make(&d, "b.db", "CREATE TABLE b(x); INSERT INTO b VALUES(zeroblob(20000000)),(printf('%.*c',5000,'é')),(X'00FF'),(CAST(X'FF41' AS TEXT)),(NULL);");
    let (e, s) = open(&p);
    let mut v = tview(&e, &s, "b", Query::default());
    settle(&mut v);
    match &get(&mut v, 0).cells[0] {
        Cell::Big { text: false, len: 20_000_000, preview } => assert_eq!(preview.len(), PREVIEW),
        c => panic!("{c:?}"),
    }
    assert!(matches!(&get(&mut v, 1).cells[0], Cell::Big { text: true, .. }));
    assert_eq!(get(&mut v, 2).cells[0], Cell::Blob(vec![0, 255]));
    assert!(matches!(&get(&mut v, 3).cells[0], Cell::Big { text: true, len: 2, .. }));
    assert_eq!(v.fetch_range(1, 1).wait().unwrap()[0].cells[0].edit_text().chars().next(), Some('é'));
}

#[test]
fn without_rowid_et_vues() {
    let d = dir();
    let p = make(&d, "w.db", "CREATE TABLE w(a TEXT, b INT, c, PRIMARY KEY(a,b)) WITHOUT ROWID; INSERT INTO w VALUES('x',1,10),('x',2,20),('y',1,30); CREATE VIEW vw AS SELECT a, c*2 AS d FROM w; CREATE VIEW cassee AS SELECT * FROM absente;");
    let (e, s) = open(&p);
    assert!(s.table("main", "cassee").is_some());
    let mut v = tview(&e, &s, "w", Query::default());
    settle(&mut v);
    let r = get(&mut v, 1);
    assert_eq!(r.key, RowKey::Pk(vec![Value::Text("x".into()), Value::Integer(2)]));
    let (t, k) = (v.table.clone(), r.key.clone());
    let (old, nk) = e.write("", move |c, _| view::update_cell(c, &t, &k, 1, &Value::Integer(9))).wait().unwrap();
    assert_eq!(old, Value::Integer(2));
    assert_eq!(nk, RowKey::Pk(vec![Value::Text("x".into()), Value::Integer(9)]));
    e.commit().wait().unwrap();
    let mut v = tview(&e, &s, "vw", Query { sort: vec![(1, true)], ..Default::default() });
    settle(&mut v);
    assert_eq!(get(&mut v, 0).cells[1], Cell::Int(60));
    assert!(!v.table.editable());
}

fn script(e: &Engine, sql: &str) -> (Script, Res<()>) {
    let out = Arc::new(Mutex::new(Script::default()));
    let (o, q) = (out.clone(), sql.to_string());
    let r = e.main("", move |c, x| tools::run_script(c, x, &q, &HashMap::new(), Some(1000), None, &o)).wait();
    (std::mem::take(&mut *out.lock().unwrap()), r)
}

#[test]
fn scripts_et_transaction() {
    let d = dir();
    let p = make(&d, "s.db", "CREATE TABLE t(a); INSERT INTO t VALUES(1);");
    let (e, _) = open(&p);
    let (s, r) = script(&e, "INSERT INTO t VALUES(2),(3); SELECT * FROM t; UPDATE t SET a=a+1 WHERE a>1; SELEC 1; DELETE FROM t");
    assert!(r.is_err());
    assert_eq!(s.results.len(), 3);
    assert!(matches!(s.results[0].outcome, Outcome::Changes(2)));
    assert!(matches!(&s.results[1].outcome, Outcome::Rows(x) if x.len() == 3));
    assert!(s.error.is_some());
    assert!(e.dirty());
    let count = || Connection::open(&p).unwrap().query_row("SELECT count(*) FROM t", [], |r| r.get::<_, i64>(0)).unwrap();
    assert_eq!(count(), 1, "rien n'est écrit avant l'enregistrement");
    assert!(script(&e, "VACUUM").1.is_err());
    e.commit().wait().unwrap();
    assert_eq!(count(), 3);
    assert!(script(&e, "VACUUM").1.is_ok());
    script(&e, "SELECT 1").1.unwrap();
    assert!(!e.dirty());
    let (s, r) = script(&e, "WITH RECURSIVE c(i) AS (VALUES(1) UNION ALL SELECT i+1 FROM c WHERE i<5000) INSERT INTO t SELECT i FROM c RETURNING a");
    r.unwrap();
    assert!(matches!(&s.results[0].outcome, Outcome::Rows(x) if x.len() == 5000));
    e.commit().wait().unwrap();
    assert_eq!(count(), 5003);
    let o = Arc::new(Mutex::new(Script::default()));
    let r = e.read("", move |c, x| tools::run_script(c, x, "WITH q AS (SELECT 1) DELETE FROM t", &HashMap::new(), None, Some(None), &o)).wait();
    assert_eq!(r.unwrap_err().0, tools::NEEDS_MAIN);
}

#[test]
fn echec_annule_seulement_le_travail() {
    let d = dir();
    let p = make(&d, "s.db", "CREATE TABLE t(a UNIQUE);");
    let (e, _) = open(&p);
    e.write("", |c, _| Ok(c.execute("INSERT INTO t VALUES(1)", [])?)).wait().unwrap();
    let r = e.write("", |c, _| {
        c.execute("INSERT INTO t VALUES(2)", [])?;
        Ok(c.execute("INSERT INTO t VALUES(1)", [])?)
    });
    assert!(r.wait().is_err());
    let n = e.main("", |c, _| Ok(c.query_row("SELECT count(*) FROM t", [], |r| r.get::<_, i64>(0))?)).wait().unwrap();
    assert_eq!(n, 1);
}

#[test]
fn annulation_immediate() {
    let d = dir();
    let p = make(&d, "c.db", "CREATE TABLE t(a);");
    let (e, _) = open(&p);
    let j = e.read("", |c, _| Ok(c.query_row("WITH RECURSIVE c(i) AS (VALUES(1) UNION ALL SELECT i+1 FROM c) SELECT count(*) FROM c", [], |r| r.get::<_, i64>(0))?));
    std::thread::sleep(std::time::Duration::from_millis(100));
    let t = std::time::Instant::now();
    j.cancel();
    assert!(j.wait().unwrap_err().is_cancelled());
    assert!(t.elapsed().as_millis() < 500);
}

#[test]
fn reconstruction_de_table() {
    let d = dir();
    let p = make(
        &d,
        "r.db",
        "CREATE TABLE p(id INTEGER PRIMARY KEY, n TEXT CHECK(length(n)<9)); CREATE TABLE f(p REFERENCES p(id) ON DELETE CASCADE);
         INSERT INTO p VALUES(1,'a'),(2,'b'); INSERT INTO f VALUES(1),(2);
         CREATE INDEX ip ON p(n); CREATE TRIGGER tp AFTER INSERT ON p BEGIN SELECT 1; END; CREATE VIEW vp AS SELECT n FROM p;",
    );
    let (e, s) = open(&p);
    let t = s.table("main", "p").unwrap().clone();
    let old = ddl::TableDef::parse(&t.sql).unwrap();
    let mut new = old.clone();
    new.columns[1].name = "nom".into();
    assert!(matches!(ddl::plan(&t, &old, &new), ddl::Plan::Alter(v) if v.len() == 1));
    let mut new = old.clone();
    new.columns[1].notnull = true;
    new.columns.push(ddl::ColDef { name: "z".into(), ty: "INT".into(), ..Default::default() });
    assert_eq!(ddl::plan(&t, &old, &new), ddl::Plan::Rebuild);
    let (s2, t2, n2) = (s.clone(), t.clone(), new.clone());
    let lost = e.main("", move |c, x| ddl::rebuild(c, x, &s2, &t2, &n2)).wait().unwrap();
    assert!(lost.is_empty(), "{lost:?}");
    assert!(e.dirty());
    e.commit().wait().unwrap();
    let s = schema(&e);
    let t = s.table("main", "p").unwrap();
    assert_eq!(t.columns.len(), 3);
    assert!(t.columns[1].notnull && t.sql.contains("CHECK"));
    assert!(s.indexes.iter().any(|i| i.name == "ip") && s.triggers.len() == 1);
    let (n, fk) = e.main("", |c, _| Ok((c.query_row("SELECT count(*) FROM f", [], |r| r.get::<_, i64>(0))?, c.query_row("PRAGMA foreign_keys", [], |r| r.get::<_, i64>(0))?))).wait().unwrap();
    assert_eq!((n, fk), (2, 1), "pas de suppression en cascade, clés étrangères rétablies");
}

#[test]
fn csv_aller_retour() {
    let d = dir();
    let src = d.path().join("in.csv");
    std::fs::write(&src, b"id;nom;prix;code\n1;\"Caf\xe9; noir\";2.5;007\n2;\"a \"\"b\"\"\";;010\n").unwrap();
    let o = io::sniff_csv(&src).unwrap();
    assert_eq!((o.delimiter, o.encoding.as_str(), o.table.as_str()), (';', "windows-1252", "in"));
    let (e, _) = open(&make(&d, "i.db", ""));
    let s2 = src.clone();
    assert_eq!(e.write("", move |c, x| io::import_csv(c, x, &s2, &o)).wait().unwrap(), 2);
    e.commit().wait().unwrap();
    let s = schema(&e);
    let t = s.table("main", "in").unwrap();
    assert_eq!(t.columns.iter().map(|c| c.decl.as_str()).collect::<Vec<_>>(), ["INTEGER", "TEXT", "REAL", "TEXT"]);
    for f in io::Format::ALL {
        let p = d.path().join(format!("out.{}", f.ext()));
        let (p2, o) = (p.clone(), io::ExportOpts { format: f, table: "in2".into(), ..Default::default() });
        let n = e.read("", move |c, x| io::export_query(c, x, "SELECT * FROM \"in\"", &p2, o, 2, None)).wait().unwrap().0;
        assert_eq!(n, 2, "{f:?}");
        assert!(std::fs::metadata(&p).unwrap().len() > 20);
    }
    let out = std::fs::read_to_string(d.path().join("out.csv")).unwrap();
    assert_eq!(out, "id,nom,prix,code\n1,Café; noir,2.5,007\n2,\"a \"\"b\"\"\",,010\n");
    for f in ["out.json", "out.jsonl"] {
        let p = d.path().join(f);
        assert_eq!(e.write("", move |c, x| io::import_json(c, x, &p, "j")).wait().unwrap(), 2);
    }
    let v = e.main("", |c, _| Ok(c.query_row("SELECT count(*), sum(prix), max(code) FROM j", [], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, f64>(1)?, r.get::<_, String>(2)?)))?)).wait().unwrap();
    assert_eq!(v, (4, 5.0, "010".into()));
}

#[test]
fn dump_fidele() {
    let d = dir();
    let p = make(
        &d,
        "d.db",
        "CREATE TABLE t(id INTEGER PRIMARY KEY AUTOINCREMENT, a, g AS (id*2)); INSERT INTO t(a) VALUES('l''é;té'),(X'00FF'),(1e300),(0.1),(NULL),(9223372036854775807),('a'||char(0)||'b'),(9e999);
         DELETE FROM t WHERE id=5; CREATE INDEX i ON t(a); CREATE TRIGGER tr AFTER UPDATE ON t BEGIN SELECT 1; SELECT 2; END; CREATE VIEW v AS SELECT a FROM t;
         CREATE VIRTUAL TABLE f USING fts5(x); INSERT INTO f VALUES('bonjour le monde');",
    );
    let (e, s) = open(&p);
    assert!(s.tables.iter().any(|t| t.kind == Kind::Shadow));
    let f = d.path().join("d.sql");
    let f2 = f.clone();
    e.read("", move |c, x| io::dump(c, x, &s, "main", &f2, &io::DumpOpts { schema: true, data: true, if_not_exists: true, tables: vec![] }, None)).wait().unwrap();
    let q = d.path().join("e.db");
    let mut spec = OpenSpec::file(&q);
    spec.create = true;
    let e2 = Engine::open(spec).unwrap();
    e2.write("", move |c, x| io::import_sql(c, x, &f)).wait().unwrap();
    e2.commit().wait().unwrap();
    let sum = "SELECT group_concat(quote(a)||typeof(a)||id||g,'|') || (SELECT seq FROM sqlite_sequence) || (SELECT count(*) FROM f WHERE f MATCH 'monde') || (SELECT count(*) FROM sqlite_schema) FROM t";
    let g = |p: &PathBuf| Connection::open(p).unwrap().query_row(sum, [], |r| r.get::<_, String>(0)).unwrap();
    assert_eq!(g(&p), g(&q));
}

#[test]
fn chiffrement() {
    let d = dir();
    let p = make(&d, "c.db", "CREATE TABLE t(a); INSERT INTO t VALUES('secret-en-clair');");
    let (e, _) = open(&p);
    let q = d.path().join("chiffre.db");
    let key = KeySpec { key: "mot d'passe".into(), ..Default::default() };
    let (q2, k2) = (q.clone(), key.clone());
    e.main("", move |c, _| tools::export_encrypted(c, &q2, Some(&k2))).wait().unwrap();
    assert_eq!(sniff(&q), Some(false));
    assert!(!std::fs::read(&q).unwrap().windows(15).any(|w| w == b"secret-en-clair"));
    let mut s = OpenSpec::file(&q);
    assert!(Engine::open(s.clone()).is_err());
    s.key = Some(KeySpec { key: "faux".into(), ..Default::default() });
    assert!(Engine::open(s.clone()).is_err());
    s.key = Some(key);
    let e2 = Engine::open(s).unwrap();
    let sc = schema(&e2);
    let mut v = tview(&e2, &sc, "t", Query::default());
    settle(&mut v);
    assert_eq!(get(&mut v, 0).cells[0], Cell::Text("secret-en-clair".into()));
    let r = d.path().join("clair.db");
    let r2 = r.clone();
    e2.main("", move |c, _| tools::export_encrypted(c, &r2, None)).wait().unwrap();
    assert_eq!(Connection::open(&r).unwrap().query_row("SELECT a FROM t", [], |r| r.get::<_, String>(0)).unwrap(), "secret-en-clair");
}

#[test]
fn vecteurs_crypto() {
    let c = Connection::open_in_memory().unwrap();
    c.execute_batch("PRAGMA key='x'").unwrap();
    assert_eq!(c.query_row("PRAGMA cipher_provider", [], |r| r.get::<_, String>(0)).unwrap(), "rustcrypto");
    use aes::cipher::{Block, BlockModeEncrypt, KeyIvInit};
    let h = |s: &str| (0..s.len() / 2).map(|i| u8::from_str_radix(&s[2 * i..2 * i + 2], 16).unwrap()).collect::<Vec<u8>>();
    let mut e = cbc::Encryptor::<aes::Aes256>::new_from_slices(&h("603deb1015ca71be2b73aef0857d77811f352c073b6108d72d9810a30914dff4"), &h("000102030405060708090a0b0c0d0e0f")).unwrap();
    let mut b = Block::<aes::Aes256>::try_from(h("6bc1bee22e409f96e93d7e117393172a").as_slice()).unwrap();
    e.encrypt_block(&mut b);
    assert_eq!(b.as_slice(), h("f58c4c04d6e5f1ba779eabfb5f7bfbd6"));
    let mut k = [0u8; 20];
    pbkdf2::pbkdf2_hmac::<sha1::Sha1>(b"password", b"salt", 4096, &mut k);
    assert_eq!(k.as_slice(), h("4b007901b765489abead49d926f721d065a429c1"));
}

#[test]
fn comparaison_et_script() {
    let d = dir();
    let a = make(&d, "a.db", "CREATE TABLE t(k TEXT PRIMARY KEY, v); INSERT INTO t VALUES('a',1),('B',2),('c',3),('é',4); CREATE TABLE s(x); INSERT INTO s VALUES(1),(2); CREATE TABLE vieux(a);");
    let b = make(&d, "b.db", "CREATE TABLE t(k TEXT PRIMARY KEY, v); INSERT INTO t VALUES('a',1),('B',22),('d',5),('é',4); CREATE TABLE s(x); INSERT INTO s VALUES(1),(3),(4); CREATE TABLE neuf(a); INSERT INTO neuf VALUES('n');");
    let (ca, cb) = (connect(&OpenSpec::file(&a), false).unwrap(), connect(&OpenSpec::file(&b), false).unwrap());
    let (out, mut sql) = (Mutex::new(vec![]), Vec::<u8>::new());
    tools::compare(&ca, &cb, &Ctx::detached(), true, Some(&mut sql), &out).unwrap();
    let v = out.into_inner().unwrap();
    let t = v.iter().find(|x| x.table == "t").unwrap();
    assert_eq!((t.added, t.removed, t.changed, t.same), (1, 1, 1, 2));
    drop(ca);
    Connection::open(&a).unwrap().execute_batch(std::str::from_utf8(&sql).unwrap()).unwrap();
    let out = Mutex::new(vec![]);
    tools::compare(&connect(&OpenSpec::file(&a), false).unwrap(), &cb, &Ctx::detached(), true, None, &out).unwrap();
    assert!(out.into_inner().unwrap().iter().all(|d| d.schema == "identique" && d.added + d.removed + d.changed == 0));
}

#[test]
fn outils() {
    let d = dir();
    let p = make(&d, "o.db", &format!("{GAPS} CREATE INDEX ia ON t(a); INSERT INTO t(a) VALUES('aiguille');"));
    let (e, s) = open(&p);
    let s2 = s.clone();
    let r = e.read("", move |c, _| tools::space(c, &s2, "main")).wait().unwrap();
    assert_eq!(r.items.iter().map(|i| i.pages).sum::<u64>() + r.free_pages, r.page_count);
    assert!(r.items.iter().any(|i| i.name == "ia" && i.table.as_deref() == Some("t")));
    let t = s.table("main", "t").unwrap().clone();
    let t2 = t.clone();
    let pr = e.read("", move |c, x| tools::profile(c, x, &t2, 2, "", None)).wait().unwrap();
    assert_eq!((pr.rows, pr.nulls, pr.distinct), (300_001, 1, 300_000));
    assert_eq!(pr.histogram.iter().map(|h| h.1).sum::<u64>(), 300_000);
    let hits = Arc::new(Mutex::new(vec![]));
    let (h, pool) = (hits.clone(), e.parallel());
    e.read("", move |c, x| tools::search_all(c, x, pool.as_deref(), vec![t], "AIGUILLE", 10, &h)).wait().unwrap();
    assert_eq!(hits.lock().unwrap().len(), 1);
    let pl = e.read("", |c, _| tools::explain(c, "SELECT * FROM t ORDER BY n")).wait().unwrap();
    assert!(pl.iter().all(|p| p.level == 2 && p.advice.is_some()));
    let bk = d.path().join("copie.db");
    let b2 = bk.clone();
    e.read("", move |c, x| tools::backup(c, x, &b2, None)).wait().unwrap();
    assert_eq!(e.read("", |c, _| tools::check(c, "integrity_check")).wait().unwrap(), ["ok"]);
    assert_eq!(std::fs::metadata(&bk).unwrap().len(), std::fs::metadata(&p).unwrap().len());
}

#[test]
fn liste_deversee_sur_disque() {
    let l = spool::I64List::default();
    let n = 20_000_000i64;
    let mut i = 0;
    while i < n {
        let v: Vec<i64> = (i..(i + 1_000_003).min(n)).collect();
        l.push_all(&v).unwrap();
        i += v.len() as i64;
    }
    for s in [0u64, 65_530, 16_777_210, 19_999_990] {
        assert_eq!(l.range(s, 10).unwrap(), (s as i64..s as i64 + 10).collect::<Vec<_>>());
    }
}

#[test]
fn modifier_a_travers_une_vue() {
    let d = dir();
    let p = make(
        &d,
        "v.db",
        "CREATE TABLE p(id INTEGER PRIMARY KEY, nom TEXT, ville TEXT);
         INSERT INTO p VALUES(1,'Ana','Lyon'),(2,'Bob','Paris'),(3,'Bob','Paris');
         CREATE VIEW v AS SELECT id, nom, ville FROM p;
         CREATE VIEW doublons AS SELECT nom, ville FROM p;
         CREATE VIEW figee AS SELECT nom FROM p;
         CREATE TRIGGER v_u INSTEAD OF UPDATE ON v BEGIN UPDATE p SET nom=new.nom, ville=upper(new.ville) WHERE id=old.id; END;
         CREATE TRIGGER v_d INSTEAD /* x */ OF DELETE ON v BEGIN DELETE FROM p WHERE id=old.id; END;
         CREATE TRIGGER v_i INSTEAD OF INSERT ON v BEGIN INSERT INTO p(nom,ville) VALUES(new.nom,new.ville); END;
         CREATE TRIGGER d_u INSTEAD OF UPDATE OF nom ON doublons BEGIN UPDATE p SET nom=new.nom WHERE nom=old.nom; END;",
    );
    let (e, s) = open(&p);
    let t = s.table("main", "v").unwrap().clone();
    assert!(t.can_insert() && t.can_update() && t.can_delete());
    let two = s.table("main", "doublons").unwrap().clone();
    assert!(!two.can_insert() && two.can_update() && !two.can_delete());
    assert!(!s.table("main", "figee").unwrap().can_update());
    let mut v = tview(&e, &s, "v", Query::default());
    settle(&mut v);
    let k = get(&mut v, 0).key.clone();
    let t2 = t.clone();
    e.write("", move |c, x| view::update_cells(c, x, &t2, &[(k.clone(), 1, Value::Text("Zoé".into())), (k, 2, Value::Text("nice".into()))])).wait().unwrap();
    let text = |q: &'static str| e.main("", move |c, _| Ok(c.query_row(q, [], |r| r.get::<_, String>(0))?)).wait().unwrap();
    assert_eq!(text("SELECT nom||ville FROM p WHERE id=1"), "ZoéNICE");
    let mut w = tview(&e, &s, "doublons", Query::default());
    settle(&mut w);
    let k = get(&mut w, 1).key.clone();
    let r = e.write("", move |c, _| view::update_cell(c, &two, &k, 0, &Value::Text("x".into()))).wait();
    assert!(r.unwrap_err().0.contains("identiques"));
    let k = get(&mut v, 1).key.clone();
    let (t2, t3) = (t.clone(), t.clone());
    e.write("", move |c, x| view::delete_rows(c, x, &t2, &[k])).wait().unwrap();
    e.write("", move |c, _| view::insert_values(c, &t3, &[(1, Value::Text("Eve".into()))])).wait().unwrap();
    assert_eq!(text("SELECT group_concat(id||nom) FROM p"), "1Zoé,3Bob,4Eve");
}

#[test]
fn formats_par_expression() {
    let d = dir();
    let p = make(&d, "f.db", "CREATE TABLE t(a INTEGER, \"b c\" TEXT); INSERT INTO t VALUES(12,'é'),(NULL,'zz');");
    let (e, s) = open(&p);
    let t = s.table("main", "t").unwrap().clone();
    let mut v = tview(&e, &s, "t", Query::default());
    settle(&mut v);
    let rows = vec![get(&mut v, 0), get(&mut v, 1)];
    let run = |x: &str| {
        let (t, r, x) = (t.clone(), rows.clone(), vec![x.to_string()]);
        e.read("", move |c, _| view::eval_formats(c, &t, &x, &r)).wait()
    };
    assert_eq!(run("printf('%.2f €', a) || \"b c\" -- fin").unwrap(), [[Some("12.00 €é".to_string())], [Some("0.00 €zz".to_string())]]);
    assert_eq!(run("(SELECT count(*) FROM t) + a").unwrap()[0], [Some("14".to_string())]);
    assert!(run("nope(a)").is_err() && run("a = ?5").is_err() && run("a); DELETE FROM t; --").is_err());
}

#[test]
fn requetes_simples_en_parallele() {
    let d = dir();
    let p = make(&d, "s.db", &format!("{GAPS} CREATE TABLE u(id INTEGER PRIMARY KEY, t REFERENCES t); INSERT INTO u SELECT id, id FROM t LIMIT 10; CREATE TABLE w(k TEXT PRIMARY KEY) WITHOUT ROWID; INSERT INTO t VALUES(-900000, NULL, 1e300); CREATE VIEW vue AS SELECT * FROM t;"));
    let (e, _) = open(&p);
    let run = |q: &str, par: bool, limit: Option<u64>| {
        let o = Arc::new(Mutex::new(Script::default()));
        let (o2, q, pool) = (o.clone(), q.to_string(), e.parallel().filter(|_| par));
        e.read("", move |c, x| tools::run_script(c, x, &q, &HashMap::new(), limit, Some(pool.as_deref()), &o2)).wait().unwrap();
        let Outcome::Rows(s) = o.lock().unwrap().results[0].outcome.clone() else { panic!() };
        assert!(s.complete.load(std::sync::atomic::Ordering::SeqCst));
        s
    };
    for (q, fast) in [
        ("SELECT * FROM t;", true),
        ("select id AS n, upper(a) || '; FROM x' AS \"b c\", n*2 from main.t as z where z.n > 1000 or id < 50 -- fin", true),
        ("SELECT a FROM t WHERE a LIKE '%99%' AND id NOT IN (3, 6)", true),
        ("SELECT count(*) FROM t", false),
        ("SELECT * FROM t LIMIT 5", false),
        ("SELECT * FROM t ORDER BY a DESC", false),
        ("SELECT * FROM t, u", false),
        ("SELECT max(id), a FROM t", false),
        ("SELECT * FROM t WHERE id IN (SELECT id FROM u)", false),
        ("SELECT * FROM w", false),
        ("SELECT * FROM vue WHERE id = 6", false),
        ("SELECT * FROM t WHERE id = 6", false),
    ] {
        let q2 = q.to_string();
        assert_eq!(e.read("", move |c, _| Ok(view::split_scan(c, &q2).is_some())).wait().unwrap(), fast, "{q}");
        if q == "SELECT * FROM t, u" {
            continue;
        }
        let (a, b) = (run(q, true, None), run(q, false, None));
        assert_eq!((a.len(), &a.columns), (b.len(), &b.columns), "{q}");
        for k in [0, 1, a.len() / 2, a.len().saturating_sub(1)] {
            let f = |s: &gigalite::db::spool::Spool| s.rows(k, 30).unwrap().into_iter().map(|r| r.cells).collect::<Vec<_>>();
            assert_eq!(f(&a), f(&b), "{q} ligne {k}");
        }
    }
    let s = run("SELECT * FROM t", true, Some(1234));
    assert_eq!((s.len(), s.truncated.load(std::sync::atomic::Ordering::SeqCst)), (1234, true));
}

#[test]
fn agregats_en_parallele() {
    let d = dir();
    let p = make(&d, "a.db", &format!("{GAPS} CREATE TABLE m(id INTEGER PRIMARY KEY, x, i INTEGER, c TEXT COLLATE NOCASE, v TEXT);
        INSERT INTO m SELECT id, CASE id % 7 WHEN 0 THEN id WHEN 1 THEN id/3.0 WHEN 2 THEN 'é'||id WHEN 3 THEN x'ff' || id WHEN 4 THEN NULL ELSE -id END, id % 1000 - 300, CASE id%2 WHEN 0 THEN 'a' ELSE 'Z' END || id, NULL FROM t;
        INSERT INTO m VALUES(2000000, 9007199254740993, 9223372036854775807, 'zz', NULL), (2000001, 9007199254740992.0, 0, 'ZZ', NULL);"));
    let (e, _) = open(&p);
    let run = |q: &str, par: bool| {
        let o = Arc::new(Mutex::new(Script::default()));
        let (o2, q, pool) = (o.clone(), q.to_string(), e.parallel().filter(|_| par));
        let r = e.read("", move |c, x| tools::run_script(c, x, &q, &HashMap::new(), Some(100), Some(pool.as_deref()), &o2)).wait().map_err(|e| e.0);
        r.map(|_| match &o.lock().unwrap().results[0].outcome {
            Outcome::Rows(s) => (s.columns.clone(), s.full_row(0).unwrap(), s.len()),
            _ => panic!(),
        })
    };
    for (q, fast) in [
        ("SELECT count(*), max(length(a)) FROM t WHERE a LIKE '%9%5' OR upper(a) LIKE 'V1%9'", true),
        ("select COUNT(a) AS n, min(a) \"le min\", max(n) x, sum(id), Sum(id % 7) from main.t as z where z.n > 1000 ; -- fin", true),
        ("SELECT min(x), max(x), count(x) FROM m WHERE id + 0 < 1000000", true),
        ("SELECT min(x), max(x) FROM m WHERE typeof(x) IN ('integer', 'real')", true),
        ("SELECT max(x), min(x), count(*) FROM m WHERE typeof(x) = 'blob'", true),
        ("SELECT sum(i), min(v), sum(v), count(v) FROM m WHERE id + 0 < 1000000", true),
        ("SELECT sum(i) FROM m WHERE id + 0 > 5", true),
        ("SELECT sum(n), count(*) FROM t WHERE id + 0 > 5", true),
        ("SELECT count(*) FROM t WHERE a = 'absent'", true),
        ("SELECT sum(id), max(a) FROM t WHERE a = 'absent'", true),
        ("SELECT max(max(id, 5)) FROM t WHERE n > 3", true),
        ("SELECT max(n) FROM t", true),
        ("SELECT min(a) FROM t WHERE n > 40", true),
        ("SELECT max(id) FROM t", false),
        ("SELECT min(id) FROM t WHERE n > 40", false),
        ("SELECT max(c), min(c) FROM m WHERE id + 0 > 5", false),
        ("SELECT max(a COLLATE NOCASE) FROM t WHERE n > 5", false),
        ("SELECT count(DISTINCT a) FROM t WHERE n > 5", false),
        ("SELECT count(*) FILTER (WHERE n > 9) FROM t", false),
        ("SELECT count(*) + 1 FROM t WHERE n > 5", false),
        ("SELECT max(n), a FROM t WHERE n > 5", false),
        ("SELECT avg(n) FROM t WHERE n > 5", false),
        ("SELECT count(*) FROM t WHERE n > 5 GROUP BY n % 3", false),
        ("SELECT count(*) FROM t", false),
        ("SELECT a FROM t WHERE n > 5", false),
        ("SELECT count(*) FROM t WHERE id > 5", false),
    ] {
        let q2 = q.to_string();
        assert_eq!(e.read("", move |c, _| Ok(view::split_agg(c, &q2).is_some())).wait().unwrap(), fast, "{q}");
        assert_eq!(run(q, true), run(q, false), "{q}");
    }
}

#[test]
fn exports_paralleles_identiques() {
    use io::{ExportOpts, Format};
    let d = dir();
    let p = make(&d, "e.db", &format!("{GAPS} INSERT INTO t VALUES(-900000, 'a\"b,c;'||char(10)||'é<|>', NULL), (-5, x'00ff', -0.5);"));
    let (e, s) = open(&p);
    for f in Format::ALL.into_iter().filter(|f| *f != Format::Xlsx) {
        for pretty in [true, false] {
            let o = ExportOpts { format: f, pretty, bom: pretty, crlf: pretty, table: "t".into(), ..Default::default() };
            for q in ["SELECT * FROM t", "SELECT a, a AS \"x y\", n, n FROM t WHERE id % 2 = 0", "SELECT a FROM t WHERE n > 1e9 AND id > 0"] {
                let out: Vec<_> = [true, false]
                    .map(|par| {
                        let (o, f, pool) = (o.clone(), d.path().join(format!("s{par}")), e.parallel().filter(|_| par));
                        let f2 = f.clone();
                        let n = e.read("", move |c, x| io::export_query(c, x, q, &f2, o, 0, pool.as_deref())).wait().unwrap().0;
                        (n, std::fs::read(f).unwrap())
                    })
                    .into();
                assert!(out[0] == out[1], "{f:?} {pretty} {q} : {} et {} lignes", out[0].0, out[1].0);
            }
        }
    }
    let dump = |par: bool| {
        let (s, f, pool) = (s.clone(), d.path().join("d.sql"), e.parallel().filter(|_| par));
        let f2 = f.clone();
        let n = e.read("", move |c, x| io::dump(c, x, &s, "main", &f2, &io::DumpOpts { schema: true, data: true, if_not_exists: false, tables: vec![] }, pool.as_deref())).wait().unwrap();
        (n, std::fs::read(f).unwrap())
    };
    assert!(dump(true) == dump(false));
}

fn ordre(e: &Arc<Engine>, s: &Schema, table: &str, q: Query) {
    let t = s.table("main", table).unwrap();
    let sql = format!("SELECT rowid FROM {table}{}", q.tail(t));
    let attendu: Vec<i64> = {
        let c = e.pool.get().unwrap();
        c.prepare(&sql).unwrap().query_map([], |r| r.get(0)).unwrap().collect::<Result<_, _>>().unwrap()
    };
    let liste = I64List::default();
    let ctx = Ctx::detached();
    let c = e.pool.get().unwrap();
    let direct = psort::sort(&c, &ctx, &e.pool, t, &q.sort, &q.where_clause(t), &sql, &liste).unwrap();
    assert!(direct, "le tri parallèle devait servir : {sql}");
    let obtenu = liste.range(0, liste.len() as usize).unwrap();
    assert_eq!(attendu.len(), obtenu.len(), "{sql}");
    if let Some(i) = attendu.iter().zip(&obtenu).position(|(a, b)| a != b) {
        panic!("{sql} : position {i}, attendu {} obtenu {}", attendu[i], obtenu[i]);
    }
}

#[test]
fn tri_parallele_identique_a_sqlite() {
    let d = dir();
    let p = make(
        &d,
        "tri.db",
        "CREATE TABLE t(id INTEGER PRIMARY KEY, melange, peu TEXT, long TEXT, nombre REAL, grand INTEGER, bizarre BLOB, casse TEXT COLLATE NOCASE);
         WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i+1 FROM n WHERE i<260000)
         INSERT INTO t SELECT (i-100000)*3 + (i%5=0), CASE i%7 WHEN 0 THEN NULL WHEN 1 THEN (i*7919)%5000 WHEN 2 THEN ((i*7919)%5000)/3.0 WHEN 3 THEN 'mot'||((i*31)%900) WHEN 4 THEN x'00ff'||CAST(i%50 AS BLOB) WHEN 5 THEN -((i*7919)%5000) ELSE '' END,
           CASE WHEN i%3=0 THEN 'rare'||(i%4) ELSE 'commun' END,
           'un prefixe commun assez long pour depasser '||((i*7919)%100003)||' et une fin '||(i%11),
           CASE i%9 WHEN 0 THEN 0.0 WHEN 1 THEN -0.0 WHEN 2 THEN 9e999 WHEN 3 THEN -9e999 ELSE ((i*7919)%99991-50000)/7.0 END,
           CASE i%6 WHEN 0 THEN 9223372036854775807-(i%40) WHEN 1 THEN -9223372036854775807+(i%40) WHEN 2 THEN 9007199254740992+(i%9) ELSE i%1000 END,
           CASE i%5 WHEN 0 THEN x'00' WHEN 1 THEN x'0001' WHEN 2 THEN x'0100' WHEN 3 THEN x'01' ELSE zeroblob(i%4) END,
           CASE i%2 WHEN 0 THEN 'Abc' ELSE 'aBD' END FROM n;
         INSERT INTO t(id,melange) VALUES(9000001,9.007199254740993e15),(9000002,9007199254740993),(9000003,9007199254740992),(9000004,'a'||char(0)||'b'),(9000005,'a'),(9000006,'a'||char(1)),(9000007,9.223372036854775807e18),(9000008,9223372036854775807);",
    );
    let (e, s) = open(&p);
    let tri = |v: &[(usize, bool)]| Query { sort: v.to_vec(), ..Default::default() };
    for c in 1..=6 {
        ordre(&e, &s, "t", tri(&[(c, false)]));
        ordre(&e, &s, "t", tri(&[(c, true)]));
    }
    ordre(&e, &s, "t", tri(&[(2, true), (1, false)]));
    ordre(&e, &s, "t", tri(&[(1, false), (4, true)]));
    ordre(&e, &s, "t", tri(&[(6, true), (3, false), (5, true)]));
    let mut q = tri(&[(3, true)]);
    q.filters = vec![String::new(), ">100".into(), "commun".into()];
    ordre(&e, &s, "t", q);
    let mut q = tri(&[(2, false)]);
    q.filters = vec![String::new(), String::new(), "=introuvable".into()];
    ordre(&e, &s, "t", q.clone());
    q.sort = vec![(5, true)];
    ordre(&e, &s, "t", q.clone());
    q.filters[2] = "=commun".into();
    q.sort = vec![(2, true)];
    ordre(&e, &s, "t", q);
    let t = s.table("main", "t").unwrap();
    let c = e.pool.get().unwrap();
    let q = tri(&[(7, false)]);
    let l = I64List::default();
    assert!(!psort::sort(&c, &Ctx::detached(), &e.pool, t, &q.sort, "", &format!("SELECT id FROM t{}", q.tail(t)), &l).unwrap());
    assert!(l.is_empty());
}

#[test]
fn tri_parallele_petites_variantes() {
    let d = dir();
    let p = make(
        &d,
        "v.db",
        "CREATE TABLE dup(a TEXT, b); CREATE TABLE enorme(a TEXT);
         WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i+1 FROM n WHERE i<150000) INSERT INTO dup SELECT 'toujours la meme valeur, tres longue, repetee partout', CASE WHEN i=77777 THEN 'x' ELSE NULL END FROM n;
         WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i+1 FROM n WHERE i<150000) INSERT INTO enorme SELECT CASE WHEN i=70001 THEN printf('%.*c',50000,'z') ELSE 'v'||(i%77) END FROM n;
         CREATE TABLE trous(id INTEGER PRIMARY KEY, a); INSERT INTO trous VALUES(-9000000000000000000,3),(5,1),(9000000000000000000,2);",
    );
    let (e, s) = open(&p);
    for (t, c) in [("dup", 0), ("dup", 1), ("trous", 1)] {
        for d in [false, true] {
            ordre(&e, &s, t, Query { sort: vec![(c, d)], ..Default::default() });
        }
    }
    let mut v = tview(&e, &s, "enorme", Query { sort: vec![(0, true)], ..Default::default() });
    settle(&mut v);
    assert_eq!(v.rows(), 150000);
    assert_eq!(get(&mut v, 0).key, RowKey::Rowid(70001));
}

#[test]
fn lecture_anticipee_voit_les_ecritures() {
    for mode in ["DELETE", "WAL"] {
        let d = dir();
        let p = make(&d, "l.db", &format!("PRAGMA journal_mode={mode}; CREATE TABLE t(id INTEGER PRIMARY KEY, a INTEGER, b TEXT); WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i+1 FROM n WHERE i<120000) INSERT INTO t SELECT i, 0, printf('%060d', i) FROM n;"));
        let (e, _) = open(&p);
        let ecrivain = rusqlite::Connection::open(&p).unwrap();
        ecrivain.busy_timeout(std::time::Duration::from_secs(5)).unwrap();
        for tour in 1..=15i64 {
            ecrivain.execute("UPDATE t SET a=?1", [tour]).unwrap();
            if tour % 4 == 0 && mode == "WAL" {
                let _ = ecrivain.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()));
            }
            let c = e.pool.get().unwrap();
            let r: (i64, i64, i64) = c.query_row("SELECT count(*), min(a), max(a) FROM t NOT INDEXED WHERE length(b)=60", [], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).unwrap();
            assert_eq!(r, (120000, tour, tour), "{mode}");
        }
        ecrivain.execute_batch("DELETE FROM t WHERE id>1000; VACUUM;").unwrap();
        let c = e.pool.get().unwrap();
        assert_eq!(c.query_row("SELECT count(*) FROM t WHERE length(b)=60", [], |r| r.get::<_, i64>(0)).unwrap(), 1000);
        assert_eq!(c.query_row("PRAGMA integrity_check", [], |r| r.get::<_, String>(0)).unwrap(), "ok");
    }
}

#[test]
fn tri_chiffre_et_mauvaise_cle() {
    let d = dir();
    let p = make(&d, "c.db", "CREATE TABLE t(id INTEGER PRIMARY KEY, a TEXT); WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i+1 FROM n WHERE i<150000) INSERT INTO t SELECT i, 'nom '||((i*7919)%99991) FROM n;");
    let (e, _) = open(&p);
    let q = d.path().join("chiffre.db");
    let key = KeySpec { key: "bonne".into(), ..Default::default() };
    let (q2, k2) = (q.clone(), key.clone());
    e.main("", move |c, _| tools::export_encrypted(c, &q2, Some(&k2))).wait().unwrap();
    let essai = |k: &str| Engine::open(OpenSpec { key: Some(KeySpec { key: k.into(), ..Default::default() }), ..OpenSpec::file(&q) });
    let bon = essai("bonne").unwrap();
    let s = schema(&bon);
    ordre(&bon, &s, "t", Query { sort: vec![(1, false)], ..Default::default() });
    assert!(essai("mauvaise").is_err());
    assert!(essai("bonne").is_ok());
}

#[test]
fn limite_en_parallele() {
    let d = dir();
    let p = make(&d, "l.db", GAPS);
    let (e, _) = open(&p);
    let run = |q: &str, par: bool, limit: Option<u64>| {
        let o = Arc::new(Mutex::new(Script::default()));
        let (o2, q, pool) = (o.clone(), q.to_string(), e.parallel().filter(|_| par));
        e.read("", move |c, x| tools::run_script(c, x, &q, &HashMap::new(), limit, Some(pool.as_deref()), &o2)).wait().unwrap();
        let Outcome::Rows(s) = o.lock().unwrap().results[0].outcome.clone() else { panic!() };
        s
    };
    for (q, fast) in [
        ("SELECT * FROM t LIMIT 100000", true),
        ("SELECT id, upper(a) FROM t WHERE id % 3 = 0 LIMIT 100001 ; -- fin", true),
        ("SELECT * FROM t WHERE a = 'absent' LIMIT 200000", true),
        ("SELECT * FROM t LIMIT 900000000", true),
        ("SELECT * FROM t LIMIT 99999", false),
        ("SELECT * FROM t LIMIT 100000 OFFSET 5", false),
        ("SELECT * FROM t LIMIT 100000, 5", false),
        ("SELECT * FROM t LIMIT 100000 + 5", false),
        ("SELECT * FROM t LIMIT -1", false),
        ("SELECT * FROM t LIMIT (SELECT 100000)", false),
        ("SELECT * FROM t ORDER BY a LIMIT 100000", false),
    ] {
        let q2 = q.to_string();
        let (all, rows) = e.read("", move |c, _| Ok((view::split_scan(c, &q2).is_some(), view::split_rows(c, &q2).is_some()))).wait().unwrap();
        assert_eq!((all, rows), (false, fast), "{q}");
        for limit in [None, Some(777), Some(100_000), Some(100_001)] {
            let (a, b) = (run(q, true, limit), run(q, false, limit));
            let cut = |s: &gigalite::db::spool::Spool| s.truncated.load(std::sync::atomic::Ordering::SeqCst);
            assert_eq!((a.len(), cut(&a)), (b.len(), cut(&b)), "{q} {limit:?}");
            for k in [0, 1, a.len() / 2, a.len().saturating_sub(1)] {
                let f = |s: &gigalite::db::spool::Spool| s.rows(k, 30).unwrap().into_iter().map(|r| r.cells).collect::<Vec<_>>();
                assert_eq!(f(&a), f(&b), "{q} ligne {k}");
            }
        }
    }
}

const MODES: [(&str, &str); 8] = [("DELETE", "FULL"), ("DELETE", "OFF"), ("TRUNCATE", "FULL"), ("TRUNCATE", "OFF"), ("PERSIST", "NORMAL"), ("PERSIST", "OFF"), ("WAL", "NORMAL"), ("WAL", "OFF")];

#[test]
fn ecritures_groupees() {
    let d = dir();
    let work = "INSERT INTO t SELECT id+5000000, a||a, n FROM t WHERE id%5=0; UPDATE t SET a=upper(a)||'x' WHERE n%3=0; DELETE FROM t WHERE id%7=0; CREATE INDEX i ON t(n, a); SAVEPOINT s; UPDATE t SET n=n+1; ROLLBACK TO s; RELEASE s; UPDATE t SET a=hex(randomblob(0))||a||printf('%0900d', id) WHERE id%50=1;";
    let sum = "SELECT count(*), sum(id), CAST(sum(n) AS INTEGER), sum(length(a)), (SELECT count(*) FROM t INDEXED BY i WHERE n>-1) FROM t";
    let read = |c: &Connection| c.query_row(sum, [], |r| Ok([r.get::<_, i64>(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?])).unwrap();
    let plain = make(&d, "ref.db", GAPS);
    let c = Connection::open(&plain).unwrap();
    c.execute_batch(&format!("BEGIN; {work} COMMIT;")).unwrap();
    let want = read(&c);
    for (mode, sync) in MODES {
        let p = make(&d, &format!("{mode}{sync}.db"), GAPS);
        let c = connect(&OpenSpec::file(&p), true).unwrap();
        c.query_row(&format!("PRAGMA journal_mode={mode}"), [], |_| Ok(())).unwrap();
        c.execute_batch(&format!("PRAGMA synchronous={sync}; PRAGMA cache_size=40; BEGIN; {work}")).unwrap();
        assert_eq!(read(&c), want, "{mode} {sync} avant");
        c.execute_batch("ROLLBACK").unwrap();
        c.execute_batch(&format!("BEGIN; {work} COMMIT;")).unwrap();
        let other = Connection::open(&p).unwrap();
        assert_eq!(read(&other), want, "{mode} {sync} vu d'ailleurs");
        assert_eq!(other.query_row("PRAGMA integrity_check", [], |r| r.get::<_, String>(0)).unwrap(), "ok", "{mode} {sync}");
        let c = if mode == "WAL" || mode == "DELETE" { c } else { drop(c); connect(&OpenSpec::file(&p), true).unwrap() };
        other.execute_batch("UPDATE t SET n=n+10 WHERE id<500").unwrap();
        drop(other);
        if mode != "WAL" {
            c.execute_batch("VACUUM").unwrap();
        }
        assert_eq!(read(&c)[2], read(&Connection::open(&p).unwrap())[2], "{mode} {sync} relu");
        drop(c);
        assert_eq!(Connection::open(&p).unwrap().query_row("PRAGMA integrity_check", [], |r| r.get::<_, String>(0)), Ok("ok".into()), "{mode} {sync} {:?}", std::fs::read_dir(d.path()).unwrap().map(|f| f.unwrap().file_name()).collect::<Vec<_>>());
    }
}

#[test]
fn enfant_ecrivain() {
    let Ok(x) = std::env::var("GIGALITE_ENFANT") else { return };
    let [p, mode, sync] = x.split('|').collect::<Vec<_>>()[..] else { panic!() };
    let c = connect(&OpenSpec::file(p), true).unwrap();
    c.query_row(&format!("PRAGMA journal_mode={mode}"), [], |_| Ok(())).unwrap();
    c.execute_batch(&format!("PRAGMA synchronous={sync}; PRAGMA cache_size=30;")).unwrap();
    let twin = format!("{p}2");
    if std::path::Path::new(&twin).exists() {
        c.execute_batch(&format!("ATTACH '{twin}' AS b;")).unwrap();
        c.query_row(&format!("PRAGMA b.journal_mode={mode}"), [], |_| Ok(())).unwrap();
        c.execute_batch(&format!("PRAGMA b.synchronous={sync}; PRAGMA b.cache_size=30;")).unwrap();
        loop {
            c.execute_batch("BEGIN; UPDATE main.t SET n=n+1, a=a||'y' WHERE id<9000; UPDATE b.t SET n=n+1, a=substr(a||'zz',1,9) WHERE id<9000; COMMIT;").unwrap();
        }
    }
    loop {
        c.execute_batch("BEGIN; UPDATE t SET n=n+1, a=a||'y'; UPDATE t SET a=substr(a,1,6) WHERE n%4=0; COMMIT; BEGIN; UPDATE t SET n=n-5; ROLLBACK;").unwrap();
    }
}

#[test]
fn arret_brutal_pendant_l_ecriture() {
    let d = dir();
    for (k, (mode, sync)) in MODES.into_iter().enumerate() {
        let p = make(&d, &format!("k{k}.db"), "CREATE TABLE t(id INTEGER PRIMARY KEY, a TEXT, n INTEGER); WITH RECURSIVE s(i) AS (SELECT 1 UNION ALL SELECT i+1 FROM s WHERE i<60000) INSERT INTO t SELECT i, 'v'||i, 0 FROM s; CREATE INDEX i ON t(n);");
        let mut seen = 0;
        let mut tour = 0u64;
        while tour < 6 || seen == 0 && tour < 30 {
            let mut child = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--exact", "enfant_ecrivain", "--nocapture"])
                .env("GIGALITE_ENFANT", format!("{}|{mode}|{sync}", p.display()))
                .stdout(std::process::Stdio::null())
                .spawn()
                .unwrap();
            std::thread::sleep(std::time::Duration::from_millis(350 + tour * 137 + k as u64 * 41));
            assert!(child.try_wait().unwrap().is_none(), "{mode} {sync}");
            child.kill().unwrap();
            child.wait().unwrap();
            let c = Connection::open(&p).unwrap();
            assert_eq!(c.query_row("PRAGMA integrity_check", [], |r| r.get::<_, String>(0)).unwrap(), "ok", "{mode} {sync} {tour}");
            let (n, lo, hi) = c.query_row("SELECT count(*), min(n), max(n) FROM t", [], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?, r.get::<_, i64>(2)?))).unwrap();
            assert_eq!((n, lo), (60000, hi), "{mode} {sync} {tour}");
            assert!(hi >= seen);
            seen = hi;
            tour += 1;
        }
        assert!(seen > 0, "{mode} {sync}");
    }
}

#[test]
fn arret_brutal_deux_bases() {
    let d = dir();
    for (k, (mode, sync)) in MODES.into_iter().filter(|m| m.0 != "WAL").enumerate() {
        let sql = "CREATE TABLE t(id INTEGER PRIMARY KEY, a TEXT, n INTEGER); WITH RECURSIVE s(i) AS (SELECT 1 UNION ALL SELECT i+1 FROM s WHERE i<20000) INSERT INTO t SELECT i, 'v'||i, 0 FROM s; CREATE INDEX i ON t(n);";
        let p = make(&d, &format!("d{k}.db"), sql);
        make(&d, &format!("d{k}.db2"), sql);
        let mut seen = 0;
        let mut tour = 0u64;
        while tour < 10 || seen == 0 && tour < 60 {
            let mut child = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--exact", "enfant_ecrivain", "--nocapture"])
                .env("GIGALITE_ENFANT", format!("{}|{mode}|{sync}", p.display()))
                .stdout(std::process::Stdio::null())
                .spawn()
                .unwrap();
            std::thread::sleep(std::time::Duration::from_millis(250 + tour * 61 + k as u64 * 17));
            assert!(child.try_wait().unwrap().is_none(), "{mode} {sync}");
            child.kill().unwrap();
            child.wait().unwrap();
            let c = Connection::open(&p).unwrap();
            c.execute_batch(&format!("ATTACH '{}2' AS b", p.display())).unwrap();
            for b in ["main", "b"] {
                assert_eq!(c.query_row(&format!("PRAGMA {b}.integrity_check"), [], |r| r.get::<_, String>(0)).unwrap(), "ok", "{b} {mode} {sync} {tour}");
            }
            let n = |b: &str| c.query_row(&format!("SELECT max(n), (SELECT count(*) FROM {b}.t WHERE n=(SELECT max(n) FROM {b}.t)) FROM {b}.t"), [], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?))).unwrap();
            let (x, y) = (n("main"), n("b"));
            assert!(sync == "OFF" || x == y, "{mode} {sync} {tour} {x:?} {y:?}");
            for v in [x, y] {
                assert!(v.0 >= seen && (v.0 == 0 || v.1 == 8999), "{mode} {sync} {tour} {x:?} {y:?}");
            }
            seen = x.0.min(y.0);
            tour += 1;
        }
        assert!(seen > 0, "{mode} {sync}");
    }
}
