use crate::lang::{tr, trf};
use super::diagram::Diagram;
use super::picture::esc;
use super::{App, Db, Sh};
use crate::db::schema::{Kind, Schema};
use crate::db::sql::{self, Tok};
use crate::db::{Cell, Res, Row, count, view};
use std::fmt::Write;
use std::sync::Arc;

pub const MAX_ROWS: u64 = 5000;
const CSS: &str = "body{font:11px 'Segoe UI','Helvetica Neue',Arial,sans-serif;color:#111;margin:24px}h1{font-size:18px;margin:0 0 2px}h2{font-size:14px;margin:18px 0 4px;break-after:avoid}.info{color:#555;margin:0 0 12px}table{border-collapse:collapse;width:100%}thead{display:table-header-group}tr{break-inside:avoid}th,td{border:1px solid #bbb;padding:3px 6px;text-align:left;vertical-align:top;overflow-wrap:anywhere}th{background:#eee}td.n{text-align:right;font-variant-numeric:tabular-nums}td.v{color:#777;font-style:italic}pre{font:11px Consolas,Menlo,monospace;white-space:pre-wrap;overflow-wrap:anywhere;background:#f6f6f6;border:1px solid #ddd;padding:8px}pre b{color:#1447a6;font-weight:600}pre i{color:#1e6b2e;font-style:normal}pre s{color:#666;text-decoration:none}svg{width:100%;height:auto}@media print{body{margin:0}pre{background:none}}";

pub fn page(title: &str, info: &str, body: &str, landscape: bool) -> String {
    format!(
        "<!DOCTYPE html>\n<html><head><meta charset=\"utf-8\"><title>{0}</title><style>@page{{size:A4 {1};margin:12mm}}{CSS}</style></head><body><h1>{0}</h1><p class=\"info\">{2}</p>\n{body}\n<script>addEventListener('load',()=>setTimeout(print,250))</script></body></html>\n",
        esc(title),
        if landscape { "landscape" } else { "portrait" },
        esc(info)
    )
}

pub fn table(cols: &[String], rows: &[Row], order: &[usize], text: &dyn Fn(usize, usize, &Cell) -> String) -> String {
    let mut o = String::from("<table><thead><tr>");
    for &c in order {
        let _ = write!(o, "<th>{}</th>", esc(&cols[c]));
    }
    o += "</tr></thead><tbody>\n";
    for (i, r) in rows.iter().enumerate() {
        o += "<tr>";
        for &c in order {
            let Some(x) = r.cells.get(c) else { continue };
            let k = match x {
                Cell::Null | Cell::Blob(_) | Cell::Big { text: false, .. } => " class=\"v\"",
                x if x.is_numeric() => " class=\"n\"",
                _ => "",
            };
            let _ = write!(o, "<td{k}>{}</td>", esc(&text(c, i, x)));
        }
        o += "</tr>\n";
    }
    o + "</tbody></table>"
}

pub fn code(s: &str) -> String {
    let mut o = String::from("<pre>");
    let mut end = 0;
    for (t, r) in sql::tokenize(s) {
        o += &esc(&s[end..r.start]);
        end = r.end;
        let x = esc(&s[r]);
        match t {
            Tok::Keyword => o += &format!("<b>{x}</b>"),
            Tok::Str | Tok::Num => o += &format!("<i>{x}</i>"),
            Tok::Comment => o += &format!("<s>{x}</s>"),
            _ => o += &x,
        }
    }
    o + &esc(&s[end..]) + "</pre>"
}

pub fn structure(s: &Schema) -> String {
    let mut o = String::new();
    for t in s.tables.iter().filter(|t| !t.name.starts_with("sqlite_") && t.kind != Kind::Shadow) {
        let _ = write!(o, "<h2>{}{}</h2>", esc(&if t.db == "main" { t.name.clone() } else { format!("{}.{}", t.db, t.name) }), if t.kind == Kind::View { tr(" (vue)") } else { "" });
        o += "<table><thead><tr>";
        for h in [tr("Colonne"), "Type", tr("Clé"), "NOT NULL", tr("Par défaut"), tr("Référence")] {
            let _ = write!(o, "<th>{h}</th>");
        }
        o += "</tr></thead><tbody>";
        for c in &t.columns {
            let f = t.fks.iter().find(|f| f.from.contains(&c.name)).map_or(String::new(), |f| format!("{}({})", f.table, f.to.join(", ")));
            let _ = write!(o, "<tr><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td></tr>", esc(&c.name), esc(&c.decl), if c.pk > 0 { "PK" } else { "" }, if c.notnull { tr("Oui") } else { "" }, esc(c.default.as_deref().unwrap_or("")), esc(&f));
        }
        o += "</tbody></table>";
        for i in s.indexes_of(&t.db, &t.name).filter(|i| !i.sql.is_empty()) {
            o += &code(&i.sql);
        }
        for g in s.triggers.iter().filter(|g| g.db == t.db && g.table.eq_ignore_ascii_case(&t.name)) {
            o += &code(&g.sql);
        }
        if t.kind == Kind::View {
            o += &code(&t.sql);
        }
    }
    o
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum What {
    Data,
    Result,
    Script,
    Structure,
    Diagram,
}

fn base(db: &Db) -> String {
    db.path.as_ref().and_then(|p| p.file_name()).map_or(tr("Base en mémoire").into(), |n| n.to_string_lossy().to_string())
}
fn info(db: &Db, shown: u64, total: u64) -> String {
    let n = count(total, tr("ligne"));
    if total > shown { trf!("{} · {n}, seules les {shown} premières sont imprimées", "{} · {n}, only the first {shown} are printed", base(db)) } else { format!("{} · {n}", base(db)) }
}

pub fn start(app: &mut App, what: What) {
    let App { db, sh, .. } = app;
    let Some(db) = db else { return };
    match what {
        What::Structure => {
            let h = page(&base(db), tr("Structure de la base"), &structure(&db.schema), false);
            deliver(sh, h);
        }
        What::Diagram => {
            let mut fresh = Diagram::default();
            let svg = db.diagram.export(&db.schema, &base(db), &mut fresh);
            let svg = svg.split_once("?>").map_or(svg.as_str(), |x| x.1);
            deliver(sh, page(&base(db), tr("Diagramme"), svg, true));
        }
        What::Script => {
            let Some(t) = db.sql.tabs.get(db.sql.cur).filter(|t| !t.text.trim().is_empty()) else { return sh.err(tr("Aucun SQL à imprimer")) };
            let h = page(&t.name, &base(db), &code(&t.text), false);
            deliver(sh, h);
        }
        What::Result => {
            let Some(s) = db.sql.current_spool() else { return sh.err(tr("Aucun résultat à imprimer")) };
            let (total, i) = (s.len(), info(db, MAX_ROWS, s.len()));
            let job = crate::db::engine::background(tr("Impression"), move |_| {
                let rows = view::spool_rows_full(&s, 0, total.min(MAX_ROWS))?;
                let order: Vec<usize> = (0..s.columns.len()).collect();
                Ok(page(tr("Résultat SQL"), &i, &table(&s.columns, &rows, &order, &|_, _, c| c.edit_or_short()), order.len() > 6))
            });
            sh.then(job, finish);
        }
        What::Data => {
            let Some(v) = db.browse.view.as_ref().filter(|v| v.rows() > 0) else { return sh.err(tr("Aucune donnée à imprimer")) };
            let (t, total) = (v.table.clone(), v.rows());
            let i = info(db, MAX_ROWS, total);
            let exprs = db.browse.expr_list();
            let job = v.fetch_range(0, total.min(MAX_ROWS));
            sh.then(job, move |app, r| {
                let App { db, sh, .. } = app;
                let (rows, db) = match (r, db) {
                    (Ok(r), Some(db)) => (r, db),
                    (Err(e), _) => return sh.err(e.0),
                    _ => return,
                };
                let shared: Vec<Arc<Row>> = rows.iter().cloned().map(Arc::new).collect();
                let t2 = t.clone();
                let job = db.engine.read(tr("Impression"), move |c, _| if exprs.is_empty() { Ok(vec![]) } else { view::eval_formats(c, &t2, &exprs, &shared) });
                sh.then(job, move |app, r| {
                    let App { db, sh, .. } = app;
                    let (Ok(v), Some(db)) = (r, db) else { return sh.err(tr("Impression impossible")) };
                    let order = db.browse.grid.order.clone();
                    let cols: Vec<String> = t.columns.iter().map(|c| c.name.clone()).collect();
                    if order.iter().any(|&c| c >= cols.len()) {
                        return;
                    }
                    let h = page(&t.name, &i, &table(&cols, &rows, &order, &|c, r, x| db.browse.show_value(c, r, x, &v)), order.len() > 6);
                    deliver(sh, h);
                });
            });
        }
    }
}
fn finish(app: &mut App, r: Res<String>) {
    match r {
        Ok(h) => deliver(&mut app.sh, h),
        Err(e) => app.sh.err(e.0),
    }
}
fn deliver(sh: &mut Sh, html: String) {
    let r = (|| -> Res<std::path::PathBuf> {
        let dir = match &sh.temp {
            Some(d) => d.path().to_path_buf(),
            None => sh.temp.insert(tempfile::Builder::new().prefix("gigalite-").tempdir()?).path().to_path_buf(),
        };
        let p = dir.join(format!("impression-{}.html", sh.printed.len() + 1));
        std::fs::write(&p, html)?;
        Ok(p)
    })();
    match r {
        Ok(p) => {
            if !sh.headless {
                if let Err(e) = open::that_detached(&p) {
                    return sh.err(e.to_string());
                }
            }
            sh.printed.push(p);
            sh.ok(tr("Aperçu ouvert dans votre navigateur, avec la fenêtre d'impression"));
        }
        Err(e) => sh.err(e.0),
    }
}
