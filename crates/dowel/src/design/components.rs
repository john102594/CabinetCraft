//! Global library of 3D components (appliances and other furniture models): importer, metadata and
//! local copies of the model files under the config directory.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// A reusable 3D component; its model file lives in the library folder next to components.json.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct Component {
    pub name: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub category: String,
    /// Relative file name inside the components folder (or an absolute path for legacy entries).
    pub file: String,
    /// Model bounding box in project axes, millimetres (glTF metres converted on import).
    pub lo: [f64; 3],
    pub hi: [f64; 3],
    #[serde(skip_serializing_if = "String::is_empty")]
    pub note: String,
}

impl Component {
    pub fn size(&self) -> [f64; 3] {
        std::array::from_fn(|k| self.hi[k] - self.lo[k])
    }
}

fn slug(name: &str) -> String {
    let mut out = String::new();
    let mut dash = false;
    for ch in name.chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
            dash = false;
        } else if !dash && !out.is_empty() {
            out.push('-');
            dash = true;
        }
    }
    while out.ends_with('-') {
        out.pop();
    }
    if out.is_empty() {
        "component".into()
    } else {
        out
    }
}

/// Recognises common appliance categories from a file or component name.
pub fn guess_category(name: &str) -> String {
    let l = name.to_ascii_lowercase();
    let has = |keys: &[&str]| keys.iter().any(|k| l.contains(k));
    if has(&["refrigerator", "fridge", "nevera", "heladera", "refri"]) {
        "Refrigerator".into()
    } else if has(&["microwave", "microondas"]) {
        "Microwave".into()
    } else if has(&["dishwasher", "lavavajillas"]) {
        "Dishwasher".into()
    } else if has(&["oven", "horno"]) {
        "Oven".into()
    } else if has(&["washing", "washer", "lavadora"]) {
        "Washing machine".into()
    } else if has(&["stove", "cooktop", "estufa", "cocina", "range", "hob"]) {
        "Stove".into()
    } else {
        "Other".into()
    }
}

fn config_dir() -> Option<PathBuf> {
    if cfg!(test) {
        let thread: String = format!("{:?}", std::thread::current().id())
            .chars()
            .filter(char::is_ascii_alphanumeric)
            .collect();
        return Some(std::env::temp_dir().join(format!(
            "cabinetcraft-components-test-{}-{thread}",
            std::process::id()
        )));
    }
    crate::config::dir()
}

pub fn library_dir() -> Option<PathBuf> {
    config_dir().map(|d| d.join("components"))
}

pub fn library_path() -> Option<PathBuf> {
    config_dir().map(|d| d.join("components.json"))
}

#[derive(Default, Deserialize, Serialize)]
struct LibraryFile {
    #[serde(default)]
    components: Vec<Component>,
}

/// All stored components; a missing or unreadable file is an empty library.
pub fn load() -> Vec<Component> {
    let Some(path) = library_path() else {
        return Vec::new();
    };
    let Ok(text) = std::fs::read_to_string(path) else {
        return Vec::new();
    };
    serde_json::from_str::<LibraryFile>(&text)
        .map(|f| f.components)
        .unwrap_or_default()
}

pub fn save(components: &[Component]) -> Result<(), String> {
    let path = library_path().ok_or("no config directory to save components")?;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    let file = LibraryFile {
        components: components.to_vec(),
    };
    let text = serde_json::to_string_pretty(&file).map_err(|e| e.to_string())?;
    crate::write(&path, text).map_err(|e| format!("{}: {e}", path.display()))
}

/// Absolute path of a component's model file.
pub fn model_path(component: &Component) -> Option<PathBuf> {
    let file = Path::new(&component.file);
    if file.is_absolute() {
        Some(file.to_path_buf())
    } else {
        library_dir().map(|d| d.join(file))
    }
}

/// Adds or replaces a component by name.
pub fn upsert(component: Component) -> Result<Vec<Component>, String> {
    let mut list = load();
    match list.iter_mut().find(|c| c.name == component.name) {
        Some(slot) => *slot = component,
        None => list.push(component),
    }
    save(&list)?;
    Ok(list)
}

/// Imports a GLB, self-contained glTF or OBJ file into the library, copying the model file.
pub fn import(
    source: &Path,
    name: Option<&str>,
    category: Option<&str>,
) -> Result<(Component, Vec<Component>), String> {
    let ext = source
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    if !matches!(ext.as_str(), "glb" | "gltf" | "obj") {
        return Err(format!(
            "{}: use a GLB, glTF or OBJ file (convert 3DS/FBX to GLB first)",
            source.display()
        ));
    }
    if ext == "gltf" && !crate::model3d::gltf_is_self_contained(source) {
        return Err(format!(
            "{}: this glTF uses external files; export it as GLB so the component is self-contained",
            source.display()
        ));
    }
    let model = crate::library::read(source)?;
    let stem = source
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| model.name.clone());
    let name = name
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| {
            if model.name.trim().is_empty() {
                stem.clone()
            } else {
                model.name.clone()
            }
        });
    if name.is_empty() {
        return Err("a component needs a name".into());
    }
    let category = category
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| guess_category(&name));
    let dir = library_dir().ok_or("no config directory to store components")?;
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let file = format!("{}.{}", slug(&name), ext);
    let dst = dir.join(&file);
    let same = std::fs::canonicalize(source).ok() == std::fs::canonicalize(&dst).ok();
    if !same {
        std::fs::copy(source, &dst).map_err(|e| format!("{}: {e}", dst.display()))?;
    }
    let component = Component {
        name,
        category,
        file,
        lo: model.lo,
        hi: model.hi,
        note: String::new(),
    };
    let list = upsert(component.clone())?;
    Ok((component, list))
}

pub fn remove(name: &str) -> Result<Vec<Component>, String> {
    let mut list = load();
    let Some(pos) = list.iter().position(|c| c.name == name) else {
        return Err(format!("no component “{name}” in the library"));
    };
    let gone = list.remove(pos);
    if let Some(path) = model_path(&gone)
        && path.starts_with(library_dir().unwrap_or_default())
    {
        let _ = std::fs::remove_file(path);
    }
    save(&list)?;
    Ok(list)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn imports_glb_components_and_removes_them() {
        let src =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/appliances/microwave.glb");
        if !src.exists() {
            return;
        }
        let name = "Microwave test";
        let (component, list) = import(&src, Some(name), None).unwrap();
        assert_eq!(component.name, name);
        assert_eq!(component.category, "Microwave");
        assert!(component.size()[0] > 100.0 && component.size()[1] > 100.0);
        assert!(model_path(&component).unwrap().is_file());
        assert!(list.iter().any(|c| c.name == name));
        let list = remove(name).unwrap();
        assert!(list.iter().all(|c| c.name != name));
    }
}
