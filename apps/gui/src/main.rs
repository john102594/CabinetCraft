//! CabinetCraft window: project on the left, front view / parts / cutting in the center.
//! All project changes go through `Session::execute`, the same commands as the CLI and the future MCP.

// Windows release builds have no black console window (debug keeps it for `--screenshot` output and errors).
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

use std::path::PathBuf;

mod assistant;
mod assistant_docs;
mod blender_ui;
mod blood_ui;
mod catalog;
mod chrome;
mod components_ui;
mod connect;
mod dimension;
mod docs;
mod draw_doc;
mod editors;
mod expr;
mod hardware_ui;
mod i18n;
mod icons;
mod keys;
mod library;
mod live;
mod markdown;
mod new_doc;
mod profiles;
mod project;
mod render_doc;
mod render_preview;
mod settings;
mod snap;
mod structure;
mod textures;
mod theme;
mod theme_store;
mod tools;
mod updater;
mod versions;
mod viewport;

use craft_ui::docking::{Action, DockArea, DockStyle, Layout, Node, Permissions, StackEntry};
use craft_ui::layout::{SplitAxis, SplitSize};
use editors::{Cmds, text_field_named};

use cabinetcraft_core::design::{self, Part, Project, Session};
use cabinetcraft_core::i18n::bazis;
use cabinetcraft_core::job::{self, Job, MaterialCut};
use cabinetcraft_core::nest::{Engine, Params};
use cabinetcraft_core::panel::{self, Side};
use cabinetcraft_core::partlib;
use eframe::egui::{self, Color32, Rect, Stroke, StrokeKind, Vec2};
use serde_json::{Value, json};

fn main() -> eframe::Result {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    // Language of commands and the MCP server: `--lang ru` or CABINETCRAFT_LANG=ru (the window keeps its own setting).
    cabinetcraft_core::i18n::from_env();
    while let Some(i) = args
        .iter()
        .position(|a| a == "--lang" || a.starts_with("--lang="))
    {
        let (lang, n) = match args[i].strip_prefix("--lang=") {
            Some(l) => (l.to_string(), 1),
            None => (
                args.get(i + 1)
                    .filter(|l| !l.starts_with('-'))
                    .cloned()
                    .unwrap_or_default(),
                2,
            ),
        };
        cabinetcraft_core::i18n::set_language(&lang);
        args.drain(i..(i + n).min(args.len()));
    }
    // One program: a command or `mcp` runs without a window; anything else (nothing, a file) opens the window.
    match args.first().map(String::as_str) {
        Some("mcp") => {
            cabinetcraft_mcp::serve();
            return Ok(());
        }
        Some("--version" | "-V") => {
            println!("CabinetCraft {}", env!("CARGO_PKG_VERSION"));
            return Ok(());
        }
        Some(c) if cabinetcraft_cli::is_command(c) => std::process::exit(
            if cabinetcraft_cli::main(&args) == std::process::ExitCode::SUCCESS {
                0
            } else {
                1
            },
        ),
        _ => {}
    }
    let screenshot = args
        .iter()
        .position(|a| a == "--screenshot")
        .and_then(|i| args.get(i + 1))
        .map(PathBuf::from);
    let tab = args
        .iter()
        .position(|a| a == "--tab")
        .and_then(|i| args.get(i + 1))
        .cloned();
    // 3D mode for screenshots: solid | hidden | wire | xray.
    let mode = args
        .iter()
        .position(|a| a == "--mode")
        .and_then(|i| args.get(i + 1))
        .cloned();
    let file = args
        .iter()
        .enumerate()
        .find(|(i, a)| !a.starts_with("--") && (*i == 0 || !args[i - 1].starts_with("--")))
        .map(|(_, a)| a);
    updater::cleanup_old_files();
    let mut app = App::default();
    let pane = match tab.as_deref() {
        Some("parts") => Pane::Parts,
        Some("cut") => Pane::Cut,
        Some("library") => Pane::Library,
        Some("project") => Pane::Properties,
        _ => Pane::Model,
    };
    // Before a file opens: a document tab must not be sent back to the part editor.
    app.show_pane(pane);
    if let Some(f) = file {
        app.open(PathBuf::from(f));
    }
    // An explicit --tab wins over the tab the opened document lands on.
    if tab.is_some() {
        app.show_pane(pane);
    }
    app.screenshot = screenshot;
    app.viewport.mode = match mode.as_deref() {
        Some("hidden") => viewport::Mode::Hidden,
        Some("wire") => viewport::Mode::Wire,
        Some("xray") => viewport::Mode::XRay,
        Some("textured") => viewport::Mode::Textured,
        _ => viewport::Mode::Solid,
    };
    // No file means a full-window start page, as in cadcraft.
    app.start = (file.is_none() && tab.is_none()) || tab.as_deref() == Some("start");
    if args.iter().any(|a| a == "--new") {
        app.new_document();
        app.start = false;
    }
    if args.iter().any(|a| a == "--settings") {
        app.drafting = true;
        app.start = false;
    }
    if args.iter().any(|a| a == "--theme-store") {
        app.theme_store.open();
        app.start = false;
    }
    if args.iter().any(|a| a == "--ai-settings") {
        app.assistant.open_settings();
        app.start = false;
    }
    // A normal launch always lands on the start page with the new-document assistant, never in a
    // blank project. Opening a file or a screenshot flag keeps its own starting point.
    if file.is_none()
        && tab.is_none()
        && !args.iter().any(|a| {
            a == "--new" || a == "--settings" || a == "--theme-store" || a == "--ai-settings"
        })
    {
        app.start = true;
        app.new_document();
    }
    app.quad = args.iter().any(|a| a == "--quad");
    // For screenshots: doors and drawers open, fully or by the given share (0…1).
    if let Some(i) = args.iter().position(|a| a == "--open") {
        let f = args
            .get(i + 1)
            .and_then(|v| v.parse::<f32>().ok())
            .filter(|f| f.is_finite())
            .unwrap_or(1.0)
            .clamp(0.0, 1.0);
        app.open = (true, f);
    }
    // For screenshots: camera angles in degrees "yaw,pitch", look-at point "x,y,z" and scale (mm per pixel)
    // instead of fitting the model, so frames of different projects line up.
    let numbers = |key: &str| {
        args.iter()
            .position(|a| a == key)
            .and_then(|i| args.get(i + 1))
            .map(|v| {
                v.split(',')
                    .map(|n| n.trim().parse::<f32>().ok().filter(|n| n.is_finite()))
                    .collect::<Option<Vec<_>>>()
            })
    };
    match numbers("--view") {
        Some(Some(v)) if v.len() == 2 => app.viewport.set_view(v[0], v[1].clamp(-89.9, 89.9)),
        Some(_) => eprintln!("--view: expected yaw,pitch in degrees"),
        None => {}
    }
    match (numbers("--target"), numbers("--zoom")) {
        (Some(Some(t)), Some(Some(z))) if t.len() == 3 && z.len() == 1 && z[0] > 0.0 => {
            app.viewport.fixed = Some(([t[0], t[1], t[2]], z[0]))
        }
        (None, None) => {}
        _ => eprintln!("--target x,y,z and --zoom mm_per_px (above 0) go together"),
    }
    // For screenshots: the texture picker for a new material.
    if let Some(i) = args.iter().position(|a| a == "--pick-texture") {
        app.textures.open_for = Some(textures::Target::New);
        if let Some(q) = args.get(i + 1).filter(|q| !q.starts_with("--")) {
            app.textures.set_search(q);
        }
    }
    // For screenshots: how many frames to wait (so background previews have time to load).
    app.shot_frames = args
        .iter()
        .position(|a| a == "--frames")
        .and_then(|i| args.get(i + 1))
        .and_then(|v| v.parse().ok())
        .unwrap_or(5);
    // For screenshots: enable the "into opening" tool (horizontal | vertical | front | door | drawers) or a modify tool (move).
    match args
        .iter()
        .position(|a| a == "--tool")
        .and_then(|i| args.get(i + 1))
        .map(String::as_str)
    {
        Some("move") => app.modify = Some(tools::Modify::Move),
        Some("fasten") => app.fastening = true,
        Some(t @ ("horizontal" | "vertical" | "front" | "door" | "drawers")) => {
            let plane = ["horizontal", "vertical", "front", "door", "drawers"]
                .into_iter()
                .find(|p| *p == t)
                .unwrap_or("horizontal");
            app.toggle_fill(plane);
        }
        _ => {}
    }
    // For screenshots: exact placement parameters and a synthetic pointer over the front view.
    if let Some(i) = args.iter().position(|a| a == "--fill-exact") {
        let value = args
            .get(i + 1)
            .and_then(|v| v.parse::<f64>().ok())
            .unwrap_or(0.0);
        if let Some(t) = app.fill.as_mut() {
            t.exact = true;
            t.value = value;
        }
    }
    if let Some(i) = args.iter().position(|a| a == "--fill-count")
        && let Some(count) = args.get(i + 1).and_then(|v| v.parse::<u32>().ok())
        && let Some(t) = app.fill.as_mut()
    {
        t.count = count;
    }
    if args.iter().any(|a| a == "--fill-percent")
        && let Some(t) = app.fill.as_mut()
    {
        t.percent = true;
    }
    if let Some(i) = args.iter().position(|a| a == "--fill-reference") {
        let reference = match args.get(i + 1).map(String::as_str) {
            Some("opening") => design::fill::FillReference::Opening,
            Some("top") => design::fill::FillReference::Top,
            Some("right") => design::fill::FillReference::Right,
            _ => design::fill::FillReference::Cabinet,
        };
        if let Some(t) = app.fill.as_mut() {
            t.reference = reference;
        }
    }
    if let Some(i) = args.iter().position(|a| a == "--fill-hover")
        && let Some(raw) = args.get(i + 1)
    {
        let nums: Vec<f64> = raw
            .split(',')
            .filter_map(|n| n.trim().parse().ok())
            .collect();
        if nums.len() == 2 {
            app.viewport.fill_preview = Some([nums[0], nums[1]]);
            app.viewport.fill_hover = Some([nums[0], nums[1]]);
        }
    }
    if args.iter().any(|a| a == "--fill-apply")
        && let Some(at) = app.viewport.fill_hover.or(app.viewport.fill_preview)
    {
        app.fill_at(at);
        app.fill = None;
        app.viewport.fill_preview = None;
        app.viewport.fill_hover = None;
    }
    // For screenshots: select a part by number.
    if let Some(i) = args
        .iter()
        .position(|a| a == "--select")
        .and_then(|i| args.get(i + 1))
        .and_then(|v| v.parse().ok())
    {
        app.select(Some(i));
    }
    // For screenshots: open the collapsed property sections and pick the window size.
    app.expand_props = args.iter().any(|a| a == "--expand-props");
    app.collapse_part = args.iter().any(|a| a == "--collapse-part");
    app.shot_details = args.iter().any(|a| a == "--show-details");
    app.shot_priority = args.iter().any(|a| a == "--show-priority");
    app.shot_contour = args.iter().any(|a| a == "--show-contour");
    app.shot_props_scroll = args
        .iter()
        .position(|a| a == "--props-scroll")
        .and_then(|i| args.get(i + 1))
        .and_then(|v| v.parse::<f32>().ok());
    if args.iter().any(|a| a == "--props-tall")
        && let Some(Node::Split { first, .. }) = app.layout.root.as_mut()
        && let Node::Split { size, .. } = first.as_mut()
    {
        *size = SplitSize::Ratio(0.04);
    }
    let window_size = args
        .iter()
        .position(|a| a == "--window-size")
        .and_then(|i| args.get(i + 1))
        .and_then(|v| {
            let parts: Vec<f32> = v
                .split(',')
                .filter_map(|n| n.trim().parse::<f32>().ok().filter(|n| *n > 0.0))
                .collect();
            (parts.len() == 2).then_some([parts[0], parts[1]])
        })
        .unwrap_or([1400.0, 900.0]);
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size(window_size)
            .with_title("CabinetCraft")
            .with_icon(
                eframe::icon_data::from_png_bytes(include_bytes!("../assets/icon.png"))
                    .expect("bundled icon is a valid PNG"),
            ),
        ..Default::default()
    };
    eframe::run_native(
        "cabinetcraft",
        options,
        Box::new(move |cc| {
            // cadcraft theme; icon tooltips appear almost immediately.
            theme::apply(&cc.egui_ctx);
            // The accessibility tree feeds screen readers and desktop agents (agent-desktop, MCP).
            cc.egui_ctx.enable_accesskit();
            // Screenshots stay the same whatever scale the user picked.
            if app.screenshot.is_none() {
                cc.egui_ctx.set_zoom_factor(app.settings.scale);
            }
            // MCP commands go to the open tab (not for screenshots).
            if app.screenshot.is_none() {
                app.live =
                    live::listen(&cabinetcraft_core::live::socket_path(), cc.egui_ctx.clone());
            }
            Ok(Box::new(app))
        }),
    )
}

/// Window panes (layout via craft-ui docking).
#[derive(PartialEq, Eq, Hash, Clone, Copy, Debug)]
enum AuxKind {
    Project,
    Drawing,
    Render,
}

/// Kind of the active tab, for autosaved versions: its own Save is the text a snapshot keeps.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum DocumentKind {
    Part,
    Project,
    Drawing,
    Render,
}

#[derive(PartialEq, Eq, Hash, Clone, Copy, Debug)]
enum Pane {
    Model,
    Parts,
    Cut,
    Structure,
    Properties,
    Library,
}

impl Pane {
    fn label(self) -> &'static str {
        match self {
            Pane::Model => "3D",
            Pane::Parts => "Parts",
            Pane::Cut => "Cutting",
            Pane::Structure => "Model structure",
            Pane::Properties => "Properties",
            Pane::Library => "Hardware",
        }
    }
}

/// Default layout: a parametric editor. The left column is split 50/50 between the model tree above
/// and the properties below; the center holds the 3D/parts/cutting views; the AI chat is the right
/// panel (drawn by the window outside the dock). Tools live in the horizontal icon bar above.
/// Panes collapse with the header button and can be dragged elsewhere or out as a window.
fn default_layout() -> Layout<Pane> {
    let tabs = |panels: Vec<Pane>| Box::new(Node::Tabs { panels, active: 0 });
    let stack = |entries: Vec<(Pane, bool, Option<f32>)>| {
        Box::new(Node::Stack {
            entries: entries
                .into_iter()
                .map(|(panel, open, height)| StackEntry {
                    panel,
                    open,
                    height,
                })
                .collect(),
        })
    };
    Layout {
        root: Some(Node::Split {
            axis: SplitAxis::Horizontal,
            size: SplitSize::FixedFirst(380.0),
            first: Box::new(Node::Split {
                axis: SplitAxis::Vertical,
                size: SplitSize::Ratio(0.5),
                first: stack(vec![(Pane::Structure, true, None)]),
                second: stack(vec![
                    (Pane::Properties, true, None),
                    (Pane::Library, false, None),
                ]),
            }),
            second: tabs(vec![Pane::Model]),
        }),
        floating: Vec::new(),
    }
}

/// Layout shown while a tool configuration panel takes the left sidebar: only the model canvas
/// remains; the Model structure and Properties panes (and their library tab) are hidden until the
/// tool closes and the user layout returns untouched.
fn tool_layout() -> Layout<Pane> {
    Layout {
        root: Some(Node::Tabs {
            panels: vec![Pane::Model],
            active: 0,
        }),
        floating: Vec::new(),
    }
}

/// Panes can't be closed (there'd be no way to bring them back), but they move and detach.
fn permissions(p: &Pane) -> Permissions {
    // The center canvas has no tab strip and is fixed, as in cadcraft; the view is chosen in the top bar.
    if *p == Pane::Model {
        Permissions::PROTECTED
    } else {
        Permissions {
            closable: false,
            ..Permissions::default()
        }
    }
}

/// A Bazis script with open windows.
struct ScriptWin {
    name: String,
    rt: Option<script::Runtime>,
    /// Result once the script has finished (messages, error).
    done: Option<script::Run>,
}

/// Script window event: a click or a new field value.
enum ScriptEvent {
    Click(i64),
    Change(i64, &'static str, Value),
}

/// Script window control from its description (JSON from `__forms()`).
fn script_control(ui: &mut egui::Ui, c: &Value, ev: &mut Vec<ScriptEvent>) {
    let id = c["__id"].as_i64().unwrap_or(-1);
    let caption = c["Caption"].as_str().unwrap_or("");
    let kids = |ui: &mut egui::Ui, ev: &mut Vec<ScriptEvent>| {
        for k in c["Children"].as_array().into_iter().flatten() {
            script_control(ui, k, ev);
        }
    };
    if c["Visible"] == json!(false) {
        return;
    }
    match c["Kind"].as_str().unwrap_or("") {
        "Form" | "GroupBox" | "Group" | "Panel" | "Tab" | "TabSheet" => {
            if caption.is_empty() || c["Kind"] == "Form" {
                kids(ui, ev);
            } else {
                ui.group(|ui| {
                    ui.strong(caption);
                    kids(ui, ev);
                });
            }
        }
        "Label" => {
            ui.label(if caption.is_empty() {
                c["Text"].as_str().unwrap_or("")
            } else {
                caption
            });
        }
        "Button" | "ImageButton" => {
            if ui
                .button(if caption.is_empty() {
                    "Button"
                } else {
                    caption
                })
                .clicked()
            {
                ev.push(ScriptEvent::Click(id));
            }
        }
        "CheckBox" | "Bool" | "RadioButton" => {
            let key = if c["Kind"] == "Bool" {
                "Value"
            } else {
                "Checked"
            };
            let mut v = c[key].as_bool().unwrap_or(false);
            if ui.checkbox(&mut v, caption).changed() {
                ev.push(ScriptEvent::Change(id, key, json!(v)));
                ev.push(ScriptEvent::Click(id));
            }
        }
        "Number" => {
            ui.horizontal(|ui| {
                ui.label(caption);
                let key = if c.get("Value").is_some() {
                    "Value"
                } else {
                    "Text"
                };
                let mut v = c[key]
                    .as_f64()
                    .or_else(|| {
                        c[key]
                            .as_str()
                            .and_then(|s| s.replace(',', ".").parse().ok())
                    })
                    .unwrap_or(0.0);
                if crate::expr::add(ui, &mut v, |d| d.speed(1.0)).changed() {
                    ev.push(ScriptEvent::Change(id, "Value", json!(v)));
                }
            });
        }
        "ComboBox" | "Combo" | "ListBox" => {
            let items: Vec<String> = c["Items"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|v| v.as_str().map_or(v.to_string(), str::to_string))
                .collect();
            let mut i = c["ItemIndex"].as_i64().unwrap_or(-1);
            ui.horizontal(|ui| {
                ui.label(caption);
                let shown = usize::try_from(i)
                    .ok()
                    .and_then(|k| items.get(k))
                    .cloned()
                    .unwrap_or_default();
                egui::ComboBox::from_id_salt(("script", id))
                    .selected_text(shown)
                    .show_ui(ui, |ui| {
                        for (k, it) in items.iter().enumerate() {
                            ui.selectable_value(&mut i, k as i64, it);
                        }
                    });
            });
            if Some(i) != c["ItemIndex"].as_i64() {
                ev.push(ScriptEvent::Change(id, "ItemIndex", json!(i)));
            }
        }
        _ => {
            // Text fields and everything else with text.
            ui.horizontal(|ui| {
                if !caption.is_empty() {
                    ui.label(caption);
                }
                let key = if c["Kind"] == "String" {
                    "Value"
                } else {
                    "Text"
                };
                let mut t = c[key]
                    .as_str()
                    .map_or_else(|| c[key].to_string(), str::to_string);
                if ui.text_edit_singleline(&mut t).changed() {
                    ev.push(ScriptEvent::Change(id, key, json!(t)));
                }
            });
        }
    }
}

/// Fastener model library in the window.
struct Library {
    /// Model folders; one tree per folder. Remembered in settings.
    dirs: Vec<String>,
    models: Vec<cabinetcraft_core::library::ModelInfo>,
    errors: Vec<String>,
    search: String,
    thumbs: library::Thumbs,
    /// Folders already scanned (otherwise scan when the tab is shown).
    scanned: bool,
    /// Background folder scan in progress: the result arrives here (the window doesn't freeze on hundreds of models).
    pending: Option<
        std::sync::mpsc::Receiver<(Vec<cabinetcraft_core::library::ModelInfo>, Vec<String>)>,
    >,
}

impl Library {
    fn new(dirs: Vec<String>) -> Self {
        let mut lib = Library {
            dirs,
            models: Vec::new(),
            errors: Vec::new(),
            search: String::new(),
            thumbs: Default::default(),
            scanned: false,
            pending: None,
        };
        // Right at startup, in the background, so everything is ready when the tab opens.
        lib.scan();
        lib
    }

    /// Rescan all folders on a background thread.
    fn scan(&mut self) {
        let dirs = self.dirs.clone();
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let (mut models, mut errors) = (Vec::new(), Vec::new());
            for d in &dirs {
                let (m, e) = cabinetcraft_core::library::scan(std::path::Path::new(d));
                if m.is_empty() && e.is_empty() {
                    errors.push(format!("no .fr3d models in “{d}”"));
                }
                models.extend(m);
                errors.extend(e);
            }
            let _ = tx.send((models, errors));
        });
        self.pending = Some(rx);
        self.scanned = true;
    }

    /// Collect the background scan result if ready; true means still running.
    fn poll(&mut self) -> bool {
        let Some(rx) = &self.pending else {
            return false;
        };
        match rx.try_recv() {
            Ok((models, errors)) => {
                (self.models, self.errors) = (models, errors);
                self.thumbs.clear();
                self.pending = None;
                false
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => true,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                self.pending = None;
                false
            }
        }
    }
}

/// PNG → egui image.
fn decode_png(data: &[u8]) -> Option<egui::ColorImage> {
    let mut dec = png::Decoder::new(std::io::Cursor::new(data));
    dec.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut r = dec.read_info().ok()?;
    let mut buf = vec![0; r.output_buffer_size()];
    let info = r.next_frame(&mut buf).ok()?;
    let px = &buf[..info.buffer_size()];
    let rgba: Vec<u8> = match info.color_type {
        png::ColorType::Rgba => px.to_vec(),
        png::ColorType::Rgb => px.chunks(3).flat_map(|c| [c[0], c[1], c[2], 255]).collect(),
        png::ColorType::Grayscale => px.iter().flat_map(|&g| [g, g, g, 255]).collect(),
        png::ColorType::GrayscaleAlpha => px
            .chunks(2)
            .flat_map(|c| [c[0], c[0], c[0], c[1]])
            .collect(),
        _ => return None,
    };
    Some(egui::ColorImage::from_rgba_unmultiplied(
        [info.width as usize, info.height as usize],
        &rgba,
    ))
}

/// What a click on the panel contour diagram does.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum ContourTool {
    /// Apply or remove edge banding on an edge.
    Edge,
    /// Round the corner at a vertex.
    Round,
    /// Chamfer the corner.
    Chamfer,
    /// Round cutout at a point.
    Hole,
    /// Groove along a straight edge.
    Groove,
}

/// Door system placed by the "into opening" tool.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum DoorSystem {
    /// Hinged leaves (single or double, overlay, half overlay or inset).
    Hinged,
    /// A two-leaf sliding system in front of the opening.
    Sliding,
}

impl DoorSystem {
    const ALL: [DoorSystem; 2] = [DoorSystem::Hinged, DoorSystem::Sliding];

    fn label(self) -> &'static str {
        match self {
            DoorSystem::Hinged => "Hinged",
            DoorSystem::Sliding => "Sliding",
        }
    }
}

/// Number of hinged leaves of a door placed into an opening.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum DoorLeaves {
    Single,
    Double,
}

impl DoorLeaves {
    const ALL: [DoorLeaves; 2] = [DoorLeaves::Single, DoorLeaves::Double];

    fn label(self) -> &'static str {
        match self {
            DoorLeaves::Single => "Simple",
            DoorLeaves::Double => "Double",
        }
    }

    fn double(self) -> bool {
        self == DoorLeaves::Double
    }
}

/// Mounting of a hinged door relative to the opening.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum DoorMount {
    Overlay,
    Half,
    Inset,
}

impl DoorMount {
    const ALL: [DoorMount; 3] = [DoorMount::Overlay, DoorMount::Half, DoorMount::Inset];

    fn label(self) -> &'static str {
        match self {
            DoorMount::Overlay => "Overlay",
            DoorMount::Half => "Half overlay",
            DoorMount::Inset => "Inset",
        }
    }

    /// `door.add` mounting parameter.
    fn as_str(self) -> &'static str {
        match self {
            DoorMount::Overlay => "overlay",
            DoorMount::Half => "half",
            DoorMount::Inset => "inset",
        }
    }
}

/// A character typed while positioning the fill ghost: digits, a decimal point, a leading minus.
fn fill_type_char(typed: &mut String, c: char) -> bool {
    let ok = c.is_ascii_digit()
        || (c == '-' && typed.is_empty())
        || (matches!(c, '.' | ',') && !typed.contains(['.', ',']));
    if ok {
        typed.push(c);
    }
    ok
}

/// Mode for placing a panel into an opening (like "~" in Bazis).
#[derive(Clone)]
struct FillTool {
    /// horizontal | vertical | front: a panel; door: a door; drawers: drawers.
    plane: &'static str,
    material: String,
    /// Gaps from the boundaries in contour axes (see the `panel.fill` command).
    gaps: [f64; 4],
    /// Exact placement mode for horizontal/vertical panels: use `value` instead of the click
    /// coordinate along the placement axis.
    exact: bool,
    /// Reference of `value`: the cabinet corner or the opening boundary.
    reference: design::fill::FillReference,
    /// Height Y (horizontal), position X (vertical) or depth Z (front) from `reference`.
    value: f64,
    /// Front panel custom width/height; 0 — fill the opening.
    width: f64,
    height: f64,
    /// Exact value is a percentage of the reference span instead of millimetres.
    percent: bool,
    /// How many panels to add: more than one are spread evenly in the opening.
    count: u32,
    /// Digits typed directly while the ghost is under the pointer.
    typed: String,
    /// Door system: hinged leaves or sliding.
    door_system: DoorSystem,
    /// Hinged leaves: one or two.
    door_leaves: DoorLeaves,
    /// Hinged door mounting: overlay, half overlay or inset.
    door_mount: DoorMount,
    /// Door edge banding; none — a raw edge.
    edge: Option<String>,
    /// Gap between the door and the opening, mm.
    gap: f64,
    /// Drawers: overlay, half-overlay, inset.
    mount: &'static str,
    /// Drawers into an opening: how many fronts, sharing the opening height automatically.
    drawer_count: u32,
}

/// Selection: top-level object, tree panel (0 means a template part) and part number within the object.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
struct Sel {
    owner: u32,
    id: u32,
    nth: usize,
}

impl Sel {
    fn of(parts: &[Part], i: usize) -> Sel {
        let p = &parts[i];
        let nth = parts[..i]
            .iter()
            .filter(|q| q.owner == p.owner && q.id == p.id)
            .count();
        Sel {
            owner: p.owner,
            id: p.id,
            nth,
        }
    }

    /// Index of the selected part in the current parts list.
    fn find(&self, parts: &[Part]) -> Option<usize> {
        parts
            .iter()
            .enumerate()
            .filter(|(_, p)| p.owner == self.owner && p.id == self.id)
            .nth(self.nth)
            .map(|(i, _)| i)
    }
}

/// Number for display: to tenths of a mm, without computation noise (2341.9999999999927 → 2342) and "-0".
fn num(v: f64) -> String {
    let r = (v * 10.0).round() / 10.0;
    let r = if r == 0.0 { 0.0 } else { r };
    if r.fract() == 0.0 {
        format!("{r:.0}")
    } else {
        format!("{r:.1}")
    }
}

/// Export kinds: (what, menu item).
const EXPORTS: [(&str, &str); 17] = [
    ("html", "Cutting maps and production list (HTML)…"),
    ("xml", "BAZIS-Cutting project (XML)…"),
    ("spec", "Specification (CSV)…"),
    ("smeta", "Material estimate (CSV)…"),
    ("obj", "3D model (OBJ) for visualisation…"),
    ("glb", "3D model (glTF/GLB) for visualisation…"),
    ("gltf", "3D model (glTF JSON) for visualisation…"),
    ("b3d", "Bazis-Mebelshchik model (.b3d)…"),
    ("drawings", "Drawings: assembly and parts (printable HTML)…"),
    ("drawings_pdf", "Drawings (PDF)…"),
    ("cards_pdf", "Cutting maps (PDF)…"),
    ("render", "Render image (PNG) beside the project"),
    ("render_views", "Render 3 views: 3/4, front, detail"),
    ("render_settings", "Render settings…"),
    ("blood", "Render with Blood (PNG)…"),
    ("blood_video", "Animar con Blood…"),
    ("blender", "Render with Blender Cycles…"),
];

/// Output name for a render: <project>-front.png, <project>-detail.png, <project>-34.png.
fn render_path(project: &std::path::Path, suffix: &str) -> PathBuf {
    let stem = project
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "render".into());
    project.with_file_name(format!("{stem}{suffix}.png"))
}

/// Dialog choices to helper arguments. The angle is only sent for the orbit and
/// detail views; the front view is always straight on.
fn render_options(
    settings: &settings::RenderSettings,
    view: settings::RenderView,
) -> cabinetcraft_cli::render::RenderOptions {
    cabinetcraft_cli::render::RenderOptions {
        width: if settings.width >= 320 {
            settings.width
        } else {
            2400
        },
        height: if settings.height >= 200 {
            settings.height
        } else {
            1500
        },
        view: if settings.custom_angle && view != settings::RenderView::Front {
            Some((settings.yaw, settings.pitch))
        } else {
            None
        },
        shadows: settings.shadows,
        ceiling: settings.ceiling,
        front: view == settings::RenderView::Front,
        detail: view == settings::RenderView::Detail,
        target: None,
        zoom: None,
        supersample: None,
        // The part file has no opening or tone state; the render document carries its own.
        open_doors: 0.0,
        open_drawers: 0.0,
        projection: cabinetcraft_core::render_doc::Projection::Perspective,
        exposure: 0.0,
        white_balance: 6500,
        safe_frame: false,
        environment: None,
        environment_intensity: 1.0,
    }
}

/// Side panel: margin from the edges and scrolling.
fn side(ui: &mut egui::Ui, id: &str, scroll: Option<f32>, body: impl FnOnce(&mut egui::Ui)) {
    let mut area = egui::ScrollArea::vertical()
        .id_salt(id)
        .auto_shrink([false, false]);
    if let Some(offset) = scroll {
        area = area.vertical_scroll_offset(offset);
    }
    area.show(ui, |ui| {
        egui::Frame::new()
            .inner_margin(egui::Margin {
                left: 10,
                right: 10,
                top: 6,
                bottom: 8,
            })
            .show(ui, body);
    });
}

/// A state chip in the properties header (modified, inherited, read-only).
fn property_chip(ui: &mut egui::Ui, text: &str, color: Color32) {
    egui::Frame::new()
        .fill(color.gamma_multiply(0.16))
        .stroke(egui::Stroke::new(1.0, color.gamma_multiply(0.55)))
        .corner_radius(8)
        .inner_margin(egui::Margin::symmetric(6, 2))
        .show(ui, |ui| {
            ui.label(egui::RichText::new(text).small().color(color));
        });
}

/// Header of the Properties pane: identity, tree path, state chips and an optional reset action.
/// Returns true when the reset button was clicked.
fn property_header(
    ui: &mut egui::Ui,
    title: &str,
    breadcrumb: &str,
    chips: &[(String, Color32)],
    reset: Option<&str>,
) -> bool {
    let mut reset_clicked = false;
    let fill = ui.visuals().extreme_bg_color.gamma_multiply(0.55);
    egui::Frame::group(ui.style())
        .fill(fill)
        .inner_margin(egui::Margin::symmetric(8, 6))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    ui.label(egui::RichText::new(title).strong().size(15.0));
                    if !breadcrumb.is_empty() {
                        ui.label(egui::RichText::new(breadcrumb).small().weak());
                    }
                });
                if let Some(label) = reset {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.small_button(crate::i18n::t(label)).clicked() {
                            reset_clicked = true;
                        }
                    });
                }
            });
            if !chips.is_empty() {
                ui.horizontal_wrapped(|ui| {
                    for (text, color) in chips {
                        property_chip(ui, text, *color);
                    }
                });
            }
        });
    reset_clicked
}

/// A free name: `base`, or if taken, "base (2)", "base (3)"…
fn free_name(base: &str, taken: &[&str]) -> String {
    let base = base.trim();
    let stem = base
        .rsplit_once(" (")
        .filter(|(_, n)| n.trim_end_matches(')').parse::<u32>().is_ok())
        .map_or(base, |(s, _)| s);
    // From the stem each time: "Chipboard 16 (2)" left from another project becomes "Chipboard 16" again where that is free.
    std::iter::once(stem.to_string())
        .chain((2..).map(|k| format!("{stem} ({k})")))
        .find(|n| !taken.contains(&n.as_str()))
        .unwrap_or_default()
}

/// Right-click menu item (and the Delete key).
#[derive(Clone, Copy, PartialEq, Debug)]
enum MenuAct {
    Delete,
    Block,
    Explode,
    Deselect,
    /// Ask the AI chat to comment on or change the selected part.
    AskAi,
    /// Select every part of the same material as the clicked one.
    SameMaterial,
    /// A guide line at an edge of the selection: axis and which side (false — the low one).
    Guide(usize, bool),
    /// Add into the opening at a front-view point: plane (horizontal, vertical, front, door, drawers) and point in mm.
    AddAt(&'static str, [f64; 2]),
}

/// Commands that delete one selected part. A tree panel goes with its contents; a template part
/// maps to the parameter that generates it, so its dependants follow and never the whole unit.
/// Graphical edge-banding selector: a small panel diagram whose four edges are clickable
/// (banded edges are thick and colored, the rest thin); for non-rectangular contours, numbered
/// segment toggles. Returns the new banded set when the user changed it.
fn edge_sides_ui(ui: &mut egui::Ui, edges: &[panel::Edge], segments: usize) -> Option<Vec<usize>> {
    let mut banded: Vec<usize> = edges
        .iter()
        .map(|e| e.segment)
        .filter(|&s| s < segments)
        .collect();
    banded.sort_unstable();
    banded.dedup();
    let mut next = banded.clone();
    let mut changed = false;
    if segments == 4 {
        use egui::{Align2, Color32, FontId, Pos2, Rect, Sense, Stroke};
        ui.horizontal(|ui| {
            let size = egui::vec2(150.0, 70.0);
            let (resp, painter) = ui.allocate_painter(size, Sense::click());
            let rect = Rect::from_min_size(
                resp.rect.min + egui::vec2(8.0, 8.0),
                egui::vec2(size.x - 16.0, size.y - 16.0),
            );
            let accent = crate::theme::current().accent();
            let wood = Color32::from_rgb(225, 155, 70);
            let idle = Color32::from_gray(95);
            painter.rect_filled(
                rect,
                2.0,
                ui.visuals().extreme_bg_color.gamma_multiply(0.65),
            );
            let lines: [(usize, Pos2, Pos2, &str); 4] = [
                (0, rect.left_bottom(), rect.right_bottom(), "Bottom edge"),
                (1, rect.left_top(), rect.left_bottom(), "Left edge"),
                (2, rect.left_top(), rect.right_top(), "Top edge"),
                (3, rect.right_top(), rect.right_bottom(), "Right edge"),
            ];
            let mouse = ui
                .ctx()
                .pointer_hover_pos()
                .filter(|p| resp.rect.contains(*p));
            let dist = |p: Pos2, a: Pos2, b: Pos2| {
                let ab = b - a;
                let t = ((p - a).dot(ab) / ab.length_sq().max(1e-6)).clamp(0.0, 1.0);
                (a + ab * t - p).length()
            };
            let hovered = mouse.and_then(|p| {
                lines
                    .iter()
                    .map(|l| (l.0, dist(p, l.1, l.2)))
                    .filter(|(_, d)| *d < 12.0)
                    .min_by(|a, b| a.1.total_cmp(&b.1))
                    .map(|(seg, _)| seg)
            });
            for &(seg, a, b, _) in &lines {
                let on = banded.contains(&seg);
                let hot = hovered == Some(seg);
                let stroke = if hot {
                    Stroke::new(6.0, accent)
                } else if on {
                    Stroke::new(5.0, wood)
                } else {
                    Stroke::new(1.5, idle)
                };
                painter.line_segment([a, b], stroke);
            }
            painter.text(
                rect.center(),
                Align2::CENTER_CENTER,
                format!("{}/4", banded.len()),
                FontId::proportional(12.0),
                ui.visuals().weak_text_color(),
            );
            if let Some(seg) = hovered {
                let label = lines.iter().find(|l| l.0 == seg).map_or("", |l| l.3);
                resp.clone().on_hover_text(crate::i18n::t(label));
            }
            if resp.clicked()
                && let Some(seg) = hovered
            {
                changed = true;
                if banded.contains(&seg) {
                    next.retain(|&s| s != seg);
                } else {
                    next.push(seg);
                }
            }
            ui.vertical(|ui| {
                if ui.small_button(crate::i18n::t("All")).clicked() {
                    next = (0..segments).collect();
                    changed = true;
                }
                if ui.small_button(crate::i18n::t("None")).clicked() {
                    next.clear();
                    changed = true;
                }
            });
        });
    } else {
        ui.horizontal_wrapped(|ui| {
            for segment in 0..segments {
                let on = banded.contains(&segment);
                let label = crate::i18n::t(format!("Edge {}", segment + 1));
                if ui
                    .selectable_label(on, format!("{}", segment + 1))
                    .on_hover_text(label)
                    .clicked()
                {
                    changed = true;
                    if on {
                        next.retain(|&s| s != segment);
                    } else {
                        next.push(segment);
                    }
                }
            }
        });
        ui.horizontal(|ui| {
            if ui.small_button(crate::i18n::t("All")).clicked() {
                next = (0..segments).collect();
                changed = true;
            }
            if ui.small_button(crate::i18n::t("None")).clicked() {
                next.clear();
                changed = true;
            }
        });
    }
    next.sort_unstable();
    next.dedup();
    changed.then_some(next)
}

/// Ensures the chosen banding exists in the project before a command names it: copies it from
/// the global library when needed.
fn edge_name_for_project(project: &Project, name: Option<&str>, cmds: &mut Cmds) -> Option<String> {
    let name = name?;
    if !project.edges.iter().any(|e| e.name == name)
        && design::catalog::load_edges().iter().any(|l| l.name == name)
    {
        cmds.push(("edge.use", json!({ "name": name })));
    }
    Some(name.to_string())
}

/// Block path from the project root to the panel (`None` when the panel is not in the object tree).
fn panel_block_path(
    objects: &[design::Object],
    panel: u32,
    path: &mut Vec<u32>,
) -> Option<Vec<u32>> {
    for o in objects {
        match o {
            design::Object::Panel(p) if p.id == panel => return Some(path.clone()),
            design::Object::Block(b) => {
                path.push(b.id);
                if let Some(found) = panel_block_path(&b.children, panel, path) {
                    return Some(found);
                }
                path.pop();
            }
            _ => {}
        }
    }
    None
}

/// Structural parts a generated front can take an oversize against: the sides and nearest partitions
/// sideways, and the nearest front and horizontal board above and below. Each comes with its edge axis.
fn front_oversize_refs(
    project: Option<&Project>,
    parts: &[design::Part],
    part: &design::Part,
) -> Vec<(String, usize)> {
    use design::Kind;
    let cx = part.origin[0] + part.size[0] / 2.0;
    let cy = part.origin[1] + part.size[1] / 2.0;
    let same: Vec<&design::Part> = parts
        .iter()
        .filter(|p| p.owner == part.owner && p.key != part.key && p.kind != Kind::Back)
        .collect();
    let role = |p: &design::Part| {
        p.key
            .split_once(':')
            .map_or(String::new(), |(_, r)| r.to_string())
    };
    let mut out: Vec<(String, usize)> = Vec::new();
    let mut add = |key: &str, axis: usize| {
        if !out.iter().any(|(k, _)| k == key) {
            out.push((key.to_string(), axis));
        }
    };
    for side in ["left-side", "right-side"] {
        if let Some(p) = same.iter().find(|p| p.key.ends_with(&format!(":{side}"))) {
            add(&p.key, 0);
        }
    }
    let mut partitions: Vec<&design::Part> = same
        .iter()
        .copied()
        .filter(|p| role(p).starts_with("partition:"))
        .collect();
    partitions.sort_by(|a, b| {
        (a.origin[0] + a.size[0] / 2.0).total_cmp(&(b.origin[0] + b.size[0] / 2.0))
    });
    if let Some(p) = partitions
        .iter()
        .rev()
        .find(|p| p.origin[0] + p.size[0] / 2.0 < cx - 1.0)
    {
        add(&p.key, 0);
    }
    if let Some(p) = partitions
        .iter()
        .find(|p| p.origin[0] + p.size[0] / 2.0 > cx + 1.0)
    {
        add(&p.key, 0);
    }
    let x0 = part.origin[0];
    let x1 = x0 + part.size[0];
    let crosses = |p: &design::Part| p.origin[0] < x1 - 1.0 && p.origin[0] + p.size[0] > x0 + 1.0;
    let is_front = |p: &design::Part| matches!(p.kind, Kind::Door | Kind::Drawer);
    let part_path = project.and_then(|pr| {
        let mut path = Vec::new();
        panel_block_path(&pr.objects, part.id, &mut path)
    });
    // Drawer boxes live in nested blocks: their bottom panels are not the structural shelves that a
    // front takes an oversize against. A flat top-level block has path length 1 and keeps all panels.
    let nested_sibling = |p: &design::Part| {
        let Some(pr) = project else { return false };
        let Some(mine) = &part_path else { return false };
        if mine.len() < 2 || p.id == 0 {
            return false;
        }
        let mut path = Vec::new();
        panel_block_path(&pr.objects, p.id, &mut path)
            .is_some_and(|other| other.len() >= 2 && other.last() == mine.last())
    };
    let board = |p: &design::Part| {
        let r = role(p);
        if r == "top" || r == "bottom" || r.starts_with("shelf:") || r.starts_with("back-rail") {
            return true;
        }
        // Free tree panels have `tree:<id>` keys, not template role names: a horizontal body
        // panel is a shelf/stretcher by its geometry.
        p.id != 0
            && p.kind == Kind::Body
            && p.panel.frame.is_some_and(|f| f.z[1].abs() > 0.5)
            && !nested_sibling(p)
    };
    let vertical: Vec<&design::Part> = same
        .iter()
        .copied()
        .filter(|p| crosses(p) && (is_front(p) || board(p)))
        .collect();
    let mid_y = |p: &design::Part| p.origin[1] + p.size[1] / 2.0;
    for (fronts, above) in [(true, false), (true, true), (false, false), (false, true)] {
        let mut pick: Option<&design::Part> = None;
        for p in vertical
            .iter()
            .copied()
            .filter(|p| is_front(p) == fronts && board(p) != fronts)
        {
            if above {
                if mid_y(p) <= cy + 1.0 {
                    continue;
                }
                if pick.is_none_or(|q| mid_y(p) < mid_y(q)) {
                    pick = Some(p);
                }
            } else {
                if mid_y(p) >= cy - 1.0 {
                    continue;
                }
                if pick.is_none_or(|q| mid_y(p) > mid_y(q)) {
                    pick = Some(p);
                }
            }
        }
        if let Some(p) = pick {
            add(&p.key, 1);
        }
    }
    out
}

fn delete_cmds(project: &Project, part: &Part) -> Result<Vec<(&'static str, Value)>, String> {
    if part.id != 0 {
        return Ok(vec![("object.remove", json!({ "ids": [part.id] }))]);
    }
    let (owner, role) = part
        .key
        .split_once(':')
        .ok_or_else(|| format!("“{}” is not a part", part.key))?;
    let id: u32 = owner
        .parse()
        .map_err(|_| format!("“{}” is not a cabinet part", part.key))?;
    // Persistent element ids; before normalisation the ordinal is the id (element_ids).
    let index = |ids: &[u32], len: usize, uid: u32| -> Option<usize> {
        ids.iter().position(|&x| x == uid).or_else(|| {
            uid.checked_sub(1)
                .map(|i| i as usize)
                .filter(|&i| i < len && ids.get(i).copied().unwrap_or(0) == 0)
        })
    };
    if let Some(c) = project.cabinets.iter().find(|c| c.id == id) {
        if role == "back" {
            return Ok(vec![(
                "cabinet.set",
                json!({ "id": id, "back": null, "back_groove": null }),
            )]);
        }
        if let Some(uid) = role
            .strip_prefix("shelf:")
            .and_then(|x| x.parse::<u32>().ok())
        {
            let i = index(
                &c.shelves.iter().map(|s| s.id).collect::<Vec<_>>(),
                c.shelves.len(),
                uid,
            )
            .ok_or_else(|| format!("“{}” is gone", part.panel.name))?;
            return Ok(vec![("shelf.remove", json!({ "cabinet": id, "index": i }))]);
        }
        if let Some(uid) = role
            .strip_prefix("partition:")
            .and_then(|x| x.parse::<u32>().ok())
        {
            let i = index(&c.partition_ids, c.partitions.len(), uid)
                .ok_or_else(|| format!("“{}” is gone", part.panel.name))?;
            return Ok(vec![(
                "partition.remove",
                json!({ "cabinet": id, "index": i }),
            )]);
        }
        if role.starts_with("door:") {
            if c.doors == 0 {
                return Err(format!("“{}” is gone", part.panel.name));
            }
            return Ok(vec![(
                "cabinet.set",
                json!({ "id": id, "doors": c.doors - 1 }),
            )]);
        }
        if let Some(uid) = role
            .strip_prefix("drawer:")
            .and_then(|x| x.split(':').next())
            .and_then(|x| x.parse::<u32>().ok())
        {
            let i = index(&c.drawer_ids, c.drawers.len(), uid)
                .ok_or_else(|| format!("“{}” is gone", part.panel.name))?;
            let mut drawers = c.drawers.clone();
            drawers.remove(i);
            let mut drawer_ids = c.drawer_ids.clone();
            if i < drawer_ids.len() {
                drawer_ids.remove(i);
            }
            return Ok(vec![(
                "cabinet.set",
                json!({ "id": id, "drawers": drawers, "drawer_ids": drawer_ids }),
            )]);
        }
        return Err(crate::i18n::t(format!(
            "“{}” belongs to the cabinet construction: change the manufacturing method or use null panel in its properties; the cabinet always stays a cabinet",
            part.panel.name
        )));
    }
    if let Some(c) = project.corners.iter().find(|c| c.id == id) {
        if matches!(role, "back-x" | "back-z") {
            return Ok(vec![("corner.set", json!({ "id": id, "back": null }))]);
        }
        if let Some(uid) = role
            .strip_prefix("shelf:")
            .and_then(|x| x.parse::<u32>().ok())
        {
            let i = index(&c.shelf_ids, c.shelves.len(), uid)
                .ok_or_else(|| format!("“{}” is gone", part.panel.name))?;
            let mut shelves = c.shelves.clone();
            shelves.remove(i);
            let mut shelf_ids = c.shelf_ids.clone();
            if i < shelf_ids.len() {
                shelf_ids.remove(i);
            }
            return Ok(vec![(
                "corner.set",
                json!({ "id": id, "shelves": shelves, "shelf_ids": shelf_ids }),
            )]);
        }
        return Err(crate::i18n::t(format!(
            "“{}” belongs to the corner unit construction: change its parameters or manufacturing method; the corner unit always stays a corner unit",
            part.panel.name
        )));
    }
    if project.countertops.iter().any(|c| c.id == id) {
        return Ok(vec![("countertop.remove", json!({ "id": id }))]);
    }
    if let Some(s) = project.sliding.iter().find(|s| s.id == id) {
        if role.starts_with("leaf:") && s.n > 1 {
            return Ok(vec![(
                "sliding_door.set",
                json!({ "id": id, "n": s.n - 1 }),
            )]);
        }
        return Err(format!(
            "“{}” is the sliding door: change the sliding-door parameters",
            part.panel.name
        ));
    }
    Err(format!(
        "“{}” is not a part of the project",
        part.panel.name
    ))
}

/// Fields of the new material / edge banding form.
struct NewMaterial {
    name: String,
    thickness: f64,
    sheet: (f64, f64),
    coef: f64,
    /// Texture image (chosen in the texture library).
    texture: Option<String>,
}

#[derive(Clone, Default)]
struct LoadedFurniture {
    mesh: std::sync::Arc<Vec<cabinetcraft_core::panel::Tri>>,
    model: Option<std::sync::Arc<cabinetcraft_core::model3d::Model>>,
}

struct App {
    /// Our own project; none means a Bazis file is open read-only.
    session: Option<Session>,
    job: Job,
    path: Option<PathBuf>,
    /// Unique identity of the active document used for the chat key while it has no path.
    unsaved_id: u64,
    layout: Layout<Pane>,
    /// Selected parts; the last one is the primary (its properties are shown).
    selection: Vec<Sel>,
    /// Part index under the open context menu, so it can differ from the primary selection.
    menu_part: Option<usize>,
    /// Parameters of actions on the selection: move/copy (dx, dy, dz), axis, angle, number of copies.
    actions: ([f64; 3], char, f64, u32),
    /// Ctrl is held (this frame): a click adds to the selection.
    ctx_ctrl: bool,
    params: Params,
    /// The cut plan was opened and nested; it is nested again only when opened or asked to.
    cut_open: bool,
    /// The cut view must be nested again: it is only computed when the cut plan is opened, when
    /// “Optimise” is pressed or when the maps are exported — never while the model is edited.
    cuts_stale: bool,
    cuts: Vec<MaterialCut>,
    card: usize,
    show_doors: bool,
    error: Option<String>,
    status: String,
    new_material: NewMaterial,
    new_edge: (String, f64, f64, bool),
    /// The "New material" and "New edge banding" forms are open (via the button).
    adding: (bool, bool),
    /// New panel: plane and contour dimensions.
    #[cfg(test)]
    new_panel: (&'static str, f64, f64),
    /// "Panel into opening" mode in the front view: plane, material, gaps.
    fill: Option<FillTool>,
    /// Smart dimension tool: pick a free panel, then a reference part along one axis, in mm or %.
    dimension: Option<dimension::Tool>,
    /// All open projects; the active slot (`active`) holds a placeholder, the active one itself lives in the window fields.
    docs: Vec<docs::Doc>,
    active: usize,
    /// The active project has unsaved changes.
    dirty: bool,
    /// Ask "Save changes?" before closing a tab.
    close_ask: Option<docs::CloseAsk>,
    /// The window is being closed: the projects with unsaved changes are asked about one by one, then it closes.
    quitting: bool,
    /// The "Settings" window is open (language, grid).
    drafting: bool,
    /// The part library folders window is open.
    library_folders: Option<LibraryFolders>,
    /// The hardware library window.
    hardware_ui: hardware_ui::State,
    /// The "Render settings" window is open.
    render_settings: bool,
    /// Bloodshot render dialog and its background job.
    blood: Option<blood_ui::State>,
    /// Blender Cycles render dialog, preview viewer and background job.
    blender: Option<blender_ui::State>,
    /// Open project document (.cabprj) window.
    project: Option<project::State>,
    /// Open drawing document (.cabdraw) window.
    drawing_doc: Option<draw_doc::State>,
    /// Open render document (.cabredr) window.
    render_doc: Option<render_doc::State>,
    /// New-document wizard.
    new_doc: Option<new_doc::State>,
    /// Which non-part document is shown in the main area (its tab is active).
    aux_tab: Option<AuxKind>,
    /// Non-part document waiting for the unsaved-changes question.
    aux_close: Option<AuxKind>,
    /// The Open VSX theme store.
    theme_store: theme_store::State,
    /// GitHub release check and self-update window.
    updater: updater::State,
    /// Last time "Save as" opened its dialog, to ignore a double click.
    save_as_at: Option<std::time::Instant>,
    /// The start page is shown (instead of the work panes), like the "Start" tab in cadcraft.
    start: bool,
    /// Parts hidden with the eye icon in "Model structure" (not drawn in 3D or the front view).
    hidden: std::collections::HashSet<Sel>,
    /// Canvas view: 3D, front view, parts table or cutting (switched in the top bar).
    view: Pane,
    /// The "Fasteners" tool is active (parameters below the palette).
    fastening: bool,
    /// The "How to use" and "About" windows are open.
    help: bool,
    about: bool,
    /// "Manufacturing methods" window: open, and the library being edited.
    methods: bool,
    method_list: Vec<design::Method>,
    /// Method new cabinets use when the dialog leaves the choice open.
    method_default: Option<String>,
    /// Methods changed in the library that are applied to furniture of the open document.
    method_update: Option<Vec<MethodUpdate>>,
    /// "Bibliotecas" windows (board materials and edge bandings of this machine).
    catalog: catalog::State,
    /// The active selection-modifying tool (the "Tools" palette).
    modify: Option<tools::Modify>,
    /// Edging: edge banding, "Trim", allowance.
    edging: (Option<String>, bool, f64),
    /// Fastener model library: folder, found models, previews (textures by path), search string.
    library: Library,
    /// "Model analysis": problems found (the window is open while Some).
    problems: Option<Vec<design::analysis::Problem>>,
    /// Reusable profile library dialogs (save as profile, browse profiles).
    profiles_ui: profiles::State,
    /// "3D components" library window is open and its selected component name.
    components_open: bool,
    components_sel: Option<String>,
    /// The running Bazis script and its windows.
    script: Option<ScriptWin>,
    /// Texture folder (like "File paths → Textures" in Bazis).
    textures: textures::TextureLib,
    /// Selected furniture (it has no parts, so it is selected separately).
    furniture_sel: Option<u32>,
    /// Cabinet, corner unit or countertop chosen by its row in the model tree.
    object_sel: Option<u32>,
    /// Front-view point (mm) of the right-click that opened the context menu, when it is a viewport menu.
    menu_point: Option<[f64; 2]>,
    /// Settings kept between launches (fastener folders, language).
    settings: settings::Settings,
    /// AI chat panel, connectors and per-document conversation memory.
    assistant: assistant::State,
    /// Autosaved versions of the open documents (the config folder folder "versions").
    versions: versions::Store,
    /// The "Version history" window is open.
    versions_win: bool,
    /// Loaded furniture/component models by source path (meshes for picking, models for materials).
    meshes: std::collections::HashMap<String, LoadedFurniture>,
    /// Fastener to place between panels.
    fastener_kind: String,
    /// Cam lock (Minifix) cup outside the cabinet (inside by default).
    fastener_outside: bool,
    /// Contour diagram click action and its size (radius, chamfer leg, cutout radius), mm.
    contour_tool: (ContourTool, f64),
    /// New groove: width, depth, offset from the edge (mm), on the front face.
    groove: (f64, f64, f64, bool),
    screenshot: Option<PathBuf>,
    /// For screenshots: open the collapsed property sections so a tall capture shows everything.
    expand_props: bool,
    /// For screenshots: keep the Part section collapsed so the cabinet parameters fit.
    collapse_part: bool,
    /// For screenshots: open one property section at a time.
    shot_details: bool,
    shot_priority: bool,
    shot_contour: bool,
    /// For screenshots: initial scroll offset of the Properties pane, px.
    shot_props_scroll: Option<f32>,
    /// F12: where the next window capture goes, while the frame is being saved.
    pending_shot: Option<PathBuf>,
    frames: u32,
    /// Frame on which to capture the window (`--frames`).
    shot_frames: u32,
    /// MCP requests to the open tab (`live`).
    live: Option<std::sync::mpsc::Receiver<live::Request>>,
    /// Product parts with positions (or a build error), rebuilt in `refresh`.
    parts: Result<Vec<Part>, String>,
    /// Bumped on every change to parts or their visibility: the model view rebuilds its mesh.
    revision: u64,
    viewport: viewport::Viewport,
    /// "4 views" (like "Projections" in Bazis): front, left, top, and the main view is axonometric.
    quad: bool,
    /// In "4 views" one view is maximized to the whole area: 0 front, 1 left, 2 top, 3 is 3D.
    quad_max: Option<usize>,
    /// Waiting for a key press in settings: the new shortcut for this action.
    key_capture: Option<&'static str>,
    views: [viewport::Viewport; 3],
    /// Doors and drawers shown open: wanted (O) and how far open now (0…1, animated).
    open: (bool, f32),
    /// Motions and clashes for the current parts (its `revision` says which).
    open_cache: Option<viewport::Opening>,
    /// The ruler tool is on: its measurements (cleared when it is switched off).
    ruler: Option<viewport::Ruler>,
    /// The guide line tool is on: the axis and position of the number form.
    guiding: Option<GuideTool>,
    /// A guide line dragged in the front view: its index and where it is now, mm.
    guide_drag: Option<(usize, f64)>,
    /// The guide line in hand: caught on a part edge, it follows the mouse until a click.
    guide_place: Option<viewport::Placing>,
    /// The "New cabinet" window is open.
    new_cabinet: Option<tools::NewCabinet>,
}

/// The guide line tool is active (the line is placed with a click in the view).
#[derive(Clone, Copy, Debug)]
pub(crate) struct GuideTool;

/// A method edited in the library that is applied to furniture of the open document.
#[derive(Clone, Debug)]
struct MethodUpdate {
    method: String,
    furniture: Vec<String>,
}

/// Methods whose rules changed in the library and that apply to furniture of the project:
/// the names of the cabinets and corner units that use it. A project copy already matching the
/// library, or a method no furniture uses, asks nothing.
fn method_updates(
    old: &[design::Method],
    new: &[design::Method],
    project: &Project,
) -> Vec<MethodUpdate> {
    use crate::i18n::t;
    let mut updates = Vec::new();
    for m in new {
        let library_changed = old
            .iter()
            .find(|o| o.name == m.name)
            .is_none_or(|o| o.revision() != m.revision());
        if !library_changed {
            continue;
        }
        let Some(copy) = project.methods.iter().find(|p| p.name == m.name) else {
            continue;
        };
        if copy.revision() == m.revision() {
            continue;
        }
        let mut furniture = Vec::new();
        for c in &project.cabinets {
            if c.method.as_deref() == Some(m.name.as_str()) {
                furniture.push(format!("{} “{}”", t("Cabinet"), c.name));
            }
        }
        for c in &project.corners {
            if c.method.as_deref() == Some(m.name.as_str()) {
                furniture.push(format!("{} “{}”", t("Corner unit"), c.name));
            }
        }
        if !furniture.is_empty() {
            updates.push(MethodUpdate {
                method: m.name.clone(),
                furniture,
            });
        }
    }
    updates
}

/// The part library folders window: roots being edited and the last result.
pub(crate) struct LibraryFolders {
    pub open: bool,
    pub roots: Vec<PathBuf>,
    pub status: String,
}

impl LibraryFolders {
    fn new() -> Self {
        LibraryFolders {
            open: true,
            roots: partlib::roots(),
            status: String::new(),
        }
    }
}

impl Default for App {
    fn default() -> Self {
        let settings = settings::Settings::load();
        let installed: Vec<(String, theme::Tokens)> = settings
            .installed_themes
            .iter()
            .map(|t| (t.id.clone(), t.tokens))
            .collect();
        theme::init(&settings.theme, settings.custom_theme, &installed);
        i18n::set_language(&settings.language);
        let textures = textures::TextureLib::new(settings.texture_dirs.clone());
        let mut app = App {
            session: Some(Session::new(Project::new(&crate::i18n::t("New project")))),
            job: Job::from_project(Project::new(&crate::i18n::t("New project"))),
            path: None,
            unsaved_id: docs::next_unsaved_id(),
            layout: default_layout(),
            selection: Vec::new(),
            menu_part: None,
            actions: ([0.0; 3], 'x', 90.0, 1),
            ctx_ctrl: false,
            params: Params {
                sheet: (2800.0, 2070.0),
                kerf: 5.0,
                trim: 10.0,
            },
            cuts_stale: true,
            cut_open: false,
            cuts: Vec::new(),
            card: 0,
            show_doors: true,
            error: None,
            status: String::new(),
            methods: false,
            method_list: Vec::new(),
            method_default: None,
            method_update: None,
            catalog: catalog::State::default(),
            new_material: NewMaterial {
                name: crate::i18n::t("Chipboard 16"),
                thickness: 16.0,
                sheet: (2800.0, 2070.0),
                coef: 1.2,
                texture: None,
            },
            new_edge: (crate::i18n::t("PVC 0.4"), 0.4, 19.0, false),
            adding: (false, false),
            #[cfg(test)]
            new_panel: ("vertical", 560.0, 720.0),
            fill: None,
            modify: None,
            start: false,
            drafting: false,
            library_folders: None,
            hardware_ui: hardware_ui::State::default(),
            render_settings: false,
            blood: None,
            blender: None,
            project: None,
            drawing_doc: None,
            render_doc: None,
            new_doc: None,
            aux_tab: None,
            aux_close: None,
            theme_store: theme_store::State::default(),
            updater: updater::State::default(),
            save_as_at: None,
            versions: versions::Store::new(),
            versions_win: false,
            docs: vec![docs::Doc::empty()],
            active: 0,
            dirty: false,
            close_ask: None,
            quitting: false,
            help: false,
            fastening: false,
            view: Pane::Model,
            hidden: Default::default(),
            about: false,
            edging: (None, true, 0.0),
            contour_tool: (ContourTool::Edge, 50.0),
            groove: (4.0, 8.0, 16.0, false),
            fastener_kind: cabinetcraft_core::fasteners::library()
                .first()
                .map(|d| d.name.clone())
                .unwrap_or_default(),
            fastener_outside: false,
            library: Library::new(settings.library_dirs.clone()),
            script: None,
            problems: None,
            profiles_ui: profiles::State::default(),
            components_open: false,
            components_sel: None,
            furniture_sel: None,
            object_sel: None,
            menu_point: None,
            meshes: Default::default(),
            settings,
            assistant: assistant::State::default(),
            textures,
            screenshot: None,
            expand_props: false,
            collapse_part: false,
            shot_details: false,
            shot_priority: false,
            shot_contour: false,
            shot_props_scroll: None,
            pending_shot: None,
            frames: 0,
            shot_frames: 5,
            live: None,
            parts: Ok(Vec::new()),
            revision: 0,
            viewport: viewport::Viewport::default(),
            quad: false,
            quad_max: None,
            key_capture: None,
            ruler: None,
            guiding: None,
            guide_drag: None,
            guide_place: None,
            new_cabinet: None,
            dimension: None,
            open: (false, 0.0),
            open_cache: None,
            views: [
                viewport::Viewport::with_view(0.0, 0.0, "Front"),
                viewport::Viewport::with_view(90.0, 0.0, "Left"),
                viewport::Viewport::with_view(0.0, 89.9, "Top"),
            ],
        };
        app.refresh();
        app
    }
}

impl App {
    fn open(&mut self, path: PathBuf) {
        // Documents that are not a part open in their own window.
        if path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case(design::PROJECT_EXT))
        {
            self.open_project(path);
            return;
        }
        if path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case(design::DRAWING_EXT))
        {
            self.error = Some(crate::i18n::t("The drawing module is disabled"));
            return;
        }
        if path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case(design::RENDER_EXT))
        {
            self.open_render(path);
            return;
        }
        match Job::open(&path) {
            Ok(job) => {
                self.aux_tab = None;
                // An empty unsaved project is replaced by the file, otherwise the file opens in a new tab.
                if !self.current_is_blank() {
                    self.add_doc(docs::Doc::empty());
                }
                self.session = job.project.clone().map(Session::new);
                self.job = job;
                self.dirty = false;
                self.selection.clear();
                self.furniture_sel = None;
                self.object_sel = None;
                self.status = format!("Opened {}", path.display());
                chrome::remember(&path);
                self.start = false;
                self.show_pane(Pane::Model);
                self.path = Some(path);
                self.error = None;
                self.card = 0;
                self.cuts_stale = true;
                self.cut_open = false;
                self.refresh();
            }
            Err(e) => self.error = Some(e),
        }
    }

    /// Opens a project document in its own window.
    /// Opening another document of the same kind would replace the open one. Refuse while it has
    /// unsaved changes instead of losing them silently.
    fn project_open_guard(&mut self) -> bool {
        if self.project.as_ref().is_some_and(|p| p.dirty) {
            self.error = Some(crate::i18n::t(
                "Save the open project before opening another one.",
            ));
            return false;
        }
        true
    }

    fn drawing_open_guard(&mut self) -> bool {
        if self.drawing_doc.as_ref().is_some_and(|d| d.dirty) {
            self.error = Some(crate::i18n::t(
                "Save the open drawing before opening another one.",
            ));
            return false;
        }
        true
    }

    fn render_open_guard(&mut self) -> bool {
        if self.render_doc.as_ref().is_some_and(|r| r.dirty) {
            self.error = Some(crate::i18n::t(
                "Save the open render before opening another one.",
            ));
            return false;
        }
        true
    }

    fn open_project(&mut self, path: PathBuf) {
        if !self.project_open_guard() {
            return;
        }
        match project::State::open(&path) {
            Ok(p) => {
                self.project = Some(p);
                self.aux_tab = Some(AuxKind::Project);
                self.start = false;
                self.error = None;
                chrome::remember(&path);
            }
            Err(e) => self.error = Some(e),
        }
    }

    /// Opens the new-document wizard (cabinet, project or render).
    fn new_document(&mut self) {
        self.new_doc = Some(new_doc::State::default());
    }

    fn open_project_dialog(&mut self) {
        if let Some(p) = rfd::FileDialog::new()
            .add_filter(
                crate::i18n::t("CabinetCraft project"),
                &[design::PROJECT_EXT],
            )
            .pick_file()
        {
            self.open_project(p);
        }
    }

    fn open_drawing(&mut self, path: PathBuf) {
        if !self.drawing_open_guard() {
            return;
        }
        match draw_doc::State::open(&path) {
            Ok(d) => {
                self.drawing_doc = Some(d);
                self.aux_tab = Some(AuxKind::Drawing);
                self.start = false;
                self.error = None;
                chrome::remember(&path);
            }
            Err(e) => self.error = Some(e),
        }
    }

    fn open_render(&mut self, path: PathBuf) {
        if !self.render_open_guard() {
            return;
        }
        match render_doc::State::open(&path) {
            Ok(r) => {
                self.render_doc = Some(r);
                self.aux_tab = Some(AuxKind::Render);
                self.start = false;
                self.error = None;
                chrome::remember(&path);
            }
            Err(e) => self.error = Some(e),
        }
    }

    /// Rebuild the parts after a change.
    ///
    /// The cutting layout is not touched here: the optimizer is too slow to run while a
    /// dimension is dragged. The cut plan nests again when it is opened (`cut_view`), when
    /// “Optimise” is pressed and when the maps are exported.
    fn refresh(&mut self) {
        if let Some(s) = &self.session {
            self.job = Job::from_project(s.project.clone());
        }
        self.cuts_stale = true;
        self.parts = job::parts(&self.job);
        self.revision += 1;
    }

    /// Nests the cut view with the optimizer; it runs when the cut plan is opened and when the
    /// “Optimise” button is pressed.
    fn optimise(&mut self) {
        if let Some(s) = &self.session {
            self.job = Job::from_project(s.project.clone());
        }
        let (job, params) = (&self.job, self.params);
        self.cuts = job::cut_with(Engine::Optimizer, job, |m| job.params(m, params));
        self.cuts_stale = false;
        self.card = 0;
        self.revision += 1;
    }

    /// Command on the project; each is logged to the terminal (stderr), errors also to the status bar.
    fn exec(&mut self, cmd: &str, p: Value) {
        self.exec_ret(cmd, p);
    }

    /// Same, returning the command's response (e.g. `{id}` of the new object); `None` on error.
    fn exec_ret(&mut self, cmd: &str, mut p: Value) -> Option<Value> {
        let Some(s) = &mut self.session else {
            eprintln!("[command] {cmd}: no own project (a Bazis file is open read-only)");
            return None;
        };
        // New furniture follows the method marked as the default in the library unless the
        // command names one (or passes `method: null`).
        design::methods::fill_default(cmd, &mut p);
        match s.execute(cmd, &p) {
            Ok(r) => {
                eprintln!(
                    "[command] {cmd} {p} → {}",
                    if r.is_null() {
                        "ok".into()
                    } else {
                        r.to_string()
                    }
                );
                if !matches!(cmd, "parts" | "check" | "project.get") {
                    self.dirty = true;
                }
                self.error = None;
                self.refresh();
                Some(r)
            }
            Err(e) => {
                eprintln!("[error] {cmd} {p}: {e}");
                self.error = Some(e);
                None
            }
        }
    }

    /// Texture library window: the chosen image goes into the material or the new-material form.
    fn texture_window(&mut self, ctx: &egui::Context) {
        let current = match &self.textures.open_for {
            Some(textures::Target::New) => self.new_material.texture.clone(),
            Some(textures::Target::Material(name)) => self
                .session
                .as_ref()
                .and_then(|s| s.project.materials.iter().find(|m| &m.name == name))
                .and_then(|m| m.texture.clone()),
            None => return,
        };
        let picked = self.textures.window(ctx, current.as_deref());
        if self.textures.dirs() != self.settings.texture_dirs.as_slice() {
            self.settings.texture_dirs = self.textures.dirs().to_vec();
            self.settings.save();
        }
        let Some((target, path)) = picked else { return };
        let doc_dir = self
            .path
            .as_deref()
            .and_then(std::path::Path::parent)
            .map(std::path::Path::to_path_buf);
        let path = path.map(|p| cabinetcraft_core::assets::portable_string(&p, doc_dir.as_deref()));
        match target {
            textures::Target::New => self.new_material.texture = path,
            textures::Target::Material(name) => {
                self.exec("material.set", json!({ "name": name, "texture": path }))
            }
        }
    }

    /// Make a tab visible (active in its group). The part editor comes forward: the Start page and an
    /// open project, drawing or render document step aside.
    fn show_pane(&mut self, pane: Pane) {
        if matches!(pane, Pane::Model | Pane::Parts | Pane::Cut) {
            if pane != Pane::Cut {
                self.cut_open = false;
            }
            self.view = pane;
        } else {
            let _ = self.layout.apply(Action::Activate { panel: pane });
        }
        self.start = false;
        self.aux_tab = None;
    }

    /// "Model analysis": a window with the problems.
    fn analyze(&mut self) {
        let project = self
            .session
            .as_ref()
            .map(|s| s.project.clone())
            .unwrap_or_else(|| self.job.import());
        match design::analysis::analyze(&project) {
            Ok(p) => self.problems = Some(p),
            Err(e) => self.error = Some(e),
        }
    }

    /// Pick and run a Bazis script.
    fn pick_script(&mut self) {
        if self.session.is_some()
            && let Some(p) = rfd::FileDialog::new()
                .add_filter("BAZIS-Script", &["js"])
                .pick_file()
        {
            self.start_script(&p);
        }
    }

    /// New empty project (cutting parameters are kept).
    /// The new project opens in a new tab; open ones are left untouched.
    #[cfg(test)]
    fn new_project(&mut self) {
        self.add_doc(docs::Doc::empty());
        self.seed_library();
    }

    /// Copies every library material and edge banding into the active project. The library is optional: with no
    /// entries the project stays blank. Tests never touch the library of the person running them.
    fn seed_library(&mut self) {
        if !self.settings.seed_library || cfg!(test) {
            return;
        }
        // Each copy is a command, so undo and the parts build see them like any other change.
        for m in design::catalog::load_materials() {
            self.exec("material.use", json!({ "name": m.name }));
        }
        for e in design::catalog::load_edges() {
            self.exec("edge.use", json!({ "name": e.name }));
        }
        // Nothing has been edited yet: closing the fresh project asks nothing.
        self.dirty = false;
    }

    fn open_dialog(&mut self) {
        // Parts in the new and the former extension, plus the Bazis models.
        if let Some(p) = rfd::FileDialog::new()
            .add_filter(
                "CabinetCraft documents",
                &[
                    design::PART_EXT,
                    "dcraft",
                    design::PROJECT_EXT,
                    design::RENDER_EXT,
                    "b3d",
                    "fr3d",
                ],
            )
            .pick_file()
        {
            self.open(p);
        }
    }

    /// Bazis model (read-only) → our own project.
    fn make_editable(&mut self) {
        let old_key = self.assistant_part_key();
        self.assistant.discard_doc(&old_key);
        let p = self.job.import();
        self.status = format!("Parts imported: {}", p.panels().len());
        self.session = Some(Session::new(p));
        self.path = None;
        self.unsaved_id = docs::next_unsaved_id();
        self.cut_open = false;
        self.refresh();
    }

    fn can_undo(&self) -> bool {
        match self.aux_tab {
            Some(AuxKind::Project) => self.project.as_ref().is_some_and(|p| p.can_undo()),
            Some(_) => false,
            None => self.session.as_ref().is_some_and(|s| s.can_undo()),
        }
    }

    fn can_redo(&self) -> bool {
        match self.aux_tab {
            Some(AuxKind::Project) => self.project.as_ref().is_some_and(|p| p.can_redo()),
            Some(_) => false,
            None => self.session.as_ref().is_some_and(|s| s.can_redo()),
        }
    }

    fn undo(&mut self) {
        match self.aux_tab {
            Some(AuxKind::Project) => {
                if let Some(p) = &mut self.project {
                    p.undo();
                }
            }
            Some(_) => {}
            None => self.exec("undo", json!({})),
        }
    }

    fn redo(&mut self) {
        match self.aux_tab {
            Some(AuxKind::Project) => {
                if let Some(p) = &mut self.project {
                    p.redo();
                }
            }
            Some(_) => {}
            None => self.exec("redo", json!({})),
        }
    }

    fn save(&mut self, ask: bool) {
        // Save what the active tab shows: a project, drawing or render document saves its own file.
        if let Some(kind) = self.aux_tab {
            self.save_aux(kind, ask);
            return;
        }
        let Some(s) = &self.session else {
            self.error = Some("The Bazis model is open read-only".into());
            return;
        };
        if ask {
            // A double click queues two events. The first dialog is synchronous, so without this
            // guard the second event immediately opens another dialog after the first closes.
            if self
                .save_as_at
                .is_some_and(|t| t.elapsed() < std::time::Duration::from_secs(1))
            {
                return;
            }
            self.save_as_at = Some(std::time::Instant::now());
        }
        let mut path = match (&self.path, ask) {
            (Some(p), false) if design::is_part_file(p) => Some(p.clone()),
            _ => rfd::FileDialog::new()
                .add_filter("CabinetCraft part", &[design::PART_EXT])
                .set_file_name(format!("{}.{}", s.project.name, design::PART_EXT))
                .save_file(),
        };
        if let Some(p) = path.as_mut() {
            if p.extension()
                .is_none_or(|e| !e.eq_ignore_ascii_case(design::PART_EXT))
            {
                p.set_extension(design::PART_EXT);
            }
            if ask
                && let Some(stem) = p
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
            {
                self.adopt_document_name(stem);
            }
            if let Err(e) = self.save_to(p.clone()) {
                self.error = Some(e);
            }
        }
    }

    /// When a part is saved with a new file name, default placeholder document and single-cabinet
    /// names follow that name instead of keeping Cabinet 600.
    fn adopt_document_name(&mut self, stem: &str) {
        let Some(s) = &mut self.session else { return };
        let old = s.project.name.clone();
        let project_default = new_doc::is_placeholder_name(&old);
        if project_default {
            s.project.name = stem.to_string();
        }
        if s.project.cabinets.len() == 1
            && (project_default || new_doc::is_placeholder_name(&s.project.cabinets[0].name))
        {
            s.project.cabinets[0].name = stem.to_string();
        }
    }

    /// Save the project, drawing or render document of the active tab. "Save" writes its own file;
    /// "Save as" picks a new one and makes it the document's file.
    fn save_aux(&mut self, kind: AuxKind, ask: bool) {
        if ask {
            // A double click queues two events: the first dialog is synchronous, so the second one would open right after it closes.
            if self
                .save_as_at
                .is_some_and(|t| t.elapsed() < std::time::Duration::from_secs(1))
            {
                return;
            }
            self.save_as_at = Some(std::time::Instant::now());
        }
        if !ask {
            match kind {
                AuxKind::Project => {
                    if let Some(s) = &mut self.project {
                        s.save();
                    }
                }
                AuxKind::Drawing => {
                    if let Some(s) = &mut self.drawing_doc {
                        s.save();
                    }
                }
                AuxKind::Render => {
                    if let Some(s) = &mut self.render_doc {
                        s.save();
                    }
                }
            }
            return;
        }
        let (filter, ext, current) = match kind {
            AuxKind::Project => (
                "CabinetCraft project",
                design::PROJECT_EXT,
                self.project.as_ref().map(|s| s.path.clone()),
            ),
            AuxKind::Drawing => (
                "CabinetCraft drawing",
                design::DRAWING_EXT,
                self.drawing_doc.as_ref().map(|s| s.path.clone()),
            ),
            AuxKind::Render => (
                "CabinetCraft render",
                design::RENDER_EXT,
                self.render_doc.as_ref().map(|s| s.path.clone()),
            ),
        };
        let mut dialog = rfd::FileDialog::new().add_filter(filter, &[ext]);
        if let Some(name) = current
            .as_ref()
            .and_then(|p| p.file_name())
            .map(|n| n.to_string_lossy().into_owned())
        {
            dialog = dialog.set_file_name(name);
        }
        let Some(mut p) = dialog.save_file() else {
            return;
        };
        if p.extension().is_none_or(|e| !e.eq_ignore_ascii_case(ext)) {
            p.set_extension(ext);
        }
        let old_project_key = match kind {
            AuxKind::Project => self
                .project
                .as_ref()
                .map(|s| assistant::project_key(&s.path)),
            _ => None,
        };
        let written = match kind {
            AuxKind::Project => self.project.as_mut().map(|s| {
                let r = cabinetcraft_core::write(&p, s.doc.save());
                if r.is_ok() {
                    s.path = p.clone();
                    s.dirty = false;
                }
                r
            }),
            AuxKind::Drawing => self.drawing_doc.as_mut().map(|s| {
                let r = cabinetcraft_core::write(&p, s.doc.save());
                if r.is_ok() {
                    s.path = p.clone();
                    s.dirty = false;
                }
                r
            }),
            AuxKind::Render => self.render_doc.as_mut().map(|s| {
                let r = cabinetcraft_core::write(&p, s.doc.save());
                if r.is_ok() {
                    s.path = p.clone();
                    s.dirty = false;
                }
                r
            }),
        };
        match written {
            Some(Ok(())) => {
                if let Some(old_key) = old_project_key
                    && let Some(s) = &self.project
                {
                    let new_key = assistant::project_key(&s.path);
                    self.assistant.rekey_doc(&old_key, &new_key);
                }
                self.status = format!("Saved: {}", p.display());
                chrome::remember(&p);
            }
            Some(Err(e)) => self.error = Some(format!("{}: {e}", p.display())),
            None => {}
        }
    }

    /// Write our project to a file; it becomes the tab's file.
    fn save_to(&mut self, p: PathBuf) -> Result<(), String> {
        let old_key = self.assistant_part_key();
        let s = self
            .session
            .as_mut()
            .ok_or("The Bazis model is open read-only")?;
        // A part gets its stable id on the first save, so projects can track it across saves.
        s.project.ensure_uid();
        cabinetcraft_core::write(&p, s.project.save())
            .map_err(|e| format!("{}: {e}", p.display()))?;
        if let Err(e) = index_file(&p) {
            eprintln!("[library] {}: {e}", p.display());
        }
        self.status = format!("Saved: {}", p.display());
        self.dirty = false;
        chrome::remember(&p);
        self.path = Some(p);
        let new_key = self.assistant_part_key();
        self.assistant.rekey_doc(&old_key, &new_key);
        Ok(())
    }

    /// Saves the open part into a library folder (added as a root when missing) and indexes it.
    fn save_to_library(&mut self) {
        let Some(s) = &self.session else {
            self.error = Some(crate::i18n::t(
                "The Bazis model is read-only: make it editable first",
            ));
            return;
        };
        let name = format!(
            "{}.{}",
            s.project.name.trim().replace(['/', '\\'], "-"),
            design::PART_EXT
        );
        let roots = partlib::roots();
        let mut dialog = rfd::FileDialog::new()
            .add_filter(crate::i18n::t("CabinetCraft part"), &[design::PART_EXT])
            .set_file_name(name);
        if let Some(dir) = roots.iter().find(|p| p.is_dir()) {
            dialog = dialog.set_directory(dir);
        } else if let Some(dir) = design::catalog::config_dir() {
            dialog = dialog.set_directory(dir);
        }
        let Some(mut path) = dialog.save_file() else {
            return;
        };
        if path
            .extension()
            .is_none_or(|e| !e.eq_ignore_ascii_case(design::PART_EXT))
        {
            path.set_extension(design::PART_EXT);
        }
        let Some(parent) = path.parent() else { return };
        let folder = std::fs::canonicalize(parent).unwrap_or_else(|_| parent.to_path_buf());
        let known = roots
            .iter()
            .any(|r| std::fs::canonicalize(r).unwrap_or_else(|_| r.clone()) == folder);
        if !known {
            let mut next = roots;
            next.push(folder);
            if let Err(e) = partlib::set_roots(&next) {
                self.error = Some(e);
                return;
            }
        }
        match self.save_to(path.clone()) {
            Ok(()) => match index_file(&path) {
                Ok(()) => {
                    self.status =
                        crate::i18n::t(format!("Saved to the library: {}", path.display()))
                }
                Err(e) => {
                    self.status =
                        crate::i18n::t(format!("Saved: {} (library: {e})", path.display()))
                }
            },
            Err(e) => self.error = Some(e),
        }
    }

    /// The part library folders: list, add, remove and reindex.
    fn library_folders_window(&mut self, ctx: &egui::Context) {
        let Some(mut state) = self.library_folders.take() else {
            return;
        };
        let mut open = state.open;
        let mut add = false;
        let mut reindex = false;
        let mut remove = None;
        egui::Window::new(crate::i18n::t("Library folders"))
            .open(&mut open)
            .resizable(true)
            .default_width(560.0)
            .show(ctx, |ui| {
                ui.label(crate::i18n::t("Folders scanned by the part library. The files are the source of truth; the index only caches search data."));
                ui.add_space(4.0);
                if state.roots.is_empty() {
                    ui.weak(crate::i18n::t("No folders yet: add the folder where you keep your parts."));
                }
                for (i, root) in state.roots.iter().enumerate() {
                    ui.horizontal(|ui| {
                        ui.add(egui::Label::new(root.display().to_string()).truncate());
                        if ui.small_button("×").on_hover_text(crate::i18n::t("Remove")).clicked() {
                            remove = Some(i);
                        }
                    });
                }
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    if ui.button(crate::i18n::t("Add folder…")).clicked() {
                        add = true;
                    }
                    if ui.button(crate::i18n::t("Reindex now")).clicked() {
                        reindex = true;
                    }
                });
                if !state.status.is_empty() {
                    ui.label(&state.status);
                }
            });
        state.open = open;
        if !open {
            return;
        }
        if let Some(i) = remove {
            state.roots.remove(i);
            match partlib::set_roots(&state.roots) {
                Ok(()) => state.status = crate::i18n::t("Folders saved"),
                Err(e) => state.status = e,
            }
        }
        if add && let Some(dir) = rfd::FileDialog::new().pick_folder() {
            let folder = std::fs::canonicalize(&dir).unwrap_or(dir);
            if !state.roots.iter().any(|r| r == &folder) {
                state.roots.push(folder);
                match partlib::set_roots(&state.roots) {
                    Ok(()) => state.status = crate::i18n::t("Folders saved"),
                    Err(e) => state.status = e,
                }
            }
        }
        if reindex {
            match partlib::Index::open().and_then(|mut index| index.reindex(&state.roots)) {
                Ok(stats) => {
                    state.status = crate::i18n::t(format!(
                        "Indexed {} parts and {} projects ({} unreadable)",
                        stats.parts, stats.projects, stats.skipped
                    ))
                }
                Err(e) => state.status = e,
            }
        }
        self.library_folders = Some(state);
    }

    /// File the active tab would autosave: an unsaved document has none and is skipped.
    fn snapshot_target(&self) -> Option<(PathBuf, DocumentKind, bool)> {
        match self.aux_tab {
            Some(AuxKind::Project) => self
                .project
                .as_ref()
                .map(|s| (s.path.clone(), DocumentKind::Project, s.dirty)),
            Some(AuxKind::Drawing) => self
                .drawing_doc
                .as_ref()
                .map(|s| (s.path.clone(), DocumentKind::Drawing, s.dirty)),
            Some(AuxKind::Render) => self
                .render_doc
                .as_ref()
                .map(|s| (s.path.clone(), DocumentKind::Render, s.dirty)),
            None => {
                self.session.as_ref()?;
                Some((self.path.clone()?, DocumentKind::Part, self.dirty))
            }
        }
    }

    /// The document's own Save text: the snapshot keeps exactly what Save would write.
    fn snapshot_contents(&self, kind: DocumentKind) -> Result<String, String> {
        let text = match kind {
            DocumentKind::Part => self.session.as_ref().map(|s| s.project.save()),
            DocumentKind::Project => self.project.as_ref().map(|s| s.doc.save()),
            DocumentKind::Drawing => self.drawing_doc.as_ref().map(|s| s.doc.save()),
            DocumentKind::Render => match self.render_doc.as_ref() {
                Some(s) => {
                    s.doc.validate()?;
                    Some(s.doc.save())
                }
                None => None,
            },
        };
        text.ok_or_else(|| crate::i18n::t("The document is not open"))
    }

    /// One autosave step (tests drive the clock): a snapshot only when the active document is dirty,
    /// saved to a file and its interval has passed.
    fn autosave_at(
        &mut self,
        now: std::time::Instant,
        wall: std::time::SystemTime,
    ) -> Result<Option<PathBuf>, String> {
        let Some((path, kind, dirty)) = self.snapshot_target() else {
            return Ok(None);
        };
        if !dirty
            || !self
                .versions
                .wait(&path, now, self.settings.autosave_interval())
                .is_zero()
        {
            return Ok(None);
        }
        let text = self.snapshot_contents(kind)?;
        self.versions.save(&path, &text, now, wall)
    }

    /// Writes a version now ("Snapshot now"), whatever the interval and the dirty marker.
    fn snapshot_now(&mut self) -> Result<Option<PathBuf>, String> {
        let (path, kind, _) = self.snapshot_target().ok_or_else(|| {
            crate::i18n::t("Save the document first: unsaved documents have no versions.")
        })?;
        let text = self.snapshot_contents(kind)?;
        self.versions.save(
            &path,
            &text,
            std::time::Instant::now(),
            std::time::SystemTime::now(),
        )
    }

    /// Autosave as the window runs: schedules the next frame, so it fires even while the user is idle.
    fn autosave_tick(&mut self, ctx: &egui::Context) {
        if !self.settings.autosave || self.versions.root().is_none() {
            return;
        }
        let Some((path, _, dirty)) = self.snapshot_target() else {
            return;
        };
        if !dirty {
            return;
        }
        let interval = self.settings.autosave_interval();
        let wait = self
            .versions
            .wait(&path, std::time::Instant::now(), interval);
        if !wait.is_zero() {
            ctx.request_repaint_after(wait);
            return;
        }
        if let Err(e) = self.autosave_at(std::time::Instant::now(), std::time::SystemTime::now()) {
            self.error = Some(crate::i18n::t(format!("Autosave failed: {e}")));
        }
        ctx.request_repaint_after(interval);
    }

    /// Restores a version: writes it to a new file beside the live document and opens that file.
    /// The live document is never replaced; with unsaved changes the new file stays on disk.
    fn restore_version(&mut self, snapshot: &versions::Snapshot) -> Result<(), String> {
        let (live, kind, dirty) = self.snapshot_target().ok_or_else(|| {
            crate::i18n::t("Save the document first: unsaved documents have no versions.")
        })?;
        let destination = versions::free_restore_path(&live, &snapshot.stamp());
        versions::restore(&snapshot.path, &destination)?;
        self.status = crate::i18n::t(format!("Restored: {}", destination.display()));
        match kind {
            DocumentKind::Part => self.open(destination),
            DocumentKind::Project if !dirty => self.open_project(destination),
            DocumentKind::Drawing if !dirty => self.open_drawing(destination),
            DocumentKind::Render if !dirty => self.open_render(destination),
            _ => {
                self.error = Some(crate::i18n::t(format!(
                    "The version was saved as “{}”; save the open document first to open it.",
                    destination.display()
                )))
            }
        }
        Ok(())
    }

    /// "Version history": snapshots of the active document with restore, a manual snapshot and the
    /// autosave settings.
    fn versions_window(&mut self, ctx: &egui::Context) {
        if !self.versions_win {
            return;
        }
        let target = self.snapshot_target();
        let root = self.versions.root().map(std::path::Path::to_path_buf);
        let mut snapshots = Vec::new();
        let mut list_error = None;
        if let (Some(root), Some((path, _, _))) = (&root, &target) {
            match versions::list(root, path) {
                Ok(list) => snapshots = list,
                Err(e) => list_error = Some(e),
            }
        }
        let mut open = self.versions_win;
        let mut restore = None;
        let mut snapshot_now = false;
        let mut autosave = self.settings.autosave;
        let mut minutes = self.settings.autosave_minutes;
        egui::Window::new(crate::i18n::t("Version history")).id(egui::Id::new("versions_window")).open(&mut open).resizable(true).default_width(460.0).show(ctx, |ui| {
            ui.checkbox(&mut autosave, crate::i18n::t("Autosave"));
            ui.horizontal(|ui| {
                ui.label(crate::i18n::t("Minutes between versions"));
                ui.add(egui::DragValue::new(&mut minutes).range(1..=120));
            });
            ui.weak(crate::i18n::t("Autosave keeps versions of the open document while it has unsaved changes; the document and its file stay untouched."));
            ui.separator();
            match (&target, &root) {
                (Some((document, _, _)), Some(_)) => {
                    ui.horizontal(|ui| {
                        ui.strong(document.file_name().map_or_else(|| document.display().to_string(), |n| n.to_string_lossy().into_owned()));
                        if ui.button(crate::i18n::t("Snapshot now")).clicked() {
                            snapshot_now = true;
                        }
                    });
                    if let Some(e) = &list_error {
                        ui.colored_label(Color32::from_rgb(220, 70, 70), e);
                    }
                    if snapshots.is_empty() {
                        ui.weak(crate::i18n::t("No versions yet."));
                    }
                    egui::ScrollArea::vertical().max_height(320.0).show(ui, |ui| {
                        for snapshot in &snapshots {
                            ui.horizontal(|ui| {
                                ui.label(snapshot.when().unwrap_or_else(|| snapshot.name.clone())).on_hover_text(snapshot.path.display().to_string());
                                ui.weak(format!("{} KB", snapshot.size.div_ceil(1024)));
                                if ui.button(crate::i18n::t("Restore")).on_hover_text(crate::i18n::t("Write this version to a new file beside the document and open it; the live file is not replaced")).clicked() {
                                    restore = Some(snapshot.clone());
                                }
                            });
                        }
                    });
                }
                _ => {
                    ui.weak(crate::i18n::t("Save the document first: unsaved documents have no versions."));
                }
            }
        });
        self.versions_win = open;
        if autosave != self.settings.autosave || minutes != self.settings.autosave_minutes {
            self.settings.autosave = autosave;
            self.settings.autosave_minutes = minutes;
            self.settings.save();
        }
        if snapshot_now {
            match self.snapshot_now() {
                Ok(Some(path)) => {
                    self.status = crate::i18n::t(format!("Snapshot saved: {}", path.display()))
                }
                Ok(None) => self.status = crate::i18n::t("No changes since the last version."),
                Err(e) => self.error = Some(crate::i18n::t(format!("Autosave failed: {e}"))),
            }
        }
        if let Some(snapshot) = restore
            && let Err(e) = self.restore_version(&snapshot)
        {
            self.error = Some(crate::i18n::t(format!("Restore failed: {e}")));
        }
    }

    /// Resolves the active document to a source path for the realistic Bevy viewer.
    /// Returns the path and whether the helper must remove it after loading (temporary source).
    fn realistic_view_source(&mut self) -> Result<(PathBuf, bool), String> {
        if self.aux_tab == Some(AuxKind::Project) {
            let Some(state) = &mut self.project else {
                return Err("no project document is open".into());
            };
            if state.dirty {
                cabinetcraft_core::write(&state.path, state.doc.save())
                    .map_err(|e| format!("{}: {e}", state.path.display()))?;
                state.dirty = false;
            }
            return Ok((state.path.clone(), false));
        }
        if self.aux_tab.is_some() {
            return Err(crate::i18n::t(
                "The realistic 3D view is available for parts and projects",
            ));
        }
        if let Some(path) = self.path.clone().filter(|p| design::is_part_file(p)) {
            if self.dirty {
                self.save_to(path.clone())?;
            }
            return Ok((path, false));
        }
        let Some(session) = &self.session else {
            return Err(crate::i18n::t("Open a part or project first"));
        };
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let tmp = std::env::temp_dir().join(format!(
            "cabinetcraft-realistic-{}-{nanos}.cabprt",
            std::process::id()
        ));
        cabinetcraft_core::write(&tmp, session.project.save())
            .map_err(|e| format!("{}: {e}", tmp.display()))?;
        Ok((tmp, true))
    }

    /// Opens the interactive Bevy "3D realista" window for the active part or project.
    fn open_realistic_view(&mut self) {
        match self.realistic_view_source() {
            Ok((source, cleanup)) => {
                match cabinetcraft_cli::render::open_realistic_view_with_cleanup(&source, cleanup) {
                    Ok(()) => {
                        self.error = None;
                        self.status = format!("3D realista: {}", source.display());
                    }
                    Err(e) => {
                        if cleanup {
                            let _ = std::fs::remove_file(&source);
                        }
                        self.error = Some(e);
                    }
                }
            }
            Err(e) => self.error = Some(e),
        }
    }

    /// Renders the open project next to its `.cabprt` with the external `cabinetcraft-render`
    /// helper. Unsaved edits are written first, so the PNG matches what is on screen.
    fn render_image(&mut self) {
        self.render_now(false);
    }

    /// Render the three standard views in one action: 3/4, front and detail.
    fn render_three_views(&mut self) {
        self.render_now(true);
    }

    fn render_now(&mut self, three: bool) {
        if self.session.is_none() {
            self.error =
                Some("The Bazis model is read-only: use “Make editable”, then render".into());
            return;
        }
        let Some(path) = self.path.clone().filter(|p| design::is_part_file(p)) else {
            self.error = Some("Save the part as a .cabprt file first, then render".into());
            return;
        };
        if self.dirty
            && let Err(e) = self.save_to(path.clone())
        {
            self.error = Some(e);
            return;
        }
        let render = self.settings.render.clone();
        let jobs: Vec<(settings::RenderView, &str)> = if three {
            vec![
                (settings::RenderView::ThreeQuarter, "-34"),
                (settings::RenderView::Front, "-front"),
                (settings::RenderView::Detail, "-detail"),
            ]
        } else {
            let suffix = match render.view {
                settings::RenderView::ThreeQuarter => "",
                settings::RenderView::Front => "-front",
                settings::RenderView::Detail => "-detail",
            };
            vec![(render.view, suffix)]
        };
        let mut rendered = Vec::new();
        for (view, suffix) in jobs {
            let out = render_path(&path, suffix);
            let options = render_options(&render, view);
            match cabinetcraft_cli::render::run(&path, &out, &options) {
                Ok(()) => rendered.push(out),
                Err(e) => {
                    self.error = Some(e);
                    return;
                }
            }
        }
        self.error = None;
        self.status = if rendered.len() == 1 {
            format!("Rendered: {}", rendered[0].display())
        } else {
            format!(
                "Rendered 3 views: {}",
                rendered
                    .iter()
                    .map(|p| p.display().to_string())
                    .collect::<Vec<_>>()
                    .join(", ")
            )
        };
    }

    /// Job and client name of the active document (part, Bazis model or project document).
    fn document_job(&self) -> Result<(Job, String), String> {
        if self.aux_tab == Some(AuxKind::Project) {
            let state = self.project.as_ref().ok_or("no project document is open")?;
            let job = Job::from_assembly(state.doc.clone())?;
            return Ok((job, state.doc.client.clone()));
        }
        if self.start {
            return Err(crate::i18n::t("No document is open"));
        }
        Ok((self.job.clone(), String::new()))
    }

    /// Closed and open pictures of the active document for the printable PDF, rendered from the
    /// saved file (the active project or part is saved first when dirty). An unavailable helper
    /// leaves the views out, as MCP and the CLI do.
    fn document_renders(&mut self) -> Vec<PathBuf> {
        let mut temp_source: Option<PathBuf> = None;
        let source = if self.aux_tab == Some(AuxKind::Project) {
            let Some(state) = &mut self.project else {
                return Vec::new();
            };
            if state.dirty {
                if let Err(e) = cabinetcraft_core::write(&state.path, state.doc.save()) {
                    self.error = Some(format!("{}: {e}", state.path.display()));
                    return Vec::new();
                }
                state.dirty = false;
            }
            state.path.clone()
        } else if let Some(path) = self.path.clone().filter(|p| design::is_part_file(p)) {
            if self.dirty
                && let Err(e) = self.save_to(path.clone())
            {
                self.error = Some(e);
                return Vec::new();
            }
            path
        } else if let Some(session) = &self.session {
            let tmp = std::env::temp_dir().join(format!(
                "cabinetcraft-document-{}-source.cabprt",
                std::process::id()
            ));
            if let Err(e) = cabinetcraft_core::write(&tmp, session.project.save()) {
                self.error = Some(format!("{}: {e}", tmp.display()));
                return Vec::new();
            }
            temp_source = Some(tmp.clone());
            tmp
        } else if let Some(path) = self.path.clone() {
            path
        } else {
            return Vec::new();
        };
        let dir = std::env::temp_dir();
        let stem = std::process::id();
        let closed = dir.join(format!("cabinetcraft-document-{stem}-closed.png"));
        let open = dir.join(format!("cabinetcraft-document-{stem}-open.png"));
        let base = cabinetcraft_cli::render::RenderOptions {
            width: 1600,
            height: 1000,
            ..Default::default()
        };
        let opened = cabinetcraft_cli::render::RenderOptions {
            open_doors: 1.0,
            open_drawers: 1.0,
            ..base.clone()
        };
        let done = cabinetcraft_cli::render::run_source(&source, &closed, &base).is_ok()
            && cabinetcraft_cli::render::run_source(&source, &open, &opened).is_ok();
        if let Some(tmp) = temp_source {
            let _ = std::fs::remove_file(tmp);
        }
        if done { vec![closed, open] } else { Vec::new() }
    }

    /// Bytes of the printable document of the active part or project: the same structure MCP
    /// `document_pdf` writes — cover, closed/open views, assembly sheets, despiece, cut list and
    /// cutting maps.
    fn document_pdf_bytes(&mut self) -> Result<Vec<u8>, String> {
        let (job, client) = self.document_job()?;
        let renders = self.document_renders();
        let options = cabinetcraft_core::document::Options {
            client,
            pages: cabinetcraft_core::document::Pages::default(),
            renders,
        };
        cabinetcraft_core::document::pdf(&job, &options)
    }

    /// Saves the printable PDF of the active part or project (top-bar PDF button).
    fn export_document_pdf(&mut self) {
        let base_name = match self.document_job() {
            Ok((job, _)) if !job.name.trim().is_empty() => job.name,
            Ok(_) => "document".to_string(),
            Err(e) => {
                self.error = Some(e);
                return;
            }
        };
        let Some(mut p) = rfd::FileDialog::new()
            .add_filter("PDF", &["pdf"])
            .set_file_name(format!("{} {}.pdf", base_name, crate::i18n::t("document")))
            .save_file()
        else {
            return;
        };
        if p.extension().is_none_or(|e| !e.eq_ignore_ascii_case("pdf")) {
            p.set_extension("pdf");
        }
        let data = match self.document_pdf_bytes() {
            Ok(data) => data,
            Err(e) => {
                self.error = Some(e);
                return;
            }
        };
        match cabinetcraft_core::write(&p, data) {
            Ok(()) => self.status = format!("Saved: {}", p.display()),
            Err(e) => self.error = Some(format!("{}: {e}", p.display())),
        }
    }

    fn export(&mut self, what: &str) {
        if what == "blood" {
            self.open_blood_dialog(blood_ui::BloodMode::Still);
            return;
        }
        if what == "blood_video" {
            self.open_blood_dialog(blood_ui::BloodMode::Video);
            return;
        }
        if what == "blender" {
            self.open_blender_dialog();
            return;
        }
        if what == "render" {
            self.render_image();
            return;
        }
        if what == "render_views" {
            self.render_three_views();
            return;
        }
        if what == "render_settings" {
            self.render_settings = true;
            return;
        }
        let (ext, filter) = match what {
            "html" => ("html", "Cutting maps"),
            "xml" => ("xml", "BAZIS-Cutting project"),
            "spec" | "smeta" => ("csv", "CSV table"),
            "b3d" => ("b3d", "Bazis-Mebelshchik model"),
            "obj" => ("obj", "OBJ 3D model"),
            "glb" => ("glb", "glTF binary 3D model"),
            "gltf" => ("gltf", "glTF 3D model"),
            "drawings" => ("html", "Drawings"),
            "drawings_pdf" | "cards_pdf" => ("pdf", "PDF"),
            _ => return,
        };
        let suffix = match what {
            "spec" => " specification",
            "drawings" | "drawings_pdf" => " drawings",
            "cards_pdf" => " cutting maps",
            "smeta" => " estimate",
            _ => "",
        };
        let base_name = if self.aux_tab == Some(AuxKind::Project) {
            self.project
                .as_ref()
                .map(|state| state.doc.name.clone())
                .filter(|name| !name.trim().is_empty())
                .unwrap_or_else(|| self.job.name.clone())
        } else {
            self.job.name.clone()
        };
        let Some(p) = rfd::FileDialog::new()
            .add_filter(filter, &[ext])
            .set_file_name(format!("{}{}.{ext}", base_name, crate::i18n::t(suffix)))
            .save_file()
        else {
            return;
        };
        if matches!(what, "obj" | "glb" | "gltf") {
            let scene = if self.aux_tab == Some(AuxKind::Project) {
                match &self.project {
                    Some(state) => {
                        cabinetcraft_core::scene_export::Scene::from_assembly(&state.doc)
                    }
                    None => Err("no project document is open".into()),
                }
            } else {
                cabinetcraft_core::scene_export::Scene::from_job(&self.job)
            };
            let document_dir = if self.aux_tab == Some(AuxKind::Project) {
                self.project
                    .as_ref()
                    .and_then(|state| state.path.parent().map(std::path::Path::to_path_buf))
            } else {
                self.path
                    .as_deref()
                    .and_then(std::path::Path::parent)
                    .map(std::path::Path::to_path_buf)
            };
            let result = scene.and_then(|mut scene| {
                cabinetcraft_core::scene_export::resolve_asset_paths(
                    &mut scene,
                    document_dir.as_deref(),
                );
                match what {
                    "obj" => cabinetcraft_core::obj::save_scene(&p, &scene),
                    _ => cabinetcraft_core::gltf::save(&p, &scene),
                }
            });
            match result {
                Ok(()) => self.status = format!("Saved: {}", p.display()),
                Err(e) => self.error = Some(e),
            }
            return;
        }
        // An export of the maps prints the optimizer's layout; nest it first when the model
        // changed since the last run.
        if matches!(what, "html" | "cards_pdf") && self.cuts_stale {
            self.optimise();
        }
        let job = &self.job;
        let sheet = self.params.sheet;
        let bytes = match what {
            "html" => job::document(job, &self.cuts).into_bytes(),
            "xml" => cabinetcraft_core::raskroy::project_xml(&job.name, &job.panels, |m| {
                job.sheet(m, sheet)
            }),
            "spec" => cabinetcraft_core::report::spec_csv(&panel::spec(&job.panels)).into_bytes(),
            "drawings_pdf" => match job::parts(job).and_then(|parts| {
                cabinetcraft_core::pdf::from_svg_pages(&cabinetcraft_core::drawing::drawings(
                    &parts, &job.name,
                ))
            }) {
                Ok(b) => b,
                Err(e) => return self.error = Some(e),
            },
            "cards_pdf" => {
                match cabinetcraft_core::pdf::from_svg_pages(&job::cards(job, &self.cuts)) {
                    Ok(b) => b,
                    Err(e) => return self.error = Some(e),
                }
            }
            "drawings" => match job::parts(job) {
                Ok(parts) => cabinetcraft_core::report::document_html(
                    &job.name,
                    &cabinetcraft_core::drawing::drawings(&parts, &job.name),
                    "",
                )
                .into_bytes(),
                Err(e) => return self.error = Some(e),
            },
            "b3d" => match job.project.as_ref().map(cabinetcraft_core::export::b3d) {
                Some(Ok(b)) => b,
                Some(Err(e)) => return self.error = Some(e),
                None => {
                    return self.error = Some(
                        "The Bazis model is read-only: use “Make editable”, then export".into(),
                    );
                }
            },
            _ => cabinetcraft_core::report::materials_csv(&job.estimate(1.2)).into_bytes(),
        };
        match cabinetcraft_core::write(&p, bytes) {
            Ok(()) => self.status = format!("Saved: {}", p.display()),
            Err(e) => self.error = Some(format!("{}: {e}", p.display())),
        }
    }
}

impl eframe::App for App {
    // Also runs while the window is minimized, when `ui` does not: a close from the taskbar must ask too.
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        // AccessKit builds the accessibility tree that screen readers and desktop agents read; egui
        // only generates it once a frame asks for it.
        ctx.enable_accesskit();
        // F12 saves the window as a PNG under capturas/: the desktop agent can photograph each step.
        if ctx.input(|i| i.key_pressed(egui::Key::F12)) && self.pending_shot.is_none() {
            let n = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_millis())
                .unwrap_or_default();
            self.pending_shot = Some(PathBuf::from(format!("capturas/{n}.png")));
            ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(Default::default()));
        }
        if let Some(path) = self.pending_shot.clone() {
            let image = ctx.input(|i| {
                i.events.iter().find_map(|e| match e {
                    egui::Event::Screenshot { image, .. } => Some(image.clone()),
                    _ => None,
                })
            });
            if let Some(img) = image {
                if let Some(dir) = path.parent() {
                    let _ = std::fs::create_dir_all(dir);
                }
                if let Err(e) = save_png(&path, &img) {
                    eprintln!("captura: {e}");
                }
                self.pending_shot = None;
            }
            ctx.request_repaint();
        }
        let has_unsaved = self.has_unsaved();
        self.updater.auto_check(
            ctx,
            self.settings.check_updates && self.screenshot.is_none() && !cfg!(test),
        );
        if self.updater.poll(ctx, has_unsaved) {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
        self.quit_check(ctx);
        // Runs minimized too: a version is written even when the window has not been drawn for a while.
        self.autosave_tick(ctx);
    }

    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        self.ctx_ctrl = ui.input(|i| i.modifiers.command);
        self.serve_live();
        let ctx = ui.ctx().clone();
        self.top_bar(ui);
        self.assistant.poll(&ctx);
        let assistant_doc = if self.start {
            None
        } else {
            self.assistant_doc()
        };
        self.assistant.bind(assistant_doc.as_ref());
        if let Some(calls) = self.assistant.take_pending_tools() {
            let results: Vec<(String, String)> = calls
                .iter()
                .map(|call| {
                    let content = match self.run_assistant_tool(call) {
                        Ok(value) => value.to_string(),
                        Err(error) => serde_json::json!({ "error": error }).to_string(),
                    };
                    (call.id.clone(), content)
                })
                .collect();
            let fresh_doc = if self.start {
                None
            } else {
                self.assistant_doc()
            };
            self.assistant
                .finish_tools(fresh_doc.as_ref(), &ctx, results);
            ctx.request_repaint();
        }
        if self.guiding.is_none() {
            self.guide_place = None;
        }
        // The guide line in hand takes the offset typed on the keyboard (before hotkeys: the digits are views);
        // Enter places it.
        if let Some(p) = &mut self.guide_place
            && !ctx.text_edit_focused()
        {
            use egui::Key;
            let mut enter = false;
            ui.input_mut(|i| {
                i.events.retain(|e| match e {
                    egui::Event::Text(t) => t.chars().filter(|&c| p.type_char(c)).count() == 0,
                    egui::Event::Key {
                        key: Key::Backspace,
                        pressed,
                        ..
                    } => {
                        if *pressed {
                            p.typed.pop();
                        }
                        false
                    }
                    egui::Event::Key {
                        key: Key::Enter,
                        pressed,
                        ..
                    } => {
                        enter |= *pressed;
                        false
                    }
                    egui::Event::Key { key, modifiers, .. } => {
                        !(modifiers.is_none() || modifiers.shift_only())
                            || !matches!(
                                key,
                                Key::Num0
                                    | Key::Num1
                                    | Key::Num2
                                    | Key::Num3
                                    | Key::Num4
                                    | Key::Num5
                                    | Key::Num6
                                    | Key::Num7
                                    | Key::Num8
                                    | Key::Num9
                                    | Key::Minus
                                    | Key::Period
                                    | Key::Comma
                            )
                    }
                    _ => true,
                })
            });
            if enter {
                // With the mouse off the views since typing, the typed offset applies to where it last was.
                let free = p.at;
                p.follow(p.mouse, free);
                let (axis, at) = (p.axis, p.at);
                self.guide_click(viewport::Click::GuideAdd(axis, at));
            }
        }
        // The "into opening" ghost takes the position typed on the keyboard (digits, Enter places);
        // typing turns exact placement on and uses mm or % according to the chosen unit.
        let typing_fill = self
            .fill
            .as_ref()
            .is_some_and(|t| matches!(t.plane, "horizontal" | "vertical") && t.count == 1)
            && self.fill_pointer_active()
            && !ctx.text_edit_focused();
        let fill_at_hover = self.fill_hover();
        let mut fill_place = false;
        if typing_fill && let Some(t) = &mut self.fill {
            use egui::Key;
            ui.input_mut(|i| {
                i.events.retain(|e| match e {
                    egui::Event::Text(text) => {
                        let mut taken = false;
                        for c in text.chars() {
                            if c == '%' {
                                t.percent = true;
                                taken = true;
                            } else if fill_type_char(&mut t.typed, c) {
                                t.exact = true;
                                taken = true;
                            }
                        }
                        if taken && let Ok(v) = t.typed.replace(',', ".").parse::<f64>() {
                            t.value = v;
                        }
                        !taken
                    }
                    egui::Event::Key {
                        key: Key::Backspace,
                        pressed,
                        ..
                    } => {
                        if *pressed && !t.typed.is_empty() {
                            t.typed.pop();
                            if let Ok(v) = t.typed.replace(',', ".").parse::<f64>() {
                                t.value = v;
                            }
                        }
                        *pressed
                    }
                    egui::Event::Key {
                        key: Key::Enter,
                        pressed,
                        ..
                    } => {
                        if *pressed && !t.typed.is_empty() {
                            t.exact = true;
                            fill_place = true;
                            true
                        } else {
                            false
                        }
                    }
                    egui::Event::Key { key, modifiers, .. } => {
                        !(modifiers.is_none() || modifiers.shift_only())
                            || !matches!(
                                key,
                                Key::Num0
                                    | Key::Num1
                                    | Key::Num2
                                    | Key::Num3
                                    | Key::Num4
                                    | Key::Num5
                                    | Key::Num6
                                    | Key::Num7
                                    | Key::Num8
                                    | Key::Num9
                                    | Key::Minus
                                    | Key::Period
                                    | Key::Comma
                            )
                    }
                    _ => true,
                })
            });
        }
        if fill_place && let Some(at) = fill_at_hover {
            self.fill_at(at);
        }
        // Esc leaves the tool, and with no tool active, clears the selection.
        if !ctx.text_edit_focused() && ui.input(|i| i.key_pressed(egui::Key::Escape)) {
            if self.fill.is_some()
                || self.modify.is_some()
                || self.fastening
                || self.ruler.is_some()
                || self.guiding.is_some()
                || self.dimension.is_some()
            {
                (
                    self.fill,
                    self.modify,
                    self.fastening,
                    self.ruler,
                    self.guiding,
                    self.guide_drag,
                ) = (None, None, false, None, None, None);
                self.dimension = None;
            } else {
                self.menu_apply(MenuAct::Deselect);
            }
        }
        // Hotkeys (configured in "Edit → Settings"). They don't fire while a new one is being assigned.
        // Without Ctrl/Alt only outside text fields; longer shortcuts first so "1" doesn't eat Alt+1.
        if self.key_capture.is_none() {
            let editing = ctx.text_edit_focused();
            let mut list: Vec<(&str, egui::KeyboardShortcut)> = keys::ACTIONS
                .iter()
                .filter_map(|(id, ..)| Some((*id, self.settings.shortcut(id)?)))
                .collect();
            list.sort_by_key(|(_, sc)| std::cmp::Reverse(keys::weight(sc)));
            let fired: Vec<&str> = list
                .into_iter()
                .filter(|(_, sc)| {
                    (!editing || sc.modifiers.command || sc.modifiers.alt)
                        && ui.input_mut(|i| i.consume_shortcut(sc))
                })
                .map(|(id, _)| id)
                .collect();
            for id in fired {
                self.hotkey(id);
            }
        }
        let hover = icons::take_hover(&ctx);
        if !self.start && self.aux_tab.is_none() {
            self.tools_bar(ui);
        }
        egui::Panel::bottom("status").show(ui, |ui| {
            ui.horizontal(|ui| {
                match &self.error {
                    Some(e) => {
                        ui.colored_label(Color32::from_rgb(220, 70, 70), i18n::t(e));
                    }
                    None => match &hover {
                        // Mouse over an icon: what it does.
                        Some(tip) => {
                            ui.label(
                                egui::RichText::new(format!("🛈 {tip}"))
                                    .color(Color32::from_rgb(0xf5, 0xd0, 0x8a)),
                            );
                        }
                        None => {
                            ui.label(
                                egui::RichText::new(i18n::t(self.hint()))
                                    .color(Color32::from_rgb(0x9f, 0xc8, 0xf5)),
                            );
                        }
                    },
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    // Like cadcraft's status bar toggles: grid (F7) and drafting settings.
                    if icons::button(
                        ui,
                        icons::Icon::Gear,
                        20.0,
                        "Settings: language, grid",
                        self.drafting,
                    )
                    .clicked()
                    {
                        self.drafting = !self.drafting;
                    }
                    if icons::button(
                        ui,
                        icons::Icon::Grid,
                        20.0,
                        "Grid (F7)",
                        self.settings.grid.on,
                    )
                    .clicked()
                    {
                        self.settings.grid.on = !self.settings.grid.on;
                        self.settings.save();
                    }
                    if !self.status.is_empty() {
                        ui.weak(i18n::t(&self.status));
                    }
                });
            });
        });
        let tool_config = !self.start && self.aux_tab.is_none() && self.tool_config_active();
        if tool_config {
            egui::Panel::left("tool_config")
                .resizable(true)
                .default_size(380.0)
                .frame(egui::Frame::NONE.fill(theme::current().panel()))
                .show(ui, |ui| {
                    side(ui, "tool_config", None, |ui| self.tool_config_ui(ui));
                });
        }
        if !self.start
            && self.assistant.open
            && let Some(doc) = &assistant_doc
        {
            egui::Panel::right("assistant_panel")
                .resizable(true)
                .default_size(370.0)
                .frame(egui::Frame::NONE.fill(theme::current().panel()))
                .show(ui, |ui| self.assistant.ui(ui, Some(doc), &ctx));
        }
        let mut open_blender_from_aux = false;
        if self.start {
            egui::CentralPanel::default()
                .frame(egui::Frame::NONE)
                .show(ui, |ui| self.start_page(ui));
        } else if let Some(kind) = self.aux_tab {
            egui::CentralPanel::default()
                .frame(egui::Frame::NONE.fill(theme::current().panel()))
                .show(ui, |ui| match kind {
                    AuxKind::Project => {
                        if let Some(p) = &mut self.project {
                            open_blender_from_aux = project::panel(ui, frame, p);
                        }
                    }
                    AuxKind::Drawing => {
                        if let Some(d) = &mut self.drawing_doc {
                            draw_doc::panel(ui, d);
                        }
                    }
                    AuxKind::Render => {
                        if let Some(r) = &mut self.render_doc {
                            open_blender_from_aux = render_doc::panel(ui, frame, r);
                        }
                    }
                });
            if open_blender_from_aux {
                self.open_blender_dialog();
            }
        } else {
            egui::CentralPanel::default()
                .frame(egui::Frame::NONE.fill(theme::current().chrome_dark()))
                .show(ui, |ui| {
                    let layout = if tool_config {
                        tool_layout()
                    } else {
                        self.layout.clone()
                    };
                    // Palette colors as in cadcraft: headers lighter than the background, the active tab bluish.
                    let mut style = DockStyle::from_ui(ui);
                    style.min_pane = 96.0;
                    let t = theme::current();
                    (
                        style.background,
                        style.tab_background,
                        style.active_background,
                    ) = (t.panel(), t.chrome(), t.tab_active());
                    (style.text, style.inactive_text, style.accent) =
                        (t.text(), t.text_dim(), t.accent());
                    style.border = Stroke::new(1.0, t.border());
                    let out = DockArea::new(egui::Id::new("dock")).show(
                        ui,
                        &layout,
                        &style,
                        |p| i18n::t(p.label()),
                        permissions,
                        |ui, pane| match pane {
                            // Canvas: the view chosen in the top bar.
                            Pane::Model | Pane::Parts | Pane::Cut => match self.view {
                                Pane::Parts => {
                                    egui::Frame::new()
                                        .inner_margin(egui::Margin::symmetric(12, 8))
                                        .show(ui, |ui| self.parts_table(ui))
                                        .inner
                                }
                                Pane::Cut => {
                                    egui::Frame::new()
                                        .inner_margin(egui::Margin::symmetric(12, 8))
                                        .show(ui, |ui| self.cut_view(ui))
                                        .inner
                                }
                                _ => self.iso_view(ui, frame),
                            },
                            Pane::Structure => {
                                side(ui, "structure", None, |ui| self.structure_panel(ui))
                            }
                            Pane::Properties => {
                                let scroll = self.shot_props_scroll;
                                side(ui, "props", scroll, |ui| self.properties_panel(ui))
                            }
                            Pane::Library => {
                                egui::Frame::new()
                                    .inner_margin(8)
                                    .show(ui, |ui| self.library_panel(ui))
                                    .inner
                            }
                        },
                    );
                    for a in out.actions {
                        // The temporary tool layout must not rewrite the saved user layout.
                        if tool_config {
                            continue;
                        }
                        if let Err(e) = self.layout.apply_with_permissions(a, permissions) {
                            self.status = format!("Layout: {e:?}");
                        }
                    }
                });
        }
        // Grid settings go to all model views.
        let g = self.settings.grid;
        let guides = self
            .session
            .as_ref()
            .map(|s| s.project.guides.clone())
            .unwrap_or_default();
        let fill = self.fill.as_ref().map(|t| viewport::FillGhost {
            plane: t.plane,
            thickness: self
                .session
                .as_ref()
                .and_then(|s| s.project.material(&t.material).ok())
                .map_or(16.0, |m| m.thickness),
            gaps: t.gaps,
            exact: if t.plane == "front" {
                Some(t.value)
            } else {
                (t.exact && t.count == 1 && matches!(t.plane, "horizontal" | "vertical"))
                    .then_some(t.value)
            },
            reference: t.reference,
            percent: t.percent,
            count: if t.plane == "front" { 1 } else { t.count },
            size: (t.plane == "front" && (t.width > 0.0 || t.height > 0.0))
                .then_some([t.width, t.height]),
            cabinets: self.session.as_ref().map_or_else(Vec::new, |s| {
                s.project
                    .cabinets
                    .iter()
                    .map(|c| design::fill::CabinetFrame {
                        position: c.position,
                        width: c.width,
                        height: c.height,
                    })
                    .collect()
            }),
        });
        let dims: Vec<([f64; 3], [f64; 3])> = self.session.as_ref().map_or(Vec::new(), |s| {
            s.project
                .cabinets
                .iter()
                .map(|c| {
                    let lo = c.back_origin();
                    (lo, [lo[0] + c.width, lo[1] + c.height, c.position[2]])
                })
                .collect()
        });
        let constraint_dims = self.dimension_overlays();
        for v in std::iter::once(&mut self.viewport).chain(self.views.iter_mut()) {
            v.grid = viewport::Grid {
                on: g.on,
                step: g.step,
                major: g.major,
            };
            v.ruler = self.ruler.clone();
            v.guides = guides.clone();
            v.guiding = self.guiding.is_some();
            v.placing = self.guide_place.clone();
            v.fill = fill.clone();
            v.dims = dims.clone();
            v.dim_pick = self.dimension.is_some();
            v.constraint_dims = constraint_dims.clone();
        }
        self.update_opening(&ctx);
        self.help_windows(&ctx);
        self.blood_window(&ctx);
        self.blender_window(&ctx);
        self.assistant_windows(&ctx, assistant_doc.as_ref());
        if let Some(applied) = theme_store::show(&ctx, &mut self.theme_store) {
            for candidate in &applied.themes {
                let id = format!("installed:{}", candidate.name);
                match self
                    .settings
                    .installed_themes
                    .iter_mut()
                    .find(|t| t.id == id)
                {
                    Some(theme) => theme.tokens = candidate.tokens,
                    None => self
                        .settings
                        .installed_themes
                        .push(settings::InstalledTheme {
                            id,
                            name: candidate.name.clone(),
                            tokens: candidate.tokens,
                        }),
                }
            }
            theme::set_current(applied.tokens);
            theme::apply(&ctx);
            self.settings.theme = format!("installed:{}", applied.selected);
            self.settings.theme_name = applied.selected;
            self.settings.custom_theme = None;
            self.settings.save();
            self.theme_store.open = false;
        }
        self.close_window(&ctx);
        self.library_folders_window(&ctx);
        self.texture_window(&ctx);
        self.cabinet_window(&ctx);
        self.script_window(&ctx);
        self.problems_window(&ctx);
        self.methods_window(&ctx);
        self.method_update_window(&ctx);
        self.catalog_windows(&ctx);
        self.components_window(&ctx);
        let profile_cmds = self.profiles_ui.windows(&ctx);
        for (cmd, value) in profile_cmds {
            self.exec(cmd, value);
        }
        self.hardware_ui.window(&ctx);
        self.render_settings_window(&ctx);
        self.aux_close_window(&ctx);
        self.versions_window(&ctx);
        let has_unsaved = self.has_unsaved();
        self.updater.window(&ctx, has_unsaved);
        if let Some(w) = &mut self.new_doc {
            match new_doc::show(&ctx, w) {
                Some(new_doc::Outcome::Created(kind, path)) => {
                    self.new_doc = None;
                    match kind {
                        new_doc::Kind::Part => {
                            self.assistant.discard_doc(&assistant::part_key(&path));
                            self.open(path);
                        }
                        new_doc::Kind::Project => {
                            let key = assistant::project_key(&path);
                            self.open_project(path);
                            if self.error.is_none()
                                && self
                                    .project
                                    .as_ref()
                                    .is_some_and(|p| assistant::project_key(&p.path) == key)
                            {
                                self.assistant.discard_doc(&key);
                            }
                        }
                        new_doc::Kind::Drawing => self.open_drawing(path),
                        new_doc::Kind::Render => self.open_render(path),
                    }
                }
                Some(new_doc::Outcome::Cancelled) => self.new_doc = None,
                None => {}
            }
        }
        self.take_screenshot(&ctx);
    }
}

impl App {
    /// Top icon bar (as in cadcraft): file, undo, export, check; project name.
    fn top_bar(&mut self, ui: &mut egui::Ui) {
        use icons::{Icon, labeled, labeled_if};
        egui::Panel::top("toolbar").exact_size(34.0).frame(egui::Frame::NONE.fill(theme::current().chrome()).inner_margin(egui::Margin::symmetric(10, 0))).show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 2.0;
                if labeled(ui, Icon::New, "New", "New document: cabinet, project or render", false).clicked() {
                    self.new_document();
                }
                if labeled(ui, Icon::Open, "Open", "Open… (.cabprt, .b3d, .fr3d)", false).clicked() {
                    self.open_dialog();
                }
                if labeled(ui, Icon::Block, "Project", "Project: several parts and the room (.cabprj)", false).clicked() {
                    self.open_project_dialog();
                }
                if labeled(ui, Icon::Save, "Save", "Save (Ctrl+S)", false).clicked() {
                    self.save(false);
                }
                if labeled(ui, Icon::SaveAs, "Save as", "Save as…", false).clicked() {
                    self.save(true);
                }
                if ui.small_button(crate::i18n::t("Versions…")).on_hover_text(crate::i18n::t("Autosaved versions of the open document: list, restore and autosave settings")).clicked() {
                    self.versions_win = true;
                }
                let available = self.updater.available_version().map(str::to_string);
                if let Some(version) = available {
                    let version_label = format!("v{version}");
                    if ui
                        .button(egui::RichText::new(crate::i18n::t(format!("Update to {}", version_label))).strong())
                        .clicked()
                    {
                        self.updater.open_window();
                    }
                }
                ui.separator();
                let (undo, redo) = (self.can_undo(), self.can_redo());
                if labeled_if(ui, undo, Icon::Undo, "Undo", "Undo (Ctrl+Z)", false).clicked() {
                    self.undo();
                }
                if labeled_if(ui, redo, Icon::Redo, "Redo", "Redo (Ctrl+Y)", false).clicked() {
                    self.redo();
                }
                ui.separator();
                let export = labeled(ui, Icon::Export, "Export", "Export: cutting, BAZIS-Cutting, specification, estimate, .b3d, OBJ, glTF/GLB, drawings", false);
                egui::Popup::menu(&export).show(|ui| {
                    for (what, label) in EXPORTS {
                        if ui.button(crate::i18n::t(label)).clicked() {
                            self.export(what);
                        }
                    }
                });
                let document_ready = self.aux_tab == Some(AuxKind::Project)
                    || (self.aux_tab.is_none() && !self.start);
                if labeled_if(
                    ui,
                    document_ready,
                    Icon::Pdf,
                    "PDF",
                    "Printable PDF: cover, views, assembly drawings, despiece and cut list",
                    false,
                )
                .clicked()
                {
                    self.export_document_pdf();
                }
                if labeled_if(
                    ui,
                    document_ready,
                    Icon::ViewIso,
                    "3D realista",
                    "Open the realistic 3D view with Bevy in a separate window",
                    false,
                )
                .clicked()
                {
                    self.open_realistic_view();
                }
                if labeled(ui, Icon::Analyze, "Analyze", "Model analysis", false).clicked() {
                    self.analyze();
                }
                if labeled_if(ui, self.session.is_some(), Icon::Script, "Script", "Run a Bazis script (.js)", false).clicked() {
                    self.pick_script();
                }
                if ui.selectable_label(self.assistant.open, crate::i18n::t("AI")).on_hover_text(crate::i18n::t("AI chat: right panel with per-document memory")).clicked() {
                    self.assistant.open = !self.assistant.open;
                }
                ui.separator();
                // Canvas view: like tabs, but in the icon bar.
                for (pane, icon, text, tip) in [
                    (Pane::Model, Icon::ViewIso, "3D", "Model in 3D (Ctrl+1); the view bar has “4 windows”: front, left, top and 3D"),
                    (Pane::Parts, Icon::Table, "Parts", "Parts table (Ctrl+3): sizes, material, edge banding"),
                    (Pane::Cut, Icon::CutSheet, "Cutting", "Sheet cutting maps (Ctrl+4)"),
                ] {
                    if icons::labeled(ui, icon, text, tip, !self.start && self.aux_tab.is_none() && self.view == pane).clicked() {
                        self.show_pane(pane);
                    }
                }
                if self.session.is_none() && labeled(ui, Icon::Unlock, "Edit model", "Make editable: import the Bazis model into your own project", false).clicked() {
                    self.make_editable();
                }
                ui.separator();
                if self.start {
                    ui.label(egui::RichText::new("CabinetCraft").strong());
                } else if let Some(kind) = self.aux_tab {
                    // The active tab names the document in front, not the part behind it.
                    let (label, name) = match kind {
                        AuxKind::Project => ("Project", self.project.as_ref().map(|p| p.doc.name.clone())),
                        AuxKind::Drawing => ("Drawing", self.drawing_doc.as_ref().map(|d| d.doc.name.clone())),
                        AuxKind::Render => ("Render", self.render_doc.as_ref().map(|r| r.doc.name.clone())),
                    };
                    let title = format!("{} — {}", crate::i18n::t(label), name.unwrap_or_default());
                    ui.label(egui::RichText::new(title).strong());
                } else {
                    let title = format!("{} — parts: {}", self.job.name, self.job.panels.len());
                    ui.label(egui::RichText::new(crate::i18n::t(title)).strong());
                    if self.session.is_none() {
                        ui.weak(crate::i18n::t("(Bazis model, read-only)"));
                    }
                }
            });
        });
        egui::Panel::top("menu")
            .frame(
                egui::Frame::NONE
                    .fill(theme::current().chrome())
                    .inner_margin(egui::Margin::symmetric(6, 2)),
            )
            .show(ui, |ui| self.menu_bar(ui));
        egui::Panel::top("doc_tabs")
            .exact_size(26.0)
            .frame(egui::Frame::NONE.fill(theme::current().chrome_dark()))
            .show(ui, |ui| self.doc_tabs(ui));
    }

    /// Hotkey action (`keys::ACTIONS`).
    /// A ruler click; `front` — taken in the front view (a measurement stays in one kind of view: that one has no depth).
    pub(crate) fn ruler_point(&mut self, p: [f64; 3], front: bool) {
        let Some(r) = &mut self.ruler else { return };
        if let Some((a, b)) = r.point(p, front) {
            self.status = viewport::ruler_text(a, b);
        }
    }

    fn hotkey(&mut self, id: &str) {
        match id {
            "save" => self.save(false),
            "ruler" => self.toggle_ruler(),
            "guide" => self.toggle_guides(),
            "open" => self.open.0 = !self.open.0,
            "undo" => self.undo(),
            "redo" => self.redo(),
            "delete" => self.menu_apply(MenuAct::Delete),
            "grid" => {
                self.settings.grid.on = !self.settings.grid.on;
                self.settings.save();
            }
            "view.3d" | "view.parts" | "view.cut" => {
                self.show_pane(match id {
                    "view.3d" => Pane::Model,
                    "view.parts" => Pane::Parts,
                    _ => Pane::Cut,
                });
            }
            "cam.front" | "cam.left" | "cam.top" | "cam.iso" | "cam.fit" => {
                self.show_pane(Pane::Model);
                // In "4 views" three views are already front, left, top: the camera applies to the one big view.
                if id != "cam.fit" {
                    self.quad = false;
                }
                match id {
                    "cam.front" => self.viewport.set_view(0.0, 0.0),
                    "cam.left" => self.viewport.set_view(90.0, 0.0),
                    "cam.top" => self.viewport.set_view(0.0, 89.9),
                    "cam.iso" => self
                        .viewport
                        .set_view(viewport::Camera::AXON.0, viewport::Camera::AXON.1),
                    _ => self.viewport.refit(),
                }
            }
            _ => {
                let modes = [
                    "mode.solid",
                    "mode.hidden",
                    "mode.wire",
                    "mode.xray",
                    "mode.textured",
                ];
                if let Some(n) = modes.iter().position(|m| *m == id) {
                    self.viewport.mode = viewport::Mode::ALL[n].0;
                }
            }
        }
    }

    fn project_panel(&mut self, ui: &mut egui::Ui) {
        let Some(s) = &self.session else { return };
        let project = s.project.clone();
        let mut cmds: Cmds = Vec::new();

        if let Some(name) = text_field_named(ui, "project_name", &project.name, Some("Project")) {
            cmds.push(("project.rename", json!({ "name": name })));
        }
        // New projects copy the library; the choice is kept between launches.
        let mut seed = self.settings.seed_library;
        if ui.checkbox(&mut seed, egui::RichText::new(crate::i18n::t("new projects start with the library")).small()).on_hover_text(crate::i18n::t("A new project copies every material and edge banding of the library; each copy is a command, so undo and the parts build see them")).changed() {
            self.settings.seed_library = seed;
            self.settings.save();
        }
        // Estimate totals from the prices and weights set at materials, edge banding and fasteners.
        let (cost, weight) = cabinetcraft_core::report::totals(&self.job.estimate(1.2));
        if cost > 0.0 || weight > 0.0 {
            ui.label(crate::i18n::t(format!("Cost {}, weight {} kg", cabinetcraft_core::report::money_shown(cost), cabinetcraft_core::report::money_shown(weight))))
                .on_hover_text(crate::i18n::t("Quantities with the usage factor × prices; weight of the parts. Details: File → Export → Material estimate"));
        }

        // "Replace with…": in the selected objects if something is selected, otherwise in the whole project.
        let sel_ids = self.targets();
        // Card header: the name, and in the right corner a "…" menu with Delete and "Replace with ▸".
        let header = |ui: &mut egui::Ui,
                      cmds: &mut Cmds,
                      name: &str,
                      remove: (&'static str, &str),
                      replace: &'static str,
                      names: &[String]| {
            ui.horizontal(|ui| {
                ui.strong(name);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.menu_button("…", |ui| {
                        let where_ = if sel_ids.is_empty() {
                            "In the whole project"
                        } else {
                            "Only in the selected objects"
                        };
                        ui.menu_button(crate::i18n::t("Replace with"), |ui| {
                            ui.weak(crate::i18n::t(where_));
                            for n in names.iter().filter(|n| n.as_str() != name) {
                                if ui.button(n).clicked() {
                                    let mut v = json!({ "from": name, "to": n });
                                    if !sel_ids.is_empty() {
                                        v["ids"] = json!(sel_ids);
                                    }
                                    cmds.push((replace, v));
                                    ui.close();
                                }
                            }
                        });
                        if ui
                            .button(crate::i18n::t("Delete"))
                            .on_hover_text(crate::i18n::t(remove.1))
                            .clicked()
                        {
                            cmds.push((remove.0, json!({ "name": name })));
                            ui.close();
                        }
                    })
                    .response
                    .on_hover_text(crate::i18n::t("Delete, replace"));
                });
            });
        };
        let material_names: Vec<String> =
            project.materials.iter().map(|m| m.name.clone()).collect();
        let edge_names: Vec<String> = project.edges.iter().map(|e| e.name.clone()).collect();
        // The library of this machine, to tell which project copies differ from it.
        let library_materials = design::catalog::load_materials();
        let library_edges = design::catalog::load_edges();
        egui::CollapsingHeader::new(crate::i18n::t(format!("Materials ({})", project.materials.len()))).default_open(true).show(ui, |ui| {
            for m in &project.materials {
                // Each material in its own frame so it doesn't blend with the new-material form.
                egui::Frame::group(ui.style()).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    header(ui, &mut cmds, &m.name, ("material.remove", "Remove the material from the project (if it is not used anywhere)"), "material.replace", &material_names);
                    ui.weak(crate::i18n::t(format!("{} mm, sheet {}×{}, factor {}", m.thickness, m.sheet.0, m.sheet.1, m.coef)));
                    let done = |r: &egui::Response| r.drag_stopped() || (r.changed() && !r.dragged());
                    editors::props(ui, ("mat_card", &m.name), |ui| {
                        // Narrow fields: the card fits a narrow panel.
                        ui.spacing_mut().interact_size.x = 48.0;
                        editors::caption(ui, "Texture");
                        // The button shows the chosen image (or "Choose…") and opens the library.
                        let shown = m.texture.as_deref().map_or_else(|| crate::i18n::t("Choose…"), |t| textures::label(std::path::Path::new(t)));
                        if ui.small_button(shown).on_hover_text(crate::i18n::t("Texture library: folders, previews, search")).clicked() {
                            self.textures.open_for = Some(textures::Target::Material(m.name.clone()));
                        }
                        ui.end_row();
                        ui.label("");
                        if ui.small_button(crate::i18n::t("by article")).on_hover_text(crate::i18n::t("Find d(<article>)1.jpg in the texture folders (Baltlaminat)")).clicked() {
                            match self.textures.dirs().iter().find_map(|d| cabinetcraft_core::library::find_texture(std::path::Path::new(d), &m.article)) {
                                Some(p) => cmds.push(("material.set", json!({ "name": m.name, "texture": p.display().to_string() }))),
                                None => self.status = format!("No texture for article “{}”", m.article),
                            }
                        }
                        ui.end_row();
                        // Texture image size on the part: along the grain and across.
                        for (k, label) in [(0, "Tile along, mm"), (1, "Tile across, mm")] {
                            editors::caption(ui, label).on_hover_text(crate::i18n::t("Texture image size on the part, mm: along the grain × across"));
                            let mut tile = m.texture_size.unwrap_or([1000.0, 1000.0]);
                            let r = crate::expr::add(ui, &mut tile[k], |d| d.range(10.0..=5000.0));
                            if done(&r) && Some(tile) != m.texture_size {
                                cmds.push(("material.set", json!({ "name": m.name, "texture_size": tile })));
                            }
                            ui.end_row();
                        }
                        // Empty means the general cutting parameters from the "Cutting" tab.
                        for (key, label, value, general) in [("trim", "Trim, mm", m.trim, self.params.trim), ("kerf", "Kerf, mm", m.kerf, self.params.kerf)] {
                            editors::caption(ui, label);
                            let mut v = value.unwrap_or(general);
                            let r = crate::expr::add(ui, &mut v, |d| d.range(0.0..=50.0).speed(0.1));
                            if done(&r) && Some(v) != value {
                                cmds.push(("material.set", json!({ "name": m.name, key: v })));
                            }
                            ui.end_row();
                        }
                        // For the estimate: the price per m² or per sheet (kept per m², converted by the sheet area).
                        editors::caption(ui, "Price");
                        ui.horizontal(|ui| {
                            let area = m.sheet.0 * m.sheet.1 / 1e6;
                            let k = if m.price_per_sheet && area > 0.0 { area } else { 1.0 };
                            let shown = (m.price * k * 100.0).round() / 100.0;
                            let mut v = shown;
                            let r = crate::expr::add(ui, &mut v, |d| d.range(0.0..=1e7).speed(0.1));
                            if done(&r) && v != shown {
                                cmds.push(("material.set", json!({ "name": m.name, "price": v / k })));
                            }
                            let mut per_sheet = m.price_per_sheet;
                            egui::ComboBox::from_id_salt(("price_unit", &m.name)).selected_text(i18n::t(if per_sheet { "per sheet" } else { "per m²" })).show_ui(ui, |ui| {
                                ui.selectable_value(&mut per_sheet, false, i18n::t("per m²"));
                                ui.add_enabled_ui(area > 0.0, |ui| ui.selectable_value(&mut per_sheet, true, i18n::t("per sheet")));
                            });
                            if per_sheet != m.price_per_sheet {
                                cmds.push(("material.set", json!({ "name": m.name, "price_per_sheet": per_sheet })));
                            }
                        });
                        ui.end_row();
                        editors::caption(ui, "Weight of 1 m², kg");
                        let mut v = m.weight;
                        let r = crate::expr::add(ui, &mut v, |d| d.range(0.0..=1e6).speed(0.1));
                        if done(&r) && v != m.weight {
                            cmds.push(("material.set", json!({ "name": m.name, "weight": v })));
                        }
                        ui.end_row();
                    });
                    ui.add_space(4.0);
                    ui.horizontal_wrapped(|ui| {
                        if ui.small_button(crate::i18n::t("Save to library")).on_hover_text(crate::i18n::t("Add or replace this material in the library of this machine")).clicked() {
                            match design::catalog::upsert_material(m.clone()) {
                                Ok(_) => self.status = crate::i18n::t(format!("Saved to the library: “{}”", m.name)),
                                Err(e) => self.error = Some(e),
                            }
                        }
                        if design::catalog::material_outdated(m, &library_materials) {
                            ui.colored_label(Color32::from_rgb(0xf5, 0x9e, 0x3b), crate::i18n::t("library copy differs"))
                                .on_hover_text(crate::i18n::t("The library has another version of this material; the project keeps its own copy"));
                            if ui.small_button(crate::i18n::t("Update from library")).clicked() {
                                cmds.push(("material.use", json!({ "name": m.name })));
                            }
                        }
                    });
                });
            }
            let nm = &mut self.new_material;
            let name_id = egui::Id::new("new_material_name");
            let names: Vec<&str> = project.materials.iter().map(|m| m.name.as_str()).collect();
            // While not being edited the name is the first free one in this project ("Chipboard 16", else "Chipboard 16 (2)"…):
            // the form is shared by all tabs.
            if !ui.memory(|m| m.has_focus(name_id)) {
                let free = free_name(&nm.name, &names);
                if free != nm.name {
                    nm.name = free;
                }
            }
            let taken = names.contains(&nm.name.trim());
            ui.add_space(6.0);
            if !self.adding.0 {
                if ui.button(crate::i18n::t("➕ New material")).clicked() {
                    self.adding.0 = true;
                }
                return;
            }
            egui::Frame::group(ui.style()).fill(Color32::from_rgb(0x1f, 0x2d, 0x40)).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.strong(crate::i18n::t("➕ New material"));
                editors::props(ui, "new_mat", |ui| {
                    editors::caption(ui, "Name");
                    let field = ui.add(egui::TextEdit::singleline(&mut nm.name).id(name_id).desired_width(ui.available_width()));
                    editors::labelled(ui, field);
                    ui.end_row();
                    if taken {
                        editors::caption(ui, "");
                        ui.colored_label(Color32::from_rgb(0xf5, 0x9e, 0x3b), crate::i18n::t("already exists — enter another name"));
                        ui.end_row();
                    }
                    editors::caption(ui, "Thickness, mm");
                    crate::expr::add(ui, &mut nm.thickness, |d| d.range(0.1..=100.0));
                    ui.end_row();
                    editors::caption(ui, "Sheet, mm");
                    ui.horizontal(|ui| {
                        crate::expr::add(ui, &mut nm.sheet.0, |d| d.range(100.0..=6000.0));
                        ui.label("×");
                        crate::expr::add(ui, &mut nm.sheet.1, |d| d.range(100.0..=6000.0));
                    });
                    ui.end_row();
                    editors::caption(ui, "Texture");
                    ui.horizontal(|ui| {
                        let shown = nm.texture.as_deref().map_or_else(|| crate::i18n::t("none"), |t| textures::label(std::path::Path::new(t)));
                        ui.label(shown);
                        if ui.small_button(crate::i18n::t("Choose…")).clicked() {
                            self.textures.open_for = Some(textures::Target::New);
                        }
                    });
                    ui.end_row();
                    editors::caption(ui, "Factor");
                    crate::expr::add(ui, &mut nm.coef, |d| d.range(1.0..=3.0).speed(0.01));
                    ui.end_row();
                });
                let ok = !taken && !nm.name.trim().is_empty();
                ui.horizontal(|ui| {
                    if ui.add_enabled(ok, egui::Button::new(crate::i18n::t("Add material"))).clicked() {
                        cmds.push(("material.add", json!({ "name": nm.name.trim(), "thickness": nm.thickness, "sheet": [nm.sheet.0, nm.sheet.1], "coef": nm.coef, "texture": nm.texture })));
                    }
                    if ui.button(crate::i18n::t("Cancel")).clicked() {
                        self.adding.0 = false;
                    }
                });
            });
        });

        egui::CollapsingHeader::new(crate::i18n::t(format!("Edge banding ({})", project.edges.len()))).show(ui, |ui| {
            for e in &project.edges {
                egui::Frame::group(ui.style()).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    header(ui, &mut cmds, &e.name, ("edge.remove", "Remove the edge banding from the project (if no part uses it)"), "edge.replace", &edge_names);
                    ui.weak(crate::i18n::t(format!("{} mm × {} mm", e.thickness, e.width)));
                    editors::props(ui, ("edge_card", &e.name), |ui| {
                        editors::caption(ui, "Price per metre");
                        let mut v = e.price;
                        let r = crate::expr::add(ui, &mut v, |d| d.range(0.0..=1e6).speed(0.1));
                        if (r.drag_stopped() || (r.changed() && !r.dragged())) && v != e.price {
                            cmds.push(("edge.set", json!({ "name": e.name, "price": v })));
                        }
                        ui.end_row();
                        editors::caption(ui, "Deduct from part");
                        let mut deduct = e.deducts();
                        let resp = ui
                            .checkbox(&mut deduct, "")
                            .on_hover_text(crate::i18n::t(
                                "Deduct the banding thickness from the blank cut size; otherwise the banding is applied over the cut size",
                            ));
                        if editors::labelled(ui, resp).changed() {
                            cmds.push(("edge.set", json!({ "name": e.name, "deduct": deduct })));
                        }
                        ui.end_row();
                    });
                    ui.add_space(4.0);
                    ui.horizontal_wrapped(|ui| {
                        if ui.small_button(crate::i18n::t("Save to library")).on_hover_text(crate::i18n::t("Add or replace this edge banding in the library of this machine")).clicked() {
                            match design::catalog::upsert_edge(e.clone()) {
                                Ok(_) => self.status = crate::i18n::t(format!("Saved to the library: “{}”", e.name)),
                                Err(err) => self.error = Some(err),
                            }
                        }
                        if design::catalog::edge_outdated(e, &library_edges) {
                            ui.colored_label(Color32::from_rgb(0xf5, 0x9e, 0x3b), crate::i18n::t("library copy differs"))
                                .on_hover_text(crate::i18n::t("The library has another version of this edge banding; the project keeps its own copy"));
                            if ui.small_button(crate::i18n::t("Update from library")).clicked() {
                                cmds.push(("edge.use", json!({ "name": e.name })));
                            }
                        }
                    });
                });
            }
            let (n, t, w, deduct) = &mut self.new_edge;
            let name_id = egui::Id::new("new_edge_name");
            let names: Vec<&str> = project.edges.iter().map(|e| e.name.as_str()).collect();
            if !ui.memory(|m| m.has_focus(name_id)) {
                let free = free_name(n, &names);
                if free != *n {
                    *n = free;
                }
            }
            let taken = names.contains(&n.trim());
            ui.add_space(6.0);
            if !self.adding.1 {
                if ui.button(crate::i18n::t("➕ New edge banding")).clicked() {
                    self.adding.1 = true;
                }
                return;
            }
            egui::Frame::group(ui.style()).fill(Color32::from_rgb(0x1f, 0x2d, 0x40)).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.strong(crate::i18n::t("➕ New edge banding"));
                editors::props(ui, "new_edge", |ui| {
                    editors::caption(ui, "Name");
                    let field = ui.add(egui::TextEdit::singleline(n).id(name_id).desired_width(ui.available_width()));
                    editors::labelled(ui, field);
                    ui.end_row();
                    if taken {
                        editors::caption(ui, "");
                        ui.colored_label(Color32::from_rgb(0xf5, 0x9e, 0x3b), crate::i18n::t("already exists — please enter another name"));
                        ui.end_row();
                    }
                    editors::caption(ui, "Thickness");
                    crate::expr::add(ui, t, |d| d.range(0.1..=5.0).speed(0.1).suffix(crate::i18n::t(" mm")));
                    ui.end_row();
                    editors::caption(ui, "Width");
                    crate::expr::add(ui, w, |d| d.range(1.0..=100.0).suffix(crate::i18n::t(" mm")));
                    ui.end_row();
                    editors::caption(ui, "Deduct from part");
                    let resp = ui
                        .checkbox(deduct, "")
                        .on_hover_text(crate::i18n::t(
                            "Deduct the banding thickness from the blank cut size; otherwise the banding is applied over the cut size",
                        ));
                    editors::labelled(ui, resp);
                    ui.end_row();
                });
                ui.horizontal(|ui| {
                    if ui.add_enabled(!taken && !n.trim().is_empty(), egui::Button::new(crate::i18n::t("Add edge banding"))).clicked() {
                        cmds.push(("edge.add", json!({ "name": n.trim(), "thickness": t, "width": w, "deduct": *deduct })));
                    }
                    if ui.button(crate::i18n::t("Cancel")).clicked() {
                        self.adding.1 = false;
                    }
                });
            });
        });

        for (cmd, p) in cmds {
            let added = self.exec_ret(cmd, p).is_some();
            // After adding via the form, use the next free name so the second add doesn't hit "already exists".
            let Some(s) = self.session.as_ref().filter(|_| added) else {
                continue;
            };
            if cmd == "material.add" {
                self.adding.0 = false;
                let taken: Vec<&str> = s
                    .project
                    .materials
                    .iter()
                    .map(|m| m.name.as_str())
                    .collect();
                self.new_material.name = free_name(&self.new_material.name, &taken);
            } else if cmd == "edge.add" {
                self.adding.1 = false;
                let taken: Vec<&str> = s.project.edges.iter().map(|e| e.name.as_str()).collect();
                self.new_edge.0 = free_name(&self.new_edge.0, &taken);
            }
        }
    }

    /// Select a part (or clear the selection). With Ctrl, add it to or remove it from the selection.
    fn select(&mut self, part: Option<usize>) {
        let add = self.ctx_ctrl;
        self.object_sel = None;
        let Ok(parts) = &self.parts else { return };
        let sel = part.filter(|&i| i < parts.len()).map(|i| Sel::of(parts, i));
        match (sel, add) {
            (Some(s), true) => {
                if let Some(k) = self.selection.iter().position(|x| *x == s) {
                    self.selection.remove(k);
                } else {
                    self.selection.push(s);
                }
            }
            (Some(s), false) => {
                self.selection = vec![s];
                self.furniture_sel = None;
            }
            (None, true) => {}
            (None, false) => {
                self.selection.clear();
                self.furniture_sel = None;
            }
        }
    }

    /// The primary selected part.
    fn selected(&self) -> Option<usize> {
        self.selection
            .last()
            .and_then(|s| s.find(self.parts.as_ref().ok()?))
    }

    /// The part targeted by the context menu: the right-clicked part when it still exists,
    /// otherwise the primary selection.
    fn menu_part_index(&self) -> Option<usize> {
        let parts = self.parts.as_ref().ok()?;
        self.menu_part
            .filter(|&i| i < parts.len())
            .or_else(|| self.selected())
    }

    fn selected_all(&self) -> Vec<usize> {
        let Ok(parts) = &self.parts else {
            return Vec::new();
        };
        self.selection
            .iter()
            .filter_map(|s| s.find(parts))
            .collect()
    }

    /// Objects to act on: a tree panel itself, a template part means the whole template.
    fn targets(&self) -> Vec<u32> {
        let Ok(parts) = &self.parts else {
            return Vec::new();
        };
        let mut ids: Vec<u32> = Vec::new();
        for i in self.selected_all() {
            let id = if parts[i].id != 0 {
                parts[i].id
            } else {
                parts[i].owner
            };
            if !ids.contains(&id) {
                ids.push(id);
            }
        }
        ids
    }

    /// Bounding box of the selection: (min, max).
    fn selection_bounds(&self) -> Option<([f64; 3], [f64; 3])> {
        let parts = self.parts.as_ref().ok()?;
        self.selected_all()
            .iter()
            .map(|&i| &parts[i])
            .fold(None, |acc, p| {
                let (lo, hi) = acc.unwrap_or(([f64::MAX; 3], [f64::MIN; 3]));
                Some((
                    std::array::from_fn(|k| lo[k].min(p.origin[k])),
                    std::array::from_fn(|k| hi[k].max(p.origin[k] + p.size[k])),
                ))
            })
    }

    /// Fastener/component source by file (read once; an unreadable model stays empty).
    /// A cabinet leg's mesh, one per height (the same `Arc` every frame: the scene is not rebuilt).
    fn leg_source(&mut self, h: f64) -> LoadedFurniture {
        // "\0" — no file path starts with it.
        let key = format!("\0leg {h}");
        self.meshes
            .entry(key)
            .or_insert_with(|| LoadedFurniture {
                mesh: std::sync::Arc::new(design::leg_mesh(h)),
                model: None,
            })
            .clone()
    }

    fn furniture_source(&mut self, source: &str) -> LoadedFurniture {
        if source.trim().is_empty() {
            return LoadedFurniture::default();
        }
        if let Some(m) = self.meshes.get(source) {
            return m.clone();
        }
        let base = self.path.as_deref().and_then(std::path::Path::parent);
        let resolved = cabinetcraft_core::assets::resolve(source, base);
        let loaded = match cabinetcraft_core::library::read(&resolved) {
            Ok(model) => LoadedFurniture {
                mesh: std::sync::Arc::new(model.mesh),
                model: model.model.map(std::sync::Arc::new),
            },
            Err(e) => {
                eprintln!("[hardware] {e}");
                LoadedFurniture::default()
            }
        };
        self.meshes.insert(source.to_string(), loaded.clone());
        loaded
    }

    /// The "Explode" command for an object: block, cabinet, corner module or countertop.
    fn explode_cmd(&self, id: u32) -> Option<&'static str> {
        let pr = &self.session.as_ref()?.project;
        if pr.cabinets.iter().any(|c| c.id == id) {
            Some("cabinet.explode")
        } else if pr.corners.iter().any(|c| c.id == id) {
            Some("corner.explode")
        } else if pr.countertops.iter().any(|c| c.id == id) {
            Some("countertop.explode")
        } else {
            matches!(
                pr.objects.iter().find(|o| o.id() == id),
                Some(design::Object::Block(_))
            )
            .then_some("block.explode")
        }
    }

    /// Objects that Delete removes: selected parts or the selected furniture.
    fn delete_targets(&self) -> Vec<u32> {
        let ids = self.targets();
        if ids.is_empty() {
            self.furniture_sel.into_iter().collect()
        } else {
            ids
        }
    }

    /// Right-click menu items; returns the chosen one.
    fn menu_items(&self, ui: &mut egui::Ui) -> Option<MenuAct> {
        let editable = self.session.is_some();
        let del = self.delete_targets();
        let ids = self.targets();
        let mut act = None;
        let add_at = self.context_add_point();
        if del.is_empty() && add_at.is_none() {
            ui.label(crate::i18n::t("Nothing selected"));
            return None;
        }
        if !del.is_empty() {
            if ui
                .add_enabled(
                    editable && !del.is_empty(),
                    egui::Button::new(crate::i18n::t(format!("Delete ({})", del.len())))
                        .shortcut_text("Del"),
                )
                .clicked()
            {
                act = Some(MenuAct::Delete);
            }
            if ui
                .add_enabled(
                    editable && !ids.is_empty(),
                    egui::Button::new(crate::i18n::t("Group into block")),
                )
                .clicked()
            {
                act = Some(MenuAct::Block);
            }
            let explodable = ids.iter().any(|&id| self.explode_cmd(id).is_some());
            if ui.add_enabled(editable && explodable, egui::Button::new(crate::i18n::t("Explode"))).on_hover_text(crate::i18n::t("Block — contents to the project root; cabinet, corner unit, countertop — into separate panels")).clicked() {
            act = Some(MenuAct::Explode);
        }
            ui.menu_button(crate::i18n::t("Guide line at the edge"), |ui| {
                for (axis, high, label) in [
                    (0, false, "Left edge"),
                    (0, true, "Right edge"),
                    (1, false, "Bottom edge"),
                    (1, true, "Top edge"),
                    (2, false, "Back edge"),
                    (2, true, "Front edge"),
                ] {
                    if ui
                        .add_enabled(editable, egui::Button::new(crate::i18n::t(label)))
                        .clicked()
                    {
                        act = Some(MenuAct::Guide(axis, high));
                    }
                }
            });
            ui.separator();
            if ui
                .add_enabled(
                    self.selected().is_some(),
                    egui::Button::new(crate::i18n::t("Comment with the chat…")),
                )
                .clicked()
            {
                act = Some(MenuAct::AskAi);
            }
            if ui
                .button(crate::i18n::t("Select the same material"))
                .on_hover_text(crate::i18n::t(
                    "Every part made of the material of the clicked one",
                ))
                .clicked()
            {
                act = Some(MenuAct::SameMaterial);
            }
            if ui.button(crate::i18n::t("Clear selection")).clicked() {
                act = Some(MenuAct::Deselect);
            }
        }
        if let Some(at) = add_at {
            if !del.is_empty() {
                ui.separator();
            }
            for (plane, label) in [
                ("horizontal", "Shelf into an opening"),
                ("vertical", "Partition into an opening"),
                ("front", "Front panel into an opening"),
                ("door", "Door into an opening"),
                ("drawers", "Drawers into an opening"),
            ] {
                if ui.button(crate::i18n::t(label)).clicked() {
                    act = Some(MenuAct::AddAt(plane, at));
                }
            }
        }
        if act.is_some() {
            ui.close();
        }
        act
    }

    /// Deletes the selected parts. Each key is re-resolved against the rebuilt project, so removing
    /// a template element never shifts the index of the next one.
    fn delete_parts(&mut self) {
        if self.session.is_none() {
            return;
        }
        let keys: Vec<String> = {
            let Ok(parts) = &self.parts else { return };
            let mut keys: Vec<String> = Vec::new();
            for i in self.selected_all() {
                if !keys.contains(&parts[i].key) {
                    keys.push(parts[i].key.clone());
                }
            }
            keys
        };
        let mut refused: Vec<String> = Vec::new();
        for key in keys {
            let (Some(s), Ok(parts)) = (&self.session, &self.parts) else {
                return;
            };
            let Some(part) = parts.iter().find(|p| p.key == key) else {
                continue;
            };
            match delete_cmds(&s.project, part) {
                Ok(cmds) => {
                    for (cmd, p) in cmds {
                        self.exec(cmd, p);
                    }
                }
                Err(e) => refused.push(e),
            }
        }
        self.selection.clear();
        self.furniture_sel = None;
        self.object_sel = None;
        if !refused.is_empty() {
            self.error = Some(refused.join("; "));
        }
    }

    fn menu_apply(&mut self, act: MenuAct) {
        if self.session.is_none() && !matches!(act, MenuAct::Deselect | MenuAct::AskAi) {
            return;
        }
        match act {
            MenuAct::Delete => {
                if !self.selected_all().is_empty() {
                    self.delete_parts();
                    return;
                }
                let ids = self.delete_targets();
                if ids.is_empty() {
                    return;
                }
                self.exec("object.remove", json!({ "ids": ids }));
                self.selection.clear();
                self.furniture_sel = None;
                self.object_sel = None;
            }
            MenuAct::Block => {
                let ids = self.targets();
                self.exec("block.create", json!({ "ids": ids }));
            }
            MenuAct::Explode => {
                for id in self.targets() {
                    if let Some(cmd) = self.explode_cmd(id) {
                        self.exec(cmd, json!({ "id": id }));
                    }
                }
                self.selection.clear();
                self.object_sel = None;
            }
            MenuAct::Deselect => {
                self.selection.clear();
                self.furniture_sel = None;
                self.object_sel = None;
            }
            MenuAct::Guide(axis, high) => {
                let Some((lo, hi)) = self.selection_bounds() else {
                    return;
                };
                let at = if high { hi[axis] } else { lo[axis] };
                self.exec(
                    "guide.add",
                    json!({ "axis": (["x", "y", "z"][axis]), "at": (at * 10.0).round() / 10.0 }),
                );
            }
            MenuAct::AskAi => {
                let target = {
                    let Ok(parts) = &self.parts else { return };
                    let Some(i) = self.menu_part_index() else {
                        return;
                    };
                    let part = &parts[i];
                    let name = part.panel.name.trim();
                    let title = if name.is_empty() {
                        part.key.clone()
                    } else {
                        name.to_string()
                    };
                    (title, crate::assistant::part_note(part))
                };
                self.assistant.open_ask(target.0, target.1);
            }
            MenuAct::SameMaterial => {
                let Ok(parts) = &self.parts else { return };
                let Some(m) = self.selected().map(|i| parts[i].panel.material.clone()) else {
                    return;
                };
                self.selection = (0..parts.len())
                    .filter(|&i| parts[i].panel.material == m)
                    .map(|i| Sel::of(parts, i))
                    .collect();
                self.furniture_sel = None;
                self.object_sel = None;
            }
            MenuAct::AddAt(plane, at) => self.add_at(plane, at),
        }
    }

    /// Front-view point of the open context menu when it lies in a cabinet or exploded block.
    fn context_add_point(&self) -> Option<[f64; 2]> {
        self.menu_point
            .filter(|&at| self.cabinet_at(at).is_some() || self.block_at(at).is_some())
    }

    /// Adds a piece directly into the opening at the right-click point in the front view.
    fn add_at(&mut self, plane: &'static str, at: [f64; 2]) {
        if self.session.is_none() {
            return;
        }
        let Some(tool) = self.default_fill_tool(plane) else {
            return;
        };
        self.fill = Some(tool);
        self.fill_at(at);
        self.fill = None;
        self.viewport.fill_hover = None;
        for v in &mut self.views {
            v.fill_hover = None;
        }
    }

    /// Right-click on part `hit`: record it for the menu; if it isn't selected, select only it (as in Bazis).
    fn menu_pick(&mut self, hit: Option<usize>) {
        let valid = hit.filter(|&i| self.parts.as_ref().is_ok_and(|parts| i < parts.len()));
        self.menu_part = valid;
        if let Some(i) = valid
            && !self.selected_all().contains(&i)
        {
            self.selection.clear();
            self.select(Some(i));
        }
    }

    /// The "Model analysis" window: clicking a problem selects its parts.
    fn problems_window(&mut self, ctx: &egui::Context) {
        let Some(list) = &self.problems else { return };
        let mut open = true;
        let mut pick: Option<Vec<usize>> = None;
        egui::Window::new(crate::i18n::t(format!("Model analysis — problems: {}", list.len()))).open(&mut open).default_width(460.0).show(ctx, |ui| {
            if list.is_empty() {
                ui.label(crate::i18n::t("No problems: no intersections, fasteners and hardware in place, parts fit the sheet."));
            }
            egui::ScrollArea::vertical().max_height(400.0).show(ui, |ui| {
                for p in list {
                    let r = ui.add(egui::Label::new(format!("{}: {}", p.kind, p.message)).sense(egui::Sense::click()));
                    if r.clicked() && !p.parts.is_empty() {
                        pick = Some(p.parts.clone());
                    }
                }
            });
        });
        if let (Some(ids), Ok(parts)) = (pick, &self.parts) {
            // Analysis may have run on an imported copy, so select by part numbers of the current model.
            self.selection = ids
                .into_iter()
                .filter(|&i| i < parts.len())
                .map(|i| Sel::of(parts, i))
                .collect();
            self.object_sel = None;
        }
        if !open {
            self.problems = None;
        }
    }

    /// Run a script: without windows it finishes immediately; with windows it lives while its window is open.
    fn start_script(&mut self, path: &std::path::Path) {
        let Some(s) = &self.session else { return };
        let source = match script::read_script(path) {
            Ok(t) => t,
            Err(e) => return self.error = Some(e),
        };
        let dir = path.parent().map(PathBuf::from).unwrap_or_default();
        let selection = self
            .selection
            .iter()
            .map(|x| (x.owner, x.id, x.nth))
            .collect();
        let opts = script::Options {
            sandbox: dir.clone(),
            script_dir: dir,
            selection,
            ..Default::default()
        };
        let mut rt = script::Runtime::start(s, &source, opts);
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let win = if rt.error.is_none() && !rt.forms().is_empty() {
            ScriptWin {
                name,
                rt: Some(rt),
                done: None,
            }
        } else {
            let Some(s) = &mut self.session else { return };
            let r = rt.finish(s);
            ScriptWin {
                name,
                rt: None,
                done: Some(r),
            }
        };
        self.script = Some(win);
        self.refresh();
    }

    /// Script window: its forms, messages, "Apply" / "Cancel".
    fn script_window(&mut self, ctx: &egui::Context) {
        let Some(win) = &mut self.script else { return };
        let mut open = true;
        let (mut apply, mut cancel) = (false, false);
        let mut events = Vec::new();
        egui::Window::new(crate::i18n::t(format!("Script: {}", win.name)))
            .open(&mut open)
            .default_width(420.0)
            .show(ctx, |ui| {
                if let Some(rt) = &mut win.rt {
                    for f in rt.forms() {
                        ui.heading(f["Caption"].as_str().unwrap_or("Script window"));
                        script_control(ui, &f, &mut events);
                        ui.separator();
                    }
                    for l in rt.log() {
                        ui.label(crate::i18n::t(l));
                    }
                    if let Some(e) = &rt.error {
                        ui.colored_label(Color32::from_rgb(200, 40, 40), e);
                    }
                    ui.horizontal(|ui| {
                        apply = ui
                            .button(crate::i18n::t("Apply"))
                            .on_hover_text(crate::i18n::t(
                                "Script changes into the model (one undo step)",
                            ))
                            .clicked();
                        cancel = ui.button(crate::i18n::t("Undo")).clicked();
                    });
                } else if let Some(r) = &win.done {
                    for l in &r.log {
                        ui.label(crate::i18n::t(l));
                    }
                    match &r.error {
                        Some(e) => ui.colored_label(
                            Color32::from_rgb(200, 40, 40),
                            format!(
                                "{}\n{}",
                                crate::i18n::t(format!("Error: {e}")),
                                crate::i18n::t("The model was not changed.")
                            ),
                        ),
                        None => ui.label(crate::i18n::t(format!("Done. Changes: {}.", r.changes))),
                    };
                }
            });
        if let Some(rt) = &mut win.rt {
            for e in events {
                match e {
                    ScriptEvent::Click(id) => rt.click(id),
                    ScriptEvent::Change(id, field, v) => rt.change(id, field, &v),
                }
            }
            // The script closed all its windows: finish, as with "Apply".
            if rt.error.is_none() && rt.forms().is_empty() {
                apply = true;
            }
        }
        if apply && let (Some(rt), Some(s)) = (win.rt.take(), &mut self.session) {
            win.done = Some(rt.finish(s));
            self.refresh();
            return;
        }
        if cancel || !open {
            self.script = None;
        }
    }

    /// "Fasteners": .fr3d models from a folder, previews, search, "Place".
    fn library_panel(&mut self, ui: &mut egui::Ui) {
        if !self.library.scanned {
            self.library.scan();
        }
        let loading = self.library.poll();
        let mut changed = false;
        egui::CollapsingHeader::new(crate::i18n::t(format!(
            "Hardware folders ({})",
            self.library.dirs.len()
        )))
        .default_open(self.library.dirs.is_empty())
        .show(ui, |ui| {
            let mut remove = None;
            for (i, d) in self.library.dirs.iter().enumerate() {
                ui.horizontal(|ui| {
                    if ui
                        .small_button("×")
                        .on_hover_text(crate::i18n::t(
                            "Remove the folder from the library (files are not deleted)",
                        ))
                        .clicked()
                    {
                        remove = Some(i);
                    }
                    ui.add(egui::Label::new(d.as_str()).truncate())
                        .on_hover_text(d.as_str());
                });
            }
            if let Some(i) = remove {
                self.library.dirs.remove(i);
                changed = true;
            }
            ui.horizontal(|ui| {
                if ui.button(crate::i18n::t("+ Add folder…")).clicked()
                    && let Some(d) = rfd::FileDialog::new().pick_folder()
                {
                    let d = d.display().to_string();
                    if !self.library.dirs.contains(&d) {
                        self.library.dirs.push(d);
                        changed = true;
                    }
                }
                if ui
                    .button(crate::i18n::t("Refresh"))
                    .on_hover_text(crate::i18n::t("Rescan the folders (after adding files)"))
                    .clicked()
                {
                    self.library.scan();
                }
            });
        });
        if changed {
            self.settings.library_dirs = self.library.dirs.clone();
            self.settings.save();
            self.library.scan();
        }
        ui.horizontal(|ui| {
            ui.label(crate::i18n::t("Search"));
            ui.text_edit_singleline(&mut self.library.search);
        });
        for e in &self.library.errors {
            ui.colored_label(Color32::from_rgb(200, 40, 40), e);
        }
        let editable = self.session.is_some();
        let right = self.free_x();
        if loading {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(crate::i18n::t("Reading hardware folders…"));
            });
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(100));
            return;
        }
        let roots: Vec<PathBuf> = self.library.dirs.iter().map(PathBuf::from).collect();
        let place = library::show(
            ui,
            &roots,
            &self.library.models,
            &mut self.library.thumbs,
            editable,
            &self.library.search,
        );
        if let Some(p) = place {
            self.exec(
                "furniture.add",
                json!({ "path": p, "position": [right, 0, 0] }),
            );
        }
    }

    /// Properties of the selected furniture: position, holes, deletion.
    fn furniture_properties(&mut self, ui: &mut egui::Ui, id: u32) {
        let Some(s) = &self.session else { return };
        let Some((f, fr)) = design::furniture(&s.project)
            .into_iter()
            .find(|(f, _)| f.id == id)
        else {
            self.furniture_sel = None;
            return;
        };
        let lost = design::furniture_lost_holes(&s.project)
            .into_iter()
            .find(|(n, _)| *n == f.name)
            .map_or(0, |x| x.1);
        let mut cmds: Cmds = Vec::new();
        let is_component = std::path::Path::new(&f.source)
            .extension()
            .and_then(|e| e.to_str())
            .map(str::to_ascii_lowercase)
            .is_some_and(|e| matches!(e.as_str(), "glb" | "gltf" | "obj"));
        let heading = if is_component {
            crate::i18n::t(format!("Component “{}”", f.name))
        } else {
            crate::i18n::t(format!("Hardware “{}”", f.name))
        };
        ui.heading(heading);
        editors::props(ui, "furn", |ui| {
            editors::caption(ui, "Type");
            editors::value_box(
                ui,
                if f.kind.is_empty() {
                    "—".to_string()
                } else {
                    crate::i18n::t(&f.kind)
                },
            );
            ui.end_row();
            editors::caption(ui, "File");
            editors::value_box(ui, f.source.clone());
            ui.end_row();
            editors::caption(ui, "Size");
            editors::value_box(
                ui,
                format!(
                    "{:.0} × {:.0} × {:.0} mm",
                    f.hi[0] - f.lo[0],
                    f.hi[1] - f.lo[1],
                    f.hi[2] - f.lo[2]
                ),
            );
            ui.end_row();
            editors::caption(ui, "Holes");
            editors::value_box(ui, format!("{} (missed panels: {lost})", f.holes.len()));
            ui.end_row();
            editors::caption(ui, "Origin X, Y, Z");
            if let Some(o) = editors::position_editor(ui, fr.origin) {
                let d: [f64; 3] = std::array::from_fn(|k| o[k] - fr.origin[k]);
                cmds.push(("object.move", json!({ "ids": [id], "d": d })));
            }
            ui.end_row();
        });
        if lost > 0 {
            ui.colored_label(
                Color32::from_rgb(200, 40, 40),
                crate::i18n::t("Some holes hang in the air: push the model against a panel."),
            );
        }
        let (_, axis, angle, _) = &mut self.actions;
        ui.horizontal(|ui| {
            for a in ['x', 'y', 'z'] {
                ui.selectable_value(axis, a, a.to_ascii_uppercase().to_string());
            }
            crate::expr::add(ui, angle, |d| d.range(-360.0..=360.0).suffix("°"));
            if ui.button(crate::i18n::t("Rotate")).clicked() {
                cmds.push(("object.rotate", json!({ "ids": [id], "axis": axis.to_string(), "angle": *angle, "center": fr.origin })));
            }
        });
        if ui
            .button(crate::i18n::t(if is_component {
                "Delete component"
            } else {
                "Delete hardware"
            }))
            .clicked()
        {
            cmds.push(("object.remove", json!({ "ids": [id] })));
            self.furniture_sel = None;
        }
        for (cmd, v) in cmds {
            self.exec(cmd, v);
        }
    }

    /// "Fasteners": between two selected panels, on all joints of the selected ones; this panel's fasteners.
    fn fastener_panel(
        &mut self,
        ui: &mut egui::Ui,
        project: &Project,
        panel: u32,
        cmds: &mut Cmds,
    ) {
        let panels: Vec<u32> = self
            .targets()
            .into_iter()
            .filter(|id| project.panels().iter().any(|p| p.id == *id))
            .collect();
        egui::CollapsingHeader::new(crate::i18n::t("Fasteners")).default_open(panels.len() >= 2).show(ui, |ui| {
            let names = editors::fastener_names(project);
            if let Some(Some(v)) = editors::choose(ui, "fast_kind", Some(&self.fastener_kind), &names, false) {
                self.fastener_kind = v;
            }
            ui.horizontal(|ui| {
                let two = panels.len() == 2;
                if ui.add_enabled(two, egui::Button::new(crate::i18n::t("Between selected"))).on_disabled_hover_text(crate::i18n::t("Select two panels (Ctrl+click): the edge of one on the face of the other")).clicked() {
                    cmds.push(("fastener.add", json!({ "kind": self.fastener_kind, "a": panels[0], "b": panels[1] })));
                }
                if ui.button(crate::i18n::t("On all joints of the selection")).clicked() {
                    cmds.push(("fastener.auto", json!({ "kind": self.fastener_kind, "ids": panels })));
                }
            });
            for f in project.fasteners.iter().filter(|f| f.a == panel || f.b == panel) {
                ui.horizontal(|ui| {
                    ui.label(crate::i18n::t(format!("{} — panels {} and {}", f.kind, f.a, f.b)));
                    if ui.small_button(crate::i18n::t("delete")).clicked() {
                        cmds.push(("fastener.remove", json!({ "id": f.id })));
                    }
                });
            }
            for (_, e) in design::hanging_fasteners(project) {
                ui.colored_label(Color32::from_rgb(200, 40, 40), e);
            }
        });
    }

    /// Properties of a cabinet, corner unit or countertop chosen by its row in the model tree: its
    /// full editor (dimensions, method, shelves, drawers, fronts), without selecting a random part first.
    fn object_properties(&mut self, ui: &mut egui::Ui, id: u32) -> bool {
        let Some(s) = &self.session else {
            return false;
        };
        let project = s.project.clone();
        if let Some(c) = project.cabinets.iter().find(|c| c.id == id) {
            let title = format!(
                "{} “{}” · {}×{}×{} mm",
                crate::i18n::t("Cabinet"),
                c.name,
                num(c.width),
                num(c.height),
                num(c.depth)
            );
            property_header(ui, &crate::i18n::t("Properties"), &title, &[], None);
            ui.add_space(6.0);
            let mut cmds: Cmds = Vec::new();
            let t = project.material(&c.material).map_or(16.0, |m| m.thickness);
            let vars = vec![
                (["W", bazis("alias.W")], c.width, "width"),
                (["H", bazis("alias.H")], c.height, "height"),
                (["D", bazis("alias.D")], c.depth, "depth"),
                (["P", bazis("alias.P")], c.plinth, "plinth"),
                (["T", bazis("alias.T")], t, "material thickness"),
            ];
            expr::with_vars(vars, || {
                editors::cabinet_editor_at(ui, &project, c, None, &mut cmds)
            });
            ui.add_space(4.0);
            if ui
                .button(crate::i18n::t("Explode into panels"))
                .on_hover_text(crate::i18n::t(
                    "Parts become separate panels of a block; cabinet parameters stop applying",
                ))
                .clicked()
            {
                cmds.push(("cabinet.explode", json!({ "id": c.id })));
            }
            for (cmd, v) in cmds {
                self.exec(cmd, v);
            }
            return true;
        }
        if let Some(c) = project.corners.iter().find(|c| c.id == id) {
            let title = format!(
                "{} “{}” · {}×{}×{} mm",
                crate::i18n::t("Corner unit"),
                c.name,
                num(c.width_x),
                num(c.height),
                num(c.width_z)
            );
            property_header(ui, &crate::i18n::t("Properties"), &title, &[], None);
            ui.add_space(6.0);
            let mut cmds: Cmds = Vec::new();
            let t = project.material(&c.material).map_or(16.0, |m| m.thickness);
            let vars = vec![
                (["W", bazis("alias.W")], c.width_x, "wing X"),
                (["WZ", bazis("alias.WZ")], c.width_z, "wing Z"),
                (["H", bazis("alias.H")], c.height, "height"),
                (["D", bazis("alias.D")], c.depth, "depth"),
                (["P", bazis("alias.P")], c.plinth, "plinth"),
                (["T", bazis("alias.T")], t, "material thickness"),
            ];
            expr::with_vars(vars, || editors::corner_editor(ui, &project, c, &mut cmds));
            for (cmd, v) in cmds {
                self.exec(cmd, v);
            }
            return true;
        }
        if let Some(c) = project.countertops.iter().find(|c| c.id == id) {
            let title = format!("{} “{}”", crate::i18n::t("Countertop"), c.name);
            property_header(ui, &crate::i18n::t("Properties"), &title, &[], None);
            ui.add_space(6.0);
            let mut cmds: Cmds = Vec::new();
            editors::countertop_editor(ui, &project, c, &mut cmds);
            for (cmd, v) in cmds {
                self.exec(cmd, v);
            }
            return true;
        }
        if let Some((name, ids)) = design::block_resize::block_info(&project, id) {
            let bounds = self
                .parts
                .as_ref()
                .ok()
                .and_then(|parts| design::block_resize::block_bounds(parts, &ids));
            let Some((lo, hi)) = bounds else {
                let title = format!("{} “{}”", crate::i18n::t("Block"), name);
                property_header(ui, &crate::i18n::t("Properties"), &title, &[], None);
                ui.add_space(6.0);
                ui.weak(crate::i18n::t("The block has no panels."));
                return true;
            };
            let size: [f64; 3] = std::array::from_fn(|k| hi[k] - lo[k]);
            let title = format!(
                "{} “{}” · {}×{}×{} mm",
                crate::i18n::t("Block"),
                name,
                num(size[0]),
                num(size[1]),
                num(size[2])
            );
            property_header(ui, &crate::i18n::t("Properties"), &title, &[], None);
            ui.add_space(6.0);
            let mut cmds: Cmds = Vec::new();
            let vars = vec![
                (["W", bazis("alias.W")], size[0], "width"),
                (["H", bazis("alias.H")], size[1], "height"),
                (["D", bazis("alias.D")], size[2], "depth"),
            ];
            expr::with_vars(vars, || {
                editors::props(ui, ("block", id), |ui| {
                    editors::caption(ui, "Name");
                    if let Some(n) = editors::text_field(ui, ("block_name", id), &name) {
                        cmds.push(("block.set", json!({ "id": id, "name": n })));
                    }
                    ui.end_row();
                    for (key, label, value) in [
                        ("width", "Width", size[0]),
                        ("height", "Height", size[1]),
                        ("depth", "Depth", size[2]),
                    ] {
                        editors::caption(ui, label);
                        let mut v = value;
                        let r = crate::expr::add(ui, &mut v, |d| {
                            d.range(1.0..=100000.0).suffix(crate::i18n::t(" mm"))
                        });
                        if (r.drag_stopped() || (r.changed() && !r.dragged()))
                            && (v - value).abs() > 0.01
                        {
                            cmds.push(("block.resize", json!({ "id": id, key: v })));
                        }
                        ui.end_row();
                    }
                });
            });
            ui.add_space(4.0);
            ui.weak(crate::i18n::t(
                "Changing the size rescales and moves the panels of the block; board thickness stays.",
            ));
            for (cmd, v) in cmds {
                self.exec(cmd, v);
            }
            return true;
        }
        false
    }

    /// "Properties" of the selected part: its dimensions and the editor of the object it belongs to.
    fn properties_panel(&mut self, ui: &mut egui::Ui) {
        // Header as in cadcraft: title and what is selected.
        let n = self.selected_all().len();
        let what = match (self.furniture_sel, self.selected(), &self.parts) {
            (Some(_), _, _) => crate::i18n::t("Hardware"),
            (None, Some(i), Ok(parts)) if n == 1 => {
                format!("{} {}", parts[i].panel.pos, parts[i].panel.name)
                    .trim()
                    .to_string()
            }
            (None, Some(_), _) => crate::i18n::t(format!("Parts selected: {n}")),
            _ => crate::i18n::t("Nothing selected"),
        };
        ui.add_space(4.0);
        if let Some(id) = self.furniture_sel {
            let title = crate::i18n::t("Hardware");
            let breadcrumb = format!("{} {id}", crate::i18n::t("Hardware"));
            property_header(ui, &title, &breadcrumb, &[], None);
            ui.add_space(6.0);
            self.furniture_properties(ui, id);
            return;
        }
        if let Some(id) = self.object_sel {
            if self.object_properties(ui, id) {
                return;
            }
            self.object_sel = None;
        }
        let Some(i) = self.selected() else {
            // Without a selection the properties panel edits the project itself (the former Project pane).
            let (title, breadcrumb) = match &self.session {
                Some(s) => (crate::i18n::t("Project"), s.project.name.clone()),
                None => (crate::i18n::t("Properties"), what.clone()),
            };
            property_header(ui, &title, &breadcrumb, &[], None);
            ui.add_space(6.0);
            if self.session.is_some() {
                self.project_panel(ui);
            } else {
                ui.weak(crate::i18n::t("Select a part by clicking it in 3D, in the front view or in the model structure. Ctrl+click adds to the selection."));
            }
            return;
        };
        let Ok(parts) = &self.parts else {
            let title = crate::i18n::t("Properties");
            property_header(ui, &title, &what, &[], None);
            ui.add_space(6.0);
            if self.session.is_some() {
                self.project_panel(ui);
            }
            return;
        };
        let part = parts[i].clone();
        let p = &part.panel;
        let (l, w) = p.cut_size();
        let read_only = self.session.is_none();
        let project_snapshot = self.session.as_ref().map(|s| s.project.clone());
        let edit = project_snapshot
            .as_ref()
            .and_then(|pr| pr.part_edits.iter().find(|e| e.key == part.key).cloned());
        let modified = edit.as_ref().is_some_and(|e| {
            e.offset != [0.0; 3]
                || e.material.is_some()
                || e.edges.is_some()
                || !e.oversize.is_empty()
                || e.null
        });
        let title = format!("{} {}", p.pos, p.name).trim().to_string();
        let mut breadcrumb_parts: Vec<String> = Vec::new();
        if let Some(pr) = &project_snapshot {
            if !pr.name.is_empty() {
                breadcrumb_parts.push(pr.name.clone());
            }
            if let Some(c) = pr.cabinets.iter().find(|c| c.id == part.owner) {
                breadcrumb_parts.push(format!("{} “{}”", crate::i18n::t("Cabinet"), c.name));
            } else if let Some(c) = pr.corners.iter().find(|c| c.id == part.owner) {
                breadcrumb_parts.push(format!("{} “{}”", crate::i18n::t("Corner unit"), c.name));
            } else if let Some(c) = pr.countertops.iter().find(|c| c.id == part.owner) {
                breadcrumb_parts.push(format!("{} “{}”", crate::i18n::t("Countertop"), c.name));
            } else if pr.panels().iter().any(|f| f.id == part.id) {
                breadcrumb_parts.push(crate::i18n::t("Panel"));
            }
        }
        breadcrumb_parts.push(title.clone());
        let mut chips: Vec<(String, Color32)> = Vec::new();
        if read_only {
            chips.push((
                crate::i18n::t("Read-only"),
                Color32::from_rgb(0xf5, 0x9e, 0x3b),
            ));
        } else if modified {
            chips.push((crate::i18n::t("Modified"), crate::theme::current().accent()));
        } else if part.id == 0 {
            chips.push((crate::i18n::t("Inherited"), ui.visuals().weak_text_color()));
        }
        if n > 1 {
            chips.push((
                crate::i18n::t(format!("Parts selected: {n}")),
                ui.visuals().weak_text_color(),
            ));
        }
        let mut cmds: Cmds = Vec::new();
        let reset_label = (modified && !read_only).then(|| crate::i18n::t("Reset part"));
        if property_header(
            ui,
            &title,
            &breadcrumb_parts.join(" › "),
            &chips,
            reset_label.as_deref(),
        ) {
            cmds.push(("part.clear", json!({ "key": part.key })));
        }
        ui.add_space(4.0);
        // Read-only details stay available, separated from the editable parameters below.
        egui::CollapsingHeader::new(
            egui::RichText::new(crate::i18n::t("Details"))
                .small()
                .weak(),
        )
        .id_salt("prop_details")
        .default_open((self.expand_props || self.shot_details) && !self.collapse_part)
        .show(ui, |ui| {
            editors::props(ui, "part_info", |ui| {
                editors::caption(ui, "Part");
                editors::value_box(ui, format!("{} {}", p.pos, p.name).trim().to_string());
                ui.end_row();
                editors::caption(ui, "Purpose");
                editors::value_box(ui, crate::i18n::t(crate::editors::kind_name(part.kind)));
                ui.end_row();
                editors::caption(ui, "Material");
                editors::value_box(ui, panel::material_name(&p.material).to_string());
                ui.end_row();
                editors::caption(ui, "Cut size");
                editors::value_box(
                    ui,
                    format!("{} × {} × {} mm", num(l), num(w), num(p.thickness)),
                );
                ui.end_row();
                editors::caption(ui, "Size in project");
                editors::value_box(
                    ui,
                    format!(
                        "{} × {} × {} mm",
                        num(part.size[0]),
                        num(part.size[1]),
                        num(part.size[2])
                    ),
                );
                ui.end_row();
                editors::caption(ui, "Bounding box origin");
                editors::value_box(
                    ui,
                    format!(
                        "X {} Y {} Z {}",
                        num(part.origin[0]),
                        num(part.origin[1]),
                        num(part.origin[2])
                    ),
                );
                ui.end_row();
                editors::caption(ui, "Edge banding");
                let edges: Vec<String> = [Side::L1, Side::L2, Side::W1, Side::W2]
                    .iter()
                    .filter_map(|&sd| {
                        let t = p
                            .edges
                            .iter()
                            .filter(|e| p.side(e) == sd)
                            .map(|e| e.thickness)
                            .fold(0.0, f64::max);
                        (t > 0.0).then(|| format!("{sd:?} {}", num(t)))
                    })
                    .collect();
                editors::value_box(
                    ui,
                    if edges.is_empty() {
                        i18n::t("none")
                    } else {
                        edges.join(", ")
                    },
                );
                ui.end_row();
                editors::caption(ui, "Holes");
                editors::value_box(ui, p.holes.len().to_string());
                ui.end_row();
            });
        });
        ui.add_space(4.0);
        if read_only {
            ui.weak(crate::i18n::t(
                "The Bazis model is read-only. “Make editable” is in the top bar.",
            ));
            return;
        }
        let Some(project) = project_snapshot else {
            return;
        };
        let mut delete_part = false;
        // The selected part comes first: its own overrides, then the cabinet or panel it comes from.
        if part.id == 0 {
            let edit = project.part_edits.iter().find(|e| e.key == part.key);
            let short = |k: &str| {
                k.split_once(':')
                    .map_or_else(|| k.to_string(), |(_, r)| r.to_string())
            };
            let material = if part.is_null() {
                crate::i18n::t("null panel")
            } else {
                crate::panel::material_name(&part.panel.material).to_string()
            };
            let edge_summary = part
                .panel
                .edges
                .first()
                .map(|e| crate::panel::material_name(&e.material).to_string())
                .unwrap_or_else(|| crate::i18n::t("none"));
            let dot = if edit.is_some() { "● " } else { "" };
            egui::CollapsingHeader::new(
                egui::RichText::new(format!(
                    "{dot}{} · {material} · {edge_summary}",
                    crate::i18n::t("Part")
                ))
                .strong(),
            )
            .id_salt("prop_part")
            .default_open(!self.collapse_part)
            .show(ui, |ui| {
                let mut null_panel = edit.is_some_and(|e| e.null);
                if ui
                    .checkbox(&mut null_panel, crate::i18n::t("null panel"))
                    .on_hover_text(crate::i18n::t(
                        "No board: no material, thickness 0; still divides the space for shelves, drawers and fronts and is drawn as a line",
                    ))
                    .changed()
                {
                    cmds.push(("part.set", json!({ "key": part.key, "null": null_panel })));
                }
                ui.add_space(2.0);
                let current_offset = edit.map_or([0.0; 3], |e| e.offset);
                let mut offset = current_offset;
                ui.horizontal(|ui| {
                    ui.label(crate::i18n::t("Offset"));
                    let mut done = false;
                    for (k, axis) in ["X", "Y", "Z"].iter().enumerate() {
                        crate::editors::field_label(ui, axis);
                        let r = crate::expr::add(ui, &mut offset[k], |d| {
                            d.speed(1.0)
                                .range(-5000.0..=5000.0)
                                .suffix(" mm")
                        });
                        done |= r.drag_stopped() || (r.changed() && !r.dragged());
                    }
                    if done && offset != current_offset {
                        cmds.push(("part.set", json!({ "key": part.key, "offset": offset })));
                    }
                    if current_offset != [0.0; 3]
                        && ui.small_button(crate::i18n::t("Reset")).clicked()
                    {
                        cmds.push(("part.set", json!({ "key": part.key, "offset": null })));
                    }
                });
                ui.horizontal(|ui| {
                    ui.label(crate::i18n::t("Material"));
                    let current = crate::panel::material_name(&part.panel.material);
                    if let Some(pick) = editors::choose_material(
                        ui,
                        ("part_material", &part.key),
                        Some(current),
                        &project,
                        true,
                    ) {
                        if pick.import
                            && let Some(name) = &pick.name
                        {
                            cmds.push(("material.use", json!({ "name": name })));
                        }
                        cmds.push((
                            "part.set",
                            json!({ "key": part.key, "material": pick.name }),
                        ));
                    }
                    if edit.and_then(|e| e.material.as_ref()).is_some()
                        && ui.small_button(crate::i18n::t("Reset")).clicked()
                    {
                        cmds.push(("part.set", json!({ "key": part.key, "material": null })));
                    }
                });
                let edge = &mut self.edging.0;
                if edge.as_ref().is_none_or(|e| {
                    !project.edges.iter().any(|x| &x.name == e)
                        && !design::catalog::load_edges().iter().any(|l| &l.name == e)
                }) {
                    *edge = part
                        .panel
                        .edges
                        .first()
                        .map(|e| panel::material_name(&e.material).to_string())
                        .or_else(|| project.edges.first().map(|e| e.name.clone()))
                        .or_else(|| {
                            design::catalog::load_edges()
                                .first()
                                .map(|e| e.name.clone())
                        });
                }
                let banded: Vec<usize> = {
                    let mut v: Vec<usize> = part.panel.edges.iter().map(|e| e.segment).collect();
                    v.sort_unstable();
                    v.dedup();
                    v
                };
                let mut picked_edge = false;
                ui.horizontal(|ui| {
                    ui.label(crate::i18n::t("Edge banding"));
                    if let Some(pick) = editors::choose_edge(
                        ui,
                        ("part_edge", &part.key),
                        edge.as_deref(),
                        &project,
                        false,
                    ) {
                        if pick.import
                            && let Some(name) = &pick.name
                        {
                            cmds.push(("edge.use", json!({ "name": name })));
                        }
                        *edge = pick.name;
                        picked_edge = true;
                    }
                });
                if let Some(next) = edge_sides_ui(ui, &part.panel.edges, part.panel.segs.len()) {
                    if let Some(name) =
                        edge_name_for_project(&project, edge.as_deref(), &mut cmds)
                    {
                        cmds.push((
                            "part.set",
                            json!({ "key": part.key, "edges": { "material": name, "segments": next } }),
                        ));
                    }
                } else if picked_edge
                    && !banded.is_empty()
                    && let Some(name) =
                        edge_name_for_project(&project, edge.as_deref(), &mut cmds)
                {
                    cmds.push((
                        "part.set",
                        json!({ "key": part.key, "edges": { "material": name, "segments": banded } }),
                    ));
                }
                if banded.is_empty()
                    && !project.edges.is_empty()
                {
                    ui.weak(crate::i18n::t(
                        "Choose the banding and mark the edges that carry it",
                    ));
                }
                if edit.and_then(|e| e.edges.as_ref()).is_some()
                    && ui
                        .small_button(crate::i18n::t("Template banding"))
                        .clicked()
                {
                    cmds.push(("part.set", json!({ "key": part.key, "edges": null })));
                }
            });
            if (part.kind == design::Kind::Drawer || part.key.contains(":drawer:"))
                && let Some(c) = project.cabinets.iter().find(|c| c.id == part.owner)
            {
                egui::CollapsingHeader::new(
                    egui::RichText::new(crate::i18n::t("Drawers")).strong(),
                )
                .id_salt(("prop_drawers", c.id))
                .default_open(true)
                .show(ui, |ui| {
                    crate::editors::props(ui, ("prop_drawers_grid", c.id), |ui| {
                        crate::editors::caption(ui, "Drawer depth").on_hover_text(
                            crate::i18n::t(
                                "Empty — the method depth when set, otherwise the cabinet inner depth minus 10 mm rounded down to 50 mm",
                            ),
                        );
                        if let Some(v) = crate::editors::optional_mm(
                            ui,
                            c.drawer_depth,
                            "auto",
                        ) {
                            cmds.push((
                                "cabinet.set",
                                json!({ "id": c.id, "drawer_depth": v }),
                            ));
                        }
                        ui.end_row();
                    });
                });
            }

            let joints = project.carcass_joints(&part.key);
            let has_depth = part.panel.frame.as_ref().is_some_and(|f| {
                (f.x[2].abs() - 1.0).abs() < 1e-9 || (f.y[2].abs() - 1.0).abs() < 1e-9
            });
            let is_front = matches!(part.kind, design::Kind::Door | design::Kind::Drawer);
            if !joints.is_empty() || has_depth || is_front {
                let explicit = joints.iter().any(|r| r.explicit)
                    || project
                        .part_edits
                        .iter()
                        .find(|e| e.key == part.key)
                        .is_some_and(|e| !e.oversize.is_empty() || !e.priority_over.is_empty());
                let title = if explicit {
                    format!(
                        "● {} · {}",
                        crate::i18n::t("Priority and oversize"),
                        crate::i18n::t("Modified")
                    )
                } else {
                    crate::i18n::t("Priority and oversize").to_string()
                };
                let role_label = |r: &str| -> String {
                    match short(r).as_str() {
                        "left-side" => crate::i18n::t("Left side"),
                        "right-side" => crate::i18n::t("Right side"),
                        "top" => crate::i18n::t("Top panel"),
                        "bottom" => crate::i18n::t("Bottom"),
                        "back" => crate::i18n::t("Back panel"),
                        "front" => crate::i18n::t("Fronts"),
                        "plinth" => crate::i18n::t("Plinth"),
                        other if other.starts_with("partition:") => crate::i18n::t("Partition"),
                        other if other.starts_with("shelf:") => crate::i18n::t("Shelf"),
                        other if other.starts_with("drawer:") => crate::i18n::t("Drawer front"),
                        other if other.starts_with("door:") => crate::i18n::t("Door"),
                        other if other.starts_with("back-rail") => crate::i18n::t("Back rail"),
                        other => other.to_string(),
                    }
                };
                egui::CollapsingHeader::new(egui::RichText::new(title).strong())
                    .id_salt("prop_advanced")
                    .default_open((self.expand_props || self.shot_priority) && !self.collapse_part)
                    .show(ui, |ui| {
                        if !joints.is_empty() {
                            ui.label(egui::RichText::new(crate::i18n::t("Priority")).strong());
                            for row in &joints {
                                let this_wins = row.winner == row.a;
                                let method_wins = row.default_winner == row.a;
                                ui.horizontal(|ui| {
                                    ui.label(format!(
                                        "{} {}",
                                        crate::i18n::t("vs"),
                                        role_label(&row.b)
                                    ));
                                    ui.label(crate::i18n::t("Has priority"));
                                    for (want, text) in [(true, "Yes"), (false, "No")] {
                                        if ui
                                            .selectable_label(
                                                this_wins == want,
                                                crate::i18n::t(text),
                                            )
                                            .clicked()
                                            && this_wins != want
                                        {
                                            if method_wins == want {
                                                cmds.push((
                                                    "joint.clear",
                                                    json!({ "part": row.a, "other": row.b }),
                                                ));
                                            } else if want {
                                                cmds.push((
                                                    "joint.set",
                                                    json!({ "part": row.a, "over": row.b }),
                                                ));
                                            } else {
                                                cmds.push((
                                                    "joint.set",
                                                    json!({ "part": row.b, "over": row.a }),
                                                ));
                                            }
                                        }
                                    }
                                });
                            }
                        }
                        if !joints.is_empty() {
                            ui.separator();
                        }
                        let oversize_delta = |reference: &str| {
                            project
                                .part_edits
                                .iter()
                                .find(|e| e.key == part.key)
                                .and_then(|e| e.oversize.iter().find(|o| o.reference == reference))
                                .map_or(0.0, |o| o.delta)
                        };
                        let oversize_row =
                            |ui: &mut egui::Ui,
                             label: String,
                             reference: String,
                             axis: Option<usize>,
                             cmds: &mut Cmds| {
                                let delta = oversize_delta(&reference);
                                let mut d = delta;
                                ui.horizontal(|ui| {
                                    crate::editors::field_label(ui, &label);
                                    let r = crate::expr::add(ui, &mut d, |d| {
                                        d.speed(0.1).range(-100.0..=100.0).suffix(" mm")
                                    });
                                    if (r.drag_stopped() || (r.changed() && !r.dragged()))
                                        && d != delta
                                    {
                                        let mut v = json!({
                                            "part": part.key, "reference": reference, "delta": d
                                        });
                                        if let Some(axis) = axis {
                                            v["axis"] = json!(["x", "y", "z"][axis]);
                                        }
                                        cmds.push(("oversize.set", v));
                                    }
                                });
                            };
                        if has_depth || !joints.is_empty() {
                            ui.label(egui::RichText::new(crate::i18n::t("Oversize")).strong());
                            if has_depth {
                                for (reference, key) in [
                                    (format!("{}:front", part.owner), "Toward front"),
                                    (format!("{}:back", part.owner), "Toward back"),
                                ] {
                                    oversize_row(
                                        ui,
                                        crate::i18n::t(key).to_string(),
                                        reference,
                                        None,
                                        &mut cmds,
                                    );
                                }
                            }
                            for row in &joints {
                                let role = short(&row.b);
                                if role == "front" || role == "back" {
                                    continue;
                                }
                                oversize_row(
                                    ui,
                                    format!("{} {}", crate::i18n::t("vs"), role_label(&row.b)),
                                    row.b.clone(),
                                    None,
                                    &mut cmds,
                                );
                            }
                        }
                        if is_front {
                            for (reference, axis) in
                                front_oversize_refs(Some(&project), parts, &part)
                            {
                                let role = short(&reference);
                                oversize_row(
                                    ui,
                                    format!("{} {}", crate::i18n::t("vs"), role_label(&role)),
                                    reference,
                                    Some(axis),
                                    &mut cmds,
                                );
                            }
                        }
                    });
            }
            let target = delete_cmds(&project, &part);
            ui.horizontal(|ui| {
                let hover = match &target {
                    Ok(_) => crate::i18n::t("The part goes; the parts it holds go with it"),
                    Err(e) => e.clone(),
                };
                if ui
                    .add_enabled(
                        target.is_ok(),
                        egui::Button::new(crate::i18n::t("Delete part")).shortcut_text("Del"),
                    )
                    .on_disabled_hover_text(hover.clone())
                    .on_hover_text(hover)
                    .clicked()
                {
                    delete_part = true;
                }
            });
            ui.separator();
        }
        let nested_panel = part.id != 0 && project.cabinets.iter().any(|c| c.id == part.owner);
        if let Some(fp) = project.panel(part.id) {
            let panel_title = format!(
                "{} · {}×{}×{} mm",
                crate::i18n::t("Panel"),
                num(p.size.0),
                num(p.size.1),
                num(p.thickness)
            );
            let free_refs = front_oversize_refs(Some(&project), parts, &part);
            let free_labels: Vec<(String, String)> = parts
                .iter()
                .map(|q| {
                    (
                        q.key.clone(),
                        format!("{} {}", q.panel.pos, q.panel.name)
                            .trim()
                            .to_string(),
                    )
                })
                .collect();
            let free_edit = project.part_edits.iter().find(|e| e.key == part.key);
            egui::CollapsingHeader::new(egui::RichText::new(panel_title).strong())
                .id_salt("prop_panel")
                .default_open(true)
                .show(ui, |ui| {
                    if !nested_panel {
                        self.fastener_panel(ui, &project, fp.id, &mut cmds);
                    }
                    let vars = vec![
                        (["L", bazis("alias.L")], p.size.0, "length"),
                        (["W", bazis("alias.W")], p.size.1, "width"),
                        (["T", bazis("alias.T")], p.thickness, "thickness"),
                    ];
                    let box_position = nested_panel
                        .then(|| project.cabinets.iter().find(|c| c.id == part.owner))
                        .flatten()
                        .map(|c| std::array::from_fn(|k| part.origin[k] - c.position[k]));
                    expr::with_vars(vars, || {
                        editors::panel_editor(
                            ui,
                            &project,
                            fp,
                            (p.size.0, p.size.1, p.thickness),
                            nested_panel,
                            box_position,
                            &mut cmds,
                        )
                    });
                });
            if ui
                .button(crate::i18n::t("Save as profile…"))
                .on_hover_text(crate::i18n::t(
                    "Capture this free panel's contour and thickness as a reusable extruded profile",
                ))
                .clicked()
            {
                self.profiles_ui.open_save(fp, &project);
            }
            ui.add_space(4.0);
            if !free_refs.is_empty() || free_edit.is_some_and(|e| !e.oversize.is_empty()) {
                let explicit = free_edit.is_some_and(|e| !e.oversize.is_empty());
                let title = if explicit {
                    format!(
                        "● {} · {}",
                        crate::i18n::t("Priority and oversize"),
                        crate::i18n::t("Modified")
                    )
                } else {
                    crate::i18n::t("Priority and oversize").to_string()
                };
                let mut seen: Vec<String> = Vec::new();
                egui::CollapsingHeader::new(egui::RichText::new(title).strong())
                    .id_salt(("prop_free_advanced", part.id))
                    .default_open((self.expand_props || self.shot_priority) && !self.collapse_part)
                    .show(ui, |ui| {
                        let oversize_delta = |reference: &str| {
                            project
                                .part_edits
                                .iter()
                                .find(|e| e.key == part.key)
                                .and_then(|e| e.oversize.iter().find(|o| o.reference == reference))
                                .map_or(0.0, |o| o.delta)
                        };
                        let label_of = |reference: &str| {
                            free_labels
                                .iter()
                                .find(|(k, _)| k == reference)
                                .map(|(_, name)| name.clone())
                                .unwrap_or_else(|| reference.to_string())
                        };
                        ui.label(egui::RichText::new(crate::i18n::t("Oversize")).strong());
                        let mut rows: Vec<(String, Option<usize>)> = free_refs
                            .iter()
                            .map(|(r, ax)| (r.clone(), Some(*ax)))
                            .collect();
                        if let Some(e) = free_edit {
                            for o in &e.oversize {
                                if !rows.iter().any(|(r, _)| r == &o.reference) {
                                    rows.push((o.reference.clone(), None));
                                }
                            }
                        }
                        for (reference, axis) in rows {
                            if !seen.contains(&reference) {
                                seen.push(reference.clone());
                            }
                            let delta = oversize_delta(&reference);
                            let mut d = delta;
                            ui.horizontal(|ui| {
                                crate::editors::field_label(
                                    ui,
                                    &format!("{} {}", crate::i18n::t("vs"), label_of(&reference)),
                                );
                                let r = crate::expr::add(ui, &mut d, |d| {
                                    d.speed(0.1).range(-100.0..=100.0).suffix(" mm")
                                });
                                if (r.drag_stopped() || (r.changed() && !r.dragged())) && d != delta
                                {
                                    let mut v = json!({
                                        "part": part.key, "reference": reference, "delta": d
                                    });
                                    if let Some(ax) = axis {
                                        v["axis"] = json!(["x", "y", "z"][ax]);
                                    }
                                    cmds.push(("oversize.set", v));
                                }
                            });
                        }
                        let _ = seen;
                    });
            }
            // Keep the edge choice ready for the contour tools even when the edge section is closed.
            {
                let names: Vec<String> = project.edges.iter().map(|e| e.name.clone()).collect();
                let library_edges = design::catalog::load_edges();
                let edge = &mut self.edging.0;
                if edge.as_ref().is_none_or(|e| {
                    !names.contains(e) && !library_edges.iter().any(|l| &l.name == e)
                }) {
                    *edge = names
                        .first()
                        .cloned()
                        .or_else(|| library_edges.first().map(|l| l.name.clone()));
                }
            }
            let banded: Vec<usize> = {
                let mut v: Vec<usize> = p.edges.iter().map(|e| e.segment).collect();
                v.sort_unstable();
                v.dedup();
                v
            };
            let edge_summary = if p.edges.is_empty() {
                crate::i18n::t("none")
            } else {
                format!(
                    "{} · {}",
                    panel::material_name(&p.edges[0].material),
                    crate::i18n::t(format!("{} sides", banded.len()))
                )
            };
            egui::CollapsingHeader::new(
                egui::RichText::new(format!(
                    "{} · {edge_summary}",
                    crate::i18n::t("Edge banding")
                ))
                .strong(),
            )
            .id_salt("prop_edge")
            .default_open(true)
            .show(ui, |ui| {
                let names: Vec<String> = project.edges.iter().map(|e| e.name.clone()).collect();
                let library_edges = design::catalog::load_edges();
                if names.is_empty() && library_edges.is_empty() {
                    ui.weak(crate::i18n::t("Add edge banding in the “Project” panel."));
                }
                let edge = &mut self.edging.0;
                let mut picked_edge = false;
                ui.horizontal(|ui| {
                    if let Some(pick) =
                        editors::choose_edge(ui, "edging_panel", edge.as_deref(), &project, false)
                    {
                        if pick.import
                            && let Some(name) = &pick.name
                        {
                            cmds.push(("edge.use", json!({ "name": name })));
                        }
                        *edge = pick.name;
                        picked_edge = true;
                    }
                });
                if let Some(next) = edge_sides_ui(ui, &p.edges, fp.segs.len()) {
                    let removed: Vec<usize> = banded
                        .iter()
                        .copied()
                        .filter(|s| !next.contains(s))
                        .collect();
                    if !removed.is_empty() {
                        cmds.push((
                            "panel.edge",
                            json!({ "id": fp.id, "segments": removed, "edge": null }),
                        ));
                    }
                    if !next.is_empty()
                        && let Some(name) =
                            edge_name_for_project(&project, edge.as_deref(), &mut cmds)
                    {
                        cmds.push((
                            "panel.edge",
                            json!({ "id": fp.id, "segments": next, "edge": name }),
                        ));
                    }
                } else if picked_edge
                    && !banded.is_empty()
                    && let Some(name) = edge_name_for_project(&project, edge.as_deref(), &mut cmds)
                {
                    cmds.push((
                        "panel.edge",
                        json!({ "id": fp.id, "segments": banded, "edge": name }),
                    ));
                }
                if banded.is_empty() && (!names.is_empty() || !library_edges.is_empty()) {
                    ui.weak(crate::i18n::t(
                        "Choose the banding and mark the edges that carry it",
                    ));
                }
            });
            let contour_summary = crate::i18n::t(match self.contour_tool.0 {
                ContourTool::Edge => "Edge banding",
                ContourTool::Round => "Fillet",
                ContourTool::Chamfer => "Chamfer",
                ContourTool::Hole => "Cut-out",
                ContourTool::Groove => "Groove",
            });
            egui::CollapsingHeader::new(
                egui::RichText::new(format!(
                    "{} · {contour_summary}",
                    crate::i18n::t("Contour")
                ))
                .strong(),
            )
            .id_salt("prop_contour")
            .default_open((self.expand_props || self.shot_contour) && !self.collapse_part)
            .show(ui, |ui| {
                let edge = &mut self.edging.0;
                let (tool, size) = &mut self.contour_tool;
                ui.horizontal(|ui| {
                    for (t, label) in [
                        (ContourTool::Edge, "Edge banding"),
                        (ContourTool::Round, "Fillet"),
                        (ContourTool::Chamfer, "Chamfer"),
                        (ContourTool::Hole, "Cut-out"),
                        (ContourTool::Groove, "Groove"),
                    ] {
                        ui.selectable_value(tool, t, crate::i18n::t(label));
                    }
                    if !matches!(*tool, ContourTool::Edge | ContourTool::Groove) {
                        let label = match tool {
                            ContourTool::Round => "R ",
                            ContourTool::Chamfer => "leg",
                            _ => "radius",
                        };
                        crate::expr::add(ui, size, |d| {
                            d.range(1.0..=2000.0)
                                .prefix(label)
                                .suffix(crate::i18n::t(" mm"))
                        });
                    }
                });
                if *tool == ContourTool::Groove {
                    let (width, depth, offset, front) = &mut self.groove;
                    ui.horizontal(|ui| {
                        crate::expr::add(ui, width, |d| {
                            d.range(1.0..=50.0)
                                .prefix(crate::i18n::t("width "))
                                .suffix(crate::i18n::t(" mm"))
                        });
                        crate::expr::add(ui, depth, |d| {
                            d.range(1.0..=50.0)
                                .prefix(crate::i18n::t("depth "))
                                .suffix(crate::i18n::t(" mm"))
                        });
                        crate::expr::add(ui, offset, |d| {
                            d.range(0.0..=2000.0)
                                .prefix(crate::i18n::t("from the edge "))
                                .suffix(crate::i18n::t(" mm"))
                        });
                        ui.checkbox(front, crate::i18n::t("front face"));
                    });
                }
                ui.weak(crate::i18n::t(match tool {
                    ContourTool::Groove => {
                        "Click a straight edge: the groove runs along it, the whole length."
                    }
                    ContourTool::Edge => "Click an edge to apply or remove the chosen banding.",
                    ContourTool::Round | ContourTool::Chamfer => {
                        "Click a vertex to fillet or chamfer the corner."
                    }
                    ContourTool::Hole => "Click inside the panel for a round cut-out centred there.",
                }));
                if fp.segs.len() == 4 {
                    ui.horizontal(|ui| {
                        ui.label(crate::i18n::t("Size:"));
                        let (mut a, mut b) = (p.size.0, p.size.1);
                        let ra = crate::expr::add(ui, &mut a, |d| {
                            d.range(1.0..=6000.0).suffix(crate::i18n::t(" mm"))
                        });
                        ui.label("×");
                        let rb = crate::expr::add(ui, &mut b, |d| {
                            d.range(1.0..=6000.0).suffix(crate::i18n::t(" mm"))
                        });
                        let done = |r: &egui::Response| {
                            r.drag_stopped() || (r.changed() && !r.dragged())
                        };
                        if (done(&ra) || done(&rb)) && (a, b) != p.size {
                            cmds.push((
                                "panel.resize",
                                json!({ "id": fp.id, "size": [a, b] }),
                            ));
                        }
                    });
                }
                let (tool, size) = self.contour_tool;
                if let Some(c) = editors::contour_view(ui, &fp.segs, &fp.edges, 260.0) {
                    match (tool, c.segment, c.vertex) {
                        (ContourTool::Edge, Some(i), _) => {
                            let same = fp.edges.iter().any(|e| {
                                e.segment == i
                                    && edge.as_deref().is_some_and(|n| {
                                        panel::material_name(&e.material) == n
                                    })
                            });
                            let edge = if same { None } else { edge.clone() };
                            cmds.push(("panel.edge", json!({ "id": fp.id, "segments": [i], "edge": edge })));
                        }
                        (ContourTool::Round, _, Some(v)) => cmds.push((
                            "panel.corner",
                            json!({ "id": fp.id, "at": v, "radius": size }),
                        )),
                        (ContourTool::Chamfer, _, Some(v)) => cmds.push((
                            "panel.corner",
                            json!({ "id": fp.id, "at": v, "chamfer": size }),
                        )),
                        (ContourTool::Hole, _, _) => cmds.push((
                            "panel.cutout",
                            json!({ "id": fp.id, "center": c.point, "radius": size }),
                        )),
                        (ContourTool::Groove, Some(i), _) => {
                            let (width, depth, offset, front) = self.groove;
                            cmds.push(("panel.groove", json!({ "id": fp.id, "segment": i, "width": width, "depth": depth, "offset": offset, "face": if front { "front" } else { "back" } })));
                        }
                        _ => {}
                    }
                }
                for (i, g) in fp.grooves.iter().enumerate() {
                    ui.horizontal(|ui| {
                        ui.label(format!(
                            "{} {}×{}",
                            g.name,
                            num(g.across[1] - g.across[0]),
                            num(g.z[1] - g.z[0])
                        ));
                        if ui.small_button(crate::i18n::t("delete")).clicked() {
                            cmds.push(("panel.groove_remove", json!({ "id": fp.id, "index": i })));
                        }
                    });
                }
            });
        }
        if let Some(c) = project.cabinets.iter().find(|c| c.id == part.owner) {
            let title = format!(
                "{} “{}” · {}×{}×{} mm",
                crate::i18n::t("Cabinet"),
                c.name,
                num(c.width),
                num(c.height),
                num(c.depth)
            );
            egui::CollapsingHeader::new(egui::RichText::new(title).strong())
                .id_salt("prop_cabinet")
                .default_open(part.id == 0)
                .show(ui, |ui| {
                    // Formulas in cabinet fields: W/2, H-100, D-T… (English letters; their Russian equivalents are aliases).
                    let t = project.material(&c.material).map_or(16.0, |m| m.thickness);
                    let vars = vec![
                        (["W", bazis("alias.W")], c.width, "width"),
                        (["H", bazis("alias.H")], c.height, "height"),
                        (["D", bazis("alias.D")], c.depth, "depth"),
                        (["P", bazis("alias.P")], c.plinth, "plinth"),
                        (["T", bazis("alias.T")], t, "material thickness"),
                    ];
                    // A door or drawer front selected in 3D opens its row in the front editor. A frame door
                    // returns its stiles and rails as separate parts; the centre resolves the whole leaf.
                    let front = matches!(part.kind, design::Kind::Door | design::Kind::Drawer)
                        .then(|| {
                            let at = [
                                part.origin[0] + part.size[0] / 2.0 - c.position[0],
                                part.origin[1] + part.size[1] / 2.0 - c.position[1],
                            ];
                            design::fronts::front_at(&project, c, at)
                                .ok()
                                .flatten()
                                .map(|f| f.index)
                        })
                        .flatten();
                    expr::with_vars(vars, || {
                        editors::cabinet_editor_at(ui, &project, c, front, &mut cmds)
                    });
                    if ui
                        .button(crate::i18n::t("Explode into panels"))
                        .on_hover_text(crate::i18n::t(
                            "Parts become separate panels of a block; cabinet parameters stop applying",
                        ))
                        .clicked()
                    {
                        cmds.push(("cabinet.explode", json!({ "id": c.id })));
                    }
                });
        } else if let Some(c) = project.corners.iter().find(|c| c.id == part.owner) {
            let title = format!(
                "{} “{}” · {}×{}×{} mm",
                crate::i18n::t("Corner unit"),
                c.name,
                num(c.width_x),
                num(c.height),
                num(c.width_z)
            );
            egui::CollapsingHeader::new(egui::RichText::new(title).strong())
                .id_salt("prop_corner")
                .default_open(true)
                .show(ui, |ui| {
                    let t = project.material(&c.material).map_or(16.0, |m| m.thickness);
                    let vars = vec![
                        (["W", bazis("alias.W")], c.width_x, "wing X"),
                        (["WZ", bazis("alias.WZ")], c.width_z, "wing Z"),
                        (["H", bazis("alias.H")], c.height, "height"),
                        (["D", bazis("alias.D")], c.depth, "depth"),
                        (["P", bazis("alias.P")], c.plinth, "plinth"),
                        (["T", bazis("alias.T")], t, "material thickness"),
                    ];
                    expr::with_vars(vars, || editors::corner_editor(ui, &project, c, &mut cmds));
                });
        } else if let Some(c) = project.countertops.iter().find(|c| c.id == part.owner) {
            let title = format!("{} “{}”", crate::i18n::t("Countertop"), c.name);
            egui::CollapsingHeader::new(egui::RichText::new(title).strong())
                .id_salt("prop_countertop")
                .default_open(true)
                .show(ui, |ui| {
                    editors::countertop_editor(ui, &project, c, &mut cmds);
                });
        }
        for (cmd, v) in cmds {
            self.exec(cmd, v);
        }
        if delete_part {
            self.delete_parts();
        }
    }

    /// Cabinet whose front rectangle holds the point (mm in the front view): what is added in an
    /// opening belongs to that cabinet.
    fn cabinet_at(&self, at: [f64; 2]) -> Option<u32> {
        let session = self.session.as_ref()?;
        session
            .project
            .cabinets
            .iter()
            .find(|c| {
                at[0] >= c.position[0]
                    && at[0] <= c.position[0] + c.width
                    && at[1] >= c.position[1]
                    && at[1] <= c.position[1] + c.height
            })
            .map(|c| c.id)
    }

    /// Exploded cabinet block whose parts surround the point: what is added in its opening
    /// belongs to that block, so it stays inside the unit's tree.
    fn block_at(&self, at: [f64; 2]) -> Option<u32> {
        let session = self.session.as_ref()?;
        let parts = self.parts.as_ref().ok()?;
        let owner = design::fill::unit_at(parts, at)?;
        session.project.objects.iter().find_map(|o| match o {
            design::Object::Block(b) if b.id == owner => Some(b.id),
            _ => None,
        })
    }

    /// The "into opening" mode panel: toggle, plane, material, gaps.
    /// Last point under the pointer in the front view while the "into opening" tool is active.
    fn fill_hover(&self) -> Option<[f64; 2]> {
        self.viewport
            .fill_hover
            .or_else(|| self.views.iter().find_map(|v| v.fill_hover))
    }

    /// Whether the "into opening" ghost is under the pointer this frame.
    fn fill_pointer_active(&self) -> bool {
        self.viewport.fill_pointer_active() || self.views.iter().any(|v| v.fill_pointer_active())
    }

    /// The "into opening" tool clicked at `at` (mm in the front view): a shelf, partition or front panel, a door or drawers.
    fn fill_at(&mut self, at: [f64; 2]) {
        let cabinet = self.cabinet_at(at);
        let block = if cabinet.is_none() {
            self.block_at(at)
        } else {
            None
        };
        let Some(t) = self.fill.clone() else { return };
        let (cmd, args) = match t.plane {
            // Sliding doors are a separate system in front of the opening, not a hinged leaf.
            "door" if t.door_system == DoorSystem::Sliding => (
                "sliding_door.add",
                json!({
                    "at": at, "material": t.material, "edge": t.edge, "n": 2, "tracks": 2, "overlap": 50
                }),
            ),
            "door" => (
                "door.add",
                json!({ "at": at, "material": t.material, "mount": t.door_mount.as_str(), "double": t.door_leaves.double(), "gap": t.gap, "edge": t.edge, "cabinet": cabinet, "block": block }),
            ),
            "drawers" => {
                // Height 0 — auto: the fronts share the opening height equally.
                let heights = vec![0.0; t.drawer_count.max(1) as usize];
                (
                    "drawers.add",
                    json!({ "at": at, "material": t.material, "mount": t.mount, "heights": heights, "cabinet": cabinet, "block": block }),
                )
            }
            plane => {
                let mut args = json!({
                    "material": t.material, "plane": plane, "at": at,
                    "gaps": t.gaps, "cabinet": cabinet, "block": block,
                    "count": if plane == "front" { 1 } else { t.count }
                });
                if plane == "front" {
                    args["coordinate"] = json!(t.value);
                    args["reference"] = json!(t.reference.as_str());
                    args["unit"] = json!(if t.percent { "percent" } else { "mm" });
                    if t.width > 0.0 || t.height > 0.0 {
                        args["size"] = json!([t.width.max(0.0), t.height.max(0.0)]);
                    }
                } else if matches!(plane, "horizontal" | "vertical") && t.exact && t.count == 1 {
                    args["coordinate"] = json!(t.value);
                    args["reference"] = json!(t.reference.as_str());
                    args["unit"] = json!(if t.percent { "percent" } else { "mm" });
                }
                ("panel.fill", args)
            }
        };
        let result = self.exec_ret(cmd, args);
        if let Some(t) = &mut self.fill {
            t.typed.clear();
        }
        // A successful placement ends the tool: its configuration panel closes and the
        // tool has to be chosen again from the toolbar to place another piece.
        if result.is_some() {
            self.fill = None;
            self.viewport.fill_hover = None;
            for v in &mut self.views {
                v.fill_hover = None;
            }
        }
        // Keep the inserted panels selected so their properties show at once.
        if cmd == "panel.fill"
            && let Some(result) = result
        {
            let mut ids: Vec<u32> = Vec::new();
            if let Some(list) = result.get("ids").and_then(Value::as_array) {
                ids.extend(list.iter().filter_map(Value::as_u64).map(|id| id as u32));
            } else if let Some(id) = result.get("id").and_then(Value::as_u64) {
                ids.push(id as u32);
            }
            let picked: Vec<Sel> = self.parts.as_ref().map_or_else(
                |_| Vec::new(),
                |parts| {
                    parts
                        .iter()
                        .enumerate()
                        .filter(|(_, p)| ids.contains(&p.id))
                        .map(|(i, _)| Sel::of(parts, i))
                        .collect()
                },
            );
            if !picked.is_empty() {
                self.selection = picked;
                self.furniture_sel = None;
            }
        }
    }

    /// The "Open doors and drawers" icon (O): they swing and slide out smoothly; what they hit turns red.
    fn open_toggle(&mut self, ui: &mut egui::Ui) {
        if icons::button(
            ui,
            icons::Icon::OpenFronts,
            26.0,
            "Open doors and drawers (O): see that nothing hits — parts that do turn red",
            self.open.0,
        )
        .clicked()
        {
            self.open.0 = !self.open.0;
        }
    }

    /// Opening animation and what each viewport shows (called once a frame).
    fn update_opening(&mut self, ctx: &egui::Context) {
        let (target, f) = &mut self.open;
        let goal = if *target { 1.0 } else { 0.0 };
        // Screenshots keep the share given with --open.
        if *f != goal && self.screenshot.is_none() {
            // Half a second from closed to open.
            let step = ctx.input(|i| i.stable_dt).min(0.1) * 2.0;
            *f = if goal > *f {
                (*f + step).min(1.0)
            } else {
                (*f - step).max(0.0)
            };
            ctx.request_repaint();
        }
        let f = *f;
        let opening = match &self.parts {
            Ok(parts) if f > 0.0 => {
                if self
                    .open_cache
                    .as_ref()
                    .is_none_or(|c| c.revision != self.revision)
                {
                    let hinge = cabinetcraft_core::i18n::bazis("library.hinge");
                    let hinges: Vec<[f64; 3]> = self
                        .session
                        .as_ref()
                        .map(|s| {
                            design::furniture(&s.project)
                                .into_iter()
                                .filter(|(fu, _)| fu.kind == hinge)
                                .map(|(_, fr)| fr.origin)
                                .collect()
                        })
                        .unwrap_or_default();
                    let motions = design::motion::motions(parts, &hinges);
                    let mut clash = vec![false; parts.len()];
                    for i in design::motion::clashes(parts, &motions) {
                        clash[i] = true;
                    }
                    self.open_cache = Some(viewport::Opening {
                        revision: self.revision,
                        motions: std::sync::Arc::new(motions),
                        f,
                        f_doors: None,
                        f_drawers: None,
                        clash: std::sync::Arc::new(clash),
                    });
                }
                self.open_cache.clone().map(|o| viewport::Opening {
                    f,
                    f_doors: None,
                    f_drawers: None,
                    ..o
                })
            }
            _ => None,
        };
        for v in std::iter::once(&mut self.viewport).chain(self.views.iter_mut()) {
            v.opening = opening.clone();
        }
    }

    /// The "Show doors and fronts" icon.
    fn doors_toggle(&mut self, ui: &mut egui::Ui) {
        if icons::button(
            ui,
            icons::Icon::Doors,
            26.0,
            "Doors and fronts: show or hide (hide to look inside)",
            self.show_doors,
        )
        .clicked()
        {
            self.show_doors = !self.show_doors;
            self.revision += 1;
        }
    }

    fn iso_view(&mut self, ui: &mut egui::Ui, frame: &eframe::Frame) {
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            ui.add_space(8.0);
            self.viewport.toolbar(ui);
            ui.separator();
            if icons::button(
                ui,
                icons::Icon::Quad,
                26.0,
                "4 views: front, left, top and axonometric",
                self.quad,
            )
            .clicked()
            {
                self.quad = !self.quad;
            }
            self.doors_toggle(ui);
            self.open_toggle(ui);
        });
        // Shared mode, furniture boxes and "Show all" for all views.
        let list = self
            .session
            .as_ref()
            .map(|s| design::furniture(&s.project))
            .unwrap_or_default();
        let boxes: Vec<viewport::FurnView> = list
            .into_iter()
            .map(|(f, frame)| {
                let loaded = if f.source.is_empty()
                    && f.kind == cabinetcraft_core::i18n::bazis("library.leg")
                {
                    self.leg_source(f.hi[1])
                } else {
                    self.furniture_source(&f.source)
                };
                viewport::FurnView {
                    id: f.id,
                    frame,
                    lo: f.lo,
                    hi: f.hi,
                    selected: self.furniture_sel == Some(f.id),
                    mesh: loaded.mesh,
                    model: loaded.model,
                    source: f.source.clone(),
                }
            })
            .collect();
        let refit = self.viewport.needs_fit();
        // Material textures: full name "Name\rArticle" → image and tile.
        let doc_dir = self
            .path
            .as_deref()
            .and_then(std::path::Path::parent)
            .map(std::path::Path::to_path_buf);
        let textures: Vec<(String, String, [f64; 2])> = self
            .session
            .as_ref()
            .map(|s| {
                s.project
                    .materials
                    .iter()
                    .filter_map(|m| {
                        let full = if m.article.is_empty() {
                            m.name.clone()
                        } else {
                            format!("{}\r{}", m.name, m.article)
                        };
                        let texture = cabinetcraft_core::assets::resolve_string(
                            m.texture.as_deref()?,
                            doc_dir.as_deref(),
                        );
                        Some((full, texture, m.texture_size.unwrap_or([1000.0, 1000.0])))
                    })
                    .collect()
            })
            .unwrap_or_default();
        self.viewport.textures = textures.clone();
        for v in &mut self.views {
            v.mode = self.viewport.mode;
            v.furniture = boxes.clone();
            v.textures = textures.clone();
            if refit {
                v.refit();
            }
        }
        self.viewport.furniture = boxes;
        let parts = match &self.parts {
            Ok(p) => p,
            Err(e) => {
                ui.colored_label(Color32::RED, e);
                return;
            }
        };
        let doors = self.show_doors;
        let selected = self.selected_all();
        // Parts hidden with the eye icon, by address in the list (the closure receives the part itself).
        let hidden: std::collections::HashSet<*const Part> = self
            .hidden_parts()
            .into_iter()
            .map(|i| &parts[i] as *const Part)
            .collect();
        let skip = |p: &Part| {
            hidden.contains(&(p as *const Part))
                || (!doors
                    && matches!(
                        p.kind,
                        design::Kind::Door | design::Kind::Drawer | design::Kind::Sliding
                    ))
        };
        let mut clicks = Vec::new();
        if self.quad {
            // As in Bazis: front | left, top | axonometric.
            let r = ui.available_rect_before_wrap();
            let (w, h) = (r.width() / 2.0, r.height() / 2.0);
            let cell = |i: usize, j: usize| {
                egui::Rect::from_min_size(
                    r.min + Vec2::new(i as f32 * w, j as f32 * h),
                    Vec2::new(w, h),
                )
                .shrink(1.0)
            };
            let cells: [Option<egui::Rect>; 4] = match self.quad_max {
                Some(k) => std::array::from_fn(|i| (i == k).then(|| r.shrink(1.0))),
                None => [cell(0, 0), cell(1, 0), cell(0, 1), cell(1, 1)].map(Some),
            };
            for (v, c) in self.views.iter_mut().zip(cells) {
                if let Some(c) = c {
                    clicks.push(
                        ui.scope_builder(egui::UiBuilder::new().max_rect(c), |ui| {
                            v.show(ui, frame, parts, self.revision, &selected, skip)
                        })
                        .inner,
                    );
                }
            }
            if let Some(c) = cells[3] {
                clicks.push(
                    ui.scope_builder(egui::UiBuilder::new().max_rect(c), |ui| {
                        self.viewport
                            .show(ui, frame, parts, self.revision, &selected, skip)
                    })
                    .inner,
                );
            }
            // Button in the view corner: maximize to the whole area / restore the four views.
            for (i, c) in cells.iter().enumerate() {
                let Some(c) = c else { continue };
                let b = egui::Rect::from_min_size(
                    c.right_top() + Vec2::new(-28.0, 4.0),
                    Vec2::splat(24.0),
                );
                let (text, tip) = if self.quad_max.is_some() {
                    ("🗗", "Back to four windows")
                } else {
                    ("🗖", "Maximize this window")
                };
                if ui
                    .put(b, egui::Button::new(text))
                    .on_hover_text(crate::i18n::t(tip))
                    .clicked()
                {
                    self.quad_max = if self.quad_max.is_some() {
                        None
                    } else {
                        Some(i)
                    };
                }
            }
            ui.allocate_rect(r, egui::Sense::hover());
        } else {
            clicks.push(
                self.viewport
                    .show(ui, frame, parts, self.revision, &selected, skip),
            );
        }
        let mut act = None;
        for (c, mut resp) in clicks {
            // The right click that turned the guide tool off doesn't open the menu as well.
            if matches!(c, viewport::Click::ToolCancel) {
                resp = None;
            }
            match c {
                viewport::Click::Part(i) => {
                    self.menu_point = None;
                    self.select(Some(i));
                }
                viewport::Click::Empty => {
                    self.menu_point = None;
                    self.select(None);
                }
                viewport::Click::Menu(hit, at) => {
                    self.menu_point = at;
                    self.menu_pick(hit);
                }
                viewport::Click::Point(p) => self.ruler_point(p, false),
                viewport::Click::DimPick(part, point) => self.dimension_pick(part, point),
                viewport::Click::Frame(found, add) => {
                    // Ctrl+Shift adds to the selection, Shift alone replaces it.
                    let Ok(parts) = &self.parts else { continue };
                    let new: Vec<Sel> = found.iter().map(|&i| Sel::of(parts, i)).collect();
                    if !add {
                        self.selection.clear();
                        self.furniture_sel = None;
                    }
                    for s in new {
                        if !self.selection.contains(&s) {
                            self.selection.push(s);
                        }
                    }
                }
                viewport::Click::Resize(lo, hi) => {
                    if let Some(id) = self
                        .parts
                        .as_ref()
                        .ok()
                        .and_then(|p| self.selected_all().first().map(|&i| p[i].id))
                    {
                        self.exec("panel.box", json!({ "id": id, "lo": lo, "hi": hi }));
                    }
                }
                viewport::Click::Move(d) => {
                    let ids = self.targets();
                    if !ids.is_empty() {
                        self.exec("object.move", json!({ "ids": ids, "d": d }));
                    }
                }
                viewport::Click::Furniture(id, right) => {
                    self.menu_point = None;
                    // A cabinet's leg carries the cabinet's id: the click selects the whole cabinet.
                    // Never as hardware: Delete would then remove the whole cabinet.
                    if self
                        .session
                        .as_ref()
                        .is_some_and(|s| s.project.cabinets.iter().any(|c| c.id == id))
                    {
                        if let Ok(parts) = &self.parts {
                            self.selection = (0..parts.len())
                                .filter(|&i| parts[i].owner == id)
                                .map(|i| Sel::of(parts, i))
                                .collect();
                        }
                        self.furniture_sel = None;
                    } else if !right || self.furniture_sel != Some(id) {
                        // Right-click on an unselected one selects it; left-click selects (with Ctrl, also just one).
                        self.selection.clear();
                        self.furniture_sel = Some(id);
                    }
                }
                c @ (viewport::Click::GuideAdd(..)
                | viewport::Click::GuideCatch(_)
                | viewport::Click::GuideAt(..)) => self.guide_click(c),
                viewport::Click::GuideSet(i, at) => {
                    self.exec("guide.set", json!({ "index": i, "at": at }))
                }
                viewport::Click::ToolCancel => {
                    self.menu_point = None;
                    (self.guiding, self.guide_drag, self.guide_place, self.fill) =
                        (None, None, None, None);
                    self.dimension = None;
                }
                viewport::Click::Fill(at) => self.fill_at(at),
                viewport::Click::None => {}
            }
            if let Some(r) = resp {
                r.context_menu(|ui| act = self.menu_items(ui).or(act));
            }
        }
        if let Some(a) = act {
            self.menu_apply(a);
        }
    }

    fn parts_table(&mut self, ui: &mut egui::Ui) {
        egui::ScrollArea::both().show(ui, |ui| {
            egui::Grid::new("parts")
                .striped(true)
                .num_columns(10)
                .show(ui, |ui| {
                    for h in [
                        "№",
                        "Item name",
                        "Material",
                        "Length",
                        "Width",
                        "Thickness",
                        "L1",
                        "L2",
                        "W1",
                        "W2",
                    ] {
                        ui.strong(h);
                    }
                    ui.end_row();
                    for (i, p) in self.job.panels.iter().enumerate() {
                        let (l, w) = p.cut_size();
                        ui.label(self.job.number(i));
                        ui.label(&p.name);
                        ui.label(panel::material_name(&p.material));
                        ui.label(num(l));
                        ui.label(num(w));
                        ui.label(num(p.thickness));
                        for sd in [Side::L1, Side::L2, Side::W1, Side::W2] {
                            let t = p
                                .edges
                                .iter()
                                .filter(|e| p.side(e) == sd)
                                .map(|e| e.thickness)
                                .fold(0.0, f64::max);
                            ui.label(if t > 0.0 { num(t) } else { String::new() });
                        }
                        ui.end_row();
                    }
                });
        });
    }

    fn cut_view(&mut self, ui: &mut egui::Ui) {
        // Opening the cut plan nests it; while the plan stays closed, or after editing the model
        // with the plan open, nothing is computed until “Optimise” is pressed.
        if !self.cut_open {
            self.cut_open = true;
            self.optimise();
        }
        let before = self.params;
        // In our own project, sheet, kerf and trim belong to each material; the general numbers are only needed
        // for a Bazis model whose materials have no sheet.
        if self.session.is_some() {
            ui.weak(crate::i18n::t(
                "Sheet, kerf and trim are set per material: “Project” panel → “Materials”.",
            ));
        } else {
            ui.horizontal(|ui| {
                crate::editors::field_label(ui, "Sheet for the Bazis model materials");
                crate::expr::add(ui, &mut self.params.sheet.0, |d| d.range(500.0..=6000.0));
                ui.label("×");
                crate::expr::add(ui, &mut self.params.sheet.1, |d| d.range(500.0..=6000.0));
                crate::editors::field_label(ui, "Kerf");
                crate::expr::add(ui, &mut self.params.kerf, |d| {
                    d.range(0.0..=10.0).speed(0.1)
                });
                crate::editors::field_label(ui, "Sheet trim");
                crate::expr::add(ui, &mut self.params.trim, |d| d.range(0.0..=50.0));
            });
        }
        if self.params != before {
            self.refresh();
        }
        ui.horizontal(|ui| {
            if ui.button(crate::i18n::t("Optimise")).clicked() {
                self.optimise();
            }
            ui.weak(crate::i18n::t(if self.cuts_stale {
                "The model changed: press “Optimise” to nest again."
            } else {
                "Maps from the optimizer."
            }));
        });
        let sheets: Vec<(usize, usize)> = self
            .cuts
            .iter()
            .enumerate()
            .flat_map(|(m, c)| (0..c.layout.sheets.len()).map(move |k| (m, k)))
            .collect();
        if sheets.is_empty() {
            ui.label(crate::i18n::t("No parts to cut."));
            return;
        }
        self.card = self.card.min(sheets.len() - 1);
        ui.horizontal_wrapped(|ui| {
            for (i, &(m, k)) in sheets.iter().enumerate() {
                let c = &self.cuts[m];
                let label = format!("{} — {}", panel::material_name(&c.material), k + 1);
                ui.selectable_value(&mut self.card, i, crate::i18n::t(label));
            }
        });
        for c in &self.cuts {
            for &id in &c.layout.too_big {
                ui.colored_label(
                    Color32::RED,
                    crate::i18n::t(format!(
                        "Does not fit the sheet: No. {} “{}”",
                        self.job.number(id),
                        self.job.panels[id].name
                    )),
                );
            }
        }
        let (m, k) = sheets[self.card];
        let cut = &self.cuts[m];
        let sheet = &cut.layout.sheets[k];
        ui.label(crate::i18n::t(format!(
            "Parts on sheet: {}, usage {:.1}%",
            sheet.parts.len(),
            sheet.usage(&cut.params) * 100.0
        )));
        let (resp, painter) = ui.allocate_painter(ui.available_size(), egui::Sense::hover());
        let (sw, sh) = cut.params.sheet;
        let area = resp.rect.shrink(20.0);
        let kx = ((area.width() as f64) / sw).min((area.height() as f64) / sh) as f32;
        let to = |x: f64, y: f64| area.left_top() + Vec2::new(x as f32 * kx, y as f32 * kx);
        painter.rect(
            Rect::from_min_size(to(0.0, 0.0), Vec2::new(sw as f32 * kx, sh as f32 * kx)),
            0.0,
            Color32::from_rgb(250, 225, 225),
            Stroke::new(1.0, Color32::BLACK),
            StrokeKind::Inside,
        );
        for f in &sheet.free {
            if f.w.min(f.h) >= 200.0 && f.w.max(f.h) >= 300.0 {
                let r =
                    Rect::from_min_size(to(f.x, f.y), Vec2::new(f.w as f32 * kx, f.h as f32 * kx));
                painter.rect(
                    r,
                    0.0,
                    Color32::from_rgb(215, 220, 250),
                    Stroke::new(0.5, Color32::GRAY),
                    StrokeKind::Inside,
                );
                painter.text(
                    r.center(),
                    egui::Align2::CENTER_CENTER,
                    crate::i18n::t(format!("Offcut {:.0}×{:.0}", f.w, f.h)),
                    egui::FontId::proportional(11.0),
                    Color32::from_rgb(40, 40, 140),
                );
            }
        }
        for d in &sheet.parts {
            let r = Rect::from_min_size(to(d.x, d.y), Vec2::new(d.w as f32 * kx, d.h as f32 * kx));
            painter.rect(
                r,
                0.0,
                Color32::WHITE,
                Stroke::new(1.0, Color32::from_rgb(220, 0, 0)),
                StrokeKind::Inside,
            );
            let l = job::label(&self.job, d.id);
            let text = format!("{} {}\n{:.0}×{:.0}", l.num, l.name, l.size.0, l.size.1);
            let size = (r.height().min(r.width()) / 4.0).clamp(8.0, 14.0);
            // A long name must not spill onto neighbouring parts.
            painter.with_clip_rect(r).text(
                r.center(),
                egui::Align2::CENTER_CENTER,
                text,
                egui::FontId::proportional(size),
                Color32::BLACK,
            );
        }
        // Guillotine cuts in cutting order: a dashed black saw line with its number at the start.
        for c in &sheet.cuts {
            let (p1, p2) = (to(c.x1, c.y1), to(c.x2, c.y2));
            painter.add(egui::Shape::dashed_line(
                &[p1, p2],
                Stroke::new(1.4, Color32::BLACK),
                5.0,
                3.0,
            ));
            if (p2 - p1).length() < 14.0 {
                continue;
            }
            // The number sits in a small circle at the centre of the cut.
            let at = p1 + (p2 - p1) * 0.5;
            painter.circle_filled(at, 6.0, Color32::WHITE);
            painter.circle_stroke(at, 6.0, Stroke::new(1.0, Color32::from_rgb(231, 76, 60)));
            painter.text(
                at,
                egui::Align2::CENTER_CENTER,
                c.order.to_string(),
                egui::FontId::proportional(9.0),
                Color32::from_rgb(200, 40, 30),
            );
        }
    }

    /// "Manufacturing methods": the global library of construction rules, edited here and copied into projects
    /// when a cabinet uses one.
    fn methods_window(&mut self, ctx: &egui::Context) {
        use crate::i18n::t;
        if !self.methods {
            return;
        }
        let mut open = true;
        let mut save = false;
        egui::Window::new(t("Manufacturing methods")).open(&mut open).default_width(560.0).show(ctx, |ui| {
            ui.weak(t("The library is global to this machine; every project keeps a copy of the methods it uses."));
            let names: Vec<String> = self.method_list.iter().map(|m| m.name.clone()).collect();
            let mut chosen = self.method_default.clone();
            ui.horizontal(|ui| {
                ui.label(t("Default for new cabinets")).on_hover_text(t(
                    "Method new cabinets and corner units use when no other is chosen",
                ));
                egui::ComboBox::from_id_salt("method_default")
                    .width(220.0)
                    .selected_text(chosen.as_deref().unwrap_or("—"))
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut chosen, None, "—");
                        for name in &names {
                            ui.selectable_value(&mut chosen, Some(name.clone()), name);
                        }
                    });
            });
            if chosen != self.method_default {
                self.method_default = chosen;
            }
            ui.separator();
            let mut remove = None;
            for i in 0..self.method_list.len() {
                let old_name = self.method_list[i].name.clone();
                let m = &mut self.method_list[i];
                egui::CollapsingHeader::new(if m.name.is_empty() { t("(no name)") } else { m.name.clone() }).id_salt(("method", i)).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        let label = ui.label(t("Name"));
                        ui.add(egui::TextEdit::singleline(&mut m.name).desired_width(220.0))
                            .labelled_by(label.id);
                    });
                    ui.horizontal(|ui| {
                        ui.label(t("Panel priority"));
                        for (p, label) in [(design::Priority::Sides, "sides"), (design::Priority::TopBottom, "top and bottom")] {
                            ui.selectable_value(&mut m.priority, p, t(label));
                        }
                    });
                    ui.horizontal(|ui| {
                        ui.label(t("Doors"));
                        for (mount, label) in [(design::Mount::Overlay, "overlay"), (design::Mount::Half, "half overlay"), (design::Mount::Inset, "inset")] {
                            ui.selectable_value(&mut m.doors.mount, mount, t(label));
                        }
                    });
                    ui.horizontal(|ui| {
                        ui.label(t("Door extra, mm"));
                        for (label, v) in [("below", &mut m.doors.bottom), ("above", &mut m.doors.top), ("sides", &mut m.doors.side)] {
                            let name = crate::editors::field_label(ui, label);
                            crate::expr::add(ui, v, |d| d.range(0.0..=100.0).speed(0.5))
                                .labelled_by(name.id);
                        }
                    });
                    ui.horizontal(|ui| {
                        ui.label(t("Drawer box, mm"));
                        for (label, v, min, max) in [("top", &mut m.drawers.top, 0.0, 200.0), ("side", &mut m.drawers.side, 0.0, 100.0), ("bottom", &mut m.drawers.bottom, 0.0, 100.0)] {
                            let name = crate::editors::field_label(ui, label);
                            crate::expr::add(ui, v, |d| d.range(min..=max).speed(0.5))
                                .labelled_by(name.id);
                        }
                    });
                    ui.horizontal(|ui| {
                        ui.label(t("Drawer depth")).on_hover_text(t(
                            "0 — automatic: inner depth of the cabinet minus 10 mm, rounded down to 50 mm",
                        ));
                        crate::expr::add(ui, &mut m.drawers.depth, |d| {
                            d.range(0.0..=3000.0).speed(1.0).suffix(" mm")
                        });
                    });
                    ui.horizontal(|ui| {
                        ui.label(t("Drawer bottom"));
                        let mut placement = m.drawers.bottom_placement;
                        egui::ComboBox::from_id_salt(("method_drawer_bottom", i))
                            .selected_text(t(crate::editors::drawer_bottom_label(placement)))
                            .show_ui(ui, |ui| {
                                for p in design::DrawerBottom::ALL {
                                    ui.selectable_value(
                                        &mut placement,
                                        p,
                                        t(crate::editors::drawer_bottom_label(p)),
                                    );
                                }
                            });
                        m.drawers.bottom_placement = placement;
                    });
                    let mut on = m.gola.is_some();
                    if ui.checkbox(&mut on, t("Gola profile")).changed() {
                        m.gola = on.then(design::Gola::default);
                    }
                    if let Some(g) = &mut m.gola {
                        ui.horizontal(|ui| {
                            for (label, v) in [("strip", &mut g.strip), ("lip", &mut g.lip), ("setback", &mut g.setback), ("gap", &mut g.gap)] {
                                let name = crate::editors::field_label(ui, label);
                                crate::expr::add(ui, v, |d| d.range(0.0..=200.0).speed(0.5))
                                    .labelled_by(name.id);
                            }
                        });
                    }
                    ui.horizontal(|ui| {
                        ui.checkbox(&mut m.carcass.top, t("Top panel"));
                        ui.checkbox(&mut m.carcass.back, t("Back panel"));
                        let name = crate::editors::field_label(ui, "Rear rail, mm");
                        crate::expr::add(ui, &mut m.carcass.rear_rail, |d| {
                            d.range(0.0..=300.0).speed(1.0)
                        })
                        .labelled_by(name.id);
                    });
                    if ui.button(t("Delete method")).clicked() {
                        remove = Some(i);
                    }
                });
                let new_name = self.method_list[i].name.clone();
                if new_name != old_name
                    && self.method_default.as_deref() == Some(old_name.as_str())
                {
                    self.method_default = Some(new_name);
                }
            }
            if let Some(i) = remove {
                let gone = self.method_list.remove(i);
                if self.method_default.as_deref() == Some(gone.name.as_str()) {
                    self.method_default = None;
                }
            }
            ui.separator();
            ui.horizontal(|ui| {
                if ui.button(t("New method")).clicked() {
                    let mut n = 1;
                    let name = loop {
                        let name = format!("{} {n}", t("Method"));
                        if !self.method_list.iter().any(|m| m.name == name) {
                            break name;
                        }
                        n += 1;
                    };
                    self.method_list.push(design::Method { name, ..Default::default() });
                }
                save = ui.button(t("Save library")).clicked();
            });
        });
        if save {
            let before = design::methods::load();
            let default = self
                .method_default
                .clone()
                .filter(|n| self.method_list.iter().any(|m| &m.name == n));
            self.method_default = default.clone();
            match design::methods::save_with_default(&self.method_list, default.as_deref()) {
                Ok(()) => {
                    self.status = t("Methods saved");
                    if self.aux_tab.is_none()
                        && let Some(s) = &self.session
                    {
                        let updates = method_updates(&before, &self.method_list, &s.project);
                        if !updates.is_empty() {
                            self.method_update = Some(updates);
                        }
                    }
                }
                Err(e) => self.status = e,
            }
        }
        self.methods = open;
    }

    /// Asks whether to refresh the open document's copy of the methods changed in the library.
    fn method_update_window(&mut self, ctx: &egui::Context) {
        use crate::i18n::t;
        let Some(updates) = self.method_update.clone() else {
            return;
        };
        let mut choice: Option<bool> = None;
        egui::Window::new(t("Method changed in the library"))
            .id(egui::Id::new("method_update_window"))
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .show(ctx, |ui| {
                ui.label(t(
                    "These methods changed and are applied to furniture in this project:",
                ));
                for u in &updates {
                    ui.horizontal_wrapped(|ui| {
                        ui.strong(&u.method);
                        ui.label(format!("— {}", u.furniture.join(", ")));
                    });
                }
                ui.add_space(4.0);
                ui.label(t("Update the furniture to the new rules?"));
                ui.horizontal(|ui| {
                    if ui.button(t("Update furniture")).clicked() {
                        choice = Some(true);
                    }
                    if ui.button(t("Keep current")).clicked() {
                        choice = Some(false);
                    }
                });
            });
        match choice {
            Some(true) => {
                self.method_update = None;
                for update in updates {
                    self.exec("method.apply", json!({ "name": update.method }));
                }
            }
            Some(false) => self.method_update = None,
            None => {}
        }
    }

    /// Any open document (part, project, drawing or render) has unsaved changes.
    fn has_unsaved(&self) -> bool {
        self.dirty
            || self
                .docs
                .iter()
                .enumerate()
                .any(|(index, doc)| index != self.active && doc.dirty)
            || [AuxKind::Project, AuxKind::Drawing, AuxKind::Render]
                .into_iter()
                .any(|kind| self.aux_dirty(kind))
    }

    /// `--screenshot file.png`: after a few frames save the window and exit.
    fn take_screenshot(&mut self, ctx: &egui::Context) {
        let Some(path) = self.screenshot.clone() else {
            return;
        };
        self.frames += 1;
        if self.frames == self.shot_frames {
            ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(Default::default()));
        }
        let image = ctx.input(|i| {
            i.events.iter().find_map(|e| match e {
                egui::Event::Screenshot { image, .. } => Some(image.clone()),
                _ => None,
            })
        });
        if let Some(img) = image {
            if let Err(e) = save_png(&path, &img) {
                eprintln!("screenshot: {e}");
            }
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
        ctx.request_repaint();
    }
}

/// Updates the part library row of a saved file, when it lives under one of the roots.
fn index_file(path: &std::path::Path) -> Result<(), String> {
    if !partlib::under_root(path, &partlib::roots()) {
        return Ok(());
    }
    let index = partlib::Index::open()?;
    index.index_file(path)?;
    Ok(())
}

fn save_png(path: &std::path::Path, img: &egui::ColorImage) -> Result<(), String> {
    let file = std::fs::File::create(path).map_err(|e| e.to_string())?;
    let mut enc = png::Encoder::new(
        std::io::BufWriter::new(file),
        img.size[0] as u32,
        img.size[1] as u32,
    );
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    let mut w = enc.write_header().map_err(|e| e.to_string())?;
    let data: Vec<u8> = img.pixels.iter().flat_map(|c| c.to_array()).collect();
    w.write_image_data(&data).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::fill_type_char;

    #[test]
    fn fill_typing_accepts_digits_and_one_separator() {
        let mut typed = String::new();
        assert!(fill_type_char(&mut typed, '2'));
        assert!(fill_type_char(&mut typed, '5'));
        assert!(fill_type_char(&mut typed, ','));
        assert!(fill_type_char(&mut typed, '5'));
        assert!(!fill_type_char(&mut typed, '.'));
        assert!(!fill_type_char(&mut typed, 'a'));
        assert_eq!(typed, "25,5");
        let mut minus = String::new();
        assert!(fill_type_char(&mut minus, '-'));
        assert!(!fill_type_char(&mut minus, '-'));
    }

    use super::{
        DoorLeaves, DoorMount, DoorSystem, Project, Session, delete_cmds, design, free_name,
        front_oversize_refs, json, method_updates, render_options, render_path,
    };
    use crate::settings::{RenderSettings, RenderView};

    #[test]
    fn render_outputs_use_view_suffixes() {
        let project = std::path::Path::new("/tmp/kitchen.cabprt");
        assert_eq!(
            render_path(project, ""),
            project.with_file_name("kitchen.png")
        );
        assert_eq!(
            render_path(project, "-front"),
            project.with_file_name("kitchen-front.png")
        );
        assert_eq!(
            render_path(project, "-detail"),
            project.with_file_name("kitchen-detail.png")
        );
    }

    #[test]
    fn render_options_follow_the_dialog() {
        let s = RenderSettings {
            shadows: false,
            ceiling: false,
            custom_angle: true,
            yaw: 12.0,
            pitch: 8.0,
            ..Default::default()
        };
        let orbit = render_options(&s, RenderView::ThreeQuarter);
        assert!(!orbit.shadows);
        assert!(!orbit.ceiling);
        assert_eq!(orbit.view, Some((12.0, 8.0)));
        assert!(!orbit.front && !orbit.detail);
        let front = render_options(&s, RenderView::Front);
        assert!(front.front);
        assert_eq!(front.view, None, "the front view is straight on");
    }

    /// The "Version history" window draws with no document open (and points at Save first).
    #[test]
    fn version_history_window_opens() {
        use eframe::egui;
        let ctx = egui::Context::default();
        let mut app = crate::App {
            versions_win: true,
            ..crate::App::default()
        };
        let mut frame = eframe::Frame::_new_kittest();
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1400.0, 900.0),
            )),
            ..Default::default()
        };
        let mut out = ctx.run_ui(input, |ui| eframe::App::ui(&mut app, ui, &mut frame));
        out.textures_delta.clear();
        assert!(app.versions_win);
    }
    /// Autosave keeps a version of a dirty part without saving it or clearing the unsaved marker.
    #[test]
    fn autosave_writes_a_version_without_saving_the_document() {
        use std::time::{Duration, Instant, SystemTime};
        let dir =
            std::env::temp_dir().join(format!("cabinetcraft-autosave-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let live = dir.join("kitchen.cabprt");
        std::fs::write(
            &live,
            cabinetcraft_core::design::Project::new("Kitchen").save(),
        )
        .unwrap();
        let mut app = crate::App::default();
        app.open(live.clone());
        app.exec("project.rename", serde_json::json!({ "name": "Renamed" }));
        assert!(app.dirty);
        let before = std::fs::read_to_string(&live).unwrap();
        app.versions = crate::versions::Store::with_root(Some(dir.join("versions")));
        let snapshot = app
            .autosave_at(Instant::now(), SystemTime::now())
            .unwrap()
            .expect("a version is written");
        assert!(snapshot.exists());
        assert!(app.dirty, "autosave leaves the document dirty");
        assert_eq!(
            std::fs::read_to_string(&live).unwrap(),
            before,
            "the live file is not touched"
        );
        assert!(
            std::fs::read_to_string(&snapshot)
                .unwrap()
                .contains("Renamed")
        );
        // Unchanged text is not written again, even when the interval has passed.
        let later = Instant::now() + Duration::from_secs(121);
        assert!(
            app.autosave_at(later, SystemTime::now()).unwrap().is_none(),
            "the same text is not versioned twice"
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// An unsaved document has no file to key a history on, so autosave leaves it alone.
    #[test]
    fn autosave_skips_unsaved_documents() {
        use std::time::{Instant, SystemTime};
        let dir = std::env::temp_dir().join(format!(
            "cabinetcraft-autosave-unsaved-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mut app = crate::App::default();
        app.exec("project.rename", serde_json::json!({ "name": "Draft" }));
        assert!(app.dirty);
        app.versions = crate::versions::Store::with_root(Some(dir.join("versions")));
        assert!(
            app.snapshot_target().is_none(),
            "no file, nothing to version"
        );
        assert_eq!(app.autosave_at(Instant::now(), SystemTime::now()), Ok(None));
        assert!(
            !dir.join("versions").exists(),
            "no folder is made for an unsaved document"
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }
    /// The drawing workspace is hidden: a .cabdraw path never opens a document tab.
    #[test]
    fn opening_a_drawing_file_is_blocked() {
        let dir = std::env::temp_dir().join(format!(
            "cabinetcraft-drawing-blocked-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("sheet.cabdraw");
        std::fs::write(&path, "{}").unwrap();
        let mut app = crate::App::default();
        app.open(path);
        assert!(app.drawing_doc.is_none());
        assert!(app.aux_tab.is_none());
        assert!(app.error.is_some());
        std::fs::remove_dir_all(&dir).unwrap();
    }
    #[test]
    fn free_name_skips_taken() {
        assert_eq!(free_name("MDF 16", &["Chipboard 16"]), "MDF 16");
        assert_eq!(
            free_name("Chipboard 16", &["Chipboard 16"]),
            "Chipboard 16 (2)"
        );
        assert_eq!(
            free_name("Chipboard 16 (2)", &["Chipboard 16", "Chipboard 16 (2)"]),
            "Chipboard 16 (3)"
        );
        assert_eq!(
            free_name(" Chipboard 16 ", &["Chipboard 16", "Chipboard 16 (2)"]),
            "Chipboard 16 (3)"
        );
        // A number left from another project goes away where the plain name is free.
        assert_eq!(free_name("Chipboard 16 (2)", &[]), "Chipboard 16");
    }

    fn wardrobe_project() -> Project {
        let mut s = Session::new(Project::new("Wardrobe"));
        s.execute(
            "material.add",
            &json!({ "name": "Chipboard White 16", "article": "W980", "thickness": 16 }),
        )
        .unwrap();
        s.execute(
            "edge.add",
            &json!({ "name": "PVC 0.4 white", "thickness": 0.4, "width": 19 }),
        )
        .unwrap();
        let id = s
            .execute("cabinet.add", &json!({ "width": 800, "height": 2000, "depth": 600, "material": "Chipboard White 16",
                "edge": "PVC 0.4 white", "plinth": 80, "doors": 2 }))
            .unwrap()["id"]
            .as_u64()
            .unwrap();
        s.execute("partition.add", &json!({ "cabinet": id, "x": 392 }))
            .unwrap();
        s.execute(
            "shelf.add",
            &json!({ "cabinet": id, "height": 400, "section": 0 }),
        )
        .unwrap();
        s.project
    }

    #[test]
    fn front_oversize_refs_offer_sides_and_boards() {
        let project = wardrobe_project();
        let parts = design::build(&project).unwrap();
        let door = parts
            .iter()
            .find(|p| p.key.ends_with(":door:0"))
            .expect("a door leaf");
        let refs = front_oversize_refs(Some(&project), &parts, door);
        assert!(
            refs.iter()
                .any(|(k, a)| k.ends_with(":left-side") && *a == 0)
        );
        assert!(
            refs.iter()
                .any(|(k, a)| k.ends_with(":right-side") && *a == 0)
        );
        assert!(refs.iter().any(|(k, a)| k.ends_with(":top") && *a == 1));
        assert!(
            refs.iter()
                .any(|(k, a)| *a == 1 && (k.ends_with(":bottom") || k.contains(":shelf:")))
        );
    }

    #[test]
    fn free_block_front_offers_neighbor_front_and_free_shelf() {
        let mut s = Session::new(Project::new("Free block"));
        s.execute(
            "material.add",
            &json!({"name": "Board 15", "thickness": 15}),
        )
        .unwrap();
        let below = s
            .execute(
                "panel.add",
                &json!({"material": "Board 15", "plane": "front", "size": [600, 200],
                    "position": [0, 0, 0], "kind": "drawer", "name": "Lower drawer"}),
            )
            .unwrap()["id"]
            .as_u64()
            .unwrap() as u32;
        let top = s
            .execute(
                "panel.add",
                &json!({"material": "Board 15", "plane": "front", "size": [600, 200],
                    "position": [0, 300, 0], "kind": "drawer", "name": "Top drawer"}),
            )
            .unwrap()["id"]
            .as_u64()
            .unwrap() as u32;
        let shelf = s
            .execute(
                "panel.add",
                &json!({"material": "Board 15", "plane": "horizontal", "size": [600, 70],
                    "position": [0, 550, -70], "name": "Shelf"}),
            )
            .unwrap()["id"]
            .as_u64()
            .unwrap() as u32;
        let block = s
            .execute(
                "block.create",
                &json!({"ids": [below, top, shelf], "name": "Unit"}),
            )
            .unwrap()["id"]
            .as_u64()
            .unwrap() as u32;
        let parts = design::build(&s.project).unwrap();
        let part = parts
            .iter()
            .find(|p| p.id == top)
            .expect("the top drawer front");
        let refs = front_oversize_refs(Some(&s.project), &parts, part);
        assert!(
            refs.contains(&(format!("tree:{below}"), 1)),
            "neighboring drawer front is offered: {refs:?}"
        );
        assert!(
            refs.contains(&(format!("tree:{shelf}"), 1)),
            "free horizontal shelf is offered: {refs:?}"
        );
        assert!(
            parts
                .iter()
                .filter(|p| p.owner == block)
                .all(|p| p.id == 0 || p.kind != design::Kind::Back),
            "the block owns the free panels"
        );
    }

    #[test]
    fn free_drawer_bottom_in_the_same_nested_block_is_not_a_shelf_reference() {
        let mut s = Session::new(Project::new("Nested block"));
        s.execute(
            "material.add",
            &json!({"name": "Board 15", "thickness": 15}),
        )
        .unwrap();
        let add = |s: &mut Session,
                   plane: &str,
                   size: [f64; 2],
                   pos: [f64; 3],
                   extra: serde_json::Value| {
            let mut args = json!({"material": "Board 15", "plane": plane, "size": size,
                "position": pos});
            if let (Some(obj), Some(extra)) = (args.as_object_mut(), extra.as_object()) {
                obj.extend(extra.clone());
            }
            s.execute("panel.add", &args).unwrap()["id"]
                .as_u64()
                .unwrap() as u32
        };
        let below = add(
            &mut s,
            "front",
            [600.0, 200.0],
            [0.0, 0.0, 0.0],
            json!({"kind": "drawer", "name": "Lower drawer"}),
        );
        let top = add(
            &mut s,
            "front",
            [600.0, 200.0],
            [0.0, 300.0, 0.0],
            json!({"kind": "drawer", "name": "Top drawer"}),
        );
        let bottom = add(
            &mut s,
            "horizontal",
            [560.0, 400.0],
            [20.0, 320.0, -400.0],
            json!({"name": "Drawer bottom"}),
        );
        let shelf = add(
            &mut s,
            "horizontal",
            [600.0, 70.0],
            [0.0, 550.0, -70.0],
            json!({"name": "Shelf"}),
        );
        let drawer = s
            .execute(
                "block.create",
                &json!({"ids": [top, bottom], "name": "Drawer"}),
            )
            .unwrap()["id"]
            .as_u64()
            .unwrap() as u32;
        s.execute(
            "block.create",
            &json!({"ids": [below, drawer, shelf], "name": "Unit"}),
        )
        .unwrap();
        let parts = design::build(&s.project).unwrap();
        let part = parts.iter().find(|p| p.id == top).unwrap();
        let refs = front_oversize_refs(Some(&s.project), &parts, part);
        assert!(
            refs.contains(&(format!("tree:{shelf}"), 1)),
            "the structural shelf is offered: {refs:?}"
        );
        assert!(
            refs.contains(&(format!("tree:{below}"), 1)),
            "the neighboring drawer front is offered: {refs:?}"
        );
        assert!(
            !refs.iter().any(|(k, _)| k == &format!("tree:{bottom}")),
            "the drawer bottom from the same nested block is ignored: {refs:?}"
        );
    }

    #[test]
    fn deleting_a_template_part_removes_only_that_part() {
        let project = wardrobe_project();
        let parts = design::build(&project).unwrap();
        let id = project.cabinets[0].id;
        let shelf = parts
            .iter()
            .find(|p| p.key.starts_with(&format!("{id}:shelf:")))
            .unwrap();
        let cmds = delete_cmds(&project, shelf).unwrap();
        assert_eq!(cmds[0].0, "shelf.remove");
        assert_eq!(cmds[0].1["cabinet"], json!(id));
        assert_eq!(cmds[0].1["index"], json!(0));
        let partition = parts
            .iter()
            .find(|p| p.key.starts_with(&format!("{id}:partition:")))
            .unwrap();
        let cmds = delete_cmds(&project, partition).unwrap();
        assert_eq!(cmds[0].0, "partition.remove");
        assert_eq!(cmds[0].1["index"], json!(0));
        let door = parts
            .iter()
            .find(|p| p.key == format!("{id}:door:0"))
            .unwrap();
        let cmds = delete_cmds(&project, door).unwrap();
        assert_eq!(cmds[0].0, "cabinet.set");
        assert_eq!(
            cmds[0].1["doors"],
            json!(1),
            "one door goes, the cabinet stays"
        );
    }

    #[test]
    fn deleting_the_back_panel_clears_it_and_keeps_the_other_parts() {
        let mut s = Session::new(wardrobe_project());
        let cid = s.project.cabinets[0].id;
        s.execute("material.add", &json!({ "name": "HDF 3", "thickness": 3 }))
            .unwrap();
        s.execute(
            "cabinet.set",
            &json!({ "id": cid, "back": "HDF 3", "back_groove": {"offset": 10.0, "depth": 8.0} }),
        )
        .unwrap();
        let project = s.project;
        let parts = design::build(&project).unwrap();
        let id = project.cabinets[0].id;
        let back = parts
            .iter()
            .find(|p| p.key == format!("{id}:back"))
            .expect("the wardrobe has a back panel");
        let cmds = delete_cmds(&project, back).unwrap();
        assert_eq!(cmds[0].0, "cabinet.set");
        assert_eq!(cmds[0].1["back"], json!(null));
        let shelves = parts
            .iter()
            .filter(|p| p.key.starts_with(&format!("{id}:shelf:")))
            .count();
        let partitions = parts
            .iter()
            .filter(|p| p.key.starts_with(&format!("{id}:partition:")))
            .count();
        let mut s = Session::new(project);
        for (cmd, p) in cmds {
            s.execute(cmd, &p).unwrap();
        }
        let after = design::build(&s.project).unwrap();
        assert!(
            after.iter().all(|p| p.key != format!("{id}:back")),
            "the back panel is gone"
        );
        assert_eq!(
            after
                .iter()
                .filter(|p| p.key.starts_with(&format!("{id}:shelf:")))
                .count(),
            shelves,
            "shelves stay"
        );
        assert_eq!(
            after
                .iter()
                .filter(|p| p.key.starts_with(&format!("{id}:partition:")))
                .count(),
            partitions,
            "partitions stay"
        );
    }

    #[test]
    fn door_options_are_independent_leaves_and_mounting() {
        assert_eq!(DoorLeaves::Single.label(), "Simple");
        assert!(!DoorLeaves::Single.double());
        assert!(DoorLeaves::Double.double());
        assert_eq!(DoorMount::Overlay.as_str(), "overlay");
        assert_eq!(DoorMount::Half.as_str(), "half");
        assert_eq!(DoorMount::Inset.as_str(), "inset");
        assert_eq!(DoorSystem::Sliding.label(), "Sliding");
        assert_eq!(DoorSystem::Hinged.label(), "Hinged");
        // The enum lists are distinct: no duplicated Simple/Overlay option.
        assert_eq!(DoorSystem::ALL.len(), 2);
        assert_eq!(DoorLeaves::ALL.len(), 2);
        assert_eq!(DoorMount::ALL.len(), 3);
    }

    #[test]
    fn deleting_a_structural_part_keeps_the_cabinet_and_a_tree_panel_takes_its_contents() {
        let project = wardrobe_project();
        let parts = design::build(&project).unwrap();
        let id = project.cabinets[0].id;
        for role in ["top", "bottom", "left-side", "right-side", "plinth"] {
            let part = parts
                .iter()
                .find(|p| p.key == format!("{id}:{role}"))
                .unwrap_or_else(|| panic!("no {role} part"));
            let err = delete_cmds(&project, part)
                .expect_err("a structural cabinet part cannot be deleted on its own");
            assert!(
                err.contains(&part.panel.name),
                "{role}: the message names the part: {err}"
            );
        }
        assert_eq!(project.cabinets.len(), 1, "the cabinet is still a cabinet");
        assert!(project.objects.is_empty(), "no block replaces the cabinet");
        assert!(
            design::build(&project)
                .unwrap()
                .iter()
                .any(|p| p.key == format!("{id}:top")),
            "the top panel is still generated by the cabinet"
        );
        let mut s = Session::new(project);
        let pid = s
            .execute("panel.add", &json!({ "material": "Chipboard White 16", "plane": "front", "size": [300.0, 300.0], "position": [1000.0, 0.0, 0.0] }))
            .unwrap()["id"]
            .as_u64()
            .unwrap();
        let parts = design::build(&s.project).unwrap();
        let tree = parts
            .iter()
            .find(|p| p.id == pid as u32)
            .expect("the free panel is a part");
        let cmds = delete_cmds(&s.project, tree).unwrap();
        assert_eq!(cmds[0].0, "object.remove");
        assert_eq!(cmds[0].1["ids"], json!([pid]));
    }

    /// Only methods changed in the library that the project applies and whose copy is old ask to update.
    #[test]
    fn method_updates_asks_only_for_changed_methods_in_use() {
        use design::{Method, Priority};
        let mut project = wardrobe_project();
        let old = vec![
            Method {
                name: "Estándar".into(),
                ..Default::default()
            },
            Method {
                name: "Gola 25".into(),
                ..Default::default()
            },
            Method {
                name: "Sin uso".into(),
                ..Default::default()
            },
        ];
        project.methods = old.clone();
        project.cabinets[0].method = Some("Estándar".into());
        project.corners.push(design::Corner {
            id: 50,
            name: "Rincón".into(),
            position: [0.0, 0.0, 0.0],
            width_x: 900.0,
            width_z: 900.0,
            height: 720.0,
            depth: 560.0,
            material: "Chipboard White 16".into(),
            edge: None,
            plinth: 0.0,
            back: None,
            shelves: Vec::new(),
            shelf_ids: Vec::new(),
            doors: false,
            door_material: None,
            door_gap: 1.5,
            method: Some("Estándar".into()),
            gola: false,
            style: design::DoorStyle::Flat,
            handle: design::HandleKind::None,
            handle_length: 128.0,
            handle_position: design::HandlePosition::Top,
            handle_hardware: None,
            fastener: None,
        });
        let mut new = old.clone();
        new[0].priority = Priority::TopBottom;
        new[1].gola = Some(design::Gola::default());
        let updates = method_updates(&old, &new, &project);
        assert_eq!(updates.len(), 1, "only Estándar is applied and changed");
        assert_eq!(updates[0].method, "Estándar");
        assert_eq!(updates[0].furniture.len(), 2, "cabinet and corner unit");
        assert!(updates[0].furniture[0].contains(&project.cabinets[0].name));
        assert!(updates[0].furniture[1].contains("Rincón"));
        // Once the project copy is current, saving again asks nothing.
        project.methods[0] = new[0].clone();
        assert!(method_updates(&old, &new, &project).is_empty());
        // A method nobody applies or one whose rules did not change never asks.
        project.methods[1] = old[1].clone();
        project.cabinets[0].method = None;
        project.corners[0].method = Some("Gola 25".into());
        let same = method_updates(&old, &old, &project);
        assert!(same.is_empty());
    }

    #[test]
    fn tool_config_layout_hides_structure_and_properties() {
        use craft_ui::docking::Node;

        fn has(node: &Node<crate::Pane>, pane: crate::Pane) -> bool {
            match node {
                Node::Tabs { panels, .. } => panels.contains(&pane),
                Node::Stack { entries } => entries.iter().any(|e| e.panel == pane),
                Node::Split { first, second, .. } => has(first, pane) || has(second, pane),
            }
        }

        let layout = crate::tool_layout();
        let root = layout.root.as_ref().expect("the tool layout has a root");
        assert!(has(root, crate::Pane::Model));
        assert!(!has(root, crate::Pane::Structure));
        assert!(!has(root, crate::Pane::Properties));
        assert!(!has(root, crate::Pane::Library));
    }

    #[test]
    fn inserting_with_the_fill_tool_closes_its_panel_and_icon_reopens_it() {
        let mut app = crate::App::default();
        app.exec(
            "material.add",
            json!({"name": "Chipboard 16", "thickness": 16}),
        );
        app.exec(
            "cabinet.add",
            json!({"width": 600, "height": 720, "depth": 500, "material": "Chipboard 16", "doors": 0}),
        );
        app.toggle_fill("horizontal");
        assert!(app.fill.is_some());
        assert!(app.tool_config_active());
        app.fill_at([300.0, 360.0]);
        assert!(app.fill.is_none(), "inserting closes the tool");
        assert!(!app.tool_config_active(), "the configuration panel closes");
        app.toggle_fill("horizontal");
        assert!(app.fill.is_some(), "the tool opens again only by the icon");
        app.toggle_fill("horizontal");
        assert!(app.fill.is_none(), "the icon closes it again");
    }

    /// Right-click in the front view adds the chosen piece directly at the clicked opening.
    #[test]
    fn context_add_at_inserts_into_the_clicked_opening() {
        for plane in ["horizontal", "vertical", "front", "door", "drawers"] {
            let mut app = crate::App::default();
            app.exec(
                "material.add",
                json!({"name": "Chipboard 16", "thickness": 16}),
            );
            app.exec(
                "cabinet.add",
                json!({"width": 600, "height": 720, "depth": 500, "material": "Chipboard 16", "doors": 0}),
            );
            app.menu_point = Some([300.0, 360.0]);
            assert!(app.context_add_point().is_some());
            app.menu_point = Some([2000.0, 360.0]);
            assert!(app.context_add_point().is_none());
            let before = app.parts.as_ref().unwrap().len();
            app.add_at(plane, [300.0, 360.0]);
            let after = app.parts.as_ref().unwrap().len();
            assert!(
                after > before,
                "{plane} added a piece into the opening ({before} → {after}), error: {:?}",
                app.error
            );
            assert!(app.fill.is_none(), "{plane} leaves the fill tool off");
        }
    }

    #[test]
    fn drawer_fill_tool_adds_the_chosen_count_with_automatic_heights() {
        let mut app = crate::App::default();
        app.exec("material.add", json!({"name": "Board", "thickness": 18}));
        app.exec(
            "cabinet.add",
            json!({"width": 600, "height": 800, "depth": 560, "material": "Board", "plinth": 0}),
        );
        app.toggle_fill("drawers");
        app.fill.as_mut().unwrap().drawer_count = 4;
        app.fill_at([300.0, 400.0]);
        let parts = design::build(&app.session.as_ref().unwrap().project).unwrap();
        let mut fronts: Vec<f64> = parts
            .iter()
            .filter(|p| p.kind == design::Kind::Drawer)
            .map(|p| p.size[1])
            .collect();
        fronts.sort_by(f64::total_cmp);
        assert_eq!(fronts.len(), 4);
        assert!(
            fronts[3] - fronts[0] <= 2.0,
            "the four auto fronts share the opening: {fronts:?}"
        );
    }

    #[test]
    fn default_layout_puts_tree_and_properties_half_and_half_on_the_left() {
        use craft_ui::docking::Node;
        use craft_ui::layout::{SplitAxis, SplitSize};

        fn has(node: &Node<crate::Pane>, pane: crate::Pane) -> bool {
            match node {
                Node::Tabs { panels, .. } => panels.contains(&pane),
                Node::Stack { entries } => entries.iter().any(|e| e.panel == pane),
                Node::Split { first, second, .. } => has(first, pane) || has(second, pane),
            }
        }

        let layout = crate::default_layout();
        let Some(Node::Split {
            axis,
            size,
            first,
            second,
        }) = layout.root.as_ref()
        else {
            panic!("the layout starts with a horizontal split");
        };
        assert_eq!(*axis, SplitAxis::Horizontal);
        assert_eq!(*size, SplitSize::FixedFirst(380.0));
        let Node::Split {
            axis: left_axis,
            size: left_size,
            first: top,
            second: bottom,
        } = first.as_ref()
        else {
            panic!("the left column is split vertically");
        };
        assert_eq!(*left_axis, SplitAxis::Vertical);
        assert_eq!(*left_size, SplitSize::Ratio(0.5));
        assert!(has(top, crate::Pane::Structure));
        assert!(!has(top, crate::Pane::Properties));
        assert!(has(bottom, crate::Pane::Properties));
        assert!(has(bottom, crate::Pane::Library));
        assert!(has(second, crate::Pane::Model));
        assert!(!has(first, crate::Pane::Model));
    }

    /// The printable document is a top-bar button, not an Export menu entry.
    #[test]
    fn printable_pdf_is_not_in_the_export_menu() {
        assert!(
            crate::EXPORTS
                .iter()
                .all(|(what, _)| !what.starts_with("document_pdf"))
        );
    }

    /// The top-bar PDF builds the same document for a part and for an active project document.
    #[test]
    fn printable_pdf_works_for_a_part_and_for_a_project() {
        let mut app = crate::App::default();
        app.exec("material.add", json!({"name": "Board 15", "thickness": 15}));
        app.exec(
            "cabinet.add",
            json!({"width": 600, "height": 720, "depth": 560, "material": "Board 15", "plinth": 0}),
        );
        let part_pdf = app.document_pdf_bytes().expect("part PDF");
        assert!(part_pdf.starts_with(b"%PDF-"), "part document is a PDF");

        let dir =
            std::env::temp_dir().join(format!("cabinetcraft-project-pdf-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("room.cabprj");
        let mut assembly = cabinetcraft_core::assembly::Assembly::new("Kitchen room", "Client");
        assembly.client = "Client".into();
        cabinetcraft_core::write(&path, assembly.save()).unwrap();
        app.project = Some(crate::project::State::open(&path).unwrap());
        app.aux_tab = Some(crate::AuxKind::Project);
        let (job, client) = app.document_job().expect("project job");
        assert_eq!(job.name, "Kitchen room");
        assert!(
            job.assembly.is_some(),
            "the active project is printed, not the old part job"
        );
        assert_eq!(client, "Client");
        let project_pdf = app.document_pdf_bytes().expect("project PDF");
        assert!(
            project_pdf.starts_with(b"%PDF-"),
            "project document is a PDF"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
