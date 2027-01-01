//! glTF 2.0 / GLB export for PBR rendering (Bloodshot path tracer, Blender, viewers).
//!
//! Scene nodes follow the project: one node per placed instance (translation and Y rotation) with
//! a child node per part, plus a room node for walls/floors when present. Materials carry the real
//! project values: baseColorFactor from Material.color (sRGB → linear), roughness from gloss,
//! alpha/transmission from transparency, baseColorTexture with UVs tiled by texture_size and the
//! grain flag in extras. Geometry is exported in metres (glTF convention), Y up, Z front.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use serde_json::{Value, json};

use crate::design::{self, Furniture, Part};
use crate::scene_export::{
    self, DEFAULT_TILE, MaterialInfo, NodeKind, Scene, kind_key, material_infos,
};

const COMPONENT_FLOAT: u32 = 5126;
const COMPONENT_UINT: u32 = 5125;
const TARGET_ARRAY_BUFFER: u32 = 34962;
const TARGET_ELEMENT_ARRAY_BUFFER: u32 = 34963;
const WRAP_REPEAT: u32 = 10497;
const FILTER_LINEAR: u32 = 9729;
const FILTER_LINEAR_MIPMAP_LINEAR: u32 = 9987;

/// Writes a glTF scene: `.gltf` produces embedded-data JSON, any other extension (default) GLB.
pub fn save(path: &Path, scene: &Scene) -> Result<(), String> {
    let is_json = path
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("gltf"));
    if is_json {
        save_gltf(path, scene)
    } else {
        save_glb(path, scene)
    }
}

/// Writes one binary GLB file (geometry, materials and textures embedded).
pub fn save_glb(path: &Path, scene: &Scene) -> Result<(), String> {
    let (json, bin) = build(scene)?;
    let bytes = to_glb(&json, &bin)?;
    crate::write(path, bytes).map_err(|e| format!("{}: {e}", path.display()))
}

/// Writes one self-contained JSON glTF (`.gltf` with base64 data URI buffers).
pub fn save_gltf(path: &Path, scene: &Scene) -> Result<(), String> {
    let (mut json, bin) = build(scene)?;
    json["buffers"][0]["uri"] = json!(format!(
        "data:application/octet-stream;base64,{}",
        base64(&bin)
    ));
    let text = serde_json::to_string_pretty(&json).map_err(|e| format!("gltf: {e}"))?;
    crate::write(path, text).map_err(|e| format!("{}: {e}", path.display()))
}

/// Builds the glTF JSON document and its binary buffer (without the buffer URI).
pub fn build(scene: &Scene) -> Result<(Value, Vec<u8>), String> {
    let infos = material_infos(scene);
    let mut b = Builder::new(infos);
    b.materials()?;
    for node in &scene.nodes {
        match node.kind {
            NodeKind::Part => {
                for part in &node.parts {
                    if let Some(idx) = b.part_node(part) {
                        b.roots.push(idx);
                    }
                }
                if let Some(idx) = b.hardware_node(node) {
                    b.roots.push(idx);
                }
            }
            NodeKind::Room => {
                let mut children = Vec::new();
                for part in &node.parts {
                    if let Some(idx) = b.part_node(part) {
                        children.push(idx);
                    }
                }
                if !children.is_empty() {
                    let idx = b.nodes.len();
                    b.nodes.push(json!({
                        "name": clean(&node.name),
                        "children": children,
                        "extras": {"cabinetcraft": {"kind": "room"}}
                    }));
                    b.roots.push(idx);
                }
            }
            NodeKind::Instance => {
                let mut children = Vec::new();
                for part in &node.parts {
                    if let Some(idx) = b.part_node(part) {
                        children.push(idx);
                    }
                }
                if let Some(idx) = b.hardware_node(node) {
                    children.push(idx);
                }
                let angle = node.rotation.to_radians() / 2.0;
                let (sin, cos) = angle.sin_cos();
                let idx = b.nodes.len();
                b.nodes.push(json!({
                    "name": clean(&node.name),
                    "translation": [
                        round6(node.position[0] / 1000.0),
                        round6(node.position[1] / 1000.0),
                        round6(node.position[2] / 1000.0)
                    ],
                    "rotation": [0.0, round6(sin), 0.0, round6(cos)],
                    "children": children,
                    "extras": {"cabinetcraft": {
                        "kind": "instance",
                        "instance_id": node.id,
                        "rotation_degrees": node.rotation,
                        "visible": node.visible
                    }}
                }));
                b.roots.push(idx);
            }
        }
    }
    let mut doc = json!({
        "asset": {
            "version": "2.0",
            "generator": "CabinetCraft",
            "extras": {
                "name": scene.name,
                "units": "m",
                "source_units": "mm",
                "coordinate_system": "X right, Y up, Z front",
                "uv": "TEXCOORD_0 = uv_mm / texture_size_mm (repeat wrap)",
                "finish_mapping": {
                    "baseColorFactor": "Material.color sRGB converted to linear; role fallback when color is unset",
                    "roughnessFactor": "1 - gloss / 100",
                    "alpha": "1 - transparency / 100 (alphaMode BLEND; KHR_materials_transmission when transparency > 0)",
                    "metallicFactor": 0
                }
            }
        },
        "scene": 0,
        "scenes": [{"name": clean(&scene.name), "nodes": b.roots}],
        "nodes": b.nodes,
        "meshes": b.meshes,
        "materials": b.materials,
        "accessors": b.accessors,
        "bufferViews": b.views,
        "buffers": [{"byteLength": b.bin.len()}]
    });
    if !b.textures.is_empty() {
        doc["textures"] = json!(b.textures);
        doc["images"] = json!(b.images);
        doc["samplers"] = json!(b.samplers);
    }
    if !b.extensions.is_empty() {
        doc["extensionsUsed"] = json!(b.extensions.iter().collect::<Vec<_>>());
    }
    Ok((doc, b.bin))
}

/// Packs a JSON glTF and its binary buffer into the GLB container.
pub fn to_glb(json: &Value, bin: &[u8]) -> Result<Vec<u8>, String> {
    let mut json_bytes = serde_json::to_vec(json).map_err(|e| format!("gltf: {e}"))?;
    while !json_bytes.len().is_multiple_of(4) {
        json_bytes.push(b' ');
    }
    let mut bin_padded = bin.to_vec();
    while !bin_padded.len().is_multiple_of(4) {
        bin_padded.push(0);
    }
    let has_bin = !bin_padded.is_empty();
    let total = 12 + 8 + json_bytes.len() + if has_bin { 8 + bin_padded.len() } else { 0 };
    let mut out = Vec::with_capacity(total);
    out.extend_from_slice(b"glTF");
    out.extend_from_slice(&2u32.to_le_bytes());
    out.extend_from_slice(&(total as u32).to_le_bytes());
    out.extend_from_slice(&(json_bytes.len() as u32).to_le_bytes());
    out.extend_from_slice(&0x4E4F534Au32.to_le_bytes());
    out.extend_from_slice(&json_bytes);
    if has_bin {
        out.extend_from_slice(&(bin_padded.len() as u32).to_le_bytes());
        out.extend_from_slice(&0x004E4942u32.to_le_bytes());
        out.extend_from_slice(&bin_padded);
    }
    Ok(out)
}

struct Builder {
    infos: Vec<MaterialInfo>,
    info_index: BTreeMap<String, usize>,
    material_index: BTreeMap<String, usize>,
    bin: Vec<u8>,
    views: Vec<Value>,
    accessors: Vec<Value>,
    materials: Vec<Value>,
    textures: Vec<Value>,
    images: Vec<Value>,
    samplers: Vec<Value>,
    texture_cache: BTreeMap<String, usize>,
    component_materials: BTreeMap<(String, usize), usize>,
    component_textures: BTreeMap<(String, usize), usize>,
    meshes: Vec<Value>,
    nodes: Vec<Value>,
    roots: Vec<usize>,
    extensions: BTreeSet<&'static str>,
}

impl Builder {
    fn new(infos: Vec<MaterialInfo>) -> Self {
        let info_index = infos
            .iter()
            .enumerate()
            .map(|(i, info)| (info.name.clone(), i))
            .collect();
        Builder {
            infos,
            info_index,
            material_index: BTreeMap::new(),
            bin: Vec::new(),
            views: Vec::new(),
            accessors: Vec::new(),
            materials: Vec::new(),
            textures: Vec::new(),
            images: Vec::new(),
            samplers: Vec::new(),
            texture_cache: BTreeMap::new(),
            component_materials: BTreeMap::new(),
            component_textures: BTreeMap::new(),
            meshes: Vec::new(),
            nodes: Vec::new(),
            roots: Vec::new(),
            extensions: BTreeSet::new(),
        }
    }

    fn materials(&mut self) -> Result<(), String> {
        let infos = self.infos.clone();
        for info in &infos {
            let texture = match info.texture.as_deref() {
                Some(path) => self.texture(path)?,
                None => None,
            };
            let lin = info.color_linear().map(round6);
            let mut pbr = json!({
                "baseColorFactor": [lin[0], lin[1], lin[2], round6(info.alpha())],
                "roughnessFactor": round6(info.roughness()),
                "metallicFactor": 0.0
            });
            if let Some(t) = texture {
                pbr["baseColorTexture"] = json!({"index": t});
            }
            let mut mat = json!({
                "name": info.name,
                "pbrMetallicRoughness": pbr,
                "extras": {"cabinetcraft": {
                    "material": info.name,
                    "color": info.hex(),
                    "color_source": if info.explicit_color { "material" } else { "fallback" },
                    "texture_size_mm": info.texture_size,
                    "grain": info.grain,
                    "gloss": info.gloss,
                    "transparency": info.transparency
                }}
            });
            if info.transparency > 0.0 {
                mat["alphaMode"] = json!("BLEND");
                mat["extensions"] = json!({
                    "KHR_materials_transmission": {
                        "transmissionFactor": round6(info.transparency / 100.0)
                    }
                });
                self.extensions.insert("KHR_materials_transmission");
            }
            self.material_index
                .insert(info.name.clone(), self.materials.len());
            self.materials.push(mat);
        }
        Ok(())
    }

    fn texture(&mut self, path: &str) -> Result<Option<usize>, String> {
        if let Some(idx) = self.texture_cache.get(path) {
            return Ok(Some(*idx));
        }
        let ext = Path::new(path)
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or_default()
            .to_ascii_lowercase();
        let mime = match ext.as_str() {
            "png" => "image/png",
            "jpg" | "jpeg" => "image/jpeg",
            "webp" => "image/webp",
            _ => return Ok(None),
        };
        let bytes = match std::fs::read(path) {
            Ok(b) if !b.is_empty() => b,
            _ => {
                let resolved = crate::assets::resolve(path, None);
                match std::fs::read(&resolved) {
                    Ok(b) if !b.is_empty() => b,
                    _ => return Ok(None),
                }
            }
        };
        let view = self.add_view(&bytes, None);
        let image = self.images.len();
        let name = Path::new(path)
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| "texture".into());
        self.images.push(json!({
            "bufferView": view,
            "mimeType": mime,
            "name": name
        }));
        if self.samplers.is_empty() {
            self.samplers.push(json!({
                "magFilter": FILTER_LINEAR,
                "minFilter": FILTER_LINEAR_MIPMAP_LINEAR,
                "wrapS": WRAP_REPEAT,
                "wrapT": WRAP_REPEAT
            }));
        }
        let texture = self.textures.len();
        self.textures.push(json!({"sampler": 0, "source": image}));
        self.texture_cache.insert(path.to_string(), texture);
        Ok(Some(texture))
    }

    fn part_node(&mut self, part: &Part) -> Option<usize> {
        let mesh = crate::mesh::build(std::slice::from_ref(part), |_| false);
        if mesh.indices.is_empty() {
            return None;
        }
        let tile = self
            .info_index
            .get(&part.panel.material)
            .map(|&i| self.infos[i].texture_size)
            .unwrap_or(DEFAULT_TILE);
        let positions: Vec<[f32; 3]> = mesh
            .vertices
            .iter()
            .map(|v| [v.pos[0] / 1000.0, v.pos[1] / 1000.0, v.pos[2] / 1000.0])
            .collect();
        let normals: Vec<[f32; 3]> = mesh.vertices.iter().map(|v| v.normal).collect();
        let uvs: Vec<[f32; 2]> = mesh
            .vertices
            .iter()
            .map(|v| {
                [
                    (f64::from(v.uv[0]) / tile[0]) as f32,
                    (f64::from(v.uv[1]) / tile[1]) as f32,
                ]
            })
            .collect();
        let material = self.material_index.get(&part.panel.material).copied();
        let label = part_label(&part.panel.pos, &part.panel.name);
        let mesh_index = self.add_mesh(
            &label,
            &positions,
            &normals,
            Some(&uvs),
            &mesh.indices,
            material,
        );
        let idx = self.nodes.len();
        self.nodes.push(json!({
            "name": clean(&label),
            "mesh": mesh_index,
            "extras": {"cabinetcraft": {
                "kind": "part",
                "part_key": part.key,
                "owner": part.owner,
                "part_kind": kind_key(part.kind),
                "material": part.panel.material
            }}
        }));
        Some(idx)
    }

    fn hardware_node(&mut self, node: &scene_export::Node) -> Option<usize> {
        let mut primitives: Vec<Value> = Vec::new();
        let mut positions: Vec<[f32; 3]> = Vec::new();
        let mut normals: Vec<[f32; 3]> = Vec::new();
        let mut indices: Vec<u32> = Vec::new();
        for (f, frame) in &node.hardware {
            let source_path = crate::assets::resolve(&f.source, None);
            if !f.source.is_empty()
                && let Ok(info) = crate::library::read(&source_path)
                && let Some(model) = &info.model
            {
                for primitive in &model.primitives {
                    if primitive.indices.len() < 3 {
                        continue;
                    }
                    let material = primitive.material.and_then(|index| {
                        model.materials.get(index).map(|material| {
                            self.component_material(&f.source, index, material, &model.textures)
                        })
                    });
                    let positions: Vec<[f32; 3]> = primitive
                        .positions
                        .iter()
                        .map(|p| {
                            let w = frame.apply(p.map(f64::from));
                            [
                                (w[0] / 1000.0) as f32,
                                (w[1] / 1000.0) as f32,
                                (w[2] / 1000.0) as f32,
                            ]
                        })
                        .collect();
                    let mut normals: Vec<[f32; 3]> = primitive
                        .normals
                        .iter()
                        .map(|n| {
                            let w = frame.dir(n.map(f64::from));
                            let len = (w[0] * w[0] + w[1] * w[1] + w[2] * w[2]).sqrt();
                            if len < 1e-12 {
                                [0.0, 1.0, 0.0]
                            } else {
                                [
                                    (w[0] / len) as f32,
                                    (w[1] / len) as f32,
                                    (w[2] / len) as f32,
                                ]
                            }
                        })
                        .collect();
                    while normals.len() < positions.len() {
                        normals.push([0.0, 1.0, 0.0]);
                    }
                    let uvs = (!primitive.uvs.is_empty()).then_some(primitive.uvs.as_slice());
                    primitives.push(self.add_primitive(
                        &positions,
                        &normals,
                        uvs,
                        &primitive.indices,
                        material,
                    ));
                }
                continue;
            }
            let Some(mesh) = hardware_mesh(f) else {
                continue;
            };
            // Instance hardware keeps the instance's local frame (the instance node supplies the
            // transform); part/project hardware is already in world coordinates.
            for t in &mesh {
                let w = t.map(|q| frame.apply(q.map(f64::from)));
                let (a, b) = (
                    std::array::from_fn::<f64, 3, _>(|k| w[1][k] - w[0][k]),
                    std::array::from_fn::<f64, 3, _>(|k| w[2][k] - w[0][k]),
                );
                let n = [
                    a[1] * b[2] - a[2] * b[1],
                    a[2] * b[0] - a[0] * b[2],
                    a[0] * b[1] - a[1] * b[0],
                ];
                let l = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
                if l < 1e-12 {
                    continue;
                }
                let base = positions.len() as u32;
                for q in w {
                    positions.push([
                        (q[0] / 1000.0) as f32,
                        (q[1] / 1000.0) as f32,
                        (q[2] / 1000.0) as f32,
                    ]);
                    normals.push([(n[0] / l) as f32, (n[1] / l) as f32, (n[2] / l) as f32]);
                }
                indices.extend_from_slice(&[base, base + 1, base + 2]);
            }
        }
        if !indices.is_empty() {
            let material = self.hardware_material();
            primitives.push(self.add_primitive(
                &positions,
                &normals,
                None,
                &indices,
                Some(material),
            ));
        }
        let mesh_index = self.add_mesh_primitives("Hardware", primitives)?;
        let idx = self.nodes.len();
        self.nodes.push(json!({
            "name": "Hardware",
            "mesh": mesh_index,
            "extras": {"cabinetcraft": {"kind": "hardware"}}
        }));
        Some(idx)
    }

    /// Registers a component model material, embedding its base colour, metallic/roughness and
    /// normal textures into the GLB (deduplicated by source path and texture index).
    fn component_material(
        &mut self,
        source: &str,
        index: usize,
        material: &crate::model3d::Material,
        textures: &[crate::model3d::Texture],
    ) -> usize {
        let key = (source.to_string(), index);
        if let Some(&material_index) = self.component_materials.get(&key) {
            return material_index;
        }
        let [r, g, b, a] = material.base_color;
        let mut pbr = json!({
            "baseColorFactor": [round6(r), round6(g), round6(b), round6(a)],
            "metallicFactor": round6(material.metallic),
            "roughnessFactor": round6(material.roughness),
        });
        if let Some(texture_index) = material.base_color_texture
            && let Some(texture) = textures.get(texture_index)
        {
            let index = self.component_texture(source, texture_index, texture);
            pbr["baseColorTexture"] = json!({"index": index});
        }
        if let Some(texture_index) = material.metallic_roughness_texture
            && let Some(texture) = textures.get(texture_index)
        {
            let index = self.component_texture(source, texture_index, texture);
            pbr["metallicRoughnessTexture"] = json!({"index": index});
        }
        let mut value = json!({
            "name": clean(&material.name),
            "pbrMetallicRoughness": pbr,
            "doubleSided": material.double_sided,
            "extras": {"cabinetcraft": {
                "component_material": material.name,
                "source": clean(source)
            }}
        });
        if let Some(texture_index) = material.normal_texture
            && let Some(texture) = textures.get(texture_index)
        {
            let index = self.component_texture(source, texture_index, texture);
            value["normalTexture"] = json!({"index": index});
        }
        match material.alpha_mode {
            crate::model3d::AlphaMode::Blend => {
                value["alphaMode"] = json!("BLEND");
            }
            crate::model3d::AlphaMode::Mask => {
                value["alphaMode"] = json!("MASK");
                value["alphaCutoff"] = json!(round6(material.alpha_cutoff));
            }
            crate::model3d::AlphaMode::Opaque => {}
        }
        let material_index = self.materials.len();
        self.materials.push(value);
        self.component_materials.insert(key, material_index);
        material_index
    }

    fn component_texture(
        &mut self,
        source: &str,
        index: usize,
        texture: &crate::model3d::Texture,
    ) -> usize {
        let key = (source.to_string(), index);
        if let Some(&texture_index) = self.component_textures.get(&key) {
            return texture_index;
        }
        let view = self.add_view(texture.bytes.as_slice(), None);
        let image = self.images.len();
        self.images.push(json!({
            "bufferView": view,
            "mimeType": texture.mime,
            "name": clean(&texture.name)
        }));
        if self.samplers.is_empty() {
            self.samplers.push(json!({
                "magFilter": FILTER_LINEAR,
                "minFilter": FILTER_LINEAR_MIPMAP_LINEAR,
                "wrapS": WRAP_REPEAT,
                "wrapT": WRAP_REPEAT
            }));
        }
        let texture_index = self.textures.len();
        self.textures.push(json!({"sampler": 0, "source": image}));
        self.component_textures.insert(key, texture_index);
        texture_index
    }

    fn hardware_material(&mut self) -> usize {
        if let Some(&idx) = self.material_index.get("hardware") {
            return idx;
        }
        let rgb = [158u8, 163, 173];
        let lin = scene_export::srgb_to_linear(rgb).map(round6);
        let idx = self.materials.len();
        self.materials.push(json!({
            "name": "hardware",
            "pbrMetallicRoughness": {
                "baseColorFactor": [lin[0], lin[1], lin[2], 1.0],
                "roughnessFactor": 0.6,
                "metallicFactor": 0.0
            },
            "extras": {"cabinetcraft": {"material": "hardware", "synthetic": true}}
        }));
        self.material_index.insert("hardware".into(), idx);
        idx
    }

    fn add_mesh(
        &mut self,
        name: &str,
        positions: &[[f32; 3]],
        normals: &[[f32; 3]],
        uvs: Option<&[[f32; 2]]>,
        indices: &[u32],
        material: Option<usize>,
    ) -> usize {
        let primitive = self.add_primitive(positions, normals, uvs, indices, material);
        self.add_mesh_primitives(name, vec![primitive])
            .expect("one primitive")
    }

    fn add_mesh_primitives(&mut self, name: &str, primitives: Vec<Value>) -> Option<usize> {
        if primitives.is_empty() {
            return None;
        }
        let idx = self.meshes.len();
        self.meshes
            .push(json!({"name": clean(name), "primitives": primitives}));
        Some(idx)
    }

    fn add_primitive(
        &mut self,
        positions: &[[f32; 3]],
        normals: &[[f32; 3]],
        uvs: Option<&[[f32; 2]]>,
        indices: &[u32],
        material: Option<usize>,
    ) -> Value {
        let pos_view = self.add_view(&vec3_bytes(positions), Some(TARGET_ARRAY_BUFFER));
        let mut lo = [f64::MAX; 3];
        let mut hi = [f64::MIN; 3];
        for p in positions {
            for k in 0..3 {
                lo[k] = lo[k].min(f64::from(p[k]));
                hi[k] = hi[k].max(f64::from(p[k]));
            }
        }
        let acc_pos = self.add_accessor(
            pos_view,
            COMPONENT_FLOAT,
            positions.len(),
            "VEC3",
            Some((lo.map(round6), hi.map(round6))),
        );
        let nrm_view = self.add_view(&vec3_bytes(normals), Some(TARGET_ARRAY_BUFFER));
        let acc_nrm = self.add_accessor(nrm_view, COMPONENT_FLOAT, normals.len(), "VEC3", None);
        let mut attributes = json!({"POSITION": acc_pos, "NORMAL": acc_nrm});
        if let Some(uvs) = uvs {
            let uv_view = self.add_view(&vec2_bytes(uvs), Some(TARGET_ARRAY_BUFFER));
            let acc_uv = self.add_accessor(uv_view, COMPONENT_FLOAT, uvs.len(), "VEC2", None);
            attributes["TEXCOORD_0"] = json!(acc_uv);
        }
        let idx_view = self.add_view(&u32_bytes(indices), Some(TARGET_ELEMENT_ARRAY_BUFFER));
        let acc_idx = self.add_accessor(idx_view, COMPONENT_UINT, indices.len(), "SCALAR", None);
        let mut primitive = json!({"attributes": attributes, "indices": acc_idx});
        if let Some(m) = material {
            primitive["material"] = json!(m);
        }
        primitive
    }

    fn add_view(&mut self, data: &[u8], target: Option<u32>) -> usize {
        while !self.bin.len().is_multiple_of(4) {
            self.bin.push(0);
        }
        let offset = self.bin.len();
        self.bin.extend_from_slice(data);
        let mut view = json!({
            "buffer": 0,
            "byteOffset": offset,
            "byteLength": data.len()
        });
        if let Some(t) = target {
            view["target"] = json!(t);
        }
        self.views.push(view);
        self.views.len() - 1
    }

    fn add_accessor(
        &mut self,
        view: usize,
        component_type: u32,
        count: usize,
        ty: &str,
        minmax: Option<([f64; 3], [f64; 3])>,
    ) -> usize {
        let mut acc = json!({
            "bufferView": view,
            "byteOffset": 0,
            "componentType": component_type,
            "count": count,
            "type": ty
        });
        if let Some((lo, hi)) = minmax {
            acc["min"] = json!([lo[0], lo[1], lo[2]]);
            acc["max"] = json!([hi[0], hi[1], hi[2]]);
        }
        self.accessors.push(acc);
        self.accessors.len() - 1
    }
}

fn hardware_mesh(f: &Furniture) -> Option<Vec<crate::panel::Tri>> {
    if f.source.is_empty() && f.kind == crate::i18n::bazis("library.leg") {
        Some(design::leg_mesh(f.hi[1]))
    } else {
        crate::library::read(Path::new(&f.source))
            .ok()
            .map(|m| m.mesh)
    }
}

fn part_label(pos: &str, name: &str) -> String {
    format!("{} {}", pos, name).trim().to_string()
}

fn clean(s: &str) -> String {
    s.replace(['\r', '\n', '\t'], " ").trim().to_string()
}

fn round6(v: f64) -> f64 {
    (v * 1e6).round() / 1e6
}

fn vec3_bytes(values: &[[f32; 3]]) -> Vec<u8> {
    let mut out = Vec::with_capacity(values.len() * 12);
    for v in values {
        for c in v {
            out.extend_from_slice(&c.to_le_bytes());
        }
    }
    out
}

fn vec2_bytes(values: &[[f32; 2]]) -> Vec<u8> {
    let mut out = Vec::with_capacity(values.len() * 8);
    for v in values {
        for c in v {
            out.extend_from_slice(&c.to_le_bytes());
        }
    }
    out
}

fn u32_bytes(values: &[u32]) -> Vec<u8> {
    let mut out = Vec::with_capacity(values.len() * 4);
    for v in values {
        out.extend_from_slice(&v.to_le_bytes());
    }
    out
}

/// Standard base64 encoding (used for the self-contained `.gltf` buffer data URI).
pub fn base64(data: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for chunk in data.chunks(3) {
        let b = [
            chunk[0],
            chunk.get(1).copied().unwrap_or(0),
            chunk.get(2).copied().unwrap_or(0),
        ];
        let n = (u32::from(b[0]) << 16) | (u32::from(b[1]) << 8) | u32::from(b[2]);
        out.push(TABLE[((n >> 18) & 63) as usize] as char);
        out.push(TABLE[((n >> 12) & 63) as usize] as char);
        out.push(if chunk.len() > 1 {
            TABLE[((n >> 6) & 63) as usize] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            TABLE[(n & 63) as usize] as char
        } else {
            '='
        });
    }
    out
}
