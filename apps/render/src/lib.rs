//! Render a `.dcraft` project to PNG with three-d (OpenGL).
//!
//! This is intentionally independent from the design viewport (wgpu): the render
//! helper runs in its own process, uses an invisible winit window and an offscreen
//! render target, then writes a PNG. Materials are grouped from the same
//! `design::build` + `mesh::build` pipeline the other adapters use.

use std::collections::BTreeMap;
use std::path::Path;

use dowel::design::{self, Part, Project};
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
const SHADOW_TEXTURE: u32 = 2048;
/// Internal supersampling factor for the default render.
const DEFAULT_SUPERSAMPLE: u32 = 2;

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

/// Colour and roughness for a material name.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Look {
    pub albedo: Srgba,
    pub roughness: f32,
}

/// Maps the project material names to a small board palette. Names are matched in
/// lower case, so "Taupe 18", "Blanco brillante" and "Mesada 40" all resolve.
pub fn material_look(material: &str) -> Look {
    let name = material.to_lowercase();
    let gloss = name.contains("brillante") || name.contains("gloss") || name.contains("lacado");
    let albedo = if name.contains("taupe") {
        Srgba::new(150, 128, 114, 255)
    } else if name.contains("mesada")
        || name.contains("counter")
        || name.contains("granito")
        || name.contains("encimera")
    {
        Srgba::new(136, 134, 130, 255)
    } else if name.contains("nogal") || name.contains("walnut") {
        Srgba::new(96, 68, 48, 255)
    } else if name.contains("roble") || name.contains("oak") || name.contains("madera") {
        Srgba::new(176, 137, 92, 255)
    } else if name.contains("gris") || name.contains("gray") || name.contains("grey") {
        Srgba::new(150, 150, 148, 255)
    } else if name.contains("negro") || name.contains("black") {
        Srgba::new(48, 48, 48, 255)
    } else {
        // White and unknown materials: a warm off-white keeps the boards readable.
        Srgba::new(238, 237, 233, 255)
    };
    let stone = name.contains("mesada")
        || name.contains("counter")
        || name.contains("granito")
        || name.contains("encimera");
    Look {
        albedo,
        roughness: if gloss {
            0.18
        } else if stone {
            0.55
        } else {
            0.62
        },
    }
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
    /// Returns `None` when the point is behind the camera.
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
    let distance = (distance * 1.03).max(1.0);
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

/// Renders `project_path` into `output` (PNG).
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

    let mut meshes = Vec::with_capacity(groups.len());
    for group in &groups {
        let cpu = CpuMesh {
            positions: Positions::F32(group.positions.clone()),
            indices: Indices::U32(group.indices.clone()),
            normals: Some(group.normals.clone()),
            uvs: Some(group.uvs.clone()),
            ..Default::default()
        };
        let look = material_look(&group.material);
        let material = CpuMaterial {
            albedo: look.albedo,
            roughness: look.roughness,
            metallic: 0.0,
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
    let floor = ground(&context, center, lo.y, radius)?;
    let wall = backdrop(&context, center, lo, hi, radius)?;

    let points: Vec<Vec3> = groups
        .iter()
        .flat_map(|group| group.positions.iter().copied())
        .collect();
    let aspect = render_width as f32 / render_height as f32;
    let fit = fit_camera_points(&points, lo, hi, aspect, options.view, FOV_Y);

    let ambient = AmbientLight::new(&context, 0.50, Srgba::WHITE);
    let mut key = DirectionalLight::new(
        &context,
        2.0,
        Srgba::new(255, 249, 239, 255),
        vec3(0.45, -1.0, -0.50),
    );
    let fill = DirectionalLight::new(
        &context,
        0.70,
        Srgba::new(226, 234, 246, 255),
        vec3(-0.70, -0.35, 0.45),
    );
    if options.shadows {
        key.generate_shadow_map(SHADOW_TEXTURE, meshes.iter())
            .map_err(|e| format!("shadow map: {e}"))?;
    }
    let lights: Vec<&dyn Light> = vec![&ambient, &key, &fill];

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
    target.clear(ClearState::color_and_depth(0.92, 0.92, 0.91, 1.0, 1.0));
    let objects: Vec<&dyn Object> = meshes
        .iter()
        .map(|mesh| mesh as &dyn Object)
        .chain([&floor as &dyn Object, &wall as &dyn Object])
        .collect();
    target.render(&camera, &objects, &lights);
    let pixels: Vec<[u8; 4]> = target.read_color();
    let bytes: Vec<u8> = pixels.iter().flatten().copied().collect();
    let image = image::RgbaImage::from_raw(render_width, render_height, bytes)
        .ok_or("the render target returned an unexpected size")?;
    let image = if supersample == 1 {
        image
    } else {
        image::imageops::resize(&image, width, height, image::imageops::FilterType::Lanczos3)
    };
    image
        .save_with_format(output, image::ImageFormat::Png)
        .map_err(|e| format!("{}: {e}", output.display()))?;

    Ok(Report {
        parts: parts.len(),
        triangles: mesh.indices.len() / 3,
        materials: groups.len(),
        bounds: ([lo.x, lo.y, lo.z], [hi.x, hi.y, hi.z]),
    })
}

/// A floor plane in the XZ plane under the model. `CpuMesh::square` lies in XY,
/// so the rotation is what makes it a floor instead of a wall across the scene.
fn ground(
    context: &Context,
    center: Vec3,
    floor_y: f32,
    radius: f32,
) -> Result<Gm<Mesh, PhysicalMaterial>, String> {
    let mut square = CpuMesh::square();
    let transform = Mat4::from_translation(vec3(center.x, floor_y - 0.5, center.z))
        * Mat4::from_angle_x(Rad(-std::f32::consts::FRAC_PI_2))
        * Mat4::from_scale((radius * 12.0).max(1000.0));
    square
        .transform(transform)
        .map_err(|e| format!("floor: {e}"))?;
    let material = CpuMaterial {
        albedo: Srgba::new(194, 193, 190, 255),
        roughness: 0.95,
        metallic: 0.0,
        ..Default::default()
    };
    let mut physical = PhysicalMaterial::new_opaque(context, &material);
    // Planes are single-sided: do not show the floor from below or let the
    // backdrop wall block a camera that orbits behind the product.
    physical.render_states.cull = Cull::Back;
    Ok(Gm::new(Mesh::new(context, &square), physical))
}

/// A studio wall just behind the product (towards -Z), so wall cabinets have
/// something to hang on and cast a tight shadow. It is wide and tall enough to
/// cover the frustum from the default three-quarter view.
fn backdrop(
    context: &Context,
    center: Vec3,
    lo: Vec3,
    hi: Vec3,
    radius: f32,
) -> Result<Gm<Mesh, PhysicalMaterial>, String> {
    let width = (hi.x - lo.x) + radius * 6.0;
    let height = (hi.y - lo.y) + radius * 4.0;
    let z = lo.z - (radius * 0.02).max(20.0);
    let mut square = CpuMesh::square();
    let transform = Mat4::from_translation(vec3(center.x, lo.y + height * 0.5, z))
        * Mat4::from_nonuniform_scale(width * 0.5, height * 0.5, 1.0);
    square
        .transform(transform)
        .map_err(|e| format!("backdrop: {e}"))?;
    let material = CpuMaterial {
        albedo: Srgba::new(218, 218, 220, 255),
        roughness: 0.95,
        metallic: 0.0,
        ..Default::default()
    };
    let mut physical = PhysicalMaterial::new_opaque(context, &material);
    physical.render_states.cull = Cull::Back;
    Ok(Gm::new(Mesh::new(context, &square), physical))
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
        assert!(material_look("Blanco brillante").roughness < white.roughness);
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
