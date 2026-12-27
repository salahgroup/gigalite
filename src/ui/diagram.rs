use crate::lang::{tr, trf};
use super::picture::{self, esc};
use super::{Db, Sh};
use super::icons::{self, Icon};
use crate::db::count;
use crate::db::schema::{Kind, Schema};
use egui::*;

#[derive(Default)]
pub struct Diagram {
    pub stale: bool,
    boxes: Vec<Box_>,
    links: Vec<Link>,
    routes: Vec<Route>,
    moved: bool,
    zoom: f32,
    pan: Vec2,
    drag: Option<usize>,
    linked_only: bool,
    hidden: usize,
}
#[derive(Clone)]
struct Box_ {
    name: String,
    pos: Pos2,
    size: Vec2,
    gut: f32,
    cols: Vec<ColRow>,
    shown: usize,
}
#[derive(Clone)]
struct ColRow {
    name: String,
    decl: String,
    pk: bool,
    fk: Option<usize>,
    required: bool,
}
#[derive(Clone)]
struct Link {
    a: usize,
    b: usize,
    from: usize,
    to: Option<usize>,
    single: bool,
    optional: bool,
    tip: String,
}
struct Route {
    p: Pos2,
    dp: f32,
    q: Pos2,
    dq: f32,
    parts: Vec<[Pos2; 4]>,
}
const ROW: f32 = 18.0;
const HEAD: f32 = 26.0;
const STUB: f32 = 18.0;
const MAX_COLS: usize = 18;
const MAX_TABLES: usize = 400;
const INK: [&str; 8] = ["#1d4ed8", "#b45309", "#15803d", "#be185d", "#6d28d9", "#0e7490", "#b91c1c", "#4d7c0f"];
const SLATE: &str = "#475569";

fn cut(s: &str, n: usize) -> String {
    if s.chars().count() > n { s.chars().take(n - 1).chain(['…']).collect() } else { s.into() }
}
fn width(s: &str, size: f32) -> f32 {
    s.chars()
        .map(|c| match c {
            'i' | 'j' | 'l' | 'I' | '.' | ',' | ':' | '\'' | '|' | '!' => 0.29,
            'f' | 'r' | 't' | '(' | ')' | '[' | ']' | ' ' | '-' | '*' => 0.38,
            'm' | 'w' | 'M' | 'W' | '@' | '%' => 0.93,
            c if c.is_uppercase() || c == '_' => 0.69,
            c if (c as u32) > 0x2E7F => 1.05,
            _ => 0.58,
        })
        .sum::<f32>()
        * size
}
impl Box_ {
    fn new(name: String, cols: Vec<ColRow>) -> Self {
        let gut = if cols.iter().any(|c| c.pk && c.fk.is_some()) {
            56.0
        } else if cols.iter().any(|c| c.pk || c.fk.is_some()) {
            33.0
        } else {
            10.0
        };
        let w = cols.iter().map(|c| gut + width(&c.label(), 13.0) + 18.0 + width(&cut(&c.decl, 24), 11.5) + 10.0).fold(width(&cut(&name, 40), 14.5) + 24.0, f32::max);
        let shown = cols.len().min(MAX_COLS);
        let mut b = Box_ { name, pos: Pos2::ZERO, size: vec2(w.max(130.0).ceil(), 0.0), gut, cols, shown };
        b.show(shown);
        b
    }
    fn show(&mut self, n: usize) {
        self.shown = n.min(self.cols.len());
        self.size.y = HEAD + ROW * (self.shown + usize::from(self.more() > 0)) as f32 + 4.0;
    }
    fn more(&self) -> usize {
        self.cols.len() - self.shown
    }
    fn rect(&self) -> Rect {
        Rect::from_min_size(self.pos, self.size)
    }
    fn row(&self, i: Option<usize>) -> f32 {
        match i {
            Some(i) => self.pos.y + HEAD + ROW * (i.min(self.shown) as f32 + 0.5),
            None => self.pos.y + HEAD * 0.5,
        }
    }
}
impl ColRow {
    fn label(&self) -> String {
        cut(&self.name, 40) + if self.required { " *" } else { "" }
    }
}

impl Diagram {
    fn build(&mut self, s: &Schema) {
        let old: std::collections::HashMap<String, Pos2> = self.boxes.iter().map(|b| (b.name.clone(), b.pos)).collect();
        let mut t: Vec<_> = s.tables.iter().filter(|t| t.db == "main" && t.kind == Kind::Table && !t.name.starts_with("sqlite_")).collect();
        let target = |n: &str| s.tables.iter().any(|x| x.fks.iter().any(|f| f.table.eq_ignore_ascii_case(n)));
        if self.linked_only {
            t.retain(|t| !t.fks.is_empty() || target(&t.name));
        }
        if t.len() > MAX_TABLES {
            t.sort_by_key(|t| std::cmp::Reverse(t.fks.len()));
        }
        self.hidden = t.len().saturating_sub(MAX_TABLES);
        t.truncate(MAX_TABLES);
        self.boxes = t
            .iter()
            .map(|x| {
                let to = |c: &str| x.fks.iter().find(|f| f.from.iter().any(|n| n.eq_ignore_ascii_case(c))).map(|f| t.iter().position(|y| y.name.eq_ignore_ascii_case(&f.table)).unwrap_or(usize::MAX));
                let cols = x.columns.iter().map(|c| ColRow { name: c.name.clone(), decl: c.decl.clone(), pk: c.pk > 0, fk: to(&c.name), required: c.notnull }).collect();
                Box_::new(x.name.clone(), cols)
            })
            .collect();
        self.links.clear();
        for (a, x) in t.iter().enumerate() {
            for f in &x.fks {
                let Some(b) = t.iter().position(|y| y.name.eq_ignore_ascii_case(&f.table)) else { continue };
                let from: Vec<usize> = f.from.iter().filter_map(|c| x.col(c)).collect();
                let Some(&first) = from.first() else { continue };
                let keys = t[b].pk_cols();
                let to = f.to.first().and_then(|c| t[b].col(c)).or_else(|| keys.first().copied());
                let same = |v: Vec<usize>| v.len() == from.len() && from.iter().all(|c| v.contains(c));
                let single = same(x.pk_cols()) || s.indexes_of(&x.db, &x.name).any(|i| i.unique && !i.partial && same(i.columns.iter().filter_map(|c| x.col(c)).collect()));
                let target = if f.to.iter().any(|c| !c.is_empty()) { f.to.join(", ") } else { keys.iter().map(|&k| t[b].columns[k].name.as_str()).collect::<Vec<_>>().join(", ") };
                let mut tip = format!("{}({}) → {}({target})", x.name, f.from.join(", "), t[b].name);
                for (k, v) in [("ON DELETE", &f.on_delete), ("ON UPDATE", &f.on_update)] {
                    if !v.is_empty() && !v.eq_ignore_ascii_case("NO ACTION") {
                        tip += &format!("\n{k} {v}");
                    }
                }
                self.links.push(Link { a, b, from: first, to, single, optional: from.iter().any(|&c| !x.columns[c].notnull && x.columns[c].pk == 0), tip });
            }
        }
        self.layout();
        for b in &mut self.boxes {
            if let Some(p) = old.get(&b.name) {
                b.pos = *p;
            }
        }
        self.moved = true;
    }
    fn layout(&mut self) {
        self.moved = true;
        let n = self.boxes.len();
        let mut lv = vec![0usize; n];
        for _ in 0..n.min(12) {
            for &Link { a, b, .. } in &self.links {
                if a != b && lv[a] <= lv[b] && lv[b] < 10 {
                    lv[a] = lv[b] + 1;
                }
            }
        }
        let alone = |i: usize| !self.links.iter().any(|l| l.a == i || l.b == i);
        let mut cols: Vec<Vec<usize>> = vec![vec![]; 12];
        let mut lone = vec![];
        for i in 0..n {
            if alone(i) { lone.push(i) } else { cols[lv[i]].push(i) }
        }
        let mut order = vec![0.0f32; n];
        for _ in 0..4 {
            for c in &mut cols {
                for (k, &i) in c.iter().enumerate() {
                    order[i] = k as f32;
                }
            }
            for c in &mut cols {
                let score = |i: usize| {
                    let v: Vec<f32> = self.links.iter().filter_map(|l| if l.a == i { Some(order[l.b]) } else if l.b == i { Some(order[l.a]) } else { None }).collect();
                    v.iter().sum::<f32>() / v.len().max(1) as f32
                };
                c.sort_by(|&a, &b| score(a).total_cmp(&score(b)));
            }
        }
        let mut x = 30.0;
        let mut bottom = 30.0f32;
        for c in cols.iter().filter(|c| !c.is_empty()) {
            let (mut y, mut w) = (30.0, 0.0f32);
            for &i in c {
                if y > 1500.0 {
                    x += w + 50.0;
                    (y, w) = (30.0, 0.0);
                }
                self.boxes[i].pos = pos2(x, y);
                y += self.boxes[i].size.y + 26.0;
                w = w.max(self.boxes[i].size.x);
                bottom = bottom.max(y);
            }
            x += w + 110.0;
        }
        let (mut x, mut y, mut h) = (30.0, if bottom > 30.0 { bottom + 30.0 } else { 30.0 }, 0.0f32);
        let area: f32 = lone.iter().map(|&i| (self.boxes[i].size.x + 30.0) * (self.boxes[i].size.y + 26.0)).sum();
        let limit = (area * 1.9).sqrt().max(1400.0);
        for i in lone {
            if x > limit {
                x = 30.0;
                y += h + 26.0;
                h = 0.0;
            }
            self.boxes[i].pos = pos2(x, y);
            x += self.boxes[i].size.x + 30.0;
            h = h.max(self.boxes[i].size.y);
        }
    }
    fn bounds(&self) -> Rect {
        self.boxes.iter().fold(Rect::NOTHING, |r, b| r.union(b.rect()))
    }
    fn expanded(&self) -> Vec<Box_> {
        let mut all = self.boxes.clone();
        for b in &mut all {
            b.show(usize::MAX);
        }
        let mut order: Vec<usize> = (0..all.len()).collect();
        order.sort_by(|&a, &b| all[a].pos.y.total_cmp(&all[b].pos.y));
        for k in 1..order.len() {
            let i = order[k];
            loop {
                let r = all[i].rect();
                let hit = order[..k].iter().map(|&o| all[o].rect()).filter(|o| o.intersects(r)).map(|o| o.bottom()).fold(f32::NEG_INFINITY, f32::max);
                if hit < r.top() {
                    break;
                }
                all[i].pos.y = hit + 26.0;
            }
        }
        all
    }
    pub fn export(&self, s: &Schema, title: &str, fresh: &mut Diagram) -> String {
        if self.zoom > 0.0 && !self.stale {
            return self.svg(title);
        }
        fresh.linked_only = self.linked_only;
        fresh.build(s);
        fresh.svg(title)
    }
    fn svg(&self, title: &str) -> String {
        use std::fmt::Write;
        let boxes = self.expanded();
        let mut ink = vec![SLATE; boxes.len()];
        let mut next = 0;
        for (i, c) in ink.iter_mut().enumerate() {
            if self.links.iter().any(|l| l.b == i) {
                *c = INK[next % INK.len()];
                next += 1;
            }
        }
        let routes = routes(&boxes, &self.links);
        let mut r = boxes.iter().fold(Rect::NOTHING, |r, b| r.union(b.rect()));
        for t in &routes {
            r = t.parts.iter().flatten().fold(r, |r, p| r.union(Rect::from_min_max(*p, *p)));
        }
        if boxes.is_empty() {
            r = Rect::from_min_size(Pos2::ZERO, vec2(100.0, 20.0));
        }
        let shift = vec2(32.0, 84.0) - r.min.to_vec2();
        let w = (r.width() + 64.0).max(width(title, 20.0) + 64.0).max(880.0).ceil();
        let h = (r.height() + 84.0 + 72.0).ceil();
        let mut o = String::new();
        let _ = writeln!(o, "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{w}\" height=\"{h}\" viewBox=\"0 0 {w} {h}\" font-family=\"'Segoe UI', 'Helvetica Neue', Arial, sans-serif\" font-size=\"13\" fill=\"#1e293b\">");
        let _ = writeln!(o, "<title>{}</title>", esc(title));
        o += "<style>.lien:hover .trait{stroke-width:3}.lien .zone{pointer-events:stroke}.table:hover .cadre{stroke-width:2.5}</style>\n";
        let _ = writeln!(o, "<rect width=\"{w}\" height=\"{h}\" fill=\"#ffffff\"/>");
        let _ = writeln!(o, "<text x=\"32\" y=\"38\" font-size=\"20\" font-weight=\"600\">{}</text>", esc(title));
        let hidden = if self.hidden > 0 { trf!(" · {} non affichées", " · {} not shown", count(self.hidden as u64, "table")) } else { String::new() };
        let _ = writeln!(o, "<text x=\"32\" y=\"58\" fill=\"#475569\">{} · {}{hidden}</text>", count(boxes.len() as u64, "table"), count(self.links.len() as u64, tr("relation")));
        let _ = writeln!(o, "<g transform=\"translate({:.1} {:.1})\">", shift.x, shift.y);
        let mut order: Vec<usize> = (0..routes.len()).collect();
        order.sort_by_key(|&i| self.links[i].b);
        let draw = |t: &Route| {
            let mut d = format!("M{:.1} {:.1}H{:.1}", t.p.x, t.p.y, t.parts[0][0].x);
            for c in &t.parts {
                let _ = write!(d, "C{:.1} {:.1} {:.1} {:.1} {:.1} {:.1}", c[1].x, c[1].y, c[2].x, c[2].y, c[3].x, c[3].y);
            }
            let _ = write!(d, "H{:.1}", t.q.x);
            d
        };
        for (n, &i) in order.iter().enumerate() {
            let (l, t) = (&self.links[i], &routes[i]);
            if n == 0 || self.links[order[n - 1]].b != l.b {
                o += "<g fill=\"none\" stroke=\"#ffffff\" stroke-width=\"5\">";
                for &k in order[n..].iter().take_while(|&&k| self.links[k].b == l.b) {
                    let _ = write!(o, "<path d=\"{}\"/>", draw(&routes[k]));
                }
                o += "</g>\n";
            }
            let d = draw(t);
            let _ = write!(o, "<g class=\"lien\" fill=\"none\" stroke=\"{}\" stroke-width=\"1.6\" stroke-linecap=\"round\"><title>{}</title><path class=\"zone\" d=\"{d}\" stroke-opacity=\"0\" stroke-width=\"12\"/><path class=\"trait\" d=\"{d}\"/>", ink[l.b], esc(&l.tip));
            for m in marks(l, t) {
                match m {
                    Mark::Line(a, b) => {
                        let _ = write!(o, "<path d=\"M{:.1} {:.1}L{:.1} {:.1}\"/>", a.x, a.y, b.x, b.y);
                    }
                    Mark::Ring(c) => {
                        let _ = write!(o, "<circle cx=\"{:.1}\" cy=\"{:.1}\" r=\"3.5\" fill=\"#ffffff\"/>", c.x, c.y);
                    }
                }
            }
            o += "</g>\n";
        }
        for (i, b) in boxes.iter().enumerate() {
            let (x, y, bw, bh) = (b.pos.x, b.pos.y, b.size.x, b.size.y);
            let c = ink[i];
            let _ = write!(o, "<g class=\"table\"><title>{}</title>", esc(&b.name));
            let _ = write!(o, "<rect x=\"{x:.1}\" y=\"{y:.1}\" width=\"{bw}\" height=\"{bh}\" rx=\"6\" fill=\"#ffffff\"/>");
            for k in (1..b.cols.len()).step_by(2) {
                let _ = write!(o, "<rect x=\"{x:.1}\" y=\"{:.1}\" width=\"{bw}\" height=\"{ROW}\" fill=\"#f1f5f9\"/>", y + HEAD + ROW * k as f32);
            }
            let _ = write!(o, "<path d=\"M{x:.1} {:.1}v-{:.1}a6 6 0 0 1 6 -6h{:.1}a6 6 0 0 1 6 6v{:.1}z\" fill=\"{c}\"/>", y + HEAD, HEAD - 6.0, bw - 12.0, HEAD - 6.0);
            let _ = write!(o, "<text x=\"{:.1}\" y=\"{:.1}\" font-size=\"14\" font-weight=\"600\" fill=\"#ffffff\">{}</text>", x + 10.0, y + 18.0, esc(&cut(&b.name, 40)));
            for (k, col) in b.cols.iter().enumerate() {
                let ty = y + HEAD + ROW * k as f32 + 13.5;
                let mut bx = x + 7.0;
                if col.pk {
                    badge(&mut o, bx, ty, "PK", "#334155");
                    bx += 23.0;
                }
                if let Some(t) = col.fk {
                    badge(&mut o, bx, ty, "FK", ink.get(t).copied().unwrap_or(SLATE));
                }
                let tip = if col.name.chars().count() > 40 || col.decl.chars().count() > 24 { format!("<title>{} {}</title>", esc(&col.name), esc(&col.decl)) } else { String::new() };
                let _ = write!(o, "<text x=\"{:.1}\" y=\"{ty:.1}\"{}>{tip}{}</text>", x + b.gut, if col.pk { " font-weight=\"600\"" } else { "" }, esc(&col.label()));
                if !col.decl.is_empty() {
                    let _ = write!(o, "<text x=\"{:.1}\" y=\"{ty:.1}\" font-size=\"11.5\" text-anchor=\"end\" fill=\"#475569\">{}</text>", x + bw - 10.0, esc(&cut(&col.decl, 24)));
                }
            }
            let _ = writeln!(o, "<rect class=\"cadre\" x=\"{x:.1}\" y=\"{y:.1}\" width=\"{bw}\" height=\"{bh}\" rx=\"6\" fill=\"none\" stroke=\"{c}\" stroke-width=\"1.2\"/></g>");
        }
        o += "</g>\n";
        let ly = h - 28.0;
        let _ = write!(o, "<g font-size=\"12\" fill=\"#475569\"><path d=\"M32 {:.1}H{:.1}\" stroke=\"#cbd5e1\"/>", ly - 22.0, w - 32.0);
        badge(&mut o, 32.0, ly, "PK", "#334155");
        let _ = write!(o, "<text x=\"58\" y=\"{ly}\">{}</text>", tr("Clé primaire"));
        badge(&mut o, 150.0, ly, "FK", SLATE);
        let _ = write!(o, "<text x=\"176\" y=\"{ly}\">{}</text><text x=\"276\" y=\"{ly}\">* {}</text>", tr("Clé étrangère"), tr("Obligatoire (NOT NULL)"));
        let m = ly - 4.0;
        let _ = write!(o, "<g fill=\"none\" stroke=\"{SLATE}\" stroke-width=\"1.6\"><path d=\"M440 {m}h30M456 {m}l14 -6M456 {m}l14 6\"/><path d=\"M542 {m}h30M564 {}v10\"/><path d=\"M608 {m}h30M630 {}v10\"/><circle cx=\"620\" cy=\"{m}\" r=\"3.5\" fill=\"#ffffff\"/></g>", m - 5.0, m - 5.0);
        let _ = writeln!(o, "<text x=\"478\" y=\"{ly}\">{}</text><text x=\"580\" y=\"{ly}\">{}</text><text x=\"646\" y=\"{ly}\">{}</text></g>", tr("Plusieurs"), tr("Un"), tr("Zéro ou un (facultatif)"));
        o + "</svg>\n"
    }
}
enum Mark {
    Line(Pos2, Pos2),
    Ring(Pos2),
}
fn badge(o: &mut String, x: f32, y: f32, t: &str, c: &str) {
    use std::fmt::Write;
    let _ = write!(o, "<rect x=\"{x:.1}\" y=\"{:.1}\" width=\"20\" height=\"13\" rx=\"3\" fill=\"{c}\"/><text x=\"{:.1}\" y=\"{:.1}\" font-size=\"9.5\" font-weight=\"700\" text-anchor=\"middle\" fill=\"#ffffff\">{t}</text>", y - 11.0, x + 10.0, y - 1.0);
}
fn marks(l: &Link, t: &Route) -> Vec<Mark> {
    let bar = |p: Pos2, d: f32| Mark::Line(p + vec2(d, -5.0), p + vec2(d, 5.0));
    let mut v = vec![];
    if l.single {
        v.push(bar(t.p, 8.0 * t.dp));
    } else {
        let tip = t.p + vec2(14.0 * t.dp, 0.0);
        v.push(Mark::Line(tip, t.p + vec2(0.0, -6.0)));
        v.push(Mark::Line(tip, t.p + vec2(0.0, 6.0)));
    }
    v.push(bar(t.q, 6.0 * t.dq));
    if l.optional {
        v.push(Mark::Ring(t.q + vec2(13.0 * t.dq, 0.0)));
    }
    v
}
fn route(a: &Box_, b: &Box_, l: &Link) -> Route {
    let (ra, rb) = (a.rect(), b.rect());
    let (dp, dq) = if rb.right() + 2.0 * STUB <= ra.left() {
        (-1.0, 1.0)
    } else if ra.right() + 2.0 * STUB <= rb.left() {
        (1.0, -1.0)
    } else {
        (1.0, 1.0)
    };
    let side = |r: Rect, d: f32| if d < 0.0 { r.left() } else { r.right() };
    let (p, q) = (pos2(side(ra, dp), a.row(Some(l.from))), pos2(side(rb, dq), b.row(l.to)));
    let (s, e) = (p + vec2(STUB * dp, 0.0), q + vec2(STUB * dq, 0.0));
    let (c1, c2) = if dp == dq {
        let x = s.x.max(e.x) + 40.0;
        (pos2(x, s.y), pos2(x, e.y))
    } else {
        let k = ((s.x - e.x).abs() * 0.5).max(20.0);
        (s + vec2(k * dp, 0.0), e + vec2(k * dq, 0.0))
    };
    Route { p, dp, q, dq, parts: vec![[s, c1, c2, e]] }
}
fn sample(c: &[Pos2; 4], t: f32) -> Pos2 {
    let u = 1.0 - t;
    (c[0].to_vec2() * (u * u * u) + c[1].to_vec2() * (3.0 * u * u * t) + c[2].to_vec2() * (3.0 * u * t * t) + c[3].to_vec2() * (t * t * t)).to_pos2()
}
fn hits(c: &[Pos2; 4], r: Rect) -> bool {
    Rect::from_points(c).intersects(r) && (0..=32).any(|k| r.contains(sample(c, k as f32 / 32.0)))
}
fn routes(boxes: &[Box_], links: &[Link]) -> Vec<Route> {
    let mut out = Vec::with_capacity(links.len());
    for (n, l) in links.iter().enumerate() {
        let mut t = route(&boxes[l.a], &boxes[l.b], l);
        if links.iter().any(|o| o.b == l.b && o.to == l.to && o.optional != l.optional) {
            let d = if l.optional { 5.0 } else { -4.0 };
            t.q.y += d;
            t.parts[0][2].y += d;
            t.parts[0][3].y += d;
        }
        if t.dp != t.dq {
            let (s, e) = (t.parts[0][0], t.parts[0][3]);
            let (lo, hi) = (s.x.min(e.x), s.x.max(e.x));
            let near: Vec<Rect> = boxes.iter().enumerate().filter(|(i, _)| *i != l.a && *i != l.b).map(|(_, b)| b.rect().expand(4.0)).filter(|r| r.right() > lo && r.left() < hi).collect();
            if near.iter().any(|r| hits(&t.parts[0], *r)) {
                let left = near.iter().map(|r| r.left()).fold(hi, f32::min).max(lo + 8.0);
                let right = near.iter().map(|r| r.right()).fold(lo, f32::max).min(hi - 8.0);
                let shift = (n % 3) as f32 * 4.0 - 4.0;
                let mut ys: Vec<f32> = near.iter().flat_map(|r| [r.top() - 9.0 + shift, r.bottom() + 9.0 + shift]).collect();
                ys.sort_by(|a, b| ((a - s.y).abs() + (a - e.y).abs()).total_cmp(&((b - s.y).abs() + (b - e.y).abs())));
                let (x1, x2) = if s.x < e.x { (left, right) } else { (right, left) };
                let bend = |a: Pos2, b: Pos2| {
                    let m = (a.x + b.x) * 0.5;
                    [a, pos2(m, a.y), pos2(m, b.y), b]
                };
                let way = ys.into_iter().map(|y| vec![bend(s, pos2(x1, y)), bend(pos2(x1, y), pos2(x2, y)), bend(pos2(x2, y), e)]).find(|w| !w.iter().any(|c| near.iter().any(|r| hits(c, *r))));
                if let Some(w) = way {
                    t.parts = w;
                }
            }
        }
        out.push(t);
    }
    out
}

pub fn ui(ui: &mut Ui, db: &mut Db, sh: &mut Sh) {
    let d = &mut db.diagram;
    let mut fit = false;
    if d.zoom == 0.0 || d.stale {
        d.stale = false;
        let first = d.zoom == 0.0;
        d.build(&db.schema);
        if first {
            d.zoom = 1.0;
            fit = true;
        }
    }
    ui.horizontal(|ui| {
        fit |= ui.add(icons::button(Icon::Expand, tr("Tout voir"))).clicked();
        if ui.add(icons::button(Icon::Refresh, tr("Réorganiser"))).clicked() {
            d.layout();
            fit = true;
        }
        if ui.checkbox(&mut d.linked_only, tr("Tables reliées seulement")).changed() {
            d.stale = true;
        }
        if ui.add(icons::button(Icon::Export, tr("Exporter l'image…"))).clicked() {
            let stem = db.path.as_ref().and_then(|p| p.file_stem()).map_or("base".into(), |n| n.to_string_lossy().to_string());
            let title = db.path.as_ref().and_then(|p| p.file_name()).map_or(tr("Base en mémoire").into(), |n| n.to_string_lossy().to_string());
            if let Some(p) = rfd::FileDialog::new().set_file_name(format!("{stem}-schema.svg")).add_filter(tr("Dessin SVG"), &["svg"]).add_filter(tr("Image PNG"), &["png"]).save_file() {
                match picture::save(&d.svg(&title), &p) {
                    Ok(()) => sh.ok(tr("Diagramme exporté")),
                    Err(e) => sh.err(e.0),
                }
            }
        }
        ui.weak(format!("{}, {}{}", count(d.boxes.len() as u64, "table"), count(d.links.len() as u64, tr("relation")), if d.hidden > 0 { trf!(" — {} tables non affichées", " — {} tables not shown", d.hidden) } else { String::new() }));
    });
    let (rect, bg) = ui.allocate_exact_size(ui.available_size(), Sense::click_and_drag());
    let p = ui.painter().with_clip_rect(rect);
    let v = ui.visuals().clone();
    p.rect_filled(rect, 4.0, v.extreme_bg_color);
    if fit && !d.boxes.is_empty() {
        let b = d.bounds().expand(20.0);
        d.zoom = (rect.width() / b.width()).min(rect.height() / b.height()).clamp(0.08, 1.3);
        d.pan = -b.min.to_vec2() * d.zoom;
    }
    if let Some(m) = bg.hover_pos() {
        crate::window::track_pointer(ui.ctx());
        let s = ui.input(|i| i.smooth_scroll_delta().y) / 400.0 + ui.input(|i| i.zoom_delta()).ln();
        if s != 0.0 {
            let z = (d.zoom * s.exp()).clamp(0.08, 3.0);
            let rel = m - rect.min - d.pan;
            d.pan += rel * (1.0 - z / d.zoom);
            d.zoom = z;
        }
    }
    let (z, o) = (d.zoom, rect.min + d.pan);
    let at = |q: Pos2| o + q.to_vec2() * z;
    if bg.drag_started() {
        d.drag = bg.interact_pointer_pos().and_then(|m| (0..d.boxes.len()).rev().find(|&i| Rect::from_min_size(at(d.boxes[i].pos), d.boxes[i].size * z).contains(m)));
    }
    if bg.dragged() {
        match d.drag {
            Some(i) => {
                d.boxes[i].pos += bg.drag_delta() / z;
                d.moved = true;
            }
            None => d.pan += bg.drag_delta(),
        }
    }
    let over = bg.hover_pos().and_then(|m| (0..d.boxes.len()).rev().find(|&i| Rect::from_min_size(at(d.boxes[i].pos), d.boxes[i].size * z).contains(m)));
    let accent = v.hyperlink_color;
    let mut tip = None;
    if std::mem::take(&mut d.moved) || d.routes.len() != d.links.len() {
        d.routes = routes(&d.boxes, &d.links);
    }
    for (l, t) in d.links.iter().zip(&d.routes) {
        let near = over.is_none() && bg.hover_pos().is_some_and(|m| t.parts.iter().map(|c| c.map(at)).any(|c| Rect::from_points(&c).expand(7.0).contains(m) && (0..=60).any(|k| sample(&c, k as f32 / 60.0).distance(m) < 7.0)));
        if near {
            tip = Some(l.tip.clone());
        }
        let on = near || over.is_some_and(|i| i == l.a || i == l.b);
        let s = Stroke::new(if on { 2.0 } else { 1.2 }, if on { accent } else { v.weak_text_color().gamma_multiply(0.8) });
        for c in &t.parts {
            p.add(epaint::CubicBezierShape::from_points_stroke(c.map(at), false, Color32::TRANSPARENT, s));
        }
        p.line_segment([at(t.p), at(t.parts[0][0])], s);
        p.line_segment([at(t.q), at(t.parts[t.parts.len() - 1][3])], s);
        if z >= 0.3 {
            for m in marks(l, t) {
                match m {
                    Mark::Line(a, b) => {
                        p.line_segment([at(a), at(b)], s);
                    }
                    Mark::Ring(c) => {
                        p.circle(at(c), 3.5 * z, v.extreme_bg_color, s);
                    }
                }
            }
        }
    }
    if let Some(t) = tip {
        bg.clone().on_hover_text_at_pointer(t);
    }
    for (i, b) in d.boxes.iter().enumerate() {
        let r = Rect::from_min_size(at(b.pos), b.size * z);
        if !r.intersects(rect) {
            continue;
        }
        p.rect_filled(r, 5.0 * z, v.window_fill);
        p.rect_filled(r.with_max_y(r.top() + 24.0 * z), 5.0 * z, v.widgets.noninteractive.weak_bg_fill);
        p.rect_stroke(r, 5.0 * z, Stroke::new(1.0, if over == Some(i) { accent } else { v.window_stroke.color }), StrokeKind::Inside);
        let q = p.with_clip_rect(r.intersect(rect));
        if z < 0.3 {
            q.text(r.center_top() + vec2(0.0, 2.0), Align2::CENTER_TOP, &b.name, FontId::proportional((26.0 * z).max(6.0)), v.text_color());
            continue;
        }
        let f = FontId::proportional(13.0 * z);
        q.text(r.min + vec2(8.0, 4.0) * z, Align2::LEFT_TOP, &b.name, FontId::proportional(14.0 * z), v.strong_text_color());
        for (k, c) in b.cols.iter().take(b.shown).enumerate() {
            let y = r.top() + (HEAD + ROW * k as f32) * z;
            let small = FontId::proportional(9.5 * z);
            let mut bx = r.left() + 8.0 * z;
            if c.pk {
                q.text(pos2(bx, y + 3.0 * z), Align2::LEFT_TOP, "PK", small.clone(), accent);
                bx += 23.0 * z;
            }
            if c.fk.is_some() {
                q.text(pos2(bx, y + 3.0 * z), Align2::LEFT_TOP, "FK", small, super::theme::warn());
            }
            q.text(pos2(r.left() + b.gut * z, y), Align2::LEFT_TOP, c.label(), f.clone(), v.text_color());
            q.text(pos2(r.right() - 8.0 * z, y + z), Align2::RIGHT_TOP, cut(&c.decl, 24), FontId::proportional(11.0 * z), v.weak_text_color());
        }
        if b.more() > 0 {
            q.text(pos2(r.left() + 8.0 * z, r.top() + (HEAD + ROW * b.shown as f32) * z), Align2::LEFT_TOP, trf!("… {} autres", "… {} more", b.more()), f, v.weak_text_color());
        }
    }
    if bg.double_clicked() {
        if let Some(i) = over {
            let n = d.boxes[i].name.clone();
            sh.cmd(move |a| a.show_table("main", &n, None));
        }
    }
    if d.boxes.is_empty() {
        p.text(rect.center(), Align2::CENTER_CENTER, tr("Aucune table à représenter"), FontId::proportional(15.0), v.weak_text_color());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn diagram(sql: &str) -> Diagram {
        let c = rusqlite::Connection::open_in_memory().unwrap();
        c.execute_batch(sql).unwrap();
        let mut d = Diagram::default();
        d.build(&Schema::load(&c).unwrap());
        d
    }

    #[test]
    fn export_svg() {
        let wide: String = (0..40).map(|i| format!(", mesure_{i} REAL")).collect();
        let d = diagram(&format!(
            "CREATE TABLE client(id INTEGER PRIMARY KEY, nom VARCHAR(40) NOT NULL, parrain INTEGER REFERENCES client(id));
             CREATE TABLE commande(id INTEGER PRIMARY KEY, client_id INTEGER NOT NULL REFERENCES client ON DELETE CASCADE, livreur_id INTEGER REFERENCES livreur(id), passee_le DATE);
             CREATE TABLE produit(ref TEXT PRIMARY KEY, libelle TEXT NOT NULL, prix NUMERIC(10,2));
             CREATE TABLE ligne(commande_id INTEGER REFERENCES commande(id), produit_ref TEXT REFERENCES produit(ref), qte INTEGER NOT NULL, PRIMARY KEY(commande_id, produit_ref));
             CREATE TABLE facture(id INTEGER PRIMARY KEY, commande_id INTEGER NOT NULL UNIQUE REFERENCES commande(id), montant NUMERIC);
             CREATE TABLE livreur(id INTEGER PRIMARY KEY, nom TEXT);
             CREATE TABLE releve(id INTEGER PRIMARY KEY, livreur_id INTEGER REFERENCES livreur(id){wide});
             CREATE TABLE tarif(id INTEGER PRIMARY KEY, livreur_id INTEGER REFERENCES livreur(id));
             CREATE TABLE \"a<b>&\"\"c\"(\"x<y\" TEXT);"
        ));
        let find = |n: &str| d.boxes.iter().position(|b| b.name == n).unwrap();
        let link = |a: &str, b: &str| d.links.iter().find(|l| l.a == find(a) && l.b == find(b)).unwrap();
        assert!(link("facture", "commande").single && !link("commande", "client").single);
        assert!(link("commande", "livreur").optional && !link("commande", "client").optional);
        assert_eq!((link("commande", "livreur").from, link("commande", "client").to), (2, Some(0)));
        assert!(link("commande", "client").tip.contains("ON DELETE CASCADE"));
        let e = d.expanded();
        for i in 0..e.len() {
            for j in 0..i {
                assert!(!e[i].rect().intersects(e[j].rect()), "{} recouvre {}", e[i].name, e[j].name);
            }
        }
        for (l, t) in d.links.iter().zip(routes(&e, &d.links)) {
            for (i, b) in e.iter().enumerate().filter(|(i, _)| *i != l.a && *i != l.b) {
                assert!(!t.parts.iter().any(|c| hits(c, b.rect())), "{} passe derrière {} ({i})", l.tip, b.name);
            }
        }
        let s = d.svg("boutique & co.db");
        assert!(s.contains("mesure_39") && !s.contains("autres"));
        assert!(s.contains("a&lt;b&gt;&amp;&quot;c") && s.contains("boutique &amp; co.db"));
        assert!(!s.contains("NaN") && !s.contains("inf"));
        assert_eq!(s.matches("class=\"lien\"").count(), d.links.len());
        assert_eq!(s.matches("class=\"table\"").count(), 9);
        let big: String = (0..400).map(|i| format!("CREATE TABLE t{i}(id INTEGER PRIMARY KEY, a INTEGER REFERENCES t{}(id), b INTEGER REFERENCES t{}(id));", i / 2, i / 3)).collect();
        let t0 = std::time::Instant::now();
        let b = diagram(&big).svg("grand");
        println!("400 tables : {:?}", t0.elapsed());
        assert_eq!(b.matches("class=\"lien\"").count(), 800);
        assert!(Diagram::default().svg("vide").ends_with("</svg>\n"));
        if let Some(p) = std::env::var_os("GIGALITE_CAPTURES") {
            std::fs::write(std::path::PathBuf::from(p).join("schema.svg"), s).unwrap();
        }
    }
}
