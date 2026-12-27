use tiny_skia::{Color, Pixmap};

mod config;
mod font_preference;
mod skrifa_renderer;

#[derive(Debug)]
pub struct TitleText {
    imp: skrifa_renderer::SkrifaTitleText,
}

impl TitleText {
    pub fn new(color: Color) -> Option<Self> {
        Some(Self {
            imp: skrifa_renderer::SkrifaTitleText::new(color),
        })
    }

    pub fn update_scale(&mut self, scale: u32) {
        self.imp.update_scale(scale)
    }

    pub fn update_title(&mut self, title: impl Into<String>) {
        self.imp.update_title(title)
    }

    pub fn update_color(&mut self, color: Color) {
        self.imp.update_color(color)
    }

    pub fn pixmap(&self) -> Option<&Pixmap> {
        self.imp.pixmap()
    }
}
