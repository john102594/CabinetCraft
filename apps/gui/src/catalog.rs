//! "Bibliotecas" windows: the board materials and edge bandings of this machine, Polyboard-style tables.
//! The library is global; a project keeps the copies it uses (`material.use`, `material.push`).

use eframe::egui;

use crate::App;

/// Which library window is shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Materials,
    Edges,
}

impl Kind {
    pub(crate) fn title(self) -> &'static str {
        match self {
            Kind::Materials => "Material - boards…",
            Kind::Edges => "Material - edge bandings…",
        }
    }
}

/// State of the two library windows: which one is open and its unsaved edits.
#[derive(Default)]
pub struct State {
    pub open: Option<Kind>,
}

impl App {
    /// The "Bibliotecas" windows; called once per frame next to the other windows.
    pub(crate) fn catalog_windows(&mut self, ctx: &egui::Context) {
        let Some(kind) = self.catalog.open else {
            return;
        };
        let mut open = true;
        egui::Window::new(crate::i18n::t(kind.title()))
            .open(&mut open)
            .default_width(820.0)
            .show(ctx, |ui| {
                ui.weak(crate::i18n::t(
                    "The library lives on this machine; every project keeps the materials it uses.",
                ));
                ui.separator();
                ui.label(crate::i18n::t(format!("{:?}: not built yet", kind)));
            });
        if !open {
            self.catalog.open = None;
        }
    }
}
