//! Native product model: parametric cabinets and commands to change them.
//!
//! The project stores parameters (dimensions, shelves, partitions, doors), and parts are built from them
//! by [`build`] as [`Panel`]. So the specification, sheet cutting, cutting maps, estimate and XML
//! for Raskroy work with native models the same way as with Bazis models.
//! All changes go through [`Session::execute`]: a command with JSON parameters.
//! The CLI, the window and MCP will call the same entry point.

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::contour::Seg;
use crate::geom::Frame;
use crate::panel::{BlockInfo, Edge, Hole, Panel, Texture};

pub use crate::view::{Face, FrontRect, bounds, front_view, iso_view};

pub mod actions;
pub mod analysis;
pub mod block_resize;
pub mod catalog;
mod commands;
pub mod components;
pub mod fill;
pub mod fronts;
pub mod hardware_catalog;
pub mod methods;
pub mod motion;
pub mod mount;
pub mod profiles;
pub mod shape;
pub mod sliding;
pub mod templates;
pub use commands::{COMMANDS, Session};
pub use components::Component;
pub use fronts::{DoorStyle, Front, FrontKind, HandleKind, HandlePosition};
pub use hardware_catalog::{Hardware, Kind as HardwareKind};
pub use methods::{CarcassRule, DoorRule, DrawerBottom, DrawerRule, Gola, Method, Mount, Priority};
pub use mount::{Anchor, Cleat, MountKind};
pub use profiles::Profile;
pub use sliding::SlidingSystem;

/// Part document extension: one parametric product (cabinet, corner unit, countertop).
pub const PART_EXT: &str = "cabprt";
/// Project (assembly) document extension: several part instances and the room.
pub const PROJECT_EXT: &str = "cabprj";
/// Drawing document extension.
pub const DRAWING_EXT: &str = "cabdraw";
/// Render document extension.
pub const RENDER_EXT: &str = "cabredr";

/// A part document. Files saved before the rename (`.dcraft`) are read as parts too.
pub fn is_part_file(path: &std::path::Path) -> bool {
    path.extension()
        .is_some_and(|e| e.eq_ignore_ascii_case(PART_EXT) || e.eq_ignore_ascii_case("dcraft"))
}

/// Former name of [`is_part_file`], kept for adapters that still call it a project.
pub fn is_project_file(path: &std::path::Path) -> bool {
    is_part_file(path)
}

/// Format tag in a `.dcraft` project file.
pub const FORMAT: &str = "dowel-craft/3";
/// Format 2 and older: `Cabinet.position` was the bottom-left-back corner.
const FORMAT_BACK_ORIGIN: &str = "dowel-craft/2";
const FORMAT_BACK_ORIGIN_OLD_NAME: &str = "basis-craft/2";
/// The same format under the program's former name (basis-craft).
const FORMAT_OLD_NAME: &str = "basis-craft/2";
/// Former format: no object tree (free parts stored as bounding boxes). Readable if it has no free parts.
const FORMAT_V1: &str = "basis-craft/1";

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Material {
    pub name: String,
    #[serde(default)]
    pub article: String,
    pub thickness: f64,
    /// Sheet size, mm.
    #[serde(default = "default_sheet")]
    pub sheet: (f64, f64),
    /// Material usage coefficient for the estimate.
    #[serde(default = "default_coef")]
    pub coef: f64,
    /// Sheet edge trim, mm; none — the global sheet cutting setting (usually 0 for countertops).
    #[serde(default)]
    pub trim: Option<f64>,
    /// Kerf, mm; none — the global one.
    #[serde(default)]
    pub kerf: Option<f64>,
    /// Texture image for 3D (file path).
    #[serde(default)]
    pub texture: Option<String>,
    /// Texture tile size on parts, mm (length along the grain × width); none — 1000 × 1000.
    #[serde(default)]
    pub texture_size: Option<[f64; 2]>,
    /// Price per m² for the estimate; 0 — not set.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub price: f64,
    /// The price is entered and shown per sheet (it is still kept per m²).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub price_per_sheet: bool,
    /// Weight of 1 m², kg (a sheet's weight divided by its area); 0 — not set.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub weight: f64,
    /// Free-text description for the library ("oak veneer, matt"); not used by the builder.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub description: String,
    /// The board has a grain direction (Polyboard's "Fibra").
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub grain: bool,
    /// Surface colour in the library and the 3D view, RGB; none — guessed from the name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<[u8; 3]>,
    /// 0–100 %: 0 is opaque.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub transparency: f64,
    /// 0–100 %: 0 is matt.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub gloss: f64,
}

fn is_zero(v: &f64) -> bool {
    *v == 0.0
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct EdgeMaterial {
    pub name: String,
    #[serde(default)]
    pub article: String,
    pub thickness: f64,
    /// Band width, mm.
    #[serde(default)]
    pub width: f64,
    /// Price per metre for the estimate; 0 — not set.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub price: f64,
    /// Free-text description for the library; not used by the builder.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub description: String,
    /// Band texture image for 3D (file path).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub texture: Option<String>,
    /// Surface colour in the library and the 3D view, RGB; none — guessed from the name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<[u8; 3]>,
    /// 0–100 %: 0 is opaque.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub transparency: f64,
    /// 0–100 %: 0 is matt.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub gloss: f64,
    /// Deduct the banding thickness from the blank cut size on banded sides. None — legacy
    /// default: only 2 mm and thicker bandings deduct.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub deduct: Option<bool>,
}

impl EdgeMaterial {
    /// Whether this banding is deducted from the piece's cut size.
    pub fn deducts(&self) -> bool {
        self.deduct.unwrap_or(self.thickness >= 2.0)
    }
}

fn default_sheet() -> (f64, f64) {
    (2800.0, 2070.0)
}
fn default_coef() -> f64 {
    1.2
}
fn default_gap() -> f64 {
    2.0
}

fn default_true() -> bool {
    true
}

fn is_true(v: &bool) -> bool {
    *v
}

fn default_handle_length() -> f64 {
    fronts::DEFAULT_HANDLE_LENGTH
}

fn is_default_handle_length(v: &f64) -> bool {
    *v == fronts::DEFAULT_HANDLE_LENGTH
}

/// Drawer fronts in one space: a space runs from the carcass floor or the top face of a shelf up to
/// the next shelf of its section or, with no shelf above, the top panel. Its own list of front
/// heights, bottom to top, is what makes a cabinet with drawers in some spaces and not in others.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct DrawerSpace {
    /// Section the space belongs to, left to right from 0.
    pub section: usize,
    /// Height of the space's floor above the top face of the bottom panel, mm, like a shelf;
    /// 0 — the lowest space.
    pub bottom: f64,
    /// Front heights bottom to top, mm; 0 — auto, sharing the rest of the space; empty — no drawers.
    pub heights: Vec<f64>,
    /// Opening mode of this stack's fronts; none — like the cabinet (`gola` / `handle`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub opening: Option<HandleKind>,
}

/// Shelf: which section (between partitions, left to right from 0) and at what height
/// its bottom face is above the top face of the bottom, mm.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Shelf {
    /// Persistent id: keeps the part key stable when another shelf is inserted before this one.
    #[serde(default)]
    pub id: u32,
    #[serde(default)]
    pub section: usize,
    pub height: f64,
    /// No board: the line only divides the section into spaces (drawers above and below), like a
    /// null panel in a cabinet program. The space above starts at the same line.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub null: bool,
    /// Distance from the cabinet's outer top edge down to the shelf's top face, mm; none — the height
    /// is measured from the top face of the bottom panel.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub top_gap: Option<f64>,
}

impl Shelf {
    /// Bottom face of the shelf above the top face of the bottom panel, mm. A shelf measured from the
    /// top edge (top_gap) is resolved from the cabinet height and board thickness.
    pub fn height_in(&self, height: f64, plinth: f64, board: f64, thick: f64) -> f64 {
        match self.top_gap {
            Some(gap) => height - gap - thick - plinth - board,
            None => self.height,
        }
    }
}

/// Override of a generated cabinet front: an absolute size and a shift from where the generator put it.
/// The door and drawer counts stay the generator: `index` points into the generated list (drawer fronts from the
/// bottom up first, then door leaves from left to right). Fields left out keep the generated value.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq)]
pub struct FrontOverride {
    /// Index in the generated front list.
    pub index: usize,
    /// Width, mm; none — as generated.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub width: Option<f64>,
    /// Height, mm; none — as generated.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub height: Option<f64>,
    /// Horizontal shift from the generated position, mm.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub x: Option<f64>,
    /// Vertical shift from the generated position, mm.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub y: Option<f64>,
}

/// Cabinet: side panels, bottom and top between the side panels, plinth, partitions, shelves,
/// overlay back panel and overlay doors. Axes: X — right, Y — up, Z — towards the front.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Cabinet {
    pub id: u32,
    #[serde(default)]
    pub name: String,
    /// Cabinet joint fasteners (name from the library); shelves sit on shelf supports. None — no drilling.
    #[serde(default)]
    pub fastener: Option<String>,
    /// Position of the front-left-bottom corner, mm; the cabinet body extends towards negative Z
    /// and the front face lies on Z = position.z.
    #[serde(default)]
    pub position: [f64; 3],
    pub width: f64,
    pub height: f64,
    pub depth: f64,
    /// Cabinet material (name from `materials`).
    pub material: String,
    /// Edge banding for front edges and doors (name from `edges`).
    #[serde(default)]
    pub edge: Option<String>,
    /// Door edge banding; none — the cabinet edge banding is used on the door leaves.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub door_edge: Option<String>,
    /// Plinth height, mm; 0 — no plinth.
    #[serde(default)]
    pub plinth: f64,
    /// The plinth height is on adjustable legs: the side panels stand on them, no plinth board.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub legs: bool,
    /// How the cabinet is fixed in the room: standing, wall anchors, a French cleat, a rail, ceiling rods,
    /// adjustable legs, built-in or an island. Old files have no field: such a cabinet stands on the floor.
    #[serde(default, skip_serializing_if = "MountKind::is_standing")]
    pub mount: MountKind,
    /// Gap between the cabinet and the wall or ceiling it is fixed to, mm.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub mount_clearance: f64,
    /// Height of the fixing above the cabinet's bottom, mm; 0 — automatic.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub mount_height: f64,
    /// Wall anchors of an anchored cabinet; none — two screws per started 600 mm of width.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub anchor: Option<Anchor>,
    /// Hanging rail of a hanging-rail cabinet; none — the standard 2000 mm rail.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rail: Option<Cleat>,
    /// French cleat of a french-cleat cabinet; none — the standard 80 mm profile.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cleat: Option<Cleat>,
    /// Back panel material; none — no back panel.
    #[serde(default)]
    pub back: Option<String>,
    /// The back panel sits in grooves of the side panels, bottom and top instead of being nailed on the back.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub back_groove: Option<BackGroove>,
    /// Left faces of partitions from the cabinet's left edge, mm.
    #[serde(default)]
    pub partitions: Vec<f64>,
    /// Persistent ids parallel to `partitions`; assigned on load and kept in sync by the commands.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub partition_ids: Vec<u32>,
    /// Parallel to partitions: true — the value is measured from the right outer edge to the
    /// partition's right face; false — the left face from the left edge.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub partitions_from_right: Vec<bool>,
    #[serde(default)]
    pub shelves: Vec<Shelf>,
    /// Parts drawn by hand inside the cabinet (panels, doors, drawers): they hang from it in the
    /// model tree and their positions are measured from its bottom-left-back corner.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub parts: Vec<Object>,
    /// Number of doors across the width; 0 — open cabinet.
    #[serde(default)]
    pub doors: u32,
    /// Door material; none — the cabinet material.
    #[serde(default)]
    pub door_material: Option<String>,
    /// Gap between doors and at the edges, mm.
    #[serde(default = "default_gap")]
    pub door_gap: f64,
    /// Drawers: front heights bottom to top, mm. Doors cover the height above them.
    /// The legacy single stack at the bottom of `drawer_section`; `drawer_spaces` replaces it.
    #[serde(default)]
    pub drawers: Vec<f64>,
    /// Persistent ids parallel to `drawers`; assigned on load and kept in sync by the commands.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub drawer_ids: Vec<u32>,
    /// Drawer stacks in their own spaces: drawers in the lower shelf compartment and a door above,
    /// or drawers above a shelf, without touching `drawers`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub drawer_spaces: Vec<DrawerSpace>,
    /// Drawer runner length (box depth), mm; none — cabinet depth rounded down to 50 mm.
    #[serde(default)]
    pub drawer_depth: Option<f64>,
    /// Section with drawers (left to right from 0), if there are partitions.
    #[serde(default)]
    pub drawer_section: usize,
    /// Per-front overrides by index in the generated list (drawer fronts from the bottom up first, then door leaves
    /// from left to right). The door and drawer counts remain the generator.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fronts: Vec<FrontOverride>,
    /// Gola profile instead of handles: the doors are cut at the top and two strips inside make the finger recess;
    /// drawer fronts get a wide gap with a strip between them.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub gola: bool,
    /// The profile between the fronts only: no strip above the last front of a space that reaches the top
    /// panel, so the top front keeps the ordinary gap to the top.
    #[serde(default = "default_true", skip_serializing_if = "is_true")]
    pub gola_top: bool,
    /// Doors hang this much below the cabinet, mm (a shadow line over what is below).
    #[serde(default)]
    pub door_overhang: f64,
    /// Door style: flat (default), the handleless gola profile, a frame or a glass panel in a frame.
    #[serde(default, skip_serializing_if = "DoorStyle::is_flat")]
    pub style: DoorStyle,
    /// Handle on the doors and drawer fronts; none by default.
    #[serde(default, skip_serializing_if = "HandleKind::is_none")]
    pub handle: HandleKind,
    /// Bar handle length, mm.
    #[serde(
        default = "default_handle_length",
        skip_serializing_if = "is_default_handle_length"
    )]
    pub handle_length: f64,
    /// Where the handle sits on a front.
    #[serde(default, skip_serializing_if = "HandlePosition::is_top")]
    pub handle_position: HandlePosition,
    /// Manufacturing method used by this cabinet (a name from the project's `methods`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub method: Option<String>,
    /// Hinge from the project or the catalogue; none — the built-in overlay hinge.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hinge: Option<String>,
    /// Drawer runner from the project or the catalogue; none — the built-in ball-bearing runner.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub runner: Option<String>,
    /// Handle model from the project or the catalogue; none — the handle kind's built-in model.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub handle_hardware: Option<String>,
}

impl Cabinet {
    /// Bottom-left-back corner of the body in project coordinates: the origin of the internal
    /// construction axes, derived from the front-left-bottom [`Cabinet::position`].
    pub fn back_origin(&self) -> [f64; 3] {
        [
            self.position[0],
            self.position[1],
            self.position[2] - self.depth,
        ]
    }

    /// Left face of partition i from the cabinet's left edge, resolving partitions measured from
    /// the right outer edge.
    pub fn partition_left(&self, i: usize, board: f64) -> f64 {
        let value = self.partitions[i];
        if self.partitions_from_right.get(i).copied().unwrap_or(false) {
            self.width - value - board
        } else {
            value
        }
    }

    /// Left faces of all partitions, in the stored order.
    pub fn partition_faces(&self, board: f64) -> Vec<f64> {
        (0..self.partitions.len())
            .map(|i| self.partition_left(i, board))
            .collect()
    }

    /// The drawer stacks in effect: the spaces of the file, or one stack at the bottom of
    /// `drawer_section` for the legacy `drawers` list.
    pub fn spaces(&self) -> Vec<DrawerSpace> {
        let mut out = self.drawer_spaces.clone();
        if !out.is_empty() {
            out.retain(|s| !s.heights.is_empty());
            return out;
        }
        if self.drawers.is_empty() {
            return Vec::new();
        }
        vec![DrawerSpace {
            section: self.drawer_section,
            bottom: 0.0,
            heights: self.drawers.clone(),
            opening: None,
        }]
    }
}

/// Drawer front heights where 0 means "Auto": what is left of `space` after the given fronts and the `gaps` is shared
/// equally in whole mm, the remainder going to the top auto front (as Bazis rounds them).
pub(crate) fn front_heights(heights: &[f64], space: f64, gaps: f64) -> Result<Vec<f64>, String> {
    if heights.iter().any(|&h| h < 0.0) {
        return Err("drawer front heights cannot be negative".into());
    }
    let auto = heights.iter().filter(|&&h| h == 0.0).count();
    if auto == 0 {
        return Ok(heights.to_vec());
    }
    let left = space - gaps - heights.iter().sum::<f64>();
    let each = (left / auto as f64).floor();
    if each < 100.0 {
        return Err(format!(
            "auto drawer fronts: {left:.0} mm left for {auto} of them, at least 100 mm each is needed"
        ));
    }
    let top = heights.iter().rposition(|&h| h == 0.0).unwrap_or(0);
    Ok(heights
        .iter()
        .enumerate()
        .map(|(i, &h)| {
            if h > 0.0 {
                h
            } else if i == top {
                left - each * (auto - 1) as f64
            } else {
                each
            }
        })
        .collect())
}

/// Groove for a back panel.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
pub struct BackGroove {
    /// From the back edge of the carcass to the groove, mm.
    #[serde(default = "default_groove_offset")]
    pub offset: f64,
    /// Into the board, mm; the back panel goes 1 mm less deep.
    #[serde(default = "default_groove_depth")]
    pub depth: f64,
    /// Across, mm; none — the back panel thickness plus 1 mm. The back panel sits in the middle of it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub width: Option<f64>,
}

fn default_groove_offset() -> f64 {
    16.0
}

fn default_groove_depth() -> f64 {
    8.0
}

impl BackGroove {
    /// Play between the back panel and the groove: across (width) and at the groove bottom, mm.
    const PLAY: f64 = 1.0;
}

/// Countertop: lies on top of cabinets, positioned by its bottom-left-back corner.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Countertop {
    pub id: u32,
    #[serde(default)]
    pub name: String,
    pub material: String,
    #[serde(default)]
    pub position: [f64; 3],
    pub length: f64,
    pub depth: f64,
    /// Front edge banding.
    #[serde(default)]
    pub edge: Option<String>,
}

/// L-shaped corner unit in a room corner: a wing along X (`width_x`) and a wing along Z (`width_z`)
/// from the shared back corner `position`. Walls are behind the wings, fronts face the inner corner.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Corner {
    pub id: u32,
    #[serde(default)]
    pub name: String,
    /// Unit joint fasteners; shelves sit on shelf supports.
    #[serde(default)]
    pub fastener: Option<String>,
    #[serde(default)]
    pub position: [f64; 3],
    pub width_x: f64,
    pub width_z: f64,
    pub height: f64,
    pub depth: f64,
    pub material: String,
    #[serde(default)]
    pub edge: Option<String>,
    #[serde(default)]
    pub plinth: f64,
    #[serde(default)]
    pub back: Option<String>,
    /// Shelf heights above the top of the bottom, mm.
    #[serde(default)]
    pub shelves: Vec<f64>,
    /// Persistent ids parallel to `shelves`; assigned on load and kept in sync by the commands.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub shelf_ids: Vec<u32>,
    /// Doors on both wings.
    #[serde(default)]
    pub doors: bool,
    #[serde(default)]
    pub door_material: Option<String>,
    #[serde(default = "default_gap")]
    pub door_gap: f64,
    /// Manufacturing method used by this unit (a name from the project's `methods`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub method: Option<String>,
    /// Gola profile instead of handles.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub gola: bool,
    /// Door style: flat (default), the handleless gola profile, a frame or a glass panel in a frame.
    #[serde(default, skip_serializing_if = "DoorStyle::is_flat")]
    pub style: DoorStyle,
    /// Handle on the doors; none by default.
    #[serde(default, skip_serializing_if = "HandleKind::is_none")]
    pub handle: HandleKind,
    /// Bar handle length, mm.
    #[serde(
        default = "default_handle_length",
        skip_serializing_if = "is_default_handle_length"
    )]
    pub handle_length: f64,
    /// Where the handle sits on a door.
    #[serde(default, skip_serializing_if = "HandlePosition::is_top")]
    pub handle_position: HandlePosition,
    /// Handle model from the project or the catalogue; none — the handle kind's built-in model.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub handle_hardware: Option<String>,
}

/// Free part: a board with an arbitrary contour — this is how parts from Bazis models get into the project.
/// A panel in the project tree: contour, material, edge banding, holes and exact position.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct FreePanel {
    pub id: u32,
    #[serde(default)]
    pub name: String,
    /// Item number (for imported ones — from the source model).
    #[serde(default)]
    pub pos: String,
    #[serde(default)]
    pub designation: String,
    pub material: String,
    /// Contour in panel axes, bounding box from (0, 0).
    pub segs: Vec<Seg>,
    pub texture: Texture,
    #[serde(default)]
    pub edges: Vec<Edge>,
    /// Holes in panel coordinates.
    #[serde(default)]
    pub holes: Vec<Hole>,
    /// Grooves (from the Bazis model).
    #[serde(default)]
    pub grooves: Vec<crate::panel::Groove>,
    /// Purpose — for coloring on views.
    #[serde(default)]
    pub kind: Kind,
    /// Null panel: no material, zero thickness; keeps its contour as an opening boundary drawn as a line.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub null: bool,
    /// Position relative to the parent; thickness runs along the panel's +Z.
    pub frame: Frame,
}

/// Block (assembly unit): a named group of objects with its own position.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Block {
    pub id: u32,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub frame: Frame,
    #[serde(default)]
    pub children: Vec<Object>,
}

/// Hardware model (from `.fr3d`): not included in sheet cutting, drills its holes into the panels it
/// touches, counted in the estimate by name. Holes and bounding box are stored in the project — the file may disappear.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Furniture {
    pub id: u32,
    pub name: String,
    #[serde(default)]
    pub kind: String,
    /// File the model was placed from.
    #[serde(default)]
    pub source: String,
    #[serde(default)]
    pub frame: Frame,
    #[serde(default)]
    pub holes: Vec<crate::panel::WorldHole>,
    /// Bounding box in model axes.
    pub lo: [f64; 3],
    pub hi: [f64; 3],
}

/// Project tree object.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum Object {
    Panel(FreePanel),
    Block(Block),
    Furniture(Furniture),
}

impl Object {
    pub fn id(&self) -> u32 {
        match self {
            Object::Panel(p) => p.id,
            Object::Block(b) => b.id,
            Object::Furniture(f) => f.id,
        }
    }
}

/// Thickness of a tree panel (from its material).
fn panels_thickness(p: &Project, id: u32) -> Result<f64, String> {
    let fp = p.panel(id).ok_or_else(|| format!("no panel {id}"))?;
    Ok(p.material(&fp.material)?.thickness)
}

/// All tree panels, depth-first.
fn walk_panels<'a>(objects: &'a [Object], out: &mut Vec<&'a FreePanel>) {
    for o in objects {
        match o {
            Object::Panel(p) => out.push(p),
            Object::Block(b) => walk_panels(&b.children, out),
            Object::Furniture(_) => {}
        }
    }
}

/// Object with id `id` anywhere in the tree.
fn find_mut(objects: &mut [Object], id: u32) -> Option<&mut Object> {
    for o in objects {
        if o.id() == id {
            return Some(o);
        }
        if let Object::Block(b) = o
            && let Some(found) = find_mut(&mut b.children, id)
        {
            return Some(found);
        }
    }
    None
}

fn remove(objects: &mut Vec<Object>, id: u32) -> Option<Object> {
    if let Some(i) = objects.iter().position(|o| o.id() == id) {
        return Some(objects.remove(i));
    }
    objects.iter_mut().find_map(|o| match o {
        Object::Block(b) => remove(&mut b.children, id),
        Object::Panel(_) | Object::Furniture(_) => None,
    })
}

/// Mutable object anywhere in the project: the root object tree or inside a cabinet's parts.
pub(crate) fn find_object_mut(p: &mut Project, id: u32) -> Option<&mut Object> {
    for c in &mut p.cabinets {
        if let Some(found) = find_mut(&mut c.parts, id) {
            return Some(found);
        }
    }
    find_mut(&mut p.objects, id)
}

/// Removes and returns an object from anywhere in the project (root tree or cabinet parts).
pub(crate) fn remove_object(p: &mut Project, id: u32) -> Option<Object> {
    for c in &mut p.cabinets {
        if let Some(found) = remove(&mut c.parts, id) {
            return Some(found);
        }
    }
    remove(&mut p.objects, id)
}

fn max_id(objects: &[Object]) -> u32 {
    objects
        .iter()
        .map(|o| match o {
            Object::Panel(p) => p.id,
            Object::Furniture(f) => f.id,
            Object::Block(b) => b.id.max(max_id(&b.children)),
        })
        .max()
        .unwrap_or(0)
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Project {
    pub format: String,
    pub name: String,
    /// Stable id of the part across saves and moves; used by projects (`.cabprj`) to track their source.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub uid: String,
    /// Library categories ("Kitchen base", "Closet"): free text, saved with the part.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub categories: Vec<String>,
    /// Library tags: free text, saved with the part.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<String>,
    /// Library description: free text, not used by the builder.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub description: String,
    #[serde(default)]
    pub materials: Vec<Material>,
    #[serde(default)]
    pub edges: Vec<EdgeMaterial>,
    #[serde(default)]
    pub cabinets: Vec<Cabinet>,
    #[serde(default)]
    pub countertops: Vec<Countertop>,
    #[serde(default)]
    pub corners: Vec<Corner>,
    /// Tree of panels and blocks (free parts, import from Bazis).
    #[serde(default)]
    pub objects: Vec<Object>,
    /// Fasteners between tree panels.
    #[serde(default)]
    pub fasteners: Vec<FastenerInst>,
    /// Custom fastener library; empty — the default library ([`crate::fasteners::library`]).
    #[serde(default)]
    pub fastener_defs: Vec<crate::fasteners::Def>,
    /// Guide lines: parts snap to them when dragged or resized.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub guides: Vec<Guide>,
    /// Manufacturing methods used by this project: copies of the global library, so the file opens the same anywhere.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub methods: Vec<Method>,
    /// Hardware used by this project: copies of the catalogue, so drilling and the estimate do not depend on this machine.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub hardware: Vec<Hardware>,
    /// Sliding-door systems in front of an opening.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sliding: Vec<SlidingSystem>,
    /// Cut workspace: optimisation runs and the selected one.
    #[serde(default, skip_serializing_if = "crate::cut::History::is_empty")]
    pub cut: crate::cut::History,
    /// Estimate price overrides: `board:Name`, `edge:Name`, `hardware:Name`.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub prices: std::collections::BTreeMap<String, f64>,
    /// Per-part edits keyed by [`Part::key`]. Stale entries are pruned after every successful build.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub part_edits: Vec<PartEdit>,
    /// Relative edge anchors of free panels (filled panels follow their opening, or a user anchor).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub panel_anchors: Vec<PanelAnchor>,
}

/// A per-part edit keyed by [`Part::key`]. Every field is optional: an edit carries only what changed.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct PartEdit {
    /// The part this edit applies to.
    pub key: String,
    /// Parts this one runs over at their joint, overriding the manufacturing method.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub priority_over: Vec<String>,
    /// Signed size changes relative to other parts.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub oversize: Vec<Oversize>,
    /// Translation of the built part, mm.
    #[serde(default, skip_serializing_if = "is_zero_offset")]
    pub offset: [f64; 3],
    /// Material override for this part: a name from `Project.materials`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub material: Option<String>,
    /// Edge banding override for this part.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub edges: Option<EdgeSet>,
    /// Null panel: no material and zero thickness, kept as a line and an opening boundary.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub null: bool,
}

fn is_zero_offset(v: &[f64; 3]) -> bool {
    v.iter().all(|d| *d == 0.0)
}

impl PartEdit {
    /// Nothing left to apply: the entry can be dropped.
    pub fn is_empty(&self) -> bool {
        self.priority_over.is_empty()
            && self.oversize.is_empty()
            && is_zero_offset(&self.offset)
            && self.material.is_none()
            && self.edges.is_none()
            && !self.null
    }
}

/// Edge banding override: the banded contour segments and the banding to use.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct EdgeSet {
    /// Edge banding name from `Project.edges`.
    pub material: String,
    /// Contour segment indices: 0 bottom, 1 left, 2 top, 3 right for a rectangle.
    #[serde(default)]
    pub segments: Vec<usize>,
    /// Trim the blank by the banding thickness; none — use the edge banding's deduct setting.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clip: Option<bool>,
    /// Jointing allowance, mm.
    #[serde(default)]
    pub allowance: f64,
}

/// One joint of a part: the two keys, which one runs outside, whether the choice is explicit and the winner
/// the manufacturing method gives when there is no override. The front group key (`<cabinet>:front`) stands for
/// all doors and drawer fronts of the cabinet.
#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct JointRow {
    pub a: String,
    pub b: String,
    pub winner: String,
    pub explicit: bool,
    pub default_winner: String,
}

/// A signed size change of one part relative to another, in mm: the edge that faces the reference moves,
/// the opposite edge stays. Positive grows, negative shrinks.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Oversize {
    /// The part whose edge the delta is measured against.
    pub reference: String,
    pub delta: f64,
    /// Edge axis when the reference overlaps the part in both directions (a front against a side);
    /// none — the axis that separates the two centres the most.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        with = "opt_axis_name"
    )]
    pub axis: Option<usize>,
}

/// Relative placement of a free panel edge: it follows an edge of another part plus an offset, mm.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct PanelAnchor {
    /// Free panel id.
    pub panel: u32,
    /// Axis (0 — X, 1 — Y, 2 — Z) of the edge.
    #[serde(with = "axis_name")]
    pub axis: usize,
    /// true — the panel's far edge (origin + size), false — its near edge (origin).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub edge: bool,
    /// Reference part key (`<cabinet>:<role>` or `tree:<id>`).
    pub reference: String,
    /// Which edge of the reference part: true — far edge, false — near edge.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub reference_edge: bool,
    /// Offset added to the reference edge, mm.
    #[serde(default)]
    pub offset: f64,
    /// Distance as a percentage of the reference part's size along the axis, measured from the
    /// chosen reference edge towards its opposite edge; when set it overrides offset.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub percent: Option<f64>,
    /// Explicit smart dimension (drawn in the views); false — automatic opening boundary anchor.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub dimension: bool,
}

/// A guide line across the whole model at `at` mm along `axis` (0 — X, a vertical line in the front view; 1 — Y,
/// a horizontal one; 2 — Z, depth).
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
pub struct Guide {
    #[serde(with = "axis_name")]
    pub axis: usize,
    pub at: f64,
    /// Hidden: not drawn, nothing snaps to it, but kept in the project.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub hidden: bool,
}

/// An axis as "x", "y" or "z" in the project file and commands.
mod axis_name {
    use serde::{Deserialize, Deserializer, Serializer, de::Error};

    pub fn serialize<S: Serializer>(axis: &usize, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(["x", "y", "z"].get(*axis).copied().unwrap_or("x"))
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<usize, D::Error> {
        let name = String::deserialize(d)?;
        ["x", "y", "z"]
            .iter()
            .position(|a| a.eq_ignore_ascii_case(&name))
            .ok_or_else(|| D::Error::custom(format!("axis must be x, y or z, not “{name}”")))
    }
}

/// Optional axis name ("x", "y" or "z") in the project file.
mod opt_axis_name {
    use serde::{Deserialize, Deserializer, Serializer, de::Error};

    pub fn serialize<S: Serializer>(axis: &Option<usize>, s: S) -> Result<S::Ok, S::Error> {
        match axis {
            Some(a) => super::axis_name::serialize(a, s),
            None => s.serialize_none(),
        }
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Option<usize>, D::Error> {
        let name = Option::<String>::deserialize(d)?;
        match name {
            None => Ok(None),
            Some(name) => ["x", "y", "z"]
                .iter()
                .position(|a| a.eq_ignore_ascii_case(&name))
                .map(Some)
                .ok_or_else(|| D::Error::custom(format!("axis must be x, y or z, not “{name}”"))),
        }
    }
}

/// Fastener at a joint of two tree panels: edge of `b` on the face of `a` (order doesn't matter — the joint is searched both ways).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct FastenerInst {
    pub id: u32,
    /// Fastener name from the library.
    pub kind: String,
    pub a: u32,
    pub b: u32,
    /// Points along the joint, mm from its start; none — by the fastener rule (offset and pitch).
    #[serde(default)]
    pub positions: Option<Vec<f64>>,
    /// Cam lock cup outside the cabinet (inside by default).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub outside: bool,
}

impl Project {
    pub fn new(name: &str) -> Self {
        Project {
            format: FORMAT.into(),
            name: name.into(),
            uid: String::new(),
            categories: Vec::new(),
            tags: Vec::new(),
            description: String::new(),
            materials: Vec::new(),
            edges: Vec::new(),
            cabinets: Vec::new(),
            countertops: Vec::new(),
            corners: Vec::new(),
            objects: Vec::new(),
            fasteners: Vec::new(),
            fastener_defs: Vec::new(),
            guides: Vec::new(),
            methods: Vec::new(),
            hardware: Vec::new(),
            sliding: Vec::new(),
            cut: crate::cut::History::default(),
            prices: std::collections::BTreeMap::new(),
            part_edits: Vec::new(),
            panel_anchors: Vec::new(),
        }
    }

    /// The project's fastener library.
    pub fn defs(&self) -> Vec<crate::fasteners::Def> {
        if self.fastener_defs.is_empty() {
            crate::fasteners::library()
        } else {
            self.fastener_defs.clone()
        }
    }

    /// Fastener by name (without article number or full).
    pub fn def(&self, name: &str) -> Result<crate::fasteners::Def, String> {
        self.defs()
            .into_iter()
            .find(|d| d.name == name || d.name.split('\r').next() == Some(name))
            .ok_or_else(|| format!("no fastener “{name}” in the catalogue"))
    }

    /// Hardware from the project copies, the global library or the built-in catalogue.
    pub fn hardware_entry(&self, name: &str) -> Result<Hardware, String> {
        let library = hardware_catalog::load();
        let builtin = hardware_catalog::builtin();
        hardware_catalog::find(&self.hardware, name)
            .or_else(|| hardware_catalog::find(&library, name))
            .or_else(|| hardware_catalog::find(&builtin, name))
            .cloned()
            .ok_or_else(|| {
                format!(
                    "no hardware “{name}” in the project or the catalogue: use hardware.use first"
                )
            })
    }

    /// The hinge, runner or handle this cabinet uses, falling back to the built-in entry of its kind.
    pub fn cabinet_hardware(&self, c: &Cabinet, kind: HardwareKind) -> Result<Hardware, String> {
        let chosen = match kind {
            HardwareKind::Hinge => c.hinge.as_deref(),
            HardwareKind::Runner => c.runner.as_deref(),
            HardwareKind::Handle => c.handle_hardware.as_deref(),
        };
        match chosen {
            Some(name) => self.hardware_entry(name),
            None => hardware_catalog::builtin()
                .into_iter()
                .find(|h| h.kind == kind)
                .ok_or_else(|| format!("no built-in {} in the catalogue", kind.as_str())),
        }
    }

    pub fn load(json: &str) -> Result<Self, String> {
        let v: Value = serde_json::from_str(json).map_err(|e| format!("project: {e}"))?;
        let format = v.get("format").and_then(Value::as_str).unwrap_or_default();
        if format == FORMAT_V1
            && v.get("panels")
                .and_then(Value::as_array)
                .is_some_and(|a| !a.is_empty())
        {
            return Err(
                "an old-format project with parts from a Bazis model: import the model again"
                    .into(),
            );
        }
        if format != FORMAT
            && format != FORMAT_BACK_ORIGIN
            && format != FORMAT_BACK_ORIGIN_OLD_NAME
            && format != FORMAT_OLD_NAME
            && format != FORMAT_V1
        {
            return Err(format!("project: unknown format “{format}”"));
        }
        let old_origin = format != FORMAT;
        let mut p: Project = serde_json::from_value(v).map_err(|e| format!("project: {e}"))?;
        // Cabinets used to store the bottom-left-back corner: move the anchor to the front so the
        // body stays where it was.
        if old_origin {
            for c in &mut p.cabinets {
                c.position[2] += c.depth;
            }
        }
        p.format = FORMAT.into();
        p.rename_legacy_fasteners();
        p.normalize_part_ids();
        p.sync_edge_clip();
        let parts = build(&p)?;
        p.prune_part_edits(&parts);
        Ok(p)
    }

    /// Keeps stored free-panel edge `clip` flags in line with their banding material's
    /// “deduct from part” setting (generated parts read it at build time).
    pub fn sync_edge_clip(&mut self) {
        fn walk(objects: &mut [Object], edges: &[EdgeMaterial]) {
            for o in objects {
                match o {
                    Object::Panel(fp) => {
                        for e in &mut fp.edges {
                            let name = crate::panel::material_name(&e.material);
                            if let Some(m) = edges.iter().find(|m| m.name == name) {
                                e.clip = m.deducts();
                            }
                        }
                    }
                    Object::Block(b) => walk(&mut b.children, edges),
                    Object::Furniture(_) => {}
                }
            }
        }
        let edges = self.edges.clone();
        for c in &mut self.cabinets {
            walk(&mut c.parts, &edges);
        }
        walk(&mut self.objects, &edges);
    }

    /// Projects saved before the built-in catalogue was in English name its fasteners in Russian (`lang/bazis.tsv`).
    fn rename_legacy_fasteners(&mut self) {
        let legacy: std::collections::HashMap<&str, String> = crate::fasteners::library()
            .into_iter()
            .filter_map(|d| {
                Some((
                    Some(crate::i18n::bazis(&format!("fastener.{}", d.name)))
                        .filter(|o| !o.is_empty())?,
                    d.name,
                ))
            })
            .collect();
        let rename = |k: &mut String| {
            if let Some(n) = legacy.get(k.as_str()) {
                *k = n.clone();
            }
        };
        self.cabinets
            .iter_mut()
            .filter_map(|c| c.fastener.as_mut())
            .for_each(rename);
        self.corners
            .iter_mut()
            .filter_map(|c| c.fastener.as_mut())
            .for_each(rename);
        self.fasteners.iter_mut().for_each(|f| rename(&mut f.kind));
        // A project that ever ran fastener.def keeps the whole catalogue, built-in names and parts of combined kinds included.
        for d in &mut self.fastener_defs {
            rename(&mut d.name);
            d.items.iter_mut().for_each(|(n, _)| rename(n));
        }
    }

    /// All panels of the object tree, depth-first.
    pub fn panels(&self) -> Vec<&FreePanel> {
        let mut out = Vec::new();
        walk_panels(&self.objects, &mut out);
        out
    }

    /// Free panel with `id` anywhere in the project: the root object tree or inside a cabinet
    /// (hand-drawn panels, doors and drawers hung from the cabinet).
    pub fn panel(&self, id: u32) -> Option<&FreePanel> {
        fn walk(objects: &[Object], id: u32) -> Option<&FreePanel> {
            for o in objects {
                match o {
                    Object::Panel(p) if p.id == id => return Some(p),
                    Object::Block(b) => {
                        if let Some(found) = walk(&b.children, id) {
                            return Some(found);
                        }
                    }
                    _ => {}
                }
            }
            None
        }
        walk(&self.objects, id).or_else(|| self.cabinets.iter().find_map(|c| walk(&c.parts, id)))
    }

    /// Free id: ids are shared by cabinets, corner units, countertops and tree objects.
    pub fn next_id(&self) -> u32 {
        let c = self.cabinets.iter().map(|c| c.id);
        let k = self.corners.iter().map(|c| c.id);
        let t = self.countertops.iter().map(|c| c.id);
        let f = self.fasteners.iter().map(|f| f.id);
        let s = self.sliding.iter().map(|s| s.id);
        // The parts a cabinet holds carry ids of the same space: a new one must not repeat them.
        let p = self
            .cabinets
            .iter()
            .flat_map(|c| c.parts.iter().map(|p| p.id()));
        c.chain(k)
            .chain(t)
            .chain(f)
            .chain(s)
            .chain(p)
            .chain([max_id(&self.objects)])
            .max()
            .unwrap_or(0)
            + 1
    }

    pub fn save(&self) -> String {
        serde_json::to_string_pretty(self).expect("the project serialises")
    }

    /// Gives the part a stable id if it has none. Called before saving a part.
    pub fn ensure_uid(&mut self) {
        if self.uid.is_empty() {
            self.uid = new_uid();
        }
    }

    /// Assigns persistent ids to the template list elements (partitions, shelves, drawer fronts) so a part
    /// key survives inserting or removing another element. Ids are unique within their own template.
    pub fn normalize_part_ids(&mut self) {
        for c in &mut self.cabinets {
            let mut next = 1 + c
                .partition_ids
                .iter()
                .chain(c.drawer_ids.iter())
                .chain(c.shelves.iter().map(|s| &s.id))
                .copied()
                .max()
                .unwrap_or(0);
            sync_ids(&mut c.partition_ids, c.partitions.len(), &mut next);
            c.partitions_from_right.resize(c.partitions.len(), false);
            sync_ids(&mut c.drawer_ids, c.drawers.len(), &mut next);
            for s in &mut c.shelves {
                if s.id == 0 {
                    s.id = next;
                    next += 1;
                }
            }
        }
        for c in &mut self.corners {
            let mut next = 1 + c.shelf_ids.iter().copied().max().unwrap_or(0);
            sync_ids(&mut c.shelf_ids, c.shelves.len(), &mut next);
        }
    }

    /// Whether `a` runs over `b` at their joint: an explicit per-part override wins over the method rule.
    /// `None` — no explicit relation between the pair, so the caller applies the method default.
    pub fn priority_over(&self, a: &str, b: &str) -> Option<bool> {
        let over = self
            .part_edits
            .iter()
            .any(|e| e.key == a && e.priority_over.iter().any(|k| k == b));
        let under = self
            .part_edits
            .iter()
            .any(|e| e.key == b && e.priority_over.iter().any(|k| k == a));
        match (over, under) {
            (true, false) => Some(true),
            (false, true) => Some(false),
            _ => None,
        }
    }

    /// Whether `key` is the virtual front group key (`<cabinet>:front`) of a cabinet that has fronts.
    pub(crate) fn is_front_group_key(&self, key: &str) -> bool {
        let Some((owner, role)) = key.split_once(':') else {
            return false;
        };
        if role != "front" {
            return false;
        }
        let Ok(id) = owner.parse::<u32>() else {
            return false;
        };
        self.cabinets
            .iter()
            .any(|c| c.id == id && (c.doors > 0 || !c.spaces().is_empty()))
    }

    /// The joints of a part in its cabinet: the carcass panels it meets, the back panel (when it is nailed
    /// on the back, not grooved) and the front group (doors and drawer fronts). Each row carries the current
    /// winner, whether it is an explicit override and the method default winner.
    pub fn carcass_joints(&self, part: &str) -> Vec<JointRow> {
        let Some((owner, role)) = part.split_once(':') else {
            return Vec::new();
        };
        let Ok(id) = owner.parse::<u32>() else {
            return Vec::new();
        };
        let Some(c) = self.cabinets.iter().find(|c| c.id == id) else {
            return Vec::new();
        };
        let method = c
            .method
            .as_ref()
            .and_then(|name| self.methods.iter().find(|m| &m.name == name));
        let priority = method.map_or(Priority::Sides, |m| m.priority);
        let carcass = method.map(|m| m.carcass).unwrap_or_default();
        let mount = method.map_or(Mount::Overlay, |m| m.doors.mount);
        let key = |role: &str| format!("{owner}:{role}");
        let front = key("front");
        let has_fronts = c.doors > 0 || !c.spaces().is_empty();
        let overlay_back = carcass.back && c.back.is_some() && c.back_groove.is_none();
        let mut rows = Vec::new();
        let mut push = |a: String, b: String, a_default: bool| {
            let explicit = self.priority_over(&a, &b);
            let a_wins = explicit.unwrap_or(a_default);
            rows.push(JointRow {
                winner: if a_wins { a.clone() } else { b.clone() },
                default_winner: if a_default { a.clone() } else { b.clone() },
                a,
                b,
                explicit: explicit.is_some(),
            });
        };
        let part_is_side = matches!(role, "left-side" | "right-side");
        if part_is_side || matches!(role, "top" | "bottom") {
            let sides_win = priority == Priority::Sides;
            let part_default = if part_is_side { sides_win } else { !sides_win };
            if part_is_side {
                if carcass.top {
                    push(part.to_string(), key("top"), part_default);
                }
                push(part.to_string(), key("bottom"), part_default);
            } else {
                push(part.to_string(), key("left-side"), part_default);
                push(part.to_string(), key("right-side"), part_default);
            }
            // The back panel covers the carcass edges by default; a panel can be made to run over it.
            if overlay_back {
                push(part.to_string(), key("back"), false);
            }
            // Overlay fronts cover the panel edges by default; inset doors already sit inside the panels.
            if has_fronts {
                push(part.to_string(), front, mount == Mount::Inset);
            }
        } else if role == "back" && overlay_back {
            // The back panel runs over the sides, bottom and top by default.
            push(part.to_string(), key("left-side"), true);
            push(part.to_string(), key("right-side"), true);
            if carcass.top {
                push(part.to_string(), key("top"), true);
            }
            push(part.to_string(), key("bottom"), true);
        }
        rows
    }

    /// Drops edits whose part no longer exists, and references to missing parts. The front group key of a
    /// cabinet with fronts and the cabinet's front/back depth directions (`<owner>:front`, `<owner>:back`)
    /// stay while the owning cabinet/corner/countertop still has parts.
    pub fn prune_part_edits(&mut self, parts: &[Part]) {
        use std::collections::BTreeSet;
        let keys: BTreeSet<&str> = parts.iter().map(|p| p.key.as_str()).collect();
        let front_groups: BTreeSet<String> = self
            .cabinets
            .iter()
            .filter(|c| c.doors > 0 || !c.spaces().is_empty())
            .map(|c| format!("{}:front", c.id))
            .collect();
        let owners: BTreeSet<u32> = parts.iter().map(|p| p.owner).collect();
        let is_key = |k: &str| keys.contains(k) || front_groups.contains(k);
        let is_direction = |k: &str| {
            let Some((owner, role)) = k.split_once(':') else {
                return false;
            };
            (role == "front" || role == "back")
                && owner
                    .parse::<u32>()
                    .ok()
                    .is_some_and(|id| owners.contains(&id))
        };
        self.part_edits.retain(|e| is_key(e.key.as_str()));
        for e in &mut self.part_edits {
            e.priority_over.retain(|k| is_key(k.as_str()));
            e.oversize
                .retain(|o| is_key(&o.reference) || is_direction(&o.reference));
        }
        self.part_edits.retain(|e| !e.is_empty());
        let ids: BTreeSet<u32> = parts.iter().filter(|p| p.id != 0).map(|p| p.id).collect();
        self.panel_anchors
            .retain(|a| ids.contains(&a.panel) && keys.contains(a.reference.as_str()));
    }

    /// Drops fasteners whose panels are gone: deleting a part takes its fasteners with it.
    pub fn prune_fasteners(&mut self) {
        fn exists(objects: &[Object], id: u32) -> bool {
            objects.iter().any(|o| match o {
                Object::Block(b) => b.id == id || exists(&b.children, id),
                _ => o.id() == id,
            })
        }
        let objects = &self.objects;
        self.fasteners
            .retain(|f| exists(objects, f.a) && exists(objects, f.b));
    }

    /// Stable content hash, used by projects to notice that a source part changed.
    /// Formatting and field order do not matter, and neither do the library metadata, the
    /// price overrides or the cut history: only the part itself is hashed.
    pub fn content_hash(&self) -> String {
        let mut v = serde_json::to_value(self).unwrap_or(Value::Null);
        if let Some(o) = v.as_object_mut() {
            for k in ["uid", "categories", "tags", "description", "prices", "cut"] {
                o.remove(k);
            }
        }
        format!("{:016x}", fnv1a(v.to_string().as_bytes()))
    }

    pub fn material(&self, name: &str) -> Result<&Material, String> {
        self.materials
            .iter()
            .find(|m| m.name == name)
            .ok_or_else(|| format!("no material “{name}”"))
    }

    fn edge(&self, name: &Option<String>) -> Result<Option<&EdgeMaterial>, String> {
        name.as_ref()
            .map(|n| {
                self.edges
                    .iter()
                    .find(|e| &e.name == n)
                    .ok_or_else(|| format!("no edge banding “{n}”"))
            })
            .transpose()
    }
}

/// A stable id for a part: time, process and a counter, without a random-number dependency.
fn new_uid() -> String {
    use std::sync::atomic::{AtomicU64, Ordering};
    static N: AtomicU64 = AtomicU64::new(0);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    format!(
        "{nanos:032x}-{:x}-{:x}",
        std::process::id(),
        N.fetch_add(1, Ordering::Relaxed)
    )
}

/// FNV-1a 64: a small, stable content hash without a dependency.
fn fnv1a(bytes: &[u8]) -> u64 {
    let mut h = 0xcbf29ce484222325u64;
    for &b in bytes {
        h ^= b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}

/// Name and article number in Bazis format `Name\rArticle`.
/// Material as panels carry it: `Name\rArticle`, or just the name.
pub fn full(name: &str, article: &str) -> String {
    if article.is_empty() {
        name.into()
    } else {
        format!("{name}\r{article}")
    }
}

/// Purpose of a Bazis part by its name — only for coloring on views.
/// shortcut: guessed from the words for front, door and back panel; refine if the model has a marker.
pub fn guess_kind(p: &Panel) -> Kind {
    let name = p.name.to_lowercase();
    // Word stems from Bazis models (`lang/bazis.tsv`): any of the door ones; all of the back panel ones.
    let words = |key| crate::i18n::bazis(key).split(',');
    if words("guess.door").any(|w| name.contains(w)) {
        Kind::Door
    } else if words("guess.back").all(|w| name.contains(w)) && p.thickness <= 6.0 {
        Kind::Back
    } else {
        Kind::Body
    }
}

/// Project from Bazis model parts: boards become tree panels with their exact position, Bazis blocks become blocks.
/// Materials come from those encountered (default sheet size and coefficient). Boards without a position are skipped.
/// `blocks` and `panel_block` are the block structure from [`crate::panel::Extract`].
pub fn import(
    name: &str,
    panels: &[Panel],
    blocks: &[BlockInfo],
    panel_block: &[Option<usize>],
) -> Project {
    let mut p = Project::new(name);
    // (Bazis material, thickness) → project material name. One material in different thicknesses becomes different materials.
    let mut seen: Vec<((&str, f64), String)> = Vec::new();
    // The tree is assembled in child lists: 0 — the root, then blocks in order of appearance.
    let mut kids: Vec<Vec<Object>> = vec![Vec::new()];
    let mut made: Vec<(usize, usize)> = Vec::new();
    let mut next_block = panels.len() as u32 + 1;
    let mut block_ids: Vec<(u32, String)> = vec![(0, String::new())];
    for (i, src) in panels.iter().enumerate() {
        let Some(frame) = src.frame else { continue };
        let (mat_name, article) = src.material.split_once('\r').unwrap_or((&src.material, ""));
        let key = match seen
            .iter()
            .find(|(k, _)| *k == (src.material.as_str(), src.thickness))
        {
            Some((_, name)) => name.clone(),
            None => {
                let taken = p.materials.iter().any(|m| m.name == mat_name);
                let key = if taken {
                    format!("{mat_name} ({})", src.thickness)
                } else {
                    mat_name.to_string()
                };
                p.materials.push(Material {
                    name: key.clone(),
                    article: article.into(),
                    thickness: src.thickness,
                    sheet: default_sheet(),
                    price: 0.0,
                    price_per_sheet: false,
                    weight: 0.0,
                    coef: default_coef(),
                    trim: None,
                    kerf: None,
                    texture: None,
                    texture_size: None,
                    description: String::new(),
                    grain: false,
                    color: None,
                    transparency: 0.0,
                    gloss: 0.0,
                });
                seen.push(((src.material.as_str(), src.thickness), key.clone()));
                key
            }
        };
        // Chain of blocks from the root to the board's block; missing blocks are created on first encounter,
        // so the part order when walking the tree matches the order in the model.
        let mut chain = Vec::new();
        let mut b = panel_block.get(i).copied().flatten();
        while let Some(bi) = b {
            chain.push(bi);
            b = blocks.get(bi).and_then(|x| x.parent);
        }
        let mut parent = 0;
        for &bi in chain.iter().rev() {
            parent = match made.iter().find(|(k, _)| *k == bi) {
                Some(&(_, slot)) => slot,
                None => {
                    let slot = kids.len();
                    kids.push(Vec::new());
                    block_ids.push((
                        next_block,
                        blocks.get(bi).map(|x| x.name.clone()).unwrap_or_default(),
                    ));
                    next_block += 1;
                    kids[parent].push(Object::Block(Block {
                        id: 0,
                        name: String::new(),
                        frame: Frame::IDENTITY,
                        children: Vec::new(),
                    }));
                    made.push((bi, slot));
                    // Store the slot number in the placeholder id; the name and children are filled in during assembly.
                    if let Some(Object::Block(stub)) = kids[parent].last_mut() {
                        stub.id = slot as u32;
                    }
                    slot
                }
            };
        }
        kids[parent].push(Object::Panel(FreePanel {
            id: i as u32 + 1,
            name: src.name.clone(),
            pos: src.pos.clone(),
            designation: src.designation.clone(),
            material: key,
            segs: src.segs.clone(),
            texture: src.texture,
            edges: src.edges.clone(),
            holes: src.holes.clone(),
            grooves: src.grooves.clone(),
            kind: guess_kind(src),
            null: false,
            frame,
        }));
    }
    fn assemble(slot: usize, kids: &mut Vec<Vec<Object>>, ids: &[(u32, String)]) -> Vec<Object> {
        let list = std::mem::take(&mut kids[slot]);
        list.into_iter()
            .map(|o| match o {
                Object::Block(stub) => {
                    let s = stub.id as usize;
                    let (id, name) = ids[s].clone();
                    Object::Block(Block {
                        id,
                        name,
                        frame: Frame::IDENTITY,
                        children: assemble(s, kids, ids),
                    })
                }
                panel => panel,
            })
            .collect()
    }
    p.objects = assemble(0, &mut kids, &block_ids);
    p
}

/// Part purpose — for display.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Default)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    #[default]
    Body,
    Back,
    Door,
    /// Drawer front.
    Drawer,
    /// Sliding-door leaf.
    Sliding,
}

/// Product part: a board for reports (positioned by `panel.frame`) and its bounding box in project coordinates.
#[derive(Clone, Debug, PartialEq)]
pub struct Part {
    /// Top-level object id: cabinet, corner unit, countertop or tree object.
    pub owner: u32,
    /// Object tree panel id; 0 — a template part (cabinet etc.) or a Bazis model part.
    pub id: u32,
    /// Stable identity of the part: `<owner>:<role>` for template parts, `tree:<id>` for tree panels.
    /// Survives rebuilds and list inserts, so a per-part edit keeps pointing at the same board.
    pub key: String,
    pub kind: Kind,
    pub panel: Panel,
    /// Bounding box min corner, mm.
    pub origin: [f64; 3],
    /// Bounding box size along X, Y, Z, mm.
    pub size: [f64; 3],
}

impl Part {
    /// Positioned part: the bounding box is computed from the position, contour and thickness.
    pub(crate) fn new(owner: u32, kind: Kind, panel: Panel) -> Result<Part, String> {
        let (lo, hi) = panel
            .bounds()
            .ok_or_else(|| format!("part “{}” has no position", panel.name))?;
        Ok(Part {
            owner,
            id: 0,
            key: String::new(),
            kind,
            panel,
            origin: lo,
            size: std::array::from_fn(|k| hi[k] - lo[k]),
        })
    }

    /// A null panel has no board: zero thickness, no material; it remains an opening boundary.
    pub fn is_null(&self) -> bool {
        self.panel.thickness <= 0.0
    }

    /// Sets the stable key of a generated part.
    pub(crate) fn with_key(mut self, key: String) -> Self {
        self.key = key;
        self
    }

    /// Recomputes the bounding box from the panel frame; used after moving or rotating a part.
    pub(crate) fn reposition(&mut self) {
        if let Some((lo, hi)) = self.panel.bounds() {
            self.origin = lo;
            self.size = std::array::from_fn(|k| hi[k] - lo[k]);
        }
    }

    /// Generator part given by a bounding box: the plane is determined by the axis along which the thickness runs.
    /// Front — contour X→X, Y→Y, thickness towards the viewer; horizontal — X→X, Y→+Z (front edge is the contour
    /// top), thickness down; vertical — X→+Z (front edge is the right one), Y→Y, thickness to the left.
    fn placed(
        owner: u32,
        kind: Kind,
        mut panel: Panel,
        origin: [f64; 3],
        size: [f64; 3],
    ) -> Result<Part, String> {
        panel.frame = Some(place(&panel, origin, size)?);
        let part = Part::new(owner, kind, panel)?;
        let same = (0..3).all(|k| {
            (part.origin[k] - origin[k]).abs() < 1e-6 && (part.size[k] - size[k]).abs() < 1e-6
        });
        if !same {
            return Err(format!(
                "part “{}”: the position does not match the box {origin:?} {size:?}",
                part.panel.name
            ));
        }
        Ok(part)
    }
}

/// Panel position from its bounding box in the project (see [`Part::placed`]).
fn place(panel: &Panel, o: [f64; 3], size: [f64; 3]) -> Result<Frame, String> {
    let eq = |a: f64, b: f64| (a - b).abs() < 1e-9;
    let (t, (sx, sy)) = (panel.thickness, panel.size);
    let (x, y, z) = ([1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]);
    if eq(size[2], t) && eq(size[0], sx) && eq(size[1], sy) {
        Ok(Frame::new(o, x, y))
    } else if eq(size[1], t) && eq(size[0], sx) && eq(size[2], sy) {
        Ok(Frame::new([o[0], o[1] + t, o[2]], x, z))
    } else if eq(size[0], t) && eq(size[2], sx) && eq(size[1], sy) {
        Ok(Frame::new([o[0] + t, o[1], o[2]], z, y))
    } else {
        Err(format!(
            "part “{}” {sx}×{sy}×{t} does not fit the box {size:?}",
            panel.name
        ))
    }
}

/// Plane of a new panel.
#[derive(Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Plane {
    /// Front: in the XY plane (width × height).
    Front,
    /// Horizontal: in the XZ plane (width × depth).
    Horizontal,
    /// Vertical (profile): in the ZY plane (depth × height).
    Vertical,
}

/// Sides of a rectangular contour: bottom, left, top, right — in segment order, as in Bazis.
const BOTTOM: usize = 0;
const LEFT: usize = 1;
const TOP: usize = 2;
const RIGHT: usize = 3;

/// Persistent ids for a template list, falling back to ordinals when they were never assigned.
/// Keeps `build` total for a project that has not been normalised yet.
fn element_ids(ids: &[u32], len: usize) -> Vec<u32> {
    if ids.len() == len {
        ids.to_vec()
    } else {
        (1..=len as u32).collect()
    }
}

/// A persistent id, or the ordinal when the element has none yet.
fn uid_or(id: u32, ordinal: usize) -> u32 {
    if id != 0 { id } else { ordinal as u32 + 1 }
}

fn rect(
    name: &str,
    mat: &Material,
    sx: f64,
    sy: f64,
    texture: Texture,
    edged: &[usize],
    edge: Option<&EdgeMaterial>,
) -> Panel {
    poly(
        name,
        mat,
        &[[sx, 0.0], [0.0, 0.0], [0.0, sy], [sx, sy]],
        texture,
        edged,
        edge,
    )
}

/// Board with a polygonal contour: segment i runs from vertex i to i+1. Bounding box from (0, 0).
fn poly(
    name: &str,
    mat: &Material,
    pts: &[[f64; 2]],
    texture: Texture,
    edged: &[usize],
    edge: Option<&EdgeMaterial>,
) -> Panel {
    let segs: Vec<Seg> = (0..pts.len())
        .map(|i| Seg::Line {
            a: pts[i],
            b: pts[(i + 1) % pts.len()],
        })
        .collect();
    let size = pts.iter().fold((0.0, 0.0), |s: (f64, f64), p| {
        (s.0.max(p[0]), s.1.max(p[1]))
    });
    let edges = edge
        .map(|e| {
            edged
                .iter()
                .map(|&segment| Edge {
                    material: full(&e.name, &e.article),
                    thickness: e.thickness,
                    width: e.width,
                    allowance: 0.0,
                    // Blank deduction follows the banding definition (deduct from part).
                    clip: e.deducts(),
                    segment,
                })
                .collect()
        })
        .unwrap_or_default();
    Panel {
        // Template part names are made in the current language (they show in lists, maps and drawings).
        name: crate::i18n::t(name),
        pos: String::new(),
        designation: String::new(),
        material: full(&mat.name, &mat.article),
        thickness: mat.thickness,
        segs,
        size,
        texture,
        edges,
        frame: None,
        holes: Vec::new(),
        grooves: Vec::new(),
    }
}

/// Keeps an id vector the same length as its values, filling missing or repeated ids from `next`.
fn sync_ids(ids: &mut Vec<u32>, len: usize, next: &mut u32) {
    ids.truncate(len);
    let mut seen = std::collections::BTreeSet::new();
    for i in 0..len {
        let cur = ids.get(i).copied().unwrap_or(0);
        if cur == 0 || !seen.insert(cur) {
            let id = *next;
            *next += 1;
            if i < ids.len() {
                ids[i] = id;
            } else {
                ids.push(id);
            }
        }
    }
}

/// Rejects contradictory priority overrides: a cycle leaves the joint order undefined.
fn check_priority_cycles(edits: &[PartEdit]) -> Result<(), String> {
    use std::collections::BTreeMap;
    #[derive(Clone, Copy, PartialEq)]
    enum Mark {
        Open,
        Done,
    }
    fn visit<'a>(
        node: &'a str,
        graph: &BTreeMap<&'a str, Vec<&'a str>>,
        marks: &mut BTreeMap<&'a str, Mark>,
        path: &mut Vec<&'a str>,
    ) -> Result<(), String> {
        match marks.get(node) {
            Some(Mark::Done) => return Ok(()),
            Some(Mark::Open) => {
                let at = path.iter().position(|n| *n == node).unwrap_or(0);
                let mut chain: Vec<&str> = path[at..].to_vec();
                chain.push(node);
                return Err(format!("priority cycle: {}", chain.join(" → ")));
            }
            None => {}
        }
        marks.insert(node, Mark::Open);
        path.push(node);
        if let Some(next) = graph.get(node) {
            for &n in next {
                visit(n, graph, marks, path)?;
            }
        }
        path.pop();
        marks.insert(node, Mark::Done);
        Ok(())
    }
    let mut graph: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    for e in edits {
        graph
            .entry(e.key.as_str())
            .or_default()
            .extend(e.priority_over.iter().map(String::as_str));
    }
    let mut marks = BTreeMap::new();
    let mut path = Vec::new();
    for &node in graph.keys() {
        visit(node, &graph, &mut marks, &mut path)?;
    }
    Ok(())
}

/// Applies the per-part overrides in order: translation, material (with its thickness), then edge banding.
fn apply_part_edits(parts: &mut [Part], p: &Project, edits: &[PartEdit]) -> Result<(), String> {
    for edit in edits {
        let Some(i) = parts.iter().position(|part| part.key == edit.key) else {
            continue;
        };
        if edit.offset.iter().any(|d| *d != 0.0) {
            let Some(frame) = parts[i].panel.frame.as_mut() else {
                return Err(format!("part “{}” has no position", edit.key));
            };
            for (k, d) in edit.offset.iter().enumerate() {
                frame.origin[k] += d;
            }
            parts[i].reposition();
        }
        if let Some(name) = &edit.material {
            let m = p.material(name)?;
            let mut panel = parts[i].panel.clone();
            panel.material = full(&m.name, &m.article);
            if (panel.thickness - m.thickness).abs() > 1e-9 {
                panel.thickness = m.thickness;
                let axis = (0..3)
                    .find(|&k| panel.frame.is_some_and(|f| f.z[k].abs() > 0.5))
                    .ok_or_else(|| {
                        format!("part “{}” is not aligned with the project axes", edit.key)
                    })?;
                let mut size = parts[i].size;
                size[axis] = m.thickness;
                let mut part =
                    Part::placed(parts[i].owner, parts[i].kind, panel, parts[i].origin, size)
                        .map_err(|e| format!("material of “{}”: {e}", edit.key))?;
                part.id = parts[i].id;
                part.key = parts[i].key.clone();
                parts[i] = part;
            } else {
                parts[i].panel = panel;
            }
        }
        if let Some(set) = &edit.edges {
            let e = p
                .edges
                .iter()
                .find(|e| e.name == set.material)
                .ok_or_else(|| format!("no edge banding “{}”", set.material))?;
            if !(0.0..=50.0).contains(&set.allowance) {
                return Err(format!("edge allowance {} mm outside 0…50", set.allowance));
            }
            if let Some(&bad) = set
                .segments
                .iter()
                .find(|&&s| s >= parts[i].panel.segs.len())
            {
                return Err(format!(
                    "part “{}” has {} edges, there is no edge {bad}",
                    edit.key,
                    parts[i].panel.segs.len()
                ));
            }
            parts[i].panel.edges = set
                .segments
                .iter()
                .map(|&segment| Edge {
                    material: full(&e.name, &e.article),
                    thickness: e.thickness,
                    width: e.width,
                    allowance: set.allowance,
                    clip: set.clip.unwrap_or_else(|| e.deducts()),
                    segment,
                })
                .collect();
        }
    }
    Ok(())
}

/// Applies the signed oversizes: the edge of the part that faces the reference moves by `delta` mm, the
/// opposite edge stays. An oversize changes the part in its own plane, never across its thickness.
/// The reference `<owner>:front` or `<owner>:back` of the part's own owner moves the front or back edge
/// along Z directly, even when the cabinet has no front or back panel.
fn apply_oversizes(parts: &mut [Part], edits: &[PartEdit]) -> Result<(), String> {
    for edit in edits {
        for o in &edit.oversize {
            if o.delta == 0.0 {
                continue;
            }
            let Some(i) = parts.iter().position(|p| p.key == edit.key) else {
                continue;
            };
            if o.reference == edit.key {
                return Err(format!("part “{}” is its own oversize reference", edit.key));
            }
            let (po, ps) = (parts[i].origin, parts[i].size);
            let center =
                |o: [f64; 3], s: [f64; 3]| std::array::from_fn::<f64, 3, _>(|k| o[k] + s[k] / 2.0);
            let frame = parts[i]
                .panel
                .frame
                .ok_or_else(|| format!("part “{}” has no position", edit.key))?;
            // The two axes of the panel plane; the third one is the thickness, which an oversize never changes.
            let axes: Vec<usize> = (0..3)
                .filter(|&k| {
                    (frame.x[k].abs() - 1.0).abs() < 1e-9 || (frame.y[k].abs() - 1.0).abs() < 1e-9
                })
                .collect();
            if axes.len() != 2 {
                return Err(format!(
                    "part “{}” is not aligned with the project axes",
                    edit.key
                ));
            }
            let direction = match o.reference.split_once(':') {
                Some((owner, role))
                    if owner.parse::<u32>().ok() == Some(parts[i].owner)
                        && (role == "front" || role == "back") =>
                {
                    Some(role == "front")
                }
                _ => None,
            };
            let (axis, ahead) = if let Some(front) = direction {
                if !axes.contains(&2) {
                    return Err(format!(
                        "oversize: “{}” has no front or back edge (it is a front panel)",
                        edit.key
                    ));
                }
                if let Some(ax) = o.axis
                    && ax != 2
                {
                    return Err(format!(
                        "oversize: “{}” has no edge along axis {ax} towards “{}”",
                        edit.key, o.reference
                    ));
                }
                (2, front)
            } else {
                let Some(j) = parts.iter().position(|p| p.key == o.reference) else {
                    continue;
                };
                if i == j {
                    return Err(format!("part “{}” is its own oversize reference", edit.key));
                }
                let (ro, rs) = (parts[j].origin, parts[j].size);
                let (pc, rc) = (center(po, ps), center(ro, rs));
                let axis = match o.axis {
                    Some(ax) if axes.contains(&ax) => ax,
                    Some(ax) => {
                        return Err(format!(
                            "oversize: “{}” has no edge along axis {ax} towards “{}”",
                            edit.key, o.reference
                        ));
                    }
                    None => axes
                        .into_iter()
                        .max_by(|&a, &b| (rc[a] - pc[a]).abs().total_cmp(&(rc[b] - pc[b]).abs()))
                        .expect("two axes"),
                };
                if (rc[axis] - pc[axis]).abs() < 1e-9 {
                    return Err(format!(
                        "oversize: “{}” is not beside “{}”",
                        o.reference, edit.key
                    ));
                }
                (axis, rc[axis] > pc[axis])
            };
            let mut origin = po;
            let mut size = ps;
            size[axis] += o.delta;
            // The edge facing the reference moves; the opposite one stays.
            if !ahead {
                origin[axis] -= o.delta;
            }
            if size[axis] <= 0.0 {
                return Err(format!(
                    "oversize {} mm leaves “{}” with no size",
                    o.delta, edit.key
                ));
            }
            let local = if frame.x[axis].abs() > 0.5 { 0 } else { 1 };
            let mut ls = parts[i].panel.size;
            if local == 0 {
                ls.0 = size[axis];
            } else {
                ls.1 = size[axis];
            }
            let segs = shape::resize(&parts[i].panel.segs, [ls.0, ls.1])
                .map_err(|e| format!("oversize of “{}”: {e}", edit.key))?;
            let mut panel = parts[i].panel.clone();
            panel.segs = segs;
            panel.size = ls;
            let mut part = Part::placed(parts[i].owner, parts[i].kind, panel, origin, size)?;
            part.id = parts[i].id;
            part.key = parts[i].key.clone();
            parts[i] = part;
        }
    }
    Ok(())
}

/// Turns generated parts marked null into zero-thickness, material-less lines at their minimum
/// face: the part stays in the build as an opening boundary without a board.
fn apply_null_edits(parts: &mut [Part], edits: &[PartEdit]) -> Result<(), String> {
    for edit in edits.iter().filter(|e| e.null) {
        let Some(i) = parts.iter().position(|part| part.key == edit.key) else {
            continue;
        };
        let mut panel = parts[i].panel.clone();
        panel.material.clear();
        panel.thickness = 0.0;
        panel.edges.clear();
        panel.holes.clear();
        panel.grooves.clear();
        let axis = (0..3)
            .find(|&k| panel.frame.is_some_and(|f| f.z[k].abs() > 0.5))
            .ok_or_else(|| {
                format!(
                    "null panel of “{}”: the part is not aligned with the project axes",
                    edit.key
                )
            })?;
        let mut size = parts[i].size;
        size[axis] = 0.0;
        let origin = parts[i].origin;
        let mut part = Part::placed(parts[i].owner, parts[i].kind, panel, origin, size)
            .map_err(|e| format!("null panel of “{}”: {e}", edit.key))?;
        part.id = parts[i].id;
        part.key = parts[i].key.clone();
        parts[i] = part;
    }
    Ok(())
}

/// Applies edge anchors: each anchored panel edge follows the referenced part edge plus its offset.
/// Free panels with both edges of an axis anchored resize; one anchored edge moves the panel keeping
/// its size. Iterates so an anchor can reference another anchored panel.
fn apply_panel_anchors(parts: &mut [Part], anchors: &[PanelAnchor]) -> Result<(), String> {
    if anchors.is_empty() {
        return Ok(());
    }
    let panels: std::collections::BTreeSet<u32> = anchors.iter().map(|a| a.panel).collect();
    for _ in 0..anchors.len() + 2 {
        let mut changed = false;
        for &panel in &panels {
            let Some(i) = parts.iter().position(|p| p.id == panel && p.id != 0) else {
                continue;
            };
            let (mut lo, mut hi) = ([None; 3], [None; 3]);
            for a in anchors.iter().filter(|a| a.panel == panel) {
                if a.axis > 2 {
                    return Err(format!("panel anchor axis {} is not x, y or z", a.axis));
                }
                let Some(j) = parts.iter().position(|p| p.key == a.reference) else {
                    continue;
                };
                if j == i {
                    continue;
                }
                let size = parts[j].size[a.axis];
                let base = if a.reference_edge {
                    parts[j].origin[a.axis] + size
                } else {
                    parts[j].origin[a.axis]
                };
                let val = match a.percent {
                    Some(pct) => {
                        let direction = if a.reference_edge { -1.0 } else { 1.0 };
                        base + direction * pct / 100.0 * size
                    }
                    None => base + a.offset,
                };
                if a.edge {
                    hi[a.axis] = Some(val);
                } else {
                    lo[a.axis] = Some(val);
                }
            }
            let (po, ps) = (parts[i].origin, parts[i].size);
            let (mut origin, mut size) = (po, ps);
            for axis in 0..3 {
                match (lo[axis], hi[axis]) {
                    (Some(a), Some(b)) => {
                        if b - a <= 1e-6 {
                            return Err(format!(
                                "panel anchor leaves “{}” with no size along axis {axis}",
                                parts[i].panel.name
                            ));
                        }
                        origin[axis] = a;
                        size[axis] = b - a;
                    }
                    (Some(a), None) => origin[axis] = a,
                    (None, Some(b)) => origin[axis] = b - ps[axis],
                    (None, None) => {}
                }
            }
            if origin == po && size == ps {
                continue;
            }
            let Some(frame) = parts[i].panel.frame else {
                continue;
            };
            let mut panel = parts[i].panel.clone();
            let mut ls = panel.size;
            let mut resized = false;
            for axis in 0..3 {
                if (size[axis] - ps[axis]).abs() > 1e-9 {
                    if frame.x[axis].abs() > 0.5 {
                        ls.0 = size[axis];
                        resized = true;
                    } else if frame.y[axis].abs() > 0.5 {
                        ls.1 = size[axis];
                        resized = true;
                    }
                }
            }
            if resized && (ls.0 - panel.size.0).abs() + (ls.1 - panel.size.1).abs() > 1e-9 {
                panel.segs = shape::resize(&panel.segs, [ls.0, ls.1])
                    .map_err(|e| format!("panel anchor of “{}”: {e}", panel.name))?;
                panel.size = ls;
            }
            let mut part = Part::placed(parts[i].owner, parts[i].kind, panel, origin, size)?;
            part.id = parts[i].id;
            part.key = parts[i].key.clone();
            parts[i] = part;
            changed = true;
        }
        if !changed {
            break;
        }
    }
    Ok(())
}

/// Builds the parts of all cabinets. Error if the parameters don't yield a valid product.
pub fn build(p: &Project) -> Result<Vec<Part>, String> {
    check_priority_cycles(&p.part_edits)?;
    let mut parts = Vec::new();
    for c in &p.cabinets {
        cabinet(p, c, &mut parts).map_err(|e| format!("cabinet {} “{}”: {e}", c.id, c.name))?;
    }
    for c in &p.corners {
        corner(p, c, &mut parts).map_err(|e| format!("corner unit {} “{}”: {e}", c.id, c.name))?;
    }
    for o in &p.objects {
        objects(
            p,
            o.id(),
            std::slice::from_ref(o),
            &Frame::IDENTITY,
            &mut parts,
        )?;
    }
    for ct in &p.countertops {
        countertop(p, ct, &mut parts)
            .map_err(|e| format!("countertop {} “{}”: {e}", ct.id, ct.name))?;
    }
    for s in &p.sliding {
        sliding::build(p, s, &mut parts)
            .map_err(|e| format!("sliding doors {} “{}”: {e}", s.id, s.name))?;
    }
    apply_part_edits(&mut parts, p, &p.part_edits)?;
    apply_oversizes(&mut parts, &p.part_edits)?;
    apply_null_edits(&mut parts, &p.part_edits)?;
    apply_panel_anchors(&mut parts, &p.panel_anchors)?;
    drill(p, &mut parts)?;
    // Item numbers follow the part order in the project; imported parts keep their own.
    for (i, part) in parts.iter_mut().enumerate() {
        if part.panel.pos.is_empty() {
            part.panel.pos = (i + 1).to_string();
        }
    }
    Ok(parts)
}

/// Fastener points and joints: (fastener name, joint, points). For templates — by their fasteners parameter,
/// for tree panels — by the `fasteners` instances. A joint that no longer exists is skipped (analysis will report it).
pub fn fastener_joints(
    p: &Project,
    parts: &[Part],
) -> Result<Vec<(crate::fasteners::Def, crate::fasteners::Joint, Vec<f64>)>, String> {
    use crate::fasteners::{joints, positions};
    let mut out = Vec::new();
    let templates = p
        .cabinets
        .iter()
        .map(|c| (c.id, &c.fastener))
        .chain(p.corners.iter().map(|c| (c.id, &c.fastener)));
    for (owner, fastener) in templates {
        let Some(name) = fastener else { continue };
        let main = p.def(name)?;
        let shelf = p.def("Shelf support 5").ok();
        // Drawer boxes, back panels and fronts get no cabinet fasteners.
        let ids: Vec<usize> = (0..parts.len())
            .filter(|&i| {
                parts[i].owner == owner
                    && parts[i].kind == Kind::Body
                    && !parts[i]
                        .panel
                        .name
                        .to_lowercase()
                        .contains(&crate::i18n::t("drawer"))
            })
            .collect();
        for j in joints(parts, &ids) {
            let def = match (
                &shelf,
                parts[j.b]
                    .panel
                    .name
                    .to_lowercase()
                    .contains(&crate::i18n::t("Shelf").to_lowercase()),
            ) {
                (Some(s), true) => s.clone(),
                _ => main.clone(),
            };
            let at = positions(&def, j.length);
            out.push((def, j, at));
        }
    }
    for f in &p.fasteners {
        let def = p.def(&f.kind)?;
        let find = |id: u32| parts.iter().position(|q| q.id == id);
        let (Some(a), Some(b)) = (find(f.a), find(f.b)) else {
            continue;
        };
        let Some(mut j) =
            crate::fasteners::joint(parts, a, b).or_else(|| crate::fasteners::joint(parts, b, a))
        else {
            continue;
        };
        if f.outside {
            j.inward = -j.inward;
        }
        let at = f
            .positions
            .clone()
            .unwrap_or_else(|| positions(&def, j.length));
        out.push((def, j, at));
    }
    Ok(out)
}

/// Drilling: fastener holes go into the parts. A hole outside the part is an error with an explanation.
/// Then holes of hardware models are drilled into the panels the model touches.
fn drill(p: &Project, parts: &mut [Part]) -> Result<(), String> {
    for (def, j, at) in fastener_joints(p, parts)? {
        for s in at {
            for (i, h) in crate::fasteners::holes(&def, parts, &j, s)? {
                // A spare shelf-support hole can fall on one already drilled (shelves a multiple of 32 mm apart).
                let same = |o: &crate::panel::Hole| {
                    (0..3).all(|k| {
                        (o.pos[k] - h.pos[k]).abs() < 1e-6 && (o.dir[k] - h.dir[k]).abs() < 1e-9
                    }) && o.diameter == h.diameter
                };
                match parts[i].panel.holes.iter_mut().find(|o| same(o)) {
                    Some(o) => o.depth = o.depth.max(h.depth),
                    None => parts[i].panel.holes.push(h),
                }
            }
        }
    }
    furniture_drill(p, parts);
    Ok(())
}

/// Tree hardware in project coordinates.
pub fn furniture(p: &Project) -> Vec<(Furniture, Frame)> {
    fn walk(list: &[Object], parent: &Frame, out: &mut Vec<(Furniture, Frame)>) {
        for o in list {
            match o {
                Object::Furniture(f) => out.push((f.clone(), parent.then(&f.frame))),
                Object::Block(b) => walk(&b.children, &parent.then(&b.frame), out),
                Object::Panel(_) => {}
            }
        }
    }
    let mut out = Vec::new();
    walk(&p.objects, &Frame::IDENTITY, &mut out);
    out.extend(
        p.cabinets
            .iter()
            .filter(|c| c.legs && c.plinth > 0.0)
            .flat_map(legs),
    );
    // The mount against the wall or ceiling and the handles on the fronts.
    out.extend(p.cabinets.iter().flat_map(mount::views));
    out.extend(p.cabinets.iter().flat_map(|c| fronts::handles(p, c)));
    out.extend(p.corners.iter().flat_map(|c| fronts::corner_handles(p, c)));
    out.extend(p.cabinets.iter().flat_map(|c| fronts::fittings(p, c)));
    out.extend(sliding::models(p));
    out
}

/// A leg `h` mm tall for the 3D view, in its own axes (Y up from the floor): a ⌀60×20 mounting plate under the
/// bottom, a ⌀32 post and a ⌀50×15 foot on the floor.
pub fn leg_mesh(h: f64) -> Vec<crate::panel::Tri> {
    const N: usize = 16;
    let (foot, plate) = (15.0f64.min(h / 3.0), 20.0f64.min(h / 3.0));
    let mut out = Vec::new();
    for (r, y0, y1) in [
        (25.0, 0.0, foot),
        (16.0, foot, h - plate),
        (30.0, h - plate, h),
    ] {
        let at = |k: usize, y: f64| {
            let t = std::f64::consts::TAU * k as f64 / N as f64;
            [(r * t.cos()) as f32, y as f32, (r * t.sin()) as f32]
        };
        let (c0, c1) = ([0.0, y0 as f32, 0.0], [0.0, y1 as f32, 0.0]);
        for k in 0..N {
            // Counter-clockwise seen from outside: normals point out.
            out.extend([
                [at(k, y0), at(k, y1), at(k + 1, y1)],
                [at(k, y0), at(k + 1, y1), at(k + 1, y0)],
                [c0, at(k, y0), at(k + 1, y0)],
                [c1, at(k + 1, y1), at(k, y1)],
            ]);
        }
    }
    out
}

/// Adjustable legs under a cabinet's bottom, 50 mm in from its edges (a quarter of a small cabinet): 4, or 6 on
/// cabinets wider than 1000 mm. They carry the cabinet's id: picking one picks the cabinet, moving it moves the cabinet.
fn legs(c: &Cabinet) -> Vec<(Furniture, Frame)> {
    const R: f64 = 30.0;
    let (ix, iz) = ((c.width / 4.0).min(50.0), (c.depth / 4.0).min(50.0));
    let xs = if c.width > 1000.0 {
        vec![ix, c.width / 2.0, c.width - ix]
    } else {
        vec![ix, c.width - ix]
    };
    let o = c.back_origin();
    xs.iter()
        .flat_map(|&x| [iz, c.depth - iz].map(|z| (x, z)))
        .map(|(x, z)| {
            let leg = Furniture {
                id: c.id,
                name: crate::i18n::t(format!("Adjustable leg {:.0} mm", c.plinth)),
                kind: crate::i18n::bazis("library.leg").into(),
                source: String::new(),
                frame: Frame::IDENTITY,
                holes: Vec::new(),
                lo: [-R, 0.0, -R],
                hi: [R, c.plinth, R],
            };
            (
                leg,
                Frame {
                    origin: [o[0] + x, o[1], o[2] + z],
                    ..Frame::IDENTITY
                },
            )
        })
        .collect()
}

/// Drills hardware holes into parts; returns the number of holes that found no panel (per hardware item).
fn furniture_drill(p: &Project, parts: &mut [Part]) -> Vec<(String, usize)> {
    let mut panels: Vec<Panel> = parts
        .iter()
        .map(|q| Panel {
            holes: Vec::new(),
            ..q.panel.clone()
        })
        .collect();
    let mut lost = Vec::new();
    for (f, fr) in furniture(p) {
        let world: Vec<crate::panel::WorldHole> = f
            .holes
            .iter()
            .map(|h| crate::panel::WorldHole {
                pos: fr.apply(h.pos),
                dir: fr.dir(h.dir),
                ..*h
            })
            .collect();
        let n = crate::panel::assign(&mut panels, &world);
        if n > 0 {
            lost.push((f.name.clone(), n));
        }
    }
    for (part, panel) in parts.iter_mut().zip(panels) {
        part.panel.holes.extend(panel.holes);
    }
    lost
}

/// Hardware holes that hit no panel: (hardware, count) — for model analysis.
pub fn furniture_lost_holes(p: &Project) -> Vec<(String, usize)> {
    let Ok(mut parts) = build(p) else {
        return Vec::new();
    };
    parts.iter_mut().for_each(|q| q.panel.holes.clear());
    furniture_drill(p, &mut parts)
}

/// Fasteners for the estimate: (name, count).
pub fn hardware(p: &Project) -> Result<Vec<(String, usize)>, String> {
    let parts = build(p)?;
    let mut out: Vec<(String, usize)> = Vec::new();
    let fasteners = fastener_joints(p, &parts)?
        .into_iter()
        .flat_map(|(def, _, at)| {
            let per: Vec<(String, usize)> = if def.items.is_empty() {
                vec![(def.name, 1)]
            } else {
                def.items
            };
            per.into_iter().map(move |(name, k)| (name, k * at.len()))
        });
    let mounts = p.cabinets.iter().flat_map(mount::hardware);
    // The mounting views are the same hardware as `mount::hardware` counts: they stay out of the estimate.
    let items = fasteners
        .chain(
            furniture(p)
                .into_iter()
                .filter(|(f, _)| f.kind != mount::VIEW_KIND)
                .map(|(f, _)| (f.name, 1)),
        )
        .chain(mounts);
    for (name, n) in items {
        match out.iter_mut().find(|(k, _)| *k == name) {
            Some(r) => r.1 += n,
            None => out.push((name, n)),
        }
    }
    out.sort();
    Ok(out)
}

/// Fasteners whose joint is gone (panels moved apart or deleted): instance ids and the reason.
pub fn hanging_fasteners(p: &Project) -> Vec<(u32, String)> {
    let Ok(parts) = build(p) else {
        return Vec::new();
    };
    p.fasteners
        .iter()
        .filter_map(|f| {
            let find = |id: u32| parts.iter().position(|q| q.id == id);
            match (find(f.a), find(f.b)) {
                (Some(a), Some(b))
                    if crate::fasteners::joint(&parts, a, b)
                        .or_else(|| crate::fasteners::joint(&parts, b, a))
                        .is_some() =>
                {
                    None
                }
                (Some(_), Some(_)) => Some((
                    f.id,
                    format!(
                        "“{}” {}: panels {} and {} no longer join",
                        f.kind, f.id, f.a, f.b
                    ),
                )),
                _ => Some((
                    f.id,
                    format!("“{}” {}: no panel {} or {}", f.kind, f.id, f.a, f.b),
                )),
            }
        })
        .collect()
}

/// Subtree panels in project coordinates.
fn objects(
    p: &Project,
    owner: u32,
    list: &[Object],
    parent: &Frame,
    out: &mut Vec<Part>,
) -> Result<(), String> {
    for o in list {
        match o {
            Object::Block(b) => {
                b.frame
                    .check()
                    .map_err(|e| format!("block {} “{}”: {e}", b.id, b.name))?;
                objects(p, owner, &b.children, &parent.then(&b.frame), out)?;
            }
            // Hardware yields no parts; its holes are drilled by `drill`.
            Object::Furniture(f) => f
                .frame
                .check()
                .map_err(|e| format!("hardware {} “{}”: {e}", f.id, f.name))?,
            Object::Panel(fp) => {
                let err = |e: String| format!("part {} “{}”: {e}", fp.id, fp.name);
                fp.frame.check().map_err(err)?;
                let (lo, hi) =
                    crate::contour::bounds(&fp.segs).ok_or_else(|| err("empty contour".into()))?;
                if lo[0].abs() > 1e-6 || lo[1].abs() > 1e-6 {
                    return Err(err(format!(
                        "the contour box must start at (0, 0), it starts at {lo:?}"
                    )));
                }
                let material = if fp.null {
                    None
                } else {
                    Some(p.material(&fp.material).map_err(err)?)
                };
                let mut frame = fp.frame;
                if fp.null {
                    // Put the zero-thickness line at the minimum face of the board it replaces.
                    let old_t = p.material(&fp.material).map_or(0.0, |m| m.thickness);
                    let k = (0..3)
                        .max_by(|&a, &b| frame.z[a].abs().total_cmp(&frame.z[b].abs()))
                        .unwrap_or(2);
                    if frame.z[k] < -0.5 {
                        for i in 0..3 {
                            frame.origin[i] += frame.z[i] * old_t;
                        }
                    }
                }
                let panel = Panel {
                    name: fp.name.clone(),
                    pos: fp.pos.clone(),
                    designation: fp.designation.clone(),
                    material: material.map_or_else(String::new, |m| full(&m.name, &m.article)),
                    thickness: material.map_or(0.0, |m| m.thickness),
                    segs: fp.segs.clone(),
                    size: (hi[0], hi[1]),
                    texture: fp.texture,
                    edges: if fp.null {
                        Vec::new()
                    } else {
                        fp.edges.clone()
                    },
                    frame: Some(parent.then(&frame)),
                    holes: if fp.null {
                        Vec::new()
                    } else {
                        fp.holes.clone()
                    },
                    grooves: if fp.null {
                        Vec::new()
                    } else {
                        fp.grooves.clone()
                    },
                };
                out.push(Part {
                    id: fp.id,
                    key: format!("tree:{}", fp.id),
                    ..Part::new(owner, fp.kind, panel)?
                });
            }
        }
    }
    Ok(())
}

fn cabinet(p: &Project, c: &Cabinet, out: &mut Vec<Part>) -> Result<(), String> {
    let m = p.material(&c.material)?;
    let edge = p.edge(&c.edge)?;
    let t = m.thickness;
    let (w, h, d) = (c.width, c.height, c.depth);
    // Manufacturing method: the project keeps the copies, so a missing name is an error, not a silent default.
    let method = match &c.method {
        Some(name) => Some(p.methods.iter().find(|m| &m.name == name).ok_or_else(|| {
            format!("method “{name}” is not in the project: use method.use first")
        })?),
        None => None,
    };
    let priority = method.map_or(Priority::Sides, |m| m.priority);
    let carcass = method.map(|m| m.carcass).unwrap_or_default();
    let top_thickness = if carcass.top { t } else { 0.0 };
    if c.doors > 0 {
        p.cabinet_hardware(c, HardwareKind::Hinge)?;
    }
    if !c.spaces().is_empty() {
        p.cabinet_hardware(c, HardwareKind::Runner)?;
    }
    let dr = method.map_or_else(DrawerRule::default, |m| m.drawers);
    let go = c
        .gola
        .then(|| method.and_then(|m| m.gola).unwrap_or_default());
    // Door gap; the wider gap between drawer fronts that a gola profile needs is applied by the layout.
    let g = c.door_gap;
    let inner_w = w - 2.0 * t;
    let inner_h = h - c.plinth - t - top_thickness;
    if !(t > 0.0 && d > 0.0 && inner_w > 0.0 && inner_h > 0.0 && c.plinth >= 0.0) {
        return Err(format!(
            "size {w}×{h}×{d} with {t} mm boards and a {} mm plinth leaves no inner space",
            c.plinth
        ));
    }
    let o = c.back_origin();
    let mut add = |kind: Kind,
                   role: &str,
                   panel: Panel,
                   origin: [f64; 3],
                   size: [f64; 3]|
     -> Result<(), String> {
        let part = Part::placed(
            c.id,
            kind,
            panel,
            [o[0] + origin[0], o[1] + origin[1], o[2] + origin[2]],
            size,
        )?;
        out.push(part.with_key(format!("{}:{role}", c.id)));
        Ok(())
    };
    // Vertical parts: contour X — depth (from the back edge to the front edge), Y — height, grain along the height.
    let vertical = |name: &str, height: f64, depth: f64| {
        rect(name, m, depth, height, Texture::Vertical, &[RIGHT], edge)
    };
    // Horizontal: X — length, Y — depth (front edge is the contour top), grain along the length.
    let horizontal = |name: &str, length: f64, depth: f64| {
        rect(name, m, length, depth, Texture::Horizontal, &[TOP], edge)
    };

    // A back panel in grooves: where the grooves are and where the inner space (shelves, partitions, drawers) begins.
    // The method decides whether the carcass has a back panel at all.
    let back_material = if carcass.back {
        c.back.as_ref().map(|n| p.material(n)).transpose()?
    } else {
        None
    };
    let groove = match (c.back_groove, back_material) {
        (Some(g), Some(bm)) => {
            let width = g.width.unwrap_or(bm.thickness + BackGroove::PLAY);
            if width < bm.thickness {
                return Err(format!(
                    "back panel groove: {width} mm is narrower than the {} mm back panel",
                    bm.thickness
                ));
            }
            if !(g.offset >= 0.0
                && g.depth > BackGroove::PLAY
                && g.depth < t
                && g.offset + width < d)
            {
                return Err(format!(
                    "back panel groove: offset {} mm and depth {} mm do not fit {t} mm boards {d} mm deep",
                    g.offset, g.depth
                ));
            }
            Some((g, width))
        }
        _ => None,
    };
    let back_z = groove.map_or(0.0, |(g, width)| g.offset + width);
    // Groove along a part: `along_y` — up a vertical part's contour, otherwise along a horizontal one; `inner_back`
    // — the inner face is the part's back face (Z from 0), otherwise the front one.
    let grooved = |mut panel: Panel, along_y: bool, inner_back: bool| {
        if let Some((g, width)) = groove {
            let (sx, sy) = panel.size;
            let path = if along_y {
                [[g.offset + width, 0.0], [g.offset + width, sy]]
            } else {
                [[0.0, g.offset], [sx, g.offset]]
            };
            let z = if inner_back {
                [0.0, g.depth]
            } else {
                [t - g.depth, t]
            };
            panel.grooves.push(crate::panel::Groove {
                name: crate::i18n::t("Back panel groove"),
                path,
                across: [0.0, width],
                z,
            });
        }
        panel
    };

    let dm = match &c.door_material {
        Some(n) => p.material(n)?,
        None => m,
    };
    let door_mount = method.map_or(Mount::Overlay, |m| m.doors.mount);
    let has_fronts = c.doors > 0 || !c.spaces().is_empty();
    let front_group = format!("{}:front", c.id);
    let back_key = format!("{}:back", c.id);
    let overlay_back = groove.is_none() && back_material.is_some();
    let back_t = if overlay_back {
        back_material.map_or(0.0, |bm| bm.thickness)
    } else {
        0.0
    };
    // A panel over the fronts: overlay fronts cover the panel edges by default; inset doors sit inside.
    let over_front = |role: &str| {
        has_fronts
            && p.priority_over(&format!("{}:{role}", c.id), &front_group)
                .unwrap_or(door_mount == Mount::Inset)
    };
    // A panel over the nailed back panel: the back covers the carcass edges by default.
    let over_back = |role: &str| {
        overlay_back
            && p.priority_over(&format!("{}:{role}", c.id), &back_key)
                .unwrap_or(false)
    };
    // How far a panel that runs over the fronts reaches past the carcass front edge (an inset front is flush).
    let front_reach = if door_mount == Mount::Inset {
        0.0
    } else {
        dm.thickness
    };
    // (depth, back origin Z) of a panel: runs past the fronts and/or back panel when it wins those joints.
    let depth_for = |role: &str| {
        let front = if over_front(role) { front_reach } else { 0.0 };
        let back = if over_back(role) { back_t } else { 0.0 };
        (d + front + back, if back > 0.0 { -back } else { 0.0 })
    };

    // Sides: the frame puts a vertical part's back face (Z = 0) towards +X — inside for the left one.
    // Priority decides who runs the full height: the sides, or the top and the bottom.
    let (sy, sh) = if c.legs {
        (c.plinth, h - c.plinth)
    } else {
        (0.0, h)
    };
    // Per-joint priority: an explicit override on either part wins over the method rule.
    let joint = |a: &str, b: &str| {
        p.priority_over(&format!("{}:{a}", c.id), &format!("{}:{b}", c.id))
            .unwrap_or(priority == Priority::TopBottom)
    };
    // Without a top panel the sides run to the top; the bottom rule still applies.
    let (top_left, top_right) = if carcass.top {
        (joint("top", "left-side"), joint("top", "right-side"))
    } else {
        (false, false)
    };
    let (bottom_left, bottom_right) = (joint("bottom", "left-side"), joint("bottom", "right-side"));
    // The top and the bottom cover the sides they win over; each side stops at the panel above and below.
    let bottom = (
        if bottom_left { 0.0 } else { t },
        if bottom_right { w } else { w - t },
    );
    let top = (
        if top_left { 0.0 } else { t },
        if top_right { w } else { w - t },
    );
    let (left_y, left_h) = (
        if bottom_left { c.plinth + t } else { sy },
        (if top_left { h - t } else { sy + sh }) - (if bottom_left { c.plinth + t } else { sy }),
    );
    let (right_y, right_h) = (
        if bottom_right { c.plinth + t } else { sy },
        (if top_right { h - t } else { sy + sh }) - (if bottom_right { c.plinth + t } else { sy }),
    );
    if left_h <= 1e-6 || right_h <= 1e-6 {
        return Err("the joint priority leaves a side with no height".into());
    }
    let (left_d, left_z) = depth_for("left-side");
    add(
        Kind::Body,
        "left-side",
        grooved(vertical("Left side", left_h, left_d), true, true),
        [0.0, left_y, left_z],
        [t, left_h, left_d],
    )?;
    let (right_d, right_z) = depth_for("right-side");
    add(
        Kind::Body,
        "right-side",
        grooved(vertical("Right side", right_h, right_d), true, false),
        [w - t, right_y, right_z],
        [t, right_h, right_d],
    )?;
    // Horizontal parts have their back face up — inside for the bottom.
    let (bottom_d, bottom_z) = depth_for("bottom");
    add(
        Kind::Body,
        "bottom",
        grooved(
            horizontal("Bottom", bottom.1 - bottom.0, bottom_d),
            false,
            true,
        ),
        [bottom.0, c.plinth, bottom_z],
        [bottom.1 - bottom.0, t, bottom_d],
    )?;
    if carcass.top {
        let (top_d, top_z) = depth_for("top");
        add(
            Kind::Body,
            "top",
            grooved(horizontal("Top panel", top.1 - top.0, top_d), false, false),
            [top.0, h - t, top_z],
            [top.1 - top.0, t, top_d],
        )?;
    }
    // Structural strips at the back, top and bottom, between the sides (open carcass).
    if carcass.rear_rail > 0.0 {
        let rail = carcass.rear_rail;
        let bottom_y = if !c.legs && c.plinth >= rail {
            0.0
        } else {
            c.plinth + t
        };
        if bottom_y + rail > h - rail + 1e-9 {
            return Err(format!(
                "rear rails of {rail:.0} mm do not fit a {h:.0} mm cabinet"
            ));
        }
        let rail_panel = |len: f64| rect("Back rail", m, len, rail, Texture::Horizontal, &[], None);
        add(
            Kind::Body,
            "back-rail-top",
            rail_panel(inner_w),
            [t, h - rail, 0.0],
            [inner_w, rail, t],
        )?;
        add(
            Kind::Body,
            "back-rail-bottom",
            rail_panel(inner_w),
            [t, bottom_y, 0.0],
            [inner_w, rail, t],
        )?;
    }
    // Partitions and shelves stop at a grooved back panel.
    let inner_d = d - back_z;
    let vertical =
        |name: &str, height: f64| rect(name, m, inner_d, height, Texture::Vertical, &[RIGHT], edge);
    let horizontal =
        |name: &str, length: f64| rect(name, m, length, inner_d, Texture::Horizontal, &[TOP], edge);
    if c.plinth > 0.0 && !c.legs {
        add(
            Kind::Body,
            "plinth",
            rect(
                "Plinth",
                m,
                inner_w,
                c.plinth,
                Texture::Horizontal,
                &[],
                None,
            ),
            [t, 0.0, d - t],
            [inner_w, c.plinth, t],
        )?;
    }

    // With doors and a gola the profile lies under the top panel: the partitions and the shelves
    // stop below it, like they stop at a grooved back panel.
    let gola_top = if c.doors > 0 {
        go.map_or(0.0, |g| g.strip)
    } else {
        0.0
    };
    // The gola floor is a board of its own under the top: the partitions and the shelves end below it.
    let inner_top = inner_h - if gola_top > 0.0 { gola_top + t } else { 0.0 };
    // Partitions and the sections between them.
    let mut xs: Vec<(f64, u32)> = c
        .partition_faces(t)
        .into_iter()
        .zip(element_ids(&c.partition_ids, c.partitions.len()))
        .collect();
    xs.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut sections = Vec::new();
    let mut left = t;
    for &(x, uid) in &xs {
        if x < left || x + t > w - t {
            return Err(format!(
                "a partition at {x} mm does not fit (free from {left} to {} mm)",
                w - 2.0 * t
            ));
        }
        sections.push((left, x - left));
        add(
            Kind::Body,
            &format!("partition:{uid}"),
            vertical("Partition", inner_top),
            [x, c.plinth + t, back_z],
            [t, inner_top, inner_d],
        )?;
        left = x + t;
    }
    sections.push((left, w - t - left));
    if let Some(&(_, sw)) = sections.iter().find(|s| s.1 <= 0.0) {
        return Err(format!("the partitions leave a section {sw} mm wide"));
    }

    // Drawer box depth: the cabinet override, then the method, then the automatic runner length
    // (a multiple of 50 mm).
    let drawer_depth = c
        .drawer_depth
        .or_else(|| (dr.depth > 0.0).then_some(dr.depth))
        .unwrap_or(((inner_d - 10.0) / 50.0).floor() * 50.0);
    let under_bottom = dr.bottom_placement == DrawerBottom::Under;
    // Drawer fronts, door leaves and the gola profile, shared with the 3D handles.
    let fronts = fronts::layout(p, c, &sections)?;
    for (si, s) in c.shelves.iter().enumerate() {
        let &(sx, sw) = sections
            .get(s.section)
            .ok_or_else(|| format!("no section {} (there are {})", s.section, sections.len()))?;
        let thick = if s.null { 0.0 } else { t };
        let height = s.height_in(h, c.plinth, t, thick);
        if height < 0.0 || height + thick > inner_top {
            return Err(format!(
                "a shelf at {} mm does not fit (inside is {} mm)",
                height, inner_top
            ));
        }
        if s.null {
            // A null panel: the line divides the spaces, there is no board.
            continue;
        }
        add(
            Kind::Body,
            &format!("shelf:{}", uid_or(s.id, si)),
            horizontal("Shelf", sw),
            [sx, c.plinth + t + height, back_z],
            [sw, t, inner_d],
        )?;
    }

    match (back_material, groove) {
        // In the grooves: between the sides and between the bottom and the top, going into each groove 1 mm less than its depth.
        (Some(bm), Some((g, width))) => {
            let into = g.depth - BackGroove::PLAY;
            let (bw, bh) = (inner_w + 2.0 * into, inner_h + 2.0 * into);
            let at = [
                t - into,
                c.plinth + t - into,
                g.offset + (width - bm.thickness) / 2.0,
            ];
            add(
                Kind::Back,
                "back",
                rect("Back panel", bm, bw, bh, Texture::Default, &[], None),
                at,
                [bw, bh, bm.thickness],
            )?;
        }
        (Some(bm), None) => {
            // A panel that wins over the back runs over its edge, so the back shrinks to fit between the panels.
            let x0 = if over_back("left-side") { t } else { 0.0 };
            let x1 = if over_back("right-side") { w - t } else { w };
            let y0 = c.plinth + if over_back("bottom") { t } else { 0.0 };
            let y1 = h - if carcass.top && over_back("top") {
                t
            } else {
                0.0
            };
            let (bw, bh) = (x1 - x0, y1 - y0);
            if bw <= 1e-6 || bh <= 1e-6 {
                return Err("the joint priority leaves the back panel with no size".into());
            }
            add(
                Kind::Back,
                "back",
                rect("Back panel", bm, bw, bh, Texture::Default, &[], None),
                [x0, y0, -bm.thickness],
                [bw, bh, bm.thickness],
            )?;
        }
        (None, _) => {}
    }

    // Drawers: fronts bottom to top in each space with gap dg, box for ball-bearing drawer runners (13 mm per side).
    let dids = element_ids(&c.drawer_ids, fronts.drawer_fronts.len());
    for (i, &front) in fronts.drawer_fronts.iter().enumerate() {
        let st = &fronts.stacks[fronts.stack_of[i]];
        let (dsx, dsw) = (st.dx, st.dw);
        let front_y = front.y;
        let duid = dids[i];
        let bw = dsw - 2.0 * dr.side;
        let bd = drawer_depth;
        // The box hangs from the front and must clear the space floor or the drawer below.
        let floor = if i == st.first { st.floor } else { front_y - g };
        // The profile in the gap below/above: the box below clears its floor, the box above its vertical strip.
        let gola_below = st.gola.is_some() && i != st.first;
        let lift = (floor + dr.bottom + if under_bottom { t } else { 0.0 } - (front_y + 20.0))
            .max(0.0)
            + if gola_below {
                st.gola.map_or(0.0, |go| go.strip - go.gap - go.lip)
            } else {
                0.0
            };
        // Every front has a profile above it: in the gap, or the one under the top panel. A per-front override
        // moves and resizes the facade and the box that hangs on it.
        let bh = front.h - dr.top - lift - st.gola.map_or(0.0, |go| go.lip);
        if !(front.h > 0.0
            && front.w > 0.0
            && bw > 2.0 * t
            && bh >= 60.0
            && bd >= 250.0
            && bd <= inner_d)
        {
            return Err(format!(
                "drawer {} (front {:.0} mm, box {bw:.0}×{bh:.0}×{bd:.0}) cannot be built: a front ≥ 100 mm and depth ≥ 250 mm are required",
                i + 1,
                front.h
            ));
        }
        let facade = rect(
            "Drawer front",
            dm,
            front.w,
            front.h,
            Texture::Horizontal,
            &[BOTTOM, LEFT, TOP, RIGHT],
            edge,
        );
        add(
            Kind::Drawer,
            &format!("drawer:{duid}:front"),
            facade,
            [front.x, front.y, d],
            [front.w, front.h, dm.thickness],
        )?;
        let (bx, by, bz) = (dsx + dr.side, front_y + 20.0 + lift, d - bd);
        // Box: side panels (X — depth, Y — height), walls between the side panels, and the bottom cut to
        // the inner size so it sits inside the four walls, in the box material.
        let side = |name| rect(name, m, bd, bh, Texture::Horizontal, &[TOP], edge);
        add(
            Kind::Body,
            &format!("drawer:{duid}:side-left"),
            side("Drawer side"),
            [bx, by, bz],
            [t, bh, bd],
        )?;
        add(
            Kind::Body,
            &format!("drawer:{duid}:side-right"),
            side("Drawer side"),
            [bx + bw - t, by, bz],
            [t, bh, bd],
        )?;
        let wall = |name| rect(name, m, bw - 2.0 * t, bh, Texture::Horizontal, &[TOP], edge);
        add(
            Kind::Body,
            &format!("drawer:{duid}:wall-front"),
            wall("Drawer front wall"),
            [bx + t, by, d - t],
            [bw - 2.0 * t, bh, t],
        )?;
        add(
            Kind::Body,
            &format!("drawer:{duid}:wall-back"),
            wall("Drawer back wall"),
            [bx + t, by, bz],
            [bw - 2.0 * t, bh, t],
        )?;
        if under_bottom {
            add(
                Kind::Body,
                &format!("drawer:{duid}:bottom"),
                rect("Drawer bottom", m, bw, bd, Texture::Default, &[], None),
                [bx, by - t, bz],
                [bw, t, bd],
            )?;
        } else {
            add(
                Kind::Body,
                &format!("drawer:{duid}:bottom"),
                rect(
                    "Drawer bottom",
                    m,
                    bw - 2.0 * t,
                    bd - 2.0 * t,
                    Texture::Default,
                    &[],
                    None,
                ),
                [bx + t, by, bz + t],
                [bw - 2.0 * t, t, bd - 2.0 * t],
            )?;
        }
        // Gola between fronts, the same profile as the doors: a horizontal floor 10 mm below the front edge and
        // the vertical back standing on it, behind the gap.
        if let Some(go) = st.gola.filter(|_| i != st.last) {
            let lip = front.y + front.h - go.lip;
            add(
                Kind::Body,
                &format!("drawer:{duid}:gola-floor"),
                rect("Gola", m, dsw, go.strip, Texture::Horizontal, &[], edge),
                [dsx, lip - t, d - go.strip],
                [dsw, t, go.strip],
            )?;
            add(
                Kind::Body,
                &format!("drawer:{duid}:gola-back"),
                rect("Gola", m, dsw, go.strip, Texture::Vertical, &[], edge),
                [dsx, lip, d - go.setback - t],
                [dsw, go.strip, t],
            )?;
        }
    }
    // The same profile above the top drawer of every space that reaches the top panel.
    {
        for (k, st) in fronts.stacks.iter().enumerate() {
            if !st.top_gola {
                continue;
            }
            let Some(go) = st.gola else {
                continue;
            };
            let front = &fronts.drawer_fronts[st.last];
            let lip = front.y + front.h - go.lip;
            add(
                Kind::Body,
                &format!("gola-top-{k}-floor"),
                rect("Gola", m, st.dw, go.strip, Texture::Horizontal, &[], edge),
                [st.dx, lip - t, d - go.strip],
                [st.dw, t, go.strip],
            )?;
            add(
                Kind::Body,
                &format!("gola-top-{k}-back"),
                rect("Gola", m, st.dw, go.strip, Texture::Vertical, &[], edge),
                [st.dx, lip, d - go.setback - t],
                [st.dw, go.strip, t],
            )?;
        }
    }

    if let Some(error) = fronts::handle_error(c, &fronts) {
        return Err(error);
    }
    if !fronts.leaves.is_empty() {
        // A door edge banding of its own, or the cabinet edge banding.
        let door_edge = match &c.door_edge {
            Some(_) => p.edge(&c.door_edge)?,
            None => edge,
        };
        // Each leaf in the cabinet's door style: one flat panel, or the stiles and rails of a frame.
        for leaf in &fronts.leaves {
            let parts = fronts::leaf_parts(c.door_style(), leaf, dm.thickness)?;
            let many = parts.len() > 1;
            for (k, part) in parts.into_iter().enumerate() {
                let panel = rect(
                    part.name,
                    dm,
                    part.size[0],
                    part.size[1],
                    part.texture,
                    part.edges,
                    door_edge,
                );
                let role = if many {
                    format!("door:{}:{k}", leaf.index)
                } else {
                    format!("door:{}", leaf.index)
                };
                add(Kind::Door, &role, panel, part.origin, part.size)?;
            }
        }
        // The two strips of the profile: a horizontal floor and the vertical back of the recess, both between the
        // sides and under the top panel.
        if let Some(go) = fronts.gola {
            let ceiling = h - top_thickness;
            let floor = ceiling - go.strip;
            add(
                Kind::Body,
                "gola-door-floor",
                rect("Gola", m, inner_w, go.strip, Texture::Horizontal, &[], edge),
                [t, floor - t, d - go.strip],
                [inner_w, t, go.strip],
            )?;
            add(
                Kind::Body,
                "gola-door-back",
                rect("Gola", m, inner_w, go.strip, Texture::Vertical, &[], edge),
                [t, floor, d - go.setback - t],
                [inner_w, go.strip, t],
            )?;
        }
    } else if fronts.drawer_fronts.iter().any(|f| f.y + f.h > h + 1e-6) {
        let top = fronts
            .drawer_fronts
            .iter()
            .map(|f| f.y + f.h)
            .fold(0.0, f64::max);
        return Err(format!(
            "drawers are higher than the cabinet: fronts up to {top} mm with a height of {h} mm"
        ));
    }
    // The parts drawn inside the cabinet hang from it: same owner, measured from its corner.
    if !c.parts.is_empty() {
        let first = out.len();
        objects(p, c.id, &c.parts, &Frame::IDENTITY, out)?;
        for part in &mut out[first..] {
            for (k, origin) in part.origin.iter_mut().enumerate() {
                *origin += o[k];
            }
            if let Some(frame) = &mut part.panel.frame {
                for (k, origin) in frame.origin.iter_mut().enumerate() {
                    *origin += o[k];
                }
            }
        }
    }
    Ok(())
}

fn corner(p: &Project, c: &Corner, out: &mut Vec<Part>) -> Result<(), String> {
    let m = p.material(&c.material)?;
    let edge = p.edge(&c.edge)?;
    let t = m.thickness;
    let method = match &c.method {
        Some(name) => Some(p.methods.iter().find(|m| &m.name == name).ok_or_else(|| {
            format!("method “{name}” is not in the project: use method.use first")
        })?),
        None => None,
    };
    let carcass = method.map(|m| m.carcass).unwrap_or_default();
    let top_thickness = if carcass.top { t } else { 0.0 };
    let (h, d, g) = (c.height, c.depth, c.door_gap);
    let (ax, bz) = (c.width_x - t, c.width_z - t);
    let inner_h = h - c.plinth - t - top_thickness;
    if !(ax >= d + 100.0 && bz >= d + 100.0 && inner_h > 0.0 && c.plinth >= 0.0) {
        return Err(format!(
            "the wings {}×{} must be at least 100 mm more than depth {d} plus the board; inner height {inner_h} mm",
            c.width_x, c.width_z
        ));
    }
    let o = c.position;
    let mut add = |kind: Kind,
                   role: &str,
                   panel: Panel,
                   origin: [f64; 3],
                   size: [f64; 3]|
     -> Result<(), String> {
        let part = Part::placed(
            c.id,
            kind,
            panel,
            [o[0] + origin[0], o[1] + origin[1], o[2] + origin[2]],
            size,
        )?;
        out.push(part.with_key(format!("{}:{role}", c.id)));
        Ok(())
    };
    // L-shaped horizontals in plan (X, Z): front edges form the inner corner (segments 3 and 4).
    // shortcut: on views an L-part is drawn as its bounding box (a square); exact 3D needs polyhedra.
    let l_shape = |name| {
        poly(
            name,
            m,
            &[[ax, 0.0], [0.0, 0.0], [0.0, bz], [d, bz], [d, d], [ax, d]],
            Texture::Horizontal,
            &[3, 4],
            edge,
        )
    };
    let side = |name| rect(name, m, d, h, Texture::Vertical, &[RIGHT], edge);
    add(
        Kind::Body,
        "wing-x-side",
        side("Wing X side"),
        [ax, 0.0, 0.0],
        [t, h, d],
    )?;
    add(
        Kind::Body,
        "wing-z-side",
        side("Wing Z side"),
        [0.0, 0.0, bz],
        [d, h, t],
    )?;
    add(
        Kind::Body,
        "bottom",
        l_shape("Corner bottom"),
        [0.0, c.plinth, 0.0],
        [ax, t, bz],
    )?;
    if carcass.top {
        add(
            Kind::Body,
            "top",
            l_shape("Corner top"),
            [0.0, h - t, 0.0],
            [ax, t, bz],
        )?;
    }
    // Structural strips at the back of both wings (open carcass).
    if carcass.rear_rail > 0.0 {
        let rail = carcass.rear_rail;
        let bottom_y = if c.plinth >= rail { 0.0 } else { c.plinth + t };
        if bottom_y + rail > h - rail + 1e-9 {
            return Err(format!(
                "rear rails of {rail:.0} mm do not fit a {h:.0} mm corner unit"
            ));
        }
        if ax <= t || bz <= t {
            return Err("the wings are too short for the rear rails".into());
        }
        add(
            Kind::Body,
            "back-rail-x-top",
            rect("Back rail", m, ax - t, rail, Texture::Horizontal, &[], None),
            [t, h - rail, 0.0],
            [ax - t, rail, t],
        )?;
        add(
            Kind::Body,
            "back-rail-x-bottom",
            rect("Back rail", m, ax - t, rail, Texture::Horizontal, &[], None),
            [t, bottom_y, 0.0],
            [ax - t, rail, t],
        )?;
        add(
            Kind::Body,
            "back-rail-z-top",
            rect("Back rail", m, bz - t, rail, Texture::Vertical, &[], None),
            [0.0, h - rail, t],
            [t, rail, bz - t],
        )?;
        add(
            Kind::Body,
            "back-rail-z-bottom",
            rect("Back rail", m, bz - t, rail, Texture::Vertical, &[], None),
            [0.0, bottom_y, t],
            [t, rail, bz - t],
        )?;
    }
    let sids = element_ids(&c.shelf_ids, c.shelves.len());
    for (si, &sh) in c.shelves.iter().enumerate() {
        if sh < 0.0 || sh + t > inner_h {
            return Err(format!(
                "a shelf at {sh} mm does not fit (inside is {inner_h} mm)"
            ));
        }
        add(
            Kind::Body,
            &format!("shelf:{}", sids[si]),
            l_shape("Corner shelf"),
            [0.0, c.plinth + t + sh, 0.0],
            [ax, t, bz],
        )?;
    }
    if c.plinth > 0.0 {
        add(
            Kind::Body,
            "plinth-x",
            rect(
                "Plinth",
                m,
                ax - d + t,
                c.plinth,
                Texture::Horizontal,
                &[],
                None,
            ),
            [d - t, 0.0, d - t],
            [ax - d + t, c.plinth, t],
        )?;
        add(
            Kind::Body,
            "plinth-z",
            rect(
                "Plinth",
                m,
                bz - d,
                c.plinth,
                Texture::Horizontal,
                &[],
                None,
            ),
            [d - t, 0.0, d],
            [t, c.plinth, bz - d],
        )?;
    }
    if carcass.back
        && let Some(name) = &c.back
    {
        let bm = p.material(name)?;
        let bh = h - c.plinth;
        add(
            Kind::Back,
            "back-x",
            rect("Back panel", bm, c.width_x, bh, Texture::Default, &[], None),
            [0.0, c.plinth, -bm.thickness],
            [c.width_x, bh, bm.thickness],
        )?;
        add(
            Kind::Back,
            "back-z",
            rect("Back panel", bm, c.width_z, bh, Texture::Default, &[], None),
            [-bm.thickness, c.plinth, 0.0],
            [bm.thickness, bh, c.width_z],
        )?;
    }
    if c.doors {
        let dm = match &c.door_material {
            Some(n) => p.material(n)?,
            None => m,
        };
        let rule = method.map_or(
            DoorRule {
                bottom: 0.0,
                ..Default::default()
            },
            |m| m.doors,
        );
        let go = c
            .gola
            .then(|| method.and_then(|m| m.gola).unwrap_or_default());
        let bottom = c.plinth + g - rule.bottom;
        let top = match go {
            Some(go) => h - top_thickness - go.strip + go.lip,
            None => h - g + rule.top,
        };
        let dh = top - bottom;
        // The X-wing door starts past the Z-wing door so they don't collide in the inner corner.
        let (dwx, dwz) = (
            c.width_x - d - dm.thickness - 2.0 * g,
            c.width_z - d - 2.0 * g,
        );
        if !(dwx > 0.0 && dwz > 0.0 && dh > 0.0) {
            return Err("the doors do not fit".into());
        }
        let style = c.door_style();
        // X wing: the flat leaf or the stiles and rails in the chosen style.
        let x0 = d + dm.thickness + g;
        let leaf = fronts::Front {
            index: 0,
            kind: fronts::FrontKind::Door,
            x: x0,
            y: bottom,
            w: dwx,
            h: dh,
            z: d,
        };
        let parts = fronts::leaf_parts(style, &leaf, dm.thickness)?;
        let many = parts.len() > 1;
        for (k, part) in parts.into_iter().enumerate() {
            let role = if many {
                format!("door-x:{k}")
            } else {
                "door-x".into()
            };
            add(
                Kind::Door,
                &role,
                rect(
                    part.name,
                    dm,
                    part.size[0],
                    part.size[1],
                    part.texture,
                    part.edges,
                    edge,
                ),
                part.origin,
                part.size,
            )?;
        }
        // Z wing: the same leaf turned to the other wing (width runs along Z, thickness along X).
        let z0 = d + g;
        let z_door = |w: f64, h: f64| {
            rect(
                "Door",
                dm,
                w,
                h,
                Texture::Vertical,
                &[BOTTOM, LEFT, TOP, RIGHT],
                edge,
            )
        };
        match style {
            DoorStyle::Flat | DoorStyle::Gola => {
                add(
                    Kind::Door,
                    "door-z",
                    z_door(dwz, dh),
                    [d, bottom, z0],
                    [dm.thickness, dh, dwz],
                )?;
            }
            DoorStyle::Frame | DoorStyle::Glass => {
                let f = fronts::FRAME_WIDTH;
                if !(dwz > 2.0 * f + 100.0 && dh > 2.0 * f + 100.0) {
                    return Err(format!(
                        "a {dwz:.0}×{dh:.0} mm door is too small for a {f:.0} mm frame: at least {:.0}×{:.0} mm is needed",
                        2.0 * f + 100.0,
                        2.0 * f + 100.0
                    ));
                }
                let mut zparts = vec![
                    fronts::LeafPart {
                        name: "Door stile",
                        origin: [d, bottom, z0],
                        size: [dm.thickness, dh, f],
                        texture: Texture::Vertical,
                        edges: &[BOTTOM, LEFT, TOP],
                    },
                    fronts::LeafPart {
                        name: "Door stile",
                        origin: [d, bottom, z0 + dwz - f],
                        size: [dm.thickness, dh, f],
                        texture: Texture::Vertical,
                        edges: &[BOTTOM, TOP, RIGHT],
                    },
                    fronts::LeafPart {
                        name: "Door rail",
                        origin: [d, bottom, z0 + f],
                        size: [dm.thickness, f, dwz - 2.0 * f],
                        texture: Texture::Horizontal,
                        edges: &[BOTTOM],
                    },
                    fronts::LeafPart {
                        name: "Door rail",
                        origin: [d, bottom + dh - f, z0 + f],
                        size: [dm.thickness, f, dwz - 2.0 * f],
                        texture: Texture::Horizontal,
                        edges: &[TOP],
                    },
                ];
                if style == DoorStyle::Glass {
                    zparts.push(fronts::LeafPart {
                        name: "Glass panel",
                        origin: [d, bottom + f, z0 + f],
                        size: [dm.thickness, dh - 2.0 * f, dwz - 2.0 * f],
                        texture: Texture::Default,
                        edges: &[],
                    });
                }
                for (k, part) in zparts.into_iter().enumerate() {
                    add(
                        Kind::Door,
                        &format!("door-z:{k}"),
                        rect(
                            part.name,
                            dm,
                            part.size[2],
                            part.size[1],
                            part.texture,
                            part.edges,
                            edge,
                        ),
                        part.origin,
                        part.size,
                    )?;
                }
            }
        }
        // The gola profile on both wings: a horizontal floor and a vertical back inside the opening.
        if let Some(go) = go {
            let ceiling = h - top_thickness;
            let floor = ceiling - go.strip;
            let len_x = ax - d;
            if len_x > 0.0 {
                add(
                    Kind::Body,
                    "gola-x-floor",
                    rect("Gola", m, len_x, go.strip, Texture::Horizontal, &[], edge),
                    [d, floor - t, d - go.strip],
                    [len_x, t, go.strip],
                )?;
                add(
                    Kind::Body,
                    "gola-x-back",
                    rect("Gola", m, len_x, go.strip, Texture::Vertical, &[], edge),
                    [d, floor, d - go.setback - t],
                    [len_x, go.strip, t],
                )?;
            }
            let len_z = bz - d;
            if len_z > 0.0 {
                add(
                    Kind::Body,
                    "gola-z-floor",
                    rect("Gola", m, go.strip, len_z, Texture::Horizontal, &[], edge),
                    [d - go.strip, floor - t, d],
                    [go.strip, t, len_z],
                )?;
                add(
                    Kind::Body,
                    "gola-z-back",
                    rect("Gola", m, len_z, go.strip, Texture::Vertical, &[], edge),
                    [d - go.setback - t, floor, d],
                    [t, go.strip, len_z],
                )?;
            }
        }
    }
    Ok(())
}

/// Clearance for a ball-bearing drawer runner on each side of the box, mm.
const RAIL_GAP: f64 = 13.0;

fn countertop(p: &Project, ct: &Countertop, out: &mut Vec<Part>) -> Result<(), String> {
    let m = p.material(&ct.material)?;
    if !(ct.length > 0.0 && ct.depth > 0.0) {
        return Err(format!(
            "size {}×{} must be greater than zero",
            ct.length, ct.depth
        ));
    }
    let panel = rect(
        "Countertop",
        m,
        ct.length,
        ct.depth,
        Texture::Horizontal,
        &[TOP],
        p.edge(&ct.edge)?,
    );
    out.push(
        Part::placed(
            ct.id,
            Kind::Body,
            panel,
            ct.position,
            [ct.length, m.thickness, ct.depth],
        )?
        .with_key(format!("{}:countertop", ct.id)),
    );
    Ok(())
}

#[cfg(test)]
mod tests;
