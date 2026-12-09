//! Machine-wide configuration folder: `~/.config/cabinetcraft` on Linux, `%APPDATA%\cabinetcraft` on Windows.
//! It holds the board and edge-band libraries and the manufacturing methods; the window adds its settings
//! and recent files. `CABINETCRAFT_CONFIG_DIR` (or the old `DOWEL_CONFIG_DIR`) replaces it as a whole.

use std::path::{Path, PathBuf};

/// Environment override: the folder itself (tests, portable installs).
pub const ENV: &str = "CABINETCRAFT_CONFIG_DIR";
/// Former name of [`ENV`], still honoured so existing scripts keep working.
pub const ENV_OLD: &str = "DOWEL_CONFIG_DIR";
/// Folder name under the system config base.
const NAME: &str = "cabinetcraft";
/// Folder names of former program names, newest first.
const FORMER: [&str; 2] = ["dowel-craft", "basis-craft"];
/// Files kept when a former folder cannot be renamed (another volume, permissions).
const FILES: [&str; 5] = [
    "settings.json",
    "recent.json",
    "materials.json",
    "edges.json",
    "methods.json",
];

/// The configuration folder, or `None` when the system has no home and no override is set.
pub fn dir() -> Option<PathBuf> {
    if let Some(dir) = env_dir() {
        return Some(dir);
    }
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .or_else(|| std::env::var_os("APPDATA"))
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))?;
    Some(under(&base))
}

/// The override from the environment: the new name first, the old one as a fallback.
pub fn env_dir() -> Option<PathBuf> {
    std::env::var_os(ENV)
        .or_else(|| std::env::var_os(ENV_OLD))
        .map(PathBuf::from)
}

/// The CabinetCraft folder of `base`. A folder of a former name is moved into place once, so settings,
/// recent files and libraries survive the rename; if the move fails, its files are copied.
pub fn under(base: &Path) -> PathBuf {
    let dir = base.join(NAME);
    if dir.exists() {
        return dir;
    }
    if let Some(old) = FORMER
        .iter()
        .map(|name| base.join(name))
        .find(|p| p.is_dir())
        && std::fs::rename(&old, &dir).is_err()
    {
        let _ = std::fs::create_dir_all(&dir);
        for file in FILES {
            let _ = std::fs::copy(old.join(file), dir.join(file));
        }
    }
    dir
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("cabinetcraft-config-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn former_folder_is_moved_with_its_files() {
        let base = scratch("move");
        let old = base.join("dowel-craft");
        std::fs::create_dir_all(&old).unwrap();
        std::fs::write(old.join("settings.json"), "{\"language\":\"es\"}").unwrap();
        std::fs::write(old.join("recent.json"), "[]").unwrap();
        let dir = under(&base);
        assert_eq!(dir, base.join("cabinetcraft"));
        assert_eq!(
            std::fs::read_to_string(dir.join("settings.json")).unwrap(),
            "{\"language\":\"es\"}"
        );
        assert_eq!(
            std::fs::read_to_string(dir.join("recent.json")).unwrap(),
            "[]"
        );
        assert!(
            !base.join("dowel-craft").exists(),
            "the former folder is gone after the move"
        );
        std::fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn an_existing_folder_wins_over_a_former_one() {
        let base = scratch("both");
        std::fs::create_dir_all(base.join("cabinetcraft")).unwrap();
        std::fs::create_dir_all(base.join("basis-craft")).unwrap();
        assert_eq!(under(&base), base.join("cabinetcraft"));
        assert!(
            base.join("basis-craft").exists(),
            "the former folder is left alone"
        );
        std::fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn the_oldest_former_folder_is_used_when_there_is_no_newer_one() {
        let base = scratch("oldest");
        let old = base.join("basis-craft");
        std::fs::create_dir_all(&old).unwrap();
        std::fs::write(old.join("settings.json"), "{}").unwrap();
        let dir = under(&base);
        assert_eq!(dir, base.join("cabinetcraft"));
        assert_eq!(
            std::fs::read_to_string(dir.join("settings.json")).unwrap(),
            "{}"
        );
        std::fs::remove_dir_all(&base).unwrap();
    }
}
