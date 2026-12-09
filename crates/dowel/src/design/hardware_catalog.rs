//! Global hardware catalogue: hinges, drawer runners and handles with their drilling rules,
//! article and price. Like materials and methods, the library lives on this machine and every
//! project keeps the copies it uses, so a part opens the same anywhere.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

/// What a hardware entry is.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum Kind {
    #[default]
    Hinge,
    Runner,
    Handle,
}

impl Kind {
    pub const ALL: [Kind; 3] = [Kind::Hinge, Kind::Runner, Kind::Handle];

    pub fn as_str(self) -> &'static str {
        match self {
            Kind::Hinge => "hinge",
            Kind::Runner => "runner",
            Kind::Handle => "handle",
        }
    }

    /// Label as the interface shows it (a translation key).
    pub fn label(self) -> &'static str {
        match self {
            Kind::Hinge => "Hinge",
            Kind::Runner => "Runner",
            Kind::Handle => "Handle",
        }
    }
}

/// One catalogue entry. The fields not used by its kind keep their defaults and are harmless.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct Hardware {
    pub name: String,
    pub kind: Kind,
    /// Supplier article number.
    pub article: String,
    /// Unit the price refers to ("pcs").
    pub unit: String,
    pub price: f64,
    // Hinge: cup in the door, two plate holes in the upright.
    pub cup_diameter: f64,
    pub cup_depth: f64,
    /// Cup centre from the door edge, mm.
    pub cup_setback: f64,
    pub plate_diameter: f64,
    pub plate_depth: f64,
    /// Plate hole centre from the upright's front edge, mm.
    pub plate_offset: f64,
    /// Distance between the two plate holes, mm.
    pub plate_spacing: f64,
    // Runner: clearance each side of the box and the screws into the upright.
    pub side_clearance: f64,
    pub screw_diameter: f64,
    pub screw_depth: f64,
    /// First screw from the front edge, mm.
    pub screw_front: f64,
    /// Second screw from the front edge, mm.
    pub screw_back: f64,
    pub max_weight: f64,
    pub min_depth: f64,
    // Handle: the two holes in the front.
    pub hole_diameter: f64,
    pub hole_depth: f64,
    /// Centre-to-centre distance for a bar handle, mm.
    pub hole_spacing: f64,
}

impl Default for Hardware {
    fn default() -> Self {
        Hardware {
            name: String::new(),
            kind: Kind::Hinge,
            article: String::new(),
            unit: "pcs".into(),
            price: 0.0,
            cup_diameter: 35.0,
            cup_depth: 11.5,
            cup_setback: 22.0,
            plate_diameter: 2.0,
            plate_depth: 12.0,
            plate_offset: 37.0,
            plate_spacing: 32.0,
            side_clearance: 13.0,
            screw_diameter: 4.0,
            screw_depth: 12.0,
            screw_front: 37.0,
            screw_back: 261.0,
            max_weight: 40.0,
            min_depth: 250.0,
            hole_diameter: 5.0,
            hole_depth: 12.0,
            hole_spacing: 160.0,
        }
    }
}

impl Hardware {
    pub fn validate(&self) -> Result<(), String> {
        if self.name.trim().is_empty() {
            return Err("hardware: the name cannot be empty".into());
        }
        if self.price < 0.0 {
            return Err(format!(
                "hardware “{}”: the price cannot be negative",
                self.name
            ));
        }
        match self.kind {
            Kind::Hinge => {
                if self.cup_diameter <= 0.0 || self.cup_depth <= 0.0 || self.cup_setback < 0.0 {
                    return Err(format!(
                        "hinge “{}”: the cup needs a positive diameter and depth",
                        self.name
                    ));
                }
                if self.plate_diameter <= 0.0
                    || self.plate_depth <= 0.0
                    || self.plate_offset < 0.0
                    || self.plate_spacing < 0.0
                {
                    return Err(format!(
                        "hinge “{}”: the plate holes need positive sizes",
                        self.name
                    ));
                }
            }
            Kind::Runner => {
                if self.side_clearance < 0.0
                    || self.screw_diameter <= 0.0
                    || self.screw_depth <= 0.0
                    || self.screw_front < 0.0
                    || self.screw_back < 0.0
                {
                    return Err(format!(
                        "runner “{}”: the clearance and screws must be positive",
                        self.name
                    ));
                }
                if self.min_depth <= 0.0 {
                    return Err(format!(
                        "runner “{}”: the minimum depth must be positive",
                        self.name
                    ));
                }
            }
            Kind::Handle => {
                if self.hole_diameter <= 0.0 || self.hole_depth <= 0.0 || self.hole_spacing < 0.0 {
                    return Err(format!(
                        "handle “{}”: the holes must be positive",
                        self.name
                    ));
                }
            }
        }
        Ok(())
    }

    /// A generated name matches the catalogue entry by exact name, or when the entry's name is
    /// the beginning of it ("Ball-bearing runner" matches "Ball-bearing runner 500 mm (half a pair)").
    pub fn matches(&self, name: &str) -> bool {
        name == self.name
            || (!self.name.is_empty()
                && name
                    .strip_prefix(&self.name)
                    .is_some_and(|rest| rest.starts_with(' ')))
    }
}

/// Exact match first, then the longest name that prefixes the generated one.
pub fn find<'a>(list: &'a [Hardware], name: &str) -> Option<&'a Hardware> {
    list.iter().find(|h| h.name == name).or_else(|| {
        list.iter()
            .filter(|h| h.matches(name))
            .max_by_key(|h| h.name.len())
    })
}

/// The entries every installation starts with; they reproduce the dimensions the builder used
/// before the catalogue existed.
pub fn builtin() -> Vec<Hardware> {
    vec![
        Hardware {
            name: "Overlay hinge with soft close".into(),
            kind: Kind::Hinge,
            ..Hardware::default()
        },
        Hardware {
            name: "Ball-bearing runner".into(),
            kind: Kind::Runner,
            ..Hardware::default()
        },
        Hardware {
            name: "Bar handle".into(),
            kind: Kind::Handle,
            ..Hardware::default()
        },
        Hardware {
            name: "Knob".into(),
            kind: Kind::Handle,
            hole_diameter: 4.0,
            hole_depth: 10.0,
            hole_spacing: 0.0,
            ..Hardware::default()
        },
    ]
}

/// Config directory: CABINETCRAFT_CONFIG_DIR (or the old DOWEL_CONFIG_DIR) when set, otherwise
/// the user's one. Tests keep their library in a scratch folder.
pub fn config_dir() -> Option<PathBuf> {
    if let Some(dir) = crate::config::env_dir() {
        return Some(dir);
    }
    if cfg!(test) {
        return Some(
            std::env::temp_dir().join(format!("cabinetcraft-hardware-test-{}", std::process::id())),
        );
    }
    crate::config::dir()
}

pub fn path() -> Option<PathBuf> {
    config_dir().map(|d| d.join("hardware.json"))
}

#[derive(Serialize, Deserialize, Default)]
struct File {
    #[serde(default)]
    hardware: Vec<Hardware>,
}

/// The global library; a missing or unreadable file is the built-in catalogue, not an error.
pub fn load() -> Vec<Hardware> {
    let Some(path) = path() else { return builtin() };
    let Ok(text) = std::fs::read_to_string(path) else {
        return builtin();
    };
    serde_json::from_str::<File>(&text)
        .map(|f| f.hardware)
        .unwrap_or_else(|_| builtin())
}

pub fn save(list: &[Hardware]) -> Result<(), String> {
    let Some(path) = path() else {
        return Err("no config directory to save the hardware library".into());
    };
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    let text = serde_json::to_string_pretty(&File {
        hardware: list.to_vec(),
    })
    .map_err(|e| e.to_string())?;
    crate::write(&path, text).map_err(|e| format!("{}: {e}", path.display()))
}

/// Add or replace one entry in the global library.
pub fn upsert(hardware: Hardware) -> Result<Vec<Hardware>, String> {
    hardware.validate()?;
    let mut list = load();
    match list.iter_mut().find(|h| h.name == hardware.name) {
        Some(slot) => *slot = hardware,
        None => list.push(hardware),
    }
    save(&list)?;
    Ok(list)
}

pub fn remove(name: &str) -> Result<Vec<Hardware>, String> {
    let mut list = load();
    list.retain(|h| h.name != name);
    save(&list)?;
    Ok(list)
}

/// Catalogue price of a generated hardware name; 0 when no entry matches.
pub fn price_for(name: &str) -> f64 {
    find(&load(), name).map_or(0.0, |h| h.price)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builtins_match_the_previous_drilling() {
        let list = builtin();
        let hinge = find(&list, "Overlay hinge with soft close").unwrap();
        assert_eq!(
            (hinge.cup_diameter, hinge.cup_depth, hinge.cup_setback),
            (35.0, 11.5, 22.0)
        );
        assert_eq!((hinge.plate_offset, hinge.plate_spacing), (37.0, 32.0));
        let runner = find(&list, "Ball-bearing runner 500 mm (half a pair)").unwrap();
        assert_eq!(runner.name, "Ball-bearing runner");
        assert_eq!((runner.side_clearance, runner.screw_front), (13.0, 37.0));
        assert!(find(&list, "Bar handle 160 mm").is_some());
        assert!(find(&list, "Knob").is_some());
    }

    #[test]
    fn validates_the_fields_of_its_kind() {
        let hinge = Hardware {
            name: "H".into(),
            ..Hardware::default()
        };
        assert!(hinge.validate().is_ok());
        assert!(
            Hardware {
                cup_diameter: 0.0,
                ..hinge.clone()
            }
            .validate()
            .is_err()
        );
        let runner = Hardware {
            name: "R".into(),
            kind: Kind::Runner,
            min_depth: 0.0,
            ..Hardware::default()
        };
        assert!(runner.validate().is_err());
        let handle = Hardware {
            name: "K".into(),
            kind: Kind::Handle,
            hole_depth: 0.0,
            ..Hardware::default()
        };
        assert!(handle.validate().is_err());
    }

    #[test]
    fn a_generated_name_finds_its_catalogue_entry() {
        let list = builtin();
        assert_eq!(find(&list, "Bar handle 160 mm").unwrap().name, "Bar handle");
        assert!(find(&list, "Unknown fitting").is_none());
        assert!(find(&list, "Ball-bearing runner").is_some());
    }
}
