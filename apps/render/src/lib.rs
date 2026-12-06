//! Render a .dcraft project to PNG with three-d (OpenGL).
//!
//! This is intentionally independent from the design viewport (wgpu): the render
//! helper runs in its own process, uses an invisible winit window and an offscreen
//! render target, then writes a PNG. Materials are grouped from the same
//! design::build + mesh::build pipeline the other adapters use.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use dowel::design::{self, Material, Part, Project};
use dowel::mesh;
use three_d::*;
use winit::dpi::LogicalSize;
use winit::event_loop::EventLoop;
use winit::window::WindowBuilder;

/// Output width, pixels.
pub const DEFAULT_WIDTH: u32 = 1600;
/// Output height, pixels.
pub const DEFAULT_HEIGHT: u32 = 1000;
/// Camera yaw from the front (+Z) towards +X, degrees.
pub const DEFAULT_YAW: f32 = 38.0;
/// Camera pitch above the floor, degrees.
pub const DEFAULT_PITCH: f32 = 22.0;
/// Vertical field of view, degrees.
pub const FOV_Y: f32 = 35.0;
/// Directional shadow map size, pixels.
const SHADOW_TEXTURE: u32 = 4096;
/// Internal supersampling factor for the default render.
pub const DEFAULT_SUPERSAMPLE: u32 = 3;
/// Cube map face size for the procedural studio environment.
const ENVIRONMENT_SIZE: u32 = 128;
/// Margin around the fitted silhouette, as a factor of the exact fit.
const FRAME_MARGIN: f32 = 1.05;
/// Default texture tile on parts, mm (length along the grain × width).
pub const DEFAULT_TEXTURE_TILE: [f32; 2] = [1000.0, 1000.0];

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

/// Render parameters.
#[derive(Clone, Debug)]
pub struct Options {
    pub width: u32,
    pub height: u32,
    pub view: View,
    /// Cast a shadow from the key light.
    pub shadows: bool,
    /// Render at this multiple of the output size and downscale (1 disables it).
    pub supersample: u32,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            width: DEFAULT_WIDTH,
            height: DEFAULT_HEIGHT,
            view: View::default(),
            shadows: true,
            supersample: DEFAULT_SUPERSAMPLE,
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
pub fn bounds(groups: &[Group]) -> Option<(Vec3, Vec3)> {
    let mut lo = vec3(f32::MAX, f32::MAX, f32::MAX);
    let mut hi = vec3(f32::MIN, f32::MIN, f32::MIN);
    let mut any = false;
    for position in groups.iter().flat_map(|g| &g.positions) {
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
    uvs.iter().map(|uv| vec2(uv.x / tile.x, uv.y / tile.y)).collect()
}

/// Resolves a project texture reference: relative paths are relative to the
/// .dcraft file, absolute paths are used as they are.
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
    project.materials.iter().find(|material| material.name == name)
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

/// Resolved appearance for one grouped material.
struct Surface {
    look: Look,
    texture: Option<CpuTexture>,
    tile: [f32; 2],
}

/// Palette plus project texture for a material name.
fn surface(project: &Project, project_dir: &Path, name: &str) -> Surface {
    let look = material_look(name);
    let Some(material) = find_material(project, name) else {
        return Surface {
            look,
            texture: None,
            tile: DEFAULT_TEXTURE_TILE,
        };
    };
    let tile = texture_tile(material.texture_size);
    let Some(reference) = material.texture.as_deref() else {
        return Surface {
            look,
            texture: None,
            tile,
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
        },
        Err(error) => {
            eprintln!("dowel-render: texture for \"{name}\" skipped: {error}");
            Surface {
                look,
                texture: None,
                tile,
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

/// Renders project_path into output (PNG).
pub fn render(project_path: &Path, output: &Path, options: &Options) -> Result<Report, String> {
    let text = std::fs::read_to_string(project_path)
        .map_err(|e| format!("{}: {e}", project_path.display()))?;
    let project = Project::load(&text).map_err(|e| format!("{}: {e}", project_path.display()))?;
    let parts = design::build(&project).map_err(|e| format!("{}: {e}", project_path.display()))?;
    let mesh = mesh::build(&parts, |_| false);
    for (index, error) in &mesh.errors {
        eprintln!("dowel-render: part {index}: {error}");
    }
    let groups = groups(&parts, &mesh);
    let Some((lo, hi)) = bounds(&groups) else {
        return Err("the project has no 3D parts".into());
    };

    let width = options.width.max(2);
    let height = options.height.max(2);
    let supersample = options.supersample.clamp(1, 4);
    let render_width = width * supersample;
    let render_height = height * supersample;

    let window = hidden_window(width, height)?;
    let context = window.gl();
    let project_dir = project_path.parent().unwrap_or_else(|| Path::new("."));
    let mut textures_used = 0;
    let mut meshes = Vec::with_capacity(groups.len());
    for group in &groups {
        let surface = surface(&project, project_dir, &group.material);
        if surface.texture.is_some() {
            textures_used += 1;
        }
        let uvs = match surface.texture {
            Some(_) => tile_uvs(&group.uvs, surface.tile),
            None => group.uvs.clone(),
        };
        let cpu = CpuMesh {
            positions: Positions::F32(group.positions.clone()),
            indices: Indices::U32(group.indices.clone()),
            normals: Some(group.normals.clone()),
            uvs: Some(uvs),
            ..Default::default()
        };
        let material = CpuMaterial {
            name: group.material.clone(),
            albedo: surface.look.albedo,
            albedo_texture: surface.texture,
            roughness: surface.look.roughness,
            metallic: surface.look.metallic,
            lighting_model: LightingModel::Cook(
                NormalDistributionFunction::TrowbridgeReitzGGX,
                GeometryFunction::SmithSchlickGGX,
            ),
            ..Default::default()
        };
        meshes.push(Gm::new(
            Mesh::new(&context, &cpu),
            PhysicalMaterial::new_opaque(&context, &material),
        ));
    }

    let center = (lo + hi) * 0.5;
    let radius = (hi - lo).magnitude() * 0.5;
    let studio = cyclorama(&context, center, lo, hi, radius)?;
    let floor = porcelain_floor(&context, center, lo, hi, radius)?;

    let points: Vec<Vec3> = groups
        .iter()
        .flat_map(|group| group.positions.iter().copied())
        .collect();
    let aspect = render_width as f32 / render_height as f32;
    let fit = fit_camera_points(&points, lo, hi, aspect, options.view, FOV_Y);

    // A small procedural studio: a graded dome with two softboxes. It gives the
    // glossy boards something to reflect and fills the shadow side with neutral light.
    let environment_map = studio_environment(&context);
    let ambient = AmbientLight::new_with_environment(&context, 0.38, Srgba::WHITE, &environment_map);
    let mut key = DirectionalLight::new(
        &context,
        2.2,
        Srgba::new(255, 247, 235, 255),
        vec3(0.55, -1.0, -0.72).normalize(),
    );
    let fill = DirectionalLight::new(
        &context,
        0.45,
        Srgba::new(220, 230, 244, 255),
        vec3(-0.85, -0.50, 0.60).normalize(),
    );
    let rim = DirectionalLight::new(
        &context,
        1.8,
        Srgba::new(255, 250, 242, 255),
        vec3(-0.25, -0.30, 0.92).normalize(),
    );
    // Large, unattenuated point lights act as softboxes: their direction changes
    // across a panel, so flat fronts get a gentle falloff and a real specular
    // highlight instead of the constant response of a directional light.
    let softbox = PointLight::new(
        &context,
        1.0,
        Srgba::new(255, 244, 228, 255),
        center + vec3(-1.8, 2.8, 1.7) * radius,
        Attenuation {
            constant: 1.0,
            linear: 0.0,
            quadratic: 0.0,
        },
    );
    let back_softbox = PointLight::new(
        &context,
        1.0,
        Srgba::new(228, 236, 250, 255),
        center + vec3(1.2, 2.2, -3.0) * radius,
        Attenuation {
            constant: 1.0,
            linear: 0.0,
            quadratic: 0.0,
        },
    );
    if options.shadows {
        key.generate_shadow_map(SHADOW_TEXTURE, meshes.iter())
            .map_err(|e| format!("shadow map: {e}"))?;
    }
    let lights: Vec<&dyn Light> = vec![&ambient, &key, &fill, &rim, &softbox, &back_softbox];

    let mut camera = Camera::new_perspective(
        Viewport::new_at_origo(render_width, render_height),
        fit.eye,
        fit.target,
        vec3(0.0, 1.0, 0.0),
        Rad(FOV_Y.to_radians()),
        fit.z_near,
        fit.z_far,
    );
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
    let objects: Vec<&dyn Object> = meshes
        .iter()
        .map(|mesh| mesh as &dyn Object)
        .chain([&studio as &dyn Object, &floor as &dyn Object])
        .collect();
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
    let depth = downsample_depth(&depth, render_width, render_height, width, height, supersample);
    let screen_camera = ScreenCamera::new(fit, width, height, aspect);
    let world_radius = ((hi - lo).magnitude() * 0.04).clamp(8.0, 140.0);
    let ao = screen_ao(&depth, &screen_camera, world_radius);
    apply_ao(&mut image, &ao, 0.9);
    image
        .save_with_format(output, image::ImageFormat::Png)
        .map_err(|e| format!("{}: {e}", output.display()))?;

    Ok(Report {
        parts: parts.len(),
        triangles: mesh.indices.len() / 3,
        materials: groups.len(),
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

/// The camera state needed to turn a depth pixel into a view-space position.
struct ScreenCamera {
    fit: CameraFit,
    width: u32,
    height: u32,
    tan_y: f32,
    aspect: f32,
    forward: Vec3,
    right: Vec3,
    up: Vec3,
}

impl ScreenCamera {
    fn new(fit: CameraFit, width: u32, height: u32, aspect: f32) -> Self {
        let forward = (fit.target - fit.eye).normalize();
        let right = camera_right(forward);
        let up = right.cross(forward);
        Self {
            fit,
            width,
            height,
            tan_y: (FOV_Y.to_radians() * 0.5).tan(),
            aspect,
            forward,
            right,
            up,
        }
    }

    fn position(&self, x: u32, y: u32, depth: f32) -> Vec3 {
        let ndc_x = 2.0 * (x as f32 + 0.5) / self.width as f32 - 1.0;
        let ndc_y = 1.0 - 2.0 * (y as f32 + 0.5) / self.height as f32;
        self.fit.eye
            + self.forward * depth
            + self.right * (ndc_x * self.tan_y * self.aspect * depth)
            + self.up * (ndc_y * self.tan_y * depth)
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
        .map(|&d| {
            if d >= 0.9999 {
                1e10
            } else {
                linear_depth(d, camera.fit.z_near, camera.fit.z_far)
            }
        })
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
            let factor = 1.0 - 0.55 * (occlusion / OFFSETS.len() as f32);
            ao[index] = factor.clamp(0.55, 1.0);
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

/// Cream porcelain floor: one 600 mm tile per texture repeat, thin grout lines.
/// It sits a hair above the sweep so the tiles read as a real floor, not a gradient.
fn porcelain_floor(
    context: &Context,
    center: Vec3,
    lo: Vec3,
    hi: Vec3,
    radius: f32,
) -> Result<Gm<Mesh, PhysicalMaterial>, String> {
    let width = (hi.x - lo.x) + radius * 8.0;
    let depth = radius * 12.0;
    let left = center.x - width * 0.5;
    let z_back = lo.z - (radius * 0.02).max(10.0);
    let z_front = z_back + depth;
    let y = lo.y - 0.45;
    let tile = 600.0f32;
    let corners = [(left, z_back), (left + width, z_back), (left + width, z_front), (left, z_front)];
    let mut positions = Vec::with_capacity(4);
    let mut normals = Vec::with_capacity(4);
    let mut uvs = Vec::with_capacity(4);
    for (x, z) in corners {
        positions.push(vec3(x, y, z));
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
        roughness: 0.3,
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

/// A seamless studio sweep: a vertical wall, a quarter-round cove and a floor
/// in one mesh. The baked vertical gradient makes the wall-to-floor transition
/// read as a cyclorama instead of two intersecting planes.
fn cyclorama(
    context: &Context,
    center: Vec3,
    lo: Vec3,
    hi: Vec3,
    radius: f32,
) -> Result<Gm<Mesh, PhysicalMaterial>, String> {
    let width = (hi.x - lo.x) + radius * 8.0;
    let floor_y = lo.y - 0.5;
    let z_back = lo.z - (radius * 0.03).max(25.0);
    let z_front = center.z + radius * 7.0;
    let cove = (radius * 0.35).clamp(60.0, 900.0);
    let y_wall = floor_y + cove;
    let y_top = hi.y + radius * 2.5;
    let z_center = z_back + cove;

    // Cross-section in the Z-Y plane, from wall top to floor front, with the
    // inward normal for each point. The cove joins the two with a quarter arc.
    let mut section: Vec<([f32; 2], [f32; 2])> = Vec::new();
    section.push(([z_back, y_top], [1.0, 0.0]));
    section.push(([z_back, y_wall], [1.0, 0.0]));
    let steps = 16;
    for i in 1..=steps {
        let angle = std::f32::consts::PI + std::f32::consts::FRAC_PI_2 * i as f32 / steps as f32;
        let (sin, cos) = angle.sin_cos();
        section.push(([z_center + cove * cos, floor_y + cove + cove * sin], [-cos, -sin]));
    }
    section.push(([z_front, floor_y], [0.0, 1.0]));

    // Cumulative length gives an even gradient across wall, cove and floor.
    let mut lengths = Vec::with_capacity(section.len());
    let mut total = 0.0;
    for pair in section.windows(2) {
        let (a, b) = (pair[0].0, pair[1].0);
        total += ((b[0] - a[0]).powi(2) + (b[1] - a[1]).powi(2)).sqrt();
        lengths.push(total);
    }
    let total = total.max(1.0);

    let left = center.x - width * 0.5;
    let right = center.x + width * 0.5;
    let mut positions = Vec::with_capacity(section.len() * 2);
    let mut normals = Vec::with_capacity(section.len() * 2);
    let mut uvs = Vec::with_capacity(section.len() * 2);
    let mut indices = Vec::new();
    for (j, ([z, y], [nz, ny])) in section.iter().enumerate() {
        let v = if j == 0 { 0.0 } else { lengths[j - 1] / total };
        positions.push(vec3(left, *y, *z));
        normals.push(vec3(0.0, *ny, *nz));
        uvs.push(vec2(0.0, v));
        positions.push(vec3(right, *y, *z));
        normals.push(vec3(0.0, *ny, *nz));
        uvs.push(vec2(1.0, v));
        if j > 0 {
            let a = ((j - 1) * 2) as u32;
            let b = (j * 2) as u32;
            indices.extend([a, b, a + 1, a + 1, b, b + 1]);
        }
    }

    let cpu = CpuMesh {
        positions: Positions::F32(positions),
        indices: Indices::U32(indices),
        normals: Some(normals),
        uvs: Some(uvs),
        ..Default::default()
    };
    let material = CpuMaterial {
        name: "studio cyclorama".into(),
        albedo: Srgba::WHITE,
        albedo_texture: Some(studio_texture()),
        roughness: 0.78,
        metallic: 0.0,
        ..Default::default()
    };
    Ok(Gm::new(
        Mesh::new(context, &cpu),
        PhysicalMaterial::new_opaque(context, &material),
    ))
}

/// Baked studio sweep gradient: deeper neutral at the top of the wall, a lift
/// through the cove and a light warm floor.
fn studio_texture() -> CpuTexture {
    let height = 512u32;
    let mut rgba = Vec::with_capacity((height * 4) as usize);
    for row in 0..height {
        let t = row as f32 / (height - 1) as f32;
        let top = [151.0, 150.0, 148.0];
        let mid = [178.0, 175.0, 169.0];
        let floor = [198.0, 194.0, 187.0];
        let color = if t < 0.45 {
            mix_rgb(top, mid, smoothstep(0.0, 0.45, t))
        } else {
            mix_rgb(mid, floor, smoothstep(0.45, 0.92, t))
        };
        for _ in 0..4 {
            rgba.extend_from_slice(&color_to_bytes(color));
        }
    }
    rgba_texture("studio sweep gradient", 4, height, rgba)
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
        .with_title("dowel-render")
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
    use dowel::geom::Frame;
    use dowel::panel::{Panel, Texture};
    use std::io::Cursor;

    fn part(material: &str) -> Part {
        Part {
            owner: 1,
            id: 0,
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
        assert!(stone.roughness < taupe.roughness, "stone is glossier than taupe");
        assert!(white.roughness >= 0.45, "matte white stays diffuse");
        assert_eq!(white.metallic, 0.0);
    }

    #[test]
    fn texture_tint_keeps_white_neutral_and_warms_wood() {
        let wood = texture_tint(material_look("Mallorca"));
        assert!(wood.r > wood.g && wood.g > wood.b, "the oak tint is warm");
        assert!(wood.r < 250, "the pale oak scan gains a little density");
        let white = texture_tint(material_look("White 15"));
        assert!(white.r.min(white.g).min(white.b) >= 248, "white stays white");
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
        assert!(tile_uvs(&uvs, [0.0, 0.0]).iter().all(|uv| uv.x.is_finite() && uv.y.is_finite()));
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
        let source = image::RgbaImage::from_raw(2, 1, vec![10, 20, 30, 255, 40, 50, 60, 255]).unwrap();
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
        )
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
        assert!(ao.iter().all(|&a| a > 0.999), "a flat plane must not self-occlude");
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
    fn studio_dome_has_a_bright_softbox() {
        let key = vec3(-0.55, 0.82, 0.50).normalize();
        let overhead = vec3(0.10, 1.0, 0.10).normalize();
        let sky = environment_color(vec3(0.0, 1.0, 0.0), key, overhead);
        let softbox = environment_color(key, key, overhead);
        assert!(softbox[0] > sky[0], "the softbox is brighter than the zenith");
        let floor = environment_color(vec3(0.0, -1.0, 0.0), key, overhead);
        assert!(floor[0] < sky[0], "the floor of the dome is darker than the sky");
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
}
