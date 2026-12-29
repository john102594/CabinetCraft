//! Native CabinetCraft renderer powered by Bevy.
//!
//! The helper runs as its own process so the egui/wgpu design viewport does not
//! share an event loop with Bevy. It converts a part or project to an embedded
//! GLB with the core exporter and renders it with Bevy's PBR pipeline:
//! deferred lighting, TAA, SSAO, SSR, contact shadows, AgX tone mapping and a
//! studio environment. The same prepared GLB feeds the interactive realistic
//! viewer opened by the "3D realista" button.

mod bevy_scene;

use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use bevy::math::{Vec3, vec3};
use cabinetcraft_core::assembly::Assembly;
use cabinetcraft_core::design::motion::{self, Motion};
use cabinetcraft_core::design::{self, Part, Project};
use cabinetcraft_core::geom::Frame;
use cabinetcraft_core::gltf;
use cabinetcraft_core::mesh;
use cabinetcraft_core::render_doc::Projection;
use cabinetcraft_core::scene_export::{Node, NodeKind, Scene};

/// Output width, pixels.
pub const DEFAULT_WIDTH: u32 = 2400;
/// Output height, pixels.
pub const DEFAULT_HEIGHT: u32 = 1500;
/// Camera yaw from the front (+Z) towards +X, degrees.
pub const DEFAULT_YAW: f32 = 38.0;
/// Camera pitch above the floor, degrees.
pub const DEFAULT_PITCH: f32 = 22.0;
/// Vertical field of view for the three-quarter and detail views, degrees.
pub const FOV_Y: f32 = 35.0;
/// Narrow field of view for the near-orthographic front view, degrees.
pub const FRONT_FOV_Y: f32 = 12.0;
/// Default detail zoom.
pub const DEFAULT_ZOOM: f32 = 2.0;
/// Bevy uses TAA instead of the old OpenGL supersampling; kept for CLI compatibility.
pub const DEFAULT_SUPERSAMPLE: u32 = 1;
/// Margin around the fitted silhouette, as a factor of the exact fit.
const FRAME_MARGIN: f32 = 1.05;
/// Keep the camera this far below a ceiling, in metres.
const CEILING_CAMERA_CLEARANCE: f32 = 0.5;

/// Orbit camera angles in degrees.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct View {
    /// Rotation around the vertical axis: 0 looks from the front (+Z), 90 from the right (+X).
    pub yaw: f32,
    /// Height above the horizontal: 0 is eye level, 90 is straight down.
    pub pitch: f32,
}

impl Default for View {
    fn default() -> Self {
        Self {
            yaw: DEFAULT_YAW,
            pitch: DEFAULT_PITCH,
        }
    }
}

impl View {
    pub fn clamped(self) -> Self {
        Self {
            yaw: self.yaw.rem_euclid(360.0),
            pitch: self.pitch.clamp(-85.0, 85.0),
        }
    }

    /// Unit vector from the scene centre towards the camera.
    pub fn direction(self) -> Vec3 {
        let view = self.clamped();
        let (sy, cy) = view.yaw.to_radians().sin_cos();
        let (sp, cp) = view.pitch.to_radians().sin_cos();
        vec3(sy * cp, sp, cy * cp).normalize()
    }
}

/// Camera preset for the PNG helper.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Preset {
    #[default]
    ThreeQuarter,
    Front,
    Detail,
}

/// Render parameters shared by the CLI flags and the render document adapter.
#[derive(Clone, Debug)]
pub struct Options {
    pub width: u32,
    pub height: u32,
    pub view: View,
    pub shadows: bool,
    pub ceiling: bool,
    pub supersample: u32,
    pub preset: Preset,
    pub target: Option<[f32; 3]>,
    pub zoom: f32,
    pub open_doors: f32,
    pub open_drawers: f32,
    pub projection: Projection,
    pub exposure: f32,
    pub white_balance: u32,
    pub safe_frame: bool,
    pub environment: Option<PathBuf>,
    pub environment_intensity: f32,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            width: DEFAULT_WIDTH,
            height: DEFAULT_HEIGHT,
            view: View::default(),
            shadows: true,
            ceiling: true,
            supersample: DEFAULT_SUPERSAMPLE,
            preset: Preset::ThreeQuarter,
            target: None,
            zoom: DEFAULT_ZOOM,
            open_doors: 0.0,
            open_drawers: 0.0,
            projection: Projection::Perspective,
            exposure: 0.0,
            white_balance: 6500,
            safe_frame: false,
            environment: None,
            environment_intensity: 1.0,
        }
    }
}

/// What was rendered, for logs and tests.
#[derive(Clone, Debug)]
pub struct Report {
    pub parts: usize,
    pub triangles: usize,
    pub materials: usize,
    pub textures: usize,
    pub bounds: ([f32; 3], [f32; 3]),
}

/// Fitted camera, in metres.
#[derive(Clone, Copy, Debug)]
pub struct CameraFit {
    pub eye: Vec3,
    pub target: Vec3,
    pub z_near: f32,
    pub z_far: f32,
    pub distance: f32,
    pub fov_y: f32,
    pub orthographic: bool,
    pub ortho_scale: f32,
}

impl CameraFit {
    pub fn depth(&self, point: Vec3) -> f32 {
        let forward = (self.target - self.eye).normalize();
        (point - self.eye).dot(forward)
    }
}

/// Turns and slides the fronts of `parts` in place for the render (0 closed, 1 fully open).
pub fn apply_opening(parts: &mut [Part], project: &Project, open_doors: f32, open_drawers: f32) {
    let open_doors = f64::from(open_doors).clamp(0.0, 1.0);
    let open_drawers = f64::from(open_drawers).clamp(0.0, 1.0);
    if open_doors <= 0.0 && open_drawers <= 0.0 {
        return;
    }
    let hinge = cabinetcraft_core::i18n::bazis("library.hinge");
    let hinges: Vec<[f64; 3]> = design::furniture(project)
        .into_iter()
        .filter(|(furniture, _)| furniture.kind == hinge)
        .map(|(_, frame)| frame.origin)
        .collect();
    let motions = motion::motions(parts, &hinges);
    for (part, m) in parts.iter_mut().zip(motions) {
        let Some(m) = m else { continue };
        let fraction = match m {
            Motion::Swing { .. } => open_doors,
            Motion::Slide { .. } => open_drawers,
        };
        if fraction <= 0.0 {
            continue;
        }
        let Some(frame) = part.panel.frame else {
            continue;
        };
        part.panel.frame = Some(Frame {
            origin: motion::moved(m, fraction, frame.origin),
            x: motion::turned(m, fraction, frame.x),
            y: motion::turned(m, fraction, frame.y),
            z: motion::turned(m, fraction, frame.z),
        });
        if let Some((lo, hi)) = part.panel.bounds() {
            part.origin = lo;
            part.size = std::array::from_fn(|k| hi[k] - lo[k]);
        }
    }
}

/// CPU post-processing mirroring the old helper: exposure EV, white balance in kelvin and safe frame.
pub fn blackbody_rgb(kelvin: u32) -> [f64; 3] {
    let t = f64::from(kelvin.clamp(1000, 40000)) / 100.0;
    let red = if t <= 66.0 {
        255.0
    } else {
        329.698_727_446 * (t - 60.0).powf(-0.133_204_759_2)
    };
    let green = if t <= 66.0 {
        99.470_802_586_1 * t.ln() - 161.119_568_166_1
    } else {
        288.122_169_762_4 * (t - 60.0).powf(-0.075_514_849_2)
    };
    let blue = if t >= 66.0 {
        255.0
    } else if t <= 19.0 {
        0.0
    } else {
        138.517_731_223_1 * (t - 10.0).ln() - 305.044_792_730_7
    };
    [red, green, blue].map(|channel| channel.clamp(0.0, 255.0))
}

/// Per-channel gains that neutralise a light of `kelvin`, relative to 6500 K.
pub fn white_balance_gains(kelvin: u32) -> [f32; 3] {
    let reference = blackbody_rgb(6500);
    let light = blackbody_rgb(kelvin);
    let green = reference[1] / light[1];
    let gain = |channel: usize| {
        let ratio = reference[channel] / light[channel] / green;
        ratio.max(0.0).powf(2.2).clamp(0.25, 4.0) as f32
    };
    [gain(0), 1.0, gain(2)]
}

pub(crate) fn srgb_to_linear(value: u8) -> f64 {
    let v = f64::from(value) / 255.0;
    if v <= 0.04045 {
        v / 12.92
    } else {
        ((v + 0.055) / 1.055).powf(2.4)
    }
}

fn linear_to_srgb(value: f64) -> u8 {
    let v = value.clamp(0.0, 1.0);
    let s = if v <= 0.003_130_8 {
        v * 12.92
    } else {
        1.055 * v.powf(1.0 / 2.4) - 0.055
    };
    (s * 255.0).round() as u8
}

/// Exposure and white balance applied to the final sRGB raster.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tone {
    pub exposure: f32,
    pub gains: [f32; 3],
}

impl Default for Tone {
    fn default() -> Self {
        Self::neutral()
    }
}

impl Tone {
    pub fn new(exposure_ev: f32, white_balance: u32) -> Self {
        Self {
            exposure: exposure_ev.clamp(-8.0, 8.0).exp2(),
            gains: white_balance_gains(white_balance),
        }
    }

    pub fn neutral() -> Self {
        Self {
            exposure: 1.0,
            gains: [1.0; 3],
        }
    }

    pub fn is_neutral(&self) -> bool {
        (self.exposure - 1.0).abs() <= 1e-6
            && self.gains.iter().all(|gain| (gain - 1.0).abs() <= 1e-6)
    }

    pub fn apply(&self, rgb: [u8; 3]) -> [u8; 3] {
        if self.is_neutral() {
            return rgb;
        }
        std::array::from_fn(|channel| {
            let linear = srgb_to_linear(rgb[channel])
                * f64::from(self.exposure)
                * f64::from(self.gains[channel]);
            linear_to_srgb(linear)
        })
    }
}

/// Applies an exposure and white balance to every pixel; alpha is untouched.
pub fn apply_tone(image: &mut image::RgbaImage, tone: Tone) {
    if tone.is_neutral() {
        return;
    }
    for pixel in image.pixels_mut() {
        let [r, g, b, a] = pixel.0;
        let [r, g, b] = tone.apply([r, g, b]);
        pixel.0 = [r, g, b, a];
    }
}

/// Inclusive pixel bounds of the 90 % safe frame.
pub fn safe_frame_rect(width: u32, height: u32) -> (u32, u32, u32, u32) {
    let last_x = width.saturating_sub(1);
    let last_y = height.saturating_sub(1);
    let inset_x = ((f64::from(width) * 0.05).round() as u32).min(last_x);
    let inset_y = ((f64::from(height) * 0.05).round() as u32).min(last_y);
    (inset_x, inset_y, last_x - inset_x, last_y - inset_y)
}

/// Draws the 90 % safe frame as a two-pixel white outline at 60 % opacity.
pub fn draw_safe_frame(image: &mut image::RgbaImage) {
    let (width, height) = image.dimensions();
    if width < 4 || height < 4 {
        return;
    }
    let (left, top, right, bottom) = safe_frame_rect(width, height);
    let thickness = 2_u32
        .min((right - left).div_ceil(2))
        .min((bottom - top).div_ceil(2))
        .max(1);
    for y in 0..height {
        let horizontal =
            (y >= top && y - top < thickness) || (y <= bottom && bottom - y < thickness);
        for x in 0..width {
            let vertical =
                (x >= left && x - left < thickness) || (x <= right && right - x < thickness);
            let on =
                (horizontal && x >= left && x <= right) || (vertical && y >= top && y <= bottom);
            if on {
                let pixel = image.get_pixel_mut(x, y);
                for channel in 0..4 {
                    let value = f32::from(pixel[channel]);
                    pixel[channel] = (value + (255.0 - value) * 0.6).round() as u8;
                }
            }
        }
    }
}

fn camera_right(forward: Vec3) -> Vec3 {
    let right = forward.cross(Vec3::Y);
    if right.length_squared() < 1e-9 {
        Vec3::X
    } else {
        right.normalize()
    }
}

/// Fits the given points (metres) into the view from the orbit angles.
pub fn fit_camera_points(
    points: &[Vec3],
    lo: Vec3,
    hi: Vec3,
    aspect: f32,
    view: View,
    fov_y: f32,
) -> CameraFit {
    let view = view.clamped();
    let center = (lo + hi) * 0.5;
    let direction = view.direction();
    let forward = -direction;
    let right = camera_right(forward);
    let up = right.cross(forward);
    let tan_y = (fov_y.to_radians() * 0.5).tan();
    let tan_x = tan_y * aspect.max(0.01);
    let mut distance = 0.0_f32;
    for point in points {
        let offset = *point - center;
        let depth_offset = offset.dot(forward);
        distance = distance
            .max(offset.dot(right).abs() / tan_x - depth_offset)
            .max(offset.dot(up).abs() / tan_y - depth_offset);
    }
    let distance = (distance * FRAME_MARGIN).max(0.05);
    let radius = (hi - lo).length() * 0.5;
    let z_near = (distance - radius * 1.05).max(0.005);
    let z_far = (distance + radius * 4.0).max(z_near + 0.05);
    let ortho_scale = ortho_scale(points, lo, hi, aspect, view);
    CameraFit {
        eye: center + direction * distance,
        target: center,
        z_near,
        z_far,
        distance,
        fov_y,
        orthographic: false,
        ortho_scale,
    }
}

fn ortho_scale(points: &[Vec3], lo: Vec3, hi: Vec3, aspect: f32, view: View) -> f32 {
    let center = (lo + hi) * 0.5;
    let direction = view.direction();
    let forward = -direction;
    let right = camera_right(forward);
    let up = right.cross(forward);
    let mut half_x = 0.0_f32;
    let mut half_y = 0.0_f32;
    for point in points {
        let offset = *point - center;
        half_x = half_x.max(offset.dot(right).abs());
        half_y = half_y.max(offset.dot(up).abs());
    }
    (half_x / aspect.max(0.01)).max(half_y) * 2.0 * FRAME_MARGIN
}

fn corners(lo: Vec3, hi: Vec3) -> [Vec3; 8] {
    [
        vec3(lo.x, lo.y, lo.z),
        vec3(hi.x, lo.y, lo.z),
        vec3(lo.x, hi.y, lo.z),
        vec3(hi.x, hi.y, lo.z),
        vec3(lo.x, lo.y, hi.z),
        vec3(hi.x, lo.y, hi.z),
        vec3(lo.x, hi.y, hi.z),
        vec3(hi.x, hi.y, hi.z),
    ]
}

fn room_view(
    points: &[Vec3],
    lo: Vec3,
    hi: Vec3,
    aspect: f32,
    view: View,
    fov_y: f32,
    ceiling_y: Option<f32>,
) -> CameraFit {
    let mut view = view.clamped();
    loop {
        let fit = fit_camera_points(points, lo, hi, aspect, view, fov_y);
        let Some(ceiling_y) = ceiling_y else {
            return fit;
        };
        if fit.eye.y <= ceiling_y - CEILING_CAMERA_CLEARANCE || view.pitch <= -85.0 {
            return fit;
        }
        view.pitch -= 1.0;
    }
}

#[allow(clippy::too_many_arguments)]
fn detail_camera(
    points: &[Vec3],
    lo: Vec3,
    hi: Vec3,
    aspect: f32,
    view: View,
    focus: Vec3,
    zoom: f32,
    ceiling_y: Option<f32>,
) -> CameraFit {
    let full = room_view(points, lo, hi, aspect, view, FOV_Y, ceiling_y);
    let distance = (full.distance / zoom.clamp(0.25, 8.0)).max(0.05);
    let radius = (hi - lo).length() * 0.5;
    let mut pitch = view.clamped().pitch;
    let mut eye = focus
        + View {
            yaw: view.yaw,
            pitch,
        }
        .direction()
            * distance;
    if let Some(ceiling_y) = ceiling_y {
        while eye.y > ceiling_y - CEILING_CAMERA_CLEARANCE && pitch > -85.0 {
            pitch -= 1.0;
            eye = focus
                + View {
                    yaw: view.yaw,
                    pitch,
                }
                .direction()
                    * distance;
        }
    }
    CameraFit {
        eye,
        target: focus,
        z_near: (distance - radius * 0.6).max(0.005),
        z_far: distance + radius * 2.0 + 0.05,
        distance,
        fov_y: FOV_Y,
        orthographic: false,
        ortho_scale: full.ortho_scale,
    }
}

/// The prepared scene: a temp GLB plus camera and lighting parameters for Bevy.
pub(crate) struct PreparedScene {
    pub temp_dir: PathBuf,
    pub glb_name: String,
    pub lo: Vec3,
    pub hi: Vec3,
    pub has_room: bool,
    pub environment_cubemap: Option<bevy::image::Image>,
    pub options: Options,
    pub camera: CameraFit,
    pub report: Report,
    pub cleanup_source: Option<PathBuf>,
}

impl Drop for PreparedScene {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.temp_dir);
        if let Some(path) = &self.cleanup_source {
            let _ = std::fs::remove_file(path);
        }
    }
}

fn point_m(p: [f64; 3]) -> Vec3 {
    vec3(
        p[0] as f32 * 0.001,
        p[1] as f32 * 0.001,
        p[2] as f32 * 0.001,
    )
}

fn node_point(node: &Node, p: [f64; 3]) -> [f64; 3] {
    let a = node.rotation.to_radians();
    let (s, c) = (a.sin(), a.cos());
    let x = p[0] * c + p[2] * s + node.position[0];
    let y = p[1] + node.position[1];
    let z = -p[0] * s + p[2] * c + node.position[2];
    [x, y, z]
}

fn has_room(scene: &Scene) -> bool {
    scene.nodes.iter().any(|node| {
        matches!(node.kind, NodeKind::Room)
            || ["piso", "pared", "techo", "floor", "wall", "ceiling", "room"]
                .iter()
                .any(|key| node.name.to_lowercase().contains(key))
    })
}

fn strip_ceiling(scene: &mut Scene) {
    for node in &mut scene.nodes {
        node.parts.retain(|part| {
            let name = part.panel.name.to_lowercase();
            !name.contains("techo") && !name.contains("ceiling")
        });
    }
}

struct BoundsInfo {
    points: Vec<Vec3>,
    lo: Vec3,
    hi: Vec3,
    room_lo: Option<Vec3>,
    room_hi: Option<Vec3>,
    triangles: usize,
}

fn scene_bounds(scene: &Scene) -> BoundsInfo {
    let mut all_points = Vec::new();
    let mut content_points = Vec::new();
    let mut all_lo = [f64::MAX; 3];
    let mut all_hi = [f64::MIN; 3];
    let mut content_lo = [f64::MAX; 3];
    let mut content_hi = [f64::MIN; 3];
    let mut room_lo = [f64::MAX; 3];
    let mut room_hi = [f64::MIN; 3];
    let mut has_room_node = false;
    let mut triangles = 0usize;

    for node in &scene.nodes {
        let is_room = matches!(node.kind, NodeKind::Room)
            || ["piso", "pared", "techo", "floor", "wall", "ceiling", "room"]
                .iter()
                .any(|key| node.name.to_lowercase().contains(key));
        if is_room {
            has_room_node = true;
        }
        let built = if node.parts.is_empty() {
            None
        } else {
            Some(mesh::build(&node.parts, |_| false))
        };
        if let Some(mesh) = &built {
            triangles += mesh.indices.len() / 3;
            let step = (mesh.vertices.len() / 40_000).max(1);
            for v in mesh.vertices.iter().step_by(step) {
                let p = node_point(node, [v.pos[0] as f64, v.pos[1] as f64, v.pos[2] as f64]);
                let pm = point_m(p);
                all_points.push(pm);
                if !is_room {
                    content_points.push(pm);
                }
                for k in 0..3 {
                    all_lo[k] = all_lo[k].min(p[k]);
                    all_hi[k] = all_hi[k].max(p[k]);
                    if is_room {
                        room_lo[k] = room_lo[k].min(p[k]);
                        room_hi[k] = room_hi[k].max(p[k]);
                    } else {
                        content_lo[k] = content_lo[k].min(p[k]);
                        content_hi[k] = content_hi[k].max(p[k]);
                    }
                }
            }
        }
        for (furniture, frame) in &node.hardware {
            for i in 0..8 {
                let local: [f64; 3] = std::array::from_fn(|k| {
                    if i >> k & 1 == 0 {
                        furniture.lo[k]
                    } else {
                        furniture.hi[k]
                    }
                });
                let p = node_point(node, frame.apply(local));
                let pm = point_m(p);
                all_points.push(pm);
                if !is_room {
                    content_points.push(pm);
                }
                for k in 0..3 {
                    all_lo[k] = all_lo[k].min(p[k]);
                    all_hi[k] = all_hi[k].max(p[k]);
                    if is_room {
                        room_lo[k] = room_lo[k].min(p[k]);
                        room_hi[k] = room_hi[k].max(p[k]);
                    } else {
                        content_lo[k] = content_lo[k].min(p[k]);
                        content_hi[k] = content_hi[k].max(p[k]);
                    }
                }
            }
        }
    }
    if all_lo[0] > all_hi[0] {
        return BoundsInfo {
            points: Vec::new(),
            lo: Vec3::ZERO,
            hi: Vec3::ZERO,
            room_lo: None,
            room_hi: None,
            triangles: 0,
        };
    }
    let full_lo = point_m(all_lo);
    let full_hi = point_m(all_hi);
    let use_content = !content_points.is_empty();
    let lo = if use_content {
        point_m(content_lo)
    } else {
        full_lo
    };
    let hi = if use_content {
        point_m(content_hi)
    } else {
        full_hi
    };
    let points = if use_content {
        content_points
    } else {
        all_points
    };
    let room_lo = has_room_node.then_some(point_m(room_lo));
    let room_hi = has_room_node.then_some(point_m(room_hi));
    if points.is_empty() {
        let mut corners_dummy = Vec::new();
        for c in corners(lo, hi) {
            corners_dummy.push(c);
        }
        return BoundsInfo {
            points: corners_dummy,
            lo,
            hi,
            room_lo,
            room_hi,
            triangles,
        };
    }
    BoundsInfo {
        points,
        lo,
        hi,
        room_lo,
        room_hi,
        triangles,
    }
}

fn load_scene(source: &Path, options: &Options) -> Result<(Scene, bool), String> {
    let text = std::fs::read_to_string(source).map_err(|e| format!("{}: {e}", source.display()))?;
    let ext = source
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    if ext == design::PROJECT_EXT {
        let assembly = Assembly::load(&text).map_err(|e| format!("{}: {e}", source.display()))?;
        if options.open_doors > 0.0 || options.open_drawers > 0.0 {
            let part = assembly.to_part_project("Render")?;
            let mut parts = design::build(&part)?;
            apply_opening(&mut parts, &part, options.open_doors, options.open_drawers);
            let mut scene = Scene::from_parts(Some(&part), &parts, "Render");
            let room = has_room(&scene);
            if !options.ceiling {
                strip_ceiling(&mut scene);
            }
            return Ok((scene, room));
        }
        let mut scene = Scene::from_assembly(&assembly)?;
        let room = has_room(&scene);
        if !options.ceiling {
            strip_ceiling(&mut scene);
        }
        Ok((scene, room))
    } else {
        let project = Project::load(&text).map_err(|e| format!("{}: {e}", source.display()))?;
        let mut parts = design::build(&project)?;
        apply_opening(
            &mut parts,
            &project,
            options.open_doors,
            options.open_drawers,
        );
        let mut scene = Scene::from_parts(Some(&project), &parts, &project.name);
        let room = has_room(&scene);
        if !options.ceiling {
            strip_ceiling(&mut scene);
        }
        Ok((scene, room))
    }
}

fn prepare_scene(
    source: &Path,
    options: &Options,
    cleanup_source: bool,
) -> Result<PreparedScene, String> {
    let environment_cubemap = match options.environment.as_deref() {
        Some(path) => Some(bevy_scene::load_environment_cubemap(path, 128)?),
        None => None,
    };
    let (scene, room) = load_scene(source, options)?;
    let info = scene_bounds(&scene);
    let BoundsInfo {
        points,
        lo,
        hi,
        room_lo,
        room_hi,
        triangles,
    } = info;
    if points.is_empty() {
        return Err("the project has no 3D parts".into());
    }
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let temp_dir = std::env::temp_dir().join(format!(
        "cabinetcraft-render-{}-{nanos}",
        std::process::id()
    ));
    std::fs::create_dir_all(&temp_dir).map_err(|e| format!("{}: {e}", temp_dir.display()))?;
    let glb_name = "scene.glb".to_string();
    let glb_path = temp_dir.join(&glb_name);
    if let Err(e) = gltf::save_glb(&glb_path, &scene) {
        let _ = std::fs::remove_dir_all(&temp_dir);
        return Err(e);
    }
    let (materials, textures, glb_triangles) = glb_stats(&glb_path).unwrap_or((0, 0, 0));
    let width = options.width.max(2) as f32;
    let height = options.height.max(2) as f32;
    let aspect = width / height;
    let ceiling_y = if room {
        Some(hi.y)
    } else if options.ceiling {
        Some((hi.y + 0.2).max(lo.y + 2.4))
    } else {
        None
    };
    let fit = match options.preset {
        Preset::Front => {
            let fit = fit_camera_points(
                &points,
                lo,
                hi,
                aspect,
                View {
                    yaw: 0.0,
                    pitch: 0.0,
                },
                FRONT_FOV_Y,
            );
            CameraFit {
                orthographic: options.projection == Projection::Orthographic,
                ..fit
            }
        }
        Preset::Detail => {
            let view = if options.view == View::default() {
                View {
                    yaw: 24.0,
                    pitch: 10.0,
                }
            } else {
                options.view
            };
            let focus = options
                .target
                .map(|t| vec3(t[0], t[1], t[2]) / 1000.0)
                .unwrap_or(vec3(
                    lo.x + (hi.x - lo.x) * 0.7,
                    lo.y + (hi.y - lo.y) * 0.45,
                    hi.z,
                ));
            let fit = detail_camera(
                &points,
                lo,
                hi,
                aspect,
                view,
                focus,
                options.zoom,
                ceiling_y,
            );
            CameraFit {
                orthographic: options.projection == Projection::Orthographic,
                ..fit
            }
        }
        Preset::ThreeQuarter => {
            let fit = room_view(&points, lo, hi, aspect, options.view, FOV_Y, ceiling_y);
            CameraFit {
                orthographic: options.projection == Projection::Orthographic,
                ..fit
            }
        }
    };
    let mut fit = fit;
    if room && let (Some(rlo), Some(rhi)) = (room_lo, room_hi) {
        let margin = 0.28_f32;
        let x0 = rlo.x + margin;
        let x1 = (rhi.x - margin).max(x0);
        let z0 = rlo.z + margin;
        let z1 = (rhi.z - margin).max(z0);
        let y0 = rlo.y + margin;
        let y1 = (rhi.y - margin).max(y0);
        fit.eye.x = fit.eye.x.clamp(x0, x1);
        fit.eye.y = fit.eye.y.clamp(y0, y1);
        fit.eye.z = fit.eye.z.clamp(z0, z1);
        fit.distance = (fit.eye - fit.target).length().max(0.05);
    }
    let report_bounds = ([lo.x, lo.y, lo.z], [hi.x, hi.y, hi.z]);
    let parts = scene.nodes.iter().map(|n| n.parts.len()).sum::<usize>()
        + scene.nodes.iter().map(|n| n.hardware.len()).sum::<usize>();
    let cleanup = cleanup_source.then(|| source.to_path_buf());
    Ok(PreparedScene {
        temp_dir,
        glb_name,
        lo,
        hi,
        has_room: room,
        environment_cubemap,
        options: options.clone(),
        camera: fit,
        report: Report {
            parts,
            triangles: glb_triangles.max(triangles),
            materials,
            textures,
            bounds: report_bounds,
        },
        cleanup_source: cleanup,
    })
}

fn glb_stats(path: &Path) -> Result<(usize, usize, usize), String> {
    let data = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    if data.len() < 20 {
        return Err("glb too small".into());
    }
    let len = u32::from_le_bytes([data[12], data[13], data[14], data[15]]) as usize;
    let end = (20 + len).min(data.len());
    let json: serde_json::Value =
        serde_json::from_slice(&data[20..end]).map_err(|e| format!("glb json: {e}"))?;
    let materials = json["materials"].as_array().map_or(0, Vec::len);
    let textures = json["images"].as_array().map_or(0, Vec::len);
    let accessors = json["accessors"].as_array();
    let mut triangles = 0usize;
    if let Some(meshes) = json["meshes"].as_array() {
        for mesh in meshes {
            if let Some(primitives) = mesh["primitives"].as_array() {
                for primitive in primitives {
                    let count = primitive["indices"]
                        .as_u64()
                        .and_then(|index| accessors.and_then(|list| list.get(index as usize)))
                        .and_then(|accessor| accessor["count"].as_u64())
                        .or_else(|| {
                            primitive["attributes"]["POSITION"]
                                .as_u64()
                                .and_then(|index| {
                                    accessors.and_then(|list| list.get(index as usize))
                                })
                                .and_then(|accessor| accessor["count"].as_u64())
                        })
                        .unwrap_or(0);
                    triangles += count as usize / 3;
                }
            }
        }
    }
    Ok((materials, textures, triangles))
}

/// Renders `source` into `output` (PNG) using Bevy.
pub fn render(source: &Path, output: &Path, options: &Options) -> Result<Report, String> {
    let prepared = prepare_scene(source, options, false)?;
    bevy_scene::render_png(&prepared, output)?;
    Ok(prepared.report.clone())
}

/// Opens the interactive realistic Bevy viewer for `source`; blocks until its window closes.
pub fn view(source: &Path, cleanup_source: bool) -> Result<(), String> {
    let options = Options::default();
    let prepared = prepare_scene(source, &options, cleanup_source)?;
    bevy_scene::run_viewer(prepared)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn white_balance_is_neutral_at_6500k_and_warm_below() {
        let neutral = white_balance_gains(6500);
        assert!(neutral.iter().all(|g| (g - 1.0).abs() < 1e-6));
        let warm = white_balance_gains(3200);
        assert!(warm[0] < 1.0 && warm[1] == 1.0 && warm[2] > 1.0);
    }

    #[test]
    fn tone_neutral_leaves_pixels() {
        let tone = Tone::neutral();
        assert!(tone.is_neutral());
        assert_eq!(tone.apply([10, 20, 30]), [10, 20, 30]);
        let brighter = Tone::new(1.0, 6500);
        assert!(brighter.apply([100, 100, 100])[0] > 100);
    }

    #[test]
    fn safe_frame_rect_is_inside_the_image() {
        let (l, t, r, b) = safe_frame_rect(1000, 500);
        assert_eq!((l, t, r, b), (50, 25, 949, 474));
        let mut img = image::RgbaImage::from_pixel(40, 20, image::Rgba([0, 0, 0, 255]));
        draw_safe_frame(&mut img);
        assert!(img.get_pixel(2, 1)[0] > 0);
        assert_eq!(img.get_pixel(20, 10)[0], 0);
    }

    #[test]
    fn camera_fits_the_bounds() {
        let lo = vec3(0.0, 0.0, 0.0);
        let hi = vec3(2.0, 1.0, 1.0);
        let view = View {
            yaw: 0.0,
            pitch: 0.0,
        };
        let fit = fit_camera_points(&corners(lo, hi), lo, hi, 1.6, view, FOV_Y);
        assert!(fit.eye.z > hi.z);
        assert!(fit.distance > 1.0);
        let target = (lo + hi) * 0.5;
        assert!((fit.target - target).length() < 1e-5);
    }
    #[test]
    fn loads_the_example_part_and_prepares_a_glb() {
        let path =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/kitchen/kitchen.dcraft");
        let options = Options {
            width: 64,
            height: 64,
            ..Default::default()
        };
        let (scene, room) = load_scene(&path, &options).unwrap();
        assert!(scene.nodes.iter().any(|node| !node.parts.is_empty()));
        assert!(!room);
        let info = scene_bounds(&scene);
        assert!(info.triangles > 0);
        assert!(info.hi.x > info.lo.x && info.hi.y > info.lo.y);
        let prepared = prepare_scene(&path, &options, false).unwrap();
        let dir = prepared.temp_dir.clone();
        assert!(dir.join(&prepared.glb_name).is_file());
        assert!(prepared.report.triangles > 0);
        assert!(prepared.report.materials >= 1);
        drop(prepared);
        assert!(
            !dir.exists(),
            "temporary scene directory is removed on drop"
        );
    }
    #[test]
    fn custom_ldr_environment_converts_to_a_cubemap() {
        let dir = std::env::temp_dir().join(format!(
            "cabinetcraft-env-test-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("pano.png");
        let img = image::RgbImage::from_pixel(16, 8, image::Rgb([200, 150, 100]));
        img.save(&path).unwrap();
        let cube = bevy_scene::load_environment_cubemap(&path, 8).unwrap();
        assert_eq!(cube.texture_descriptor.size.width, 8);
        assert_eq!(cube.texture_descriptor.size.depth_or_array_layers, 6);
        assert!(cube.data.is_some());
        let missing = bevy_scene::load_environment_cubemap(&dir.join("missing.png"), 8);
        assert!(missing.is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
