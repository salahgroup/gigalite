use crate::lang::{tr, trf};
use super::{Db, Sh, theme};
use egui::*;
use std::collections::HashMap;

enum K {
    Bool,
    Choice(&'static [(&'static str, &'static str)]),
    Num,
}
struct P {
    name: &'static str,
    kind: K,
    file: bool,
    vacuum: bool,
    help: &'static str,
}
const fn p(name: &'static str, kind: K, file: bool, vacuum: bool, help: &'static str) -> P {
    P { name, kind, file, vacuum, help }
}
static LIST: &[P] = &[
    p("journal_mode", K::Choice(&[("delete", "DELETE"), ("truncate", "TRUNCATE"), ("persist", "PERSIST"), ("wal", "WAL"), ("memory", "MEMORY"), ("off", "OFF")]), true, false, "WAL permet de lire pendant une écriture ; c'est le meilleur choix pour une grosse base locale."),
    p("synchronous", K::Choice(&[("0", "OFF"), ("1", "NORMAL"), ("2", "FULL"), ("3", "EXTRA")]), false, false, "Niveau de sûreté des écritures. OFF est rapide mais risqué en cas de coupure."),
    p("foreign_keys", K::Bool, false, false, "Fait respecter les clés étrangères."),
    p("cache_size", K::Num, false, false, "Cache en pages, ou en Kio si négatif."),
    p("mmap_size", K::Num, false, false, "Octets du fichier lus par projection mémoire."),
    p("temp_store", K::Choice(&[("0", "Par défaut"), ("1", "Fichier"), ("2", "Mémoire")]), false, false, "Emplacement des tris et tables temporaires. « Mémoire » peut saturer la RAM sur une très grosse base."),
    p("page_size", K::Choice(&[("512", "512"), ("1024", "1024"), ("2048", "2048"), ("4096", "4096"), ("8192", "8192"), ("16384", "16384"), ("32768", "32768"), ("65536", "65536")]), true, true, "Taille des pages du fichier. Non modifiable en mode WAL."),
    p("auto_vacuum", K::Choice(&[("0", "Aucun"), ("1", "Complet"), ("2", "Incrémental")]), true, true, "Récupération automatique de l'espace libéré."),
    p("wal_autocheckpoint", K::Num, false, false, "Pages écrites avant un point de contrôle automatique."),
    p("journal_size_limit", K::Num, false, false, "Taille maximale conservée du journal, en octets (-1 : illimitée)."),
    p("automatic_index", K::Bool, false, false, "Autorise les index temporaires pendant une requête."),
    p("recursive_triggers", K::Bool, false, false, "Autorise un déclencheur à s'activer lui-même."),
    p("ignore_check_constraints", K::Bool, false, false, "Désactive les contraintes CHECK."),
    p("defer_foreign_keys", K::Bool, false, false, "Vérifie les clés étrangères seulement à l'enregistrement."),
    p("secure_delete", K::Choice(&[("0", "Non"), ("1", "Oui"), ("2", "Rapide")]), false, false, "Écrase les données supprimées par des zéros."),
    p("max_page_count", K::Num, false, false, "Taille maximale du fichier, en pages."),
    p("user_version", K::Num, true, false, "Numéro de version libre, utilisé par les applications."),
    p("application_id", K::Num, true, false, "Identifiant de format de fichier."),
    p("query_only", K::Bool, false, false, "Interdit toute écriture sur la connexion."),
];
const INFO: &[&str] = &["encoding", "page_count", "freelist_count", "schema_version", "data_version", "compile_options"];

#[derive(Default)]
pub struct PragmaUi {
    pub loaded: bool,
    values: HashMap<&'static str, String>,
    edit: HashMap<&'static str, String>,
}

pub fn ui(ui: &mut Ui, db: &mut Db, sh: &mut Sh) {
    let st = &mut db.pragmas;
    if !st.loaded {
        st.loaded = true;
        let job = db.engine.main("", |c, _| {
            let get = |n: &str| -> String {
                let Ok(mut q) = c.prepare(&format!("PRAGMA {n}")) else { return String::new() };
                let Ok(rows) = q.query_map([], |r| Ok(crate::db::display(r.get_ref(0)?).into_owned())) else { return String::new() };
                rows.flatten().collect::<Vec<_>>().join("\n")
            };
            Ok(LIST.iter().map(|p| p.name).chain(INFO.iter().copied()).map(|n| (n, get(n))).collect::<HashMap<_, _>>())
        });
        sh.then(job, |app, r| {
            if let (Some(db), Ok(v)) = (&mut app.db, r) {
                db.pragmas.edit = v.clone();
                db.pragmas.values = v;
            }
        });
    }
    if st.values.is_empty() {
        ui.spinner();
        return;
    }
    let ro = db.engine.spec().readonly;
    let mut changes: Vec<&P> = LIST.iter().filter(|p| st.edit.get(p.name) != st.values.get(p.name)).collect();
    ui.horizontal(|ui| {
        if ui.add_enabled(!changes.is_empty(), Button::new(tr("Appliquer"))).clicked() {
            if db.engine.dirty() {
                sh.err(tr("Enregistrez ou annulez d'abord les modifications en attente"));
            } else {
                changes.sort_by_key(|p| (p.name != "journal_mode", p.vacuum));
                let vacuum = changes.iter().any(|p| p.vacuum);
                let list: Vec<(String, String)> = changes.iter().map(|p| (p.name.to_string(), st.edit[p.name].trim().to_string())).collect();
                if let Some((n, _)) = list.iter().find(|(_, v)| v.is_empty() || !v.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')) {
                    sh.err(trf!("Valeur incorrecte pour {n}", "Invalid value for {n}"));
                } else {
                    db.engine.quiesce();
                    if let Some((_, v)) = list.iter().find(|l| l.0 == "foreign_keys") {
                        let on = v == "1";
                        db.engine.update_spec(|s| s.foreign_keys = on);
                    }
                    let sql: Vec<String> = list.iter().map(|(n, v)| format!("PRAGMA {n}={v}")).chain(vacuum.then(|| "VACUUM".into())).collect();
                    let run = sql.clone();
                    let job = db.engine.main(tr("Application des réglages"), move |c, _| {
                        for s in &run {
                            c.execute_batch(s)?;
                        }
                        Ok(())
                    });
                    sh.then(job, move |app, r| {
                        match r {
                            Ok(()) => {
                                sql.into_iter().for_each(|s| app.sh.log(s));
                                app.sh.ok(tr("Réglages appliqués"));
                            }
                            Err(e) => app.sh.err(e.0),
                        }
                        app.reload(true);
                    });
                }
            }
        }
        if ui.add_enabled(!changes.is_empty(), Button::new(tr("Rétablir"))).clicked() {
            st.edit = st.values.clone();
        }
        if ui.button(tr("Relire")).clicked() {
            st.loaded = false;
        }
        if changes.iter().any(|p| p.vacuum) {
            ui.colored_label(theme::warn(), tr("Un VACUUM complet sera exécuté : cela peut être long et demande autant d'espace libre que la base."));
        }
    });
    ui.separator();
    ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
        for (title, file) in [(tr("Enregistrés dans la base"), true), (tr("Pour cette session"), false)] {
            ui.add_space(6.0);
            ui.strong(title);
            Grid::new(title).num_columns(3).spacing([18.0, 7.0]).striped(true).show(ui, |ui| {
                for p in LIST.iter().filter(|p| p.file == file) {
                    let Some(v) = st.edit.get_mut(p.name) else { continue };
                    let changed = st.values.get(p.name) != Some(v);
                    ui.label(if changed { RichText::new(p.name).monospace().color(theme::warn()) } else { RichText::new(p.name).monospace() });
                    ui.add_enabled_ui(!(ro && p.file), |ui| match &p.kind {
                        K::Bool => {
                            let mut on = v == "1";
                            let l = if on { tr("Oui") } else { tr("Non") };
                            if ui.checkbox(&mut on, l).changed() {
                                *v = u8::from(on).to_string();
                            }
                        }
                        K::Choice(c) => {
                            let l = c.iter().find(|x| x.0 == v).map_or(v.as_str(), |x| tr(x.1)).to_string();
                            ComboBox::from_id_salt(p.name).width(130.0).selected_text(l).show_ui(ui, |ui| {
                                for (k, l) in *c {
                                    ui.selectable_value(v, k.to_string(), tr(l));
                                }
                            });
                        }
                        K::Num => {
                            ui.add(TextEdit::singleline(v).desired_width(130.0));
                        }
                    });
                    ui.weak(tr(p.help));
                    ui.end_row();
                }
            });
        }
        ui.add_space(6.0);
        ui.strong(tr("Informations"));
        Grid::new("infos").num_columns(2).spacing([18.0, 5.0]).striped(true).show(ui, |ui| {
            for n in INFO {
                ui.monospace(*n);
                let v = &st.values[n];
                if v.contains('\n') {
                    ui.collapsing(format!("{} options", v.lines().count()), |ui| ui.monospace(v));
                } else {
                    ui.monospace(v);
                }
                ui.end_row();
            }
        });
    });
}
