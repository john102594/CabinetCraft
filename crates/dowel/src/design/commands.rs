//! Project commands: `Session::execute(command, JSON)` with undo and redo.

use super::*;

/// Editing state: the project and the undo history.
pub struct Session {
    pub project: Project,
    undo: Vec<Project>,
    redo: Vec<Project>,
}

/// Command reference: name → parameter description. Also shown by the CLI and MCP.
pub const COMMANDS: &[(&str, &str)] = &[
    ("project.get", "the whole project as JSON"),
    (
        "catalog",
        "every library in one read-only call: board materials, edge bandings, hardware, manufacturing methods, mount types and furniture templates",
    ),
    ("project.rename", "{name}"),
    (
        "guide.add",
        "{axis: x|y|z, at: mm} → {index}. A guide line across the model: x — vertical in the front view, y — horizontal, z — depth; dragged and resized parts snap to it",
    ),
    (
        "guide.set",
        "{index, at?, hidden?: true|false} — move, hide or show a guide line",
    ),
    ("guide.remove", "{index}"),
    ("guide.clear", "remove every guide line"),
    (
        "guide.hide_all",
        "hide every guide line (they stay in the project)",
    ),
    ("guide.show_all", "show every guide line"),
    (
        "material.add",
        "{name, thickness, article?, sheet?: [length, width], coef?, trim?: edge trim, kerf?: saw kerf, price?: per m², price_per_sheet?: true — show the price per sheet, weight?: kg per m²}",
    ),
    ("material.set", "{name, ...fields} — change a material"),
    (
        "material.replace",
        "{from, to, ids?} → {changed} — replace a material everywhere (carcass, doors, back panels, countertops, panels) or only in objects ids; changed counts template fields and panels",
    ),
    (
        "edge.replace",
        "{from, to, ids?} → {changed} — replace an edge banding everywhere or only in objects ids; changed counts template fields and panels",
    ),
    (
        "material.remove",
        "{name} — delete a material; refused while it is in use",
    ),
    (
        "edge.add",
        "{name, thickness, article?, width?, price?: per metre, deduct?: true — deduct the banding thickness from the part's cut size}",
    ),
    (
        "edge.set",
        "{name, ...fields} — change an edge banding (price per metre and so on)",
    ),
    (
        "edge.remove",
        "{name} — delete an edge banding; refused while parts use it",
    ),
    (
        "material.library",
        "the global board materials (the library of this machine)",
    ),
    (
        "material.library_add",
        "{name, thickness, article?, sheet?: [length, width], coef?, trim?: edge trim, kerf?: saw kerf, price?: per m², price_per_sheet?: true — show the price per sheet, weight?: kg per m², description?, grain?: true — the board has a grain direction, color?: [r, g, b], transparency?: 0–100 %, gloss?: 0–100 %} — add or replace a board material in the global library",
    ),
    ("material.library_set", "same as material.library_add"),
    (
        "material.library_remove",
        "{name} — delete it from the global library; projects keep their copies",
    ),
    (
        "material.use",
        "{name} — copy a global material into the project, replacing the project's copy of the same name",
    ),
    (
        "material.push",
        "{name} — copy a project material into the global library (an entry of the same name is replaced)",
    ),
    (
        "material.status",
        "the project's materials and whether each matches the global library",
    ),
    (
        "edge.library",
        "the global edge bandings (the library of this machine)",
    ),
    (
        "edge.library_add",
        "{name, thickness, article?, width?, price?: per metre, description?, texture?: image file, color?: [r, g, b], transparency?: 0–100 %, gloss?: 0–100 %} — add or replace an edge banding in the global library",
    ),
    ("edge.library_set", "same as edge.library_add"),
    (
        "edge.library_remove",
        "{name} — delete it from the global library; projects keep their copies",
    ),
    (
        "edge.use",
        "{name} — copy a global edge banding into the project, replacing the project's copy of the same name",
    ),
    (
        "edge.push",
        "{name} — copy a project edge banding into the global library (an entry of the same name is replaced)",
    ),
    (
        "edge.status",
        "the project's edge bandings and whether each matches the global library",
    ),
    (
        "method.list",
        "the global manufacturing methods (the library of this machine) and the default one for new cabinets",
    ),
    (
        "profile.list",
        "{} → {profiles}: reusable extruded profiles from the global library",
    ),
    (
        "profile.add",
        "{name, panel?: free panel id, note?, color?: [r,g,b]} — capture a free panel contour and thickness as a profile with its pivot at (0, 0), or pass {segs, thickness, material?} directly; replaces a profile with the same name",
    ),
    (
        "profile.remove",
        "{name} — delete a profile from the global library",
    ),
    (
        "component.list",
        "— the global 3D component library (appliances and other models)",
    ),
    (
        "component.import",
        "{path, name?, category?} — import a GLB, self-contained glTF or OBJ model into the global library, copying the file next to components.json",
    ),
    (
        "component.remove",
        "{name} — delete a component from the global library",
    ),
    (
        "component.add",
        "{name, position?: [x,y,z]} → {id} — place a library component in the project; the model's bounding-box minimum corner lands at position",
    ),
    (
        "method.default",
        "{name | null} — the method new cabinets and corner units use when none is chosen (null clears the mark; without one, a method named “Standard”/“Estándar” is used)",
    ),
    (
        "method.add",
        "{name, note?, priority?: sides|top-bottom, drawers?: {top?: 40, side?: 13, bottom?: 3, depth?: mm (0 — auto), bottom_placement?: inside|under}, gola?: {strip?: 70, lip?: 10, setback?: 30, gap?: 35} | null, carcass?: {top?: true|false, back?: true|false, rear_rail?: mm}} — add or replace a method in the global library",
    ),
    ("method.set", "same as method.add"),
    (
        "method.remove",
        "{name} — delete it from the global library; projects keep their copies",
    ),
    (
        "method.use",
        "{name} — copy a global method into the project (the cabinet then references it)",
    ),
    (
        "method.apply",
        "{name} — refresh the project's copy from the global library",
    ),
    (
        "method.status",
        "the project's methods and whether each matches the global library",
    ),
    (
        "hardware.library",
        "the global hardware catalogue (hinges, runners and handles of this machine)",
    ),
    (
        "hardware.library_add",
        "{name, kind: hinge|runner|handle, article?, unit?: pcs, price?, cup_diameter?, cup_depth?, cup_setback?, plate_diameter?, plate_depth?, plate_offset?, plate_spacing?, side_clearance?, screw_diameter?, screw_depth?, screw_front?, screw_back?, max_weight?, min_depth?, hole_diameter?, hole_depth?, hole_spacing?} — add or replace a hardware entry in the global catalogue",
    ),
    ("hardware.library_set", "same as hardware.library_add"),
    (
        "hardware.library_remove",
        "{name} — delete it from the global catalogue; projects keep their copies",
    ),
    (
        "hardware.use",
        "{name} — copy a catalogue entry into the project",
    ),
    (
        "hardware.push",
        "{name} — copy a project entry into the global catalogue",
    ),
    (
        "hardware.status",
        "the project's hardware and whether each matches the global catalogue",
    ),
    (
        "cabinet.add",
        "template?: <template.list id> — the preset fills its fields and the rest overrides it; {width, height, depth, material, name?, edge?, door_edge?: edge banding for the door leaves only, plinth?, legs?: true — the plinth on adjustable legs instead of a board (the adjustable_legs mount unless another mount is set), mount?: standing|anchored|french_cleat|hanging_rail|suspended|adjustable_legs|built_in|island, mount_clearance?: gap to the wall or ceiling, mm, mount_height?: fixing height above the bottom, mm; 0 — auto, anchor?: {setback?, count?, diameter?}, rail?: {length?, height?, offset?}, cleat?: {length?, height?, offset?}, back?, back_groove?: {offset?: 16, depth?: 8} — the back panel in grooves, door_type?: none|hinged|sliding, doors?, leaves?: 2|3 — sliding leaves, door_material?, door_gap?, style?: flat|gola|glass|frame — door style, handle?: none|bar|knob|gola — front handle, handle_length?: bar length, mm, handle_position?: top|middle|bottom, drawers?: [front heights, bottom up; 0 — auto], drawer_spaces?: [{section?: 0, bottom?: 0 — the space's floor above the bottom panel, like a shelf, heights: [front heights bottom up; 0 — auto], opening?: none|bar|knob|gola — how this stack opens, omitted — like the cabinet}] — one stack per space, a space runs from the floor or a shelf to the next shelf of its section or the top panel (replaces drawers), gola_top?: false — the profile between the fronts only, no strip above the top drawer, drawer_depth?, drawer_section?, fronts?: [{index, width?, height?, x?, y?}] — per-front overrides by generated index (drawer fronts bottom up, then doors left to right); width/height mm, x/y shift mm, method?: the manufacturing method, position?: [x,y,z]} → {id, door_type, sliding?}. A wall unit: plinth 0 and a position with height, e.g. [0, 1400, 250]",
    ),
    (
        "cabinet.set",
        "{id, ...cabinet fields} — change the parameters",
    ),
    ("cabinet.remove", "{id}"),
    (
        "mount.list",
        "the mount types with the wall and ceiling they need, the hardware each adds and the default fields",
    ),
    (
        "mount.validate",
        "{id | ...cabinet fields, wall?: true|false, ceiling?: true|false} → {valid, mount, issues}: a missing wall or ceiling, a clearance outside 0…200 mm, a missing rail or cleat, an anchor or mount point that does not fit",
    ),
    (
        "template.list",
        "the eight furniture presets as wizard fields: part kind, width, height, depth, plinth, doors, drawers and mount, each with the add command it creates",
    ),
    (
        "shelf.add",
        "{cabinet, height, section?, from?: bottom|top — top measures the gap from the cabinet top edge to the shelf top face}",
    ),
    ("shelf.remove", "{cabinet, index}"),
    (
        "partition.add",
        "{cabinet, x, from?: left|right — right measures from the cabinet right edge to the partition right face}",
    ),
    ("partition.remove", "{cabinet, index}"),
    (
        "joint.set",
        "{part, over} — make part run over another at their joint (its cut size grows, the other shrinks); reverses the opposite relation. over or part may be the front group key <cabinet>:front (all doors and drawer fronts); the back panel key <cabinet>:back is its nailed back panel",
    ),
    (
        "joint.clear",
        "{part, other} — drop an explicit priority between two parts (or a panel and the front group) and use the method rule again",
    ),
    (
        "joint.list",
        "{part} — the joints of a part (carcass panels, back panel and front group): a, b, winner, explicit, default_winner",
    ),
    (
        "oversize.set",
        "{part, reference, delta, axis?: x|y|z} — move the edge of part that faces reference by delta mm (positive grows, negative shrinks); 0 removes the edit. reference may be a part key or <owner>:front / <owner>:back to move the front or back edge along Z; axis picks the edge when the reference overlaps the part both ways (fronts against a side)",
    ),
    (
        "oversize.clear",
        "{part, reference} — drop the oversize and restore the part",
    ),
    (
        "part.set",
        "{key, offset?: [dx, dy, dz], material?: name | null, edges?: {material, segments, clip?} | null, null?: true|false} — per-part overrides (material or edges set to null clears that override; clip omitted uses the edge banding's deduct setting). null marks a generated part as a null panel: no material, thickness 0, kept as a line",
    ),
    (
        "part.clear",
        "{key} — drop every per-part override of a part",
    ),
    (
        "countertop.add",
        "{material, length, depth, position?: [x,y,z] of the left bottom back corner, edge?, name?} → {id}",
    ),
    ("countertop.set", "{id, ...fields}"),
    ("countertop.remove", "{id}"),
    (
        "corner.add",
        "{width_x, width_z, height, depth, material, edge?, plinth?, back?, shelves?: [heights], doors?: true, door_material?, door_gap?, method?, style?: flat|gola|glass|frame, handle?: none|bar|knob|gola, handle_length?, handle_position?: top|middle|bottom, handle_hardware?, position?: [x,y,z] of the back corner, name?} → {id}. An L-shaped corner unit: wings along X and Z from the room corner",
    ),
    ("corner.set", "{id, ...fields}"),
    ("corner.remove", "{id}"),
    (
        "panel.add",
        "{material, plane: front|horizontal|vertical, size: [a, b], position?: [x,y,z] min corner of the box, name?, texture?: Horizontal|Vertical|Default, kind?: body|back|door|drawer, block?, cabinet?} → {id}. With cabinet the panel hangs from that cabinet (position is in project coordinates, stored relative to the cabinet corner). Contour size: front — width×height, horizontal — width×depth, vertical — depth×height; thickness comes from the material",
    ),
    (
        "panel.fill",
        "{material, plane, at: [x, y] a point in the opening in the front view, gaps?: [4 offsets], count?: number of panels (1 by default; more than 1 are spread evenly in the opening with equal gaps), size?: [width, height] for a front panel (0 keeps the opening size; the panel stays anchored at the opening left/bottom), coordinate?: exact position along the placement axis (horizontal: bottom face Y; vertical: left face X; front: depth Z) when count is 1, unit?: mm|percent (percent of the reference span), reference?: cabinet|top|opening for horizontal (top — measured from the cabinet top to the shelf top), cabinet|right|opening for vertical (right — measured from the cabinet right side to the partition right face), front|back for a front panel (depth measured from the opening front or back), name?, kind?, cabinet?, block? — cabinet or exploded block to hang the panel in} → {id, ids?}. A panel filling the opening between the nearest parts (doors don't count), like “~” in Bazis. horizontal — bottom face at height y, gaps [left, right, back, front]; vertical — left face at x, gaps [back, front, bottom, top]; front — flush with the front of the opening by default, gaps [left, right, bottom, top]",
    ),
    (
        "panel.anchor",
        "{panel, reference, edge?: low|high (which reference corner: low by default), offset?: [dx, dy, dz]} — place a free panel relative to another part: all three low edges follow the reference corner plus the offset; replaces the panel's anchors",
    ),
    (
        "panel.anchor.clear",
        "{panel} — drop the relative anchors of a free panel",
    ),
    (
        "panel.dimension",
        "{panel, axis: x|y|z, edge?: low|high, reference, reference_edge?: low|high, offset?: mm, percent?: number} — set one driving dimension: the chosen edge of the panel follows that edge of the reference plus the offset; without offset it keeps the current position; percent measures from the chosen reference edge towards its opposite edge as a percentage of the reference part size along the axis and follows it when it resizes; replaces the dimension of the same panel, axis and edge",
    ),
    (
        "panel.dimension.remove",
        "{panel, axis: x|y|z, edge?: low|high} — remove one driving dimension of a free panel",
    ),
    (
        "panel.edge",
        "{id, segments: [edge numbers], edge: edge banding name | null, clip?: override — by default the edge banding's deduct setting decides} — edge banding on panel edges; null removes it",
    ),
    (
        "panel.groove",
        "{id, segment: edge number, width, depth, offset?: from the edge, mm (0), face?: back|front} → {index}. A groove along a straight panel edge, the whole edge long",
    ),
    ("panel.groove_remove", "{id, index} — remove a panel groove"),
    (
        "panel.box",
        "{id, lo: [x,y,z], hi: [x,y,z]} — an axis-aligned rectangular panel fills the box (size handles); across the thickness the box equals the thickness",
    ),
    (
        "panel.resize",
        "{id, size: [a, b]} — new size of a rectangular panel (edge banding is kept)",
    ),
    (
        "panel.corner",
        "{id, at: [x, y] a contour vertex, radius? | chamfer?} — a fillet or chamfer of a corner between two lines",
    ),
    (
        "panel.cutout",
        "{id, center: [x, y], radius? | size?: [w, h]} — a round or rectangular cut-out",
    ),
    (
        "panel.contour",
        "{id, segs: [{Line:{a,b}} | {Arc:{a,b,c,ccw}} | {Circle:{c,r}}]} — the whole contour (in panel axes); closure and self-intersections are checked",
    ),
    (
        "object.move",
        "{ids: [numbers], d: [dx, dy, dz]} — move cabinets, units, countertops, panels, blocks",
    ),
    (
        "object.rotate",
        "{ids, axis: x|y|z, angle: degrees, center?: [x,y,z]} — rotate panels and blocks (templates after “Explode”)",
    ),
    (
        "object.mirror",
        "{ids, axis: x|y|z, at: plane coordinate, copy?: true — a mirrored copy} → {ids}",
    ),
    (
        "object.copy",
        "{ids, d: [dx, dy, dz], count?: n} → {ids} — copies offset by d, 2d, … (an array)",
    ),
    ("object.remove", "{ids} — delete objects"),
    (
        "object.reparent",
        "{ids, block?: block id; none — the project root} — move panels, blocks and hardware into another block; they stay where they are",
    ),
    (
        "block.create",
        "{ids, name?} → {id} — group panels and blocks into a block",
    ),
    (
        "block.resize",
        "{id, width?, height?, depth?} → {width, height, depth, size} — resize a block overall: panels move and scale along the axes, board thickness stays",
    ),
    (
        "block.explode",
        "{id} — explode a block: its contents move to the project root",
    ),
    (
        "fastener.add",
        "{kind: fastener name, a, b: numbers of two joined panels (the edge of one on the face of the other), positions?: [mm along the joint], outside?: true — cam cup outside} → {id}. Holes with coordinates appear on both panels; built-in kinds: “Confirmat 7x50”, “Minifix 15 cam”, “Dowel 8x30”, “Shelf support 5”",
    ),
    (
        "fastener.auto",
        "{kind, ids?: [panels], outside?: true} → {ids} — fasteners on every panel joint (like “Fasteners on joints” in Bazis). Cabinets and corner units have the fastener parameter",
    ),
    (
        "fastener.set",
        "{id, outside?: true — cam cup outside the carcass (inside by default)}",
    ),
    ("fastener.remove", "{id}"),
    (
        "door.add",
        "{at: [x, y] a point in the opening in the front view, material, mount?: overlay|half|inset (overlay by default), double?: true, gap?: 2, edge?, hinges?: left|right|none, cabinet?, block? — cabinet or exploded block to hang the door in} → {block id}. A door with hinges: a ⌀35 cup in the door, the plate in the side; the number of hinges depends on height",
    ),
    (
        "drawers.add",
        "{at, material, heights: [fronts, bottom up; 0 — auto, sharing the rest of the opening], mount?: overlay|half|inset, gap?: 2, depth?: runner length, bottom?: bottom material, edge?, cabinet?, block? — cabinet or exploded block to hang the drawers in} → {block id}. Drawers into an opening: boxes, fronts, runners with drilling in the sides",
    ),
    (
        "front.resize",
        "{cabinet, front: generated front number (0-based: drawer fronts bottom up, then doors), height} → {heights, space}. A drawer front takes the height and the other fronts of its space are rescaled proportionally so the stack keeps its height; the drawer boxes follow",
    ),
    (
        "sliding_door.add",
        "{at?: [x, y] a point in the opening in the front view | position?: [x,y,z] of the opening's bottom-left-front corner, opening_w, opening_h, material, n?: 2, overlap?: 50, tracks?: 2, top_track_h?: 40, bottom_guide_h?: 20, top_clearance?: 10, bottom_clearance?: 10, side_clearance?: 10, edge?, hardware_kit?} → {id, leaf, track_len, warnings}. Sliding leaves in front of an opening; `cabinet` may replace at/opening fields",
    ),
    (
        "sliding_door.set",
        "{id, ...fields} — change a sliding-door system",
    ),
    ("sliding_door.remove", "{id}"),
    (
        "sliding_door.validate",
        "{id | ...fields} → {valid, issues, summary}: leaf sizes, track length, weight and kit limits",
    ),
    (
        "furniture.add",
        "{path: a .fr3d, GLB, glTF or OBJ model, position?: [x,y,z] min corner of the box, name?} → {id}. A hardware or 3D component model: its holes go into the panels it touches; move it with object.move/rotate",
    ),
    (
        "fastener.def",
        "{name, holes: [{panel: a|b, at, at_t?, at_tb?, dir, diameter, depth, depth_t?}], offset, step, min, max, grid?: 32 — spacing a multiple of it, centred, rows?: [below, above] — spare holes in A} — a custom fastener for the catalogue (joint coordinates: X into panel b, Y along b's normal, Z along the joint)",
    ),
    (
        "panel.set",
        "{id, name?, material?, frame?: {origin, x, y, z}, null?: true, ...fields} — a panel of the object tree; null makes it a zero-thickness material-less line that still bounds openings",
    ),
    ("panel.remove", "{id}"),
    (
        "block.set",
        "{id, name?, frame?} — a block of the object tree",
    ),
    ("block.remove", "{id} — a block with all its contents"),
    (
        "cabinet.explode",
        "{id, skip?: [roles]} — explode a cabinet: its parts become panels of a block with the same number (likewise corner.explode, countertop.explode); parts whose role (<id>:<role>) is in skip are left out",
    ),
    (
        "cut.plan",
        "the consolidated cut list of the project (identical parts grouped)",
    ),
    (
        "cut.run",
        "{name?, engine?: \"optimizer\" | \"greedy\", sheet?: [length, width], kerf?, trim?} → run summary; the run is kept in the project",
    ),
    ("cut.history", "the kept cut runs and the selected one"),
    ("cut.select", "{id} — choose the run to export"),
    ("cut.remove", "{id}"),
    (
        "cut.refresh",
        "re-nest every kept run after the project changed",
    ),
    (
        "budget.get",
        "boards (m²), edge banding (m) and hardware with prices",
    ),
    (
        "budget.set_price",
        "{kind: board|edge|hardware, name, price} — a price override kept in the project",
    ),
    ("budget.clear_price", "{kind, name}"),
    (
        "parts",
        "the parts list: key, name, material, length, width, thickness, cabinet",
    ),
    (
        "check",
        "model check: overlapping panels, fasteners and hardware without a panel, parts larger than a sheet → [{kind, message, parts}]",
    ),
    ("undo", "undo the last change"),
    ("redo", "redo what was undone"),
];

fn field<'a>(p: &'a Value, key: &str) -> Result<&'a Value, String> {
    p.get(key)
        .ok_or_else(|| format!("the “{key}” parameter is missing"))
}
fn f(p: &Value, key: &str) -> Result<f64, String> {
    field(p, key)?
        .as_f64()
        .ok_or_else(|| format!("“{key}” must be a number"))
}
fn s<'a>(p: &'a Value, key: &str) -> Result<&'a str, String> {
    field(p, key)?
        .as_str()
        .ok_or_else(|| format!("“{key}” must be a string"))
}
pub(super) fn idx(p: &Value, key: &str) -> Result<usize, String> {
    field(p, key)?
        .as_u64()
        .map(|v| v as usize)
        .ok_or_else(|| format!("“{key}” must be a whole number ≥ 0"))
}

/// Overlays the fields of `patch` onto `base` (except `except`) and parses the result back.
pub(super) fn patch<T: Serialize + for<'de> Deserialize<'de>>(
    base: &T,
    patch: &Value,
    except: &str,
) -> Result<T, String> {
    let mut v = serde_json::to_value(base).map_err(|e| e.to_string())?;
    let (Some(obj), Some(changes)) = (v.as_object_mut(), patch.as_object()) else {
        return Err("the parameters must be an object".into());
    };
    for (k, val) in changes {
        if k != except {
            obj.insert(k.clone(), val.clone());
        }
    }
    serde_json::from_value(v).map_err(|e| format!("parameters: {e}"))
}

impl Session {
    pub fn new(project: Project) -> Self {
        Session {
            project,
            undo: Vec::new(),
            redo: Vec::new(),
        }
    }

    /// Replaces the whole project (script result): one undo entry; the project must build.
    pub fn apply_project(&mut self, mut next: Project) -> Result<(), String> {
        next.normalize_part_ids();
        let parts = build(&next)?;
        next.prune_part_edits(&parts);
        self.undo.push(std::mem::replace(&mut self.project, next));
        self.redo.clear();
        Ok(())
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }
    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    /// Executes a command. The change is applied only if the product still builds afterwards.
    pub fn execute(&mut self, cmd: &str, p: &Value) -> Result<Value, String> {
        match cmd {
            "project.get" => return serde_json::to_value(&self.project).map_err(|e| e.to_string()),
            "catalog" => return Ok(super::catalog::all()),
            "check" => {
                return serde_json::to_value(super::analysis::analyze(&self.project)?)
                    .map_err(|e| e.to_string());
            }
            "parts" => {
                let parts = build(&self.project)?;
                return Ok(Value::Array(
                    parts
                        .iter()
                        .map(|part| {
                            let (l, w) = part.panel.cut_size();
                            json!({
                                "pos": part.panel.pos, "key": part.key, "name": part.panel.name, "owner": part.owner,
                                "material": crate::panel::material_name(&part.panel.material),
                                "length": l, "width": w, "thickness": part.panel.thickness,
                            })
                        })
                        .collect(),
                ));
            }
            "undo" | "redo" => {
                let (from, to) = if cmd == "undo" {
                    (&mut self.undo, &mut self.redo)
                } else {
                    (&mut self.redo, &mut self.undo)
                };
                let prev = from.pop().ok_or("nothing to undo/redo")?;
                to.push(std::mem::replace(&mut self.project, prev));
                return Ok(Value::Null);
            }
            _ => {}
        }
        let mut next = self.project.clone();
        let out = apply(&mut next, cmd, p)?;
        next.normalize_part_ids();
        let parts = build(&next)?;
        next.prune_part_edits(&parts);
        // Nothing changed (a guide line where one already is): no empty undo step.
        if next != self.project {
            self.undo.push(std::mem::replace(&mut self.project, next));
            self.redo.clear();
        }
        Ok(out)
    }

    /// Runs a command on a copy of the project: the same validation and the same result,
    /// without touching the project or the undo history (`dry_run`).
    pub fn preview(&self, cmd: &str, p: &Value) -> Result<Value, String> {
        Session::new(self.project.clone()).execute(cmd, p)
    }
}

/// Nesting settings from a command: sheet (length × width), kerf and trim.
fn cut_params(v: &Value) -> Result<crate::nest::Params, String> {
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

fn cabinet_mut<'a>(pr: &'a mut Project, p: &Value, key: &str) -> Result<&'a mut Cabinet, String> {
    let id = idx(p, key)? as u32;
    pr.cabinets
        .iter_mut()
        .find(|c| c.id == id)
        .ok_or_else(|| format!("no cabinet {id}"))
}

/// Project item with an id and a name: countertop, corner unit.
trait Item: Serialize + for<'de> Deserialize<'de> {
    fn id(&self) -> u32;
    fn name(&mut self) -> &mut String;
}
impl Item for Countertop {
    fn id(&self) -> u32 {
        self.id
    }
    fn name(&mut self) -> &mut String {
        &mut self.name
    }
}
impl Item for Corner {
    fn id(&self) -> u32 {
        self.id
    }
    fn name(&mut self) -> &mut String {
        &mut self.name
    }
}

/// Commands `*.add` (→ {id}), `*.set` {id, ...fields}, `*.remove` {id} over a list of items.
fn item<T: Item>(
    list: &mut Vec<T>,
    next_id: u32,
    cmd: &str,
    p: &Value,
    what: &str,
) -> Result<Value, String> {
    if cmd.ends_with(".add") {
        let id = next_id;
        let mut v = p.clone();
        v.as_object_mut()
            .ok_or("the parameters must be an object")?
            .insert("id".into(), json!(id));
        let mut x: T = serde_json::from_value(v).map_err(|e| format!("{what}: {e}"))?;
        if x.name().is_empty() {
            *x.name() = format!("{what} {id}");
        }
        list.push(x);
        return Ok(json!({ "id": id }));
    }
    let id = idx(p, "id")? as u32;
    let i = list
        .iter()
        .position(|x| x.id() == id)
        .ok_or_else(|| format!("{what}: no number {id}"))?;
    if cmd.ends_with(".set") {
        list[i] = patch(&list[i], p, "id")?;
    } else {
        list.remove(i);
    }
    Ok(Value::Null)
}

/// A board material fit for the global library: named, with positive sizes and a per-cent finish.
fn check_material(m: &Material) -> Result<(), String> {
    if m.name.trim().is_empty() {
        return Err("a material needs a name".into());
    }
    if !(m.thickness > 0.0 && m.sheet.0 > 0.0 && m.sheet.1 > 0.0 && m.coef > 0.0) {
        return Err("thickness, sheet size and factor must be greater than zero".into());
    }
    if m.price < 0.0 || m.weight < 0.0 {
        return Err("price and weight cannot be negative".into());
    }
    if !(0.0..=100.0).contains(&m.transparency) || !(0.0..=100.0).contains(&m.gloss) {
        return Err("transparency and gloss are percentages from 0 to 100".into());
    }
    Ok(())
}

/// An edge banding fit for the global library: named, with a positive thickness and a per-cent finish.
fn check_edge(e: &EdgeMaterial) -> Result<(), String> {
    if e.name.trim().is_empty() {
        return Err("an edge banding needs a name".into());
    }
    if e.thickness <= 0.0 {
        return Err("thickness must be greater than zero".into());
    }
    if e.price < 0.0 {
        return Err("price cannot be negative".into());
    }
    if !(0.0..=100.0).contains(&e.transparency) || !(0.0..=100.0).contains(&e.gloss) {
        return Err("transparency and gloss are percentages from 0 to 100".into());
    }
    Ok(())
}

fn apply(pr: &mut Project, cmd: &str, p: &Value) -> Result<Value, String> {
    // `cabinet.add`, `corner.add` and `countertop.add` accept `template: "<id>"`: the preset fills
    // its fields and the rest of the parameters override what the caller changed.
    let merged;
    let p = match cmd {
        "cabinet.add" | "corner.add" | "countertop.add" => {
            if let Some(id) = p.get("template").and_then(Value::as_str) {
                let t = templates::by_id(id).ok_or_else(|| {
                    format!("unknown template “{id}”: use an id from template.list")
                })?;
                if t.command() != cmd {
                    return Err(format!(
                        "template “{id}” is created with {}, not {cmd}",
                        t.command()
                    ));
                }
                let material = p
                    .get("material")
                    .and_then(Value::as_str)
                    .unwrap_or_default();
                let (_, mut base) = t.add_command(material);
                if let (Some(obj), Some(extra)) = (base.as_object_mut(), p.as_object()) {
                    for (key, value) in extra {
                        if key != "template" {
                            obj.insert(key.clone(), value.clone());
                        }
                    }
                }
                merged = base;
                &merged
            } else {
                p
            }
        }
        _ => p,
    };
    match cmd {
        "project.rename" => pr.name = s(p, "name")?.into(),
        "guide.add" => {
            let g: Guide = serde_json::from_value(p.clone()).map_err(|e| format!("guide: {e}"))?;
            if let Some(i) = pr
                .guides
                .iter()
                .position(|o| o.axis == g.axis && (o.at - g.at).abs() < 0.5)
            {
                // A hidden line in that place comes back.
                pr.guides[i].hidden = false;
                return Ok(json!({ "index": i }));
            }
            pr.guides.push(g);
            return Ok(json!({ "index": pr.guides.len() - 1 }));
        }
        "guide.set" => {
            let i = idx(p, "index")?;
            let axis = pr
                .guides
                .get(i)
                .ok_or_else(|| format!("no guide {i}"))?
                .axis;
            if let Some(h) = p.get("hidden") {
                pr.guides[i].hidden = h.as_bool().ok_or("hidden: true or false")?;
            }
            if p.get("at").is_some() {
                let at = f(p, "at")?;
                // Moved onto another line of the same axis: one line stays.
                if let Some(j) = pr
                    .guides
                    .iter()
                    .enumerate()
                    .position(|(j, o)| j != i && o.axis == axis && (o.at - at).abs() < 0.5)
                {
                    // The line that stays is shown: a visible line dropped there must not vanish.
                    pr.guides[j].hidden = false;
                    pr.guides.remove(i);
                } else {
                    pr.guides[i].at = at;
                }
            }
        }
        "guide.hide_all" | "guide.show_all" => {
            for g in &mut pr.guides {
                g.hidden = cmd == "guide.hide_all";
            }
        }
        "guide.remove" => {
            let i = idx(p, "index")?;
            if i >= pr.guides.len() {
                return Err(format!("no guide {i}"));
            }
            pr.guides.remove(i);
        }
        "guide.clear" => pr.guides.clear(),
        "material.add" => {
            let m: Material =
                serde_json::from_value(p.clone()).map_err(|e| format!("material: {e}"))?;
            if pr.materials.iter().any(|x| x.name == m.name) {
                return Err(format!("material “{}” already exists", m.name));
            }
            if !(m.thickness > 0.0 && m.sheet.0 > 0.0 && m.sheet.1 > 0.0 && m.coef > 0.0) {
                return Err("thickness, sheet size and factor must be greater than zero".into());
            }
            if m.price < 0.0 || m.weight < 0.0 {
                return Err("price and weight cannot be negative".into());
            }
            pr.materials.push(m);
        }
        "material.set" => {
            let name = s(p, "name")?;
            let i = pr
                .materials
                .iter()
                .position(|m| m.name == name)
                .ok_or_else(|| format!("no material “{name}”"))?;
            let m: Material = patch(&pr.materials[i], p, "name")?;
            if m.price < 0.0 || m.weight < 0.0 {
                return Err("price and weight cannot be negative".into());
            }
            pr.materials[i] = m;
        }
        "material.remove" => {
            let name = s(p, "name")?;
            let i = pr
                .materials
                .iter()
                .position(|m| m.name == name)
                .ok_or_else(|| format!("no material “{name}”"))?;
            pr.materials.remove(i);
            // Parts without their own material don't build, so it is used somewhere.
            if build(pr).is_err() {
                return Err(format!(
                    "material “{name}” is used by parts — replace it there first"
                ));
            }
        }
        "edge.remove" => {
            let name = s(p, "name")?;
            let i = pr
                .edges
                .iter()
                .position(|e| e.name == name)
                .ok_or_else(|| format!("no edge banding “{name}”"))?;
            let templates = pr
                .cabinets
                .iter()
                .map(|c| &c.edge)
                .chain(pr.corners.iter().map(|c| &c.edge))
                .chain(pr.countertops.iter().map(|c| &c.edge));
            let mut used = templates.flatten().any(|e| e == name);
            used |= pr
                .panels()
                .iter()
                .flat_map(|p| &p.edges)
                .any(|e| e.material.split('\r').next() == Some(name));
            if used {
                return Err(format!(
                    "edge banding “{name}” is on parts — remove or replace it there first"
                ));
            }
            pr.edges.remove(i);
        }
        "material.replace" | "edge.replace" => return replace(pr, cmd, p),
        "edge.set" => {
            let name = s(p, "name")?;
            let i = pr
                .edges
                .iter()
                .position(|e| e.name == name)
                .ok_or_else(|| format!("no edge banding “{name}”"))?;
            let e: EdgeMaterial = patch(&pr.edges[i], p, "name")?;
            if e.price < 0.0 {
                return Err("price and weight cannot be negative".into());
            }
            pr.edges[i] = e;
            pr.sync_edge_clip();
        }
        "edge.add" => {
            let e: EdgeMaterial =
                serde_json::from_value(p.clone()).map_err(|e| format!("edge banding: {e}"))?;
            if pr.edges.iter().any(|x| x.name == e.name) {
                return Err(format!("edge banding “{}” already exists", e.name));
            }
            if e.price < 0.0 {
                return Err("price and weight cannot be negative".into());
            }
            pr.edges.push(e);
        }
        "material.library" => return Ok(json!({ "materials": catalog::load_materials() })),
        "material.library_add" | "material.library_set" => {
            let m: Material =
                serde_json::from_value(p.clone()).map_err(|e| format!("material: {e}"))?;
            check_material(&m)?;
            return Ok(json!({ "materials": catalog::upsert_material(m)? }));
        }
        "material.library_remove" => {
            let name = s(p, "name")?;
            return Ok(json!({ "materials": catalog::remove_material(name)? }));
        }
        "material.use" => {
            let name = s(p, "name")?;
            let m = catalog::load_materials()
                .into_iter()
                .find(|m| m.name == name)
                .ok_or_else(|| format!("no material “{name}” in the library"))?;
            match pr.materials.iter_mut().find(|x| x.name == m.name) {
                Some(slot) => *slot = m.clone(),
                None => pr.materials.push(m.clone()),
            }
            return Ok(json!({ "material": m, "materials": pr.materials }));
        }
        "material.push" => {
            let name = s(p, "name")?;
            let m = pr.material(name)?.clone();
            check_material(&m)?;
            return Ok(json!({ "material": m, "materials": catalog::upsert_material(m)? }));
        }
        "material.status" => {
            let library = catalog::load_materials();
            let list: Vec<Value> = pr
                .materials
                .iter()
                .map(|m| {
                    // A missing library entry is not current: the library has nothing to compare with.
                    let current = library
                        .iter()
                        .find(|l| l.name == m.name)
                        .is_some_and(|l| l == m);
                    json!({ "name": m.name, "current": current })
                })
                .collect();
            return Ok(json!({ "materials": list }));
        }
        "edge.library" => return Ok(json!({ "edges": catalog::load_edges() })),
        "edge.library_add" | "edge.library_set" => {
            let e: EdgeMaterial =
                serde_json::from_value(p.clone()).map_err(|e| format!("edge banding: {e}"))?;
            check_edge(&e)?;
            return Ok(json!({ "edges": catalog::upsert_edge(e)? }));
        }
        "edge.library_remove" => {
            let name = s(p, "name")?;
            return Ok(json!({ "edges": catalog::remove_edge(name)? }));
        }
        "edge.use" => {
            let name = s(p, "name")?;
            let e = catalog::load_edges()
                .into_iter()
                .find(|e| e.name == name)
                .ok_or_else(|| format!("no edge banding “{name}” in the library"))?;
            match pr.edges.iter_mut().find(|x| x.name == e.name) {
                Some(slot) => *slot = e.clone(),
                None => pr.edges.push(e.clone()),
            }
            pr.sync_edge_clip();
            return Ok(json!({ "edge": e, "edges": pr.edges }));
        }
        "edge.push" => {
            let name = s(p, "name")?;
            let e = pr
                .edges
                .iter()
                .find(|e| e.name == name)
                .cloned()
                .ok_or_else(|| format!("no edge banding “{name}”"))?;
            check_edge(&e)?;
            return Ok(json!({ "edge": e, "edges": catalog::upsert_edge(e)? }));
        }
        "edge.status" => {
            let library = catalog::load_edges();
            let list: Vec<Value> = pr
                .edges
                .iter()
                .map(|e| {
                    // A missing library entry is not current: the library has nothing to compare with.
                    let current = library
                        .iter()
                        .find(|l| l.name == e.name)
                        .is_some_and(|l| l == e);
                    json!({ "name": e.name, "current": current })
                })
                .collect();
            return Ok(json!({ "edges": list }));
        }
        "profile.list" => {
            return Ok(json!({ "profiles": super::profiles::load() }));
        }
        "profile.add" => {
            let name = s(p, "name")?;
            let mut profile = if let Some(pid) = p.get("panel").and_then(Value::as_u64) {
                let fp = pr
                    .panel(pid as u32)
                    .cloned()
                    .ok_or_else(|| format!("no free panel {pid}"))?;
                let thickness = pr.material(&fp.material)?.thickness;
                let mut profile = super::Profile::from_panel(&fp, name, thickness)?;
                if let Some(note) = p.get("note").and_then(Value::as_str) {
                    profile.note = note.to_string();
                }
                if let Some(color) = p.get("color")
                    && !color.is_null()
                {
                    profile.color = Some(
                        serde_json::from_value(color.clone()).map_err(|e| format!("color: {e}"))?,
                    );
                }
                profile
            } else {
                let mut profile: super::Profile =
                    serde_json::from_value(p.clone()).map_err(|e| format!("profile: {e}"))?;
                profile.name = name.to_string();
                profile
            };
            profile.normalise()?;
            let list = super::profiles::upsert(profile.clone())?;
            return Ok(json!({ "profile": profile, "profiles": list }));
        }
        "profile.remove" => {
            let name = s(p, "name")?;
            let list = super::profiles::remove(name)?;
            return Ok(json!({ "profiles": list }));
        }
        "component.list" => {
            return Ok(json!({ "components": super::components::load() }));
        }
        "component.import" => {
            let path = s(p, "path")?;
            let name = p.get("name").and_then(Value::as_str);
            let category = p.get("category").and_then(Value::as_str);
            let (component, list) =
                super::components::import(std::path::Path::new(path), name, category)?;
            return Ok(json!({ "component": component, "components": list }));
        }
        "component.remove" => {
            let name = s(p, "name")?;
            let list = super::components::remove(name)?;
            return Ok(json!({ "components": list }));
        }
        "component.add" => {
            let name = s(p, "name")?;
            let component = super::components::load()
                .into_iter()
                .find(|c| c.name == name)
                .ok_or_else(|| format!("no component “{name}” in the library"))?;
            let path = super::components::model_path(&component)
                .ok_or("no config directory for components")?;
            let model = crate::library::read(&path)?;
            let position: [f64; 3] = match p.get("position") {
                None | Some(Value::Null) => [0.0; 3],
                Some(v) => {
                    serde_json::from_value(v.clone()).map_err(|e| format!("position: {e}"))?
                }
            };
            let origin = std::array::from_fn(|k| position[k] - model.lo[k]);
            let id = pr.next_id();
            pr.objects.push(Object::Furniture(Furniture {
                id,
                name: component.name.clone(),
                kind: if component.category.is_empty() {
                    crate::i18n::t("Component")
                } else {
                    component.category.clone()
                },
                source: path.display().to_string(),
                frame: Frame {
                    origin,
                    ..Frame::IDENTITY
                },
                holes: Vec::new(),
                lo: model.lo,
                hi: model.hi,
            }));
            return Ok(json!({ "id": id }));
        }
        "method.list" => {
            return Ok(json!({
                "methods": methods::load(),
                "default": methods::default_name(),
            }));
        }
        "method.default" => {
            let methods = methods::load();
            let name = match p.get("name") {
                Some(Value::Null) | None => None,
                Some(Value::String(name)) => Some(name.as_str()),
                Some(_) => return Err("name: a method name or null".into()),
            };
            if let Some(name) = name
                && !methods.iter().any(|m| m.name == name)
            {
                return Err(format!("no method “{name}” in the library"));
            }
            methods::save_with_default(&methods, name)?;
            return Ok(json!({ "default": name }));
        }
        "method.add" | "method.set" => {
            let m: Method =
                serde_json::from_value(p.clone()).map_err(|e| format!("method: {e}"))?;
            if m.name.trim().is_empty() {
                return Err("a method needs a name".into());
            }
            if !(m.drawers.top >= 0.0
                && m.drawers.side >= 0.0
                && m.drawers.bottom >= 0.0
                && m.drawers.depth.is_finite()
                && m.drawers.depth >= 0.0)
            {
                return Err("drawer rules cannot be negative".into());
            }
            if let Some(g) = m.gola
                && !(g.strip > 0.0 && g.lip >= 0.0 && g.setback >= 0.0 && g.gap >= 0.0)
            {
                return Err("gola: strip > 0, lip, setback and gap ≥ 0".into());
            }
            if !(m.carcass.rear_rail.is_finite() && m.carcass.rear_rail >= 0.0) {
                return Err("carcass: rear_rail must be zero or more, mm".into());
            }
            let list = methods::upsert(m.clone())?;
            return Ok(json!({ "method": m, "revision": m.revision(), "methods": list }));
        }
        "method.remove" => {
            let name = s(p, "name")?;
            let list = methods::remove(name)?;
            return Ok(json!({ "methods": list }));
        }
        "method.use" | "method.apply" => {
            let name = s(p, "name")?;
            let m = methods::load()
                .into_iter()
                .find(|m| m.name == name)
                .ok_or_else(|| format!("no method “{name}” in the library"))?;
            let old_gola = pr
                .methods
                .iter()
                .find(|x| x.name == m.name)
                .map(|x| x.gola.is_some());
            match pr.methods.iter_mut().find(|x| x.name == m.name) {
                Some(slot) => *slot = m.clone(),
                None => pr.methods.push(m.clone()),
            }
            // A library change that adds or removes the gola profile moves the furniture that followed it.
            let new_gola = m.gola.is_some();
            if let Some(old_gola) = old_gola
                && old_gola != new_gola
            {
                let name = m.name.as_str();
                for c in pr
                    .cabinets
                    .iter_mut()
                    .filter(|c| c.method.as_deref() == Some(name))
                {
                    if c.gola == old_gola {
                        c.gola = new_gola;
                    }
                }
                for c in pr
                    .corners
                    .iter_mut()
                    .filter(|c| c.method.as_deref() == Some(name))
                {
                    if c.gola == old_gola {
                        c.gola = new_gola;
                    }
                }
            }
            return Ok(json!({ "method": m, "revision": m.revision() }));
        }
        "method.status" => {
            let global = methods::load();
            let list: Vec<Value> = pr
                .methods
                .iter()
                .map(|m| {
                    let current = global
                        .iter()
                        .find(|g| g.name == m.name)
                        .is_some_and(|g| g.revision() == m.revision());
                    json!({ "name": m.name, "revision": m.revision(), "current": current })
                })
                .collect();
            return Ok(json!({ "methods": list }));
        }
        "hardware.library" => return Ok(json!({ "hardware": hardware_catalog::load() })),
        "hardware.library_add" | "hardware.library_set" => {
            let h: Hardware =
                serde_json::from_value(p.clone()).map_err(|e| format!("hardware: {e}"))?;
            h.validate()?;
            return Ok(json!({ "hardware": hardware_catalog::upsert(h)? }));
        }
        "hardware.library_remove" => {
            let name = s(p, "name")?;
            return Ok(json!({ "hardware": hardware_catalog::remove(name)? }));
        }
        "hardware.use" => {
            let name = s(p, "name")?;
            let library = hardware_catalog::load();
            let builtin = hardware_catalog::builtin();
            let h = hardware_catalog::find(&library, name)
                .or_else(|| hardware_catalog::find(&builtin, name))
                .cloned()
                .ok_or_else(|| format!("no hardware “{name}” in the catalogue"))?;
            match pr.hardware.iter_mut().find(|x| x.name == h.name) {
                Some(slot) => *slot = h.clone(),
                None => pr.hardware.push(h.clone()),
            }
            return Ok(json!({ "hardware": h, "hardware_list": pr.hardware }));
        }
        "hardware.push" => {
            let name = s(p, "name")?;
            let h = pr
                .hardware
                .iter()
                .find(|h| h.name == name || h.matches(name))
                .cloned()
                .ok_or_else(|| format!("no hardware “{name}” in the project"))?;
            h.validate()?;
            return Ok(
                json!({ "hardware": h, "hardware_list": hardware_catalog::upsert(h.clone())? }),
            );
        }
        "hardware.status" => {
            let library = hardware_catalog::load();
            let list: Vec<Value> = pr
                .hardware
                .iter()
                .map(|h| {
                    let current = library
                        .iter()
                        .find(|l| l.name == h.name)
                        .is_some_and(|l| l == h);
                    json!({ "name": h.name, "current": current })
                })
                .collect();
            return Ok(json!({ "hardware": list }));
        }
        "cut.plan" => {
            let groups = crate::cut::consolidated(&build(pr)?);
            return Ok(json!({
                "groups": groups,
                "parts": groups.iter().map(|g| g.qty).sum::<usize>(),
                "area": groups.iter().map(|g| g.length * g.width * g.qty as f64).sum::<f64>() / 1e6,
            }));
        }
        "cut.run" => {
            let groups = crate::cut::consolidated(&build(pr)?);
            if groups.is_empty() {
                return Err("the project has no parts to cut".into());
            }
            let params = cut_params(p)?;
            let name = p.get("name").and_then(Value::as_str).unwrap_or("Cut run");
            let sheets = crate::cut::sheet_map(&pr.materials, params);
            let engine = crate::cut::engine_arg(p)?;
            let id = crate::cut::run_with(engine, &mut pr.cut, &groups, params, &sheets, name);
            let run = pr.cut.get(id).ok_or("the run disappeared")?;
            return Ok(run.summary());
        }
        "cut.history" => {
            let runs: Vec<Value> = pr.cut.runs.iter().map(|r| r.summary()).collect();
            return Ok(json!({"runs": runs, "selected": pr.cut.selected}));
        }
        "cut.select" => {
            let id = idx(p, "id")? as u32;
            pr.cut.select(id)?;
            return Ok(json!({"selected": id}));
        }
        "cut.remove" => {
            let id = idx(p, "id")? as u32;
            if !pr.cut.remove(id) {
                return Err(format!("no cut run {id}"));
            }
            return Ok(json!({"removed": id}));
        }
        "cut.refresh" => {
            let groups = crate::cut::consolidated(&build(pr)?);
            let sheets = crate::cut::sheet_map(&pr.materials, cut_params(p)?);
            pr.cut.refresh(&groups, &sheets);
            return Ok(json!({"runs": pr.cut.runs.len()}));
        }
        "budget.get" => {
            let parts = build(pr)?;
            let hardware = hardware(pr)?;
            let sheets = pr.cut.selected_run().map_or(0, |r| r.sheets());
            let b = crate::budget::build(
                &parts,
                &pr.materials,
                &pr.edges,
                &hardware,
                sheets,
                &pr.prices,
            );
            return Ok(json!({"budget": b, "prices": pr.prices}));
        }
        "budget.set_price" => {
            let kind = budget_kind(p)?;
            let name = s(p, "name")?;
            let price = f(p, "price")?;
            pr.prices.insert(crate::budget::key(kind, name), price);
            return Ok(json!({"prices": pr.prices}));
        }
        "budget.clear_price" => {
            let kind = budget_kind(p)?;
            let name = s(p, "name")?;
            pr.prices.remove(&crate::budget::key(kind, name));
            return Ok(json!({"prices": pr.prices}));
        }
        "mount.list" | "mount.validate" => return mount::command(pr, cmd, p),
        "template.list" => return Ok(templates::list()),
        "cabinet.add" => {
            let id = pr.next_id();
            let door_type = p
                .get("door_type")
                .and_then(Value::as_str)
                .unwrap_or("hinged")
                .to_string();
            if !matches!(door_type.as_str(), "none" | "hinged" | "sliding") {
                return Err("door_type must be none, hinged or sliding".into());
            }
            let leaves = p.get("leaves").and_then(Value::as_u64).unwrap_or(2) as u32;
            if door_type == "sliding" && !(2..=3).contains(&leaves) {
                return Err("sliding leaves must be 2 or 3".into());
            }
            let mut v = p.clone();
            let obj = v
                .as_object_mut()
                .ok_or("the parameters must be an object")?;
            obj.insert("id".into(), json!(id));
            obj.remove("door_type");
            obj.remove("leaves");
            let mut c: Cabinet = serde_json::from_value(v).map_err(|e| format!("cabinet: {e}"))?;
            if door_type != "hinged" {
                c.doors = 0;
            }
            c.apply_fronts(p);
            if c.name.is_empty() {
                c.name = crate::i18n::t(format!("Cabinet {id}"));
            }
            ensure_method(pr, c.method.as_deref())?;
            // A new cabinet using a method with a gola profile starts handleless unless gola was given.
            if p.get("gola").is_none()
                && let Some(gola) = c
                    .method
                    .as_deref()
                    .and_then(|name| pr.methods.iter().find(|m| m.name == name))
                    .map(|m| m.gola.is_some())
            {
                c.gola = gola;
            }
            ensure_hardware(
                pr,
                c.hinge.as_deref(),
                c.runner.as_deref(),
                c.handle_hardware.as_deref(),
            )?;
            pr.cabinets.push(c);
            if door_type == "sliding" {
                let summary = sliding::command(
                    pr,
                    "sliding_door.add",
                    &json!({ "cabinet": id, "n": leaves }),
                )?;
                return Ok(json!({ "id": id, "door_type": door_type, "sliding": summary }));
            }
            return Ok(json!({ "id": id, "door_type": door_type }));
        }
        "cabinet.set" => {
            let id = idx(p, "id")? as u32;
            let method_changed = p.get("method").is_some();
            let gola_given = p.get("gola").is_some();
            let c = cabinet_mut(pr, p, "id")?;
            let old_material = c.material.clone();
            *c = patch(&*c, p, "id")?;
            if c.material != old_material {
                let new_material = c.material.clone();
                replace_inherited_material(&mut c.parts, &old_material, &new_material);
            }
            if p.get("partitions").is_some() && p.get("partitions_from_right").is_none() {
                c.partitions_from_right.clear();
            }
            c.partitions_from_right.resize(c.partitions.len(), false);
            c.apply_fronts(p);
            let name = c.method.clone();
            let (hinge, runner, handle) =
                (c.hinge.clone(), c.runner.clone(), c.handle_hardware.clone());
            ensure_method(pr, name.as_deref())?;
            ensure_hardware(pr, hinge.as_deref(), runner.as_deref(), handle.as_deref())?;
            // Switching an existing cabinet to a method with a gola profile enables the
            // handleless fronts; a method without one turns them off unless gola was explicit.
            if method_changed
                && !gola_given
                && let Some(m) = name
                    .as_deref()
                    .and_then(|n| pr.methods.iter().find(|m| m.name == n))
                && let Some(c) = pr.cabinets.iter_mut().find(|c| c.id == id)
            {
                c.gola = m.gola.is_some();
            }
        }
        "cabinet.remove" => {
            let id = idx(p, "id")? as u32;
            let n = pr.cabinets.len();
            pr.cabinets.retain(|c| c.id != id);
            if pr.cabinets.len() == n {
                return Err(format!("no cabinet {id}"));
            }
        }
        "shelf.add" => {
            let value = f(p, "height")?;
            let from_top = match p.get("from").and_then(Value::as_str) {
                None | Some("bottom") => false,
                Some("top") => true,
                Some(other) => {
                    return Err(format!("from: “bottom” or “top”, not “{other}”"));
                }
            };
            let shelf = Shelf {
                id: 0,
                section: p.get("section").and_then(Value::as_u64).unwrap_or(0) as usize,
                height: value,
                null: p.get("null").and_then(Value::as_bool).unwrap_or(false),
                top_gap: from_top.then_some(value),
            };
            cabinet_mut(pr, p, "cabinet")?.shelves.push(shelf);
        }
        "shelf.remove" => {
            let i = idx(p, "index")?;
            let c = cabinet_mut(pr, p, "cabinet")?;
            if i >= c.shelves.len() {
                return Err(format!("no shelf {i}"));
            }
            c.shelves.remove(i);
        }
        "partition.add" => {
            let x = f(p, "x")?;
            let from_right = match p.get("from").and_then(Value::as_str) {
                None | Some("left") => false,
                Some("right") => true,
                Some(other) => {
                    return Err(format!("from: “left” or “right”, not “{other}”"));
                }
            };
            let c = cabinet_mut(pr, p, "cabinet")?;
            c.partitions.push(x);
            c.partitions_from_right.resize(c.partitions.len(), false);
            if let Some(last) = c.partitions_from_right.last_mut() {
                *last = from_right;
            }
        }
        "partition.remove" => {
            let i = idx(p, "index")?;
            let c = cabinet_mut(pr, p, "cabinet")?;
            if i >= c.partitions.len() {
                return Err(format!("no partition {i}"));
            }
            c.partitions.remove(i);
            c.partitions_from_right.resize(c.partitions.len(), false);
            if i < c.partition_ids.len() {
                c.partition_ids.remove(i);
            }
        }
        "joint.set" => {
            let part = s(p, "part")?.to_string();
            let over = s(p, "over")?.to_string();
            if part == over {
                return Err(format!("a part cannot run over itself ({part})"));
            }
            let keys: std::collections::BTreeSet<String> =
                build(pr)?.into_iter().map(|p| p.key).collect();
            for k in [&part, &over] {
                if !keys.contains(k) && !pr.is_front_group_key(k) {
                    return Err(format!("no part “{k}”"));
                }
            }
            // One relation per pair: setting it also removes the opposite direction.
            for e in &mut pr.part_edits {
                if e.key == over || e.key == part {
                    e.priority_over.retain(|k| k != &part && k != &over);
                }
            }
            match pr.part_edits.iter_mut().find(|e| e.key == part) {
                Some(e) => e.priority_over.push(over),
                None => pr.part_edits.push(PartEdit {
                    key: part,
                    priority_over: vec![over],
                    ..Default::default()
                }),
            }
            pr.part_edits.retain(|e| !e.is_empty());
            check_priority_cycles(&pr.part_edits)?;
        }
        "joint.clear" => {
            let part = s(p, "part")?.to_string();
            let other = s(p, "other")?.to_string();
            for e in &mut pr.part_edits {
                if e.key == part || e.key == other {
                    e.priority_over.retain(|k| k != &part && k != &other);
                }
            }
            pr.part_edits.retain(|e| !e.is_empty());
        }
        "joint.list" => {
            let part = s(p, "part")?;
            return Ok(json!(pr.carcass_joints(part)));
        }
        "oversize.set" => {
            let part = s(p, "part")?.to_string();
            let reference = s(p, "reference")?.to_string();
            let delta = field(p, "delta")?
                .as_f64()
                .ok_or("“delta” must be a number of mm")?;
            if !delta.is_finite() {
                return Err(format!("delta {delta} is not a finite number"));
            }
            if part == reference {
                return Err(format!(
                    "a part cannot take its oversize from itself ({part})"
                ));
            }
            let axis = match p.get("axis") {
                None | Some(Value::Null) => None,
                Some(v) => match v.as_str() {
                    Some("x") => Some(0),
                    Some("y") => Some(1),
                    Some("z") => Some(2),
                    _ => return Err("axis: “x”, “y” or “z”".into()),
                },
            };
            let built = build(pr)?;
            let Some(target) = built.iter().find(|p| p.key == part) else {
                return Err(format!("no part “{part}”"));
            };
            let direction_ok = match reference.split_once(':') {
                Some((owner, role)) => {
                    (role == "front" || role == "back")
                        && owner.parse::<u32>().ok() == Some(target.owner)
                }
                None => false,
            };
            if !built.iter().any(|p| p.key == reference) && !direction_ok {
                return Err(format!("no part “{reference}”"));
            }
            if delta == 0.0 {
                if let Some(e) = pr.part_edits.iter_mut().find(|e| e.key == part) {
                    e.oversize.retain(|o| o.reference != reference);
                }
            } else {
                let e = match pr.part_edits.iter_mut().find(|e| e.key == part) {
                    Some(e) => e,
                    None => {
                        pr.part_edits.push(PartEdit {
                            key: part.clone(),
                            ..Default::default()
                        });
                        pr.part_edits.last_mut().expect("just pushed")
                    }
                };
                match e.oversize.iter_mut().find(|o| o.reference == reference) {
                    Some(o) => {
                        o.delta = delta;
                        o.axis = axis;
                    }
                    None => e.oversize.push(Oversize {
                        reference,
                        delta,
                        axis,
                    }),
                }
            }
            pr.part_edits.retain(|e| !e.is_empty());
        }
        "oversize.clear" => {
            let part = s(p, "part")?.to_string();
            let reference = s(p, "reference")?.to_string();
            for e in &mut pr.part_edits {
                if e.key == part {
                    e.oversize.retain(|o| o.reference != reference);
                }
            }
            pr.part_edits.retain(|e| !e.is_empty());
        }
        "part.set" => {
            let key = s(p, "key")?.to_string();
            let built = build(pr)?;
            if !built.iter().any(|part| part.key == key) {
                return Err(format!("no part “{key}”"));
            }
            // Parse and validate before taking the mutable borrow of the stored edit.
            let offset = match p.get("offset") {
                Some(Value::Null) => Some([0.0; 3]),
                Some(v) => {
                    let d: [f64; 3] =
                        serde_json::from_value(v.clone()).map_err(|e| format!("offset: {e}"))?;
                    if let Some(bad) = d.iter().find(|x| !x.is_finite()) {
                        return Err(format!("offset {bad} is not a finite number"));
                    }
                    Some(d)
                }
                None => None,
            };
            let material = match p.get("material") {
                Some(Value::Null) => Some(None),
                Some(v) => match v.as_str() {
                    Some(name) => Some(Some(pr.material(name)?.name.clone())),
                    None => return Err("“material” must be a material name or null".into()),
                },
                None => None,
            };
            let edges = match p.get("edges") {
                Some(Value::Null) => Some(None),
                Some(v) => {
                    let set: EdgeSet =
                        serde_json::from_value(v.clone()).map_err(|e| format!("edges: {e}"))?;
                    if !pr.edges.iter().any(|e| e.name == set.material) {
                        return Err(format!("no edge banding “{}”", set.material));
                    }
                    if !(0.0..=50.0).contains(&set.allowance) {
                        return Err(format!("allowance {} mm outside 0…50", set.allowance));
                    }
                    Some(Some(set))
                }
                None => None,
            };
            let null_panel = match p.get("null") {
                None => None,
                Some(v) if v.is_boolean() => Some(v.as_bool().unwrap_or(false)),
                Some(Value::Null) => Some(false),
                Some(_) => return Err("“null” must be true or false".into()),
            };
            if null_panel.is_some()
                && let Some(part) = built.iter().find(|part| part.key == key)
                && part.id != 0
            {
                return Err("null: free panels use panel.set with null".into());
            }
            let i = match pr.part_edits.iter().position(|e| e.key == key) {
                Some(i) => i,
                None => {
                    pr.part_edits.push(PartEdit {
                        key: key.clone(),
                        ..Default::default()
                    });
                    pr.part_edits.len() - 1
                }
            };
            let edit = &mut pr.part_edits[i];
            if let Some(d) = offset {
                edit.offset = d;
            }
            if let Some(m) = material {
                edit.material = m;
            }
            if let Some(e) = edges {
                edit.edges = e;
            }
            if let Some(n) = null_panel {
                edit.null = n;
            }
            pr.part_edits.retain(|e| !e.is_empty());
        }
        "part.clear" => {
            let key = s(p, "key")?;
            pr.part_edits.retain(|e| e.key != key);
        }
        "countertop.add" | "countertop.set" | "countertop.remove" => {
            let id = pr.next_id();
            return item(&mut pr.countertops, id, cmd, p, "Countertop");
        }
        "corner.add" | "corner.set" | "corner.remove" => {
            let id = pr.next_id();
            let method_changed = cmd == "corner.add" || p.get("method").is_some();
            let gola_given = p.get("gola").is_some();
            let out = item(&mut pr.corners, id, cmd, p, "Corner unit")?;
            if cmd != "corner.remove" {
                let cid = if cmd == "corner.add" {
                    out.get("id").and_then(Value::as_u64).unwrap_or(0) as u32
                } else {
                    idx(p, "id")? as u32
                };
                let (method, hardware) = {
                    let c = pr
                        .corners
                        .iter_mut()
                        .find(|c| c.id == cid)
                        .ok_or_else(|| format!("Corner unit: no number {cid}"))?;
                    c.apply_fronts(p);
                    (c.method.clone(), c.handle_hardware.clone())
                };
                ensure_method(pr, method.as_deref())?;
                ensure_hardware(pr, None, None, hardware.as_deref())?;
                // Selecting a method applies its gola profile unless gola was given explicitly.
                if method_changed
                    && !gola_given
                    && let Some(gola) = method
                        .as_deref()
                        .and_then(|name| pr.methods.iter().find(|m| m.name == name))
                        .map(|m| m.gola.is_some())
                    && let Some(c) = pr.corners.iter_mut().find(|c| c.id == cid)
                {
                    c.gola = gola;
                }
            }
            return Ok(out);
        }
        "panel.add" => return panel_add(pr, p),
        "panel.fill" => return panel_fill(pr, p),
        "panel.edge" => return panel_edge(pr, p),
        "panel.groove" => return panel_groove(pr, p),
        "panel.groove_remove" => {
            let (id, index) = (idx(p, "id")? as u32, idx(p, "index")?);
            let Some(Object::Panel(fp)) = find_object_mut(pr, id) else {
                return Err(format!("no panel {id}"));
            };
            if index >= fp.grooves.len() {
                return Err(format!(
                    "the panel has {} grooves, there is no groove {index}",
                    fp.grooves.len()
                ));
            }
            fp.grooves.remove(index);
            return Ok(Value::Null);
        }
        "door.add" => return fronts::door(pr, p),
        "drawers.add" => return fronts::drawers(pr, p),
        "front.resize" => {
            let cabinet = idx(p, "cabinet")? as u32;
            let front = idx(p, "front")?;
            let height = f(p, "height")?;
            return fronts::resize_drawer(pr, cabinet, front, height);
        }
        "sliding_door.add"
        | "sliding_door.set"
        | "sliding_door.remove"
        | "sliding_door.validate" => return sliding::command(pr, cmd, p),
        "furniture.add" => {
            let path = s(p, "path")?;
            let m = crate::library::read(std::path::Path::new(path))?;
            let position: [f64; 3] = match p.get("position") {
                Some(v) => {
                    serde_json::from_value(v.clone()).map_err(|e| format!("position: {e}"))?
                }
                None => [0.0; 3],
            };
            let id = pr.next_id();
            let name = p
                .get("name")
                .and_then(Value::as_str)
                .map_or(m.name.clone(), str::to_string);
            // The model's bounding box min corner lands at `position`.
            let origin = std::array::from_fn(|k| position[k] - m.lo[k]);
            pr.objects.push(Object::Furniture(Furniture {
                id,
                name,
                kind: m.kind,
                source: path.to_string(),
                frame: Frame {
                    origin,
                    ..Frame::IDENTITY
                },
                holes: m.holes,
                lo: m.lo,
                hi: m.hi,
            }));
            return Ok(json!({ "id": id }));
        }
        "fastener.add" | "fastener.remove" | "fastener.set" | "fastener.auto" | "fastener.def" => {
            return fastener_cmd(pr, cmd, p);
        }
        "panel.contour" | "panel.corner" | "panel.cutout" | "panel.resize" | "panel.box" => {
            return shape::command(pr, cmd, p);
        }
        "object.move" | "object.rotate" | "object.mirror" | "object.copy" | "object.remove"
        | "object.reparent" | "block.create" | "block.explode" => {
            return actions::command(pr, cmd, p);
        }
        "block.resize" => return super::block_resize::command(pr, p),
        "cabinet.explode" | "corner.explode" | "countertop.explode" => {
            let skip: Vec<String> = match p.get("skip") {
                None | Some(Value::Null) => Vec::new(),
                Some(v) => serde_json::from_value(v.clone()).map_err(|e| format!("skip: {e}"))?,
            };
            return explode(pr, idx(p, "id")? as u32, &skip);
        }
        "panel.set" | "block.set" => {
            let id = idx(p, "id")? as u32;
            match find_object_mut(pr, id) {
                Some(Object::Panel(x)) if cmd == "panel.set" => *x = patch(&*x, p, "id")?,
                Some(Object::Block(x)) if cmd == "block.set" => {
                    let children = std::mem::take(&mut x.children);
                    *x = patch(&*x, p, "id")?;
                    x.children = children;
                }
                _ => {
                    return Err(format!(
                        "no {} {id}",
                        if cmd == "panel.set" { "part" } else { "block" }
                    ));
                }
            }
        }
        "panel.anchor" => {
            let panel = idx(p, "panel")? as u32;
            let reference = s(p, "reference")?.to_string();
            let built = build(pr)?;
            let Some(_me) = built.iter().find(|q| q.id == panel && q.id != 0) else {
                return Err(format!("no panel {panel}"));
            };
            let Some(target) = built.iter().find(|q| q.key == reference) else {
                return Err(format!("no part “{reference}”"));
            };
            if target.id == panel {
                return Err("a panel cannot be anchored to itself".into());
            }
            let reference_edge = match p.get("edge").and_then(Value::as_str) {
                None | Some("low") => false,
                Some("high") => true,
                Some(other) => {
                    return Err(format!("edge: “low” or “high”, not “{other}”"));
                }
            };
            let offset: [f64; 3] = match p.get("offset") {
                None | Some(Value::Null) => [0.0; 3],
                Some(v) => serde_json::from_value(v.clone()).map_err(|e| format!("offset: {e}"))?,
            };
            if offset.iter().any(|v| !v.is_finite()) {
                return Err("offset: finite millimetres are required".into());
            }
            let edges: [bool; 3] = match p.get("edges") {
                None | Some(Value::Null) => [false; 3],
                Some(v) => {
                    let list: Vec<String> =
                        serde_json::from_value(v.clone()).map_err(|e| format!("edges: {e}"))?;
                    let mut out = [false; 3];
                    if list.len() != 3 {
                        return Err("edges: three values are required (x, y, z)".into());
                    }
                    for (i, name) in list.iter().enumerate() {
                        out[i] = match name.as_str() {
                            "low" => false,
                            "high" => true,
                            other => {
                                return Err(format!("edges: “low” or “high”, not “{other}”"));
                            }
                        };
                    }
                    out
                }
            };
            pr.panel_anchors.retain(|a| a.panel != panel);
            for axis in 0..3 {
                pr.panel_anchors.push(super::PanelAnchor {
                    panel,
                    axis,
                    edge: edges[axis],
                    reference: reference.clone(),
                    reference_edge,
                    offset: offset[axis],
                    percent: None,
                    dimension: false,
                });
            }
        }
        "panel.anchor.clear" => {
            let panel = idx(p, "panel")? as u32;
            pr.panel_anchors.retain(|a| a.panel != panel);
        }
        "panel.dimension" => {
            let panel = idx(p, "panel")? as u32;
            let axis = match p.get("axis").and_then(Value::as_str) {
                Some("x") => 0,
                Some("y") => 1,
                Some("z") => 2,
                _ => return Err("axis: x, y or z".into()),
            };
            let edge = match p.get("edge").and_then(Value::as_str) {
                None | Some("low") => false,
                Some("high") => true,
                Some(other) => {
                    return Err(format!("edge: “low” or “high”, not “{other}”"));
                }
            };
            let reference = s(p, "reference")?.to_string();
            let reference_edge = match p.get("reference_edge").and_then(Value::as_str) {
                None | Some("low") => false,
                Some("high") => true,
                Some(other) => {
                    return Err(format!("reference_edge: “low” or “high”, not “{other}”"));
                }
            };
            let built = build(pr)?;
            let me = built
                .iter()
                .find(|q| q.id == panel && q.id != 0)
                .ok_or_else(|| format!("no panel {panel}"))?;
            let target = built
                .iter()
                .find(|q| q.key == reference)
                .ok_or_else(|| format!("no part “{reference}”"))?;
            if target.id == panel {
                return Err("a panel cannot take its dimension from itself".into());
            }
            let percent = match p.get("percent") {
                None | Some(Value::Null) => None,
                Some(v) => {
                    let pct = v.as_f64().ok_or("percent: a number is required")?;
                    if !pct.is_finite() {
                        return Err("percent must be a finite number".into());
                    }
                    Some(pct)
                }
            };
            let offset = match p.get("offset") {
                None | Some(Value::Null) => {
                    if let Some(pct) = percent {
                        let size = target.size[axis];
                        let direction = if reference_edge { -1.0 } else { 1.0 };
                        direction * pct / 100.0 * size
                    } else {
                        let base = if reference_edge {
                            target.origin[axis] + target.size[axis]
                        } else {
                            target.origin[axis]
                        };
                        let own = if edge {
                            me.origin[axis] + me.size[axis]
                        } else {
                            me.origin[axis]
                        };
                        own - base
                    }
                }
                Some(v) => {
                    let d = v.as_f64().ok_or("offset: a number in mm is required")?;
                    if !d.is_finite() {
                        return Err("offset must be a finite number".into());
                    }
                    d
                }
            };
            pr.panel_anchors
                .retain(|a| !(a.panel == panel && a.axis == axis && a.edge == edge));
            pr.panel_anchors.push(super::PanelAnchor {
                panel,
                axis,
                edge,
                reference,
                reference_edge,
                offset,
                percent,
                dimension: true,
            });
        }
        "panel.dimension.remove" => {
            let panel = idx(p, "panel")? as u32;
            let axis = match p.get("axis").and_then(Value::as_str) {
                Some("x") => 0,
                Some("y") => 1,
                Some("z") => 2,
                _ => return Err("axis: x, y or z".into()),
            };
            let edge = match p.get("edge").and_then(Value::as_str) {
                None | Some("low") => false,
                Some("high") => true,
                Some(other) => {
                    return Err(format!("edge: “low” or “high”, not “{other}”"));
                }
            };
            pr.panel_anchors
                .retain(|a| !(a.panel == panel && a.axis == axis && a.edge == edge));
        }
        "panel.remove" | "block.remove" => {
            let id = idx(p, "id")? as u32;
            let want_block = cmd == "block.remove";
            match find_object_mut(pr, id) {
                Some(Object::Block(_)) if want_block => {}
                Some(Object::Panel(_)) if !want_block => {}
                _ => {
                    return Err(format!(
                        "no {} {id}",
                        if want_block { "block" } else { "part" }
                    ));
                }
            }
            remove_object(pr, id);
            pr.prune_fasteners();
        }
        _ => return Err(format!("unknown command “{cmd}”")),
    }
    Ok(Value::Null)
}

/// Explodes a template (cabinet, corner unit, countertop): its parts become panels of a block
/// with the same id and name. After that they are edited one by one; template parameters no longer apply.
fn explode(pr: &mut Project, id: u32, skip: &[String]) -> Result<Value, String> {
    let name = (pr
        .cabinets
        .iter()
        .find(|c| c.id == id)
        .map(|c| c.name.clone()))
    .or_else(|| {
        pr.corners
            .iter()
            .find(|c| c.id == id)
            .map(|c| c.name.clone())
    })
    .or_else(|| {
        pr.countertops
            .iter()
            .find(|c| c.id == id)
            .map(|c| c.name.clone())
    })
    .ok_or_else(|| format!("no cabinet, corner unit or countertop {id}"))?;
    let prefix = format!("{id}:");
    let parts: Vec<Part> = build(pr)?
        .into_iter()
        .filter(|p| {
            p.owner == id
                && !p
                    .key
                    .strip_prefix(&prefix)
                    .is_some_and(|role| skip.iter().any(|s| s == role))
        })
        .collect();
    let mut children = Vec::new();
    let mut ids = pr.next_id()..;
    for (next, part) in ids.by_ref().zip(parts) {
        let m = pr
            .materials
            .iter()
            .find(|m| {
                full(&m.name, &m.article) == part.panel.material
                    && m.thickness == part.panel.thickness
            })
            .ok_or_else(|| format!("no material “{}”", part.panel.material))?;
        children.push(Object::Panel(FreePanel {
            id: next,
            name: part.panel.name,
            pos: String::new(),
            designation: part.panel.designation,
            material: m.name.clone(),
            segs: part.panel.segs,
            texture: part.panel.texture,
            edges: part.panel.edges,
            holes: part.panel.holes,
            grooves: part.panel.grooves,
            kind: part.kind,
            null: false,
            frame: part.panel.frame.ok_or("a part without a position")?,
        }));
    }
    // A cabinet's legs become hardware of the block, else the exploded unit would stand on nothing.
    let legs = pr
        .cabinets
        .iter()
        .find(|c| c.id == id && c.legs && c.plinth > 0.0)
        .map(super::legs)
        .unwrap_or_default();
    for (next, (leg, frame)) in ids.zip(legs) {
        children.push(Object::Furniture(Furniture {
            id: next,
            frame,
            ..leg
        }));
    }
    pr.cabinets.retain(|c| c.id != id);
    pr.corners.retain(|c| c.id != id);
    pr.countertops.retain(|c| c.id != id);
    pr.objects.push(Object::Block(Block {
        id,
        name,
        frame: Frame::IDENTITY,
        children,
    }));
    Ok(json!({ "id": id }))
}

/// Fasteners: `fastener.add` (between two panels), `fastener.auto` (on all panel joints),
/// `fastener.remove`, `fastener.def` (add or replace a fastener in the library).
fn fastener_cmd(pr: &mut Project, cmd: &str, p: &Value) -> Result<Value, String> {
    match cmd {
        "fastener.def" => {
            let d: crate::fasteners::Def =
                serde_json::from_value(p.clone()).map_err(|e| format!("fastener: {e}"))?;
            if d.holes.is_empty()
                || !(d.step > 0.0 && d.offset >= 0.0 && d.min >= 1 && d.max >= d.min)
            {
                return Err(
                    "fastener: holes, step > 0, offset ≥ 0, 1 ≤ min ≤ max are required".into(),
                );
            }
            if !(d.grid >= 0.0 && d.grid.is_finite())
                || d.rows.iter().any(|&r| r > 10)
                || d.price < 0.0
            {
                return Err(
                    "fastener: grid ≥ 0 and at most 10 spare holes each way are required".into(),
                );
            }
            // An existing entry is replaced where it is, so the catalogue keeps its order.
            let mut defs = pr.defs();
            match defs.iter_mut().find(|x| x.name == d.name) {
                Some(x) => *x = d,
                None => defs.push(d),
            }
            pr.fastener_defs = defs;
            Ok(Value::Null)
        }
        "fastener.set" => {
            let id = idx(p, "id")? as u32;
            let f = pr
                .fasteners
                .iter_mut()
                .find(|f| f.id == id)
                .ok_or_else(|| format!("no fastener {id}"))?;
            if let Some(o) = p.get("outside") {
                f.outside = o.as_bool().ok_or("outside: true or false")?;
            }
            Ok(Value::Null)
        }
        "fastener.remove" => {
            let id = idx(p, "id")? as u32;
            let n = pr.fasteners.len();
            pr.fasteners.retain(|f| f.id != id);
            if n == pr.fasteners.len() {
                Err(format!("no fastener {id}"))
            } else {
                Ok(Value::Null)
            }
        }
        "fastener.add" => {
            let kind = s(p, "kind")?.to_string();
            pr.def(&kind)?;
            let (a, b) = (idx(p, "a")? as u32, idx(p, "b")? as u32);
            let parts = build(pr)?;
            let find = |id: u32| {
                parts
                    .iter()
                    .position(|q| q.id == id)
                    .ok_or_else(|| format!("no panel {id}"))
            };
            let (ia, ib) = (find(a)?, find(b)?);
            if crate::fasteners::joint(&parts, ia, ib)
                .or_else(|| crate::fasteners::joint(&parts, ib, ia))
                .is_none()
            {
                return Err(format!(
                    "panels {a} and {b} do not join: the edge of one must touch the face of the other"
                ));
            }
            let positions = match p.get("positions") {
                Some(v) => {
                    Some(serde_json::from_value(v.clone()).map_err(|e| format!("positions: {e}"))?)
                }
                None => None,
            };
            let id = pr.next_id();
            let outside = p.get("outside").and_then(Value::as_bool).unwrap_or(false);
            pr.fasteners.push(FastenerInst {
                id,
                kind,
                a,
                b,
                positions,
                outside,
            });
            Ok(json!({ "id": id }))
        }
        _ => {
            // fastener.auto: on all joints among panels `ids` (or all tree panels).
            let kind = s(p, "kind")?.to_string();
            let outside = p.get("outside").and_then(Value::as_bool).unwrap_or(false);
            pr.def(&kind)?;
            let parts = build(pr)?;
            let wanted: Option<Vec<u32>> = match p.get("ids") {
                Some(v) => {
                    Some(serde_json::from_value(v.clone()).map_err(|e| format!("ids: {e}"))?)
                }
                None => None,
            };
            let ids: Vec<usize> = (0..parts.len())
                .filter(|&i| {
                    parts[i].id != 0 && wanted.as_ref().is_none_or(|w| w.contains(&parts[i].id))
                })
                .collect();
            let mut added = Vec::new();
            for j in crate::fasteners::joints(&parts, &ids) {
                let (a, b) = (parts[j.a].id, parts[j.b].id);
                if pr
                    .fasteners
                    .iter()
                    .any(|f| (f.a, f.b) == (a, b) || (f.a, f.b) == (b, a))
                {
                    continue;
                }
                let id = pr.next_id();
                pr.fasteners.push(FastenerInst {
                    id,
                    kind: kind.clone(),
                    a,
                    b,
                    positions: None,
                    outside,
                });
                added.push(id);
            }
            Ok(json!({ "ids": added }))
        }
    }
}

/// `panel.edge`: edge banding on the edges (contour segments) of a tree panel; `edge: null` removes it.
/// A groove along a straight edge of a tree panel, the whole edge long: `offset` from the edge into the panel,
/// `width` across, `depth` into the board from the back face (or the front one).
fn panel_groove(pr: &mut Project, p: &Value) -> Result<Value, String> {
    let id = idx(p, "id")? as u32;
    let segment = idx(p, "segment")?;
    let width = f(p, "width")?;
    let depth = f(p, "depth")?;
    let offset = p.get("offset").and_then(Value::as_f64).unwrap_or(0.0);
    let front = match p.get("face").and_then(Value::as_str) {
        None | Some("back") => false,
        Some("front") => true,
        Some(f) => return Err(format!("face: “back” or “front”, not “{f}”")),
    };
    let material = match find_object_mut(pr, id) {
        Some(Object::Panel(fp)) => fp.material.clone(),
        _ => return Err(format!("no panel {id}")),
    };
    let thickness = pr.material(&material)?.thickness;
    if !(width > 0.0 && offset >= 0.0 && depth > 0.0 && depth < thickness) {
        return Err(format!(
            "groove: width > 0, offset ≥ 0 and 0 < depth < {thickness} mm are required"
        ));
    }
    let Some(Object::Panel(fp)) = find_object_mut(pr, id) else {
        return Err(format!("no panel {id}"));
    };
    let Some(&Seg::Line { a, b }) = fp.segs.get(segment) else {
        return Err(format!(
            "edge {segment}: a groove runs along a straight edge of the panel"
        ));
    };
    // Into the panel: to the left of the edge or to the right, depending on which way the contour goes round.
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    let len = dx.hypot(dy);
    if len < 1e-6 {
        return Err(format!(
            "edge {segment}: a groove runs along a straight edge of the panel"
        ));
    }
    let (nx, ny) = (-dy / len, dx / len);
    let at = |off: f64| {
        [
            (a[0] + b[0]) / 2.0 + nx * off,
            (a[1] + b[1]) / 2.0 + ny * off,
        ]
    };
    let side = if inside(&fp.segs, at(0.5)) { 1.0 } else { -1.0 };
    // The far side of the groove must still be inside the panel (checked at the middle of the edge).
    if !inside(&fp.segs, at(side * (offset + width - 0.01))) {
        return Err(format!(
            "groove: {} mm from edge {segment} goes outside the panel",
            offset + width
        ));
    }
    let across = if side > 0.0 {
        [offset, offset + width]
    } else {
        [-(offset + width), -offset]
    };
    let z = if front {
        [thickness - depth, thickness]
    } else {
        [0.0, depth]
    };
    fp.grooves.push(crate::panel::Groove {
        name: crate::i18n::t("Groove"),
        path: [a, b],
        across,
        z,
    });
    Ok(json!({ "index": fp.grooves.len() - 1 }))
}

/// Point inside a closed contour (even-odd over its tessellation).
fn inside(segs: &[Seg], pt: [f64; 2]) -> bool {
    let mut odd = false;
    for s in segs {
        // `tessellate` leaves out the segment's end point; a circle ends where it starts.
        let mut pts = crate::contour::tessellate(s, 0.1);
        let end = match s {
            Seg::Circle { .. } => pts[0],
            _ => crate::contour::ends(s).1,
        };
        pts.push(end);
        for w in pts.windows(2) {
            let (p, q) = (w[0], w[1]);
            if (p[1] > pt[1]) != (q[1] > pt[1])
                && pt[0] < p[0] + (pt[1] - p[1]) / (q[1] - p[1]) * (q[0] - p[0])
            {
                odd = !odd;
            }
        }
    }
    odd
}

/// Mass replacement of a material (carcass, doors, back panels, countertops, free panels) or an edge banding,
/// in the whole project or only in objects `ids` (a template by its id, a block with everything inside).
fn replace(pr: &mut Project, cmd: &str, p: &Value) -> Result<Value, String> {
    let (from, to) = (s(p, "from")?.to_string(), s(p, "to")?.to_string());
    let ids: Option<Vec<u32>> = p
        .get("ids")
        .map(|v| serde_json::from_value(v.clone()).map_err(|e| format!("ids: {e}")))
        .transpose()?;
    if let Some(bad) = ids.iter().flatten().find(|&&id| {
        !(pr.cabinets.iter().any(|c| c.id == id)
            || pr.corners.iter().any(|c| c.id == id)
            || pr.countertops.iter().any(|c| c.id == id)
            || pr.sliding.iter().any(|s| s.id == id)
            || find_mut(&mut pr.objects, id).is_some())
    }) {
        return Err(format!("no object {bad}"));
    }
    if from == to {
        return Ok(json!({ "changed": 0 }));
    }
    let picked = |id: u32| ids.as_ref().is_none_or(|v| v.contains(&id));
    let mut n = 0;
    let mut swap = |name: &mut String| {
        if *name == from {
            *name = to.clone();
            n += 1;
        }
    };
    if cmd == "material.replace" {
        pr.material(&from)?;
        pr.material(&to)?;
        for c in pr.cabinets.iter_mut().filter(|c| picked(c.id)) {
            swap(&mut c.material);
            c.door_material
                .iter_mut()
                .chain(c.back.iter_mut())
                .for_each(&mut swap);
            walk_mut(&mut c.parts, true, &|_| true, &mut |fp| {
                swap(&mut fp.material);
            });
        }
        for c in pr.corners.iter_mut().filter(|c| picked(c.id)) {
            swap(&mut c.material);
            c.door_material
                .iter_mut()
                .chain(c.back.iter_mut())
                .for_each(&mut swap);
        }
        for c in pr.countertops.iter_mut().filter(|c| picked(c.id)) {
            swap(&mut c.material);
        }
        for s in pr.sliding.iter_mut().filter(|s| picked(s.id)) {
            swap(&mut s.material);
        }
        walk_mut(&mut pr.objects, ids.is_none(), &picked, &mut |fp| {
            swap(&mut fp.material)
        });
    } else {
        let e = pr
            .edges
            .iter()
            .find(|e| e.name == to)
            .cloned()
            .ok_or_else(|| format!("no edge banding “{to}”"))?;
        if !pr.edges.iter().any(|e| e.name == from) {
            return Err(format!("no edge banding “{from}”"));
        }
        for c in pr.cabinets.iter_mut().filter(|c| picked(c.id)) {
            c.edge.iter_mut().for_each(&mut swap);
        }
        for c in pr.corners.iter_mut().filter(|c| picked(c.id)) {
            c.edge.iter_mut().for_each(&mut swap);
        }
        for c in pr.countertops.iter_mut().filter(|c| picked(c.id)) {
            c.edge.iter_mut().for_each(&mut swap);
        }
        for s in pr.sliding.iter_mut().filter(|s| picked(s.id)) {
            s.edge.iter_mut().for_each(&mut swap);
        }
        // Free panels keep the banding itself (full name, thickness, width) on each edge.
        walk_mut(&mut pr.objects, ids.is_none(), &picked, &mut |fp| {
            let mut hit = false;
            for b in fp
                .edges
                .iter_mut()
                .filter(|b| crate::panel::material_name(&b.material) == from)
            {
                b.material = full(&e.name, &e.article);
                b.thickness = e.thickness;
                b.width = e.width;
                hit = true;
            }
            n += usize::from(hit);
        });
    }
    Ok(json!({ "changed": n }))
}

/// Switches child panels that inherited the cabinet material from `from` to `to`.
fn replace_inherited_material(objects: &mut [Object], from: &str, to: &str) {
    for o in objects {
        match o {
            Object::Panel(p) if p.material == from => p.material = to.to_string(),
            Object::Block(b) => replace_inherited_material(&mut b.children, from, to),
            _ => {}
        }
    }
}

/// Tree panels that are picked (all, by their id or inside a picked block).
fn walk_mut(
    objects: &mut [Object],
    all: bool,
    picked: &impl Fn(u32) -> bool,
    f: &mut impl FnMut(&mut FreePanel),
) {
    for o in objects {
        match o {
            Object::Panel(fp) if all || picked(fp.id) => f(fp),
            Object::Block(b) => {
                let inside = all || picked(b.id);
                walk_mut(&mut b.children, inside, picked, f);
            }
            _ => {}
        }
    }
}

fn panel_edge(pr: &mut Project, p: &Value) -> Result<Value, String> {
    let id = idx(p, "id")? as u32;
    let segments: Vec<usize> = serde_json::from_value(field(p, "segments")?.clone())
        .map_err(|e| format!("segments: {e}"))?;
    let edge = match field(p, "edge")? {
        Value::Null => None,
        v => {
            let name = v.as_str().ok_or("“edge” is an edge banding name or null")?;
            Some(
                pr.edges
                    .iter()
                    .find(|e| e.name == name)
                    .ok_or_else(|| format!("no edge banding “{name}”"))?
                    .clone(),
            )
        }
    };
    let clip = match p.get("clip").and_then(Value::as_bool) {
        Some(clip) => clip,
        None => edge.as_ref().is_some_and(|e| e.deducts()),
    };
    let allowance = p.get("allowance").and_then(Value::as_f64).unwrap_or(0.0);
    if !(0.0..=50.0).contains(&allowance) {
        return Err(format!("allowance {allowance} mm outside 0…50"));
    }
    let Some(Object::Panel(fp)) = find_object_mut(pr, id) else {
        return Err(format!(
            "no panel {id}: generated cabinet parts are edited from the cabinet, or after “Explode into panels”"
        ));
    };
    if let Some(&bad) = segments.iter().find(|&&i| i >= fp.segs.len()) {
        return Err(format!(
            "the panel has {} edges, there is no edge {bad}",
            fp.segs.len()
        ));
    }
    fp.edges.retain(|e| !segments.contains(&e.segment));
    if let Some(e) = edge {
        fp.edges.extend(segments.iter().map(|&segment| Edge {
            material: full(&e.name, &e.article),
            thickness: e.thickness,
            width: e.width,
            allowance,
            clip,
            segment,
        }));
        fp.edges.sort_by_key(|e| e.segment);
    }
    Ok(Value::Null)
}

/// `panel.fill`: a panel in the opening at a front-view point (see [`fill::fill`]).
fn panel_fill(pr: &mut Project, p: &Value) -> Result<Value, String> {
    let plane: Plane =
        serde_json::from_value(field(p, "plane")?.clone()).map_err(|e| format!("plane: {e}"))?;
    let at: [f64; 2] =
        serde_json::from_value(field(p, "at")?.clone()).map_err(|e| format!("at: {e}"))?;
    let gaps: [f64; 4] = match p.get("gaps") {
        Some(g) => serde_json::from_value(g.clone()).map_err(|e| format!("gaps: {e}"))?,
        None => [0.0; 4],
    };
    let coordinate = match p.get("coordinate") {
        None | Some(Value::Null) => None,
        Some(v) => Some(v.as_f64().ok_or("coordinate: a number is required")?),
    };
    let reference = match p.get("reference").and_then(Value::as_str) {
        None | Some("cabinet") => fill::FillReference::Cabinet,
        Some("opening") => fill::FillReference::Opening,
        Some("top") => fill::FillReference::Top,
        Some("right") => fill::FillReference::Right,
        Some("front") => fill::FillReference::Front,
        Some("back") => fill::FillReference::Back,
        Some(other) => {
            return Err(format!(
                "reference: “cabinet”, “top”, “right”, “opening”, “front” or “back”, not “{other}”"
            ));
        }
    };
    let unit = match p.get("unit").and_then(Value::as_str) {
        None | Some("mm") => fill::FillUnit::Mm,
        Some("percent" | "%") => fill::FillUnit::Percent,
        Some(other) => {
            return Err(format!("unit: “mm” or “percent”, not “{other}”"));
        }
    };
    let count = match p.get("count") {
        None | Some(Value::Null) => 1,
        Some(v) => v
            .as_u64()
            .and_then(|n| u32::try_from(n).ok())
            .ok_or("count: a whole number of panels is required")?,
    };
    let size: Option<[f64; 2]> = match p.get("size") {
        None | Some(Value::Null) => None,
        Some(v) => Some(serde_json::from_value(v.clone()).map_err(|e| format!("size: {e}"))?),
    };
    let t = pr.material(s(p, "material")?)?.thickness;
    let cabinet_frame = if coordinate.is_some() {
        let by_id = p
            .get("cabinet")
            .and_then(Value::as_u64)
            .and_then(|id| pr.cabinets.iter().find(|c| c.id == id as u32));
        by_id
            .or_else(|| {
                pr.cabinets.iter().find(|c| {
                    at[0] >= c.position[0]
                        && at[0] <= c.position[0] + c.width
                        && at[1] >= c.position[1]
                        && at[1] <= c.position[1] + c.height
                })
            })
            .map(|c| fill::CabinetFrame {
                position: c.position,
                width: c.width,
                height: c.height,
            })
    } else {
        None
    };
    let exact = coordinate.map(|value| fill::FillExact {
        value,
        reference,
        unit,
    });
    let fills = fill::plan_fills(
        &build(pr)?,
        plane,
        at,
        t,
        gaps,
        exact,
        count,
        size,
        cabinet_frame,
    )?;
    let mut ids: Vec<u32> = Vec::with_capacity(fills.len());
    for f in fills {
        let mut args = p.clone();
        let obj = args
            .as_object_mut()
            .ok_or("the parameters must be an object")?;
        obj.insert("size".into(), json!(f.size));
        obj.insert("position".into(), json!(f.position));
        let anchors = f.anchors;
        let out = panel_add(pr, &args)?;
        if let Some(id) = out.get("id").and_then(Value::as_u64) {
            let id = id as u32;
            ids.push(id);
            for mut anchor in anchors {
                anchor.panel = id;
                pr.panel_anchors.push(anchor);
            }
        }
    }
    match ids.as_slice() {
        [one] => Ok(json!({ "id": one })),
        [first, ..] => Ok(json!({ "id": first, "ids": ids })),
        [] => Err("no panel was created".into()),
    }
}

/// `panel.add`: a rectangular panel in one of three planes; `position` is the bounding box min corner.
fn panel_add(pr: &mut Project, p: &Value) -> Result<Value, String> {
    #[derive(Deserialize)]
    struct Args {
        material: String,
        plane: Plane,
        /// Contour size: front — width × height, horizontal — width × depth,
        /// vertical — depth × height.
        size: [f64; 2],
        #[serde(default)]
        position: [f64; 3],
        #[serde(default)]
        name: String,
        #[serde(default)]
        texture: Option<Texture>,
        #[serde(default)]
        kind: Kind,
        /// Block to put the panel into; none — the root.
        #[serde(default)]
        block: Option<u32>,
        /// Cabinet to put the panel into: it hangs from the cabinet and its position is measured
        /// from the cabinet's bottom-left-back corner. Excludes block.
        #[serde(default)]
        cabinet: Option<u32>,
        /// Null panel: zero thickness, no material, drawn as a line.
        #[serde(default)]
        null: bool,
    }
    let a: Args = serde_json::from_value(p.clone()).map_err(|e| format!("panel: {e}"))?;
    let [sx, sy] = a.size;
    if !(sx > 0.0 && sy > 0.0 && sx.is_finite() && sy.is_finite()) {
        return Err(format!("panel size {sx}×{sy} must be greater than zero"));
    }
    let m = pr.material(&a.material)?.clone();
    let t = m.thickness;
    let (box_size, texture) = match a.plane {
        Plane::Front => ([sx, sy, t], Texture::Horizontal),
        Plane::Horizontal => ([sx, t, sy], Texture::Horizontal),
        Plane::Vertical => ([t, sy, sx], Texture::Vertical),
    };
    let texture = a.texture.unwrap_or(texture);
    let panel = rect(&a.name, &m, sx, sy, texture, &[], None);
    let frame = place(&panel, a.position, box_size)?;
    let id = pr.next_id();
    let name = if a.name.is_empty() {
        match a.plane {
            Plane::Front => crate::i18n::t(format!("Front {id}")),
            Plane::Horizontal => crate::i18n::t("Shelf"),
            Plane::Vertical => crate::i18n::t("Partition"),
        }
    } else {
        a.name
    };
    let fp = FreePanel {
        id,
        name,
        pos: String::new(),
        designation: String::new(),
        material: a.material,
        segs: panel.segs,
        texture,
        edges: Vec::new(),
        holes: Vec::new(),
        grooves: Vec::new(),
        kind: a.kind,
        null: a.null,
        frame,
    };
    if let Some(cid) = a.cabinet {
        if a.block.is_some() {
            return Err("panel.add: block and cabinet cannot both be given".into());
        }
        let c = pr
            .cabinets
            .iter_mut()
            .find(|c| c.id == cid)
            .ok_or_else(|| format!("no cabinet {cid}"))?;
        // Stored from the cabinet corner (the build adds it back): moving the cabinet takes the panel.
        let mut fp = fp;
        let o = c.back_origin();
        for (k, origin) in fp.frame.origin.iter_mut().enumerate() {
            *origin -= o[k];
        }
        c.parts.push(Object::Panel(fp));
    } else {
        match a.block {
            None => pr.objects.push(Object::Panel(fp)),
            Some(b) => match find_mut(&mut pr.objects, b) {
                // shortcut: position is given in block coordinates; imported blocks sit at the origin.
                Some(Object::Block(block)) => block.children.push(Object::Panel(fp)),
                _ => return Err(format!("no block {b}")),
            },
        }
    }
    Ok(json!({ "id": id }))
}

/// Bring a method into the project when a cabinet names one that is only in the global library.
/// Copies the hardware a cabinet names into the project and checks that each has the right kind.
fn ensure_hardware(
    pr: &mut Project,
    hinge: Option<&str>,
    runner: Option<&str>,
    handle: Option<&str>,
) -> Result<(), String> {
    let library = hardware_catalog::load();
    let builtin = hardware_catalog::builtin();
    for (kind, name) in [
        (HardwareKind::Hinge, hinge),
        (HardwareKind::Runner, runner),
        (HardwareKind::Handle, handle),
    ] {
        let Some(name) = name else { continue };
        let h = hardware_catalog::find(&pr.hardware, name)
            .or_else(|| hardware_catalog::find(&library, name))
            .or_else(|| hardware_catalog::find(&builtin, name))
            .cloned()
            .ok_or_else(|| format!("no hardware “{name}”: add it in Libraries → Hardware"))?;
        if h.kind != kind {
            return Err(format!(
                "hardware “{name}” is a {}, not a {}",
                h.kind.as_str(),
                kind.as_str()
            ));
        }
        if !pr.hardware.iter().any(|x| x.name == h.name) {
            pr.hardware.push(h);
        }
    }
    Ok(())
}

fn ensure_method(pr: &mut Project, name: Option<&str>) -> Result<(), String> {
    let Some(name) = name else { return Ok(()) };
    if pr.methods.iter().any(|m| m.name == name) {
        return Ok(());
    }
    let m = methods::load()
        .into_iter()
        .find(|m| m.name == name)
        .ok_or_else(|| {
            format!("no method “{name}”: create it in Utilities → Manufacturing methods")
        })?;
    pr.methods.push(m);
    Ok(())
}
