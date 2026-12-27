//! Manufacturing methods: named rules for how a cabinet is built. The library is global to the machine
//! (`~/.config/cabinetcraft/methods.json`); every project keeps the copies it uses, so a `.dcraft` opens the same
//! everywhere and a changed method shows as out of date instead of silently rebuilding the furniture.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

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

/// Where the drawer bottom sits: between the four walls or under the box.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum DrawerBottom {
    /// Cut to the inner size and fitted between the four walls, flush with their bottom edge.
    #[default]
    Inside,
    /// Cut to the full outer box size and fixed under the four walls.
    Under,
}

impl DrawerBottom {
    pub const ALL: [DrawerBottom; 2] = [DrawerBottom::Inside, DrawerBottom::Under];
}

/// Drawer box rules, mm.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
#[serde(default)]
pub struct DrawerRule {
    /// Box height = front height − this.
    pub top: f64,
    /// Clearance from the section to each box side.
    pub side: f64,
    /// Clearance under the box bottom (under the bottom panel when it goes under the box).
    pub bottom: f64,
    /// Box depth, mm; 0 — automatic (inner depth minus 10 mm, rounded down to 50 mm).
    pub depth: f64,
    /// How the bottom is fitted: between the walls or under the box.
    pub bottom_placement: DrawerBottom,
}

impl Default for DrawerRule {
    fn default() -> Self {
        DrawerRule {
            top: 40.0,
            side: 13.0,
            bottom: 3.0,
            depth: 0.0,
            bottom_placement: DrawerBottom::Inside,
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
        // Each test thread keeps its own scratch library so one test's default never leaks into another.
        let thread: String = format!("{:?}", std::thread::current().id())
            .chars()
            .filter(char::is_ascii_alphanumeric)
            .collect();
        return Some(std::env::temp_dir().join(format!(
            "cabinetcraft-methods-test-{}-{thread}",
            std::process::id()
        )));
    }
    crate::config::dir()
}

/// The global library file.
pub fn library_path() -> Option<PathBuf> {
    config_dir().map(|d| d.join("methods.json"))
}

/// The library file as stored on this machine.
#[derive(Default, Deserialize, Serialize)]
struct LibraryFile {
    #[serde(default)]
    methods: Vec<Method>,
    /// Marked default method for new cabinets (name from `methods`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    default: Option<String>,
}

/// A missing or unreadable library file is an empty library, not an error.
fn read_library() -> LibraryFile {
    let Some(path) = library_path() else {
        return LibraryFile::default();
    };
    let Ok(text) = std::fs::read_to_string(&path) else {
        return LibraryFile::default();
    };
    serde_json::from_str(&text).unwrap_or_default()
}

/// The global library; a missing or unreadable file is an empty library, not an error.
pub fn load() -> Vec<Method> {
    read_library().methods
}

/// True for the conventional name of the standard method, used when none is marked as default.
fn is_standard_name(name: &str) -> bool {
    matches!(
        name.trim().to_lowercase().as_str(),
        "standard" | "estándar" | "estandar"
    )
}

/// The method new cabinets and corner units use when none is chosen: the method marked as the
/// library default, or a method named “Standard”/“Estándar” when there is no valid mark.
pub fn default_name() -> Option<String> {
    let library = read_library();
    if let Some(name) = &library.default
        && library.methods.iter().any(|m| &m.name == name)
    {
        return Some(name.clone());
    }
    library
        .methods
        .iter()
        .find(|m| is_standard_name(&m.name))
        .map(|m| m.name.clone())
}

/// Puts the library's default method into the parameters of `cabinet.add` or `corner.add` when
/// they leave `method` out. An explicit name or `method: null` is kept as given.
pub fn fill_default(command: &str, params: &mut Value) -> bool {
    if !matches!(command, "cabinet.add" | "corner.add") {
        return false;
    }
    let Some(obj) = params.as_object_mut() else {
        return false;
    };
    if obj.contains_key("method") {
        return false;
    }
    let Some(name) = default_name() else {
        return false;
    };
    obj.insert("method".into(), json!(name));
    true
}

pub fn save(methods: &[Method]) -> Result<(), String> {
    let current = read_library().default;
    save_with_default(methods, current.as_deref())
}

/// Writes the library, marking `default` as the method new cabinets use (`None` — no mark).
pub fn save_with_default(methods: &[Method], default: Option<&str>) -> Result<(), String> {
    let Some(path) = library_path() else {
        return Err("no config directory to save the methods".into());
    };
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    let file = LibraryFile {
        methods: methods.to_vec(),
        default: default
            .filter(|name| methods.iter().any(|m| m.name == *name))
            .map(str::to_owned),
    };
    let text = serde_json::to_string_pretty(&file).map_err(|e| e.to_string())?;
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
