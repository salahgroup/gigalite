use gigalite::db::engine::*;
use gigalite::db::schema::Schema;
use gigalite::db::{io, tools};
use gigalite::ui::cell;
use rusqlite::Connection;
use std::collections::HashMap;
use std::path::PathBuf;

fn dir() -> tempfile::TempDir {
    tempfile::tempdir().unwrap()
}
fn piege(d: &tempfile::TempDir, sql: &str) -> PathBuf {
    let p = d.path().join("piege.db");
    Connection::open(&p).unwrap().execute_batch(sql).unwrap();
    p
}

#[test]
fn une_base_piegee_ne_peut_pas_appeler_de_fonction_dangereuse() {
    let d = dir();
    let p = piege(&d, "CREATE TABLE t(a); INSERT INTO t VALUES(1); CREATE VIEW v AS SELECT dangereuse(a) x FROM t; CREATE VIEW ok AS SELECT regexp('^1', a) x FROM t; CREATE TRIGGER g AFTER INSERT ON t BEGIN SELECT dangereuse(new.a); END; CREATE VIEW e AS SELECT sqlcipher_export('main') x; CREATE VIEW l AS SELECT load_extension('x') x;");
    for main in [true, false] {
        let c = connect(&OpenSpec::file(&p), main).unwrap();
        c.create_scalar_function("dangereuse", 1, rusqlite::functions::FunctionFlags::SQLITE_UTF8, |_| Ok(42)).unwrap();
        for v in ["v", "e", "l"] {
            assert!(c.query_row(&format!("SELECT x FROM {v}"), [], |_| Ok(())).is_err(), "{v} main={main}");
        }
        assert_eq!(c.query_row("SELECT x FROM ok", [], |r| r.get::<_, i64>(0)).unwrap(), 1);
        assert_eq!(c.query_row("SELECT dangereuse(1)", [], |r| r.get::<_, i64>(0)).unwrap(), 42);
        assert!(c.query_row("SELECT load_extension('x')", [], |_| Ok(())).unwrap_err().to_string().contains("not authorized"));
        if main {
            assert!(c.execute("INSERT INTO t VALUES(2)", []).is_err());
        }
    }
}

#[test]
fn un_script_importe_ne_peut_pas_ecrire_ailleurs() {
    let d = dir();
    let p = piege(&d, "CREATE TABLE t(a);");
    let mut c = connect(&OpenSpec::file(&p), true).unwrap();
    let cible = d.path().join("demarrage.hta");
    let q = cible.display().to_string().replace('\'', "''");
    for s in [format!("ATTACH '{q}' AS x; CREATE TABLE x.y(a);"), format!("/* */ aTTach database '{q}' AS x;"), format!("VACUUM INTO '{q}';"), format!("VACUUM main INTO '{q}';")] {
        let f = d.path().join("s.sql");
        std::fs::write(&f, &s).unwrap();
        let _ = io::import_sql(&mut c, &Ctx::detached(), &f);
        let _ = c.execute_batch("ROLLBACK");
        assert!(!cible.exists(), "{s}");
        assert!(c.query_row("SELECT count(*) FROM pragma_database_list WHERE name='x'", [], |r| r.get::<_, i64>(0)).unwrap() == 0, "{s}");
    }
}

#[test]
fn un_xml_profond_ne_fait_pas_exploser_la_memoire() {
    let n = 5_000;
    let x = "<a>".repeat(n) + &"</a>".repeat(n);
    let t = std::time::Instant::now();
    if let Ok(o) = cell::xml(&x) {
        assert!(o.len() < 20 * x.len(), "{} octets pour {}", o.len(), x.len());
    }
    assert!(t.elapsed().as_secs() < 5);
}

#[test]
fn les_cles_ne_vont_pas_dans_les_fichiers() {
    use gigalite::db::sql::hide_keys;
    for s in ["PRAGMA key='motsecret'", "pragma main.rekey = \"motsecret\";", "ATTACH 'a.db' AS b KEY 'motsecret'", "/*x*/ PRAGMA hexkey('motsecret')", "SELECT 1; attach database 'x' as y key \"x'motsecret'\"", "PRAGMA key=motsecret", "SELECT sqlcipher_export('x'); PRAGMA x.key = 'mot''motsecret'", "PRAGMA textkey 'motsecret'"] {
        assert!(!hide_keys(s).contains("motsecret"), "{} -> {}", s, hide_keys(s));
    }
    for s in ["SELECT key FROM t WHERE key='valeur'", "CREATE TABLE t(a INTEGER PRIMARY KEY, b DEFAULT 'x')", "SELECT 'PRAGMA key=1'", "PRAGMA foreign_keys=1"] {
        assert_eq!(hide_keys(s), s);
    }
}

#[test]
fn attacher_une_base_chiffree_garde_les_tris_en_memoire() {
    let d = dir();
    let p = piege(&d, "CREATE TABLE t(a);");
    let c = connect(&OpenSpec::file(&p), true).unwrap();
    let k = KeySpec { key: "x".into(), ..Default::default() };
    let q = d.path().join("c.db");
    tools::export_encrypted(&c, &q, Some(&k)).unwrap();
    let a = Attached { path: q.display().to_string(), name: "secret".into(), key: Some(k) };
    let temp = |c: &Connection| c.query_row("PRAGMA temp_store", [], |r| r.get::<_, i64>(0)).unwrap();
    attach(&c, &a).unwrap();
    assert_eq!(temp(&c), 2);
    let c = connect(&OpenSpec { attached: vec![a], ..OpenSpec::file(&p) }, false).unwrap();
    assert_eq!(temp(&c), 2);
}

#[test]
fn noms_et_schemas_hostiles() {
    let d = dir();
    let n = "a\"; DROP TABLE cible; --";
    let p = piege(&d, &format!("CREATE TABLE cible(x); CREATE TABLE \"{0}\"(\"{0}\" TEXT, \"]\" , \"é'\" ); INSERT INTO \"{0}\" VALUES('v',2,3); CREATE INDEX \"i{0}\" ON \"{0}\"(\"{0}\");", n.replace('"', "\"\"")));
    let c = connect(&OpenSpec::file(&p), true).unwrap();
    let s = Schema::load(&c).unwrap();
    let out = d.path().join("o.sql");
    io::dump(&c, &Ctx::detached(), &s, "main", &out, &io::DumpOpts { schema: true, data: true, if_not_exists: false, tables: s.tables.iter().map(|t| t.name.clone()).collect() }, None).unwrap();
    let r = Connection::open_in_memory().unwrap();
    r.execute_batch(&std::fs::read_to_string(&out).unwrap()).unwrap();
    assert_eq!(r.query_row("SELECT count(*) FROM sqlite_schema WHERE type='table'", [], |r| r.get::<_, i64>(0)).unwrap(), 2);
    let script = std::sync::Mutex::new(tools::Script::default());
    let _ = tools::run_script(&c, &Ctx::detached(), "SELECT 1", &HashMap::new(), None, None, &script);
}

#[test]
fn fichiers_abimes_sans_plantage() {
    let d = dir();
    let p = piege(&d, "PRAGMA page_size=1024; CREATE TABLE t(a INTEGER PRIMARY KEY, b TEXT, c REAL); CREATE INDEX i ON t(b); CREATE VIEW v AS SELECT * FROM t; WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i+1 FROM n WHERE i<3000) INSERT INTO t SELECT i, 'texte '||i, i/3.0 FROM n;");
    let sain = std::fs::read(&p).unwrap();
    let mut g = 0x1234_5678_9abc_def0u64;
    let mut hasard = || {
        g ^= g << 13;
        g ^= g >> 7;
        g ^= g << 17;
        g as usize
    };
    let q = d.path().join("abime.db");
    let mut lus = 0;
    for tour in 0..400 {
        let mut b = sain.clone();
        let zone = if tour % 2 == 0 { 4096 } else { b.len() };
        for _ in 0..1 + hasard() % 12 {
            let i = 16 + hasard() % (zone - 16);
            b[i] = hasard() as u8;
        }
        std::fs::write(&q, &b).unwrap();
        for main in [true, false] {
            let Ok(c) = connect(&OpenSpec::file(&q), main) else { continue };
            let Ok(s) = Schema::load(&c) else { continue };
            for t in &s.tables {
                let Ok(mut st) = c.prepare(&format!("SELECT * FROM {}", t.full_name())) else { continue };
                let n = st.column_count();
                let mut rows = st.query([]).unwrap();
                while let Ok(Some(r)) = rows.next() {
                    (0..n).for_each(|i| drop(r.get_ref(i)));
                    lus += 1;
                }
            }
        }
    }
    assert!(lus > 100_000);
}

#[test]
fn le_sql_cache_derriere_une_definition_est_refuse() {
    for n in ["t", "i", "g", "v"] {
        for suite in ["; DROP TABLE t", "; INSERT INTO t VALUES(1,2)", ";/**/ATTACH ''x.db'' AS x", ";;SELECT 1", "; VACUUM INTO ''x''"] {
            let d = dir();
            let p = piege(&d, "CREATE TABLE t(a, b); CREATE INDEX i ON t(a); CREATE TRIGGER g AFTER INSERT ON t BEGIN SELECT 1; END; CREATE VIEW v AS SELECT 1;");
            Connection::open(&p).unwrap().execute_batch(&format!("PRAGMA writable_schema=1; UPDATE sqlite_schema SET sql = sql || '{suite}' WHERE name='{n}';")).unwrap();
            let lu = connect(&OpenSpec::file(&p), true).and_then(|c| Schema::load(&c));
            assert!(lu.is_err(), "{n} {suite}");
        }
    }
}

#[test]
fn un_script_importe_ne_peut_pas_changer_la_cle() {
    let d = dir();
    let p = piege(&d, "CREATE TABLE t(a);");
    let c = connect(&OpenSpec::file(&p), true).unwrap();
    let k = KeySpec { key: "bonne".into(), ..Default::default() };
    let q = d.path().join("c.db");
    tools::export_encrypted(&c, &q, Some(&k)).unwrap();
    let spec = OpenSpec { key: Some(k), ..OpenSpec::file(&q) };
    let mut c = connect(&spec, true).unwrap();
    let f = d.path().join("s.sql");
    for s in ["PRAGMA rekey='pirate';", "PRAGMA main.rekey='pirate';", "PRAGMA hexrekey='aabb';", "ATTACH 'a'||'b' AS z;"] {
        std::fs::write(&f, s).unwrap();
        assert!(io::import_sql(&mut c, &Ctx::detached(), &f).unwrap_err().0.contains("refus"), "{s}");
    }
    std::fs::write(&f, "CREATE TABLE u(a); INSERT INTO u VALUES(1); PRAGMA user_version=3;").unwrap();
    assert_eq!(io::import_sql(&mut c, &Ctx::detached(), &f).unwrap(), 3);
    drop(c);
    connect(&spec, true).unwrap();
}

#[test]
fn projets_pieges() {
    use gigalite::ui::project::{Project, remote};
    for p in [r"\\pirate\x\a.db", "//pirate/x/a.db", r"\/pirate\x", r"\\?\UNC\pirate\x\a.db", r"\\.\pipe\x", r"\??\UNC\pirate\x", r"\\?\GLOBALROOT\x"] {
        assert!(remote(p, r"C:\p\a.glproj") && remote(p, r"\\bureau\p\a.glproj"), "{p}");
    }
    assert!(!remote(r"C:\x\a.db", r"C:\p\a.glproj") && !remote(r"\\Bureau\x\a.db", r"\\bureau\p\a.glproj") && !remote(r"\\?\C:\x.db", "a") && !remote("a.db", "b"));
    let x = r#"<sqlb_project><db path="a.db"/><tab_browse><browse_table_settings><table schema="main" name="t"><filter_values><column index="99999999999" value="1"/></filter_values><column_widths><column index="1" value="NaN"/></column_widths></table></browse_table_settings></tab_browse></sqlb_project>"#;
    let p = Project::parse(x).unwrap();
    assert!(p.tables[0].requete.filters.is_empty() && p.tables[0].largeurs.is_empty());
    assert!(Project::parse(&("<sqlb_project>".to_string() + &"<a>".repeat(100_000))).is_err());
    assert!(Project::parse(&("{\"base\":".to_string() + &"[".repeat(100_000))).is_err());
}

#[test]
fn exports_sans_contenu_actif() {
    use io::{ExportOpts, Format};
    let d = dir();
    let p = piege(&d, "CREATE TABLE t(a); INSERT INTO t VALUES('=cmd|''/c calc''!A1'),('<script>x</script>'),('@SUM(1)'),(-5),('ok');");
    let c = connect(&OpenSpec::file(&p), true).unwrap();
    let f = d.path().join("o");
    let sort = |o: ExportOpts| {
        io::export_query(&c, &Ctx::detached(), "SELECT a FROM t", &f, o, 0, None).unwrap();
        std::fs::read_to_string(&f).unwrap()
    };
    for x in [Format::Html, Format::Markdown] {
        assert!(!sort(ExportOpts { format: x, ..Default::default() }).contains("<script"));
    }
    assert!(sort(ExportOpts::default()).contains("\n=cmd"));
    let t = sort(ExportOpts { tame: true, ..Default::default() });
    assert!(t.contains("\n'=cmd") && t.contains("\n'@SUM") && t.contains("\n-5\n") && t.contains("\nok"), "{t}");
}

#[test]
fn cellules_piegees() {
    let bombe = format!("<!DOCTYPE a [<!ENTITY a \"aaaaaaaaaa\">{}]><a>&i;</a>", (1..9).map(|i| format!("<!ENTITY {} \"{}\">", (b'a' + i) as char, format!("&{};", (b'a' + i - 1) as char).repeat(10))).collect::<String>());
    let t = std::time::Instant::now();
    let _ = cell::xml(&bombe);
    let large = "<a>".repeat(190) + &"<b/>".repeat(200_000) + &"</a>".repeat(190);
    assert!(cell::xml(&large).unwrap().len() <= large.len() * 8 + (64 << 10));
    assert!(cell::xml("<a><b>1</b></a>").unwrap().contains("\n  <b>"));
    assert!(t.elapsed().as_secs() < 5);
}
