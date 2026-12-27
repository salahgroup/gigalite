use crate::lang::{tr, trf};
use super::grid::{self, Act, Col, GridSpec, GridState};
use super::{Db, Sh, Side, browse, dialogs, theme};
use crate::db::engine::Job;
use crate::db::schema::Schema;
use crate::db::spool::Spool;
use crate::db::sql::{self, Tok};
use crate::db::tools::{self, Outcome, PlanNode, Script};
use crate::db::{Res, Row, count, thousands};
use egui::text::{CCursor, CCursorRange, LayoutJob, LayoutSection};
use super::icons::{self, Icon};
use egui::*;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Instant;

pub fn highlight(ui: &Ui, text: &str) -> LayoutJob {
    let c = theme::syntax(ui.visuals().dark_mode);
    let base = ui.visuals().text_color();
    let font = TextStyle::Monospace.resolve(ui.style());
    let mut j = LayoutJob { text: text.into(), ..Default::default() };
    let mut end = 0;
    let mut add = |r: std::ops::Range<usize>, color| {
        j.sections.push(LayoutSection { leading_space: 0.0, wrap_indent: 0.0, byte_range: r.start.into()..r.end.into(), format: TextFormat::simple(font.clone(), color) });
    };
    for (t, r) in sql::tokenize(text) {
        if r.start > end {
            add(end..r.start, base);
        }
        end = r.end;
        add(r, match t {
            Tok::Keyword => c[0],
            Tok::Str => c[1],
            Tok::Num => c[2],
            Tok::Comment => c[3],
            Tok::Quoted => c[4],
            Tok::Param => c[5],
            _ => base,
        });
    }
    if end < text.len() {
        add(end..text.len(), base);
    }
    j
}

struct Comp {
    items: Vec<String>,
    sel: usize,
    start: usize,
    end: usize,
}
struct Run {
    job: Job<()>,
    script: Arc<Mutex<Script>>,
    text: String,
    reader: bool,
    started: Instant,
    params: HashMap<String, String>,
}
pub struct SqlTab {
    id: u64,
    pub name: String,
    pub text: String,
    path: Option<PathBuf>,
    saved: String,
    sel: std::ops::Range<usize>,
    params: HashMap<String, String>,
    run: Option<Run>,
    script: Arc<Mutex<Script>>,
    base: usize,
    error: Option<String>,
    total: Option<f32>,
    shown: usize,
    grid: GridState,
    cache: (u64, Vec<Arc<Row>>),
    plan: Option<Res<Vec<PlanNode>>>,
    comp: Option<Comp>,
    galley: Option<(String, [Color32; 6], FontId, u32, Arc<Galley>)>,
}
#[derive(Default)]
pub struct SqlUi {
    pub tabs: Vec<SqlTab>,
    pub cur: usize,
    next: u64,
    pub words: Vec<(String, String)>,
    history: String,
    show_history: bool,
    pub find: super::find::Find,
}

impl SqlUi {
    pub fn add(&mut self, name: &str, text: &str) {
        self.next += 1;
        self.tabs.push(SqlTab {
            id: self.next,
            name: if name.is_empty() { format!("SQL {}", self.next) } else { name.into() },
            text: text.into(),
            path: None,
            saved: text.into(),
            sel: 0..0,
            params: HashMap::new(),
            run: None,
            script: Default::default(),
            base: 0,
            error: None,
            total: None,
            shown: 0,
            grid: Default::default(),
            cache: (0, vec![]),
            plan: None,
            comp: None,
            galley: None,
        });
        self.cur = self.tabs.len() - 1;
    }
    pub fn set_tabs(&mut self, t: Vec<(String, String)>) {
        self.tabs.clear();
        for (n, s) in t {
            self.add(&n, &s);
        }
        self.cur = 0;
    }
    pub fn current_spool(&self) -> Option<Arc<Spool>> {
        let t = self.tabs.get(self.cur)?;
        match &t.script.lock().unwrap().results.get(t.shown)?.outcome {
            Outcome::Rows(s) => Some(s.clone()),
            _ => None,
        }
    }
    pub fn early(&mut self, ctx: &Context) {
        if let (Some(s), Some(t)) = (self.current_spool(), self.tabs.get_mut(self.cur)) {
            t.grid.early(ctx, s.len());
        }
    }
    pub fn current(&self) -> Option<(Arc<Spool>, u64, usize)> {
        let s = self.current_spool()?;
        let g = &self.tabs[self.cur].grid;
        let c = g.col()?;
        (g.active && g.cur.0 < s.len()).then(|| (s, g.cur.0, c))
    }
}

fn byte(s: &str, ch: usize) -> usize {
    s.char_indices().nth(ch).map_or(s.len(), |x| x.0)
}
fn params_of(s: &str) -> Vec<String> {
    let mut v: Vec<String> = vec![];
    let mut anon = 0;
    for (t, r) in sql::tokenize(s) {
        if t == Tok::Param {
            let mut n = s[r].to_string();
            if n == "?" {
                anon += 1;
                n = format!("?{anon}");
            }
            if !v.contains(&n) {
                v.push(n);
            }
        }
    }
    v
}
fn statement_at(s: &str, at: usize) -> std::ops::Range<usize> {
    let p = sql::split(s);
    p.iter().find(|r| at <= r.end + 1).or(p.last()).cloned().unwrap_or(0..s.len())
}

fn words(s: &Schema) -> Vec<(String, String)> {
    let mut v: Vec<String> = vec![];
    for t in &s.tables {
        v.push(crate::db::ddl::ident(&t.name));
        v.extend(t.columns.iter().map(|c| crate::db::ddl::ident(&c.name)));
    }
    v.sort_by_key(|x| x.to_lowercase());
    v.dedup();
    v.extend(sql::KEYWORDS.iter().chain(sql::FUNCTIONS).map(|x| x.to_string()));
    v.into_iter().map(|x| (x.clone(), x.trim_matches('"').to_lowercase())).collect()
}

fn complete(s: &Schema, words: &[(String, String)], text: &str, at: usize) -> Option<Comp> {
    let end = byte(text, at);
    let from = text[..end].char_indices().rev().take(20_000).last().map_or(0, |x| x.0);
    let head = &text[from..end];
    if matches!(sql::tokenize(head).last(), Some((Tok::Str | Tok::Comment, _))) {
        return None;
    }
    let word: String = head.chars().rev().take_while(|c| c.is_alphanumeric() || *c == '_').collect::<Vec<_>>().into_iter().rev().collect();
    let low = word.to_lowercase();
    let before = &head[..head.len() - word.len()];
    let n = word.chars().count();
    let mut items: Vec<String> = vec![];
    if let Some(b) = before.strip_suffix('.') {
        let q: String = b.chars().rev().take_while(|c| c.is_alphanumeric() || *c == '_').collect::<Vec<_>>().into_iter().rev().collect();
        let around = &text[from..text.char_indices().map(|x| x.0).find(|&i| i >= (end + 20_000).min(text.len())).unwrap_or(text.len())];
        let tk: Vec<_> = sql::tokenize(around).into_iter().filter(|t| t.0 != Tok::Space && t.0 != Tok::Comment).collect();
        let name = |i: usize| tk.get(i).filter(|t| matches!(t.0, Tok::Ident | Tok::Quoted)).map(|t| crate::db::ddl::unquote(&around[t.1.clone()]));
        let real = (1..tk.len()).find_map(|i| {
            name(i).filter(|x| x.eq_ignore_ascii_case(&q))?;
            let j = if around[tk[i - 1].1.clone()].eq_ignore_ascii_case("AS") { i.checked_sub(2)? } else { i - 1 };
            name(j).filter(|x| s.tables.iter().any(|t| t.name.eq_ignore_ascii_case(x)))
        });
        let real = real.unwrap_or(q);
        for t in s.tables.iter().filter(|t| t.name.eq_ignore_ascii_case(&real)) {
            items.extend(t.columns.iter().filter(|c| c.name.to_lowercase().starts_with(&low)).map(|c| crate::db::ddl::ident(&c.name)));
        }
        if items.is_empty() {
            items.extend(s.tables.iter().filter(|t| t.db.eq_ignore_ascii_case(&real) && t.name.to_lowercase().starts_with(&low)).map(|t| crate::db::ddl::ident(&t.name)));
        }
    } else {
        if n < 2 || word.starts_with(|c: char| c.is_ascii_digit()) {
            return None;
        }
        let prev = sql::tokenize(before).into_iter().rev().find(|t| t.0 != Tok::Space).map(|t| before[t.1].to_uppercase()).unwrap_or_default();
        if matches!(prev.as_str(), "FROM" | "JOIN" | "INTO" | "UPDATE" | "TABLE") {
            items.extend(s.tables.iter().filter(|t| t.name.to_lowercase().starts_with(&low) && t.name.to_lowercase() != low).map(|t| crate::db::ddl::ident(&t.name)));
        }
        let only_tables = !items.is_empty();
        items.extend(words.iter().filter(|w| !only_tables && w.1.starts_with(&low) && w.1 != low).take(60).map(|w| w.0.clone()));
    }
    items.truncate(60);
    (!items.is_empty()).then_some(Comp { items, sel: 0, start: at - n, end: at })
}

fn start(db: &mut Db, sh: &mut Sh, text: String, base: usize) {
    let i = db.sql.cur;
    let t = &mut db.sql.tabs[i];
    if text.trim().is_empty() || t.run.is_some() {
        return;
    }
    let miss: Vec<String> = params_of(&text).into_iter().filter(|p| !t.params.contains_key(p)).collect();
    if !miss.is_empty() {
        for m in miss {
            t.params.insert(m, String::new());
        }
        sh.err(tr("Renseignez les paramètres de la requête puis relancez-la (NULL pour une valeur nulle)"));
        return;
    }
    let h = &mut sh.settings.history;
    let line = text.trim().to_string();
    if line.len() < 20_000 && !crate::db::sql::holds_key(&line) {
        h.retain(|x| *x != line);
        h.push(line);
        if h.len() > 300 {
            h.remove(0);
        }
        sh.settings.save();
    }
    t.base = base;
    t.error = None;
    t.total = None;
    t.plan = None;
    t.shown = 0;
    t.grid = Default::default();
    t.cache = (0, vec![]);
    let reader = tools::looks_readonly(&text);
    let params = t.params.clone();
    launch(db, sh, i, text, params, reader);
}
fn launch(db: &mut Db, sh: &Sh, i: usize, text: String, params: HashMap<String, String>, reader: bool) {
    let script: Arc<Mutex<Script>> = Default::default();
    let (o, q, p, lim) = (script.clone(), text.clone(), params.clone(), sh.settings.limit());
    let job = if reader {
        let pool = db.engine.parallel();
        db.engine.read_disposable(tr("Requête SQL"), move |c, x| tools::run_script(c, x, &q, &p, lim, Some(pool.as_deref()), &o))
    } else {
        let up = q.to_uppercase();
        if up.contains("VACUUM") || up.contains("JOURNAL_MODE") || up.contains("COMMIT") || up.contains("REKEY") || up.contains("ATTACH") {
            db.engine.quiesce();
        }
        db.engine.main(tr("Script SQL"), move |c, x| tools::run_script(c, x, &q, &p, lim, None, &o))
    };
    let t = &mut db.sql.tabs[i];
    t.script = script.clone();
    t.run = Some(Run { job, script, text, reader, started: Instant::now(), params });
}

pub fn tick(db: &mut Db, sh: &mut Sh) {
    for i in 0..db.sql.tabs.len() {
        let t = &mut db.sql.tabs[i];
        let Some(r) = t.run.as_ref().and_then(|r| r.job.poll()) else { continue };
        let run = t.run.take().unwrap();
        if let Err(e) = &r {
            if e.0 == tools::NEEDS_MAIN {
                launch(db, sh, i, run.text, run.params, false);
                continue;
            }
        }
        t.total = Some(run.started.elapsed().as_secs_f32());
        {
            let s = run.script.lock().unwrap();
            t.shown = s.results.iter().rposition(|x| matches!(x.outcome, Outcome::Rows(_))).unwrap_or(s.results.len().saturating_sub(1));
            if let (Err(e), Some((r, m))) = (&r, &s.error) {
                let line = t.text[..(t.base + r.start).min(t.text.len())].matches('\n').count() + 1;
                t.error = Some(trf!("{}, instruction commençant ligne {line}", "{}, statement starting at line {line}", if e.is_cancelled() { tr("Exécution interrompue") } else { m }));
            } else if let Err(e) = &r {
                t.error = Some(e.0.clone());
            }
            if !run.reader {
                s.results.iter().for_each(|x| sh.log(x.sql.trim()));
            }
        }
        if !run.reader {
            if !db.engine.dirty() {
                db.browse.undo.clear();
            }
            sh.cmd(|a| a.reload(true));
        }
    }
}

pub fn ui(ui: &mut Ui, db: &mut Db, sh: &mut Sh, side: &mut Side) {
    if db.sql.tabs.is_empty() {
        db.sql.add("", "");
    }
    if db.sql.words.is_empty() {
        db.sql.words = words(&db.schema);
    }
    let mut close = None;
    let mut add = false;
    ui.horizontal_wrapped(|ui| {
        for i in 0..db.sql.tabs.len() {
            let t = &db.sql.tabs[i];
            let mark = if t.path.is_some() && t.text != t.saved { "• " } else { "" };
            let r = ui.selectable_label(db.sql.cur == i, format!("{mark}{}", t.name));
            if r.clicked() {
                db.sql.cur = i;
            }
            if r.middle_clicked() || db.sql.cur == i && icons::only(ui, true, false, Icon::Close, tr("Fermer l'onglet"), "").clicked() {
                close = Some(i);
            }
            r.context_menu(|ui| {
                ui.horizontal(|ui| {
                    ui.label(tr("Nom"));
                    ui.text_edit_singleline(&mut db.sql.tabs[i].name);
                });
                if ui.button(tr("Fermer")).clicked() {
                    close = Some(i);
                }
            });
        }
        add = icons::only(ui, true, false, Icon::Plus, tr("Nouvel onglet"), "Ctrl+T").clicked() || ui.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::T));
    });
    if add {
        db.sql.add("", "");
    }
    if let Some(i) = close {
        let kill = move |a: &mut super::App| {
            if let Some(db) = &mut a.db {
                if i < db.sql.tabs.len() {
                    db.sql.tabs.remove(i);
                    db.sql.cur = db.sql.cur.min(db.sql.tabs.len().saturating_sub(1));
                }
            }
        };
        if db.sql.tabs[i].text != db.sql.tabs[i].saved && !db.sql.tabs[i].text.trim().is_empty() {
            sh.open(dialogs::Confirm::new(tr("Fermer l'onglet"), tr("Le SQL de cet onglet n'est pas enregistré."), tr("Fermer sans enregistrer"), kill));
        } else {
            sh.cmd(kill);
        }
    }
    let cur = db.sql.cur;
    let mut run: Option<(String, usize)> = None;
    let mut explain = false;
    ui.horizontal_wrapped(|ui| {
        let t = &mut db.sql.tabs[cur];
        let busy = t.run.is_some();
        let all = theme::primary(ui, !busy, (Icon::Play.atom(), tr("Exécuter tout"))).on_hover_text(tr("F5 ou Ctrl+Entrée. Avec une sélection : elle seule")).clicked();
        let one = ui.add_enabled(!busy, icons::button(Icon::Step, tr("Exécuter l'instruction"))).on_hover_text(tr("Celle du curseur (Maj+F5)")).clicked();
        let (k_all, k_one) = ui.input_mut(|i| (i.consume_key(Modifiers::NONE, Key::F5) || i.consume_key(Modifiers::COMMAND, Key::Enter), i.consume_key(Modifiers::SHIFT, Key::F5)));
        if one || k_one {
            let r = statement_at(&t.text, t.sel.start);
            run = Some((t.text[r.clone()].into(), r.start));
        } else if all || k_all {
            let r = if t.sel.is_empty() { 0..t.text.len() } else { t.sel.clone() };
            run = Some((t.text[r.clone()].into(), r.start));
        }
        if busy && theme::danger(ui, true, (Icon::Stop.atom(), tr("Arrêter"))).clicked() {
            t.run.as_ref().unwrap().job.cancel();
        }
        explain = ui.add_enabled(!busy, icons::button(Icon::Route, tr("Plan d'exécution"))).on_hover_text(tr("Comment SQLite va lire les données, et comment l'accélérer")).clicked();
        if ui.add(icons::button(Icon::Align, tr("Mettre en forme"))).clicked() {
            t.text = sql::format_sql(&t.text);
        }
        ui.menu_button(icons::drop(tr("Fichier")), |ui| {
            if ui.button(tr("Ouvrir un script…")).clicked() {
                if let Some(p) = rfd::FileDialog::new().add_filter("SQL", &["sql", "txt"]).pick_file() {
                    let big = std::fs::metadata(&p).is_ok_and(|m| m.len() > 2_000_000);
                    if big {
                        let q = p.clone();
                        sh.open(dialogs::Confirm::new(tr("Script volumineux"), tr("Ce script est trop gros pour l'éditeur. L'exécuter directement, sans l'afficher ?"), tr("Exécuter"), move |a: &mut super::App| a.import_sql(q)).neutral());
                    } else {
                        match std::fs::read(&p) {
                            Ok(b) => {
                                let s = String::from_utf8_lossy(&b).replace("\r\n", "\n");
                                db.sql.add(&p.file_name().unwrap_or_default().to_string_lossy(), &s);
                                db.sql.tabs.last_mut().unwrap().path = Some(p);
                            }
                            Err(e) => sh.err(e.to_string()),
                        }
                    }
                }
            }
            if ui.add(Button::new(tr("Rechercher…")).shortcut_text("Ctrl+F")).clicked() {
                db.sql.find.show(false, "");
            }
            if ui.add(Button::new(tr("Remplacer…")).shortcut_text("Ctrl+H")).clicked() {
                db.sql.find.show(true, "");
            }
            let t = &mut db.sql.tabs[cur];
            for (l, again) in [(tr("Enregistrer"), false), (tr("Enregistrer sous…"), true)] {
                if ui.button(l).clicked() {
                    let p = t.path.clone().filter(|_| !again).or_else(|| rfd::FileDialog::new().set_file_name(format!("{}.sql", t.name.trim_end_matches(".sql"))).add_filter("SQL", &["sql"]).save_file());
                    if let Some(p) = p {
                        match std::fs::write(&p, &t.text) {
                            Ok(()) => {
                                t.saved = t.text.clone();
                                t.name = p.file_name().unwrap_or_default().to_string_lossy().into();
                                t.path = Some(p);
                                sh.ok(tr("Script enregistré"));
                            }
                            Err(e) => sh.err(e.to_string()),
                        }
                    }
                }
            }
        });
        ui.toggle_value(&mut db.sql.show_history, (Icon::Clock.atom(), tr("Historique")));
    });
    if db.sql.show_history {
        let mut pick = None;
        Window::new(tr("Historique des requêtes")).open(&mut db.sql.show_history).default_size([560.0, 380.0]).show(ui.ctx(), |ui| {
            ui.add(TextEdit::singleline(&mut db.sql.history).hint_text(tr("Rechercher…")).desired_width(f32::INFINITY));
            let low = db.sql.history.to_lowercase();
            let v: Vec<&String> = sh.settings.history.iter().rev().filter(|h| h.to_lowercase().contains(&low)).collect();
            let h = ui.spacing().interact_size.y;
            ScrollArea::vertical().auto_shrink(false).show_rows(ui, h, v.len(), |ui, r| {
                for s in &v[r] {
                    if ui.add(Button::selectable(false, s.replace('\n', " ").chars().take(110).collect::<String>())).on_hover_text(s.chars().take(1500).collect::<String>()).clicked() {
                        pick = Some(s.to_string());
                    }
                }
            });
        });
        if let Some(p) = pick {
            db.sql.add("", &p);
        }
    }
    let cur = db.sql.cur;

    Panel::top("editeur").resizable(true).default_size(ui.available_height() * 0.42).min_size(80.0).show(ui, |ui| editor(ui, &mut db.sql, &db.schema, sh.settings.complete));

    if explain {
        let t = &db.sql.tabs[cur];
        let r = if t.sel.is_empty() { statement_at(&t.text, t.sel.start) } else { t.sel.clone() };
        let (q, id) = (t.text[r].to_string(), t.id);
        if !q.trim().is_empty() {
            let job = db.engine.read(tr("Plan d'exécution"), move |c, _| tools::explain(c, &q));
            sh.then(job, move |a, r| {
                if let Some(t) = a.db.as_mut().and_then(|d| d.sql.tabs.iter_mut().find(|t| t.id == id)) {
                    t.plan = Some(r);
                }
            });
        }
    }
    if let Some((s, b)) = run {
        start(db, sh, s, b);
    }
    results(ui, db, sh, side);
}

fn editor(ui: &mut Ui, su: &mut SqlUi, schema: &Schema, assist: bool) {
    let SqlUi { tabs, cur, words, find, .. } = su;
    let t = &mut tabs[*cur];
    let ps = if t.text.len() < 100_000 { params_of(&t.text) } else { vec![] };
    if !ps.is_empty() {
        ui.horizontal_wrapped(|ui| {
            ui.label(tr("Paramètres"));
            for p in ps {
                ui.monospace(&p);
                let v = t.params.entry(p).or_default();
                ui.add(TextEdit::singleline(v).desired_width(110.0));
            }
        });
    }
    let id = Id::unique(("sql", t.id));
    let (open, change) = ui.input_mut(|i| (i.consume_key(Modifiers::COMMAND, Key::F), i.consume_key(Modifiers::COMMAND, Key::H)));
    if open || change {
        find.show(change, t.text.get(t.sel.clone()).unwrap_or_default());
    }
    let jump = find.bar(ui, &mut t.text, &t.sel);
    if let Some(r) = &jump {
        let mut s = egui::text_edit::TextEditState::load(ui.ctx(), id).unwrap_or_default();
        s.cursor.set_char_range(Some(CCursorRange::two(CCursor::new(r.start), CCursor::new(r.end))));
        s.store(ui.ctx(), id);
        t.sel = byte(&t.text, r.start)..byte(&t.text, r.end);
    }
    find.refresh(if find.open { &t.text } else { "" });
    let mut accept = false;
    if let Some(c) = &mut t.comp {
        ui.input_mut(|i| {
            if i.consume_key(Modifiers::NONE, Key::ArrowDown) {
                c.sel = (c.sel + 1) % c.items.len();
            }
            if i.consume_key(Modifiers::NONE, Key::ArrowUp) {
                c.sel = (c.sel + c.items.len() - 1) % c.items.len();
            }
            accept = i.consume_key(Modifiers::NONE, Key::Tab) || i.consume_key(Modifiers::NONE, Key::Enter);
        });
        if ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
            t.comp = None;
        }
    }
    let force = ui.input_mut(|i| i.consume_key(Modifiers::CTRL, Key::Space));
    let font = TextStyle::Monospace.resolve(ui.style());
    let mut popup = None;
    let mut changed = false;
    ScrollArea::both().id_salt(id).auto_shrink(false).show(ui, |ui| {
        ui.horizontal_top(|ui| {
            let lines = t.text.matches('\n').count() + 1;
            let gutter = format!("{lines}").len().max(2) as f32 * font.size * 0.58 + 10.0;
            let (gr, _) = ui.allocate_exact_size(vec2(gutter, 1.0), Sense::hover());
            let cache = &mut t.galley;
            let mut lay = |ui: &Ui, b: &dyn TextBuffer, _: f32| {
                let s = b.as_str();
                let ppp = ui.ctx().pixels_per_point().to_bits();
                let colors = theme::syntax(ui.visuals().dark_mode);
                if let Some((o, d, f, p, g)) = cache.as_ref() {
                    if *d == colors && *f == font && *p == ppp && o == s {
                        return g.clone();
                    }
                }
                let mut j = if s.len() < 300_000 { highlight(ui, s) } else { LayoutJob::simple(s.into(), font.clone(), ui.visuals().text_color(), f32::INFINITY) };
                j.wrap.max_width = f32::INFINITY;
                let g = ui.ctx().fonts_mut(|f| f.layout_job(j));
                *cache = Some((s.into(), colors, font.clone(), ppp, g.clone()));
                g
            };
            let out = TextEdit::multiline(&mut t.text)
                .id(id)
                .code_editor()
                .desired_width(ui.available_width().max(400.0))
                .desired_rows(((ui.clip_rect().height() / (font.size * 1.3)) as usize).max(4))
                .hint_text(tr("Écrivez du SQL ici. Ctrl+Entrée pour exécuter, Ctrl+Espace pour compléter."))
                .layouter(&mut lay)
                .show(ui);
            changed = out.response.response.changed();
            let clip = ui.clip_rect();
            find.paint(ui.painter(), &out.galley, out.galley_pos, clip);
            if let Some(r) = &jump {
                let at = out.galley.pos_from_cursor(CCursor::new(r.start)).union(out.galley.pos_from_cursor(CCursor::new(r.end))).translate(out.galley_pos.to_vec2());
                ui.scroll_to_rect(at.expand2(vec2(40.0, 60.0)), None);
            }
            let color = ui.visuals().weak_text_color();
            for (i, r) in out.galley.rows.iter().enumerate() {
                let y = out.galley_pos.y + r.pos.y;
                if y > clip.bottom() {
                    break;
                }
                if y + r.height() >= clip.top() {
                    ui.painter().text(pos2(gr.right() - 6.0, y), Align2::RIGHT_TOP, i + 1, font.clone(), color);
                }
            }
            if let Some(r) = out.cursor_range {
                let s = r.as_sorted_char_range();
                t.sel = byte(&t.text, s.start.0)..byte(&t.text, s.end.0);
                let at = r.primary.index.0;
                if accept {
                    if let Some(c) = t.comp.take() {
                        insert(ui.ctx(), id, &mut t.text, &c, c.sel);
                    }
                } else if force || changed && assist && t.text.len() < 300_000 {
                    t.comp = complete(schema, words, &t.text, at);
                } else if t.comp.as_ref().is_some_and(|c| c.end != at) {
                    t.comp = None;
                }
                let p = out.galley.pos_from_cursor(r.primary).translate(out.galley_pos.to_vec2());
                popup = Some(p.left_bottom());
            } else if !out.response.response.has_focus() {
                t.comp = None;
            }
        });
    });
    if let (Some(c), Some(p)) = (&t.comp, popup) {
        let mut click = None;
        Area::new(id.with("complétion")).order(Order::Foreground).fixed_pos(p + vec2(0.0, 3.0)).show(ui.ctx(), |ui| {
            Frame::popup(ui.style()).show(ui, |ui| {
                ui.style_mut().wrap_mode = Some(TextWrapMode::Extend);
                ui.set_min_width(c.items.iter().map(|s| s.chars().count()).max().unwrap_or(0) as f32 * font.size * 0.58 + 30.0);
                ui.set_min_height(c.items.len().min(8) as f32 * ui.spacing().interact_size.y);
                ScrollArea::vertical().max_height(190.0).show(ui, |ui| {
                    for (i, s) in c.items.iter().enumerate() {
                        let r = ui.selectable_label(i == c.sel, RichText::new(s).monospace());
                        if i == c.sel {
                            r.scroll_to_me(None);
                        }
                        if r.clicked() {
                            click = Some(i);
                        }
                    }
                });
            });
        });
        if let Some(i) = click {
            let c = t.comp.take().unwrap();
            insert(ui.ctx(), id, &mut t.text, &c, i);
            ui.memory_mut(|m| m.request_focus(id));
        }
    }
    if ui.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::Slash)) {
        let a = t.text[..t.sel.start].rfind('\n').map_or(0, |x| x + 1);
        let b = t.text[t.sel.end..].find('\n').map_or(t.text.len(), |x| x + t.sel.end);
        let block = &t.text[a..b];
        let off = block.lines().all(|l| l.trim_start().starts_with("--"));
        let new: Vec<String> = block.lines().map(|l| if off { l.replacen("-- ", "", 1).replacen("--", "", usize::from(!l.contains("-- "))) } else { format!("-- {l}") }).collect();
        t.text.replace_range(a..b, &new.join("\n"));
    }
}
fn insert(ctx: &Context, id: Id, text: &mut String, c: &Comp, i: usize) {
    let (a, b) = (byte(text, c.start), byte(text, c.end));
    text.replace_range(a..b, &c.items[i]);
    if let Some(mut s) = egui::text_edit::TextEditState::load(ctx, id) {
        s.cursor.set_char_range(Some(CCursorRange::one(CCursor::new(c.start + c.items[i].chars().count()))));
        s.store(ctx, id);
    }
}

fn results(ui: &mut Ui, db: &mut Db, sh: &mut Sh, side: &mut Side) {
    let cur = db.sql.cur;
    let t = &mut db.sql.tabs[cur];
    if let Some(p) = &t.plan {
        let mut keep = true;
        ui.horizontal(|ui| {
            ui.strong(tr("Plan d'exécution"));
            keep = !ui.small_button(tr("Fermer")).clicked();
        });
        match p {
            Err(e) => {
                ui.colored_label(theme::bad(), &e.0);
            }
            Ok(v) => {
                ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
                    for n in v {
                        ui.horizontal_wrapped(|ui| {
                            ui.add_space(n.depth as f32 * 20.0);
                            let (c, l) = [(theme::ok(), tr("Rapide")), (ui.visuals().weak_text_color(), tr("Neutre")), (theme::warn(), tr("Coûteux"))][n.level.min(2) as usize];
                            ui.colored_label(c, l);
                            ui.monospace(&n.detail);
                        });
                        if let Some(a) = &n.advice {
                            ui.horizontal(|ui| {
                                ui.add_space(n.depth as f32 * 20.0 + 24.0);
                                ui.add(Label::new(RichText::new(a).italics()).wrap());
                            });
                        }
                    }
                });
            }
        }
        if !keep {
            t.plan = None;
        }
        return;
    }
    if let Some(e) = &t.error {
        ui.add(Label::new(RichText::new(e).color(theme::bad())).wrap());
    }
    let list: Vec<(String, Option<Arc<Spool>>, String)> = {
        let g = t.script.lock().unwrap();
        g.results
            .iter()
            .map(|r| {
                let time = r.time.map_or(tr("en cours").into(), |d| if d.as_secs() > 0 { format!("{:.2} s", d.as_secs_f32()) } else { format!("{:.1} ms", d.as_secs_f64() * 1000.0) });
                let note = r.note.as_ref().map(|n| format!(" — {n}")).unwrap_or_default();
                let (s, m) = match &r.outcome {
                    Outcome::Rows(s) => (Some(s.clone()), format!("{} · {time}", count(s.len(), tr("ligne")))),
                    Outcome::Changes(n) => (None, format!("{} · {time}", count(*n, tr("ligne modifiée")))),
                    Outcome::Done => (None, trf!("Exécuté · {time}", "Executed · {time}")),
                };
                (r.sql.trim().replace('\n', " ").chars().take(70).collect(), s, m + &note)
            })
            .collect()
    };
    if list.is_empty() {
        if t.run.is_some() {
            ui.spinner();
        } else if t.error.is_none() {
            theme::empty(ui, Icon::Terminal, tr("Aucun résultat pour l'instant"), tr("Écrivez une requête, puis appuyez sur F5 ou Ctrl+Entrée."));
        }
        return;
    }
    t.shown = t.shown.min(list.len() - 1);
    let mut export = None;
    ui.horizontal(|ui| {
        if list.len() > 1 {
            let before = t.shown;
            ComboBox::from_id_salt("resultat").width(280.0).selected_text(format!("{}/{} : {}", t.shown + 1, list.len(), list[t.shown].0)).show_ui(ui, |ui| {
                for (i, l) in list.iter().enumerate() {
                    ui.selectable_value(&mut t.shown, i, format!("{} : {} ({})", i + 1, l.0, l.2));
                }
            });
            if before != t.shown {
                t.grid = Default::default();
                t.cache = (0, vec![]);
            }
        }
        let (_, sp, info) = &list[t.shown];
        ui.label(info);
        if let Some(s) = sp {
            if s.truncated.load(std::sync::atomic::Ordering::Relaxed) {
                ui.colored_label(theme::warn(), tr("tronqué à la limite (Préférences)"));
            }
            if ui.add_enabled(t.run.is_none(), Button::new(tr("Exporter…"))).clicked() {
                export = Some(s.clone());
            }
        }
        if let Some(d) = t.total.filter(|_| list.len() > 1) {
            ui.weak(format!("total {d:.2} s"));
        }
    });
    if let Some(s) = export {
        sh.open(dialogs::ExportDialog::spool(s));
    }
    let Some(s) = &list[t.shown].1 else { return };
    let rows = s.len();
    let cols: Vec<Col> = s.columns.iter().map(|c| Col { name: c.clone(), tip: c.clone(), key: false, sort: None }).collect();
    let top = t.grid.top.max(0.0) as u64;
    let want = t.grid.visible_rows.max(40) + 2;
    let have = t.cache.0..t.cache.0 + t.cache.1.len() as u64;
    if !have.contains(&top) || !have.contains(&((top + want).min(rows).saturating_sub(1))) {
        let from = top.saturating_sub(100);
        match s.rows(from, want as usize + 200) {
            Ok(r) => t.cache = (from, r.into_iter().map(Arc::new).collect()),
            Err(e) => t.error = Some(e.0),
        }
    }
    let cache = &t.cache;
    let out = grid::show(
        ui,
        &mut t.grid,
        GridSpec {
            id: "resultats",
            cols: &cols,
            rows,
            row_height: sh.settings.font + 9.0,
            editable: false,
            get: &mut |i| i.checked_sub(cache.0).and_then(|k| cache.1.get(k as usize).cloned()),
            label: &|i| thousands(i + 1),
            style: &|_, _| (None, None),
            format: &|_, _, _| None,
            filters: None,
        },
    );
    let copy = |headers: bool, g: &GridState, sh: &mut Sh| {
        let (r0, r1, c0, c1) = g.selection();
        if (r1 - r0 + 1) * (c1 - c0 + 1) as u64 > 5_000_000 {
            return sh.err(tr("Sélection trop grande pour le presse-papiers : utilisez Exporter"));
        }
        match crate::db::view::spool_rows_full(s, r0, r1 - r0 + 1) {
            Ok(v) => {
                ui.ctx().copy_text(browse::tsv(&v, &g.order[c0..=c1], headers.then_some(&s.columns[..])));
                sh.ok(count(v.len() as u64, tr("ligne copiée")));
            }
            Err(e) => sh.err(e.0),
        }
    };
    for a in out.actions {
        match a {
            Act::Copy { headers } => copy(headers, &t.grid, sh),
            Act::OpenEditor => {
                sh.settings.side = true;
                *side = Side::Cell;
            }
            _ => {}
        }
    }
    out.body.context_menu(|ui| {
        if ui.button(tr("Copier")).clicked() {
            copy(false, &t.grid, sh);
        }
        if ui.button(tr("Copier avec les en-têtes")).clicked() {
            copy(true, &t.grid, sh);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::schema::{Column, Table};
    #[test]
    fn completion() {
        let col = |n: &str| Column { name: n.into(), ..Default::default() };
        let s = Schema { tables: vec![Table { db: "main".into(), name: "clients".into(), columns: vec![col("nom"), col("ville")], ..Default::default() }], ..Default::default() };
        let w = words(&s);
        let c = |t: &str| complete(&s, &w, t, t.chars().count()).map(|c| c.items);
        assert_eq!(c("SELECT * FROM cli").unwrap()[0], "clients");
        assert_eq!(c("SELECT clients.v").unwrap(), ["ville"]);
        assert_eq!(c("SELECT 1 FROM clients AS c WHERE c.").unwrap(), ["nom", "ville"]);
        assert!(c("SELECT 'cli").is_none() && c("-- cli").is_none());
        let t = "SELECT é, k. FROM clients k";
        assert_eq!(complete(&s, &w, t, 12).unwrap().items, ["nom", "ville"]);
    }
    #[test]
    fn instruction_du_curseur() {
        let s = "SELECT 1;\nSELECT 2;";
        assert_eq!(s[statement_at(s, 14)].trim().trim_end_matches(';'), "SELECT 2");
        assert_eq!(params_of("a = :x AND b=? AND c=:x AND d=?"), [":x", "?1", "?2"]);
    }
}
