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
    /// Hidden from the wizard for now; kept dormant with the pending drawing module.
    #[allow(dead_code)]
    Drawing,
    Render,
}

/// Document kinds offered by the wizard. Drawing is hidden while the module is disabled; its
/// variant and icon slot stay dormant so the icon indices of the visible kinds remain stable.
const VISIBLE_KINDS: [Kind; 3] = [Kind::Part, Kind::Project, Kind::Render];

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

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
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

/// Placeholder names the wizard fills in before the user chooses a real name.
pub(crate) fn is_placeholder_name(name: &str) -> bool {
    let t = name.trim();
    if t.is_empty() || matches!(t, "Kitchen" | "Base 600") {
        return true;
    }
    for prefix in ["Cabinet ", "Mueble ", "Корпус "] {
        if let Some(rest) = t.strip_prefix(prefix)
            && rest.parse::<u32>().is_ok()
        {
            return true;
        }
    }
    false
}

/// Keeps a custom wizard name; when the name is still the placeholder, takes the chosen file stem.
pub(crate) fn name_from_path(name: &str, path: &std::path::Path) -> String {
    if !is_placeholder_name(name) {
        return name.to_string();
    }
    path.file_stem()
        .and_then(|s| s.to_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| name.to_string())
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
    /// Full definitions of the library methods, so the preview shows the selected one.
    method_defs: Vec<design::Method>,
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
            method_defs: Vec::new(),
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

    /// Picks a template from the list; zero is Custom and restores the default part fields.
    fn choose_template(&mut self, index: usize) {
        if index == 0 {
            if self.template != 0 {
                self.template = 0;
                self.reset_template_fields();
            }
        } else if let Some(t) = design::templates::all().get(index - 1) {
            self.template = index;
            self.apply_template(t);
        }
    }

    /// Restores the fields a template controls to the defaults of the empty part form.
    fn reset_template_fields(&mut self) {
        let d = State::default();
        self.part_kind = d.part_kind;
        self.width = d.width;
        self.corner_width_z = d.corner_width_z;
        self.height = d.height;
        self.depth = d.depth;
        self.plinth = d.plinth;
        self.door_type = d.door_type;
        self.door_leaves = d.door_leaves;
        self.corner_doors = d.corner_doors;
        self.doors = d.doors;
        self.drawers = d.drawers;
        self.mount = d.mount;
    }

    /// Snapshot of the configuration shown by the live preview.
    fn preview(&self) -> Preview {
        let method = self
            .method
            .as_deref()
            .and_then(|name| self.method_defs.iter().find(|m| m.name == name));
        let thickness = if self.new_material {
            self.thickness
        } else {
            self.materials
                .iter()
                .find(|m| m.name == self.material)
                .map_or(self.thickness.max(1.0), |m| m.thickness)
        };
        let (
            method_name,
            priority,
            carcass_top,
            carcass_back,
            rear_rail,
            gola,
            door_mount,
            door_bottom,
            door_top,
            door_side,
        ) = match method {
            Some(m) => (
                Some(m.name.clone()),
                m.priority,
                m.carcass.top,
                m.carcass.back,
                m.carcass.rear_rail,
                m.gola,
                m.doors.mount,
                m.doors.bottom,
                m.doors.top,
                m.doors.side,
            ),
            None => (
                None,
                design::Priority::Sides,
                true,
                true,
                0.0,
                None,
                design::Mount::Overlay,
                0.0,
                0.0,
                0.0,
            ),
        };
        Preview {
            part_kind: self.part_kind,
            width: self.width,
            corner_width_z: self.corner_width_z,
            height: self.height,
            depth: self.depth,
            plinth: self.plinth,
            drawers: self.drawers,
            door_type: self.door_type,
            door_leaves: self.door_leaves,
            doors: self.doors,
            corner_doors: self.corner_doors,
            back: self.back,
            mount: self.mount,
            thickness,
            door_style: self.door_style,
            handle: self.handle,
            method_name,
            priority,
            carcass_top,
            carcass_back,
            rear_rail,
            gola,
            door_mount,
            door_bottom,
            door_top,
            door_side,
        }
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
        self.name = name_from_path(&self.name, &path);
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
        self.method_defs = design::methods::load();
        self.methods = self.method_defs.iter().map(|m| m.name.clone()).collect();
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
                    for kind in VISIBLE_KINDS {
                        let icon = self
                            .icons
                            .as_ref()
                            .and_then(|v| v.get(kind.index()))
                            .and_then(Option::as_ref);
                        let resp = card(ui, kind, self.kind == Some(kind), icon);
                        if resp.double_clicked() {
                            self.select(kind);
                            self.next();
                        } else if resp.clicked() {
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
                    });
                });
            }
            Step::Parameters => {
                let kind = self.kind.unwrap_or(Kind::Part);
                let preview = (kind == Kind::Part).then(|| self.preview());
                ui.label(RichText::new(crate::i18n::t("Parameters")).strong());
                ui.add_space(6.0);
                let mut parameters = |ui: &mut egui::Ui| {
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
                                                self.choose_template(0);
                                            }
                                            for (i, t) in templates.iter().enumerate() {
                                                if ui
                                                    .selectable_label(
                                                        self.template == i + 1,
                                                        crate::i18n::t(t.name),
                                                    )
                                                    .clicked()
                                                {
                                                    self.choose_template(i + 1);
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
                                                let name = crate::editors::field_label(ui, label);
                                                crate::expr::add(ui, value, |d| {
                                                    d.speed(1.0).suffix(" mm")
                                                })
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
                                                let name = crate::editors::field_label(ui, label);
                                                crate::expr::add(ui, value, |d| {
                                                    d.speed(1.0).suffix(" mm")
                                                })
                                                .labelled_by(name.id);
                                                ui.end_row();
                                            }
                                        }
                                        PartKind::Countertop => {
                                            for (label, value) in [
                                                ("Length", &mut self.width),
                                                ("Depth", &mut self.depth),
                                            ] {
                                                let name = crate::editors::field_label(ui, label);
                                                crate::expr::add(ui, value, |d| {
                                                    d.speed(1.0).suffix(" mm")
                                                })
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
                                                    material_label(
                                                        self.material.trim(),
                                                        self.thickness,
                                                    )
                                                }
                                            } else if self.material.is_empty() {
                                                crate::i18n::t("Choose…")
                                            } else {
                                                material_label(&self.material, self.thickness)
                                            };
                                            let resp =
                                                egui::ComboBox::from_id_salt("new_doc_material")
                                                    .selected_text(selected)
                                                    .show_ui(ui, |ui| {
                                                        for m in &materials {
                                                            let row = material_label(
                                                                &m.name,
                                                                m.thickness,
                                                            );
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
                                        let label = crate::editors::field_label(ui, "Thickness");
                                        crate::expr::add(ui, &mut self.thickness, |d| {
                                            d.speed(0.5).suffix(" mm")
                                        })
                                        .labelled_by(label.id);
                                        ui.end_row();
                                        let label = crate::editors::field_label(ui, "Sheet");
                                        ui.horizontal(|ui| {
                                            crate::expr::add(ui, &mut self.sheet.0, |d| {
                                                d.speed(10.0).suffix(" mm")
                                            })
                                            .labelled_by(label.id);
                                            ui.label("×");
                                            crate::expr::add(ui, &mut self.sheet.1, |d| {
                                                d.speed(10.0).suffix(" mm")
                                            })
                                            .labelled_by(label.id);
                                        });
                                        ui.end_row();
                                    }
                                    if self.part_kind == PartKind::WithDoors {
                                        let label = ui.label(crate::i18n::t("Door type"));
                                        let resp =
                                            egui::ComboBox::from_id_salt("new_doc_door_type")
                                                .selected_text(crate::i18n::t(
                                                    self.door_type.label(),
                                                ))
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
                                            stepper(ui, &mut self.doors, 0, 4)
                                                .labelled_by(label.id);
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
                                            let resp =
                                                egui::ComboBox::from_id_salt("new_doc_handle")
                                                    .selected_text(crate::i18n::t(
                                                        crate::editors::handle_label(self.handle),
                                                    ))
                                                    .show_ui(ui, |ui| {
                                                        for kind in design::HandleKind::ALL {
                                                            ui.selectable_value(
                                                                &mut self.handle,
                                                                kind,
                                                                crate::i18n::t(
                                                                    crate::editors::handle_label(
                                                                        kind,
                                                                    ),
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
                                    if self.part_kind != PartKind::Countertop {
                                        let label = crate::editors::field_label(ui, "Plinth");
                                        crate::expr::add(ui, &mut self.plinth, |d| {
                                            d.speed(1.0).suffix(" mm")
                                        })
                                        .labelled_by(label.id);
                                        ui.end_row();
                                        ui.label(crate::i18n::t("Back panel"));
                                        ui.checkbox(&mut self.back, crate::i18n::t("with back"));
                                        ui.end_row();
                                    }
                                    if matches!(
                                        self.part_kind,
                                        PartKind::Basic | PartKind::WithDoors
                                    ) {
                                        let label = ui.label(crate::i18n::t("Mounting"));
                                        let resp = egui::ComboBox::from_id_salt("new_doc_mount")
                                            .selected_text(crate::i18n::t(
                                                crate::editors::mount_label(self.mount),
                                            ))
                                            .show_ui(ui, |ui| {
                                                for kind in MountKind::ALL {
                                                    ui.selectable_value(
                                                        &mut self.mount,
                                                        kind,
                                                        crate::i18n::t(
                                                            crate::editors::mount_label(kind),
                                                        ),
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
                                    let label =
                                        ui.label(crate::i18n::t("Source (.cabprt or .cabprj)"));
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
                };
                if let Some(preview) = &preview {
                    ui.horizontal_top(|ui| {
                        ui.vertical(|ui| {
                            parameters(ui);
                        });
                        ui.add_space(8.0);
                        // A fixed-height rule: a horizontal-layout separator stretches to the
                        // modal's previous height, which makes an auto-sized modal grow every frame.
                        let (line, _) =
                            ui.allocate_exact_size(Vec2::new(8.0, 316.0), Sense::hover());
                        ui.painter().line_segment(
                            [
                                Pos2::new(line.center().x, line.top()),
                                Pos2::new(line.center().x, line.bottom()),
                            ],
                            Stroke::new(1.0, crate::theme::current().border()),
                        );
                        preview_panel(ui, preview);
                    });
                } else {
                    parameters(ui);
                }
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

#[derive(Clone, Debug, PartialEq)]
struct Preview {
    part_kind: PartKind,
    width: f64,
    corner_width_z: f64,
    height: f64,
    depth: f64,
    plinth: f64,
    drawers: u32,
    door_type: DoorType,
    door_leaves: u32,
    doors: u32,
    corner_doors: bool,
    back: bool,
    mount: MountKind,
    thickness: f64,
    door_style: design::DoorStyle,
    handle: design::HandleKind,
    /// Manufacturing method selected, with the rules the preview shows.
    method_name: Option<String>,
    priority: design::Priority,
    carcass_top: bool,
    carcass_back: bool,
    rear_rail: f64,
    gola: Option<design::Gola>,
    door_mount: design::Mount,
    door_bottom: f64,
    door_top: f64,
    door_side: f64,
}

struct Wire {
    line: Color32,
    faint: Color32,
    front: Color32,
    accent: Color32,
    text: Color32,
}

fn wire() -> Wire {
    let t = crate::theme::current();
    Wire {
        line: t.text_dim(),
        faint: t.text_dim().gamma_multiply(0.55),
        front: Color32::from_rgb(135, 175, 230),
        accent: t.accent(),
        text: t.text(),
    }
}

fn dashed_line(painter: &egui::Painter, a: Pos2, b: Pos2, dash: f32, gap: f32, stroke: Stroke) {
    let d = b - a;
    let len = d.length();
    if len <= 0.0 {
        return;
    }
    let dir = d / len;
    let mut x = 0.0;
    while x < len {
        let e = (x + dash).min(len);
        painter.line_segment([a + dir * x, a + dir * e], stroke);
        x += dash + gap;
    }
}

fn dashed_rect(painter: &egui::Painter, rect: Rect, stroke: Stroke) {
    dashed_line(painter, rect.left_top(), rect.right_top(), 3.0, 3.0, stroke);
    dashed_line(
        painter,
        rect.left_bottom(),
        rect.right_bottom(),
        3.0,
        3.0,
        stroke,
    );
    dashed_line(
        painter,
        rect.left_top(),
        rect.left_bottom(),
        3.0,
        3.0,
        stroke,
    );
    dashed_line(
        painter,
        rect.right_top(),
        rect.right_bottom(),
        3.0,
        3.0,
        stroke,
    );
}

fn wire_rect(painter: &egui::Painter, rect: Rect, stroke: Stroke) {
    painter.rect_stroke(rect, 0.0, stroke, egui::StrokeKind::Inside);
}

fn poly_line(painter: &egui::Painter, points: &[Pos2], stroke: Stroke) {
    for i in 0..points.len() {
        let a = points[i];
        let b = points[(i + 1) % points.len()];
        painter.line_segment([a, b], stroke);
    }
}

/// Live preview of the part the wizard will create: a wireframe front elevation for cabinets,
/// plan for corner units and countertops. Doors, drawers, mounting, plinth, carcass priority,
/// open top/back, rear rails, gola and door mounting/overhang all change what is drawn.
fn preview_panel(ui: &mut egui::Ui, p: &Preview) {
    let t = crate::theme::current();
    let w = wire();
    ui.vertical(|ui| {
        ui.label(RichText::new(crate::i18n::t("Preview")).strong());
        let (rect, _) = ui.allocate_exact_size(Vec2::new(244.0, 330.0), Sense::hover());
        let painter = ui.painter().with_clip_rect(rect);
        painter.rect_filled(rect, 4.0, t.panel());
        painter.rect_stroke(
            rect,
            4.0,
            Stroke::new(1.0, t.border()),
            egui::StrokeKind::Inside,
        );
        let area = Rect::from_min_max(
            Pos2::new(rect.left() + 14.0, rect.top() + 14.0),
            Pos2::new(rect.right() - 14.0, rect.bottom() - 62.0),
        );
        match p.part_kind {
            PartKind::Countertop => {
                let scale = ((area.width() as f64 - 16.0) / p.width.max(1.0))
                    .min((area.height() as f64 - 16.0) / p.depth.max(1.0))
                    as f32;
                let cw = ((p.width * scale as f64) as f32).max(10.0);
                let cd = ((p.depth * scale as f64) as f32).max(10.0);
                let r = Rect::from_center_size(area.center(), Vec2::new(cw, cd));
                wire_rect(&painter, r, Stroke::new(1.3, w.line));
                wire_rect(&painter, r.shrink(3.0), Stroke::new(0.8, w.front));
            }
            PartKind::Corner => {
                let scale = ((area.width() as f64 - 8.0) / p.width.max(1.0))
                    .min((area.height() as f64 - 8.0) / p.corner_width_z.max(1.0))
                    as f32;
                let overall_w = ((p.width * scale as f64) as f32).max(10.0);
                let overall_z = ((p.corner_width_z * scale as f64) as f32).max(10.0);
                let arm = ((p.depth * scale as f64) as f32)
                    .max(8.0)
                    .min(overall_w)
                    .min(overall_z);
                let top_left = Pos2::new(
                    area.center().x - overall_w / 2.0,
                    area.center().y - overall_z / 2.0,
                );
                let horizontal = Rect::from_min_size(top_left, Vec2::new(overall_w, arm));
                let vertical = Rect::from_min_size(top_left, Vec2::new(arm, overall_z));
                for r in [horizontal, vertical] {
                    wire_rect(&painter, r, Stroke::new(1.3, w.line));
                }
                if p.corner_doors {
                    let hi = horizontal.shrink(1.5);
                    let vi = vertical.shrink(1.5);
                    wire_rect(&painter, hi, Stroke::new(1.0, w.front));
                    wire_rect(&painter, vi, Stroke::new(1.0, w.front));
                    painter.circle_stroke(
                        Pos2::new(horizontal.center().x, horizontal.bottom() - 6.0),
                        1.6,
                        Stroke::new(1.0, w.accent),
                    );
                    painter.circle_stroke(
                        Pos2::new(vertical.right() - 6.0, vertical.center().y),
                        1.6,
                        Stroke::new(1.0, w.accent),
                    );
                }
                if p.gola.is_some() {
                    let go = p.gola.unwrap_or_default();
                    let strip = ((go.strip * scale as f64) as f32).max(2.0);
                    let floor = horizontal.top() + strip;
                    painter.line_segment(
                        [
                            Pos2::new(horizontal.left(), floor),
                            Pos2::new(horizontal.right(), floor),
                        ],
                        Stroke::new(1.5, w.accent),
                    );
                    let x = vertical.left() + strip;
                    painter.line_segment(
                        [
                            Pos2::new(x, vertical.top()),
                            Pos2::new(x, vertical.bottom()),
                        ],
                        Stroke::new(1.5, w.accent),
                    );
                }
            }
            PartKind::Basic | PartKind::WithDoors => draw_cabinet_preview(&painter, area, p),
        }
        let mut y = rect.bottom() - 12.0;
        if let Some(name) = &p.method_name
            && p.part_kind != PartKind::Countertop
        {
            painter.text(
                Pos2::new(rect.center().x, y),
                Align2::CENTER_CENTER,
                format!("{}: {name}", crate::i18n::t("Method")),
                FontId::proportional(10.0),
                w.text,
            );
            y -= 15.0;
        }
        if matches!(p.part_kind, PartKind::Basic | PartKind::WithDoors) {
            let label = format!(
                "{} · {}",
                crate::i18n::t(p.part_kind.label()),
                crate::i18n::t(crate::editors::mount_label(p.mount))
            );
            painter.text(
                Pos2::new(rect.center().x, y),
                Align2::CENTER_CENTER,
                label,
                FontId::proportional(10.5),
                t.text_dim(),
            );
            y -= 15.0;
        }
        let dims = match p.part_kind {
            PartKind::Countertop => format!("{:.0} × {:.0} mm", p.width, p.depth),
            PartKind::Corner => format!(
                "{:.0} × {:.0} × {:.0} mm",
                p.width, p.corner_width_z, p.height
            ),
            PartKind::Basic | PartKind::WithDoors => {
                format!("{:.0} × {:.0} × {:.0} mm", p.width, p.height, p.depth)
            }
        };
        painter.text(
            Pos2::new(rect.center().x, y),
            Align2::CENTER_CENTER,
            dims,
            FontId::proportional(12.0),
            t.text(),
        );
    });
}

fn draw_cabinet_preview(painter: &egui::Painter, area: Rect, p: &Preview) {
    let w = wire();
    let wall = matches!(
        p.mount,
        MountKind::Anchored
            | MountKind::FrenchCleat
            | MountKind::HangingRail
            | MountKind::BuiltIn
            | MountKind::Suspended
    );
    let legs = p.mount == MountKind::AdjustableLegs;
    let floor_y = area.bottom() - 2.0;
    let lift = if wall { 16.0 } else { 0.0 };
    let legs_h = if legs { 14.0 } else { 0.0 };
    let top_limit = area.top() + if wall { 18.0 } else { 0.0 };
    let bottom_limit = floor_y - lift - legs_h;
    let avail_h = (bottom_limit - top_limit).max(20.0);
    let scale = ((area.width() as f64 - 16.0) / p.width.max(1.0))
        .min(avail_h as f64 / p.height.max(1.0)) as f32;
    let fw = ((p.width * scale as f64) as f32).max(8.0);
    let fh = ((p.height * scale as f64) as f32).max(8.0);
    let x0 = area.center().x - fw / 2.0;
    let x1 = x0 + fw;
    let y1 = bottom_limit;
    let y0 = y1 - fh;
    let th = ((p.thickness.max(1.0) * scale as f64) as f32).clamp(1.5, (fw * 0.22).max(2.0));
    let gap = ((2.0 * scale as f64) as f32).clamp(1.0, 6.0);
    let ink = Stroke::new(1.0, w.line);
    let soft = Stroke::new(0.8, w.faint);

    // Mounting cues behind the cabinet (wireframe).
    let mount_stroke = Stroke::new(1.4, w.accent);
    match p.mount {
        MountKind::Suspended => {
            painter.line_segment(
                [
                    Pos2::new(area.left(), area.top()),
                    Pos2::new(area.right(), area.top()),
                ],
                Stroke::new(1.0, w.line),
            );
            for k in [0.22, 0.78] {
                let x = x0 + fw * k;
                painter.line_segment([Pos2::new(x, area.top()), Pos2::new(x, y0)], mount_stroke);
                painter.circle_stroke(Pos2::new(x, area.top()), 2.0, Stroke::new(1.0, w.accent));
            }
        }
        MountKind::HangingRail => {
            let rail = Rect::from_min_size(
                Pos2::new(x0 + fw * 0.12, y0 - 7.0),
                Vec2::new(fw * 0.76, 5.0),
            );
            wire_rect(painter, rail, Stroke::new(1.2, w.accent));
            for k in [0.25, 0.75] {
                let x = x0 + fw * k;
                painter.line_segment(
                    [Pos2::new(x, y0 - 7.0), Pos2::new(x, y0)],
                    Stroke::new(1.0, w.accent),
                );
            }
        }
        MountKind::FrenchCleat => {
            let cx = x0 + fw / 2.0;
            poly_line(
                painter,
                &[
                    Pos2::new(cx - fw * 0.35, y0 - 2.0),
                    Pos2::new(cx + fw * 0.35, y0 - 2.0),
                    Pos2::new(cx + fw * 0.35, y0 - 7.0),
                    Pos2::new(cx - fw * 0.18, y0 - 7.0),
                ],
                Stroke::new(1.1, w.accent),
            );
        }
        MountKind::Anchored => {
            painter.line_segment(
                [
                    Pos2::new(area.left(), y0 - 3.0),
                    Pos2::new(area.right(), y0 - 3.0),
                ],
                Stroke::new(1.2, w.line),
            );
            for k in [0.2, 0.5, 0.8] {
                painter.circle_stroke(
                    Pos2::new(x0 + fw * k, y0 + 5.0),
                    2.0,
                    Stroke::new(1.0, w.accent),
                );
            }
        }
        MountKind::BuiltIn => {
            for x in [x0 - 5.0, x0 + fw + 5.0] {
                painter.line_segment(
                    [Pos2::new(x, y0 - 4.0), Pos2::new(x, y1)],
                    Stroke::new(2.0, w.accent.gamma_multiply(0.7)),
                );
            }
        }
        MountKind::Standing | MountKind::AdjustableLegs | MountKind::Island => {}
    }
    if !wall {
        painter.line_segment(
            [
                Pos2::new(area.left(), floor_y),
                Pos2::new(area.right(), floor_y),
            ],
            Stroke::new(1.4, w.line),
        );
    } else {
        dashed_line(
            painter,
            Pos2::new(area.left(), floor_y),
            Pos2::new(area.right(), floor_y),
            5.0,
            4.0,
            soft,
        );
    }
    if p.mount == MountKind::Island {
        for x in [area.left() + 3.0, area.right() - 3.0] {
            painter.line_segment(
                [Pos2::new(x, y0 + 4.0), Pos2::new(x, y1 - 4.0)],
                Stroke::new(1.0, w.accent.gamma_multiply(0.6)),
            );
        }
    }
    if legs {
        let lw = (fw * 0.07).clamp(3.0, 7.0);
        for x in [x0 + fw * 0.18, x0 + fw * 0.82 - lw] {
            let leg = Rect::from_min_max(Pos2::new(x, y1), Pos2::new(x + lw, floor_y));
            wire_rect(painter, leg, Stroke::new(1.0, w.line));
            painter.line_segment(
                [leg.left_top(), leg.right_bottom()],
                Stroke::new(0.7, w.faint),
            );
        }
    }

    // Carcass: panels in wireframe, with the method's priority and open carcass rules.
    let plinth_px = if p.plinth > 0.0 {
        ((p.plinth * scale as f64) as f32).min(fh * 0.35)
    } else {
        0.0
    };
    let body_bottom = y1 - plinth_px;
    let top_bottom = p.priority == design::Priority::TopBottom;
    let inner_top = if top_bottom && p.carcass_top {
        y0 + th
    } else {
        y0
    };
    let panel_bottom = body_bottom - th;
    if top_bottom {
        if panel_bottom > inner_top + 1.0 {
            wire_rect(
                painter,
                Rect::from_min_max(Pos2::new(x0, inner_top), Pos2::new(x0 + th, panel_bottom)),
                ink,
            );
            wire_rect(
                painter,
                Rect::from_min_max(Pos2::new(x1 - th, inner_top), Pos2::new(x1, panel_bottom)),
                ink,
            );
        }
    } else {
        wire_rect(
            painter,
            Rect::from_min_max(Pos2::new(x0, y0), Pos2::new(x0 + th, body_bottom)),
            ink,
        );
        wire_rect(
            painter,
            Rect::from_min_max(Pos2::new(x1 - th, y0), Pos2::new(x1, body_bottom)),
            ink,
        );
    }
    let (inner_x0, inner_x1) = if top_bottom {
        (x0, x1)
    } else {
        (x0 + th, x1 - th)
    };
    if p.carcass_top {
        wire_rect(
            painter,
            Rect::from_min_max(Pos2::new(inner_x0, y0), Pos2::new(inner_x1, y0 + th)),
            ink,
        );
    } else {
        dashed_line(
            painter,
            Pos2::new(inner_x0, y0),
            Pos2::new(inner_x1, y0),
            3.0,
            3.0,
            soft,
        );
    }
    wire_rect(
        painter,
        Rect::from_min_max(
            Pos2::new(inner_x0, panel_bottom),
            Pos2::new(inner_x1, body_bottom),
        ),
        ink,
    );
    if plinth_px > 0.0 {
        wire_rect(
            painter,
            Rect::from_min_max(Pos2::new(x0 + th, body_bottom), Pos2::new(x1 - th, y1)),
            soft,
        );
    }

    let cavity_left = x0 + th;
    let cavity_right = x1 - th;
    let cavity_top = if p.carcass_top { y0 + th } else { y0 };
    let cavity_bottom = panel_bottom;
    let cavity_h = (cavity_bottom - cavity_top).max(1.0);

    // Back panel (dashed inner plane) and rear rails.
    if p.carcass_back && cavity_right > cavity_left + 4.0 && cavity_bottom > cavity_top + 4.0 {
        let back = Rect::from_min_max(
            Pos2::new(cavity_left + 2.0, cavity_top + 2.0),
            Pos2::new(cavity_right - 2.0, cavity_bottom - 2.0),
        );
        dashed_rect(painter, back, soft);
    }
    if p.rear_rail > 0.0 && cavity_right > cavity_left + 4.0 {
        let rail_h = ((p.rear_rail * scale as f64) as f32).clamp(2.0, cavity_h * 0.25);
        for y in [cavity_top, cavity_bottom - rail_h] {
            let rail = Rect::from_min_max(
                Pos2::new(cavity_left, y),
                Pos2::new(cavity_right, y + rail_h),
            );
            wire_rect(
                painter,
                rail,
                Stroke::new(1.0, w.accent.gamma_multiply(0.75)),
            );
        }
    }

    let has_hinged =
        p.part_kind == PartKind::WithDoors && p.door_type == DoorType::Hinged && p.doors > 0;
    let has_sliding = p.part_kind == PartKind::WithDoors && p.door_type == DoorType::Sliding;
    let has_drawers = p.drawers > 0;
    let style_gola = p.door_style == design::DoorStyle::Gola;
    let handle_gola = p.handle == design::HandleKind::Gola;
    let gola_active = p.gola.is_some() || style_gola || handle_gola;
    let go = p.gola.unwrap_or_default();
    let handle_kind = if gola_active {
        design::HandleKind::Gola
    } else {
        p.handle
    };
    let top_thickness = if p.carcass_top { p.thickness } else { 0.0 };
    let gola_top_px = if gola_active {
        ((top_thickness + go.strip - go.lip).max(0.0) * scale as f64) as f32
    } else {
        0.0
    };
    let gola_top_y = y0 + gola_top_px;

    let edge = match p.door_mount {
        design::Mount::Overlay => 0.0,
        design::Mount::Half => th / 2.0,
        design::Mount::Inset => th,
    };
    let over_side = ((p.door_side * scale as f64) as f32).max(0.0);
    let over_bottom = ((p.door_bottom * scale as f64) as f32).max(0.0);
    let over_top = ((p.door_top * scale as f64) as f32).max(0.0);
    let mut door_rect = Rect::from_min_max(
        Pos2::new(
            (x0 + edge + gap - over_side).max(area.left()),
            (y0 + edge + gap - over_top).max(area.top()),
        ),
        Pos2::new(
            (x1 - edge - gap + over_side).min(area.right()),
            (body_bottom - edge - gap + over_bottom).min(area.bottom()),
        ),
    );
    let mut drawer_rect = Rect::from_min_max(
        Pos2::new(x0 + gap, (y0 + gap).max(area.top())),
        Pos2::new(x1 - gap, (body_bottom - gap).min(area.bottom())),
    );
    if gola_active && (has_hinged || has_drawers) && !has_sliding {
        door_rect.min.y = door_rect.min.y.max(gola_top_y);
        drawer_rect.min.y = drawer_rect.min.y.max(gola_top_y);
        let band = Rect::from_min_max(
            Pos2::new(cavity_left, y0 + if p.carcass_top { th } else { 0.0 }),
            Pos2::new(cavity_right, gola_top_y),
        );
        if band.height() > 1.0 {
            wire_rect(painter, band, Stroke::new(1.2, w.accent));
        }
    }

    if has_hinged && has_drawers {
        let drawer_h = drawer_rect.height() * 0.4;
        let doors_rect = Rect::from_min_max(
            door_rect.left_top(),
            Pos2::new(door_rect.right(), door_rect.bottom() - drawer_h),
        );
        wire_hinged_leaves(
            painter,
            doors_rect,
            p,
            scale,
            stroke_front(),
            handle_kind,
            w.accent,
        );
        drawer_rect = Rect::from_min_max(
            Pos2::new(drawer_rect.left(), doors_rect.bottom()),
            drawer_rect.right_bottom(),
        );
        wire_drawers(
            painter,
            drawer_rect,
            p,
            scale,
            handle_kind,
            gola_active,
            &go,
        );
    } else if p.part_kind == PartKind::WithDoors {
        match p.door_type {
            DoorType::Hinged => {
                if has_hinged {
                    wire_hinged_leaves(
                        painter,
                        door_rect,
                        p,
                        scale,
                        stroke_front(),
                        handle_kind,
                        w.accent,
                    );
                }
            }
            DoorType::Sliding => wire_sliding_leaves(painter, door_rect, p.door_leaves.max(2)),
            DoorType::None => {}
        }
        if has_drawers {
            wire_drawers(
                painter,
                drawer_rect,
                p,
                scale,
                handle_kind,
                gola_active,
                &go,
            );
        }
    } else if has_drawers {
        wire_drawers(
            painter,
            drawer_rect,
            p,
            scale,
            handle_kind,
            gola_active,
            &go,
        );
    }
}

fn stroke_front() -> Stroke {
    Stroke::new(1.1, wire().front)
}

fn wire_hinged_leaves(
    painter: &egui::Painter,
    rect: Rect,
    p: &Preview,
    scale: f32,
    stroke: Stroke,
    handle: design::HandleKind,
    accent: Color32,
) {
    if rect.width() <= 2.0 || rect.height() <= 2.0 {
        return;
    }
    let leaves = p.doors.max(1) as f32;
    let gap = 1.5;
    let lw = (rect.width() - gap * (leaves - 1.0)) / leaves;
    let style = p.door_style;
    for i in 0..p.doors.max(1) {
        let x = rect.left() + i as f32 * (lw + gap);
        let leaf = Rect::from_min_size(Pos2::new(x, rect.top()), Vec2::new(lw, rect.height()));
        wire_rect(painter, leaf, stroke);
        if matches!(style, design::DoorStyle::Frame | design::DoorStyle::Glass)
            && leaf.width() > 12.0
            && leaf.height() > 12.0
        {
            let frame = (60.0 * scale).min(leaf.width() * 0.25);
            let inner = leaf.shrink(frame);
            wire_rect(
                painter,
                inner,
                Stroke::new(0.8, stroke.color.gamma_multiply(0.8)),
            );
            if style == design::DoorStyle::Glass {
                painter.line_segment(
                    [inner.left_top(), inner.right_bottom()],
                    Stroke::new(0.6, stroke.color.gamma_multiply(0.5)),
                );
                painter.line_segment(
                    [inner.right_top(), inner.left_bottom()],
                    Stroke::new(0.6, stroke.color.gamma_multiply(0.5)),
                );
            }
        }
        let opening_left = i == 0 && p.doors.max(1) > 1;
        let hx = if opening_left {
            leaf.right() - 4.0
        } else {
            leaf.left() + 4.0
        };
        match handle {
            design::HandleKind::Bar => {
                painter.line_segment(
                    [
                        Pos2::new(hx, leaf.top() + leaf.height() * 0.40),
                        Pos2::new(hx, leaf.top() + leaf.height() * 0.60),
                    ],
                    Stroke::new(1.5, accent),
                );
            }
            design::HandleKind::Knob => {
                painter.circle_stroke(
                    Pos2::new(hx, leaf.center().y),
                    2.0,
                    Stroke::new(1.1, accent),
                );
            }
            design::HandleKind::None | design::HandleKind::Gola => {}
        }
    }
}

fn wire_sliding_leaves(painter: &egui::Painter, rect: Rect, leaves: u32) {
    if rect.width() <= 2.0 || rect.height() <= 2.0 {
        return;
    }
    let w = wire();
    let n = leaves.max(2) as f32;
    let overlap = 2.0;
    let lw = (rect.width() + overlap * (n - 1.0)) / n;
    let track = Stroke::new(1.2, w.accent);
    painter.line_segment(
        [
            Pos2::new(rect.left(), rect.top() - 2.5),
            Pos2::new(rect.right(), rect.top() - 2.5),
        ],
        track,
    );
    painter.line_segment(
        [
            Pos2::new(rect.left(), rect.bottom() + 2.5),
            Pos2::new(rect.right(), rect.bottom() + 2.5),
        ],
        track,
    );
    for i in 0..leaves.max(2) {
        let x = rect.left() + i as f32 * (lw - overlap);
        let leaf = Rect::from_min_size(Pos2::new(x, rect.top()), Vec2::new(lw, rect.height()))
            .intersect(rect);
        wire_rect(painter, leaf, Stroke::new(1.1, w.front));
        if i % 2 == 1 {
            let inner = leaf.shrink(2.0);
            if inner.width() > 2.0 && inner.height() > 2.0 {
                dashed_rect(
                    painter,
                    inner,
                    Stroke::new(0.7, w.front.gamma_multiply(0.55)),
                );
            }
        }
    }
}

fn wire_drawers(
    painter: &egui::Painter,
    rect: Rect,
    p: &Preview,
    scale: f32,
    handle: design::HandleKind,
    gola_active: bool,
    go: &design::Gola,
) {
    if rect.width() <= 2.0 || rect.height() <= 2.0 || p.drawers == 0 {
        return;
    }
    let w = wire();
    let n = p.drawers.max(1) as f32;
    let gap = if gola_active {
        ((go.gap * scale as f64) as f32).clamp(2.0, rect.height() * 0.3)
    } else {
        1.5
    };
    let h = ((rect.height() - gap * (n - 1.0)) / n).max(1.0);
    for i in 0..p.drawers.max(1) {
        let y = rect.top() + i as f32 * (h + gap);
        let front = Rect::from_min_size(Pos2::new(rect.left(), y), Vec2::new(rect.width(), h));
        wire_rect(painter, front, stroke_front());
        if gola_active && i + 1 < p.drawers {
            let band = Rect::from_min_max(
                Pos2::new(front.left() + 2.0, front.bottom() + 0.5),
                Pos2::new(front.right() - 2.0, front.bottom() + gap - 0.5),
            );
            if band.height() > 0.4 {
                wire_rect(painter, band, Stroke::new(1.0, w.accent));
            }
            painter.line_segment(
                [
                    Pos2::new(front.left(), front.bottom() + gap / 2.0),
                    Pos2::new(front.right(), front.bottom() + gap / 2.0),
                ],
                Stroke::new(1.3, w.accent),
            );
        }
        let cx = front.center().x;
        match handle {
            design::HandleKind::Bar => {
                let half = (front.width() * 0.18).max(7.0);
                painter.line_segment(
                    [
                        Pos2::new(cx - half, front.top() + h * 0.35),
                        Pos2::new(cx + half, front.top() + h * 0.35),
                    ],
                    Stroke::new(1.5, w.accent),
                );
            }
            design::HandleKind::Knob => {
                painter.circle_stroke(
                    Pos2::new(cx, front.top() + h * 0.35),
                    2.0,
                    Stroke::new(1.1, w.accent),
                );
            }
            design::HandleKind::None | design::HandleKind::Gola => {}
        }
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
    fn a_default_name_follows_the_saved_file_name() {
        assert_eq!(
            name_from_path(
                "Cabinet 600",
                std::path::Path::new("/tmp/Mueble cocina.cabprt")
            ),
            "Mueble cocina"
        );
        assert_eq!(
            name_from_path("Nuevo nombre", std::path::Path::new("/tmp/archivo.cabprt")),
            "Nuevo nombre"
        );
        assert!(is_placeholder_name("Cabinet 600"));
        assert!(is_placeholder_name("Cabinet 3"));
        assert!(is_placeholder_name("Mueble 2"));
        assert!(!is_placeholder_name("Mueble cocina"));
    }

    #[test]
    fn visible_document_kinds_exclude_drawing() {
        assert_eq!(VISIBLE_KINDS, [Kind::Part, Kind::Project, Kind::Render]);
        assert!(!VISIBLE_KINDS.contains(&Kind::Drawing));
        // The card icons are looked up through Kind::index; the dormant drawing icon keeps the
        // remaining cards aligned.
        assert!(VISIBLE_KINDS.iter().all(|k| k.index() < 4));
    }

    fn render_modal_frames(
        ctx: &egui::Context,
        state: &mut State,
        frames: usize,
    ) -> Vec<egui::Rect> {
        let id = egui::Id::new("new_document_modal_test");
        let mut rects = Vec::new();
        for _ in 0..frames {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1400.0, 900.0),
                )),
                ..Default::default()
            };
            let mut out = ctx.run_ui(input, |ui| {
                let _ = egui::Modal::new(id).show(ui.ctx(), |ui| state.body(ui));
            });
            out.textures_delta.clear();
            rects.push(
                ctx.memory(|m| m.area_rect(id))
                    .unwrap_or(egui::Rect::NOTHING),
            );
        }
        rects
    }

    fn assert_modal_size_stable(rects: &[egui::Rect], label: &str) {
        for w in rects[1..].windows(2) {
            assert!(
                (w[0].width() - w[1].width()).abs() < 0.5
                    && (w[0].height() - w[1].height()).abs() < 0.5,
                "{label}: the modal grows between frames: {rects:?}"
            );
        }
    }

    /// The auto-sized New modal must keep its size: a horizontal-layout separator stretches
    /// to the previous height and grows the modal every frame.
    #[test]
    fn new_document_modal_does_not_grow() {
        let ctx = egui::Context::default();
        let mut state = State::default();
        let choose = render_modal_frames(&ctx, &mut state, 4);
        assert_modal_size_stable(&choose, "choose step");
        assert!(choose.last().is_some_and(|r| r.is_positive()), "{choose:?}");
        state.select(Kind::Part);
        state.next();
        let parameters = render_modal_frames(&ctx, &mut state, 6);
        assert_modal_size_stable(&parameters, "parameters step");
        assert!(
            parameters.last().is_some_and(|r| r.height() < 800.0),
            "the parameters modal fits the window: {parameters:?}"
        );
    }

    #[test]
    fn preview_reflects_the_selected_method() {
        let gola = design::Method {
            name: "Gola 25".into(),
            priority: design::Priority::TopBottom,
            gola: Some(design::Gola {
                gap: 25.0,
                ..Default::default()
            }),
            carcass: design::CarcassRule {
                top: false,
                back: false,
                rear_rail: 70.0,
            },
            doors: design::DoorRule {
                mount: design::Mount::Inset,
                bottom: 10.0,
                top: 5.0,
                side: 5.0,
            },
            ..Default::default()
        };
        let standard = design::Method {
            name: "Estándar".into(),
            ..Default::default()
        };
        let mut state = State {
            part_kind: PartKind::WithDoors,
            doors: 2,
            drawers: 3,
            method: Some("Gola 25".into()),
            method_defs: vec![gola.clone(), standard.clone()],
            methods_loaded: true,
            ..State::default()
        };
        let first = state.preview();
        assert_eq!(first.method_name.as_deref(), Some("Gola 25"));
        assert_eq!(first.priority, design::Priority::TopBottom);
        assert!(!first.carcass_top && !first.carcass_back);
        assert_eq!(first.rear_rail, 70.0);
        assert!(first.gola.is_some());
        assert_eq!(first.door_mount, design::Mount::Inset);
        assert_eq!(
            (first.door_bottom, first.door_top, first.door_side),
            (10.0, 5.0, 5.0)
        );
        state.method = Some("Estándar".into());
        let second = state.preview();
        assert_eq!(second.method_name.as_deref(), Some("Estándar"));
        assert_eq!(second.priority, design::Priority::Sides);
        assert!(second.carcass_top && second.carcass_back);
        assert_eq!(second.rear_rail, 0.0);
        assert!(second.gola.is_none());
        assert_eq!(second.door_mount, design::Mount::Overlay);
        assert_ne!(first, second);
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
    fn switching_back_to_custom_resets_the_template_fields() {
        let templates = design::templates::all();
        let drawers = templates
            .iter()
            .position(|t| t.id == "base_drawers")
            .unwrap()
            + 1;
        let mut s = State::default();
        s.choose_template(drawers);
        assert_eq!(s.template, drawers);
        assert_eq!(
            (s.width, s.height, s.depth, s.plinth),
            (600.0, 820.0, 560.0, 100.0)
        );
        assert_eq!((s.drawers, s.doors, s.door_type), (3, 0, DoorType::None));

        s.choose_template(0);
        let d = State::default();
        assert_eq!(s.template, 0);
        assert_eq!(
            (
                s.part_kind,
                s.width,
                s.corner_width_z,
                s.height,
                s.depth,
                s.plinth
            ),
            (
                d.part_kind,
                d.width,
                d.corner_width_z,
                d.height,
                d.depth,
                d.plinth
            )
        );
        assert_eq!(
            (
                s.door_type,
                s.door_leaves,
                s.corner_doors,
                s.doors,
                s.drawers,
                s.mount
            ),
            (
                d.door_type,
                d.door_leaves,
                d.corner_doors,
                d.doors,
                d.drawers,
                d.mount
            )
        );

        // Editing a Custom form and picking Custom again keeps what the user typed.
        s.width = 750.0;
        s.choose_template(0);
        assert_eq!(s.width, 750.0);
    }

    #[test]
    fn preview_reflects_template_mount_and_fields() {
        let templates = design::templates::all();
        let mut s = State {
            kind: Some(Kind::Part),
            material: "Board 18".into(),
            new_material: true,
            ..State::default()
        };
        let high = templates.iter().find(|t| t.id == "high_cabinet").unwrap();
        s.apply_template(high);
        let high_preview = s.preview();
        assert_eq!(high_preview.height, 720.0);
        assert_eq!(high_preview.depth, 320.0);
        assert_eq!(high_preview.door_type, DoorType::Hinged);
        assert_eq!(high_preview.doors, 2);
        assert_eq!(high_preview.mount, MountKind::HangingRail);

        let drawers = templates.iter().find(|t| t.id == "base_drawers").unwrap();
        s.apply_template(drawers);
        let drawers_preview = s.preview();
        assert_eq!(drawers_preview.drawers, 3);
        assert_eq!(drawers_preview.plinth, 100.0);
        assert_eq!(drawers_preview.mount, MountKind::Standing);
        assert_ne!(high_preview, drawers_preview);

        s.mount = MountKind::Suspended;
        let suspended = s.preview();
        assert_eq!(suspended.mount, MountKind::Suspended);
        assert_ne!(drawers_preview, suspended, "mounting changes the preview");

        s.width = 750.0;
        assert_ne!(s.preview(), suspended, "dimensions change the preview");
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
