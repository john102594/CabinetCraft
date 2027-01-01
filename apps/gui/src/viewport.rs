//! Model window: 3D on the GPU (wgpu), like in Bazis — modes "No hidden lines", "Hidden thin",
//! "Wireframe", "Transparent"; front, left, top and axonometric views; LMB rotates, RMB pans,
//! the wheel zooms. Renders into its own texture (with antialiasing and depth) and is shown as an image.

use cabinetcraft_core::design::fill::{self, CabinetFrame, FillReference};
use cabinetcraft_core::design::{Guide, Kind, Part};
use cabinetcraft_core::mesh::{self, Mesh};

use crate::connect;
use eframe::egui::{self, Color32, Pos2, Vec2};
use eframe::egui_wgpu::{self, wgpu};
use wgpu::util::DeviceExt;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mode {
    /// "No hidden lines": solids and visible edges.
    Solid,
    /// "Hidden thin": plus hidden edges as a light line.
    Hidden,
    /// "Wireframe": edges only.
    Wire,
    /// "Transparent" (x-ray): translucent solids, all edges, part axes.
    XRay,
    /// "Textured": materials as images (Baltlaminat and custom), with visible edges.
    Textured,
}

impl Mode {
    pub const ALL: [(Mode, &str); 5] = [
        (Mode::Solid, "Hidden lines removed"),
        (Mode::Hidden, "Hidden lines thin"),
        (Mode::Wire, "Frame"),
        (Mode::XRay, "X-ray"),
        (Mode::Textured, "Textured"),
    ];
}

/// Result of a click in the model window.
#[derive(Clone, Debug, PartialEq)]
pub enum Click {
    None,
    /// Click on a part (index in the part list).
    Part(usize),
    /// Click on empty space — clear the selection.
    Empty,
    /// Right button (no drag) — menu; the part under the cursor, if any, and the front-view point in mm
    /// when the click was in the front view.
    Menu(Option<usize>, Option<[f64; 2]>),
    /// Click on a fitting (object number); `true` — right button.
    Furniture(u32, bool),
    /// The selection was dragged with the mouse: offset in mm (along one axis, whole mm).
    Move([f64; 3]),
    /// A handle changed the size of the selected panel: new `lo`, `hi` in mm.
    Resize([f64; 3], [f64; 3]),
    /// The ruler picked a point (a part vertex under the cursor), mm.
    Point([f64; 3]),
    /// The smart dimension tool picked a part and the snapped vertex when the pointer was near one.
    DimPick(usize, Option<[f64; 3]>),
    /// Shift+drag drew a frame: parts that are entirely inside it; `true` — Ctrl was held at the start (add to the selection).
    Frame(Vec<usize>, bool),
    /// The guide line tool placed a line: axis and position, mm.
    GuideAdd(usize, f64),
    /// The guide line tool caught a part edge: the line now follows the mouse.
    GuideCatch(Placing),
    /// The line in hand moved with the mouse: where it is now and where the mouse is along its axis, mm.
    GuideAt(f64, f64),
    /// A guide line was dragged: its index and new position, mm.
    GuideSet(usize, f64),
    /// Right click with the guide line or "into opening" tool on — turn it off.
    ToolCancel,
    /// The "into opening" tool clicked in the front view: the point in the opening, mm along X and Y.
    Fill([f64; 2]),
}

/// A guide line being placed: caught on a part edge, it follows the mouse until a click.
#[derive(Clone, Debug, PartialEq)]
pub struct Placing {
    pub axis: usize,
    /// The edge it was caught on, mm.
    pub edge: f64,
    /// Offset typed on the keyboard, mm; a leading "-" puts it on the side of the edge away from the mouse.
    pub typed: String,
    /// Where the line is now, mm.
    pub at: f64,
    /// Where the mouse was along the axis last time it was over a view, mm (sets the side of a typed offset).
    pub mouse: f64,
}

impl Placing {
    /// The line with the mouse at `mouse` mm along the axis: the typed offset towards the mouse (away with "-"),
    /// or `free` with nothing typed.
    pub fn follow(&mut self, mouse: f64, free: f64) {
        let away = self.typed.starts_with('-');
        self.at = match self
            .typed
            .trim_start_matches('-')
            .replace(',', ".")
            .parse::<f64>()
        {
            Ok(d) => self.edge + if (mouse >= self.edge) != away { d } else { -d },
            Err(_) => free,
        };
    }

    /// A character typed while placing: digits, one decimal point, a leading minus; false — not taken.
    pub fn type_char(&mut self, c: char) -> bool {
        let ok = c.is_ascii_digit()
            || (c == '-' && self.typed.is_empty())
            || (matches!(c, '.' | ',') && !self.typed.contains(['.', ',']));
        if ok {
            self.typed.push(c);
        }
        ok
    }
}

/// The four edges of a part rectangle `lo`..`hi` (mm along screen axes `axes`; `to` — mm to screen): axis, position, segment.
pub fn rect_edges(
    axes: [usize; 2],
    lo: [f64; 2],
    hi: [f64; 2],
    to: impl Fn(f64, f64) -> Pos2,
) -> [(usize, f64, [Pos2; 2]); 4] {
    [
        (axes[0], lo[0], [to(lo[0], lo[1]), to(lo[0], hi[1])]),
        (axes[0], hi[0], [to(hi[0], lo[1]), to(hi[0], hi[1])]),
        (axes[1], lo[1], [to(lo[0], lo[1]), to(hi[0], lo[1])]),
        (axes[1], hi[1], [to(lo[0], hi[1]), to(hi[0], hi[1])]),
    ]
}

/// The guide line tool in a flat view (front view or 3D along an axis): with no line in hand a click on a part edge
/// (`edges`, closer than 6 px) catches one; then it follows the mouse along its axis, or stands at the typed offset,
/// until a click places it. `mm_at` — mm along an axis under a screen point, `line` — a line across the window,
/// `snap` — a free position snapped to edges and lines.
#[allow(clippy::too_many_arguments)]
pub fn place_guide(
    ui: &egui::Ui,
    resp: &egui::Response,
    rect: egui::Rect,
    axes: [usize; 2],
    placing: Option<&Placing>,
    edges: impl FnOnce() -> Vec<(usize, f64, [Pos2; 2])>,
    mm_at: impl Fn(usize, Pos2) -> f64,
    line: impl Fn(usize, f64) -> [Pos2; 2],
    snap: impl Fn(usize, f64) -> f64,
) -> Click {
    let Some(m) = ui.ctx().pointer_hover_pos().filter(|m| rect.contains(*m)) else {
        return Click::None;
    };
    let painter = ui.painter_at(rect);
    let text = |s: String| {
        painter.text(
            m + Vec2::new(12.0, 12.0),
            egui::Align2::LEFT_TOP,
            s,
            egui::FontId::proportional(13.0),
            GUIDE,
        )
    };
    let name = |axis: usize| ["X", "Y", "Z"][axis];
    match placing {
        Some(p) if axes.contains(&p.axis) => {
            let mut p = p.clone();
            let mouse = mm_at(p.axis, m);
            p.follow(mouse, snap(p.axis, mouse));
            painter.extend(egui::Shape::dashed_line(
                &line(p.axis, p.edge),
                egui::Stroke::new(1.0, GUIDE.gamma_multiply(0.5)),
                3.0,
                3.0,
            ));
            painter.line_segment(line(p.axis, p.at), egui::Stroke::new(1.5, GUIDE));
            let typed = if p.typed.is_empty() {
                format!("  ({})", crate::i18n::t("or type a number"))
            } else {
                format!("  [{}▏]", p.typed)
            };
            text(format!(
                "{} {}  Δ {}{typed}",
                name(p.axis),
                crate::num(p.at),
                crate::num(p.at - p.edge)
            ));
            // The second click of a double click on the edge would place the line right there.
            if resp.clicked() && !resp.double_clicked() {
                Click::GuideAdd(p.axis, p.at)
            } else {
                Click::GuideAt(p.at, mouse)
            }
        }
        // Caught along the depth of this view: it moves in another one.
        Some(_) => Click::None,
        None => {
            let dist = |s: &[Pos2; 2]| egui::Rect::from_two_pos(s[0], s[1]).distance_to_pos(m);
            let near = edges()
                .iter()
                .map(|e| (e, dist(&e.2)))
                .filter(|(_, d)| *d < 6.0)
                .min_by(|a, b| a.1.total_cmp(&b.1))
                .map(|(e, _)| *e);
            match near {
                Some((axis, at, seg)) => {
                    painter.extend(egui::Shape::dashed_line(
                        &line(axis, at),
                        egui::Stroke::new(1.0, GUIDE.gamma_multiply(0.5)),
                        3.0,
                        3.0,
                    ));
                    painter.line_segment(seg, egui::Stroke::new(3.0, GUIDE));
                    text(format!("{} {}", name(axis), crate::num(at)));
                    if resp.clicked() {
                        Click::GuideCatch(Placing {
                            axis,
                            edge: at,
                            typed: String::new(),
                            at,
                            mouse: at,
                        })
                    } else {
                        Click::None
                    }
                }
                None => {
                    text(crate::i18n::t("click a part edge"));
                    Click::None
                }
            }
        }
    }
}

/// A panel drawn in the plane across axis `depth` with corners `lo`, `hi`: its `panel.add` plane and contour size
/// (front — width × height, horizontal — width × depth, vertical — depth × height).
/// The "into opening" tool as the 3D front view shows it: what goes in and how thick it is.
#[derive(Clone, Debug, PartialEq)]
pub struct FillGhost {
    /// horizontal | vertical | front | door | drawers.
    pub plane: &'static str,
    pub thickness: f64,
    pub gaps: [f64; 4],
    /// Exact coordinate along the placement axis (horizontal: Y, vertical: X), if enabled.
    pub exact: Option<f64>,
    pub reference: FillReference,
    /// Exact value is a percentage of the reference span.
    pub percent: bool,
    /// Number of panels: more than one are spread evenly in the opening.
    pub count: u32,
    /// Front panel custom width/height; 0 keeps the opening size.
    pub size: Option<[f64; 2]>,
    /// Cabinets to measure the exact coordinate and the opening from their corner.
    pub cabinets: Vec<CabinetFrame>,
}

/// Colour of guide lines (front view and 3D).
pub const GUIDE: Color32 = Color32::from_rgb(0x3d, 0xc8, 0xe6);

/// New bounds of panel `i` when handle `h` (−1 — edge `lo`, 1 — `hi`, 0 — leave) along axes
/// `axes` moved by `d` mm: edges snap to edges of other parts and to guide lines closer than `tol` mm, otherwise whole mm.
fn resized(
    parts: &[Part],
    guides: &[Guide],
    i: usize,
    axes: [usize; 2],
    h: [i8; 2],
    d: [f64; 2],
    tol: f64,
) -> ([f64; 3], [f64; 3]) {
    let p = &parts[i];
    let (mut lo, mut hi) = (p.origin, std::array::from_fn(|k| p.origin[k] + p.size[k]));
    let snap = |k: usize, v: f64| -> f64 {
        let lines = guides
            .iter()
            .filter(|g| g.axis == k && !g.hidden)
            .map(|g| g.at);
        let best = parts
            .iter()
            .enumerate()
            .filter(|(j, _)| *j != i)
            .flat_map(|(_, q)| [q.origin[k], q.origin[k] + q.size[k]])
            .chain(lines)
            .map(|e| e - v)
            .filter(|e| e.abs() < tol)
            .min_by(|a, b| a.abs().total_cmp(&b.abs()));
        best.map_or(v.round(), |b| v + b)
    };
    for (n, &k) in axes.iter().enumerate() {
        match h[n] {
            -1 => lo[k] = snap(k, lo[k] + d[n]).min(hi[k] - 1.0),
            1 => hi[k] = snap(k, hi[k] + d[n]).max(lo[k] + 1.0),
            _ => {}
        }
    }
    (lo, hi)
}

/// A fitting in the window: position, bounds in its own axes, model mesh (empty — drawn as a box).
#[derive(Clone, Debug)]
pub struct FurnView {
    pub id: u32,
    pub frame: cabinetcraft_core::geom::Frame,
    pub lo: [f64; 3],
    pub hi: [f64; 3],
    pub selected: bool,
    pub mesh: std::sync::Arc<Vec<cabinetcraft_core::panel::Tri>>,
    /// Full component model (materials, textures, UVs and normals) for GLB/glTF/OBJ placements.
    pub model: Option<std::sync::Arc<cabinetcraft_core::model3d::Model>>,
    /// Stable source key used to deduplicate the component's embedded textures.
    pub source: String,
}

impl PartialEq for FurnView {
    /// Meshes and models are compared by pointer: one model — one loaded copy.
    fn eq(&self, o: &Self) -> bool {
        self.id == o.id
            && self.frame == o.frame
            && self.lo == o.lo
            && self.hi == o.hi
            && self.selected == o.selected
            && self.source == o.source
            && std::sync::Arc::ptr_eq(&self.mesh, &o.mesh)
            && match (&self.model, &o.model) {
                (None, None) => true,
                (Some(a), Some(b)) => std::sync::Arc::ptr_eq(a, b),
                _ => false,
            }
    }
}

/// Camera: look-at point, angles and scale (mm per pixel), parallel projection.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Camera {
    pub target: [f32; 3],
    /// Rotation about the vertical, radians: 0 — looking from the front (along −Z).
    pub yaw: f32,
    /// Tilt: positive — looking from above.
    pub pitch: f32,
    pub mm_per_px: f32,
}

impl Camera {
    /// Default Bazis axonometry: 20° about OX and −20° about OY.
    pub const AXON: (f32, f32) = (-20.0, 20.0);

    /// "Camera to scene" direction, screen right and up.
    fn basis(&self) -> ([f32; 3], [f32; 3], [f32; 3]) {
        let (sy, cy, sp, cp) = (
            self.yaw.sin(),
            self.yaw.cos(),
            self.pitch.sin(),
            self.pitch.cos(),
        );
        let forward = [sy * cp, -sp, -cy * cp];
        let right = [cy, 0.0, sy];
        let up = cross(right, forward);
        (forward, right, up)
    }

    /// "World → clip" matrix for a `w`×`h` pixel window; `depth` — half-length of the scene along the view.
    fn view_proj(&self, w: f32, h: f32, depth: f32) -> [[f32; 4]; 4] {
        let (f, r, u) = self.basis();
        let (sx, sy) = (2.0 / (w * self.mm_per_px), 2.0 / (h * self.mm_per_px));
        let t = self.target;
        let d = |a: [f32; 3]| -(a[0] * t[0] + a[1] * t[1] + a[2] * t[2]);
        // Depth 0..1: the near plane is `depth` in front of the look-at point.
        let sz = 0.5 / depth;
        // Matrix columns (WGSL is column-major).
        [
            [r[0] * sx, u[0] * sy, f[0] * sz, 0.0],
            [r[1] * sx, u[1] * sy, f[1] * sz, 0.0],
            [r[2] * sx, u[2] * sy, f[2] * sz, 0.0],
            [d(r) * sx, d(u) * sy, d(f) * sz + 0.5, 1.0],
        ]
    }

    /// View ray through a screen point offset by `off` pixels from the center: origin and direction.
    fn ray(&self, off: Vec2, depth: f32) -> ([f32; 3], [f32; 3]) {
        let (f, r, u) = self.basis();
        let o = std::array::from_fn(|k| {
            self.target[k] + (off.x * r[k] - off.y * u[k]) * self.mm_per_px - f[k] * depth
        });
        (o, f)
    }

    /// Move the look-at point by `delta` screen pixels.
    fn pan(&mut self, delta: Vec2) {
        let (_, r, u) = self.basis();
        for k in 0..3 {
            self.target[k] += (-delta.x * r[k] + delta.y * u[k]) * self.mm_per_px;
        }
    }
}

fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

/// Ray-triangle intersection (Möller–Trumbore): distance along the ray.
/// Clicks on one spot step through the things under it: the first takes the nearest, the next one the thing behind it,
/// and so on round, while each click comes within 1.5 s of the one before. `step` false (a modifier held) always takes the nearest.
pub fn cycle<T: Copy>(
    last: &mut Option<(egui::Pos2, f64, usize)>,
    pos: egui::Pos2,
    now: f64,
    hits: &[T],
    step: bool,
) -> Option<T> {
    let n = match *last {
        Some((p, t, n)) if step && p.distance(pos) < 3.0 && now - t < 1.5 => n + 1,
        _ => 0,
    };
    *last = Some((pos, now, n));
    hits.get(n % hits.len().max(1)).copied()
}

fn hit(o: [f32; 3], d: [f32; 3], t: &[[f32; 3]; 3]) -> Option<f32> {
    let sub = |a: [f32; 3], b: [f32; 3]| [a[0] - b[0], a[1] - b[1], a[2] - b[2]];
    let dot = |a: [f32; 3], b: [f32; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
    let (e1, e2) = (sub(t[1], t[0]), sub(t[2], t[0]));
    let p = cross(d, e2);
    let det = dot(e1, p);
    if det.abs() < 1e-9 {
        return None;
    }
    let s = sub(o, t[0]);
    let u = dot(s, p) / det;
    let q = cross(s, e1);
    let v = dot(d, q) / det;
    let dist = dot(e2, q) / det;
    ((0.0..=1.0).contains(&u) && v >= 0.0 && u + v <= 1.0 && dist > 0.0).then_some(dist)
}

/// Embedded component image used by the current scene, keyed by model source and texture index.
#[derive(Clone, Debug, PartialEq)]
pub struct ModelTextureSlot {
    pub key: String,
    pub bytes: std::sync::Arc<Vec<u8>>,
}

/// How to color the scene (see `Scene::new`): panel textures by full material name, component
/// textures after them in the same index space, and the flat role colours when not textured.
#[derive(Clone, Copy)]
struct Look<'a> {
    panels: &'a [(String, String, [f64; 2])],
    models: &'a [ModelTextureSlot],
    panel_textures: bool,
    wire: bool,
}

/// Color of the selected part.
const SELECTED: [f32; 3] = [1.0, 0.62, 0.2];

/// Part color by role: carcass — beige, back panel — gray, fronts — light blue.
fn color(kind: Kind) -> [f32; 3] {
    match kind {
        Kind::Body => [0.93, 0.86, 0.75],
        Kind::Back => [0.80, 0.80, 0.80],
        Kind::Door | Kind::Drawer => [0.68, 0.79, 0.90],
        Kind::Sliding => [0.56, 0.73, 0.88],
    }
}

const SAMPLES: u32 = 4;
const COLOR: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8UnormSrgb;
const DEPTH: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;
/// Bytes per vertex: position, normal, RGBA color, texture coordinates.
const STRIDE: u64 = 48;

const SHADER: &str = r#"
struct U { view_proj: mat4x4<f32>, light: vec4<f32>, params: vec4<f32> };
@group(0) @binding(0) var<uniform> u: U;
@group(1) @binding(0) var tex: texture_2d<f32>;
@group(1) @binding(1) var samp: sampler;
struct VIn { @location(0) pos: vec3<f32>, @location(1) normal: vec3<f32>, @location(2) color: vec4<f32>, @location(3) uv: vec2<f32> };
struct VOut { @builtin(position) clip: vec4<f32>, @location(0) color: vec4<f32>, @location(1) uv: vec2<f32> };

@vertex fn vs_tri(v: VIn) -> VOut {
    var o: VOut;
    o.clip = u.view_proj * vec4<f32>(v.pos, 1.0);
    let k = 0.45 + 0.55 * abs(dot(normalize(v.normal), u.light.xyz));
    o.color = vec4<f32>(v.color.rgb * k, v.color.a * u.params.x);
    o.uv = v.uv;
    return o;
}

@vertex fn vs_line(v: VIn) -> VOut {
    var o: VOut;
    o.clip = u.view_proj * vec4<f32>(v.pos, 1.0);
    // Edges slightly closer to the camera so they don't sink into their own part's faces.
    o.clip.z = o.clip.z - u.params.y * o.clip.w;
    o.color = v.color;
    o.uv = vec2<f32>(0.0, 0.0);
    return o;
}

// Color times texture: materials without an image get a white pixel texture.
@fragment fn fs(i: VOut) -> @location(0) vec4<f32> { return i.color * textureSample(tex, samp, i.uv); }
"#;

/// Infinite grid (like the cadcraft canvas): one full-screen triangle; for each pixel — a point
/// on the grid plane (the floor, or the wall facing an almost edge-on view: `grid_axis`), lines every
/// `minor` and `major` mm with antialiasing, axes through the origin; depth is real, parts occlude the grid.
const GRID_SHADER: &str = r#"
struct G { eye: vec4<f32>, r: vec4<f32>, u: vec4<f32>, f: vec4<f32>, half: vec4<f32>, grid: vec4<f32>, minor_c: vec4<f32>, major_c: vec4<f32> };
@group(0) @binding(0) var<uniform> g: G;
struct VOut { @builtin(position) clip: vec4<f32>, @location(0) ndc: vec2<f32> };
struct FOut { @location(0) color: vec4<f32>, @builtin(frag_depth) depth: f32 };

@vertex fn vs(@builtin(vertex_index) i: u32) -> VOut {
    let p = vec2<f32>(f32((i << 1u) & 2u) * 2.0 - 1.0, f32(i & 2u) * 2.0 - 1.0);
    var o: VOut;
    o.clip = vec4<f32>(p, 0.5, 1.0);
    o.ndc = p;
    return o;
}

fn line(c: f32, step: f32) -> f32 {
    let x = c / step;
    let w = fwidth(x);
    let d = abs(fract(x - 0.5) - 0.5) / max(w, 1e-6);
    return 1.0 - min(d, 1.0);
}

@fragment fn fs(v: VOut) -> FOut {
    let n = u32(g.grid.z);
    let f = g.f.xyz;
    // Point on the near plane under the pixel and a ray along the view.
    let o = g.eye.xyz + v.ndc.x * g.half.x * g.r.xyz + v.ndc.y * g.half.y * g.u.xyz - f * g.half.z;
    let fn_ = f[n];
    if (abs(fn_) < 1e-4) { discard; }
    let t = (g.grid.w - o[n]) / fn_;
    if (t < 0.0) { discard; }
    let p = o + f * t;
    let a = (n + 1u) % 3u;
    let b = (n + 2u) % 3u;
    let minor = max(line(p[a], g.grid.x), line(p[b], g.grid.x));
    let major = max(line(p[a], g.grid.y), line(p[b], g.grid.y));
    // Axes through the origin: X — red, Y — green, Z — blue (dark, as in cadcraft).
    let axis_colors = array<vec3<f32>, 3>(vec3<f32>(0.34, 0.16, 0.16), vec3<f32>(0.16, 0.29, 0.18), vec3<f32>(0.16, 0.22, 0.38));
    let ax_a = 1.0 - min(abs(p[b]) / max(fwidth(p[b]), 1e-6), 1.0);
    let ax_b = 1.0 - min(abs(p[a]) / max(fwidth(p[a]), 1e-6), 1.0);
    var col = mix(g.minor_c.rgb, g.major_c.rgb, major);
    var alpha = max(minor, major);
    col = mix(col, axis_colors[a], ax_a);
    col = mix(col, axis_colors[b], ax_b);
    alpha = max(alpha, max(ax_a, ax_b));
    if (alpha < 0.01) { discard; }
    var out: FOut;
    out.color = vec4<f32>(col, alpha);
    out.depth = clamp(dot(f, p - g.eye.xyz) * g.half.w + 0.5, 0.0, 1.0);
    return out;
}
"#;

/// Where the grid lies along the view axis: through the origin, but not in front of the model — otherwise when looking
/// from behind, left or below it covers the model. `f` — view direction along this axis.
fn grid_plane(f: f32, lo: f32, hi: f32) -> f32 {
    if f > 0.0 { hi.max(0.0) } else { lo.min(0.0) }
}

/// Window grid: enabled, step (mm), major line — every N-th.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Grid {
    pub on: bool,
    pub step: f32,
    pub major: u32,
}

impl Default for Grid {
    fn default() -> Self {
        Grid {
            on: true,
            step: 10.0,
            major: 10,
        }
    }
}

/// Grid step for the zoom: `step` × 1, 2, 5, 10, 20, 50… until lines are no closer than `min_px` (as in SolidCraft).
pub fn adaptive(step: f64, px_per_mm: f64, min_px: f64) -> f64 {
    let step = step.max(1e-6);
    let mut s = step;
    for k in 0..60 {
        if s * px_per_mm >= min_px {
            break;
        }
        s = step * [2.0, 5.0, 10.0][k % 3] * 10f64.powi((k / 3) as i32);
    }
    s
}

/// Axis the 3D grid is perpendicular to for view direction `f`, given last frame's (`last`): the floor (1, Y up)
/// unless it is seen almost edge-on (as in the Front or Left view) — then the wall facing the view (2 or 0).
/// Leaving the floor at ~11.5° and returning at ~15° keeps the grid from flickering near the threshold;
/// the wall changes only near a side view, never at 45°. After SolidCraft's `grid_plane` (MIT OR Apache-2.0).
fn grid_axis(f: [f32; 3], last: usize) -> usize {
    const EDGE_ON: f32 = 0.2;
    const EDGE_LEAVE: f32 = 0.26;
    const SIDE_VIEW: f32 = 0.966;
    let horizontal = f[0].hypot(f[2]);
    if horizontal.is_nan() || horizontal <= 0.0 {
        return 1;
    }
    if last == 1 && f[1].abs() <= EDGE_ON {
        return if f[2].abs() >= f[0].abs() { 2 } else { 0 };
    }
    if last != 1 && f[1].abs() <= EDGE_LEAVE {
        if f[0].abs() / horizontal >= SIDE_VIEW {
            return 0;
        }
        if f[2].abs() / horizontal >= SIDE_VIEW {
            return 2;
        }
        return last;
    }
    1
}

/// Scene buffers on the GPU.
struct Scene {
    tris: wgpu::Buffer,
    indices: wgpu::Buffer,
    index_count: u32,
    /// Triangles grouped by image: (texture index in `Viewport::textures` or none, index range).
    batches: Vec<(Option<usize>, std::ops::Range<u32>)>,
    /// Edges, project axes and part axes (x-ray).
    lines: wgpu::Buffer,
    line_count: u32,
    axes_count: u32,
    part_axes_count: u32,
    /// Boxes of hardware without a mesh (lines).
    boxes_count: u32,
    /// Scene bounds.
    lo: [f32; 3],
    hi: [f32; 3],
    /// Fitting triangles in project coordinates — for click picking: (triangle, object number).
    furniture: Vec<(cabinetcraft_core::panel::Tri, u32)>,
}

struct Target {
    size: [u32; 2],
    msaa: wgpu::TextureView,
    resolve: wgpu::TextureView,
    depth: wgpu::TextureView,
    id: egui::TextureId,
}

struct Gpu {
    grid_pipe: wgpu::RenderPipeline,
    grid_uniforms: wgpu::Buffer,
    grid_bind: wgpu::BindGroup,
    uniforms: wgpu::Buffer,
    bind: wgpu::BindGroup,
    solid: wgpu::RenderPipeline,
    glass: wgpu::RenderPipeline,
    lines_visible: wgpu::RenderPipeline,
    lines_hidden: wgpu::RenderPipeline,
    lines_all: wgpu::RenderPipeline,
    target: Option<Target>,
    tex_layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    white: wgpu::BindGroup,
    /// Loaded images: path → bind group (none — image unreadable).
    images: Vec<(String, Option<wgpu::BindGroup>)>,
}

pub struct Viewport {
    pub camera: Camera,
    /// Grid (drawing settings).
    pub grid: Grid,
    pub mode: Mode,
    /// Fittings: model mesh or a box by bounds.
    pub furniture: Vec<FurnView>,
    furniture_built: Vec<FurnView>,
    gpu: Option<Gpu>,
    scene: Option<Scene>,
    /// CPU-side mesh: for click-picking parts and recoloring the selection.
    mesh: Mesh,
    /// Part revision the mesh was built from, and the selection the scene was built with.
    revision: Option<u64>,
    selected: Option<Vec<usize>>,
    /// Parts whose contour failed to build: (name, reason).
    pub errors: Vec<(String, String)>,
    fitted: bool,
    /// View caption in the window corner ("Front", "Top"…).
    pub label: Option<&'static str>,
    /// Material textures: (full material name, image path, tile mm along grain × across).
    pub textures: Vec<(String, String, [f64; 2])>,
    textures_built: Vec<(String, String, [f64; 2])>,
    /// Component textures matching the current scene batches (indices after `textures`).
    model_textures: Vec<ModelTextureSlot>,
    model_textures_built: Vec<ModelTextureSlot>,
    mode_built: Option<Mode>,
    /// Dragging the selection: accumulated mouse offset (screen pixels) and the offset the scene was built with.
    dragging: Option<Vec2>,
    /// Where the last click was and how many times in a row (see `cycle`).
    clicks: Option<(egui::Pos2, f64, usize)>,
    offset_built: [f32; 3],
    /// A size handle is being dragged: which one (by screen axes) and the accumulated mouse offset (pixels).
    resize: Option<([i8; 2], Vec2)>,
    /// The ruler is on: its measurements; clicks pick part vertices.
    pub ruler: Option<Ruler>,
    /// Smart dimension tool: clicks pick parts (and snap to vertices) instead of selecting.
    pub dim_pick: bool,
    /// Dimension lines drawn in every view: endpoints in project coordinates and the label.
    pub constraint_dims: Vec<([f64; 3], [f64; 3], String)>,
    /// Guide lines of the project: drawn dashed, size handles snap to them.
    pub guides: Vec<Guide>,
    /// Fronts opening: each part's motion, how far open (0…1) and the parts that hit something.
    pub opening: Option<Opening>,
    /// Furniture/component ids selected as instances (a component has no parts to drag by).
    pub selected_furniture: Vec<u32>,
    /// Drag a selected part on the floor plane (X/Z) instead of the dominant screen axis.
    pub floor_drag: bool,
    /// Connection assistant: boxes the dragged instance can snap to, the dragged box before the
    /// move, and the contact found in the last frame (highlighted in the view).
    pub connect_targets: Vec<crate::connect::Target>,
    pub drag_box: Option<([f64; 3], [f64; 3])>,
    connect_fit: Option<crate::connect::Fit>,
    /// Boxes for corner snapping while dragging design parts: union of the selected parts and
    /// the boxes of the other parts.
    snap_moved: Option<([f64; 3], [f64; 3])>,
    snap_others: Vec<([f64; 3], [f64; 3])>,
    drag_snap: Option<crate::snap::Snap>,
    opening_built: Option<Opening>,
    /// Shift+drag selection frame: where it started (screen point) and whether Ctrl was held then.
    framing: Option<(egui::Pos2, bool)>,
    /// Axis the 3D grid was perpendicular to last frame (1 — the floor), see `grid_axis`.
    grid_axis: usize,
    /// For screenshots: look-at point and scale (mm per pixel) used instead of fitting the scene.
    pub fixed: Option<([f32; 3], f32)>,
    /// The guide line tool is on: in front, left and top views a click places a line.
    pub guiding: bool,
    /// The guide line in hand (caught on a part edge).
    pub placing: Option<Placing>,
    /// The "into opening" tool is on: in the front view a ghost of the panel follows the mouse, a click places it.
    pub fill: Option<FillGhost>,
    /// Last point in the front view under the pointer while the "into opening" tool is active, mm.
    pub fill_hover: Option<[f64; 2]>,
    /// For screenshots: draw the "into opening" ghost at this front-view point (mm) without the pointer.
    pub fill_preview: Option<[f64; 2]>,
    /// Pointer and front-view point of the "into opening" ghost drawn over the 3D image this frame.
    fill_cursor: Option<(Pos2, [f64; 2])>,
    /// Overall boxes of cabinets (lo, hi), mm: their width and height are written in the front view.
    pub dims: Vec<([f64; 3], [f64; 3])>,
    /// A guide line being dragged: its index and where it is now, mm.
    guide_drag: Option<(usize, f64)>,
}

impl Default for Viewport {
    fn default() -> Self {
        let (yaw, pitch) = Camera::AXON;
        Viewport {
            camera: Camera {
                target: [0.0; 3],
                yaw: yaw.to_radians(),
                pitch: pitch.to_radians(),
                mm_per_px: 2.0,
            },
            grid: Grid::default(),
            mode: Mode::Solid,
            furniture: Vec::new(),
            furniture_built: Vec::new(),
            gpu: None,
            scene: None,
            mesh: Mesh::default(),
            revision: None,
            selected: None,
            errors: Vec::new(),
            fitted: false,
            grid_axis: 1,
            fixed: None,
            guiding: false,
            placing: None,
            fill: None,
            fill_hover: None,
            fill_preview: None,
            fill_cursor: None,
            dims: Vec::new(),
            guide_drag: None,
            label: None,
            textures: Vec::new(),
            textures_built: Vec::new(),
            model_textures: Vec::new(),
            model_textures_built: Vec::new(),
            mode_built: None,
            dragging: None,
            clicks: None,
            resize: None,
            framing: None,
            ruler: None,
            dim_pick: false,
            constraint_dims: Vec::new(),
            guides: Vec::new(),
            opening: None,
            opening_built: None,
            selected_furniture: Vec::new(),
            floor_drag: false,
            connect_targets: Vec::new(),
            drag_box: None,
            connect_fit: None,
            snap_moved: None,
            snap_others: Vec::new(),
            drag_snap: None,
            offset_built: [0.0; 3],
        }
    }
}

/// Triangles (position, normal) of a cylinder: from `a` along unit `d` for `len`, radius `r`, 8 sides with caps.
/// It starts 0.2 mm before `a` so that a hole's mouth shows on the panel face.
fn cylinder(a: [f64; 3], d: [f64; 3], r: f64, len: f64) -> Vec<([f32; 3], [f32; 3])> {
    const N: usize = 8;
    let cross = |u: [f64; 3], v: [f64; 3]| {
        [
            u[1] * v[2] - u[2] * v[1],
            u[2] * v[0] - u[0] * v[2],
            u[0] * v[1] - u[1] * v[0],
        ]
    };
    let other = if d[0].abs() < 0.9 {
        [1.0, 0.0, 0.0]
    } else {
        [0.0, 1.0, 0.0]
    };
    let u = cross(d, other);
    let l = (u[0] * u[0] + u[1] * u[1] + u[2] * u[2]).sqrt();
    let u = u.map(|c| c / l);
    let v = cross(d, u);
    let ring = |k: usize| {
        let t = std::f64::consts::TAU * k as f64 / N as f64;
        std::array::from_fn::<f64, 3, _>(|i| u[i] * t.cos() + v[i] * t.sin())
    };
    let at = |s: f64, n: [f64; 3]| {
        std::array::from_fn::<f32, 3, _>(|i| (a[i] + d[i] * s + n[i] * r) as f32)
    };
    let f = |n: [f64; 3]| n.map(|c| c as f32);
    // The far end just short of the bottom: a through hole's cap would flicker on the opposite face.
    let (s0, s1) = (-0.2, len - 0.05);
    let mut out = Vec::with_capacity(N * 12);
    for k in 0..N {
        let (n0, n1) = (ring(k), ring(k + 1));
        let (p0, p1, q0, q1) = (at(s0, n0), at(s0, n1), at(s1, n0), at(s1, n1));
        out.extend([
            (p0, f(n0)),
            (p1, f(n1)),
            (q1, f(n1)),
            (p0, f(n0)),
            (q1, f(n1)),
            (q0, f(n0)),
        ]);
        out.extend([
            (at(s0, [0.0; 3]), f(d.map(|c| -c))),
            (p1, f(d.map(|c| -c))),
            (p0, f(d.map(|c| -c))),
        ]);
        out.extend([(at(s1, [0.0; 3]), f(d)), (q0, f(d)), (q1, f(d))]);
    }
    out
}

fn push_vertex(out: &mut Vec<u8>, pos: [f32; 3], normal: [f32; 3], rgba: [f32; 4]) {
    push_vertex_uv(out, pos, normal, rgba, [0.0; 2]);
}

fn push_vertex_uv(
    out: &mut Vec<u8>,
    pos: [f32; 3],
    normal: [f32; 3],
    rgba: [f32; 4],
    uv: [f32; 2],
) {
    for v in pos.iter().chain(&normal).chain(&rgba).chain(&uv) {
        out.extend_from_slice(&v.to_le_bytes());
    }
}

fn pipeline(
    device: &wgpu::Device,
    layout: &wgpu::PipelineLayout,
    module: &wgpu::ShaderModule,
    lines: bool,
    depth: (bool, wgpu::CompareFunction),
    blend: bool,
) -> wgpu::RenderPipeline {
    let attributes =
        wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x3, 2 => Float32x4, 3 => Float32x2];
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("cabinetcraft 3d"),
        layout: Some(layout),
        vertex: wgpu::VertexState {
            module,
            entry_point: Some(if lines { "vs_line" } else { "vs_tri" }),
            compilation_options: Default::default(),
            buffers: &[Some(wgpu::VertexBufferLayout {
                array_stride: STRIDE,
                step_mode: wgpu::VertexStepMode::Vertex,
                attributes: &attributes,
            })],
        },
        primitive: wgpu::PrimitiveState {
            topology: if lines {
                wgpu::PrimitiveTopology::LineList
            } else {
                wgpu::PrimitiveTopology::TriangleList
            },
            ..Default::default()
        },
        depth_stencil: Some(wgpu::DepthStencilState {
            format: DEPTH,
            depth_write_enabled: Some(depth.0),
            depth_compare: Some(depth.1),
            stencil: Default::default(),
            bias: Default::default(),
        }),
        multisample: wgpu::MultisampleState {
            count: SAMPLES,
            ..Default::default()
        },
        fragment: Some(wgpu::FragmentState {
            module,
            entry_point: Some("fs"),
            compilation_options: Default::default(),
            targets: &[Some(wgpu::ColorTargetState {
                format: COLOR,
                blend: blend.then_some(wgpu::BlendState::ALPHA_BLENDING),
                write_mask: wgpu::ColorWrites::ALL,
            })],
        }),
        multiview_mask: None,
        cache: None,
    })
}

/// Infinite grid pipeline: its own shader and its own 128 bytes of parameters.
fn grid_pipeline(device: &wgpu::Device) -> (wgpu::RenderPipeline, wgpu::Buffer, wgpu::BindGroup) {
    let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("grid"),
        source: wgpu::ShaderSource::Wgsl(GRID_SHADER.into()),
    });
    let buffer = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("grid"),
        size: 128,
        usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("grid"),
        entries: &[wgpu::BindGroupLayoutEntry {
            binding: 0,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Uniform,
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        }],
    });
    let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("grid"),
        layout: &layout,
        entries: &[wgpu::BindGroupEntry {
            binding: 0,
            resource: buffer.as_entire_binding(),
        }],
    });
    let pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("grid"),
        bind_group_layouts: &[Some(&layout)],
        immediate_size: 0,
    });
    let pipe = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("grid"),
        layout: Some(&pl),
        vertex: wgpu::VertexState {
            module: &module,
            entry_point: Some("vs"),
            compilation_options: Default::default(),
            buffers: &[],
        },
        primitive: wgpu::PrimitiveState::default(),
        depth_stencil: Some(wgpu::DepthStencilState {
            format: DEPTH,
            depth_write_enabled: Some(true),
            depth_compare: Some(wgpu::CompareFunction::LessEqual),
            stencil: Default::default(),
            bias: Default::default(),
        }),
        multisample: wgpu::MultisampleState {
            count: SAMPLES,
            ..Default::default()
        },
        fragment: Some(wgpu::FragmentState {
            module: &module,
            entry_point: Some("fs"),
            compilation_options: Default::default(),
            targets: &[Some(wgpu::ColorTargetState {
                format: COLOR,
                blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                write_mask: wgpu::ColorWrites::ALL,
            })],
        }),
        multiview_mask: None,
        cache: None,
    });
    (pipe, buffer, bind)
}

impl Gpu {
    fn new(device: &wgpu::Device, queue: &wgpu::Queue) -> Gpu {
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("cabinetcraft 3d"),
            source: wgpu::ShaderSource::Wgsl(SHADER.into()),
        });
        let uniforms = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("uniforms"),
            size: 96,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let bind_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("uniforms"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });
        let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("uniforms"),
            layout: &bind_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: uniforms.as_entire_binding(),
            }],
        });
        let tex_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("texture"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("texture"),
            address_mode_u: wgpu::AddressMode::Repeat,
            address_mode_v: wgpu::AddressMode::Repeat,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let white = upload(
            device,
            queue,
            &tex_layout,
            &sampler,
            1,
            1,
            &[255, 255, 255, 255],
        );
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("3d"),
            bind_group_layouts: &[Some(&bind_layout), Some(&tex_layout)],
            immediate_size: 0,
        });
        use wgpu::CompareFunction::{Always, Greater, LessEqual};
        let (grid_pipe, grid_uniforms, grid_bind) = grid_pipeline(device);
        Gpu {
            grid_pipe,
            grid_uniforms,
            grid_bind,
            solid: pipeline(device, &layout, &module, false, (true, LessEqual), false),
            glass: pipeline(device, &layout, &module, false, (false, Always), true),
            lines_visible: pipeline(device, &layout, &module, true, (false, LessEqual), true),
            lines_hidden: pipeline(device, &layout, &module, true, (false, Greater), true),
            lines_all: pipeline(device, &layout, &module, true, (false, Always), true),
            uniforms,
            bind,
            target: None,
            tex_layout,
            sampler,
            white,
            images: Vec::new(),
        }
    }

    /// An already loaded image (otherwise white).
    fn image_ref(&self, path: &str) -> &wgpu::BindGroup {
        self.images
            .iter()
            .find(|(p, _)| p == path)
            .and_then(|(_, b)| b.as_ref())
            .unwrap_or(&self.white)
    }

    /// Image bind group by path (read once; unreadable — white).
    fn image(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        path: &str,
    ) -> &wgpu::BindGroup {
        if !self.images.iter().any(|(p, _)| p == path) {
            let bg = image::open(path)
                .or_else(|_| image::open(cabinetcraft_core::assets::resolve(path, None)))
                .ok()
                .map(|img| {
                    let rgba = img.to_rgba8();
                    upload(
                        device,
                        queue,
                        &self.tex_layout,
                        &self.sampler,
                        rgba.width(),
                        rgba.height(),
                        rgba.as_raw(),
                    )
                });
            self.images.push((path.to_string(), bg));
        }
        let i = self
            .images
            .iter()
            .position(|(p, _)| p == path)
            .expect("added above");
        self.images[i].1.as_ref().unwrap_or(&self.white)
    }

    /// Image bind group from encoded component texture bytes (read once; unreadable — white).
    fn image_bytes(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        key: &str,
        bytes: &[u8],
    ) -> &wgpu::BindGroup {
        if !self.images.iter().any(|(p, _)| p == key) {
            let bg = image::load_from_memory(bytes).ok().map(|img| {
                let rgba = img.to_rgba8();
                upload(
                    device,
                    queue,
                    &self.tex_layout,
                    &self.sampler,
                    rgba.width(),
                    rgba.height(),
                    rgba.as_raw(),
                )
            });
            self.images.push((key.to_string(), bg));
        }
        let i = self
            .images
            .iter()
            .position(|(p, _)| p == key)
            .expect("added above");
        self.images[i].1.as_ref().unwrap_or(&self.white)
    }

    /// Textures sized to the window; on resize — new ones, under the same egui texture id.
    fn ensure_target(&mut self, rs: &egui_wgpu::RenderState, size: [u32; 2]) {
        // A window larger than the device limit (a 6K screen at 200 %) must not panic: the view renders
        // smaller and egui scales it to the area.
        let max = rs.device.limits().max_texture_dimension_2d;
        let size = [size[0].clamp(1, max), size[1].clamp(1, max)];
        if self.target.as_ref().is_none_or(|t| t.size != size) {
            let tex = |samples: u32, format: wgpu::TextureFormat, usage: wgpu::TextureUsages| {
                rs.device
                    .create_texture(&wgpu::TextureDescriptor {
                        label: Some("3d"),
                        size: wgpu::Extent3d {
                            width: size[0],
                            height: size[1],
                            depth_or_array_layers: 1,
                        },
                        mip_level_count: 1,
                        sample_count: samples,
                        dimension: wgpu::TextureDimension::D2,
                        format,
                        usage,
                        view_formats: &[],
                    })
                    .create_view(&Default::default())
            };
            let msaa = tex(SAMPLES, COLOR, wgpu::TextureUsages::RENDER_ATTACHMENT);
            let resolve = tex(
                1,
                COLOR,
                wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            );
            let depth = tex(SAMPLES, DEPTH, wgpu::TextureUsages::RENDER_ATTACHMENT);
            let mut renderer = rs.renderer.write();
            let id = match self.target.take() {
                Some(old) => {
                    renderer.update_egui_texture_from_wgpu_texture(
                        &rs.device,
                        &resolve,
                        wgpu::FilterMode::Linear,
                        old.id,
                    );
                    old.id
                }
                None => {
                    renderer.register_native_texture(&rs.device, &resolve, wgpu::FilterMode::Linear)
                }
            };
            self.target = Some(Target {
                size,
                msaa,
                resolve,
                depth,
                id,
            });
        }
    }
}

/// RGBA image → GPU texture and its bind group.
fn upload(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    layout: &wgpu::BindGroupLayout,
    sampler: &wgpu::Sampler,
    w: u32,
    h: u32,
    rgba: &[u8],
) -> wgpu::BindGroup {
    let size = wgpu::Extent3d {
        width: w,
        height: h,
        depth_or_array_layers: 1,
    };
    let tex = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("material"),
        size,
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        // No sRGB conversion: scene colors are already sRGB (like part colors), otherwise the decor gets darker
        // and more saturated (light yellow turns orange).
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    queue.write_texture(
        wgpu::TexelCopyTextureInfo {
            texture: &tex,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        rgba,
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(4 * w),
            rows_per_image: Some(h),
        },
        size,
    );
    let view = tex.create_view(&Default::default());
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("material"),
        layout,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(&view),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::Sampler(sampler),
            },
        ],
    })
}

impl Scene {
    /// `look` — how to color: "Textured" — the part's material image (index, tile mm), "Wireframe" — edges in part color.
    #[allow(clippy::too_many_arguments)]
    fn new(
        device: &wgpu::Device,
        parts: &[Part],
        m: &Mesh,
        selected: &[usize],
        furniture: &[FurnView],
        look: Look,
        offset: [f32; 3],
        opening: Option<&Opening>,
    ) -> Scene {
        let wire = look.wire;
        let panel_texture_count = look.panels.len();
        let textures = if look.panel_textures {
            Some(look.panels)
        } else {
            None
        };
        // While the selection is being dragged it is drawn shifted by `offset`; open doors turn, drawers slide out.
        let motion = |part: usize| {
            opening.and_then(|o| {
                o.motions.get(part).copied().flatten().map(|m| {
                    use cabinetcraft_core::design::motion::Motion;
                    let f = match m {
                        Motion::Swing { .. } => o.f_doors.unwrap_or(o.f),
                        Motion::Slide { .. } => o.f_drawers.unwrap_or(o.f),
                    };
                    (m, f64::from(f))
                })
            })
        };
        let moved = |part: usize, p: [f32; 3]| {
            let p = if selected.contains(&part) {
                std::array::from_fn(|k| p[k] + offset[k])
            } else {
                p
            };
            match motion(part) {
                Some((m, f)) => cabinetcraft_core::design::motion::moved(m, f, p.map(f64::from))
                    .map(|v| v as f32),
                None => p,
            }
        };
        let turned = |part: usize, n: [f32; 3]| match motion(part) {
            Some((m, f)) => {
                cabinetcraft_core::design::motion::turned(m, f, n.map(f64::from)).map(|v| v as f32)
            }
            None => n,
        };
        let clash = |part: usize| {
            opening.is_some_and(|o| {
                let open = o.f_doors.unwrap_or(o.f).max(o.f_drawers.unwrap_or(o.f));
                open > 0.5 && o.clash.get(part).copied().unwrap_or(false)
            })
        };
        let mut tris = Vec::with_capacity(m.vertices.len() * STRIDE as usize);
        let (mut lo, mut hi) = ([f32::MAX; 3], [f32::MIN; 3]);
        let tex_of = |part: usize| {
            textures.and_then(|t| {
                t.iter()
                    .position(|(mat, _, _)| *mat == parts[part].panel.material)
            })
        };
        for v in &m.vertices {
            let part = v.part as usize;
            let tex = tex_of(part);
            let c = if clash(part) {
                [0.9, 0.2, 0.2]
            } else if selected.contains(&part) {
                SELECTED
            } else if tex.is_some() {
                [1.0, 1.0, 1.0]
            } else {
                color(m.kinds[part])
            };
            // Grain runs along the tile length: for a vertical texture — along contour Y.
            let uv = match (tex, textures) {
                (Some(i), Some(t)) => {
                    let tile = t[i].2;
                    let vertical =
                        parts[part].panel.texture == cabinetcraft_core::panel::Texture::Vertical;
                    let (a, b) = if vertical {
                        (v.uv[1], v.uv[0])
                    } else {
                        (v.uv[0], v.uv[1])
                    };
                    [a / tile[0] as f32, b / tile[1] as f32]
                }
                _ => [0.0; 2],
            };
            push_vertex_uv(
                &mut tris,
                moved(part, v.pos),
                turned(part, v.normal),
                [c[0], c[1], c[2], 1.0],
                uv,
            );
            for k in 0..3 {
                lo[k] = lo[k].min(v.pos[k]);
                hi[k] = hi[k].max(v.pos[k]);
            }
        }
        // Bounds including fittings — up to the project axes, their length derived from the bounds.
        for f in furniture {
            for p in f.mesh.iter().flatten() {
                let w = f.frame.apply(p.map(f64::from));
                for k in 0..3 {
                    lo[k] = lo[k].min(w[k] as f32);
                    hi[k] = hi[k].max(w[k] as f32);
                }
            }
        }
        if lo[0] > hi[0] {
            (lo, hi) = ([0.0; 3], [1000.0; 3]);
        }
        let mut lines = Vec::new();
        // Dark edges over faces; in "Wireframe" there are no faces and the background is dark — edges in part color.
        let edge_of = |part: usize| match (wire, selected.contains(&part)) {
            (false, _) => [0.15, 0.15, 0.15, 1.0],
            (true, true) => [SELECTED[0], SELECTED[1], SELECTED[2], 1.0],
            (true, false) => {
                let c = color(m.kinds[part]);
                [c[0], c[1], c[2], 1.0]
            }
        };
        for (a, b, part) in &m.lines {
            let edge = edge_of(*part as usize);
            push_vertex(&mut lines, moved(*part as usize, *a), [0.0; 3], edge);
            push_vertex(&mut lines, moved(*part as usize, *b), [0.0; 3], edge);
        }
        let line_count = m.lines.len() as u32 * 2;
        // Project axes at the origin: X — red, Y — green, Z — blue.
        let len = (0..3).map(|k| hi[k] - lo[k]).fold(0.0, f32::max) * 0.15;
        let axes = [
            ([len, 0.0, 0.0], [0.85, 0.1, 0.1, 1.0]),
            ([0.0, len, 0.0], [0.1, 0.6, 0.1, 1.0]),
            ([0.0, 0.0, len], [0.1, 0.25, 0.9, 1.0]),
        ];
        for (end, c) in axes {
            push_vertex(&mut lines, [0.0; 3], [0.0; 3], c);
            push_vertex(&mut lines, end, [0.0; 3], c);
        }
        // Each part's axes (for x-ray): from its coordinate origin, 60 mm.
        let mut part_axes = 0;
        for p in parts {
            let Some(f) = p.panel.frame else { continue };
            let o = f.origin.map(|v| v as f32);
            for (dir, c) in [
                (f.x, [0.85, 0.1, 0.1, 1.0]),
                (f.y, [0.1, 0.6, 0.1, 1.0]),
                (f.z, [0.1, 0.25, 0.9, 1.0]),
            ] {
                push_vertex(&mut lines, o, [0.0; 3], c);
                push_vertex(
                    &mut lines,
                    std::array::from_fn(|k| o[k] + dir[k] as f32 * 60.0),
                    [0.0; 3],
                    c,
                );
                part_axes += 2;
            }
        }
        let mut boxes = 0;
        // Fittings without a mesh — a box by bounds (selected — orange).
        for FurnView {
            frame: fr,
            lo,
            hi,
            selected: sel,
            ..
        } in furniture.iter().filter(|f| f.mesh.is_empty())
        {
            let c = if *sel {
                [1.0, 0.55, 0.1, 1.0]
            } else {
                [0.15, 0.35, 0.85, 1.0]
            };
            let corner = |i: usize| {
                fr.apply(std::array::from_fn(|k| {
                    if i >> k & 1 == 0 { lo[k] } else { hi[k] }
                }))
                .map(|v| v as f32)
            };
            for (a, b) in [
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
            ] {
                push_vertex(&mut lines, corner(a), [0.0; 3], c);
                push_vertex(&mut lines, corner(b), [0.0; 3], c);
                boxes += 2;
            }
        }
        // Triangles — in batches per image.
        let mut order: Vec<usize> = (0..m.indices.len() / 3).collect();
        order.sort_by_key(|&t| {
            tex_of(m.vertices[m.indices[3 * t] as usize].part as usize).map_or(0, |i| i + 1)
        });
        let mut batches: Vec<(Option<usize>, std::ops::Range<u32>)> = Vec::new();
        let mut sorted = Vec::with_capacity(m.indices.len());
        for t in order {
            let key = tex_of(m.vertices[m.indices[3 * t] as usize].part as usize);
            let at = sorted.len() as u32;
            match batches.last_mut() {
                Some((k, r)) if *k == key => r.end = at + 3,
                _ => batches.push((key, at..at + 3)),
            }
            sorted.extend_from_slice(&m.indices[3 * t..3 * t + 3]);
        }
        // Fittings and components: material-aware primitives with their embedded textures, or
        // the neutral hardware mesh for legacy .fr3d fittings. Triangles are appended in batches
        // keyed by image index (panel textures first, then model textures).
        fn push_batch(
            batches: &mut Vec<(Option<usize>, std::ops::Range<u32>)>,
            key: Option<usize>,
            start: u32,
            end: u32,
        ) {
            if end <= start {
                return;
            }
            match batches.last_mut() {
                Some((last, range)) if *last == key && range.end == start => range.end = end,
                _ => batches.push((key, start..end)),
            }
        }
        let mut furn_tris = Vec::new();
        let mut next = m.vertices.len() as u32;
        for f in furniture.iter().filter(|f| !f.mesh.is_empty()) {
            if let Some(model) = &f.model {
                for primitive in &model.primitives {
                    if primitive.indices.len() < 3 {
                        continue;
                    }
                    let material = primitive
                        .material
                        .and_then(|index| model.materials.get(index));
                    let (texture, color) = if f.selected {
                        (None, [SELECTED[0], SELECTED[1], SELECTED[2], 1.0])
                    } else if let Some(material) = material {
                        let texture = material.base_color_texture.and_then(|index| {
                            let key = format!("{}\u{0}{index}", f.source);
                            look.models
                                .iter()
                                .position(|slot| slot.key == key)
                                .map(|position| panel_texture_count + position)
                        });
                        if texture.is_some() {
                            (texture, [1.0, 1.0, 1.0, 1.0])
                        } else {
                            let c = material.solid_color;
                            (
                                None,
                                [
                                    f32::from(c[0]) / 255.0,
                                    f32::from(c[1]) / 255.0,
                                    f32::from(c[2]) / 255.0,
                                    1.0,
                                ],
                            )
                        }
                    } else {
                        (None, [0.62, 0.64, 0.68, 1.0])
                    };
                    let batch_start = sorted.len() as u32;
                    for tri in primitive.indices.as_chunks::<3>().0 {
                        let mut world = [[0.0f32; 3]; 3];
                        let mut world_normals = [[0.0f32; 3]; 3];
                        let mut valid = true;
                        for corner in 0..3 {
                            let Some(&index) = tri.get(corner) else {
                                valid = false;
                                break;
                            };
                            let Some(position) = primitive.positions.get(index as usize) else {
                                valid = false;
                                break;
                            };
                            let w = f.frame.apply(position.map(f64::from));
                            world[corner] = [w[0] as f32, w[1] as f32, w[2] as f32];
                            let normal = primitive
                                .normals
                                .get(index as usize)
                                .copied()
                                .unwrap_or([0.0, 1.0, 0.0]);
                            let n = f.frame.dir(normal.map(f64::from));
                            let len = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt().max(1e-12);
                            world_normals[corner] = [
                                (n[0] / len) as f32,
                                (n[1] / len) as f32,
                                (n[2] / len) as f32,
                            ];
                        }
                        if !valid {
                            continue;
                        }
                        for corner in 0..3 {
                            let index = tri[corner] as usize;
                            let uv = primitive.uvs.get(index).copied().unwrap_or([0.0, 0.0]);
                            push_vertex_uv(
                                &mut tris,
                                world[corner],
                                world_normals[corner],
                                color,
                                uv,
                            );
                            sorted.push(next);
                            next += 1;
                            for k in 0..3 {
                                lo[k] = lo[k].min(world[corner][k]);
                                hi[k] = hi[k].max(world[corner][k]);
                            }
                        }
                        furn_tris.push((world, f.id));
                    }
                    let batch_end = sorted.len() as u32;
                    push_batch(&mut batches, texture, batch_start, batch_end);
                }
            } else {
                let c = if f.selected {
                    [SELECTED[0], SELECTED[1], SELECTED[2], 1.0]
                } else {
                    [0.62, 0.64, 0.68, 1.0]
                };
                let batch_start = sorted.len() as u32;
                for t in f.mesh.iter() {
                    let w: cabinetcraft_core::panel::Tri =
                        t.map(|p| f.frame.apply(p.map(f64::from)).map(|v| v as f32));
                    let (a, b) = (
                        std::array::from_fn::<f32, 3, _>(|k| w[1][k] - w[0][k]),
                        std::array::from_fn::<f32, 3, _>(|k| w[2][k] - w[0][k]),
                    );
                    let n = [
                        a[1] * b[2] - a[2] * b[1],
                        a[2] * b[0] - a[0] * b[2],
                        a[0] * b[1] - a[1] * b[0],
                    ];
                    let l = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt().max(1e-12);
                    for p in w {
                        push_vertex_uv(&mut tris, p, n.map(|v| v / l), c, [0.0; 2]);
                        sorted.push(next);
                        next += 1;
                        for k in 0..3 {
                            lo[k] = lo[k].min(p[k]);
                            hi[k] = hi[k].max(p[k]);
                        }
                    }
                    furn_tris.push((w, f.id));
                }
                let batch_end = sorted.len() as u32;
                push_batch(&mut batches, None, batch_start, batch_end);
            }
        }
        // Holes: red cylinders of their diameter and depth (a confirmat — ⌀8 through the side and ⌀5 into the edge);
        // only on parts that are shown, moving with them.
        let mut shown = vec![false; parts.len()];
        for v in &m.vertices {
            shown[v.part as usize] = true;
        }
        let holes_start = sorted.len() as u32;
        for (i, p) in parts.iter().enumerate().filter(|(i, _)| shown[*i]) {
            let Some(f) = p.panel.frame else { continue };
            for h in &p.panel.holes {
                for (pos, n) in cylinder(f.apply(h.pos), f.dir(h.dir), h.diameter / 2.0, h.depth) {
                    push_vertex_uv(
                        &mut tris,
                        moved(i, pos),
                        turned(i, n),
                        [0.85, 0.05, 0.05, 1.0],
                        [0.0; 2],
                    );
                    sorted.push(next);
                    next += 1;
                }
            }
        }
        let holes_end = sorted.len() as u32;
        push_batch(&mut batches, None, holes_start, holes_end);
        let index_bytes: Vec<u8> = sorted.iter().flat_map(|i| i.to_le_bytes()).collect();
        let buf = |data: &[u8], usage| {
            // wgpu doesn't create an empty buffer — put at least 4 bytes.
            let data = if data.is_empty() { &[0u8; 4][..] } else { data };
            device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("3d"),
                contents: data,
                usage,
            })
        };
        Scene {
            tris: buf(&tris, wgpu::BufferUsages::VERTEX),
            indices: buf(&index_bytes, wgpu::BufferUsages::INDEX),
            index_count: sorted.len() as u32,
            batches,
            lines: buf(&lines, wgpu::BufferUsages::VERTEX),
            line_count,
            axes_count: 6,
            part_axes_count: part_axes,
            boxes_count: boxes,
            furniture: furn_tris,
            lo,
            hi,
        }
    }
}

/// Deduplicated embedded component textures in furniture order, keyed by source path and index.
fn furniture_texture_slots(furniture: &[FurnView]) -> Vec<ModelTextureSlot> {
    let mut out = Vec::new();
    for f in furniture {
        let Some(model) = &f.model else { continue };
        for (index, texture) in model.textures.iter().enumerate() {
            let key = format!("{}\u{0}{index}", f.source);
            if !out.iter().any(|slot: &ModelTextureSlot| slot.key == key) {
                out.push(ModelTextureSlot {
                    key,
                    bytes: texture.bytes.clone(),
                });
            }
        }
    }
    out
}

impl Viewport {
    /// Fit the scene into a window of `size` pixels.
    fn fit(&mut self, size: Vec2) {
        if let Some((target, mm_per_px)) = self.fixed {
            (self.camera.target, self.camera.mm_per_px) = (target, mm_per_px);
            return;
        }
        let (Some(s), Some(scale)) = (&self.scene, self.fit_scale(size)) else {
            return;
        };
        self.camera.target = std::array::from_fn(|k| (s.lo[k] + s.hi[k]) / 2.0);
        self.camera.mm_per_px = scale;
    }

    /// Scale (mm per pixel) at which the whole scene fits a window of `size` pixels.
    fn fit_scale(&self, size: Vec2) -> Option<f32> {
        let s = self.scene.as_ref()?;
        let diag = (0..3)
            .map(|k| (s.hi[k] - s.lo[k]).powi(2))
            .sum::<f32>()
            .sqrt()
            .max(100.0);
        Some(diag / size.x.min(size.y).max(50.0) * 1.1)
    }

    /// A window with a fixed view (for "4 windows"): angle in degrees, corner caption.
    pub fn with_view(yaw: f32, pitch: f32, label: &'static str) -> Viewport {
        let mut v = Viewport::default();
        (v.camera.yaw, v.camera.pitch) = (yaw.to_radians(), pitch.to_radians());
        v.label = Some(label);
        v
    }

    /// Refit the scene on the next show.
    pub fn refit(&mut self) {
        self.fitted = false;
    }

    /// Whether the window is waiting for a fit ("Show all" was pressed).
    pub fn needs_fit(&self) -> bool {
        !self.fitted
    }

    /// Camera at angles (degrees): rotation about the vertical and tilt.
    pub fn set_view(&mut self, yaw: f32, pitch: f32) {
        (self.camera.yaw, self.camera.pitch) = (yaw.to_radians(), pitch.to_radians());
    }

    /// View and mode bar above the model window — icons, as in cadcraft.
    pub fn toolbar(&mut self, ui: &mut egui::Ui) {
        use crate::icons::{Icon, button};
        const S: f32 = 26.0;
        let views = [
            (Icon::ViewFront, "Front view (1)", 0.0, 0.0),
            (Icon::ViewLeft, "Left view (2)", 90.0, 0.0),
            (Icon::ViewTop, "Top view (3)", 0.0, 89.9),
            (
                Icon::ViewIso,
                "Axonometric, 3D view (4)",
                Camera::AXON.0,
                Camera::AXON.1,
            ),
        ];
        ui.weak(crate::i18n::t("View"));
        for (icon, tip, yaw, pitch) in views {
            let on = (self.camera.yaw - f32::to_radians(yaw)).abs() < 1e-3
                && (self.camera.pitch - f32::to_radians(pitch)).abs() < 1e-3;
            if button(ui, icon, S, tip, on).clicked() {
                (self.camera.yaw, self.camera.pitch) =
                    (f32::to_radians(yaw), f32::to_radians(pitch));
            }
        }
        if button(
            ui,
            Icon::Fit,
            S,
            "Zoom to fit (5): fit the model in the window",
            false,
        )
        .clicked()
        {
            self.fitted = false;
        }
        ui.separator();
        ui.weak(crate::i18n::t("Display"));
        let icons = [
            Icon::ModeSolid,
            Icon::ModeHidden,
            Icon::ModeWire,
            Icon::ModeXRay,
            Icon::ModeTextured,
        ];
        let tips = [
            "Hidden lines removed (Alt+1): solid parts, only near edges visible",
            "Hidden thin (Alt+2): like solid plus hidden edges as light lines",
            "Wireframe (Alt+3): only part edges, see-through",
            "Transparent, X-ray (Alt+4): parts semi-transparent, each part axes shown",
            "Textured (Alt+5): materials as images (Baltlaminat by article)",
        ];
        for (((mode, _), icon), tip) in Mode::ALL.into_iter().zip(icons).zip(tips) {
            if button(ui, icon, S, tip, self.mode == mode).clicked() {
                self.mode = mode;
            }
        }
    }

    /// Offset of the dragged selection: along the project axis the mouse moves along on screen, whole mm.
    /// World axes pointing right and up on screen for an unrotated view ("Front", "Left", "Top").
    fn screen_axes(&self) -> Option<[usize; 2]> {
        let (_, r, u) = self.camera.basis();
        let axis = |v: [f32; 3]| (0..3).find(|&k| v[k].abs() > 0.999);
        Some([axis(r)?, axis(u)?])
    }

    /// Whether the view looks straight along an axis (front, left, top): guide lines are drawn and placed there.
    pub fn flat(&self) -> bool {
        self.screen_axes().is_some()
    }

    /// Whether the view looks from the front (the "into opening" tool works there).
    pub fn front(&self) -> bool {
        self.screen_axes() == Some([0, 1])
    }

    /// Screen point of a front-view point (`x`, `y` mm) in a window `rect`.
    fn front_pos(&self, rect: egui::Rect, x: f64, y: f64) -> Pos2 {
        rect.center() + self.to_screen([x, y, f64::from(self.camera.target[2])])
    }

    /// Whether the "into opening" ghost was drawn under the pointer in the last frame.
    pub fn fill_pointer_active(&self) -> bool {
        self.fill_cursor.is_some()
    }

    /// The "into opening" tool under the mouse at `m` in the front view: a ghost of what goes in, or a hint;
    /// a click gives the point in the opening.
    fn fill_ghost(
        &mut self,
        resp: &egui::Response,
        rect: egui::Rect,
        parts: &[Part],
        m: Pos2,
    ) -> Click {
        let Some(t) = self.fill.clone() else {
            return Click::None;
        };
        let at = [
            self.mm_at(rect, [0, 1], 0, m).round(),
            self.mm_at(rect, [0, 1], 1, m).round(),
        ];
        self.fill_hover = Some(at);
        self.fill_cursor = Some((m, at));
        if matches!(t.plane, "door" | "drawers") {
            return if resp.clicked() {
                Click::Fill(at)
            } else {
                Click::None
            };
        }
        let Ok(pl) =
            serde_json::from_value::<cabinetcraft_core::design::Plane>(serde_json::json!(t.plane))
        else {
            return Click::None;
        };
        let cabinet = t
            .cabinets
            .iter()
            .find(|c| {
                at[0] >= c.position[0]
                    && at[0] <= c.position[0] + c.width
                    && at[1] >= c.position[1]
                    && at[1] <= c.position[1] + c.height
            })
            .copied();
        let exact = t.exact.map(|value| fill::FillExact {
            value,
            reference: t.reference,
            unit: if t.percent {
                fill::FillUnit::Percent
            } else {
                fill::FillUnit::Mm
            },
        });
        match fill::plan_fills(
            parts,
            pl,
            at,
            t.thickness,
            t.gaps,
            exact,
            t.count,
            t.size,
            cabinet,
        ) {
            Ok(_) if resp.clicked() => Click::Fill(at),
            _ => Click::None,
        }
    }

    /// Paints the "into opening" ghost and its readout over the 3D image (drawn after the image so
    /// it is not covered by the render target).
    fn draw_fill_overlay(
        &self,
        ui: &egui::Ui,
        rect: egui::Rect,
        parts: &[Part],
        m: Pos2,
        at: [f64; 2],
    ) {
        let Some(t) = self.fill.as_ref() else {
            return;
        };
        let painter = ui.painter_at(rect);
        let ink = Color32::from_rgb(230, 140, 40);
        let boundary_ink = Color32::from_rgb(70, 165, 225);
        if matches!(t.plane, "door" | "drawers") {
            let hint = if t.plane == "door" {
                "click — a door in this opening"
            } else {
                "click — drawers in this opening"
            };
            painter.text(
                m + Vec2::new(12.0, 12.0),
                egui::Align2::LEFT_TOP,
                crate::i18n::t(hint),
                egui::FontId::proportional(12.0),
                ink,
            );
            return;
        }
        let Ok(pl) =
            serde_json::from_value::<cabinetcraft_core::design::Plane>(serde_json::json!(t.plane))
        else {
            return;
        };
        let cabinet = t
            .cabinets
            .iter()
            .find(|c| {
                at[0] >= c.position[0]
                    && at[0] <= c.position[0] + c.width
                    && at[1] >= c.position[1]
                    && at[1] <= c.position[1] + c.height
            })
            .copied();
        let exact = t.exact.map(|value| fill::FillExact {
            value,
            reference: t.reference,
            unit: if t.percent {
                fill::FillUnit::Percent
            } else {
                fill::FillUnit::Mm
            },
        });
        match fill::plan_fills(
            parts,
            pl,
            at,
            t.thickness,
            t.gaps,
            exact,
            t.count,
            t.size,
            cabinet,
        ) {
            Ok(fills) => {
                if let Some((a, b)) = fill::boundaries(parts, pl, at) {
                    for part in [a, b] {
                        let p0 = self.front_pos(rect, part.origin[0], part.origin[1]);
                        let p1 = self.front_pos(
                            rect,
                            part.origin[0] + part.size[0],
                            part.origin[1] + part.size[1],
                        );
                        painter.rect_stroke(
                            egui::Rect::from_two_pos(p0, p1),
                            0.0,
                            egui::Stroke::new(1.5, boundary_ink),
                            egui::StrokeKind::Inside,
                        );
                    }
                }
                let mut first: Option<(egui::Rect, f64, f64)> = None;
                for (idx, f) in fills.iter().enumerate() {
                    let (w, h) = match pl {
                        cabinetcraft_core::design::Plane::Horizontal => (f.size[0], t.thickness),
                        cabinetcraft_core::design::Plane::Vertical => (t.thickness, f.size[1]),
                        cabinetcraft_core::design::Plane::Front => (f.size[0], f.size[1]),
                    };
                    let r = egui::Rect::from_two_pos(
                        self.front_pos(rect, f.position[0], f.position[1]),
                        self.front_pos(rect, f.position[0] + w, f.position[1] + h),
                    );
                    if idx == 0 {
                        first = Some((r, w, h));
                    }
                    painter.rect(
                        r,
                        0.0,
                        Color32::from_rgba_unmultiplied(255, 170, 70, 170),
                        egui::Stroke::new(1.5, Color32::from_rgb(220, 110, 0)),
                        egui::StrokeKind::Inside,
                    );
                }
                let Some((r, w, h)) = first else {
                    return;
                };
                painter.text(
                    r.center_top() - Vec2::new(0.0, 4.0),
                    egui::Align2::CENTER_BOTTOM,
                    format!("{} × {}", crate::num(w), crate::num(h)),
                    egui::FontId::proportional(13.0),
                    ink,
                );
                let axis = match pl {
                    cabinetcraft_core::design::Plane::Horizontal => Some((1usize, "Y")),
                    cabinetcraft_core::design::Plane::Vertical => Some((0usize, "X")),
                    cabinetcraft_core::design::Plane::Front => None,
                };
                if let Some((axis, label)) = axis {
                    let opening = fill::opening_range(parts, pl, at).map(|(low, high)| {
                        cabinet.map_or((low, high), |c| {
                            (low - c.position[axis], high - c.position[axis])
                        })
                    });
                    let opening_text = opening.map(|(low, high)| {
                        crate::i18n::t(format!(
                            "Opening: {}–{} mm",
                            crate::num(low),
                            crate::num(high)
                        ))
                    });
                    let text = if t.count > 1 {
                        let mut parts = vec![crate::i18n::t(format!("Divisions: {}", t.count))];
                        if let Some((low, high)) = opening {
                            let gap = (high - low - f64::from(t.count) * t.thickness)
                                / (f64::from(t.count) + 1.0);
                            parts
                                .push(crate::i18n::t(format!("Equal gap: {} mm", crate::num(gap))));
                        }
                        if let Some(o) = opening_text {
                            parts.push(o);
                        }
                        parts.join(" · ")
                    } else {
                        let world = fills.first().map_or(0.0, |f| f.position[axis]);
                        let coord = cabinet.map_or(world, |c| world - c.position[axis]);
                        let mut text = match (t.exact, t.percent) {
                            (Some(value), true) => format!(
                                "{label} = {} % = {} mm",
                                crate::num(value),
                                crate::num(coord)
                            ),
                            _ => format!("{label} = {} mm", crate::num(coord)),
                        };
                        if let Some(o) = opening_text {
                            text.push_str(&format!(" · {o}"));
                        }
                        text
                    };
                    painter.text(
                        r.center_bottom() + Vec2::new(0.0, 4.0),
                        egui::Align2::CENTER_TOP,
                        text,
                        egui::FontId::proportional(12.0),
                        ink,
                    );
                } else if pl == cabinetcraft_core::design::Plane::Front {
                    let prefix = crate::i18n::t(match t.reference {
                        FillReference::Back => "From opening back",
                        _ => "From opening front",
                    });
                    let unit = if t.percent { "%" } else { "mm" };
                    let mut text =
                        format!("{prefix}: {} {unit}", crate::num(t.exact.unwrap_or(0.0)));
                    if let Some((z0, z1)) = fill::depth_range(parts, at) {
                        text.push_str(&format!(
                            " · {}",
                            crate::i18n::t(format!("Depth: {} mm", crate::num(z1 - z0)))
                        ));
                    }
                    painter.text(
                        r.center_bottom() + Vec2::new(0.0, 4.0),
                        egui::Align2::CENTER_TOP,
                        text,
                        egui::FontId::proportional(12.0),
                        ink,
                    );
                }
            }
            Err(e) => {
                painter.text(
                    m + Vec2::new(12.0, 12.0),
                    egui::Align2::LEFT_TOP,
                    e,
                    egui::FontId::proportional(12.0),
                    Color32::from_rgb(220, 60, 60),
                );
            }
        }
    }

    /// A guide line across the whole window in a flat view with screen axes `axes`.
    fn guide_line(
        &self,
        rect: egui::Rect,
        axes: [usize; 2],
        axis: usize,
        at: f64,
    ) -> [egui::Pos2; 2] {
        let mut p: [f64; 3] = std::array::from_fn(|k| f64::from(self.camera.target[k]));
        p[axis] = at;
        let s = rect.center() + self.to_screen(p);
        if axis == axes[0] {
            [
                egui::Pos2::new(s.x, rect.top()),
                egui::Pos2::new(s.x, rect.bottom()),
            ]
        } else {
            [
                egui::Pos2::new(rect.left(), s.y),
                egui::Pos2::new(rect.right(), s.y),
            ]
        }
    }

    /// Millimetres along `axis` under screen point `m` in a flat view.
    fn mm_at(&self, rect: egui::Rect, axes: [usize; 2], axis: usize, m: egui::Pos2) -> f64 {
        let (_, r, u) = self.camera.basis();
        let off = m - rect.center();
        let d = if axis == axes[0] {
            off.x * r[axis].signum()
        } else {
            -off.y * u[axis].signum()
        };
        f64::from(self.camera.target[axis]) + f64::from(d * self.camera.mm_per_px)
    }

    /// Project point on screen: offset from the window center, egui points.
    /// The mesh vertex nearest to screen point `at` (relative to the view centre), closer than `px`.
    fn snap_vertex(&self, at: Vec2, px: f32) -> Option<[f64; 3]> {
        self.snap_vertex_part(at, px).map(|(p, _)| p)
    }

    /// The mesh vertex nearest to screen point at, closer than px, with the part that owns it.
    fn snap_vertex_part(&self, at: Vec2, px: f32) -> Option<([f64; 3], usize)> {
        // The camera basis once, not per vertex: big Bazis models have hundreds of thousands of them.
        let (_, r, u) = self.camera.basis();
        let (t, k) = (self.camera.target, 1.0 / self.camera.mm_per_px);
        let screen = |p: [f32; 3]| {
            let d: [f32; 3] = std::array::from_fn(|i| p[i] - t[i]);
            Vec2::new(
                d[0] * r[0] + d[1] * r[1] + d[2] * r[2],
                -(d[0] * u[0] + d[1] * u[1] + d[2] * u[2]),
            ) * k
        };
        // With the fronts open, where the vertices are shown.
        let pos = |v: &mesh::Vertex| match &self.opening {
            Some(o) => o
                .moved(v.part as usize, v.pos.map(f64::from))
                .map(|c| c as f32),
            None => v.pos,
        };
        let best = self
            .mesh
            .vertices
            .iter()
            .map(|v| (v.part as usize, pos(v)))
            .map(|(part, p)| (part, p, (screen(p) - at).length_sq()))
            .filter(|(_, _, d)| *d < px * px)
            .min_by(|a, b| a.2.total_cmp(&b.2));
        best.map(|(part, p, _)| (p.map(f64::from), part))
    }

    fn to_screen(&self, p: [f64; 3]) -> Vec2 {
        let (_, r, u) = self.camera.basis();
        let d: [f32; 3] = std::array::from_fn(|k| p[k] as f32 - self.camera.target[k]);
        let dot = |v: [f32; 3]| (0..3).map(|k| d[k] * v[k]).sum::<f32>();
        Vec2::new(dot(r), -dot(u)) / self.camera.mm_per_px
    }

    /// Mouse offset `m` (pixels) to mm along screen axes `axes`.
    fn screen_mm(&self, axes: [usize; 2], m: Vec2) -> [f64; 2] {
        let (_, r, u) = self.camera.basis();
        let k = f64::from(self.camera.mm_per_px);
        [
            f64::from(m.x * r[axes[0]].signum()) * k,
            -f64::from(m.y * u[axes[1]].signum()) * k,
        ]
    }

    /// Collects the moved selection box and the boxes of the other visible parts, used for
    /// corner snapping while dragging parts by hand. The floor-plane instance drag keeps its
    /// own connection assistant and is left alone.
    fn prepare_snap(&mut self, parts: &[Part], selected: &[usize], skip: &impl Fn(&Part) -> bool) {
        self.snap_moved = None;
        self.snap_others.clear();
        if self.floor_drag || selected.is_empty() {
            return;
        }
        let mut lo = [f64::MAX; 3];
        let mut hi = [f64::MIN; 3];
        for &i in selected {
            let Some(p) = parts.get(i) else { continue };
            for k in 0..3 {
                lo[k] = lo[k].min(p.origin[k]);
                hi[k] = hi[k].max(p.origin[k] + p.size[k]);
            }
        }
        if lo[0] == f64::MAX {
            return;
        }
        for (i, p) in parts.iter().enumerate() {
            if selected.contains(&i) || skip(p) {
                continue;
            }
            let plo = p.origin;
            let phi = [
                p.origin[0] + p.size[0],
                p.origin[1] + p.size[1],
                p.origin[2] + p.size[2],
            ];
            self.snap_others.push((plo, phi));
        }
        self.snap_moved = Some((lo, hi));
    }

    fn drag_offset(&mut self) -> [f64; 3] {
        self.connect_fit = None;
        self.drag_snap = None;
        let Some(d) = self.dragging else {
            return [0.0; 3];
        };
        let (_, r, u) = self.camera.basis();
        // Screen direction of axis k per 1 mm (pixels, y down).
        let screen = |k: usize| Vec2::new(r[k], -u[k]) / self.camera.mm_per_px;
        let best = (0..3)
            .filter(|&k| screen(k).length() > 0.25 / self.camera.mm_per_px)
            .max_by(|&a, &b| {
                let c = |k: usize| (d.dot(screen(k)) / screen(k).length()).abs();
                c(a).total_cmp(&c(b))
            });
        let mut out = [0.0; 3];
        if self.floor_drag {
            // Solve d = a·screen(X) + b·screen(Z): both floor axes under the mouse.
            let (sx, sz) = (screen(0), screen(2));
            let det = f64::from(sx.x * sz.y - sx.y * sz.x);
            if det.abs() > 1e-6 {
                let (dx, dy) = (f64::from(d.x), f64::from(d.y));
                out[0] = ((dx * f64::from(sz.y) - dy * f64::from(sz.x)) / det).round();
                out[2] = ((f64::from(sx.x) * dy - f64::from(sx.y) * dx) / det).round();
                return self.snap_contact(out);
            }
        }
        if let Some(k) = best {
            let s = screen(k);
            out[k] = f64::from(d.dot(s) / s.length_sq()).round();
            if out[k] != 0.0
                && let Some((lo, hi)) = self.snap_moved
            {
                let reach = 8.0 * f64::from(self.camera.mm_per_px);
                if let Some(snap) = crate::snap::snap_axis(lo, hi, out, k, &self.snap_others, reach)
                {
                    out[k] += snap.delta;
                    self.drag_snap = Some(snap);
                }
            }
        }
        self.snap_contact(out)
    }

    /// Applies the connection assistant to a floor-plane offset: the moved box is snapped to the
    /// nearest side of another instance and the correction is added to the offset.
    fn snap_contact(&mut self, mut out: [f64; 3]) -> [f64; 3] {
        if !self.floor_drag {
            return out;
        }
        let Some((lo, hi)) = self.drag_box else {
            return out;
        };
        let moved_lo: [f64; 3] = std::array::from_fn(|k| lo[k] + out[k]);
        let moved_hi: [f64; 3] = std::array::from_fn(|k| hi[k] + out[k]);
        if let Some(fit) = connect::snap(moved_lo, moved_hi, &self.connect_targets, 80.0) {
            out[0] += fit.dx;
            out[2] += fit.dz;
            self.connect_fit = Some(fit);
        }
        out
    }

    /// True when the last drag frame found a connection: the move must land without the grid.
    pub fn connected(&self) -> bool {
        self.connect_fit.is_some()
    }

    /// Things under a screen point (offset from the window center in egui points), nearest first: parts (`Ok`) and fittings (`Err` — object number).
    fn pick_all(&self, off: Vec2) -> Vec<Result<usize, u32>> {
        let Some(s) = self.scene.as_ref() else {
            return Vec::new();
        };
        let depth = (0..3).map(|k| (s.hi[k] - s.lo[k]).abs()).sum::<f32>() * 4.0 + 1000.0;
        let (o, d) = self.camera.ray(off, depth);
        let m = &self.mesh;
        let parts = m.indices.as_chunks::<3>().0.iter().filter_map(|t| {
            let tri = [0, 1, 2].map(|i| m.vertices[t[i] as usize].pos);
            Some((
                hit(o, d, &tri)?,
                Ok(m.vertices[t[0] as usize].part as usize),
            ))
        });
        let furniture = s
            .furniture
            .iter()
            .filter_map(|(tri, id)| Some((hit(o, d, tri)?, Err(*id))));
        let mut hits: Vec<_> = parts.chain(furniture).collect();
        hits.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut out = Vec::new();
        for (_, h) in hits {
            if !out.contains(&h) {
                out.push(h);
            }
        }
        out
    }

    /// Nearest thing under a screen point.
    fn pick(&self, off: Vec2) -> Option<Result<usize, u32>> {
        self.pick_all(off).first().copied()
    }

    /// Model window. `revision` changes when parts change — then the mesh is rebuilt.
    /// Returns the click (on a part, on empty space, right button) and the window response — the menu attaches to it.
    pub fn show(
        &mut self,
        ui: &mut egui::Ui,
        frame: &eframe::Frame,
        parts: &[Part],
        revision: u64,
        selected: &[usize],
        skip: impl Fn(&Part) -> bool,
    ) -> (Click, Option<egui::Response>) {
        let Some(rs) = frame.wgpu_render_state() else {
            ui.label(crate::i18n::t(
                "3D is unavailable: the window started without a GPU (wgpu).",
            ));
            return (Click::None, None);
        };
        if self.gpu.is_none() {
            self.gpu = Some(Gpu::new(&rs.device, &rs.queue));
        }
        if self.revision != Some(revision) {
            self.mesh = mesh::build(parts, &skip);
            self.errors = self
                .mesh
                .errors
                .iter()
                .map(|(i, e)| (parts[*i].panel.name.clone(), e.clone()))
                .collect();
            if self.revision.is_none() {
                self.fitted = false;
            }
            self.revision = Some(revision);
            self.selected = None;
        }
        let textured = self.mode == Mode::Textured;
        let model_textures = furniture_texture_slots(&self.furniture);
        self.prepare_snap(parts, selected, &skip);
        let offset = self.drag_offset().map(|v| v as f32);
        if self.offset_built != offset
            || self.selected.as_deref() != Some(selected)
            || self.furniture_built != self.furniture
            || self.textures_built != self.textures
            || self.model_textures_built != model_textures
            || self.mode_built != Some(self.mode)
            || self.opening_built != self.opening
        {
            let look = Look {
                panels: &self.textures,
                models: &model_textures,
                panel_textures: textured,
                wire: self.mode == Mode::Wire,
            };
            self.scene = Some(Scene::new(
                &rs.device,
                parts,
                &self.mesh,
                selected,
                &self.furniture,
                look,
                offset,
                self.opening.as_ref(),
            ));
            self.offset_built = offset;
            self.opening_built = self.opening.clone();
            self.selected = Some(selected.to_vec());
            self.furniture_built = self.furniture.clone();
            self.textures_built = self.textures.clone();
            self.model_textures_built = model_textures.clone();
            self.mode_built = Some(self.mode);
        }
        self.model_textures = model_textures;

        let (rect, resp) =
            ui.allocate_exact_size(ui.available_size(), egui::Sense::click_and_drag());
        // This frame's mouse movement goes in first: the size handles drawn below then move together with the part.
        if let Some(d) = &mut self.dragging
            && resp.dragged_by(egui::PointerButton::Primary)
        {
            *d += resp.drag_delta();
        }
        if !self.fitted {
            self.fit(rect.size());
            self.fitted = true;
        }
        // LMB — rotate, RMB — pan, wheel — zoom about the point under the cursor.
        let mut click = Click::None;
        self.fill_cursor = None;
        if !self.guiding {
            self.guide_drag = None;
        }
        // The guide line tool in a flat view: the mouse places and drags lines instead of selecting and rotating.
        let guide_axes = if self.guiding {
            self.screen_axes()
        } else {
            None
        };
        // The "into opening" tool works in the front view; there the mouse belongs to it.
        let front = self.screen_axes() == Some([0, 1]);
        let filling = self.fill.is_some() && front;
        if self.fill.is_none() {
            self.fill_hover = None;
        }
        let busy = guide_axes.is_some() || filling;
        if let Some(axes) = guide_axes {
            let tol = 10.0 * f64::from(self.camera.mm_per_px);
            // Snapped to part edges and the other guide lines closer than 10 px, whole mm.
            let snap_line = |axis: usize, v: f64, other: Option<usize>| -> f64 {
                let edges = parts
                    .iter()
                    .filter(|p| !skip(p))
                    .flat_map(|p| [p.origin[axis], p.origin[axis] + p.size[axis]]);
                let lines = self
                    .guides
                    .iter()
                    .enumerate()
                    .filter(|(j, g)| Some(*j) != other && g.axis == axis && !g.hidden)
                    .map(|(_, g)| g.at);
                edges
                    .chain(lines)
                    .map(|e| e - v)
                    .filter(|d| d.abs() < tol)
                    .min_by(|a, b| a.abs().total_cmp(&b.abs()))
                    .map_or(v.round(), |b| v + b)
            };
            if resp.drag_started_by(egui::PointerButton::Primary)
                && self.placing.is_none()
                && let Some(o) = ui.input(|i| i.pointer.press_origin())
                && let Some((i, g)) = self
                    .guides
                    .iter()
                    .enumerate()
                    .filter(|(_, g)| axes.contains(&g.axis) && !g.hidden)
                    .find(|(_, g)| {
                        let l = self.guide_line(rect, axes, g.axis, g.at);
                        if g.axis == axes[0] {
                            (l[0].x - o.x).abs() < 4.0
                        } else {
                            (l[0].y - o.y).abs() < 4.0
                        }
                    })
            {
                self.guide_drag = Some((i, g.at));
            }
            let label =
                |at: f64, axis: usize| format!("{} {}", ["X", "Y", "Z"][axis], crate::num(at));
            if let Some((i, _)) = self.guide_drag {
                match self.guides.get(i).copied() {
                    Some(g) => {
                        let at = ui
                            .input(|inp| inp.pointer.interact_pos())
                            .map_or(g.at, |m| {
                                snap_line(g.axis, self.mm_at(rect, axes, g.axis, m), Some(i))
                            });
                        ui.painter().text(
                            rect.left_top() + Vec2::new(8.0, 28.0),
                            egui::Align2::LEFT_TOP,
                            label(at, g.axis),
                            egui::FontId::proportional(14.0),
                            GUIDE,
                        );
                        self.guide_drag = Some((i, at));
                        if !resp.dragged() {
                            self.guide_drag = None;
                            if at != g.at {
                                click = Click::GuideSet(i, at);
                            }
                        }
                    }
                    None => self.guide_drag = None,
                }
            } else {
                let at = |a: f64, b: f64| {
                    let mut q: [f64; 3] = std::array::from_fn(|k| f64::from(self.camera.target[k]));
                    (q[axes[0]], q[axes[1]]) = (a, b);
                    rect.center() + self.to_screen(q)
                };
                let edges = || {
                    parts
                        .iter()
                        .filter(|p| !skip(p))
                        .flat_map(|p| {
                            rect_edges(
                                axes,
                                [p.origin[axes[0]], p.origin[axes[1]]],
                                [
                                    p.origin[axes[0]] + p.size[axes[0]],
                                    p.origin[axes[1]] + p.size[axes[1]],
                                ],
                                at,
                            )
                        })
                        .collect()
                };
                let c = place_guide(
                    ui,
                    &resp,
                    rect,
                    axes,
                    self.placing.as_ref(),
                    edges,
                    |axis, m| self.mm_at(rect, axes, axis, m),
                    |axis, v| self.guide_line(rect, axes, axis, v),
                    |axis, v| snap_line(axis, v, None),
                );
                if c != Click::None {
                    click = c;
                }
            }
        }
        // The ruler: the part vertex nearest to the cursor (closer than 10 px) is the point.
        let snap = self
            .ruler
            .as_ref()
            .and_then(|_| {
                ui.input(|i| i.pointer.hover_pos())
                    .filter(|p| rect.contains(*p))
            })
            .and_then(|h| self.snap_vertex(h - rect.center(), 10.0));
        let dim_snap = if self.dim_pick {
            ui.input(|i| i.pointer.hover_pos())
                .filter(|p| rect.contains(*p))
                .and_then(|h| self.snap_vertex_part(h - rect.center(), 12.0))
        } else {
            None
        };
        if filling && let Some(at) = self.fill_preview {
            let m = self.front_pos(rect, at[0], at[1]);
            click = self.fill_ghost(&resp, rect, parts, m);
        } else if filling
            && resp.hovered()
            && let Some(m) = ui.ctx().pointer_hover_pos()
        {
            click = self.fill_ghost(&resp, rect, parts, m);
        } else if self.dim_pick {
            if resp.clicked()
                && let Some(pos) = resp.interact_pointer_pos()
            {
                if let Some((point, part)) = dim_snap {
                    click = Click::DimPick(part, Some(point));
                } else if let Some(Ok(i)) = self.pick(pos - rect.center()) {
                    click = Click::DimPick(i, None);
                }
            }
        } else if busy {
        } else if self.ruler.is_some() {
            if resp.clicked()
                && let Some(p) = snap
            {
                click = Click::Point(p);
            }
        } else if resp.clicked()
            // With the fronts open, picking would find the parts where they are when closed.
            && self.opening.is_none()
            && let Some(pos) = resp.interact_pointer_pos()
        {
            let hits = self.pick_all(pos - rect.center());
            let (step, now) = ui.input(|i| (i.modifiers.is_none(), i.time));
            click = match cycle(&mut self.clicks, pos, now, &hits, step) {
                Some(Ok(i)) => Click::Part(i),
                Some(Err(id)) => Click::Furniture(id, false),
                None => Click::Empty,
            };
        }
        if (self.guiding || filling || self.dim_pick) && resp.secondary_clicked() {
            self.guide_drag = None;
            click = Click::ToolCancel;
        } else if resp.secondary_clicked()
            && let Some(pos) = resp.interact_pointer_pos()
        {
            let at = if front {
                Some([
                    self.mm_at(rect, [0, 1], 0, pos).round(),
                    self.mm_at(rect, [0, 1], 1, pos).round(),
                ])
            } else {
                None
            };
            click = match self.pick(pos - rect.center()) {
                Some(Err(id)) => Click::Furniture(id, true),
                hit => Click::Menu(hit.and_then(Result::ok), at),
            };
        }
        // Size handles, as in the front view: in unrotated windows, for a single selected rectangular panel.
        let sized = match (self.label, self.screen_axes(), selected) {
            // Not while measuring: a click on a handle would resize instead.
            (_, Some(axes), &[i])
                if self.ruler.is_none()
                    && !self.dim_pick
                    && !busy
                    && parts[i].id != 0
                    && parts[i].panel.is_rect() =>
            {
                Some((i, axes))
            }
            _ => None,
        };
        let mut markers = Vec::new();
        if let Some((i, axes)) = sized {
            let f = parts[i]
                .panel
                .frame
                .unwrap_or(cabinetcraft_core::geom::Frame::IDENTITY);
            let d = self
                .resize
                .map_or([0.0; 2], |(_, m)| self.screen_mm(axes, m));
            let (lo, hi) = resized(
                parts,
                &self.guides,
                i,
                axes,
                self.resize.map_or([0; 2], |(h, _)| h),
                d,
                10.0 * f64::from(self.camera.mm_per_px),
            );
            for hx in [-1i8, 0, 1] {
                for hy in [-1i8, 0, 1] {
                    // Size can't be dragged along the thickness.
                    if (hx, hy) == (0, 0)
                        || (hx != 0 && f.z[axes[0]].abs() > 0.5)
                        || (hy != 0 && f.z[axes[1]].abs() > 0.5)
                    {
                        continue;
                    }
                    let mut p = lo;
                    for (n, h) in [hx, hy].into_iter().enumerate() {
                        let k = axes[n];
                        p[k] = match h {
                            -1 => lo[k],
                            1 => hi[k],
                            _ => (lo[k] + hi[k]) / 2.0,
                        };
                    }
                    // The part is being dragged — handles move with it.
                    let mv = self.drag_offset();
                    markers.push((
                        [hx, hy],
                        rect.center() + self.to_screen(std::array::from_fn(|k| p[k] + mv[k])),
                    ));
                }
            }
            if resp.drag_started_by(egui::PointerButton::Primary)
                && let Some(o) = ui.input(|i| i.pointer.press_origin())
                && let Some((h, _)) = markers
                    .iter()
                    .find(|(_, m)| (o - *m).abs().max_elem() < 7.0)
            {
                self.resize = Some((*h, Vec2::ZERO));
            }
            if let Some((h, m)) = &mut self.resize {
                *m += resp.drag_delta();
                if !resp.dragged() {
                    let (h, m) = (*h, *m);
                    self.resize = None;
                    let (a, b) = resized(
                        parts,
                        &self.guides,
                        i,
                        axes,
                        h,
                        self.screen_mm(axes, m),
                        10.0 * f64::from(self.camera.mm_per_px),
                    );
                    if (a, b)
                        != (
                            parts[i].origin,
                            std::array::from_fn(|k| parts[i].origin[k] + parts[i].size[k]),
                        )
                    {
                        click = Click::Resize(a, b);
                    }
                }
            }
            if self.resize.is_some() {
                let (pa, pb) = (
                    rect.center() + self.to_screen(lo),
                    rect.center() + self.to_screen(hi),
                );
                ui.painter().rect_stroke(
                    egui::Rect::from_two_pos(pa, pb),
                    0.0,
                    egui::Stroke::new(1.5, Color32::from_rgb(220, 110, 0)),
                    egui::StrokeKind::Middle,
                );
                ui.painter().text(
                    egui::Rect::from_two_pos(pa, pb).center_top() - Vec2::new(0.0, 4.0),
                    egui::Align2::CENTER_BOTTOM,
                    format!(
                        "{} × {}",
                        hi[axes[0]] - lo[axes[0]],
                        hi[axes[1]] - lo[axes[1]]
                    ),
                    egui::FontId::proportional(13.0),
                    Color32::from_rgb(230, 140, 40),
                );
            }
        } else {
            self.resize = None;
        }
        // Shift+drag — a selection frame: parts entirely inside it.
        if self.resize.is_none()
            && !busy
            && resp.drag_started_by(egui::PointerButton::Primary)
            && ui.input(|i| i.modifiers.shift)
        {
            self.framing = ui.input(|i| i.pointer.press_origin().map(|o| (o, i.modifiers.command)));
        }
        if let Some((start, add)) = self.framing {
            let now = ui.input(|i| i.pointer.interact_pos()).unwrap_or(start);
            let frame_rect = egui::Rect::from_two_pos(start, now);
            ui.painter().rect(
                frame_rect,
                0.0,
                Color32::from_rgba_unmultiplied(90, 150, 230, 30),
                egui::Stroke::new(1.0, Color32::from_rgb(90, 150, 230)),
                egui::StrokeKind::Middle,
            );
            if !resp.dragged() {
                self.framing = None;
                let inside = |p: &Part| {
                    (0..8).all(|c| {
                        let corner: [f64; 3] = std::array::from_fn(|k| {
                            p.origin[k] + if c >> k & 1 == 1 { p.size[k] } else { 0.0 }
                        });
                        frame_rect.contains(rect.center() + self.to_screen(corner))
                    })
                };
                // A tiny Shift+drag is a slip of the hand, not a frame: the selection stays.
                if frame_rect.width() > 4.0 || frame_rect.height() > 4.0 {
                    click = Click::Frame(
                        parts
                            .iter()
                            .enumerate()
                            .filter(|(_, p)| !skip(p) && inside(p))
                            .map(|(i, _)| i)
                            .collect(),
                        add,
                    );
                }
            }
        }
        // Drag started on a selected part — move it; on empty space or another part — rotate the view.
        if self.resize.is_none()
            && self.framing.is_none()
            && !busy
            && self.opening.is_none()
            && resp.drag_started_by(egui::PointerButton::Primary)
            && let Some(o) = ui.input(|i| i.pointer.press_origin())
            && (matches!(self.pick(o - rect.center()), Some(Ok(i)) if selected.contains(&i))
                || matches!(self.pick(o - rect.center()), Some(Err(id)) if self.selected_furniture.contains(&id)))
        {
            // The movement of this first frame too (the top of `show` ran before the drag was known).
            self.dragging = Some(resp.drag_delta());
        }
        if self.dragging.is_some() {
            if !resp.dragged() {
                let mv = self.drag_offset();
                self.dragging = None;
                if mv != [0.0; 3] {
                    click = Click::Move(mv);
                }
            }
        } else if self.resize.is_some()
            || self.framing.is_some()
            || (busy && resp.dragged_by(egui::PointerButton::Primary))
        {
        } else if resp.dragged_by(egui::PointerButton::Primary) && self.label.is_some() {
            // "Front", "Left", "Top" windows (4 views) don't rotate: dragging pans the view.
            self.camera.pan(resp.drag_delta());
        } else if resp.dragged_by(egui::PointerButton::Primary) {
            let d = resp.drag_delta();
            self.camera.yaw += d.x * 0.01;
            self.camera.pitch = (self.camera.pitch + d.y * 0.01).clamp(-1.57, 1.57);
        }
        if resp.dragged_by(egui::PointerButton::Secondary)
            || resp.dragged_by(egui::PointerButton::Middle)
        {
            self.camera.pan(resp.drag_delta());
        }
        if let Some(pos) = resp.hover_pos() {
            let scroll = ui.input(|i| i.smooth_scroll_delta.y);
            if scroll != 0.0 {
                // Zooming out stops when the model is a tenth of the "fit" size.
                let max = self
                    .fit_scale(rect.size())
                    .map_or(f32::INFINITY, |f| f * 10.0);
                let cur = self.camera.mm_per_px;
                let k = (cur * (-scroll * 0.002).exp()).clamp(0.005, max.max(cur)) / cur;
                let off = pos - rect.center();
                // The point under the cursor stays put: pan by a fraction of the offset from the center.
                self.camera.pan(-off * (1.0 - k));
                self.camera.mm_per_px *= k;
            }
        }

        let ppp = ui.ctx().pixels_per_point();
        let size = [
            (rect.width() * ppp).round().max(1.0) as u32,
            (rect.height() * ppp).round().max(1.0) as u32,
        ];
        let Some(scene) = &self.scene else {
            return (click, Some(resp));
        };
        let depth = (0..3)
            .map(|k| (scene.hi[k] - scene.lo[k]).powi(2))
            .sum::<f32>()
            .sqrt()
            .max(100.0)
            * 2.0
            + (0..3)
                .map(|k| (self.camera.target[k] - (scene.lo[k] + scene.hi[k]) / 2.0).powi(2))
                .sum::<f32>()
                .sqrt();
        let mut cam = self.camera;
        cam.mm_per_px /= ppp;
        let vp = cam.view_proj(size[0] as f32, size[1] as f32, depth);
        let (f, _, _) = cam.basis();
        let alpha = if self.mode == Mode::XRay { 0.22 } else { 1.0 };
        let mut u: Vec<u8> = vp.iter().flatten().flat_map(|v| v.to_le_bytes()).collect();
        for v in [-f[0], -f[1], -f[2], 0.0, alpha, 0.0005, 0.0, 0.0] {
            u.extend_from_slice(&f32::to_le_bytes(v));
        }

        let Some(gpu) = self.gpu.as_mut() else {
            return (click, Some(resp));
        };
        gpu.ensure_target(rs, size);
        if textured {
            for (_, path, _) in &self.textures {
                gpu.image(&rs.device, &rs.queue, path);
            }
        }
        for slot in &self.model_textures {
            gpu.image_bytes(&rs.device, &rs.queue, &slot.key, &slot.bytes);
        }
        rs.queue.write_buffer(&gpu.uniforms, 0, &u);
        {
            let (f, r, up) = cam.basis();
            self.grid_axis = grid_axis(f, self.grid_axis);
            let n = self.grid_axis;
            let minor = adaptive(
                f64::from(self.grid.step),
                f64::from(1.0 / self.camera.mm_per_px),
                8.0,
            ) as f32;
            let major = minor * self.grid.major.max(1) as f32;
            let c = |rgb: [u8; 3]| rgb.map(|v| f32::from(v) / 255.0);
            let t = crate::theme::current();
            let (cmin, cmaj) = (c(t.grid), c(t.grid_major));
            let t = cam.target;
            let vals: [f32; 32] = [
                t[0],
                t[1],
                t[2],
                0.0,
                r[0],
                r[1],
                r[2],
                0.0,
                up[0],
                up[1],
                up[2],
                0.0,
                f[0],
                f[1],
                f[2],
                0.0,
                size[0] as f32 / 2.0 * cam.mm_per_px,
                size[1] as f32 / 2.0 * cam.mm_per_px,
                depth,
                0.5 / depth,
                minor,
                major,
                n as f32,
                grid_plane(f[n], scene.lo[n], scene.hi[n]),
                cmin[0],
                cmin[1],
                cmin[2],
                1.0,
                cmaj[0],
                cmaj[1],
                cmaj[2],
                1.0,
            ];
            let bytes: Vec<u8> = vals.iter().flat_map(|v| v.to_le_bytes()).collect();
            rs.queue.write_buffer(&gpu.grid_uniforms, 0, &bytes);
        }
        let Some(target) = &gpu.target else {
            return (click, Some(resp));
        };
        let mut enc = rs
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("3d") });
        {
            let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("3d"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &target.msaa,
                    depth_slice: None,
                    resolve_target: Some(&target.resolve),
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear({
                            let bg = crate::theme::current().viewport;
                            wgpu::Color {
                                r: bg[0] as f64 / 255.0,
                                g: bg[1] as f64 / 255.0,
                                b: bg[2] as f64 / 255.0,
                                a: 1.0,
                            }
                        }),
                        store: wgpu::StoreOp::Discard,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &target.depth,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        store: wgpu::StoreOp::Discard,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_bind_group(0, &gpu.bind, &[]);
            pass.set_bind_group(1, &gpu.white, &[]);
            let edges = 0..scene.line_count;
            let axes = scene.line_count..scene.line_count + scene.axes_count;
            let part_axes = axes.end..axes.end + scene.part_axes_count;
            let boxes = part_axes.end..part_axes.end + scene.boxes_count;
            // Grid first and with depth: parts occlude it.
            if self.grid.on {
                pass.set_pipeline(&gpu.grid_pipe);
                pass.set_bind_group(0, &gpu.grid_bind, &[]);
                pass.draw(0..3, 0..1);
                pass.set_bind_group(0, &gpu.bind, &[]);
            }
            match self.mode {
                Mode::Solid | Mode::Hidden => {
                    pass.set_pipeline(&gpu.solid);
                    pass.set_vertex_buffer(0, scene.tris.slice(..));
                    pass.set_index_buffer(scene.indices.slice(..), wgpu::IndexFormat::Uint32);
                    for (tex, range) in &scene.batches {
                        let group = match tex {
                            None => &gpu.white,
                            Some(i) if *i < self.textures.len() => {
                                gpu.image_ref(&self.textures[*i].1)
                            }
                            Some(i) => self
                                .model_textures
                                .get(i - self.textures.len())
                                .map_or(&gpu.white, |slot| gpu.image_ref(&slot.key)),
                        };
                        pass.set_bind_group(1, group, &[]);
                        pass.draw_indexed(range.clone(), 0, 0..1);
                    }
                    pass.set_bind_group(1, &gpu.white, &[]);
                    pass.set_vertex_buffer(0, scene.lines.slice(..));
                    if self.mode == Mode::Hidden {
                        // shortcut: hidden edges as a light solid line, not dashed.
                        pass.set_pipeline(&gpu.lines_hidden);
                        pass.draw(edges.clone(), 0..1);
                    }
                    pass.set_pipeline(&gpu.lines_visible);
                    pass.draw(edges, 0..1);
                    pass.draw(boxes.clone(), 0..1);
                }
                Mode::Textured => {
                    pass.set_pipeline(&gpu.solid);
                    pass.set_vertex_buffer(0, scene.tris.slice(..));
                    pass.set_index_buffer(scene.indices.slice(..), wgpu::IndexFormat::Uint32);
                    for (tex, range) in &scene.batches {
                        let group = match tex {
                            None => &gpu.white,
                            Some(i) if *i < self.textures.len() => {
                                gpu.image_ref(&self.textures[*i].1)
                            }
                            Some(i) => self
                                .model_textures
                                .get(i - self.textures.len())
                                .map_or(&gpu.white, |slot| gpu.image_ref(&slot.key)),
                        };
                        pass.set_bind_group(1, group, &[]);
                        pass.draw_indexed(range.clone(), 0, 0..1);
                    }
                    pass.set_bind_group(1, &gpu.white, &[]);
                    pass.set_vertex_buffer(0, scene.lines.slice(..));
                    pass.set_pipeline(&gpu.lines_visible);
                    pass.draw(edges, 0..1);
                }
                Mode::Wire => {
                    pass.set_vertex_buffer(0, scene.lines.slice(..));
                    pass.set_pipeline(&gpu.lines_all);
                    pass.draw(edges, 0..1);
                }
                Mode::XRay => {
                    pass.set_pipeline(&gpu.glass);
                    pass.set_vertex_buffer(0, scene.tris.slice(..));
                    pass.set_index_buffer(scene.indices.slice(..), wgpu::IndexFormat::Uint32);
                    pass.draw_indexed(0..scene.index_count, 0, 0..1);
                    pass.set_vertex_buffer(0, scene.lines.slice(..));
                    pass.set_pipeline(&gpu.lines_all);
                    pass.draw(edges, 0..1);
                    pass.draw(part_axes, 0..1);
                    pass.draw(boxes.clone(), 0..1);
                }
            }
            pass.set_pipeline(&gpu.lines_all);
            pass.set_vertex_buffer(0, scene.lines.slice(..));
            pass.draw(axes, 0..1);
        }
        rs.queue.submit([enc.finish()]);
        ui.painter().image(
            target.id,
            rect,
            egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
            Color32::WHITE,
        );
        if let Some((m, at)) = self.fill_cursor {
            self.draw_fill_overlay(ui, rect, parts, m, at);
        }
        if self.dragging.is_some() {
            let mv = self.drag_offset();
            let text = ["X", "Y", "Z"]
                .iter()
                .zip(mv)
                .find(|(_, v)| *v != 0.0)
                .map_or_else(
                    || crate::i18n::t("offset: 0"),
                    |(a, v)| crate::i18n::t(format!("offset along {a}: {v} mm")),
                );
            ui.painter().text(
                rect.left_top() + Vec2::new(10.0, 28.0),
                egui::Align2::LEFT_TOP,
                text,
                egui::FontId::proportional(15.0),
                Color32::from_rgb(0xf5, 0x9e, 0x3b),
            );
        }
        if let Some(snap) = &self.drag_snap {
            let c = rect.center();
            let p = c + self.to_screen(snap.point);
            let ink = Color32::from_rgb(0x5c, 0xd6, 0x8f);
            ui.painter()
                .circle_stroke(p, 7.0, egui::Stroke::new(2.0, ink));
            for (a, b) in [
                (Vec2::new(-11.0, 0.0), Vec2::new(11.0, 0.0)),
                (Vec2::new(0.0, -11.0), Vec2::new(0.0, 11.0)),
            ] {
                ui.painter()
                    .line_segment([p + a, p + b], egui::Stroke::new(1.2, ink));
            }
            let label = crate::i18n::t(format!(
                "snap corner {} = {}",
                ["X", "Y", "Z"][snap.axis],
                snap.at
            ));
            ui.painter().text(
                p + Vec2::new(12.0, -10.0),
                egui::Align2::LEFT_BOTTOM,
                label,
                egui::FontId::proportional(13.0),
                ink,
            );
        }
        if let Some(fit) = &self.connect_fit {
            let c = rect.center();
            let a = c + self.to_screen(fit.edge.0);
            let b = c + self.to_screen(fit.edge.1);
            let ink = Color32::from_rgb(0xf5, 0x9e, 0x3b);
            ui.painter()
                .line_segment([a, b], egui::Stroke::new(3.0, ink));
            let label = crate::i18n::t(format!(
                "snap to {} ({})",
                fit.name,
                crate::i18n::t(fit.side.key())
            ));
            ui.painter().text(
                a + (b - a) * 0.5 + Vec2::new(8.0, -6.0),
                egui::Align2::LEFT_BOTTOM,
                label,
                egui::FontId::proportional(14.0),
                ink,
            );
        }
        // Overall width and height of each cabinet, in the front view.
        if front {
            let ink = Color32::from_rgb(0xdd, 0xe2, 0xea);
            for (lo, hi) in &self.dims {
                let (x0, x1, y0, y1) = (lo[0], hi[0], lo[1], hi[1]);
                let font = egui::FontId::proportional(13.0);
                ui.painter_at(rect).text(
                    self.front_pos(rect, (x0 + x1) / 2.0, y0) + Vec2::new(0.0, 14.0),
                    egui::Align2::CENTER_CENTER,
                    crate::num(x1 - x0),
                    font.clone(),
                    ink,
                );
                ui.painter_at(rect).text(
                    self.front_pos(rect, x0, (y0 + y1) / 2.0) - Vec2::new(18.0, 0.0),
                    egui::Align2::CENTER_CENTER,
                    crate::num(y1 - y0),
                    font,
                    ink,
                );
            }
        }
        // Guide lines: dashed across the whole window in front, left and top views (in a turned view a plane is only clutter);
        // the dragged one where the mouse has taken it.
        if let Some(axes) = self.screen_axes() {
            for (i, g) in self
                .guides
                .iter()
                .enumerate()
                .filter(|(_, g)| axes.contains(&g.axis) && !g.hidden)
            {
                let at = self
                    .guide_drag
                    .filter(|(j, _)| *j == i)
                    .map_or(g.at, |(_, at)| at);
                ui.painter_at(rect).extend(egui::Shape::dashed_line(
                    &self.guide_line(rect, axes, g.axis, at),
                    egui::Stroke::new(1.0, GUIDE),
                    6.0,
                    4.0,
                ));
            }
        }
        for (_, m) in &markers {
            let hr = egui::Rect::from_center_size(*m, Vec2::splat(9.0));
            ui.painter().rect(
                hr,
                1.0,
                Color32::WHITE,
                egui::Stroke::new(1.2, Color32::from_rgb(220, 110, 0)),
                egui::StrokeKind::Inside,
            );
        }
        if let Some(l) = self.label {
            ui.painter().text(
                rect.left_top() + Vec2::new(6.0, 4.0),
                egui::Align2::LEFT_TOP,
                crate::i18n::t(l),
                egui::FontId::proportional(13.0),
                Color32::from_gray(90),
            );
            ui.painter().rect_stroke(
                rect,
                0.0,
                egui::Stroke::new(1.0, Color32::from_gray(150)),
                egui::StrokeKind::Inside,
            );
        }
        if let Some(r) = &self.ruler {
            let at = |p: [f64; 3]| rect.center() + self.to_screen(p);
            r.draw(&ui.painter_at(rect), false, at, snap);
        }
        if self.dim_pick
            && let Some((point, _)) = dim_snap
        {
            let painter = ui.painter_at(rect);
            let at = rect.center() + self.to_screen(point);
            painter.circle(
                at,
                5.0,
                Color32::from_rgb(255, 170, 60),
                egui::Stroke::new(1.5, Color32::WHITE),
            );
            painter.text(
                at + Vec2::new(8.0, -8.0),
                egui::Align2::LEFT_BOTTOM,
                format!(
                    "X {}  Y {}  Z {}",
                    crate::num(point[0]),
                    crate::num(point[1]),
                    crate::num(point[2])
                ),
                egui::FontId::proportional(12.0),
                Color32::from_rgb(255, 205, 120),
            );
        }
        if !self.constraint_dims.is_empty() {
            let painter = ui.painter_at(rect);
            let ink = Color32::from_rgb(245, 175, 65);
            for (a, b, label) in &self.constraint_dims {
                let sa = rect.center() + self.to_screen(*a);
                let sb = rect.center() + self.to_screen(*b);
                painter.line_segment([sa, sb], egui::Stroke::new(1.5, ink));
                let d = sb - sa;
                let dir = if d.length() > 0.5 {
                    d.normalized()
                } else {
                    Vec2::new(0.0, 1.0)
                };
                let tick = Vec2::new(-dir.y, dir.x) * 4.0;
                painter.line_segment([sa - tick, sa + tick], egui::Stroke::new(1.5, ink));
                painter.line_segment([sb - tick, sb + tick], egui::Stroke::new(1.5, ink));
                let mid = egui::Pos2::new((sa.x + sb.x) * 0.5, (sa.y + sb.y) * 0.5);
                painter.text(
                    mid + Vec2::new(6.0, -6.0),
                    egui::Align2::LEFT_BOTTOM,
                    label,
                    egui::FontId::proportional(12.0),
                    ink,
                );
            }
        }
        if !self.errors.is_empty() {
            let text = format!(
                "Part contours not built ({}): {}",
                self.errors.len(),
                self.errors
                    .iter()
                    .map(|(n, e)| format!("«{n}» — {e}"))
                    .collect::<Vec<_>>()
                    .join("; ")
            );
            ui.painter().text(
                rect.left_bottom() + Vec2::new(8.0, -8.0),
                egui::Align2::LEFT_BOTTOM,
                text,
                egui::FontId::proportional(13.0),
                Color32::from_rgb(200, 40, 40),
            );
        }
        (click, Some(resp))
    }
}

/// Doors and drawers shown open (the project is not changed). The motions are shared, not copied, every frame.
#[derive(Clone, Debug)]
pub struct Opening {
    /// Parts revision the motions were made for (with `f`, all a rebuild needs to compare).
    pub revision: u64,
    pub motions: std::sync::Arc<Vec<Option<cabinetcraft_core::design::motion::Motion>>>,
    /// 0 — closed, 1 — fully open, used when a per-kind factor is not set.
    pub f: f32,
    /// Door opening, 0…1; none — use `f`.
    pub f_doors: Option<f32>,
    /// Drawer opening, 0…1; none — use `f`.
    pub f_drawers: Option<f32>,
    /// Parts that hit something when open (drawn red), by part index.
    pub clash: std::sync::Arc<Vec<bool>>,
}

impl PartialEq for Opening {
    fn eq(&self, o: &Self) -> bool {
        self.revision == o.revision
            && self.f == o.f
            && self.f_doors == o.f_doors
            && self.f_drawers == o.f_drawers
    }
}

impl Opening {
    /// Where a part's point is shown at this opening.
    fn moved(&self, part: usize, p: [f64; 3]) -> [f64; 3] {
        match self.motions.get(part).copied().flatten() {
            Some(m) => {
                use cabinetcraft_core::design::motion::Motion;
                let f = match m {
                    Motion::Swing { .. } => self.f_doors.unwrap_or(self.f),
                    Motion::Slide { .. } => self.f_drawers.unwrap_or(self.f),
                };
                cabinetcraft_core::design::motion::moved(m, f64::from(f), p)
            }
            None => p,
        }
    }
}

/// Ruler measurements, kept until the ruler is switched off: finished ones and the first point of the one being
/// taken. `bool` — taken in the front view (no depth): those are shown there, the others in the 3D views.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Ruler {
    pub done: Vec<([f64; 3], [f64; 3], bool)>,
    pub first: Option<([f64; 3], bool)>,
}

impl Ruler {
    /// A click: the first point, then the second, which completes a measurement.
    /// A point from the other kind of view starts anew. Returns the finished one.
    pub fn point(&mut self, p: [f64; 3], front: bool) -> Option<([f64; 3], [f64; 3])> {
        match self.first.take() {
            Some((a, f)) if f == front => {
                self.done.push((a, p, front));
                Some((a, p))
            }
            _ => {
                self.first = Some((p, front));
                None
            }
        }
    }

    /// The measurements of one kind of view, the one being taken going to the snapped point under the cursor.
    pub fn draw(
        &self,
        painter: &egui::Painter,
        front: bool,
        at: impl Fn([f64; 3]) -> egui::Pos2,
        snap: Option<[f64; 3]>,
    ) {
        for &(a, b, _) in self.done.iter().filter(|m| m.2 == front) {
            draw_ruler(painter, Some(at(a)), Some(at(b)), None, Some((a, b)));
        }
        let first = self.first.filter(|(_, f)| *f == front).map(|(a, _)| a);
        draw_ruler(
            painter,
            first.map(&at),
            snap.filter(|_| first.is_some()).map(&at),
            snap.map(&at),
            first.zip(snap),
        );
    }
}

/// The ruler on screen: the first point, the line to the second (or to the snapped point under the cursor) with its
/// length, and a ring where the next click lands. `measured` — the two points in mm, for the label.
pub fn draw_ruler(
    p: &egui::Painter,
    a: Option<egui::Pos2>,
    b: Option<egui::Pos2>,
    snap: Option<egui::Pos2>,
    measured: Option<([f64; 3], [f64; 3])>,
) {
    let colour = Color32::from_rgb(0x3d, 0xd6, 0xc6);
    if let Some(s) = snap {
        p.circle_stroke(s, 5.0, egui::Stroke::new(1.5, colour));
    }
    if let Some(a) = a {
        p.circle_filled(a, 3.0, colour);
    }
    if let (Some(a), Some(b), Some((pa, pb))) = (a, b, measured) {
        p.line_segment([a, b], egui::Stroke::new(1.5, colour));
        p.circle_filled(b, 3.0, colour);
        let text = ruler_text(pa, pb);
        let at = a + (b - a) / 2.0 + Vec2::new(8.0, -8.0);
        let galley = p.layout_no_wrap(text, egui::FontId::proportional(14.0), colour);
        p.rect_filled(
            egui::Rect::from_min_size(
                at - Vec2::new(3.0, 2.0),
                galley.size() + Vec2::new(6.0, 4.0),
            ),
            3.0,
            Color32::from_black_alpha(180),
        );
        p.galley(at, galley, colour);
    }
}

/// "1234.5 mm" and the differences along the axes that are not zero.
pub fn ruler_text(a: [f64; 3], b: [f64; 3]) -> String {
    let d: [f64; 3] = std::array::from_fn(|k| b[k] - a[k]);
    let len = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
    let n = |v: f64| {
        let r = (v * 10.0).round() / 10.0;
        if r.fract() == 0.0 {
            format!("{r:.0}")
        } else {
            format!("{r:.1}")
        }
    };
    let mut s = crate::i18n::t(format!("{} mm", n(len)));
    let parts: Vec<String> = ["X", "Y", "Z"]
        .iter()
        .zip(d)
        .filter(|(_, v)| v.abs() >= 0.05)
        .map(|(a, v)| format!("Δ{a} {}", n(v.abs())))
        .collect();
    if parts.len() > 1 {
        s += &format!("  ({})", parts.join(", "));
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    /// In the front, left and top views a guide line is drawn where a click on it reads back its own position;
    /// a turned 3D view has none.
    #[test]
    fn guide_lines_in_flat_views() {
        let rect = egui::Rect::from_min_size(egui::Pos2::new(10.0, 20.0), Vec2::new(800.0, 600.0));
        for (yaw, pitch) in [(0.0, 0.0), (90.0, 0.0), (0.0, 89.9)] {
            let mut v = Viewport::with_view(yaw, pitch, "View");
            v.camera.target = [500.0, 400.0, 300.0];
            let axes = v.screen_axes().expect("a flat view");
            for axis in axes {
                let line = v.guide_line(rect, axes, axis, 650.0);
                assert!(
                    (v.mm_at(rect, axes, axis, line[0]) - 650.0).abs() < 0.5,
                    "view {yaw},{pitch} axis {axis}"
                );
            }
        }
        assert!(!Viewport::default().flat());
    }

    /// A line caught on an edge at 720: a typed 50 goes towards the mouse, "-50" away from it, nothing typed — where the mouse is.
    #[test]
    fn guide_in_hand_takes_typed_offset() {
        let mut p = Placing {
            axis: 1,
            edge: 720.0,
            typed: String::new(),
            at: 720.0,
            mouse: 720.0,
        };
        p.follow(900.0, 901.0);
        assert_eq!(p.at, 901.0);
        for c in "5x0.5.-".chars() {
            p.type_char(c);
        }
        assert_eq!(p.typed, "50.5");
        p.follow(900.0, 901.0);
        assert_eq!(p.at, 770.5);
        p.follow(600.0, 601.0);
        assert_eq!(p.at, 669.5);
        p.typed = "-50".into();
        p.follow(900.0, 901.0);
        assert_eq!(p.at, 670.0);
    }

    /// Clicks on one spot go deeper and round; a click elsewhere or with a modifier starts again from the nearest.
    #[test]
    fn clicks_cycle_through_overlapping() {
        let (a, b) = (egui::pos2(10.0, 10.0), egui::pos2(50.0, 10.0));
        let mut last = None;
        let hits = [7, 8, 9];
        let got: Vec<_> = (0..4)
            .map(|k| cycle(&mut last, a, f64::from(k), &hits, true))
            .collect();
        assert_eq!(got, [Some(7), Some(8), Some(9), Some(7)]);
        assert_eq!(cycle(&mut last, b, 4.0, &hits, true), Some(7));
        assert_eq!(cycle(&mut last, b, 5.0, &hits, false), Some(7));
        // A pause on the same spot starts again from the nearest.
        assert_eq!(cycle(&mut last, b, 5.5, &hits, true), Some(8));
        assert_eq!(cycle(&mut last, b, 9.0, &hits, true), Some(7));
        assert_eq!(cycle(&mut last, b, 9.1, &[] as &[i32], true), None);
    }

    fn drag(yaw: f32, pitch: f32, d: Vec2) -> [f64; 3] {
        let mut v = Viewport::default();
        v.set_view(yaw, pitch);
        v.camera.mm_per_px = 2.0;
        v.dragging = Some(d);
        v.drag_offset()
    }

    /// Dragging a part snags its corner on a nearby part's corner only along the moved axis.
    #[test]
    fn drag_snaps_corner_on_the_moved_axis_only() {
        let mut v = Viewport::default();
        v.set_view(0.0, 0.0);
        v.camera.mm_per_px = 2.0;
        v.snap_moved = Some(([705.0, 10.0, 510.0], [721.0, 700.0, 526.0]));
        v.snap_others = vec![([100.0, 0.0, 0.0], [700.0, 720.0, 560.0])];
        // 10 px right at 2 mm/px = 20 mm: the low X edge would be 725; there is no corner within 16 mm.
        v.dragging = Some(Vec2::new(10.0, 0.0));
        let free = v.drag_offset();
        assert_eq!(free, [20.0, 0.0, 0.0]);
        assert!(v.drag_snap.is_none());
        // 6 px right = 12 mm -> moved low X is 717; its other corners are beyond reach too.
        v.dragging = Some(Vec2::new(2.0, 0.0));
        let near = v.drag_offset();
        assert_eq!(near[1], 0.0, "Y is untouched");
        assert_eq!(near[2], 0.0, "Z is untouched");
        assert_eq!(near[0], -5.0, "X snaps the low corner from 705 to 700");
        assert_eq!(v.drag_snap.map(|s| s.axis), Some(0));
    }

    /// The grid lies on the floor, moves to the facing wall only for an almost edge-on view, and does not flicker
    /// between the two near the threshold or between walls at 45°.
    #[test]
    fn grid_prefers_the_floor() {
        let dir = |yaw: f32, pitch: f32| {
            let (sy, cy, sp, cp) = (
                yaw.to_radians().sin(),
                yaw.to_radians().cos(),
                pitch.to_radians().sin(),
                pitch.to_radians().cos(),
            );
            [sy * cp, -sp, -cy * cp]
        };
        // Axonometry: the floor (the old rule took the wall here, since all three axes are close).
        assert_eq!(grid_axis(dir(-20.0, 20.0), 1), 1);
        assert_eq!(grid_axis(dir(-45.0, 35.0), 1), 1);
        // Front and left views: the wall facing them.
        assert_eq!(grid_axis(dir(0.0, 0.0), 1), 2);
        assert_eq!(grid_axis(dir(90.0, 0.0), 1), 0);
        // Top view: the floor.
        assert_eq!(grid_axis(dir(0.0, 89.0), 2), 1);
        // 13° above the floor: stays on the wall if it was there, stays on the floor if it was there.
        assert_eq!(grid_axis(dir(0.0, 13.0), 2), 2);
        assert_eq!(grid_axis(dir(0.0, 13.0), 1), 1);
        // Edge-on at 45° between front and left: keeps whichever wall it had.
        assert_eq!(grid_axis(dir(45.0, 0.0), 2), 2);
        assert_eq!(grid_axis(dir(45.0, 0.0), 0), 0);
        assert_eq!(grid_axis([f32::NAN; 3], 2), 1);
    }

    /// Measurements pile up; a point from the other kind of view (front vs 3D) starts a new one.
    #[test]
    fn ruler_keeps_measurements() {
        let mut r = Ruler::default();
        assert_eq!(r.point([0.0; 3], false), None);
        assert_eq!(
            r.point([100.0, 0.0, 0.0], false),
            Some(([0.0; 3], [100.0, 0.0, 0.0]))
        );
        assert_eq!(r.point([0.0; 3], false), None);
        assert_eq!(
            r.point([0.0, 50.0, 0.0], true),
            None,
            "the front view starts anew"
        );
        assert_eq!(
            r.point([0.0, 80.0, 0.0], true),
            Some(([0.0, 50.0, 0.0], [0.0, 80.0, 0.0]))
        );
        assert_eq!(r.done.len(), 2);
    }

    /// The ruler's label: the length and, for a slanted line, the differences along the axes.
    #[test]
    fn ruler_label() {
        assert_eq!(ruler_text([0.0; 3], [600.0, 0.0, 0.0]), "600 mm");
        assert_eq!(
            ruler_text([0.0; 3], [300.0, 400.0, 0.0]),
            "500 mm  (ΔX 300, ΔY 400)"
        );
        assert_eq!(
            ruler_text([10.0, 0.0, 0.0], [0.0, 0.0, 0.25]),
            "10 mm  (ΔX 10, ΔZ 0.3)"
        );
    }

    #[test]
    fn component_textures_are_shared_by_source_and_index() {
        let texture = |name: &str| cabinetcraft_core::model3d::Texture {
            name: name.into(),
            mime: "image/png".into(),
            bytes: std::sync::Arc::new(vec![1, 2, 3]),
        };
        let model = std::sync::Arc::new(cabinetcraft_core::model3d::Model {
            textures: vec![texture("base"), texture("metal")],
            ..Default::default()
        });
        let view = |id, source: &str| FurnView {
            id,
            frame: cabinetcraft_core::geom::Frame::IDENTITY,
            lo: [0.0; 3],
            hi: [100.0; 3],
            selected: false,
            mesh: std::sync::Arc::new(Vec::new()),
            model: Some(model.clone()),
            source: source.into(),
        };
        let slots =
            furniture_texture_slots(&[view(1, "a.glb"), view(2, "a.glb"), view(3, "b.glb")]);
        assert_eq!(slots.len(), 4);
        assert_eq!(slots[0].key, "a.glb\u{0}0");
        assert_eq!(slots[1].key, "a.glb\u{0}1");
        assert_eq!(slots[2].key, "b.glb\u{0}0");
        assert_eq!(slots[3].key, "b.glb\u{0}1");
        assert!(std::sync::Arc::ptr_eq(&slots[0].bytes, &slots[2].bytes));
    }

    /// Zooming out goes 1-2-5: step 10 → 20 → 50 → 100 mm.
    #[test]
    fn grid_step_goes_1_2_5() {
        assert_eq!(adaptive(10.0, 1.0, 8.0), 10.0);
        assert_eq!(adaptive(10.0, 0.5, 8.0), 20.0);
        assert_eq!(adaptive(10.0, 0.2, 8.0), 50.0);
        assert_eq!(adaptive(10.0, 0.1, 8.0), 100.0);
        assert_eq!(adaptive(10.0, 0.04, 8.0), 200.0);
    }

    /// The grid is always behind the model: from the front — the plane through the origin (cabinet back), from behind — behind its front.
    #[test]
    fn grid_stays_behind_the_model() {
        // Cabinet depth 0…300. Looking from the front (towards −Z): grid at 0. From behind (towards +Z): at 300.
        assert_eq!(grid_plane(-1.0, 0.0, 300.0), 0.0);
        assert_eq!(grid_plane(1.0, 0.0, 300.0), 300.0);
        // Model entirely behind the origin — the grid stays at zero.
        assert_eq!(grid_plane(1.0, -500.0, -100.0), 0.0);
    }

    /// Size handle: the edge follows the mouse offset and snaps to a neighbouring part's edge.
    #[test]
    fn marker_resizes_and_snaps() {
        let mut s =
            cabinetcraft_core::design::Session::new(cabinetcraft_core::design::Project::new("t"));
        s.execute(
            "material.add",
            &serde_json::json!({"name": "Chipboard 16", "thickness": 16}),
        )
        .unwrap();
        s.execute("panel.add", &serde_json::json!({"material": "Chipboard 16", "plane": "front", "size": [400, 600], "position": [0, 0, 0]})).unwrap();
        s.execute("panel.add", &serde_json::json!({"material": "Chipboard 16", "plane": "vertical", "size": [300, 700], "position": [500, 0, 0]})).unwrap();
        let parts = cabinetcraft_core::design::build(&s.project).unwrap();
        // Right edge of the first panel (X) by +93 mm: 493 snaps to 500 (within 10 mm).
        let (lo, hi) = resized(&parts, &[], 0, [0, 1], [1, 0], [93.0, 0.0], 10.0);
        assert_eq!((lo, hi), ([0.0, 0.0, 0.0], [500.0, 600.0, 16.0]));
        // Top by +50.4 mm: no neighbours nearby — whole mm.
        let (_, hi) = resized(&parts, &[], 0, [0, 1], [0, 1], [0.0, 50.4], 10.0);
        assert_eq!(hi[1], 650.0);
        // A guide line at 655 nearby: the top snaps to it.
        let (_, hi) = resized(
            &parts,
            &[Guide {
                axis: 1,
                at: 655.0,
                hidden: false,
            }],
            0,
            [0, 1],
            [0, 1],
            [0.0, 50.4],
            10.0,
        );
        assert_eq!(hi[1], 655.0);
    }

    /// Dragging the selection: offset goes along one project axis — the one the mouse moves along on screen.
    #[test]
    fn drag_moves_along_the_screen_axis() {
        // Front: right — +X, up — +Y; 100 pixels at 2 mm/pixel — 200 mm.
        assert_eq!(drag(0.0, 0.0, Vec2::new(100.0, 0.0)), [200.0, 0.0, 0.0]);
        assert_eq!(drag(0.0, 0.0, Vec2::new(5.0, -100.0)), [0.0, 200.0, 0.0]);
        // Top: down the screen — towards the viewer, +Z.
        let top = drag(0.0, 89.9, Vec2::new(0.0, 50.0));
        assert_eq!((top[0], top[1]), (0.0, 0.0));
        assert!(top[2] > 0.0, "{top:?}");
        // Axonometry: horizontally right — along X.
        let iso = drag(Camera::AXON.0, Camera::AXON.1, Vec2::new(80.0, 0.0));
        assert!(iso[0] > 0.0 && iso[1] == 0.0 && iso[2] == 0.0, "{iso:?}");
    }
}
