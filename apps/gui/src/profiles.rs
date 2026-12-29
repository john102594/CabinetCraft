//! Reusable extruded profiles: save a free panel contour as a library profile and preview it as a prism.

use cabinetcraft_core::contour::{self, Seg};
use cabinetcraft_core::design::{self, FreePanel, Profile, Project};
use eframe::egui::{self, Color32, Pos2, Sense, Stroke, Vec2};
use serde_json::{Value, json};

#[derive(Default)]
pub struct State {
    save: Option<SaveDraft>,
    create: Option<CreateDraft>,
    library: Option<LibraryWindow>,
    reload_library: bool,
    yaw: f32,
    pitch: f32,
}

struct SaveDraft {
    panel: u32,
    name: String,
    note: String,
    segs: Vec<Seg>,
    thickness: f64,
    material: String,
    color: Option<[u8; 3]>,
}

/// A profile drawn from scratch in the profile library: a closed section, its thickness and name.
struct CreateDraft {
    name: String,
    note: String,
    thickness: f64,
    material: Option<String>,
    color: Option<[u8; 3]>,
    materials: Vec<(String, Option<[u8; 3]>)>,
    points: Vec<[f64; 2]>,
    span: f64,
    error: Option<String>,
}

impl Default for CreateDraft {
    fn default() -> Self {
        let materials = design::catalog::load_materials()
            .into_iter()
            .map(|m| (m.name, m.color))
            .collect();
        Self {
            name: crate::i18n::t("Profile"),
            note: String::new(),
            thickness: 18.0,
            material: None,
            color: None,
            materials,
            points: Vec::new(),
            span: 200.0,
            error: None,
        }
    }
}

struct LibraryWindow {
    profiles: Vec<Profile>,
    selected: Option<usize>,
}

impl State {
    /// Opens the Save as profile dialog for a free panel.
    pub fn open_save(&mut self, fp: &FreePanel, project: &Project) {
        let thickness = project
            .material(&fp.material)
            .map(|m| m.thickness)
            .unwrap_or(18.0);
        let color = project.material(&fp.material).ok().and_then(|m| m.color);
        let name = if fp.name.trim().is_empty() {
            crate::i18n::t("Profile")
        } else {
            fp.name.clone()
        };
        self.yaw = -0.65;
        self.pitch = 0.45;
        self.save = Some(SaveDraft {
            panel: fp.id,
            name,
            note: String::new(),
            segs: fp.segs.clone(),
            thickness,
            material: crate::panel::material_name(&fp.material).to_string(),
            color,
        });
    }

    pub fn open_library(&mut self) {
        let profiles = design::profiles::load();
        self.library = Some(LibraryWindow {
            selected: (!profiles.is_empty()).then_some(0),
            profiles,
        });
    }

    fn open_new_profile(&mut self) {
        self.yaw = -0.65;
        self.pitch = 0.45;
        self.create = Some(CreateDraft::default());
    }

    /// Draws the profile dialogs and returns the core commands to run.
    pub fn windows(&mut self, ctx: &egui::Context) -> Vec<(&'static str, Value)> {
        let mut cmds = Vec::new();
        if self.reload_library {
            self.reload_library = false;
            let profiles = design::profiles::load();
            if let Some(lib) = &mut self.library {
                lib.profiles = profiles;
                if lib.selected.is_none_or(|i| i >= lib.profiles.len()) {
                    lib.selected = (!lib.profiles.is_empty()).then_some(0);
                }
            }
        }
        self.save_window(ctx, &mut cmds);
        self.create_window(ctx, &mut cmds);
        self.library_window(ctx, &mut cmds);
        cmds
    }

    fn save_window(&mut self, ctx: &egui::Context, cmds: &mut Vec<(&'static str, Value)>) {
        let Some(draft) = &mut self.save else {
            return;
        };
        let mut open = true;
        let mut save = false;
        let mut cancel = false;
        egui::Window::new(crate::i18n::t("Save as profile"))
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .default_width(560.0)
            .show(ctx, |ui| {
                crate::editors::props(ui, "save_profile", |ui| {
                    crate::editors::caption(ui, "Name");
                    ui.text_edit_singleline(&mut draft.name);
                    ui.end_row();
                    crate::editors::caption(ui, "Note");
                    ui.text_edit_singleline(&mut draft.note);
                    ui.end_row();
                    crate::editors::caption(ui, "Thickness");
                    ui.weak(format!("{} mm", crate::num(draft.thickness)));
                    ui.end_row();
                    crate::editors::caption(ui, "Material");
                    ui.weak(if draft.material.trim().is_empty() {
                        crate::i18n::t("none").to_string()
                    } else {
                        draft.material.clone()
                    });
                    ui.end_row();
                });
                ui.add_space(6.0);
                preview(
                    ui,
                    &draft.segs,
                    draft.color,
                    &mut self.yaw,
                    &mut self.pitch,
                    Vec2::new(360.0, 220.0),
                );
                ui.weak(crate::i18n::t(
                    "Extruded prism preview: drag to rotate. Pivot at the section origin.",
                ));
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    if ui.button(crate::i18n::t("Save")).clicked() {
                        save = true;
                    }
                    if ui.button(crate::i18n::t("Cancel")).clicked() {
                        cancel = true;
                    }
                });
            });
        if save {
            let name = draft.name.trim().to_string();
            if name.is_empty() {
                // Keep the dialog open with the default name filled instead of failing silently.
                draft.name = crate::i18n::t("Profile");
            } else {
                cmds.push((
                    "profile.add",
                    json!({
                        "panel": draft.panel,
                        "name": name,
                        "note": draft.note.trim(),
                        "color": draft.color,
                    }),
                ));
                self.save = None;
            }
        } else if !open || cancel {
            self.save = None;
        }
    }

    fn create_window(&mut self, ctx: &egui::Context, cmds: &mut Vec<(&'static str, Value)>) {
        if self.create.is_none() {
            return;
        }
        let mut open = true;
        let mut save = false;
        let mut cancel = false;
        let mut remove_last = false;
        let mut clear = false;
        {
            let Some(draft) = self.create.as_mut() else {
                return;
            };
            let yaw = &mut self.yaw;
            let pitch = &mut self.pitch;
            egui::Window::new(crate::i18n::t("New profile"))
                .open(&mut open)
                .collapsible(false)
                .resizable(false)
                .default_width(620.0)
                .show(ctx, |ui| {
                    crate::editors::props(ui, "new_profile", |ui| {
                        crate::editors::caption(ui, "Name");
                        ui.text_edit_singleline(&mut draft.name);
                        ui.end_row();
                        crate::editors::caption(ui, "Note");
                        ui.text_edit_singleline(&mut draft.note);
                        ui.end_row();
                        crate::editors::caption(ui, "Thickness");
                        crate::expr::add(ui, &mut draft.thickness, |d| {
                            d.range(1.0..=500.0)
                                .speed(0.5)
                                .suffix(crate::i18n::t(" mm"))
                        });
                        ui.end_row();
                        crate::editors::caption(ui, "Material");
                        let selected = draft
                            .material
                            .clone()
                            .unwrap_or_else(|| crate::i18n::t("none"));
                        let mut chosen: Option<(Option<String>, Option<[u8; 3]>)> = None;
                        egui::ComboBox::from_id_salt("new_profile_material")
                            .width(180.0)
                            .selected_text(selected)
                            .show_ui(ui, |ui| {
                                if ui
                                    .selectable_label(
                                        draft.material.is_none(),
                                        crate::i18n::t("none"),
                                    )
                                    .clicked()
                                {
                                    chosen = Some((None, None));
                                }
                                for (name, color) in &draft.materials {
                                    if ui
                                        .selectable_label(
                                            draft.material.as_deref() == Some(name.as_str()),
                                            name,
                                        )
                                        .clicked()
                                    {
                                        chosen = Some((Some(name.clone()), *color));
                                    }
                                }
                            });
                        if let Some((material, color)) = chosen {
                            draft.material = material;
                            draft.color = color;
                        }
                        ui.end_row();
                    });
                    ui.add_space(4.0);
                    ui.label(egui::RichText::new(crate::i18n::t("Section")).strong());
                    ui.weak(crate::i18n::t(
                        "Click to add points; the outline closes from the last point to the first.",
                    ));
                    ui.horizontal(|ui| {
                        ui.label(crate::i18n::t("View width, mm"));
                        crate::expr::add(ui, &mut draft.span, |d| {
                            d.range(40.0..=4000.0)
                                .speed(2.0)
                                .suffix(crate::i18n::t(" mm"))
                        });
                        ui.label(crate::i18n::t(format!("Points: {}", draft.points.len())));
                        if ui
                            .add_enabled(
                                !draft.points.is_empty(),
                                egui::Button::new(crate::i18n::t("Remove last")),
                            )
                            .clicked()
                        {
                            remove_last = true;
                        }
                        if ui
                            .add_enabled(
                                !draft.points.is_empty(),
                                egui::Button::new(crate::i18n::t("Clear")),
                            )
                            .clicked()
                        {
                            clear = true;
                        }
                    });
                    section_canvas(ui, draft);
                    let segs = polygon_segs(&draft.points);
                    if let Some(err) = &draft.error {
                        ui.colored_label(Color32::from_rgb(210, 80, 70), err);
                    } else if draft.points.len() >= 3
                        && let Err(err) = &segs
                    {
                        ui.weak(err);
                    }
                    if let Ok(segs) = &segs {
                        preview(ui, segs, draft.color, yaw, pitch, Vec2::new(360.0, 190.0));
                        ui.weak(crate::i18n::t(
                            "Extruded prism preview: drag to rotate. Pivot at the section origin.",
                        ));
                    }
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        if ui.button(crate::i18n::t("Save profile")).clicked() {
                            save = true;
                        }
                        if ui.button(crate::i18n::t("Cancel")).clicked() {
                            cancel = true;
                        }
                    });
                });
        }
        if remove_last && let Some(d) = &mut self.create {
            d.points.pop();
            d.error = None;
        }
        if clear && let Some(d) = &mut self.create {
            d.points.clear();
            d.error = None;
        }
        if save {
            let mut built: Option<Profile> = None;
            if let Some(d) = self.create.as_mut() {
                let name = d.name.trim().to_string();
                match polygon_segs(&d.points) {
                    Err(e) => d.error = Some(crate::i18n::t(e)),
                    Ok(_) if name.is_empty() => d.error = Some(crate::i18n::t("Enter a name")),
                    Ok(segs) => {
                        let mut profile = Profile {
                            name,
                            note: d.note.trim().to_string(),
                            segs,
                            thickness: d.thickness,
                            material: d.material.clone(),
                            color: d.color,
                        };
                        match profile.normalise() {
                            Ok(()) => built = Some(profile),
                            Err(e) => d.error = Some(crate::i18n::t(e)),
                        }
                    }
                }
            }
            if let Some(profile) = built
                && let Ok(payload) = serde_json::to_value(&profile)
            {
                cmds.push(("profile.add", payload));
                self.create = None;
                self.reload_library = true;
            }
        }
        if !open || cancel {
            self.create = None;
        }
    }

    fn library_window(&mut self, ctx: &egui::Context, cmds: &mut Vec<(&'static str, Value)>) {
        let Some(lib) = &mut self.library else {
            return;
        };
        let mut open = true;
        let mut start_new = false;
        egui::Window::new(crate::i18n::t("Profiles"))
            .open(&mut open)
            .default_width(620.0)
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    if ui
                        .button(crate::i18n::t("New profile…"))
                        .on_hover_text(crate::i18n::t("Create a new profile from scratch"))
                        .clicked()
                    {
                        start_new = true;
                    }
                });
                ui.separator();
                if lib.profiles.is_empty() {
                    ui.weak(crate::i18n::t(
                        "No profiles saved: select a free panel and use Save as profile…",
                    ));
                    return;
                }
                ui.horizontal_top(|ui| {
                    ui.vertical(|ui| {
                        ui.set_width(170.0);
                        for (i, p) in lib.profiles.iter().enumerate() {
                            if ui
                                .selectable_label(lib.selected == Some(i), p.name.clone())
                                .clicked()
                            {
                                lib.selected = Some(i);
                            }
                        }
                    });
                    ui.separator();
                    ui.vertical(|ui| {
                        let idx = lib.selected.unwrap_or(0).min(lib.profiles.len() - 1);
                        let current = lib.profiles[idx].clone();
                        ui.strong(current.name.clone());
                        if !current.note.trim().is_empty() {
                            ui.weak(current.note.clone());
                        }
                        let (lo, hi) =
                            contour::bounds(&current.segs).unwrap_or(([0.0; 2], [0.0; 2]));
                        ui.weak(format!(
                            "{} × {} mm · {} mm · {}",
                            crate::num(hi[0] - lo[0]),
                            crate::num(hi[1] - lo[1]),
                            crate::num(current.thickness),
                            current
                                .material
                                .as_deref()
                                .map(|m| crate::panel::material_name(m).to_string())
                                .unwrap_or_else(|| crate::i18n::t("none").to_string())
                        ));
                        preview(
                            ui,
                            &current.segs,
                            current.color,
                            &mut self.yaw,
                            &mut self.pitch,
                            Vec2::new(360.0, 220.0),
                        );
                        ui.weak(crate::i18n::t("Extruded prism preview: drag to rotate."));
                        if ui.button(crate::i18n::t("Delete profile")).clicked() {
                            cmds.push(("profile.remove", json!({ "name": current.name })));
                            lib.profiles.remove(idx);
                            lib.selected = (!lib.profiles.is_empty())
                                .then_some(idx.min(lib.profiles.len().saturating_sub(1)));
                        }
                    });
                });
            });
        if !open {
            self.library = None;
        }
        if start_new {
            self.open_new_profile();
        }
    }
}

/// Closed contour from the points clicked in the profile editor, normalised to the origin.
/// Returns the contour segments in canonical order, or an error for fewer than three points,
/// repeated consecutive points or an invalid contour.
fn polygon_segs(points: &[[f64; 2]]) -> Result<Vec<Seg>, String> {
    if points.len() < 3 {
        return Err("At least three points are needed for a closed profile".into());
    }
    let mut segs = Vec::with_capacity(points.len());
    for i in 0..points.len() {
        let a = points[i];
        let b = points[(i + 1) % points.len()];
        if (a[0] - b[0]).abs() < 1e-6 && (a[1] - b[1]).abs() < 1e-6 {
            return Err("Two consecutive points are the same".into());
        }
        segs.push(Seg::Line { a, b });
    }
    let mut profile = Profile {
        name: "Profile".into(),
        thickness: 1.0,
        segs,
        ..Default::default()
    };
    profile.normalise()?;
    Ok(profile.segs)
}

fn grid_step(span: f64) -> f64 {
    let raw = (span / 10.0).max(0.1);
    let mag = 10f64.powf(raw.log10().floor());
    let norm = raw / mag;
    let mult = if norm <= 1.0 {
        1.0
    } else if norm <= 2.0 {
        2.0
    } else if norm <= 5.0 {
        5.0
    } else {
        10.0
    };
    mult * mag
}

/// 2D drawing canvas for the profile section: click to add a rounded point, right-click to remove
/// the last one. Grid spacing follows the displayed width.
fn section_canvas(ui: &mut egui::Ui, draft: &mut CreateDraft) {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(440.0, 260.0), Sense::click());
    let painter = ui.painter_at(rect);
    let theme = crate::theme::current();
    painter.rect_filled(rect, 4.0, theme.panel());
    painter.rect_stroke(
        rect,
        4.0,
        Stroke::new(1.0, theme.border()),
        egui::StrokeKind::Inside,
    );
    let span = draft.span.clamp(40.0, 4000.0);
    let scale = rect.width() as f64 / span;
    let view_h = rect.height() as f64 / scale;
    let to_screen = |p: [f64; 2]| -> Pos2 {
        Pos2::new(
            rect.left() + (p[0] * scale) as f32,
            rect.bottom() - (p[1] * scale) as f32,
        )
    };
    let from_screen = |pos: Pos2| -> [f64; 2] {
        let u = ((pos.x - rect.left()) as f64 / scale)
            .round()
            .clamp(0.0, span);
        let v = ((rect.bottom() - pos.y) as f64 / scale)
            .round()
            .clamp(0.0, view_h);
        [u, v]
    };
    let step = grid_step(span);
    let grid = Stroke::new(1.0, theme.border().gamma_multiply(0.45));
    let mut u = 0.0;
    while u <= span + 1e-6 {
        let x = to_screen([u, 0.0]).x;
        painter.line_segment(
            [Pos2::new(x, rect.top()), Pos2::new(x, rect.bottom())],
            grid,
        );
        u += step;
    }
    let mut v = 0.0;
    while v <= view_h + 1e-6 {
        let y = to_screen([0.0, v]).y;
        painter.line_segment(
            [Pos2::new(rect.left(), y), Pos2::new(rect.right(), y)],
            grid,
        );
        v += step;
    }
    painter.text(
        rect.left_bottom() + Vec2::new(4.0, -4.0),
        egui::Align2::LEFT_BOTTOM,
        format!("0 · {} × {} mm", crate::num(span), crate::num(view_h)),
        egui::FontId::proportional(10.0),
        theme.text_dim(),
    );
    if resp.clicked()
        && let Some(pos) = resp.interact_pointer_pos()
    {
        let p = from_screen(pos);
        let near_first =
            draft.points.len() >= 3 && (pos - to_screen(draft.points[0])).length() <= 8.0;
        let same_as_last = draft
            .points
            .last()
            .is_some_and(|q| (q[0] - p[0]).abs() < 1e-6 && (q[1] - p[1]).abs() < 1e-6);
        if !near_first && !same_as_last {
            draft.points.push(p);
            draft.error = None;
        }
    }
    if resp.secondary_clicked() {
        draft.points.pop();
        draft.error = None;
    }
    let accent = theme.accent();
    if draft.points.len() >= 3 && polygon_segs(&draft.points).is_ok() {
        let fill = Color32::from_rgba_unmultiplied(accent.r(), accent.g(), accent.b(), 34);
        for [a, b, c] in triangulate(&draft.points) {
            painter.add(egui::Shape::convex_polygon(
                vec![
                    to_screen(draft.points[a]),
                    to_screen(draft.points[b]),
                    to_screen(draft.points[c]),
                ],
                fill,
                Stroke::NONE,
            ));
        }
    }
    if draft.points.len() >= 2 {
        for i in 0..draft.points.len() {
            let a = to_screen(draft.points[i]);
            let b = to_screen(draft.points[(i + 1) % draft.points.len()]);
            if i + 1 == draft.points.len() && draft.points.len() >= 3 {
                painter.extend(egui::Shape::dashed_line(
                    &[a, b],
                    Stroke::new(1.3, accent),
                    4.0,
                    3.0,
                ));
            } else if i + 1 < draft.points.len() {
                painter.line_segment([a, b], Stroke::new(1.6, accent));
            }
        }
    }
    for p in &draft.points {
        let center = to_screen(*p);
        painter.circle_filled(center, 3.5, accent);
        painter.text(
            center + Vec2::new(6.0, -10.0),
            egui::Align2::LEFT_BOTTOM,
            format!("{:.0},{:.0}", p[0], p[1]),
            egui::FontId::proportional(10.0),
            theme.text_dim(),
        );
    }
    if let Some(pos) = resp.hover_pos() {
        let p = from_screen(pos);
        painter.text(
            rect.right_top() + Vec2::new(-6.0, 6.0),
            egui::Align2::RIGHT_TOP,
            format!("{:.0}, {:.0} mm", p[0], p[1]),
            egui::FontId::proportional(10.0),
            theme.text_dim(),
        );
    }
}

fn shade(base: Color32, k: f32) -> Color32 {
    let f = |v: u8| ((v as f32) * k).clamp(0.0, 255.0) as u8;
    Color32::from_rgb(f(base.r()), f(base.g()), f(base.b()))
}

/// Paints an extruded prism from a closed section contour: cap triangles and side quads,
/// rotated by yaw/pitch, painter-sorted by depth.
fn preview(
    ui: &mut egui::Ui,
    segs: &[Seg],
    color: Option<[u8; 3]>,
    yaw: &mut f32,
    pitch: &mut f32,
    size: Vec2,
) {
    let (rect, resp) = ui.allocate_exact_size(size, Sense::drag());
    let painter = ui.painter_at(rect);
    let t = crate::theme::current();
    painter.rect_filled(rect, 4.0, t.panel());
    painter.rect_stroke(
        rect,
        4.0,
        Stroke::new(1.0, t.border()),
        egui::StrokeKind::Inside,
    );
    if resp.dragged() {
        *yaw += resp.drag_delta().x * 0.01;
        *pitch = (*pitch + resp.drag_delta().y * 0.01).clamp(-1.2, 1.2);
    }
    let profile = Profile {
        segs: segs.to_vec(),
        ..Default::default()
    };
    let poly = profile.outline(0.8);
    if poly.len() < 3 {
        painter.text(
            rect.center(),
            egui::Align2::CENTER_CENTER,
            crate::i18n::t("No closed profile contour"),
            egui::FontId::proportional(12.0),
            t.text_dim(),
        );
        return;
    }
    let (lo, hi) = contour::bounds(segs).unwrap_or(([0.0; 2], [1.0; 2]));
    let (cu, cv) = ((lo[0] + hi[0]) / 2.0, (lo[1] + hi[1]) / 2.0);
    let span = (hi[0] - lo[0]).max(hi[1] - lo[1]).max(1.0);
    let length = (span * 3.0).clamp(180.0, 600.0);
    let cy = f64::from((*yaw).cos());
    let sy = f64::from((*yaw).sin());
    let cp = f64::from((*pitch).cos());
    let sp = f64::from((*pitch).sin());
    let rot = |p: [f64; 3]| -> [f32; 3] {
        let x1 = p[0] * cy - p[2] * sy;
        let z1 = p[0] * sy + p[2] * cy;
        let y2 = p[1] * cp - z1 * sp;
        let z2 = p[1] * sp + z1 * cp;
        [x1 as f32, y2 as f32, z2 as f32]
    };
    let scale = ((rect.width().min(rect.height()) * 0.72) / (span.max(length)) as f32).max(0.05);
    let center = rect.center();
    let project =
        |p: [f32; 3]| -> Pos2 { Pos2::new(center.x + p[0] * scale, center.y - p[1] * scale) };
    let base = color.map_or(Color32::from_rgb(170, 185, 200), |[r, g, b]| {
        Color32::from_rgb(r, g, b)
    });
    let mut faces: Vec<(f32, Vec<Pos2>, f32)> = Vec::new();
    let point = |p: [f64; 2], x: f64| rot([x, p[1] - cv, p[0] - cu]);
    let tri = triangulate(&poly);
    for side in [-length / 2.0, length / 2.0] {
        for [a, b, c] in &tri {
            let pts = [
                point(poly[*a], side),
                point(poly[*b], side),
                point(poly[*c], side),
            ];
            let depth = (pts[0][2] + pts[1][2] + pts[2][2]) / 3.0;
            let mut o = 0.72;
            if side > 0.0 {
                o = 0.92;
            }
            faces.push((depth, pts.iter().map(|&p| project(p)).collect(), o));
        }
    }
    let n = poly.len();
    for i in 0..n {
        let (a, b) = (poly[i], poly[(i + 1) % n]);
        let pts = [
            point(a, -length / 2.0),
            point(b, -length / 2.0),
            point(b, length / 2.0),
            point(a, length / 2.0),
        ];
        let depth = pts.iter().map(|p| p[2]).sum::<f32>() / 4.0;
        let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
        let len = dx.hypot(dy).max(1e-9);
        let normal = rot([0.0, -dx / len, dy / len]);
        let light = (normal[0] * 0.35 + normal[1] * 0.55 + normal[2] * 0.75 + 0.2).clamp(0.3, 1.0);
        faces.push((
            depth,
            pts.iter().map(|&p| project(p)).collect(),
            light * 0.88,
        ));
    }
    faces.sort_by(|a, b| a.0.total_cmp(&b.0));
    for (_, pts, light) in faces {
        painter.add(egui::Shape::convex_polygon(
            pts,
            shade(base, light),
            Stroke::new(0.8, shade(base, light * 0.55)),
        ));
    }
}

/// Ear clipping triangulation of a simple polygon.
fn triangulate(poly: &[[f64; 2]]) -> Vec<[usize; 3]> {
    let mut idx: Vec<usize> = (0..poly.len()).collect();
    if signed_area(poly) < 0.0 {
        idx.reverse();
    }
    let cross = |a: [f64; 2], b: [f64; 2], c: [f64; 2]| -> f64 {
        (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])
    };
    let inside = |p: [f64; 2], a: [f64; 2], b: [f64; 2], c: [f64; 2]| -> bool {
        let d1 = cross(a, b, p);
        let d2 = cross(b, c, p);
        let d3 = cross(c, a, p);
        d1 >= -1e-9 && d2 >= -1e-9 && d3 >= -1e-9
    };
    let mut out = Vec::new();
    let mut guard = poly.len() * poly.len() + 16;
    while idx.len() > 3 && guard > 0 {
        guard -= 1;
        let mut ear = None;
        for k in 0..idx.len() {
            let (ai, bi, ci) = (
                idx[(k + idx.len() - 1) % idx.len()],
                idx[k],
                idx[(k + 1) % idx.len()],
            );
            let (a, b, c) = (poly[ai], poly[bi], poly[ci]);
            if cross(a, b, c) <= 1e-9 {
                continue;
            }
            if idx
                .iter()
                .filter(|&&j| j != ai && j != bi && j != ci)
                .any(|&j| inside(poly[j], a, b, c))
            {
                continue;
            }
            ear = Some((ai, bi, ci, k));
            break;
        }
        let Some((ai, bi, ci, k)) = ear else {
            break;
        };
        out.push([ai, bi, ci]);
        idx.remove(k);
    }
    if idx.len() == 3 {
        out.push([idx[0], idx[1], idx[2]]);
    }
    out
}

fn signed_area(poly: &[[f64; 2]]) -> f64 {
    let mut a = 0.0;
    for i in 0..poly.len() {
        let (p, q) = (poly[i], poly[(i + 1) % poly.len()]);
        a += p[0] * q[1] - q[0] * p[1];
    }
    a / 2.0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn polygon_points_build_a_closed_profile_section() {
        let l_shape = [
            [0.0, 0.0],
            [70.0, 0.0],
            [70.0, 10.0],
            [10.0, 10.0],
            [10.0, 60.0],
            [0.0, 60.0],
        ];
        let segs = polygon_segs(&l_shape).unwrap();
        assert_eq!(segs.len(), 6);
        let profile = Profile {
            name: "L".into(),
            segs: segs.clone(),
            thickness: 18.0,
            ..Default::default()
        };
        let outline = profile.outline(0.5);
        assert!(outline.len() >= 6, "closed outline: {outline:?}");
        let (lo, hi) = contour::bounds(&segs).unwrap();
        assert!(lo[0].abs() < 1e-9 && lo[1].abs() < 1e-9);
        assert!((hi[0] - 70.0).abs() < 1e-9 && (hi[1] - 60.0).abs() < 1e-9);
        assert!(polygon_segs(&[[0.0, 0.0], [10.0, 0.0]]).is_err());
        assert!(
            polygon_segs(&[[0.0, 0.0], [10.0, 10.0], [10.0, 0.0], [0.0, 10.0]]).is_err(),
            "a self-intersecting bow-tie is rejected"
        );
    }

    #[test]
    fn grid_step_keeps_about_ten_cells() {
        assert_eq!(grid_step(200.0), 20.0);
        assert_eq!(grid_step(100.0), 10.0);
        assert_eq!(grid_step(50.0), 5.0);
    }
}
