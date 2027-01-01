//! Portable asset references: material textures and component models are stored relative to the
//! CabinetCraft install folder (next to the executable), the document folder or the config
//! library, so the same project opens on Linux, macOS and Windows.
//!
//! Resolution order: the executable's folder and its `components`/`componentes` folders, the
//! document folder when known, the config folder's component library, then the working folder.
//! A path stored on another OS (for example `/home/user/.../texturas/floor.png` or
//! `C:\Users\...\components\oven.glb`) is also matched by its trailing folders and file name.

use std::path::{Path, PathBuf};

/// Folder of the running CabinetCraft executable (the install folder on installed builds).
pub fn install_dir() -> Option<PathBuf> {
    std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(Path::to_path_buf))
}

/// Candidate base folders for an asset reference, in priority order.
pub fn candidate_roots(document_dir: Option<&Path>) -> Vec<PathBuf> {
    let mut roots: Vec<PathBuf> = Vec::new();
    let mut add = |path: PathBuf| {
        if !path.as_os_str().is_empty() && !roots.contains(&path) {
            roots.push(path);
        }
    };
    if let Some(exe) = install_dir() {
        add(exe.clone());
        add(exe.join("components"));
        add(exe.join("componentes"));
        add(exe.join("texturas"));
        add(exe.join("textures"));
    }
    if let Some(dir) = document_dir {
        add(dir.to_path_buf());
        add(dir.join("components"));
        add(dir.join("componentes"));
    }
    if let Some(dir) = crate::config::dir() {
        add(dir.join("components"));
        add(dir.join("componentes"));
        add(dir.clone());
    }
    add(PathBuf::from("."));
    roots
}

/// Trailing folder/file suffixes of `stored`, longest first, split on both separators so a path
/// written on Windows can resolve on Unix and vice versa.
fn suffixes(stored: &str) -> Vec<PathBuf> {
    let parts: Vec<&str> = stored
        .trim()
        .split(['/', '\\'])
        .filter(|part| !part.is_empty() && *part != "." && !part.ends_with(':'))
        .collect();
    (0..parts.len())
        .map(|start| {
            let mut path = PathBuf::new();
            for part in &parts[start..] {
                path.push(part);
            }
            path
        })
        .collect()
}

fn resolve_with_roots(stored: &str, roots: &[PathBuf]) -> PathBuf {
    let trimmed = stored.trim();
    if trimmed.is_empty() {
        return PathBuf::new();
    }
    let raw = Path::new(trimmed);
    if raw.is_absolute() && raw.is_file() {
        return raw.to_path_buf();
    }
    for suffix in suffixes(trimmed) {
        for root in roots {
            let candidate = root.join(&suffix);
            if candidate.is_file() {
                return candidate;
            }
        }
    }
    raw.to_path_buf()
}

/// Resolves an asset reference (texture, component model) to an existing file when possible.
/// `document_dir` is the folder of the open project/part; `None` still checks the install,
/// config and working folders.
pub fn resolve(stored: &str, document_dir: Option<&Path>) -> PathBuf {
    resolve_with_roots(stored, &candidate_roots(document_dir))
}

/// Relative forward-slash form of `path` when it is inside the install folder or the document
/// folder; otherwise the path as written. Used when saving a newly chosen texture so projects
/// stay portable between operating systems.
pub fn portable_string(path: &Path, document_dir: Option<&Path>) -> String {
    let canonical = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let mut bases: Vec<PathBuf> = Vec::new();
    if let Some(dir) = install_dir() {
        bases.push(dir);
    }
    if let Some(dir) = document_dir {
        bases.push(dir.to_path_buf());
    }
    for base in bases {
        let base = std::fs::canonicalize(&base).unwrap_or(base);
        if let Ok(rel) = canonical.strip_prefix(&base) {
            let parts: Vec<String> = rel
                .components()
                .map(|part| part.as_os_str().to_string_lossy().into_owned())
                .collect();
            if !parts.is_empty() {
                return parts.join("/");
            }
        }
    }
    path.to_string_lossy().into_owned()
}

/// Resolves the same way and returns a string ready for the core structs (`Material::texture`,
/// `Furniture::source`). Unknown paths stay as stored.
pub fn resolve_string(stored: &str, document_dir: Option<&Path>) -> String {
    if stored.trim().is_empty() {
        return stored.to_string();
    }
    resolve(stored, document_dir).to_string_lossy().into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("cabinetcraft-assets-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn relative_texture_prefers_the_install_folder_then_the_document_folder() {
        let base = scratch("texture");
        let install = base.join("install");
        let doc = base.join("proyecto");
        std::fs::create_dir_all(install.join("texturas")).unwrap();
        std::fs::create_dir_all(doc.join("texturas")).unwrap();
        std::fs::write(install.join("texturas/piso.png"), b"install").unwrap();
        std::fs::write(doc.join("texturas/piso.png"), b"doc").unwrap();
        let roots = vec![install.clone(), doc.clone()];
        assert_eq!(
            resolve_with_roots("texturas/piso.png", &roots),
            install.join("texturas/piso.png")
        );
        std::fs::remove_file(install.join("texturas/piso.png")).unwrap();
        assert_eq!(
            resolve_with_roots("texturas/piso.png", &roots),
            doc.join("texturas/piso.png")
        );
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn foreign_absolute_path_falls_back_to_trailing_folders() {
        let base = scratch("foreign");
        let doc = base.join("proyecto");
        std::fs::create_dir_all(doc.join("componentes")).unwrap();
        std::fs::write(doc.join("componentes/horno.glb"), b"glb").unwrap();
        let roots = vec![doc.clone(), doc.join("componentes")];
        assert_eq!(
            resolve_with_roots(
                "/home/otro/.config/cabinetcraft/components/horno.glb",
                &roots
            ),
            doc.join("componentes/horno.glb")
        );
        assert_eq!(
            resolve_with_roots(
                r"C:\Users\otro\AppData\Roaming\cabinetcraft\components\horno.glb",
                &roots
            ),
            doc.join("componentes/horno.glb")
        );
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn bare_component_name_resolves_in_the_library_folder() {
        let base = scratch("library");
        let config = base.join("config");
        std::fs::create_dir_all(config.join("components")).unwrap();
        std::fs::write(config.join("components/nevera.glb"), b"glb").unwrap();
        let roots = vec![config.clone(), config.join("components")];
        assert_eq!(
            resolve_with_roots("nevera.glb", &roots),
            config.join("components/nevera.glb")
        );
        let _ = std::fs::remove_dir_all(&base);
    }
}
