//! Render workspace window (`.cabredr`): output, camera, lights and material overrides.
//!
//! The document is the reproducible description of a picture; the PNG itself is produced by the
//! external `cabinetcraft-render` helper. The window launches the helper through the CLI adapter,
//! which carries the camera, opening, tone, safe-frame and projection settings. Changes go through
//! [`cabinetcraft_core::render_doc::execute`], like every other document, so the window stays a thin
//! adapter over the core commands.
//!
//! The environment map is stored and edited here and the helper can load it, but the shared CLI
//! adapter does not send the path or the intensity yet: the picture keeps the helper's studio
//! lighting until that adapter carries them. The field stays because the document is the source of
//! truth for the native renderer.
//!
//! By default one render action writes a pair: the same picture with every front closed and again
//! with every front open. The toggle is a window option, not a document field, so the .cabredr file
//! keeps describing its own single picture.

use std::path::{Path, PathBuf};

use cabinetcraft_core::design;
use cabinetcraft_core::render_doc::{LightKind, Projection, RenderDoc};
use eframe::egui::{self, Color32};
use serde_json::json;

/// Presets offered by the window: the value kept in the document and its label.
const PRESETS: [(&str, &str); 4] = [
    ("studio", "Studio"),
    ("wall-floor", "Wall and floor"),
    ("transparent", "Transparent"),
    ("detail", "Detail"),
];

/// Zoom written when the box is switched on: 1 fits the model, like the helper's detail factor.
const DEFAULT_ZOOM: f64 = 1.0;

/// The last rendered PNG, kept as a texture for the preview.
struct Preview {
    path: PathBuf,
    texture: egui::TextureHandle,
    size: egui::Vec2,
}

pub struct State {
    pub doc: RenderDoc,
    pub path: PathBuf,
    pub dirty: bool,
    error: Option<String>,
    status: String,
    preview: Option<Preview>,
    preview3d: crate::render_preview::State,
    /// Write a closed and an open picture from one render action; on by default.
    pair_renders: bool,
    /// Draft for a new material override; the table itself is the document map.
    material_name: String,
    material_value: String,
}

impl State {
    /// Opens an existing render document; a corrupt or foreign file is an error with the reason.
    pub fn open(path: &Path) -> Result<Self, String> {
        let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let doc = RenderDoc::load(&text)?;
        let source = resolve_source(path, &doc.source);
        Ok(State {
            doc,
            path: path.to_path_buf(),
            dirty: false,
            error: None,
            status: String::new(),
            preview: None,
            preview3d: crate::render_preview::State::load(&source.display().to_string()),
            pair_renders: true,
            material_name: String::new(),
            material_value: String::new(),
        })
    }

    pub fn save(&mut self) {
        if let Err(e) = self.doc.validate() {
            self.error = Some(e);
            return;
        }
        match cabinetcraft_core::write(&self.path, self.doc.save()) {
            Ok(()) => {
                self.dirty = false;
                self.error = None;
                self.status = crate::i18n::t(format!("Saved: {}", self.path.display()));
            }
            Err(e) => self.error = Some(format!("{}: {e}", self.path.display())),
        }
    }

    /// A core command: success marks the document dirty and clears the previous error.
    fn exec(&mut self, command: &str, args: serde_json::Value) {
        match cabinetcraft_core::render_doc::execute(&mut self.doc, command, &args) {
            Ok(_) => {
                self.dirty = true;
                self.error = None;
            }
            Err(e) => self.error = Some(e),
        }
    }

    /// For edits the commands do not cover (a light's kind): write the value, then validate.
    fn touch(&mut self) {
        self.dirty = true;
        self.error = self.doc.validate().err();
    }

    /// The source resolved next to the render document when it is stored as a relative path.
    pub(crate) fn source_path(&self) -> PathBuf {
        resolve_source(&self.path, &self.doc.source)
    }

    /// Copies the interactive preview camera into the document. Zoom is the helper's relative
    /// factor (1 fits), so the PNG and the preview share the same view.
    fn sync_camera(&mut self, camera: crate::render_preview::Camera) {
        let c = &mut self.doc.camera;
        // A newly opened document has no zoom; the preview is fitted (factor 1), which is the same
        // picture. Do not mark the file dirty until the user actually changes the view.
        let zoom = camera
            .zoom
            .filter(|z| (z - 1.0).abs() > 0.01 || c.zoom.is_some());
        let changed = (c.yaw - camera.yaw).abs() > 0.05
            || (c.pitch - camera.pitch).abs() > 0.05
            || (0..3).any(|k| (c.target[k] - camera.target[k]).abs() > 0.5)
            || c.zoom != zoom;
        if changed {
            c.yaw = camera.yaw;
            c.pitch = camera.pitch;
            c.target = camera.target;
            c.zoom = zoom;
            self.dirty = true;
        }
    }

    fn browse_source(&mut self) {
        let mut dialog = rfd::FileDialog::new()
            .add_filter(crate::i18n::t("CabinetCraft part"), &["cabprt", "dcraft"])
            .add_filter(crate::i18n::t("CabinetCraft project"), &["cabprj"]);
        if let Some(dir) = self.source_path().parent().filter(|p| p.is_dir()) {
            dialog = dialog.set_directory(dir);
        }
        if let Some(p) = dialog.pick_file() {
            self.doc.source = p.display().to_string();
            self.dirty = true;
            self.error = None;
        }
    }

    /// Dialog choices to the helper's shared arguments. The helper has no preset or background
    /// switch: those stay in the document for the native renderer, while the camera angles, tone,
    /// opening, safe frame, projection and environment map are passed through.
    fn options(&self) -> cabinetcraft_cli::render::RenderOptions {
        let camera = &self.doc.camera;
        cabinetcraft_cli::render::RenderOptions {
            width: self.doc.width,
            height: self.doc.height,
            view: Some((camera.yaw as f32, camera.pitch as f32)),
            shadows: self.doc.shadows,
            ceiling: self.doc.ceiling,
            front: false,
            detail: false,
            target: (camera.target != [0.0; 3]).then(|| camera.target.map(|v| v as f32)),
            // Same pass-through as the CLI's `renderdoc render`: one document, one picture.
            zoom: camera.zoom.map(|zoom| zoom as f32),
            supersample: None,
            open_doors: self.doc.open_doors as f32,
            open_drawers: self.doc.open_drawers as f32,
            projection: camera.projection,
            exposure: self.doc.exposure as f32,
            white_balance: self.doc.white_balance,
            safe_frame: self.doc.safe_frame,
            environment: self.doc.environment.as_deref().map(|path| {
                resolve_source(&self.path, path)
                    .to_string_lossy()
                    .into_owned()
            }),
            environment_intensity: self.doc.environment_intensity as f32,
        }
    }

    /// The two passes of a pair: the same options with every front closed, then fully open. The
    /// document's own opening stays the source for its single render, so the pair ignores it.
    fn pair_options(
        &self,
    ) -> (
        cabinetcraft_cli::render::RenderOptions,
        cabinetcraft_cli::render::RenderOptions,
    ) {
        let mut closed = self.options();
        closed.open_doors = 0.0;
        closed.open_drawers = 0.0;
        let open = cabinetcraft_cli::render::RenderOptions {
            open_doors: 1.0,
            open_drawers: 1.0,
            ..closed.clone()
        };
        (closed, open)
    }

    fn render(&mut self, ctx: &egui::Context) {
        if let Err(e) = self.doc.validate() {
            self.error = Some(e);
            return;
        }
        if self.doc.source.trim().is_empty() {
            self.error = Some(crate::i18n::t(
                "The render document has no source: choose a .cabprt part first",
            ));
            return;
        }
        let source = self.source_path();
        if !design::is_part_file(&source)
            && !source
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case(design::PROJECT_EXT))
        {
            self.error = Some(crate::i18n::t(format!(
                "The source must be a CabinetCraft part (.cabprt) or project (.cabprj): {}",
                source.display()
            )));
            return;
        }
        if !source.is_file() {
            self.error = Some(crate::i18n::t(format!(
                "Source not found: {}",
                source.display()
            )));
            return;
        }
        let name = self.doc.name.trim();
        let name = if name.is_empty() {
            source
                .file_stem()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_else(|| "render".into())
        } else {
            name.to_string()
        };
        let mut dialog = rfd::FileDialog::new()
            .add_filter(crate::i18n::t("PNG image"), &["png"])
            .set_file_name(format!("{name}.png"));
        if let Some(dir) = source.parent().filter(|p| p.is_dir()) {
            dialog = dialog.set_directory(dir);
        }
        let Some(mut output) = dialog.save_file() else {
            return;
        };
        if output.extension().is_none() {
            output.set_extension("png");
        }
        if self.pair_renders {
            self.render_pair(ctx, &source, &output);
            return;
        }
        match cabinetcraft_cli::render::run_source(&source, &output, &self.options()) {
            Ok(()) => {
                self.error = None;
                self.status = crate::i18n::t(format!("Rendered: {}", output.display()));
                self.load_preview(ctx, &output);
            }
            Err(e) => self.error = Some(e),
        }
    }

    /// The paired render: one picture with every door and drawer shut, one with them fully open.
    /// Both passes go through the shared adapter, so the project-to-part conversion stays in one
    /// place; the chosen file is only the base name.
    fn render_pair(&mut self, ctx: &egui::Context, source: &Path, output: &Path) {
        let (closed_path, open_path) = pair_paths(output);
        let (closed, open) = self.pair_options();
        if let Err(e) = cabinetcraft_cli::render::run_source(source, &closed_path, &closed) {
            self.error = Some(format!("{}: {e}", closed_path.display()));
            return;
        }
        match cabinetcraft_cli::render::run_source(source, &open_path, &open) {
            Ok(()) => {
                self.error = None;
                self.status = crate::i18n::t(format!(
                    "Rendered closed and open: {} and {}",
                    closed_path.display(),
                    open_path.display()
                ));
                self.load_preview(ctx, &open_path);
            }
            Err(e) => self.error = Some(format!("{}: {e}", open_path.display())),
        }
    }

    /// Downscaled preview of the rendered PNG; a decode failure only drops the preview.
    fn load_preview(&mut self, ctx: &egui::Context, path: &Path) {
        let Ok(image) = image::open(path) else {
            self.preview = None;
            return;
        };
        let image = image.thumbnail(1280, 960).to_rgba8();
        let size = [image.width() as usize, image.height() as usize];
        let color = egui::ColorImage::from_rgba_unmultiplied(size, image.as_raw());
        let texture = ctx.load_texture(
            format!("render-preview {}", path.display()),
            color,
            egui::TextureOptions::LINEAR,
        );
        self.preview = Some(Preview {
            path: path.to_path_buf(),
            size: egui::vec2(size[0] as f32, size[1] as f32),
            texture,
        });
    }

    fn toolbar(&mut self, ui: &mut egui::Ui) -> bool {
        let mut open_blender = false;
        ui.horizontal(|ui| {
            if ui.button(crate::i18n::t("Save")).clicked() {
                self.save();
            }
            if ui.button(crate::i18n::t("Render PNG…")).clicked() {
                self.render(ui.ctx());
            }
            if ui.button(crate::i18n::t("Render with Blender…")).clicked() {
                open_blender = true;
            }
            if self.dirty {
                ui.colored_label(Color32::from_rgb(220, 160, 60), "*");
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(self.path.display().to_string());
            });
        });
        open_blender
    }

    fn source_ui(&mut self, ui: &mut egui::Ui) {
        ui.heading(crate::i18n::t("Source"));
        crate::editors::field_label(ui, "Path");
        ui.horizontal(|ui| {
            let width = (ui.available_width() - 92.0).max(80.0);
            if ui
                .add(egui::TextEdit::singleline(&mut self.doc.source).desired_width(width))
                .changed()
            {
                self.dirty = true;
            }
            if ui.button(crate::i18n::t("Browse…")).clicked() {
                self.browse_source();
            }
        });
    }

    fn output_ui(&mut self, ui: &mut egui::Ui) {
        ui.heading(crate::i18n::t("Output"));
        let (mut width, mut height) = (self.doc.width, self.doc.height);
        egui::Grid::new("render_doc_size")
            .num_columns(2)
            .spacing([8.0, 4.0])
            .show(ui, |ui| {
                crate::editors::field_label(ui, "Width");
                crate::expr::add(ui, &mut width, |d| {
                    d.range(320..=16384).speed(10.0).suffix(" px")
                });
                ui.end_row();
                crate::editors::field_label(ui, "Height");
                crate::expr::add(ui, &mut height, |d| {
                    d.range(200..=16384).speed(10.0).suffix(" px")
                });
                ui.end_row();
            });
        if width != self.doc.width || height != self.doc.height {
            self.exec("render.set", json!({"width": width, "height": height}));
        }

        let mut preset = self.doc.preset.clone();
        ui.horizontal(|ui| {
            ui.label(crate::i18n::t("Preset"));
            egui::ComboBox::from_id_salt("render_doc_preset")
                .selected_text(preset_label(&self.doc.preset))
                .width(170.0)
                .show_ui(ui, |ui| {
                    for (value, label) in PRESETS {
                        ui.selectable_value(&mut preset, value.to_string(), crate::i18n::t(label));
                    }
                });
        });
        let mut shadows = self.doc.shadows;
        if ui
            .checkbox(&mut shadows, crate::i18n::t("Shadows"))
            .changed()
        {
            self.exec("render.set", json!({"shadows": shadows}));
        }
        let mut ceiling = self.doc.ceiling;
        if ui
            .checkbox(&mut ceiling, crate::i18n::t("Ceiling"))
            .changed()
        {
            self.exec("render.set", json!({"ceiling": ceiling}));
        }
        if preset != self.doc.preset {
            self.exec("render.set", json!({"preset": preset}));
        }

        ui.horizontal(|ui| {
            ui.label(crate::i18n::t("Background"));
            let mut background = self.doc.background;
            if ui.color_edit_button_srgb(&mut background).changed() {
                self.exec("render.set", json!({"background": background}));
            }
        });
        note(
            ui,
            crate::i18n::t(
                "Preset and background are kept for the native renderer; the PNG helper renders the three-quarter studio view.",
            ),
        );
    }

    fn camera_ui(&mut self, ui: &mut egui::Ui) {
        ui.heading(crate::i18n::t("Camera"));
        let mut projection = self.doc.camera.projection;
        ui.horizontal(|ui| {
            ui.label(crate::i18n::t("Projection"));
            egui::ComboBox::from_id_salt("render_doc_projection")
                .selected_text(projection_label(projection))
                .width(140.0)
                .show_ui(ui, |ui| {
                    ui.selectable_value(
                        &mut projection,
                        Projection::Perspective,
                        crate::i18n::t("Perspective"),
                    );
                    ui.selectable_value(
                        &mut projection,
                        Projection::Orthographic,
                        crate::i18n::t("Orthographic"),
                    );
                });
        });
        note(
            ui,
            crate::i18n::t("Orthographic keeps parallel edges; perspective matches the eye."),
        );
        if self.doc.camera.projection == Projection::Perspective {
            note(
                ui,
                crate::i18n::t(
                    "The preview is always parallel, so the saved perspective only affects the PNG.",
                ),
            );
        }
        if projection != self.doc.camera.projection {
            self.exec(
                "render.set",
                json!({"projection": projection_name(projection)}),
            );
        }

        let (mut yaw, mut pitch) = (self.doc.camera.yaw, self.doc.camera.pitch);
        let mut angles_changed = false;
        ui.horizontal(|ui| {
            ui.label(crate::i18n::t("Yaw"));
            angles_changed |= ui
                .add(
                    egui::DragValue::new(&mut yaw)
                        .range(-180.0..=180.0)
                        .speed(1.0)
                        .suffix("°"),
                )
                .changed();
            ui.label(crate::i18n::t("Pitch"));
            angles_changed |= ui
                .add(
                    egui::DragValue::new(&mut pitch)
                        .range(-89.9..=89.9)
                        .speed(1.0)
                        .suffix("°"),
                )
                .changed();
        });
        if angles_changed {
            self.exec("camera.set", json!({"yaw": yaw, "pitch": pitch}));
        }

        let mut target = self.doc.camera.target;
        let mut target_changed = false;
        ui.label(crate::i18n::t("Target"));
        egui::Grid::new("render_doc_target")
            .num_columns(2)
            .spacing([8.0, 4.0])
            .show(ui, |ui| {
                for (axis, value) in ["X", "Y", "Z"].into_iter().zip(target.iter_mut()) {
                    crate::editors::field_label(ui, axis);
                    target_changed |=
                        crate::expr::add(ui, value, |d| d.speed(10.0).suffix(" mm")).changed();
                    ui.end_row();
                }
            });
        if ui
            .button(crate::i18n::t("Origin"))
            .on_hover_text(crate::i18n::t("Reset the camera target to the origin"))
            .clicked()
        {
            target = [0.0; 3];
            target_changed = true;
        }
        if target_changed {
            self.exec("camera.set", json!({"target": target}));
        }

        let mut zoom_on = self.doc.camera.zoom.is_some();
        let mut zoom = self.doc.camera.zoom.unwrap_or(DEFAULT_ZOOM);
        // Some(None) clears the zoom, Some(Some(v)) sets it: the command treats null as "fit the part".
        let mut set_zoom: Option<Option<f64>> = None;
        ui.horizontal(|ui| {
            if ui.checkbox(&mut zoom_on, crate::i18n::t("Zoom")).changed() {
                set_zoom = Some(zoom_on.then_some(zoom));
            }
            if zoom_on
                && ui
                    .add(
                        egui::DragValue::new(&mut zoom)
                            .range(0.01..=100.0)
                            .speed(0.05)
                            .suffix(" mm/px"),
                    )
                    .changed()
            {
                set_zoom = Some(Some(zoom));
            }
        });
        if zoom_on {
            note(
                ui,
                crate::i18n::t("Millimetres per pixel; smaller is closer"),
            );
        } else {
            note(ui, crate::i18n::t("The camera fits the part"));
        }
        if let Some(zoom) = set_zoom {
            self.exec("camera.set", json!({"zoom": zoom}));
        }
    }

    /// The look of the picture: exposure, white balance, environment map and safe frame. Saved in
    /// the document so the native renderer and the PNG read the same values. Exposure, white balance
    /// and the safe frame reach the PNG now; the helper can also load an equirectangular
    /// environment, but the shared CLI adapter does not pass it yet, and HDRI download is a later
    /// task.
    fn tone_ui(&mut self, ui: &mut egui::Ui) {
        ui.heading(crate::i18n::t("Exposure and environment"));
        let mut exposure = self.doc.exposure;
        let mut white_balance = self.doc.white_balance;
        let mut safe_frame = self.doc.safe_frame;
        let mut changed = false;
        egui::Grid::new("render_doc_tone")
            .num_columns(2)
            .spacing([8.0, 4.0])
            .show(ui, |ui| {
                ui.label(crate::i18n::t("Exposure"));
                changed |= ui
                    .add(
                        egui::DragValue::new(&mut exposure)
                            .range(-5.0..=5.0)
                            .speed(0.05)
                            .suffix(" EV"),
                    )
                    .changed();
                ui.end_row();
                ui.label(crate::i18n::t("White balance"));
                changed |= ui
                    .add(
                        egui::DragValue::new(&mut white_balance)
                            .range(2000..=12000)
                            .speed(25.0)
                            .suffix(" K"),
                    )
                    .changed();
                ui.end_row();
            });
        changed |= ui
            .checkbox(&mut safe_frame, crate::i18n::t("Safe frame"))
            .changed();
        if changed {
            self.exec("render.set", json!({"exposure": exposure, "white_balance": white_balance, "safe_frame": safe_frame}));
        }

        let mut environment = self.doc.environment.clone().unwrap_or_default();
        let mut intensity = self.doc.environment_intensity;
        ui.label(crate::i18n::t("Environment"));
        let environment_changed = ui
            .add(egui::TextEdit::singleline(&mut environment).desired_width(f32::INFINITY))
            .changed();
        let mut intensity_changed = false;
        ui.horizontal(|ui| {
            ui.label(crate::i18n::t("Environment intensity"));
            intensity_changed = ui
                .add(
                    egui::DragValue::new(&mut intensity)
                        .range(0.0..=4.0)
                        .speed(0.05),
                )
                .changed();
        });
        if environment_changed {
            // An empty field stores no map: the command turns the blank path into none.
            self.exec("render.set", json!({"environment": environment.trim()}));
        } else if intensity_changed {
            self.exec("render.set", json!({"environment_intensity": intensity}));
        }
        note(
            ui,
            crate::i18n::t(
                "An equirectangular PNG, JPEG or WebP, resolved relative to this document.",
            ),
        );
        note(
            ui,
            crate::i18n::t(
                "The PNG helper loads it as an environment map; the interactive preview keeps its studio lighting.",
            ),
        );
    }

    /// Global opening of every door and drawer; the fraction is saved in the document, unlike the
    /// viewport's animation, so the PNG can be reproduced.
    fn opening_ui(&mut self, ui: &mut egui::Ui) {
        ui.heading(crate::i18n::t("Open doors and drawers"));
        note(
            ui,
            crate::i18n::t(
                "Applied to every door and drawer; saved in the .cabredr file so the picture stays reproducible.",
            ),
        );
        if let Some(doors) = opening_row(ui, "Doors", self.doc.open_doors) {
            self.exec("render.set", json!({"open_doors": doors}));
        }
        if let Some(drawers) = opening_row(ui, "Drawers", self.doc.open_drawers) {
            self.exec("render.set", json!({"open_drawers": drawers}));
        }
        ui.checkbox(&mut self.pair_renders, crate::i18n::t("Closed + open"))
            .on_hover_text(crate::i18n::t(
                "Writes two pictures: every door and drawer fully closed, then fully open",
            ));
        if self.pair_renders {
            note(
                ui,
                crate::i18n::t(
                    "The chosen name is the base: -closed.png and -open.png are written next to it.",
                ),
            );
        }
    }

    fn lights_ui(&mut self, ui: &mut egui::Ui) {
        ui.heading(crate::i18n::t("Lights"));
        ui.horizontal(|ui| {
            if ui.button(crate::i18n::t("Add sun")).clicked() {
                self.exec("light.add", json!({"name": "Sun", "kind": "sun", "at": [-0.4, -0.8, -0.35], "intensity": 1.0, "shadows": true}));
            }
            if ui.button(crate::i18n::t("Add point")).clicked() {
                self.exec("light.add", json!({"name": "Point", "kind": "point", "at": [0.0, 2000.0, 0.0], "intensity": 0.6, "shadows": true}));
            }
        });
        note(
            ui,
            crate::i18n::t(
                "A sun's position is its direction; a new point light sits two metres above the floor.",
            ),
        );
        let ids: Vec<u32> = self.doc.lights.iter().map(|l| l.id).collect();
        for id in ids {
            let Some(index) = self.doc.lights.iter().position(|l| l.id == id) else {
                continue;
            };
            let mut light = self.doc.lights[index].clone();
            let mut changed = false;
            let mut remove = false;
            egui::Frame::group(ui.style()).show(ui, |ui| {
                ui.horizontal(|ui| {
                    let width = (ui.available_width() - 32.0).max(80.0);
                    changed |= ui
                        .add(
                            egui::TextEdit::singleline(&mut light.name)
                                .hint_text(crate::i18n::t("Name"))
                                .desired_width(width),
                        )
                        .changed();
                    if ui
                        .button("×")
                        .on_hover_text(crate::i18n::t("Remove light"))
                        .clicked()
                    {
                        remove = true;
                    }
                });
                egui::Grid::new(("render_doc_light", id))
                    .num_columns(2)
                    .spacing([8.0, 4.0])
                    .show(ui, |ui| {
                        ui.label(crate::i18n::t("Kind"));
                        let mut kind = light.kind;
                        egui::ComboBox::from_id_salt(("render_doc_light_kind", id))
                            .selected_text(kind_label(kind))
                            .width(140.0)
                            .show_ui(ui, |ui| {
                                ui.selectable_value(
                                    &mut kind,
                                    LightKind::Sun,
                                    crate::i18n::t("Sun"),
                                );
                                ui.selectable_value(
                                    &mut kind,
                                    LightKind::Point,
                                    crate::i18n::t("Point"),
                                );
                            });
                        if kind != light.kind {
                            light.kind = kind;
                            changed = true;
                        }
                        ui.end_row();
                        ui.label(crate::i18n::t("Intensity"));
                        changed |= ui
                            .add(
                                egui::DragValue::new(&mut light.intensity)
                                    .range(0.0..=10.0)
                                    .speed(0.05),
                            )
                            .changed();
                        ui.end_row();
                        ui.label(crate::i18n::t("Color"));
                        changed |= ui.color_edit_button_srgb(&mut light.color).changed();
                        ui.end_row();
                        ui.label(crate::i18n::t("Shadows"));
                        changed |= ui.checkbox(&mut light.shadows, "").changed();
                        ui.end_row();
                        for (axis, value) in ["X", "Y", "Z"].into_iter().zip(light.at.iter_mut()) {
                            crate::editors::field_label(ui, axis);
                            changed |= crate::expr::add(ui, value, |d| d.speed(10.0).suffix(" mm"))
                                .changed();
                            ui.end_row();
                        }
                    });
            });

            if remove {
                self.exec("light.remove", json!({"id": id}));
            } else if changed {
                // light.set has no kind: write the whole light and validate as the command would.
                self.doc.lights[index] = light;
                self.touch();
            }
        }
    }

    fn materials_ui(&mut self, ui: &mut egui::Ui) {
        ui.heading(crate::i18n::t("Material overrides"));
        note(
            ui,
            crate::i18n::t("Source material name -> texture path or colour"),
        );
        let keys: Vec<String> = self.doc.materials.keys().cloned().collect();
        if keys.is_empty() {
            ui.label(crate::i18n::t(
                "No overrides: source materials render as saved",
            ));
        } else {
            for key in keys {
                let mut value = self.doc.materials.get(&key).cloned().unwrap_or_default();
                let mut changed = false;
                let mut remove = false;
                egui::Frame::group(ui.style()).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(&key);
                        if ui
                            .button("×")
                            .on_hover_text(crate::i18n::t("Remove override"))
                            .clicked()
                        {
                            remove = true;
                        }
                    });
                    if ui
                        .add(egui::TextEdit::singleline(&mut value).desired_width(f32::INFINITY))
                        .changed()
                    {
                        changed = true;
                    }
                });
                if changed {
                    self.exec(
                        "material.set",
                        json!({"name": key.as_str(), "value": value}),
                    );
                }
                if remove {
                    self.exec("material.remove", json!({"name": key.as_str()}));
                }
            }
        }
        crate::editors::field_label(ui, "Material");
        ui.add(
            egui::TextEdit::singleline(&mut self.material_name)
                .hint_text(crate::i18n::t("Material"))
                .desired_width(f32::INFINITY),
        );
        crate::editors::field_label(ui, "Value");
        ui.add(
            egui::TextEdit::singleline(&mut self.material_value)
                .hint_text(crate::i18n::t("oak.png or #a0703c"))
                .desired_width(f32::INFINITY),
        );
        let ready = !self.material_name.trim().is_empty() && !self.material_value.trim().is_empty();
        if ui
            .add_enabled(ready, egui::Button::new(crate::i18n::t("Add override")))
            .clicked()
        {
            let name = self.material_name.trim().to_string();
            let value = self.material_value.trim().to_string();
            self.exec("material.set", json!({"name": name, "value": value}));
            self.material_name.clear();
            self.material_value.clear();
        }
    }

    fn preview_ui(&self, ui: &mut egui::Ui) {
        let Some(preview) = &self.preview else { return };
        ui.separator();
        ui.label(crate::i18n::t("Last render"));
        ui.add(egui::Label::new(preview.path.display().to_string()).truncate());
        let max = egui::vec2(ui.available_width().max(1.0), 480.0);
        let scale = (max.x / preview.size.x)
            .min(max.y / preview.size.y)
            .min(1.0);
        ui.image(egui::load::SizedTexture::new(
            preview.texture.id(),
            preview.size * scale,
        ));
    }
}

/// The two files a paired render writes: the chosen path without its extension, suffixed
/// `-closed` and `-open`. A missing extension means PNG, and an explicit one is kept, so
/// `kitchen.png` and `kitchen` both become `kitchen-closed.png` and `kitchen-open.png`.
fn pair_paths(output: &Path) -> (PathBuf, PathBuf) {
    (suffixed(output, "-closed"), suffixed(output, "-open"))
}

/// `output` with `suffix` before its extension; a path without an extension is treated as PNG.
fn suffixed(output: &Path, suffix: &str) -> PathBuf {
    let mut name = output
        .file_stem()
        .unwrap_or_else(|| std::ffi::OsStr::new("render"))
        .to_os_string();
    name.push(suffix);
    match output.extension() {
        Some(extension) => {
            name.push(".");
            name.push(extension);
        }
        None => name.push(".png"),
    }
    output.with_file_name(name)
}

/// Resolves a source stored relative to the `.cabredr` file.
fn resolve_source(project: &Path, source: &str) -> PathBuf {
    let source = Path::new(source.trim());
    if source.is_absolute() {
        source.to_path_buf()
    } else {
        project
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .map_or_else(|| source.to_path_buf(), |dir| dir.join(source))
    }
}

/// One opening row: a toggle and a 0–100 % slider. Returns the new fraction when it changed.
fn opening_row(ui: &mut egui::Ui, label: &str, value: f64) -> Option<f64> {
    let mut fraction = value;
    let mut percent = value * 100.0;
    let mut changed = false;
    ui.horizontal(|ui| {
        let mut open = value > 0.0;
        if ui.checkbox(&mut open, crate::i18n::t(label)).changed() {
            fraction = if open { 1.0 } else { 0.0 };
            percent = fraction * 100.0;
            changed = true;
        }
        if ui
            .add_enabled(
                open,
                egui::Slider::new(&mut percent, 0.0..=100.0)
                    .suffix(" %")
                    .fixed_decimals(0),
            )
            .changed()
        {
            fraction = (percent / 100.0).clamp(0.0, 1.0);
            changed = true;
        }
    });
    changed.then_some(fraction)
}

fn preset_label(preset: &str) -> String {
    PRESETS
        .iter()
        .find(|(value, _)| *value == preset)
        .map_or_else(|| preset.to_string(), |(_, label)| crate::i18n::t(label))
}

fn kind_label(kind: LightKind) -> String {
    crate::i18n::t(match kind {
        LightKind::Sun => "Sun",
        LightKind::Point => "Point",
    })
}

/// The lowercase name the document stores, matching the serde rename.
fn projection_name(projection: Projection) -> &'static str {
    match projection {
        Projection::Perspective => "perspective",
        Projection::Orthographic => "orthographic",
    }
}

fn projection_label(projection: Projection) -> String {
    crate::i18n::t(match projection {
        Projection::Perspective => "Perspective",
        Projection::Orthographic => "Orthographic",
    })
}

/// Weak note text that wraps inside the narrow settings column.
fn note(ui: &mut egui::Ui, text: impl Into<String>) {
    ui.add(egui::Label::new(egui::RichText::new(text).weak()).wrap());
}

/// Shows the render window; `open` goes false when the user closes it.
/// Content of the render tab.
pub fn panel(ui: &mut egui::Ui, frame: &eframe::Frame, state: &mut State) -> bool {
    let open_blender = state.toolbar(ui);
    if let Some(e) = &state.error {
        ui.colored_label(Color32::from_rgb(230, 100, 100), e.as_str());
    } else if !state.status.is_empty() {
        ui.label(state.status.as_str());
    }
    ui.separator();
    egui::Panel::left("render_settings")
        .resizable(true)
        .default_size(360.0)
        .size_range(300.0..=480.0)
        .show(ui, |ui| {
            egui::ScrollArea::vertical()
                .id_salt("render_doc_body")
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    state.source_ui(ui);
                    ui.separator();
                    state.output_ui(ui);
                    ui.separator();
                    state.camera_ui(ui);
                    ui.separator();
                    state.tone_ui(ui);
                    ui.separator();
                    state.opening_ui(ui);
                    ui.separator();
                    state.lights_ui(ui);
                    ui.separator();
                    state.materials_ui(ui);
                    state.preview_ui(ui);
                });
        });
    egui::CentralPanel::default().show(ui, |ui| {
        state.preview3d.source = state.source_path().display().to_string();
        ui.heading(crate::i18n::t("3D preview"));
        let camera = state
            .preview3d
            .show(ui, frame, state.doc.open_doors, state.doc.open_drawers);
        state.sync_camera(camera);
    });
    open_blender
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state(doc: RenderDoc) -> State {
        State {
            doc,
            path: PathBuf::new(),
            dirty: false,
            error: None,
            status: String::new(),
            preview: None,
            preview3d: crate::render_preview::State::load(""),
            pair_renders: true,
            material_name: String::new(),
            material_value: String::new(),
        }
    }

    fn value<'a>(arguments: &'a [String], flag: &str) -> Option<&'a str> {
        arguments
            .iter()
            .position(|argument| argument == flag)
            .and_then(|at| arguments.get(at + 1))
            .map(String::as_str)
    }

    #[test]
    fn tone_flags_reach_the_helper_only_when_they_change_the_picture() {
        // A document from before the tone fields: the helper keeps its neutral defaults.
        let mut doc = RenderDoc::new("Test", "part.cabprt");
        let plain = cabinetcraft_cli::render::arguments(&state(doc.clone()).options());
        assert_eq!(value(&plain, "--exposure"), None);
        assert_eq!(value(&plain, "--white-balance"), None);
        assert!(
            !plain
                .iter()
                .any(|argument| argument == "--safe-frame" || argument == "--orthographic")
        );

        doc.exposure = 1.25;
        doc.white_balance = 3200;
        doc.safe_frame = true;
        doc.camera.projection = Projection::Orthographic;
        let tuned = cabinetcraft_cli::render::arguments(&state(doc).options());
        assert_eq!(value(&tuned, "--exposure"), Some("1.25"));
        assert_eq!(value(&tuned, "--white-balance"), Some("3200"));
        assert!(tuned.iter().any(|argument| argument == "--safe-frame"));
        assert!(tuned.iter().any(|argument| argument == "--orthographic"));
    }

    #[test]
    fn pair_paths_suffix_the_base_and_keep_the_extension() {
        // The chosen name is the base: the extension moves behind the suffix.
        let (closed, open) = pair_paths(Path::new("/tmp/opencode/kitchen-test/kitchen.png"));
        assert_eq!(
            closed,
            Path::new("/tmp/opencode/kitchen-test/kitchen-closed.png")
        );
        assert_eq!(
            open,
            Path::new("/tmp/opencode/kitchen-test/kitchen-open.png")
        );

        // A name without an extension still gets PNG pictures.
        let (closed, open) = pair_paths(Path::new("/tmp/opencode/kitchen-test/kitchen"));
        assert_eq!(
            closed,
            Path::new("/tmp/opencode/kitchen-test/kitchen-closed.png")
        );
        assert_eq!(
            open,
            Path::new("/tmp/opencode/kitchen-test/kitchen-open.png")
        );

        // Dots inside the base stay part of it, and an explicit extension is kept as chosen.
        let (closed, open) = pair_paths(Path::new("plan.v2.PNG"));
        assert_eq!(closed, Path::new("plan.v2-closed.PNG"));
        assert_eq!(open, Path::new("plan.v2-open.PNG"));
    }

    #[test]
    fn pair_options_close_and_open_every_front() {
        // A document with its own opening: the pair still renders shut and then fully open.
        let mut doc = RenderDoc::new("Test", "part.cabprt");
        doc.open_doors = 0.4;
        doc.open_drawers = 0.75;
        let (closed, open) = state(doc).pair_options();
        assert_eq!((closed.open_doors, closed.open_drawers), (0.0, 0.0));
        assert_eq!((open.open_doors, open.open_drawers), (1.0, 1.0));
        // Only the opening differs: the same camera, size, tone and environment.
        assert_eq!(
            cabinetcraft_cli::render::RenderOptions {
                open_doors: 1.0,
                open_drawers: 1.0,
                ..closed.clone()
            },
            open
        );

        // The helper arguments carry exactly those fractions: none for closed, 1 for open.
        let closed_arguments = cabinetcraft_cli::render::arguments(&closed);
        assert!(
            !closed_arguments
                .iter()
                .any(|argument| argument == "--open-doors" || argument == "--open-drawers")
        );
        let open_arguments = cabinetcraft_cli::render::arguments(&open);
        assert_eq!(value(&open_arguments, "--open-doors"), Some("1"));
        assert_eq!(value(&open_arguments, "--open-drawers"), Some("1"));
    }
}
