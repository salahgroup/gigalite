use super::icons::Icon;
use egui::*;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

const fn hex(c: u32) -> Color32 {
    Color32::from_rgb((c >> 16) as u8, (c >> 8) as u8, c as u8)
}

#[derive(Clone, Copy)]
pub struct Palette {
    pub panel: Color32,
    pub sheet: Color32,
    pub stripe: Color32,
    pub card: Color32,
    pub control: Color32,
    pub hover: Color32,
    pub press: Color32,
    pub border: Color32,
    pub outline: Color32,
    pub text: Color32,
    pub muted: Color32,
    pub accent: Color32,
    pub select: Color32,
    pub on_select: Color32,
    pub primary: Color32,
    pub primary_hover: Color32,
    pub on_primary: Color32,
    pub danger: Color32,
    pub danger_hover: Color32,
    pub ok: Color32,
    pub warn: Color32,
    pub bad: Color32,
}

pub const DARK: Palette = Palette {
    panel: hex(0x0F172A),
    sheet: hex(0x0B1120),
    stripe: hex(0x10192C),
    card: hex(0x1B2336),
    control: hex(0x1E293B),
    hover: hex(0x2B3950),
    press: hex(0x1E3A8A),
    border: hex(0x2C3A50),
    outline: hex(0x64748B),
    text: hex(0xE2E8F0),
    muted: hex(0x94A3B8),
    accent: hex(0x60A5FA),
    select: hex(0x1E3A8A),
    on_select: hex(0xBFDBFE),
    primary: hex(0x22C55E),
    primary_hover: hex(0x4ADE80),
    on_primary: hex(0x0F172A),
    danger: hex(0xDC2626),
    danger_hover: hex(0xB91C1C),
    ok: hex(0x4ADE80),
    warn: hex(0xFBBF24),
    bad: hex(0xF87171),
};
pub const LIGHT: Palette = Palette {
    panel: hex(0xF1F5F9),
    sheet: hex(0xFFFFFF),
    stripe: hex(0xF8FAFC),
    card: hex(0xFFFFFF),
    control: hex(0xE2E8F0),
    hover: hex(0xD3DCE8),
    press: hex(0xBFDBFE),
    border: hex(0xCBD5E1),
    outline: hex(0x64748B),
    text: hex(0x1E293B),
    muted: hex(0x475569),
    accent: hex(0x1D4ED8),
    select: hex(0xCFE1FE),
    on_select: hex(0x1E40AF),
    primary: hex(0x15803D),
    primary_hover: hex(0x166534),
    on_primary: hex(0xFFFFFF),
    danger: hex(0xDC2626),
    danger_hover: hex(0xB91C1C),
    ok: hex(0x15803D),
    warn: hex(0xA14408),
    bad: hex(0xB91C1C),
};

static IS_DARK: AtomicBool = AtomicBool::new(true);

pub fn cur() -> &'static Palette {
    if IS_DARK.load(Ordering::Relaxed) { &DARK } else { &LIGHT }
}
pub fn ok() -> Color32 {
    cur().ok
}
pub fn warn() -> Color32 {
    cur().warn
}
pub fn bad() -> Color32 {
    cur().bad
}

pub const MARKS: [Color32; 4] = [hex(0xD64541), hex(0x2EA066), hex(0xD68910), hex(0x4682DC)];
pub const SERIES: [Color32; 6] = [hex(0x4285EB), hex(0xEB832D), hex(0x26A678), hex(0xC454A8), hex(0xD6AA1E), hex(0x7868D6)];

static SYNTAX: std::sync::RwLock<Option<[[[u8; 3]; 6]; 2]>> = std::sync::RwLock::new(None);

pub fn set_syntax(c: Option<[[[u8; 3]; 6]; 2]>) {
    *SYNTAX.write().unwrap() = c;
}
pub fn syntax(dark: bool) -> [Color32; 6] {
    match *SYNTAX.read().unwrap() {
        Some(c) => c[usize::from(dark)].map(|[r, g, b]| Color32::from_rgb(r, g, b)),
        None => default_syntax(dark),
    }
}
pub fn default_syntax(dark: bool) -> [Color32; 6] {
    if dark { [hex(0x7DB3FF), hex(0x98D982), hex(0xF0B878), hex(0x8492A8), hex(0xCDB0F0), hex(0x5FD3D3)] } else { [hex(0x145AC8), hex(0x1E7032), hex(0x9A4D00), hex(0x64748B), hex(0x783CAA), hex(0x00707A)] }
}

pub fn families() -> (Vec<String>, Vec<String>) {
    let mut all = std::collections::BTreeSet::new();
    let mut code = std::collections::BTreeSet::new();
    for f in super::picture::FONTS.faces() {
        if let Some((n, _)) = f.families.first().filter(|n| !n.0.starts_with(['.', '@'])) {
            all.insert(n.clone());
            if f.monospaced {
                code.insert(n.clone());
            }
        }
    }
    (all.into_iter().collect(), code.into_iter().collect())
}
fn family(name: &str) -> Option<FontData> {
    use resvg::usvg::fontdb::{Family, Query};
    let d = &super::picture::FONTS;
    let id = d.query(&Query { families: &[Family::Name(name)], ..Default::default() })?;
    d.with_face_data(id, |b, i| FontData { index: i, ..FontData::from_owned(b.to_vec()) })
}

pub fn fonts(ctx: &Context, ui_font: &str, code_font: &str) {
    let mut f = FontDefinitions::default();
    let mut add = |name: &str, data: Option<FontData>, fam: &[FontFamily], first: bool| {
        if let Some(d) = data {
            f.font_data.insert(name.into(), Arc::new(d));
            for x in fam {
                let l = f.families.entry(x.clone()).or_default();
                l.insert(if first { 0 } else { l.len() }, name.into());
            }
        }
    };
    let (dir, body, code, extra) = if cfg!(windows) {
        (std::env::var_os("WINDIR").map(|w| std::path::PathBuf::from(w).join("Fonts")).unwrap_or_default(), "segoeui.ttf", "consola.ttf", "seguisym.ttf")
    } else if cfg!(target_os = "macos") {
        ("/System/Library/Fonts".into(), "SFNS.ttf", "Menlo.ttc", "Apple Symbols.ttf")
    } else {
        ("/usr/share/fonts/truetype/dejavu".into(), "DejaVuSans.ttf", "DejaVuSansMono.ttf", "DejaVuSans.ttf")
    };
    let file = |n: &str| std::fs::read(dir.join(n)).ok().map(FontData::from_owned);
    add("base", file(body), &[FontFamily::Proportional], true);
    add("code", file(code), &[FontFamily::Monospace], true);
    add("symboles", file(extra), &[FontFamily::Proportional, FontFamily::Monospace], false);
    if !ui_font.is_empty() {
        add("choix", family(ui_font), &[FontFamily::Proportional], true);
    }
    if !code_font.is_empty() {
        add("choix-code", family(code_font), &[FontFamily::Monospace], true);
    }
    ctx.set_fonts(f);
}

pub fn apply(ctx: &Context, dark: bool, size: f32) {
    IS_DARK.store(dark, Ordering::Relaxed);
    let p = cur();
    let mut v = if dark { Visuals::dark() } else { Visuals::light() };
    v.panel_fill = p.panel;
    v.window_fill = p.card;
    v.extreme_bg_color = p.sheet;
    v.faint_bg_color = p.stripe;
    v.weak_text_color = Some(p.muted);
    v.selection.bg_fill = p.select;
    v.selection.stroke = Stroke::new(1.0, p.on_select);
    v.hyperlink_color = p.accent;
    v.window_corner_radius = CornerRadius::same(8);
    v.menu_corner_radius = CornerRadius::same(6);
    v.window_stroke = Stroke::new(1.0, p.border);
    let w = &mut v.widgets;
    w.noninteractive.bg_stroke = Stroke::new(1.0, p.border);
    w.noninteractive.weak_bg_fill = p.card;
    w.noninteractive.fg_stroke.color = p.text;
    for (s, fill) in [(&mut w.inactive, p.control), (&mut w.hovered, p.hover), (&mut w.active, p.press), (&mut w.open, p.hover)] {
        s.weak_bg_fill = fill;
        s.bg_fill = fill;
        s.expansion = 0.0;
        s.fg_stroke = Stroke::new(1.4, p.text);
        s.bg_stroke = Stroke::new(1.0, p.border);
    }
    w.hovered.bg_stroke.color = p.outline;
    w.active.bg_stroke.color = p.accent;
    for s in [&mut w.noninteractive, &mut w.inactive, &mut w.hovered, &mut w.active, &mut w.open] {
        s.corner_radius = CornerRadius::same(4);
    }
    ctx.set_theme(if dark { Theme::Dark } else { Theme::Light });
    ctx.set_visuals(v);
    ctx.all_styles_mut(|s| {
        s.animation_time = 0.0;
        s.spacing.item_spacing = vec2(8.0, 6.0);
        s.spacing.button_padding = vec2(8.0, 4.0);
        s.spacing.menu_margin = Margin::same(6);
        s.spacing.window_margin = Margin::same(16);
        s.spacing.interact_size.y = size + 12.0;
        for (t, z, f) in [
            (TextStyle::Body, size, FontFamily::Proportional),
            (TextStyle::Button, size, FontFamily::Proportional),
            (TextStyle::Small, (size * 0.88).max(12.0), FontFamily::Proportional),
            (TextStyle::Heading, size * 1.35, FontFamily::Proportional),
            (TextStyle::Monospace, size, FontFamily::Monospace),
        ] {
            s.text_styles.insert(t, FontId::new(z, f));
        }
    });
}

fn filled<'a>(ui: &mut Ui, enabled: bool, fill: Color32, hover: Color32, on: Color32, atoms: impl IntoAtoms<'a>) -> Response {
    let old = ui.visuals().widgets.clone();
    let w = &mut ui.visuals_mut().widgets;
    for (s, f) in [(&mut w.noninteractive, fill), (&mut w.inactive, fill), (&mut w.hovered, hover), (&mut w.active, hover)] {
        s.weak_bg_fill = f;
        s.bg_stroke = Stroke::new(1.0, f);
        s.fg_stroke.color = on;
    }
    let r = ui.add_enabled(enabled, Button::new(atoms));
    ui.visuals_mut().widgets = old;
    r
}
pub fn primary<'a>(ui: &mut Ui, enabled: bool, atoms: impl IntoAtoms<'a>) -> Response {
    let p = cur();
    filled(ui, enabled, p.primary, p.primary_hover, p.on_primary, atoms)
}
pub fn danger<'a>(ui: &mut Ui, enabled: bool, atoms: impl IntoAtoms<'a>) -> Response {
    let p = cur();
    filled(ui, enabled, p.danger, p.danger_hover, Color32::WHITE, atoms)
}

pub fn note(ui: &mut Ui, icon: Icon, color: Color32, text: impl Into<String>) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 5.0;
        icon.show(ui, 14.0, color);
        ui.colored_label(color, text.into());
    });
}

pub fn empty(ui: &mut Ui, icon: Icon, title: &str, hint: &str) {
    ui.vertical_centered(|ui| {
        ui.add_space((ui.available_height() * 0.22).min(120.0));
        icon.show(ui, 34.0, cur().muted);
        ui.add_space(6.0);
        ui.label(RichText::new(title).strong());
        if !hint.is_empty() {
            ui.add(Label::new(RichText::new(hint).weak()).wrap());
        }
    });
}

pub fn focus_ring(ctx: &Context) {
    let id = Id::unique("focus clavier");
    let mut on: bool = ctx.data(|d| d.get_temp(id)).unwrap_or(false);
    ctx.input(|i| {
        if i.key_pressed(Key::Tab) {
            on = true;
        }
        if i.pointer.any_pressed() {
            on = false;
        }
    });
    ctx.data_mut(|d| d.insert_temp(id, on));
    if !on {
        return;
    }
    if let Some(r) = ctx.memory(|m| m.focused()).and_then(|f| ctx.read_response(f)) {
        if r.interact_rect.is_positive() && r.interact_rect.height() < 120.0 {
            ctx.layer_painter(r.layer_id).rect_stroke(r.interact_rect.expand(2.0), 5.0, Stroke::new(2.0, cur().accent), StrokeKind::Outside);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lum(c: Color32) -> f32 {
        let f = |v: u8| {
            let v = f32::from(v) / 255.0;
            if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
        };
        0.2126 * f(c.r()) + 0.7152 * f(c.g()) + 0.0722 * f(c.b())
    }
    fn ratio(a: Color32, b: Color32) -> f32 {
        let (a, b) = (lum(a), lum(b));
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }

    #[test]
    fn contrastes_lisibles() {
        for (n, p) in [("sombre", DARK), ("clair", LIGHT)] {
            for (f, fg) in [("texte", p.text), ("discret", p.muted), ("accent", p.accent), ("ok", p.ok), ("alerte", p.warn), ("erreur", p.bad)] {
                for (b, bg) in [("panneau", p.panel), ("grille", p.sheet), ("rayure", p.stripe), ("carte", p.card)] {
                    assert!(ratio(fg, bg) >= 4.5, "{n} : {f} sur {b} = {:.2}", ratio(fg, bg));
                }
            }
            for (f, fg, bg) in [("bouton", p.text, p.control), ("survol", p.text, p.hover), ("choisi", p.on_select, p.select), ("principal", p.on_primary, p.primary), ("principal survolé", p.on_primary, p.primary_hover), ("danger", Color32::WHITE, p.danger), ("danger survolé", Color32::WHITE, p.danger_hover)] {
                assert!(ratio(fg, bg) >= 4.5, "{n} : {f} = {:.2}", ratio(fg, bg));
            }
            for c in default_syntax(n == "sombre") {
                assert!(ratio(c, p.sheet) >= 4.5, "{n} : syntaxe {c:?} = {:.2}", ratio(c, p.sheet));
            }
            assert!(ratio(p.accent, p.panel) >= 3.0 && ratio(p.outline, p.panel) >= 3.0, "{n}");
        }
    }
}
