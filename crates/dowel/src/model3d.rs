//! Readers for 3D component models: glTF 2.0 (GLB or JSON), and Wavefront OBJ.
//! Coordinates are converted to CabinetCraft millimetres, Y up; the bounding box is computed here.
//! Geometry keeps its source materials, embedded textures, UVs and normals so the native renderer,
//! the GUI viewports and the interchange exporters can draw components with their real finish.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde_json::Value;

/// A loaded mesh model in project millimetres.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Model {
    pub name: String,
    /// Flat triangle soup for bounds, picking and legacy hardware consumers.
    pub triangles: Vec<crate::panel::Tri>,
    pub lo: [f64; 3],
    pub hi: [f64; 3],
    /// Material-aware geometry, one primitive per glTF primitive or OBJ material.
    pub primitives: Vec<Primitive>,
    pub materials: Vec<Material>,
    pub textures: Vec<Texture>,
}

/// One drawable primitive: indexed triangles with the material, normals and UVs of the source.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Primitive {
    /// Index into Model::materials; None uses the neutral fallback finish.
    pub material: Option<usize>,
    pub positions: Vec<[f32; 3]>,
    pub normals: Vec<[f32; 3]>,
    pub uvs: Vec<[f32; 2]>,
    pub indices: Vec<u32>,
}

/// An image embedded in the model (GLB buffer view, data URI or a sibling file for OBJ).
#[derive(Clone, Debug, PartialEq)]
pub struct Texture {
    pub name: String,
    pub mime: String,
    pub bytes: Arc<Vec<u8>>,
}

/// glTF alpha mode.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AlphaMode {
    #[default]
    Opaque,
    Mask,
    Blend,
}

/// PBR material from the source model. Factors follow glTF (linear colour); solid_color is the
/// sRGB display colour derived from the factor, used when a texture is missing or cannot decode.
#[derive(Clone, Debug, PartialEq)]
pub struct Material {
    pub name: String,
    pub base_color: [f64; 4],
    pub metallic: f64,
    pub roughness: f64,
    pub base_color_texture: Option<usize>,
    pub metallic_roughness_texture: Option<usize>,
    pub normal_texture: Option<usize>,
    pub alpha_mode: AlphaMode,
    pub alpha_cutoff: f64,
    pub double_sided: bool,
    pub solid_color: [u8; 3],
}

impl Default for Material {
    fn default() -> Self {
        Self {
            name: "Material".into(),
            base_color: [1.0; 4],
            metallic: 1.0,
            roughness: 1.0,
            base_color_texture: None,
            metallic_roughness_texture: None,
            normal_texture: None,
            alpha_mode: AlphaMode::Opaque,
            alpha_cutoff: 0.5,
            double_sided: false,
            solid_color: [204, 204, 204],
        }
    }
}

/// Reads a 3D model by extension: GLB, glTF 2.0 or OBJ.
pub fn read(path: &Path) -> Result<Model, String> {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    match ext.as_str() {
        "glb" => read_glb(path),
        "gltf" => read_gltf(path),
        "obj" => read_obj(path),
        _ => Err(format!(
            "{}: unsupported 3D model format; use GLB, glTF or OBJ (convert other formats to GLB)",
            path.display()
        )),
    }
}

fn model_name(path: &Path) -> String {
    path.file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "Model".into())
}

fn finish(mut model: Model) -> Result<Model, String> {
    if model.triangles.is_empty() {
        return Err(format!("{}: the 3D model has no triangles", model.name));
    }
    let mut lo = [f64::MAX; 3];
    let mut hi = [f64::MIN; 3];
    for tri in &model.triangles {
        for p in tri {
            for k in 0..3 {
                let v = f64::from(p[k]);
                lo[k] = lo[k].min(v);
                hi[k] = hi[k].max(v);
            }
        }
    }
    if lo.iter().any(|v| !v.is_finite()) || hi.iter().any(|v| !v.is_finite()) {
        return Err(format!("{}: the 3D model has no valid bounds", model.name));
    }
    model.lo = lo;
    model.hi = hi;
    Ok(model)
}

fn read_glb(path: &Path) -> Result<Model, String> {
    let data = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    if data.len() < 12 || &data[..4] != b"glTF" {
        return Err(format!("{}: not a GLB file", path.display()));
    }
    let version = u32::from_le_bytes([data[4], data[5], data[6], data[7]]);
    if version != 2 {
        return Err(format!(
            "{}: glTF {version} is not supported (glTF 2 only)",
            path.display()
        ));
    }
    let mut offset = 12usize;
    let mut json: Option<Value> = None;
    let mut bin: Option<Vec<u8>> = None;
    while offset + 8 <= data.len() {
        let len = u32::from_le_bytes([
            data[offset],
            data[offset + 1],
            data[offset + 2],
            data[offset + 3],
        ]) as usize;
        let kind = u32::from_le_bytes([
            data[offset + 4],
            data[offset + 5],
            data[offset + 6],
            data[offset + 7],
        ]);
        let start = offset + 8;
        let end = start.saturating_add(len).min(data.len());
        let chunk = &data[start..end];
        match kind {
            0x4E4F534A => {
                json = Some(
                    serde_json::from_slice(chunk)
                        .map_err(|e| format!("{}: {e}", path.display()))?,
                );
            }
            0x004E4942 => bin = Some(chunk.to_vec()),
            _ => {}
        }
        offset = end;
    }
    let doc = json.ok_or_else(|| format!("{}: GLB has no JSON chunk", path.display()))?;
    parse_gltf(path, &doc, bin.as_deref())
}

fn read_gltf(path: &Path) -> Result<Model, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let doc: Value = serde_json::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))?;
    parse_gltf(path, &doc, None)
}

/// Whether a .gltf uses only embedded/data buffers and images, so copying the single file works.
pub fn gltf_is_self_contained(path: &Path) -> bool {
    let Ok(text) = std::fs::read_to_string(path) else {
        return false;
    };
    let Ok(doc) = serde_json::from_str::<Value>(&text) else {
        return false;
    };
    let external = |list: Option<&Value>| -> bool {
        list.and_then(Value::as_array).is_some_and(|a| {
            a.iter().any(|item| {
                item.get("uri")
                    .and_then(Value::as_str)
                    .is_some_and(|u| !u.starts_with("data:"))
            })
        })
    };
    !external(doc.get("buffers")) && !external(doc.get("images"))
}

type Mat4 = [[f64; 4]; 4];

fn identity() -> Mat4 {
    [
        [1.0, 0.0, 0.0, 0.0],
        [0.0, 1.0, 0.0, 0.0],
        [0.0, 0.0, 1.0, 0.0],
        [0.0, 0.0, 0.0, 1.0],
    ]
}

fn mul(a: &Mat4, b: &Mat4) -> Mat4 {
    let mut out = [[0.0; 4]; 4];
    for r in 0..4 {
        for c in 0..4 {
            out[r][c] = (0..4).map(|k| a[r][k] * b[k][c]).sum();
        }
    }
    out
}

fn apply(m: &Mat4, p: [f64; 3]) -> [f64; 3] {
    std::array::from_fn(|r| m[r][0] * p[0] + m[r][1] * p[1] + m[r][2] * p[2] + m[r][3])
}

/// Directional transform (rotation/scale without translation).
fn apply_dir(m: &Mat4, v: [f64; 3]) -> [f64; 3] {
    std::array::from_fn(|r| m[r][0] * v[0] + m[r][1] * v[1] + m[r][2] * v[2])
}

fn normalize(v: [f64; 3]) -> [f64; 3] {
    let len = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    if len < 1e-12 {
        [0.0, 1.0, 0.0]
    } else {
        [v[0] / len, v[1] / len, v[2] / len]
    }
}

fn node_matrix(node: &Value) -> Mat4 {
    if let Some(arr) = node.get("matrix").and_then(Value::as_array)
        && arr.len() == 16
    {
        let v: Vec<f64> = arr.iter().map(|x| x.as_f64().unwrap_or(0.0)).collect();
        let mut m = [[0.0; 4]; 4];
        // glTF matrices are column-major.
        for c in 0..4 {
            for r in 0..4 {
                m[r][c] = v[c * 4 + r];
            }
        }
        return m;
    }
    let translation = node
        .get("translation")
        .and_then(Value::as_array)
        .map(|a| {
            std::array::from_fn::<f64, 3, _>(|k| a.get(k).and_then(Value::as_f64).unwrap_or(0.0))
        })
        .unwrap_or([0.0; 3]);
    let rotation = node
        .get("rotation")
        .and_then(Value::as_array)
        .map(|a| {
            std::array::from_fn::<f64, 4, _>(|k| a.get(k).and_then(Value::as_f64).unwrap_or(0.0))
        })
        .unwrap_or([0.0, 0.0, 0.0, 1.0]);
    let scale = node
        .get("scale")
        .and_then(Value::as_array)
        .map(|a| {
            std::array::from_fn::<f64, 3, _>(|k| a.get(k).and_then(Value::as_f64).unwrap_or(1.0))
        })
        .unwrap_or([1.0; 3]);
    let [x, y, z, w] = rotation;
    let norm = (x * x + y * y + z * z + w * w).sqrt().max(1e-12);
    let (x, y, z, w) = (x / norm, y / norm, z / norm, w / norm);
    let r = [
        [
            1.0 - 2.0 * (y * y + z * z),
            2.0 * (x * y - z * w),
            2.0 * (x * z + y * w),
            0.0,
        ],
        [
            2.0 * (x * y + z * w),
            1.0 - 2.0 * (x * x + z * z),
            2.0 * (y * z - x * w),
            0.0,
        ],
        [
            2.0 * (x * z - y * w),
            2.0 * (y * z + x * w),
            1.0 - 2.0 * (x * x + y * y),
            0.0,
        ],
        [0.0, 0.0, 0.0, 1.0],
    ];
    let s = [
        [scale[0], 0.0, 0.0, 0.0],
        [0.0, scale[1], 0.0, 0.0],
        [0.0, 0.0, scale[2], 0.0],
        [0.0, 0.0, 0.0, 1.0],
    ];
    let t = [
        [1.0, 0.0, 0.0, translation[0]],
        [0.0, 1.0, 0.0, translation[1]],
        [0.0, 0.0, 1.0, translation[2]],
        [0.0, 0.0, 0.0, 1.0],
    ];
    mul(&t, &mul(&r, &s))
}

fn parse_gltf(path: &Path, doc: &Value, glb_bin: Option<&[u8]>) -> Result<Model, String> {
    let buffers: Vec<Vec<u8>> = doc
        .get("buffers")
        .and_then(Value::as_array)
        .map(|list| {
            list.iter()
                .enumerate()
                .map(|(i, b)| buffer_bytes(path, b, i, glb_bin))
                .collect::<Result<Vec<_>, String>>()
        })
        .transpose()?
        .unwrap_or_default();
    let nodes = doc.get("nodes").and_then(Value::as_array);
    let mut roots: Vec<usize> = Vec::new();
    if let Some(scenes) = doc.get("scenes").and_then(Value::as_array) {
        let scene = doc.get("scene").and_then(Value::as_u64).unwrap_or(0) as usize;
        if let Some(nodes_list) = scenes
            .get(scene)
            .and_then(|s| s.get("nodes"))
            .and_then(Value::as_array)
        {
            roots.extend(
                nodes_list
                    .iter()
                    .filter_map(|n| n.as_u64().map(|v| v as usize)),
            );
        }
    }
    if roots.is_empty()
        && let Some(nodes) = nodes
    {
        let mut child = vec![false; nodes.len()];
        for n in nodes {
            if let Some(children) = n.get("children").and_then(Value::as_array) {
                for c in children.iter().filter_map(Value::as_u64) {
                    if let Some(slot) = child.get_mut(c as usize) {
                        *slot = true;
                    }
                }
            }
        }
        roots.extend((0..nodes.len()).filter(|&i| !child[i]));
    }

    let mut textures = Vec::new();
    let mut image_cache: BTreeMap<usize, usize> = BTreeMap::new();
    let mut materials = Vec::new();
    if let Some(list) = doc.get("materials").and_then(Value::as_array) {
        for (index, value) in list.iter().enumerate() {
            materials.push(parse_gltf_material(
                path,
                doc,
                &buffers,
                index,
                value,
                &mut textures,
                &mut image_cache,
            ));
        }
    }

    let mut triangles = Vec::new();
    let mut primitives = Vec::new();
    if let Some(nodes) = nodes {
        for root in roots {
            walk_node(
                doc,
                nodes,
                &buffers,
                root,
                &identity(),
                materials.len(),
                &mut triangles,
                &mut primitives,
            )?;
        }
    }
    if triangles.is_empty() {
        return Err(format!(
            "{}: the glTF scene has no mesh triangles",
            path.display()
        ));
    }
    finish(Model {
        name: model_name(path),
        triangles,
        primitives,
        materials,
        textures,
        ..Default::default()
    })
}

#[allow(clippy::too_many_arguments)]
fn parse_gltf_material(
    path: &Path,
    doc: &Value,
    buffers: &[Vec<u8>],
    index: usize,
    value: &Value,
    textures: &mut Vec<Texture>,
    image_cache: &mut BTreeMap<usize, usize>,
) -> Material {
    let pbr = value.get("pbrMetallicRoughness");
    let base_color = pbr
        .and_then(|p| p.get("baseColorFactor"))
        .and_then(Value::as_array)
        .map(|a| {
            let channel = |i: usize, default: f64| {
                a.get(i)
                    .and_then(Value::as_f64)
                    .filter(|v| v.is_finite())
                    .unwrap_or(default)
            };
            [
                channel(0, 1.0),
                channel(1, 1.0),
                channel(2, 1.0),
                channel(3, 1.0),
            ]
        })
        .unwrap_or([1.0; 4]);
    let metallic = pbr
        .and_then(|p| p.get("metallicFactor"))
        .and_then(Value::as_f64)
        .filter(|v| v.is_finite())
        .unwrap_or(1.0);
    let roughness = pbr
        .and_then(|p| p.get("roughnessFactor"))
        .and_then(Value::as_f64)
        .filter(|v| v.is_finite())
        .unwrap_or(1.0);
    let base_color_texture = pbr
        .and_then(|p| p.get("baseColorTexture"))
        .and_then(|t| t.get("index"))
        .and_then(Value::as_u64)
        .and_then(|i| resolve_gltf_texture(path, doc, buffers, i as usize, textures, image_cache));
    let metallic_roughness_texture = pbr
        .and_then(|p| p.get("metallicRoughnessTexture"))
        .and_then(|t| t.get("index"))
        .and_then(Value::as_u64)
        .and_then(|i| resolve_gltf_texture(path, doc, buffers, i as usize, textures, image_cache));
    let normal_texture = value
        .get("normalTexture")
        .and_then(|t| t.get("index"))
        .and_then(Value::as_u64)
        .and_then(|i| resolve_gltf_texture(path, doc, buffers, i as usize, textures, image_cache));
    let alpha_mode = match value.get("alphaMode").and_then(Value::as_str) {
        Some("MASK") => AlphaMode::Mask,
        Some("BLEND") => AlphaMode::Blend,
        _ => AlphaMode::Opaque,
    };
    let alpha_cutoff = value
        .get("alphaCutoff")
        .and_then(Value::as_f64)
        .filter(|v| v.is_finite())
        .unwrap_or(0.5);
    let double_sided = value
        .get("doubleSided")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let solid_color = solid_color(base_color);
    Material {
        name: value
            .get("name")
            .and_then(Value::as_str)
            .filter(|s| !s.trim().is_empty())
            .map_or_else(|| format!("Material {}", index + 1), str::to_string),
        base_color,
        metallic,
        roughness,
        base_color_texture,
        metallic_roughness_texture,
        normal_texture,
        alpha_mode,
        alpha_cutoff,
        double_sided,
        solid_color,
    }
}

fn resolve_gltf_texture(
    path: &Path,
    doc: &Value,
    buffers: &[Vec<u8>],
    texture_index: usize,
    textures: &mut Vec<Texture>,
    cache: &mut BTreeMap<usize, usize>,
) -> Option<usize> {
    let texture = doc
        .get("textures")
        .and_then(Value::as_array)?
        .get(texture_index)?;
    let image_index = texture.get("source").and_then(Value::as_u64)? as usize;
    if let Some(&resolved) = cache.get(&image_index) {
        return Some(resolved);
    }
    let image = doc
        .get("images")
        .and_then(Value::as_array)?
        .get(image_index)?;
    let name = image
        .get("name")
        .and_then(Value::as_str)
        .filter(|s| !s.trim().is_empty())
        .map_or_else(|| format!("texture {image_index}"), str::to_string);
    let bytes = if let Some(view_index) = image.get("bufferView").and_then(Value::as_u64) {
        let view = doc
            .get("bufferViews")
            .and_then(Value::as_array)?
            .get(view_index as usize)?;
        let buffer_index = view.get("buffer").and_then(Value::as_u64).unwrap_or(0) as usize;
        let start = view.get("byteOffset").and_then(Value::as_u64).unwrap_or(0) as usize;
        let len = view.get("byteLength").and_then(Value::as_u64)? as usize;
        buffers
            .get(buffer_index)?
            .get(start..start.checked_add(len)?)?
            .to_vec()
    } else {
        let uri = image.get("uri").and_then(Value::as_str)?;
        if uri.starts_with("data:") {
            decode_data_uri(uri).ok()?
        } else {
            let dir = path.parent().unwrap_or_else(|| Path::new("."));
            std::fs::read(dir.join(uri)).ok()?
        }
    };
    if bytes.is_empty() {
        return None;
    }
    let mime = image
        .get("mimeType")
        .and_then(Value::as_str)
        .map_or_else(|| image_mime(&bytes, None), str::to_string);
    let resolved = textures.len();
    textures.push(Texture {
        name,
        mime,
        bytes: Arc::new(bytes),
    });
    cache.insert(image_index, resolved);
    Some(resolved)
}

fn solid_color(base_color: [f64; 4]) -> [u8; 3] {
    [
        linear_to_srgb(base_color[0]),
        linear_to_srgb(base_color[1]),
        linear_to_srgb(base_color[2]),
    ]
}

fn linear_to_srgb(v: f64) -> u8 {
    let s = v.clamp(0.0, 1.0);
    let encoded = if s <= 0.003_130_8 {
        12.92 * s
    } else {
        1.055 * s.powf(1.0 / 2.4) - 0.055
    };
    (encoded * 255.0).round().clamp(0.0, 255.0) as u8
}

fn image_mime(bytes: &[u8], uri: Option<&str>) -> String {
    if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        return "image/jpeg".into();
    }
    if bytes.starts_with(&[0x89, b'P', b'N', b'G']) {
        return "image/png".into();
    }
    if bytes.len() >= 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        return "image/webp".into();
    }
    if let Some(uri) = uri {
        let ext = Path::new(uri)
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or_default()
            .to_ascii_lowercase();
        match ext.as_str() {
            "jpg" | "jpeg" => return "image/jpeg".into(),
            "png" => return "image/png".into(),
            "webp" => return "image/webp".into(),
            _ => {}
        }
    }
    "application/octet-stream".into()
}

#[allow(clippy::too_many_arguments)]
fn walk_node(
    doc: &Value,
    nodes: &[Value],
    buffers: &[Vec<u8>],
    index: usize,
    parent: &Mat4,
    material_count: usize,
    out: &mut Vec<crate::panel::Tri>,
    primitives: &mut Vec<Primitive>,
) -> Result<(), String> {
    let Some(node) = nodes.get(index) else {
        return Ok(());
    };
    let world = mul(parent, &node_matrix(node));
    if let Some(mesh_idx) = node.get("mesh").and_then(Value::as_u64) {
        let mesh = doc
            .get("meshes")
            .and_then(|m| m.get(mesh_idx as usize))
            .ok_or_else(|| format!("glTF mesh {mesh_idx} is missing"))?;
        if let Some(prims) = mesh.get("primitives").and_then(Value::as_array) {
            for prim in prims {
                let mode = prim.get("mode").and_then(Value::as_u64).unwrap_or(4);
                if mode != 4 {
                    continue;
                }
                let Some(attributes) = prim.get("attributes") else {
                    continue;
                };
                let Some(pos_acc) = attributes.get("POSITION").and_then(Value::as_u64) else {
                    continue;
                };
                let positions = accessor(doc, buffers, pos_acc as usize)?;
                if positions.is_empty() {
                    continue;
                }
                let indices: Vec<usize> = match prim.get("indices").and_then(Value::as_u64) {
                    Some(idx) => accessor(doc, buffers, idx as usize)?
                        .into_iter()
                        .map(|v| v[0].max(0.0) as usize)
                        .collect(),
                    None => (0..positions.len()).collect(),
                };
                let points: Vec<[f32; 3]> = positions
                    .iter()
                    .map(|p| {
                        // glTF is authored in metres; CabinetCraft uses millimetres.
                        let w = apply(&world, [p[0], p[1], p[2]]);
                        [
                            (w[0] * 1000.0) as f32,
                            (w[1] * 1000.0) as f32,
                            (w[2] * 1000.0) as f32,
                        ]
                    })
                    .collect();
                let raw_normals = match attributes.get("NORMAL").and_then(Value::as_u64) {
                    Some(idx) => Some(accessor(doc, buffers, idx as usize)?),
                    None => None,
                };
                let has_normals = raw_normals.is_some();
                let raw_uvs = match attributes.get("TEXCOORD_0").and_then(Value::as_u64) {
                    Some(idx) => Some(accessor(doc, buffers, idx as usize)?),
                    None => None,
                };
                let mut normals: Vec<[f32; 3]> = match raw_normals {
                    Some(raw) => raw
                        .iter()
                        .map(|n| {
                            let w = normalize(apply_dir(&world, [n[0], n[1], n[2]]));
                            [w[0] as f32, w[1] as f32, w[2] as f32]
                        })
                        .collect(),
                    None => vec![[0.0; 3]; points.len()],
                };
                let mut uvs: Vec<[f32; 2]> = raw_uvs
                    .map(|raw| {
                        raw.into_iter()
                            .map(|v| {
                                [
                                    v.first().copied().unwrap_or(0.0) as f32,
                                    v.get(1).copied().unwrap_or(0.0) as f32,
                                ]
                            })
                            .collect()
                    })
                    .unwrap_or_else(|| vec![[0.0; 2]; points.len()]);
                while normals.len() < points.len() {
                    normals.push([0.0; 3]);
                }
                while uvs.len() < points.len() {
                    uvs.push([0.0; 2]);
                }
                if !has_normals {
                    for tri in indices.as_chunks::<3>().0 {
                        let (a, b, c) = (tri[0], tri[1], tri[2]);
                        if let (Some(&pa), Some(&pb), Some(&pc)) =
                            (points.get(a), points.get(b), points.get(c))
                        {
                            let n = face_normal(pa, pb, pc);
                            for &i in &[a, b, c] {
                                if let Some(slot) = normals.get_mut(i) {
                                    slot[0] += n[0];
                                    slot[1] += n[1];
                                    slot[2] += n[2];
                                }
                            }
                        }
                    }
                    for n in &mut normals {
                        let len = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
                        if len > 1e-12 {
                            *n = [n[0] / len, n[1] / len, n[2] / len];
                        } else {
                            *n = [0.0, 1.0, 0.0];
                        }
                    }
                }
                let mut prim_indices = Vec::with_capacity(indices.len());
                for tri in indices.as_chunks::<3>().0 {
                    let (a, b, c) = (tri[0], tri[1], tri[2]);
                    if a == b || b == c || a == c {
                        continue;
                    }
                    if let (Some(&pa), Some(&pb), Some(&pc)) =
                        (points.get(a), points.get(b), points.get(c))
                    {
                        out.push([pa, pb, pc]);
                        prim_indices.extend([a as u32, b as u32, c as u32]);
                    }
                }
                if prim_indices.is_empty() {
                    continue;
                }
                let material = prim
                    .get("material")
                    .and_then(Value::as_u64)
                    .map(|i| i as usize)
                    .filter(|&i| i < material_count);
                primitives.push(Primitive {
                    material,
                    positions: points,
                    normals,
                    uvs,
                    indices: prim_indices,
                });
            }
        }
    }
    if let Some(children) = node.get("children").and_then(Value::as_array) {
        for child in children.iter().filter_map(Value::as_u64) {
            walk_node(
                doc,
                nodes,
                buffers,
                child as usize,
                &world,
                material_count,
                out,
                primitives,
            )?;
        }
    }
    Ok(())
}

fn face_normal(a: [f32; 3], b: [f32; 3], c: [f32; 3]) -> [f32; 3] {
    let u = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
    let v = [c[0] - a[0], c[1] - a[1], c[2] - a[2]];
    let n = [
        u[1] * v[2] - u[2] * v[1],
        u[2] * v[0] - u[0] * v[2],
        u[0] * v[1] - u[1] * v[0],
    ];
    let len = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
    if len < 1e-12 {
        [0.0, 1.0, 0.0]
    } else {
        [n[0] / len, n[1] / len, n[2] / len]
    }
}

fn buffer_bytes(
    path: &Path,
    buffer: &Value,
    index: usize,
    glb_bin: Option<&[u8]>,
) -> Result<Vec<u8>, String> {
    match buffer.get("uri").and_then(Value::as_str) {
        Some(uri) if uri.starts_with("data:") => decode_data_uri(uri),
        Some(uri) => {
            let dir = path.parent().unwrap_or_else(|| Path::new("."));
            std::fs::read(dir.join(uri)).map_err(|e| format!("{}: {e}", path.display()))
        }
        None => {
            if index == 0
                && let Some(bin) = glb_bin
            {
                return Ok(bin.to_vec());
            }
            Err(format!("{}: buffer {index} has no data", path.display()))
        }
    }
}

fn decode_data_uri(uri: &str) -> Result<Vec<u8>, String> {
    let (_, data) = uri
        .split_once(',')
        .ok_or_else(|| "invalid data URI".to_string())?;
    if uri.starts_with("data:") && uri[..uri.find(',').unwrap_or(0)].contains("base64") {
        base64_decode(data)
    } else {
        Ok(data.as_bytes().to_vec())
    }
}

fn base64_decode(s: &str) -> Result<Vec<u8>, String> {
    let mut out = Vec::with_capacity(s.len() * 3 / 4);
    let mut buf = 0u32;
    let mut bits = 0u32;
    for b in s.bytes() {
        let v = match b {
            b'A'..=b'Z' => b - b'A',
            b'a'..=b'z' => b - b'a' + 26,
            b'0'..=b'9' => b - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            b'=' | b'\n' | b'\r' | b' ' | b'\t' => continue,
            _ => return Err("invalid base64 data".into()),
        };
        buf = (buf << 6) | u32::from(v);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((buf >> bits) as u8);
            buf &= (1 << bits) - 1;
        }
    }
    Ok(out)
}

fn accessor(doc: &Value, buffers: &[Vec<u8>], index: usize) -> Result<Vec<Vec<f64>>, String> {
    let acc = doc
        .get("accessors")
        .and_then(|a| a.get(index))
        .ok_or_else(|| format!("glTF accessor {index} is missing"))?;
    if acc.get("sparse").is_some() {
        return Err("glTF sparse accessors are not supported".into());
    }
    let count = acc
        .get("count")
        .and_then(Value::as_u64)
        .ok_or("glTF accessor has no count")? as usize;
    let component = acc
        .get("componentType")
        .and_then(Value::as_u64)
        .ok_or("glTF accessor has no componentType")? as u32;
    let ty = acc.get("type").and_then(Value::as_str).unwrap_or("SCALAR");
    let comps = match ty {
        "SCALAR" => 1,
        "VEC2" => 2,
        "VEC3" => 3,
        "VEC4" => 4,
        "MAT2" => 4,
        "MAT3" => 9,
        "MAT4" => 16,
        _ => return Err(format!("glTF accessor type “{ty}” is not supported")),
    };
    let view_idx = acc
        .get("bufferView")
        .and_then(Value::as_u64)
        .ok_or("glTF accessor has no bufferView")? as usize;
    let view = doc
        .get("bufferViews")
        .and_then(|v| v.get(view_idx))
        .ok_or_else(|| format!("glTF bufferView {view_idx} is missing"))?;
    let buffer_idx = view.get("buffer").and_then(Value::as_u64).unwrap_or(0) as usize;
    let data = buffers
        .get(buffer_idx)
        .ok_or_else(|| format!("glTF buffer {buffer_idx} is missing"))?;
    let comp_size = match component {
        5120 | 5121 => 1usize,
        5122 | 5123 => 2,
        5125 | 5126 => 4,
        _ => return Err(format!("glTF component type {component} is not supported")),
    };
    let stride = view
        .get("byteStride")
        .and_then(Value::as_u64)
        .map_or(comps * comp_size, |v| v as usize);
    let start = view.get("byteOffset").and_then(Value::as_u64).unwrap_or(0) as usize
        + acc.get("byteOffset").and_then(Value::as_u64).unwrap_or(0) as usize;
    let normalized = acc
        .get("normalized")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let mut out = Vec::with_capacity(count);
    for i in 0..count {
        let base = start + i * stride;
        let mut vals = Vec::with_capacity(comps);
        for c in 0..comps {
            let at = base + c * comp_size;
            let slice = data
                .get(at..at + comp_size)
                .ok_or("glTF accessor runs past the buffer")?;
            let raw: f64 = match component {
                5120 => f64::from(slice[0] as i8),
                5121 => f64::from(slice[0]),
                5122 => f64::from(i16::from_le_bytes([slice[0], slice[1]])),
                5123 => f64::from(u16::from_le_bytes([slice[0], slice[1]])),
                5125 => f64::from(u32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]])),
                5126 => f64::from(f32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]])),
                _ => 0.0,
            };
            let v = if normalized && component != 5126 {
                match component {
                    5120 => (raw / 127.0).max(-1.0),
                    5121 => raw / 255.0,
                    5122 => (raw / 32767.0).max(-1.0),
                    5123 => raw / 65535.0,
                    _ => raw,
                }
            } else {
                raw
            };
            vals.push(v);
        }
        out.push(vals);
    }
    Ok(out)
}

fn read_obj(path: &Path) -> Result<Model, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let dir = path.parent().unwrap_or_else(|| Path::new("."));
    let mut vertices: Vec<[f64; 3]> = Vec::new();
    let mut texcoords: Vec<[f32; 2]> = Vec::new();
    let mut normals: Vec<[f32; 3]> = Vec::new();
    let mut triangles = Vec::new();
    let mut materials: Vec<Material> = Vec::new();
    let mut material_names: BTreeMap<String, usize> = BTreeMap::new();
    let mut textures: Vec<Texture> = Vec::new();
    let mut primitives: BTreeMap<Option<usize>, Primitive> = BTreeMap::new();
    let mut current: Option<usize> = None;
    for raw in text.lines() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let mut it = line.split_whitespace();
        match it.next() {
            Some("mtllib") => {
                let file = line["mtllib".len()..].trim();
                load_mtl(
                    dir,
                    file,
                    &mut materials,
                    &mut material_names,
                    &mut textures,
                );
            }
            Some("v") => {
                let nums: Vec<f64> = it.filter_map(|s| s.parse().ok()).collect();
                if nums.len() >= 3 {
                    vertices.push([nums[0], nums[1], nums[2]]);
                }
            }
            Some("vt") => {
                let nums: Vec<f32> = it.filter_map(|s| s.parse().ok()).collect();
                if nums.len() >= 2 {
                    texcoords.push([nums[0], nums[1]]);
                }
            }
            Some("vn") => {
                let nums: Vec<f32> = it.filter_map(|s| s.parse().ok()).collect();
                if nums.len() >= 3 {
                    let n = normalize([f64::from(nums[0]), f64::from(nums[1]), f64::from(nums[2])]);
                    normals.push([n[0] as f32, n[1] as f32, n[2] as f32]);
                }
            }
            Some("usemtl") => {
                let name = line["usemtl".len()..].trim().to_string();
                if name.is_empty() {
                    current = None;
                } else {
                    let index = if let Some(&index) = material_names.get(&name) {
                        index
                    } else {
                        let index = materials.len();
                        materials.push(Material {
                            name: name.clone(),
                            metallic: 0.0,
                            roughness: 0.5,
                            ..Material::default()
                        });
                        material_names.insert(name, index);
                        index
                    };
                    current = Some(index);
                }
            }
            Some("f") => {
                let face: Vec<(usize, Option<usize>, Option<usize>)> = it
                    .filter_map(|tok| {
                        let mut parts = tok.split('/');
                        let v = parts.next()?.parse::<isize>().ok()?;
                        let vi = if v > 0 {
                            (v - 1) as usize
                        } else if v < 0 {
                            vertices.len().checked_sub((-v) as usize)?
                        } else {
                            return None;
                        };
                        let ti = parts
                            .next()
                            .filter(|s| !s.is_empty())
                            .and_then(|s| s.parse::<isize>().ok())
                            .and_then(|i| {
                                if i > 0 {
                                    Some((i - 1) as usize)
                                } else if i < 0 {
                                    texcoords.len().checked_sub((-i) as usize)
                                } else {
                                    None
                                }
                            });
                        let ni = parts
                            .next()
                            .filter(|s| !s.is_empty())
                            .and_then(|s| s.parse::<isize>().ok())
                            .and_then(|i| {
                                if i > 0 {
                                    Some((i - 1) as usize)
                                } else if i < 0 {
                                    normals.len().checked_sub((-i) as usize)
                                } else {
                                    None
                                }
                            });
                        Some((vi, ti, ni))
                    })
                    .collect();
                for k in 1..face.len().saturating_sub(1) {
                    let corners = [face[0], face[k], face[k + 1]];
                    let (Some(pa), Some(pb), Some(pc)) = (
                        vertices.get(corners[0].0),
                        vertices.get(corners[1].0),
                        vertices.get(corners[2].0),
                    ) else {
                        continue;
                    };
                    let tri = [
                        [pa[0] as f32, pa[1] as f32, pa[2] as f32],
                        [pb[0] as f32, pb[1] as f32, pb[2] as f32],
                        [pc[0] as f32, pc[1] as f32, pc[2] as f32],
                    ];
                    triangles.push(tri);
                    let fallback = face_normal(tri[0], tri[1], tri[2]);
                    let primitive = primitives.entry(current).or_default();
                    primitive.material = current;
                    for (vi, ti, ni) in corners {
                        let Some(p) = vertices.get(vi) else {
                            continue;
                        };
                        primitive
                            .positions
                            .push([p[0] as f32, p[1] as f32, p[2] as f32]);
                        primitive
                            .normals
                            .push(ni.and_then(|i| normals.get(i).copied()).unwrap_or(fallback));
                        primitive.uvs.push(
                            ti.and_then(|i| texcoords.get(i).copied())
                                .unwrap_or([0.0, 0.0]),
                        );
                        let index = (primitive.positions.len() - 1) as u32;
                        primitive.indices.push(index);
                    }
                }
            }
            _ => {}
        }
    }
    finish(Model {
        name: model_name(path),
        triangles,
        primitives: primitives.into_values().collect(),
        materials,
        textures,
        ..Default::default()
    })
}

fn load_mtl(
    dir: &Path,
    file: &str,
    materials: &mut Vec<Material>,
    names: &mut BTreeMap<String, usize>,
    textures: &mut Vec<Texture>,
) {
    let base = PathBuf::from(dir).join(file);
    let Ok(text) = std::fs::read_to_string(&base) else {
        return;
    };
    let mut current: Option<usize> = None;
    let mtl_dir = base.parent().unwrap_or(dir);
    for raw in text.lines() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let mut it = line.split_whitespace();
        match it.next() {
            Some("newmtl") => {
                let name = line["newmtl".len()..].trim().to_string();
                let index = if let Some(&index) = names.get(&name) {
                    index
                } else {
                    let index = materials.len();
                    materials.push(Material {
                        name: name.clone(),
                        metallic: 0.0,
                        roughness: 0.5,
                        ..Material::default()
                    });
                    names.insert(name, index);
                    index
                };
                current = Some(index);
            }
            Some("Kd") => {
                if let Some(index) = current {
                    let nums: Vec<f64> = it.filter_map(|s| s.parse().ok()).collect();
                    if nums.len() >= 3 {
                        materials[index].base_color = [nums[0], nums[1], nums[2], 1.0];
                        materials[index].solid_color = [
                            (nums[0].clamp(0.0, 1.0) * 255.0).round() as u8,
                            (nums[1].clamp(0.0, 1.0) * 255.0).round() as u8,
                            (nums[2].clamp(0.0, 1.0) * 255.0).round() as u8,
                        ];
                    }
                }
            }
            Some("Ns") => {
                if let Some(index) = current
                    && let Some(ns) = it.next().and_then(|s| s.parse::<f64>().ok())
                {
                    materials[index].roughness =
                        (1.0 - (ns / 900.0).clamp(0.0, 1.0)).clamp(0.0, 1.0);
                }
            }
            Some("map_Kd") => {
                if let Some(index) = current {
                    let rel = line["map_Kd".len()..].trim();
                    if !rel.is_empty() {
                        let tex_path = mtl_dir.join(rel);
                        if let Ok(bytes) = std::fs::read(&tex_path)
                            && !bytes.is_empty()
                        {
                            let texture_index = textures.len();
                            let mime = image_mime(&bytes, Some(rel));
                            textures.push(Texture {
                                name: Path::new(rel)
                                    .file_stem()
                                    .map(|s| s.to_string_lossy().into_owned())
                                    .unwrap_or_else(|| "texture".into()),
                                mime,
                                bytes: Arc::new(bytes),
                            });
                            materials[index].base_color_texture = Some(texture_index);
                        }
                    }
                }
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_sample_glb_models() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/appliances");
        if !dir.is_dir() {
            return;
        }
        let fridge = read(&dir.join("refrigerator.glb")).unwrap();
        assert!(
            fridge.triangles.len() > 1000,
            "{} triangles",
            fridge.triangles.len()
        );
        let size = [
            fridge.hi[0] - fridge.lo[0],
            fridge.hi[1] - fridge.lo[1],
            fridge.hi[2] - fridge.lo[2],
        ];
        assert!(
            (500.0..700.0).contains(&size[0])
                && (1400.0..1600.0).contains(&size[1])
                && (600.0..800.0).contains(&size[2]),
            "refrigerator size in mm: {size:?}"
        );
        for file in ["microwave.glb", "oven.glb", "dishwasher.glb"] {
            let model = read(&dir.join(file)).unwrap();
            assert!(!model.triangles.is_empty(), "{file}");
            assert!(model.hi[0] > model.lo[0] && model.hi[1] > model.lo[1]);
        }
        assert!(
            fridge.materials.len() >= 3,
            "materials: {:?}",
            fridge.materials
        );
        assert!(
            fridge.textures.len() >= 3,
            "textures: {}",
            fridge.textures.len()
        );
        assert!(
            fridge.primitives.len() >= 3,
            "primitives: {}",
            fridge.primitives.len()
        );
        let body = fridge
            .materials
            .iter()
            .find(|m| m.name == "refrigerator_body_pbr")
            .expect("refrigerator body material");
        assert!(body.base_color_texture.is_some());
        assert!(body.metallic_roughness_texture.is_some());
        assert!(body.base_color[0] > 0.9 && body.base_color[3] > 0.9);
        let tex = &fridge.textures[body.base_color_texture.unwrap()];
        assert!(tex.bytes.len() > 1000, "embedded texture bytes");
        assert_eq!(tex.mime, "image/jpeg");
        let primitive = fridge
            .primitives
            .iter()
            .find(|p| p.material.is_some())
            .expect("material primitive");
        assert_eq!(primitive.positions.len(), primitive.normals.len());
        assert_eq!(primitive.positions.len(), primitive.uvs.len());
        assert!(!primitive.indices.is_empty());
        assert!(
            primitive.uvs.iter().any(|uv| uv[0] != 0.0 || uv[1] != 0.0),
            "texture coordinates are kept"
        );
        let oven = read(&dir.join("oven.glb")).unwrap();
        let glass = oven
            .materials
            .iter()
            .find(|m| m.name.contains("glass"))
            .expect("oven glass material");
        assert_eq!(glass.alpha_mode, AlphaMode::Blend);
        assert!((glass.base_color[3] - 0.42).abs() < 0.01);
        assert!(
            glass.solid_color[0] < 100,
            "dark glass colour: {:?}",
            glass.solid_color
        );
    }

    #[test]
    fn obj_keeps_uvs_normals_and_mtl_material() {
        let dir =
            std::env::temp_dir().join(format!("cabinetcraft-model3d-obj-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("paint.mtl"),
            "newmtl Painted\nKd 0.2 0.4 0.8\nNs 10\n",
        )
        .unwrap();
        let path = dir.join("quad.obj");
        std::fs::write(
            &path,
            "mtllib paint.mtl\nv 0 0 0\nv 10 0 0\nv 0 20 0\nvt 0 0\nvt 1 0\nvt 0 1\nvn 0 0 1\nusemtl Painted\nf 1/1/1 2/2/1 3/3/1\n",
        )
        .unwrap();
        let m = read(&path).unwrap();
        assert_eq!(m.triangles.len(), 1);
        assert_eq!(m.materials.len(), 1);
        assert_eq!(m.materials[0].name, "Painted");
        assert_eq!(m.materials[0].solid_color, [51, 102, 204]);
        assert_eq!(m.primitives.len(), 1);
        let p = &m.primitives[0];
        assert_eq!(p.material, Some(0));
        assert_eq!(p.uvs.len(), 3);
        assert_eq!(p.normals.len(), 3);
        assert_eq!(p.normals[0], [0.0, 0.0, 1.0]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn reads_obj_triangles_and_bounds() {
        let dir = std::env::temp_dir().join(format!("cabinetcraft-model3d-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("box.obj");
        std::fs::write(
            &path,
            "v 0 0 0\nv 10 0 0\nv 0 20 0\nv 0 0 30\nf 1 2 3\nf 1 2 4\n",
        )
        .unwrap();
        let m = read(&path).unwrap();
        assert_eq!(m.triangles.len(), 2);
        assert_eq!(m.lo, [0.0, 0.0, 0.0]);
        assert_eq!(m.hi, [10.0, 20.0, 30.0]);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
