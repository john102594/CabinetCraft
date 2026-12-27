//! The path-addressed tools and the concurrent server, as an MCP client sees them.

use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

use serde_json::{Value, json};

struct Client {
    child: Child,
    stdin: ChildStdin,
    out: BufReader<ChildStdout>,
    id: u64,
}

impl Client {
    fn start(config: &Path) -> Self {
        Self::start_with(config, &[])
    }

    fn start_with(config: &Path, envs: &[(&str, &str)]) -> Self {
        let mut command = Command::new(env!("CARGO_BIN_EXE_cabinetcraft"));
        command
            .arg("mcp")
            .env("CABINETCRAFT_CONFIG_DIR", config)
            .env_remove("CABINETCRAFT_BLOODSHOT")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped());
        for (key, value) in envs {
            command.env(key, value);
        }
        let mut child = command.spawn().expect("the server starts");
        let stdin = child.stdin.take().unwrap();
        let out = BufReader::new(child.stdout.take().unwrap());
        let mut c = Client {
            child,
            stdin,
            out,
            id: 0,
        };
        let init = c.rpc(
            "initialize",
            json!({"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "t", "version": "0"}}),
        );
        assert_eq!(init["result"]["serverInfo"]["name"], "cabinetcraft");
        writeln!(
            c.stdin,
            "{}",
            json!({"jsonrpc": "2.0", "method": "notifications/initialized"})
        )
        .unwrap();
        c
    }

    fn send(&mut self, method: &str, params: Value) -> u64 {
        self.id += 1;
        let id = self.id;
        writeln!(
            self.stdin,
            "{}",
            json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params})
        )
        .unwrap();
        self.stdin.flush().unwrap();
        id
    }

    fn recv(&mut self) -> Value {
        let mut line = String::new();
        self.out.read_line(&mut line).unwrap();
        serde_json::from_str(&line).unwrap()
    }

    fn rpc(&mut self, method: &str, params: Value) -> Value {
        let id = self.send(method, params);
        loop {
            let v = self.recv();
            if v["id"] == id {
                return v;
            }
        }
    }

    fn call(&mut self, name: &str, args: Value) -> Value {
        self.rpc("tools/call", json!({"name": name, "arguments": args}))["result"].clone()
    }

    fn ok(&mut self, name: &str, args: Value) -> String {
        let r = self.call(name, args);
        assert!(r.get("isError").is_none(), "{name}: {r}");
        r["content"][0]["text"]
            .as_str()
            .unwrap_or_default()
            .to_string()
    }

    fn tools(&mut self) -> Vec<String> {
        let list = self.rpc("tools/list", json!({}));
        list["result"]["tools"]
            .as_array()
            .unwrap()
            .iter()
            .map(|t| t["name"].as_str().unwrap().to_string())
            .collect()
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "cabinetcraft-mcp-fast-{}-{name}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// A material library of the test: one 18 mm board.
fn library(config: &Path) {
    std::fs::create_dir_all(config).unwrap();
    let doc = json!({
        "materials": [{
            "name": "Test Board", "thickness": 18.0,
            "sheet": [2800.0, 2070.0], "coef": 1.2, "trim": 10.0, "kerf": 5.0
        }]
    });
    std::fs::write(config.join("materials.json"), doc.to_string()).unwrap();
}

fn json_text(t: &str) -> Value {
    serde_json::from_str(t).unwrap_or_else(|e| panic!("{e}: {t}"))
}

/// No document is ever opened: template_build, part_build, project_build, scene, render_front
/// with source and document_pdf with source each work on their own path.
#[test]
fn file_tools_work_without_an_open_document() {
    let dir = scratch("stateless");
    let config = dir.join("config");
    library(&config);
    let mut c = Client::start(&config);

    let tools = c.tools();
    for name in ["template_build", "part_build", "project_build", "scene"] {
        assert!(tools.iter().any(|t| t == name), "{name} is listed");
    }

    let part = dir.join("puerta.cabprt");
    let built = json_text(&c.ok(
        "template_build",
        json!({"template": "base_doors", "path": part, "material": "Test Board"}),
    ));
    assert_eq!(built["name"], "Base with doors");
    assert!(built["parts"].as_u64().unwrap() > 0);

    let before = json_text(&c.ok("scene", json!({"path": part})));
    assert_eq!(before["kind"], "part");
    let edited = json_text(&c.ok(
        "part_build",
        json!({
            "path": part,
            "commands": [{"command": "shelf.add", "params": {"cabinet": 1, "height": 300}}]
        }),
    ));
    assert!(edited["parts"].as_u64().unwrap() > before["parts"].as_u64().unwrap());
    assert_eq!(edited["check"], json!([]));

    // A failing command names itself and leaves the file as it was.
    let snapshot = std::fs::read_to_string(&part).unwrap();
    let bad = c.call(
        "part_build",
        json!({"path": part, "commands": [{"command": "shelf.add", "params": {"cabinet": 1, "height": 9000}}]}),
    );
    assert_eq!(bad["isError"], true, "{bad}");
    assert!(
        bad["content"][0]["text"]
            .as_str()
            .unwrap()
            .starts_with("shelf.add:"),
        "{bad}"
    );
    assert_eq!(std::fs::read_to_string(&part).unwrap(), snapshot);

    // A project of two template modules in one call, joined with next_to.
    let prj = dir.join("cocina.cabprj");
    let project = json_text(&c.ok(
        "project_build",
        json!({
            "path": prj,
            "name": "Cocina",
            "items": [
                {"template": "base_doors", "name": "Puerta", "material": "Test Board"},
                {"template": "base_drawers", "name": "Cajonera", "material": "Test Board",
                 "next_to": {"id": 1, "side": "right", "gap": 0.0}}
            ],
            "commands": [{"command": "group.add", "params": {"name": "Bajos", "members": [1, 2]}}]
        }),
    ));
    assert_eq!(project["instances"], 2);
    assert!(dir.join("parts").join("puerta.cabprt").is_file());
    assert!(dir.join("parts").join("cajonera.cabprt").is_file());

    let scene = json_text(&c.ok("scene", json!({"path": prj})));
    assert_eq!(scene["kind"], "project");
    assert_eq!(scene["instances"].as_array().unwrap().len(), 2);
    assert_eq!(scene["groups"][0]["name"], "Bajos");
    let width = scene["bounds"]["size"][0].as_f64().unwrap();
    assert!(
        (width - 1200.0).abs() < 1.0,
        "two 600 modules side by side: {width}"
    );

    // Render front of a project on disk, path only, and the PDF with the sheets page.
    let png = dir.join("front.png");
    let text = c.ok(
        "render_front",
        json!({"source": prj, "path": png, "return": "path", "width": 300}),
    );
    assert!(text.starts_with("Render:"), "{text}");
    let bytes = std::fs::read(&png).unwrap();
    assert_eq!(&bytes[..4], b"\x89PNG");
    let inline = c.ok("render_iso", json!({"source": prj, "width": 300}));
    let iso = c.call("render_iso", json!({"source": prj, "width": 300}));
    assert_eq!(iso["content"][0]["type"], "image", "{inline}");
    assert!(
        iso["content"][0]["data"]
            .as_str()
            .unwrap()
            .starts_with("iVBOR")
    );

    let pdf = dir.join("cocina.pdf");
    let text = c.ok(
        "document_pdf",
        json!({"source": prj, "path": pdf, "pages": "planos"}),
    );
    assert!(text.starts_with("Document:"), "{text}");
    assert!(std::fs::read(&pdf).unwrap().starts_with(b"%PDF"));

    let _ = std::fs::remove_dir_all(&dir);
}

/// `catalog` answers with every library in one call, with no open document.
#[test]
fn catalog_returns_every_library_in_one_call() {
    let dir = scratch("catalog");
    let config = dir.join("config");
    library(&config);
    let mut c = Client::start(&config);

    assert!(c.tools().iter().any(|t| t == "catalog"));
    let text = c.ok("catalog", json!({}));
    let catalog = json_text(&text);
    assert_eq!(catalog["materials"][0]["name"], "Test Board");
    for key in [
        "materials",
        "edges",
        "hardware",
        "methods",
        "mounts",
        "templates",
    ] {
        assert!(
            catalog.get(key).is_some(),
            "{key} is in the catalog: {text}"
        );
    }
    assert_eq!(catalog["templates"].as_array().unwrap().len(), 8);
    assert!(!catalog["mounts"]["types"].as_array().unwrap().is_empty());
    assert!(!catalog["hardware"].as_array().unwrap().is_empty());

    let _ = std::fs::remove_dir_all(&dir);
}

/// `help` lists the command names by scope and returns one command's parameters; the command
/// tool descriptions stay compact and point to it.
#[test]
fn help_lists_commands_and_returns_one_command() {
    let dir = scratch("help");
    let config = dir.join("config");
    library(&config);
    let mut c = Client::start(&config);

    assert!(c.tools().iter().any(|t| t == "help"));
    let all = json_text(&c.ok("help", json!({})));
    let scopes = all["commands"].as_object().unwrap();
    assert!(
        scopes["design"]
            .as_array()
            .unwrap()
            .contains(&json!("cabinet.add"))
    );
    assert!(
        scopes["assembly"]
            .as_array()
            .unwrap()
            .contains(&json!("instance.add"))
    );
    assert!(
        scopes["drawing"]
            .as_array()
            .unwrap()
            .contains(&json!("sheet.add"))
    );
    assert!(
        scopes["render"]
            .as_array()
            .unwrap()
            .contains(&json!("camera.set"))
    );

    let add = json_text(&c.ok("help", json!({"command": "cabinet.add"})));
    let matches = add["matches"].as_array().unwrap();
    assert_eq!(matches.len(), 1);
    assert_eq!(matches[0]["scope"], "design");
    assert!(
        matches[0]["help"].as_str().unwrap().contains("door_edge"),
        "{add}"
    );
    // A command name that exists in two scopes returns both unless scope picks one.
    let cut = json_text(&c.ok("help", json!({"command": "cut.run"})));
    assert!(cut["matches"].as_array().unwrap().len() >= 2, "{cut}");
    let design_cut = json_text(&c.ok("help", json!({"command": "cut.run", "scope": "design"})));
    assert_eq!(design_cut["matches"].as_array().unwrap().len(), 1);
    assert_eq!(design_cut["matches"][0]["scope"], "design");
    let bad = c.call("help", json!({"command": "nope.nope"}));
    assert_eq!(bad["isError"], true, "{bad}");
    let bad_scope = c.call("help", json!({"scope": "nope"}));
    assert_eq!(bad_scope["isError"], true, "{bad_scope}");

    // The command tools keep a short description and point to help instead of embedding every command.
    let tools = c.rpc("tools/list", json!({}));
    let list = tools["result"]["tools"].as_array().unwrap();
    let desc = |name: &str| {
        list.iter()
            .find(|t| t["name"] == name)
            .and_then(|t| t["description"].as_str())
            .unwrap()
            .to_string()
    };
    for name in [
        "command",
        "assembly_command",
        "drawing_command",
        "renderdoc_command",
    ] {
        let text = desc(name);
        assert!(text.contains("help"), "{name} points to help: {text}");
        assert!(
            text.len() < 2500,
            "{name} description is compact: {}",
            text.len()
        );
    }

    let _ = std::fs::remove_dir_all(&dir);
}

/// Two requests sent without waiting come back matched by id; two part_build calls on the same
/// file run one after the other, so both cabinets end up in it.
#[test]
fn parallel_requests_correlate_by_id_and_serialize_on_one_file() {
    let dir = scratch("parallel");
    let config = dir.join("config");
    library(&config);
    let mut c = Client::start(&config);

    // Two template builds in parallel, different files.
    let a = dir.join("a.cabprt");
    let b = dir.join("b.cabprt");
    let id_a = c.send(
        "tools/call",
        json!({"name": "template_build", "arguments": {"template": "base_doors", "path": a, "material": "Test Board"}}),
    );
    let id_b = c.send(
        "tools/call",
        json!({"name": "template_build", "arguments": {"template": "base_drawers", "path": b, "material": "Test Board"}}),
    );
    let mut replies = std::collections::HashMap::new();
    for _ in 0..2 {
        let v = c.recv();
        replies.insert(v["id"].as_u64().unwrap(), v);
    }
    for id in [id_a, id_b] {
        let r = &replies[&id]["result"];
        assert!(r.get("isError").is_none(), "{r}");
    }
    assert!(a.is_file() && b.is_file());
    assert_ne!(id_a, id_b);

    // Two builds of the same file at once: one waits for the other, so neither cabinet is lost.
    let shared = dir.join("shared.cabprt");
    let cmd = |width: f64| {
        json!({"path": shared, "commands": [
            {"command": "material.use", "params": {"name": "Test Board"}},
            {"command": "cabinet.add", "params": {"width": width, "height": 720, "depth": 560, "material": "Test Board"}}
        ]})
    };
    let id1 = c.send(
        "tools/call",
        json!({"name": "part_build", "arguments": cmd(500.0)}),
    );
    let id2 = c.send(
        "tools/call",
        json!({"name": "part_build", "arguments": cmd(600.0)}),
    );
    let mut replies = std::collections::HashMap::new();
    for _ in 0..2 {
        let v = c.recv();
        replies.insert(v["id"].as_u64().unwrap(), v);
    }
    for id in [id1, id2] {
        let r = &replies[&id]["result"];
        assert!(r.get("isError").is_none(), "{r}");
    }
    let text = std::fs::read_to_string(&shared).unwrap();
    let file = json_text(&text);
    let widths: Vec<f64> = file["cabinets"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["width"].as_f64().unwrap())
        .collect();
    assert_eq!(widths.len(), 2, "both builds are in the file: {widths:?}");
    assert!(
        widths.contains(&500.0) && widths.contains(&600.0),
        "{widths:?}"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

/// `command` batches, dry runs and template ids in cabinet.add; `parts summary` stays small.
#[test]
fn command_batches_dry_run_and_summary() {
    let dir = scratch("batch");
    let config = dir.join("config");
    library(&config);
    let mut c = Client::start(&config);

    c.ok("project_new", json!({"name": "Batch"}));
    let out = json_text(&c.ok(
        "command",
        json!({"commands": [
            {"command": "material.use", "params": {"name": "Test Board"}},
            {"command": "cabinet.add", "params": {"template": "base_doors", "material": "Test Board", "width": 600}},
            {"command": "shelf.add", "params": {"cabinet": 1, "height": 300}}
        ]}),
    ));
    assert_eq!(out["results"].as_array().unwrap().len(), 3);
    assert_eq!(out["results"][1]["result"]["id"], 1);

    // A dry run validates without changing the document.
    let dry = c.ok(
        "command",
        json!({"command": "project.rename", "params": {"name": "Nope"}, "dry_run": true}),
    );
    assert!(!dry.is_empty());
    let project = json_text(&c.ok("command", json!({"command": "project.get", "params": {}})));
    assert_eq!(project["name"], "Batch");

    // A failing batch leaves the project as it was and names the failing command.
    let before = c.ok("parts", json!({"summary": true}));
    let bad = c.call(
        "command",
        json!({"commands": [
            {"command": "cabinet.add", "params": {"width": 600, "height": 720, "depth": 560, "material": "Test Board"}},
            {"command": "shelf.add", "params": {"cabinet": 1, "height": 9000}}
        ]}),
    );
    assert_eq!(bad["isError"], true);
    assert!(
        bad["content"][0]["text"]
            .as_str()
            .unwrap()
            .contains("shelf.add"),
        "{bad}"
    );
    assert_eq!(c.ok("parts", json!({"summary": true})), before);

    let summary = json_text(&c.ok("parts", json!({"summary": true})));
    assert!(summary["parts"].as_u64().unwrap() > 0);
    assert_eq!(summary["materials"][0]["material"], "Test Board");

    // Assembling a project with one batch: instance.add with overrides and next_to.
    let part = dir.join("mod.cabprt");
    c.ok(
        "template_build",
        json!({"template": "base_doors", "path": part, "material": "Test Board"}),
    );
    c.ok("assembly_new", json!({"name": "Room"}));
    let placed = json_text(&c.ok(
        "assembly_command",
        json!({"commands": [
            {"command": "instance.add", "params": {"path": part, "name": "Left"}},
            {"command": "instance.add", "params": {"path": part, "name": "Right", "width": 500, "next_to": {"id": 1, "side": "right", "gap": 10}}}
        ]}),
    ));
    let right = &placed["results"][1]["result"];
    assert_eq!(right["id"], 2);
    assert_eq!(right["position"][0], 610.0, "{right}");
    let parts = json_text(&c.ok("assembly_parts", json!({"summary": true})));
    assert_eq!(parts["instances"], 2);

    let _ = std::fs::remove_dir_all(&dir);
}

#[cfg(unix)]
fn blood_stub(dir: &Path, log: &Path, copy: &Path) -> PathBuf {
    use std::os::unix::fs::PermissionsExt;
    let path = dir.join("stub-bloodshot.sh");
    let script = format!(
        r#"#!/bin/sh
printf '%s\n' "$@" > '{}'
SCENE=''
OUT=''
while [ $# -gt 0 ]; do
  case "$1" in
    --scene) SCENE="$2"; shift 2 ;;
    --out) OUT="$2"; shift 2 ;;
    *) shift ;;
  esac
done
cp "$SCENE" '{}'
printf '{{"renderer":"bloodshot-stub","width":640,"height":480,"duration_ms":321}}\n'
printf 'blood-output' > "$OUT"
"#,
        log.display(),
        copy.display()
    );
    std::fs::write(&path, script).unwrap();
    let mut perms = std::fs::metadata(&path).unwrap().permissions();
    perms.set_mode(0o755);
    std::fs::set_permissions(&path, perms).unwrap();
    path
}

#[cfg(unix)]
#[test]
fn render_blood_tools_use_the_stub_worker_and_report_missing_configuration() {
    let dir = scratch("blood");
    let config = dir.join("config");
    library(&config);
    let log = dir.join("args.log");
    let copy = dir.join("worker.glb");
    let worker = blood_stub(&dir, &log, &copy);

    let mut c = Client::start_with(
        &config,
        &[("CABINETCRAFT_BLOODSHOT", worker.to_str().unwrap())],
    );
    let tools = c.tools();
    assert!(tools.iter().any(|t| t == "render_blood"), "{tools:?}");
    assert!(tools.iter().any(|t| t == "render_blood_video"), "{tools:?}");

    let part = dir.join("base.cabprt");
    c.ok(
        "template_build",
        json!({"template": "base_doors", "path": part, "material": "Test Board"}),
    );
    let png = dir.join("still.png");
    let text = c.ok(
        "render_blood",
        json!({"source": part, "path": png, "width": 800, "height": 500, "view": "front", "open": true, "samples": 32, "return": "path"}),
    );
    assert!(text.starts_with("Render:"), "{text}");
    assert_eq!(std::fs::read(&png).unwrap(), b"blood-output");
    let args = std::fs::read_to_string(&log).unwrap();
    let args: Vec<&str> = args.lines().collect();
    assert_eq!(args[0], "still");
    let value = |flag: &str| {
        let i = args.iter().position(|a| *a == flag).unwrap();
        args[i + 1]
    };
    assert_eq!(value("--width"), "800");
    assert_eq!(value("--height"), "500");
    assert_eq!(value("--view"), "front");
    assert_eq!(value("--samples"), "32");
    assert!(args.contains(&"--open"));
    assert_eq!(&std::fs::read(&copy).unwrap()[..4], b"glTF");

    let mp4 = dir.join("film.mp4");
    let meta = c.ok(
        "render_blood_video",
        json!({"source": part, "path": mp4, "width": 640, "height": 360, "duration": 3.5, "fps": 24, "move": "turntable", "samples": 8}),
    );
    let meta = json_text(&meta);
    assert_eq!(meta["renderer"], "bloodshot-stub");
    assert_eq!(meta["width"], 640);
    assert_eq!(meta["height"], 480);
    assert_eq!(meta["duration_ms"], 321);
    assert_eq!(meta["duration"], 3.5);
    assert_eq!(meta["fps"], 24);
    assert_eq!(meta["move"], "turntable");
    assert_eq!(meta["path"], mp4.display().to_string());
    let args = std::fs::read_to_string(&log).unwrap();
    let args: Vec<&str> = args.lines().collect();
    assert_eq!(args[0], "video");
    assert_eq!(
        args[args.iter().position(|a| *a == "--move").unwrap() + 1],
        "turntable"
    );
    assert_eq!(
        args[args.iter().position(|a| *a == "--duration").unwrap() + 1],
        "3.5"
    );
    assert_eq!(
        args[args.iter().position(|a| *a == "--fps").unwrap() + 1],
        "24"
    );
    assert_eq!(std::fs::read(&mp4).unwrap(), b"blood-output");

    // On an open project document the shared render_blood tool uses its saved path.
    let prj = dir.join("kitchen.cabprj");
    c.ok(
        "project_build",
        json!({"path": prj, "name": "Kitchen", "items": [{"path": part, "name": "Base"}]}),
    );
    c.ok("assembly_open", json!({"path": prj}));
    let open_png = dir.join("open-project.png");
    let text = c.ok("render_blood", json!({"path": open_png, "return": "path"}));
    assert!(text.starts_with("Render:"), "{text}");
    assert_eq!(std::fs::read(&open_png).unwrap(), b"blood-output");

    // Without configuration the tool fails clearly, naming the env var and setting.
    let bare = dir.join("bare-config");
    std::fs::create_dir_all(&bare).unwrap();
    let mut missing = Client::start(&bare);
    let err = missing.call("render_blood", json!({"source": part, "path": png}));
    assert_eq!(err["isError"], true, "{err}");
    let text = err["content"][0]["text"].as_str().unwrap();
    assert!(text.contains("CABINETCRAFT_BLOODSHOT"), "{text}");
    assert!(text.contains("render.blood.command"), "{text}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[cfg(unix)]
fn blender_stub(dir: &Path, log: &Path, copy: &Path) -> PathBuf {
    use std::os::unix::fs::PermissionsExt;
    let path = dir.join("blender-stub.sh");
    let script = format!(
        r#"#!/bin/sh
printf '%s\n' "$@" > '{}'
SCENE=''
OUT=''
POSTER=''
while [ $# -gt 0 ]; do
  case "$1" in
    --scene) SCENE="$2"; shift 2 ;;
    --out) OUT="$2"; shift 2 ;;
    --poster) POSTER="$2"; shift 2 ;;
    *) shift ;;
  esac
done
cp "$SCENE" '{}'
printf '\211PNG\r\n\032\nfake' > "$OUT"
if [ -n "$POSTER" ]; then printf '\211PNG\r\n\032\nposter' > "$POSTER"; fi
printf '{{"renderer":"blender-stub","width":800,"height":500,"duration_ms":123}}\n'
"#,
        log.display(),
        copy.display()
    );
    std::fs::write(&path, script).unwrap();
    let mut perms = std::fs::metadata(&path).unwrap().permissions();
    perms.set_mode(0o755);
    std::fs::set_permissions(&path, perms).unwrap();
    path
}

#[cfg(unix)]
#[test]
fn render_blender_tools_use_the_stub_and_expose_presets() {
    let dir = scratch("blender-mcp");
    let config = dir.join("config");
    library(&config);
    let log = dir.join("args.log");
    let copy = dir.join("worker.glb");
    let worker = blender_stub(&dir, &log, &copy);

    let mut c = Client::start_with(
        &config,
        &[("CABINETCRAFT_BLENDER", worker.to_str().unwrap())],
    );
    let tools = c.tools();
    assert!(tools.iter().any(|t| t == "render_blender"), "{tools:?}");
    assert!(
        tools.iter().any(|t| t == "render_blender_video"),
        "{tools:?}"
    );

    let part = dir.join("base.cabprt");
    c.ok(
        "template_build",
        json!({"template": "base_doors", "path": part, "material": "Test Board"}),
    );
    let png = dir.join("still.png");
    let text = c.ok(
        "render_blender",
        json!({"source": part, "path": png, "preset": "draft", "view": "detail", "return": "path"}),
    );
    assert!(text.starts_with("Render:"), "{text}");
    assert!(std::fs::read(&png).unwrap().starts_with(b"\x89PNG"));
    let args = std::fs::read_to_string(&log).unwrap();
    let args: Vec<&str> = args.lines().collect();
    let value = |flag: &str| {
        let i = args.iter().position(|a| *a == flag).unwrap();
        args[i + 1]
    };
    assert!(args.contains(&"--background"));
    assert!(args.contains(&"still"));
    assert_eq!(value("--width"), "800");
    assert_eq!(value("--height"), "500");
    assert_eq!(value("--samples"), "32");
    assert_eq!(value("--view"), "detail");
    assert_eq!(&std::fs::read(&copy).unwrap()[..4], b"glTF");

    let mp4 = dir.join("film.mp4");
    let meta = c.ok(
        "render_blender_video",
        json!({"source": part, "path": mp4, "preset": "draft", "duration": 2.5, "fps": 12, "move": "crane"}),
    );
    let meta = json_text(&meta);
    assert_eq!(meta["renderer"], "blender-stub");
    assert_eq!(meta["duration"], 2.5);
    assert_eq!(meta["fps"], 12);
    assert_eq!(meta["move"], "crane");
    assert_eq!(meta["files"][0], mp4.display().to_string());
    assert_eq!(
        meta["files"][1],
        mp4.with_extension("png").display().to_string()
    );
    assert!(mp4.with_extension("png").is_file());
    let args = std::fs::read_to_string(&log).unwrap();
    let args: Vec<&str> = args.lines().collect();
    assert!(args.contains(&"video"));
    assert_eq!(
        args[args.iter().position(|a| *a == "--width").unwrap() + 1],
        "640"
    );
    assert_eq!(
        args[args.iter().position(|a| *a == "--samples").unwrap() + 1],
        "24"
    );
    assert_eq!(
        args[args.iter().position(|a| *a == "--duration").unwrap() + 1],
        "2.5"
    );
    assert_eq!(
        args[args.iter().position(|a| *a == "--fps").unwrap() + 1],
        "12"
    );
    assert_eq!(
        args[args.iter().position(|a| *a == "--move").unwrap() + 1],
        "crane"
    );

    let mut missing =
        Client::start_with(&config, &[("CABINETCRAFT_BLENDER", "/nonexistent/blender")]);
    let err = missing.call("render_blender", json!({"source": part, "path": png}));
    assert_eq!(err["isError"], true, "{err}");
    let text = err["content"][0]["text"].as_str().unwrap();
    assert!(text.contains("Blender"), "{text}");
    let _ = std::fs::remove_dir_all(&dir);
}
