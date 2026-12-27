use crate::lang::{tr, trf};
use super::{Db, Sh, table_combo, theme};
use crate::db::engine::{Engine, Job, KeySpec, OpenSpec, background, connect, sniff};
use crate::db::schema::{Kind, Table};
use crate::db::tools::{self, Hit, Profile, SpaceReport, TableDiff};
use crate::db::{Res, RowKey, count, human, thousands};
use super::icons::Icon;
use egui::*;
use egui_plot::{Bar, BarChart, Plot};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

#[derive(Clone, Copy, PartialEq, Eq, Default)]
enum Part {
    #[default]
    Space,
    Profile,
    Search,
    Compare,
}
#[derive(Default)]
pub struct ToolsUi {
    part: Part,
    space: Option<Res<SpaceReport>>,
    space_job: Option<Job<SpaceReport>>,
    space_db: String,
    p_table: Option<(String, String)>,
    p_col: usize,
    p_full: bool,
    p_job: Option<Job<Profile>>,
    profile: Option<Res<Profile>>,
    needle: String,
    hits: Arc<Mutex<Vec<Hit>>>,
    s_job: Option<Job<()>>,
    s_msg: Option<String>,
    other: Option<PathBuf>,
    pass: String,
    c_data: bool,
    c_job: Option<Job<()>>,
    diffs: Arc<Mutex<Vec<TableDiff>>>,
    c_msg: Option<String>,
}

const SAMPLE: u64 = 1_000_000;

impl ToolsUi {
    pub fn start_profile(&mut self, e: &Arc<Engine>, t: Arc<Table>, col: usize, filter: String) {
        self.part = Part::Profile;
        self.p_table = Some((t.db.clone(), t.name.clone()));
        self.p_col = col;
        self.profile = None;
        let sample = (!self.p_full).then_some(SAMPLE);
        self.p_job = Some(e.read_disposable(tr("Profil de colonne"), move |c, x| tools::profile(c, x, &t, col, &filter, sample)));
    }
}

pub fn ui(ui: &mut Ui, db: &mut Db, sh: &mut Sh) {
    ui.horizontal(|ui| {
        for (p, i, l) in [(Part::Space, Icon::Database, tr("Espace disque")), (Part::Profile, Icon::Chart, tr("Profil de colonne")), (Part::Search, Icon::Search, tr("Recherche globale")), (Part::Compare, Icon::Replace, tr("Comparer deux bases"))] {
            ui.selectable_value(&mut db.tools.part, p, (i.atom(), l));
        }
    });
    ui.separator();
    match db.tools.part {
        Part::Space => space(ui, db),
        Part::Profile => profile(ui, db),
        Part::Search => search(ui, db, sh),
        Part::Compare => compare(ui, db, sh),
    }
}

fn space(ui: &mut Ui, db: &mut Db) {
    let t = &mut db.tools;
    if t.space_db.is_empty() {
        t.space_db = "main".into();
    }
    ui.horizontal(|ui| {
        if db.schema.databases.len() > 1 {
            ComboBox::from_id_salt("base").selected_text(&t.space_db).show_ui(ui, |ui| {
                for (d, _) in db.schema.databases.iter().filter(|d| d.0 != "temp") {
                    ui.selectable_value(&mut t.space_db, d.clone(), d);
                }
            });
        }
        if theme::primary(ui, t.space_job.is_none(), tr("Analyser l'espace")).clicked() {
            let (s, d) = (db.schema.clone(), t.space_db.clone());
            t.space_job = Some(db.engine.read_disposable(tr("Analyse de l'espace"), move |c, _| tools::space(c, &s, &d)));
        }
        ui.weak(tr("Lit toutes les pages du fichier : quelques secondes par Go."));
    });
    if let Some(r) = t.space_job.as_ref().and_then(Job::poll) {
        t.space_job = None;
        t.space = Some(r);
    }
    if t.space_job.is_some() {
        ui.spinner();
    }
    match &t.space {
        Some(Err(e)) => {
            ui.colored_label(theme::bad(), &e.0);
        }
        Some(Ok(r)) => {
            let total = r.page_size * r.page_count;
            ui.label(trf!("{} au total · {} pages de {} · {} récupérables par un VACUUM", "{} in total · {} pages of {} · {} recoverable with a VACUUM", human(total), thousands(r.page_count), human(r.page_size), human(r.free_pages * r.page_size)));
            ui.add_space(4.0);
            let h = ui.spacing().interact_size.y;
            let w = ui.available_width();
            ScrollArea::vertical().auto_shrink(false).show_rows(ui, h, r.items.len(), |ui, rg| {
                for i in &r.items[rg] {
                    let f = i.bytes as f32 / total.max(1) as f32;
                    let (rect, resp) = ui.allocate_exact_size(vec2(w, h), Sense::hover());
                    let bar = Rect::from_min_size(rect.min, vec2((w * f).max(2.0), h - 3.0));
                    ui.painter().rect_filled(bar, 3.0, ui.visuals().selection.bg_fill.gamma_multiply(if i.table.is_some() { 0.45 } else { 0.9 }));
                    let c = ui.visuals().text_color();
                    let font = TextStyle::Body.resolve(ui.style());
                    let n = match &i.table {
                        Some(t) => trf!("{}  (index de {t})", "{}  (index of {t})", i.name),
                        None => i.name.clone(),
                    };
                    ui.painter().text(rect.left_center() + vec2(8.0, -1.0), Align2::LEFT_CENTER, n, font.clone(), c);
                    ui.painter().text(rect.right_center() + vec2(-12.0, -1.0), Align2::RIGHT_CENTER, format!("{} · {:.1} %", human(i.bytes), f * 100.0), font, c);
                    resp.on_hover_text(trf!("{} entrées · {} pages\nUtile : {} · Inutilisé : {}", "{} entries · {} pages\nUsed: {} · Unused: {}", thousands(i.entries), thousands(i.pages), human(i.payload), human(i.unused)));
                }
            });
        }
        None => {}
    }
}

fn profile(ui: &mut Ui, db: &mut Db) {
    let mut go = false;
    let t = &mut db.tools;
    ui.horizontal(|ui| {
        if let Some(x) = table_combo(ui, "profil", &db.schema, &t.p_table, 180.0) {
            t.p_table = Some(x);
            t.p_col = 0;
        }
        if let Some(tb) = t.p_table.as_ref().and_then(|(d, n)| db.schema.table(d, n)) {
            t.p_col = t.p_col.min(tb.columns.len().saturating_sub(1));
            ComboBox::from_id_salt("colonne").width(180.0).selected_text(tb.columns.get(t.p_col).map_or("", |c| &c.name)).show_ui(ui, |ui| {
                for (i, c) in tb.columns.iter().enumerate() {
                    ui.selectable_value(&mut t.p_col, i, &c.name);
                }
            });
            ui.checkbox(&mut t.p_full, tr("Toutes les lignes")).on_hover_text(tr("Sinon, un échantillon d'un million de lignes au plus"));
            go = ui.add_enabled(t.p_job.is_none(), Button::new(tr("Analyser"))).clicked();
        }
    });
    if go {
        let (d, n) = t.p_table.clone().unwrap();
        if let Some(tb) = db.schema.table(&d, &n) {
            let c = t.p_col;
            t.start_profile(&db.engine, Arc::new(tb.clone()), c, String::new());
        }
    }
    if let Some(r) = t.p_job.as_ref().and_then(Job::poll) {
        t.p_job = None;
        t.profile = Some(r);
    }
    if t.p_job.is_some() {
        ui.spinner();
    }
    let p = match &t.profile {
        None => return,
        Some(Err(e)) => {
            ui.colored_label(theme::bad(), &e.0);
            return;
        }
        Some(Ok(p)) => p,
    };
    ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
        ui.heading(&p.column);
        if p.sampled {
            ui.colored_label(theme::warn(), tr("Calculé sur un échantillon ; cochez « Toutes les lignes » pour des valeurs exactes."));
        }
        let pc = |n: u64| format!("{} ({:.1} %)", thousands(n), n as f64 * 100.0 / p.rows.max(1) as f64);
        Grid::new("profil").num_columns(2).spacing([24.0, 5.0]).striped(true).show(ui, |ui| {
            let mut l = |a: &str, b: String| {
                ui.label(a);
                ui.strong(b);
                ui.end_row();
            };
            l(tr("Lignes"), thousands(p.rows));
            l(tr("Valeurs NULL"), pc(p.nulls));
            l(tr("Valeurs distinctes"), pc(p.distinct));
            l("Types", p.types.iter().map(|(t, n)| format!("{t} : {}", thousands(*n))).collect::<Vec<_>>().join(", "));
            l("Minimum", p.min.short());
            l("Maximum", p.max.short());
            if let Some(a) = p.avg {
                l(tr("Moyenne"), crate::db::fmt_real(a));
            }
            if let Some(a) = p.avg_len {
                l(tr("Longueur moyenne"), format!("{a:.1}"));
            }
            if let Some(a) = p.max_len {
                l(tr("Longueur maximale"), thousands(a));
            }
        });
        if !p.histogram.is_empty() {
            ui.add_space(8.0);
            ui.strong(tr("Répartition"));
            let bars: Vec<Bar> = p.histogram.iter().map(|(x, n)| Bar::new(x + p.bin / 2.0, *n as f64).width(p.bin * 0.95).fill(theme::SERIES[0]).stroke(Stroke::NONE)).collect();
            Plot::new("histogramme").height(200.0).allow_scroll(false).show(ui, |pl| pl.bar_chart(BarChart::new(tr("Effectif"), bars)));
        }
        if !p.top.is_empty() {
            ui.add_space(8.0);
            ui.strong(tr("Valeurs les plus fréquentes"));
            Grid::new("top").num_columns(2).spacing([24.0, 4.0]).striped(true).show(ui, |ui| {
                for (v, n) in &p.top {
                    ui.monospace(v.short().chars().take(80).collect::<String>());
                    ui.label(pc(*n));
                    ui.end_row();
                }
            });
        }
    });
}

fn search(ui: &mut Ui, db: &mut Db, sh: &mut Sh) {
    let t = &mut db.tools;
    ui.horizontal(|ui| {
        let r = ui.add(TextEdit::singleline(&mut t.needle).hint_text(tr("Texte à chercher dans toutes les tables")).desired_width(320.0));
        let enter = r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
        if ui.add_enabled(t.s_job.is_none(), Button::new(tr("Chercher"))).clicked() || enter && t.s_job.is_none() {
            if !t.needle.trim().is_empty() {
                let hits: Arc<Mutex<Vec<Hit>>> = Default::default();
                t.hits = hits.clone();
                t.s_msg = None;
                let tables: Vec<Table> = db.schema.tables.iter().filter(|t| matches!(t.kind, Kind::Table) && !t.name.starts_with("sqlite_")).cloned().collect();
                let (n, pool) = (t.needle.clone(), db.engine.parallel());
                t.s_job = Some(db.engine.read_disposable(tr("Recherche globale"), move |c, x| tools::search_all(c, x, pool.as_deref(), tables, &n, 200, &hits)));
            }
        }
        if t.s_job.is_some() {
            ui.spinner();
            if ui.button(tr("Arrêter")).clicked() {
                t.s_job.as_ref().unwrap().cancel();
            }
        }
    });
    if let Some(r) = t.s_job.as_ref().and_then(Job::poll) {
        t.s_job = None;
        t.s_msg = Some(match r {
            Ok(()) => tr("Recherche terminée (200 résultats au plus par table)").into(),
            Err(e) => e.0,
        });
    }
    let g = t.hits.lock().unwrap();
    ui.weak(format!("{}{}", count(g.len() as u64, tr("résultat")), t.s_msg.as_ref().map(|m| format!(" — {m}")).unwrap_or_default()));
    let h = ui.spacing().interact_size.y;
    ScrollArea::vertical().auto_shrink(false).show_rows(ui, h, g.len(), |ui, r| {
        for x in &g[r] {
            ui.horizontal(|ui| {
                let c = db.schema.table(&x.db, &x.table).and_then(|t| t.columns.get(x.column)).map_or("", |c| &c.name);
                let id = match &x.key {
                    RowKey::Rowid(i) => trf!("ligne {i}", "row {i}"),
                    _ => String::new(),
                };
                if ui.link(format!("{}.{c}", x.table)).on_hover_text(tr("Ouvrir cette ligne")).clicked() {
                    let (d, n, k) = (x.db.clone(), x.table.clone(), if let RowKey::Rowid(i) = x.key { Some(i) } else { None });
                    let needle = t.needle.clone();
                    let col = x.column;
                    sh.cmd(move |a| {
                        a.show_table(&d, &n, k);
                        if let (None, Some(db)) = (k, &mut a.db) {
                            db.browse.query.filters[col] = needle;
                            db.browse.start(&db.engine, &db.schema, &a.sh.settings);
                        }
                    });
                }
                ui.weak(id);
                ui.add(Label::new(x.text.replace('\n', " ")).truncate());
            });
        }
    });
}

fn compare(ui: &mut Ui, db: &mut Db, sh: &mut Sh) {
    let t = &mut db.tools;
    let Some(path) = db.path.clone() else {
        ui.weak(tr("La comparaison demande une base enregistrée dans un fichier."));
        return;
    };
    ui.label(tr("Compare la base ouverte à une autre. Le script SQL produit transforme la base ouverte en l'autre."));
    let mut start: Option<Option<PathBuf>> = None;
    ui.horizontal(|ui| {
        if ui.button(tr("Choisir l'autre base…")).clicked() {
            if let Some(p) = rfd::FileDialog::new().pick_file() {
                t.other = Some(p);
            }
        }
        if let Some(o) = &t.other {
            ui.label(o.display().to_string());
            if sniff(o) == Some(false) {
                ui.add(TextEdit::singleline(&mut t.pass).password(true).hint_text(tr("Phrase secrète")).desired_width(140.0));
            }
        }
    });
    ui.horizontal(|ui| {
        ui.checkbox(&mut t.c_data, tr("Comparer aussi les données"));
        let ok = t.other.is_some() && t.c_job.is_none();
        if ui.add_enabled(ok, Button::new(tr("Comparer"))).clicked() {
            start = Some(None);
        }
        if ui.add_enabled(ok, Button::new(tr("Comparer et écrire le script…"))).clicked() {
            if let Some(p) = rfd::FileDialog::new().set_file_name("synchronisation.sql").add_filter("SQL", &["sql"]).save_file() {
                start = Some(Some(p));
            }
        }
        if t.c_job.is_some() {
            ui.spinner();
            if ui.button(tr("Arrêter")).clicked() {
                t.c_job.as_ref().unwrap().cancel();
            }
        }
    });
    if let Some(out) = start {
        if db.engine.dirty() {
            return sh.err(tr("Enregistrez ou annulez d'abord les modifications en attente : elles ne seraient pas comparées"));
        }
        let other = t.other.clone().unwrap();
        if other == path {
            return sh.err(tr("Choisissez une autre base que celle qui est ouverte"));
        }
        t.diffs = Default::default();
        t.c_msg = None;
        let (d, data) = (t.diffs.clone(), t.c_data);
        let mut a = OpenSpec { readonly: true, attached: vec![], extensions: vec![], ..db.engine.spec() };
        a.create = false;
        let mut b = OpenSpec::file(&other);
        b.readonly = true;
        if !t.pass.is_empty() {
            b.key = Some(KeySpec { key: t.pass.clone(), ..Default::default() });
        }
        t.c_job = Some(background(tr("Comparaison"), move |x| {
            let (a, b) = (connect(&a, false)?, connect(&b, false)?);
            let mut f = out.map(|p| std::fs::File::create(p).map(std::io::BufWriter::new)).transpose()?;
            tools::compare(&a, &b, x, data, f.as_mut().map(|f| f as &mut dyn std::io::Write), &d)?;
            if let Some(mut f) = f {
                std::io::Write::flush(&mut f)?;
            }
            Ok(())
        }));
    }
    if let Some(r) = t.c_job.as_ref().and_then(Job::poll) {
        t.c_job = None;
        t.c_msg = Some(match r {
            Ok(()) => tr("Comparaison terminée").into(),
            Err(e) => e.0,
        });
    }
    if t.c_job.is_some() {
        ui.ctx().request_repaint_after_secs(0.2);
    }
    if let Some(m) = &t.c_msg {
        ui.label(m);
    }
    let g = t.diffs.lock().unwrap();
    if g.is_empty() {
        return;
    }
    ScrollArea::both().auto_shrink(false).show(ui, |ui| {
        Grid::new("diff").striped(true).spacing([22.0, 5.0]).show(ui, |ui| {
            for h in ["Table", "Structure", tr("Ajoutées"), tr("Supprimées"), tr("Modifiées"), tr("Identiques"), ""] {
                ui.strong(h);
            }
            ui.end_row();
            for d in g.iter() {
                ui.label(&d.table);
                ui.colored_label(if d.schema == "identique" { theme::ok() } else { theme::warn() }, tr(d.schema));
                for n in [d.added, d.removed, d.changed, d.same] {
                    ui.label(thousands(n));
                }
                ui.weak(d.note.as_deref().unwrap_or(""));
                ui.end_row();
            }
        });
    });
}
