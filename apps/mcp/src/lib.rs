//! CabinetCraft MCP server: JSON-RPC 2.0 over stdio, one message per line.
//! An AI agent designs furniture with the same commands as the window and the CLI (`Session::execute`).

// The tool list is one large `json!` literal.
#![recursion_limit = "256"]

use std::io::{BufRead, Write};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, mpsc};

use cabinetcraft_core::assembly::{self, Assembly};
use cabinetcraft_core::design::{self, Kind, Project, Session};
use cabinetcraft_core::drawing_doc;
use cabinetcraft_core::i18n::t;
use cabinetcraft_core::job::{self, Job};
use cabinetcraft_core::nest::Params;
use cabinetcraft_core::panel;
use cabinetcraft_core::partlib;
use cabinetcraft_core::render_doc;
use serde_json::{Value, json};

mod fast;

const PROTOCOL: &str = "2025-06-18";

/// Serve MCP over stdin/stdout until the client goes away.
///
/// A small pool of workers handles the requests. The tools that work on a path of their own —
/// `template_build`, `part_build`, `project_build`, `scene`, and render, PDF and export with
/// `source` — run together; the tools of the open document take the server one at a time, and
/// two writes to the same file wait for each other. JSON-RPC matches replies by `id`, so they
/// may come back in any order.
pub fn serve() {
    let shared = Arc::new(Shared {
        server: Mutex::new(Server::default()),
        paths: PathLocks::default(),
        out: Mutex::new(std::io::stdout()),
    });
    let workers = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(2)
        .clamp(2, 8);
    let mut senders = Vec::with_capacity(workers);
    let mut handles = Vec::with_capacity(workers);
    for _ in 0..workers {
        let (tx, rx) = mpsc::channel::<String>();
        let shared = Arc::clone(&shared);
        handles.push(std::thread::spawn(move || {
            for line in rx {
                let Some(reply) = handle_line(&shared, &line) else {
                    continue;
                };
                let mut out = shared.out.lock().unwrap_or_else(|e| e.into_inner());
                // Write error — the client is gone, stop this worker.
                if writeln!(out, "{reply}").and_then(|_| out.flush()).is_err() {
                    break;
                }
            }
        }));
        senders.push(tx);
    }
    let stdin = std::io::stdin();
    for (i, line) in stdin.lock().lines().enumerate() {
        let Ok(line) = line else { break };
        if line.trim().is_empty() {
            continue;
        }
        let _ = senders[i % senders.len()].send(line);
    }
    drop(senders);
    for handle in handles {
        let _ = handle.join();
    }
}

/// State shared by the workers.
struct Shared {
    /// The server of the open document: one request at a time.
    server: Mutex<Server>,
    /// One lock per file path for the path-addressed tools.
    paths: PathLocks,
    out: Mutex<std::io::Stdout>,
}

/// Per-path locks: two calls writing the same file wait for each other; different files go on.
#[derive(Default)]
struct PathLocks {
    locks: Mutex<std::collections::HashMap<PathBuf, Arc<Mutex<()>>>>,
}

impl PathLocks {
    /// The lock of `path`, created on first use. Relative paths are resolved against the
    /// current directory and the parent folder is canonicalized, so `a/../b` and `b` meet.
    fn lock(&self, path: &std::path::Path) -> Arc<Mutex<()>> {
        let abs = if path.is_absolute() {
            path.to_path_buf()
        } else {
            std::env::current_dir()
                .map(|d| d.join(path))
                .unwrap_or_else(|_| path.to_path_buf())
        };
        let key = match (abs.parent(), abs.file_name()) {
            (Some(parent), Some(name)) => match std::fs::canonicalize(parent) {
                Ok(dir) => dir.join(name),
                Err(_) => abs.clone(),
            },
            _ => abs.clone(),
        };
        let mut locks = self.locks.lock().unwrap_or_else(|e| e.into_inner());
        Arc::clone(locks.entry(key).or_default())
    }
}

/// One request line in, one reply line out (or none for a notification).
fn handle_line(shared: &Shared, line: &str) -> Option<String> {
    let msg: Value = match serde_json::from_str(line) {
        Ok(msg) => msg,
        Err(e) => {
            return Some(
                json!({"jsonrpc": "2.0", "id": null, "error": {"code": -32700, "message": e.to_string()}})
                    .to_string(),
            );
        }
    };
    // Notifications (no id) need no response.
    let id = msg.get("id")?.clone();
    let method = msg.get("method").and_then(Value::as_str).unwrap_or("");
    let params = msg.get("params").cloned().unwrap_or(json!({}));
    let result = match method {
        "initialize" => Ok(json!({
            "protocolVersion": params.get("protocolVersion").and_then(Value::as_str).unwrap_or(PROTOCOL),
            "capabilities": {"tools": {}},
            "serverInfo": {"name": "cabinetcraft", "version": env!("CARGO_PKG_VERSION")},
            "instructions": "Cabinet furniture design and sheet cutting. Call catalog once at the start for the board materials, edge bandings, hardware, methods, mounts and templates of the libraries; call help for the command names and their parameters. \
                             First add a material (material.add) and an edge banding (edge.add), \
                             then a cabinet (cabinet.add), shelves and partitions. Check the result with render_front, parts, cut. \
                             A whole room of several parts is a project document: preface files with template_build/part_build and project_build by path, or assembly_new/assembly_open (.cabprj) with assembly_command. \
                             The *_build and scene tools work without an open document and can run in parallel on different files."
        })),
        "ping" => Ok(json!({})),
        "tools/list" => Ok(json!({"tools": tools()})),
        "tools/call" => {
            let name = params.get("name").and_then(Value::as_str).unwrap_or("");
            let args = params.get("arguments").cloned().unwrap_or(json!({}));
            Ok(match call_tool(shared, name, &args) {
                Ok(content) => json!({"content": content}),
                // Messages from the project come in English; translated here if Russian is on.
                Err(e) => json!({"content": text(t(&e)), "isError": true}),
            })
        }
        _ => Err(json!({"code": -32601, "message": format!("unknown method {method}")})),
    };
    Some(match result {
        Ok(r) => json!({"jsonrpc": "2.0", "id": id, "result": r}).to_string(),
        Err(e) => json!({"jsonrpc": "2.0", "id": id, "error": e}).to_string(),
    })
}

/// Runs a tool: the path-addressed ones by themselves, the rest on the open document.
fn call_tool(shared: &Shared, name: &str, args: &Value) -> ToolResult {
    if let Some(r) = fast::call(shared, name, args) {
        return r;
    }
    let mut server = shared.server.lock().unwrap_or_else(|e| e.into_inner());
    server.call(name, args)
}

struct Server {
    session: Option<Session>,
    /// An open Bazis model (read-only) or a set of parts built from a project.
    job: Job,
    path: Option<PathBuf>,
    /// Connected to an open window: commands go to its tab, reads come from its copy.
    live: Option<cabinetcraft_core::live::Client>,
    /// An open project document (`.cabprj`): it owns the part commands while it is open.
    assembly: Option<Assembly>,
    /// Where the project document was opened from or last saved to.
    assembly_path: Option<PathBuf>,
}

impl Default for Server {
    fn default() -> Self {
        let p = Project::new(&cabinetcraft_core::i18n::t("New project"));
        Server {
            job: Job::from_project(p.clone()),
            session: Some(Session::new(p)),
            path: None,
            live: None,
            assembly: None,
            assembly_path: None,
        }
    }
}

/// Tool response: MCP content and an error flag.
type ToolResult = Result<Vec<Value>, String>;

fn text(s: impl Into<String>) -> Vec<Value> {
    vec![json!({"type": "text", "text": s.into()})]
}

fn tools() -> Value {
    json!([
        {"name": "window_connect", "description": "Connect to the open CabinetCraft window: from then on command, run_script and project_save change the project in the window's active tab (the user sees it at once, Ctrl+Z in the window undoes it), and parts, cut, render_*, export read it. project_new/open/import and assembly_new/open are unavailable until window_disconnect.",
         "inputSchema": {"type": "object", "properties": {}}},
        {"name": "window_disconnect", "description": "Disconnect from the window and work with your own copy of the project again.",
         "inputSchema": {"type": "object", "properties": {}}},
        {"name": "catalog", "description": "Every library in ONE read-only call, with no open document needed: board materials (material.library), edge bandings (edge.library), hardware catalogue (hardware.library), manufacturing methods (method.list), mount types (mount.list) and furniture templates (template.list), as {materials, edges, hardware, methods, mounts, templates}. Call it once at the start of a design instead of reading each library separately; it can run in parallel with other file tools.",
         "inputSchema": {"type": "object", "properties": {}}},
        {"name": "help", "description": "Command reference on demand, read-only and without an open document: without arguments returns the command names by scope (design, assembly, drawing, render); with command returns {matches: [{scope, command, help}]} with the parameters of that command. scope picks one when a command name exists in more than one scope (cut.run, project.get, material.set, ...). Works in parallel with other file tools.",
         "inputSchema": {"type": "object", "properties": {
             "command": {"type": "string", "description": "command name, e.g. cabinet.add"},
             "scope": {"type": "string", "enum": ["design", "assembly", "drawing", "render"]}}}},
        {"name": "project_new", "description": "Create an empty part document (.cabprt): one product with its materials and edge banding. For several parts in a room use assembly_new.",
         "inputSchema": {"type": "object", "properties": {"name": {"type": "string"}}, "required": ["name"]}},
        {"name": "project_open", "description": "Open a part document .cabprt (editable) or a Bazis model .b3d/.fr3d (read-only). A project document .cabprj opens with assembly_open; only one document is open at a time.",
         "inputSchema": {"type": "object", "properties": {"path": {"type": "string"}}, "required": ["path"]}},
        {"name": "project_import", "description": "Open a Bazis .b3d model as your own project: its boards become free parts you can edit (panel.set, panel.remove) and add cabinets to.",
         "inputSchema": {"type": "object", "properties": {"path": {"type": "string"}}, "required": ["path"]}},
        {"name": "project_save", "description": "Save the part document to .cabprt. Without path — to the file it was opened from.",
         "inputSchema": {"type": "object", "properties": {"path": {"type": "string"}}}},
        {"name": "template_build", "description": "Create a part file (.cabprt) by path from a template.list preset (template: the preset id) or by copying a library part (template: the path of a .cabprt). Works without an open document and can run in parallel with other file tools. overrides are merged over the preset's add parameters (width, height, depth, doors, drawers, door_material, edge, ...). Returns {path, name, parts}.",
         "inputSchema": {"type": "object", "properties": {
             "template": {"type": "string", "description": "a template.list id or the path of a .cabprt to copy"},
             "path": {"type": "string", "description": "where to write the .cabprt"},
             "material": {"type": "string", "description": "board material from the material library"},
             "overrides": {"type": "object", "description": "fields that override the preset"}}, "required": ["template", "path"]}},
        {"name": "part_build", "description": "Build or edit a part file (.cabprt) by path: open it (or start from base, or a new document named name), run commands in order and save it atomically. A failing command names itself and leaves the file as it was. check adds the model warnings to the summary. Works without an open document and can run in parallel with other file tools.",
         "inputSchema": {"type": "object", "properties": {
             "path": {"type": "string", "description": "the .cabprt to build or edit"},
             "base": {"type": "string", "description": "a .cabprt to start from when path does not exist"},
             "name": {"type": "string", "description": "name of a new document"},
             "commands": {"type": "array", "items": {"type": "object", "properties": {"command": {"type": "string"}, "params": {"type": "object"}}}, "description": "commands in order: material.add, cabinet.add (accepts template), shelf.add, ..."},
             "check": {"type": "boolean", "description": "add the model warnings to the summary (yes by default)"}}, "required": ["path"]}},
        {"name": "project_build", "description": "Build or update a project document (.cabprj) by path from a list of modules in one call: each item is an existing part (path) or a template preset (template; its .cabprt is created at module_path, default parts/<name>.cabprt next to the project, unless the file exists), placed with position or next_to {id, side, gap}, with per-instance overrides. After the items, commands run on the assembly (group.add, run.countertop, run.plinth, wall.add, ...). Saved once at the end; a failure leaves the file as it was. Works without an open document and can run in parallel with other file tools.",
         "inputSchema": {"type": "object", "properties": {
             "path": {"type": "string", "description": "the .cabprj to build or update"},
             "name": {"type": "string", "description": "name of a new project"},
             "client": {"type": "string"},
             "items": {"type": "array", "items": {"type": "object", "properties": {
                 "path": {"type": "string", "description": "an existing .cabprt to place"},
                 "template": {"type": "string", "description": "a template.list preset to build and place"},
                 "module_path": {"type": "string", "description": "where the preset's .cabprt goes"},
                 "name": {"type": "string"}, "material": {"type": "string"},
                 "position": {"type": "array", "items": {"type": "number"}},
                 "next_to": {"type": "object", "properties": {"id": {"type": "integer"}, "side": {"type": "string", "enum": ["left", "right", "back", "front"]}, "gap": {"type": "number"}}},
                 "overrides": {"type": "object"}, "rebuild": {"type": "boolean"}}}},
             "commands": {"type": "array", "items": {"type": "object", "properties": {"command": {"type": "string"}, "params": {"type": "object"}}}}}, "required": ["path"]}},
        {"name": "scene", "description": "Compact scene of a document on disk: a project (.cabprj) with every instance (position, rotation, bounds, source, materials), groups and total bounds, or a part (.cabprt) with its part count and materials. Works without an open document.",
         "inputSchema": {"type": "object", "properties": {"path": {"type": "string"}}, "required": ["path"]}},
        {"name": "assembly_new", "description": "Create a project document (.cabprj): several placed parts, the room (walls, floors), the cut workspace and the estimate. Parts are placed as frozen snapshots of their .cabprt files with assembly_command instance.add. The open part document is closed.",
         "inputSchema": {"type": "object", "properties": {"name": {"type": "string"}, "client": {"type": "string"}}, "required": ["name"]}},
        {"name": "assembly_open", "description": "Open a project document (.cabprj): parts placed in the room, walls, floors, cut runs and the estimate. The open part document is closed.",
         "inputSchema": {"type": "object", "properties": {"path": {"type": "string"}}, "required": ["path"]}},
        {"name": "assembly_save", "description": "Save the project document to .cabprj. Without path — to the file it was opened from.",
         "inputSchema": {"type": "object", "properties": {"path": {"type": "string"}}}},
        {"name": "assembly_command", "description": "Run a command on the project document. Sizes in mm. The part file is never changed: an instance keeps an embedded snapshot, and instance.set changes only its overrides. Pass one {command, params} or a list in commands (run in order, all or nothing: a failure leaves the document as it was and names the failing command). instance.add accepts the instance.set overrides and next_to {id, side, gap} in the same call. Call help {scope: \"assembly\"} for the command names and parameters.",
         "inputSchema": {"type": "object", "properties": {
             "command": {"type": "string"}, "params": {"type": "object"},
             "commands": {"type": "array", "items": {"type": "object", "properties": {"command": {"type": "string"}, "params": {"type": "object"}}}}}}},
        {"name": "assembly_parts", "description": "The parts of the project document: No., name, material, cut length×width×thickness, owner (instance, wall or floor). summary returns only the counts and the parts per material.",
         "inputSchema": {"type": "object", "properties": {
             "summary": {"type": "boolean", "description": "counts and parts per material only"}}}},
        {"name": "assembly_status", "description": "Every placed part against its source .cabprt: snapshot (no file), current, changed on disk, missing or invalid.",
         "inputSchema": {"type": "object", "properties": {}}},
        {"name": "assembly_validate", "description": "Check the project document: overlapping instances and parts changed on disk.",
         "inputSchema": {"type": "object", "properties": {}}},
        {"name": "command", "description": "Run a command on the project. Sizes in mm. Cabinet axes: X right, Y up, Z towards the front. A change after which the product cannot be built is refused with an explanation. Pass one {command, params} or a list in commands (run in order as one undo step; a failure leaves the project as it was and names the failing command). dry_run validates and returns the result without changing the document. Call help {scope: \"design\"} for the command names and parameters.",
         "inputSchema": {"type": "object", "properties": {
             "command": {"type": "string"}, "params": {"type": "object"},
             "commands": {"type": "array", "items": {"type": "object", "properties": {"command": {"type": "string"}, "params": {"type": "object"}}}},
             "dry_run": {"type": "boolean", "description": "validate without changing the project"}}}},
        {"name": "parts", "description": "The parts list: No., name, material, cut length×width×thickness, edge banding. summary returns only the counts and the parts per material.",
         "inputSchema": {"type": "object", "properties": {
             "summary": {"type": "boolean", "description": "counts and parts per material only"}}}},
        {"name": "smeta", "description": "Material usage: boards (m²), edge banding (m) and hardware from Bazis models (pcs), like the Bazis estimate.",
         "inputSchema": {"type": "object", "properties": {}}},
        {"name": "budget", "description": "Estimate of the open document (a part or a project document): boards (m²), edge banding (m), hardware (pcs) and cutting (sheets) with prices, and the totals.",
         "inputSchema": {"type": "object", "properties": {}}},
        {"name": "cut", "description": "Nest the parts on sheets. Totals per material: sheets, % used, parts that did not fit.",
         "inputSchema": {"type": "object", "properties": {
             "sheet": {"type": "array", "items": {"type": "number"}, "description": "default sheet [length, width]"},
             "kerf": {"type": "number"}, "trim": {"type": "number"},
             "engine": {"type": "string", "enum": ["optimizer", "greedy"], "description": "nesting engine (default: optimizer)"}}}},
        {"name": "cut_history", "description": "The cut runs kept in the open document (a part or a project document) and the selected one.",
         "inputSchema": {"type": "object", "properties": {}}},
        {"name": "cut_run", "description": "Nest every part of the open document on sheets and keep the run in it: sheets, % used, parts that did not fit. A project document nests the placed instances, walls and floors.",
         "inputSchema": {"type": "object", "properties": {
             "sheet": {"type": "array", "items": {"type": "number"}, "description": "default sheet [length, width]"},
             "kerf": {"type": "number"}, "trim": {"type": "number"},
             "engine": {"type": "string", "enum": ["optimizer", "greedy"], "description": "nesting engine (default: optimizer)"},
             "name": {"type": "string", "description": "run name"}}}},
        {"name": "cut_select", "description": "Choose the kept cut run to export.",
         "inputSchema": {"type": "object", "properties": {"id": {"type": "integer"}}, "required": ["id"]}},
        {"name": "document_pdf", "description": "Write the printable document of the open model as PDF: cover with the client, the two views (closed and open, when given), the cutting maps (always), the illustrated despiece and the cut list. Lengths are printed in centimetres with one decimal.",
         "inputSchema": {"type": "object", "properties": {
             "path": {"type": "string", "description": "where to write the PDF"},
             "client": {"type": "string", "description": "printed on the cover"},
             "pages": {"type": "string", "description": "comma separated: portada, renders, planos; the cutting maps are always printed (all by default)"},
             "renders": {"type": "array", "items": {"type": "string"}, "description": "closed and open PNG pictures for the views sheet"},
             "source": {"type": "string", "description": ".cabprt or .cabprj to print instead of the open document; needs no open document"}}, "required": ["path"]}},
        {"name": "export", "description": "Save a document: cards_html (cutting maps and “Panels for production”), raskroy_xml (a BAZIS-Raskroy project), spec_csv, smeta_csv, b3d (a Bazis-Mebelshchik model from your project), drawings_html (assembly and part drawings with holes), obj (OBJ + MTL + copied textures + materials manifest, mm), gltf or glb (glTF 2.0 scene with PBR materials and instance hierarchy, metres).",
         "inputSchema": {"type": "object", "properties": {
             "kind": {"type": "string", "enum": ["cards_html", "raskroy_xml", "spec_csv", "smeta_csv", "b3d", "drawings_html", "obj", "gltf", "glb"]},
             "path": {"type": "string"},
             "engine": {"type": "string", "enum": ["optimizer", "greedy"], "description": "nesting engine of the cutting maps in cards_html (default: optimizer)"},
             "source": {"type": "string", "description": ".cabprt or .cabprj to export instead of the open document; needs no open document"}}, "required": ["kind", "path"]}},
        {"name": "render_iso", "description": "A 3D picture (PNG, axonometric from front-right-top) of the project or a Bazis model. source reads a .cabprt/.cabprj by path with no open document; path writes the PNG there; return \"path\" answers with the file path only.",
         "inputSchema": {"type": "object", "properties": {
             "width": {"type": "integer", "description": "picture width, pixels (900 by default)"},
             "doors": {"type": "boolean", "description": "draw doors and fronts (yes by default)"},
             "source": {"type": "string", "description": ".cabprt or .cabprj to draw instead of the open document"},
             "path": {"type": "string", "description": "where to write the PNG"},
             "return": {"type": "string", "enum": ["image", "path"], "description": "image inline (default) or the path only"}}}},
        {"name": "render_photo", "description": "A photorealistic PNG of the open document, rendered by the native helper: closed or open doors and drawers. The document must be saved. Writes the picture and returns it; return \"path\" answers with the path only, source renders a saved .cabprt/.cabprj by path with no open document.",
         "inputSchema": {"type": "object", "properties": {
             "path": {"type": "string", "description": "where to write the PNG"},
             "source": {"type": "string", "description": "a saved .cabprt or .cabprj to render instead of the open document"},
             "return": {"type": "string", "enum": ["image", "path"], "description": "image inline (default) or the path only"},
             "open": {"type": "boolean", "description": "open doors and drawers (closed by default)"},
             "view": {"type": "string", "enum": ["three_quarter", "front"], "description": "camera preset (three_quarter by default)"},
             "width": {"type": "integer", "description": "picture width, pixels (1600 by default)"},
             "height": {"type": "integer", "description": "picture height, pixels (1000 by default)"},
             "supersample": {"type": "integer", "description": "supersampling factor (helper default by default)"}}, "required": ["path"]}},
        {"name": "run_script", "description": "Run a Bazis script (BAZIS-Script, JavaScript) on the open project: Model, AddFrontPanel/AddHorizPanel/AddVertPanel, objects3d, panelOperations, fs (only in the script's folder). Changes are checked and applied as one undo step; on an error the model is unchanged.",
         "inputSchema": {"type": "object", "properties": {
             "source": {"type": "string", "description": "the script text"},
             "path": {"type": "string", "description": "or a path to a .js file; its folder is the sandbox for the script's files"}}}},
        {"name": "render_blood", "description": "A path-traced PNG still rendered by the external Bloodshot worker (configured with CABINETCRAFT_BLOODSHOT or render.blood.command in settings.json). The scene is exported to GLB and the worker is called with still --scene ... --out ... --width W --height H --view three_quarter|front [--open] [--samples N]. Same response as render_photo: inline image or return \"path\"; source renders a saved .cabprt/.cabprj/.cabredr by path with no open document.",
         "inputSchema": {"type": "object", "properties": {
             "path": {"type": "string", "description": "where to write the PNG"},
             "source": {"type": "string", "description": "a saved .cabprt, .cabprj or .cabredr to render instead of the open document"},
             "return": {"type": "string", "enum": ["image", "path"], "description": "image inline (default) or the path only"},
             "open": {"type": "boolean", "description": "open doors and drawers (closed by default)"},
             "view": {"type": "string", "enum": ["three_quarter", "front"], "description": "camera preset (three_quarter by default; a .cabredr camera supplies it when present)"},
             "width": {"type": "integer", "description": "picture width, pixels (1600 by default; a .cabredr supplies it when present)"},
             "height": {"type": "integer", "description": "picture height, pixels (1000 by default; a .cabredr supplies it when present)"},
             "samples": {"type": "integer", "description": "path-tracing samples (worker default when omitted)"}}, "required": ["path"]}},
        {"name": "render_blood_video", "description": "A path-traced MP4 rendered by the external Bloodshot worker (CABINETCRAFT_BLOODSHOT or render.blood.command in settings.json). The scene is exported to GLB and the worker is called with video --scene ... --out ... --width W --height H --duration S --fps N --view ... --move orbit|turntable|crane|static [--open] [--samples N]. Returns the output path and metadata (renderer, dimensions, duration_ms). source renders a saved .cabprt/.cabprj/.cabredr by path with no open document.",
         "inputSchema": {"type": "object", "properties": {
             "path": {"type": "string", "description": "where to write the MP4"},
             "source": {"type": "string", "description": "a saved .cabprt, .cabprj or .cabredr to render instead of the open document"},
             "open": {"type": "boolean", "description": "open doors and drawers (closed by default)"},
             "view": {"type": "string", "enum": ["three_quarter", "front"], "description": "camera preset (three_quarter by default)"},
             "width": {"type": "integer", "description": "frame width, pixels (1600 by default)"},
             "height": {"type": "integer", "description": "frame height, pixels (1000 by default)"},
             "duration": {"type": "number", "description": "video length in seconds (5 by default)"},
             "fps": {"type": "integer", "description": "frames per second (30 by default)"},
             "move": {"type": "string", "enum": ["orbit", "turntable", "crane", "static"], "description": "camera move (orbit by default)"},
             "samples": {"type": "integer", "description": "path-tracing samples (worker default when omitted)"}}, "required": ["path"]}},
        {"name": "render_blender", "description": "A Cycles path-traced PNG still rendered with the installed Blender sidecar (CABINETCRAFT_BLENDER or render.blender.command in settings.json; auto-detected). The CabinetCraft scene is exported to GLB with its material colours and textures, imported into Blender with bevels and a staged room, and rendered with AgX. preset draft renders a fast 800x500 preview; final (default) uses 1600x1000 at 128 samples. view is three_quarter, front or detail. Same response as render_photo: inline image or return \"path\"; source renders a saved .cabprt/.cabprj/.cabredr by path.",
         "inputSchema": {"type": "object", "properties": {
             "path": {"type": "string", "description": "where to write the PNG"},
             "source": {"type": "string", "description": "a saved .cabprt, .cabprj or .cabredr to render instead of the open document"},
             "return": {"type": "string", "enum": ["image", "path"], "description": "image inline (default) or the path only"},
             "preset": {"type": "string", "enum": ["draft", "final"], "description": "quality preset (final by default)"},
             "open": {"type": "boolean", "description": "open doors and drawers (closed by default; the Blender worker currently renders closed fronts)"},
             "view": {"type": "string", "enum": ["three_quarter", "front", "detail"], "description": "camera preset (three_quarter by default)"},
             "width": {"type": "integer", "description": "picture width, pixels (1600 by default, 800 in draft)"},
             "height": {"type": "integer", "description": "picture height, pixels (1000 by default, 500 in draft)"},
             "samples": {"type": "integer", "description": "Cycles samples (128 final, 32 draft)"},
             "staging": {"type": "string", "enum": ["auto", "room", "kitchen", "none"], "description": "room staging mode (auto detects base-cabinet runs and existing Room nodes)"}}, "required": ["path"]}},
        {"name": "render_blender_video", "description": "An H.264 MP4 orbit video rendered with the installed Blender Cycles sidecar (CABINETCRAFT_BLENDER or render.blender.command; auto-detected). preset draft renders 640x400 at 24 samples, final 1280x720 at 64 samples; duration defaults to 4 seconds at 24 fps. Also writes a poster PNG next to the video and returns metadata including files, renderer, dimensions and duration_ms. source renders a saved .cabprt/.cabprj/.cabredr by path.",
         "inputSchema": {"type": "object", "properties": {
             "path": {"type": "string", "description": "where to write the MP4"},
             "source": {"type": "string", "description": "a saved .cabprt, .cabprj or .cabredr to render instead of the open document"},
             "preset": {"type": "string", "enum": ["draft", "final"], "description": "quality preset (final by default)"},
             "open": {"type": "boolean", "description": "open doors and drawers (closed by default)"},
             "view": {"type": "string", "enum": ["three_quarter", "front", "detail"], "description": "starting camera preset (three_quarter by default)"},
             "width": {"type": "integer", "description": "frame width, pixels (1280 final, 640 draft)"},
             "height": {"type": "integer", "description": "frame height, pixels (720 final, 400 draft)"},
             "duration": {"type": "number", "description": "video length in seconds (4 by default)"},
             "fps": {"type": "integer", "description": "frames per second (24 by default)"},
             "move": {"type": "string", "enum": ["orbit", "turntable", "crane", "static"], "description": "camera move (orbit by default)"},
             "samples": {"type": "integer", "description": "Cycles samples (64 final, 24 draft)"},
             "staging": {"type": "string", "enum": ["auto", "room", "kitchen", "none"], "description": "room staging mode"}}, "required": ["path"]}},
        {"name": "render_front", "description": "A front view picture (PNG) of the project or a Bazis model: carcass beige, doors light blue and translucent, back panel grey. source reads a .cabprt/.cabprj by path with no open document; path writes the PNG there; return \"path\" answers with the file path only.",
         "inputSchema": {"type": "object", "properties": {
             "width": {"type": "integer", "description": "picture width, pixels (800 by default)"},
             "doors": {"type": "boolean", "description": "draw doors (yes by default)"},
             "source": {"type": "string", "description": ".cabprt or .cabprj to draw instead of the open document"},
             "path": {"type": "string", "description": "where to write the PNG"},
             "return": {"type": "string", "enum": ["image", "path"], "description": "image inline (default) or the path only"}}}},
        {"name": "drawing_new", "description": "Create a drawing document (.cabdraw): sheets with orthographic views of a part or project, dimensions, notes and a title block. The .cabdraw extension is added when the path has none. It is a file on disk: the open part or project document is not touched.",
         "inputSchema": {"type": "object", "properties": {
             "path": {"type": "string"}, "source": {"type": "string", "description": ".cabprt or .cabprj file the views are built from"}, "name": {"type": "string"}}, "required": ["path", "source"]}},
        {"name": "drawing_open", "description": "Read a drawing document (.cabdraw): name, client, source and the number of sheets.",
         "inputSchema": {"type": "object", "properties": {"path": {"type": "string"}}, "required": ["path"]}},
        {"name": "drawing_command", "description": "Run a command on a drawing document (.cabdraw) and save it when the command changed it. It is a file on disk: the open part or project document is not touched. Call help {scope: \"drawing\"} for the command names and parameters.",
         "inputSchema": {"type": "object", "properties": {
             "path": {"type": "string"}, "command": {"type": "string"}, "params": {"type": "object"}}, "required": ["path", "command"]}},
        {"name": "drawing_export", "description": "SVG of one sheet (the first by default) or, with no sheet and a .html path_out, printable HTML of every sheet. Without path_out the text is returned.",
         "inputSchema": {"type": "object", "properties": {
             "path": {"type": "string"},
             "sheet": {"type": "integer", "description": "sheet id (the first sheet by default)"},
             "path_out": {"type": "string", "description": "file to write; without it the text is returned"}}, "required": ["path"]}},
        {"name": "renderdoc_new", "description": "Create a render document (.cabredr): the camera, lights, material overrides and output settings of a part or project, so a render is reproducible. The .cabredr extension is added when the path has none. It is a file on disk: the open part or project document is not touched.",
         "inputSchema": {"type": "object", "properties": {
             "path": {"type": "string"}, "source": {"type": "string", "description": ".cabprt or .cabprj file to render"}, "name": {"type": "string"}}, "required": ["path", "source"]}},
        {"name": "renderdoc_open", "description": "Read a render document (.cabredr) and return its compact settings: camera, size, preset, background, lights and material overrides.",
         "inputSchema": {"type": "object", "properties": {"path": {"type": "string"}}, "required": ["path"]}},
        {"name": "renderdoc_command", "description": "Run a command on a render document (.cabredr), check the result and save it when the command changed it. It is a file on disk: the open part or project document is not touched. Call help {scope: \"render\"} for the command names and parameters.",
         "inputSchema": {"type": "object", "properties": {
             "path": {"type": "string"}, "command": {"type": "string"}, "params": {"type": "object"}}, "required": ["path", "command"]}},
        {"name": "renderdoc_settings", "description": "The compact settings of a render document (.cabredr): camera, size, preset, background, lights and material overrides.",
         "inputSchema": {"type": "object", "properties": {"path": {"type": "string"}}, "required": ["path"]}},
        {"name": "library_reindex", "description": "Rebuild the part library index from the .cabprt and .cabprj files under the folders. roots — folders to scan, kept for next time; without it the saved folders are used.",
         "inputSchema": {"type": "object", "properties": {
             "roots": {"type": "array", "items": {"type": "string"}, "description": "folders to scan"}}}},
        {"name": "library_search", "description": "Find parts and projects in the library: free text over name, categories, tags and materials, plus exact facets. Returns path, kind, name, client, categories, tags, description, size, materials and modification time.",
         "inputSchema": {"type": "object", "properties": {
             "text": {"type": "string"},
             "category": {"type": "string"}, "tag": {"type": "string"}, "material": {"type": "string"},
             "kind": {"type": "string", "enum": ["part", "project"]},
             "limit": {"type": "integer", "description": "200 by default"}}}},
        {"name": "library_tag", "description": "Write categories, tags and a description into a .cabprt file and refresh its library card. Omitted fields keep their values.",
         "inputSchema": {"type": "object", "properties": {
             "path": {"type": "string"},
             "categories": {"type": "array", "items": {"type": "string"}},
             "tags": {"type": "array", "items": {"type": "string"}},
             "description": {"type": "string"}}, "required": ["path"]}},
    ])
}

impl Server {
    fn refresh(&mut self) {
        if let Some(s) = &self.session {
            self.job = Job::from_project(s.project.clone());
        }
    }

    /// The job of the open document. A project document is converted to its part
    /// project the same way `Job::open` does for the CLI, so the shared read tools
    /// (parts, cut, document, renders) see the whole room and not the last part.
    fn current_job(&self) -> Result<Job, String> {
        if let Some(asm) = &self.assembly {
            return Job::from_assembly(asm.clone());
        }
        Ok(self.job.clone())
    }

    /// Working with a window: commands and saving go there, reads come from its copy of the project.
    fn call_live(&mut self, name: &str, a: &Value) -> Option<ToolResult> {
        let live = self.live.as_mut()?;
        let r = match name {
            "project_new" | "project_open" | "project_import" => Err(t(
                "connected to the window: window_disconnect first (or open the file in the window)",
            )),
            "command" => match a.get("command").and_then(Value::as_str) {
                Some(cmd) => live
                    .call(cmd, a.get("params").unwrap_or(&json!({})))
                    .map(|out| {
                        text(if out.is_null() {
                            "ok".into()
                        } else {
                            serde_json::to_string_pretty(&out).unwrap_or_default()
                        })
                    }),
                None => Err(t("the “command” parameter is required")),
            },
            "project_save" => live
                .call("save", &json!({ "path": a.get("path") }))
                .map(|p| text(t(format!("Saved: {}", p.as_str().unwrap_or_default())))),
            // The cut and estimate workspaces live in the window's project: run them there.
            "cut_run" => live.call("cut.run", a).map(json_text),
            "cut_history" => live.call("cut.history", &json!({})).map(json_text),
            "cut_select" => match a.get("id") {
                Some(id) => live
                    .call("cut.select", &json!({ "id": id.clone() }))
                    .map(json_text),
                None => Err(t("the “id” parameter is required")),
            },
            "budget" => live
                .call("budget.get", &json!({}))
                .and_then(|v| budget_text(&v)),
            "window_connect" | "window_disconnect" => return None,
            _ => {
                // Reads and scripts run on a fresh copy of the window's project.
                match live
                    .call("project.get", &json!({}))
                    .and_then(|v| Project::load(&v.to_string()).map(|p| (v, p)))
                {
                    Err(e) => Err(e),
                    Ok((base, p)) => {
                        self.session = Some(Session::new(p));
                        self.refresh();
                        let r = self.call_local(name, a);
                        // The script result goes to the window if it still has the same project we started from (`base`).
                        match (name, &r, &self.session, &mut self.live) {
                            ("run_script", Ok(_), Some(s), Some(live)) => live
                                .call(
                                    "project.replace",
                                    &json!({ "project": s.project.save(), "base": base }),
                                )
                                .and(r),
                            _ => r,
                        }
                    }
                }
            }
        };
        // The window was closed — keep working with our own copy.
        if let Err(e) = &r
            && e.starts_with("window link")
        {
            self.live = None;
            return Some(Err(format!(
                "{}. {}",
                t(e),
                t(
                    "Disconnected from the window, working on our own copy of the project from now on."
                )
            )));
        }
        Some(r)
    }

    fn call(&mut self, name: &str, a: &Value) -> ToolResult {
        // Drawing and render documents are files of their own: no open document, no window link.
        if is_document_tool(name) {
            return self.call_local(name, a);
        }
        // One document at a time: an open project document takes the part commands.
        if self.assembly.is_some() {
            return self.call_assembly(name, a);
        }
        // These never touch the open part project: the window link is not involved.
        if is_assembly_tool(name) || is_library_tool(name) {
            return self.call_local(name, a);
        }
        if let Some(r) = self.call_live(name, a) {
            return r;
        }
        self.call_local(name, a)
    }

    /// A project document is open: only its tools, the library, the cut and estimate workspaces
    /// and switching documents work until a part is opened again.
    fn call_assembly(&mut self, name: &str, a: &Value) -> ToolResult {
        match name {
            // Opening a part closes the project document; the window link answers first.
            "project_new" | "project_open" | "project_import" => {
                if let Some(r) = self.call_live(name, a) {
                    return r;
                }
                self.call_local(name, a)
            }
            "window_disconnect" => self.call_local(name, a),
            _ if is_assembly_tool(name) || is_library_tool(name) || is_shared_tool(name) => {
                self.call_local(name, a)
            }
            _ => Err(t(
                "a project document (.cabprj) is open: part tools are off. assembly_* tools work on it (assembly_save saves it); project_new or project_open opens a part again",
            )),
        }
    }

    fn call_local(&mut self, name: &str, a: &Value) -> ToolResult {
        let str_arg = |k: &str| {
            a.get(k)
                .and_then(Value::as_str)
                .ok_or_else(|| t(format!("the “{k}” parameter is required")))
        };
        match name {
            "window_connect" => {
                let mut c = cabinetcraft_core::live::Client::connect(
                    &cabinetcraft_core::live::socket_path(),
                )?;
                let info = c.call("window.info", &json!({}))?;
                self.live = Some(c);
                Ok(text(format!(
                    "Connected to the window: tab “{}”{}{}. Commands go to it.",
                    info["name"].as_str().unwrap_or_default(),
                    info["path"]
                        .as_str()
                        .map(|p| format!(", file {p}"))
                        .unwrap_or_default(),
                    if info["editable"].as_bool() == Some(false) {
                        " (a read-only Bazis model — it cannot be changed)"
                    } else {
                        ""
                    }
                )))
            }
            "window_disconnect" => {
                self.live = None;
                Ok(text(t("Disconnected from the window.")))
            }
            "project_new" => {
                let p = Project::new(str_arg("name")?);
                self.session = Some(Session::new(p));
                self.path = None;
                self.close_assembly();
                self.refresh();
                Ok(text(t(
                    "An empty project is created. Add a material, an edge banding and a cabinet with commands.",
                )))
            }
            "project_open" => {
                let path = PathBuf::from(str_arg("path")?);
                // A project document is a different document: it opens in the project workspace.
                if is_project_document(&path) {
                    return self.open_assembly(&path);
                }
                let job = Job::open(&path)?;
                self.session = job.project.clone().map(Session::new);
                let msg = format!(
                    "Opened {}: parts {}{}",
                    path.display(),
                    job.panels.len(),
                    if self.session.is_some() {
                        ""
                    } else {
                        " (a Bazis model, read-only)"
                    }
                );
                self.job = job;
                self.path = Some(path);
                self.close_assembly();
                Ok(text(msg))
            }
            "project_import" => {
                let path = PathBuf::from(str_arg("path")?);
                let job = Job::open(&path)?;
                let p = job.import();
                let msg = t(format!(
                    "Imported parts: {}, materials: {}. Save it with project_save and a .cabprt path.",
                    p.panels().len(),
                    p.materials.len()
                ));
                self.session = Some(Session::new(p));
                self.path = None;
                self.close_assembly();
                self.refresh();
                Ok(text(msg))
            }
            "project_save" => {
                let s = self
                    .session
                    .as_mut()
                    .ok_or_else(|| t("a Bazis model is open — nothing to save"))?;
                let path = match a.get("path").and_then(Value::as_str) {
                    Some(p) => PathBuf::from(p),
                    None => self
                        .path
                        .clone()
                        .filter(|p| design::is_part_file(p))
                        .ok_or_else(|| t("give a path"))?,
                };
                // A stable id lets a project document follow this part across saves and moves.
                s.project.ensure_uid();
                ensure_parent(&path)?;
                cabinetcraft_core::write(&path, s.project.save())
                    .map_err(|e| format!("{}: {e}", path.display()))?;
                self.path = Some(path.clone());
                Ok(text(t(format!("Saved: {}", path.display()))))
            }
            "command" => {
                let s = self.session.as_mut().ok_or_else(|| {
                    t("a Bazis model is open — it is read-only; create a project with project_new")
                })?;
                let dry = a.get("dry_run").and_then(Value::as_bool).unwrap_or(false);
                if let Some(list) = a.get("commands").and_then(Value::as_array) {
                    // A batch runs on a copy and is committed as one undo step: a failure at
                    // any command leaves the project as it was and names that command.
                    let mut tmp = Session::new(s.project.clone());
                    let mut results = Vec::with_capacity(list.len());
                    for (i, c) in list.iter().enumerate() {
                        let cmd = c.get("command").and_then(Value::as_str).ok_or_else(|| {
                            t(format!("command {}: “command” is required", i + 1))
                        })?;
                        let mut params = c.get("params").cloned().unwrap_or_else(|| json!({}));
                        cabinetcraft_core::design::methods::fill_default(cmd, &mut params);
                        let out = if dry {
                            tmp.preview(cmd, &params)
                        } else {
                            tmp.execute(cmd, &params)
                        }
                        .map_err(|e| format!("{cmd}: {e}"))?;
                        results.push(json!({"command": cmd, "result": out}));
                    }
                    if !dry {
                        s.apply_project(tmp.project)?;
                        self.refresh();
                    }
                    return Ok(json_text(json!({"results": results})));
                }
                let cmd = str_arg("command")?;
                let mut params = a.get("params").cloned().unwrap_or_else(|| json!({}));
                cabinetcraft_core::design::methods::fill_default(cmd, &mut params);
                let out = if dry {
                    s.preview(cmd, &params)?
                } else {
                    s.execute(cmd, &params)?
                };
                self.refresh();
                Ok(text(if out.is_null() {
                    "ok".into()
                } else {
                    serde_json::to_string_pretty(&out).unwrap_or_default()
                }))
            }
            "parts" => {
                let job = self.current_job()?;
                if a.get("summary").and_then(Value::as_bool).unwrap_or(false) {
                    let mut counts: std::collections::BTreeMap<String, usize> = Default::default();
                    for p in &job.panels {
                        *counts
                            .entry(panel::material_name(&p.material).to_string())
                            .or_default() += 1;
                    }
                    let materials: Vec<Value> = counts
                        .into_iter()
                        .map(|(material, parts)| json!({"material": material, "parts": parts}))
                        .collect();
                    return Ok(json_text(
                        json!({"parts": job.panels.len(), "materials": materials}),
                    ));
                }
                let mut t = String::from(
                    "No. | name | material | length × width × thickness | edge banding L1/L2/W1/W2\n",
                );
                for (i, p) in job.panels.iter().enumerate() {
                    let (l, w) = p.cut_size();
                    let e = job::label(&job, i)
                        .edges
                        .map(|b| if b { "+" } else { "-" })
                        .join("");
                    t += &format!(
                        "{} | {} | {} | {:.1} × {:.1} × {} | {}\n",
                        job.number(i),
                        p.name,
                        panel::material_name(&p.material),
                        l,
                        w,
                        p.thickness,
                        e
                    );
                }
                Ok(text(t))
            }
            "smeta" => {
                let job = self.current_job()?;
                let rows = job.estimate(1.2);
                let mut out: String = rows
                    .iter()
                    .map(|r| {
                        let price = if r.price > 0.0 {
                            format!(
                                " × {} = {}",
                                r.price,
                                cabinetcraft_core::report::money_shown(r.qty * r.price)
                            )
                        } else {
                            String::new()
                        };
                        format!(
                            "{} — {} {}{price}\n",
                            panel::material_name(&r.material),
                            r.qty,
                            r.unit
                        )
                    })
                    .collect();
                let (cost, weight) = cabinetcraft_core::report::totals(&rows);
                out += &t(format!(
                    "Total: {}, weight {} kg",
                    cabinetcraft_core::report::money_shown(cost),
                    cabinetcraft_core::report::money_shown(weight)
                ));
                Ok(text(out))
            }
            "cut" => {
                let p = self.params(a)?;
                let engine = cabinetcraft_core::cut::engine_arg(a)?;
                let job = self.current_job()?;
                let cuts = job::cut_with(engine, &job, |m| job.params(m, p));
                let mut t = String::new();
                for c in &cuts {
                    let usage: Vec<String> = c
                        .layout
                        .sheets
                        .iter()
                        .map(|s| format!("{:.0}%", s.usage(&c.params) * 100.0))
                        .collect();
                    t += &format!(
                        "{} (sheet {}×{}, {}): sheets {}, usage {}\n",
                        panel::material_name(&c.material),
                        c.params.sheet.0,
                        c.params.sheet.1,
                        c.engine,
                        c.layout.sheets.len(),
                        usage.join(", ")
                    );
                    for &id in &c.layout.too_big {
                        t += &format!(
                            "  does not fit: No. {} “{}”\n",
                            job.number(id),
                            job.panels[id].name
                        );
                    }
                }
                Ok(text(if t.is_empty() { "No parts.".into() } else { t }))
            }
            "document_pdf" => {
                let job = self.current_job()?;
                let source = self.path.clone().or_else(|| self.assembly_path.clone());
                fast::document_pdf(a, &job, source.as_deref())
            }
            "export" => {
                let job = self.current_job()?;
                fast::export(a, &job)
            }
            "run_script" => {
                let s = self
                    .session
                    .as_mut()
                    .ok_or_else(|| t("a Bazis model is open — project_import first"))?;
                let (source, dir) = match (
                    a.get("source").and_then(Value::as_str),
                    a.get("path").and_then(Value::as_str),
                ) {
                    (Some(src), _) => (
                        src.to_string(),
                        std::env::temp_dir().join("cabinetcraft-mcp-script"),
                    ),
                    (None, Some(p)) => {
                        let p = PathBuf::from(p);
                        (
                            script::read_script(&p)?,
                            p.parent().map(PathBuf::from).unwrap_or_default(),
                        )
                    }
                    _ => return Err(t("source or path is required")),
                };
                std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
                let r = script::run(
                    s,
                    &source,
                    script::Options {
                        sandbox: dir.clone(),
                        script_dir: dir,
                        ..Default::default()
                    },
                );
                self.refresh();
                let mut t = r.log.join("\n");
                t += &format!("\nchanges: {}, dialogs: {}", r.changes, r.forms.len());
                match r.error {
                    Some(e) => Err(format!(
                        "{t}\n{}",
                        cabinetcraft_core::i18n::t(format!("Error: {e} (the model is unchanged)"))
                    )),
                    None => Ok(text(t)),
                }
            }
            "render_front" => {
                let job = self.current_job()?;
                fast::render_view_job("render_front", a, &job)
            }
            "render_iso" => {
                let job = self.current_job()?;
                fast::render_view_job("render_iso", a, &job)
            }
            "render_photo" => {
                let source = self
                    .path
                    .clone()
                    .or_else(|| self.assembly_path.clone())
                    .ok_or_else(|| {
                        t("save the document first: the render reads the file on disk")
                    })?;
                fast::render_photo(a, &source)
            }
            "render_blood" | "render_blood_video" => {
                let source = self
                    .path
                    .clone()
                    .or_else(|| self.assembly_path.clone())
                    .ok_or_else(|| {
                        t("save the document first: the render reads the file on disk")
                    })?;
                fast::render_blood(a, &source, name == "render_blood_video")
            }
            "render_blender" | "render_blender_video" => {
                let source = self
                    .path
                    .clone()
                    .or_else(|| self.assembly_path.clone())
                    .ok_or_else(|| {
                        t("save the document first: the render reads the file on disk")
                    })?;
                fast::render_blender(a, &source, name == "render_blender_video")
            }
            "assembly_new" => {
                if self.live.is_some() {
                    return Err(t("connected to the window: window_disconnect first"));
                }
                let name = str_arg("name")?;
                let client = a.get("client").and_then(Value::as_str).unwrap_or_default();
                self.assembly = Some(Assembly::new(name, client));
                self.assembly_path = None;
                // One document at a time: the project document takes the part commands.
                self.session = None;
                self.path = None;
                let client = if client.is_empty() {
                    String::new()
                } else {
                    format!(" for {client}")
                };
                Ok(text(t(format!(
                    "Project document “{name}”{client} is created. Place parts with assembly_command instance.add, walls and floors with wall.add and floor.add."
                ))))
            }
            "assembly_open" => {
                if self.live.is_some() {
                    return Err(t("connected to the window: window_disconnect first"));
                }
                let path = PathBuf::from(str_arg("path")?);
                self.open_assembly(&path)
            }
            "assembly_save" => {
                let asm = self.assembly.as_ref().ok_or_else(no_project_document)?;
                let path = match a.get("path").and_then(Value::as_str) {
                    Some(p) => PathBuf::from(p),
                    None => self.assembly_path.clone().ok_or_else(|| {
                        t("give a .cabprj path: the project document has none yet")
                    })?,
                };
                if !is_project_document(&path) {
                    return Err(t(format!(
                        "a project document is saved as .{}: {}",
                        design::PROJECT_EXT,
                        path.display()
                    )));
                }
                ensure_parent(&path)?;
                cabinetcraft_core::write(&path, asm.save())
                    .map_err(|e| format!("{}: {e}", path.display()))?;
                self.assembly_path = Some(path.clone());
                Ok(text(t(format!("Saved: {}", path.display()))))
            }
            "assembly_command" => {
                let asm = self.assembly.as_mut().ok_or_else(no_project_document)?;
                if let Some(list) = a.get("commands").and_then(Value::as_array) {
                    // All or nothing: the batch runs on a copy and a failure leaves the open
                    // assembly as it was.
                    let mut next = asm.clone();
                    let mut results = Vec::with_capacity(list.len());
                    for (i, c) in list.iter().enumerate() {
                        let cmd = c.get("command").and_then(Value::as_str).ok_or_else(|| {
                            t(format!("command {}: “command” is required", i + 1))
                        })?;
                        let params = c.get("params").cloned().unwrap_or_else(|| json!({}));
                        let out = assembly::execute(&mut next, cmd, &params)
                            .map_err(|e| format!("{cmd}: {e}"))?;
                        results.push(json!({"command": cmd, "result": out}));
                    }
                    *asm = next;
                    return Ok(json_text(json!({"results": results})));
                }
                let out = assembly::execute(
                    asm,
                    str_arg("command")?,
                    a.get("params").unwrap_or(&json!({})),
                )?;
                Ok(json_text(out))
            }
            "assembly_parts" => {
                let asm = self.assembly.as_ref().ok_or_else(no_project_document)?;
                let parts = asm.parts()?;
                if a.get("summary").and_then(Value::as_bool).unwrap_or(false) {
                    let mut counts: std::collections::BTreeMap<String, usize> = Default::default();
                    for p in &parts {
                        *counts
                            .entry(panel::material_name(&p.panel.material).to_string())
                            .or_default() += 1;
                    }
                    let materials: Vec<Value> = counts
                        .into_iter()
                        .map(|(material, parts)| json!({"material": material, "parts": parts}))
                        .collect();
                    return Ok(json_text(json!({
                        "parts": parts.len(),
                        "instances": asm.instances.len(),
                        "materials": materials,
                    })));
                }
                let mut s =
                    String::from("No. | name | material | length × width × thickness | owner\n");
                for (i, p) in parts.iter().enumerate() {
                    let (l, w) = p.panel.cut_size();
                    let owner = match owner_name(asm, p.owner) {
                        Some(n) => format!("#{} {n}", p.owner),
                        None => format!("#{}", p.owner),
                    };
                    s += &format!(
                        "{} | {} | {} | {:.1} × {:.1} × {} | {}\n",
                        i + 1,
                        p.panel.name,
                        panel::material_name(&p.panel.material),
                        l,
                        w,
                        p.panel.thickness,
                        owner
                    );
                }
                Ok(text(if parts.is_empty() {
                    "No parts.".to_string()
                } else {
                    s
                }))
            }
            "assembly_status" => {
                let asm = self.assembly.as_ref().ok_or_else(no_project_document)?;
                let status = asm.source_status();
                let mut s = String::from("instance | name | state | source\n");
                for st in &status {
                    s += &format!(
                        "{} | {} | {} | {}\n",
                        st.instance,
                        st.name,
                        st.state.as_str(),
                        if st.path.is_empty() { "—" } else { &st.path }
                    );
                }
                Ok(text(if status.is_empty() {
                    "No instances.".to_string()
                } else {
                    s
                }))
            }
            "assembly_validate" => {
                let asm = self.assembly.as_mut().ok_or_else(no_project_document)?;
                let out = assembly::execute(asm, "project.validate", &json!({}))?;
                Ok(json_text(out))
            }
            // The cut and estimate workspaces serve whichever document is open.
            "cut_history" => Ok(json_text(self.execute_shared("cut.history", &json!({}))?)),
            "cut_run" => {
                let out = self.execute_shared("cut.run", a)?;
                self.refresh();
                Ok(json_text(out))
            }
            "cut_select" => {
                let id = a
                    .get("id")
                    .cloned()
                    .ok_or_else(|| t("the “id” parameter is required"))?;
                Ok(json_text(
                    self.execute_shared("cut.select", &json!({ "id": id }))?,
                ))
            }
            "budget" => {
                let out = self.execute_shared("budget.get", &json!({}))?;
                budget_text(&out)
            }
            "drawing_new" => {
                let path = document_path(str_arg("path")?, design::DRAWING_EXT);
                let source = str_arg("source")?;
                let name = document_name(&path, "Drawing");
                let d = drawing_doc::Drawing::new(&name, source);
                cabinetcraft_core::write(&path, d.save())
                    .map_err(|e| format!("{}: {e}", path.display()))?;
                Ok(json_text(
                    json!({"path": path.display().to_string(), "name": d.name, "source": d.source}),
                ))
            }
            "drawing_open" => {
                let path = PathBuf::from(str_arg("path")?);
                let d = load_drawing(&path)?;
                Ok(json_text(json!({
                    "path": path.display().to_string(),
                    "name": d.name,
                    "client": d.client,
                    "source": d.source,
                    "sheets": d.sheets.len(),
                })))
            }
            "drawing_command" => {
                let path = PathBuf::from(str_arg("path")?);
                let mut d = load_drawing(&path)?;
                let before = d.save();
                let out = drawing_doc::execute(
                    &mut d,
                    str_arg("command")?,
                    a.get("params").unwrap_or(&json!({})),
                )?;
                // Read-only commands leave the file alone.
                let after = d.save();
                if after != before {
                    cabinetcraft_core::write(&path, after)
                        .map_err(|e| format!("{}: {e}", path.display()))?;
                }
                Ok(json_text(out))
            }
            "drawing_export" => {
                let path = PathBuf::from(str_arg("path")?);
                let d = load_drawing(&path)?;
                let sheet = a.get("sheet").and_then(Value::as_u64).map(|id| id as u32);
                let out = a.get("path_out").and_then(Value::as_str).map(PathBuf::from);
                // Every sheet as printable HTML only when no sheet is chosen and the file says so.
                let html = sheet.is_none()
                    && out.as_ref().is_some_and(|p| {
                        p.extension()
                            .is_some_and(|e| e.eq_ignore_ascii_case("html"))
                    });
                let (body, key) = if html {
                    (d.html()?, "html")
                } else {
                    let id = match sheet {
                        Some(id) => id,
                        None => d.sheets.first().map(|s| s.id).ok_or_else(|| {
                            t("the drawing has no sheets: add one with sheet.add")
                        })?,
                    };
                    (d.svg(id)?, "svg")
                };
                match out {
                    Some(p) => {
                        cabinetcraft_core::write(&p, body)
                            .map_err(|e| format!("{}: {e}", p.display()))?;
                        Ok(text(format!("Saved: {}", p.display())))
                    }
                    None => Ok(json_text(json!({ (key): body }))),
                }
            }
            "renderdoc_new" => {
                let path = document_path(str_arg("path")?, design::RENDER_EXT);
                let source = str_arg("source")?;
                let name = document_name(&path, "Render");
                let r = render_doc::RenderDoc::new(&name, source);
                cabinetcraft_core::write(&path, r.save())
                    .map_err(|e| format!("{}: {e}", path.display()))?;
                Ok(json_text(
                    json!({"path": path.display().to_string(), "name": r.name, "source": r.source}),
                ))
            }
            // Opening and reading a render document are the same: the settings are what a backend needs.
            "renderdoc_open" | "renderdoc_settings" => {
                let path = PathBuf::from(str_arg("path")?);
                let r = load_render(&path)?;
                Ok(json_text(r.settings()))
            }
            "renderdoc_command" => {
                let path = PathBuf::from(str_arg("path")?);
                let mut r = load_render(&path)?;
                let before = r.save();
                // Each changing command validates the document before it is saved.
                let out = render_doc::execute(
                    &mut r,
                    str_arg("command")?,
                    a.get("params").unwrap_or(&json!({})),
                )?;
                let after = r.save();
                if after != before {
                    cabinetcraft_core::write(&path, after)
                        .map_err(|e| format!("{}: {e}", path.display()))?;
                }
                Ok(json_text(out))
            }
            "library_reindex" => {
                let roots: Vec<PathBuf> = match a.get("roots") {
                    Some(v) => {
                        let list = v
                            .as_array()
                            .ok_or_else(|| t("roots must be a list of folders"))?;
                        list.iter()
                            .map(|x| {
                                x.as_str()
                                    .map(PathBuf::from)
                                    .ok_or_else(|| t("roots must be a list of folders"))
                            })
                            .collect::<Result<_, String>>()?
                    }
                    None => partlib::roots(),
                };
                if roots.is_empty() {
                    return Err(t(
                        "the part library has no folders yet: pass roots: [folder, …]",
                    ));
                }
                if a.get("roots").is_some() {
                    partlib::set_roots(&roots)?;
                }
                let mut index = partlib::Index::open()?;
                let stats = index.reindex(&roots)?;
                Ok(text(t(format!(
                    "Indexed parts: {}, projects: {}, skipped: {}, removed: {}",
                    stats.parts, stats.projects, stats.skipped, stats.removed
                ))))
            }
            "library_search" => {
                let query = partlib::Search {
                    text: a
                        .get("text")
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_string(),
                    category: a
                        .get("category")
                        .and_then(Value::as_str)
                        .map(str::to_string),
                    tag: a.get("tag").and_then(Value::as_str).map(str::to_string),
                    material: a
                        .get("material")
                        .and_then(Value::as_str)
                        .map(str::to_string),
                    kind: a.get("kind").and_then(Value::as_str).map(str::to_string),
                    limit: a
                        .get("limit")
                        .and_then(Value::as_u64)
                        .map_or(200, |n| n as usize),
                };
                let index = partlib::Index::open()?;
                let found = index.search(&query)?;
                if found.is_empty() {
                    return Ok(text(t(
                        "No entries: run library_reindex with the folders that hold .cabprt and .cabprj files",
                    )));
                }
                Ok(text(
                    serde_json::to_string_pretty(&found).map_err(|e| e.to_string())?,
                ))
            }
            "library_tag" => {
                let path = PathBuf::from(str_arg("path")?);
                if !design::is_part_file(&path) {
                    return Err(t(
                        "only a part document (.cabprt) keeps categories, tags and a description",
                    ));
                }
                let source = std::fs::read_to_string(&path)
                    .map_err(|e| format!("{}: {e}", path.display()))?;
                let current = Project::load(&source)?;
                // Omitted fields keep what the part has now.
                let categories = str_list(a, "categories")?.unwrap_or(current.categories);
                let tags = str_list(a, "tags")?.unwrap_or(current.tags);
                let description = a
                    .get("description")
                    .and_then(Value::as_str)
                    .map(str::to_string)
                    .unwrap_or(current.description);
                let mut index = partlib::Index::open()?;
                let entry = index.set_metadata(&path, &categories, &tags, &description)?;
                Ok(text(
                    serde_json::to_string_pretty(&entry).map_err(|e| e.to_string())?,
                ))
            }
            _ => Err(t(format!("unknown tool “{name}”"))),
        }
    }

    /// Closes the open project document, if any.
    fn close_assembly(&mut self) {
        self.assembly = None;
        self.assembly_path = None;
    }

    /// Opens a project document from a file; the part document, if any, is closed.
    fn open_assembly(&mut self, path: &std::path::Path) -> ToolResult {
        if design::is_part_file(path) {
            return Err(t(format!(
                "{} is a part document: open it with project_open",
                path.display()
            )));
        }
        let source =
            std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let a = Assembly::load(&source)?;
        let client = if a.client.is_empty() {
            String::new()
        } else {
            format!(" for {}", a.client)
        };
        let msg = format!(
            "Opened project {}: “{}”{client}, parts {}, walls {}, floors {}",
            path.display(),
            a.name,
            a.instances.len(),
            a.walls.len(),
            a.floors.len()
        );
        self.assembly = Some(a);
        self.assembly_path = Some(path.to_path_buf());
        // One document at a time: the project document takes the part commands.
        self.session = None;
        self.path = None;
        Ok(text(msg))
    }

    /// Runs a command on whichever document is open: the project document or the part.
    fn execute_shared(&mut self, command: &str, args: &Value) -> Result<Value, String> {
        if let Some(a) = self.assembly.as_mut() {
            return assembly::execute(a, command, args);
        }
        let s = self.session.as_mut().ok_or_else(|| t("a Bazis model is open — it is read-only; project_import first to keep cut runs and prices"))?;
        let mut params = args.clone();
        cabinetcraft_core::design::methods::fill_default(command, &mut params);
        s.execute(command, &params)
    }

    fn params(&self, a: &Value) -> Result<Params, String> {
        params_arg(a)
    }
}

/// Nesting parameters from the tool arguments: `sheet`, `kerf` and `trim`.
fn params_arg(a: &Value) -> Result<Params, String> {
    let sheet = a
        .get("sheet")
        .and_then(Value::as_array)
        .and_then(|v| Some((v.first()?.as_f64()?, v.get(1)?.as_f64()?)));
    let p = Params {
        sheet: sheet.unwrap_or((2800.0, 2070.0)),
        kerf: a.get("kerf").and_then(Value::as_f64).unwrap_or(5.0),
        trim: a.get("trim").and_then(Value::as_f64).unwrap_or(10.0),
    };
    if !p.is_valid() {
        return Err(t(
            "the sheet must have a positive size and the kerf and trim cannot be negative",
        ));
    }
    Ok(p)
}

/// Tools that read or change the project document (`.cabprj`).
fn is_assembly_tool(name: &str) -> bool {
    matches!(
        name,
        "assembly_new"
            | "assembly_open"
            | "assembly_save"
            | "assembly_command"
            | "assembly_parts"
            | "assembly_status"
            | "assembly_validate"
    )
}

/// Tools of the part library: they are about files on disk, not about the open document.
fn is_library_tool(name: &str) -> bool {
    name.starts_with("library_")
}

/// Drawing and render documents: stateless tools that read and write only the path they are given.
fn is_document_tool(name: &str) -> bool {
    name.starts_with("drawing_") || name.starts_with("renderdoc_")
}

/// Tools that serve whichever document is open: a part or a project document.
fn is_shared_tool(name: &str) -> bool {
    matches!(
        name,
        "cut_history"
            | "cut_run"
            | "cut_select"
            | "budget"
            | "export"
            | "document_pdf"
            | "render_photo"
            | "render_blood"
            | "render_blood_video"
            | "render_blender"
            | "render_blender_video"
            | "render_front"
            | "render_iso"
    )
}

fn is_project_document(path: &std::path::Path) -> bool {
    path.extension()
        .is_some_and(|e| e.eq_ignore_ascii_case(design::PROJECT_EXT))
}

/// The error of an assembly tool without an open project document.
fn no_project_document() -> String {
    t("no project document (.cabprj) is open: assembly_new or assembly_open first")
}

/// Creates the folder a tool is about to write into, so `out/muebles/<slug>/` works
/// on the first save.
fn ensure_parent(path: &std::path::Path) -> Result<(), String> {
    if let Some(dir) = path.parent()
        && !dir.as_os_str().is_empty()
    {
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    Ok(())
}

/// A document path with `ext` added when it has no extension of its own.
fn document_path(path: &str, ext: &str) -> PathBuf {
    let p = PathBuf::from(path);
    if p.extension().is_some() {
        p
    } else {
        p.with_extension(ext)
    }
}

/// The document name: the file stem, or the fallback for a path with none.
fn document_name(path: &std::path::Path, fallback: &str) -> String {
    path.file_stem()
        .and_then(|s| s.to_str())
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| fallback.to_string())
}

/// Reads a drawing document, naming the file in the error.
fn load_drawing(path: &std::path::Path) -> Result<drawing_doc::Drawing, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    drawing_doc::Drawing::load(&text).map_err(|e| format!("{}: {e}", path.display()))
}

/// Reads a render document, naming the file in the error.
fn load_render(path: &std::path::Path) -> Result<render_doc::RenderDoc, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    render_doc::RenderDoc::load(&text).map_err(|e| format!("{}: {e}", path.display()))
}

/// JSON answer as pretty text; a null result means the command had nothing to report.
fn json_text(v: Value) -> Vec<Value> {
    text(if v.is_null() {
        "ok".to_string()
    } else {
        serde_json::to_string_pretty(&v).unwrap_or_default()
    })
}

/// The name of a part's owner: an instance, a wall or a floor of the project document.
fn owner_name(a: &Assembly, id: u32) -> Option<String> {
    a.instances
        .iter()
        .find(|i| i.id == id)
        .map(|i| i.name.clone())
        .or_else(|| {
            a.walls.iter().find(|w| w.id == id).map(|w| {
                if w.name.is_empty() {
                    format!("Wall {}", w.id)
                } else {
                    w.name.clone()
                }
            })
        })
        .or_else(|| {
            a.floors.iter().find(|f| f.id == id).map(|f| {
                if f.name.is_empty() {
                    format!("Floor {}", f.id)
                } else {
                    f.name.clone()
                }
            })
        })
}

/// The estimate as a table with the totals.
fn budget_text(v: &Value) -> ToolResult {
    let b: cabinetcraft_core::budget::Budget =
        serde_json::from_value(v.get("budget").cloned().unwrap_or(Value::Null))
            .map_err(|e| t(format!("budget: {e}")))?;
    if b.rows.is_empty() {
        return Ok(text(t("The estimate is empty: the document has no parts.")));
    }
    let mut s = String::from("kind | name | quantity | price | total\n");
    for r in &b.rows {
        // A row kind as the document writes it ("board", "edge", "hardware", "cut"): no list to keep in step.
        let kind = serde_json::to_value(r.kind)
            .ok()
            .and_then(|v| v.as_str().map(str::to_string))
            .unwrap_or_default();
        s += &format!(
            "{kind} | {} | {:.2} {} | {} | {}\n",
            r.name,
            r.qty,
            r.unit,
            cabinetcraft_core::report::money_shown(r.price),
            cabinetcraft_core::report::money_shown(r.total)
        );
    }
    s += &t(format!(
        "Total: {}, weight {} kg",
        cabinetcraft_core::report::money_shown(b.total),
        cabinetcraft_core::report::money_shown(b.weight)
    ));
    Ok(text(s))
}

/// A string list argument; `None` when the key is absent.
fn str_list(a: &Value, key: &str) -> Result<Option<Vec<String>>, String> {
    let Some(v) = a.get(key) else { return Ok(None) };
    let list = v
        .as_array()
        .ok_or_else(|| t(format!("“{key}” must be a list of strings")))?;
    list.iter()
        .map(|x| {
            x.as_str()
                .map(str::to_string)
                .ok_or_else(|| t(format!("“{key}” must be a list of strings")))
        })
        .collect::<Result<Vec<_>, String>>()
        .map(Some)
}

fn render_front(parts: &[design::Part], width: u32, doors: bool) -> Result<Vec<u8>, String> {
    use tiny_skia::{Color, FillRule, Paint, PathBuilder, Pixmap, Stroke, Transform};
    let rects = design::front_view(parts, doors);
    let (lo, hi) = design::bounds(&rects).ok_or_else(|| t("the project has no parts"))?;
    let pad = 20.0;
    let k = (width as f64 - 2.0 * pad) / (hi[0] - lo[0]);
    let height = ((hi[1] - lo[1]) * k + 2.0 * pad).ceil().clamp(50.0, 8000.0) as u32;
    let mut pm = Pixmap::new(width, height).ok_or_else(|| t("cannot create the picture"))?;
    pm.fill(Color::from_rgba8(250, 250, 250, 255));
    let stroke = Stroke {
        width: 1.0,
        ..Default::default()
    };
    let mut edge = Paint::default();
    edge.set_color_rgba8(60, 60, 60, 255);
    for r in &rects {
        let x = (pad + (r.x - lo[0]) * k) as f32;
        let y = (height as f64 - pad - (r.y + r.h - lo[1]) * k) as f32;
        let (w, h) = ((r.w * k) as f32, (r.h * k) as f32);
        let Some(rect) = tiny_skia::Rect::from_xywh(x, y, w.max(1.0), h.max(1.0)) else {
            continue;
        };
        let path = PathBuilder::from_rect(rect);
        let mut fill = Paint::default();
        match r.kind {
            Kind::Door | Kind::Drawer => fill.set_color_rgba8(170, 200, 230, 150),
            Kind::Sliding => fill.set_color_rgba8(150, 190, 225, 150),
            Kind::Back => fill.set_color_rgba8(225, 225, 225, 255),
            Kind::Body => fill.set_color_rgba8(236, 220, 190, 255),
        }
        pm.fill_path(&path, &fill, FillRule::Winding, Transform::identity(), None);
        pm.stroke_path(&path, &edge, &stroke, Transform::identity(), None);
    }
    pm.encode_png().map_err(|e| e.to_string())
}

fn render_iso(parts: &[design::Part], width: u32, doors: bool) -> Result<Vec<u8>, String> {
    use tiny_skia::{Color, FillRule, Paint, PathBuilder, Pixmap, Stroke, Transform};
    let faces = design::iso_view(parts, doors);
    if faces.is_empty() {
        return Err(t("no parts"));
    }
    let (lo, hi) =
        faces
            .iter()
            .flat_map(|f| f.pts)
            .fold(([f64::MAX; 2], [f64::MIN; 2]), |(lo, hi), p| {
                (
                    [lo[0].min(p[0]), lo[1].min(p[1])],
                    [hi[0].max(p[0]), hi[1].max(p[1])],
                )
            });
    let pad = 20.0;
    let k = (width as f64 - 2.0 * pad) / (hi[0] - lo[0]);
    let height = ((hi[1] - lo[1]) * k + 2.0 * pad).ceil().clamp(50.0, 8000.0) as u32;
    let mut pm = Pixmap::new(width, height).ok_or_else(|| t("cannot create the picture"))?;
    pm.fill(Color::from_rgba8(250, 250, 250, 255));
    let mut edge = Paint::default();
    edge.set_color_rgba8(70, 70, 70, 255);
    let stroke = Stroke {
        width: 0.8,
        ..Default::default()
    };
    for f in &faces {
        let mut pb = PathBuilder::new();
        for (i, p) in f.pts.iter().enumerate() {
            let (x, y) = (
                (pad + (p[0] - lo[0]) * k) as f32,
                (height as f64 - pad - (p[1] - lo[1]) * k) as f32,
            );
            if i == 0 {
                pb.move_to(x, y)
            } else {
                pb.line_to(x, y)
            }
        }
        pb.close();
        let Some(path) = pb.finish() else { continue };
        let (r, g, b, a) = match f.kind {
            Kind::Door | Kind::Drawer => (170.0, 200.0, 230.0, 230),
            Kind::Sliding => (150.0, 190.0, 225.0, 230),
            Kind::Back => (215.0, 215.0, 215.0, 255),
            Kind::Body => (236.0, 220.0, 190.0, 255),
        };
        let c = |v: f64| (v * f.light).min(255.0) as u8;
        let mut fill = Paint::default();
        fill.set_color_rgba8(c(r), c(g), c(b), a);
        pm.fill_path(&path, &fill, FillRule::Winding, Transform::identity(), None);
        pm.stroke_path(&path, &edge, &stroke, Transform::identity(), None);
    }
    pm.encode_png().map_err(|e| e.to_string())
}

fn base64(data: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut s = String::with_capacity(data.len().div_ceil(3) * 4);
    for c in data.chunks(3) {
        let n = (c[0] as u32) << 16
            | (*c.get(1).unwrap_or(&0) as u32) << 8
            | *c.get(2).unwrap_or(&0) as u32;
        for i in 0..4 {
            s.push(if i <= c.len() {
                T[(n >> (18 - 6 * i) & 63) as usize] as char
            } else {
                '='
            });
        }
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Window connection: commands go to the window, reads come from its project, project_new is forbidden.
    /// The window is mimicked by a thread that responds like `apps/gui/src/live.rs`.
    #[test]
    fn window_mode_forwards_commands() {
        use interprocess::local_socket::{ListenerOptions, prelude::*};
        use std::io::{BufRead, BufReader};
        let dir =
            std::env::temp_dir().join(format!("cabinetcraft-mcp-live-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let sock = dir.join(format!("w-{}.sock", std::process::id()));
        let listener = ListenerOptions::new()
            .name(cabinetcraft_core::live::name(&sock).unwrap())
            .create_sync()
            .unwrap();
        let window = std::thread::spawn(move || {
            let mut s = Session::new(Project::new("Window"));
            let conn = listener.accept().unwrap();
            let mut out = &conn;
            let mut seen = Vec::new();
            for line in BufReader::new(&conn).lines() {
                let v: Value = serde_json::from_str(&line.unwrap()).unwrap();
                let cmd = v["command"].as_str().unwrap().to_string();
                let r = match cmd.as_str() {
                    "window.info" => Ok(json!({"name": "Window", "path": null, "editable": true})),
                    _ => s.execute(&cmd, &v["params"]),
                };
                seen.push(cmd);
                let msg = match r {
                    Ok(v) => json!({"ok": v}),
                    Err(e) => json!({"error": e}),
                };
                writeln!(out, "{msg}").unwrap();
            }
            (seen, s.project.materials.len())
        });
        let mut server = Server {
            live: Some(cabinetcraft_core::live::Client::connect(&sock).unwrap()),
            ..Default::default()
        };
        server.call("command", &json!({"command": "material.add", "params": {"name": "Chipboard 16", "thickness": 16}})).unwrap();
        assert!(server.call("project_new", &json!({"name": "x"})).is_err());
        // Reads come from the window's project: the material is there, no parts.
        let parts = server.call("parts", &json!({})).unwrap();
        assert!(parts[0]["text"].as_str().unwrap().starts_with("No."));
        assert_eq!(server.session.as_ref().unwrap().project.materials.len(), 1);
        server.call("window_disconnect", &json!({})).unwrap();
        let (seen, materials) = window.join().unwrap();
        assert_eq!(seen, ["material.add", "project.get"]);
        assert_eq!(materials, 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A project document takes the part commands; opening a part again gives them back.
    #[test]
    fn a_project_document_owns_the_commands_while_it_is_open() {
        let dir =
            std::env::temp_dir().join(format!("cabinetcraft-mcp-project-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mut s = Session::new(Project::new("Base 600"));
        s.execute("material.add", &json!({"name": "Board", "thickness": 18.0}))
            .unwrap();
        s.execute(
            "cabinet.add",
            &json!({"width": 600.0, "height": 720.0, "depth": 560.0, "material": "Board"}),
        )
        .unwrap();
        let part = dir.join("base.cabprt");
        cabinetcraft_core::write(&part, s.project.save()).unwrap();

        let mut server = Server::default();
        server
            .call(
                "assembly_new",
                &json!({"name": "Kitchen", "client": "García"}),
            )
            .unwrap();
        // The part commands are off while the project document is open.
        assert!(
            server
                .call(
                    "command",
                    &json!({"command": "material.add", "params": {"name": "X"}})
                )
                .is_err()
        );
        assert!(server.call("parts", &json!({})).is_err());
        assert!(
            server
                .call(
                    "project_save",
                    &json!({"path": dir.join("x.cabprt").display().to_string()})
                )
                .is_err()
        );
        // The project document places the part from its file as a snapshot.
        server
            .call(
                "assembly_command",
                &json!({"command": "instance.add", "params": {"path": part.display().to_string()}}),
            )
            .unwrap();
        let parts = server.call("assembly_parts", &json!({})).unwrap();
        assert!(parts[0]["text"].as_str().unwrap().contains("Base 600"));
        // The source part is unchanged, so the instance is current; one instance cannot overlap itself.
        let status = server.call("assembly_status", &json!({})).unwrap();
        assert!(status[0]["text"].as_str().unwrap().contains("current"));
        let valid = server.call("assembly_validate", &json!({})).unwrap();
        assert!(
            valid[0]["text"]
                .as_str()
                .unwrap()
                .contains("\"collisions\"")
        );
        // The cut and estimate workspaces serve the project document too.
        let run = server.call("cut_run", &json!({"name": "First"})).unwrap();
        let run: Value = serde_json::from_str(run[0]["text"].as_str().unwrap()).unwrap();
        assert!(run["sheets"].as_u64().unwrap() >= 1);
        assert!(
            server.call("cut_history", &json!({})).unwrap()[0]["text"]
                .as_str()
                .unwrap()
                .contains("First")
        );
        server
            .call("cut_select", &json!({"id": run["id"]}))
            .unwrap();
        let budget = server.call("budget", &json!({})).unwrap();
        assert!(
            budget[0]["text"]
                .as_str()
                .unwrap()
                .contains("board | Board")
        );
        // A project document is saved as .cabprj only.
        assert!(
            server
                .call(
                    "assembly_save",
                    &json!({"path": dir.join("kitchen.json").display().to_string()})
                )
                .is_err()
        );
        let file = dir.join("kitchen.cabprj");
        server
            .call(
                "assembly_save",
                &json!({"path": file.display().to_string()}),
            )
            .unwrap();
        // Opening a part closes the project document; project_open sends a .cabprj back to it.
        server
            .call("project_new", &json!({"name": "Shelf"}))
            .unwrap();
        assert!(server.assembly.is_none());
        assert!(server.call("parts", &json!({})).is_ok());
        server
            .call("project_open", &json!({"path": file.display().to_string()}))
            .unwrap();
        assert_eq!(server.assembly.as_ref().unwrap().instances.len(), 1);
        assert!(server.session.is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Drawing and render documents are files of their own: they work while a project
    /// document is open, and every command reads the file back before saving it.
    #[test]
    fn drawing_and_render_documents_round_trip_through_files() {
        let dir =
            std::env::temp_dir().join(format!("cabinetcraft-mcp-documents-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mut s = Session::new(Project::new("Base 600"));
        s.execute("material.add", &json!({"name": "Board", "thickness": 18.0}))
            .unwrap();
        s.execute("cabinet.add", &json!({"width": 600.0, "height": 720.0, "depth": 560.0, "material": "Board", "doors": 1})).unwrap();
        let part = dir.join("base.cabprt");
        cabinetcraft_core::write(&part, s.project.save()).unwrap();

        let mut server = Server::default();
        server
            .call("assembly_new", &json!({"name": "Kitchen"}))
            .unwrap();

        // A path without an extension becomes .cabdraw; the drawing gets a sheet.
        let created = server
            .call("drawing_new", &json!({"path": dir.join("base").display().to_string(), "source": part.display().to_string(), "name": "Base drawing"}))
            .unwrap();
        let created: Value = serde_json::from_str(created[0]["text"].as_str().unwrap()).unwrap();
        let drawing = PathBuf::from(created["path"].as_str().unwrap());
        assert_eq!(
            drawing.extension().and_then(|e| e.to_str()),
            Some(design::DRAWING_EXT)
        );
        server
            .call(
                "drawing_command",
                &json!({"path": drawing.display().to_string(), "command": "sheet.add", "params": {"title": "Base 600", "designation": "CC-001"}}),
            )
            .unwrap();
        let opened = server
            .call(
                "drawing_open",
                &json!({"path": drawing.display().to_string()}),
            )
            .unwrap();
        let opened: Value = serde_json::from_str(opened[0]["text"].as_str().unwrap()).unwrap();
        assert_eq!(opened["sheets"].as_u64(), Some(1));
        // The sheet was saved on disk, and the export builds an SVG from the source part.
        let saved =
            drawing_doc::Drawing::load(&std::fs::read_to_string(&drawing).unwrap()).unwrap();
        assert_eq!(saved.sheets.len(), 1);
        assert_eq!(saved.sheets[0].title, "Base 600");
        let svg = dir.join("base.svg");
        server
            .call("drawing_export", &json!({"path": drawing.display().to_string(), "path_out": svg.display().to_string()}))
            .unwrap();
        assert!(std::fs::read_to_string(&svg).unwrap().contains("<svg"));
        // Without path_out the SVG comes back as text.
        let inline = server
            .call(
                "drawing_export",
                &json!({"path": drawing.display().to_string()}),
            )
            .unwrap();
        let inline: Value = serde_json::from_str(inline[0]["text"].as_str().unwrap()).unwrap();
        assert!(inline["svg"].as_str().unwrap().contains("<svg"));

        // The render document is forced to .cabredr and keeps what its command set.
        let created = server
            .call("renderdoc_new", &json!({"path": dir.join("studio").display().to_string(), "source": part.display().to_string()}))
            .unwrap();
        let created: Value = serde_json::from_str(created[0]["text"].as_str().unwrap()).unwrap();
        let render = PathBuf::from(created["path"].as_str().unwrap());
        assert_eq!(
            render.extension().and_then(|e| e.to_str()),
            Some(design::RENDER_EXT)
        );
        server
            .call(
                "renderdoc_command",
                &json!({"path": render.display().to_string(), "command": "render.set", "params": {"width": 1200, "height": 900, "preset": "wall-floor"}}),
            )
            .unwrap();
        for tool in ["renderdoc_open", "renderdoc_settings"] {
            let settings = server
                .call(tool, &json!({"path": render.display().to_string()}))
                .unwrap();
            let settings: Value =
                serde_json::from_str(settings[0]["text"].as_str().unwrap()).unwrap();
            assert_eq!(settings["width"].as_u64(), Some(1200));
            assert_eq!(settings["height"].as_u64(), Some(900));
            assert_eq!(settings["preset"].as_str(), Some("wall-floor"));
        }
        let saved =
            render_doc::RenderDoc::load(&std::fs::read_to_string(&render).unwrap()).unwrap();
        assert_eq!(saved.width, 1200);
        // The command tools point to help instead of embedding every command in their description.
        let list = tools();
        let description = |name: &str| {
            list.as_array()
                .unwrap()
                .iter()
                .find(|tool| tool["name"] == name)
                .unwrap()["description"]
                .as_str()
                .unwrap()
                .to_string()
        };
        assert!(description("drawing_command").contains("help"));
        assert!(description("renderdoc_command").contains("help"));
        assert!(list.as_array().unwrap().iter().any(|t| t["name"] == "help"));
        // The project document is still open: the file tools changed no document state.
        assert!(server.assembly.is_some());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn export_glb_and_obj_offer_scene_formats_and_keep_project_instances() {
        let dir =
            std::env::temp_dir().join(format!("cabinetcraft-mcp-export-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mut s = Session::new(Project::new("Base 600"));
        s.execute(
            "material.add",
            &json!({"name": "Blanco 18 mm", "thickness": 18.0, "color": [242, 242, 240]}),
        )
        .unwrap();
        s.execute(
            "cabinet.add",
            &json!({"width": 600.0, "height": 720.0, "depth": 560.0, "material": "Blanco 18 mm", "doors": 1}),
        )
        .unwrap();
        let part = dir.join("base.cabprt");
        cabinetcraft_core::write(&part, s.project.save()).unwrap();
        let mut asm = Assembly::new("Kitchen", "John");
        asm.add(&part, Some("Left"), [0.0, 0.0, 0.0], 0.0).unwrap();
        asm.add(&part, Some("Right"), [1000.0, 0.0, 0.0], 90.0)
            .unwrap();
        let project = dir.join("kitchen.cabprj");
        cabinetcraft_core::write(&project, asm.save()).unwrap();

        let mut server = Server::default();
        server
            .call(
                "assembly_open",
                &json!({"path": project.display().to_string()}),
            )
            .unwrap();
        let glb = dir.join("kitchen.glb");
        server
            .call(
                "export",
                &json!({"kind": "glb", "path": glb.display().to_string()}),
            )
            .unwrap();
        let bytes = std::fs::read(&glb).unwrap();
        assert_eq!(&bytes[0..4], b"glTF");
        let obj = dir.join("kitchen.obj");
        server
            .call(
                "export",
                &json!({"kind": "obj", "path": obj.display().to_string()}),
            )
            .unwrap();
        let manifest: Value = serde_json::from_str(
            &std::fs::read_to_string(dir.join("kitchen.materials.json")).unwrap(),
        )
        .unwrap();
        assert_eq!(manifest["instances"].as_array().unwrap().len(), 2);
        assert_eq!(manifest["materials"][0]["color"], "#F2F2F0");
        let list = tools();
        let kinds = list
            .as_array()
            .unwrap()
            .iter()
            .find(|tool| tool["name"] == "export")
            .unwrap()["inputSchema"]["properties"]["kind"]["enum"]
            .as_array()
            .unwrap();
        assert!(kinds.contains(&json!("gltf")));
        assert!(kinds.contains(&json!("glb")));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn base64_matches_rfc4648() {
        assert_eq!(super::base64(b""), "");
        assert_eq!(super::base64(b"f"), "Zg==");
        assert_eq!(super::base64(b"fo"), "Zm8=");
        assert_eq!(super::base64(b"foo"), "Zm9v");
        assert_eq!(super::base64(b"foobar"), "Zm9vYmFy");
    }
}
