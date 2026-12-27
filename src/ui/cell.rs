use crate::lang::{tr, trf};
use super::{Db, Sh, Tab, browse, theme};
use crate::db::engine::Job;
use crate::db::schema::Table;
use crate::db::spool::Spool;
use crate::db::{Cell, Res, RowKey, human, view};
use super::icons::Icon;
use egui::*;
use rusqlite::types::Value;
use std::sync::Arc;

const MAX_LOAD: u64 = 32 << 20;
const MAX_EDIT: usize = 1 << 20;

#[derive(Clone, Copy, PartialEq, Eq, Default)]
enum Mode {
    #[default]
    Text,
    Json,
    Xml,
    Hex,
    Image,
}
#[derive(Clone)]
enum Src {
    Table(Arc<Table>, RowKey, usize),
    Result(Arc<Spool>, u64, usize),
}
impl PartialEq for Src {
    fn eq(&self, o: &Src) -> bool {
        match (self, o) {
            (Src::Table(a, k, c), Src::Table(b, l, d)) => a.name == b.name && a.db == b.db && k == l && c == d,
            (Src::Result(a, r, c), Src::Result(b, s, d)) => Arc::ptr_eq(a, b) && r == s && c == d,
            _ => false,
        }
    }
}

#[derive(Default)]
pub struct CellEditor {
    src: Option<Src>,
    job: Option<Job<(Value, u64)>>,
    value: Option<Value>,
    len: u64,
    mode: Mode,
    text: String,
    bytes: Vec<u8>,
    dirty: bool,
    error: Option<String>,
    texture: Option<TextureHandle>,
    hex_at: usize,
    hex_low: bool,
    json_error: Option<String>,
}

fn raw(v: &Value) -> Vec<u8> {
    match v {
        Value::Blob(b) => b.clone(),
        Value::Null => vec![],
        v => text(v).into_bytes(),
    }
}
fn text(v: &Value) -> String {
    match v {
        Value::Null => String::new(),
        Value::Integer(i) => i.to_string(),
        Value::Real(f) => crate::db::fmt_real(*f),
        Value::Text(s) => s.clone(),
        Value::Blob(b) => String::from_utf8_lossy(b).into(),
    }
}
fn is_image(b: &[u8]) -> bool {
    image::guess_format(b).is_ok()
}

const DEEP: usize = 200;
fn reasonable(s: &str, out: String) -> String {
    if out.len() > s.len() * 8 + (64 << 10) { s.to_string() } else { out }
}
pub fn shallow(s: &str) -> Result<(), String> {
    use quick_xml::events::Event as E;
    let mut r = quick_xml::Reader::from_str(s);
    r.config_mut().check_end_names = false;
    let mut level = 0usize;
    loop {
        match r.read_event().map_err(|e| e.to_string())? {
            E::Eof => return Ok(()),
            E::Start(_) => level += 1,
            E::End(_) => level = level.saturating_sub(1),
            _ => {}
        }
        if level > DEEP {
            return Err(tr("trop de niveaux imbriqués").into());
        }
    }
}
pub fn xml(s: &str) -> Result<String, String> {
    use quick_xml::events::Event as E;
    shallow(s)?;
    resvg::usvg::roxmltree::Document::parse_with_options(s, resvg::usvg::roxmltree::ParsingOptions { allow_dtd: true, ..Default::default() }).map_err(|e| e.to_string())?;
    let mut r = quick_xml::Reader::from_str(s);
    let mut out = String::new();
    let mut level = 0usize;
    let mut inline = false;
    let mut opened = false;
    let mut mixed: Vec<bool> = vec![];
    let line = |out: &mut String, level: usize| {
        if !out.is_empty() {
            out.push('\n');
            out.extend(std::iter::repeat_n("  ", level));
        }
    };
    let mut from = 0;
    loop {
        let e = r.read_event().map_err(|e| e.to_string())?;
        let to = r.buffer_position() as usize;
        let raw = &s[from..to];
        from = to;
        match e {
            E::Eof => return Ok(reasonable(s, out)),
            E::Text(_) if raw.trim().is_empty() && !inline => {}
            E::Text(_) | E::CData(_) | E::GeneralRef(_) => {
                out += raw;
                inline = true;
                if let Some(m) = mixed.last_mut() {
                    *m = true;
                }
            }
            E::End(_) => {
                level = level.saturating_sub(1);
                if !inline && !opened {
                    line(&mut out, level);
                }
                out += raw;
                mixed.pop();
                (inline, opened) = (mixed.contains(&true), false);
            }
            e => {
                if !inline {
                    line(&mut out, level);
                }
                out += raw;
                opened = matches!(e, E::Start(_));
                if opened {
                    level += 1;
                    mixed.push(false);
                }
            }
        }
    }
}

impl CellEditor {
    pub fn reload(&mut self) {
        self.src = None;
    }
    fn truncated(&self) -> bool {
        self.value.is_some() && self.len > self.bytes.len() as u64
    }
    fn set(&mut self, v: Value, len: u64) {
        self.bytes = raw(&v);
        self.text = if self.bytes.len() > MAX_EDIT { String::new() } else { text(&v) };
        self.len = len.max(self.bytes.len() as u64);
        self.dirty = false;
        self.texture = None;
        self.hex_at = 0;
        self.hex_low = false;
        self.json_error = None;
        self.mode = match &v {
            Value::Blob(b) if is_image(b) => Mode::Image,
            Value::Blob(b) if std::str::from_utf8(b).is_err() => Mode::Hex,
            Value::Text(s) if s.starts_with(['{', '[']) && s.len() < MAX_EDIT && serde_json::from_str::<serde_json::Value>(s).is_ok() => Mode::Json,
            Value::Text(s) if s.trim_start().starts_with('<') && s.trim_end().ends_with('>') && s.len() < MAX_EDIT && xml(s).is_ok() => Mode::Xml,
            _ if matches!(self.mode, Mode::Text | Mode::Hex) => self.mode,
            _ => Mode::Text,
        };
        if matches!(self.mode, Mode::Json | Mode::Xml) {
            self.pretty();
        }
        self.value = Some(v);
    }
    fn pretty(&mut self) {
        if self.mode == Mode::Xml {
            match xml(&self.text) {
                Ok(t) => {
                    self.text = t;
                    self.json_error = None;
                }
                Err(e) => self.json_error = Some(trf!("XML invalide : {e}", "Invalid XML: {e}")),
            }
            return;
        }
        match serde_json::from_str::<serde_json::Value>(&self.text) {
            Ok(j) => {
                self.text = reasonable(&self.text, serde_json::to_string_pretty(&j).unwrap_or_default());
                self.json_error = None;
            }
            Err(e) => self.json_error = Some(trf!("JSON invalide : {e}", "Invalid JSON: {e}")),
        }
    }
    fn result(&self, t: &Table, col: usize) -> Value {
        match self.mode {
            Mode::Hex | Mode::Image => match &self.value {
                Some(Value::Text(_)) => String::from_utf8(self.bytes.clone()).map_or_else(|e| Value::Blob(e.into_bytes()), Value::Text),
                _ => Value::Blob(self.bytes.clone()),
            },
            _ => match &self.value {
                Some(Value::Blob(_)) => Value::Blob(self.text.clone().into_bytes()),
                v => view::typed(&t.columns[col], &v.as_ref().map_or(Cell::Null, |v| Cell::from_ref(v.into())), &self.text),
            },
        }
    }
}

fn load(db: &Db, s: &Src) -> Job<(Value, u64)> {
    match s.clone() {
        Src::Table(t, k, col) => {
            let big = db.browse.current().and_then(|c| match c.3 {
                Cell::Big { len, text, .. } if len > MAX_LOAD => Some((len, text)),
                _ => None,
            });
            db.engine.read_quiet(move |c, _| match (big, &k) {
                (Some((len, text)), RowKey::Rowid(r)) => {
                    let b = view::read_prefix(c, &t, *r, col, MAX_EDIT)?;
                    Ok((if text { Value::Text(String::from_utf8_lossy(&b).into()) } else { Value::Blob(b) }, len))
                }
                _ => view::cell_value(c, &t, &k, col).map(|v| (v, 0)),
            })
        }
        Src::Result(sp, r, c) => crate::db::engine::background("", move |_| Ok((sp.full_row(r)?.into_iter().nth(c).unwrap_or(Value::Null), 0))),
    }
}

fn export(db: &Db, sh: &mut Sh, s: &Src, ext: &str) {
    let Some(p) = rfd::FileDialog::new().set_title(tr("Exporter la valeur")).set_file_name(trf!("valeur.{ext}", "value.{ext}")).save_file() else { return };
    let done = |app: &mut super::App, r: Res<()>| match r {
        Ok(()) => app.sh.ok(tr("Valeur exportée")),
        Err(e) => app.sh.err(e.0),
    };
    let job = match s.clone() {
        Src::Table(t, k, col) => db.engine.read(tr("Export de la valeur"), move |c, _| Ok(std::fs::write(&p, raw(&view::cell_value(c, &t, &k, col)?))?)),
        Src::Result(sp, r, c) => crate::db::engine::background("Export", move |_| Ok(std::fs::write(&p, raw(&sp.full_row(r)?[c]))?)),
    };
    sh.then(job, done);
}

pub fn ui(ui: &mut Ui, db: &mut Db, sh: &mut Sh, tab: Tab) {
    let (src, now) = match tab {
        Tab::Sql => db.sql.current().map(|(s, r, c)| {
            let v = s.rows(r, 1).ok().and_then(|v| v.first()?.cells.get(c)?.full());
            (Src::Result(s, r, c), v)
        }),
        _ => db.browse.current().map(|(t, k, c, v)| (Src::Table(t, k, c), v.full())),
    }
    .unzip();
    let now = now.flatten();
    let ed = &mut db.cell;
    if src != ed.src {
        if let (true, Some(Src::Table(t, k, c))) = (ed.dirty, ed.src.clone()) {
            let v = ed.result(&t, c);
            ed.dirty = false;
            browse::set_cell(sh, t, k, c, v, true);
        }
        *ed = CellEditor { mode: ed.mode, src: src.clone(), ..Default::default() };
        if let Some(s) = src.as_ref().filter(|_| now.is_none()) {
            let j = load(db, s);
            db.cell.job = Some(j);
        }
    }
    let ed = &mut db.cell;
    if let Some(v) = now.filter(|v| !ed.dirty && ed.value.as_ref() != Some(v)) {
        ed.job = None;
        ed.set(v, 0);
    }
    if let Some(r) = ed.job.as_ref().and_then(Job::poll) {
        ed.job = None;
        match r {
            Ok((v, len)) => ed.set(v, len),
            Err(e) => ed.error = Some(e.0),
        }
    }
    let Some(src) = src else {
        theme::empty(ui, Icon::Edit, tr("Aucune cellule choisie"), tr("Sélectionnez une cellule pour voir et modifier sa valeur."));
        return;
    };
    if let Some(e) = &ed.error {
        ui.colored_label(theme::bad(), e);
        return;
    }
    let Some(value) = ed.value.as_ref() else {
        ui.spinner();
        return;
    };
    let kind = match value {
        Value::Null => "NULL",
        Value::Integer(_) => tr("Entier"),
        Value::Real(_) => tr("Réel"),
        Value::Text(_) => tr("Texte"),
        Value::Blob(_) => "BLOB",
    };
    let is_blob = matches!(value, Value::Blob(_));
    let truncated = ed.truncated();
    let target = match &src {
        Src::Table(t, k, c) if !db.engine.spec().readonly && t.can_update() && !t.columns[*c].generated() => Some((t.clone(), k.clone(), *c)),
        _ => None,
    };
    let title = match &src {
        Src::Table(t, _, c) => t.columns[*c].name.clone(),
        Src::Result(s, _, c) => s.columns.get(*c).cloned().unwrap_or_default(),
    };
    ui.horizontal(|ui| {
        ui.strong(title);
        ui.weak(format!("{kind} · {}", human(ed.len)));
        if ed.dirty {
            ui.colored_label(theme::warn(), tr("modifié"));
        }
    });
    ui.horizontal(|ui| {
        for (m, l) in [(Mode::Text, tr("Texte")), (Mode::Json, "JSON"), (Mode::Xml, "XML"), (Mode::Hex, tr("Hexa")), (Mode::Image, "Image")] {
            if ui.selectable_label(ed.mode == m, l).clicked() && ed.mode != m {
                if m == Mode::Hex || m == Mode::Image {
                    if ed.dirty && matches!(ed.mode, Mode::Text | Mode::Json | Mode::Xml) {
                        ed.bytes = ed.text.clone().into_bytes();
                    }
                } else if ed.dirty && ed.mode == Mode::Hex {
                    ed.text = String::from_utf8_lossy(&ed.bytes).into();
                }
                ed.mode = m;
                if matches!(m, Mode::Json | Mode::Xml) && ed.bytes.len() <= MAX_EDIT {
                    ed.pretty();
                }
            }
        }
    });
    let mut apply: Option<Value> = None;
    let mut save_as = None;
    ui.horizontal(|ui| {
        if let Some((t, _, c)) = &target {
            if (if ed.dirty && !truncated { theme::primary(ui, true, tr("Appliquer")) } else { ui.add_enabled(false, Button::new(tr("Appliquer"))) }).on_hover_text(tr("Ctrl+Entrée")).clicked() || ed.dirty && !truncated && ui.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::Enter)) {
                apply = Some(ed.result(t, *c));
            }
            if ui.button("NULL").clicked() {
                apply = Some(Value::Null);
            }
            if ui.button(tr("Importer…")).on_hover_text(tr("Remplacer par le contenu d'un fichier")).clicked() {
                if let Some(p) = rfd::FileDialog::new().set_title(tr("Importer une valeur")).pick_file() {
                    match std::fs::read(&p) {
                        Ok(b) if b.len() > 1_000_000_000 => sh.err(tr("SQLite limite une valeur à 1 Go")),
                        Ok(b) => {
                            let txt = matches!(ed.mode, Mode::Text | Mode::Json | Mode::Xml);
                            apply = Some(match String::from_utf8(b) {
                                Ok(s) if txt => Value::Text(s),
                                Ok(s) => Value::Blob(s.into_bytes()),
                                Err(e) => Value::Blob(e.into_bytes()),
                            });
                        }
                        Err(e) => sh.err(e.to_string()),
                    }
                }
            }
        }
        if ui.button(tr("Exporter…")).clicked() {
            let ext = image::guess_format(&ed.bytes).ok().and_then(|f| f.extensions_str().first().copied()).unwrap_or(match ed.mode {
                Mode::Json => "json",
                Mode::Xml => "xml",
                _ if is_blob => "bin",
                _ => "txt",
            });
            save_as = Some(ext);
        }
    });
    if let Some(x) = save_as {
        export(db, sh, &src, x);
    }
    let ed = &mut db.cell;
    if truncated {
        ui.colored_label(theme::warn(), trf!("Valeur de {} : seul le début est affiché. L'export et l'import portent sur la valeur entière.", "{} value: only the beginning is shown. Export and import work on the whole value.", human(ed.len)));
    }
    let can_edit = target.is_some() && !truncated;
    match ed.mode {
        Mode::Text | Mode::Json | Mode::Xml => {
            if ed.bytes.len() > MAX_EDIT || truncated {
                ui.weak(tr("Texte trop long pour être modifié ici : exportez-le, modifiez-le puis réimportez-le."));
                let h = ui.text_style_height(&TextStyle::Monospace);
                const W: usize = 120;
                let n = ed.bytes.len().div_ceil(W);
                ScrollArea::both().auto_shrink(false).show_rows(ui, h, n, |ui, r| {
                    for i in r {
                        let s = String::from_utf8_lossy(&ed.bytes[i * W..((i + 1) * W).min(ed.bytes.len())]).replace(['\n', '\r', '\t'], " ");
                        ui.add(Label::new(RichText::new(s).monospace()).extend());
                    }
                });
            } else {
                if let Some(e) = &ed.json_error {
                    ui.colored_label(theme::warn(), e);
                }
                let (json, is_xml) = (ed.mode == Mode::Json, ed.mode == Mode::Xml);
                ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
                    let mut te = TextEdit::multiline(&mut ed.text).desired_width(f32::INFINITY).desired_rows(12).interactive(true);
                    if json || is_xml {
                        te = te.code_editor();
                    }
                    let hint = if matches!(ed.value, Some(Value::Null)) { "NULL" } else { "" };
                    let r = ui.add_enabled(can_edit, te.hint_text(hint));
                    if r.changed() {
                        ed.dirty = true;
                        if json {
                            ed.json_error = serde_json::from_str::<serde_json::Value>(&ed.text).err().map(|e| trf!("JSON invalide : {e}", "Invalid JSON: {e}"));
                        }
                        if is_xml {
                            ed.json_error = xml(&ed.text).err().map(|e| trf!("XML invalide : {e}", "Invalid XML: {e}"));
                        }
                    }
                });
            }
        }
        Mode::Hex => hex(ui, ed, can_edit),
        Mode::Image => {
            if ed.texture.is_none() {
                match image::ImageReader::new(std::io::Cursor::new(&ed.bytes)).with_guessed_format().map_err(|e| e.to_string()).and_then(|mut r| {
                    let mut l = image::Limits::default();
                    l.max_alloc = Some(512 << 20);
                    r.limits(l);
                    r.decode().map_err(|e| e.to_string())
                }) {
                    Ok(i) => {
                        let max = ui.input(|i| i.max_texture_side) as u32;
                        let i = if i.width().max(i.height()) > max { i.thumbnail(max, max) } else { i }.to_rgba8();
                        let c = ColorImage::from_rgba_unmultiplied([i.width() as usize, i.height() as usize], &i);
                        ed.texture = Some(ui.ctx().load_texture("cellule", c, TextureOptions::LINEAR));
                    }
                    Err(_) => {
                        ui.weak(tr("Ce contenu n'est pas une image reconnue (PNG, JPEG, GIF, BMP, WebP)."));
                        return finish(sh, target, apply);
                    }
                }
            }
            if let Some(t) = &ed.texture {
                ui.weak(format!("{} × {}", t.resolution()[0], t.resolution()[1]));
                ui.add(Image::new(t).max_size(ui.available_size()).shrink_to_fit());
            }
        }
    }
    finish(sh, target, apply);
    if db.cell.job.is_some() {
        ui.ctx().request_repaint();
    }
}
fn finish(sh: &mut Sh, target: Option<(Arc<Table>, RowKey, usize)>, v: Option<Value>) {
    if let (Some((t, k, c)), Some(v)) = (target, v) {
        browse::set_cell(sh, t, k, c, v, true);
        sh.cmd(|app| {
            if let Some(db) = &mut app.db {
                db.cell.dirty = false;
            }
        });
    }
}

fn hex(ui: &mut Ui, ed: &mut CellEditor, can_edit: bool) {
    ui.horizontal(|ui| {
        ui.monospace(format!("0x{:08X}", ed.hex_at));
        if can_edit {
            ui.weak(tr("Cliquez puis tapez en hexadécimal"));
            if ui.small_button(tr("Insérer")).clicked() {
                ed.bytes.insert(ed.hex_at.min(ed.bytes.len()), 0);
                ed.dirty = true;
            }
            if ui.add_enabled(ed.hex_at < ed.bytes.len(), Button::new(tr("Retirer")).small()).clicked() {
                ed.bytes.remove(ed.hex_at);
                ed.dirty = true;
            }
        }
    });
    let font = TextStyle::Monospace.resolve(ui.style());
    let cw = ui.ctx().fonts_mut(|f| f.glyph_width(&font, '0'));
    let per = if ui.available_width() > cw * 78.0 { 16 } else { 8 };
    let h = ui.text_style_height(&TextStyle::Monospace) + 2.0;
    let n = ed.bytes.len().div_ceil(per).max(1);
    let id = ui.scope_id().with("hexa");
    ScrollArea::vertical().auto_shrink(false).show_rows(ui, h, n, |ui, rows| {
        for r in rows {
            let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), h), Sense::click());
            let p = ui.painter();
            let v = ui.visuals();
            let base = r * per;
            p.text(rect.min, Align2::LEFT_TOP, format!("{base:08X}"), font.clone(), v.weak_text_color());
            let x = |i: usize| rect.left() + cw * (10.0 + i as f32 * 3.0);
            let ax = rect.left() + cw * (11.0 + per as f32 * 3.0);
            for i in 0..per {
                let Some(&b) = ed.bytes.get(base + i) else { break };
                let c = if b == 0 { v.weak_text_color() } else { v.text_color() };
                if base + i == ed.hex_at {
                    p.rect_filled(Rect::from_min_size(pos2(x(i) - 2.0, rect.top()), vec2(cw * 2.0 + 4.0, h)), 2.0, v.selection.bg_fill);
                    p.rect_filled(Rect::from_min_size(pos2(ax + cw * i as f32, rect.top()), vec2(cw, h)), 0.0, v.selection.bg_fill);
                }
                p.text(pos2(x(i), rect.top()), Align2::LEFT_TOP, format!("{b:02X}"), font.clone(), c);
                let a = if (32..127).contains(&b) { b as char } else { '·' };
                p.text(pos2(ax + cw * i as f32, rect.top()), Align2::LEFT_TOP, a, font.clone(), c);
            }
            if let Some(pos) = resp.interact_pointer_pos().filter(|_| resp.clicked()) {
                let i = if pos.x >= ax { (pos.x - ax) / cw } else { (pos.x - x(0)) / (cw * 3.0) }.max(0.0) as usize;
                ed.hex_at = (base + i.min(per - 1)).min(ed.bytes.len());
                ed.hex_low = false;
                ui.memory_mut(|m| m.request_focus(id));
            }
        }
    });
    let f = ui.interact(Rect::from_min_size(ui.max_rect().left_top(), Vec2::ZERO), id, Sense::focusable_noninteractive());
    if !f.has_focus() {
        return;
    }
    ui.memory_mut(|m| m.set_focus_lock_filter(id, EventFilter { tab: false, horizontal_arrows: true, vertical_arrows: true, escape: false }));
    for e in ui.input(|i| i.events.clone()) {
        match e {
            Event::Text(s) if can_edit => {
                for d in s.chars().filter_map(|c| c.to_digit(16)) {
                    if ed.hex_at == ed.bytes.len() {
                        ed.bytes.push(0);
                    }
                    let b = &mut ed.bytes[ed.hex_at];
                    *b = if ed.hex_low { *b & 0xF0 | d as u8 } else { *b & 0x0F | (d as u8) << 4 };
                    ed.hex_at += usize::from(ed.hex_low);
                    ed.hex_low = !ed.hex_low;
                    ed.dirty = true;
                }
            }
            Event::Key { key, pressed: true, .. } => {
                let at = ed.hex_at;
                ed.hex_at = match key {
                    Key::ArrowLeft => at.saturating_sub(1),
                    Key::ArrowRight => at + 1,
                    Key::ArrowUp => at.saturating_sub(per),
                    Key::ArrowDown => at + per,
                    _ => continue,
                }
                .min(ed.bytes.len());
                ed.hex_low = false;
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn mise_en_forme_xml() {
        let x = "<?xml version=\"1.0\"?><a k=\"1 &lt; 2\"><b>é &amp; <i>mixte</i> fin</b><c/><!-- n --><d></d><e><![CDATA[<x>]]></e></a>";
        let p = super::xml(x).unwrap();
        assert_eq!(p, "<?xml version=\"1.0\"?>\n<a k=\"1 &lt; 2\">\n  <b>é &amp; <i>mixte</i> fin</b>\n  <c/>\n  <!-- n -->\n  <d></d>\n  <e><![CDATA[<x>]]></e>\n</a>");
        assert_eq!(super::xml(&p).unwrap(), p);
        assert!(super::xml("<a><b></a>").is_err());
    }
}
