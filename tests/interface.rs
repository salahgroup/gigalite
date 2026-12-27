use egui::{Key, Modifiers, accesskit::Role};
use egui_kittest::{Harness, kittest::Queryable};
use gigalite::ui::{App, Tab};
use rusqlite::Connection;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

type H<'a> = Harness<'a, App>;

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

fn sample(dir: &Path) -> PathBuf {
    let p = dir.join("boutique.db");
    let c = Connection::open(&p).unwrap();
    c.execute_batch(
        "CREATE TABLE clients(id INTEGER PRIMARY KEY, nom TEXT NOT NULL, ville TEXT, solde REAL DEFAULT 0, fiche TEXT, photo BLOB);
         CREATE TABLE commandes(id INTEGER PRIMARY KEY, client_id INTEGER NOT NULL REFERENCES clients(id) ON DELETE CASCADE, total REAL, le TEXT);
         CREATE TABLE lignes(commande_id INTEGER REFERENCES commandes(id), produit_id INTEGER REFERENCES produits(id), qte INTEGER, PRIMARY KEY(commande_id, produit_id)) WITHOUT ROWID;
         CREATE TABLE produits(id INTEGER PRIMARY KEY, libelle TEXT UNIQUE, prix REAL CHECK(prix >= 0));
         CREATE VIEW gros_clients AS SELECT nom, solde FROM clients WHERE solde > 900;
         CREATE INDEX idx_cmd_client ON commandes(client_id);
         CREATE TRIGGER trg AFTER DELETE ON commandes BEGIN DELETE FROM lignes WHERE commande_id = old.id; END;
         WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i+1 FROM n WHERE i<200000)
         INSERT INTO clients(nom, ville, solde, fiche) SELECT 'Client '||i, CASE i%4 WHEN 0 THEN 'Lyon' WHEN 1 THEN 'Paris' WHEN 2 THEN 'Lille' END, (i*7919%100000)/100.0, '{\"age\":'||(i%80)||',\"tags\":[\"a\",\"b\"]}' FROM n;
         WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i+1 FROM n WHERE i<5000)
         INSERT INTO commandes(client_id,total,le) SELECT i*3, i%500+0.5, date('2024-01-01','+'||(i%365)||' days') FROM n;
         INSERT INTO produits(libelle,prix) VALUES('Vis',0.1),('Écrou',0.2),('Boulon',0.35);
         ANALYZE;",
    )
    .unwrap();
    let mut img = std::io::Cursor::new(vec![]);
    image::RgbaImage::from_fn(120, 80, |x, y| image::Rgba([x as u8 * 2, y as u8 * 3, 160, 255])).write_to(&mut img, image::ImageFormat::Png).unwrap();
    c.execute("UPDATE clients SET photo=?1 WHERE id=1", [img.into_inner()]).unwrap();
    p
}

fn harness<'a>(p: Option<&Path>) -> H<'a> {
    let cfg = std::env::temp_dir().join(format!("gigalite-test-{}", std::process::id()));
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| unsafe {
        std::env::set_var("GIGALITE_CONFIG", &cfg);
        std::env::set_var("GIGALITE_LANG", "fr");
        if cfg!(windows) && std::env::var_os("WGPU_BACKEND").is_none() {
            std::env::set_var("WGPU_BACKEND", "dx12");
        }
    });
    let mut h: H = Harness::builder().with_size([1360.0, 860.0]).with_step_dt(1.0 / 60.0).renderer(Cpu(Default::default())).build_ui_state(|ui, a: &mut App| a.update(ui), App::new(&egui::Context::default()));
    if let Some(p) = p {
        h.state_mut().open_file(p, false);
        settle(&mut h);
        assert!(h.state().db.is_some(), "{:?}", h.state().last_error());
    }
    h
}
fn settle(h: &mut H) {
    let t = Instant::now();
    let mut calm = 0;
    while calm < 5 {
        h.step();
        calm = if h.state().busy() { 0 } else { calm + 1 };
        assert!(t.elapsed() < Duration::from_secs(60), "travail sans fin");
        std::thread::sleep(Duration::from_millis(4));
    }
}
fn pause(h: &mut H) {
    h.step();
    std::thread::sleep(Duration::from_millis(500));
    settle(h);
}
fn shot(h: &mut H, name: &str) {
    if let Some(d) = std::env::var_os("GIGALITE_CAPTURES") {
        std::fs::create_dir_all(&d).unwrap();
        h.render().unwrap().save(PathBuf::from(d).join(format!("{name}.png"))).unwrap();
    }
}
fn click(h: &mut H, label: &str) {
    h.get_by_label(label).click();
    settle(h);
}
fn button(h: &mut H, label: &str) {
    h.get_all_by_role_and_label(Role::Button, label).last().unwrap_or_else(|| panic!("bouton absent : {label}")).click();
    settle(h);
}
fn cell(h: &mut H, grid: &str, row: usize, x: f32, double: bool) {
    let r = h.get_by_label(grid).rect();
    let p = r.min + egui::vec2(x, 23.0 * row as f32 + 11.0);
    for _ in 0..if double { 2 } else { 1 } {
        h.hover_at(p);
        h.drag_at(p);
        h.step();
        h.drop_at(p);
        h.step();
    }
    settle(h);
}
fn query<T: rusqlite::types::FromSql>(p: &Path, sql: &str) -> T {
    Connection::open(p).unwrap().query_row(sql, [], |r| r.get(0)).unwrap()
}
fn ok(h: &H) {
    assert_eq!(h.state().last_error(), None);
}

#[test]
fn accueil_et_onglets() {
    let d = tempfile::tempdir().unwrap();
    let p = sample(d.path());
    let mut h = harness(None);
    settle(&mut h);
    shot(&mut h, "00-accueil");
    h.state_mut().open_file(&p, false);
    settle(&mut h);
    h.get_by_label("clients").click();
    settle(&mut h);
    shot(&mut h, "01-structure");
    for (t, n) in [(Tab::Browse, "02-donnees"), (Tab::Sql, "03-sql"), (Tab::Pragmas, "04-pragmas"), (Tab::Tools, "05-analyse"), (Tab::Diagram, "06-diagramme")] {
        h.state_mut().tab = t;
        settle(&mut h);
        shot(&mut h, n);
    }
    h.state_mut().sh.settings.dark = false;
    for (t, n) in [(Tab::Structure, "07-structure-clair"), (Tab::Browse, "08-donnees-clair")] {
        h.state_mut().tab = t;
        settle(&mut h);
        shot(&mut h, n);
    }
    ok(&h);
}

#[test]
fn modifier_une_cellule_puis_enregistrer() {
    let d = tempfile::tempdir().unwrap();
    let p = sample(d.path());
    let mut h = harness(Some(&p));
    h.state_mut().show_table("main", "clients", None);
    settle(&mut h);
    let v = h.state().db.as_ref().unwrap().browse.view.as_ref().unwrap();
    assert!(v.exact());
    assert_eq!(v.rows(), 200_000);
    cell(&mut h, "Grille donnees", 1, 120.0, true);
    shot(&mut h, "10-edition");
    h.key_press_modifiers(Modifiers::COMMAND, Key::A);
    h.event(egui::Event::Text("Zoé".into()));
    h.step();
    h.key_press(Key::Enter);
    settle(&mut h);
    ok(&h);
    assert!(h.state().db.as_ref().unwrap().engine.dirty());
    assert_eq!(query::<String>(&p, "SELECT nom FROM clients WHERE id=2"), "Client 2");
    shot(&mut h, "11-modifie");
    button(&mut h, "Enregistrer");
    assert!(!h.state().db.as_ref().unwrap().engine.dirty());
    assert_eq!(query::<String>(&p, "SELECT nom FROM clients WHERE id=2"), "Zoé");
    cell(&mut h, "Grille donnees", 0, 120.0, false);
    h.event(egui::Event::Text("X".into()));
    h.step();
    h.key_press(Key::Enter);
    settle(&mut h);
    assert_eq!(h.state().db.as_ref().unwrap().browse.undo.len(), 1);
    h.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    settle(&mut h);
    h.key_press_modifiers(Modifiers::COMMAND, Key::S);
    settle(&mut h);
    assert_eq!(query::<String>(&p, "SELECT nom FROM clients WHERE id=1"), "Client 1");
    ok(&h);
}

#[test]
fn filtrer_trier_inserer_supprimer() {
    let d = tempfile::tempdir().unwrap();
    let p = sample(d.path());
    let mut h = harness(Some(&p));
    h.state_mut().show_table("main", "clients", None);
    settle(&mut h);
    let rows = |h: &H| h.state().db.as_ref().unwrap().browse.view.as_ref().unwrap().rows();
    h.get_by_label("Filtre ville").click();
    h.step();
    h.get_by_label("Filtre ville").type_text("=Lyon");
    pause(&mut h);
    shot(&mut h, "12-filtre");
    assert_eq!(rows(&h), 50_000);
    h.get_by_label("Colonne solde").click();
    settle(&mut h);
    let first = h.state().db.as_ref().unwrap().browse.view.as_ref().unwrap().row(0).unwrap();
    assert_eq!(first.cells[3], gigalite::db::Cell::Real(0.0));
    shot(&mut h, "12-filtre-tri");
    click(&mut h, "Tout afficher");
    assert_eq!(rows(&h), 200_000);
    click(&mut h, "Nouvelle ligne");
    settle(&mut h);
    assert_eq!(rows(&h), 200_001);
    assert_eq!(h.state().db.as_ref().unwrap().browse.grid.cur.0, 200_000);
    shot(&mut h, "13-insertion");
    click(&mut h, "Supprimer");
    assert_eq!(rows(&h), 200_000);
    ok(&h);
}

#[test]
fn requetes_sql() {
    let d = tempfile::tempdir().unwrap();
    let p = sample(d.path());
    let mut h = harness(Some(&p));
    let db = h.state_mut().db.as_mut().unwrap();
    db.sql.add("Essai", "SELECT ville, count(*) AS n, avg(solde) FROM clients GROUP BY ville;\nUPDATE clients SET ville='Nice' WHERE id<=10;\nSELECT * FROM clients;");
    h.state_mut().tab = Tab::Sql;
    settle(&mut h);
    click(&mut h, "Exécuter tout");
    settle(&mut h);
    shot(&mut h, "14-sql");
    ok(&h);
    assert_eq!(h.state().db.as_ref().unwrap().sql.current_spool().unwrap().len(), 200_000);
    assert!(h.state().db.as_ref().unwrap().engine.dirty());
    cell(&mut h, "Grille resultats", 2, 400.0, false);
    shot(&mut h, "15-sql-cellule");
    let db = h.state_mut().db.as_mut().unwrap();
    db.sql.add("Plan", "SELECT * FROM clients c JOIN commandes o ON o.client_id=c.id WHERE c.ville='Lyon' ORDER BY o.total");
    settle(&mut h);
    click(&mut h, "Plan d'exécution");
    shot(&mut h, "16-plan");
    h.state_mut().db.as_mut().unwrap().sql.add("Erreur", "SELECT 1;\nSELEC 2;");
    settle(&mut h);
    click(&mut h, "Exécuter tout");
    shot(&mut h, "17-erreur");
    assert!(h.state().sh.dialogs.is_empty());
}

#[test]
fn completion_au_clavier() {
    let d = tempfile::tempdir().unwrap();
    let p = sample(d.path());
    let mut h = harness(Some(&p));
    h.state_mut().tab = Tab::Sql;
    settle(&mut h);
    h.get_by_role(Role::MultilineTextInput).click();
    h.step();
    for c in "SELECT * FROM clie".chars() {
        h.event(egui::Event::Text(c.to_string()));
        h.step();
    }
    settle(&mut h);
    shot(&mut h, "18-completion");
    h.key_press(Key::Tab);
    settle(&mut h);
    assert!(h.state().db.as_ref().unwrap().sql.tabs[0].text.starts_with("SELECT * FROM clients"), "{}", h.state().db.as_ref().unwrap().sql.tabs[0].text);
    h.event(egui::Event::Text(" WHERE".into()));
    h.step();
    assert!(h.state().db.as_ref().unwrap().sql.tabs[0].text.ends_with(" WHERE"));
}

#[test]
fn boites_de_dialogue() {
    let d = tempfile::tempdir().unwrap();
    let p = sample(d.path());
    let mut h = harness(Some(&p));
    use gigalite::ui::dialogs::*;
    let s = h.state().db.as_ref().unwrap().schema.clone();
    let csv = d.path().join("import.csv");
    std::fs::write(&csv, "nom;âge;prix\nÉlodie;31;2,5\nMarc;40;3\n").unwrap();
    let t = s.table("main", "commandes").unwrap();
    let list: Vec<(&str, Box<dyn Dialog>)> = vec![
        ("20-table", Box::new(TableDialog::edit(t).unwrap())),
        ("21-index", Box::new(IndexDialog::new(&s, Some(("main".into(), "clients".into())), vec!["ville".into()]))),
        ("22-csv", Box::new(CsvDialog::new(csv.clone()).unwrap())),
        ("23-export", Box::new(ExportDialog::tables(&s, vec![t.clone()]))),
        ("24-prefs", Box::new(Prefs::default())),
        ("25-aide", Box::new(Help)),
        ("26-chiffrement", Box::new(CryptDialog::new(true))),
        ("27-vue", Box::new(SqlObject::view("SELECT nom FROM clients WHERE ville = 'Lyon'"))),
        ("28-regles", Box::new(RulesDialog)),
        ("29-dump", Box::new(DumpDialog::new(&s))),
    ];
    for (n, d) in list {
        h.state_mut().sh.dialogs.push(d);
        settle(&mut h);
        shot(&mut h, n);
        assert_eq!(h.state().sh.dialogs.len(), 1, "{n}");
        h.key_press(Key::Escape);
        settle(&mut h);
        assert!(h.state().sh.dialogs.is_empty(), "{n} : Échap ne ferme pas");
    }
    h.state_mut().sh.open(CsvDialog::new(csv).unwrap());
    settle(&mut h);
    button(&mut h, "Importer");
    settle(&mut h);
    ok(&h);
    assert_eq!(h.state().db.as_ref().unwrap().schema.table("main", "import").unwrap().columns.len(), 3);
    h.state_mut().sh.open(IndexDialog::new(&s, Some(("main".into(), "clients".into())), vec!["ville".into()]));
    settle(&mut h);
    button(&mut h, "Créer");
    settle(&mut h);
    assert!(h.state().db.as_ref().unwrap().schema.indexes.iter().any(|i| i.name == "idx_clients_ville"));
    button(&mut h, "Enregistrer");
    assert_eq!(query::<i64>(&p, "SELECT count(*) FROM import"), 2);
}

#[test]
fn modifier_une_table() {
    let d = tempfile::tempdir().unwrap();
    let p = sample(d.path());
    let mut h = harness(Some(&p));
    use gigalite::ui::dialogs::*;
    let t = h.state().db.as_ref().unwrap().schema.table("main", "produits").unwrap().clone();
    h.state_mut().sh.open(TableDialog::edit(&t).unwrap());
    settle(&mut h);
    click(&mut h, "Ajouter une colonne");
    shot(&mut h, "30-ajout-colonne");
    button(&mut h, "Modifier");
    settle(&mut h);
    ok(&h);
    assert_eq!(h.state().db.as_ref().unwrap().schema.table("main", "produits").unwrap().columns.len(), 4);
    h.state_mut().rollback();
    settle(&mut h);
    assert_eq!(h.state().db.as_ref().unwrap().schema.table("main", "produits").unwrap().columns.len(), 3);
    h.state_mut().ddl("essai", "CREATE TABLE brouillon(x)".into());
    settle(&mut h);
    h.state_mut().close_db();
    settle(&mut h);
    assert!(h.state().db.is_some());
    click(&mut h, "Ne pas enregistrer");
    assert!(h.state().db.is_none());
    assert_eq!(query::<i64>(&p, "SELECT count(*) FROM sqlite_schema WHERE name='brouillon'"), 0);
}

#[test]
fn analyse_graphique_et_image() {
    let d = tempfile::tempdir().unwrap();
    let p = sample(d.path());
    let mut h = harness(Some(&p));
    h.state_mut().show_table("main", "clients", None);
    settle(&mut h);
    h.state_mut().db.as_mut().unwrap().browse.grid.cur = (0, 5);
    h.state_mut().db.as_mut().unwrap().browse.grid.active = true;
    settle(&mut h);
    shot(&mut h, "31-image");
    h.state_mut().db.as_mut().unwrap().browse.grid.cur = (0, 4);
    settle(&mut h);
    shot(&mut h, "32-json");
    click(&mut h, "Hexa");
    shot(&mut h, "33-hexa");
    click(&mut h, "Graphique");
    h.get_by_label_contains("Y : ").click();
    settle(&mut h);
    h.get_by_role_and_label(Role::CheckBox, "solde").click();
    settle(&mut h);
    click(&mut h, "Tracer");
    h.key_press(Key::Escape);
    settle(&mut h);
    std::thread::sleep(Duration::from_millis(300));
    settle(&mut h);
    shot(&mut h, "34-graphique");
    h.state_mut().tab = Tab::Tools;
    settle(&mut h);
    click(&mut h, "Analyser l'espace");
    settle(&mut h);
    shot(&mut h, "35-espace");
    let db = h.state_mut().db.as_mut().unwrap();
    let t = std::sync::Arc::new(db.schema.table("main", "clients").unwrap().clone());
    db.tools.start_profile(&db.engine, t, 3, String::new());
    settle(&mut h);
    shot(&mut h, "36-profil");
    ok(&h);
}

#[test]
fn copier_coller_et_cle_etrangere() {
    let d = tempfile::tempdir().unwrap();
    let p = sample(d.path());
    let mut h = harness(Some(&p));
    h.state_mut().show_table("main", "commandes", None);
    settle(&mut h);
    let x = |h: &H, c: usize| h.state().db.as_ref().unwrap().browse.grid.widths[..c].iter().sum::<f32>() + 60.0;
    let at = x(&h, 2);
    cell(&mut h, "Grille donnees", 0, at, false);
    h.event(egui::Event::Paste("12.5\thier\n13\t\"a\tb\"".into()));
    settle(&mut h);
    ok(&h);
    h.key_press_modifiers(Modifiers::COMMAND, Key::S);
    settle(&mut h);
    assert_eq!(query::<String>(&p, "SELECT group_concat(total||'|'||le, ';') FROM (SELECT * FROM commandes ORDER BY id LIMIT 2)"), "12.5|hier;13.0|a\tb");
    h.event(egui::Event::Copy);
    h.step();
    let mut got = None;
    for _ in 0..200 {
        h.step();
        got = h.output().platform_output.commands.iter().find_map(|c| if let egui::OutputCommand::CopyText(t) = c { Some(t.clone()) } else { None }).or(got);
        if got.is_some() {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(got.as_deref(), Some("12.5"));
    let r = h.get_by_label("Grille donnees").rect();
    let q = r.min + egui::vec2(x(&h, 1), 34.0);
    h.hover_at(q);
    for pressed in [true, false] {
        h.event_modifiers(egui::Event::PointerButton { pos: q, button: egui::PointerButton::Primary, pressed, modifiers: Modifiers::COMMAND }, Modifiers::COMMAND);
        h.step();
    }
    settle(&mut h);
    let b = &h.state().db.as_ref().unwrap().browse;
    assert_eq!(b.table.as_ref().unwrap().1, "clients");
    assert_eq!(b.view.as_ref().unwrap().rows(), 1);
    assert_eq!(b.view.as_ref().unwrap().row(0).unwrap().cells[1], gigalite::db::Cell::Text("Client 6".into()));
    ok(&h);
}

#[test]
fn chiffrement_par_l_interface() {
    let d = tempfile::tempdir().unwrap();
    let p = sample(d.path());
    let enc = d.path().join("secret.db");
    let mut h = harness(Some(&p));
    let key = gigalite::db::engine::KeySpec { key: "mot de passe".into(), ..Default::default() };
    let (e, k) = (enc.clone(), key.clone());
    h.state().db.as_ref().unwrap().engine.main("", move |c, _| gigalite::db::tools::export_encrypted(c, &e, Some(&k))).wait().unwrap();
    h.state_mut().open_file(&enc, false);
    settle(&mut h);
    shot(&mut h, "40-cle");
    h.get_all_by_role(Role::PasswordInput).last().unwrap().click();
    h.step();
    h.event(egui::Event::Text("faux".into()));
    h.step();
    button(&mut h, "Ouvrir");
    settle(&mut h);
    assert!(h.state().last_error().unwrap().contains("Ouverture impossible"));
    assert_eq!(h.state().db.as_ref().unwrap().path.as_ref(), Some(&p));
    let mut s = gigalite::db::engine::OpenSpec::file(&enc);
    s.key = Some(key);
    h.state_mut().open_spec(s);
    settle(&mut h);
    assert_eq!(h.state().db.as_ref().unwrap().path.as_ref(), Some(&enc));
    h.state_mut().show_table("main", "clients", None);
    settle(&mut h);
    assert_eq!(h.state().db.as_ref().unwrap().browse.view.as_ref().unwrap().rows(), 200_000);
}

#[test]
fn schema_enorme_et_cas_limites() {
    let d = tempfile::tempdir().unwrap();
    let p = d.path().join("large.db");
    let c = Connection::open(&p).unwrap();
    let mut s = String::from("BEGIN;");
    for i in 0..3000 {
        s += &format!("CREATE TABLE \"table é {i}\"(a, \"b c\", d);");
    }
    s += &format!("CREATE TABLE large({});", (0..300).map(|i| format!("c{i}")).collect::<Vec<_>>().join(","));
    s += "INSERT INTO large(c0,c1,c2) VALUES('中文 العربية हिन्दी 😀', x'00ff', 1e999); INSERT INTO large DEFAULT VALUES; CREATE TABLE \"select\"(\"from\" TEXT); INSERT INTO \"select\" VALUES('ligne 1\nligne 2'), (CAST(x'ff41' AS TEXT)); CREATE TABLE vide(x); COMMIT;";
    c.execute_batch(&s).unwrap();
    drop(c);
    let mut h = harness(Some(&p));
    h.ctx.set_missing_glyph_policy(egui::MissingGlyphPolicy::Tofu);
    let t = Instant::now();
    for _ in 0..30 {
        h.step();
    }
    let per = t.elapsed() / 30;
    assert!(per < Duration::from_millis(40), "image trop lente : {per:?}");
    for n in ["large", "select", "vide", "table é 2999"] {
        h.state_mut().show_table("main", n, None);
        settle(&mut h);
        ok(&h);
        shot(&mut h, &format!("41-{}", n.replace(' ', "_")));
    }
    h.state_mut().tab = Tab::Diagram;
    settle(&mut h);
    shot(&mut h, "42-diagramme");
}

#[test]
#[ignore = "demande une grosse base créée par l'exemple « mesure »"]
fn tres_grosse_base() {
    let p = PathBuf::from(std::env::var_os("GIGALITE_GROS").expect("GIGALITE_GROS"));
    let t = Instant::now();
    let mut h = harness(None);
    h.state_mut().open_file(&p, true);
    while h.state().db.is_none() {
        h.step();
    }
    println!("ouverture : {:?}", t.elapsed());
    h.state_mut().show_table("main", "mesures", None);
    let has = |h: &H, i: u64| h.state().db.as_ref().unwrap().browse.view.as_ref().unwrap().row(i).is_some();
    let t = Instant::now();
    while !has(&h, 0) {
        h.step();
    }
    println!("premières lignes à l'écran : {:?}", t.elapsed());
    let (t, mut worst) = (Instant::now(), Duration::ZERO);
    while !h.state().db.as_ref().unwrap().browse.view.as_ref().unwrap().exact() {
        let f = Instant::now();
        h.step();
        worst = worst.max(f.elapsed());
        std::thread::sleep(Duration::from_millis(5));
    }
    println!("repérage : {:?}, image la plus lente : {worst:?}", t.elapsed());
    let n = h.state().db.as_ref().unwrap().browse.view.as_ref().unwrap().rows();
    let mut worst = Duration::ZERO;
    for k in 1..200u64 {
        let at = n / 200 * k + k * 7919 % 1000;
        h.state_mut().db.as_mut().unwrap().browse.grid.go(at);
        let t = Instant::now();
        h.step();
        while !has(&h, at) {
            h.step();
        }
        worst = worst.max(t.elapsed());
    }
    println!("199 sauts dans {n} lignes, le pire affiché en {worst:?}");
    settle(&mut h);
    shot(&mut h, "50-gros");
    ok(&h);
}

#[test]
fn confirmations_et_focus_clavier() {
    let d = tempfile::tempdir().unwrap();
    let p = sample(d.path());
    let mut h = harness(Some(&p));
    h.state_mut().show_table("main", "produits", None);
    settle(&mut h);
    cell(&mut h, "Grille donnees", 1, 60.0, false);
    button(&mut h, "Supprimer");
    assert_eq!(h.state().db.as_ref().unwrap().browse.view.as_ref().unwrap().rows(), 2);
    button(&mut h, "Annuler les modifications");
    shot(&mut h, "09-confirmation");
    button(&mut h, "Tout annuler");
    assert_eq!(h.state().db.as_ref().unwrap().browse.view.as_ref().unwrap().rows(), 3);
    assert_eq!(query::<i64>(&p, "SELECT count(*) FROM produits"), 3);
    h.state_mut().tab = Tab::Structure;
    settle(&mut h);
    click(&mut h, "produits");
    click(&mut h, "Autres actions");
    click(&mut h, "Vider la table…");
    button(&mut h, "Vider");
    assert!(h.state().db.as_ref().unwrap().engine.dirty());
    button(&mut h, "Enregistrer");
    assert_eq!(query::<i64>(&p, "SELECT count(*) FROM produits"), 0);
    click(&mut h, "Autres actions");
    click(&mut h, "Supprimer la table…");
    button(&mut h, "Supprimer");
    button(&mut h, "Enregistrer");
    assert_eq!(query::<i64>(&p, "SELECT count(*) FROM sqlite_schema WHERE name='produits'"), 0);
    for _ in 0..3 {
        h.key_press(Key::Tab);
        settle(&mut h);
    }
    assert!(h.ctx.memory(|m| m.focused()).is_some());
    shot(&mut h, "09-focus");
    ok(&h);
}

fn text(h: &mut H, label: &str, s: &str) {
    let n = h.get_by_label(label);
    n.click();
    h.step();
    h.get_by_label(label).type_text(s);
    settle(h);
}

#[test]
fn rechercher_et_remplacer_dans_le_sql() {
    let d = tempfile::tempdir().unwrap();
    let p = sample(d.path());
    let mut h = harness(Some(&p));
    h.state_mut().db.as_mut().unwrap().sql.add("R", "SELECT nom, ville FROM clients\nWHERE ville = 'Lyon'\n  AND nom <> 'x'\nORDER BY ville;");
    h.state_mut().tab = Tab::Sql;
    settle(&mut h);
    h.get_by_role(Role::MultilineTextInput).click();
    settle(&mut h);
    h.key_press_modifiers(Modifiers::COMMAND, Key::H);
    settle(&mut h);
    for c in "ville".chars() {
        h.event(egui::Event::Text(c.to_string()));
        h.step();
    }
    settle(&mut h);
    shot(&mut h, "30-rechercher");
    let sql = |h: &H| h.state().db.as_ref().unwrap().sql.tabs.last().unwrap().text.clone();
    assert_eq!(h.state().db.as_ref().unwrap().sql.find.count(), 3);
    h.state_mut().db.as_mut().unwrap().sql.find.with = "cité".into();
    settle(&mut h);
    button(&mut h, "Remplacer");
    assert_eq!(sql(&h).matches("cité").count(), 1);
    button(&mut h, "Tout remplacer");
    assert_eq!(sql(&h), "SELECT nom, cité FROM clients\nWHERE cité = 'Lyon'\n  AND nom <> 'x'\nORDER BY cité;");
    h.key_press(Key::F3);
    settle(&mut h);
    ok(&h);
}

#[test]
fn formulaire_et_vue_modifiable() {
    let d = tempfile::tempdir().unwrap();
    let p = sample(d.path());
    Connection::open(&p)
        .unwrap()
        .execute_batch(
            "CREATE VIEW fiches AS SELECT id, libelle, prix FROM produits;
             CREATE TRIGGER fu INSTEAD OF UPDATE ON fiches BEGIN UPDATE produits SET libelle=new.libelle, prix=new.prix WHERE id=old.id; END;
             CREATE TRIGGER fi INSTEAD OF INSERT ON fiches BEGIN INSERT INTO produits(libelle,prix) VALUES(new.libelle,new.prix); END;",
        )
        .unwrap();
    let mut h = harness(Some(&p));
    h.state_mut().show_table("main", "clients", None);
    settle(&mut h);
    click(&mut h, "Formulaire d'ajout");
    text(&mut h, "nom *", "Élodie");
    text(&mut h, "solde", "12.5");
    shot(&mut h, "31-formulaire");
    button(&mut h, "Ajouter la ligne");
    settle(&mut h);
    ok(&h);
    assert!(h.state().sh.dialogs.is_empty());
    h.state_mut().show_table("main", "fiches", None);
    settle(&mut h);
    cell(&mut h, "Grille donnees", 1, 60.0, true);
    for c in " bis".chars() {
        h.event(egui::Event::Text(c.to_string()));
        h.step();
    }
    h.key_press(Key::Enter);
    settle(&mut h);
    shot(&mut h, "32-vue");
    ok(&h);
    button(&mut h, "Enregistrer");
    ok(&h);
    assert_eq!(query::<String>(&p, "SELECT nom||solde||ifnull(ville,'-') FROM clients WHERE id=200001"), "Élodie12.5-");
    assert_eq!(query::<i64>(&p, "SELECT count(*) FROM produits WHERE libelle LIKE '%bis%' OR prix LIKE '%bis%'"), 1);
}

#[test]
fn projet_complet_et_impression() {
    use gigalite::ui::print::{self, What};
    let d = tempfile::tempdir().unwrap();
    let p = sample(d.path());
    let mut h = harness(Some(&p));
    h.state_mut().sh.headless = true;
    h.state_mut().show_table("main", "clients", None);
    settle(&mut h);
    let pump = |h: &mut H| {
        for _ in 0..20 {
            settle(h);
        }
    };
    {
        let b = &mut h.state_mut().db.as_mut().unwrap().browse;
        b.set_expr(3, Some("printf('%.1f €', solde)".into()));
        b.grid.widths[1] = 222.0;
        b.grid.order = vec![1, 3, 0];
        b.grid.frozen = 1;
        b.rules.push(gigalite::ui::browse::Rule { col: 3, cond: ">500".into(), color: egui::Color32::from_rgb(1, 2, 3) });
    }
    h.get_by_label("Colonne nom").click();
    pump(&mut h);
    shot(&mut h, "33-format-sql");
    h.state_mut().db.as_mut().unwrap().sql.add("Req", "SELECT 'a<b' AS x, 3 AS n;");
    h.state_mut().tab = Tab::Sql;
    settle(&mut h);
    click(&mut h, "Exécuter tout");
    for w in [What::Data, What::Result, What::Script, What::Structure, What::Diagram] {
        print::start(h.state_mut(), w);
        settle(&mut h);
    }
    ok(&h);
    let html: Vec<String> = h.state().sh.printed.iter().map(|p| std::fs::read_to_string(p).unwrap()).collect();
    assert_eq!(html.len(), 5);
    assert!(html[0].contains(" €</td>") && html[0].contains("premières") && html[0].matches("<tr>").count() == 5001);
    assert!(html[1].contains("a&lt;b") && html[2].contains("<b>SELECT</b>") && html[3].contains("produits(id)") && html[4].contains("<svg"));
    if let Some(d) = std::env::var_os("GIGALITE_CAPTURES") {
        for (i, x) in html.iter().enumerate() {
            std::fs::write(PathBuf::from(&d).join(format!("impression-{i}.html")), x).unwrap();
        }
    }
    let g = d.path().join("p.glproj");
    h.state_mut().write_project(&g);
    let mut h = harness(None);
    h.state_mut().open_file(&g, false);
    pump(&mut h);
    ok(&h);
    assert_eq!(h.state().tab, Tab::Sql);
    let db = h.state().db.as_ref().unwrap();
    assert!(db.sql.tabs.iter().any(|t| t.name == "Req"));
    let b = &db.browse;
    assert_eq!((b.grid.widths[1], b.grid.order.clone(), b.grid.frozen, b.rules.len()), (222.0, vec![1, 3, 0], 1, 1));
    assert_eq!(b.view.as_ref().unwrap().query.sort, [(1, false)]);
    assert_eq!(b.expr_list(), ["printf('%.1f €', solde)"]);
}

#[test]
fn preferences_et_installation() {
    let d = tempfile::tempdir().unwrap();
    let p = sample(d.path());
    let mut h = harness(Some(&p));
    for (i, n) in ["40-prefs-general", "41-prefs-apparence", "42-prefs-extensions", "43-prefs-systeme"].into_iter().enumerate() {
        let mut d = gigalite::ui::dialogs::Prefs::default();
        d.page = i;
        h.state_mut().sh.open(d);
        for _ in 0..30 {
            settle(&mut h);
        }
        shot(&mut h, n);
        h.key_press(Key::Escape);
        settle(&mut h);
    }
    if cfg!(windows) {
        h.state_mut().sh.settings.ui_font = "Arial".into();
        h.state_mut().sh.settings.code_font = "Courier New".into();
    }
    h.state_mut().sh.settings.syntax = Some([[[200, 0, 0]; 6]; 2]);
    h.state_mut().db.as_mut().unwrap().sql.add("C", "SELECT 1 -- rouge");
    h.state_mut().tab = Tab::Sql;
    settle(&mut h);
    shot(&mut h, "44-police-et-couleurs");
    ok(&h);
    for (r, n) in [(false, "45-installer"), (true, "46-desinstaller")] {
        let mut s = gigalite::ui::setup::Setup::new(r);
        let mut h = Harness::builder().with_size([560.0, 300.0]).renderer(Cpu(Default::default())).build_ui(move |ui| s.window(ui));
        for _ in 0..4 {
            h.step();
        }
        if let Some(d) = std::env::var_os("GIGALITE_CAPTURES") {
            h.render().unwrap().save(PathBuf::from(d).join(format!("{n}.png"))).unwrap();
        }
    }
}

#[test]
fn rendu_logiciel_fidele() {
    let d = tempfile::tempdir().unwrap();
    let p = sample(d.path());
    drop(harness(None));
    let mut images = vec![];
    for cpu in [true, false] {
        let b = Harness::builder().with_size([1360.0, 860.0]).with_step_dt(1.0 / 60.0);
        let b = if cpu { b.renderer(Cpu(Default::default())) } else { b.wgpu() };
        let mut h: H = b.build_ui_state(|ui, a: &mut App| a.update(ui), App::new(&egui::Context::default()));
        h.state_mut().open_file(&p, false);
        settle(&mut h);
        h.state_mut().tab = Tab::Browse;
        h.state_mut().sh.open(gigalite::ui::dialogs::Prefs::default());
        for _ in 0..12 {
            settle(&mut h);
        }
        images.push(h.render().unwrap());
        shot(&mut h, if cpu { "60-rendu-logiciel" } else { "61-rendu-carte" });
    }
    let (a, b) = (&images[0], &images[1]);
    assert_eq!(a.dimensions(), b.dimensions());
    let mut far = 0;
    let mut sum = 0u64;
    for (x, y) in a.pixels().zip(b.pixels()).filter(|p| p.1.0[3] == 255) {
        let m = (0..3).map(|k| x.0[k].abs_diff(y.0[k])).max().unwrap();
        sum += u64::from(m);
        far += usize::from(m > 24);
    }
    let n = a.pixels().len();
    println!("écart moyen {:.4}, pixels éloignés {far} sur {n}", sum as f64 / n as f64);
    assert!(far * 1000 < n && (sum as f64) < n as f64 * 0.2);
}

#[test]
fn projet_vers_un_autre_ordinateur() {
    let d = tempfile::tempdir().unwrap();
    let base = sample(d.path());
    let g = d.path().join("p.glproj");
    for (principale, attachee) in [("//127.0.0.1/absent/a.db".to_string(), None), (base.display().to_string(), Some("//127.0.0.1/absent/b.db"))] {
        let j = serde_json::json!({ "base": principale, "attachees": attachee.iter().map(|a| serde_json::json!({"chemin": a, "nom": "x"})).collect::<Vec<_>>() });
        std::fs::write(&g, j.to_string()).unwrap();
        let mut h = harness(None);
        h.state_mut().open_file(&g, false);
        h.run_steps(3);
        assert!(h.query_by_label_contains("identifiant Windows").is_some());
        assert!(h.state().db.is_none() && h.state().last_error().is_none());
        if let Some(c) = std::env::var_os("GIGALITE_CAPTURES") {
            h.render().unwrap().save(PathBuf::from(c).join("projet-reseau.png")).unwrap();
        }
        h.get_by_label("Annuler").click();
        h.run_steps(3);
        assert!(h.query_by_label_contains("identifiant Windows").is_none() && h.state().db.is_none());
    }
}

#[test]
fn une_image_suffit_pour_changer_de_page() {
    let d = tempfile::tempdir().unwrap();
    let p = sample(d.path());
    let mut h = harness(Some(&p));
    h.state_mut().show_table("main", "clients", None);
    settle(&mut h);
    cell(&mut h, "Grille donnees", 1, 120.0, false);
    let cur = |h: &H| h.state().db.as_ref().unwrap().browse.grid.cur;
    let seen = |h: &H, t: &str| usize::from(h.query_all_by_value(t).count() > 0);
    let mut last = cur(&h);
    assert_eq!((last, seen(&h, "Client 2")), ((1, 1), 1));
    for (k, m, col) in [(Key::PageDown, Modifiers::NONE, 1), (Key::PageDown, Modifiers::NONE, 1), (Key::PageUp, Modifiers::NONE, 1), (Key::ArrowDown, Modifiers::SHIFT, 1), (Key::Tab, Modifiers::NONE, 2), (Key::Home, Modifiers::NONE, 0), (Key::ArrowRight, Modifiers::NONE, 1)] {
        h.key_press_modifiers(m, k);
        h.step();
        let now = cur(&h);
        assert!(now != last && now.1 == col, "{k:?} {now:?}");
        let want = match col {
            0 => (now.0 + 1).to_string(),
            1 => format!("Client {}", now.0 + 1),
            _ => ["Lyon", "Paris", "Lille", ""][((now.0 + 1) % 4) as usize].to_string(),
        };
        assert!(want.is_empty() || seen(&h, &want) == 1, "{k:?} {now:?} {want}");
        last = now;
        settle(&mut h);
    }
    h.key_press_modifiers(Modifiers::COMMAND, Key::End);
    settle(&mut h);
    assert_eq!((cur(&h).0, seen(&h, "Client 200000")), (199_999, 1));
    h.event(egui::Event::Text("N".into()));
    h.step();
    h.event(egui::Event::Text("eo".into()));
    h.step();
    h.key_press(Key::Enter);
    settle(&mut h);
    h.key_press(Key::PageUp);
    settle(&mut h);
    h.key_press_modifiers(Modifiers::COMMAND, Key::End);
    settle(&mut h);
    assert_eq!((seen(&h, "Neo"), seen(&h, "Client 200000")), (1, 0));
    ok(&h);
}

#[test]
fn souris_sans_effet_ne_redessine_pas() {
    use gigalite::window::{before_frame, still};
    let d = tempfile::tempdir().unwrap();
    let p = sample(d.path());
    let mut h = harness(Some(&p));
    let go = |h: &mut H, at: egui::Pos2| {
        let mut under = None;
        for _ in 0..3 {
            under = before_frame(&h.ctx.clone(), Some(at));
            h.hover_at(at);
            h.step();
        }
        under
    };
    for (tab, least) in [(Tab::Structure, 60), (Tab::Browse, 60), (Tab::Sql, 60), (Tab::Pragmas, 50), (Tab::Tools, 60), (Tab::Diagram, 0)] {
        h.state_mut().tab = tab;
        settle(&mut h);
        let (mut saved, mut drawn, mut changed) = (0, 0, 0);
        for y in (4..850).step_by(47) {
            for x in (3..1350).step_by(83) {
                let a = egui::pos2(x as f32, y as f32);
                let mut under = go(&mut h, a);
                for (dx, dy) in [(1.0, 0.0), (6.0, 2.0), (-9.0, 5.0), (2.0, -13.0), (31.0, 4.0)] {
                    let b = a + egui::vec2(dx, dy);
                    let ctx = h.ctx.clone();
                    let (shapes, cursor) = (h.output().shapes.clone(), h.output().platform_output.cursor_icon);
                    if !still(&ctx, &under, b) {
                        drawn += 1;
                        under = go(&mut h, b);
                        changed += usize::from(h.output().shapes != shapes);
                        continue;
                    }
                    saved += 1;
                    under = go(&mut h, b);
                    assert_eq!(h.output().platform_output.cursor_icon, cursor, "{tab:?} {a:?} vers {b:?}");
                    assert!(h.output().shapes == shapes, "{tab:?} {a:?} vers {b:?} : l'image change");
                }
            }
        }
        println!("{tab:?} : {saved} mouvements sans dessin, {drawn} avec dont {changed} changent l'image");
        assert!(changed > 0, "{tab:?}");
        assert!(saved * 100 >= least * (saved + drawn), "{tab:?} : {saved} sur {}", saved + drawn);
    }
}

#[test]
fn entree_ouvre_la_cellule_et_la_frappe_rapide_reste_entiere() {
    let d = tempfile::tempdir().unwrap();
    let p = sample(d.path());
    let mut h = harness(Some(&p));
    h.state_mut().show_table("main", "clients", None);
    settle(&mut h);
    let edited = |h: &H| h.state().db.as_ref().unwrap().browse.grid.edit.as_ref().map(|e| (e.row, e.text.clone()));
    for k in [Key::Enter, Key::F2] {
        cell(&mut h, "Grille donnees", 1, 120.0, false);
        h.key_press(k);
        h.step();
        settle(&mut h);
        assert_eq!(edited(&h), Some((1, "Client 2".into())), "{k:?}");
        h.key_press(Key::Escape);
        settle(&mut h);
        assert_eq!(edited(&h), None);
    }
    cell(&mut h, "Grille donnees", 2, 120.0, false);
    for c in ["Z", "o", "é"] {
        h.event(egui::Event::Text(c.into()));
    }
    h.step();
    settle(&mut h);
    assert_eq!(edited(&h), Some((2, "Zoé".into())));
    h.key_press(Key::Enter);
    settle(&mut h);
    button(&mut h, "Enregistrer");
    assert_eq!(query::<String>(&p, "SELECT nom FROM clients WHERE id=3"), "Zoé");
    ok(&h);
}

#[test]
fn barre_du_haut_sans_chevauchement() {
    let d = tempfile::tempdir().unwrap();
    let p = sample(d.path());
    let mut h = harness(Some(&p));
    h.state_mut().show_table("main", "clients", None);
    settle(&mut h);
    cell(&mut h, "Grille donnees", 1, 120.0, false);
    h.key_press(Key::Delete);
    settle(&mut h);
    for w in [820.0, 900.0, 1000.0, 1200.0, 1360.0] {
        h.set_size(egui::vec2(w, 600.0));
        settle(&mut h);
        let last = h.get_all_by_role_and_label(Role::Button, "Diagramme").next().unwrap().rect().right();
        let bar: Vec<_> = ["Enregistrer", "Annuler les modifications"].map(|l| h.get_all_by_role_and_label(Role::Button, l).next().unwrap().rect()).into();
        assert!(bar.iter().all(|r| r.left() >= last && r.right() <= w), "{w} : {last} {bar:?}");
    }
    shot(&mut h, "62-barre");
}
