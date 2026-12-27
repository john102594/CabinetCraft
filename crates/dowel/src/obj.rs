//! Wavefront OBJ export for visualisation (Blender, 3ds Max, SketchUp Pro, …): every part is a named
//! object grouped by project instance, its contour extruded by the thickness, hardware models carry
//! their own meshes, and the materials (colour, texture, finish) go to a `.mtl` file next to it.
//! Textures are copied to a `textures/` folder and the material mapping/finish is written to a
//! `<name>.materials.json` manifest next to the model. Units — mm (X right, Y up, Z front).

use std::fmt::Write;
use std::path::Path;

use serde_json::{Value, json};

use crate::design::{self, Furniture, Part};
use crate::scene_export::{
    MaterialInfo, Node, NodeKind, Scene, kind_key, material_infos, placed_frame, placed_part,
};

/// The files produced by an OBJ export: the model, its material library, the manifest and
/// textures to copy (path relative to the export folder, source path).
pub struct Obj {
    pub obj: String,
    pub mtl: String,
    pub manifest: String,
    pub textures: Vec<(String, String)>,
}

struct MatEntry {
    info: MaterialInfo,
    key: String,
    /// Texture file name inside `textures/` (when the source file exists).
    texture_rel: Option<String>,
}

/// Writes `path` (.obj), its materials (.mtl), manifest (.materials.json) and textures next to it.
pub fn save_scene(path: &Path, scene: &Scene) -> Result<(), String> {
    let mtl_path = path.with_extension("mtl");
    let mtl_file = mtl_path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "materials.mtl".into());
    let out = export_scene(scene, &mtl_file);
    let manifest_path = path.with_extension("materials.json");
    crate::write(path, out.obj).map_err(|e| format!("{}: {e}", path.display()))?;
    crate::write(&mtl_path, out.mtl).map_err(|e| format!("{}: {e}", mtl_path.display()))?;
    crate::write(&manifest_path, out.manifest)
        .map_err(|e| format!("{}: {e}", manifest_path.display()))?;
    let dir = path.parent().unwrap_or_else(|| Path::new("."));
    for (rel, source) in &out.textures {
        let dest = dir.join(rel);
        if let Some(parent) = dest.parent() {
            std::fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
        }
        let bytes = std::fs::read(source).map_err(|e| format!("{source}: {e}"))?;
        crate::write(&dest, bytes).map_err(|e| format!("{}: {e}", dest.display()))?;
    }
    Ok(())
}

/// Writes `path` (.obj) and its materials next to it for a flat part list (kept for callers
/// that only have parts, such as tests and legacy adapters).
pub fn save(
    path: &Path,
    parts: &[Part],
    project: Option<&design::Project>,
    title: &str,
) -> Result<(), String> {
    let scene = Scene::from_parts(project, parts, title);
    save_scene(path, &scene)
}

/// Pure OBJ/MTL/manifest export for a flat part list.
pub fn export(
    parts: &[Part],
    project: Option<&design::Project>,
    title: &str,
    mtl_file: &str,
) -> Obj {
    let scene = Scene::from_parts(project, parts, title);
    export_scene(&scene, mtl_file)
}

/// Pure OBJ/MTL/manifest export for a scene.
pub fn export_scene(scene: &Scene, mtl_file: &str) -> Obj {
    let infos = material_infos(scene);
    let mut taken: Vec<(String, String)> = Vec::new();
    let mut textures: Vec<(String, String)> = Vec::new();
    let mut texture_names: Vec<String> = Vec::new();
    let mut entries: Vec<MatEntry> = Vec::new();
    for info in infos {
        let key = unique(key(&info.name), &taken);
        taken.push((info.name.clone(), key.clone()));
        let texture_rel = info.texture.as_deref().and_then(|source| {
            if !Path::new(source).is_file() {
                return None;
            }
            let rel = if let Some((rel, _)) = textures.iter().find(|(_, s)| s == source) {
                rel.trim_start_matches("textures/").to_string()
            } else {
                let name = texture_file_name(source, &texture_names);
                texture_names.push(name.clone());
                textures.push((format!("textures/{name}"), source.to_string()));
                name
            };
            Some(rel)
        });
        entries.push(MatEntry {
            info,
            key,
            texture_rel,
        });
    }

    let mut mtl = String::from(
        "# CabinetCraft materials\n# Kd is sRGB 0..1; Ns = gloss * 9; Pr = 1 - gloss / 100; d = 1 - transparency / 100\n",
    );
    for e in &entries {
        let info = &e.info;
        let _ = write!(mtl, "\nnewmtl {}\n", e.key);
        let [r, g, b] = info.color;
        let _ = writeln!(
            mtl,
            "Kd {:.3} {:.3} {:.3}",
            f64::from(r) / 255.0,
            f64::from(g) / 255.0,
            f64::from(b) / 255.0
        );
        let _ = writeln!(mtl, "Ka 0.000 0.000 0.000");
        let _ = writeln!(mtl, "Ns {:.1}", info.gloss * 9.0);
        let _ = writeln!(mtl, "Pr {:.3}", info.roughness());
        let _ = writeln!(mtl, "d {:.3}", info.alpha());
        let _ = writeln!(
            mtl,
            "# cabinetcraft material={} gloss={} transparency={} grain={} texture_size={:.0},{:.0}",
            comment_safe(&info.name),
            info.gloss,
            info.transparency,
            if info.grain { "yes" } else { "no" },
            info.texture_size[0],
            info.texture_size[1]
        );
        if let Some(rel) = &e.texture_rel {
            let _ = writeln!(mtl, "map_Kd textures/{rel}");
        }
    }

    let hardware_key = unique("hardware".into(), &taken);
    let mut hardware_written = false;
    let mut obj = format!(
        "# CabinetCraft — {}\n# units: mm\n# coordinates: X right, Y up, Z front (same as the project)\n# vt = uv_mm / texture_size_mm (tiles via repeat wrap)\nmtllib {mtl_file}\n",
        comment_safe(&scene.name)
    );
    let mut objects: Vec<Value> = Vec::new();
    let (mut nv, mut nn) = (0usize, 0usize);
    let mut current_group = String::new();
    let need_group = |group: &str, obj: &mut String, current: &mut String| {
        if *current != group {
            let _ = writeln!(obj, "\ng {group}");
            *current = group.to_string();
        }
    };

    for node in &scene.nodes {
        let group = group_name(node);
        let is_instance = node.kind == NodeKind::Instance;
        let (origin, rotation) = if is_instance {
            (node.position, node.rotation)
        } else {
            ([0.0; 3], 0.0)
        };
        for part in &node.parts {
            let placed = if is_instance {
                placed_part(part, origin, rotation)
            } else {
                part.clone()
            };
            let mesh = crate::mesh::build(std::slice::from_ref(&placed), |_| false);
            if mesh.indices.is_empty() {
                continue;
            }
            let Some(entry) = entries.iter().find(|e| e.info.name == part.panel.material) else {
                continue;
            };
            need_group(&group, &mut obj, &mut current_group);
            let base = part_label(&part.panel.pos, &part.panel.name);
            let name = object_name(node, &base);
            let _ = write!(obj, "\no {}\nusemtl {}\n", clean(&name), entry.key);
            let tile = entry.info.texture_size;
            let mut used: Vec<u32> = mesh.indices.to_vec();
            used.sort_unstable();
            used.dedup();
            for &i in &used {
                let v = mesh.vertices[i as usize];
                let _ = writeln!(obj, "v {} {} {}", v.pos[0], v.pos[1], v.pos[2]);
            }
            for &i in &used {
                let v = mesh.vertices[i as usize];
                let _ = writeln!(
                    obj,
                    "vt {} {}",
                    f64::from(v.uv[0]) / tile[0],
                    f64::from(v.uv[1]) / tile[1]
                );
            }
            for &i in &used {
                let n = mesh.vertices[i as usize].normal;
                let _ = writeln!(obj, "vn {} {} {}", n[0], n[1], n[2]);
            }
            for tri in mesh.indices.as_chunks::<3>().0 {
                let [a, b, c] = tri.map(|i| nv + used.binary_search(&i).unwrap_or(0) + 1);
                let _ = writeln!(obj, "f {a}/{a}/{a} {b}/{b}/{b} {c}/{c}/{c}");
            }
            nv += used.len();
            nn += used.len();
            objects.push(json!({
                "object": clean(&name),
                "group": group,
                "instance": if is_instance { json!(node.id) } else { Value::Null },
                "instance_name": if is_instance { json!(node.name) } else { Value::Null },
                "part": part.key,
                "kind": kind_key(part.kind),
                "material": entry.info.name,
                "mtl": entry.key,
                "category": "part"
            }));
        }
        let mut hw_no = 0usize;
        for (f, frame) in &node.hardware {
            let Some(mesh) = hardware_mesh(f) else {
                continue;
            };
            if mesh.is_empty() {
                continue;
            }
            need_group(&group, &mut obj, &mut current_group);
            if !hardware_written {
                let _ = write!(
                    mtl,
                    "\nnewmtl {hardware_key}\nKd 0.620 0.640 0.680\nKa 0.000 0.000 0.000\nNs 50.0\nPr 0.600\nd 1.000\n"
                );
                hardware_written = true;
            }
            let world = if is_instance {
                placed_frame(*frame, origin, rotation)
            } else {
                *frame
            };
            hw_no += 1;
            let base = if f.name.trim().is_empty() {
                format!("Hardware {hw_no}")
            } else {
                format!("{} {hw_no}", f.name)
            };
            let name = object_name(node, &base);
            let _ = write!(obj, "\no {}\nusemtl {hardware_key}\n", clean(&name));
            for t in &mesh {
                let w = t.map(|q| world.apply(q.map(f64::from)));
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
                for q in w {
                    let _ = writeln!(obj, "v {} {} {}", q[0], q[1], q[2]);
                }
                let _ = writeln!(obj, "vn {} {} {}", n[0] / l, n[1] / l, n[2] / l);
                nn += 1;
                let _ = writeln!(obj, "f {}//{nn} {}//{nn} {}//{nn}", nv + 1, nv + 2, nv + 3);
                nv += 3;
            }
            objects.push(json!({
                "object": clean(&name),
                "group": group,
                "instance": if is_instance { json!(node.id) } else { Value::Null },
                "instance_name": if is_instance { json!(node.name) } else { Value::Null },
                "part": f.name,
                "material": "hardware",
                "mtl": hardware_key,
                "category": "hardware"
            }));
        }
    }

    let mut materials: Vec<Value> = entries
        .iter()
        .map(|e| {
            let info = &e.info;
            json!({
                "name": info.name,
                "mtl": e.key,
                "color": info.hex(),
                "color_linear": info.color_linear().map(round6),
                "color_source": if info.explicit_color { "material" } else { "fallback" },
                "texture": e.texture_rel.as_ref().map(|r| format!("textures/{r}")),
                "texture_size_mm": info.texture_size,
                "grain": info.grain,
                "gloss": info.gloss,
                "transparency": info.transparency,
                "roughness": info.roughness(),
                "metallic": 0.0
            })
        })
        .collect();
    if hardware_written {
        let rgb = [158u8, 163, 173];
        materials.push(json!({
            "name": "hardware",
            "mtl": hardware_key,
            "color": format!("#{:02X}{:02X}{:02X}", rgb[0], rgb[1], rgb[2]),
            "color_linear": crate::scene_export::srgb_to_linear(rgb).map(round6),
            "color_source": "synthetic",
            "texture": null,
            "texture_size_mm": crate::scene_export::DEFAULT_TILE,
            "grain": false,
            "gloss": 0.0,
            "transparency": 0.0,
            "roughness": 0.6,
            "metallic": 0.0
        }));
    }
    let instances: Vec<Value> = scene
        .nodes
        .iter()
        .filter(|n| n.kind == NodeKind::Instance)
        .map(|n| {
            json!({
                "id": n.id,
                "name": n.name,
                "group": group_name(n),
                "position": n.position,
                "rotation": n.rotation,
                "visible": n.visible
            })
        })
        .collect();
    let manifest = serde_json::to_string_pretty(&json!({
        "format": "cabinetcraft-scene-manifest/1",
        "scene": scene.name,
        "units": "mm",
        "coordinate_system": "X right, Y up, Z front; same as the project",
        "uv": "vt = uv_mm / texture_size_mm (repeat wrap)",
        "mtl_file": mtl_file,
        "finish_mapping": {
            "Kd": "Material.color as sRGB 0..1; role fallback when color is unset",
            "Ns": "gloss * 9 (0..900)",
            "Pr": "1 - gloss / 100 (roughness)",
            "d": "1 - transparency / 100",
            "map_Kd": "relative path under textures/ (folder can be moved)"
        },
        "materials": materials,
        "instances": instances,
        "objects": objects
    }))
    .unwrap_or_default();

    Obj {
        obj,
        mtl,
        manifest,
        textures,
    }
}

fn round6(v: f64) -> f64 {
    (v * 1e6).round() / 1e6
}

/// Group name of a node in the OBJ (one `g` per node with emitted objects).
pub fn group_name(node: &Node) -> String {
    match node.kind {
        NodeKind::Instance => format!("instance_{}_{}", node.id, slug(&node.name)),
        NodeKind::Room => "room".into(),
        NodeKind::Part => "parts".into(),
    }
}

fn slug(s: &str) -> String {
    let out: String = s
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' {
                c
            } else {
                '_'
            }
        })
        .collect();
    let trimmed = out.trim_matches('_').to_string();
    if trimmed.is_empty() {
        "node".into()
    } else {
        trimmed
    }
}

fn object_name(node: &Node, base: &str) -> String {
    let base = clean(base);
    match node.kind {
        NodeKind::Instance => format!("{}: {}", clean(&node.name), base),
        NodeKind::Part | NodeKind::Room => base,
    }
}

fn part_label(pos: &str, name: &str) -> String {
    format!("{} {}", pos, name).trim().to_string()
}

fn clean(s: &str) -> String {
    s.replace(['\r', '\n', '\t'], " ").trim().to_string()
}

fn comment_safe(s: &str) -> String {
    clean(s).replace('\r', " ")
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

/// `k`, or `k_2`, `k_3`… if another material already has it ("A B" and "A_B" both become "A_B").
fn unique(k: String, taken: &[(String, String)]) -> String {
    let used = |c: &str| taken.iter().any(|(_, t)| t == c);
    if !used(&k) {
        return k;
    }
    (2..)
        .map(|i| format!("{k}_{i}"))
        .find(|c| !used(c))
        .unwrap_or(k)
}

/// Material name usable in OBJ/MTL (a single word, no control characters).
fn key(name: &str) -> String {
    let k: String = name
        .chars()
        .map(|c| {
            if c.is_whitespace() || c.is_control() {
                '_'
            } else {
                c
            }
        })
        .collect();
    if k.is_empty() { "material".into() } else { k }
}

fn texture_file_name(path: &str, used: &[String]) -> String {
    let raw = Path::new(path)
        .file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "texture".into());
    let safe: String = raw
        .chars()
        .map(|c| {
            if c.is_whitespace() || c.is_control() {
                '_'
            } else {
                c
            }
        })
        .collect();
    let safe = if safe.is_empty() {
        "texture".into()
    } else {
        safe
    };
    if !used.contains(&safe) {
        return safe;
    }
    let (stem, ext) = match safe.rsplit_once('.') {
        Some((s, e)) if !s.is_empty() => (s.to_string(), format!(".{e}")),
        _ => (safe.clone(), String::new()),
    };
    (2..)
        .map(|i| format!("{stem}_{i}{ext}"))
        .find(|n| !used.contains(n))
        .unwrap_or(safe)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::design::{Project, Session};
    use serde_json::json;

    /// Every part is a named object with its triangles; vertex indices stay in range; materials go to the .mtl.
    #[test]
    fn cabinet_exports_to_obj() {
        let mut s = Session::new(Project::new("Obj"));
        s.execute(
            "material.add",
            &json!({"name": "Chipboard 16", "thickness": 16}),
        )
        .unwrap();
        s.execute("cabinet.add", &json!({"width": 600, "height": 720, "depth": 500, "material": "Chipboard 16", "doors": 1})).unwrap();
        let parts = design::build(&s.project).unwrap();
        let out = export(&parts, Some(&s.project), "Obj", "obj.mtl");
        assert_eq!(
            out.obj.lines().filter(|l| l.starts_with("o ")).count(),
            parts.len()
        );
        assert!(out.obj.contains("mtllib obj.mtl") && out.obj.contains("usemtl Chipboard_16"));
        assert!(out.mtl.contains("newmtl Chipboard_16"));
        let vertices = out.obj.lines().filter(|l| l.starts_with("v ")).count();
        for f in out.obj.lines().filter(|l| l.starts_with("f ")) {
            for i in f
                .split_whitespace()
                .skip(1)
                .map(|c| c.split('/').next().unwrap().parse::<usize>().unwrap())
            {
                assert!(i >= 1 && i <= vertices, "{f}");
            }
        }
        // Normals and texture coordinates: one per vertex for parts, every index in range.
        let normals = out.obj.lines().filter(|l| l.starts_with("vn ")).count();
        assert_eq!(normals, vertices);
        assert_eq!(
            unique("A_B".into(), &[("A B".into(), "A_B".into())]),
            "A_B_2"
        );
        // A box part: 2 faces × 2 triangles + 4 edge faces × 2 triangles = 12.
        let side = out
            .obj
            .split("\no ")
            .find(|o| o.contains("Left side"))
            .unwrap();
        assert_eq!(side.lines().filter(|l| l.starts_with("f ")).count(), 12);
    }
}
