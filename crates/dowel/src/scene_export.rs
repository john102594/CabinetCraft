//! Scene description shared by the interchange exporters (OBJ/MTL and glTF/GLB).
//!
//! The scene keeps what the flat part list loses: project instances with their names and
//! placement, room parts, and the real project materials (colour, texture, finish, grain).

use crate::assembly::Assembly;
use crate::design::{self, Furniture, Kind, Material, Part, Project};
use crate::geom::Frame;
use crate::job::Job;

/// What a scene node represents.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum NodeKind {
    /// A plain part document (one node holding every part in world coordinates).
    Part,
    /// A placed project instance: `position` and `rotation` are its transform; its parts and
    /// hardware are in the instance's local coordinates.
    Instance,
    /// Room parts (walls, floors, ceiling, generated run parts) in project coordinates.
    Room,
}

/// One node of the export scene.
#[derive(Clone, Debug)]
pub struct Node {
    /// Instance id (0 for part/root and room nodes).
    pub id: u32,
    pub name: String,
    pub kind: NodeKind,
    /// Placement in the project, mm: translation and rotation around Y in degrees.
    pub position: [f64; 3],
    pub rotation: f64,
    pub visible: bool,
    /// Parts in the node's local coordinates (project coordinates for `Part` and `Room`).
    pub parts: Vec<Part>,
    /// Hardware models and their local frames, when a project is available.
    pub hardware: Vec<(Furniture, Frame)>,
}

/// A scene ready for export.
#[derive(Clone, Debug)]
pub struct Scene {
    pub name: String,
    pub nodes: Vec<Node>,
    /// Project materials carried by the scene (unique by full name).
    pub materials: Vec<Material>,
}

/// Rewrites material textures and component model sources in `scene` to portable resolved
/// paths: relative references and paths written on another OS are looked up next to the
/// CabinetCraft executable (install folder), the document folder (`document_dir`) and the
/// config component library. Call before exporting or rendering a scene loaded from disk.
pub fn resolve_asset_paths(scene: &mut Scene, document_dir: Option<&std::path::Path>) {
    for material in &mut scene.materials {
        material.texture = material
            .texture
            .as_deref()
            .map(|texture| crate::assets::resolve_string(texture, document_dir));
    }
    for node in &mut scene.nodes {
        for (furniture, _) in &mut node.hardware {
            furniture.source = crate::assets::resolve_string(&furniture.source, document_dir);
        }
    }
}

/// Full material name as stored in `Panel::material` (`name\rarticle`).
pub fn material_full(m: &Material) -> String {
    design::full(&m.name, &m.article)
}

fn push_material(materials: &mut Vec<Material>, m: &Material) {
    let full = material_full(m);
    if !materials.iter().any(|x| material_full(x) == full) {
        materials.push(m.clone());
    }
}

impl Scene {
    /// Scene from a job: an assembly keeps its instances; a part document becomes one node;
    /// a Bazis model has parts only.
    pub fn from_job(job: &Job) -> Result<Scene, String> {
        if let Some(assembly) = &job.assembly {
            return Scene::from_assembly(assembly);
        }
        let parts = crate::job::parts(job)?;
        Ok(Scene::from_parts(job.project.as_ref(), &parts, &job.name))
    }

    /// Scene of a whole part document (all parts in project coordinates).
    pub fn from_project(project: &Project, title: &str) -> Result<Scene, String> {
        let parts = design::build(project)?;
        Ok(Scene::from_parts(Some(project), &parts, title))
    }

    /// Scene from an already built part list (with optional project materials/hardware).
    pub fn from_parts(project: Option<&Project>, parts: &[Part], title: &str) -> Scene {
        let mut materials = Vec::new();
        if let Some(p) = project {
            for m in &p.materials {
                push_material(&mut materials, m);
            }
        }
        let hardware = project.map(design::furniture).unwrap_or_default();
        Scene {
            name: title.to_string(),
            nodes: vec![Node {
                id: 0,
                name: title.to_string(),
                kind: NodeKind::Part,
                position: [0.0; 3],
                rotation: 0.0,
                visible: true,
                parts: parts.to_vec(),
                hardware,
            }],
            materials,
        }
    }

    /// Scene of a project document: one node per instance (local geometry + placement), plus a
    /// room node with walls, floors, ceiling and generated parts when present.
    pub fn from_assembly(assembly: &Assembly) -> Result<Scene, String> {
        let mut materials = Vec::new();
        let mut nodes = Vec::new();
        for instance in &assembly.instances {
            let resolved = instance.resolved()?;
            for m in &resolved.materials {
                push_material(&mut materials, m);
            }
            let parts = design::build(&resolved)
                .map_err(|e| format!("instance “{}”: {e}", instance.name))?;
            let hardware = design::furniture(&resolved);
            nodes.push(Node {
                id: instance.id,
                name: instance.name.clone(),
                kind: NodeKind::Instance,
                position: instance.position,
                rotation: instance.rotation,
                visible: instance.visible,
                parts,
                hardware,
            });
        }
        let instance_ids: Vec<u32> = assembly.instances.iter().map(|i| i.id).collect();
        let room: Vec<Part> = assembly
            .parts()?
            .into_iter()
            .filter(|p| !instance_ids.contains(&p.owner))
            .collect();
        if !room.is_empty() {
            nodes.push(Node {
                id: 0,
                name: "Room".into(),
                kind: NodeKind::Room,
                position: [0.0; 3],
                rotation: 0.0,
                visible: true,
                parts: room,
                hardware: Vec::new(),
            });
        }
        Ok(Scene {
            name: assembly.name.clone(),
            nodes,
            materials,
        })
    }

    /// The project material carrying `full_name` (`name\rarticle`).
    pub fn material(&self, full_name: &str) -> Option<&Material> {
        self.materials
            .iter()
            .find(|m| material_full(m) == full_name)
    }

    /// Whether any node carries hardware entries.
    pub fn has_hardware(&self) -> bool {
        self.nodes.iter().any(|n| !n.hardware.is_empty())
    }
}

/// Resolved material metadata used by every exporter.
#[derive(Clone, Debug, PartialEq)]
pub struct MaterialInfo {
    /// Full material name from the project (`name\rarticle`), used as the identity.
    pub name: String,
    /// Surface colour, sRGB bytes: `Material.color` or the role fallback.
    pub color: [u8; 3],
    /// True when `color` comes from `Material.color`; false — role fallback.
    pub explicit_color: bool,
    /// Original texture path (may be absolute or relative to the project).
    pub texture: Option<String>,
    /// Texture tile size on parts, mm (length along grain × across).
    pub texture_size: [f64; 2],
    pub grain: bool,
    /// 0–100 %.
    pub gloss: f64,
    /// 0–100 %.
    pub transparency: f64,
}

impl MaterialInfo {
    /// PBR roughness from the library gloss (0 % matte → 1, 100 % gloss → 0).
    pub fn roughness(&self) -> f64 {
        (1.0 - self.gloss / 100.0).clamp(0.0, 1.0)
    }

    /// Alpha from transparency (0 % opaque → 1).
    pub fn alpha(&self) -> f64 {
        (1.0 - self.transparency / 100.0).clamp(0.0, 1.0)
    }

    pub fn hex(&self) -> String {
        format!(
            "#{:02X}{:02X}{:02X}",
            self.color[0], self.color[1], self.color[2]
        )
    }

    pub fn color_linear(&self) -> [f64; 3] {
        srgb_to_linear(self.color)
    }
}

/// Default texture tile, mm, matching the viewport/render helper.
pub const DEFAULT_TILE: [f64; 2] = [1000.0, 1000.0];

/// Valid texture tile size from a material (missing/zero falls back to 1000 × 1000).
pub fn tile_size(size: Option<[f64; 2]>) -> [f64; 2] {
    match size {
        Some([w, h]) if w > 0.0 && h > 0.0 => [w, h],
        _ => DEFAULT_TILE,
    }
}

/// The viewport's role colours, used only when a material has no `color`.
pub fn role_color(kind: Kind) -> [u8; 3] {
    let rgb: [f64; 3] = match kind {
        Kind::Door | Kind::Drawer => [0.67, 0.78, 0.90],
        Kind::Sliding => [0.58, 0.74, 0.88],
        Kind::Back => [0.85, 0.85, 0.85],
        Kind::Body => [0.92, 0.86, 0.75],
    };
    rgb.map(|c| (c * 255.0).round().clamp(0.0, 255.0) as u8)
}

/// sRGB byte → linear float (glTF baseColorFactor).
pub fn srgb_to_linear(color: [u8; 3]) -> [f64; 3] {
    let channel = |c: u8| {
        let s = c as f64 / 255.0;
        if s <= 0.04045 {
            s / 12.92
        } else {
            ((s + 0.055) / 1.055).powf(2.4)
        }
    };
    color.map(channel)
}

/// Resolves every material of the scene (used or not) plus any part material missing from the
/// project list. Unused materials without a colour fall back to the body role colour; a material
/// used by a part falls back to that part's role colour only when `Material.color` is unset.
pub fn material_infos(scene: &Scene) -> Vec<MaterialInfo> {
    // First kind that uses each material, for the role fallback when color is unset.
    let mut kinds: Vec<(String, Kind)> = Vec::new();
    for node in &scene.nodes {
        for part in &node.parts {
            let full = part.panel.material.clone();
            if !kinds.iter().any(|(n, _)| *n == full) {
                kinds.push((full, part.kind));
            }
        }
    }
    let mut infos: Vec<MaterialInfo> = Vec::new();
    let add =
        |full: String, material: Option<&Material>, kind: Kind, infos: &mut Vec<MaterialInfo>| {
            if infos.iter().any(|i| i.name == full) {
                return;
            }
            let (color, explicit_color) = match material.and_then(|m| m.color) {
                Some(c) => (c, true),
                None => (role_color(kind), false),
            };
            let texture = material
                .and_then(|m| m.texture.as_deref())
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string);
            infos.push(MaterialInfo {
                name: full,
                color,
                explicit_color,
                texture,
                texture_size: tile_size(material.and_then(|m| m.texture_size)),
                grain: material.is_some_and(|m| m.grain),
                gloss: material.map_or(0.0, |m| m.gloss),
                transparency: material.map_or(0.0, |m| m.transparency),
            });
        };
    for material in &scene.materials {
        let full = material_full(material);
        let kind = kinds
            .iter()
            .find(|(n, _)| *n == full)
            .map_or(Kind::Body, |(_, k)| *k);
        add(full, Some(material), kind, &mut infos);
    }
    for (full, kind) in &kinds {
        if !infos.iter().any(|i| i.name == *full) {
            add(full.clone(), scene.material(full), *kind, &mut infos);
        }
    }
    infos
}

/// Y rotation used by project instances: degrees counter-clockwise seen from above.
pub fn rotate_y(v: [f64; 3], degrees: f64) -> [f64; 3] {
    let a = degrees.to_radians();
    let (s, c) = (a.sin(), a.cos());
    [v[0] * c + v[2] * s, v[1], -v[0] * s + v[2] * c]
}

/// Places a frame by the instance transform (rotation around Y, then translation).
pub fn placed_frame(frame: Frame, origin: [f64; 3], degrees: f64) -> Frame {
    let r = |v: [f64; 3]| rotate_y(v, degrees);
    let o = r(frame.origin);
    Frame {
        origin: [o[0] + origin[0], o[1] + origin[1], o[2] + origin[2]],
        x: r(frame.x),
        y: r(frame.y),
        z: r(frame.z),
    }
}

/// A copy of `part` moved by the instance transform and with its bounds recomputed.
pub fn placed_part(part: &Part, origin: [f64; 3], degrees: f64) -> Part {
    let mut p = part.clone();
    if origin != [0.0; 3] || degrees != 0.0 {
        if let Some(f) = p.panel.frame {
            p.panel.frame = Some(placed_frame(f, origin, degrees));
        }
        p.reposition();
    }
    p
}

/// Short stable name for a part kind, usable in export metadata.
pub fn kind_key(kind: Kind) -> &'static str {
    match kind {
        Kind::Body => "body",
        Kind::Back => "back",
        Kind::Door => "door",
        Kind::Drawer => "drawer",
        Kind::Sliding => "sliding",
    }
}
