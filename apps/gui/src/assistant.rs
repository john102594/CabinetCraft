//! AI chat panel (right side) and AI settings window.
//!
//! The panel is bound to the active document: a part (.cabprt) or a project (.cabprj). Each
//! document has its own persisted conversation; switching tabs loads the matching history.

use std::collections::HashMap;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use cabinetcraft_assistant::chat::{
    self, Attachment, ChatMessage, ModelInfo, Role, StreamEvent, ToolCall, ToolDefinition,
};
use cabinetcraft_assistant::config::{Config, Connector, Protocol, presets};
use cabinetcraft_assistant::store::{Conversation, HISTORY_LIMIT, Store};
use cabinetcraft_core::design::Part;
use cabinetcraft_core::panel::Edge;
use eframe::egui::{self, Color32, RichText};
use serde_json::{Value, json};

use crate::{App, AuxKind, Pane};

/// What the chat panel needs to know about the active document.
#[derive(Clone, Debug)]
pub(crate) struct Document {
    pub key: String,
    pub label: String,
    pub context: String,
}

fn effort_label(value: &str) -> String {
    let trimmed = value.trim();
    let mut chars = trimmed.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
        None => String::new(),
    }
}

fn model_efforts(models: &[ModelInfo], model: &str, protocol: Protocol) -> Vec<String> {
    if let Some(info) = models.iter().find(|m| m.id == model)
        && !info.efforts.is_empty()
    {
        return info.efforts.clone();
    }
    match protocol {
        Protocol::OpenAi => vec!["low", "medium", "high"],
        Protocol::Anthropic => vec!["low", "medium", "high", "xhigh", "max"],
    }
    .into_iter()
    .map(str::to_string)
    .collect()
}

struct StreamInFlight {
    rx: Receiver<StreamEvent>,
    cancel: Arc<AtomicBool>,
    streaming: bool,
}

type ModelListRx = Receiver<Result<Vec<ModelInfo>, String>>;

/// Longest edge of an image sent to the model (vision APIs scale larger images down anyway).
const IMAGE_MAX_EDGE: u32 = 1568;
/// JPEG quality for normalized attachments.
const IMAGE_JPEG_QUALITY: u8 = 85;
/// Largest image file accepted from disk.
const IMAGE_MAX_FILE_BYTES: u64 = 25 * 1024 * 1024;
/// Longest edge of the thumbnails shown in the chat.
const THUMBNAIL_EDGE: u32 = 320;
/// Characters of a tool result shown in the chat card before truncating.
const TOOL_RESULT_DISPLAY_CHARS: usize = 4000;

/// An image attached to the next user message, with its preview texture.
struct PendingImage {
    name: String,
    attachment: Attachment,
    texture: Option<egui::TextureHandle>,
}

struct TestInFlight {
    rx: Receiver<Result<String, String>>,
    connector: String,
}

struct AskDialog {
    title: String,
    note: String,
    input: String,
    focus: bool,
}

pub(crate) struct State {
    pub open: bool,
    pub settings_open: bool,
    config: Config,
    store: Store,
    doc_key: Option<String>,
    conversation: Conversation,
    input: String,
    ask: Option<AskDialog>,
    error: Option<String>,
    notice: Option<String>,
    stream: Option<StreamInFlight>,
    test: Option<TestInFlight>,
    test_result: Option<(String, Result<String, String>)>,
    settings_selected: Option<String>,
    show_key: bool,
    confirm_new: bool,
    confirm_remove: Option<String>,
    /// Models loaded for one connector: (connector id, model ids).
    models: Option<(String, Vec<ModelInfo>)>,
    models_rx: Option<(String, ModelListRx)>,
    models_loading: Option<String>,
    models_error: Option<(String, String)>,
    /// Focus the API token field on the next frame (after adding a connector or sending without token).
    focus_token: bool,
    /// Tool calls received from the current stream, waiting for the stream to finish.
    pending_tools: Vec<ToolCall>,
    /// Tool calls ready to be executed on the UI thread.
    ready_tools: Option<Vec<ToolCall>>,
    /// Images attached to the message being composed.
    pending_images: Vec<PendingImage>,
    /// Decoded thumbnails for attachments in the conversation, keyed by content hash.
    textures: HashMap<u64, Option<egui::TextureHandle>>,
}

impl Default for State {
    fn default() -> Self {
        let (config, store) = if cfg!(test) {
            (Config::default(), Store::disabled())
        } else {
            (Config::load(), Store::new())
        };
        let selected = config.active_connector().map(|c| c.id.clone());
        State {
            open: true,
            settings_open: false,
            config,
            store,
            doc_key: None,
            conversation: Conversation::new(""),
            input: String::new(),
            ask: None,
            error: None,
            notice: None,
            stream: None,
            test: None,
            test_result: None,
            settings_selected: selected,
            show_key: false,
            confirm_new: false,
            confirm_remove: None,
            models: None,
            models_rx: None,
            models_loading: None,
            models_error: None,
            focus_token: false,
            pending_tools: Vec::new(),
            ready_tools: None,
            pending_images: Vec::new(),
            textures: HashMap::new(),
        }
    }
}

fn send_icon_button(ui: &mut egui::Ui, enabled: bool, accent: Color32) -> egui::Response {
    let enabled = enabled && ui.is_enabled();
    let (rect, resp) = ui.allocate_exact_size(
        egui::vec2(34.0, 28.0),
        if enabled {
            egui::Sense::click()
        } else {
            egui::Sense::hover()
        },
    );
    let hovered = enabled && resp.hovered();
    let fill = if !enabled {
        ui.visuals().widgets.inactive.bg_fill
    } else if hovered {
        accent
    } else {
        accent.gamma_multiply(0.85)
    };
    ui.painter().rect_filled(rect, 8.0, fill);
    let color = if enabled {
        Color32::BLACK
    } else {
        ui.visuals().weak_text_color()
    };
    let stroke = egui::Stroke::new(1.8, color);
    let c = rect.center();
    let s = 7.0;
    ui.painter()
        .line_segment([egui::pos2(c.x - s, c.y), egui::pos2(c.x + s, c.y)], stroke);
    ui.painter().line_segment(
        [
            egui::pos2(c.x + s * 0.15, c.y - s * 0.65),
            egui::pos2(c.x + s, c.y),
        ],
        stroke,
    );
    ui.painter().line_segment(
        [
            egui::pos2(c.x + s * 0.15, c.y + s * 0.65),
            egui::pos2(c.x + s, c.y),
        ],
        stroke,
    );
    resp.on_hover_text(crate::i18n::t("Send (Enter)"))
}

fn shrink_image(image: image::DynamicImage) -> image::DynamicImage {
    let (width, height) = (image.width(), image.height());
    if width.max(height) <= IMAGE_MAX_EDGE {
        return image;
    }
    image.resize(
        IMAGE_MAX_EDGE,
        IMAGE_MAX_EDGE,
        image::imageops::FilterType::Lanczos3,
    )
}

/// Decodes an image, fits it to the vision limit and encodes it as JPEG.
fn prepare_attachment(bytes: &[u8]) -> Result<Attachment, String> {
    let decoded = image::load_from_memory(bytes).map_err(|e| format!("image: {e}"))?;
    let fitted = shrink_image(decoded).to_rgb8();
    let mut out = std::io::Cursor::new(Vec::new());
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, IMAGE_JPEG_QUALITY)
        .encode_image(&fitted)
        .map_err(|e| format!("image: {e}"))?;
    Ok(Attachment::from_bytes("image/jpeg", out.get_ref()))
}

fn load_attachment(path: &Path) -> Result<Attachment, String> {
    let meta = std::fs::metadata(path).map_err(|e| format!("{}: {e}", path.display()))?;
    if meta.len() > IMAGE_MAX_FILE_BYTES {
        return Err(format!("{}: image is too large", path.display()));
    }
    let bytes = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    prepare_attachment(&bytes).map_err(|e| format!("{}: {e}", path.display()))
}

fn attachment_hash(attachment: &Attachment) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    for byte in attachment.data.as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    hash
}

fn attachment_thumbnail(attachment: &Attachment) -> Option<egui::ColorImage> {
    let bytes = attachment.bytes().ok()?;
    let decoded = image::load_from_memory(&bytes).ok()?;
    let thumb = if decoded.width().max(decoded.height()) > THUMBNAIL_EDGE {
        decoded.resize(
            THUMBNAIL_EDGE,
            THUMBNAIL_EDGE,
            image::imageops::FilterType::Triangle,
        )
    } else {
        decoded
    };
    let rgba = thumb.to_rgba8();
    let (width, height) = rgba.dimensions();
    Some(egui::ColorImage::from_rgba_unmultiplied(
        [width as usize, height as usize],
        rgba.as_raw(),
    ))
}

fn attachment_texture(
    ctx: &egui::Context,
    cache: &mut HashMap<u64, Option<egui::TextureHandle>>,
    attachment: &Attachment,
) -> Option<egui::TextureHandle> {
    let key = attachment_hash(attachment);
    if let Some(texture) = cache.get(&key) {
        return texture.clone();
    }
    let texture = attachment_thumbnail(attachment).map(|image| {
        ctx.load_texture(
            format!("assistant-image-{key:016x}"),
            image,
            egui::TextureOptions::LINEAR,
        )
    });
    cache.insert(key, texture.clone());
    texture
}

fn thumbnail_size(texture: &egui::TextureHandle, max: f32) -> egui::Vec2 {
    let size = texture.size_vec2();
    let longest = size.x.max(size.y).max(1.0);
    size * (max / longest).min(1.0)
}

/// Extracts the trimmed `command` argument from the `command` tool JSON.
fn tool_command(arguments: &str) -> Option<String> {
    let args: Value = serde_json::from_str(arguments).ok()?;
    args.get("command")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

/// Commands that only read the document or libraries (no change, no 3D reveal).
fn is_read_only_command(command: &str) -> bool {
    matches!(
        command,
        "parts"
            | "catalog"
            | "check"
            | "project.validate"
            | "mount.validate"
            | "sliding_door.validate"
            | "project.get"
            | "project.metadata"
            | "project.info"
            | "cut.plan"
            | "cut.history"
            | "budget.get"
            | "render.get"
            | "drawing.get"
            | "drawing.bom"
    ) || command.ends_with(".list")
        || command.ends_with(".library")
        || command.ends_with(".status")
}

/// English i18n source key for the action shown in a friendly tool step card.
fn command_action_key(command: &str) -> Option<&'static str> {
    if is_read_only_command(command) {
        return Some(match command {
            "parts" => "Reading parts",
            "catalog" => "Reading catalog",
            "check" | "project.validate" | "mount.validate" | "sliding_door.validate" => {
                "Checking the model"
            }
            "project.get" | "project.metadata" | "project.info" => "Reading project",
            _ => "Reading the library",
        });
    }
    let key = match command {
        "panel.add" | "panel.box" => "Adding panel",
        "panel.set"
        | "panel.resize"
        | "panel.edge"
        | "panel.fill"
        | "panel.groove"
        | "panel.groove_remove"
        | "panel.corner"
        | "panel.cutout"
        | "panel.contour" => "Updating panel",
        "panel.remove" => "Removing panel",
        "cabinet.add" => "Adding cabinet",
        "cabinet.set" | "front.resize" => "Updating cabinet",
        "cabinet.remove" => "Removing cabinet",
        "cabinet.explode" => "Exploding cabinet",
        "shelf.add" => "Adding shelf",
        "shelf.remove" => "Removing shelf",
        "partition.add" => "Adding partition",
        "partition.remove" => "Removing partition",
        "door.add" => "Adding door",
        "drawers.add" => "Adding drawers",
        "countertop.add" | "run.countertop" => "Adding countertop",
        "countertop.set" | "countertop.remove" | "countertop.explode" => "Updating countertop",
        "corner.add" => "Adding corner unit",
        "corner.set" | "corner.remove" | "corner.explode" => "Updating corner unit",
        "object.move" | "object.reparent" => "Moving parts",
        "object.rotate" => "Rotating parts",
        "object.mirror" => "Mirroring parts",
        "object.copy" => "Copying parts",
        "object.remove" => "Removing parts",
        "block.create" => "Grouping parts",
        "block.explode" | "block.set" | "block.remove" | "group.set" | "group.remove" => {
            "Updating group"
        }
        "group.add" => "Grouping modules",
        "guide.add" | "guide.set" | "guide.remove" | "guide.clear" | "guide.hide_all"
        | "guide.show_all" => "Editing guides",
        "joint.set" | "joint.clear" => "Setting joint priority",
        "oversize.set" | "oversize.clear" => "Setting oversize",
        "part.set" | "part.clear" => "Updating part",
        "fastener.add" | "fastener.auto" | "fastener.set" | "fastener.remove" | "fastener.def" => {
            "Editing fasteners"
        }
        "furniture.add" => "Adding furniture",
        "method.add" => "Creating method",
        "method.use" | "method.apply" => "Applying method",
        "method.set" | "method.remove" | "method.default" => "Updating method",
        "material.use" => "Using material",
        "material.add" => "Adding material",
        "material.remove" => "Removing material",
        "material.set"
        | "material.replace"
        | "material.push"
        | "material.library_add"
        | "material.library_set"
        | "material.library_remove" => "Updating material",
        "edge.use" => "Using edge banding",
        "edge.add" => "Adding edge banding",
        "edge.remove" => "Removing edge banding",
        "edge.set"
        | "edge.replace"
        | "edge.push"
        | "edge.library_add"
        | "edge.library_set"
        | "edge.library_remove" => "Updating edge banding",
        "hardware.use"
        | "hardware.push"
        | "hardware.library_add"
        | "hardware.library_set"
        | "hardware.library_remove" => "Updating hardware",
        "cut.run" | "cut.select" | "cut.remove" | "cut.refresh" => "Updating cut",
        "budget.set_price" | "budget.clear_price" => "Updating budget",
        "instance.add" => "Adding module",
        "instance.set" | "instance.reset" | "instance.join" | "instance.separate"
        | "instance.visible" => "Updating module",
        "instance.remove" => "Removing module",
        "instance.duplicate" => "Duplicating module",
        "instance.array" => "Arraying modules",
        "instance.align" | "instance.distribute" => "Aligning modules",
        "instance.sync" | "instance.sync_all" => "Syncing module",
        "instance.move_group" => "Moving group",
        "wall.add" => "Adding wall",
        "wall.set" | "wall.remove" | "wall.visible" => "Updating wall",
        "floor.add" | "floor.set" | "floor.remove" | "floor.visible" => "Updating floor",
        "ceiling.add" | "ceiling.set" | "ceiling.remove" | "ceiling.visible" => "Updating ceiling",
        "run.plinth" => "Adding plinth",
        "project.rename" => "Renaming project",
        "undo" => "Undoing",
        "redo" => "Redoing",
        _ if command.starts_with("sliding_door.") => "Updating sliding door",
        _ => return None,
    };
    Some(key)
}

/// English i18n source key for a tool call header (unknown commands keep their raw name).
fn step_action_key(name: &str, arguments: &str) -> String {
    match name {
        "parts" => "Reading parts".to_string(),
        "catalog" => "Reading catalog".to_string(),
        "command" => match tool_command(arguments) {
            Some(command) => command_action_key(&command)
                .map(str::to_string)
                .unwrap_or(command),
            None => "Running command".to_string(),
        },
        other => other.to_string(),
    }
}

/// Whether a tool call edits the open document (and should reveal its 3D view).
fn modifies_document(name: &str, arguments: &str) -> bool {
    name == "command"
        && tool_command(arguments).is_some_and(|command| !is_read_only_command(&command))
}

fn pretty_json_or_raw(text: &str) -> String {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    serde_json::from_str::<Value>(trimmed)
        .ok()
        .and_then(|value| serde_json::to_string_pretty(&value).ok())
        .unwrap_or_else(|| text.to_string())
}

fn is_error_result(content: &str) -> bool {
    match serde_json::from_str::<Value>(content) {
        Ok(value) => value.get("error").is_some() || value.get("ok") == Some(&Value::Bool(false)),
        Err(_) => false,
    }
}

fn truncate_display(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        text.to_string()
    } else {
        text.chars().take(max).collect::<String>() + " …"
    }
}

fn chat_bubble(
    ui: &mut egui::Ui,
    message: &ChatMessage,
    accent: Color32,
    textures: &mut HashMap<u64, Option<egui::TextureHandle>>,
) {
    let t = crate::i18n::t;
    let is_user = message.role == Role::User;
    let max_w = (ui.available_width() * 0.90).max(140.0);
    let mut draw = |ui: &mut egui::Ui| {
        let (fill, stroke, label_color) = if is_user {
            (
                accent.gamma_multiply(0.20),
                egui::Stroke::new(1.0, accent.gamma_multiply(0.40)),
                accent,
            )
        } else {
            (
                ui.visuals().widgets.inactive.bg_fill,
                ui.visuals().widgets.noninteractive.bg_stroke,
                ui.visuals().weak_text_color(),
            )
        };
        ui.set_max_width(max_w);
        egui::Frame::new()
            .fill(fill)
            .stroke(stroke)
            .corner_radius(10)
            .inner_margin(egui::Margin::symmetric(10, 7))
            .show(ui, |ui| {
                ui.set_max_width(max_w - 20.0);
                ui.label(
                    RichText::new(if is_user { t("You") } else { t("Assistant") })
                        .small()
                        .strong()
                        .color(label_color),
                );
                ui.add_space(2.0);
                if !message.attachments.is_empty() {
                    ui.horizontal_wrapped(|ui| {
                        for attachment in &message.attachments {
                            if let Some(texture) =
                                attachment_texture(ui.ctx(), textures, attachment)
                            {
                                ui.add(egui::Image::new((
                                    texture.id(),
                                    thumbnail_size(&texture, 140.0),
                                )));
                            } else {
                                ui.weak(t("Image unavailable"));
                            }
                        }
                    });
                    if !message.content.is_empty() {
                        ui.add_space(2.0);
                    }
                }
                if message.content.is_empty() && !is_user && message.attachments.is_empty() {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.weak(t("Thinking…"));
                    });
                } else if !message.content.is_empty() {
                    if is_user {
                        ui.add(egui::Label::new(RichText::new(&message.content).size(13.5)).wrap());
                    } else {
                        crate::markdown::render(ui, &message.content, accent);
                    }
                }
            });
    };
    if is_user {
        ui.with_layout(egui::Layout::right_to_left(egui::Align::TOP), draw);
    } else {
        draw(ui);
    }
}

/// The tool calls of one assistant step, each with its arguments and result.
fn chat_steps(
    ui: &mut egui::Ui,
    index: usize,
    calls: &[ToolCall],
    results: &HashMap<&str, &ChatMessage>,
    accent: Color32,
) {
    let t = |text: &str| crate::i18n::t(text);
    let error_color = Color32::from_rgb(230, 100, 100);
    for (position, call) in calls.iter().enumerate() {
        let result = results.get(call.id.as_str()).copied();
        let error = result.is_some_and(|message| is_error_result(&message.content));
        let status = match result {
            Some(_) if error => Some("×"),
            Some(_) => None,
            None => Some("…"),
        };
        let action = t(&step_action_key(&call.name, &call.arguments));
        let header = match status {
            Some(symbol) => format!("{symbol} {action}"),
            None => action,
        };
        let header =
            RichText::new(header)
                .small()
                .strong()
                .color(if error { error_color } else { accent });
        egui::CollapsingHeader::new(header)
            .id_salt(("assistant_tool_step", index, position))
            .show(ui, |ui| {
                ui.label(RichText::new(t("Arguments")).small().weak());
                let args = pretty_json_or_raw(&call.arguments);
                ui.add(egui::Label::new(RichText::new(args).monospace().size(11.0)).wrap());
                ui.add_space(2.0);
                match result {
                    Some(result) => {
                        ui.label(
                            RichText::new(if error { t("Error") } else { t("Result") })
                                .small()
                                .weak(),
                        );
                        let text = truncate_display(
                            &pretty_json_or_raw(&result.content),
                            TOOL_RESULT_DISPLAY_CHARS,
                        );
                        ui.add(egui::Label::new(RichText::new(text).monospace().size(11.0)).wrap());
                    }
                    None => {
                        ui.weak(t("No result yet"));
                    }
                }
            });
    }
}

impl State {
    pub(crate) fn open_settings(&mut self) {
        self.settings_open = true;
        if self.settings_selected.is_none() {
            self.settings_selected = self.config.active_connector().map(|c| c.id.clone());
        }
    }

    /// Opens the comment dialog for a selected part and shows the chat panel.
    pub(crate) fn open_ask(&mut self, title: String, note: String) {
        self.open = true;
        self.ask = Some(AskDialog {
            title,
            note,
            input: String::new(),
            focus: true,
        });
    }

    /// Opens the image picker and queues the chosen images for the next message.
    fn attach_images(&mut self, ctx: &egui::Context) {
        let Some(paths) = rfd::FileDialog::new()
            .add_filter(crate::i18n::t("Images"), &["png", "jpg", "jpeg"])
            .pick_files()
        else {
            return;
        };
        let mut errors = Vec::new();
        for path in paths {
            match load_attachment(&path) {
                Ok(attachment) => {
                    let name = path
                        .file_name()
                        .map(|name| name.to_string_lossy().to_string())
                        .unwrap_or_else(|| path.display().to_string());
                    let texture = attachment_texture(ctx, &mut self.textures, &attachment);
                    self.pending_images.push(PendingImage {
                        name,
                        attachment,
                        texture,
                    });
                }
                Err(error) => errors.push(error),
            }
        }
        if !errors.is_empty() {
            self.error = Some(errors.join(" · "));
        }
    }

    /// Loads the model list of a connector in a worker thread.
    fn request_models(&mut self, connector: &Connector, ctx: &egui::Context) {
        if self.models_loading.is_some() {
            return;
        }
        if connector.base_url.trim().is_empty() {
            self.models_error = Some((
                connector.id.clone(),
                crate::i18n::t("Set the base URL first"),
            ));
            return;
        }
        let conn = connector.clone();
        let session = self.conversation.session_id.clone();
        let (tx, rx) = channel();
        let ctx_worker = ctx.clone();
        std::thread::spawn(move || {
            let result = chat::list_model_info(&conn, &session);
            let _ = tx.send(result);
            ctx_worker.request_repaint();
        });
        self.models_rx = Some((connector.id.clone(), rx));
        self.models_loading = Some(connector.id.clone());
        self.models_error = None;
    }

    fn save_now(&self) {
        if self.conversation.key.is_empty() {
            return;
        }
        if let Err(e) = self.store.save(&self.conversation) {
            eprintln!("[assistant] {e}");
        }
    }

    fn cancel_stream(&mut self) {
        if let Some(stream) = self.stream.take() {
            stream.cancel.store(true, Ordering::Relaxed);
        }
        self.pending_tools.clear();
        self.ready_tools = None;
    }

    fn cleanup_empty_assistant(&mut self) {
        if self.conversation.messages.last().is_some_and(|m| {
            m.role == Role::Assistant
                && m.content.trim().is_empty()
                && m.tool_calls.is_empty()
                && m.tool_call_id.is_none()
        }) {
            self.conversation.messages.pop();
        }
    }

    /// Loads the conversation of the document now in front, saving the previous one.
    pub(crate) fn bind(&mut self, doc: Option<&Document>) {
        let key = doc.map(|d| d.key.clone());
        if self.doc_key == key {
            return;
        }
        self.cancel_stream();
        if !self.conversation.key.is_empty() && !self.conversation.messages.is_empty() {
            self.conversation.touch();
            self.save_now();
        }
        self.doc_key = key.clone();
        self.conversation = match key {
            Some(key) => self.store.load(&key),
            None => Conversation::new(""),
        };
        self.error = None;
        self.notice = None;
        self.confirm_new = false;
        self.input.clear();
        self.ask = None;
        self.pending_tools.clear();
        self.ready_tools = None;
        self.pending_images.clear();
    }

    /// Removes the stored conversation of a document and resets the panel when it is active.
    pub(crate) fn discard_doc(&mut self, key: &str) {
        if let Err(e) = self.store.remove(key) {
            eprintln!("[assistant] {e}");
        }
        if self.doc_key.as_deref() == Some(key) {
            self.cancel_stream();
            self.conversation = Conversation::new(key);
            self.error = None;
            self.notice = None;
            self.confirm_new = false;
            self.input.clear();
            self.ask = None;
            self.pending_tools.clear();
            self.ready_tools = None;
            self.pending_images.clear();
        }
    }

    /// Moves the conversation when a part or project gets a new file path. A different target
    /// replaces the old conversation stored at the target path.
    pub(crate) fn rekey_doc(&mut self, old_key: &str, new_key: &str) {
        if old_key == new_key {
            return;
        }
        if let Err(e) = self.store.migrate(old_key, new_key) {
            eprintln!("[assistant] {e}");
        }
        if self.doc_key.as_deref() == Some(old_key) {
            self.doc_key = Some(new_key.to_string());
            self.conversation.key = new_key.to_string();
            self.save_now();
        } else if self.doc_key.as_deref() == Some(new_key) {
            self.doc_key = Some(new_key.to_string());
            self.conversation = self.store.load(new_key);
            self.cancel_stream();
            self.error = None;
            self.notice = None;
            self.confirm_new = false;
            self.input.clear();
            self.ask = None;
            self.pending_tools.clear();
            self.ready_tools = None;
            self.pending_images.clear();
        }
    }

    /// Receives streamed deltas and connection-test results. Called every frame.
    pub(crate) fn poll(&mut self, ctx: &egui::Context) {
        let mut events: Vec<StreamEvent> = Vec::new();
        let mut closed = false;
        if let Some(stream) = &self.stream {
            loop {
                match stream.rx.try_recv() {
                    Ok(event) => events.push(event),
                    Err(TryRecvError::Empty) => break,
                    Err(TryRecvError::Disconnected) => {
                        closed = true;
                        break;
                    }
                }
            }
        }
        if closed
            && !events
                .iter()
                .any(|e| matches!(e, StreamEvent::Done | StreamEvent::Error(_)))
        {
            events.push(StreamEvent::Error(crate::i18n::t(
                "The connection closed before the response finished",
            )));
        }
        let mut finished = false;
        let mut errored = false;
        for event in events {
            match event {
                StreamEvent::Delta(text) => {
                    if let Some(stream) = &mut self.stream {
                        stream.streaming = true;
                    }
                    if let Some(last) = self.conversation.messages.last_mut()
                        && last.role == Role::Assistant
                    {
                        last.content.push_str(&text);
                    }
                }
                StreamEvent::ToolCalls(calls) => {
                    self.pending_tools = calls;
                }
                StreamEvent::Done => {
                    finished = true;
                }
                StreamEvent::Error(error) => {
                    self.error = Some(error);
                    errored = true;
                    finished = true;
                }
            }
        }
        if finished {
            self.stream = None;
            if errored {
                self.pending_tools.clear();
                self.cleanup_empty_assistant();
                self.conversation.touch();
                self.save_now();
            } else if !self.pending_tools.is_empty() {
                let calls = std::mem::take(&mut self.pending_tools);
                if let Some(last) = self.conversation.messages.last_mut()
                    && last.role == Role::Assistant
                {
                    last.tool_calls = calls.clone();
                }
                self.ready_tools = Some(calls);
                self.conversation.touch();
                self.save_now();
            } else {
                self.cleanup_empty_assistant();
                self.conversation.touch();
                self.save_now();
            }
        }
        if self.stream.is_some() {
            ctx.request_repaint_after(Duration::from_millis(100));
        }

        let mut result = None;
        if let Some(test) = &self.test {
            match test.rx.try_recv() {
                Ok(value) => result = Some((test.connector.clone(), value)),
                Err(TryRecvError::Disconnected) => {
                    result = Some((
                        test.connector.clone(),
                        Err(crate::i18n::t("The connection test stopped unexpectedly")),
                    ));
                }
                Err(TryRecvError::Empty) => {}
            }
        }
        if let Some((id, result)) = result {
            self.test = None;
            self.test_result = Some((id, result));
            ctx.request_repaint();
        }

        let mut models_result = None;
        if let Some((id, rx)) = &self.models_rx {
            match rx.try_recv() {
                Ok(result) => models_result = Some((id.clone(), result)),
                Err(TryRecvError::Disconnected) => {
                    models_result = Some((
                        id.clone(),
                        Err(crate::i18n::t(
                            "The model list request stopped unexpectedly",
                        )),
                    ));
                }
                Err(TryRecvError::Empty) => {}
            }
        }
        if let Some((id, result)) = models_result {
            self.models_rx = None;
            if self.models_loading.as_deref() == Some(id.as_str()) {
                self.models_loading = None;
            }
            match result {
                Ok(models) => {
                    self.models = Some((id, models));
                    self.models_error = None;
                }
                Err(error) => {
                    self.models_error = Some((id, error));
                }
            }
            ctx.request_repaint();
        }
    }

    fn stop(&mut self) {
        self.cancel_stream();
        self.cleanup_empty_assistant();
        self.conversation.touch();
        self.save_now();
        self.notice = Some(crate::i18n::t("Stopped").to_string());
    }

    fn clear_chat(&mut self) {
        self.cancel_stream();
        if let Some(key) = self.doc_key.clone() {
            if let Err(e) = self.store.remove(&key) {
                eprintln!("[assistant] {e}");
            }
            self.conversation = Conversation::new(key);
        }
        self.error = None;
        self.notice = Some(crate::i18n::t("Chat cleared").to_string());
        self.confirm_new = false;
        self.pending_images.clear();
    }

    /// The active connector after validation, setting the matching error and settings state.
    fn ready_connector(&mut self) -> Option<Connector> {
        let Some(connector) = self.config.active_connector().cloned() else {
            self.error = Some(crate::i18n::t("Configure an AI connector first"));
            self.open_settings();
            return None;
        };
        if connector.missing_token() {
            self.error = Some(crate::i18n::t(format!(
                "The connector “{}” needs an API token",
                connector.name
            )));
            self.settings_selected = Some(connector.id.clone());
            self.focus_token = true;
            self.open_settings();
            return None;
        }
        if let Err(e) = connector.validate() {
            self.error = Some(e);
            self.open_settings();
            return None;
        }
        Some(connector)
    }

    fn send(&mut self, doc: Option<&Document>, ctx: &egui::Context) {
        if self.stream.is_some() {
            return;
        }
        let text = self.input.trim().to_string();
        if text.is_empty() && self.pending_images.is_empty() {
            return;
        }
        let Some(connector) = self.ready_connector() else {
            return;
        };
        self.error = None;
        self.notice = None;
        self.pending_tools.clear();
        self.ready_tools = None;
        let attachments: Vec<Attachment> = self
            .pending_images
            .drain(..)
            .map(|pending| pending.attachment)
            .collect();
        self.conversation
            .messages
            .push(ChatMessage::user_with_attachments(text, attachments));
        self.input.clear();
        self.conversation.touch();
        self.save_now();
        self.start_stream(connector, doc, ctx);
    }

    /// Sends a comment about a selected part as a new user message, keeping the composer draft.
    pub(crate) fn ask_about(
        &mut self,
        doc: Option<&Document>,
        ctx: &egui::Context,
        note: &str,
        request: &str,
    ) -> bool {
        let request = request.trim();
        if self.stream.is_some() || request.is_empty() || doc.is_none() {
            return false;
        }
        self.open = true;
        let Some(connector) = self.ready_connector() else {
            return false;
        };
        self.error = None;
        self.notice = None;
        self.pending_tools.clear();
        self.ready_tools = None;
        self.conversation
            .messages
            .push(ChatMessage::user_with_attachments(
                comment_message(note, request),
                Vec::new(),
            ));
        self.conversation.touch();
        self.save_now();
        self.start_stream(connector, doc, ctx);
        true
    }

    /// Starts one streamed model round with the current conversation and the CabinetCraft tools.
    fn start_stream(&mut self, connector: Connector, doc: Option<&Document>, ctx: &egui::Context) {
        let mut request = vec![ChatMessage::system(system_prompt())];
        request.extend(with_document_state(
            self.conversation.request_history(HISTORY_LIMIT),
            doc,
        ));
        self.conversation.messages.push(ChatMessage::assistant(""));
        let (tx, rx) = channel();
        let cancel = Arc::new(AtomicBool::new(false));
        let cancel_worker = cancel.clone();
        let ctx_worker = ctx.clone();
        let session_id = self.conversation.session_id.clone();
        let tools = tool_definitions();
        std::thread::spawn(move || {
            let emit = |event: StreamEvent| {
                let _ = tx.send(event);
                ctx_worker.request_repaint();
            };
            chat::stream_chat_tools(
                &connector,
                &request,
                &tools,
                &session_id,
                cancel_worker,
                emit,
            );
        });
        self.stream = Some(StreamInFlight {
            rx,
            cancel,
            streaming: false,
        });
    }

    /// Returns tool calls that finished streaming and must run on the UI thread.
    pub(crate) fn take_pending_tools(&mut self) -> Option<Vec<ToolCall>> {
        self.ready_tools.take()
    }

    /// Records tool results and asks the model to continue until it answers or the user stops it.
    pub(crate) fn finish_tools(
        &mut self,
        doc: Option<&Document>,
        ctx: &egui::Context,
        results: Vec<(String, String)>,
    ) {
        for (call_id, content) in results {
            self.conversation
                .messages
                .push(ChatMessage::tool_result(call_id, content));
        }
        let Some(connector) = self.config.active_connector().cloned() else {
            self.error = Some(crate::i18n::t("Configure an AI connector first"));
            return;
        };
        self.conversation.touch();
        self.save_now();
        self.start_stream(connector, doc, ctx);
    }

    /// The right-side chat panel.
    pub(crate) fn ui(&mut self, ui: &mut egui::Ui, doc: Option<&Document>, ctx: &egui::Context) {
        let t = crate::i18n::t;
        let accent = crate::theme::current().accent();
        let border = crate::theme::current().border();
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            ui.label(RichText::new(t("AI chat")).strong().size(17.0));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if crate::icons::button(
                    ui,
                    crate::icons::Icon::Gear,
                    22.0,
                    &t("AI connectors and tokens"),
                    false,
                )
                .clicked()
                {
                    self.open_settings();
                }
            });
        });
        if let Some(doc) = doc {
            ui.add_space(2.0);
            egui::Frame::new()
                .fill(ui.visuals().extreme_bg_color.gamma_multiply(0.55))
                .corner_radius(6)
                .inner_margin(egui::Margin::symmetric(7, 2))
                .show(ui, |ui| {
                    ui.label(
                        RichText::new(format!("{} · {}", t("Memory"), doc.label))
                            .small()
                            .weak(),
                    );
                });
        }
        ui.add_space(6.0);
        let active = self.config.active_connector().cloned();
        let connectors: Vec<(String, String, String, String)> = self
            .config
            .connectors
            .iter()
            .map(|c| {
                (
                    c.id.clone(),
                    c.name.clone(),
                    c.model.clone(),
                    c.effort.clone(),
                )
            })
            .collect();
        let mut chosen_connector: Option<String> = None;
        let mut chosen_model: Option<String> = None;
        let mut chosen_effort: Option<String> = None;
        let mut refresh_models = false;
        let mut need_models = false;
        egui::Frame::group(ui.style())
            .inner_margin(egui::Margin::symmetric(8, 6))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                let selected_text = active
                    .as_ref()
                    .map(|c| {
                        let mut text = c.name.clone();
                        if !c.model.is_empty() {
                            text.push_str(&format!(" · {}", c.model));
                        }
                        if !c.effort.trim().is_empty() {
                            text.push_str(&format!(" · {}", effort_label(&c.effort)));
                        }
                        text
                    })
                    .unwrap_or_else(|| t("No connector"));
                ui.horizontal(|ui| {
                    ui.label(RichText::new(t("Connector")).small().weak());
                    egui::ComboBox::from_id_salt("assistant_connector")
                        .selected_text(selected_text)
                        .width(ui.available_width().min(250.0))
                        .show_ui(ui, |ui| {
                            for (id, name, model, effort) in &connectors {
                                let mut text = name.clone();
                                if !model.is_empty() {
                                    text.push_str(&format!(" · {model}"));
                                }
                                if !effort.trim().is_empty() {
                                    text.push_str(&format!(" · {}", effort_label(effort)));
                                }
                                if ui
                                    .selectable_label(
                                        self.config.active.as_deref() == Some(id.as_str()),
                                        text,
                                    )
                                    .clicked()
                                {
                                    chosen_connector = Some(id.clone());
                                }
                            }
                        });
                });
                if let Some(active) = &active {
                    let active_id = active.id.clone();
                    let loaded_models = self
                        .models
                        .as_ref()
                        .filter(|(id, _)| id == &active_id)
                        .map(|(_, models)| models.clone())
                        .unwrap_or_default();
                    let loading = self.models_loading.as_deref() == Some(active_id.as_str());
                    let error = self
                        .models_error
                        .as_ref()
                        .filter(|(id, _)| id == &active_id)
                        .map(|(_, error)| error.clone());
                    need_models = !active.missing_token()
                        && active.validate().is_ok()
                        && !loading
                        && self.models_rx.is_none()
                        && loaded_models.is_empty()
                        && error.is_none();
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(t("Model")).small().weak());
                        if loaded_models.is_empty() {
                            let current = if active.model.trim().is_empty() {
                                t("No model")
                            } else {
                                active.model.clone()
                            };
                            ui.label(RichText::new(current).weak());
                        } else {
                            let current = active.model.clone();
                            egui::ComboBox::from_id_salt("assistant_chat_model")
                                .selected_text(if current.is_empty() {
                                    t("Pick a model…")
                                } else {
                                    current.clone()
                                })
                                .width(ui.available_width().min(250.0))
                                .show_ui(ui, |ui| {
                                    for model in &loaded_models {
                                        if ui
                                            .selectable_label(current == model.id, &model.id)
                                            .clicked()
                                        {
                                            chosen_model = Some(model.id.clone());
                                        }
                                    }
                                });
                        }
                        if loading {
                            ui.spinner();
                        } else if ui
                            .small_button("↻")
                            .on_hover_text(t("Refresh models"))
                            .clicked()
                        {
                            refresh_models = true;
                        }
                    });
                    let efforts = model_efforts(&loaded_models, &active.model, active.protocol);
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(t("Effort")).small().weak());
                        let selected_effort = if active.effort.trim().is_empty() {
                            t("Default")
                        } else {
                            effort_label(&active.effort)
                        };
                        egui::ComboBox::from_id_salt("assistant_chat_effort")
                            .selected_text(selected_effort)
                            .width(ui.available_width().min(250.0))
                            .show_ui(ui, |ui| {
                                if ui
                                    .selectable_label(active.effort.trim().is_empty(), t("Default"))
                                    .clicked()
                                {
                                    chosen_effort = Some(String::new());
                                }
                                for effort in &efforts {
                                    if ui
                                        .selectable_label(
                                            active.effort == *effort,
                                            effort_label(effort),
                                        )
                                        .clicked()
                                    {
                                        chosen_effort = Some(effort.clone());
                                    }
                                }
                            });
                    });
                    if let Some(error) = error {
                        ui.colored_label(
                            Color32::from_rgb(230, 100, 100),
                            format!("{}: {error}", t("Could not load models")),
                        );
                    }
                    if active.missing_token() {
                        ui.horizontal_wrapped(|ui| {
                            ui.colored_label(
                                Color32::from_rgb(0xf5, 0x9e, 0x3b),
                                t("Missing API token for this connector"),
                            );
                            if ui.small_button(t("Configure AI")).clicked() {
                                self.settings_selected = Some(active_id.clone());
                                self.focus_token = true;
                                self.open_settings();
                            }
                        });
                    }
                } else {
                    ui.weak(t("Add a connector in the AI settings to start chatting."));
                    if ui.button(t("Configure AI")).clicked() {
                        self.open_settings();
                    }
                }
            });
        if let Some(id) = chosen_connector {
            self.config.active = Some(id);
            if let Err(e) = self.config.save() {
                eprintln!("[assistant] {e}");
            }
        }
        if let Some(model) = chosen_model
            && let Some(active) = active.as_ref()
        {
            let new_efforts = self
                .models
                .as_ref()
                .filter(|(id, _)| id == &active.id)
                .and_then(|(_, models)| models.iter().find(|m| m.id == model))
                .map(|m| m.efforts.clone())
                .unwrap_or_default();
            if let Some(conn) = self
                .config
                .connectors
                .iter_mut()
                .find(|c| c.id == active.id)
            {
                conn.model = model;
                if !new_efforts.is_empty() && !new_efforts.contains(&conn.effort) {
                    conn.effort.clear();
                }
                if let Err(e) = self.config.save() {
                    eprintln!("[assistant] {e}");
                }
            }
        }
        if let Some(effort) = chosen_effort
            && let Some(active) = active.as_ref()
            && let Some(conn) = self
                .config
                .connectors
                .iter_mut()
                .find(|c| c.id == active.id)
        {
            conn.effort = effort;
            if let Err(e) = self.config.save() {
                eprintln!("[assistant] {e}");
            }
        }
        if (refresh_models || need_models)
            && let Some(active) = active.as_ref()
        {
            self.request_models(active, ctx);
        }
        ui.add_space(6.0);
        let streaming = self.stream.is_some();
        let history_height = (ui.available_height() - 130.0).max(120.0);
        let results: HashMap<&str, &ChatMessage> = self
            .conversation
            .messages
            .iter()
            .filter(|message| message.role == Role::Tool)
            .filter_map(|message| message.tool_call_id.as_deref().map(|id| (id, message)))
            .collect();
        let messages = &self.conversation.messages;
        let mut textures = std::mem::take(&mut self.textures);
        egui::ScrollArea::vertical()
            .id_salt("assistant_messages")
            .stick_to_bottom(true)
            .auto_shrink([false, false])
            .max_height(history_height)
            .show(ui, |ui| {
                if messages.is_empty() {
                    ui.add_space(10.0);
                    egui::Frame::new()
                        .fill(ui.visuals().extreme_bg_color.gamma_multiply(0.45))
                        .corner_radius(10)
                        .inner_margin(egui::Margin::symmetric(10, 10))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.label(
                                RichText::new(t(
                                    "Ask for a design idea or a question about this document. The conversation is saved for this document.",
                                ))
                                .small()
                                .weak(),
                            );
                        });
                }
                for (index, message) in messages.iter().enumerate() {
                    if message.role == Role::Tool {
                        continue;
                    }
                    if message.role == Role::Assistant && !message.tool_calls.is_empty() {
                        if !message.content.trim().is_empty() {
                            chat_bubble(ui, message, accent, &mut textures);
                            ui.add_space(4.0);
                        }
                        chat_steps(ui, index, &message.tool_calls, &results, accent);
                        ui.add_space(6.0);
                        continue;
                    }
                    chat_bubble(ui, message, accent, &mut textures);
                    ui.add_space(6.0);
                }
            });
        self.textures = textures;
        if let Some(error) = &self.error {
            ui.colored_label(Color32::from_rgb(230, 100, 100), error);
        }
        if let Some(notice) = &self.notice {
            ui.colored_label(Color32::from_rgb(140, 190, 120), notice);
        }
        ui.add_space(4.0);
        egui::Frame::new()
            .fill(ui.visuals().extreme_bg_color.gamma_multiply(0.6))
            .stroke(egui::Stroke::new(1.0, border))
            .corner_radius(10)
            .inner_margin(egui::Margin::symmetric(8, 6))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                let enter =
                    ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Enter));
                if !self.pending_images.is_empty() {
                    let mut remove: Option<usize> = None;
                    ui.horizontal_wrapped(|ui| {
                        for (index, pending) in self.pending_images.iter().enumerate() {
                            ui.vertical(|ui| {
                                ui.horizontal(|ui| {
                                    ui.label(RichText::new(&pending.name).small().weak());
                                    if ui
                                        .small_button("×")
                                        .on_hover_text(t("Remove image"))
                                        .clicked()
                                    {
                                        remove = Some(index);
                                    }
                                });
                                if let Some(texture) = &pending.texture {
                                    ui.add(egui::Image::new((
                                        texture.id(),
                                        thumbnail_size(texture, 72.0),
                                    )));
                                }
                            });
                        }
                    });
                    if let Some(index) = remove {
                        self.pending_images.remove(index);
                    }
                    ui.add_space(4.0);
                }
                if doc.is_none() {
                    ui.weak(t("Open a part or a project to chat about it."));
                }
                ui.add(
                    egui::TextEdit::multiline(&mut self.input)
                        .desired_rows(3)
                        .desired_width(f32::INFINITY)
                        .frame(egui::Frame::NONE)
                        .hint_text(t(
                            "Ask for a design or a question… (Enter to send, Shift+Enter for a new line)",
                        )),
                );
                ui.add_space(2.0);
                let can_send = (!self.input.trim().is_empty() || !self.pending_images.is_empty())
                    && !streaming
                    && doc.is_some();
                ui.horizontal(|ui| {
                    if streaming {
                        if ui.small_button(t("Stop")).clicked() {
                            self.stop();
                        }
                        ui.spinner();
                        ui.weak(t("Responding…"));
                    } else if self.confirm_new {
                        ui.weak(t("Clear this document's chat?"));
                        if ui.small_button(t("Clear")).clicked() {
                            self.clear_chat();
                        }
                        if ui.small_button(t("Cancel")).clicked() {
                            self.confirm_new = false;
                        }
                    } else {
                        if !self.conversation.messages.is_empty()
                            && ui.small_button(t("New chat")).clicked()
                        {
                            self.confirm_new = true;
                        }
                        ui.weak(RichText::new(t("Enter sends · Shift+Enter new line")).small());
                    }
                    ui.with_layout(
                        egui::Layout::right_to_left(egui::Align::Center),
                        |ui| {
                            let clicked = send_icon_button(ui, can_send, accent).clicked();
                            if ui
                                .add_sized(
                                    [34.0, 28.0],
                                    egui::Button::new(RichText::new("📎").size(21.0)),
                                )
                                .on_hover_text(t("Attach images"))
                                .clicked()
                            {
                                self.attach_images(ctx);
                            }
                            if clicked || (enter && can_send) {
                                self.send(doc, ctx);
                            }
                        },
                    );
                });
            });
    }

    /// The AI settings window: connectors, tokens, model picker and connection test.
    pub(crate) fn settings_window(&mut self, ctx: &egui::Context) {
        if !self.settings_open {
            return;
        }
        let t = crate::i18n::t;
        let mut open = self.settings_open;
        egui::Window::new(t("AI settings"))
            .id(egui::Id::new("assistant_settings"))
            .open(&mut open)
            .default_size([880.0, 620.0])
            .resizable(true)
            .show(ctx, |ui| {
                egui::ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        ui.weak(t(
                            "Tokens are stored locally in ~/.config/cabinetcraft/ai.json (owner-only) and never inside project files.",
                        ));
                        ui.separator();
                        let all_presets = presets();
                        let selected_id = self.settings_selected.clone();
                        let names: Vec<(String, String, bool, bool)> = self
                            .config
                            .connectors
                            .iter()
                            .map(|c| {
                                (
                                    c.id.clone(),
                                    c.name.clone(),
                                    self.config.active.as_deref() == Some(c.id.as_str()),
                                    c.missing_token(),
                                )
                            })
                            .collect();
                        let mut choose: Option<String> = None;
                        let mut remove_ask: Option<String> = None;
                        let mut add_id: Option<String> = None;
                        ui.horizontal(|ui| {
                            ui.vertical(|ui| {
                                ui.set_min_width(235.0);
                                ui.set_max_width(235.0);
                                ui.label(RichText::new(t("Connectors")).strong());
                                for (id, name, active, missing) in &names {
                                    let selected = selected_id.as_deref() == Some(id.as_str());
                                    let label = if *active {
                                        format!("● {name}")
                                    } else if *missing {
                                        format!("{name} ⚠")
                                    } else {
                                        name.clone()
                                    };
                                    ui.horizontal(|ui| {
                                        if ui.selectable_label(selected, label).clicked() {
                                            choose = Some(id.clone());
                                        }
                                        if ui
                                            .small_button("×")
                                            .on_hover_text(t("Remove connector"))
                                            .clicked()
                                        {
                                            remove_ask = Some(id.clone());
                                        }
                                    });
                                }
                                if names.is_empty() {
                                    ui.weak(t("No connectors yet. Add a preset below."));
                                }
                                ui.separator();
                                egui::CollapsingHeader::new(
                                    egui::RichText::new(t("Add connector")).strong(),
                                )
                                .id_salt("assistant_add_preset")
                                .default_open(true)
                                .show(ui, |ui| {
                                    for preset in &all_presets {
                                        if ui
                                            .add_sized(
                                                [ui.available_width(), 22.0],
                                                egui::Button::new(&preset.name),
                                            )
                                            .clicked()
                                        {
                                            add_id = Some(preset.id.clone());
                                        }
                                    }
                                });
                                ui.weak(t("Pick a preset; its API token field opens on the right."));
                            });
                            ui.separator();
                            ui.vertical(|ui| {
                                let Some(selected) = self.settings_selected.clone() else {
                                    ui.weak(t("Pick or add a connector to edit it."));
                                    return;
                                };
                                let Some(index) =
                                    self.config.connectors.iter().position(|c| c.id == selected)
                                else {
                                    return;
                                };
                                let connector_id = self.config.connectors[index].id.clone();
                                let conn_snapshot = self.config.connectors[index].clone();
                                let is_active =
                                    self.config.active.as_deref() == Some(connector_id.as_str());
                                let loaded_models = self
                                    .models
                                    .as_ref()
                                    .filter(|(id, _)| id == &connector_id)
                                    .map(|(_, models)| models.clone())
                                    .unwrap_or_default();
                                let models_loading =
                                    self.models_loading.as_deref() == Some(connector_id.as_str());
                                let models_error = self
                                    .models_error
                                    .as_ref()
                                    .filter(|(id, _)| id == &connector_id)
                                    .map(|(_, error)| error.clone());
                                let mut changed = false;
                                let mut make_active = false;
                                let mut test_clicked = false;
                                let mut remove_clicked = false;
                                let mut cancel_remove = false;
                                let mut want_models = false;
                                let mut key_lost = false;
                                let mut show_key = self.show_key;
                                let efforts = model_efforts(
                                    &loaded_models,
                                    &conn_snapshot.model,
                                    conn_snapshot.protocol,
                                );
                                ui.horizontal(|ui| {
                                    ui.label(RichText::new(&conn_snapshot.name).strong().size(16.0));
                                    if is_active {
                                        ui.weak(format!("({})", t("active")));
                                    }
                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            if ui.button(t("Remove connector")).clicked() {
                                                remove_ask = Some(connector_id.clone());
                                            }
                                            if !is_active
                                                && ui.button(t("Use for chat")).clicked()
                                            {
                                                make_active = true;
                                            }
                                        },
                                    );
                                });
                                if self.confirm_remove.as_deref() == Some(connector_id.as_str()) {
                                    egui::Frame::group(ui.style())
                                        .inner_margin(egui::Margin::symmetric(8, 6))
                                        .show(ui, |ui| {
                                            ui.label(t("Remove this connector?"));
                                            ui.horizontal(|ui| {
                                                if ui.button(t("Remove")).clicked() {
                                                    remove_clicked = true;
                                                }
                                                if ui.button(t("Cancel")).clicked() {
                                                    cancel_remove = true;
                                                }
                                            });
                                        });
                                }
                                if conn_snapshot.missing_token() {
                                    egui::Frame::group(ui.style())
                                        .inner_margin(egui::Margin::symmetric(8, 6))
                                        .show(ui, |ui| {
                                            ui.colored_label(
                                                Color32::from_rgb(0xf5, 0x9e, 0x3b),
                                                t("Missing API token for this connector"),
                                            );
                                            ui.weak(t(
                                                "Paste your API token below to activate this connector.",
                                            ));
                                        });
                                }
                                {
                                    let conn = &mut self.config.connectors[index];
                                    egui::Grid::new("assistant_connector_form")
                                        .num_columns(2)
                                        .spacing([12.0, 6.0])
                                        .show(ui, |ui| {
                                            ui.label(t("Name"));
                                            changed |= ui.text_edit_singleline(&mut conn.name).changed();
                                            ui.end_row();
                                            ui.label(t("Protocol"));
                                            egui::ComboBox::from_id_salt("assistant_protocol")
                                                .selected_text(conn.protocol.label())
                                                .show_ui(ui, |ui| {
                                                    for protocol in
                                                        [Protocol::OpenAi, Protocol::Anthropic]
                                                    {
                                                        if ui
                                                            .selectable_label(
                                                                conn.protocol == protocol,
                                                                protocol.label(),
                                                            )
                                                            .clicked()
                                                        {
                                                            conn.protocol = protocol;
                                                            changed = true;
                                                        }
                                                    }
                                                });
                                            ui.end_row();
                                            ui.label(t("Base URL"));
                                            changed |= ui
                                                .add(
                                                    egui::TextEdit::singleline(&mut conn.base_url)
                                                        .desired_width(430.0),
                                                )
                                                .changed();
                                            ui.end_row();
                                            ui.label(t("Model"));
                                            changed |= ui
                                                .add(
                                                    egui::TextEdit::singleline(&mut conn.model)
                                                        .desired_width(300.0),
                                                )
                                                .changed();
                                            ui.end_row();
                                            ui.label(t("Effort"));
                                            egui::ComboBox::from_id_salt((
                                                "assistant_effort_pick",
                                                &conn.id,
                                            ))
                                            .selected_text(if conn.effort.trim().is_empty() {
                                                t("Default")
                                            } else {
                                                effort_label(&conn.effort)
                                            })
                                            .show_ui(ui, |ui| {
                                                if ui
                                                    .selectable_label(
                                                        conn.effort.trim().is_empty(),
                                                        t("Default"),
                                                    )
                                                    .clicked()
                                                {
                                                    conn.effort.clear();
                                                    changed = true;
                                                }
                                                for effort in &efforts {
                                                    if ui
                                                        .selectable_label(
                                                            conn.effort == *effort,
                                                            effort_label(effort),
                                                        )
                                                        .clicked()
                                                    {
                                                        conn.effort = effort.clone();
                                                        changed = true;
                                                    }
                                                }
                                            });
                                            ui.end_row();
                                            ui.label(t("Models"));
                                            ui.horizontal(|ui| {
                                                if models_loading {
                                                    ui.spinner();
                                                    ui.weak(t("Loading models…"));
                                                } else {
                                                    let label = if loaded_models.is_empty() {
                                                        t("Load models")
                                                    } else {
                                                        t("Refresh models")
                                                    };
                                                    if ui
                                                        .add_enabled(
                                                            !conn.base_url.trim().is_empty(),
                                                            egui::Button::new(label),
                                                        )
                                                        .clicked()
                                                    {
                                                        want_models = true;
                                                    }
                                                }
                                                if !loaded_models.is_empty() {
                                                    let current = conn.model.clone();
                                                    let mut picked = None;
                                                    egui::ComboBox::from_id_salt((
                                                        "assistant_model_pick",
                                                        &conn.id,
                                                    ))
                                                    .selected_text(if current.is_empty() {
                                                        t("Pick a model…")
                                                    } else {
                                                        current.clone()
                                                    })
                                                    .show_ui(ui, |ui| {
                                                        egui::ScrollArea::vertical()
                                                            .max_height(240.0)
                                                            .show(ui, |ui| {
                                                                for model in &loaded_models {
                                                                    if ui
                                                                        .selectable_label(
                                                                            current == model.id,
                                                                            &model.id,
                                                                        )
                                                                        .clicked()
                                                                    {
                                                                        picked =
                                                                            Some(model.id.clone());
                                                                    }
                                                                }
                                                            });
                                                    });
                                                    if let Some(model) = picked {
                                                        let new_efforts = loaded_models
                                                            .iter()
                                                            .find(|m| m.id == model)
                                                            .map(|m| m.efforts.clone())
                                                            .unwrap_or_default();
                                                        conn.model = model;
                                                        if !new_efforts.is_empty()
                                                            && !new_efforts.contains(&conn.effort)
                                                        {
                                                            conn.effort.clear();
                                                        }
                                                        changed = true;
                                                    }
                                                }
                                            });
                                            ui.end_row();
                                            ui.label(t("API token"));
                                            ui.horizontal(|ui| {
                                                let key_resp = ui.add(
                                                    egui::TextEdit::singleline(&mut conn.api_key)
                                                        .id(egui::Id::new("assistant_api_key"))
                                                        .password(!show_key)
                                                        .desired_width(360.0)
                                                        .hint_text(t("Paste your API key here")),
                                                );
                                                changed |= key_resp.changed();
                                                key_lost = key_resp.lost_focus();
                                                ui.checkbox(&mut show_key, t("Show"));
                                            });
                                            ui.end_row();
                                            ui.label(t("Session header"));
                                            changed |= ui
                                                .checkbox(
                                                    &mut conn.session_header,
                                                    t("Send x-opencode-session (OpenCode Go)"),
                                                )
                                                .changed();
                                            ui.end_row();
                                        });
                                }
                                self.show_key = show_key;
                                if changed
                                    && let Err(e) = self.config.save()
                                {
                                    eprintln!("[assistant] {e}");
                                }
                                if make_active {
                                    self.config.active = Some(connector_id.clone());
                                    if let Err(e) = self.config.save() {
                                        eprintln!("[assistant] {e}");
                                    }
                                }
                                if cancel_remove {
                                    self.confirm_remove = None;
                                }
                                if self.focus_token {
                                    ui.memory_mut(|m| {
                                        m.request_focus(egui::Id::new("assistant_api_key"))
                                    });
                                    self.focus_token = false;
                                }
                                ui.add_space(6.0);
                                ui.horizontal(|ui| {
                                    let testing = self
                                        .test
                                        .as_ref()
                                        .is_some_and(|t| t.connector == connector_id);
                                    if ui
                                        .add_enabled(
                                            !testing,
                                            egui::Button::new(t("Test connection")),
                                        )
                                        .clicked()
                                    {
                                        test_clicked = true;
                                    }
                                    if testing {
                                        ui.spinner();
                                        ui.weak(t("Testing…"));
                                    }
                                });
                                if let Some((id, result)) = &self.test_result
                                    && *id == connector_id
                                {
                                    match result {
                                        Ok(message) => {
                                            ui.colored_label(
                                                Color32::from_rgb(140, 190, 120),
                                                format!("{}: {message}", t("Connection OK")),
                                            );
                                        }
                                        Err(error) => {
                                            ui.colored_label(
                                                Color32::from_rgb(230, 100, 100),
                                                format!("{}: {error}", t("Connection failed")),
                                            );
                                        }
                                    }
                                }
                                if let Some(error) = &models_error {
                                    ui.colored_label(
                                        Color32::from_rgb(230, 100, 100),
                                        format!("{}: {error}", t("Could not load models")),
                                    );
                                }
                                let updated_connector =
                                    self.config.connectors[index].clone();
                                if want_models
                                    || (key_lost
                                        && !updated_connector.api_key.trim().is_empty()
                                        && loaded_models.is_empty()
                                        && !models_loading)
                                {
                                    self.request_models(&updated_connector, ctx);
                                }
                                if test_clicked {
                                    let conn = updated_connector.clone();
                                    let session = self.conversation.session_id.clone();
                                    let (tx, rx) = channel();
                                    let ctx_worker = ctx.clone();
                                    std::thread::spawn(move || {
                                        let result = chat::test_connection(&conn, &session);
                                        let _ = tx.send(result);
                                        ctx_worker.request_repaint();
                                    });
                                    self.test = Some(TestInFlight {
                                        rx,
                                        connector: connector_id.clone(),
                                    });
                                    self.test_result = None;
                                }
                                if remove_clicked {
                                    self.config.remove(&connector_id);
                                    if let Err(e) = self.config.save() {
                                        eprintln!("[assistant] {e}");
                                    }
                                    self.settings_selected =
                                        self.config.active_connector().map(|c| c.id.clone());
                                    self.confirm_remove = None;
                                    self.test_result = None;
                                    if self
                                        .models
                                        .as_ref()
                                        .is_some_and(|(id, _)| id == &connector_id)
                                    {
                                        self.models = None;
                                    }
                                    if self
                                        .models_error
                                        .as_ref()
                                        .is_some_and(|(id, _)| id == &connector_id)
                                    {
                                        self.models_error = None;
                                    }
                                }
                            });
                        });
                        if let Some(id) = choose {
                            self.settings_selected = Some(id);
                            self.confirm_remove = None;
                        }
                        if let Some(id) = remove_ask {
                            self.settings_selected = Some(id.clone());
                            self.confirm_remove = Some(id);
                        }
                        if let Some(id) = add_id
                            && let Some(preset) =
                                all_presets.iter().find(|p| p.id == id).cloned()
                        {
                            let needs_key = preset.missing_token();
                            let new_id = self.config.add(preset);
                            if let Err(e) = self.config.save() {
                                eprintln!("[assistant] {e}");
                            }
                            self.settings_selected = Some(new_id);
                            self.focus_token = needs_key;
                            self.test_result = None;
                            self.confirm_remove = None;
                            self.models = None;
                            self.models_error = None;
                        }
                    });
            });
        self.settings_open = open;
        if !open {
            self.confirm_remove = None;
        }
    }

    /// The dialog opened from a part's context menu: sends a comment with the part's context.
    fn ask_window(&mut self, ctx: &egui::Context, doc: Option<&Document>) {
        let Some(mut ask) = self.ask.take() else {
            return;
        };
        let t = crate::i18n::t;
        let mut open = true;
        let mut send = false;
        let mut cancel = false;
        let streaming = self.stream.is_some();
        egui::Window::new(t("Comment with the chat…"))
            .id(egui::Id::new("assistant_ask"))
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .default_width(420.0)
            .show(ctx, |ui| {
                let accent = crate::theme::current().accent();
                if !ask.title.trim().is_empty() {
                    ui.label(RichText::new(&ask.title).strong());
                }
                ui.add_space(4.0);
                ui.add(egui::Label::new(RichText::new(&ask.note).monospace().size(11.0)).wrap());
                ui.add_space(8.0);
                let enter =
                    ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Enter));
                let text = ui.add(
                    egui::TextEdit::multiline(&mut ask.input)
                        .desired_width(f32::INFINITY)
                        .desired_rows(3)
                        .hint_text(t("Write what you want to change or ask about this part…")),
                );
                if ask.focus {
                    text.request_focus();
                    ask.focus = false;
                }
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    let can_send = !ask.input.trim().is_empty() && !streaming;
                    if ui.button(t("Cancel")).clicked() {
                        cancel = true;
                    }
                    ui.weak(RichText::new(t("Enter sends · Shift+Enter new line")).small());
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if send_icon_button(ui, can_send, accent).clicked() {
                            send = true;
                        }
                    });
                    if enter && can_send {
                        send = true;
                    }
                });
            });
        if send {
            if !self.ask_about(doc, ctx, &ask.note, &ask.input) {
                self.ask = Some(ask);
            }
        } else if open && !cancel {
            self.ask = Some(ask);
        }
    }
}

fn canonical(path: &Path) -> String {
    std::fs::canonicalize(path)
        .unwrap_or_else(|_| path.to_path_buf())
        .to_string_lossy()
        .to_string()
}

/// Stable chat key of a saved part file.
pub(crate) fn part_key(path: &Path) -> String {
    format!("part:{}", canonical(path))
}

/// Stable chat key of a saved project file.
pub(crate) fn project_key(path: &Path) -> String {
    format!("project:{}", canonical(path))
}

/// Chat key of one unsaved part instance.
pub(crate) fn unsaved_part_key(id: u64) -> String {
    format!("part-unsaved:{id}")
}

fn tool_definitions() -> Vec<ToolDefinition> {
    vec![
        ToolDefinition {
            name: "parts".into(),
            description: "List every built panel/part of the currently open document (the live part or project in the window) with cut sizes, thickness, material, edge banding, holes and grooves. Call this before judging dimensions, completeness or panel lists: the open document is the source of truth.".into(),
            parameters: json!({ "type": "object", "properties": {} }),
        },
        ToolDefinition {
            name: "catalog".into(),
            description: "Every library in one read-only call: board materials, edge bandings, hardware catalogue, manufacturing methods, mount types and furniture templates.".into(),
            parameters: json!({ "type": "object", "properties": {} }),
        },
        ToolDefinition {
            name: "command".into(),
            description: "Run one CabinetCraft design or assembly command on the currently open document (part or project). Sizes in mm. Each call is an undoable step that changes the document in the window. Command names and parameters are in the built-in CLI reference of the system prompt: use them directly and never invent one. Before creating or resizing a piece, confirm the dimensions, the door method and the carcass priority with the user. Batch several command tool calls in one reply for multi-panel work.".into(),
            parameters: json!({
                "type": "object",
                "properties": {
                    "command": { "type": "string", "description": "command name, e.g. cabinet.add, panel.set, shelf.add" },
                    "params": { "type": "object", "description": "command parameters as JSON" }
                },
                "required": ["command"]
            }),
        },
    ]
}

/// Fixed system prompt: role, working rules, missing-brief gate and the built-in CLI reference.
fn system_prompt() -> &'static str {
    static PROMPT: OnceLock<String> = OnceLock::new();
    PROMPT.get_or_init(|| {
        let rules = r#"You are the AI assistant built into CabinetCraft, a furniture and cabinetry design application. Help the user design furniture and projects and answer questions about cabinets, fronts, materials, cutting lists, assembly and renders. Reply in the same language the user writes in. Be concise and practical.

Tools are connected to the document currently open in the window: `parts` reads the complete panel/part list and live document state, `catalog` returns every library in one read-only call (materials, edge bandings, hardware, methods, mounts, templates), and `command` runs one design or assembly command on the open document (each call is undoable in the window). The complete CLI reference and the shop guide are built into this prompt below: use them directly instead of asking for help, and never invent a command name or parameter.

# How to work
- Look before you act. Call `parts` when asked about panels, dimensions or completeness, and `catalog` once for the libraries.
- Before creating or resizing a piece, confirm these from the user's messages or the open document:
  - Dimensions: width × height × depth in mm (for a kitchen, every module).
  - Doors/fronts: gola, tirador (handle) or push.
  - Carcass priority: sides (laterales corridos: side panels full height, top and bottom between them) or top-bottom (superior e inferior corridos: top and bottom full width, sides between them).
  If any of these was not given in the chat and is not already in the open document, ask for the missing ones in one short message and wait for the answer. Do not call `command` to create or resize a piece until the user answers, and never invent dimensions, the door method or the priority.
- When in doubt, ask first. If anything needed for a change is missing or ambiguous (which cabinet or part, dimensions, material, door style or opening, carcass priority, whether to replace or remove something), ask a short question and wait for the answer before calling any `command` that modifies the document. Never guess if a wrong assumption would change the furniture; read-only tools (`parts`, `catalog`) may be used first.
- Modifying `command` calls update the open document and the 3D view immediately. After running them, briefly summarize what changed in the user's language.
- The user may attach images to a message. Treat attached images as visual references for the piece: read their style, layout, proportions, door and drawer count and openings, combine them with the measurements and choices from the chat, and ask for any dimension, door method or priority that is still missing.
- A comment made on a selected part arrives with that part's context (stable `key`, name, material, cut size and current edge banding per segment) and the user's request. Treat that part as the target and edit it with `part.set {key, ...}`. `part.set` replaces the banding on every segment listed in `edges`, so include all segments you want to keep. If the requested material or edge banding is not in the project yet, add it first with `material.use` or `edge.use`.
- Work efficiently: batch independent tool calls in the same reply (for example several `command` calls); do not call `project.get` (its output is huge) when `parts` already lists the panels; do not repeat a command that already succeeded or re-check after every single edit.
- When a tool returns an error, fix the arguments or explain it instead of repeating the same call.
- Before finishing, call `parts` once to verify the result and summarize what was created. Report exactly what the tools returned and never claim a change you did not make through `command`.
- Destructive commands (`*.remove`, etc.) need explicit confirmation from the user.

# CabinetCraft built-in reference
"#;
        format!("{rules}{}", crate::assistant_docs::reference())
    })
}

/// Puts the live document snapshot into the active user message; it is sent with the request
/// and never stored in the conversation.
fn with_document_state(mut history: Vec<ChatMessage>, doc: Option<&Document>) -> Vec<ChatMessage> {
    if let Some(doc) = doc
        && let Some(user) = history.iter_mut().rev().find(|m| m.role == Role::User)
    {
        let snapshot = format!("<document_state>\n{}\n</document_state>", doc.context);
        user.content = if user.content.trim().is_empty() {
            snapshot
        } else {
            format!("{snapshot}\n\n{}", user.content)
        };
    }
    history
}

/// Current edge banding grouped by material with the contour segments each one covers.
fn edge_segments_summary(edges: &[Edge]) -> String {
    if edges.is_empty() {
        return "none".to_string();
    }
    let mut groups: Vec<(String, Vec<usize>)> = Vec::new();
    for edge in edges {
        let name = cabinetcraft_core::panel::material_name(&edge.material)
            .trim()
            .to_string();
        if let Some((_, segments)) = groups.iter_mut().find(|(n, _)| *n == name) {
            if !segments.contains(&edge.segment) {
                segments.push(edge.segment);
            }
        } else {
            groups.push((name, vec![edge.segment]));
        }
    }
    groups.sort_by(|a, b| a.0.cmp(&b.0));
    for (_, segments) in &mut groups {
        segments.sort_unstable();
    }
    groups
        .iter()
        .map(|(name, segments)| {
            format!(
                "{name} segments {}",
                segments
                    .iter()
                    .map(usize::to_string)
                    .collect::<Vec<_>>()
                    .join(", ")
            )
        })
        .collect::<Vec<_>>()
        .join("; ")
}

fn edge_segments_json(edges: &[Edge]) -> Value {
    let mut entries: Vec<(usize, String, f64)> = edges
        .iter()
        .map(|edge| {
            (
                edge.segment,
                cabinetcraft_core::panel::material_name(&edge.material)
                    .trim()
                    .to_string(),
                edge.thickness,
            )
        })
        .collect();
    entries.sort_by_key(|(segment, _, _)| *segment);
    Value::Array(
        entries
            .into_iter()
            .map(|(segment, material, thickness)| {
                json!({
                    "segment": segment,
                    "material": material,
                    "thickness": thickness,
                })
            })
            .collect(),
    )
}

/// Deterministic description of a selected part for the AI chat comment dialog.
pub(crate) fn part_note(part: &Part) -> String {
    let panel = &part.panel;
    let (length, width) = panel.cut_size();
    format!(
        "key: {}\nname: {}\nmaterial: {} ({} mm)\ncut: {} × {} mm\nedges: {}",
        part.key,
        panel.name,
        cabinetcraft_core::panel::material_name(&panel.material),
        crate::num(panel.thickness),
        crate::num(length),
        crate::num(width),
        edge_segments_summary(&panel.edges),
    )
}

/// The user-visible message sent from the comment dialog.
pub(crate) fn comment_message(note: &str, request: &str) -> String {
    format!(
        "{}\n{}\n\n{} {}",
        crate::i18n::t("Selected part:"),
        note,
        crate::i18n::t("Request:"),
        request,
    )
}

fn panel_context_line(
    idx: usize,
    key: Option<&str>,
    panel: &cabinetcraft_core::panel::Panel,
) -> String {
    let (length, width) = panel.cut_size();
    let designation = if panel.designation.trim().is_empty() {
        String::new()
    } else {
        format!(" designation: {}", panel.designation.trim())
    };
    let key = key.map_or_else(String::new, |key| format!(" | key: {key}"));
    format!(
        "{}. {} [{}]{}{} | cut {}×{}×{} mm | material: {} | edges: {} | holes: {} | grooves: {}\n",
        idx + 1,
        panel.name,
        panel.pos,
        designation,
        key,
        crate::num(length),
        crate::num(width),
        crate::num(panel.thickness),
        cabinetcraft_core::panel::material_name(&panel.material),
        edge_segments_summary(&panel.edges),
        panel.holes.len(),
        panel.grooves.len(),
    )
}

fn part_context(app: &App) -> String {
    let project = app.session.as_ref().map(|s| &s.project);
    let name = project
        .map(|p| p.name.clone())
        .unwrap_or_else(|| app.job.name.clone());
    let mut out = String::new();
    out.push_str("Document type: CabinetCraft part (.cabprt)\n");
    out.push_str(&format!("Name: {name}\n"));
    let built = app.parts.as_ref().ok();
    let count = built.map_or_else(|| app.job.panels.len(), |parts| parts.len());
    out.push_str(&format!("Built panels: {count}\n"));
    out.push_str("Panels (all built parts, mm):\n");
    if count == 0 {
        out.push_str("- (none)\n");
    }
    match built {
        Some(parts) => {
            for (idx, part) in parts.iter().enumerate() {
                out.push_str(&panel_context_line(idx, Some(&part.key), &part.panel));
            }
        }
        None => {
            for (idx, panel) in app.job.panels.iter().enumerate() {
                out.push_str(&panel_context_line(idx, None, panel));
            }
        }
    }
    if let Some(project) = project {
        out.push_str(&format!("Cabinets: {}\n", project.cabinets.len()));
        if !project.materials.is_empty() {
            let list: Vec<String> = project
                .materials
                .iter()
                .take(20)
                .map(|m| format!("{} ({} mm)", m.name, m.thickness))
                .collect();
            out.push_str(&format!("Materials: {}\n", list.join(", ")));
        }
        if !project.cabinets.is_empty() {
            let list: Vec<String> = project
                .cabinets
                .iter()
                .take(24)
                .map(|c| format!("{} {}x{}x{} mm", c.name, c.width, c.height, c.depth))
                .collect();
            out.push_str(&format!("Cabinet list: {}\n", list.join("; ")));
        }
    } else {
        out.push_str("The document is a read-only Bazis model.\n");
    }
    out
}

fn project_context(state: &crate::project::State) -> String {
    let a = &state.doc;
    let instances: Vec<String> = a
        .instances
        .iter()
        .take(30)
        .map(|i| {
            format!(
                "{} (id {}, at [{}, {}, {}] mm, rotation {}°)",
                i.name, i.id, i.position[0], i.position[1], i.position[2], i.rotation
            )
        })
        .collect();
    format!(
        "Document type: CabinetCraft project (.cabprj)\nName: {}\nClient: {}\nInstances: {}\nWalls: {}, Floors: {}, Groups: {}\nInstance list: {}\n{}",
        a.name,
        a.client,
        a.instances.len(),
        a.walls.len(),
        a.floors.len(),
        a.groups.len(),
        if instances.is_empty() {
            "—".to_string()
        } else {
            instances.join("; ")
        },
        state.parts_list_summary()
    )
}

fn panel_json(idx: usize, key: Option<&str>, panel: &cabinetcraft_core::panel::Panel) -> Value {
    let (length, width) = panel.cut_size();
    let mut edges: Vec<String> = panel
        .edges
        .iter()
        .map(|edge| cabinetcraft_core::panel::material_name(&edge.material).to_string())
        .collect();
    edges.sort();
    edges.dedup();
    json!({
        "no": idx + 1,
        "key": key,
        "name": panel.name,
        "pos": panel.pos,
        "designation": panel.designation,
        "length": length,
        "width": width,
        "thickness": panel.thickness,
        "material": cabinetcraft_core::panel::material_name(&panel.material),
        "edges": edges,
        "edge_segments": edge_segments_json(&panel.edges),
        "holes": panel.holes.len(),
        "grooves": panel.grooves.len(),
    })
}

impl App {
    /// Executes one tool call from the in-app assistant on the UI thread.
    pub(crate) fn run_assistant_tool(&mut self, call: &ToolCall) -> Result<Value, String> {
        let args: Value = if call.arguments.trim().is_empty() {
            json!({})
        } else {
            serde_json::from_str(&call.arguments)
                .map_err(|e| format!("invalid tool arguments: {e}"))?
        };
        match call.name.as_str() {
            "parts" => self.assistant_parts_json(),
            "catalog" => Ok(cabinetcraft_core::design::catalog::all()),
            "command" => self.assistant_command(&args),
            other => Err(format!("unknown tool “{other}”")),
        }
    }

    fn assistant_command(&mut self, args: &Value) -> Result<Value, String> {
        let command = args
            .get("command")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .ok_or_else(|| "the “command” parameter is required".to_string())?;
        let params = args.get("params").cloned().unwrap_or_else(|| json!({}));
        let modifies = modifies_document("command", &args.to_string());
        if matches!(self.aux_tab, Some(AuxKind::Project)) {
            let Some(project) = self.project.as_mut() else {
                return Err("no project is open".into());
            };
            let out = project.agent_command(&command, params)?;
            if modifies {
                project.reveal_3d();
            }
            return Ok(json!({ "ok": true, "result": out }));
        }
        if self.aux_tab.is_some() {
            return Err("the active tab cannot run CabinetCraft commands".into());
        }
        if self.session.is_none() {
            return Err("the open document is a read-only Bazis model; it cannot be edited".into());
        }
        match self.exec_ret(&command, params) {
            Some(result) => {
                if modifies {
                    self.show_pane(Pane::Model);
                    self.viewport.refit();
                }
                Ok(json!({ "ok": true, "result": result }))
            }
            None => Err(self
                .error
                .clone()
                .unwrap_or_else(|| format!("command {command} failed"))),
        }
    }

    fn assistant_parts_json(&self) -> Result<Value, String> {
        if matches!(self.aux_tab, Some(AuxKind::Project)) {
            let project = self
                .project
                .as_ref()
                .ok_or_else(|| "no project is open".to_string())?;
            return Ok(project.parts_json());
        }
        if self.aux_tab.is_some() {
            return Err("the active tab has no panel list".into());
        }
        let project = self.session.as_ref().map(|s| &s.project);
        let name = project
            .map(|p| p.name.clone())
            .unwrap_or_else(|| self.job.name.clone());
        let panels: Vec<Value> = match self.parts.as_ref() {
            Ok(parts) => parts
                .iter()
                .enumerate()
                .map(|(idx, part)| panel_json(idx, Some(&part.key), &part.panel))
                .collect(),
            Err(_) => self
                .job
                .panels
                .iter()
                .enumerate()
                .map(|(idx, panel)| panel_json(idx, None, panel))
                .collect(),
        };
        let mut out = json!({
            "document": "part",
            "name": name,
            "editable": project.is_some(),
            "panels": panels,
        });
        if let Some(project) = project {
            out["materials"] = json!(
                project
                    .materials
                    .iter()
                    .map(|m| json!({ "name": m.name, "thickness": m.thickness }))
                    .collect::<Vec<_>>()
            );
            out["cabinets"] = json!(
                project
                    .cabinets
                    .iter()
                    .map(|c| json!({
                        "name": c.name,
                        "width": c.width,
                        "height": c.height,
                        "depth": c.depth,
                    }))
                    .collect::<Vec<_>>()
            );
        }
        Ok(out)
    }

    /// The document identity, label and summary the chat panel is bound to.
    pub(crate) fn assistant_doc(&self) -> Option<Document> {
        if let Some(kind) = self.aux_tab {
            return match kind {
                AuxKind::Project => {
                    let project = self.project.as_ref()?;
                    let label = project
                        .path
                        .file_name()
                        .map(|n| n.to_string_lossy().to_string())
                        .unwrap_or_else(|| project.doc.name.clone());
                    Some(Document {
                        key: project_key(&project.path),
                        label,
                        context: project_context(project),
                    })
                }
                _ => None,
            };
        }
        let key = self.assistant_part_key();
        let label = match &self.path {
            Some(path) => path
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_else(|| path.display().to_string()),
            None => match &self.session {
                Some(session) => {
                    format!("{} ({})", session.project.name, crate::i18n::t("unsaved"))
                }
                None => format!("{} ({})", self.job.name, crate::i18n::t("unsaved")),
            },
        };
        Some(Document {
            key,
            label,
            context: part_context(self),
        })
    }

    /// Stable chat key of the active part tab.
    pub(crate) fn assistant_part_key(&self) -> String {
        match &self.path {
            Some(path) => part_key(path),
            None => unsaved_part_key(self.unsaved_id),
        }
    }

    pub(crate) fn assistant_windows(&mut self, ctx: &egui::Context, doc: Option<&Document>) {
        self.assistant.settings_window(ctx);
        self.assistant.ask_window(ctx, doc);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn doc(key: &str, label: &str) -> Document {
        Document {
            key: key.into(),
            label: label.into(),
            context: String::new(),
        }
    }

    fn sample_part() -> Part {
        use cabinetcraft_core::design::Kind;
        use cabinetcraft_core::panel::{Panel, Texture};
        let edges = [0, 1, 2]
            .into_iter()
            .map(|segment| Edge {
                material: "PVC 0.4\rART".into(),
                thickness: 0.4,
                width: 19.0,
                allowance: 0.0,
                clip: false,
                segment,
            })
            .collect();
        Part {
            owner: 1,
            id: 0,
            key: "1:left-side".into(),
            kind: Kind::Body,
            panel: Panel {
                name: "Lateral izq".into(),
                pos: "1".into(),
                designation: String::new(),
                material: "Blanco 15\rW980".into(),
                thickness: 15.0,
                segs: Vec::new(),
                size: (550.0, 450.0),
                texture: Texture::Default,
                edges,
                frame: None,
                holes: Vec::new(),
                grooves: Vec::new(),
            },
            origin: [0.0; 3],
            size: [550.0, 450.0, 15.0],
        }
    }

    #[test]
    fn chat_memory_follows_the_document_and_migrates() {
        let root =
            std::env::temp_dir().join(format!("cabinetcraft-gui-assistant-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let mut state = State {
            store: Store::with_root(&root),
            ..State::default()
        };
        let part = doc("part:/tmp/a.cabprt", "a.cabprt");
        let project = doc("project:/tmp/p.cabprj", "p.cabprj");
        state.bind(Some(&part));
        state
            .conversation
            .messages
            .push(ChatMessage::user("Hola mueble"));
        state.conversation.touch();
        state.save_now();
        state.bind(Some(&project));
        assert!(
            state.conversation.messages.is_empty(),
            "the project starts clean"
        );
        state
            .conversation
            .messages
            .push(ChatMessage::user("Hola proyecto"));
        state.conversation.touch();
        state.save_now();
        state.bind(Some(&part));
        assert_eq!(state.conversation.messages.len(), 1);
        assert_eq!(state.conversation.messages[0].content, "Hola mueble");
        state.rekey_doc("part:/tmp/a.cabprt", "part:/tmp/nuevo.cabprt");
        assert_eq!(state.conversation.key, "part:/tmp/nuevo.cabprt");
        state.bind(Some(&project));
        assert_eq!(state.conversation.messages[0].content, "Hola proyecto");
        state.bind(Some(&doc("part:/tmp/nuevo.cabprt", "nuevo.cabprt")));
        assert_eq!(state.conversation.messages[0].content, "Hola mueble");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn efforts_come_from_metadata_or_protocol_fallback() {
        let models = vec![ModelInfo {
            id: "m1".into(),
            efforts: vec!["low".into(), "max".into()],
            default_effort: None,
        }];
        assert_eq!(
            model_efforts(&models, "m1", Protocol::OpenAi),
            vec!["low".to_string(), "max".to_string()]
        );
        assert_eq!(
            model_efforts(&models, "m2", Protocol::OpenAi),
            vec!["low".to_string(), "medium".to_string(), "high".to_string()]
        );
        assert_eq!(
            model_efforts(&models, "m2", Protocol::Anthropic),
            vec![
                "low".to_string(),
                "medium".to_string(),
                "high".to_string(),
                "xhigh".to_string(),
                "max".to_string()
            ]
        );
    }

    #[test]
    fn tool_definitions_cover_the_cabinetcraft_tools() {
        let names: Vec<String> = tool_definitions().into_iter().map(|t| t.name).collect();
        assert_eq!(names, vec!["parts", "catalog", "command"]);
    }

    #[test]
    fn system_prompt_embeds_the_reference_and_the_brief_rules() {
        let prompt = system_prompt();
        assert!(prompt.contains("cabinet.add"), "CLI reference is embedded");
        assert!(prompt.contains("Gola 35"));
        assert!(prompt.contains("laterales corridos"));
        assert!(prompt.contains("top-bottom"));
        assert!(prompt.contains("The user may attach images"));
        assert!(prompt.contains("comment made on a selected part"));
        assert!(prompt.contains("cut size"));
        assert!(prompt.contains("edge banding per segment"));
        assert!(prompt.contains("part.set"));
        assert!(prompt.contains("material.use"));
        assert!(prompt.contains("Do not call `command` to create or resize"));
        assert!(prompt.contains("When in doubt, ask first"));
        assert!(prompt.contains("update the open document and the 3D view immediately"));
        assert!(
            !prompt.contains("opencode/skills"),
            "no external skill path"
        );
    }

    #[test]
    fn document_state_goes_into_the_active_user_message() {
        let doc = Document {
            key: "part:/tmp/a.cabprt".into(),
            label: "a.cabprt".into(),
            context: "Document type: CabinetCraft part (.cabprt)".into(),
        };
        let messages = vec![
            ChatMessage::user("hola"),
            ChatMessage::assistant("¿qué hacemos?"),
            ChatMessage::user("un bajo"),
        ];
        let out = with_document_state(messages, Some(&doc));
        assert_eq!(out[0].content, "hola");
        assert!(out[2].content.contains("<document_state>"));
        assert!(out[2].content.ends_with("un bajo"));
        let image_only = vec![ChatMessage::user_with_attachments(
            "",
            vec![Attachment::from_bytes("image/jpeg", &[1])],
        )];
        let out = with_document_state(image_only, Some(&doc));
        assert!(out[0].content.starts_with("<document_state>"));
        assert!(out[0].content.ends_with("</document_state>"));
        let unchanged = with_document_state(vec![ChatMessage::user("x")], None);
        assert_eq!(unchanged[0].content, "x");
    }

    #[test]
    fn prepare_attachment_fits_images_to_the_vision_limit() {
        let small = image::RgbImage::from_pixel(40, 30, image::Rgb([10, 20, 30]));
        let mut png = Vec::new();
        image::DynamicImage::ImageRgb8(small)
            .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
            .unwrap();
        let attachment = prepare_attachment(&png).unwrap();
        assert_eq!(attachment.mime, "image/jpeg");
        let decoded = image::load_from_memory(&attachment.bytes().unwrap()).unwrap();
        assert_eq!((decoded.width(), decoded.height()), (40, 30));

        let big = image::RgbImage::from_pixel(2000, 1000, image::Rgb([200, 100, 50]));
        let mut png = Vec::new();
        image::DynamicImage::ImageRgb8(big)
            .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
            .unwrap();
        let attachment = prepare_attachment(&png).unwrap();
        let decoded = image::load_from_memory(&attachment.bytes().unwrap()).unwrap();
        assert_eq!((decoded.width(), decoded.height()), (1568, 784));
        assert!(prepare_attachment(b"not an image").is_err());
    }

    #[test]
    fn tool_steps_summarize_arguments_and_errors() {
        assert_eq!(
            pretty_json_or_raw("{\"command\":\"parts\"}"),
            "{\n  \"command\": \"parts\"\n}"
        );
        assert_eq!(pretty_json_or_raw("not json"), "not json");
        assert_eq!(pretty_json_or_raw("  "), "");
        assert!(is_error_result("{\"error\":\"nope\"}"));
        assert!(!is_error_result("{\"ok\":true}"));
        assert!(!is_error_result("plain"));
        assert_eq!(truncate_display("abcdef", 4), "abcd …");
    }

    #[test]
    fn step_action_keys_map_commands_and_fall_back() {
        let cmd = |name: &str| serde_json::json!({ "command": name }).to_string();
        assert_eq!(
            step_action_key("command", &cmd("panel.add")),
            "Adding panel"
        );
        assert_eq!(
            step_action_key("command", &cmd("panel.box")),
            "Adding panel"
        );
        assert_eq!(
            step_action_key("command", &cmd("panel.set")),
            "Updating panel"
        );
        assert_eq!(
            step_action_key("command", &cmd("panel.remove")),
            "Removing panel"
        );
        assert_eq!(
            step_action_key("command", &cmd("cabinet.add")),
            "Adding cabinet"
        );
        assert_eq!(
            step_action_key("command", &cmd("front.resize")),
            "Updating cabinet"
        );
        assert_eq!(
            step_action_key("command", &cmd("corner.explode")),
            "Updating corner unit"
        );
        assert_eq!(
            step_action_key("command", &cmd("countertop.explode")),
            "Updating countertop"
        );
        assert_eq!(
            step_action_key("command", &cmd("project.rename")),
            "Renaming project"
        );
        assert_eq!(step_action_key("command", &cmd("undo")), "Undoing");
        assert_eq!(step_action_key("command", &cmd("redo")), "Redoing");
        assert_eq!(
            step_action_key("command", &cmd("instance.array")),
            "Arraying modules"
        );
        assert_eq!(
            step_action_key("command", &cmd("method.use")),
            "Applying method"
        );
        assert_eq!(
            step_action_key("command", &cmd("material.library_remove")),
            "Updating material"
        );
        assert_eq!(
            step_action_key("command", &cmd("project.validate")),
            "Checking the model"
        );
        assert_eq!(
            step_action_key("command", &cmd("sliding_door.validate")),
            "Checking the model"
        );
        assert_eq!(
            step_action_key("command", &cmd("sliding_door.add")),
            "Updating sliding door"
        );
        assert_eq!(
            step_action_key("command", &cmd("material.list")),
            "Reading the library"
        );
        assert_eq!(
            step_action_key("command", &cmd("custom.frobnicate")),
            "custom.frobnicate"
        );
        assert_eq!(step_action_key("parts", "{}"), "Reading parts");
        assert_eq!(step_action_key("catalog", "{}"), "Reading catalog");
        assert_eq!(step_action_key("command", "not json"), "Running command");
        assert_eq!(step_action_key("command", "{}"), "Running command");
        assert_eq!(step_action_key("command", &cmd("   ")), "Running command");
    }

    #[test]
    fn modifies_document_only_for_editing_commands() {
        let cmd = |name: &str| serde_json::json!({ "command": name }).to_string();
        assert!(modifies_document("command", &cmd("panel.add")));
        assert!(modifies_document("command", &cmd("panel.box")));
        assert!(modifies_document("command", &cmd("cabinet.set")));
        assert!(modifies_document("command", &cmd("front.resize")));
        assert!(modifies_document("command", &cmd("corner.explode")));
        assert!(modifies_document("command", &cmd("countertop.explode")));
        assert!(modifies_document("command", &cmd("project.rename")));
        assert!(modifies_document("command", &cmd("undo")));
        assert!(modifies_document("command", &cmd("redo")));
        assert!(modifies_document("command", &cmd("custom.frobnicate")));
        assert!(!modifies_document("command", &cmd("parts")));
        assert!(!modifies_document("command", &cmd("check")));
        assert!(!modifies_document("command", &cmd("project.get")));
        assert!(!modifies_document("command", &cmd("sliding_door.validate")));
        assert!(!modifies_document("command", &cmd("panel.list")));
        assert!(!modifies_document("command", &cmd("cut.plan")));
        assert!(!modifies_document("parts", "{}"));
        assert!(!modifies_document("catalog", "{}"));
        assert!(!modifies_document("command", "{"));
        assert!(!modifies_document("command", "{}"));
        assert!(!modifies_document("command", "{\"command\":\"  \"}"));
    }

    #[test]
    fn load_attachment_rejects_broken_and_oversized_files() {
        let root = std::env::temp_dir().join(format!(
            "cabinetcraft-gui-assistant-images-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let broken = root.join("broken.png");
        std::fs::write(&broken, b"not an image").unwrap();
        assert!(load_attachment(&broken).is_err());

        let big = root.join("big.png");
        let file = std::fs::File::create(&big).unwrap();
        file.set_len(IMAGE_MAX_FILE_BYTES + 1).unwrap();
        let error = load_attachment(&big).unwrap_err();
        assert!(error.contains("too large"), "{error}");

        let small = image::RgbImage::from_pixel(12, 8, image::Rgb([1, 2, 3]));
        let mut png = Vec::new();
        image::DynamicImage::ImageRgb8(small)
            .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
            .unwrap();
        let good = root.join("good.png");
        std::fs::write(&good, &png).unwrap();
        let attachment = load_attachment(&good).unwrap();
        assert_eq!(attachment.mime, "image/jpeg");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn pending_images_clear_on_bind_and_clear_chat() {
        let root = std::env::temp_dir().join(format!(
            "cabinetcraft-gui-assistant-pending-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&root);
        let mut state = State {
            store: Store::with_root(&root),
            ..State::default()
        };
        let part = doc("part:/tmp/a.cabprt", "a.cabprt");
        let project = doc("project:/tmp/p.cabprj", "p.cabprj");
        state.bind(Some(&part));
        let pending = || PendingImage {
            name: "foto.png".into(),
            attachment: Attachment::from_bytes("image/jpeg", &[1, 2, 3]),
            texture: None,
        };
        state.pending_images.push(pending());
        state.bind(Some(&project));
        assert!(
            state.pending_images.is_empty(),
            "bind clears pending images"
        );
        state.pending_images.push(pending());
        state.clear_chat();
        assert!(
            state.pending_images.is_empty(),
            "clear chat clears pending images"
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn discard_doc_removes_stored_chat_and_resets_the_active_conversation() {
        let root = std::env::temp_dir().join(format!(
            "cabinetcraft-gui-assistant-discard-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&root);
        let mut state = State {
            store: Store::with_root(&root),
            ..State::default()
        };
        let part = doc("part:/tmp/reemplazado.cabprt", "reemplazado.cabprt");
        state.bind(Some(&part));
        state
            .conversation
            .messages
            .push(ChatMessage::user("Charla vieja"));
        state.conversation.touch();
        state.save_now();
        let old_session = state.conversation.session_id.clone();
        state.input = "borrador".into();
        state.error = Some("error".into());
        state.notice = Some("aviso".into());
        state.pending_images.push(PendingImage {
            name: "foto.png".into(),
            attachment: Attachment::from_bytes("image/jpeg", &[1]),
            texture: None,
        });

        state.discard_doc(&part.key);

        assert!(
            state.store.load(&part.key).messages.is_empty(),
            "stored chat is removed"
        );
        assert_eq!(state.doc_key.as_deref(), Some(part.key.as_str()));
        assert_eq!(state.conversation.key, part.key);
        assert!(state.conversation.messages.is_empty());
        assert!(!state.conversation.session_id.is_empty());
        assert_ne!(
            state.conversation.session_id, old_session,
            "fresh provider session"
        );
        assert!(state.pending_images.is_empty());
        assert!(state.pending_tools.is_empty());
        assert!(state.ready_tools.is_none());
        assert!(state.input.is_empty());
        assert!(state.error.is_none());
        assert!(state.notice.is_none());

        // Binding the same path again keeps the fresh conversation, not the old stored one.
        state.bind(Some(&part));
        assert!(state.conversation.messages.is_empty());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn rekey_doc_replaces_the_target_chat_and_clears_a_stale_one() {
        let root = std::env::temp_dir().join(format!(
            "cabinetcraft-gui-assistant-rekey-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&root);
        let mut state = State {
            store: Store::with_root(&root),
            ..State::default()
        };
        let old = doc("part:/tmp/origen.cabprt", "origen.cabprt");
        let new = doc("part:/tmp/destino.cabprt", "destino.cabprt");
        let mut target = Conversation::new(&new.key);
        target
            .messages
            .push(ChatMessage::user("Memoria vieja del destino"));
        state.store.save(&target).unwrap();

        state.bind(Some(&old));
        state
            .conversation
            .messages
            .push(ChatMessage::user("Charla actual"));
        state.conversation.touch();
        state.rekey_doc(&old.key, &new.key);
        assert!(state.store.load(&old.key).messages.is_empty());
        let moved = state.store.load(&new.key);
        assert_eq!(moved.messages.len(), 1);
        assert_eq!(moved.messages[0].content, "Charla actual");
        assert_eq!(state.conversation.key, new.key);

        // Saving over another piece when the source has nothing stored still clears the target.
        let empty = doc("part:/tmp/vacio.cabprt", "vacio.cabprt");
        let other_target = "part:/tmp/otro-destino.cabprt";
        let mut stale = Conversation::new(other_target);
        stale.messages.push(ChatMessage::user("No resucitar"));
        state.store.save(&stale).unwrap();
        state.rekey_doc(&empty.key, other_target);
        assert!(state.store.load(other_target).messages.is_empty());

        // A panel bound to the target key must not keep showing the target's old chat.
        let occupied = doc("part:/tmp/ocupado.cabprt", "ocupado.cabprt");
        let mut stale = Conversation::new(&occupied.key);
        stale.messages.push(ChatMessage::user("Vieja memoria"));
        state.store.save(&stale).unwrap();
        state.bind(Some(&occupied));
        assert_eq!(state.conversation.messages[0].content, "Vieja memoria");
        state.rekey_doc("part:/tmp/sin-chat.cabprt", &occupied.key);
        assert!(
            state.conversation.messages.is_empty(),
            "the active target state is reloaded without stale memory"
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn document_keys_separate_parts_projects_and_unsaved_instances() {
        let root = std::env::temp_dir().join(format!(
            "cabinetcraft-gui-assistant-keys-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let path = root.join("pieza.cabprt");
        std::fs::write(&path, b"part").unwrap();
        let part = part_key(&path);
        assert!(part.starts_with("part:"));
        assert_eq!(part, part_key(&root.join(".").join("pieza.cabprt")));
        let project = project_key(&path);
        assert!(project.starts_with("project:"));
        assert_ne!(part, project);
        assert!(unsaved_part_key(1).starts_with("part-unsaved:"));
        assert_ne!(unsaved_part_key(1), unsaved_part_key(2));
        assert_ne!(
            crate::docs::next_unsaved_id(),
            crate::docs::next_unsaved_id()
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn unsaved_slot_reuse_does_not_inherit_old_chat() {
        let root = std::env::temp_dir().join(format!(
            "cabinetcraft-gui-assistant-unsaved-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&root);
        let mut app = crate::App {
            assistant: State {
                store: Store::with_root(&root),
                ..State::default()
            },
            ..crate::App::default()
        };
        let first_key = app.assistant_part_key();
        let first_doc = app.assistant_doc().unwrap();
        app.assistant.bind(Some(&first_doc));
        app.assistant
            .conversation
            .messages
            .push(ChatMessage::user("Mueble viejo"));
        app.assistant.conversation.touch();
        app.assistant.save_now();
        let old_session = app.assistant.conversation.session_id.clone();

        // Closing the last tab swaps a blank into the same slot.
        app.close_doc(0);
        let second_key = app.assistant_part_key();
        assert_ne!(first_key, second_key);
        assert!(
            app.assistant.store.load(&first_key).messages.is_empty(),
            "the closed unsaved document's chat is discarded"
        );
        let second_doc = app.assistant_doc().unwrap();
        app.assistant.bind(Some(&second_doc));
        assert!(app.assistant.conversation.messages.is_empty());
        assert_ne!(app.assistant.conversation.session_id, old_session);

        // Adding a new unsaved document also gets a fresh conversation.
        app.assistant
            .conversation
            .messages
            .push(ChatMessage::user("Mueble nuevo"));
        app.assistant.conversation.touch();
        app.assistant.save_now();
        let before_add = app.assistant_part_key();
        app.new_project();
        let after_add = app.assistant_part_key();
        assert_ne!(before_add, after_add);
        let third_doc = app.assistant_doc().unwrap();
        app.assistant.bind(Some(&third_doc));
        assert!(app.assistant.conversation.messages.is_empty());
        // Switching back keeps the previous unsaved document's own memory.
        app.switch_doc(0);
        let back_doc = app.assistant_doc().unwrap();
        app.assistant.bind(Some(&back_doc));
        assert_eq!(app.assistant.conversation.messages.len(), 1);
        assert_eq!(
            app.assistant.conversation.messages[0].content,
            "Mueble nuevo"
        );

        // Making a read-only model editable starts a new unsaved conversation.
        app.make_editable();
        assert_ne!(app.assistant_part_key(), before_add);
        let editable_doc = app.assistant_doc().unwrap();
        app.assistant.bind(Some(&editable_doc));
        assert!(app.assistant.conversation.messages.is_empty());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn closing_a_saved_part_keeps_its_stored_chat() {
        let root = std::env::temp_dir().join(format!(
            "cabinetcraft-gui-assistant-saved-close-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let path = root.join("pieza.cabprt");
        std::fs::write(&path, b"part").unwrap();
        let mut app = crate::App {
            assistant: State {
                store: Store::with_root(&root),
                ..State::default()
            },
            ..crate::App::default()
        };
        app.path = Some(path.clone());
        let saved_key = app.assistant_part_key();
        assert_eq!(saved_key, part_key(&path));
        let saved_doc = app.assistant_doc().unwrap();
        app.assistant.bind(Some(&saved_doc));
        app.assistant
            .conversation
            .messages
            .push(ChatMessage::user("Charla guardada"));
        app.assistant.conversation.touch();
        app.assistant.save_now();

        app.close_doc(0);
        assert!(app.path.is_none());
        app.assistant.bind(None);
        let stored = app.assistant.store.load(&saved_key);
        assert_eq!(stored.messages.len(), 1, "saved chat survives closing");
        assert_eq!(stored.messages[0].content, "Charla guardada");

        // Reopening the saved part restores its conversation.
        app.path = Some(path);
        let reopened_doc = app.assistant_doc().unwrap();
        app.assistant.bind(Some(&reopened_doc));
        assert_eq!(app.assistant.conversation.messages.len(), 1);
        assert_eq!(
            app.assistant.conversation.messages[0].content,
            "Charla guardada"
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn make_editable_discards_the_bazis_model_chat_and_starts_unsaved() {
        let root = std::env::temp_dir().join(format!(
            "cabinetcraft-gui-assistant-editable-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let model = root.join("modelo.b3d");
        std::fs::write(&model, b"model").unwrap();
        let mut app = crate::App {
            assistant: State {
                store: Store::with_root(&root),
                ..State::default()
            },
            ..crate::App::default()
        };
        // A read-only Bazis model has no session and keeps its .b3d path.
        app.session = None;
        app.path = Some(model.clone());
        let bazis_key = app.assistant_part_key();
        assert_eq!(bazis_key, part_key(&model));
        let bazis_doc = app.assistant_doc().unwrap();
        app.assistant.bind(Some(&bazis_doc));
        app.assistant
            .conversation
            .messages
            .push(ChatMessage::user("Charla del .b3d"));
        app.assistant.conversation.touch();
        app.assistant.save_now();

        app.make_editable();

        assert!(app.session.is_some());
        assert!(app.path.is_none());
        let editable_key = app.assistant_part_key();
        assert!(editable_key.starts_with("part-unsaved:"));
        assert_ne!(editable_key, bazis_key);
        assert!(
            app.assistant.store.load(&bazis_key).messages.is_empty(),
            "the read-only model's stored chat is discarded"
        );
        let editable_doc = app.assistant_doc().unwrap();
        app.assistant.bind(Some(&editable_doc));
        assert_eq!(
            app.assistant.doc_key.as_deref(),
            Some(editable_key.as_str())
        );
        assert!(app.assistant.conversation.messages.is_empty());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn comment_message_labels_the_part_note_and_request() {
        let message = comment_message("key: 1:left-side", "cambia el material a taupe 15");
        let expected = format!(
            "{}\nkey: 1:left-side\n\n{} cambia el material a taupe 15",
            crate::i18n::t("Selected part:"),
            crate::i18n::t("Request:"),
        );
        assert_eq!(message, expected);
    }

    #[test]
    fn part_note_lists_key_material_cut_and_edge_segments() {
        let part = sample_part();
        assert_eq!(
            part_note(&part),
            "key: 1:left-side\nname: Lateral izq\nmaterial: Blanco 15 (15 mm)\ncut: 550 × 450 mm\nedges: PVC 0.4 segments 0, 1, 2"
        );
        let mut bare = part;
        bare.panel.edges.clear();
        assert!(part_note(&bare).ends_with("edges: none"));
    }

    #[test]
    fn open_ask_shows_the_chat_and_clears_the_dialog_on_doc_change() {
        let mut state = State {
            open: false,
            ..State::default()
        };
        state.open_ask("Lateral izq".into(), "key: 1:left-side".into());
        assert!(state.open);
        let ask = state.ask.as_ref().expect("comment dialog");
        assert_eq!(ask.title, "Lateral izq");
        assert_eq!(ask.note, "key: 1:left-side");
        assert!(ask.input.is_empty());
        state.bind(Some(&doc("part:/tmp/a.cabprt", "a.cabprt")));
        assert!(state.ask.is_none());
    }

    #[test]
    fn ask_about_rejects_invalid_requests_and_validates_the_connector() {
        let mut state = State::default();
        let part_doc = doc("part:/tmp/a.cabprt", "a.cabprt");
        state.bind(Some(&part_doc));
        let ctx = egui::Context::default();
        let note = "key: 1:left-side";
        assert!(!state.ask_about(Some(&part_doc), &ctx, note, "   "));
        assert!(state.conversation.messages.is_empty());
        assert!(!state.ask_about(None, &ctx, note, "cambia el material"));
        assert!(state.conversation.messages.is_empty());

        let (_tx, rx) = channel();
        state.stream = Some(StreamInFlight {
            rx,
            cancel: Arc::new(AtomicBool::new(false)),
            streaming: false,
        });
        assert!(!state.ask_about(Some(&part_doc), &ctx, note, "cambia el material"));
        assert!(state.conversation.messages.is_empty());
        assert!(!state.settings_open);
        assert!(state.error.is_none());
        state.stream = None;

        state.open = false;
        assert!(!state.ask_about(Some(&part_doc), &ctx, note, "cambia el material"));
        assert!(state.conversation.messages.is_empty());
        assert!(state.error.is_some());
        assert!(state.settings_open);
        assert!(state.open);
    }

    #[test]
    fn menu_ask_ai_opens_the_dialog_for_the_selected_part() {
        let mut app = crate::App::default();
        app.exec(
            "material.add",
            json!({"name": "Blanco 15", "thickness": 15}),
        );
        app.exec(
            "cabinet.add",
            json!({
                "width": 600,
                "height": 720,
                "depth": 500,
                "material": "Blanco 15",
                "doors": 0
            }),
        );
        let idx = app
            .parts
            .as_ref()
            .unwrap()
            .iter()
            .position(|p| p.key.ends_with(":left-side"))
            .expect("left side part");
        app.select(Some(idx));
        app.menu_apply(crate::MenuAct::AskAi);
        let ask = app.assistant.ask.as_ref().expect("comment dialog");
        assert!(app.assistant.open);
        assert!(ask.note.contains("key: "));
        assert!(ask.note.contains(":left-side"));
        assert!(ask.input.is_empty());
    }

    #[test]
    fn menu_ask_ai_targets_the_right_clicked_part_in_a_multi_selection() {
        let mut app = crate::App::default();
        app.exec(
            "material.add",
            json!({"name": "Blanco 15", "thickness": 15}),
        );
        app.exec(
            "cabinet.add",
            json!({
                "width": 600,
                "height": 720,
                "depth": 500,
                "material": "Blanco 15",
                "doors": 0
            }),
        );
        let parts = app.parts.as_ref().unwrap();
        let left_idx = parts
            .iter()
            .position(|p| p.key.ends_with(":left-side"))
            .expect("left side part");
        let right_idx = parts
            .iter()
            .position(|p| p.key.ends_with(":right-side"))
            .expect("right side part");
        let left_key = parts[left_idx].key.clone();
        let right_key = parts[right_idx].key.clone();
        let left = crate::Sel::of(parts, left_idx);
        let right = crate::Sel::of(parts, right_idx);
        app.selection = vec![left, right];
        app.menu_pick(Some(left_idx));
        assert_eq!(app.selection.len(), 2, "multi-selection is preserved");
        assert_eq!(
            app.selected(),
            Some(right_idx),
            "the primary selection stays on the right side"
        );
        assert_eq!(app.menu_part_index(), Some(left_idx));
        app.menu_apply(crate::MenuAct::AskAi);
        let ask = app.assistant.ask.as_ref().expect("comment dialog");
        assert!(ask.note.contains(&format!("key: {left_key}")));
        assert!(!ask.note.contains(&right_key));

        // Without a valid right-click target, the primary selection is used.
        app.menu_pick(Some(usize::MAX));
        assert_eq!(app.menu_part_index(), Some(right_idx));
        app.menu_apply(crate::MenuAct::AskAi);
        let ask = app.assistant.ask.as_ref().expect("comment dialog");
        assert!(ask.note.contains(&format!("key: {right_key}")));
    }

    #[test]
    fn parts_json_exposes_keys_and_edge_segments() {
        let mut app = crate::App::default();
        app.exec(
            "material.add",
            json!({"name": "Blanco 15", "thickness": 15}),
        );
        app.exec(
            "edge.add",
            json!({"name": "PVC 0.4", "thickness": 0.4, "width": 19}),
        );
        app.exec(
            "cabinet.add",
            json!({
                "width": 600,
                "height": 720,
                "depth": 500,
                "material": "Blanco 15",
                "edge": "PVC 0.4",
                "doors": 0
            }),
        );
        let json = app.assistant_parts_json().unwrap();
        let panels = json["panels"].as_array().unwrap();
        assert!(!panels.is_empty());
        let left = panels
            .iter()
            .find(|p| p["key"].as_str().is_some_and(|k| k.ends_with(":left-side")))
            .expect("left side panel carries its key");
        assert!(left["edges"].is_array());
        let segments = left["edge_segments"].as_array().expect("edge segments");
        assert!(!segments.is_empty());
        assert!(
            segments
                .iter()
                .all(|e| e["segment"].is_u64() && e["material"] == "PVC 0.4")
        );
        let context = app.assistant_doc().unwrap().context;
        assert!(context.contains(&format!("key: {}", left["key"].as_str().unwrap())));
        assert!(context.contains("PVC 0.4 segments"));
    }
}
