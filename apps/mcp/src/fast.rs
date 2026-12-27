//! Path-addressed tools: they work without an open document, so they can run in parallel.
//!
//! Every file they write is guarded by the path lock of the shared state: two calls writing the
//! same file wait for each other, calls on different files go on together.

use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use cabinetcraft_core::i18n::t;
use cabinetcraft_core::job::{self, Job};
use cabinetcraft_core::{assembly, design, drawing_doc, ops, render_doc, write};

use super::{
    Shared, ToolResult, base64, ensure_parent, json_text, params_arg, render_front, render_iso,
    text,
};

fn arg<'a>(a: &'a Value, key: &str) -> Result<&'a str, String> {
    a.get(key)
        .and_then(Value::as_str)
        .ok_or_else(|| t(format!("the “{key}” parameter is required")))
}

/// The `source` path of a render, PDF or export call: when given, the call needs no open
/// document.
pub(super) fn source_arg(a: &Value) -> Option<&str> {
    a.get("source")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
}

/// `return: "path"` asks for the file path only, without the image in the reply.
fn path_only(a: &Value) -> Result<bool, String> {
    match a.get("return").and_then(Value::as_str) {
        None | Some("image") => Ok(false),
        Some("path") => Ok(true),
        Some(other) => Err(t(format!(
            "return must be \"image\" or \"path\", not “{other}”"
        ))),
    }
}

/// The tools that work on a path of their own. `None` — the call belongs to the open document.
pub(super) fn call(shared: &Shared, name: &str, a: &Value) -> Option<ToolResult> {
    match name {
        "catalog" => Some(Ok(json_text(cabinetcraft_core::design::catalog::all()))),
        "help" => Some(help(a)),
        "template_build" => Some(template_build(shared, a)),
        "part_build" => Some(part_build(shared, a)),
        "project_build" => Some(project_build(shared, a)),
        "scene" => Some(scene(a)),
        "render_photo" if source_arg(a).is_some() => Some(render_photo(
            a,
            Path::new(source_arg(a).unwrap_or_default()),
        )),
        "render_blood" | "render_blood_video" if source_arg(a).is_some() => Some(render_blood(
            a,
            Path::new(source_arg(a).unwrap_or_default()),
            name == "render_blood_video",
        )),
        "render_blender" | "render_blender_video" if source_arg(a).is_some() => {
            Some(render_blender(
                a,
                Path::new(source_arg(a).unwrap_or_default()),
                name == "render_blender_video",
            ))
        }
        "render_iso" if source_arg(a).is_some() => Some(render_view(name, a)),
        "render_front" if source_arg(a).is_some() => Some(render_view(name, a)),
        "document_pdf" if source_arg(a).is_some() => Some(
            Job::open(Path::new(source_arg(a).unwrap_or_default())).and_then(|job| {
                document_pdf(a, &job, Some(Path::new(source_arg(a).unwrap_or_default())))
            }),
        ),
        "export" if source_arg(a).is_some() => Some(
            Job::open(Path::new(source_arg(a).unwrap_or_default())).and_then(|job| export(a, &job)),
        ),
        _ => None,
    }
}

/// Command reference on demand: without `command` the command names by scope, with `command` its
/// parameters and help text (`scope` picks one when the name exists in more than one scope).
fn help(a: &Value) -> ToolResult {
    let scopes: [(&str, &[(&str, &str)]); 4] = [
        ("design", design::COMMANDS),
        ("assembly", assembly::COMMANDS),
        ("drawing", drawing_doc::COMMANDS),
        ("render", render_doc::COMMANDS),
    ];
    let scope_arg = a.get("scope").and_then(Value::as_str);
    if let Some(scope) = scope_arg
        && !scopes.iter().any(|(s, _)| *s == scope)
    {
        return Err(t(format!(
            "unknown scope “{scope}”: use design, assembly, drawing or render"
        )));
    }
    let Some(command) = a.get("command").and_then(Value::as_str) else {
        let mut out = serde_json::Map::new();
        for (scope, list) in scopes {
            if scope_arg.is_some_and(|s| s != scope) {
                continue;
            }
            out.insert(
                scope.into(),
                Value::Array(list.iter().map(|(name, _)| json!(name)).collect()),
            );
        }
        return Ok(json_text(json!({ "commands": out })));
    };
    let mut matches = Vec::new();
    for (scope, list) in scopes {
        if scope_arg.is_some_and(|s| s != scope) {
            continue;
        }
        if let Some((name, help)) = list.iter().find(|(name, _)| *name == command) {
            matches.push(json!({ "scope": scope, "command": name, "help": help }));
        }
    }
    if matches.is_empty() {
        return Err(t(format!(
            "unknown command “{command}”: call help with no arguments for the command names"
        )));
    }
    Ok(json_text(json!({ "matches": matches })))
}

fn template_build(shared: &Shared, a: &Value) -> ToolResult {
    let path = PathBuf::from(arg(a, "path")?);
    let source = arg(a, "template")?;
    let material = a.get("material").and_then(Value::as_str);
    let overrides = a.get("overrides").cloned().unwrap_or_else(|| json!({}));
    let lock = shared.paths.lock(&path);
    let _guard = lock.lock().unwrap_or_else(|e| e.into_inner());
    let out = ops::template_build(source, &path, material, &overrides)?;
    Ok(json_text(out))
}

fn part_build(shared: &Shared, a: &Value) -> ToolResult {
    let path = PathBuf::from(arg(a, "path")?);
    let base = a.get("base").and_then(Value::as_str).map(PathBuf::from);
    let name = a.get("name").and_then(Value::as_str);
    let check = a.get("check").and_then(Value::as_bool).unwrap_or(true);
    let commands = commands_arg(a)?;
    let lock = shared.paths.lock(&path);
    let _guard = lock.lock().unwrap_or_else(|e| e.into_inner());
    let out = ops::part_build(&path, base.as_deref(), name, &commands, check)?;
    Ok(json_text(out))
}

fn project_build(shared: &Shared, a: &Value) -> ToolResult {
    let path = PathBuf::from(arg(a, "path")?);
    let lock = shared.paths.lock(&path);
    let _guard = lock.lock().unwrap_or_else(|e| e.into_inner());
    let out = ops::project_build(&path, a)?;
    Ok(json_text(out))
}

fn scene(a: &Value) -> ToolResult {
    let path = PathBuf::from(arg(a, "path")?);
    Ok(json_text(ops::scene(&path)?))
}

/// A list of `{command, params}` pairs.
fn commands_arg(a: &Value) -> Result<Vec<(String, Value)>, String> {
    let Some(list) = a.get("commands") else {
        return Ok(Vec::new());
    };
    let list = list
        .as_array()
        .ok_or_else(|| t("“commands” must be a list of {command, params}"))?;
    let mut out = Vec::with_capacity(list.len());
    for (i, c) in list.iter().enumerate() {
        let cmd = c
            .get("command")
            .and_then(Value::as_str)
            .ok_or_else(|| t(format!("command {}: “command” is required", i + 1)))?;
        let params = c.get("params").cloned().unwrap_or_else(|| json!({}));
        out.push((cmd.to_string(), params));
    }
    Ok(out)
}

/// The two renders of the part model as PNG, from the parts of `job`.
pub(super) fn render_view(name: &str, a: &Value) -> ToolResult {
    let source = source_arg(a).ok_or_else(|| t("the “source” parameter is required"))?;
    let job = Job::open(Path::new(source))?;
    render_view_job(name, a, &job)
}

/// `render_front` / `render_iso` on the parts of `job`; `path` writes the PNG there and
/// `return: "path"` answers with the path only.
pub(super) fn render_view_job(name: &str, a: &Value, job: &Job) -> ToolResult {
    let parts = job::parts(job)?;
    let out_path = a.get("path").and_then(Value::as_str).map(PathBuf::from);
    let only_path = path_only(a)?;
    if only_path && out_path.is_none() {
        return Err(t("return \"path\" needs “path”: where to write the PNG"));
    }
    let png = if name == "render_front" {
        let width = a
            .get("width")
            .and_then(Value::as_u64)
            .unwrap_or(800)
            .clamp(100, 4000) as u32;
        let doors = a.get("doors").and_then(Value::as_bool).unwrap_or(true);
        render_front(&parts, width, doors)?
    } else {
        let width = a
            .get("width")
            .and_then(Value::as_u64)
            .unwrap_or(900)
            .clamp(100, 4000) as u32;
        let doors = a.get("doors").and_then(Value::as_bool).unwrap_or(true);
        render_iso(&parts, width, doors)?
    };
    if let Some(out) = out_path {
        ensure_parent(&out)?;
        write(&out, &png).map_err(|e| format!("{}: {e}", out.display()))?;
        if only_path {
            return Ok(text(t(format!("Render: {}", out.display()))));
        }
        return Ok(vec![
            json!({"type": "image", "data": base64(&png), "mimeType": "image/png"}),
            json!({"type": "text", "text": t(format!("Render: {}", out.display()))}),
        ]);
    }
    Ok(vec![
        json!({"type": "image", "data": base64(&png), "mimeType": "image/png"}),
    ])
}

/// `render_photo` of the file `source` (saved on disk), closed or open.
pub(super) fn render_photo(a: &Value, source: &Path) -> ToolResult {
    let out = PathBuf::from(arg(a, "path")?);
    let width = a
        .get("width")
        .and_then(Value::as_u64)
        .unwrap_or(1600)
        .clamp(320, 4000) as u32;
    let height = a
        .get("height")
        .and_then(Value::as_u64)
        .unwrap_or(1000)
        .clamp(200, 4000) as u32;
    let open = a.get("open").and_then(Value::as_bool).unwrap_or(false);
    let view = a
        .get("view")
        .and_then(Value::as_str)
        .unwrap_or("three_quarter");
    let mut options = cabinetcraft_cli::render::RenderOptions {
        width,
        height,
        ..Default::default()
    };
    match view {
        "" | "three_quarter" => {}
        "front" => options.front = true,
        other => {
            return Err(t(format!("unknown view “{other}”: three_quarter or front")));
        }
    }
    if let Some(ss) = a.get("supersample").and_then(Value::as_u64) {
        options.supersample = Some(ss.clamp(1, 8) as u32);
    }
    if open {
        options.open_doors = 1.0;
        options.open_drawers = 1.0;
    }
    ensure_parent(&out)?;
    cabinetcraft_cli::render::run_source(source, &out, &options)?;
    if path_only(a)? {
        return Ok(text(t(format!("Render: {}", out.display()))));
    }
    let png = std::fs::read(&out).map_err(|e| format!("{}: {e}", out.display()))?;
    Ok(vec![
        json!({"type": "image", "data": base64(&png), "mimeType": "image/png"}),
        json!({"type": "text", "text": t(format!("Render: {}", out.display()))}),
    ])
}

/// `render_blood` / `render_blood_video` of the saved file `source` through the external
/// Bloodshot worker (configured with `CABINETCRAFT_BLOODSHOT` or `render.blood.command`).
pub(super) fn render_blood(a: &Value, source: &Path, video: bool) -> ToolResult {
    let out = PathBuf::from(arg(a, "path")?);
    let defaults = cabinetcraft_core::blood::RenderDefaults::from_source(source)?;
    let width = a
        .get("width")
        .and_then(Value::as_u64)
        .map(|v| v.clamp(320, 8192) as u32)
        .unwrap_or(defaults.width);
    let height = a
        .get("height")
        .and_then(Value::as_u64)
        .map(|v| v.clamp(200, 8192) as u32)
        .unwrap_or(defaults.height);
    let view = match a.get("view").and_then(Value::as_str) {
        Some(text) => cabinetcraft_core::blood::BloodView::parse(text)?,
        None => defaults.view,
    };
    let open = a
        .get("open")
        .and_then(Value::as_bool)
        .unwrap_or(defaults.open);
    let samples = a
        .get("samples")
        .and_then(Value::as_u64)
        .map(|v| v.clamp(1, 4096) as u32);
    let video_options = if video {
        let duration = a.get("duration").and_then(Value::as_f64).unwrap_or(5.0);
        let fps = a
            .get("fps")
            .and_then(Value::as_u64)
            .map(|v| v.clamp(1, 240) as u32)
            .unwrap_or(30);
        let movement = match a.get("move").and_then(Value::as_str) {
            Some(text) => cabinetcraft_core::blood::BloodMove::parse(text)?,
            None => cabinetcraft_core::blood::BloodMove::Orbit,
        };
        Some(cabinetcraft_core::blood::VideoOptions {
            duration,
            fps,
            movement,
        })
    } else {
        None
    };
    let request = cabinetcraft_core::blood::RenderRequest {
        source: defaults.source,
        output: out.clone(),
        width,
        height,
        view,
        open,
        samples,
        video: video_options,
    };
    ensure_parent(&out)?;
    let result = cabinetcraft_core::blood::render(&request)?;
    if video {
        let mut meta = result.metadata();
        if let Some(v) = &request.video {
            meta["duration"] = json!(v.duration);
            meta["fps"] = json!(v.fps);
            meta["move"] = json!(v.movement.as_str());
        }
        return Ok(json_text(meta));
    }
    if path_only(a)? {
        return Ok(text(t(format!("Render: {}", out.display()))));
    }
    let png = std::fs::read(&out).map_err(|e| format!("{}: {e}", out.display()))?;
    Ok(vec![
        json!({"type": "image", "data": base64(&png), "mimeType": "image/png"}),
        json!({"type": "text", "text": t(format!("Render: {}", out.display()))}),
    ])
}

/// `render_blender` / `render_blender_video` of the saved file `source` through the external
/// Blender Cycles sidecar (CABINETCRAFT_BLENDER or render.blender.command, auto-detected).
pub(super) fn render_blender(a: &Value, source: &Path, video: bool) -> ToolResult {
    let out = PathBuf::from(arg(a, "path")?);
    let defaults = cabinetcraft_core::blender::RenderDefaults::from_source(source)?;
    let draft = a.get("preset").and_then(Value::as_str) == Some("draft");
    let default_dims = match (video, draft) {
        (false, false) => (
            defaults.width,
            defaults.height,
            cabinetcraft_core::blender::FINAL_SAMPLES,
        ),
        (false, true) => (
            cabinetcraft_core::blender::DRAFT_WIDTH,
            cabinetcraft_core::blender::DRAFT_HEIGHT,
            cabinetcraft_core::blender::DRAFT_SAMPLES,
        ),
        (true, false) => (
            cabinetcraft_core::blender::FINAL_VIDEO_WIDTH,
            cabinetcraft_core::blender::FINAL_VIDEO_HEIGHT,
            cabinetcraft_core::blender::FINAL_VIDEO_SAMPLES,
        ),
        (true, true) => (
            cabinetcraft_core::blender::DRAFT_VIDEO_WIDTH,
            cabinetcraft_core::blender::DRAFT_VIDEO_HEIGHT,
            cabinetcraft_core::blender::DRAFT_VIDEO_SAMPLES,
        ),
    };
    let width = a
        .get("width")
        .and_then(Value::as_u64)
        .map(|v| v.clamp(320, 8192) as u32)
        .unwrap_or(default_dims.0);
    let height = a
        .get("height")
        .and_then(Value::as_u64)
        .map(|v| v.clamp(200, 8192) as u32)
        .unwrap_or(default_dims.1);
    let view = match a.get("view").and_then(Value::as_str) {
        Some(text) => cabinetcraft_core::blender::BlenderView::parse(text)?,
        None => defaults.view,
    };
    let staging = match a.get("staging").and_then(Value::as_str) {
        Some(text) => Some(cabinetcraft_core::blender::BlenderStaging::parse(text)?),
        None => None,
    };
    let open = a
        .get("open")
        .and_then(Value::as_bool)
        .unwrap_or(defaults.open);
    let samples = a
        .get("samples")
        .and_then(Value::as_u64)
        .map(|v| v.clamp(1, 4096) as u32)
        .or(Some(default_dims.2));
    let video_options = if video {
        let duration = a
            .get("duration")
            .and_then(Value::as_f64)
            .unwrap_or(cabinetcraft_core::blender::VIDEO_DURATION);
        let fps = a
            .get("fps")
            .and_then(Value::as_u64)
            .map(|v| v.clamp(1, 240) as u32)
            .unwrap_or(cabinetcraft_core::blender::VIDEO_FPS);
        let movement = match a.get("move").and_then(Value::as_str) {
            Some(text) => cabinetcraft_core::blood::BloodMove::parse(text)?,
            None => cabinetcraft_core::blood::BloodMove::Orbit,
        };
        Some(cabinetcraft_core::blood::VideoOptions {
            duration,
            fps,
            movement,
        })
    } else {
        None
    };
    let request = cabinetcraft_core::blender::RenderRequest {
        source: defaults.source,
        output: out.clone(),
        width,
        height,
        view,
        open,
        samples,
        staging,
        video: video_options,
    };
    ensure_parent(&out)?;
    let result = cabinetcraft_core::blender::render(&request)?;
    if video {
        let mut meta = result.metadata();
        if let Some(v) = &request.video {
            meta["duration"] = json!(v.duration);
            meta["fps"] = json!(v.fps);
            meta["move"] = json!(v.movement.as_str());
        }
        return Ok(json_text(meta));
    }
    if path_only(a)? {
        return Ok(text(t(format!("Render: {}", out.display()))));
    }
    let png = std::fs::read(&out).map_err(|e| format!("{}: {e}", out.display()))?;
    Ok(vec![
        json!({"type": "image", "data": base64(&png), "mimeType": "image/png"}),
        json!({"type": "text", "text": t(format!("Render: {}", out.display()))}),
    ])
}

/// `document_pdf`: the printable document of `job`. `file` is the saved source when there is
/// one — the views are rendered from it when `renders` was not given.
pub(super) fn document_pdf(a: &Value, job: &Job, file: Option<&Path>) -> ToolResult {
    let path = PathBuf::from(arg(a, "path")?);
    let client = a
        .get("client")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    let pages = match a.get("pages").and_then(Value::as_str) {
        Some(list) => cabinetcraft_core::document::Pages::parse(list)?,
        None => cabinetcraft_core::document::Pages::default(),
    };
    let mut renders: Vec<PathBuf> = a
        .get("renders")
        .and_then(Value::as_array)
        .map(|list| {
            list.iter()
                .filter_map(|v| v.as_str())
                .map(PathBuf::from)
                .collect()
        })
        .unwrap_or_default();
    // Without pictures, render the two views from the saved file: the document is the same the
    // CLI writes (cover, views, plans, maps).
    if pages.renders
        && renders.len() < 2
        && let Some(file) = file
    {
        renders = cabinetcraft_cli::document_renders(&file.to_string_lossy());
    }
    let options = cabinetcraft_core::document::Options {
        client,
        pages,
        renders,
    };
    let data = cabinetcraft_core::document::pdf(job, &options)?;
    ensure_parent(&path)?;
    write(&path, data).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(text(t(format!("Document: {}", path.display()))))
}

/// `export`: save one document kind of `job` at `path`.
pub(super) fn export(a: &Value, job: &Job) -> ToolResult {
    let path = PathBuf::from(arg(a, "path")?);
    let p = params_arg(a)?;
    let kind = arg(a, "kind")?;
    let bytes = match kind {
        "cards_html" => {
            let engine = cabinetcraft_core::cut::engine_arg(a)?;
            let cuts = job::cut_with(engine, job, |m| job.params(m, p));
            job::document(job, &cuts).into_bytes()
        }
        "raskroy_xml" => cabinetcraft_core::raskroy::project_xml(&job.name, &job.panels, |m| {
            job.sheet(m, p.sheet)
        }),
        "spec_csv" => {
            cabinetcraft_core::report::spec_csv(&cabinetcraft_core::panel::spec(&job.panels))
                .into_bytes()
        }
        "smeta_csv" => cabinetcraft_core::report::materials_csv(&job.estimate(1.2)).into_bytes(),
        "drawings_html" => cabinetcraft_core::report::document_html(
            &job.name,
            &cabinetcraft_core::drawing::drawings(&job::parts(job)?, &job.name),
            "",
        )
        .into_bytes(),
        "b3d" => cabinetcraft_core::export::b3d(
            job.project
                .as_ref()
                .ok_or_else(|| t("b3d is written from your own project: open or import one"))?,
        )?,
        "obj" => {
            let scene = cabinetcraft_core::scene_export::Scene::from_job(job)?;
            ensure_parent(&path)?;
            cabinetcraft_core::obj::save_scene(&path, &scene)?;
            return Ok(text(t(format!("Saved: {}", path.display()))));
        }
        "gltf" | "glb" => {
            let scene = cabinetcraft_core::scene_export::Scene::from_job(job)?;
            ensure_parent(&path)?;
            cabinetcraft_core::gltf::save(&path, &scene)?;
            return Ok(text(t(format!("Saved: {}", path.display()))));
        }
        k => return Err(t(format!("unknown document kind “{k}”"))),
    };
    ensure_parent(&path)?;
    write(&path, bytes).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(text(t(format!("Saved: {}", path.display()))))
}
