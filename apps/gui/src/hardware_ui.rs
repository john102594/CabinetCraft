//! Hardware library window: hinges, drawer runners and handles with their price and drilling.

use cabinetcraft_core::design::hardware_catalog::{self, Hardware, Kind};
use eframe::egui;

pub struct State {
    pub open: bool,
    entries: Vec<Hardware>,
    selected: Option<usize>,
    draft: Option<Hardware>,
    error: Option<String>,
    status: String,
}

impl Default for State {
    fn default() -> Self {
        State { open: false, entries: Vec::new(), selected: None, draft: None, error: None, status: String::new() }
    }
}

impl State {
    /// Loads the library and shows the first entry, like the material and edge windows.
    pub fn enter(&mut self) {
        self.entries = hardware_catalog::load();
        self.selected = (!self.entries.is_empty()).then_some(0);
        self.draft = self.entries.first().cloned();
        self.error = None;
        self.status.clear();
        self.open = true;
    }

    fn free_name(&self, base: &str) -> String {
        let mut name = base.to_string();
        let mut n = 2;
        while self.entries.iter().any(|h| h.name == name) {
            name = format!("{base} {n}");
            n += 1;
        }
        name
    }

    pub fn window(&mut self, ctx: &egui::Context) {
        use crate::i18n::t;
        if !self.open {
            return;
        }
        let mut open = self.open;
        egui::Window::new(t("Hardware library"))
            .open(&mut open)
            .default_size([760.0, 560.0])
            .resizable(true)
            .show(ctx, |ui| {
                ui.weak(t("The catalogue is global to this machine; parts keep the copies they use (hardware.use)."));
                ui.separator();
                ui.horizontal(|ui| {
                    if ui.button(t("New")).clicked() {
                        let mut h = Hardware::default();
                        h.name = self.free_name("New hinge");
                        self.selected = None;
                        self.draft = Some(h);
                        self.error = None;
                    }
                    if ui.add_enabled(self.selected.is_some(), egui::Button::new(t("Duplicate"))).clicked()
                        && let Some(source) = self.entries.get(self.selected.unwrap_or(0)).cloned()
                    {
                        let mut h = source;
                        h.name = self.free_name(&h.name);
                        self.selected = None;
                        self.draft = Some(h);
                        self.error = None;
                    }
                    if ui.add_enabled(self.selected.is_some(), egui::Button::new(t("Delete"))).clicked()
                        && let Some(h) = self.entries.get(self.selected.unwrap_or(0))
                    {
                        match hardware_catalog::remove(&h.name) {
                            Ok(list) => {
                                self.entries = list;
                                self.selected = (!self.entries.is_empty()).then_some(0);
                                self.draft = self.entries.first().cloned();
                                self.status = t("Deleted");
                                self.error = None;
                            }
                            Err(e) => self.error = Some(e),
                        }
                    }
                    if ui.add_enabled(self.draft.is_some(), egui::Button::new(t("Save library"))).clicked()
                        && let Some(h) = &self.draft
                    {
                        match hardware_catalog::upsert(h.clone()) {
                            Ok(list) => {
                                self.entries = list;
                                self.selected = self.entries.iter().position(|e| e.name == h.name);
                                self.status = t("Saved");
                                self.error = None;
                            }
                            Err(e) => self.error = Some(e),
                        }
                    }
                });
                ui.separator();
                ui.columns(2, |cols| {
                    egui::ScrollArea::vertical().id_salt("hardware_list").max_height(430.0).show(&mut cols[0], |ui| {
                        for (i, h) in self.entries.iter().enumerate() {
                            let label = format!("{}  [{}]", h.name, t(h.kind.label()));
                            if ui.selectable_label(self.selected == Some(i), label).clicked() {
                                self.selected = Some(i);
                                self.draft = Some(h.clone());
                                self.error = None;
                            }
                        }
                    });
                    if let Some(h) = &mut self.draft {
                        egui::Grid::new("hardware_fields").num_columns(2).spacing([10.0, 5.0]).show(&mut cols[1], |ui| {
                            ui.label(t("Name"));
                            ui.text_edit_singleline(&mut h.name);
                            ui.end_row();
                            ui.label(t("Kind"));
                            egui::ComboBox::from_id_salt("hardware_kind").selected_text(t(h.kind.label())).show_ui(ui, |ui| {
                                for kind in Kind::ALL {
                                    ui.selectable_value(&mut h.kind, kind, t(kind.label()));
                                }
                            });
                            ui.end_row();
                            ui.label(t("Article"));
                            ui.text_edit_singleline(&mut h.article);
                            ui.end_row();
                            ui.label(t("Unit"));
                            ui.text_edit_singleline(&mut h.unit);
                            ui.end_row();
                            ui.label(t("Price"));
                            ui.add(egui::DragValue::new(&mut h.price).speed(0.05).range(0.0..=1e6));
                            ui.end_row();
                            match h.kind {
                                Kind::Hinge => {
                                    field(ui, "Cup diameter", &mut h.cup_diameter);
                                    field(ui, "Cup depth", &mut h.cup_depth);
                                    field(ui, "Cup setback", &mut h.cup_setback);
                                    field(ui, "Plate hole diameter", &mut h.plate_diameter);
                                    field(ui, "Plate hole depth", &mut h.plate_depth);
                                    field(ui, "Plate offset", &mut h.plate_offset);
                                    field(ui, "Plate hole spacing", &mut h.plate_spacing);
                                }
                                Kind::Runner => {
                                    field(ui, "Side clearance", &mut h.side_clearance);
                                    field(ui, "Screw diameter", &mut h.screw_diameter);
                                    field(ui, "Screw depth", &mut h.screw_depth);
                                    field(ui, "Screw from the front", &mut h.screw_front);
                                    field(ui, "Second screw from the front", &mut h.screw_back);
                                    field(ui, "Minimum depth", &mut h.min_depth);
                                    field(ui, "Maximum weight", &mut h.max_weight);
                                }
                                Kind::Handle => {
                                    field(ui, "Hole diameter", &mut h.hole_diameter);
                                    field(ui, "Hole depth", &mut h.hole_depth);
                                    field(ui, "Hole spacing", &mut h.hole_spacing);
                                }
                            }
                        });
                    }
                });
                if let Some(e) = &self.error {
                    ui.colored_label(egui::Color32::from_rgb(230, 100, 100), e);
                } else if !self.status.is_empty() {
                    ui.label(&self.status);
                }
            });
        self.open = open;
        if open && self.draft.is_some() {
            // Keep the list in step with a saved draft without losing the selection.
            self.reload_if_changed();
        }
    }

    fn reload_if_changed(&mut self) {
        let Some(draft) = &self.draft else { return };
        if let Some(entry) = self.entries.iter().find(|h| h.name == draft.name) {
            if entry == draft && self.selected.is_none() {
                self.selected = self.entries.iter().position(|h| h.name == draft.name);
            }
        }
    }
}

/// One millimetre or percentage field in the form.
fn field(ui: &mut egui::Ui, label: &'static str, value: &mut f64) {
    ui.label(crate::i18n::t(label));
    ui.add(egui::DragValue::new(value).speed(0.1).range(0.0..=1e5).suffix(" mm"));
    ui.end_row();
}