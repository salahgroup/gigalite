use crate::lang::{tr, trf};
use super::icons::{self, Icon};
use super::theme;
use crate::db::thousands;
use egui::*;
use regex::{NoExpand, Regex, RegexBuilder};
use std::ops::Range;

const MAX: usize = 100_000;

#[derive(Default)]
pub struct Find {
    pub open: bool,
    replace: bool,
    pub q: String,
    pub with: String,
    pub case: bool,
    pub word: bool,
    pub regex: bool,
    focus: bool,
    key: String,
    text: String,
    bytes: Vec<Range<usize>>,
    chars: Vec<Range<usize>>,
    error: Option<String>,
}

impl Find {
    fn compile(&self) -> Result<Option<Regex>, String> {
        if self.q.is_empty() {
            return Ok(None);
        }
        let p = if self.regex { self.q.clone() } else { regex::escape(&self.q) };
        let p = if self.word { format!(r"\b(?:{p})\b") } else { p };
        RegexBuilder::new(&p).case_insensitive(!self.case).multi_line(true).build().map(Some).map_err(|e| e.to_string().lines().last().unwrap_or_default().trim().to_string())
    }
    pub fn refresh(&mut self, text: &str) {
        let key = format!("{}{}{}{}", u8::from(self.case), u8::from(self.word), u8::from(self.regex), self.q);
        if key == self.key && text == self.text {
            return;
        }
        self.key = key;
        self.text = text.into();
        self.bytes.clear();
        self.chars.clear();
        self.error = None;
        match self.compile() {
            Ok(Some(re)) => self.bytes = re.find_iter(text).map(|m| m.range()).filter(|r| !r.is_empty()).take(MAX).collect(),
            Ok(None) => {}
            Err(e) => self.error = Some(e),
        }
        let (mut b, mut c) = (0, 0);
        for r in &self.bytes {
            let from = c + text[b..r.start].chars().count();
            let to = from + text[r.clone()].chars().count();
            self.chars.push(from..to);
            (b, c) = (r.end, to);
        }
    }
    pub fn count(&self) -> usize {
        self.bytes.len()
    }
    pub fn next(&self, from: usize) -> Option<usize> {
        let i = self.bytes.partition_point(|r| r.start < from);
        (!self.bytes.is_empty()).then(|| i % self.bytes.len())
    }
    pub fn previous(&self, from: usize) -> Option<usize> {
        let i = self.bytes.partition_point(|r| r.end <= from);
        (!self.bytes.is_empty()).then(|| (i + self.bytes.len() - 1) % self.bytes.len())
    }
    pub fn replace_at(&mut self, text: &mut String, i: usize) -> Option<usize> {
        let re = self.compile().ok()??;
        let r = self.bytes.get(i)?.clone();
        let mut new = String::new();
        if self.regex {
            re.captures_at(text, r.start)?.expand(&self.with, &mut new);
        } else {
            new = self.with.clone();
        }
        text.replace_range(r.clone(), &new);
        self.refresh(text);
        Some(r.start + new.len())
    }
    pub fn replace_all(&mut self, text: &mut String) -> usize {
        let Ok(Some(re)) = self.compile() else { return 0 };
        let n = re.find_iter(text).filter(|m| !m.is_empty()).count();
        if n > 0 {
            let new = if self.regex { re.replace_all(text, self.with.as_str()).into_owned() } else { re.replace_all(text, NoExpand(&self.with)).into_owned() };
            *text = new;
            self.refresh(text);
        }
        n
    }
    pub fn show(&mut self, replace: bool, selected: &str) {
        if !selected.is_empty() && !selected.contains('\n') && selected.chars().count() < 200 {
            self.q = selected.into();
        }
        self.replace = replace || self.open && self.replace;
        self.open = true;
        self.focus = true;
    }

    pub fn bar(&mut self, ui: &mut Ui, text: &mut String, sel: &Range<usize>) -> Option<Range<usize>> {
        let (f3, back) = ui.input_mut(|i| {
            let back = i.consume_key(Modifiers::SHIFT, Key::F3);
            (i.consume_key(Modifiers::NONE, Key::F3), back)
        });
        if !self.open && !((f3 || back) && !self.q.is_empty()) {
            return None;
        }
        self.refresh(text);
        let at = self.bytes.iter().position(|r| r == sel);
        let mut go = if back { self.previous(sel.start) } else { f3.then(|| self.next(sel.end)).flatten() };
        if self.open {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 5.0;
                let r = ui.add(TextEdit::singleline(&mut self.q).hint_text(tr("Rechercher dans le SQL")).desired_width(210.0));
                if std::mem::take(&mut self.focus) {
                    r.request_focus();
                }
                if r.changed() {
                    self.refresh(text);
                    go = self.next(sel.start);
                }
                if r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                    go = if ui.input(|i| i.modifiers.shift) { self.previous(sel.start) } else { self.next(sel.end) };
                    self.focus = true;
                }
                if r.has_focus() && ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
                    self.open = false;
                }
                for (on, l, t) in [(&mut self.case, "Aa", tr("Respecter la casse")), (&mut self.word, tr("mot"), tr("Mot entier")), (&mut self.regex, ".*", tr("Expression régulière"))] {
                    let r = ui.add(Button::selectable(*on, l).frame_when_inactive(true));
                    r.widget_info(|| WidgetInfo::selected(accesskit::Role::CheckBox, true, *on, t));
                    if r.on_hover_text(t).clicked() {
                        *on ^= true;
                    }
                }
                self.refresh(text);
                let some = !self.bytes.is_empty();
                if ui.add_enabled(some, Button::new(tr("Précédent"))).on_hover_text(tr("Maj+F3")).clicked() {
                    go = self.previous(sel.start);
                }
                if ui.add_enabled(some, Button::new(tr("Suivant"))).on_hover_text("F3").clicked() {
                    go = self.next(sel.end);
                }
                let n = self.bytes.len();
                if let Some(e) = &self.error {
                    ui.colored_label(theme::bad(), e);
                } else if !self.q.is_empty() {
                    let of = format!("{}{}", thousands(n as u64), if n == MAX { "+" } else { "" });
                    ui.weak(match at {
                        _ if n == 0 => tr("Aucune occurrence").to_string(),
                        Some(i) => trf!("{} sur {of}", "{} of {of}", thousands(i as u64 + 1)),
                        None => trf!("{of} trouvées", "{of} found"),
                    });
                }
                if !self.replace && ui.button(tr("Remplacer…")).on_hover_text("Ctrl+H").clicked() {
                    self.replace = true;
                }
                if icons::only(ui, true, false, Icon::Close, tr("Fermer la recherche"), tr("Échap")).clicked() {
                    self.open = false;
                }
            });
            if self.replace && self.open {
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing.x = 5.0;
                    ui.add(TextEdit::singleline(&mut self.with).hint_text(tr("Remplacer par")).desired_width(210.0)).on_hover_text(tr("Avec une expression régulière : $1, $2… reprennent les groupes"));
                    let some = !self.bytes.is_empty();
                    if ui.add_enabled(some, Button::new(tr("Remplacer"))).clicked() {
                        go = match at {
                            Some(i) => self.replace_at(text, i).and_then(|end| self.next(end)),
                            None => self.next(sel.start),
                        };
                    }
                    if ui.add_enabled(some, Button::new(tr("Tout remplacer"))).clicked() {
                        self.replace_all(text);
                        go = None;
                    }
                });
            }
        }
        go.and_then(|i| self.chars.get(i).cloned())
    }

    pub fn paint(&self, p: &Painter, galley: &Galley, at: Pos2, clip: Rect) {
        if !self.open || self.chars.is_empty() {
            return;
        }
        let first = galley.cursor_from_pos(clip.min - at).index.0;
        let last = galley.cursor_from_pos(clip.max - at).index.0;
        let line = first.saturating_sub(4000);
        let i = self.chars.partition_point(|r| r.end < line);
        let c = theme::cur().warn;
        for r in self.chars[i..].iter().take_while(|r| r.start <= last).take(2000) {
            let (a, b) = (galley.pos_from_cursor(text::CCursor::new(r.start)), galley.pos_from_cursor(text::CCursor::new(r.end)));
            if (a.top() - b.top()).abs() < 1.0 {
                p.rect(Rect::from_min_max(a.left_top(), b.right_bottom()).translate(at.to_vec2()), 2.0, c.gamma_multiply(0.22), Stroke::new(1.0, c.gamma_multiply(0.7)), StrokeKind::Inside);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recherche_et_remplacement() {
        let mut t = "SELECT été, id FROM t WHERE ID=1 AND idx=2".to_string();
        let mut f = Find { q: "id".into(), ..Default::default() };
        f.refresh(&t);
        assert_eq!(f.count(), 3);
        assert_eq!(f.chars[0], 12..14);
        assert_eq!((f.next(16), f.next(999), f.previous(0)), (Some(1), Some(0), Some(2)));
        f.word = true;
        f.refresh(&t);
        assert_eq!(f.count(), 2);
        f.case = true;
        f.with = "$1".into();
        assert_eq!(f.replace_all(&mut t), 1);
        assert_eq!(t, "SELECT été, $1 FROM t WHERE ID=1 AND idx=2");
        let mut f = Find { q: r"(\w+)=(\d)".into(), with: "$2=$1".into(), regex: true, ..Default::default() };
        f.refresh(&t);
        let end = f.replace_at(&mut t, 0).unwrap();
        assert!(t.contains("WHERE 1=ID AND") && f.next(end) == Some(0));
        f.q = "(".into();
        f.refresh(&t);
        assert!(f.error.is_some() && f.count() == 0);
    }
}
