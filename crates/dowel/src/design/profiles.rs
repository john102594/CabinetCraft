//! Reusable extruded profiles: a closed 2D section drawn from a free panel, normalised to the origin.
//! The library is global to the machine (`~/.config/cabinetcraft/profiles.json`), like methods.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::contour::{self, Seg};

use super::FreePanel;

/// A reusable profile: 2D cross-section in mm, extruded later along a length and added to cabinets.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct Profile {
    pub name: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub note: String,
    /// Closed contour, bounding box min corner at (0, 0): local u = depth, v = height.
    pub segs: Vec<Seg>,
    /// Board thickness captured from the source panel, mm.
    pub thickness: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub material: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub color: Option<[u8; 3]>,
}

impl Profile {
    /// Builds a profile from a free panel's contour and thickness, moving the pivot to the origin.
    pub fn from_panel(fp: &FreePanel, name: &str, thickness: f64) -> Result<Self, String> {
        let name = name.trim();
        if name.is_empty() {
            return Err("a profile needs a name".into());
        }
        if !(thickness.is_finite() && thickness > 0.0) {
            return Err("the profile thickness must be greater than zero".into());
        }
        contour::validate(&fp.segs)?;
        let (lo, _) = contour::bounds(&fp.segs).ok_or("empty profile contour")?;
        let segs = fp.segs.iter().map(|s| shift(*s, lo)).collect();
        Ok(Profile {
            name: name.to_string(),
            note: String::new(),
            segs,
            thickness,
            material: Some(fp.material.clone()),
            color: None,
        })
    }

    /// Normalises a profile section: validates it and moves its bounding-box pivot to (0, 0).
    pub fn normalise(&mut self) -> Result<(), String> {
        self.name = self.name.trim().to_string();
        if self.name.is_empty() {
            return Err("a profile needs a name".into());
        }
        if !(self.thickness.is_finite() && self.thickness > 0.0) {
            return Err("the profile thickness must be greater than zero".into());
        }
        contour::validate(&self.segs)?;
        let (lo, _) = contour::bounds(&self.segs).ok_or("empty profile contour")?;
        if lo[0].abs() > 1e-9 || lo[1].abs() > 1e-9 {
            self.segs = self.segs.iter().map(|s| shift(*s, lo)).collect();
        }
        Ok(())
    }

    /// Outer boundary polyline in section axes (u, v), tessellated for previews and extrusion.
    pub fn outline(&self, tol: f64) -> Vec<[f64; 2]> {
        let Ok(loops) = contour::loops(&self.segs) else {
            return Vec::new();
        };
        let Some(lp) = loops.first() else {
            return Vec::new();
        };
        let mut pts: Vec<[f64; 2]> = Vec::new();
        for &(i, rev) in lp {
            let mut seg = contour::tessellate(&self.segs[i], tol);
            if rev {
                seg.reverse();
            }
            for p in seg {
                if pts
                    .last()
                    .is_none_or(|q| (q[0] - p[0]).abs() > 1e-6 || (q[1] - p[1]).abs() > 1e-6)
                {
                    pts.push(p);
                }
            }
        }
        if pts.len() > 1 {
            let (a, b) = (pts[0], pts[pts.len() - 1]);
            if (a[0] - b[0]).abs() < 1e-6 && (a[1] - b[1]).abs() < 1e-6 {
                pts.pop();
            }
        }
        pts
    }
}

fn shift(s: Seg, d: [f64; 2]) -> Seg {
    let m = |p: [f64; 2]| [p[0] - d[0], p[1] - d[1]];
    match s {
        Seg::Line { a, b } => Seg::Line { a: m(a), b: m(b) },
        Seg::Arc { a, b, c, ccw } => Seg::Arc {
            a: m(a),
            b: m(b),
            c: m(c),
            ccw,
        },
        Seg::Circle { c, r } => Seg::Circle { c: m(c), r },
    }
}

/// `~/.config/cabinetcraft`; unit tests keep their own scratch file.
pub fn config_dir() -> Option<PathBuf> {
    if cfg!(test) {
        let thread: String = format!("{:?}", std::thread::current().id())
            .chars()
            .filter(char::is_ascii_alphanumeric)
            .collect();
        return Some(std::env::temp_dir().join(format!(
            "cabinetcraft-profiles-test-{}-{thread}",
            std::process::id()
        )));
    }
    crate::config::dir()
}

pub fn library_path() -> Option<PathBuf> {
    config_dir().map(|d| d.join("profiles.json"))
}

#[derive(Default, Deserialize, Serialize)]
struct LibraryFile {
    #[serde(default)]
    profiles: Vec<Profile>,
}

/// All stored profiles; a missing or unreadable file is an empty library.
pub fn load() -> Vec<Profile> {
    let Some(path) = library_path() else {
        return Vec::new();
    };
    let Ok(text) = std::fs::read_to_string(path) else {
        return Vec::new();
    };
    serde_json::from_str::<LibraryFile>(&text)
        .map(|f| f.profiles)
        .unwrap_or_default()
}

pub fn save(profiles: &[Profile]) -> Result<(), String> {
    let path = library_path().ok_or("no config directory to save profiles")?;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    let file = LibraryFile {
        profiles: profiles.to_vec(),
    };
    let text = serde_json::to_string_pretty(&file).map_err(|e| e.to_string())?;
    std::fs::write(&path, text).map_err(|e| format!("{}: {e}", path.display()))
}

/// Adds or replaces a profile by name.
pub fn upsert(profile: Profile) -> Result<Vec<Profile>, String> {
    let mut list = load();
    match list.iter_mut().find(|p| p.name == profile.name) {
        Some(slot) => *slot = profile,
        None => list.push(profile),
    }
    save(&list)?;
    Ok(list)
}

pub fn remove(name: &str) -> Result<Vec<Profile>, String> {
    let mut list = load();
    let before = list.len();
    list.retain(|p| p.name != name);
    if list.len() == before {
        return Err(format!("no profile “{name}” in the library"));
    }
    save(&list)?;
    Ok(list)
}
