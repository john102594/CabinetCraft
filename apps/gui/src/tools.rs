//! The "Tools" palette (like Tool Sets in cadcraft): icons by group, below them the parameters
//! of the active tool. The hint on what to do next is in the status bar (`App::hint`).

use cabinetcraft_core::design;
use eframe::egui::{self, Color32};
use serde_json::{Value, json};

use crate::icons::Icon;
use crate::{App, DoorLeaves, DoorMount, DoorSystem, FillTool, MenuAct, Pane};

/// Tool that modifies the selection: parameters below the palette, Enter applies.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Modify {
    Move,
    Copy,
    Rotate,
    Mirror,
    MirrorCopy,
}

impl Modify {
    fn title(self) -> &'static str {
        match self {
            Modify::Move => "Move",
            Modify::Copy => "Copy",
            Modify::Rotate => "Rotate",
            Modify::Mirror => "Mirror",
            Modify::MirrorCopy => "Mirror copy",
        }
    }
}

/// What was picked in the palette this frame.
enum Pick {
    Add(&'static str),
    Fill(&'static str),
    Modify(Modify),
    Menu(MenuAct),
    Library,
    Fasteners,
    Analyze,
    Script,
    Ruler,
    Dimension,
}

/// Horizontal tool-bar button: compact icon with tooltip and active state.
fn bar_button(ui: &mut egui::Ui, enabled: bool, icon: Icon, tip: &str, active: bool) -> bool {
    ui.add_enabled_ui(enabled, |ui| {
        crate::icons::button(ui, icon, 26.0, tip, active)
    })
    .inner
    .clicked()
}

impl App {
    /// Horizontal tool bar under the top tabs: one icon per tool grouped by kind; the active
    /// tool's parameters appear below the row. The left dock holds the model tree and the
    /// properties, so the tools stay one click away without a permanent palette column.
    pub(crate) fn tools_bar(&mut self, ui: &mut egui::Ui) {
        let editable = self.session.is_some();
        // A module needs a material: the project's own or one from the global library, copied in when used.
        let has_material = self.session.as_ref().is_some_and(|s| {
            !s.project.materials.is_empty() || !design::catalog::load_materials().is_empty()
        });
        let selected = !self.targets().is_empty();
        let deletable = !self.delete_targets().is_empty();
        let explodable = self
            .targets()
            .iter()
            .any(|&id| self.explode_cmd(id).is_some());
        let fill = self.fill.as_ref().map(|f| f.plane);
        let can_add = editable && has_material;
        let mut pick = None;
        egui::Panel::top("tools_bar")
            .frame(
                egui::Frame::NONE
                    .fill(crate::theme::current().chrome())
                    .inner_margin(egui::Margin::symmetric(8, 2)),
            )
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing = egui::vec2(2.0, 2.0);
                    if !editable {
                        ui.colored_label(
                            Color32::from_rgb(0xf5, 0x9e, 0x3b),
                            crate::i18n::t(
                                "The Bazis model is read-only. Press the lock at the top to edit it.",
                            ),
                        );
                    } else if !has_material {
                        ui.colored_label(
                            Color32::from_rgb(0xf5, 0x9e, 0x3b),
                            crate::i18n::t(
                                "First add a material in the “Libraries” menu — modules need it.",
                            ),
                        );
                    }
                    ui.separator();
                    // Modules
                    if bar_button(
                        ui,
                        can_add,
                        Icon::PanelFree,
                        "Free panel by two corners: click a corner, then the opposite one; its thickness is the material's",
                        self.drawing.is_some(),
                    ) {
                        pick = Some(Pick::Add("panel"));
                    }
                    ui.separator();
                    // Panels and fronts into an opening
                    for (icon, plane, tip) in [
                        (
                            Icon::PanelH,
                            "horizontal",
                            "Shelf: click into an opening in the front view",
                        ),
                        (
                            Icon::PanelV,
                            "vertical",
                            "Partition: click into an opening in the front view",
                        ),
                        (
                            Icon::PanelF,
                            "front",
                            "Front panel (back, false panel) into an opening",
                        ),
                        (
                            Icon::Door,
                            "door",
                            "Door into an opening: simple, double, overlay, inset or sliding, with hinges and drilling",
                        ),
                        (
                            Icon::Drawers,
                            "drawers",
                            "Drawers into an opening, with runners",
                        ),
                    ] {
                        if bar_button(ui, can_add, icon, tip, fill == Some(plane)) {
                            pick = Some(Pick::Fill(plane));
                        }
                    }
                    ui.separator();
                    // Hardware
                    if bar_button(
                        ui,
                        true,
                        Icon::Furniture,
                        "Hardware library (.fr3d): baskets, hinges, runners",
                        false,
                    ) {
                        pick = Some(Pick::Library);
                    }
                    if bar_button(
                        ui,
                        editable,
                        Icon::Fastener,
                        "Fasteners: choose a type (confirmat, cam lock, dowel…) and apply to the selected cabinet or panels",
                        self.fastening,
                    ) {
                        pick = Some(Pick::Fasteners);
                    }
                    ui.separator();
                    // Modify selection
                    for (icon, m, tip) in [
                        (
                            Icon::Move,
                            Modify::Move,
                            "Move by dX, dY, dZ (or drag in the front view)",
                        ),
                        (Icon::Copy, Modify::Copy, "Copy with offset, as an array"),
                        (
                            Icon::Rotate,
                            Modify::Rotate,
                            "Rotate about an axis through the selection centre",
                        ),
                        (Icon::Mirror, Modify::Mirror, "Mirror"),
                        (Icon::MirrorCopy, Modify::MirrorCopy, "Mirror copy"),
                    ] {
                        if bar_button(ui, editable && selected, icon, tip, self.modify == Some(m)) {
                            pick = Some(Pick::Modify(m));
                        }
                    }
                    if bar_button(
                        ui,
                        editable && selected,
                        Icon::Block,
                        "Group into block",
                        false,
                    ) {
                        pick = Some(Pick::Menu(MenuAct::Block));
                    }
                    if bar_button(
                        ui,
                        editable && explodable,
                        Icon::Explode,
                        "Explode a cabinet, corner unit, countertop or block into separate panels",
                        false,
                    ) {
                        pick = Some(Pick::Menu(MenuAct::Explode));
                    }
                    if bar_button(
                        ui,
                        editable && deletable,
                        Icon::Erase,
                        "Delete (Del)",
                        false,
                    ) {
                        pick = Some(Pick::Menu(MenuAct::Delete));
                    }
                    ui.separator();
                    // Checks and scripts
                    if bar_button(
                        ui,
                        true,
                        Icon::Analyze,
                        "Model analysis: intersections, fasteners off panels, parts larger than the sheet",
                        false,
                    ) {
                        pick = Some(Pick::Analyze);
                    }
                    if bar_button(
                        ui,
                        editable,
                        Icon::Script,
                        "Run a Bazis script (.js)",
                        false,
                    ) {
                        pick = Some(Pick::Script);
                    }
                    if bar_button(
                        ui,
                        true,
                        Icon::Ruler,
                        "Ruler (M): click two points for each measurement — part corners and contour points snap; they stay until you leave (Esc or M)",
                        self.ruler.is_some(),
                    ) {
                        pick = Some(Pick::Ruler);
                    }
                    if bar_button(
                        ui,
                        editable,
                        Icon::Dimension,
                        "Smart dimension: click a free panel, then its reference part along one axis (mm or %)",
                        self.dimension.is_some(),
                    ) {
                        pick = Some(Pick::Dimension);
                    }
                });
                match pick {
                    Some(Pick::Add("panel")) => self.toggle_draw(),
                    Some(Pick::Add(kind)) => self.add_object(kind),
                    Some(Pick::Fill(plane)) => self.toggle_fill(plane),
                    Some(Pick::Modify(m)) => {
                        self.fill = None;
                        self.fastening = false;
                        self.ruler = None;
                        self.guiding = None;
                        self.drawing = None;
                        self.dimension = None;
                        self.modify = (self.modify != Some(m)).then_some(m);
                    }
                    Some(Pick::Menu(a)) => self.menu_apply(a),
                    Some(Pick::Library) => self.show_pane(Pane::Library),
                    Some(Pick::Fasteners) => {
                        (
                            self.fill,
                            self.modify,
                            self.ruler,
                            self.guiding,
                            self.drawing,
                        ) = (None, None, None, None, None);
                        self.dimension = None;
                        self.fastening = !self.fastening;
                    }
                    Some(Pick::Analyze) => self.analyze(),
                    Some(Pick::Script) => self.pick_script(),
                    Some(Pick::Ruler) => self.toggle_ruler(),
                    Some(Pick::Dimension) => self.toggle_dimension(),
                    None => {}
                }
            });
    }

    /// Whether the active tool has a configuration panel of its own.
    pub(crate) fn tool_config_active(&self) -> bool {
        self.drawing.is_some()
            || self.fill.is_some()
            || self.modify.is_some()
            || self.fastening
            || self.dimension.is_some()
    }

    /// Body of the left-sidebar configuration panel for the active tool.
    pub(crate) fn tool_config_ui(&mut self, ui: &mut egui::Ui) {
        if self.drawing.is_some() {
            self.draw_params(ui);
        } else if self.fill.is_some() {
            self.fill_params(ui);
        } else if self.modify.is_some() {
            self.modify_params(ui);
        } else if self.fastening {
            self.fastener_params(ui);
        } else if self.dimension.is_some() {
            self.dimension_ui(ui);
        }
    }

    /// The ruler on or off; the other tools step aside.
    pub(crate) fn toggle_ruler(&mut self) {
        (
            self.fill,
            self.modify,
            self.fastening,
            self.guiding,
            self.drawing,
        ) = (None, None, false, None, None);
        self.dimension = None;
        self.ruler = if self.ruler.is_some() {
            None
        } else {
            Some(crate::viewport::Ruler::default())
        };
    }

    /// The guide line tool on or off (in the front view, where it is clicked); the other tools step aside.
    pub(crate) fn toggle_guides(&mut self) {
        (
            self.fill,
            self.modify,
            self.fastening,
            self.ruler,
            self.drawing,
        ) = (None, None, false, None, None);
        self.dimension = None;
        self.guiding = if self.guiding.is_some() || self.session.is_none() {
            None
        } else {
            Some(crate::GuideTool)
        };
        // Placed in 3D looking from the front, left or top: a turned view turns to the front.
        if self.guiding.is_some() {
            self.show_3d_front(true);
        }
    }

    /// What the guide line tool did in a view: caught an edge, moved the line in hand, placed it (and the tool is
    /// done — one line per G).
    pub(crate) fn guide_click(&mut self, c: crate::viewport::Click) {
        use crate::viewport::Click;
        match c {
            Click::GuideCatch(p) => self.guide_place = Some(p),
            Click::GuideAt(at, mouse) => {
                if let Some(p) = &mut self.guide_place {
                    (p.at, p.mouse) = (at, mouse);
                }
            }
            // Only with a line in hand: Enter and a click in one frame place it once.
            Click::GuideAdd(axis, at) if self.guide_place.is_some() => {
                self.exec(
                    "guide.add",
                    json!({ "axis": (["x", "y", "z"][axis]), "at": at }),
                );
                (self.guiding, self.guide_place) = (None, None);
            }
            _ => {}
        }
    }

    /// Material for a new object: the last one used, the project's first, or the library's first — copied into
    /// the project, because panels and modules only name project entries.
    fn default_material(&mut self) -> Option<String> {
        let (last, first) = {
            let Some(s) = &self.session else { return None };
            let project = &s.project;
            let last = self
                .draw_material
                .clone()
                .filter(|m| project.materials.iter().any(|x| &x.name == m));
            (last, project.materials.first().map(|m| m.name.clone()))
        };
        if let Some(name) = last.or(first) {
            return Some(name);
        }
        let name = design::catalog::load_materials()
            .into_iter()
            .map(|m| m.name)
            .next()?;
        self.exec("material.use", json!({ "name": name }));
        Some(name)
    }

    /// Edge banding for a new object: the project's first, or the library's first copied into the project.
    fn default_edge(&mut self) -> Option<String> {
        if let Some(name) = self
            .session
            .as_ref()
            .and_then(|s| s.project.edges.first())
            .map(|e| e.name.clone())
        {
            return Some(name);
        }
        let name = design::catalog::load_edges()
            .into_iter()
            .map(|e| e.name)
            .next()?;
        self.exec("edge.use", json!({ "name": name }));
        Some(name)
    }

    /// Copies the materials and edge bandings `args` names from the library into the project when it does not
    /// have them: the object commands only accept project entries.
    fn use_from_library(&mut self, args: &Value) {
        let mut cmds: crate::editors::Cmds = Vec::new();
        {
            let Some(s) = &self.session else { return };
            let project = &s.project;
            let mut copied: Vec<&str> = Vec::new();
            for key in ["material", "door_material", "back"] {
                if let Some(name) = args.get(key).and_then(Value::as_str)
                    && !project.materials.iter().any(|m| m.name == name)
                    && !copied.contains(&name)
                {
                    copied.push(name);
                    cmds.push(("material.use", json!({ "name": name })));
                }
            }
            if let Some(name) = args
                .get("edge")
                .and_then(Value::as_str)
                .filter(|n| !project.edges.iter().any(|e| e.name == *n))
            {
                cmds.push(("edge.use", json!({ "name": name })));
            }
        }
        for (cmd, name) in cmds {
            self.exec(cmd, name);
        }
    }

    /// Toggle the "into opening" tool and show the front view, where it is clicked.
    pub(crate) fn toggle_fill(&mut self, plane: &'static str) {
        self.drawing = None;
        self.modify = None;
        self.fastening = false;
        self.ruler = None;
        self.guiding = None;
        self.dimension = None;
        if self.fill.as_ref().is_some_and(|f| f.plane == plane) {
            self.fill = None;
            return;
        }
        let current = self.fill.as_ref().map(|f| f.material.clone());
        let material = match current {
            Some(m) => m,
            None => match self.default_material() {
                Some(m) => m,
                None => return,
            },
        };
        self.viewport.fill_hover = None;
        for v in &mut self.views {
            v.fill_hover = None;
        }
        let prev = self.fill.take();
        // The last edge banding or the project's first one; none — a raw edge.
        let edge = prev.as_ref().and_then(|f| f.edge.clone()).or_else(|| {
            self.session
                .as_ref()
                .and_then(|s| s.project.edges.first().map(|e| e.name.clone()))
        });
        let exact = prev.as_ref().is_some_and(|f| f.exact);
        let reference = match plane {
            "front" => prev
                .as_ref()
                .map_or(design::fill::FillReference::Front, |f| match f.reference {
                    design::fill::FillReference::Back => design::fill::FillReference::Back,
                    _ => design::fill::FillReference::Front,
                }),
            _ => prev
                .as_ref()
                .map_or(design::fill::FillReference::Cabinet, |f| {
                    match f.reference {
                        design::fill::FillReference::Opening => {
                            design::fill::FillReference::Opening
                        }
                        design::fill::FillReference::Top if plane == "horizontal" => {
                            design::fill::FillReference::Top
                        }
                        design::fill::FillReference::Right if plane == "vertical" => {
                            design::fill::FillReference::Right
                        }
                        _ => design::fill::FillReference::Cabinet,
                    }
                }),
        };
        let value = prev.as_ref().map_or(0.0, |f| f.value);
        let width = prev.as_ref().map_or(0.0, |f| f.width);
        let height = prev.as_ref().map_or(0.0, |f| f.height);
        let percent = prev.as_ref().is_some_and(|f| f.percent);
        let count = prev.as_ref().map_or(1, |f| f.count);
        let gaps = [0.0; 4];
        self.fill = Some(FillTool {
            plane,
            material,
            gaps,
            exact,
            reference,
            value,
            width,
            height,
            percent,
            count,
            typed: String::new(),
            door_system: prev.as_ref().map_or(DoorSystem::Hinged, |f| f.door_system),
            door_leaves: prev.as_ref().map_or(DoorLeaves::Single, |f| f.door_leaves),
            door_mount: prev.as_ref().map_or(DoorMount::Overlay, |f| f.door_mount),
            edge,
            gap: prev.as_ref().map_or(2.0, |f| f.gap),
            mount: prev.as_ref().map_or("overlay", |f| f.mount),
            drawer_count: prev.as_ref().map_or(3, |f| f.drawer_count),
        });
        self.show_3d_front(false);
    }

    /// The panel tool on or off: the other tools step aside; the material is the last one used or the first one.
    pub(crate) fn toggle_draw(&mut self) {
        (
            self.fill,
            self.modify,
            self.fastening,
            self.ruler,
            self.guiding,
        ) = (None, None, false, None, None);
        self.dimension = None;
        self.drawing = if self.drawing.is_some() {
            None
        } else {
            self.default_material()
        };
        if self.drawing.is_some() {
            self.show_3d_front(true);
        }
    }

    /// The panel tool's form: the material (its thickness is the panel's).
    fn draw_params(&mut self, ui: &mut egui::Ui) {
        let Some(s) = &self.session else { return };
        let project = &s.project;
        let mut import = None;
        ui.strong(crate::i18n::t("Panel by two corners"));
        crate::editors::props(ui, "draw_params", |ui| {
            crate::editors::caption(ui, "Material");
            if let Some(p) = crate::editors::choose_material(
                ui,
                "draw_mat",
                self.drawing.as_deref(),
                project,
                false,
            ) {
                if p.import {
                    import = p.name.clone();
                }
                self.drawing = p.name;
            }
            ui.end_row();
        });
        // The panel is drawn by a later click: a library entry has to be in the project by then.
        if let Some(name) = import {
            self.exec("material.use", json!({ "name": name }));
        }
        ui.weak(crate::i18n::t("Click a corner, then the opposite one; corners of parts attract the mouse. Right click or Esc — cancel."));
    }

    /// The panel tool drew a rectangle: the panel is added, selected, and the tool is done.
    pub(crate) fn draw_at(&mut self, plane: &str, size: [f64; 2], position: [f64; 3]) {
        let Some(material) = self.drawing.take() else {
            return;
        };
        self.draw_material = Some(material.clone());
        if let Some(id) = self
            .exec_ret(
                "panel.add",
                json!({ "material": material, "plane": plane, "size": size, "position": position }),
            )
            .and_then(|v| v.get("id").and_then(Value::as_u64))
        {
            self.select_object(id as u32);
        }
    }

    /// The 3D view, turned to look from the front unless it already does (or, with `flat`, looks from the front, left
    /// or top); "4 views" already have a front one.
    pub(crate) fn show_3d_front(&mut self, flat: bool) {
        self.show_pane(Pane::Model);
        let ok = if flat {
            self.viewport.flat()
        } else {
            self.viewport.front()
        };
        if !self.quad && !ok {
            self.viewport.set_view(0.0, 0.0);
        }
    }

    /// New module or panel with default dimensions; placed to the right of the modules and selected at once.
    pub(crate) fn add_object(&mut self, kind: &str) {
        // A part contains one cabinet (a corner unit is one too): the editor never adds a second one.
        if matches!(kind, "cabinet" | "wall" | "corner")
            && self
                .session
                .as_ref()
                .is_some_and(|s| !s.project.cabinets.is_empty() || !s.project.corners.is_empty())
        {
            self.error = Some(crate::i18n::t(
                "A part already has its cabinet; add shelves, partitions, panels or fronts instead.",
            ));
            return;
        }
        // A countertop on its own is not a cabinet: only one is added to a part as well.
        if kind == "countertop"
            && self
                .session
                .as_ref()
                .is_some_and(|s| !s.project.countertops.is_empty())
        {
            self.error = Some(crate::i18n::t("A part already has its countertop."));
            return;
        }
        // The last material used, the project's first or the library's first, copied into the project.
        let Some(material) = self.default_material() else {
            return;
        };
        // A free panel gets no edge banding when it is created, so no default banding is copied for it.
        let edge = if kind == "panel" {
            None
        } else {
            self.default_edge()
        };
        let Some(s) = &self.session else { return };
        let project = &s.project;
        let floor: Vec<&design::Cabinet> = project
            .cabinets
            .iter()
            .filter(|c| c.position[1] <= 0.0)
            .collect();
        // To the right of everything already there (cabinets, panels, furniture) with a 50 mm gap, otherwise the new one lands on top.
        let right = self.free_x();
        let (cmd, mut args) = match kind {
            "cabinet" => (
                "cabinet.add",
                json!({ "width": 600, "height": 820, "depth": 560, "material": material, "plinth": 100, "edge": edge, "doors": 1, "position": [right, 0, 0] }),
            ),
            "wall" => {
                // 600 mm above the countertop (or floor units); without them, 1400 mm above the floor.
                let top = project
                    .countertops
                    .iter()
                    .map(|c| {
                        c.position[1] + project.material(&c.material).map_or(38.0, |m| m.thickness)
                    })
                    .chain(floor.iter().map(|c| c.height))
                    .fold(0.0, f64::max);
                let y = if top > 0.0 { top + 600.0 } else { 1400.0 };
                let x = project
                    .cabinets
                    .iter()
                    .filter(|c| c.position[1] > 0.0)
                    .map(|c| c.position[0] + c.width)
                    .fold(0.0, f64::max);
                (
                    "cabinet.add",
                    json!({ "name": "Wall", "width": 600, "height": 720, "depth": 300, "material": material, "plinth": 0, "edge": edge, "doors": 1, "position": [x, y, 0] }),
                )
            }
            "corner" => (
                "corner.add",
                json!({ "width_x": 1000, "width_z": 1000, "height": 820, "depth": 560, "material": material, "plinth": 100, "doors": true, "edge": edge, "position": [right, 0, 0] }),
            ),
            "countertop" => {
                let x0 = floor
                    .iter()
                    .map(|c| c.position[0])
                    .fold(f64::MAX, f64::min)
                    .min(0.0);
                let x1 = floor
                    .iter()
                    .map(|c| c.position[0] + c.width)
                    .fold(600.0, f64::max);
                let top = floor.iter().map(|c| c.height).fold(720.0, f64::max);
                let depth = floor.iter().map(|c| c.depth).fold(560.0, f64::max) + 20.0;
                (
                    "countertop.add",
                    json!({ "material": material, "length": x1 - x0, "depth": depth, "position": [x0, top, 0], "edge": edge }),
                )
            }
            _ => {
                let (plane, a, b) = self.new_panel;
                (
                    "panel.add",
                    json!({ "material": material, "plane": plane, "size": [a, b], "position": [right, 0, 0] }),
                )
            }
        };
        // New furniture follows the library's default method unless the dialog picks another.
        design::methods::fill_default(cmd, &mut args);
        self.fill = None;
        self.modify = None;
        self.dimension = None;
        // A cabinet is set up in the "New cabinet" window first.
        if matches!(kind, "cabinet" | "wall") {
            self.new_cabinet = Some(NewCabinet { args, shelves: 1 });
            return;
        }
        if let Some(id) = self
            .exec_ret(cmd, args)
            .and_then(|v| v.get("id").and_then(Value::as_u64))
        {
            self.select_object(id as u32);
        }
    }

    /// The "New cabinet" window: sizes, plinth, doors, shelves and materials, then "Create".
    pub(crate) fn cabinet_window(&mut self, ctx: &egui::Context) {
        use crate::i18n::t;
        let Some(s) = &self.session else {
            self.new_cabinet = None;
            return;
        };
        let Some(nc) = &mut self.new_cabinet else {
            return;
        };
        let project = &s.project;
        // Manufacturing methods come from the project and the global library; the project keeps a copy when one is used.
        let mut methods: Vec<String> = design::methods::load()
            .into_iter()
            .map(|m| m.name)
            .collect();
        for name in project.methods.iter().map(|m| m.name.clone()) {
            if !methods.contains(&name) {
                methods.push(name);
            }
        }
        let a = &mut nc.args;
        let num = |a: &Value, k: &str| a.get(k).and_then(Value::as_f64).unwrap_or(0.0);
        let (mut open, mut create) = (true, false);
        egui::Window::new(t("New cabinet"))
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .show(ctx, |ui| {
                crate::editors::props(ui, "new_cabinet", |ui| {
                    for (key, label, min) in [
                        ("width", "Width", 100.0),
                        ("height", "Height", 100.0),
                        ("depth", "Depth", 100.0),
                    ] {
                        crate::editors::caption(ui, label);
                        if let Some(v) = crate::editors::mm(ui, num(a, key), min..=3000.0) {
                            a[key] = json!(v);
                        }
                        ui.end_row();
                    }
                    crate::editors::caption(ui, "Plinth");
                    ui.horizontal(|ui| {
                        let (plinth, legs) = (
                            num(a, "plinth"),
                            a.get("legs").and_then(Value::as_bool).unwrap_or(false),
                        );
                        let mut kind = if plinth <= 0.0 {
                            0
                        } else if legs {
                            2
                        } else {
                            1
                        };
                        for (k, label) in [(0, "none"), (1, "board"), (2, "legs")] {
                            ui.selectable_value(&mut kind, k, t(label));
                        }
                        a["legs"] = json!(kind == 2);
                        if kind == 0 {
                            a["plinth"] = json!(0);
                        } else {
                            let h = if plinth > 0.0 { plinth } else { 100.0 };
                            a["plinth"] =
                                json!(crate::editors::mm(ui, h, 10.0..=300.0).unwrap_or(h));
                        }
                    });
                    ui.end_row();
                    crate::editors::caption(ui, "Doors");
                    let mut doors = a.get("doors").and_then(Value::as_u64).unwrap_or(0);
                    let field = ui.add(egui::DragValue::new(&mut doors).range(0..=8));
                    crate::editors::labelled(ui, field);
                    a["doors"] = json!(doors);
                    ui.end_row();
                    crate::editors::caption(ui, "Method").on_hover_text(t(
                        "Manufacturing method: panel priority, drawer rules and gola profile",
                    ));
                    let value = a.get("method").and_then(Value::as_str).map(str::to_owned);
                    if let Some(v) = crate::editors::choose(
                        ui,
                        ("new_cab", "method"),
                        value.as_deref(),
                        &methods,
                        true,
                    ) {
                        match v {
                            Some(name) => a["method"] = json!(name),
                            // Chosen “—”: no method, even when the library has a default.
                            None => a["method"] = Value::Null,
                        }
                    }
                    ui.end_row();
                    crate::editors::caption(ui, "Shelves");
                    // As many as fit with at least 50 mm between them.
                    let most = ((shelf_space(project, a) - 50.0) / (thickness(project, a) + 50.0))
                        .floor()
                        .max(0.0) as u32;
                    nc.shelves = nc.shelves.min(most);
                    let field = ui.add(egui::DragValue::new(&mut nc.shelves).range(0..=most));
                    crate::editors::labelled(ui, field);
                    ui.end_row();
                    for (key, label, banding) in [
                        ("material", "Material", false),
                        ("door_material", "Door material", false),
                        ("back", "Back panel", false),
                        ("edge", "Edge banding", true),
                    ] {
                        crate::editors::caption(ui, label);
                        let value = a.get(key).and_then(Value::as_str).map(str::to_owned);
                        let picked = if banding {
                            crate::editors::choose_edge(
                                ui,
                                ("new_cab", key),
                                value.as_deref(),
                                project,
                                key != "material",
                            )
                        } else {
                            crate::editors::choose_material(
                                ui,
                                ("new_cab", key),
                                value.as_deref(),
                                project,
                                key != "material",
                            )
                        };
                        if let Some(p) = picked {
                            // A library entry goes into the arguments as is: `create_cabinet` copies it into the project first.
                            a[key] = json!(p.name);
                        }
                        ui.end_row();
                    }
                });
                ui.separator();
                create = ui.button(t("Create")).clicked()
                    || ui.input(|i| i.key_pressed(egui::Key::Enter));
            });
        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            open = false;
        }
        if create {
            let (args, shelves) = (nc.args.clone(), nc.shelves);
            self.new_cabinet = None;
            self.create_cabinet(args, shelves);
        } else if !open {
            self.new_cabinet = None;
        }
    }

    /// Adds the cabinet from the "New cabinet" window with `shelves` shelves spaced evenly inside it and selects it.
    /// Materials and bandings from the library are copied into the project first, each its own undo step. A floor
    /// cabinet goes to the right of what is there now.
    fn create_cabinet(&mut self, mut args: Value, shelves: u32) {
        let Some(s) = &self.session else { return };
        let (space, t) = (shelf_space(&s.project, &args), thickness(&s.project, &args));
        // Shelf heights are from the inner bottom; the gaps between them are equal.
        let gap = (space - f64::from(shelves) * t) / f64::from(shelves + 1);
        args["shelves"] = json!((1..=shelves).map(|i| json!({ "section": 0, "height": (gap * f64::from(i) + t * f64::from(i - 1)).round() })).collect::<Vec<_>>());
        if args
            .get("position")
            .and_then(|p| p.get(1))
            .and_then(Value::as_f64)
            .unwrap_or(0.0)
            <= 0.0
        {
            args["position"][0] = json!(self.free_x());
        }
        // Materials and edge bandings from the library are copied into the project first: `cabinet.add` only
        // names project entries.
        self.use_from_library(&args);
        if let Some(id) = self
            .exec_ret("cabinet.add", args)
            .and_then(|v| v.get("id").and_then(Value::as_u64))
        {
            self.select_object(id as u32);
        }
    }

    /// X from which a new object won't overlap existing ones: right edge of all parts and furniture + 50 mm.
    pub(crate) fn free_x(&self) -> f64 {
        let parts = self
            .parts
            .as_ref()
            .map(|p| {
                p.iter()
                    .map(|p| p.origin[0] + p.size[0])
                    .fold(f64::MIN, f64::max)
            })
            .unwrap_or(f64::MIN);
        let furniture = self.session.as_ref().map_or(f64::MIN, |s| {
            design::furniture(&s.project)
                .iter()
                .map(|(f, fr)| {
                    (0..8)
                        .map(|c| {
                            fr.apply([
                                if c & 1 == 0 { f.lo[0] } else { f.hi[0] },
                                if c & 2 == 0 { f.lo[1] } else { f.hi[1] },
                                if c & 4 == 0 { f.lo[2] } else { f.hi[2] },
                            ])[0]
                        })
                        .fold(f64::MIN, f64::max)
                })
                .fold(f64::MIN, f64::max)
        });
        let right = parts.max(furniture);
        if right == f64::MIN {
            0.0
        } else {
            (right + 50.0).round()
        }
    }

    /// Select an object by number: its first part.
    pub(crate) fn select_object(&mut self, id: u32) {
        let Ok(parts) = &self.parts else { return };
        if let Some(i) = parts.iter().position(|p| p.owner == id || p.id == id) {
            self.selection.clear();
            self.furniture_sel = None;
            self.select(Some(i));
        }
    }

    /// "Into opening" parameters: material, gaps or front type.
    fn fill_params(&mut self, ui: &mut egui::Ui) {
        let Some(s) = &self.session else { return };
        let project = &s.project;
        let hover = self.fill_hover();
        let Some(t) = &mut self.fill else { return };
        let (mut import, mut import_edge) = (None, None);
        let mut insert_at: Option<[f64; 2]> = None;
        let title = match t.plane {
            "horizontal" => "Shelf into an opening",
            "vertical" => "Partition into an opening",
            "front" => "Front panel into an opening",
            "door" => "Door into an opening",
            _ => "Drawers into an opening",
        };
        ui.strong(crate::i18n::t(title));
        crate::editors::props(ui, "fill_params", |ui| {
            crate::editors::caption(ui, "Material");
            if let Some(p) =
                crate::editors::choose_material(ui, "fill_mat", Some(&t.material), project, false)
            {
                if p.import {
                    import = p.name.clone();
                }
                if let Some(name) = p.name {
                    t.material = name;
                }
            }
            ui.end_row();
            if t.plane == "door" {
                crate::editors::caption(ui, "Type");
                let field = egui::ComboBox::from_id_salt("fill_door_type")
                    .width(120.0)
                    .selected_text(crate::i18n::t(t.door_system.label()))
                    .show_ui(ui, |ui| {
                        for d in DoorSystem::ALL {
                            ui.selectable_value(&mut t.door_system, d, crate::i18n::t(d.label()));
                        }
                    });
                crate::editors::labelled(ui, field.response);
                ui.end_row();
                crate::editors::caption(ui, "Edge banding");
                if let Some(p) =
                    crate::editors::choose_edge(ui, "fill_edge", t.edge.as_deref(), project, true)
                {
                    if p.import {
                        import_edge = p.name.clone();
                    }
                    t.edge = p.name;
                }
                ui.end_row();
                if t.door_system == DoorSystem::Sliding {
                    crate::editors::caption(ui, "Leaves");
                    ui.weak(crate::i18n::t("two leaves, two tracks, 50 mm overlap"));
                    crate::editors::forget_caption(ui);
                    ui.end_row();
                    return;
                }
                crate::editors::caption(ui, "Leaves");
                ui.horizontal_wrapped(|ui| {
                    for leaves in DoorLeaves::ALL {
                        ui.selectable_value(
                            &mut t.door_leaves,
                            leaves,
                            crate::i18n::t(leaves.label()),
                        );
                    }
                });
                ui.end_row();
                crate::editors::caption(ui, "Mounting");
                ui.horizontal_wrapped(|ui| {
                    for mount in DoorMount::ALL {
                        ui.selectable_value(
                            &mut t.door_mount,
                            mount,
                            crate::i18n::t(mount.label()),
                        );
                    }
                });
                ui.end_row();
                crate::editors::caption(ui, "Gap");
                crate::expr::add(ui, &mut t.gap, |d| {
                    d.range(0.0..=50.0).suffix(crate::i18n::t(" mm"))
                });
                ui.end_row();
                return;
            }
            if t.plane == "drawers" {
                crate::editors::caption(ui, "Mounting");
                ui.horizontal_wrapped(|ui| {
                    for (m, label) in [
                        ("overlay", "overlay"),
                        ("half", "half overlay"),
                        ("inset", "inset"),
                    ] {
                        ui.selectable_value(&mut t.mount, m, crate::i18n::t(label));
                    }
                });
                ui.end_row();
                crate::editors::caption(ui, "Drawers").on_hover_text(crate::i18n::t(
                    "The drawer fronts share the height of the opening automatically",
                ));
                let field = ui.add(
                    egui::DragValue::new(&mut t.drawer_count)
                        .range(1..=20)
                        .speed(1.0),
                );
                crate::editors::labelled(ui, field);
                ui.end_row();
                return;
            }
            if t.plane == "front" {
                use cabinetcraft_core::design::fill::FillReference;
                crate::editors::caption(ui, "Reference");
                let field = egui::ComboBox::from_id_salt("fill_front_ref")
                    .width(120.0)
                    .selected_text(crate::i18n::t(match t.reference {
                        FillReference::Back => "From opening back",
                        _ => "From opening front",
                    }))
                    .show_ui(ui, |ui| {
                        ui.selectable_value(
                            &mut t.reference,
                            FillReference::Front,
                            crate::i18n::t("From opening front"),
                        );
                        ui.selectable_value(
                            &mut t.reference,
                            FillReference::Back,
                            crate::i18n::t("From opening back"),
                        );
                    });
                crate::editors::labelled(ui, field.response);
                ui.end_row();
                crate::editors::caption(ui, "Unit");
                let before_unit = t.percent;
                let field = egui::ComboBox::from_id_salt("fill_front_unit")
                    .width(120.0)
                    .selected_text(if t.percent { "%" } else { "mm" })
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut t.percent, false, "mm");
                        ui.selectable_value(&mut t.percent, true, "%");
                    });
                crate::editors::labelled(ui, field.response);
                if t.percent != before_unit {
                    t.value = if t.percent { 50.0 } else { 0.0 };
                }
                ui.end_row();
                crate::editors::caption(ui, "Depth");
                let percent = t.percent;
                let resp = crate::expr::add(ui, &mut t.value, |d| {
                    if percent {
                        d.range(0.0..=100.0).speed(0.5).suffix(" %")
                    } else {
                        d.range(0.0..=6000.0)
                            .speed(1.0)
                            .suffix(crate::i18n::t(" mm"))
                    }
                });
                let _ = resp;
                ui.end_row();
                crate::editors::caption(ui, "Width");
                crate::expr::add(ui, &mut t.width, |d| {
                    d.range(0.0..=6000.0)
                        .speed(1.0)
                        .suffix(crate::i18n::t(" mm"))
                })
                .on_hover_text(crate::i18n::t("0 = fill the opening"));
                ui.end_row();
                crate::editors::caption(ui, "Height");
                crate::expr::add(ui, &mut t.height, |d| {
                    d.range(0.0..=6000.0)
                        .speed(1.0)
                        .suffix(crate::i18n::t(" mm"))
                })
                .on_hover_text(crate::i18n::t("0 = fill the opening"));
                ui.end_row();
                crate::editors::caption(ui, "Place");
                let resp = ui
                    .add_enabled(hover.is_some(), egui::Button::new(crate::i18n::t("Insert")))
                    .on_disabled_hover_text(crate::i18n::t(
                        "Hover an opening in the front view, then press Insert",
                    ));
                if resp.clicked() {
                    insert_at = hover;
                }
                crate::editors::forget_caption(ui);
                ui.end_row();
            } else {
                use cabinetcraft_core::design::fill::FillReference;
                crate::editors::caption(ui, "Divisions");
                let before_count = t.count;
                let resp = ui
                    .add(egui::DragValue::new(&mut t.count).range(1..=50).speed(0.2))
                    .on_hover_text(crate::i18n::t(
                        "Number of panels to add; more than one are spread evenly in the opening",
                    ));
                crate::editors::labelled(ui, resp);
                if t.count != before_count {
                    t.typed.clear();
                }
                ui.end_row();
                if t.count > 1 {
                    ui.weak(crate::i18n::t("Spread evenly in the opening"));
                    crate::editors::forget_caption(ui);
                    ui.end_row();
                } else {
                    crate::editors::caption(ui, "Exact position");
                    let before_exact = t.exact;
                    let resp = ui.checkbox(&mut t.exact, "");
                    crate::editors::labelled(ui, resp);
                    if t.exact != before_exact && !t.exact {
                        t.typed.clear();
                    }
                    ui.end_row();
                    if t.exact {
                        crate::editors::caption(ui, "Reference");
                        let (cab_label, open_label, edge_label, edge_ref) =
                            if t.plane == "horizontal" {
                                (
                                    "From cabinet bottom",
                                    "From opening bottom",
                                    "From cabinet top",
                                    FillReference::Top,
                                )
                            } else {
                                (
                                    "From cabinet left",
                                    "From opening left",
                                    "From cabinet right",
                                    FillReference::Right,
                                )
                            };
                        let field = egui::ComboBox::from_id_salt("fill_reference")
                            .width(140.0)
                            .selected_text(crate::i18n::t(match t.reference {
                                FillReference::Opening => open_label,
                                FillReference::Top => edge_label,
                                FillReference::Right => edge_label,
                                _ => cab_label,
                            }))
                            .show_ui(ui, |ui| {
                                ui.selectable_value(
                                    &mut t.reference,
                                    FillReference::Cabinet,
                                    crate::i18n::t(cab_label),
                                );
                                ui.selectable_value(
                                    &mut t.reference,
                                    edge_ref,
                                    crate::i18n::t(edge_label),
                                );
                                ui.selectable_value(
                                    &mut t.reference,
                                    FillReference::Opening,
                                    crate::i18n::t(open_label),
                                );
                            });
                        crate::editors::labelled(ui, field.response);
                        ui.end_row();
                        crate::editors::caption(ui, "Unit");
                        let before_unit = t.percent;
                        let field = egui::ComboBox::from_id_salt("fill_unit")
                            .width(120.0)
                            .selected_text(if t.percent { "%" } else { "mm" })
                            .show_ui(ui, |ui| {
                                ui.selectable_value(&mut t.percent, false, "mm");
                                ui.selectable_value(&mut t.percent, true, "%");
                            });
                        crate::editors::labelled(ui, field.response);
                        if t.percent != before_unit {
                            t.typed.clear();
                            t.value = if t.percent { 50.0 } else { 0.0 };
                        }
                        ui.end_row();
                        crate::editors::caption(
                            ui,
                            if t.plane == "horizontal" {
                                "Height Y"
                            } else {
                                "Position X"
                            },
                        );
                        let percent = t.percent;
                        let resp = crate::expr::add(ui, &mut t.value, |d| {
                            if percent {
                                d.range(0.0..=100.0).speed(0.5).suffix(" %")
                            } else {
                                d.range(-1000.0..=6000.0)
                                    .speed(1.0)
                                    .suffix(crate::i18n::t(" mm"))
                            }
                        });
                        if resp.changed() {
                            t.typed.clear();
                        }
                        ui.end_row();
                    }
                }
                crate::editors::caption(ui, "Place");
                let resp = ui
                    .add_enabled(hover.is_some(), egui::Button::new(crate::i18n::t("Insert")))
                    .on_disabled_hover_text(crate::i18n::t(
                        "Hover an opening in the front view, then press Insert",
                    ));
                if resp.clicked() {
                    insert_at = hover;
                }
                crate::editors::forget_caption(ui);
                ui.end_row();
                if t.count == 1 && t.exact {
                    ui.weak(crate::i18n::t(
                        "Click in the front view or press Insert: this exact position is used",
                    ));
                    crate::editors::forget_caption(ui);
                    ui.end_row();
                }
            }
        });
        // The panel is placed by a later click: a library entry has to be in the project by then.
        if let Some(name) = import {
            self.exec("material.use", json!({ "name": name }));
        }
        if let Some(name) = import_edge {
            self.exec("edge.use", json!({ "name": name }));
        }
        if let Some(at) = insert_at {
            self.fill_at(at);
        }
    }

    /// Parameters for move, copy, rotate, mirror and the "Apply" button (or Enter).
    fn modify_params(&mut self, ui: &mut egui::Ui) {
        let Some(m) = self.modify else { return };
        ui.strong(crate::i18n::t(m.title()));
        let ids = self.targets();
        if ids.is_empty() {
            ui.weak(crate::i18n::t("Select parts by clicking, then “Apply”."));
            return;
        }
        let Some((lo, hi)) = self.selection_bounds() else {
            return;
        };
        let center: [f64; 3] = std::array::from_fn(|k| ((lo[k] + hi[k]) / 2.0).round());
        let (d, axis, angle, count) = &mut self.actions;
        crate::editors::props(ui, "modify_params", |ui| match m {
            Modify::Move | Modify::Copy => {
                for (k, l) in ["dX", "dY", "dZ"].iter().enumerate() {
                    crate::editors::caption(ui, l);
                    crate::expr::add(ui, &mut d[k], |d| {
                        d.speed(1.0).suffix(crate::i18n::t(" mm"))
                    });
                    ui.end_row();
                }
                if m == Modify::Copy {
                    crate::editors::caption(ui, "Copies");
                    crate::expr::add(ui, count, |d| d.range(1..=100));
                    ui.end_row();
                }
            }
            Modify::Rotate | Modify::Mirror | Modify::MirrorCopy => {
                crate::editors::caption(
                    ui,
                    if m == Modify::Rotate {
                        "Axis"
                    } else {
                        "Across axis"
                    },
                );
                ui.horizontal(|ui| {
                    for a in ['x', 'y', 'z'] {
                        ui.selectable_value(axis, a, a.to_ascii_uppercase().to_string());
                    }
                });
                ui.end_row();
                if m == Modify::Rotate {
                    crate::editors::caption(ui, "Angle");
                    crate::expr::add(ui, angle, |d| d.range(-360.0..=360.0).suffix("°"));
                    ui.end_row();
                }
            }
        });
        let k = match *axis {
            'x' => 0,
            'y' => 1,
            _ => 2,
        };
        let apply = ui.button(crate::i18n::t("Apply (Enter)")).clicked()
            || (!ui.ctx().text_edit_focused() && ui.input(|i| i.key_pressed(egui::Key::Enter)));
        if !apply {
            return;
        }
        let (cmd, args) = match m {
            Modify::Move => ("object.move", json!({ "ids": ids, "d": *d })),
            Modify::Copy => (
                "object.copy",
                json!({ "ids": ids, "d": *d, "count": *count }),
            ),
            Modify::Rotate => (
                "object.rotate",
                json!({ "ids": ids, "axis": axis.to_string(), "angle": *angle, "center": center }),
            ),
            Modify::Mirror => (
                "object.mirror",
                json!({ "ids": ids, "axis": axis.to_string(), "at": center[k] }),
            ),
            Modify::MirrorCopy => (
                "object.mirror",
                json!({ "ids": ids, "axis": axis.to_string(), "at": hi[k], "copy": true }),
            ),
        };
        self.exec(cmd, args);
        self.modify = None;
    }

    /// Fasteners: type from the catalog, a description and "Place on selection".
    /// A cabinet or corner module gets fasteners as a whole (all joints), individual panels on their own joints.
    fn fastener_params(&mut self, ui: &mut egui::Ui) {
        let Some(s) = &self.session else { return };
        let project = s.project.clone();
        ui.strong(crate::i18n::t("Fasteners"));
        let names = crate::editors::fastener_names(&project);
        let mut cmds_def: Option<cabinetcraft_core::fasteners::Def> = None;
        crate::editors::props(ui, "fastener_params", |ui| {
            crate::editors::caption(ui, "Type");
            if let Some(Some(v)) = crate::editors::choose(
                ui,
                "fast_tool_kind",
                Some(&self.fastener_kind),
                &names,
                false,
            ) {
                self.fastener_kind = v;
            }
            ui.end_row();
            crate::editors::caption(ui, "Cam cup");
            ui.horizontal(|ui| {
                ui.selectable_value(&mut self.fastener_outside, false, crate::i18n::t("inside"));
                ui.selectable_value(&mut self.fastener_outside, true, crate::i18n::t("outside"));
            })
            .response
            .on_hover_text(crate::i18n::t("Which face gets the ⌀15 cup: inside the carcass (top of the bottom, underside of the top) or outside. For free panels; “Apply” also changes fasteners already there"));
            ui.end_row();
            // The chosen catalogue entry: the 32 mm system and spare holes (shelf supports); a change rewrites the entry in the project.
            if let Ok(def) = project.def(&self.fastener_kind) {
                let mut changed = def.clone();
                crate::editors::caption(ui, "32 mm system").on_hover_text(crate::i18n::t("Spacing between points is a multiple of 32 mm and the points are centred on the joint, as drilling heads need"));
                let mut on = def.grid > 0.0;
                let field = ui.checkbox(&mut on, "");
                if crate::editors::labelled(ui, field).changed() {
                    changed.grid = if on {
                        cabinetcraft_core::fasteners::GRID
                    } else {
                        0.0
                    };
                }
                ui.end_row();
                // Spare holes make sense for a fastener drilled into the upright only (a shelf support).
                let single = def.holes.len() == 1 && def.holes[0].panel == 'a';
                if changed.grid > 0.0 && single {
                    crate::editors::caption(ui, "Spare holes").on_hover_text(crate::i18n::t("Extra holes 32 mm apart under and over each shelf support, so the shelf can be moved"));
                    ui.horizontal(|ui| {
                        for k in 0..2 {
                            let mut n = changed.rows[k];
                            let r = crate::expr::add(ui, &mut n, |d| {
                                d.range(0..=10).fixed_decimals(0).prefix(crate::i18n::t(
                                    if k == 0 { "below " } else { "above " },
                                ))
                            });
                            if (r.drag_stopped() || (r.changed() && !r.dragged()))
                                && n != def.rows[k]
                            {
                                changed.rows[k] = n;
                            }
                        }
                    });
                    ui.end_row();
                }
                crate::editors::caption(ui, "Price per piece");
                if def.items.is_empty() {
                    let mut price = changed.price;
                    let r = crate::expr::add(ui, &mut price, |d| d.range(0.0..=1e6).speed(0.1));
                    if (r.drag_stopped() || (r.changed() && !r.dragged())) && price != def.price {
                        changed.price = price;
                    }
                } else {
                    // A composite fastener is bought as its parts: the estimate prices those.
                    ui.weak(crate::i18n::t("by its parts"));
                }
                ui.end_row();
                if changed != def {
                    cmds_def = Some(changed);
                }
            }
        });
        if let Some(d) = cmds_def.take() {
            self.exec("fastener.def", serde_json::to_value(d).unwrap_or_default());
        }
        ui.weak(crate::i18n::t("Select a cabinet (click any of its parts) or several free panels (Ctrl+click) and press “Apply”. Holes with coordinates appear on both parts of every joint."));
        let ids = self.targets();
        let go = ui
            .add_enabled(
                !ids.is_empty(),
                egui::Button::new(crate::i18n::t("Apply to selection")),
            )
            .clicked();
        if !go {
            return;
        }
        let kind = self.fastener_kind.clone();
        let mut panels = Vec::new();
        let mut modules = 0;
        for id in ids {
            if project.cabinets.iter().any(|c| c.id == id) {
                self.exec("cabinet.set", json!({ "id": id, "fastener": kind }));
                modules += 1;
            } else if project.corners.iter().any(|c| c.id == id) {
                self.exec("corner.set", json!({ "id": id, "fastener": kind }));
                modules += 1;
            } else {
                // Panel or block: all individual panels inside.
                let Ok(parts) = &self.parts else { continue };
                panels.extend(
                    parts
                        .iter()
                        .filter(|p| p.id != 0 && (p.id == id || p.owner == id))
                        .map(|p| p.id),
                );
            }
        }
        panels.sort_unstable();
        panels.dedup();
        let mut joints = 0;
        if panels.len() >= 2
            && let Some(r) = self.exec_ret(
                "fastener.auto",
                json!({ "kind": kind, "ids": panels, "outside": self.fastener_outside }),
            )
        {
            joints = r.get("ids").and_then(Value::as_array).map_or(0, Vec::len);
        }
        // Fasteners already placed between the selected panels go to the chosen side.
        let stale: Vec<u32> = self.session.as_ref().map_or(Vec::new(), |s| {
            s.project
                .fasteners
                .iter()
                .filter(|f| {
                    panels.contains(&f.a)
                        && panels.contains(&f.b)
                        && f.outside != self.fastener_outside
                })
                .map(|f| f.id)
                .collect()
        });
        for id in stale {
            self.exec(
                "fastener.set",
                json!({ "id": id, "outside": self.fastener_outside }),
            );
        }
        self.status = crate::i18n::t(format!(
            "“{kind}” fasteners: cabinets {modules}, panel joints {joints}"
        ));
        if modules == 0 && joints == 0 && self.error.is_none() {
            self.error = Some(crate::i18n::t(
                "No joints found: panels must touch — the edge of one on the face of the other.",
            ));
        }
        self.fastening = false;
    }

    /// Status bar hint: what to do next.
    pub(crate) fn hint(&self) -> String {
        if self.guiding.is_some() {
            return "Guide lines: click in the front view — a vertical line, with Shift — a horizontal one; drag a line to move it. A Z line — by number on the left. Esc exits.".into();
        }
        if self.fastening {
            return "Fasteners: select a cabinet or panels (Ctrl for several) and press “Apply to selection”. Esc exits.".into();
        }
        if let Some(t) = &self.fill {
            let what = match t.plane {
                "horizontal" => "a shelf",
                "vertical" => "a partition",
                "front" => "a front panel",
                "door" => "a door",
                _ => "drawers",
            };
            return format!(
                "Click inside an opening in the front view to place {what}. Esc exits the tool."
            );
        }
        if let Some(m) = self.modify {
            return if self.targets().is_empty() {
                format!(
                    "{}: select parts by clicking (Ctrl for several). Esc exits.",
                    m.title()
                )
            } else {
                format!(
                    "{}: set the parameters on the left and press “Apply” or Enter. Esc exits.",
                    m.title()
                )
            };
        }
        match &self.session {
            None => "The Bazis model is read-only. The lock at the top makes it editable.".into(),
            Some(s) if s.project.materials.is_empty() && design::catalog::load_materials().is_empty() => "Start with a material: “Libraries” menu → “Materials”.".into(),
            Some(_) if self.selection.is_empty() && self.furniture_sel.is_none() => {
                "Pick a tool on the left or click a part. In 3D: left drag rotates, right drag pans, wheel zooms.".into()
            }
            Some(_) => "Drag the selected part with the mouse to move it along an axis. Properties are on the right. Del deletes, right click opens the menu, Esc clears the selection.".into(),
        }
    }
}

/// The "New cabinet" window: the `cabinet.add` parameters being set up and how many shelves to put in.
pub(crate) struct NewCabinet {
    pub args: Value,
    pub shelves: u32,
}

/// Board thickness of the cabinet being set up (its material), mm.
fn thickness(p: &design::Project, args: &Value) -> f64 {
    let Some(name) = args.get("material").and_then(Value::as_str) else {
        return 16.0;
    };
    if let Ok(m) = p.material(name) {
        return m.thickness;
    }
    // The "New cabinet" window lists the library too: before "Create" the material is not in the project yet.
    design::catalog::load_materials()
        .into_iter()
        .find(|m| m.name == name)
        .map_or(16.0, |m| m.thickness)
}

/// Height inside the cabinet being set up, between the bottom and the top, mm.
fn shelf_space(p: &design::Project, args: &Value) -> f64 {
    let get = |k: &str| args.get(k).and_then(Value::as_f64).unwrap_or(0.0);
    get("height") - get("plinth") - 2.0 * thickness(p, args)
}
