use egui::accesskit::Role;
use egui_kittest::{Harness, kittest::NodeT, kittest::Queryable};
use gigalite::ui::dialogs::*;
use gigalite::ui::{App, Tab};
use rusqlite::Connection;
use std::time::{Duration, Instant};

struct Cpu(gigalite::raster::Raster);
impl egui_kittest::TestRenderer for Cpu {
    fn handle_delta(&mut self, d: &mut egui::TexturesDelta) {
        self.0.update(d);
        d.clear();
    }
    fn render(&mut self, ctx: &egui::Context, out: &egui::FullOutput) -> Result<image::RgbaImage, String> {
        let s = ctx.content_rect().size() * out.pixels_per_point;
        let (w, h) = (s.x.round() as usize, s.y.round() as usize);
        let mut b = vec![0u32; w * h];
        self.0.paint(&mut b, w, h, out.pixels_per_point, &ctx.tessellate(out.shapes.clone(), out.pixels_per_point), ctx.global_style().visuals.panel_fill, true);
        Ok(image::RgbaImage::from_fn(w as u32, h as u32, |x, y| {
            let p = b[y as usize * w + x as usize];
            image::Rgba([(p >> 16) as u8, (p >> 8) as u8, p as u8, 255])
        }))
    }
}

fn settle(h: &mut Harness<App>) {
    let t = Instant::now();
    let mut calm = 0;
    while calm < 8 {
        h.step();
        calm = if h.state().busy() { 0 } else { calm + 1 };
        assert!(t.elapsed() < Duration::from_secs(60));
        std::thread::sleep(Duration::from_millis(3));
    }
}
fn check(h: &mut Harness<App>, name: &str) {
    if let Some(d) = std::env::var_os("GIGALITE_CAPTURES") {
        h.render().unwrap().save(std::path::PathBuf::from(d).join(format!("en-{name}.png"))).unwrap();
    }
    let re = regex::Regex::new(r"[éèêàçôîù«»]|\b(le|la|les|des|une|pas|ligne|lignes|fermer|valeur|vue|taille|aucune?|colonne)\b").unwrap();
    let mut n = 0;
    for x in h.root().children_recursive() {
        let a = x.accesskit_node();
        for t in [a.label(), a.value(), a.placeholder().map(Into::into)].into_iter().flatten() {
            n += 1;
            assert!(!re.is_match(&t.to_lowercase()) || t == "Français", "{name} : « {t} »");
        }
    }
    assert!(n > 10, "{name} : {n} textes");
}

#[test]
fn aucun_texte_francais_en_anglais() {
    let d = tempfile::tempdir().unwrap();
    unsafe {
        std::env::set_var("GIGALITE_CONFIG", d.path());
        std::env::set_var("GIGALITE_LANG", "en");
        if cfg!(windows) && std::env::var_os("WGPU_BACKEND").is_none() {
            std::env::set_var("WGPU_BACKEND", "dx12");
        }
    }
    let p = d.path().join("shop.db");
    Connection::open(&p)
        .unwrap()
        .execute_batch(
            "CREATE TABLE items(id INTEGER PRIMARY KEY, name TEXT NOT NULL, price REAL DEFAULT 1);
             CREATE TABLE sales(id INTEGER PRIMARY KEY, item INTEGER REFERENCES items(id), at TEXT);
             CREATE INDEX ix ON sales(item);
             CREATE VIEW cheap AS SELECT * FROM items WHERE price < 5;
             CREATE TRIGGER tg AFTER DELETE ON items BEGIN DELETE FROM sales WHERE item=old.id; END;
             WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i+1 FROM n WHERE i<3000) INSERT INTO items SELECT i,'Item '||i,i/7.0 FROM n;
             ANALYZE;",
        )
        .unwrap();
    let mut h: Harness<App> = Harness::builder().with_size([1360.0, 860.0]).renderer(Cpu(Default::default())).build_ui_state(|ui, a: &mut App| a.update(ui), App::new(&egui::Context::default()));
    settle(&mut h);
    check(&mut h, "00-welcome");
    h.state_mut().open_file(&p, false);
    settle(&mut h);
    h.state_mut().db.as_mut().unwrap().sql.add("Q", "SELECT name, price FROM items ORDER BY price DESC;\nSELECT 1;");
    for (t, n) in [(Tab::Structure, "01-structure"), (Tab::Browse, "02-data"), (Tab::Sql, "03-sql"), (Tab::Pragmas, "04-pragmas"), (Tab::Tools, "05-analysis"), (Tab::Diagram, "06-diagram")] {
        h.state_mut().tab = t;
        settle(&mut h);
        if t == Tab::Sql {
            h.get_by_label("Run all").click();
            settle(&mut h);
        }
        check(&mut h, n);
    }
    h.state_mut().tab = Tab::Browse;
    settle(&mut h);
    for m in ["File", "Edit", "Display", "Tools", "Help"] {
        h.get_all_by_role_and_label(Role::Button, m).next().unwrap().click();
        settle(&mut h);
        check(&mut h, &format!("10-{m}"));
        h.key_press(egui::Key::Escape);
        settle(&mut h);
    }
    let s = h.state().db.as_ref().unwrap().schema.clone();
    let t = s.table("main", "items").unwrap().clone();
    let csv = d.path().join("in.csv");
    std::fs::write(&csv, "a;b\n1;2\n").unwrap();
    let mut list: Vec<Box<dyn Dialog>> = vec![
        Box::new(TableDialog::edit(&t).unwrap()),
        Box::new(IndexDialog::new(&s, Some(("main".into(), "items".into())), vec!["name".into()])),
        Box::new(CsvDialog::new(csv).unwrap()),
        Box::new(ExportDialog::tables(&s, vec![t.clone()])),
        Box::new(Help),
        Box::new(CryptDialog::new(true)),
        Box::new(SqlObject::view("SELECT 1")),
        Box::new(RulesDialog),
        Box::new(FormatDialog::new(1, "name", None)),
        Box::new(DumpDialog::new(&s)),
        Box::new(gigalite::ui::form::InsertDialog::new(std::sync::Arc::new(t))),
        Box::new(Unsaved { then: None }),
    ];
    for i in 0..4 {
        let mut p = Prefs::default();
        p.page = i;
        list.push(Box::new(p));
    }
    for (i, d) in list.into_iter().enumerate() {
        h.state_mut().sh.dialogs.push(d);
        settle(&mut h);
        check(&mut h, &format!("20-dialog-{i}"));
        h.key_press(egui::Key::Escape);
        settle(&mut h);
    }
    assert_eq!(h.state().last_error(), None);
    assert_eq!((gigalite::db::count(1, "row deleted"), gigalite::db::count(2500, "row deleted"), gigalite::db::human(2048)), ("1 row deleted".into(), "2,500 rows deleted".into(), "2.0 KB".into()));
}
