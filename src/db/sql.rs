use super::Res;
use std::io::BufRead;
use std::ops::Range;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tok {
    Space,
    Comment,
    Keyword,
    Ident,
    Quoted,
    Str,
    Num,
    Param,
    Op,
}

pub const KEYWORDS: &[&str] = &[
    "ABORT", "ACTION", "ADD", "AFTER", "ALL", "ALTER", "ALWAYS", "ANALYZE", "AND", "AS", "ASC", "ATTACH", "AUTOINCREMENT", "BEFORE", "BEGIN", "BETWEEN", "BY", "CASCADE", "CASE", "CAST", "CHECK",
    "COLLATE", "COLUMN", "COMMIT", "CONFLICT", "CONSTRAINT", "CREATE", "CROSS", "CURRENT", "CURRENT_DATE", "CURRENT_TIME", "CURRENT_TIMESTAMP", "DATABASE", "DEFAULT", "DEFERRABLE", "DEFERRED",
    "DELETE", "DESC", "DETACH", "DISTINCT", "DO", "DROP", "EACH", "ELSE", "END", "ESCAPE", "EXCEPT", "EXCLUDE", "EXCLUSIVE", "EXISTS", "EXPLAIN", "FAIL", "FILTER", "FIRST", "FOLLOWING", "FOR",
    "FOREIGN", "FROM", "FULL", "GENERATED", "GLOB", "GROUP", "GROUPS", "HAVING", "IF", "IGNORE", "IMMEDIATE", "IN", "INDEX", "INDEXED", "INITIALLY", "INNER", "INSERT", "INSTEAD", "INTERSECT",
    "INTO", "IS", "ISNULL", "JOIN", "KEY", "LAST", "LEFT", "LIKE", "LIMIT", "MATCH", "MATERIALIZED", "NATURAL", "NO", "NOT", "NOTHING", "NOTNULL", "NULL", "NULLS", "OF", "OFFSET", "ON", "OR",
    "ORDER", "OTHERS", "OUTER", "OVER", "PARTITION", "PLAN", "PRAGMA", "PRECEDING", "PRIMARY", "QUERY", "RAISE", "RANGE", "RECURSIVE", "REFERENCES", "REGEXP", "REINDEX", "RELEASE", "RENAME",
    "REPLACE", "RESTRICT", "RETURNING", "RIGHT", "ROLLBACK", "ROW", "ROWS", "SAVEPOINT", "SELECT", "SET", "STRICT", "TABLE", "TEMP", "TEMPORARY", "THEN", "TIES", "TO", "TRANSACTION", "TRIGGER",
    "UNBOUNDED", "UNION", "UNIQUE", "UPDATE", "USING", "VACUUM", "VALUES", "VIEW", "VIRTUAL", "WHEN", "WHERE", "WINDOW", "WITH", "WITHOUT",
];
pub const FUNCTIONS: &[&str] = &[
    "abs", "avg", "ceil", "changes", "char", "coalesce", "concat", "concat_ws", "count", "cume_dist", "date", "datetime", "dense_rank", "exp", "first_value", "floor", "format", "glob", "group_concat",
    "hex", "ifnull", "iif", "instr", "json", "json_array", "json_array_length", "json_each", "json_extract", "json_group_array", "json_group_object", "json_object", "json_set", "json_tree", "json_type",
    "json_valid", "julianday", "lag", "last_insert_rowid", "last_value", "lead", "length", "like", "ln", "log", "lower", "ltrim", "max", "min", "mod", "nth_value", "ntile", "nullif", "octet_length",
    "percent_rank", "pow", "printf", "quote", "random", "randomblob", "rank", "replace", "round", "row_number", "rtrim", "sign", "sqlite_version", "sqrt", "strftime", "substr", "sum", "time",
    "timediff", "total", "total_changes", "trim", "typeof", "unhex", "unicode", "unixepoch", "upper", "zeroblob",
];
pub fn is_keyword(s: &str) -> bool {
    KEYWORDS.binary_search(&s.to_ascii_uppercase().as_str()).is_ok()
}

fn ident_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_' || b == b'$' || b >= 0x80
}

pub fn tokenize(s: &str) -> Vec<(Tok, Range<usize>)> {
    let b = s.as_bytes();
    let mut v = vec![];
    let mut i = 0;
    while i < b.len() {
        let st = i;
        let at = |k: usize| b.get(k).copied().unwrap_or(0);
        let until = |mut k: usize, f: &dyn Fn(u8) -> bool| {
            while k < b.len() && f(b[k]) {
                k += 1;
            }
            k
        };
        let quoted = |mut k: usize, q: u8| {
            while k < b.len() {
                if b[k] == q {
                    if q != b']' && at(k + 1) == q {
                        k += 1;
                    } else {
                        return k + 1;
                    }
                }
                k += 1;
            }
            k
        };
        let t = match b[i] {
            c if c.is_ascii_whitespace() => {
                i = until(i, &|c| c.is_ascii_whitespace());
                Tok::Space
            }
            b'-' if at(i + 1) == b'-' => {
                i = until(i, &|c| c != b'\n');
                Tok::Comment
            }
            b'/' if at(i + 1) == b'*' => {
                i = s[i + 2..].find("*/").map_or(b.len(), |p| i + p + 4);
                Tok::Comment
            }
            b'\'' => {
                i = quoted(i + 1, b'\'');
                Tok::Str
            }
            b'x' | b'X' if at(i + 1) == b'\'' => {
                i = quoted(i + 2, b'\'');
                Tok::Str
            }
            b'"' | b'`' => {
                i = quoted(i + 1, b[i]);
                Tok::Quoted
            }
            b'[' => {
                i = quoted(i + 1, b']');
                Tok::Quoted
            }
            c if c.is_ascii_digit() || c == b'.' && at(i + 1).is_ascii_digit() => {
                i += 1;
                while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'.' || b[i] == b'_' || matches!(b[i], b'+' | b'-') && matches!(b[i - 1], b'e' | b'E') && at(st + 1) != b'x') {
                    i += 1;
                }
                Tok::Num
            }
            b'?' | b':' | b'@' | b'$' if b[i] == b'?' || ident_byte(at(i + 1)) => {
                i = until(i + 1, &ident_byte);
                Tok::Param
            }
            c if ident_byte(c) => {
                i = until(i, &ident_byte);
                if is_keyword(&s[st..i]) { Tok::Keyword } else { Tok::Ident }
            }
            _ => {
                i += 1;
                Tok::Op
            }
        };
        v.push((t, st..i));
    }
    v
}

#[derive(Default)]
struct Splitter {
    mode: u8,
    prev: u8,
    word: Vec<u8>,
    words: u32,
    create: bool,
    trigger: bool,
    end: bool,
    after_semi: bool,
    content: bool,
}
impl Splitter {
    fn finish_word(&mut self) {
        if self.word.is_empty() {
            return;
        }
        let w = self.word.to_ascii_uppercase();
        self.words += 1;
        match self.words {
            1 => self.create = w == b"CREATE",
            2 | 3 if self.create && w == b"TRIGGER" => self.trigger = true,
            _ => {}
        }
        self.end = self.trigger && w == b"END" && self.after_semi;
        self.after_semi = false;
        self.word.clear();
    }
    fn feed(&mut self, c: u8) -> bool {
        let prev = std::mem::replace(&mut self.prev, c);
        match self.mode {
            b'-' => {
                if c == b'\n' {
                    self.mode = 0;
                }
                return false;
            }
            b'*' => {
                if c == b'/' && prev == b'*' {
                    self.mode = 0;
                    self.prev = 0;
                }
                return false;
            }
            0 => {}
            q => {
                if c == q {
                    self.mode = 0;
                }
                return false;
            }
        }
        if ident_byte(c) {
            if self.word.len() < 16 {
                self.word.push(c);
            }
            self.content = true;
            return false;
        }
        self.finish_word();
        match c {
            b'-' if prev == b'-' => self.mode = b'-',
            b'*' if prev == b'/' => {
                self.mode = b'*';
                self.prev = 0;
            }
            b'\'' | b'"' | b'`' => {
                self.mode = c;
                self.content = true;
                self.end = false;
            }
            b'[' => {
                self.mode = b']';
                self.content = true;
            }
            b';' => {
                if !self.trigger || self.end {
                    let had = self.content;
                    *self = Splitter::default();
                    return had;
                }
                self.after_semi = true;
            }
            _ => {}
        }
        false
    }
}

pub fn split(s: &str) -> Vec<Range<usize>> {
    let mut sp = Splitter::default();
    let (mut out, mut st) = (vec![], 0);
    let trim = |r: Range<usize>| {
        let t = &s[r.clone()];
        let a = r.start + (t.len() - t.trim_start_matches(|c: char| c.is_whitespace() || c == ';').len());
        a..(a + s[a..r.end].trim_end().len())
    };
    for (i, c) in s.bytes().enumerate() {
        if sp.feed(c) {
            out.push(trim(st..i));
            st = i + 1;
        }
    }
    if tokenize(&s[st..]).iter().any(|(t, r)| !matches!(t, Tok::Space | Tok::Comment) && &s[st..][r.clone()] != ";") {
        out.push(trim(st..s.len()));
    }
    out
}

pub fn first_word(s: &str) -> String {
    tokenize(s).into_iter().find(|(t, _)| !matches!(t, Tok::Space | Tok::Comment)).map(|(_, r)| s[r].to_ascii_uppercase()).unwrap_or_default()
}

pub const KEY_PRAGMAS: [&str; 6] = ["key", "rekey", "hexkey", "hexrekey", "textkey", "textrekey"];
pub fn hide_keys(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut done = 0;
    for r in split(s) {
        let t: Vec<Range<usize>> = tokenize(&s[r.clone()]).into_iter().filter(|t| !matches!(t.0, Tok::Space | Tok::Comment)).map(|t| r.start + t.1.start..r.start + t.1.end).collect();
        let word = |i: usize| t.get(i).map(|x| s[x.clone()].trim_matches(['"', '`', '[', ']', '\'']).to_ascii_lowercase()).unwrap_or_default();
        let at = (0..t.len()).find(|&i| !["explain", "query", "plan"].contains(&word(i).as_str())).unwrap_or(0);
        let from = match word(at).as_str() {
            "pragma" => {
                let i = if word(at + 2) == "." { at + 3 } else { at + 1 };
                KEY_PRAGMAS.contains(&word(i).as_str()).then_some(i + 1)
            }
            "attach" => (at + 1..t.len()).find(|&i| s[t[i].clone()].eq_ignore_ascii_case("key")).map(|i| i + 1),
            _ => None,
        };
        if let Some(x) = from.and_then(|i| t.get(i)) {
            out += &s[done..x.start];
            out += "<…>";
            done = r.end;
        }
    }
    out += &s[done..];
    out
}
pub fn holds_key(s: &str) -> bool {
    let low = s.to_ascii_lowercase();
    low.contains("key") && (low.contains("pragma") || low.contains("attach")) && hide_keys(s) != s
}

pub struct StatementReader<R> {
    r: R,
    sp: Splitter,
    pub read: u64,
}
impl<R: BufRead> StatementReader<R> {
    pub fn new(r: R) -> Self {
        StatementReader { r, sp: Default::default(), read: 0 }
    }
    pub fn next(&mut self) -> Res<Option<String>> {
        let mut acc: Vec<u8> = vec![];
        loop {
            let buf = self.r.fill_buf()?;
            if buf.is_empty() {
                let s = String::from_utf8_lossy(&acc).into_owned();
                return Ok((!split(&s).is_empty()).then_some(s));
            }
            let end = buf.iter().position(|&c| self.sp.feed(c));
            let n = end.map_or(buf.len(), |e| e + 1);
            acc.extend_from_slice(&buf[..n]);
            self.r.consume(n);
            self.read += n as u64;
            if end.is_some() {
                if acc.starts_with(b"\xEF\xBB\xBF") {
                    acc.drain(..3);
                }
                return Ok(Some(String::from_utf8(acc).unwrap_or_else(|e| String::from_utf8_lossy(e.as_bytes()).into())));
            }
        }
    }
}

pub fn format_sql(s: &str) -> String {
    const BREAK: &[&str] = &["SELECT", "FROM", "WHERE", "GROUP", "ORDER", "HAVING", "LIMIT", "UNION", "EXCEPT", "INTERSECT", "VALUES", "SET", "LEFT", "INNER", "CROSS", "NATURAL", "RETURNING", "WINDOW"];
    let toks = tokenize(s);
    let mut out = String::new();
    let mut depth = 0usize;
    let mut last_word = String::new();
    let mut space = false;
    let nl = |out: &mut String, n: usize| {
        let t = out.trim_end().len();
        out.truncate(t);
        if !out.is_empty() {
            out.push('\n');
            out.push_str(&"    ".repeat(n));
        }
    };
    for (t, r) in toks {
        let x = &s[r];
        match t {
            Tok::Space => space = true,
            Tok::Comment => {
                if space && !out.is_empty() && !out.ends_with([' ', '\n']) {
                    out.push(' ');
                }
                out.push_str(x);
                nl(&mut out, depth);
                space = false;
            }
            _ => {
                let w = if t == Tok::Keyword { x.to_ascii_uppercase() } else { x.to_string() };
                let join = w == "JOIN" && !["LEFT", "INNER", "CROSS", "NATURAL", "OUTER", "RIGHT", "FULL"].contains(&last_word.as_str());
                if t == Tok::Keyword && (BREAK.contains(&w.as_str()) || join) && !out.ends_with('(') && last_word != "NATURAL" {
                    nl(&mut out, depth);
                } else if t == Tok::Keyword && (w == "AND" || w == "OR") && depth == 0 {
                    nl(&mut out, 1);
                } else if space && !out.is_empty() && !out.ends_with([' ', '\n', '(']) && w != ")" && w != "," && w != ";" {
                    out.push(' ');
                }
                if w == "(" {
                    depth += 1;
                } else if w == ")" {
                    depth = depth.saturating_sub(1);
                }
                out.push_str(&w);
                space = false;
                if w == "," {
                    out.push(' ');
                } else if w == ";" {
                    out.push('\n');
                    depth = 0;
                }
                last_word = w;
            }
        }
    }
    out.trim_end().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    fn parts(s: &str) -> Vec<&str> {
        split(s).into_iter().map(|r| &s[r]).collect()
    }
    #[test]
    fn keywords_sorted() {
        assert!(KEYWORDS.windows(2).all(|w| w[0] < w[1]));
    }
    #[test]
    fn splits() {
        assert_eq!(parts("select 1; select 'a;b' ; -- x;y\n select 2"), ["select 1", "select 'a;b'", "-- x;y\n select 2"]);
        assert_eq!(parts(";;  ; -- rien"), Vec::<&str>::new());
        assert_eq!(parts("select 'it''s; ok', \"a;b\", [c;d] /* ; */;"), ["select 'it''s; ok', \"a;b\", [c;d] /* ; */"]);
        assert_eq!(parts("select '--;'; select 3-1"), ["select '--;'", "select 3-1"]);
        let t = "CREATE TEMP TRIGGER t AFTER INSERT ON a BEGIN UPDATE a SET x=CASE WHEN 1 THEN 2 END; DELETE FROM b; END; SELECT 1;";
        assert_eq!(parts(t).len(), 2);
    }
    #[test]
    fn reader_matches_split() {
        let s = "create table a(x);\ninsert into a values('é;');\nselect 1";
        let mut r = StatementReader::new(std::io::BufReader::with_capacity(3, s.as_bytes()));
        let mut n = 0;
        while r.next().unwrap().is_some() {
            n += 1;
        }
        assert_eq!(n, 3);
    }
    #[test]
    fn tokens_cover_text() {
        let s = "SELECT a.b, 1.5e-3, x'00', :p FROM [t] WHERE é='l''a' -- fin";
        let t = tokenize(s);
        assert_eq!(t.iter().map(|x| &s[x.1.clone()]).collect::<String>(), s);
        assert!(t.iter().any(|x| x.0 == Tok::Num && &s[x.1.clone()] == "1.5e-3"));
    }
    #[test]
    fn formats() {
        assert_eq!(format_sql("select a,b from t where x=1 and y=2"), "SELECT a, b\nFROM t\nWHERE x=1\n    AND y=2");
    }
}
