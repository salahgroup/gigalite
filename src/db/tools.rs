use crate::lang::{tr, trf};
use super::engine::{Ctx, Pool, begin};
use super::schema::{Kind, Schema, Table};
use super::spool::Spool;
use super::{Cell, Error, Res, RowKey, literal, qid, qstr};
use rusqlite::Connection;
use rusqlite::types::{Value, ValueRef};
use std::collections::HashMap;
use std::ops::Range;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[derive(Clone)]
pub enum Outcome {
    Rows(Arc<Spool>),
    Changes(u64),
    Done,
}
#[derive(Clone)]
pub struct StmtResult {
    pub sql: String,
    pub range: Range<usize>,
    pub outcome: Outcome,
    pub time: Option<Duration>,
    pub note: Option<String>,
}
#[derive(Default)]
pub struct Script {
    pub results: Vec<StmtResult>,
    pub error: Option<(Range<usize>, String)>,
}
pub const NEEDS_MAIN: &str = "\u{1}main";

pub fn looks_readonly(sql: &str) -> bool {
    super::sql::split(sql).into_iter().all(|r| matches!(super::sql::first_word(&sql[r]).as_str(), "SELECT" | "WITH" | "VALUES" | "EXPLAIN"))
}

pub fn run_script(c: &Connection, ctx: &Ctx, sql: &str, params: &HashMap<String, String>, limit: Option<u64>, reader: Option<Option<&super::engine::Pool>>, out: &Mutex<Script>) -> Res<()> {
    let parts = super::sql::split(sql);
    if reader.is_some() {
        for r in &parts {
            if c.prepare(&sql[r.clone()]).is_ok_and(|s| !s.readonly()) {
                return Err(NEEDS_MAIN.into());
            }
        }
    }
    let total = parts.len() as u64;
    for (k, r) in parts.into_iter().enumerate() {
        ctx.check()?;
        ctx.progress(k as u64, if total > 1 { total } else { 0 });
        let s = &sql[r.clone()];
        if let Err(e) = one(c, ctx, s, r.clone(), params, limit, reader.flatten(), out) {
            out.lock().unwrap().error = Some((r, e.0.clone()));
            return Err(e);
        }
        super::engine::wake();
    }
    Ok(())
}

fn one(c: &Connection, ctx: &Ctx, s: &str, range: Range<usize>, params: &HashMap<String, String>, limit: Option<u64>, pool: Option<&super::engine::Pool>, out: &Mutex<Script>) -> Res<()> {
    if super::engine::sorts(c, s) { super::engine::sorting(c, || statement(c, ctx, s, range, params, limit, pool, out)) } else { statement(c, ctx, s, range, params, limit, pool, out) }
}
fn statement(c: &Connection, ctx: &Ctx, s: &str, range: Range<usize>, params: &HashMap<String, String>, limit: Option<u64>, pool: Option<&super::engine::Pool>, out: &Mutex<Script>) -> Res<()> {
    let t0 = Instant::now();
    let push = |outcome, time, note: Option<&str>| {
        out.lock().unwrap().results.push(StmtResult { sql: s.into(), range: range.clone(), outcome, time, note: note.map(Into::into) });
    };
    let w = super::sql::first_word(s);
    let pending = !c.is_autocommit();
    match w.as_str() {
        "BEGIN" if pending => {
            push(Outcome::Done, Some(t0.elapsed()), Some(tr("Ignoré : une transaction est déjà ouverte")));
            return Ok(());
        }
        "VACUUM" if pending => return Err(tr("VACUUM est impossible tant que des modifications sont en attente : enregistrez ou annulez-les").into()),
        _ => {}
    }
    if w == "ATTACH" && super::sql::holds_key(s) {
        super::engine::secret(c)?;
    }
    let mut st = c.prepare(s)?;
    let control = matches!(w.as_str(), "BEGIN" | "COMMIT" | "END" | "ROLLBACK" | "SAVEPOINT" | "RELEASE" | "VACUUM" | "ATTACH" | "DETACH" | "PRAGMA");
    if !st.readonly() && !control {
        begin(c)?;
    }
    for i in 1..=st.parameter_count() {
        let v = st.parameter_name(i).and_then(|n| params.get(n)).or_else(|| params.get(&format!("?{i}")));
        match v {
            Some(v) if v.parse::<i64>().is_ok() => st.raw_bind_parameter(i, v.parse::<i64>().unwrap())?,
            Some(v) if v.parse::<f64>().is_ok_and(f64::is_finite) => st.raw_bind_parameter(i, v.parse::<f64>().unwrap())?,
            Some(v) if !v.eq_ignore_ascii_case("null") => st.raw_bind_parameter(i, v)?,
            _ => {}
        }
    }
    if st.column_count() > 0 {
        let readonly = st.readonly();
        let show = |sp| push(Outcome::Rows(sp), None, None);
        let names = |st: &rusqlite::Statement<'_>| st.column_names().map(|s| s.to_string()).collect::<Vec<_>>();
        let whole = match pool.and_then(|p| Some((p, super::view::split_agg(c, s)?))) {
            Some((p, (x, k))) => super::view::aggregate(c, ctx, p, &x, &k)?,
            None => None,
        };
        if let Some(v) = whole {
            super::view::row_to_spool(&v, names(&st), |sp| push(Outcome::Rows(sp), Some(t0.elapsed()), None))?;
            return Ok(());
        }
        let r = match pool.and_then(|p| Some((p, super::view::split_rows(c, s)?))) {
            Some((p, x)) => super::view::scan_to_spool(c, ctx, p, &x, names(&st), limit, show),
            None => super::view::run_to_spool(ctx, &mut st, limit.filter(|_| readonly), show).map(|_| ()),
        };
        if let Some(x) = out.lock().unwrap().results.last_mut() {
            x.time = Some(t0.elapsed());
        }
        r?;
    } else {
        let before = c.total_changes();
        st.raw_execute()?;
        let n = c.total_changes() - before;
        push(if matches!(w.as_str(), "INSERT" | "UPDATE" | "DELETE" | "REPLACE" | "WITH") { Outcome::Changes(n) } else { Outcome::Done }, Some(t0.elapsed()), None);
    }
    Ok(())
}

#[derive(Debug, Clone)]
pub struct PlanNode {
    pub depth: usize,
    pub detail: String,
    pub level: u8,
    pub advice: Option<String>,
}
pub fn explain(c: &Connection, sql: &str) -> Res<Vec<PlanNode>> {
    let mut q = c.prepare(&format!("EXPLAIN QUERY PLAN {sql}"))?;
    let rows = q.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?, r.get::<_, String>(3)?)))?.collect::<Result<Vec<_>, _>>()?;
    let mut depth: HashMap<i64, usize> = HashMap::new();
    Ok(rows
        .into_iter()
        .map(|(id, parent, d)| {
            let k = depth.get(&parent).map_or(0, |x| x + 1);
            depth.insert(id, k);
            let (level, advice) = if d.contains("AUTOMATIC") {
                (2, Some(tr("SQLite construit un index temporaire à chaque exécution : créez-le une fois pour toutes.").into()))
            } else if d.contains("TEMP B-TREE") {
                (2, Some(tr("Tri temporaire : un index sur les colonnes de tri ou de regroupement l'éviterait.").into()))
            } else if d.starts_with("SCAN") && !d.contains("CONSTANT ROW") && !d.contains("INDEX") {
                (2, Some(tr("Toute la table est lue : un index sur les colonnes filtrées accélérerait la requête.").into()))
            } else if d.starts_with("SCAN") {
                (1, None)
            } else if d.starts_with("SEARCH") {
                (0, None)
            } else {
                (1, None)
            };
            PlanNode { depth: k, detail: d, level, advice }
        })
        .collect())
}

#[derive(Clone)]
pub struct Hit {
    pub db: String,
    pub table: String,
    pub column: usize,
    pub key: RowKey,
    pub text: String,
}
pub fn search_all(c: &Connection, ctx: &Ctx, pool: Option<&Pool>, tables: Vec<Table>, needle: &str, per_table: usize, out: &Mutex<Vec<Hit>>) -> Res<()> {
    let next = std::sync::atomic::AtomicUsize::new(0);
    let pat = qstr(&format!("%{}%", needle.replace('\\', "\\\\").replace('%', "\\%").replace('_', "\\_")));
    let low = needle.to_lowercase();
    let run = |c: &Connection| -> Res<()> {
        loop {
            let i = next.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            let Some(t) = tables.get(i) else { return Ok(()) };
            ctx.check()?;
            ctx.progress(i as u64, tables.len() as u64);
            ctx.msg(t.name.clone());
            let w: Vec<String> = t.columns.iter().map(|x| format!("{} LIKE {pat} ESCAPE '\\'", qid(&x.name))).collect();
            if w.is_empty() {
                continue;
            }
            let sql = format!("SELECT {},* FROM {} WHERE {} LIMIT {per_table}", t.rowid.unwrap_or("NULL"), t.full_name(), w.join(" OR "));
            let Ok(mut st) = c.prepare(&sql) else { continue };
            let mut rows = st.query([])?;
            while let Some(r) = rows.next()? {
                for k in 0..t.columns.len() {
                    let v = r.get_ref(k + 1)?;
                    if matches!(v, ValueRef::Null) {
                        continue;
                    }
                    let s = super::display(v);
                    let l = s.to_lowercase();
                    if let Some(p) = l.find(&low) {
                        let from = l[..p].chars().count().saturating_sub(30);
                        let key = r.get::<_, Option<i64>>(0)?.map_or(RowKey::None, RowKey::Rowid);
                        let text: String = s.chars().skip(from).take(160).map(|c| if c.is_control() { ' ' } else { c }).collect();
                        out.lock().unwrap().push(Hit { db: t.db.clone(), table: t.name.clone(), column: k, key, text });
                    }
                }
            }
            super::engine::wake();
        }
    };
    let extra = pool.map_or(0, |_| std::thread::available_parallelism().map_or(1, |x| x.get()).min(8).min(tables.len().max(1)) - 1);
    std::thread::scope(|s| {
        let hs: Vec<_> = (0..extra)
            .map(|_| {
                s.spawn(|| {
                    let mut c = pool.unwrap().get()?;
                    c.bind(ctx)?;
                    run(&c)
                })
            })
            .collect();
        let mut r = run(c);
        for h in hs {
            r = r.and(h.join().unwrap_or_else(|_| Err(tr("Erreur interne").into())));
        }
        r
    })
}

#[derive(Debug, Clone)]
pub struct Space {
    pub name: String,
    pub table: Option<String>,
    pub bytes: u64,
    pub payload: u64,
    pub unused: u64,
    pub pages: u64,
    pub entries: u64,
}
pub struct SpaceReport {
    pub page_size: u64,
    pub page_count: u64,
    pub free_pages: u64,
    pub items: Vec<Space>,
}
pub fn space(c: &Connection, s: &Schema, db: &str) -> Res<SpaceReport> {
    let p = |n: &str| c.query_row(&format!("PRAGMA {}.{n}", qid(db)), [], |r| r.get::<_, i64>(0)).map(|x| x as u64);
    let (page_size, page_count, free_pages) = (p("page_size")?, p("page_count")?, p("freelist_count")?);
    let mut q = c.prepare(&format!("SELECT name, pgsize, payload, unused, pageno, ncell FROM dbstat({}, 1)", qstr(db)))?;
    let mut items = q
        .query_map([], |r| {
            let u = |i| r.get::<_, Option<i64>>(i).map(|x| x.unwrap_or(0) as u64);
            Ok(Space { name: r.get(0)?, table: None, bytes: u(1)?, payload: u(2)?, unused: u(3)?, pages: u(4)?, entries: u(5)? })
        })?
        .collect::<Result<Vec<_>, _>>()?;
    for i in &mut items {
        i.table = s.indexes.iter().find(|x| x.db == db && x.name == i.name).map(|x| x.table.clone());
    }
    items.sort_by_key(|x| std::cmp::Reverse(x.bytes));
    Ok(SpaceReport { page_size, page_count, free_pages, items })
}

pub struct Profile {
    pub column: String,
    pub rows: u64,
    pub sampled: bool,
    pub nulls: u64,
    pub distinct: u64,
    pub types: Vec<(String, u64)>,
    pub min: Cell,
    pub max: Cell,
    pub avg: Option<f64>,
    pub avg_len: Option<f64>,
    pub max_len: Option<u64>,
    pub top: Vec<(Cell, u64)>,
    pub histogram: Vec<(f64, u64)>,
    pub bin: f64,
}
pub fn profile(c: &Connection, ctx: &Ctx, t: &Table, col: usize, filter: &str, sample: Option<u64>) -> Res<Profile> {
    let n = qid(&t.columns[col].name);
    let w = if filter.is_empty() { String::new() } else { format!(" WHERE {filter}") };
    let src = match sample {
        Some(k) => format!("(SELECT {n} AS v FROM {}{w} LIMIT {k})", t.full_name()),
        None => format!("(SELECT {n} AS v FROM {}{w})", t.full_name()),
    };
    ctx.msg(tr("Statistiques générales"));
    let (rows, nulls, min, max, avg, avg_len, max_len, lo, hi) = c.query_row(
        &format!(
            "SELECT count(*), count(*)-count(v), min(v), max(v), avg(CASE WHEN typeof(v) IN('integer','real') THEN v END), avg(length(v)), max(octet_length(v)), \
             min(CASE WHEN typeof(v) IN('integer','real') THEN v END), max(CASE WHEN typeof(v) IN('integer','real') THEN v END) FROM {src}"
        ),
        [],
        |r| {
            Ok((
                r.get::<_, i64>(0)? as u64,
                r.get::<_, i64>(1)? as u64,
                Cell::from_ref(r.get_ref(2)?),
                Cell::from_ref(r.get_ref(3)?),
                r.get::<_, Option<f64>>(4)?,
                r.get::<_, Option<f64>>(5)?,
                r.get::<_, Option<i64>>(6)?.map(|x| x as u64),
                r.get::<_, Option<f64>>(7)?,
                r.get::<_, Option<f64>>(8)?,
            ))
        },
    )?;
    ctx.check()?;
    ctx.msg(tr("Répartition des types"));
    let types = c.prepare(&format!("SELECT typeof(v), count(*) FROM {src} GROUP BY 1 ORDER BY 2 DESC"))?.query_map([], |r| Ok((r.get(0)?, r.get::<_, i64>(1)? as u64)))?.collect::<Result<_, _>>()?;
    ctx.msg(tr("Valeurs distinctes"));
    let distinct = c.query_row(&format!("SELECT count(DISTINCT v) FROM {src}"), [], |r| r.get::<_, i64>(0))? as u64;
    ctx.msg(tr("Valeurs les plus fréquentes"));
    let top = c.prepare(&format!("SELECT v, count(*) FROM {src} GROUP BY v ORDER BY 2 DESC LIMIT 20"))?.query_map([], |r| Ok((Cell::from_ref(r.get_ref(0)?), r.get::<_, i64>(1)? as u64)))?.collect::<Result<_, _>>()?;
    let (mut histogram, mut bin) = (vec![], 0.0);
    if let (Some(lo), Some(hi)) = (lo, hi) {
        if hi > lo && (hi - lo).is_finite() {
            ctx.msg(tr("Histogramme"));
            const N: usize = 40;
            bin = (hi - lo) / N as f64;
            histogram = (0..N).map(|i| (lo + bin * i as f64, 0)).collect();
            let mut q = c.prepare(&format!("SELECT min({},CAST((v-?1)/?2 AS INTEGER)), count(*) FROM {src} WHERE typeof(v) IN('integer','real') GROUP BY 1", N - 1))?;
            let mut rows = q.query([lo, bin])?;
            while let Some(r) = rows.next()? {
                histogram[r.get::<_, i64>(0)?.clamp(0, N as i64 - 1) as usize].1 += r.get::<_, i64>(1)? as u64;
            }
        }
    }
    Ok(Profile { column: t.columns[col].name.clone(), rows, sampled: sample.is_some_and(|k| rows >= k), nulls, distinct, types, min, max, avg, avg_len, max_len, top, histogram, bin })
}

#[derive(Debug, Clone, Default)]
pub struct TableDiff {
    pub table: String,
    pub schema: &'static str,
    pub added: u64,
    pub removed: u64,
    pub changed: u64,
    pub same: u64,
    pub note: Option<String>,
}
fn cmp_values(a: &[Value], b: &[Value]) -> std::cmp::Ordering {
    use std::cmp::Ordering::*;
    let rank = |v: &Value| match v {
        Value::Null => 0,
        Value::Integer(_) | Value::Real(_) => 1,
        Value::Text(_) => 2,
        Value::Blob(_) => 3,
    };
    for (x, y) in a.iter().zip(b) {
        let o = match (x, y) {
            (Value::Integer(p), Value::Integer(q)) => p.cmp(q),
            (Value::Integer(p), Value::Real(q)) => (*p as f64).total_cmp(q),
            (Value::Real(p), Value::Integer(q)) => p.total_cmp(&(*q as f64)),
            (Value::Real(p), Value::Real(q)) => p.total_cmp(q),
            (Value::Text(p), Value::Text(q)) => p.as_bytes().cmp(q.as_bytes()),
            (Value::Blob(p), Value::Blob(q)) => p.cmp(q),
            _ => rank(x).cmp(&rank(y)),
        };
        if o != Equal {
            return o;
        }
    }
    Equal
}
pub fn compare(a: &Connection, b: &Connection, ctx: &Ctx, data: bool, mut script: Option<&mut dyn std::io::Write>, out: &Mutex<Vec<TableDiff>>) -> Res<()> {
    let (sa, sb) = (Schema::load(a)?, Schema::load(b)?);
    let list = |s: &Schema| -> Vec<Table> { s.tables.iter().filter(|t| t.db == "main" && matches!(t.kind, Kind::Table | Kind::View) && !t.name.starts_with("sqlite_")).cloned().collect() };
    let (ta, tb) = (list(&sa), list(&sb));
    let mut names: Vec<&str> = ta.iter().chain(&tb).map(|t| t.name.as_str()).collect();
    names.sort_unstable();
    names.dedup();
    let total = names.len() as u64;
    if let Some(w) = &mut script {
        writeln!(w, "PRAGMA foreign_keys=OFF;\nBEGIN;")?;
    }
    for (k, name) in names.into_iter().enumerate() {
        ctx.check()?;
        ctx.progress(k as u64, total);
        ctx.msg(name);
        let (x, y) = (ta.iter().find(|t| t.name == name), tb.iter().find(|t| t.name == name));
        let mut d = TableDiff { table: name.into(), ..Default::default() };
        match (x, y) {
            (Some(x), None) => {
                d.schema = "absente de l'autre base";
                if let Some(w) = &mut script {
                    writeln!(w, "DROP {} {};", if x.kind == Kind::View { "VIEW" } else { "TABLE" }, qid(name))?;
                }
            }
            (None, Some(y)) => {
                d.schema = "nouvelle dans l'autre base";
                if let Some(w) = &mut script {
                    writeln!(w, "{};", y.sql)?;
                }
                if data && y.kind == Kind::Table {
                    let cols: Vec<String> = y.columns.iter().filter(|c| !c.generated()).map(|c| qid(&c.name)).collect();
                    let mut q = b.prepare(&format!("SELECT {} FROM {}", cols.join(","), y.full_name()))?;
                    let mut rows = q.query([])?;
                    while let Some(r) = rows.next()? {
                        d.added += 1;
                        if let Some(w) = &mut script {
                            let v: Vec<String> = (0..cols.len()).map(|i| r.get_ref(i).map(literal)).collect::<Result<_, _>>()?;
                            writeln!(w, "INSERT INTO {}({}) VALUES({});", qid(name), cols.join(","), v.join(","))?;
                        }
                    }
                }
            }
            (Some(x), Some(y)) => {
                let cols = |t: &Table| t.columns.iter().map(|c| (c.name.to_lowercase(), c.decl.to_uppercase(), c.notnull, c.pk, c.default.clone())).collect::<Vec<_>>();
                d.schema = if x.sql == y.sql {
                    "identique"
                } else if cols(x) == cols(y) {
                    "définition différente, mêmes colonnes"
                } else {
                    "colonnes différentes"
                };
                if d.schema == "colonnes différentes" {
                    d.note = Some(tr("Structure à adapter à la main ; données non comparées").into());
                    if let Some(w) = &mut script {
                        writeln!(w, "{}", trf!("-- « {name} » : structure différente, à adapter à la main", "-- “{name}”: different structure, to be adapted by hand"))?;
                    }
                } else if data && x.kind == Kind::Table {
                    compare_table(a, b, ctx, x, y, &mut d, &mut script)?;
                }
            }
            (None, None) => unreachable!(),
        }
        out.lock().unwrap().push(d);
        super::engine::wake();
    }
    if let Some(w) = &mut script {
        writeln!(w, "COMMIT;")?;
    }
    Ok(())
}
fn compare_table(a: &Connection, b: &Connection, ctx: &Ctx, x: &Table, y: &Table, d: &mut TableDiff, script: &mut Option<&mut dyn std::io::Write>) -> Res<()> {
    let mut keys: Vec<String> = x.pk_cols().iter().map(|&i| qid(&x.columns[i].name)).collect();
    if keys.is_empty() {
        keys.push(x.rowid.ok_or(tr("Table sans clé"))?.into());
        d.note = Some(tr("Sans clé primaire : comparée par rowid").into());
    }
    let cols: Vec<String> = x.columns.iter().filter(|c| !c.generated()).map(|c| qid(&c.name)).collect();
    let nk = keys.len();
    let alias = x.rowid_alias().is_some() || x.pk_cols().is_empty();
    let ord = keys.iter().map(|k| if alias { k.clone() } else { format!("{k} COLLATE BINARY") }).collect::<Vec<_>>().join(",");
    let sql = |t: &Table| format!("SELECT {},{} FROM {} ORDER BY {ord}", keys.join(","), cols.join(","), t.full_name());
    let (mut qa, mut qb) = (a.prepare(&sql(x))?, b.prepare(&sql(y))?);
    let (mut ra, mut rb) = (qa.query([])?, qb.query([])?);
    let n = nk + cols.len();
    let read = |r: &mut rusqlite::Rows<'_>| -> Res<Option<Vec<Value>>> {
        Ok(match r.next()? {
            Some(r) => Some((0..n).map(|i| r.get(i)).collect::<Result<_, _>>()?),
            None => None,
        })
    };
    let wh = |r: &[Value]| keys.iter().zip(r).map(|(k, v)| format!("{k} IS {}", literal(v.into()))).collect::<Vec<_>>().join(" AND ");
    let name = qid(&x.name);
    let rowid_key = x.pk_cols().is_empty();
    let (mut p, mut q) = (read(&mut ra)?, read(&mut rb)?);
    let mut count = 0u64;
    loop {
        count += 1;
        if count % 4096 == 0 {
            ctx.check()?;
            ctx.msg(trf!("{} : {} lignes", "{}: {} rows", x.name, super::thousands(count)));
        }
        let o = match (&p, &q) {
            (None, None) => return Ok(()),
            (Some(_), None) => std::cmp::Ordering::Less,
            (None, Some(_)) => std::cmp::Ordering::Greater,
            (Some(p), Some(q)) => cmp_values(&p[..nk], &q[..nk]),
        };
        match o {
            std::cmp::Ordering::Less => {
                d.removed += 1;
                if let Some(w) = script {
                    writeln!(w, "DELETE FROM {name} WHERE {};", wh(p.as_ref().unwrap()))?;
                }
                p = read(&mut ra)?;
            }
            std::cmp::Ordering::Greater => {
                d.added += 1;
                if let Some(w) = script {
                    let r = q.as_ref().unwrap();
                    let from = if rowid_key { 0 } else { nk };
                    let mut c = cols.clone();
                    if rowid_key {
                        c.insert(0, keys[0].clone());
                    }
                    writeln!(w, "INSERT INTO {name}({}) VALUES({});", c.join(","), r[from..].iter().map(|v| literal(v.into())).collect::<Vec<_>>().join(","))?;
                }
                q = read(&mut rb)?;
            }
            std::cmp::Ordering::Equal => {
                let (r, s) = (p.as_ref().unwrap(), q.as_ref().unwrap());
                if r[nk..] == s[nk..] {
                    d.same += 1;
                } else {
                    d.changed += 1;
                    if let Some(w) = script {
                        let set: Vec<String> = (0..cols.len()).filter(|&i| r[nk + i] != s[nk + i]).map(|i| format!("{}={}", cols[i], literal((&s[nk + i]).into()))).collect();
                        writeln!(w, "UPDATE {name} SET {} WHERE {};", set.join(","), wh(r))?;
                    }
                }
                p = read(&mut ra)?;
                q = read(&mut rb)?;
            }
        }
    }
}

pub fn check(c: &Connection, pragma: &str) -> Res<Vec<String>> {
    let mut q = c.prepare(&format!("PRAGMA {pragma}"))?;
    let n = q.column_count();
    let mut rows = q.query([])?;
    let mut v = vec![];
    while let Some(r) = rows.next()? {
        let cells: Vec<String> = (0..n).map(|i| r.get_ref(i).map(|x| Cell::from_ref(x).short())).collect::<Result<_, _>>()?;
        v.push(cells.join(" · "));
    }
    Ok(v)
}

pub fn backup(c: &Connection, ctx: &Ctx, path: &std::path::Path, key: Option<&super::engine::KeySpec>) -> Res<()> {
    use rusqlite::backup::StepResult;
    let mut dst = Connection::open(path)?;
    if let Some(k) = key {
        dst.execute_batch(&format!("PRAGMA key={}", k.literal()))?;
    }
    let b = rusqlite::backup::Backup::new(c, &mut dst)?;
    loop {
        ctx.check()?;
        match b.step(2048)? {
            StepResult::Done => return Ok(()),
            StepResult::Busy | StepResult::Locked => std::thread::sleep(Duration::from_millis(50)),
            _ => {}
        }
        let p = b.progress();
        ctx.progress((p.pagecount - p.remaining) as u64, p.pagecount as u64);
    }
}

pub fn export_encrypted(c: &Connection, path: &std::path::Path, key: Option<&super::engine::KeySpec>) -> Res<()> {
    if !c.is_autocommit() {
        return Err(tr("Enregistrez ou annulez d'abord les modifications en attente").into());
    }
    if path.exists() {
        return Err(tr("Le fichier de destination existe déjà").into());
    }
    std::fs::File::create_new(path)?;
    let k = key.map_or("''".to_string(), super::engine::KeySpec::literal);
    c.execute_batch(&format!("ATTACH {} AS gl_export KEY {k};", qstr(&path.to_string_lossy())))?;
    let r = c.query_row("SELECT sqlcipher_export('gl_export')", [], |_| Ok(())).map_err(Error::from);
    let v: i64 = c.query_row("PRAGMA main.user_version", [], |r| r.get(0))?;
    let r = r.and_then(|()| Ok(c.execute_batch(&format!("PRAGMA gl_export.user_version={v}"))?));
    c.execute_batch("DETACH gl_export")?;
    if r.is_err() {
        let _ = std::fs::remove_file(path);
    }
    r
}
