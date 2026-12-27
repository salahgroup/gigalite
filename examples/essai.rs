use gigalite::db::engine::*;
fn main() {
    let a: Vec<String> = std::env::args().collect();
    for cfg in &a[3..] {
        let f = format!("{}.tmp", a[1]);
        std::fs::copy(&a[1], &f).unwrap();
        let c = connect(&OpenSpec::file(&f), true).unwrap();
        for p in cfg.split(';').filter(|p| !p.is_empty()) {
            c.execute_batch(&format!("PRAGMA {p}")).unwrap();
        }
        let s = std::fs::read_to_string(&a[2]).unwrap();
        let t = std::time::Instant::now();
        c.execute_batch(&s).unwrap();
        println!("{:>6} ms  {cfg}", t.elapsed().as_millis());
        drop(c);
        std::fs::remove_file(&f).unwrap();
    }
}
