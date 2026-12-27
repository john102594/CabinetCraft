//! "Bibliotecas" windows: the board materials and edge bandings of this machine, Polyboard-style tables.
//! The library is global; a project keeps the copies it uses (`material.use`, `material.push`).

use cabinetcraft_core::design::catalog;
use cabinetcraft_core::design::{EdgeMaterial, Material};
use eframe::egui;

use crate::App;

/// Which library window is shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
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

/// Columns a table can be sorted by.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SortBy {
    Name,
    Thickness,
    Price,
}

/// The entry being edited: a copy, so nothing reaches the library before OK.
enum Draft {
    Material {
        original: Option<usize>,
        value: Material,
    },
    Edge {
        original: Option<usize>,
        value: EdgeMaterial,
    },
}

/// What a button asked for; the request is applied after the window is laid out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Act {
    New,
    Duplicate,
    Delete,
    Ok,
    Cancel,
    SaveLibrary,
}

/// State of the two library windows: which one is open and its unsaved edits.
#[derive(Default)]
pub struct State {
    pub open: Option<Kind>,
    /// The library the tables were laid out from (reloaded when a window is opened).
    shown: Option<Kind>,
    materials: Vec<Material>,
    edges: Vec<EdgeMaterial>,
    selected: Option<usize>,
    draft: Option<Draft>,
    sort: Option<(SortBy, bool)>,
    advanced: bool,
    error: Option<String>,
    status: String,
}

impl State {
    /// Load the library and forget the selection and the draft of the previous opening.
    fn enter(&mut self, kind: Kind) {
        self.shown = Some(kind);
        self.materials = catalog::load_materials();
        self.edges = catalog::load_edges();
        self.selected = None;
        self.draft = None;
        self.sort = None;
        self.advanced = false;
        // Polyboard shows the first entry at once: the table and its form are one dialog.
        match kind {
            Kind::Materials if !self.materials.is_empty() => {
                self.selected = Some(0);
                self.draft = Some(Draft::Material {
                    original: Some(0),
                    value: self.materials[0].clone(),
                });
            }
            Kind::Edges if !self.edges.is_empty() => {
                self.selected = Some(0);
                self.draft = Some(Draft::Edge {
                    original: Some(0),
                    value: self.edges[0].clone(),
                });
            }
            _ => {}
        }
        self.error = None;
        self.status.clear();
    }

    fn body(&mut self, ui: &mut egui::Ui, kind: Kind) {
        ui.weak(crate::i18n::t("The library is global to this machine; every project keeps the copies it uses (material.use, material.push)."));
        ui.separator();

        let mut act = None;
        ui.horizontal(|ui| {
            if ui.button(crate::i18n::t("New")).clicked() {
                act = Some(Act::New);
            }
            let has_selection = self.selected.is_some();
            if ui
                .add_enabled(
                    has_selection,
                    egui::Button::new(crate::i18n::t("Duplicate")),
                )
                .on_disabled_hover_text(crate::i18n::t("Select an entry to copy it"))
                .clicked()
            {
                act = Some(Act::Duplicate);
            }
            if ui
                .add_enabled(has_selection, egui::Button::new(crate::i18n::t("Delete")))
                .on_disabled_hover_text(crate::i18n::t(
                    "Select an entry to remove it from the library",
                ))
                .clicked()
            {
                act = Some(Act::Delete);
            }
            if ui.button(crate::i18n::t("Save library")).clicked() {
                act = Some(Act::SaveLibrary);
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if !self.status.is_empty() {
                    ui.weak(&self.status);
                }
            });
        });
        ui.add_space(4.0);

        let clicked = match kind {
            Kind::Materials => materials_table(ui, &self.materials, self.selected, &mut self.sort),
            Kind::Edges => edges_table(ui, &self.edges, self.selected, &mut self.sort),
        };
        if let Some(i) = clicked {
            self.selected = Some(i);
            self.draft = Some(match kind {
                Kind::Materials => Draft::Material {
                    original: Some(i),
                    value: self.materials[i].clone(),
                },
                Kind::Edges => Draft::Edge {
                    original: Some(i),
                    value: self.edges[i].clone(),
                },
            });
            self.error = None;
        }

        let empty = match kind {
            Kind::Materials => self.materials.is_empty(),
            Kind::Edges => self.edges.is_empty(),
        };
        if empty {
            ui.weak(crate::i18n::t(
                "The library is empty; press New to add the first entry.",
            ));
        }
        ui.separator();
        let has_draft = match (kind, &mut self.draft) {
            (Kind::Materials, Some(Draft::Material { value, .. })) => {
                material_form(ui, value, &mut self.advanced);
                true
            }
            (Kind::Edges, Some(Draft::Edge { value, .. })) => {
                edge_form(ui, value);
                true
            }
            _ => false,
        };
        if !has_draft {
            ui.weak(crate::i18n::t("Select an entry to edit it, or press New."));
        }
        if let Some(error) = &self.error {
            ui.add_space(4.0);
            ui.colored_label(ui.visuals().error_fg_color, error);
        }

        ui.separator();
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui
                .add_enabled(has_draft, egui::Button::new(crate::i18n::t("Cancel")))
                .clicked()
            {
                act = Some(Act::Cancel);
            }
            if ui
                .add_enabled(has_draft, egui::Button::new(crate::i18n::t("OK")))
                .clicked()
            {
                act = Some(Act::Ok);
            }
            if ui
                .add_enabled(
                    self.selected.is_some(),
                    egui::Button::new(crate::i18n::t("Delete")),
                )
                .on_disabled_hover_text(crate::i18n::t(
                    "Select an entry to remove it from the library",
                ))
                .clicked()
            {
                act = Some(Act::Delete);
            }
            if ui.button(crate::i18n::t("New")).clicked() {
                act = Some(Act::New);
            }
        });

        match act {
            Some(Act::New) => self.new_draft(kind),
            Some(Act::Duplicate) => self.duplicate(kind),
            Some(Act::Delete) => self.delete_selected(kind),
            Some(Act::Ok) => self.commit(kind),
            Some(Act::Cancel) => {
                self.draft = None;
                self.error = None;
            }
            Some(Act::SaveLibrary) => self.save_library(kind),
            None => {}
        }
    }

    /// A blank entry with the first free default name.
    fn new_draft(&mut self, kind: Kind) {
        self.selected = None;
        self.draft = Some(match kind {
            Kind::Materials => {
                let names: Vec<String> = self.materials.iter().map(|m| m.name.clone()).collect();
                Draft::Material {
                    original: None,
                    value: blank_material(free_name(kind, &names)),
                }
            }
            Kind::Edges => {
                let names: Vec<String> = self.edges.iter().map(|e| e.name.clone()).collect();
                Draft::Edge {
                    original: None,
                    value: blank_edge(free_name(kind, &names)),
                }
            }
        });
        self.error = None;
    }

    /// A copy of the selected entry under a free name; it is added to the library on OK.
    fn duplicate(&mut self, kind: Kind) {
        let Some(i) = self.selected else { return };
        self.draft = Some(match kind {
            Kind::Materials => {
                let Some(source) = self.materials.get(i) else {
                    return;
                };
                let names: Vec<String> = self.materials.iter().map(|m| m.name.clone()).collect();
                let mut value = source.clone();
                value.name = free_name(kind, &names);
                Draft::Material {
                    original: None,
                    value,
                }
            }
            Kind::Edges => {
                let Some(source) = self.edges.get(i) else {
                    return;
                };
                let names: Vec<String> = self.edges.iter().map(|e| e.name.clone()).collect();
                let mut value = source.clone();
                value.name = free_name(kind, &names);
                Draft::Edge {
                    original: None,
                    value,
                }
            }
        });
        self.selected = None;
        self.error = None;
    }

    /// Remove the selected entry from the library on disk.
    fn delete_selected(&mut self, kind: Kind) {
        let Some(i) = self.selected else {
            self.draft = None;
            return;
        };
        match kind {
            Kind::Materials => {
                let Some(name) = self.materials.get(i).map(|m| m.name.clone()) else {
                    return;
                };
                match catalog::remove_material(&name) {
                    Ok(list) => {
                        self.materials = list;
                        self.finish_delete();
                    }
                    Err(e) => self.error = Some(e),
                }
            }
            Kind::Edges => {
                let Some(name) = self.edges.get(i).map(|e| e.name.clone()) else {
                    return;
                };
                match catalog::remove_edge(&name) {
                    Ok(list) => {
                        self.edges = list;
                        self.finish_delete();
                    }
                    Err(e) => self.error = Some(e),
                }
            }
        }
    }

    fn finish_delete(&mut self) {
        self.selected = None;
        self.draft = None;
        self.error = None;
        self.status = crate::i18n::t("Deleted");
    }

    /// Write the working copy to the library; nothing else is written before this.
    fn commit(&mut self, kind: Kind) {
        let mut error = None;
        let mut saved = None;
        match (&self.draft, kind) {
            (Some(Draft::Material { original, value }), Kind::Materials) => {
                let mut value = value.clone();
                value.name = value.name.trim().to_string();
                if value.name.is_empty() {
                    error = Some(crate::i18n::t("Enter a name"));
                } else if self
                    .materials
                    .iter()
                    .enumerate()
                    .any(|(i, m)| m.name == value.name && Some(i) != *original)
                {
                    error = Some(crate::i18n::t("Another entry already has this name"));
                } else {
                    let name = value.name.clone();
                    let mut list = self.materials.clone();
                    match *original {
                        Some(i) if i < list.len() => list[i] = value,
                        _ => list.push(value),
                    }
                    match catalog::save_materials(&list) {
                        Ok(()) => {
                            saved = list.iter().position(|m| m.name == name);
                            self.materials = list;
                        }
                        Err(e) => error = Some(e),
                    }
                }
            }
            (Some(Draft::Edge { original, value }), Kind::Edges) => {
                let mut value = value.clone();
                value.name = value.name.trim().to_string();
                if value.name.is_empty() {
                    error = Some(crate::i18n::t("Enter a name"));
                } else if self
                    .edges
                    .iter()
                    .enumerate()
                    .any(|(i, e)| e.name == value.name && Some(i) != *original)
                {
                    error = Some(crate::i18n::t("Another entry already has this name"));
                } else {
                    let name = value.name.clone();
                    let mut list = self.edges.clone();
                    match *original {
                        Some(i) if i < list.len() => list[i] = value,
                        _ => list.push(value),
                    }
                    match catalog::save_edges(&list) {
                        Ok(()) => {
                            saved = list.iter().position(|e| e.name == name);
                            self.edges = list;
                        }
                        Err(e) => error = Some(e),
                    }
                }
            }
            _ => error = Some(crate::i18n::t("There is nothing to save.")),
        }
        if let Some(message) = error {
            self.error = Some(message);
        } else {
            self.selected = saved;
            self.draft = None;
            self.error = None;
            self.status = crate::i18n::t("Saved");
        }
    }

    /// Write the whole working copy, e.g. after reloading entries elsewhere.
    fn save_library(&mut self, kind: Kind) {
        let result = match kind {
            Kind::Materials => catalog::save_materials(&self.materials),
            Kind::Edges => catalog::save_edges(&self.edges),
        };
        match result {
            Ok(()) => {
                self.error = None;
                self.status = crate::i18n::t("Library saved");
            }
            Err(e) => self.error = Some(e),
        }
    }
}

impl App {
    /// The "Bibliotecas" windows; called once per frame next to the other windows.
    pub(crate) fn catalog_windows(&mut self, ctx: &egui::Context) {
        let Some(kind) = self.catalog.open else {
            self.catalog.shown = None;
            self.catalog.draft = None;
            return;
        };
        if self.catalog.shown != Some(kind) {
            self.catalog.enter(kind);
        }
        let mut open = true;
        egui::Window::new(crate::i18n::t(kind.title()))
            .id(egui::Id::new(("catalog_window", kind)))
            .open(&mut open)
            .default_size([960.0, 700.0])
            .vscroll(true)
            .show(ctx, |ui| self.catalog.body(ui, kind));
        if !open {
            self.catalog.open = None;
            self.catalog.shown = None;
            self.catalog.draft = None;
        }
    }
}

fn free_name(kind: Kind, names: &[String]) -> String {
    let base = match kind {
        Kind::Materials => crate::i18n::t("Material"),
        Kind::Edges => crate::i18n::t("Edge banding"),
    };
    let mut n = 1;
    loop {
        let name = if n == 1 {
            base.clone()
        } else {
            format!("{base} {n}")
        };
        if !names.contains(&name) {
            return name;
        }
        n += 1;
    }
}

fn blank_material(name: String) -> Material {
    Material {
        name,
        article: String::new(),
        thickness: 18.0,
        sheet: (2800.0, 2070.0),
        coef: 1.2,
        trim: None,
        kerf: None,
        texture: None,
        texture_size: None,
        price: 0.0,
        price_per_sheet: false,
        weight: 0.0,
        description: String::new(),
        grain: false,
        color: None,
        transparency: 0.0,
        gloss: 0.0,
    }
}

fn blank_edge(name: String) -> EdgeMaterial {
    EdgeMaterial {
        name,
        article: String::new(),
        thickness: 2.0,
        width: 19.0,
        price: 0.0,
        description: String::new(),
        texture: None,
        color: None,
        transparency: 0.0,
        gloss: 0.0,
        deduct: Some(true),
    }
}

/// A table cell that selects its row; long texts get "…" and the full text on hover.
fn text_cell(ui: &mut egui::Ui, selected: bool, text: &str) -> bool {
    let shown = shorten(text, 34);
    let resp = ui.selectable_label(selected, shown.clone());
    let resp = if shown == text {
        resp
    } else {
        resp.on_hover_text(text)
    };
    resp.clicked()
}

fn shorten(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_string();
    }
    format!("{}…", text.chars().take(max).collect::<String>())
}

/// "—" for an empty text cell, so it can still be clicked.
fn or_dash(text: &str) -> &str {
    if text.is_empty() { "—" } else { text }
}

fn plain_header(ui: &mut egui::Ui, text: &str) {
    ui.label(egui::RichText::new(crate::i18n::t(text)).strong());
}

/// Sortable table header: a click sorts by the column, again — in the other direction.
fn sort_header(ui: &mut egui::Ui, sort: &mut Option<(SortBy, bool)>, text: &str, key: SortBy) {
    let (active, ascending) = match *sort {
        Some((k, asc)) if k == key => (true, asc),
        _ => (false, true),
    };
    let arrow = if active {
        if ascending { " ▲" } else { " ▼" }
    } else {
        ""
    };
    let label = format!("{}{arrow}", crate::i18n::t(text));
    if ui
        .selectable_label(active, egui::RichText::new(label).strong())
        .on_hover_text(crate::i18n::t("Click to sort"))
        .clicked()
    {
        *sort = Some((key, if active { !ascending } else { true }));
    }
}

/// A colour swatch that selects its row; "auto" when the colour is guessed from the name.
fn colour_cell(ui: &mut egui::Ui, selected: bool, color: Option<[u8; 3]>) -> bool {
    let Some(color) = color else {
        return ui
            .selectable_label(selected, crate::i18n::t("auto"))
            .clicked();
    };
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(46.0, 16.0), egui::Sense::click());
    if selected {
        ui.painter()
            .rect_filled(rect, 2.0, ui.visuals().selection.bg_fill);
    }
    let swatch = egui::Rect::from_center_size(rect.center(), egui::vec2(36.0, 12.0));
    ui.painter().rect_filled(
        swatch,
        2.0,
        egui::Color32::from_rgb(color[0], color[1], color[2]),
    );
    let stroke = if resp.hovered() {
        ui.visuals().widgets.hovered.fg_stroke
    } else {
        ui.visuals().widgets.noninteractive.bg_stroke
    };
    ui.painter()
        .rect_stroke(swatch, 2.0, stroke, egui::StrokeKind::Inside);
    resp.clicked()
}

fn percent(v: f64) -> String {
    format!("{v:.0} %")
}

fn texture_text(texture: &Option<String>) -> String {
    match texture {
        None => "—".to_string(),
        Some(path) => std::path::Path::new(path)
            .file_name()
            .map_or_else(|| path.clone(), |n| n.to_string_lossy().into_owned()),
    }
}

fn texture_cell(ui: &mut egui::Ui, selected: bool, texture: &Option<String>) -> bool {
    let resp = ui.selectable_label(selected, texture_text(texture));
    let resp = match texture {
        Some(path) => resp.on_hover_text(path.as_str()),
        None => resp,
    };
    resp.clicked()
}

fn materials_table(
    ui: &mut egui::Ui,
    list: &[Material],
    selected: Option<usize>,
    sort: &mut Option<(SortBy, bool)>,
) -> Option<usize> {
    let mut order: Vec<usize> = (0..list.len()).collect();
    if let Some((key, ascending)) = *sort {
        match key {
            SortBy::Name => order.sort_by(|&a, &b| {
                list[a]
                    .name
                    .to_lowercase()
                    .cmp(&list[b].name.to_lowercase())
            }),
            SortBy::Thickness => {
                order.sort_by(|&a, &b| list[a].thickness.total_cmp(&list[b].thickness))
            }
            SortBy::Price => order.sort_by(|&a, &b| list[a].price.total_cmp(&list[b].price)),
        }
        if !ascending {
            order.reverse();
        }
    }
    let mut clicked = None;
    egui::ScrollArea::vertical()
        .id_salt("catalog_materials_table")
        .max_height(260.0)
        .auto_shrink([false, false])
        .show(ui, |ui| {
            egui::Grid::new("catalog_materials_grid")
                .num_columns(9)
                .striped(true)
                .spacing([10.0, 3.0])
                .show(ui, |ui| {
                    sort_header(ui, sort, "Material", SortBy::Name);
                    plain_header(ui, "Description");
                    sort_header(ui, sort, "Thickness", SortBy::Thickness);
                    plain_header(ui, "Grain (Fibra)");
                    sort_header(ui, sort, "Price", SortBy::Price);
                    plain_header(ui, "Colour");
                    plain_header(ui, "Transparency");
                    plain_header(ui, "Gloss");
                    plain_header(ui, "Texture");
                    ui.end_row();
                    for &i in &order {
                        let m = &list[i];
                        let is_sel = selected == Some(i);
                        let mut hit = text_cell(ui, is_sel, &m.name);
                        hit |= text_cell(ui, is_sel, or_dash(&m.description));
                        hit |= text_cell(ui, is_sel, &m.thickness.to_string());
                        hit |= ui
                            .selectable_label(is_sel, if m.grain { "✔" } else { "—" })
                            .on_hover_text(crate::i18n::t("The board has a grain direction"))
                            .clicked();
                        hit |=
                            text_cell(ui, is_sel, &cabinetcraft_core::report::money_shown(m.price));
                        hit |= colour_cell(ui, is_sel, m.color);
                        hit |= text_cell(ui, is_sel, &percent(m.transparency));
                        hit |= text_cell(ui, is_sel, &percent(m.gloss));
                        hit |= texture_cell(ui, is_sel, &m.texture);
                        if hit {
                            clicked = Some(i);
                        }
                        ui.end_row();
                    }
                });
        });
    clicked
}

fn edges_table(
    ui: &mut egui::Ui,
    list: &[EdgeMaterial],
    selected: Option<usize>,
    sort: &mut Option<(SortBy, bool)>,
) -> Option<usize> {
    let mut order: Vec<usize> = (0..list.len()).collect();
    if let Some((key, ascending)) = *sort {
        match key {
            SortBy::Name => order.sort_by(|&a, &b| {
                list[a]
                    .name
                    .to_lowercase()
                    .cmp(&list[b].name.to_lowercase())
            }),
            SortBy::Thickness => {
                order.sort_by(|&a, &b| list[a].thickness.total_cmp(&list[b].thickness))
            }
            SortBy::Price => order.sort_by(|&a, &b| list[a].price.total_cmp(&list[b].price)),
        }
        if !ascending {
            order.reverse();
        }
    }
    let mut clicked = None;
    egui::ScrollArea::vertical()
        .id_salt("catalog_edges_table")
        .max_height(260.0)
        .auto_shrink([false, false])
        .show(ui, |ui| {
            egui::Grid::new("catalog_edges_grid")
                .num_columns(8)
                .striped(true)
                .spacing([10.0, 3.0])
                .show(ui, |ui| {
                    sort_header(ui, sort, "Material", SortBy::Name);
                    plain_header(ui, "Description");
                    sort_header(ui, sort, "Thickness", SortBy::Thickness);
                    sort_header(ui, sort, "Price", SortBy::Price);
                    plain_header(ui, "Colour");
                    plain_header(ui, "Transparency");
                    plain_header(ui, "Gloss");
                    plain_header(ui, "Texture");
                    ui.end_row();
                    for &i in &order {
                        let e = &list[i];
                        let is_sel = selected == Some(i);
                        let mut hit = text_cell(ui, is_sel, &e.name);
                        hit |= text_cell(ui, is_sel, or_dash(&e.description));
                        hit |= text_cell(ui, is_sel, &e.thickness.to_string());
                        hit |=
                            text_cell(ui, is_sel, &cabinetcraft_core::report::money_shown(e.price));
                        hit |= colour_cell(ui, is_sel, e.color);
                        hit |= text_cell(ui, is_sel, &percent(e.transparency));
                        hit |= text_cell(ui, is_sel, &percent(e.gloss));
                        hit |= texture_cell(ui, is_sel, &e.texture);
                        if hit {
                            clicked = Some(i);
                        }
                        ui.end_row();
                    }
                });
        });
    clicked
}

fn material_form(ui: &mut egui::Ui, m: &mut Material, advanced: &mut bool) {
    egui::Grid::new("catalog_material_form")
        .num_columns(2)
        .spacing([12.0, 5.0])
        .show(ui, |ui| {
            ui.spacing_mut().interact_size.x = 300.0;
            crate::editors::field_label(ui, "Name");
            let field = ui.add(egui::TextEdit::singleline(&mut m.name).desired_width(300.0));
            crate::editors::labelled(ui, field);
            ui.end_row();

            crate::editors::field_label(ui, "Description");
            let field = ui.add(egui::TextEdit::singleline(&mut m.description).desired_width(300.0));
            crate::editors::labelled(ui, field);
            ui.end_row();

            crate::editors::field_label(ui, "Thickness, mm");
            let field = ui.add(
                egui::DragValue::new(&mut m.thickness)
                    .range(0.1..=100.0)
                    .speed(0.1)
                    .suffix(crate::i18n::t(" mm")),
            );
            crate::editors::labelled(ui, field);
            ui.end_row();

            ui.label(crate::i18n::t("Grain (Fibra)"));
            ui.checkbox(
                &mut m.grain,
                crate::i18n::t("The board has a grain direction"),
            );
            ui.end_row();

            crate::editors::field_label(ui, "Price");
            ui.horizontal(|ui| {
                let area = m.sheet.0 * m.sheet.1 / 1e6;
                let per_sheet = m.price_per_sheet && area > 0.0;
                let factor = if per_sheet { area } else { 1.0 };
                let mut shown = m.price * factor;
                let suffix = format!(
                    " {}",
                    crate::i18n::t(if per_sheet { "per sheet" } else { "per m²" })
                );
                let resp = ui.add(
                    egui::DragValue::new(&mut shown)
                        .range(0.0..=1e7)
                        .speed(0.1)
                        .suffix(suffix),
                );
                let resp = crate::editors::labelled(ui, resp);
                if resp.changed() && factor > 0.0 {
                    m.price = shown / factor;
                }
            });
            ui.end_row();

            crate::editors::field_label(ui, "Colour");
            colour_editor(ui, &mut m.color);
            ui.end_row();

            crate::editors::field_label(ui, "Transparency");
            let field = ui.add(
                egui::DragValue::new(&mut m.transparency)
                    .range(0.0..=100.0)
                    .speed(0.5)
                    .suffix(crate::i18n::t(" %")),
            );
            crate::editors::labelled(ui, field);
            ui.end_row();

            crate::editors::field_label(ui, "Gloss");
            let field = ui.add(
                egui::DragValue::new(&mut m.gloss)
                    .range(0.0..=100.0)
                    .speed(0.5)
                    .suffix(crate::i18n::t(" %")),
            );
            crate::editors::labelled(ui, field);
            ui.end_row();

            crate::editors::field_label(ui, "Texture");
            texture_editor(ui, &mut m.texture);
            ui.end_row();
        });

    ui.add_space(6.0);
    ui.checkbox(advanced, crate::i18n::t("Advanced…"));
    if !*advanced {
        return;
    }
    egui::Grid::new("catalog_material_advanced")
        .num_columns(2)
        .spacing([12.0, 5.0])
        .show(ui, |ui| {
            ui.spacing_mut().interact_size.x = 160.0;
            crate::editors::field_label(ui, "Sheet, mm");
            ui.horizontal(|ui| {
                let field = ui.add(
                    egui::DragValue::new(&mut m.sheet.0)
                        .range(100.0..=6000.0)
                        .speed(1.0)
                        .suffix(crate::i18n::t(" mm")),
                );
                crate::editors::labelled(ui, field);
                ui.label("×");
                ui.add(
                    egui::DragValue::new(&mut m.sheet.1)
                        .range(100.0..=6000.0)
                        .speed(1.0)
                        .suffix(crate::i18n::t(" mm")),
                );
            });
            ui.end_row();

            crate::editors::field_label(ui, "Coefficient");
            let field = ui.add(
                egui::DragValue::new(&mut m.coef)
                    .range(0.1..=5.0)
                    .speed(0.05),
            );
            crate::editors::labelled(ui, field);
            ui.end_row();

            crate::editors::field_label(ui, "Article");
            let field = ui.add(egui::TextEdit::singleline(&mut m.article).desired_width(200.0));
            crate::editors::labelled(ui, field);
            ui.end_row();

            crate::editors::field_label(ui, "Tile along, mm");
            tile_editor(ui, &mut m.texture_size, 0);
            ui.end_row();

            crate::editors::field_label(ui, "Tile across, mm");
            tile_editor(ui, &mut m.texture_size, 1);
            ui.end_row();

            crate::editors::field_label(ui, "Weight of 1 m², kg");
            let field = ui.add(
                egui::DragValue::new(&mut m.weight)
                    .range(0.0..=1e6)
                    .speed(0.1)
                    .suffix(crate::i18n::t(" kg/m²")),
            );
            crate::editors::labelled(ui, field);
            ui.end_row();

            crate::editors::field_label(ui, "Trim, mm");
            optional_mm(
                ui,
                &mut m.trim,
                crate::i18n::t(
                    "Set it for this material; otherwise the general sheet setting is used",
                ),
            );
            ui.end_row();

            crate::editors::field_label(ui, "Kerf, mm");
            optional_mm(
                ui,
                &mut m.kerf,
                crate::i18n::t(
                    "Set it for this material; otherwise the general sheet setting is used",
                ),
            );
            ui.end_row();

            ui.label(crate::i18n::t("Price"));
            ui.checkbox(
                &mut m.price_per_sheet,
                crate::i18n::t("The price is per sheet"),
            )
            .on_hover_text(crate::i18n::t(
                "It is still kept per m², the sheet area does the conversion",
            ));
            ui.end_row();
        });
}

fn edge_form(ui: &mut egui::Ui, e: &mut EdgeMaterial) {
    egui::Grid::new("catalog_edge_form")
        .num_columns(2)
        .spacing([12.0, 5.0])
        .show(ui, |ui| {
            ui.spacing_mut().interact_size.x = 300.0;
            crate::editors::field_label(ui, "Name");
            let field = ui.add(egui::TextEdit::singleline(&mut e.name).desired_width(300.0));
            crate::editors::labelled(ui, field);
            ui.end_row();

            crate::editors::field_label(ui, "Description");
            let field = ui.add(egui::TextEdit::singleline(&mut e.description).desired_width(300.0));
            crate::editors::labelled(ui, field);
            ui.end_row();

            crate::editors::field_label(ui, "Article");
            let field = ui.add(egui::TextEdit::singleline(&mut e.article).desired_width(200.0));
            crate::editors::labelled(ui, field);
            ui.end_row();

            crate::editors::field_label(ui, "Thickness, mm");
            let field = ui.add(
                egui::DragValue::new(&mut e.thickness)
                    .range(0.1..=100.0)
                    .speed(0.1)
                    .suffix(crate::i18n::t(" mm")),
            );
            crate::editors::labelled(ui, field);
            ui.end_row();

            crate::editors::field_label(ui, "Width, mm");
            let field = ui.add(
                egui::DragValue::new(&mut e.width)
                    .range(1.0..=200.0)
                    .speed(0.5)
                    .suffix(crate::i18n::t(" mm")),
            );
            crate::editors::labelled(ui, field);
            ui.end_row();

            crate::editors::field_label(ui, "Price");
            let field = ui.add(
                egui::DragValue::new(&mut e.price)
                    .range(0.0..=1e7)
                    .speed(0.1)
                    .suffix(format!(" {}", crate::i18n::t("per metre"))),
            );
            crate::editors::labelled(ui, field);
            ui.end_row();

            crate::editors::field_label(ui, "Deduct from part");
            let mut deduct = e.deducts();
            let field = ui
                .checkbox(&mut deduct, "")
                .on_hover_text(crate::i18n::t(
                    "Deduct the banding thickness from the blank cut size; otherwise the banding is applied over the cut size",
                ));
            if crate::editors::labelled(ui, field).changed() {
                e.deduct = Some(deduct);
            }
            ui.end_row();

            crate::editors::field_label(ui, "Colour");
            colour_editor(ui, &mut e.color);
            ui.end_row();

            crate::editors::field_label(ui, "Transparency");
            let field = ui.add(
                egui::DragValue::new(&mut e.transparency)
                    .range(0.0..=100.0)
                    .speed(0.5)
                    .suffix(crate::i18n::t(" %")),
            );
            crate::editors::labelled(ui, field);
            ui.end_row();

            crate::editors::field_label(ui, "Gloss");
            let field = ui.add(
                egui::DragValue::new(&mut e.gloss)
                    .range(0.0..=100.0)
                    .speed(0.5)
                    .suffix(crate::i18n::t(" %")),
            );
            crate::editors::labelled(ui, field);
            ui.end_row();

            crate::editors::field_label(ui, "Texture");
            texture_editor(ui, &mut e.texture);
            ui.end_row();
        });
}

fn colour_editor(ui: &mut egui::Ui, color: &mut Option<[u8; 3]>) {
    ui.horizontal(|ui| {
        let mut on = color.is_some();
        let toggle = ui.checkbox(&mut on, "").on_hover_text(crate::i18n::t(
            "Use a colour; otherwise it is guessed from the name",
        ));
        if crate::editors::labelled(ui, toggle).changed() {
            *color = on.then_some([200, 200, 200]);
        }
        match color {
            Some(c) => {
                let field = ui.color_edit_button_srgb(c);
                crate::editors::labelled(ui, field);
            }
            None => {
                ui.weak(crate::i18n::t("auto"));
            }
        }
    });
}

fn texture_editor(ui: &mut egui::Ui, texture: &mut Option<String>) {
    ui.horizontal(|ui| {
        let mut path = texture.clone().unwrap_or_default();
        let resp = ui.add(
            egui::TextEdit::singleline(&mut path)
                .desired_width(320.0)
                .hint_text(crate::i18n::t("none")),
        );
        let resp = crate::editors::labelled(ui, resp);
        if resp.changed() {
            *texture = (!path.trim().is_empty()).then(|| path.trim().to_string());
        }
        if ui.button(crate::i18n::t("Browse…")).clicked()
            && let Some(p) = rfd::FileDialog::new()
                .add_filter(crate::i18n::t("Images"), &["png", "jpg", "jpeg"])
                .pick_file()
        {
            *texture = Some(p.display().to_string());
        }
    });
}

/// Texture tile size on a part, mm (along the grain × across); the default 1000 × 1000 is kept as `None`,
/// so the library file stays clean.
fn tile_editor(ui: &mut egui::Ui, size: &mut Option<[f64; 2]>, axis: usize) {
    let mut tile = size.unwrap_or([1000.0, 1000.0]);
    let resp = ui.add(
        egui::DragValue::new(&mut tile[axis])
            .range(10.0..=5000.0)
            .speed(1.0)
            .suffix(crate::i18n::t(" mm")),
    );
    let resp = crate::editors::labelled(ui, resp);
    if resp.changed() {
        *size = if tile == [1000.0, 1000.0] {
            None
        } else {
            Some(tile)
        };
    }
}

/// Optional millimetre value: a checkbox plus the number, or the general setting.
fn optional_mm(ui: &mut egui::Ui, value: &mut Option<f64>, hint: String) {
    ui.horizontal(|ui| {
        ui.spacing_mut().interact_size.x = 80.0;
        let mut on = value.is_some();
        let toggle = ui.checkbox(&mut on, "").on_hover_text(hint);
        if crate::editors::labelled(ui, toggle).changed() {
            *value = on.then_some(0.0);
        }
        match value {
            Some(v) => {
                let field = ui.add(
                    egui::DragValue::new(v)
                        .range(0.0..=50.0)
                        .speed(0.1)
                        .suffix(crate::i18n::t(" mm")),
                );
                crate::editors::labelled(ui, field);
            }
            None => {
                ui.weak(crate::i18n::t("the general setting"));
            }
        }
    });
}
