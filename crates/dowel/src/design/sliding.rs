//! Sliding doors: leaves, tracks, rollers and the rules that keep the system buildable.
//!
//! A system is a free-standing opening placed by its bottom-left-front corner; the leaves and the tracks
//! run in front of that plane (towards +Z). Track profiles, rollers, guides and stoppers are hardware models:
//! they are counted in the estimate and drawn as boxes, but they are not cut from a sheet.

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::{Furniture, Kind, Part, Project, commands::patch, rect};
use crate::geom::Frame;
use crate::panel::Texture;

/// Play between adjacent leaves across the depth, mm.
pub const LEAF_PLAY: f64 = 10.0;
/// Smallest overlap between neighbouring leaves, mm.
pub const MIN_OVERLAP: f64 = 20.0;
/// Smallest clearance above and below a leaf, mm.
pub const MIN_CLEARANCE: f64 = 8.0;
/// Chipboard/MDF density for the weight estimate, kg/m³.
pub const DENSITY: f64 = 730.0;
/// Fewest and most leaves a system can have.
pub const MIN_LEAVES: u32 = 2;
pub const MAX_LEAVES: u32 = 8;

fn two() -> u32 {
    2
}
fn fifty() -> f64 {
    50.0
}
fn forty() -> f64 {
    40.0
}
fn twenty() -> f64 {
    20.0
}
fn ten() -> f64 {
    10.0
}
fn kit_80() -> String {
    KITS[0].name.into()
}

/// A sliding-door system in front of a straight opening.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct SlidingSystem {
    pub id: u32,
    #[serde(default)]
    pub name: String,
    /// Bottom-left-front corner of the opening, mm; the system extends towards +Z.
    #[serde(default)]
    pub position: [f64; 3],
    /// Clear opening width and height, mm (the tracks and leaves fit inside this rectangle).
    #[serde(default)]
    pub opening_w: f64,
    #[serde(default)]
    pub opening_h: f64,
    /// Leaf material (its thickness is the leaf thickness).
    pub material: String,
    /// Edge banding on all four leaf edges.
    #[serde(default)]
    pub edge: Option<String>,
    /// Number of leaves.
    #[serde(default = "two")]
    pub n: u32,
    /// Overlap of neighbouring leaves in the closed position, mm.
    #[serde(default = "fifty")]
    pub overlap: f64,
    /// Number of tracks: 2 or 3.
    #[serde(default = "two")]
    pub tracks: u32,
    /// Height of the top track, mm.
    #[serde(default = "forty")]
    pub top_track_h: f64,
    /// Height of the bottom guide, mm.
    #[serde(default = "twenty")]
    pub bottom_guide_h: f64,
    #[serde(default = "ten")]
    pub top_clearance: f64,
    #[serde(default = "ten")]
    pub bottom_clearance: f64,
    /// Track overhang beyond the opening on each side, mm.
    #[serde(default = "ten")]
    pub side_clearance: f64,
    /// Roller/guide kit from [`KITS`].
    #[serde(default = "kit_80")]
    pub hardware_kit: String,
}

/// Hardware limits of a roller kit.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Kit {
    pub name: &'static str,
    /// Maximum leaf weight, kg.
    pub max_weight: f64,
    pub max_width: f64,
    pub max_height: f64,
}

/// Built-in kits: a lighter and a heavier roller set.
pub const KITS: [Kit; 2] = [
    Kit {
        name: "Sliding kit 80",
        max_weight: 80.0,
        max_width: 1200.0,
        max_height: 2700.0,
    },
    Kit {
        name: "Sliding kit 120",
        max_weight: 120.0,
        max_width: 1500.0,
        max_height: 3000.0,
    },
];

pub fn kit(name: &str) -> Option<&'static Kit> {
    KITS.iter().find(|k| k.name == name)
}

/// A validation finding. Warnings do not stop the build.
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
    fn warning(code: &'static str, message: impl Into<String>) -> Issue {
        Issue {
            code,
            message: message.into(),
            warning: true,
        }
    }
}

/// Geometry of a valid system.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Layout {
    pub leaf_w: f64,
    pub leaf_h: f64,
    pub leaf_t: f64,
    /// Track length including the side overhang, mm.
    pub track_len: f64,
    /// Depth occupied by all tracks, mm.
    pub track_depth: f64,
    /// Estimated weight of one leaf, kg.
    pub leaf_mass: f64,
}

/// Everything wrong with the parameters: warnings (weight, size) and errors (impossible geometry).
pub fn issues(p: &Project, s: &SlidingSystem) -> Vec<Issue> {
    let mut out = Vec::new();
    let m = match p.material(&s.material) {
        Ok(m) => Some(m),
        Err(e) => {
            out.push(Issue::error("material-missing", e));
            None
        }
    };
    let kit = match kit(&s.hardware_kit) {
        Some(k) => Some(k),
        None => {
            let names: Vec<&str> = KITS.iter().map(|k| k.name).collect();
            out.push(Issue::error(
                "unknown-kit",
                format!(
                    "no hardware kit “{}”: use {}",
                    s.hardware_kit,
                    names.join(" or ")
                ),
            ));
            None
        }
    };
    if !(s.opening_w.is_finite()
        && s.opening_h.is_finite()
        && s.opening_w > 0.0
        && s.opening_h > 0.0)
    {
        out.push(Issue::error(
            "opening-invalid",
            format!(
                "opening {}×{} mm must be greater than zero",
                s.opening_w, s.opening_h
            ),
        ));
    }
    if !(MIN_LEAVES..=MAX_LEAVES).contains(&s.n) {
        out.push(Issue::error(
            "leaves-invalid",
            format!("leaves {} outside {}…{}", s.n, MIN_LEAVES, MAX_LEAVES),
        ));
    }
    if !matches!(s.tracks, 2 | 3) {
        out.push(Issue::error(
            "tracks-invalid",
            format!("tracks {}: two or three", s.tracks),
        ));
    }
    if s.overlap < MIN_OVERLAP {
        out.push(Issue::error(
            "overlap-too-small",
            format!("overlap {} mm is less than {MIN_OVERLAP} mm", s.overlap),
        ));
    }
    if s.top_clearance < MIN_CLEARANCE || s.bottom_clearance < MIN_CLEARANCE {
        out.push(Issue::error(
            "clearance-too-small",
            format!(
                "clearances {} and {} mm: at least {MIN_CLEARANCE} mm is needed",
                s.top_clearance, s.bottom_clearance
            ),
        ));
    }
    if !(s.top_track_h > 0.0 && s.bottom_guide_h > 0.0) {
        out.push(Issue::error(
            "track-too-short",
            format!(
                "track heights {} and {} mm must be greater than zero",
                s.top_track_h, s.bottom_guide_h
            ),
        ));
    }
    if s.side_clearance < 0.0 {
        out.push(Issue::error(
            "track-too-short",
            format!("track overhang {} mm cannot be negative", s.side_clearance),
        ));
    }
    if s.position.iter().any(|v| !v.is_finite()) {
        out.push(Issue::error(
            "opening-invalid",
            "the position must be finite numbers",
        ));
    }
    let Some(m) = m else { return out };
    let t = m.thickness;
    let n = f64::from(s.n);
    let leaf_w = (s.opening_w + (n - 1.0) * s.overlap) / n;
    let leaf_h =
        s.opening_h - s.top_track_h - s.bottom_guide_h - s.top_clearance - s.bottom_clearance;
    if t <= 0.0 {
        out.push(Issue::error(
            "material-missing",
            format!("material “{}” has no thickness", s.material),
        ));
        return out;
    }
    if !(leaf_w > 0.0 && leaf_h > 0.0) {
        out.push(Issue::error(
            "opening-invalid",
            format!("tracks and clearances leave a {leaf_w:.1}×{leaf_h:.1} mm leaf"),
        ));
        return out;
    }
    if leaf_w <= s.overlap {
        out.push(Issue::error(
            "overlap-too-small",
            format!(
                "overlap {} mm leaves {leaf_w:.1} mm per leaf: no closed coverage",
                s.overlap
            ),
        ));
    }
    let mass = leaf_w * leaf_h * t * DENSITY / 1e9;
    if let Some(k) = kit {
        if leaf_w > k.max_width {
            out.push(Issue::warning(
                "leaf-too-wide",
                format!(
                    "leaf {leaf_w:.1} mm is wider than the {} kit allows ({:.0} mm)",
                    k.name, k.max_width
                ),
            ));
        }
        if leaf_h > k.max_height {
            out.push(Issue::warning(
                "leaf-too-tall",
                format!(
                    "leaf {leaf_h:.1} mm is taller than the {} kit allows ({:.0} mm)",
                    k.name, k.max_height
                ),
            ));
        }
        if mass > k.max_weight {
            out.push(Issue::warning(
                "leaf-too-heavy",
                format!(
                    "leaf is about {mass:.1} kg, the {} kit carries {:.0} kg",
                    k.name, k.max_weight
                ),
            ));
        }
    }
    out
}

/// The first error, if the parameters cannot be built.
fn check(p: &Project, s: &SlidingSystem) -> Result<(), String> {
    let errors: Vec<Issue> = issues(p, s).into_iter().filter(|i| !i.warning).collect();
    if errors.is_empty() {
        Ok(())
    } else {
        Err(errors
            .into_iter()
            .map(|i| i.message)
            .collect::<Vec<_>>()
            .join("; "))
    }
}

/// Computes the leaf and track geometry; errors when the parameters cannot be built.
pub fn layout(p: &Project, s: &SlidingSystem) -> Result<Layout, String> {
    check(p, s)?;
    let m = p.material(&s.material)?;
    let t = m.thickness;
    let n = f64::from(s.n);
    let leaf_w = (s.opening_w + (n - 1.0) * s.overlap) / n;
    let leaf_h =
        s.opening_h - s.top_track_h - s.bottom_guide_h - s.top_clearance - s.bottom_clearance;
    let track_depth = f64::from(s.tracks) * t + f64::from(s.tracks - 1) * LEAF_PLAY;
    Ok(Layout {
        leaf_w,
        leaf_h,
        leaf_t: t,
        track_len: s.opening_w + 2.0 * s.side_clearance,
        track_depth,
        leaf_mass: leaf_w * leaf_h * t * DENSITY / 1e9,
    })
}

/// Appends the leaves of every system to the parts list.
pub fn build(p: &Project, s: &SlidingSystem, out: &mut Vec<Part>) -> Result<(), String> {
    let l = layout(p, s)?;
    let m = p.material(&s.material)?;
    let edge = p.edge(&s.edge)?;
    for i in 0..s.n {
        let x = s.position[0] + f64::from(i) * (l.leaf_w - s.overlap);
        let y = s.position[1] + s.bottom_guide_h + s.bottom_clearance;
        // Even leaves go to the front track, odd ones to the next one behind.
        let slot = f64::from(i % s.tracks);
        let z = s.position[2] + (f64::from(s.tracks) - 1.0 - slot) * (l.leaf_t + LEAF_PLAY);
        let panel = rect(
            "Sliding door",
            m,
            l.leaf_w,
            l.leaf_h,
            Texture::Vertical,
            &[0, 1, 2, 3],
            edge,
        );
        out.push(
            Part::placed(
                s.id,
                Kind::Sliding,
                panel,
                [x, y, z],
                [l.leaf_w, l.leaf_h, l.leaf_t],
            )?
            .with_key(format!("{}:leaf:{i}", s.id)),
        );
    }
    Ok(())
}

/// Tracks, rollers, anti-jump, floor guides and stoppers as hardware models (no cut parts).
pub fn models(p: &Project) -> Vec<(Furniture, Frame)> {
    let mut out = Vec::new();
    for s in &p.sliding {
        let Ok(l) = layout(p, s) else { continue };
        let (x0, y0, z0) = (s.position[0], s.position[1], s.position[2]);
        let half = l.leaf_t / 2.0;
        let kind = crate::i18n::t("Sliding door hardware");
        let mut item = |name: &str, origin: [f64; 3], lo: [f64; 3], hi: [f64; 3]| {
            out.push((
                Furniture {
                    id: s.id,
                    name: crate::i18n::t(name),
                    kind: kind.clone(),
                    source: String::new(),
                    frame: Frame {
                        origin,
                        ..Frame::IDENTITY
                    },
                    holes: Vec::new(),
                    lo,
                    hi,
                },
                Frame::IDENTITY,
            ));
        };
        item(
            "Sliding top track",
            [x0 - s.side_clearance, y0 + s.opening_h - s.top_track_h, z0],
            [0.0; 3],
            [l.track_len, s.top_track_h, l.track_depth],
        );
        item(
            "Sliding bottom guide",
            [x0 - s.side_clearance, y0, z0],
            [0.0; 3],
            [l.track_len, s.bottom_guide_h, l.track_depth],
        );
        for i in 0..s.n {
            let x = x0 + f64::from(i) * (l.leaf_w - s.overlap);
            let y = y0 + s.bottom_guide_h + s.bottom_clearance;
            let slot = f64::from(i % s.tracks);
            let z = z0 + (f64::from(s.tracks) - 1.0 - slot) * (l.leaf_t + LEAF_PLAY);
            for dx in [25.0, l.leaf_w - 25.0] {
                item(
                    "Sliding roller",
                    [x + dx, y + l.leaf_h - 15.0, z + half],
                    [-12.0, -10.0, -half],
                    [12.0, 10.0, half],
                );
            }
            item(
                "Sliding anti-jump",
                [x + l.leaf_w / 2.0, y + l.leaf_h - 15.0, z + half],
                [-10.0, -8.0, -half],
                [10.0, 8.0, half],
            );
            item(
                "Sliding floor guide",
                [x + l.leaf_w / 2.0, y0 + 5.0, z + half],
                [-8.0, -5.0, -half],
                [8.0, 5.0, half],
            );
        }
        for x in [-s.side_clearance, s.opening_w + s.side_clearance] {
            item(
                "Sliding door stopper",
                [x0 + x, y0 + s.bottom_guide_h, z0],
                [-5.0, 0.0, 0.0],
                [5.0, 15.0, l.track_depth],
            );
        }
    }
    out
}

/// `sliding_door.add/set/remove/validate`.
pub fn command(pr: &mut Project, cmd: &str, p: &Value) -> Result<Value, String> {
    match cmd {
        "sliding_door.add" => add(pr, p),
        "sliding_door.set" => set(pr, p),
        "sliding_door.remove" => {
            let id = super::commands::idx(p, "id")? as u32;
            let before = pr.sliding.len();
            pr.sliding.retain(|s| s.id != id);
            if pr.sliding.len() == before {
                return Err(format!("no sliding doors {id}"));
            }
            Ok(Value::Null)
        }
        _ => validate(pr, p),
    }
}

fn add(pr: &mut Project, p: &Value) -> Result<Value, String> {
    let mut v = p.clone();
    {
        let obj = v
            .as_object_mut()
            .ok_or("the parameters must be an object")?;
        if let Some(cid) = obj.get("cabinet").and_then(Value::as_u64) {
            let cid = u32::try_from(cid).map_err(|_| "cabinet: a whole number is required")?;
            let c = pr
                .cabinets
                .iter()
                .find(|c| c.id == cid)
                .ok_or_else(|| format!("no cabinet {cid}"))?;
            if !obj.contains_key("position") {
                obj.insert(
                    "position".into(),
                    json!([c.position[0], c.position[1], c.position[2] + c.depth]),
                );
            }
            if !obj.contains_key("opening_w") {
                obj.insert("opening_w".into(), json!(c.width));
            }
            if !obj.contains_key("opening_h") {
                obj.insert("opening_h".into(), json!(c.height));
            }
            if !obj.contains_key("material") {
                obj.insert(
                    "material".into(),
                    json!(
                        c.door_material
                            .clone()
                            .unwrap_or_else(|| c.material.clone())
                    ),
                );
            }
            if !obj.contains_key("edge")
                && let Some(e) = &c.edge
            {
                obj.insert("edge".into(), json!(e));
            }
            obj.remove("cabinet");
        }
        // Placed from a front-view point (the GUI door tool): the nearest opening gives the size and plane.
        if let Some(at) = obj.remove("at") {
            let at: [f64; 2] = serde_json::from_value(at).map_err(|e| format!("at: {e}"))?;
            let parts = super::build(pr)?;
            let [l, r, b, t] = super::fronts::opening(&parts, at)?;
            let (x0, y0) = (l.origin[0] + l.size[0], b.origin[1] + b.size[1]);
            let z = (l.origin[2] + l.size[2]).min(r.origin[2] + r.size[2]);
            obj.entry("position").or_insert_with(|| json!([x0, y0, z]));
            obj.entry("opening_w")
                .or_insert_with(|| json!((r.origin[0] - x0).max(0.0)));
            obj.entry("opening_h")
                .or_insert_with(|| json!((t.origin[1] - y0).max(0.0)));
            if !obj.contains_key("material")
                && let Some(m) = pr.materials.first()
            {
                obj.insert("material".into(), json!(m.name));
            }
        }
        let id = pr.next_id();
        obj.insert("id".into(), json!(id));
    }
    let mut s: SlidingSystem =
        serde_json::from_value(v).map_err(|e| format!("sliding doors: {e}"))?;
    if s.name.is_empty() {
        s.name = crate::i18n::t(format!("Sliding doors {}", s.id));
    }
    check(pr, &s)?;
    pr.sliding.push(s.clone());
    Ok(summary(pr, &s))
}

fn set(pr: &mut Project, p: &Value) -> Result<Value, String> {
    let id = super::commands::idx(p, "id")? as u32;
    let i = pr
        .sliding
        .iter()
        .position(|s| s.id == id)
        .ok_or_else(|| format!("no sliding doors {id}"))?;
    let next: SlidingSystem = patch(&pr.sliding[i], p, "id")?;
    check(pr, &next)?;
    pr.sliding[i] = next.clone();
    Ok(summary(pr, &next))
}

fn validate(pr: &Project, p: &Value) -> Result<Value, String> {
    let s = match p.get("id") {
        Some(_) => {
            let id = super::commands::idx(p, "id")? as u32;
            pr.sliding
                .iter()
                .find(|s| s.id == id)
                .cloned()
                .ok_or_else(|| format!("no sliding doors {id}"))?
        }
        None => serde_json::from_value(p.clone()).map_err(|e| format!("sliding doors: {e}"))?,
    };
    let issues = issues(pr, &s);
    let valid = issues.iter().all(|i| i.warning);
    Ok(json!({
        "valid": valid,
        "issues": issues,
        "summary": if valid { Some(summary(pr, &s)) } else { None },
    }))
}

/// Command response: computed sizes, hardware kit and warnings.
fn summary(p: &Project, s: &SlidingSystem) -> Value {
    let l = layout(p, s).ok();
    json!({
        "id": s.id,
        "name": s.name,
        "opening": [s.opening_w, s.opening_h],
        "leaves": s.n,
        "tracks": s.tracks,
        "leaf": l.map(|l| json!({
            "width": l.leaf_w,
            "height": l.leaf_h,
            "thickness": l.leaf_t,
            "mass_kg": (l.leaf_mass * 100.0).round() / 100.0,
        })),
        "track_len": l.map(|l| l.track_len),
        "track_depth": l.map(|l| l.track_depth),
        "hardware_kit": s.hardware_kit,
        "warnings": issues(p, s).into_iter().filter(|i| i.warning).collect::<Vec<_>>(),
    })
}
