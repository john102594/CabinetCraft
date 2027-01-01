//! Interactive 3D preview for the Render tab (UI-010).
//!
//! The preview owns a viewport over the parts of a `.cabprt` part (or `.dcraft`) or a `.cabprj`
//! project. The caller shows it, then writes the returned camera into the render document. It lives
//! outside `render_doc.rs` so the render window is only one user of the preview.
//!
//! The viewport camera is a parallel projection (millimetres per pixel): an orthographic render
//! document matches it, while a perspective document can only be previewed approximately here. The
//! viewport camera API has no perspective mode, so the window reports the difference instead of
//! faking it.
//!
//! The preview also ignores the render document's environment map and lights the parts with the
//! viewport's own studio lighting. An HDRI-lit PNG therefore looks different from the preview even
//! when the camera matches; the window says so instead of pretending a shared environment.
//!
//! Wiring assumptions:
//! - `main.rs` declares `mod render_preview;` (it does not yet, so `cargo check` ignores this file).
//! - `State::source` is the path the window resolved. A source stored relative to a `.cabredr`
//!   must be resolved by the caller first, like `render_doc::State::source_path` does.
//! - `show` needs a bounded area: in a normal panel it uses the remaining space, while inside a
//!   vertical `ScrollArea` the available height is infinite and the fallback height is used.
//! - Units of [`Camera`] are the render document's: degrees, millimetres, millimetres per pixel.

use std::path::Path;

use cabinetcraft_core::assembly::Assembly;
use cabinetcraft_core::design::{self, Part, Project};
use eframe::egui::{self, Color32};

/// Height used when the surrounding layout offers no finite height (a scroll area, for example).
const FALLBACK_HEIGHT: f32 = 480.0;
/// Width used when the surrounding layout offers no finite width.
const FALLBACK_WIDTH: f32 = 640.0;
/// Error text colour, the same as the render window uses.
const ERROR: Color32 = Color32::from_rgb(230, 100, 100);

/// Camera of the render document: degrees, millimetres, millimetres per pixel.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Camera {
    /// Degrees around the vertical axis.
    pub yaw: f64,
    /// Degrees above the horizon.
    pub pitch: f64,
    /// Look-at point in project millimetres.
    pub target: [f64; 3],
    /// Relative zoom factor: 1 fits the model, 2 is twice as close (same meaning as the helper).
    pub zoom: Option<f64>,
}

/// The source, the parts built from it and the viewport that shows them.
pub struct State {
    /// Source `.cabprt` (or `.dcraft`) part or `.cabprj` project. Changing it reloads on the next `show`.
    pub source: String,
    /// What `parts` was built from; `show` reloads when it differs from `source`.
    loaded: Option<String>,
    parts: Vec<Part>,
    /// Hinge positions from the source part, for the door swing.
    hinges: Vec<[f64; 3]>,
    /// 3D components and hardware placed in the part or project.
    furniture: Vec<crate::viewport::FurnView>,
    /// Bumped on every load so the viewport rebuilds its mesh.
    revision: u64,
    viewport: crate::viewport::Viewport,
    /// Scale the viewport uses when the whole model is fitted; relative zoom is this over the current one.
    fit_mm_per_px: f32,
    /// Why the source cannot be loaded, if it cannot.
    error: Option<String>,
}

impl State {
    /// Builds the parts of `source` once. A broken source stays an error until `reload`.
    pub fn load(source: &str) -> Self {
        let mut state = State {
            source: source.to_string(),
            loaded: None,
            parts: Vec::new(),
            hinges: Vec::new(),
            furniture: Vec::new(),
            revision: 0,
            viewport: crate::viewport::Viewport::default(),
            fit_mm_per_px: 0.0,
            error: None,
        };
        state.reload();
        state
    }

    /// Shows the toolbar and the 3D viewport and returns the camera for the render document.
    ///
    /// LMB drag orbits, RMB or MMB drag pans and the wheel zooms, exactly as in the model window.
    /// Nothing is selected and clicks are not used.
    pub fn show(
        &mut self,
        ui: &mut egui::Ui,
        frame: &eframe::Frame,
        open_doors: f64,
        open_drawers: f64,
    ) -> Camera {
        if self.loaded.as_deref() != Some(self.source.as_str()) {
            self.reload();
        }
        if self.parts.is_empty() {
            self.viewport.opening = None;
        } else {
            let motions = design::motion::motions(&self.parts, &self.hinges);
            let clash = vec![false; self.parts.len()];
            self.viewport.opening = Some(crate::viewport::Opening {
                revision: self.revision,
                motions: std::sync::Arc::new(motions),
                f: 0.0,
                f_doors: Some(open_doors as f32),
                f_drawers: Some(open_drawers as f32),
                clash: std::sync::Arc::new(clash),
            });
        }
        ui.horizontal(|ui| {
            let fit = ui
                .button(crate::i18n::t("Fit"))
                .on_hover_text(crate::i18n::t("Fit the model in the preview"));
            if fit.clicked() {
                self.fit();
            }
            let reload = ui
                .button(crate::i18n::t("Reload"))
                .on_hover_text(crate::i18n::t("Read the source again from disk"));
            if reload.clicked() {
                self.reload();
            }
        });
        if let Some(error) = &self.error {
            ui.colored_label(ERROR, error.as_str());
        }
        // The viewport takes all the space it is given, so give it a finite one even inside a scroll area.
        let size = egui::vec2(
            finite(ui.available_width(), FALLBACK_WIDTH),
            finite(ui.available_height(), FALLBACK_HEIGHT),
        );
        self.viewport.furniture = self.furniture.clone();
        let parts: &[Part] = &self.parts;
        let revision = self.revision;
        let was_fitting = self.viewport.needs_fit();
        let viewport = &mut self.viewport;
        let _ = ui.allocate_ui_with_layout(size, egui::Layout::top_down(egui::Align::Min), |ui| {
            // No selection: the click is deliberately ignored.
            let _ = viewport.show(ui, frame, parts, revision, &[], |_| false);
        });
        if (was_fitting || self.fit_mm_per_px <= 0.0)
            && viewport_camera_valid(self.viewport.camera.mm_per_px)
        {
            self.fit_mm_per_px = self.viewport.camera.mm_per_px;
        }
        self.camera()
    }

    /// Reads the source again; the framing follows the new scene when it loads.
    pub fn reload(&mut self) {
        // Mark it loaded first: a missing or broken file must not be retried on every frame.
        self.loaded = Some(self.source.clone());
        match load_parts(&self.source) {
            Ok(scene) => {
                self.parts = scene.parts;
                self.hinges = scene.hinges;
                self.furniture = scene.furniture;
                self.revision = self.revision.wrapping_add(1);
                self.error = None;
                // The new scene can sit anywhere: never keep the old framing.
                self.viewport.refit();
            }
            Err(error) => {
                self.parts.clear();
                self.furniture.clear();
                self.revision = self.revision.wrapping_add(1);
                self.error = Some(error);
            }
        }
    }

    /// Fits the model in the viewport on the next frame.
    pub fn fit(&mut self) {
        self.fit_mm_per_px = 0.0;
        self.viewport.refit();
    }

    /// The current viewport camera in the render document's units.
    fn camera(&self) -> Camera {
        let camera = self.viewport.camera;
        let yaw = f64::from(camera.yaw.to_degrees());
        let pitch = f64::from(camera.pitch.to_degrees());
        let zoom = if viewport_camera_valid(self.fit_mm_per_px)
            && viewport_camera_valid(camera.mm_per_px)
        {
            f64::from(self.fit_mm_per_px / camera.mm_per_px)
        } else {
            1.0
        };
        Camera {
            // Keep whatever is written into the document inside the ranges its window and validation use.
            yaw: (yaw + 180.0).rem_euclid(360.0) - 180.0,
            pitch: pitch.clamp(-89.9, 89.9),
            target: camera.target.map(f64::from),
            // The document stores millimetres per pixel; the viewport keeps millimetres per egui point,
            // which coincide at 100% display scaling.
            zoom: zoom.is_finite().then_some(zoom.clamp(0.05, 50.0)),
        }
    }
}

fn viewport_camera_valid(scale: f32) -> bool {
    scale.is_finite() && scale > 0.0
}

/// `value` when it is usable, otherwise the fallback for unbounded layouts.
fn finite(value: f32, fallback: f32) -> f32 {
    if value.is_finite() && value > 1.0 {
        value
    } else {
        fallback
    }
}

/// One furniture/component entry for the preview viewport, loading its material model once.
fn furniture_view(
    id: u32,
    f: &design::Furniture,
    frame: cabinetcraft_core::geom::Frame,
) -> crate::viewport::FurnView {
    let (mesh, model) =
        if f.source.is_empty() && f.kind == cabinetcraft_core::i18n::bazis("library.leg") {
            (std::sync::Arc::new(design::leg_mesh(f.hi[1])), None)
        } else if f.source.is_empty() {
            (std::sync::Arc::new(Vec::new()), None)
        } else {
            match cabinetcraft_core::library::read(Path::new(&f.source)) {
                Ok(info) => (
                    std::sync::Arc::new(info.mesh),
                    info.model.map(std::sync::Arc::new),
                ),
                Err(error) => {
                    eprintln!("[preview] {error}");
                    (std::sync::Arc::new(Vec::new()), None)
                }
            }
        };
    crate::viewport::FurnView {
        id,
        frame,
        lo: f.lo,
        hi: f.hi,
        selected: false,
        mesh,
        model,
        source: f.source.clone(),
    }
}

/// Everything loaded from a part or project source for the preview.
struct LoadedScene {
    parts: Vec<Part>,
    hinges: Vec<[f64; 3]>,
    furniture: Vec<crate::viewport::FurnView>,
}

/// Parts of a `.cabprt`/`.dcraft` part or a `.cabprj` project, in project coordinates.
fn load_parts(source: &str) -> Result<LoadedScene, String> {
    let source = source.trim();
    if source.is_empty() {
        return Err(crate::i18n::t(
            "No source: choose a CabinetCraft part or project",
        ));
    }
    let path = Path::new(source);
    let project = path
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case(design::PROJECT_EXT));
    if !design::is_part_file(path) && !project {
        return Err(crate::i18n::t(format!(
            "The source must be a CabinetCraft part (.cabprt) or project (.cabprj): {}",
            path.display()
        )));
    }
    let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    if project {
        let mut assembly = Assembly::load(&text)?;
        assembly.set_base_dir(path.parent().map(std::path::Path::to_path_buf));
        let parts = assembly.parts()?;
        let furniture = assembly
            .furniture()
            .into_iter()
            .map(|(_, f, frame)| furniture_view(f.id, &f, frame))
            .collect();
        Ok(LoadedScene {
            parts,
            hinges: Vec::new(),
            furniture,
        })
    } else {
        let project = Project::load(&text)?;
        let parts = design::build(&project)?;
        let list = design::furniture(&project);
        let hinge = cabinetcraft_core::i18n::bazis("library.hinge");
        let hinges = list
            .iter()
            .filter(|(f, _)| f.kind == hinge)
            .map(|(_, frame)| frame.origin)
            .collect();
        let furniture = list
            .into_iter()
            .map(|(f, frame)| furniture_view(f.id, &f, frame))
            .collect();
        Ok(LoadedScene {
            parts,
            hinges,
            furniture,
        })
    }
}
