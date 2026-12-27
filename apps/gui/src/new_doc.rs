//! New-document wizard: chooses the document type with SolidWorks-style cards and asks for the
//! parameters before creating and opening the file.

use std::path::{Path, PathBuf};

use cabinetcraft_core::assembly::Assembly;
use cabinetcraft_core::design::catalog::load_materials;
use cabinetcraft_core::design::{self, MountKind, Project, Session};
use cabinetcraft_core::drawing_doc::Drawing;
use cabinetcraft_core::render_doc::RenderDoc;
use eframe::egui::{self, Align2, Color32, FontId, Pos2, Rect, RichText, Sense, Stroke, Vec2};
use serde_json::json;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Part,
    Project,
    Drawing,
    Render,
}

impl Kind {
    fn index(self) -> usize {
        match self {
            Kind::Part => 0,
            Kind::Project => 1,
            Kind::Drawing => 2,
            Kind::Render => 3,
        }
    }

    fn title(self) -> &'static str {
        match self {
            Kind::Part => "Cabinet",
            Kind::Project => "Project",
            Kind::Drawing => "Drawing",
            Kind::Render => "Render",
        }
    }

    fn description(self) -> &'static str {
        match self {
            Kind::Part => {
                "Parametric cabinet: dimensions, doors, drawers and hardware in one file."
            }
            Kind::Project => {
                "A kitchen or wardrobe run: place saved modules in the room and cut them together."
            }
            Kind::Drawing => "Technical sheet with views, dimensions and a printable title block.",
            Kind::Render => "Reproducible render: camera, lights, materials and output size.",
        }
    }

    fn ext(self) -> &'static str {
        match self {
            Kind::Part => design::PART_EXT,
            Kind::Project => design::PROJECT_EXT,
            Kind::Drawing => design::DRAWING_EXT,
            Kind::Render => design::RENDER_EXT,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum DoorType {
    None,
    Hinged,
    Sliding,
}

impl DoorType {
    fn label(self) -> &'static str {
        match self {
            DoorType::None => "None",
            DoorType::Hinged => "Hinged",
            DoorType::Sliding => "Sliding",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum PartKind {
    Basic,
    WithDoors,
    Corner,
    Countertop,
}

impl PartKind {
    fn label(self) -> &'static str {
        match self {
            PartKind::Basic => "Basic cabinet",
            PartKind::WithDoors => "Cabinet with doors",
            PartKind::Corner => "Corner unit",
            PartKind::Countertop => "Countertop",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Step {
    Choose,
    Parameters,
}

pub struct State {
    step: Step,
    kind: Option<Kind>,
    name: String,
    client: String,
    notes: String,
    source: String,
    part_kind: PartKind,
    width: f64,
    /// Second wing of a corner unit, along Z.
    corner_width_z: f64,
    height: f64,
    depth: f64,
    material: String,
    /// Manufacturing method of a new cabinet or corner unit; none — no method.
    method: Option<String>,
    /// Names of the library methods offered in the form, loaded once when the part form opens.
    methods: Vec<String>,
    methods_loaded: bool,
    /// Index of the applied template: 0 is Custom, then `design::templates::all()`.
    template: usize,
    /// How a basic or with-doors cabinet is fixed in the room.
    mount: MountKind,
    /// Only used by the explicit "New material" form.
    thickness: f64,
    sheet: (f64, f64),
    materials: Vec<design::Material>,
    materials_loaded: bool,
    new_material: bool,
    door_type: DoorType,
    /// Door style of a cabinet with hinged doors.
    door_style: design::DoorStyle,
    /// Handle of a cabinet with hinged doors.
    handle: design::HandleKind,
    door_leaves: u32,
    corner_doors: bool,
    doors: u32,
    drawers: u32,
    plinth: f64,
    back: bool,
    error: Option<String>,
    icons: Option<Vec<Option<egui::TextureHandle>>>,
}

impl Default for State {
    fn default() -> Self {
        State {
            step: Step::Choose,
            kind: None,
            name: "Cabinet 600".into(),
            client: String::new(),
            notes: String::new(),
            source: String::new(),
            part_kind: PartKind::Basic,
            width: 600.0,
            corner_width_z: 600.0,
            height: 720.0,
            depth: 560.0,
            material: String::new(),
            method: None,
            methods: Vec::new(),
            methods_loaded: false,
            template: 0,
            mount: MountKind::Standing,
            thickness: 18.0,
            sheet: (2800.0, 2070.0),
            materials: Vec::new(),
            materials_loaded: false,
            new_material: false,
            door_type: DoorType::None,
            door_style: design::DoorStyle::Flat,
            handle: design::HandleKind::None,
            door_leaves: 2,
            corner_doors: true,
            doors: 0,
            drawers: 0,
            plinth: 0.0,
            back: true,
            error: None,
            icons: None,
        }
    }
}

pub enum Outcome {
    Created(Kind, PathBuf),
    Cancelled,
}

impl State {
    fn select(&mut self, kind: Kind) {
        self.kind = Some(kind);
        self.error = None;
        match kind {
            Kind::Part => {
                if self.name.trim().is_empty() || self.name == "Cabinet 600" {
                    self.name = "Cabinet 600".into();
                }
            }
            Kind::Project => {
                if self.name == "Cabinet 600" {
                    self.name = "Kitchen".into();
                }
            }
            Kind::Drawing | Kind::Render => {
                if self.name == "Cabinet 600" || self.name == "Kitchen" {
                    self.name = "Base 600".into();
                }
            }
        }
    }

    fn next(&mut self) {
        if self.kind.is_none() {
            self.error = Some(crate::i18n::t("Choose a document type first"));
            return;
        }
        self.step = Step::Parameters;
        self.error = None;
    }

    /// Fills the wizard fields from a preset; the fields stay editable afterwards.
    fn apply_template(&mut self, t: &design::templates::Template) {
        self.part_kind = match t.part_kind {
            design::templates::PartKind::Basic => PartKind::Basic,
            design::templates::PartKind::WithDoors => PartKind::WithDoors,
            design::templates::PartKind::Corner => PartKind::Corner,
            design::templates::PartKind::Countertop => PartKind::Countertop,
        };
        self.width = t.width;
        self.corner_width_z = t.corner_width_z;
        self.height = t.height;
        self.depth = t.depth;
        self.plinth = t.plinth;
        self.door_type = match t.door_type {
            design::templates::DoorType::None => DoorType::None,
            design::templates::DoorType::Hinged => DoorType::Hinged,
            design::templates::DoorType::Sliding => DoorType::Sliding,
        };
        self.door_leaves = t.door_leaves;
        self.doors = t.doors;
        self.drawers = t.drawers;
        self.mount = t.mount;
        // A corner unit has one doors flag, not a door type.
        self.corner_doors = self.door_type != DoorType::None;
    }

    fn choose_source(&mut self) {
        let dialog = rfd::FileDialog::new()
            .add_filter(
                crate::i18n::t("CabinetCraft part"),
                &[design::PART_EXT, "dcraft"],
            )
            .add_filter(
                crate::i18n::t("CabinetCraft project"),
                &[design::PROJECT_EXT],
            );
        if let Some(p) = dialog.pick_file() {
            self.source = p.display().to_string();
            if self.name == "Base 600" {
                self.name = p
                    .file_stem()
                    .map(|s| s.to_string_lossy().into_owned())
                    .unwrap_or_else(|| "Base 600".into());
            }
        }
    }

    fn save_path(&self) -> Option<PathBuf> {
        let kind = self.kind?;
        rfd::FileDialog::new()
            .add_filter(
                crate::i18n::t(format!("CabinetCraft {}", kind.ext())),
                &[kind.ext()],
            )
            .set_file_name(format!(
                "{}.{}",
                self.name.trim().replace(['/', '\\'], "-"),
                kind.ext()
            ))
            .save_file()
    }

    fn create(&mut self) -> Result<Option<Outcome>, String> {
        let Some(kind) = self.kind else {
            return Err("choose a document type".into());
        };
        if self.name.trim().is_empty() {
            return Err("the name cannot be empty".into());
        }
        let Some(mut path) = self.save_path() else {
            return Ok(None);
        };
        path.set_extension(kind.ext());
        match kind {
            Kind::Part => self.create_part(&path)?,
            Kind::Project => self.create_project(&path)?,
            Kind::Drawing => self.create_drawing(&path)?,
            Kind::Render => self.create_render(&path)?,
        }
        Ok(Some(Outcome::Created(kind, path)))
    }

    /// Loads the library once. Nothing is chosen for the user: a material comes from the dropdown
    /// or from the explicit "New material…" form, and creating without one fails.
    fn ensure_materials(&mut self) {
        if self.materials_loaded {
            return;
        }
        self.materials = load_materials();
        self.materials_loaded = true;
    }

    /// Loads the method library once and preselects its default for the new furniture.
    fn ensure_methods(&mut self) {
        if self.methods_loaded {
            return;
        }
        self.methods = design::methods::load()
            .into_iter()
            .map(|m| m.name)
            .collect();
        self.method = design::methods::default_name();
        self.methods_loaded = true;
    }

    fn create_part(&self, path: &Path) -> Result<(), String> {
        if self.width < 100.0 || self.height < 100.0 || self.depth < 50.0 {
            return Err("width and height must be at least 100 mm, depth at least 50 mm".into());
        }
        if self.material.trim().is_empty() {
            return Err("choose a material".into());
        }
        if self.new_material
            && (self.thickness <= 0.0 || self.sheet.0 <= 0.0 || self.sheet.1 <= 0.0)
        {
            return Err("the new material needs a positive thickness and sheet size".into());
        }
        let mut s = Session::new(Project::new(self.name.trim()));
        if self.new_material {
            s.execute(
                "material.add",
                &json!({
                    "name": self.material.trim(),
                    "thickness": self.thickness,
                    "sheet": [self.sheet.0, self.sheet.1],
                }),
            )?;
        } else {
            s.execute("material.use", &json!({ "name": self.material.trim() }))?;
        }
        match self.part_kind {
            PartKind::Countertop => {
                s.execute(
                    "countertop.add",
                    &json!({
                        "material": self.material.trim(),
                        "length": self.width,
                        "depth": self.depth,
                        "name": self.name.trim(),
                        "position": [0.0, 0.0, 0.0],
                    }),
                )?;
            }
            PartKind::Corner => {
                let mut corner = json!({
                    "width_x": self.width,
                    "width_z": self.corner_width_z,
                    "height": self.height,
                    "depth": self.depth,
                    "material": self.material.trim(),
                    "name": self.name.trim(),
                    "plinth": self.plinth,
                    "doors": self.corner_doors,
                    "position": [0.0, 0.0, 0.0],
                });
                if self.back {
                    corner["back"] = json!(self.material.trim());
                }
                corner["method"] = match &self.method {
                    Some(name) => json!(name),
                    None => json!(null),
                };
                design::methods::fill_default("corner.add", &mut corner);
                s.execute("corner.add", &corner)?;
            }
            PartKind::Basic | PartKind::WithDoors => {
                let mut cabinet = json!({
                    "width": self.width,
                    "height": self.height,
                    "depth": self.depth,
                    "material": self.material.trim(),
                    "name": self.name.trim(),
                    "doors": if self.part_kind == PartKind::WithDoors && self.door_type == DoorType::Hinged { self.doors } else { 0 },
                    "style": if self.part_kind == PartKind::WithDoors && self.door_type == DoorType::Hinged { self.door_style.as_str() } else { "flat" },
                    "handle": if self.part_kind == PartKind::WithDoors && self.door_type == DoorType::Hinged { self.handle.as_str() } else { "none" },
                    "door_type": if self.part_kind == PartKind::WithDoors {
                        match self.door_type { DoorType::None => "none", DoorType::Hinged => "hinged", DoorType::Sliding => "sliding" }
                    } else {
                        "none"
                    },
                    "leaves": self.door_leaves,
                    "plinth": self.plinth,
                    "mount": self.mount.as_str(),
                    "position": [0.0, 0.0, 0.0],
                });
                // Hardware the mount assumes, so the new cabinet validates without another edit.
                let mount = design::templates::mount_fields(self.mount);
                if let (Some(cabinet), Some(fields)) = (cabinet.as_object_mut(), mount.as_object())
                {
                    for (key, value) in fields {
                        cabinet.insert(key.clone(), value.clone());
                    }
                }
                if self.back {
                    cabinet["back"] = json!(self.material.trim());
                }
                if self.drawers > 0 {
                    let heights = if self.part_kind == PartKind::WithDoors
                        && self.door_type == DoorType::Hinged
                        && self.doors > 0
                    {
                        vec![
                            ((self.height * 0.4) / self.drawers as f64)
                                .floor()
                                .max(100.0);
                            self.drawers as usize
                        ]
                    } else {
                        vec![0.0; self.drawers as usize]
                    };
                    cabinet["drawers"] = json!(heights);
                }
                cabinet["method"] = match &self.method {
                    Some(name) => json!(name),
                    None => json!(null),
                };
                design::methods::fill_default("cabinet.add", &mut cabinet);
                s.execute("cabinet.add", &cabinet)?;
            }
        }
        s.project.ensure_uid();
        cabinetcraft_core::write(path, s.project.save())
            .map_err(|e| format!("{}: {e}", path.display()))
    }

    fn create_project(&self, path: &Path) -> Result<(), String> {
        let mut a = Assembly::new(self.name.trim(), self.client.trim());
        a.notes = self.notes.clone();
        cabinetcraft_core::write(path, a.save()).map_err(|e| format!("{}: {e}", path.display()))
    }

    fn source_path(&self) -> Result<PathBuf, String> {
        let p = PathBuf::from(self.source.trim());
        if self.source.trim().is_empty() {
            return Err("choose a source part or project".into());
        }
        if !p.is_file() {
            return Err(format!("source not found: {}", p.display()));
        }
        Ok(p)
    }

    fn create_drawing(&self, path: &Path) -> Result<(), String> {
        let source = self.source_path()?;
        let mut d = Drawing::new(self.name.trim(), &source.to_string_lossy());
        d.client = self.client.clone();
        let sheet = {
            let id = cabinetcraft_core::drawing_doc::execute(
                &mut d,
                "sheet.add",
                &json!({"title": self.name.trim(), "scale": "1:10"}),
            )?;
            id["id"].as_u64().unwrap_or(1) as u32
        };
        cabinetcraft_core::drawing_doc::execute(
            &mut d,
            "view.add",
            &json!({"sheet": sheet, "kind": "front", "label": "Front"}),
        )?;
        cabinetcraft_core::write(path, d.save()).map_err(|e| format!("{}: {e}", path.display()))
    }

    fn create_render(&self, path: &Path) -> Result<(), String> {
        let source = self.source_path()?;
        let r = RenderDoc::new(self.name.trim(), &source.to_string_lossy());
        cabinetcraft_core::write(path, r.save()).map_err(|e| format!("{}: {e}", path.display()))
    }

    fn ensure_icons(&mut self, ctx: &egui::Context) {
        if self.icons.is_some() {
            return;
        }
        let sources: [&[u8]; 4] = [
            include_bytes!("../assets/icons/part.png"),
            include_bytes!("../assets/icons/project.png"),
            include_bytes!("../assets/icons/drawing.png"),
            include_bytes!("../assets/icons/render.png"),
        ];
        let icons = sources
            .iter()
            .enumerate()
            .map(|(i, bytes)| {
                crate::decode_png(bytes).map(|img| {
                    ctx.load_texture(
                        format!("new-doc-icon-{i}"),
                        img,
                        egui::TextureOptions::LINEAR,
                    )
                })
            })
            .collect();
        self.icons = Some(icons);
    }

    fn body(&mut self, ui: &mut egui::Ui) -> Option<Outcome> {
        ui.set_width(760.0);
        let ctx = ui.ctx().clone();
        self.ensure_icons(&ctx);
        ui.heading(crate::i18n::t("New"));
        ui.add_space(4.0);
        let mut outcome = None;
        match self.step {
            Step::Choose => {
                ui.label(crate::i18n::t("What do you want to create?"));
                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    for kind in [Kind::Part, Kind::Project, Kind::Drawing, Kind::Render] {
                        let icon = self
                            .icons
                            .as_ref()
                            .and_then(|v| v.get(kind.index()))
                            .and_then(Option::as_ref);
                        if card(ui, kind, self.kind == Some(kind), icon).clicked() {
                            self.select(kind);
                        }
                    }
                });
                ui.add_space(8.0);
                if let Some(k) = self.kind {
                    ui.label(RichText::new(crate::i18n::t(k.description())).weak());
                }
                if let Some(e) = &self.error {
                    ui.colored_label(Color32::from_rgb(230, 100, 100), e);
                }
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.button(crate::i18n::t("Next")).clicked() {
                            self.next();
                        }
                        if ui.button(crate::i18n::t("Cancel")).clicked() {
                            outcome = Some(Outcome::Cancelled);
                        }
                        if ui.button(crate::i18n::t("Advanced…")).clicked() {
                            self.select(Kind::Part);
                            self.step = Step::Parameters;
                        }
                    });
                });
            }
            Step::Parameters => {
                let kind = self.kind.unwrap_or(Kind::Part);
                ui.label(RichText::new(crate::i18n::t("Parameters")).strong());
                ui.add_space(6.0);
                egui::Grid::new("new_doc_fields")
                    .num_columns(2)
                    .spacing([12.0, 6.0])
                    .show(ui, |ui| {
                        let label = ui.label(crate::i18n::t("Name"));
                        ui.text_edit_singleline(&mut self.name)
                            .labelled_by(label.id);
                        ui.end_row();
                        match kind {
                            Kind::Part => {
                                self.ensure_materials();
                                let label = ui.label(crate::i18n::t("Template"));
                                let templates = design::templates::all();
                                let selected = self
                                    .template
                                    .checked_sub(1)
                                    .and_then(|i| templates.get(i))
                                    .map_or_else(
                                        || crate::i18n::t("Custom"),
                                        |t| crate::i18n::t(t.name),
                                    );
                                let resp = egui::ComboBox::from_id_salt("new_doc_template")
                                    .selected_text(selected)
                                    .show_ui(ui, |ui| {
                                        if ui
                                            .selectable_label(
                                                self.template == 0,
                                                crate::i18n::t("Custom"),
                                            )
                                            .clicked()
                                        {
                                            self.template = 0;
                                        }
                                        for (i, t) in templates.iter().enumerate() {
                                            if ui
                                                .selectable_label(
                                                    self.template == i + 1,
                                                    crate::i18n::t(t.name),
                                                )
                                                .clicked()
                                            {
                                                self.template = i + 1;
                                                self.apply_template(t);
                                            }
                                        }
                                    });
                                resp.response.labelled_by(label.id);
                                ui.end_row();
                                let label = ui.label(crate::i18n::t("Furniture type"));
                                let resp = egui::ComboBox::from_id_salt("new_doc_part_kind")
                                    .selected_text(crate::i18n::t(self.part_kind.label()))
                                    .show_ui(ui, |ui| {
                                        for kind in [
                                            PartKind::Basic,
                                            PartKind::WithDoors,
                                            PartKind::Corner,
                                            PartKind::Countertop,
                                        ] {
                                            ui.selectable_value(
                                                &mut self.part_kind,
                                                kind,
                                                crate::i18n::t(kind.label()),
                                            );
                                        }
                                    });
                                resp.response.labelled_by(label.id);
                                ui.end_row();
                                match self.part_kind {
                                    PartKind::Basic | PartKind::WithDoors => {
                                        for (label, value) in [
                                            ("Width", &mut self.width),
                                            ("Height", &mut self.height),
                                            ("Depth", &mut self.depth),
                                        ] {
                                            let name = ui.label(crate::i18n::t(label));
                                            ui.add(
                                                egui::DragValue::new(value)
                                                    .speed(1.0)
                                                    .suffix(" mm"),
                                            )
                                            .labelled_by(name.id);
                                            ui.end_row();
                                        }
                                    }
                                    PartKind::Corner => {
                                        for (label, value) in [
                                            ("Width X", &mut self.width),
                                            ("Width Z", &mut self.corner_width_z),
                                            ("Height", &mut self.height),
                                            ("Depth", &mut self.depth),
                                        ] {
                                            let name = ui.label(crate::i18n::t(label));
                                            ui.add(
                                                egui::DragValue::new(value)
                                                    .speed(1.0)
                                                    .suffix(" mm"),
                                            )
                                            .labelled_by(name.id);
                                            ui.end_row();
                                        }
                                    }
                                    PartKind::Countertop => {
                                        for (label, value) in [
                                            ("Length", &mut self.width),
                                            ("Depth", &mut self.depth),
                                        ] {
                                            let name = ui.label(crate::i18n::t(label));
                                            ui.add(
                                                egui::DragValue::new(value)
                                                    .speed(1.0)
                                                    .suffix(" mm"),
                                            )
                                            .labelled_by(name.id);
                                            ui.end_row();
                                        }
                                    }
                                }
                                if matches!(
                                    self.part_kind,
                                    PartKind::Basic | PartKind::WithDoors | PartKind::Corner
                                ) {
                                    self.ensure_methods();
                                    let label = ui
                                        .label(crate::i18n::t("Method"))
                                        .on_hover_text(crate::i18n::t(
                                            "Manufacturing method: panel priority, drawer rules and gola profile",
                                        ));
                                    let methods = self.methods.clone();
                                    let selected =
                                        self.method.clone().unwrap_or_else(|| "—".to_string());
                                    let resp = egui::ComboBox::from_id_salt("new_doc_method")
                                        .selected_text(selected)
                                        .show_ui(ui, |ui| {
                                            ui.selectable_value(&mut self.method, None, "—");
                                            for name in &methods {
                                                ui.selectable_value(
                                                    &mut self.method,
                                                    Some(name.clone()),
                                                    name,
                                                );
                                            }
                                        });
                                    resp.response.labelled_by(label.id);
                                    ui.end_row();
                                }
                                let label = ui.label(crate::i18n::t("Material"));
                                ui.horizontal(|ui| {
                                    if self.materials.is_empty() {
                                        ui.weak(crate::i18n::t("No materials in the library"));
                                    } else {
                                        let materials = self.materials.clone();
                                        let selected = if self.new_material {
                                            if self.material.trim().is_empty() {
                                                crate::i18n::t("New material…")
                                            } else {
                                                material_label(self.material.trim(), self.thickness)
                                            }
                                        } else if self.material.is_empty() {
                                            crate::i18n::t("Choose…")
                                        } else {
                                            material_label(&self.material, self.thickness)
                                        };
                                        let resp = egui::ComboBox::from_id_salt("new_doc_material")
                                            .selected_text(selected)
                                            .show_ui(ui, |ui| {
                                                for m in &materials {
                                                    let row = material_label(&m.name, m.thickness);
                                                    if ui
                                                        .selectable_label(
                                                            self.material == m.name
                                                                && !self.new_material,
                                                            row,
                                                        )
                                                        .clicked()
                                                    {
                                                        self.material = m.name.clone();
                                                        self.thickness = m.thickness;
                                                        self.new_material = false;
                                                    }
                                                }
                                            });
                                        resp.response.labelled_by(label.id);
                                    }
                                    if ui.button(crate::i18n::t("New material…")).clicked() {
                                        self.new_material = true;
                                        // The form is for a board that is not in the library: do not offer a library name as the new one.
                                        if self.material.trim().is_empty()
                                            || self
                                                .materials
                                                .iter()
                                                .any(|m| m.name == self.material)
                                        {
                                            self.material.clear();
                                        }
                                    }
                                });
                                ui.end_row();
                                if self.new_material {
                                    let label = ui.label(crate::i18n::t("New material name"));
                                    ui.text_edit_singleline(&mut self.material)
                                        .labelled_by(label.id);
                                    ui.end_row();
                                    let label = ui.label(crate::i18n::t("Thickness"));
                                    ui.add(
                                        egui::DragValue::new(&mut self.thickness)
                                            .speed(0.5)
                                            .suffix(" mm"),
                                    )
                                    .labelled_by(label.id);
                                    ui.end_row();
                                    let label = ui.label(crate::i18n::t("Sheet"));
                                    ui.horizontal(|ui| {
                                        ui.add(
                                            egui::DragValue::new(&mut self.sheet.0)
                                                .speed(10.0)
                                                .suffix(" mm"),
                                        )
                                        .labelled_by(label.id);
                                        ui.label("×");
                                        ui.add(
                                            egui::DragValue::new(&mut self.sheet.1)
                                                .speed(10.0)
                                                .suffix(" mm"),
                                        )
                                        .labelled_by(label.id);
                                    });
                                    ui.end_row();
                                }
                                if self.part_kind == PartKind::WithDoors {
                                    let label = ui.label(crate::i18n::t("Door type"));
                                    let resp = egui::ComboBox::from_id_salt("new_doc_door_type")
                                        .selected_text(crate::i18n::t(self.door_type.label()))
                                        .show_ui(ui, |ui| {
                                            for kind in [
                                                DoorType::None,
                                                DoorType::Hinged,
                                                DoorType::Sliding,
                                            ] {
                                                ui.selectable_value(
                                                    &mut self.door_type,
                                                    kind,
                                                    crate::i18n::t(kind.label()),
                                                );
                                            }
                                        });
                                    resp.response.labelled_by(label.id);
                                    ui.end_row();
                                    if self.door_type == DoorType::Hinged {
                                        let label = ui.label(crate::i18n::t("Doors"));
                                        stepper(ui, &mut self.doors, 0, 4).labelled_by(label.id);
                                        ui.end_row();
                                        let label = ui.label(crate::i18n::t("Door style"));
                                        let resp =
                                            egui::ComboBox::from_id_salt("new_doc_door_style")
                                                .selected_text(crate::i18n::t(
                                                    crate::editors::door_style_label(
                                                        self.door_style,
                                                    ),
                                                ))
                                                .show_ui(ui, |ui| {
                                                    for style in design::DoorStyle::ALL {
                                                        ui.selectable_value(
                                                            &mut self.door_style,
                                                            style,
                                                            crate::i18n::t(
                                                                crate::editors::door_style_label(
                                                                    style,
                                                                ),
                                                            ),
                                                        );
                                                    }
                                                });
                                        resp.response.labelled_by(label.id);
                                        ui.end_row();
                                        let label = ui.label(crate::i18n::t("Handle"));
                                        let resp = egui::ComboBox::from_id_salt("new_doc_handle")
                                            .selected_text(crate::i18n::t(
                                                crate::editors::handle_label(self.handle),
                                            ))
                                            .show_ui(ui, |ui| {
                                                for kind in design::HandleKind::ALL {
                                                    ui.selectable_value(
                                                        &mut self.handle,
                                                        kind,
                                                        crate::i18n::t(
                                                            crate::editors::handle_label(kind),
                                                        ),
                                                    );
                                                }
                                            });
                                        resp.response.labelled_by(label.id);
                                        ui.end_row();
                                    } else if self.door_type == DoorType::Sliding {
                                        let label = ui.label(crate::i18n::t("Leaves"));
                                        stepper(ui, &mut self.door_leaves, 2, 3)
                                            .labelled_by(label.id);
                                        ui.end_row();
                                    }
                                } else if self.part_kind == PartKind::Corner {
                                    ui.label(crate::i18n::t("Doors"));
                                    ui.checkbox(
                                        &mut self.corner_doors,
                                        crate::i18n::t("with doors"),
                                    );
                                    ui.end_row();
                                }
                                if matches!(self.part_kind, PartKind::Basic | PartKind::WithDoors) {
                                    let label = ui.label(crate::i18n::t("Drawers"));
                                    stepper(ui, &mut self.drawers, 0, 6).labelled_by(label.id);
                                    ui.end_row();
                                }
                                if self.part_kind != PartKind::Countertop {
                                    let label = ui.label(crate::i18n::t("Plinth"));
                                    ui.add(
                                        egui::DragValue::new(&mut self.plinth)
                                            .speed(1.0)
                                            .suffix(" mm"),
                                    )
                                    .labelled_by(label.id);
                                    ui.end_row();
                                    ui.label(crate::i18n::t("Back panel"));
                                    ui.checkbox(&mut self.back, crate::i18n::t("with back"));
                                    ui.end_row();
                                }
                                if matches!(self.part_kind, PartKind::Basic | PartKind::WithDoors) {
                                    let label = ui.label(crate::i18n::t("Mounting"));
                                    let resp = egui::ComboBox::from_id_salt("new_doc_mount")
                                        .selected_text(crate::i18n::t(crate::editors::mount_label(
                                            self.mount,
                                        )))
                                        .show_ui(ui, |ui| {
                                            for kind in MountKind::ALL {
                                                ui.selectable_value(
                                                    &mut self.mount,
                                                    kind,
                                                    crate::i18n::t(crate::editors::mount_label(
                                                        kind,
                                                    )),
                                                );
                                            }
                                        });
                                    resp.response.labelled_by(label.id);
                                    ui.end_row();
                                }
                            }
                            Kind::Project => {
                                let label = ui.label(crate::i18n::t("Client"));
                                ui.text_edit_singleline(&mut self.client)
                                    .labelled_by(label.id);
                                ui.end_row();
                                let label = ui.label(crate::i18n::t("Notes"));
                                ui.text_edit_singleline(&mut self.notes)
                                    .labelled_by(label.id);
                                ui.end_row();
                            }
                            Kind::Drawing | Kind::Render => {
                                let label = ui.label(crate::i18n::t("Source (.cabprt or .cabprj)"));
                                ui.horizontal(|ui| {
                                    ui.text_edit_singleline(&mut self.source)
                                        .labelled_by(label.id);
                                    if ui.button(crate::i18n::t("Browse…")).clicked() {
                                        self.choose_source();
                                    }
                                });
                                ui.end_row();
                                let label = ui.label(crate::i18n::t("Client"));
                                ui.text_edit_singleline(&mut self.client)
                                    .labelled_by(label.id);
                                ui.end_row();
                            }
                        }
                    });
                if let Some(e) = &self.error {
                    ui.colored_label(Color32::from_rgb(230, 100, 100), e);
                }
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.button(crate::i18n::t("Create")).clicked() {
                            match self.create() {
                                Ok(Some(o)) => outcome = Some(o),
                                Ok(None) => {}
                                Err(e) => self.error = Some(e),
                            }
                        }
                        if ui.button(crate::i18n::t("Back")).clicked() {
                            self.step = Step::Choose;
                            self.error = None;
                        }
                        if ui.button(crate::i18n::t("Cancel")).clicked() {
                            outcome = Some(Outcome::Cancelled);
                        }
                    });
                });
            }
        }
        outcome
    }
}

/// Shows the modal; returns the created document (to open) or a cancellation.
pub fn show(ctx: &egui::Context, state: &mut State) -> Option<Outcome> {
    let response =
        egui::Modal::new(egui::Id::new("new_document_modal")).show(ctx, |ui| state.body(ui));
    let close = response.should_close();
    let mut outcome = response.inner;
    if close {
        outcome = Some(Outcome::Cancelled);
    }
    outcome
}

/// A library material row and the selected label: the name and its thickness.
fn material_label(name: &str, thickness: f64) -> String {
    format!("{name} - {thickness} mm")
}

/// Compact minus, number, plus: one click changes the value by one, the ends disable at the
/// limits, and the number still takes typing and scrolling.
fn stepper(ui: &mut egui::Ui, value: &mut u32, min: u32, max: u32) -> egui::Response {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        let button = Vec2::new(22.0, 20.0);
        if ui
            .add_enabled(*value > min, egui::Button::new("−").min_size(button))
            .clicked()
        {
            *value = (*value).saturating_sub(1).max(min);
        }
        let field = ui.add_sized(
            [36.0, 20.0],
            egui::DragValue::new(value).range(min..=max).speed(0.2),
        );
        if ui
            .add_enabled(*value < max, egui::Button::new("+").min_size(button))
            .clicked()
        {
            *value = (*value + 1).min(max);
        }
        field
    })
    .inner
}

/// One of the four large choices, with a small drawn icon.
fn card(
    ui: &mut egui::Ui,
    kind: Kind,
    selected: bool,
    icon: Option<&egui::TextureHandle>,
) -> egui::Response {
    let size = Vec2::new(178.0, 196.0);
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    let response = ui.interact(
        rect,
        ui.id().with(("new_doc_card", kind as u8)),
        Sense::click(),
    );
    let hovered = response.hovered();
    let t = crate::theme::current();
    let fill = if selected {
        t.tab_active()
    } else if hovered {
        t.control_hover()
    } else {
        t.panel()
    };
    let border = if selected { t.accent() } else { t.border() };
    ui.painter().rect(
        rect,
        6.0,
        fill,
        Stroke::new(1.0, border),
        egui::StrokeKind::Inside,
    );
    let icon_rect = Rect::from_center_size(
        Pos2::new(rect.center().x, rect.top() + 58.0),
        Vec2::splat(78.0),
    );
    if let Some(texture) = icon {
        ui.painter().image(
            texture.id(),
            icon_rect,
            Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
            Color32::WHITE,
        );
    } else {
        draw_icon(ui.painter(), kind, icon_rect, selected || hovered);
    }
    let title_pos = Pos2::new(rect.center().x, rect.bottom() - 58.0);
    ui.painter().text(
        title_pos,
        Align2::CENTER_CENTER,
        crate::i18n::t(kind.title()),
        FontId::proportional(17.0),
        t.text(),
    );
    let desc = Rect::from_min_max(
        Pos2::new(rect.left() + 8.0, rect.bottom() - 42.0),
        Pos2::new(rect.right() - 8.0, rect.bottom() - 8.0),
    );
    ui.put(
        desc,
        egui::Label::new(
            RichText::new(crate::i18n::t(kind.description()))
                .size(11.0)
                .color(t.text_dim()),
        )
        .wrap(),
    );
    response
}

fn draw_icon(p: &egui::Painter, kind: Kind, r: Rect, active: bool) {
    let accent = if active {
        crate::theme::current().accent()
    } else {
        Color32::from_rgb(235, 200, 110)
    };
    let line = Stroke::new(1.6, accent);
    let face = Color32::from_rgb(120, 150, 190);
    let top = Color32::from_rgb(175, 195, 220);
    let side = Color32::from_rgb(90, 115, 155);
    match kind {
        Kind::Part => {
            let front = Rect::from_min_max(
                Pos2::new(r.left() + 16.0, r.top() + 24.0),
                Pos2::new(r.right() - 18.0, r.bottom() - 8.0),
            );
            p.rect_filled(front, 0.0, face);
            p.add(egui::Shape::convex_polygon(
                vec![
                    front.left_top(),
                    front.left_top() + Vec2::new(14.0, -14.0),
                    front.right_top() + Vec2::new(14.0, -14.0),
                    front.right_top(),
                ],
                top,
                Stroke::NONE,
            ));
            p.add(egui::Shape::convex_polygon(
                vec![
                    front.right_top(),
                    front.right_top() + Vec2::new(14.0, -14.0),
                    front.right_bottom() + Vec2::new(14.0, -14.0),
                    front.right_bottom(),
                ],
                side,
                Stroke::NONE,
            ));
            p.rect_stroke(front, 0.0, line, egui::StrokeKind::Inside);
            // Door split, drawer line and plinth.
            let dark = Color32::from_rgb(55, 70, 95);
            p.line_segment(
                [
                    Pos2::new(front.center().x, front.top() + 3.0),
                    Pos2::new(front.center().x, front.bottom() - 11.0),
                ],
                Stroke::new(1.0, dark),
            );
            p.line_segment(
                [
                    Pos2::new(front.left() + 4.0, front.bottom() - 11.0),
                    Pos2::new(front.right() - 4.0, front.bottom() - 11.0),
                ],
                Stroke::new(1.0, dark),
            );
            p.line_segment(
                [
                    Pos2::new(front.center().x - 7.0, front.top() + 15.0),
                    Pos2::new(front.center().x - 7.0, front.top() + 27.0),
                ],
                Stroke::new(2.0, accent),
            );
            p.line_segment(
                [
                    Pos2::new(front.center().x + 7.0, front.top() + 15.0),
                    Pos2::new(front.center().x + 7.0, front.top() + 27.0),
                ],
                Stroke::new(2.0, accent),
            );
            p.rect_filled(
                Rect::from_min_max(
                    Pos2::new(front.left(), front.bottom() - 6.0),
                    Pos2::new(front.right(), front.bottom()),
                ),
                0.0,
                dark,
            );
        }
        Kind::Project => {
            for (i, dx) in [0.0, 18.0, 36.0].into_iter().enumerate() {
                let b = Rect::from_min_max(
                    Pos2::new(r.left() + 8.0 + dx, r.bottom() - 20.0 - i as f32 * 18.0),
                    Pos2::new(r.left() + 36.0 + dx, r.bottom() - 6.0 - i as f32 * 18.0),
                );
                p.rect_filled(b, 0.0, if i == 1 { top } else { face });
                p.rect_stroke(b, 0.0, line, egui::StrokeKind::Inside);
                p.line_segment(
                    [
                        Pos2::new(b.center().x, b.top() + 2.0),
                        Pos2::new(b.center().x, b.bottom() - 2.0),
                    ],
                    Stroke::new(0.8, Color32::from_rgb(55, 70, 95)),
                );
                p.circle_filled(
                    Pos2::new(
                        b.center().x + if i == 0 { 5.0 } else { -5.0 },
                        b.center().y + 3.0,
                    ),
                    1.2,
                    accent,
                );
            }
        }
        Kind::Drawing => {
            let sheet = Rect::from_min_max(
                Pos2::new(r.left() + 10.0, r.top() + 4.0),
                Pos2::new(r.right() - 10.0, r.bottom() - 4.0),
            );
            p.rect_filled(sheet, 0.0, Color32::from_gray(225));
            p.rect_stroke(sheet, 0.0, line, egui::StrokeKind::Inside);
            for k in 0..3 {
                let y = sheet.top() + 12.0 + k as f32 * 11.0;
                p.line_segment(
                    [
                        Pos2::new(sheet.left() + 8.0, y),
                        Pos2::new(sheet.right() - 14.0, y),
                    ],
                    Stroke::new(1.2, Color32::from_gray(90)),
                );
            }
            let block = Rect::from_min_max(
                Pos2::new(sheet.right() - 34.0, sheet.bottom() - 22.0),
                Pos2::new(sheet.right() - 4.0, sheet.bottom() - 4.0),
            );
            p.rect_stroke(
                block,
                0.0,
                Stroke::new(1.0, Color32::from_gray(90)),
                egui::StrokeKind::Inside,
            );
            let dim_y = sheet.top() + 38.0;
            p.line_segment(
                [
                    Pos2::new(sheet.left() + 8.0, dim_y),
                    Pos2::new(sheet.right() - 8.0, dim_y),
                ],
                Stroke::new(0.8, accent),
            );
            for x in [sheet.left() + 8.0, sheet.right() - 8.0] {
                p.line_segment(
                    [Pos2::new(x, dim_y - 2.5), Pos2::new(x, dim_y + 2.5)],
                    Stroke::new(0.8, accent),
                );
            }
        }
        Kind::Render => {
            let c = Pos2::new(r.center().x, r.top() + 24.0);
            p.circle_filled(c, 11.0, Color32::from_rgb(245, 200, 90));
            for k in 0..8 {
                let a = std::f32::consts::TAU * k as f32 / 8.0;
                let d = Vec2::new(a.cos(), a.sin());
                p.line_segment(
                    [c + d * 15.0, c + d * 22.0],
                    Stroke::new(1.4, Color32::from_rgb(245, 200, 90)),
                );
            }
            let ground = Rect::from_min_max(
                Pos2::new(r.left() + 8.0, r.bottom() - 18.0),
                Pos2::new(r.right() - 8.0, r.bottom() - 6.0),
            );
            p.rect_filled(ground, 0.0, Color32::from_rgb(120, 135, 120));
            p.line_segment(
                [ground.left_top(), ground.right_top()],
                Stroke::new(1.2, Color32::from_gray(200)),
            );
            let cube = Rect::from_min_max(
                Pos2::new(r.left() + 26.0, r.bottom() - 46.0),
                Pos2::new(r.center().x + 2.0, r.bottom() - 16.0),
            );
            p.rect_filled(cube, 0.0, face);
            p.add(egui::Shape::convex_polygon(
                vec![
                    cube.left_top(),
                    cube.left_top() + Vec2::new(10.0, -10.0),
                    cube.right_top() + Vec2::new(10.0, -10.0),
                    cube.right_top(),
                ],
                top,
                Stroke::NONE,
            ));
            p.add(egui::Shape::convex_polygon(
                vec![
                    cube.right_top(),
                    cube.right_top() + Vec2::new(10.0, -10.0),
                    cube.right_bottom() + Vec2::new(10.0, -10.0),
                    cube.right_bottom(),
                ],
                side,
                Stroke::NONE,
            ));
            p.rect_stroke(cube, 0.0, line, egui::StrokeKind::Inside);
            p.add(egui::Shape::convex_polygon(
                vec![
                    Pos2::new(cube.right() + 2.0, cube.bottom()),
                    Pos2::new(cube.right() + 16.0, cube.bottom() - 8.0),
                    Pos2::new(cube.right() + 30.0, cube.bottom()),
                    Pos2::new(cube.right() + 14.0, cube.bottom() + 4.0),
                ],
                Color32::from_black_alpha(80),
                Stroke::NONE,
            ));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("cabinetcraft-newdoc-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn creating_needs_a_material_from_the_library() {
        let mut s = State {
            kind: Some(Kind::Part),
            ..State::default()
        };
        s.ensure_materials();
        assert!(
            s.material.is_empty(),
            "the wizard must not pick a material for the user"
        );
        assert!(!s.new_material, "the new-material form is explicit");
        let dir = scratch("no-material");
        let path = dir.join("base.cabprt");
        let err = s.create_part(&path).unwrap_err();
        assert!(err.contains("material"), "{err}");
        assert!(!path.exists());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_material_row_shows_name_and_thickness() {
        assert_eq!(material_label("Board 18", 18.0), "Board 18 - 18 mm");
    }

    #[test]
    fn creates_a_parametric_cabinet() {
        let dir = scratch("part");
        let path = dir.join("base.cabprt");
        let s = State {
            kind: Some(Kind::Part),
            part_kind: PartKind::WithDoors,
            name: "Base 600".into(),
            width: 500.0,
            material: "Board 18".into(),
            new_material: true,
            door_type: DoorType::Hinged,
            doors: 1,
            drawers: 1,
            ..State::default()
        };
        s.create_part(&path).unwrap();
        let p = Project::load(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(p.cabinets[0].width, 500.0);
        assert_eq!(p.cabinets[0].doors, 1);
        assert!(p.cabinets[0].drawers[0] > 0.0);
        assert!(p.materials.iter().any(|m| m.name == "Board 18"));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_library_material_keeps_its_thickness() {
        let mut lib = Session::new(Project::new("Library"));
        let name = "Library 22 (new document test)";
        lib.execute(
            "material.library_add",
            &json!({"name": name, "thickness": 22.0, "sheet": [2800, 2070]}),
        )
        .unwrap();
        let expected = load_materials()
            .into_iter()
            .find(|m| m.name == name)
            .unwrap();
        let dir = scratch("library-material");
        let path = dir.join("base.cabprt");
        let s = State {
            kind: Some(Kind::Part),
            material: name.into(),
            new_material: false,
            ..State::default()
        };
        s.create_part(&path).unwrap();
        let p = Project::load(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(p.materials.len(), 1);
        assert_eq!(p.materials[0].thickness, 22.0);
        assert_eq!(
            p.materials[0], expected,
            "material.use copies the library entry unchanged"
        );
        lib.execute("material.library_remove", &json!({"name": name}))
            .unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn no_door_type_creates_no_fronts() {
        let dir = scratch("no-doors");
        let path = dir.join("open.cabprt");
        let s = State {
            kind: Some(Kind::Part),
            material: "Board 18".into(),
            new_material: true,
            door_type: DoorType::None,
            doors: 3,
            ..State::default()
        };
        s.create_part(&path).unwrap();
        let p = Project::load(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(p.cabinets[0].doors, 0);
        assert!(p.sliding.is_empty());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn creates_a_sliding_front_instead_of_hinged_doors() {
        let dir = scratch("sliding");
        let path = dir.join("sliding.cabprt");
        let s = State {
            kind: Some(Kind::Part),
            part_kind: PartKind::WithDoors,
            material: "Board 18".into(),
            new_material: true,
            door_type: DoorType::Sliding,
            door_leaves: 2,
            ..State::default()
        };
        s.create_part(&path).unwrap();
        let p = Project::load(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(p.cabinets[0].doors, 0);
        assert_eq!(p.sliding.len(), 1);
        assert_eq!(p.sliding[0].n, 2);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn creates_corner_and_countertop_parts() {
        let dir = scratch("types");
        let corner = State {
            kind: Some(Kind::Part),
            part_kind: PartKind::Corner,
            material: "Board 18".into(),
            new_material: true,
            width: 900.0,
            corner_width_z: 900.0,
            ..State::default()
        };
        let path = dir.join("corner.cabprt");
        corner.create_part(&path).unwrap();
        let p = Project::load(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(p.corners.len(), 1);
        assert_eq!(p.corners[0].width_x, 900.0);

        let counter = State {
            kind: Some(Kind::Part),
            part_kind: PartKind::Countertop,
            material: "Board 18".into(),
            new_material: true,
            width: 1800.0,
            depth: 600.0,
            ..State::default()
        };
        let path = dir.join("counter.cabprt");
        counter.create_part(&path).unwrap();
        let p = Project::load(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(p.countertops.len(), 1);
        assert_eq!(p.countertops[0].length, 1800.0);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn creates_project_drawing_and_render_documents() {
        let dir = scratch("docs");
        let part = dir.join("base.cabprt");
        let mut s = State {
            kind: Some(Kind::Part),
            material: "Board 18".into(),
            new_material: true,
            ..State::default()
        };
        s.create_part(&part).unwrap();

        s.kind = Some(Kind::Project);
        s.name = "Kitchen".into();
        s.client = "García".into();
        let project = dir.join("kitchen.cabprj");
        s.create_project(&project).unwrap();
        let a = Assembly::load(&std::fs::read_to_string(&project).unwrap()).unwrap();
        assert_eq!(a.client, "García");

        s.kind = Some(Kind::Drawing);
        s.source = part.display().to_string();
        s.name = "Base drawing".into();
        let drawing = dir.join("base.cabdraw");
        s.create_drawing(&drawing).unwrap();
        let d = Drawing::load(&std::fs::read_to_string(&drawing).unwrap()).unwrap();
        assert_eq!(d.sheets.len(), 1);
        assert_eq!(d.sheets[0].views.len(), 1);

        s.kind = Some(Kind::Render);
        s.name = "Studio".into();
        let render = dir.join("studio.cabredr");
        s.create_render(&render).unwrap();
        let r = RenderDoc::load(&std::fs::read_to_string(&render).unwrap()).unwrap();
        assert_eq!(r.source, part.display().to_string());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_template_fills_the_fields_and_creates_the_part() {
        let templates = design::templates::all();
        let dir = scratch("template");
        let mut s = State {
            kind: Some(Kind::Part),
            material: "Board 18".into(),
            new_material: true,
            ..State::default()
        };

        let drawers = templates.iter().find(|t| t.id == "base_drawers").unwrap();
        s.apply_template(drawers);
        assert_eq!(s.part_kind, PartKind::Basic);
        assert_eq!(
            (s.width, s.height, s.depth, s.plinth),
            (600.0, 820.0, 560.0, 100.0)
        );
        assert_eq!(s.drawers, 3);
        assert_eq!(s.mount, MountKind::Standing);
        let path = dir.join("drawers.cabprt");
        s.create_part(&path).unwrap();
        let p = Project::load(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(p.cabinets[0].drawers.len(), 3);
        assert_eq!(p.cabinets[0].mount_kind(), MountKind::Standing);

        let high = templates.iter().find(|t| t.id == "high_cabinet").unwrap();
        s.apply_template(high);
        assert_eq!(
            (s.width, s.height, s.depth, s.plinth),
            (600.0, 720.0, 320.0, 0.0)
        );
        assert_eq!(s.mount, MountKind::HangingRail);
        let path = dir.join("high.cabprt");
        s.create_part(&path).unwrap();
        let p = Project::load(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(p.cabinets[0].mount_kind(), MountKind::HangingRail);
        assert!(
            p.cabinets[0].rail.is_some(),
            "the wizard adds the rail the mount assumes"
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
