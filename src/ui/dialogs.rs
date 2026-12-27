use crate::lang::{tr, trf};
use super::browse::Rule;
use super::{App, table_combo, theme};
use crate::db::ddl::{self, ColDef, Plan, TableDef, ident};
use crate::db::engine::{Attached, KeySpec, OpenSpec, sniff};
use crate::db::io::{self, CsvOpts, DumpOpts, ENCODINGS, ExportOpts, Format, OnConflict};
use crate::db::schema::{Kind, Schema, Table};
use crate::db::spool::Spool;
use crate::db::{Res, count};
use super::icons::{self, Icon};
use egui::*;
use std::path::PathBuf;
use std::sync::Arc;

pub trait Dialog {
    fn show(&mut self, ctx: &Context, app: &mut App) -> bool;
}

pub fn modal(ctx: &Context, title: &str, width: f32, add: impl FnOnce(&mut Ui) -> bool) -> bool {
    let r = Modal::new(Id::unique(("boite", title))).frame(Frame::window(&ctx.global_style())).show(ctx, |ui| {
        ui.set_width(width.min(ctx.content_rect().width() - 60.0));
        ui.heading(title);
        ui.add_space(6.0);
        add(ui)
    });
    r.inner && !r.should_close()
}
fn field(ui: &mut Ui, v: &mut String, w: f32, hint: &str) -> Response {
    ui.add_sized([w, ui.spacing().interact_size.y], TextEdit::singleline(v).hint_text(hint))
}
pub fn buttons(ui: &mut Ui, ok: &str, enabled: bool) -> (bool, bool) {
    ui.add_space(8.0);
    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
        let a = theme::primary(ui, enabled, ok).clicked();
        (a, ui.button(tr("Annuler")).clicked())
    })
    .inner
}

fn danger_buttons(ui: &mut Ui, ok: &str) -> (bool, bool) {
    ui.add_space(8.0);
    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
        let a = theme::danger(ui, true, ok).clicked();
        (a, ui.button(tr("Annuler")).clicked())
    })
    .inner
}

pub struct Confirm {
    title: String,
    text: String,
    ok: String,
    danger: bool,
    f: Option<Box<dyn FnOnce(&mut App)>>,
}
impl Confirm {
    pub fn new(title: &str, text: &str, ok: &str, f: impl FnOnce(&mut App) + 'static) -> Self {
        Confirm { title: title.into(), text: text.into(), ok: ok.into(), danger: true, f: Some(Box::new(f)) }
    }
    pub fn neutral(mut self) -> Self {
        self.danger = false;
        self
    }
}
impl Dialog for Confirm {
    fn show(&mut self, ctx: &Context, app: &mut App) -> bool {
        let mut go = false;
        let keep = modal(ctx, &self.title, 440.0, |ui| {
            ui.label(&self.text);
            let (a, b) = if self.danger { danger_buttons(ui, &self.ok) } else { buttons(ui, &self.ok, true) };
            go = a;
            !a && !b
        });
        if go {
            if let Some(f) = self.f.take() {
                f(app);
            }
        }
        keep
    }
}

pub struct Unsaved {
    pub then: Option<Box<dyn FnOnce(&mut App)>>,
}
impl Dialog for Unsaved {
    fn show(&mut self, ctx: &Context, app: &mut App) -> bool {
        let mut choice = 0;
        let keep = modal(ctx, tr("Modifications non enregistrées"), 460.0, |ui| {
            ui.label(tr("Enregistrer les modifications dans la base avant de continuer ?"));
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                for (i, l) in [tr("Enregistrer"), tr("Ne pas enregistrer"), tr("Annuler")].iter().enumerate() {
                    let r = match i {
                        0 => theme::primary(ui, true, (Icon::Save.atom(), *l)),
                        1 => theme::danger(ui, true, *l),
                        _ => ui.button(*l),
                    };
                    if r.clicked() {
                        choice = i + 1;
                    }
                }
            });
            choice == 0
        });
        if let 1 | 2 = choice {
            if let (Some(db), Some(f)) = (&app.db, self.then.take()) {
                let job = if choice == 1 { db.engine.commit() } else { db.engine.rollback() };
                app.sh.then(job, move |app, r| match r {
                    Ok(()) => f(app),
                    Err(e) => app.sh.err(e.0),
                });
            }
        }
        keep
    }
}

pub struct Message {
    pub title: String,
    pub text: String,
}
impl Dialog for Message {
    fn show(&mut self, ctx: &Context, _: &mut App) -> bool {
        modal(ctx, &self.title, 560.0, |ui| {
            ScrollArea::vertical().max_height(420.0).show(ui, |ui| ui.add(Label::new(&self.text).selectable(true).wrap()));
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                let c = ui.button(tr("Fermer")).clicked();
                if ui.button(tr("Copier")).clicked() {
                    ui.ctx().copy_text(self.text.clone());
                }
                !c
            })
            .inner
        })
    }
}

pub struct Help;
impl Dialog for Help {
    fn show(&mut self, ctx: &Context, _: &mut App) -> bool {
        let table = |ui: &mut Ui, id: &str, v: &[(&str, &str)]| {
            Grid::new(id).num_columns(2).spacing([22.0, 4.0]).striped(true).show(ui, |ui| {
                for (a, b) in v {
                    ui.monospace(*a);
                    ui.label(*b);
                    ui.end_row();
                }
            });
        };
        modal(ctx, tr("Raccourcis et filtres"), 620.0, |ui| {
            ScrollArea::vertical().max_height(480.0).show(ui, |ui| {
                ui.strong(tr("Raccourcis"));
                table(ui, "r", &[
                    ("Ctrl+O", tr("Ouvrir une base")),
                    ("Ctrl+S", tr("Enregistrer les modifications")),
                    ("Ctrl+P", tr("Palette : ouvrir une table, lancer une commande")),
                    ("Ctrl+1 … 6", tr("Changer d'onglet")),
                    (tr("F5, Ctrl+Entrée"), tr("Exécuter le SQL (ou la sélection)")),
                    (tr("Maj+F5"), tr("Exécuter l'instruction du curseur")),
                    (tr("Ctrl+Espace"), tr("Compléter")),
                    ("Ctrl+/", tr("Commenter les lignes")),
                    ("Ctrl+F, Ctrl+H", tr("Rechercher, remplacer dans le SQL")),
                    (tr("Entrée, F2"), tr("Modifier la cellule")),
                    (tr("Suppr"), tr("Mettre la sélection à NULL")),
                    (tr("Ctrl+C, Ctrl+Maj+C"), tr("Copier, copier avec les en-têtes")),
                    ("Ctrl+V", tr("Coller des cellules (Excel, LibreOffice…)")),
                    ("Ctrl+Z", tr("Annuler la dernière cellule modifiée")),
                    (tr("Ctrl+clic"), tr("Suivre une clé étrangère")),
                    (tr("Maj+clic sur un en-tête"), tr("Trier par plusieurs colonnes")),
                ]);
                ui.add_space(10.0);
                ui.strong(tr("Filtres de colonne"));
                table(ui, "f", &[
                    ("abc", tr("Contient « abc »")),
                    ("=abc   <>abc", tr("Égal, différent")),
                    (">10   <=5", tr("Comparaison")),
                    ("10~20", tr("Entre 10 et 20 inclus")),
                    ("a%b_", tr("Motif LIKE")),
                    ("/motif/", tr("Expression régulière")),
                    ("NULL   NOT NULL", tr("Vide ou renseigné")),
                ]);
            });
            ui.add_space(8.0);
            !ui.button(tr("Fermer")).clicked()
        })
    }
}

#[derive(Default)]
pub struct Prefs {
    pub page: usize,
    families: Option<crate::db::engine::Job<(Vec<String>, Vec<String>)>>,
    fonts: (Vec<String>, Vec<String>),
    error: Option<String>,
}
fn font_combo(ui: &mut Ui, id: &str, cur: &mut String, list: &[String]) {
    let none = tr("Police du système");
    ComboBox::from_id_salt(id).width(260.0).height(320.0).selected_text(if cur.is_empty() { none } else { cur.as_str() }).show_ui(ui, |ui| {
        ui.selectable_value(cur, String::new(), none);
        for f in list {
            ui.selectable_value(cur, f.clone(), f);
        }
    });
}
impl Prefs {
    fn general(ui: &mut Ui, s: &mut super::Settings) {
        Grid::new("prefs").num_columns(2).spacing([20.0, 9.0]).show(ui, |ui| {
            ui.label(tr("Langue"));
            let old = s.lang.clone();
            let list = [("", tr("Langue du système")), ("fr", "Français"), ("en", "English")];
            ComboBox::from_id_salt("langue").width(200.0).selected_text(list.iter().find(|l| l.0 == s.lang).map_or("", |l| l.1)).show_ui(ui, |ui| {
                for (k, l) in list {
                    ui.selectable_value(&mut s.lang, k.to_string(), l);
                }
            });
            if s.lang != old {
                crate::lang::choose(&s.lang);
            }
            ui.end_row();
            ui.label(tr("Cache par connexion (Mio)"));
            ui.add(DragValue::new(&mut s.cache_mb).range(8..=16384));
            ui.end_row();
            ui.label(tr("Lignes d'un résultat trié, filtré ou SQL"));
            ui.horizontal(|ui| {
                ui.add(DragValue::new(&mut s.limit).range(0..=10_000_000_000u64).speed(10_000));
                ui.weak(tr("0 : sans limite"));
            });
            ui.end_row();
            ui.label(tr("Clés étrangères actives"));
            ui.checkbox(&mut s.foreign_keys, "");
            ui.end_row();
            ui.label(tr("Confirmer les suppressions"));
            ui.checkbox(&mut s.confirm_delete, "");
            ui.end_row();
            ui.label(tr("Complétion automatique du SQL"));
            ui.checkbox(&mut s.complete, "");
            ui.end_row();
        });
        ui.weak(tr("Le cache et les clés étrangères s'appliquent à la prochaine ouverture."));
    }
    fn look(&mut self, ui: &mut Ui, s: &mut super::Settings) {
        if self.fonts.0.is_empty() && self.families.is_none() {
            self.families = Some(crate::db::engine::background(tr("Polices"), |_| Ok(theme::families())));
        }
        if let Some(Ok(f)) = self.families.as_ref().and_then(crate::db::engine::Job::poll) {
            self.fonts = f;
        }
        Grid::new("apparence").num_columns(2).spacing([20.0, 9.0]).show(ui, |ui| {
            ui.label(tr("Thème sombre"));
            ui.checkbox(&mut s.dark, "");
            ui.end_row();
            ui.label(tr("Taille du texte"));
            let id = ui.scope_id().with("taille");
            let mut f = ui.data(|d| d.get_temp(id)).unwrap_or(s.font);
            let r = ui.add(Slider::new(&mut f, 10.0..=24.0).step_by(0.5));
            ui.data_mut(|d| d.insert_temp(id, f));
            if !r.dragged() && !r.has_focus() {
                s.font = f;
            }
            ui.end_row();
            ui.label(tr("Police de l'interface"));
            font_combo(ui, "police", &mut s.ui_font, &self.fonts.0);
            ui.end_row();
            ui.label(tr("Police du SQL"));
            font_combo(ui, "police-code", &mut s.code_font, &self.fonts.1);
            ui.end_row();
        });
        ui.add_space(8.0);
        ui.strong(if s.dark { tr("Couleurs du SQL, thème sombre") } else { tr("Couleurs du SQL, thème clair") });
        let k = usize::from(s.dark);
        let all = [false, true].map(|d| theme::default_syntax(d).map(|c| [c.r(), c.g(), c.b()]));
        let mut c = s.syntax.unwrap_or(all);
        ui.horizontal_wrapped(|ui| {
            for (i, l) in [tr("Mots-clés"), tr("Textes"), tr("Nombres"), tr("Commentaires"), tr("Noms entre guillemets"), tr("Paramètres")].into_iter().enumerate() {
                ui.horizontal(|ui| {
                    ui.color_edit_button_srgb(&mut c[k][i]);
                    ui.label(l);
                });
            }
        });
        s.syntax = (c != all).then_some(c);
        if ui.add_enabled(s.syntax.is_some(), Button::new(tr("Couleurs d'origine"))).clicked() {
            s.syntax = None;
        }
        Frame::new().fill(ui.visuals().extreme_bg_color).inner_margin(8).corner_radius(4).show(ui, |ui| {
            ui.label(super::sqltab::highlight(ui, tr("SELECT \"nom\", total * 1.2 FROM ventes\nWHERE ville = 'Lyon' AND id > :min -- aperçu")));
        });
    }
    fn extensions(&mut self, ui: &mut Ui, s: &mut super::Settings) {
        ui.label(tr("Ces extensions sont chargées à chaque ouverture d'une base."));
        let mut rm = None;
        for (i, p) in s.extensions.iter().enumerate() {
            ui.horizontal(|ui| {
                if ui.small_button(tr("Retirer")).clicked() {
                    rm = Some(i);
                }
                let r = ui.add(Label::new(p.display().to_string()).truncate());
                r.on_hover_text(p.display().to_string());
            });
        }
        if let Some(i) = rm {
            s.extensions.remove(i);
        }
        if s.extensions.is_empty() {
            ui.weak(tr("Aucune extension."));
        }
        ui.add_space(6.0);
        if ui.add(icons::button(Icon::Plus, tr("Ajouter…"))).clicked() {
            for p in rfd::FileDialog::new().add_filter("Extension", &["dll", "so", "dylib"]).pick_files().unwrap_or_default() {
                let r = crate::db::engine::connect(&OpenSpec { extensions: vec![p.clone()], ..OpenSpec::memory() }, true);
                match r {
                    Ok(_) if !s.extensions.contains(&p) => s.extensions.push(p),
                    Ok(_) => {}
                    Err(e) => self.error = Some(e.0),
                }
            }
        }
        ui.checkbox(&mut s.trusted_schema, tr("Autoriser les vues et déclencheurs à utiliser ces extensions")).on_hover_text(tr("À activer seulement si toutes les bases que vous ouvrez sont sûres. Prend effet à la prochaine ouverture."));
        theme::note(ui, Icon::Alert, theme::warn(), tr("Une extension a tous les droits de l'application : n'en ajoutez que de source sûre."));
        if let Some(e) = &self.error {
            ui.colored_label(theme::bad(), e);
        }
    }
    fn system(&mut self, ui: &mut Ui, s: &mut super::Settings) {
        ui.strong(tr("Mises à jour"));
        ui.horizontal(|ui| {
            ui.label(tr("Adresse du fichier de version"));
            ui.add(TextEdit::singleline(&mut s.update_url).hint_text("https://…").desired_width(300.0));
        });
        ui.add_enabled(!s.update_url.trim().is_empty(), Checkbox::new(&mut s.check_updates, tr("Vérifier au démarrage")));
        ui.weak(tr("Un fichier JSON { \"version\", \"url\" }, ou l'adresse « releases/latest » de l'API GitHub."));
        ui.add_space(10.0);
        ui.strong("Installation");
        ui.weak(if crate::install::installed() { tr("GigaLite est installé pour votre compte.") } else { tr("GigaLite fonctionne sans installation.") });
        ui.horizontal(|ui| {
            if ui.button(tr("Installer ou associer les fichiers…")).clicked() {
                self.error = std::env::current_exe().and_then(|e| std::process::Command::new(e).arg("--installer").spawn()).err().map(|e| e.to_string());
            }
            if crate::install::installed() && ui.button(tr("Applications par défaut…")).clicked() {
                self.error = crate::install::choose_default().err().map(|e| e.0);
            }
        });
        if let Some(e) = &self.error {
            ui.colored_label(theme::bad(), e);
        }
    }
}
impl Dialog for Prefs {
    fn show(&mut self, ctx: &Context, app: &mut App) -> bool {
        let s = &mut app.sh.settings;
        let keep = modal(ctx, tr("Préférences"), 600.0, |ui| {
            ui.horizontal(|ui| {
                for (i, l) in [tr("Général"), tr("Apparence"), "Extensions", tr("Système")].into_iter().enumerate() {
                    if ui.selectable_value(&mut self.page, i, l).clicked() {
                        self.error = None;
                    }
                }
            });
            ui.separator();
            match self.page {
                0 => Self::general(ui, s),
                1 => self.look(ui, s),
                2 => self.extensions(ui, s),
                _ => self.system(ui, s),
            }
            ui.add_space(8.0);
            !ui.button(tr("Fermer")).clicked()
        });
        if !keep {
            s.save();
        }
        keep
    }
}

fn key_form(ui: &mut Ui, k: &mut KeySpec, ok: &mut bool) {
    Grid::new("cle").num_columns(2).spacing([16.0, 7.0]).show(ui, |ui| {
        ui.label(if k.raw { tr("Clé hexadécimale") } else { tr("Phrase secrète") });
        let r = ui.add(TextEdit::singleline(&mut k.key).password(true).desired_width(280.0));
        if k.key.is_empty() && ui.memory(|m| m.focused().is_none()) {
            r.request_focus();
        }
        *ok |= r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) && !k.key.is_empty();
        ui.end_row();
        ui.label("");
        ui.checkbox(&mut k.raw, tr("Clé brute (64 ou 96 chiffres hexadécimaux)"));
        ui.end_row();
    });
    ui.collapsing(tr("Paramètres SQLCipher"), |ui| {
        Grid::new("cipher").num_columns(2).spacing([16.0, 7.0]).show(ui, |ui| {
            ui.label(tr("Compatibilité"));
            ComboBox::from_id_salt("compat").selected_text(if k.compat == 0 { tr("SQLCipher 4 (défaut)").into() } else { format!("SQLCipher {}", k.compat) }).show_ui(ui, |ui| {
                ui.selectable_value(&mut k.compat, 0, tr("SQLCipher 4 (défaut)"));
                for i in 1..=3 {
                    ui.selectable_value(&mut k.compat, i, format!("SQLCipher {i}"));
                }
            });
            ui.end_row();
            for (l, v, d) in [(tr("Taille de page"), &mut k.page_size, 4096), (tr("Itérations KDF"), &mut k.kdf_iter, 256_000)] {
                let mut on = v.is_some();
                if ui.checkbox(&mut on, l).changed() {
                    *v = on.then_some(d);
                }
                match v {
                    Some(x) => ui.add(DragValue::new(x).range(1..=100_000_000u32)),
                    None => ui.weak(tr("par défaut")),
                };
                ui.end_row();
            }
        });
    });
}

pub struct KeyDialog {
    spec: OpenSpec,
    key: KeySpec,
}
impl KeyDialog {
    pub fn new(spec: OpenSpec) -> Self {
        KeyDialog { spec, key: KeySpec::default() }
    }
}
impl Dialog for KeyDialog {
    fn show(&mut self, ctx: &Context, app: &mut App) -> bool {
        let mut go = false;
        let keep = modal(ctx, tr("Base chiffrée"), 460.0, |ui| {
            ui.label(tr("Ce fichier n'est pas une base SQLite lisible telle quelle. S'il est chiffré avec SQLCipher, indiquez sa clé."));
            ui.add_space(6.0);
            key_form(ui, &mut self.key, &mut go);
            let (a, b) = buttons(ui, tr("Ouvrir"), !self.key.key.is_empty());
            go |= a;
            !go && !b
        });
        if go {
            let mut s = self.spec.clone();
            s.key = Some(self.key.clone());
            app.open_spec(s);
        }
        keep
    }
}

pub struct CryptDialog {
    encrypted: bool,
    mode: u8,
    key: KeySpec,
    again: String,
}
impl CryptDialog {
    pub fn new(encrypted: bool) -> Self {
        CryptDialog { encrypted, mode: u8::from(encrypted) * 2, key: KeySpec::default(), again: String::new() }
    }
}
impl Dialog for CryptDialog {
    fn show(&mut self, ctx: &Context, app: &mut App) -> bool {
        let mut go = false;
        let keep = modal(ctx, tr("Chiffrement (SQLCipher, AES-256)"), 500.0, |ui| {
            ui.radio_value(&mut self.mode, 0, if self.encrypted { tr("Créer une copie chiffrée avec une autre clé") } else { tr("Créer une copie chiffrée") });
            if self.encrypted {
                ui.radio_value(&mut self.mode, 1, tr("Créer une copie en clair"));
                ui.radio_value(&mut self.mode, 2, tr("Changer la clé de la base ouverte"));
            }
            ui.add_space(6.0);
            let mut ok = true;
            if self.mode != 1 {
                key_form(ui, &mut self.key, &mut false);
                ui.horizontal(|ui| {
                    ui.label("Confirmation");
                    ui.add(TextEdit::singleline(&mut self.again).password(true).desired_width(280.0));
                });
                ok = !self.key.key.is_empty() && self.key.key == self.again;
                ui.colored_label(theme::warn(), tr("Sans cette clé, les données sont définitivement illisibles."));
            }
            let (a, b) = buttons(ui, tr("Continuer"), ok);
            go = a;
            !a && !b
        });
        if go {
            app.encrypt((self.mode != 1).then(|| self.key.clone()), self.mode == 2);
        }
        keep
    }
}

pub struct AttachDialog {
    path: PathBuf,
    name: String,
    key: Option<KeySpec>,
}
impl AttachDialog {
    pub fn new(path: PathBuf) -> Self {
        let name: String = path.file_stem().unwrap_or_default().to_string_lossy().chars().map(|c| if c.is_alphanumeric() { c } else { '_' }).collect();
        AttachDialog { key: (sniff(&path) == Some(false)).then(KeySpec::default), path, name }
    }
}
impl Dialog for AttachDialog {
    fn show(&mut self, ctx: &Context, app: &mut App) -> bool {
        let mut go = false;
        let keep = modal(ctx, tr("Attacher une base"), 460.0, |ui| {
            ui.weak(self.path.display().to_string());
            ui.horizontal(|ui| {
                ui.label(tr("Nom dans les requêtes"));
                ui.text_edit_singleline(&mut self.name);
            });
            if let Some(k) = &mut self.key {
                key_form(ui, k, &mut go);
            }
            let (a, b) = buttons(ui, tr("Attacher"), !self.name.trim().is_empty());
            go |= a;
            !go && !b
        });
        if go {
            app.attach(Attached { path: self.path.to_string_lossy().into(), name: self.name.trim().into(), key: self.key.clone() });
        }
        keep
    }
}

const TYPES: [&str; 7] = ["INTEGER", "TEXT", "REAL", "BLOB", "NUMERIC", "ANY", ""];

pub struct TableDialog {
    old: Option<(Table, TableDef)>,
    def: TableDef,
    db: String,
    dbs: Vec<String>,
    sel: usize,
    constraints: String,
    confirm: bool,
}
impl TableDialog {
    pub fn create(s: &Schema) -> Self {
        let id = ColDef { name: "id".into(), ty: "INTEGER".into(), pk: true, ..Default::default() };
        TableDialog {
            old: None,
            def: TableDef { columns: vec![id], ..Default::default() },
            db: "main".into(),
            dbs: s.databases.iter().map(|d| d.0.clone()).filter(|d| d != "temp").collect(),
            sel: 0,
            constraints: String::new(),
            confirm: false,
        }
    }
    pub fn edit(t: &Table) -> Res<Self> {
        let mut old = TableDef::parse(&t.sql)?;
        old.name = t.name.clone();
        Ok(TableDialog { def: old.clone(), constraints: old.constraints.join(",\n"), old: Some((t.clone(), old)), db: t.db.clone(), dbs: vec![], sel: 0, confirm: false })
    }
    fn apply(&mut self, app: &mut App) {
        let Some((t, old)) = self.old.clone() else {
            return app.ddl(tr("Création de la table"), self.def.to_sql(Some(&self.db), &self.def.name));
        };
        let new = self.def.clone();
        match ddl::plan(&t, &old, &new) {
            Plan::Nothing => {}
            Plan::Alter(v) => app.ddl(tr("Modification de la table"), v.join(";\n")),
            Plan::Rebuild => {
                let Some(db) = &app.db else { return };
                let s = db.schema.clone();
                db.engine.quiesce();
                let log = trf!("-- table reconstruite\n{}", "-- table rebuilt\n{}", new.to_sql(Some(&t.db), &new.name));
                let job = db.engine.main(tr("Reconstruction de la table"), move |c, x| ddl::rebuild(c, x, &s, &t, &new));
                app.sh.then(job, move |app, r| match r {
                    Ok(lost) => {
                        app.sh.log(log);
                        if lost.is_empty() {
                            app.sh.ok(tr("Table modifiée, à enregistrer"));
                        } else {
                            app.sh.open(Message { title: tr("Table modifiée, avec des remarques").into(), text: lost.join("\n\n") });
                        }
                        app.reload(true);
                    }
                    Err(e) => app.sh.err(e.0),
                });
            }
        }
    }
}
fn split_constraints(s: &str) -> Vec<String> {
    let (mut v, mut depth, mut from) = (vec![], 0, 0);
    for (t, r) in crate::db::sql::tokenize(s) {
        if t == crate::db::sql::Tok::Op {
            match &s[r.clone()] {
                "(" => depth += 1,
                ")" => depth -= 1,
                "," if depth == 0 => {
                    v.push(s[from..r.start].trim().to_string());
                    from = r.end;
                }
                _ => {}
            }
        }
    }
    v.push(s[from..].trim().to_string());
    v.retain(|x| !x.is_empty());
    v
}
impl Dialog for TableDialog {
    fn show(&mut self, ctx: &Context, app: &mut App) -> bool {
        let mut go = false;
        let title = self.old.as_ref().map_or(tr("Créer une table").into(), |t| trf!("Modifier la table {}", "Edit table {}", t.0.name));
        let schema = app.db.as_ref().map(|d| d.schema.clone()).unwrap_or_default();
        let keep = modal(ctx, &title, 1060.0, |ui| {
            let d = &mut self.def;
            ui.horizontal(|ui| {
                ui.label(tr("Nom"));
                let r = ui.add(TextEdit::singleline(&mut d.name).desired_width(240.0));
                if self.old.is_none() && d.name.is_empty() && ui.memory(|m| m.focused().is_none()) {
                    r.request_focus();
                }
                if self.dbs.len() > 1 {
                    ComboBox::from_id_salt("dans").selected_text(&self.db).show_ui(ui, |ui| {
                        for x in &self.dbs {
                            ui.selectable_value(&mut self.db, x.clone(), x);
                        }
                    });
                }
                ui.checkbox(&mut d.without_rowid, "WITHOUT ROWID").on_hover_text(tr("Range les lignes selon la clé primaire"));
                ui.checkbox(&mut d.strict, "STRICT").on_hover_text(tr("Fait respecter les types déclarés"));
            });
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                if ui.button(tr("Ajouter une colonne")).clicked() {
                    d.columns.push(ColDef { name: trf!("colonne{}", "column{}", d.columns.len() + 1), ty: "TEXT".into(), ..Default::default() });
                    self.sel = d.columns.len() - 1;
                }
                let n = d.columns.len();
                if ui.add_enabled(n > 1, Button::new(tr("Retirer"))).clicked() {
                    d.columns.remove(self.sel);
                    self.sel = self.sel.min(n - 2);
                }
                if ui.add_enabled(self.sel > 0, Button::new(tr("Monter"))).clicked() {
                    d.columns.swap(self.sel, self.sel - 1);
                    self.sel -= 1;
                }
                if ui.add_enabled(self.sel + 1 < n, Button::new(tr("Descendre"))).clicked() {
                    d.columns.swap(self.sel, self.sel + 1);
                    self.sel += 1;
                }
            });
            ScrollArea::both().max_height(270.0).auto_shrink([false, true]).show(ui, |ui| {
                Grid::new("champs").striped(true).spacing([8.0, 5.0]).show(ui, |ui| {
                    for h in ["", tr("Nom"), "Type", "PK", "Auto", "NOT NULL", "Unique", tr("Par défaut"), "CHECK", tr("Référence"), "Collation"] {
                        ui.strong(h);
                    }
                    ui.end_row();
                    for (i, c) in d.columns.iter_mut().enumerate() {
                        ui.push_id(i, |ui| {
                            if ui.selectable_label(self.sel == i, format!("{}", i + 1)).clicked() {
                                self.sel = i;
                            }
                        });
                        field(ui, &mut c.name, 140.0, "");
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 2.0;
                            field(ui, &mut c.ty, 84.0, "");
                            ui.menu_button(Icon::Chevron.sized(11.0, None), |ui| {
                                for t in TYPES {
                                    if ui.button(if t.is_empty() { tr("(sans type)") } else { t }).clicked() {
                                        c.ty = t.into();
                                    }
                                }
                            });
                        });
                        ui.checkbox(&mut c.pk, "");
                        ui.add_enabled_ui(c.pk && c.ty.eq_ignore_ascii_case("INTEGER"), |ui| ui.checkbox(&mut c.autoinc, "")).response.on_hover_text("AUTOINCREMENT");
                        ui.checkbox(&mut c.notnull, "");
                        ui.checkbox(&mut c.unique, "");
                        for (v, w, h) in [(&mut c.default, 90.0, tr("0, 'texte'")), (&mut c.check, 90.0, "x > 0")] {
                            field(ui, v, w, h);
                        }
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 2.0;
                            field(ui, &mut c.references, 150.0, tr("table(colonne)"));
                            ui.menu_button(Icon::Chevron.sized(11.0, None), |ui| {
                                ScrollArea::vertical().max_height(260.0).show(ui, |ui| {
                                    for t in schema.tables.iter().filter(|t| t.kind == Kind::Table && t.db == self.db && !t.name.starts_with("sqlite_")) {
                                        let pk = t.pk_cols().first().map(|&i| t.columns[i].name.clone());
                                        let r = pk.map_or(ident(&t.name), |p| format!("{}({})", ident(&t.name), ident(&p)));
                                        if ui.button(&r).clicked() {
                                            c.references = r;
                                        }
                                    }
                                });
                            });
                        });
                        field(ui, &mut c.collate, 74.0, "NOCASE");
                        ui.end_row();
                    }
                });
            });
            ui.collapsing(tr("Contraintes de table"), |ui| {
                ui.add(TextEdit::multiline(&mut self.constraints).code_editor().desired_rows(2).desired_width(f32::INFINITY).hint_text("UNIQUE(a, b), FOREIGN KEY(x, y) REFERENCES t(x, y)"));
            });
            d.constraints = split_constraints(&self.constraints);
            let err = d.validate().err();
            ui.collapsing(tr("Aperçu du SQL"), |ui| {
                ScrollArea::vertical().max_height(130.0).show(ui, |ui| ui.add(Label::new(super::sqltab::highlight(ui, &d.to_sql(Some(&self.db), &d.name))).selectable(true)));
            });
            let mut change = true;
            if let Some((t, old)) = &self.old {
                match ddl::plan(t, old, d) {
                    Plan::Nothing => {
                        ui.weak(tr("Aucun changement"));
                        change = false;
                    }
                    Plan::Alter(_) => {
                        ui.colored_label(theme::ok(), tr("Modification immédiate, quelle que soit la taille de la table."));
                    }
                    Plan::Rebuild => {
                        ui.colored_label(theme::warn(), tr("Cette modification recopie toute la table : sur une grosse table, prévoyez du temps et de l'espace disque."));
                        let gone: Vec<_> = old.columns.iter().filter(|c| !d.columns.iter().any(|n| n.orig.as_ref() == Some(&c.name))).map(|c| c.name.as_str()).collect();
                        if !gone.is_empty() {
                            ui.checkbox(&mut self.confirm, trf!("Supprimer les données de : {}", "Delete the data of: {}", gone.join(", ")));
                            change = self.confirm;
                        }
                    }
                }
            }
            if let Some(e) = &err {
                ui.colored_label(theme::bad(), &e.0);
            }
            let (a, b) = buttons(ui, if self.old.is_some() { tr("Modifier") } else { tr("Créer") }, err.is_none() && change);
            go = a;
            !a && !b
        });
        if go {
            self.apply(app);
        }
        keep
    }
}

pub struct IndexDialog {
    schema: Arc<Schema>,
    table: Option<(String, String)>,
    name: String,
    named: bool,
    unique: bool,
    cols: Vec<(String, bool)>,
    filter: String,
    expr: String,
}
impl IndexDialog {
    pub fn new(s: &Arc<Schema>, table: Option<(String, String)>, cols: Vec<String>) -> Self {
        IndexDialog { schema: s.clone(), table, name: String::new(), named: false, unique: false, cols: cols.into_iter().map(|c| (ident(&c), false)).collect(), filter: String::new(), expr: String::new() }
    }
    fn sql(&self) -> String {
        let (d, t) = self.table.clone().unwrap_or_default();
        let c: Vec<String> = self.cols.iter().map(|(c, d)| format!("{c}{}", if *d { " DESC" } else { "" })).collect();
        let w = if self.filter.trim().is_empty() { String::new() } else { format!(" WHERE {}", self.filter.trim()) };
        format!("CREATE {}INDEX {}.{} ON {} ({}){w}", if self.unique { "UNIQUE " } else { "" }, ident(&d), ident(self.name.trim()), ident(&t), c.join(", "))
    }
}
impl Dialog for IndexDialog {
    fn show(&mut self, ctx: &Context, app: &mut App) -> bool {
        let mut go = false;
        let keep = modal(ctx, tr("Créer un index"), 560.0, |ui| {
            let s = self.schema.clone();
            ui.horizontal(|ui| {
                ui.label("Table");
                if let Some(t) = table_combo(ui, "index", &s, &self.table, 220.0) {
                    self.table = Some(t);
                    self.cols.clear();
                }
                ui.checkbox(&mut self.unique, "Unique");
            });
            if let Some(t) = self.table.as_ref().and_then(|(d, n)| s.table(d, n)) {
                ui.label(tr("Colonnes, dans l'ordre de l'index"));
                let mut rm = None;
                for (i, c) in self.cols.iter_mut().enumerate() {
                    ui.horizontal(|ui| {
                        ui.monospace(format!("{}. {}", i + 1, c.0));
                        ui.checkbox(&mut c.1, tr("décroissant"));
                        if ui.small_button(tr("Retirer")).clicked() {
                            rm = Some(i);
                        }
                    });
                }
                if let Some(i) = rm {
                    self.cols.remove(i);
                }
                ui.horizontal(|ui| {
                    ui.menu_button(icons::drop(tr("Ajouter une colonne")), |ui| {
                        ScrollArea::vertical().max_height(280.0).show(ui, |ui| {
                            for c in &t.columns {
                                let n = ident(&c.name);
                                if !self.cols.iter().any(|x| x.0 == n) && ui.button(&c.name).clicked() {
                                    self.cols.push((n, false));
                                }
                            }
                        });
                    });
                    ui.add(TextEdit::singleline(&mut self.expr).hint_text(tr("ou expression : lower(nom)")).desired_width(200.0));
                    if ui.add_enabled(!self.expr.trim().is_empty(), Button::new(tr("Ajouter"))).clicked() {
                        self.cols.push((std::mem::take(&mut self.expr).trim().into(), false));
                    }
                });
                if !self.named {
                    self.name = format!("idx_{}_{}", t.name, self.cols.iter().map(|c| c.0.trim_matches('"')).collect::<Vec<_>>().join("_"));
                }
            }
            ui.horizontal(|ui| {
                ui.label(tr("Nom"));
                self.named |= ui.add(TextEdit::singleline(&mut self.name).desired_width(320.0)).changed();
            });
            ui.horizontal(|ui| {
                ui.label(tr("Seulement si"));
                ui.add(TextEdit::singleline(&mut self.filter).hint_text(tr("condition facultative (index partiel)")).desired_width(320.0));
            });
            let ok = self.table.is_some() && !self.cols.is_empty() && !self.name.trim().is_empty();
            if ok {
                ui.add_space(4.0);
                ui.add(Label::new(super::sqltab::highlight(ui, &self.sql())).wrap());
            }
            let (a, b) = buttons(ui, tr("Créer"), ok);
            go = a;
            !a && !b
        });
        if go {
            app.ddl(tr("Création de l'index"), self.sql());
        }
        keep
    }
}

pub struct SqlObject {
    title: String,
    text: String,
    name: Option<String>,
    drop: Option<String>,
}
impl SqlObject {
    pub fn view(select: &str) -> Self {
        SqlObject { title: tr("Créer une vue").into(), text: select.into(), name: Some("nouvelle_vue".into()), drop: None }
    }
    pub fn trigger(table: Option<&str>) -> Self {
        let t = ident(table.unwrap_or("ma_table"));
        SqlObject { title: tr("Créer un déclencheur").into(), text: format!("CREATE TRIGGER nouveau_declencheur\nAFTER INSERT ON {t}\nFOR EACH ROW\nBEGIN\n  SELECT 1;\nEND"), name: None, drop: None }
    }
    pub fn edit(kw: &str, db: &str, name: &str, sql: &str) -> Self {
        let drop = format!("DROP {kw} {}.{}", crate::db::qid(db), crate::db::qid(name));
        let sql = if db == "main" { sql.to_string() } else { ddl::qualify(sql, db) };
        SqlObject { title: trf!("Modifier {name}", "Edit {name}"), text: sql, name: None, drop: Some(drop) }
    }
}
impl Dialog for SqlObject {
    fn show(&mut self, ctx: &Context, app: &mut App) -> bool {
        let mut go = false;
        let keep = modal(ctx, &self.title, 720.0, |ui| {
            if let Some(n) = &mut self.name {
                ui.horizontal(|ui| {
                    ui.label(tr("Nom"));
                    ui.text_edit_singleline(n);
                });
            }
            ScrollArea::vertical().max_height(360.0).show(ui, |ui| {
                let mut lay = |ui: &Ui, b: &dyn TextBuffer, w: f32| {
                    let mut j = super::sqltab::highlight(ui, b.as_str());
                    j.wrap.max_width = w;
                    ui.ctx().fonts_mut(|f| f.layout_job(j))
                };
                ui.add(TextEdit::multiline(&mut self.text).code_editor().desired_rows(12).desired_width(f32::INFINITY).layouter(&mut lay));
            });
            let ok = !self.text.trim().is_empty() && self.name.as_ref().is_none_or(|n| !n.trim().is_empty());
            let (a, b) = buttons(ui, if self.drop.is_some() { tr("Modifier") } else { tr("Créer") }, ok);
            go = a;
            !a && !b
        });
        if go {
            let body = self.text.trim().trim_end_matches(';');
            let sql = match &self.name {
                Some(n) => format!("CREATE VIEW {} AS\n{body}", ident(n.trim())),
                None => body.to_string(),
            };
            app.ddl(&self.title, self.drop.iter().cloned().chain([sql]).collect::<Vec<_>>().join(";\n"));
        }
        keep
    }
}

pub struct CsvDialog {
    path: PathBuf,
    opts: CsvOpts,
    preview: Res<(Vec<String>, Vec<Vec<String>>)>,
    types: Vec<&'static str>,
}
impl CsvDialog {
    pub fn target(&mut self, t: String) {
        self.opts.table = t;
    }
    pub fn new(path: PathBuf) -> Res<Self> {
        let mut opts = io::sniff_csv(&path)?;
        if opts.table.is_empty() {
            opts.table = path.file_stem().unwrap_or_default().to_string_lossy().into();
        }
        let mut d = CsvDialog { path, opts, preview: Err("".into()), types: vec![] };
        d.refresh();
        Ok(d)
    }
    fn refresh(&mut self) {
        self.preview = io::preview_csv(&self.path, &self.opts, 200);
        if let Ok((h, r)) = &self.preview {
            self.types = io::detect_types(r, h.len());
        }
    }
}
fn delimiter(ui: &mut Ui, d: &mut char) -> bool {
    let before = *d;
    let names = [(',', tr("Virgule")), (';', tr("Point-virgule")), ('\t', tr("Tabulation")), ('|', tr("Barre verticale")), (' ', tr("Espace"))];
    ComboBox::from_id_salt("sep").selected_text(names.iter().find(|n| n.0 == *d).map_or(d.to_string(), |n| n.1.into())).show_ui(ui, |ui| {
        for (c, l) in names {
            ui.selectable_value(d, c, l);
        }
    });
    before != *d
}
impl Dialog for CsvDialog {
    fn show(&mut self, ctx: &Context, app: &mut App) -> bool {
        let mut go = false;
        let mut dirty = false;
        let exists = app.db.as_ref().is_some_and(|d| d.schema.table("main", &self.opts.table).is_some());
        let keep = modal(ctx, tr("Importer un fichier texte"), 860.0, |ui| {
            let o = &mut self.opts;
            ui.weak(format!("{} · {}", self.path.display(), crate::db::human(std::fs::metadata(&self.path).map_or(0, |m| m.len()))));
            Grid::new("csv").num_columns(4).spacing([14.0, 7.0]).show(ui, |ui| {
                ui.label("Table");
                ui.text_edit_singleline(&mut o.table);
                ui.label(tr("Séparateur"));
                dirty |= delimiter(ui, &mut o.delimiter);
                ui.end_row();
                ui.label(tr("Encodage"));
                ComboBox::from_id_salt("enc").selected_text(&o.encoding).show_ui(ui, |ui| {
                    for e in ENCODINGS {
                        dirty |= ui.selectable_value(&mut o.encoding, e.to_string(), *e).changed();
                    }
                });
                ui.label(tr("Guillemet"));
                ComboBox::from_id_salt("quote").selected_text(o.quote.to_string()).show_ui(ui, |ui| {
                    for c in ['"', '\''] {
                        dirty |= ui.selectable_value(&mut o.quote, c, c.to_string()).changed();
                    }
                });
                ui.end_row();
                ui.label(tr("En cas de doublon"));
                ComboBox::from_id_salt("conf").selected_text([tr("Tout annuler"), tr("Ignorer la ligne"), tr("Remplacer")][o.conflict as usize]).show_ui(ui, |ui| {
                    ui.selectable_value(&mut o.conflict, OnConflict::Abort, tr("Tout annuler"));
                    ui.selectable_value(&mut o.conflict, OnConflict::Ignore, tr("Ignorer la ligne"));
                    ui.selectable_value(&mut o.conflict, OnConflict::Replace, tr("Remplacer"));
                });
                ui.end_row();
            });
            ui.horizontal_wrapped(|ui| {
                dirty |= ui.checkbox(&mut o.header, tr("Première ligne = noms des colonnes")).changed();
                dirty |= ui.checkbox(&mut o.trim, tr("Retirer les espaces autour")).changed();
                ui.checkbox(&mut o.empty_null, tr("Champ vide = NULL"));
                ui.add_enabled(!exists, Checkbox::new(&mut o.detect, tr("Déduire les types")));
            });
            if exists {
                ui.colored_label(theme::warn(), tr("Cette table existe : les lignes y seront ajoutées."));
            }
            ui.add_space(4.0);
            match &self.preview {
                Err(e) => {
                    ui.colored_label(theme::bad(), &e.0);
                }
                Ok((h, rows)) => {
                    ScrollArea::both().max_height(260.0).auto_shrink([false, true]).show(ui, |ui| {
                        Grid::new("apercu").striped(true).spacing([16.0, 3.0]).show(ui, |ui| {
                            for (i, c) in h.iter().enumerate().take(60) {
                                ui.vertical(|ui| {
                                    ui.style_mut().wrap_mode = Some(TextWrapMode::Extend);
                                    ui.strong(c);
                                    ui.small(if self.opts.detect { self.types.get(i).copied().unwrap_or("") } else { "" });
                                });
                            }
                            ui.end_row();
                            for r in rows.iter().take(30) {
                                for c in r.iter().take(60) {
                                    ui.label(c.chars().take(40).collect::<String>());
                                }
                                ui.end_row();
                            }
                        });
                    });
                }
            }
            let (a, b) = buttons(ui, tr("Importer"), self.preview.is_ok() && !self.opts.table.trim().is_empty());
            go = a;
            !a && !b
        });
        if dirty {
            self.refresh();
        }
        if go {
            let (p, o) = (self.path.clone(), self.opts.clone());
            let (t, name) = (o.table.clone(), trf!("-- import de {} dans {}", "-- import of {} into {}", p.display(), o.table));
            app.write(tr("Import CSV"), Some(name), move |c, x| io::import_csv(c, x, &p, &o), move |app, n| {
                app.sh.ok(trf!("{} dans « {t} », à enregistrer", "{} into “{t}”, not saved yet", count(n, tr("ligne importée"))));
                app.reload(true);
            });
        }
        keep
    }
}

enum What {
    Tables(Arc<Schema>, Vec<(Table, bool)>),
    Query(String, u64),
    Spool(Arc<Spool>),
}
pub struct ExportDialog {
    what: What,
    opts: ExportOpts,
    filter: String,
}
impl ExportDialog {
    pub fn tables(s: &Arc<Schema>, preset: Vec<Table>) -> Self {
        let v = s.tables.iter().filter(|t| t.kind != Kind::Shadow && !t.name.starts_with("sqlite_")).map(|t| (t.clone(), preset.iter().any(|p| p.name == t.name && p.db == t.db))).collect();
        ExportDialog { what: What::Tables(s.clone(), v), opts: Default::default(), filter: String::new() }
    }
    pub fn query(table: &str, sql: String, total: u64) -> Self {
        ExportDialog { what: What::Query(sql, total), opts: ExportOpts { table: table.into(), ..Default::default() }, filter: String::new() }
    }
    pub fn spool(s: Arc<Spool>) -> Self {
        ExportDialog { what: What::Spool(s), opts: ExportOpts { table: "resultat".into(), ..Default::default() }, filter: String::new() }
    }
    fn run(&mut self, app: &mut App) {
        let Some(db) = &app.db else { return };
        let o = self.opts.clone();
        let save = |name: &str| rfd::FileDialog::new().set_title(tr("Exporter")).set_file_name(format!("{name}.{}", o.format.ext())).add_filter(o.format.label(), &[o.format.ext()]).save_file();
        let done = |app: &mut App, r: Res<(u64, Option<String>)>| match r {
            Ok((n, w)) => {
                app.sh.ok(count(n, tr("ligne exportée")));
                if let Some(w) = w {
                    app.sh.open(Message { title: tr("Export incomplet").into(), text: w });
                }
            }
            Err(e) => app.sh.err(e.0),
        };
        match &self.what {
            What::Spool(s) => {
                let Some(p) = save("resultat") else { return };
                let s = s.clone();
                let job = crate::db::engine::background("Export", move |x| io::export_spool(x, &s, &p, o));
                app.sh.then(job, done);
            }
            What::Query(q, n) => {
                let Some(p) = save(&o.table) else { return };
                let (q, n) = (q.clone(), *n);
                let pool = db.engine.parallel();
                let job = db.engine.read("Export", move |c, x| io::export_query(c, x, &q, &p, o, n, pool.as_deref()));
                app.sh.then(job, done);
            }
            What::Tables(s, v) => {
                let v: Vec<Table> = v.iter().filter(|t| t.1).map(|t| t.0.clone()).collect();
                let targets: Vec<(Table, PathBuf)> = if let [t] = &v[..] {
                    let Some(p) = save(&t.name) else { return };
                    vec![(t.clone(), p)]
                } else {
                    let Some(dir) = rfd::FileDialog::new().set_title(tr("Dossier de destination")).pick_folder() else { return };
                    v.into_iter()
                        .map(|t| {
                            let n: String = t.name.chars().map(|c| if "\\/:*?\"<>|".contains(c) { '_' } else { c }).collect();
                            let n = if t.db == "main" { n } else { format!("{}_{n}", t.db) };
                            let p = dir.join(format!("{n}.{}", o.format.ext()));
                            (t, p)
                        })
                        .collect()
                };
                if let Some((_, p)) = targets.iter().find(|t| targets.len() > 1 && t.1.exists()) {
                    return app.sh.err(trf!("Le fichier existe déjà : {}", "The file already exists: {}", p.display()));
                }
                let est = s.estimates.clone();
                let pool = db.engine.parallel();
                let job = db.engine.read("Export", move |c, x| {
                    let (mut n, mut w) = (0, vec![]);
                    for (t, p) in &targets {
                        x.msg(&t.name);
                        let cols: Vec<usize> = (0..t.columns.len()).collect();
                        let q = crate::db::view::Query::default().select(t, &cols);
                        let total = est.get(&(t.db.clone(), t.name.clone())).copied().unwrap_or(0);
                        let (k, m) = io::export_query(c, x, &q, p, ExportOpts { table: t.name.clone(), ..o.clone() }, total, pool.as_deref())?;
                        n += k;
                        w.extend(m.map(|m| format!("{} : {m}", t.name)));
                    }
                    Ok((n, (!w.is_empty()).then(|| w.join("\n"))))
                });
                app.sh.then(job, done);
            }
        }
    }
}
impl Dialog for ExportDialog {
    fn show(&mut self, ctx: &Context, app: &mut App) -> bool {
        let mut go = false;
        let keep = modal(ctx, tr("Exporter"), 560.0, |ui| {
            if let What::Tables(_, v) = &mut self.what {
                ui.horizontal(|ui| {
                    ui.add(TextEdit::singleline(&mut self.filter).hint_text(tr("Filtrer")).desired_width(180.0));
                    let low = self.filter.to_lowercase();
                    for (l, on) in [(tr("Tout cocher"), true), (tr("Tout décocher"), false)] {
                        if ui.small_button(l).clicked() {
                            v.iter_mut().filter(|t| t.0.name.to_lowercase().contains(&low)).for_each(|t| t.1 = on);
                        }
                    }
                });
                let low = self.filter.to_lowercase();
                let ix: Vec<usize> = (0..v.len()).filter(|&i| v[i].0.name.to_lowercase().contains(&low)).collect();
                let h = ui.spacing().interact_size.y;
                ScrollArea::vertical().max_height(220.0).auto_shrink([false, true]).show_rows(ui, h, ix.len(), |ui, r| {
                    for &i in &ix[r] {
                        let n = v[i].0.name.clone();
                        ui.checkbox(&mut v[i].1, n);
                    }
                });
                ui.separator();
            }
            let o = &mut self.opts;
            ui.horizontal_wrapped(|ui| {
                for f in Format::ALL {
                    ui.selectable_value(&mut o.format, f, f.label());
                }
            });
            ui.add_space(4.0);
            match o.format {
                Format::Csv => {
                    ui.horizontal(|ui| {
                        ui.label(tr("Séparateur"));
                        delimiter(ui, &mut o.delimiter);
                        ui.label(tr("Valeur NULL"));
                        ui.add(TextEdit::singleline(&mut o.null).desired_width(70.0));
                    });
                    ui.horizontal(|ui| {
                        ui.checkbox(&mut o.header, tr("En-têtes"));
                        ui.checkbox(&mut o.bom, tr("Compatible Excel (BOM)"));
                        ui.checkbox(&mut o.crlf, tr("Fins de ligne Windows"));
                    });
                    ui.checkbox(&mut o.tame, tr("Neutraliser les formules")).on_hover_text(tr("Ajoute une apostrophe devant les textes commençant par = + - ou @, qu'Excel exécuterait. À cocher si les données viennent d'un inconnu."));
                }
                Format::Json => {
                    ui.checkbox(&mut o.pretty, tr("Indenter"));
                }
                Format::Sql => {
                    ui.weak(tr("Instructions INSERT, sans la structure. Pour une base entière : Fichier ▸ Exporter ▸ Base entière en SQL."));
                }
                Format::Xlsx => {
                    ui.weak(tr("Excel accepte 1 048 575 lignes par feuille ; au-delà, l'export est tronqué et vous en êtes averti."));
                }
                _ => {}
            }
            let ok = match &self.what {
                What::Tables(_, v) => v.iter().any(|t| t.1),
                _ => true,
            };
            let (a, b) = buttons(ui, tr("Exporter…"), ok);
            go = a;
            !a && !b
        });
        if go {
            self.run(app);
        }
        keep
    }
}

pub struct DumpDialog {
    schema: Arc<Schema>,
    db: String,
    opts: DumpOpts,
}
impl DumpDialog {
    pub fn new(s: &Arc<Schema>) -> Self {
        DumpDialog { schema: s.clone(), db: "main".into(), opts: DumpOpts { schema: true, data: true, if_not_exists: false, tables: vec![] } }
    }
}
impl Dialog for DumpDialog {
    fn show(&mut self, ctx: &Context, app: &mut App) -> bool {
        let mut go = false;
        let keep = modal(ctx, tr("Exporter la base en SQL"), 460.0, |ui| {
            if self.schema.databases.len() > 1 {
                ComboBox::from_id_salt("dump").selected_text(&self.db).show_ui(ui, |ui| {
                    for (d, _) in &self.schema.databases {
                        ui.selectable_value(&mut self.db, d.clone(), d);
                    }
                });
            }
            ui.checkbox(&mut self.opts.schema, "Structure");
            ui.checkbox(&mut self.opts.data, tr("Données"));
            ui.checkbox(&mut self.opts.if_not_exists, tr("Ajouter IF NOT EXISTS"));
            ui.collapsing(tr("Se limiter à certaines tables"), |ui| {
                ScrollArea::vertical().max_height(220.0).show(ui, |ui| {
                    for t in self.schema.tables.iter().filter(|t| t.db == self.db && t.kind == Kind::Table && !t.name.starts_with("sqlite_")) {
                        let mut on = self.opts.tables.contains(&t.name);
                        if ui.checkbox(&mut on, &t.name).changed() {
                            if on { self.opts.tables.push(t.name.clone()) } else { self.opts.tables.retain(|x| *x != t.name) }
                        }
                    }
                });
            });
            let (a, b) = buttons(ui, tr("Exporter…"), self.opts.schema || self.opts.data);
            go = a;
            !a && !b
        });
        if go {
            if let (Some(db), Some(p)) = (&app.db, rfd::FileDialog::new().set_file_name("export.sql").add_filter("SQL", &["sql"]).save_file()) {
                let (s, d) = (self.schema.clone(), self.db.clone());
                let o = DumpOpts { tables: self.opts.tables.clone(), ..self.opts };
                let pool = db.engine.parallel();
                let job = db.engine.read(tr("Export SQL"), move |c, x| io::dump(c, x, &s, &d, &p, &o, pool.as_deref()));
                app.sh.then(job, |app, r| match r {
                    Ok(n) => app.sh.ok(trf!("Base exportée ({})", "Database exported ({})", count(n, tr("ligne")))),
                    Err(e) => app.sh.err(e.0),
                });
            }
        }
        keep
    }
}

pub struct FormatDialog {
    col: usize,
    text: String,
    error: Option<String>,
    job: Option<crate::db::engine::Job<Vec<Vec<Option<String>>>>>,
}
impl FormatDialog {
    pub fn new(col: usize, name: &str, old: Option<&String>) -> Self {
        FormatDialog { col, text: old.cloned().unwrap_or_else(|| crate::db::qid(name)), error: None, job: None }
    }
}
impl Dialog for FormatDialog {
    fn show(&mut self, ctx: &Context, app: &mut App) -> bool {
        let Some(db) = &mut app.db else { return false };
        let Some(v) = &db.browse.view else { return false };
        let (t, rows) = (v.table.clone(), v.row(db.browse.grid.top as u64).into_iter().collect::<Vec<_>>());
        if let Some(r) = self.job.as_ref().and_then(crate::db::engine::Job::poll) {
            self.job = None;
            match r {
                Ok(_) => {
                    db.browse.set_expr(self.col, Some(self.text.trim().into()));
                    return false;
                }
                Err(e) => self.error = Some(e.0),
            }
        }
        let mut go = false;
        let keep = modal(ctx, tr("Format d'affichage SQL"), 560.0, |ui| {
            ui.label(tr("Expression calculée pour chaque ligne affichée. Les données, les filtres et les exports ne changent pas."));
            ui.add_space(4.0);
            ui.add(TextEdit::multiline(&mut self.text).code_editor().desired_rows(3).desired_width(f32::INFINITY));
            ui.weak(tr("Exemples :"));
            let n = t.columns.get(self.col).map(|c| crate::db::qid(&c.name)).unwrap_or_default();
            for e in [format!("printf('%.2f €', {n})"), format!("upper({n})"), format!("strftime('%d/%m/%Y', {n})"), format!("substr({n}, 1, 20)")] {
                if ui.add(Button::selectable(false, RichText::new(&e).monospace())).clicked() {
                    self.text = e;
                }
            }
            if let Some(e) = &self.error {
                ui.colored_label(theme::bad(), e);
            }
            let (a, b) = buttons(ui, tr("Appliquer"), self.job.is_none() && !self.text.trim().is_empty());
            go = a;
            !b
        });
        if go {
            let e = vec![self.text.trim().to_string()];
            self.error = None;
            self.job = Some(db.engine.read_quiet(move |c, _| crate::db::view::eval_formats(c, &t, &e, &rows)));
        }
        keep
    }
}

pub struct RulesDialog;
impl Dialog for RulesDialog {
    fn show(&mut self, ctx: &Context, app: &mut App) -> bool {
        let Some(db) = &mut app.db else { return false };
        let Some(t) = db.browse.view.as_ref().map(|v| v.table.clone()) else { return false };
        let rules = &mut db.browse.rules;
        modal(ctx, tr("Mise en forme conditionnelle"), 560.0, |ui| {
            ui.weak(tr("Condition : >100, =oui, NULL, NOT NULL, ou un texte contenu. La première règle vérifiée s'applique."));
            let mut rm = None;
            for (i, r) in rules.iter_mut().enumerate() {
                ui.horizontal(|ui| {
                    ComboBox::from_id_salt(("regle", i)).selected_text(t.columns.get(r.col).map_or("", |c| &c.name)).show_ui(ui, |ui| {
                        for (k, c) in t.columns.iter().enumerate() {
                            ui.selectable_value(&mut r.col, k, &c.name);
                        }
                    });
                    ui.add(TextEdit::singleline(&mut r.cond).hint_text("condition").desired_width(170.0));
                    ui.color_edit_button_srgba(&mut r.color);
                    if ui.small_button(tr("Retirer")).clicked() {
                        rm = Some(i);
                    }
                });
            }
            if let Some(i) = rm {
                rules.remove(i);
            }
            ui.horizontal(|ui| {
                if ui.button(tr("Ajouter une règle")).clicked() {
                    let col = db.browse.grid.col().unwrap_or(0);
                    rules.push(Rule { col, cond: String::new(), color: theme::MARKS[rules.len() % 4] });
                }
                !ui.button(tr("Fermer")).clicked()
            })
            .inner
        })
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn contraintes() {
        assert_eq!(super::split_constraints("UNIQUE(a, b), CHECK(x IN ('a,b', 2)),"), ["UNIQUE(a, b)", "CHECK(x IN ('a,b', 2))"]);
        assert!(super::split_constraints("  ").is_empty());
    }
}
