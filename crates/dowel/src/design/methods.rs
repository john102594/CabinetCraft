//! Manufacturing methods: named rules for how a cabinet is built. The library is global to the machine
//! (`~/.config/cabinetcraft/methods.json`); every project keeps the copies it uses, so a `.dcraft` opens the same
//! everywhere and a changed method shows as out of date instead of silently rebuilding the furniture.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

/// Which panels run the full height: the sides, or the top and the bottom.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum Priority {
    /// Sides full height, bottom and top between them.
    #[default]
    Sides,
    /// Top and bottom full width, sides between them.
    TopBottom,
}

/// How a door sits on the carcass.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum Mount {
    /// Covers the side edges.
    #[default]
    Overlay,
    /// Up to the middle of the side thickness.
    Half,
    /// Inside the opening, flush with the front.
    Inset,
}

/// Door rules, mm: how the doors sit and how far they pass the carcass.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
#[serde(default)]
pub struct DoorRule {
    pub mount: Mount,
    /// Extra height below the carcass (a shadow line, a finger edge).
    pub bottom: f64,
    /// Extra height above the carcass.
    pub top: f64,
    /// Extra width on each side.
    pub side: f64,
}

impl Default for DoorRule {
    fn default() -> Self {
        DoorRule {
            mount: Mount::Overlay,
            bottom: 0.0,
            top: 0.0,
            side: 0.0,
        }
    }
}

/// Drawer box rules, mm.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
#[serde(default)]
pub struct DrawerRule {
    /// Box height = front height − this.
    pub top: f64,
    /// Clearance from the section to each box side.
    pub side: f64,
    /// Clearance under the box bottom.
    pub bottom: f64,
}

impl Default for DrawerRule {
    fn default() -> Self {
        DrawerRule {
            top: 40.0,
            side: 13.0,
            bottom: 3.0,
        }
    }
}

/// Gola profile, mm: a horizontal floor and a vertical back inside the opening.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
#[serde(default)]
pub struct Gola {
    /// Strip width and depth.
    pub strip: f64,
    /// How far the front edge stands above the horizontal strip.
    pub lip: f64,
    /// The vertical strip's front face, behind the carcass front.
    pub setback: f64,
    /// Gap between drawer fronts.
    pub gap: f64,
}

impl Default for Gola {
    fn default() -> Self {
        Gola {
            strip: 70.0,
            lip: 10.0,
            setback: 30.0,
            gap: 35.0,
        }
    }
}

/// Carcass construction rules, mm: top panel, back panel and the structural strip at the back.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
#[serde(default)]
pub struct CarcassRule {
    /// Top panel over the cabinet; false — open top (a countertop or marble closes it).
    pub top: bool,
    /// Back panel; false — open back, no panel even if the cabinet names a back material.
    pub back: bool,
    /// Height of the structural strip at the back, top and bottom, mm; 0 — none.
    pub rear_rail: f64,
}

impl Default for CarcassRule {
    fn default() -> Self {
        CarcassRule {
            top: true,
            back: true,
            rear_rail: 0.0,
        }
    }
}

/// A named manufacturing method.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct Method {
    pub name: String,
    pub note: String,
    pub priority: Priority,
    pub doors: DoorRule,
    pub drawers: DrawerRule,
    /// Some — the fronts are handleless with this profile.
    pub gola: Option<Gola>,
    /// How the carcass is built: top panel, back panel and rear rails.
    pub carcass: CarcassRule,
}

impl Method {
    /// Content hash: two copies with the same rules have the same revision, whatever the name.
    pub fn revision(&self) -> String {
        let mut body = self.clone();
        body.name.clear();
        let json = serde_json::to_string(&body).unwrap_or_default();
        let mut h = std::collections::hash_map::DefaultHasher::new();
        std::hash::Hash::hash(&json, &mut h);
        format!("{:016x}", std::hash::Hasher::finish(&h))
    }
}

/// `~/.config/cabinetcraft` (or `$XDG_CONFIG_HOME/cabinetcraft`, on Windows `%APPDATA%\cabinetcraft`).
pub fn config_dir() -> Option<PathBuf> {
    // Unit tests keep their library in a scratch folder, never in the one of the person running them.
    if cfg!(test) {
        return Some(
            std::env::temp_dir().join(format!("cabinetcraft-methods-test-{}", std::process::id())),
        );
    }
    crate::config::dir()
}

/// The global library file.
pub fn library_path() -> Option<PathBuf> {
    config_dir().map(|d| d.join("methods.json"))
}

/// The global library; a missing or unreadable file is an empty library, not an error.
pub fn load() -> Vec<Method> {
    let Some(path) = library_path() else {
        return Vec::new();
    };
    let Ok(text) = std::fs::read_to_string(path) else {
        return Vec::new();
    };
    #[derive(Deserialize)]
    struct File {
        #[serde(default)]
        methods: Vec<Method>,
    }
    serde_json::from_str::<File>(&text)
        .map(|f| f.methods)
        .unwrap_or_default()
}

pub fn save(methods: &[Method]) -> Result<(), String> {
    let Some(path) = library_path() else {
        return Err("no config directory to save the methods".into());
    };
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    let text = serde_json::to_string_pretty(&serde_json::json!({ "methods": methods }))
        .map_err(|e| e.to_string())?;
    std::fs::write(&path, text).map_err(|e| format!("{}: {e}", path.display()))
}

/// Add or replace a method in the global library.
pub fn upsert(method: Method) -> Result<Vec<Method>, String> {
    let mut methods = load();
    match methods.iter_mut().find(|m| m.name == method.name) {
        Some(slot) => *slot = method,
        None => methods.push(method),
    }
    save(&methods)?;
    Ok(methods)
}

pub fn remove(name: &str) -> Result<Vec<Method>, String> {
    let mut methods = load();
    methods.retain(|m| m.name != name);
    save(&methods)?;
    Ok(methods)
}
