//! Panel "into the opening" (like the "~" key in Bazis): from a point on the front view the nearest
//! opening boundaries are found, and the panel fills it entirely minus the gaps. Doors and fronts are not boundaries.

use super::{Kind, PanelAnchor, Part, Plane};

/// Opening boundaries around a point and the resulting panel.
#[derive(Debug, Clone, PartialEq)]
pub struct Fill {
    /// Contour size (as in `panel.add`).
    pub size: [f64; 2],
    /// Bounding box min corner.
    pub position: [f64; 3],
    /// Edges tied to the opening boundaries (panel id 0 until the panel is created).
    pub anchors: Vec<PanelAnchor>,
}

fn blocks(p: &Part) -> bool {
    !matches!(p.kind, Kind::Door | Kind::Drawer | Kind::Sliding)
}

/// Geometry of a part bounding an opening; an inferred bound closes an open side of one unit.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Bound {
    pub origin: [f64; 3],
    pub size: [f64; 3],
    owner: u32,
    /// Index of the part in the built list; none for an inferred bound.
    part: Option<usize>,
}

impl Bound {
    fn of(index: usize, p: &Part) -> Self {
        Bound {
            origin: p.origin,
            size: p.size,
            owner: p.owner,
            part: Some(index),
        }
    }

    fn end(&self, axis: usize) -> f64 {
        self.origin[axis] + self.size[axis]
    }
}

/// Nearest boundaries along axis `axis` (0 — X, 1 — Y) from `at` among parts whose projection on the other
/// front-view axis covers the point. Parts covering the point along `axis` are not boundaries (a shelf doesn't bound
/// the opening width, a back panel bounds nothing). Returns (nearest left/below, nearest right/above).
fn raw_bounds(parts: &[Part], at: [f64; 2], axis: usize) -> (Option<Bound>, Option<Bound>) {
    let other = 1 - axis;
    let across =
        |p: &&Part| p.origin[other] <= at[other] && at[other] <= p.origin[other] + p.size[other];
    let cands: Vec<(usize, &Part)> = parts
        .iter()
        .enumerate()
        .filter(|(_, p)| blocks(p) && across(p))
        .collect();
    let lo = cands
        .iter()
        .filter(|(_, p)| p.origin[axis] + p.size[axis] <= at[axis])
        .max_by(|a, b| {
            (a.1.origin[axis] + a.1.size[axis]).total_cmp(&(b.1.origin[axis] + b.1.size[axis]))
        });
    let hi = cands
        .iter()
        .filter(|(_, p)| p.origin[axis] >= at[axis])
        .min_by(|a, b| a.1.origin[axis].total_cmp(&b.1.origin[axis]));
    (
        lo.map(|(i, p)| Bound::of(*i, p)),
        hi.map(|(i, p)| Bound::of(*i, p)),
    )
}

/// Nearest boundaries around a point in the front view, closing the sides a unit leaves open:
/// with no top panel the opening ends at the top of the sides that hold it, and a missing side ends at
/// the horizontal panels. Only parts of the same unit close each other.
pub(crate) fn opening_bounds(
    parts: &[Part],
    at: [f64; 2],
) -> (Option<Bound>, Option<Bound>, Option<Bound>, Option<Bound>) {
    let (mut l, mut r) = raw_bounds(parts, at, 0);
    let (mut b, mut t) = raw_bounds(parts, at, 1);
    if let (Some(lb), Some(rb)) = (l, r)
        && lb.owner == rb.owner
    {
        let x0 = lb.end(0);
        let width = (rb.origin[0] - x0).max(0.0);
        let z0 = lb.origin[2].max(rb.origin[2]);
        let z1 = lb.end(2).min(rb.end(2)).max(z0);
        if t.is_none() {
            let y = lb.end(1).min(rb.end(1));
            t = Some(Bound {
                origin: [x0, y, z0],
                size: [width, 0.0, z1 - z0],
                owner: lb.owner,
                part: None,
            });
        }
        if b.is_none() {
            let y = lb.origin[1].max(rb.origin[1]);
            b = Some(Bound {
                origin: [x0, y, z0],
                size: [width, 0.0, z1 - z0],
                owner: lb.owner,
                part: None,
            });
        }
    }
    if let (Some(bb), Some(tb)) = (b, t)
        && bb.owner == tb.owner
    {
        let y0 = bb.end(1);
        let height = (tb.origin[1] - y0).max(0.0);
        let z0 = bb.origin[2].max(tb.origin[2]);
        let z1 = bb.end(2).min(tb.end(2)).max(z0);
        if l.is_none() {
            let x = bb.origin[0].min(tb.origin[0]);
            l = Some(Bound {
                origin: [x, y0, z0],
                size: [0.0, height, z1 - z0],
                owner: bb.owner,
                part: None,
            });
        }
        if r.is_none() {
            let x = bb.end(0).max(tb.end(0));
            r = Some(Bound {
                origin: [x, y0, z0],
                size: [0.0, height, z1 - z0],
                owner: bb.owner,
                part: None,
            });
        }
    }
    (l, r, b, t)
}

/// Common Z range of two boundaries — the opening depth.
fn depth(a: &Bound, b: &Bound) -> Result<(f64, f64), String> {
    let (z0, z1) = (
        a.origin[2].max(b.origin[2]),
        (a.origin[2] + a.size[2]).min(b.origin[2] + b.size[2]),
    );
    if z1 > z0 {
        Ok((z0, z1))
    } else {
        Err("the opening bounds do not overlap in depth".into())
    }
}

fn need(b: Option<Bound>, side: &str, at: [f64; 2]) -> Result<Bound, String> {
    b.ok_or_else(|| format!("no opening bound {side} of point {at:?}"))
}

/// Where an exact position along the placement axis is measured from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FillReference {
    /// The cabinet's bottom (horizontal) or left (vertical) corner.
    Cabinet,
    /// The cabinet's top edge (horizontal) or right edge (vertical), measured from the outer edge
    /// to the far face of the new panel.
    Top,
    Right,
    /// The lower/left boundary of the opening at the pointer.
    Opening,
    /// The front edge of the opening (front panel depth).
    Front,
    /// The back edge of the opening (front panel depth).
    Back,
}

impl FillReference {
    pub fn as_str(self) -> &'static str {
        match self {
            FillReference::Cabinet => "cabinet",
            FillReference::Top => "top",
            FillReference::Right => "right",
            FillReference::Opening => "opening",
            FillReference::Front => "front",
            FillReference::Back => "back",
        }
    }
}

/// Outer frame of the unit (cabinet or exploded block) whose structural parts surround a
/// front-view point: the "cabinet" reference still works after a structural part is deleted
/// and the cabinet becomes a block.
fn enclosing_unit(parts: &[Part], at: [f64; 2]) -> Option<(u32, CabinetFrame)> {
    let mut frames: Vec<(u32, CabinetFrame)> = Vec::new();
    for p in parts.iter().filter(|p| blocks(p)) {
        if let Some((_, f)) = frames.iter_mut().find(|(owner, _)| *owner == p.owner) {
            let x0 = f.position[0].min(p.origin[0]);
            let y0 = f.position[1].min(p.origin[1]);
            let x1 = (f.position[0] + f.width).max(p.origin[0] + p.size[0]);
            let y1 = (f.position[1] + f.height).max(p.origin[1] + p.size[1]);
            f.position[0] = x0;
            f.position[1] = y0;
            f.width = x1 - x0;
            f.height = y1 - y0;
        } else {
            frames.push((
                p.owner,
                CabinetFrame {
                    position: p.origin,
                    width: p.size[0],
                    height: p.size[1],
                },
            ));
        }
    }
    frames
        .into_iter()
        .filter(|(_, f)| {
            at[0] >= f.position[0]
                && at[0] <= f.position[0] + f.width
                && at[1] >= f.position[1]
                && at[1] <= f.position[1] + f.height
        })
        .min_by(|a, b| (a.1.width * a.1.height).total_cmp(&(b.1.width * b.1.height)))
}

fn frame_at(parts: &[Part], at: [f64; 2]) -> Option<CabinetFrame> {
    enclosing_unit(parts, at).map(|(_, f)| f)
}

/// Owner of the unit (cabinet or exploded block) whose structural parts surround a front-view
/// point: a panel added into the opening goes inside that unit's tree.
pub fn unit_at(parts: &[Part], at: [f64; 2]) -> Option<u32> {
    enclosing_unit(parts, at).map(|(owner, _)| owner)
}

/// Cabinet bounds needed to measure an exact position from its corner.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CabinetFrame {
    pub position: [f64; 3],
    pub width: f64,
    pub height: f64,
}

/// Nearest boundaries of the opening at `at` along the placement axis:
/// horizontal — parts below and above (Y); vertical — parts left and right (X).
pub fn boundaries(parts: &[Part], plane: Plane, at: [f64; 2]) -> Option<(Bound, Bound)> {
    let (l, r, b, t) = opening_bounds(parts, at);
    match plane {
        Plane::Horizontal => Some((b?, t?)),
        Plane::Vertical => Some((l?, r?)),
        Plane::Front => None,
    }
}

/// Opening range along the placement axis at `at`: horizontal — Y (bottom face to top),
/// vertical — X (left face to right), mm in project coordinates.
pub fn opening_range(parts: &[Part], plane: Plane, at: [f64; 2]) -> Option<(f64, f64)> {
    let (l, r, b, t) = opening_bounds(parts, at);
    match plane {
        Plane::Horizontal => {
            let (b, t) = (b?, t?);
            Some((b.end(1), t.origin[1]))
        }
        Plane::Vertical => {
            let (l, r) = (l?, r?);
            Some((l.end(0), r.origin[0]))
        }
        Plane::Front => None,
    }
}

/// Depth range (back .. front) of the opening at front-view point `at`, for a front panel.
pub fn depth_range(parts: &[Part], at: [f64; 2]) -> Option<(f64, f64)> {
    let (l, r, _, _) = opening_bounds(parts, at);
    depth(&l?, &r?).ok()
}

/// Unit of an exact position along the placement axis.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FillUnit {
    /// Millimetres from the reference.
    Mm,
    /// Percent of the reference span (cabinet size or opening range, minus the panel thickness).
    Percent,
}

impl FillUnit {
    pub fn as_str(self) -> &'static str {
        match self {
            FillUnit::Mm => "mm",
            FillUnit::Percent => "percent",
        }
    }
}

/// Exact position of one division along the placement axis.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FillExact {
    pub value: f64,
    pub reference: FillReference,
    pub unit: FillUnit,
}

/// One or more panels in the opening at `at`: with `count` > 1 the panels are spread evenly in
/// the opening along the placement axis (horizontal: Y, vertical: X) with equal clear gaps,
/// including at both ends; with one panel `exact` sets the coordinate along that axis.
#[allow(clippy::too_many_arguments)]
pub fn plan_fills(
    parts: &[Part],
    plane: Plane,
    at: [f64; 2],
    thickness: f64,
    gaps: [f64; 4],
    exact: Option<FillExact>,
    count: u32,
    size: Option<[f64; 2]>,
    cabinet: Option<CabinetFrame>,
) -> Result<Vec<Fill>, String> {
    if count == 0 || count > 50 {
        return Err(format!("count {count} outside 1…50"));
    }
    let cabinet = cabinet.or_else(|| frame_at(parts, at));
    let eps = 1e-6;
    if plane == Plane::Front {
        if count > 1 {
            return Err("count applies to horizontal and vertical divisions".into());
        }
        let mut f = fill(parts, plane, at, thickness, gaps)?;
        if let Some([w, h]) = size {
            if !(w.is_finite() && h.is_finite() && w >= 0.0 && h >= 0.0) {
                return Err(format!("size {w}×{h} mm is not valid"));
            }
            let [max_w, max_h] = f.size;
            let nw = if w > 0.0 { w } else { max_w };
            let nh = if h > 0.0 { h } else { max_h };
            if nw > max_w + eps || nh > max_h + eps {
                return Err(format!(
                    "panel size {nw:.1}×{nh:.1} mm does not fit the {max_w:.1}×{max_h:.1} mm opening"
                ));
            }
            f.size = [nw, nh];
            if w > 0.0 {
                f.anchors.retain(|a| a.axis != 0);
            }
            if h > 0.0 {
                f.anchors.retain(|a| a.axis != 1);
            }
        }
        if let Some(spec) = exact {
            let (z0, z1) =
                depth_range(parts, at).ok_or("the opening has no depth range for a front panel")?;
            let travel = z1 - z0 - thickness;
            if travel < -eps {
                return Err(format!(
                    "the opening is {:.1} mm deep, less than the {thickness} mm panel",
                    z1 - z0
                ));
            }
            let (from_front, label) = match spec.reference {
                FillReference::Front => (true, "front"),
                FillReference::Back => (false, "back"),
                _ => return Err("front panels use the front or back reference".into()),
            };
            let pos_z = match (spec.unit, from_front) {
                (FillUnit::Mm, true) => {
                    if spec.value < -eps || spec.value > travel + eps {
                        return Err(format!(
                            "position {:.1} mm does not fit the opening depth: use 0.0–{travel:.1} mm from the front",
                            spec.value
                        ));
                    }
                    z1 - thickness - spec.value
                }
                (FillUnit::Mm, false) => {
                    if spec.value < -eps || spec.value > travel + eps {
                        return Err(format!(
                            "position {:.1} mm does not fit the opening depth: use 0.0–{travel:.1} mm from the back",
                            spec.value
                        ));
                    }
                    z0 + spec.value
                }
                (FillUnit::Percent, _) => {
                    if !(0.0..=100.0).contains(&spec.value) {
                        return Err(format!(
                            "position {:.1}% outside 0…100% from the {label}",
                            spec.value
                        ));
                    }
                    let d = spec.value / 100.0 * travel.max(0.0);
                    if from_front {
                        z1 - thickness - d
                    } else {
                        z0 + d
                    }
                }
            };
            f.position[2] = pos_z;
        }
        return Ok(vec![f]);
    }
    if size.is_some() {
        return Err("size applies to front panels only".into());
    }
    if count == 1 && exact.is_none() {
        return Ok(vec![fill(parts, plane, at, thickness, gaps)?]);
    }
    let axis = match plane {
        Plane::Horizontal => 1,
        Plane::Vertical => 0,
        Plane::Front => unreachable!(),
    };
    let (low, high) = opening_range(parts, plane, at)
        .ok_or_else(|| format!("no opening boundaries for the placement at {at:?}"))?;
    if count > 1 {
        let total = f64::from(count) * thickness;
        let free = high - low - total;
        if free < -eps {
            return Err(format!(
                "{count} panels of {thickness} mm do not fit in the {:.1} mm opening",
                high - low
            ));
        }
        let gap = free / (f64::from(count) + 1.0);
        let mut out = Vec::with_capacity(count as usize);
        for i in 0..count {
            let world = low + gap + f64::from(i) * (thickness + gap);
            let mut point = at;
            point[axis] = world;
            out.push(fill(parts, plane, point, thickness, gaps)?);
        }
        return Ok(out);
    }
    let spec = exact.expect("checked count == 1 with an exact position");
    let c = match spec.reference {
        FillReference::Opening => None,
        FillReference::Cabinet | FillReference::Top | FillReference::Right => {
            if spec.reference == FillReference::Top && plane != Plane::Horizontal {
                return Err("reference “top” applies to horizontal panels".into());
            }
            if spec.reference == FillReference::Right && plane != Plane::Vertical {
                return Err("reference “right” applies to vertical panels".into());
            }
            Some(cabinet.ok_or("the “cabinet” reference needs a cabinet under the pointer")?)
        }
        FillReference::Front | FillReference::Back => {
            return Err(
                "horizontal and vertical panels use the cabinet or opening reference".into(),
            );
        }
    };
    let world = match (spec.unit, spec.reference) {
        (FillUnit::Mm, FillReference::Opening) => low + spec.value,
        (FillUnit::Mm, FillReference::Cabinet) => c.map_or(0.0, |c| c.position[axis]) + spec.value,
        (FillUnit::Mm, FillReference::Top | FillReference::Right) => {
            let c = c.ok_or("the “cabinet” reference needs a cabinet under the pointer")?;
            let size = if axis == 1 { c.height } else { c.width };
            c.position[axis] + size - spec.value - thickness
        }
        (FillUnit::Percent, FillReference::Opening) => {
            if !(0.0..=100.0).contains(&spec.value) {
                return Err(format!("position {:.1}% outside 0…100%", spec.value));
            }
            low + spec.value / 100.0 * (high - low - thickness)
        }
        (FillUnit::Percent, FillReference::Cabinet) => {
            if !(0.0..=100.0).contains(&spec.value) {
                return Err(format!("position {:.1}% outside 0…100%", spec.value));
            }
            let c = c.ok_or("the “cabinet” reference needs a cabinet under the pointer")?;
            let size = if axis == 1 { c.height } else { c.width };
            c.position[axis] + spec.value / 100.0 * (size - thickness)
        }
        (FillUnit::Percent, FillReference::Top | FillReference::Right) => {
            if !(0.0..=100.0).contains(&spec.value) {
                return Err(format!("position {:.1}% outside 0…100%", spec.value));
            }
            let c = c.ok_or("the “cabinet” reference needs a cabinet under the pointer")?;
            let size = if axis == 1 { c.height } else { c.width };
            c.position[axis] + size - spec.value / 100.0 * (size - thickness) - thickness
        }
        _ => unreachable!(),
    };
    let fits = world >= low - eps && world + thickness <= high + eps;
    if !fits {
        let from = match spec.reference {
            FillReference::Cabinet => "the cabinet corner",
            FillReference::Top => "the cabinet top",
            FillReference::Right => "the cabinet right side",
            FillReference::Opening => "the opening edge",
            FillReference::Front | FillReference::Back => unreachable!(),
        };
        let (min, max) = match spec.reference {
            FillReference::Opening => {
                let range = high - low - thickness;
                match spec.unit {
                    FillUnit::Mm => (0.0, range),
                    FillUnit::Percent => (0.0, 100.0),
                }
            }
            FillReference::Cabinet => {
                let c = c.ok_or("the “cabinet” reference needs a cabinet under the pointer")?;
                let base = c.position[axis];
                let size = if axis == 1 { c.height } else { c.width };
                let lo = low - base;
                let hi = high - thickness - base;
                match spec.unit {
                    FillUnit::Mm => (lo, hi),
                    FillUnit::Percent => {
                        let span = size - thickness;
                        if span > eps {
                            (lo / span * 100.0, hi / span * 100.0)
                        } else {
                            (0.0, 0.0)
                        }
                    }
                }
            }
            FillReference::Top | FillReference::Right => {
                let c = c.ok_or("the “cabinet” reference needs a cabinet under the pointer")?;
                let size = if axis == 1 { c.height } else { c.width };
                let edge = c.position[axis] + size;
                let lo = edge - high;
                let hi = edge - low - thickness;
                match spec.unit {
                    FillUnit::Mm => (lo, hi),
                    FillUnit::Percent => {
                        let span = size - thickness;
                        if span > eps {
                            (lo / span * 100.0, hi / span * 100.0)
                        } else {
                            (0.0, 0.0)
                        }
                    }
                }
            }
            FillReference::Front | FillReference::Back => unreachable!(),
        };
        let unit = match spec.unit {
            FillUnit::Mm => "mm",
            FillUnit::Percent => "%",
        };
        return Err(format!(
            "position {:.1} {unit} does not fit the opening: use {min:.1}–{max:.1} {unit} from {from}",
            spec.value
        ));
    }
    let mut point = at;
    point[axis] = world;
    Ok(vec![fill(parts, plane, point, thickness, gaps)?])
}

/// Like [`fill`], optionally fixing the coordinate along the placement axis in millimetres
/// from the cabinet corner or from the opening edge (kept for callers that work in mm only).
pub fn fill_positioned(
    parts: &[Part],
    plane: Plane,
    at: [f64; 2],
    thickness: f64,
    gaps: [f64; 4],
    exact: Option<(f64, FillReference)>,
    cabinet: Option<CabinetFrame>,
) -> Result<Fill, String> {
    let exact = exact.map(|(value, reference)| FillExact {
        value,
        reference,
        unit: FillUnit::Mm,
    });
    let mut fills = plan_fills(parts, plane, at, thickness, gaps, exact, 1, None, cabinet)?;
    Ok(fills.remove(0))
}

/// One edge anchor of a fill panel to a boundary part, when the boundary is a real part.
fn bound_anchor(
    parts: &[Part],
    b: &Bound,
    axis: usize,
    edge: bool,
    reference_edge: bool,
    offset: f64,
) -> Option<PanelAnchor> {
    let p = parts.get(b.part?)?;
    Some(PanelAnchor {
        panel: 0,
        axis,
        edge,
        reference: p.key.clone(),
        reference_edge,
        offset,
        percent: None,
        dimension: false,
    })
}

/// Panel in the opening at point `at` (X, Y on the front view, mm). `gaps` are offsets from the boundaries in contour axes:
/// horizontal — [left, right, back, front], vertical — [back, front, bottom, top],
/// front — [left, right, bottom, top]. A horizontal panel rests its bottom face at height `at.y`,
/// a vertical one its left face at `at.x`, a front one is flush with the opening front.
pub fn fill(
    parts: &[Part],
    plane: Plane,
    at: [f64; 2],
    thickness: f64,
    gaps: [f64; 4],
) -> Result<Fill, String> {
    let [g0, g1, g2, g3] = gaps;
    let check = |size: [f64; 2]| {
        if size[0] > 0.0 && size[1] > 0.0 {
            Ok(size)
        } else {
            Err(format!("the opening minus the offsets is empty: {size:?}"))
        }
    };
    let (l, r, b, t) = opening_bounds(parts, at);
    match plane {
        Plane::Horizontal => {
            let (l, r) = (need(l, "on the left", at)?, need(r, "on the right", at)?);
            let (z0, z1) = depth(&l, &r)?;
            let x0 = l.end(0);
            let size = check([r.origin[0] - x0 - g0 - g1, z1 - z0 - g2 - g3])?;
            let zlow = if l.origin[2] >= r.origin[2] { &l } else { &r };
            let zhigh = if l.end(2) <= r.end(2) { &l } else { &r };
            let anchors = [
                bound_anchor(parts, &l, 0, false, true, g0),
                bound_anchor(parts, &r, 0, true, false, -g1),
                bound_anchor(parts, zlow, 2, false, false, g2),
                bound_anchor(parts, zhigh, 2, true, true, -g3),
            ]
            .into_iter()
            .flatten()
            .collect();
            Ok(Fill {
                size,
                position: [x0 + g0, at[1], z0 + g2],
                anchors,
            })
        }
        Plane::Vertical => {
            let (b, t) = (need(b, "below", at)?, need(t, "above", at)?);
            let (z0, z1) = depth(&b, &t)?;
            let y0 = b.end(1);
            let size = check([z1 - z0 - g0 - g1, t.origin[1] - y0 - g2 - g3])?;
            let zlow = if b.origin[2] >= t.origin[2] { &b } else { &t };
            let zhigh = if b.end(2) <= t.end(2) { &b } else { &t };
            let anchors = [
                bound_anchor(parts, &b, 1, false, true, g2),
                bound_anchor(parts, &t, 1, true, false, -g3),
                bound_anchor(parts, zlow, 2, false, false, g0),
                bound_anchor(parts, zhigh, 2, true, true, -g1),
            ]
            .into_iter()
            .flatten()
            .collect();
            Ok(Fill {
                size,
                position: [at[0], y0 + g2, z0 + g0],
                anchors,
            })
        }
        Plane::Front => {
            let (l, r, b, t) = (
                need(l, "on the left", at)?,
                need(r, "on the right", at)?,
                need(b, "below", at)?,
                need(t, "above", at)?,
            );
            let (_, z1) = depth(&l, &r)?;
            let (x0, y0) = (l.end(0), b.end(1));
            let size = check([r.origin[0] - x0 - g0 - g1, t.origin[1] - y0 - g2 - g3])?;
            let anchors = [
                bound_anchor(parts, &l, 0, false, true, g0),
                bound_anchor(parts, &r, 0, true, false, -g1),
                bound_anchor(parts, &b, 1, false, true, g2),
                bound_anchor(parts, &t, 1, true, false, -g3),
            ]
            .into_iter()
            .flatten()
            .collect();
            Ok(Fill {
                size,
                position: [x0 + g0, y0 + g2, z1 - thickness],
                anchors,
            })
        }
    }
}
