use crate::lang::tr;
use super::{Db, Sh, Tab, theme};
use crate::db::engine::Job;
use crate::db::{Cell, count};
use super::icons::{self, Icon};
use super::picture::{self, esc};
use super::project::SavedPlot;
use egui::*;
use egui_plot::{Bar, BarChart, Legend, Line, Plot, PlotPoints, Points};
use std::sync::Arc;

#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
enum Style {
    #[default]
    Line,
    Points,
    Bars,
}

pub struct Reduce {
    pts: Vec<[f64; 2]>,
    step: u64,
    n: u64,
    lo: [f64; 2],
    hi: [f64; 2],
}
const KEEP: usize = 8192;
impl Default for Reduce {
    fn default() -> Self {
        Reduce { pts: vec![], step: 1, n: 0, lo: [0.0, f64::INFINITY], hi: [0.0, f64::NEG_INFINITY] }
    }
}
impl Reduce {
    pub fn push(&mut self, x: f64, y: f64) {
        if self.step == 1 {
            self.pts.push([x, y]);
            if self.pts.len() >= KEEP {
                self.halve();
            }
            return;
        }
        if y < self.lo[1] {
            self.lo = [x, y];
        }
        if y > self.hi[1] {
            self.hi = [x, y];
        }
        self.n += 1;
        if self.n == self.step {
            self.flush();
            if self.pts.len() >= KEEP {
                self.halve();
            }
        }
    }
    fn flush(&mut self) {
        if self.n > 0 {
            let (a, b) = if self.lo[0] <= self.hi[0] { (self.lo, self.hi) } else { (self.hi, self.lo) };
            self.pts.extend([a, b]);
        }
        self.n = 0;
        self.lo = [0.0, f64::INFINITY];
        self.hi = [0.0, f64::NEG_INFINITY];
    }
    fn halve(&mut self) {
        self.pts = self
            .pts
            .chunks(4)
            .flat_map(|c| {
                let lo = (0..c.len()).min_by(|&a, &b| c[a][1].total_cmp(&c[b][1])).unwrap();
                let hi = (0..c.len()).max_by(|&a, &b| c[a][1].total_cmp(&c[b][1])).unwrap();
                [c[lo.min(hi)], c[lo.max(hi)]]
            })
            .collect();
        self.step = if self.step == 1 { 4 } else { self.step * 2 };
    }
    pub fn finish(mut self) -> Vec<[f64; 2]> {
        self.flush();
        self.pts
    }
    pub fn reduced(&self) -> bool {
        self.step > 1
    }
}

struct Data {
    series: Vec<(String, Vec<[f64; 2]>)>,
    labels: Vec<String>,
    rows: u64,
    reduced: bool,
}
#[derive(Default)]
pub struct PlotUi {
    x: Option<usize>,
    ys: Vec<usize>,
    style: Style,
    job: Option<Job<Data>>,
    data: Option<Data>,
    error: Option<String>,
    cols: Vec<String>,
    saved: Option<SavedPlot>,
    bounds: Option<[f64; 4]>,
}
impl PlotUi {
    pub fn save(&self) -> SavedPlot {
        self.saved.clone().unwrap_or(SavedPlot { x: self.x, y: self.ys.clone(), style: self.style as usize })
    }
    pub fn restore(&mut self, s: SavedPlot) {
        self.saved = Some(s);
    }
    pub fn svg(&self) -> Option<String> {
        self.data.as_ref().map(|d| draw(d, self.style, self.bounds, self.x.map_or(tr("Numéro de ligne").into(), |c| self.cols[c].clone())))
    }
}

fn steps(lo: f64, hi: f64, n: f64) -> Vec<f64> {
    let raw = ((hi - lo) / n).max(f64::MIN_POSITIVE);
    let p = 10f64.powf(raw.log10().floor());
    let s = [1.0, 2.0, 5.0, 10.0].into_iter().map(|k| k * p).find(|s| *s >= raw * 0.999).unwrap_or(p * 10.0);
    let first = (lo / s).ceil();
    (0..40).map(|i| (first + f64::from(i)) * s).take_while(|v| *v <= hi + s * 1e-9).map(|v| if v.abs() < s * 1e-9 { 0.0 } else { v }).collect()
}
fn tick(v: f64) -> String {
    if v != 0.0 && (v.abs() >= 1e9 || v.abs() < 1e-4) { format!("{v:.2e}") } else { format!("{v:.6}").trim_end_matches('0').trim_end_matches('.').to_string() }
}

fn draw(d: &Data, style: Style, bounds: Option<[f64; 4]>, x_name: String) -> String {
    use std::fmt::Write;
    const W: f64 = 1200.0;
    const H: f64 = 720.0;
    let all = || d.series.iter().flat_map(|s| s.1.iter());
    let auto = all().fold([f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY], |b, p| [b[0].min(p[0]), b[1].min(p[1]), b[2].max(p[0]), b[3].max(p[1])]);
    let mut b = bounds.filter(|b| b.iter().all(|v| v.is_finite()) && b[2] > b[0] && b[3] > b[1]).unwrap_or(auto);
    if !b.iter().all(|v| v.is_finite()) {
        b = [0.0, 0.0, 1.0, 1.0];
    }
    if b == auto {
        let (x, y) = (if matches!(style, Style::Bars) { 0.6 } else { 0.0 }, (b[3] - b[1]) * 0.04);
        b = [b[0] - x, b[1] - if b[1] == 0.0 { 0.0 } else { y }, b[2] + x, b[3] + y];
    }
    for k in 0..2 {
        if b[k + 2] - b[k] <= 0.0 {
            b[k] -= 0.5;
            b[k + 2] += 0.5;
        }
    }
    let (l, r, t, m) = (90.0, W - 30.0, 60.0, H - 70.0);
    let sx = |x: f64| l + (x - b[0]) / (b[2] - b[0]) * (r - l);
    let sy = |y: f64| m - (y - b[1]) / (b[3] - b[1]) * (m - t);
    let hex = |k: usize| {
        let c = theme::SERIES[k % theme::SERIES.len()];
        format!("#{:02x}{:02x}{:02x}", c.r(), c.g(), c.b())
    };
    let mut o = format!("<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{W}\" height=\"{H}\" viewBox=\"0 0 {W} {H}\" font-family=\"'Segoe UI', 'Helvetica Neue', Arial, sans-serif\" font-size=\"14\" fill=\"#1e293b\">\n<rect width=\"{W}\" height=\"{H}\" fill=\"#ffffff\"/>\n<clipPath id=\"zone\"><rect x=\"{l}\" y=\"{t}\" width=\"{}\" height=\"{}\"/></clipPath>\n", r - l, m - t);
    for y in steps(b[1], b[3], 8.0) {
        let _ = writeln!(o, "<path d=\"M{l} {0:.1}H{r}\" stroke=\"#e2e8f0\"/><text x=\"{1}\" y=\"{2:.1}\" text-anchor=\"end\" fill=\"#475569\">{3}</text>", sy(y), l - 8.0, sy(y) + 5.0, tick(y));
    }
    for x in steps(b[0], b[2], 10.0) {
        let label = if d.labels.is_empty() { tick(x) } else if (x - x.round()).abs() < 1e-6 && x >= 0.0 { d.labels.get(x as usize).cloned().unwrap_or_default() } else { String::new() };
        let _ = writeln!(o, "<path d=\"M{0:.1} {t}V{m}\" stroke=\"#e2e8f0\"/><text x=\"{0:.1}\" y=\"{1}\" text-anchor=\"middle\" fill=\"#475569\">{2}</text>", sx(x), m + 20.0, esc(&label));
    }
    let _ = writeln!(o, "<path d=\"M{l} {t}V{m}H{r}\" fill=\"none\" stroke=\"#64748b\"/><text x=\"{}\" y=\"{}\" text-anchor=\"middle\" font-weight=\"600\">{}</text>\n<g clip-path=\"url(#zone)\">", (l + r) / 2.0, H - 18.0, esc(&x_name));
    let far = |v: f64| v.clamp(-20_000.0, 20_000.0);
    for (k, (_, s)) in d.series.iter().enumerate() {
        let c = hex(k);
        match style {
            Style::Line => {
                let mut p = String::new();
                for (i, q) in s.iter().enumerate() {
                    let _ = write!(p, "{}{:.1} {:.1}", if i == 0 { "M" } else { "L" }, far(sx(q[0])), far(sy(q[1])));
                }
                let _ = writeln!(o, "<path d=\"{p}\" fill=\"none\" stroke=\"{c}\" stroke-width=\"1.8\" stroke-linejoin=\"round\"/>");
            }
            Style::Points => {
                let inside = |q: &&[f64; 2]| q[0] >= b[0] && q[0] <= b[2] && q[1] >= b[1] && q[1] <= b[3];
                for q in s.iter().filter(inside) {
                    let _ = write!(o, "<circle cx=\"{:.1}\" cy=\"{:.1}\" r=\"2.5\" fill=\"{c}\"/>", sx(q[0]), sy(q[1]));
                }
            }
            Style::Bars => {
                let (gap, width) = bar_width(s, d.series.len());
                for q in s {
                    let x = q[0] + (k as f64 - (d.series.len() - 1) as f64 / 2.0) * width * gap;
                    let (a, z) = (far(sx(x - width * gap / 2.0)), far(sx(x + width * gap / 2.0)));
                    let (u, v) = (far(sy(q[1].max(0.0))), far(sy(q[1].min(0.0))));
                    let _ = write!(o, "<rect x=\"{a:.2}\" y=\"{u:.1}\" width=\"{:.2}\" height=\"{:.1}\" fill=\"{c}\"/>", (z - a).max(0.3), (v - u).max(0.0));
                }
            }
        }
    }
    o += "</g>\n";
    let mut x = l;
    for (k, (n, _)) in d.series.iter().enumerate() {
        let _ = writeln!(o, "<rect x=\"{x:.1}\" y=\"26\" width=\"14\" height=\"14\" rx=\"3\" fill=\"{}\"/><text x=\"{:.1}\" y=\"38\">{}</text>", hex(k), x + 20.0, esc(n));
        x += 50.0 + n.chars().count() as f64 * 8.0;
    }
    o + "</svg>\n"
}
fn bar_width(s: &[[f64; 2]], n: usize) -> (f64, f64) {
    let gap = s.windows(2).map(|w| (w[1][0] - w[0][0]).abs()).filter(|g| *g > 0.0).fold(f64::INFINITY, f64::min);
    (if gap.is_finite() { gap } else { 1.0 }, 0.8 / n.max(1) as f64)
}

pub fn ui(ui: &mut Ui, db: &mut Db, sh: &mut Sh, tab: Tab) {
    let cur = db.sql.current_spool();
    let cols: Vec<String> = match (tab, &cur, &db.browse.view) {
        (Tab::Sql, Some(s), _) => s.columns.clone(),
        (Tab::Sql, None, _) | (_, _, None) => vec![],
        (_, _, Some(v)) => v.table.columns.iter().map(|c| c.name.clone()).collect(),
    };
    let p = &mut db.plot;
    if cols != p.cols {
        let saved = p.saved.take();
        *p = PlotUi { cols, style: p.style, ..Default::default() };
        if let Some(s) = saved.filter(|_| !p.cols.is_empty()) {
            p.x = s.x.filter(|&c| c < p.cols.len());
            p.ys = s.y.into_iter().filter(|&c| c < p.cols.len()).collect();
            p.style = [Style::Line, Style::Points, Style::Bars][s.style.min(2)];
        }
    }
    if p.cols.is_empty() {
        theme::empty(ui, Icon::Chart, tr("Rien à tracer"), tr("Affichez une table ou un résultat de requête pour en tracer les colonnes."));
        return;
    }
    if let Some(r) = p.job.as_ref().and_then(Job::poll) {
        p.job = None;
        match r {
            Ok(d) => p.data = Some(d),
            Err(e) => p.error = Some(e.0),
        }
    }
    ui.horizontal(|ui| {
        ui.label("X");
        let l = p.x.map_or(tr("Numéro de ligne").into(), |c| p.cols[c].clone());
        ComboBox::from_id_salt("x").selected_text(l).show_ui(ui, |ui| {
            ui.selectable_value(&mut p.x, None, tr("Numéro de ligne"));
            for (i, c) in p.cols.iter().enumerate() {
                ui.selectable_value(&mut p.x, Some(i), c);
            }
        });
        ui.menu_button(icons::drop(format!("Y : {}", if p.ys.is_empty() { "choisir".into() } else { p.ys.iter().map(|&i| p.cols[i].as_str()).collect::<Vec<_>>().join(", ") })), |ui| {
            ScrollArea::vertical().max_height(320.0).show(ui, |ui| {
                for (i, c) in p.cols.iter().enumerate() {
                    let mut on = p.ys.contains(&i);
                    if ui.checkbox(&mut on, c).changed() {
                        if on { p.ys.push(i) } else { p.ys.retain(|&y| y != i) }
                    }
                }
            });
        });
    });
    let mut go = false;
    ui.horizontal(|ui| {
        for (s, l) in [(Style::Line, tr("Courbe")), (Style::Points, "Points"), (Style::Bars, tr("Barres"))] {
            ui.selectable_value(&mut p.style, s, l);
        }
        go = theme::primary(ui, !p.ys.is_empty() && p.job.is_none(), tr("Tracer")).clicked();
        if p.job.is_some() {
            ui.spinner();
            if ui.small_button(tr("Arrêter")).clicked() {
                p.job = None;
            }
        }
    });
    if go {
        p.error = None;
        let (x, ys, names) = (p.x, p.ys.clone(), p.cols.clone());
        let mut st = State { x, ys, names, r: vec![], labels: vec![], n: 0 };
        st.r.resize_with(st.ys.len(), Reduce::default);
        let job = if tab == Tab::Sql {
            let s = cur.unwrap();
            crate::db::engine::background(tr("Tracé"), move |ctx| {
                let mut at = 0;
                while at < s.len() {
                    ctx.check()?;
                    let rows = s.rows(at, 1024)?;
                    if rows.is_empty() {
                        break;
                    }
                    at += rows.len() as u64;
                    rows.iter().for_each(|r| st.row(&|c| r.cells[c].clone()));
                }
                Ok(st.finish())
            })
        } else {
            let v = db.browse.view.as_ref().unwrap();
            let need: Vec<usize> = x.into_iter().chain(p.ys.iter().copied()).collect();
            let sql = v.query.select(&v.table, &need);
            let total = v.rows();
            db.engine.read_disposable(tr("Tracé"), move |c, ctx| {
                let mut q = c.prepare(&sql)?;
                let mut rows = q.query([])?;
                while let Some(r) = rows.next()? {
                    if st.n % 65536 == 0 {
                        ctx.progress(st.n, total);
                    }
                    st.row(&|c| need.iter().position(|&n| n == c).and_then(|i| r.get_ref(i).ok()).map_or(Cell::Null, Cell::from_ref));
                }
                Ok(st.finish())
            })
        };
        db.plot.job = Some(job);
    }
    let p = &mut db.plot;
    if let Some(e) = &p.error {
        ui.colored_label(theme::bad(), e);
    }
    let Some(d) = &p.data else { return };
    ui.weak(format!("{}{}", count(d.rows, tr("ligne")), if d.reduced { tr(", réduites en gardant les extrêmes") } else { "" }));
    let labels = Arc::new(d.labels.clone());
    let mut plot = Plot::new("graphique").legend(Legend::default()).height(ui.available_height() - 34.0);
    if !labels.is_empty() {
        let l = labels.clone();
        plot = plot.x_axis_formatter(move |m, _| if (m.value - m.value.round()).abs() < 1e-6 { l.get(m.value.round() as usize).cloned().unwrap_or_default() } else { String::new() });
    }
    let style = p.style;
    let shown = plot.show(ui, |pl| {
        for (k, (n, s)) in d.series.iter().enumerate() {
            let color = theme::SERIES[k % theme::SERIES.len()];
            match style {
                Style::Line => pl.line(Line::new(n, PlotPoints::from(s.clone())).color(color)),
                Style::Points => pl.points(Points::new(n, PlotPoints::from(s.clone())).radius(2.0).color(color)),
                Style::Bars => {
                    let (gap, width) = bar_width(s, d.series.len());
                    pl.bar_chart(BarChart::new(n, s.iter().map(|p| Bar::new(p[0] + (k as f64 - (d.series.len() - 1) as f64 / 2.0) * width * gap, p[1]).width(width * gap).fill(color).stroke(Stroke::NONE)).collect()).color(color));
                }
            }
        }
    });
    if shown.response.contains_pointer() {
        crate::window::track_pointer(ui.ctx());
    }
    let v = shown.transform.bounds();
    p.bounds = Some([v.min()[0], v.min()[1], v.max()[0], v.max()[1]]);
    let (mut image, mut copy) = (false, false);
    ui.horizontal(|ui| {
        image = ui.add(icons::button(Icon::Image, tr("Enregistrer l'image…"))).on_hover_text(tr("PNG ou SVG, avec le zoom actuel")).clicked();
        copy = ui.add(icons::button(Icon::Copy, tr("Copier les points"))).clicked();
    });
    if image {
        if let (Some(s), Some(f)) = (p.svg(), picture::ask("graphique.png")) {
            match picture::save(&s, &f) {
                Ok(()) => sh.ok(tr("Graphique enregistré")),
                Err(e) => sh.err(e.0),
            }
        }
    }
    let Some(d) = &p.data else { return };
    if copy {
        let mut o = String::from(tr("série\tx\ty\n"));
        for (n, s) in &d.series {
            for q in s {
                o += &format!("{n}\t{}\t{}\n", q[0], q[1]);
            }
        }
        ui.ctx().copy_text(o);
        sh.ok(tr("Points copiés"));
    }
}

struct State {
    x: Option<usize>,
    ys: Vec<usize>,
    names: Vec<String>,
    r: Vec<Reduce>,
    labels: Vec<String>,
    n: u64,
}
impl State {
    fn row(&mut self, get: &dyn Fn(usize) -> Cell) {
        let i = self.n;
        self.n += 1;
        let x = match self.x {
            None => (i + 1) as f64,
            Some(c) => {
                let v = get(c);
                match v.as_f64() {
                    Some(f) if self.labels.is_empty() => f,
                    _ => {
                        if self.labels.len() < 2000 {
                            self.labels.push(v.short().chars().take(24).collect());
                        }
                        i as f64
                    }
                }
            }
        };
        for (k, &c) in self.ys.iter().enumerate() {
            if let Some(y) = get(c).as_f64().filter(|y| y.is_finite()) {
                self.r[k].push(x, y);
            }
        }
    }
    fn finish(self) -> Data {
        let reduced = self.r.iter().any(Reduce::reduced);
        Data { series: self.ys.iter().map(|&c| self.names[c].clone()).zip(self.r.into_iter().map(Reduce::finish)).collect(), labels: self.labels, rows: self.n, reduced }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn image_du_graphique() {
        let s = |k: f64| (0..60).map(|i| [f64::from(i), (f64::from(i) * 0.2).sin() * k]).collect::<Vec<_>>();
        let d = Data { series: vec![("ventes & <stock>".into(), s(10.0)), ("coût".into(), s(-4.0))], labels: vec![], rows: 60, reduced: false };
        for st in [Style::Line, Style::Points, Style::Bars] {
            let v = draw(&d, st, None, "Mois".into());
            assert!(!v.contains("NaN") && v.contains("ventes &amp; &lt;stock&gt;"));
            let png = picture::png(&v, 1.0).unwrap();
            let i = image::load_from_memory(&png).unwrap().to_rgba8();
            assert_eq!(i.dimensions(), (1200, 720));
            assert!(i.pixels().filter(|p| p.0[..3] == [0x42, 0x85, 0xEB]).count() > 200);
            if let Some(p) = std::env::var_os("GIGALITE_CAPTURES") {
                std::fs::write(std::path::PathBuf::from(p).join(format!("graphique-{st:?}.png")), png).unwrap();
            }
        }
        let vide = Data { series: vec![("a".into(), vec![])], labels: vec![], rows: 0, reduced: false };
        assert!(!draw(&vide, Style::Bars, None, String::new()).contains("NaN"));
        assert_eq!(steps(0.0, 1.0, 5.0).len(), 6);
    }
    #[test]
    fn reduction_garde_les_extremes() {
        let mut r = Reduce::default();
        for i in 0..1_000_000u32 {
            let y = match i {
                423_456 => 9e9,
                777_777 => -9e9,
                _ => f64::from(i % 100),
            };
            r.push(f64::from(i), y);
        }
        let p = r.finish();
        assert!(p.len() <= KEEP + 2 && p.len() > KEEP / 4);
        assert!(p.contains(&[423_456.0, 9e9]) && p.contains(&[777_777.0, -9e9]));
        assert!(p.windows(2).all(|w| w[0][0] <= w[1][0]));
    }
}
