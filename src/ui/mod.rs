pub mod browse;
pub mod cell;
pub mod diagram;
pub mod dialogs;
pub mod find;
pub mod form;
pub mod grid;
pub mod icons;
pub mod picture;
pub mod plot;
pub mod pragmas;
pub mod print;
pub mod project;
pub mod setup;
pub mod sqltab;
pub mod structure;
pub mod theme;
pub mod toolsui;

use crate::lang::{tr, trf};
use crate::db::engine::{Attached, Ctx, Engine, Job, KeySpec, OpenSpec, background, sniff};
use crate::db::schema::{Schema, Table};
use crate::db::{Res, count, human, thousands};
use dialogs::Dialog;
use egui::*;
use icons::Icon;
use print::What;
use project::Project;
use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub dark: bool,
    pub font: f32,
    pub recent: Vec<PathBuf>,
    pub cache_mb: u32,
    pub foreign_keys: bool,
    pub limit: u64,
    pub confirm_delete: bool,
    pub complete: bool,
    pub side: bool,
    pub history: Vec<String>,
    pub rev: u32,
    pub lang: String,
    pub ui_font: String,
    pub code_font: String,
    pub syntax: Option<[[[u8; 3]; 6]; 2]>,
    pub extensions: Vec<PathBuf>,
    pub check_updates: bool,
    pub update_url: String,
    pub trusted_schema: bool,
}
#[derive(PartialEq, Clone)]
struct Look {
    dark: bool,
    size: f32,
    ui_font: String,
    code_font: String,
    syntax: Option<[[[u8; 3]; 6]; 2]>,
}
impl Default for Settings {
    fn default() -> Self {
        Settings { dark: true, font: 14.0, recent: vec![], cache_mb: 16, foreign_keys: true, limit: 1_000_000, confirm_delete: true, complete: true, side: true, history: vec![], rev: 1, lang: String::new(), ui_font: String::new(), code_font: String::new(), syntax: None, extensions: vec![], check_updates: false, update_url: crate::update::URL.into(), trusted_schema: false }
    }
}
static CHOSEN: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
fn config_file() -> Option<PathBuf> {
    if let Some(p) = CHOSEN.get() {
        return Some(p.clone());
    }
    let base = std::env::var_os("GIGALITE_CONFIG").map(PathBuf::from).or_else(|| std::env::var_os("APPDATA").map(|a| PathBuf::from(a).join("GigaLite"))).or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config/gigalite")))?;
    Some(base.join("reglages.json"))
}
impl Settings {
    pub fn load() -> Self {
        Self::load_from(None)
    }
    pub fn load_from(p: Option<&Path>) -> Self {
        if let Some(p) = p {
            let _ = CHOSEN.set(p.to_path_buf());
        }
        config_file().and_then(|p| std::fs::read(p).ok()).and_then(|b| {
                let mut s: Settings = serde_json::from_slice(&b).ok()?;
                if !b.windows(5).any(|w| w == b"\"rev\"") && s.cache_mb == 256 {
                    s.cache_mb = 16;
                }
                s.rev = 1;
                s.history.retain(|h| !crate::db::sql::holds_key(h));
                Some(s)
            })
            .unwrap_or_default()
    }
    pub fn save(&self) {
        if let (Some(p), Ok(j)) = (config_file(), serde_json::to_vec_pretty(self)) {
            let _ = p.parent().map(std::fs::create_dir_all);
            let tmp = p.with_extension("tmp");
            let _ = std::fs::write(&tmp, j).and_then(|()| std::fs::rename(&tmp, &p));
        }
    }
    pub fn limit(&self) -> Option<u64> {
        (self.limit > 0).then_some(self.limit)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tab {
    Structure,
    Browse,
    Sql,
    Pragmas,
    Tools,
    Diagram,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    Cell,
    Plot,
    Log,
}

struct Toast {
    text: String,
    error: bool,
    at: Instant,
}
pub struct LogLine {
    pub sql: String,
    pub error: bool,
}
type Cmd = Box<dyn FnOnce(&mut App)>;
type Task = Box<dyn FnMut(&mut App) -> bool>;

pub struct Sh {
    pub settings: Settings,
    toasts: Vec<Toast>,
    pub log: Vec<LogLine>,
    cmds: Vec<Cmd>,
    tasks: Vec<Task>,
    pub dialogs: Vec<Box<dyn Dialog>>,
    pub temp: Option<tempfile::TempDir>,
    pub printed: Vec<PathBuf>,
    pub headless: bool,
}
impl Sh {
    pub fn ok(&mut self, t: impl Into<String>) {
        self.toasts.push(Toast { text: t.into(), error: false, at: Instant::now() });
    }
    pub fn err(&mut self, t: impl Into<String>) {
        let mut t = t.into();
        if t == crate::db::CANCELLED {
            t = tr(crate::db::CANCELLED).into();
        } else {
            self.log.push(LogLine { sql: trf!("Erreur : {t}", "Error: {t}"), error: true });
        }
        self.toasts.push(Toast { text: t, error: true, at: Instant::now() });
    }
    pub fn cmd(&mut self, f: impl FnOnce(&mut App) + 'static) {
        self.cmds.push(Box::new(f));
    }
    pub fn then<T: 'static>(&mut self, job: Job<T>, f: impl FnOnce(&mut App, Res<T>) + 'static) {
        let mut f = Some(f);
        self.tasks.push(Box::new(move |app| match job.poll() {
            Some(r) => {
                f.take().unwrap()(app, r);
                true
            }
            None => false,
        }));
    }
    pub fn open(&mut self, d: impl Dialog + 'static) {
        self.dialogs.push(Box::new(d));
    }
    pub fn log(&mut self, sql: impl Into<String>) {
        self.log.push(LogLine { sql: crate::db::sql::hide_keys(&sql.into()), error: false });
        if self.log.len() > 5000 {
            self.log.drain(..1000);
        }
    }
}

pub struct Db {
    pub engine: Arc<Engine>,
    pub schema: Arc<Schema>,
    pub path: Option<PathBuf>,
    pub browse: browse::Browse,
    pub sql: sqltab::SqlUi,
    pub structure: structure::StructUi,
    pub pragmas: pragmas::PragmaUi,
    pub tools: toolsui::ToolsUi,
    pub diagram: diagram::Diagram,
    pub cell: cell::CellEditor,
    pub plot: plot::PlotUi,
}

pub struct App {
    pub sh: Sh,
    pub db: Option<Db>,
    pub tab: Tab,
    pub side: Side,
    palette: Option<(String, usize)>,
    closing: bool,
    applied: Option<Look>,
    title: String,
    size: Option<(Instant, PathBuf, String)>,
    pending: Option<(PathBuf, Project)>,
    after: Vec<Cmd>,
}

impl App {
    pub fn new(_: &Context) -> App {
        let settings = Settings::load();
        crate::lang::choose(&settings.lang);
        App {
            sh: Sh { settings, toasts: vec![], log: vec![], cmds: vec![], tasks: vec![], dialogs: vec![], temp: None, printed: vec![], headless: false },
            db: None,
            tab: Tab::Structure,
            side: Side::Cell,
            palette: None,
            size: None,
            closing: false,
            applied: None,
            title: String::new(),
            pending: None,
            after: vec![],
        }
    }
    pub fn busy(&self) -> bool {
        !self.sh.tasks.is_empty() || !self.sh.cmds.is_empty() || self.db.as_ref().is_some_and(|d| !d.engine.active_jobs().is_empty())
    }
    pub fn last_error(&self) -> Option<&str> {
        self.sh.log.iter().rev().find(|l| l.error).map(|l| l.sql.as_str())
    }

    pub fn start(&mut self) {
        if self.sh.settings.check_updates && !self.sh.settings.update_url.is_empty() {
            self.check_update(true);
        }
    }
    pub fn check_update(&mut self, quiet: bool) {
        let u = self.sh.settings.update_url.trim().to_string();
        if u.is_empty() {
            return self.sh.open(dialogs::Message { title: tr("Mises à jour").into(), text: tr("Aucune adresse de mise à jour n'est réglée. Indiquez-la dans Préférences ▸ Système.").into() });
        }
        let job = background(tr("Recherche d'une mise à jour"), move |_| crate::update::check(&u));
        self.sh.then(job, move |app, r| match r {
            Ok(Some(r)) => app.sh.open(dialogs::Confirm::new(tr("Mise à jour disponible"), &trf!("GigaLite {} est disponible. Vous utilisez la version {}.\n{}", "GigaLite {} is available. You are using version {}.\n{}", r.version, env!("CARGO_PKG_VERSION"), r.page), tr("Ouvrir la page"), move |app| {
                if let Err(e) = open::that_detached(&r.page) {
                    app.sh.err(e.to_string());
                }
            }).neutral()),
            Ok(None) if !quiet => app.sh.ok(tr("Vous avez la dernière version")),
            Err(e) if !quiet => app.sh.err(e.0),
            _ => {}
        });
    }
    pub fn open_file(&mut self, p: &Path, readonly: bool) {
        self.pending = None;
        let ext = p.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
        match ext.as_str() {
            "glproj" | "sqbpro" => return self.open_project(p),
            "csv" | "tsv" | "txt" | "json" | "jsonl" | "ndjson" | "sql" if self.db.is_some() => return self.import_file(p.to_path_buf()),
            _ => {}
        }
        if !p.exists() {
            self.sh.settings.recent.retain(|r| r != p);
            return self.sh.err(trf!("Fichier introuvable : {}", "File not found: {}", p.display()));
        }
        let mut spec = self.spec(p);
        spec.readonly = readonly;
        if sniff(p) == Some(false) {
            self.sh.open(dialogs::KeyDialog::new(spec));
        } else {
            self.open_spec(spec);
        }
    }
    fn spec(&self, p: &Path) -> OpenSpec {
        let s = &self.sh.settings;
        OpenSpec { cache_mb: s.cache_mb, foreign_keys: s.foreign_keys, extensions: s.extensions.clone(), trusted: s.trusted_schema, ..OpenSpec::file(p) }
    }
    pub fn open_spec(&mut self, spec: OpenSpec) {
        self.guard(move |app| {
            let s = spec.clone();
            let job = background(tr("Ouverture de la base"), move |_| {
                let e = Engine::open(s)?;
                let sc = e.main(tr("Lecture du schéma"), |c, _| Schema::load(c)).wait()?;
                Ok((e, sc))
            });
            app.sh.then(job, move |app, r| match r {
                Ok((e, sc)) => app.opened(e, sc, spec.path),
                Err(e) => app.sh.err(trf!("Ouverture impossible : {e}", "Cannot open: {e}")),
            });
        });
    }
    fn opened(&mut self, engine: Arc<Engine>, schema: Schema, path: Option<PathBuf>) {
        if let Some(p) = &path {
            let r = &mut self.sh.settings.recent;
            r.retain(|x| x != p);
            r.insert(0, p.clone());
            r.truncate(12);
            self.sh.settings.save();
        }
        let schema = Arc::new(schema);
        let biggest = schema.tables.iter().find(|t| t.kind == crate::db::schema::Kind::Table && !t.name.starts_with("sqlite_")).map(|t| (t.db.clone(), t.name.clone()));
        let mut db = Db {
            engine,
            schema,
            path,
            browse: Default::default(),
            sql: Default::default(),
            structure: Default::default(),
            pragmas: Default::default(),
            tools: Default::default(),
            diagram: Default::default(),
            cell: Default::default(),
            plot: Default::default(),
        };
        let p = self.pending.take().filter(|p| db.path.as_ref() == Some(&p.0)).map(|p| p.1);
        let mut first = biggest;
        self.tab = Tab::Structure;
        if let Some(p) = p {
            p.prepare(&mut db.browse, &db.schema);
            first = p.table.clone().filter(|(d, t)| db.schema.table(d, t).is_some()).or(first);
            db.sql.set_tabs(p.requetes.iter().map(|t| (t.nom.clone(), t.sql.clone())).collect());
            db.sql.cur = p.requete_courante.min(db.sql.tabs.len().saturating_sub(1));
            db.plot.restore(p.graphique);
            self.tab = project::TABS.get(p.onglet).copied().unwrap_or(Tab::Structure);
        }
        if let Some((d, t)) = first {
            db.browse.open(&db.engine, &db.schema, &self.sh.settings, &d, &t, None);
        }
        self.db = Some(db);
        self.sh.cmds.append(&mut self.after);
    }
    pub fn command_line(&mut self, c: crate::cli::Cli) {
        let crate::cli::Cli { file, sql, csv, table, readonly, .. } = c;
        if let Some(t) = table.clone().filter(|_| csv.is_empty()) {
            self.after.push(Box::new(move |a| {
                let d = a.db.as_ref().and_then(|d| d.schema.tables.iter().find(|x| x.name.eq_ignore_ascii_case(&t)).map(|x| (x.db.clone(), x.name.clone())));
                match d {
                    Some((d, t)) => a.show_table(&d, &t, None),
                    None => a.sh.err(trf!("La table « {} » n'existe pas", "Table “{}” does not exist", t)),
                }
            }));
        }
        for p in csv {
            let t = table.clone();
            self.after.push(Box::new(move |a| match dialogs::CsvDialog::new(p) {
                Ok(mut d) => {
                    if let Some(t) = t {
                        d.target(t);
                    }
                    a.sh.open(d);
                }
                Err(e) => a.sh.err(e.0),
            }));
        }
        for p in sql {
            self.after.push(Box::new(move |a| {
                let Some(db) = &a.db else { return };
                let job = db.engine.main(tr("Import SQL"), move |c, x| crate::db::io::run_file(c, x, &p));
                a.sh.then(job, |a, r| {
                    match r {
                        Ok(n) => a.sh.ok(trf!("{} instructions exécutées et enregistrées", "{} statements executed and saved", thousands(n))),
                        Err(e) => a.sh.err(e.0),
                    }
                    a.reload(true);
                });
            }));
        }
        match file {
            Some(f) if f.extension().is_some_and(|e| ["csv", "tsv"].iter().any(|x| e.eq_ignore_ascii_case(x))) => {
                self.after.push(Box::new(move |a| a.import_file(f)));
                self.open_spec(OpenSpec::memory());
            }
            Some(f) => self.open_file(&f, readonly),
            None if !self.after.is_empty() => self.open_spec(OpenSpec::memory()),
            None => {}
        }
    }
    pub fn guard(&mut self, f: impl FnOnce(&mut App) + 'static) {
        if self.db.as_ref().is_some_and(|d| d.engine.dirty()) {
            self.sh.open(dialogs::Unsaved { then: Some(Box::new(f)) });
        } else {
            f(self);
        }
    }
    pub fn close_db(&mut self) {
        self.guard(|app| app.db = None);
    }
    pub fn new_db(&mut self) {
        if let Some(p) = rfd::FileDialog::new().set_title(tr("Nouvelle base de données")).set_file_name("nouvelle.db").add_filter(tr("Base SQLite"), &["db", "sqlite", "sqlite3", "db3"]).save_file() {
            if p.exists() {
                return self.sh.err(tr("Ce fichier existe déjà : choisissez un autre nom, ou ouvrez-le"));
            }
            let mut s = self.spec(&p);
            s.create = true;
            self.open_spec(s);
        }
    }
    pub fn pick_open(&mut self, readonly: bool) {
        let d = rfd::FileDialog::new().set_title(tr("Ouvrir une base")).add_filter(tr("Bases et projets"), &["db", "sqlite", "sqlite3", "db3", "s3db", "sl3", "glproj", "sqbpro"]).add_filter(tr("Tous les fichiers"), &["*"]);
        if let Some(p) = d.pick_file() {
            self.open_file(&p, readonly);
        }
    }

    fn save_project(&mut self) {
        if self.db.as_ref().is_some_and(|d| d.path.is_none()) {
            return self.sh.err(tr("Une base en mémoire ne peut pas être rattachée à un projet"));
        }
        let Some(p) = rfd::FileDialog::new().set_title(tr("Enregistrer le projet")).set_file_name("projet.glproj").add_filter(tr("Projet GigaLite"), &["glproj"]).save_file() else { return };
        self.write_project(&p);
    }
    pub fn write_project(&mut self, p: &Path) {
        let tab = self.tab;
        let Some(db) = &mut self.db else { return };
        let j = Project::capture(db, tab);
        match serde_json::to_vec_pretty(&j).map_err(crate::db::Error::from).and_then(|b| Ok(std::fs::write(p, b)?)) {
            Ok(()) => self.sh.ok(tr("Projet enregistré (les clés de chiffrement n'y figurent pas)")),
            Err(e) => self.sh.err(e.0),
        }
    }
    fn open_project(&mut self, p: &Path) {
        let j = match std::fs::read(p).map_err(crate::db::Error::from).and_then(|b| Project::parse(&String::from_utf8_lossy(&b))) {
            Ok(j) => j,
            Err(e) => return self.sh.err(e.0),
        };
        let here = p.parent().unwrap_or(Path::new("")).to_path_buf();
        let far: Vec<String> = std::iter::once(&j.base).chain(j.attachees.iter().map(|a| &a.chemin)).map(|x| here.join(x).to_string_lossy().to_string()).filter(|x| project::remote(x, &p.to_string_lossy())).collect();
        if far.is_empty() {
            return self.load_project(p, j);
        }
        let q = p.to_path_buf();
        self.sh.open(dialogs::Confirm::new(
            tr("Projet lié à un autre ordinateur"),
            &trf!("Ce projet veut ouvrir des fichiers sur le réseau :\n{}\n\nS'y connecter peut révéler votre identifiant Windows à cet ordinateur. Continuez seulement si vous connaissez cette adresse.", "This project wants to open files on the network:\n{}\n\nConnecting may reveal your Windows credentials to that computer. Continue only if you know this address.", far.join("\n")),
            tr("Se connecter"),
            move |app| app.load_project(&q, j),
        ));
    }
    fn load_project(&mut self, p: &Path, j: Project) {
        let base = p.parent().unwrap_or(Path::new("")).join(&j.base);
        if !base.is_file() {
            return self.sh.err(trf!("La base du projet est introuvable : {}", "The project's database was not found: {}", base.display()));
        }
        let mut spec = self.spec(&base);
        spec.attached = j.attached();
        for a in &mut spec.attached {
            if a.path != ":memory:" {
                a.path = p.parent().unwrap_or(Path::new("")).join(&a.path).to_string_lossy().into();
            }
        }
        spec.attached.retain(|a| {
            let ok = a.path == ":memory:" || Path::new(&a.path).is_file();
            if !ok {
                self.sh.err(trf!("Base attachée introuvable : {}", "Attached database not found: {}", a.path));
            }
            ok
        });
        self.pending = Some((base.clone(), j));
        if sniff(&base) == Some(false) {
            self.sh.open(dialogs::KeyDialog::new(spec));
        } else {
            self.open_spec(spec);
        }
    }

    pub fn write<T: Send + 'static>(&mut self, title: &str, sql: Option<String>, f: impl FnOnce(&mut Connection, &Ctx) -> Res<T> + Send + 'static, done: impl FnOnce(&mut App, T) + 'static) {
        let Some(db) = &self.db else { return };
        if db.engine.spec().readonly {
            return self.sh.err(tr("La base est ouverte en lecture seule"));
        }
        let job = db.engine.write(title, f);
        self.sh.then(job, move |app, r| match r {
            Ok(v) => {
                if let Some(s) = sql {
                    app.sh.log(s);
                }
                done(app, v);
            }
            Err(e) => app.sh.err(e.0),
        });
    }
    pub fn ddl(&mut self, title: &str, sql: String) {
        let s = sql.clone();
        self.write(title, Some(sql), move |c, _| crate::db::engine::execute(c, &s), |app, ()| app.reload(true));
    }
    pub fn reload(&mut self, data: bool) {
        let Some(db) = &self.db else { return };
        let job = db.engine.main(tr("Lecture du schéma"), |c, _| Schema::load(c));
        self.sh.then(job, move |app, r| {
            let App { db, sh, .. } = app;
            let Some(db) = db else { return };
            match r {
                Ok(s) => {
                    let spec = db.engine.spec();
                    let mut at = spec.attached.clone();
                    at.retain(|a| s.databases.iter().any(|d| d.0.eq_ignore_ascii_case(&a.name)));
                    for (n, f) in s.databases.iter().filter(|d| d.0 != "main" && d.0 != "temp") {
                        if !at.iter().any(|a| a.name.eq_ignore_ascii_case(n)) {
                            at.push(Attached { path: f.clone(), name: n.clone(), key: None });
                        }
                    }
                    if at.len() != spec.attached.len() {
                        db.engine.update_spec(|x| x.attached = at);
                    }
                    db.schema = Arc::new(s);
                    db.structure.dirty = true;
                    db.browse.schema_changed(&db.engine, &db.schema, &sh.settings, data);
                    db.diagram.stale = true;
                    db.pragmas.loaded = false;
                    db.sql.words.clear();
                }
                Err(e) => sh.err(e.0),
            }
        });
    }
    pub fn commit(&mut self) {
        let Some(db) = &self.db else { return };
        let job = db.engine.commit();
        self.sh.then(job, |app, r| match r {
            Ok(()) => {
                app.sh.log("COMMIT");
                app.sh.ok(tr("Modifications enregistrées"));
                if let Some(db) = &mut app.db {
                    db.browse.undo.clear();
                    db.browse.resume(&db.engine, &db.schema, &app.sh.settings);
                }
            }
            Err(e) => app.sh.err(trf!("Enregistrement impossible : {e}", "Cannot save: {e}")),
        });
    }
    pub fn rollback(&mut self) {
        let Some(db) = &self.db else { return };
        let job = db.engine.rollback();
        self.sh.then(job, |app, r| match r {
            Ok(()) => {
                app.sh.log("ROLLBACK");
                app.sh.ok(tr("Modifications annulées"));
                if let Some(db) = &mut app.db {
                    db.browse.undo.clear();
                }
                app.reload(true);
            }
            Err(e) => app.sh.err(e.0),
        });
    }

    pub fn import_file(&mut self, p: PathBuf) {
        let ext = p.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
        match ext.as_str() {
            "sql" => self.import_sql(p),
            "json" | "jsonl" | "ndjson" => {
                let t = p.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
                self.write(
                    tr("Import JSON"),
                    None,
                    move |c, x| crate::db::io::import_json(c, x, &p, &t),
                    |app, n| {
                        app.sh.ok(count(n, tr("ligne importée")));
                        app.reload(true);
                    },
                );
            }
            _ => match dialogs::CsvDialog::new(p) {
                Ok(d) => self.sh.open(d),
                Err(e) => self.sh.err(e.0),
            },
        }
    }
    pub fn import_sql(&mut self, p: PathBuf) {
        self.write(
            tr("Import SQL"),
            None,
            move |c, x| crate::db::io::import_sql(c, x, &p),
            |app, n| {
                app.sh.ok(trf!("{} instructions exécutées, à enregistrer", "{} statements executed, not saved yet", thousands(n)));
                app.reload(true);
            },
        );
    }
    pub fn detach(&mut self, name: &str) {
        let Some(db) = &self.db else { return };
        if db.engine.dirty() {
            return self.sh.err(tr("Enregistrez ou annulez d'abord les modifications en attente"));
        }
        db.engine.quiesce();
        let sql = format!("DETACH {}", crate::db::qid(name));
        let job = db.engine.main(tr("Détachement"), move |c, _| Ok(c.execute_batch(&sql)?));
        self.sh.then(job, |app, r| {
            if let Err(e) = r {
                app.sh.err(e.0);
            }
            app.reload(true);
        });
    }
    pub fn show_table(&mut self, d: &str, t: &str, rowid: Option<i64>) {
        if let Some(db) = &mut self.db {
            db.browse.open(&db.engine, &db.schema, &self.sh.settings, d, t, rowid);
            self.tab = Tab::Browse;
        }
    }

    fn menu(&mut self, ui: &mut Ui) {
        let open = self.db.is_some();
        MenuBar::new().ui(ui, |ui| {
            ui.menu_button(tr("Fichier"), |ui| {
                if ui.button(tr("Nouvelle base…")).clicked() {
                    self.new_db();
                }
                if ui.button(tr("Nouvelle base en mémoire")).clicked() {
                    let mut s = OpenSpec::memory();
                    s.foreign_keys = self.sh.settings.foreign_keys;
                    self.open_spec(s);
                }
                if ui.add(Button::new(tr("Ouvrir…")).shortcut_text("Ctrl+O")).clicked() {
                    self.pick_open(false);
                }
                if ui.button(tr("Ouvrir en lecture seule…")).clicked() {
                    self.pick_open(true);
                }
                ui.menu_button(tr("Bases récentes"), |ui| {
                    let r = self.sh.settings.recent.clone();
                    if r.is_empty() {
                        ui.weak(tr("Aucune"));
                    }
                    for p in r {
                        if ui.button(p.display().to_string()).clicked() {
                            self.open_file(&p, false);
                        }
                    }
                });
                ui.add_enabled_ui(open, |ui| {
                    if ui.button(tr("Attacher une base…")).clicked() {
                        self.pick_attach();
                    }
                    ui.separator();
                    if ui.button(tr("Enregistrer le projet…")).clicked() {
                        self.save_project();
                    }
                    ui.separator();
                    ui.menu_button(tr("Importer"), |ui| {
                        for (l, e) in [(tr("CSV / texte…"), &["csv", "tsv", "txt"][..]), (tr("JSON / JSON Lines…"), &["json", "jsonl", "ndjson"]), (tr("Script SQL…"), &["sql"])] {
                            if ui.button(l).clicked() {
                                for p in rfd::FileDialog::new().set_title(tr("Importer")).add_filter(tr("Fichiers"), e).pick_files().unwrap_or_default() {
                                    self.import_file(p);
                                }
                            }
                        }
                    });
                    ui.menu_button(tr("Exporter"), |ui| {
                        if ui.button(tr("Tables (CSV, JSON, Excel…)…")).clicked() {
                            self.export_tables(vec![]);
                        }
                        if ui.button(tr("Base entière en SQL…")).clicked() {
                            if let Some(db) = &self.db {
                                self.sh.open(dialogs::DumpDialog::new(&db.schema));
                            }
                        }
                    });
                    ui.menu_button(tr("Imprimer"), |ui| {
                        for (l, w) in [(tr("Données affichées…"), What::Data), (tr("Résultat SQL…"), What::Result), (tr("Script SQL…"), What::Script), (tr("Structure de la base…"), What::Structure), (tr("Diagramme…"), What::Diagram)] {
                            if ui.button(l).clicked() {
                                print::start(self, w);
                            }
                        }
                    });
                    ui.separator();
                    if ui.button(tr("Fermer la base")).clicked() {
                        self.close_db();
                    }
                });
                if ui.button(tr("Quitter")).clicked() {
                    ui.ctx().send_viewport_cmd(ViewportCommand::Close);
                }
            });
            ui.menu_button(tr("Édition"), |ui| {
                ui.add_enabled_ui(open, |ui| {
                    if ui.add(Button::new(tr("Annuler la dernière cellule modifiée")).shortcut_text("Ctrl+Z")).clicked() {
                        browse::undo(self);
                    }
                    for (l, k) in [(tr("Créer une table…"), 0), (tr("Créer un index…"), 1), (tr("Créer une vue…"), 2), (tr("Créer un déclencheur…"), 3)] {
                        if ui.button(l).clicked() {
                            self.create(k);
                        }
                    }
                });
                ui.separator();
                if ui.button(tr("Préférences…")).clicked() {
                    self.sh.open(dialogs::Prefs::default());
                }
            });
            ui.menu_button(tr("Affichage"), |ui| {
                ui.checkbox(&mut self.sh.settings.side, tr("Panneau latéral"));
                if ui.checkbox(&mut self.sh.settings.dark, tr("Thème sombre")).changed() {
                    self.sh.settings.save();
                }
                if ui.add(Button::new(tr("Palette de commandes…")).shortcut_text("Ctrl+P")).clicked() {
                    self.palette = Some(Default::default());
                }
            });
            ui.menu_button(tr("Outils"), |ui| {
                ui.add_enabled_ui(open, |ui| {
                    for (l, p) in [(tr("Vérifier l'intégrité"), "integrity_check"), (tr("Vérification rapide"), "quick_check"), (tr("Vérifier les clés étrangères"), "foreign_key_check"), (tr("Optimiser les statistiques"), "optimize")] {
                        if ui.button(l).clicked() {
                            self.check(l, p);
                        }
                    }
                    if ui.button(tr("Analyser (ANALYZE)")).clicked() {
                        self.write("ANALYZE", Some("ANALYZE".into()), |c, _| Ok(c.execute_batch("ANALYZE")?), |app, ()| {
                            app.sh.ok(tr("Statistiques à jour"));
                            app.reload(false);
                        });
                    }
                    if ui.button(tr("Compacter la base (VACUUM)")).clicked() {
                        self.vacuum();
                    }
                    ui.separator();
                    if ui.button(tr("Copie de sauvegarde à chaud…")).clicked() {
                        self.backup();
                    }
                    if ui.button(tr("Chiffrement…")).clicked() {
                        if let Some(db) = &self.db {
                            self.sh.open(dialogs::CryptDialog::new(db.engine.spec().key.is_some()));
                        }
                    }
                    if ui.button(tr("Charger une extension…")).clicked() {
                        self.sh.open(dialogs::Confirm::new(tr("Charger une extension"), tr("Une extension est du code natif : elle a tous les droits de cette application. N'en chargez que de source sûre."), tr("Choisir le fichier…"), |app| app.load_extension()).neutral());
                    }
                });
            });
            ui.menu_button(tr("Aide"), |ui| {
                if ui.button(tr("Raccourcis et filtres")).clicked() {
                    self.sh.open(dialogs::Help);
                }
                if ui.button(tr("Rechercher une mise à jour…")).clicked() {
                    self.check_update(false);
                }
                if ui.button(tr("À propos")).clicked() {
                    self.sh.open(dialogs::Message { title: "GigaLite".into(), text: trf!("Version {}\nSQLite {} · SQLCipher\nInterface egui, moteur Rust.\n\nClone indépendant, sans lien avec le projet DB Browser for SQLite.", "Version {}\nSQLite {} · SQLCipher\negui interface, Rust engine.\n\nIndependent clone, not affiliated with the DB Browser for SQLite project.", env!("CARGO_PKG_VERSION"), rusqlite::version()) });
                }
            });
        });
    }
    pub fn create(&mut self, k: usize) {
        let Some(db) = &self.db else { return };
        match k {
            0 => self.sh.open(dialogs::TableDialog::create(&db.schema)),
            1 => self.sh.open(dialogs::IndexDialog::new(&db.schema, db.browse.table.clone(), vec![])),
            2 => self.sh.open(dialogs::SqlObject::view("SELECT ")),
            _ => self.sh.open(dialogs::SqlObject::trigger(db.browse.table.as_ref().map(|t| t.1.as_str()))),
        }
    }
    fn pick_attach(&mut self) {
        let Some(p) = rfd::FileDialog::new().set_title(tr("Attacher une base")).pick_file() else { return };
        self.sh.open(dialogs::AttachDialog::new(p));
    }
    pub fn attach(&mut self, a: Attached) {
        let Some(db) = &self.db else { return };
        if db.engine.dirty() {
            return self.sh.err(tr("Enregistrez ou annulez d'abord les modifications en attente"));
        }
        let b = a.clone();
        let job = db.engine.main(tr("Attachement"), move |c, _| crate::db::engine::attach(c, &b));
        self.sh.then(job, move |app, r| match r {
            Ok(()) => {
                app.sh.ok(trf!("Base « {} » attachée", "Database “{}” attached", a.name));
                if let Some(db) = &app.db {
                    db.engine.update_spec(|s| s.attached.push(a));
                }
                app.reload(false);
            }
            Err(e) => app.sh.err(e.0),
        });
    }
    pub fn check(&mut self, title: &str, pragma: &'static str) {
        let Some(db) = &self.db else { return };
        let job = if pragma == "optimize" { db.engine.main(title, move |c, _| crate::db::tools::check(c, pragma)) } else { db.engine.read(title, move |c, _| crate::db::tools::check(c, pragma)) };
        let title = title.to_string();
        self.sh.then(job, move |app, r| match r {
            Ok(v) if v.is_empty() || v == ["ok"] => app.sh.ok(trf!("{title} : aucun problème", "{title}: no problems")),
            Ok(v) => app.sh.open(dialogs::Message { title, text: v.join("\n") }),
            Err(e) => app.sh.err(e.0),
        });
    }
    pub fn vacuum(&mut self) {
        let Some(db) = &self.db else { return };
        if db.engine.dirty() {
            return self.sh.err(tr("Enregistrez ou annulez d'abord les modifications en attente"));
        }
        db.engine.quiesce();
        let size = |p: &Option<PathBuf>| p.as_ref().and_then(|p| std::fs::metadata(p).ok()).map_or(0, |m| m.len());
        let (p, before) = (db.path.clone(), size(&db.path));
        let job = db.engine.main(tr("Compactage (VACUUM)"), |c, _| Ok(c.execute_batch("VACUUM")?));
        self.sh.then(job, move |app, r| {
            match r {
                Ok(()) => app.sh.ok(trf!("Base compactée : {} → {}", "Database compacted: {} → {}", human(before), human(size(&p)))),
                Err(e) => app.sh.err(e.0),
            }
            app.reload(true);
        });
    }
    fn backup(&mut self) {
        let Some(db) = &self.db else { return };
        let Some(p) = rfd::FileDialog::new().set_title(tr("Copie de sauvegarde")).set_file_name("sauvegarde.db").save_file() else { return };
        if Some(&p) == db.path.as_ref() {
            return self.sh.err(tr("La copie ne peut pas remplacer la base ouverte"));
        }
        let key = db.engine.spec().key;
        let job = db.engine.read(tr("Copie de sauvegarde"), move |c, x| crate::db::tools::backup(c, x, &p, key.as_ref()));
        self.sh.then(job, |app, r| match r {
            Ok(()) => app.sh.ok(tr("Copie de sauvegarde terminée")),
            Err(e) => app.sh.err(e.0),
        });
    }
    fn load_extension(&mut self) {
        let Some(db) = &self.db else { return };
        let Some(p) = rfd::FileDialog::new().add_filter("Extension", &["dll", "so", "dylib"]).pick_file() else { return };
        let q = p.clone();
        let job = db.engine.main(tr("Chargement de l'extension"), move |c, _| crate::db::engine::load_extension(c, &q));
        self.sh.then(job, move |app, r| match r {
            Ok(()) => {
                if let Some(db) = &app.db {
                    db.engine.update_spec(|s| s.extensions.push(p));
                }
                app.sh.ok(tr("Extension chargée"));
            }
            Err(e) => app.sh.err(e.0),
        });
    }
    pub fn export_tables(&mut self, preset: Vec<Table>) {
        if let Some(db) = &self.db {
            self.sh.open(dialogs::ExportDialog::tables(&db.schema, preset));
        }
    }
    pub fn encrypt(&mut self, key: Option<KeySpec>, in_place: bool) {
        let Some(db) = &self.db else { return };
        if db.engine.dirty() {
            return self.sh.err(tr("Enregistrez ou annulez d'abord les modifications en attente"));
        }
        if in_place {
            let Some(k) = key else { return };
            db.engine.quiesce();
            let sql = format!("PRAGMA rekey={}", k.literal());
            let job = db.engine.main(tr("Changement de clé"), move |c, _| Ok(c.execute_batch(&sql)?));
            return self.sh.then(job, move |app, r| match r {
                Ok(()) => {
                    if let Some(db) = &app.db {
                        db.engine.update_spec(|s| s.key = Some(k));
                    }
                    app.sh.ok(tr("Clé changée"));
                }
                Err(e) => app.sh.err(e.0),
            });
        }
        let Some(p) = rfd::FileDialog::new().set_title(tr("Copie de la base")).set_file_name(if key.is_some() { "base-chiffree.db" } else { "base-en-clair.db" }).save_file() else { return };
        let job = db.engine.main(tr("Copie chiffrée"), move |c, _| crate::db::tools::export_encrypted(c, &p, key.as_ref()));
        self.sh.then(job, |app, r| match r {
            Ok(()) => app.sh.ok(tr("Copie terminée ; la base d'origine n'a pas été modifiée")),
            Err(e) => app.sh.err(e.0),
        });
    }

    fn toolbar(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            for (k, (t, i, l)) in [(Tab::Structure, Icon::Tree, "Structure"), (Tab::Browse, Icon::Table, tr("Données")), (Tab::Sql, Icon::Terminal, "SQL"), (Tab::Pragmas, Icon::Sliders, "Pragmas"), (Tab::Tools, Icon::Chart, tr("Analyse")), (Tab::Diagram, Icon::Graph, tr("Diagramme"))].into_iter().enumerate() {
                let r = ui.add_enabled(self.db.is_some(), Button::selectable(self.tab == t, (i.atom(), l)).min_size(vec2(72.0, 30.0))).on_hover_text(format!("Ctrl+{}", k + 1));
                if self.tab == t && self.db.is_some() {
                    let b = r.rect;
                    ui.painter().rect_filled(Rect::from_min_max(pos2(b.left() + 6.0, b.bottom() - 2.0), pos2(b.right() - 6.0, b.bottom())), 1.0, theme::cur().accent);
                }
                if r.clicked() {
                    self.tab = t;
                }
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let dirty = self.db.as_ref().is_some_and(|d| d.engine.dirty());
                let (room, font) = (ui.available_width(), TextStyle::Button.resolve(ui.style()));
                let wide = |t: &str| ui.painter().layout_no_wrap(t.to_owned(), font.clone(), Color32::WHITE).size().x + 44.0;
                let (undo, note) = (wide(tr("Annuler les modifications")), wide(tr("Modifications non enregistrées")));
                let both = undo + wide(tr("Enregistrer"));
                let back = if room > both { ui.add_enabled(dirty, icons::button(Icon::Undo, tr("Annuler les modifications"))) } else { icons::only(ui, dirty, false, Icon::Undo, tr("Annuler les modifications"), "") };
                if back.clicked() {
                    self.sh.open(dialogs::Confirm::new(tr("Annuler les modifications"), tr("Toutes les modifications non enregistrées seront perdues."), tr("Tout annuler"), App::rollback));
                }
                let save = (Icon::Save.atom(), tr("Enregistrer"));
                let r = if dirty { theme::primary(ui, true, save) } else { ui.add_enabled(false, Button::new(save)) };
                if r.on_hover_text(tr("Écrire les modifications dans la base (Ctrl+S)")).clicked() {
                    self.commit();
                }
                if dirty && room > both + note {
                    ui.colored_label(theme::warn(), tr("Modifications non enregistrées"));
                }
            });
        });
    }

    fn status(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            let Some(db) = &self.db else {
                ui.weak(tr("Aucune base ouverte"));
                return;
            };
            let name = db.path.as_ref().map_or(tr("Base en mémoire").into(), |p| p.display().to_string());
            if self.size.as_ref().is_none_or(|s| s.0.elapsed().as_millis() > 500 || Some(&s.1) != db.path.as_ref()) {
                self.size = db.path.clone().map(|p| (Instant::now(), p.clone(), std::fs::metadata(&p).map_or(String::new(), |m| human(m.len()))));
            }
            let size = self.size.as_ref().map_or("", |s| &s.2);
            let spec = db.engine.spec();
            Icon::Database.show(ui, 14.0, theme::cur().muted);
            ui.add(Label::new(RichText::new(name).small()).truncate()).on_hover_text(tr("Fichier ouvert"));
            ui.weak(size);
            if spec.readonly {
                theme::note(ui, Icon::Lock, theme::warn(), tr("Lecture seule"));
            }
            if spec.key.is_some() {
                theme::note(ui, Icon::Key, theme::ok(), tr("Chiffrée"));
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                for j in db.engine.active_jobs().iter().filter(|j| !j.quiet && j.started.elapsed().as_millis() > 250) {
                    if ui.small_button(tr("Arrêter")).clicked() {
                        j.cancel();
                    }
                    let m = j.message();
                    let t = format!("{}{}{} · {:.0} s", j.title, if m.is_empty() { "" } else { " — " }, m, j.started.elapsed().as_secs_f32());
                    match j.fraction() {
                        Some(f) => {
                            ui.add(ProgressBar::new(f).desired_width(120.0).show_percentage());
                        }
                        None => {
                            ui.spinner();
                        }
                    }
                    ui.small(t);
                    ui.ctx().request_repaint_after_secs(0.15);
                }
            });
        });
    }

    fn welcome(&mut self, ui: &mut Ui) {
        ui.vertical_centered(|ui| {
            ui.add_space(ui.available_height() * 0.16);
            Icon::Database.show(ui, 56.0, theme::cur().accent);
            ui.add_space(8.0);
            ui.label(RichText::new("GigaLite").size(34.0).strong());
            ui.weak(tr("Explorer et modifier des bases SQLite, même de plusieurs Go"));
            ui.add_space(18.0);
            ui.horizontal(|ui| {
                ui.add_space((ui.available_width() - 296.0).max(0.0) / 2.0);
                ui.spacing_mut().button_padding = vec2(14.0, 8.0);
                if theme::primary(ui, true, (Icon::Folder.atom(), tr("Ouvrir une base…"))).on_hover_text("Ctrl+O").clicked() {
                    self.pick_open(false);
                }
                if ui.add(icons::button(Icon::Plus, tr("Nouvelle base…"))).clicked() {
                    self.new_db();
                }
            });
            ui.add_space(8.0);
            ui.weak(tr("ou déposez un fichier ici"));
            ui.add_space(22.0);
            let r = self.sh.settings.recent.clone();
            if !r.is_empty() {
                ui.strong(tr("Récentes"));
                ui.add_space(4.0);
                for p in r.iter().take(8) {
                    let name = p.file_name().unwrap_or_default().to_string_lossy().to_string();
                    let dir = p.parent().map(|d| d.display().to_string()).unwrap_or_default();
                    let dir: String = if dir.chars().count() > 48 { "…".to_string() + &dir.chars().skip(dir.chars().count() - 47).collect::<String>() } else { dir };
                    let w = ui.available_width().min(560.0);
                    let b = Button::new((Icon::Database.atom(), name, Atom::grow(), RichText::new(dir).weak().small())).min_size(vec2(w, 30.0));
                    if ui.add(b).on_hover_text(p.display().to_string()).clicked() {
                        self.open_file(p, false);
                    }
                }
            }
        });
    }

    fn side_panel(&mut self, ui: &mut Ui) {
        let tab = self.tab;
        let App { sh, db, side, .. } = self;
        let Some(db) = db else { return };
        ui.horizontal(|ui| {
            for (s, i, l) in [(Side::Cell, Icon::Edit, tr("Cellule")), (Side::Plot, Icon::Chart, tr("Graphique")), (Side::Log, Icon::Clock, tr("Journal"))] {
                ui.selectable_value(side, s, (i.atom(), l));
            }
        });
        ui.separator();
        match side {
            Side::Cell => cell::ui(ui, db, sh, tab),
            Side::Plot => plot::ui(ui, db, sh, tab),
            Side::Log => {
                ui.horizontal(|ui| {
                    if ui.add(icons::button(Icon::Copy, tr("Copier"))).clicked() {
                        ui.ctx().copy_text(sh.log.iter().map(|l| format!("{};\n", l.sql)).collect());
                    }
                    if ui.add(icons::button(Icon::Trash, tr("Effacer"))).clicked() {
                        sh.log.clear();
                    }
                });
                let h = ui.text_style_height(&TextStyle::Monospace);
                ScrollArea::both().auto_shrink(false).stick_to_bottom(true).show_rows(ui, h, sh.log.len(), |ui, r| {
                    for l in &sh.log[r] {
                        let t = RichText::new(l.sql.replace('\n', " ").chars().take(400).collect::<String>()).monospace();
                        ui.add(Label::new(if l.error { t.color(theme::bad()) } else { t }).extend()).on_hover_text(&l.sql);
                    }
                });
            }
        }
    }

    fn shortcuts(&mut self, ctx: &Context) {
        let cmd = |k| ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, k));
        if cmd(Key::O) {
            self.pick_open(false);
        }
        if self.db.is_none() || !self.sh.dialogs.is_empty() {
            return;
        }
        if cmd(Key::S) {
            if self.db.as_ref().is_some_and(|d| d.engine.dirty()) {
                self.commit();
            }
        }
        if cmd(Key::P) {
            self.palette = if self.palette.is_some() { None } else { Some(Default::default()) };
        }
        for (k, t) in [(Key::Num1, Tab::Structure), (Key::Num2, Tab::Browse), (Key::Num3, Tab::Sql), (Key::Num4, Tab::Pragmas), (Key::Num5, Tab::Tools), (Key::Num6, Tab::Diagram)] {
            if cmd(k) {
                self.tab = t;
            }
        }
        if self.tab == Tab::Browse && !ctx.text_edit_focused() && cmd(Key::Z) {
            browse::undo(self);
        }
    }

    fn palette_ui(&mut self, ctx: &Context) {
        let Some((mut q, mut sel)) = self.palette.take() else { return };
        type Item = (String, &'static str, Box<dyn FnOnce(&mut App)>);
        let mut items: Vec<Item> = vec![];
        if let Some(db) = &self.db {
            for t in db.schema.tables.iter() {
                let (d, n) = (t.db.clone(), t.name.clone());
                items.push((if d == "main" { n.clone() } else { format!("{d}.{n}") }, "Table", Box::new(move |a| a.show_table(&d, &n, None))));
            }
        }
        for (l, t) in [(tr("Aller à : Structure"), Tab::Structure), (tr("Aller à : Données"), Tab::Browse), (tr("Aller à : SQL"), Tab::Sql), (tr("Aller à : Pragmas"), Tab::Pragmas), (tr("Aller à : Analyse"), Tab::Tools), (tr("Aller à : Diagramme"), Tab::Diagram)] {
            items.push((l.into(), "Onglet", Box::new(move |a| a.tab = t)));
        }
        items.push((tr("Enregistrer les modifications").into(), "Action", Box::new(App::commit)));
        items.push((tr("Créer une table").into(), "Action", Box::new(|a| a.create(0))));
        items.push((tr("Créer un index").into(), "Action", Box::new(|a| a.create(1))));
        items.push((tr("Compacter la base (VACUUM)").into(), "Action", Box::new(App::vacuum)));
        items.push((tr("Vérifier l'intégrité").into(), "Action", Box::new(|a| a.check(tr("Vérifier l'intégrité"), "integrity_check"))));
        items.push((tr("Basculer thème clair / sombre").into(), "Action", Box::new(|a| a.sh.settings.dark ^= true)));
        let low = q.to_lowercase();
        items.retain(|i| low.split_whitespace().all(|w| i.0.to_lowercase().contains(w)));
        items.sort_by_key(|i| !i.0.to_lowercase().starts_with(&low));
        items.truncate(200);
        let (up, down, enter) = ctx.input_mut(|i| (i.consume_key(Modifiers::NONE, Key::ArrowUp), i.consume_key(Modifiers::NONE, Key::ArrowDown), i.consume_key(Modifiers::NONE, Key::Enter)));
        sel = (sel + usize::from(down)).saturating_sub(usize::from(up)).min(items.len().saturating_sub(1));
        let mut pick = enter.then_some(sel);
        let m = Modal::new(Id::unique("palette")).show(ctx, |ui| {
            ui.set_width(520.0);
            let r = ui.add(TextEdit::singleline(&mut q).hint_text(tr("Table ou commande…")).desired_width(f32::INFINITY));
            r.request_focus();
            if r.changed() {
                sel = 0;
            }
            if items.is_empty() {
                ui.weak(tr("Aucun résultat. Essayez un autre mot."));
            }
            ScrollArea::vertical().max_height(380.0).show(ui, |ui| {
                for (i, it) in items.iter().enumerate() {
                    ui.horizontal(|ui| {
                        let ic = match it.1 {
                            "Table" => Icon::Table,
                            "Onglet" => Icon::Columns,
                            _ => Icon::Terminal,
                        };
                        let r = ui.add(Button::selectable(i == sel, (ic.atom(), it.0.as_str())));
                        if i == sel && (up || down) {
                            r.scroll_to_me(None);
                        }
                        if r.clicked() {
                            pick = Some(i);
                        }
                        ui.weak(tr(it.1));
                    });
                }
            });
        });
        if let Some(i) = pick {
            if i < items.len() {
                (items.swap_remove(i).2)(self);
            }
        } else if !m.should_close() {
            self.palette = Some((q, sel));
        }
    }

    fn toasts(&mut self, ctx: &Context) {
        self.sh.toasts.retain(|t| t.at.elapsed().as_secs_f32() < if t.error { 12.0 } else { 4.0 });
        if self.sh.toasts.is_empty() {
            return;
        }
        ctx.request_repaint_after_secs(0.5);
        Area::new(Id::unique("avis")).anchor(Align2::RIGHT_BOTTOM, vec2(-16.0, -40.0)).order(Order::Tooltip).show(ctx, |ui| {
            let mut close = None;
            for (i, t) in self.sh.toasts.iter().enumerate().rev().take(4) {
                let c = if t.error { theme::bad() } else { theme::ok() };
                Frame::popup(ui.style()).stroke(Stroke::new(1.0, c)).show(ui, |ui| {
                    ui.set_max_width(440.0);
                    ui.horizontal_top(|ui| {
                        (if t.error { Icon::Alert } else { Icon::Check }).show(ui, 18.0, c);
                        ui.add(Label::new(t.text.chars().take(500).collect::<String>()).wrap());
                        if icons::only(ui, true, false, Icon::Close, tr("Fermer l'avis"), "").clicked() {
                            close = Some(i);
                        }
                    });
                });
            }
            if let Some(i) = close {
                self.sh.toasts.remove(i);
            }
        });
    }

    pub fn update(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        crate::db::engine::WAKER.get_or_init(|| {
            let c = ctx.clone();
            Box::new(move || c.request_repaint())
        });
        let s = &self.sh.settings;
        let want = Look { dark: s.dark, size: s.font, ui_font: s.ui_font.clone(), code_font: s.code_font.clone(), syntax: s.syntax };
        if self.applied.as_ref() != Some(&want) {
            if self.applied.as_ref().is_none_or(|a| (&a.ui_font, &a.code_font) != (&want.ui_font, &want.code_font)) {
                theme::fonts(&ctx, &want.ui_font, &want.code_font);
            }
            theme::set_syntax(want.syntax);
            theme::apply(&ctx, want.dark, want.size);
            self.applied = Some(want);
        }
        let title = match self.db.as_ref().map(|d| (d.path.as_ref().and_then(|p| p.file_name()), d.engine.dirty())) {
            Some((n, dirty)) => format!("{}{} — GigaLite", if dirty { "• " } else { "" }, n.map_or(tr("Base en mémoire").into(), |n| n.to_string_lossy())),
            None => "GigaLite".into(),
        };
        if title != self.title {
            ctx.send_viewport_cmd(ViewportCommand::Title(title.clone()));
            self.title = title;
        }
        let tasks = std::mem::take(&mut self.sh.tasks);
        if !(tasks.is_empty() && self.sh.cmds.is_empty()) {
            self.size = None;
        }
        for mut t in tasks {
            if !t(self) {
                self.sh.tasks.push(t);
            }
        }
        for c in std::mem::take(&mut self.sh.cmds) {
            c(self);
        }
        if let Some(db) = &mut self.db {
            db.browse.tick();
            sqltab::tick(db, &mut self.sh);
        }
        for f in ctx.input(|i| i.raw.dropped_files.clone()) {
            self.open_file(f.path(), false);
        }
        if ctx.input(|i| i.viewport().close_requested()) && !self.closing && self.db.as_ref().is_some_and(|d| d.engine.dirty()) {
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            let c = ctx.clone();
            self.guard(move |app| {
                app.closing = true;
                c.send_viewport_cmd(ViewportCommand::Close);
            });
        }
        self.shortcuts(&ctx);
        if let Some(db) = &mut self.db {
            match self.tab {
                Tab::Browse => db.browse.early(&ctx),
                Tab::Sql => db.sql.early(&ctx),
                _ => {}
            }
        }

        Panel::top("menu").show(ui, |ui| self.menu(ui));
        Panel::top("outils").show(ui, |ui| {
            ui.add_space(3.0);
            self.toolbar(ui);
            ui.add_space(3.0);
        });
        Panel::bottom("etat").show(ui, |ui| self.status(ui));
        if self.db.is_some() && self.sh.settings.side && matches!(self.tab, Tab::Browse | Tab::Sql) {
            Panel::right("lateral").resizable(true).default_size(340.0).min_size(240.0).show(ui, |ui| self.side_panel(ui));
        }
        CentralPanel::default().show(ui, |ui| {
            if self.db.is_none() {
                return self.welcome(ui);
            }
            let App { sh, db, tab, side, .. } = self;
            let db = db.as_mut().unwrap();
            match tab {
                Tab::Structure => structure::ui(ui, db, sh),
                Tab::Browse => browse::ui(ui, db, sh, side),
                Tab::Sql => sqltab::ui(ui, db, sh, side),
                Tab::Pragmas => pragmas::ui(ui, db, sh),
                Tab::Tools => toolsui::ui(ui, db, sh),
                Tab::Diagram => diagram::ui(ui, db, sh),
            }
        });
        for mut d in std::mem::take(&mut self.sh.dialogs) {
            if d.show(&ctx, self) {
                self.sh.dialogs.push(d);
            }
        }
        self.palette_ui(&ctx);
        self.toasts(&ctx);
        theme::focus_ring(&ctx);
        if self.busy() {
            ctx.request_repaint_after_secs(0.05);
        }
    }
}

impl crate::window::Program for App {
    fn update(&mut self, ui: &mut Ui) {
        App::update(self, ui);
    }
    fn exit(&mut self) {
        self.sh.settings.save();
    }
}

pub fn table_combo(ui: &mut Ui, id: &str, schema: &Schema, cur: &Option<(String, String)>, width: f32) -> Option<(String, String)> {
    let mut out = None;
    let label = cur.as_ref().map_or(tr("Choisir une table").to_string(), |(d, t)| if d == "main" { t.clone() } else { format!("{d}.{t}") });
    let r = ui.add(Button::new((Icon::Table.atom(), label, Atom::grow(), Icon::Chevron.sized(11.0, None))).min_size(vec2(width, 0.0)));
    let fid = ui.scope_id().with((id, "recherche"));
    Popup::menu(&r).close_behavior(PopupCloseBehavior::CloseOnClickOutside).show(|ui| {
        ui.set_min_width(width.max(260.0));
        let mut q: String = ui.data(|d| d.get_temp(fid)).unwrap_or_default();
        let e = ui.add(TextEdit::singleline(&mut q).hint_text(tr("Rechercher…")));
        if r.clicked() {
            e.request_focus();
        }
        let low = q.to_lowercase();
        let v: Vec<&Table> = schema.tables.iter().filter(|t| t.name.to_lowercase().contains(&low)).collect();
        let h = ui.spacing().interact_size.y;
        ScrollArea::vertical().max_height(360.0).show_rows(ui, h, v.len(), |ui, rg| {
            for t in &v[rg] {
                let n = if t.db == "main" { t.name.clone() } else { format!("{}.{}", t.db, t.name) };
                let on = cur.as_ref().is_some_and(|c| c.0 == t.db && c.1 == t.name);
                if ui.selectable_label(on, n).clicked() {
                    out = Some((t.db.clone(), t.name.clone()));
                    q.clear();
                    ui.close();
                }
            }
        });
        ui.data_mut(|d| d.insert_temp(fid, q));
    });
    out
}
