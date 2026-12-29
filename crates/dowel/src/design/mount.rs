//! How a cabinet is fixed in the room: standing, wall anchors, a French cleat, a hanging rail, ceiling rods,
//! adjustable legs, built-in or freestanding as an island.
//!
//! The fields live on [`Cabinet`]; this module owns the type list, the mounting hardware that goes into the
//! estimate and the checks behind `mount.validate`. Mounting does not change the parts: it is a property of the
//! placement, and `legs` still decides whether the cabinet is built with leg geometry.

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::{Cabinet, Furniture};
use crate::geom::Frame;

/// Dowels that line a built-in cabinet up with its neighbours.
pub const DOWEL: &str = "Dowel 8x30";
/// Wall and neighbour screws.
pub const SCREW: &str = "Screw 5x50";
/// A 1200 mm French cleat bar.
pub const FRENCH_CLEAT: &str = "French cleat 1200";
/// A 2000 mm hanging rail.
pub const HANGING_RAIL: &str = "Hanging rail 2000";
/// A rod from the cabinet to the ceiling.
pub const SUSPENSION_ROD: &str = "Suspension rod";
/// The plate that fixes a rod to the ceiling.
pub const CEILING_PLATE: &str = "Ceiling plate";
/// One adjustable leg.
pub const ADJUSTABLE_LEG: &str = "Adjustable leg";

/// The widest gap a wall or ceiling fixing bridges, mm. A larger clearance is not a fixing.
pub const MAX_CLEARANCE: f64 = 200.0;

/// How a cabinet is fixed in the room.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[serde(rename_all = "snake_case")]
pub enum MountKind {
    /// Stands on the floor, usually on its plinth.
    #[default]
    Standing,
    /// Screwed to the wall behind it.
    Anchored,
    /// Hangs on a French cleat.
    FrenchCleat,
    /// Hangs on a rail fixed to the wall.
    HangingRail,
    /// Hangs from the ceiling on rods.
    Suspended,
    /// Stands on adjustable legs.
    AdjustableLegs,
    /// Fitted between walls or units, screwed on both sides.
    BuiltIn,
    /// Freestanding, reached from every side.
    Island,
}

impl MountKind {
    /// Every type, in the order `mount.list` reports them.
    pub const ALL: [MountKind; 8] = [
        MountKind::Standing,
        MountKind::Anchored,
        MountKind::FrenchCleat,
        MountKind::HangingRail,
        MountKind::Suspended,
        MountKind::AdjustableLegs,
        MountKind::BuiltIn,
        MountKind::Island,
    ];

    /// The name used in the file and in commands.
    pub fn as_str(&self) -> &'static str {
        match self {
            MountKind::Standing => "standing",
            MountKind::Anchored => "anchored",
            MountKind::FrenchCleat => "french_cleat",
            MountKind::HangingRail => "hanging_rail",
            MountKind::Suspended => "suspended",
            MountKind::AdjustableLegs => "adjustable_legs",
            MountKind::BuiltIn => "built_in",
            MountKind::Island => "island",
        }
    }

    /// Old files have no mount field: such a cabinet stands on the floor.
    pub fn is_standing(&self) -> bool {
        *self == MountKind::Standing
    }

    /// The type is fixed to a wall behind it.
    pub fn needs_wall(&self) -> bool {
        matches!(
            self,
            MountKind::Anchored
                | MountKind::FrenchCleat
                | MountKind::HangingRail
                | MountKind::BuiltIn
        )
    }

    /// The type is fixed to a ceiling above it.
    pub fn needs_ceiling(&self) -> bool {
        matches!(self, MountKind::Suspended)
    }

    /// Hardware the type can add to the estimate; quantities depend on the cabinet.
    pub fn hardware(&self) -> &'static [&'static str] {
        match self {
            MountKind::Standing | MountKind::Island => &[],
            MountKind::Anchored => &[SCREW],
            MountKind::FrenchCleat => &[FRENCH_CLEAT, SCREW],
            MountKind::HangingRail => &[HANGING_RAIL, SCREW],
            MountKind::Suspended => &[SUSPENSION_ROD, CEILING_PLATE],
            MountKind::AdjustableLegs => &[ADJUSTABLE_LEG],
            MountKind::BuiltIn => &[SCREW, DOWEL],
        }
    }
}

/// Wall anchors: how far the back is from the wall and how many screws hold it.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
#[serde(default)]
pub struct Anchor {
    /// Distance from the cabinet's back face to the wall, mm.
    pub setback: f64,
    /// Anchor points; 0 — two for every started 600 mm of width.
    pub count: u32,
    /// Screw diameter, mm.
    pub diameter: f64,
}

impl Default for Anchor {
    fn default() -> Self {
        Anchor {
            setback: 0.0,
            count: 0,
            diameter: 5.0,
        }
    }
}

impl Anchor {
    /// Anchor points the wall sees: the given count or two per started 600 mm, at least two.
    pub fn count_for(&self, width: f64) -> usize {
        if self.count > 0 {
            self.count as usize
        } else {
            ((width / 600.0).ceil().max(1.0) as usize) * 2
        }
    }
}

/// A bar on the wall: a French cleat or a hanging rail. The cabinet carries the matching half.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
#[serde(default)]
pub struct Cleat {
    /// Bar length, mm; 0 — the cabinet width.
    pub length: f64,
    /// Profile height (French cleat) or rail diameter, mm.
    pub height: f64,
    /// Standoff from the wall, mm.
    pub offset: f64,
}

impl Default for Cleat {
    fn default() -> Self {
        Cleat {
            length: 0.0,
            height: 60.0,
            offset: 0.0,
        }
    }
}

impl Cleat {
    /// A French cleat profile: 80 mm high.
    pub fn french() -> Self {
        Cleat {
            height: 80.0,
            ..Cleat::default()
        }
    }

    /// A hanging rail: 25 mm in diameter.
    pub fn rail() -> Self {
        Cleat {
            height: 25.0,
            ..Cleat::default()
        }
    }

    /// The length the bar covers: its own or the cabinet width.
    pub fn length_for(&self, width: f64) -> f64 {
        if self.length > 0.0 {
            self.length
        } else {
            width
        }
    }
}

impl Cabinet {
    /// The mount in effect. `legs: true` means adjustable legs unless another mount was chosen; any other
    /// mount is explicit and stays as set. Old files have no field and stand on the floor.
    pub fn mount_kind(&self) -> MountKind {
        match self.mount {
            MountKind::Standing if self.legs => MountKind::AdjustableLegs,
            kind => kind,
        }
    }
}

/// Mounting hardware for the estimate: generic names, whole counts, the same result for the same cabinet.
///
/// Legs that are already furniture under the cabinet (`legs: true` with a plinth) are counted there and are not
/// counted again here.
pub fn hardware(c: &Cabinet) -> Vec<(String, usize)> {
    let mut out = Vec::new();
    match c.mount_kind() {
        MountKind::Standing | MountKind::Island => {}
        MountKind::Anchored => {
            let n = c.anchor.unwrap_or_default().count_for(c.width);
            add(&mut out, SCREW, n);
        }
        MountKind::FrenchCleat => {
            let cleat = c.cleat.unwrap_or_else(Cleat::french);
            let bars = ((cleat.length_for(c.width) / 1200.0).ceil().max(1.0)) as usize;
            add(&mut out, FRENCH_CLEAT, bars);
            add(&mut out, SCREW, bars * 4);
        }
        MountKind::HangingRail => {
            let rail = c.rail.unwrap_or_else(Cleat::rail);
            let bars = ((rail.length_for(c.width) / 2000.0).ceil().max(1.0)) as usize;
            add(&mut out, HANGING_RAIL, bars);
            add(&mut out, SCREW, bars * 4);
        }
        MountKind::Suspended => {
            let rods = if c.width > 1200.0 { 6 } else { 4 };
            add(&mut out, SUSPENSION_ROD, rods);
            add(&mut out, CEILING_PLATE, rods);
        }
        MountKind::AdjustableLegs => {
            // The legs of a `legs: true` cabinet are furniture models; the estimate already counts each one.
            if !(c.legs && c.plinth > 0.0) {
                add(&mut out, ADJUSTABLE_LEG, leg_count(c.width));
            }
        }
        MountKind::BuiltIn => {
            add(&mut out, SCREW, 4);
            add(&mut out, DOWEL, 4);
        }
    }
    out
}

/// Category of the mounting views in `design::furniture`: the estimate counts the mount by [`hardware`], not by them.
pub const VIEW_KIND: &str = "Mounting";

/// Height of the wall fixing above the cabinet's bottom: the field, or three quarters of the height.
pub fn fixing_height(c: &Cabinet) -> f64 {
    if c.mount_height > 0.0 {
        c.mount_height.min(c.height)
    } else {
        c.height * 0.75
    }
}

/// A mounting view: its box in the cabinet's frame.
fn view(id: u32, name: String, origin: [f64; 3], size: [f64; 3]) -> (Furniture, Frame) {
    let f = Furniture {
        id,
        name,
        kind: VIEW_KIND.into(),
        source: String::new(),
        frame: Frame::IDENTITY,
        holes: Vec::new(),
        lo: [0.0; 3],
        hi: size,
    };
    (
        f,
        Frame {
            origin,
            ..Frame::IDENTITY
        },
    )
}

/// 3D furniture views of the mounting: the French cleat, the hanging rail, the suspension rods and their ceiling plates.
/// They sit from the cabinet's mount fields: the fixing height, the clearance to the wall or ceiling and the bar size.
///
/// Adjustable legs are the leg models under a cabinet on legs (`legs: true`) and are not drawn a second time here.
pub fn views(c: &Cabinet) -> Vec<(Furniture, Frame)> {
    let mut out = Vec::new();
    let o = c.back_origin();
    let clearance = c.mount_clearance.max(0.0);
    match c.mount_kind() {
        MountKind::FrenchCleat => {
            let bar = c.cleat.unwrap_or_else(Cleat::french);
            let (len, hgt) = (bar.length_for(c.width), bar.height);
            if !(len.is_finite() && len > 0.0 && hgt.is_finite() && hgt > 0.0) {
                return out;
            }
            // On the wall behind the cabinet: the profile stands off it by its own height.
            let z = -(clearance + bar.offset.max(0.0) + hgt);
            out.push(view(
                c.id,
                crate::i18n::t("French cleat"),
                [
                    o[0] + (c.width - len) / 2.0,
                    o[1] + fixing_height(c) - hgt / 2.0,
                    o[2] + z,
                ],
                [len, hgt, hgt],
            ));
        }
        MountKind::HangingRail => {
            let rail = c.rail.unwrap_or_else(Cleat::rail);
            let (len, dia) = (rail.length_for(c.width), rail.height);
            if !(len.is_finite() && len > 0.0 && dia.is_finite() && dia > 0.0) {
                return out;
            }
            let z = -(clearance + rail.offset.max(0.0) + dia);
            out.push(view(
                c.id,
                crate::i18n::t("Hanging rail"),
                [
                    o[0] + (c.width - len) / 2.0,
                    o[1] + fixing_height(c) - dia / 2.0,
                    o[2] + z,
                ],
                [len, dia, dia],
            ));
        }
        MountKind::Suspended => {
            // The ceiling is not part of the part file: the clearance is the visible gap above the cabinet.
            let len = clearance.max(100.0);
            let (w, d) = (c.width, c.depth);
            let (ix, iz) = ((w / 4.0).min(50.0), (d / 4.0).min(50.0));
            let xs: Vec<f64> = if w > 1200.0 {
                vec![ix, w / 2.0, w - ix]
            } else {
                vec![ix, w - ix]
            };
            for &x in &xs {
                for z in [iz, d - iz] {
                    out.push(view(
                        c.id,
                        crate::i18n::t("Suspension rod"),
                        [o[0] + x - 10.0, o[1] + c.height, o[2] + z - 10.0],
                        [20.0, len, 20.0],
                    ));
                    out.push(view(
                        c.id,
                        crate::i18n::t("Ceiling plate"),
                        [o[0] + x - 40.0, o[1] + c.height + len, o[2] + z - 40.0],
                        [80.0, 4.0, 80.0],
                    ));
                }
            }
        }
        // Screws, dowels and the legs are not drawn as a second model.
        MountKind::Standing
        | MountKind::Anchored
        | MountKind::AdjustableLegs
        | MountKind::BuiltIn
        | MountKind::Island => {}
    }
    out
}

/// Legs under a cabinet: 4, or 6 on cabinets wider than 1000 mm (the same rule as the leg models).
fn leg_count(width: f64) -> usize {
    if width > 1000.0 { 6 } else { 4 }
}

fn add(out: &mut Vec<(String, usize)>, name: &str, n: usize) {
    if n == 0 {
        return;
    }
    match out.iter_mut().find(|(k, _)| k == name) {
        Some(row) => row.1 += n,
        None => out.push((name.to_string(), n)),
    }
}

/// What `mount.validate` checks: the mount fields, the cabinet size and whether the place has a wall or ceiling.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spec {
    /// The mount in effect, with `legs` already applied.
    pub kind: MountKind,
    pub clearance: f64,
    pub mount_height: f64,
    pub anchor: Option<Anchor>,
    pub rail: Option<Cleat>,
    pub cleat: Option<Cleat>,
    /// Cabinet width, mm.
    pub width: f64,
    /// Cabinet height, mm.
    pub height: f64,
    /// The place has the wall the mount needs.
    pub wall: bool,
    /// The place has the ceiling the mount needs.
    pub ceiling: bool,
}

impl Spec {
    /// The mount of a cabinet placed in a room with or without a wall and a ceiling.
    pub fn from_cabinet(c: &Cabinet, wall: bool, ceiling: bool) -> Spec {
        Spec {
            kind: c.mount_kind(),
            clearance: c.mount_clearance,
            mount_height: c.mount_height,
            anchor: c.anchor,
            rail: c.rail,
            cleat: c.cleat,
            width: c.width,
            height: c.height,
            wall,
            ceiling,
        }
    }

    /// A candidate mount from command parameters, without a cabinet in the project.
    fn from_params(p: &Value, wall: bool, ceiling: bool) -> Result<Spec, String> {
        let params: Params =
            serde_json::from_value(p.clone()).map_err(|e| format!("mount: {e}"))?;
        let kind = match (params.mount, params.legs) {
            (MountKind::Standing, true) => MountKind::AdjustableLegs,
            (kind, _) => kind,
        };
        Ok(Spec {
            kind,
            clearance: params.mount_clearance,
            mount_height: params.mount_height,
            anchor: params.anchor,
            rail: params.rail,
            cleat: params.cleat,
            width: params.width,
            height: params.height,
            wall,
            ceiling,
        })
    }
}

/// Parameters of `mount.validate` when no cabinet id is given.
#[derive(Deserialize)]
struct Params {
    #[serde(default)]
    mount: MountKind,
    #[serde(default)]
    mount_clearance: f64,
    #[serde(default)]
    mount_height: f64,
    #[serde(default)]
    anchor: Option<Anchor>,
    #[serde(default)]
    rail: Option<Cleat>,
    #[serde(default)]
    cleat: Option<Cleat>,
    #[serde(default = "default_width")]
    width: f64,
    #[serde(default = "default_height")]
    height: f64,
    #[serde(default)]
    legs: bool,
}

fn default_width() -> f64 {
    600.0
}

fn default_height() -> f64 {
    720.0
}

/// A validation finding. Errors stop the mount; warnings do not.
#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct Issue {
    pub code: &'static str,
    pub message: String,
    pub warning: bool,
}

impl Issue {
    fn error(code: &'static str, message: impl Into<String>) -> Issue {
        Issue {
            code,
            message: message.into(),
            warning: false,
        }
    }
}

/// Everything wrong with a mount in the given place.
pub fn validate(s: &Spec) -> Vec<Issue> {
    let mut out = Vec::new();
    let kind = s.kind;
    if !s.clearance.is_finite() || s.clearance < 0.0 {
        out.push(Issue::error(
            "mount-clearance",
            format!(
                "the wall or ceiling clearance must be zero or more, not {} mm",
                s.clearance
            ),
        ));
    } else if (kind.needs_wall() || kind.needs_ceiling()) && s.clearance > MAX_CLEARANCE {
        out.push(Issue::error(
            "mount-clearance",
            format!(
                "a {} mm clearance is too wide to fix the cabinet: at most {MAX_CLEARANCE:.0} mm",
                s.clearance
            ),
        ));
    }
    if kind.needs_wall() && !s.wall {
        out.push(Issue::error(
            "mount-wall",
            format!(
                "a {} cabinet is fixed to a wall, but the place has none",
                kind.as_str()
            ),
        ));
    }
    if kind.needs_ceiling() && !s.ceiling {
        out.push(Issue::error(
            "mount-ceiling",
            format!(
                "a {} cabinet is fixed to a ceiling, but the place has none",
                kind.as_str()
            ),
        ));
    }
    if kind == MountKind::FrenchCleat {
        if s.cleat.is_none() {
            out.push(Issue::error(
                "mount-cleat",
                "a french cleat cabinet needs a cleat: give `cleat` or choose another mount",
            ));
        }
        if let Some(cleat) = s.cleat
            && !cleat_bar_ok(cleat, s.width)
        {
            out.push(Issue::error(
                "mount-cleat",
                "the cleat needs a positive profile height and a length, its own or the cabinet width",
            ));
        }
    }
    if kind == MountKind::HangingRail {
        if s.rail.is_none() {
            out.push(Issue::error(
                "mount-rail",
                "a hanging rail cabinet needs a rail: give `rail` or choose another mount",
            ));
        }
        if let Some(rail) = s.rail
            && !cleat_bar_ok(rail, s.width)
        {
            out.push(Issue::error(
                "mount-rail",
                "the rail needs a positive diameter and a length, its own or the cabinet width",
            ));
        }
    }
    if kind == MountKind::Anchored
        && let Some(anchor) = s.anchor
    {
        if !anchor.setback.is_finite() || anchor.setback < 0.0 {
            out.push(Issue::error(
                "mount-anchor",
                "the anchor setback must be zero or more, mm",
            ));
        }
        if !anchor.diameter.is_finite() || anchor.diameter <= 0.0 {
            out.push(Issue::error(
                "mount-anchor",
                "the anchor screw needs a diameter greater than zero",
            ));
        }
    }
    if !s.mount_height.is_finite() || s.mount_height < 0.0 {
        out.push(Issue::error(
            "mount-height",
            "the mount height must be zero or more, mm; 0 is automatic",
        ));
    } else if kind.needs_wall() && s.mount_height > s.height {
        out.push(Issue::error(
            "mount-height",
            format!(
                "the mount point at {} mm is above the cabinet ({} mm high)",
                s.mount_height, s.height
            ),
        ));
    }
    out
}

/// A bar with a profile and a length: its own or the cabinet width.
fn cleat_bar_ok(bar: Cleat, width: f64) -> bool {
    bar.height.is_finite()
        && bar.height > 0.0
        && bar.length_for(width).is_finite()
        && bar.length_for(width) > 0.0
}

/// `mount.list`: every type with the wall and ceiling it needs, the hardware it adds and the default fields.
pub fn list() -> Value {
    let types: Vec<Value> = MountKind::ALL
        .iter()
        .map(|kind| {
            json!({
                "kind": kind.as_str(),
                "needs_wall": kind.needs_wall(),
                "needs_ceiling": kind.needs_ceiling(),
                "hardware": kind.hardware(),
            })
        })
        .collect();
    json!({
        "types": types,
        "defaults": {
            "mount": MountKind::default().as_str(),
            "mount_clearance": 0.0,
            "mount_height": 0.0,
            "anchor": Anchor::default(),
            "rail": Cleat::rail(),
            "cleat": Cleat::french(),
        },
    })
}

/// `mount.list` and `mount.validate`. Validation reads the open project and never changes it.
pub fn command(pr: &super::Project, cmd: &str, p: &Value) -> Result<Value, String> {
    if cmd == "mount.list" {
        return Ok(list());
    }
    let env = |key: &str| -> Result<bool, String> {
        match p.get(key) {
            Some(v) => v.as_bool().ok_or_else(|| format!("{key}: true or false")),
            None => Ok(true),
        }
    };
    let (wall, ceiling) = (env("wall")?, env("ceiling")?);
    let spec = match p.get("id") {
        Some(_) => {
            let id = super::commands::idx(p, "id")? as u32;
            let c = pr
                .cabinets
                .iter()
                .find(|c| c.id == id)
                .ok_or_else(|| format!("no cabinet {id}"))?;
            Spec::from_cabinet(c, wall, ceiling)
        }
        None => Spec::from_params(p, wall, ceiling)?,
    };
    let issues = validate(&spec);
    Ok(json!({
        "valid": issues.iter().all(|i| i.warning),
        "mount": spec.kind.as_str(),
        "issues": issues,
    }))
}
