//! Smart dimension tool: click a free panel, then a reference part along one axis, and set the
//! distance in millimetres or as a percentage of the reference part size along that axis.

use cabinetcraft_core::design::Part;
use eframe::egui;
use serde_json::{Value, json};

use crate::App;

#[derive(Clone, Debug)]
pub(crate) struct Tool {
    /// 0 — X, 1 — Y, 2 — Z.
    pub axis: usize,
    /// Value is a percentage of the reference part size along the axis.
    pub percent: bool,
    /// Free panel being positioned.
    pub target: Option<String>,
    /// Part providing the reference edge/point.
    pub reference: Option<String>,
    pub target_high: bool,
    pub reference_high: bool,
    pub value: f64,
    pub error: Option<String>,
}

impl Default for Tool {
    fn default() -> Self {
        Self {
            axis: 1,
            percent: false,
            target: None,
            reference: None,
            target_high: false,
            reference_high: false,
            value: 0.0,
            error: None,
        }
    }
}

fn edge_at(part: &Part, axis: usize, high: bool) -> f64 {
    part.origin[axis] + if high { part.size[axis] } else { 0.0 }
}

fn part_by_key<'a>(parts: &'a [Part], key: Option<&str>) -> Option<&'a Part> {
    key.and_then(|k| parts.iter().find(|p| p.key == k))
}

fn part_label(part: &Part) -> String {
    format!("{} {}", part.panel.pos, part.panel.name)
        .trim()
        .to_string()
}

/// Current distance from the reference edge to the panel edge in the tool's unit.
fn current_value(parts: &[Part], tool: &Tool) -> Option<f64> {
    let target = part_by_key(parts, tool.target.as_deref())?;
    let reference = part_by_key(parts, tool.reference.as_deref())?;
    let axis = tool.axis.min(2);
    let target_edge = edge_at(target, axis, tool.target_high);
    let reference_edge = edge_at(reference, axis, tool.reference_high);
    if tool.percent {
        let span = reference.size[axis];
        if span.abs() < 1e-9 {
            return None;
        }
        let direction = if tool.reference_high { -1.0 } else { 1.0 };
        Some((target_edge - reference_edge) / (direction * span) * 100.0)
    } else {
        Some(target_edge - reference_edge)
    }
}

impl App {
    /// Turns the smart dimension tool on/off; the other tools step aside.
    pub(crate) fn toggle_dimension(&mut self) {
        let active = self.dimension.is_some();
        self.fill = None;
        self.modify = None;
        self.fastening = false;
        self.ruler = None;
        self.guiding = None;
        self.guide_drag = None;
        self.guide_place = None;
        self.drawing = None;
        self.dimension = (!active).then(Tool::default);
    }

    /// A click in a view while the smart dimension tool is active.
    pub(crate) fn dimension_pick(&mut self, part: usize, point: Option<[f64; 3]>) {
        let Some(mut tool) = self.dimension.take() else {
            return;
        };
        let picked = self
            .parts
            .as_ref()
            .ok()
            .and_then(|parts| parts.get(part))
            .cloned();
        let Some(picked) = picked else {
            self.dimension = Some(tool);
            return;
        };
        let axis = tool.axis.min(2);
        let high = point.is_some_and(|q| q[axis] > picked.origin[axis] + picked.size[axis] / 2.0);
        if tool.target.is_none() {
            if picked.id == 0 {
                tool.error = Some(crate::i18n::t(
                    "The panel to dimension must be a free panel or one added into an opening",
                ));
            } else {
                tool.target = Some(picked.key.clone());
                tool.target_high = high;
                tool.reference = None;
                tool.value = 0.0;
                tool.error = None;
                self.select(Some(part));
            }
        } else if tool.target.as_deref() == Some(picked.key.as_str()) {
            tool.error = Some(crate::i18n::t("Pick another part as the reference"));
        } else {
            tool.reference = Some(picked.key.clone());
            tool.reference_high = high;
            tool.error = None;
            if let Ok(parts) = &self.parts
                && let Some(value) = current_value(parts, &tool)
            {
                tool.value = value;
            }
        }
        self.dimension = Some(tool);
    }

    pub(crate) fn dimension_ui(&mut self, ui: &mut egui::Ui) {
        let Some(mut tool) = self.dimension.take() else {
            return;
        };
        if self.session.is_none() {
            self.dimension = Some(tool);
            return;
        }
        let mut cmds: Vec<(&'static str, Value)> = Vec::new();
        let mut sync = false;
        let mut apply = false;
        let mut remove_one = false;
        let mut clear_all = false;
        let mut reset = false;
        {
            let Ok(parts) = &self.parts else {
                self.dimension = Some(tool);
                return;
            };
            if tool
                .target
                .as_deref()
                .is_some_and(|k| !parts.iter().any(|p| p.key == k))
            {
                tool.target = None;
                tool.reference = None;
            }
            if tool
                .reference
                .as_deref()
                .is_some_and(|k| !parts.iter().any(|p| p.key == k))
            {
                tool.reference = None;
            }
            let target = part_by_key(parts, tool.target.as_deref());
            let reference = part_by_key(parts, tool.reference.as_deref());
            ui.strong(crate::i18n::t("Smart dimension"));
            ui.weak(crate::i18n::t(
                "Click a free panel, then its reference part; one axis at a time.",
            ));
            crate::editors::props(ui, "dim_tool", |ui| {
                crate::editors::caption(ui, "Axis");
                ui.horizontal(|ui| {
                    let before = tool.axis;
                    for (k, name) in ["X", "Y", "Z"].iter().enumerate() {
                        ui.selectable_value(&mut tool.axis, k, *name);
                    }
                    if tool.axis != before {
                        sync = true;
                    }
                });
                ui.end_row();
                crate::editors::caption(ui, "Unit");
                ui.horizontal(|ui| {
                    let before = tool.percent;
                    for (percent, name) in [(false, "mm"), (true, "%")] {
                        ui.selectable_value(&mut tool.percent, percent, name);
                    }
                    if tool.percent != before {
                        sync = true;
                    }
                });
                ui.end_row();
                crate::editors::caption(ui, "Distance");
                ui.horizontal(|ui| {
                    let percent = tool.percent;
                    let mut v = tool.value;
                    crate::expr::add(ui, &mut v, |d| {
                        if percent {
                            d.speed(0.5).range(-100.0..=200.0).suffix(" %")
                        } else {
                            d.speed(1.0)
                                .range(-5000.0..=5000.0)
                                .suffix(crate::i18n::t(" mm"))
                        }
                    });
                    if (v - tool.value).abs() > 1e-12 {
                        tool.value = v;
                    }
                });
                ui.end_row();
            });
            ui.separator();
            if let Some(p) = target {
                ui.label(format!(
                    "{}: {}",
                    crate::i18n::t("Panel to dimension"),
                    part_label(p)
                ));
                ui.horizontal(|ui| {
                    crate::editors::caption(ui, "Edge of the panel");
                    let before = tool.target_high;
                    for (high, key) in [(false, "low edge"), (true, "high edge")] {
                        ui.selectable_value(&mut tool.target_high, high, crate::i18n::t(key));
                    }
                    if tool.target_high != before {
                        sync = true;
                    }
                });
            } else {
                ui.weak(crate::i18n::t("Click a free panel"));
            }
            if let Some(p) = reference {
                ui.label(format!(
                    "{}: {}",
                    crate::i18n::t("Reference"),
                    part_label(p)
                ));
                ui.horizontal(|ui| {
                    crate::editors::caption(ui, "Edge of the reference part");
                    let before = tool.reference_high;
                    for (high, key) in [(false, "low edge"), (true, "high edge")] {
                        ui.selectable_value(&mut tool.reference_high, high, crate::i18n::t(key));
                    }
                    if tool.reference_high != before {
                        sync = true;
                    }
                });
            } else {
                ui.weak(crate::i18n::t("Click the reference part or point"));
            }
            if let Some(value) = current_value(parts, &tool) {
                ui.weak(format!(
                    "{}: {} {}",
                    crate::i18n::t("Current"),
                    crate::num(value),
                    if tool.percent { "%" } else { "mm" }
                ));
            }
            if sync && let Some(value) = current_value(parts, &tool) {
                tool.value = value;
            }
            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                if ui
                    .add_enabled(
                        target.is_some() && reference.is_some(),
                        egui::Button::new(crate::i18n::t("Apply dimension")),
                    )
                    .clicked()
                {
                    apply = true;
                }
                if ui
                    .add_enabled(
                        target.is_some(),
                        egui::Button::new(crate::i18n::t("Remove dimension")),
                    )
                    .clicked()
                {
                    remove_one = true;
                }
                if ui
                    .add_enabled(
                        target.is_some(),
                        egui::Button::new(crate::i18n::t("Remove all dimensions")),
                    )
                    .clicked()
                {
                    clear_all = true;
                }
                if ui.button(crate::i18n::t("Reset picks")).clicked() {
                    reset = true;
                }
            });
            if let Some(err) = &tool.error {
                ui.colored_label(egui::Color32::from_rgb(210, 80, 70), err);
            }
            let axis = tool.axis.min(2);
            let axis_name = ["x", "y", "z"][axis];
            if apply && let Some(p) = target {
                if p.id == 0 {
                    tool.error = Some(crate::i18n::t(
                        "The panel to dimension must be a free panel or one added into an opening",
                    ));
                } else if tool
                    .reference
                    .as_deref()
                    .is_none_or(|r| Some(r) == tool.target.as_deref())
                {
                    tool.error = Some(crate::i18n::t("Pick another part as the reference"));
                } else if !tool.value.is_finite() {
                    tool.error = Some(crate::i18n::t(
                        "The dimension value must be a finite number",
                    ));
                } else {
                    let mut payload = json!({
                        "panel": p.id,
                        "axis": axis_name,
                        "edge": if tool.target_high { "high" } else { "low" },
                        "reference": tool.reference.clone().unwrap_or_default(),
                        "reference_edge": if tool.reference_high { "high" } else { "low" },
                    });
                    if tool.percent {
                        payload["percent"] = json!(tool.value);
                    } else {
                        payload["offset"] = json!(tool.value);
                    }
                    cmds.push(("panel.dimension", payload));
                    tool.reference = None;
                    tool.error = None;
                }
            }
            if remove_one
                && let Some(p) = target
                && p.id != 0
            {
                cmds.push((
                    "panel.dimension.remove",
                    json!({
                        "panel": p.id,
                        "axis": axis_name,
                        "edge": if tool.target_high { "high" } else { "low" },
                    }),
                ));
            }
            if clear_all
                && let Some(p) = target
                && p.id != 0
            {
                cmds.push(("panel.anchor.clear", json!({ "panel": p.id })));
            }
            if reset {
                tool.target = None;
                tool.reference = None;
                tool.error = None;
            }
        }
        for (cmd, payload) in cmds {
            if self.exec_ret(cmd, payload).is_none() {
                tool.error = Some(
                    self.error
                        .clone()
                        .unwrap_or_else(|| crate::i18n::t("Could not apply the dimension")),
                );
            }
        }
        self.dimension = Some(tool);
    }

    /// Dimension lines drawn in the views: every panel anchor plus the smart dimension preview.
    pub(crate) fn dimension_overlays(&self) -> Vec<([f64; 3], [f64; 3], String)> {
        let Some(session) = &self.session else {
            return Vec::new();
        };
        let Ok(parts) = &self.parts else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for anchor in session.project.panel_anchors.iter().filter(|a| a.dimension) {
            if anchor.axis > 2 {
                continue;
            }
            let Some(target) = parts.iter().find(|p| p.id == anchor.panel && p.id != 0) else {
                continue;
            };
            let Some(reference) = parts.iter().find(|p| p.key == anchor.reference) else {
                continue;
            };
            let axis = anchor.axis;
            let target_edge = edge_at(target, axis, anchor.edge);
            let reference_edge = edge_at(reference, axis, anchor.reference_edge);
            let center = std::array::from_fn(|k| target.origin[k] + target.size[k] / 2.0);
            let mut a = center;
            a[axis] = reference_edge;
            let mut b = center;
            b[axis] = target_edge;
            let label = match anchor.percent {
                Some(pct) => {
                    let distance = if anchor.reference_edge {
                        reference_edge - target_edge
                    } else {
                        target_edge - reference_edge
                    };
                    format!("{} % = {} mm", crate::num(pct), crate::num(distance))
                }
                None => format!("{} mm", crate::num(target_edge - reference_edge)),
            };
            out.push((a, b, label));
        }
        if let Some(tool) = &self.dimension
            && let (Some(target), Some(reference)) = (
                part_by_key(parts, tool.target.as_deref()),
                part_by_key(parts, tool.reference.as_deref()),
            )
            && tool.value.is_finite()
        {
            let axis = tool.axis.min(2);
            let reference_edge = edge_at(reference, axis, tool.reference_high);
            let target_edge = if tool.percent {
                let direction = if tool.reference_high { -1.0 } else { 1.0 };
                reference_edge + direction * tool.value / 100.0 * reference.size[axis]
            } else {
                reference_edge + tool.value
            };
            let center = std::array::from_fn(|k| target.origin[k] + target.size[k] / 2.0);
            let mut a = center;
            a[axis] = reference_edge;
            let mut b = center;
            b[axis] = target_edge;
            let label = if tool.percent {
                format!("{} %", crate::num(tool.value))
            } else {
                format!("{} mm", crate::num(tool.value))
            };
            out.push((a, b, label));
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cabinetcraft_core::design::{Project, Session, build};
    use serde_json::json;

    #[test]
    fn current_value_measures_mm_and_percent_from_reference_edges() {
        let mut s = Session::new(Project::new("Dimension tool"));
        s.execute("material.add", &json!({"name": "Board", "thickness": 18.0}))
            .unwrap();
        let cid = s
            .execute(
                "cabinet.add",
                &json!({"width": 600.0, "height": 800.0, "depth": 560.0, "material": "Board", "position": [0.0, 0.0, 560.0]}),
            )
            .unwrap()["id"]
            .as_u64()
            .unwrap();
        let panel = s
            .execute(
                "panel.add",
                &json!({"material": "Board", "plane": "horizontal", "size": [300.0, 400.0], "position": [50.0, 300.0, 100.0]}),
            )
            .unwrap()["id"]
            .as_u64()
            .unwrap();
        let parts = build(&s.project).unwrap();
        let reference = format!("{cid}:left-side");
        let target = format!("tree:{panel}");
        let mut tool = Tool {
            target: Some(target.clone()),
            reference: Some(reference.clone()),
            axis: 1,
            ..Default::default()
        };
        let target_part = parts.iter().find(|p| p.key == target).unwrap();
        let reference_part = parts.iter().find(|p| p.key == reference).unwrap();
        let mm = current_value(&parts, &tool).unwrap();
        assert!((mm - (target_part.origin[1] - reference_part.origin[1])).abs() < 1e-9);

        tool.percent = true;
        let pct = current_value(&parts, &tool).unwrap();
        let expected =
            (target_part.origin[1] - reference_part.origin[1]) / reference_part.size[1] * 100.0;
        assert!((pct - expected).abs() < 1e-9);

        tool.reference_high = true;
        let pct = current_value(&parts, &tool).unwrap();
        let expected = (reference_part.origin[1] + reference_part.size[1] - target_part.origin[1])
            / reference_part.size[1]
            * 100.0;
        assert!((pct - expected).abs() < 1e-9);
    }
}
