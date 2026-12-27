//! Bloodshot render dialog: output path, size, view, video options, background execution with
//! cancellation, output reporting and configuration hints.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::time::{Duration, Instant};

use cabinetcraft_core::blood::{
    self, BloodMove, BloodView, RenderRequest, RenderResult, VideoOptions,
};
use eframe::egui;

use crate::settings::RenderView;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BloodMode {
    Still,
    Video,
}

impl BloodMode {
    fn label(self) -> &'static str {
        match self {
            BloodMode::Still => "Render with Blood (PNG)",
            BloodMode::Video => "Animar con Blood…",
        }
    }

    fn extension(self) -> &'static str {
        match self {
            BloodMode::Still => "png",
            BloodMode::Video => "mp4",
        }
    }

    fn filter(self) -> &'static [&'static str] {
        match self {
            BloodMode::Still => &["png"],
            BloodMode::Video => &["mp4"],
        }
    }
}

struct Running {
    rx: Receiver<Result<RenderResult, String>>,
    cancel: Arc<AtomicBool>,
    started: Instant,
}

impl Drop for Running {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

pub struct State {
    pub open: bool,
    pub mode: BloodMode,
    pub source: PathBuf,
    pub output: String,
    pub width: u32,
    pub height: u32,
    pub view: BloodView,
    pub open_doors: bool,
    pub samples: u32,
    pub duration: f64,
    pub fps: u32,
    pub movement: BloodMove,
    pub error: Option<String>,
    pub result: Option<RenderResult>,
    pub status: String,
    running: Option<Running>,
}

impl State {
    pub fn new(
        mode: BloodMode,
        source: PathBuf,
        output: PathBuf,
        width: u32,
        height: u32,
        view: BloodView,
        open_doors: bool,
    ) -> State {
        State {
            open: true,
            mode,
            source,
            output: output.display().to_string(),
            width: width.max(320),
            height: height.max(200),
            view,
            open_doors,
            samples: 0,
            duration: 5.0,
            fps: 30,
            movement: BloodMove::Orbit,
            error: None,
            result: None,
            status: String::new(),
            running: None,
        }
    }

    pub fn request(&self) -> Result<RenderRequest, String> {
        if self.source.as_os_str().is_empty() {
            return Err(crate::i18n::t(
                "Open or save a part, project or render document first",
            ));
        }
        let output = self.output.trim();
        if output.is_empty() {
            return Err(crate::i18n::t("Choose an output file"));
        }
        let video = (self.mode == BloodMode::Video).then_some(VideoOptions {
            duration: self.duration,
            fps: self.fps,
            movement: self.movement,
        });
        Ok(RenderRequest {
            source: self.source.clone(),
            output: PathBuf::from(output),
            width: self.width,
            height: self.height,
            view: self.view,
            open: self.open_doors,
            samples: (self.samples > 0).then_some(self.samples),
            video,
        })
    }

    pub fn is_running(&self) -> bool {
        self.running.is_some()
    }

    pub fn start(&mut self, ctx: &egui::Context) {
        if self.running.is_some() {
            return;
        }
        let request = match self.request() {
            Ok(request) => request,
            Err(e) => {
                self.error = Some(e);
                return;
            }
        };
        if let Err(e) = request.validate() {
            self.error = Some(e);
            return;
        }
        let (tx, rx) = channel();
        let cancel = Arc::new(AtomicBool::new(false));
        let cancel_worker = cancel.clone();
        std::thread::spawn(move || {
            let result = blood::render_cancellable(&request, &cancel_worker);
            let _ = tx.send(result);
        });
        self.running = Some(Running {
            rx,
            cancel,
            started: Instant::now(),
        });
        self.error = None;
        self.result = None;
        self.status = crate::i18n::t("Rendering…");
        ctx.request_repaint_after(Duration::from_millis(100));
    }

    pub fn cancel(&mut self) {
        if let Some(run) = &self.running {
            run.cancel.store(true, Ordering::Relaxed);
            self.status = crate::i18n::t("Cancelling…");
        }
    }

    pub fn poll(&mut self, ctx: &egui::Context) -> Option<Result<RenderResult, String>> {
        let outcome = {
            let Some(run) = &self.running else {
                return None;
            };
            match run.rx.try_recv() {
                Ok(result) => result,
                Err(TryRecvError::Empty) => {
                    ctx.request_repaint_after(Duration::from_millis(100));
                    return None;
                }
                Err(TryRecvError::Disconnected) => {
                    Err(crate::i18n::t("The Bloodshot worker stopped unexpectedly"))
                }
            }
        };
        self.running = None;
        match &outcome {
            Ok(result) => {
                self.result = Some(result.clone());
                self.error = None;
                self.status = crate::i18n::t(format!(
                    "Rendered with Bloodshot: {}",
                    result
                        .files
                        .first()
                        .map(|p| p.display().to_string())
                        .unwrap_or_default()
                ));
            }
            Err(e) if e.contains("cancelled") || e.contains("cancelad") => {
                self.error = None;
                self.status = crate::i18n::t("Cancelled.");
            }
            Err(e) => {
                self.error = Some(e.clone());
                self.status = String::new();
            }
        }
        Some(outcome)
    }

    pub fn show(&mut self, ctx: &egui::Context) -> bool {
        let mut open = self.open;
        let running = self.is_running();
        let mut start = false;
        let mut cancel = false;
        let mut close_clicked = false;
        egui::Window::new(crate::i18n::t(self.mode.label()))
            .id(egui::Id::new("blood_render_window"))
            .open(&mut open)
            .resizable(false)
            .collapsible(false)
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label(crate::i18n::t("Source"));
                    ui.add(egui::Label::new(self.source.display().to_string()).wrap());
                });
                ui.horizontal(|ui| {
                    ui.label(crate::i18n::t("Output"));
                    ui.add(
                        egui::TextEdit::singleline(&mut self.output).desired_width(380.0),
                    );
                    if ui.button(crate::i18n::t("Browse…")).clicked()
                        && let Some(path) = pick_output(self.mode, &self.output, &self.source)
                    {
                        self.output = path.display().to_string();
                    }
                });
                ui.add_enabled_ui(!running, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(crate::i18n::t("Resolution"));
                        ui.add(
                            egui::DragValue::new(&mut self.width)
                                .range(320..=8192)
                                .speed(10.0),
                        );
                        ui.label("×");
                        ui.add(
                            egui::DragValue::new(&mut self.height)
                                .range(200..=8192)
                                .speed(10.0),
                        );
                        ui.weak(crate::i18n::t("px"));
                    });
                    ui.horizontal(|ui| {
                        ui.label(crate::i18n::t("View"));
                        ui.selectable_value(
                            &mut self.view,
                            BloodView::ThreeQuarter,
                            crate::i18n::t("3/4 view"),
                        );
                        ui.selectable_value(
                            &mut self.view,
                            BloodView::Front,
                            crate::i18n::t("Front view"),
                        );
                    });
                    ui.horizontal(|ui| {
                        ui.checkbox(
                            &mut self.open_doors,
                            crate::i18n::t("Open doors and drawers"),
                        );
                        ui.label(crate::i18n::t("Samples"));
                        ui.add(egui::DragValue::new(&mut self.samples).range(0..=4096).speed(1))
                            .on_hover_text(crate::i18n::t(
                                "Path-tracing quality; 0 leaves the worker default",
                            ));
                        ui.weak(crate::i18n::t("0 = worker default"));
                    });
                    if self.mode == BloodMode::Video {
                        ui.separator();
                        ui.horizontal(|ui| {
                            ui.label(crate::i18n::t("Duration"));
                            ui.add(
                                egui::DragValue::new(&mut self.duration)
                                    .range(0.5..=3600.0)
                                    .speed(0.5)
                                    .suffix(" s"),
                            );
                            ui.label(crate::i18n::t("FPS"));
                            ui.add(egui::DragValue::new(&mut self.fps).range(1..=240));
                        });
                        ui.horizontal(|ui| {
                            ui.label(crate::i18n::t("Camera move"));
                            let move_label = match self.movement {
                                BloodMove::Orbit => "Orbit",
                                BloodMove::Turntable => "Turntable",
                                BloodMove::Crane => "Crane",
                                BloodMove::Static => "Static",
                            };
                            egui::ComboBox::from_id_salt("blood_move")
                                .selected_text(crate::i18n::t(move_label))
                                .show_ui(ui, |ui| {
                                    for movement in [
                                        BloodMove::Orbit,
                                        BloodMove::Turntable,
                                        BloodMove::Crane,
                                        BloodMove::Static,
                                    ] {
                                        let label = match movement {
                                            BloodMove::Orbit => "Orbit",
                                            BloodMove::Turntable => "Turntable",
                                            BloodMove::Crane => "Crane",
                                            BloodMove::Static => "Static",
                                        };
                                        ui.selectable_value(
                                            &mut self.movement,
                                            movement,
                                            crate::i18n::t(label),
                                        );
                                    }
                                });
                        });
                    }
                });
                if let Some(e) = &self.error {
                    ui.colored_label(egui::Color32::from_rgb(230, 100, 100), e);
                    if e.contains("not configured")
                        || e.contains("not found")
                        || e.contains(blood::ENV)
                    {
                        ui.weak(crate::i18n::t(format!(
                            "Configure the worker in settings.json under render.blood.command (or set {}) to the Bloodshot worker binary or a wrapper script.",
                            blood::ENV
                        )));
                    }
                }
                if !self.status.is_empty() {
                    ui.label(&self.status);
                }
                if let Some(result) = &self.result {
                    ui.horizontal(|ui| {
                        ui.label(crate::i18n::t("Output:"));
                        ui.monospace(
                            result
                                .files
                                .first()
                                .map(|p| p.display().to_string())
                                .unwrap_or_default(),
                        );
                    });
                    ui.weak(format!(
                        "{} · {} × {} · {} ms",
                        result.renderer, result.width, result.height, result.duration_ms
                    ));
                }
                ui.add_space(6.0);
                if running {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        let secs = self
                            .running
                            .as_ref()
                            .map_or(0.0, |run| run.started.elapsed().as_secs_f32());
                        ui.label(format!("{:.1} s", secs));
                        if ui.button(crate::i18n::t("Cancel")).clicked() {
                            cancel = true;
                        }
                    });
                } else {
                    ui.horizontal(|ui| {
                        let label = match self.mode {
                            BloodMode::Still => "Render",
                            BloodMode::Video => "Render video",
                        };
                        if ui.button(crate::i18n::t(label)).clicked() {
                            start = true;
                        }
                        if ui.button(crate::i18n::t("Close")).clicked() {
                            close_clicked = true;
                        }
                    });
                }
                ui.weak(crate::i18n::t(format!(
                    "Worker: {} or render.blood.command in settings.json. A .cabredr supplies its source, size, camera view and opening state.",
                    blood::ENV
                )));
            });
        if close_clicked {
            open = false;
        }
        self.open = open;
        if cancel {
            self.cancel();
        }
        if start {
            self.start(ctx);
        }
        !self.open
    }
}

fn pick_output(mode: BloodMode, current: &str, source: &Path) -> Option<PathBuf> {
    let mut dialog = rfd::FileDialog::new().add_filter(
        crate::i18n::t(match mode {
            BloodMode::Still => "PNG image",
            BloodMode::Video => "MP4 video",
        }),
        mode.filter(),
    );
    let current_path = Path::new(current);
    if let Some(dir) = current_path.parent().filter(|p| p.is_dir()) {
        dialog = dialog.set_directory(dir);
    } else if let Some(dir) = source.parent().filter(|p| p.is_dir()) {
        dialog = dialog.set_directory(dir);
    }
    if let Some(name) = current_path.file_name().and_then(|n| n.to_str()) {
        dialog = dialog.set_file_name(name);
    }
    let mut path = dialog.save_file()?;
    if path.extension().is_none() {
        path.set_extension(mode.extension());
    }
    Some(path)
}

fn view_from_settings(view: RenderView) -> BloodView {
    match view {
        RenderView::Front => BloodView::Front,
        RenderView::ThreeQuarter | RenderView::Detail => BloodView::ThreeQuarter,
    }
}

fn default_output(source: &Path, mode: BloodMode) -> PathBuf {
    let stem = source
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "render".into());
    source.with_file_name(format!("{stem}-blood.{}", mode.extension()))
}

impl crate::App {
    /// Opens the Bloodshot dialog, seeding it from the active render document, project or part.
    pub(crate) fn open_blood_dialog(&mut self, mode: BloodMode) {
        match self.blood_state(mode) {
            Ok(state) => {
                self.blood = Some(state);
                self.error = None;
            }
            Err(e) => self.error = Some(e),
        }
    }

    fn blood_state(&mut self, mode: BloodMode) -> Result<State, String> {
        if self.aux_tab == Some(crate::AuxKind::Render) {
            let Some(rd) = &self.render_doc else {
                return Err(crate::i18n::t("No render document is open"));
            };
            let raw = Path::new(rd.doc.source.trim());
            if raw.as_os_str().is_empty() {
                return Err(crate::i18n::t(
                    "The render document has no source: choose a .cabprt or .cabprj first",
                ));
            }
            let source = if raw.is_absolute() {
                raw.to_path_buf()
            } else {
                rd.path
                    .parent()
                    .filter(|p| !p.as_os_str().is_empty())
                    .map_or_else(|| raw.to_path_buf(), |dir| dir.join(raw))
            };
            let output = default_output(&source, mode);
            let view = blood::view_from_camera(rd.doc.camera.yaw, rd.doc.camera.pitch);
            let open_doors = rd.doc.open_doors > 0.0 || rd.doc.open_drawers > 0.0;
            return Ok(State::new(
                mode,
                source,
                output,
                rd.doc.width,
                rd.doc.height,
                view,
                open_doors,
            ));
        }
        if self.aux_tab == Some(crate::AuxKind::Project) {
            if let Some(project) = self.project.as_mut()
                && project.dirty
            {
                project.save();
            }
            let Some(project) = &self.project else {
                return Err(crate::i18n::t("No project document is open"));
            };
            if project.dirty {
                return Err(crate::i18n::t(
                    "Save the project before rendering with Bloodshot",
                ));
            }
            let source = project.path.clone();
            let output = default_output(&source, mode);
            return Ok(State::new(
                mode,
                source,
                output,
                self.settings.render.width.max(320),
                self.settings.render.height.max(200),
                view_from_settings(self.settings.render.view),
                false,
            ));
        }
        if self.aux_tab.is_some() {
            return Err(crate::i18n::t(
                "Open a part, project or render document to render with Bloodshot",
            ));
        }
        if self.session.is_none() {
            return Err(crate::i18n::t(
                "The Bazis model is read-only: use “Make editable”, then render",
            ));
        }
        let Some(path) = self
            .path
            .clone()
            .filter(|p| cabinetcraft_core::design::is_part_file(p))
        else {
            return Err(crate::i18n::t(
                "Save the part as a .cabprt file first, then render with Bloodshot",
            ));
        };
        if self.dirty {
            self.save_to(path.clone())?;
        }
        let output = default_output(&path, mode);
        Ok(State::new(
            mode,
            path,
            output,
            self.settings.render.width.max(320),
            self.settings.render.height.max(200),
            view_from_settings(self.settings.render.view),
            false,
        ))
    }

    /// Polls the background Bloodshot job and draws its dialog.
    pub(crate) fn blood_window(&mut self, ctx: &egui::Context) {
        let event = if let Some(state) = self.blood.as_mut() {
            state.poll(ctx)
        } else {
            return;
        };
        if let Some(result) = event {
            match result {
                Ok(r) => {
                    self.status = crate::i18n::t(format!(
                        "Rendered with Bloodshot: {}",
                        r.files
                            .first()
                            .map(|p| p.display().to_string())
                            .unwrap_or_default()
                    ));
                    self.error = None;
                }
                Err(e) => {
                    if !e.contains("cancelled") && !e.contains("cancelad") {
                        self.error = Some(e);
                    }
                }
            }
        }
        let close = if let Some(state) = self.blood.as_mut() {
            state.show(ctx)
        } else {
            false
        };
        if close {
            self.blood = None;
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn request_from_dialog_maps_video_and_optional_samples() {
        let mut state = State::new(
            BloodMode::Video,
            PathBuf::from("/tmp/base.cabprt"),
            PathBuf::from("/tmp/base-blood.mp4"),
            800,
            500,
            BloodView::Front,
            true,
        );
        state.samples = 0;
        state.duration = 3.5;
        state.fps = 24;
        state.movement = BloodMove::Turntable;
        let request = state.request().unwrap();
        assert_eq!(request.width, 800);
        assert_eq!(request.height, 500);
        assert_eq!(request.view, BloodView::Front);
        assert!(request.open);
        assert_eq!(request.samples, None);
        let video = request.video.as_ref().unwrap();
        assert_eq!(video.duration, 3.5);
        assert_eq!(video.fps, 24);
        assert_eq!(video.movement, BloodMove::Turntable);
        state.samples = 32;
        assert_eq!(state.request().unwrap().samples, Some(32));
        assert!(state.request().unwrap().validate().is_ok());
    }

    #[test]
    fn dialog_defaults_reuse_render_view_and_output_names() {
        assert_eq!(view_from_settings(RenderView::Front), BloodView::Front);
        assert_eq!(
            view_from_settings(RenderView::ThreeQuarter),
            BloodView::ThreeQuarter
        );
        assert_eq!(
            default_output(Path::new("/tmp/kitchen.cabprj"), BloodMode::Still),
            PathBuf::from("/tmp/kitchen-blood.png")
        );
        assert_eq!(
            default_output(Path::new("/tmp/kitchen.cabprj"), BloodMode::Video),
            PathBuf::from("/tmp/kitchen-blood.mp4")
        );
    }

    #[test]
    fn opening_the_dialog_without_a_saved_document_explains_the_problem() {
        let mut app = crate::App::default();
        app.open_blood_dialog(BloodMode::Still);
        assert!(app.blood.is_none());
        assert!(
            app.error
                .as_deref()
                .is_some_and(|e| e.contains("Save the part")),
            "{:?}",
            app.error
        );
    }
}
