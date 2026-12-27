use crate::lang::{tr, trf};
use super::engine::Ctx;
use super::schema::{Schema, Table};
use super::sql::{Tok, tokenize};
use super::{Res, qid};
use rusqlite::Connection;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct ColDef {
    pub name: String,
    pub ty: String,
    pub notnull: bool,
    pub pk: bool,
    pub autoinc: bool,
    pub unique: bool,
    pub default: String,
    pub check: String,
    pub collate: String,
    pub references: String,
    pub extra: String,
    pub orig: Option<String>,
}
#[derive(Debug, Clone, Default, PartialEq)]
pub struct TableDef {
    pub name: String,
    pub columns: Vec<ColDef>,
    pub constraints: Vec<String>,
    pub without_rowid: bool,
    pub strict: bool,
}

pub fn ident(s: &str) -> String {
    let plain = !s.is_empty() && !s.starts_with(|c: char| c.is_ascii_digit()) && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') && !super::sql::is_keyword(s);
    if plain { s.into() } else { qid(s) }
}
pub fn unquote(s: &str) -> String {
    match s.as_bytes() {
        [q @ (b'"' | b'`' | b'\''), .., e] if q == e => s[1..s.len() - 1].replace(&format!("{0}{0}", *q as char), &(*q as char).to_string()),
        [b'[', .., b']'] => s[1..s.len() - 1].into(),
        _ => s.into(),
    }
}

struct Cur<'a> {
    s: &'a str,
    t: Vec<(Tok, std::ops::Range<usize>)>,
    i: usize,
}
impl<'a> Cur<'a> {
    fn new(s: &'a str) -> Self {
        Cur { s, t: tokenize(s).into_iter().filter(|t| !matches!(t.0, Tok::Space | Tok::Comment)).collect(), i: 0 }
    }
    fn peek(&self) -> &'a str {
        self.t.get(self.i).map_or("", |t| &self.s[t.1.clone()])
    }
    fn is(&self, w: &str) -> bool {
        self.peek().eq_ignore_ascii_case(w)
    }
    fn eat(&mut self, w: &str) -> bool {
        let y = self.is(w);
        self.i += usize::from(y);
        y
    }
    fn next(&mut self) -> &'a str {
        let p = self.peek();
        self.i += 1;
        p
    }
    fn end(&self) -> bool {
        self.i >= self.t.len()
    }
    fn pos(&self) -> usize {
        self.t.get(self.i).map_or(self.s.len(), |t| t.1.start)
    }
    fn since(&self, from: usize) -> &'a str {
        let e = self.i.checked_sub(1).and_then(|i| self.t.get(i)).map_or(from, |t| t.1.end);
        &self.s[from..e.max(from)]
    }
    fn group(&mut self) -> &'a str {
        let st = self.pos();
        let mut d = 0;
        while !self.end() {
            match self.next() {
                "(" => d += 1,
                ")" => {
                    d -= 1;
                    if d == 0 {
                        break;
                    }
                }
                _ => {}
            }
        }
        self.since(st)
    }
}

const COL_KW: &[&str] = &["CONSTRAINT", "PRIMARY", "NOT", "NULL", "UNIQUE", "CHECK", "DEFAULT", "COLLATE", "REFERENCES", "GENERATED", "AS"];

fn parse_column(s: &str) -> ColDef {
    let mut c = Cur::new(s);
    let mut d = ColDef { name: unquote(c.next()), ..Default::default() };
    d.orig = Some(d.name.clone());
    let st = c.pos();
    while !c.end() && !COL_KW.iter().any(|k| c.is(k)) {
        if c.is("(") {
            c.group();
        } else {
            c.next();
        }
    }
    if c.pos() > st {
        d.ty = unquote(c.since(st).trim());
    }
    let mut extra: Vec<String> = vec![];
    while !c.end() {
        let st = c.pos();
        let named = c.eat("CONSTRAINT");
        if named {
            c.next();
        }
        let before = d.clone();
        let mut keep = false;
        if c.eat("PRIMARY") {
            c.eat("KEY");
            d.pk = true;
            keep |= c.eat("DESC");
            c.eat("ASC");
            keep |= conflict(&mut c);
            d.autoinc = c.eat("AUTOINCREMENT");
        } else if c.eat("NOT") {
            c.eat("NULL");
            d.notnull = true;
            keep = conflict(&mut c);
        } else if c.eat("NULL") {
        } else if c.eat("UNIQUE") {
            d.unique = true;
            keep = conflict(&mut c);
        } else if c.eat("CHECK") {
            let g = c.group();
            keep = !d.check.is_empty();
            if !keep {
                d.check = g[1..g.len().max(2) - 1].trim().into();
            }
        } else if c.eat("DEFAULT") {
            let p = c.pos();
            if c.is("(") {
                c.group();
            } else {
                if c.is("+") || c.is("-") {
                    c.next();
                }
                c.next();
            }
            d.default = c.since(p).into();
        } else if c.eat("COLLATE") {
            d.collate = unquote(c.next());
        } else if c.eat("REFERENCES") {
            let p = c.pos();
            c.next();
            if c.is("(") {
                c.group();
            }
            loop {
                if c.eat("ON") {
                    c.next();
                    if c.eat("SET") || c.eat("NO") {}
                    c.next();
                } else if c.eat("MATCH") {
                    c.next();
                } else if c.is("DEFERRABLE") || c.is("NOT") && c.t.get(c.i + 1).is_some_and(|t| s[t.1.clone()].eq_ignore_ascii_case("DEFERRABLE")) {
                    c.eat("NOT");
                    c.next();
                    if c.eat("INITIALLY") {
                        c.next();
                    }
                } else {
                    break;
                }
            }
            d.references = c.since(p).into();
        } else {
            c.eat("GENERATED");
            c.eat("ALWAYS");
            c.next();
            if c.is("(") {
                c.group();
            }
            if !c.eat("STORED") {
                c.eat("VIRTUAL");
            }
            keep = true;
        }
        if keep || named {
            d = before;
            extra.push(c.since(st).into());
        }
    }
    d.extra = extra.join(" ");
    d
}
fn conflict(c: &mut Cur<'_>) -> bool {
    let y = c.is("ON") && c.t.get(c.i + 1).is_some_and(|t| c.s[t.1.clone()].eq_ignore_ascii_case("CONFLICT"));
    if y {
        c.i += 3;
    }
    y
}

impl TableDef {
    pub fn parse(sql: &str) -> Res<TableDef> {
        let mut c = Cur::new(sql);
        while !c.end() && !c.eat("TABLE") {
            c.next();
        }
        let mut name = unquote(c.next());
        if c.eat(".") {
            name = unquote(c.next());
        }
        if !c.is("(") {
            return Err(tr("Définition de table non reconnue (CREATE TABLE … AS ?)").into());
        }
        let body = c.group();
        let mut d = TableDef { name, ..Default::default() };
        while !c.end() {
            if c.eat("WITHOUT") {
                c.next();
                d.without_rowid = true;
            } else if c.eat("STRICT") {
                d.strict = true;
            } else {
                c.next();
            }
        }
        let inner = &body[1..body.len() - 1];
        let (mut depth, mut st, mut parts) = (0, 0, vec![]);
        for (t, r) in tokenize(inner) {
            if t == Tok::Op {
                match &inner[r.clone()] {
                    "(" => depth += 1,
                    ")" => depth -= 1,
                    "," if depth == 0 => {
                        parts.push(&inner[st..r.start]);
                        st = r.end;
                    }
                    _ => {}
                }
            }
        }
        parts.push(&inner[st..]);
        for p in parts {
            let c = Cur::new(p);
            if c.end() {
                continue;
            }
            let table_level = ["CONSTRAINT", "PRIMARY", "UNIQUE", "CHECK", "FOREIGN"].iter().any(|k| c.is(k)) && c.t[0].0 == Tok::Keyword;
            if table_level { d.constraints.push(p.trim().into()) } else { d.columns.push(parse_column(p)) }
        }
        let mut i = 0;
        while i < d.constraints.len() {
            let k = d.constraints[i].clone();
            let mut c = Cur::new(&k);
            if c.eat("PRIMARY") && c.eat("KEY") {
                let g = c.group();
                let cols: Vec<String> = g[1..g.len().max(2) - 1].split(',').map(|x| unquote(x.trim()).to_lowercase()).collect();
                let order: Vec<Option<usize>> = cols.iter().map(|n| d.columns.iter().position(|c| c.name.to_lowercase() == *n)).collect();
                if c.end() && order.iter().all(Option::is_some) && order.windows(2).all(|w| w[0] < w[1]) {
                    order.into_iter().flatten().for_each(|i| d.columns[i].pk = true);
                    d.constraints.remove(i);
                    continue;
                }
            }
            i += 1;
        }
        Ok(d)
    }

    pub fn to_sql(&self, db: Option<&str>, name: &str) -> String {
        let npk = self.columns.iter().filter(|c| c.pk).count();
        let mut l: Vec<String> = self.columns.iter().map(|c| column_sql(c, npk == 1)).collect();
        if npk > 1 {
            l.push(format!("PRIMARY KEY({})", self.columns.iter().filter(|c| c.pk).map(|c| ident(&c.name)).collect::<Vec<_>>().join(", ")));
        }
        l.extend(self.constraints.iter().filter(|c| !c.trim().is_empty()).cloned());
        let mut opt = vec![];
        if self.without_rowid {
            opt.push("WITHOUT ROWID");
        }
        if self.strict {
            opt.push("STRICT");
        }
        let db = db.map(|d| format!("{}.", ident(d))).unwrap_or_default();
        format!("CREATE TABLE {db}{} (\n    {}\n){}{}", ident(name), l.join(",\n    "), if opt.is_empty() { "" } else { " " }, opt.join(", "))
    }

    pub fn validate(&self) -> Res<()> {
        if self.name.trim().is_empty() {
            return Err(tr("Donnez un nom à la table").into());
        }
        if self.columns.is_empty() {
            return Err(tr("Ajoutez au moins une colonne").into());
        }
        for (i, c) in self.columns.iter().enumerate() {
            if c.name.trim().is_empty() {
                return Err(trf!("La colonne {} n'a pas de nom", "Column {} has no name", i + 1).into());
            }
            if self.columns[..i].iter().any(|o| o.name.eq_ignore_ascii_case(&c.name)) {
                return Err(trf!("Deux colonnes s'appellent « {} »", "Two columns are named “{}”", c.name).into());
            }
            if c.autoinc && !(c.pk && c.ty.eq_ignore_ascii_case("INTEGER")) {
                return Err(trf!("AUTOINCREMENT exige INTEGER et clé primaire (« {} »)", "AUTOINCREMENT requires an INTEGER primary key (“{}”)", c.name).into());
            }
        }
        Ok(())
    }
}

fn column_sql(c: &ColDef, inline_pk: bool) -> String {
    let mut s = ident(&c.name);
    let mut add = |x: String| {
        s.push(' ');
        s.push_str(&x);
    };
    if !c.ty.trim().is_empty() {
        add(c.ty.trim().into());
    }
    if c.pk && inline_pk {
        add(format!("PRIMARY KEY{}", if c.autoinc { " AUTOINCREMENT" } else { "" }));
    }
    if c.notnull {
        add("NOT NULL".into());
    }
    if c.unique {
        add("UNIQUE".into());
    }
    if !c.default.trim().is_empty() {
        add(format!("DEFAULT {}", c.default.trim()));
    }
    if !c.check.trim().is_empty() {
        add(format!("CHECK({})", c.check.trim()));
    }
    if !c.collate.trim().is_empty() {
        add(format!("COLLATE {}", ident(c.collate.trim())));
    }
    if !c.references.trim().is_empty() {
        add(format!("REFERENCES {}", c.references.trim()));
    }
    if !c.extra.trim().is_empty() {
        add(c.extra.trim().into());
    }
    s
}

#[derive(Debug, Clone, PartialEq)]
pub enum Plan {
    Nothing,
    Alter(Vec<String>),
    Rebuild,
}

pub fn plan(t: &Table, old: &TableDef, new: &TableDef) -> Plan {
    if old == new {
        return Plan::Nothing;
    }
    let same = |a: &ColDef, b: &ColDef| ColDef { name: String::new(), ..a.clone() } == ColDef { name: String::new(), ..b.clone() };
    let kept = new.columns.iter().take_while(|c| c.orig.is_some()).count();
    let simple = kept == old.columns.len()
        && new.columns[kept..].iter().all(|c| {
            c.orig.is_none() && !c.pk && !c.unique && c.extra.is_empty() && !c.default.trim_start().starts_with('(') && !c.default.to_ascii_uppercase().starts_with("CURRENT") && (!c.notnull || !c.default.trim().is_empty() && !c.default.trim().eq_ignore_ascii_case("NULL"))
        })
        && old.columns.iter().zip(&new.columns).all(|(a, b)| same(a, b))
        && old.constraints == new.constraints
        && (old.without_rowid, old.strict) == (new.without_rowid, new.strict);
    if !simple {
        return Plan::Rebuild;
    }
    let mut v = vec![];
    let mut full = t.full_name();
    if old.name != new.name {
        v.push(format!("ALTER TABLE {full} RENAME TO {}", qid(&new.name)));
        full = format!("{}.{}", qid(&t.db), qid(&new.name));
    }
    for (a, b) in old.columns.iter().zip(&new.columns) {
        if a.name != b.name {
            v.push(format!("ALTER TABLE {full} RENAME COLUMN {} TO {}", qid(&a.name), qid(&b.name)));
        }
    }
    for c in &new.columns[kept..] {
        v.push(format!("ALTER TABLE {full} ADD COLUMN {}", column_sql(c, false)));
    }
    Plan::Alter(v)
}

pub fn rebuild(c: &mut Connection, ctx: &Ctx, schema: &Schema, t: &Table, new: &TableDef) -> Res<Vec<String>> {
    let fk: bool = c.query_row("PRAGMA foreign_keys", [], |r| r.get(0))?;
    if fk {
        if !c.is_autocommit() {
            return Err(tr("Cette modification reconstruit la table : enregistrez ou annulez d'abord les modifications en attente").into());
        }
        c.execute_batch("PRAGMA foreign_keys=0")?;
    }
    c.execute_batch("PRAGMA legacy_alter_table=1")?;
    let old = t.clone();
    let deps: Vec<(String, String)> = schema
        .indexes_of(&t.db, &t.name)
        .filter(|i| !i.sql.is_empty())
        .map(|i| (i.name.clone(), i.sql.clone()))
        .chain(schema.triggers.iter().filter(|x| x.db == t.db && x.table.eq_ignore_ascii_case(&t.name)).map(|x| (x.name.clone(), x.sql.clone())))
        .collect();
    let r = super::engine::atomic(c, ctx, |c, ctx| {
        let tmp = format!("gl_tmp_{}", new.name);
        let tq = format!("{}.{}", qid(&old.db), qid(&tmp));
        c.execute_batch(&new.to_sql(Some(&old.db), &tmp))?;
        let pairs: Vec<(String, String)> = new
            .columns
            .iter()
            .filter_map(|c| c.orig.as_ref().filter(|o| !old.col(o).is_some_and(|i| old.columns[i].generated())).map(|o| (qid(&c.name), qid(o))))
            .collect();
        ctx.msg(tr("Copie des lignes"));
        if !pairs.is_empty() {
            let (a, b): (Vec<_>, Vec<_>) = pairs.into_iter().unzip();
            let alias = new.columns.iter().filter(|c| c.pk).count() == 1 && new.columns.iter().any(|c| c.pk && c.ty.eq_ignore_ascii_case("INTEGER"));
            let rid = old.rowid.filter(|r| !alias && !new.without_rowid && !new.columns.iter().any(|c| c.name.eq_ignore_ascii_case(r)));
            let (ra, rb) = rid.map_or(Default::default(), |r| (format!("{r},"), format!("{r},")));
            c.execute(&format!("INSERT INTO {tq}({ra}{}) SELECT {rb}{} FROM {}", a.join(","), b.join(","), old.full_name()), [])?;
        }
        c.execute_batch(&format!("DROP TABLE {}; ALTER TABLE {tq} RENAME TO {};", old.full_name(), qid(&new.name)))?;
        ctx.msg(tr("Recréation des index et déclencheurs"));
        let mut lost = vec![];
        for (name, sql) in &deps {
            ctx.check()?;
            let sql = if old.db == "main" { sql.clone() } else { qualify(sql, &old.db) };
            if let Err(e) = super::engine::execute(c, &sql) {
                lost.push(format!("{name} : {e}\n{sql}"));
            }
        }
        if !lost.is_empty() && old.name == new.name && new.columns.iter().filter(|c| c.orig.is_some()).count() == old.columns.len() {
            return Err(trf!("Impossible de recréer un index ou un déclencheur, rien n'a été modifié : {}", "An index or trigger could not be recreated; nothing was changed: {}", lost.join(" ; ")).into());
        }
        if fk {
            let bad: i64 = c.query_row("SELECT count(*) FROM (SELECT 1 FROM pragma_foreign_key_check(?1,?2) LIMIT 1)", [&new.name, &old.db], |r| r.get(0)).unwrap_or(0);
            if bad > 0 {
                lost.push(tr("Attention : des clés étrangères ne sont plus respectées (Outils ▸ Vérifier les clés étrangères)").into());
            }
        }
        Ok(lost)
    });
    if r.is_err() {
        let _ = c.execute_batch(&format!("PRAGMA legacy_alter_table=0; PRAGMA foreign_keys={};", u8::from(fk)));
    } else {
        let _ = c.execute_batch("PRAGMA legacy_alter_table=0");
    }
    r
}

pub fn qualify(sql: &str, db: &str) -> String {
    let mut c = Cur::new(sql);
    while !c.end() && !["INDEX", "TRIGGER", "TABLE", "VIEW"].iter().any(|k| c.is(k)) {
        c.next();
    }
    c.next();
    if c.is("IF") {
        c.i += 3;
    }
    let p = c.pos();
    format!("{}{}.{}", &sql[..p], qid(db), &sql[p..])
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn roundtrip() {
        let s = "CREATE TABLE \"ma table\"(id INTEGER PRIMARY KEY AUTOINCREMENT, -- la clé\n n VARCHAR(10, 2) NOT NULL DEFAULT 'a,b' COLLATE NOCASE CHECK(length(n)>0),\n g INT GENERATED ALWAYS AS (id*2) STORED, d DEFAULT -1, t TEXT DEFAULT (datetime('now')),\n r INT REFERENCES o(id) ON DELETE SET NULL ON UPDATE CASCADE DEFERRABLE INITIALLY DEFERRED UNIQUE,\n k INT CONSTRAINT kk CHECK(k>1) NOT NULL ON CONFLICT IGNORE, UNIQUE(n, d), FOREIGN KEY(d) REFERENCES z(a)) STRICT";
        let d = TableDef::parse(s).unwrap();
        assert_eq!(d.name, "ma table");
        assert_eq!(d.columns.len(), 7);
        assert!(d.columns[0].autoinc && d.columns[0].pk && d.strict);
        let n = &d.columns[1];
        assert_eq!((n.ty.as_str(), n.default.as_str(), n.collate.as_str(), n.check.as_str()), ("VARCHAR(10, 2)", "'a,b'", "NOCASE", "length(n)>0"));
        assert_eq!(d.columns[2].extra, "GENERATED ALWAYS AS (id*2) STORED");
        assert_eq!(d.columns[3].default, "-1");
        assert_eq!(d.columns[4].default, "(datetime('now'))");
        assert_eq!(d.columns[5].references, "o(id) ON DELETE SET NULL ON UPDATE CASCADE DEFERRABLE INITIALLY DEFERRED");
        assert!(d.columns[5].unique);
        assert_eq!(d.columns[6].extra, "CONSTRAINT kk CHECK(k>1) NOT NULL ON CONFLICT IGNORE");
        assert_eq!(d.constraints.len(), 2);
        assert_eq!(TableDef::parse(&d.to_sql(None, &d.name)).unwrap(), d);
    }
    #[test]
    fn composite_pk() {
        let d = TableDef::parse("CREATE TABLE t(a,b,c, PRIMARY KEY(a,b)) WITHOUT ROWID").unwrap();
        assert!(d.columns[0].pk && d.columns[1].pk && !d.columns[2].pk && d.constraints.is_empty() && d.without_rowid);
        let e = TableDef::parse("CREATE TABLE t(a,b, PRIMARY KEY(b,a))").unwrap();
        assert_eq!(e.constraints, ["PRIMARY KEY(b,a)"]);
    }
    #[test]
    fn qualifies() {
        assert_eq!(qualify("CREATE UNIQUE INDEX i ON t(a)", "x"), "CREATE UNIQUE INDEX \"x\".i ON t(a)");
    }
}
