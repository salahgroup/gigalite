use crate::lang::{tr, trf};
use crate::db::{Cell, Row};
use egui::text::{LayoutJob, TextWrapping};
use egui::*;
use std::sync::Arc;

pub struct Col {
    pub name: String,
    pub tip: String,
    pub key: bool,
    pub sort: Option<(usize, bool)>,
}

#[derive(Default)]
pub struct Editing {
    pub row: u64,
    pub col: usize,
    pub text: String,
    fresh: bool,
}

#[derive(Default)]
pub struct GridState {
    pub top: f64,
    left: f32,
    pub widths: Vec<f32>,
    sized: bool,
    pub anchor: (u64, usize),
    pub cur: (u64, usize),
    pub active: bool,
    pub edit: Option<Editing>,
    pub order: Vec<usize>,
    pub frozen: usize,
    pub visible_rows: u64,
    bar_grab: Option<f32>,
    hbar_grab: Option<f32>,
    focus_next: bool,
    seen: Option<(Id, f64, f32)>,
    ready: Option<(u64, bool)>,
}

pub enum Act {
    Sort { col: usize, add: bool },
    Commit { row: u64, col: usize, text: String },
    OpenEditor,
    Moved,
    Copy { headers: bool },
    Paste(String),
    Clear,
    Follow { row: u64, col: usize },
    Filter,
}

pub struct GridSpec<'a> {
    pub id: &'a str,
    pub cols: &'a [Col],
    pub rows: u64,
    pub row_height: f32,
    pub editable: bool,
    pub get: &'a mut dyn FnMut(u64) -> Option<Arc<Row>>,
    pub label: &'a dyn Fn(u64) -> String,
    pub style: &'a dyn Fn(usize, &Cell) -> (Option<Color32>, Option<Color32>),
    pub format: &'a dyn Fn(u64, usize, &Cell) -> Option<String>,
    pub filters: Option<&'a mut Vec<String>>,
}
pub struct GridOutput {
    pub actions: Vec<Act>,
    pub body: Response,
    pub headers: Vec<(usize, Response)>,
}

const BAR: f32 = 13.0;

impl GridState {
    pub fn reset(&mut self, n: usize) {
        *self = GridState { order: (0..n).collect(), widths: vec![120.0; n], ..Default::default() };
    }
    pub fn col(&self) -> Option<usize> {
        self.order.get(self.cur.1).copied()
    }
    pub fn selection(&self) -> (u64, u64, usize, usize) {
        let (a, c) = (self.anchor, self.cur);
        (a.0.min(c.0), a.0.max(c.0), a.1.min(c.1), a.1.max(c.1))
    }
    pub fn go(&mut self, row: u64) {
        self.cur.0 = row;
        self.anchor = self.cur;
        self.active = true;
        self.top = (row as f64 - (self.visible_rows / 2) as f64).max(0.0);
        self.focus_next = true;
    }
    pub fn select_row(&mut self, row: u64) {
        self.anchor = (row, 0);
        self.cur = (row, self.order.len().saturating_sub(1));
        self.active = true;
    }
    pub fn select_all(&mut self, rows: u64) {
        self.anchor = (0, 0);
        self.cur = (rows.saturating_sub(1), self.order.len().saturating_sub(1));
        self.active = true;
    }
    fn reveal(&mut self, page: f64) {
        let r = self.cur.0 as f64;
        if r < self.top {
            self.top = r;
        } else if r > self.top + page - 1.0 {
            self.top = r - page + 1.0;
        }
    }
    fn travel(&mut self, key: Key, m: Modifiers, rows: u64) -> bool {
        let Some((_, page, width)) = self.seen.filter(|_| rows > 0 && !self.order.is_empty()) else { return false };
        let (last_r, last_c) = (rows - 1, self.order.len() - 1);
        let (r, c) = self.cur;
        let pg = page as u64;
        let to = match key {
            Key::ArrowDown => (r.saturating_add(1), c),
            Key::ArrowUp => (r.saturating_sub(1), c),
            Key::ArrowRight => (r, c + 1),
            Key::ArrowLeft => (r, c.saturating_sub(1)),
            Key::PageDown => (r.saturating_add(pg), c),
            Key::PageUp => (r.saturating_sub(pg), c),
            Key::Home => (if m.command { 0 } else { r }, if m.command { c } else { 0 }),
            Key::End => (if m.command { last_r } else { r }, if m.command { c } else { last_c }),
            Key::Tab => (r, if m.shift { c.saturating_sub(1) } else { c + 1 }),
            _ => return false,
        };
        self.cur = (to.0.min(last_r), to.1.min(last_c));
        if !m.shift || key == Key::Tab {
            self.anchor = self.cur;
        }
        self.active = true;
        self.ready.get_or_insert((u64::MAX, false));
        self.reveal(page.floor());
        let x0: f32 = self.order[..self.cur.1].iter().map(|&c| self.widths[c]).sum();
        let w = self.widths[self.order[self.cur.1]];
        if self.cur.1 >= self.frozen {
            let fz: f32 = self.order[..self.frozen.min(self.order.len())].iter().map(|&c| self.widths[c]).sum();
            self.left = self.left.min(x0 - fz).max(x0 + w - width);
        }
        true
    }
    pub fn early(&mut self, ctx: &Context, rows: u64) {
        let focused = ctx.memory(|m| m.focused());
        if self.edit.is_some() || focused.is_none() || self.seen.map(|s| s.0) != focused {
            return;
        }
        ctx.input_mut(|i| {
            let mut open = true;
            i.events.retain(|e| match e {
                Event::Key { key, pressed: true, modifiers, .. } if open => {
                    open = self.travel(*key, *modifiers, rows);
                    !open
                }
                Event::Text(_) | Event::Paste(_) | Event::Copy => {
                    open = false;
                    true
                }
                _ => true,
            });
        });
    }
    pub fn begin_edit(&mut self, text: String) {
        if let Some(col) = self.col() {
            self.edit = Some(Editing { row: self.cur.0, col, text, fresh: true });
        }
    }
}

fn cell_job(text: String, color: Color32, font: &FontId, italics: bool, width: f32) -> LayoutJob {
    let mut j = LayoutJob::single_section(text, TextFormat { font_id: font.clone(), color, italics, ..Default::default() });
    j.wrap = TextWrapping { max_width: width, max_rows: 1, break_anywhere: true, overflow_character: Some('…') };
    j
}

fn job(ui: &Ui, g: &mut GridSpec<'_>, r: u64, c: usize, cell: &Cell, w: f32) -> (LayoutJob, bool, Color32) {
    let vis = ui.visuals();
    let custom = (g.format)(r, c, cell);
    let (color, it) = match cell {
        Cell::Null => (vis.weak_text_color(), true),
        Cell::Blob(_) | Cell::Big { text: false, .. } => (vis.hyperlink_color, true),
        _ => (vis.text_color(), false),
    };
    let right = cell.is_numeric() && custom.is_none();
    let font = TextStyle::Body.resolve(ui.style());
    let j = cell_job(custom.unwrap_or_else(|| cell.short()), (g.style)(c, cell).1.unwrap_or(color), &font, it, (w - 12.0).max(4.0));
    (j, right, color)
}

fn scrollbar(ui: &Ui, id: Id, track: Rect, vertical: bool, pos: &mut f64, page: f64, total: f64, grab: &mut Option<f32>) {
    let max = (total - page).max(0.0);
    let v = ui.visuals();
    ui.painter().rect_filled(track, 0.0, v.extreme_bg_color);
    if max <= 0.0 {
        *pos = 0.0;
        return;
    }
    let len = if vertical { track.height() } else { track.width() };
    let thumb = ((page / total) as f32 * len).clamp(28.0_f32.min(len), len);
    let free = (len - thumb).max(1.0);
    let at = (*pos / max) as f32 * free;
    let start = if vertical { track.top() } else { track.left() };
    let r = ui.interact(track, id, Sense::click_and_drag());
    if let Some(p) = r.interact_pointer_pos().filter(|_| r.is_pointer_button_down_on() || r.dragged()) {
        let p = if vertical { p.y } else { p.x } - start;
        let g = *grab.get_or_insert_with(|| if p >= at && p <= at + thumb { p - at } else { thumb / 2.0 });
        *pos = f64::from(((p - g) / free).clamp(0.0, 1.0)) * max;
    } else {
        *grab = None;
    }
    let at = (*pos / max) as f32 * free + start;
    let t = if vertical { Rect::from_min_size(pos2(track.left() + 2.0, at), vec2(track.width() - 4.0, thumb)) } else { Rect::from_min_size(pos2(at, track.top() + 2.0), vec2(thumb, track.height() - 4.0)) };
    let c = if r.dragged() || r.hovered() { v.widgets.hovered.fg_stroke.color.gamma_multiply(0.6) } else { v.widgets.inactive.fg_stroke.color.gamma_multiply(0.35) };
    ui.painter().rect_filled(t, 4.0, c);
}

pub fn show(ui: &mut Ui, st: &mut GridState, mut g: GridSpec<'_>) -> GridOutput {
    let id = ui.scope_id().with(g.id);
    let mut acts = vec![];
    let n = g.cols.len();
    if st.widths.len() != n || st.order.iter().any(|&c| c >= n) {
        st.reset(n);
    }
    let font = TextStyle::Body.resolve(ui.style());
    let head_font = FontId::new(font.size, FontFamily::Proportional);
    let full = ui.available_rect_before_wrap();
    ui.allocate_rect(full, Sense::hover());
    let rh = g.row_height.max(16.0);
    let filter_h = if g.filters.is_some() { rh + 4.0 } else { 0.0 };
    let head_h = rh + 4.0 + filter_h;
    let sample = (g.label)((st.top as u64 + st.visible_rows).min(g.rows.max(1) - 1));
    let gutter = (sample.chars().count() as f32 * font.size * 0.58 + 16.0).max(40.0);
    let body = Rect::from_min_max(full.min + vec2(gutter, head_h), full.max - vec2(BAR, BAR));
    if body.width() < 20.0 || body.height() < 20.0 {
        let body = ui.interact(full, id, Sense::click());
        return GridOutput { actions: acts, body, headers: vec![] };
    }
    let page = f64::from(body.height() / rh);
    st.visible_rows = page.ceil() as u64;
    st.seen = Some((id, page, body.width()));
    let vis = ui.visuals().clone();
    let bg = vis.extreme_bg_color;
    let faint = vis.faint_bg_color;
    let line = Stroke::new(1.0, vis.widgets.noninteractive.bg_stroke.color.gamma_multiply(0.7));
    let accent = vis.hyperlink_color;
    let text_color = vis.text_color();
    ui.painter().rect_filled(full, 0.0, bg);

    if !st.sized && (g.get)(st.top as u64).is_some() {
        st.sized = true;
        let mut w: Vec<f32> = g.cols.iter().map(|c| c.name.chars().count() as f32 * font.size * 0.58 + 38.0).collect();
        for r in 0..g.rows.min(40) {
            if let Some(row) = (g.get)(r) {
                for (i, c) in row.cells.iter().enumerate().take(n) {
                    w[i] = w[i].max(c.short().chars().count() as f32 * font.size * 0.55 + 18.0);
                }
            }
        }
        for (i, _) in g.cols.iter().enumerate().filter(|c| c.1.key) {
            w[i] = w[i].max((g.rows.to_string().len() + 1) as f32 * font.size * 0.58 + 18.0);
        }
        st.widths = w.into_iter().map(|w| w.clamp(56.0, 340.0)).collect();
    }

    let resp = ui.interact(body, id, Sense::click_and_drag());
    resp.widget_info(|| WidgetInfo::labeled(Role::Table, true, trf!("Grille {}", "Grid {}", g.id)));
    if st.focus_next && g.rows > 0 {
        st.focus_next = false;
        resp.request_focus();
    }
    let total_w: f32 = st.order.iter().map(|&c| st.widths[c]).sum();
    let hovered = ui.rect_contains_pointer(full);
    if hovered && st.edit.is_none() {
        let d = ui.input(|i| i.smooth_scroll_delta());
        st.top -= f64::from(d.y / rh);
        st.left -= d.x;
    }

    let focus = resp.has_focus() && st.edit.is_none();
    if resp.has_focus() {
        ui.memory_mut(|m| m.set_focus_lock_filter(id, EventFilter { tab: true, horizontal_arrows: true, vertical_arrows: true, escape: false }));
    }
    if focus && g.rows > 0 && !st.order.is_empty() {
        let events = ui.input(|i| i.events.clone());
        for e in events {
            if let Some(edit) = &mut st.edit {
                if let Event::Text(s) = e {
                    edit.text += &s;
                }
                continue;
            }
            match e {
                Event::Copy => acts.push(Act::Copy { headers: ui.input(|i| i.modifiers.shift) }),
                Event::Paste(s) if g.editable => acts.push(Act::Paste(s)),
                Event::Text(s) if g.editable && st.active && !s.trim().is_empty() => {
                    st.begin_edit(s);
                }
                Event::Key { key, pressed: true, repeat, modifiers: m, .. } => {
                    if st.travel(key, m, g.rows) {
                        acts.push(Act::Moved);
                        continue;
                    }
                    match key {
                        Key::Enter | Key::F2 if st.active && !repeat => request_edit(st, &mut g, &mut acts),
                        Key::Delete if g.editable && st.active => acts.push(Act::Clear),
                        Key::A if m.command => st.select_all(g.rows),
                        _ => {}
                    }
                }
                _ => {}
            }
        }
    }

    let vtrack = Rect::from_min_max(pos2(body.right(), full.top() + head_h), pos2(full.right(), body.bottom()));
    scrollbar(ui, id.with("v"), vtrack, true, &mut st.top, page, g.rows as f64, &mut st.bar_grab);
    let htrack = Rect::from_min_max(pos2(body.left(), body.bottom()), pos2(body.right(), full.bottom()));
    let mut left = f64::from(st.left);
    scrollbar(ui, id.with("h"), htrack, false, &mut left, f64::from(body.width()), f64::from(total_w), &mut st.hbar_grab);
    st.left = (left as f32).clamp(0.0, (total_w - body.width()).max(0.0));
    st.top = st.top.clamp(0.0, (g.rows as f64 - page + 0.5).max(0.0));

    let frozen = st.frozen.min(st.order.len());
    let mut x = body.left();
    let mut lay: Vec<(usize, usize, f32, f32, bool)> = vec![];
    for (k, &c) in st.order.iter().enumerate() {
        let w = st.widths[c];
        let fz = k < frozen;
        let px = if fz { x } else { x - st.left };
        if px < body.right() && px + w > body.left() {
            lay.push((k, c, px, w, fz));
        }
        x += w;
    }
    let edge = body.left() + st.order[..frozen].iter().map(|&c| st.widths[c]).sum::<f32>();
    let clip = |fz: bool| if fz { body } else { Rect::from_min_max(pos2(edge.min(body.right()), body.top()), body.max) };
    let first = st.top.floor() as u64;
    let off = (st.top.fract() as f32) * rh;
    let hit = |p: Pos2| -> Option<(u64, usize)> {
        let r = first + ((p.y - body.top() + off).max(0.0) / rh) as u64;
        let c = lay.iter().find(|l| l.4 && p.x >= l.2 && p.x < l.2 + l.3).or_else(|| lay.iter().find(|l| !l.4 && p.x >= l.2 && p.x < l.2 + l.3 && p.x >= edge));
        (r < g.rows).then_some(())?;
        c.map(|c| (r, c.0))
    };

    let mods = ui.input(|i| i.modifiers);
    if resp.is_pointer_button_down_on() || resp.clicked() || resp.secondary_clicked() {
        if let Some((r, c)) = resp.interact_pointer_pos().and_then(hit) {
            let press = ui.input(|i| i.pointer.any_pressed()) || resp.secondary_clicked();
            let (r0, r1, c0, c1) = st.selection();
            let inside = st.active && (r0..=r1).contains(&r) && (c0..=c1).contains(&c);
            if !(ui.input(|i| i.pointer.secondary_down()) || resp.secondary_clicked()) || !inside {
                if st.edit.is_none() {
                    if press && !mods.shift {
                        st.anchor = (r, c);
                    }
                    if st.cur != (r, c) || press {
                        st.cur = (r, c);
                        st.active = true;
                        acts.push(Act::Moved);
                    }
                }
            }
            if press && mods.command {
                acts.push(Act::Follow { row: r, col: st.order[c] });
            }
        }
        if st.edit.is_none() {
            resp.request_focus();
        }
        if let Some(p) = resp.interact_pointer_pos().filter(|_| resp.dragged()) {
            if p.y > body.bottom() {
                st.top += 0.6;
                st.cur.0 = (st.cur.0 + 1).min(g.rows.saturating_sub(1));
                ui.ctx().request_repaint();
            } else if p.y < body.top() {
                st.top = (st.top - 0.6).max(0.0);
                st.cur.0 = st.cur.0.saturating_sub(1);
                ui.ctx().request_repaint();
            }
        }
    }
    if resp.double_clicked() {
        request_edit(st, &mut g, &mut acts);
    }

    let sel = st.selection();
    let rows_visible = (page.ceil() as u64 + 1).min(g.rows.saturating_sub(first));
    let p_all = ui.painter().with_clip_rect(body);
    let pg = ui.painter().with_clip_rect(Rect::from_min_max(pos2(full.left(), body.top()), pos2(body.left(), body.bottom())));
    pg.rect_filled(pg.clip_rect(), 0.0, vis.panel_fill);
    for k in 0..rows_visible {
        let r = first + k;
        let y = body.top() + k as f32 * rh - off;
        let rr = Rect::from_min_size(pos2(body.left(), y), vec2(body.width(), rh));
        if r % 2 == 1 {
            p_all.rect_filled(rr, 0.0, faint);
        }
        let in_sel = st.active && (sel.0..=sel.1).contains(&r);
        pg.text(pos2(body.left() - 8.0, y + rh / 2.0), Align2::RIGHT_CENTER, (g.label)(r), FontId::new(font.size * 0.9, FontFamily::Proportional), if in_sel { accent } else { vis.weak_text_color() });
        let row = (g.get)(r);
        for &(pos, c, px, w, fz) in &lay {
            let rect = Rect::from_min_size(pos2(px, y), vec2(w, rh));
            let p = ui.painter().with_clip_rect(rect.intersect(clip(fz)));
            let selected = in_sel && (sel.2..=sel.3).contains(&pos);
            let Some(cell) = row.as_ref().and_then(|r| r.cells.get(c)) else {
                p.rect_filled(Rect::from_min_size(rect.min + vec2(8.0, rh / 2.0 - 3.0), vec2((w - 16.0).max(4.0) * 0.5, 6.0)), 3.0, faint.gamma_multiply(2.0));
                continue;
            };
            let (cbg, _) = (g.style)(c, cell);
            if let Some(b) = cbg {
                p.rect_filled(rect, 0.0, b);
            }
            if selected {
                p.rect_filled(rect, 0.0, vis.selection.bg_fill.gamma_multiply(0.55));
            }
            let (j, right, color) = job(ui, &mut g, r, c, cell, w);
            let galley = p.layout_job(j);
            let gx = if right { rect.right() - 6.0 - galley.size().x } else { rect.left() + 6.0 };
            p.galley(pos2(gx, y + (rh - galley.size().y) / 2.0), galley, color);
            p.vline(rect.right() - 0.5, rect.y_range(), line);
        }
        p_all.hline(body.x_range(), y + rh - 0.5, line);
    }
    if let Some((at, full)) = st.ready {
        let next = (first, at == first && (0..rows_visible).all(|k| (g.get)(first + k).is_some()));
        if next.1 {
            for r in (first.saturating_sub(page as u64)..first).chain(first + rows_visible..(first + rows_visible + page as u64).min(g.rows)) {
                let Some(row) = (g.get)(r) else { continue };
                for &(_, c, _, w, _) in &lay {
                    if let Some(cell) = row.cells.get(c) {
                        let _ = ui.painter().layout_job(job(ui, &mut g, r, c, cell, w).0);
                    }
                }
            }
        }
        if !(full && next.1) {
            ui.ctx().request_repaint();
        }
        st.ready = Some(next);
    }
    if st.active && st.cur.0 >= first && st.cur.0 < first + rows_visible {
        if let Some(l) = lay.iter().find(|l| l.0 == st.cur.1) {
            let rect = Rect::from_min_size(pos2(l.2, body.top() + (st.cur.0 - first) as f32 * rh - off), vec2(l.3, rh));
            ui.painter().with_clip_rect(clip(l.4)).rect_stroke(rect.shrink(0.5), 0.0, Stroke::new(if resp.has_focus() || st.edit.is_some() { 2.0 } else { 1.0 }, accent), StrokeKind::Inside);
        }
    }
    if g.rows == 0 {
        p_all.text(body.center_top() + vec2(0.0, 40.0), Align2::CENTER_CENTER, if g.filters.as_ref().is_some_and(|f| f.iter().any(|x| !x.trim().is_empty())) { tr("Aucune ligne ne correspond aux filtres") } else { tr("Aucune ligne") }, font.clone(), vis.weak_text_color());
    }

    let gr = ui.interact(pg.clip_rect(), id.with("gutter"), Sense::click_and_drag());
    if gr.is_pointer_button_down_on() || gr.clicked() {
        if let Some(p) = gr.interact_pointer_pos() {
            let r = (first + ((p.y - body.top() + off).max(0.0) / rh) as u64).min(g.rows.saturating_sub(1));
            if ui.input(|i| i.pointer.any_pressed()) && !mods.shift {
                st.select_row(r);
            } else {
                st.anchor.1 = 0;
                st.cur = (r, st.order.len().saturating_sub(1));
            }
            st.active = g.rows > 0;
            resp.request_focus();
            acts.push(Act::Moved);
        }
    }

    let head = Rect::from_min_max(full.min, pos2(full.right(), full.top() + head_h));
    ui.painter().rect_filled(head, 0.0, vis.widgets.noninteractive.weak_bg_fill);
    ui.painter().hline(full.x_range(), head.bottom() - 0.5, line);
    let mut headers = vec![];
    let title_h = head_h - filter_h;
    for &(_, c, px, w, fz) in lay.iter().rev() {
        let area = clip(fz).with_min_y(full.top()).with_max_y(head.bottom());
        let rect = Rect::from_min_size(pos2(px, full.top()), vec2(w, title_h));
        let shown = rect.intersect(area);
        if shown.width() < 2.0 {
            continue;
        }
        let col = &g.cols[c];
        let r = ui.interact(shown, id.with(("head", c)), Sense::click());
        r.widget_info(|| WidgetInfo::labeled(Role::Button, true, trf!("Colonne {}", "Column {}", col.name)));
        let p = ui.painter().with_clip_rect(shown);
        if r.hovered() {
            p.rect_filled(rect, 0.0, vis.widgets.hovered.weak_bg_fill);
        }
        let mut right = rect.right() - 6.0;
        if let Some((rank, desc)) = col.sort {
            let m = pos2(right - 5.0, rect.center().y);
            let s = if desc { 1.0 } else { -1.0 };
            p.add(Shape::convex_polygon(vec![m + vec2(-4.5, -2.5 * s), m + vec2(4.5, -2.5 * s), m + vec2(0.0, 3.5 * s)], accent, Stroke::NONE));
            right -= 14.0;
            if rank > 0 {
                p.text(pos2(right, rect.center().y), Align2::RIGHT_CENTER, format!("{}", rank + 1), FontId::proportional(font.size * 0.75), accent);
                right -= 10.0;
            }
        }
        let galley = p.layout_job(cell_job(col.name.clone(), if col.key { accent } else { vis.strong_text_color() }, &head_font, false, (right - rect.left() - 8.0).max(4.0)));
        p.galley(pos2(rect.left() + 6.0, rect.center().y - galley.size().y / 2.0), galley, text_color);
        ui.painter().with_clip_rect(area).vline(rect.right() - 0.5, head.y_range(), line);
        if r.clicked() {
            acts.push(Act::Sort { col: c, add: mods.shift || mods.command });
        }
        headers.push((c, r.on_hover_text(&col.tip)));
        let grip = Rect::from_min_max(pos2(rect.right() - 4.0, rect.top()), pos2(rect.right() + 4.0, rect.bottom())).intersect(area);
        if grip.width() > 1.0 {
            let h = ui.interact(grip, id.with(("grip", c)), Sense::click_and_drag()).on_hover_cursor(CursorIcon::ResizeHorizontal);
            if h.dragged() {
                st.sized = true;
                st.widths[c] = (st.widths[c] + h.drag_delta().x).clamp(30.0, 2000.0);
            }
            if h.double_clicked() {
                let mut m = p.layout_no_wrap(col.name.clone(), head_font.clone(), text_color).size().x + 34.0;
                for k in 0..rows_visible {
                    if let Some(cell) = (g.get)(first + k).as_ref().and_then(|r| r.cells.get(c)) {
                        m = m.max(p.layout_no_wrap(cell.short(), font.clone(), text_color).size().x + 14.0);
                    }
                }
                st.widths[c] = m.clamp(40.0, 900.0);
            }
        }
        if let Some(f) = g.filters.as_deref_mut() {
            f.resize(n, String::new());
            let fr = Rect::from_min_size(pos2(px + 2.0, full.top() + title_h), vec2(w - 5.0, filter_h - 3.0));
            if fr.intersect(area).width() > 14.0 {
                let active = !f[c].trim().is_empty();
                let mut child = ui.new_child(UiBuilder::new().id_salt(("filtre", c)).max_rect(fr));
                child.set_clip_rect(area.intersect(ui.clip_rect()));
                let te = TextEdit::singleline(&mut f[c]).id(id.with(("filtre", c))).hint_text(tr("Filtre")).desired_width(fr.width()).margin(Margin::symmetric(4, 1)).text_color_opt(active.then_some(accent));
                let r = child.add_sized(fr.size(), te);
                r.widget_info(|| WidgetInfo::labeled(Role::TextInput, true, trf!("Filtre {}", "Filter {}", col.name)));
                if r.changed() || r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                    acts.push(Act::Filter);
                }
            }
        }
    }
    let corner = Rect::from_min_max(full.min, pos2(body.left(), head.bottom()));
    ui.painter().rect_filled(corner, 0.0, vis.widgets.noninteractive.weak_bg_fill);
    if ui.interact(corner, id.with("coin"), Sense::click()).on_hover_text(tr("Tout sélectionner")).clicked() {
        st.select_all(g.rows);
        resp.request_focus();
    }
    if frozen > 0 {
        ui.painter().vline(edge, Rangef::new(full.top(), body.bottom()), Stroke::new(1.5, accent.gamma_multiply(0.6)));
    }

    if let Some(mut e) = st.edit.take() {
        let place = lay.iter().find(|l| l.1 == e.col).filter(|_| e.row >= first && e.row < first + rows_visible.max(1));
        let (enter, tab, esc) = if e.fresh { (false, false, false) } else { ui.input_mut(|i| (i.consume_key(Modifiers::NONE, Key::Enter), i.consume_key(Modifiers::NONE, Key::Tab), i.consume_key(Modifiers::NONE, Key::Escape))) };
        let mut done = enter || tab;
        if let Some(l) = place {
            let y = body.top() + (e.row - first) as f32 * rh - off;
            let rect = Rect::from_min_size(pos2(l.2, y), vec2(l.3.max(140.0), rh));
            ui.painter().rect_filled(rect, 0.0, vis.window_fill);
            let eid = id.with("edition");
            let mut child = ui.new_child(UiBuilder::new().max_rect(rect));
            let r = child.add_sized(rect.size(), TextEdit::singleline(&mut e.text).id(eid).font(font.clone()).margin(Margin::symmetric(5, 1)).cursor_at_end(true));
            if e.fresh {
                r.request_focus();
                e.fresh = false;
            } else if !r.has_focus() {
                done = true;
            }
        } else {
            done = true;
        }
        if esc {
            resp.request_focus();
        } else if done {
            acts.push(Act::Commit { row: e.row, col: e.col, text: e.text });
            if enter || tab {
                if tab {
                    st.cur.1 = (st.cur.1 + 1).min(st.order.len().saturating_sub(1));
                } else {
                    st.cur.0 = (st.cur.0 + 1).min(g.rows.saturating_sub(1));
                }
                st.anchor = st.cur;
                st.reveal(page.floor());
                resp.request_focus();
            }
        } else {
            st.edit = Some(e);
        }
    }
    if acts.iter().any(|a| matches!(a, Act::Moved)) {
        ui.ctx().request_discard("cellule choisie");
    }
    GridOutput { actions: acts, body: resp, headers }
}

fn request_edit(st: &mut GridState, g: &mut GridSpec<'_>, acts: &mut Vec<Act>) {
    let cell = st.col().and_then(|c| (g.get)(st.cur.0).and_then(|r| r.cells.get(c).cloned()));
    match cell {
        Some(Cell::Big { .. } | Cell::Blob(_)) => acts.push(Act::OpenEditor),
        Some(Cell::Text(s)) if s.contains('\n') => acts.push(Act::OpenEditor),
        Some(c) if g.editable => st.begin_edit(c.edit_text()),
        Some(_) => acts.push(Act::OpenEditor),
        None => {}
    }
}
