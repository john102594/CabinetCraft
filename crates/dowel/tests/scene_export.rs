//! Interchange exports: faithful material colours/finish, instance grouping, GLB scene.

use std::path::{Path, PathBuf};

use cabinetcraft_core::assembly::Assembly;
use cabinetcraft_core::design::{self, Project, Session};
use cabinetcraft_core::gltf;
use cabinetcraft_core::obj;
use cabinetcraft_core::scene_export::Scene;
use serde_json::{Value, json};

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "cabinetcraft-scene-export-{name}-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn material(name: &str, color: Option<[u8; 3]>, extra: Value) -> Value {
    let mut m = json!({
        "name": name,
        "thickness": 18.0,
        "sheet": [2800.0, 2070.0],
        "coef": 1.2
    });
    if let Some(color) = color {
        m["color"] = json!(color);
    }
    for (k, v) in extra.as_object().unwrap() {
        m[k] = v.clone();
    }
    m
}

fn colored_project() -> Project {
    let mut s = Session::new(Project::new("Cocina"));
    s.execute(
        "material.add",
        &material("Blanco 18 mm", Some([242, 242, 240]), json!({})),
    )
    .unwrap();
    s.execute(
        "material.add",
        &material("Taupe 18 mm", Some([150, 138, 124]), json!({})),
    )
    .unwrap();
    s.execute(
        "cabinet.add",
        &json!({
            "width": 600, "height": 720, "depth": 560,
            "material": "Blanco 18 mm",
            "door_material": "Taupe 18 mm",
            "doors": 1
        }),
    )
    .unwrap();
    s.project
}

fn textured_project(texture: &Path) -> Project {
    let mut s = Session::new(Project::new("Panel"));
    s.execute(
        "material.add",
        &material(
            "Roble",
            Some([180, 140, 90]),
            json!({
                "texture": texture.display().to_string(),
                "texture_size": [600.0, 800.0],
                "gloss": 37.0,
                "transparency": 20.0,
                "grain": true
            }),
        ),
    )
    .unwrap();
    s.execute(
        "panel.add",
        &json!({
            "material": "Roble",
            "plane": "front",
            "size": [600.0, 400.0],
            "position": [0.0, 0.0, 0.0]
        }),
    )
    .unwrap();
    s.project
}

fn parse_hex(s: &str) -> [u8; 3] {
    let s = s.trim_start_matches('#');
    assert_eq!(s.len(), 6, "{s}");
    [
        u8::from_str_radix(&s[0..2], 16).unwrap(),
        u8::from_str_radix(&s[2..4], 16).unwrap(),
        u8::from_str_radix(&s[4..6], 16).unwrap(),
    ]
}

fn linear(channel: u8) -> f64 {
    let s = channel as f64 / 255.0;
    if s <= 0.04045 {
        s / 12.92
    } else {
        ((s + 0.055) / 1.055).powf(2.4)
    }
}

#[test]
fn obj_mtl_uses_material_colors_not_role_colors() {
    let project = colored_project();
    let parts = design::build(&project).unwrap();
    let out = obj::export(&parts, Some(&project), "Cocina", "cocina.mtl");
    // Blanco 18 mm = #F2F2F0, Taupe 18 mm = #968A7C (not the viewport beige/blue roles).
    assert!(out.mtl.contains("newmtl Blanco_18_mm"), "{}", out.mtl);
    assert!(out.mtl.contains("newmtl Taupe_18_mm"), "{}", out.mtl);
    assert!(out.mtl.contains("Kd 0.949 0.949 0.941"), "{}", out.mtl);
    assert!(out.mtl.contains("Kd 0.588 0.541 0.486"), "{}", out.mtl);
    let manifest: Value = serde_json::from_str(&out.manifest).unwrap();
    let materials = manifest["materials"].as_array().unwrap();
    let blanco = materials
        .iter()
        .find(|m| m["name"] == "Blanco 18 mm")
        .unwrap();
    let taupe = materials
        .iter()
        .find(|m| m["name"] == "Taupe 18 mm")
        .unwrap();
    assert_eq!(
        parse_hex(blanco["color"].as_str().unwrap()),
        [242, 242, 240]
    );
    assert_eq!(parse_hex(taupe["color"].as_str().unwrap()), [150, 138, 124]);
    assert_eq!(blanco["color_source"], "material");
}

#[test]
fn textured_material_copies_texture_and_manifest_survives_moving_the_folder() {
    let dir = scratch("texture");
    let texture = dir.join("oak.png");
    std::fs::write(&texture, b"fake png bytes").unwrap();
    let project = textured_project(&texture);
    let parts = design::build(&project).unwrap();
    let out_dir = dir.join("export");
    std::fs::create_dir_all(&out_dir).unwrap();
    let obj_path = out_dir.join("panel.obj");
    let scene = Scene::from_parts(Some(&project), &parts, "Panel");
    obj::save_scene(&obj_path, &scene).unwrap();

    let mtl = std::fs::read_to_string(out_dir.join("panel.mtl")).unwrap();
    assert!(mtl.contains("map_Kd textures/oak.png"), "{mtl}");
    assert!(mtl.contains("Ns 333.0"), "{mtl}");
    assert!(mtl.contains("Pr 0.630"), "{mtl}");
    assert!(mtl.contains("d 0.800"), "{mtl}");
    assert!(
        !mtl.contains(&dir.display().to_string()),
        "no absolute texture path"
    );
    assert_eq!(
        std::fs::read(out_dir.join("textures/oak.png")).unwrap(),
        b"fake png bytes"
    );
    let manifest: Value = serde_json::from_str(
        &std::fs::read_to_string(out_dir.join("panel.materials.json")).unwrap(),
    )
    .unwrap();
    let m = &manifest["materials"][0];
    assert_eq!(m["texture"], "textures/oak.png");
    assert_eq!(m["texture_size_mm"], json!([600.0, 800.0]));
    assert_eq!(m["grain"], true);
    assert_eq!(m["gloss"], 37.0);
    assert_eq!(m["transparency"], 20.0);
    assert_eq!(m["roughness"], 0.63);

    // UV tiling: the 600 × 400 panel with 600 × 800 tile maps to 1 × 0.5.
    let obj = std::fs::read_to_string(&obj_path).unwrap();
    let mut max = (f64::MIN, f64::MIN);
    for line in obj.lines().filter(|l| l.starts_with("vt ")) {
        let mut p = line.split_whitespace().skip(1);
        let x: f64 = p.next().unwrap().parse().unwrap();
        let y: f64 = p.next().unwrap().parse().unwrap();
        max = (max.0.max(x), max.1.max(y));
    }
    assert!((max.0 - 1.0).abs() < 1e-6, "vt x max {max:?}");
    assert!((max.1 - 0.5).abs() < 1e-6, "vt y max {max:?}");

    // Move the whole export folder: the MTL reference still resolves inside it.
    let moved = dir.join("moved");
    std::fs::rename(&out_dir, &moved).unwrap();
    assert!(!out_dir.exists());
    let mtl = std::fs::read_to_string(moved.join("panel.mtl")).unwrap();
    let rel = mtl.lines().find_map(|l| l.strip_prefix("map_Kd ")).unwrap();
    assert!(moved.join(rel).is_file(), "missing {rel} after moving");
    let moved_manifest: Value =
        serde_json::from_str(&std::fs::read_to_string(moved.join("panel.materials.json")).unwrap())
            .unwrap();
    let rel = moved_manifest["materials"][0]["texture"].as_str().unwrap();
    assert!(moved.join(rel).is_file());
    let _ = std::fs::remove_dir_all(&dir);
}

fn multi_instance() -> (PathBuf, Assembly, Project) {
    let dir = scratch("multi");
    let project = colored_project();
    let path = dir.join("base.cabprt");
    cabinetcraft_core::write(&path, project.save()).unwrap();
    let mut assembly = Assembly::new("Kitchen", "John");
    assembly
        .add(&path, Some("Left"), [0.0, 0.0, 0.0], 0.0)
        .unwrap();
    assembly
        .add(&path, Some("Right"), [1000.0, 300.0, 500.0], 90.0)
        .unwrap();
    (dir, assembly, project)
}

fn parse_glb(bytes: &[u8]) -> (Value, Vec<u8>) {
    assert_eq!(&bytes[0..4], b"glTF");
    assert_eq!(u32::from_le_bytes(bytes[4..8].try_into().unwrap()), 2);
    assert_eq!(
        u32::from_le_bytes(bytes[8..12].try_into().unwrap()) as usize,
        bytes.len()
    );
    let json_len = u32::from_le_bytes(bytes[12..16].try_into().unwrap()) as usize;
    assert_eq!(
        u32::from_le_bytes(bytes[16..20].try_into().unwrap()),
        0x4E4F534A
    );
    assert_eq!(json_len % 4, 0);
    let json: Value = serde_json::from_slice(&bytes[20..20 + json_len]).unwrap();
    let bin_start = 20 + json_len;
    let bin_len = u32::from_le_bytes(bytes[bin_start..bin_start + 4].try_into().unwrap()) as usize;
    assert_eq!(
        u32::from_le_bytes(bytes[bin_start + 4..bin_start + 8].try_into().unwrap()),
        0x004E4942
    );
    let bin = bytes[bin_start + 8..bin_start + 8 + bin_len].to_vec();
    (json, bin)
}

#[test]
fn multi_instance_obj_keeps_groups_and_manifest_identity() {
    let (dir, assembly, _project) = multi_instance();
    let scene = Scene::from_assembly(&assembly).unwrap();
    let out = obj::export_scene(&scene, "kitchen.mtl");
    let manifest: Value = serde_json::from_str(&out.manifest).unwrap();
    let instances = manifest["instances"].as_array().unwrap();
    assert_eq!(instances.len(), 2);
    assert_eq!(instances[0]["name"], "Left");
    assert_eq!(instances[1]["name"], "Right");
    assert_eq!(instances[1]["position"], json!([1000.0, 300.0, 500.0]));
    assert_eq!(instances[1]["rotation"], 90.0);
    let groups: Vec<&str> = out
        .obj
        .lines()
        .filter_map(|l| l.strip_prefix("g "))
        .collect();
    assert_eq!(groups.len(), 2, "{:?}", groups);
    assert!(
        groups
            .iter()
            .any(|g| g.contains("instance_") && g.contains("Left"))
    );
    assert!(
        groups
            .iter()
            .any(|g| g.contains("instance_") && g.contains("Right"))
    );
    let objects = manifest["objects"].as_array().unwrap();
    let right: Vec<&Value> = objects
        .iter()
        .filter(|o| o["instance_name"] == "Right")
        .collect();
    assert!(!right.is_empty());
    assert!(
        right
            .iter()
            .all(|o| o["object"].as_str().unwrap().starts_with("Right:"))
    );
    // World placement applied: transformed vertices differ between instances.
    let mut seen_positions = std::collections::BTreeSet::new();
    for node in &scene.nodes {
        if node.kind == cabinetcraft_core::scene_export::NodeKind::Instance {
            let placed = cabinetcraft_core::scene_export::placed_part(
                &node.parts[0],
                node.position,
                node.rotation,
            );
            seen_positions.insert(format!("{:?}", placed.origin));
        }
    }
    assert_eq!(seen_positions.len(), 2);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn glb_keeps_component_materials_textures_and_uvs() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/appliances");
    let source = dir.join("refrigerator.glb");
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
            frame: cabinetcraft_core::geom::Frame::IDENTITY,
            holes: Vec::new(),
            lo: [-300.0, 0.0, -351.0],
            hi: [300.0, 1500.0, 351.0],
        }));
    let scene = Scene::from_parts(Some(&project), &[], "Appliance");
    let (json, bin) = gltf::build(&scene).unwrap();
    assert!(!bin.is_empty());
    let mats = json["materials"].as_array().unwrap();
    let body = mats
        .iter()
        .find(|m| m["name"].as_str() == Some("refrigerator_body_pbr"))
        .unwrap_or_else(|| panic!("component material missing: {mats:?}"));
    assert!(
        body["pbrMetallicRoughness"]["baseColorTexture"]
            .get("index")
            .is_some(),
        "base colour texture missing: {body}"
    );
    assert!(
        body["pbrMetallicRoughness"]["metallicRoughnessTexture"]
            .get("index")
            .is_some(),
        "metallic/roughness texture missing: {body}"
    );
    let images = json["images"].as_array().unwrap();
    assert!(
        images
            .iter()
            .any(|image| image["mimeType"].as_str() == Some("image/jpeg")),
        "embedded component images missing: {images:?}"
    );
    let meshes = json["meshes"].as_array().unwrap();
    assert!(
        meshes.iter().any(|mesh| mesh["primitives"]
            .as_array()
            .unwrap()
            .iter()
            .any(|prim| prim["attributes"]["TEXCOORD_0"].is_number())),
        "component primitives must keep texture coordinates"
    );
    assert!(mats.len() >= 3, "component materials: {mats:?}");
}

#[test]
fn glb_contains_every_part_and_material_with_pbr_values() {
    let dir = scratch("glb");
    let texture = dir.join("oak.png");
    std::fs::write(&texture, b"fake png bytes").unwrap();
    let project = textured_project(&texture);
    let parts = design::build(&project).unwrap();
    let scene = Scene::from_parts(Some(&project), &parts, "Panel");
    let (json, bin) = gltf::build(&scene).unwrap();
    assert_eq!(json["asset"]["version"], "2.0");
    assert_eq!(json["nodes"].as_array().unwrap().len(), 1);
    assert_eq!(
        json["nodes"][0]["extras"]["cabinetcraft"]["part_key"],
        parts[0].key
    );
    assert_eq!(json["meshes"].as_array().unwrap().len(), 1);
    let mat = &json["materials"][0];
    assert_eq!(mat["name"], "Roble");
    let pbr = &mat["pbrMetallicRoughness"];
    let color = &pbr["baseColorFactor"];
    for (i, channel) in [180u8, 140, 90].into_iter().enumerate() {
        assert!((color[i].as_f64().unwrap() - linear(channel)).abs() < 1e-5);
    }
    assert!((color[3].as_f64().unwrap() - 0.8).abs() < 1e-6);
    assert!((pbr["roughnessFactor"].as_f64().unwrap() - 0.63).abs() < 1e-6);
    assert_eq!(pbr["metallicFactor"], 0.0);
    assert!(pbr["baseColorTexture"].is_object());
    assert_eq!(json["textures"][0]["sampler"], 0);
    assert_eq!(json["samplers"][0]["wrapS"], 10497);
    assert_eq!(json["samplers"][0]["wrapT"], 10497);
    assert_eq!(json["images"][0]["mimeType"], "image/png");
    assert_eq!(mat["alphaMode"], "BLEND");
    assert_eq!(
        mat["extensions"]["KHR_materials_transmission"]["transmissionFactor"],
        0.2
    );
    assert_eq!(mat["extras"]["cabinetcraft"]["grain"], true);
    assert_eq!(
        mat["extras"]["cabinetcraft"]["texture_size_mm"],
        json!([600.0, 800.0])
    );
    assert_eq!(
        json["extensionsUsed"],
        json!(["KHR_materials_transmission"])
    );
    assert!(mat["extras"]["cabinetcraft"]["color"].as_str().unwrap() == "#B48C5A");

    // TEXCOORD_0 carries uv_mm / texture_size (600 × 800): max = (1.0, 0.5).
    let prim = &json["meshes"][0]["primitives"][0];
    let uv_acc = prim["attributes"]["TEXCOORD_0"].as_u64().unwrap() as usize;
    let acc = &json["accessors"][uv_acc];
    let view = &json["bufferViews"][acc["bufferView"].as_u64().unwrap() as usize];
    let offset = view["byteOffset"].as_u64().unwrap() as usize;
    let count = acc["count"].as_u64().unwrap() as usize;
    let mut max = (f32::MIN, f32::MIN);
    for k in 0..count {
        let at = offset + k * 8;
        let u = f32::from_le_bytes(bin[at..at + 4].try_into().unwrap());
        let v = f32::from_le_bytes(bin[at + 4..at + 8].try_into().unwrap());
        max = (max.0.max(u), max.1.max(v));
    }
    assert!((max.0 - 1.0).abs() < 1e-5, "u max {max:?}");
    assert!((max.1 - 0.5).abs() < 1e-5, "v max {max:?}");

    // GLB container: header, JSON chunk, BIN chunk and readable buffer length.
    let glb_path = dir.join("panel.glb");
    gltf::save_glb(&glb_path, &scene).unwrap();
    let bytes = std::fs::read(&glb_path).unwrap();
    let (parsed, parsed_bin) = parse_glb(&bytes);
    assert_eq!(parsed["asset"]["version"], "2.0");
    assert_eq!(
        parsed["buffers"][0]["byteLength"].as_u64().unwrap() as usize,
        parsed_bin.len()
    );
    assert_eq!(parsed["meshes"].as_array().unwrap().len(), 1);
    assert!(parsed["images"][0]["bufferView"].is_number());

    // Self-contained JSON glTF embeds its buffer as a data URI.
    let gltf_path = dir.join("panel.gltf");
    gltf::save(&gltf_path, &scene).unwrap();
    let text = std::fs::read_to_string(&gltf_path).unwrap();
    let parsed: Value = serde_json::from_str(&text).unwrap();
    assert!(
        parsed["buffers"][0]["uri"]
            .as_str()
            .unwrap()
            .starts_with("data:application/octet-stream;base64,")
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn gltf_preserves_instance_hierarchy_placement_and_all_parts_materials() {
    let (dir, assembly, _project) = multi_instance();
    let scene = Scene::from_assembly(&assembly).unwrap();
    let (json, bin) = gltf::build(&scene).unwrap();
    let roots = json["scenes"][0]["nodes"].as_array().unwrap();
    assert_eq!(roots.len(), 2);
    let nodes = json["nodes"].as_array().unwrap();
    let left = &nodes[roots[0].as_u64().unwrap() as usize];
    let right = &nodes[roots[1].as_u64().unwrap() as usize];
    assert_eq!(left["name"], "Left");
    assert_eq!(left["translation"], json!([0.0, 0.0, 0.0]));
    assert_eq!(left["rotation"], json!([0.0, 0.0, 0.0, 1.0]));
    assert_eq!(right["name"], "Right");
    assert_eq!(right["translation"], json!([1.0, 0.3, 0.5]), "metres");
    let q = &right["rotation"];
    assert!((q[1].as_f64().unwrap() - std::f64::consts::FRAC_1_SQRT_2).abs() < 1e-4);
    assert!((q[3].as_f64().unwrap() - std::f64::consts::FRAC_1_SQRT_2).abs() < 1e-4);
    assert_eq!(right["extras"]["cabinetcraft"]["instance_id"], 2);
    for node in [left, right] {
        let children = node["children"].as_array().unwrap();
        assert!(!children.is_empty());
        for child in children {
            let child = &nodes[child.as_u64().unwrap() as usize];
            assert!(child["mesh"].is_number());
            assert_eq!(child["extras"]["cabinetcraft"]["kind"], "part");
        }
    }
    // Every built part of both instances has a node with a mesh.
    let expected_parts = scene.nodes.iter().map(|n| n.parts.len()).sum::<usize>();
    let node_parts = nodes.iter().filter(|n| n.get("mesh").is_some()).count();
    assert_eq!(node_parts, expected_parts);
    let mats = json["materials"].as_array().unwrap();
    let names: Vec<&str> = mats.iter().filter_map(|m| m["name"].as_str()).collect();
    assert!(names.contains(&"Blanco 18 mm"));
    assert!(names.contains(&"Taupe 18 mm"));
    let blanc = mats.iter().find(|m| m["name"] == "Blanco 18 mm").unwrap();
    let lin = linear(242);
    let factor = blanc["pbrMetallicRoughness"]["baseColorFactor"][0]
        .as_f64()
        .unwrap();
    assert!((factor - lin).abs() < 1e-5);
    assert!(!bin.is_empty());
    let _ = std::fs::remove_dir_all(&dir);
}
