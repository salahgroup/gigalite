pub mod ddl;
pub mod engine;
pub mod io;
pub mod psort;
pub mod schema;
pub mod spool;
pub mod sql;
pub mod tools;
pub mod vfs;
pub mod view;

use crate::lang::tr;
use rusqlite::types::{Value, ValueRef};
use std::fmt;

#[derive(Debug, Clone, PartialEq)]
pub struct Error(pub String);
pub type Res<T> = Result<T, Error>;

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}
impl std::error::Error for Error {}
macro_rules! from_err {
    ($($t:ty),*) => {$(impl From<$t> for Error { fn from(e: $t) -> Self { Error(e.to_string()) } })*};
}
from_err!(std::io::Error, csv::Error, serde_json::Error, rust_xlsxwriter::XlsxError, regex::Error);
impl From<rusqlite::Error> for Error {
    fn from(e: rusqlite::Error) -> Self {
        use rusqlite::ffi::ErrorCode as C;
        let hint = match e.sqlite_error_code() {
            Some(C::OperationInterrupted) => return Error(CANCELLED.into()),
            Some(C::DatabaseBusy | C::DatabaseLocked) => tr(" — la base est utilisée par une autre opération ou un autre programme"),
            Some(C::NotADatabase) => tr(" — fichier chiffré, mauvaise clé, ou ce n'est pas une base SQLite"),
            Some(C::ReadOnly) => tr(" — la base est ouverte en lecture seule"),
            _ => "",
        };
        Error(format!("{e}{hint}"))
    }
}
impl From<&str> for Error {
    fn from(e: &str) -> Self {
        Error(e.into())
    }
}
impl From<String> for Error {
    fn from(e: String) -> Self {
        Error(e)
    }
}
pub const CANCELLED: &str = "Opération annulée";
impl Error {
    pub fn is_cancelled(&self) -> bool {
        self.0 == CANCELLED
    }
}

pub fn qid(s: &str) -> String {
    format!("\"{}\"", s.replace('"', "\"\""))
}
pub fn qstr(s: &str) -> String {
    if s.contains('\0') {
        return format!("CAST({} AS TEXT)", qblob(s.as_bytes()));
    }
    format!("'{}'", s.replace('\'', "''"))
}
pub fn qblob(b: &[u8]) -> String {
    let mut s = String::with_capacity(b.len() * 2 + 3);
    s.push_str("X'");
    for x in b {
        s.push(char::from(HEX[(x >> 4) as usize]));
        s.push(char::from(HEX[(x & 15) as usize]));
    }
    s.push('\'');
    s
}
const HEX: &[u8; 16] = b"0123456789ABCDEF";

pub fn fmt_real(f: f64) -> String {
    if f.is_nan() {
        "NaN".into()
    } else if f.is_infinite() {
        if f > 0.0 { "Inf".into() } else { "-Inf".into() }
    } else if f == f.trunc() && f.abs() < 1e15 {
        format!("{f:.1}")
    } else if f != 0.0 && (f.abs() < 1e-5 || f.abs() >= 1e15) {
        format!("{f:e}")
    } else {
        f.to_string()
    }
}

pub fn literal(v: ValueRef<'_>) -> String {
    match v {
        ValueRef::Null => "NULL".into(),
        ValueRef::Integer(i) => i.to_string(),
        ValueRef::Real(f) if f.is_infinite() => (if f > 0.0 { "9e999" } else { "-9e999" }).into(),
        ValueRef::Real(f) => fmt_real(f),
        ValueRef::Text(t) => match std::str::from_utf8(t) {
            Ok(s) => qstr(s),
            Err(_) => format!("CAST({} AS TEXT)", qblob(t)),
        },
        ValueRef::Blob(b) => qblob(b),
    }
}

pub fn display(v: ValueRef<'_>) -> std::borrow::Cow<'_, str> {
    match v {
        ValueRef::Null => "".into(),
        ValueRef::Integer(i) => i.to_string().into(),
        ValueRef::Real(f) => fmt_real(f).into(),
        ValueRef::Text(t) => String::from_utf8_lossy(t),
        ValueRef::Blob(b) => String::from_utf8_lossy(b),
    }
}

pub const CELL_INLINE: usize = 2048;
pub const PREVIEW: usize = 256;

#[derive(Debug, Clone, PartialEq)]
pub enum Cell {
    Null,
    Int(i64),
    Real(f64),
    Text(String),
    Blob(Vec<u8>),
    Big { text: bool, len: u64, preview: Vec<u8> },
}

impl Cell {
    pub fn from_ref(v: ValueRef<'_>) -> Cell {
        match v {
            ValueRef::Null => Cell::Null,
            ValueRef::Integer(i) => Cell::Int(i),
            ValueRef::Real(f) => Cell::Real(f),
            ValueRef::Text(t) if t.len() <= CELL_INLINE => match std::str::from_utf8(t) {
                Ok(s) => Cell::Text(s.into()),
                Err(_) => Cell::Big { text: true, len: t.len() as u64, preview: t[..t.len().min(PREVIEW)].to_vec() },
            },
            ValueRef::Text(t) => Cell::Big { text: true, len: t.len() as u64, preview: t[..PREVIEW].to_vec() },
            ValueRef::Blob(b) if b.len() <= CELL_INLINE => Cell::Blob(b.to_vec()),
            ValueRef::Blob(b) => Cell::Big { text: false, len: b.len() as u64, preview: b[..PREVIEW].to_vec() },
        }
    }
    pub fn full(&self) -> Option<Value> {
        Some(match self {
            Cell::Null => Value::Null,
            Cell::Int(i) => Value::Integer(*i),
            Cell::Real(f) => Value::Real(*f),
            Cell::Text(s) => Value::Text(s.clone()),
            Cell::Blob(b) => Value::Blob(b.clone()),
            Cell::Big { .. } => return None,
        })
    }
    pub fn is_numeric(&self) -> bool {
        matches!(self, Cell::Int(_) | Cell::Real(_))
    }
    pub fn as_f64(&self) -> Option<f64> {
        match self {
            Cell::Int(i) => Some(*i as f64),
            Cell::Real(f) => Some(*f),
            Cell::Text(s) => s.trim().parse().ok(),
            _ => None,
        }
    }
    pub fn short(&self) -> String {
        match self {
            Cell::Null => "NULL".into(),
            Cell::Int(i) => i.to_string(),
            Cell::Real(f) => fmt_real(*f),
            Cell::Text(s) => one_line(s),
            Cell::Blob(b) => format!("BLOB · {}", human(b.len() as u64)),
            Cell::Big { text: true, len, preview } => format!("{}… ({})", one_line(&String::from_utf8_lossy(preview)), human(*len)),
            Cell::Big { len, .. } => format!("BLOB · {}", human(*len)),
        }
    }
    pub fn edit_or_short(&self) -> String {
        match self {
            Cell::Text(s) => s.clone(),
            c => c.short(),
        }
    }
    pub fn edit_text(&self) -> String {
        match self {
            Cell::Null => String::new(),
            Cell::Int(i) => i.to_string(),
            Cell::Real(f) => fmt_real(*f),
            Cell::Text(s) => s.clone(),
            Cell::Blob(b) => String::from_utf8_lossy(b).into(),
            Cell::Big { preview, .. } => String::from_utf8_lossy(preview).into(),
        }
    }
}

fn one_line(s: &str) -> String {
    let cut: String = s.chars().take(PREVIEW).collect();
    if cut.contains(['\n', '\r', '\t']) { cut.replace("\r\n", "⏎").replace(['\n', '\r'], "⏎").replace('\t', " ") } else { cut }
}

pub fn human(n: u64) -> String {
    const U: [&str; 5] = ["o", "Ko", "Mo", "Go", "To"];
    let (mut f, mut i) = (n as f64, 0);
    while f >= 1024.0 && i < 4 {
        f /= 1024.0;
        i += 1;
    }
    if crate::lang::english() {
        return if i == 0 { format!("{n} B") } else { format!("{f:.1} {}", ["B", "KB", "MB", "GB", "TB"][i]) };
    }
    if i == 0 { format!("{n} o") } else { format!("{f:.1} {}", U[i]).replace('.', ",") }
}
pub fn count(n: u64, one: &str) -> String {
    if crate::lang::english() {
        let (a, b) = one.split_once(' ').map_or((one, String::new()), |(a, b)| (a, format!(" {b}")));
        let s = match a {
            _ if n == 1 => "",
            a if a.ends_with(['x', 's']) => "es",
            _ => "s",
        };
        return format!("{} {a}{s}{b}", thousands(n));
    }
    let w: Vec<String> = one.split(' ').map(|w| if n > 1 && !w.ends_with(['s', 'x', 'à']) { format!("{w}s") } else { w.into() }).collect();
    format!("{} {}", thousands(n), w.join(" "))
}
pub fn thousands(n: u64) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i) % 3 == 0 {
            out.push(if crate::lang::english() { ',' } else { '\u{a0}' });
        }
        out.push(c);
    }
    out
}

#[derive(Debug, Clone, PartialEq)]
pub enum RowKey {
    None,
    Rowid(i64),
    Pk(Vec<Value>),
}

#[derive(Debug, Clone)]
pub struct Row {
    pub key: RowKey,
    pub cells: Vec<Cell>,
}
