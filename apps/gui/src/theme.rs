//! Runtime window theme: built-in dark/light palettes, a colour editor and an importer for
//! Visual Studio Code colour themes (JSON, JSONC or a VSIX package).
//!
//! VS Code themes describe a text editor, not a CAD application. The importer maps the UI keys
//! that have an equivalent here (bars, panels, fields, text, accent, borders) and keeps sensible
//! fallbacks for the rest; tokenColors (syntax highlighting) are ignored.

use std::io::Read;
use std::path::Path;
use std::sync::{OnceLock, RwLock};

use eframe::egui::{self, Color32};
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Every colour the shell uses. RGB, so it serialises into settings.json.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(default)]
pub struct Tokens {
    pub dark: bool,
    pub chrome: [u8; 3],
    pub chrome_dark: [u8; 3],
    pub panel: [u8; 3],
    pub tab_active: [u8; 3],
    pub control: [u8; 3],
    pub control_hover: [u8; 3],
    pub border: [u8; 3],
    pub text: [u8; 3],
    pub text_dim: [u8; 3],
    pub text_faint: [u8; 3],
    pub accent: [u8; 3],
    pub field: [u8; 3],
    pub viewport: [u8; 3],
    pub grid: [u8; 3],
    pub grid_major: [u8; 3],
}

impl Default for Tokens {
    fn default() -> Self {
        Tokens::dark()
    }
}

fn c(rgb: [u8; 3]) -> Color32 {
    Color32::from_rgb(rgb[0], rgb[1], rgb[2])
}

impl Tokens {
    pub fn dark() -> Self {
        Tokens {
            dark: true,
            chrome: [0x3b, 0x44, 0x53],
            chrome_dark: [0x31, 0x38, 0x44],
            panel: [0x3c, 0x44, 0x52],
            tab_active: [0x4e, 0x5a, 0x6e],
            control: [0x50, 0x5a, 0x6d],
            control_hover: [0x5c, 0x67, 0x7c],
            border: [0x23, 0x29, 0x30],
            text: [0xd7, 0xdb, 0xe0],
            text_dim: [0xa3, 0xaa, 0xb4],
            text_faint: [0x87, 0x8d, 0x96],
            accent: [0x3d, 0x8b, 0xfd],
            field: [0x31, 0x38, 0x44],
            viewport: [0x22, 0x28, 0x2f],
            grid: [0x31, 0x39, 0x46],
            grid_major: [0x45, 0x50, 0x60],
        }
    }

    pub fn light() -> Self {
        Tokens {
            dark: false,
            chrome: [0xec, 0xef, 0xf3],
            chrome_dark: [0xe1, 0xe5, 0xea],
            panel: [0xf5, 0xf7, 0xf9],
            tab_active: [0xff, 0xff, 0xff],
            control: [0xe2, 0xe6, 0xeb],
            control_hover: [0xd2, 0xd8, 0xdf],
            border: [0xb9, 0xc0, 0xc8],
            text: [0x22, 0x27, 0x2e],
            text_dim: [0x5c, 0x64, 0x6e],
            text_faint: [0x86, 0x8e, 0x98],
            accent: [0x0b, 0x6b, 0xce],
            field: [0xff, 0xff, 0xff],
            viewport: [0xf7, 0xf8, 0xfa],
            grid: [0xd8, 0xdd, 0xe4],
            grid_major: [0xbc, 0xc4, 0xce],
        }
    }

    pub fn vscode_dark() -> Self {
        Tokens {
            dark: true,
            chrome: [0x33, 0x33, 0x33],
            chrome_dark: [0x1e, 0x1e, 0x1e],
            panel: [0x25, 0x25, 0x26],
            tab_active: [0x2d, 0x2d, 0x2d],
            control: [0x3c, 0x3c, 0x3c],
            control_hover: [0x50, 0x50, 0x50],
            border: [0x3c, 0x3c, 0x3c],
            text: [0xd4, 0xd4, 0xd4],
            text_dim: [0xa0, 0xa0, 0xa0],
            text_faint: [0x78, 0x78, 0x78],
            accent: [0x00, 0x78, 0xd4],
            field: [0x3c, 0x3c, 0x3c],
            viewport: [0x1e, 0x1e, 0x1e],
            grid: [0x33, 0x33, 0x33],
            grid_major: [0x55, 0x55, 0x55],
        }
    }

    pub fn vscode_light() -> Self {
        Tokens {
            dark: false,
            chrome: [0xf3, 0xf3, 0xf3],
            chrome_dark: [0xec, 0xec, 0xec],
            panel: [0xfa, 0xfa, 0xfa],
            tab_active: [0xff, 0xff, 0xff],
            control: [0xe1, 0xe1, 0xe1],
            control_hover: [0xd1, 0xd1, 0xd1],
            border: [0xd4, 0xd4, 0xd4],
            text: [0x33, 0x33, 0x33],
            text_dim: [0x6e, 0x6e, 0x6e],
            text_faint: [0x96, 0x96, 0x96],
            accent: [0x00, 0x78, 0xd4],
            field: [0xff, 0xff, 0xff],
            viewport: [0xff, 0xff, 0xff],
            grid: [0xe1, 0xe1, 0xe1],
            grid_major: [0xc4, 0xc4, 0xc4],
        }
    }

    pub fn chrome(&self) -> Color32 {
        c(self.chrome)
    }
    pub fn chrome_dark(&self) -> Color32 {
        c(self.chrome_dark)
    }
    pub fn panel(&self) -> Color32 {
        c(self.panel)
    }
    pub fn tab_active(&self) -> Color32 {
        c(self.tab_active)
    }
    pub fn control(&self) -> Color32 {
        c(self.control)
    }
    pub fn control_hover(&self) -> Color32 {
        c(self.control_hover)
    }
    pub fn border(&self) -> Color32 {
        c(self.border)
    }
    pub fn text(&self) -> Color32 {
        c(self.text)
    }
    pub fn text_dim(&self) -> Color32 {
        c(self.text_dim)
    }
    pub fn text_faint(&self) -> Color32 {
        c(self.text_faint)
    }
    pub fn accent(&self) -> Color32 {
        c(self.accent)
    }
    pub fn field(&self) -> Color32 {
        c(self.field)
    }
}

/// The preinstalled palettes: id, label, colours.
pub fn builtins() -> [(&'static str, &'static str, Tokens); 4] {
    [
        ("cabinetcraft-dark", "CabinetCraft Dark", Tokens::dark()),
        ("cabinetcraft-light", "CabinetCraft Light", Tokens::light()),
        ("vscode-dark-plus", "VS Code Dark+", Tokens::vscode_dark()),
        (
            "vscode-light-plus",
            "VS Code Light+",
            Tokens::vscode_light(),
        ),
    ]
}

pub fn builtin(id: &str) -> Option<Tokens> {
    builtins()
        .iter()
        .find(|(key, ..)| *key == id)
        .map(|(_, _, t)| *t)
}

static CURRENT: OnceLock<RwLock<Tokens>> = OnceLock::new();

fn cell() -> &'static RwLock<Tokens> {
    CURRENT.get_or_init(|| RwLock::new(Tokens::dark()))
}

pub fn current() -> Tokens {
    cell().read().map(|t| *t).unwrap_or_default()
}

pub fn set_current(tokens: Tokens) {
    if let Ok(mut t) = cell().write() {
        *t = tokens;
    }
}

/// Resolves the theme stored in settings: a built-in id, a theme file path or the custom copy.
pub fn resolve(id: &str, custom: Option<Tokens>) -> Tokens {
    if id == "custom" {
        return custom.unwrap_or_default();
    }
    if let Some(t) = builtin(id) {
        return t;
    }
    let path = Path::new(id);
    if path.is_file()
        && let Ok(list) = import(path)
        && let Some(first) = list.into_iter().next()
    {
        return first.tokens;
    }
    Tokens::dark()
}

pub fn init(theme: &str, custom: Option<Tokens>, installed: &[(String, Tokens)]) {
    let tokens = if let Some(name) = theme.strip_prefix("installed:") {
        installed
            .iter()
            .find(|(id, _)| id == &format!("installed:{name}"))
            .map(|(_, t)| *t)
            .unwrap_or_else(|| resolve(theme, custom))
    } else {
        resolve(theme, custom)
    };
    set_current(tokens);
}

/// Applies the current palette to egui and the shell.
pub fn apply(ctx: &egui::Context) {
    let t = current();
    let mut v = if t.dark {
        egui::Visuals::dark()
    } else {
        egui::Visuals::light()
    };
    v.panel_fill = t.panel();
    v.window_fill = t.chrome();
    v.extreme_bg_color = t.field();
    v.faint_bg_color = t.chrome_dark();
    v.override_text_color = Some(t.text());
    v.widgets.noninteractive.bg_fill = t.panel();
    v.widgets.noninteractive.fg_stroke.color = t.text();
    v.widgets.noninteractive.bg_stroke.color = t.border();
    v.widgets.inactive.bg_fill = t.control();
    v.widgets.inactive.weak_bg_fill = t.control();
    v.widgets.inactive.fg_stroke.color = t.text();
    v.widgets.hovered.bg_fill = t.control_hover();
    v.widgets.hovered.weak_bg_fill = t.control_hover();
    v.widgets.active.bg_fill = t.accent();
    v.widgets.active.weak_bg_fill = t.accent();
    v.selection.bg_fill = t.accent();
    v.window_stroke = egui::Stroke::new(1.0, t.border());
    v.popup_shadow = egui::epaint::Shadow {
        offset: [0, 4],
        blur: 12,
        spread: 0,
        color: Color32::from_black_alpha(90),
    };
    v.window_corner_radius = egui::CornerRadius::same(6);
    v.menu_corner_radius = egui::CornerRadius::same(5);
    let active = if t.dark {
        egui::Theme::Dark
    } else {
        egui::Theme::Light
    };
    let other = if t.dark {
        egui::Theme::Light
    } else {
        egui::Theme::Dark
    };
    // Both themes receive the palette and the active style is set explicitly: eframe may follow
    // the system theme after this call, and the UI must not flip to the OS palette.
    ctx.set_visuals_of(other, v.clone());
    ctx.set_visuals_of(active, v.clone());
    ctx.set_theme(if t.dark {
        egui::ThemePreference::Dark
    } else {
        egui::ThemePreference::Light
    });
    ctx.set_visuals(v);
    ctx.all_styles_mut(|s| {
        s.spacing.item_spacing = egui::vec2(6.0, 4.0);
        s.spacing.button_padding = egui::vec2(6.0, 3.0);
        s.spacing.interact_size.y = 20.0;
        s.interaction.tooltip_delay = 0.15;
    });
}

/// One theme found in a file or package.
#[derive(Clone, Debug, PartialEq)]
pub struct Candidate {
    pub name: String,
    pub tokens: Tokens,
}

/// Imports a VS Code colour theme: a theme JSON/JSONC, a package.json with contributed themes,
/// or a VSIX archive. Returns every theme found; the caller picks one.
pub fn import(path: &Path) -> Result<Vec<Candidate>, String> {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    if ext == "vsix" {
        return import_vsix(path);
    }
    let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let value: Value = serde_json::from_str(&strip_jsonc(&text))
        .map_err(|e| format!("{}: {e}", path.display()))?;
    if let Some(themes) = value
        .pointer("/contributes/themes")
        .and_then(Value::as_array)
    {
        let base = path.parent().unwrap_or_else(|| Path::new("."));
        let mut out = Vec::new();
        for t in themes {
            let Some(rel) = t.get("path").and_then(Value::as_str) else {
                continue;
            };
            let file = base.join(rel);
            let Ok(text) = std::fs::read_to_string(&file) else {
                continue;
            };
            let hint = t
                .get("label")
                .and_then(Value::as_str)
                .unwrap_or_else(|| file.file_stem().and_then(|s| s.to_str()).unwrap_or("Theme"));
            if let Ok(mut c) = parse_theme(&text, hint) {
                c.name = hint.to_string();
                out.push(c);
            }
        }
        if !out.is_empty() {
            return Ok(out);
        }
    }
    let hint = value
        .get("name")
        .and_then(Value::as_str)
        .unwrap_or_else(|| {
            path.file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("Imported theme")
        });
    Ok(vec![parse_theme(&text, hint)?])
}

fn import_vsix(path: &Path) -> Result<Vec<Candidate>, String> {
    let file = std::fs::File::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut archive = zip::ZipArchive::new(file).map_err(|e| format!("{}: {e}", path.display()))?;
    let names: Vec<String> = (0..archive.len())
        .filter_map(|i| {
            archive
                .by_index(i)
                .ok()
                .and_then(|e| e.name().ok().map(|n| n.to_string()))
        })
        .collect();
    let package_name = names
        .iter()
        .find(|n| n.ends_with("extension/package.json") || n.as_str() == "package.json")
        .cloned();
    let Some(package_name) = package_name else {
        return Err("the VSIX has no package.json".into());
    };
    let mut package = String::new();
    archive
        .by_name(&package_name)
        .map_err(|e| e.to_string())?
        .read_to_string(&mut package)
        .map_err(|e| e.to_string())?;
    let package: Value =
        serde_json::from_str(&strip_jsonc(&package)).map_err(|e| format!("package.json: {e}"))?;
    let root = package_name
        .trim_end_matches("package.json")
        .trim_end_matches('/');
    let themes = package
        .pointer("/contributes/themes")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let mut out = Vec::new();
    for t in themes {
        let Some(rel) = t.get("path").and_then(Value::as_str) else {
            continue;
        };
        let entry = if root.is_empty() {
            rel.trim_start_matches("./").to_string()
        } else {
            format!("{root}/{}", rel.trim_start_matches("./"))
        };
        let mut text = String::new();
        let Ok(mut f) = archive.by_name(&entry) else {
            continue;
        };
        if f.read_to_string(&mut text).is_err() {
            continue;
        }
        let hint = t
            .get("label")
            .and_then(Value::as_str)
            .unwrap_or_else(|| entry.rsplit('/').next().unwrap_or("Theme"));
        if let Ok(mut c) = parse_theme(&text, hint) {
            c.name = hint.to_string();
            out.push(c);
        }
    }
    if out.is_empty() {
        return Err("no colour themes found in the VSIX".into());
    }
    Ok(out)
}

fn parse_theme(text: &str, hint: &str) -> Result<Candidate, String> {
    let v: Value = serde_json::from_str(&strip_jsonc(text)).map_err(|e| format!("theme: {e}"))?;
    if v.get("colors").is_none() {
        return Err(format!("“{hint}” has no colors object"));
    }
    let name = v
        .get("name")
        .and_then(Value::as_str)
        .unwrap_or(hint)
        .to_string();
    Ok(Candidate {
        name,
        tokens: vscode_tokens(&v),
    })
}

fn vscode_tokens(v: &Value) -> Tokens {
    let colors = v.get("colors").and_then(Value::as_object);
    let kind = v.get("type").and_then(Value::as_str).unwrap_or("dark");
    let dark = kind != "light";
    let mut t = if dark {
        Tokens::dark()
    } else {
        Tokens::light()
    };
    t.dark = dark;
    let Some(colors) = colors else { return t };
    let pick = |keys: &[&str]| -> Option<[u8; 3]> {
        keys.iter()
            .find_map(|k| colors.get(*k).and_then(parse_color))
    };
    if let Some(v) = pick(&[
        "activityBar.background",
        "titleBar.activeBackground",
        "editor.background",
    ]) {
        t.chrome = v;
    }
    if let Some(v) = pick(&["editor.background", "sideBar.background"]) {
        t.chrome_dark = v;
    }
    if let Some(v) = pick(&[
        "sideBar.background",
        "editorGroup.background",
        "editor.background",
    ]) {
        t.panel = v;
    }
    if let Some(v) = pick(&["tab.activeBackground", "editor.background"]) {
        t.tab_active = v;
    }
    if let Some(v) = pick(&[
        "button.secondaryBackground",
        "input.background",
        "editorWidget.background",
    ]) {
        t.control = v;
    }
    if let Some(v) = pick(&[
        "list.hoverBackground",
        "button.background",
        "editor.selectionBackground",
    ]) {
        t.control_hover = v;
    }
    if let Some(v) = pick(&["panel.border", "contrastBorder", "editorGroup.border"]) {
        t.border = v;
    }
    if let Some(v) = pick(&["foreground", "editor.foreground", "sideBar.foreground"]) {
        t.text = v;
    }
    if let Some(v) = pick(&["descriptionForeground", "disabledForeground"]) {
        t.text_dim = v;
    }
    if let Some(v) = pick(&["disabledForeground", "descriptionForeground"]) {
        t.text_faint = v;
    }
    if let Some(v) = pick(&[
        "focusBorder",
        "button.background",
        "activityBarBadge.background",
        "statusBar.background",
    ]) {
        t.accent = v;
    }
    if let Some(v) = pick(&[
        "input.background",
        "editorWidget.background",
        "editor.background",
    ]) {
        t.field = v;
    }
    if let Some(v) = pick(&["editor.background", "sideBar.background"]) {
        t.viewport = v;
    }
    if let Some(v) = pick(&[
        "editorLineNumber.foreground",
        "editorIndentGuide.background",
        "panel.border",
    ]) {
        t.grid = v;
    }
    if let Some(v) = pick(&[
        "editorIndentGuide.activeBackground",
        "editorLineNumber.activeForeground",
        "panel.border",
    ]) {
        t.grid_major = v;
    }
    t
}

fn parse_color(v: &Value) -> Option<[u8; 3]> {
    let s = v.as_str()?.trim().trim_start_matches('#');
    let hex = |s: &str| u8::from_str_radix(s, 16).ok();
    match s.len() {
        3 => Some([
            hex(&s[0..1])? * 17,
            hex(&s[1..2])? * 17,
            hex(&s[2..3])? * 17,
        ]),
        6 | 8 => Some([hex(&s[0..2])?, hex(&s[2..4])?, hex(&s[4..6])?]),
        _ => None,
    }
}

/// Removes // and /* */ comments and trailing commas (VS Code files are JSONC).
fn strip_jsonc(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut chars = input.chars().peekable();
    let mut in_string = false;
    let mut escape = false;
    while let Some(c) = chars.next() {
        if in_string {
            out.push(c);
            if escape {
                escape = false;
            } else if c == '\\' {
                escape = true;
            } else if c == '"' {
                in_string = false;
            }
            continue;
        }
        if c == '"' {
            in_string = true;
            out.push(c);
        } else if c == '/' {
            match chars.peek() {
                Some('/') => {
                    for n in chars.by_ref() {
                        if n == '\n' {
                            out.push('\n');
                            break;
                        }
                    }
                }
                Some('*') => {
                    chars.next();
                    let mut prev = '\0';
                    for n in chars.by_ref() {
                        if prev == '*' && n == '/' {
                            break;
                        }
                        prev = n;
                    }
                }
                _ => out.push(c),
            }
        } else {
            out.push(c);
        }
    }
    // Drop a comma immediately before a closing bracket, ignoring whitespace.
    let bytes: Vec<char> = out.chars().collect();
    let mut clean = String::with_capacity(out.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == ',' {
            let mut j = i + 1;
            while j < bytes.len() && bytes[j].is_whitespace() {
                j += 1;
            }
            if j < bytes.len() && (bytes[j] == '}' || bytes[j] == ']') {
                i += 1;
                continue;
            }
        }
        clean.push(bytes[i]);
        i += 1;
    }
    clean
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_hex_colours() {
        assert_eq!(
            parse_color(&serde_json::json!("#1e1e1e")),
            Some([30, 30, 30])
        );
        assert_eq!(
            parse_color(&serde_json::json!("#fff")),
            Some([255, 255, 255])
        );
        assert_eq!(
            parse_color(&serde_json::json!("#11223344")),
            Some([17, 34, 51])
        );
        assert_eq!(parse_color(&serde_json::json!("nope")), None);
    }

    #[test]
    fn strips_jsonc_comments_and_trailing_commas() {
        let text = r##"{ // comment
            "name": "A // not a comment",
            "colors": { "editor.background": "#101010", },
        }"##;
        let v: Value = serde_json::from_str(&strip_jsonc(text)).unwrap();
        assert_eq!(v["name"], "A // not a comment");
        assert_eq!(v["colors"]["editor.background"], "#101010");
    }

    #[test]
    fn maps_a_vscode_dark_theme() {
        let v: Value = serde_json::json!({
            "name": "My theme", "type": "dark",
            "colors": {
                "editor.background": "#101010",
                "activityBar.background": "#202020",
                "foreground": "#eeeeee",
                "focusBorder": "#00aaff",
                "input.background": "#303030"
            }
        });
        let c = parse_theme(&v.to_string(), "fallback").unwrap();
        assert_eq!(c.name, "My theme");
        assert_eq!(c.tokens.chrome, [0x20, 0x20, 0x20]);
        assert_eq!(c.tokens.panel, [0x10, 0x10, 0x10]);
        assert_eq!(c.tokens.text, [0xee, 0xee, 0xee]);
        assert_eq!(c.tokens.accent, [0x00, 0xaa, 0xff]);
        assert!(c.tokens.dark);
    }

    #[test]
    fn imports_a_vsix() {
        use zip::write::SimpleFileOptions;
        let dir = std::env::temp_dir().join(format!("cabinetcraft-theme-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let path = dir.join("theme.vsix");
        {
            let mut z = zip::ZipWriter::new(std::fs::File::create(&path).unwrap());
            z.start_file("extension/package.json", SimpleFileOptions::default())
                .unwrap();
            std::io::Write::write_all(
                &mut z,
                br#"{"contributes":{"themes":[{"label":"Night","path":"./themes/night.json"}]}}"#,
            )
            .unwrap();
            z.start_file("extension/themes/night.json", SimpleFileOptions::default())
                .unwrap();
            std::io::Write::write_all(&mut z, br##"{"name":"Night","type":"dark","colors":{"editor.background":"#111111","foreground":"#f0f0f0"}}"##).unwrap();
            z.finish().unwrap();
        }
        let list = import(&path).unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].name, "Night");
        assert_eq!(list[0].tokens.panel, [0x11, 0x11, 0x11]);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn builtins_round_trip_through_settings_json() {
        let t = Tokens::vscode_dark();
        let text = serde_json::to_string(&t).unwrap();
        assert_eq!(serde_json::from_str::<Tokens>(&text).unwrap(), t);
        assert!(!builtin("cabinetcraft-light").unwrap().dark);
    }
}
