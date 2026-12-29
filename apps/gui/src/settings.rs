//! Window settings kept between launches: fastener library folders, language.
//! File: `~/.config/cabinetcraft/settings.json` (or `$XDG_CONFIG_HOME/cabinetcraft`, on Windows `%APPDATA%\cabinetcraft`).

use std::collections::BTreeMap;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::theme::Tokens;

/// A theme downloaded from the store and kept in settings.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct InstalledTheme {
    /// Stable id, for example `installed:Dracula Theme`.
    pub id: String,
    pub name: String,
    pub tokens: Tokens,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct Settings {
    /// Folders with fastener models (.fr3d); empty means the examples folder, if present.
    pub library_dirs: Vec<String>,
    /// Window language: "en" (default), "ru" or "es".
    pub language: String,
    /// Folders with texture images (.jpg, .png); empty means the example textures, if present.
    pub texture_dirs: Vec<String>,
    /// Grid (like cadcraft's "Drafting settings"): show, step in mm, every N-th line is a major one.
    pub grid: GridSettings,
    /// Custom hotkeys: action → shortcut ("" means unbound); the rest use defaults (`keys::ACTIONS`).
    pub keys: BTreeMap<String, String>,
    /// Size of the whole window's text and controls: 1 is normal, 1.25 is a quarter larger.
    pub scale: f32,
    /// New projects start with every material and edge banding of the library (copied into the project).
    pub seed_library: bool,
    /// PNG render dialog choices.
    pub render: RenderSettings,
    /// Write a version of the open document while it has unsaved changes.
    pub autosave: bool,
    /// Minutes between autosave versions (one minute at least).
    pub autosave_minutes: u32,
    /// Built-in theme id, an imported theme path or "custom".
    pub theme: String,
    /// Name shown in the settings window (imported or custom theme).
    pub theme_name: String,
    /// Edited colours; used when `theme` is "custom".
    pub custom_theme: Option<Tokens>,
    /// Themes downloaded from the store, available in the selector.
    pub installed_themes: Vec<InstalledTheme>,
    /// Check GitHub for a newer release when the program starts.
    pub check_updates: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            library_dirs: Vec::new(),
            language: String::new(),
            texture_dirs: Vec::new(),
            grid: GridSettings::default(),
            keys: BTreeMap::new(),
            scale: 0.0,
            // Unlike the derived default: new projects copy the library unless the person turns it off.
            seed_library: true,
            render: RenderSettings::default(),
            autosave: true,
            autosave_minutes: 2,
            theme: "cabinetcraft-dark".into(),
            theme_name: "CabinetCraft Dark".into(),
            custom_theme: None,
            installed_themes: Vec::new(),
            check_updates: true,
        }
    }
}

/// View chosen in the render dialog.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum RenderView {
    /// Fitted three-quarter view.
    #[default]
    ThreeQuarter,
    /// Near-orthographic front elevation.
    Front,
    /// Close-up of the project centre or a typed target.
    Detail,
}

/// Render settings kept between launches and used by File -> Export -> Render.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct RenderSettings {
    pub shadows: bool,
    pub ceiling: bool,
    pub width: u32,
    pub height: u32,
    pub view: RenderView,
    /// Use the yaw/pitch below instead of the preset default.
    pub custom_angle: bool,
    pub yaw: f32,
    pub pitch: f32,
    /// External Bloodshot render sidecar (settings.json render.blood.command).
    pub blood: BloodSettings,
    /// External Blender Cycles sidecar (settings.json render.blender.command).
    pub blender: BlenderSettings,
}

/// Bloodshot sidecar configuration kept in settings.json under render → blood.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct BloodSettings {
    /// Worker binary or wrapper script command; empty uses CABINETCRAFT_BLOODSHOT.
    pub command: String,
}

/// Blender Cycles sidecar configuration kept in settings.json under render → blender.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct BlenderSettings {
    /// Blender executable path or command; empty uses CABINETCRAFT_BLENDER or auto-detection.
    pub command: String,
}

impl Default for RenderSettings {
    fn default() -> Self {
        Self {
            shadows: true,
            ceiling: true,
            width: 2400,
            height: 1500,
            view: RenderView::ThreeQuarter,
            custom_angle: false,
            yaw: 38.0,
            pitch: 22.0,
            blood: BloodSettings::default(),
            blender: BlenderSettings::default(),
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
#[serde(default)]
pub struct GridSettings {
    pub on: bool,
    pub step: f32,
    pub major: u32,
}

impl Default for GridSettings {
    fn default() -> Self {
        GridSettings {
            on: true,
            step: 10.0,
            major: 10,
        }
    }
}

pub fn config_dir() -> Option<PathBuf> {
    // Tests neither read the user's settings and recent files (their language would change test output) nor overwrite them.
    if cfg!(test) {
        return None;
    }
    // Windows has no HOME, so settings go to %APPDATA%; former folders are migrated by the core.
    cabinetcraft_core::config::dir()
}

fn file() -> Option<PathBuf> {
    Some(config_dir()?.join("settings.json"))
}

impl Settings {
    /// Settings from disk; missing or corrupt file means defaults.
    pub fn load() -> Settings {
        let mut s: Settings = file()
            .and_then(|f| std::fs::read_to_string(f).ok())
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or_default();
        if s.library_dirs.is_empty() && std::path::Path::new("example").exists() {
            s.library_dirs.push("example".into());
        }
        if s.texture_dirs.is_empty() && std::path::Path::new("example/textures").exists() {
            s.texture_dirs.push("example/textures".into());
        }
        if s.language.is_empty() {
            s.language = "en".into();
        }
        if !(0.5..=3.0).contains(&s.scale) {
            s.scale = 1.0;
        }
        if s.render.width == 0 || s.render.height == 0 {
            s.render = RenderSettings::default();
        }
        if s.autosave_minutes == 0 {
            s.autosave_minutes = 2;
        }
        s.autosave_minutes = s.autosave_minutes.min(1440);
        if s.theme.is_empty() {
            s.theme = "cabinetcraft-dark".into();
        }
        if s.theme == "custom" && s.custom_theme.is_none() {
            s.theme = "cabinetcraft-dark".into();
            s.theme_name = "CabinetCraft Dark".into();
        }
        // A theme installed before the theme library existed was stored as one custom palette;
        // turn it into a normal installed entry so it appears in the selector.
        if s.theme == "custom"
            && let Some(tokens) = s.custom_theme
        {
            let name = if s.theme_name.trim().is_empty() {
                "Custom".to_string()
            } else {
                s.theme_name.clone()
            };
            let id = format!("installed:{name}");
            if !s.installed_themes.iter().any(|t| t.id == id) {
                s.installed_themes.push(InstalledTheme {
                    id: id.clone(),
                    name: name.clone(),
                    tokens,
                });
            }
            s.theme = id;
            s.theme_name = name;
            s.custom_theme = None;
        }
        if s.theme.starts_with("installed:") && !s.installed_themes.iter().any(|t| t.id == s.theme)
        {
            s.theme = "cabinetcraft-dark".into();
            s.theme_name = "CabinetCraft Dark".into();
        }
        if s.theme_name.is_empty() {
            s.theme_name = crate::theme::builtin(&s.theme)
                .map(|_| {
                    crate::theme::builtins()
                        .iter()
                        .find(|(id, ..)| *id == s.theme)
                        .map(|(_, label, _)| label.to_string())
                        .unwrap_or_else(|| "Custom".into())
                })
                .unwrap_or_else(|| "Custom".into());
        }
        s
    }

    /// Shortcut for an action: custom or default; `None` means unassigned.
    pub fn shortcut(&self, action: &str) -> Option<eframe::egui::KeyboardShortcut> {
        let default = crate::keys::ACTIONS
            .iter()
            .find(|(id, ..)| *id == action)
            .map(|(.., k)| *k);
        crate::keys::parse(self.keys.get(action).map(String::as_str).or(default)?)
    }

    /// Time between autosave versions; a zero or tiny value still waits a minute.
    pub fn autosave_interval(&self) -> std::time::Duration {
        std::time::Duration::from_secs(u64::from(self.autosave_minutes.max(1)) * 60)
    }

    /// Shortcut as text for menus and tooltips ("" means unassigned).
    pub fn key_label(&self, action: &str) -> String {
        self.shortcut(action)
            .map(|sc| crate::keys::format(sc.modifiers, sc.logical_key))
            .unwrap_or_default()
    }

    /// Write to disk; errors go to the terminal (they don't disturb the window).
    pub fn save(&self) {
        let Some(f) = file() else { return };
        let res = f
            .parent()
            .map(std::fs::create_dir_all)
            .transpose()
            .and_then(|_| {
                cabinetcraft_core::write(&f, serde_json::to_string_pretty(self).unwrap_or_default())
            });
        if let Err(e) = res {
            eprintln!("[settings] {}: {e}", f.display());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Settings files written before the option existed start with the library, like new installs.
    #[test]
    fn seeding_is_on_by_default() {
        assert!(Settings::default().seed_library);
        let s: Settings = serde_json::from_str("{\"language\": \"en\"}").unwrap();
        assert!(s.seed_library);
        let s: Settings = serde_json::from_str("{\"seed_library\": false}").unwrap();
        assert!(!s.seed_library);
    }

    #[test]
    fn old_settings_files_get_render_defaults() {
        let s: Settings = serde_json::from_str("{}").unwrap();
        assert!(s.render.shadows);
        assert!(s.render.ceiling);
        assert_eq!((s.render.width, s.render.height), (2400, 1500));
        assert_eq!(s.render.view, RenderView::ThreeQuarter);
    }

    /// Settings written before autosave existed start with it on, every two minutes.
    #[test]
    fn old_settings_files_get_autosave_defaults() {
        let s: Settings = serde_json::from_str("{}").unwrap();
        assert!(s.autosave);
        assert_eq!(s.autosave_minutes, 2);
        assert_eq!(s.autosave_interval().as_secs(), 120);
        let s: Settings = serde_json::from_str("{\"language\": \"en\"}").unwrap();
        assert!(s.autosave);
        assert_eq!(s.autosave_minutes, 2);
        let s: Settings = serde_json::from_str("{\"autosave\": false}").unwrap();
        assert!(!s.autosave);
        assert_eq!(s.autosave_minutes, 2);
    }

    #[test]
    fn autosave_settings_round_trip() {
        let s = Settings {
            autosave: false,
            autosave_minutes: 7,
            ..Settings::default()
        };
        let back: Settings = serde_json::from_str(&serde_json::to_string(&s).unwrap()).unwrap();
        assert_eq!((back.autosave, back.autosave_minutes), (false, 7));
        assert_eq!(back.autosave_interval().as_secs(), 420);
        // A manually edited zero still waits a minute.
        let s = Settings {
            autosave_minutes: 0,
            ..Settings::default()
        };
        assert_eq!(s.autosave_interval().as_secs(), 60);
    }

    /// Settings written before the updater existed start with the startup check enabled.
    #[test]
    fn old_settings_files_get_update_check_default() {
        assert!(Settings::default().check_updates);
        let s: Settings = serde_json::from_str("{}").unwrap();
        assert!(s.check_updates);
        let s: Settings = serde_json::from_str("{\"check_updates\": false}").unwrap();
        assert!(!s.check_updates);
        let s = Settings {
            check_updates: false,
            ..Settings::default()
        };
        let back: Settings = serde_json::from_str(&serde_json::to_string(&s).unwrap()).unwrap();
        assert!(!back.check_updates);
    }

    #[test]
    fn theme_settings_round_trip() {
        let s = Settings {
            theme: "custom".into(),
            theme_name: "Ocean".into(),
            custom_theme: Some(Tokens::vscode_dark()),
            installed_themes: vec![InstalledTheme {
                id: "installed:Dracula".into(),
                name: "Dracula".into(),
                tokens: Tokens::vscode_dark(),
            }],
            ..Settings::default()
        };
        let text = serde_json::to_string(&s).unwrap();
        let back: Settings = serde_json::from_str(&text).unwrap();
        assert_eq!(back.theme, "custom");
        assert_eq!(back.theme_name, "Ocean");
        assert_eq!(back.custom_theme, s.custom_theme);
        assert_eq!(back.installed_themes.len(), 1);
        assert_eq!(back.installed_themes[0].id, "installed:Dracula");
    }

    #[test]
    fn render_settings_round_trip() {
        let mut s = Settings::default();
        s.render.view = RenderView::Detail;
        s.render.width = 2000;
        s.render.height = 1250;
        s.render.shadows = false;
        s.render.custom_angle = true;
        s.render.yaw = 20.0;
        s.render.pitch = 10.0;
        let text = serde_json::to_string(&s).unwrap();
        let back: Settings = serde_json::from_str(&text).unwrap();
        assert_eq!(back.render, s.render);
    }
}
