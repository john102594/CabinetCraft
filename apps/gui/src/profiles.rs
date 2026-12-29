//! Reusable extruded profiles: save a free panel contour as a library profile and preview it as a prism.

use cabinetcraft_core::contour::{self, Seg};
use cabinetcraft_core::design::{self, FreePanel, Profile, Project};
use eframe::egui::{self, Color32, Pos2, Sense, Stroke, Vec2};
use serde_json::{Value, json};

#[derive(Default)]
pub struct State {
    save: Option<SaveDraft>,
    library: Option<LibraryWindow>,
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

    /// Draws the profile dialogs and returns the core commands to run.
    pub fn windows(&mut self, ctx: &egui::Context) -> Vec<(&'static str, Value)> {
        let mut cmds = Vec::new();
        self.save_window(ctx, &mut cmds);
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

    fn library_window(&mut self, ctx: &egui::Context, cmds: &mut Vec<(&'static str, Value)>) {
        let Some(lib) = &mut self.library else {
            return;
        };
        let mut open = true;
        egui::Window::new(crate::i18n::t("Profiles"))
            .open(&mut open)
            .default_width(620.0)
            .show(ctx, |ui| {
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
