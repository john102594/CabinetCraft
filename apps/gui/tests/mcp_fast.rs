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
        let mut child = Command::new(env!("CARGO_BIN_EXE_cabinetcraft"))
            .arg("mcp")
            .env("CABINETCRAFT_CONFIG_DIR", config)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .expect("the server starts");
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
