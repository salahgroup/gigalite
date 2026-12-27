use crate::lang::tr;
use super::theme;
use crate::install::{self, Options, Places};
use egui::*;
use std::path::PathBuf;

pub struct Setup {
    opts: Options,
    remove: bool,
    state: Option<Result<Option<PathBuf>, String>>,
    applied: bool,
}
impl Setup {
    pub fn new(remove: bool) -> Self {
        crate::lang::choose(&super::Settings::load().lang);
        Setup { opts: Options { desktop: true, associate: true }, remove, state: None, applied: false }
    }
    pub fn window(&mut self, ui: &mut Ui) {
        if !self.applied {
            self.applied = true;
            theme::fonts(ui.ctx(), "", "");
            theme::apply(ui.ctx(), true, 15.0);
        }
        CentralPanel::default().show(ui, |ui| {
            ui.add_space(10.0);
            ui.heading(if self.remove { tr("Désinstaller GigaLite") } else { tr("Installer GigaLite") });
            ui.add_space(8.0);
            let close = |ui: &Ui| ui.ctx().send_viewport_cmd(ViewportCommand::Close);
            match &self.state {
                None if self.remove => {
                    ui.label(tr("Le programme, ses raccourcis et ses associations de fichiers seront retirés. Vos bases, vos projets et vos réglages restent en place."));
                    ui.add_space(12.0);
                    ui.horizontal(|ui| {
                        if theme::danger(ui, true, tr("Désinstaller")).clicked() {
                            self.state = Some(Places::system().and_then(|p| install::uninstall(&p)).map(|()| None).map_err(|e| e.0));
                        }
                        if ui.button(tr("Annuler")).clicked() {
                            close(ui);
                        }
                    });
                }
                None => {
                    let to = Places::system().map(|p| p.dir.display().to_string()).unwrap_or_else(|e| e.0);
                    ui.label(tr("Installation pour votre compte, sans droits d'administrateur, dans :"));
                    ui.monospace(to);
                    ui.add_space(8.0);
                    ui.checkbox(&mut self.opts.associate, tr("Proposer GigaLite pour ouvrir les fichiers .db, .sqlite et .glproj"));
                    ui.checkbox(&mut self.opts.desktop, tr("Créer un raccourci sur le bureau"));
                    ui.add_space(12.0);
                    ui.horizontal(|ui| {
                        if theme::primary(ui, true, tr("Installer")).clicked() {
                            self.state = Some(Places::system().and_then(|p| install::install(&p, &self.opts)).map(Some).map_err(|e| e.0));
                        }
                        if ui.button(tr("Annuler")).clicked() {
                            close(ui);
                        }
                    });
                }
                Some(Ok(exe)) => {
                    ui.colored_label(theme::ok(), if exe.is_some() { tr("GigaLite est installé.") } else { tr("GigaLite est désinstallé.") });
                    if exe.is_some() && self.opts.associate {
                        ui.label(tr("Pour l'utiliser par défaut, choisissez-le dans les réglages du système."));
                        if ui.button(tr("Ouvrir les applications par défaut…")).clicked() {
                            let _ = install::choose_default();
                        }
                    }
                    ui.add_space(12.0);
                    ui.horizontal(|ui| {
                        if let Some(e) = exe {
                            if theme::primary(ui, true, tr("Lancer GigaLite")).clicked() {
                                let _ = std::process::Command::new(e).spawn();
                                close(ui);
                            }
                        }
                        if ui.button(tr("Fermer")).clicked() {
                            close(ui);
                        }
                    });
                }
                Some(Err(e)) => {
                    ui.colored_label(theme::bad(), e);
                    ui.add_space(12.0);
                    if ui.button(tr("Fermer")).clicked() {
                        close(ui);
                    }
                }
            }
        });
    }
}
impl crate::window::Program for Setup {
    fn update(&mut self, ui: &mut Ui) {
        self.window(ui);
    }
}
