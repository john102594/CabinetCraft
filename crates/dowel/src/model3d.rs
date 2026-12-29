//! Readers for 3D component models: glTF 2.0 (GLB or JSON), and Wavefront OBJ.
//! Coordinates are converted to CabinetCraft millimetres, Y up; the bounding box is computed here.

use std::path::Path;

use serde_json::Value;

/// A loaded mesh model in project millimetres.
#[derive(Clone, Debug, Default)]
pub struct Model {
    pub name: String,
    pub triangles: Vec<crate::panel::Tri>,
    pub lo: [f64; 3],
    pub hi: [f64; 3],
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
    let mut triangles = Vec::new();
    if let Some(nodes) = nodes {
        for root in roots {
            walk_node(doc, nodes, &buffers, root, &identity(), &mut triangles)?;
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
        ..Default::default()
    })
}

fn walk_node(
    doc: &Value,
    nodes: &[Value],
    buffers: &[Vec<u8>],
    index: usize,
    parent: &Mat4,
    out: &mut Vec<crate::panel::Tri>,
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
                let Some(pos_acc) = prim
                    .get("attributes")
                    .and_then(|a| a.get("POSITION"))
                    .and_then(Value::as_u64)
                else {
                    continue;
                };
                let positions = accessor(doc, buffers, pos_acc as usize)?;
                let indices: Vec<usize> = match prim.get("indices").and_then(Value::as_u64) {
                    Some(idx) => accessor(doc, buffers, idx as usize)?
                        .into_iter()
                        .map(|v| v[0] as usize)
                        .collect(),
                    None => (0..positions.len()).collect(),
                };
                let points: Vec<[f64; 3]> = positions
                    .iter()
                    .map(|p| {
                        // glTF is authored in metres; CabinetCraft uses millimetres.
                        let w = apply(&world, [p[0], p[1], p[2]]);
                        [w[0] * 1000.0, w[1] * 1000.0, w[2] * 1000.0]
                    })
                    .collect();
                for tri in indices.as_chunks::<3>().0 {
                    let (a, b, c) = (tri[0], tri[1], tri[2]);
                    if a == b || b == c || a == c {
                        continue;
                    }
                    if let (Some(&pa), Some(&pb), Some(&pc)) =
                        (points.get(a), points.get(b), points.get(c))
                    {
                        out.push([
                            [pa[0] as f32, pa[1] as f32, pa[2] as f32],
                            [pb[0] as f32, pb[1] as f32, pb[2] as f32],
                            [pc[0] as f32, pc[1] as f32, pc[2] as f32],
                        ]);
                    }
                }
            }
        }
    }
    if let Some(children) = node.get("children").and_then(Value::as_array) {
        for child in children.iter().filter_map(Value::as_u64) {
            walk_node(doc, nodes, buffers, child as usize, &world, out)?;
        }
    }
    Ok(())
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
    let mut vertices: Vec<[f64; 3]> = Vec::new();
    let mut triangles = Vec::new();
    for line in text.lines() {
        let mut it = line.split_whitespace();
        match it.next() {
            Some("v") => {
                let nums: Vec<f64> = it.filter_map(|s| s.parse().ok()).collect();
                if nums.len() >= 3 {
                    vertices.push([nums[0], nums[1], nums[2]]);
                }
            }
            Some("f") => {
                let face: Vec<usize> = it
                    .filter_map(|tok| tok.split('/').next())
                    .filter_map(|s| s.parse::<isize>().ok())
                    .filter_map(|i| {
                        if i > 0 {
                            Some((i - 1) as usize)
                        } else if i < 0 {
                            vertices.len().checked_sub((-i) as usize)
                        } else {
                            None
                        }
                    })
                    .collect();
                for k in 1..face.len().saturating_sub(1) {
                    let (a, b, c) = (face[0], face[k], face[k + 1]);
                    if let (Some(&pa), Some(&pb), Some(&pc)) =
                        (vertices.get(a), vertices.get(b), vertices.get(c))
                    {
                        triangles.push([
                            [pa[0] as f32, pa[1] as f32, pa[2] as f32],
                            [pb[0] as f32, pb[1] as f32, pb[2] as f32],
                            [pc[0] as f32, pc[1] as f32, pc[2] as f32],
                        ]);
                    }
                }
            }
            _ => {}
        }
    }
    finish(Model {
        name: model_name(path),
        triangles,
        ..Default::default()
    })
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
