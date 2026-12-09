//! Theme store: searches Open VSX and installs Visual Studio Code colour themes without leaving the
//! app. The download happens in a worker thread; the parsed palette is applied through the normal
//! runtime theme path.

use std::sync::mpsc::{Receiver, channel};
use std::time::Duration;

use eframe::egui::{self, Color32, RichText};
use serde_json::Value;

use crate::theme::{self, Candidate, Tokens};

const API: &str = "https://open-vsx.org/api/-/search";
const DOWNLOAD_HOST: &str = "https://open-vsx.org/";

#[derive(Clone, Debug)]
pub struct Item {
    pub display_name: String,
    pub namespace: String,
    pub version: String,
    pub description: String,
    pub downloads: u64,
    pub download: String,
}

type SearchRx = Receiver<Result<Vec<Item>, String>>;
type InstallRx = Receiver<Result<(String, Vec<Candidate>), String>>;

#[derive(Clone, Debug)]
pub struct Applied {
    pub selected: String,
    pub tokens: Tokens,
    /// Every theme in the package, so all variants stay available in the selector.
    pub themes: Vec<Candidate>,
}

pub struct State {
    pub open: bool,
    pub query: String,
    items: Vec<Item>,
    loading: bool,
    error: Option<String>,
    status: String,
    search_rx: Option<SearchRx>,
    install_rx: Option<InstallRx>,
    installing: Option<String>,
    candidates: Vec<Candidate>,
}

impl Default for State {
    fn default() -> Self {
        State {
            open: false,
            query: "theme".into(),
            items: Vec::new(),
            loading: false,
            error: None,
            status: String::new(),
            search_rx: None,
            install_rx: None,
            installing: None,
            candidates: Vec::new(),
        }
    }
}

impl State {
    /// Opens the store and starts a search the first time.
    pub fn open(&mut self) {
        self.open = true;
        if self.items.is_empty() && !self.loading && self.search_rx.is_none() {
            self.search();
        }
    }

    fn search(&mut self) {
        if self.loading {
            return;
        }
        let query = if self.query.trim().is_empty() {
            "theme".to_string()
        } else {
            self.query.trim().to_string()
        };
        let (tx, rx) = channel();
        self.loading = true;
        self.error = None;
        self.search_rx = Some(rx);
        std::thread::spawn(move || {
            let result = search_open_vsx(&query);
            eprintln!(
                "[theme-store] search: {:?}",
                result.as_ref().map(|v| v.len())
            );
            let _ = tx.send(result);
        });
    }

    fn install(&mut self, item: Item) {
        if self.installing.is_some() {
            return;
        }
        self.installing = Some(item.display_name.clone());
        self.error = None;
        self.status = String::new();
        let (tx, rx) = channel();
        self.install_rx = Some(rx);
        std::thread::spawn(move || {
            let result = install_item(&item);
            eprintln!(
                "[theme-store] install: {:?}",
                result.as_ref().map(|(n, t)| (n.clone(), t.len()))
            );
            let _ = tx.send(result);
        });
    }

    fn poll(&mut self) {
        if let Some(rx) = &self.search_rx
            && let Ok(result) = rx.try_recv()
        {
            self.search_rx = None;
            self.loading = false;
            match result {
                Ok(items) => {
                    self.items = items;
                    if self.items.is_empty() {
                        self.error = Some(crate::i18n::t("No colour themes found for that search"));
                    }
                }
                Err(e) => self.error = Some(e),
            }
        }
        if let Some(rx) = &self.install_rx
            && let Ok(result) = rx.try_recv()
        {
            self.install_rx = None;
            self.installing = None;
            match result {
                Ok((name, themes)) => {
                    self.status = crate::i18n::t(format!("Downloaded “{name}”"));
                    self.candidates = themes;
                }
                Err(e) => self.error = Some(e),
            }
        }
    }
}

fn agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(30)))
        .build()
        .new_agent()
}

fn search_open_vsx(query: &str) -> Result<Vec<Item>, String> {
    let mut res = agent()
        .get(API)
        .query("query", query)
        .query("category", "Themes")
        .query("size", "40")
        .query("sortBy", "downloadCount")
        .query("sortOrder", "desc")
        .call()
        .map_err(|e| format!("theme store: {e}"))?;
    let text = res
        .body_mut()
        .read_to_string()
        .map_err(|e| format!("theme store: {e}"))?;
    let v: Value = serde_json::from_str(&text).map_err(|e| format!("theme store: {e}"))?;
    let mut out = Vec::new();
    for e in v
        .get("extensions")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        let text = format!(
            "{} {}",
            e.get("displayName")
                .and_then(Value::as_str)
                .unwrap_or_default(),
            e.get("description")
                .and_then(Value::as_str)
                .unwrap_or_default()
        )
        .to_lowercase();
        // Open VSX files icon packs and languages under "Themes" too; keep colour themes only.
        let looks_like_theme = ["theme", "dark", "light", "colour", "color", "syntax"]
            .iter()
            .any(|w| text.contains(w));
        let looks_like_other = [
            "icon",
            "language",
            "snippet",
            "formatter",
            "linter",
            "debugger",
            "powershell",
            "c/c++",
            "extension pack",
        ]
        .iter()
        .any(|w| text.contains(w));
        if !looks_like_theme || looks_like_other {
            continue;
        }
        let Some(download) = e.pointer("/files/download").and_then(Value::as_str) else {
            continue;
        };
        if !download.starts_with(DOWNLOAD_HOST) {
            continue;
        }
        out.push(Item {
            display_name: e
                .get("displayName")
                .and_then(Value::as_str)
                .unwrap_or("Theme")
                .to_string(),
            namespace: e
                .get("namespace")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string(),
            version: e
                .get("version")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string(),
            description: e
                .get("description")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string(),
            downloads: e.get("downloadCount").and_then(Value::as_u64).unwrap_or(0),
            download: download.to_string(),
        });
    }
    if out.is_empty() {
        return Err(crate::i18n::t("The store returned no colour themes"));
    }
    Ok(out)
}

fn install_item(item: &Item) -> Result<(String, Vec<Candidate>), String> {
    if !item.download.starts_with(DOWNLOAD_HOST) {
        return Err("the store returned an untrusted download address".into());
    }
    let mut res = agent()
        .get(&item.download)
        .call()
        .map_err(|e| format!("download: {e}"))?;
    let bytes = res
        .body_mut()
        .read_to_vec()
        .map_err(|e| format!("download: {e}"))?;
    if bytes.len() > 40 * 1024 * 1024 {
        return Err("the theme package is larger than 40 MB".into());
    }
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let path = std::env::temp_dir().join(format!(
        "cabinetcraft-theme-{}-{nanos}.vsix",
        std::process::id()
    ));
    std::fs::write(&path, &bytes).map_err(|e| format!("{}: {e}", path.display()))?;
    let result = theme::import(&path);
    let _ = std::fs::remove_file(&path);
    result.map(|themes| (item.display_name.clone(), themes))
}

/// Shows the store. Returns the chosen theme when the user installs/applies one.
pub fn show(ctx: &egui::Context, state: &mut State) -> Option<Applied> {
    state.poll();
    let mut open = state.open;
    let mut applied = None;
    egui::Window::new(crate::i18n::t("Theme store"))
        .open(&mut open)
        .default_size([760.0, 560.0])
        .show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.label(crate::i18n::t("Search"));
                let resp = ui.text_edit_singleline(&mut state.query);
                if resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                    state.search();
                }
                if ui.button(crate::i18n::t("Search")).clicked() {
                    state.search();
                }
                if state.loading {
                    ui.spinner();
                }
            });
            ui.weak(crate::i18n::t(
                "Themes come from Open VSX, the open marketplace for VS Code extensions.",
            ));
            if let Some(e) = &state.error {
                ui.colored_label(Color32::from_rgb(230, 100, 100), e);
            }
            if !state.status.is_empty() {
                ui.colored_label(Color32::from_rgb(140, 190, 120), &state.status);
            }
            ui.separator();
            if !state.candidates.is_empty() {
                ui.heading(crate::i18n::t("Choose a theme from the package"));
                let list = state.candidates.clone();
                for c in list {
                    if ui.button(c.name.clone()).clicked() {
                        applied = Some(Applied {
                            selected: c.name,
                            tokens: c.tokens,
                            themes: state.candidates.clone(),
                        });
                        state.candidates.clear();
                    }
                }
                if ui.button(crate::i18n::t("Cancel")).clicked() {
                    state.candidates.clear();
                }
                return;
            }
            egui::ScrollArea::vertical()
                .id_salt("theme_store_list")
                .show(ui, |ui| {
                    let items = state.items.clone();
                    for item in items {
                        egui::Frame::group(ui.style()).show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.vertical(|ui| {
                                    ui.label(RichText::new(&item.display_name).strong());
                                    ui.weak(format!(
                                        "{} · {} · {} downloads",
                                        item.namespace, item.version, item.downloads
                                    ));
                                });
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        let busy = state.installing.as_deref()
                                            == Some(item.display_name.as_str());
                                        let button = ui.add_enabled(
                                            !busy,
                                            egui::Button::new(if busy {
                                                crate::i18n::t("Installing…")
                                            } else {
                                                crate::i18n::t("Install")
                                            }),
                                        );
                                        if button.clicked() {
                                            state.install(item.clone());
                                        }
                                    },
                                );
                            });
                            if !item.description.is_empty() {
                                ui.label(
                                    RichText::new(&item.description)
                                        .small()
                                        .color(ui.visuals().weak_text_color()),
                                );
                            }
                        });
                    }
                });
        });
    state.open = open;
    if state.loading || state.install_rx.is_some() || state.search_rx.is_some() {
        ctx.request_repaint_after(Duration::from_millis(100));
    }
    applied
}
