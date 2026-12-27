use crate::lang::{tr, trf};
use super::grid::{self, Act, Col, GridSpec, GridState};
use super::{App, Db, Settings, Sh, Side, dialogs, theme};
use crate::db::engine::Engine;
use crate::db::schema::{Column, Schema, Table};
use crate::db::view::{self, Query, TableView, parse_filter};
use crate::db::{Cell, count, RowKey, literal, qid, thousands};
use super::icons::{self, Icon};
use crate::db::Row;
use crate::db::engine::Job;
use egui::*;
use rusqlite::types::{Value, ValueRef};
use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;
use std::time::Instant;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
pub enum Fmt {
    #[default]
    Raw,
    Unix,
    UnixMs,
    Julian,
    Hex,
    Thousands,
    Size,
    Bool,
}
impl Fmt {
    const ALL: [(Fmt, &'static str); 8] = [
        (Fmt::Raw, "Valeur brute"),
        (Fmt::Unix, "Date (secondes Unix)"),
        (Fmt::UnixMs, "Date (millisecondes Unix)"),
        (Fmt::Julian, "Date (jour julien)"),
        (Fmt::Hex, "Hexadécimal"),
        (Fmt::Thousands, "Séparateur de milliers"),
        (Fmt::Size, "Taille en octets"),
        (Fmt::Bool, "Vrai / Faux"),
    ];
    fn apply(self, c: &Cell) -> Option<String> {
        let f = c.as_f64()?;
        Some(match self {
            Fmt::Raw => return None,
            Fmt::Unix => date(f),
            Fmt::UnixMs => date(f / 1000.0),
            Fmt::Julian => date((f - 2_440_587.5) * 86400.0),
            Fmt::Hex => match c {
                Cell::Int(i) => format!("0x{i:X}"),
                _ => return None,
            },
            Fmt::Thousands => match c {
                Cell::Int(i) => format!("{}{}", if *i < 0 { "-" } else { "" }, thousands(i.unsigned_abs())),
                _ => return None,
            },
            Fmt::Size => crate::db::human(f.max(0.0) as u64),
            Fmt::Bool => (if f == 0.0 { tr("Faux") } else { tr("Vrai") }).into(),
        })
    }
}
fn date(secs: f64) -> String {
    if !secs.is_finite() || secs.abs() > 2.5e11 {
        return tr("date hors limites").into();
    }
    let s = secs.floor() as i64;
    let (z, t) = (s.div_euclid(86400) + 719_468, s.rem_euclid(86400));
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}-{m:02}-{:02} {:02}:{:02}:{:02}", doy - (153 * mp + 2) / 5 + 1, t / 3600, t / 60 % 60, t % 60)
}

#[derive(Clone)]
pub struct Rule {
    pub col: usize,
    pub cond: String,
    pub color: Color32,
}
impl Rule {
    fn matches(&self, c: &Cell) -> bool {
        let t = self.cond.trim();
        let up = t.to_uppercase();
        if up == "NULL" {
            return *c == Cell::Null;
        }
        if up == "NOT NULL" {
            return *c != Cell::Null;
        }
        if *c == Cell::Null || t.is_empty() {
            return false;
        }
        for op in ["<=", ">=", "<>", "!=", "=", "<", ">"] {
            if let Some(v) = t.strip_prefix(op) {
                let v = v.trim();
                let o = match (c.as_f64(), v.parse::<f64>()) {
                    (Some(a), Ok(b)) => a.partial_cmp(&b),
                    _ => Some(c.edit_text().as_str().cmp(v)),
                };
                let Some(o) = o else { return false };
                return match op {
                    "<=" => o.is_le(),
                    ">=" => o.is_ge(),
                    "=" => o.is_eq(),
                    "<" => o.is_lt(),
                    ">" => o.is_gt(),
                    _ => o.is_ne(),
                };
            }
        }
        c.edit_text().to_lowercase().contains(&t.to_lowercase())
    }
}

#[derive(Default, Clone)]
pub struct Prefs {
    pub query: Query,
    pub widths: Vec<f32>,
    pub order: Vec<usize>,
    pub frozen: usize,
    pub formats: HashMap<usize, Fmt>,
    pub exprs: BTreeMap<usize, String>,
    pub rules: Vec<Rule>,
}
type Shown = (Vec<Arc<Row>>, Vec<Vec<Option<String>>>);

pub struct Undo {
    table: Arc<Table>,
    key: RowKey,
    col: usize,
    old: Value,
}

#[derive(Default)]
pub struct Browse {
    pub table: Option<(String, String)>,
    pub view: Option<TableView>,
    pub grid: GridState,
    pub query: Query,
    typed_at: Option<Instant>,
    pub prefs: HashMap<(String, String), Prefs>,
    formats: HashMap<usize, Fmt>,
    exprs: BTreeMap<usize, String>,
    shown: HashMap<usize, (Arc<Row>, Vec<Option<String>>)>,
    shown_job: Option<Job<Shown>>,
    pub rules: Vec<Rule>,
    pub undo: Vec<Undo>,
    goto: String,
    find: Option<(String, String)>,
    advanced: bool,
    want_rowid: Option<i64>,
}

impl Browse {
    pub fn open(&mut self, e: &Arc<Engine>, s: &Schema, set: &Settings, db: &str, name: &str, rowid: Option<i64>) {
        self.remember();
        let k = (db.to_string(), name.to_string());
        let same = self.table.as_ref() == Some(&k);
        let n = s.table(db, name).map_or(0, |t| t.columns.len());
        let p = self.prefs.get(&k).cloned().unwrap_or_default();
        if !same {
            self.grid.reset(n);
            if p.widths.len() == n {
                self.grid.widths = p.widths;
                self.grid.order = p.order;
                self.grid.frozen = p.frozen;
            }
            self.formats = p.formats;
            self.exprs = p.exprs;
            self.shown.clear();
            self.shown_job = None;
            self.rules = p.rules;
            self.query = p.query;
        }
        if rowid.is_some() {
            self.query = Query::default();
        }
        self.want_rowid = rowid;
        self.table = Some(k);
        self.start(e, s, set);
    }
    pub fn set_expr(&mut self, col: usize, e: Option<String>) {
        self.formats.remove(&col);
        match e {
            Some(e) => self.exprs.insert(col, e),
            None => self.exprs.remove(&col),
        };
        self.shown.clear();
        self.shown_job = None;
    }
    pub fn expr_list(&self) -> Vec<String> {
        self.exprs.values().cloned().collect()
    }
    pub fn show_value(&self, col: usize, row: usize, cell: &Cell, evaluated: &[Vec<Option<String>>]) -> String {
        if let Some(k) = self.exprs.keys().position(|&c| c == col) {
            return evaluated.get(row).and_then(|r| r[k].clone()).unwrap_or_default();
        }
        self.formats.get(&col).and_then(|f| f.apply(cell)).unwrap_or_else(|| match cell {
            Cell::Text(s) => s.clone(),
            c => c.short(),
        })
    }
    fn evaluate(&mut self, e: &Arc<Engine>, top: u64, n: u64) {
        if self.exprs.is_empty() {
            return;
        }
        if let Some(r) = self.shown_job.as_ref().and_then(Job::poll) {
            self.shown_job = None;
            if self.shown.len() > 4000 {
                self.shown.clear();
            }
            if let Ok((rows, v)) = r {
                self.shown.extend(rows.into_iter().zip(v).map(|(r, v)| (Arc::as_ptr(&r) as usize, (r, v))));
            }
        }
        if self.shown_job.is_some() {
            return;
        }
        let Some(v) = &self.view else { return };
        let need: Vec<Arc<Row>> = (top..top + n).filter_map(|i| v.row(i)).filter(|r| !self.shown.contains_key(&(Arc::as_ptr(r) as usize))).collect();
        if !need.is_empty() {
            let (t, x) = (v.table.clone(), self.expr_list());
            self.shown_job = Some(e.read_quiet(move |c, _| {
                let v = view::eval_formats(c, &t, &x, &need).unwrap_or_else(|e| vec![vec![Some(format!("⚠ {e}")); x.len()]; need.len()]);
                Ok((need, v))
            }));
        }
    }
    pub fn remember(&mut self) {
        if let Some(k) = &self.table {
            self.prefs.insert(
                k.clone(),
                Prefs { query: self.query.clone(), widths: self.grid.widths.clone(), order: self.grid.order.clone(), frozen: self.grid.frozen, formats: self.formats.clone(), exprs: self.exprs.clone(), rules: self.rules.clone() },
            );
        }
    }
    pub fn start(&mut self, e: &Arc<Engine>, s: &Schema, set: &Settings) {
        self.typed_at = None;
        self.view = None;
        let Some((d, n)) = &self.table else { return };
        let Some(t) = s.table(d, n) else {
            self.table = None;
            return;
        };
        self.query.filters.resize(t.columns.len(), String::new());
        self.query.sort.retain(|x| x.0 < t.columns.len());
        let indexed = s.indexes_of(d, n).any(|i| !i.partial);
        let stat = s.estimates.get(&(d.clone(), n.clone())).copied();
        self.view = Some(TableView::new(e.clone(), Arc::new(t.clone()), indexed, stat, self.query.clone(), set.limit()));
    }
    pub fn schema_changed(&mut self, e: &Arc<Engine>, s: &Schema, set: &Settings, data: bool) {
        let changed = match (&self.table, &self.view) {
            (Some((d, n)), Some(v)) => s.table(d, n).is_none_or(|t| t.sql != v.table.sql),
            _ => true,
        };
        if data || changed {
            self.start(e, s, set);
        }
    }
    pub fn resume(&mut self, e: &Arc<Engine>, s: &Schema, set: &Settings) {
        if self.view.as_ref().is_some_and(|v| v.cancelled) {
            self.start(e, s, set);
        }
    }
    pub fn tick(&mut self) {
        if let Some(v) = &mut self.view {
            v.tick();
        }
    }
    pub fn early(&mut self, ctx: &Context) {
        if let Some(v) = &self.view {
            self.grid.early(ctx, v.rows());
        }
    }
    pub fn current(&self) -> Option<(Arc<Table>, RowKey, usize, Cell)> {
        let v = self.view.as_ref()?;
        let c = self.grid.col()?;
        let r = v.row(self.grid.cur.0)?;
        self.grid.active.then(|| Some((v.table.clone(), r.key.clone(), c, r.cells.get(c)?.clone())))?
    }
}

fn update_sql(t: &Table, k: &RowKey, col: usize, v: &Value) -> String {
    let w = match k {
        RowKey::Rowid(r) => format!("{}={r}", t.rowid.unwrap_or("rowid")),
        RowKey::Pk(p) => t.key_cols().iter().zip(p).map(|(&c, v)| format!("{}={}", qid(&t.columns[c].name), literal(v.into()))).collect::<Vec<_>>().join(" AND "),
        RowKey::None => "?".into(),
    };
    let mut l = literal(v.into());
    if l.len() > 300 {
        l = trf!("{}… /* {} caractères */", "{}… /* {} characters */", l.chars().take(200).collect::<String>(), l.len());
    }
    format!("UPDATE {} SET {}={l} WHERE {w}", t.full_name(), qid(&t.columns[col].name))
}

pub fn set_cell(sh: &mut Sh, t: Arc<Table>, k: RowKey, col: usize, v: Value, undoable: bool) {
    sh.cmd(move |app| {
        let sql = update_sql(&t, &k, col, &v);
        let (t2, k2, v2) = (t.clone(), k.clone(), v);
        app.write(tr("Modification"), Some(sql), move |c, _| view::update_cell(c, &t2, &k2, col, &v2), move |app, (old, nk)| {
            let App { db, sh, .. } = app;
            let Some(db) = db else { return };
            let moved = nk != k;
            if undoable && nk != RowKey::None {
                db.browse.undo.push(Undo { table: t.clone(), key: nk, col, old });
            }
            db.cell.reload();
            if let Some(view) = db.browse.view.as_mut().filter(|v| v.table.name == t.name && v.table.db == t.db) {
                view.invalidate();
                if moved || t.rowid.is_none() {
                    db.browse.start(&db.engine, &db.schema, &sh.settings);
                }
            }
        });
    });
}
pub fn undo(app: &mut App) {
    match app.db.as_mut().and_then(|d| d.browse.undo.pop()) {
        Some(u) => set_cell(&mut app.sh, u.table, u.key, u.col, u.old, false),
        None => app.sh.err(tr("Aucune modification de cellule à annuler")),
    }
}

const MAX_CELLS: u64 = 5_000_000;

pub fn tsv(rows: &[crate::db::Row], cols: &[usize], head: Option<&[String]>) -> String {
    let esc = |s: String| if s.contains(['\t', '\n', '"']) { format!("\"{}\"", s.replace('"', "\"\"")) } else { s };
    let mut o = String::new();
    if let Some(h) = head {
        o += &cols.iter().map(|&c| esc(h[c].clone())).collect::<Vec<_>>().join("\t");
        o.push('\n');
    }
    for (i, r) in rows.iter().enumerate() {
        if i > 0 {
            o.push('\n');
        }
        o += &cols.iter().map(|&c| esc(r.cells[c].edit_text())).collect::<Vec<_>>().join("\t");
    }
    o
}
fn parse_tsv(s: &str) -> Vec<Vec<String>> {
    csv::ReaderBuilder::new().delimiter(b'\t').has_headers(false).flexible(true).from_reader(s.as_bytes()).records().flatten().map(|r| r.iter().map(Into::into).collect()).collect()
}

fn copy(ui: &Ui, db: &Db, sh: &mut Sh, mode: u8) {
    let Some(v) = &db.browse.view else { return };
    let g = &db.browse.grid;
    let (r0, r1, c0, c1) = g.selection();
    if (r1 - r0 + 1) * (c1 - c0 + 1) as u64 > MAX_CELLS {
        return sh.err(tr("Sélection trop grande pour le presse-papiers : utilisez Exporter"));
    }
    let cols: Vec<usize> = g.order[c0..=c1].to_vec();
    let t = v.table.clone();
    let ctx = ui.ctx().clone();
    let job = v.fetch_range(r0, r1 - r0 + 1);
    sh.then(job, move |app, r| match r {
        Ok(rows) => {
            let names: Vec<String> = t.columns.iter().map(|c| c.name.clone()).collect();
            let text = match mode {
                2 => {
                    let l = cols.iter().map(|&c| qid(&names[c])).collect::<Vec<_>>().join(", ");
                    rows.iter()
                        .map(|r| {
                            let v: Vec<String> = cols.iter().map(|&c| r.cells[c].full().map_or("NULL".into(), |v| literal(ValueRef::from(&v)))).collect();
                            format!("INSERT INTO {} ({l}) VALUES ({});\n", qid(&t.name), v.join(", "))
                        })
                        .collect()
                }
                m => tsv(&rows, &cols, (m == 1).then_some(&names[..])),
            };
            app.sh.ok(count(rows.len() as u64, tr("ligne copiée")));
            ctx.copy_text(text);
        }
        Err(e) => app.sh.err(e.0),
    });
}

fn selected_keys(b: &Browse) -> Option<Vec<(u64, RowKey)>> {
    let v = b.view.as_ref()?;
    let (r0, r1, ..) = b.grid.selection();
    (r0..=r1).map(|r| Some((r, v.row(r)?.key.clone()))).collect()
}

fn delete_selected(db: &Db, sh: &mut Sh) {
    let Some(v) = &db.browse.view else { return };
    let (r0, r1, ..) = db.browse.grid.selection();
    let n = r1 - r0 + 1;
    if n > 1_000_000 {
        return sh.err(tr("Plus d'un million de lignes : utilisez une requête DELETE dans l'onglet SQL"));
    }
    let t = v.table.clone();
    let job = v.fetch_range(r0, n);
    let ready = selected_keys(&db.browse);
    let go = move |app: &mut App, keys: Vec<(u64, RowKey)>| {
        let k2: Vec<RowKey> = keys.iter().map(|k| k.1.clone()).collect();
        let log = trf!("-- suppression de {} dans {}", "-- deleting {} from {}", count(keys.len() as u64, tr("ligne")), t.full_name());
        app.write(tr("Suppression"), Some(log), move |c, x| view::delete_rows(c, x, &t, &k2), move |app, n| {
            app.sh.ok(count(n, tr("ligne supprimée")) + tr(", à enregistrer"));
            let App { db, sh, .. } = app;
            let Some(db) = db else { return };
            db.cell.reload();
            let ok = db.browse.view.as_mut().is_some_and(|v| v.note_delete(&keys));
            if !ok {
                db.browse.start(&db.engine, &db.schema, &sh.settings);
            }
            db.browse.grid.cur.0 = r0;
            db.browse.grid.anchor = db.browse.grid.cur;
        });
    };
    let launch = move |app: &mut App| match ready {
        Some(k) => go(app, k),
        None => app.sh.then(job, move |app, r| match r {
            Ok(rows) => go(app, rows.into_iter().enumerate().map(|(i, r)| (r0 + i as u64, r.key)).collect()),
            Err(e) => app.sh.err(e.0),
        }),
    };
    if sh.settings.confirm_delete && n > 1 {
        sh.open(dialogs::Confirm::new(tr("Supprimer des lignes"), &trf!("Supprimer {} ? L'opération reste annulable jusqu'à l'enregistrement.", "Delete {}? You can still discard this until you save.", count(n, tr("ligne"))), tr("Supprimer"), launch));
    } else {
        sh.cmd(launch);
    }
}

fn insert(sh: &mut Sh, t: Arc<Table>, from: Option<RowKey>) {
    sh.cmd(move |app| {
        let t2 = t.clone();
        app.write(
            tr("Insertion"),
            Some(format!("INSERT INTO {} …", t.full_name())),
            move |c, _| match from {
                Some(k) => view::duplicate_row(c, &t2, &k),
                None => view::insert_row(c, &t2, &[]),
            },
            move |app, id| inserted(app, &t, id),
        );
    });
}
pub fn inserted(app: &mut App, t: &Table, id: i64) {
    let App { db, sh, .. } = app;
    let Some(db) = db else { return };
    let here = db.browse.view.as_mut().filter(|v| v.table.db == t.db && v.table.name == t.name);
    match here.map(|v| v.note_insert(id)) {
        Some(true) => locate(db, sh, id),
        Some(false) => {
            db.browse.want_rowid = t.rowid.map(|_| id);
            db.browse.start(&db.engine, &db.schema, &sh.settings);
        }
        None => {}
    }
}
fn locate(db: &mut Db, sh: &mut Sh, id: i64) {
    if let Some(j) = db.browse.view.as_ref().and_then(|v| v.find_rowid(id)) {
        sh.then(j, move |app, r| {
            if let (Some(db), Ok(p)) = (&mut app.db, r) {
                match p {
                    Some(p) => db.browse.grid.go(p),
                    None => app.sh.err(trf!("Aucune ligne d'identifiant {id} dans cette vue", "No row with identifier {id} in this view")),
                }
            }
        });
    }
}

fn paste(db: &Db, sh: &mut Sh, text: &str) {
    let Some(v) = &db.browse.view else { return };
    let mut data = parse_tsv(text);
    let (r0, r1, c0, c1) = db.browse.grid.selection();
    if data.len() == 1 && data[0].len() == 1 && (r1 > r0 || c1 > c0) {
        data = vec![vec![data[0][0].clone(); c1 - c0 + 1]; (r1 - r0 + 1).min(100_000) as usize];
    }
    let mut ops = vec![];
    for (i, l) in data.iter().enumerate() {
        let r = r0 + i as u64;
        if r >= v.rows() {
            break;
        }
        let Some(row) = v.row(r) else { return sh.err(tr("Collage limité aux lignes affichées : réduisez la zone")) };
        for (j, x) in l.iter().enumerate() {
            if let Some(&c) = db.browse.grid.order.get(c0 + j) {
                ops.push((row.key.clone(), c, view::typed(&v.table.columns[c], &row.cells[c], x)));
            }
        }
    }
    bulk(sh, v.table.clone(), ops);
}
fn bulk(sh: &mut Sh, t: Arc<Table>, ops: Vec<(RowKey, usize, Value)>) {
    if let [(k, c, v)] = &ops[..] {
        return set_cell(sh, t, k.clone(), *c, v.clone(), true);
    }
    sh.cmd(move |app| {
        let n = ops.len();
        let t2 = t.clone();
        app.write(
            tr("Modification"),
            Some(trf!("-- {n} cellules modifiées dans {}", "-- {n} cells changed in {}", t.full_name())),
            move |c, x| {
                view::update_cells(c, x, &t2, &ops)
            },
            move |app, ()| {
                app.sh.ok(trf!("{n} cellules modifiées, à enregistrer", "{n} cells changed, not saved yet"));
                if let Some(db) = &mut app.db {
                    db.browse.start(&db.engine, &db.schema, &app.sh.settings);
                    db.cell.reload();
                }
            },
        );
    });
}

fn follow(db: &Db, sh: &mut Sh, row: u64, col: usize) {
    let Some(v) = &db.browse.view else { return };
    let name = &v.table.columns[col].name;
    let Some(f) = v.table.fks.iter().find(|f| f.from.len() == 1 && f.from[0].eq_ignore_ascii_case(name)) else { return };
    let Some(cell) = v.row(row).and_then(|r| r.cells.get(col).cloned()).filter(|c| *c != Cell::Null) else { return };
    let Some(t) = db.schema.table(&v.table.db, &f.table) else { return sh.err(trf!("La table « {} » n'existe pas", "Table “{}” does not exist", f.table)) };
    let Some(c) = f.to.first().and_then(|n| t.col(n)) else { return };
    let mut q = Query { filters: vec![String::new(); t.columns.len()], ..Default::default() };
    q.filters[c] = format!("={}", cell.edit_text());
    let (d, n) = (t.db.clone(), t.name.clone());
    sh.cmd(move |app| {
        app.show_table(&d, &n, None);
        if let Some(db) = &mut app.db {
            db.browse.query = q;
            db.browse.start(&db.engine, &db.schema, &app.sh.settings);
        }
    });
}

pub fn type_tip(t: &Table, c: &Column) -> String {
    let mut s = format!("{} {}", c.name, if c.decl.is_empty() { tr("(sans type)") } else { &c.decl });
    if c.pk > 0 {
        s += tr("\nClé primaire");
    }
    if c.notnull {
        s += "\nNOT NULL";
    }
    if let Some(d) = &c.default {
        s += &trf!("\nPar défaut : {d}", "\nDefault: {d}");
    }
    if c.generated() {
        s += tr("\nColonne générée");
    }
    for f in t.fks.iter().filter(|f| f.from.contains(&c.name)) {
        s += &trf!("\nRéférence {}({}) — Ctrl+clic pour suivre", "\nReferences {}({}) — Ctrl+click to follow", f.table, f.to.join(", "));
    }
    s
}

pub fn ui(ui: &mut Ui, db: &mut Db, sh: &mut Sh, side: &mut Side) {
    if let Some(id) = db.browse.want_rowid {
        if db.browse.view.as_ref().is_some_and(|v| v.find_rowid(id).is_some() && !v.loading()) {
            db.browse.want_rowid = None;
            locate(db, sh, id);
        }
    }
    let readonly = db.engine.spec().readonly;
    let mut restart = false;
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        if let Some((d, t)) = super::table_combo(ui, "table", &db.schema, &db.browse.table, 200.0) {
            db.browse.open(&db.engine, &db.schema, &sh.settings, &d, &t, None);
        }
        if icons::only(ui, true, false, Icon::Refresh, tr("Actualiser"), tr("Relire la table (F5)")).clicked() || ui.input(|i| i.key_pressed(Key::F5)) {
            restart = true;
        }
        let t = db.browse.view.as_ref().map(|v| v.table.clone());
        let can = |f: fn(&Table) -> bool| !readonly && t.as_ref().is_some_and(|t| f(t));
        let editable = can(Table::can_update);
        let add = can(Table::can_insert);
        let cur = db.browse.current();
        if ui.add_enabled(add, icons::button(Icon::Plus, tr("Nouvelle ligne"))).clicked() {
            let t = t.clone().unwrap();
            if t.editable() {
                insert(sh, t, None);
            } else {
                sh.open(super::form::InsertDialog::new(t));
            }
        }
        if icons::only(ui, add, false, Icon::Form, tr("Formulaire d'ajout"), tr("Saisir une ligne champ par champ")).clicked() {
            sh.open(super::form::InsertDialog::new(t.clone().unwrap()));
        }
        if icons::only(ui, add && cur.is_some(), false, Icon::Copy, tr("Dupliquer"), tr("Copier la ligne courante dans une nouvelle ligne")).clicked() {
            insert(sh, t.clone().unwrap(), cur.as_ref().map(|c| c.1.clone()));
        }
        if icons::only(ui, can(Table::can_delete) && cur.is_some(), false, Icon::Trash, tr("Supprimer"), tr("Supprimer les lignes sélectionnées")).clicked() {
            delete_selected(db, sh);
        }
        let e = ui.add(TextEdit::singleline(&mut db.browse.query.global).hint_text(tr("Chercher partout")).desired_width(150.0)).on_hover_text(tr("Chercher dans toutes les colonnes"));
        if e.changed() {
            db.browse.typed_at = Some(Instant::now());
        }
        if ui.add(Button::selectable(db.browse.advanced, (Icon::Filter.atom(), tr("Condition SQL"))).frame_when_inactive(true)).on_hover_text(tr("Ajouter une condition WHERE libre")).clicked() {
            db.browse.advanced ^= true;
        }
        if icons::only(ui, editable, db.browse.find.is_some(), Icon::Replace, tr("Remplacer"), tr("Chercher et remplacer dans une colonne")).clicked() {
            db.browse.find = if db.browse.find.is_some() { None } else { Some(Default::default()) };
        }
        let filtered = db.browse.query.filters.iter().any(|f| !f.is_empty()) || !db.browse.query.global.is_empty() || !db.browse.query.where_sql.is_empty() || !db.browse.query.sort.is_empty();
        if icons::only(ui, filtered, false, Icon::FilterOff, tr("Tout afficher"), tr("Effacer filtres et tri")).clicked() {
            db.browse.query = Query::default();
            restart = true;
        }
        ui.menu_button(icons::drop(tr("Vue")), |ui| {
            let Some(v) = &db.browse.view else { return };
            let cols = db.browse.grid.order.clone();
            let sql = v.query.select(&v.table, &cols);
            if ui.button(tr("Exporter ces données…")).clicked() {
                sh.open(dialogs::ExportDialog::query(&v.table.name, sql.clone(), v.rows()));
            }
            if ui.button(tr("Enregistrer comme vue SQL…")).clicked() {
                sh.open(dialogs::SqlObject::view(&sql));
            }
            if ui.button(tr("Ouvrir la requête dans l'onglet SQL")).clicked() {
                let s = sql.clone();
                sh.cmd(move |app| {
                    if let Some(db) = &mut app.db {
                        db.sql.add(tr("Requête"), &s);
                    }
                    app.tab = super::Tab::Sql;
                });
            }
            if ui.button(tr("Copier la requête")).clicked() {
                ui.ctx().copy_text(sql);
            }
            ui.separator();
            if ui.button(tr("Mise en forme conditionnelle…")).clicked() {
                sh.open(dialogs::RulesDialog);
            }
            if ui.button(tr("Afficher toutes les colonnes")).clicked() {
                let n = v.table.columns.len();
                db.browse.grid.order = (0..n).collect();
            }
        });
    });
    if db.browse.advanced {
        ui.horizontal(|ui| {
            ui.monospace("WHERE");
            let r = ui.add(TextEdit::singleline(&mut db.browse.query.where_sql).code_editor().hint_text(tr("ex. prix > 10 AND date LIKE '2024%'")).desired_width(f32::INFINITY));
            if r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                restart = true;
            }
        });
    }
    if let Some((mut f, mut w)) = db.browse.find.take() {
        let mut keep = true;
        ui.horizontal(|ui| {
            ui.label(tr("Remplacer"));
            ui.add(TextEdit::singleline(&mut f).desired_width(180.0));
            ui.label("par");
            ui.add(TextEdit::singleline(&mut w).desired_width(180.0));
            let col = db.browse.grid.col().filter(|_| db.browse.grid.active);
            let name = col.and_then(|c| db.browse.view.as_ref()?.table.columns.get(c).map(|c| c.name.clone()));
            let l = name.map_or(tr("Choisissez d'abord une colonne").into(), |n| trf!("Tout remplacer dans « {n} »", "Replace all in “{n}”"));
            if ui.add_enabled(col.is_some() && !f.is_empty(), Button::new(l)).on_hover_text(tr("Lignes filtrées uniquement, casse respectée")).clicked() {
                let v = db.browse.view.as_ref().unwrap();
                let (t, q, c, a, b) = (v.table.clone(), v.query.clone(), col.unwrap(), f.clone(), w.clone());
                sh.cmd(move |app| {
                    app.write(tr("Remplacement"), Some(trf!("-- remplacement de « {a} » par « {b} » dans {}", "-- replacing “{a}” with “{b}” in {}", t.full_name())), move |x, _| view::replace_all(x, &t, &q, c, &a, &b), |app, n| {
                        app.sh.ok(count(n, tr("ligne modifiée")) + tr(", à enregistrer"));
                        if let Some(db) = &mut app.db {
                            db.browse.start(&db.engine, &db.schema, &app.sh.settings);
                        }
                    });
                });
            }
            keep = !ui.small_button(tr("Fermer")).clicked();
        });
        db.browse.find = keep.then_some((f, w));
    }
    if let Some(t) = db.browse.typed_at {
        let quick = db.browse.view.as_ref().is_none_or(|v| v.elapsed.is_some_and(|d| d.as_millis() < 700));
        let (since, pause) = (t.elapsed().as_secs_f32(), if quick { 0.12 } else { 0.25 });
        if since >= pause {
            restart = true;
        } else {
            ui.ctx().request_repaint_after_secs(pause - since + 0.001);
        }
    }
    if restart {
        db.browse.grid.top = 0.0;
        db.browse.start(&db.engine, &db.schema, &sh.settings);
    }
    if db.browse.view.is_none() {
        theme::empty(ui, Icon::Table, tr("Aucune table choisie"), tr("Choisissez une table dans la liste ci-dessus, ou appuyez sur Ctrl+P pour la chercher."));
        return;
    }
    let hint = slow_sort(db);

    let foot = ui.spacing().interact_size.y + 6.0;
    let area = ui.available_rect_before_wrap();
    let mut gu = ui.new_child(UiBuilder::new().max_rect(area.with_max_y(area.bottom() - foot)));
    let b = &mut db.browse;
    b.evaluate(&db.engine, b.grid.top.max(0.0) as u64, b.grid.visible_rows + 2);
    let v = b.view.as_mut().unwrap();
    let table = v.table.clone();
    if let Some(e) = &v.error {
        gu.add_space(20.0);
        theme::note(&mut gu, Icon::Alert, theme::bad(), trf!("Lecture impossible : {e}", "Cannot read: {e}"));
        gu.weak(tr("Corrigez le filtre ou la condition, puis appuyez sur Entrée ou sur Actualiser."));
    }
    let indexed: Vec<Col> = table
        .columns
        .iter()
        .enumerate()
        .map(|(i, c)| Col { name: c.name.clone(), tip: type_tip(&table, c), key: c.pk > 0, sort: b.query.sort.iter().position(|s| s.0 == i).map(|p| (p, b.query.sort[p].1)) })
        .collect();
    let rows = v.rows();
    let (top, vis) = (b.grid.top.max(0.0) as u64, b.grid.visible_rows + 2);
    v.want(top, vis);
    let (formats, rules) = (b.formats.clone(), b.rules.clone());
    let dark = gu.visuals().dark_mode;
    let approx = v.row_approx(top);
    let editable = !readonly && table.can_update();
    let slots: HashMap<usize, usize> = b.exprs.keys().enumerate().map(|(k, &c)| (c, k)).collect();
    let shown = &b.shown;
    let out = {
        let vr = &*v;
        grid::show(
            &mut gu,
            &mut b.grid,
            GridSpec {
                id: "donnees",
                cols: &indexed,
                rows,
                row_height: sh.settings.font + 9.0,
                editable,
                get: &mut |i| vr.row(i),
                label: &|i| if approx { format!("~{}", thousands(i + 1)) } else { thousands(i + 1) },
                style: &|c, cell| match rules.iter().find(|r| r.col == c && r.matches(cell)) {
                    Some(r) => (Some(r.color.gamma_multiply(if dark { 0.45 } else { 0.35 })), None),
                    None => (None, None),
                },
                format: &|r, c, cell| match slots.get(&c) {
                    Some(&k) => vr.row(r).and_then(|r| shown.get(&(Arc::as_ptr(&r) as usize))?.1[k].clone()),
                    None => formats.get(&c).and_then(|f| f.apply(cell)),
                },
                filters: Some(&mut b.query.filters),
            },
        )
    };
    let enter = ui.input(|i| i.key_pressed(Key::Enter));
    for a in out.actions {
        match a {
            Act::Filter => db.browse.typed_at = Some(if enter { Instant::now() - std::time::Duration::from_secs(1) } else { Instant::now() }),
            Act::Sort { col, add } => {
                let s = &mut db.browse.query.sort;
                match s.iter().position(|x| x.0 == col) {
                    Some(p) if s[p].1 => {
                        s.remove(p);
                    }
                    Some(p) => {
                        s[p].1 = true;
                        if !add {
                            *s = vec![s[p]];
                        }
                    }
                    None => {
                        if !add {
                            s.clear();
                        }
                        s.push((col, false));
                    }
                }
                db.browse.grid.top = 0.0;
                db.browse.start(&db.engine, &db.schema, &sh.settings);
            }
            Act::Commit { row, col, text } => {
                if let Some(r) = db.browse.view.as_ref().and_then(|v| v.row(row)) {
                    let old = &r.cells[col];
                    if old.edit_text() != text {
                        set_cell(sh, table.clone(), r.key.clone(), col, view::typed(&table.columns[col], old, &text), true);
                    }
                }
            }
            Act::OpenEditor => {
                sh.settings.side = true;
                *side = Side::Cell;
            }
            Act::Moved => {}
            Act::Copy { headers } => copy(ui, db, sh, u8::from(headers)),
            Act::Paste(s) => paste(db, sh, &s),
            Act::Clear => set_null(db, sh),
            Act::Follow { row, col } => follow(db, sh, row, col),
        }
    }
    for (c, r) in out.headers {
        r.context_menu(|ui| header_menu(ui, db, sh, &table, c));
    }
    out.body.context_menu(|ui| {
        let many = {
            let s = db.browse.grid.selection();
            s.0 != s.1 || s.2 != s.3
        };
        if ui.button(tr("Copier")).clicked() {
            copy(ui, db, sh, 0);
        }
        if ui.button(tr("Copier avec les en-têtes")).clicked() {
            copy(ui, db, sh, 1);
        }
        if ui.button(tr("Copier en INSERT SQL")).clicked() {
            copy(ui, db, sh, 2);
        }
        ui.separator();
        if let Some((_, _, c, cell)) = db.browse.current().filter(|_| !many) {
            let t = cell.edit_text();
            let f = if cell == Cell::Null { "NULL".to_string() } else { format!("={t}") };
            if ui.button(tr("Filtrer sur cette valeur")).clicked() {
                db.browse.query.filters[c] = f;
                db.browse.start(&db.engine, &db.schema, &sh.settings);
            }
            if ui.button(tr("Exclure cette valeur")).clicked() {
                db.browse.query.filters[c] = if cell == Cell::Null { "NOT NULL".into() } else { format!("<>{t}") };
                db.browse.start(&db.engine, &db.schema, &sh.settings);
            }
            if table.fks.iter().any(|f| f.from.len() == 1 && f.from[0] == table.columns[c].name) && ui.button(tr("Suivre la clé étrangère")).clicked() {
                follow(db, sh, db.browse.grid.cur.0, c);
            }
            ui.separator();
        }
        if ui.add_enabled(editable, Button::new(tr("Mettre à NULL"))).clicked() {
            set_null(db, sh);
        }
        if ui.add_enabled(!readonly && table.can_insert(), Button::new(tr("Dupliquer la ligne"))).clicked() {
            insert(sh, table.clone(), db.browse.current().map(|c| c.1));
        }
        if ui.add_enabled(!readonly && table.can_delete(), Button::new(tr("Supprimer la sélection"))).clicked() {
            delete_selected(db, sh);
        }
    });

    let mut fu = ui.new_child(UiBuilder::new().max_rect(area.with_min_y(area.bottom() - foot + 4.0)).layout(Layout::left_to_right(Align::Center)));
    let b = &mut db.browse;
    let v = b.view.as_ref().unwrap();
    let (rows, exact) = (v.rows(), v.exact());
    let first = b.grid.top as u64 + 1;
    fu.label(if rows == 0 { tr("0 ligne").into() } else { trf!("{} – {} sur {}{}", "{} – {} of {}{}", thousands(first.min(rows)), thousands((first + b.grid.visible_rows).min(rows)), if exact || v.truncated() { "" } else { "≈ " }, thousands(rows)) });
    if v.truncated() {
        theme::note(&mut fu, Icon::Alert, theme::warn(), tr("Résultat tronqué à la limite d'affichage (Préférences)"));
    }
    if v.cancelled {
        theme::note(&mut fu, Icon::Alert, theme::warn(), tr("Lecture interrompue, résultat partiel"));
        if fu.small_button(tr("Reprendre")).clicked() {
            sh.cmd(|app| {
                if let Some(db) = &mut app.db {
                    db.browse.start(&db.engine, &db.schema, &app.sh.settings);
                }
            });
        }
    }
    let e = fu.add(TextEdit::singleline(&mut b.goto).hint_text(tr("Aller à la ligne")).desired_width(120.0));
    if e.lost_focus() && fu.input(|i| i.key_pressed(Key::Enter)) {
        let digits: String = b.goto.chars().filter(char::is_ascii_digit).collect();
        if let Ok(n) = digits.parse::<u64>() {
            b.grid.go(n.clamp(1, rows.max(1)) - 1);
            b.goto.clear();
        }
    }
    if let Some(d) = v.elapsed.filter(|d| d.as_millis() >= 100 && !v.loading()) {
        fu.weak(format!("{:.1} s", d.as_secs_f32()));
    }
    if let Some((cols, text)) = hint {
        theme::note(&mut fu, Icon::Alert, theme::warn(), text);
        if !readonly && fu.small_button(tr("Créer l'index…")).clicked() {
            sh.open(dialogs::IndexDialog::new(&db.schema, db.browse.table.clone(), cols));
        }
    }
    ui.advance_cursor_after_rect(area);
}

fn slow_sort(db: &Db) -> Option<(Vec<String>, String)> {
    let v = db.browse.view.as_ref()?;
    if v.elapsed.is_none_or(|e| e.as_millis() < 1500) || v.table.kind != crate::db::schema::Kind::Table {
        return None;
    }
    let t = &v.table;
    if let Some(s) = v.query.sort.first() {
        let n = &t.columns[s.0].name;
        return (!db.schema.is_indexed(t, n)).then(|| (vec![n.clone()], trf!("Un index sur « {n} » rendrait ce tri immédiat.", "An index on “{n}” would make this sort instant.")));
    }
    let (i, _) = v.query.filters.iter().enumerate().find(|(_, f)| {
        let f = f.trim();
        f.starts_with(['=', '>', '<']) && !f.starts_with("<>") || f.contains('~')
    })?;
    let n = &t.columns[i].name;
    (!db.schema.is_indexed(t, n)).then(|| (vec![n.clone()], trf!("Un index sur « {n} » accélérerait ce filtre.", "An index on “{n}” would speed up this filter.")))
}

fn set_null(db: &Db, sh: &mut Sh) {
    let Some(v) = &db.browse.view else { return };
    let (r0, r1, c0, c1) = db.browse.grid.selection();
    if r1 - r0 > 10_000 {
        return sh.err(tr("Sélection trop grande : utilisez une requête UPDATE dans l'onglet SQL"));
    }
    let Some(keys) = selected_keys(&db.browse) else { return sh.err(tr("Limité aux lignes affichées : réduisez la sélection")) };
    let cols = &db.browse.grid.order[c0..=c1];
    bulk(sh, v.table.clone(), keys.into_iter().flat_map(|(_, k)| cols.iter().map(move |&c| (k.clone(), c, Value::Null))).collect());
}

fn header_menu(ui: &mut Ui, db: &mut Db, sh: &mut Sh, t: &Arc<Table>, c: usize) {
    let mut start = false;
    ui.strong(&t.columns[c].name);
    ui.separator();
    for (l, d) in [(tr("Trier par ordre croissant"), false), (tr("Trier par ordre décroissant"), true)] {
        if ui.button(l).clicked() {
            db.browse.query.sort = vec![(c, d)];
            start = true;
        }
    }
    ui.separator();
    let g = &mut db.browse.grid;
    let pos = g.order.iter().position(|&x| x == c).unwrap_or(0);
    if ui.add_enabled(g.order.len() > 1, Button::new(tr("Masquer la colonne"))).clicked() {
        g.order.remove(pos);
        g.cur.1 = g.cur.1.min(g.order.len() - 1);
        g.anchor = g.cur;
    }
    if ui.button(tr("Figer jusqu'ici")).clicked() {
        g.frozen = pos + 1;
    }
    if ui.add_enabled(g.frozen > 0, Button::new(tr("Libérer les colonnes"))).clicked() {
        g.frozen = 0;
    }
    if ui.add_enabled(pos > 0, Button::new(tr("Déplacer à gauche"))).clicked() {
        g.order.swap(pos, pos - 1);
    }
    if ui.add_enabled(pos + 1 < g.order.len(), Button::new(tr("Déplacer à droite"))).clicked() {
        g.order.swap(pos, pos + 1);
    }
    ui.menu_button(tr("Format d'affichage"), |ui| {
        let cur = db.browse.formats.get(&c).copied().unwrap_or_default();
        let own = db.browse.exprs.get(&c).cloned();
        for (f, l) in Fmt::ALL {
            if ui.radio(own.is_none() && cur == f, tr(l)).clicked() {
                db.browse.set_expr(c, None);
                db.browse.formats.insert(c, f);
                ui.close();
            }
        }
        if ui.radio(own.is_some(), tr("Expression SQL…")).clicked() {
            sh.open(dialogs::FormatDialog::new(c, &t.columns[c].name, own.as_ref()));
            ui.close();
        }
    });
    ui.separator();
    if ui.button(tr("Statistiques de la colonne")).clicked() {
        let (t, w) = (t.clone(), db.browse.query.where_clause(t));
        sh.cmd(move |app| {
            if let Some(db) = &mut app.db {
                db.tools.start_profile(&db.engine, t, c, w);
            }
            app.tab = super::Tab::Tools;
        });
    }
    if ui.button(tr("Créer un index…")).clicked() {
        sh.open(dialogs::IndexDialog::new(&db.schema, db.browse.table.clone(), vec![t.columns[c].name.clone()]));
    }
    if ui.button(tr("Copier le nom")).clicked() {
        ui.ctx().copy_text(t.columns[c].name.clone());
    }
    if start {
        db.browse.start(&db.engine, &db.schema, &sh.settings);
    }
}

pub fn explain_filter(f: &str) -> String {
    parse_filter("colonne", f).unwrap_or_else(|| tr("aucun filtre").into())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn dates() {
        assert_eq!(date(0.0), "1970-01-01 00:00:00");
        assert_eq!(date(1_709_210_096.0), "2024-02-29 12:34:56");
        assert_eq!(date(-1.0), "1969-12-31 23:59:59");
        assert_eq!(Fmt::Julian.apply(&Cell::Real(2_451_544.5)).unwrap(), "2000-01-01 00:00:00");
    }
    #[test]
    fn rules() {
        let r = |c: &str, v: Cell| Rule { col: 0, cond: c.into(), color: Color32::RED }.matches(&v);
        assert!(r(">5", Cell::Int(6)) && !r(">5", Cell::Int(5)) && r("NULL", Cell::Null) && r("ab", Cell::Text("xABx".into())) && !r(">5", Cell::Null));
    }
    #[test]
    fn clipboard() {
        let rows = vec![crate::db::Row { key: RowKey::None, cells: vec![Cell::Text("a\tb".into()), Cell::Int(1)] }];
        assert_eq!(parse_tsv(&tsv(&rows, &[0, 1], None)), [["a\tb", "1"]]);
    }
}
