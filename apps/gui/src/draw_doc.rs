//! Drawing workspace window (`.cabdraw`): sheets with orthographic and isometric views of a part
//! or a project, dimensions, notes, layers and an editable title block.
//!
//! The preview repeats the layout of `drawing_doc::Drawing::svg` — the sheet frame, the title-block
//! template, the view projection, the dimension offsets and the layer visibility — so what is on
//! screen matches the print. It stays schematic: the exported SVG is authoritative.

use std::path::{Path, PathBuf};

use cabinetcraft_core::design::Part;
use cabinetcraft_core::drawing_doc::{
    self, AngleArc, BomRow, CabinetInfo, Dimension, DimensionKind, Drawing, MountSchematic, Sheet,
    TitleBlock, View, ViewKind, angle_arc, angle_degrees, cabinet_dimensions, cabinet_for,
    layer_visible, mount_schematic, view_projection,
};
use cabinetcraft_core::panel::material_name;
use eframe::egui::{self, Align2, Color32, FontId, Pos2, Rect, Sense, Stroke, Vec2};

/// Validation and file errors.
const ERROR: Color32 = Color32::from_rgb(230, 100, 100);
/// Unsaved-changes marker.
const DIRTY: Color32 = Color32::from_rgb(220, 160, 60);
/// Ink of the sheet frame and the title block.
const INK: Color32 = Color32::from_rgb(40, 44, 50);
/// Line of a view area.
const VIEW_LINE: Color32 = Color32::from_rgb(130, 140, 155);
/// Outline of a projected part.
const PART_LINE: Color32 = Color32::from_rgb(60, 95, 145);
/// Dimension lines and text.
const DIM: Color32 = Color32::from_rgb(200, 120, 40);
/// Zoom limits relative to the fit-to-window scale; 1.0 shows the whole sheet.
const MIN_ZOOM: f32 = 0.2;
const MAX_ZOOM: f32 = 12.0;
/// Pointer distance, in screen points, within which a key point snaps.
const SNAP_PX: f32 = 8.0;
/// Pointer distance, in screen points, within which an edge highlights.
const EDGE_HOVER_PX: f32 = 6.0;

/// Interface name of a title-block template.
fn title_block_name(block: TitleBlock) -> &'static str {
    match block {
        TitleBlock::Standard => "Standard",
        TitleBlock::Compact => "Compact",
        TitleBlock::Off => "None",
    }
}

/// The `title_block` value of `sheet.set`.
fn title_block_arg(block: TitleBlock) -> &'static str {
    match block {
        TitleBlock::Standard => "standard",
        TitleBlock::Compact => "compact",
        TitleBlock::Off => "none",
    }
}

/// Interface name of a dimension kind.
fn dim_kind_name(kind: DimensionKind) -> &'static str {
    match kind {
        DimensionKind::Aligned => "Aligned",
        DimensionKind::Horizontal => "Horizontal",
        DimensionKind::Vertical => "Vertical",
        DimensionKind::Radial => "Radial",
        DimensionKind::Diametral => "Diametral",
        DimensionKind::Angular => "Angular",
        DimensionKind::Chain => "Chain",
        DimensionKind::Baseline => "Baseline",
    }
}

/// The `kind` value of `dimension.add`.
fn dim_kind_arg(kind: DimensionKind) -> &'static str {
    match kind {
        DimensionKind::Aligned => "aligned",
        DimensionKind::Horizontal => "horizontal",
        DimensionKind::Vertical => "vertical",
        DimensionKind::Radial => "radial",
        DimensionKind::Diametral => "diametral",
        DimensionKind::Angular => "angular",
        DimensionKind::Chain => "chain",
        DimensionKind::Baseline => "baseline",
    }
}

/// Radial and diametral dimensions pick the centre first, then a point on the circle.
fn circle_dimension(kind: DimensionKind) -> bool {
    matches!(kind, DimensionKind::Radial | DimensionKind::Diametral)
}

/// Chain and baseline dimensions collect any number of points and finish on double-click or Enter.
fn polyline_dimension(kind: DimensionKind) -> bool {
    matches!(kind, DimensionKind::Chain | DimensionKind::Baseline)
}

/// One projected edge of a part box on the sheet, in sheet millimetres.
#[derive(Clone, Copy)]
struct Edge {
    a: [f64; 2],
    b: [f64; 2],
}

/// A key point under the pointer and the edge that gets highlighted for it.
#[derive(Clone, Copy)]
struct Snap {
    point: [f64; 2],
    edge: Edge,
}

/// An offset dimension line: the measured points, the offset line and its feet.
struct DimLine {
    from: [f64; 2],
    to: [f64; 2],
    a: [f64; 2],
    b: [f64; 2],
    measured: f64,
}

pub struct State {
    pub doc: Drawing,
    pub path: PathBuf,
    pub dirty: bool,
    sheet: Option<u32>,
    error: Option<String>,
    parts: Vec<Part>,
    cabinets: Vec<CabinetInfo>,
    /// Source bill of materials, grouped as the sheet prints it.
    bom: Vec<BomRow>,
    parts_error: Option<String>,
    view_pos: [f64; 2],
    view_width: f64,
    /// Zoom relative to the fit-to-window scale, and pan in screen points from the centred sheet.
    /// Window state only: never part of the `.cabdraw`.
    zoom: f32,
    pan: Vec2,
    dimension_mode: bool,
    dimension_kind: DimensionKind,
    /// Points picked for the dimension being placed: two for most kinds, three for an angle, and
    /// as many as the user wants for a chain or a baseline.
    pending: Vec<[f64; 2]>,
    dimension_offset: f64,
    dimension_text: String,
    note: String,
    /// Layer of new views, dimensions and notes; empty — the default layer.
    layer: String,
    new_layer: String,
}

impl State {
    pub fn open(path: &Path) -> Result<Self, String> {
        let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let doc = Drawing::load(&text)?;
        let mut state = State {
            doc,
            path: path.to_path_buf(),
            dirty: false,
            sheet: None,
            error: None,
            parts: Vec::new(),
            cabinets: Vec::new(),
            bom: Vec::new(),
            parts_error: None,
            view_pos: [26.0, 24.0],
            view_width: 100.0,
            zoom: 1.0,
            pan: Vec2::ZERO,
            dimension_mode: false,
            dimension_kind: DimensionKind::Aligned,
            pending: Vec::new(),
            dimension_offset: 6.0,
            dimension_text: String::new(),
            note: String::new(),
            layer: String::new(),
            new_layer: String::new(),
        };
        state.sheet = state.doc.sheets.first().map(|s| s.id);
        state.reload_parts();
        Ok(state)
    }

    pub fn save(&mut self) {
        match cabinetcraft_core::write(&self.path, self.doc.save()) {
            Ok(()) => {
                self.dirty = false;
                self.error = None;
            }
            Err(e) => self.error = Some(format!("{}: {e}", self.path.display())),
        }
    }

    fn export_svg(&mut self) {
        let Some(id) = self.selected() else {
            self.error = Some(crate::i18n::t("The drawing has no sheets"));
            return;
        };
        let Some(path) = rfd::FileDialog::new()
            .add_filter("SVG", &["svg"])
            .set_file_name(self.export_name(id, "svg"))
            .save_file()
        else {
            return;
        };
        let result = self.doc.svg(id).and_then(|svg| {
            cabinetcraft_core::write(&path, svg).map_err(|e| format!("{}: {e}", path.display()))
        });
        match result {
            Ok(()) => self.error = None,
            Err(e) => self.error = Some(e),
        }
    }

    fn export_html(&mut self) {
        let id = self.selected().unwrap_or(0);
        let Some(path) = rfd::FileDialog::new()
            .add_filter("HTML", &["html"])
            .set_file_name(self.export_name(id, "html"))
            .save_file()
        else {
            return;
        };
        let result = self.doc.html().and_then(|html| {
            cabinetcraft_core::write(&path, html).map_err(|e| format!("{}: {e}", path.display()))
        });
        match result {
            Ok(()) => self.error = None,
            Err(e) => self.error = Some(e),
        }
    }

    fn export_name(&self, id: u32, ext: &str) -> String {
        let mut base = self
            .doc
            .sheet(id)
            .map(|s| {
                if s.name.is_empty() {
                    s.title.clone()
                } else {
                    s.name.clone()
                }
            })
            .unwrap_or_default();
        if base.trim().is_empty() {
            base = self.doc.name.clone();
        }
        let base: String = base
            .chars()
            .map(|c| {
                if c.is_alphanumeric() || matches!(c, '-' | '_') {
                    c
                } else {
                    '_'
                }
            })
            .collect();
        let base = base.trim_matches('_');
        let base = if base.is_empty() { "drawing" } else { base };
        format!("{base}.{ext}")
    }

    fn reload_parts(&mut self) {
        match self.doc.source_parts() {
            Ok(parts) => {
                self.parts = parts;
                self.parts_error = None;
            }
            Err(e) => {
                self.parts.clear();
                self.parts_error = Some(e);
            }
        }
        self.cabinets = self.doc.cabinets().unwrap_or_default();
        self.bom = self.doc.bom().unwrap_or_default();
    }

    fn exec(&mut self, command: &str, args: serde_json::Value) -> Option<serde_json::Value> {
        match drawing_doc::execute(&mut self.doc, command, &args) {
            Ok(value) => {
                self.dirty = true;
                self.error = None;
                Some(value)
            }
            Err(e) => {
                self.error = Some(e);
                None
            }
        }
    }

    fn selected(&self) -> Option<u32> {
        self.sheet
            .filter(|id| self.doc.sheets.iter().any(|s| s.id == *id))
            .or_else(|| self.doc.sheets.first().map(|s| s.id))
    }

    fn add_sheet(&mut self) {
        let name = format!("Sheet {}", self.doc.sheets.len() + 1);
        if let Some(value) = self.exec("sheet.add", serde_json::json!({"name": name}))
            && let Some(id) = value.get("id").and_then(serde_json::Value::as_u64)
        {
            self.sheet = Some(id as u32);
            self.pending.clear();
        }
    }

    fn remove_sheet(&mut self) {
        let Some(id) = self.selected() else { return };
        if self
            .exec("sheet.remove", serde_json::json!({"id": id}))
            .is_some()
        {
            self.sheet = self.doc.sheets.first().map(|s| s.id);
            self.pending.clear();
        }
    }

    fn advance_view(&mut self, sheet: &Sheet) {
        self.view_pos[0] += self.view_width + 8.0;
        if self.view_pos[0] + self.view_width > sheet.size.0 - 15.0 {
            self.view_pos = [26.0, self.view_pos[1] + 74.0];
            if self.view_pos[1] + 60.0 > sheet.size.1 - 20.0 {
                self.view_pos[1] = 24.0;
            }
        }
    }

    /// Back to the whole sheet: zoom 1.0 is the fit-to-window scale, pan 0 centres it.
    fn fit_view(&mut self) {
        self.zoom = 1.0;
        self.pan = Vec2::ZERO;
    }

    fn toolbar(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            if ui.button(crate::i18n::t("Save")).clicked() {
                self.save();
            }
            if ui.button(crate::i18n::t("Export SVG…")).clicked() {
                self.export_svg();
            }
            if ui.button(crate::i18n::t("Export HTML…")).clicked() {
                self.export_html();
            }
            ui.separator();
            if ui.button(crate::i18n::t("Reload source")).clicked() {
                self.reload_parts();
            }
            ui.weak(crate::i18n::t(format!("{0} parts", self.parts.len())));
            if self.dirty {
                ui.colored_label(DIRTY, "*");
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(self.path.display().to_string());
            });
        });
    }

    fn sheet_bar(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            let sheets: Vec<(u32, String)> = self
                .doc
                .sheets
                .iter()
                .enumerate()
                .map(|(i, s)| {
                    (
                        s.id,
                        if s.name.is_empty() {
                            format!("Sheet {}", i + 1)
                        } else {
                            s.name.clone()
                        },
                    )
                })
                .collect();
            let width = (ui.available_width() - 220.0).max(140.0);
            egui::ScrollArea::horizontal()
                .id_salt("drawing_sheets")
                .max_width(width)
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        for (id, name) in sheets {
                            if ui.selectable_label(self.sheet == Some(id), name).clicked() {
                                self.sheet = Some(id);
                                self.pending.clear();
                            }
                        }
                    });
                });
            if ui.button(crate::i18n::t("Add sheet")).clicked() {
                self.add_sheet();
            }
            if ui.button(crate::i18n::t("Remove sheet")).clicked() {
                self.remove_sheet();
            }
        });
    }

    fn properties(&mut self, ui: &mut egui::Ui, sheet: &Sheet) {
        ui.heading(crate::i18n::t("Drawing"));
        egui::Grid::new("drawing_fields")
            .num_columns(2)
            .spacing([8.0, 4.0])
            .show(ui, |ui| {
                ui.label(crate::i18n::t("Name"));
                if let Some(v) = crate::editors::text_field(ui, "drawing_name", &self.doc.name) {
                    self.exec("drawing.set", serde_json::json!({"name": v}));
                }
                ui.end_row();
                ui.label(crate::i18n::t("Client"));
                if let Some(v) = crate::editors::text_field(ui, "drawing_client", &self.doc.client)
                {
                    self.exec("drawing.set", serde_json::json!({"client": v}));
                }
                ui.end_row();
            });
        ui.label(crate::i18n::t("Source (.cabprt or .cabprj)"));
        ui.horizontal(|ui| {
            if ui
                .small_button("…")
                .on_hover_text(crate::i18n::t("Choose the source file"))
                .clicked()
                && let Some(path) = rfd::FileDialog::new()
                    .add_filter(
                        crate::i18n::t("CabinetCraft part or project"),
                        &["cabprt", "cabprj"],
                    )
                    .pick_file()
                && self
                    .exec(
                        "drawing.set",
                        serde_json::json!({"source": path.display().to_string()}),
                    )
                    .is_some()
            {
                self.reload_parts();
            }
            if let Some(v) = crate::editors::text_field(ui, "drawing_source", &self.doc.source)
                && self
                    .exec("drawing.set", serde_json::json!({"source": v}))
                    .is_some()
            {
                self.reload_parts();
            }
        });
        if let Some(e) = &self.parts_error {
            ui.colored_label(DIRTY, crate::i18n::t(format!("Source parts: {e}")));
        }

        ui.separator();
        ui.heading(crate::i18n::t("Sheet"));
        egui::Grid::new(("sheet_fields", sheet.id))
            .num_columns(2)
            .spacing([8.0, 4.0])
            .show(ui, |ui| {
                ui.label(crate::i18n::t("Name"));
                if let Some(v) =
                    crate::editors::text_field(ui, ("sheet_name", sheet.id), &sheet.name)
                {
                    self.exec("sheet.set", serde_json::json!({"id": sheet.id, "name": v}));
                }
                ui.end_row();
                ui.label(crate::i18n::t("Title"));
                if let Some(v) =
                    crate::editors::text_field(ui, ("sheet_title", sheet.id), &sheet.title)
                {
                    self.exec("sheet.set", serde_json::json!({"id": sheet.id, "title": v}));
                }
                ui.end_row();
                ui.label(crate::i18n::t("Designation"));
                if let Some(v) = crate::editors::text_field(
                    ui,
                    ("sheet_designation", sheet.id),
                    &sheet.designation,
                ) {
                    self.exec(
                        "sheet.set",
                        serde_json::json!({"id": sheet.id, "designation": v}),
                    );
                }
                ui.end_row();
                ui.label(crate::i18n::t("Material"));
                if let Some(v) =
                    crate::editors::text_field(ui, ("sheet_material", sheet.id), &sheet.material)
                {
                    self.exec(
                        "sheet.set",
                        serde_json::json!({"id": sheet.id, "material": v}),
                    );
                }
                ui.end_row();
                ui.label(crate::i18n::t("Order"));
                if let Some(v) =
                    crate::editors::text_field(ui, ("sheet_order", sheet.id), &sheet.order)
                {
                    self.exec("sheet.set", serde_json::json!({"id": sheet.id, "order": v}));
                }
                ui.end_row();
                ui.label(crate::i18n::t("Scale"));
                if let Some(v) =
                    crate::editors::text_field(ui, ("sheet_scale", sheet.id), &sheet.scale)
                {
                    self.exec("sheet.set", serde_json::json!({"id": sheet.id, "scale": v}));
                }
                ui.end_row();
                ui.label(crate::i18n::t("Title block"));
                let mut block = sheet.title_block;
                egui::ComboBox::from_id_salt(("sheet_title_block", sheet.id))
                    .selected_text(crate::i18n::t(title_block_name(block)))
                    .show_ui(ui, |ui| {
                        for option in [TitleBlock::Standard, TitleBlock::Compact, TitleBlock::Off] {
                            ui.selectable_value(
                                &mut block,
                                option,
                                crate::i18n::t(title_block_name(option)),
                            );
                        }
                    });
                if block != sheet.title_block {
                    self.exec(
                        "sheet.set",
                        serde_json::json!({"id": sheet.id, "title_block": title_block_arg(block)}),
                    );
                }
                ui.end_row();
                ui.label(crate::i18n::t("Print scale"));
                let mut print_scale = sheet.print_scale;
                if ui
                    .add(
                        egui::DragValue::new(&mut print_scale)
                            .speed(0.05)
                            .range(0.1..=10.0)
                            .max_decimals(2)
                            .suffix("×"),
                    )
                    .on_hover_text(crate::i18n::t(
                        "Size of the printed sheet, 0.1 to 10 times its paper size",
                    ))
                    .changed()
                {
                    self.exec(
                        "sheet.set",
                        serde_json::json!({"id": sheet.id, "print_scale": print_scale}),
                    );
                }
                ui.end_row();
                ui.label(crate::i18n::t("Bill of materials"));
                let mut bom = sheet.bom;
                if ui.checkbox(&mut bom, "").changed() {
                    self.exec(
                        "drawing.set",
                        serde_json::json!({"sheet": sheet.id, "bom": bom}),
                    );
                }
                ui.end_row();
            });
        ui.weak(crate::i18n::t(format!(
            "{:.0} × {:.0} mm · {} views · {} dimensions",
            sheet.size.0,
            sheet.size.1,
            sheet.views.len(),
            sheet.dimensions.len()
        )));
    }

    /// Layer list with visibility toggles and the layer new elements go to.
    fn layers_ui(&mut self, ui: &mut egui::Ui, sheet: &Sheet) {
        ui.heading(crate::i18n::t("Layers"));
        ui.horizontal(|ui| {
            ui.label(crate::i18n::t("New elements"));
            let current = if self.layer.is_empty() {
                crate::i18n::t("Default layer")
            } else {
                self.layer.clone()
            };
            egui::ComboBox::from_id_salt(("drawing_layer", sheet.id))
                .selected_text(current)
                .show_ui(ui, |ui| {
                    ui.selectable_value(
                        &mut self.layer,
                        String::new(),
                        crate::i18n::t("Default layer"),
                    );
                    for layer in &sheet.layers {
                        ui.selectable_value(&mut self.layer, layer.name.clone(), &layer.name);
                    }
                })
                .response
                .on_hover_text(crate::i18n::t("Layer of new views, dimensions and notes"));
        });
        for layer in &sheet.layers {
            ui.horizontal(|ui| {
                let mut visible = layer.visible;
                if ui.checkbox(&mut visible, "").on_hover_text(crate::i18n::t("Visible")).changed() {
                    self.exec("layer.set", serde_json::json!({"sheet": sheet.id, "name": layer.name.clone(), "visible": visible}));
                }
                if ui.selectable_label(self.layer == layer.name, &layer.name).clicked() {
                    self.layer = layer.name.clone();
                }
                if ui.small_button(crate::i18n::t("Remove")).clicked()
                    && self.exec("layer.remove", serde_json::json!({"sheet": sheet.id, "name": layer.name.clone()})).is_some()
                    && self.layer == layer.name
                {
                    self.layer.clear();
                }
            });
        }
        ui.horizontal(|ui| {
            ui.add(
                egui::TextEdit::singleline(&mut self.new_layer)
                    .desired_width(120.0)
                    .hint_text(crate::i18n::t("Layer name")),
            );
            if ui.button(crate::i18n::t("Add layer")).clicked() && !self.new_layer.trim().is_empty()
            {
                let name = self.new_layer.trim().to_string();
                if self
                    .exec(
                        "layer.add",
                        serde_json::json!({"sheet": sheet.id, "name": name.clone()}),
                    )
                    .is_some()
                {
                    self.layer = name;
                    self.new_layer.clear();
                }
            }
        });
    }
    fn views_ui(&mut self, ui: &mut egui::Ui, sheet: &Sheet) {
        ui.heading(crate::i18n::t("Views"));
        ui.horizontal(|ui| {
            ui.label(crate::i18n::t("Position"));
            ui.add(
                egui::DragValue::new(&mut self.view_pos[0])
                    .speed(1.0)
                    .prefix("x "),
            );
            ui.add(
                egui::DragValue::new(&mut self.view_pos[1])
                    .speed(1.0)
                    .prefix("y "),
            );
            ui.label(crate::i18n::t("Width"));
            ui.add(
                egui::DragValue::new(&mut self.view_width)
                    .speed(1.0)
                    .range(20.0..=260.0),
            );
        });
        ui.horizontal_wrapped(|ui| {
            for kind in [
                ViewKind::Front,
                ViewKind::Top,
                ViewKind::Side,
                ViewKind::Isometric,
                ViewKind::Mount,
            ] {
                if ui.button(crate::i18n::t(kind_name(kind))).clicked() {
                    let args = serde_json::json!({
                        "sheet": sheet.id,
                        "kind": kind_arg(kind),
                        "position": self.view_pos,
                        "width": self.view_width,
                        "layer": self.layer,
                    });
                    if self.exec("view.add", args).is_some() {
                        self.advance_view(sheet);
                    }
                }
            }
        });
        egui::ScrollArea::vertical().id_salt("drawing_views").max_height(268.0).show(ui, |ui| {
            for view in &sheet.views {
                let id = view.id;
                ui.separator();
                ui.horizontal(|ui| {
                    ui.add(egui::Label::new(view_title(view)).truncate());
                    if ui.small_button(crate::i18n::t("Remove")).clicked() {
                        self.exec("view.remove", serde_json::json!({"sheet": sheet.id, "id": id}));
                    }
                });
                ui.horizontal(|ui| {
                    ui.label(crate::i18n::t("Kind"));
                    let mut kind = view.kind;
                    egui::ComboBox::from_id_salt(("view_kind", id))
                        .selected_text(crate::i18n::t(kind_name(kind)))
                        .show_ui(ui, |ui| {
                            for option in [ViewKind::Front, ViewKind::Top, ViewKind::Side, ViewKind::Isometric, ViewKind::Mount] {
                                ui.selectable_value(&mut kind, option, crate::i18n::t(kind_name(option)));
                            }
                        });
                    if kind != view.kind {
                        self.exec("view.set", serde_json::json!({"sheet": sheet.id, "id": id, "kind": kind_arg(kind)}));
                    }
                    ui.label(crate::i18n::t("Width"));
                    let mut width = view.width;
                    if ui.add(egui::DragValue::new(&mut width).speed(1.0).range(20.0..=260.0)).changed() {
                        self.exec("view.set", serde_json::json!({"sheet": sheet.id, "id": id, "width": width}));
                    }
                });
                ui.horizontal(|ui| {
                    ui.label(crate::i18n::t("Label"));
                    if let Some(v) = crate::editors::text_field(ui, ("view_label", id), &view.label) {
                        self.exec("view.set", serde_json::json!({"sheet": sheet.id, "id": id, "label": v}));
                    }
                });
                let mut cabinet_dimensions = view.cabinet_dimensions;
                if ui
                    .checkbox(&mut cabinet_dimensions, crate::i18n::t("Cabinet dimensions"))
                    .on_hover_text(crate::i18n::t("Dimension the shelf heights and partition positions of a front view"))
                    .changed()
                {
                    self.exec("view.set", serde_json::json!({"sheet": sheet.id, "id": id, "cabinet_dimensions": cabinet_dimensions}));
                }
                if view.kind == ViewKind::Mount {
                    let mut options: Vec<(u32, u32, String)> = self
                        .cabinets
                        .iter()
                        .filter(|c| view.instance.is_none_or(|owner| c.owner == owner))
                        .map(|c| (c.owner, c.id, cabinet_label(c)))
                        .collect();
                    // A view that used to show another owner still offers every cabinet.
                    if options.is_empty() {
                        options = self.cabinets.iter().map(|c| (c.owner, c.id, cabinet_label(c))).collect();
                    }
                    let selected = cabinet_for(&self.cabinets, view).map(cabinet_label).unwrap_or_else(|| crate::i18n::t("First cabinet"));
                    let current = cabinet_for(&self.cabinets, view).map(|c| (c.owner, c.id));
                    let mut chosen = None;
                    ui.horizontal(|ui| {
                        ui.label(crate::i18n::t("Cabinet"));
                        egui::ComboBox::from_id_salt(("view_cabinet", id)).selected_text(selected).show_ui(ui, |ui| {
                            for (owner, cabinet, label) in &options {
                                if ui.selectable_label(current == Some((*owner, *cabinet)), label).clicked() {
                                    chosen = Some((*owner, *cabinet));
                                }
                            }
                        });
                    });
                    if let Some((owner, cabinet)) = chosen {
                        self.exec("view.set", serde_json::json!({"sheet": sheet.id, "id": id, "instance": owner, "cabinet": cabinet}));
                    }
                }
            }
        });
    }

    /// What the next click picks, in the source language of the translation table.
    fn pending_hint(&self) -> &'static str {
        match self.dimension_kind {
            DimensionKind::Angular => match self.pending.len() {
                0 => "Click a point on the first side",
                1 => "Click the vertex of the angle; Esc cancels",
                _ => "Click a point on the second side; Esc cancels",
            },
            DimensionKind::Chain | DimensionKind::Baseline => {
                if self.pending.is_empty() {
                    "Click the first point, then the next ones"
                } else {
                    "Click the next point; double-click or Enter finishes"
                }
            }
            DimensionKind::Radial | DimensionKind::Diametral => {
                if self.pending.is_empty() {
                    "Click the centre of the circle"
                } else {
                    "Click a point on the circle; Esc cancels"
                }
            }
            DimensionKind::Aligned | DimensionKind::Horizontal | DimensionKind::Vertical => {
                if self.pending.is_empty() {
                    "Click the first point"
                } else {
                    "Click the second point; Esc cancels"
                }
            }
        }
    }

    fn dimensions_ui(&mut self, ui: &mut egui::Ui, sheet: &Sheet) {
        ui.heading(crate::i18n::t("Dimensions"));
        if ui
            .checkbox(
                &mut self.dimension_mode,
                crate::i18n::t("Dimension mode: click points in the preview"),
            )
            .changed()
            && !self.dimension_mode
        {
            self.pending.clear();
        }
        ui.horizontal_wrapped(|ui| {
            ui.label(crate::i18n::t("Kind"));
            let before = self.dimension_kind;
            for kind in [
                DimensionKind::Aligned,
                DimensionKind::Horizontal,
                DimensionKind::Vertical,
                DimensionKind::Radial,
                DimensionKind::Diametral,
                DimensionKind::Angular,
                DimensionKind::Chain,
                DimensionKind::Baseline,
            ] {
                ui.selectable_value(
                    &mut self.dimension_kind,
                    kind,
                    crate::i18n::t(dim_kind_name(kind)),
                );
            }
            // Points of another kind are not a valid start for this one.
            if before != self.dimension_kind {
                self.pending.clear();
            }
        });
        ui.horizontal(|ui| {
            ui.label(crate::i18n::t("Offset"));
            ui.add(
                egui::DragValue::new(&mut self.dimension_offset)
                    .speed(0.5)
                    .range(-80.0..=80.0),
            );
            ui.label(crate::i18n::t("Text"));
            ui.add(
                egui::TextEdit::singleline(&mut self.dimension_text)
                    .desired_width(76.0)
                    .hint_text(crate::i18n::t("measured")),
            );
        });
        if let Some(p) = self.pending.first().copied() {
            ui.horizontal(|ui| {
                let label = if self.pending.len() > 1 {
                    crate::i18n::t(format!("{} points picked", self.pending.len()))
                } else if circle_dimension(self.dimension_kind) {
                    crate::i18n::t(format!("Centre: {:.0}, {:.0} mm", p[0], p[1]))
                } else {
                    crate::i18n::t(format!("First point: {:.0}, {:.0} mm", p[0], p[1]))
                };
                ui.weak(label);
                if ui.small_button(crate::i18n::t("Cancel point")).clicked() {
                    self.pending.clear();
                }
            });
            ui.weak(crate::i18n::t(self.pending_hint()));
        }
        let rows: Vec<(u32, String)> = sheet
            .dimensions
            .iter()
            .map(|d| {
                (
                    d.id,
                    format!(
                        "{} · {:.0},{:.0} → {:.0},{:.0}",
                        dimension_label(d),
                        d.from[0],
                        d.from[1],
                        d.to[0],
                        d.to[1]
                    ),
                )
            })
            .collect();
        egui::ScrollArea::vertical()
            .id_salt("drawing_dimensions")
            .max_height(132.0)
            .show(ui, |ui| {
                for (id, label) in rows {
                    ui.horizontal(|ui| {
                        ui.add(egui::Label::new(label).truncate());
                        if ui.small_button(crate::i18n::t("Remove")).clicked() {
                            self.exec(
                                "dimension.remove",
                                serde_json::json!({"sheet": sheet.id, "id": id}),
                            );
                        }
                    });
                }
            });
    }

    fn notes_ui(&mut self, ui: &mut egui::Ui, sheet: &Sheet) {
        ui.heading(crate::i18n::t("Notes"));
        ui.horizontal(|ui| {
            ui.add(
                egui::TextEdit::singleline(&mut self.note)
                    .desired_width(230.0)
                    .hint_text(crate::i18n::t("Note")),
            );
            if ui.button(crate::i18n::t("Add note")).clicked() && !self.note.trim().is_empty() {
                let text = self.note.trim().to_string();
                if self
                    .exec(
                        "note.add",
                        serde_json::json!({"sheet": sheet.id, "text": text, "layer": self.layer}),
                    )
                    .is_some()
                {
                    self.note.clear();
                }
            }
        });
        // The command table has `note.add` only; removal edits the sheet directly.
        for (k, note) in sheet.notes.iter().enumerate() {
            ui.horizontal(|ui| {
                ui.add(egui::Label::new(note.text.as_str()).truncate())
                    .on_hover_text(note.text.as_str());
                if ui.small_button(crate::i18n::t("Remove")).clicked()
                    && let Ok(s) = self.doc.sheet_mut(sheet.id)
                    && k < s.notes.len()
                {
                    s.notes.remove(k);
                    self.dirty = true;
                }
            });
        }
    }

    fn view_boxes(&self, view: &View) -> Vec<(f64, f64, f64, f64)> {
        self.parts
            .iter()
            .filter(|p| view.instance.is_none_or(|id| p.owner == id))
            .map(|p| project(view.kind, p))
            .collect()
    }

    /// One click of the dimension workflow: two points for most kinds, from → via → to for an
    /// angle, and as many points as wanted for a chain or a baseline.
    fn click_dimension_point(&mut self, sheet: &Sheet, point: [f64; 2]) {
        match self.dimension_kind {
            DimensionKind::Angular => {
                if self.pending.len() < 2 {
                    // Two identical picks cannot define a side of the angle.
                    if self.pending.first() != Some(&point) {
                        self.pending.push(point);
                    }
                    return;
                }
                let (from, via) = (self.pending[0], self.pending[1]);
                if point == from || point == via {
                    return;
                }
                self.pending.clear();
                self.place_dimension(sheet, from, point, Some(via), Vec::new());
            }
            DimensionKind::Chain | DimensionKind::Baseline => {
                // A repeated point would measure zero.
                if self.pending.last() != Some(&point) {
                    self.pending.push(point);
                }
            }
            _ => {
                if let Some(a) = self.pending.first().copied() {
                    let end = projected(a, point, self.dimension_kind);
                    // A click on the origin itself is not a dimension: the origin stays.
                    if (end[0] - a[0]).hypot(end[1] - a[1]) >= 0.5 {
                        self.pending.clear();
                        self.place_dimension(sheet, a, end, None, Vec::new());
                    }
                } else {
                    self.pending.push(point);
                }
            }
        }
    }

    /// Adds the dimension of the points picked so far; the text override is consumed.
    fn place_dimension(
        &mut self,
        sheet: &Sheet,
        from: [f64; 2],
        to: [f64; 2],
        via: Option<[f64; 2]>,
        points: Vec<[f64; 2]>,
    ) {
        let offset = self.dimension_offset;
        let text = std::mem::take(&mut self.dimension_text);
        let mut args = serde_json::json!({
            "sheet": sheet.id,
            "kind": dim_kind_arg(self.dimension_kind),
            "from": from,
            "to": to,
            "offset": offset,
            "text": text,
            "layer": self.layer
        });
        if let Some(via) = via {
            args["via"] = serde_json::json!(via);
        }
        if !points.is_empty() {
            args["points"] = serde_json::json!(points);
        }
        self.exec("dimension.add", args);
    }

    /// Closes a chain or a baseline; fewer than three points keep the workflow open.
    fn finish_polyline(&mut self, sheet: &Sheet) -> bool {
        if !self.dimension_mode
            || !polyline_dimension(self.dimension_kind)
            || self.pending.len() < 3
        {
            return false;
        }
        let picked = std::mem::take(&mut self.pending);
        let (from, to) = (picked[0], picked[picked.len() - 1]);
        self.place_dimension(sheet, from, to, None, picked[1..picked.len() - 1].to_vec());
        true
    }

    fn preview(&mut self, ui: &mut egui::Ui, sheet: &Sheet) {
        let (sw, sh) = sheet.size;
        let number = self
            .doc
            .sheets
            .iter()
            .position(|s| s.id == sheet.id)
            .unwrap_or(0)
            + 1;
        ui.horizontal(|ui| {
            if ui
                .button(crate::i18n::t("Fit"))
                .on_hover_text(crate::i18n::t("Show the whole sheet"))
                .clicked()
            {
                self.fit_view();
            }
            ui.weak(format!("{:.0}%", self.zoom * 100.0));
            ui.weak(crate::i18n::t(
                "Wheel zooms · middle drag or Space+drag pans",
            ));
        });
        let size = Vec2::new(
            ui.available_width().max(320.0),
            ui.available_height().max(260.0),
        );
        let (resp, painter) = ui.allocate_painter(size, Sense::click_and_drag());
        painter.rect_filled(resp.rect, 3.0, Color32::from_gray(26));

        let margin = 14.0;
        // Scale at which the sheet fills the canvas: zoom 1.0 is exactly this fit.
        let fit = ((resp.rect.width() - margin * 2.0) / sw as f32)
            .min((resp.rect.height() - margin * 2.0) / sh as f32)
            .max(0.05);
        let sheet_size = Vec2::new(sw as f32, sh as f32);

        // Wheel: zoom about the cursor, so the sheet point under it stays put.
        if let Some(cursor) = resp.hover_pos() {
            let scroll = ui.input(|i| i.smooth_scroll_delta.y);
            if scroll != 0.0 {
                let before = fit * self.zoom;
                let zoom = (self.zoom * (scroll * 0.002).exp()).clamp(MIN_ZOOM, MAX_ZOOM);
                let after = fit * zoom;
                let origin = resp.rect.center() - sheet_size * before * 0.5 + self.pan;
                let at = (cursor - origin) / before;
                let new_origin = cursor - at * after;
                self.pan = new_origin - (resp.rect.center() - sheet_size * after * 0.5);
                self.zoom = zoom;
            }
        }

        // Middle drag, or Space + primary drag, pans the view.
        let space = ui.input(|i| i.key_down(egui::Key::Space));
        let panning = resp.dragged_by(egui::PointerButton::Middle)
            || (space && resp.dragged_by(egui::PointerButton::Primary));
        if panning {
            self.pan += resp.drag_delta();
        }

        let scale = fit * self.zoom;
        let paper_size = sheet_size * scale;
        // Never let the sheet be dragged completely out of sight.
        self.pan = clamp_pan(resp.rect, paper_size, self.pan);
        let origin = resp.rect.center() - paper_size * 0.5 + self.pan;
        let paper = Rect::from_min_size(origin, paper_size);
        let canvas = painter.with_clip_rect(resp.rect);
        canvas.rect_filled(paper, 1.0, Color32::WHITE);
        let p = painter.with_clip_rect(paper.intersect(resp.rect));
        let to = |q: [f64; 2]| {
            Pos2::new(
                origin.x + q[0] as f32 * scale,
                origin.y + q[1] as f32 * scale,
            )
        };
        let from = |at: Pos2| {
            [
                ((at.x - origin.x) / scale) as f64,
                ((at.y - origin.y) / scale) as f64,
            ]
        };
        // SVG coordinates: text is placed by its baseline; egui has no baseline, LEFT_BOTTOM is the closest.
        let text = |at: [f64; 2], size_mm: f64, value: &str, color: Color32| {
            p.text(
                to(at),
                Align2::LEFT_BOTTOM,
                value,
                FontId::proportional((size_mm as f32 * scale).max(6.0)),
                color,
            );
        };

        // Sheet frame and title block, the geometry of `drawing_doc::sheet_svg`.
        let frame = Rect::from_min_max(to([20.0, 5.0]), to([sw - 5.0, sh - 5.0]));
        p.rect_stroke(frame, 0.0, Stroke::new(0.8, INK), egui::StrokeKind::Inside);
        // Every template keeps the 185 × 55 mm area in the bottom-right corner; only its content changes.
        let (x0, y0) = (sw - 190.0, sh - 60.0);
        let designation = if sheet.designation.is_empty() {
            &sheet.title
        } else {
            &sheet.designation
        };
        let dividers: &[([f64; 2], [f64; 2])] = match sheet.title_block {
            TitleBlock::Off => &[],
            TitleBlock::Compact => &[
                ([x0, y0 + 15.0], [x0 + 185.0, y0 + 15.0]),
                ([x0 + 120.0, y0 + 15.0], [x0 + 120.0, y0 + 55.0]),
            ],
            TitleBlock::Standard => &[
                ([x0, y0 + 15.0], [x0 + 185.0, y0 + 15.0]),
                ([x0, y0 + 35.0], [x0 + 185.0, y0 + 35.0]),
                ([x0 + 120.0, y0 + 15.0], [x0 + 120.0, y0 + 55.0]),
            ],
        };
        if sheet.title_block != TitleBlock::Off {
            let block = Rect::from_min_max(to([x0, y0]), to([x0 + 185.0, y0 + 55.0]));
            p.rect_stroke(block, 0.0, Stroke::new(0.8, INK), egui::StrokeKind::Inside);
            for (a, b) in dividers {
                p.line_segment([to(*a), to(*b)], Stroke::new(0.5, INK));
            }
        }
        match sheet.title_block {
            TitleBlock::Standard => {
                text([x0 + 3.0, y0 + 10.0], 5.0, designation, INK);
                text([x0 + 3.0, y0 + 26.0], 4.0, &sheet.title, INK);
                text(
                    [x0 + 3.0, y0 + 46.0],
                    3.2,
                    &format!("{} · {}", self.doc.name, self.doc.client),
                    INK,
                );
                text(
                    [x0 + 122.0, y0 + 10.0],
                    3.0,
                    &format!("Scale {}", sheet.scale),
                    INK,
                );
                text(
                    [x0 + 122.0, y0 + 30.0],
                    3.0,
                    &format!("Sheet {number}"),
                    INK,
                );
            }
            TitleBlock::Compact => {
                text([x0 + 3.0, y0 + 11.0], 4.5, designation, INK);
                text(
                    [x0 + 122.0, y0 + 11.0],
                    3.0,
                    &format!("Scale {}", sheet.scale),
                    INK,
                );
                text([x0 + 3.0, y0 + 30.0], 3.6, &sheet.title, INK);
                text(
                    [x0 + 122.0, y0 + 33.0],
                    3.0,
                    &format!("Sheet {number}"),
                    INK,
                );
                text(
                    [x0 + 3.0, y0 + 48.0],
                    3.0,
                    &format!("{} · {}", self.doc.name, self.doc.client),
                    INK,
                );
            }
            TitleBlock::Off => {}
        }

        // View areas and the part bounding boxes, projected as in `drawing_doc::project`.
        // In dimension mode the same boxes give the edges to snap to and to highlight.
        let mut edges: Vec<Edge> = Vec::new();
        for view in sheet
            .views
            .iter()
            .filter(|view| layer_visible(sheet, &view.layer))
        {
            let area = Rect::from_min_size(
                to(view.position),
                Vec2::new(view.width as f32 * scale, 60.0 * scale),
            );
            p.rect_stroke(
                area,
                0.0,
                Stroke::new(0.7, VIEW_LINE),
                egui::StrokeKind::Inside,
            );

            let mut factor = 0.0;
            if view.kind == ViewKind::Mount {
                // The same section the exported SVG draws.
                if let Some(cabinet) = cabinet_for(&self.cabinets, view) {
                    paint_mount(&p, &to, &mount_schematic(view, cabinet), scale);
                }
            } else {
                let boxes = self.view_boxes(view);
                if !boxes.is_empty() {
                    let minx = boxes.iter().map(|b| b.0).fold(f64::MAX, f64::min);
                    let miny = boxes.iter().map(|b| b.1).fold(f64::MAX, f64::min);
                    let maxx = boxes.iter().map(|b| b.0 + b.2).fold(f64::MIN, f64::max);
                    let maxy = boxes.iter().map(|b| b.1 + b.3).fold(f64::MIN, f64::max);
                    let bw = (maxx - minx).max(1.0);
                    let bh = (maxy - miny).max(1.0);
                    let k = (view.width / bw).min(60.0 / bh).min(10.0);
                    factor = k;
                    let ox = view.position[0] + (view.width - bw * k) / 2.0 - minx * k;
                    let oy = view.position[1] + 60.0 + (60.0 - bh * k) / 2.0 + miny * k;
                    for (x, y, w, h) in boxes {
                        let low = [ox + x * k, oy - (y + h) * k];
                        let r = Rect::from_min_size(
                            to(low),
                            Vec2::new((w * k) as f32 * scale, (h * k) as f32 * scale),
                        );
                        p.rect_stroke(
                            r,
                            0.0,
                            Stroke::new(0.8, PART_LINE),
                            egui::StrokeKind::Inside,
                        );
                        if self.dimension_mode {
                            let high = [low[0] + w * k, low[1] + h * k];
                            edges.push(Edge {
                                a: low,
                                b: [high[0], low[1]],
                            });
                            edges.push(Edge {
                                a: [high[0], low[1]],
                                b: high,
                            });
                            edges.push(Edge {
                                a: high,
                                b: [low[0], high[1]],
                            });
                            edges.push(Edge {
                                a: [low[0], high[1]],
                                b: low,
                            });
                        }
                    }
                }
            }
            // Cabinet dimensions of a front view, from the same projection the boxes use.
            if let Some(projection) = view_projection(view, &self.parts) {
                let font = (3.0 * scale).max(7.0);
                for d in cabinet_dimensions(view, &self.cabinets, &projection) {
                    draw_dim_line(
                        &p,
                        &to,
                        &dim_line(d.from, d.to, d.offset),
                        &d.label(),
                        font,
                        DIM,
                        false,
                    );
                }
            }
            let mut label = view_title(view);
            if factor > 0.0 {
                label.push_str(&format!("  1:{:.1}", 1.0 / factor));
            }
            p.text(
                to([view.position[0], view.position[1] + 66.0]),
                Align2::LEFT_BOTTOM,
                label,
                FontId::proportional((3.5 * scale).max(7.0)),
                VIEW_LINE,
            );
        }

        // Dimensions: the measured line offset along its normal, a leader for a circle, an arc for
        // an angle and one dimension line per segment for a chain or a baseline.
        for d in sheet
            .dimensions
            .iter()
            .filter(|d| layer_visible(sheet, &d.layer))
        {
            let font = (3.0 * scale).max(7.0);
            match d.kind {
                DimensionKind::Angular => {
                    if let Some(via) = d.via
                        && let Some(arc) = angle_arc(d.from, via, d.to, d.offset)
                    {
                        draw_angular_dim(&p, &to, &arc, &d.label(), font);
                    }
                }
                DimensionKind::Chain | DimensionKind::Baseline => {
                    for (a, b) in d.segments() {
                        let line = dim_line(a, b, d.offset);
                        draw_dim_line(&p, &to, &line, &d.segment_label(a, b), font, DIM, true);
                    }
                }
                _ if circle_dimension(d.kind) => {
                    draw_radial_dim(&p, &to, d.from, d.to, d.kind, &d.label(), font)
                }
                _ => draw_dim_line(
                    &p,
                    &to,
                    &dim_line(d.from, d.to, d.offset),
                    &d.label(),
                    font,
                    DIM,
                    false,
                ),
            }
        }

        // Notes start at the bottom left and go up, as in the SVG; a hidden layer keeps its slot.
        for (i, note) in sheet.notes.iter().enumerate() {
            if !layer_visible(sheet, &note.layer) {
                continue;
            }
            text([24.0, sh - 30.0 - 4.0 * i as f64], 3.2, &note.text, INK);
        }

        // Bill of materials just above the title block: the table of `drawing_doc::sheet_svg`.
        if sheet.bom && !self.bom.is_empty() {
            let rows = &self.bom;
            let (_, y0) = (sw - 190.0, sh - 60.0);
            let (bx, bw) = (sw - 190.0, 185.0);
            let row_h = 4.0;
            let extra = usize::from(rows.len() > 20);
            let shown = rows.len().min(20);
            let height = (shown + 1 + extra) as f64 * row_h;
            let top = y0 - 3.0 - height;
            let table = Rect::from_min_max(to([bx, top]), to([bx + bw, top + height]));
            p.rect_stroke(table, 0.0, Stroke::new(0.6, INK), egui::StrokeKind::Inside);
            for cx in [bx + 52.0, bx + 104.0, bx + 160.0] {
                p.line_segment(
                    [to([cx, top]), to([cx, top + height])],
                    Stroke::new(0.4, INK),
                );
            }
            p.line_segment(
                [to([bx, top + row_h]), to([bx + bw, top + row_h])],
                Stroke::new(0.4, INK),
            );
            let head = top + row_h - 1.3;
            text([bx + 2.0, head], 2.8, &crate::i18n::t("Name"), INK);
            text([bx + 54.0, head], 2.8, &crate::i18n::t("Material"), INK);
            text([bx + 106.0, head], 2.8, &crate::i18n::t("Size"), INK);
            text([bx + 162.0, head], 2.8, &crate::i18n::t("Qty"), INK);
            for (i, r) in rows.iter().take(shown).enumerate() {
                let ry = top + (i + 2) as f64 * row_h - 1.3;
                let size = format!(
                    "{} × {} × {}",
                    mm_text(r.size[0]),
                    mm_text(r.size[1]),
                    mm_text(r.size[2])
                );
                text([bx + 2.0, ry], 2.8, &r.name, INK);
                text([bx + 54.0, ry], 2.8, material_name(&r.material), INK);
                text([bx + 106.0, ry], 2.8, &size, INK);
                text([bx + 162.0, ry], 2.8, &r.qty.to_string(), INK);
            }
            if extra == 1 {
                let more = crate::i18n::t(format!("… {} more", rows.len() - shown));
                text(
                    [bx + 2.0, top + (shown + 2) as f64 * row_h - 1.3],
                    2.5,
                    &more,
                    INK,
                );
            }
        }

        let pointer = resp.hover_pos();
        let cursor = pointer.map(from);
        let mut snap = None;
        let mut hover_edge = None;
        if self.dimension_mode
            && let Some(at) = pointer
        {
            snap = nearest_snap(&edges, at, &to);
            hover_edge = nearest_edge(&edges, at, &to);
        }
        let picked = snap
            .map(|s| s.point)
            .or_else(|| cursor.map(|q| [q[0].clamp(0.0, sw), q[1].clamp(0.0, sh)]));

        if self.dimension_mode {
            let accent = crate::theme::current().accent();
            // The edge under the pointer, or the one the snapped point belongs to.
            if let Some(edge) = snap.map(|s| s.edge).or(hover_edge) {
                p.line_segment([to(edge.a), to(edge.b)], Stroke::new(2.6, accent));
            }
            // While placing: the measurement of the points picked so far follows the pointer.
            let font = (3.0 * scale).max(9.0);
            match self.dimension_kind {
                DimensionKind::Angular => {
                    if let (Some(&from), Some(&via)) = (self.pending.first(), self.pending.get(1)) {
                        if let Some(end) = picked
                            && let Some(arc) = angle_arc(from, via, end, self.dimension_offset)
                        {
                            draw_angular_dim(&p, &to, &arc, &angle_text(from, via, end), font);
                        }
                    } else if let (Some(&from), Some(end)) = (self.pending.first(), picked) {
                        // Before the vertex: the first side follows the pointer.
                        p.line_segment(
                            [to(from), to(end)],
                            Stroke::new(0.8, DIM.gamma_multiply(0.7)),
                        );
                    }
                }
                DimensionKind::Chain | DimensionKind::Baseline if !self.pending.is_empty() => {
                    let mut points = self.pending.clone();
                    if let Some(end) = picked {
                        points.push(end);
                    }
                    draw_polyline_dim(
                        &p,
                        &to,
                        &points,
                        self.dimension_kind,
                        self.dimension_offset,
                        font,
                    );
                }
                _ => {
                    if let (Some(a), Some(b)) = (self.pending.first().copied(), picked) {
                        let end = projected(a, b, self.dimension_kind);
                        // The live preview always shows the value it would measure; a text override
                        // is applied when the dimension is placed.
                        if circle_dimension(self.dimension_kind) {
                            let measured = (end[0] - a[0]).hypot(end[1] - a[1]);
                            let label = if self.dimension_kind == DimensionKind::Radial {
                                format!("R{}", mm_text(measured))
                            } else {
                                format!("Ø{}", mm_text(measured * 2.0))
                            };
                            draw_radial_dim(&p, &to, a, end, self.dimension_kind, &label, font);
                        } else {
                            let line = dim_line(a, end, self.dimension_offset);
                            draw_dim_line(
                                &p,
                                &to,
                                &line,
                                &mm_text(line.measured),
                                font,
                                DIM,
                                false,
                            );
                        }
                        if matches!(
                            self.dimension_kind,
                            DimensionKind::Horizontal | DimensionKind::Vertical
                        ) {
                            // The raw pointer direction shows what is being projected.
                            p.line_segment(
                                [to(a), to(b)],
                                Stroke::new(0.8, DIM.gamma_multiply(0.7)),
                            );
                        }
                    }
                }
            }
            for a in &self.pending {
                p.circle_filled(to(*a), 3.5, DIM);
            }
            // Free pointer feedback when no key point is under the pointer.
            if snap.is_none()
                && let Some(b) = picked
            {
                p.circle_stroke(to(b), 4.0, Stroke::new(1.0, DIM));
            }
            if let Some(s) = snap {
                let at = to(s.point);
                p.line_segment(
                    [at + Vec2::new(-5.0, 0.0), at + Vec2::new(5.0, 0.0)],
                    Stroke::new(1.6, accent),
                );
                p.line_segment(
                    [at + Vec2::new(0.0, -5.0), at + Vec2::new(0.0, 5.0)],
                    Stroke::new(1.6, accent),
                );
                p.rect_stroke(
                    Rect::from_center_size(at, Vec2::splat(7.0)),
                    0.0,
                    Stroke::new(1.4, accent),
                    egui::StrokeKind::Outside,
                );
            }
            canvas.text(
                resp.rect.left_top() + Vec2::new(8.0, 8.0),
                Align2::LEFT_TOP,
                crate::i18n::t(self.pending_hint()),
                FontId::proportional(11.0),
                DIM,
            );
        }
        canvas.rect_stroke(
            paper,
            1.0,
            Stroke::new(1.0, Color32::from_gray(120)),
            egui::StrokeKind::Outside,
        );

        if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.pending.clear();
        }
        if self.dimension_mode
            && resp.clicked_by(egui::PointerButton::Primary)
            && !resp.double_clicked()
            && !space
            && !panning
            && let Some(q) = picked
        {
            self.click_dimension_point(sheet, q);
        }
        // Enter closes a chain or a baseline once it has at least three points; typing a text
        // override keeps the key.
        if self.dimension_mode
            && !ui.ctx().egui_wants_keyboard_input()
            && ui.input(|i| i.key_pressed(egui::Key::Enter))
        {
            self.finish_polyline(sheet);
        }
        // A double click finishes a chain or a baseline; anywhere else it restores the full sheet
        // and drops the pending point.
        if resp.double_clicked() && !self.finish_polyline(sheet) {
            self.pending.clear();
            self.fit_view();
        }
    }
}

fn kind_name(kind: ViewKind) -> &'static str {
    match kind {
        ViewKind::Front => "Front",
        ViewKind::Top => "Top",
        ViewKind::Side => "Side",
        ViewKind::Isometric => "Isometric",
        ViewKind::Mount => "Mount",
    }
}

fn kind_arg(kind: ViewKind) -> &'static str {
    match kind {
        ViewKind::Front => "front",
        ViewKind::Top => "top",
        ViewKind::Side => "side",
        ViewKind::Isometric => "isometric",
        ViewKind::Mount => "mount",
    }
}

/// Cabinet name for the view editor, with the part or instance it belongs to.
fn cabinet_label(c: &CabinetInfo) -> String {
    match (c.project.is_empty(), c.name.is_empty()) {
        _ if c.project.is_empty() || c.project == c.name => c.name.clone(),
        (_, true) => c.project.clone(),
        _ => format!("{} — {}", c.project, c.name),
    }
}

fn view_title(view: &View) -> String {
    if view.label.is_empty() {
        kind_name(view.kind).to_string()
    } else {
        view.label.clone()
    }
}

/// Same number formatting as the SVG: whole millimetres, one decimal otherwise.
fn mm_text(value: f64) -> String {
    let r = (value * 10.0).round() / 10.0;
    if r.fract() == 0.0 {
        format!("{r:.0}")
    } else {
        format!("{r:.1}")
    }
}

/// Projected box of one part in the view plane: (x, y, width, height), as in `drawing_doc`.
fn project(kind: ViewKind, part: &Part) -> (f64, f64, f64, f64) {
    let [x, y, z] = part.origin;
    let [w, h, d] = part.size;
    match kind {
        ViewKind::Front => (x, y, w, h),
        ViewKind::Top => (x, z, w, d),
        // Seen from the right: depth to the left, height up.
        ViewKind::Side => (z, y, d, h),
        ViewKind::Isometric => {
            let c = 0.866;
            let (px, py) = (x * c - z * c, y + (x + z) * 0.5);
            (px, py, (w + d) * c, h + (w + d) * 0.5)
        }
        // A mount view is a schematic; it has no projected boxes.
        ViewKind::Mount => (0.0, 0.0, 0.0, 0.0),
    }
}

/// The offset line and the extension feet of a dimension, in sheet millimetres.
fn dim_line(from: [f64; 2], to: [f64; 2], offset: f64) -> DimLine {
    let (dx, dy) = (to[0] - from[0], to[1] - from[1]);
    let len = dx.hypot(dy).max(1e-9);
    let (nx, ny) = (-dy / len, dx / len);
    DimLine {
        from,
        to,
        a: [from[0] + nx * offset, from[1] + ny * offset],
        b: [to[0] + nx * offset, to[1] + ny * offset],
        measured: len,
    }
}

/// Paints one dimension: measured line, extension feet, optional arrowheads and the text above
/// the middle.
fn draw_dim_line(
    p: &egui::Painter,
    map: &dyn Fn([f64; 2]) -> Pos2,
    line: &DimLine,
    label: &str,
    font: f32,
    color: Color32,
    arrows: bool,
) {
    p.line_segment([map(line.a), map(line.b)], Stroke::new(1.4, color));
    p.line_segment([map(line.from), map(line.a)], Stroke::new(0.7, color));
    p.line_segment([map(line.to), map(line.b)], Stroke::new(0.7, color));
    if arrows {
        let dir = |from: [f64; 2], to: [f64; 2]| {
            Vec2::new((to[0] - from[0]) as f32, (to[1] - from[1]) as f32)
        };
        // Outward, so the arrowheads of a chain do not collide at the shared points.
        arrow_head(p, map(line.a), dir(line.b, line.a));
        arrow_head(p, map(line.b), dir(line.a, line.b));
    }
    p.text(
        map([(line.a[0] + line.b[0]) / 2.0, (line.a[1] + line.b[1]) / 2.0]),
        Align2::CENTER_BOTTOM,
        label,
        FontId::proportional(font),
        color,
    );
}

/// The printed label of a dimension: the measured value, `R…`/`Ø…`, the angle or the override.
fn dimension_label(d: &Dimension) -> String {
    d.label()
}

/// Paints an angular dimension: the two sides, the arc between them, arrowheads and the label.
fn draw_angular_dim(
    p: &egui::Painter,
    map: &dyn Fn([f64; 2]) -> Pos2,
    arc: &AngleArc,
    label: &str,
    font: f32,
) {
    p.line_segment([map(arc.vertex), map(arc.start)], Stroke::new(0.7, DIM));
    p.line_segment([map(arc.vertex), map(arc.end)], Stroke::new(0.7, DIM));
    // egui has no arc primitive: sample it.
    let steps = 24;
    let mut previous = map(arc.start);
    for step in 1..=steps {
        let angle = arc.start_angle + arc.sweep * step as f64 / steps as f64;
        let point = map([
            arc.vertex[0] + angle.cos() * arc.radius,
            arc.vertex[1] + angle.sin() * arc.radius,
        ]);
        p.line_segment([previous, point], Stroke::new(1.4, DIM));
        previous = point;
    }
    // The tangent along the sweep, in sheet coordinates (y down).
    let tangent = |angle: f64| {
        if arc.sweep > 0.0 {
            Vec2::new(-angle.sin() as f32, angle.cos() as f32)
        } else {
            Vec2::new(angle.sin() as f32, -angle.cos() as f32)
        }
    };
    arrow_head(p, map(arc.start), -tangent(arc.start_angle));
    arrow_head(p, map(arc.end), tangent(arc.start_angle + arc.sweep));
    let middle = arc.start_angle + arc.sweep / 2.0;
    let at = [
        arc.vertex[0] + middle.cos() * (arc.radius + 2.5),
        arc.vertex[1] + middle.sin() * (arc.radius + 2.5),
    ];
    p.text(
        map(at),
        Align2::CENTER_BOTTOM,
        label,
        FontId::proportional(font),
        DIM,
    );
}

/// Paints a mount schematic with the geometry the exported SVG draws.
fn paint_mount(
    p: &egui::Painter,
    map: &dyn Fn([f64; 2]) -> Pos2,
    schematic: &MountSchematic,
    scale: f32,
) {
    for (a, b, width) in &schematic.lines {
        p.line_segment(
            [map(*a), map(*b)],
            Stroke::new((*width as f32 * scale).clamp(0.6, 2.4), PART_LINE),
        );
    }
    for (a, b) in &schematic.rects {
        let r = Rect::from_min_max(map(*a), map(*b));
        p.rect_stroke(
            r,
            0.0,
            Stroke::new(0.9, PART_LINE),
            egui::StrokeKind::Inside,
        );
    }
    for (center, radius) in &schematic.screws {
        p.circle_filled(map(*center), (*radius as f32 * scale).max(2.0), INK);
    }
    let font = (3.0 * scale).max(7.0);
    for d in &schematic.dimensions {
        draw_dim_line(
            p,
            map,
            &dim_line(d.from, d.to, d.offset),
            &d.label(),
            font,
            DIM,
            false,
        );
    }
    for (at, size, value) in &schematic.labels {
        p.text(
            map(*at),
            Align2::LEFT_BOTTOM,
            value,
            FontId::proportional((*size as f32 * scale).max(6.5)),
            INK,
        );
    }
}

/// The label of an angular dimension while it is being placed.
fn angle_text(from: [f64; 2], via: [f64; 2], to: [f64; 2]) -> String {
    angle_degrees(from, via, to)
        .map(|value| format!("{}°", mm_text(value)))
        .unwrap_or_default()
}

/// Paints a chain or baseline while it is placed: one dimension line per measured segment, plus
/// the measured geometry itself underneath.
fn draw_polyline_dim(
    p: &egui::Painter,
    map: &dyn Fn([f64; 2]) -> Pos2,
    points: &[[f64; 2]],
    kind: DimensionKind,
    offset: f64,
    font: f32,
) {
    if points.len() < 2 {
        return;
    }
    let segments: Vec<([f64; 2], [f64; 2])> = if kind == DimensionKind::Baseline {
        points
            .iter()
            .skip(1)
            .map(|point| (points[0], *point))
            .collect()
    } else {
        points.windows(2).map(|pair| (pair[0], pair[1])).collect()
    };
    for &(a, b) in &segments {
        if (b[0] - a[0]).hypot(b[1] - a[1]) < 0.5 {
            continue;
        }
        let line = dim_line(a, b, offset);
        draw_dim_line(p, map, &line, &mm_text(line.measured), font, DIM, true);
    }
    for (a, b) in segments {
        p.line_segment([map(a), map(b)], Stroke::new(0.8, DIM.gamma_multiply(0.7)));
    }
}

/// Paints a radial or diametral dimension: a leader through the centre, arrowheads and the label.
fn draw_radial_dim(
    p: &egui::Painter,
    map: &dyn Fn([f64; 2]) -> Pos2,
    from: [f64; 2],
    to: [f64; 2],
    kind: DimensionKind,
    label: &str,
    font: f32,
) {
    let (dx, dy) = (to[0] - from[0], to[1] - from[1]);
    let radius = dx.hypot(dy).max(1e-9);
    let (ux, uy) = (dx / radius, dy / radius);
    let radial = kind == DimensionKind::Radial;
    // A diameter spans the circle: the leader starts opposite the rim point, through the centre.
    let tail = if radial {
        from
    } else {
        [from[0] - ux * radius, from[1] - uy * radius]
    };
    p.line_segment([map(tail), map(to)], Stroke::new(1.4, DIM));
    arrow_head(p, map(to), Vec2::new(ux as f32, uy as f32));
    if radial {
        p.circle_filled(map(from), 2.5, DIM);
    } else {
        arrow_head(p, map(tail), Vec2::new(-ux as f32, -uy as f32));
    }
    // Beside the middle of the leader, clear of the line.
    let mid = [(tail[0] + to[0]) / 2.0, (tail[1] + to[1]) / 2.0];
    p.text(
        map([mid[0] - uy * 2.5, mid[1] + ux * 2.5]),
        Align2::CENTER_BOTTOM,
        label,
        FontId::proportional(font),
        DIM,
    );
}

/// Arrowhead of a dimension, in screen points: two strokes opening back from the tip.
fn arrow_head(p: &egui::Painter, tip: Pos2, dir: Vec2) {
    let length = 7.0;
    if dir.length() <= f32::EPSILON {
        return;
    }
    let dir = dir / dir.length();
    let (c, sn) = (0.35_f32.cos(), 0.35_f32.sin());
    for sign in [1.0_f32, -1.0] {
        // `dir` rotated by ±spread and reversed, so both strokes run back from the tip.
        let rot = Vec2::new(dir.x * c - dir.y * sn * sign, dir.x * sn * sign + dir.y * c);
        p.line_segment([tip, tip - rot * length], Stroke::new(1.2, DIM));
    }
}

/// Projects the second picked point along the axis the dimension measures. Radial and diametral
/// dimensions keep it as picked: the first point is the centre.
fn projected(a: [f64; 2], b: [f64; 2], kind: DimensionKind) -> [f64; 2] {
    match kind {
        DimensionKind::Aligned
        | DimensionKind::Radial
        | DimensionKind::Diametral
        | DimensionKind::Angular
        | DimensionKind::Chain
        | DimensionKind::Baseline => b,
        DimensionKind::Horizontal => [b[0], a[1]],
        DimensionKind::Vertical => [a[0], b[1]],
    }
}

/// Keeps at least a 48 px sliver of the sheet inside the canvas while panning.
fn clamp_pan(rect: Rect, paper: Vec2, mut pan: Vec2) -> Vec2 {
    let half = paper * 0.5;
    let keep = 48.0_f32.min(half.x).min(half.y);
    let center = rect.center();
    pan.x = pan.x.clamp(
        rect.left() + keep - center.x - half.x,
        rect.right() - keep - center.x + half.x,
    );
    pan.y = pan.y.clamp(
        rect.top() + keep - center.y - half.y,
        rect.bottom() - keep - center.y + half.y,
    );
    pan
}

/// Distance from a point to a segment, in screen points (for the edge hover).
fn point_segment_distance(p: Pos2, a: Pos2, b: Pos2) -> f32 {
    let ab = b - a;
    let len2 = ab.length_sq();
    if len2 <= f32::EPSILON {
        return p.distance(a);
    }
    let t = ((p - a).dot(ab) / len2).clamp(0.0, 1.0);
    p.distance(a + ab * t)
}

/// Nearest corner, edge midpoint or endpoint of the projected boxes within `SNAP_PX`.
fn nearest_snap(edges: &[Edge], cursor: Pos2, map: &dyn Fn([f64; 2]) -> Pos2) -> Option<Snap> {
    let mut best: Option<(f32, Snap)> = None;
    for edge in edges {
        let mid = [(edge.a[0] + edge.b[0]) * 0.5, (edge.a[1] + edge.b[1]) * 0.5];
        for point in [edge.a, edge.b, mid] {
            let d = cursor.distance(map(point));
            if d <= SNAP_PX && best.is_none_or(|(best, _)| d < best) {
                best = Some((d, Snap { point, edge: *edge }));
            }
        }
    }
    best.map(|(_, snap)| snap)
}

/// Nearest projected box edge within `EDGE_HOVER_PX`, highlighted under the pointer.
fn nearest_edge(edges: &[Edge], cursor: Pos2, map: &dyn Fn([f64; 2]) -> Pos2) -> Option<Edge> {
    edges
        .iter()
        .map(|edge| {
            (
                point_segment_distance(cursor, map(edge.a), map(edge.b)),
                *edge,
            )
        })
        .filter(|(d, _)| *d <= EDGE_HOVER_PX)
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(_, edge)| edge)
}

/// Shows the drawing window.
/// Content of the drawing tab.
pub fn panel(ui: &mut egui::Ui, state: &mut State) {
    state.toolbar(ui);
    ui.separator();
    state.sheet_bar(ui);
    ui.separator();
    if let Some(e) = &state.error {
        ui.colored_label(ERROR, e);
    }
    let Some(sheet) = state
        .selected()
        .and_then(|id| state.doc.sheet(id).ok().cloned())
    else {
        ui.label(crate::i18n::t("Add a sheet to start drawing."));
        return;
    };
    // The layer selector follows the sheet: a name that is not on it would be refused by the core.
    if !state.layer.is_empty() && !sheet.layers.iter().any(|l| l.name == state.layer) {
        state.layer.clear();
    }
    ui.horizontal_top(|ui| {
        ui.vertical(|ui| {
            ui.set_width(340.0);
            egui::ScrollArea::vertical()
                .id_salt("drawing_panel")
                .show(ui, |ui| {
                    state.properties(ui, &sheet);
                    ui.separator();
                    state.layers_ui(ui, &sheet);
                    ui.separator();
                    state.views_ui(ui, &sheet);
                    ui.separator();
                    state.dimensions_ui(ui, &sheet);
                    ui.separator();
                    state.notes_ui(ui, &sheet);
                });
        });
        ui.separator();
        ui.vertical(|ui| state.preview(ui, &sheet));
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dimension_kinds_project_one_axis() {
        let (a, b) = ([10.0, 20.0], [50.0, 70.0]);
        assert_eq!(projected(a, b, DimensionKind::Aligned), b);
        assert_eq!(projected(a, b, DimensionKind::Horizontal), [50.0, 20.0]);
        assert_eq!(projected(a, b, DimensionKind::Vertical), [10.0, 70.0]);
        assert_eq!(
            projected(a, b, DimensionKind::Radial),
            b,
            "a radius keeps the picked rim point"
        );
        assert_eq!(projected(a, b, DimensionKind::Diametral), b);
        assert_eq!(
            projected(a, b, DimensionKind::Angular),
            b,
            "an angle keeps its third point"
        );
        assert_eq!(
            projected(a, b, DimensionKind::Chain),
            b,
            "a chain keeps every point"
        );
        assert_eq!(projected(a, b, DimensionKind::Baseline), b);
        let horizontal = dim_line(a, projected(a, b, DimensionKind::Horizontal), 6.0);
        assert_eq!(horizontal.measured, 40.0);
        assert_eq!((horizontal.a, horizontal.b), ([10.0, 26.0], [50.0, 26.0]));
        let vertical = dim_line(a, projected(a, b, DimensionKind::Vertical), 6.0);
        assert_eq!(vertical.measured, 50.0);
        assert_eq!((vertical.a, vertical.b), ([4.0, 20.0], [4.0, 70.0]));
    }

    #[test]
    fn radial_labels_print_r_and_diameter() {
        let radial = Dimension {
            id: 1,
            kind: DimensionKind::Radial,
            from: [0.0, 0.0],
            to: [30.0, 40.0],
            via: None,
            points: Vec::new(),
            offset: 6.0,
            text: String::new(),
            layer: String::new(),
        };
        assert_eq!(dimension_label(&radial), "R50");
        let diametral = Dimension {
            kind: DimensionKind::Diametral,
            ..radial.clone()
        };
        assert_eq!(dimension_label(&diametral), "Ø100");
        let overridden = Dimension {
            text: "R50 typ.".into(),
            ..radial
        };
        assert_eq!(dimension_label(&overridden), "R50 typ.");
    }

    #[test]
    fn angular_chain_and_baseline_labels() {
        // The angle opens down-right in sheet coordinates: 90 degrees at the vertex.
        let angular = Dimension {
            id: 2,
            kind: DimensionKind::Angular,
            from: [60.0, 10.0],
            to: [10.0, 60.0],
            via: Some([10.0, 10.0]),
            points: Vec::new(),
            offset: 6.0,
            text: String::new(),
            layer: String::new(),
        };
        assert_eq!(dimension_label(&angular), "90°");
        assert!(angle_degrees(angular.from, angular.via.unwrap(), angular.to).is_some());

        let chain = Dimension {
            id: 3,
            kind: DimensionKind::Chain,
            from: [0.0, 0.0],
            to: [200.0, 0.0],
            via: None,
            points: vec![[100.0, 0.0]],
            offset: 6.0,
            text: String::new(),
            layer: String::new(),
        };
        assert_eq!(
            chain.segments().len(),
            2,
            "one dimension line per consecutive pair"
        );
        assert_eq!(dimension_label(&chain), "100 · 100");
        let baseline = Dimension {
            kind: DimensionKind::Baseline,
            ..chain.clone()
        };
        assert_eq!(
            baseline.segments(),
            vec![([0.0, 0.0], [100.0, 0.0]), ([0.0, 0.0], [200.0, 0.0])]
        );
        assert_eq!(dimension_label(&baseline), "100 · 200");
    }

    #[test]
    fn snaps_to_corners_and_midpoints() {
        let edges = [Edge {
            a: [10.0, 10.0],
            b: [110.0, 10.0],
        }];
        let map = |q: [f64; 2]| Pos2::new(q[0] as f32, q[1] as f32);
        assert_eq!(
            nearest_snap(&edges, Pos2::new(14.0, 13.0), &map)
                .unwrap()
                .point,
            [10.0, 10.0]
        );
        assert_eq!(
            nearest_snap(&edges, Pos2::new(58.0, 13.0), &map)
                .unwrap()
                .point,
            [60.0, 10.0]
        );
        assert!(nearest_snap(&edges, Pos2::new(58.0, 30.0), &map).is_none());
        assert_eq!(
            nearest_edge(&edges, Pos2::new(50.0, 12.0), &map).unwrap().a,
            [10.0, 10.0]
        );
        assert!(nearest_edge(&edges, Pos2::new(50.0, 20.0), &map).is_none());
    }

    #[test]
    fn pan_keeps_part_of_the_sheet_in_view() {
        let rect = Rect::from_min_size(Pos2::ZERO, Vec2::new(400.0, 300.0));
        let paper = Vec2::new(1200.0, 800.0);
        let pan = clamp_pan(rect, paper, Vec2::new(10_000.0, -10_000.0));
        let origin = rect.center() - paper * 0.5 + pan;
        let sheet = Rect::from_min_size(origin, paper);
        assert!(sheet.max.x >= rect.left() + 48.0);
        assert!(sheet.min.x <= rect.right() - 48.0);
        assert!(sheet.max.y >= rect.top() + 48.0);
        assert!(sheet.min.y <= rect.bottom() - 48.0);
    }
}
