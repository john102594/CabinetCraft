//! Project window (`.cabprj`): instances of saved parts, room surfaces, cut workspace and estimate.
//!
//! It is a separate window from the part editor: assembly tools never create or edit a part,
//! they place frozen snapshots and change only instance overrides.

use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};

use cabinetcraft_core::assembly::{self, Assembly, SourceState, SourceStatus};
use cabinetcraft_core::budget::{self, Budget, Kind};
use cabinetcraft_core::cut::Group;
use cabinetcraft_core::design::Part;
use cabinetcraft_core::nest::{Engine, Params};
use cabinetcraft_core::partlib::{self, Entry};
use eframe::egui::{self, Align2, Color32, FontId, Pos2, Rect, Sense, Stroke, Vec2};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tab {
    Instances,
    Room,
    Cut,
    Budget,
    Library,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum RoomTool {
    Wall,
    Floor,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum DistributeAxis {
    X,
    Z,
}

impl DistributeAxis {
    fn as_str(self) -> &'static str {
        match self {
            Self::X => "x",
            Self::Z => "z",
        }
    }
}

const ROOM_MIN_ZOOM: f32 = 0.005;
const ROOM_MAX_ZOOM: f32 = 20.0;
const ROOM_DEFAULT_ZOOM: f32 = 0.12;
const ROOM_FIT_MARGIN: f32 = 24.0;
/// Smallest height the room plan keeps in very short windows.
const PLAN_MIN_HEIGHT: f32 = 180.0;
/// Gap kept below the plan so it never touches the panel edge.
const PLAN_BOTTOM_MARGIN: f32 = 6.0;
/// Height used when the surrounding layout offers no finite height (a scroll area, for example).
const PLAN_FALLBACK_HEIGHT: f32 = 480.0;

/// Box of one part in the wireframe preview: minimum and maximum corners, mm.
type WireBox = ([f64; 3], [f64; 3]);

#[derive(Clone, Default)]
struct FurnitureAsset {
    mesh: std::sync::Arc<Vec<cabinetcraft_core::panel::Tri>>,
    model: Option<std::sync::Arc<cabinetcraft_core::model3d::Model>>,
}

struct PlanItem {
    id: u32,
    lo: [f64; 2],
    hi: [f64; 2],
    /// The same box in 3D: the connection assistant snaps against it.
    lo3: [f64; 3],
    hi3: [f64; 3],
}

/// A numeric field edit is finished: drag released or typed from the keyboard.
fn edit_done(r: &egui::Response) -> bool {
    r.drag_stopped() || (r.changed() && !r.dragged())
}

/// Whether a furniture source is a 3D component model (GLB/glTF/OBJ) rather than Bazis hardware.
fn is_component_model(source: &str) -> bool {
    std::path::Path::new(source)
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase)
        .is_some_and(|e| matches!(e.as_str(), "glb" | "gltf" | "obj"))
}

/// New position for an instance dragged in 3D: the floor axes snap to the 10 mm grid used by the
/// plan, the height follows a height drag and is kept otherwise (the viewport moves one axis).
fn dragged_position(position: [f64; 3], delta: [f64; 3], snap: bool) -> [f64; 3] {
    let grid = |v: f64| if snap { (v / 10.0).round() * 10.0 } else { v };
    [
        grid(position[0] + delta[0]),
        position[1] + delta[1],
        grid(position[2] + delta[2]),
    ]
}

/// Arguments for `instance.distribute`: the fixed gap is only sent when requested.
fn distribute_args(ids: &[u32], axis: DistributeAxis, fixed: bool, gap: f64) -> serde_json::Value {
    if fixed {
        serde_json::json!({"ids": ids, "axis": axis.as_str(), "gap": gap})
    } else {
        serde_json::json!({"ids": ids, "axis": axis.as_str()})
    }
}

/// Signature of the instances whose source changed: ids and paths, order independent.
/// An empty signature means no changed sources.
fn changed_source_signature(status: &[SourceStatus]) -> String {
    let mut entries: Vec<String> = status
        .iter()
        .filter(|s| s.state == SourceState::Changed)
        .map(|s| format!("{}:{}", s.instance, s.path))
        .collect();
    entries.sort();
    entries.join("\n")
}

/// Whether the compact source prompt was dismissed for exactly this changed set.
fn prompt_dismissed(signature: &str, dismissed: Option<&str>) -> bool {
    !signature.is_empty() && dismissed == Some(signature)
}

/// Owner id of the ceiling slab, hidden from the Instances 3D preview: with the roof on, the
/// closed room hides the kitchen from the default axonometric view.
fn ceiling_owner(doc: &Assembly) -> Option<u32> {
    doc.ceiling.as_ref().map(|c| c.id)
}

fn hides_ceiling(ceiling_id: Option<u32>, part_owner: u32) -> bool {
    ceiling_id == Some(part_owner)
}

/// Scale and pan that fit `bounds` (`[min_x, min_z, max_x, max_z]`, mm) inside `size` (px),
/// leaving `margin` pixels on every side and centring the room on the plan rect.
fn fit_room_view(bounds: [f64; 4], size: Vec2, margin: f32) -> (f32, Vec2) {
    let [min_x, min_z, max_x, max_z] = bounds;
    let width = (max_x - min_x).max(1.0) as f32;
    let depth = (max_z - min_z).max(1.0) as f32;
    let usable_w = (size.x - 2.0 * margin).max(1.0);
    let usable_h = (size.y - 2.0 * margin).max(1.0);
    let zoom = (usable_w / width)
        .min(usable_h / depth)
        .clamp(ROOM_MIN_ZOOM, ROOM_MAX_ZOOM);
    let center_x = ((min_x + max_x) * 0.5) as f32;
    let center_z = ((min_z + max_z) * 0.5) as f32;
    (zoom, Vec2::new(-center_x * zoom, -center_z * zoom))
}

/// Fits a non-empty room, or returns the calm default view for an empty room.
fn fit_room_or_default(bounds: Option<[f64; 4]>, size: Vec2) -> (f32, Vec2) {
    match bounds {
        Some(bounds) => fit_room_view(bounds, size, ROOM_FIT_MARGIN),
        None => (ROOM_DEFAULT_ZOOM, Vec2::ZERO),
    }
}

/// Height of the room plan: all the remaining height of the Room tab below the controls, minus
/// a small bottom margin, with a sensible minimum for very short windows.
fn plan_height(available: f32) -> f32 {
    let available = if available.is_finite() {
        available
    } else {
        PLAN_FALLBACK_HEIGHT
    };
    (available - PLAN_BOTTOM_MARGIN).max(PLAN_MIN_HEIGHT)
}

/// One box per part of a part or project file, for the wireframe preview.
fn wire_boxes(path: &Path) -> Result<Vec<WireBox>, String> {
    let job = cabinetcraft_core::job::Job::open(path)?;
    let project = job
        .project
        .ok_or_else(|| crate::i18n::t("No parts in this file"))?;
    let parts = cabinetcraft_core::design::build(&project)?;
    Ok(parts
        .iter()
        .map(|p| (p.origin, std::array::from_fn(|k| p.origin[k] + p.size[k])))
        .collect())
}

/// Draws the boxes as an axonometric wireframe, fitted inside `rect`.
fn draw_wire(painter: &egui::Painter, rect: Rect, boxes: &[WireBox], ink: Color32) {
    let Some((lo, hi)) = boxes.iter().copied().reduce(|(alo, ahi), (blo, bhi)| {
        (
            std::array::from_fn(|k| alo[k].min(blo[k])),
            std::array::from_fn(|k| ahi[k].max(bhi[k])),
        )
    }) else {
        return;
    };
    let center: [f64; 3] = std::array::from_fn(|k| (lo[k] + hi[k]) / 2.0);
    let iso = |p: [f64; 3]| {
        let (x, y, z) = (p[0] - center[0], p[1] - center[1], p[2] - center[2]);
        Vec2::new(((x - z) * 0.866) as f32, (-y + (x + z) * 0.5) as f32)
    };
    let corners: Vec<[Vec2; 8]> = boxes
        .iter()
        .map(|&(a, b)| {
            std::array::from_fn(|k| {
                iso([
                    if k & 1 == 0 { a[0] } else { b[0] },
                    if k & 2 == 0 { a[1] } else { b[1] },
                    if k & 4 == 0 { a[2] } else { b[2] },
                ])
            })
        })
        .collect();
    let (mut min, mut max) = (Vec2::splat(f32::INFINITY), Vec2::splat(f32::NEG_INFINITY));
    for c in corners.iter().flatten() {
        min = min.min(*c);
        max = max.max(*c);
    }
    let extent = (max - min).max(Vec2::splat(1.0));
    let scale = (rect.width() / extent.x).min(rect.height() / extent.y) * 0.82;
    let offset = rect.center().to_vec2() - (min + max) * 0.5 * scale;
    let at = |p: Vec2| (p * scale + offset).to_pos2();
    let edges = [
        (0, 1),
        (2, 3),
        (4, 5),
        (6, 7),
        (0, 2),
        (1, 3),
        (4, 6),
        (5, 7),
        (0, 4),
        (1, 5),
        (2, 6),
        (3, 7),
    ];
    let stroke = Stroke::new(1.0, ink.gamma_multiply(0.85));
    for c in &corners {
        for (a, b) in edges {
            painter.line_segment([at(c[a]), at(c[b])], stroke);
        }
    }
}

pub struct State {
    pub doc: Assembly,
    pub path: PathBuf,
    pub dirty: bool,
    /// Whether the "Project parameters" dialog is open.
    params_open: bool,
    tab: Tab,
    selected: Option<u32>,
    /// Further instances selected with Ctrl+click; `selected` stays the primary one.
    selected_more: Vec<u32>,
    error: Option<String>,
    /// Positive result of the last check.
    notice: Option<String>,
    status: Vec<SourceStatus>,
    plan: Vec<PlanItem>,
    groups: Vec<Group>,
    budget: Option<Budget>,
    params: Params,
    zoom: f32,
    pan: Vec2,
    room: Option<RoomTool>,
    points: Vec<[f64; 2]>,
    wall_height: f64,
    wall_thickness: f64,
    wall_material: String,
    floor_thickness: f64,
    floor_material: String,
    snap: bool,
    entries: Vec<Entry>,
    lib_search: String,
    lib_category: String,
    lib_selected: Option<usize>,
    lib_categories: String,
    lib_tags: String,
    lib_description: String,
    lib_favorites: bool,
    lib_collection: String,
    lib_favorite: bool,
    lib_entry_collection: String,
    /// Cached library thumbnail: file path and its texture.
    preview: Option<(String, egui::TextureHandle)>,
    /// Model picked in the left panel of the assembly, waiting for «Add to project».
    model_file: Option<PathBuf>,
    /// Wireframe boxes of that model, for the preview: the file and one box per part.
    wire: Option<(PathBuf, Vec<WireBox>)>,
    /// Why the wireframe preview could not be built.
    wire_error: Option<String>,
    parts: Vec<Part>,
    /// Loaded furniture/component models by source path (read once).
    meshes: std::collections::HashMap<String, FurnitureAsset>,
    revision: u64,
    viewport: crate::viewport::Viewport,
    join_to: Option<u32>,
    array_rows: u32,
    array_cols: u32,
    array_dx: f64,
    array_dz: f64,
    distribute_gap: f64,
    distribute_fixed: bool,
    distribute_axis: DistributeAxis,
    /// Signature of changed sources the user chose to leave as embedded snapshots.
    dismissed_source: Option<String>,
    source_details_open: bool,
    /// When true the room plan refits on entry and whenever its rect changes.
    room_fit_auto: bool,
    room_fit_size: Option<Vec2>,
    undo: Vec<Assembly>,
    redo: Vec<Assembly>,
}

impl State {
    pub fn open(path: &Path) -> Result<Self, String> {
        let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let mut doc = Assembly::load(&text)?;
        doc.set_base_dir(path.parent().map(std::path::Path::to_path_buf));
        let mut s = State {
            doc,
            path: path.to_path_buf(),
            dirty: false,
            params_open: false,
            tab: Tab::Instances,
            selected: None,
            selected_more: Vec::new(),
            error: None,
            notice: None,
            status: Vec::new(),
            plan: Vec::new(),
            groups: Vec::new(),
            budget: None,
            params: Params {
                sheet: (2800.0, 2070.0),
                kerf: 5.0,
                trim: 10.0,
            },
            zoom: ROOM_DEFAULT_ZOOM,
            pan: Vec2::ZERO,
            room: None,
            points: Vec::new(),
            wall_height: 2600.0,
            wall_thickness: 100.0,
            wall_material: String::new(),
            floor_thickness: 80.0,
            floor_material: String::new(),
            snap: true,
            entries: Vec::new(),
            lib_search: String::new(),
            lib_category: String::new(),
            lib_selected: None,
            lib_categories: String::new(),
            lib_tags: String::new(),
            lib_description: String::new(),
            lib_favorites: false,
            lib_collection: String::new(),
            lib_favorite: false,
            lib_entry_collection: String::new(),
            preview: None,
            model_file: None,
            wire: None,
            wire_error: None,
            parts: Vec::new(),
            meshes: std::collections::HashMap::new(),
            revision: 0,
            viewport: crate::viewport::Viewport::default(),
            join_to: None,
            array_rows: 1,
            array_cols: 2,
            array_dx: 600.0,
            array_dz: 0.0,
            distribute_gap: 10.0,
            distribute_fixed: false,
            distribute_axis: DistributeAxis::X,
            dismissed_source: None,
            source_details_open: false,
            room_fit_auto: true,
            room_fit_size: None,
            undo: Vec::new(),
            redo: Vec::new(),
        };
        s.selected = s.doc.instances.first().map(|i| i.id);
        s.refresh();
        s.library_load();
        Ok(s)
    }

    /// Structured list of resolved parts for the in-app assistant tool.
    pub(crate) fn parts_json(&self) -> serde_json::Value {
        let parts: Vec<serde_json::Value> = self
            .parts
            .iter()
            .enumerate()
            .map(|(idx, part)| {
                let p = &part.panel;
                let (length, width) = p.cut_size();
                let mut edges: Vec<String> = p
                    .edges
                    .iter()
                    .map(|e| cabinetcraft_core::panel::material_name(&e.material).to_string())
                    .collect();
                edges.sort();
                edges.dedup();
                serde_json::json!({
                    "no": idx + 1,
                    "name": p.name,
                    "pos": p.pos,
                    "designation": p.designation,
                    "length": length,
                    "width": width,
                    "thickness": p.thickness,
                    "material": cabinetcraft_core::panel::material_name(&p.material),
                    "edges": edges,
                    "owner": part.owner,
                    "origin": part.origin,
                })
            })
            .collect();
        serde_json::json!({
            "document": "project",
            "name": self.doc.name,
            "client": self.doc.client,
            "instances": self.doc.instances.len(),
            "walls": self.doc.walls.len(),
            "floors": self.doc.floors.len(),
            "groups": self.doc.groups.len(),
            "parts": parts,
        })
    }

    /// Runs a project command for the in-app assistant, keeping undo and refreshing the preview.
    pub(crate) fn agent_command(
        &mut self,
        cmd: &str,
        args: serde_json::Value,
    ) -> Result<serde_json::Value, String> {
        let before = self.doc.clone();
        match cabinetcraft_core::assembly::execute(&mut self.doc, cmd, &args) {
            Ok(value) => {
                if self.doc != before {
                    self.push_undo(before);
                }
                self.dirty = true;
                self.error = None;
                self.refresh();
                Ok(value)
            }
            Err(e) => {
                self.error = Some(e.clone());
                Err(e)
            }
        }
    }

    /// Shows the 3D instances view and refits it after an assistant change.
    pub(crate) fn reveal_3d(&mut self) {
        self.tab = Tab::Instances;
        self.viewport.refit();
    }

    /// Compact text list of the resolved parts, for the in-app assistant context.
    pub(crate) fn parts_list_summary(&self) -> String {
        let mut out = String::new();
        out.push_str(&format!("Resolved parts: {}\n", self.parts.len()));
        for (idx, part) in self.parts.iter().take(240).enumerate() {
            let p = &part.panel;
            let (l, w) = p.cut_size();
            let mut edges: Vec<String> = p
                .edges
                .iter()
                .map(|e| cabinetcraft_core::panel::material_name(&e.material).to_string())
                .collect();
            edges.sort();
            edges.dedup();
            let edges = if edges.is_empty() {
                "none".to_string()
            } else {
                edges.join(", ")
            };
            out.push_str(&format!(
                "{}. {} [{}] {}×{}×{} mm | material: {} | edges: {} | owner: {} | pos: [{}, {}, {}] mm\n",
                idx + 1,
                p.name,
                p.pos,
                l,
                w,
                p.thickness,
                cabinetcraft_core::panel::material_name(&p.material),
                edges,
                part.owner,
                part.origin[0],
                part.origin[1],
                part.origin[2],
            ));
        }
        if self.parts.len() > 240 {
            out.push_str(&format!(
                "… {} more parts not listed\n",
                self.parts.len() - 240
            ));
        }
        out
    }

    pub fn save(&mut self) {
        match cabinetcraft_core::write(&self.path, self.doc.save()) {
            Ok(()) => {
                self.dirty = false;
                self.error = None;
                index_saved(&self.path);
            }
            Err(e) => self.error = Some(format!("{}: {e}", self.path.display())),
        }
    }

    fn exec(&mut self, cmd: &str, args: serde_json::Value) {
        let _ = self.exec_value(cmd, args);
    }

    /// Runs a project command and returns what it answered, for the commands that create ids.
    pub(crate) fn exec_value(
        &mut self,
        cmd: &str,
        args: serde_json::Value,
    ) -> Option<serde_json::Value> {
        let before = self.doc.clone();
        match assembly::execute(&mut self.doc, cmd, &args) {
            Ok(value) => {
                if self.doc != before {
                    self.push_undo(before);
                }
                self.dirty = true;
                self.error = None;
                self.refresh();
                Some(value)
            }
            Err(e) => {
                self.error = Some(e);
                None
            }
        }
    }

    /// The instances the arrangement tools act on: the primary selection first.
    fn selection(&self) -> Vec<u32> {
        let mut out: Vec<u32> = self.selected.into_iter().collect();
        out.extend(self.selected_more.iter().copied());
        out
    }

    /// A plain click: one instance, and it becomes the primary selection.
    fn select(&mut self, id: Option<u32>) {
        self.selected = id;
        self.selected_more.clear();
    }

    /// Ctrl+click: add or drop one instance without losing the others.
    fn toggle_selection(&mut self, id: u32) {
        if self.selected == Some(id) {
            self.selected = self.selected_more.pop();
        } else if let Some(k) = self.selected_more.iter().position(|x| *x == id) {
            self.selected_more.remove(k);
        } else if self.selected.is_none() {
            self.selected = Some(id);
        } else {
            self.selected_more.push(id);
        }
    }

    fn push_undo(&mut self, before: Assembly) {
        self.undo.push(before);
        if self.undo.len() > 50 {
            self.undo.remove(0);
        }
        self.redo.clear();
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    pub fn undo(&mut self) -> bool {
        let Some(previous) = self.undo.pop() else {
            return false;
        };
        self.redo.push(std::mem::replace(&mut self.doc, previous));
        self.dirty = true;
        self.error = None;
        self.refresh();
        true
    }

    pub fn redo(&mut self) -> bool {
        let Some(next) = self.redo.pop() else {
            return false;
        };
        self.undo.push(std::mem::replace(&mut self.doc, next));
        self.dirty = true;
        self.error = None;
        self.refresh();
        true
    }

    fn refresh(&mut self) {
        self.status = self.doc.source_status();
        // A dismissal only hides the prompt for that same changed set; new changes prompt again.
        let signature = changed_source_signature(&self.status);
        if self
            .dismissed_source
            .as_deref()
            .is_some_and(|dismissed| dismissed != signature)
        {
            self.dismissed_source = None;
        }
        self.groups = self.doc.cut_groups().unwrap_or_default();
        self.budget = self.doc.budget().ok();
        self.parts = match self.doc.parts() {
            Ok(parts) => parts,
            Err(e) => {
                self.error = Some(e);
                Vec::new()
            }
        };
        self.revision += 1;
        self.plan.clear();
        for i in &self.doc.instances {
            let Ok(Some((lo, hi))) = i.bounds() else {
                continue;
            };
            self.plan.push(PlanItem {
                id: i.id,
                lo: [lo[0], lo[2]],
                hi: [hi[0], hi[2]],
                lo3: lo,
                hi3: hi,
            });
        }
        // A selection that no longer exists (removed, undone) must not keep the panel blank.
        if self
            .selected
            .is_some_and(|id| !self.doc.instances.iter().any(|i| i.id == id))
        {
            self.selected = self.selected_more.pop();
        }
        self.selected_more
            .retain(|id| self.doc.instances.iter().any(|i| i.id == *id));
        if self
            .join_to
            .is_none_or(|id| !self.doc.instances.iter().any(|i| i.id == id))
        {
            self.join_to = self.doc.instances.first().map(|i| i.id);
        }
    }

    /// 3D hardware and component views for the project viewport, with their meshes loaded once.
    fn furniture_views(&mut self) -> Vec<crate::viewport::FurnView> {
        let base = self.path.parent().map(std::path::Path::to_path_buf);
        let list = self.doc.furniture();
        list.into_iter()
            .filter(|(_, f, _)| is_component_model(&f.source))
            .map(|(owner, f, frame)| {
                let resolved = cabinetcraft_core::assets::resolve(&f.source, base.as_deref());
                let asset = if let Some(asset) = self.meshes.get(&f.source) {
                    asset.clone()
                } else {
                    let asset = match cabinetcraft_core::library::read(&resolved) {
                        Ok(model) => FurnitureAsset {
                            mesh: std::sync::Arc::new(model.mesh),
                            model: model.model.map(std::sync::Arc::new),
                        },
                        Err(error) => {
                            eprintln!("[component] {error}");
                            FurnitureAsset::default()
                        }
                    };
                    self.meshes.insert(f.source.clone(), asset.clone());
                    asset
                };
                crate::viewport::FurnView {
                    id: owner,
                    frame,
                    lo: f.lo,
                    hi: f.hi,
                    selected: self.selected == Some(owner) || self.selected_more.contains(&owner),
                    mesh: asset.mesh,
                    model: asset.model,
                    source: f.source.clone(),
                }
            })
            .collect()
    }

    /// Places a library component in the room, next to the current bounds, and selects it.
    pub(crate) fn place_component(&mut self, name: &str) -> Option<u32> {
        let position = self
            .doc
            .bounds()
            .ok()
            .flatten()
            .map_or([0.0; 3], |(_, hi)| [hi[0] + 100.0, 0.0, 0.0]);
        let value = self.exec_value(
            "component.add",
            serde_json::json!({"name": name, "position": position}),
        )?;
        let id = value.get("id").and_then(serde_json::Value::as_u64)? as u32;
        self.select(Some(id));
        Some(id)
    }

    /// Combined bounds `[min_x, min_z, max_x, max_z]` of walls, floors and plan boxes, mm.
    fn room_bounds(&self) -> Option<[f64; 4]> {
        let mut bounds: Option<[f64; 4]> = None;
        let mut add = |x: f64, z: f64| {
            bounds = Some(match bounds {
                Some([x0, z0, x1, z1]) => [x0.min(x), z0.min(z), x1.max(x), z1.max(z)],
                None => [x, z, x, z],
            });
        };
        for w in &self.doc.walls {
            for p in &w.points {
                add(p[0], p[1]);
            }
        }
        for f in &self.doc.floors {
            for p in &f.points {
                add(p[0], p[1]);
            }
        }
        for item in &self.plan {
            add(item.lo[0], item.lo[1]);
            add(item.hi[0], item.hi[1]);
        }
        bounds
    }

    /// Fits the room to a plan rect of `size` and marks the fit as automatic.
    fn fit_room(&mut self, size: Vec2) {
        let bounds = self.room_bounds();
        let (zoom, pan) = fit_room_or_default(bounds, size);
        self.zoom = zoom;
        self.pan = pan;
        self.room_fit_auto = true;
        self.room_fit_size = Some(size);
    }

    fn shift_plan(&mut self, id: u32, delta: Vec2) {
        if let Some(p) = self.plan.iter_mut().find(|p| p.id == id) {
            p.lo[0] += delta.x as f64 / self.zoom as f64;
            p.hi[0] += delta.x as f64 / self.zoom as f64;
            p.lo[1] += delta.y as f64 / self.zoom as f64;
            p.hi[1] += delta.y as f64 / self.zoom as f64;
        }
    }

    fn finish_room(&mut self) {
        let Some(tool) = self.room else { return };
        let points = std::mem::take(&mut self.points);
        let (cmd, args) = match tool {
            RoomTool::Wall if points.len() >= 2 => (
                "wall.add",
                serde_json::json!({"points": points, "height": self.wall_height, "thickness": self.wall_thickness, "material": self.wall_material}),
            ),
            RoomTool::Floor if points.len() >= 3 => (
                "floor.add",
                serde_json::json!({"points": points, "thickness": self.floor_thickness, "material": self.floor_material}),
            ),
            _ => {
                self.error = Some(crate::i18n::t(if tool == RoomTool::Wall {
                    "A wall needs at least two points"
                } else {
                    "A floor needs at least three points"
                }));
                self.points = points;
                return;
            }
        };
        self.exec(cmd, args);
    }

    /// Compact dialog to edit project metadata (name, client, notes) through `project.metadata`.
    fn params_window(&mut self, ctx: &egui::Context) {
        if !self.params_open {
            return;
        }
        let mut open = true;
        let mut close = false;
        egui::Window::new(crate::i18n::t("Project parameters"))
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .default_width(360.0)
            .show(ctx, |ui| {
                let mut changed = serde_json::Map::new();
                crate::editors::props(ui, "project_parameters", |ui| {
                    crate::editors::field_label(ui, "Name");
                    if let Some(name) =
                        crate::editors::text_field(ui, "project_params_name", &self.doc.name)
                    {
                        changed.insert("name".to_owned(), serde_json::json!(name));
                    }
                    ui.end_row();
                    crate::editors::field_label(ui, "Client");
                    if let Some(client) =
                        crate::editors::text_field(ui, "project_params_client", &self.doc.client)
                    {
                        changed.insert("client".to_owned(), serde_json::json!(client));
                    }
                    ui.end_row();
                    crate::editors::field_label(ui, "Notes");
                    if let Some(notes) =
                        crate::editors::text_field(ui, "project_params_notes", &self.doc.notes)
                    {
                        changed.insert("notes".to_owned(), serde_json::json!(notes));
                    }
                    ui.end_row();
                });
                if !changed.is_empty() {
                    self.exec("project.metadata", serde_json::Value::Object(changed));
                }
                ui.horizontal(|ui| {
                    if ui.button(crate::i18n::t("Close")).clicked() {
                        close = true;
                    }
                });
            });
        self.params_open = open && !close;
    }

    fn instances(&mut self, ui: &mut egui::Ui, frame: &eframe::Frame) {
        let changed: Vec<SourceStatus> = self
            .status
            .iter()
            .filter(|s| s.state == SourceState::Changed)
            .cloned()
            .collect();
        let signature = changed_source_signature(&self.status);
        if !changed.is_empty() && !prompt_dismissed(&signature, self.dismissed_source.as_deref()) {
            let mut keep = false;
            let mut update_all = false;
            let mut toggle_details = false;
            ui.horizontal_wrapped(|ui| {
                ui.label(crate::i18n::t(format!(
                    "Update {} changed source parts?",
                    changed.len()
                )));
                if ui.button(crate::i18n::t("Update all")).clicked() {
                    update_all = true;
                }
                if ui.button(crate::i18n::t("Keep")).clicked() {
                    keep = true;
                }
                if ui
                    .selectable_label(self.source_details_open, crate::i18n::t("Details"))
                    .clicked()
                {
                    toggle_details = true;
                }
            });
            if toggle_details {
                self.source_details_open = !self.source_details_open;
            }
            if keep {
                self.dismissed_source = Some(signature);
                self.source_details_open = false;
            } else if update_all {
                let changed_count = changed.len();
                if let Some(value) = self.exec_value(
                    "instance.sync_all",
                    serde_json::json!({"only_changed": true}),
                ) {
                    let updated = value
                        .get("updated")
                        .and_then(serde_json::Value::as_u64)
                        .unwrap_or(0);
                    let remaining = self
                        .status
                        .iter()
                        .filter(|s| s.state == SourceState::Changed)
                        .count();
                    if updated < changed_count as u64 || remaining > 0 {
                        self.error = Some(crate::i18n::t(format!(
                            "Updated {} of {} changed source parts",
                            updated, changed_count
                        )));
                        self.notice = None;
                    } else {
                        self.notice =
                            Some(crate::i18n::t(format!("Updated {} source parts", updated)));
                        self.error = None;
                        self.source_details_open = false;
                    }
                }
            } else if self.source_details_open {
                egui::ScrollArea::vertical()
                    .id_salt("source_changed_details")
                    .max_height(120.0)
                    .show(ui, |ui| {
                        for s in &changed {
                            ui.horizontal(|ui| {
                                ui.label(format!("{} — {}", s.name, s.path));
                                // The instance id makes each row's button unique: several instances share a name.
                                if ui
                                    .button(crate::i18n::t(format!(
                                        "Update from source ({})",
                                        s.instance
                                    )))
                                    .clicked()
                                {
                                    self.exec(
                                        "instance.sync",
                                        serde_json::json!({"id": s.instance}),
                                    );
                                }
                            });
                        }
                    });
            }
        } else if changed.is_empty() {
            self.source_details_open = false;
        }
        for s in self
            .status
            .iter()
            .filter(|s| matches!(s.state, SourceState::Missing | SourceState::Invalid))
        {
            ui.colored_label(
                Color32::from_rgb(220, 90, 90),
                crate::i18n::t(format!(
                    "“{}”: source {} — the embedded snapshot is used",
                    s.name,
                    s.state.as_str()
                )),
            );
        }

        self.instance_tools(ui);
        egui::Panel::left("assembly_models")
            .resizable(true)
            .default_size(285.0)
            .size_range(250.0..=420.0)
            .show(ui, |ui| {
                egui::Panel::bottom("assembly_properties")
                    .resizable(true)
                    .default_size(500.0)
                    .size_range(260.0..=800.0)
                    .show(ui, |ui| {
                        egui::ScrollArea::vertical()
                            .id_salt("assembly_properties")
                            .scroll_bar_visibility(
                                egui::scroll_area::ScrollBarVisibility::AlwaysVisible,
                            )
                            .auto_shrink([false, false])
                            .show(ui, |ui| {
                                if let Some(id) = self.selected {
                                    self.properties(ui, id);
                                } else {
                                    ui.label(crate::i18n::t("Select a part to see its properties"));
                                }
                            });
                    });
                self.models(ui);
            });
        egui::CentralPanel::default()
            .frame(egui::Frame::NONE)
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(crate::i18n::t("3D"));
                    ui.checkbox(
                        &mut self.snap,
                        crate::i18n::t("Snap furniture to a 10 mm grid"),
                    );
                });
                egui::Frame::new().show(ui, |ui| {
                    ui.set_min_height(260.0);
                    let selection = self.selection();
                    let selected_parts: Vec<usize> = self
                        .parts
                        .iter()
                        .enumerate()
                        .filter(|(_, p)| selection.contains(&p.owner))
                        .map(|(i, _)| i)
                        .collect();
                    self.viewport.floor_drag = true;
                    // Connection assistant: every other instance's box, and the selected one before the move.
                    self.viewport.connect_targets = self
                        .plan
                        .iter()
                        .filter(|p| Some(p.id) != self.selected)
                        .filter_map(|p| {
                            self.doc
                                .instance(p.id)
                                .ok()
                                .map(|i| crate::connect::Target {
                                    id: p.id,
                                    name: i.name.clone(),
                                    lo: p.lo3,
                                    hi: p.hi3,
                                })
                        })
                        .collect();
                    self.viewport.drag_box = self
                        .selected
                        .and_then(|id| self.plan.iter().find(|p| p.id == id))
                        .map(|p| (p.lo3, p.hi3));
                    self.viewport.furniture = self.furniture_views();
                    self.viewport.selected_furniture = self.selection();
                    let ceiling_id = ceiling_owner(&self.doc);
                    let (click, _) = self.viewport.show(
                        ui,
                        frame,
                        &self.parts,
                        self.revision,
                        &selected_parts,
                        |part| hides_ceiling(ceiling_id, part.owner),
                    );
                    match click {
                        crate::viewport::Click::Part(i) => {
                            if let Some(owner) = self.parts.get(i).map(|p| p.owner)
                                && self.doc.instance(owner).is_ok()
                            {
                                if ui.input(|i| i.modifiers.command || i.modifiers.ctrl) {
                                    self.toggle_selection(owner);
                                } else {
                                    self.select(Some(owner));
                                }
                            }
                        }
                        crate::viewport::Click::Furniture(id, _) => {
                            if self.doc.instance(id).is_ok() {
                                if ui.input(|i| i.modifiers.command || i.modifiers.ctrl) {
                                    self.toggle_selection(id);
                                } else {
                                    self.select(Some(id));
                                }
                            }
                        }
                        // The viewport previews the drag and reports the whole offset once, on release:
                        // apply it to the instance exactly once.
                        crate::viewport::Click::Move(d) => {
                            if let Some(id) = self.selected {
                                // A connection is exact: the grid would pull the boxes apart again.
                                let connected = self.viewport.connected();
                                let before = self.doc.clone();
                                if let Ok(instance) = self.doc.instance_mut(id) {
                                    instance.position = if connected {
                                        [
                                            instance.position[0] + d[0],
                                            instance.position[1] + d[1],
                                            instance.position[2] + d[2],
                                        ]
                                    } else {
                                        dragged_position(instance.position, d, self.snap)
                                    };
                                }
                                self.push_undo(before);
                                self.dirty = true;
                                self.refresh();
                            }
                        }
                        _ => {}
                    }
                });
            });
    }

    /// Left panel of the assembly: add a model from a file or the template library, preview it as
    /// a wireframe, and pick an instance already in the project.
    fn models(&mut self, ui: &mut egui::Ui) {
        // Collapsed by default: with the Properties pane below, the model controls would push
        // the project list out of the narrow left column. The header still opens them in place.
        egui::CollapsingHeader::new(egui::RichText::new(crate::i18n::t("Add model")).strong())
            .id_salt("assembly_add_model")
            .default_open(false)
            .show(ui, |ui| {
                if ui
                    .button(crate::i18n::t("From file…"))
                    .on_hover_text(crate::i18n::t("A part (.cabprt) or a project (.cabprj)"))
                    .clicked()
                    && let Some(path) = rfd::FileDialog::new()
                        .add_filter(
                            crate::i18n::t("CabinetCraft part"),
                            &["cabprt", "dcraft", "cabprj"],
                        )
                        .pick_file()
                {
                    self.pick_candidate(path);
                }
                ui.add(
                    egui::TextEdit::singleline(&mut self.lib_search)
                        .hint_text(crate::i18n::t("Search templates"))
                        .desired_width(f32::INFINITY),
                );
                let search = self.lib_search.to_lowercase();
                let rows: Vec<(String, String)> = self
                    .entries
                    .iter()
                    .filter(|e| search.is_empty() || e.name.to_lowercase().contains(&search))
                    .map(|e| (e.path.clone(), e.name.clone()))
                    .collect();
                // Two templates in different folders can share a name: the folder keeps every row unique
                // in the accessibility tree, which a desktop agent needs to pick the right one.
                let mut seen: std::collections::HashMap<String, usize> =
                    std::collections::HashMap::new();
                for (_, name) in &rows {
                    *seen.entry(name.clone()).or_default() += 1;
                }
                egui::ScrollArea::vertical()
                    .id_salt("assembly_templates")
                    .max_height(90.0)
                    .show(ui, |ui| {
                        if rows.is_empty() {
                            ui.weak(crate::i18n::t(
                                "No templates: index a folder in the Library tab",
                            ));
                        }
                        for (path, name) in rows {
                            let label = if seen.get(&name).copied().unwrap_or(0) > 1 {
                                let folder = Path::new(&path)
                                    .parent()
                                    .and_then(|p| p.file_name())
                                    .map(|s| s.to_string_lossy().into_owned())
                                    .unwrap_or_default();
                                format!("{name} ({folder})")
                            } else {
                                name
                            };
                            let on = self.model_file.as_deref() == Some(Path::new(&path));
                            if ui.selectable_label(on, label).clicked() {
                                self.pick_candidate(PathBuf::from(path));
                            }
                        }
                    });
                let (rect, _) = ui.allocate_exact_size(
                    egui::vec2(ui.available_width(), 120.0),
                    egui::Sense::hover(),
                );
                let ink = crate::theme::current().text();
                ui.painter()
                    .rect_filled(rect, 4.0, ink.gamma_multiply(0.06));
                match (&self.wire, &self.wire_error) {
                    (Some((_, boxes)), _) => draw_wire(ui.painter(), rect, boxes, ink),
                    (None, Some(e)) => {
                        ui.painter().text(
                            rect.center(),
                            Align2::CENTER_CENTER,
                            e,
                            FontId::proportional(12.0),
                            Color32::from_rgb(230, 110, 110),
                        );
                    }
                    (None, None) => {
                        ui.painter().text(
                            rect.center(),
                            Align2::CENTER_CENTER,
                            crate::i18n::t("Pick a model to see it here"),
                            FontId::proportional(12.0),
                            ink.gamma_multiply(0.6),
                        );
                    }
                }
                ui.add_space(4.0);
                if ui
                    .add_enabled(
                        self.model_file.is_some(),
                        egui::Button::new(crate::i18n::t("Add to project")),
                    )
                    .clicked()
                {
                    self.add_candidate();
                }
            });
        ui.separator();
        ui.label(crate::i18n::t("In the project"));
        let ids: Vec<(u32, String)> = self
            .doc
            .instances
            .iter()
            .map(|i| (i.id, i.name.clone()))
            .collect();
        let list_height = ui.available_height().max(0.0);
        egui::ScrollArea::vertical()
            .id_salt("assembly_models_scroll")
            .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysVisible)
            .auto_shrink([false, false])
            .max_height(list_height)
            .show(ui, |ui| {
                for (id, name) in ids {
                    // The instance id keeps every row unique: several instances share a name.
                    let label = format!("{name} ({id})");
                    let on = self.selected == Some(id) || self.selected_more.contains(&id);
                    let row = ui.selectable_label(on, label);
                    if row.clicked() {
                        // Ctrl+click adds to the selection; a plain click keeps the old behavior.
                        if ui.input(|i| i.modifiers.command || i.modifiers.ctrl) {
                            self.toggle_selection(id);
                        } else {
                            self.select(Some(id));
                        }
                    }
                    if row.secondary_clicked() && !on {
                        // Right-click selects an unselected row, but keeps a multi-selection.
                        self.select(Some(id));
                    }
                    row.context_menu(|ui| {
                        let selection = self.selection();
                        if ui
                            .add_enabled(
                                !selection.is_empty(),
                                egui::Button::new(crate::i18n::t("Group")),
                            )
                            .clicked()
                        {
                            self.exec_value("group.add", serde_json::json!({"members": selection}));
                            ui.close();
                        }
                        let current = self.selection();
                        let groups: Vec<(u32, String)> = self
                            .doc
                            .groups
                            .iter()
                            .filter(|g| g.members.iter().any(|m| current.contains(m)))
                            .map(|g| {
                                let name = if g.name.is_empty() {
                                    format!("{} {}", crate::i18n::t("Group"), g.id)
                                } else {
                                    g.name.clone()
                                };
                                (g.id, name)
                            })
                            .collect();
                        if !groups.is_empty() {
                            ui.menu_button(crate::i18n::t("Ungroup"), |ui| {
                                for (gid, name) in groups {
                                    if ui.button(name).clicked() {
                                        self.exec("group.remove", serde_json::json!({"id": gid}));
                                        ui.close();
                                    }
                                }
                            });
                        }
                    });
                }
            });
    }

    /// Picks a model in the left panel: builds its wireframe preview.
    fn pick_candidate(&mut self, path: PathBuf) {
        self.wire = None;
        self.wire_error = None;
        self.model_file = Some(path.clone());
        match wire_boxes(&path) {
            Ok(boxes) => self.wire = Some((path, boxes)),
            Err(e) => self.wire_error = Some(e),
        }
    }

    /// Adds the model picked in the left panel, to the right of the run.
    fn add_candidate(&mut self) {
        let Some(path) = self.model_file.clone() else {
            return;
        };
        let x = self.plan.iter().map(|p| p.hi[0]).fold(f64::MIN, f64::max);
        let position = if self.plan.is_empty() {
            [0.0, 0.0, 0.0]
        } else {
            [x, 0.0, 0.0]
        };
        match self.doc.add(&path, None, position, 0.0) {
            Ok(id) => {
                self.select(Some(id));
                self.dirty = true;
                self.error = None;
                self.refresh();
            }
            Err(e) => self.error = Some(e),
        }
    }

    /// Icon toolbar for aligning and distributing the current selection.
    fn instance_tools(&mut self, ui: &mut egui::Ui) {
        let ids = self.selection();
        ui.horizontal_wrapped(|ui| {
            ui.label(crate::i18n::t(format!("Selection: {}", ids.len())));
            ui.label(crate::i18n::t(
                "Ctrl+click a part to add it to the selection",
            ));
            ui.separator();
            let ready = ids.len() >= 2;
            let groups: [[(&str, crate::icons::Icon, &str); 3]; 3] = [
                [
                    ("left", crate::icons::Icon::AlignLeft, "Left"),
                    ("center_x", crate::icons::Icon::AlignCenterX, "Center X"),
                    ("right", crate::icons::Icon::AlignRight, "Right"),
                ],
                [
                    ("back", crate::icons::Icon::AlignBack, "Back"),
                    ("center_z", crate::icons::Icon::AlignCenterZ, "Center Z"),
                    ("front", crate::icons::Icon::AlignFront, "Front"),
                ],
                [
                    ("bottom", crate::icons::Icon::AlignBottom, "Bottom"),
                    ("center_y", crate::icons::Icon::AlignCenterY, "Center Y"),
                    ("top", crate::icons::Icon::AlignTop, "Top"),
                ],
            ];
            for (index, group) in groups.into_iter().enumerate() {
                if index > 0 {
                    ui.separator();
                }
                for (edge, icon, tooltip) in group {
                    let clicked = ui
                        .add_enabled_ui(ready, |ui| {
                            crate::icons::button(ui, icon, 22.0, tooltip, false)
                        })
                        .inner
                        .clicked();
                    if clicked {
                        self.exec(
                            "instance.align",
                            serde_json::json!({"ids": ids.clone(), "edge": edge}),
                        );
                    }
                }
            }
            ui.separator();
            let distribute = crate::icons::button(
                ui,
                crate::icons::Icon::Distribute,
                22.0,
                "Distribute",
                false,
            );
            egui::Popup::from_toggle_button_response(&distribute)
                .align(egui::RectAlign::LEFT)
                .gap(6.0)
                .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
                .show(|ui| self.distribute_popup(ui));
        });
    }

    /// Compact distribute popup: axis, fixed gap and Apply/Undo that keep the popup open.
    fn distribute_popup(&mut self, ui: &mut egui::Ui) {
        ui.set_min_width(220.0);
        ui.horizontal(|ui| {
            ui.label(crate::i18n::t("Distribute"));
            ui.selectable_value(&mut self.distribute_axis, DistributeAxis::X, "X");
            ui.selectable_value(&mut self.distribute_axis, DistributeAxis::Z, "Z");
        });
        ui.horizontal(|ui| {
            ui.checkbox(&mut self.distribute_fixed, crate::i18n::t("Fixed gap"));
            let fixed = self.distribute_fixed;
            ui.add_enabled_ui(fixed, |ui| {
                crate::expr::add(ui, &mut self.distribute_gap, |d| {
                    d.range(0.0..=10000.0)
                        .speed(1.0)
                        .suffix(crate::i18n::t(" mm"))
                });
            });
        });
        ui.horizontal(|ui| {
            let ids = self.selection();
            if ui
                .add_enabled(ids.len() >= 3, egui::Button::new(crate::i18n::t("Apply")))
                .clicked()
            {
                let args = distribute_args(
                    &ids,
                    self.distribute_axis,
                    self.distribute_fixed,
                    self.distribute_gap,
                );
                self.exec("instance.distribute", args);
            }
            if ui
                .add_enabled(self.can_undo(), egui::Button::new(crate::i18n::t("Undo")))
                .clicked()
            {
                self.undo();
            }
        });
    }

    fn properties(&mut self, ui: &mut egui::Ui, id: u32) {
        let Ok(instance) = self.doc.instance(id).cloned() else {
            return;
        };
        let resolved = instance.resolved().ok();
        let cabinet = resolved.as_ref().and_then(|p| p.cabinets.first()).cloned();
        ui.heading(&instance.name);
        ui.label(crate::i18n::t(format!(
            "Position: {:.0}, {:.0}, {:.0} mm · rotation {:.0}°",
            instance.position[0], instance.position[1], instance.position[2], instance.rotation
        )));

        if let Some(c) = &cabinet {
            crate::editors::props(ui, ("instance_dimensions", id), |ui| {
                for (key, label, value) in [
                    (
                        "width",
                        "Width",
                        instance.overrides.width.unwrap_or(c.width),
                    ),
                    (
                        "height",
                        "Height",
                        instance.overrides.height.unwrap_or(c.height),
                    ),
                    (
                        "depth",
                        "Depth",
                        instance.overrides.depth.unwrap_or(c.depth),
                    ),
                ] {
                    crate::editors::field_label(ui, label);
                    if let Some(v) = crate::editors::mm(ui, value, 1.0..=100000.0) {
                        self.exec("instance.set", serde_json::json!({"id": id, key: v}));
                    }
                    ui.end_row();
                }
            });

            let materials = instance.materials();
            crate::editors::props(ui, ("instance_materials", id), |ui| {
                for (label, key, current) in [
                    ("Body material", "body", c.material.clone()),
                    (
                        "Door material",
                        "door",
                        c.door_material
                            .clone()
                            .unwrap_or_else(|| c.material.clone()),
                    ),
                    ("Back material", "back", c.back.clone().unwrap_or_default()),
                ] {
                    if key == "back" && c.back.is_none() {
                        continue;
                    }
                    let mut chosen = current.clone();
                    crate::editors::field_label(ui, label);
                    let shown = if chosen.is_empty() {
                        crate::i18n::t("none")
                    } else {
                        chosen.clone()
                    };
                    let resp = egui::ComboBox::from_id_salt((key, id))
                        .width(120.0)
                        .selected_text(shown)
                        .show_ui(ui, |ui| {
                            for m in &materials {
                                ui.selectable_value(&mut chosen, m.clone(), m);
                            }
                        });
                    crate::editors::labelled(ui, resp.response);
                    if chosen != current && !chosen.is_empty() {
                        let field = if key == "body" {
                            "material"
                        } else if key == "door" {
                            "door_material"
                        } else {
                            "back_material"
                        };
                        self.exec("instance.set", serde_json::json!({"id": id, field: chosen}));
                    }
                    ui.end_row();
                }
            });
        }

        let mut position = instance.position;
        let mut rotation = instance.rotation;
        let mut position_changed = false;
        let mut rotation_changed = false;
        crate::editors::props(ui, ("instance_transform", id), |ui| {
            for (k, label) in ["X", "Y", "Z"].into_iter().enumerate() {
                crate::editors::field_label(ui, label);
                let r = crate::expr::add(ui, &mut position[k], |d| d.speed(10.0));
                if edit_done(&r) && position[k] != instance.position[k] {
                    position_changed = true;
                }
                ui.end_row();
            }
            crate::editors::field_label(ui, "Rotation");
            let r = crate::expr::add(ui, &mut rotation, |d| d.speed(1.0));
            if edit_done(&r) && rotation != instance.rotation {
                rotation_changed = true;
            }
            ui.end_row();
        });
        if position_changed || rotation_changed {
            let mut args = serde_json::json!({"id": id});
            if position_changed {
                args["position"] = serde_json::json!(position);
            }
            if rotation_changed {
                args["rotation"] = serde_json::json!(rotation);
            }
            self.exec("instance.set", args);
        }

        let others: Vec<(u32, String)> = self
            .doc
            .instances
            .iter()
            .filter(|i| i.id != id)
            .map(|i| (i.id, i.name.clone()))
            .collect();
        if self.join_to == Some(id) {
            self.join_to = others.first().map(|(i, _)| *i);
        }
        if !others.is_empty() {
            crate::editors::props(ui, ("instance_join", id), |ui| {
                crate::editors::field_label(ui, "Join to");
                let current = self
                    .join_to
                    .and_then(|j| others.iter().find(|(i, _)| *i == j).map(|(_, n)| n.clone()))
                    .unwrap_or_default();
                let resp = egui::ComboBox::from_id_salt(("join_to", id))
                    .width(140.0)
                    .selected_text(current)
                    .show_ui(ui, |ui| {
                        for (i, n) in &others {
                            ui.selectable_value(&mut self.join_to, Some(*i), n);
                        }
                    });
                crate::editors::labelled(ui, resp.response);
                ui.end_row();
            });
            ui.horizontal_wrapped(|ui| {
                for (side, label) in [
                    ("left", "Left"),
                    ("right", "Right"),
                    ("back", "Back"),
                    ("front", "Front"),
                ] {
                    if ui.button(crate::i18n::t(label)).clicked()
                        && let Some(to) = self.join_to
                    {
                        self.exec(
                            "instance.join",
                            serde_json::json!({"id": id, "to": to, "side": side, "gap": 0.0}),
                        );
                    }
                }
            });
        }
        ui.separator();
        ui.label(egui::RichText::new(crate::i18n::t("Array")).strong());
        crate::editors::props(ui, ("instance_array", id), |ui| {
            crate::editors::field_label(ui, "Rows");
            let resp = ui.add(egui::DragValue::new(&mut self.array_rows).range(1..=20));
            crate::editors::labelled(ui, resp);
            ui.end_row();
            crate::editors::field_label(ui, "Columns");
            let resp = ui.add(egui::DragValue::new(&mut self.array_cols).range(1..=20));
            crate::editors::labelled(ui, resp);
            ui.end_row();
            crate::editors::field_label(ui, "dX");
            crate::expr::add(ui, &mut self.array_dx, |d| {
                d.range(-10000.0..=10000.0)
                    .speed(10.0)
                    .suffix(crate::i18n::t(" mm"))
            });
            ui.end_row();
            crate::editors::field_label(ui, "dZ");
            crate::expr::add(ui, &mut self.array_dz, |d| {
                d.range(-10000.0..=10000.0)
                    .speed(10.0)
                    .suffix(crate::i18n::t(" mm"))
            });
            ui.end_row();
        });
        ui.horizontal_wrapped(|ui| {
            if ui.button(crate::i18n::t("Create array")).clicked() {
                self.exec(
                    "instance.array",
                    serde_json::json!({"id": id, "rows": self.array_rows, "cols": self.array_cols, "dx": self.array_dx, "dz": self.array_dz}),
                );
            }
            if ui.button(crate::i18n::t("Duplicate")).clicked() {
                // The copy lands right next to the source, along X.
                let offset = instance.bounds().ok().flatten().map_or(0.0, |(lo, hi)| hi[0] - lo[0]);
                let mut copy_position = instance.position;
                copy_position[0] += offset;
                if let Some(v) = self.exec_value("instance.duplicate", serde_json::json!({"id": id, "position": copy_position}))
                    && let Some(new) = v.get("id").and_then(serde_json::Value::as_u64)
                {
                    self.select(Some(new as u32));
                }
            }
        });
        ui.horizontal_wrapped(|ui| {
            if instance.overrides.is_empty() {
                ui.label(crate::i18n::t(
                    "No overrides: the source snapshot is used as saved",
                ));
            } else if ui.button(crate::i18n::t("Reset overrides")).clicked() {
                self.exec("instance.reset", serde_json::json!({"id": id}));
            }
            if ui.button(crate::i18n::t("Remove instance")).clicked() {
                self.select(None);
                self.exec("instance.remove", serde_json::json!({"id": id}));
            }
        });
    }

    fn room_ui(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.label(crate::i18n::t("Draw"));
            ui.selectable_value(&mut self.room, Some(RoomTool::Wall), crate::i18n::t("Wall"));
            ui.selectable_value(
                &mut self.room,
                Some(RoomTool::Floor),
                crate::i18n::t("Floor"),
            );
            if ui.button(crate::i18n::t("None")).clicked() {
                self.room = None;
                self.points.clear();
            }
            if ui.button(crate::i18n::t("Finish")).clicked() {
                self.finish_room();
            }
            if ui.button(crate::i18n::t("Clear points")).clicked() {
                self.points.clear();
            }
            ui.label(crate::i18n::t("Points:"));
            ui.label(self.points.len().to_string());
        });
        ui.horizontal(|ui| {
            if self.room == Some(RoomTool::Wall) {
                crate::editors::field_label(ui, "Height");
                crate::expr::add(ui, &mut self.wall_height, |d| d.speed(10.0));
                crate::editors::field_label(ui, "Thickness");
                crate::expr::add(ui, &mut self.wall_thickness, |d| d.speed(1.0));
                ui.label(crate::i18n::t("Material"));
                ui.text_edit_singleline(&mut self.wall_material);
            } else {
                crate::editors::field_label(ui, "Thickness");
                crate::expr::add(ui, &mut self.floor_thickness, |d| d.speed(1.0));
                ui.label(crate::i18n::t("Material"));
                ui.text_edit_singleline(&mut self.floor_material);
            }
        });
        ui.checkbox(
            &mut self.snap,
            crate::i18n::t("Snap furniture to a 10 mm grid"),
        );
        ui.label(crate::i18n::t("Click in the plan to add points. Walls are line chains; floors are closed polygons. Drag furniture to move it."));
        self.plan(ui, true);
    }

    fn plan(&mut self, ui: &mut egui::Ui, editing: bool) {
        if editing {
            ui.horizontal(|ui| {
                ui.label(crate::i18n::t("Zoom"));
                let mut zoom = self.zoom;
                let changed = ui
                    .add(egui::DragValue::new(&mut zoom).speed(0.005))
                    .changed();
                self.zoom = zoom.clamp(ROOM_MIN_ZOOM, ROOM_MAX_ZOOM);
                if changed {
                    // A manual zoom stops the automatic fit until Fit is pressed.
                    self.room_fit_auto = false;
                }
                if ui.button(crate::i18n::t("Fit")).clicked() {
                    // Refit below once this frame's plan rect is known.
                    self.room_fit_auto = true;
                    self.room_fit_size = None;
                }
            });
        }
        let (resp, painter) = ui.allocate_painter(
            Vec2::new(ui.available_width(), plan_height(ui.available_height())),
            Sense::click_and_drag(),
        );
        let plan_size = resp.rect.size();
        if self.room_fit_auto && self.room_fit_size != Some(plan_size) {
            self.fit_room(plan_size);
        }
        painter.rect_filled(resp.rect, 2.0, Color32::from_gray(24));
        let center = resp.rect.center() + self.pan;
        let to = |q: [f64; 2]| {
            Pos2::new(
                center.x + q[0] as f32 * self.zoom,
                center.y + q[1] as f32 * self.zoom,
            )
        };
        let from = |p: Pos2| {
            [
                (p.x - center.x) as f64 / self.zoom as f64,
                (p.y - center.y) as f64 / self.zoom as f64,
            ]
        };

        // 500 mm grid.
        let step = 500.0 * self.zoom;
        if step > 8.0 {
            let mut x = center.x % step;
            while x < resp.rect.right() {
                painter.line_segment(
                    [
                        Pos2::new(x, resp.rect.top()),
                        Pos2::new(x, resp.rect.bottom()),
                    ],
                    Stroke::new(0.5, Color32::from_gray(45)),
                );
                x += step;
            }
            let mut y = center.y % step;
            while y < resp.rect.bottom() {
                painter.line_segment(
                    [
                        Pos2::new(resp.rect.left(), y),
                        Pos2::new(resp.rect.right(), y),
                    ],
                    Stroke::new(0.5, Color32::from_gray(45)),
                );
                y += step;
            }
        }

        for f in &self.doc.floors {
            let pts: Vec<Pos2> = f.points.iter().map(|p| to(*p)).collect();
            painter.add(egui::Shape::convex_polygon(
                pts,
                Color32::from_rgb(50, 55, 60),
                Stroke::new(1.0, Color32::from_gray(120)),
            ));
        }
        for w in &self.doc.walls {
            for pair in w.points.windows(2) {
                painter.line_segment(
                    [to(pair[0]), to(pair[1])],
                    Stroke::new(
                        (w.thickness * self.zoom as f64).max(1.0) as f32,
                        Color32::from_rgb(150, 140, 120),
                    ),
                );
            }
        }

        for item in &self.plan {
            let a = to(item.lo);
            let b = to(item.hi);
            let r = Rect::from_min_max(
                Pos2::new(a.x.min(b.x), a.y.min(b.y)),
                Pos2::new(a.x.max(b.x), a.y.max(b.y)),
            );
            let selected = self.selected == Some(item.id) || self.selected_more.contains(&item.id);
            painter.rect_filled(
                r,
                1.0,
                if selected {
                    Color32::from_rgb(70, 110, 170)
                } else {
                    Color32::from_rgb(80, 85, 90)
                },
            );
            painter.rect_stroke(
                r,
                1.0,
                Stroke::new(1.0, Color32::from_gray(200)),
                egui::StrokeKind::Inside,
            );
            painter.text(
                r.center(),
                Align2::CENTER_CENTER,
                item.id.to_string(),
                FontId::proportional(11.0),
                Color32::WHITE,
            );
        }

        if !self.points.is_empty() {
            let pts: Vec<Pos2> = self.points.iter().map(|p| to(*p)).collect();
            for pair in pts.windows(2) {
                painter.line_segment(
                    [pair[0], pair[1]],
                    Stroke::new(2.0, Color32::from_rgb(240, 190, 80)),
                );
            }
            for p in &pts {
                painter.circle_filled(*p, 3.0, Color32::from_rgb(240, 190, 80));
            }
        }

        if let Some(pos) = resp.interact_pointer_pos() {
            let world = from(pos);
            if resp.clicked() {
                if let Some(_tool) = self.room {
                    self.points.push(world);
                } else {
                    let hit = self
                        .plan
                        .iter()
                        .rev()
                        .find(|i| {
                            world[0] >= i.lo[0].min(i.hi[0])
                                && world[0] <= i.lo[0].max(i.hi[0])
                                && world[1] >= i.lo[1].min(i.hi[1])
                                && world[1] <= i.lo[1].max(i.hi[1])
                        })
                        .map(|i| i.id);
                    if let Some(id) = hit {
                        self.select(Some(id));
                    }
                }
            }
            if resp.dragged() && self.room.is_none() {
                let delta = resp.drag_delta();
                if let Some(id) = self.selected
                    && let Ok(i) = self.doc.instance_mut(id)
                {
                    i.position[0] += delta.x as f64 / self.zoom as f64;
                    i.position[2] += delta.y as f64 / self.zoom as f64;
                    if self.snap {
                        i.position[0] = (i.position[0] / 10.0).round() * 10.0;
                        i.position[2] = (i.position[2] / 10.0).round() * 10.0;
                    }
                    self.dirty = true;
                    self.shift_plan(id, delta);
                }
            }
        }
        if resp.drag_stopped() && self.room.is_none() {
            self.refresh();
        }
    }

    /// Loads a library thumbnail once; a decode failure just drops the cached one.
    fn load_preview(&mut self, ctx: &egui::Context, path: &str) {
        if path.is_empty() || self.preview.as_ref().is_some_and(|(p, _)| p == path) {
            return;
        }
        let Ok(img) = image::open(path) else {
            self.preview = None;
            return;
        };
        let img = img.thumbnail(320, 240).to_rgba8();
        let size = [img.width() as usize, img.height() as usize];
        let color = egui::ColorImage::from_rgba_unmultiplied(size, img.as_raw());
        let texture = ctx.load_texture(
            format!("library-preview-{path}"),
            color,
            egui::TextureOptions::LINEAR,
        );
        self.preview = Some((path.to_string(), texture));
    }

    fn library_load(&mut self) {
        match partlib::Index::open() {
            Ok(index) => match index.entries() {
                Ok(list) => self.entries = list,
                Err(e) => self.error = Some(e),
            },
            Err(e) => self.error = Some(e),
        }
    }

    fn library_reindex(&mut self) {
        let mut roots = partlib::roots();
        if roots.is_empty()
            && let Some(dir) = rfd::FileDialog::new().pick_folder()
        {
            roots.push(dir);
            if let Err(e) = partlib::set_roots(&roots) {
                self.error = Some(e);
                return;
            }
        }
        match partlib::Index::open() {
            Ok(mut index) => match index.reindex(&roots) {
                Ok(stats) => {
                    self.error = None;
                    self.library_load();
                    self.lib_search.clear();
                    let _ = stats;
                }
                Err(e) => self.error = Some(e),
            },
            Err(e) => self.error = Some(e),
        }
    }

    fn library_ui(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.label(crate::i18n::t("Search"));
            ui.text_edit_singleline(&mut self.lib_search);
            ui.label(crate::i18n::t("Category"));
            ui.text_edit_singleline(&mut self.lib_category);
            ui.checkbox(&mut self.lib_favorites, crate::i18n::t("Favorites only"));
            ui.label(crate::i18n::t("Collection"));
            ui.text_edit_singleline(&mut self.lib_collection);
            if ui.button(crate::i18n::t("Reindex library")).clicked() {
                self.library_reindex();
            }
            if ui.button(crate::i18n::t("Reload")).clicked() {
                self.library_load();
            }
        });
        let text = self.lib_search.to_lowercase();
        let category = self.lib_category.trim().to_lowercase();
        let collection = self.lib_collection.trim().to_lowercase();
        let list: Vec<Entry> = self
            .entries
            .iter()
            .filter(|e| {
                let hay = format!(
                    "{} {} {} {}",
                    e.name,
                    e.categories.join(" "),
                    e.tags.join(" "),
                    e.materials.join(" ")
                )
                .to_lowercase();
                text.split_whitespace().all(|w| hay.contains(w))
                    && (category.is_empty()
                        || e.categories.iter().any(|c| c.to_lowercase() == category))
                    && (!self.lib_favorites || e.favorite)
                    && (collection.is_empty() || e.collection.to_lowercase().contains(&collection))
            })
            .take(1000)
            .cloned()
            .collect();
        ui.columns(2, |cols| {
            egui::ScrollArea::vertical()
                .id_salt("library")
                .max_height(460.0)
                .show(&mut cols[0], |ui| {
                    for (k, e) in list.iter().enumerate() {
                        let dims = match (e.width, e.height, e.depth) {
                            (Some(w), Some(h), Some(d)) => format!(" — {w:.0}×{h:.0}×{d:.0}"),
                            _ => String::new(),
                        };
                        let label = format!("{}{}  [{}]", e.name, dims, e.categories.join(", "));
                        if ui
                            .selectable_label(self.lib_selected == Some(k), label)
                            .clicked()
                        {
                            self.lib_selected = Some(k);
                            self.lib_categories = e.categories.join(", ");
                            self.lib_tags = e.tags.join(", ");
                            self.lib_description = e.description.clone();
                            self.lib_favorite = e.favorite;
                            self.lib_entry_collection = e.collection.clone();
                        }
                    }
                });
            if let Some(k) = self.lib_selected
                && let Some(e) = list.get(k)
            {
                cols[1].heading(&e.name);
                cols[1].label(&e.path);
                cols[1].label(format!("{} · {}", e.kind, e.client));
                cols[1].label(format!("materials: {}", e.materials.join(", ")));
                let ctx = cols[1].ctx().clone();
                if !e.thumbnail.is_empty() {
                    self.load_preview(&ctx, &e.thumbnail);
                    if let Some((path, tex)) = &self.preview
                        && path == &e.thumbnail
                    {
                        cols[1].image(egui::load::SizedTexture::new(tex.id(), tex.size_vec2()));
                    }
                }
                cols[1].horizontal(|ui| {
                    if ui
                        .button(crate::i18n::t("Render preview"))
                        .on_hover_text(crate::i18n::t(
                            "Render a small PNG of this part and cache it in the library",
                        ))
                        .clicked()
                    {
                        match render_preview(Path::new(&e.path)) {
                            Ok(out) => match partlib::Index::open().and_then(|index| {
                                index.set_thumbnail(Path::new(&e.path), &out.to_string_lossy())
                            }) {
                                Ok(()) => {
                                    self.preview = None;
                                    self.load_preview(&ctx, &out.to_string_lossy());
                                    self.library_load();
                                }
                                Err(err) => self.error = Some(err),
                            },
                            Err(err) => self.error = Some(err),
                        }
                    }
                });
                cols[1].separator();
                cols[1].checkbox(&mut self.lib_favorite, crate::i18n::t("Favorite"));
                cols[1].label(crate::i18n::t("Collection"));
                cols[1].text_edit_singleline(&mut self.lib_entry_collection);
                cols[1].label(crate::i18n::t("Categories (comma separated)"));
                cols[1].text_edit_singleline(&mut self.lib_categories);
                cols[1].label(crate::i18n::t("Tags (comma separated)"));
                cols[1].text_edit_singleline(&mut self.lib_tags);
                cols[1].label(crate::i18n::t("Description"));
                cols[1].text_edit_singleline(&mut self.lib_description);
                if cols[1]
                    .button(crate::i18n::t("Save library metadata"))
                    .clicked()
                {
                    let cats: Vec<String> = self
                        .lib_categories
                        .split(',')
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .map(str::to_string)
                        .collect();
                    let tags: Vec<String> = self
                        .lib_tags
                        .split(',')
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .map(str::to_string)
                        .collect();
                    let saved = partlib::Index::open().and_then(|mut index| {
                        let entry = index.set_metadata(
                            Path::new(&e.path),
                            &cats,
                            &tags,
                            &self.lib_description,
                        )?;
                        index.set_favorite(Path::new(&e.path), self.lib_favorite)?;
                        index
                            .set_collection(Path::new(&e.path), self.lib_entry_collection.trim())?;
                        Ok(entry)
                    });
                    match saved {
                        Ok(entry) => {
                            self.lib_categories = entry.categories.join(", ");
                            self.lib_tags = entry.tags.join(", ");
                            self.library_load();
                        }
                        Err(err) => self.error = Some(err),
                    }
                }
            }
        });
    }

    fn cut_ui(&mut self, ui: &mut egui::Ui) -> bool {
        let mut open_blender = false;
        ui.horizontal(|ui| {
            ui.label(crate::i18n::t("Sheet"));
            let mut l = self.params.sheet.0;
            let mut w = self.params.sheet.1;
            crate::editors::field_label(ui, "Sheet");
            crate::expr::add(ui, &mut l, |d| d.speed(10.0).range(500.0..=6000.0));
            ui.label("×");
            crate::expr::add(ui, &mut w, |d| d.speed(10.0).range(500.0..=6000.0));
            self.params.sheet = (l, w);
            crate::editors::field_label(ui, "Kerf");
            crate::expr::add(ui, &mut self.params.kerf, |d| {
                d.speed(0.5).range(0.0..=10.0)
            });
            crate::editors::field_label(ui, "Trim");
            crate::expr::add(ui, &mut self.params.trim, |d| {
                d.speed(1.0).range(0.0..=50.0)
            });
            if ui.button(crate::i18n::t("Optimise")).clicked() {
                let name = format!("Run {}", self.doc.cut.runs.len() + 1);
                match self.doc.cut_run_with(Engine::Optimizer, &name, self.params) {
                    Ok(_) => {
                        self.dirty = true;
                        self.error = None;
                    }
                    Err(e) => self.error = Some(e),
                }
            }
            if ui.button(crate::i18n::t("Render with Blender…")).clicked() {
                open_blender = true;
            }
        });
        ui.label(crate::i18n::t(format!(
            "Consolidated list: {} cut sizes, {} parts",
            self.groups.len(),
            self.groups.iter().map(|g| g.qty).sum::<usize>()
        )));
        egui::ScrollArea::vertical()
            .id_salt("cut_history")
            .max_height(160.0)
            .show(ui, |ui| {
                let runs: Vec<(u32, String, usize, f64, bool, Engine)> = self
                    .doc
                    .cut
                    .runs
                    .iter()
                    .map(|r| {
                        (
                            r.id,
                            r.name.clone(),
                            r.sheets(),
                            r.usage(),
                            self.doc.cut.selected == Some(r.id),
                            r.engine,
                        )
                    })
                    .collect();
                for (id, name, sheets, usage, selected, engine) in runs {
                    ui.horizontal(|ui| {
                        if ui
                            .selectable_label(
                                selected,
                                format!(
                                    "{name} — {sheets} sheets, {:.1}% used ({engine})",
                                    usage * 100.0
                                ),
                            )
                            .clicked()
                        {
                            self.doc.cut.selected = Some(id);
                            self.dirty = true;
                        }
                        if ui.button(crate::i18n::t("Remove")).clicked() {
                            self.doc.cut.remove(id);
                            self.dirty = true;
                        }
                    });
                }
            });
        if let Some(run) = self.doc.cut.selected_run() {
            ui.separator();
            ui.label(crate::i18n::t(format!(
                "Sheets: {} · part area {:.2} m² · sheet area {:.2} m²",
                run.sheets(),
                run.part_area(),
                run.sheet_area()
            )));
            for board in &run.boards {
                ui.label(format!(
                    "{} · {} mm · {} sheets · {:.1}% used · {}",
                    board.material,
                    board.thickness,
                    board.sheets(),
                    board.usage() * 100.0,
                    board.engine
                ));
                for (k, sheet) in board.layout.sheets.iter().enumerate() {
                    let size = Vec2::new(
                        ui.available_width().min(360.0),
                        ui.available_width().min(360.0)
                            * (board.params.sheet.1 / board.params.sheet.0) as f32,
                    );
                    let (resp, p) = ui.allocate_painter(size, Sense::hover());
                    p.rect_filled(resp.rect, 1.0, Color32::from_gray(30));
                    let kx = resp.rect.width() as f64 / board.params.sheet.0;
                    let ky = resp.rect.height() as f64 / board.params.sheet.1;
                    let at = |x: f64, y: f64| {
                        Pos2::new(
                            resp.rect.left() + (x * kx) as f32,
                            resp.rect.bottom() - (y * ky) as f32,
                        )
                    };
                    for part in &sheet.parts {
                        let r = Rect::from_min_max(
                            at(part.x, part.y + part.h),
                            at(part.x + part.w, part.y),
                        );
                        p.rect_filled(r, 0.5, Color32::from_rgb(150, 140, 110));
                        p.rect_stroke(
                            r,
                            0.5,
                            Stroke::new(0.5, Color32::from_gray(220)),
                            egui::StrokeKind::Inside,
                        );
                    }
                    // Guillotine cuts in cutting order: a dashed black line with its number.
                    for c in &sheet.cuts {
                        let (a, b) = (at(c.x1, c.y1), at(c.x2, c.y2));
                        p.add(egui::Shape::dashed_line(
                            &[a, b],
                            Stroke::new(1.0, Color32::BLACK),
                            4.0,
                            2.5,
                        ));
                        if (b - a).length() < 12.0 {
                            continue;
                        }
                        let n = a + (b - a) * 0.5;
                        p.circle_filled(n, 5.0, Color32::WHITE);
                        p.circle_stroke(n, 5.0, Stroke::new(0.8, Color32::from_rgb(231, 76, 60)));
                        p.text(
                            n,
                            Align2::CENTER_CENTER,
                            c.order.to_string(),
                            FontId::proportional(8.0),
                            Color32::from_rgb(200, 40, 30),
                        );
                    }
                    p.text(
                        resp.rect.left_top() + Vec2::new(4.0, 4.0),
                        Align2::LEFT_TOP,
                        format!("{}", k + 1),
                        FontId::proportional(11.0),
                        Color32::LIGHT_GRAY,
                    );
                }
            }
        }
        open_blender
    }

    fn budget_ui(&mut self, ui: &mut egui::Ui) {
        let Some(budget) = self.budget.clone() else {
            ui.label(crate::i18n::t("The estimate is not available"));
            return;
        };
        ui.horizontal(|ui| {
            ui.label(crate::i18n::t(format!(
                "Rows: {} · total {:.2} · weight {:.1} kg",
                budget.rows.len(),
                budget.total,
                budget.weight
            )));
            if ui.button(crate::i18n::t("Recalculate")).clicked() {
                self.refresh();
            }
        });
        egui::ScrollArea::vertical()
            .id_salt("budget")
            .show(ui, |ui| {
                egui::Grid::new("budget_grid")
                    .striped(true)
                    .num_columns(5)
                    .show(ui, |ui| {
                        for h in ["Kind", "Name", "Quantity", "Price", "Total"] {
                            ui.strong(crate::i18n::t(h));
                        }
                        ui.end_row();
                        let mut changed: Option<(Kind, String, f64)> = None;
                        for row in &budget.rows {
                            ui.label(match row.kind {
                                Kind::Board => crate::i18n::t("Board"),
                                Kind::Edge => crate::i18n::t("Edge"),
                                Kind::Hardware => crate::i18n::t("Hardware"),
                                Kind::Cut => crate::i18n::t("Cutting"),
                            });
                            ui.label(&row.name);
                            ui.label(format!("{:.2} {}", row.qty, row.unit));
                            let mut price = row.price;
                            if ui
                                .add(egui::DragValue::new(&mut price).speed(0.01))
                                .changed()
                            {
                                changed = Some((row.kind, row.name.clone(), price));
                            }
                            ui.label(format!("{:.2}", row.total));
                            ui.end_row();
                        }
                        if let Some((kind, name, price)) = changed {
                            self.doc.prices.insert(budget::key(kind, &name), price);
                            self.dirty = true;
                            self.budget = self.doc.budget().ok();
                        }
                    });
            });
    }
}

/// Renders a small PNG of a library part or project into the config folder.
fn render_preview(path: &Path) -> Result<PathBuf, String> {
    let dir = partlib::roots_path()
        .and_then(|p| p.parent().map(|d| d.join("library-thumbs")))
        .ok_or("no config directory for the library previews")?;
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    path.hash(&mut hasher);
    std::fs::metadata(path)
        .ok()
        .and_then(|m| m.modified().ok())
        .hash(&mut hasher);
    let out = dir.join(format!("{:016x}.png", hasher.finish()));
    let options = cabinetcraft_cli::render::RenderOptions {
        width: 480,
        height: 360,
        ..Default::default()
    };
    cabinetcraft_cli::render::run_source(path, &out, &options)?;
    Ok(out)
}

/// Updates the library row of a saved project when it lives under one of the roots.
fn index_saved(path: &Path) {
    if !partlib::under_root(path, &partlib::roots()) {
        return;
    }
    if let Err(e) = partlib::Index::open().and_then(|index| index.index_file(path).map(|_| ())) {
        eprintln!("[library] {}: {e}", path.display());
    }
}

/// Shows the project window; returns true when the user asked for a Blender render.
/// Content of the project tab.
pub fn panel(ui: &mut egui::Ui, frame: &eframe::Frame, state: &mut State) -> bool {
    let previous_tab = state.tab;
    ui.horizontal(|ui| {
        ui.selectable_value(&mut state.tab, Tab::Instances, crate::i18n::t("Instances"));
        ui.selectable_value(&mut state.tab, Tab::Room, crate::i18n::t("Room"));
        ui.selectable_value(&mut state.tab, Tab::Cut, crate::i18n::t("Cut"));
        ui.selectable_value(&mut state.tab, Tab::Budget, crate::i18n::t("Budget"));
        ui.selectable_value(&mut state.tab, Tab::Library, crate::i18n::t("Library"));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui.button(crate::i18n::t("Save")).clicked() {
                state.save();
            }
            if ui.button(crate::i18n::t("Project parameters…")).clicked() {
                state.params_open = true;
            }
            if ui.button(crate::i18n::t("Check clearances")).on_hover_text(crate::i18n::t("Doors that cannot swing and drawers that cannot pull out because a wall or another instance is in the way")).clicked() {
                match state.doc.clearance(1.0) {
                    Ok(v) if v.is_empty() => {
                        state.notice = Some(crate::i18n::t("No clearance problems"));
                        state.error = None;
                    }
                    Ok(v) => {
                        state.error = Some(v.join(" · "));
                        state.notice = None;
                    }
                    Err(e) => {
                        state.error = Some(e);
                        state.notice = None;
                    }
                }
            }
        });
    });
    if state.tab == Tab::Room && previous_tab != Tab::Room {
        // Entering the room refits the whole plan; manual zoom can still take over afterwards.
        state.room_fit_auto = true;
        state.room_fit_size = None;
    }
    ui.separator();
    if let Some(e) = &state.error {
        ui.colored_label(Color32::from_rgb(230, 100, 100), e);
    } else if let Some(n) = &state.notice {
        ui.colored_label(Color32::from_rgb(120, 190, 120), n);
    }
    let open_blender = match state.tab {
        Tab::Instances => {
            state.instances(ui, frame);
            false
        }
        Tab::Room => {
            state.room_ui(ui);
            false
        }
        Tab::Cut => state.cut_ui(ui),
        Tab::Budget => {
            state.budget_ui(ui);
            false
        }
        Tab::Library => {
            state.library_ui(ui);
            false
        }
    };
    let ctx = ui.ctx().clone();
    state.params_window(&ctx);
    open_blender
}

#[cfg(test)]
mod tests {
    use super::{
        DistributeAxis, PLAN_BOTTOM_MARGIN, PLAN_FALLBACK_HEIGHT, PLAN_MIN_HEIGHT,
        ROOM_DEFAULT_ZOOM, ROOM_FIT_MARGIN, ROOM_MIN_ZOOM, ceiling_owner, changed_source_signature,
        distribute_args, dragged_position, fit_room_or_default, fit_room_view, hides_ceiling,
        plan_height, prompt_dismissed,
    };
    use cabinetcraft_core::assembly::{SourceState, SourceStatus};
    use eframe::egui::{Pos2, Vec2};

    #[test]
    fn drag_snaps_the_floor_axes_to_the_ten_mm_grid() {
        assert_eq!(
            dragged_position([593.0, 12.5, -407.0], [34.0, 0.0, -13.0], true),
            [630.0, 12.5, -420.0]
        );
    }

    #[test]
    fn drag_keeps_the_height_unless_the_viewport_moves_it() {
        assert_eq!(
            dragged_position([1000.0, 100.0, 200.0], [-20.0, 0.0, 0.0], true),
            [980.0, 100.0, 200.0]
        );
        assert_eq!(
            dragged_position([1000.0, 100.0, 200.0], [0.0, 37.0, 0.0], true),
            [1000.0, 137.0, 200.0]
        );
        assert_eq!(
            dragged_position([1003.0, 100.0, 200.0], [4.0, 0.0, 0.0], false),
            [1007.0, 100.0, 200.0]
        );
    }

    #[test]
    fn snap_rounds_negative_positions_like_the_plan() {
        assert_eq!(
            dragged_position([-4.0, 0.0, -16.0], [-6.0, 0.0, 0.0], true),
            [-10.0, 0.0, -20.0]
        );
    }

    #[test]
    fn fit_room_view_fits_and_centers_the_room_bounds() {
        let size = Vec2::new(600.0, 340.0);
        let (zoom, pan) = fit_room_view([0.0, 0.0, 4000.0, 3000.0], size, 20.0);
        assert!((zoom - 0.1).abs() < 1e-6);
        assert!((pan.x + 200.0).abs() < 1e-3);
        assert!((pan.y + 150.0).abs() < 1e-3);
        let center = size / 2.0 + pan;
        let at = |x: f32, z: f32| Pos2::new(center.x + x * zoom, center.y + z * zoom);
        let lo = at(0.0, 0.0);
        let hi = at(4000.0, 3000.0);
        assert!((lo.x - 100.0).abs() < 1e-3 && (lo.y - 20.0).abs() < 1e-3);
        assert!((hi.x - 500.0).abs() < 1e-3 && (hi.y - 320.0).abs() < 1e-3);
    }

    #[test]
    fn fit_room_view_handles_offsets_limits_and_empty_rooms() {
        let size = Vec2::new(600.0, 340.0);
        let (zoom, pan) = fit_room_view([1000.0, 2000.0, 3000.0, 2200.0], size, 20.0);
        assert!((zoom - 0.28).abs() < 1e-6);
        assert!((pan.x + 560.0).abs() < 1e-3);
        assert!((pan.y + 588.0).abs() < 1e-3);
        let (zoom, pan) = fit_room_or_default(None, size);
        assert_eq!(zoom, ROOM_DEFAULT_ZOOM);
        assert_eq!(pan, Vec2::ZERO);
        let (zoom, _) = fit_room_view([0.0, 0.0, 1e9, 1e9], size, ROOM_FIT_MARGIN);
        assert_eq!(zoom, ROOM_MIN_ZOOM);
    }

    #[test]
    fn plan_height_fills_the_tab_and_keeps_a_minimum() {
        assert_eq!(plan_height(700.0), 700.0 - PLAN_BOTTOM_MARGIN);
        assert_eq!(plan_height(PLAN_MIN_HEIGHT), PLAN_MIN_HEIGHT);
        assert_eq!(plan_height(40.0), PLAN_MIN_HEIGHT);
        assert_eq!(
            plan_height(f32::INFINITY),
            PLAN_FALLBACK_HEIGHT - PLAN_BOTTOM_MARGIN
        );
    }

    #[test]
    fn source_changed_prompt_tracks_the_changed_set_and_dismissal() {
        fn status(instance: u32, path: &str, state: SourceState) -> SourceStatus {
            SourceStatus {
                instance,
                name: format!("P{instance}"),
                path: path.to_string(),
                state,
            }
        }
        let a = status(2, "b.cabprt", SourceState::Changed);
        let b = status(1, "a.cabprt", SourceState::Changed);
        let current = status(3, "c.cabprt", SourceState::Current);
        let signature = changed_source_signature(&[a.clone(), b.clone(), current.clone()]);
        assert_eq!(
            signature,
            changed_source_signature(&[b.clone(), a.clone(), current.clone()])
        );
        assert!(signature.contains("1:a.cabprt"));
        assert!(signature.contains("2:b.cabprt"));
        assert_eq!(changed_source_signature(&[current]), "");
        let moved = status(2, "b2.cabprt", SourceState::Changed);
        let changed = changed_source_signature(&[moved, b]);
        assert_ne!(signature, changed);
        assert!(!prompt_dismissed(&signature, None));
        assert!(prompt_dismissed(&signature, Some(signature.as_str())));
        assert!(!prompt_dismissed(&changed, Some(signature.as_str())));
        assert!(!prompt_dismissed("", Some("")));
    }

    #[test]
    fn instances_preview_hides_only_the_ceiling_slab() {
        let mut doc = cabinetcraft_core::assembly::Assembly::new("Kitchen room", "");
        assert_eq!(ceiling_owner(&doc), None);
        assert!(!hides_ceiling(ceiling_owner(&doc), 4));
        doc.ceiling = Some(cabinetcraft_core::assembly::Ceiling {
            id: 4,
            name: "Techo".into(),
            height: 2300.0,
            thickness: 20.0,
            material: String::new(),
        });
        let id = ceiling_owner(&doc);
        assert_eq!(id, Some(4));
        assert!(hides_ceiling(id, 4));
        assert!(!hides_ceiling(id, 5));
    }

    #[test]
    fn distribute_args_only_send_a_gap_when_fixed() {
        assert_eq!(
            distribute_args(&[1, 2, 3], DistributeAxis::X, false, 25.0),
            serde_json::json!({"ids": [1, 2, 3], "axis": "x"})
        );
        assert_eq!(
            distribute_args(&[4, 5, 6], DistributeAxis::Z, true, 25.0),
            serde_json::json!({"ids": [4, 5, 6], "axis": "z", "gap": 25.0})
        );
    }
}
