//! Project object editors: each change is a command (`cabinet.set` etc.), applied on release.

use crate::icons::{self, Icon};
use cabinetcraft_core::design::{self, Project};
use cabinetcraft_core::panel::Texture;
use eframe::egui;
use serde_json::{Value, json};

pub type Cmds = Vec<(&'static str, Value)>;

/// Width of the label column in property tables (as in cadcraft: label on the right, value is a field).
pub const KEY_W: f32 = 128.0;
/// Width of the value field (numbers, lists, text).
pub const VALUE_W: f32 = 150.0;

/// Property table: two columns, labels right-aligned, even spacing.
pub fn props<R>(
    ui: &mut egui::Ui,
    id: impl std::hash::Hash + std::fmt::Debug,
    body: impl FnOnce(&mut egui::Ui) -> R,
) -> R {
    egui::Grid::new(id)
        .num_columns(2)
        .spacing([8.0, 5.0])
        .show(ui, |ui| {
            ui.spacing_mut().interact_size.x = 72.0;
            body(ui)
        })
        .inner
}

/// egui memory keys: the caption drawn right before a field, so the field can name itself by it.
const LAST_CAPTION: &str = "cc_last_caption";
const LAST_CAPTION_TEXT: &str = "cc_last_caption_text";

/// Property label: dimmed, right-aligned in a fixed-width column; long ones get "…".
pub fn caption(ui: &mut egui::Ui, text: &str) -> egui::Response {
    let color = ui.visuals().weak_text_color();
    let text = crate::i18n::t(text);
    let galley = egui::WidgetText::from(text.as_str()).into_galley(
        ui,
        Some(egui::TextWrapMode::Truncate),
        KEY_W,
        egui::TextStyle::Body,
    );
    let (rect, resp) = ui.allocate_exact_size(
        egui::vec2(KEY_W, ui.spacing().interact_size.y),
        egui::Sense::hover(),
    );
    let at = egui::pos2(
        rect.right() - galley.size().x,
        rect.center().y - galley.size().y / 2.0,
    );
    ui.painter().galley(at, galley.clone(), color);
    // The caption is an accessible label: the field it precedes takes its text as the accessible name.
    resp.widget_info(|| {
        egui::WidgetInfo::labeled(egui::WidgetType::Label, resp.enabled(), text.clone())
    });
    remember_caption(ui, resp.id, &text);
    if galley.elided {
        return resp.on_hover_text(crate::i18n::t(&text));
    }
    resp
}

/// Makes the label just drawn the caption of the fields that follow it.
pub(crate) fn remember_caption(ui: &egui::Ui, label: egui::Id, text: &str) {
    ui.data_mut(|d| {
        d.insert_temp(egui::Id::new(LAST_CAPTION), label);
        d.insert_temp(egui::Id::new(LAST_CAPTION_TEXT), text.to_owned());
    });
}

/// A plain form label (not a property caption): it becomes the accessible name of the field after it.
pub(crate) fn field_label(ui: &mut egui::Ui, text: &str) -> egui::Response {
    let text = crate::i18n::t(text);
    let resp = ui.label(&text);
    remember_caption(ui, resp.id, &text);
    resp
}

/// Drops the caption without naming any field (a caption followed by a note, not a form field).
pub(crate) fn forget_caption(ui: &egui::Ui) {
    ui.data_mut(|d| {
        d.remove::<egui::Id>(egui::Id::new(LAST_CAPTION));
        d.remove::<String>(egui::Id::new(LAST_CAPTION_TEXT));
    });
}

/// Links a field to the caption drawn right before it: the caption text becomes its accessible name,
/// so desktop automation can address the field by the label the user sees.
pub(crate) fn labelled(ui: &egui::Ui, resp: egui::Response) -> egui::Response {
    let Some(label) = ui.data(|d| d.get_temp::<egui::Id>(egui::Id::new(LAST_CAPTION))) else {
        return resp;
    };
    // A checkbox with an empty text carries an empty label of its own, and that one wins over
    // `labelled_by`; give the node the caption text instead. The caption stays for the field next
    // to the checkbox (its value), which keeps the same name but a different role.
    let empty_label = ui
        .ctx()
        .accesskit_node_builder(resp.id, |node| node.label().is_some_and(str::is_empty));
    if empty_label == Some(true) {
        if let Some(text) = ui.data(|d| d.get_temp::<String>(egui::Id::new(LAST_CAPTION_TEXT))) {
            ui.ctx()
                .accesskit_node_builder(resp.id, |node| node.set_label(text));
        }
        return resp;
    }
    ui.data_mut(|d| {
        d.remove::<egui::Id>(egui::Id::new(LAST_CAPTION));
        d.remove::<String>(egui::Id::new(LAST_CAPTION_TEXT));
    });
    resp.labelled_by(label)
}

/// Give a widget an accessible name directly: a repeated row (a shelf, a drawer front) has no
/// caption of its own, so the name carries the row number to stay unique.
pub(crate) fn named(
    ui: &egui::Ui,
    resp: egui::Response,
    text: impl Into<String>,
) -> egui::Response {
    ui.ctx()
        .accesskit_node_builder(resp.id, |node| node.set_label(text.into()));
    resp
}

/// Read-only value — in a field frame (like a disabled cadcraft field).
pub fn value_box(ui: &mut egui::Ui, text: impl Into<String>) {
    let v = ui.visuals();
    egui::Frame::new()
        .fill(v.extreme_bg_color)
        .stroke(egui::Stroke::new(
            1.0,
            v.widgets.noninteractive.bg_stroke.color,
        ))
        .corner_radius(3)
        .inner_margin(egui::Margin::symmetric(6, 2))
        .show(ui, |ui| {
            ui.set_min_width(VALUE_W);
            ui.add(egui::Label::new(text.into()).truncate());
        });
}

/// A numeric field edit is finished: drag released or typed from the keyboard.
fn done(r: &egui::Response) -> bool {
    r.drag_stopped() || (r.changed() && !r.dragged())
}

/// Field in mm; returns the new value when the edit is finished.
pub fn mm(ui: &mut egui::Ui, value: f64, range: std::ops::RangeInclusive<f64>) -> Option<f64> {
    let mut v = value;
    let r = crate::expr::add(ui, &mut v, |d| d.range(range).suffix(crate::i18n::t(" mm")));
    (done(&r) && v != value).then_some(v)
}

/// Optional field in mm: a "custom value" checkbox and a number.
pub(crate) fn optional_mm(
    ui: &mut egui::Ui,
    value: Option<f64>,
    default_text: &str,
) -> Option<Option<f64>> {
    let mut on = value.is_some();
    let mut out = None;
    ui.horizontal(|ui| {
        let resp = ui.checkbox(&mut on, "");
        if labelled(ui, resp).changed() {
            out = Some(if on { Some(500.0) } else { None });
        }
        match value {
            Some(v) => {
                if let Some(n) = mm(ui, v, 1.0..=3000.0) {
                    out = Some(Some(n));
                }
            }
            None => {
                ui.weak(default_text);
            }
        }
    });
    out
}

/// Position X, Y, Z (whole mm while dragging).
pub fn position_editor(ui: &mut egui::Ui, pos: [f64; 3]) -> Option<[f64; 3]> {
    let mut out = None;
    ui.horizontal(|ui| {
        let mut p = pos;
        let mut changed = false;
        for (k, v) in p.iter_mut().enumerate() {
            let r = crate::expr::add(ui, v, |d| d.range(-20000.0..=20000.0).speed(1.0));
            let r = crate::editors::named(ui, r, format!("Posición {}", ["X", "Y", "Z"][k]));
            changed |= done(&r);
        }
        if changed && p != pos {
            out = Some(p);
        }
    });
    out
}

/// Pick from a list of names; `none` — allow "—". Returns the choice if it changed.
pub fn choose(
    ui: &mut egui::Ui,
    key: impl std::hash::Hash + std::fmt::Debug,
    value: Option<&str>,
    names: &[String],
    none: bool,
) -> Option<Option<String>> {
    let mut chosen = value.map(str::to_owned);
    // Built-in names (fasteners) are stored in English and shown in the interface language.
    let resp = egui::ComboBox::from_id_salt(key)
        .width(VALUE_W)
        .selected_text(value.map_or_else(|| "—".to_string(), crate::i18n::t))
        .show_ui(ui, |ui| {
            if none {
                ui.selectable_value(&mut chosen, None, "—");
            }
            for n in names {
                ui.selectable_value(&mut chosen, Some(n.clone()), crate::i18n::t(n));
            }
        });
    labelled(ui, resp.response);
    (chosen.as_deref() != value).then_some(chosen)
}

/// A material or edge banding chosen in a picker: the name, and whether it comes from the library and
/// has to be copied into the project first (`material.use` / `edge.use`).
#[derive(Clone, Debug, PartialEq)]
pub struct Pick {
    pub name: Option<String>,
    pub import: bool,
}

/// Picker over the project's names plus the library ones the project does not have yet.
fn choose_pick(
    ui: &mut egui::Ui,
    key: impl std::hash::Hash + std::fmt::Debug,
    value: Option<&str>,
    project: &[String],
    library: &[String],
    none: bool,
) -> Option<Pick> {
    let mut chosen = value.map(str::to_owned);
    let mut import = false;
    let resp = egui::ComboBox::from_id_salt(key)
        .width(VALUE_W)
        .selected_text(value.map_or_else(|| "—".to_string(), str::to_owned))
        .show_ui(ui, |ui| {
            if none {
                ui.selectable_value(&mut chosen, None, "—");
            }
            // User data: never translated.
            for n in project {
                ui.selectable_value(&mut chosen, Some(n.clone()), n);
            }
            let extra: Vec<&String> = library.iter().filter(|n| !project.contains(n)).collect();
            if !extra.is_empty() {
                ui.separator();
                ui.weak(crate::i18n::t("Library"));
                for n in extra {
                    if ui
                        .selectable_label(chosen.as_deref() == Some(n.as_str()), n)
                        .clicked()
                    {
                        chosen = Some(n.clone());
                        import = true;
                    }
                }
            }
        });
    labelled(ui, resp.response);
    (chosen.as_deref() != value).then_some(Pick {
        name: chosen,
        import,
    })
}

/// Board material: the project's own and the library's.
pub fn choose_material(
    ui: &mut egui::Ui,
    key: impl std::hash::Hash + std::fmt::Debug,
    value: Option<&str>,
    project: &Project,
    none: bool,
) -> Option<Pick> {
    let in_project: Vec<String> = project.materials.iter().map(|m| m.name.clone()).collect();
    let library: Vec<String> = design::catalog::load_materials()
        .into_iter()
        .map(|m| m.name)
        .collect();
    choose_pick(ui, key, value, &in_project, &library, none)
}

/// Edge banding: the project's own and the library's.
pub fn choose_edge(
    ui: &mut egui::Ui,
    key: impl std::hash::Hash + std::fmt::Debug,
    value: Option<&str>,
    project: &Project,
    none: bool,
) -> Option<Pick> {
    let in_project: Vec<String> = project.edges.iter().map(|e| e.name.clone()).collect();
    let library: Vec<String> = design::catalog::load_edges()
        .into_iter()
        .map(|e| e.name)
        .collect();
    choose_pick(ui, key, value, &in_project, &library, none)
}

/// Commands for a pick: the library copy first (when the name comes from the library), then the setter that
/// names it — the setters only accept entries the project has.
fn push_pick(
    cmds: &mut Cmds,
    set_cmd: &'static str,
    id: u32,
    key: &str,
    banding: bool,
    pick: Pick,
) {
    if pick.import {
        cmds.push((
            if banding { "edge.use" } else { "material.use" },
            json!({ "name": &pick.name }),
        ));
    }
    cmds.push((set_cmd, json!({ "id": id, key: pick.name })));
}

/// Fastener names from the project catalog (without article number).
pub fn fastener_names(p: &Project) -> Vec<String> {
    p.defs()
        .iter()
        .map(|d| d.name.split('\r').next().unwrap_or(&d.name).to_string())
        .collect()
}

/// Corner module: all parameters.
pub fn corner_editor(ui: &mut egui::Ui, project: &Project, c: &design::Corner, cmds: &mut Cmds) {
    let id = c.id;
    let mut set = |key: &str, v: Value| cmds.push(("corner.set", json!({ "id": id, key: v })));
    let mut picks: Cmds = Vec::new();
    props(ui, ("cg", id), |ui| {
        caption(ui, "Name");
        if let Some(n) = text_field(ui, ("corner_name", id), &c.name) {
            set("name", json!(n));
        }
        ui.end_row();
        for (key, label, value) in [
            ("width_x", "Wing X", c.width_x),
            ("width_z", "Wing Z", c.width_z),
            ("height", "Height", c.height),
            ("depth", "Depth", c.depth),
            ("plinth", "Plinth", c.plinth),
            ("door_gap", "Door gap", c.door_gap),
        ] {
            caption(ui, label);
            if let Some(v) = mm(ui, value, 0.0..=6000.0) {
                set(key, json!(v));
            }
            ui.end_row();
        }
        caption(ui, "Position X, Y, Z");
        if let Some(pos) = position_editor(ui, c.position) {
            set("position", json!(pos));
        }
        ui.end_row();
        caption(ui, "Doors");
        let mut doors = c.doors;
        let resp = ui.checkbox(&mut doors, "");
        if labelled(ui, resp).changed() {
            set("doors", json!(doors));
        }
        ui.end_row();
        caption(ui, "Fasteners");
        if let Some(v) = choose(
            ui,
            ("corner_fast", id),
            c.fastener.as_deref(),
            &fastener_names(project),
            true,
        ) {
            set("fastener", json!(v));
        }
        ui.end_row();
        caption(ui, "Method")
            .on_hover_text(crate::i18n::t("Manufacturing method of this corner unit"));
        let mut method_names: Vec<String> =
            project.methods.iter().map(|m| m.name.clone()).collect();
        for name in design::methods::load().into_iter().map(|m| m.name) {
            if !method_names.contains(&name) {
                method_names.push(name);
            }
        }
        if let Some(v) = choose(
            ui,
            ("corner_method", id),
            c.method.as_deref(),
            &method_names,
            true,
        ) {
            set("method", json!(v));
        }
        ui.end_row();
        for (key, label, value, banding) in [
            ("material", "Material", Some(c.material.as_str()), false),
            (
                "door_material",
                "Door material",
                c.door_material.as_deref(),
                false,
            ),
            ("back", "Back panel", c.back.as_deref(), false),
            ("edge", "Edge banding", c.edge.as_deref(), true),
        ] {
            caption(ui, label);
            let picked = if banding {
                choose_edge(ui, (key, "corner", id), value, project, key != "material")
            } else {
                choose_material(ui, (key, "corner", id), value, project, key != "material")
            };
            if let Some(p) = picked {
                push_pick(&mut picks, "corner.set", id, key, banding, p);
            }
            ui.end_row();
        }
    });
    cmds.extend(picks);
    ui.label(crate::i18n::t("Shelves (height from the bottom, mm):"));
    for (i, &h) in c.shelves.iter().enumerate() {
        ui.horizontal(|ui| {
            if let Some(v) = mm(ui, h, 0.0..=c.height) {
                let mut s = c.shelves.clone();
                s[i] = v;
                cmds.push(("corner.set", json!({ "id": id, "shelves": s })));
            }
            if ui.small_button(crate::i18n::t("delete")).clicked() {
                let mut s = c.shelves.clone();
                s.remove(i);
                cmds.push(("corner.set", json!({ "id": id, "shelves": s })));
            }
        });
    }
    if ui.button(crate::i18n::t("+ Shelf")).clicked() {
        let mut s = c.shelves.clone();
        s.push(s.iter().copied().fold(0.0, f64::max) + 300.0);
        cmds.push(("corner.set", json!({ "id": id, "shelves": s })));
    }
    ui.horizontal(|ui| {
        if ui
            .button(crate::i18n::t("Explode into panels"))
            .on_hover_text(crate::i18n::t(
                "Parts become separate panels of a block; module parameters stop applying",
            ))
            .clicked()
        {
            cmds.push(("corner.explode", json!({ "id": id })));
        }
        if ui.button(crate::i18n::t("Delete corner unit")).clicked() {
            cmds.push(("corner.remove", json!({ "id": id })));
        }
    });
}

/// Countertop: all parameters.
pub fn countertop_editor(
    ui: &mut egui::Ui,
    project: &Project,
    ct: &design::Countertop,
    cmds: &mut Cmds,
) {
    let id = ct.id;
    let mut set = |key: &str, v: Value| cmds.push(("countertop.set", json!({ "id": id, key: v })));
    let mut picks: Cmds = Vec::new();
    props(ui, ("ctg", id), |ui| {
        caption(ui, "Name");
        if let Some(n) = text_field(ui, ("ct_name", id), &ct.name) {
            set("name", json!(n));
        }
        ui.end_row();
        for (key, label, value) in [
            ("length", "Length", ct.length),
            ("depth", "Depth", ct.depth),
        ] {
            caption(ui, label);
            if let Some(v) = mm(ui, value, 10.0..=6000.0) {
                set(key, json!(v));
            }
            ui.end_row();
        }
        caption(ui, "Position X, Y, Z");
        if let Some(pos) = position_editor(ui, ct.position) {
            set("position", json!(pos));
        }
        ui.end_row();
        caption(ui, "Material");
        if let Some(p) = choose_material(ui, ("ct_mat", id), Some(&ct.material), project, false) {
            push_pick(&mut picks, "countertop.set", id, "material", false, p);
        }
        ui.end_row();
        caption(ui, "Edge banding");
        if let Some(p) = choose_edge(ui, ("ct_edge", id), ct.edge.as_deref(), project, true) {
            push_pick(&mut picks, "countertop.set", id, "edge", true, p);
        }
        ui.end_row();
    });
    cmds.extend(picks);
    ui.horizontal(|ui| {
        if ui.button(crate::i18n::t("Explode into a panel")).clicked() {
            cmds.push(("countertop.explode", json!({ "id": id })));
        }
        if ui.button(crate::i18n::t("Delete countertop")).clicked() {
            cmds.push(("countertop.remove", json!({ "id": id })));
        }
    });
}

/// Hardware names of one kind: the project copies, the library and the built-ins.
fn hardware_options(project: &Project, kind: design::HardwareKind) -> Vec<String> {
    let mut names: Vec<String> = project
        .hardware
        .iter()
        .filter(|h| h.kind == kind)
        .map(|h| h.name.clone())
        .collect();
    for h in design::hardware_catalog::load()
        .into_iter()
        .chain(design::hardware_catalog::builtin())
    {
        if h.kind == kind && !names.contains(&h.name) {
            names.push(h.name);
        }
    }
    names.sort();
    names
}

/// Command payload for the free-panel null checkbox: the flag must stay a JSON boolean
/// (json!(null) is the JSON null literal, not a variable named null).
fn panel_null_cmd(id: u32, value: bool) -> (&'static str, Value) {
    ("panel.set", json!({ "id": id, "null": value }))
}

/// Standalone tree panel: name, material, role, texture, position; sizes come from the contour.
#[allow(clippy::too_many_arguments)]
pub fn panel_editor(
    ui: &mut egui::Ui,
    project: &Project,
    fp: &design::FreePanel,
    size: (f64, f64, f64),
    in_cabinet: bool,
    box_position: Option<[f64; 3]>,
    references: &[(String, String)],
    cmds: &mut Cmds,
) {
    let id = fp.id;
    let mut set = |key: &str, v: Value| cmds.push(("panel.set", json!({ "id": id, key: v })));
    let mut picks: Cmds = Vec::new();
    props(ui, ("pg", id), |ui| {
        caption(ui, "Item name");
        if let Some(n) = text_field(ui, ("panel_name", id), &fp.name) {
            set("name", json!(n));
        }
        ui.end_row();
        caption(ui, "null panel").on_hover_text(crate::i18n::t(
            "No board: no material, thickness 0; still divides the space for shelves, drawers and fronts and is drawn as a line",
        ));
        let mut is_null = fp.null;
        let resp = ui.checkbox(&mut is_null, "");
        if labelled(ui, resp).changed() {
            picks.push(panel_null_cmd(id, is_null));
        }
        ui.end_row();
        if !fp.null {
            caption(ui, "Material");
            if let Some(p) = choose_material(ui, ("pm", id), Some(&fp.material), project, false) {
                push_pick(&mut picks, "panel.set", id, "material", false, p);
            }
            ui.end_row();
            caption(ui, "Grain direction");
            let current = match fp.texture {
                Texture::Horizontal => Texture::Horizontal,
                Texture::Vertical => Texture::Vertical,
                Texture::Default => {
                    if size.1 > size.0 {
                        Texture::Vertical
                    } else {
                        Texture::Horizontal
                    }
                }
            };
            let mut chosen = None;
            ui.horizontal(|ui| {
                if icons::button(
                    ui,
                    Icon::GrainH,
                    22.0,
                    "Horizontal grain",
                    current == Texture::Horizontal,
                )
                .clicked()
                    && fp.texture != Texture::Horizontal
                {
                    chosen = Some(Texture::Horizontal);
                }
                if icons::button(
                    ui,
                    Icon::GrainV,
                    22.0,
                    "Vertical grain",
                    current == Texture::Vertical,
                )
                .clicked()
                    && fp.texture != Texture::Vertical
                {
                    chosen = Some(Texture::Vertical);
                }
            });
            forget_caption(ui);
            if let Some(tex) = chosen {
                set("texture", json!(tex));
            }
            ui.end_row();
        } else {
            caption(ui, "Material");
            ui.weak(crate::i18n::t("none"));
            ui.end_row();
        }
        caption(ui, "Dimensions");
        if fp.segs.len() == 4 {
            ui.horizontal(|ui| {
                let (mut a, mut b) = (size.0, size.1);
                let ra = crate::expr::add(ui, &mut a, |d| {
                    d.range(1.0..=6000.0).suffix(crate::i18n::t(" mm"))
                });
                ui.label("×");
                let rb = crate::expr::add(ui, &mut b, |d| {
                    d.range(1.0..=6000.0).suffix(crate::i18n::t(" mm"))
                });
                let done = |r: &egui::Response| r.drag_stopped() || (r.changed() && !r.dragged());
                if (done(&ra) || done(&rb)) && (a, b) != (size.0, size.1) {
                    picks.push(("panel.resize", json!({ "id": id, "size": [a, b] })));
                }
                ui.weak(format!("× {} mm", size.2));
            });
        } else {
            ui.label(crate::i18n::t(format!(
                "{} × {} × {} mm",
                size.0, size.1, size.2
            )));
        }
        forget_caption(ui);
        ui.end_row();
        if !project.panel_anchors.iter().any(|a| a.panel == id) {
            caption(
                ui,
                if in_cabinet {
                    "Position in cabinet"
                } else {
                    "Panel origin"
                },
            )
            .on_hover_text(crate::i18n::t(if in_cabinet {
                "From the cabinet's front-left-bottom corner, mm"
            } else {
                "Contour corner (0, 0) on the back face; thickness runs along the panel Z axis"
            }));
            // Inside a cabinet the field shows the bounding-box corner from the cabinet corner (the same
            // coordinate used when inserting: bottom face height / left face X); translating the box
            // moves the frame origin by the same delta. Root panels keep the raw frame origin.
            let shown = box_position.unwrap_or(fp.frame.origin);
            if let Some(next) = position_editor(ui, shown) {
                let origin = if box_position.is_some() {
                    std::array::from_fn(|k| fp.frame.origin[k] + (next[k] - shown[k]))
                } else {
                    next
                };
                set(
                    "frame",
                    json!(cabinetcraft_core::geom::Frame { origin, ..fp.frame }),
                );
            }
            ui.end_row();
        }
    });
    cmds.extend(picks);

    let anchors: Vec<design::PanelAnchor> = project
        .panel_anchors
        .iter()
        .filter(|a| a.panel == id)
        .cloned()
        .collect();
    ui.add_space(4.0);
    ui.separator();
    ui.label(egui::RichText::new(crate::i18n::t("Driving dimensions")).strong())
        .on_hover_text(crate::i18n::t(
            "Each dimension keeps one edge of the panel at a distance from an edge of another part",
        ));
    if anchors.is_empty() {
        ui.weak(crate::i18n::t(
            "No dimensions yet: add one to drive the panel from another part.",
        ));
    }
    for (n, a) in anchors.iter().enumerate() {
        let mut row_cmds: Cmds = Vec::new();
        ui.horizontal_wrapped(|ui| {
            let mut axis = a.axis.min(2);
            let axis_resp = egui::ComboBox::from_id_salt(("dim_axis", id, n))
                .width(40.0)
                .selected_text(["X", "Y", "Z"][axis])
                .show_ui(ui, |ui| {
                    for (k, label) in ["X", "Y", "Z"].iter().enumerate() {
                        ui.selectable_value(&mut axis, k, *label);
                    }
                });
            named(
                ui,
                axis_resp.response.on_hover_text(crate::i18n::t("Axis")),
                format!("{} {}", crate::i18n::t("Axis"), n + 1),
            );

            let mut edge = a.edge;
            let edge_resp = egui::ComboBox::from_id_salt(("dim_edge", id, n))
                .width(84.0)
                .selected_text(crate::i18n::t(if edge { "high edge" } else { "low edge" }))
                .show_ui(ui, |ui| {
                    for high in [false, true] {
                        ui.selectable_value(
                            &mut edge,
                            high,
                            crate::i18n::t(if high { "high edge" } else { "low edge" }),
                        );
                    }
                });
            named(
                ui,
                edge_resp.response.on_hover_text(crate::i18n::t(
                    "Edge of the panel the offset is measured to: low (left, back or bottom) or high (right, front or top)",
                )),
                format!("{} {}", crate::i18n::t("Edge of the panel"), n + 1),
            );
            ui.label("→");

            let mut reference = a.reference.clone();
            let selected_ref = references
                .iter()
                .find(|(k, _)| k == &reference)
                .map_or_else(|| reference.clone(), |(_, name)| name.clone());
            let ref_resp = egui::ComboBox::from_id_salt(("dim_ref", id, n))
                .width(112.0)
                .selected_text(selected_ref)
                .show_ui(ui, |ui| {
                    for (key, name) in references {
                        if ui
                            .selectable_label(&reference == key, name.as_str())
                            .clicked()
                        {
                            reference = key.clone();
                        }
                    }
                });
            named(
                ui,
                ref_resp.response.on_hover_text(crate::i18n::t("Reference part")),
                format!("{} {}", crate::i18n::t("Reference part"), n + 1),
            );

            let mut reference_edge = a.reference_edge;
            let ref_edge_resp = egui::ComboBox::from_id_salt(("dim_ref_edge", id, n))
                .width(84.0)
                .selected_text(crate::i18n::t(if reference_edge {
                    "high edge"
                } else {
                    "low edge"
                }))
                .show_ui(ui, |ui| {
                    for high in [false, true] {
                        ui.selectable_value(
                            &mut reference_edge,
                            high,
                            crate::i18n::t(if high { "high edge" } else { "low edge" }),
                        );
                    }
                });
            named(
                ui,
                ref_edge_resp.response.on_hover_text(crate::i18n::t(
                    "Edge of the reference part: low (left, back or bottom) or high (right, front or top)",
                )),
                format!("{} {}", crate::i18n::t("Edge of the reference part"), n + 1),
            );

            let mut distance = a.offset;
            let dist_resp = crate::expr::add(ui, &mut distance, |d| {
                d.speed(1.0)
                    .range(-5000.0..=5000.0)
                    .suffix(crate::i18n::t(" mm"))
            });
            named(
                ui,
                dist_resp.clone().on_hover_text(crate::i18n::t(
                    "Distance from the reference edge to the panel edge, mm; positive towards +X, +Y or +Z",
                )),
                format!("{} {}", crate::i18n::t("Distance"), n + 1),
            );

            if ui
                .small_button(crate::i18n::t("Remove"))
                .on_hover_text(crate::i18n::t("Remove this dimension"))
                .clicked()
            {
                let axis_name = ["x", "y", "z"][a.axis.min(2)];
                row_cmds.push((
                    "panel.dimension.remove",
                    json!({
                        "panel": id,
                        "axis": axis_name,
                        "edge": if a.edge { "high" } else { "low" },
                    }),
                ));
            }
            let distance_done = done(&dist_resp);
            let shape_changed = axis != a.axis.min(2) || edge != a.edge;
            let field_changed = reference != a.reference || reference_edge != a.reference_edge;
            if row_cmds.is_empty()
                && (shape_changed || field_changed || (distance_done && distance != a.offset))
            {
                let axes = ["x", "y", "z"];
                if shape_changed {
                    row_cmds.push((
                        "panel.dimension.remove",
                        json!({
                            "panel": id,
                            "axis": axes[a.axis.min(2)],
                            "edge": if a.edge { "high" } else { "low" },
                        }),
                    ));
                }
                row_cmds.push((
                    "panel.dimension",
                    json!({
                        "panel": id,
                        "axis": axes[axis],
                        "edge": if edge { "high" } else { "low" },
                        "reference": reference,
                        "reference_edge": if reference_edge { "high" } else { "low" },
                        "offset": distance,
                    }),
                ));
            }
        });
        cmds.extend(row_cmds);
    }
    ui.horizontal_wrapped(|ui| {
        let free_slot = [false, true].into_iter().find_map(|edge| {
            (0..3)
                .find(|&axis| !anchors.iter().any(|a| a.axis == axis && a.edge == edge))
                .map(|axis| (axis, edge))
        });
        let can_add = free_slot.is_some() && !references.is_empty();
        let add_tip = crate::i18n::t("Add a dimension that keeps the panel where it is");
        let no_reference = crate::i18n::t("There is no other part to reference the panel to");
        if ui
            .add_enabled(
                can_add,
                egui::Button::new(format!("+ {}", crate::i18n::t("Add dimension"))),
            )
            .on_hover_text(add_tip)
            .on_disabled_hover_text(if references.is_empty() {
                no_reference
            } else {
                crate::i18n::t("Every edge of the panel already has a dimension along every axis")
            })
            .clicked()
            && let Some((axis, edge)) = free_slot
            && let Some((reference, _)) = references.first()
        {
            let axis_name = ["x", "y", "z"][axis];
            cmds.push((
                "panel.dimension",
                json!({
                    "panel": id,
                    "axis": axis_name,
                    "edge": if edge { "high" } else { "low" },
                    "reference": reference,
                    "reference_edge": "low",
                }),
            ));
        }
        if ui
            .add_enabled(
                !anchors.is_empty(),
                egui::Button::new(crate::i18n::t("Remove all dimensions")),
            )
            .on_hover_text(crate::i18n::t("Remove every dimension of the panel"))
            .clicked()
        {
            cmds.push(("panel.anchor.clear", json!({ "panel": id })));
        }
    });
    if ui.button(crate::i18n::t("Delete panel")).clicked() {
        cmds.push(("panel.remove", json!({ "id": id })));
    }
}

pub fn kind_name(k: design::Kind) -> &'static str {
    match k {
        design::Kind::Body => "Carcass",
        design::Kind::Back => "Back panel",
        design::Kind::Door => "Door",
        design::Kind::Drawer => "Drawer front",
        design::Kind::Sliding => "Sliding door",
    }
}

/// Mount type as the interface names it; the strings are the translation keys.
pub fn mount_label(kind: design::MountKind) -> &'static str {
    match kind {
        design::MountKind::Standing => "Standing",
        design::MountKind::Anchored => "Anchored",
        design::MountKind::FrenchCleat => "French cleat",
        design::MountKind::HangingRail => "Hanging rail",
        design::MountKind::Suspended => "Suspended",
        design::MountKind::AdjustableLegs => "Adjustable legs",
        design::MountKind::BuiltIn => "Built-in",
        design::MountKind::Island => "Island",
    }
}

/// Door style as the interface names it; the strings are translation keys.
pub fn door_style_label(style: design::DoorStyle) -> &'static str {
    match style {
        design::DoorStyle::Flat => "Flat",
        design::DoorStyle::Gola => "Gola",
        design::DoorStyle::Glass => "Glass",
        design::DoorStyle::Frame => "Frame door",
    }
}

/// Handle kind as the interface names it; the strings are translation keys.
pub fn handle_label(kind: design::HandleKind) -> &'static str {
    match kind {
        design::HandleKind::None => "None",
        design::HandleKind::Bar => "Bar handle",
        design::HandleKind::Knob => "Knob",
        design::HandleKind::Gola => "Gola profile",
    }
}

/// Handle position as the interface names it; the strings are translation keys.
/// Where the drawer bottom sits, as the interface names it; the strings are translation keys.
pub fn drawer_bottom_label(placement: design::DrawerBottom) -> &'static str {
    match placement {
        design::DrawerBottom::Inside => "Between the sides",
        design::DrawerBottom::Under => "Under the box",
    }
}

pub fn handle_position_label(position: design::HandlePosition) -> &'static str {
    match position {
        design::HandlePosition::Top => "At the top",
        design::HandlePosition::Middle => "In the middle",
        design::HandlePosition::Bottom => "At the bottom",
    }
}

/// Text field with a draft: typed text is kept while the field has focus
/// and returned on leaving the field or Enter, if it differs from `value`.
pub fn text_field(ui: &mut egui::Ui, key: impl egui::AsId, value: &str) -> Option<String> {
    text_field_named(ui, key, value, None)
}

/// `text_field` with an accessible name for fields that have no caption next to them.
pub fn text_field_named(
    ui: &mut egui::Ui,
    key: impl egui::AsId,
    value: &str,
    name: Option<&str>,
) -> Option<String> {
    let id = egui::Id::new(key);
    let mut draft = ui
        .data_mut(|d| d.get_temp::<String>(id))
        .unwrap_or_else(|| value.to_owned());
    let edit = egui::TextEdit::singleline(&mut draft)
        .id(id.with("edit"))
        .desired_width(ui.available_width().min(320.0));
    let r = ui.add(edit);
    let r = match name {
        Some(name) => named(ui, r, crate::i18n::t(name)),
        None => labelled(ui, r),
    };
    if r.lost_focus() {
        ui.data_mut(|d| d.remove::<String>(id));
        return (draft != value).then_some(draft);
    }
    if r.has_focus() {
        ui.data_mut(|d| d.insert_temp(id, draft));
    }
    None
}

/// Cabinet fields. Each change is a command `cabinet.set` etc.
/// Cabinet fields with the front selected in the 3D view (its index in the generated front list); `None` — the
/// front chosen in the properties panel last time.
pub fn cabinet_editor_at(
    ui: &mut egui::Ui,
    project: &Project,
    c: &design::Cabinet,
    front: Option<usize>,
    cmds: &mut Cmds,
) {
    let id = c.id;
    let mut set = |key: &str, v: Value| cmds.push(("cabinet.set", json!({ "id": id, key: v })));
    let mut picks: Cmds = Vec::new();
    props(ui, ("cab", id), |ui| {
        caption(ui, "Name");
        if let Some(name) = text_field(ui, ("cab_name", id), &c.name) {
            set("name", json!(name));
        }
        ui.end_row();
        for (key, label, value, min) in [
            ("width", "Width", c.width, 50.0),
            ("height", "Height", c.height, 50.0),
            ("depth", "Depth", c.depth, 50.0),
            ("plinth", "Plinth", c.plinth, 0.0),
            ("door_gap", "Door gap", c.door_gap, 0.0),
        ] {
            caption(ui, label);
            let mut v = value;
            // Apply on release so that a drag yields a single undo step.
            let r = crate::expr::add(ui, &mut v, |d| {
                d.range(min..=6000.0).suffix(crate::i18n::t(" mm"))
            });
            if (r.drag_stopped() || (r.changed() && !r.dragged())) && v != value {
                set(key, json!(v));
            }
            ui.end_row();
        }
        if c.plinth > 0.0 {
            caption(ui, "Plinth on legs").on_hover_text(crate::i18n::t(
                "Adjustable legs instead of the plinth board: the side panels stand on them",
            ));
            let mut on = c.legs;
            let resp = ui.checkbox(&mut on, "");
            if labelled(ui, resp).changed() {
                set("legs", json!(on));
            }
            ui.end_row();
        }
        caption(ui, "Position X, Y, Z");
        if let Some(pos) = position_editor(ui, c.position) {
            set("position", json!(pos));
        }
        ui.end_row();
        caption(ui, "Drawer depth");
        if let Some(v) = optional_mm(ui, c.drawer_depth, "cabinet depth") {
            set("drawer_depth", json!(v));
        }
        ui.end_row();
        caption(ui, "Fasteners").on_hover_text(crate::i18n::t(
            "Drilling for all cabinet joints; shelves on shelf supports",
        ));
        if let Some(v) = choose(
            ui,
            ("cab_fast", id),
            c.fastener.as_deref(),
            &fastener_names(project),
            true,
        ) {
            set("fastener", json!(v));
        }
        ui.end_row();
        caption(ui, "Doors");
        let mut doors = c.doors;
        let r = crate::expr::add(ui, &mut doors, |d| d.range(0..=8));
        if (r.drag_stopped() || (r.changed() && !r.dragged())) && doors != c.doors {
            set("doors", json!(doors));
        }
        ui.end_row();
        caption(ui, "Method").on_hover_text(crate::i18n::t("Manufacturing method of this cabinet"));
        // The project keeps copies of the methods it uses; the global library is offered too, and
        // `cabinet.set` copies the chosen one into the project on use.
        let mut method_names: Vec<String> =
            project.methods.iter().map(|m| m.name.clone()).collect();
        for name in design::methods::load().into_iter().map(|m| m.name) {
            if !method_names.contains(&name) {
                method_names.push(name);
            }
        }
        if let Some(v) = choose(
            ui,
            ("cab_method", id),
            c.method.as_deref(),
            &method_names,
            true,
        ) {
            set("method", json!(v));
        }
        ui.end_row();
        caption(ui, "Gola profile").on_hover_text(crate::i18n::t("Handleless front: doors cut at the top, two strips inside; a wide gap between drawer fronts"));
        let mut gola = c.gola;
        let resp = ui.checkbox(&mut gola, "");
        if labelled(ui, resp).changed() {
            set("gola", json!(gola));
        }
        ui.end_row();
        if c.doors > 0 {
            caption(ui, "Door overhang").on_hover_text(crate::i18n::t(
                "How far the doors hang below the cabinet, mm",
            ));
            let mut over = c.door_overhang;
            let r = crate::expr::add(ui, &mut over, |d| {
                d.range(0.0..=200.0).suffix(crate::i18n::t(" mm"))
            });
            if (r.drag_stopped() || (r.changed() && !r.dragged())) && over != c.door_overhang {
                set("door_overhang", json!(over));
            }
            ui.end_row();
        }
        if c.doors > 0 {
            caption(ui, "Door style").on_hover_text(crate::i18n::t("Flat — one panel, gola — handleless profile, frame — stiles and rails, glass — a frame with a glass panel"));
            let mut style = c.door_style();
            let resp = egui::ComboBox::from_id_salt(("cab_style", id))
                .width(VALUE_W)
                .selected_text(crate::i18n::t(door_style_label(style)))
                .show_ui(ui, |ui| {
                    for s in design::DoorStyle::ALL {
                        ui.selectable_value(&mut style, s, crate::i18n::t(door_style_label(s)));
                    }
                });
            labelled(ui, resp.response);
            if style != c.door_style() {
                set("style", json!(style));
            }
            ui.end_row();
        }
        if c.doors > 0 || !c.spaces().is_empty() {
            caption(ui, "Opening").on_hover_text(crate::i18n::t(
                "How the fronts open: push (no handle), a bar, a knob or the handleless gola profile",
            ));
            let mut handle = c.handle_kind();
            let resp = egui::ComboBox::from_id_salt(("cab_handle", id))
                .width(VALUE_W)
                .selected_text(crate::i18n::t(handle_label(handle)))
                .show_ui(ui, |ui| {
                    for k in design::HandleKind::ALL {
                        ui.selectable_value(&mut handle, k, crate::i18n::t(handle_label(k)));
                    }
                });
            labelled(ui, resp.response);
            if handle != c.handle_kind() {
                set("handle", json!(handle));
            }
            ui.end_row();
            if matches!(
                c.handle_kind(),
                design::HandleKind::Bar | design::HandleKind::Knob
            ) {
                caption(ui, "Handle length")
                    .on_hover_text(crate::i18n::t("Bar length, mm; a knob has no length"));
                if let Some(v) = mm(ui, c.handle_length, 60.0..=2000.0) {
                    set("handle_length", json!(v));
                }
                ui.end_row();
                caption(ui, "Handle position").on_hover_text(crate::i18n::t(
                    "Where the handle sits on the front: top, middle or bottom",
                ));
                let mut position = c.handle_position;
                let resp = egui::ComboBox::from_id_salt(("cab_handle_pos", id))
                    .width(VALUE_W)
                    .selected_text(crate::i18n::t(handle_position_label(position)))
                    .show_ui(ui, |ui| {
                        for p in design::HandlePosition::ALL {
                            ui.selectable_value(
                                &mut position,
                                p,
                                crate::i18n::t(handle_position_label(p)),
                            );
                        }
                    });
                labelled(ui, resp.response);
                if position != c.handle_position {
                    set("handle_position", json!(position));
                }
                ui.end_row();
            }
        }
        // Hardware models: the project copies plus the global catalogue.
        for (kind, label, current) in [
            (design::HardwareKind::Hinge, "Hinge model", c.hinge.clone()),
            (
                design::HardwareKind::Runner,
                "Runner model",
                c.runner.clone(),
            ),
            (
                design::HardwareKind::Handle,
                "Handle model",
                c.handle_hardware.clone(),
            ),
        ] {
            caption(ui, label);
            let mut chosen = current.clone().unwrap_or_default();
            let shown = if chosen.is_empty() {
                crate::i18n::t("Built-in")
            } else {
                chosen.clone()
            };
            let resp = egui::ComboBox::from_id_salt(("cab_hw", kind.as_str(), id))
                .width(VALUE_W)
                .selected_text(shown)
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut chosen, String::new(), crate::i18n::t("Built-in"));
                    for name in hardware_options(project, kind) {
                        ui.selectable_value(&mut chosen, name.clone(), name);
                    }
                });
            labelled(ui, resp.response);
            if chosen != current.unwrap_or_default() {
                let field = match kind {
                    design::HardwareKind::Hinge => "hinge",
                    design::HardwareKind::Runner => "runner",
                    design::HardwareKind::Handle => "handle_hardware",
                };
                set(
                    field,
                    if chosen.is_empty() {
                        json!(null)
                    } else {
                        json!(chosen)
                    },
                );
            }
            ui.end_row();
        }
        for (key, label, value, banding) in [
            ("material", "Material", Some(c.material.clone()), false),
            (
                "door_material",
                "Door material",
                c.door_material.clone(),
                false,
            ),
            ("back", "Back panel", c.back.clone(), false),
            ("edge", "Edge banding", c.edge.clone(), true),
            ("door_edge", "Door edge banding", c.door_edge.clone(), true),
        ] {
            caption(ui, label);
            let picked = if banding {
                choose_edge(ui, (key, id), value.as_deref(), project, key != "material")
            } else {
                choose_material(ui, (key, id), value.as_deref(), project, key != "material")
            };
            if let Some(p) = picked {
                push_pick(&mut picks, "cabinet.set", id, key, banding, p);
            }
            ui.end_row();
        }
        if c.back.is_some() {
            caption(ui, "Back panel in grooves").on_hover_text(crate::i18n::t("Grooves in the sides, bottom and top instead of nailing the back panel on; shelves and partitions stop in front of it"));
            let mut on = c.back_groove.is_some();
            let resp = ui.checkbox(&mut on, "");
            if labelled(ui, resp).changed() {
                set("back_groove", if on { json!({}) } else { Value::Null });
            }
            ui.end_row();
            if let Some(g) = c.back_groove {
                for (key, label, value) in [
                    ("offset", "Groove from the back edge", g.offset),
                    ("depth", "Groove depth", g.depth),
                ] {
                    caption(ui, label);
                    let mut v = value;
                    let r = crate::expr::add(ui, &mut v, |d| {
                        d.range(0.0..=100.0).suffix(crate::i18n::t(" mm"))
                    });
                    if (r.drag_stopped() || (r.changed() && !r.dragged())) && v != value {
                        let mut g = serde_json::to_value(g).unwrap_or_default();
                        g[key] = json!(v);
                        set("back_groove", g);
                    }
                    ui.end_row();
                }
                caption(ui, "Groove width");
                if let Some(v) = optional_mm(ui, g.width, "back panel + 1") {
                    let mut g = serde_json::to_value(g).unwrap_or_default();
                    g["width"] = json!(v);
                    set("back_groove", g);
                }
                ui.end_row();
            }
        }
    });
    cmds.extend(picks);

    ui.add_space(4.0);
    ui.separator();
    ui.label(egui::RichText::new(crate::i18n::t("Mounting")).strong());
    let mut mount_set = |v: Value| cmds.push(("cabinet.set", v));
    props(ui, ("cab_mounting", id), |ui| {
        let kind = c.mount_kind();
        caption(ui, "Type");
        let mut chosen = kind;
        let resp = egui::ComboBox::from_id_salt(("cab_mount", id))
            .width(VALUE_W)
            .selected_text(crate::i18n::t(mount_label(chosen)))
            .show_ui(ui, |ui| {
                for k in design::MountKind::ALL {
                    ui.selectable_value(&mut chosen, k, crate::i18n::t(mount_label(k)));
                }
            });
        labelled(ui, resp.response);
        if chosen != kind {
            // The default hardware of the type, so its fields appear and the mount validates at once.
            let mut p = design::templates::mount_fields(chosen);
            p["id"] = json!(id);
            mount_set(p);
        }
        ui.end_row();
        caption(ui, "Mount clearance").on_hover_text(crate::i18n::t(
            "Gap between the cabinet and the wall or ceiling it is fixed to",
        ));
        if let Some(v) = mm(ui, c.mount_clearance, 0.0..=design::mount::MAX_CLEARANCE) {
            mount_set(json!({ "id": id, "mount_clearance": v }));
        }
        ui.end_row();
        caption(ui, "Mount height").on_hover_text(crate::i18n::t(
            "Height of the fixing above the cabinet's bottom; 0 — automatic",
        ));
        if let Some(v) = mm(ui, c.mount_height, 0.0..=c.height.max(100.0)) {
            mount_set(json!({ "id": id, "mount_height": v }));
        }
        ui.end_row();
        if c.anchor.is_some() || kind == design::MountKind::Anchored {
            let mut anchor = c.anchor.unwrap_or_default();
            let mut changed = false;
            caption(ui, "Anchor setback");
            if let Some(v) = mm(ui, anchor.setback, 0.0..=100.0) {
                anchor.setback = v;
                changed = true;
            }
            ui.end_row();
            caption(ui, "Anchor count").on_hover_text(crate::i18n::t(
                "Zero — two screws per started 600 mm of width",
            ));
            let mut count = anchor.count;
            let r = crate::expr::add(ui, &mut count, |d| d.range(0..=20));
            if (r.drag_stopped() || (r.changed() && !r.dragged())) && count != anchor.count {
                anchor.count = count;
                changed = true;
            }
            ui.end_row();
            caption(ui, "Anchor diameter");
            if let Some(v) = mm(ui, anchor.diameter, 1.0..=12.0) {
                anchor.diameter = v;
                changed = true;
            }
            ui.end_row();
            if changed {
                mount_set(json!({ "id": id, "anchor": anchor }));
            }
        }
        if c.rail.is_some() || kind == design::MountKind::HangingRail {
            let mut rail = c.rail.unwrap_or_else(design::Cleat::rail);
            let mut changed = false;
            caption(ui, "Rail length").on_hover_text(crate::i18n::t("Zero — the cabinet width"));
            if let Some(v) = mm(ui, rail.length, 0.0..=6000.0) {
                rail.length = v;
                changed = true;
            }
            ui.end_row();
            caption(ui, "Rail height");
            if let Some(v) = mm(ui, rail.height, 1.0..=200.0) {
                rail.height = v;
                changed = true;
            }
            ui.end_row();
            caption(ui, "Rail offset");
            if let Some(v) = mm(ui, rail.offset, 0.0..=100.0) {
                rail.offset = v;
                changed = true;
            }
            ui.end_row();
            if changed {
                mount_set(json!({ "id": id, "rail": rail }));
            }
        }
        if c.cleat.is_some() || kind == design::MountKind::FrenchCleat {
            let mut cleat = c.cleat.unwrap_or_else(design::Cleat::french);
            let mut changed = false;
            caption(ui, "Cleat length").on_hover_text(crate::i18n::t("Zero — the cabinet width"));
            if let Some(v) = mm(ui, cleat.length, 0.0..=6000.0) {
                cleat.length = v;
                changed = true;
            }
            ui.end_row();
            caption(ui, "Cleat height");
            if let Some(v) = mm(ui, cleat.height, 1.0..=250.0) {
                cleat.height = v;
                changed = true;
            }
            ui.end_row();
            caption(ui, "Cleat offset");
            if let Some(v) = mm(ui, cleat.offset, 0.0..=100.0) {
                cleat.offset = v;
                changed = true;
            }
            ui.end_row();
            if changed {
                mount_set(json!({ "id": id, "cleat": cleat }));
            }
        }
    });

    let board = project.material(&c.material).map_or(16.0, |m| m.thickness);
    ui.label(crate::i18n::t("Partitions (from left or right, mm):"));
    for (i, &stored) in c.partitions.iter().enumerate() {
        ui.horizontal(|ui| {
            let mut from_right = c.partitions_from_right.get(i).copied().unwrap_or(false);
            let was_right = from_right;
            let mut v = stored;
            egui::ComboBox::from_id_salt(("partition_from", id, i))
                .width(90.0)
                .selected_text(crate::i18n::t(if from_right {
                    "From right"
                } else {
                    "From left"
                }))
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut from_right, false, crate::i18n::t("From left"));
                    ui.selectable_value(&mut from_right, true, crate::i18n::t("From right"));
                });
            let mut changed = from_right != was_right;
            if changed {
                let left_face = if was_right { c.width - v - board } else { v };
                v = if from_right {
                    c.width - left_face - board
                } else {
                    left_face
                };
            }
            let before = v;
            let r = crate::expr::add(ui, &mut v, |d| {
                d.range(0.0..=c.width).suffix(crate::i18n::t(" mm"))
            });
            if (r.drag_stopped() || (r.changed() && !r.dragged())) && v != before {
                changed = true;
            }
            if changed {
                let mut xs = c.partitions.clone();
                xs[i] = v;
                let mut flags = c.partitions_from_right.clone();
                flags.resize(c.partitions.len(), false);
                flags[i] = from_right;
                cmds.push((
                    "cabinet.set",
                    json!({ "id": id, "partitions": xs, "partitions_from_right": flags }),
                ));
            }
            if ui.small_button(crate::i18n::t("delete")).clicked() {
                cmds.push(("partition.remove", json!({ "cabinet": id, "index": i })));
            }
        });
    }
    if ui
        .button(crate::i18n::t("+ Partition in the middle"))
        .clicked()
    {
        let t = project.material(&c.material).map_or(16.0, |m| m.thickness);
        cmds.push((
            "partition.add",
            json!({ "cabinet": id, "x": ((c.width - t) / 2.0).round() }),
        ));
    }

    ui.label(crate::i18n::t("Shelves (section, from bottom or top, mm):"));
    for (i, sh) in c.shelves.iter().enumerate() {
        ui.horizontal(|ui| {
            let mut sec = sh.section;
            let mut from_top = sh.top_gap.is_some();
            let was_top = from_top;
            let mut v = sh.top_gap.unwrap_or(sh.height);
            let thick = if sh.null { 0.0 } else { board };
            let r1 = crate::expr::add(ui, &mut sec, |d| {
                d.range(0..=c.partitions.len()).prefix("section")
            });
            let r1 = crate::editors::named(ui, r1, format!("Estante {} sección", i + 1));
            egui::ComboBox::from_id_salt(("shelf_from", id, i))
                .width(90.0)
                .selected_text(crate::i18n::t(if from_top {
                    "From top"
                } else {
                    "From bottom"
                }))
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut from_top, false, crate::i18n::t("From bottom"));
                    ui.selectable_value(&mut from_top, true, crate::i18n::t("From top"));
                });
            if from_top != was_top {
                if from_top {
                    v = (c.height - (c.plinth + board + sh.height + thick)).max(0.0);
                } else {
                    let gap = sh.top_gap.unwrap_or(0.0);
                    v = (c.height - gap - thick - c.plinth - board).max(0.0);
                }
            }
            let before_v = v;
            let r2 = crate::expr::add(ui, &mut v, |d| {
                d.range(0.0..=c.height).suffix(crate::i18n::t(" mm"))
            });
            let r2 = crate::editors::named(ui, r2, format!("Estante {} altura", i + 1));
            let mut null = sh.null;
            let null_resp = ui
                .checkbox(&mut null, crate::i18n::t("null panel"))
                .on_hover_text(crate::i18n::t(
                    "No board: the line only divides the section into spaces, for drawers above and below",
                ));
            let null_resp = crate::editors::named(
                ui,
                null_resp,
                format!("Estante {} panel nulo", i + 1),
            );
            let done = |r: &egui::Response| r.drag_stopped() || (r.changed() && !r.dragged());
            let value_changed = (done(&r2) && v != before_v) || from_top != was_top;
            if done(&r1) || value_changed || null_resp.changed() {
                let bottom_height = if from_top {
                    (c.height - v - thick - c.plinth - board).max(0.0)
                } else {
                    v
                };
                let mut shelves = c.shelves.clone();
                // Keep the persistent id: editing a shelf must not change the identity of its part.
                shelves[i] = design::Shelf {
                    id: shelves[i].id,
                    section: sec,
                    height: bottom_height,
                    null,
                    top_gap: from_top.then_some(v),
                };
                cmds.push(("cabinet.set", json!({ "id": id, "shelves": shelves })));
            }
            if ui.small_button(crate::i18n::t("delete")).clicked() {
                cmds.push(("shelf.remove", json!({ "cabinet": id, "index": i })));
            }
        });
    }
    ui.horizontal(|ui| {
        for sec in 0..=c.partitions.len() {
            if ui
                .button(crate::i18n::t(format!("+ Shelf in section {}", sec)))
                .clicked()
            {
                let top = c
                    .shelves
                    .iter()
                    .filter(|s| s.section == sec)
                    .map(|s| {
                        s.height_in(c.height, c.plinth, board, if s.null { 0.0 } else { board })
                    })
                    .fold(0.0, f64::max);
                cmds.push((
                    "shelf.add",
                    json!({ "cabinet": id, "section": sec, "height": top + 350.0 }),
                ));
            }
        }
    });
    ui.label(crate::i18n::t("Drawers per space")).on_hover_text(
        crate::i18n::t(
            "Each stack lives in a space: from the carcass floor or a shelf up to the next shelf of its section, or to the top panel; the fronts share the space automatically",
        ),
    );
    // One stack per space: choose how many drawers it holds; their heights rescale automatically.
    let mut spaces = c.spaces();
    let mut spaces_dirty = false;
    let t = project.material(&c.material).map_or(18.0, |m| m.thickness);
    let mut j = 0;
    while j < spaces.len() {
        let mut remove_space = false;
        ui.horizontal(|ui| {
            ui.strong(format!("{} {}", crate::i18n::t("Space"), j + 1));
            if !c.partitions.is_empty() {
                let mut sec = spaces[j].section;
                let r = crate::expr::add(ui, &mut sec, |d| {
                    d.range(0..=c.partitions.len())
                        .prefix(crate::i18n::t("section"))
                });
                if (r.drag_stopped() || (r.changed() && !r.dragged())) && sec != spaces[j].section {
                    spaces[j].section = sec;
                    spaces_dirty = true;
                }
            }
            crate::editors::field_label(ui, "floor");
            let mut bottom = spaces[j].bottom;
            let r = crate::expr::add(ui, &mut bottom, |d| {
                d.range(0.0..=c.height).suffix(crate::i18n::t(" mm"))
            });
            let r = crate::editors::named(
                ui,
                r,
                format!("{} {} {}", crate::i18n::t("Space"), j + 1, "piso"),
            );
            if (r.drag_stopped() || (r.changed() && !r.dragged())) && bottom != spaces[j].bottom {
                spaces[j].bottom = bottom;
                spaces_dirty = true;
            }
            crate::editors::field_label(ui, "Drawers");
            let count = spaces[j].heights.len();
            let mut next = count as u32;
            let r = ui.add(egui::DragValue::new(&mut next).range(1..=20).speed(1.0));
            let r = crate::editors::named(
                ui,
                r,
                format!(
                    "{} {} {}",
                    crate::i18n::t("Drawers"),
                    crate::i18n::t("Space"),
                    j + 1
                ),
            );
            if r.changed() && next as usize != count {
                spaces[j].heights = drawer_heights(&spaces[j].heights, next as usize, c.doors > 0);
                spaces_dirty = true;
            }
            if ui.small_button(crate::i18n::t("delete")).clicked() {
                remove_space = true;
            }
        });
        if remove_space {
            spaces.remove(j);
            spaces_dirty = true;
            continue;
        }
        ui.horizontal(|ui| {
            crate::editors::field_label(ui, "Opening");
            let current = spaces[j].opening;
            let mut chosen = current;
            let shown = match current {
                None => crate::i18n::t("Like the cabinet"),
                Some(design::HandleKind::None) => crate::i18n::t("Push (no handle)"),
                Some(kind) => crate::i18n::t(crate::editors::handle_label(kind)),
            };
            let resp = egui::ComboBox::from_id_salt(("space_opening", id, j))
                .width(VALUE_W)
                .selected_text(shown)
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut chosen, None, crate::i18n::t("Like the cabinet"));
                    for kind in design::HandleKind::ALL {
                        let label = match kind {
                            design::HandleKind::None => "Push (no handle)",
                            other => crate::editors::handle_label(other),
                        };
                        ui.selectable_value(&mut chosen, Some(kind), crate::i18n::t(label));
                    }
                });
            let resp = crate::editors::labelled(ui, resp.response).on_hover_text(crate::i18n::t(
                "How this stack opens: like the cabinet, gola, bar handle, knob or push",
            ));
            let _ = resp;
            if chosen != current {
                spaces[j].opening = chosen;
                spaces_dirty = true;
            }
        });
        if spaces[j].heights.iter().any(|&h| h != 0.0)
            && ui
                .small_button(crate::i18n::t("Auto heights"))
                .on_hover_text(crate::i18n::t(
                    "Reset the fronts of this space to equal automatic heights",
                ))
                .clicked()
        {
            spaces[j].heights = vec![0.0; spaces[j].heights.len()];
            spaces_dirty = true;
        }
        j += 1;
    }
    if ui.button(crate::i18n::t("+ Drawers in a space")).clicked() {
        // A new space goes above the highest shelf of the section, or at the bottom.
        let above = c
            .shelves
            .iter()
            .filter(|s| s.section == 0)
            .map(|s| s.height_in(c.height, c.plinth, board, if s.null { 0.0 } else { board }))
            .fold(0.0, f64::max);
        let bottom = if above > 0.0 { above + t } else { 0.0 };
        spaces.push(design::DrawerSpace {
            section: 0,
            bottom,
            heights: if c.doors > 0 { vec![300.0] } else { vec![0.0] },
            opening: None,
        });
        spaces_dirty = true;
    }
    if spaces_dirty {
        // The explicit spaces replace the legacy single stack.
        cmds.push((
            "cabinet.set",
            json!({ "id": id, "drawer_spaces": spaces, "drawers": [] }),
        ));
    }
    front_section(ui, project, c, front, cmds);
    if ui.button(crate::i18n::t("Delete cabinet")).clicked() {
        cmds.push(("cabinet.remove", json!({ "id": id })));
    }
}

/// Front heights when a space changes to `count` drawers: automatic equal heights (0) when the
/// cabinet has no doors; with doors they share the current total (or 300 mm for a new stack), since
/// auto fronts only fill a cabinet without doors.
fn drawer_heights(old: &[f64], count: usize, doors: bool) -> Vec<f64> {
    if !doors {
        return vec![0.0; count];
    }
    let total = if old.is_empty() || old.iter().any(|&h| h <= 0.0) {
        300.0
    } else {
        old.iter().sum::<f64>()
    };
    let each = ((total / count as f64) * 10.0).round() / 10.0;
    vec![each; count]
}

/// The front shown in the properties panel: a newly selected front from the 3D view wins once, then the row
/// clicked here stays chosen.
fn front_choice(ui: &egui::Ui, cabinet: u32, count: usize, front: Option<usize>) -> usize {
    let id = egui::Id::new(("cab_front_sel", cabinet));
    let sync = egui::Id::new(("cab_front_sync", cabinet));
    match front {
        Some(f) => {
            if ui.data(|d| d.get_temp::<usize>(sync)) != Some(f) {
                ui.data_mut(|d| {
                    d.insert_temp(id, f);
                    d.insert_temp(sync, f);
                });
            }
        }
        None => ui.data_mut(|d| d.remove::<usize>(sync)),
    }
    ui.data(|d| d.get_temp::<usize>(id))
        .unwrap_or(0)
        .min(count.saturating_sub(1))
}

/// Generated front list (drawer fronts from the bottom up, then door leaves from left to right) and the editor of
/// the chosen one: its own width and height and a shift from the generated position. The counts stay the generator.
fn front_section(
    ui: &mut egui::Ui,
    project: &Project,
    c: &design::Cabinet,
    front: Option<usize>,
    cmds: &mut Cmds,
) {
    let Ok(fronts) = design::fronts::list(project, c) else {
        return;
    };
    if fronts.is_empty() {
        return;
    }
    ui.add_space(4.0);
    ui.separator();
    ui.label(egui::RichText::new(crate::i18n::t("Fronts")).strong())
        .on_hover_text(crate::i18n::t("Drawer fronts from the bottom up, then door leaves from left to right; the door and drawer counts stay the generator"));
    let chosen = front_choice(ui, c.id, fronts.len(), front);
    let mut next = chosen;
    for f in &fronts {
        ui.horizontal(|ui| {
            if ui
                .selectable_label(
                    f.index == chosen,
                    format!("{} {}", f.index + 1, crate::i18n::t(f.kind.label())),
                )
                .clicked()
            {
                next = f.index;
            }
            ui.weak(format!("{} × {} mm", crate::num(f.w), crate::num(f.h)));
        });
    }
    if next != chosen {
        ui.data_mut(|d| d.insert_temp(egui::Id::new(("cab_front_sel", c.id)), next));
    }
    let Some(f) = fronts.iter().find(|f| f.index == next) else {
        return;
    };
    ui.label(
        egui::RichText::new(format!(
            "{} {} · {}",
            crate::i18n::t("Selected front"),
            next + 1,
            crate::i18n::t(f.kind.label())
        ))
        .strong(),
    );
    let mut entry = c
        .fronts
        .iter()
        .find(|o| o.index == next)
        .copied()
        .unwrap_or(design::FrontOverride {
            index: next,
            ..Default::default()
        });
    let (mut changed, mut reset) = (false, false);
    let mut resized_drawer: Option<f64> = None;
    props(ui, ("cab_front", c.id), |ui| {
        caption(ui, "Width");
        ui.horizontal(|ui| {
            let mut on = entry.width.is_some();
            let resp = ui.checkbox(&mut on, "").on_hover_text(crate::i18n::t(
                "A width of its own instead of the generated one",
            ));
            if labelled(ui, resp).changed() {
                entry.width = on.then_some(f.w);
                changed = true;
            }
            match entry.width {
                Some(w) => {
                    let mut v = w;
                    let r = crate::expr::add(ui, &mut v, |d| {
                        d.range(1.0..=c.width).suffix(crate::i18n::t(" mm"))
                    });
                    if (r.drag_stopped() || (r.changed() && !r.dragged())) && v != w {
                        entry.width = Some(v);
                        changed = true;
                    }
                }
                None => {
                    ui.weak(format!("{} mm", crate::num(f.w)));
                }
            }
        });
        ui.end_row();
        caption(ui, "Height");
        if f.kind == design::FrontKind::Drawer {
            // A drawer height belongs to its stack: the other fronts of the space rescale to fit.
            let mut v = f.h;
            let r = crate::expr::add(ui, &mut v, |d| {
                d.range(100.0..=c.height).suffix(crate::i18n::t(" mm"))
            });
            let r = r.on_hover_text(crate::i18n::t(
                "Changing one drawer front rescales the other fronts of its space",
            ));
            if (r.drag_stopped() || (r.changed() && !r.dragged())) && (v - f.h).abs() > 1e-9 {
                resized_drawer = Some(v);
            }
        } else {
            ui.horizontal(|ui| {
                let mut on = entry.height.is_some();
                let resp = ui.checkbox(&mut on, "").on_hover_text(crate::i18n::t(
                    "A height of its own instead of the generated one",
                ));
                if labelled(ui, resp).changed() {
                    entry.height = on.then_some(f.h);
                    changed = true;
                }
                match entry.height {
                    Some(h) => {
                        let mut v = h;
                        let r = crate::expr::add(ui, &mut v, |d| {
                            d.range(1.0..=c.height).suffix(crate::i18n::t(" mm"))
                        });
                        if (r.drag_stopped() || (r.changed() && !r.dragged())) && v != h {
                            entry.height = Some(v);
                            changed = true;
                        }
                    }
                    None => {
                        ui.weak(format!("{} mm", crate::num(f.h)));
                    }
                }
            });
        }
        ui.end_row();
        caption(ui, "Offset X");
        let dx = entry.x.unwrap_or(0.0);
        if let Some(v) = mm(ui, dx, -c.width..=c.width) {
            entry.x = (v.abs() > 1e-9).then_some(v);
            changed = true;
        }
        ui.end_row();
        caption(ui, "Offset Y");
        let dy = entry.y.unwrap_or(0.0);
        if let Some(v) = mm(ui, dy, -c.height..=c.height) {
            entry.y = (v.abs() > 1e-9).then_some(v);
            changed = true;
        }
        ui.end_row();
    });
    ui.horizontal(|ui| {
        if ui.button(crate::i18n::t("Reset front")).clicked() {
            reset = true;
        }
        ui.weak(crate::i18n::t(f.kind.label()));
    });
    if reset || changed {
        let mut list = c.fronts.clone();
        list.retain(|o| o.index != next);
        if !reset {
            list.push(entry);
        }
        list.sort_by_key(|o| o.index);
        cmds.push(("cabinet.set", json!({ "id": c.id, "fronts": list })));
    }
    if let Some(height) = resized_drawer {
        cmds.push((
            "front.resize",
            json!({ "cabinet": c.id, "front": next, "height": height }),
        ));
    }
}

/// `cabinet.set` that removes one drawer front. The ids of the remaining fronts stay with them.
/// The spaces editor does not call it any more; the test that pins the ids does.
#[cfg(test)]
pub fn remove_drawer(c: &design::Cabinet, i: usize) -> Cmds {
    let mut drawers = c.drawers.clone();
    drawers.remove(i);
    let mut drawer_ids = c.drawer_ids.clone();
    if i < drawer_ids.len() {
        drawer_ids.remove(i);
    }
    vec![(
        "cabinet.set",
        json!({ "id": c.id, "drawers": drawers, "drawer_ids": drawer_ids }),
    )]
}

/// Segment points for drawing (arcs as a polyline).
fn seg_points(s: &cabinetcraft_core::contour::Seg) -> Vec<[f64; 2]> {
    use cabinetcraft_core::contour::Seg;
    match *s {
        Seg::Line { a, b } => vec![a, b],
        Seg::Arc { a, b, c, ccw } => {
            let r = (a[0] - c[0]).hypot(a[1] - c[1]);
            let ang = |p: [f64; 2]| (p[1] - c[1]).atan2(p[0] - c[0]);
            let tau = std::f64::consts::TAU;
            let sweep = if ccw {
                ang(b) - ang(a)
            } else {
                ang(a) - ang(b)
            }
            .rem_euclid(tau);
            let sweep = if sweep < 1e-12 { tau } else { sweep };
            let sign = if ccw { 1.0 } else { -1.0 };
            (0..=32)
                .map(|i| {
                    let t = ang(a) + sign * sweep * i as f64 / 32.0;
                    [c[0] + r * t.cos(), c[1] + r * t.sin()]
                })
                .collect()
        }
        Seg::Circle { c, r } => (0..=48)
            .map(|i| {
                let t = std::f64::consts::TAU * i as f64 / 48.0;
                [c[0] + r * t.cos(), c[1] + r * t.sin()]
            })
            .collect(),
    }
}

/// Click on the contour diagram: edge under the cursor, nearby vertex and point in mm of the panel axes.
#[derive(Clone, Copy, Debug)]
pub struct ContourClick {
    pub segment: Option<usize>,
    pub vertex: Option<[f64; 2]>,
    pub point: [f64; 2],
}

/// Panel contour diagram (as in Bazis when edge banding: panel parallel to the screen). Banded edges —
/// thick line with a thickness label, edge under the cursor — orange, vertices — circles.
pub fn contour_view(
    ui: &mut egui::Ui,
    segs: &[cabinetcraft_core::contour::Seg],
    edges: &[cabinetcraft_core::panel::Edge],
    height: f32,
) -> Option<ContourClick> {
    use egui::{Color32, Pos2, Stroke};
    let (resp, painter) = ui.allocate_painter(
        egui::vec2(ui.available_width(), height),
        egui::Sense::click(),
    );
    let (lo, hi) = cabinetcraft_core::contour::bounds(segs)?;
    let area = resp.rect.shrink(18.0);
    let k = (area.width() as f64 / (hi[0] - lo[0]).max(1.0))
        .min(area.height() as f64 / (hi[1] - lo[1]).max(1.0));
    let off = egui::vec2(
        (area.width() - ((hi[0] - lo[0]) * k) as f32) / 2.0,
        -(area.height() - ((hi[1] - lo[1]) * k) as f32) / 2.0,
    );
    let to = |p: [f64; 2]| {
        Pos2::new(
            area.left() + ((p[0] - lo[0]) * k) as f32,
            area.bottom() - ((p[1] - lo[1]) * k) as f32,
        ) + off
    };
    let from = |q: Pos2| {
        let q = q - off;
        [
            ((q.x - area.left()) as f64 / k + lo[0]).round(),
            ((area.bottom() - q.y) as f64 / k + lo[1]).round(),
        ]
    };
    painter.rect_filled(resp.rect, 4.0, Color32::from_gray(245));
    let mouse = ui
        .ctx()
        .pointer_hover_pos()
        .filter(|m| resp.rect.contains(*m));
    let polylines: Vec<Vec<Pos2>> = segs
        .iter()
        .map(|s| seg_points(s).into_iter().map(to).collect())
        .collect();
    let dist = |m: Pos2, pl: &[Pos2]| {
        pl.windows(2)
            .map(|w| {
                let (a, b) = (w[0], w[1]);
                let ab = b - a;
                let t = ((m - a).dot(ab) / ab.length_sq().max(1e-6)).clamp(0.0, 1.0);
                (a + ab * t - m).length()
            })
            .fold(f32::MAX, f32::min)
    };
    let hovered = mouse.and_then(|m| {
        (0..segs.len())
            .map(|i| (i, dist(m, &polylines[i])))
            .filter(|(_, d)| *d < 10.0)
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(i, _)| i)
    });
    for (i, pl) in polylines.iter().enumerate() {
        let edge = edges.iter().find(|e| e.segment == i && e.thickness > 0.0);
        let stroke = match (Some(i) == hovered, edge) {
            (true, _) => Stroke::new(4.0, Color32::from_rgb(230, 120, 0)),
            (false, Some(_)) => Stroke::new(4.0, Color32::from_rgb(40, 40, 40)),
            (false, None) => Stroke::new(1.0, Color32::from_gray(90)),
        };
        painter.add(egui::Shape::line(pl.clone(), stroke));
        // Middle of the polyline: for a line segment — between the ends.
        let mid = if pl.len() == 2 {
            pl[0] + (pl[1] - pl[0]) / 2.0
        } else {
            pl[pl.len() / 2]
        };
        let label = match edge {
            Some(e) => format!("{} · {}", i, e.thickness),
            None => i.to_string(),
        };
        painter.text(
            mid,
            egui::Align2::CENTER_CENTER,
            label,
            egui::FontId::proportional(11.0),
            Color32::from_rgb(20, 60, 160),
        );
    }
    // Vertices: ends of line segments and arcs.
    let vertices: Vec<[f64; 2]> = segs
        .iter()
        .filter(|s| !matches!(s, cabinetcraft_core::contour::Seg::Circle { .. }))
        .map(|s| cabinetcraft_core::contour::ends(s).0)
        .collect();
    let vertex = mouse.and_then(|m| {
        vertices
            .iter()
            .copied()
            .filter(|&v| (to(v) - m).length() < 9.0)
            .min_by(|a, b| (to(*a) - m).length().total_cmp(&(to(*b) - m).length()))
    });
    for &v in &vertices {
        let hot = Some(v) == vertex;
        painter.circle(
            to(v),
            if hot { 5.0 } else { 2.5 },
            if hot {
                Color32::from_rgb(230, 120, 0)
            } else {
                Color32::from_gray(90)
            },
            Stroke::NONE,
        );
    }
    if let Some(v) = vertex {
        resp.clone()
            .on_hover_text(crate::i18n::t(format!("Vertex ({}, {})", v[0], v[1])));
    } else if let Some(i) = hovered {
        let len = cabinetcraft_core::contour::length(&segs[i]);
        resp.clone()
            .on_hover_text(crate::i18n::t(format!("Edge {i}: {len:.1} mm")));
    }
    let point = mouse.map(from)?;
    resp.clicked().then_some(ContourClick {
        segment: hovered,
        vertex,
        point,
    })
}

#[cfg(test)]
mod tests {
    use super::{drawer_heights, panel_null_cmd, remove_drawer};
    use cabinetcraft_core::design::{self, Project, Session};
    use serde_json::json;

    #[test]
    fn null_panel_command_sends_a_boolean() {
        let (cmd, value) = panel_null_cmd(7, true);
        assert_eq!(cmd, "panel.set");
        assert_eq!(value, json!({ "id": 7, "null": true }));
        assert!(value["null"].is_boolean());
        let (_, off) = panel_null_cmd(7, false);
        assert_eq!(off["null"], json!(false));
        assert!(off["null"].is_boolean());
    }

    #[test]
    fn changing_the_drawer_count_rescales_the_heights() {
        assert_eq!(drawer_heights(&[0.0; 3], 5, false), vec![0.0; 5]);
        assert_eq!(drawer_heights(&[150.0, 150.0], 3, true), vec![100.0; 3]);
        assert_eq!(drawer_heights(&[], 2, true), vec![150.0; 2]);
    }

    #[test]
    fn removing_a_drawer_keeps_the_other_drawer_ids() {
        let mut s = Session::new(Project::new("Drawers"));
        s.execute(
            "material.add",
            &json!({ "name": "Chipboard 16", "thickness": 16 }),
        )
        .unwrap();
        let id = s
            .execute("cabinet.add", &json!({ "width": 800, "height": 2000, "depth": 600, "material": "Chipboard 16", "drawers": [140, 140, 140] }))
            .unwrap()["id"]
            .as_u64()
            .unwrap();
        let before = s.project.cabinets[0].drawer_ids.clone();
        assert_eq!(before.len(), 3);
        for (cmd, p) in remove_drawer(&s.project.cabinets[0], 1) {
            s.execute(cmd, &p).unwrap();
        }
        let keys: Vec<String> = design::build(&s.project)
            .unwrap()
            .into_iter()
            .map(|p| p.key)
            .filter(|k| k.contains(":drawer:"))
            .collect();
        assert!(
            keys.iter()
                .any(|k| k == &format!("{id}:drawer:{}:front", before[0])),
            "the bottom front keeps its key: {keys:?}"
        );
        assert!(
            keys.iter()
                .any(|k| k == &format!("{id}:drawer:{}:front", before[2])),
            "the top front keeps its key: {keys:?}"
        );
        assert!(
            !keys
                .iter()
                .any(|k| k == &format!("{id}:drawer:{}:front", before[1])),
            "the removed front is gone: {keys:?}"
        );
    }
}
