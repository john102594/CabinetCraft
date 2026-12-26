//! AI chat panel (right side) and AI settings window.
//!
//! The panel is bound to the active document: a part (.cabprt) or a project (.cabprj). Each
//! document has its own persisted conversation; switching tabs loads the matching history.

use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::time::Duration;

use cabinetcraft_assistant::chat::{self, ChatMessage, Role, StreamEvent};
use cabinetcraft_assistant::config::{Config, Protocol, presets};
use cabinetcraft_assistant::store::{Conversation, HISTORY_LIMIT, Store};
use eframe::egui::{self, Color32, RichText};

use crate::{App, AuxKind};

/// What the chat panel needs to know about the active document.
#[derive(Clone, Debug)]
pub(crate) struct Document {
    pub key: String,
    pub label: String,
    pub context: String,
}

struct StreamInFlight {
    rx: Receiver<StreamEvent>,
    cancel: Arc<AtomicBool>,
    streaming: bool,
}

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
        }
    }
}

impl State {
    pub(crate) fn open_settings(&mut self) {
        self.settings_open = true;
        if self.settings_selected.is_none() {
            self.settings_selected = self.config.active_connector().map(|c| c.id.clone());
        }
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
    }

    fn cleanup_empty_assistant(&mut self) {
        if self
            .conversation
            .messages
            .last()
            .is_some_and(|m| m.role == Role::Assistant && m.content.trim().is_empty())
        {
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
                StreamEvent::Done => {
                    finished = true;
                }
                StreamEvent::Error(error) => {
                    self.error = Some(error);
                    finished = true;
                }
            }
        }
        if finished {
            self.stream = None;
            self.cleanup_empty_assistant();
            self.conversation.touch();
            self.save_now();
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
        if let Err(e) = connector.validate() {
            self.error = Some(e);
            self.open_settings();
            return;
        }
        self.error = None;
        self.notice = None;
        self.conversation.messages.push(ChatMessage::user(text));
        self.input.clear();
        self.conversation.touch();
        self.save_now();
        let mut request = vec![ChatMessage::system(system_prompt(doc))];
        request.extend(self.conversation.history(HISTORY_LIMIT));
        self.conversation.messages.push(ChatMessage::assistant(""));
        let (tx, rx) = channel();
        let cancel = Arc::new(AtomicBool::new(false));
        let cancel_worker = cancel.clone();
        let ctx_worker = ctx.clone();
        let session_id = self.conversation.session_id.clone();
        std::thread::spawn(move || {
            let emit = |event: StreamEvent| {
                let _ = tx.send(event);
                ctx_worker.request_repaint();
            };
            chat::stream_chat(&connector, &request, &session_id, cancel_worker, emit);
        });
        self.stream = Some(StreamInFlight {
            rx,
            cancel,
            streaming: false,
        });
    }

    /// The right-side chat panel.
    pub(crate) fn ui(&mut self, ui: &mut egui::Ui, doc: Option<&Document>, ctx: &egui::Context) {
        let t = crate::i18n::t;
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            ui.label(RichText::new(t("AI chat")).strong().size(16.0));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .small_button("⚙")
                    .on_hover_text(t("AI connectors and tokens"))
                    .clicked()
                {
                    self.open_settings();
                }
            });
        });
        if let Some(doc) = doc {
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new(t("Memory")).small().weak());
                ui.label(RichText::new(&doc.label).small().strong());
            });
        }
        let selected_text = self
            .config
            .active_connector()
            .map(|c| {
                if c.model.is_empty() {
                    c.name.clone()
                } else {
                    format!("{} · {}", c.name, c.model)
                }
            })
            .unwrap_or_else(|| t("No connector").to_string());
        let connectors: Vec<(String, String, String)> = self
            .config
            .connectors
            .iter()
            .map(|c| (c.id.clone(), c.name.clone(), c.model.clone()))
            .collect();
        let mut chosen = None;
        ui.horizontal(|ui| {
            ui.label(t("Connector"));
            egui::ComboBox::from_id_salt("assistant_connector")
                .selected_text(selected_text)
                .show_ui(ui, |ui| {
                    for (id, name, model) in &connectors {
                        let text = if model.is_empty() {
                            name.clone()
                        } else {
                            format!("{name} · {model}")
                        };
                        if ui
                            .selectable_label(
                                self.config.active.as_deref() == Some(id.as_str()),
                                text,
                            )
                            .clicked()
                        {
                            chosen = Some(id.clone());
                        }
                    }
                });
        });
        if let Some(id) = chosen {
            self.config.active = Some(id);
            if let Err(e) = self.config.save() {
                eprintln!("[assistant] {e}");
            }
        }
        if self.config.connectors.is_empty() {
            ui.weak(t("Add a connector in the AI settings to start chatting."));
            if ui.button(t("Configure AI")).clicked() {
                self.open_settings();
            }
        }
        ui.separator();
        let streaming = self.stream.is_some();
        let history_height = (ui.available_height() - 140.0).max(120.0);
        egui::ScrollArea::vertical()
            .id_salt("assistant_messages")
            .stick_to_bottom(true)
            .auto_shrink([false, false])
            .max_height(history_height)
            .show(ui, |ui| {
                if self.conversation.messages.is_empty() {
                    ui.weak(t(
                        "Ask for a design idea or a question about this document. The conversation is saved for this document.",
                    ));
                }
                for message in &self.conversation.messages {
                    let is_user = message.role == Role::User;
                    let fill = if is_user {
                        ui.visuals().widgets.inactive.weak_bg_fill
                    } else {
                        ui.visuals().widgets.inactive.bg_fill
                    };
                    egui::Frame::group(ui.style())
                        .fill(fill)
                        .inner_margin(egui::Margin::symmetric(8, 6))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.label(
                                RichText::new(if is_user { t("You") } else { t("Assistant") })
                                    .small()
                                    .weak(),
                            );
                            if message.content.is_empty() && !is_user {
                                ui.horizontal(|ui| {
                                    ui.spinner();
                                    ui.weak(t("Thinking…"));
                                });
                            } else {
                                ui.add(egui::Label::new(message.content.as_str()).wrap());
                            }
                        });
                    ui.add_space(4.0);
                }
            });
        ui.separator();
        if let Some(error) = &self.error {
            ui.colored_label(Color32::from_rgb(230, 100, 100), error);
        }
        if let Some(notice) = &self.notice {
            ui.colored_label(Color32::from_rgb(140, 190, 120), notice);
        }
        let enter = ui.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::Enter));
        if doc.is_none() {
            ui.weak(t("Open a part or a project to chat about it."));
        }
        ui.add(
            egui::TextEdit::multiline(&mut self.input)
                .desired_rows(3)
                .desired_width(f32::INFINITY)
                .hint_text(t("Ask for a design or a question… (Ctrl+Enter to send)")),
        );
        let can_send = !self.input.trim().is_empty() && !streaming && doc.is_some();
        ui.horizontal(|ui| {
            if streaming {
                if ui.button(t("Stop")).clicked() {
                    self.stop();
                }
                ui.spinner();
                ui.weak(t("Responding…"));
            } else if ui
                .add_enabled(can_send, egui::Button::new(t("Send")))
                .clicked()
                || (enter && can_send)
            {
                self.send(doc, ctx);
            }
            if !self.conversation.messages.is_empty() && !streaming {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if self.confirm_new {
                        if ui.small_button(t("Clear")).clicked() {
                            self.clear_chat();
                        }
                        if ui.small_button(t("Cancel")).clicked() {
                            self.confirm_new = false;
                        }
                        ui.weak(t("Clear this document's chat?"));
                    } else if ui.small_button(t("New chat")).clicked() {
                        self.confirm_new = true;
                    }
                });
            }
        });
    }

    /// The AI settings window: connectors, tokens and connection test.
    pub(crate) fn settings_window(&mut self, ctx: &egui::Context) {
        if !self.settings_open {
            return;
        }
        let t = crate::i18n::t;
        let mut open = self.settings_open;
        egui::Window::new(t("AI settings"))
            .id(egui::Id::new("assistant_settings"))
            .open(&mut open)
            .default_size([780.0, 540.0])
            .resizable(true)
            .show(ctx, |ui| {
                ui.weak(t(
                    "Tokens are stored locally in ~/.config/cabinetcraft/ai.json (owner-only) and never inside project files.",
                ));
                ui.separator();
                let all_presets = presets();
                let names: Vec<(String, String)> = self
                    .config
                    .connectors
                    .iter()
                    .map(|c| (c.id.clone(), c.name.clone()))
                    .collect();
                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        ui.set_min_width(210.0);
                        ui.label(RichText::new(t("Connectors")).strong());
                        for (id, name) in &names {
                            let selected = self.settings_selected.as_deref() == Some(id.as_str());
                            let active = self.config.active.as_deref() == Some(id.as_str());
                            let label = if active {
                                format!("● {name}")
                            } else {
                                name.clone()
                            };
                            if ui.selectable_label(selected, label).clicked() {
                                self.settings_selected = Some(id.clone());
                                self.confirm_remove = None;
                            }
                        }
                        ui.separator();
                        let mut add_id: Option<String> = None;
                        egui::ComboBox::from_id_salt("assistant_add_preset")
                            .selected_text(t("Add preset…"))
                            .show_ui(ui, |ui| {
                                for preset in &all_presets {
                                    if ui.selectable_label(false, &preset.name).clicked() {
                                        add_id = Some(preset.id.clone());
                                    }
                                }
                            });
                        if let Some(id) = add_id
                            && let Some(preset) =
                                all_presets.iter().find(|p| p.id == id).cloned()
                        {
                            let new_id = self.config.add(preset);
                            if let Err(e) = self.config.save() {
                                eprintln!("[assistant] {e}");
                            }
                            self.settings_selected = Some(new_id);
                            self.test_result = None;
                            self.confirm_remove = None;
                        }
                    });
                    ui.separator();
                    ui.vertical(|ui| {
                        let Some(selected) = self.settings_selected.clone() else {
                            ui.weak(t("Pick or add a connector to edit it."));
                            return;
                        };
                        let Some(index) = self
                            .config
                            .connectors
                            .iter()
                            .position(|c| c.id == selected)
                        else {
                            return;
                        };
                        let connector_id = self.config.connectors[index].id.clone();
                        let is_active = self.config.active.as_deref() == Some(connector_id.as_str());
                        let mut changed = false;
                        let mut make_active = false;
                        let mut test_clicked = false;
                        let mut remove_clicked = false;
                        let mut show_key = self.show_key;
                        {
                            let conn = &mut self.config.connectors[index];
                            ui.horizontal(|ui| {
                                ui.label(RichText::new(&conn.name).strong().size(16.0));
                                if is_active {
                                    ui.weak(format!("({})", t("active")));
                                } else if ui.small_button(t("Use for chat")).clicked() {
                                    make_active = true;
                                }
                            });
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
                                            for protocol in [Protocol::OpenAi, Protocol::Anthropic] {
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
                                                .desired_width(430.0),
                                        )
                                        .changed();
                                    ui.end_row();
                                    ui.label(t("API token"));
                                    ui.horizontal(|ui| {
                                        changed |= ui
                                            .add(
                                                egui::TextEdit::singleline(&mut conn.api_key)
                                                    .password(!show_key)
                                                    .desired_width(360.0),
                                            )
                                            .changed();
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
                        ui.add_space(6.0);
                        ui.horizontal(|ui| {
                            let testing = self
                                .test
                                .as_ref()
                                .is_some_and(|t| t.connector == connector_id);
                            if ui
                                .add_enabled(!testing, egui::Button::new(t("Test connection")))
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
                        ui.separator();
                        if self.confirm_remove.as_deref() == Some(connector_id.as_str()) {
                            ui.horizontal(|ui| {
                                ui.label(t("Remove this connector?"));
                                if ui.button(t("Remove")).clicked() {
                                    remove_clicked = true;
                                }
                                if ui.button(t("Cancel")).clicked() {
                                    self.confirm_remove = None;
                                }
                            });
                        } else if ui.button(t("Remove connector")).clicked() {
                            self.confirm_remove = Some(connector_id.clone());
                        }
                        if test_clicked {
                            let conn = self.config.connectors[index].clone();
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
                                self.config.connectors.first().map(|c| c.id.clone());
                            self.confirm_remove = None;
                            self.test_result = None;
                        }
                    });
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

fn system_prompt(doc: Option<&Document>) -> String {
    let mut prompt = String::from(
        "You are the AI assistant built into CabinetCraft, a furniture and cabinetry design application. Help the user design furniture and projects and answer questions about cabinets, fronts, materials, cutting lists, assembly and renders. Reply in the same language the user writes in. Be concise and practical. Live editing tools are not connected yet: describe concrete steps or CabinetCraft commands the user can apply; never claim you changed the document.",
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
        "Document type: CabinetCraft project (.cabprj)\nName: {}\nClient: {}\nInstances: {}\nWalls: {}, Floors: {}, Groups: {}\nInstance list: {}\n",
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
        }
    )
}

impl App {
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
}
