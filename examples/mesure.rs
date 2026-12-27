use gigalite::db::engine::*;
use gigalite::db::schema::Schema;
use gigalite::db::view::{Query, TableView};
use gigalite::db::{human, thousands};
use std::sync::Arc;
use std::time::{Duration, Instant};

fn wait_row(v: &mut TableView, i: u64) -> Duration {
    let t = Instant::now();
    loop {
        v.tick();
        v.want(i, 40);
        if let Some(e) = &v.error {
            panic!("{e}");
        }
        if v.row(i.min(v.rows().saturating_sub(1))).is_some() && v.rows() > 0 {
            return t.elapsed();
        }
        if v.rows() == 0 && !v.loading() {
            return t.elapsed();
        }
        std::thread::sleep(Duration::from_micros(100));
    }
}
fn finish(v: &mut TableView) -> Duration {
    let t = Instant::now();
    while v.loading() {
        v.tick();
        std::thread::sleep(Duration::from_micros(500));
    }
    if let Some(e) = &v.error {
        panic!("{e}");
    }
    t.elapsed()
}

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let path = std::path::PathBuf::from(a.get(1).expect("chemin"));
    let n: i64 = a.get(2).and_then(|s| s.parse().ok()).unwrap_or(20_000_000);
    if !path.exists() {
        let t = Instant::now();
        let c = rusqlite::Connection::open(&path).unwrap();
        c.execute_batch("PRAGMA page_size=4096; PRAGMA journal_mode=OFF; PRAGMA synchronous=OFF; PRAGMA cache_size=-500000;
            CREATE TABLE mesures(id INTEGER PRIMARY KEY, capteur INTEGER, horodatage TEXT, valeur REAL, message TEXT);
            CREATE TABLE evenements(id INTEGER PRIMARY KEY, type TEXT, details TEXT);
            BEGIN;").unwrap();
        {
            let mut s = c.prepare("INSERT INTO mesures VALUES(?1,?2,datetime(1600000000+?1,'unixepoch'),?3,?4)").unwrap();
            let mut e = c.prepare("INSERT INTO evenements VALUES(?1,?2,?3)").unwrap();
            for i in 1..=n {
                let h = (i as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15);
                let msg = format!("message {:016x} du capteur, contenu de remplissage {:08x}", h, h >> 20);
                s.execute(rusqlite::params![i + i / 6, ((h >> 40) % 5000) as i64, (h % 1_000_000) as f64 / 1000.0, msg]).unwrap();
                if i % 10 == 0 {
                    e.execute(rusqlite::params![i / 10, ["info", "alerte", "erreur"][(h >> 50) as usize % 3], msg]).unwrap();
                }
            }
        }
        c.execute_batch("COMMIT; CREATE INDEX ix_type ON evenements(type);").unwrap();
        println!("création : {:.1?}", t.elapsed());
    }
    println!("fichier : {}", human(std::fs::metadata(&path).unwrap().len()));
    let t = Instant::now();
    let e = Engine::open(OpenSpec::file(&path)).unwrap();
    let s = e.main("", |c, _| Schema::load(c)).wait().unwrap();
    println!("ouverture + schéma : {:.1?}", t.elapsed());
    let open = |name: &str, q: Query| {
        let t = Arc::new(s.table("main", name).unwrap().clone());
        let ix = s.indexes_of("main", name).any(|i| !i.partial);
        TableView::new(e.clone(), t, ix, None, q, None)
    };
    let mut v = open("mesures", Query::default());
    println!("premières lignes affichées : {:.1?}", wait_row(&mut v, 0));
    let m = v.rows() / 2;
    println!("saut au milieu pendant le repérage : {:.1?}", wait_row(&mut v, m));
    let d = finish(&mut v);
    println!("repérage exact de {} lignes : {:.2?}", thousands(v.rows()), v.elapsed.unwrap_or(d));
    let total = v.rows();
    let mut worst = Duration::ZERO;
    let mut sum = Duration::ZERO;
    for k in 0..200u64 {
        let d = wait_row(&mut v, (k * 7_919_993 + 13) % total);
        worst = worst.max(d);
        sum += d;
    }
    println!("200 sauts au hasard : moyenne {:.2?}, pire {:.2?}", sum / 200, worst);
    println!("dernière ligne : {:.1?}", wait_row(&mut v, total - 1));
    let c = rusqlite::Connection::open(&path).unwrap();
    let t = Instant::now();
    c.query_row("SELECT * FROM mesures LIMIT 1 OFFSET ?1", [total as i64 - 10], |_| Ok(())).unwrap();
    println!("  à titre de comparaison, LIMIT/OFFSET : {:.2?}", t.elapsed());
    drop(v);
    let mut v = open("evenements", Query::default());
    finish(&mut v);
    println!("table indexée, sans trou, {} lignes : {:.1?}", thousands(v.rows()), v.elapsed.unwrap_or_default());
    let mut v = open("mesures", Query { filters: vec![String::new(), String::new(), String::new(), String::new(), "ff00ff".into()], ..Default::default() });
    let f = wait_row(&mut v, 0);
    finish(&mut v);
    println!("filtre « contient » sans index : 1re ligne {:.1?}, total {:.2?}, {} résultats", f, v.elapsed.unwrap_or_default(), thousands(v.rows()));
    let t = Instant::now();
    let k: i64 = c.query_row("SELECT count(*) FROM mesures WHERE message LIKE '%ff00ff%'", [], |r| r.get(0)).unwrap();
    println!("  à titre de comparaison, SQLite seul : {:.2?} ({k})", t.elapsed());
    let mut v = open("mesures", Query { sort: vec![(3, true)], ..Default::default() });
    finish(&mut v);
    println!("tri complet sans index : {:.2?}", v.elapsed.unwrap_or_default());
    let d = wait_row(&mut v, total / 2);
    println!("  saut au milieu du tri : {d:.1?}");
}
