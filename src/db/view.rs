use crate::lang::{tr, trf};
use super::engine::{Ctx, Engine, Job, Pool, big_marker};
use super::schema::{Column, Kind, Table};
use super::spool::{I64List, Spool};
use super::{CELL_INLINE, Cell, PREVIEW, Res, Row, RowKey, qid, qstr};
use rusqlite::types::{Value, ValueRef};
use rusqlite::{Connection, OptionalExtension, params_from_iter};
use std::collections::{BTreeMap, HashMap};
use std::io::Read;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::SeqCst};
use std::sync::{Arc, Mutex};

const BLOCK: u64 = 4096;
pub const PAGE: u64 = 128;
const AHEAD: u64 = 8;

#[derive(Debug, Clone, Default, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Query {
    pub filters: Vec<String>,
    pub global: String,
    pub where_sql: String,
    pub sort: Vec<(usize, bool)>,
}

fn number(s: &str) -> Option<String> {
    let t = s.trim();
    let ok = t.starts_with(|c: char| c.is_ascii_digit() || c == '-' || c == '.' || c == '+') && t.parse::<f64>().is_ok_and(f64::is_finite);
    ok.then(|| t.trim_start_matches('+').to_string())
}
fn lit(s: &str) -> String {
    number(s).unwrap_or_else(|| qstr(s))
}
fn like(s: &str) -> String {
    let e = s.replace('\\', "\\\\").replace('%', "\\%").replace('_', "\\_");
    format!("LIKE {} ESCAPE '\\'", qstr(&format!("%{e}%")))
}

pub fn parse_filter(col: &str, f: &str) -> Option<String> {
    let t = f.trim();
    let c = qid(col);
    if t.is_empty() {
        return None;
    }
    let up = t.to_ascii_uppercase();
    if up == "NULL" || up == "=NULL" {
        return Some(format!("{c} IS NULL"));
    }
    if up == "NOT NULL" || up == "<>NULL" || up == "!=NULL" {
        return Some(format!("{c} IS NOT NULL"));
    }
    for op in ["<=", ">=", "<>", "!=", "=", "<", ">"] {
        if let Some(v) = t.strip_prefix(op) {
            return Some(format!("{c} {op} {}", lit(v.trim())));
        }
    }
    if t.len() > 2 && t.starts_with('/') && t.ends_with('/') {
        return Some(format!("{c} REGEXP {}", qstr(&t[1..t.len() - 1])));
    }
    if let Some((a, b)) = t.split_once('~') {
        if !a.trim().is_empty() && !b.trim().is_empty() {
            return Some(format!("{c} BETWEEN {} AND {}", lit(a.trim()), lit(b.trim())));
        }
    }
    if t.contains('%') {
        return Some(format!("{c} LIKE {}", qstr(t)));
    }
    Some(format!("{c} {}", like(t)))
}

impl Query {
    pub fn where_clause(&self, t: &Table) -> String {
        let mut p: Vec<String> = t.columns.iter().zip(&self.filters).filter_map(|(c, f)| parse_filter(&c.name, f)).collect();
        if !self.global.trim().is_empty() {
            let l = like(self.global.trim());
            p.push(format!("({})", t.columns.iter().map(|c| format!("{} {l}", qid(&c.name))).collect::<Vec<_>>().join(" OR ")));
        }
        if !self.where_sql.trim().is_empty() {
            p.push(format!("({}\n)", self.where_sql.trim()));
        }
        p.join(" AND ")
    }
    fn order(&self, t: &Table) -> String {
        let mut v: Vec<String> = self.sort.iter().filter(|s| s.0 < t.columns.len()).map(|(c, d)| format!("{}{}", qid(&t.columns[*c].name), if *d { " DESC" } else { "" })).collect();
        if let Some(r) = t.rowid {
            v.push(format!("{r}{}", if self.sort.last().is_some_and(|s| s.1) { " DESC" } else { "" }));
        }
        v.join(", ")
    }
    pub fn tail(&self, t: &Table) -> String {
        let (w, o) = (self.where_clause(t), self.order(t));
        let mut s = String::new();
        if !w.is_empty() {
            s += &format!(" WHERE {w}");
        }
        if !o.is_empty() {
            s += &format!(" ORDER BY {o}");
        }
        s
    }
    pub fn select(&self, t: &Table, cols: &[usize]) -> String {
        let c = if cols.len() == t.columns.len() { "*".into() } else { cols.iter().map(|&i| qid(&t.columns[i].name)).collect::<Vec<_>>().join(", ") };
        let mut q = self.clone();
        q.sort.retain(|s| s.0 < t.columns.len());
        let tail = if q.sort.is_empty() {
            let w = q.where_clause(t);
            if w.is_empty() { String::new() } else { format!(" WHERE {w}") }
        } else {
            q.tail(t)
        };
        format!("SELECT {c} FROM {}{tail}", t.full_name())
    }
    pub fn is_natural(&self, t: &Table) -> bool {
        t.rowid.is_some() && self.sort.is_empty() && self.where_clause(t).is_empty()
    }
}

fn cell_expr(c: &Column) -> String {
    let n = qid(&c.name);
    format!("CASE WHEN octet_length({n})>{CELL_INLINE} THEN gl_big(typeof({n}),octet_length({n})) ELSE {n} END")
}
fn row_select(t: &Table) -> String {
    let r = t.rowid.unwrap_or("NULL");
    let e: Vec<String> = t.columns.iter().map(cell_expr).collect();
    format!("SELECT {r}{}{} FROM {}", if e.is_empty() { "" } else { "," }, e.join(","), t.full_name())
}

fn read_row(c: &Connection, t: &Table, r: &rusqlite::Row<'_>) -> Res<Row> {
    let rowid: i64 = r.get(0)?;
    let mut cells = Vec::with_capacity(t.columns.len());
    for i in 0..t.columns.len() {
        let v = r.get_ref(i + 1)?;
        cells.push(match v {
            ValueRef::Blob(b) if big_marker(b).is_some() => {
                let (text, len) = big_marker(b).unwrap();
                Cell::Big { text, len, preview: read_prefix(c, t, rowid, i, PREVIEW).unwrap_or_default() }
            }
            v => Cell::from_ref(v),
        });
    }
    Ok(Row { key: RowKey::Rowid(rowid), cells })
}

pub fn read_prefix(c: &Connection, t: &Table, rowid: i64, col: usize, n: usize) -> Res<Vec<u8>> {
    let name = &t.columns[col].name;
    if t.kind != Kind::Virtual && !t.columns[col].generated() {
        if let Ok(mut b) = c.blob_open(t.db.as_str(), t.name.as_str(), name.as_str(), rowid, true) {
            let mut v = vec![0u8; n.min(b.len())];
            b.read_exact(&mut v)?;
            return Ok(v);
        }
    }
    let sql = format!("SELECT substr(CAST({} AS BLOB),1,{n}) FROM {} WHERE {}=?1", qid(name), t.full_name(), t.rowid.unwrap_or("rowid"));
    Ok(c.query_row(&sql, [rowid], |r| r.get::<_, Option<Vec<u8>>>(0))?.unwrap_or_default())
}

#[derive(Debug, Clone, Copy)]
struct Block {
    first: i64,
    start: u64,
}
#[derive(Default)]
pub struct Nat {
    min: i64,
    max: i64,
    est: u64,
    blocks: Vec<Block>,
    covered: u64,
    complete: bool,
}
impl Nat {
    fn rows(&self) -> u64 {
        if self.complete { self.covered } else { self.est.max(self.covered) }
    }
    fn locate(&self, i: u64) -> Option<(i64, u64)> {
        if i >= self.covered {
            return None;
        }
        let b = self.blocks[self.blocks.partition_point(|b| b.start <= i) - 1];
        Some((b.first, i - b.start))
    }
    fn interpolate(&self, i: u64) -> i64 {
        let span = self.max as i128 - self.min as i128;
        (self.min as i128 + span * i as i128 / (self.est.max(2) - 1) as i128).clamp(self.min as i128, self.max as i128) as i64
    }
    fn insert(&mut self, r: i64) {
        self.covered += 1;
        if self.blocks.is_empty() {
            self.blocks.push(Block { first: r, start: 0 });
            return;
        }
        let k = self.blocks.partition_point(|b| b.first <= r);
        if k == 0 {
            self.blocks[0].first = r;
        }
        self.blocks[k.max(1)..].iter_mut().for_each(|b| b.start += 1);
        let last = self.blocks[self.blocks.len() - 1];
        if k == self.blocks.len() && self.covered - 1 - last.start >= BLOCK && r > self.max {
            self.blocks.push(Block { first: r, start: self.covered - 1 });
        }
        self.max = self.max.max(r);
        self.min = self.min.min(r);
    }
    fn delete(&mut self, r: i64) {
        let k = self.blocks.partition_point(|b| b.first <= r);
        if k == 0 || self.covered == 0 {
            return;
        }
        self.covered -= 1;
        self.blocks[k..].iter_mut().for_each(|b| b.start -= 1);
    }
}

#[cfg(windows)]
fn discreet() {
    use windows::Win32::System::Threading::{GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_BELOW_NORMAL};
    let _ = unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL) };
}
#[cfg(not(windows))]
fn discreet() {}

pub(super) fn ordered<T: Send>(
    c: &Connection,
    ctx: &Ctx,
    pool: Option<&Pool>,
    n: usize,
    work: impl Fn(&Connection, usize) -> Res<T> + Sync,
    sink: impl FnMut(T) -> Res<()> + Send,
) -> Res<()> {
    struct Out<T, S> {
        next: usize,
        wait: BTreeMap<usize, T>,
        sink: S,
    }
    let next = AtomicUsize::new(0);
    let out = Mutex::new(Out { next: 0, wait: BTreeMap::new(), sink });
    let run = |c: &Connection| -> Res<()> {
        loop {
            let i = next.fetch_add(1, SeqCst);
            if i >= n {
                return Ok(());
            }
            ctx.check()?;
            let r = work(c, i)?;
            let mut g = out.lock().unwrap();
            let g = &mut *g;
            g.wait.insert(i, r);
            while let Some(r) = g.wait.remove(&g.next) {
                g.next += 1;
                (g.sink)(r)?;
            }
            ctx.progress(g.next as u64, n as u64);
        }
    };
    let extra = pool.map_or(0, |_| std::thread::available_parallelism().map_or(1, |x| x.get()).clamp(2, 12).min(n + 1).saturating_sub(2));
    std::thread::scope(|s| {
        let hs: Vec<_> = (0..extra)
            .map(|_| {
                s.spawn(|| {
                    discreet();
                    let mut c = pool.unwrap().get()?;
                    c.bind(ctx)?;
                    let r = run(&c);
                    if r.is_err() {
                        next.store(n, SeqCst);
                    }
                    r
                })
            })
            .collect();
        let mut r = run(c);
        if r.is_err() {
            next.store(n, SeqCst);
        }
        for h in hs {
            let x = h.join().unwrap_or_else(|_| Err(tr("Erreur interne dans un lecteur parallèle").into()));
            if r.is_ok() {
                r = x;
            }
        }
        r
    })
}

pub(super) fn bounds(c: &Connection, t: &Table) -> Res<Option<(i64, i64)>> {
    let r = t.rowid.unwrap();
    let get = |f: &str| c.query_row(&format!("SELECT {f}({r}) FROM {}", t.full_name()), [], |x| x.get::<_, Option<i64>>(0));
    Ok(match (get("min")?, get("max")?) {
        (Some(a), Some(b)) => Some((a, b)),
        _ => None,
    })
}
pub(super) fn segments(min: i64, max: i64) -> (usize, impl Fn(usize) -> (i64, i64) + Sync) {
    let span = max as i128 - min as i128 + 1;
    let n = (span / 50_000).clamp(1, 4096);
    (n as usize, move |i| {
        let at = |k: usize| min as i128 + span * k as i128 / n;
        (at(i) as i64, (at(i + 1) - 1) as i64)
    })
}

fn build_natural(c: &Connection, ctx: &Ctx, pool: Option<&Pool>, t: &Table, indexed: bool, stat: Option<u64>, st: &Mutex<Nat>) -> Res<()> {
    let r = t.rowid.unwrap();
    let full = t.full_name();
    let Some((min, max)) = bounds(c, t)? else {
        *st.lock().unwrap() = Nat { complete: true, ..Default::default() };
        return Ok(());
    };
    let span = (max as i128 - min as i128 + 1).min(u64::MAX as i128) as u64;
    {
        let mut g = st.lock().unwrap();
        *g = Nat { min, max, est: stat.unwrap_or(span).clamp(1, span), ..Default::default() };
    }
    super::engine::wake();
    if indexed {
        ctx.msg(tr("Comptage des lignes"));
        let n: i64 = c.query_row(&format!("SELECT count(*) FROM {full}"), [], |x| x.get(0))?;
        let mut g = st.lock().unwrap();
        g.est = n.max(1) as u64;
        if n as u64 == span {
            g.blocks = (0..span.div_ceil(BLOCK)).map(|k| Block { first: min + (k * BLOCK) as i64, start: k * BLOCK }).collect();
            g.covered = span;
            g.complete = true;
            return Ok(());
        }
    }
    ctx.msg(tr("Repérage des lignes"));
    let (n, seg) = segments(min, max);
    let sql = format!("SELECT {r} FROM {full} WHERE {r} BETWEEN ?1 AND ?2 ORDER BY {r}");
    let mut last = std::time::Instant::now();
    ordered(
        c,
        ctx,
        pool,
        n,
        |c, i| {
            let (lo, hi) = seg(i);
            let mut q = c.prepare_cached(&sql)?;
            let mut rows = q.query([lo, hi])?;
            let (mut v, mut k) = (vec![], 0u64);
            while let Some(x) = rows.next()? {
                if k % BLOCK == 0 {
                    v.push(x.get::<_, i64>(0)?);
                    ctx.check()?;
                }
                k += 1;
            }
            Ok((v, k))
        },
        |(v, k): (Vec<i64>, u64)| {
            let mut g = st.lock().unwrap();
            let base = g.covered;
            g.blocks.extend(v.iter().enumerate().map(|(j, &first)| Block { first, start: base + j as u64 * BLOCK }));
            g.covered += k;
            drop(g);
            if last.elapsed().as_millis() > 200 {
                last = std::time::Instant::now();
                super::engine::wake();
            }
            Ok(())
        },
    )?;
    st.lock().unwrap().complete = true;
    Ok(())
}

fn full_scan(c: &Connection, sql: &str) -> bool {
    let plan = c.prepare(&format!("EXPLAIN QUERY PLAN {sql}")).and_then(|mut q| q.query_map([], |r| r.get::<_, String>(3))?.collect::<Result<Vec<_>, _>>());
    plan.is_ok_and(|p| p.iter().any(|d| d.starts_with("SCAN")) && !p.iter().any(|d| d.contains("SEARCH")))
}

fn build_list(c: &Connection, ctx: &Ctx, pool: Option<&Pool>, t: &Table, q: &Query, list: &I64List) -> Res<()> {
    let r = t.rowid.unwrap();
    let full = t.full_name();
    let w = q.where_clause(t);
    let sql = format!("SELECT {r} FROM {full}{}", q.tail(t));
    ctx.msg(if q.sort.is_empty() { tr("Filtrage") } else if w.is_empty() { tr("Tri") } else { tr("Filtrage et tri") });
    if q.sort.is_empty() && t.kind != Kind::Virtual && full_scan(c, &sql) {
        let Some((min, max)) = bounds(c, t)? else { return Ok(()) };
        let (n, seg) = segments(min, max);
        let part = format!("SELECT {r} FROM {full} NOT INDEXED WHERE {r} BETWEEN ?1 AND ?2 AND ({w}) ORDER BY {r}");
        let mut last = std::time::Instant::now();
        return ordered(
            c,
            ctx,
            pool,
            n,
            |c, i| {
                let (lo, hi) = seg(i);
                let mut q = c.prepare_cached(&part)?;
                let v = q.query_map([lo, hi], |x| x.get::<_, i64>(0))?.collect::<Result<Vec<_>, _>>()?;
                Ok(v)
            },
            |v: Vec<i64>| {
                list.push_all(&v)?;
                if last.elapsed().as_millis() > 150 {
                    last = std::time::Instant::now();
                    super::engine::wake();
                }
                Ok(())
            },
        );
    }
    if let Some(p) = pool {
        if super::psort::sort(c, ctx, p, t, &q.sort, &w, &sql, list)? {
            return Ok(());
        }
    }
    super::engine::sorting(c, || sorted_list(c, ctx, &sql, list))
}
fn sorted_list(c: &Connection, ctx: &Ctx, sql: &str, list: &I64List) -> Res<()> {
    let mut st = c.prepare(sql)?;
    let mut rows = st.query([])?;
    let mut buf = Vec::with_capacity(4096);
    let mut last = std::time::Instant::now();
    while let Some(x) = rows.next()? {
        buf.push(x.get::<_, i64>(0)?);
        if buf.len() == 4096 || buf.len() % 64 == 0 && last.elapsed().as_millis() > 150 {
            ctx.check()?;
            list.push_all(&buf)?;
            buf.clear();
            if last.elapsed().as_millis() > 150 {
                last = std::time::Instant::now();
                super::engine::wake();
            }
        }
    }
    list.push_all(&buf)?;
    Ok(())
}

pub struct Split {
    sql: String,
    min: i64,
    max: i64,
    rows: Option<u64>,
}
#[derive(Clone, Copy, PartialEq)]
pub enum Agg {
    Add,
    Min,
    Max,
}
pub fn split_scan(c: &Connection, sql: &str) -> Option<Split> {
    split_rows(c, sql).filter(|x| x.rows.is_none())
}
pub fn split_rows(c: &Connection, sql: &str) -> Option<Split> {
    split_query(c, sql, false).map(|x| x.0)
}
pub fn split_agg(c: &Connection, sql: &str) -> Option<(Split, Vec<Agg>)> {
    split_query(c, sql, true).filter(|x| !x.1.is_empty())
}
fn aggregates(tk: &[super::sql::Tok], word: impl Fn(usize) -> String, from: usize) -> Option<Vec<Agg>> {
    use super::sql::Tok;
    let (mut out, mut i) = (vec![], 1);
    loop {
        let kind = match word(i).as_str() {
            "COUNT" | "SUM" => Agg::Add,
            "MIN" => Agg::Min,
            "MAX" => Agg::Max,
            _ => return None,
        };
        if tk[i] == Tok::Quoted || word(i + 1) != "(" {
            return None;
        }
        let (mut depth, mut k) = (1, i + 2);
        while depth > 0 {
            match word(k).as_str() {
                _ if k >= from => return None,
                "(" if tk[k] == Tok::Op => depth += 1,
                ")" if tk[k] == Tok::Op => depth -= 1,
                "," if tk[k] == Tok::Op && depth == 1 => return None,
                _ => {}
            }
            k += 1;
        }
        let end = (k..from).find(|x| tk[*x] == Tok::Op && word(*x) == ",").unwrap_or(from);
        let name = |x: usize| matches!(tk[x], Tok::Ident | Tok::Quoted | Tok::Str);
        if !(end == k || end == k + 1 && name(k) || end == k + 2 && word(k) == "AS" && name(k + 1)) {
            return None;
        }
        out.push(kind);
        if end == from {
            return Some(out);
        }
        i = end + 1;
    }
}
fn split_query(c: &Connection, sql: &str, agg: bool) -> Option<(Split, Vec<Agg>)> {
    use super::sql::Tok;
    let tk: Vec<_> = super::sql::tokenize(sql).into_iter().filter(|t| !matches!(t.0, Tok::Space | Tok::Comment)).collect();
    let word = |i: usize| tk.get(i).map(|t| sql[t.1.clone()].to_ascii_uppercase()).unwrap_or_default();
    if word(0) != "SELECT" {
        return None;
    }
    let (mut depth, mut from, mut filter, mut end, mut rows) = (0i32, None, None, tk.len(), None);
    for i in 1..tk.len() {
        let w = word(i);
        match (tk[i].0, w.as_str()) {
            (Tok::Param, _) => return None,
            (Tok::Op, "(") => depth += 1,
            (Tok::Op, ")") => depth -= 1,
            (Tok::Op, ";") => {
                end = i;
                break;
            }
            (Tok::Op, ",") if depth == 0 && from.is_some() && filter.is_none() => return None,
            (Tok::Keyword, "FROM") if depth == 0 => from = Some(i),
            (Tok::Keyword, "WHERE") if depth == 0 => filter = Some(i),
            (Tok::Keyword, "LIMIT") if depth == 0 && !agg && from.is_some() && (i + 2 == tk.len() || i + 3 == tk.len() && word(i + 2) == ";") => {
                rows = Some(word(i + 1).parse().ok().filter(|n| *n >= 100_000)?);
                end = i;
                break;
            }
            (Tok::Keyword, "SELECT" | "DISTINCT" | "GROUP" | "ORDER" | "LIMIT" | "UNION" | "EXCEPT" | "INTERSECT" | "JOIN" | "OVER" | "HAVING" | "WINDOW" | "VALUES" | "INDEXED" | "NATURAL" | "CROSS" | "LEFT" | "INNER" | "RIGHT" | "FULL") => return None,
            (_, "CHANGES" | "TOTAL_CHANGES" | "LAST_INSERT_ROWID" | "RANDOM" | "RANDOMBLOB") => return None,
            _ => {}
        }
    }
    let from = from?;
    let source = tk.get(from + 1)?.1.start..tk.get(filter.unwrap_or(end) - 1)?.1.end;
    if word(from + 1) == "(" || source.is_empty() {
        return None;
    }
    let lines = |q: &str, col: usize| -> Option<Vec<String>> { c.prepare(q).ok()?.query_map([], |r| r.get::<_, String>(col)).ok()?.collect::<Result<_, _>>().ok() };
    let plan = lines(&format!("EXPLAIN QUERY PLAN {sql}"), 3)?;
    let lone = agg && plan.first().is_some_and(|p| p.starts_with("SEARCH "));
    if plan.len() != 1 || !(lone || plan[0].starts_with("SCAN ")) || plan[0].contains(" USING ") || plan[0].contains("VIRTUAL") {
        return None;
    }
    let parts = if agg { aggregates(&tk.iter().map(|t| t.0).collect::<Vec<_>>(), word, from)? } else { vec![] };
    let code = lines(&format!("EXPLAIN {sql}"), 1)?;
    if lone && code.iter().filter(|o| *o == "Goto").count() != 1 || code.iter().any(|o| !agg && o.starts_with("Agg") || o.starts_with("Sorter") || o == "OpenEphemeral" || o == "Count") {
        return None;
    }
    if agg && c.prepare(&format!("EXPLAIN {sql}")).ok()?.query_map([], |r| Ok(r.get::<_, String>(1)? == "CollSeq" && r.get::<_, Option<String>>(5)?.as_deref() != Some("BINARY-8"))).ok()?.any(|x| x.unwrap_or(true)) {
        return None;
    }
    let source = &sql[source];
    let (min, max) = c.query_row(&format!("SELECT (SELECT min(_rowid_) FROM {source}), (SELECT max(_rowid_) FROM {source})"), [], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?))).ok()?;
    if max as i128 - (min as i128) < 100_000 {
        return None;
    }
    let cond = filter.map_or(String::new(), |f| format!(" AND ({}\n)", &sql[tk[f].1.end..tk[end - 1].1.end]));
    let sql = format!("{} {source} WHERE _rowid_ BETWEEN ?1 AND ?2{cond}", &sql[tk[0].1.start..tk[from].1.end]);
    let plan = lines(&format!("EXPLAIN QUERY PLAN {}", sql.replace("?1", "1").replace("?2", "2")), 3)?;
    (plan.len() == 1 && plan[0].starts_with("SEARCH ") && plan[0].contains("INTEGER PRIMARY KEY (rowid>? AND rowid<?)")).then_some((Split { sql, min, max, rows }, parts))
}
fn merge(k: Agg, a: Value, b: Value) -> Option<Value> {
    use std::cmp::Ordering::*;
    let rank = |v: &Value| match v {
        Value::Null => 0,
        Value::Integer(_) | Value::Real(_) => 1,
        Value::Text(_) => 2,
        Value::Blob(_) => 3,
    };
    let exact = |i: i64| (i.unsigned_abs() <= 1 << 53).then_some(i as f64);
    if k == Agg::Add && (matches!(a, Value::Real(_)) || matches!(b, Value::Real(_))) {
        return None;
    }
    let o = match (&a, &b) {
        (Value::Null, _) => return Some(b),
        (_, Value::Null) => return Some(a),
        (Value::Integer(x), Value::Integer(y)) if k == Agg::Add => return x.checked_add(*y).map(Value::Integer),
        _ if k == Agg::Add => return None,
        (Value::Integer(x), Value::Integer(y)) => x.cmp(y),
        (Value::Integer(x), Value::Real(y)) => exact(*x)?.partial_cmp(y)?,
        (Value::Real(x), Value::Integer(y)) => x.partial_cmp(&exact(*y)?)?,
        (Value::Real(x), Value::Real(y)) => x.partial_cmp(y)?,
        (Value::Text(x), Value::Text(y)) => x.as_bytes().cmp(y.as_bytes()),
        (Value::Blob(x), Value::Blob(y)) => x.cmp(y),
        _ => rank(&a).cmp(&rank(&b)),
    };
    Some(if o == Equal || (o == Less) == (k == Agg::Min) { a } else { b })
}
pub fn aggregate(c: &Connection, ctx: &Ctx, pool: &Pool, s: &Split, parts: &[Agg]) -> Res<Option<Vec<Value>>> {
    const AGAIN: &str = "\0agg";
    let mut total: Vec<Value> = vec![Value::Null; parts.len()];
    let r = scan_parts(
        c,
        ctx,
        pool,
        s,
        |rows| {
            let r = rows.next()?.ok_or(AGAIN)?;
            let v = (0..parts.len())
                .map(|i| match r.get_ref(i)? {
                    ValueRef::Text(b) if std::str::from_utf8(b).is_err() => Err(AGAIN.into()),
                    ValueRef::Real(_) if parts[i] == Agg::Add => Err(AGAIN.into()),
                    x => Ok(x.try_into().map_err(|_| AGAIN)?),
                })
                .collect::<Res<Vec<Value>>>()?;
            Ok(v)
        },
        |v| {
            for ((t, x), k) in total.iter_mut().zip(v).zip(parts) {
                *t = merge(*k, std::mem::replace(t, Value::Null), x).ok_or(AGAIN)?;
            }
            Ok(())
        },
    );
    match r {
        Ok(()) => Ok(Some(total)),
        Err(e) if e.is_cancelled() => Err(e),
        Err(_) => Ok(None),
    }
}
pub fn row_to_spool(row: &[Value], names: Vec<String>, publish: impl FnOnce(Arc<Spool>)) -> Res<()> {
    let sp = Arc::new(Spool::new(names)?);
    let mut w = sp.writer();
    w.push(&row.iter().map(ValueRef::from).collect::<Vec<_>>())?;
    w.flush()?;
    sp.complete.store(true, SeqCst);
    publish(sp);
    Ok(())
}
pub fn scan_parts<T: Send>(c: &Connection, ctx: &Ctx, pool: &Pool, s: &Split, work: impl Fn(&mut rusqlite::Rows<'_>) -> Res<T> + Sync, sink: impl FnMut(T) -> Res<()> + Send) -> Res<()> {
    let (parts, seg) = segments(s.min, s.max);
    ordered(
        c,
        ctx,
        Some(pool),
        parts,
        |c, i| {
            let (lo, hi) = seg(i);
            let mut q = c.prepare_cached(&s.sql)?;
            let mut rows = q.query([lo, hi])?;
            work(&mut rows)
        },
        sink,
    )
}
pub fn scan_to_spool(c: &Connection, ctx: &Ctx, pool: &Pool, s: &Split, names: Vec<String>, limit: Option<u64>, publish: impl FnOnce(Arc<Spool>)) -> Res<()> {
    let n = names.len();
    let sp = Arc::new(Spool::new(names)?);
    publish(sp.clone());
    let (parts, seg) = segments(s.min, s.max);
    let stop = AtomicBool::new(false);
    let spare: Mutex<Vec<Vec<u8>>> = Default::default();
    let mut last = std::time::Instant::now();
    let cap = [limit, s.rows].into_iter().flatten().min();
    let mut r = ordered(
        c,
        ctx,
        Some(pool),
        parts,
        |c, i| {
            let mut v = vec![];
            if stop.load(SeqCst) {
                return Ok(v);
            }
            let (lo, hi) = seg(i);
            let mut q = c.prepare_cached(&s.sql)?;
            let mut rows = q.query([lo, hi])?;
            let mut p = super::spool::Part { buf: spare.lock().unwrap().pop().unwrap_or_default(), offs: Vec::with_capacity(50_000) };
            while let Some(r) = rows.next()? {
                p.push(r, n)?;
                if p.buf.len() > 1 << 20 {
                    ctx.check()?;
                    v.push((sp.store(&p)?, std::mem::take(&mut p.offs)));
                    p.buf.clear();
                }
            }
            v.push((sp.store(&p)?, std::mem::take(&mut p.offs)));
            p.buf.clear();
            spare.lock().unwrap().push(p.buf);
            Ok(v)
        },
        |v| {
            for (at, offs) in v {
                let room = cap.map_or(usize::MAX, |l| l.saturating_sub(sp.len()) as usize);
                if offs.len() > room && cap != s.rows {
                    sp.truncated.store(true, SeqCst);
                }
                if offs.len() > room || s.rows == Some(sp.len() + offs.len() as u64) {
                    stop.store(true, SeqCst);
                }
                sp.append(at, &offs, room)?;
            }
            if last.elapsed().as_millis() > 60 {
                last = std::time::Instant::now();
                super::engine::wake();
            }
            Ok(())
        },
    );
    if s.rows == Some(sp.len()) {
        r = Ok(());
    }
    if r.is_err() {
        sp.truncated.store(true, SeqCst);
    }
    sp.complete.store(true, SeqCst);
    r
}

pub fn run_to_spool(ctx: &Ctx, st: &mut rusqlite::Statement<'_>, limit: Option<u64>, publish: impl FnOnce(Arc<Spool>)) -> Res<Arc<Spool>> {
    let names: Vec<String> = st.column_names().map(|s| s.to_string()).collect();
    let n = names.len();
    let sp = Arc::new(Spool::new(names)?);
    publish(sp.clone());
    let mut w = sp.writer();
    let mut rows = st.raw_query();
    let mut count = 0u64;
    let r = (|| -> Res<()> {
        while let Some(r) = rows.next()? {
            let mut buf = Vec::with_capacity(n);
            if limit.is_some_and(|l| count >= l) {
                sp.truncated.store(true, SeqCst);
                break;
            }
            for i in 0..n {
                buf.push(r.get_ref(i)?);
            }
            w.push(&buf)?;
            count += 1;
            if count % 1024 == 0 {
                ctx.check()?;
                ctx.msg(trf!("{} lignes · {}", "{} rows · {}", super::thousands(count), super::human(sp.bytes())));
            }
        }
        Ok(())
    })();
    w.flush()?;
    if r.is_err() {
        sp.truncated.store(true, SeqCst);
    }
    sp.complete.store(true, SeqCst);
    r?;
    Ok(sp)
}

enum Source {
    Natural(Arc<Mutex<Nat>>),
    List { list: Arc<I64List>, removed: Vec<u64> },
    Spool(Arc<Mutex<Option<Arc<Spool>>>>),
}
struct Page {
    rows: Vec<Arc<Row>>,
    approx: bool,
    used: u64,
}
type Fetched = Vec<(u64, bool, Vec<Row>)>;

pub struct TableView {
    engine: Arc<Engine>,
    pub table: Arc<Table>,
    pub query: Query,
    source: Source,
    job: Option<Job<()>>,
    fetch: Option<Job<Fetched>>,
    pages: HashMap<u64, Page>,
    clock: u64,
    pub error: Option<String>,
    pub cancelled: bool,
    pub elapsed: Option<std::time::Duration>,
}

impl TableView {
    pub fn new(engine: Arc<Engine>, table: Arc<Table>, indexed: bool, stat: Option<u64>, query: Query, limit: Option<u64>) -> TableView {
        let par = engine.parallel();
        let (t, q) = (table.clone(), query.clone());
        let title = trf!("Lecture de {}", "Reading {}", table.name);
        let (source, job) = if query.is_natural(&table) {
            let st = Arc::new(Mutex::new(Nat::default()));
            let s = st.clone();
            (Source::Natural(st), engine.read_disposable(&title, move |c, ctx| build_natural(c, ctx, par.as_deref(), &t, indexed, stat, &s)))
        } else if table.rowid.is_some() {
            let list = Arc::new(I64List::default());
            let l = list.clone();
            (Source::List { list, removed: vec![] }, engine.read_disposable(&title, move |c, ctx| build_list(c, ctx, par.as_deref(), &t, &q, &l)))
        } else {
            let slot: Arc<Mutex<Option<Arc<Spool>>>> = Default::default();
            let s = slot.clone();
            let job = engine.read_disposable(&title, move |c, ctx| {
                let sql = format!("SELECT * FROM {}{}", t.full_name(), q.tail(&t));
                let mut st = c.prepare(&sql)?;
                run_to_spool(ctx, &mut st, limit, |sp| *s.lock().unwrap() = Some(sp)).map(|_| ())
            });
            (Source::Spool(slot), job)
        };
        TableView { engine, table, query, source, job: Some(job), fetch: None, pages: HashMap::new(), clock: 0, error: None, cancelled: false, elapsed: None }
    }

    pub fn rows(&self) -> u64 {
        match &self.source {
            Source::Natural(n) => n.lock().unwrap().rows(),
            Source::List { list, removed } => list.len() - removed.len() as u64,
            Source::Spool(s) => s.lock().unwrap().as_ref().map_or(0, |s| s.len()),
        }
    }
    pub fn exact(&self) -> bool {
        match &self.source {
            Source::Natural(n) => n.lock().unwrap().complete,
            _ => self.job.is_none() && !self.cancelled && self.error.is_none(),
        }
    }
    pub fn truncated(&self) -> bool {
        matches!(&self.source, Source::Spool(s) if s.lock().unwrap().as_ref().is_some_and(|s| s.truncated.load(SeqCst)))
    }
    pub fn loading(&self) -> bool {
        self.job.is_some()
    }
    pub fn job(&self) -> Option<&Arc<super::engine::JobShared>> {
        self.job.as_ref().map(|j| &j.shared)
    }
    pub fn cancel(&self) {
        if let Some(j) = &self.job {
            j.cancel();
        }
    }
    pub fn spool(&self) -> Option<Arc<Spool>> {
        match &self.source {
            Source::Spool(s) => s.lock().unwrap().clone(),
            _ => None,
        }
    }
    pub fn invalidate(&mut self) {
        self.pages.clear();
        self.fetch = None;
    }

    pub fn tick(&mut self) {
        if let Some(r) = self.job.as_ref().and_then(Job::poll) {
            self.elapsed = Some(self.job.as_ref().unwrap().shared.started.elapsed());
            self.job = None;
            match r {
                Ok(()) => {}
                Err(e) if e.is_cancelled() => self.cancelled = true,
                Err(e) => self.error = Some(e.0),
            }
            self.pages.retain(|_, p| !p.approx && p.rows.len() == PAGE as usize);
        }
        if let Some(r) = self.fetch.as_ref().and_then(Job::poll) {
            self.fetch = None;
            match r {
                Ok(v) => {
                    for (p, approx, rows) in v {
                        self.clock += 1;
                        self.pages.insert(p, Page { rows: rows.into_iter().map(Arc::new).collect(), approx, used: self.clock });
                    }
                }
                Err(e) if e.is_cancelled() => {}
                Err(e) => self.error = Some(e.0),
            }
            if self.pages.len() > 96 {
                let mut u: Vec<u64> = self.pages.values().map(|p| p.used).collect();
                u.sort_unstable();
                let cut = u[u.len() - 64];
                self.pages.retain(|_, p| p.used >= cut);
            }
        }
    }

    pub fn row(&self, i: u64) -> Option<Arc<Row>> {
        self.pages.get(&(i / PAGE))?.rows.get((i % PAGE) as usize).cloned()
    }
    pub fn row_approx(&self, i: u64) -> bool {
        self.pages.get(&(i / PAGE)).is_some_and(|p| p.approx)
    }

    pub fn want(&mut self, start: u64, n: u64) {
        let total = self.rows();
        if total == 0 || self.error.is_some() {
            return;
        }
        let (a, b) = (start.min(total - 1) / PAGE, (start + n).min(total - 1) / PAGE);
        self.clock += 1;
        let clock = self.clock;
        let loading = self.job.is_some();
        let mut missing = vec![];
        for p in a..=b.min(a + 8) {
            let expect = PAGE.min(total - p * PAGE) as usize;
            match self.pages.get_mut(&p) {
                Some(x) if x.approx || x.rows.len() >= expect || !loading => x.used = clock,
                _ => missing.push(p),
            }
        }
        if self.fetch.is_some() {
            return;
        }
        if missing.is_empty() {
            if loading || matches!(self.source, Source::Spool(_)) {
                return;
            }
            let last = (total - 1) / PAGE;
            missing = (b + 1..=(b + AHEAD).min(last)).chain((a.saturating_sub(AHEAD / 2)..a).rev()).filter(|p| !self.pages.contains_key(p)).take(3).collect();
            if missing.is_empty() {
                return;
            }
        }
        let t = self.table.clone();
        match &self.source {
            Source::Natural(n) => {
                let g = n.lock().unwrap();
                let plan: Vec<(u64, Option<(i64, u64)>, i64)> = missing.iter().map(|&p| (p, g.locate(p * PAGE), g.interpolate(p * PAGE))).collect();
                drop(g);
                self.fetch = Some(self.engine.read_quiet(move |c, _| {
                    plan.into_iter()
                        .map(|(p, exact, guess)| {
                            let rows = match exact {
                                Some((r, skip)) => window(c, &t, r, skip)?,
                                None => window_near(c, &t, guess)?,
                            };
                            Ok((p, exact.is_none(), rows))
                        })
                        .collect()
                }));
            }
            Source::List { list, removed } => {
                let (list, removed) = (list.clone(), removed.clone());
                self.fetch = Some(self.engine.read_quiet(move |c, _| {
                    missing
                        .into_iter()
                        .map(|p| {
                            let ids = if removed.is_empty() {
                                list.range(p * PAGE, PAGE as usize)?
                            } else {
                                let mut v = vec![];
                                for i in p * PAGE..(p + 1) * PAGE {
                                    v.extend(list.range(skip_removed(&removed, i), 1)?);
                                }
                                v
                            };
                            Ok((p, false, by_ids(c, &t, &ids)?))
                        })
                        .collect()
                }));
            }
            Source::Spool(s) => {
                let Some(s) = s.lock().unwrap().clone() else { return };
                for p in missing {
                    match s.rows(p * PAGE, PAGE as usize) {
                        Ok(mut rows) => {
                            spool_keys(&t, &s, p * PAGE, &mut rows);
                            self.pages.insert(p, Page { rows: rows.into_iter().map(Arc::new).collect(), approx: false, used: clock });
                        }
                        Err(e) => self.error = Some(e.0),
                    }
                }
            }
        }
    }

    pub fn note_insert(&mut self, rowid: i64) -> bool {
        let ok = match &mut self.source {
            Source::Natural(n) => {
                let mut g = n.lock().unwrap();
                let c = g.complete;
                if c {
                    g.insert(rowid);
                }
                c
            }
            Source::List { list, .. } => self.job.is_none() && list.push_all(&[rowid]).is_ok(),
            Source::Spool(_) => false,
        };
        self.invalidate();
        ok
    }
    pub fn note_delete(&mut self, rows: &[(u64, RowKey)]) -> bool {
        let ok = match &mut self.source {
            Source::Natural(n) => {
                let mut g = n.lock().unwrap();
                let c = g.complete;
                if c {
                    for (_, k) in rows {
                        if let RowKey::Rowid(r) = k {
                            g.delete(*r);
                        }
                    }
                }
                c
            }
            Source::List { removed, .. } if self.job.is_none() && removed.len() + rows.len() < 5000 => {
                let real: Vec<u64> = rows.iter().map(|(i, _)| skip_removed(removed, *i)).collect();
                removed.extend(real);
                removed.sort_unstable();
                removed.dedup();
                true
            }
            _ => false,
        };
        self.invalidate();
        ok
    }

    pub fn find_rowid(&self, rowid: i64) -> Option<Job<Option<u64>>> {
        let t = self.table.clone();
        match &self.source {
            Source::Natural(n) => {
                let g = n.lock().unwrap();
                if !g.complete {
                    return None;
                }
                let k = g.blocks.partition_point(|b| b.first <= rowid);
                let b = (k > 0).then(|| g.blocks[k - 1]);
                Some(self.engine.read_quiet(move |c, _| {
                    let Some(b) = b else { return Ok(None) };
                    let r = t.rowid.unwrap();
                    let n: Option<i64> = c
                        .query_row(
                            &format!("SELECT (SELECT count(*) FROM {0} WHERE {r}>=?1 AND {r}<?2) FROM {0} WHERE {r}=?2", t.full_name()),
                            [b.first, rowid],
                            |x| x.get(0),
                        )
                        .optional()?;
                    Ok(n.map(|n| b.start + n as u64))
                }))
            }
            Source::List { list, removed } if removed.is_empty() => {
                let l = list.clone();
                Some(self.engine.read_quiet(move |_, ctx| {
                    let mut i = 0;
                    while i < l.len() {
                        ctx.check()?;
                        let v = l.range(i, 65536)?;
                        if let Some(p) = v.iter().position(|&x| x == rowid) {
                            return Ok(Some(i + p as u64));
                        }
                        i += v.len() as u64;
                    }
                    Ok(None)
                }))
            }
            _ => None,
        }
    }

    pub fn fetch_range(&self, start: u64, n: u64) -> Job<Vec<Row>> {
        let t = self.table.clone();
        match &self.source {
            Source::Natural(nat) => {
                let at = nat.lock().unwrap().locate(start);
                self.engine.read(tr("Lecture de la sélection"), move |c, _| {
                    let Some((r, skip)) = at else { return Err(tr("Repérage des lignes encore en cours, réessayez dans un instant").into()) };
                    let mut v = window_n(c, &t, r, skip, n)?;
                    complete(c, &t, &mut v)?;
                    Ok(v)
                })
            }
            Source::List { list, removed } => {
                let (list, removed) = (list.clone(), removed.clone());
                self.engine.read(tr("Lecture de la sélection"), move |c, _| {
                    let mut ids = vec![];
                    for i in start..start + n {
                        ids.extend(list.range(skip_removed(&removed, i), 1)?);
                    }
                    let mut v = by_ids(c, &t, &ids)?;
                    complete(c, &t, &mut v)?;
                    Ok(v)
                })
            }
            Source::Spool(s) => {
                let s = s.lock().unwrap().clone();
                self.engine.read(tr("Lecture de la sélection"), move |_, _| {
                    let s = s.as_deref().ok_or(tr("Aucun résultat"))?;
                    let mut v = spool_rows_full(s, start, n)?;
                    spool_keys(&t, s, start, &mut v);
                    Ok(v)
                })
            }
        }
    }
}

fn spool_keys(t: &Table, s: &Spool, from: u64, rows: &mut [Row]) {
    if !t.keyed() {
        return;
    }
    let pk = t.key_cols();
    for (k, r) in rows.iter_mut().enumerate() {
        let full: Option<Vec<Value>> = pk.iter().map(|&c| r.cells[c].full()).collect();
        let full = full.or_else(|| s.full_row(from + k as u64).ok().map(|v| pk.iter().map(|&c| v[c].clone()).collect()));
        r.key = full.map_or(RowKey::None, RowKey::Pk);
    }
}
pub fn spool_rows_full(s: &Spool, start: u64, n: u64) -> Res<Vec<Row>> {
    (start..(start + n).min(s.len()))
        .map(|i| {
            let cells = s.full_row(i)?.into_iter().map(|v| match v {
                Value::Null => Cell::Null,
                Value::Integer(i) => Cell::Int(i),
                Value::Real(f) => Cell::Real(f),
                Value::Text(t) => Cell::Text(t),
                Value::Blob(b) => Cell::Blob(b),
            });
            Ok(Row { key: RowKey::None, cells: cells.collect() })
        })
        .collect()
}

fn complete(c: &Connection, t: &Table, rows: &mut [Row]) -> Res<()> {
    for r in rows {
        for i in 0..r.cells.len() {
            if matches!(r.cells[i], Cell::Big { .. }) {
                r.cells[i] = match cell_value(c, t, &r.key, i)? {
                    Value::Text(s) => Cell::Text(s),
                    Value::Blob(b) => Cell::Blob(b),
                    _ => Cell::Null,
                };
            }
        }
    }
    Ok(())
}

fn skip_removed(removed: &[u64], mut i: u64) -> u64 {
    for &r in removed {
        if r <= i {
            i += 1;
        } else {
            break;
        }
    }
    i
}

fn window(c: &Connection, t: &Table, from: i64, skip: u64) -> Res<Vec<Row>> {
    window_n(c, t, from, skip, PAGE)
}
fn window_n(c: &Connection, t: &Table, from: i64, skip: u64, n: u64) -> Res<Vec<Row>> {
    let r = t.rowid.unwrap();
    let start: Option<i64> = if skip == 0 {
        Some(from)
    } else {
        c.prepare_cached(&format!("SELECT {r} FROM {} WHERE {r}>=?1 ORDER BY {r} LIMIT 1 OFFSET ?2", t.full_name()))?.query_row([from, skip as i64], |x| x.get(0)).optional()?
    };
    let Some(start) = start else { return Ok(vec![]) };
    let mut q = c.prepare_cached(&format!("{} WHERE {r}>=?1 ORDER BY {r} LIMIT ?2", row_select(t)))?;
    let mut rows = q.query([start, n as i64])?;
    let mut v = vec![];
    while let Some(x) = rows.next()? {
        v.push(read_row(c, t, x)?);
    }
    Ok(v)
}
fn window_near(c: &Connection, t: &Table, guess: i64) -> Res<Vec<Row>> {
    let v = window(c, t, guess, 0)?;
    if v.len() as u64 == PAGE {
        return Ok(v);
    }
    let r = t.rowid.unwrap();
    let mut q = c.prepare_cached(&format!("{} ORDER BY {r} DESC LIMIT ?1", row_select(t)))?;
    let mut rows = q.query([PAGE as i64])?;
    let mut v = vec![];
    while let Some(x) = rows.next()? {
        v.push(read_row(c, t, x)?);
    }
    v.reverse();
    Ok(v)
}
fn by_ids(c: &Connection, t: &Table, ids: &[i64]) -> Res<Vec<Row>> {
    let mut q = c.prepare_cached(&format!("{} WHERE {}=?1", row_select(t), t.rowid.unwrap()))?;
    ids.iter()
        .map(|&id| {
            let mut rows = q.query([id])?;
            match rows.next()? {
                Some(x) => read_row(c, t, x),
                None => Ok(Row { key: RowKey::None, cells: vec![Cell::Text(tr("(ligne supprimée)").into()); t.columns.len()] }),
            }
        })
        .collect()
}

pub fn key_where(t: &Table, k: &RowKey) -> Res<(String, Vec<Value>)> {
    match k {
        RowKey::Rowid(r) => Ok((format!("{}=?1", t.rowid.unwrap_or("rowid")), vec![Value::Integer(*r)])),
        RowKey::Pk(v) => {
            let w: Vec<String> = t.key_cols().iter().enumerate().map(|(i, &c)| format!("{} IS ?{}", qid(&t.columns[c].name), i + 1)).collect();
            Ok((w.join(" AND "), v.clone()))
        }
        RowKey::None => Err(tr("Cette ligne n'a pas de clé : elle n'est pas modifiable").into()),
    }
}
pub fn cell_value(c: &Connection, t: &Table, k: &RowKey, col: usize) -> Res<Value> {
    let (w, p) = key_where(t, k)?;
    Ok(c.query_row(&format!("SELECT {} FROM {} WHERE {w}", qid(&t.columns[col].name), t.full_name()), params_from_iter(p), |r| {
        Ok(match r.get_ref(0)? {
            ValueRef::Text(b) => String::from_utf8(b.to_vec()).map_or_else(|_| Value::Blob(b.to_vec()), Value::Text),
            v => Value::try_from(v)?,
        })
    })?)
}
pub fn update_cell(c: &Connection, t: &Table, k: &RowKey, col: usize, v: &Value) -> Res<(Value, RowKey)> {
    let (w, mut p) = key_where(t, k)?;
    let view = t.kind == Kind::View;
    if view {
        only_one(c, t, &w, &p)?;
    }
    let old = cell_value(c, t, k, col)?;
    p.push(v.clone());
    let n = c.execute(&format!("UPDATE {} SET {}=?{} WHERE {w}", t.full_name(), qid(&t.columns[col].name), p.len()), params_from_iter(p))?;
    if n != 1 && !view {
        return Err(trf!("{n} ligne(s) modifiée(s) au lieu d'une : la ligne a changé entre-temps", "{n} row(s) changed instead of one: the row was modified in the meantime").into());
    }
    let nk = match k {
        RowKey::Rowid(_) if t.rowid_alias() == Some(col) => match v {
            Value::Integer(i) => RowKey::Rowid(*i),
            Value::Text(s) => s.trim().parse().map(RowKey::Rowid).unwrap_or(RowKey::None),
            _ => RowKey::None,
        },
        RowKey::Pk(old) => {
            let mut x = old.clone();
            if let Some(i) = t.key_cols().iter().position(|&c| c == col) {
                x[i] = v.clone();
            }
            RowKey::Pk(x)
        }
        k => k.clone(),
    };
    Ok((old, nk))
}
pub fn update_cells(c: &Connection, ctx: &Ctx, t: &Table, ops: &[(RowKey, usize, Value)]) -> Res<()> {
    if t.kind == Kind::View {
        for g in ops.chunk_by(|a, b| a.0 == b.0) {
            ctx.check()?;
            let (w, mut p) = key_where(t, &g[0].0)?;
            only_one(c, t, &w, &p)?;
            let mut set = std::collections::BTreeMap::new();
            for (_, col, v) in g {
                set.insert(*col, v.clone());
            }
            let mut s = vec![];
            for (col, v) in set {
                p.push(v);
                s.push(format!("{}=?{}", qid(&t.columns[col].name), p.len()));
            }
            c.execute(&format!("UPDATE {} SET {} WHERE {w}", t.full_name(), s.join(",")), params_from_iter(p))?;
        }
        return Ok(());
    }
    let mut last: Option<(&RowKey, RowKey)> = None;
    for (k, col, v) in ops {
        ctx.check()?;
        let now = last.take().filter(|l| l.0 == k).map_or_else(|| k.clone(), |l| l.1);
        last = Some((k, update_cell(c, t, &now, *col, v)?.1));
    }
    Ok(())
}
fn only_one(c: &Connection, t: &Table, w: &str, p: &[Value]) -> Res<()> {
    let n: i64 = c.query_row(&format!("SELECT count(*) FROM (SELECT 1 FROM {} WHERE {w} LIMIT 2)", t.full_name()), params_from_iter(p), |r| r.get(0))?;
    match n {
        1 => Ok(()),
        0 => Err(tr("Cette ligne n'est plus dans la vue : actualisez les données").into()),
        _ => Err(tr("Plusieurs lignes de la vue sont identiques : impossible de savoir laquelle modifier").into()),
    }
}
pub fn delete_rows(c: &Connection, ctx: &Ctx, t: &Table, keys: &[RowKey]) -> Res<u64> {
    let mut n = 0;
    for (i, k) in keys.iter().enumerate() {
        let (w, p) = key_where(t, k)?;
        let view = t.kind == Kind::View;
        if view {
            only_one(c, t, &w, &p)?;
        }
        let k = c.prepare_cached(&format!("DELETE FROM {} WHERE {w}", t.full_name()))?.execute(params_from_iter(p))? as u64;
        n += if view { 1 } else { k };
        if i % 256 == 0 {
            ctx.check()?;
            ctx.progress(i as u64, keys.len() as u64);
        }
    }
    Ok(n)
}
pub fn insert_row(c: &Connection, t: &Table, given: &[(usize, Value)]) -> Res<i64> {
    let mut vals: Vec<(usize, Value)> = given.to_vec();
    let alias = t.rowid_alias();
    for (i, col) in t.columns.iter().enumerate() {
        if (col.notnull || t.without_rowid && col.pk > 0) && col.default.is_none() && Some(i) != alias && !col.generated() && !vals.iter().any(|v| v.0 == i) {
            vals.push((i, if matches!(col.affinity(), "TEXT" | "BLOB") { Value::Text(String::new()) } else { Value::Integer(0) }));
        }
    }
    insert_values(c, t, &vals)
}
pub fn insert_values(c: &Connection, t: &Table, vals: &[(usize, Value)]) -> Res<i64> {
    let sql = if vals.is_empty() {
        format!("INSERT INTO {} DEFAULT VALUES", t.full_name())
    } else {
        format!(
            "INSERT INTO {}({}) VALUES({})",
            t.full_name(),
            vals.iter().map(|v| qid(&t.columns[v.0].name)).collect::<Vec<_>>().join(","),
            (1..=vals.len()).map(|i| format!("?{i}")).collect::<Vec<_>>().join(",")
        )
    };
    c.execute(&sql, params_from_iter(vals.iter().map(|v| &v.1)))?;
    Ok(c.last_insert_rowid())
}
pub fn duplicate_row(c: &Connection, t: &Table, k: &RowKey) -> Res<i64> {
    let alias = t.rowid_alias();
    let cols: Vec<String> = t.columns.iter().enumerate().filter(|(i, c)| Some(*i) != alias && !c.generated()).map(|(_, c)| qid(&c.name)).collect();
    let (w, p) = key_where(t, k)?;
    let l = cols.join(",");
    c.execute(&format!("INSERT INTO {0}({l}) SELECT {l} FROM {0} WHERE {w}", t.full_name()), params_from_iter(p))?;
    Ok(c.last_insert_rowid())
}

pub fn typed(col: &Column, old: &Cell, text: &str) -> Value {
    if col.affinity() == "BLOB" && old.is_numeric() {
        if let Ok(i) = text.trim().parse::<i64>() {
            return Value::Integer(i);
        }
        if let Ok(f) = text.trim().parse::<f64>() {
            return Value::Real(f);
        }
    }
    Value::Text(text.into())
}

pub fn replace_all(c: &Connection, t: &Table, q: &Query, col: usize, find: &str, with: &str) -> Res<u64> {
    let n = qid(&t.columns[col].name);
    let w = q.where_clause(t);
    let w = if w.is_empty() { String::new() } else { format!(" AND ({w})") };
    let w = format!("typeof({n})<>'blob' AND instr({n},?1)>0{w}");
    let before: i64 = if t.kind == Kind::View { c.query_row(&format!("SELECT count(*) FROM {} WHERE {w}", t.full_name()), [find], |r| r.get(0))? } else { 0 };
    let done = c.execute(&format!("UPDATE {} SET {n}=replace({n},?1,?2) WHERE {w}", t.full_name()), [find, with])?;
    Ok(if t.kind == Kind::View { before as u64 } else { done as u64 })
}

pub fn eval_formats(c: &Connection, t: &Table, exprs: &[String], rows: &[Arc<Row>]) -> Res<Vec<Vec<Option<String>>>> {
    let given: Vec<String> = t.columns.iter().enumerate().map(|(i, c)| format!("?{} AS {}", i + 1, qid(&c.name))).collect();
    let mut st = vec![];
    for e in exprs {
        let s = c.prepare(&format!("SELECT ({e}\n) FROM (SELECT {}) AS {}", given.join(","), qid(&t.name)))?;
        if !s.readonly() || s.parameter_count() != t.columns.len() {
            return Err(tr("Une expression d'affichage ne peut ni modifier la base ni avoir de paramètre").into());
        }
        st.push(s);
    }
    rows.iter()
        .map(|r| {
            let vals: Vec<Value> = r
                .cells
                .iter()
                .map(|x| {
                    x.full().unwrap_or_else(|| match x {
                        Cell::Big { text: true, preview, .. } => Value::Text(String::from_utf8_lossy(preview).into()),
                        Cell::Big { preview, .. } => Value::Blob(preview.clone()),
                        _ => Value::Null,
                    })
                })
                .collect();
            st.iter_mut()
                .map(|s| match s.query_row(params_from_iter(&vals), |x| Ok(Cell::from_ref(x.get_ref(0)?))) {
                    Ok(v) => Ok(Some(v.short())),
                    Err(e) => match crate::db::Error::from(e) {
                        e if e.is_cancelled() => Err(e),
                        e => Ok(Some(format!("⚠ {e}"))),
                    },
                })
                .collect()
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn filters() {
        let f = |s| parse_filter("a", s).unwrap();
        assert_eq!(f("=5"), "\"a\" = 5");
        assert_eq!(f(">= abc"), "\"a\" >= 'abc'");
        assert_eq!(f("1~9"), "\"a\" BETWEEN 1 AND 9");
        assert_eq!(f("not null"), "\"a\" IS NOT NULL");
        assert_eq!(f("/^x/"), "\"a\" REGEXP '^x'");
        assert_eq!(f("l'a_"), "\"a\" LIKE '%l''a\\_%' ESCAPE '\\'");
        assert_eq!(f("ab%"), "\"a\" LIKE 'ab%'");
        assert_eq!(f("=nan"), "\"a\" = 'nan'");
        assert!(parse_filter("a", "  ").is_none());
    }
    #[test]
    fn nat_edits() {
        let mut n = Nat { min: 0, max: 0, complete: true, ..Default::default() };
        for i in 0..10_000 {
            n.insert(i * 2);
        }
        n.insert(5);
        n.delete(0);
        assert_eq!(n.rows(), 10_000);
        assert!(n.blocks.len() > 1);
        let (r, s) = n.locate(9_999).unwrap();
        assert!(r <= 19_998 && s <= BLOCK);
    }
    #[test]
    fn removed_mapping() {
        assert_eq!(skip_removed(&[0, 1, 4], 0), 2);
        assert_eq!(skip_removed(&[0, 1, 4], 2), 5);
    }
}
