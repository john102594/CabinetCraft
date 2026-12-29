//! Render a .cabprt part (or legacy .dcraft) to PNG with three-d (OpenGL).
//!
//! This is intentionally independent from the design viewport (wgpu): the render
//! helper runs in its own process, uses an invisible winit window and an offscreen
//! render target, then writes a PNG. Materials are grouped from the same
//! design::build + mesh::build pipeline the other adapters use.
//!
//! An optional equirectangular environment (PNG, JPEG, WebP or Radiance HDR `.hdr`) replaces the
//! procedural studio dome as the image-based light. The panorama is converted to a cube map on the
//! CPU, so the conversion is deterministic and tested without a GPU, and three-d builds the
//! irradiance and prefilter maps from it. HDR images keep their float radiance, so highlights
//! above 1.0 reach the lighting and reflections instead of being clipped to 8-bit brightness. A
//! document without an environment keeps the studio dome and renders exactly as before.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use cabinetcraft_core::design::motion::{self, Motion};
use cabinetcraft_core::design::{self, Material, Part, Project};
use cabinetcraft_core::geom::Frame;
use cabinetcraft_core::mesh;
use cabinetcraft_core::model3d;
use cabinetcraft_core::render_doc::Projection;
use three_d::*;
use winit::dpi::LogicalSize;
use winit::event_loop::EventLoop;
use winit::window::WindowBuilder;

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
/// Minimum room height, mm.
const ROOM_MIN_HEIGHT: f32 = 2400.0;
/// Clearance between the tallest part and the ceiling, mm.
const ROOM_CLEARANCE: f32 = 200.0;
/// Keep the camera this far below the ceiling, mm.
const CEILING_CAMERA_CLEARANCE: f32 = 500.0;
/// Directional shadow map size, pixels.
const SHADOW_TEXTURE: u32 = 4096;
/// Internal supersampling factor for the default render.
pub const DEFAULT_SUPERSAMPLE: u32 = 3;
/// Cube map face size for the procedural studio environment.
const ENVIRONMENT_SIZE: u32 = 128;
/// Cube map face size for a loaded equirectangular environment. three-d prefilters the map at
/// 128 px, so 256 keeps the source sharper than the specular chain that consumes it.
pub const ENVIRONMENT_FACE_SIZE: u32 = 256;
/// Ambient light strength of the studio dome at the document's default environment intensity.
const AMBIENT_INTENSITY: f32 = 0.40;
/// Margin around the fitted silhouette, as a factor of the exact fit.
const FRAME_MARGIN: f32 = 1.05;
/// Default texture tile on parts, mm (length along the grain × width).
pub const DEFAULT_TEXTURE_TILE: [f32; 2] = [1000.0, 1000.0];
/// Safe-frame inset from each edge, as a fraction of the picture: 5 % keeps 90 % of the frame.
pub const SAFE_FRAME_INSET: f64 = 0.05;
/// Safe-frame outline thickness, pixels.
pub const SAFE_FRAME_THICKNESS: u32 = 2;
/// Opacity of the safe-frame outline over the picture.
pub const SAFE_FRAME_ALPHA: f32 = 0.6;

/// Orbit camera angles in degrees.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct View {
    /// Rotation around the vertical axis: 0 looks from the front (+Z), 90 from the right (+X).
    pub yaw: f32,
    /// Height above the floor: 0 is eye level, 90 is straight down.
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
    /// Clamps the pitch away from the pole, where an up vector of (0, 1, 0) degenerates.
    pub fn clamped(self) -> Self {
        Self {
            yaw: self.yaw.rem_euclid(360.0),
            pitch: self.pitch.clamp(-85.0, 85.0),
        }
    }

    /// Unit vector from the scene center towards the camera.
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
    /// Three-quarter orbit view fitted to the whole product.
    #[default]
    ThreeQuarter,
    /// Near-orthographic view from the front (+Z).
    Front,
    /// Closer perspective view around an optional target point.
    Detail,
}

/// Render parameters.
#[derive(Clone, Debug)]
pub struct Options {
    pub width: u32,
    pub height: u32,
    pub view: View,
    /// Cast a shadow from the key light.
    pub shadows: bool,
    /// Add the studio ceiling and its fill light.
    pub ceiling: bool,
    /// Render at this multiple of the output size and downscale (1 disables it).
    pub supersample: u32,
    /// Camera preset.
    pub preset: Preset,
    /// Focus point for the Detail preset, project millimetres.
    pub target: Option<[f32; 3]>,
    /// Detail zoom factor (1 keeps the fitted distance, 2 is twice as close).
    pub zoom: f32,
    /// Global door opening, 0 closed … 1 fully open.
    pub open_doors: f32,
    /// Global drawer opening, 0 closed … 1 fully open.
    pub open_drawers: f32,
    /// Camera projection; the render document defaults to perspective.
    pub projection: Projection,
    /// Exposure compensation in EV, applied to the final picture.
    pub exposure: f32,
    /// White balance in kelvin, applied to the final picture.
    pub white_balance: u32,
    /// Draws the 90 % safe frame over the final picture.
    pub safe_frame: bool,
    /// Equirectangular environment image (PNG, JPEG, WebP or `.hdr`); none keeps the procedural
    /// studio.
    pub environment: Option<PathBuf>,
    /// Multiplier on the image-based light, 0…4; 1 leaves the studio dome as it is.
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

/// Turns and slides the fronts of `parts` in place for the render: doors swing by `open_doors`,
/// drawers slide out by `open_drawers` (0 — closed, 1 — fully open). The project itself is not
/// changed; a part that cannot be moved (no frame) stays closed.
pub fn apply_opening(parts: &mut [Part], project: &Project, open_doors: f32, open_drawers: f32) {
    let open_doors = f64::from(open_doors).clamp(0.0, 1.0);
    let open_drawers = f64::from(open_drawers).clamp(0.0, 1.0);
    if open_doors <= 0.0 && open_drawers <= 0.0 {
        return;
    }
    // The same hinge models the GUI viewport uses tell a door which edge it turns about.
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
        // Turning the whole panel frame moves every vertex and normal the mesh builds from it.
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

/// What was rendered, for logs and tests.
#[derive(Clone, Debug)]
pub struct Report {
    pub parts: usize,
    pub triangles: usize,
    pub materials: usize,
    pub textures: usize,
    pub bounds: ([f32; 3], [f32; 3]),
}

/// One material's triangles, ready for a three-d mesh.
#[derive(Clone, Debug, Default)]
pub struct Group {
    pub material: String,
    pub positions: Vec<Vec3>,
    pub normals: Vec<Vec3>,
    pub uvs: Vec<Vec2>,
    pub indices: Vec<u32>,
}

/// Splits the mesh into one vertex/index buffer per panel material, in name order.
pub fn groups(parts: &[Part], mesh: &mesh::Mesh) -> Vec<Group> {
    let mut by_material: BTreeMap<String, Group> = BTreeMap::new();
    for tri in mesh.indices.as_chunks::<3>().0 {
        let Some(first) = mesh.vertices.get(tri[0] as usize) else {
            continue;
        };
        let Some(part) = parts.get(first.part as usize) else {
            continue;
        };
        let group = by_material
            .entry(part.panel.material.clone())
            .or_insert_with(|| Group {
                material: part.panel.material.clone(),
                ..Group::default()
            });
        let mut vertices = Vec::with_capacity(3);
        for &index in tri {
            let Some(v) = mesh.vertices.get(index as usize) else {
                vertices.clear();
                break;
            };
            vertices.push(v);
        }
        if vertices.len() != 3 {
            continue;
        }
        for v in vertices {
            group.indices.push(group.positions.len() as u32);
            group.positions.push(vec3(v.pos[0], v.pos[1], v.pos[2]));
            group
                .normals
                .push(vec3(v.normal[0], v.normal[1], v.normal[2]));
            group.uvs.push(vec2(v.uv[0], v.uv[1]));
        }
    }
    by_material.into_values().collect()
}

/// Bounding box of the grouped geometry, in project millimetres.
pub fn bounds<'a>(groups: impl IntoIterator<Item = &'a Group>) -> Option<(Vec3, Vec3)> {
    let mut lo = vec3(f32::MAX, f32::MAX, f32::MAX);
    let mut hi = vec3(f32::MIN, f32::MIN, f32::MIN);
    let mut any = false;
    for position in groups.into_iter().flat_map(|g| &g.positions) {
        lo = vec3(
            lo.x.min(position.x),
            lo.y.min(position.y),
            lo.z.min(position.z),
        );
        hi = vec3(
            hi.x.max(position.x),
            hi.y.max(position.y),
            hi.z.max(position.z),
        );
        any = true;
    }
    any.then_some((lo, hi))
}

/// Colour, roughness and metalness for a material name.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Look {
    pub albedo: Srgba,
    pub roughness: f32,
    pub metallic: f32,
}

/// Maps the project material names to a small board palette. Names are matched in
/// lower case, so "Taupe 18", "Blanco brillante" and "Mesada 40" all resolve.
pub fn material_look(material: &str) -> Look {
    let name = material.to_lowercase();
    let gloss = name.contains("brillante")
        || name.contains("brillo")
        || name.contains("gloss")
        || name.contains("lacado")
        || name.contains("laca");
    let satin = name.contains("satin") || name.contains("seda");
    let stone = name.contains("mesada")
        || name.contains("counter")
        || name.contains("granito")
        || name.contains("encimera")
        || name.contains("marmol")
        || name.contains("marble");
    let wood = name.contains("nogal")
        || name.contains("walnut")
        || name.contains("roble")
        || name.contains("oak")
        || name.contains("madera")
        || name.contains("cerezo")
        || name.contains("mallorca");
    let albedo = if name.contains("taupe") {
        Srgba::new(154, 132, 116, 255)
    } else if stone {
        Srgba::new(132, 130, 126, 255)
    } else if name.contains("nogal") || name.contains("walnut") {
        Srgba::new(92, 64, 44, 255)
    } else if wood {
        Srgba::new(176, 137, 92, 255)
    } else if name.contains("gris") || name.contains("gray") || name.contains("grey") {
        Srgba::new(146, 147, 146, 255)
    } else if name.contains("negro") || name.contains("black") {
        Srgba::new(44, 44, 45, 255)
    } else {
        // White and unknown materials: a warm off-white keeps the boards readable.
        Srgba::new(239, 238, 234, 255)
    };
    let roughness = if gloss {
        0.10
    } else if satin {
        0.28
    } else if stone {
        0.26
    } else if name.contains("taupe") {
        0.55
    } else if wood {
        0.46
    } else if name.contains("negro") || name.contains("black") {
        0.38
    } else {
        0.50
    };
    Look {
        albedo,
        roughness,
        metallic: 0.0,
    }
}

/// GGX roughness from a material's 0–100 % gloss: a fully matt board is 1.0, a mirror-like
/// lacquer floors at 0.06 so highlights stay finite. `gloss` 0 means the palette roughness.
pub fn gloss_roughness(gloss: f64) -> Option<f32> {
    (gloss > 0.0).then(|| (1.0 - (gloss / 100.0) as f32).clamp(0.06, 1.0))
}

/// Tile size in mm for a project material; invalid or missing sizes fall back to
/// the catalog default of 1000 × 1000 mm.
pub fn texture_tile(size: Option<[f64; 2]>) -> [f32; 2] {
    match size {
        Some([along, across]) if along > 0.0 && across > 0.0 => [along as f32, across as f32],
        _ => DEFAULT_TEXTURE_TILE,
    }
}

/// Scales millimetre UVs into tile repeats. The mesh keeps UVs in mm so every
/// panel shares the same grain grid; the GPU wants repeats.
pub fn tile_uvs(uvs: &[Vec2], tile: [f32; 2]) -> Vec<Vec2> {
    let tile = vec2(tile[0].max(1.0), tile[1].max(1.0));
    uvs.iter()
        .map(|uv| vec2(uv.x / tile.x, uv.y / tile.y))
        .collect()
}

/// Resolves a project texture reference: relative paths are relative to the
/// .cabprt file (legacy .dcraft), absolute paths are used as they are.
pub fn texture_path(project_dir: &Path, reference: &str) -> PathBuf {
    let path = Path::new(reference);
    if path.is_absolute() {
        path.to_path_buf()
    } else {
        project_dir.join(path)
    }
}

/// Finds the project material with the given name (panel materials store the name).
pub fn find_material<'a>(project: &'a Project, name: &str) -> Option<&'a Material> {
    project
        .materials
        .iter()
        .find(|material| material.name == name)
}

/// A CPU albedo texture with linear filtering, mipmaps and repeat wrapping.
pub fn rgba_texture(name: &str, width: u32, height: u32, rgba: Vec<u8>) -> CpuTexture {
    CpuTexture {
        name: name.to_owned(),
        data: TextureData::RgbaU8(rgba.as_chunks::<4>().0.to_vec()),
        width,
        height,
        min_filter: Interpolation::Linear,
        mag_filter: Interpolation::Linear,
        mipmap: Some(Mipmap {
            filter: Interpolation::Linear,
            max_levels: u32::MAX,
            max_ratio: 8,
        }),
        wrap_s: Wrapping::Repeat,
        wrap_t: Wrapping::Repeat,
    }
}

/// Decodes a PNG/JPEG/WebP image into a repeatable albedo texture.
pub fn decode_albedo(bytes: &[u8], name: &str) -> Result<CpuTexture, String> {
    let image = image::load_from_memory(bytes).map_err(|e| format!("{name}: {e}"))?;
    let image = image.to_rgba8();
    let (width, height) = image.dimensions();
    Ok(rgba_texture(name, width, height, image.into_raw()))
}

/// Loads an albedo texture from disk.
pub fn load_albedo(path: &Path) -> Result<CpuTexture, String> {
    let bytes = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    decode_albedo(&bytes, &path.display().to_string())
}

/// An equirectangular environment image: RGBA8, row 0 at the zenith, longitude wrapped at ±180°.
#[derive(Clone, Debug, PartialEq)]
pub struct Equirectangular {
    pub width: u32,
    pub height: u32,
    /// Row-major RGBA8, `width * height * 4` bytes, the layout the `image` crate decodes.
    pub rgba: Vec<u8>,
}

impl Equirectangular {
    /// Checks that the buffer matches the dimensions instead of letting the sampler read past it.
    pub fn new(width: u32, height: u32, rgba: Vec<u8>) -> Result<Self, String> {
        if width == 0 || height == 0 {
            return Err("environment: the image is empty".into());
        }
        let expected = width as usize * height as usize * 4;
        if rgba.len() != expected {
            return Err(format!(
                "environment: expected {expected} RGBA bytes for {width} × {height}, got {}",
                rgba.len()
            ));
        }
        Ok(Self {
            width,
            height,
            rgba,
        })
    }

    /// A decoded image; its rows are already top-down, which is the panorama's convention.
    pub fn from_rgba(image: &image::RgbaImage) -> Self {
        let (width, height) = image.dimensions();
        Self {
            width,
            height,
            rgba: image.as_raw().clone(),
        }
    }
}

/// An equirectangular HDR environment: linear-light RGB floats, row 0 at the zenith, longitude
/// wrapped at ±180°. Radiance `.hdr` images decode here so highlights stay brighter than 1.0 for
/// the image-based light instead of being clipped by an 8-bit stage.
#[derive(Clone, Debug, PartialEq)]
pub struct HdrEquirectangular {
    pub width: u32,
    pub height: u32,
    /// Row-major RGB radiance, `width * height` texels.
    pub rgb: Vec<[f32; 3]>,
}

impl HdrEquirectangular {
    /// Checks that the texel count matches the dimensions before the sampler reads it.
    pub fn new(width: u32, height: u32, rgb: Vec<[f32; 3]>) -> Result<Self, String> {
        if width == 0 || height == 0 {
            return Err("environment: the image is empty".into());
        }
        let expected = width as usize * height as usize;
        if rgb.len() != expected {
            return Err(format!(
                "environment: expected {expected} RGB texels for {width} × {height}, got {}",
                rgb.len()
            ));
        }
        Ok(Self { width, height, rgb })
    }

    /// A decoded float image; its rows are already top-down, which is the panorama's convention.
    pub fn from_rgb32f(image: &image::Rgb32FImage) -> Self {
        let (width, height) = image.dimensions();
        Self {
            width,
            height,
            rgb: image.pixels().map(|pixel| pixel.0).collect(),
        }
    }
}

/// A decoded equirectangular environment: 8-bit display-referred texels or float HDR radiance.
#[derive(Clone, Debug, PartialEq)]
pub enum EnvironmentImage {
    Ldr(Equirectangular),
    Hdr(HdrEquirectangular),
}

/// Faces in the order three-d expects them: +X, -X, +Y, -Y, +Z, -Z.
const CUBE_SIDES: [CubeSide; 6] = [
    CubeSide::Right,
    CubeSide::Left,
    CubeSide::Top,
    CubeSide::Bottom,
    CubeSide::Front,
    CubeSide::Back,
];

/// One RGBA texel with horizontal wrap and vertical clamp: longitude wraps, the poles do not.
fn environment_texel(image: &Equirectangular, x: i64, y: i64) -> [u8; 4] {
    let width = i64::from(image.width);
    let height = i64::from(image.height);
    let x = x.rem_euclid(width) as usize;
    let y = y.clamp(0, height - 1) as usize;
    let at = (y * width as usize + x) * 4;
    [
        image.rgba[at],
        image.rgba[at + 1],
        image.rgba[at + 2],
        image.rgba[at + 3],
    ]
}

/// Samples a panorama along `direction` with bilinear filtering: +X is the middle of the picture
/// and +Y is its top row. The cube conversion below uses the same mapping for every face.
pub fn sample_equirectangular(image: &Equirectangular, direction: Vec3) -> [u8; 4] {
    let length = direction.magnitude();
    if !length.is_finite() || length < 1e-9 {
        return [0, 0, 0, 255];
    }
    let d = direction / length;
    let latitude = d.y.clamp(-1.0, 1.0).asin();
    let longitude = d.z.atan2(d.x);
    let u = (0.5 + longitude / std::f32::consts::TAU) * image.width as f32 - 0.5;
    let v = (0.5 - latitude / std::f32::consts::PI) * image.height as f32 - 0.5;
    let x0 = u.floor();
    let y0 = v.floor();
    let fx = u - x0;
    let fy = v - y0;
    let (x0, y0) = (x0 as i64, y0 as i64);
    let corners = [
        environment_texel(image, x0, y0),
        environment_texel(image, x0, y0 + 1),
        environment_texel(image, x0 + 1, y0),
        environment_texel(image, x0 + 1, y0 + 1),
    ];
    // Bilinear: the two rows first, then the blend between them.
    std::array::from_fn(|channel| {
        let top = f32::from(corners[0][channel]) * (1.0 - fx) + f32::from(corners[2][channel]) * fx;
        let bottom =
            f32::from(corners[1][channel]) * (1.0 - fx) + f32::from(corners[3][channel]) * fx;
        (top * (1.0 - fy) + bottom * fy).round().clamp(0.0, 255.0) as u8
    })
}

/// One cube-map face, row 0 at the top of the face, sampled from the panorama.
fn panorama_face(image: &Equirectangular, side: CubeSide, size: u32) -> Vec<[u8; 4]> {
    let size = size.max(1);
    (0..size * size)
        .map(|index| {
            let x = index % size;
            let y = index / size;
            let u = 2.0 * (x as f32 + 0.5) / size as f32 - 1.0;
            let v = 2.0 * (y as f32 + 0.5) / size as f32 - 1.0;
            sample_equirectangular(image, cube_direction(side, u, v))
        })
        .collect()
}

/// The six faces of the panorama in three-d's order: right, left, top, bottom, front, back.
/// The conversion is pure: the same image and size always produce the same texels.
pub fn equirectangular_to_cube(image: &Equirectangular, size: u32) -> [Vec<[u8; 4]>; 6] {
    CUBE_SIDES.map(|side| panorama_face(image, side, size))
}

/// One HDR texel with horizontal wrap and vertical clamp; non-finite or negative radiance is
/// cleaned so a corrupt pixel cannot poison the lighting.
fn hdr_environment_texel(image: &HdrEquirectangular, x: i64, y: i64) -> [f32; 4] {
    let width = i64::from(image.width);
    let height = i64::from(image.height);
    let x = x.rem_euclid(width) as usize;
    let y = y.clamp(0, height - 1) as usize;
    let [r, g, b] = image.rgb[y * width as usize + x];
    [
        if r.is_finite() { r.max(0.0) } else { 0.0 },
        if g.is_finite() { g.max(0.0) } else { 0.0 },
        if b.is_finite() { b.max(0.0) } else { 0.0 },
        1.0,
    ]
}

/// Samples a float panorama along `direction` with bilinear filtering in linear light. The
/// mapping matches the 8-bit sampler: +X is the middle of the picture and +Y is its top row.
pub fn sample_hdr_equirectangular(image: &HdrEquirectangular, direction: Vec3) -> [f32; 4] {
    let length = direction.magnitude();
    if !length.is_finite() || length < 1e-9 {
        return [0.0, 0.0, 0.0, 1.0];
    }
    let d = direction / length;
    let latitude = d.y.clamp(-1.0, 1.0).asin();
    let longitude = d.z.atan2(d.x);
    let u = (0.5 + longitude / std::f32::consts::TAU) * image.width as f32 - 0.5;
    let v = (0.5 - latitude / std::f32::consts::PI) * image.height as f32 - 0.5;
    let x0 = u.floor();
    let y0 = v.floor();
    let fx = u - x0;
    let fy = v - y0;
    let (x0, y0) = (x0 as i64, y0 as i64);
    let corners = [
        hdr_environment_texel(image, x0, y0),
        hdr_environment_texel(image, x0, y0 + 1),
        hdr_environment_texel(image, x0 + 1, y0),
        hdr_environment_texel(image, x0 + 1, y0 + 1),
    ];
    std::array::from_fn(|channel| {
        let top = corners[0][channel] * (1.0 - fx) + corners[2][channel] * fx;
        let bottom = corners[1][channel] * (1.0 - fx) + corners[3][channel] * fx;
        top * (1.0 - fy) + bottom * fy
    })
}

/// One HDR cube-map face, row 0 at the top of the face, sampled from the panorama.
fn hdr_panorama_face(image: &HdrEquirectangular, side: CubeSide, size: u32) -> Vec<[f32; 4]> {
    let size = size.max(1);
    (0..size * size)
        .map(|index| {
            let x = index % size;
            let y = index / size;
            let u = 2.0 * (x as f32 + 0.5) / size as f32 - 1.0;
            let v = 2.0 * (y as f32 + 0.5) / size as f32 - 1.0;
            sample_hdr_equirectangular(image, cube_direction(side, u, v))
        })
        .collect()
}

/// The six float cube-map faces of an HDR panorama in three-d's side order.
pub fn hdr_equirectangular_to_cube(image: &HdrEquirectangular, size: u32) -> [Vec<[f32; 4]>; 6] {
    CUBE_SIDES.map(|side| hdr_panorama_face(image, side, size))
}

/// Decodes PNG, JPEG or WebP bytes into an 8-bit panorama; an undecodable file is reported by
/// name.
pub fn decode_environment(bytes: &[u8], name: &str) -> Result<Equirectangular, String> {
    match decode_panorama(bytes, name)? {
        EnvironmentImage::Ldr(image) => Ok(image),
        EnvironmentImage::Hdr(_) => Err(format!(
            "environment {name}: an HDR image needs the panorama loader"
        )),
    }
}

/// Decodes PNG, JPEG, WebP or Radiance HDR bytes into a panorama. Float HDR images stay in linear
/// radiance; the other formats keep their 8-bit RGBA texels.
pub fn decode_panorama(bytes: &[u8], name: &str) -> Result<EnvironmentImage, String> {
    let image = image::load_from_memory(bytes).map_err(|e| format!("environment {name}: {e}"))?;
    match image {
        image::DynamicImage::ImageRgb32F(_) | image::DynamicImage::ImageRgba32F(_) => Ok(
            EnvironmentImage::Hdr(HdrEquirectangular::from_rgb32f(&image.to_rgb32f())),
        ),
        _ => Ok(EnvironmentImage::Ldr(Equirectangular::from_rgba(
            &image.to_rgba8(),
        ))),
    }
}

/// Loads an equirectangular environment from disk; the error names the file.
pub fn load_environment(path: &Path) -> Result<EnvironmentImage, String> {
    let bytes = std::fs::read(path).map_err(|e| format!("environment {}: {e}", path.display()))?;
    decode_panorama(&bytes, &path.display().to_string())
}

/// Ambient (image-based) light strength: the studio dome's level scaled by the document's
/// environment intensity, so the default 1 leaves the studio unchanged.
pub fn ambient_intensity(environment_intensity: f32) -> f32 {
    AMBIENT_INTENSITY * environment_intensity.clamp(0.0, 4.0)
}

/// Resolved appearance for one grouped material.
struct Surface {
    look: Look,
    texture: Option<CpuTexture>,
    tile: [f32; 2],
    /// Component UVs are already normalised 0..1; panel UVs are millimetres.
    normalized_uv: bool,
    metallic_roughness: Option<CpuTexture>,
    transparent: bool,
}

/// Palette plus project texture for a material name.
fn surface(project: &Project, project_dir: &Path, name: &str) -> Surface {
    let mut look = material_look(name);
    let Some(material) = find_material(project, name) else {
        return Surface {
            look,
            texture: None,
            tile: DEFAULT_TEXTURE_TILE,
            normalized_uv: false,
            metallic_roughness: None,
            transparent: false,
        };
    };
    // The library and the project carry the board's real colour; the name palette
    // is only the fallback for materials that do not name one.
    if let Some([r, g, b]) = material.color {
        look.albedo = Srgba::new(r, g, b, 255);
    }
    // An explicit finish percentage in the material library overrides the name palette;
    // materials without one keep the palette roughness.
    if let Some(roughness) = gloss_roughness(material.gloss) {
        look.roughness = roughness;
    }
    let tile = texture_tile(material.texture_size);
    let Some(reference) = material.texture.as_deref() else {
        return Surface {
            look,
            texture: None,
            tile,
            normalized_uv: false,
            metallic_roughness: None,
            transparent: false,
        };
    };
    let path = texture_path(project_dir, reference);
    match load_albedo(&path) {
        Ok(texture) => Surface {
            // The palette still tints the scan a little, the way a base colour
            // multiplies an albedo map in a PBR material.
            look: Look {
                albedo: texture_tint(look),
                ..look
            },
            texture: Some(texture),
            tile,
            normalized_uv: false,
            metallic_roughness: None,
            transparent: false,
        },
        Err(error) => {
            eprintln!("cabinetcraft-render: texture for \"{name}\" skipped: {error}");
            Surface {
                look,
                texture: None,
                tile,
                normalized_uv: false,
                metallic_roughness: None,
                transparent: false,
            }
        }
    }
}

/// Blend of white and the palette colour applied to a scanned texture. The
/// tint is deliberately gentle: white boards stay white while pale oak scans
/// gain a little warmth and density.
fn texture_tint(look: Look) -> Srgba {
    const TINT: f32 = 0.18;
    let channel = |base: u8| {
        (255.0 * (1.0 - TINT) + base as f32 * TINT)
            .round()
            .clamp(0.0, 255.0) as u8
    };
    Srgba::new(
        channel(look.albedo.r),
        channel(look.albedo.g),
        channel(look.albedo.b),
        255,
    )
}

/// A drawable piece: geometry grouped by material or component primitive, with its appearance.
struct Piece {
    group: Group,
    surface: Surface,
}

fn hardware_surface() -> Surface {
    Surface {
        look: Look {
            albedo: Srgba::new(158, 163, 173, 255),
            roughness: 0.6,
            metallic: 0.0,
        },
        texture: None,
        tile: DEFAULT_TEXTURE_TILE,
        normalized_uv: true,
        metallic_roughness: None,
        transparent: false,
    }
}

fn component_texture(textures: &[model3d::Texture], index: Option<usize>) -> Option<CpuTexture> {
    let texture = textures.get(index?)?;
    match decode_albedo(&texture.bytes, &texture.name) {
        Ok(decoded) => Some(decoded),
        Err(error) => {
            eprintln!(
                "cabinetcraft-render: component texture \"{}\" skipped: {error}",
                texture.name
            );
            None
        }
    }
}

fn component_surface(material: &model3d::Material, textures: &[model3d::Texture]) -> Surface {
    let alpha = (material.base_color[3].clamp(0.0, 1.0) * 255.0).round() as u8;
    let texture = component_texture(textures, material.base_color_texture);
    let metallic_roughness = component_texture(textures, material.metallic_roughness_texture);
    let transparent = material.alpha_mode == model3d::AlphaMode::Blend || alpha < 255;
    Surface {
        look: Look {
            albedo: Srgba::new(
                material.solid_color[0],
                material.solid_color[1],
                material.solid_color[2],
                alpha,
            ),
            roughness: material.roughness.clamp(0.0, 1.0) as f32,
            metallic: material.metallic.clamp(0.0, 1.0) as f32,
        },
        texture,
        tile: DEFAULT_TEXTURE_TILE,
        normalized_uv: true,
        metallic_roughness,
        transparent,
    }
}

fn transform_primitive(group_name: &str, primitive: &model3d::Primitive, frame: Frame) -> Group {
    let positions = primitive
        .positions
        .iter()
        .map(|p| {
            let w = frame.apply(p.map(f64::from));
            vec3(w[0] as f32, w[1] as f32, w[2] as f32)
        })
        .collect();
    let normals = primitive
        .normals
        .iter()
        .map(|n| {
            let w = frame.dir(n.map(f64::from));
            let len = (w[0] * w[0] + w[1] * w[1] + w[2] * w[2]).sqrt();
            if len < 1e-12 {
                vec3(0.0, 1.0, 0.0)
            } else {
                vec3(
                    (w[0] / len) as f32,
                    (w[1] / len) as f32,
                    (w[2] / len) as f32,
                )
            }
        })
        .collect();
    let uvs = primitive.uvs.iter().map(|uv| vec2(uv[0], uv[1])).collect();
    Group {
        material: group_name.to_string(),
        positions,
        normals,
        uvs,
        indices: primitive.indices.clone(),
    }
}

fn triangles_group(
    group_name: &str,
    triangles: &[cabinetcraft_core::panel::Tri],
    frame: Frame,
) -> Option<Group> {
    if triangles.is_empty() {
        return None;
    }
    let mut group = Group {
        material: group_name.to_string(),
        ..Group::default()
    };
    for tri in triangles {
        let w: [Vec3; 3] = tri.map(|q| {
            let p = frame.apply(q.map(f64::from));
            vec3(p[0] as f32, p[1] as f32, p[2] as f32)
        });
        let u = [w[1].x - w[0].x, w[1].y - w[0].y, w[1].z - w[0].z];
        let v = [w[2].x - w[0].x, w[2].y - w[0].y, w[2].z - w[0].z];
        let n = [
            u[1] * v[2] - u[2] * v[1],
            u[2] * v[0] - u[0] * v[2],
            u[0] * v[1] - u[1] * v[0],
        ];
        let len = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
        let normal = if len < 1e-12 {
            vec3(0.0, 1.0, 0.0)
        } else {
            vec3(n[0] / len, n[1] / len, n[2] / len)
        };
        for p in w {
            group.indices.push(group.positions.len() as u32);
            group.positions.push(p);
            group.normals.push(normal);
            group.uvs.push(vec2(0.0, 0.0));
        }
    }
    Some(group)
}

/// 3D hardware and component models placed in the project, each primitive with its own material.
fn furniture_pieces(project: &Project) -> Vec<Piece> {
    let mut out = Vec::new();
    let mut cache: BTreeMap<String, Option<cabinetcraft_core::library::ModelInfo>> =
        BTreeMap::new();
    let leg_kind = cabinetcraft_core::i18n::bazis("library.leg");
    for (furniture, frame) in design::furniture(project) {
        if furniture.source.is_empty() {
            if furniture.kind == leg_kind
                && let Some(group) =
                    triangles_group("hardware", &design::leg_mesh(furniture.hi[1]), frame)
            {
                out.push(Piece {
                    group,
                    surface: hardware_surface(),
                });
            }
            continue;
        }
        if !cache.contains_key(&furniture.source) {
            let info = cabinetcraft_core::library::read(Path::new(&furniture.source)).ok();
            cache.insert(furniture.source.clone(), info);
        }
        let Some(Some(info)) = cache.get(&furniture.source) else {
            continue;
        };
        if let Some(model) = &info.model {
            for primitive in &model.primitives {
                if primitive.indices.len() < 3 {
                    continue;
                }
                let material = primitive
                    .material
                    .and_then(|index| model.materials.get(index));
                let (name, surface) = match material {
                    Some(material) => (
                        material.name.clone(),
                        component_surface(material, &model.textures),
                    ),
                    None => ("component".to_string(), hardware_surface()),
                };
                out.push(Piece {
                    group: transform_primitive(&name, primitive, frame),
                    surface,
                });
            }
        } else {
            let name = if furniture.name.trim().is_empty() {
                "hardware"
            } else {
                furniture.name.as_str()
            };
            if let Some(group) = triangles_group(name, &info.mesh, frame) {
                out.push(Piece {
                    group,
                    surface: hardware_surface(),
                });
            }
        }
    }
    out
}

/// A fitted perspective camera.
#[derive(Clone, Copy, Debug)]
pub struct CameraFit {
    pub eye: Vec3,
    pub target: Vec3,
    pub z_near: f32,
    pub z_far: f32,
    /// Distance from the eye to the target.
    pub distance: f32,
}

impl CameraFit {
    /// Projects a point to normalized device coordinates (x and y in [-1, 1]).
    /// Returns None when the point is behind the camera.
    pub fn project(&self, point: Vec3, aspect: f32) -> Option<(f32, f32)> {
        let forward = (self.target - self.eye).normalize();
        let right = camera_right(forward);
        let up = right.cross(forward);
        let offset = point - self.eye;
        let depth = offset.dot(forward);
        if depth <= 0.0 {
            return None;
        }
        let tan_y = (FOV_Y.to_radians() * 0.5).tan();
        Some((
            offset.dot(right) / (depth * tan_y * aspect.max(0.01)),
            offset.dot(up) / (depth * tan_y),
        ))
    }

    /// Depth of a point along the view direction.
    pub fn depth(&self, point: Vec3) -> f32 {
        let forward = (self.target - self.eye).normalize();
        (point - self.eye).dot(forward)
    }
}

fn camera_right(forward: Vec3) -> Vec3 {
    let right = forward.cross(vec3(0.0, 1.0, 0.0));
    if right.magnitude2() < 1e-9 {
        vec3(1.0, 0.0, 0.0)
    } else {
        right.normalize()
    }
}

/// Fits the whole bounding box into both the vertical and the horizontal field of
/// view from the given orbit angles. The planes are derived from the bounding
/// sphere, so nothing between the camera and the scene is clipped either.
pub fn fit_camera(lo: Vec3, hi: Vec3, aspect: f32, view: View, fov_y: f32) -> CameraFit {
    fit_camera_points(&corners(lo, hi), lo, hi, aspect, view, fov_y)
}

/// Fits the actual geometry points instead of the bounding-box corners. An L-shaped
/// kitchen leaves the empty corner of its bounding box unused, so the tight fit
/// gives the product noticeably more of the frame.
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
    // A little air around the silhouette; small enough that the product still fills the frame.
    let distance = (distance * FRAME_MARGIN).max(1.0);
    let radius = (hi - lo).magnitude() * 0.5;
    let z_near = (distance - radius * 1.05).max(1.0);
    let z_far = (distance + radius * 4.0).max(z_near + 1.0);
    CameraFit {
        eye: center + direction * distance,
        target: center,
        z_near,
        z_far,
        distance,
    }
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

/// Fits the product while keeping the camera below the ceiling. A high orbit
/// camera would otherwise sit above the room and the ceiling would block the view.
#[allow(clippy::too_many_arguments)]
fn room_view(
    points: &[Vec3],
    lo: Vec3,
    hi: Vec3,
    aspect: f32,
    view: View,
    fov_y: f32,
    ceiling_y: f32,
    ceiling_on: bool,
) -> (View, CameraFit) {
    let mut view = view.clamped();
    loop {
        let fit = fit_camera_points(points, lo, hi, aspect, view, fov_y);
        if !ceiling_on || fit.eye.y <= ceiling_y - CEILING_CAMERA_CLEARANCE || view.pitch <= -85.0 {
            return (view, fit);
        }
        view.pitch -= 1.0;
    }
}

/// Close-up camera around a focus point. The zoom divides the fitted distance;
/// the near plane is relaxed so a detail of a front does not clip the carcass.
#[allow(clippy::too_many_arguments)]
fn detail_camera(
    points: &[Vec3],
    lo: Vec3,
    hi: Vec3,
    aspect: f32,
    view: View,
    focus: Vec3,
    zoom: f32,
    ceiling_y: f32,
    ceiling_on: bool,
) -> CameraFit {
    let (view, full) = room_view(points, lo, hi, aspect, view, FOV_Y, ceiling_y, ceiling_on);
    let distance = (full.distance / zoom.clamp(0.25, 8.0)).max(1.0);
    let radius = (hi - lo).magnitude() * 0.5;
    let mut pitch = view.pitch;
    loop {
        let eye = focus
            + View {
                yaw: view.yaw,
                pitch,
            }
            .direction()
                * distance;
        if !ceiling_on || eye.y <= ceiling_y - CEILING_CAMERA_CLEARANCE || pitch <= -85.0 {
            return CameraFit {
                eye,
                target: focus,
                z_near: (distance - radius * 0.6).max(1.0),
                z_far: distance + radius * 2.0,
                distance,
            };
        }
        pitch -= 1.0;
    }
}

/// Renders project_path into output (PNG).
pub fn render(project_path: &Path, output: &Path, options: &Options) -> Result<Report, String> {
    let text = std::fs::read_to_string(project_path)
        .map_err(|e| format!("{}: {e}", project_path.display()))?;
    let project = Project::load(&text).map_err(|e| format!("{}: {e}", project_path.display()))?;
    let mut parts =
        design::build(&project).map_err(|e| format!("{}: {e}", project_path.display()))?;
    apply_opening(
        &mut parts,
        &project,
        options.open_doors,
        options.open_drawers,
    );
    let mesh = mesh::build(&parts, |_| false);
    for (index, error) in &mesh.errors {
        eprintln!("cabinetcraft-render: part {index}: {error}");
    }
    let project_dir = project_path.parent().unwrap_or_else(|| Path::new("."));
    let mut pieces: Vec<Piece> = groups(&parts, &mesh)
        .into_iter()
        .map(|group| {
            let surface = surface(&project, project_dir, &group.material);
            Piece { group, surface }
        })
        .collect();
    pieces.extend(furniture_pieces(&project));
    let Some((lo, hi)) = bounds(pieces.iter().map(|piece| &piece.group)) else {
        return Err("the project has no 3D parts".into());
    };
    let points: Vec<Vec3> = pieces
        .iter()
        .flat_map(|piece| piece.group.positions.iter().copied())
        .collect();

    let width = options.width.max(2);
    let height = options.height.max(2);
    let supersample = options.supersample.clamp(1, 4);
    let render_width = width * supersample;
    let render_height = height * supersample;

    let window = hidden_window(width, height)?;
    let context = window.gl();
    let mut textures_used = 0;
    let piece_count = pieces.len();
    let triangle_count: usize = pieces
        .iter()
        .map(|piece| piece.group.indices.len() / 3)
        .sum();
    let mut meshes = Vec::with_capacity(piece_count);
    for piece in pieces {
        let Piece { group, surface } = piece;
        if surface.texture.is_some() {
            textures_used += 1;
        }
        if surface.metallic_roughness.is_some() {
            textures_used += 1;
        }
        let Surface {
            look,
            texture,
            tile,
            normalized_uv,
            metallic_roughness,
            transparent,
        } = surface;
        let uvs = if texture.is_some() && !normalized_uv {
            tile_uvs(&group.uvs, tile)
        } else {
            group.uvs
        };
        let cpu = CpuMesh {
            positions: Positions::F32(group.positions),
            indices: Indices::U32(group.indices),
            normals: Some(group.normals),
            uvs: Some(uvs),
            ..Default::default()
        };
        let material = CpuMaterial {
            name: group.material,
            albedo: look.albedo,
            albedo_texture: texture,
            metallic_roughness_texture: metallic_roughness,
            roughness: look.roughness,
            metallic: look.metallic,
            lighting_model: LightingModel::Cook(
                NormalDistributionFunction::TrowbridgeReitzGGX,
                GeometryFunction::SmithSchlickGGX,
            ),
            ..Default::default()
        };
        let physical = if transparent {
            PhysicalMaterial::new_transparent(&context, &material)
        } else {
            PhysicalMaterial::new_opaque(&context, &material)
        };
        meshes.push(Gm::new(Mesh::new(&context, &cpu), physical));
    }

    let center = (lo + hi) * 0.5;
    let radius = (hi - lo).magnitude() * 0.5;
    let ceiling_y = ceiling_height(lo, hi);
    let floor_y = lo.y - 0.2;
    let wall_z = lo.z - (radius * 0.03).max(25.0);
    let wall_top = (hi.y + radius * 2.5).max(ceiling_y);
    let room_width = (hi.x - lo.x) + radius * 8.0;
    let room_depth = radius * 12.0;
    let wall = wall(&context, center, lo, hi, radius, floor_y, wall_z, wall_top)?;
    let floor = porcelain_floor(&context, center, hi, lo, radius, floor_y, wall_z)?;
    let skirting = baseboard(&context, center, floor_y, wall_z, room_width)?;
    let ceiling_mesh = if options.ceiling {
        Some(ceiling(
            &context, center, ceiling_y, room_width, wall_z, room_depth,
        )?)
    } else {
        None
    };

    let aspect = render_width as f32 / render_height as f32;
    let (fit, fov_y) = match options.preset {
        Preset::Front => {
            let view = View {
                yaw: 0.0,
                pitch: 0.0,
            };
            (
                fit_camera_points(&points, lo, hi, aspect, view, FRONT_FOV_Y),
                FRONT_FOV_Y,
            )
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
                .map(|t| vec3(t[0], t[1], t[2]))
                .unwrap_or(vec3(
                    center.x + (hi.x - lo.x) * 0.2,
                    lo.y + (hi.y - lo.y) * 0.45,
                    hi.z,
                ));
            (
                detail_camera(
                    &points,
                    lo,
                    hi,
                    aspect,
                    view,
                    focus,
                    options.zoom,
                    ceiling_y,
                    options.ceiling,
                ),
                FOV_Y,
            )
        }
        Preset::ThreeQuarter => {
            let (_, fit) = room_view(
                &points,
                lo,
                hi,
                aspect,
                options.view,
                FOV_Y,
                ceiling_y,
                options.ceiling,
            );
            (fit, FOV_Y)
        }
    };

    // A small procedural studio: a graded dome with two softboxes. It gives the glossy
    // boards something to reflect and fills the shadow side with neutral light. A document
    // with an environment map swaps the dome for the panorama; a document without one keeps
    // the studio and therefore the same picture as before.
    let loaded = match options.environment.as_deref() {
        Some(path) => Some(environment_cube(
            &context,
            &load_environment(path)?,
            ENVIRONMENT_FACE_SIZE,
        )),
        None => None,
    };
    let studio;
    let environment_map = match &loaded {
        Some(map) => map,
        None => {
            studio = studio_environment(&context);
            &studio
        }
    };
    let ambient = AmbientLight::new_with_environment(
        &context,
        ambient_intensity(options.environment_intensity),
        Srgba::WHITE,
        environment_map,
    );
    let mut key = DirectionalLight::new(
        &context,
        1.9,
        Srgba::new(255, 247, 235, 255),
        vec3(0.55, -1.0, -0.72).normalize(),
    );
    let fill = DirectionalLight::new(
        &context,
        0.70,
        Srgba::new(220, 230, 244, 255),
        vec3(-0.85, -0.50, 0.60).normalize(),
    );
    let rim = DirectionalLight::new(
        &context,
        1.4,
        Srgba::new(255, 250, 242, 255),
        vec3(-0.25, -0.30, 0.92).normalize(),
    );
    // Large, unattenuated point lights act as softboxes: their direction changes
    // across a panel, so flat fronts get a gentle falloff and a real specular
    // highlight instead of the constant response of a directional light.
    let light_ceiling = if options.ceiling {
        ceiling_y - 120.0
    } else {
        f32::MAX
    };
    let softbox = PointLight::new(
        &context,
        0.7,
        Srgba::new(255, 244, 228, 255),
        vec3(
            center.x - 1.8 * radius,
            (center.y + 2.8 * radius).min(light_ceiling),
            center.z + 1.7 * radius,
        ),
        Attenuation {
            constant: 1.0,
            linear: 0.0,
            quadratic: 0.0,
        },
    );
    let back_softbox = PointLight::new(
        &context,
        0.8,
        Srgba::new(228, 236, 250, 255),
        vec3(
            center.x + 1.2 * radius,
            (center.y + 2.2 * radius).min(light_ceiling),
            center.z - 3.0 * radius,
        ),
        Attenuation {
            constant: 1.0,
            linear: 0.0,
            quadratic: 0.0,
        },
    );
    // A warm upward bounce so the ceiling reads as gypsum, not as a dark lid.
    let bounce = DirectionalLight::new(
        &context,
        1.5,
        Srgba::new(255, 242, 224, 255),
        vec3(0.0, 1.0, 0.0),
    );
    if options.shadows {
        key.generate_shadow_map(SHADOW_TEXTURE, meshes.iter())
            .map_err(|e| format!("shadow map: {e}"))?;
    }
    let mut lights: Vec<&dyn Light> = vec![&ambient, &key, &fill, &rim, &softbox, &back_softbox];
    if options.ceiling {
        lights.push(&bounce);
    }

    let viewport = Viewport::new_at_origo(render_width, render_height);
    let mut camera = match options.projection {
        Projection::Perspective => Camera::new_perspective(
            viewport,
            fit.eye,
            fit.target,
            vec3(0.0, 1.0, 0.0),
            Rad(fov_y.to_radians()),
            fit.z_near,
            fit.z_far,
        ),
        // The parallel view keeps the fitted framing: three-d multiplies the height argument by
        // the eye-to-target distance, so the argument is the tangent of the half field of view.
        Projection::Orthographic => Camera::new_orthographic(
            viewport,
            fit.eye,
            fit.target,
            vec3(0.0, 1.0, 0.0),
            2.0 * (fov_y.to_radians() * 0.5).tan(),
            fit.z_near,
            fit.z_far,
        ),
    };
    camera.tone_mapping = ToneMapping::Aces;
    camera.color_mapping = ColorMapping::ComputeToSrgb;

    let color = Texture2D::new_empty::<[u8; 4]>(
        &context,
        render_width,
        render_height,
        Interpolation::Linear,
        Interpolation::Linear,
        None,
        Wrapping::ClampToEdge,
        Wrapping::ClampToEdge,
    );
    let depth = DepthTexture2D::new::<f32>(
        &context,
        render_width,
        render_height,
        Wrapping::ClampToEdge,
        Wrapping::ClampToEdge,
    );
    let target = RenderTarget::new(color.as_color_target(None), depth.as_depth_target());
    target.clear(ClearState::color_and_depth(0.74, 0.735, 0.72, 1.0, 1.0));
    let mut objects: Vec<&dyn Object> = meshes
        .iter()
        .map(|mesh| mesh as &dyn Object)
        .chain([
            &wall as &dyn Object,
            &floor as &dyn Object,
            &skirting as &dyn Object,
        ])
        .collect();
    if let Some(ceiling_mesh) = &ceiling_mesh {
        objects.push(ceiling_mesh as &dyn Object);
    }
    target.render(&camera, &objects, &lights);
    let depth = target.read_depth();
    let pixels: Vec<[u8; 4]> = target.read_color();
    let bytes: Vec<u8> = pixels.iter().flatten().copied().collect();
    let image = image::RgbaImage::from_raw(render_width, render_height, bytes)
        .ok_or("the render target returned an unexpected size")?;
    let mut image = if supersample == 1 {
        image
    } else {
        image::imageops::resize(&image, width, height, image::imageops::FilterType::Lanczos3)
    };
    // Contact occlusion is baked from the depth buffer: panel joints, recesses
    // and the line where the product meets the floor get a soft darkening that
    // the shadow map alone cannot provide.
    let depth = downsample_depth(
        &depth,
        render_width,
        render_height,
        width,
        height,
        supersample,
    );
    let screen_camera = ScreenCamera::new(fit, width, height, aspect, fov_y, options.projection);
    let world_radius = ((hi - lo).magnitude() * 0.012).clamp(6.0, 45.0);
    let ao = screen_ao(&depth, &screen_camera, world_radius);
    apply_ao(&mut image, &ao, 1.0);
    // The picture leaves the renderer in display sRGB: exposure and white balance are the last
    // colour step before the safe frame is drawn on top.
    apply_tone(
        &mut image,
        Tone::new(options.exposure, options.white_balance),
    );
    if options.safe_frame {
        draw_safe_frame(&mut image);
    }
    image
        .save_with_format(output, image::ImageFormat::Png)
        .map_err(|e| format!("{}: {e}", output.display()))?;

    Ok(Report {
        parts: parts.len(),
        triangles: triangle_count,
        materials: piece_count,
        textures: textures_used,
        bounds: ([lo.x, lo.y, lo.z], [hi.x, hi.y, hi.z]),
    })
}

/// Window depth to distance along the camera forward axis.
pub fn linear_depth(depth: f32, z_near: f32, z_far: f32) -> f32 {
    let ndc = depth * 2.0 - 1.0;
    let near = z_near.max(0.0001);
    let far = z_far.max(near + 0.0001);
    2.0 * near * far / (far + near - ndc * (far - near))
}

/// Window depth to distance along the view axis for a parallel projection: the mapping is linear.
pub fn linear_depth_orthographic(depth: f32, z_near: f32, z_far: f32) -> f32 {
    let near = z_near.max(0.0001);
    let far = z_far.max(near + 0.0001);
    near + depth.clamp(0.0, 1.0) * (far - near)
}

/// Reduces a supersampled depth buffer to output resolution, keeping the
/// closest sample of each block. The input is bottom-up (OpenGL read order).
pub fn downsample_depth(
    depth: &[f32],
    source_width: u32,
    source_height: u32,
    width: u32,
    height: u32,
    scale: u32,
) -> Vec<f32> {
    let mut out = vec![1.0; (width * height) as usize];
    if source_width == 0 || source_height == 0 {
        return out;
    }
    for y in 0..height {
        for x in 0..width {
            let mut nearest = 1.0_f32;
            for sy in 0..scale {
                for sx in 0..scale {
                    let px = x * scale + sx;
                    let py = (height - 1 - y) * scale + sy;
                    if px < source_width && py < source_height {
                        let value = depth[(py * source_width + px) as usize];
                        if value < nearest {
                            nearest = value;
                        }
                    }
                }
            }
            out[(y * width + x) as usize] = nearest;
        }
    }
    out
}

/// How a depth pixel maps back into the scene: a perspective frustum or a parallel view.
#[derive(Clone, Copy)]
enum ScreenProjection {
    Perspective { tan_y: f32 },
    Orthographic { half_height: f32 },
}

/// The camera state needed to turn a depth pixel into a view-space position.
struct ScreenCamera {
    fit: CameraFit,
    width: u32,
    height: u32,
    aspect: f32,
    forward: Vec3,
    right: Vec3,
    up: Vec3,
    projection: ScreenProjection,
}

impl ScreenCamera {
    fn new(
        fit: CameraFit,
        width: u32,
        height: u32,
        aspect: f32,
        fov_y: f32,
        projection: Projection,
    ) -> Self {
        let forward = (fit.target - fit.eye).normalize();
        let right = camera_right(forward);
        let up = right.cross(forward);
        let tan_y = (fov_y.to_radians() * 0.5).tan();
        let projection = match projection {
            Projection::Perspective => ScreenProjection::Perspective { tan_y },
            // The parallel view covers the same height at the target plane as the perspective frame.
            Projection::Orthographic => ScreenProjection::Orthographic {
                half_height: fit.distance * tan_y,
            },
        };
        Self {
            fit,
            width,
            height,
            aspect,
            forward,
            right,
            up,
            projection,
        }
    }

    /// Distance along the view axis for a normalized depth sample.
    fn linear(&self, depth: f32) -> f32 {
        match self.projection {
            ScreenProjection::Perspective { .. } => {
                linear_depth(depth, self.fit.z_near, self.fit.z_far)
            }
            ScreenProjection::Orthographic { .. } => {
                linear_depth_orthographic(depth, self.fit.z_near, self.fit.z_far)
            }
        }
    }

    fn position(&self, x: u32, y: u32, depth: f32) -> Vec3 {
        let ndc_x = 2.0 * (x as f32 + 0.5) / self.width as f32 - 1.0;
        let ndc_y = 1.0 - 2.0 * (y as f32 + 0.5) / self.height as f32;
        let (offset_x, offset_y) = match self.projection {
            ScreenProjection::Perspective { tan_y } => {
                (ndc_x * tan_y * self.aspect * depth, ndc_y * tan_y * depth)
            }
            ScreenProjection::Orthographic { half_height } => {
                (ndc_x * half_height * self.aspect, ndc_y * half_height)
            }
        };
        self.fit.eye + self.forward * depth + self.right * offset_x + self.up * offset_y
    }
}

/// Recovers a normal from the depth buffer. Pixels on a depth discontinuity get
/// a zero normal so a silhouette is not mistaken for a crease.
fn depth_normal(x: u32, y: u32, linear: &[f32], camera: &ScreenCamera) -> Vec3 {
    let width = camera.width;
    let height = camera.height;
    if x == 0 || y == 0 || x + 1 >= width || y + 1 >= height {
        return vec3(0.0, 0.0, 0.0);
    }
    let at = |px: u32, py: u32| linear[(py * width + px) as usize];
    let center = at(x, y);
    if center >= 1e9 {
        return vec3(0.0, 0.0, 0.0);
    }
    let left = at(x - 1, y);
    let right = at(x + 1, y);
    let top = at(x, y - 1);
    let bottom = at(x, y + 1);
    let limit = center * 0.015 + 2.0;
    if (left - center).abs() > limit
        || (right - center).abs() > limit
        || (top - center).abs() > limit
        || (bottom - center).abs() > limit
    {
        return vec3(0.0, 0.0, 0.0);
    }
    let pl = camera.position(x - 1, y, left);
    let pr = camera.position(x + 1, y, right);
    let pt = camera.position(x, y - 1, top);
    let pb = camera.position(x, y + 1, bottom);
    let normal = (pr - pl).cross(pb - pt);
    if normal.magnitude2() < 1e-12 {
        return vec3(0.0, 0.0, 0.0);
    }
    let normal = normal.normalize();
    let center_position = camera.position(x, y, center);
    if normal.dot(camera.fit.eye - center_position) < 0.0 {
        -normal
    } else {
        normal
    }
}

/// Screen-space contact occlusion from depth. Returns a factor in [0, 1] for
/// every pixel: 1 is unoccluded, smaller values are in a crease or near a
/// surface that blocks ambient light.
fn screen_ao(depth: &[f32], camera: &ScreenCamera, world_radius: f32) -> Vec<f32> {
    let width = camera.width;
    let height = camera.height;
    let count = (width * height) as usize;
    if count == 0 || depth.len() < count {
        return vec![1.0; count];
    }
    let linear: Vec<f32> = depth
        .iter()
        .map(|&d| if d >= 0.9999 { 1e10 } else { camera.linear(d) })
        .collect();
    let mut normals = vec![vec3(0.0, 0.0, 0.0); count];
    for y in 0..height {
        for x in 0..width {
            normals[(y * width + x) as usize] = depth_normal(x, y, &linear, camera);
        }
    }

    const OFFSETS: [(f32, f32); 16] = [
        (0.35, 0.0),
        (-0.35, 0.0),
        (0.0, 0.35),
        (0.0, -0.35),
        (0.55, 0.55),
        (-0.55, 0.55),
        (0.55, -0.55),
        (-0.55, -0.55),
        (0.95, 0.0),
        (-0.95, 0.0),
        (0.0, 0.95),
        (0.0, -0.95),
        (0.75, 0.25),
        (-0.75, 0.25),
        (0.75, -0.25),
        (-0.75, -0.25),
    ];
    let radius = (width as f32 * 0.012).clamp(8.0, 24.0);
    let mut ao = vec![1.0_f32; count];
    for y in 0..height {
        for x in 0..width {
            let index = (y * width + x) as usize;
            let center = linear[index];
            let normal = normals[index];
            if center >= 1e9 || normal.magnitude2() < 1e-12 {
                continue;
            }
            let mut occlusion = 0.0_f32;
            let center_position = camera.position(x, y, center);
            for (ox, oy) in OFFSETS {
                let sx = x as f32 + ox * radius;
                let sy = y as f32 + oy * radius;
                if sx < 1.0 || sy < 1.0 || sx >= width as f32 - 1.0 || sy >= height as f32 - 1.0 {
                    continue;
                }
                let nx = sx.round() as u32;
                let ny = sy.round() as u32;
                let neighbor_index = (ny * width + nx) as usize;
                let neighbor = linear[neighbor_index];
                if neighbor >= 1e9 {
                    continue;
                }
                let delta = center - neighbor;
                if delta <= center * 0.0015 + 1.0 {
                    continue;
                }
                let neighbor_normal = normals[neighbor_index];
                if neighbor_normal.magnitude2() < 1e-12 {
                    continue;
                }
                let neighbor_position = camera.position(nx, ny, neighbor);
                let distance = (neighbor_position - center_position).magnitude();
                if distance > world_radius {
                    continue;
                }
                let dot: f32 = normal.dot(neighbor_normal);
                let facing = (1.0 - dot).clamp(0.0, 1.0);
                let gap = (delta / (0.02 * center)).clamp(0.0, 1.0);
                if facing < 0.03 && gap < 0.5 {
                    continue;
                }
                let falloff = 1.0 - distance / world_radius;
                occlusion += falloff * gap.max(facing * 0.3);
            }
            let factor = 1.0 - 0.70 * (occlusion / OFFSETS.len() as f32);
            ao[index] = factor.clamp(0.45, 1.0);
        }
    }
    // A tiny box blur keeps the occlusion soft instead of pixelated.
    let mut soft = vec![1.0_f32; count];
    for y in 0..height {
        for x in 0..width {
            let mut sum = 0.0;
            let mut n = 0.0;
            for dy in -1i32..=1 {
                for dx in -1i32..=1 {
                    let px = x as i32 + dx;
                    let py = y as i32 + dy;
                    if px >= 0 && py >= 0 && px < width as i32 && py < height as i32 {
                        sum += ao[(py as u32 * width + px as u32) as usize];
                        n += 1.0;
                    }
                }
            }
            soft[(y * width + x) as usize] = sum / n;
        }
    }
    soft
}

/// Multiplies the sRGB image by the occlusion factor.
pub fn apply_ao(image: &mut image::RgbaImage, ao: &[f32], strength: f32) {
    let strength = strength.clamp(0.0, 1.0);
    for (index, pixel) in image.pixels_mut().enumerate() {
        let factor = ao.get(index).copied().unwrap_or(1.0);
        let factor = 1.0 - (1.0 - factor) * strength;
        for channel in 0..3 {
            pixel[channel] = (pixel[channel] as f32 * factor).round().clamp(0.0, 255.0) as u8;
        }
    }
}

/// sRGB byte to linear light, 0…1.
fn srgb_to_linear(byte: u8) -> f64 {
    let value = f64::from(byte) / 255.0;
    if value <= 0.040_45 {
        value / 12.92
    } else {
        ((value + 0.055) / 1.055).powf(2.4)
    }
}

/// Linear light to an sRGB byte, clamped to the displayable range.
fn linear_to_srgb(value: f64) -> u8 {
    let value = value.clamp(0.0, 1.0);
    let encoded = if value <= 0.003_130_8 {
        12.92 * value
    } else {
        1.055 * value.powf(1.0 / 2.4) - 0.055
    };
    (encoded * 255.0).round().clamp(0.0, 255.0) as u8
}

/// Approximate sRGB colour of a blackbody at `kelvin`, from Tanner Helland's fit.
/// The channels are clamped because the blue term goes slightly negative near 1900 K.
fn blackbody_rgb(kelvin: u32) -> [f64; 3] {
    let t = f64::from(kelvin.clamp(1000, 40_000)) / 100.0;
    let red = if t <= 66.0 {
        255.0
    } else {
        329.698_727_446 * (t - 60.0).powf(-0.133_204_759_2)
    };
    let green = if t <= 66.0 {
        99.470_802_586_1 * t.ln() - 161.119_568_166_1
    } else {
        288.122_169_528_3 * (t - 60.0).powf(-0.075_514_849_2)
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
/// Green is exactly 1 and 6500 K is exactly `[1, 1, 1]`; the gains are clamped to 0.25…4.
pub fn white_balance_gains(kelvin: u32) -> [f32; 3] {
    let reference = blackbody_rgb(6500);
    let light = blackbody_rgb(kelvin);
    let green = reference[1] / light[1];
    let gain = |channel: usize| {
        let ratio = reference[channel] / light[channel] / green;
        // The fit is an sRGB value; raising the ratio to the sRGB exponent approximates
        // the same ratio in linear light, which is where the gains are applied.
        ratio.max(0.0).powf(2.2).clamp(0.25, 4.0) as f32
    };
    [gain(0), 1.0, gain(2)]
}

/// Exposure and white balance applied to the final sRGB raster.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tone {
    /// Linear-light multiplier: 2^EV.
    pub exposure: f32,
    /// Per-channel white-balance gains; green is 1.
    pub gains: [f32; 3],
}

impl Default for Tone {
    fn default() -> Self {
        Self::neutral()
    }
}

impl Tone {
    /// Exposure in EV and white balance in kelvin, as the render document stores them.
    pub fn new(exposure_ev: f32, white_balance: u32) -> Self {
        Self {
            exposure: exposure_ev.clamp(-8.0, 8.0).exp2(),
            gains: white_balance_gains(white_balance),
        }
    }

    /// The identity transform: no exposure change at 6500 K.
    pub fn neutral() -> Self {
        Self {
            exposure: 1.0,
            gains: [1.0; 3],
        }
    }

    /// True when the transform leaves every pixel as it is.
    pub fn is_neutral(&self) -> bool {
        (self.exposure - 1.0).abs() <= 1e-6
            && self.gains.iter().all(|gain| (gain - 1.0).abs() <= 1e-6)
    }

    /// Maps one sRGB colour through the transform; alpha is not part of the colour.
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

/// Inclusive pixel bounds of the 90 % safe frame: left, top, right, bottom.
pub fn safe_frame_rect(width: u32, height: u32) -> (u32, u32, u32, u32) {
    let last_x = width.saturating_sub(1);
    let last_y = height.saturating_sub(1);
    let inset_x = ((f64::from(width) * SAFE_FRAME_INSET).round() as u32).min(last_x);
    let inset_y = ((f64::from(height) * SAFE_FRAME_INSET).round() as u32).min(last_y);
    (inset_x, inset_y, last_x - inset_x, last_y - inset_y)
}

/// Draws the 90 % safe frame as a two-pixel white outline at 60 % opacity. The same picture
/// always produces the same pixels.
pub fn draw_safe_frame(image: &mut image::RgbaImage) {
    let (width, height) = image.dimensions();
    if width < 4 || height < 4 {
        return;
    }
    let (left, top, right, bottom) = safe_frame_rect(width, height);
    let thickness = SAFE_FRAME_THICKNESS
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
                    pixel[channel] = (value + (255.0 - value) * SAFE_FRAME_ALPHA).round() as u8;
                }
            }
        }
    }
}

/// Cream porcelain floor: one 600 mm tile per texture repeat, thin grout lines.
/// It sits a hair below the cabinet feet so the boards do not z-fight with it.
fn porcelain_floor(
    context: &Context,
    center: Vec3,
    hi: Vec3,
    lo: Vec3,
    radius: f32,
    floor_y: f32,
    z_back: f32,
) -> Result<Gm<Mesh, PhysicalMaterial>, String> {
    let width = (hi.x - lo.x) + radius * 8.0;
    let depth = radius * 12.0;
    let left = center.x - width * 0.5;
    let z_front = z_back + depth;
    let tile = 600.0f32;
    let corners = [
        (left, z_back),
        (left + width, z_back),
        (left + width, z_front),
        (left, z_front),
    ];
    let mut positions = Vec::with_capacity(4);
    let mut normals = Vec::with_capacity(4);
    let mut uvs = Vec::with_capacity(4);
    for (x, z) in corners {
        positions.push(vec3(x, floor_y, z));
        normals.push(vec3(0.0, 1.0, 0.0));
        uvs.push(vec2(x / tile, z / tile));
    }
    let cpu = CpuMesh {
        positions: Positions::F32(positions),
        indices: Indices::U32(vec![0, 2, 1, 0, 3, 2]),
        normals: Some(normals),
        uvs: Some(uvs),
        ..Default::default()
    };
    let material = CpuMaterial {
        name: "porcelanato crema".into(),
        albedo: Srgba::new(228, 220, 204, 255),
        albedo_texture: Some(tile_texture()),
        roughness: 0.36,
        metallic: 0.0,
        ..Default::default()
    };
    Ok(Gm::new(
        Mesh::new(context, &cpu),
        PhysicalMaterial::new_opaque(context, &material),
    ))
}

/// One cream tile with grout along the texture border, repeated per 600 mm.
fn tile_texture() -> CpuTexture {
    let size = 256u32;
    let mut rgba = Vec::with_capacity((size * size * 4) as usize);
    for y in 0..size {
        for x in 0..size {
            let grout = x < 3 || y < 3 || x >= size - 3 || y >= size - 3;
            let noise = ((x * 7 + y * 13) % 9) as i32 - 4;
            let rgb = if grout {
                [176, 168, 155]
            } else {
                [225 + noise, 217 + noise, 201 + noise]
            };
            rgba.extend_from_slice(&[rgb[0] as u8, rgb[1] as u8, rgb[2] as u8, 255]);
        }
    }
    rgba_texture("porcelanato crema", size, size, rgba)
}

/// Vertical plaster wall. It is a plain rectangle: no cove, no curve.
#[allow(clippy::too_many_arguments)]
fn wall(
    context: &Context,
    center: Vec3,
    lo: Vec3,
    hi: Vec3,
    radius: f32,
    floor_y: f32,
    wall_z: f32,
    wall_top: f32,
) -> Result<Gm<Mesh, PhysicalMaterial>, String> {
    let width = (hi.x - lo.x) + radius * 8.0;
    let height = (wall_top - floor_y).max(100.0);
    let mut square = CpuMesh::square();
    let transform = Mat4::from_translation(vec3(center.x, floor_y + height * 0.5, wall_z))
        * Mat4::from_nonuniform_scale(width * 0.5, height * 0.5, 1.0);
    square
        .transform(transform)
        .map_err(|e| format!("wall: {e}"))?;
    let material = CpuMaterial {
        name: "warm plaster wall".into(),
        albedo: Srgba::new(214, 210, 202, 255),
        roughness: 0.92,
        metallic: 0.0,
        ..Default::default()
    };
    let mut physical = PhysicalMaterial::new_opaque(context, &material);
    physical.render_states.cull = Cull::Back;
    Ok(Gm::new(Mesh::new(context, &square), physical))
}

/// Straight, thin skirting board covering the wall/floor joint.
fn baseboard(
    context: &Context,
    center: Vec3,
    floor_y: f32,
    wall_z: f32,
    width: f32,
) -> Result<Gm<Mesh, PhysicalMaterial>, String> {
    let height = 70.0;
    let depth = 12.0;
    let mut cube = CpuMesh::cube();
    let transform = Mat4::from_translation(vec3(
        center.x,
        floor_y + height * 0.5,
        wall_z + depth * 0.5 + 0.5,
    )) * Mat4::from_nonuniform_scale(width * 0.5, height * 0.5, depth * 0.5);
    cube.transform(transform)
        .map_err(|e| format!("baseboard: {e}"))?;
    let material = CpuMaterial {
        name: "painted skirting".into(),
        albedo: Srgba::new(238, 234, 226, 255),
        roughness: 0.55,
        metallic: 0.0,
        ..Default::default()
    };
    Ok(Gm::new(
        Mesh::new(context, &cube),
        PhysicalMaterial::new_opaque(context, &material),
    ))
}

/// Plain ceiling slab at ceiling_y, seen from below. It closes the room and
/// bounces a little warm light back down.
fn ceiling(
    context: &Context,
    center: Vec3,
    ceiling_y: f32,
    width: f32,
    z_back: f32,
    depth: f32,
) -> Result<Gm<Mesh, PhysicalMaterial>, String> {
    let mut square = CpuMesh::square();
    let transform = Mat4::from_translation(vec3(center.x, ceiling_y, z_back + depth * 0.5))
        * Mat4::from_angle_x(Rad(std::f32::consts::FRAC_PI_2))
        * Mat4::from_nonuniform_scale(width * 0.5, depth * 0.5, 1.0);
    square
        .transform(transform)
        .map_err(|e| format!("ceiling: {e}"))?;
    let material = CpuMaterial {
        name: "warm plaster ceiling".into(),
        albedo: Srgba::new(236, 232, 224, 255),
        roughness: 0.95,
        metallic: 0.0,
        ..Default::default()
    };
    let mut physical = PhysicalMaterial::new_opaque(context, &material);
    physical.render_states.cull = Cull::Back;
    Ok(Gm::new(Mesh::new(context, &square), physical))
}

/// Room ceiling height: a standard room, always above the tallest part.
pub fn ceiling_height(lo: Vec3, hi: Vec3) -> f32 {
    (hi.y + ROOM_CLEARANCE).max(lo.y + ROOM_MIN_HEIGHT)
}

fn mix_rgb(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    let t = t.clamp(0.0, 1.0);
    [
        a[0] + (b[0] - a[0]) * t,
        a[1] + (b[1] - a[1]) * t,
        a[2] + (b[2] - a[2]) * t,
    ]
}

fn color_to_bytes(color: [f32; 3]) -> [u8; 4] {
    [
        color[0].clamp(0.0, 255.0) as u8,
        color[1].clamp(0.0, 255.0) as u8,
        color[2].clamp(0.0, 255.0) as u8,
        255,
    ]
}

fn smoothstep(edge0: f32, edge1: f32, x: f32) -> f32 {
    let t = ((x - edge0) / (edge1 - edge0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// The six sides of the procedural studio dome.
#[derive(Clone, Copy)]
enum CubeSide {
    Right,
    Left,
    Top,
    Bottom,
    Front,
    Back,
}

/// Direction for a point on a cube-map face, in the usual OpenGL mapping.
fn cube_direction(side: CubeSide, u: f32, v: f32) -> Vec3 {
    match side {
        CubeSide::Right => vec3(1.0, -v, -u),
        CubeSide::Left => vec3(-1.0, -v, u),
        CubeSide::Top => vec3(u, 1.0, v),
        CubeSide::Bottom => vec3(u, -1.0, -v),
        CubeSide::Front => vec3(u, -v, 1.0),
        CubeSide::Back => vec3(-u, -v, -1.0),
    }
    .normalize()
}

/// Colour of the studio dome for a direction: warm-grey floor, cool-grey horizon,
/// bright ceiling and two softboxes that read as highlights in glossy materials.
fn environment_color(direction: Vec3, key: Vec3, overhead: Vec3) -> [u8; 3] {
    let y = direction.y.clamp(-1.0, 1.0);
    let floor = [124.0, 120.0, 114.0];
    let horizon = [188.0, 190.0, 194.0];
    let zenith = [226.0, 230.0, 238.0];
    let base = if y < 0.0 {
        mix_rgb(horizon, floor, (-y).powf(0.7))
    } else {
        mix_rgb(horizon, zenith, y.powf(0.8))
    };
    // Broad key softbox and a narrower overhead strip.
    let key_spot = smoothstep(0.93, 0.995, direction.dot(key));
    let overhead_spot = smoothstep(0.88, 0.995, direction.dot(overhead)) * 0.55;
    let boost = key_spot * 70.0 + overhead_spot * 46.0;
    let color = [base[0] + boost, base[1] + boost, base[2] + boost];
    let [r, g, b, _] = color_to_bytes(color);
    [r, g, b]
}

fn environment_face(side: CubeSide, size: u32, key: Vec3, overhead: Vec3) -> CpuTexture {
    let mut rgba = Vec::with_capacity((size * size * 4) as usize);
    for y in 0..size {
        for x in 0..size {
            let u = 2.0 * (x as f32 + 0.5) / size as f32 - 1.0;
            let v = 2.0 * (y as f32 + 0.5) / size as f32 - 1.0;
            let color = environment_color(cube_direction(side, u, v), key, overhead);
            rgba.extend_from_slice(&color);
            rgba.push(255);
        }
    }
    rgba_texture("studio dome", size, size, rgba)
}

/// One loaded face as a clamp-to-edge CPU texture: mipmaps feed the prefilter pass, and clamping
/// stops a bright edge from bleeding into the neighbouring face.
fn environment_texture(name: &str, size: u32, texels: Vec<[u8; 4]>) -> CpuTexture {
    CpuTexture {
        name: name.to_owned(),
        data: TextureData::RgbaU8(texels),
        width: size,
        height: size,
        min_filter: Interpolation::Linear,
        mag_filter: Interpolation::Linear,
        mipmap: Some(Mipmap {
            filter: Interpolation::Linear,
            max_levels: u32::MAX,
            max_ratio: 8,
        }),
        wrap_s: Wrapping::ClampToEdge,
        wrap_t: Wrapping::ClampToEdge,
    }
}

/// Uploads a panorama as a three-d cube map. The CPU conversion keeps the result independent of
/// the GPU the helper runs on; three-d then derives the irradiance and prefilter maps from it for
/// [`AmbientLight::new_with_environment`].
fn hdr_environment_texture(name: &str, size: u32, texels: Vec<[f32; 4]>) -> CpuTexture {
    CpuTexture {
        name: name.to_owned(),
        data: TextureData::RgbaF32(texels),
        width: size,
        height: size,
        min_filter: Interpolation::Linear,
        mag_filter: Interpolation::Linear,
        mipmap: Some(Mipmap {
            filter: Interpolation::Linear,
            max_levels: u32::MAX,
            max_ratio: 8,
        }),
        wrap_s: Wrapping::ClampToEdge,
        wrap_t: Wrapping::ClampToEdge,
    }
}

fn environment_cube(context: &Context, image: &EnvironmentImage, size: u32) -> TextureCubeMap {
    let size = size.max(1);
    match image {
        EnvironmentImage::Ldr(image) => {
            let [right, left, top, bottom, front, back] = equirectangular_to_cube(image, size);
            let face = |texels: Vec<[u8; 4]>| environment_texture("environment", size, texels);
            TextureCubeMap::new(
                context,
                &face(right),
                &face(left),
                &face(top),
                &face(bottom),
                &face(front),
                &face(back),
            )
        }
        EnvironmentImage::Hdr(image) => {
            let [right, left, top, bottom, front, back] = hdr_equirectangular_to_cube(image, size);
            let face = |texels: Vec<[f32; 4]>| hdr_environment_texture("environment", size, texels);
            TextureCubeMap::new(
                context,
                &face(right),
                &face(left),
                &face(top),
                &face(bottom),
                &face(front),
                &face(back),
            )
        }
    }
}

fn studio_environment(context: &Context) -> TextureCubeMap {
    let key = vec3(-0.55, 0.82, 0.50).normalize();
    let overhead = vec3(0.10, 1.0, 0.10).normalize();
    let right = environment_face(CubeSide::Right, ENVIRONMENT_SIZE, key, overhead);
    let left = environment_face(CubeSide::Left, ENVIRONMENT_SIZE, key, overhead);
    let top = environment_face(CubeSide::Top, ENVIRONMENT_SIZE, key, overhead);
    let bottom = environment_face(CubeSide::Bottom, ENVIRONMENT_SIZE, key, overhead);
    let front = environment_face(CubeSide::Front, ENVIRONMENT_SIZE, key, overhead);
    let back = environment_face(CubeSide::Back, ENVIRONMENT_SIZE, key, overhead);
    TextureCubeMap::new(context, &right, &left, &top, &bottom, &front, &back)
}

/// An OpenGL context on a window that is never shown, so a batch render does not flash.
fn hidden_window(width: u32, height: u32) -> Result<Window, String> {
    let event_loop = EventLoop::new();
    let winit_window = WindowBuilder::new()
        .with_title("cabinetcraft-render")
        .with_visible(false)
        .with_inner_size(LogicalSize::new(width, height))
        .build(&event_loop)
        .map_err(|e| format!("window: {e:?}"))?;
    Window::from_winit_window(winit_window, event_loop, SurfaceSettings::default(), false)
        .map_err(|e| format!("OpenGL window: {e:?}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use cabinetcraft_core::geom::Frame;
    use cabinetcraft_core::panel::{Panel, Texture};
    use std::io::Cursor;

    fn part(material: &str) -> Part {
        Part {
            owner: 1,
            id: 0,
            key: String::new(),
            kind: design::Kind::Body,
            panel: Panel {
                name: "panel".into(),
                pos: String::new(),
                designation: String::new(),
                material: material.into(),
                thickness: 18.0,
                segs: Vec::new(),
                size: (100.0, 100.0),
                texture: Texture::Default,
                edges: Vec::new(),
                frame: Some(Frame::IDENTITY),
                holes: Vec::new(),
                grooves: Vec::new(),
            },
            origin: [0.0; 3],
            size: [100.0, 100.0, 18.0],
        }
    }

    fn vertex(part: u32, x: f32) -> mesh::Vertex {
        mesh::Vertex {
            pos: [x, 0.0, 0.0],
            normal: [0.0, 0.0, 1.0],
            uv: [0.0, 0.0],
            part,
        }
    }

    #[test]
    fn groups_are_split_by_material_and_keep_world_positions() {
        let parts = vec![part("Taupe 18"), part("Blanco 18")];
        let mesh = mesh::Mesh {
            vertices: vec![
                vertex(0, 0.0),
                vertex(0, 1.0),
                vertex(0, 2.0),
                vertex(1, 10.0),
                vertex(1, 11.0),
                vertex(1, 12.0),
            ],
            indices: vec![0, 1, 2, 3, 4, 5],
            ..Default::default()
        };
        let groups = groups(&parts, &mesh);
        assert_eq!(groups.len(), 2);
        assert_eq!(groups[0].material, "Blanco 18");
        assert_eq!(groups[1].material, "Taupe 18");
        assert_eq!(groups[0].indices, vec![0, 1, 2]);
        assert_eq!(groups[0].positions[0], vec3(10.0, 0.0, 0.0));
        assert_eq!((groups[1].positions.len(), groups[1].indices.len()), (3, 3));
    }

    #[test]
    fn furniture_pieces_keep_component_materials_textures_and_uvs() {
        let source = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../examples/appliances/refrigerator.glb");
        if !source.is_file() {
            return;
        }
        let mut project = Project::new("Appliance");
        project
            .objects
            .push(design::Object::Furniture(design::Furniture {
                id: 1,
                name: "Nevera".into(),
                kind: "Refrigerator".into(),
                source: source.display().to_string(),
                frame: Frame {
                    origin: [1000.0, 0.0, 0.0],
                    ..Frame::IDENTITY
                },
                holes: Vec::new(),
                lo: [-300.0, 0.0, -351.0],
                hi: [300.0, 1500.0, 351.0],
            }));
        let pieces = furniture_pieces(&project);
        assert!(pieces.len() >= 3, "component pieces: {}", pieces.len());
        let body = pieces
            .iter()
            .find(|piece| piece.group.material == "refrigerator_body_pbr")
            .expect("body material piece");
        assert!(
            body.surface.texture.is_some(),
            "base colour texture decoded"
        );
        assert!(
            body.surface.metallic_roughness.is_some(),
            "metallic/roughness texture decoded"
        );
        assert!(body.surface.normalized_uv, "glTF UVs stay 0..1");
        assert!(
            body.group.uvs.iter().any(|uv| uv.x != 0.0 || uv.y != 0.0),
            "texture coordinates reach the renderer"
        );
        assert!(
            body.group.positions.iter().any(|p| p.x > 400.0),
            "furniture frame is applied"
        );
        assert!(body.group.indices.len() >= 3);
    }

    #[test]
    fn bounds_cover_every_group() {
        let parts = vec![part("A"), part("B")];
        let mesh = mesh::Mesh {
            vertices: vec![
                vertex(0, -5.0),
                vertex(0, 0.0),
                vertex(0, 5.0),
                vertex(1, 20.0),
                vertex(1, 25.0),
                vertex(1, 30.0),
            ],
            indices: vec![0, 1, 2, 3, 4, 5],
            ..Default::default()
        };
        let (lo, hi) = bounds(&groups(&parts, &mesh)).unwrap();
        assert_eq!(lo, vec3(-5.0, 0.0, 0.0));
        assert_eq!(hi, vec3(30.0, 0.0, 0.0));
    }

    #[test]
    fn material_look_recognises_project_names() {
        let taupe = material_look("Taupe 18");
        assert!(taupe.albedo.r > taupe.albedo.b, "taupe is warm");
        let stone = material_look("Mesada 40");
        let (min, max) = (
            stone.albedo.r.min(stone.albedo.g).min(stone.albedo.b),
            stone.albedo.r.max(stone.albedo.g).max(stone.albedo.b),
        );
        assert!(max - min <= 10, "the countertop is neutral grey");
        let white = material_look("Blanco 18");
        assert!(white.albedo.r.min(white.albedo.g).min(white.albedo.b) > 200);
        let gloss = material_look("Blanco brillante");
        assert!(gloss.roughness < white.roughness);
        assert!(gloss.roughness <= 0.15);
        let lacquer = material_look("Taupe alto brillo");
        assert!(lacquer.roughness <= 0.15, "alto brillo reads as gloss");
        assert!(
            stone.roughness < taupe.roughness,
            "stone is glossier than taupe"
        );
        assert!(white.roughness >= 0.45, "matte white stays diffuse");
        assert_eq!(white.metallic, 0.0);
    }

    #[test]
    fn project_color_overrides_the_name_palette() {
        let mut session = design::Session::new(Project::new("Color"));
        session
            .execute(
                "material.add",
                &serde_json::json!({
                    "name": "Verde taller",
                    "thickness": 18.0,
                    "color": [30, 120, 60],
                }),
            )
            .unwrap();
        let green = surface(&session.project, Path::new("."), "Verde taller").look;
        assert_eq!(green.albedo, Srgba::new(30, 120, 60, 255));
        // A material that does not name a colour keeps the palette guess.
        let white = surface(&session.project, Path::new("."), "Blanco 15").look;
        assert!(white.albedo.r.min(white.albedo.g).min(white.albedo.b) > 200);
    }

    #[test]
    fn gloss_percentage_sets_ggx_roughness() {
        assert_eq!(gloss_roughness(0.0), None);
        assert_eq!(gloss_roughness(-5.0), None);
        assert!((gloss_roughness(85.0).unwrap() - 0.15).abs() < 1e-6);
        assert_eq!(gloss_roughness(100.0), Some(0.06));
        assert_eq!(gloss_roughness(150.0), Some(0.06));

        let mut session = design::Session::new(Project::new("Finish"));
        session
            .execute(
                "material.add",
                &serde_json::json!({
                    "name": "Laca taller",
                    "thickness": 18.0,
                    "gloss": 85,
                }),
            )
            .unwrap();
        let lacquer = surface(&session.project, Path::new("."), "Laca taller").look;
        assert!((lacquer.roughness - 0.15).abs() < 1e-6);
        // Without an explicit percentage, the palette roughness is kept.
        let taupe = surface(&session.project, Path::new("."), "Taupe 18").look;
        assert!((taupe.roughness - 0.55).abs() < 1e-6);
    }

    #[test]
    fn texture_tint_keeps_white_neutral_and_warms_wood() {
        let wood = texture_tint(material_look("Mallorca"));
        assert!(wood.r > wood.g && wood.g > wood.b, "the oak tint is warm");
        assert!(wood.r < 250, "the pale oak scan gains a little density");
        let white = texture_tint(material_look("White 15"));
        assert!(
            white.r.min(white.g).min(white.b) >= 248,
            "white stays white"
        );
    }

    #[test]
    fn texture_tile_uses_project_millimetres_and_falls_back() {
        assert_eq!(texture_tile(Some([600.0, 800.0])), [600.0, 800.0]);
        assert_eq!(texture_tile(None), DEFAULT_TEXTURE_TILE);
        assert_eq!(texture_tile(Some([0.0, 800.0])), DEFAULT_TEXTURE_TILE);
        assert_eq!(texture_tile(Some([-1.0, 0.0])), DEFAULT_TEXTURE_TILE);
    }

    #[test]
    fn uv_tiling_turns_millimetres_into_repeats() {
        let uvs = vec![vec2(0.0, 0.0), vec2(600.0, 800.0), vec2(-300.0, 200.0)];
        let tiled = tile_uvs(&uvs, [600.0, 800.0]);
        assert_eq!(tiled[0], vec2(0.0, 0.0));
        assert_eq!(tiled[1], vec2(1.0, 1.0));
        assert_eq!(tiled[2], vec2(-0.5, 0.25));
        // Invalid tiles are guarded so the UVs never divide by zero.
        assert!(
            tile_uvs(&uvs, [0.0, 0.0])
                .iter()
                .all(|uv| uv.x.is_finite() && uv.y.is_finite())
        );
    }

    #[test]
    fn texture_paths_follow_the_project_directory() {
        let dir = Path::new("/projects/kitchen");
        assert_eq!(
            texture_path(dir, "textures/oak.webp"),
            PathBuf::from("/projects/kitchen/textures/oak.webp")
        );
        assert_eq!(
            texture_path(dir, "/textures/oak.webp"),
            PathBuf::from("/textures/oak.webp")
        );
    }

    #[test]
    fn decoded_texture_keeps_dimensions_and_repeats() {
        let source =
            image::RgbaImage::from_raw(2, 1, vec![10, 20, 30, 255, 40, 50, 60, 255]).unwrap();
        let mut png = Cursor::new(Vec::new());
        image::DynamicImage::ImageRgba8(source)
            .write_to(&mut png, image::ImageFormat::Png)
            .unwrap();
        let texture = decode_albedo(png.get_ref(), "test").unwrap();
        assert_eq!((texture.width, texture.height), (2, 1));
        assert_eq!(texture.wrap_s, Wrapping::Repeat);
        assert_eq!(texture.wrap_t, Wrapping::Repeat);
        assert_eq!(
            texture.data,
            TextureData::RgbaU8(vec![[10, 20, 30, 255], [40, 50, 60, 255]])
        );
    }

    fn test_camera(width: u32, height: u32) -> ScreenCamera {
        ScreenCamera::new(
            CameraFit {
                eye: vec3(0.0, 0.0, 2000.0),
                target: vec3(0.0, 0.0, 0.0),
                z_near: 100.0,
                z_far: 10_000.0,
                distance: 2000.0,
            },
            width,
            height,
            width as f32 / height as f32,
            FOV_Y,
            Projection::Perspective,
        )
    }

    #[test]
    fn ceiling_sits_above_the_product() {
        let lo = vec3(0.0, 0.0, -15.0);
        let hi = vec3(3000.0, 2200.0, 615.0);
        let ceiling = ceiling_height(lo, hi);
        assert!(ceiling >= hi.y + 200.0);
        let (view, fit) = room_view(
            &corners(lo, hi),
            lo,
            hi,
            1.6,
            View::default(),
            FOV_Y,
            ceiling,
            true,
        );
        assert!(fit.eye.y < ceiling, "the camera must stay in the room");
        assert!(
            view.pitch < View::default().pitch,
            "a high orbit is lowered for the ceiling"
        );
    }

    #[test]
    fn detail_camera_keeps_its_focus_and_stays_in_the_room() {
        let lo = vec3(0.0, 0.0, -15.0);
        let hi = vec3(3000.0, 2200.0, 615.0);
        let ceiling = ceiling_height(lo, hi);
        let focus = vec3(2100.0, 990.0, 615.0);
        let fit = detail_camera(
            &corners(lo, hi),
            lo,
            hi,
            1.6,
            View::default(),
            focus,
            2.0,
            ceiling,
            true,
        );
        assert_eq!(fit.target, focus);
        assert!(fit.eye.y < ceiling);
        assert!(fit.distance > 0.0);
        assert!(fit.z_far > fit.z_near);
    }

    #[test]
    fn linear_depth_hits_the_near_and_far_planes() {
        assert!((linear_depth(0.0, 100.0, 1000.0) - 100.0).abs() < 0.01);
        assert!((linear_depth(1.0, 100.0, 1000.0) - 1000.0).abs() < 0.01);
        let middle = linear_depth(0.5, 100.0, 1000.0);
        assert!(middle > 100.0 && middle < 1000.0);
    }

    #[test]
    fn depth_downsample_keeps_the_closest_sample() {
        // Bottom-up 2 x 2 buffer: the near sample is on the second row.
        let source = vec![0.9, 0.2, 0.8, 0.1];
        assert_eq!(downsample_depth(&source, 2, 2, 1, 1, 2), vec![0.1]);
    }

    #[test]
    fn a_flat_surface_has_no_contact_occlusion() {
        let camera = test_camera(64, 64);
        let depth = vec![0.5; 64 * 64];
        let ao = screen_ao(&depth, &camera, 200.0);
        assert!(
            ao.iter().all(|&a| a > 0.999),
            "a flat plane must not self-occlude"
        );
    }

    #[test]
    fn a_depth_step_casts_contact_occlusion() {
        let camera = test_camera(64, 64);
        let mut depth = vec![0.4; 64 * 32];
        depth.extend(std::iter::repeat_n(0.6, 64 * 32));
        let ao = screen_ao(&depth, &camera, 400.0);
        assert!(
            ao.iter().any(|&a| a < 0.995),
            "the nearer surface must occlude the farther one"
        );
        assert!(ao.iter().all(|&a| (0.4..=1.0).contains(&a)));
    }

    #[test]
    fn applied_occlusion_darkens_the_image() {
        let mut image = image::RgbaImage::from_raw(1, 1, vec![100, 100, 100, 255]).unwrap();
        apply_ao(&mut image, &[0.5], 1.0);
        assert_eq!(image.get_pixel(0, 0), &image::Rgba([50, 50, 50, 255]));
    }

    #[test]
    fn tone_is_neutral_at_zero_ev_and_6500_k() {
        let tone = Tone::new(0.0, 6500);
        assert!(tone.is_neutral());
        assert_eq!(white_balance_gains(6500), [1.0, 1.0, 1.0]);
        for value in 0..=255u8 {
            assert_eq!(tone.apply([value; 3]), [value; 3], "{value}");
        }
    }

    #[test]
    fn one_ev_doubles_the_light_and_clamps() {
        let tone = Tone::new(1.0, 6500);
        let lit = tone.apply([128, 128, 128]);
        assert!(lit[0] > 128 && lit[0] < 255, "{lit:?}");
        assert_eq!(tone.apply([255; 3]), [255; 3], "white does not clip");
        assert_eq!(tone.apply([0; 3]), [0; 3], "black stays black");
        let down = Tone::new(-1.0, 6500).apply([128; 3]);
        assert!(down[0] < 128 && down[0] > 0, "{down:?}");
        // The exposure is a linear multiplier: two stops are twice one stop.
        let one = f64::from(Tone::new(1.0, 6500).exposure);
        let two = f64::from(Tone::new(2.0, 6500).exposure);
        assert!((two - one * one).abs() < 1e-5);
    }

    #[test]
    fn white_balance_corrects_warm_and_cool_light() {
        let warm = white_balance_gains(3200);
        assert!(
            warm[2] > warm[0],
            "warm light needs more blue than red: {warm:?}"
        );
        assert!((warm[1] - 1.0).abs() < 1e-6, "green is the reference");
        let cool = white_balance_gains(9000);
        assert!(
            cool[0] > cool[2],
            "cool light needs more red than blue: {cool:?}"
        );
        // A neutral grey under warm light comes out cooler, and the other way round.
        let warm_pixel = Tone::new(0.0, 3200).apply([128; 3]);
        assert!(warm_pixel[2] > warm_pixel[0], "{warm_pixel:?}");
        let cool_pixel = Tone::new(0.0, 9000).apply([128; 3]);
        assert!(cool_pixel[0] > cool_pixel[2], "{cool_pixel:?}");
        // Any kelvin stays finite and inside the gain clamp.
        for kelvin in [0, 1000, 2000, 12_000, 40_000] {
            let gains = white_balance_gains(kelvin);
            assert!(
                gains
                    .iter()
                    .all(|gain| gain.is_finite() && (0.25..=4.0).contains(gain)),
                "{kelvin}: {gains:?}"
            );
        }
    }

    #[test]
    fn apply_tone_preserves_alpha() {
        let mut image =
            image::RgbaImage::from_raw(2, 1, vec![100, 100, 100, 40, 200, 200, 200, 255]).unwrap();
        apply_tone(&mut image, Tone::new(1.0, 6500));
        assert_eq!(image.get_pixel(0, 0)[3], 40);
        assert_eq!(image.get_pixel(1, 0)[3], 255);
        let mut untouched = image::RgbaImage::from_raw(1, 1, vec![10, 20, 30, 40]).unwrap();
        apply_tone(&mut untouched, Tone::neutral());
        assert_eq!(untouched.get_pixel(0, 0), &image::Rgba([10, 20, 30, 40]));
    }

    #[test]
    fn safe_frame_outline_is_deterministic_and_inside_the_picture() {
        assert_eq!(safe_frame_rect(2400, 1500), (120, 75, 2279, 1424));
        let mut first = image::RgbaImage::from_pixel(20, 10, image::Rgba([80, 80, 80, 255]));
        let mut second = first.clone();
        draw_safe_frame(&mut first);
        draw_safe_frame(&mut second);
        assert_eq!(
            first, second,
            "the same picture always draws the same frame"
        );
        let (left, top, ..) = safe_frame_rect(20, 10);
        assert_ne!(first.get_pixel(left, top), &image::Rgba([80, 80, 80, 255]));
        assert_eq!(
            first.get_pixel(10, 5),
            &image::Rgba([80, 80, 80, 255]),
            "the inside stays untouched"
        );
        assert_eq!(
            first.get_pixel(0, 0),
            &image::Rgba([80, 80, 80, 255]),
            "the border outside the frame stays"
        );
    }

    #[test]
    fn orthographic_depth_is_linear_between_the_planes() {
        assert!((linear_depth_orthographic(0.0, 100.0, 1000.0) - 100.0).abs() < 0.01);
        assert!((linear_depth_orthographic(1.0, 100.0, 1000.0) - 1000.0).abs() < 0.01);
        assert!((linear_depth_orthographic(0.5, 100.0, 1000.0) - 550.0).abs() < 0.01);
    }

    #[test]
    fn studio_dome_has_a_bright_softbox() {
        let key = vec3(-0.55, 0.82, 0.50).normalize();
        let overhead = vec3(0.10, 1.0, 0.10).normalize();
        let sky = environment_color(vec3(0.0, 1.0, 0.0), key, overhead);
        let softbox = environment_color(key, key, overhead);
        assert!(
            softbox[0] > sky[0],
            "the softbox is brighter than the zenith"
        );
        let floor = environment_color(vec3(0.0, -1.0, 0.0), key, overhead);
        assert!(
            floor[0] < sky[0],
            "the floor of the dome is darker than the sky"
        );
    }

    #[test]
    fn camera_frames_every_corner_from_any_angle() {
        let boxes = [
            (vec3(-18.0, 0.0, -18.0), vec3(3300.0, 2100.0, 1838.0)),
            (vec3(0.0, 0.0, 0.0), vec3(3000.0, 2200.0, 615.0)),
        ];
        for (lo, hi) in boxes {
            for (yaw, pitch) in [(38.0, 22.0), (0.0, 0.0), (90.0, 45.0), (0.0, 85.0)] {
                let fit = fit_camera(lo, hi, 1.6, View { yaw, pitch }, FOV_Y);
                for corner in corners(lo, hi) {
                    let (x, y) = fit
                        .project(corner, 1.6)
                        .unwrap_or_else(|| panic!("corner {corner:?} is behind the camera"));
                    assert!(x.abs() <= 1.0, "x {x} at yaw {yaw} pitch {pitch}");
                    assert!(y.abs() <= 1.0, "y {y} at yaw {yaw} pitch {pitch}");
                    let depth = fit.depth(corner);
                    assert!(depth >= fit.z_near && depth <= fit.z_far);
                }
            }
        }
    }

    #[test]
    fn camera_is_tight_enough_to_fill_the_frame() {
        let lo = vec3(-18.0, 0.0, -18.0);
        let hi = vec3(3300.0, 2100.0, 1838.0);
        let fit = fit_camera(lo, hi, 1.6, View::default(), FOV_Y);
        let reach = corners(lo, hi)
            .into_iter()
            .filter_map(|corner| fit.project(corner, 1.6))
            .map(|(x, y)| x.abs().max(y.abs()))
            .fold(0.0_f32, f32::max);
        assert!(reach > 0.85, "the model only reaches {reach} of the frame");
    }

    #[test]
    fn orthographic_camera_keeps_the_fitted_frame() {
        let lo = vec3(-18.0, 0.0, -18.0);
        let hi = vec3(3300.0, 2100.0, 1838.0);
        let fit = fit_camera(lo, hi, 1.6, View::default(), FOV_Y);
        // The same construction the renderer uses for an orthographic document: three-d scales
        // the height argument by the eye-to-target distance.
        let camera = Camera::new_orthographic(
            Viewport::new_at_origo(1600, 1000),
            fit.eye,
            fit.target,
            vec3(0.0, 1.0, 0.0),
            2.0 * (FOV_Y.to_radians() * 0.5).tan(),
            fit.z_near,
            fit.z_far,
        );
        let view_projection = camera.projection() * camera.view();
        for corner in corners(lo, hi) {
            let clip = view_projection * vec4(corner.x, corner.y, corner.z, 1.0);
            assert!(clip.w > 0.0);
            assert!(
                (clip.x / clip.w).abs() <= 1.0,
                "x {} at {corner:?}",
                clip.x / clip.w
            );
            assert!(
                (clip.y / clip.w).abs() <= 1.0,
                "y {} at {corner:?}",
                clip.y / clip.w
            );
        }
    }

    #[test]
    fn view_direction_starts_at_the_front() {
        let direction = View {
            yaw: 0.0,
            pitch: 0.0,
        }
        .direction();
        assert!((direction - vec3(0.0, 0.0, 1.0)).magnitude() < 1e-5);
        let top = View {
            yaw: 0.0,
            pitch: 90.0,
        }
        .clamped()
        .direction();
        assert!(top.y > 0.99);
    }

    /// A front-facing door or drawer panel: thickness along Z, so motion::motions recognises it.
    fn front(kind: design::Kind, origin: [f64; 3], size: [f64; 3]) -> Part {
        Part {
            owner: 1,
            id: 0,
            key: String::new(),
            kind,
            panel: Panel {
                name: "front".into(),
                pos: String::new(),
                designation: String::new(),
                material: "Board 18".into(),
                thickness: size[2],
                segs: Vec::new(),
                size: (size[0], size[1]),
                texture: Texture::Default,
                edges: Vec::new(),
                frame: Some(Frame {
                    origin,
                    x: [1.0, 0.0, 0.0],
                    y: [0.0, 1.0, 0.0],
                    z: [0.0, 0.0, 1.0],
                }),
                holes: Vec::new(),
                grooves: Vec::new(),
            },
            origin,
            size,
        }
    }

    #[test]
    fn opening_turns_doors_and_slides_drawers() {
        let project = Project::new("Open");
        let closed = vec![
            front(design::Kind::Door, [0.0, 0.0, 0.0], [400.0, 700.0, 18.0]),
            front(
                design::Kind::Drawer,
                [600.0, 0.0, 0.0],
                [500.0, 200.0, 18.0],
            ),
        ];

        // The default keeps the current picture: every frame stays where the builder put it.
        let mut same = closed.clone();
        apply_opening(&mut same, &project, 0.0, 0.0);
        assert_eq!(same, closed);

        let mut opened = closed.clone();
        apply_opening(&mut opened, &project, 1.0, 1.0);
        // A door turns about its hinge edge: its free edge comes out in front of the cabinet.
        let edge = |p: &Part| p.panel.frame.unwrap().apply([p.panel.size.0, 0.0, 0.0]);
        let before = edge(&closed[0]);
        let after = edge(&opened[0]);
        assert!(
            after[2] > before[2] + closed[0].panel.size.0 * 0.95,
            "{before:?} → {after:?}"
        );
        assert!(
            opened[0].panel.frame.unwrap().z[0].abs() > 0.5,
            "the door faces sideways when open"
        );
        // A drawer front slides straight out.
        let drawer_z = |parts: &[Part]| parts[1].panel.frame.unwrap().origin[2];
        assert!(
            drawer_z(&opened) > drawer_z(&closed) + 50.0,
            "{} → {}",
            drawer_z(&closed),
            drawer_z(&opened)
        );
        // Half the fraction is half the movement.
        let mut half = closed.clone();
        apply_opening(&mut half, &project, 0.5, 1.0);
        let half_z = edge(&half[0])[2];
        assert!(half_z > before[2] && half_z < after[2]);

        // A part that cannot be moved is left closed instead of panicking.
        let mut frame_less = closed.clone();
        frame_less[0].panel.frame = None;
        apply_opening(&mut frame_less, &project, 1.0, 1.0);
        assert!(frame_less[0].panel.frame.is_none());
    }

    /// A test panorama: the green channel falls from the zenith to the nadir and the red channel
    /// marks the longitude, so every direction has its own colour.
    fn panorama() -> Equirectangular {
        let (width, height) = (16u32, 8u32);
        let mut rgba = Vec::with_capacity((width * height * 4) as usize);
        for y in 0..height {
            for x in 0..width {
                let sky = 255 - (y * 255 / (height - 1)) as u8;
                rgba.extend_from_slice(&[(x as u8) * 16, sky, 64, 255]);
            }
        }
        Equirectangular::new(width, height, rgba).unwrap()
    }

    fn encoded_png(image: &image::RgbaImage) -> Vec<u8> {
        let mut png = Cursor::new(Vec::new());
        image::DynamicImage::ImageRgba8(image.clone())
            .write_to(&mut png, image::ImageFormat::Png)
            .unwrap();
        png.into_inner()
    }

    #[test]
    fn cube_map_conversion_is_deterministic_and_keeps_the_orientation() {
        let image = panorama();
        let size = 9;
        let faces = equirectangular_to_cube(&image, size);
        assert_eq!(
            faces,
            equirectangular_to_cube(&image, size),
            "the conversion is a pure function of the image"
        );
        assert!(
            faces
                .iter()
                .all(|face| face.len() == (size * size) as usize),
            "every face is size × size"
        );

        // The centre texel of an odd face looks exactly along that face's axis, in three-d's
        // side order: right, left, top, bottom, front, back.
        let centre = ((size / 2) * size + size / 2) as usize;
        let centres: Vec<[u8; 4]> = faces.iter().map(|face| face[centre]).collect();
        assert!(
            centres[2][1] > 240,
            "the top face sees the zenith: {:?}",
            centres[2]
        );
        assert!(
            centres[3][1] < 15,
            "the bottom face sees the nadir: {:?}",
            centres[3]
        );
        // Longitude: the panorama marks it in the red channel, so the order of the side faces
        // shows that +Z is a quarter turn from +X and -Z the other way.
        assert!(
            centres[4][0] > centres[0][0],
            "+Z is three quarters across: {:?} {:?}",
            centres[4],
            centres[0]
        );
        assert!(
            centres[0][0] > centres[5][0],
            "-Z is one quarter across: {:?} {:?}",
            centres[0],
            centres[5]
        );
        assert_ne!(
            faces[0], faces[1],
            "the right and left faces see different longitudes"
        );
        assert_ne!(
            faces[4], faces[5],
            "the front and back faces see different longitudes"
        );
        // Sampling one direction twice cannot drift.
        let direction = vec3(0.3, 0.5, -0.8);
        assert_eq!(
            sample_equirectangular(&image, direction),
            sample_equirectangular(&image, direction)
        );
    }

    #[test]
    fn hdr_panorama_keeps_float_radiance_and_orientation() {
        let (width, height) = (16u32, 8u32);
        let mut rgb = Vec::new();
        for y in 0..height {
            for x in 0..width {
                let sky = 4.0 * (1.0 - y as f32 / (height - 1) as f32) + 0.25;
                rgb.push([x as f32 * 8.0 + 100.0, sky, 0.5]);
            }
        }
        let image = HdrEquirectangular::new(width, height, rgb).unwrap();
        let size = 9;
        let faces = hdr_equirectangular_to_cube(&image, size);
        assert_eq!(faces, hdr_equirectangular_to_cube(&image, size));
        assert!(
            faces
                .iter()
                .all(|face| face.len() == (size * size) as usize)
        );
        let centre = ((size / 2) * size + size / 2) as usize;
        assert!(
            faces[2][centre][1] > 4.0,
            "the top face keeps highlights above 1: {:?}",
            faces[2][centre]
        );
        assert!(
            faces[3][centre][1] < 0.5,
            "the bottom face sees the nadir: {:?}",
            faces[3][centre]
        );
        assert!(
            faces[4][centre][0] > faces[0][centre][0],
            "+Z is three quarters across"
        );
        assert!(
            faces[0][centre][0] > faces[5][centre][0],
            "-Z is one quarter across"
        );
        assert!(faces[0] != faces[1]);
        let direction = vec3(0.3, 0.5, -0.8);
        assert_eq!(
            sample_hdr_equirectangular(&image, direction),
            sample_hdr_equirectangular(&image, direction)
        );
        // Broken texels are sanitised instead of poisoning the radiance.
        let cleaned =
            HdrEquirectangular::new(2, 1, vec![[-1.0, f32::NAN, f32::INFINITY], [2.0, 3.0, 4.0]])
                .unwrap();
        let sampled = sample_hdr_equirectangular(&cleaned, vec3(1.0, 0.0, 0.0));
        assert!(sampled.iter().all(|v| v.is_finite() && *v >= 0.0));
        assert!(HdrEquirectangular::new(4, 4, vec![[0.0; 3]; 3]).is_err());
    }

    #[test]
    fn hdr_files_decode_into_float_panoramas() {
        let pixels = [
            image::Rgb([4.0_f32, 2.0, 0.5]),
            image::Rgb([0.25, 1.5, 8.0]),
        ];
        let mut hdr = Cursor::new(Vec::new());
        image::codecs::hdr::HdrEncoder::new(&mut hdr)
            .encode(&pixels, 2, 1)
            .unwrap();
        let decoded = decode_panorama(hdr.get_ref(), "studio.hdr").unwrap();
        let EnvironmentImage::Hdr(image) = decoded else {
            panic!("HDR bytes should decode as a float panorama");
        };
        assert_eq!((image.width, image.height), (2, 1));
        assert!(
            image.rgb[0][0] > 3.5 && image.rgb[1][2] > 7.0,
            "float highlights survive: {:?}",
            image.rgb
        );
        // The LDR-only loader refuses HDR bytes instead of clipping them.
        assert!(decode_environment(hdr.get_ref(), "studio.hdr").is_err());
    }

    #[test]
    fn environment_files_decode_and_report_a_clear_error() {
        let source =
            image::RgbaImage::from_raw(2, 1, vec![10, 20, 30, 255, 40, 50, 60, 255]).unwrap();
        let environment = decode_environment(&encoded_png(&source), "test.png").unwrap();
        assert_eq!((environment.width, environment.height), (2, 1));
        assert_eq!(&environment.rgba[..8], &[10, 20, 30, 255, 40, 50, 60, 255]);

        let missing =
            load_environment(Path::new("/nonexistent/cabinetcraft/studio.hdr")).unwrap_err();
        assert!(missing.contains("studio.hdr"), "{missing}");
        let broken = decode_environment(b"not an image", "broken.webp").unwrap_err();
        assert!(broken.contains("broken.webp"), "{broken}");
        // A buffer that does not match its dimensions is refused instead of sampled out of bounds.
        assert!(Equirectangular::new(4, 4, vec![0; 8]).is_err());
        assert!(Equirectangular::new(0, 8, Vec::new()).is_err());
    }

    #[test]
    fn a_document_without_environment_keeps_the_studio_light() {
        let options = Options::default();
        assert_eq!(
            options.environment, None,
            "the studio dome is the default light"
        );
        assert!((options.environment_intensity - 1.0).abs() < 1e-6);
        assert!(
            (ambient_intensity(1.0) - 0.40).abs() < 1e-6,
            "the default keeps the studio as it was"
        );
        assert!(
            ambient_intensity(0.0).abs() < 1e-6,
            "0 turns the environment light off"
        );
        assert!((ambient_intensity(4.0) - 1.60).abs() < 1e-6);
        assert!(ambient_intensity(-1.0).abs() < 1e-6, "the range is clamped");
        assert!((ambient_intensity(9.0) - 1.60).abs() < 1e-6);
    }
}
