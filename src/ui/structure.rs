use crate::lang::{tr, trf};
use super::{App, Db, Sh, dialogs, sqltab, theme};
use crate::db::schema::{Kind, Schema, Table};
use crate::db::{count, qid};
use super::icons::{self, Icon};
use egui::*;
use std::collections::HashSet;

#[derive(Clone, PartialEq, Eq, Hash, Debug)]
enum Node {
    Base(usize),
    Group(usize, u8),
    Table(usize),
    Column(usize, usize),
    Index(usize),
    Trigger(usize),
}
#[derive(Default)]
pub struct StructUi {
    pub dirty: bool,
    filter: String,
    open: HashSet<String>,
    rows: Vec<(u8, Node)>,
    sel: Option<String>,
    built: bool,
    last: String,
}
const GROUPS: [&str; 5] = ["Tables", "Vues", "Index", "Déclencheurs", "Tables système"];

fn system(t: &Table) -> bool {
    t.kind == Kind::Shadow || t.name.starts_with("sqlite_")
}
fn key(s: &Schema, n: &Node) -> String {
    match n {
        Node::Base(i) => format!("b/{}", s.databases[*i].0),
        Node::Group(i, g) => format!("g/{}/{g}", s.databases[*i].0),
        Node::Table(i) => format!("t/{}/{}", s.tables[*i].db, s.tables[*i].name),
        Node::Column(i, c) => format!("c/{}/{}/{}", s.tables[*i].db, s.tables[*i].name, s.tables[*i].columns[*c].name),
        Node::Index(i) => format!("i/{}/{}", s.indexes[*i].db, s.indexes[*i].name),
        Node::Trigger(i) => format!("d/{}/{}", s.triggers[*i].db, s.triggers[*i].name),
    }
}
impl StructUi {
    fn build(&mut self, s: &Schema) {
        if !self.built {
            self.built = true;
            for (d, _) in &s.databases {
                self.open.insert(format!("b/{d}"));
                self.open.insert(format!("g/{d}/0"));
            }
        }
        self.rows.clear();
        let low = self.filter.to_lowercase();
        let hit = |n: &str| low.is_empty() || n.to_lowercase().contains(&low);
        for (b, (d, _)) in s.databases.iter().enumerate() {
            self.rows.push((0, Node::Base(b)));
            let base = Node::Base(b);
            if !self.open.contains(&key(s, &base)) {
                continue;
            }
            for g in 0..5u8 {
                let items: Vec<Node> = match g {
                    2 => (0..s.indexes.len()).filter(|&i| s.indexes[i].db == *d && hit(&s.indexes[i].name)).map(Node::Index).collect(),
                    3 => (0..s.triggers.len()).filter(|&i| s.triggers[i].db == *d && hit(&s.triggers[i].name)).map(Node::Trigger).collect(),
                    _ => (0..s.tables.len())
                        .filter(|&i| {
                            let t = &s.tables[i];
                            let grp = if system(t) { 4 } else { u8::from(t.kind == Kind::View) };
                            t.db == *d && grp == g && (hit(&t.name) || t.columns.iter().any(|c| !low.is_empty() && hit(&c.name)))
                        })
                        .map(Node::Table)
                        .collect(),
                };
                if items.is_empty() && (g > 0 || !low.is_empty()) {
                    continue;
                }
                let gn = Node::Group(b, g);
                let open = self.open.contains(&key(s, &gn)) || !low.is_empty();
                self.rows.push((1, gn));
                if !open {
                    continue;
                }
                for n in items {
                    let opened = self.open.contains(&key(s, &n));
                    self.rows.push((2, n.clone()));
                    if let (Node::Table(i), true) = (n, opened) {
                        self.rows.extend((0..s.tables[i].columns.len()).map(|c| (3, Node::Column(i, c))));
                    }
                }
            }
        }
    }
}

pub fn ui(ui: &mut Ui, db: &mut Db, sh: &mut Sh) {
    let s = db.schema.clone();
    let st = &mut db.structure;
    if st.dirty || !st.built || st.last != st.filter {
        st.dirty = false;
        st.last = st.filter.clone();
        st.build(&s);
    }
    let ro = db.engine.spec().readonly;
    Panel::left("arbre").resizable(true).default_size(380.0).min_size(220.0).show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.add(TextEdit::singleline(&mut st.filter).hint_text(tr("Filtrer tables et colonnes")).desired_width(ui.available_width() - 96.0));
            ui.add_enabled_ui(!ro, |ui| {
                ui.menu_button((Icon::Plus.atom(), tr("Créer")), |ui| {
                    for (k, l) in ["Table…", tr("Index…"), tr("Vue…"), tr("Déclencheur…")].iter().enumerate() {
                        if ui.button(*l).clicked() {
                            sh.cmd(move |a| a.create(k));
                        }
                    }
                });
            });
        });
        ui.separator();
        let h = ui.spacing().interact_size.y;
        ui.spacing_mut().item_spacing.y = 0.0;
        let mut toggle = None;
        ScrollArea::both().auto_shrink(false).show_rows(ui, h, st.rows.len(), |ui, r| {
            for (depth, n) in &st.rows[r] {
                let k = key(&s, n);
                let folder = matches!(n, Node::Base(_) | Node::Group(..) | Node::Table(_));
                let (label, weak) = describe(&s, n, st);
                ui.horizontal(|ui| {
                    ui.add_space(f32::from(*depth) * 16.0);
                    if folder {
                        let open = st.open.contains(&k);
                        let (rect, a) = ui.allocate_exact_size(vec2(16.0, h), Sense::click());
                        let c = rect.center();
                        let pts = if open { vec![c + vec2(-4.0, -2.0), c + vec2(4.0, -2.0), c + vec2(0.0, 3.0)] } else { vec![c + vec2(-2.0, -4.0), c + vec2(3.0, 0.0), c + vec2(-2.0, 4.0)] };
                        ui.painter().add(Shape::convex_polygon(pts, ui.visuals().weak_text_color(), Stroke::NONE));
                        if a.clicked() {
                            toggle = Some(k.clone());
                        }
                    } else {
                        ui.add_space(16.0);
                    }
                    let (ic, tint) = icon_of(&s, n);
                    let resp = ui.selectable_label(st.sel.as_ref() == Some(&k), (ic.sized(14.0, tint), label));
                    if !weak.is_empty() {
                        ui.add(Label::new(RichText::new(weak).weak().small()).extend());
                    }
                    if resp.clicked() {
                        st.sel = Some(k.clone());
                        if matches!(n, Node::Base(_) | Node::Group(..)) {
                            toggle = Some(k.clone());
                        }
                    }
                    if let Node::Table(i) = n {
                        let t = &s.tables[*i];
                        if resp.double_clicked() {
                            let (d, n) = (t.db.clone(), t.name.clone());
                            sh.cmd(move |a| a.show_table(&d, &n, None));
                        }
                        resp.context_menu(|ui| table_menu(ui, t, sh, ro));
                    }
                });
            }
        });
        if let Some(k) = toggle {
            if !st.open.remove(&k) {
                st.open.insert(k);
            }
            st.dirty = true;
        }
    });
    let sel = st.sel.clone();
    let node = sel.and_then(|k| {
        (0..s.tables.len())
            .map(Node::Table)
            .chain((0..s.indexes.len()).map(Node::Index))
            .chain((0..s.triggers.len()).map(Node::Trigger))
            .find(|n| key(&s, n) == k || matches!(n, Node::Table(i) if k.starts_with(&format!("c/{}/{}/", s.tables[*i].db, s.tables[*i].name))))
    });
    CentralPanel::default().show(ui, |ui| detail(ui, db, sh, &s, node, ro));
}

fn icon_of(s: &Schema, n: &Node) -> (Icon, Option<Color32>) {
    let p = theme::cur();
    match n {
        Node::Base(_) => (Icon::Database, Some(p.accent)),
        Node::Group(_, g) => ([Icon::Table, Icon::View, Icon::Index, Icon::Trigger, Icon::Lock][*g as usize], Some(p.muted)),
        Node::Table(i) => (if s.tables[*i].kind == Kind::View { Icon::View } else { Icon::Table }, Some(p.accent)),
        Node::Column(i, c) => {
            if s.tables[*i].columns[*c].pk > 0 {
                (Icon::Key, Some(p.warn))
            } else {
                (Icon::Column, Some(p.muted))
            }
        }
        Node::Index(_) => (Icon::Index, Some(p.accent)),
        Node::Trigger(_) => (Icon::Trigger, Some(p.warn)),
    }
}

fn describe(s: &Schema, n: &Node, _: &StructUi) -> (RichText, String) {
    match n {
        Node::Base(i) => (RichText::new(&s.databases[*i].0).strong(), s.databases[*i].1.rsplit(['/', '\\']).next().unwrap_or_default().into()),
        Node::Group(b, g) => {
            let d = &s.databases[*b].0;
            let c = match g {
                2 => s.indexes.iter().filter(|i| i.db == *d).count(),
                3 => s.triggers.iter().filter(|i| i.db == *d).count(),
                4 => s.tables.iter().filter(|t| t.db == *d && system(t)).count(),
                _ => s.tables.iter().filter(|t| t.db == *d && !system(t) && (t.kind == Kind::View) == (*g == 1)).count(),
            };
            (RichText::new(tr(GROUPS[*g as usize])), format!("{c}"))
        }
        Node::Table(i) => {
            let t = &s.tables[*i];
            let n = s.estimates.get(&(t.db.clone(), t.name.clone())).map_or(String::new(), |n| format!("≈ {}", count(*n, tr("ligne"))));
            (RichText::new(&t.name), if t.kind == Kind::Virtual { "virtuelle".into() } else { n })
        }
        Node::Column(i, c) => {
            let c = &s.tables[*i].columns[*c];
            let mut w = c.decl.clone();
            if c.pk > 0 {
                w += tr(" · clé primaire");
            }
            if c.notnull {
                w += " · NOT NULL";
            }
            (RichText::new(&c.name), w)
        }
        Node::Index(i) => (RichText::new(&s.indexes[*i].name), trf!("sur {}", "on {}", s.indexes[*i].table)),
        Node::Trigger(i) => (RichText::new(&s.triggers[*i].name), trf!("sur {}", "on {}", s.triggers[*i].table)),
    }
}

fn drop_confirm(sh: &mut Sh, what: &str, db: &str, name: &str, kw: &str) {
    let sql = format!("DROP {kw} {}.{}", qid(db), qid(name));
    sh.open(dialogs::Confirm::new(&trf!("Supprimer {what}", "Delete {what}"), &trf!("Supprimer {what} « {name} » ?\nL'opération reste annulable jusqu'à l'enregistrement.", "Delete {what} “{name}”?\nYou can still discard this until you save."), tr("Supprimer"), move |a: &mut App| a.ddl(tr("Suppression"), sql)));
}

fn table_menu(ui: &mut Ui, t: &Table, sh: &mut Sh, ro: bool) {
    let view = t.kind == Kind::View;
    let (d, n) = (t.db.clone(), t.name.clone());
    if ui.button(tr("Parcourir les données")).clicked() {
        let (d, n) = (d.clone(), n.clone());
        sh.cmd(move |a| a.show_table(&d, &n, None));
    }
    ui.add_enabled_ui(!ro && !system(t), |ui| {
        if t.kind == Kind::Table && ui.button(tr("Modifier la table…")).clicked() {
            let t = t.clone();
            sh.cmd(move |a| match dialogs::TableDialog::edit(&t) {
                Ok(d) => a.sh.open(d),
                Err(e) => a.sh.err(e.0),
            });
        }
        if view && ui.button(tr("Modifier la vue…")).clicked() {
            sh.open(dialogs::SqlObject::edit("VIEW", &t.db, &t.name, &t.sql));
        }
        if !view && ui.button(tr("Vider la table…")).clicked() {
            let sql = format!("DELETE FROM {}", t.full_name());
            sh.open(dialogs::Confirm::new(tr("Vider la table"), &trf!("Supprimer toutes les lignes de « {n} » ?\nL'opération reste annulable jusqu'à l'enregistrement.", "Delete all rows of “{n}”?\nYou can still discard this until you save."), tr("Vider"), move |a: &mut App| a.ddl(tr("Suppression des lignes"), sql)));
        }
        if ui.button(if view { tr("Supprimer la vue…") } else { tr("Supprimer la table…") }).clicked() {
            drop_confirm(sh, if view { tr("la vue") } else { tr("la table") }, &d, &n, if view { "VIEW" } else { "TABLE" });
        }
    });
    ui.separator();
    if ui.button(tr("Exporter…")).clicked() {
        let t = t.clone();
        sh.cmd(move |a| a.export_tables(vec![t]));
    }
    if ui.button(tr("Copier le SQL de création")).clicked() {
        ui.ctx().copy_text(format!("{};", t.sql));
    }
    if ui.button(tr("Copier un SELECT")).clicked() {
        let c: Vec<String> = t.columns.iter().map(|c| crate::db::ddl::ident(&c.name)).collect();
        ui.ctx().copy_text(format!("SELECT {}\nFROM {};", c.join(", "), crate::db::ddl::ident(&t.name)));
    }
}

fn sql_block(ui: &mut Ui, sql: &str) {
    ui.horizontal(|ui| {
        ui.strong("SQL");
        if ui.small_button(tr("Copier")).clicked() {
            ui.ctx().copy_text(format!("{sql};"));
        }
    });
    Frame::new().fill(ui.visuals().extreme_bg_color).inner_margin(8).corner_radius(4).show(ui, |ui| {
        ui.set_min_width(ui.available_width());
        let cut: String = sql.chars().take(20_000).collect();
        ui.add(Label::new(sqltab::highlight(ui, &cut)).selectable(true).wrap());
    });
}

fn detail(ui: &mut Ui, db: &mut Db, sh: &mut Sh, s: &Schema, node: Option<Node>, ro: bool) {
    match node {
        Some(Node::Table(i)) => {
            let t = &s.tables[i];
            ui.horizontal(|ui| {
                ui.heading(&t.name);
                let mut tags = vec![];
                tags.push(match t.kind {
                    Kind::View => tr("Vue"),
                    Kind::Virtual => tr("Table virtuelle"),
                    Kind::Shadow => tr("Table interne"),
                    Kind::Table => "Table",
                });
                if t.without_rowid {
                    tags.push("WITHOUT ROWID");
                }
                if t.strict {
                    tags.push("STRICT");
                }
                ui.weak(tags.join(" · "));
            });
            ui.horizontal(|ui| {
                if theme::primary(ui, true, (Icon::Table.atom(), tr("Parcourir"))).clicked() {
                    let (d, n) = (t.db.clone(), t.name.clone());
                    sh.cmd(move |a| a.show_table(&d, &n, None));
                }
                if t.kind == Kind::Table && !system(t) && ui.add_enabled(!ro, icons::button(Icon::Edit, tr("Modifier…"))).clicked() {
                    match dialogs::TableDialog::edit(t) {
                        Ok(d) => sh.open(d),
                        Err(e) => sh.err(e.0),
                    }
                }
                ui.menu_button(icons::drop(tr("Autres actions")), |ui| table_menu(ui, t, sh, ro));
            });
            ui.separator();
            ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
                ScrollArea::horizontal().id_salt("cols").show(ui, |ui| {
                    Grid::new(("colonnes", &t.name)).striped(true).spacing([18.0, 5.0]).show(ui, |ui| {
                        for h in [tr("Colonne"), "Type", tr("Clé"), "NOT NULL", tr("Par défaut"), tr("Référence")] {
                            ui.strong(h);
                        }
                        ui.end_row();
                        for c in &t.columns {
                            ui.label(&c.name);
                            ui.monospace(&c.decl);
                            ui.label(if c.pk > 0 { format!("PK {}", c.pk) } else { String::new() });
                            ui.label(if c.notnull { tr("Oui") } else { "" });
                            ui.monospace(c.default.as_deref().unwrap_or(if c.generated() { tr("(générée)") } else { "" }));
                            ui.label(t.fks.iter().find(|f| f.from.contains(&c.name)).map_or(String::new(), |f| format!("{}({})", f.table, f.to.join(", "))));
                            ui.end_row();
                        }
                    });
                });
                let ix: Vec<_> = s.indexes_of(&t.db, &t.name).collect();
                if !ix.is_empty() {
                    ui.add_space(8.0);
                    ui.strong(tr("Index"));
                    for i in ix {
                        ui.horizontal(|ui| {
                            ui.label(&i.name);
                            ui.weak(format!("({}){}{}", i.columns.join(", "), if i.unique { " · unique" } else { "" }, if i.partial { tr(" · partiel") } else { "" }));
                            if i.origin == "c" && ui.add_enabled(!ro, Button::new(tr("Supprimer")).small()).clicked() {
                                drop_confirm(sh, tr("l'index"), &i.db, &i.name, "INDEX");
                            }
                        });
                    }
                }
                ui.add_space(8.0);
                sql_block(ui, &t.sql);
            });
        }
        Some(Node::Index(i)) => {
            let x = &s.indexes[i];
            ui.heading(&x.name);
            ui.label(trf!("Index{} sur {} ({})", "{} index on {} ({})", if x.unique { " unique" } else { "" }, x.table, x.columns.join(", ")));
            if x.origin == "c" {
                if ui.add_enabled(!ro, icons::button(Icon::Trash, tr("Supprimer…"))).clicked() {
                    drop_confirm(sh, tr("l'index"), &x.db, &x.name, "INDEX");
                }
                ui.add_space(6.0);
                sql_block(ui, &x.sql);
            } else {
                ui.weak(tr("Index créé automatiquement par une contrainte de la table."));
            }
        }
        Some(Node::Trigger(i)) => {
            let x = &s.triggers[i];
            ui.heading(&x.name);
            ui.label(trf!("Déclencheur sur {}", "Trigger on {}", x.table));
            ui.horizontal(|ui| {
                ui.add_enabled_ui(!ro, |ui| {
                    if ui.button(tr("Modifier…")).clicked() {
                        sh.open(dialogs::SqlObject::edit("TRIGGER", &x.db, &x.name, &x.sql));
                    }
                    if ui.button(tr("Supprimer…")).clicked() {
                        drop_confirm(sh, tr("le déclencheur"), &x.db, &x.name, "TRIGGER");
                    }
                });
            });
            ui.add_space(6.0);
            sql_block(ui, &x.sql);
        }
        _ => {
            ui.heading(db.path.as_ref().and_then(|p| p.file_name()).map_or(tr("Base en mémoire").into(), |n| n.to_string_lossy().to_string()));
            let n = |k: Kind| s.tables.iter().filter(|t| t.kind == k && !system(t)).count();
            ui.label([(n(Kind::Table) + n(Kind::Virtual), "table"), (n(Kind::View), tr("vue")), (s.triggers.len(), tr("déclencheur"))].map(|(n, w)| count(n as u64, w)).join(", ") + ", " + &count(s.indexes.len() as u64, "index"));
            ui.weak(tr("Choisissez un objet à gauche. Un double-clic sur une table ouvre ses données."));
            for (d, f) in s.databases.iter().filter(|d| d.0 != "main" && d.0 != "temp") {
                ui.horizontal(|ui| {
                    ui.label(trf!("Base attachée « {d} »", "Attached database “{d}”"));
                    ui.colored_label(theme::ok(), f);
                    if ui.small_button(tr("Détacher")).clicked() {
                        let d = d.clone();
                        sh.cmd(move |a| a.detach(&d));
                    }
                });
            }
        }
    }
}
