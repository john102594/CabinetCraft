//! Libraries > 3D components: import appliance/component models and place them in a part or project.

use std::path::PathBuf;

use cabinetcraft_core::design;
use eframe::egui;
use serde_json::json;

use crate::App;

fn examples_dir() -> PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/appliances")
}

fn category_label(category: &str) -> String {
    crate::i18n::t(if category.is_empty() {
        "Other"
    } else {
        category
    })
}

impl App {
    pub(crate) fn components_window(&mut self, ctx: &egui::Context) {
        if !self.components_open {
            return;
        }
        let mut open = true;
        let entries = design::components::load();
        let examples = examples_dir();
        let can_place_part = self.session.is_some() && self.aux_tab.is_none();
        let can_place_project =
            matches!(self.aux_tab, Some(crate::AuxKind::Project)) && self.project.is_some();
        let can_place = can_place_part || can_place_project;
        let mut import_path: Option<PathBuf> = None;
        let mut import_examples = false;
        let mut remove: Option<String> = None;
        let mut place: Option<String> = None;

        egui::Window::new(crate::i18n::t("3D components"))
            .open(&mut open)
            .default_width(680.0)
            .show(ctx, |ui| {
                ui.weak(crate::i18n::t(
                    "Import GLB, glTF or OBJ models of appliances and other components; the files are copied into the global component library.",
                ));
                ui.horizontal_wrapped(|ui| {
                    if ui.button(crate::i18n::t("Import 3D model…")).clicked()
                        && let Some(path) = rfd::FileDialog::new()
                            .add_filter(
                                crate::i18n::t("3D models (GLB, glTF, OBJ)"),
                                &["glb", "gltf", "obj"],
                            )
                            .pick_file()
                    {
                        import_path = Some(path);
                    }
                    if examples.is_dir()
                        && ui
                            .button(crate::i18n::t("Import examples"))
                            .on_hover_text(crate::i18n::t(
                                "Load the CC0 appliance samples bundled with CabinetCraft",
                            ))
                            .clicked()
                    {
                        import_examples = true;
                    }
                });
                ui.separator();
                if entries.is_empty() {
                    ui.weak(crate::i18n::t(
                        "No components yet: import a GLB/glTF/OBJ model or the bundled examples.",
                    ));
                    return;
                }
                ui.horizontal_top(|ui| {
                    ui.vertical(|ui| {
                        ui.set_width(250.0);
                        for c in &entries {
                            let label = format!("{} · {}", c.name, category_label(&c.category));
                            if ui
                                .selectable_label(
                                    self.components_sel.as_deref() == Some(c.name.as_str()),
                                    label,
                                )
                                .clicked()
                            {
                                self.components_sel = Some(c.name.clone());
                            }
                        }
                    });
                    ui.separator();
                    ui.vertical(|ui| {
                        let current = self
                            .components_sel
                            .as_deref()
                            .and_then(|n| entries.iter().find(|c| c.name == n))
                            .or_else(|| entries.first());
                        if let Some(c) = current {
                            ui.strong(c.name.clone());
                            ui.label(format!(
                                "{}: {}",
                                crate::i18n::t("Category"),
                                category_label(&c.category)
                            ));
                            let s = c.size();
                            ui.label(format!(
                                "{} × {} × {} mm",
                                crate::num(s[0]),
                                crate::num(s[1]),
                                crate::num(s[2])
                            ));
                            ui.weak(format!("{}: {}", crate::i18n::t("File"), c.file));
                            ui.add_space(6.0);
                            if ui
                                .add_enabled(
                                    can_place,
                                    egui::Button::new(crate::i18n::t("Place in document")),
                                )
                                .clicked()
                            {
                                place = Some(c.name.clone());
                            }
                            if !can_place {
                                ui.weak(crate::i18n::t(
                                    "Open a part or project to place a component",
                                ));
                            }
                            if ui
                                .button(crate::i18n::t("Delete component"))
                                .on_hover_text(crate::i18n::t(
                                    "Remove the component from the global library",
                                ))
                                .clicked()
                            {
                                remove = Some(c.name.clone());
                            }
                        }
                    });
                });
            });

        if let Some(path) = import_path {
            match design::components::import(&path, None, None) {
                Ok((c, _)) => self.components_sel = Some(c.name),
                Err(e) => self.error = Some(e),
            }
        }
        if import_examples {
            let map = [
                ("refrigerator.glb", "Refrigerator"),
                ("microwave.glb", "Microwave"),
                ("oven.glb", "Oven"),
                ("dishwasher.glb", "Dishwasher"),
            ];
            let mut first = None;
            for (file, key) in map {
                let p = examples.join(file);
                if !p.is_file() {
                    continue;
                }
                let name = crate::i18n::t(key);
                match design::components::import(&p, Some(&name), Some(key)) {
                    Ok((c, _)) => {
                        if first.is_none() {
                            first = Some(c.name);
                        }
                    }
                    Err(e) => self.error = Some(e),
                }
            }
            if let Some(name) = first {
                self.components_sel = Some(name);
            }
        }
        if let Some(name) = remove {
            match design::components::remove(&name) {
                Ok(_) => {
                    if self.components_sel.as_deref() == Some(name.as_str()) {
                        self.components_sel = None;
                    }
                }
                Err(e) => self.error = Some(e),
            }
        }
        if let Some(name) = place {
            if can_place_project {
                if let Some(p) = &mut self.project {
                    let _ = p.place_component(&name);
                }
            } else if can_place_part {
                let args = json!({"name": name, "position": [self.free_x(), 0.0, 0.0]});
                if let Some(v) = self.exec_ret("component.add", args)
                    && let Some(id) = v.get("id").and_then(serde_json::Value::as_u64)
                {
                    self.selection.clear();
                    self.object_sel = None;
                    self.furniture_sel = Some(id as u32);
                }
            }
        }
        self.components_open = open;
    }
}
