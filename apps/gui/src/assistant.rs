//! AI chat panel (right side) and AI settings window.
//!
//! The panel is bound to the active document: a part (.cabprt) or a project (.cabprj). Each
//! document has its own persisted conversation; switching tabs loads the matching history.

use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::time::Duration;

use cabinetcraft_assistant::chat::{
    self, ChatMessage, ModelInfo, Role, StreamEvent, ToolCall, ToolDefinition,
};
use cabinetcraft_assistant::config::{Config, Connector, Protocol, presets};
use cabinetcraft_assistant::store::{Conversation, HISTORY_LIMIT, Store};
use eframe::egui::{self, Color32, RichText};
use serde_json::{Value, json};

use crate::{App, AuxKind};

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

/// Maximum tool-call rounds for one user message.
const MAX_TOOL_ROUNDS: usize = 32;

struct TestInFlight {
    rx: Receiver<Result<String, String>>,
    connector: String,
}

pub(crate) struct State {
    pub open: bool,
    pub settings_open: bool,
    config: Config,
    store: Store,
    doc_key: Option<String>,
    conversation: Conversation,
    input: String,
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
    /// Tool rounds used by the current user message.
    tool_rounds: usize,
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
            tool_rounds: 0,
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

fn chat_bubble(ui: &mut egui::Ui, message: &ChatMessage, accent: Color32) {
    let t = crate::i18n::t;
    let is_user = message.role == Role::User;
    let max_w = (ui.available_width() * 0.90).max(140.0);
    let draw = |ui: &mut egui::Ui| {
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
                if message.content.is_empty() && !is_user {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.weak(t("Thinking…"));
                    });
                } else {
                    ui.add(egui::Label::new(RichText::new(&message.content).size(13.5)).wrap());
                }
            });
    };
    if is_user {
        ui.with_layout(egui::Layout::right_to_left(egui::Align::TOP), draw);
    } else {
        draw(ui);
    }
}

impl State {
    pub(crate) fn open_settings(&mut self) {
        self.settings_open = true;
        if self.settings_selected.is_none() {
            self.settings_selected = self.config.active_connector().map(|c| c.id.clone());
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
        self.pending_tools.clear();
        self.ready_tools = None;
        self.tool_rounds = 0;
    }

    /// Moves the conversation when the part gets a new file path.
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
    }

    fn send(&mut self, doc: Option<&Document>, ctx: &egui::Context) {
        if self.stream.is_some() {
            return;
        }
        let text = self.input.trim().to_string();
        if text.is_empty() {
            return;
        }
        let Some(connector) = self.config.active_connector().cloned() else {
            self.error = Some(crate::i18n::t("Configure an AI connector first"));
            self.open_settings();
            return;
        };
        if connector.missing_token() {
            self.error = Some(crate::i18n::t(format!(
                "The connector “{}” needs an API token",
                connector.name
            )));
            self.settings_selected = Some(connector.id.clone());
            self.focus_token = true;
            self.open_settings();
            return;
        }
        if let Err(e) = connector.validate() {
            self.error = Some(e);
            self.open_settings();
            return;
        }
        self.error = None;
        self.notice = None;
        self.pending_tools.clear();
        self.ready_tools = None;
        self.tool_rounds = 0;
        self.conversation.messages.push(ChatMessage::user(text));
        self.input.clear();
        self.conversation.touch();
        self.save_now();
        self.start_stream(connector, doc, ctx);
    }

    /// Starts one streamed model round with the current conversation and the CabinetCraft tools.
    fn start_stream(&mut self, connector: Connector, doc: Option<&Document>, ctx: &egui::Context) {
        let mut request = vec![ChatMessage::system(system_prompt(doc))];
        request.extend(self.conversation.request_history(HISTORY_LIMIT));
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

    /// Records tool results and asks the model to continue, bounded by `MAX_TOOL_ROUNDS`.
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
        self.tool_rounds += 1;
        if self.tool_rounds >= MAX_TOOL_ROUNDS {
            self.error = Some(crate::i18n::t(
                "The assistant used too many tool steps and stopped",
            ));
            self.conversation.touch();
            self.save_now();
            return;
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
        egui::ScrollArea::vertical()
            .id_salt("assistant_messages")
            .stick_to_bottom(true)
            .auto_shrink([false, false])
            .max_height(history_height)
            .show(ui, |ui| {
                if self.conversation.messages.is_empty() {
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
                for message in &self.conversation.messages {
                    if message.role == Role::Tool {
                        continue;
                    }
                    if message.role == Role::Assistant
                        && message.content.trim().is_empty()
                        && !message.tool_calls.is_empty()
                    {
                        let names: Vec<&str> = message
                            .tool_calls
                            .iter()
                            .map(|call| call.name.as_str())
                            .collect();
                        ui.label(
                            RichText::new(format!("🔧 {}", names.join(" · ")))
                                .small()
                                .weak(),
                        );
                        ui.add_space(4.0);
                        continue;
                    }
                    chat_bubble(ui, message, accent);
                    ui.add_space(6.0);
                }
            });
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
                let can_send = !self.input.trim().is_empty() && !streaming && doc.is_some();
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
}

fn canonical(path: &Path) -> String {
    std::fs::canonicalize(path)
        .unwrap_or_else(|_| path.to_path_buf())
        .to_string_lossy()
        .to_string()
}

fn tool_definitions() -> Vec<ToolDefinition> {
    vec![
        ToolDefinition {
            name: "parts".into(),
            description: "List every built panel/part of the currently open document (the live part or project in the window) with cut sizes, thickness, material, edge banding, holes and grooves. Call this before judging dimensions, completeness or panel lists: the open document is the source of truth.".into(),
            parameters: json!({ "type": "object", "properties": {} }),
        },
        ToolDefinition {
            name: "help".into(),
            description: "Command reference on demand, read-only: without arguments returns the command names by scope (design, assembly, drawing, render); with command returns its help and parameters. Call it before using command.".into(),
            parameters: json!({
                "type": "object",
                "properties": {
                    "command": { "type": "string", "description": "command name, e.g. cabinet.add" },
                    "scope": { "type": "string", "enum": ["design", "assembly", "drawing", "render"] }
                }
            }),
        },
        ToolDefinition {
            name: "catalog".into(),
            description: "Every library in one read-only call: board materials, edge bandings, hardware catalogue, manufacturing methods, mount types and furniture templates.".into(),
            parameters: json!({ "type": "object", "properties": {} }),
        },
        ToolDefinition {
            name: "command".into(),
            description: "Run one CabinetCraft design or assembly command on the currently open document (part or project). Sizes in mm. Each call is an undoable step that changes the document in the window. Call help first for the command names and parameters; batch several command tool calls in one reply for multi-panel work.".into(),
            parameters: json!({
                "type": "object",
                "properties": {
                    "command": { "type": "string", "description": "command name, e.g. cabinet.add, panel.set, shelf.add" },
                    "params": { "type": "object", "description": "command parameters as JSON" }
                },
                "required": ["command"]
            }),
        },
        ToolDefinition {
            name: "skill".into(),
            description: "Load the CabinetCraft design skill (workflow, templates, library methods and cut lists) when it is installed on this machine.".into(),
            parameters: json!({ "type": "object", "properties": {} }),
        },
    ]
}

fn help_tool(args: &Value) -> Result<Value, String> {
    use cabinetcraft_core::{assembly, design, drawing_doc, render_doc};
    let scopes: [(&str, &[(&str, &str)]); 4] = [
        ("design", design::COMMANDS),
        ("assembly", assembly::COMMANDS),
        ("drawing", drawing_doc::COMMANDS),
        ("render", render_doc::COMMANDS),
    ];
    let scope_arg = args.get("scope").and_then(Value::as_str);
    if let Some(scope) = scope_arg
        && !scopes.iter().any(|(s, _)| *s == scope)
    {
        return Err(format!(
            "unknown scope “{scope}”: use design, assembly, drawing or render"
        ));
    }
    let Some(command) = args.get("command").and_then(Value::as_str) else {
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
        return Ok(json!({ "commands": out }));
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
        return Err(format!(
            "unknown command “{command}”: call help with no arguments for the command names"
        ));
    }
    Ok(json!({ "matches": matches }))
}

fn read_skill() -> Result<String, String> {
    let mut candidates = Vec::new();
    if let Ok(home) = std::env::var("HOME") {
        let home = std::path::PathBuf::from(home);
        candidates.push(home.join(".config/opencode/skills/cabinetcraft/SKILL.md"));
        candidates.push(home.join(".agents/skills/cabinetcraft/SKILL.md"));
        candidates.push(home.join(".claude/skills/cabinetcraft/SKILL.md"));
    }
    if let Ok(cwd) = std::env::current_dir() {
        candidates.push(cwd.join(".opencode/skills/cabinetcraft/SKILL.md"));
        candidates.push(cwd.join("skills/cabinetcraft/SKILL.md"));
    }
    for path in candidates {
        if let Ok(text) = std::fs::read_to_string(&path) {
            return Ok(text);
        }
    }
    Err("the cabinetcraft skill is not installed on this machine".into())
}

fn system_prompt(doc: Option<&Document>) -> String {
    let mut prompt = String::from(
        "You are the AI assistant built into CabinetCraft, a furniture and cabinetry design application. Help the user design furniture and projects and answer questions about cabinets, fronts, materials, cutting lists, assembly and renders. Reply in the same language the user writes in. Be concise and practical.\n\nTools are connected to the document currently open in the window: call parts to read the complete panel list and live document state, help for command names and parameters, catalog for materials/edges/hardware/methods/templates, skill for the CabinetCraft design guide, and command to edit the open document (each call is undoable in the window). Prefer calling tools over guessing from the summary; always call parts when asked about panels, dimensions or completeness. After tool results, continue until the request is resolved. Report exactly what the tools returned and never claim a change you did not make through command.\n\nWork efficiently so a design finishes in few steps: batch independent tool calls in the same reply (for example several panel.add commands or several help lookups together) instead of one per step; do not call project.get (its output is huge) when parts already lists the panels; do not repeat a command that already succeeded or re-check after every single edit. When a tool returns an error, fix the arguments or explain it instead of repeating the same call. Before finishing, call parts once to verify the result and summarize what was created.",
    );
    if let Some(doc) = doc {
        prompt.push_str("\n\nCurrent open document (the conversation belongs to it):\n");
        prompt.push_str(&doc.context);
    }
    prompt
}

fn part_context(app: &App) -> String {
    let project = app.session.as_ref().map(|s| &s.project);
    let name = project
        .map(|p| p.name.clone())
        .unwrap_or_else(|| app.job.name.clone());
    let mut out = String::new();
    out.push_str("Document type: CabinetCraft part (.cabprt)\n");
    out.push_str(&format!("Name: {name}\n"));
    out.push_str(&format!("Built panels: {}\n", app.job.panels.len()));
    out.push_str("Panels (all built parts, mm):\n");
    if app.job.panels.is_empty() {
        out.push_str("- (none)\n");
    }
    for (idx, panel) in app.job.panels.iter().enumerate() {
        let (length, width) = panel.cut_size();
        let mut edges: Vec<String> = panel
            .edges
            .iter()
            .map(|edge| cabinetcraft_core::panel::material_name(&edge.material).to_string())
            .collect();
        edges.sort();
        edges.dedup();
        let edges = if edges.is_empty() {
            "none".to_string()
        } else {
            edges.join(", ")
        };
        let designation = if panel.designation.trim().is_empty() {
            String::new()
        } else {
            format!(" designation: {}", panel.designation.trim())
        };
        out.push_str(&format!(
            "{}. {} [{}]{} | cut {}×{}×{} mm | material: {} | edges: {} | holes: {} | grooves: {}\n",
            idx + 1,
            panel.name,
            panel.pos,
            designation,
            length,
            width,
            panel.thickness,
            cabinetcraft_core::panel::material_name(&panel.material),
            edges,
            panel.holes.len(),
            panel.grooves.len(),
        ));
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
            "help" => help_tool(&args),
            "catalog" => Ok(cabinetcraft_core::design::catalog::all()),
            "skill" => {
                read_skill().map(|content| json!({ "skill": "cabinetcraft", "content": content }))
            }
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
        if matches!(self.aux_tab, Some(AuxKind::Project)) {
            let Some(project) = self.project.as_mut() else {
                return Err("no project is open".into());
            };
            return project
                .agent_command(&command, params)
                .map(|out| json!({ "ok": true, "result": out }));
        }
        if self.aux_tab.is_some() {
            return Err("the active tab cannot run CabinetCraft commands".into());
        }
        if self.session.is_none() {
            return Err("the open document is a read-only Bazis model; it cannot be edited".into());
        }
        match self.exec_ret(&command, params) {
            Some(result) => Ok(json!({ "ok": true, "result": result })),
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
        let panels: Vec<Value> = self
            .job
            .panels
            .iter()
            .enumerate()
            .map(|(idx, panel)| {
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
                    "name": panel.name,
                    "pos": panel.pos,
                    "designation": panel.designation,
                    "length": length,
                    "width": width,
                    "thickness": panel.thickness,
                    "material": cabinetcraft_core::panel::material_name(&panel.material),
                    "edges": edges,
                    "holes": panel.holes.len(),
                    "grooves": panel.grooves.len(),
                })
            })
            .collect();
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
                    let path = canonical(&project.path);
                    let label = project
                        .path
                        .file_name()
                        .map(|n| n.to_string_lossy().to_string())
                        .unwrap_or_else(|| project.doc.name.clone());
                    Some(Document {
                        key: format!("project:{path}"),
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
            Some(path) => format!("part:{}", canonical(path)),
            None => format!("part-unsaved:{}", self.active),
        }
    }

    pub(crate) fn assistant_windows(&mut self, ctx: &egui::Context) {
        self.assistant.settings_window(ctx);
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
        assert_eq!(names, vec!["parts", "help", "catalog", "command", "skill"]);
    }

    #[test]
    fn help_tool_lists_commands_and_parameters() {
        let list = help_tool(&json!({})).unwrap();
        assert!(list["commands"]["design"].as_array().unwrap().len() > 10);
        let params = help_tool(&json!({"command": "cabinet.add", "scope": "design"})).unwrap();
        assert_eq!(params["matches"][0]["command"], "cabinet.add");
        assert!(
            params["matches"][0]["help"]
                .as_str()
                .unwrap()
                .contains("width")
        );
        assert!(help_tool(&json!({"command": "nope.nope"})).is_err());
    }
}
