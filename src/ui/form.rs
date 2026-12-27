use crate::lang::{tr, trf};
use super::browse::{self, type_tip};
use super::dialogs::{Dialog, buttons, modal};
use super::{App, theme};
use crate::db::engine::Job;
use crate::db::schema::Table;
use crate::db::{Cell, literal, qid, view};
use egui::*;
use rusqlite::types::Value;
use std::sync::Arc;

#[derive(Clone, Copy, PartialEq)]
enum Mode {
    Value,
    Null,
    Default,
}
struct Field {
    col: usize,
    mode: Mode,
    text: String,
}
pub struct InsertDialog {
    table: Arc<Table>,
    fields: Vec<Field>,
    job: Option<Job<i64>>,
    again: bool,
    error: Option<String>,
    done: u64,
}
impl InsertDialog {
    pub fn new(table: Arc<Table>) -> Self {
        let alias = table.rowid_alias();
        let fields = table
            .columns
            .iter()
            .enumerate()
            .filter(|(_, c)| !c.generated())
            .map(|(col, c)| Field { col, mode: if Some(col) == alias || c.default.is_some() { Mode::Default } else if c.notnull || c.pk > 0 { Mode::Value } else { Mode::Null }, text: String::new() })
            .collect();
        InsertDialog { table, fields, job: None, again: false, error: None, done: 0 }
    }
    fn values(&self) -> Vec<(usize, Value)> {
        self.fields
            .iter()
            .filter_map(|f| match f.mode {
                Mode::Default => None,
                Mode::Null => Some((f.col, Value::Null)),
                Mode::Value => Some((f.col, view::typed(&self.table.columns[f.col], &Cell::Null, &f.text))),
            })
            .collect()
    }
    fn sql(&self) -> String {
        let v = self.values();
        if v.is_empty() {
            return format!("INSERT INTO {} DEFAULT VALUES", self.table.full_name());
        }
        let cut = |s: String| if s.chars().count() > 80 { s.chars().take(79).chain(['…']).collect() } else { s };
        format!("INSERT INTO {}({})\nVALUES({})", self.table.full_name(), v.iter().map(|x| qid(&self.table.columns[x.0].name)).collect::<Vec<_>>().join(", "), v.iter().map(|x| cut(literal((&x.1).into()))).collect::<Vec<_>>().join(", "))
    }
}
impl Dialog for InsertDialog {
    fn show(&mut self, ctx: &Context, app: &mut App) -> bool {
        if let Some(r) = self.job.as_ref().and_then(Job::poll) {
            self.job = None;
            match r {
                Ok(id) => {
                    app.sh.log(self.sql());
                    self.done += 1;
                    browse::inserted(app, &self.table, id);
                    if !self.again {
                        app.sh.ok(tr("Ligne ajoutée, à enregistrer"));
                        return false;
                    }
                    for f in &mut self.fields {
                        f.text.clear();
                    }
                }
                Err(e) => self.error = Some(e.0),
            }
        }
        let (mut go, mut again) = (false, false);
        let alias = self.table.rowid_alias();
        let keep = modal(ctx, &trf!("Ajouter une ligne dans {}", "Add a row to {}", self.table.name), 640.0, |ui| {
            ScrollArea::vertical().max_height((ctx.content_rect().height() - 320.0).max(160.0)).show(ui, |ui| {
                Grid::new("formulaire").num_columns(3).spacing([14.0, 7.0]).show(ui, |ui| {
                    for (i, f) in self.fields.iter_mut().enumerate() {
                        let c = &self.table.columns[f.col];
                        let l = ui.label(format!("{}{}", c.name, if c.notnull { " *" } else { "" })).on_hover_text(type_tip(&self.table, c));
                        ComboBox::from_id_salt(("mode", i)).width(104.0).selected_text([tr("Valeur"), "NULL", tr("Par défaut")][f.mode as usize]).show_ui(ui, |ui| {
                            for (m, l) in [(Mode::Value, tr("Valeur")), (Mode::Null, "NULL"), (Mode::Default, tr("Par défaut"))] {
                                ui.selectable_value(&mut f.mode, m, l);
                            }
                        });
                        let hint = match f.mode {
                            Mode::Default if Some(f.col) == alias => tr("numéro automatique").to_string(),
                            Mode::Default => c.default.clone().unwrap_or_else(|| "NULL".into()),
                            Mode::Null => "NULL".into(),
                            Mode::Value => c.decl.clone(),
                        };
                        let tall = f.text.contains('\n') || c.decl.eq_ignore_ascii_case("TEXT") && f.text.chars().count() > 50;
                        let te = if tall { TextEdit::multiline(&mut f.text).desired_rows(3) } else { TextEdit::singleline(&mut f.text) };
                        if ui.add(te.hint_text(hint).desired_width(360.0)).labelled_by(l.id).changed() && !f.text.is_empty() {
                            f.mode = Mode::Value;
                        }
                        ui.end_row();
                    }
                });
            });
            ui.add_space(6.0);
            ui.collapsing(tr("Aperçu du SQL"), |ui| ui.monospace(self.sql()));
            if let Some(e) = &self.error {
                ui.colored_label(theme::bad(), e);
            }
            if self.done > 0 {
                ui.weak(trf!("{} pendant cette saisie", "{} in this session", crate::db::count(self.done, tr("ligne ajoutée"))));
            }
            let free = self.job.is_none();
            ui.horizontal(|ui| {
                again = ui.add_enabled(free, Button::new(tr("Ajouter et continuer"))).clicked();
                ui.weak(tr("* : obligatoire"));
            });
            let (a, b) = buttons(ui, tr("Ajouter la ligne"), free);
            go = a;
            !b
        });
        if go || again {
            self.again = again;
            self.error = None;
            if let Some(db) = &app.db {
                let (t, v) = (self.table.clone(), self.values());
                self.job = Some(db.engine.write(tr("Insertion"), move |c, _| view::insert_values(c, &t, &v)));
            }
        }
        keep
    }
}
