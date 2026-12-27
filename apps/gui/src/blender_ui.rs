//! Blender Cycles render dialog: draft preview inside CabinetCraft, final render, three views and
//! draft/final orbit video with background execution, cancellation and an inline image preview.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::time::{Duration, Instant};

use cabinetcraft_core::blender::{self, BlenderStaging, BlenderView, RenderRequest, RenderResult};
use cabinetcraft_core::blood::{BloodMove, VideoOptions};
use eframe::egui;

use crate::settings::RenderView;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Still,
    Video,
}

impl Mode {
    fn title(self) -> &'static str {
        match self {
            Mode::Still => "Blender Cycles render",
            Mode::Video => "Blender Cycles video",
        }
    }
}

struct Preview {
    path: PathBuf,
    texture: egui::TextureHandle,
    size: egui::Vec2,
}

struct Running {
    rx: Receiver<Result<RenderResult, String>>,
    cancel: Arc<AtomicBool>,
    started: Instant,
    view: BlenderView,
    preview: bool,
}

impl Drop for Running {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

pub struct State {
    pub open: bool,
    pub mode: Mode,
    pub source: PathBuf,
    pub output_still: String,
    pub output_video: String,
    pub still_width: u32,
    pub still_height: u32,
    pub still_samples: u32,
    pub video_width: u32,
    pub video_height: u32,
    pub video_samples: u32,
    pub duration: f64,
    pub fps: u32,
    pub movement: BloodMove,
    pub view: BlenderView,
    pub error: Option<String>,
    pub result: Option<RenderResult>,
    pub status: String,
    previews: [Option<Preview>; 3],
    running: Option<Running>,
}

fn view_index(view: BlenderView) -> usize {
    match view {
        BlenderView::ThreeQuarter => 0,
        BlenderView::Front => 1,
        BlenderView::Detail => 2,
    }
}

fn view_from_settings(view: RenderView) -> BlenderView {
    match view {
        RenderView::Front => BlenderView::Front,
        RenderView::ThreeQuarter => BlenderView::ThreeQuarter,
        RenderView::Detail => BlenderView::Detail,
    }
}

fn default_output(source: &Path, ext: &str) -> PathBuf {
    let stem = source
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "render".into());
    source.with_file_name(format!("{stem}-blender.{ext}"))
}

impl State {
    pub fn new(
        source: PathBuf,
        output_still: PathBuf,
        output_video: PathBuf,
        width: u32,
        height: u32,
        view: BlenderView,
    ) -> State {
        State {
            open: true,
            mode: Mode::Still,
            source,
            output_still: output_still.display().to_string(),
            output_video: output_video.display().to_string(),
            still_width: width.max(320),
            still_height: height.max(200),
            still_samples: blender::FINAL_SAMPLES,
            video_width: blender::FINAL_VIDEO_WIDTH,
            video_height: blender::FINAL_VIDEO_HEIGHT,
            video_samples: blender::FINAL_VIDEO_SAMPLES,
            duration: blender::VIDEO_DURATION,
            fps: blender::VIDEO_FPS,
            movement: BloodMove::Orbit,
            view,
            error: None,
            result: None,
            status: String::new(),
            previews: [None, None, None],
            running: None,
        }
    }

    pub fn is_running(&self) -> bool {
        self.running.is_some()
    }

    fn preview_target(&self) -> PathBuf {
        let ext = if self.mode == Mode::Video {
            "mp4"
        } else {
            "png"
        };
        std::env::temp_dir().join(format!(
            "cabinetcraft-blender-preview-{}-{}.{ext}",
            std::process::id(),
            self.view.as_str()
        ))
    }

    /// Builds the request for a draft preview (if preview) or the final render.
    pub fn request(&self, preview: bool) -> Result<RenderRequest, String> {
        if self.source.as_os_str().is_empty() {
            return Err(crate::i18n::t(
                "Open or save a part, project or render document first",
            ));
        }
        let staging = Some(BlenderStaging::Auto);
        match self.mode {
            Mode::Still => {
                let (width, height, samples, output) = if preview {
                    (
                        blender::DRAFT_WIDTH,
                        blender::DRAFT_HEIGHT,
                        blender::DRAFT_SAMPLES,
                        self.preview_target(),
                    )
                } else {
                    let raw = self.output_still.trim();
                    if raw.is_empty() {
                        return Err(crate::i18n::t("Choose an output file"));
                    }
                    (
                        self.still_width,
                        self.still_height,
                        self.still_samples.max(1),
                        PathBuf::from(raw),
                    )
                };
                Ok(RenderRequest {
                    source: self.source.clone(),
                    output,
                    width,
                    height,
                    view: self.view,
                    open: false,
                    samples: Some(samples),
                    staging,
                    video: None,
                })
            }
            Mode::Video => {
                let (width, height, samples, output) = if preview {
                    (
                        blender::DRAFT_VIDEO_WIDTH,
                        blender::DRAFT_VIDEO_HEIGHT,
                        blender::DRAFT_VIDEO_SAMPLES,
                        self.preview_target(),
                    )
                } else {
                    let raw = self.output_video.trim();
                    if raw.is_empty() {
                        return Err(crate::i18n::t("Choose an output file"));
                    }
                    (
                        self.video_width,
                        self.video_height,
                        self.video_samples.max(1),
                        PathBuf::from(raw),
                    )
                };
                Ok(RenderRequest {
                    source: self.source.clone(),
                    output,
                    width,
                    height,
                    view: self.view,
                    open: false,
                    samples: Some(samples),
                    staging,
                    video: Some(VideoOptions {
                        duration: self.duration,
                        fps: self.fps,
                        movement: self.movement,
                    }),
                })
            }
        }
    }

    pub fn start(&mut self, ctx: &egui::Context, preview: bool) {
        if self.running.is_some() {
            return;
        }
        let request = match self.request(preview) {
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
            let result = blender::render_cancellable(&request, &cancel_worker);
            let _ = tx.send(result);
        });
        self.running = Some(Running {
            rx,
            cancel,
            started: Instant::now(),
            view: self.view,
            preview,
        });
        self.error = None;
        self.status = crate::i18n::t(if preview {
            "Rendering draft preview…"
        } else {
            "Rendering final image…"
        });
        ctx.request_repaint_after(Duration::from_millis(100));
    }

    pub fn cancel(&mut self) {
        if let Some(run) = &self.running {
            run.cancel.store(true, Ordering::Relaxed);
            self.status = crate::i18n::t("Cancelling…");
        }
    }

    pub fn poll(&mut self, ctx: &egui::Context) -> Option<Result<RenderResult, String>> {
        let (outcome, view, preview_kind) = {
            let Some(run) = &self.running else {
                return None;
            };
            match run.rx.try_recv() {
                Ok(result) => (result, run.view, run.preview),
                Err(TryRecvError::Empty) => {
                    ctx.request_repaint_after(Duration::from_millis(100));
                    return None;
                }
                Err(TryRecvError::Disconnected) => (
                    Err(crate::i18n::t("The Blender job stopped unexpectedly")),
                    run.view,
                    run.preview,
                ),
            }
        };
        self.running = None;
        match &outcome {
            Ok(result) => {
                self.result = Some(result.clone());
                self.error = None;
                if let Some(png) = result
                    .files
                    .iter()
                    .find(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("png")))
                    && let Some(preview) = load_preview(ctx, png)
                {
                    self.previews[view_index(view)] = Some(preview);
                }
                self.status = crate::i18n::t(format!(
                    "{}: {}",
                    if preview_kind {
                        "Preview ready"
                    } else {
                        "Final render ready"
                    },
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
        let mut start_preview = false;
        let mut start_final = false;
        let mut cancel = false;
        let mut close_clicked = false;
        let mut open_output = false;
        egui::Window::new(crate::i18n::t(self.mode.title()))
            .id(egui::Id::new("blender_render_window"))
            .open(&mut open)
            .resizable(true)
            .default_width(700.0)
            .collapsible(false)
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label(crate::i18n::t("Source"));
                    ui.add(egui::Label::new(self.source.display().to_string()).wrap());
                });
                ui.add_enabled_ui(!running, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(crate::i18n::t("Mode"));
                        ui.selectable_value(&mut self.mode, Mode::Still, crate::i18n::t("Still"));
                        ui.selectable_value(&mut self.mode, Mode::Video, crate::i18n::t("Video (orbit)"));
                    });
                    ui.horizontal(|ui| {
                        ui.label(crate::i18n::t("View"));
                        ui.selectable_value(&mut self.view, BlenderView::ThreeQuarter, crate::i18n::t("3/4 view"));
                        ui.selectable_value(&mut self.view, BlenderView::Front, crate::i18n::t("Front view"));
                        ui.selectable_value(&mut self.view, BlenderView::Detail, crate::i18n::t("Detail view"));
                    });
                    ui.horizontal(|ui| {
                        ui.label(crate::i18n::t("Output"));
                        let ext = if self.mode == Mode::Video { "mp4" } else { "png" };
                        let output = if self.mode == Mode::Video {
                            &mut self.output_video
                        } else {
                            &mut self.output_still
                        };
                        ui.add(egui::TextEdit::singleline(output).desired_width(380.0));
                        if ui.button(crate::i18n::t("Browse…")).clicked()
                            && let Some(path) = pick_output(self.mode, output, &self.source)
                        {
                            *output = path.display().to_string();
                        }
                        let _ = ext;
                    });
                    match self.mode {
                        Mode::Still => {
                            ui.horizontal(|ui| {
                                ui.label(crate::i18n::t("Final resolution"));
                                ui.add(egui::DragValue::new(&mut self.still_width).range(320..=8192).speed(10.0));
                                ui.label("×");
                                ui.add(egui::DragValue::new(&mut self.still_height).range(200..=8192).speed(10.0));
                                ui.weak(crate::i18n::t("px (even)"));
                                ui.label(crate::i18n::t("Samples"));
                                ui.add(egui::DragValue::new(&mut self.still_samples).range(8..=512).speed(1));
                            });
                            ui.weak(crate::i18n::t(format!(
                                "Draft preview: {} × {} at {} samples. Final: {} × {} at {} samples.",
                                blender::DRAFT_WIDTH, blender::DRAFT_HEIGHT, blender::DRAFT_SAMPLES,
                                self.still_width, self.still_height, self.still_samples
                            )));
                        }
                        Mode::Video => {
                            ui.horizontal(|ui| {
                                ui.label(crate::i18n::t("Final resolution"));
                                ui.add(egui::DragValue::new(&mut self.video_width).range(320..=3840).speed(10.0));
                                ui.label("×");
                                ui.add(egui::DragValue::new(&mut self.video_height).range(200..=2160).speed(10.0));
                                ui.label(crate::i18n::t("Samples"));
                                ui.add(egui::DragValue::new(&mut self.video_samples).range(4..=256).speed(1));
                            });
                            ui.horizontal(|ui| {
                                ui.label(crate::i18n::t("Duration"));
                                ui.add(egui::DragValue::new(&mut self.duration).range(0.5..=60.0).speed(0.5).suffix(" s"));
                                ui.label(crate::i18n::t("FPS"));
                                ui.add(egui::DragValue::new(&mut self.fps).range(1..=120));
                                ui.label(crate::i18n::t("Move"));
                                egui::ComboBox::from_id_salt("blender_move")
                                    .selected_text(move_label(self.movement))
                                    .show_ui(ui, |ui| {
                                        for movement in [BloodMove::Orbit, BloodMove::Turntable, BloodMove::Crane, BloodMove::Static] {
                                            ui.selectable_value(&mut self.movement, movement, crate::i18n::t(move_label(movement)));
                                        }
                                    });
                            });
                            ui.weak(crate::i18n::t(format!(
                                "Draft video: {} × {} at {} samples, {} s; final video uses the fields above and writes a poster PNG next to the MP4.",
                                blender::DRAFT_VIDEO_WIDTH, blender::DRAFT_VIDEO_HEIGHT, blender::DRAFT_VIDEO_SAMPLES, self.duration
                            )));
                        }
                    }
                });
                if let Some(e) = &self.error {
                    ui.colored_label(egui::Color32::from_rgb(230, 100, 100), e);
                    if e.contains("not configured") || e.contains("not found") || e.contains(blender::ENV) {
                        ui.weak(crate::i18n::t(format!(
                            "Install Blender 4.2+ or set render.blender.command in settings.json / {} to the Blender executable.",
                            blender::ENV
                        )));
                    }
                }
                if !self.status.is_empty() {
                    ui.label(&self.status);
                }
                if running {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        let secs = self.running.as_ref().map_or(0.0, |run| run.started.elapsed().as_secs_f32());
                        ui.label(format!("{:.1} s", secs));
                        if ui.button(crate::i18n::t("Cancel")).clicked() {
                            cancel = true;
                        }
                    });
                } else {
                    ui.horizontal(|ui| {
                        let preview_label = match self.mode {
                            Mode::Still => "Preview (draft)",
                            Mode::Video => "Preview video (draft)",
                        };
                        if ui.button(crate::i18n::t(preview_label)).clicked() {
                            start_preview = true;
                        }
                        let final_label = match self.mode {
                            Mode::Still => "OK — Render final",
                            Mode::Video => "Render final video",
                        };
                        if ui.button(crate::i18n::t(final_label)).clicked() {
                            start_final = true;
                        }
                        if ui.button(crate::i18n::t("Close")).clicked() {
                            close_clicked = true;
                        }
                    });
                }
                // Inline preview for the selected view.
                ui.separator();
                ui.horizontal(|ui| {
                    ui.strong(crate::i18n::t("Preview"));
                    if let Some(preview) = &self.previews[view_index(self.view)] {
                        ui.weak(preview.path.display().to_string());
                    } else {
                        ui.weak(crate::i18n::t("Press Preview (draft) to render this view."));
                    }
                });
                if let Some(preview) = &self.previews[view_index(self.view)] {
                    let max = egui::vec2(660.0, 420.0);
                    let scale = (max.x / preview.size.x).min(max.y / preview.size.y).min(1.0);
                    ui.image(egui::load::SizedTexture::new(
                        preview.texture.id(),
                        preview.size * scale,
                    ));
                }
                if let Some(result) = &self.result {
                    ui.horizontal(|ui| {
                        ui.weak(format!(
                            "{} · {} × {} · {:.1} s",
                            result.renderer,
                            result.width,
                            result.height,
                            result.duration_ms as f64 / 1000.0
                        ));
                        if ui.button(crate::i18n::t("Open output folder")).clicked() {
                            open_output = true;
                        }
                    });
                }
                ui.weak(crate::i18n::t(
                    "Blender is an optional external sidecar (GPL): install Blender 4.2+ and it is detected automatically, or configure render.blender.command. Colours and textures assigned in CabinetCraft are preserved by the GLB export.",
                ));
            });
        if close_clicked {
            open = false;
        }
        self.open = open;
        if cancel {
            self.cancel();
        }
        if open_output && let Some(path) = self.result.as_ref().and_then(|r| r.files.first()) {
            let target = path.parent().unwrap_or(Path::new("."));
            open_external(target);
        }
        if start_preview {
            self.start(ctx, true);
        }
        if start_final {
            self.start(ctx, false);
        }
        !self.open
    }
}

fn move_label(movement: BloodMove) -> &'static str {
    match movement {
        BloodMove::Orbit => "Orbit",
        BloodMove::Turntable => "Turntable",
        BloodMove::Crane => "Crane",
        BloodMove::Static => "Static",
    }
}

fn pick_output(mode: Mode, current: &str, source: &Path) -> Option<PathBuf> {
    let mut dialog = rfd::FileDialog::new().add_filter(
        crate::i18n::t(if mode == Mode::Video {
            "MP4 video"
        } else {
            "PNG image"
        }),
        &[if mode == Mode::Video { "mp4" } else { "png" }],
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
        path.set_extension(if mode == Mode::Video { "mp4" } else { "png" });
    }
    Some(path)
}

fn load_preview(ctx: &egui::Context, path: &Path) -> Option<Preview> {
    let image = image::open(path).ok()?;
    let image = image.thumbnail(1280, 960).to_rgba8();
    let size = [image.width() as usize, image.height() as usize];
    let color = egui::ColorImage::from_rgba_unmultiplied(size, image.as_raw());
    let texture = ctx.load_texture(
        format!("blender-preview {}", path.display()),
        color,
        egui::TextureOptions::LINEAR,
    );
    Some(Preview {
        path: path.to_path_buf(),
        size: egui::vec2(size[0] as f32, size[1] as f32),
        texture,
    })
}

fn open_external(path: &Path) {
    #[cfg(target_os = "windows")]
    let _ = std::process::Command::new("explorer").arg(path).spawn();
    #[cfg(target_os = "macos")]
    let _ = std::process::Command::new("open").arg(path).spawn();
    #[cfg(all(unix, not(target_os = "macos")))]
    let _ = std::process::Command::new("xdg-open").arg(path).spawn();
}

impl crate::App {
    /// Opens the Blender Cycles dialog, seeding it from the active render document, project or part.
    pub(crate) fn open_blender_dialog(&mut self) {
        match self.blender_state() {
            Ok(state) => {
                self.blender = Some(state);
                self.error = None;
            }
            Err(e) => self.error = Some(e),
        }
    }

    fn blender_state(&mut self) -> Result<State, String> {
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
            let view = if rd.doc.camera.yaw.abs() <= 10.0 && rd.doc.camera.pitch.abs() <= 10.0 {
                BlenderView::Front
            } else {
                BlenderView::ThreeQuarter
            };
            return Ok(State::new(
                source.clone(),
                default_output(&source, "png"),
                default_output(&source, "mp4"),
                rd.doc.width,
                rd.doc.height,
                view,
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
                    "Save the project before rendering with Blender",
                ));
            }
            let source = project.path.clone();
            return Ok(State::new(
                source.clone(),
                default_output(&source, "png"),
                default_output(&source, "mp4"),
                self.settings.render.width.max(320),
                self.settings.render.height.max(200),
                view_from_settings(self.settings.render.view),
            ));
        }
        if self.aux_tab.is_some() {
            return Err(crate::i18n::t(
                "Open a part, project or render document to render with Blender",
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
                "Save the part as a .cabprt file first, then render with Blender",
            ));
        };
        if self.dirty {
            self.save_to(path.clone())?;
        }
        Ok(State::new(
            path.clone(),
            default_output(&path, "png"),
            default_output(&path, "mp4"),
            self.settings.render.width.max(320),
            self.settings.render.height.max(200),
            view_from_settings(self.settings.render.view),
        ))
    }

    /// Polls the background Blender job and draws its dialog.
    pub(crate) fn blender_window(&mut self, ctx: &egui::Context) {
        let event = if let Some(state) = self.blender.as_mut() {
            state.poll(ctx)
        } else {
            return;
        };
        if let Some(result) = event {
            match result {
                Ok(r) => {
                    self.status = crate::i18n::t(format!(
                        "Rendered with Blender: {}",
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
        let close = if let Some(state) = self.blender.as_mut() {
            state.show(ctx)
        } else {
            false
        };
        if close {
            self.blender = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state(mode: Mode) -> State {
        let mut s = State::new(
            PathBuf::from("/tmp/kitchen.cabprj"),
            PathBuf::from("/tmp/kitchen-blender.png"),
            PathBuf::from("/tmp/kitchen-blender.mp4"),
            1600,
            1000,
            BlenderView::ThreeQuarter,
        );
        s.mode = mode;
        s
    }

    #[test]
    fn draft_and_final_still_requests_use_presets_and_outputs() {
        let s = state(Mode::Still);
        let draft = s.request(true).unwrap();
        assert_eq!(
            (draft.width, draft.height),
            (blender::DRAFT_WIDTH, blender::DRAFT_HEIGHT)
        );
        assert_eq!(draft.samples, Some(blender::DRAFT_SAMPLES));
        assert!(draft.output.to_string_lossy().contains("preview"));
        assert!(draft.video.is_none());
        assert_eq!(draft.view, BlenderView::ThreeQuarter);
        let final_req = s.request(false).unwrap();
        assert_eq!((final_req.width, final_req.height), (1600, 1000));
        assert_eq!(final_req.samples, Some(blender::FINAL_SAMPLES));
        assert_eq!(final_req.output, PathBuf::from("/tmp/kitchen-blender.png"));
    }

    #[test]
    fn view_and_video_requests_map_options() {
        let mut s = state(Mode::Video);
        s.view = BlenderView::Detail;
        s.movement = BloodMove::Turntable;
        s.duration = 3.5;
        s.fps = 24;
        s.video_samples = 40;
        let draft = s.request(true).unwrap();
        assert_eq!(
            (draft.width, draft.height),
            (blender::DRAFT_VIDEO_WIDTH, blender::DRAFT_VIDEO_HEIGHT)
        );
        assert_eq!(draft.samples, Some(blender::DRAFT_VIDEO_SAMPLES));
        let video = draft.video.as_ref().unwrap();
        assert_eq!(video.duration, 3.5);
        assert_eq!(video.fps, 24);
        assert_eq!(video.movement, BloodMove::Turntable);
        let final_req = s.request(false).unwrap();
        assert_eq!(final_req.output, PathBuf::from("/tmp/kitchen-blender.mp4"));
        assert_eq!(final_req.samples, Some(40));
        assert_eq!(final_req.video.as_ref().unwrap().duration, 3.5);
        assert_eq!(final_req.view, BlenderView::Detail);
    }

    #[test]
    fn defaults_use_render_settings_view_and_output_names() {
        assert_eq!(view_from_settings(RenderView::Front), BlenderView::Front);
        assert_eq!(view_from_settings(RenderView::Detail), BlenderView::Detail);
        assert_eq!(
            view_from_settings(RenderView::ThreeQuarter),
            BlenderView::ThreeQuarter
        );
        assert_eq!(
            default_output(Path::new("/tmp/kitchen.cabprj"), "png"),
            PathBuf::from("/tmp/kitchen-blender.png")
        );
        assert_eq!(view_index(BlenderView::Detail), 2);
    }

    #[test]
    fn opening_without_a_saved_document_explains_the_problem() {
        let mut app = crate::App::default();
        app.open_blender_dialog();
        assert!(app.blender.is_none());
        assert!(
            app.error
                .as_deref()
                .is_some_and(|e| e.contains("Save the part")),
            "{:?}",
            app.error
        );
    }
}
