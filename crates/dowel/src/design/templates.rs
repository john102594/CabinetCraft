//! Furniture templates: parameter presets for the new-document wizard.
//!
//! A preset carries the fields the wizard asks for and turns them into the parameters of
//! `cabinet.add`, `corner.add` or `countertop.add`. It is a starting point only: the wizard fills its
//! fields and the user keeps editing them, so a preset never introduces a second kind of model.

use serde::Serialize;
use serde_json::{Value, json};

use super::{Anchor, Cleat, MountKind};

/// Part a preset creates.
#[derive(Serialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum PartKind {
    /// A carcass with drawers and no doors.
    Basic,
    /// A carcass with hinged or sliding fronts.
    WithDoors,
    /// An L-shaped corner unit.
    Corner,
    /// A countertop.
    Countertop,
}

/// Fronts a preset asks for; the wizard has the same three choices.
#[derive(Serialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum DoorType {
    None,
    Hinged,
    Sliding,
}

impl DoorType {
    /// The name `cabinet.add` takes.
    pub fn as_str(self) -> &'static str {
        match self {
            DoorType::None => "none",
            DoorType::Hinged => "hinged",
            DoorType::Sliding => "sliding",
        }
    }
}

/// A furniture preset: the wizard fields and the mount a new part starts with.
#[derive(Serialize, Clone, Copy, Debug, PartialEq)]
pub struct Template {
    /// Stable key of the preset.
    pub id: &'static str,
    /// English name; the interface translates it.
    pub name: &'static str,
    /// Part the preset creates.
    pub part_kind: PartKind,
    /// Width of a cabinet or countertop, first wing of a corner unit, mm.
    pub width: f64,
    /// Second wing of a corner unit, mm.
    pub corner_width_z: f64,
    pub height: f64,
    pub depth: f64,
    /// Plinth height; 0 for a wall cabinet.
    pub plinth: f64,
    pub door_type: DoorType,
    /// Sliding leaves, 2 or 3.
    pub door_leaves: u32,
    /// Hinged doors across the width.
    pub doors: u32,
    /// Drawer fronts, bottom up; the wizard asks for a count.
    pub drawers: u32,
    pub mount: MountKind,
}

/// The eight presets, in the order the wizard shows them.
pub fn all() -> Vec<Template> {
    vec![
        Template {
            id: "high_cabinet",
            name: "High cabinet",
            part_kind: PartKind::WithDoors,
            width: 600.0,
            corner_width_z: 600.0,
            height: 720.0,
            depth: 320.0,
            plinth: 0.0,
            door_type: DoorType::Hinged,
            door_leaves: 2,
            doors: 2,
            drawers: 0,
            mount: MountKind::HangingRail,
        },
        Template {
            id: "base_drawers",
            name: "Base with drawers",
            part_kind: PartKind::Basic,
            width: 600.0,
            corner_width_z: 600.0,
            height: 820.0,
            depth: 560.0,
            plinth: 100.0,
            door_type: DoorType::None,
            door_leaves: 2,
            doors: 0,
            drawers: 3,
            mount: MountKind::Standing,
        },
        Template {
            id: "base_doors",
            name: "Base with doors",
            part_kind: PartKind::WithDoors,
            width: 600.0,
            corner_width_z: 600.0,
            height: 820.0,
            depth: 560.0,
            plinth: 100.0,
            door_type: DoorType::Hinged,
            door_leaves: 2,
            doors: 2,
            drawers: 0,
            mount: MountKind::Standing,
        },
        Template {
            id: "sink_unit",
            name: "Sink unit",
            part_kind: PartKind::WithDoors,
            width: 800.0,
            corner_width_z: 800.0,
            height: 820.0,
            depth: 560.0,
            plinth: 100.0,
            door_type: DoorType::Hinged,
            door_leaves: 2,
            doors: 2,
            drawers: 0,
            mount: MountKind::Standing,
        },
        Template {
            id: "oven_tower",
            name: "Oven tower",
            part_kind: PartKind::WithDoors,
            width: 600.0,
            corner_width_z: 600.0,
            height: 2110.0,
            depth: 560.0,
            plinth: 100.0,
            door_type: DoorType::Hinged,
            door_leaves: 2,
            doors: 2,
            drawers: 0,
            mount: MountKind::Anchored,
        },
        Template {
            id: "island",
            name: "Island",
            part_kind: PartKind::WithDoors,
            width: 1200.0,
            corner_width_z: 1200.0,
            height: 820.0,
            depth: 700.0,
            plinth: 100.0,
            door_type: DoorType::Hinged,
            door_leaves: 2,
            doors: 2,
            drawers: 0,
            mount: MountKind::Island,
        },
        Template {
            id: "pantry",
            name: "Pantry",
            part_kind: PartKind::WithDoors,
            width: 1200.0,
            corner_width_z: 1200.0,
            height: 2400.0,
            depth: 600.0,
            plinth: 100.0,
            door_type: DoorType::Hinged,
            door_leaves: 2,
            doors: 2,
            drawers: 0,
            mount: MountKind::Standing,
        },
        Template {
            id: "sliding_wardrobe",
            name: "Sliding wardrobe",
            part_kind: PartKind::WithDoors,
            width: 1800.0,
            corner_width_z: 1800.0,
            height: 2400.0,
            depth: 600.0,
            plinth: 0.0,
            door_type: DoorType::Sliding,
            door_leaves: 2,
            doors: 0,
            drawers: 0,
            mount: MountKind::BuiltIn,
        },
    ]
}

/// Mount fields a new cabinet needs, with the hardware its type assumes, so the mount validates at once.
pub fn mount_fields(kind: MountKind) -> Value {
    match kind {
        MountKind::Anchored => json!({
            "mount": kind.as_str(),
            "anchor": Anchor::default(),
            "rail": null,
            "cleat": null,
        }),
        MountKind::FrenchCleat => json!({
            "mount": kind.as_str(),
            "cleat": Cleat::french(),
            "anchor": null,
            "rail": null,
        }),
        MountKind::HangingRail => json!({
            "mount": kind.as_str(),
            "rail": Cleat::rail(),
            "anchor": null,
            "cleat": null,
        }),
        _ => json!({
            "mount": kind.as_str(),
            "anchor": null,
            "rail": null,
            "cleat": null,
        }),
    }
}

impl Template {
    /// The add command the preset creates: `cabinet.add`, `corner.add` or `countertop.add`.
    pub fn command(&self) -> &'static str {
        match self.part_kind {
            PartKind::Basic | PartKind::WithDoors => "cabinet.add",
            PartKind::Corner => "corner.add",
            PartKind::Countertop => "countertop.add",
        }
    }

    /// The command and parameters that create the preset with a board material (the wizard asks for it
    /// separately and the preset never names a material).
    pub fn add_command(&self, material: &str) -> (&'static str, Value) {
        match self.part_kind {
            PartKind::Corner => (
                "corner.add",
                json!({
                    "width_x": self.width,
                    "width_z": self.corner_width_z,
                    "height": self.height,
                    "depth": self.depth,
                    "material": material,
                    "plinth": self.plinth,
                    "doors": self.door_type != DoorType::None && self.doors > 0,
                }),
            ),
            PartKind::Countertop => (
                "countertop.add",
                json!({
                    "length": self.width,
                    "depth": self.depth,
                    "material": material,
                }),
            ),
            PartKind::Basic | PartKind::WithDoors => {
                // A basic cabinet is an open carcass, whatever fronts the preset names.
                let door_type = if self.part_kind == PartKind::Basic {
                    DoorType::None
                } else {
                    self.door_type
                };
                let mut v = json!({
                    "width": self.width,
                    "height": self.height,
                    "depth": self.depth,
                    "material": material,
                    "plinth": self.plinth,
                    "door_type": door_type.as_str(),
                    "leaves": self.door_leaves,
                    "doors": if door_type == DoorType::Hinged { self.doors } else { 0 },
                });
                if self.drawers > 0 {
                    // Auto fronts share the free height; the wizard asks for a count, not heights.
                    v["drawers"] = json!(vec![0.0; self.drawers as usize]);
                }
                merge(&mut v, mount_fields(self.mount));
                ("cabinet.add", v)
            }
        }
    }
}

/// A preset by its stable id (`template.list`).
pub fn by_id(id: &str) -> Option<Template> {
    all().into_iter().find(|t| t.id == id)
}

/// `template.list`: every preset as wizard fields plus the add command it turns into.
pub fn list() -> Value {
    let templates: Vec<Value> = all()
        .into_iter()
        .map(|t| {
            let mut v = serde_json::to_value(t).unwrap_or(Value::Null);
            if let Some(o) = v.as_object_mut() {
                o.insert("command".into(), json!(t.command()));
            }
            v
        })
        .collect();
    json!({ "templates": templates })
}

/// Overlays the fields of `extra` onto `base`.
fn merge(base: &mut Value, extra: Value) {
    if let (Some(base), Some(extra)) = (base.as_object_mut(), extra.as_object()) {
        for (key, value) in extra {
            base.insert(key.clone(), value.clone());
        }
    }
}
