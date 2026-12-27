use crate::lang::{tr, trf};
use super::engine::Ctx;
use super::schema::{Kind, Schema, Table};
use super::spool::Spool;
use super::sql::StatementReader;
use super::{Error, Res, display, literal, qid, qstr};
use rusqlite::types::{Value, ValueRef};
use rusqlite::{Connection, params_from_iter};
use serde::{Deserialize, Serialize};
use std::fs::File;
use std::io::{BufRead, BufReader, BufWriter, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering::SeqCst};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Format {
    Csv,
    Json,
    NdJson,
    Sql,
    Xlsx,
    Markdown,
    Html,
}
impl Format {
    pub const ALL: [Format; 7] = [Format::Csv, Format::Json, Format::NdJson, Format::Sql, Format::Xlsx, Format::Markdown, Format::Html];
    pub fn label(self) -> &'static str {
        ["CSV", "JSON", "JSON Lines", "SQL (INSERT)", "Excel (.xlsx)", "Markdown", "HTML"][self as usize]
    }
    pub fn ext(self) -> &'static str {
        ["csv", "json", "jsonl", "sql", "xlsx", "md", "html"][self as usize]
    }
}

#[derive(Debug, Clone)]
pub struct ExportOpts {
    pub format: Format,
    pub header: bool,
    pub delimiter: char,
    pub quote: char,
    pub crlf: bool,
    pub bom: bool,
    pub tame: bool,
    pub null: String,
    pub pretty: bool,
    pub table: String,
}
impl Default for ExportOpts {
    fn default() -> Self {
        ExportOpts { format: Format::Csv, header: true, delimiter: ',', quote: '"', crlf: false, bom: false, tame: false, null: String::new(), pretty: true, table: "table".into() }
    }
}

fn json_value(v: ValueRef<'_>) -> serde_json::Value {
    match v {
        ValueRef::Null => serde_json::Value::Null,
        ValueRef::Integer(i) => i.into(),
        ValueRef::Real(f) => serde_json::Number::from_f64(f).map_or(serde_json::Value::Null, Into::into),
        ValueRef::Text(t) => String::from_utf8_lossy(t).into_owned().into(),
        ValueRef::Blob(b) => base64(b).into(),
    }
}
pub fn base64(b: &[u8]) -> String {
    const A: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut s = String::with_capacity(b.len().div_ceil(3) * 4);
    for c in b.chunks(3) {
        let n = u32::from(c[0]) << 16 | u32::from(*c.get(1).unwrap_or(&0)) << 8 | u32::from(*c.get(2).unwrap_or(&0));
        for i in 0..4 {
            s.push(if i <= c.len() { A[(n >> (18 - 6 * i) & 63) as usize] as char } else { '=' });
        }
    }
    s
}
fn html_escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

#[derive(Clone, Default)]
struct Shared(std::sync::Arc<std::sync::Mutex<Vec<u8>>>);
impl Write for Shared {
    fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(b);
        Ok(b.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}
impl Shared {
    fn take(&self) -> Vec<u8> {
        std::mem::take(&mut *self.0.lock().unwrap())
    }
}

enum Out {
    Text(Box<dyn Write>),
    Csv(csv::Writer<Box<dyn Write>>),
    Xlsx { book: Box<rust_xlsxwriter::Workbook>, path: PathBuf, row: u32, cut: u32 },
}
pub struct Sink {
    o: ExportOpts,
    cols: Vec<String>,
    out: Out,
    n: u64,
    insert: String,
    keys: Vec<String>,
}
fn json_keys(cols: &[String]) -> Vec<String> {
    let unique = cols.iter().collect::<std::collections::HashSet<_>>().len() == cols.len();
    if unique { cols.iter().map(|c| serde_json::Value::from(c.as_str()).to_string()).collect() } else { vec![] }
}
const XLSX_MAX: u64 = 1_048_576;

impl Sink {
    pub fn file(path: &Path, o: ExportOpts, cols: Vec<String>) -> Res<Sink> {
        if o.format == Format::Xlsx {
            let mut book = Box::new(rust_xlsxwriter::Workbook::new());
            let sh = book.add_worksheet_with_constant_memory()?;
            let bold = rust_xlsxwriter::Format::new().set_bold();
            for (i, c) in cols.iter().enumerate() {
                let i = u16::try_from(i).map_err(|_| tr("Trop de colonnes pour Excel"))?;
                sh.write_string_with_format(0, i, c, &bold)?;
            }
            sh.set_freeze_panes(1, 0)?;
            return Ok(Sink { o, cols, out: Out::Xlsx { book, path: path.into(), row: 1, cut: 0 }, n: 0, insert: String::new(), keys: vec![] });
        }
        Self::writer(Box::new(BufWriter::with_capacity(1 << 20, File::create(path)?)), o, cols)
    }
    pub fn writer(mut w: Box<dyn Write>, o: ExportOpts, cols: Vec<String>) -> Res<Sink> {
        let insert = format!("INSERT INTO {}({}) VALUES(", qid(&o.table), cols.iter().map(|c| qid(c)).collect::<Vec<_>>().join(","));
        if o.bom {
            w.write_all(b"\xEF\xBB\xBF")?;
        }
        let out = match o.format {
            Format::Csv => {
                let term = if o.crlf { csv::Terminator::CRLF } else { csv::Terminator::Any(b'\n') };
                let mut c = csv::WriterBuilder::new().delimiter(ascii(o.delimiter)?).quote(ascii(o.quote)?).terminator(term).from_writer(w);
                if o.header {
                    c.write_record(&cols)?;
                }
                Out::Csv(c)
            }
            f => {
                match f {
                    Format::Json => w.write_all(b"[")?,
                    Format::Markdown => {
                        let esc: Vec<String> = cols.iter().map(|c| c.replace('<', "&lt;").replace('|', "\\|")).collect();
                        writeln!(w, "| {} |\n|{}", esc.join(" | "), " --- |".repeat(cols.len()))?;
                    }
                    Format::Html => {
                        write!(w, "<!DOCTYPE html>\n<html><head><meta charset=\"utf-8\"><title>{0}</title><style>table{{border-collapse:collapse;font:14px sans-serif}}td,th{{border:1px solid #bbb;padding:3px 8px}}th{{background:#eee}}</style></head><body><table>\n<tr>", html_escape(&o.table))?;
                        for c in &cols {
                            write!(w, "<th>{}</th>", html_escape(c))?;
                        }
                        writeln!(w, "</tr>")?;
                    }
                    _ => {}
                }
                Out::Text(w)
            }
        };
        let keys = json_keys(&cols);
        Ok(Sink { o, cols, out, n: 0, insert, keys })
    }
    fn part(o: &ExportOpts, cols: &[String]) -> Res<(Sink, Shared)> {
        let b = Shared::default();
        let o = ExportOpts { header: false, bom: false, ..o.clone() };
        let mut s = Self::writer(Box::new(BufWriter::with_capacity(1 << 16, b.clone())), o, cols.to_vec())?;
        s.flush()?;
        b.take();
        s.n = 1;
        Ok((s, b))
    }
    fn flush(&mut self) -> Res<()> {
        match &mut self.out {
            Out::Csv(c) => c.flush()?,
            Out::Text(w) => w.flush()?,
            Out::Xlsx { .. } => {}
        }
        Ok(())
    }
    pub fn row(&mut self, r: &[ValueRef<'_>]) -> Res<()> {
        self.n += 1;
        let o = &self.o;
        match &mut self.out {
            Out::Csv(c) => {
                for v in r {
                    match v {
                        ValueRef::Null => c.write_field(&o.null)?,
                        ValueRef::Text(b) | ValueRef::Blob(b) => {
                            if o.tame && matches!(b.first(), Some(b'=' | b'+' | b'-' | b'@' | b'\t' | b'\r')) {
                                c.write_field([b"'", *b].concat())?;
                            } else {
                                c.write_field(b)?;
                            }
                        }
                        v => c.write_field(display(*v).as_bytes())?,
                    }
                }
                c.write_record(None::<&[u8]>)?;
            }
            Out::Xlsx { book, row, cut, .. } => {
                if self.n >= XLSX_MAX {
                    return Err(tr("Excel est limité à 1 048 576 lignes : choisissez CSV, ou filtrez les données").into());
                }
                let sh = book.worksheet_from_index(0)?;
                for (i, v) in r.iter().enumerate() {
                    let i = i as u16;
                    match v {
                        ValueRef::Null => {}
                        ValueRef::Integer(x) if x.unsigned_abs() <= 1 << 53 => {
                            sh.write_number(*row, i, *x as f64)?;
                        }
                        ValueRef::Real(f) if f.is_finite() => {
                            sh.write_number(*row, i, *f)?;
                        }
                        v => {
                            let s = display(*v);
                            let t: String = s.chars().take(32_767).collect();
                            *cut += u32::from(t.len() < s.len());
                            sh.write_string(*row, i, t)?;
                        }
                    }
                }
                *row += 1;
            }
            Out::Text(w) => match o.format {
                Format::Json | Format::NdJson if !self.keys.is_empty() => {
                    let pretty = o.format == Format::Json && o.pretty;
                    if o.format == Format::Json {
                        w.write_all(if self.n > 1 { b",\n" } else { b"\n" })?;
                    }
                    w.write_all(b"{")?;
                    for (i, (k, v)) in self.keys.iter().zip(r).enumerate() {
                        w.write_all(match (i, pretty) {
                            (0, false) => b"",
                            (_, false) => b",",
                            (0, true) => b"\n  ",
                            _ => b",\n  ",
                        })?;
                        w.write_all(k.as_bytes())?;
                        w.write_all(if pretty { b": " } else { b":" })?;
                        match v {
                            ValueRef::Null => w.write_all(b"null")?,
                            ValueRef::Integer(i) => write!(w, "{i}")?,
                            ValueRef::Text(t) => serde_json::to_writer(&mut *w, &*String::from_utf8_lossy(t))?,
                            v => serde_json::to_writer(&mut *w, &json_value(*v))?,
                        }
                    }
                    w.write_all(match (pretty, o.format == Format::Json) {
                        (true, _) => b"\n}",
                        (_, true) => b"}",
                        _ => b"}\n",
                    })?;
                }
                Format::Json | Format::NdJson => {
                    let m: serde_json::Map<String, serde_json::Value> = self.cols.iter().cloned().zip(r.iter().map(|v| json_value(*v))).collect();
                    if o.format == Format::Json {
                        w.write_all(if self.n > 1 { b",\n" } else { b"\n" })?;
                        if o.pretty { serde_json::to_writer_pretty(&mut *w, &m)? } else { serde_json::to_writer(&mut *w, &m)? }
                    } else {
                        serde_json::to_writer(&mut *w, &m)?;
                        w.write_all(b"\n")?;
                    }
                }
                Format::Sql => {
                    w.write_all(self.insert.as_bytes())?;
                    for (i, v) in r.iter().enumerate() {
                        if i > 0 {
                            w.write_all(b",")?;
                        }
                        w.write_all(literal(*v).as_bytes())?;
                    }
                    w.write_all(b");\n")?;
                }
                Format::Markdown => {
                    let c: Vec<String> = r.iter().map(|v| display(*v).replace('<', "&lt;").replace('|', "\\|").replace("\r\n", "<br>").replace('\n', "<br>")).collect();
                    writeln!(w, "| {} |", c.join(" | "))?;
                }
                _ => {
                    w.write_all(b"<tr>")?;
                    for v in r {
                        write!(w, "<td>{}</td>", html_escape(&display(*v)))?;
                    }
                    w.write_all(b"</tr>\n")?;
                }
            },
        }
        Ok(())
    }
    pub fn finish(self) -> Res<(u64, Option<String>)> {
        let mut warn = None;
        match self.out {
            Out::Csv(mut c) => c.flush()?,
            Out::Xlsx { mut book, path, cut, .. } => {
                book.save(path)?;
                if cut > 0 {
                    warn = Some(trf!("{cut} cellule(s) tronquée(s) à 32 767 caractères, limite d'Excel", "{cut} cell(s) truncated to 32,767 characters, the Excel limit"));
                }
            }
            Out::Text(mut w) => {
                match self.o.format {
                    Format::Json => w.write_all(if self.n > 0 { b"\n]\n" } else { b"]\n" })?,
                    Format::Html => w.write_all(b"</table></body></html>\n")?,
                    _ => {}
                }
                w.flush()?;
            }
        }
        Ok((self.n, warn))
    }
}
fn ascii(c: char) -> Res<u8> {
    u8::try_from(c).ok().filter(u8::is_ascii).ok_or_else(|| Error(trf!("Séparateur non ASCII : {c}", "Separator is not ASCII: {c}")))
}

fn via_temp<T>(path: &Path, f: impl FnOnce(&Path) -> Res<T>) -> Res<T> {
    let mut n = path.file_name().ok_or(tr("Nom de fichier manquant"))?.to_os_string();
    n.push(".partiel");
    let tmp = path.with_file_name(n);
    match f(&tmp) {
        Ok(v) => {
            std::fs::rename(&tmp, path)?;
            Ok(v)
        }
        Err(e) => {
            let _ = std::fs::remove_file(&tmp);
            Err(e)
        }
    }
}

pub fn export_query(c: &Connection, ctx: &Ctx, sql: &str, path: &Path, o: ExportOpts, total: u64, pool: Option<&super::engine::Pool>) -> Res<(u64, Option<String>)> {
    via_temp(path, |p| {
        let mut st = c.prepare(sql)?;
        let cols: Vec<String> = st.column_names().map(|s| s.to_string()).collect();
        let n = cols.len();
        if let Some((pool, x)) = pool.filter(|_| o.format != Format::Xlsx).and_then(|p| Some((p, super::view::split_scan(c, sql)?))) {
            return parallel(c, ctx, pool, &x, p, &o, &cols, total);
        }
        let mut s = Sink::file(p, o, cols)?;
        let mut rows = st.query([])?;
        while let Some(r) = rows.next()? {
            let v: Vec<ValueRef<'_>> = (0..n).map(|i| r.get_ref(i)).collect::<Result<_, _>>()?;
            s.row(&v)?;
            if s.n % 4096 == 0 {
                ctx.check()?;
                ctx.progress(s.n, total);
            }
        }
        s.finish()
    })
}
fn parallel(c: &Connection, ctx: &Ctx, pool: &super::engine::Pool, x: &super::view::Split, p: &Path, o: &ExportOpts, cols: &[String], total: u64) -> Res<(u64, Option<String>)> {
    let mut f = File::create(p)?;
    let head = Shared::default();
    let mut whole = Sink::writer(Box::new(head.clone()), o.clone(), cols.to_vec())?;
    whole.flush()?;
    f.write_all(&head.take())?;
    let n = cols.len();
    super::view::scan_parts(
        c,
        ctx,
        pool,
        x,
        |rows| {
            let (mut s, b) = Sink::part(o, cols)?;
            while let Some(r) = rows.next()? {
                let v: Vec<ValueRef<'_>> = (0..n).map(|i| r.get_ref(i)).collect::<Result<_, _>>()?;
                s.row(&v)?;
                if s.n % 4096 == 0 {
                    ctx.check()?;
                }
            }
            s.flush()?;
            Ok((b.take(), s.n - 1))
        },
        |(b, k)| {
            let skip = usize::from(o.format == Format::Json && whole.n == 0 && k > 0);
            f.write_all(&b[skip..])?;
            whole.n += k;
            ctx.progress(whole.n, total);
            Ok(())
        },
    )?;
    let end = whole.finish()?;
    f.write_all(&head.take())?;
    Ok(end)
}
pub fn export_spool(ctx: &Ctx, sp: &Spool, path: &Path, o: ExportOpts) -> Res<(u64, Option<String>)> {
    via_temp(path, |p| {
        let mut s = Sink::file(p, o, sp.columns.clone())?;
        for i in 0..sp.len() {
            let v = sp.full_row(i)?;
            s.row(&v.iter().map(ValueRef::from).collect::<Vec<_>>())?;
            if i % 4096 == 0 {
                ctx.check()?;
                ctx.progress(i, sp.len());
            }
        }
        s.finish()
    })
}

#[derive(Debug, Clone)]
pub struct DumpOpts {
    pub schema: bool,
    pub data: bool,
    pub if_not_exists: bool,
    pub tables: Vec<String>,
}
pub fn dump(c: &Connection, ctx: &Ctx, s: &Schema, db: &str, path: &Path, o: &DumpOpts, pool: Option<&super::engine::Pool>) -> Res<u64> {
    via_temp(path, |p| {
        let mut w = BufWriter::with_capacity(1 << 20, File::create(p)?);
        writeln!(w, "PRAGMA foreign_keys=OFF;\nBEGIN TRANSACTION;")?;
        let ine = |sql: &str| {
            if !o.if_not_exists {
                return sql.to_string();
            }
            let up = sql.to_ascii_uppercase();
            for k in ["CREATE TABLE ", "CREATE VIRTUAL TABLE ", "CREATE UNIQUE INDEX ", "CREATE INDEX ", "CREATE VIEW ", "CREATE TRIGGER "] {
                if up.starts_with(k) && !up[k.len()..].starts_with("IF ") {
                    return format!("{}IF NOT EXISTS {}", &sql[..k.len()], &sql[k.len()..]);
                }
            }
            sql.to_string()
        };
        let keep = |t: &str| o.tables.is_empty() || o.tables.iter().any(|x| x.eq_ignore_ascii_case(t));
        let mut n = 0u64;
        let tables: Vec<&Table> = s.tables.iter().filter(|t| t.db == db && matches!(t.kind, Kind::Table | Kind::Virtual) && keep(&t.name) && !t.name.starts_with("sqlite_")).collect();
        for (k, t) in tables.iter().enumerate() {
            ctx.msg(format!("Table {}", t.name));
            ctx.progress(k as u64, tables.len() as u64);
            if o.schema {
                writeln!(w, "{};", ine(&t.sql))?;
            }
            if !o.data {
                continue;
            }
            let cols: Vec<String> = t.columns.iter().filter(|c| !c.generated()).map(|c| qid(&c.name)).collect();
            if cols.is_empty() {
                continue;
            }
            let l = cols.join(",");
            let sql = format!("SELECT {l} FROM {}", t.full_name());
            let head = format!("INSERT INTO {}({l}) VALUES(", qid(&t.name));
            let write = |w: &mut dyn Write, rows: &mut rusqlite::Rows<'_>| -> Res<u64> {
                let mut n = 0;
                while let Some(r) = rows.next()? {
                    w.write_all(head.as_bytes())?;
                    for i in 0..cols.len() {
                        if i > 0 {
                            w.write_all(b",")?;
                        }
                        w.write_all(literal(r.get_ref(i)?).as_bytes())?;
                    }
                    w.write_all(b");\n")?;
                    n += 1;
                    if n % 4096 == 0 {
                        ctx.check()?;
                    }
                }
                Ok(n)
            };
            match pool.and_then(|p| Some((p, super::view::split_scan(c, &sql)?))) {
                Some((p, x)) => {
                    let part = |rows: &mut rusqlite::Rows<'_>| {
                        let mut b = vec![];
                        let n = write(&mut b, rows)?;
                        Ok((b, n))
                    };
                    super::view::scan_parts(c, ctx, p, &x, part, |(b, k)| {
                        w.write_all(&b)?;
                        n += k;
                        Ok(())
                    })?;
                }
                None => n += write(&mut w, &mut c.prepare(&sql)?.query([])?)?,
            }
        }
        if o.data && s.tables.iter().any(|t| t.db == db && t.name == "sqlite_sequence") {
            let mut st = c.prepare(&format!("SELECT name, seq FROM {}.sqlite_sequence", qid(db)))?;
            let mut rows = st.query([])?;
            while let Some(r) = rows.next()? {
                let name: String = r.get(0)?;
                if keep(&name) {
                    writeln!(w, "DELETE FROM sqlite_sequence WHERE name={0};\nINSERT INTO sqlite_sequence(name,seq) VALUES({0},{1});", qstr(&name), literal(r.get_ref(1)?))?;
                }
            }
        }
        if o.schema {
            let ix = s.indexes.iter().filter(|i| i.db == db && !i.sql.is_empty() && keep(&i.table)).map(|i| &i.sql);
            let vw = s.tables.iter().filter(|t| t.db == db && t.kind == Kind::View && o.tables.is_empty()).map(|t| &t.sql);
            let tr = s.triggers.iter().filter(|i| i.db == db && keep(&i.table)).map(|i| &i.sql);
            for sql in ix.chain(vw).chain(tr) {
                writeln!(w, "{};", ine(sql))?;
            }
        }
        writeln!(w, "COMMIT;")?;
        w.flush()?;
        Ok(n)
    })
}

struct Counting<R> {
    r: R,
    n: Arc<AtomicU64>,
}
impl<R: Read> Read for Counting<R> {
    fn read(&mut self, b: &mut [u8]) -> std::io::Result<usize> {
        let k = self.r.read(b)?;
        self.n.fetch_add(k as u64, SeqCst);
        Ok(k)
    }
}

struct Decode<R> {
    r: R,
    d: encoding_rs::Decoder,
    out: Vec<u8>,
    pos: usize,
    end: bool,
}
impl<R: Read> Read for Decode<R> {
    fn read(&mut self, b: &mut [u8]) -> std::io::Result<usize> {
        while self.pos == self.out.len() {
            if self.end {
                return Ok(0);
            }
            let mut raw = vec![0u8; 64 << 10];
            let n = self.r.read(&mut raw)?;
            self.end = n == 0;
            let mut s = String::with_capacity(self.d.max_utf8_buffer_length(n).unwrap_or(n * 3 + 16));
            let _ = self.d.decode_to_string(&raw[..n], &mut s, self.end);
            self.out = s.into_bytes();
            self.pos = 0;
        }
        let n = b.len().min(self.out.len() - self.pos);
        b[..n].copy_from_slice(&self.out[self.pos..self.pos + n]);
        self.pos += n;
        Ok(n)
    }
}
pub const ENCODINGS: &[&str] = &["utf-8", "windows-1252", "iso-8859-15", "utf-16le", "utf-16be", "macintosh", "windows-1251", "shift_jis", "gbk", "big5", "euc-kr"];

fn open(path: &Path, enc: &str) -> Res<(Box<dyn Read>, Arc<AtomicU64>, u64)> {
    let f = File::open(path)?;
    let size = f.metadata()?.len();
    let n: Arc<AtomicU64> = Default::default();
    let c = Counting { r: f, n: n.clone() };
    let e = encoding_rs::Encoding::for_label(enc.as_bytes()).ok_or_else(|| Error(trf!("Encodage inconnu : {enc}", "Unknown encoding: {enc}")))?;
    Ok((Box::new(Decode { r: c, d: e.new_decoder(), out: vec![], pos: 0, end: false }), n, size))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OnConflict {
    Abort,
    Ignore,
    Replace,
}
#[derive(Debug, Clone)]
pub struct CsvOpts {
    pub table: String,
    pub header: bool,
    pub delimiter: char,
    pub quote: char,
    pub encoding: String,
    pub trim: bool,
    pub empty_null: bool,
    pub detect: bool,
    pub conflict: OnConflict,
}
impl Default for CsvOpts {
    fn default() -> Self {
        CsvOpts { table: String::new(), header: true, delimiter: ',', quote: '"', encoding: "utf-8".into(), trim: false, empty_null: true, detect: true, conflict: OnConflict::Abort }
    }
}
impl CsvOpts {
    fn reader(&self, r: Box<dyn Read>) -> Res<csv::Reader<Box<dyn Read>>> {
        Ok(csv::ReaderBuilder::new()
            .delimiter(ascii(self.delimiter)?)
            .quote(ascii(self.quote)?)
            .flexible(true)
            .has_headers(false)
            .trim(if self.trim { csv::Trim::All } else { csv::Trim::None })
            .buffer_capacity(1 << 20)
            .from_reader(r))
    }
}

pub fn sniff_csv(path: &Path) -> Res<CsvOpts> {
    let mut b = vec![];
    File::open(path)?.take(256 << 10).read_to_end(&mut b)?;
    let mut o = CsvOpts { table: path.file_stem().map(|s| s.to_string_lossy().into()).unwrap_or_default(), ..Default::default() };
    if b.starts_with(b"\xFF\xFE") {
        o.encoding = "utf-16le".into();
    } else if b.starts_with(b"\xFE\xFF") {
        o.encoding = "utf-16be".into();
    } else if let Err(e) = std::str::from_utf8(&b) {
        if e.error_len().is_some() {
            o.encoding = "windows-1252".into();
        }
    }
    let enc = encoding_rs::Encoding::for_label(o.encoding.as_bytes()).unwrap();
    let text = enc.decode(&b).0.into_owned();
    let mut best = 0;
    for d in [',', ';', '\t', '|'] {
        let mut r = CsvOpts { delimiter: d, ..o.clone() }.reader(Box::new(std::io::Cursor::new(text.clone().into_bytes())))?;
        let lens: Vec<usize> = r.records().take(20).flatten().map(|r| r.len()).collect();
        let first = lens.first().copied().unwrap_or(0);
        let score = lens.iter().filter(|&&l| l == first).count() * first;
        if first > 1 && score > best {
            best = score;
            o.delimiter = d;
        }
    }
    Ok(o)
}

pub fn preview_csv(path: &Path, o: &CsvOpts, n: usize) -> Res<(Vec<String>, Vec<Vec<String>>)> {
    let (r, _, _) = open(path, &o.encoding)?;
    let mut rows: Vec<Vec<String>> = o.reader(r)?.records().take(n + 1).map(|r| r.map(|r| r.iter().map(Into::into).collect())).collect::<Result<_, _>>()?;
    let w = rows.iter().map(Vec::len).max().unwrap_or(0);
    let mut names: Vec<String> = if o.header && !rows.is_empty() { rows.remove(0) } else { vec![] };
    names.resize(w.max(names.len()), String::new());
    for i in 0..names.len() {
        if names[i].trim().is_empty() {
            names[i] = format!("champ{}", i + 1);
        }
        let base = names[i].clone();
        let mut k = 2;
        while names[..i].iter().any(|x| x.eq_ignore_ascii_case(&names[i])) {
            names[i] = format!("{base}_{k}");
            k += 1;
        }
    }
    rows.truncate(n);
    Ok((names, rows))
}

fn kind_of(s: &str) -> u8 {
    let d = s.strip_prefix('-').unwrap_or(s);
    if d.is_empty() || !d.as_bytes()[0].is_ascii_digit() || d.len() > 1 && d.starts_with('0') && !d.starts_with("0.") {
        2
    } else if s.parse::<i64>().is_ok() {
        0
    } else if d.len() < 17 && d.bytes().all(|b| b.is_ascii_digit() || b == b'.') && s.parse::<f64>().is_ok() {
        1
    } else {
        2
    }
}
pub fn detect_types(rows: &[Vec<String>], n: usize) -> Vec<&'static str> {
    (0..n)
        .map(|i| {
            let k = rows.iter().filter_map(|r| r.get(i)).filter(|s| !s.is_empty()).map(|s| kind_of(s)).max();
            ["INTEGER", "REAL", "TEXT"][k.unwrap_or(2) as usize]
        })
        .collect()
}

fn insert_sql(table: &str, cols: &[String], oc: OnConflict) -> String {
    let or = match oc {
        OnConflict::Abort => "",
        OnConflict::Ignore => " OR IGNORE",
        OnConflict::Replace => " OR REPLACE",
    };
    format!(
        "INSERT{or} INTO main.{}({}) VALUES({})",
        qid(table),
        cols.iter().map(|c| qid(c)).collect::<Vec<_>>().join(","),
        (1..=cols.len()).map(|i| format!("?{i}")).collect::<Vec<_>>().join(",")
    )
}
fn table_columns(c: &Connection, table: &str) -> Res<Vec<String>> {
    Ok(c.prepare("SELECT name FROM pragma_table_xinfo(?1,'main') WHERE hidden=0")?.query_map([table], |r| r.get(0))?.collect::<Result<_, _>>()?)
}

pub fn import_csv(c: &Connection, ctx: &Ctx, path: &Path, o: &CsvOpts) -> Res<u64> {
    let (names, sample) = preview_csv(path, o, 5000)?;
    if names.is_empty() {
        return Err(tr("Le fichier est vide").into());
    }
    let existing = table_columns(c, &o.table)?;
    let cols: Vec<String> = if existing.is_empty() {
        let ty = if o.detect { detect_types(&sample, names.len()) } else { vec!["TEXT"; names.len()] };
        let d: Vec<String> = names.iter().zip(ty).map(|(n, t)| format!("{} {t}", qid(n))).collect();
        c.execute_batch(&format!("CREATE TABLE main.{}({})", qid(&o.table), d.join(",")))?;
        names.clone()
    } else if o.header && names.iter().all(|n| existing.iter().any(|e| e.eq_ignore_ascii_case(n))) {
        names.clone()
    } else if existing.len() >= names.len() {
        existing[..names.len()].to_vec()
    } else {
        return Err(trf!("La table « {} » a {} colonnes, le fichier en a {}", "Table “{}” has {} columns, the file has {}", o.table, existing.len(), names.len()).into());
    };
    drop(sample);
    let (r, read, size) = open(path, &o.encoding)?;
    let mut rd = o.reader(r)?;
    let mut st = c.prepare(&insert_sql(&o.table, &cols, o.conflict))?;
    let mut rec = csv::StringRecord::new();
    let mut n = 0u64;
    let mut line = 0u64;
    while rd.read_record(&mut rec).map_err(|e| Error(trf!("Ligne {} : {e}", "Row {}: {e}", line + 1)))? {
        line += 1;
        if o.header && line == 1 {
            continue;
        }
        if rec.len() > cols.len() {
            return Err(trf!("Ligne {line} : {} champs au lieu de {}. Vérifiez le séparateur et les guillemets.", "Row {line}: {} fields instead of {}. Check the separator and the quotes.", rec.len(), cols.len()).into());
        }
        for i in 0..cols.len() {
            match rec.get(i) {
                None => st.raw_bind_parameter(i + 1, rusqlite::types::Null)?,
                Some("") if o.empty_null => st.raw_bind_parameter(i + 1, rusqlite::types::Null)?,
                Some(s) => st.raw_bind_parameter(i + 1, s)?,
            }
        }
        n += st.raw_execute().map_err(|e| Error(trf!("Ligne {line} : {}", "Row {line}: {}", Error::from(e))))? as u64;
        if line % 4096 == 0 {
            ctx.check()?;
            ctx.progress(read.load(SeqCst), size);
            ctx.msg(trf!("{} lignes", "{} rows", super::thousands(n)));
        }
    }
    Ok(n)
}

fn from_json(v: serde_json::Value) -> Value {
    use serde_json::Value as J;
    match v {
        J::Null => Value::Null,
        J::Bool(b) => Value::Integer(b.into()),
        J::Number(n) => n.as_i64().map(Value::Integer).or_else(|| n.as_f64().map(Value::Real)).unwrap_or_else(|| Value::Text(n.to_string())),
        J::String(s) => Value::Text(s),
        v => Value::Text(v.to_string()),
    }
}

pub fn import_json(c: &Connection, ctx: &Ctx, path: &Path, table: &str) -> Res<u64> {
    let (r, read, size) = open(path, "utf-8")?;
    let mut r = BufReader::with_capacity(1 << 20, r);
    let mut cols = table_columns(c, table)?;
    let fresh = cols.is_empty();
    let mut n = 0u64;
    let mut each = |v: serde_json::Value| -> Res<()> {
        let serde_json::Value::Object(m) = v else { return Err(trf!("Élément {} : un objet JSON est attendu", "Item {}: a JSON object is expected", n + 1).into()) };
        for k in m.keys() {
            if !cols.iter().any(|c| c.eq_ignore_ascii_case(k)) {
                if !fresh {
                    return Err(trf!("La table « {table} » n'a pas de colonne « {k} »", "Table “{table}” has no column “{k}”").into());
                }
                c.execute_batch(&if cols.is_empty() { format!("CREATE TABLE main.{}({})", qid(table), qid(k)) } else { format!("ALTER TABLE main.{} ADD COLUMN {}", qid(table), qid(k)) })?;
                cols.push(k.clone());
            }
        }
        if m.is_empty() {
            return Ok(());
        }
        let (ks, vs): (Vec<String>, Vec<Value>) = m.into_iter().map(|(k, v)| (k, from_json(v))).unzip();
        c.prepare_cached(&insert_sql(table, &ks, OnConflict::Abort))?.execute(params_from_iter(vs))?;
        n += 1;
        if n % 2048 == 0 {
            ctx.check()?;
            ctx.progress(read.load(SeqCst), size);
        }
        Ok(())
    };
    let first = loop {
        let b = r.fill_buf()?;
        match b.first() {
            Some(b) if b.is_ascii_whitespace() => r.consume(1),
            x => break x.copied(),
        }
    };
    if first == Some(b'[') {
        struct Seq<'a, F>(&'a mut F, &'a mut Option<Error>);
        impl<'de, F: FnMut(serde_json::Value) -> Res<()>> serde::de::Visitor<'de> for Seq<'_, F> {
            type Value = ();
            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str(tr("un tableau d'objets"))
            }
            fn visit_seq<A: serde::de::SeqAccess<'de>>(self, mut a: A) -> Result<(), A::Error> {
                while let Some(v) = a.next_element()? {
                    if let Err(e) = (self.0)(v) {
                        *self.1 = Some(e);
                        return Err(serde::de::Error::custom(tr("arrêt")));
                    }
                }
                Ok(())
            }
        }
        let mut err = None;
        let res = serde::Deserializer::deserialize_seq(&mut serde_json::Deserializer::from_reader(r), Seq(&mut each, &mut err));
        if let Some(e) = err {
            return Err(e);
        }
        res?;
    } else {
        for v in serde_json::Deserializer::from_reader(r).into_iter::<serde_json::Value>() {
            each(v?)?;
        }
    }
    Ok(n)
}

pub fn run_file(c: &Connection, ctx: &Ctx, path: &Path) -> Res<u64> {
    c.execute_batch("BEGIN")?;
    let r = script(c, ctx, path, true);
    if !c.is_autocommit() {
        c.execute_batch(if r.is_ok() { "COMMIT" } else { "ROLLBACK" })?;
    }
    r
}
pub fn import_sql(c: &mut Connection, ctx: &Ctx, path: &Path) -> Res<u64> {
    super::engine::guarded(c, |c| script(c, ctx, path, false))
}
fn script(c: &Connection, ctx: &Ctx, path: &Path, alone: bool) -> Res<u64> {
    let size = std::fs::metadata(path)?.len();
    let mut r = StatementReader::new(BufReader::with_capacity(1 << 20, File::open(path)?));
    let mut n = 0u64;
    while let Some(s) = r.next()? {
        let w = super::sql::first_word(&s);
        if matches!(w.as_str(), "" | "BEGIN" | "COMMIT" | "END" | "ROLLBACK") {
            continue;
        }
        let run = || -> Res<()> {
            if alone && matches!(w.as_str(), "VACUUM" | "PRAGMA" | "ATTACH" | "DETACH") {
                c.execute_batch("COMMIT")?;
                let r = c.execute_batch(&s);
                c.execute_batch("BEGIN")?;
                return Ok(r?);
            }
            if w != "INSERT" && w != "REPLACE" {
                return super::engine::execute(c, &s);
            }
            let mut st = c.prepare(&s)?;
            st.raw_query().next()?;
            Ok(())
        };
        run().map_err(|e| {
            if e.is_cancelled() { e } else { Error(trf!("Instruction {} : {e}\n{}", "Statement {}: {e}\n{}", n + 1, s.trim().chars().take(300).collect::<String>())) }
        })?;
        n += 1;
        if n % 1024 == 0 {
            ctx.check()?;
            ctx.progress(r.read, size);
            ctx.msg(trf!("{} instructions", "{} statements", super::thousands(n)));
        }
    }
    Ok(n)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn b64() {
        assert_eq!([base64(b""), base64(b"M"), base64(b"Ma"), base64(b"Man")], ["", "TQ==", "TWE=", "TWFu"]);
    }
    #[test]
    fn types() {
        assert_eq!(["12", "-3", "007", "0", "1.5", "+3", "1e5", "0.5", "9223372036854775808"].map(kind_of), [0, 0, 2, 0, 1, 2, 2, 1, 2]);
    }
}
