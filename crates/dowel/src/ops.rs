//! File-addressed operations: build or read a part or a project document by path.
//!
//! No document is open here: every call loads what it needs from the path it is given, works
//! on it and writes it back atomically, so two calls on different files never fight over the
//! state of a session and can run in parallel.

use std::path::Path;

use serde_json::{Value, json};

use crate::design::{self, Project, Session, templates};

fn ensure_parent(path: &Path) -> Result<(), String> {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
    }
    Ok(())
}

fn read(path: &Path) -> Result<String, String> {
    std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))
}

/// Saves a part document atomically and gives it a stable id so a project can follow it.
fn save_part(path: &Path, project: &mut Project) -> Result<(), String> {
    project.ensure_uid();
    ensure_parent(path)?;
    crate::write(path, project.save()).map_err(|e| format!("{}: {e}", path.display()))
}

/// Compact summary of a part document: path, name, number of parts.
fn part_summary(path: &Path, project: &Project) -> Result<Value, String> {
    let parts = design::build(project)?;
    Ok(json!({
        "path": path.display().to_string(),
        "name": project.name,
        "parts": parts.len(),
    }))
}

/// Makes sure a board material of the library is in the document before a command uses it.
fn use_material(session: &mut Session, name: &str) -> Result<(), String> {
    if session.project.material(name).is_ok() {
        return Ok(());
    }
    session
        .execute("material.use", &json!({ "name": name }))
        .map(|_| ())
        .map_err(|_| format!("no material “{name}” in the material library"))
}

/// Makes sure an edge banding of the library is in the document before a command uses it.
fn use_edge(session: &mut Session, name: &str) -> Result<(), String> {
    if session.project.edges.iter().any(|e| e.name == name) {
        return Ok(());
    }
    session
        .execute("edge.use", &json!({ "name": name }))
        .map(|_| ())
        .map_err(|_| format!("no edge banding “{name}” in the edge library"))
}

/// Builds a part document from a template preset or copies a library part.
///
/// `source` is a preset id from `template.list` (it creates the cabinet, corner unit or
/// countertop the preset describes) or the path of a `.cabprt` to copy. With a preset,
/// `material` names a board material of the material library — the first library material when
/// omitted — and `overrides` are merged over the preset's `add` parameters (`width`, `height`,
/// `depth`, `doors`, `drawers`, `door_material`, `edge`, `style`, …).
pub fn template_build(
    source: &str,
    path: &Path,
    material: Option<&str>,
    overrides: &Value,
) -> Result<Value, String> {
    if Path::new(source).is_file() {
        if overrides.as_object().is_some_and(|o| !o.is_empty()) {
            return Err(
                "overrides are only for template presets: edit a copied part with part_build"
                    .into(),
            );
        }
        ensure_parent(path)?;
        if Path::new(source) != path {
            std::fs::copy(source, path).map_err(|e| format!("{}: {e}", path.display()))?;
        }
        let project = Project::load(&read(path)?)?;
        return part_summary(path, &project);
    }
    let template = templates::all()
        .into_iter()
        .find(|t| t.id == source)
        .ok_or_else(|| {
            format!(
                "unknown template “{source}”: use an id from template.list or the path of a .cabprt"
            )
        })?;
    let material = match overrides.get("material").and_then(Value::as_str) {
        Some(m) if !m.is_empty() => m.to_string(),
        _ => match material.filter(|m| !m.is_empty()) {
            Some(m) => m.to_string(),
            None => crate::design::catalog::load_materials()
                .into_iter()
                .next()
                .map(|m| m.name)
                .ok_or("give the board material: the material library is empty")?,
        },
    };
    let mut session = Session::new(Project::new(template.name));
    use_material(&mut session, &material)?;
    if let Some(edge) = overrides.get("edge").and_then(Value::as_str) {
        use_edge(&mut session, edge)?;
    }
    let (cmd, mut params) = template.add_command(&material);
    if let Some(extra) = overrides.as_object()
        && let Some(obj) = params.as_object_mut()
    {
        for (key, value) in extra {
            obj.insert(key.clone(), value.clone());
        }
    }
    let out = session.execute(cmd, &params)?;
    save_part(path, &mut session.project)?;
    let mut summary = part_summary(path, &session.project)?;
    if let Some(id) = out.get("id") {
        summary["id"] = id.clone();
    }
    Ok(summary)
}

/// Opens or creates a part document at `path`, runs `commands` on it in order and saves it.
///
/// When `path` does not exist the document starts from `base` (a `.cabprt` to copy) or from a
/// new empty project named `name` (the file stem by default). Each command is `(name, params)`;
/// the first failure stops and names the command. `check` adds the model warnings to the
/// summary (the document is saved either way).
pub fn part_build(
    path: &Path,
    base: Option<&Path>,
    name: Option<&str>,
    commands: &[(String, Value)],
    check: bool,
) -> Result<Value, String> {
    let project = if path.is_file() {
        Project::load(&read(path)?)?
    } else if let Some(base) = base {
        Project::load(&read(base)?)?
    } else {
        let name = name
            .map(str::to_string)
            .or_else(|| {
                path.file_stem()
                    .and_then(|s| s.to_str())
                    .map(str::to_string)
            })
            .unwrap_or_else(|| "Part".to_string());
        Project::new(&name)
    };
    let mut session = Session::new(project);
    for (cmd, params) in commands {
        session
            .execute(cmd, params)
            .map_err(|e| format!("{cmd}: {e}"))?;
    }
    let warnings = if check {
        Some(session.execute("check", &json!({}))?)
    } else {
        None
    };
    save_part(path, &mut session.project)?;
    let mut summary = part_summary(path, &session.project)?;
    if let Some(warnings) = warnings {
        summary["check"] = warnings;
    }
    Ok(summary)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> std::path::PathBuf {
        let dir =
            std::env::temp_dir().join(format!("cabinetcraft-ops-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// The material library file is shared by the whole test process: its tests run one at a time.
    fn lock() -> std::sync::MutexGuard<'static, ()> {
        static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
        LOCK.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The board material library of the tests: a scratch config dir with one material.
    fn library_material(name: &str) {
        let dir = crate::design::catalog::config_dir().unwrap();
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("materials.json");
        let mut doc: Value = std::fs::read_to_string(&file)
            .ok()
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or_else(|| json!({ "materials": [] }));
        let list = doc["materials"].as_array_mut().unwrap();
        if !list.iter().any(|m| m["name"] == name) {
            list.push(json!({
                "name": name, "thickness": 18.0, "sheet": [2800.0, 2070.0],
                "coef": 1.2, "trim": 10.0, "kerf": 5.0
            }));
        }
        std::fs::write(&file, serde_json::to_string_pretty(&doc).unwrap()).unwrap();
    }

    #[test]
    fn template_build_creates_a_part_from_a_preset() {
        let _g = lock();
        library_material("Ops Board");
        let dir = scratch("template");
        let path = dir.join("parts").join("base.cabprt");
        let built = template_build(
            "base_drawers",
            &path,
            Some("Ops Board"),
            &json!({ "width": 600.0, "height": 820.0 }),
        )
        .unwrap();
        assert!(built["parts"].as_u64().unwrap() > 0);
        assert_eq!(built["name"], "Base with drawers");
        let text = std::fs::read_to_string(&path).unwrap();
        let project = Project::load(&text).unwrap();
        let cabinet = &project.cabinets[0];
        assert_eq!(cabinet.width, 600.0);
        assert_eq!(cabinet.height, 820.0);
        assert!(project.materials.iter().any(|m| m.name == "Ops Board"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn template_build_copies_a_library_part() {
        let _g = lock();
        library_material("Ops Board 2");
        let dir = scratch("copy");
        let from = dir.join("from.cabprt");
        template_build("base_doors", &from, Some("Ops Board 2"), &json!({})).unwrap();
        let to = dir.join("nested").join("to.cabprt");
        let copied = template_build(from.to_str().unwrap(), &to, None, &json!({})).unwrap();
        assert!(copied["parts"].as_u64().unwrap() > 0);
        assert!(to.is_file());
        assert!(
            template_build(
                from.to_str().unwrap(),
                &to,
                None,
                &json!({ "width": 300.0 })
            )
            .is_err(),
            "overrides on a copied part are refused"
        );
        assert!(template_build("no-such-preset", &to, None, &json!({})).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn part_build_creates_and_edits_a_part_by_path() {
        let _g = lock();
        library_material("Ops Board 3");
        let dir = scratch("part");
        let path = dir.join("shelf.cabprt");
        let created = part_build(
            &path,
            None,
            Some("Shelf test"),
            &[
                (
                    "material.add".into(),
                    json!({"name": "Ops Board 3", "thickness": 18.0}),
                ),
                (
                    "cabinet.add".into(),
                    json!({"width": 500.0, "height": 720.0, "depth": 560.0, "material": "Ops Board 3"}),
                ),
            ],
            true,
        )
        .unwrap();
        assert_eq!(created["name"], "Shelf test");
        assert!(created["parts"].as_u64().unwrap() > 0);
        assert_eq!(created["check"], json!([]));

        // Editing the same file keeps what was there and applies the new command.
        let edited = part_build(
            &path,
            None,
            None,
            &[("shelf.add".into(), json!({"cabinet": 1, "height": 300.0}))],
            true,
        )
        .unwrap();
        assert!(edited["parts"].as_u64().unwrap() > created["parts"].as_u64().unwrap());
        assert_eq!(edited["check"], json!([]));

        // A failing command reports its name and leaves the file as it was.
        let before = std::fs::read_to_string(&path).unwrap();
        let err = part_build(
            &path,
            None,
            None,
            &[("shelf.add".into(), json!({"cabinet": 1, "height": 5000.0}))],
            false,
        )
        .unwrap_err();
        assert!(err.starts_with("shelf.add:"), "{err}");
        assert_eq!(std::fs::read_to_string(&path).unwrap(), before);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn part_build_starts_from_a_base_copy() {
        let _g = lock();
        library_material("Ops Board 4");
        let dir = scratch("base");
        let base = dir.join("base.cabprt");
        template_build("base_doors", &base, Some("Ops Board 4"), &json!({})).unwrap();
        let path = dir.join("copy.cabprt");
        let built = part_build(
            &path,
            Some(&base),
            None,
            &[("project.rename".into(), json!({"name": "Copy"}))],
            false,
        )
        .unwrap();
        assert_eq!(built["name"], "Copy");
        assert!(base.is_file(), "the base is not touched");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
