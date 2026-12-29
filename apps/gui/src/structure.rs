//! "Model structure": the tree as nested in the project (blocks inside blocks), cabinets grouped by part
//! role; an eye on every row and group — hide/show in 3D and in the front view; grouping the selection.

use std::collections::HashSet;

use cabinetcraft_core::design::{Kind, Object, Part, Project};
use eframe::egui;
use serde_json::json;

use crate::icons::{self, Icon};
use crate::{App, MenuAct, Sel};

/// Object selected by a group row: cabinets, corners and countertops carry `object`; a project block
/// carries `block` and shows its block dimensions editor.
fn group_selection_object(block: Option<u32>, object: Option<u32>) -> Option<u32> {
    object.or(block)
}

enum Row {
    Part(usize),
    Furniture(u32, String, bool),
    /// Group: title, key for the expanded state, block number (if it's a project block),
    /// cabinet/corner/countertop number (for its properties) and contents.
    Group {
        title: String,
        key: String,
        block: Option<u32>,
        object: Option<u32>,
        rows: Vec<Row>,
    },
}

impl Row {
    /// Parts inside (for the group's eye and selection).
    fn parts(&self, out: &mut Vec<usize>) {
        match self {
            Row::Part(i) => out.push(*i),
            Row::Furniture(..) => {}
            Row::Group { rows, .. } => rows.iter().for_each(|r| r.parts(out)),
        }
    }
}

/// What was done in the tree this frame.
#[derive(Default)]
struct Acts {
    select: Option<Vec<usize>>,
    /// Object number when the click hit a cabinet, corner unit or countertop row.
    object: Option<u32>,
    add: bool,
    menu_hit: Option<usize>,
    menu: Option<MenuAct>,
    toggle: Option<Vec<usize>>,
    furniture: Option<u32>,
    ungroup: Option<u32>,
    rename: Option<(u32, String)>,
    /// An object dragged onto a block (none — to the top level).
    reparent: Option<(u32, Option<u32>)>,
}

/// What is being dragged in the tree: the number of a panel, block or hardware.
struct Dragged(u32);

/// A tree row's name: selectable, and draggable to another group when it is a project object (`id`, not 0).
fn row_label(ui: &mut egui::Ui, selected: bool, text: String, id: u32) -> egui::Response {
    let sense = if id != 0 {
        egui::Sense::click_and_drag()
    } else {
        egui::Sense::click()
    };
    let r = ui.add(egui::Button::selectable(selected, text).sense(sense));
    if id != 0 {
        r.dnd_set_drag_payload(Dragged(id));
    }
    r
}

fn kind_title(k: Kind) -> &'static str {
    match k {
        Kind::Body => "Frame",
        Kind::Back => "Back panels",
        Kind::Door => "Doors",
        Kind::Drawer => "Drawers",
        Kind::Sliding => "Sliding doors",
    }
}

/// Parts owned by a template (cabinet, corner module, countertop) by role — the generated parts
/// grouped by kind, followed by the project objects drawn into the template (blocks and free
/// panels), so a drawer added into a cabinet keeps all of its pieces in its own block group.
fn template_rows(parts: &[Part], objects: &[Object], owner: u32) -> Vec<Row> {
    let mine: Vec<usize> = (0..parts.len())
        .filter(|&i| parts[i].owner == owner && !parts[i].key.starts_with("tree:"))
        .collect();
    let kinds: Vec<Kind> = [
        Kind::Body,
        Kind::Back,
        Kind::Door,
        Kind::Drawer,
        Kind::Sliding,
    ]
    .into_iter()
    .filter(|k| mine.iter().any(|&i| parts[i].kind == *k))
    .collect();
    let mut rows: Vec<Row> = if kinds.len() <= 1 {
        mine.into_iter().map(Row::Part).collect()
    } else {
        kinds
            .into_iter()
            .map(|k| Row::Group {
                title: kind_title(k).into(),
                key: format!("t{owner}{k:?}"),
                block: None,
                object: None,
                rows: mine
                    .iter()
                    .filter(|&&i| parts[i].kind == k)
                    .map(|&i| Row::Part(i))
                    .collect(),
            })
            .collect()
    };
    rows.extend(object_rows(parts, objects));
    rows
}

/// Project object tree (blocks as nested groups).
fn object_rows(parts: &[Part], objects: &[Object]) -> Vec<Row> {
    objects
        .iter()
        .map(|o| match o {
            Object::Block(b) => Row::Group {
                title: format!("Block: {}", b.name),
                key: format!("b{}", b.id),
                block: Some(b.id),
                object: None,
                rows: object_rows(parts, &b.children),
            },
            Object::Panel(p) => {
                let mine: Vec<Row> = (0..parts.len())
                    .filter(|&i| parts[i].id == p.id)
                    .map(Row::Part)
                    .collect();
                if mine.len() == 1 {
                    mine.into_iter().next().unwrap_or(Row::Group {
                        title: String::new(),
                        key: String::new(),
                        block: None,
                        object: None,
                        rows: Vec::new(),
                    })
                } else {
                    Row::Group {
                        title: format!("Panel: {}", p.name),
                        key: format!("p{}", p.id),
                        block: None,
                        object: None,
                        rows: mine,
                    }
                }
            }
            Object::Furniture(f) => Row::Furniture(
                f.id,
                f.name.clone(),
                matches!(
                    std::path::Path::new(&f.source)
                        .extension()
                        .and_then(|e| e.to_str())
                        .map(str::to_ascii_lowercase)
                        .as_deref(),
                    Some("glb" | "gltf" | "obj")
                ),
            ),
        })
        .collect()
}

fn tree(parts: &[Part], project: Option<&Project>) -> Vec<Row> {
    let Some(pr) = project else {
        // A Bazis model without its own project: one group per top-level object.
        let mut owners: Vec<u32> = Vec::new();
        for p in parts {
            if !owners.contains(&p.owner) {
                owners.push(p.owner);
            }
        }
        return owners
            .into_iter()
            .map(|o| Row::Group {
                title: "Bazis model".into(),
                key: format!("o{o}"),
                block: None,
                object: None,
                rows: (0..parts.len())
                    .filter(|&i| parts[i].owner == o)
                    .map(Row::Part)
                    .collect(),
            })
            .collect();
    };
    let mut rows = Vec::new();
    for c in &pr.cabinets {
        rows.push(Row::Group {
            title: format!("Cabinet: {}", c.name),
            key: format!("c{}", c.id),
            block: None,
            object: Some(c.id),
            rows: template_rows(parts, &c.parts, c.id),
        });
    }
    for c in &pr.corners {
        rows.push(Row::Group {
            title: format!("Corner unit: {}", c.name),
            key: format!("c{}", c.id),
            block: None,
            object: Some(c.id),
            rows: template_rows(parts, &[], c.id),
        });
    }
    for c in &pr.countertops {
        rows.push(Row::Group {
            title: format!("Countertop: {}", c.name),
            key: format!("c{}", c.id),
            block: None,
            object: Some(c.id),
            rows: template_rows(parts, &[], c.id),
        });
    }
    rows.extend(object_rows(parts, &pr.objects));
    rows
}

impl App {
    fn eye(&self, ui: &mut egui::Ui, idx: &[usize], acts: &mut Acts) {
        let parts = self.parts.as_ref().map(Vec::as_slice).unwrap_or_default();
        let hidden = !idx.is_empty()
            && idx
                .iter()
                .all(|&i| self.hidden.contains(&Sel::of(parts, i)));
        let tip = if hidden {
            "Show"
        } else {
            "Hide in 3D and the front view (stays in parts and cutting)"
        };
        if icons::button(
            ui,
            if hidden { Icon::EyeOff } else { Icon::Eye },
            18.0,
            tip,
            false,
        )
        .clicked()
        {
            acts.toggle = Some(idx.to_vec());
        }
    }

    fn rows(&self, ui: &mut egui::Ui, rows: &[Row], acts: &mut Acts) {
        let parts = self.parts.as_ref().map(Vec::as_slice).unwrap_or_default();
        let all = self.selected_all();
        for row in rows {
            match row {
                Row::Part(i) => {
                    let p = &parts[*i].panel;
                    ui.horizontal(|ui| {
                        self.eye(ui, &[*i], acts);
                        let r = row_label(
                            ui,
                            all.contains(i),
                            format!("{} {}", p.pos, p.name).trim().to_string(),
                            parts[*i].id,
                        );
                        if r.clicked() {
                            acts.select = Some(vec![*i]);
                            acts.object = None;
                            acts.add = ui.input(|i| i.modifiers.command);
                        }
                        if r.secondary_clicked() {
                            acts.menu_hit = Some(*i);
                        }
                        r.context_menu(|ui| acts.menu = self.menu_items(ui).or(acts.menu));
                    });
                }
                Row::Furniture(id, name, component) => {
                    ui.horizontal(|ui| {
                        ui.add_space(22.0);
                        let title = if *component {
                            crate::i18n::t(format!("Component: {}", name))
                        } else {
                            crate::i18n::t(format!("Hardware: {name}"))
                        };
                        if row_label(ui, self.furniture_sel == Some(*id), title, *id).clicked() {
                            acts.furniture = Some(*id);
                        }
                    });
                }
                Row::Group {
                    title,
                    key,
                    block,
                    object,
                    rows,
                } => {
                    let mut idx = Vec::new();
                    row.parts(&mut idx);
                    let id = ui.make_persistent_id(("structure", key));
                    let open_sel = idx.iter().any(|i| all.contains(i));
                    let mut state =
                        egui::collapsing_header::CollapsingState::load_with_default_open(
                            ui.ctx(),
                            id,
                            false,
                        );
                    if open_sel && all.len() == 1 {
                        state.set_open(true);
                    }
                    state
                        .show_header(ui, |ui| {
                            self.eye(ui, &idx, acts);
                            let chosen = !idx.is_empty() && idx.iter().all(|i| all.contains(i));
                            let r = row_label(
                                ui,
                                chosen,
                                crate::i18n::t(format!("{title} ({})", idx.len())),
                                block.unwrap_or(0),
                            );
                            // A project block takes what is dropped on its name.
                            if let Some(b) = block {
                                if r.dnd_hover_payload::<Dragged>().is_some_and(|d| d.0 != *b) {
                                    ui.painter().rect_stroke(
                                        r.rect,
                                        2.0,
                                        egui::Stroke::new(1.5, crate::viewport::GUIDE),
                                        egui::StrokeKind::Outside,
                                    );
                                }
                                if let Some(d) =
                                    r.dnd_release_payload::<Dragged>().filter(|d| d.0 != *b)
                                {
                                    acts.reparent = Some((d.0, Some(*b)));
                                }
                            }
                            if r.clicked() {
                                acts.select = Some(idx.clone());
                                acts.object = group_selection_object(*block, *object);
                                acts.add = ui.input(|i| i.modifiers.command);
                            }
                            if let Some(b) = block {
                                r.context_menu(|ui| {
                                    let name = title.strip_prefix("Block: ").unwrap_or(title);
                                    ui.label(crate::i18n::t("Group name"));
                                    if let Some(n) =
                                        crate::editors::text_field(ui, ("block_name", *b), name)
                                    {
                                        acts.rename = Some((*b, n));
                                    }
                                    if ui.button(crate::i18n::t("Ungroup")).clicked() {
                                        acts.ungroup = Some(*b);
                                        ui.close();
                                    }
                                });
                            }
                        })
                        .body(|ui| self.rows(ui, rows, acts));
                }
            }
        }
    }

    pub(crate) fn structure_panel(&mut self, ui: &mut egui::Ui) {
        let Ok(parts) = &self.parts else { return };
        let project = self.session.as_ref().map(|s| &s.project);
        let rows = tree(parts, project);
        let editable = self.session.is_some();
        let selected_block = self.selected_block();
        let mut acts = Acts::default();
        ui.horizontal_wrapped(|ui| {
            if ui
                .add_enabled(
                    editable && !self.targets().is_empty(),
                    egui::Button::new(crate::i18n::t("Group")),
                )
                .on_hover_text(crate::i18n::t(
                    "Group the selection into a block: it moves and copies together",
                ))
                .clicked()
            {
                acts.menu = Some(MenuAct::Block);
            }
            if ui
                .add_enabled(
                    editable && selected_block.is_some(),
                    egui::Button::new(crate::i18n::t("Ungroup")),
                )
                .on_hover_text(crate::i18n::t(
                    "Select a group (click its name) — its contents move one level up",
                ))
                .clicked()
            {
                acts.ungroup = selected_block;
            }
            if ui
                .add_enabled(
                    !self.hidden.is_empty(),
                    egui::Button::new(crate::i18n::t("Show hidden")),
                )
                .clicked()
            {
                acts.toggle = Some(Vec::new());
            }
        });
        ui.separator();
        self.rows(ui, &rows, &mut acts);
        // While something is dragged: a place to drop it at the top level, out of every block.
        if editable && egui::DragAndDrop::has_payload_of_type::<Dragged>(ui.ctx()) {
            let (_, r) =
                ui.dnd_drop_zone::<Dragged, ()>(egui::Frame::new().inner_margin(6), |ui| {
                    ui.weak(crate::i18n::t(
                        "Drop here — out of the block, to the top level",
                    ));
                });
            if let Some(d) = r {
                acts.reparent = Some((d.0, None));
            }
        }
        self.apply_structure(acts);
    }

    /// Selected block group: the selected parts are exactly the contents of one block.
    fn selected_block(&self) -> Option<u32> {
        let pr = &self.session.as_ref()?.project;
        let parts = self.parts.as_ref().ok()?;
        let mut sel: Vec<usize> = self.selected_all();
        sel.sort_unstable();
        fn find(parts: &[Part], objects: &[Object], sel: &[usize]) -> Option<u32> {
            for o in objects {
                if let Object::Block(b) = o {
                    let mut idx = Vec::new();
                    Row::Group {
                        title: String::new(),
                        key: String::new(),
                        block: None,
                        object: None,
                        rows: object_rows(parts, &b.children),
                    }
                    .parts(&mut idx);
                    idx.sort_unstable();
                    if !idx.is_empty() && idx == sel {
                        return Some(b.id);
                    }
                    if let Some(id) = find(parts, &b.children, sel) {
                        return Some(id);
                    }
                }
            }
            None
        }
        if let Some(id) = find(parts, &pr.objects, &sel) {
            return Some(id);
        }
        for c in &pr.cabinets {
            if let Some(id) = find(parts, &c.parts, &sel) {
                return Some(id);
            }
        }
        None
    }

    fn apply_structure(&mut self, a: Acts) {
        if let Some(idx) = a.select {
            let Ok(parts) = &self.parts else { return };
            let sels: Vec<Sel> = idx.iter().map(|&i| Sel::of(parts, i)).collect();
            if a.add {
                for s in sels {
                    if let Some(k) = self.selection.iter().position(|x| *x == s) {
                        self.selection.remove(k);
                    } else {
                        self.selection.push(s);
                    }
                }
                self.object_sel = None;
            } else {
                self.selection = sels;
                self.object_sel = a.object;
            }
            self.furniture_sel = None;
        }
        if a.menu_hit.is_some() {
            self.menu_point = None;
            self.menu_pick(a.menu_hit);
            self.furniture_sel = None;
        }
        if let Some(m) = a.menu {
            self.menu_apply(m);
        }
        if let Some(id) = a.furniture {
            self.furniture_sel = Some(id);
            self.selection.clear();
            self.object_sel = None;
        }
        if let Some(idx) = a.toggle {
            let Ok(parts) = &self.parts else { return };
            if idx.is_empty() {
                self.hidden.clear();
            } else {
                let sels: Vec<Sel> = idx.iter().map(|&i| Sel::of(parts, i)).collect();
                let all_hidden = sels.iter().all(|s| self.hidden.contains(s));
                for s in sels {
                    if all_hidden {
                        self.hidden.remove(&s);
                    } else {
                        self.hidden.insert(s);
                    }
                }
            }
            self.revision += 1;
        }
        if let Some(id) = a.ungroup {
            self.exec("block.explode", json!({ "id": id }));
            self.selection.clear();
        }
        if let Some((id, to)) = a.reparent {
            self.exec("object.reparent", json!({ "ids": [id], "block": to }));
        }
        if let Some((id, name)) = a.rename {
            self.exec("block.set", json!({ "id": id, "name": name }));
        }
    }

    /// Parts hidden by the eye: their indices in the current list.
    pub(crate) fn hidden_parts(&self) -> HashSet<usize> {
        let Ok(parts) = &self.parts else {
            return HashSet::new();
        };
        self.hidden.iter().filter_map(|s| s.find(parts)).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cabinetcraft_core::design::{Session, build};
    use serde_json::json;

    fn cabinet_session() -> Session {
        let mut s = Session::new(Project::new("Structure"));
        s.execute(
            "material.add",
            &json!({"name": "Board 16", "thickness": 16}),
        )
        .unwrap();
        s.execute(
            "cabinet.add",
            &json!({"width": 600, "height": 720, "depth": 560, "material": "Board 16", "plinth": 0}),
        )
        .unwrap();
        s
    }

    fn collect(rows: &[Row], parts: &[Part], out: &mut Vec<String>) {
        for row in rows {
            match row {
                Row::Part(i) => out.push(parts[*i].panel.name.clone()),
                Row::Furniture(id, _, _) => out.push(format!("furniture {id}")),
                Row::Group { title, rows, .. } => {
                    out.push(title.clone());
                    collect(rows, parts, out);
                }
            }
        }
    }

    fn tree_names(s: &Session) -> Vec<String> {
        let parts = build(&s.project).unwrap();
        let rows = tree(&parts, Some(&s.project));
        let mut out = Vec::new();
        collect(&rows, &parts, &mut out);
        out
    }

    /// The cabinet group row carries the cabinet number so the properties panel edits the cabinet itself.
    #[test]
    fn cabinet_group_row_selects_the_cabinet_object() {
        let s = cabinet_session();
        let id = s.project.cabinets[0].id;
        let parts = build(&s.project).unwrap();
        let rows = tree(&parts, Some(&s.project));
        assert!(rows.iter().any(|row| matches!(
            row,
            Row::Group { title, object, .. } if title.starts_with("Cabinet:") && *object == Some(id)
        )));
    }

    #[test]
    fn clicking_a_cabinet_group_selects_the_cabinet_object() {
        let mut app = App::default();
        app.exec("material.add", json!({"name": "Board 16", "thickness": 16}));
        app.exec(
            "cabinet.add",
            json!({"width": 600, "height": 720, "depth": 560, "material": "Board 16", "plinth": 0}),
        );
        let id = app.session.as_ref().unwrap().project.cabinets[0].id;
        let rows = {
            let parts = app.parts.as_ref().unwrap();
            let project = &app.session.as_ref().unwrap().project;
            tree(parts, Some(project))
        };
        let mut idx = Vec::new();
        rows[0].parts(&mut idx);
        app.apply_structure(Acts {
            select: Some(idx),
            object: Some(id),
            ..Default::default()
        });
        assert_eq!(app.object_sel, Some(id));
        assert!(app.furniture_sel.is_none());
        // Clicking a single part clears the cabinet object selection.
        app.apply_structure(Acts {
            select: Some(vec![0]),
            object: None,
            ..Default::default()
        });
        assert_eq!(app.object_sel, None);
    }

    /// Drawers added into a cabinet keep their block as a group: the front and box pieces stay
    /// together instead of being split between the frame and drawer kind groups.
    #[test]
    fn drawer_pieces_added_into_a_cabinet_stay_in_the_drawer_block_group() {
        let mut s = cabinet_session();
        let id = s.project.cabinets[0].id;
        s.execute(
            "drawers.add",
            &json!({"at": [300, 300], "material": "Board 16", "heights": [200], "cabinet": id}),
        )
        .unwrap();
        let parts = build(&s.project).unwrap();
        let rows = tree(&parts, Some(&s.project));
        let cabinet = rows
            .iter()
            .find(|row| matches!(row, Row::Group { object: Some(o), title, .. } if *o == id && title.starts_with("Cabinet:")))
            .expect("the cabinet group");
        let Row::Group { rows: children, .. } = cabinet else {
            unreachable!()
        };
        let names = |row: &Row| {
            let mut idx = Vec::new();
            row.parts(&mut idx);
            idx.into_iter()
                .map(|i| parts[i].panel.name.clone())
                .collect::<Vec<_>>()
        };
        let drawer = children
            .iter()
            .find(|row| matches!(row, Row::Group { title, .. } if title.starts_with("Block: Drawers")))
            .unwrap_or_else(|| panic!("no drawer block group: {:?}", children.iter().map(|r| match r { Row::Group { title, .. } => title.clone(), Row::Part(i) => parts[*i].panel.name.clone(), Row::Furniture(..) => "furniture".into() }).collect::<Vec<_>>()));
        let inside = names(drawer);
        for piece in ["Drawer front", "Drawer side", "Drawer bottom"] {
            assert!(
                inside.iter().any(|n| n == piece),
                "{piece} is inside the drawer block: {inside:?}"
            );
        }
        for row in children {
            if let Row::Group { title, .. } = row
                && title.starts_with("Frame")
            {
                let frame = names(row);
                assert!(
                    !frame
                        .iter()
                        .any(|n| n == "Drawer side" || n == "Drawer front"),
                    "drawer pieces are not in the frame group: {frame:?}"
                );
            }
        }
    }

    /// Panels and fronts drawn into a cabinet opening are children of the cabinet in the model structure.
    #[test]
    fn structure_lists_panels_and_fronts_added_into_a_cabinet() {
        let mut s = cabinet_session();
        let id = s.project.cabinets[0].id;
        s.execute(
            "panel.fill",
            &json!({"material": "Board 16", "plane": "horizontal", "at": [300, 400], "gaps": [0, 0, 0, 0], "cabinet": id, "name": "Shelf in opening"}),
        )
        .unwrap();
        let names = tree_names(&s);
        assert!(
            names.iter().any(|n| n == "Shelf in opening"),
            "shelf missing from the tree: {names:?}"
        );

        let mut s = cabinet_session();
        let id = s.project.cabinets[0].id;
        s.execute(
            "panel.fill",
            &json!({"material": "Board 16", "plane": "vertical", "at": [300, 400], "gaps": [0, 0, 0, 0], "cabinet": id, "name": "Divider in opening"}),
        )
        .unwrap();
        let names = tree_names(&s);
        assert!(
            names.iter().any(|n| n == "Divider in opening"),
            "divider missing from the tree: {names:?}"
        );

        let mut s = cabinet_session();
        let id = s.project.cabinets[0].id;
        s.execute(
            "door.add",
            &json!({"at": [300, 360], "material": "Board 16", "cabinet": id}),
        )
        .unwrap();
        let names = tree_names(&s);
        assert!(
            names.iter().any(|n| n == "Door"),
            "door missing from the tree: {names:?}"
        );

        let mut s = cabinet_session();
        let id = s.project.cabinets[0].id;
        s.execute(
            "drawers.add",
            &json!({"at": [300, 300], "material": "Board 16", "heights": [200], "cabinet": id}),
        )
        .unwrap();
        let names = tree_names(&s);
        assert!(
            names.iter().any(|n| n == "Drawer front"),
            "drawer front missing from the tree: {names:?}"
        );
    }

    /// A project block row selects all its parts and points the Properties panel at the block itself.
    #[test]
    fn clicking_a_block_group_selects_the_block_object() {
        let mut app = App::default();
        app.exec("material.add", json!({"name": "Board 16", "thickness": 16}));
        let panel = app
            .exec_ret(
                "panel.add",
                json!({"material": "Board 16", "plane": "front", "size": [600, 400], "name": "Front"}),
            )
            .unwrap()["id"]
            .as_u64()
            .unwrap() as u32;
        let block = app
            .exec_ret(
                "block.create",
                json!({"ids": [panel], "name": "Mueble de baño"}),
            )
            .unwrap()["id"]
            .as_u64()
            .unwrap() as u32;
        assert_eq!(
            group_selection_object(Some(block), None),
            Some(block),
            "a block row selects the block object for Properties"
        );
        let rows = {
            let parts = app.parts.as_ref().unwrap();
            let project = &app.session.as_ref().unwrap().project;
            tree(parts, Some(project))
        };
        let row = rows
            .iter()
            .find(|row| matches!(row, Row::Group { block: Some(b), .. } if *b == block))
            .expect("the block row is in the tree");
        let mut idx = Vec::new();
        row.parts(&mut idx);
        app.apply_structure(Acts {
            select: Some(idx),
            object: group_selection_object(Some(block), None),
            ..Default::default()
        });
        assert_eq!(app.object_sel, Some(block));
        assert!(
            app.selected_block().is_some(),
            "the whole block stays selected"
        );
        // Clicking a part clears the block selection so the panel properties show again.
        app.apply_structure(Acts {
            select: Some(vec![0]),
            object: None,
            ..Default::default()
        });
        assert_eq!(app.object_sel, None);
    }
}
