use egui::epaint::{ClippedPrimitive, ImageData, ImageDelta, Primitive, Vertex};
use egui::{Color32, TextureFilter, TextureId, TexturesDelta};
use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};

const TW: usize = 128;
const TH: usize = 32;

struct Tex {
    w: usize,
    h: usize,
    px: Vec<Color32>,
    linear: bool,
    version: u32,
}

#[derive(Clone, Copy)]
struct Area {
    x0: i32,
    y0: i32,
    x1: i32,
    y1: i32,
}
impl Area {
    fn cut(self, o: Area) -> Area {
        Area { x0: self.x0.max(o.x0), y0: self.y0.max(o.y0), x1: self.x1.min(o.x1), y1: self.y1.min(o.y1) }
    }
    fn empty(self) -> bool {
        self.x0 >= self.x1 || self.y0 >= self.y1
    }
}

enum Kind {
    Flat { x: [f32; 2], y: [f32; 2], u: [f32; 2], v: [f32; 2], color: Color32 },
    Tri([Vertex; 3]),
}
struct Item {
    kind: Kind,
    clip: Area,
    tex: u32,
}

#[derive(Default)]
struct Tile {
    hash: u64,
    old: u64,
    items: Vec<u32>,
}

#[derive(Default)]
pub struct Raster {
    textures: HashMap<TextureId, u32>,
    slots: Vec<Option<Tex>>,
    items: Vec<Item>,
    tiles: Vec<Tile>,
    size: (usize, usize),
    versions: u32,
}

#[derive(Clone, Copy)]
struct Buf(*mut u32);
unsafe impl Send for Buf {}
unsafe impl Sync for Buf {}

#[derive(Clone, Copy)]
struct Work(*const (dyn Fn() + Sync));
unsafe impl Send for Work {}
struct Crew {
    all: Vec<std::sync::mpsc::Sender<Work>>,
    done: std::sync::mpsc::Receiver<bool>,
}
fn crew(work: &(dyn Fn() + Sync)) {
    static CREW: std::sync::Mutex<Option<Crew>> = std::sync::Mutex::new(None);
    let Ok(mut g) = CREW.try_lock() else { return work() };
    let c = g.get_or_insert_with(|| {
        let (tx, done) = std::sync::mpsc::channel();
        let n = std::thread::available_parallelism().map_or(1, |n| n.get()).min(6);
        let all = (1..n)
            .filter_map(|_| {
                let (send, rx) = std::sync::mpsc::channel::<Work>();
                let tx = tx.clone();
                let run = move || {
                    while let Ok(w) = rx.recv() {
                        let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| unsafe { (*w.0)() }));
                        if tx.send(r.is_ok()).is_err() {
                            break;
                        }
                    }
                };
                std::thread::Builder::new().name("gigalite-dessin".into()).stack_size(256 << 10).spawn(run).ok().map(|_| send)
            })
            .collect();
        Crew { all, done }
    });
    let w = Work(unsafe { std::mem::transmute::<*const (dyn Fn() + Sync + '_), *const (dyn Fn() + Sync + 'static)>(work) });
    let sent = c.all.iter().filter(|t| t.send(w).is_ok()).count();
    let mine = std::panic::catch_unwind(std::panic::AssertUnwindSafe(work));
    let fine = (0..sent).filter(|_| c.done.recv() == Ok(true)).count() == sent;
    drop(g);
    if let Err(e) = mine {
        std::panic::resume_unwind(e);
    }
    assert!(fine);
}
#[inline(always)]
fn mix(h: u64, v: u64) -> u64 {
    (h.rotate_left(5) ^ v).wrapping_mul(0x517c_c1b7_2722_0a95)
}
#[inline(always)]
fn first(v: f32) -> i32 {
    (v - 0.5).ceil() as i32
}
#[inline(always)]
fn pack(c: Color32) -> u32 {
    let [r, g, b, _] = c.to_array();
    u32::from(r) << 16 | u32::from(g) << 8 | u32::from(b)
}
#[inline(always)]
fn over(d: u32, s: u32, a: u32) -> u32 {
    let k = 255 - a;
    let rb = (d & 0x00FF_00FF) * k + 0x0080_0080;
    let rb = ((rb + ((rb >> 8) & 0x00FF_00FF)) >> 8) & 0x00FF_00FF;
    let g = ((d >> 8) & 0xFF) * k + 0x80;
    let g = ((g + (g >> 8)) >> 8) & 0xFF;
    let (srb, sg) = (s & 0x00FF_00FF, (s >> 8) & 0xFF);
    let r = ((rb >> 16) + (srb >> 16)).min(255);
    let b = ((rb & 0xFF) + (srb & 0xFF)).min(255);
    r << 16 | (g + sg).min(255) << 8 | b
}
#[inline(always)]
fn times(a: u8, b: u8) -> u32 {
    let v = u32::from(a) * u32::from(b) + 128;
    (v + (v >> 8)) >> 8
}
#[inline(always)]
fn modulate(c: Color32, t: Color32) -> (u32, u32) {
    let ([r, g, b, a], [tr, tg, tb, ta]) = (c.to_array(), t.to_array());
    (times(r, tr) << 16 | times(g, tg) << 8 | times(b, tb), times(a, ta))
}
fn sample(t: &Tex, u: f32, v: f32) -> Color32 {
    let at = |x: i32, y: i32| t.px[y.clamp(0, t.h as i32 - 1) as usize * t.w + x.clamp(0, t.w as i32 - 1) as usize];
    let (x, y) = (u * t.w as f32, v * t.h as f32);
    if !t.linear {
        return at(x.floor() as i32, y.floor() as i32);
    }
    let (x, y) = (x - 0.5, y - 0.5);
    let (x0, y0) = (x.floor(), y.floor());
    let (fx, fy) = (x - x0, y - y0);
    let (i, j) = (x0 as i32, y0 as i32);
    if (fx < 0.004 || fx > 0.996) && (fy < 0.004 || fy > 0.996) {
        return at(i + i32::from(fx > 0.5), j + i32::from(fy > 0.5));
    }
    let (a, b, c, d) = (at(i, j).to_array(), at(i + 1, j).to_array(), at(i, j + 1).to_array(), at(i + 1, j + 1).to_array());
    let m = |k: usize| {
        let p = f32::from(a[k]) + (f32::from(b[k]) - f32::from(a[k])) * fx;
        let q = f32::from(c[k]) + (f32::from(d[k]) - f32::from(c[k])) * fx;
        (p + (q - p) * fy + 0.5) as u8
    };
    Color32::from_rgba_premultiplied(m(0), m(1), m(2), m(3))
}

impl Raster {
    pub fn update(&mut self, d: &TexturesDelta) {
        for (id, list) in &d.set {
            for i in list {
                self.set(*id, i);
            }
        }
    }
    pub fn free(&mut self, d: &TexturesDelta) {
        for id in &d.free {
            if let Some(i) = self.textures.remove(id) {
                self.slots[i as usize] = None;
            }
        }
    }
    fn set(&mut self, id: TextureId, d: &ImageDelta) {
        let ImageData::Color(img) = &d.image;
        let [w, h] = img.resolution();
        self.versions += 1;
        let slot = *self.textures.entry(id).or_insert_with(|| {
            let free = self.slots.iter().position(Option::is_none).unwrap_or(self.slots.len());
            if free == self.slots.len() {
                self.slots.push(None);
            }
            free as u32
        });
        let s = &mut self.slots[slot as usize];
        match (d.pos, s.as_mut()) {
            (Some([x, y]), Some(t)) => {
                for k in 0..h {
                    t.px[(y + k) * t.w + x..][..w].copy_from_slice(&img.pixels()[k * w..][..w]);
                }
                if id != TextureId::default() {
                    t.version = self.versions;
                }
            }
            _ => *s = Some(Tex { w, h, px: img.pixels().to_vec(), linear: d.options.magnification == TextureFilter::Linear, version: self.versions }),
        }
    }

    pub fn paint(&mut self, buf: &mut [u32], w: usize, h: usize, ppp: f32, list: &[ClippedPrimitive], clear: Color32, full: bool) -> Vec<[u32; 4]> {
        assert!(buf.len() >= w * h);
        let (nx, ny) = (w.div_ceil(TW), h.div_ceil(TH));
        let full = full || self.size != (w, h);
        self.size = (w, h);
        self.tiles.resize_with(nx * ny, Tile::default);
        let back = u64::from(pack(clear));
        for t in &mut self.tiles {
            t.old = t.hash;
            t.hash = back;
            t.items.clear();
        }
        self.items.clear();
        let screen = Area { x0: 0, y0: 0, x1: w as i32, y1: h as i32 };
        for p in list {
            let Primitive::Mesh(m) = &p.primitive else { continue };
            let Some(&tex) = self.textures.get(&m.texture_id) else { continue };
            let Some(version) = self.slots[tex as usize].as_ref().map(|t| t.version) else { continue };
            let c = p.clip_rect * ppp;
            let clip = Area { x0: c.min.x.round() as i32, y0: c.min.y.round() as i32, x1: c.max.x.round() as i32, y1: c.max.y.round() as i32 }.cut(screen);
            if clip.empty() {
                continue;
            }
            let seed = [clip.x0 as u64, clip.y0 as u64, clip.x1 as u64, clip.y1 as u64, u64::from(tex), u64::from(version)].into_iter().fold(7, mix);
            let v = |i: u32| {
                let mut v = m.vertices[i as usize];
                v.pos.x *= ppp;
                v.pos.y *= ppp;
                v
            };
            let mut k = 0;
            let ix = &m.indices;
            while k + 3 <= ix.len() {
                let t = [v(ix[k]), v(ix[k + 1]), v(ix[k + 2])];
                let mut kind = Kind::Tri(t);
                k += 3;
                if k + 3 <= ix.len() && t[0].color == t[1].color && t[0].color == t[2].color {
                    let o = [ix[k], ix[k + 1], ix[k + 2]];
                    let (a, b, c) = (ix[k - 3], ix[k - 2], ix[k - 1]);
                    let shared = o.iter().filter(|i| [a, b, c].contains(i)).count();
                    if shared == 2 {
                        let q = v(*o.iter().find(|i| ![a, b, c].contains(i)).unwrap());
                        if q.color == t[0].color {
                            if let Some(f) = flat(&t, &q) {
                                kind = f;
                                k += 3;
                            }
                        }
                    }
                }
                self.push(Item { kind, clip, tex }, seed, nx);
            }
        }
        let dirty: Vec<usize> = (0..self.tiles.len()).filter(|&i| full || self.tiles[i].hash != self.tiles[i].old).collect();
        let p = Buf(buf.as_mut_ptr());
        let next = AtomicUsize::new(0);
        let me = &*self;
        let work = || {
            let p = p;
            loop {
                let Some(&i) = dirty.get(next.fetch_add(1, Relaxed)) else { break };
                let (x, y) = ((i % nx * TW) as i32, (i / nx * TH) as i32);
                me.tile(p, w, Area { x0: x, y0: y, x1: x + TW as i32, y1: y + TH as i32 }.cut(screen), &me.tiles[i].items, pack(clear));
            }
        };
        if dirty.len() > 48 {
            crew(&work);
        } else {
            work();
        }
        let mut out: Vec<[u32; 4]> = vec![];
        for i in dirty {
            let (x, y) = ((i % nx * TW) as u32, (i / nx * TH) as u32);
            let (tw, th) = ((TW as u32).min(w as u32 - x), (TH as u32).min(h as u32 - y));
            match out.last_mut() {
                Some(l) if l[1] == y && l[0] + l[2] == x => l[2] += tw,
                _ => out.push([x, y, tw, th]),
            }
        }
        out
    }

    fn push(&mut self, it: Item, seed: u64, nx: usize) {
        let (mut b, h) = match &it.kind {
            Kind::Flat { x, y, u, v, color } => {
                let h = [x[0], x[1], y[0], y[1], u[0], u[1], v[0], v[1]].iter().fold(seed, |h, f| mix(h, u64::from(f.to_bits())));
                (Area { x0: first(x[0]), y0: first(y[0]), x1: first(x[1]), y1: first(y[1]) }, mix(h, u64::from(u32::from_le_bytes(color.to_array()))))
            }
            Kind::Tri(t) => {
                let h = t.iter().fold(seed, |h, v| {
                    let h = mix(h, u64::from(v.pos.x.to_bits()) << 32 | u64::from(v.pos.y.to_bits()));
                    mix(mix(h, u64::from(v.uv.x.to_bits()) << 32 | u64::from(v.uv.y.to_bits())), u64::from(u32::from_le_bytes(v.color.to_array())))
                });
                let f = |g: fn(f32, f32) -> f32, k: fn(&Vertex) -> f32| g(g(k(&t[0]), k(&t[1])), k(&t[2]));
                (Area { x0: first(f(f32::min, |v| v.pos.x)), y0: first(f(f32::min, |v| v.pos.y)), x1: first(f(f32::max, |v| v.pos.x)) + 1, y1: first(f(f32::max, |v| v.pos.y)) + 1 }, h)
            }
        };
        b = b.cut(it.clip);
        if b.empty() {
            return;
        }
        let id = self.items.len() as u32;
        for ty in b.y0 as usize / TH..=(b.y1 as usize - 1) / TH {
            for tx in b.x0 as usize / TW..=(b.x1 as usize - 1) / TW {
                let t = &mut self.tiles[ty * nx + tx];
                t.hash = mix(t.hash, h);
                t.items.push(id);
            }
        }
        self.items.push(it);
    }

    fn tile(&self, p: Buf, w: usize, a: Area, items: &[u32], back: u32) {
        let row = |y: i32, x0: i32, x1: i32| unsafe { std::slice::from_raw_parts_mut(p.0.add(y as usize * w + x0 as usize), (x1 - x0) as usize) };
        for y in a.y0..a.y1 {
            row(y, a.x0, a.x1).fill(back);
        }
        for &i in items {
            let it = &self.items[i as usize];
            let c = it.clip.cut(a);
            let Some(t) = &self.slots[it.tex as usize] else { continue };
            match &it.kind {
                Kind::Flat { x, y, u, v, color } => {
                    let r = Area { x0: first(x[0]), y0: first(y[0]), x1: first(x[1]), y1: first(y[1]) }.cut(c);
                    if r.empty() {
                        continue;
                    }
                    if u[0] == u[1] && v[0] == v[1] {
                        let (s, sa) = modulate(*color, sample(t, u[0], v[0]));
                        for y in r.y0..r.y1 {
                            fill(row(y, r.x0, r.x1), s, sa);
                        }
                        continue;
                    }
                    let (du, dv) = ((u[1] - u[0]) / (x[1] - x[0]), (v[1] - v[0]) / (y[1] - y[0]));
                    let (sx, sy) = (du * t.w as f32, dv * t.h as f32);
                    let (tx, ty) = ((u[0] + (r.x0 as f32 + 0.5 - x[0]) * du) * t.w as f32, (v[0] + (r.y0 as f32 + 0.5 - y[0]) * dv) * t.h as f32);
                    let near = |f: f32| (f - f.floor() - 0.5).abs() < 0.02;
                    let exact = (sx - 1.0).abs() < 1e-3 && (sy - 1.0).abs() < 1e-3 && near(tx) && near(ty);
                    let (ix, iy) = (tx.floor() as i32, ty.floor() as i32);
                    if exact && ix >= 0 && iy >= 0 && ix + r.x1 - r.x0 <= t.w as i32 && iy + r.y1 - r.y0 <= t.h as i32 {
                        for y in r.y0..r.y1 {
                            let src = &t.px[(iy + y - r.y0) as usize * t.w + ix as usize..][..(r.x1 - r.x0) as usize];
                            for (d, &s) in row(y, r.x0, r.x1).iter_mut().zip(src) {
                                if s != Color32::TRANSPARENT {
                                    let (s, sa) = modulate(*color, s);
                                    *d = over(*d, s, sa);
                                }
                            }
                        }
                    } else {
                        for line in r.y0..r.y1 {
                            let vv = v[0] + (line as f32 + 0.5 - y[0]) * dv;
                            for (k, d) in row(line, r.x0, r.x1).iter_mut().enumerate() {
                                let uu = u[0] + ((r.x0 + k as i32) as f32 + 0.5 - x[0]) * du;
                                let (s, sa) = modulate(*color, sample(t, uu, vv));
                                *d = over(*d, s, sa);
                            }
                        }
                    }
                }
                Kind::Tri(tri) => triangle(tri, t, c, &row),
            }
        }
    }
}
#[inline(always)]
fn fill(row: &mut [u32], s: u32, a: u32) {
    if a == 255 {
        row.fill(s);
    } else if a > 0 || s > 0 {
        for d in row {
            *d = over(*d, s, a);
        }
    }
}

fn flat(t: &[Vertex; 3], q: &Vertex) -> Option<Kind> {
    let all = [t[0], t[1], t[2], *q];
    let f = |g: fn(f32, f32) -> f32, k: fn(&Vertex) -> f32| all.iter().map(k).reduce(g).unwrap();
    let (x0, x1, y0, y1) = (f(f32::min, |v| v.pos.x), f(f32::max, |v| v.pos.x), f(f32::min, |v| v.pos.y), f(f32::max, |v| v.pos.y));
    if !(x0 < x1 && y0 < y1) {
        return None;
    }
    let mut c = [None; 4];
    for v in &all {
        let (l, r, u, d) = (v.pos.x == x0, v.pos.x == x1, v.pos.y == y0, v.pos.y == y1);
        if !(l || r) || !(u || d) {
            return None;
        }
        c[usize::from(r) + 2 * usize::from(d)] = Some(v.uv);
    }
    let [Some(a), Some(b), Some(c), Some(d)] = c else { return None };
    (a.x == c.x && b.x == d.x && a.y == b.y && c.y == d.y).then_some(Kind::Flat { x: [x0, x1], y: [y0, y1], u: [a.x, b.x], v: [a.y, c.y], color: q.color })
}

fn triangle<'a>(t: &[Vertex; 3], tex: &Tex, clip: Area, row: &impl Fn(i32, i32, i32) -> &'a mut [u32]) {
    let mut s = *t;
    s.sort_by(|a, b| a.pos.y.total_cmp(&b.pos.y).then(a.pos.x.total_cmp(&b.pos.x)));
    let [a, b, c] = s;
    let area = f64::from(b.pos.x - a.pos.x) * f64::from(c.pos.y - a.pos.y) - f64::from(c.pos.x - a.pos.x) * f64::from(b.pos.y - a.pos.y);
    if area == 0.0 {
        return;
    }
    let plain = a.uv == b.uv && a.uv == c.uv;
    let same = a.color == b.color && a.color == c.color;
    let texel = if plain { sample(tex, a.uv.x, a.uv.y) } else { Color32::WHITE };
    let cross = |p: &Vertex, q: &Vertex, y: f64| f64::from(p.pos.x) + (y - f64::from(p.pos.y)) * f64::from(q.pos.x - p.pos.x) / f64::from(q.pos.y - p.pos.y);
    let grad = |f: &dyn Fn(&Vertex) -> f32| {
        let (p, q) = (f64::from(f(&b) - f(&a)), f64::from(f(&c) - f(&a)));
        let dx = (p * f64::from(c.pos.y - a.pos.y) - q * f64::from(b.pos.y - a.pos.y)) / area;
        let dy = (q * f64::from(b.pos.x - a.pos.x) - p * f64::from(c.pos.x - a.pos.x)) / area;
        (f64::from(f(&a)), dx, dy)
    };
    let col: [(f64, f64, f64); 4] = std::array::from_fn(|k| if same { (0.0, 0.0, 0.0) } else { grad(&|v: &Vertex| f32::from(v.color.to_array()[k])) });
    let (gu, gv) = if plain { ((0.0, 0.0, 0.0), (0.0, 0.0, 0.0)) } else { (grad(&|v: &Vertex| v.uv.x), grad(&|v: &Vertex| v.uv.y)) };
    for y in first(a.pos.y).max(clip.y0)..first(c.pos.y).min(clip.y1) {
        let yc = f64::from(y) + 0.5;
        let l = cross(&a, &c, yc);
        let r = if yc < f64::from(b.pos.y) { cross(&a, &b, yc) } else { cross(&b, &c, yc) };
        let (l, r) = if l < r { (l, r) } else { (r, l) };
        let (x0, x1) = (((l - 0.5).ceil() as i32).max(clip.x0), ((r - 0.5).ceil() as i32).min(clip.x1));
        if x0 >= x1 {
            continue;
        }
        let px = row(y, x0, x1);
        if same && plain {
            let (s, sa) = modulate(a.color, texel);
            fill(px, s, sa);
            continue;
        }
        let at = |g: &(f64, f64, f64)| g.0 + (f64::from(x0) + 0.5 - f64::from(a.pos.x)) * g.1 + (yc - f64::from(a.pos.y)) * g.2;
        let mut v: [f32; 4] = std::array::from_fn(|k| at(&col[k]) as f32 + 0.5);
        let dv: [f32; 4] = std::array::from_fn(|k| col[k].1 as f32);
        let (mut u, mut w) = (at(&gu), at(&gv));
        for d in px {
            let c = if same { a.color } else { Color32::from_rgba_premultiplied(v[0] as u8, v[1] as u8, v[2] as u8, v[3] as u8) };
            let (s, sa) = modulate(c, if plain { texel } else { sample(tex, u as f32, w as f32) });
            *d = over(*d, s, sa);
            for k in 0..4 {
                v[k] += dv[k];
            }
            u += gu.1;
            w += gv.1;
        }
    }
}
