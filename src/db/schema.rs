use super::{Res, qid, qstr};
use rusqlite::Connection;
use std::collections::HashMap;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Column {
    pub name: String,
    pub decl: String,
    pub notnull: bool,
    pub default: Option<String>,
    pub pk: i64,
    pub hidden: i64,
}
impl Column {
    pub fn affinity(&self) -> &'static str {
        let t = self.decl.to_ascii_uppercase();
        if t.contains("INT") {
            "INTEGER"
        } else if ["CHAR", "CLOB", "TEXT"].iter().any(|k| t.contains(k)) {
            "TEXT"
        } else if t.contains("BLOB") || t.is_empty() || t == "ANY" {
            "BLOB"
        } else if ["REAL", "FLOA", "DOUB"].iter().any(|k| t.contains(k)) {
            "REAL"
        } else {
            "NUMERIC"
        }
    }
    pub fn generated(&self) -> bool {
        self.hidden >= 2
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Kind {
    #[default]
    Table,
    View,
    Virtual,
    Shadow,
}

#[derive(Debug, Clone, Default)]
pub struct ForeignKey {
    pub id: i64,
    pub from: Vec<String>,
    pub table: String,
    pub to: Vec<String>,
    pub on_update: String,
    pub on_delete: String,
}

#[derive(Debug, Clone, Default)]
pub struct Table {
    pub db: String,
    pub name: String,
    pub kind: Kind,
    pub sql: String,
    pub columns: Vec<Column>,
    pub without_rowid: bool,
    pub strict: bool,
    pub rowid: Option<&'static str>,
    pub fks: Vec<ForeignKey>,
    pub instead: [bool; 3],
}
impl Table {
    pub fn key_cols(&self) -> Vec<usize> {
        if self.kind == Kind::View { (0..self.columns.len()).collect() } else { self.pk_cols() }
    }
    pub fn keyed(&self) -> bool {
        self.without_rowid || self.kind == Kind::View && self.instead.contains(&true)
    }
    pub fn can_insert(&self) -> bool {
        self.editable() || self.instead[0]
    }
    pub fn can_update(&self) -> bool {
        self.editable() || self.instead[1]
    }
    pub fn can_delete(&self) -> bool {
        self.editable() || self.instead[2]
    }
    pub fn full_name(&self) -> String {
        format!("{}.{}", qid(&self.db), qid(&self.name))
    }
    pub fn col(&self, n: &str) -> Option<usize> {
        self.columns.iter().position(|c| c.name.eq_ignore_ascii_case(n))
    }
    pub fn pk_cols(&self) -> Vec<usize> {
        let mut v: Vec<usize> = (0..self.columns.len()).filter(|&i| self.columns[i].pk > 0).collect();
        v.sort_by_key(|&i| self.columns[i].pk);
        v
    }
    pub fn rowid_alias(&self) -> Option<usize> {
        let p = self.pk_cols();
        (self.rowid.is_some() && p.len() == 1 && self.columns[p[0]].decl.eq_ignore_ascii_case("INTEGER")).then(|| p[0])
    }
    pub fn editable(&self) -> bool {
        self.kind != Kind::View && (self.rowid.is_some() || self.without_rowid)
    }
}

#[derive(Debug, Clone, Default)]
pub struct Index {
    pub db: String,
    pub name: String,
    pub table: String,
    pub unique: bool,
    pub partial: bool,
    pub origin: String,
    pub sql: String,
    pub columns: Vec<String>,
}
#[derive(Debug, Clone, Default)]
pub struct Trigger {
    pub db: String,
    pub name: String,
    pub table: String,
    pub sql: String,
}
#[derive(Debug, Clone, Default)]
pub struct Schema {
    pub databases: Vec<(String, String)>,
    pub tables: Vec<Table>,
    pub indexes: Vec<Index>,
    pub triggers: Vec<Trigger>,
    pub estimates: HashMap<(String, String), u64>,
}
impl Schema {
    pub fn table(&self, db: &str, name: &str) -> Option<&Table> {
        self.tables.iter().find(|t| t.db == db && t.name.eq_ignore_ascii_case(name))
    }
    pub fn indexes_of<'a>(&'a self, db: &'a str, table: &'a str) -> impl Iterator<Item = &'a Index> {
        self.indexes.iter().filter(move |i| i.db == db && i.table.eq_ignore_ascii_case(table))
    }
    pub fn is_indexed(&self, t: &Table, col: &str) -> bool {
        t.rowid_alias().is_some_and(|i| t.columns[i].name.eq_ignore_ascii_case(col))
            || self.indexes_of(&t.db, &t.name).any(|i| !i.partial && i.columns.first().is_some_and(|c| c.eq_ignore_ascii_case(col)))
    }

    pub fn load(c: &Connection) -> Res<Schema> {
        let mut s = Schema::default();
        s.databases = c
            .prepare("PRAGMA database_list")?
            .query_map([], |r| Ok((r.get::<_, String>(1)?, r.get::<_, Option<String>>(2)?.unwrap_or_default())))?
            .collect::<Result<_, _>>()?;
        if !s.databases.iter().any(|d| d.0 == "temp") {
            s.databases.push(("temp".into(), String::new()));
        }
        for (db, _) in s.databases.clone() {
            s.load_db(c, &db)?;
        }
        s.databases.retain(|d| d.0 != "temp" || s.tables.iter().any(|t| t.db == "temp"));
        Ok(s)
    }

    fn load_db(&mut self, c: &Connection, db: &str) -> Res<()> {
        let first = self.tables.len();
        let mut at: HashMap<String, usize> = HashMap::new();
        {
            let mut q = c.prepare(&format!(
                "SELECT l.name, l.type, l.wr, l.strict, m.sql FROM pragma_table_list l JOIN {}.sqlite_schema m ON m.name=l.name AND m.type IN('table','view') WHERE l.schema={} ORDER BY l.name COLLATE NOCASE",
                qid(db),
                qstr(db)
            ))?;
            let mut rows = q.query([])?;
            while let Some(r) = rows.next()? {
                let kind = match r.get_ref(1)?.as_str().unwrap_or("") {
                    "view" => Kind::View,
                    "virtual" => Kind::Virtual,
                    "shadow" => Kind::Shadow,
                    _ => Kind::Table,
                };
                let t = Table {
                    db: db.into(),
                    name: r.get(0)?,
                    kind,
                    sql: r.get::<_, Option<String>>(4)?.unwrap_or_default(),
                    without_rowid: r.get(2)?,
                    strict: r.get(3)?,
                    ..Default::default()
                };
                at.insert(t.name.clone(), self.tables.len());
                self.tables.push(t);
            }
        }
        for t in &mut self.tables[first..] {
            let cols = c.prepare_cached("SELECT name,type,\"notnull\",dflt_value,pk,hidden FROM pragma_table_xinfo(?1,?2)").and_then(|mut q| {
                q.query_map([&t.name, db], |r| {
                    Ok(Column { name: r.get(0)?, decl: r.get::<_, Option<String>>(1)?.unwrap_or_default(), notnull: r.get(2)?, default: r.get(3)?, pk: r.get(4)?, hidden: r.get(5)? })
                })?
                .collect::<Result<Vec<_>, _>>()
            });
            t.columns = cols.unwrap_or_default().into_iter().filter(|c| c.hidden != 1).collect();
            let fts = t.kind == Kind::Virtual && t.sql.to_ascii_lowercase().contains("fts");
            if !t.without_rowid && (matches!(t.kind, Kind::Table | Kind::Shadow) || fts) {
                t.rowid = ["rowid", "_rowid_", "oid"].into_iter().find(|n| t.col(n).is_none());
            }
        }
        {
            let mut q = c.prepare(&format!(
                "SELECT m.name, f.id, f.\"table\", f.\"from\", f.\"to\", f.on_update, f.on_delete FROM {}.sqlite_schema m, pragma_foreign_key_list(m.name,{}) f WHERE m.type='table' ORDER BY m.name, f.id, f.seq",
                qid(db),
                qstr(db)
            ))?;
            let mut rows = q.query([])?;
            while let Some(r) = rows.next()? {
                let Some(&i) = at.get(&r.get::<_, String>(0)?) else { continue };
                let id: i64 = r.get(1)?;
                let fks = &mut self.tables[i].fks;
                if fks.last().is_none_or(|f| f.id != id) {
                    fks.push(ForeignKey { id, table: r.get(2)?, on_update: r.get(5)?, on_delete: r.get(6)?, ..Default::default() });
                }
                let f = fks.last_mut().unwrap();
                f.from.push(r.get(3)?);
                f.to.extend(r.get::<_, Option<String>>(4)?);
            }
        }
        for i in first..self.tables.len() {
            for k in 0..self.tables[i].fks.len() {
                if self.tables[i].fks[k].to.is_empty() {
                    let target = self.tables[i].fks[k].table.clone();
                    let to = self.table(db, &target).map(|t| t.pk_cols().iter().map(|&c| t.columns[c].name.clone()).collect()).unwrap_or_default();
                    self.tables[i].fks[k].to = to;
                }
            }
        }
        {
            let mut code: HashMap<String, String> = c
                .prepare(&format!("SELECT name, sql FROM {}.sqlite_schema WHERE type='index' AND sql IS NOT NULL", qid(db)))?
                .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
                .collect::<Result<_, _>>()?;
            let mut q = c.prepare(&format!(
                "SELECT m.name, l.name, l.\"unique\", l.origin, l.partial, \
                 (SELECT group_concat(coalesce(name,'(expression)'), char(31)) FROM (SELECT name FROM pragma_index_info(l.name,{1}) ORDER BY seqno)) \
                 FROM {0}.sqlite_schema m, pragma_index_list(m.name,{1}) l WHERE m.type='table' ORDER BY l.name COLLATE NOCASE",
                qid(db),
                qstr(db)
            ))?;
            let v = q.query_map([], |r| {
                Ok(Index {
                    db: db.into(),
                    table: r.get(0)?,
                    name: r.get(1)?,
                    unique: r.get(2)?,
                    origin: r.get(3)?,
                    partial: r.get(4)?,
                    sql: String::new(),
                    columns: r.get::<_, Option<String>>(5)?.unwrap_or_default().split('\u{1f}').map(Into::into).collect(),
                })
            })?;
            for i in v {
                let mut i = i?;
                i.sql = code.remove(&i.name).unwrap_or_default();
                self.indexes.push(i);
            }
        }
        {
            let mut q = c.prepare(&format!("SELECT name, tbl_name, sql FROM {}.sqlite_schema WHERE type='trigger' ORDER BY name COLLATE NOCASE", qid(db)))?;
            for t in q.query_map([], |r| Ok(Trigger { db: db.into(), name: r.get(0)?, table: r.get(1)?, sql: r.get::<_, Option<String>>(2)?.unwrap_or_default() }))? {
                self.triggers.push(t?);
            }
        }
        for g in self.triggers.iter().filter(|g| g.db == db) {
            let words: Vec<String> = super::sql::tokenize(&g.sql).into_iter().filter(|t| !matches!(t.0, super::sql::Tok::Space | super::sql::Tok::Comment)).take(16).map(|t| g.sql[t.1].to_uppercase()).collect();
            let Some(i) = words.windows(2).position(|w| w == ["INSTEAD", "OF"]) else { continue };
            let Some(k) = words.get(i + 2).and_then(|w| ["INSERT", "UPDATE", "DELETE"].iter().position(|x| x == w)) else { continue };
            if let Some(t) = self.tables[first..].iter_mut().find(|t| t.kind == Kind::View && t.name.eq_ignore_ascii_case(&g.table)) {
                t.instead[k] = true;
            }
        }
        if let Ok(mut q) = c.prepare(&format!("SELECT tbl, max(CAST(stat AS INTEGER)) FROM {}.sqlite_stat1 GROUP BY tbl", qid(db))) {
            for e in q.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))?.flatten() {
                self.estimates.insert((db.into(), e.0), e.1.max(0) as u64);
            }
        }
        Ok(())
    }
}
