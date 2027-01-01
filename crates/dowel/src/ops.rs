//! File-addressed operations: build or read a part or a project document by path.
//!
//! No document is open here: every call loads what it needs from the path it is given, works
//! on it and writes it back atomically, so two calls on different files never fight over the
//! state of a session and can run in parallel.

use std::path::Path;

use serde_json::{Value, json};

use crate::assembly::{self, Assembly};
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

/// A file-name-safe slug: lowercase letters, digits and dashes.
fn slug(name: &str) -> String {
    let mut out = String::new();
    let mut dash = false;
    for ch in name.chars() {
        if ch.is_alphanumeric() {
            out.extend(ch.to_lowercase());
            dash = false;
        } else if !dash && !out.is_empty() {
            out.push('-');
            dash = true;
        }
    }
    let out = out.trim_matches('-').to_string();
    if out.is_empty() {
        "module".to_string()
    } else {
        out
    }
}

fn position(value: Option<&Value>) -> Option<[f64; 3]> {
    let a = value?.as_array()?;
    if a.len() != 3 {
        return None;
    }
    Some([a[0].as_f64()?, a[1].as_f64()?, a[2].as_f64()?])
}

fn bounds_json(bounds: Option<crate::assembly::Bounds>) -> Value {
    match bounds {
        Some((lo, hi)) => json!({
            "min": lo,
            "max": hi,
            "size": [hi[0] - lo[0], hi[1] - lo[1], hi[2] - lo[2]],
        }),
        None => Value::Null,
    }
}

/// Builds or updates a project document (`.cabprj`) from a list of modules, by path.
///
/// Each item of `items`:
/// - `path`: an existing `.cabprt` to place as a frozen snapshot; or
/// - `template`: a `template.list` preset, built into a `.cabprt` at `module_path`
///   (default `<project dir>/parts/<name>.cabprt`) when that file does not exist yet
///   (`rebuild: true` builds it again), with `material` and `overrides` for `template_build`;
/// - `name`, `position: [x, y, z]` or `next_to: {id, side, gap}` to place it against an instance
///   already in the project (same sides as `instance.join`);
/// - `overrides`: `instance.set` fields applied to the new instance (`width`, `height`,
///   `depth`, `material`, …).
///
/// After the items, `commands` — a list of `{command, params}` — run on the assembly in order
/// (groups, countertop, plinth, wall, …). The document is saved once at the end; a failure
/// leaves the file as it was.
pub fn project_build(path: &Path, spec: &Value) -> Result<Value, String> {
    if !path
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case(design::PROJECT_EXT))
    {
        return Err(format!(
            "a project document is saved as .{}: {}",
            design::PROJECT_EXT,
            path.display()
        ));
    }
    let mut asm = if path.is_file() {
        let mut loaded = Assembly::load(&read(path)?)?;
        loaded.set_base_dir(path.parent().map(Path::to_path_buf));
        loaded
    } else {
        let name = spec
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or("Project");
        let client = spec
            .get("client")
            .and_then(Value::as_str)
            .unwrap_or_default();
        Assembly::new(name, client)
    };
    let dir = path.parent().unwrap_or_else(|| Path::new("."));
    let mut placed = Vec::new();
    let items = spec
        .get("items")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[]);
    for (i, item) in items.iter().enumerate() {
        let n = i + 1;
        // `{id, sync: true}` refreshes an existing instance from its source file, then applies the
        // fields given in the item (name, position, rotation, overrides) in the same call.
        if item.get("sync").and_then(Value::as_bool).unwrap_or(false) {
            let id = item
                .get("id")
                .and_then(Value::as_u64)
                .ok_or_else(|| format!("item {n}: sync needs the “id” of the instance"))?
                as u32;
            assembly::execute(&mut asm, "instance.sync", &json!({"id": id}))
                .map_err(|e| format!("item {n}: {e}"))?;
            let mut set = serde_json::Map::new();
            set.insert("id".into(), json!(id));
            for key in ["name", "position", "rotation"] {
                if let Some(v) = item.get(key) {
                    set.insert(key.into(), v.clone());
                }
            }
            if let Some(ov) = item
                .get("overrides")
                .and_then(Value::as_object)
                .filter(|o| !o.is_empty())
            {
                for (key, v) in ov {
                    set.insert(key.clone(), v.clone());
                }
            }
            if set.len() > 1 {
                assembly::execute(&mut asm, "instance.set", &Value::Object(set))
                    .map_err(|e| format!("item {n}: {e}"))?;
            }
            let instance = asm.instance(id).map_err(|e| format!("item {n}: {e}"))?;
            placed.push(json!({
                "id": id,
                "name": instance.name,
                "path": instance.source.path,
                "position": instance.position,
                "rotation": instance.rotation,
                "synced": true,
            }));
            continue;
        }
        let module_path = if let Some(p) = item.get("path").and_then(Value::as_str) {
            let p = std::path::PathBuf::from(p);
            if !p.is_file() {
                return Err(format!("item {n}: no such part file: {}", p.display()));
            }
            p
        } else if let Some(t) = item.get("template").and_then(Value::as_str) {
            let name = item.get("name").and_then(Value::as_str).unwrap_or(t);
            let p = match item.get("module_path").and_then(Value::as_str) {
                Some(p) => std::path::PathBuf::from(p),
                None => dir.join("parts").join(format!("{}.cabprt", slug(name))),
            };
            let rebuild = item
                .get("rebuild")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            if rebuild || !p.is_file() {
                let material = item.get("material").and_then(Value::as_str);
                let overrides = item.get("overrides").cloned().unwrap_or_else(|| json!({}));
                template_build(t, &p, material, &overrides)
                    .map_err(|e| format!("item {n} ({t}): {e}"))?;
            }
            p
        } else {
            return Err(format!(
                "item {n}: give a “path” to a .cabprt or a “template” preset"
            ));
        };
        let name = item.get("name").and_then(Value::as_str);
        let pos = position(item.get("position")).unwrap_or([0.0; 3]);
        let rotation = item.get("rotation").and_then(Value::as_f64).unwrap_or(0.0);
        let id = asm
            .add(&module_path, name, pos, rotation)
            .map_err(|e| format!("item {n}: {e}"))?;
        if let Some(ov) = item
            .get("overrides")
            .filter(|v| v.as_object().is_some_and(|o| !o.is_empty()))
        {
            let mut set = ov.clone();
            if let Some(o) = set.as_object_mut() {
                o.insert("id".into(), json!(id));
            }
            assembly::execute(&mut asm, "instance.set", &set)
                .map_err(|e| format!("item {n}: {e}"))?;
        }
        if let Some(next) = item.get("next_to") {
            let to = next
                .get("id")
                .and_then(Value::as_u64)
                .ok_or_else(|| format!("item {n}: next_to.id is required"))?;
            let side = next.get("side").and_then(Value::as_str).unwrap_or("right");
            let gap = next.get("gap").and_then(Value::as_f64).unwrap_or(0.0);
            assembly::execute(
                &mut asm,
                "instance.join",
                &json!({"id": id, "to": to, "side": side, "gap": gap}),
            )
            .map_err(|e| format!("item {n}: {e}"))?;
        }
        let instance = asm.instance(id)?;
        placed.push(json!({
            "id": id,
            "name": instance.name,
            "path": module_path.display().to_string(),
            "position": instance.position,
            "rotation": instance.rotation,
        }));
    }
    let commands = spec
        .get("commands")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[]);
    for (i, c) in commands.iter().enumerate() {
        let cmd = c
            .get("command")
            .and_then(Value::as_str)
            .ok_or_else(|| format!("command {}: “command” is required", i + 1))?;
        assembly::execute(&mut asm, cmd, c.get("params").unwrap_or(&json!({})))
            .map_err(|e| format!("{cmd}: {e}"))?;
    }
    ensure_parent(path)?;
    crate::write(path, asm.save()).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(json!({
        "path": path.display().to_string(),
        "items": placed,
        "instances": asm.instances.len(),
        "parts": asm.parts()?.len(),
    }))
}

/// Compact scene of a document: the instances with their bounds and groups of a project, or
/// the parts and materials of a part document.
pub fn scene(path: &Path) -> Result<Value, String> {
    let text = read(path)?;
    if path
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case(design::PROJECT_EXT))
    {
        let mut asm = Assembly::load(&text)?;
        asm.set_base_dir(path.parent().map(Path::to_path_buf));
        let mut instances = Vec::new();
        for i in &asm.instances {
            instances.push(json!({
                "id": i.id,
                "name": i.name,
                "position": i.position,
                "rotation": i.rotation,
                "visible": i.visible,
                "source": i.source.path,
                "bounds": bounds_json(i.bounds()?),
                "materials": i.materials(),
            }));
        }
        let groups: Vec<Value> = asm
            .groups
            .iter()
            .map(|g| json!({"id": g.id, "name": g.name, "members": g.members}))
            .collect();
        Ok(json!({
            "path": path.display().to_string(),
            "kind": "project",
            "name": asm.name,
            "client": asm.client,
            "units": "mm",
            "instances": instances,
            "groups": groups,
            "bounds": bounds_json(asm.bounds()?),
            "counts": {
                "instances": asm.instances.len(),
                "walls": asm.walls.len(),
                "floors": asm.floors.len(),
                "groups": asm.groups.len(),
            },
        }))
    } else {
        let project = Project::load(&text)?;
        let parts = design::build(&project)?;
        Ok(json!({
            "path": path.display().to_string(),
            "kind": "part",
            "name": project.name,
            "units": "mm",
            "parts": parts.len(),
            "cabinets": project.cabinets.len(),
            "materials": project.materials.iter().map(|m| m.name.clone()).collect::<Vec<_>>(),
        }))
    }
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

    #[test]
    fn project_build_places_templates_in_a_row() {
        let _g = lock();
        library_material("Ops Board 5");
        let dir = scratch("project");
        let path = dir.join("kitchen.cabprj");
        let built = project_build(
            &path,
            &json!({
                "name": "Kitchen",
                "client": "Test",
                "items": [
                    {"template": "base_doors", "name": "Bajo puertas", "material": "Ops Board 5",
                     "overrides": {"width": 600.0}},
                    {"template": "base_drawers", "name": "Cajonera", "material": "Ops Board 5",
                     "next_to": {"id": 1, "side": "right", "gap": 0.0}}
                ],
                "commands": [
                    {"command": "group.add", "params": {"name": "Bajos", "members": [1, 2]}}
                ]
            }),
        )
        .unwrap();
        assert_eq!(built["instances"], 2);
        let items = built["items"].as_array().unwrap();
        assert_eq!(items[0]["id"], 1);
        assert_eq!(items[1]["id"], 2);
        // The second module sits right against the first one.
        let x0 = items[0]["position"][0].as_f64().unwrap();
        let x1 = items[1]["position"][0].as_f64().unwrap();
        assert!((x0 - 0.0).abs() < 1e-6, "{x0}");
        assert!(
            (x1 - 600.0).abs() < 1e-6,
            "the drawer base starts after the 600 door base: {x1}"
        );
        // Both module files were created next to the project.
        assert!(dir.join("parts").join("bajo-puertas.cabprt").is_file());
        assert!(dir.join("parts").join("cajonera.cabprt").is_file());

        let scene = scene(&path).unwrap();
        assert_eq!(scene["kind"], "project");
        assert_eq!(scene["instances"].as_array().unwrap().len(), 2);
        assert_eq!(scene["groups"][0]["name"], "Bajos");
        let size = scene["instances"][0]["bounds"]["size"].as_array().unwrap();
        assert!((size[0].as_f64().unwrap() - 600.0).abs() < 1.0);

        // Rebuilding reuses the module files and keeps the ids stable on an existing project.
        let again = project_build(&path, &json!({"items": [{"path": dir.join("parts").join("bajo-puertas.cabprt").display().to_string()}]})).unwrap();
        assert_eq!(again["instances"], 3);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// project_build places an item with rotation and syncs an existing instance from its edited
    /// source in one stateless call, keeping its overrides.
    #[test]
    fn project_build_rotates_items_and_syncs_existing_instances() {
        let _g = lock();
        library_material("Ops Board 8");
        let dir = scratch("project-sync");
        let path = dir.join("kitchen.cabprj");
        let module = dir.join("mod.cabprt");
        template_build("base_doors", &module, Some("Ops Board 8"), &json!({})).unwrap();
        let built = project_build(
            &path,
            &json!({
                "name": "Room",
                "items": [{
                    "path": module.display().to_string(), "name": "Left",
                    "rotation": 90.0, "overrides": {"width": 500.0}
                }]
            }),
        )
        .unwrap();
        assert_eq!(built["items"][0]["rotation"], 90.0);
        let scene = scene(&path).unwrap();
        assert_eq!(scene["instances"][0]["rotation"], 90.0);
        let rotated_width = scene["instances"][0]["bounds"]["size"][2].as_f64().unwrap();
        assert!(
            (rotated_width - 500.0).abs() < 1.0,
            "the 500 mm width runs along Z after the 90° turn: {rotated_width}"
        );
        // Edit the module on disk: add a shelf.
        part_build(
            &module,
            None,
            None,
            &[("shelf.add".into(), json!({"cabinet": 1, "height": 300.0}))],
            true,
        )
        .unwrap();
        let before = Assembly::load(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert!(
            before.instance(1).unwrap().snapshot.cabinets[0]
                .shelves
                .is_empty()
        );
        // Sync the instance in one call: snapshot refreshed, overrides kept, rotation and position set.
        let synced = project_build(
            &path,
            &json!({
                "items": [{
                    "id": 1, "sync": true, "rotation": 180.0,
                    "position": [0.0, 0.0, 100.0]
                }]
            }),
        )
        .unwrap();
        assert_eq!(synced["instances"], 1);
        assert_eq!(synced["items"][0]["synced"], true);
        assert_eq!(synced["items"][0]["rotation"], 180.0);
        let after = Assembly::load(&std::fs::read_to_string(&path).unwrap()).unwrap();
        let inst = after.instance(1).unwrap();
        assert_eq!(
            inst.snapshot.cabinets[0].shelves.len(),
            1,
            "the snapshot comes from the edited module file"
        );
        assert_eq!(inst.overrides.width, Some(500.0), "overrides kept");
        assert_eq!(inst.rotation, 180.0);
        assert_eq!(inst.position, [0.0, 0.0, 100.0]);
        // Sync without an id or with an unknown id is refused and leaves the file as it was.
        let before = std::fs::read_to_string(&path).unwrap();
        assert!(project_build(&path, &json!({"items": [{"sync": true}]})).is_err());
        assert!(project_build(&path, &json!({"items": [{"id": 99, "sync": true}]})).is_err());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), before);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn project_build_failure_leaves_the_file_alone() {
        let _g = lock();
        library_material("Ops Board 6");
        let dir = scratch("project-err");
        let path = dir.join("kitchen.cabprj");
        project_build(
            &path,
            &json!({"items": [{"template": "base_doors", "name": "One", "material": "Ops Board 6"}]}),
        )
        .unwrap();
        let before = std::fs::read_to_string(&path).unwrap();
        let err = project_build(
            &path,
            &json!({"items": [{"path": dir.join("missing.cabprt").display().to_string()}]}),
        )
        .unwrap_err();
        assert!(err.contains("no such part file"), "{err}");
        assert_eq!(std::fs::read_to_string(&path).unwrap(), before);
        assert!(
            project_build(&dir.join("kitchen.json"), &json!({})).is_err(),
            "a project is saved as .cabprj only"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn scene_of_a_part_lists_its_parts_and_materials() {
        let _g = lock();
        library_material("Ops Board 7");
        let dir = scratch("scene");
        let path = dir.join("base.cabprt");
        template_build("base_doors", &path, Some("Ops Board 7"), &json!({})).unwrap();
        let s = scene(&path).unwrap();
        assert_eq!(s["kind"], "part");
        assert_eq!(s["name"], "Base with doors");
        assert!(s["parts"].as_u64().unwrap() > 0);
        assert_eq!(s["materials"][0], "Ops Board 7");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
