//! Global libraries of board materials and edge bandings — Polyboard's "Bibliotecas".
//!
//! They live on this machine (`materials.json` and `edges.json` in the config directory), like the manufacturing
//! methods; every project keeps the copies it uses, so a `.dcraft` still opens the same anywhere.
//!
//! Commands (see `design::COMMANDS`): `material.library`, `material.library_add`, `material.library_set`,
//! `material.library_remove`, `material.use`, `material.push`, `material.status` and the `edge.*` twins.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::{EdgeMaterial, Material};

/// Config directory: `CABINETCRAFT_CONFIG_DIR` (or the old `DOWEL_CONFIG_DIR`) when set, otherwise the user's one.
pub fn config_dir() -> Option<PathBuf> {
    if let Some(dir) = crate::config::env_dir() {
        return Some(dir);
    }
    // Unit tests keep their library in a scratch folder, never in the one of the person running them.
    if cfg!(test) {
        return Some(
            std::env::temp_dir().join(format!("cabinetcraft-test-{}", std::process::id())),
        );
    }
    crate::config::dir()
}

/// The board-material library file.
pub fn materials_path() -> Option<PathBuf> {
    config_dir().map(|d| d.join("materials.json"))
}

/// The edge-banding library file.
pub fn edges_path() -> Option<PathBuf> {
    config_dir().map(|d| d.join("edges.json"))
}

#[derive(Serialize, Deserialize, Default)]
struct MaterialFile {
    #[serde(default)]
    materials: Vec<Material>,
}

#[derive(Serialize, Deserialize, Default)]
struct EdgeFile {
    #[serde(default)]
    edges: Vec<EdgeMaterial>,
}

/// The board materials in `dir`; a missing or unreadable file is an empty library, not an error.
pub fn load_materials_from(dir: &Path) -> Vec<Material> {
    let Ok(text) = std::fs::read_to_string(dir.join("materials.json")) else {
        return Vec::new();
    };
    serde_json::from_str::<MaterialFile>(&text)
        .map(|f| f.materials)
        .unwrap_or_default()
}

/// The edge bandings in `dir`; a missing or unreadable file is an empty library, not an error.
pub fn load_edges_from(dir: &Path) -> Vec<EdgeMaterial> {
    let Ok(text) = std::fs::read_to_string(dir.join("edges.json")) else {
        return Vec::new();
    };
    serde_json::from_str::<EdgeFile>(&text)
        .map(|f| f.edges)
        .unwrap_or_default()
}

pub fn load_materials() -> Vec<Material> {
    config_dir().map_or_else(Vec::new, |d| load_materials_from(&d))
}

pub fn load_edges() -> Vec<EdgeMaterial> {
    config_dir().map_or_else(Vec::new, |d| load_edges_from(&d))
}

pub fn save_materials_to(dir: &Path, materials: &[Material]) -> Result<(), String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let text = serde_json::to_string_pretty(&MaterialFile {
        materials: materials.to_vec(),
    })
    .map_err(|e| e.to_string())?;
    let path = dir.join("materials.json");
    crate::write(&path, text).map_err(|e| format!("{}: {e}", path.display()))
}

pub fn save_edges_to(dir: &Path, edges: &[EdgeMaterial]) -> Result<(), String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let text = serde_json::to_string_pretty(&EdgeFile {
        edges: edges.to_vec(),
    })
    .map_err(|e| e.to_string())?;
    let path = dir.join("edges.json");
    crate::write(&path, text).map_err(|e| format!("{}: {e}", path.display()))
}

pub fn save_materials(materials: &[Material]) -> Result<(), String> {
    let dir = config_dir().ok_or("no config directory to save the material library")?;
    save_materials_to(&dir, materials)
}

pub fn save_edges(edges: &[EdgeMaterial]) -> Result<(), String> {
    let dir = config_dir().ok_or("no config directory to save the edge-banding library")?;
    save_edges_to(&dir, edges)
}

/// Add or replace a board material in the library.
pub fn upsert_material(material: Material) -> Result<Vec<Material>, String> {
    let mut list = load_materials();
    match list.iter_mut().find(|m| m.name == material.name) {
        Some(slot) => *slot = material,
        None => list.push(material),
    }
    save_materials(&list)?;
    Ok(list)
}

/// Add or replace an edge banding in the library.
pub fn upsert_edge(edge: EdgeMaterial) -> Result<Vec<EdgeMaterial>, String> {
    let mut list = load_edges();
    match list.iter_mut().find(|e| e.name == edge.name) {
        Some(slot) => *slot = edge,
        None => list.push(edge),
    }
    save_edges(&list)?;
    Ok(list)
}

pub fn remove_material(name: &str) -> Result<Vec<Material>, String> {
    let mut list = load_materials();
    list.retain(|m| m.name != name);
    save_materials(&list)?;
    Ok(list)
}

pub fn remove_edge(name: &str) -> Result<Vec<EdgeMaterial>, String> {
    let mut list = load_edges();
    list.retain(|e| e.name != name);
    save_edges(&list)?;
    Ok(list)
}

/// Every library in one read-only call: board materials, edge bandings, hardware, methods, mount
/// types and furniture templates. `catalog` uses it so an agent can read them all at once.
pub fn all() -> Value {
    let templates = super::templates::list();
    json!({
        "materials": load_materials(),
        "edges": load_edges(),
        "hardware": super::hardware_catalog::load(),
        "methods": super::methods::load(),
        "mounts": super::mount::list(),
        "templates": templates.get("templates").cloned().unwrap_or_else(|| json!([])),
    })
}

/// The project copy differs from the library entry of the same name (the library has it).
pub fn material_outdated(project: &Material, library: &[Material]) -> bool {
    library
        .iter()
        .find(|m| m.name == project.name)
        .is_some_and(|m| m != project)
}

/// The project copy differs from the library entry of the same name (the library has it).
pub fn edge_outdated(project: &EdgeMaterial, library: &[EdgeMaterial]) -> bool {
    library
        .iter()
        .find(|e| e.name == project.name)
        .is_some_and(|e| e != project)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dir() -> PathBuf {
        let dir = std::env::temp_dir().join(format!("dowel-catalog-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    fn board(name: &str, thickness: f64) -> Material {
        Material {
            name: name.into(),
            article: String::new(),
            thickness,
            sheet: (2800.0, 2070.0),
            coef: 1.2,
            trim: None,
            kerf: None,
            texture: None,
            texture_size: None,
            price: 0.0,
            price_per_sheet: false,
            weight: 0.0,
            description: String::new(),
            grain: false,
            color: None,
            transparency: 0.0,
            gloss: 0.0,
        }
    }

    fn band(name: &str, thickness: f64) -> EdgeMaterial {
        EdgeMaterial {
            name: name.into(),
            article: String::new(),
            thickness,
            width: 19.0,
            price: 0.0,
            description: String::new(),
            texture: None,
            color: None,
            transparency: 0.0,
            gloss: 0.0,
            deduct: None,
        }
    }

    #[test]
    fn library_round_trip() {
        let dir = dir();
        save_materials_to(&dir, &[board("Blanco 18", 18.0)]).unwrap();
        save_edges_to(&dir, &[band("PVC 2", 2.0)]).unwrap();
        assert_eq!(load_materials_from(&dir), vec![board("Blanco 18", 18.0)]);
        assert_eq!(load_edges_from(&dir), vec![band("PVC 2", 2.0)]);
        // A missing folder is an empty library, not an error.
        assert!(load_materials_from(&dir.join("missing")).is_empty());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn new_fields_survive_the_project_file() {
        let mut m = board("Roble 19", 19.0);
        m.description = "oak veneer, matt".into();
        m.grain = true;
        m.color = Some([200, 170, 120]);
        m.transparency = 15.0;
        m.gloss = 30.0;
        let json = serde_json::to_string(&m).unwrap();
        assert_eq!(serde_json::from_str::<Material>(&json).unwrap(), m);
    }
}
