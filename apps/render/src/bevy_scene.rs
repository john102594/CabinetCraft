//! Bevy side of the native renderer and the interactive realistic viewer.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use bevy::anti_alias::taa::TemporalAntiAliasing;
use bevy::app::SubApps;
use bevy::asset::RenderAssetUsages;
use bevy::camera::{Exposure, Hdr, RenderTarget, ScalingMode, ShadowLodOrigin};
use bevy::core_pipeline::prepass::{DeferredPrepass, DepthPrepass};
use bevy::core_pipeline::tonemapping::Tonemapping;
use bevy::input::mouse::{AccumulatedMouseMotion, AccumulatedMouseScroll};
use bevy::light::{
    GeneratedEnvironmentMapLight, NotShadowCaster, RectLight, ShadowFilteringMethod,
};
use bevy::material::OpaqueRendererMethod;
use bevy::pbr::{
    ContactShadows, DefaultOpaqueRendererMethod, ScreenSpaceAmbientOcclusion,
    ScreenSpaceReflections,
};
use bevy::post_process::bloom::{Bloom, BloomCompositeMode, BloomPrefilter};
use bevy::prelude::*;
use bevy::render::RenderPlugin;
use bevy::render::render_resource::{
    Extent3d, PollType, TextureDimension, TextureFormat, TextureViewDescriptor,
    TextureViewDimension,
};
use bevy::render::renderer::RenderDevice;
use bevy::render::view::screenshot::{Screenshot, save_to_disk};
use bevy::render::view::{ColorGrading, ColorGradingGlobal, ColorGradingSection};
use bevy::window::ExitCondition;
use bevy::winit::WinitPlugin;
use half::f16;

use crate::{
    CameraFit, Options, PreparedScene, Tone, View, apply_tone, draw_safe_frame, srgb_to_linear,
};

const CLEAR: Color = Color::srgb(0.035, 0.042, 0.055);
const BASE_EXPOSURE: f32 = 9.5;

#[derive(Resource, Clone)]
struct SceneSetup {
    glb_name: String,
    lo: Vec3,
    hi: Vec3,
    has_room: bool,
    environment: Option<Image>,
    options: Options,
    camera: CameraFit,
}

impl SceneSetup {
    fn from_prepared(prepared: &PreparedScene) -> Self {
        Self {
            glb_name: prepared.glb_name.clone(),
            lo: prepared.lo,
            hi: prepared.hi,
            has_room: prepared.has_room,
            environment: prepared.environment_cubemap.clone(),
            options: prepared.options.clone(),
            camera: prepared.camera,
        }
    }

    fn center(&self) -> Vec3 {
        (self.lo + self.hi) * 0.5
    }

    fn radius(&self) -> f32 {
        ((self.hi - self.lo).length() * 0.5).max(0.25)
    }
}

#[derive(Resource, Default)]
struct RenderTargetHandle(Option<Handle<Image>>);

#[derive(Resource)]
struct OutPath(PathBuf);

#[derive(Resource)]
struct GltfHandle(bevy::asset::UntypedAssetId);

#[derive(Resource, Clone)]
struct ViewerOrbit {
    target: Vec3,
    yaw: f32,
    pitch: f32,
    distance: f32,
    ceiling: Option<f32>,
    initial_target: Vec3,
    initial_yaw: f32,
    initial_pitch: f32,
    initial_distance: f32,
}

fn enforce_deferred(mut assets: ResMut<Assets<StandardMaterial>>) {
    for (_, mat) in assets.iter_mut() {
        if mat.opaque_render_method != OpaqueRendererMethod::Deferred {
            mat.opaque_render_method = OpaqueRendererMethod::Deferred;
        }
        if !mat.double_sided {
            mat.double_sided = true;
            mat.cull_mode = None;
        }
    }
}

fn configure_camera(
    mut entity: EntityCommands,
    setup: &SceneSetup,
    env_handle: Handle<Image>,
    extra: impl Bundle,
) {
    let fit = &setup.camera;
    let projection = if fit.orthographic {
        Projection::Orthographic(OrthographicProjection {
            scaling_mode: ScalingMode::FixedVertical {
                viewport_height: fit.ortho_scale.max(0.05),
            },
            near: fit.z_near,
            far: fit.z_far.max(fit.z_near + 1.0),
            ..OrthographicProjection::default_3d()
        })
    } else {
        Projection::Perspective(PerspectiveProjection {
            fov: fit.fov_y.to_radians(),
            near: fit.z_near,
            far: fit.z_far.max(fit.z_near + 1.0),
            ..default()
        })
    };
    entity.insert((
        Camera3d::default(),
        Transform::from_translation(fit.eye).looking_at(fit.target, Vec3::Y),
        projection,
        Hdr,
        Msaa::Off,
        Exposure {
            ev100: BASE_EXPOSURE,
        },
        ColorGrading::with_identical_sections(
            ColorGradingGlobal {
                exposure: 0.0,
                post_saturation: 1.05,
                ..default()
            },
            ColorGradingSection {
                saturation: 1.05,
                contrast: 1.05,
                ..default()
            },
        ),
        TemporalAntiAliasing::default(),
        ScreenSpaceAmbientOcclusion {
            radius: 0.38,
            constant_object_thickness: 0.06,
            ..default()
        },
        ContactShadows::default(),
        ScreenSpaceReflections {
            min_perceptual_roughness: 0.0..0.02,
            max_perceptual_roughness: 0.6..0.75,
            thickness: 0.4,
            linear_steps: 16,
            bisection_steps: 6,
            ..default()
        },
        ShadowFilteringMethod::Temporal,
        Tonemapping::AgX,
        Bloom {
            intensity: 0.06,
            prefilter: BloomPrefilter {
                threshold: 1.05,
                threshold_softness: 0.4,
            },
            composite_mode: BloomCompositeMode::EnergyConserving,
            ..Bloom::NATURAL
        },
    ));
    entity.insert((
        GeneratedEnvironmentMapLight {
            environment_map: env_handle,
            intensity: 190.0 * setup.options.environment_intensity.clamp(0.0, 4.0),
            rotation: Quat::IDENTITY,
            affects_lightmapped_mesh_diffuse: true,
        },
        ShadowLodOrigin,
        DepthPrepass,
        DeferredPrepass,
        extra,
    ));
}

fn spawn_lights(commands: &mut Commands, setup: &SceneSetup) {
    let center = setup.center();
    let radius = setup.radius();
    let span = setup.hi - setup.lo;
    let scale = (radius / 2.5).clamp(0.25, 3.0).powi(2);
    let range = (radius * 7.0).max(4.0);

    commands.spawn((
        RectLight {
            color: Color::srgb(1.0, 0.96, 0.90),
            intensity: 46_000.0 * scale,
            range,
            width: radius * 1.1,
            height: radius * 0.95,
        },
        Transform::from_translation(center + vec3(-radius * 1.15, radius * 0.35, radius * 1.1))
            .looking_at(center, Vec3::Y),
    ));
    commands.spawn((
        RectLight {
            color: Color::srgb(1.0, 0.97, 0.92),
            intensity: 11_000.0 * scale,
            range,
            width: span.x.max(radius * 1.2) * 0.6,
            height: span.z.max(radius * 1.2) * 0.4,
        },
        Transform::from_translation(center + vec3(radius * 0.1, span.y * 0.5 + 0.8, radius * 0.15))
            .looking_at(center, Vec3::Y),
    ));
    commands.spawn((
        RectLight {
            color: Color::srgb(0.98, 0.96, 0.93),
            intensity: 8_500.0 * scale,
            range,
            width: radius * 1.0,
            height: radius * 0.85,
        },
        Transform::from_translation(center + vec3(radius * 1.15, radius * 0.4, radius * 1.35))
            .looking_at(center, Vec3::Y),
    ));
    commands.spawn((
        RectLight {
            color: Color::srgb(1.0, 0.95, 0.88),
            intensity: 12_000.0 * scale,
            range,
            width: radius * 1.6,
            height: radius * 1.25,
        },
        Transform::from_translation(center + vec3(0.0, -span.y * 0.35, radius * 0.2))
            .looking_at(center + vec3(0.0, span.y, 0.0), Vec3::Y),
    ));
    commands.spawn((
        DirectionalLight {
            color: Color::srgb(1.0, 0.95, 0.87),
            illuminance: 3_400.0,
            shadow_maps_enabled: setup.options.shadows,
            ..default()
        },
        Transform::from_translation(center + vec3(span.x * 0.45, span.y * 1.05, span.z * 1.15))
            .looking_at(center, Vec3::Y),
    ));
}

fn spawn_backdrop(
    commands: &mut Commands,
    meshes: &mut Assets<Mesh>,
    materials: &mut Assets<StandardMaterial>,
    setup: &SceneSetup,
) {
    if setup.has_room {
        return;
    }
    let center = setup.center();
    let radius = setup.radius();
    let floor_y = setup.lo.y - 0.0005;
    let wall_z = setup.lo.z - (radius * 0.03).max(0.025);
    let ceiling_y = (setup.hi.y + 0.2).max(setup.lo.y + 2.4);
    let width = (setup.hi.x - setup.lo.x) + radius * 8.0;
    let depth = radius * 12.0;
    let wall_top = (setup.hi.y + radius * 2.5).max(ceiling_y);

    let wall_mat = materials.add(StandardMaterial {
        base_color: Color::srgb_u8(224, 214, 199),
        perceptual_roughness: 0.92,
        ..default()
    });
    let floor_mat = materials.add(StandardMaterial {
        base_color: Color::srgb_u8(231, 220, 203),
        perceptual_roughness: 0.35,
        ..default()
    });
    let ceiling_mat = materials.add(StandardMaterial {
        base_color: Color::srgb_u8(240, 236, 228),
        perceptual_roughness: 0.95,
        ..default()
    });

    commands.spawn((
        Mesh3d(meshes.add(Cuboid::new(width, wall_top - floor_y, 0.05))),
        MeshMaterial3d(wall_mat),
        Transform::from_xyz(center.x, (floor_y + wall_top) * 0.5, wall_z - 0.025),
        NotShadowCaster,
    ));
    commands.spawn((
        Mesh3d(meshes.add(Cuboid::new(width, 0.05, depth))),
        MeshMaterial3d(floor_mat),
        Transform::from_xyz(center.x, floor_y - 0.025, wall_z + depth * 0.5),
    ));
    if setup.options.ceiling {
        commands.spawn((
            Mesh3d(meshes.add(Cuboid::new(width, 0.05, depth))),
            MeshMaterial3d(ceiling_mat),
            Transform::from_xyz(center.x, ceiling_y + 0.025, wall_z + depth * 0.5),
            NotShadowCaster,
        ));
    }
}

fn spawn_scene_common(
    commands: &mut Commands,
    asset_server: &AssetServer,
    meshes: &mut Assets<Mesh>,
    materials: &mut Assets<StandardMaterial>,
    images: &mut Assets<Image>,
    setup: &SceneSetup,
) -> (Handle<Image>, bevy::asset::UntypedAssetId) {
    let env = images.add(match &setup.environment {
        Some(image) => image.clone(),
        None => studio_environment_cubemap(),
    });
    spawn_lights(commands, setup);
    spawn_backdrop(commands, meshes, materials, setup);
    let gltf = asset_server.load(GltfAssetLabel::Scene(0).from_asset(setup.glb_name.clone()));
    let gltf_id = gltf.id().untyped();
    commands.spawn(WorldAssetRoot(gltf));
    (env, gltf_id)
}

fn setup_render(
    mut commands: Commands,
    asset_server: Res<AssetServer>,
    setup: Res<SceneSetup>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut images: ResMut<Assets<Image>>,
) {
    let mut target = Image::new_target_texture(
        setup.options.width.max(2),
        setup.options.height.max(2),
        TextureFormat::Rgba16Float,
        None,
    );
    target.asset_usage = RenderAssetUsages::RENDER_WORLD;
    let target_handle = images.add(target);
    commands.insert_resource(RenderTargetHandle(Some(target_handle.clone())));
    let (env, gltf_id) = spawn_scene_common(
        &mut commands,
        &asset_server,
        &mut meshes,
        &mut materials,
        &mut images,
        &setup,
    );
    commands.insert_resource(GltfHandle(gltf_id));
    let entity = commands.spawn_empty();
    configure_camera(
        entity,
        &setup,
        env,
        RenderTarget::Image(target_handle.into()),
    );
}

fn capture_render(
    mut commands: Commands,
    out: Res<OutPath>,
    target: Res<RenderTargetHandle>,
    gltf: Res<GltfHandle>,
    asset_server: Res<AssetServer>,
    mut ready_frames: Local<u32>,
    mut sent: Local<bool>,
) {
    if *sent {
        return;
    }
    let Some(target) = &target.0 else { return };
    if !asset_server.is_loaded_with_dependencies(gltf.0) {
        *ready_frames = 0;
        return;
    }
    *ready_frames += 1;
    if *ready_frames >= 45 {
        *sent = true;
        commands
            .spawn(Screenshot::image(target.clone()))
            .observe(save_to_disk(out.0.clone()));
    }
}

struct HeadlessApp(SubApps);

impl HeadlessApp {
    fn new(prepared: &PreparedScene, setup: SceneSetup, out: PathBuf) -> Self {
        let mut app = App::new();
        app.add_plugins(
            DefaultPlugins
                .set(AssetPlugin {
                    file_path: prepared.temp_dir.to_string_lossy().into_owned(),
                    ..default()
                })
                .set(RenderPlugin {
                    synchronous_pipeline_compilation: true,
                    ..default()
                })
                .set(WindowPlugin {
                    primary_window: None,
                    exit_condition: ExitCondition::DontExit,
                    ..default()
                })
                .disable::<WinitPlugin>(),
        )
        .insert_resource(DefaultOpaqueRendererMethod::deferred())
        .insert_resource(ClearColor(CLEAR))
        .insert_resource(GlobalAmbientLight {
            color: Color::srgb(0.98, 0.96, 0.92),
            brightness: 12.0,
            ..default()
        })
        .insert_resource(setup)
        .insert_resource(OutPath(out))
        .add_systems(Startup, setup_render)
        .add_systems(Update, (enforce_deferred, capture_render));
        app.finish();
        app.cleanup();
        Self(std::mem::take(app.sub_apps_mut()))
    }

    fn update(&mut self) {
        self.0.update();
        if let Some(device) = self.0.main.world().get_resource::<RenderDevice>() {
            let _ = device.wgpu_device().poll(PollType::Wait {
                submission_index: None,
                timeout: None,
            });
        }
    }
}

/// Builds and runs the off-screen Bevy renderer, then applies tone and safe frame.
pub fn render_png(prepared: &PreparedScene, output: &Path) -> Result<(), String> {
    if let Some(parent) = output.parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
    }
    if output.exists() {
        let _ = std::fs::remove_file(output);
    }
    let setup = SceneSetup::from_prepared(prepared);
    let mut app = HeadlessApp::new(prepared, setup, output.to_path_buf());
    let start = Instant::now();
    let mut frames = 0u32;
    let mut done = false;
    while frames < 1800 && start.elapsed() < Duration::from_secs(150) {
        app.update();
        frames += 1;
        if output.metadata().map(|m| m.len() > 0).unwrap_or(false) {
            app.update();
            done = true;
            break;
        }
    }
    if !done {
        return Err("Bevy render did not produce an image in time".into());
    }
    let image = image::open(output)
        .map_err(|e| format!("{}: {e}", output.display()))?
        .to_rgba8();
    let expected = (
        prepared.options.width.max(2),
        prepared.options.height.max(2),
    );
    if image.dimensions() != expected {
        return Err(format!(
            "Bevy wrote {}x{} instead of {}x{}",
            image.width(),
            image.height(),
            expected.0,
            expected.1
        ));
    }
    let mut image = image;
    let tone = Tone::new(prepared.options.exposure, prepared.options.white_balance);
    apply_tone(&mut image, tone);
    if prepared.options.safe_frame {
        draw_safe_frame(&mut image);
    }
    image
        .save(output)
        .map_err(|e| format!("{}: {e}", output.display()))
}

fn setup_viewer(
    mut commands: Commands,
    asset_server: Res<AssetServer>,
    setup: Res<SceneSetup>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut images: ResMut<Assets<Image>>,
) {
    let (env, _gltf_id) = spawn_scene_common(
        &mut commands,
        &asset_server,
        &mut meshes,
        &mut materials,
        &mut images,
        &setup,
    );
    let entity = commands.spawn_empty();
    configure_camera(entity, &setup, env, ());
}

fn orbit_camera(
    mut camera: Query<&mut Transform, With<Camera3d>>,
    mut orbit: ResMut<ViewerOrbit>,
    buttons: Res<ButtonInput<MouseButton>>,
    keys: Res<ButtonInput<KeyCode>>,
    motion: Res<AccumulatedMouseMotion>,
    scroll: Res<AccumulatedMouseScroll>,
) {
    if keys.just_pressed(KeyCode::KeyR) {
        orbit.target = orbit.initial_target;
        orbit.yaw = orbit.initial_yaw;
        orbit.pitch = orbit.initial_pitch;
        orbit.distance = orbit.initial_distance;
    }
    let Some(current) = camera.iter().next() else {
        return;
    };
    let rotation = current.rotation;
    let delta = motion.delta;
    if buttons.pressed(MouseButton::Left) {
        orbit.yaw -= delta.x * 0.005;
        orbit.pitch = (orbit.pitch + delta.y * 0.005).clamp(-85.0, 85.0);
    }
    if buttons.pressed(MouseButton::Right) || buttons.pressed(MouseButton::Middle) {
        let right = rotation * Vec3::X;
        let up = rotation * Vec3::Y;
        let factor = orbit.distance * 0.0015;
        orbit.target += -right * delta.x * factor + up * delta.y * factor;
    }
    if scroll.delta.y.abs() > 0.0 {
        orbit.distance = (orbit.distance * (-scroll.delta.y * 0.12).exp()).clamp(0.15, 200.0);
    }
    let mut dir = View {
        yaw: orbit.yaw,
        pitch: orbit.pitch,
    }
    .direction();
    if let Some(ceiling) = orbit.ceiling {
        while orbit.target.y + dir.y * orbit.distance > ceiling - 0.2 && orbit.pitch > -85.0 {
            orbit.pitch -= 1.0;
            dir = View {
                yaw: orbit.yaw,
                pitch: orbit.pitch,
            }
            .direction();
        }
    }
    let eye = orbit.target + dir * orbit.distance;
    let target = orbit.target;
    for mut transform in &mut camera {
        *transform = Transform::from_translation(eye).looking_at(target, Vec3::Y);
    }
}

/// Opens the interactive realistic viewer; blocks until the window is closed.
pub fn run_viewer(prepared: PreparedScene) -> Result<(), String> {
    let setup = SceneSetup::from_prepared(&prepared);
    let fit = setup.camera;
    let offset = fit.eye - fit.target;
    let initial_yaw = offset.x.atan2(offset.z).to_degrees();
    let initial_pitch = (offset.y / offset.length().max(1e-6))
        .clamp(-1.0, 1.0)
        .asin()
        .to_degrees();
    let ceiling = if setup.has_room {
        Some(setup.hi.y)
    } else if setup.options.ceiling {
        Some((setup.hi.y + 0.2).max(setup.lo.y + 2.4))
    } else {
        None
    };
    let orbit = ViewerOrbit {
        target: fit.target,
        yaw: initial_yaw,
        pitch: initial_pitch,
        distance: fit.distance.max(0.05),
        ceiling,
        initial_target: fit.target,
        initial_yaw,
        initial_pitch,
        initial_distance: fit.distance.max(0.05),
    };
    let temp_dir = prepared.temp_dir.to_string_lossy().into_owned();
    let mut app = App::new();
    app.add_plugins(
        DefaultPlugins
            .set(AssetPlugin {
                file_path: temp_dir,
                ..default()
            })
            .set(WindowPlugin {
                primary_window: Some(Window {
                    title: "CabinetCraft · 3D realista".into(),
                    resolution: (1400, 900).into(),
                    ..default()
                }),
                ..default()
            }),
    )
    .insert_resource(DefaultOpaqueRendererMethod::deferred())
    .insert_resource(ClearColor(CLEAR))
    .insert_resource(GlobalAmbientLight {
        color: Color::srgb(0.98, 0.96, 0.92),
        brightness: 12.0,
        ..default()
    })
    .insert_resource(setup)
    .insert_resource(orbit)
    .add_systems(Startup, setup_viewer)
    .add_systems(Update, (enforce_deferred, orbit_camera));
    app.run();
    Ok(())
}

fn lerp3(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    [
        a[0] + (b[0] - a[0]) * t,
        a[1] + (b[1] - a[1]) * t,
        a[2] + (b[2] - a[2]) * t,
    ]
}

struct Panorama {
    width: u32,
    height: u32,
    pixels: Vec<[f32; 3]>,
}

fn panorama_from_bytes(bytes: &[u8], name: &str) -> Result<Panorama, String> {
    let decoded = image::load_from_memory(bytes).map_err(|e| format!("environment {name}: {e}"))?;
    let (width, height, pixels) = match decoded {
        image::DynamicImage::ImageRgb32F(_) | image::DynamicImage::ImageRgba32F(_) => {
            let rgb = decoded.to_rgb32f();
            let (w, h) = rgb.dimensions();
            let pixels = rgb
                .pixels()
                .map(|pixel| {
                    pixel
                        .0
                        .map(|v| if v.is_finite() { v.max(0.0) } else { 0.0 })
                })
                .collect();
            (w, h, pixels)
        }
        _ => {
            let rgba = decoded.to_rgba8();
            let (w, h) = rgba.dimensions();
            let pixels = rgba
                .pixels()
                .map(|pixel| {
                    [
                        srgb_to_linear(pixel.0[0]) as f32,
                        srgb_to_linear(pixel.0[1]) as f32,
                        srgb_to_linear(pixel.0[2]) as f32,
                    ]
                })
                .collect();
            (w, h, pixels)
        }
    };
    if width == 0 || height == 0 {
        return Err(format!("environment {name}: the image is empty"));
    }
    Ok(Panorama {
        width,
        height,
        pixels,
    })
}

fn panorama_texel(pano: &Panorama, x: i64, y: i64) -> [f32; 3] {
    let width = i64::from(pano.width);
    let height = i64::from(pano.height);
    let x = x.rem_euclid(width) as usize;
    let y = y.clamp(0, height - 1) as usize;
    pano.pixels[y * pano.width as usize + x]
}

fn sample_panorama(pano: &Panorama, direction: [f32; 3]) -> [f32; 3] {
    let length =
        (direction[0] * direction[0] + direction[1] * direction[1] + direction[2] * direction[2])
            .sqrt();
    if !length.is_finite() || length < 1e-9 {
        return [0.0; 3];
    }
    let d = [
        direction[0] / length,
        direction[1] / length,
        direction[2] / length,
    ];
    let latitude = d[1].clamp(-1.0, 1.0).asin();
    let longitude = d[2].atan2(d[0]);
    let u = (0.5 + longitude / std::f32::consts::TAU) * pano.width as f32 - 0.5;
    let v = (0.5 - latitude / std::f32::consts::PI) * pano.height as f32 - 0.5;
    let x0 = u.floor();
    let y0 = v.floor();
    let fx = u - x0;
    let fy = v - y0;
    let (x0, y0) = (x0 as i64, y0 as i64);
    let c00 = panorama_texel(pano, x0, y0);
    let c01 = panorama_texel(pano, x0, y0 + 1);
    let c10 = panorama_texel(pano, x0 + 1, y0);
    let c11 = panorama_texel(pano, x0 + 1, y0 + 1);
    std::array::from_fn(|channel| {
        let top = c00[channel] * (1.0 - fx) + c10[channel] * fx;
        let bottom = c01[channel] * (1.0 - fx) + c11[channel] * fx;
        top * (1.0 - fy) + bottom * fy
    })
}

/// Converts an equirectangular PNG/JPEG/WebP/HDR panorama into the cubemap used by the Bevy IBL.
pub(crate) fn load_environment_cubemap(path: &Path, size: usize) -> Result<Image, String> {
    let bytes = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let pano = panorama_from_bytes(&bytes, &path.display().to_string())?;
    let size = size.max(1);
    let mut data = Vec::with_capacity(size * size * 6 * 4 * 2);
    for face in 0..6 {
        for y in 0..size {
            for x in 0..size {
                let u = 2.0 * (x as f32 + 0.5) / size as f32 - 1.0;
                let v = 2.0 * (y as f32 + 0.5) / size as f32 - 1.0;
                let d = match face {
                    0 => [1.0, -v, -u],
                    1 => [-1.0, -v, u],
                    2 => [u, 1.0, v],
                    3 => [u, -1.0, -v],
                    4 => [-u, -v, -1.0],
                    _ => [u, -v, 1.0],
                };
                let rgb = sample_panorama(&pano, d);
                for value in [rgb[0], rgb[1], rgb[2], 1.0] {
                    data.extend_from_slice(&f16::from_f32(value).to_le_bytes());
                }
            }
        }
    }
    Ok(Image {
        texture_view_descriptor: Some(TextureViewDescriptor {
            dimension: Some(TextureViewDimension::Cube),
            ..default()
        }),
        ..Image::new(
            Extent3d {
                width: size as u32,
                height: size as u32,
                depth_or_array_layers: 6,
            },
            TextureDimension::D2,
            data,
            TextureFormat::Rgba16Float,
            RenderAssetUsages::RENDER_WORLD,
        )
    })
}

fn studio_env_radiance(dir: [f32; 3]) -> [f32; 3] {
    let y = dir[1].clamp(-1.0, 1.0);
    let top = [0.84, 0.88, 0.96];
    let horizon = [1.0, 0.95, 0.85];
    let bottom = [0.66, 0.57, 0.45];
    let base = if y >= 0.0 {
        lerp3(horizon, top, y.powf(0.7))
    } else {
        lerp3(horizon, bottom, (-y).powf(0.6))
    };
    let mut c = [base[0] * 0.40, base[1] * 0.40, base[2] * 0.40];

    let horizontal = (dir[0] * dir[0] + dir[2] * dir[2]).sqrt();
    if horizontal > 0.28 {
        let angle = dir[0].atan2(dir[2]);
        let u = angle / (std::f32::consts::PI * 0.5);
        let frac = (u + 2.5).fract();
        let v = dir[1] / horizontal;
        if v > -0.56 && v < 0.44 {
            let horizontal_bar = v > -0.29 && v < -0.24;
            let pane = frac > 0.13 && frac < 0.87;
            let row = if v > -0.09 { 1.0 } else { 0.0 };
            if pane && !horizontal_bar && row >= 0.0 {
                let glow = 1.0 - 0.16 * ((v - 0.0).abs() / 0.5);
                c = [26.0 * glow, 24.8 * glow, 22.6 * glow];
            }
        }
    }
    if dir[1] > 0.35 {
        let u = dir[0] / dir[1];
        let v = dir[2] / dir[1];
        if u.abs() < 0.85 && v > -1.2 && v < 1.2 {
            let strip = (u * 2.2 + 0.5).fract();
            if strip > 0.6 {
                c = [15.0, 13.5, 11.0];
            }
        }
    }
    c
}

fn studio_environment_cubemap() -> Image {
    const SIZE: usize = 128;
    const FACES: usize = 6;
    let mut data = Vec::with_capacity(SIZE * SIZE * FACES * 4 * 2);
    for face in 0..FACES {
        for y in 0..SIZE {
            for x in 0..SIZE {
                let u = 2.0 * (x as f32 + 0.5) / SIZE as f32 - 1.0;
                let v = 2.0 * (y as f32 + 0.5) / SIZE as f32 - 1.0;
                let d = match face {
                    0 => [1.0, -v, -u],
                    1 => [-1.0, -v, u],
                    2 => [u, 1.0, v],
                    3 => [u, -1.0, -v],
                    4 => [-u, -v, -1.0],
                    _ => [u, -v, 1.0],
                };
                let len = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
                let dir = [d[0] / len, d[1] / len, d[2] / len];
                let rgb = studio_env_radiance(dir);
                for value in [rgb[0], rgb[1], rgb[2], 1.0] {
                    data.extend_from_slice(&f16::from_f32(value).to_le_bytes());
                }
            }
        }
    }
    Image {
        texture_view_descriptor: Some(TextureViewDescriptor {
            dimension: Some(TextureViewDimension::Cube),
            ..default()
        }),
        ..Image::new(
            Extent3d {
                width: SIZE as u32,
                height: SIZE as u32,
                depth_or_array_layers: FACES as u32,
            },
            TextureDimension::D2,
            data,
            TextureFormat::Rgba16Float,
            RenderAssetUsages::RENDER_WORLD,
        )
    }
}
