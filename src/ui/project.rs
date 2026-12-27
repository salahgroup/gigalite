use crate::lang::{tr, trf};
use super::browse::{Browse, Fmt, Prefs, Rule};
use super::{Db, Tab};
use crate::db::engine::Attached;
use crate::db::schema::Schema;
use crate::db::view::Query;
use crate::db::{Error, Res};
use egui::Color32;
use resvg::usvg::roxmltree::{Document, Node};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};

#[derive(Serialize, Deserialize, Default, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct SavedTab {
    pub nom: String,
    pub sql: String,
}
#[derive(Serialize, Deserialize, Default, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct SavedBase {
    pub chemin: String,
    pub nom: String,
}
#[derive(Serialize, Deserialize, Default, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct SavedRule {
    pub colonne: usize,
    pub condition: String,
    pub couleur: [u8; 3],
}
#[derive(Serialize, Deserialize, Default, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct SavedTable {
    pub base: String,
    pub table: String,
    pub colonnes: Vec<String>,
    pub requete: Query,
    pub largeurs: BTreeMap<usize, f32>,
    pub ordre: Vec<usize>,
    pub cachees: Vec<usize>,
    pub figees: usize,
    pub formats: BTreeMap<usize, Fmt>,
    pub expressions: BTreeMap<usize, String>,
    pub regles: Vec<SavedRule>,
}
#[derive(Serialize, Deserialize, Default, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct SavedPlot {
    pub x: Option<usize>,
    pub y: Vec<usize>,
    pub style: usize,
}
#[derive(Serialize, Deserialize, Default, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct Project {
    pub base: String,
    pub attachees: Vec<SavedBase>,
    pub table: Option<(String, String)>,
    pub requetes: Vec<SavedTab>,
    pub requete_courante: usize,
    pub onglet: usize,
    pub tables: Vec<SavedTable>,
    pub graphique: SavedPlot,
}

pub const TABS: [Tab; 6] = [Tab::Structure, Tab::Browse, Tab::Sql, Tab::Pragmas, Tab::Tools, Tab::Diagram];

impl SavedTable {
    fn from(k: &(String, String), p: &Prefs, s: &Schema) -> Option<SavedTable> {
        let t = s.table(&k.0, &k.1)?;
        let n = t.columns.len();
        Some(SavedTable {
            base: k.0.clone(),
            table: k.1.clone(),
            colonnes: t.columns.iter().map(|c| c.name.clone()).collect(),
            requete: p.query.clone(),
            largeurs: if p.widths.len() == n { p.widths.iter().copied().enumerate().collect() } else { BTreeMap::new() },
            ordre: p.order.clone(),
            cachees: vec![],
            figees: p.frozen,
            formats: p.formats.iter().filter(|f| *f.1 != Fmt::Raw).map(|(a, b)| (*a, *b)).collect(),
            expressions: p.exprs.clone(),
            regles: p.rules.iter().map(|r| SavedRule { colonne: r.col, condition: r.cond.clone(), couleur: [r.color.r(), r.color.g(), r.color.b()] }).collect(),
        })
    }
    fn prefs(&self, s: &Schema) -> Option<Prefs> {
        let t = s.table(&self.base, &self.table)?;
        let n = t.columns.len();
        if !self.colonnes.is_empty() && !self.colonnes.iter().eq(t.columns.iter().map(|c| &c.name)) {
            return None;
        }
        let ok = |c: usize| c < n;
        let mut q = self.requete.clone();
        q.filters.resize(n, String::new());
        q.sort.retain(|x| ok(x.0));
        let mut seen = vec![false; n];
        let mut order: Vec<usize> = self.ordre.iter().copied().filter(|&c| ok(c) && !std::mem::replace(&mut seen[c], true)).collect();
        if order.is_empty() {
            order = (0..n).filter(|c| !self.cachees.contains(c)).collect();
        }
        if order.is_empty() {
            order = (0..n).collect();
        }
        Some(Prefs {
            query: q,
            widths: if self.largeurs.is_empty() { vec![] } else { (0..n).map(|c| self.largeurs.get(&c).copied().unwrap_or(120.0).clamp(30.0, 2000.0)).collect() },
            frozen: self.figees.min(order.len()),
            order,
            formats: self.formats.iter().filter(|f| ok(*f.0)).map(|(a, b)| (*a, *b)).collect::<HashMap<_, _>>(),
            exprs: self.expressions.iter().filter(|f| ok(*f.0)).map(|(a, b)| (*a, b.clone())).collect(),
            rules: self.regles.iter().filter(|r| ok(r.colonne)).map(|r| Rule { col: r.colonne, cond: r.condition.clone(), color: Color32::from_rgb(r.couleur[0], r.couleur[1], r.couleur[2]) }).collect(),
        })
    }
}

pub const COLUMNS: usize = 32_767;
pub fn remote(p: &str, project: &str) -> bool {
    let host = |p: &str| -> Option<String> {
        let p = p.replace('/', "\\");
        if p.starts_with("\\??\\") {
            return Some(String::new());
        }
        let mut v = p.strip_prefix("\\\\")?.split('\\');
        match v.next().unwrap_or_default() {
            "?" => match v.next() {
                Some(u) if u.eq_ignore_ascii_case("UNC") => Some(v.next().unwrap_or_default().to_lowercase()),
                Some(d) if d.len() == 2 && d.ends_with(':') => None,
                _ => Some(String::new()),
            },
            "." => Some(String::new()),
            h => Some(h.to_lowercase()),
        }
    };
    host(p).is_some_and(|h| h.is_empty() || host(project) != Some(h))
}

impl Project {
    pub fn capture(db: &mut Db, tab: Tab) -> Project {
        db.browse.remember();
        let mut tables: Vec<SavedTable> = db.browse.prefs.iter().filter_map(|(k, p)| SavedTable::from(k, p, &db.schema)).collect();
        tables.sort_by(|a, b| (&a.base, &a.table).cmp(&(&b.base, &b.table)));
        Project {
            base: db.path.as_ref().map(|p| p.to_string_lossy().to_string()).unwrap_or_default(),
            attachees: db.engine.spec().attached.iter().map(|a| SavedBase { chemin: a.path.clone(), nom: a.name.clone() }).collect(),
            table: db.browse.table.clone(),
            requetes: db.sql.tabs.iter().map(|t| SavedTab { nom: t.name.clone(), sql: t.text.clone() }).collect(),
            requete_courante: db.sql.cur,
            onglet: TABS.iter().position(|t| *t == tab).unwrap_or(0),
            tables,
            graphique: db.plot.save(),
        }
    }
    pub fn attached(&self) -> Vec<Attached> {
        self.attachees.iter().map(|a| Attached { path: a.chemin.clone(), name: a.nom.clone(), key: None }).collect()
    }
    pub fn prepare(&self, b: &mut Browse, s: &Schema) {
        for t in &self.tables {
            if let Some(p) = t.prefs(s) {
                b.prefs.insert((t.base.clone(), t.table.clone()), p);
            }
        }
    }
    pub fn parse(text: &str) -> Res<Project> {
        let text = text.trim_start_matches('\u{feff}');
        if text.trim_start().starts_with('{') { Ok(serde_json::from_str(text)?) } else { sqbpro(text) }
    }
}

fn sqbpro(text: &str) -> Res<Project> {
    super::cell::shallow(text).map_err(|e| Error(trf!("Projet illisible : {e}", "Unreadable project: {e}")))?;
    let d = Document::parse(text).map_err(|e| Error(trf!("Projet illisible : {e}", "Unreadable project: {e}")))?;
    let mut p = Project::default();
    let at = |n: &Node, k: &str| n.attribute(k).unwrap_or_default().to_string();
    let num = |n: &Node, k: &str| n.attribute(k).and_then(|v| v.parse::<usize>().ok()).filter(|v| *v <= COLUMNS);
    for n in d.descendants().filter(Node::is_element) {
        let up = n.parent().map(|x| x.tag_name().name()).unwrap_or_default();
        match (up, n.tag_name().name()) {
            ("attached", "db") => p.attachees.push(SavedBase { chemin: at(&n, "path"), nom: at(&n, "schema") }),
            (_, "db") if p.base.is_empty() => p.base = at(&n, "path"),
            (_, "sql") if n.has_attribute("name") => p.requetes.push(SavedTab { nom: at(&n, "name"), sql: n.text().unwrap_or_default().into() }),
            ("tab_sql", "current_tab") => p.requete_courante = num(&n, "id").unwrap_or(0),
            ("window", "current_tab") | ("main_tabs", "current") => p.onglet = num(&n, "id").unwrap_or(0),
            (_, "main_tabs") => {
                p.onglet = match n.attribute("current") {
                    Some("1") => 1,
                    Some("2") => 3,
                    Some("3") => 2,
                    _ => 0,
                }
            }
            (_, "current_table") => {
                let v = at(&n, "name");
                p.table = Some(v.split_once(',').map_or(("main".into(), v.clone()), |(a, b)| (a.into(), b.into())));
            }
            ("tab_browse", "table") if p.table.is_none() => {
                let v = at(&n, "table");
                p.table = v.split_once(':').and_then(|(len, name)| {
                    let k: usize = len.split(',').next()?.parse().ok()?;
                    Some((name.get(..k)?.into(), name.get(k..)?.into()))
                });
            }
            ("browse_table_settings", "table") => {
                let mut t = SavedTable { base: Some(at(&n, "schema")).filter(|s| !s.is_empty()).unwrap_or("main".into()), table: at(&n, "name"), figees: num(&n, "freeze_columns").unwrap_or(0).saturating_sub(1), ..Default::default() };
                let cols = |k: &str| -> Vec<(usize, Node)> { n.children().filter(|c| c.has_tag_name(k)).flat_map(|c| c.children().filter(|x| x.has_tag_name("column")).collect::<Vec<_>>()).filter_map(|c| Some((num(&c, "index")?.checked_sub(1)?, c))).collect() };
                t.requete.sort = cols("sort").iter().map(|(i, c)| (*i, c.attribute("mode") == Some("1"))).collect();
                t.largeurs = cols("column_widths").iter().filter_map(|(i, c)| Some((*i, c.attribute("value")?.parse::<f32>().ok().filter(|v| v.is_finite())?))).collect();
                t.cachees = cols("hidden_columns").iter().filter(|(_, c)| c.attribute("value") == Some("1")).map(|x| x.0).collect();
                t.expressions = cols("display_formats").iter().filter(|(_, c)| !at(c, "value").trim().is_empty()).map(|(i, c)| (*i, at(c, "value"))).collect();
                for (i, c) in cols("filter_values") {
                    if t.requete.filters.len() <= i {
                        t.requete.filters.resize(i + 1, String::new());
                    }
                    t.requete.filters[i] = at(&c, "value");
                }
                t.requete.global = n.children().filter(|c| c.has_tag_name("global_filter")).flat_map(|c| c.children()).filter(|c| c.has_tag_name("filter")).map(|c| at(&c, "value")).collect::<Vec<_>>().join(" ");
                for (i, c) in cols("conditional_formats") {
                    for f in c.children().filter(|x| x.has_tag_name("format")) {
                        let h = at(&f, "background");
                        let v = u32::from_str_radix(h.trim_start_matches('#').get(..6).unwrap_or(""), 16).unwrap_or(0xFFFFFF);
                        if v != 0xFFFFFF {
                            t.regles.push(SavedRule { colonne: i, condition: at(&f, "condition"), couleur: [(v >> 16) as u8, (v >> 8) as u8, v as u8] });
                        }
                    }
                }
                p.tables.push(t);
            }
            _ => {}
        }
    }
    if p.base.is_empty() {
        return Err(tr("Ce fichier n'est pas un projet reconnu").into());
    }
    Ok(p)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn projet_db_browser() {
        let x = r##"<?xml version="1.0" encoding="UTF-8"?><sqlb_project><db path="a &amp; b.db" readonly="0"/><attached><db schema="autre" path="c.db"/></attached><window><main_tabs open="structure browser" current="1"/></window>
<tab_browse><current_table name="main,t"/><browse_table_settings><table schema="main" name="t" freeze_columns="2"><sort><column index="2" mode="1"/></sort><column_widths><column index="1" value="60"/><column index="3" value="200"/></column_widths><filter_values><column index="3" value="&gt;5"/></filter_values><conditional_formats><column index="1"><format condition="=3" background="#ff0000" foreground="#000000"/></column></conditional_formats><display_formats><column index="2" value="upper(&quot;b&quot;)"/></display_formats><hidden_columns><column index="3" value="1"/></hidden_columns><global_filter/></table></browse_table_settings></tab_browse>
<tab_sql><sql name="Un">SELECT 1 &lt; 2;
-- é</sql><sql name="Deux"></sql><current_tab id="1"/></tab_sql></sqlb_project>"##;
        let p = Project::parse(x).unwrap();
        assert_eq!((p.base.as_str(), p.onglet, p.requete_courante), ("a & b.db", 1, 1));
        assert_eq!(p.requetes[0].sql, "SELECT 1 < 2;\n-- é");
        assert_eq!(p.attachees[0].nom, "autre");
        let c = rusqlite::Connection::open_in_memory().unwrap();
        c.execute_batch("CREATE TABLE t(a,b,c)").unwrap();
        let q = p.tables[0].prefs(&Schema::load(&c).unwrap()).unwrap();
        assert_eq!((q.query.filters.clone(), q.query.sort.clone()), (vec!["".into(), "".into(), ">5".into()], vec![(1, true)]));
        assert_eq!((q.widths, q.order, q.frozen), (vec![60.0, 120.0, 200.0], vec![0, 1], 1));
        assert_eq!((q.exprs[&1].as_str(), q.rules[0].color), ("upper(\"b\")", Color32::RED));
        let modern = r#"<sqlb_project><db path="a.db"/><tab_browse><table title="t" dock_id="1" table="4,1:maint"/></tab_browse></sqlb_project>"#;
        assert_eq!(Project::parse(modern).unwrap().table, Some(("main".into(), "t".into())));
        assert!(Project::parse("<html/>").is_err());
        let j = serde_json::to_string(&p).unwrap();
        assert_eq!(Project::parse(&j).unwrap(), p);
        assert_eq!(Project::parse(r#"{"base":"x.db","table":["main","t"],"requetes":[{"nom":"a","sql":"b"}],"attachees":[]}"#).unwrap().table, Some(("main".into(), "t".into())));
    }
}
