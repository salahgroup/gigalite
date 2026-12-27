use crate::lang::tr;
use crate::db::{Error, Res};
use resvg::{tiny_skia, usvg};
use std::path::Path;
use std::sync::{Arc, LazyLock};

pub static FONTS: LazyLock<Arc<usvg::fontdb::Database>> = LazyLock::new(|| {
    let mut d = usvg::fontdb::Database::new();
    d.load_system_fonts();
    let has = |d: &usvg::fontdb::Database, n: &str| d.faces().any(|f| f.families.iter().any(|x| x.0 == n));
    if let Some(n) = ["Segoe UI", "Helvetica Neue", "Helvetica", "Arial", "DejaVu Sans", "Noto Sans", "Liberation Sans"].into_iter().find(|n| has(&d, n)) {
        d.set_sans_serif_family(n);
    }
    Arc::new(d)
});

pub fn png(svg: &str, scale: f32) -> Res<Vec<u8>> {
    let opt = usvg::Options { font_family: "sans-serif".into(), ..Default::default() };
    let font = usvg::FontdbResolver::new(|| FONTS.clone());
    let image_href = usvg::ImageHrefResolver { resolve_string: Box::new(|_, _, _| None), ..Default::default() };
    let tree = usvg::Tree::from_str(svg, &opt, &usvg::Resolvers { image_href, font: &font }).map_err(|e| Error(e.to_string()))?;
    let s = tree.size();
    let k = scale.min(12_000.0 / s.width().max(s.height()));
    let (w, h) = ((s.width() * k).ceil() as u32, (s.height() * k).ceil() as u32);
    let mut p = tiny_skia::Pixmap::new(w.max(1), h.max(1)).ok_or(tr("Image trop grande"))?;
    resvg::render(&tree, tiny_skia::Transform::from_scale(k, k), &mut p.as_mut());
    p.encode_png().map_err(|e| Error(e.to_string()))
}
pub fn save(svg: &str, p: &Path) -> Res<()> {
    let is_png = p.extension().is_some_and(|e| e.eq_ignore_ascii_case("png"));
    let bytes = if is_png { png(svg, 2.0)? } else { svg.as_bytes().to_vec() };
    Ok(std::fs::write(p, bytes)?)
}
pub fn esc(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => o += "&amp;",
            '<' => o += "&lt;",
            '>' => o += "&gt;",
            '"' => o += "&quot;",
            '\n' | '\t' => o.push(c),
            c if (c as u32) < 0x20 || matches!(c as u32, 0xFFFE | 0xFFFF) => o.push(' '),
            c => o.push(c),
        }
    }
    o
}
pub fn ask(name: &str) -> Option<std::path::PathBuf> {
    rfd::FileDialog::new().set_file_name(name).add_filter(tr("Image PNG"), &["png"]).add_filter(tr("Dessin SVG"), &["svg"]).save_file()
}
