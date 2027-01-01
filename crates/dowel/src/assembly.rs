//! Project document `.cabprj`: several part instances, the room (walls and floors) and the
//! manufacturing workspaces (cut history and prices).
//!
//! A project never edits the part file: it embeds a parametric snapshot and keeps per-instance
//! overrides (overall width/height/depth and component materials). The source part is tracked by
//! path, uid and content hash, so a changed file can be offered for an explicit update while the
//! placed instance stays frozen otherwise.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::design::{self, Kind, Part, Project};
use crate::geom::Frame;
use crate::panel::{Panel, Texture};

/// Format tag of a project document.
pub const FORMAT: &str = "cabinetcraft-project/1";

/// Axis-aligned box: minimum and maximum corners, mm.
pub type Bounds = ([f64; 3], [f64; 3]);

/// Where an instance's part came from. The snapshot is always embedded, so a project opens even
/// when the source file is gone.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub struct Source {
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub path: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub uid: String,
    /// Content hash of the part when the instance was taken from it.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub hash: String,
}

/// Per-instance changes on top of the embedded snapshot. The part file is never modified.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub struct Overrides {
    /// Cabinet the overrides apply to; absent — the first cabinet of the part.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cabinet: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub width: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub height: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub depth: Option<f64>,
    /// Component material overrides: "body", "door", "back", "edge".
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub materials: BTreeMap<String, String>,
}

impl Overrides {
    pub fn is_empty(&self) -> bool {
        self.cabinet.is_none()
            && self.width.is_none()
            && self.height.is_none()
            && self.depth.is_none()
            && self.materials.is_empty()
    }
}

/// A placed part: an embedded snapshot plus overrides and a transform in the project.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Instance {
    pub id: u32,
    pub name: String,
    #[serde(default)]
    pub source: Source,
    pub snapshot: Project,
    #[serde(default)]
    pub position: [f64; 3],
    /// Rotation around Y (up), degrees, counter-clockwise seen from above.
    #[serde(default)]
    pub rotation: f64,
    /// Whether the placed part is shown in the viewport, drawings and renders.
    #[serde(default = "default_true")]
    pub visible: bool,
    #[serde(default)]
    pub overrides: Overrides,
}

impl Instance {
    /// The part as placed: snapshot with the instance overrides applied and every part built.
    pub fn resolved(&self) -> Result<Project, String> {
        let mut p = self.snapshot.clone();
        let o = &self.overrides;
        if !o.is_empty() {
            let idx = match o.cabinet {
                Some(id) => p
                    .cabinets
                    .iter()
                    .position(|c| c.id == id)
                    .ok_or_else(|| format!("no cabinet {id} in “{}”", self.name))?,
                None => 0,
            };
            if p.cabinets.is_empty() {
                return Err(format!("“{}” has no cabinet to resize", self.name));
            }
            for (component, name) in &o.materials {
                match component.as_str() {
                    "edge" => {
                        if !p.edges.iter().any(|e| &e.name == name) {
                            return Err(format!("no edge banding “{name}” in “{}”", self.name));
                        }
                    }
                    "body" | "door" | "back" => {
                        if !p.materials.iter().any(|m| &m.name == name) {
                            return Err(format!("no material “{name}” in “{}”", self.name));
                        }
                    }
                    other => {
                        return Err(format!(
                            "unknown component “{other}”: use body, door, back or edge"
                        ));
                    }
                }
            }
            let c = &mut p.cabinets[idx];
            if let Some(w) = o.width {
                if w <= 0.0 {
                    return Err("width must be positive".into());
                }
                c.width = w;
            }
            if let Some(h) = o.height {
                if h <= 0.0 {
                    return Err("height must be positive".into());
                }
                c.height = h;
            }
            if let Some(d) = o.depth {
                if d <= 0.0 {
                    return Err("depth must be positive".into());
                }
                c.depth = d;
            }
            if let Some(m) = o.materials.get("body") {
                c.material = m.clone();
            }
            if let Some(m) = o.materials.get("door") {
                c.door_material = Some(m.clone());
            }
            if let Some(m) = o.materials.get("back") {
                c.back = Some(m.clone());
            }
            if let Some(m) = o.materials.get("edge") {
                c.edge = Some(m.clone());
            }
        }
        p.name = self.name.clone();
        Ok(p)
    }

    /// Parts of the instance in project coordinates.
    pub fn parts(&self) -> Result<Vec<Part>, String> {
        let p = self.resolved()?;
        let mut parts = design::build(&p).map_err(|e| format!("“{}”: {e}", self.name))?;
        for part in &mut parts {
            transform(part, self.position, self.rotation);
            part.owner = self.id;
        }
        Ok(parts)
    }

    /// Overall bounding box of the instance: its built parts and its 3D component models.
    pub fn bounds(&self) -> Result<Option<Bounds>, String> {
        let resolved = self.resolved()?;
        let mut parts = design::build(&resolved).map_err(|e| format!("“{}”: {e}", self.name))?;
        for part in &mut parts {
            transform(part, self.position, self.rotation);
            part.owner = self.id;
        }
        let mut boxes: Vec<Bounds> = parts
            .iter()
            .map(|p| (p.origin, add(p.origin, p.size)))
            .collect();
        for (f, frame) in design::furniture(&resolved) {
            let world = transform_frame(frame, self.position, self.rotation);
            boxes.push(furniture_box(&f, &world));
        }
        Ok(union(boxes.into_iter()))
    }

    /// Materials this instance can use for component overrides (the snapshot's copies).
    pub fn materials(&self) -> Vec<String> {
        self.snapshot
            .materials
            .iter()
            .map(|m| m.name.clone())
            .collect()
    }

    /// Cabinets in the snapshot, for choosing the override target.
    pub fn cabinets(&self) -> Vec<(u32, String)> {
        self.snapshot
            .cabinets
            .iter()
            .map(|c| (c.id, c.name.clone()))
            .collect()
    }
}

/// Skirting board along a wall segment: height and thickness in mm.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Baseboard {
    pub height: f64,
    pub thickness: f64,
    #[serde(default)]
    pub material: String,
}

/// Kind of a wall opening.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum OpeningKind {
    /// From the floor to the lintel; the sill is zero unless one is given.
    #[default]
    Door,
    Window,
}

/// A door or window cut out of a wall: the hole a front or a glazing will later fill.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Opening {
    #[serde(default)]
    pub kind: OpeningKind,
    /// Distance from the first point of the wall polyline to the near jamb, mm.
    pub at: f64,
    pub width: f64,
    pub height: f64,
    /// Bottom of the opening above the wall base, mm; a door starts at the floor.
    #[serde(default)]
    pub sill: f64,
}

/// A wall segment chain in plan: points are (X, Z) in mm, extruded up along Y.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Wall {
    pub id: u32,
    #[serde(default)]
    pub name: String,
    /// Polyline in plan, mm: each pair is X and Z.
    pub points: Vec<[f64; 2]>,
    pub height: f64,
    pub thickness: f64,
    #[serde(default)]
    pub material: String,
    /// Bottom of the wall, mm.
    #[serde(default)]
    pub base: f64,
    /// Whether the wall is shown in the viewport, drawings and renders.
    #[serde(default = "default_true")]
    pub visible: bool,
    /// Optional skirting board along each segment, on the +Z face of the wall.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub baseboard: Option<Baseboard>,
    /// Door and window openings, removed from the wall panels.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub openings: Vec<Opening>,
}

/// A floor slab: a closed polygon in plan, extruded down.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Floor {
    pub id: u32,
    #[serde(default)]
    pub name: String,
    /// Closed polygon in plan, mm: each pair is X and Z.
    pub points: Vec<[f64; 2]>,
    pub thickness: f64,
    #[serde(default)]
    pub material: String,
    /// Top of the floor, mm.
    #[serde(default)]
    pub top: f64,
    /// Whether the floor is shown in the viewport, drawings and renders.
    #[serde(default = "default_true")]
    pub visible: bool,
}

/// A ceiling slab over the room: a rectangle in plan, `thickness` downward from `height`.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Ceiling {
    pub id: u32,
    #[serde(default)]
    pub name: String,
    /// Underside height above the project origin, mm.
    pub height: f64,
    /// Slab thickness, downward from `height`.
    pub thickness: f64,
    #[serde(default)]
    pub material: String,
}

fn default_true() -> bool {
    true
}

/// An explicit group of placed instances: a run that moves, cuts and renders as one.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Group {
    pub id: u32,
    #[serde(default)]
    pub name: String,
    /// Instance ids, in group order.
    #[serde(default)]
    pub members: Vec<u32>,
    #[serde(default = "default_true")]
    pub visible: bool,
}

/// Kind of a part generated over a run.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum RunPartKind {
    Countertop,
    Plinth,
}

/// A countertop or plinth generated from a group: ordinary document data, rebuilt as a part.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct RunPart {
    pub id: u32,
    #[serde(default)]
    pub name: String,
    pub kind: RunPartKind,
    /// Explicit group this part was generated from.
    pub group: u32,
    #[serde(default)]
    pub material: String,
    /// Bounding box of the built panel in project coordinates, mm.
    pub origin: [f64; 3],
    pub size: [f64; 3],
}

/// Project document.
#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Assembly {
    pub format: String,
    pub name: String,
    #[serde(default)]
    pub client: String,
    #[serde(default)]
    pub notes: String,
    #[serde(default)]
    pub instances: Vec<Instance>,
    #[serde(default)]
    pub walls: Vec<Wall>,
    #[serde(default)]
    pub floors: Vec<Floor>,
    /// Explicit groups of instances.
    #[serde(default)]
    pub groups: Vec<Group>,
    /// Optional ceiling slab over the room.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ceiling: Option<Ceiling>,
    /// Countertops and plinths generated from groups.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub run_parts: Vec<RunPart>,
    /// Cut workspace: optimisation runs and the selected one.
    #[serde(default, skip_serializing_if = "crate::cut::History::is_empty")]
    pub cut: crate::cut::History,
    /// Estimate price overrides: `board:Name`, `edge:Name`, `hardware:Name`.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub prices: BTreeMap<String, f64>,
    /// Folder of the project file, used to resolve relative source part paths. Not saved.
    #[serde(skip)]
    pub base_dir: Option<PathBuf>,
}

impl PartialEq for Assembly {
    fn eq(&self, other: &Self) -> bool {
        self.format == other.format
            && self.name == other.name
            && self.client == other.client
            && self.notes == other.notes
            && self.instances == other.instances
            && self.walls == other.walls
            && self.floors == other.floors
            && self.groups == other.groups
            && self.ceiling == other.ceiling
            && self.run_parts == other.run_parts
            && self.cut == other.cut
            && self.prices == other.prices
    }
}

impl Assembly {
    pub fn new(name: &str, client: &str) -> Self {
        Assembly {
            format: FORMAT.into(),
            name: name.into(),
            client: client.into(),
            notes: String::new(),
            instances: Vec::new(),
            walls: Vec::new(),
            floors: Vec::new(),
            groups: Vec::new(),
            ceiling: None,
            run_parts: Vec::new(),
            cut: crate::cut::History::default(),
            prices: BTreeMap::new(),
            base_dir: None,
        }
    }

    /// Folder of the file the project was loaded from: relative source part paths resolve there.
    pub fn set_base_dir(&mut self, dir: Option<PathBuf>) {
        self.base_dir = dir;
    }

    /// Resolves a stored source or asset path against the project folder and the portable roots.
    pub fn resolve_path(&self, stored: &str) -> PathBuf {
        crate::assets::resolve(stored, self.base_dir.as_deref())
    }

    pub fn load(json: &str) -> Result<Self, String> {
        let v: Value = serde_json::from_str(json).map_err(|e| format!("project: {e}"))?;
        let format = v.get("format").and_then(Value::as_str).unwrap_or_default();
        if format != FORMAT {
            return Err(format!("project: unknown format “{format}”"));
        }
        let mut p: Assembly = serde_json::from_value(v).map_err(|e| format!("project: {e}"))?;
        p.format = FORMAT.into();
        Ok(p)
    }

    pub fn save(&self) -> String {
        serde_json::to_string_pretty(self).expect("the project serialises")
    }

    pub fn next_id(&self) -> u32 {
        self.instances
            .iter()
            .map(|i| i.id)
            .chain(self.walls.iter().map(|w| w.id))
            .chain(self.floors.iter().map(|f| f.id))
            .chain(self.groups.iter().map(|g| g.id))
            .chain(self.ceiling.iter().map(|c| c.id))
            .chain(self.run_parts.iter().map(|r| r.id))
            .max()
            .unwrap_or(0)
            + 1
    }

    /// Adds a part from a `.cabprt` (or `.dcraft`) file as a frozen snapshot.
    pub fn add(
        &mut self,
        path: &std::path::Path,
        name: Option<&str>,
        position: [f64; 3],
        rotation: f64,
    ) -> Result<u32, String> {
        let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let mut part = Project::load(&text)?;
        // The hash is of the file as it is on disk, before the snapshot gets a id of its own.
        let hash = part.content_hash();
        part.ensure_uid();
        let id = self.next_id();
        let name = name
            .map(str::to_string)
            .filter(|n| !n.is_empty())
            .unwrap_or_else(|| part.name.clone());
        if name.is_empty() {
            return Err("the part has no name; give one".into());
        }
        self.instances.push(Instance {
            id,
            name,
            source: Source {
                path: path.to_string_lossy().into_owned(),
                uid: part.uid.clone(),
                hash,
            },
            snapshot: part,
            position,
            rotation,
            visible: true,
            overrides: Overrides::default(),
        });
        Ok(id)
    }

    /// One part inserted with its snapshot already loaded (used by the GUI and MCP).
    pub fn add_snapshot(
        &mut self,
        mut part: Project,
        source: Source,
        name: Option<&str>,
        position: [f64; 3],
        rotation: f64,
    ) -> u32 {
        part.ensure_uid();
        let id = self.next_id();
        let name = name
            .map(str::to_string)
            .filter(|n| !n.is_empty())
            .unwrap_or_else(|| part.name.clone());
        self.instances.push(Instance {
            id,
            name,
            source,
            snapshot: part,
            position,
            rotation,
            visible: true,
            overrides: Overrides::default(),
        });
        id
    }

    pub fn instance(&self, id: u32) -> Result<&Instance, String> {
        self.instances
            .iter()
            .find(|i| i.id == id)
            .ok_or_else(|| format!("no instance {id}"))
    }

    pub fn instance_mut(&mut self, id: u32) -> Result<&mut Instance, String> {
        self.instances
            .iter_mut()
            .find(|i| i.id == id)
            .ok_or_else(|| format!("no instance {id}"))
    }

    /// All parts in project coordinates: instances, walls, floors, the ceiling and run parts.
    pub fn parts(&self) -> Result<Vec<Part>, String> {
        let mut out = Vec::new();
        for i in &self.instances {
            out.extend(i.parts()?);
        }
        for w in &self.walls {
            out.extend(wall_parts(w)?);
        }
        for f in &self.floors {
            out.push(floor_part(f)?);
        }
        if let Some(c) = &self.ceiling {
            let plan = self.plan_bounds().ok_or_else(|| {
                format!(
                    "ceiling {} “{}”: add a floor or a wall to span",
                    c.id, c.name
                )
            })?;
            out.push(ceiling_part(c, plan)?);
        }
        for r in &self.run_parts {
            out.push(run_part_part(r)?);
        }
        Ok(out)
    }

    /// Plan extent of the room: the floors when there are any, otherwise the wall polylines.
    fn plan_bounds(&self) -> Option<([f64; 2], [f64; 2])> {
        let points: Vec<[f64; 2]> = if self.floors.is_empty() {
            self.walls
                .iter()
                .flat_map(|w| w.points.iter().copied())
                .collect()
        } else {
            self.floors
                .iter()
                .flat_map(|f| f.points.iter().copied())
                .collect()
        };
        let (mut lo, mut hi) = ([f64::MAX, f64::MAX], [f64::MIN, f64::MIN]);
        let mut any = false;
        for p in points {
            if !p[0].is_finite() || !p[1].is_finite() {
                continue;
            }
            any = true;
            lo = [lo[0].min(p[0]), lo[1].min(p[1])];
            hi = [hi[0].max(p[0]), hi[1].max(p[1])];
        }
        any.then_some((lo, hi))
    }

    /// Bounding box of everything in the project, including the 3D components placed as instances.
    pub fn bounds(&self) -> Result<Option<Bounds>, String> {
        let mut boxes: Vec<Bounds> = self
            .parts()?
            .iter()
            .map(|p| (p.origin, add(p.origin, p.size)))
            .collect();
        for i in &self.instances {
            if let Some(b) = i.bounds()? {
                boxes.push(b);
            }
        }
        Ok(union(boxes.into_iter()))
    }

    /// 3D hardware and component models of the visible instances in project coordinates.
    pub fn furniture(&self) -> Vec<(u32, design::Furniture, Frame)> {
        let mut out = Vec::new();
        for i in &self.instances {
            if !i.visible {
                continue;
            }
            let Ok(resolved) = i.resolved() else {
                continue;
            };
            for (f, frame) in design::furniture(&resolved) {
                out.push((i.id, f, transform_frame(frame, i.position, i.rotation)));
            }
        }
        out
    }

    /// Compares each embedded snapshot with its source file.
    pub fn source_status(&self) -> Vec<SourceStatus> {
        self.instances
            .iter()
            .map(|i| source_status(i, self.base_dir.as_deref()))
            .collect()
    }

    /// Replaces an instance snapshot from its source, keeping the overrides.
    pub fn sync(&mut self, id: u32) -> Result<(), String> {
        let i = self.instance(id)?;
        let path = i.source.path.clone();
        if path.is_empty() {
            return Err("this instance has no source file: it is a snapshot only".into());
        }
        let resolved = crate::assets::resolve(&path, self.base_dir.as_deref());
        let text = std::fs::read_to_string(&resolved)
            .map_err(|e| format!("{}: {e}", resolved.display()))?;
        let mut part = Project::load(&text)?;
        let hash = part.content_hash();
        part.ensure_uid();
        // Validate the candidate snapshot before touching the instance: a failing override
        // leaves the old snapshot, source hash and Changed status in place.
        let mut candidate = self.instance(id)?.clone();
        candidate.snapshot = part.clone();
        candidate.source.path = path;
        candidate.source.uid = part.uid.clone();
        candidate.source.hash = hash;
        candidate.resolved()?;
        *self.instance_mut(id)? = candidate;
        Ok(())
    }

    /// Syncs every instance whose source changed (or is missing from the list).
    pub fn sync_all(&mut self, only_changed: bool) -> Result<u32, String> {
        let ids: Vec<u32> = self
            .source_status()
            .into_iter()
            .filter(|s| !only_changed || matches!(s.state, SourceState::Changed))
            .map(|s| s.instance)
            .collect();
        let mut n = 0;
        for id in ids {
            if self.sync(id).is_ok() {
                n += 1;
            }
        }
        Ok(n)
    }

    /// Axis-aligned overlaps between placed instances, with a tolerance in mm.
    pub fn collisions(&self, tolerance: f64) -> Result<Vec<String>, String> {
        let bounds: Vec<(u32, String, [f64; 3], [f64; 3])> = self
            .instances
            .iter()
            .map(|i| {
                let (lo, hi) = i
                    .bounds()?
                    .ok_or_else(|| format!("“{}” has no parts", i.name))?;
                Ok((i.id, i.name.clone(), lo, hi))
            })
            .collect::<Result<_, String>>()?;
        let mut out = Vec::new();
        for (k, a) in bounds.iter().enumerate() {
            for b in &bounds[k + 1..] {
                let overlap =
                    (0..3).all(|j| a.2[j] < b.3[j] - tolerance && b.2[j] < a.3[j] - tolerance);
                if overlap {
                    out.push(format!("“{}” and “{}” overlap", a.1, b.1));
                }
            }
        }
        Ok(out)
    }

    /// Consolidated cut list of every part, walls and floors included.
    pub fn cut_groups(&self) -> Result<Vec<crate::cut::Group>, String> {
        Ok(crate::cut::consolidated(&self.parts()?))
    }

    /// Nests the current list and records the run in the history.
    pub fn cut_run(&mut self, name: &str, params: crate::nest::Params) -> Result<u32, String> {
        self.cut_run_with(crate::nest::Engine::default(), name, params)
    }

    /// Nests the current list with `engine` and records the run in the history.
    pub fn cut_run_with(
        &mut self,
        engine: crate::nest::Engine,
        name: &str,
        params: crate::nest::Params,
    ) -> Result<u32, String> {
        let groups = self.cut_groups()?;
        if groups.is_empty() {
            return Err("the project has no parts to cut".into());
        }
        let sheets = crate::cut::sheet_map(&self.materials()?, params);
        Ok(crate::cut::run_with(
            engine,
            &mut self.cut,
            &groups,
            params,
            &sheets,
            name,
        ))
    }

    /// Converts the whole project (instances, walls and floors) into a free-panel part document.
    /// It is the bridge for exporters and the render helper, which take one part project.
    pub fn to_part_project(&self, name: &str) -> Result<Project, String> {
        let parts = self.parts()?;
        let mut p = Project::new(name);
        p.ensure_uid();
        for m in self.materials()? {
            p.materials.push(m);
        }
        for i in &self.instances {
            for e in &i.snapshot.edges {
                if !p.edges.iter().any(|x| x.name == e.name) {
                    p.edges.push(e.clone());
                }
            }
        }
        for part in parts {
            let mat_name = crate::panel::material_name(&part.panel.material).to_string();
            if !p.materials.iter().any(|m| m.name == mat_name) {
                p.materials.push(design::Material {
                    name: mat_name.clone(),
                    article: String::new(),
                    thickness: part.panel.thickness,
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
                });
            }
            let frame = part
                .panel
                .frame
                .ok_or_else(|| format!("part “{}” has no position", part.panel.name))?;
            let id = p.next_id();
            p.objects.push(design::Object::Panel(design::FreePanel {
                id,
                name: part.panel.name,
                pos: part.panel.pos,
                designation: part.panel.designation,
                material: mat_name,
                segs: part.panel.segs,
                texture: part.panel.texture,
                edges: part.panel.edges,
                holes: part.panel.holes,
                grooves: part.panel.grooves,
                kind: part.kind,
                null: false,
                frame,
            }));
        }
        for i in &self.instances {
            if !i.visible {
                continue;
            }
            let resolved = i.resolved()?;
            for (f, frame) in design::furniture(&resolved) {
                let id = p.next_id();
                p.objects.push(design::Object::Furniture(design::Furniture {
                    id,
                    name: f.name,
                    kind: f.kind,
                    source: f.source,
                    frame: transform_frame(frame, i.position, i.rotation),
                    holes: f.holes,
                    lo: f.lo,
                    hi: f.hi,
                }));
            }
        }
        design::build(&p)?;
        Ok(p)
    }

    /// Material copies used by the instances, one per name.
    pub fn materials(&self) -> Result<Vec<design::Material>, String> {
        let mut out: Vec<design::Material> = Vec::new();
        for i in &self.instances {
            for m in &i.resolved()?.materials {
                if !out.iter().any(|x| x.name == m.name) {
                    out.push(m.clone());
                }
            }
        }
        Ok(out)
    }

    /// Estimate over every instance, with the project's price overrides.
    pub fn budget(&self) -> Result<crate::budget::Budget, String> {
        let parts = self.parts()?;
        let materials = self.materials()?;
        let mut edges: Vec<design::EdgeMaterial> = Vec::new();
        let mut hardware: Vec<(String, usize)> = Vec::new();
        for i in &self.instances {
            let p = i.resolved()?;
            for e in &p.edges {
                if !edges.iter().any(|x| x.name == e.name) {
                    edges.push(e.clone());
                }
            }
            for (name, n) in design::hardware(&p)? {
                match hardware.iter_mut().find(|(h, _)| *h == name) {
                    Some((_, sum)) => *sum += n,
                    None => hardware.push((name, n)),
                }
            }
        }
        let sheets = self.cut.selected_run().map_or(0, |r| r.sheets());
        Ok(crate::budget::build(
            &parts,
            &materials,
            &edges,
            &hardware,
            sheets,
            &self.prices,
        ))
    }

    pub fn wall_mut(&mut self, id: u32) -> Result<&mut Wall, String> {
        self.walls
            .iter_mut()
            .find(|w| w.id == id)
            .ok_or_else(|| format!("no wall {id}"))
    }

    pub fn floor_mut(&mut self, id: u32) -> Result<&mut Floor, String> {
        self.floors
            .iter_mut()
            .find(|f| f.id == id)
            .ok_or_else(|| format!("no floor {id}"))
    }

    pub fn group(&self, id: u32) -> Result<&Group, String> {
        self.groups
            .iter()
            .find(|g| g.id == id)
            .ok_or_else(|| format!("no group {id}"))
    }

    pub fn group_mut(&mut self, id: u32) -> Result<&mut Group, String> {
        self.groups
            .iter_mut()
            .find(|g| g.id == id)
            .ok_or_else(|| format!("no group {id}"))
    }
}

/// Source state of an instance.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum SourceState {
    /// No source path: a snapshot that travels with the project.
    Snapshot,
    Current,
    Changed,
    Missing,
    Invalid,
}

impl SourceState {
    pub fn as_str(self) -> &'static str {
        match self {
            SourceState::Snapshot => "snapshot",
            SourceState::Current => "current",
            SourceState::Changed => "changed",
            SourceState::Missing => "missing",
            SourceState::Invalid => "invalid",
        }
    }
}

#[derive(Serialize, Debug, Clone)]
pub struct SourceStatus {
    pub instance: u32,
    pub name: String,
    pub path: String,
    pub state: SourceState,
}

fn source_status(i: &Instance, base_dir: Option<&Path>) -> SourceStatus {
    let resolved = crate::assets::resolve(&i.source.path, base_dir);
    let state = if i.source.path.is_empty() {
        SourceState::Snapshot
    } else {
        match std::fs::read_to_string(&resolved) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => SourceState::Missing,
            Err(_) => SourceState::Invalid,
            Ok(text) => match Project::load(&text) {
                Ok(p) => {
                    if p.content_hash() == i.source.hash {
                        SourceState::Current
                    } else {
                        SourceState::Changed
                    }
                }
                Err(_) => SourceState::Invalid,
            },
        }
    };
    SourceStatus {
        instance: i.id,
        name: i.name.clone(),
        path: if i.source.path.is_empty() {
            String::new()
        } else {
            resolved.to_string_lossy().into_owned()
        },
        state,
    }
}

/// A wall as one panel per segment: length × height, thickness across. The optional baseboard
/// follows each segment on the +Z face, standing on the wall base.
/// Openings are removed: a segment with a door or a window becomes the piers between the holes
/// plus the strip below and above each one, so no panel covers the opening.
fn wall_parts(w: &Wall) -> Result<Vec<Part>, String> {
    if w.points.len() < 2 {
        return Err(format!(
            "wall {} “{}”: at least two points are needed",
            w.id, w.name
        ));
    }
    if w.height <= 0.0 || w.thickness <= 0.0 {
        return Err(format!(
            "wall {} “{}”: height and thickness must be positive",
            w.id, w.name
        ));
    }
    if let Some(b) = &w.baseboard {
        if b.height <= 0.0 || b.thickness <= 0.0 {
            return Err(format!(
                "wall {} “{}”: baseboard height and thickness must be positive",
                w.id, w.name
            ));
        }
        if b.height > w.height + 1e-9 {
            return Err(format!(
                "wall {} “{}”: the baseboard is taller than the wall",
                w.id, w.name
            ));
        }
    }
    validate_openings(w)?;
    let mut out = Vec::new();
    // Distance from the first point of the polyline to the start of the current segment.
    let mut along = 0.0;
    for (k, pair) in w.points.windows(2).enumerate() {
        let (a, b) = (pair[0], pair[1]);
        let (dx, dz) = (b[0] - a[0], b[1] - a[1]);
        let len = dx.hypot(dz);
        if len < 1e-6 {
            continue;
        }
        let (ux, uz) = (dx / len, dz / len);
        let base = wall_name(w, k);
        // The openings of this segment, as offsets from its own start. Validation put each one inside one segment.
        let mut cuts: Vec<OpeningSpan> = w
            .openings
            .iter()
            .filter(|o| o.at >= along - 1e-6 && o.at + o.width <= along + len + 1e-6)
            .map(|o| OpeningSpan {
                start: (o.at - along).clamp(0.0, len),
                end: (o.at + o.width - along).clamp(0.0, len),
                sill: o.sill,
                height: o.height,
            })
            .collect();
        cuts.sort_by(|p, q| p.start.total_cmp(&q.start));
        for piece in wall_pieces(&base, len, w.height, &cuts) {
            let origin = [
                a[0] + ux * piece.at,
                w.base + piece.bottom,
                a[1] + uz * piece.at,
            ];
            let panel = Panel {
                name: piece.name,
                pos: String::new(),
                designation: String::new(),
                material: w.material.clone(),
                thickness: w.thickness,
                segs: rect_segs(piece.width, piece.height),
                size: (piece.width, piece.height),
                texture: Texture::Default,
                edges: Vec::new(),
                frame: Some(Frame::new(origin, [ux, 0.0, uz], [0.0, 1.0, 0.0])),
                holes: Vec::new(),
                grooves: Vec::new(),
            };
            out.push(Part::new(w.id, Kind::Body, panel)?);
        }
        if let Some(bb) = &w.baseboard {
            // A door starts at the floor: the skirting stops at its jambs.
            let doors: Vec<(f64, f64)> = cuts
                .iter()
                .filter(|c| c.sill <= 1e-9)
                .map(|c| (c.start, c.end))
                .collect();
            let spans = free_spans(len, &doors);
            for (n, (s, e)) in spans.iter().enumerate() {
                // Frame Z is the wall normal: the board sits on the +Z face, clear of the wall volume.
                let origin = [
                    a[0] + ux * s - uz * w.thickness,
                    w.base,
                    a[1] + uz * s + ux * w.thickness,
                ];
                let panel = Panel {
                    name: baseboard_name(&base, n, spans.len()),
                    pos: String::new(),
                    designation: String::new(),
                    material: bb.material.clone(),
                    thickness: bb.thickness,
                    segs: rect_segs(e - s, bb.height),
                    size: (e - s, bb.height),
                    texture: Texture::Default,
                    edges: Vec::new(),
                    frame: Some(Frame::new(origin, [ux, 0.0, uz], [0.0, 1.0, 0.0])),
                    holes: Vec::new(),
                    grooves: Vec::new(),
                };
                out.push(Part::new(w.id, Kind::Body, panel)?);
            }
        }
        along += len;
    }
    Ok(out)
}

/// An opening on one wall segment, as offsets from the segment start.
struct OpeningSpan {
    start: f64,
    end: f64,
    sill: f64,
    height: f64,
}

/// One panel of a wall segment: offset along the segment, bottom above the wall base and size.
struct WallPiece {
    name: String,
    at: f64,
    bottom: f64,
    width: f64,
    height: f64,
}

/// Panels covering one wall segment around its openings: the piers between them, plus the strip
/// below and above each one. The opening itself is left empty.
fn wall_pieces(base: &str, len: f64, height: f64, cuts: &[OpeningSpan]) -> Vec<WallPiece> {
    if cuts.is_empty() {
        return vec![WallPiece {
            name: base.to_string(),
            at: 0.0,
            bottom: 0.0,
            width: len,
            height,
        }];
    }
    // Several openings on one segment are numbered, so every piece of the wall keeps a distinct name.
    let ordinal = |k: usize| (cuts.len() > 1).then_some(k + 1);
    let label = |what: &str, k: Option<usize>| match k {
        Some(k) => format!("{base} {what} {k}"),
        None => format!("{base} {what}"),
    };
    let gaps: Vec<(f64, f64)> = cuts.iter().map(|c| (c.start, c.end)).collect();
    let mut out = Vec::new();
    let mut middle = 0;
    for (s, e) in free_spans(len, &gaps) {
        // A pier at the wall end is the left or the right of the opening; one between two holes is a middle pier.
        let name = if s <= 1e-6 {
            label("left", None)
        } else if e >= len - 1e-6 {
            label("right", None)
        } else {
            middle += 1;
            label("pier", Some(middle))
        };
        out.push(WallPiece {
            name,
            at: s,
            bottom: 0.0,
            width: e - s,
            height,
        });
    }
    for (k, c) in cuts.iter().enumerate() {
        let width = c.end - c.start;
        if c.sill > 1e-6 {
            out.push(WallPiece {
                name: label("below", ordinal(k)),
                at: c.start,
                bottom: 0.0,
                width,
                height: c.sill,
            });
        }
        let top = c.sill + c.height;
        if height - top > 1e-6 {
            out.push(WallPiece {
                name: label("above", ordinal(k)),
                at: c.start,
                bottom: top,
                width,
                height: height - top,
            });
        }
    }
    out
}

/// Parts of `0..len` left free by the given spans, in order. Spans may touch but not overlap.
fn free_spans(len: f64, spans: &[(f64, f64)]) -> Vec<(f64, f64)> {
    let mut out = Vec::new();
    let mut cursor = 0.0;
    for (s, e) in spans {
        let (s, e) = (s.clamp(0.0, len), e.clamp(0.0, len));
        if s - cursor > 1e-6 {
            out.push((cursor, s));
        }
        cursor = cursor.max(e);
    }
    if len - cursor > 1e-6 {
        out.push((cursor, len));
    }
    out
}

fn baseboard_name(base: &str, k: usize, count: usize) -> String {
    if count == 1 {
        format!("{base} baseboard")
    } else {
        format!("{base} baseboard {}", k + 1)
    }
}

/// Openings of a wall: positive sizes, each inside one segment, clear of each other and of the wall top.
/// Refused before anything is built, so a bad opening never leaves a half-wall behind.
fn validate_openings(w: &Wall) -> Result<(), String> {
    if w.openings.is_empty() {
        return Ok(());
    }
    if w.points.len() < 2 {
        return Err(format!(
            "wall {} “{}”: an opening needs a polyline with at least two points",
            w.id, w.name
        ));
    }
    let lengths: Vec<f64> = w
        .points
        .windows(2)
        .map(|p| (p[1][0] - p[0][0]).hypot(p[1][1] - p[0][1]))
        .collect();
    let total: f64 = lengths.iter().sum();
    for (k, o) in w.openings.iter().enumerate() {
        let at = format!("wall {} “{}”, opening {}", w.id, w.name, k + 1);
        if !o.at.is_finite() || !o.width.is_finite() || !o.height.is_finite() || !o.sill.is_finite()
        {
            return Err(format!("{at}: at, width, height and sill must be numbers"));
        }
        if o.width <= 0.0 || o.height <= 0.0 {
            return Err(format!("{at}: width and height must be positive"));
        }
        if o.at < 0.0 {
            return Err(format!("{at}: at must not be negative"));
        }
        if o.sill < 0.0 {
            return Err(format!("{at}: sill must not be negative"));
        }
        if o.sill + o.height > w.height + 1e-9 {
            return Err(format!(
                "{at}: it reaches {} mm above the wall base, the wall is {} mm high",
                o.sill + o.height,
                w.height
            ));
        }
        let end = o.at + o.width;
        if end > total + 1e-6 {
            return Err(format!(
                "{at}: it ends at {end} mm, the wall polyline is only {total} mm long"
            ));
        }
        // The hole has to sit on one segment: across a corner there is no jamb to hold it.
        let mut start = 0.0;
        let on_one_segment = lengths.iter().any(|len| {
            let fits = o.at >= start - 1e-6 && end <= start + len + 1e-6;
            start += len;
            fits
        });
        if !on_one_segment {
            return Err(format!(
                "{at}: it crosses a corner of the polyline; place it on one segment"
            ));
        }
    }
    for (k, a) in w.openings.iter().enumerate() {
        for (j, b) in w.openings.iter().enumerate().take(k) {
            if a.at < b.at + b.width - 1e-6 && b.at < a.at + a.width - 1e-6 {
                return Err(format!(
                    "wall {} “{}”: openings {} and {} overlap",
                    w.id,
                    w.name,
                    j + 1,
                    k + 1
                ));
            }
        }
    }
    Ok(())
}

fn wall_name(w: &Wall, k: usize) -> String {
    if w.name.is_empty() {
        format!("Wall {}", w.id)
    } else if w.points.len() > 2 {
        format!("{} {k}", w.name)
    } else {
        w.name.clone()
    }
}

/// Floor panel: the polygon in plan, thickness downward from `top`.
fn floor_part(f: &Floor) -> Result<Part, String> {
    if f.points.len() < 3 {
        return Err(format!(
            "floor {} “{}”: at least three points are needed",
            f.id, f.name
        ));
    }
    if f.thickness <= 0.0 {
        return Err(format!(
            "floor {} “{}”: thickness must be positive",
            f.id, f.name
        ));
    }
    let (minx, minz) = f
        .points
        .iter()
        .fold((f64::MAX, f64::MAX), |(x, z), p| (x.min(p[0]), z.min(p[1])));
    let (maxx, maxz) = f
        .points
        .iter()
        .fold((f64::MIN, f64::MIN), |(x, z), p| (x.max(p[0]), z.max(p[1])));
    let segs = (0..f.points.len())
        .map(|k| {
            let a = [f.points[k][0] - minx, f.points[k][1] - minz];
            let b = f.points[(k + 1) % f.points.len()];
            crate::contour::Seg::Line {
                a,
                b: [b[0] - minx, b[1] - minz],
            }
        })
        .collect();
    let panel = Panel {
        name: if f.name.is_empty() {
            format!("Floor {}", f.id)
        } else {
            f.name.clone()
        },
        pos: String::new(),
        designation: String::new(),
        material: f.material.clone(),
        thickness: f.thickness,
        segs,
        size: (maxx - minx, maxz - minz),
        texture: Texture::Default,
        edges: Vec::new(),
        // X → X, Y → Z; the thickness (Z) then points down.
        frame: Some(Frame::new(
            [minx, f.top, minz],
            [1.0, 0.0, 0.0],
            [0.0, 0.0, 1.0],
        )),
        holes: Vec::new(),
        grooves: Vec::new(),
    };
    Part::new(f.id, Kind::Body, panel)
}

/// Ceiling slab: the room rectangle at `height`, `thickness` downward.
fn ceiling_part(c: &Ceiling, plan: ([f64; 2], [f64; 2])) -> Result<Part, String> {
    if c.height <= 0.0 || c.thickness <= 0.0 {
        return Err(format!(
            "ceiling {} “{}”: height and thickness must be positive",
            c.id, c.name
        ));
    }
    let (lo, hi) = plan;
    let size = [hi[0] - lo[0], hi[1] - lo[1]];
    if size[0] <= 1e-6 || size[1] <= 1e-6 {
        return Err(format!(
            "ceiling {} “{}”: the room has no area in plan",
            c.id, c.name
        ));
    }
    let panel = Panel {
        name: if c.name.is_empty() {
            format!("Ceiling {}", c.id)
        } else {
            c.name.clone()
        },
        pos: String::new(),
        designation: String::new(),
        material: c.material.clone(),
        thickness: c.thickness,
        segs: rect_segs(size[0], size[1]),
        size: (size[0], size[1]),
        texture: Texture::Default,
        edges: Vec::new(),
        // X → X, Y → Z; the thickness (Z) then points down.
        frame: Some(Frame::new(
            [lo[0], c.height, lo[1]],
            [1.0, 0.0, 0.0],
            [0.0, 0.0, 1.0],
        )),
        holes: Vec::new(),
        grooves: Vec::new(),
    };
    Part::new(c.id, Kind::Body, panel)
}

/// Generated countertop or plinth from its stored project bounding box.
fn run_part_part(r: &RunPart) -> Result<Part, String> {
    if r.size.iter().any(|v| *v <= 0.0) {
        return Err(format!(
            "run part {} “{}”: size must be positive",
            r.id, r.name
        ));
    }
    let (w, h, d) = (r.size[0], r.size[1], r.size[2]);
    let panel = match r.kind {
        RunPartKind::Countertop => Panel {
            name: r.name.clone(),
            pos: String::new(),
            designation: String::new(),
            material: r.material.clone(),
            thickness: h,
            segs: rect_segs(w, d),
            size: (w, d),
            texture: Texture::Default,
            edges: Vec::new(),
            // Horizontal slab: its top is above the run, thickness downward.
            frame: Some(Frame::new(
                [r.origin[0], r.origin[1] + h, r.origin[2]],
                [1.0, 0.0, 0.0],
                [0.0, 0.0, 1.0],
            )),
            holes: Vec::new(),
            grooves: Vec::new(),
        },
        RunPartKind::Plinth => Panel {
            name: r.name.clone(),
            pos: String::new(),
            designation: String::new(),
            material: r.material.clone(),
            thickness: d,
            segs: rect_segs(w, h),
            size: (w, h),
            texture: Texture::Default,
            edges: Vec::new(),
            // Vertical board: width × height, thickness towards the front (+Z).
            frame: Some(Frame::new(r.origin, [1.0, 0.0, 0.0], [0.0, 1.0, 0.0])),
            holes: Vec::new(),
            grooves: Vec::new(),
        },
    };
    Part::new(r.id, Kind::Body, panel)
}

fn rect_segs(w: f64, h: f64) -> Vec<crate::contour::Seg> {
    use crate::contour::Seg;
    vec![
        Seg::Line {
            a: [0.0, 0.0],
            b: [w, 0.0],
        },
        Seg::Line {
            a: [w, 0.0],
            b: [w, h],
        },
        Seg::Line {
            a: [w, h],
            b: [0.0, h],
        },
        Seg::Line {
            a: [0.0, h],
            b: [0.0, 0.0],
        },
    ]
}

fn add(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    std::array::from_fn(|k| a[k] + b[k])
}

fn union(it: impl Iterator<Item = ([f64; 3], [f64; 3])>) -> Option<Bounds> {
    it.fold(None, |acc, (lo, hi)| {
        Some(match acc {
            None => (lo, hi),
            Some((a, b)) => (
                std::array::from_fn(|k| a[k].min(lo[k])),
                std::array::from_fn(|k| b[k].max(hi[k])),
            ),
        })
    })
}

/// Moves and rotates a part around Y, then recomputes its bounding box.
fn transform(part: &mut Part, origin: [f64; 3], degrees: f64) {
    let a = degrees.to_radians();
    let (s, c) = (a.sin(), a.cos());
    let rot = |v: [f64; 3]| [v[0] * c + v[2] * s, v[1], -v[0] * s + v[2] * c];
    if let Some(f) = part.panel.frame.as_mut() {
        f.origin = add(rot(f.origin), origin);
        f.x = rot(f.x);
        f.y = rot(f.y);
        f.z = rot(f.z);
    }
    part.reposition();
}

/// Moves and rotates a furniture frame around Y, matching the instance transform.
fn transform_frame(frame: Frame, origin: [f64; 3], degrees: f64) -> Frame {
    let a = degrees.to_radians();
    let (s, c) = (a.sin(), a.cos());
    let rot = |v: [f64; 3]| [v[0] * c + v[2] * s, v[1], -v[0] * s + v[2] * c];
    Frame {
        origin: add(rot(frame.origin), origin),
        x: rot(frame.x),
        y: rot(frame.y),
        z: rot(frame.z),
    }
}

/// Axis-aligned box of a furniture model placed with its frame.
fn furniture_box(f: &design::Furniture, frame: &Frame) -> Bounds {
    let mut lo = [f64::MAX; 3];
    let mut hi = [f64::MIN; 3];
    for i in 0..8 {
        let local: [f64; 3] =
            std::array::from_fn(|k| if i >> k & 1 == 0 { f.lo[k] } else { f.hi[k] });
        let p = frame.apply(local);
        for k in 0..3 {
            lo[k] = lo[k].min(p[k]);
            hi[k] = hi[k].max(p[k]);
        }
    }
    (lo, hi)
}

/// Runs a project command with JSON parameters. Every adapter uses this entry point.
pub fn execute(p: &mut Assembly, command: &str, args: &Value) -> Result<Value, String> {
    match command {
        "project.get" => serde_json::to_value(p).map_err(|e| e.to_string()),
        "project.metadata" => {
            if let Some(v) = args.get("name").and_then(Value::as_str) {
                p.name = v.into();
            }
            if let Some(v) = args.get("client").and_then(Value::as_str) {
                p.client = v.into();
            }
            if let Some(v) = args.get("notes").and_then(Value::as_str) {
                p.notes = v.into();
            }
            Ok(json!({"name": p.name, "client": p.client}))
        }
        "instance.add" => {
            let path = args
                .get("path")
                .and_then(Value::as_str)
                .ok_or("path is required")?;
            let pos = vec3(args.get("position")).unwrap_or([0.0; 3]);
            let rot = args.get("rotation").and_then(Value::as_f64).unwrap_or(0.0);
            let id = p.add(
                std::path::Path::new(path),
                args.get("name").and_then(Value::as_str),
                pos,
                rot,
            )?;
            // Overrides of `instance.set` in the same call, and placement against another
            // instance with `next_to: {id, side, gap}`: a module is placed in one command.
            let has_overrides = [
                "cabinet",
                "width",
                "height",
                "depth",
                "material",
                "door_material",
                "back_material",
                "edge",
            ]
            .iter()
            .any(|key| args.get(*key).is_some());
            if has_overrides {
                let mut set = args.clone();
                if let Some(o) = set.as_object_mut() {
                    o.insert("id".into(), json!(id));
                }
                execute(p, "instance.set", &set)?;
            }
            if let Some(next) = args.get("next_to") {
                let to = next
                    .get("id")
                    .and_then(Value::as_u64)
                    .ok_or("next_to.id is required")?;
                let side = next.get("side").and_then(Value::as_str).unwrap_or("right");
                let gap = next.get("gap").and_then(Value::as_f64).unwrap_or(0.0);
                execute(
                    p,
                    "instance.join",
                    &json!({"id": id, "to": to, "side": side, "gap": gap}),
                )?;
            }
            let position = p.instance(id)?.position;
            Ok(json!({"id": id, "position": position}))
        }
        "component.add" => {
            let name = args
                .get("name")
                .and_then(Value::as_str)
                .ok_or("name is required")?;
            let component = design::components::load()
                .into_iter()
                .find(|c| c.name == name)
                .ok_or_else(|| format!("no component “{name}” in the library"))?;
            let path = design::components::model_path(&component)
                .ok_or("no config directory for components")?;
            let model = crate::library::read(&path)?;
            let source = if component.file.is_empty() {
                path.display().to_string()
            } else {
                component.file.clone()
            };
            let position = vec3(args.get("position")).unwrap_or([0.0; 3]);
            let rotation = args.get("rotation").and_then(Value::as_f64).unwrap_or(0.0);
            let mut snapshot = Project::new(&component.name);
            snapshot.ensure_uid();
            let fid = snapshot.next_id();
            snapshot
                .objects
                .push(design::Object::Furniture(design::Furniture {
                    id: fid,
                    name: component.name.clone(),
                    kind: if component.category.is_empty() {
                        crate::i18n::t("Component")
                    } else {
                        component.category.clone()
                    },
                    source,
                    frame: Frame::IDENTITY,
                    holes: Vec::new(),
                    lo: model.lo,
                    hi: model.hi,
                }));
            let id = p.add_snapshot(
                snapshot,
                Source::default(),
                Some(&component.name),
                position,
                rotation,
            );
            Ok(json!({"id": id, "position": position}))
        }
        "instance.set" => {
            let id = u32_arg(args, "id")?;
            // Work on a copy: an impossible override must leave the project untouched.
            let mut i = p.instance(id)?.clone();
            if let Some(v) = args.get("name").and_then(Value::as_str) {
                i.name = v.into();
            }
            if let Some(v) = vec3(args.get("position")) {
                i.position = v;
            }
            if let Some(v) = args.get("rotation").and_then(Value::as_f64) {
                i.rotation = v;
            }
            if let Some(v) = args.get("cabinet").and_then(Value::as_u64) {
                i.overrides.cabinet = Some(v as u32);
            }
            if let Some(v) = args.get("width").and_then(Value::as_f64) {
                i.overrides.width = Some(v);
            }
            if let Some(v) = args.get("height").and_then(Value::as_f64) {
                i.overrides.height = Some(v);
            }
            if let Some(v) = args.get("depth").and_then(Value::as_f64) {
                i.overrides.depth = Some(v);
            }
            for (key, component) in [
                ("material", "body"),
                ("door_material", "door"),
                ("back_material", "back"),
                ("edge", "edge"),
            ] {
                if let Some(v) = args.get(key).and_then(Value::as_str) {
                    i.overrides.materials.insert(component.into(), v.into());
                }
            }
            // A field set to null clears that override.
            for (key, clear) in [
                ("width", 0),
                ("height", 1),
                ("depth", 2),
                ("material", 3),
                ("door_material", 4),
                ("back_material", 5),
                ("edge", 6),
            ] {
                if args.get(key).is_some_and(Value::is_null) {
                    match clear {
                        0 => i.overrides.width = None,
                        1 => i.overrides.height = None,
                        2 => i.overrides.depth = None,
                        3 => {
                            i.overrides.materials.remove("body");
                        }
                        4 => {
                            i.overrides.materials.remove("door");
                        }
                        5 => {
                            i.overrides.materials.remove("back");
                        }
                        _ => {
                            i.overrides.materials.remove("edge");
                        }
                    };
                }
            }
            i.resolved()?;
            let overrides = serde_json::to_value(&i.overrides).unwrap_or(Value::Null);
            *p.instance_mut(id)? = i;
            Ok(json!({"id": id, "overrides": overrides}))
        }
        "instance.reset" => {
            let id = u32_arg(args, "id")?;
            let i = p.instance_mut(id)?;
            i.overrides = Overrides::default();
            i.resolved()?;
            Ok(json!({"id": id}))
        }
        "instance.join" => {
            let id = u32_arg(args, "id")?;
            let to = u32_arg(args, "to")?;
            if id == to {
                return Err("an instance cannot be joined to itself".into());
            }
            let side = args.get("side").and_then(Value::as_str).unwrap_or("right");
            let gap = args.get("gap").and_then(Value::as_f64).unwrap_or(0.0);
            let (alo, ahi) = p
                .instance(id)?
                .bounds()?
                .ok_or("the instance has no parts")?;
            let (blo, bhi) = p.instance(to)?.bounds()?.ok_or("the target has no parts")?;
            let (dx, dz) = match side {
                "left" => (blo[0] - gap - ahi[0], 0.0),
                "right" => (bhi[0] + gap - alo[0], 0.0),
                "back" => (0.0, blo[2] - gap - ahi[2]),
                "front" => (0.0, bhi[2] + gap - alo[2]),
                _ => return Err("side must be left, right, back or front".into()),
            };
            let i = p.instance_mut(id)?;
            i.position[0] += dx;
            i.position[2] += dz;
            let position = i.position;
            Ok(json!({"id": id, "position": position}))
        }
        "instance.separate" => {
            let (id, from) = separate_pair(args)?;
            if id == from {
                return Err("an instance cannot be separated from itself".into());
            }
            let gap = match args.get("gap") {
                None | Some(Value::Null) => 1.0,
                Some(v) => v.as_f64().ok_or("gap must be a number")?,
            };
            if gap <= 0.0 {
                return Err("gap must be positive".into());
            }
            let (alo, ahi) = p
                .instance(id)?
                .bounds()?
                .ok_or("the instance has no parts")?;
            let (blo, bhi) = p
                .instance(from)?
                .bounds()?
                .ok_or("the other instance has no parts")?;
            // Only boxes that share volume can be pushed apart.
            if !(0..3).all(|k| alo[k] < bhi[k] - 1e-9 && blo[k] < ahi[k] - 1e-9) {
                return Err("the instances do not overlap: nothing to separate".into());
            }
            let axis = match args.get("axis").and_then(Value::as_str) {
                Some("x") => 0,
                Some("z") => 2,
                // The shorter push wins: the smaller overlap of the two floor axes.
                None => {
                    let overlap = |k: usize| ahi[k].min(bhi[k]) - alo[k].max(blo[k]);
                    if overlap(0) <= overlap(2) { 0 } else { 2 }
                }
                Some(_) => return Err("axis must be x or z".into()),
            };
            // Move off the other box on the nearer side, leaving `gap` clear.
            let forward = bhi[axis] - alo[axis] + gap;
            let back = blo[axis] - ahi[axis] - gap;
            let delta = if forward <= -back { forward } else { back };
            let i = p.instance_mut(id)?;
            i.position[axis] += delta;
            let position = i.position;
            Ok(
                json!({"id": id, "from": from, "axis": if axis == 0 { "x" } else { "z" }, "gap": gap, "delta": delta, "position": position}),
            )
        }
        "instance.remove" => {
            let id = u32_arg(args, "id")?;
            let n = p.instances.len();
            p.instances.retain(|i| i.id != id);
            if p.instances.len() == n {
                return Err(format!("no instance {id}"));
            }
            // A removed instance leaves every group, or a run would point at nothing.
            for g in &mut p.groups {
                g.members.retain(|m| *m != id);
            }
            Ok(json!({"removed": id}))
        }
        "instance.sync" => {
            let id = u32_arg(args, "id")?;
            p.sync(id)?;
            Ok(json!({"id": id, "updated": true}))
        }
        "instance.sync_all" => {
            let n = p.sync_all(
                args.get("only_changed")
                    .and_then(Value::as_bool)
                    .unwrap_or(true),
            )?;
            Ok(json!({"updated": n}))
        }
        "instance.status" => {
            let list: Vec<Value> = p
                .source_status()
                .into_iter()
                .map(|s| json!({"instance": s.instance, "name": s.name, "path": s.path, "state": s.state.as_str()}))
                .collect();
            Ok(json!({"instances": list}))
        }
        "instance.visible" => {
            let id = u32_arg(args, "id")?;
            let visible = bool_arg(args, "visible")?;
            p.instance_mut(id)?.visible = visible;
            Ok(json!({"id": id, "visible": visible}))
        }
        "instance.align" => {
            let ids = ids_arg(args)?;
            if ids.len() < 2 {
                return Err("align needs at least two instance ids".into());
            }
            let edge = args
                .get("edge")
                .and_then(Value::as_str)
                .ok_or("edge is required")?;
            let (axis, side) = align_side(edge)?;
            // Every box is read before anything moves: a refused id leaves the project untouched.
            let boxes = bounds_of(p, &ids)?;
            let target = match side {
                // The outermost edge of the whole selection, so the extremes never move.
                0 => boxes
                    .iter()
                    .map(|(_, b)| b.0[axis])
                    .fold(f64::MAX, f64::min),
                2 => boxes
                    .iter()
                    .map(|(_, b)| b.1[axis])
                    .fold(f64::MIN, f64::max),
                _ => {
                    let lo = boxes
                        .iter()
                        .map(|(_, b)| b.0[axis])
                        .fold(f64::MAX, f64::min);
                    let hi = boxes
                        .iter()
                        .map(|(_, b)| b.1[axis])
                        .fold(f64::MIN, f64::max);
                    (lo + hi) / 2.0
                }
            };
            let mut moved = 0;
            for (id, (lo, hi)) in &boxes {
                let at = match side {
                    0 => lo[axis],
                    2 => hi[axis],
                    _ => (lo[axis] + hi[axis]) / 2.0,
                };
                let d = target - at;
                if d.abs() > 1e-9 {
                    p.instance_mut(*id)?.position[axis] += d;
                    moved += 1;
                }
            }
            Ok(json!({"ids": ids, "edge": edge, "moved": moved}))
        }
        "instance.distribute" => {
            let ids = ids_arg(args)?;
            if ids.len() < 3 {
                return Err("distribute needs at least three instance ids".into());
            }
            let axis = match args.get("axis").and_then(Value::as_str) {
                Some("x") => 0,
                Some("z") => 2,
                _ => return Err("axis must be x or z".into()),
            };
            let gap = match args.get("gap") {
                None | Some(Value::Null) => None,
                Some(v) => Some(v.as_f64().ok_or("gap must be a number")?),
            };
            if gap.is_some_and(|g| g < 0.0) {
                return Err("gap must not be negative".into());
            }
            let boxes = bounds_of(p, &ids)?;
            // The run reads left to right (back to front), so a moved instance never closes on itself.
            let mut order = boxes.clone();
            order.sort_by(|a, b| a.1.0[axis].total_cmp(&b.1.0[axis]));
            let step = match gap {
                Some(g) => g,
                None => {
                    let start = order
                        .iter()
                        .map(|(_, b)| b.0[axis])
                        .fold(f64::MAX, f64::min);
                    let end = order
                        .iter()
                        .map(|(_, b)| b.1[axis])
                        .fold(f64::MIN, f64::max);
                    let used: f64 = order.iter().map(|(_, b)| b.1[axis] - b.0[axis]).sum();
                    let free = end - start - used;
                    if free < -1e-6 {
                        return Err("the instances overlap between the outermost two: pass a gap or move them apart".into());
                    }
                    free / (order.len() - 1) as f64
                }
            };
            let mut cursor = order[0].1.0[axis];
            let mut moved = 0;
            for (k, (id, (lo, hi))) in order.iter().enumerate() {
                // The outermost two stay put; the copies between them take the even steps.
                let at = if k == 0 { lo[axis] } else { cursor };
                let d = at - lo[axis];
                if d.abs() > 1e-9 {
                    p.instance_mut(*id)?.position[axis] += d;
                    moved += 1;
                }
                cursor = at + (hi[axis] - lo[axis]) + step;
            }
            Ok(json!({"ids": ids, "axis": args.get("axis"), "gap": step, "moved": moved}))
        }
        "instance.duplicate" => {
            let id = u32_arg(args, "id")?;
            let src = p.instance(id)?.clone();
            let position = match args.get("position") {
                None | Some(Value::Null) => src.position,
                Some(_) => vec3_arg(args, "position")?,
            };
            let rotation = args
                .get("rotation")
                .and_then(Value::as_f64)
                .unwrap_or(src.rotation);
            let new_id = p.next_id();
            p.instances.push(Instance {
                id: new_id,
                name: src.name,
                source: src.source,
                snapshot: src.snapshot,
                position,
                rotation,
                visible: src.visible,
                overrides: src.overrides,
            });
            Ok(json!({"id": new_id}))
        }
        "instance.array" => {
            let id = u32_arg(args, "id")?;
            let rows = count_arg(args, "rows")?;
            let cols = count_arg(args, "cols")?;
            if rows * cols <= 1 {
                return Err("an array needs rows × cols greater than one".into());
            }
            let dx = args.get("dx").and_then(Value::as_f64).unwrap_or(0.0);
            let dz = args.get("dz").and_then(Value::as_f64).unwrap_or(0.0);
            // A zero step would pile the copies on top of each other: refuse the whole array.
            if cols > 1 && dx == 0.0 {
                return Err("cols greater than one needs a non-zero dx".into());
            }
            if rows > 1 && dz == 0.0 {
                return Err("rows greater than one needs a non-zero dz".into());
            }
            let src = p.instance(id)?.clone();
            let mut ids = Vec::with_capacity((rows * cols - 1) as usize);
            for row in 0..rows {
                for col in 0..cols {
                    if row == 0 && col == 0 {
                        continue;
                    }
                    let new_id = p.next_id();
                    let position = [
                        src.position[0] + dx * col as f64,
                        src.position[1],
                        src.position[2] + dz * row as f64,
                    ];
                    p.instances.push(Instance {
                        id: new_id,
                        name: format!("{} {}-{}", src.name, row + 1, col + 1),
                        source: src.source.clone(),
                        snapshot: src.snapshot.clone(),
                        position,
                        rotation: src.rotation,
                        visible: src.visible,
                        overrides: src.overrides.clone(),
                    });
                    ids.push(new_id);
                }
            }
            Ok(json!({"ids": ids, "count": ids.len()}))
        }
        "instance.move_group" => {
            let group = u32_arg(args, "group")?;
            let delta = vec3_arg(args, "delta")?;
            let members = p.group(group)?.members.clone();
            if members.is_empty() {
                return Err(format!("group {group} has no members"));
            }
            // Every member is resolved before the first one moves.
            for id in &members {
                p.instance(*id)?;
            }
            for id in &members {
                let i = p.instance_mut(*id)?;
                i.position = add(i.position, delta);
            }
            Ok(json!({"group": group, "moved": members.len()}))
        }
        "wall.add" => {
            let points = points_arg(args, "points")?;
            let height = f64_arg(args, "height")?;
            let thickness = f64_arg(args, "thickness")?;
            let id = p.next_id();
            let wall = Wall {
                id,
                name: args
                    .get("name")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .into(),
                points,
                height,
                thickness,
                material: args
                    .get("material")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .into(),
                base: args.get("base").and_then(Value::as_f64).unwrap_or(0.0),
                visible: true,
                baseboard: baseboard_arg(args.get("baseboard"))?,
                openings: openings_arg(args.get("openings"))?,
            };
            // An opening that does not fit refuses the whole wall.
            validate_openings(&wall)?;
            p.walls.push(wall);
            Ok(json!({"id": id}))
        }
        "wall.set" => {
            let id = u32_arg(args, "id")?;
            // Work on a copy: an opening that no longer fits must leave the wall as it was.
            let mut w = p.wall_mut(id)?.clone();
            if args.get("points").is_some() {
                w.points = points_arg(args, "points")?;
            }
            if let Some(v) = args.get("height").and_then(Value::as_f64) {
                w.height = v;
            }
            if let Some(v) = args.get("thickness").and_then(Value::as_f64) {
                w.thickness = v;
            }
            if let Some(v) = args.get("material").and_then(Value::as_str) {
                w.material = v.into();
            }
            if let Some(v) = args.get("base").and_then(Value::as_f64) {
                w.base = v;
            }
            if let Some(v) = args.get("name").and_then(Value::as_str) {
                w.name = v.into();
            }
            // A baseboard object replaces the old one; null clears it.
            if args.get("baseboard").is_some() {
                w.baseboard = baseboard_arg(args.get("baseboard"))?;
            }
            // A list of openings replaces them; null clears them.
            if args.get("openings").is_some() {
                w.openings = openings_arg(args.get("openings"))?;
            }
            validate_openings(&w)?;
            *p.wall_mut(id)? = w;
            Ok(json!({"id": id}))
        }
        "wall.remove" => {
            let id = u32_arg(args, "id")?;
            let n = p.walls.len();
            p.walls.retain(|w| w.id != id);
            if p.walls.len() == n {
                return Err(format!("no wall {id}"));
            }
            Ok(json!({"removed": id}))
        }
        "wall.visible" => {
            let id = u32_arg(args, "id")?;
            let visible = bool_arg(args, "visible")?;
            p.wall_mut(id)?.visible = visible;
            Ok(json!({"id": id, "visible": visible}))
        }
        "floor.add" => {
            let points = points_arg(args, "points")?;
            let thickness = f64_arg(args, "thickness")?;
            let id = p.next_id();
            p.floors.push(Floor {
                id,
                name: args
                    .get("name")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .into(),
                points,
                thickness,
                material: args
                    .get("material")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .into(),
                top: args.get("top").and_then(Value::as_f64).unwrap_or(0.0),
                visible: true,
            });
            Ok(json!({"id": id}))
        }
        "floor.set" => {
            let id = u32_arg(args, "id")?;
            let f = p.floor_mut(id)?;
            if args.get("points").is_some() {
                f.points = points_arg(args, "points")?;
            }
            if let Some(v) = args.get("thickness").and_then(Value::as_f64) {
                f.thickness = v;
            }
            if let Some(v) = args.get("material").and_then(Value::as_str) {
                f.material = v.into();
            }
            if let Some(v) = args.get("top").and_then(Value::as_f64) {
                f.top = v;
            }
            if let Some(v) = args.get("name").and_then(Value::as_str) {
                f.name = v.into();
            }
            Ok(json!({"id": id}))
        }
        "floor.remove" => {
            let id = u32_arg(args, "id")?;
            let n = p.floors.len();
            p.floors.retain(|f| f.id != id);
            if p.floors.len() == n {
                return Err(format!("no floor {id}"));
            }
            Ok(json!({"removed": id}))
        }
        "floor.visible" => {
            let id = u32_arg(args, "id")?;
            let visible = bool_arg(args, "visible")?;
            p.floor_mut(id)?.visible = visible;
            Ok(json!({"id": id, "visible": visible}))
        }
        "ceiling.add" => {
            if p.ceiling.is_some() {
                return Err(
                    "the project already has a ceiling: use ceiling.set or ceiling.remove".into(),
                );
            }
            let height = f64_arg(args, "height")?;
            let thickness = f64_arg(args, "thickness")?;
            if height <= 0.0 || thickness <= 0.0 {
                return Err("height and thickness must be positive".into());
            }
            let id = p.next_id();
            p.ceiling = Some(Ceiling {
                id,
                name: args
                    .get("name")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .into(),
                height,
                thickness,
                material: args
                    .get("material")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .into(),
            });
            Ok(json!({"id": id}))
        }
        "ceiling.set" => {
            let id = u32_arg(args, "id")?;
            let mut c = p.ceiling.clone().ok_or("the project has no ceiling")?;
            if c.id != id {
                return Err(format!("no ceiling {id}"));
            }
            if let Some(v) = args.get("height").and_then(Value::as_f64) {
                if v <= 0.0 {
                    return Err("height must be positive".into());
                }
                c.height = v;
            }
            if let Some(v) = args.get("thickness").and_then(Value::as_f64) {
                if v <= 0.0 {
                    return Err("thickness must be positive".into());
                }
                c.thickness = v;
            }
            if let Some(v) = args.get("material").and_then(Value::as_str) {
                c.material = v.into();
            }
            if let Some(v) = args.get("name").and_then(Value::as_str) {
                c.name = v.into();
            }
            p.ceiling = Some(c);
            Ok(json!({"id": id}))
        }
        "ceiling.remove" => {
            let id = u32_arg(args, "id")?;
            let Some(c) = p.ceiling.as_ref() else {
                return Err(format!("no ceiling {id}"));
            };
            if c.id != id {
                return Err(format!("no ceiling {id}"));
            }
            p.ceiling = None;
            Ok(json!({"removed": id}))
        }
        "group.add" => {
            let members = members_arg(args.get("members"))?;
            validate_members(p, &members)?;
            let id = p.next_id();
            p.groups.push(Group {
                id,
                name: args
                    .get("name")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .into(),
                members,
                visible: args.get("visible").and_then(Value::as_bool).unwrap_or(true),
            });
            Ok(json!({"id": id}))
        }
        "group.set" => {
            let id = u32_arg(args, "id")?;
            // Validated before the group is touched: a refused member list leaves it as it was.
            let members = if args.get("members").is_some() {
                let m = members_arg(args.get("members"))?;
                validate_members(p, &m)?;
                Some(m)
            } else {
                None
            };
            let g = p.group_mut(id)?;
            if let Some(v) = args.get("name").and_then(Value::as_str) {
                g.name = v.into();
            }
            if let Some(m) = members {
                g.members = m;
            }
            if let Some(v) = args.get("visible").and_then(Value::as_bool) {
                g.visible = v;
            }
            Ok(json!({"id": id}))
        }
        "group.remove" => {
            let id = u32_arg(args, "id")?;
            let n = p.groups.len();
            p.groups.retain(|g| g.id != id);
            if p.groups.len() == n {
                return Err(format!("no group {id}"));
            }
            Ok(json!({"removed": id}))
        }
        "group.list" => Ok(json!({"groups": p.groups})),
        "run.countertop" => {
            let group_id = u32_arg(args, "group")?;
            let material = args
                .get("material")
                .and_then(Value::as_str)
                .filter(|m| !m.is_empty())
                .ok_or("material is required")?
                .to_string();
            let thickness = args
                .get("thickness")
                .and_then(Value::as_f64)
                .unwrap_or(30.0);
            let overhang = args.get("overhang").and_then(Value::as_f64).unwrap_or(0.0);
            if thickness <= 0.0 {
                return Err("thickness must be positive".into());
            }
            if overhang < 0.0 {
                return Err("overhang must not be negative".into());
            }
            let group = p.group(group_id)?.clone();
            let boxes = bounds_of(p, &group.members)?;
            let (lo, hi) =
                union(boxes.iter().map(|(_, b)| *b)).ok_or("the group has no members to cover")?;
            let size = [
                hi[0] - lo[0] + 2.0 * overhang,
                thickness,
                hi[2] - lo[2] + 2.0 * overhang,
            ];
            if size.iter().any(|v| *v <= 0.0) {
                return Err("the group bounds leave no countertop area".into());
            }
            let name = run_part_name(args, "Countertop", &group);
            let origin = [lo[0] - overhang, hi[1], lo[2] - overhang];
            let id = upsert_run_part(
                p,
                RunPartKind::Countertop,
                group_id,
                name,
                material,
                origin,
                size,
            );
            Ok(json!({"id": id, "origin": origin, "size": size}))
        }
        "run.plinth" => {
            let group_id = u32_arg(args, "group")?;
            let material = args
                .get("material")
                .and_then(Value::as_str)
                .filter(|m| !m.is_empty())
                .ok_or("material is required")?
                .to_string();
            let group = p.group(group_id)?.clone();
            let boxes = bounds_of(p, &group.members)?;
            let (lo, hi) = union(boxes.iter().map(|(_, b)| *b))
                .ok_or("the group has no members to stand on")?;
            let height = match args.get("height") {
                None | Some(Value::Null) => lo[1],
                Some(v) => v.as_f64().ok_or("height must be a number")?,
            };
            if height <= 0.0 {
                return Err("the run sits on the floor: pass a plinth height".into());
            }
            if height > lo[1] + 1e-9 {
                return Err("the plinth height is taller than the space below the run".into());
            }
            let thickness = p
                .materials()?
                .into_iter()
                .find(|m| m.name == material)
                .map_or(18.0, |m| m.thickness);
            if thickness <= 0.0 {
                return Err("the plinth material has no thickness".into());
            }
            let depth = hi[2] - lo[2];
            if thickness > depth {
                return Err("the plinth material is thicker than the run is deep".into());
            }
            let origin = [lo[0], lo[1] - height, hi[2] - thickness];
            let size = [hi[0] - lo[0], height, thickness];
            let name = run_part_name(args, "Plinth", &group);
            let id = upsert_run_part(
                p,
                RunPartKind::Plinth,
                group_id,
                name,
                material,
                origin,
                size,
            );
            Ok(json!({"id": id, "origin": origin, "size": size}))
        }
        "project.validate" => {
            let collisions = p.collisions(1.0)?;
            let clearance = p.clearance(1.0)?;
            let status = p.source_status();
            let changed: Vec<u32> = status
                .iter()
                .filter(|s| s.state == SourceState::Changed)
                .map(|s| s.instance)
                .collect();
            Ok(
                json!({"collisions": collisions, "clearance": clearance, "changed": changed, "instances": p.instances.len(), "walls": p.walls.len(), "floors": p.floors.len()}),
            )
        }
        "cut.plan" => {
            let groups = p.cut_groups()?;
            Ok(json!({
                "groups": groups,
                "parts": groups.iter().map(|g| g.qty).sum::<usize>(),
                "area": groups.iter().map(|g| g.length * g.width * g.qty as f64).sum::<f64>() / 1e6,
            }))
        }
        "cut.run" => {
            let params = params_arg(args)?;
            let name = args
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or("Cut run");
            let id = p.cut_run_with(crate::cut::engine_arg(args)?, name, params)?;
            let run = p.cut.get(id).ok_or("the run disappeared")?;
            Ok(run.summary())
        }
        "cut.history" => {
            let runs: Vec<Value> = p.cut.runs.iter().map(|r| r.summary()).collect();
            Ok(json!({"runs": runs, "selected": p.cut.selected}))
        }
        "cut.select" => {
            let id = u32_arg(args, "id")?;
            p.cut.select(id)?;
            Ok(json!({"selected": id}))
        }
        "cut.remove" => {
            let id = u32_arg(args, "id")?;
            if !p.cut.remove(id) {
                return Err(format!("no cut run {id}"));
            }
            Ok(json!({"removed": id}))
        }
        "cut.refresh" => {
            let groups = p.cut_groups()?;
            let sheets = crate::cut::sheet_map(
                &p.materials()?,
                p.cut.runs.first().map_or(
                    crate::nest::Params {
                        sheet: (2800.0, 2070.0),
                        kerf: 5.0,
                        trim: 10.0,
                    },
                    |r| r.params,
                ),
            );
            p.cut.refresh(&groups, &sheets);
            Ok(json!({"runs": p.cut.runs.len()}))
        }
        "budget.get" => {
            let b = p.budget()?;
            Ok(json!({"budget": b, "prices": p.prices}))
        }
        "budget.set_price" => {
            let kind = budget_kind(args)?;
            let name = args
                .get("name")
                .and_then(Value::as_str)
                .ok_or("name is required")?;
            let price = args
                .get("price")
                .and_then(Value::as_f64)
                .ok_or("price is required")?;
            p.prices.insert(crate::budget::key(kind, name), price);
            Ok(json!({"prices": p.prices}))
        }
        "budget.clear_price" => {
            let kind = budget_kind(args)?;
            let name = args
                .get("name")
                .and_then(Value::as_str)
                .ok_or("name is required")?;
            p.prices.remove(&crate::budget::key(kind, name));
            Ok(json!({"prices": p.prices}))
        }
        "project.info" => Ok(json!({
            "name": p.name,
            "client": p.client,
            "notes": p.notes,
            "instances": p.instances.len(),
            "walls": p.walls.len(),
            "floors": p.floors.len(),
            "groups": p.groups.len(),
            "ceiling": p.ceiling.is_some(),
            "run_parts": p.run_parts.len(),
            "bounds": p.bounds()?,
        })),
        _ => Err(format!("unknown project command “{command}”")),
    }
}

fn u32_arg(v: &Value, key: &str) -> Result<u32, String> {
    v.get(key)
        .and_then(Value::as_u64)
        .map(|n| n as u32)
        .ok_or_else(|| format!("{key} is required"))
}

fn f64_arg(v: &Value, key: &str) -> Result<f64, String> {
    v.get(key)
        .and_then(Value::as_f64)
        .ok_or_else(|| format!("{key} is required"))
}

fn bool_arg(v: &Value, key: &str) -> Result<bool, String> {
    v.get(key)
        .and_then(Value::as_bool)
        .ok_or_else(|| format!("{key} is required"))
}

fn members_arg(v: Option<&Value>) -> Result<Vec<u32>, String> {
    let Some(v) = v else {
        return Ok(Vec::new());
    };
    if v.is_null() {
        return Ok(Vec::new());
    }
    let a = v
        .as_array()
        .ok_or("members must be a list of instance ids")?;
    a.iter()
        .map(|n| {
            n.as_u64()
                .map(|n| n as u32)
                .ok_or_else(|| "members: every id is a number".to_string())
        })
        .collect()
}

/// Instance ids of a command argument: a non-empty list, no duplicates.
fn ids_arg(v: &Value) -> Result<Vec<u32>, String> {
    let a = v
        .get("ids")
        .and_then(Value::as_array)
        .ok_or("ids is required")?;
    let mut out: Vec<u32> = Vec::with_capacity(a.len());
    for n in a {
        let id = n.as_u64().ok_or("ids: every id is a number")? as u32;
        if out.contains(&id) {
            return Err(format!("instance {id} is listed twice"));
        }
        out.push(id);
    }
    if out.is_empty() {
        return Err("ids is empty".into());
    }
    Ok(out)
}

/// A whole number from 1 to 20; a missing argument is 1.
fn count_arg(v: &Value, key: &str) -> Result<u32, String> {
    let Some(x) = v.get(key) else { return Ok(1) };
    let n = x
        .as_u64()
        .ok_or_else(|| format!("{key} must be a whole number"))?;
    if !(1..=20).contains(&n) {
        return Err(format!("{key} must be between 1 and 20"));
    }
    Ok(n as u32)
}

/// Bounds of the listed instances, in list order. Every id and every box is checked first.
fn bounds_of(p: &Assembly, ids: &[u32]) -> Result<Vec<(u32, Bounds)>, String> {
    ids.iter()
        .map(|id| {
            let i = p.instance(*id)?;
            let b = i
                .bounds()?
                .ok_or_else(|| format!("“{}” has no parts", i.name))?;
            Ok((*id, b))
        })
        .collect()
}

/// Axis and side of an `instance.align` edge: 0 is the low face, 1 the centre and 2 the high face.
fn align_side(edge: &str) -> Result<(usize, u8), String> {
    Ok(match edge {
        "left" => (0, 0),
        "center_x" => (0, 1),
        "right" => (0, 2),
        "bottom" => (1, 0),
        "center_y" => (1, 1),
        "top" => (1, 2),
        "back" => (2, 0),
        "center_z" => (2, 1),
        "front" => (2, 2),
        _ => return Err(
            "edge must be left, right, center_x, back, front, center_z, bottom, top or center_y"
                .into(),
        ),
    })
}

fn validate_members(p: &Assembly, members: &[u32]) -> Result<(), String> {
    for (k, id) in members.iter().enumerate() {
        if !p.instances.iter().any(|i| i.id == *id) {
            return Err(format!("no instance {id} for group member"));
        }
        if members[..k].contains(id) {
            return Err(format!("instance {id} is listed twice"));
        }
    }
    Ok(())
}

/// A 3-vector argument: three numbers, refused rather than defaulted when it is malformed.
fn vec3_arg(v: &Value, key: &str) -> Result<[f64; 3], String> {
    let a = v
        .get(key)
        .and_then(Value::as_array)
        .filter(|a| a.len() == 3)
        .ok_or_else(|| format!("{key} must be [x, y, z]"))?;
    let mut out = [0.0; 3];
    for (k, x) in a.iter().enumerate() {
        out[k] = x
            .as_f64()
            .ok_or_else(|| format!("{key}: every value is a number"))?;
    }
    Ok(out)
}

fn vec3(v: Option<&Value>) -> Option<[f64; 3]> {
    let a = v?.as_array()?;
    (a.len() == 3).then(|| {
        [
            a[0].as_f64().unwrap_or(0.0),
            a[1].as_f64().unwrap_or(0.0),
            a[2].as_f64().unwrap_or(0.0),
        ]
    })
}

fn params_arg(v: &Value) -> Result<crate::nest::Params, String> {
    let sheet = v.get("sheet").and_then(Value::as_array).and_then(|a| {
        if a.len() == 2 {
            Some((a[0].as_f64()?, a[1].as_f64()?))
        } else {
            None
        }
    });
    let p = crate::nest::Params {
        sheet: sheet.unwrap_or((2800.0, 2070.0)),
        kerf: v.get("kerf").and_then(Value::as_f64).unwrap_or(5.0),
        trim: v.get("trim").and_then(Value::as_f64).unwrap_or(10.0),
    };
    if !p.is_valid() {
        return Err(
            "the sheet must have a positive size and the kerf and trim cannot be negative".into(),
        );
    }
    Ok(p)
}

fn budget_kind(v: &Value) -> Result<crate::budget::Kind, String> {
    match v.get("kind").and_then(Value::as_str) {
        Some("board" | "material") => Ok(crate::budget::Kind::Board),
        Some("edge") => Ok(crate::budget::Kind::Edge),
        Some("hardware") => Ok(crate::budget::Kind::Hardware),
        Some("cut") => Ok(crate::budget::Kind::Cut),
        _ => Err("kind must be board, edge, hardware or cut".into()),
    }
}

fn points_arg(v: &Value, key: &str) -> Result<Vec<[f64; 2]>, String> {
    let a = v
        .get(key)
        .and_then(Value::as_array)
        .ok_or_else(|| format!("{key} is required"))?;
    a.iter()
        .map(|p| {
            let p = p
                .as_array()
                .filter(|p| p.len() == 2)
                .ok_or_else(|| format!("{key}: every point is [x, z]"))?;
            Ok([
                p[0].as_f64()
                    .ok_or_else(|| format!("{key}: not a number"))?,
                p[1].as_f64()
                    .ok_or_else(|| format!("{key}: not a number"))?,
            ])
        })
        .collect()
}

/// `baseboard` argument: absent or null is none, otherwise a positive board.
fn baseboard_arg(v: Option<&Value>) -> Result<Option<Baseboard>, String> {
    let Some(v) = v else { return Ok(None) };
    if v.is_null() {
        return Ok(None);
    }
    if v.as_object().is_none() {
        return Err("baseboard must be {height, thickness, material?}".into());
    }
    let height = v
        .get("height")
        .and_then(Value::as_f64)
        .ok_or("baseboard.height is required")?;
    let thickness = v
        .get("thickness")
        .and_then(Value::as_f64)
        .ok_or("baseboard.thickness is required")?;
    if height <= 0.0 || thickness <= 0.0 {
        return Err("baseboard height and thickness must be positive".into());
    }
    Ok(Some(Baseboard {
        height,
        thickness,
        material: v
            .get("material")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .into(),
    }))
}

/// `openings` argument: absent or null is none, otherwise a list of holes.
fn openings_arg(v: Option<&Value>) -> Result<Vec<Opening>, String> {
    let Some(v) = v else { return Ok(Vec::new()) };
    if v.is_null() {
        return Ok(Vec::new());
    }
    let a = v
        .as_array()
        .ok_or("openings must be a list of {kind, at, width, height, sill?}")?;
    a.iter().map(opening_arg).collect()
}

/// One opening: a door unless the kind says window, and a sill on the floor unless one is given.
fn opening_arg(v: &Value) -> Result<Opening, String> {
    if v.as_object().is_none() {
        return Err("an opening is {kind?, at, width, height, sill?}".into());
    }
    let kind = match v.get("kind").and_then(Value::as_str) {
        None | Some("door") => OpeningKind::Door,
        Some("window") => OpeningKind::Window,
        Some(other) => {
            return Err(format!(
                "opening kind must be door or window, not “{other}”"
            ));
        }
    };
    let number = |key: &str| {
        v.get(key)
            .and_then(Value::as_f64)
            .ok_or_else(|| format!("opening {key} is required"))
    };
    Ok(Opening {
        kind,
        at: number("at")?,
        width: number("width")?,
        height: number("height")?,
        sill: v.get("sill").and_then(Value::as_f64).unwrap_or(0.0),
    })
}

/// Instances of `instance.separate`: the one to move and the one to clear, as `{id, from}` or `{ids: [moving, fixed]}`.
fn separate_pair(v: &Value) -> Result<(u32, u32), String> {
    if v.get("ids").is_some() {
        let ids = ids_arg(v)?;
        if ids.len() != 2 {
            return Err("instance.separate takes exactly two ids".into());
        }
        return Ok((ids[0], ids[1]));
    }
    Ok((u32_arg(v, "id")?, u32_arg(v, "from")?))
}

/// Default generated name: the requested one, or the group's name (or id).
fn run_part_name(args: &Value, kind: &str, group: &Group) -> String {
    args.get("name")
        .and_then(Value::as_str)
        .filter(|n| !n.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| {
            if group.name.is_empty() {
                format!("{kind} {}", group.id)
            } else {
                format!("{kind} {}", group.name)
            }
        })
}

/// Replaces a generated part with the same kind, group and name; a new one gets a fresh id.
fn upsert_run_part(
    p: &mut Assembly,
    kind: RunPartKind,
    group: u32,
    name: String,
    material: String,
    origin: [f64; 3],
    size: [f64; 3],
) -> u32 {
    if let Some(r) = p
        .run_parts
        .iter_mut()
        .find(|r| r.kind == kind && r.group == group && r.name == name)
    {
        r.material = material;
        r.origin = origin;
        r.size = size;
        return r.id;
    }
    let id = p.next_id();
    p.run_parts.push(RunPart {
        id,
        name,
        kind,
        group,
        material,
        origin,
        size,
    });
    id
}

/// Commands of a project document, for `--help` and MCP.
pub const COMMANDS: &[(&str, &str)] = &[
    ("project.get", "the whole project document as JSON"),
    (
        "project.metadata",
        "{name?, client?, notes?} — project title, client and notes",
    ),
    (
        "instance.add",
        "{path, name?, position?: [x,y,z], rotation?, next_to?: {id, side: left|right|back|front, gap?}, overrides: width?, height?, depth?, material?, door_material?, back_material?, edge?} — place a .cabprt as a frozen snapshot, optionally overriding it and placing it against another instance",
    ),
    (
        "instance.set",
        "{id, name?, position?, rotation?, cabinet?, width?, height?, depth?, material?, door_material?, back_material?, edge?} — instance overrides; null clears one",
    ),
    (
        "component.add",
        "{name, position?: [x,y,z], rotation?: degrees} → {id} — place a 3D component from the global component library in the room as an instance",
    ),
    ("instance.reset", "{id} — drop every override"),
    (
        "instance.join",
        "{id, to, side: left|right|back|front, gap?: mm} — align an instance against another one",
    ),
    (
        "instance.separate",
        "{id, from, axis?: x|z, gap?: 1} — push an overlapping instance off another along the smaller floor axis; {ids: [moving, fixed]} works too",
    ),
    ("instance.remove", "{id}"),
    (
        "instance.sync",
        "{id} — update the snapshot from its source part, keeping overrides",
    ),
    ("instance.sync_all", "{only_changed?: true}"),
    ("instance.status", "— embedded snapshot vs source file"),
    (
        "instance.visible",
        "{id, visible} — show or hide a placed part",
    ),
    (
        "instance.align",
        "{ids: [instances], edge: left|right|center_x|back|front|center_z|bottom|top|center_y} — align the bounding boxes on that edge or centre",
    ),
    (
        "instance.distribute",
        "{ids: [at least three], axis: x|z, gap?: mm} — even gaps between the outermost two, or a fixed gap from the first",
    ),
    (
        "instance.duplicate",
        "{id, position?: [x,y,z], rotation?} — copy an instance with its snapshot, source and overrides",
    ),
    (
        "instance.array",
        "{id, rows?: 1…20, cols?: 1…20, dx, dz} — grid of copies along X and Z; returns the new ids",
    ),
    (
        "instance.move_group",
        "{group, delta: [x,y,z]} — move every member of an explicit group",
    ),
    (
        "wall.add",
        "{points: [[x,z],…], height, thickness, material?, name?, base?, baseboard?: {height, thickness, material?}, openings?: [{kind?: door|window, at, width, height, sill?}]}",
    ),
    (
        "wall.set",
        "{id, points?, height?, thickness?, material?, name?, base?, baseboard?, openings?} — baseboard: null clears it; openings: null clears them",
    ),
    ("wall.remove", "{id}"),
    ("wall.visible", "{id, visible} — show or hide a wall"),
    (
        "floor.add",
        "{points: [[x,z],…], thickness, material?, name?, top?}",
    ),
    (
        "floor.set",
        "{id, points?, thickness?, material?, name?, top?}",
    ),
    ("floor.remove", "{id}"),
    ("floor.visible", "{id, visible} — show or hide a floor"),
    (
        "ceiling.add",
        "{name?, height, thickness, material?} — ceiling slab over the room",
    ),
    ("ceiling.set", "{id, name?, height?, thickness?, material?}"),
    ("ceiling.remove", "{id}"),
    (
        "group.add",
        "{name?, members?: [instance ids], visible?: true} — explicit group of instances",
    ),
    (
        "group.set",
        "{id, name?, members?, visible?} — members: null clears the list",
    ),
    ("group.remove", "{id}"),
    ("group.list", "— groups with their members"),
    (
        "run.countertop",
        "{group, material, thickness?: 30, overhang?: 0, name?} — countertop over the group bounds; a repeated call replaces it",
    ),
    (
        "run.plinth",
        "{group, material, height?, name?} — continuous plinth below the group bounds; a repeated call replaces it",
    ),
    (
        "project.validate",
        "— overlaps, door and drawer clearances, and changed sources",
    ),
    ("project.info", "— counts, groups and bounds"),
    ("cut.plan", "— consolidated cut list"),
    (
        "cut.run",
        "{name?, engine?: \"optimizer\" | \"greedy\", sheet?: [length, width], kerf?, trim?} → run summary",
    ),
    ("cut.history", "— runs and the selected one"),
    ("cut.select", "{id}"),
    ("cut.remove", "{id}"),
    ("cut.refresh", "— re-nest kept runs after the parts changed"),
    ("budget.get", "— boards, edges and hardware with prices"),
    (
        "budget.set_price",
        "{kind: board|edge|hardware, name, price}",
    ),
    ("budget.clear_price", "{kind, name}"),
];

/// Rotates a box around Y and moves it to project coordinates.
fn rotate_bounds(
    lo: [f64; 3],
    hi: [f64; 3],
    origin: [f64; 3],
    degrees: f64,
) -> ([f64; 3], [f64; 3]) {
    let a = degrees.to_radians();
    let (s, c) = (a.sin(), a.cos());
    let rot = |v: [f64; 3]| [v[0] * c + v[2] * s, v[1], -v[0] * s + v[2] * c];
    let mut out_lo = [f64::MAX; 3];
    let mut out_hi = [f64::MIN; 3];
    for x in [lo[0], hi[0]] {
        for y in [lo[1], hi[1]] {
            for z in [lo[2], hi[2]] {
                let p = add(rot([x, y, z]), origin);
                for k in 0..3 {
                    out_lo[k] = out_lo[k].min(p[k]);
                    out_hi[k] = out_hi[k].max(p[k]);
                }
            }
        }
    }
    (out_lo, out_hi)
}

/// Boxes of a wall segment in project coordinates, one per segment.
fn wall_boxes(w: &Wall) -> Vec<ClearanceBox> {
    let name = if w.name.is_empty() {
        format!("Wall {}", w.id)
    } else {
        w.name.clone()
    };
    let half = w.thickness / 2.0;
    w.points
        .windows(2)
        .map(|pair| {
            let (a, b) = (pair[0], pair[1]);
            let lo = [a[0].min(b[0]) - half, w.base, a[1].min(b[1]) - half];
            let hi = [
                a[0].max(b[0]) + half,
                w.base + w.height,
                a[1].max(b[1]) + half,
            ];
            (name.clone(), lo, hi)
        })
        .collect()
}

/// A labelled box in project coordinates: what it is, lower corner, upper corner.
pub type ClearanceBox = (String, [f64; 3], [f64; 3]);

/// An instance's id, name and bounding box.
type InstanceBounds = (u32, String, [f64; 3], [f64; 3]);

/// Two axis-aligned boxes overlap by more than `tolerance`.
fn boxes_overlap(a: [f64; 3], b: [f64; 3], c: [f64; 3], d: [f64; 3], tolerance: f64) -> bool {
    (0..3).all(|j| a[j] < d[j] - tolerance && c[j] < b[j] - tolerance)
}

impl Instance {
    /// Door swing and drawer pull boxes, in project coordinates: (what, lower corner, upper corner).
    pub fn clearance_boxes(&self) -> Result<Vec<ClearanceBox>, String> {
        let p = self.resolved()?;
        let mut out = Vec::new();
        for c in &p.cabinets {
            let fronts =
                crate::design::fronts::list(&p, c).map_err(|e| format!("“{}”: {e}", self.name))?;
            let drawer_depth = c
                .drawer_depth
                .unwrap_or(((c.depth - 10.0) / 50.0).floor() * 50.0)
                .max(250.0);
            for f in fronts {
                let (label, lo, hi) = match f.kind {
                    design::FrontKind::Door => (
                        format!("the {:.0} mm door", f.w),
                        add([f.x, f.y, f.z], c.back_origin()),
                        add([f.x + f.w, f.y + f.h, f.z + f.w], c.back_origin()),
                    ),
                    design::FrontKind::Drawer => (
                        format!("the {:.0} mm drawer", f.h),
                        add([f.x, f.y, f.z], c.back_origin()),
                        add([f.x + f.w, f.y + f.h, f.z + drawer_depth], c.back_origin()),
                    ),
                };
                let (lo, hi) = rotate_bounds(lo, hi, self.position, self.rotation);
                out.push((label, lo, hi));
            }
        }
        Ok(out)
    }
}

impl Assembly {
    /// Doors that cannot swing and drawers that cannot pull out, because a wall or another
    /// instance is in the way. Conservative: a door needs a square of its width in front.
    pub fn clearance(&self, tolerance: f64) -> Result<Vec<String>, String> {
        let walls: Vec<ClearanceBox> = self
            .walls
            .iter()
            .filter(|w| w.visible)
            .flat_map(wall_boxes)
            .collect();
        let bounds: Vec<InstanceBounds> = self
            .instances
            .iter()
            .filter(|i| i.visible)
            .map(|i| {
                let (lo, hi) = i
                    .bounds()?
                    .ok_or_else(|| format!("“{}” has no parts", i.name))?;
                Ok((i.id, i.name.clone(), lo, hi))
            })
            .collect::<Result<_, String>>()?;
        let mut out = Vec::new();
        for i in self.instances.iter().filter(|i| i.visible) {
            for (label, lo, hi) in i.clearance_boxes()? {
                for (name, wlo, whi) in &walls {
                    if boxes_overlap(lo, hi, *wlo, *whi, tolerance) {
                        out.push(format!(
                            "“{}”: {label} cannot open — “{name}” is in the way",
                            i.name
                        ));
                    }
                }
                for (id, name, blo, bhi) in &bounds {
                    if *id != i.id && boxes_overlap(lo, hi, *blo, *bhi, tolerance) {
                        out.push(format!(
                            "“{}”: {label} cannot open — “{name}” is in the way",
                            i.name
                        ));
                    }
                }
            }
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    pub(super) fn scratch(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "cabinetcraft-project-{name}-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// A valid part file with one 600 mm base cabinet.
    pub(super) fn part(dir: &std::path::Path, width: f64) -> std::path::PathBuf {
        let mut s = crate::design::Session::new(Project::new("Base 600"));
        s.execute(
            "material.add",
            &json!({"name": "Board", "thickness": 18.0, "price": 25.0}),
        )
        .unwrap();
        s.execute("cabinet.add", &json!({"width": width, "height": 720.0, "depth": 560.0, "material": "Board", "doors": 1, "position": [0.0, 0.0, 560.0]})).unwrap();
        let file = dir.join("base.cabprt");
        crate::write(&file, s.project.save()).unwrap();
        file
    }

    #[test]
    fn instance_overrides_do_not_touch_the_source() {
        let dir = scratch("override");
        let file = part(&dir, 600.0);
        let mut a = Assembly::new("Kitchen", "García");
        let id = a.add(&file, None, [0.0, 0.0, 0.0], 0.0).unwrap();
        execute(
            &mut a,
            "instance.set",
            &json!({"id": id, "width": 500.0, "door_material": "Board"}),
        )
        .unwrap();
        let resolved = a.instance(id).unwrap().resolved().unwrap();
        assert_eq!(resolved.cabinets[0].width, 500.0);
        // The file on disk still has 600.
        let disk = Project::load(&std::fs::read_to_string(&file).unwrap()).unwrap();
        assert_eq!(disk.cabinets[0].width, 600.0);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_refused_override_leaves_the_instance_untouched() {
        let dir = scratch("refuse");
        let file = part(&dir, 600.0);
        let mut a = Assembly::new("Kitchen", "");
        let id = a.add(&file, None, [0.0, 0.0, 0.0], 0.0).unwrap();
        let before = a.instance(id).unwrap().overrides.clone();
        assert!(execute(&mut a, "instance.set", &json!({"id": id, "width": -10.0})).is_err());
        assert_eq!(a.instance(id).unwrap().overrides, before);
        assert!(
            execute(
                &mut a,
                "instance.set",
                &json!({"id": id, "door_material": "Nope"})
            )
            .is_err()
        );
        assert_eq!(a.instance(id).unwrap().overrides, before);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn changed_source_is_detected_and_synced_keeping_overrides() {
        let dir = scratch("sync");
        let file = part(&dir, 600.0);
        let mut a = Assembly::new("Kitchen", "García");
        let id = a.add(&file, None, [0.0, 0.0, 0.0], 0.0).unwrap();
        execute(&mut a, "instance.set", &json!({"id": id, "width": 500.0})).unwrap();
        assert_eq!(a.source_status()[0].state, SourceState::Current);
        // The designer changes the source part: 600 → 650.
        part(&dir, 650.0);
        assert_eq!(a.source_status()[0].state, SourceState::Changed);
        a.sync(id).unwrap();
        assert_eq!(a.source_status()[0].state, SourceState::Current);
        let i = a.instance(id).unwrap();
        assert_eq!(i.snapshot.cabinets[0].width, 650.0);
        assert_eq!(i.overrides.width, Some(500.0));
        assert_eq!(i.resolved().unwrap().cabinets[0].width, 500.0);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn failed_sync_keeps_the_instance_unchanged_and_changed() {
        let dir = scratch("sync-fail");
        let file = part(&dir, 600.0);
        let mut a = Assembly::new("Kitchen", "García");
        let id = a.add(&file, None, [0.0, 0.0, 0.0], 0.0).unwrap();
        execute(
            &mut a,
            "instance.set",
            &json!({"id": id, "width": 500.0, "door_material": "Board"}),
        )
        .unwrap();
        // The source drops the material an override still references.
        let mut s = crate::design::Session::new(Project::new("Base 650"));
        s.execute(
            "material.add",
            &json!({"name": "Oak", "thickness": 18.0, "price": 25.0}),
        )
        .unwrap();
        s.execute(
            "cabinet.add",
            &json!({"width": 650.0, "height": 720.0, "depth": 560.0, "material": "Oak", "doors": 1, "position": [0.0, 0.0, 560.0]}),
        )
        .unwrap();
        crate::write(&file, s.project.save()).unwrap();
        assert_eq!(a.source_status()[0].state, SourceState::Changed);
        let before = a.instance(id).unwrap().clone();
        assert!(a.sync(id).is_err());
        assert_eq!(a.instance(id).unwrap(), &before);
        assert_eq!(a.source_status()[0].state, SourceState::Changed);
        assert_eq!(a.sync_all(true).unwrap(), 0);
        assert_eq!(a.instance(id).unwrap(), &before);
        assert_eq!(a.source_status()[0].state, SourceState::Changed);
        assert!(execute(&mut a, "instance.sync", &json!({"id": id})).is_err());
        assert_eq!(a.instance(id).unwrap(), &before);
        assert_eq!(a.source_status()[0].state, SourceState::Changed);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn room_surfaces_build_parts() {
        let mut a = Assembly::new("Room", "");
        execute(&mut a, "wall.add", &json!({"points": [[0, 0], [1000, 0], [1000, 2000]], "height": 2500.0, "thickness": 100.0, "material": "Plaster"})).unwrap();
        execute(&mut a, "floor.add", &json!({"points": [[0, 0], [3000, 0], [3000, 2000], [0, 2000]], "thickness": 80.0, "material": "Screed"})).unwrap();
        let parts = a.parts().unwrap();
        // Two wall segments and one floor.
        assert_eq!(parts.len(), 3);
        let b = a.bounds().unwrap().unwrap();
        assert!(b.1[0] >= 3000.0 && b.1[2] >= 2000.0);
    }

    #[test]
    fn baseboards_and_ceilings_build_parts_and_survive_save_load() {
        let mut a = Assembly::new("Room", "");
        let wall = execute(
            &mut a,
            "wall.add",
            &json!({
                "points": [[0, 0], [1000, 0]],
                "height": 2400.0,
                "thickness": 100.0,
                "material": "Plaster",
                "baseboard": {"height": 100.0, "thickness": 18.0, "material": "Plinth"}
            }),
        )
        .unwrap()["id"]
            .as_u64()
            .unwrap() as u32;
        execute(&mut a, "floor.add", &json!({"points": [[0, 0], [3000, 0], [3000, 2000], [0, 2000]], "thickness": 80.0, "material": "Screed"})).unwrap();
        let ceiling = execute(
            &mut a,
            "ceiling.add",
            &json!({"height": 2500.0, "thickness": 20.0, "material": "Plaster"}),
        )
        .unwrap()["id"]
            .as_u64()
            .unwrap() as u32;

        let parts = a.parts().unwrap();
        // Wall, baseboard, floor and ceiling.
        assert_eq!(parts.len(), 4);
        let board = parts.iter().find(|p| p.panel.material == "Plinth").unwrap();
        assert_eq!(board.panel.name, "Wall 1 baseboard");
        assert_eq!(board.origin, [0.0, 0.0, 100.0]);
        assert_eq!(board.size, [1000.0, 100.0, 18.0]);
        let slab = parts.iter().find(|p| p.owner == ceiling).unwrap();
        assert_eq!(slab.origin, [0.0, 2480.0, 0.0]);
        assert_eq!(slab.size, [3000.0, 20.0, 2000.0]);

        // The cut list and the estimate treat them like any other panel.
        let groups = a.cut_groups().unwrap();
        assert!(groups.iter().any(|g| g.material == "Plinth" && g.qty == 1));
        assert!(groups.iter().any(|g| g.material == "Plaster" && g.qty >= 1));
        let b = a.budget().unwrap();
        assert!(b.rows.iter().any(|r| r.name == "Plinth" && r.qty > 0.0));

        let loaded = Assembly::load(&a.save()).unwrap();
        assert_eq!(loaded, a);
        assert_eq!(loaded.parts().unwrap().len(), 4);
        assert_eq!(loaded.ceiling.as_ref().unwrap().id, ceiling);

        // One ceiling object: add twice is refused; set and remove use its id.
        assert!(
            execute(
                &mut a,
                "ceiling.add",
                &json!({"height": 2500.0, "thickness": 20.0})
            )
            .is_err()
        );
        execute(
            &mut a,
            "ceiling.set",
            &json!({"id": ceiling, "height": 2600.0, "name": "Lid"}),
        )
        .unwrap();
        assert_eq!(a.ceiling.as_ref().unwrap().height, 2600.0);
        assert_eq!(a.ceiling.as_ref().unwrap().name, "Lid");
        assert!(execute(&mut a, "ceiling.remove", &json!({"id": ceiling + 1})).is_err());
        execute(&mut a, "ceiling.remove", &json!({"id": ceiling})).unwrap();
        assert!(a.ceiling.is_none());
        assert_eq!(a.parts().unwrap().len(), 3);

        // A null baseboard clears the wall's skirting.
        execute(&mut a, "wall.set", &json!({"id": wall, "baseboard": null})).unwrap();
        assert!(a.walls[0].baseboard.is_none());
        assert_eq!(a.parts().unwrap().len(), 2);
    }

    #[test]
    fn an_old_project_loads_without_baseboard_ceiling_or_run_parts() {
        let mut a = Assembly::new("Old", "");
        execute(
            &mut a,
            "wall.add",
            &json!({"points": [[0, 0], [1000, 0]], "height": 2400.0, "thickness": 100.0}),
        )
        .unwrap();
        execute(
            &mut a,
            "floor.add",
            &json!({"points": [[0, 0], [1000, 0], [1000, 1000]], "thickness": 80.0}),
        )
        .unwrap();

        let mut v: Value = serde_json::from_str(&a.save()).unwrap();
        let obj = v.as_object_mut().unwrap();
        for key in ["ceiling", "run_parts"] {
            obj.remove(key);
        }
        for wall in v["walls"].as_array_mut().unwrap() {
            wall.as_object_mut().unwrap().remove("baseboard");
            wall.as_object_mut().unwrap().remove("openings");
        }
        let old = Assembly::load(&serde_json::to_string(&v).unwrap()).unwrap();
        assert!(old.ceiling.is_none());
        assert!(old.run_parts.is_empty());
        assert!(old.walls[0].baseboard.is_none());
        assert!(
            old.walls[0].openings.is_empty(),
            "a wall without openings loads as a solid wall"
        );
        assert_eq!(old.parts().unwrap().len(), 2, "wall and floor only");
    }

    #[test]
    fn run_countertop_and_plinth_follow_the_group_bounds() {
        let dir = scratch("run");
        let file = part(&dir, 600.0);
        let mut a = Assembly::new("Kitchen", "");
        let left = a.add(&file, None, [0.0, 150.0, 0.0], 0.0).unwrap();
        let right = a.add(&file, None, [600.0, 150.0, 200.0], 0.0).unwrap();
        let g = execute(
            &mut a,
            "group.add",
            &json!({"name": "Run", "members": [left, right]}),
        )
        .unwrap()["id"]
            .as_u64()
            .unwrap() as u32;
        let boxes = bounds_of(&a, &[left, right]).unwrap();
        let (lo, hi) = union(boxes.iter().map(|(_, b)| *b)).unwrap();

        let top = execute(&mut a, "run.countertop", &json!({"group": g, "material": "Top", "thickness": 40.0, "overhang": 20.0, "name": "Top"})).unwrap();
        let top_id = top["id"].as_u64().unwrap() as u32;
        let plinth = execute(
            &mut a,
            "run.plinth",
            &json!({"group": g, "material": "Board", "height": 150.0, "name": "Plinth"}),
        )
        .unwrap();
        let plinth_id = plinth["id"].as_u64().unwrap() as u32;
        assert_eq!(a.run_parts.len(), 2);

        let parts = a.parts().unwrap();
        let top_part = parts.iter().find(|p| p.owner == top_id).unwrap();
        assert_eq!(top_part.origin, [lo[0] - 20.0, hi[1], lo[2] - 20.0]);
        assert_eq!(
            top_part.size,
            [hi[0] - lo[0] + 40.0, 40.0, hi[2] - lo[2] + 40.0]
        );
        let plinth_part = parts.iter().find(|p| p.owner == plinth_id).unwrap();
        assert_eq!(plinth_part.origin, [lo[0], lo[1] - 150.0, hi[2] - 18.0]);
        assert_eq!(plinth_part.size, [hi[0] - lo[0], 150.0, 18.0]);

        let groups = a.cut_groups().unwrap();
        assert!(
            groups
                .iter()
                .any(|g| g.name == "Top" && g.material == "Top" && g.thickness == 40.0)
        );
        assert!(
            groups
                .iter()
                .any(|g| g.name == "Plinth" && g.material == "Board")
        );
        let b = a.budget().unwrap();
        assert!(b.rows.iter().any(|r| r.name == "Top" && r.qty > 0.0));

        // The generated objects and their geometry survive save/load.
        let loaded = Assembly::load(&a.save()).unwrap();
        assert_eq!(loaded.run_parts, a.run_parts);
        assert_eq!(loaded.parts().unwrap().len(), parts.len());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn regenerating_a_run_part_replaces_it() {
        let dir = scratch("run-replace");
        let file = part(&dir, 600.0);
        let mut a = Assembly::new("Kitchen", "");
        let id = a.add(&file, None, [0.0, 150.0, 0.0], 0.0).unwrap();
        let g = execute(
            &mut a,
            "group.add",
            &json!({"name": "Run", "members": [id]}),
        )
        .unwrap()["id"]
            .as_u64()
            .unwrap() as u32;
        let args = json!({"group": g, "material": "Top", "name": "Top"});
        let first = execute(&mut a, "run.countertop", &args).unwrap()["id"]
            .as_u64()
            .unwrap() as u32;
        let built = a.parts().unwrap().len();
        let again = execute(&mut a, "run.countertop", &args).unwrap()["id"]
            .as_u64()
            .unwrap() as u32;
        assert_eq!(first, again, "the replacement keeps the object id");
        assert_eq!(a.run_parts.len(), 1);
        assert_eq!(a.parts().unwrap().len(), built, "no duplicate part appears");

        // Refresh after the run moves: same object, new bounds.
        let before = a.run_parts[0].origin;
        execute(
            &mut a,
            "instance.move_group",
            &json!({"group": g, "delta": [100.0, 0.0, 0.0]}),
        )
        .unwrap();
        execute(&mut a, "run.countertop", &args).unwrap();
        assert_eq!(a.run_parts[0].id, first);
        assert_eq!(a.run_parts[0].origin[0], before[0] + 100.0);

        // Defaults: 30 mm thick and no overhang; another name makes another object.
        let default = execute(
            &mut a,
            "run.countertop",
            &json!({"group": g, "material": "Top"}),
        )
        .unwrap();
        assert_eq!(default["size"][1], json!(30.0));
        assert_eq!(a.run_parts.len(), 2);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn run_and_ceiling_commands_refuse_bad_input() {
        let dir = scratch("run-invalid");
        let file = part(&dir, 600.0);
        let mut a = Assembly::new("Kitchen", "");
        let id = a.add(&file, None, [0.0, 0.0, 0.0], 0.0).unwrap();
        let g = execute(
            &mut a,
            "group.add",
            &json!({"name": "Run", "members": [id]}),
        )
        .unwrap()["id"]
            .as_u64()
            .unwrap() as u32;
        let empty = execute(&mut a, "group.add", &json!({"name": "Empty"})).unwrap()["id"]
            .as_u64()
            .unwrap() as u32;

        for (cmd, args) in [
            ("run.countertop", json!({"group": 99, "material": "Top"})),
            ("run.countertop", json!({"group": g, "material": ""})),
            (
                "run.countertop",
                json!({"group": g, "material": "Top", "thickness": 0.0}),
            ),
            (
                "run.countertop",
                json!({"group": g, "material": "Top", "overhang": -1.0}),
            ),
            ("run.countertop", json!({"group": empty, "material": "Top"})),
            ("run.plinth", json!({"group": g, "material": "Board"})),
            (
                "run.plinth",
                json!({"group": g, "material": "Board", "height": 10.0}),
            ),
        ] {
            assert!(
                execute(&mut a, cmd, &args).is_err(),
                "{cmd} {args} must be refused"
            );
        }
        assert!(a.run_parts.is_empty());

        assert!(execute(&mut a, "wall.add", &json!({"points": [[0, 0], [1000, 0]], "height": 2400.0, "thickness": 100.0, "baseboard": {"height": 0.0, "thickness": 18.0}})).is_err());
        assert!(
            execute(
                &mut a,
                "ceiling.add",
                &json!({"height": 0.0, "thickness": 20.0})
            )
            .is_err()
        );
        assert!(
            execute(&mut a, "ceiling.set", &json!({"id": 1, "height": 2500.0})).is_err(),
            "there is no ceiling yet"
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn cut_and_budget_use_the_placed_instance() {
        let dir = scratch("cut");
        let file = part(&dir, 600.0);
        let mut a = Assembly::new("Kitchen", "");
        let id = a.add(&file, None, [0.0, 0.0, 0.0], 0.0).unwrap();
        execute(&mut a, "instance.set", &json!({"id": id, "width": 500.0})).unwrap();
        let groups = a.cut_groups().unwrap();
        assert!(groups.iter().any(|g| g.length > 400.0 && g.qty > 0));
        let run = a
            .cut_run(
                "Try 1",
                crate::nest::Params {
                    sheet: (2800.0, 2070.0),
                    kerf: 4.0,
                    trim: 10.0,
                },
            )
            .unwrap();
        assert_eq!(a.cut.selected, Some(run));
        let b = a.budget().unwrap();
        assert!(
            b.rows
                .iter()
                .any(|r| r.kind == crate::budget::Kind::Board && r.qty > 0.0)
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn cut_nests_each_material_on_its_own_sheet() {
        let dir = scratch("materials");
        let mut s = crate::design::Session::new(Project::new("Two materials"));
        s.execute(
            "material.add",
            &json!({"name": "Board", "thickness": 18.0, "sheet": [2800.0, 2070.0], "price": 25.0}),
        )
        .unwrap();
        s.execute(
            "material.add",
            &json!({"name": "Door", "thickness": 18.0, "sheet": [2400.0, 1200.0], "price": 40.0}),
        )
        .unwrap();
        s.execute("cabinet.add", &json!({"width": 600.0, "height": 720.0, "depth": 560.0, "material": "Board", "doors": 1, "door_material": "Door"})).unwrap();
        let file = dir.join("two.cabprt");
        crate::write(&file, s.project.save()).unwrap();
        let mut a = Assembly::new("Kitchen", "");
        a.add(&file, None, [0.0, 0.0, 0.0], 0.0).unwrap();
        a.cut_run(
            "Materials",
            crate::nest::Params {
                sheet: (2800.0, 2070.0),
                kerf: 4.0,
                trim: 10.0,
            },
        )
        .unwrap();
        let run = a.cut.selected_run().unwrap();
        assert_eq!(run.boards.len(), 2);
        let board = run.boards.iter().find(|b| b.material == "Board").unwrap();
        let door = run.boards.iter().find(|b| b.material == "Door").unwrap();
        assert_eq!(board.params.sheet, (2800.0, 2070.0));
        assert_eq!(door.params.sheet, (2400.0, 1200.0));
        assert!(door.parts() > 0);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn project_converts_to_a_part_project_for_exporters() {
        let dir = scratch("to-part");
        let file = part(&dir, 600.0);
        let mut a = Assembly::new("Kitchen", "");
        a.add(&file, None, [0.0, 0.0, 0.0], 0.0).unwrap();
        execute(&mut a, "wall.add", &json!({"points": [[0, 0], [1000, 0]], "height": 2400.0, "thickness": 100.0, "material": "Plaster"})).unwrap();
        let p = a.to_part_project("Kitchen export").unwrap();
        assert_eq!(design::build(&p).unwrap().len(), a.parts().unwrap().len());
        assert!(p.materials.iter().any(|m| m.name == "Board"));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn joining_aligns_two_instances() {
        let dir = scratch("join");
        let file = part(&dir, 600.0);
        let mut a = Assembly::new("Kitchen", "");
        let left = a.add(&file, None, [0.0, 0.0, 0.0], 0.0).unwrap();
        let right = a.add(&file, None, [900.0, 0.0, 0.0], 0.0).unwrap();
        execute(
            &mut a,
            "instance.join",
            &json!({"id": right, "to": left, "side": "right", "gap": 0.0}),
        )
        .unwrap();
        let (llo, lhi) = a.instance(left).unwrap().bounds().unwrap().unwrap();
        let (rlo, _) = a.instance(right).unwrap().bounds().unwrap().unwrap();
        assert!((rlo[0] - lhi[0]).abs() < 0.01 && llo[0] == 0.0);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn collisions_are_reported() {
        let dir = scratch("collide");
        let file = part(&dir, 600.0);
        let mut a = Assembly::new("Kitchen", "");
        a.add(&file, None, [0.0, 0.0, 0.0], 0.0).unwrap();
        a.add(&file, None, [100.0, 0.0, 0.0], 0.0).unwrap();
        assert_eq!(a.collisions(1.0).unwrap().len(), 1);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn library_metadata_does_not_mark_the_source_changed() {
        let dir = scratch("metadata");
        let file = part(&dir, 600.0);
        let mut a = Assembly::new("Kitchen", "");
        let id = a.add(&file, None, [0.0, 0.0, 0.0], 0.0).unwrap();
        assert_eq!(a.source_status()[0].state, SourceState::Current);
        // Tagging the part in the library is not a design change.
        let mut p = Project::load(&std::fs::read_to_string(&file).unwrap()).unwrap();
        p.categories = vec!["Kitchen base".into()];
        p.tags = vec!["60 cm".into()];
        p.ensure_uid();
        crate::write(&file, p.save()).unwrap();
        assert_eq!(a.source_status()[0].state, SourceState::Current);
        a.sync(id).unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// A project written before groups and visibility: no `groups` array, no `visible` flags.
    #[test]
    fn an_old_project_loads_with_empty_groups_and_visible_objects() {
        let dir = scratch("old");
        let file = part(&dir, 600.0);
        let mut a = Assembly::new("Old", "");
        a.add(&file, None, [0.0, 0.0, 0.0], 0.0).unwrap();
        execute(
            &mut a,
            "wall.add",
            &json!({"points": [[0, 0], [1000, 0]], "height": 2400.0, "thickness": 100.0}),
        )
        .unwrap();
        execute(
            &mut a,
            "floor.add",
            &json!({"points": [[0, 0], [1000, 0], [1000, 1000]], "thickness": 80.0}),
        )
        .unwrap();
        let mut v: Value = serde_json::from_str(&a.save()).unwrap();
        v.as_object_mut().unwrap().remove("groups");
        for key in ["instances", "walls", "floors"] {
            for item in v[key].as_array_mut().unwrap() {
                item.as_object_mut().unwrap().remove("visible");
            }
        }
        let old = Assembly::load(&serde_json::to_string(&v).unwrap()).unwrap();
        assert!(old.groups.is_empty());
        assert!(old.instances[0].visible);
        assert!(old.walls[0].visible);
        assert!(old.floors[0].visible);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn groups_survive_save_and_load() {
        let dir = scratch("groups");
        let file = part(&dir, 600.0);
        let mut a = Assembly::new("Kitchen", "");
        let left = a.add(&file, None, [0.0, 0.0, 0.0], 0.0).unwrap();
        let right = a.add(&file, None, [600.0, 0.0, 0.0], 0.0).unwrap();
        let id = execute(
            &mut a,
            "group.add",
            &json!({"name": "Run", "members": [left, right]}),
        )
        .unwrap()["id"]
            .as_u64()
            .unwrap() as u32;
        execute(
            &mut a,
            "group.set",
            &json!({"id": id, "name": "Base run", "visible": false}),
        )
        .unwrap();
        let b = Assembly::load(&a.save()).unwrap();
        assert_eq!(b.groups, a.groups);
        assert_eq!(b.groups.len(), 1);
        assert_eq!(b.groups[0].name, "Base run");
        assert_eq!(b.groups[0].members, vec![left, right]);
        assert!(!b.groups[0].visible);
        let info = execute(&mut a, "project.info", &json!({})).unwrap();
        assert_eq!(info["groups"], json!(1));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn removing_an_instance_drops_it_from_every_group() {
        let dir = scratch("group-remove");
        let file = part(&dir, 600.0);
        let mut a = Assembly::new("Kitchen", "");
        let left = a.add(&file, None, [0.0, 0.0, 0.0], 0.0).unwrap();
        let right = a.add(&file, None, [600.0, 0.0, 0.0], 0.0).unwrap();
        execute(
            &mut a,
            "group.add",
            &json!({"name": "Run", "members": [left, right]}),
        )
        .unwrap();
        execute(
            &mut a,
            "group.add",
            &json!({"name": "Alone", "members": [left]}),
        )
        .unwrap();
        execute(&mut a, "instance.remove", &json!({"id": left})).unwrap();
        assert_eq!(a.groups[0].members, vec![right]);
        assert!(a.groups[1].members.is_empty());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn invalid_group_members_are_refused() {
        let dir = scratch("group-invalid");
        let file = part(&dir, 600.0);
        let mut a = Assembly::new("Kitchen", "");
        let id = a.add(&file, None, [0.0, 0.0, 0.0], 0.0).unwrap();
        // An unknown instance id is not a member, and the group is not created.
        assert!(execute(&mut a, "group.add", &json!({"members": [id, 99]})).is_err());
        assert!(a.groups.is_empty());
        let g = execute(&mut a, "group.add", &json!({"members": [id]})).unwrap()["id"]
            .as_u64()
            .unwrap() as u32;
        // A refused member list leaves the existing group untouched.
        assert!(execute(&mut a, "group.set", &json!({"id": g, "members": [99]})).is_err());
        assert!(execute(&mut a, "group.set", &json!({"id": g, "members": [id, id]})).is_err());
        assert_eq!(a.groups[0].members, vec![id]);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn visibility_commands_update_the_document() {
        let dir = scratch("visible");
        let file = part(&dir, 600.0);
        let mut a = Assembly::new("Kitchen", "");
        let i = a.add(&file, None, [0.0, 0.0, 0.0], 0.0).unwrap();
        let w = execute(
            &mut a,
            "wall.add",
            &json!({"points": [[0, 0], [1000, 0]], "height": 2400.0, "thickness": 100.0}),
        )
        .unwrap()["id"]
            .as_u64()
            .unwrap() as u32;
        let f = execute(
            &mut a,
            "floor.add",
            &json!({"points": [[0, 0], [1000, 0], [1000, 1000]], "thickness": 80.0}),
        )
        .unwrap()["id"]
            .as_u64()
            .unwrap() as u32;
        for (command, id) in [
            ("instance.visible", i),
            ("wall.visible", w),
            ("floor.visible", f),
        ] {
            let r = execute(&mut a, command, &json!({"id": id, "visible": false})).unwrap();
            assert_eq!(r["visible"], json!(false));
        }
        assert!(!a.instance(i).unwrap().visible);
        assert!(!a.walls[0].visible);
        assert!(!a.floors[0].visible);
        // The flag is saved, not only kept in memory.
        let b = Assembly::load(&a.save()).unwrap();
        assert!(!b.instance(i).unwrap().visible);
        assert!(!b.walls[0].visible);
        assert!(!b.floors[0].visible);
        execute(
            &mut a,
            "instance.visible",
            &json!({"id": i, "visible": true}),
        )
        .unwrap();
        assert!(a.instance(i).unwrap().visible);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    fn instance_bounds(a: &Assembly, id: u32) -> ([f64; 3], [f64; 3]) {
        a.instance(id).unwrap().bounds().unwrap().unwrap()
    }

    #[test]
    fn aligning_two_instances_shares_the_edge() {
        let dir = scratch("align");
        let file = part(&dir, 600.0);
        let mut a = Assembly::new("Kitchen", "");
        let left = a.add(&file, None, [0.0, 0.0, 0.0], 0.0).unwrap();
        let right = a.add(&file, None, [900.0, 0.0, 300.0], 0.0).unwrap();
        // A different width makes the edges and the centres tell apart.
        execute(
            &mut a,
            "instance.set",
            &json!({"id": right, "width": 400.0}),
        )
        .unwrap();
        let r = execute(
            &mut a,
            "instance.align",
            &json!({"ids": [left, right], "edge": "left"}),
        )
        .unwrap();
        assert_eq!(r["moved"], json!(1));
        let (llo, _) = instance_bounds(&a, left);
        let (rlo, _) = instance_bounds(&a, right);
        assert!((llo[0] - rlo[0]).abs() < 0.01);
        // The outermost instance stays where it is.
        assert_eq!(a.instance(left).unwrap().position, [0.0, 0.0, 0.0]);

        execute(
            &mut a,
            "instance.align",
            &json!({"ids": [left, right], "edge": "center_x"}),
        )
        .unwrap();
        let (llo, lhi) = instance_bounds(&a, left);
        let (rlo, rhi) = instance_bounds(&a, right);
        assert!(((llo[0] + lhi[0]) / 2.0 - (rlo[0] + rhi[0]) / 2.0).abs() < 0.01);

        execute(
            &mut a,
            "instance.align",
            &json!({"ids": [left, right], "edge": "front"}),
        )
        .unwrap();
        let (_, lhi) = instance_bounds(&a, left);
        let (_, rhi) = instance_bounds(&a, right);
        assert!((lhi[2] - rhi[2]).abs() < 0.01);

        execute(
            &mut a,
            "instance.align",
            &json!({"ids": [left, right], "edge": "back"}),
        )
        .unwrap();
        let (llo, _) = instance_bounds(&a, left);
        let (rlo, _) = instance_bounds(&a, right);
        assert!((llo[2] - rlo[2]).abs() < 0.01);

        // Y: lift one instance, then share the tops.
        execute(
            &mut a,
            "instance.set",
            &json!({"id": right, "position": [900.0, 100.0, 300.0]}),
        )
        .unwrap();
        execute(
            &mut a,
            "instance.align",
            &json!({"ids": [left, right], "edge": "top"}),
        )
        .unwrap();
        let (_, lhi) = instance_bounds(&a, left);
        let (_, rhi) = instance_bounds(&a, right);
        assert!((lhi[1] - rhi[1]).abs() < 0.01);
        execute(
            &mut a,
            "instance.align",
            &json!({"ids": [left, right], "edge": "bottom"}),
        )
        .unwrap();
        let (llo, _) = instance_bounds(&a, left);
        let (rlo, _) = instance_bounds(&a, right);
        assert!((llo[1] - rlo[1]).abs() < 0.01);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn distributing_three_instances_evens_the_gaps() {
        let dir = scratch("distribute");
        let file = part(&dir, 600.0);
        let mut a = Assembly::new("Kitchen", "");
        let first = a.add(&file, None, [0.0, 0.0, 0.0], 0.0).unwrap();
        let middle = a.add(&file, None, [1000.0, 0.0, 400.0], 0.0).unwrap();
        let last = a.add(&file, None, [3000.0, 0.0, 1200.0], 0.0).unwrap();

        let r = execute(
            &mut a,
            "instance.distribute",
            &json!({"ids": [first, middle, last], "axis": "x"}),
        )
        .unwrap();
        assert_eq!(r["moved"], json!(1));
        let (f, fh) = instance_bounds(&a, first);
        let (m, mh) = instance_bounds(&a, middle);
        let (l, _) = instance_bounds(&a, last);
        assert!((f[0] - 0.0).abs() < 0.01 && (l[0] - 3000.0).abs() < 0.01);
        let (g1, g2) = (m[0] - fh[0], l[0] - mh[0]);
        assert!((g1 - g2).abs() < 0.01 && g1 > 0.0);

        // A fixed gap: every box starts exactly `gap` after the previous one.
        execute(
            &mut a,
            "instance.distribute",
            &json!({"ids": [first, middle, last], "axis": "x", "gap": 50.0}),
        )
        .unwrap();
        let (f, fh) = instance_bounds(&a, first);
        let (m, mh) = instance_bounds(&a, middle);
        let (l, _) = instance_bounds(&a, last);
        assert!((f[0] - 0.0).abs() < 0.01);
        assert!((m[0] - fh[0] - 50.0).abs() < 0.01);
        assert!((l[0] - mh[0] - 50.0).abs() < 0.01);

        // Z runs back to front.
        execute(
            &mut a,
            "instance.distribute",
            &json!({"ids": [first, middle, last], "axis": "z"}),
        )
        .unwrap();
        let (_, fh) = instance_bounds(&a, first);
        let (m, mh) = instance_bounds(&a, middle);
        let (l, _) = instance_bounds(&a, last);
        assert!((m[2] - fh[2] - (l[2] - mh[2])).abs() < 0.01);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn duplicate_keeps_the_overrides_of_the_source() {
        let dir = scratch("duplicate");
        let file = part(&dir, 600.0);
        let mut a = Assembly::new("Kitchen", "");
        let id = a.add(&file, None, [10.0, 0.0, 20.0], 90.0).unwrap();
        execute(
            &mut a,
            "instance.set",
            &json!({"id": id, "width": 500.0, "door_material": "Board"}),
        )
        .unwrap();
        let new = execute(
            &mut a,
            "instance.duplicate",
            &json!({"id": id, "position": [700.0, 0.0, 20.0], "rotation": 45.0}),
        )
        .unwrap()["id"]
            .as_u64()
            .unwrap() as u32;
        assert_eq!(a.instances.len(), 2);
        assert_ne!(new, id);
        let (src, copy) = (a.instance(id).unwrap(), a.instance(new).unwrap());
        assert_eq!(copy.overrides, src.overrides);
        assert_eq!(copy.source, src.source);
        assert_eq!(copy.snapshot.uid, src.snapshot.uid);
        assert_eq!(copy.position, [700.0, 0.0, 20.0]);
        assert_eq!(copy.rotation, 45.0);
        assert_eq!(copy.resolved().unwrap().cabinets[0].width, 500.0);
        // The source keeps its own transform.
        assert_eq!(src.position, [10.0, 0.0, 20.0]);
        assert_eq!(src.rotation, 90.0);
        // Without a position the copy sits where the source is.
        let same = execute(&mut a, "instance.duplicate", &json!({"id": id})).unwrap()["id"]
            .as_u64()
            .unwrap() as u32;
        assert_eq!(a.instance(same).unwrap().position, [10.0, 0.0, 20.0]);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn array_creates_the_expected_ids() {
        let dir = scratch("array");
        let file = part(&dir, 600.0);
        let mut a = Assembly::new("Kitchen", "");
        let id = a.add(&file, None, [100.0, 0.0, 50.0], 0.0).unwrap();
        execute(&mut a, "instance.set", &json!({"id": id, "width": 500.0})).unwrap();
        let r = execute(
            &mut a,
            "instance.array",
            &json!({"id": id, "rows": 2, "cols": 3, "dx": 600.0, "dz": 500.0}),
        )
        .unwrap();
        let ids: Vec<u32> = r["ids"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_u64().unwrap() as u32)
            .collect();
        assert_eq!(ids, vec![id + 1, id + 2, id + 3, id + 4, id + 5]);
        assert_eq!(r["count"], json!(5));
        assert_eq!(a.instances.len(), 6);
        let expected = [
            [700.0, 0.0, 50.0],
            [1300.0, 0.0, 50.0],
            [100.0, 0.0, 550.0],
            [700.0, 0.0, 550.0],
            [1300.0, 0.0, 550.0],
        ];
        for (new, position) in ids.iter().zip(expected) {
            let i = a.instance(*new).unwrap();
            assert_eq!(i.position, position);
            // The grid copies the overrides too.
            assert_eq!(i.overrides.width, Some(500.0));
            assert_eq!(i.resolved().unwrap().cabinets[0].width, 500.0);
        }
        // The base instance does not move.
        assert_eq!(a.instance(id).unwrap().position, [100.0, 0.0, 50.0]);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn move_group_moves_only_its_members() {
        let dir = scratch("move-group");
        let file = part(&dir, 600.0);
        let mut a = Assembly::new("Kitchen", "");
        let first = a.add(&file, None, [0.0, 0.0, 0.0], 0.0).unwrap();
        let second = a.add(&file, None, [600.0, 0.0, 0.0], 0.0).unwrap();
        let other = a.add(&file, None, [1200.0, 0.0, 0.0], 0.0).unwrap();
        let g = execute(
            &mut a,
            "group.add",
            &json!({"name": "Run", "members": [first, other]}),
        )
        .unwrap()["id"]
            .as_u64()
            .unwrap() as u32;
        let r = execute(
            &mut a,
            "instance.move_group",
            &json!({"group": g, "delta": [100.0, 25.0, -50.0]}),
        )
        .unwrap();
        assert_eq!(r["moved"], json!(2));
        assert_eq!(a.instance(first).unwrap().position, [100.0, 25.0, -50.0]);
        assert_eq!(a.instance(other).unwrap().position, [1300.0, 25.0, -50.0]);
        assert_eq!(a.instance(second).unwrap().position, [600.0, 0.0, 0.0]);
        assert_eq!(a.groups[0].members, vec![first, other]);
        assert_eq!(g, a.groups[0].id);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn arrangement_commands_refuse_bad_input() {
        let dir = scratch("arrange-invalid");
        let file = part(&dir, 600.0);
        let mut a = Assembly::new("Kitchen", "");
        let one = a.add(&file, None, [0.0, 0.0, 0.0], 0.0).unwrap();
        let two = a.add(&file, None, [700.0, 0.0, 0.0], 0.0).unwrap();
        let three = a.add(&file, None, [1400.0, 0.0, 0.0], 0.0).unwrap();
        let before = a.instances.clone();
        for (cmd, args) in [
            ("instance.align", json!({"ids": [one, 99], "edge": "left"})),
            (
                "instance.align",
                json!({"ids": [one, two], "edge": "middle"}),
            ),
            ("instance.align", json!({"ids": [one], "edge": "left"})),
            ("instance.align", json!({"ids": [one, one], "edge": "left"})),
            (
                "instance.distribute",
                json!({"ids": [one, two], "axis": "x"}),
            ),
            (
                "instance.distribute",
                json!({"ids": [one, two, three], "axis": "y"}),
            ),
            (
                "instance.distribute",
                json!({"ids": [one, two, three], "axis": "x", "gap": -10.0}),
            ),
            ("instance.duplicate", json!({"id": 99})),
            (
                "instance.duplicate",
                json!({"id": one, "position": [1.0, 2.0]}),
            ),
            ("instance.move_group", json!({"group": 1, "delta": "left"})),
            (
                "instance.array",
                json!({"id": one, "rows": 0, "cols": 2, "dx": 600.0}),
            ),
            (
                "instance.array",
                json!({"id": one, "rows": 21, "cols": 1, "dz": 600.0}),
            ),
            (
                "instance.array",
                json!({"id": one, "rows": 1, "cols": 1, "dx": 600.0}),
            ),
            (
                "instance.array",
                json!({"id": one, "rows": 1, "cols": 2, "dx": 0.0}),
            ),
            (
                "instance.array",
                json!({"id": one, "rows": 2, "cols": 1, "dz": 0.0}),
            ),
            (
                "instance.move_group",
                json!({"group": 99, "delta": [1.0, 0.0, 0.0]}),
            ),
        ] {
            assert!(
                execute(&mut a, cmd, &args).is_err(),
                "{cmd} {args} must be refused"
            );
            assert_eq!(a.instances, before, "{cmd} must not touch the instances");
        }

        // Boxes that overlap cannot keep their extent with even gaps.
        for (k, i) in a.instances.iter_mut().enumerate() {
            i.position[0] = k as f64 * 100.0;
        }
        assert!(
            execute(
                &mut a,
                "instance.distribute",
                &json!({"ids": [one, two, three], "axis": "x"})
            )
            .is_err()
        );

        // A group with a member that is no longer placed is refused as a whole.
        let g = execute(
            &mut a,
            "group.add",
            &json!({"name": "Run", "members": [one, two]}),
        )
        .unwrap()["id"]
            .as_u64()
            .unwrap() as u32;
        a.groups[0].members.push(99);
        let before = a.instances.clone();
        assert!(
            execute(
                &mut a,
                "instance.move_group",
                &json!({"group": g, "delta": [0.0, 0.0, 10.0]})
            )
            .is_err()
        );
        assert_eq!(a.instances, before);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_door_opening_leaves_the_wall_gap_empty() {
        let mut a = Assembly::new("Room", "");
        let wall = execute(
            &mut a,
            "wall.add",
            &json!({
                "points": [[0, 0], [3000, 0]],
                "height": 2400.0,
                "thickness": 100.0,
                "material": "Plaster",
                // A door has no sill unless one is given: the opening starts on the floor.
                "openings": [{"kind": "door", "at": 1000.0, "width": 900.0, "height": 2100.0}]
            }),
        )
        .unwrap()["id"]
            .as_u64()
            .unwrap() as u32;

        let parts = a.parts().unwrap();
        assert_eq!(
            parts.len(),
            3,
            "left pier, right pier and the strip above the door"
        );
        assert!(parts.iter().all(|p| p.owner == wall));
        let piece = |name: &str| {
            parts
                .iter()
                .find(|p| p.panel.name == name)
                .unwrap_or_else(|| panic!("no panel “{name}”"))
        };
        let left = piece("Wall 1 left");
        assert_eq!(left.origin, [0.0, 0.0, 0.0]);
        assert_eq!(left.size, [1000.0, 2400.0, 100.0]);
        let right = piece("Wall 1 right");
        assert_eq!(right.origin, [1900.0, 0.0, 0.0]);
        assert_eq!(right.size, [1100.0, 2400.0, 100.0]);
        let above = piece("Wall 1 above");
        assert_eq!(above.origin, [1000.0, 2100.0, 0.0]);
        assert_eq!(above.size, [900.0, 300.0, 100.0]);

        // Nothing covers the doorway: a point in the hole is outside every panel box.
        let door = [1500.0, 1000.0, 50.0];
        assert!(parts.iter().all(|p| (0..3).any(|k| door[k] < p.origin[k] || door[k] > p.origin[k] + p.size[k])));
        // The panels add up to the wall area minus the opening.
        let area: f64 = parts.iter().map(|p| p.size[0] * p.size[1]).sum();
        assert!((area - (3000.0 * 2400.0 - 900.0 * 2100.0)).abs() < 1e-6);

        // The openings are document data: they survive save and load and rebuild the same panels.
        let loaded = Assembly::load(&a.save()).unwrap();
        assert_eq!(loaded.walls[0].openings, a.walls[0].openings);
        assert_eq!(loaded.parts().unwrap().len(), 3);
        assert!(
            COMMANDS
                .iter()
                .any(|(name, help)| *name == "wall.add" && help.contains("openings")),
            "the command reference lists openings"
        );
    }

    #[test]
    fn a_window_opening_keeps_the_sill_and_the_lintel() {
        let mut a = Assembly::new("Room", "");
        execute(
            &mut a,
            "wall.add",
            &json!({
                "points": [[0, 0], [4000, 0]],
                "height": 2500.0,
                "thickness": 100.0,
                "openings": [{"kind": "window", "at": 1000.0, "width": 1200.0, "height": 1400.0, "sill": 900.0}]
            }),
        )
        .unwrap();
        let parts = a.parts().unwrap();
        assert_eq!(
            parts.len(),
            4,
            "left pier, right pier, below and above the window"
        );
        let piece = |name: &str| {
            parts
                .iter()
                .find(|p| p.panel.name == name)
                .unwrap_or_else(|| panic!("no panel “{name}”"))
        };
        assert_eq!(piece("Wall 1 left").size, [1000.0, 2500.0, 100.0]);
        assert_eq!(piece("Wall 1 right").origin, [2200.0, 0.0, 0.0]);
        assert_eq!(piece("Wall 1 right").size, [1800.0, 2500.0, 100.0]);
        let below = piece("Wall 1 below");
        assert_eq!(below.origin, [1000.0, 0.0, 0.0]);
        assert_eq!(below.size, [1200.0, 900.0, 100.0]);
        let above = piece("Wall 1 above");
        assert_eq!(above.origin, [1000.0, 2300.0, 0.0]);
        assert_eq!(above.size, [1200.0, 200.0, 100.0]);
        let area: f64 = parts.iter().map(|p| p.size[0] * p.size[1]).sum();
        assert!((area - (4000.0 * 2500.0 - 1200.0 * 1400.0)).abs() < 1e-6);
    }

    #[test]
    fn a_second_opening_adds_a_pier_and_cuts_the_baseboard() {
        let mut a = Assembly::new("Room", "");
        execute(
            &mut a,
            "wall.add",
            &json!({
                "points": [[0, 0], [5000, 0]],
                "height": 2400.0,
                "thickness": 100.0,
                "material": "Plaster",
                "baseboard": {"height": 100.0, "thickness": 18.0, "material": "Plinth"},
                "openings": [
                    {"at": 1000.0, "width": 900.0, "height": 2100.0},
                    {"at": 3000.0, "width": 900.0, "height": 2100.0}
                ]
            }),
        )
        .unwrap();
        let parts = a.parts().unwrap();
        // Three wall piers, the strip above each door and the skirting stopped at both doorways.
        assert_eq!(parts.len(), 8);
        let names: Vec<&str> = parts.iter().map(|p| p.panel.name.as_str()).collect();
        for name in [
            "Wall 1 left",
            "Wall 1 pier 1",
            "Wall 1 right",
            "Wall 1 above 1",
            "Wall 1 above 2",
        ] {
            assert!(names.contains(&name), "no panel “{name}”");
        }
        let pier = parts
            .iter()
            .find(|p| p.panel.name == "Wall 1 pier 1")
            .unwrap();
        assert_eq!(pier.origin, [1900.0, 0.0, 0.0]);
        assert_eq!(pier.size, [1100.0, 2400.0, 100.0]);
        let boards: Vec<&Part> = parts
            .iter()
            .filter(|p| p.panel.material == "Plinth")
            .collect();
        assert_eq!(boards.len(), 3, "the skirting stops at both door jambs");
        assert_eq!(boards[0].panel.name, "Wall 1 baseboard 1");
        assert_eq!(boards[0].origin, [0.0, 0.0, 100.0]);
        assert_eq!(boards[0].size, [1000.0, 100.0, 18.0]);
        assert_eq!(boards[1].origin, [1900.0, 0.0, 100.0]);
        assert_eq!(boards[1].size, [1100.0, 100.0, 18.0]);
        assert_eq!(boards[2].origin, [3900.0, 0.0, 100.0]);
        assert_eq!(boards[2].size, [1100.0, 100.0, 18.0]);
    }

    #[test]
    fn invalid_openings_are_refused() {
        let mut a = Assembly::new("Room", "");
        let wall = json!({"points": [[0, 0], [2000, 0], [2000, 2000]], "height": 2400.0, "thickness": 100.0});
        for openings in [
            json!([{"at": 100.0, "width": 0.0, "height": 2000.0}]),
            json!([{"at": 100.0, "width": 900.0, "height": 0.0}]),
            json!([{"at": 100.0, "width": 900.0, "height": 2500.0}]),
            json!([{"at": 100.0, "width": 900.0, "height": 2000.0, "sill": 500.0}]),
            json!([{"at": -10.0, "width": 900.0, "height": 2000.0}]),
            json!([{"at": 100.0, "width": 900.0, "height": 2000.0, "sill": -1.0}]),
            json!([{"at": 5000.0, "width": 900.0, "height": 2000.0}]),
            // Across the corner at 2000 mm: no jamb would hold it.
            json!([{"at": 1500.0, "width": 900.0, "height": 2000.0}]),
            json!([{"at": 100.0, "width": 900.0, "height": 2000.0}, {"at": 500.0, "width": 900.0, "height": 2000.0}]),
            json!([{"kind": "arch", "at": 100.0, "width": 900.0, "height": 2000.0}]),
            json!([{"at": 100.0, "height": 2000.0}]),
        ] {
            let mut args = wall.clone();
            args["openings"] = openings.clone();
            assert!(
                execute(&mut a, "wall.add", &args).is_err(),
                "{openings} must be refused"
            );
        }
        assert!(a.walls.is_empty(), "a refused wall is not added");

        let id = execute(
            &mut a,
            "wall.add",
            &json!({"points": [[0, 0], [2000, 0]], "height": 2400.0, "thickness": 100.0, "openings": [{"kind": "window", "at": 500.0, "width": 1000.0, "height": 1200.0, "sill": 900.0}]}),
        )
        .unwrap()["id"]
            .as_u64()
            .unwrap() as u32;
        assert_eq!(a.parts().unwrap().len(), 4);

        // A shorter wall no longer holds the window: the command is refused and the wall stays as it was.
        let before = a.walls[0].clone();
        assert!(execute(&mut a, "wall.set", &json!({"id": id, "height": 1500.0})).is_err());
        assert_eq!(a.walls[0], before);
        // The list replaces the openings, and null clears them.
        execute(&mut a, "wall.set", &json!({"id": id, "openings": []})).unwrap();
        assert!(a.walls[0].openings.is_empty());
        assert_eq!(a.parts().unwrap().len(), 1);
        execute(&mut a, "wall.set", &json!({"id": id, "openings": [{"at": 500.0, "width": 1000.0, "height": 1200.0, "sill": 900.0}]})).unwrap();
        assert_eq!(
            a.walls[0].openings[0].kind,
            OpeningKind::Door,
            "a missing kind is a door"
        );
        assert_eq!(a.walls[0].openings[0].sill, 900.0);
        execute(&mut a, "wall.set", &json!({"id": id, "openings": null})).unwrap();
        assert!(a.walls[0].openings.is_empty());
    }

    #[test]
    fn separating_an_instance_clears_the_collision() {
        let dir = scratch("separate");
        let file = part(&dir, 600.0);
        let mut a = Assembly::new("Kitchen", "");
        let left = a.add(&file, None, [0.0, 0.0, 0.0], 0.0).unwrap();
        let right = a.add(&file, None, [100.0, 0.0, 0.0], 0.0).unwrap();
        assert_eq!(a.collisions(1.0).unwrap().len(), 1);

        let r = execute(
            &mut a,
            "instance.separate",
            &json!({"id": right, "from": left}),
        )
        .unwrap();
        assert_eq!(
            r["axis"],
            json!("x"),
            "X overlaps less than Z, so the shorter push is along X"
        );
        let (_, lhi) = instance_bounds(&a, left);
        let (rlo, _) = instance_bounds(&a, right);
        assert!(
            (rlo[0] - lhi[0] - 1.0).abs() < 0.01,
            "a 1 mm gap is left: {}",
            rlo[0] - lhi[0]
        );
        // Only the instance named first moves.
        assert_eq!(a.instance(left).unwrap().position, [0.0, 0.0, 0.0]);
        assert!(a.collisions(1.0).unwrap().is_empty());
        let report = execute(&mut a, "project.validate", &json!({})).unwrap();
        assert_eq!(report["collisions"], json!([]));
        assert!(
            COMMANDS
                .iter()
                .any(|(name, help)| *name == "instance.separate" && help.contains("gap")),
            "the command reference lists it"
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn separation_uses_the_chosen_axis_and_refuses_bad_input() {
        let dir = scratch("separate-invalid");
        let file = part(&dir, 600.0);
        let mut a = Assembly::new("Kitchen", "");
        let left = a.add(&file, None, [0.0, 0.0, 0.0], 0.0).unwrap();
        let right = a.add(&file, None, [100.0, 0.0, 10.0], 0.0).unwrap();
        let before = a.instances.clone();
        for args in [
            json!({"id": right, "from": left, "axis": "y"}),
            json!({"id": right, "from": right}),
            json!({"id": 99, "from": left}),
            json!({"id": right, "from": 99}),
            json!({"id": right, "from": left, "gap": 0.0}),
            json!({"id": right, "from": left, "gap": -1.0}),
            json!({"ids": [left, right, 99]}),
            json!({"ids": [left]}),
        ] {
            assert!(
                execute(&mut a, "instance.separate", &args).is_err(),
                "{args} must be refused"
            );
            assert_eq!(a.instances, before, "{args} must not touch the instances");
        }

        // Z by request, even though X overlaps less.
        let r = execute(
            &mut a,
            "instance.separate",
            &json!({"id": right, "from": left, "axis": "z"}),
        )
        .unwrap();
        assert_eq!(r["axis"], json!("z"));
        let (_, lhi) = instance_bounds(&a, left);
        let (rlo, _) = instance_bounds(&a, right);
        assert!((rlo[2] - lhi[2] - 1.0).abs() < 0.01);
        assert!(a.collisions(1.0).unwrap().is_empty());

        // Boxes that are already apart are refused: there is nothing to separate.
        let apart = a.add(&file, None, [2000.0, 0.0, 0.0], 0.0).unwrap();
        assert!(
            execute(
                &mut a,
                "instance.separate",
                &json!({"id": apart, "from": left})
            )
            .is_err()
        );
        // The pair form names the moving instance first.
        let other = a.add(&file, None, [2010.0, 0.0, 0.0], 0.0).unwrap();
        let r = execute(&mut a, "instance.separate", &json!({"ids": [other, apart]})).unwrap();
        assert_eq!(r["id"], json!(other));
        assert!(a.collisions(1.0).unwrap().is_empty());
        std::fs::remove_dir_all(&dir).unwrap();
    }
    #[test]
    fn a_door_against_a_wall_cannot_open() {
        let dir = scratch("clear-door");
        let file = part(&dir, 600.0);
        let mut a = Assembly::new("Kitchen", "");
        a.add(&file, None, [0.0, 0.0, 0.0], 0.0).unwrap();
        execute(&mut a, "wall.add", &json!({"points": [[-1000.0, 700.0], [2000.0, 700.0]], "height": 2500.0, "thickness": 100.0})).unwrap();
        let found = a.clearance(1.0).unwrap();
        assert!(
            found
                .iter()
                .any(|f| f.contains("door") && f.contains("Wall")),
            "{found:?}"
        );
        let report = execute(&mut a, "project.validate", &json!({})).unwrap();
        assert!(!report["clearance"].as_array().unwrap().is_empty());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_drawer_against_a_wall_cannot_pull_out() {
        let dir = scratch("clear-drawer");
        let mut s = design::Session::new(Project::new("Drawers"));
        s.execute("material.add", &json!({"name": "Board", "thickness": 18.0}))
            .unwrap();
        s.execute("cabinet.add", &json!({"width": 600.0, "height": 720.0, "depth": 560.0, "material": "Board", "drawers": [200.0], "drawer_depth": 500.0, "position": [0.0, 0.0, 560.0]})).unwrap();
        let file = dir.join("drawers.cabprt");
        crate::write(&file, s.project.save()).unwrap();
        let mut a = Assembly::new("Kitchen", "");
        a.add(&file, None, [0.0, 0.0, 0.0], 0.0).unwrap();
        execute(&mut a, "wall.add", &json!({"points": [[-1000.0, 700.0], [2000.0, 700.0]], "height": 2500.0, "thickness": 100.0})).unwrap();
        let found = a.clearance(1.0).unwrap();
        assert!(found.iter().any(|f| f.contains("drawer")), "{found:?}");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_clear_layout_has_no_clearance_findings() {
        let dir = scratch("clear-ok");
        let file = part(&dir, 600.0);
        let mut a = Assembly::new("Kitchen", "");
        a.add(&file, None, [0.0, 0.0, 0.0], 0.0).unwrap();
        assert!(a.clearance(1.0).unwrap().is_empty());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_door_opening_into_another_instance_is_reported() {
        let dir = scratch("clear-instance");
        let file = part(&dir, 600.0);
        let mut a = Assembly::new("Kitchen", "");
        a.add(&file, None, [0.0, 0.0, 0.0], 0.0).unwrap();
        a.add(&file, Some("Front cabinet"), [600.0, 0.0, 1200.0], 180.0)
            .unwrap();
        let found = a.clearance(1.0).unwrap();
        assert!(
            found
                .iter()
                .any(|f| f.contains("door") && f.contains("Front cabinet")),
            "{found:?}"
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }
}

#[cfg(test)]
mod add_tests {
    use super::tests::*;
    use super::*;
    use serde_json::json;

    /// `instance.add` takes the `instance.set` overrides and `next_to` in the same call.
    #[test]
    fn instance_add_takes_overrides_and_next_to() {
        let dir = scratch("add-over");
        let file = part(&dir, 600.0);
        let mut a = Assembly::new("Kitchen", "");
        let first = execute(
            &mut a,
            "instance.add",
            &json!({"path": file, "name": "Left"}),
        )
        .unwrap();
        let id1 = first["id"].as_u64().unwrap();
        assert_eq!(first["position"][0], json!(0.0));
        let second = execute(
            &mut a,
            "instance.add",
            &json!({
                "path": file,
                "name": "Right",
                "width": 500.0,
                "next_to": {"id": id1, "side": "right", "gap": 10.0}
            }),
        )
        .unwrap();
        let id2 = second["id"].as_u64().unwrap();
        assert_eq!(
            second["position"][0].as_f64().unwrap(),
            610.0,
            "the second instance sits after the first plus the gap"
        );
        let i2 = a.instance(id2 as u32).unwrap();
        assert_eq!(i2.overrides.width, Some(500.0));
        assert_eq!(
            i2.resolved().unwrap().cabinets[0].width,
            500.0,
            "the override applies to the placed instance only"
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn component_instance_carries_furniture_bounds_and_export() {
        let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../examples/appliances/microwave.glb");
        if !src.is_file() {
            return;
        }
        let name = "Assembly microwave test";
        let _ = design::components::remove(name);
        design::components::import(&src, Some(name), Some("Microwave")).unwrap();
        let mut a = Assembly::new("Kitchen", "");
        let out = execute(
            &mut a,
            "component.add",
            &json!({"name": name, "position": [100.0, 0.0, 300.0], "rotation": 90.0}),
        )
        .unwrap();
        let id = out["id"].as_u64().unwrap() as u32;
        let (lo, hi) = a.instance(id).unwrap().bounds().unwrap().unwrap();
        assert!(
            lo[0] < 100.0 && hi[0] > 100.0,
            "placed around X: {lo:?} {hi:?}"
        );
        assert!(lo[1].abs() < 1e-6, "on the floor: {lo:?}");
        assert!(
            lo[2] < 300.0 && hi[2] > 300.0,
            "placed around Z: {lo:?} {hi:?}"
        );
        let furniture = a.furniture();
        assert!(
            furniture
                .iter()
                .any(|(owner, f, _)| *owner == id && f.name == name)
        );
        let copied = a.to_part_project("Copy").unwrap();
        assert!(
            design::furniture(&copied)
                .iter()
                .any(|(f, _)| f.name == name)
        );
        let scene = crate::scene_export::Scene::from_assembly(&a).unwrap();
        assert!(scene.nodes.iter().any(|n| !n.hardware.is_empty()));
        let budget = a.budget().unwrap();
        assert!(
            budget
                .rows
                .iter()
                .any(|r| r.kind == crate::budget::Kind::Hardware && r.name == name),
            "the component appears in the estimate"
        );
        let _ = design::components::remove(name);
    }
}
