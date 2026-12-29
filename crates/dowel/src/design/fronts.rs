//! Doors and drawers in an opening (like "Door installation" and "Drawer installation" in Bazis). The opening
//! is found by a front-view point ([`super::fill`]). A door with hinges and drawers with runners are blocks; hinges and
//! drawer runners are hardware, their holes are drilled into doors, uprights and drawer boxes.
//! Hinge dimensions follow the overlay soft-close hinge from the Bazis models (`FurnList`).
//!
//! The fronts of a parametric cabinet live here too: the door styles (flat, gola, frame, glass), the handle kinds
//! and the one layout of drawer fronts and door leaves that the part builder and the 3D handles share.

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::{Block, FreePanel, Furniture, Kind, Object, Part, Project, build, place, rect};
use crate::geom::Frame;
use crate::panel::{Texture, WorldHole};

#[derive(Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
#[serde(rename_all = "lowercase")]
enum Mount {
    /// Overlay: covers the upright edges.
    Overlay,
    /// Half-overlay: up to the middle of the upright thickness.
    Half,
    /// Inset: inside the opening, flush with the front.
    Inset,
}

/// Opening boundaries at a point: left, right, bottom, top (shared with sliding doors).
/// An open side of one unit is closed by the unit's own bounds (see [`super::fill::opening_bounds`]).
pub(super) fn opening(parts: &[Part], at: [f64; 2]) -> Result<[super::fill::Bound; 4], String> {
    let (l, r, b, t) = super::fill::opening_bounds(parts, at);
    let need = |p: Option<super::fill::Bound>, s: &str| {
        p.ok_or_else(|| format!("no opening bound {s} of point {at:?}"))
    };
    Ok([
        need(l, "on the left")?,
        need(r, "on the right")?,
        need(b, "below")?,
        need(t, "above")?,
    ])
}

/// Whether the part crosses the front slab `z0..z1` where the new front will sit.
fn crosses_front(p: &super::fill::Bound, slab: (f64, f64)) -> bool {
    let (lo, hi) = (p.origin[2], p.origin[2] + p.size[2]);
    hi > slab.0 + 1e-6 && lo < slab.1 - 1e-6
}

/// Front edges along an axis between boundaries `lo` and `hi`: overlay — at outer faces, half-overlay — at middles,
/// inset — at inner faces; minus the gap. A boundary part that projects into the front slab (an oversize towards the
/// front) is not covered: the available span stops at its inner face, so the front never intersects it.
fn span(
    lo: &super::fill::Bound,
    hi: &super::fill::Bound,
    axis: usize,
    mount: Mount,
    gap: f64,
    slab: (f64, f64),
) -> (f64, f64) {
    let (lmin, lmax, hmin, hmax) = (
        lo.origin[axis],
        lo.origin[axis] + lo.size[axis],
        hi.origin[axis],
        hi.origin[axis] + hi.size[axis],
    );
    let low_intrudes = crosses_front(lo, slab);
    let high_intrudes = crosses_front(hi, slab);
    let (a, b) = match mount {
        Mount::Overlay => (
            if low_intrudes { lmax } else { lmin },
            if high_intrudes { hmin } else { hmax },
        ),
        Mount::Half => (
            if low_intrudes {
                lmax
            } else {
                (lmin + lmax) / 2.0
            },
            if high_intrudes {
                hmin
            } else {
                (hmin + hmax) / 2.0
            },
        ),
        Mount::Inset => (lmax, hmin),
    };
    (a + gap, b - gap)
}

/// The opening is already closed: doors or drawers whose front on the front view overlaps the new `[x0, x1] × [y0, y1]`.
fn occupied(parts: &[Part], x: (f64, f64), y: (f64, f64)) -> Result<(), String> {
    let hit = parts
        .iter()
        .filter(|p| matches!(p.kind, Kind::Door | Kind::Drawer | Kind::Sliding))
        .find(|p| {
            p.origin[0] < x.1 - 1.0
                && x.0 + 1.0 < p.origin[0] + p.size[0]
                && p.origin[1] < y.1 - 1.0
                && y.0 + 1.0 < p.origin[1] + p.size[1]
        });
    match hit {
        Some(p) => Err(format!(
            "the opening already has “{}” — delete it or choose another opening",
            p.panel.name
        )),
        None => Ok(()),
    }
}

/// Hinge: cup ⌀35×11.5 in the door's back face, center 22 mm from the edge; mounting plate — 2 holes ⌀2×12 in the upright
/// 37 mm from its front edge, 32 mm apart. Placed at the door edge (`edge_x`), at hinge height,
/// on the back face (`door_back`); `inward` is +1 if the door extends right from the edge (hinges on the left).
fn hinge(
    edge_x: f64,
    inward: f64,
    y: f64,
    door_back: f64,
    stand_face: f64,
    stand_front: f64,
) -> Furniture {
    let hole = |pos: [f64; 3], dir: [f64; 3], diameter: f64, depth: f64| WorldHole {
        pos,
        dir,
        diameter,
        depth,
    };
    let (px, pz) = (stand_face - edge_x, stand_front - 37.0 - door_back);
    let x1 = 50.0 * inward;
    Furniture {
        id: 0,
        name: crate::i18n::t("Overlay hinge with soft close"),
        kind: crate::i18n::bazis("library.hinge").into(),
        source: String::new(),
        frame: Frame {
            origin: [edge_x, y, door_back],
            ..Frame::IDENTITY
        },
        holes: vec![
            hole([22.0 * inward, 0.0, 0.0], [0.0, 0.0, 1.0], 35.0, 11.5),
            hole([px, 16.0, pz], [-inward, 0.0, 0.0], 2.0, 12.0),
            hole([px, -16.0, pz], [-inward, 0.0, 0.0], 2.0, 12.0),
        ],
        lo: [x1.min(0.0), -30.0, -40.0],
        hi: [x1.max(0.0), 30.0, 0.0],
    }
}

/// Number of hinges by door height (manufacturer practice: up to 900 — 2, up to 1600 — 3, up to 2000 — 4, above — 5).
fn hinge_count(h: f64) -> usize {
    if h <= 900.0 {
        2
    } else if h <= 1600.0 {
        3
    } else if h <= 2000.0 {
        4
    } else {
        5
    }
}

/// Puts a newly built block (door, drawers) into a cabinet, an existing exploded block or the root.
fn insert_block(
    pr: &mut Project,
    cabinet: Option<u32>,
    block_id: Option<u32>,
    block: Block,
    what: &str,
) -> Result<(), String> {
    match (cabinet, block_id) {
        (Some(_), Some(_)) => Err(format!("{what}: cabinet and block cannot both be given")),
        (Some(cid), None) => into_cabinet(pr, cid, block),
        (None, Some(b)) => match super::find_mut(&mut pr.objects, b) {
            Some(Object::Block(owner)) => {
                owner.children.push(Object::Block(block));
                Ok(())
            }
            _ => Err(format!("no block {b}")),
        },
        (None, None) => {
            pr.objects.push(Object::Block(block));
            Ok(())
        }
    }
}

/// Moves a block built in world coordinates into a cabinet: the children are stored from the
/// cabinet corner (the build adds it back), so the block hangs from the cabinet in the tree.
fn into_cabinet(pr: &mut Project, cid: u32, mut block: Block) -> Result<(), String> {
    let c = pr
        .cabinets
        .iter_mut()
        .find(|c| c.id == cid)
        .ok_or_else(|| format!("no cabinet {cid}"))?;
    shift(&mut block.children, c.back_origin());
    c.parts.push(Object::Block(block));
    Ok(())
}

fn shift(objects: &mut [Object], d: [f64; 3]) {
    for o in objects {
        match o {
            Object::Panel(p) => {
                for (k, origin) in p.frame.origin.iter_mut().enumerate() {
                    *origin -= d[k];
                }
            }
            Object::Block(b) => shift(&mut b.children, d),
            Object::Furniture(f) => {
                for (k, origin) in f.frame.origin.iter_mut().enumerate() {
                    *origin -= d[k];
                }
            }
        }
    }
}

/// `door.add {at, material, mount?, double?, gap?, edge?, hinges?: "left"|"right"|"none", cabinet?, block?}` → {block id}. With cabinet and a method, its door mount, door extra and the cabinet door gap rule.
pub fn door(pr: &mut Project, p: &Value) -> Result<Value, String> {
    #[derive(Deserialize)]
    struct A {
        at: [f64; 2],
        material: String,
        #[serde(default = "overlay")]
        mount: Mount,
        #[serde(default)]
        double: bool,
        #[serde(default = "two")]
        gap: f64,
        #[serde(default)]
        edge: Option<String>,
        #[serde(default = "left")]
        hinges: String,
        #[serde(default)]
        cabinet: Option<u32>,
        #[serde(default)]
        block: Option<u32>,
    }
    fn overlay() -> Mount {
        Mount::Overlay
    }
    fn two() -> f64 {
        2.0
    }
    fn left() -> String {
        "left".into()
    }
    let a: A = serde_json::from_value(p.clone()).map_err(|e| format!("door: {e}"))?;
    // A door added into a parametric cabinet follows its method's door rules: mounting, extra
    // below/above/sides and the cabinet door gap. A free opening keeps the tool options.
    let cabinet = a
        .cabinet
        .and_then(|cid| pr.cabinets.iter().find(|c| c.id == cid));
    let method_rule = cabinet.and_then(|cabinet| {
        let method = cabinet
            .method
            .as_deref()
            .and_then(|name| pr.methods.iter().find(|m| m.name == name))?;
        let mount = match method.doors.mount {
            super::Mount::Overlay => Mount::Overlay,
            super::Mount::Half => Mount::Half,
            super::Mount::Inset => Mount::Inset,
        };
        Some((method.doors, mount, cabinet.door_gap))
    });
    let (mount, gap, rule) = match &method_rule {
        Some((rule, mount, gap)) => (*mount, *gap, Some(*rule)),
        None => (a.mount, a.gap, None),
    };
    // The cabinet's door material (falling back to its board) and door edge banding win over
    // the generic tool choice, like the generated doors do.
    let material_name = cabinet
        .map(|c| {
            c.door_material
                .clone()
                .unwrap_or_else(|| c.material.clone())
        })
        .unwrap_or_else(|| a.material.clone());
    let edge_name = cabinet
        .and_then(|c| c.door_edge.clone().or_else(|| c.edge.clone()))
        .or_else(|| a.edge.clone());
    let parts = build(pr)?;
    let [l, r, b, t] = opening(&parts, a.at)?;
    let m = pr.material(&material_name)?.clone();
    let edge = pr.edge(&edge_name)?.cloned();
    let front = (l.origin[2] + l.size[2]).min(r.origin[2] + r.size[2]);
    let z = if mount == Mount::Inset {
        front - m.thickness
    } else {
        front
    };
    let slab = (z, z + m.thickness);
    let (mut x0, mut x1) = span(&l, &r, 0, mount, gap, slab);
    let (mut y0, mut y1) = span(&b, &t, 1, mount, gap, slab);
    if let Some(rule) = rule {
        x0 -= rule.side;
        x1 += rule.side;
        y0 -= rule.bottom;
        y1 += rule.top;
    }
    occupied(&parts, (x0, x1), (y0, y1))?;
    let leaves = if a.double { 2 } else { 1 };
    let w = (x1 - x0 - gap * (leaves - 1) as f64) / leaves as f64;
    let h = y1 - y0;
    if !(w > 50.0 && h > 50.0) {
        return Err(format!("door {w:.1}×{h:.1} mm is too small"));
    }
    let mut next = pr.next_id();
    let mut children = Vec::new();
    for i in 0..leaves {
        let x = x0 + i as f64 * (w + gap);
        let panel = rect(
            "Door",
            &m,
            w,
            h,
            Texture::Vertical,
            &[0, 1, 2, 3],
            edge.as_ref(),
        );
        let frame = place(&panel, [x, y0, z], [w, h, m.thickness])?;
        let id = next;
        next += 1;
        children.push(Object::Panel(FreePanel {
            id,
            name: panel.name.clone(),
            pos: String::new(),
            designation: String::new(),
            material: m.name.clone(),
            segs: panel.segs,
            texture: Texture::Vertical,
            edges: panel.edges,
            holes: Vec::new(),
            grooves: Vec::new(),
            kind: Kind::Door,
            null: false,
            frame,
        }));
        // Hinges: on a double door each leaf on its own side, otherwise as chosen.
        let side_left = match (leaves, i, a.hinges.as_str()) {
            (2, 0, _) => Some(true),
            (2, _, _) => Some(false),
            (_, _, "none") => None,
            (_, _, "right") => Some(false),
            _ => Some(true),
        };
        if let Some(left_side) = side_left {
            let (edge_x, inward, stand) = if left_side {
                (x, 1.0, l)
            } else {
                (x + w, -1.0, r)
            };
            // Mounting plate goes on the upright's inner face.
            let face = if left_side {
                stand.origin[0] + stand.size[0]
            } else {
                stand.origin[0]
            };
            let stand_front = stand.origin[2] + stand.size[2];
            let n = hinge_count(h);
            for k in 0..n {
                let y = y0 + 100.0 + (h - 200.0) * k as f64 / (n - 1) as f64;
                let mut f = hinge(edge_x, inward, y, z, face, stand_front);
                f.id = next;
                next += 1;
                children.push(Object::Furniture(f));
            }
        }
    }
    let id = next;
    let block = Block {
        id,
        name: crate::i18n::t(if a.double { "Double door" } else { "Door" }),
        frame: Frame::IDENTITY,
        children,
    };
    insert_block(pr, a.cabinet, a.block, block, "door")?;
    Ok(json!({ "id": id }))
}

/// `drawers.add {at, material, heights: [front heights bottom to top], mount?, gap?, depth?, bottom?, edge?}` → {block id}.
/// Box for ball-bearing drawer runners (13 mm per side), as in cabinet drawers.
pub fn drawers(pr: &mut Project, p: &Value) -> Result<Value, String> {
    #[derive(Deserialize)]
    struct A {
        at: [f64; 2],
        material: String,
        heights: Vec<f64>,
        #[serde(default = "overlay")]
        mount: Mount,
        #[serde(default = "two")]
        gap: f64,
        #[serde(default)]
        depth: Option<f64>,
        #[serde(default)]
        bottom: Option<String>,
        #[serde(default)]
        edge: Option<String>,
        #[serde(default)]
        cabinet: Option<u32>,
        #[serde(default)]
        block: Option<u32>,
    }
    fn overlay() -> Mount {
        Mount::Overlay
    }
    fn two() -> f64 {
        2.0
    }
    let a: A = serde_json::from_value(p.clone()).map_err(|e| format!("drawers: {e}"))?;
    if a.heights.is_empty() {
        return Err("heights: at least one front height is required".into());
    }
    let parts = build(pr)?;
    let [l, r, b, t] = opening(&parts, a.at)?;
    let m = pr.material(&a.material)?.clone();
    let bm = match &a.bottom {
        Some(n) => pr.material(n)?.clone(),
        None => m.clone(),
    };
    let edge = pr.edge(&a.edge)?.cloned();
    let tt = m.thickness;
    let (inner0, inner1) = (l.origin[0] + l.size[0], r.origin[0]);
    let (z0, z1) = (
        l.origin[2].max(r.origin[2]),
        (l.origin[2] + l.size[2]).min(r.origin[2] + r.size[2]),
    );
    // A back panel in grooves stands in front of the side panels' back edges: the box stops at it.
    let floor = b.origin[1] + b.size[1];
    let z0 = parts
        .iter()
        .filter(|q| {
            q.kind == Kind::Back
                && q.origin[0] < inner1
                && q.origin[0] + q.size[0] > inner0
                && q.origin[1] < t.origin[1]
                && q.origin[1] + q.size[1] > floor
        })
        .map(|q| q.origin[2] + q.size[2])
        .fold(z0, f64::max);
    let depth = a.depth.unwrap_or(((z1 - z0 - 10.0) / 50.0).floor() * 50.0);
    let front_z = if a.mount == Mount::Inset {
        z1 - m.thickness
    } else {
        z1
    };
    let slab = (front_z, front_z + m.thickness);
    let (fx0, fx1) = span(&l, &r, 0, a.mount, a.gap, slab);
    let (fy0, fy1) = span(&b, &t, 1, a.mount, a.gap, slab);
    // Height 0 — "Auto": the auto fronts share what is left of the opening.
    let heights =
        super::front_heights(&a.heights, fy1 - fy0, a.gap * (a.heights.len() - 1) as f64)?;
    let total: f64 = heights.iter().sum::<f64>() + a.gap * (heights.len() - 1) as f64;
    if total > fy1 - fy0 + 1e-6 {
        return Err(format!(
            "fronts of {total} mm do not fit the {:.1} mm opening",
            fy1 - fy0
        ));
    }
    occupied(&parts, (fx0, fx1), (fy0, fy0 + total))?;
    let bw = inner1 - inner0 - 2.0 * super::RAIL_GAP;
    if !(depth >= 250.0 && depth <= z1 - z0 && bw > 2.0 * tt) {
        return Err(format!(
            "box {bw:.0}×{depth:.0} cannot be built: depth from 250 to {:.0} mm is required",
            z1 - z0
        ));
    }
    let mut next = pr.next_id();
    let mut children = Vec::new();
    let mut add = |name: &str,
                   kind: Kind,
                   mat: &super::Material,
                   sx: f64,
                   sy: f64,
                   tex: Texture,
                   edged: &[usize],
                   origin: [f64; 3],
                   size: [f64; 3]|
     -> Result<(), String> {
        let panel = rect(name, mat, sx, sy, tex, edged, edge.as_ref());
        let frame = place(&panel, origin, size)?;
        children.push(Object::Panel(FreePanel {
            id: next,
            name: panel.name.clone(),
            pos: String::new(),
            designation: String::new(),
            material: mat.name.clone(),
            segs: panel.segs,
            texture: tex,
            edges: panel.edges,
            holes: Vec::new(),
            grooves: Vec::new(),
            kind,
            null: false,
            frame,
        }));
        next += 1;
        Ok(())
    };
    let mut y = fy0;
    let mut runners = Vec::new();
    for &hf in &heights {
        let fw = fx1 - fx0;
        add(
            "Drawer front",
            Kind::Drawer,
            &m,
            fw,
            hf,
            Texture::Horizontal,
            &[0, 1, 2, 3],
            [fx0, y, front_z],
            [fw, hf, m.thickness],
        )?;
        // An overlay front reaches below the opening's bottom: the box bottom is lifted 3 mm above it.
        let lift = (floor + 3.0 + bm.thickness - (y + 20.0)).max(0.0);
        let bh = hf - 40.0 - lift;
        if bh < 60.0 {
            return Err(format!(
                "a {hf} mm front is too small for a box (≥ 100 mm is required)"
            ));
        }
        let (bx, by, bz) = (inner0 + super::RAIL_GAP, y + 20.0 + lift, front_z - depth);
        add(
            "Drawer side",
            Kind::Body,
            &m,
            depth,
            bh,
            Texture::Horizontal,
            &[2],
            [bx, by, bz],
            [tt, bh, depth],
        )?;
        add(
            "Drawer side",
            Kind::Body,
            &m,
            depth,
            bh,
            Texture::Horizontal,
            &[2],
            [bx + bw - tt, by, bz],
            [tt, bh, depth],
        )?;
        add(
            "Drawer front wall",
            Kind::Body,
            &m,
            bw - 2.0 * tt,
            bh,
            Texture::Horizontal,
            &[2],
            [bx + tt, by, front_z - tt],
            [bw - 2.0 * tt, bh, tt],
        )?;
        add(
            "Drawer back wall",
            Kind::Body,
            &m,
            bw - 2.0 * tt,
            bh,
            Texture::Horizontal,
            &[2],
            [bx + tt, by, bz],
            [bw - 2.0 * tt, bh, tt],
        )?;
        add(
            "Drawer bottom",
            Kind::Body,
            &bm,
            bw,
            depth,
            Texture::Default,
            &[],
            [bx, by - bm.thickness, bz],
            [bw, bm.thickness, depth],
        )?;
        // Drawer runners (pair): ⌀4×12 screws into the uprights at 37 and 261 mm from the front edge, 10 mm above the box bottom.
        for (stand_face, dir) in [(inner0, -1.0), (inner1, 1.0)] {
            let holes = [37.0, 261.0f64.min(depth - 20.0)]
                .map(|d| WorldHole {
                    pos: [stand_face, by - bm.thickness + 10.0, front_z - d],
                    dir: [dir, 0.0, 0.0],
                    diameter: 4.0,
                    depth: 12.0,
                })
                .to_vec();
            runners.push(holes);
        }
        y += hf + a.gap;
    }
    for holes in runners {
        children.push(Object::Furniture(Furniture {
            id: next,
            name: crate::i18n::t(format!("Ball-bearing runner {depth:.0} mm (half a pair)")),
            kind: crate::i18n::bazis("library.drawer").into(),
            source: String::new(),
            frame: Frame::IDENTITY,
            holes,
            lo: [0.0; 3],
            hi: [0.0; 3],
        }));
        next += 1;
    }
    let id = next;
    let block = Block {
        id,
        name: crate::i18n::t("Drawers"),
        frame: Frame::IDENTITY,
        children,
    };
    insert_block(pr, a.cabinet, a.block, block, "drawers")?;
    Ok(json!({ "id": id }))
}

/// Bar handle length of a new cabinet, mm.
pub const DEFAULT_HANDLE_LENGTH: f64 = 160.0;
/// Width of the stiles and rails of a frame door, mm.
pub const FRAME_WIDTH: f64 = 60.0;
/// How far the handle sits from the opening edge of a door, mm.
const HANDLE_EDGE: f64 = 30.0;
/// Door style of a cabinet: the plain leaf, the handleless gola profile, a frame or a glass panel in a frame.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[serde(rename_all = "snake_case")]
pub enum DoorStyle {
    /// One flat leaf per door: the plain front.
    #[default]
    Flat,
    /// Handleless: the gola profile cuts the doors at the top.
    Gola,
    /// A frame with a glass panel in it.
    Glass,
    /// A frame: stiles and rails.
    Frame,
}

impl DoorStyle {
    /// Every style, in the order the interface lists them.
    pub const ALL: [DoorStyle; 4] = [
        DoorStyle::Flat,
        DoorStyle::Gola,
        DoorStyle::Glass,
        DoorStyle::Frame,
    ];

    /// The name used in the file and in commands.
    pub fn as_str(&self) -> &'static str {
        match self {
            DoorStyle::Flat => "flat",
            DoorStyle::Gola => "gola",
            DoorStyle::Glass => "glass",
            DoorStyle::Frame => "frame",
        }
    }

    /// Old files have no style field: a plain leaf.
    pub fn is_flat(&self) -> bool {
        *self == DoorStyle::Flat
    }
}

/// Handle on the fronts of a cabinet.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[serde(rename_all = "snake_case")]
pub enum HandleKind {
    /// No handle.
    #[default]
    None,
    /// A bar handle.
    Bar,
    /// A knob.
    Knob,
    /// Handleless: the gola profile is the handle.
    Gola,
}

impl HandleKind {
    /// Every kind, in the order the interface lists them.
    pub const ALL: [HandleKind; 4] = [
        HandleKind::None,
        HandleKind::Bar,
        HandleKind::Knob,
        HandleKind::Gola,
    ];

    /// The name used in the file and in commands.
    pub fn as_str(&self) -> &'static str {
        match self {
            HandleKind::None => "none",
            HandleKind::Bar => "bar",
            HandleKind::Knob => "knob",
            HandleKind::Gola => "gola",
        }
    }

    /// Old files have no handle field: no handle.
    pub fn is_none(&self) -> bool {
        *self == HandleKind::None
    }
}

/// Where a handle sits on a front.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[serde(rename_all = "snake_case")]
pub enum HandlePosition {
    /// Near the top edge.
    #[default]
    Top,
    /// In the middle.
    Middle,
    /// Near the bottom edge.
    Bottom,
}

impl HandlePosition {
    /// Every position, in the order the interface lists them.
    pub const ALL: [HandlePosition; 3] = [
        HandlePosition::Top,
        HandlePosition::Middle,
        HandlePosition::Bottom,
    ];

    /// The name used in the file and in commands.
    pub fn as_str(&self) -> &'static str {
        match self {
            HandlePosition::Top => "top",
            HandlePosition::Middle => "middle",
            HandlePosition::Bottom => "bottom",
        }
    }

    /// Old files have no position field: the top.
    pub fn is_top(&self) -> bool {
        *self == HandlePosition::Top
    }
}

/// Applies the front fields of a command: a gola style or handle kind turns the profile on, and asking for the
/// profile off resets the style to flat and a gola handle to none (other handles stay).
fn apply_front_fields(gola: &mut bool, style: &mut DoorStyle, handle: &mut HandleKind, p: &Value) {
    match p.get("handle").and_then(Value::as_str) {
        Some("gola") => *gola = true,
        // A bar or a knob replaces the handleless profile; `none` keeps whatever the profile says.
        Some("bar" | "knob") => *gola = false,
        _ => {}
    }
    if p.get("style").and_then(Value::as_str) == Some("gola") {
        *gola = true;
    }
    if *gola {
        return;
    }
    if *style == DoorStyle::Gola {
        *style = DoorStyle::Flat;
    }
    if *handle == HandleKind::Gola {
        *handle = HandleKind::None;
    }
}

impl super::Cabinet {
    /// The door style in effect: the gola flag of an old cabinet means the handleless style.
    pub fn door_style(&self) -> DoorStyle {
        match self.style {
            DoorStyle::Flat if self.gola => DoorStyle::Gola,
            style => style,
        }
    }

    /// The handle in effect: a gola profile replaces the handles.
    pub fn handle_kind(&self) -> HandleKind {
        if self.gola {
            HandleKind::Gola
        } else {
            self.handle
        }
    }

    /// Applies the front fields of a command (see [`apply_front_fields`]).
    pub fn apply_fronts(&mut self, p: &Value) {
        apply_front_fields(&mut self.gola, &mut self.style, &mut self.handle, p);
    }
}

impl super::Corner {
    /// The door style in effect, like a cabinet.
    pub fn door_style(&self) -> DoorStyle {
        match self.style {
            DoorStyle::Flat if self.gola => DoorStyle::Gola,
            style => style,
        }
    }

    /// The handle in effect: a gola profile replaces the handles.
    pub fn handle_kind(&self) -> HandleKind {
        if self.gola {
            HandleKind::Gola
        } else {
            self.handle
        }
    }

    /// Applies the front fields of a command, like a cabinet.
    pub fn apply_fronts(&mut self, p: &Value) {
        apply_front_fields(&mut self.gola, &mut self.style, &mut self.handle, p);
    }
}

/// Section spans of a cabinet between its side panels: left face and width, left to right.
pub(super) fn sections(c: &super::Cabinet, t: f64) -> Result<Vec<(f64, f64)>, String> {
    let mut xs = c.partition_faces(t);
    xs.sort_by(f64::total_cmp);
    let mut out = Vec::new();
    let mut left = t;
    for &x in &xs {
        if x < left || x + t > c.width - t {
            return Err(format!(
                "a partition at {x} mm does not fit (free from {left} to {} mm)",
                c.width - 2.0 * t
            ));
        }
        out.push((left, x - left));
        left = x + t;
    }
    out.push((left, c.width - t - left));
    if let Some(&(_, sw)) = out.iter().find(|s| s.1 <= 0.0) {
        return Err(format!("the partitions leave a section {sw} mm wide"));
    }
    Ok(out)
}

/// What a generated front is: a drawer front or a door leaf.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FrontKind {
    Drawer,
    Door,
}

impl FrontKind {
    /// The name as the interface shows it (a translation key).
    pub fn label(&self) -> &'static str {
        match self {
            FrontKind::Drawer => "Drawer front",
            FrontKind::Door => "Door",
        }
    }
}

/// A front rectangle in cabinet coordinates (origin at the bottom-left-back corner of the cabinet): its min corner
/// on the front plane and its size; the thickness comes from the material. The index and kind are those of the
/// generated list: drawer fronts from the bottom up first, then door leaves from left to right.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Front {
    pub index: usize,
    pub kind: FrontKind,
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
    pub z: f64,
}

/// A drawer stack in place: the space it fills and the fronts that belong to it.
pub(super) struct Stack {
    /// Section left face and width.
    pub dx: f64,
    pub dw: f64,
    /// Space floor: top face of the bottom panel or of the shelf below.
    pub floor: f64,
    /// The space reaches the top panel: the gola profile closes it above the last front.
    pub top_gola: bool,
    /// First and last front in `drawer_fronts`.
    pub first: usize,
    pub last: usize,
    /// Extra height the bottom front gets to cover the bottom panel's edge.
    pub grow: f64,
    /// Opening mode of this stack's fronts (resolved from the space or the cabinet).
    pub handle: HandleKind,
    /// Gola profile in effect for this stack, if its opening uses one.
    pub gola: Option<super::Gola>,
}

/// Fronts of a cabinet: the drawer front rectangles of every space, the door leaves and the gola in effect.
pub(super) struct Fronts {
    /// Drawer front rectangles: by space, from the bottom up inside each.
    pub drawer_fronts: Vec<Front>,
    /// Stack each drawer front belongs to, parallel to `drawer_fronts`.
    pub stack_of: Vec<usize>,
    /// The spaces with drawers, in the order they were given.
    pub stacks: Vec<Stack>,
    /// Door leaves, left to right.
    pub leaves: Vec<Front>,
    /// The gola profile in effect, if the cabinet is handleless.
    pub gola: Option<super::Gola>,
}

/// Lays out the fronts of a cabinet. The part builder and the 3D handles share it, so a handle always sits on its front.
pub(super) fn layout(
    p: &Project,
    c: &super::Cabinet,
    sections: &[(f64, f64)],
) -> Result<Fronts, String> {
    let m = p.material(&c.material)?;
    let t = m.thickness;
    let (w, h, d, g) = (c.width, c.height, c.depth, c.door_gap);
    let method = match &c.method {
        Some(name) => Some(p.methods.iter().find(|m| &m.name == name).ok_or_else(|| {
            format!("method “{name}” is not in the project: use method.use first")
        })?),
        None => None,
    };
    let go = c
        .gola
        .then(|| method.and_then(|m| m.gola).unwrap_or_default());
    // An open carcass has no top panel to fit the profile under.
    let top_thickness = method.map_or(t, |m| if m.carcass.top { t } else { 0.0 });
    let dm = match &c.door_material {
        Some(n) => p.material(n)?,
        None => m,
    };
    // The door rule comes from the method; without one the cabinet keeps its own overhang.
    let rule = method.map_or(
        super::DoorRule {
            bottom: c.door_overhang,
            ..Default::default()
        },
        |m| m.doors,
    );
    // Per-panel priority over the front group (Some(true): the panel runs over the fronts, Some(false):
    // the fronts run over the panel, None: the mount rule as before). Drawer fronts keep their overlay layout
    // unless a panel is explicitly made to win; inset doors already sit inside the opening by the mount rule.
    let front_group = format!("{}:front", c.id);
    let over_front = |role: &str| p.priority_over(&format!("{}:{role}", c.id), &front_group);
    let top_over = over_front("top");
    let bottom_over = over_front("bottom");
    let left_over = over_front("left-side");
    let right_over = over_front("right-side");
    let top_wins = top_over.unwrap_or(false);
    let bottom_wins = bottom_over.unwrap_or(false);
    let left_wins = left_over.unwrap_or(false);
    let right_wins = right_over.unwrap_or(false);
    // One stack per space: the space runs from the carcass floor or a shelf up to the next shelf of
    // its section, or to the top panel. Each space brings its own front heights.
    let spaces = c.spaces();
    let mut stacks: Vec<Stack> = Vec::new();
    let mut drawer_fronts: Vec<Front> = Vec::new();
    let mut stack_of: Vec<usize> = Vec::new();
    let mut front_top = c.plinth + g;
    for sp in &spaces {
        let &(dsx, dsw) = sections.get(sp.section).ok_or_else(|| {
            format!(
                "drawers: no section {} (there are {})",
                sp.section,
                sections.len()
            )
        })?;
        // Each space may choose its own opening; without one it follows the cabinet.
        let stack_handle = sp.opening.unwrap_or_else(|| c.handle_kind());
        let stack_go = matches!(stack_handle, HandleKind::Gola)
            .then(|| method.and_then(|m| m.gola).unwrap_or_default());
        let dg = stack_go.map_or(g, |go| go.gap);
        let floor = c.plinth + t + sp.bottom;
        // The space ends at the next shelf of its section, or at the top panel.
        let shelf_above = c
            .shelves
            .iter()
            .map(|s| (s, s.height_in(h, c.plinth, t, if s.null { 0.0 } else { t })))
            .filter(|(s, height)| s.section == sp.section && *height > sp.bottom + 1e-9)
            .map(|(_, height)| c.plinth + t + height)
            .min_by(f64::total_cmp);
        // The fronts overlay the carcass: a front may cover the front edge of the shelf above, up to
        // its top face; with no shelf the limit is the carcass top.
        let top = shelf_above.map_or(h, |y| y + t);
        // With a gola the top front also leaves the door-like opening under the top panel for its profile,
        // unless the cabinet asks for the profile between the fronts only.
        let top_gola = c.gola_top && shelf_above.is_none() && stack_go.is_some();
        let limit = if top_gola {
            h - top_thickness - stack_go.map_or(0.0, |go| go.strip)
                + stack_go.map_or(0.0, |go| go.lip)
        } else {
            top
        };
        let floor_start = if sp.bottom.abs() < 1e-9 {
            c.plinth + dg + if bottom_wins { t } else { 0.0 }
        } else {
            floor
        };
        let n = sp.heights.len();
        // When the top panel runs over the fronts, the fronts stop under its inner face with the door gap.
        let over_top = top_wins && shelf_above.is_none() && !top_gola;
        let space_limit = if over_top { h - t } else { limit };
        // Fronts with height 0 ("Auto") share what is left of the space; with doors there is no fixed space for them.
        let heights = if sp.heights.contains(&0.0) {
            if c.doors > 0 {
                return Err("auto drawer fronts (height 0) fill a cabinet without doors; with doors give the heights".into());
            }
            let space = match shelf_above {
                // Under a divider the fronts hang from it: the top reveal is the door gap.
                Some(cap) => cap - floor - g,
                None => space_limit - floor_start - if top_gola { 0.0 } else { g },
            };
            super::front_heights(&sp.heights, space, dg * (n - 1) as f64)?
        } else {
            sp.heights.clone()
        };
        let total: f64 =
            heights.iter().sum::<f64>() + dg * (heights.len().saturating_sub(1)) as f64;
        // Under a divider the stack hangs from it so the fronts touch the space above: the only
        // line between them is the door gap, not the band of a shelf.
        let start = match shelf_above {
            Some(cap) => cap - total - g,
            None => floor_start,
        };
        let lowest = if sp.bottom.abs() < 1e-9 {
            c.plinth + if bottom_wins { t } else { 0.0 }
        } else {
            floor
        };
        if start < lowest - 1e-6 {
            return Err(format!(
                "the drawers of the space at {:.0} mm need {:.0} mm and the space is {:.0} mm tall",
                sp.bottom,
                total + g,
                shelf_above.unwrap_or(h) - floor
            ));
        }
        // A drawer front covers the section up to the middle of adjacent partitions (for end sections — to the cabinet edge).
        // When a side panel runs over the fronts, the end fronts stop at its inner face.
        let fx0 = if sp.section == 0 {
            if left_wins { t } else { 0.0 }
        } else {
            dsx - t / 2.0
        };
        let fx1 = if sp.section + 1 == sections.len() {
            if right_wins { w - t } else { w }
        } else {
            dsx + dsw + t / 2.0
        };
        // Fronts overlay the carcass: the door gap at the edges, the wide gap only between fronts.
        let fw = fx1 - fx0 - 2.0 * g;
        let first = drawer_fronts.len();
        // The lowest front of the cabinet covers the front edge of the bottom panel like a door: it
        // reaches the door gap instead of leaving the carcass band under it. The top of the stack
        // stays where it is (under the divider or the carcass), so only that front grows downwards.
        let reveal = c.plinth + g + if bottom_wins { t } else { 0.0 };
        let mut grow = 0.0;
        if sp.bottom.abs() < 1e-9 && start > reveal + 1e-6 {
            grow = start - reveal;
        }
        let mut y = start;
        for (k, &hf) in heights.iter().enumerate() {
            let (fy, fh) = if k == 0 && grow > 0.0 {
                (reveal, hf + grow)
            } else {
                (y, hf)
            };
            drawer_fronts.push(Front {
                index: drawer_fronts.len(),
                kind: FrontKind::Drawer,
                x: fx0 + g,
                y: fy,
                w: fw,
                h: fh,
                z: d,
            });
            stack_of.push(stacks.len());
            y += hf + dg;
        }
        let last = drawer_fronts.len() - 1;
        let mut last_top = drawer_fronts[last].y + drawer_fronts[last].h;
        if last_top > limit + 1e-6 {
            return Err(format!(
                "the drawers of the space at {:.0} mm end at {last_top:.0} mm and the space ends at {limit:.0} mm: lower the fronts or lower the space",
                sp.bottom
            ));
        }
        // The panel runs over the top edge of the front: the top front shrinks under the panel.
        if over_top {
            let max_top = h - t - g;
            if last_top > max_top + 1e-6 {
                let front = &mut drawer_fronts[last];
                let new_h = max_top - front.y;
                if new_h <= 1e-6 {
                    return Err(format!(
                        "the top panel priority leaves the drawer front of the space at {:.0} mm with no height",
                        sp.bottom
                    ));
                }
                front.h = new_h;
                last_top = max_top;
            }
        }
        front_top = front_top.max(last_top + dg);
        stacks.push(Stack {
            dx: dsx,
            dw: dsw,
            floor,
            top_gola,
            first,
            last,
            grow,
            handle: stack_handle,
            gola: stack_go,
        });
    }
    let (ex, ey) = match rule.mount {
        super::Mount::Overlay => (0.0, 0.0),
        super::Mount::Half => (t / 2.0, 0.0),
        super::Mount::Inset => (t, t),
    };
    // When the front wins over an inset panel it runs out over the panel edge (overlay); with no override
    // the method mount rule stays exactly as before.
    let front_ex_win = if rule.mount == super::Mount::Inset {
        0.0
    } else {
        ex
    };
    let front_ey_win = if rule.mount == super::Mount::Inset {
        0.0
    } else {
        ey
    };
    // A panel that runs over the fronts keeps its edge: the front stops at the inner face plus the gap,
    // and the method's extra overhang applies only where the front wins.
    let left = match left_over {
        Some(true) => t + g,
        Some(false) => front_ex_win + g - rule.side,
        None => ex + g - rule.side,
    };
    let right = match right_over {
        Some(true) => w - t - g,
        Some(false) => w - front_ex_win - g + rule.side,
        None => w - ex - g + rule.side,
    };
    // Above drawer fronts the doors start where the fronts do.
    let bottom = if spaces.is_empty() {
        match bottom_over {
            Some(true) => c.plinth + t + g,
            Some(false) => c.plinth + g - rule.bottom,
            None if rule.mount == super::Mount::Inset => c.plinth + t + g - rule.bottom,
            None => c.plinth + g - rule.bottom,
        }
    } else {
        front_top - rule.bottom
    };
    // Gola: the doors are cut at the top; the rule's extra top only applies to plain doors.
    let top = match go {
        Some(go) => h - top_thickness - go.strip + go.lip,
        None => match top_over {
            Some(true) => h - t - g,
            Some(false) => h - front_ey_win - g + rule.top,
            None => h - ey - g + rule.top,
        },
    };
    let mut leaves = Vec::new();
    if c.doors > 0 {
        let n = c.doors as f64;
        let (dw, dh) = ((right - left - (n - 1.0) * g) / n, top - bottom);
        if !(dw > 0.0 && dh > 0.0) {
            return Err(format!("{} doors with a {g} mm gap do not fit", c.doors));
        }
        let front_runs_out = [top_over, bottom_over, left_over, right_over].contains(&Some(false));
        let z = if rule.mount == super::Mount::Inset && !front_runs_out {
            d - dm.thickness
        } else {
            d
        };
        for i in 0..c.doors {
            leaves.push(Front {
                index: drawer_fronts.len() + i as usize,
                kind: FrontKind::Door,
                x: left + i as f64 * (dw + g),
                y: bottom,
                w: dw,
                h: dh,
                z,
            });
        }
    }
    apply_overrides(c, &mut drawer_fronts, &mut leaves)?;
    Ok(Fronts {
        drawer_fronts,
        stack_of,
        stacks,
        leaves,
        gola: go,
    })
}

/// Puts the per-front overrides of a cabinet onto the generated fronts and checks that they stay in the cabinet
/// and add no overlap the generator did not already have (doors may hang over drawer fronts by their overhang).
fn apply_overrides(
    c: &super::Cabinet,
    drawers: &mut [Front],
    leaves: &mut [Front],
) -> Result<(), String> {
    if c.fronts.is_empty() {
        return Ok(());
    }
    let total = drawers.len() + leaves.len();
    let generated: Vec<(f64, f64, f64, f64)> = drawers
        .iter()
        .chain(leaves.iter())
        .map(|f| (f.x, f.y, f.w, f.h))
        .collect();
    let mut seen = vec![false; total];
    for o in &c.fronts {
        if o.index >= total {
            return Err(format!(
                "front {} does not exist: the cabinet has {total} fronts (drawer fronts from the bottom up, then doors from left to right)",
                o.index + 1
            ));
        }
        if std::mem::replace(&mut seen[o.index], true) {
            return Err(format!("front {} is overridden twice", o.index + 1));
        }
        let f = if o.index < drawers.len() {
            &mut drawers[o.index]
        } else {
            &mut leaves[o.index - drawers.len()]
        };
        let label = format!("front {} ({})", f.index + 1, f.kind.label());
        if let Some(v) = o.width {
            if !(v.is_finite() && v > 0.0) {
                return Err(format!("{label}: width {v} mm is not a positive number"));
            }
            f.w = v;
        }
        if let Some(v) = o.height {
            if !(v.is_finite() && v > 0.0) {
                return Err(format!("{label}: height {v} mm is not a positive number"));
            }
            f.h = v;
        }
        if let Some(v) = o.x {
            if !v.is_finite() {
                return Err(format!("{label}: offset X {v} mm is not a number"));
            }
            f.x += v;
        }
        if let Some(v) = o.y {
            if !v.is_finite() {
                return Err(format!("{label}: offset Y {v} mm is not a number"));
            }
            f.y += v;
        }
        // Inside the cabinet; what the generator already allows stays allowed (a door overhang below the bottom).
        let (gx, gy, gw, gh) = generated[o.index];
        let (lo_x, lo_y) = (gx.min(0.0), gy.min(0.0));
        let (hi_x, hi_y) = ((gx + gw).max(c.width), (gy + gh).max(c.height));
        if f.x < lo_x - 1e-6
            || f.y < lo_y - 1e-6
            || f.x + f.w > hi_x + 1e-6
            || f.y + f.h > hi_y + 1e-6
        {
            return Err(format!(
                "{label} at x {}…{} mm, y {}…{} mm does not stay inside the {}×{} mm cabinet",
                f.x,
                f.x + f.w,
                f.y,
                f.y + f.h,
                c.width,
                c.height
            ));
        }
    }
    // A new or larger overlap between two fronts is a mistake; the generator's own overlaps are kept.
    let all: Vec<&Front> = drawers.iter().chain(leaves.iter()).collect();
    for (i, a) in all.iter().enumerate() {
        for (j, b) in all.iter().enumerate().skip(i + 1) {
            let before = overlap(generated[i], generated[j]);
            let after = overlap((a.x, a.y, a.w, a.h), (b.x, b.y, b.w, b.h));
            if after > before + 1e-6 {
                return Err(format!(
                    "front {} ({}) overlaps front {} ({})",
                    a.index + 1,
                    a.kind.label(),
                    b.index + 1,
                    b.kind.label()
                ));
            }
        }
    }
    Ok(())
}

/// Overlap area of two front rectangles, mm².
fn overlap(a: (f64, f64, f64, f64), b: (f64, f64, f64, f64)) -> f64 {
    let w = (a.0 + a.2).min(b.0 + b.2) - a.0.max(b.0);
    let h = (a.1 + a.3).min(b.1 + b.3) - a.1.max(b.1);
    if w > 1e-6 && h > 1e-6 { w * h } else { 0.0 }
}

/// Fronts of a cabinet with its overrides applied: drawer fronts from the bottom up, then door leaves from left
/// to right. Their index is the key of `Cabinet::fronts`.
pub fn list(p: &Project, c: &super::Cabinet) -> Result<Vec<Front>, String> {
    let m = p.material(&c.material)?;
    let sections = sections(c, m.thickness)?;
    let layout = layout(p, c, &sections)?;
    Ok(layout
        .drawer_fronts
        .into_iter()
        .chain(layout.leaves)
        .collect())
}

/// Changes the height of one drawer front (index in the generated front list) and rescales the other
/// fronts of its space proportionally so the stack keeps its height. The drawer boxes follow because
/// the cabinet is still generated from the space heights.
pub fn resize_drawer(
    pr: &mut Project,
    cabinet: u32,
    front: usize,
    height: f64,
) -> Result<Value, String> {
    if !(height.is_finite() && height > 0.0) {
        return Err(format!("height {height} mm is not a positive number"));
    }
    let (stack_index, visible, first, last, grow) = {
        let c = pr
            .cabinets
            .iter()
            .find(|c| c.id == cabinet)
            .ok_or_else(|| format!("no cabinet {cabinet}"))?;
        let fronts = list(pr, c)?;
        let Some(target) = fronts.get(front) else {
            return Err(format!(
                "front {} does not exist: the cabinet has {} fronts",
                front + 1,
                fronts.len()
            ));
        };
        if target.kind != FrontKind::Drawer {
            return Err(format!("front {} is a door, not a drawer front", front + 1));
        }
        let m = pr.material(&c.material)?;
        let sections = sections(c, m.thickness)?;
        let layout = layout(pr, c, &sections)?;
        let stack_index = layout.stack_of[front];
        let st = &layout.stacks[stack_index];
        let visible: Vec<f64> = layout.drawer_fronts[st.first..=st.last]
            .iter()
            .map(|f| f.h)
            .collect();
        (stack_index, visible, st.first, st.last, st.grow)
    };
    let k = front - first;
    let n = visible.len();
    let mut next = visible.clone();
    if n == 1 {
        next[0] = height;
    } else {
        let total: f64 = visible.iter().sum();
        let rest = total - height;
        if rest <= 0.0 {
            return Err(format!(
                "a {height:.0} mm front leaves no height for the other fronts of the space"
            ));
        }
        let others: f64 = visible
            .iter()
            .enumerate()
            .filter(|(i, _)| *i != k)
            .map(|(_, h)| *h)
            .sum();
        for (i, h) in next.iter_mut().enumerate() {
            if i == k {
                *h = height;
            } else if others > 1e-9 {
                *h = visible[i] / others * rest;
            } else {
                *h = rest / (n - 1) as f64;
            }
        }
    }
    // The bottom front covers the bottom edge: its stored height is smaller than the visible one.
    let mut stored = next.clone();
    if let Some(first) = stored.first_mut() {
        *first -= grow;
    }
    if stored.iter().any(|h| !(h.is_finite() && *h > 0.0)) {
        return Err("the resized fronts do not fit the space".into());
    }
    let c = pr
        .cabinets
        .iter_mut()
        .find(|c| c.id == cabinet)
        .ok_or_else(|| format!("no cabinet {cabinet}"))?;
    let mut spaces = c.spaces();
    spaces[stack_index].heights = stored;
    c.drawer_spaces = spaces;
    c.drawers.clear();
    c.drawer_ids.clear();
    // The space heights now control the whole stack: a stored front height override would fight them.
    for o in &mut c.fronts {
        if o.index >= first && o.index <= last {
            o.height = None;
        }
    }
    c.fronts
        .retain(|o| o.width.is_some() || o.height.is_some() || o.x.is_some() || o.y.is_some());
    Ok(json!({
        "heights": next.iter().map(|h| (h * 10.0).round() / 10.0).collect::<Vec<_>>(),
        "space": stack_index,
    }))
}

/// The front under a point in cabinet coordinates (x to the right, y up, mm from the bottom-left corner of the
/// cabinet), if any.
pub fn front_at(p: &Project, c: &super::Cabinet, at: [f64; 2]) -> Result<Option<Front>, String> {
    Ok(list(p, c)?
        .into_iter()
        .find(|f| at[0] >= f.x && at[0] <= f.x + f.w && at[1] >= f.y && at[1] <= f.y + f.h))
}

/// A part of a door leaf in its style.
pub(super) struct LeafPart {
    pub name: &'static str,
    pub origin: [f64; 3],
    pub size: [f64; 3],
    pub texture: Texture,
    /// Banded contour segments.
    pub edges: &'static [usize],
}

/// Parts of a door leaf: the flat leaf, or the stiles and rails of a frame with the glass panel in it.
pub(super) fn leaf_parts(
    style: DoorStyle,
    leaf: &Front,
    thickness: f64,
) -> Result<Vec<LeafPart>, String> {
    let (x, y, w, h) = (leaf.x, leaf.y, leaf.w, leaf.h);
    let z = leaf.z;
    let flat = LeafPart {
        name: "Door",
        origin: [x, y, z],
        size: [w, h, thickness],
        texture: Texture::Vertical,
        edges: &[super::BOTTOM, super::LEFT, super::TOP, super::RIGHT],
    };
    match style {
        DoorStyle::Flat | DoorStyle::Gola => Ok(vec![flat]),
        DoorStyle::Frame | DoorStyle::Glass => {
            let f = FRAME_WIDTH;
            if !(w > 2.0 * f + 100.0 && h > 2.0 * f + 100.0) {
                return Err(format!(
                    "a {w:.0}×{h:.0} mm door is too small for a {f:.0} mm frame: at least {:.0}×{:.0} mm is needed",
                    2.0 * f + 100.0,
                    2.0 * f + 100.0
                ));
            }
            let mut parts = vec![
                LeafPart {
                    name: "Door stile",
                    origin: [x, y, z],
                    size: [f, h, thickness],
                    texture: Texture::Vertical,
                    edges: &[super::BOTTOM, super::LEFT, super::TOP],
                },
                LeafPart {
                    name: "Door stile",
                    origin: [x + w - f, y, z],
                    size: [f, h, thickness],
                    texture: Texture::Vertical,
                    edges: &[super::BOTTOM, super::TOP, super::RIGHT],
                },
                LeafPart {
                    name: "Door rail",
                    origin: [x + f, y, z],
                    size: [w - 2.0 * f, f, thickness],
                    texture: Texture::Horizontal,
                    edges: &[super::BOTTOM],
                },
                LeafPart {
                    name: "Door rail",
                    origin: [x + f, y + h - f, z],
                    size: [w - 2.0 * f, f, thickness],
                    texture: Texture::Horizontal,
                    edges: &[super::TOP],
                },
            ];
            if style == DoorStyle::Glass {
                // No separate glass material: the panel is the door material, named for what it is. Give that material
                // a transparency in the library to see through it.
                parts.push(LeafPart {
                    name: "Glass panel",
                    origin: [x + f, y + f, z],
                    size: [w - 2.0 * f, h - 2.0 * f, thickness],
                    texture: Texture::Default,
                    edges: &[],
                });
            }
            Ok(parts)
        }
    }
}

/// Why the handles cannot be fitted to the fronts; none — they fit.
pub(super) fn handle_error(c: &super::Cabinet, fronts: &Fronts) -> Option<String> {
    match c.handle_kind() {
        HandleKind::None | HandleKind::Gola => None,
        HandleKind::Bar => {
            let l = c.handle_length;
            if !(60.0..=2000.0).contains(&l) {
                return Some(format!("a bar handle is 60…2000 mm long, not {l:.0}"));
            }
            // A bar on a door stands up the front, a bar on a drawer front lies across it.
            let short = fronts
                .leaves
                .iter()
                .find(|f| f.h < l + 2.0 * HANDLE_EDGE)
                .or_else(|| {
                    fronts
                        .drawer_fronts
                        .iter()
                        .find(|f| f.w < l + 2.0 * HANDLE_EDGE)
                });
            short.map(|f| {
                format!(
                    "a {l:.0} mm bar does not fit a {:.0}×{:.0} mm front — shorten the handle",
                    f.w, f.h
                )
            })
        }
        // A knob needs 32 mm of front.
        HandleKind::Knob => fronts
            .leaves
            .iter()
            .chain(&fronts.drawer_fronts)
            .find(|f| f.h < 60.0 || f.w < 60.0)
            .map(|f| format!("a {:.0}×{:.0} mm front is too small for a knob", f.w, f.h)),
    }
}

/// Y of a handle on a front: the chosen band, kept clear of the front edges by `clearance`.
fn handle_y(position: HandlePosition, f: &Front, clearance: f64) -> f64 {
    let (lo, hi) = (f.y + clearance, f.y + f.h - clearance);
    if lo > hi {
        return f.y + f.h / 2.0;
    }
    match position {
        HandlePosition::Top => hi,
        HandlePosition::Middle => f.y + f.h / 2.0,
        HandlePosition::Bottom => lo,
    }
}

/// A bar or knob on a front: where it stands, the box it covers and its drilling.
fn handle(
    kind: HandleKind,
    id: u32,
    at: [f64; 3],
    length: f64,
    vertical: bool,
    model: &super::Hardware,
) -> (Furniture, Frame) {
    let hole = |pos: [f64; 3]| WorldHole {
        pos,
        dir: [0.0, 0.0, -1.0],
        diameter: model.hole_diameter,
        depth: model.hole_depth,
    };
    let (name, holes, lo, hi) = match kind {
        HandleKind::Bar => {
            let half = length / 2.0;
            // Centre-to-centre from the catalogue, kept inside the bar and clear of its ends.
            let along = (model.hole_spacing / 2.0).min((half - 20.0).max(0.0));
            let holes = if vertical {
                vec![hole([0.0, -along, 0.0]), hole([0.0, along, 0.0])]
            } else {
                vec![hole([-along, 0.0, 0.0]), hole([along, 0.0, 0.0])]
            };
            let (lo, hi) = if vertical {
                ([-8.0, -half, 0.0], [8.0, half, 30.0])
            } else {
                ([-half, -8.0, 0.0], [half, 8.0, 30.0])
            };
            (
                crate::i18n::t(format!("{} {length:.0} mm", model.name)),
                holes,
                lo,
                hi,
            )
        }
        _ => (
            model.name.clone(),
            vec![hole([0.0, 0.0, 0.0])],
            [-16.0, -16.0, 0.0],
            [16.0, 16.0, 30.0],
        ),
    };
    let frame = Frame {
        origin: at,
        ..Frame::IDENTITY
    };
    (
        Furniture {
            id,
            name,
            kind: crate::i18n::t("Handle"),
            source: String::new(),
            frame: Frame::IDENTITY,
            holes,
            lo,
            hi,
        },
        frame,
    )
}

/// 3D hardware of the handles: a bar or a knob on every door leaf and drawer front whose opening
/// uses one. Gola profile fronts have no handles; a drawer space may choose its own opening.
pub(super) fn handles(p: &Project, c: &super::Cabinet) -> Vec<(Furniture, Frame)> {
    let cabinet_kind = c.handle_kind();
    let Ok(m) = p.material(&c.material) else {
        return Vec::new();
    };
    let Ok(sections) = sections(c, m.thickness) else {
        return Vec::new();
    };
    let Ok(fronts) = layout(p, c, &sections) else {
        return Vec::new();
    };
    let any_handle = matches!(cabinet_kind, HandleKind::Bar | HandleKind::Knob)
        || fronts
            .stacks
            .iter()
            .any(|st| matches!(st.handle, HandleKind::Bar | HandleKind::Knob));
    if !any_handle {
        return Vec::new();
    }
    let thickness = match &c.door_material {
        Some(n) => match p.material(n) {
            Ok(dm) => dm.thickness,
            Err(_) => return Vec::new(),
        },
        None => m.thickness,
    };
    let o = c.back_origin();
    let mut out = Vec::new();
    let model = |kind: HandleKind| -> super::Hardware {
        match &c.handle_hardware {
            Some(name) => p.hardware_entry(name).unwrap_or_default(),
            None => super::hardware_catalog::builtin()
                .into_iter()
                .find(|h| {
                    h.name
                        == if kind == HandleKind::Knob {
                            "Knob"
                        } else {
                            "Bar handle"
                        }
                })
                .unwrap_or_default(),
        }
    };
    let mut place =
        |kind: HandleKind, front: &Front, x: f64, y: f64, length: f64, vertical: bool| {
            let model = model(kind);
            out.push(handle(
                kind,
                c.id,
                [o[0] + x, o[1] + y, o[2] + front.z + thickness],
                length,
                vertical,
                &model,
            ));
        };
    if matches!(cabinet_kind, HandleKind::Bar | HandleKind::Knob) {
        // Doors: the handle sits by the edge that opens, at the chosen height.
        let centre = c.width / 2.0;
        for f in &fronts.leaves {
            let x = if f.x + f.w / 2.0 < centre {
                f.x + f.w - HANDLE_EDGE
            } else {
                f.x + HANDLE_EDGE
            };
            let clearance = if cabinet_kind == HandleKind::Bar {
                c.handle_length / 2.0 + 10.0
            } else {
                20.0
            };
            place(
                cabinet_kind,
                f,
                x,
                handle_y(c.handle_position, f, clearance),
                c.handle_length,
                true,
            );
        }
    }
    // Drawer fronts: each space opens with its own mode; a bar lies across the front, shortened to its width.
    for (i, f) in fronts.drawer_fronts.iter().enumerate() {
        let kind = fronts.stacks[fronts.stack_of[i]].handle;
        if !matches!(kind, HandleKind::Bar | HandleKind::Knob) {
            continue;
        }
        let length = c.handle_length.min(f.w - 2.0 * HANDLE_EDGE);
        if kind == HandleKind::Bar && length < 60.0 {
            continue;
        }
        place(
            kind,
            f,
            f.x + f.w / 2.0,
            handle_y(c.handle_position, f, 20.0),
            length,
            false,
        );
    }
    out
}

/// 3D hardware of the handles on a corner unit: one handle on each of its two doors, on the wing faces.
pub(super) fn corner_handles(p: &Project, c: &super::Corner) -> Vec<(Furniture, Frame)> {
    let kind = c.handle_kind();
    if !c.doors || !matches!(kind, HandleKind::Bar | HandleKind::Knob) {
        return Vec::new();
    }
    let model = match &c.handle_hardware {
        Some(name) => p.hardware_entry(name).unwrap_or_default(),
        None => super::hardware_catalog::builtin()
            .into_iter()
            .find(|h| {
                h.name
                    == if kind == HandleKind::Knob {
                        "Knob"
                    } else {
                        "Bar handle"
                    }
            })
            .unwrap_or_default(),
    };
    let Ok(m) = p.material(&c.material) else {
        return Vec::new();
    };
    let dm = match &c.door_material {
        Some(n) => match p.material(n) {
            Ok(dm) => dm.thickness,
            Err(_) => return Vec::new(),
        },
        None => m.thickness,
    };
    let t = m.thickness;
    let g = c.door_gap;
    let method = c
        .method
        .as_ref()
        .and_then(|name| p.methods.iter().find(|m| &m.name == name));
    let carcass = method.map(|m| m.carcass).unwrap_or_default();
    let top_thickness = if carcass.top { t } else { 0.0 };
    let go = c
        .gola
        .then(|| method.and_then(|m| m.gola).unwrap_or_default());
    let rule = method.map_or(
        super::DoorRule {
            bottom: 0.0,
            ..Default::default()
        },
        |m| m.doors,
    );
    let bottom = c.plinth + g - rule.bottom;
    let top = match go {
        Some(go) => c.height - top_thickness - go.strip + go.lip,
        None => c.height - g + rule.top,
    };
    let dh = top - bottom;
    let (dwx, dwz) = (
        c.width_x - c.depth - dm - 2.0 * g,
        c.width_z - c.depth - 2.0 * g,
    );
    if !(dwx > 0.0 && dwz > 0.0 && dh > 0.0) {
        return Vec::new();
    }
    let clearance = if kind == HandleKind::Bar {
        c.handle_length / 2.0 + 10.0
    } else {
        20.0
    };
    let y = if bottom + clearance > top - clearance {
        bottom + dh / 2.0
    } else {
        match c.handle_position {
            HandlePosition::Top => top - clearance,
            HandlePosition::Middle => bottom + dh / 2.0,
            HandlePosition::Bottom => bottom + clearance,
        }
    };
    let o = c.position;
    let mut out = Vec::new();
    // X wing: the door face is z = depth + door thickness, the handle near the inner corner edge.
    let (f, mut frame) = handle(kind, c.id, [0.0, 0.0, 0.0], c.handle_length, true, &model);
    frame.origin = [
        o[0] + c.depth + dm + g + HANDLE_EDGE,
        o[1] + y,
        o[2] + c.depth + dm,
    ];
    out.push((f, frame));
    // Z wing: the door face is x = depth + door thickness; the frame turns local +Z to world +X.
    let (f, _) = handle(kind, c.id, [0.0, 0.0, 0.0], c.handle_length, true, &model);
    let frame = Frame {
        origin: [
            o[0] + c.depth + dm,
            o[1] + y,
            o[2] + c.depth + g + HANDLE_EDGE,
        ],
        x: [0.0, 0.0, -1.0],
        y: [0.0, 1.0, 0.0],
        z: [1.0, 0.0, 0.0],
    };
    out.push((f, frame));
    out
}

/// One hinge as hardware, with the dimensions of the catalogue entry.
fn hinge_fitting(
    model: &super::Hardware,
    edge_x: f64,
    inward: f64,
    y: f64,
    door_back: f64,
    stand_face: f64,
    stand_front: f64,
) -> (Furniture, Frame) {
    let hole = |pos: [f64; 3], dir: [f64; 3], diameter: f64, depth: f64| WorldHole {
        pos,
        dir,
        diameter,
        depth,
    };
    // The plate hole starts a hair outside the upright face and drills into it.
    let (px, pz) = (
        stand_face - edge_x + 0.01 * inward,
        stand_front - model.plate_offset - door_back,
    );
    let x1 = 50.0 * inward;
    let furniture = Furniture {
        id: 0,
        name: model.name.clone(),
        kind: crate::i18n::bazis("library.hinge").into(),
        source: String::new(),
        frame: Frame::IDENTITY,
        holes: vec![
            hole(
                [model.cup_setback * inward, 0.0, 0.0],
                [0.0, 0.0, 1.0],
                model.cup_diameter,
                model.cup_depth,
            ),
            hole(
                [px, model.plate_spacing / 2.0, pz],
                [-inward, 0.0, 0.0],
                model.plate_diameter,
                model.plate_depth,
            ),
            hole(
                [px, -model.plate_spacing / 2.0, pz],
                [-inward, 0.0, 0.0],
                model.plate_diameter,
                model.plate_depth,
            ),
        ],
        lo: [x1.min(0.0), -30.0, -40.0],
        hi: [x1.max(0.0), 30.0, 0.0],
    };
    (
        furniture,
        Frame {
            origin: [edge_x, y, door_back],
            ..Frame::IDENTITY
        },
    )
}

/// One drawer runner (half a pair) with the catalogue screws.
fn runner_fitting(
    model: &super::Hardware,
    depth: f64,
    face: f64,
    dir: f64,
    y: f64,
    front_z: f64,
) -> Furniture {
    let holes = [model.screw_front, model.screw_back.min(depth - 20.0)]
        .map(|d| WorldHole {
            pos: [face, y, front_z - d],
            dir: [dir, 0.0, 0.0],
            diameter: model.screw_diameter,
            depth: model.screw_depth,
        })
        .to_vec();
    Furniture {
        id: 0,
        name: format!("{} {depth:.0} mm (half a pair)", model.name),
        kind: crate::i18n::bazis("library.drawer").into(),
        source: String::new(),
        frame: Frame::IDENTITY,
        holes,
        lo: [0.0; 3],
        hi: [0.0; 3],
    }
}

/// Hinges and drawer runners of a parametric cabinet, from the hardware it names. The holes are
/// drilled by the same pass as the rest of the hardware; the count feeds the estimate.
pub(super) fn fittings(p: &Project, c: &super::Cabinet) -> Vec<(Furniture, Frame)> {
    let Ok(m) = p.material(&c.material) else {
        return Vec::new();
    };
    let t = m.thickness;
    let Ok(sections) = sections(c, t) else {
        return Vec::new();
    };
    let Ok(fronts) = layout(p, c, &sections) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    if c.doors > 0
        && let Ok(model) = p.cabinet_hardware(c, super::HardwareKind::Hinge)
    {
        for &(sx, sw) in &sections {
            let leaves: Vec<&Front> = fronts
                .leaves
                .iter()
                .filter(|l| {
                    let cx = l.x + l.w / 2.0;
                    cx >= sx && cx <= sx + sw
                })
                .collect();
            for (pos, leaf) in leaves.iter().enumerate() {
                let sides: Vec<bool> = if leaves.len() == 1 {
                    vec![true]
                } else {
                    [pos == 0, pos + 1 == leaves.len()]
                        .into_iter()
                        .enumerate()
                        .filter_map(|(i, yes)| yes.then_some(i == 0))
                        .collect()
                };
                for left_side in sides {
                    let (edge_x, inward, face) = if left_side {
                        (leaf.x, 1.0, sx)
                    } else {
                        (leaf.x + leaf.w, -1.0, sx + sw)
                    };
                    let n = hinge_count(leaf.h);
                    for k in 0..n {
                        let y =
                            leaf.y + 100.0 + (leaf.h - 200.0) * k as f64 / (n - 1).max(1) as f64;
                        let (fitting, mut frame) =
                            hinge_fitting(&model, edge_x, inward, y, leaf.z, face, c.depth);
                        for k in 0..3 {
                            frame.origin[k] += c.back_origin()[k];
                        }
                        out.push((fitting, frame));
                    }
                }
            }
        }
    }
    if !fronts.drawer_fronts.is_empty()
        && let Ok(model) = p.cabinet_hardware(c, super::HardwareKind::Runner)
    {
        let method = c
            .method
            .as_ref()
            .and_then(|name| p.methods.iter().find(|m| &m.name == name));
        let dr = method.map_or_else(super::DrawerRule::default, |m| m.drawers);
        let g = c.door_gap;
        let back_t = c
            .back
            .as_ref()
            .and_then(|name| p.material(name).ok())
            .map_or(0.0, |m| m.thickness);
        let back_z = match (c.back_groove, c.back.as_ref()) {
            (Some(groove), Some(_)) => groove.offset + groove.width.unwrap_or(back_t + 2.0),
            _ => 0.0,
        };
        let inner_d = (c.depth - back_z).max(1.0);
        let drawer_depth = c
            .drawer_depth
            .unwrap_or(((inner_d - 10.0) / 50.0).floor() * 50.0);
        let bm = c
            .back
            .as_ref()
            .and_then(|name| p.material(name).ok())
            .unwrap_or(m);
        for (i, front) in fronts.drawer_fronts.iter().enumerate() {
            let st = &fronts.stacks[fronts.stack_of[i]];
            let (dsx, dsw) = (st.dx, st.dw);
            let floor = if i == st.first { st.floor } else { front.y - g };
            let gola_below = st.gola.is_some() && i != st.first;
            let lift = (floor + dr.bottom + bm.thickness - (front.y + 20.0)).max(0.0)
                + if gola_below {
                    st.gola.map_or(0.0, |go| go.strip - go.gap - go.lip)
                } else {
                    0.0
                };
            let y = front.y + 20.0 + lift + 10.0;
            for (face, dir) in [(dsx, -1.0), (dsx + dsw, 1.0)] {
                out.push((
                    runner_fitting(&model, drawer_depth, face, dir, y, c.depth),
                    Frame {
                        origin: c.back_origin(),
                        ..Frame::IDENTITY
                    },
                ));
            }
        }
    }
    out
}
